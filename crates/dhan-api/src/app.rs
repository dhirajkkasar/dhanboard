//! What the routes reach: the store, the outside world (clock, web, Keychain, mailbox,
//! notifications, backups) and the services built on them, put together as Python's
//! `app/api/dependencies.py` does. Services are cheap to build: each holds only `Arc`s.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use dhan_ports::{
    Backup, Clock, CorpActionFeed, MailSender, Mailbox, Notifier, SecretStore, Store, TrialCopy,
    Web,
};
use dhan_services::epf::EpfFillService;
use dhan_services::imports::ImportService;
use dhan_services::imports::us::MonthlyRates;
use dhan_services::inbox::summary::SummaryService;
use dhan_services::inbox::{CheckResponse, Imports, InboxService, StatementCheckService};
use dhan_services::itr::{ItrArchive, ItrService};
use dhan_services::market::{Feeds, NseNotices, PriceService, SbiRates};
use dhan_services::records::{EntryRules, RecordsService};
use dhan_services::scheduler::{Job, Scheduler};
use dhan_services::{ServiceError, ServiceResult};

/// The outside world, as traits, so tests put in their own.
#[derive(Clone)]
pub struct Ports {
    pub clock: Arc<dyn Clock>,
    pub web: Arc<dyn Web>,
    pub secrets: Arc<dyn SecretStore>,
    pub mailbox: Arc<dyn Mailbox>,
    pub sender: Arc<dyn MailSender>,
    pub notifier: Arc<dyn Notifier>,
    pub backup: Arc<dyn Backup>,
}

impl std::fmt::Debug for Ports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ports").finish_non_exhaustive()
    }
}

/// Choices read from the environment at start-up.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// `EPF_AUTOFILL_ON_STARTUP=1`: the monthly EPF contribution is added by itself.
    pub epf_autofill: bool,
    /// `ITR_ARCHIVE_DIR`: where filed returns and their papers are kept.
    pub itr_archive: Option<PathBuf>,
    /// `ALLOW_MANUAL_ENTRY=1`: entries the inbox would bring may be typed in.
    pub allow_manual_entry: bool,
}

/// The parts of the app the routes use.
pub struct App<S> {
    pub store: Arc<S>,
    pub ports: Ports,
    pub options: Options,
}

impl<S> std::fmt::Debug for App<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

impl<S: Store + TrialCopy + 'static> App<S> {
    pub fn new(store: Arc<S>, ports: Ports, options: Options) -> App<S> {
        App {
            store,
            ports,
            options,
        }
    }

    pub fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.ports.clock)
    }

    pub fn feeds(&self) -> Feeds {
        Feeds::new(Arc::clone(&self.ports.web))
    }

    /// What may be typed in: closed where a statement covers it, unless `ALLOW_MANUAL_ENTRY`.
    /// The mailbox counts as set up once its address and password are in the Keychain.
    pub fn entry_rules(&self) -> EntryRules {
        if self.options.allow_manual_entry {
            // Open: the Keychain is not asked.
            return EntryRules {
                mailbox_ready: false,
                off: true,
            };
        }
        let kept = |name: &str| {
            self.ports
                .secrets
                .get(name)
                .ok()
                .flatten()
                .is_some_and(|v| !v.is_empty())
        };
        EntryRules {
            mailbox_ready: kept(dhan_ports::ADDRESS) && kept(dhan_ports::APP_PASSWORD),
            off: self.options.allow_manual_entry,
        }
    }

    pub fn records(&self) -> RecordsService<S> {
        RecordsService::new(Arc::clone(&self.store), self.clock())
    }

    pub fn prices(&self) -> PriceService<S> {
        PriceService::new(Arc::clone(&self.store), self.clock(), self.feeds())
    }

    pub fn corp_actions(&self) -> Arc<dyn CorpActionFeed> {
        Arc::new(NseNotices(self.feeds()))
    }

    /// The import service over `store`, which is the real one or a trial copy of it.
    pub fn imports_on(&self, store: Arc<S>) -> ImportService<S> {
        ImportService::new(
            store,
            self.clock(),
            Some(MonthlyRates::new(Arc::new(SbiRates(self.feeds())))),
            self.corp_actions(),
            Arc::clone(&self.ports.backup),
        )
    }

    pub fn imports(&self) -> ImportService<S> {
        self.imports_on(Arc::clone(&self.store))
    }

    pub fn inbox(&self) -> InboxService<S> {
        InboxService::new(
            Arc::clone(&self.store),
            Arc::clone(&self.ports.secrets),
            Arc::clone(&self.ports.mailbox),
        )
    }

    pub fn itr(&self) -> ItrService<S> {
        ItrService::new(
            Arc::clone(&self.store),
            self.clock(),
            None,
            ItrArchive::new(self.options.itr_archive.clone()),
        )
    }

    /// The EPF contribution of the months gone by, where it is turned on. A failure is
    /// logged and does not stop what runs after it, as in Python's `fill_epf_months`.
    pub fn fill_epf_months(&self) {
        if !self.options.epf_autofill {
            return;
        }
        let fill = EpfFillService::new(Arc::clone(&self.store), self.clock()).fill();
        match fill {
            Ok(f) if f.months_inserted > 0 => {
                tracing::info!(months = f.months_inserted, "EPF contributions added");
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "EPF auto-fill failed"),
        }
    }

    /// After a check saved something: the EPF months, then today's snapshot.
    fn after_save(self: &Arc<Self>) -> Arc<dyn Fn() -> Result<(), String> + Send + Sync> {
        let app = Arc::clone(self);
        Arc::new(move || {
            app.fill_epf_months();
            app.records()
                .take_snapshot()
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }

    pub fn statement_check(self: &Arc<Self>) -> StatementCheckService<S> {
        let app = Arc::clone(self);
        let imports: Imports<S> = Arc::new(move |store| app.imports_on(store));
        StatementCheckService::new(
            Arc::clone(&self.store),
            self.inbox(),
            imports,
            Arc::clone(&self.ports.backup),
            self.clock(),
            Arc::clone(&self.ports.notifier),
        )
        .after_save(self.after_save())
    }

    pub fn summary(&self) -> SummaryService<S> {
        SummaryService::new(
            Arc::clone(&self.store),
            self.clock(),
            Arc::clone(&self.ports.sender),
        )
    }

    /// The statement check, then the summary email; an email that cannot go does not undo
    /// the check. For the schedule and for Check now.
    ///
    /// # Errors
    /// What the check answers.
    pub fn check_and_report(self: &Arc<Self>) -> ServiceResult<CheckResponse> {
        let result = self.statement_check().check(false)?;
        self.summary().report(&result, self.ports.notifier.as_ref());
        Ok(result)
    }

    /// Prices and today's snapshot, the EPF months first.
    ///
    /// # Errors
    /// What the price refresh or the snapshot answers.
    pub fn refresh_prices(&self) -> ServiceResult<()> {
        self.fill_epf_months();
        self.prices().refresh_all()?;
        self.records().take_snapshot()?;
        Ok(())
    }

    /// The hourly schedule's jobs, as Python's `_scheduler`.
    pub fn scheduler(self: &Arc<Self>) -> Scheduler<S> {
        let shown = |e: ServiceError| e.to_string();
        let mut jobs: BTreeMap<&'static str, Job> = BTreeMap::new();
        let app = Arc::clone(self);
        jobs.insert(
            "prices",
            Arc::new(move || app.refresh_prices().map_err(shown)),
        );
        let app = Arc::clone(self);
        jobs.insert(
            "statements",
            Arc::new(move || app.check_and_report().map(|_| ()).map_err(shown)),
        );
        Scheduler::new(
            Arc::clone(&self.store),
            jobs,
            self.clock(),
            Arc::clone(&self.ports.notifier),
        )
    }

    /// What runs when the server starts: FDs past their maturity are marked matured, and
    /// the EPF months are filled in.
    pub fn start_up(&self) {
        match self.records().mark_matured() {
            Ok(0) => {}
            Ok(n) => tracing::info!(count = n, "deposits marked matured"),
            Err(e) => tracing::warn!(error = %e, "marking matured deposits failed"),
        }
        self.fill_epf_months();
    }
}
