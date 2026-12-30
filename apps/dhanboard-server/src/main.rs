//! dhanboard-server: builds the app from its parts and serves the API and the web app.

mod open;
mod place;
mod settings;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use dhan_adapters::{
    FolderBackup, GmailMailbox, GmailSender, GoogleDrive, HttpWeb, LoginScript, Offline, Snapshot,
    SystemClock, SystemNotifier, SystemSecrets,
};
use dhan_api::{App, BackupPlace, DemoMaker, Options, Ports};
use dhan_ports::{Clock, Notifier, NullNotifier, Offsite, SecretStore, StartAtLogin};
use dhan_store::{Database, LocalBackup, SqliteStore};
use settings::{BackupTo, Settings};

/// The program's allocator: unlimited, but a PDF worker caps it (see `main`), so a file
/// that would take too much memory stops the worker and nothing else.
#[global_allocator]
static HEAP: cap::Cap<std::alloc::System> = cap::Cap::new(std::alloc::System, usize::MAX);

/// How often the schedule looks at what is due: what is due comes from stored runs, so a
/// sleeping computer only delays the jobs.
const TICK: Duration = Duration::from_secs(3600);

/// How long a stop waits for the requests under way.
const STOP_WAIT: Duration = Duration::from_secs(10);

fn main() -> ExitCode {
    // Started to read one PDF for the server: nothing else, no settings, no log.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == dhan_adapters::PDF_WORKER)
    {
        return dhan_adapters::pdf_work(|bytes| HEAP.set_limit(bytes).is_ok());
    }
    // A missing .env is fine; the environment is used as it is.
    let folders = place::Folders::here();
    let env_file = dotenvy::dotenv().or_else(|e| match folders.settings() {
        Some(file) => dotenvy::from_path(&file).map(|()| file),
        None => Err(e),
    });
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        // Colours only on a terminal: not in a log file or `docker logs`.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();
    if let Ok(path) = env_file {
        tracing::info!("settings read from {}", path.display());
    }
    let opening = std::env::args().skip(1).any(|a| a == "--open");
    let mut settings = match Settings::from(|name| std::env::var(name).ok()) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(2);
        }
    };
    if opening {
        // Before the database is opened: a second server on it would be one too many.
        match open::find(settings.listen, settings.port_named) {
            Ok(open::Start::At(at)) => settings.listen = at,
            Ok(open::Start::Running(at)) => {
                tracing::info!("Dhanboard is already running at {}", open::address(at));
                open::show(at);
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                tracing::error!("{e}");
                return ExitCode::FAILURE;
            }
        }
        // Nobody who double-clicks sets this: prices, statements and backups run by themselves.
        settings.options.scheduled |= !settings.schedule_named;
    }
    let database = match settings.database.take() {
        Some(named) => named,
        None => match unnamed_database(&folders) {
            Ok(found) => found,
            Err(e) => {
                tracing::error!("{e}");
                return ExitCode::FAILURE;
            }
        },
    };
    settings.options.database = Some(std::path::absolute(&database).unwrap_or(database.clone()));
    // PDFs, from uploads and the mailbox, are read in workers with capped memory and time.
    if let Err(e) = dhan_adapters::read_pdfs_in_workers() {
        tracing::error!(error = %e, "PDFs cannot be read in workers");
        return ExitCode::FAILURE;
    }
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            tracing::error!(error = %e, "could not start");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(serve(settings, &database, opening)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The database when no setting names one, with its folder made.
fn unnamed_database(folders: &place::Folders) -> Result<PathBuf, String> {
    let (database, others) = folders.database();
    for other in others {
        tracing::warn!("another database is left alone: {}", other.display());
    }
    place::make_folder_of(&database)
        .map_err(|e| format!("cannot make the folder of {}: {e}", database.display()))?;
    Ok(database)
}

async fn serve(settings: Settings, database: &Path, opening: bool) -> Result<(), String> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let db =
        Database::open(database).map_err(|e| format!("cannot open {}: {e}", database.display()))?;
    tracing::info!("your data is in {}", database.display());
    let store = Arc::new(SqliteStore::new(db, Arc::clone(&clock)));
    let secrets: Arc<dyn SecretStore> = Arc::new(SystemSecrets::new());
    // Notifications only from the server that runs the schedule, as in Python.
    let notifier: Arc<dyn Notifier> = if settings.options.scheduled {
        Arc::new(SystemNotifier)
    } else {
        Arc::new(NullNotifier)
    };
    let snapshot: Snapshot = {
        let copies = LocalBackup::new(Some(database.to_path_buf()), Arc::clone(&clock));
        Arc::new(move || copies.snapshot())
    };
    let (offsite, places) = backups(&settings, &secrets, snapshot, &clock);
    let demo = demo(&clock);
    let ports = Ports {
        web: Arc::new(HttpWeb::new()),
        mailbox: Arc::new(GmailMailbox::new(Arc::clone(&secrets))),
        sender: Arc::new(GmailSender::new(Arc::clone(&secrets))),
        backup: Arc::new(LocalBackup::new(
            Some(database.to_path_buf()),
            Arc::clone(&clock),
        )),
        secrets,
        notifier,
        clock,
    };
    let app = Arc::new(
        App::new(store, ports, settings.options.clone())
            .with_offsite(offsite)
            .with_backup_places(places)
            .with_demo(demo)
            .with_start_at_login(at_login()),
    );
    {
        let app = Arc::clone(&app);
        tokio::task::spawn_blocking(move || app.start_up())
            .await
            .map_err(|e| format!("start-up tasks stopped: {e}"))?;
    }
    // Bound first: a second server on the same port stops here, before it runs any job.
    let listener = tokio::net::TcpListener::bind(settings.listen)
        .await
        .map_err(|e| format!("cannot listen on {}: {e}", settings.listen))?;
    if settings
        .http
        .real_token()
        .is_some_and(|t| t.chars().count() < 32)
    {
        tracing::warn!("API_TOKEN is short; a random value of 32 characters or more is safer");
    }
    if settings.options.scheduled {
        tokio::spawn(hourly(Arc::clone(&app)));
    }
    tracing::info!("Dhanboard is at http://{}", settings.listen);
    if opening {
        open::show(settings.listen);
    }
    let (stopped_tx, mut stopped_rx) = tokio::sync::watch::channel(false);
    let graceful = {
        let app = Arc::clone(&app);
        async move {
            stopped().await;
            // Open event streams end, so the requests under way can finish.
            app.stop();
            let _ = stopped_tx.send(true);
        }
    };
    // The peer's address lets the Google sign-in be started and finished on this computer only.
    let serving = axum::serve(
        listener,
        dhan_api::router(app, &settings.http)
            .into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(graceful);
    tokio::select! {
        done = serving => done.map_err(|e| e.to_string()),
        // Requests still running after this long are left; whatever they write is one
        // transaction, saved whole or not at all.
        () = async {
            let _ = stopped_rx.wait_for(|stopped| *stopped).await;
            tokio::time::sleep(STOP_WAIT).await;
        } => {
            tracing::warn!("stopped with requests still running");
            Ok(())
        }
    }
}

/// The switch for starting at login, when the script for it is beside this program, as in a
/// download.
fn at_login() -> Option<Arc<dyn StartAtLogin>> {
    let program = std::env::current_exe().ok()?;
    let script = LoginScript::beside(program.parent()?)?;
    Some(Arc::new(script))
}

/// The app over a made-up household kept in memory: no internet, mailbox, passwords or
/// backup, and none of the person's own data or settings.
fn demo(clock: &Arc<dyn Clock>) -> DemoMaker<SqliteStore> {
    let clock = Arc::clone(clock);
    Arc::new(move || {
        let store = SqliteStore::demo(Arc::clone(&clock)).map_err(|e| e.to_string())?;
        let ports = Ports {
            web: Arc::new(Offline),
            mailbox: Arc::new(Offline),
            sender: Arc::new(Offline),
            backup: Arc::new(Offline),
            secrets: Arc::new(Offline),
            notifier: Arc::new(NullNotifier),
            clock: Arc::clone(&clock),
        };
        Ok(App::new(Arc::new(store), ports, Options::default()))
    })
}

/// Where copies of the database go, and the places that can be chosen instead.
fn backups(
    settings: &Settings,
    secrets: &Arc<dyn SecretStore>,
    snapshot: Snapshot,
    clock: &Arc<dyn Clock>,
) -> (Arc<dyn Offsite>, Vec<BackupPlace>) {
    let (backup_to, note) = settings.backup_to();
    if let Some(note) = note {
        tracing::info!("{note}");
    }
    match backup_to {
        // The settings name the folder: there is nothing to choose.
        BackupTo::Folder(dir) => {
            tracing::info!(folder = %dir.display(), "backups go to the folder in BACKUP_DIR");
            let folder = FolderBackup::new(dir, snapshot, Arc::clone(clock));
            (Arc::new(folder), Vec::new())
        }
        BackupTo::GoogleDrive => {
            let mut places = found_places(&snapshot, clock);
            let drive: Arc<dyn Offsite> = Arc::new(GoogleDrive::new(
                settings.google.clone(),
                Arc::clone(secrets),
                snapshot,
                Arc::clone(clock),
            ));
            if settings.google.is_some() {
                places.push(BackupPlace {
                    key: "google_drive",
                    name: "Google Drive, with a sign-in",
                    offsite: Arc::clone(&drive),
                });
            }
            (drive, places)
        }
    }
}

/// The folders on this computer that backups can go to, for the Backup page.
fn found_places(snapshot: &Snapshot, clock: &Arc<dyn Clock>) -> Vec<BackupPlace> {
    let Some(home) = std::env::home_dir() else {
        return Vec::new();
    };
    dhan_adapters::backup_folders(&home)
        .into_iter()
        .map(|f| BackupPlace {
            key: f.key,
            name: f.name,
            offsite: Arc::new(FolderBackup::found(
                f.folder,
                Arc::clone(snapshot),
                Arc::clone(clock),
            )),
        })
        .collect()
}

/// Ctrl-C, or the TERM signal launchd and Docker send: requests under way finish first.
async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    tracing::info!("stopping");
}

/// The schedule: prices and the snapshot daily, the statement check monthly. A failure is
/// logged, kept for the Imports page and tried an hour later.
async fn hourly(app: Arc<App<SqliteStore>>) {
    let mut every = tokio::time::interval(TICK);
    // As Python: an hour after the last tick ended, never several at once to catch up.
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let app = Arc::clone(&app);
        match tokio::task::spawn_blocking(move || app.scheduler().tick()).await {
            Ok(Ok(ran)) if !ran.is_empty() => tracing::info!("Scheduled: ran {}", ran.join(", ")),
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::warn!(error = %e, "scheduled tick failed"),
            Err(e) => tracing::warn!(error = %e, "scheduled tick stopped"),
        }
    }
}
