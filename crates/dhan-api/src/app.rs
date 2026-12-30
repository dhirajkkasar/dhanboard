//! What the routes reach: the store, the outside world (clock, web, secret store, mailbox,
//! notifications, backups) and the services built on them, put together as Python's
//! `app/api/dependencies.py` does. Services are cheap to build: each holds only `Arc`s.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};

use dhan_ports::{
    Backup, Clock, CorpActionFeed, MailSender, Mailbox, Notifier, Offsite, OffsiteCopy,
    OffsiteError, SecretStore, StartAtLogin, Store, TrialCopy, Web,
};
use dhan_services::epf::EpfFillService;
use dhan_services::imports::us::MonthlyRates;
use dhan_services::imports::{ImportService, PreviewStore};
use dhan_services::inbox::summary::SummaryService;
use dhan_services::inbox::{
    CheckResponse, Imports, InboxService, StatementCheckService, SummaryEmail,
};
use dhan_services::itr::{ForeignMarket, ItrArchive, ItrJsonService, ItrService};
use dhan_services::market::{Feeds, ForeignFeeds, NseNotices, PriceService, Refreshed, SbiRates};
use dhan_services::records::{EntryRules, RecordsService};
use dhan_services::returns::{BenchmarkService, FundPrices, ReturnsService};
use dhan_services::scheduler::{Job, Scheduler};
use dhan_services::tax::TaxService;
use dhan_services::{ServiceError, ServiceResult};
use jiff::Timestamp;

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
    /// The file everything is kept in, to say where it is.
    pub database: Option<PathBuf>,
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
    /// The last check's summary email, for the Imports page.
    last_email: std::sync::Mutex<Option<(Timestamp, SummaryEmail)>>,
    /// Event streams open now.
    pub(crate) streams: Arc<tokio::sync::Semaphore>,
    /// Where copies of the database are kept off this computer, when that is set up.
    offsite: Option<Arc<dyn Offsite>>,
    /// Turns starting at login on and off, where the server was started from a download.
    login: Option<Arc<dyn StartAtLogin>>,
    /// Makes the made-up household to try the app on.
    demo: Option<DemoMaker<S>>,
    /// Where a person can choose to keep them, instead of `offsite`.
    places: Vec<BackupPlace>,
    /// A backup under way: a second one waits its turn.
    backing_up: std::sync::Mutex<()>,
    /// The index fund's prices, read from the web once a day.
    fund_prices: Arc<FundPrices>,
}

/// Makes an app over a new made-up household, with nothing of the real one in it.
pub type DemoMaker<S> = Arc<dyn Fn() -> Result<App<S>, String> + Send + Sync>;

/// A place for backups that can be chosen on the Backup page.
#[derive(Clone)]
pub struct BackupPlace {
    /// What the choice is kept as: a page sends this, never a path.
    pub key: &'static str,
    pub name: &'static str,
    pub offsite: Arc<dyn Offsite>,
}

impl std::fmt::Debug for BackupPlace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackupPlace")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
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
            last_email: std::sync::Mutex::new(None),
            streams: Arc::new(tokio::sync::Semaphore::new(MAX_STREAMS)),
            offsite: None,
            login: None,
            demo: None,
            places: Vec::new(),
            backing_up: std::sync::Mutex::new(()),
            fund_prices: Arc::default(),
        }
    }

    /// Copies of the database are also kept in `offsite`: by the schedule once signed in,
    /// and on request.
    pub fn with_offsite(mut self, offsite: Arc<dyn Offsite>) -> App<S> {
        self.offsite = Some(offsite);
        self
    }

    /// The app can be tried on the household `make` makes, under `/api/demo`.
    pub fn with_demo(mut self, make: DemoMaker<S>) -> App<S> {
        self.demo = Some(make);
        self
    }

    pub(crate) fn demo(&self) -> Option<DemoMaker<S>> {
        self.demo.clone()
    }

    /// The server can be set to start at each login.
    #[must_use]
    pub fn with_start_at_login(mut self, login: Option<Arc<dyn StartAtLogin>>) -> App<S> {
        self.login = login;
        self
    }

    pub fn start_at_login(&self) -> Option<&dyn StartAtLogin> {
        self.login.as_deref()
    }

    /// The places a person can choose from. None when the server's settings name one.
    pub fn with_backup_places(mut self, places: Vec<BackupPlace>) -> App<S> {
        self.places = places;
        self
    }

    pub fn backup_places(&self) -> &[BackupPlace] {
        &self.places
    }

    /// The key of the place chosen, if one was, even one no longer on this computer.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn chosen_backup_place(&self) -> ServiceResult<Option<String>> {
        if self.places.is_empty() {
            return Ok(None);
        }
        self.store
            .read(|r| Ok::<_, ServiceError>(r.backup_place()?))
    }

    /// Backups go to this place from now on.
    ///
    /// # Errors
    /// `NotFound` for a place not offered here; when the choice cannot be kept.
    pub fn choose_backup_place(&self, key: &str) -> ServiceResult<()> {
        if !self.places.iter().any(|p| p.key == key) {
            return Err(ServiceError::NotFound(
                "That place is not on this computer. Load the page again.".into(),
            ));
        }
        self.store
            .write(|r| Ok::<_, ServiceError>(r.save_backup_place(key)?))
    }

    /// Where copies go: the place chosen, or else what the server's settings say.
    pub fn offsite(&self) -> Option<Arc<dyn Offsite>> {
        let chosen = self.chosen_backup_place().unwrap_or_else(|e| {
            tracing::warn!(error = %e, "the place chosen for backups could not be read");
            None
        });
        chosen
            .and_then(|key| self.places.iter().find(|p| p.key == key))
            .map(|p| Arc::clone(&p.offsite))
            .or_else(|| self.offsite.clone())
    }

    /// A copy of the database now (to the backup folder or Google Drive), one at a time.
    /// Once it can run by itself (a folder, or a kept Google sign-in) it counts
    /// as the schedule's backup, so the schedule does not make another straight after.
    ///
    /// # Errors
    /// When one is running; when the run cannot be recorded.
    pub fn back_up(
        self: &Arc<Self>,
        folder: Option<&str>,
    ) -> ServiceResult<Result<OffsiteCopy, OffsiteError>> {
        let Some(offsite) = self.offsite() else {
            return Ok(Err(OffsiteError::NotSetUp(
                crate::routes::backup::NOT_HERE.into(),
            )));
        };
        let _running = alone(&self.backing_up, "A backup")?;
        // Only a copy to the usual folder stands in for the schedule's.
        if folder.is_some() || !offsite.status().signed_in {
            return Ok(offsite.back_up(folder));
        }
        let mut made = None;
        let recorded = self.scheduler().run_with("backup", || {
            let copy = offsite.back_up(folder);
            let counted = copy
                .as_ref()
                .map(|_| ())
                .map_err(|e| ServiceError::Failed(e.to_string()));
            made = Some(copy);
            counted
        });
        match made {
            Some(copy) => Ok(copy),
            None => recorded.map(|()| Err(OffsiteError::Failed("No copy was made.".into()))),
        }
    }

    /// The schedule's copy. While one asked for by hand runs, it waits for it and makes no
    /// second copy straight after.
    fn scheduled_back_up(&self) -> Result<(), String> {
        let Some(offsite) = self.offsite() else {
            return Ok(());
        };
        let _running = match self.backing_up.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                drop(
                    self.backing_up
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner),
                );
                return Ok(());
            }
        };
        offsite.back_up(None).map(|_| ()).map_err(|e| e.to_string())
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

    /// The holdings beside a Nifty 50 index fund.
    pub fn benchmark(&self) -> BenchmarkService<S> {
        BenchmarkService::new(
            self.returns(),
            self.feeds(),
            self.clock(),
            Arc::clone(&self.fund_prices),
        )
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
    /// The mailbox counts as set up once its address and password are in the secret store.
    pub fn entry_rules(&self) -> EntryRules {
        if self.options.allow_manual_entry {
            // Open: the secret store is not asked.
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
        let email = self.summary().report(&result, self.ports.notifier.as_ref());
        match &email {
            SummaryEmail::SentTo(_) => tracing::info!("the summary email was sent"),
            SummaryEmail::NoAddress => {
                tracing::info!("no summary email: no one has an address to send it to");
            }
            SummaryEmail::NotSent(why) => {
                tracing::warn!(why, "the summary email could not be sent");
            }
        }
        *self
            .last_email
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((self.ports.clock.now(), email));
        Ok(result)
    }

    /// When the last summary email was tried since the server started, and what came of it.
    pub fn last_summary_email(&self) -> Option<(Timestamp, SummaryEmail)> {
        self.last_email
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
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
        self.refresh_and_snapshot()
    }

    fn refresh_and_snapshot(&self) -> ServiceResult<Refreshed> {
        let refreshed = self.prices().refresh_all()?;
        self.records().take_snapshot()?;
        Ok(refreshed)
    }

    /// Update now: every price and today's snapshot, counted as the price job's run. When no
    /// price could be fetched the run is recorded as failed, so the schedule still tries.
    ///
    /// # Errors
    /// `Conflict` while another refresh runs; what the refresh or the snapshot answers.
    pub fn refresh_prices_now(self: &Arc<Self>) -> ServiceResult<Refreshed> {
        let _alone = alone(&self.refreshing, "A price refresh")?;
        let mut done = None;
        let recorded = self.scheduler().run_with("prices", || {
            let refreshed = self.refresh_and_snapshot()?;
            done = Some(refreshed);
            if refreshed.refreshed == 0 && refreshed.failed > 0 {
                return Err(ServiceError::Failed("No price could be fetched.".into()));
            }
            Ok(())
        });
        match done {
            Some(refreshed) => Ok(refreshed),
            None => recorded.map(|()| Refreshed::default()),
        }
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

    /// After the schedule's statement check: bonuses, splits and dividends of shares held
    /// with no new trade, which an import does not touch. A failure is logged and does not
    /// fail the check: the next one tries again.
    fn fetch_held_corp_actions(&self) {
        if let Err(e) = self.fetch_corp_actions(None) {
            tracing::warn!(error = %e, "bonuses, splits and dividends could not be fetched");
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
        // Without a mailbox there is nothing to check, rather than a check that fails every
        // hour. One that cannot be read is checked, so that the reason is shown.
        let no_mailbox = matches!(self.ports.secrets.get(dhan_ports::ADDRESS), Ok(None));
        if !no_mailbox {
            let app = Arc::clone(self);
            jobs.insert(
                "statements",
                Arc::new(move || {
                    let done = app.check_and_report().map(|_| ()).map_err(shown);
                    if done.is_ok() {
                        app.fetch_held_corp_actions();
                    }
                    app.changed("inbox");
                    done
                }),
            );
        }
        // As Python: the backup runs by itself once a sign-in is kept.
        if self.offsite().is_some_and(|o| o.status().signed_in) {
            let app = Arc::clone(self);
            jobs.insert("backup", Arc::new(move || app.scheduled_back_up()));
        }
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
