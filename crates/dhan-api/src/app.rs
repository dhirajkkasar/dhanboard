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
use dhan_services::imports::us::MonthlyRates;
use dhan_services::imports::{ImportService, PreviewStore};
use dhan_services::inbox::summary::SummaryService;
use dhan_services::inbox::{CheckResponse, Imports, InboxService, StatementCheckService};
use dhan_services::itr::{ForeignMarket, ItrArchive, ItrJsonService, ItrService};
use dhan_services::market::{Feeds, ForeignFeeds, NseNotices, PriceService, Refreshed, SbiRates};
use dhan_services::records::{EntryRules, RecordsService};
use dhan_services::returns::ReturnsService;
use dhan_services::scheduler::{Job, Scheduler};
use dhan_services::tax::TaxService;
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
    /// `INBOX_SYNC_ENABLED=1`: this server runs the scheduled jobs by itself.
    pub scheduled: bool,
}

/// What changed, for screens to load again: `assets`, `prices`, `inbox` and so on.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Event {
    pub area: String,
}

/// The parts of the app the routes use.
pub struct App<S> {
    pub store: Arc<S>,
    pub ports: Ports,
    pub options: Options,
    events: tokio::sync::broadcast::Sender<Event>,
    /// Files previewed and not yet saved.
    previews: Arc<PreviewStore>,
    /// Set when the server stops, so the open event streams end and it can.
    stopping: tokio::sync::watch::Sender<bool>,
    /// A price refresh or a corporate actions fetch under way: a second one waits its turn.
    refreshing: std::sync::Mutex<()>,
    fetching: std::sync::Mutex<()>,
    /// Event streams open now.
    pub(crate) streams: Arc<tokio::sync::Semaphore>,
}

/// The most event streams open at once.
pub const MAX_STREAMS: usize = 16;

/// Holds a job's lock, or says it is running.
fn alone<'a>(
    lock: &'a std::sync::Mutex<()>,
    what: &str,
) -> ServiceResult<std::sync::MutexGuard<'a, ()>> {
    match lock.try_lock() {
        Ok(guard) => Ok(guard),
        Err(std::sync::TryLockError::Poisoned(p)) => Ok(p.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => Err(ServiceError::Conflict(format!(
            "{what} is already running."
        ))),
    }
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
            events: tokio::sync::broadcast::channel(64).0,
            previews: Arc::new(PreviewStore::default()),
            stopping: tokio::sync::watch::channel(false).0,
            refreshing: std::sync::Mutex::new(()),
            fetching: std::sync::Mutex::new(()),
            streams: Arc::new(tokio::sync::Semaphore::new(MAX_STREAMS)),
        }
    }

    /// The server is stopping: the event streams end.
    pub fn stop(&self) {
        let _ = self.stopping.send(true);
    }

    /// Becomes true when the server stops.
    pub fn stopping(&self) -> tokio::sync::watch::Receiver<bool> {
        self.stopping.subscribe()
    }

    /// Tells the screens listening that `area` changed. Nobody listening is fine.
    pub fn changed(&self, area: &str) {
        let _ = self.events.send(Event {
            area: area.to_owned(),
        });
    }

    /// The changes from now on.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub fn returns(&self) -> ReturnsService<S> {
        ReturnsService::new(Arc::clone(&self.store), self.clock())
    }

    pub fn tax(&self) -> TaxService<S> {
        TaxService::new(Arc::clone(&self.store), self.clock())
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

    /// Imports into the store, keeping previews from one request to the next.
    pub fn imports(&self) -> ImportService<S> {
        self.imports_on(Arc::clone(&self.store))
            .keeping(Arc::clone(&self.previews))
    }

    pub fn inbox(&self) -> InboxService<S> {
        InboxService::new(
            Arc::clone(&self.store),
            Arc::clone(&self.ports.secrets),
            Arc::clone(&self.ports.mailbox),
        )
    }

    pub fn itr(&self) -> ItrService<S> {
        let market: Arc<dyn ForeignMarket> = Arc::new(ForeignFeeds {
            feeds: self.feeds(),
            clock: self.clock(),
        });
        ItrService::new(
            Arc::clone(&self.store),
            self.clock(),
            Some(market),
            ItrArchive::new(self.options.itr_archive.clone()),
        )
    }

    /// The ITR file: built, checked, kept and given out.
    pub fn itr_files(&self) -> ItrJsonService<S> {
        ItrJsonService::new(
            Arc::new(self.itr()),
            Arc::clone(&self.store),
            self.clock(),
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

    /// Check now: the statement check and the summary email, counted as the statement job's
    /// run, as Python's route runs it.
    ///
    /// # Errors
    /// What the check answers; when the run cannot be recorded.
    pub fn check_now(self: &Arc<Self>) -> ServiceResult<CheckResponse> {
        let app = Arc::clone(self);
        self.scheduler()
            .run_with("statements", move || app.check_and_report())
    }

    /// Every price looked up, then today's snapshot, as Python's refresh-all route; one
    /// refresh at a time.
    ///
    /// # Errors
    /// `Conflict` while another refresh runs; what the refresh or the snapshot answers.
    pub fn refresh_prices(&self) -> ServiceResult<Refreshed> {
        let _alone = alone(&self.refreshing, "A price refresh")?;
        let refreshed = self.prices().refresh_all()?;
        self.records().take_snapshot()?;
        Ok(refreshed)
    }

    /// One holding's price, looked up now.
    ///
    /// # Errors
    /// `Conflict` while a refresh runs; `NotFound` for an unknown holding.
    pub fn refresh_price(&self, asset_id: i64) -> ServiceResult<Option<dhan_ports::Price>> {
        let _alone = alone(&self.refreshing, "A price refresh")?;
        self.prices().refresh(asset_id)
    }

    /// Corporate actions of one Indian share, or of all of them; one fetch at a time.
    ///
    /// # Errors
    /// `Conflict` while another fetch runs; what the fetch answers.
    pub fn fetch_corp_actions(
        &self,
        asset_id: Option<i64>,
    ) -> ServiceResult<dhan_services::corp_actions::CorpResult> {
        let _alone = alone(&self.fetching, "A corporate actions fetch")?;
        let imports = self.imports();
        match asset_id {
            Some(id) => imports.corp_actions_one(id),
            None => imports.corp_actions_all(),
        }
    }

    /// The hourly schedule's jobs, as Python's `_scheduler`.
    pub fn scheduler(self: &Arc<Self>) -> Scheduler<S> {
        let shown = |e: ServiceError| e.to_string();
        let mut jobs: BTreeMap<&'static str, Job> = BTreeMap::new();
        let app = Arc::clone(self);
        jobs.insert(
            "prices",
            // As Python's job: the EPF months first, then prices and the snapshot.
            Arc::new(move || {
                app.fill_epf_months();
                let done = app.refresh_prices().map(|_| ()).map_err(shown);
                app.changed("prices");
                done
            }),
        );
        let app = Arc::clone(self);
        jobs.insert(
            "statements",
            Arc::new(move || {
                let done = app.check_and_report().map(|_| ()).map_err(shown);
                app.changed("inbox");
                done
            }),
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
