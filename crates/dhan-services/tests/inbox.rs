//! The statement check end to end, on made-up emails: what is trusted, tried, saved,
//! held back, approved and dismissed; and the inbox settings.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use dhan_domain::{AssetClass, AssetType, Member, Pan, TxnType};
use dhan_ports::{
    APP_PASSWORD, Backup, Clock, InboxFile, Mailbox, MailboxError, NoCorpActions, Notifier,
    RawHeader, SecretError, SecretStore, Store,
};
use dhan_services::ServiceError;
use dhan_services::imports::ImportService;
use dhan_services::inbox::{InboxService, SettingsUpdate, StatementCheckService};
use dhan_services::records::{self, NewAsset, NewTxn};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::{Date, date};

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        "2026-12-20T06:00:00Z".parse().expect("time")
    }
    fn today(&self) -> Date {
        date(2026, 12, 20)
    }
}

#[derive(Default)]
struct Secrets(Mutex<HashMap<String, String>>);

impl SecretStore for Secrets {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        Ok(self.0.lock().expect("lock").get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        self.0
            .lock()
            .expect("lock")
            .insert(name.into(), value.into());
        Ok(())
    }
}

/// Emails by key: (whole message, sent from this account).
#[derive(Default)]
struct Box_(Mutex<BTreeMap<String, (Vec<u8>, bool)>>);

impl Mailbox for Box_ {
    fn headers(&self, skip: &HashSet<String>) -> Result<Vec<RawHeader>, MailboxError> {
        Ok(self
            .0
            .lock()
            .expect("lock")
            .iter()
            .filter(|(k, _)| !skip.contains(*k))
            .map(|(k, (raw, sent))| {
                let end = raw
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .map_or(raw.len(), |i| i + 4);
                RawHeader {
                    key: k.clone(),
                    raw: raw[..end].to_vec(),
                    sent_from_here: *sent,
                }
            })
            .collect())
    }
    fn fetch(&self, keys: &[String]) -> Result<BTreeMap<String, Vec<u8>>, MailboxError> {
        let all = self.0.lock().expect("lock");
        Ok(keys
            .iter()
            .filter_map(|k| all.get(k).map(|(raw, _)| (k.clone(), raw.clone())))
            .collect())
    }
}

#[derive(Default)]
struct Told(Mutex<Vec<String>>);

impl Notifier for Told {
    fn notify(&self, _title: &str, message: &str) {
        self.0.lock().expect("lock").push(message.into());
    }
}

#[derive(Default)]
struct Backups(AtomicUsize);

impl Backup for Backups {
    fn take(&self) -> Result<(), String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

const FULL_TRADEBOOK: &str =
    include_str!("../../../tools/parity/reference/csv/zerodha_tradebook.csv");

/// The tradebook's header and first three trades, all purchases.
fn buys() -> Vec<u8> {
    let mut out = FULL_TRADEBOOK
        .lines()
        .take(4)
        .collect::<Vec<_>>()
        .join("\n");
    out.push('\n');
    out.into_bytes()
}

fn email(from: &str, subject: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut raw = format!(
        "From: {from}\r\nTo: asha@example.com\r\nSubject: {subject}\r\nDate: Sat, 19 Dec 2026 10:00:00 +0530\r\n\
         MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=B\r\n\r\n--B\r\nContent-Type: text/plain\r\n\r\nHello\r\n"
    );
    for (name, content) in files {
        raw.push_str(
            "--B\r\nContent-Type: text/csv\r\nContent-Disposition: attachment; filename=\"",
        );
        raw.push_str(name);
        raw.push_str("\"\r\n\r\n");
        raw.push_str(&String::from_utf8_lossy(content));
        raw.push_str("\r\n");
    }
    raw.push_str("--B--\r\n");
    raw.into_bytes()
}

struct World {
    store: Arc<SqliteStore>,
    mail: Arc<Box_>,
    told: Arc<Told>,
    backups: Arc<Backups>,
    check: StatementCheckService<SqliteStore>,
}

fn world() -> World {
    let store = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ));
    store
        .write(|r| {
            let m = r.create_member(&Member {
                id: 0,
                pan: "ABCPE1234F".parse::<Pan>().expect("pan"),
                name: "Asha".into(),
                is_default: true,
            })?;
            r.replace_addresses(&BTreeMap::from([(
                m.id,
                vec!["asha@example.com".to_owned()],
            )]))
        })
        .expect("member");
    let (mail, told, backups) = (
        Arc::new(Box_::default()),
        Arc::new(Told::default()),
        Arc::new(Backups::default()),
    );
    let secrets: Arc<dyn SecretStore> = Arc::new(Secrets::default());
    let inbox = InboxService::new(Arc::clone(&store), secrets, mail.clone());
    let backup: Arc<dyn Backup> = backups.clone();
    let for_imports = Arc::clone(&backup);
    let check = StatementCheckService::new(
        Arc::clone(&store),
        inbox,
        Arc::new(move |s| {
            ImportService::new(
                s,
                Arc::new(Fixed),
                None,
                Arc::new(NoCorpActions),
                Arc::clone(&for_imports),
            )
        }),
        backup,
        Arc::new(Fixed),
        told.clone(),
    );
    World {
        store,
        mail,
        told,
        backups,
        check,
    }
}

/// A program runs one check at a time, so the tests that run one take turns.
fn turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn says_what_was_ignored(dry: &dhan_services::inbox::CheckResponse) {
    assert_eq!(
        (dry.ignored_by[0].reason, dry.ignored_by[0].count),
        ("sender is not on the list", 1)
    );
    let left = &dry.ignored_emails[0];
    assert_eq!(
        (
            left.domain.as_str(),
            left.subject.as_str(),
            left.may_have_file
        ),
        ("example.com", "hello", true)
    );
    // An address is given only for what reads like a statement.
    assert_eq!((left.likely_statement, &left.sender), (false, &None));
    // Not the address, and nothing of it in what a log line would hold.
    let shown = format!("{left:?}");
    assert!(!shown.contains("hello") && !shown.contains("example.com"));
}

#[test]
fn a_check_saves_what_raises_no_doubt() {
    let _turn = turn();
    let w = world();
    {
        let mut m = w.mail.0.lock().expect("lock");
        let book = buys();
        m.insert(
            "7:1".into(),
            (
                email(
                    "asha@example.com",
                    "Asha tradebook",
                    &[("tradebook.csv", &book)],
                ),
                true,
            ),
        );
        m.insert(
            "7:2".into(),
            (
                email("someone@example.com", "hello", &[("tradebook.csv", &book)]),
                false,
            ),
        );
        m.insert(
            "7:3".into(),
            (
                email("asha@example.com", "again", &[("copy.csv", &book)]),
                true,
            ),
        );
        m.insert(
            "7:4".into(),
            (
                email(
                    "asha@example.com",
                    "odd",
                    &[("odd.csv", b"nothing,here\n1,2\n")],
                ),
                true,
            ),
        );
    }

    // A dry run changes nothing.
    let dry = w.check.check(true).expect("dry run");
    assert!(dry.dry_run);
    assert_eq!(dry.ignored, 1);
    says_what_was_ignored(&dry);
    let statuses: Vec<&str> = dry.files.iter().map(|f| f.status.as_str()).collect();
    assert_eq!(statuses, ["saved", "duplicate", "waiting"]);
    assert!(
        dry.files
            .iter()
            .all(|f| f.id.is_none() && f.batch_id.is_none())
    );
    assert_eq!(
        w.store.read(|r| r.inbox_files(None)).expect("read").len(),
        0
    );
    assert_eq!(
        w.backups.0.load(Ordering::SeqCst),
        0,
        "a dry run takes no backup"
    );

    let done = w.check.check(false).expect("check");
    let saved = &done.files[0];
    assert_eq!((saved.status.as_str(), saved.member_id), ("saved", Some(1)));
    assert!(saved.added > 0 && saved.batch_id.is_some() && !saved.new.is_empty());
    assert_eq!(done.files[2].reasons, ["did not recognise this statement"]);
    assert_eq!(
        w.backups.0.load(Ordering::SeqCst),
        1,
        "one backup before the first save"
    );
    assert_eq!(
        w.told.0.lock().expect("lock").as_slice(),
        ["1 file is waiting for you. See the Imports page."]
    );

    // Read emails are not read again; the waiting one is.
    let again = w.check.check(false).expect("again");
    assert_eq!(
        again
            .files
            .iter()
            .map(|f| f.status.as_str())
            .collect::<Vec<_>>(),
        ["waiting"]
    );
    let waiting = w.check.files(Some("waiting")).expect("files");
    assert_eq!(waiting.len(), 1);
    let id = waiting[0].id.expect("id");
    assert!(
        matches!(w.check.approve(id, None), Err(ServiceError::Conflict(_))),
        "cannot be read yet"
    );
    let dismissed = w.check.dismiss(id).expect("dismiss");
    assert_eq!(dismissed.status, "dismissed");
    assert!(matches!(
        w.check.dismiss(id),
        Err(ServiceError::Conflict(_))
    ));
    let last = w.check.check(false).expect("last");
    assert!(last.files.is_empty(), "every email is read now");
}

#[test]
fn a_dismissed_file_can_be_brought_back() {
    let _turn = turn();
    let w = world();
    w.mail.0.lock().expect("lock").insert(
        "7:1".into(),
        (
            email(
                "asha@example.com",
                "odd",
                &[("odd.csv", b"nothing,here\n1,2\n")],
            ),
            true,
        ),
    );
    let checked = || w.check.check(false).expect("check").files;
    let id = checked()[0].id.expect("id");
    assert!(matches!(
        w.check.restore(id),
        Err(ServiceError::Conflict(_))
    ));
    w.check.dismiss(id).expect("dismiss");
    assert!(checked().is_empty(), "its email is read");
    assert_eq!(w.check.restore(id).expect("restore").status, "waiting");
    // Its email is read again, and the file tried again.
    let again = checked();
    assert_eq!(
        (again[0].id, again[0].status.as_str()),
        (Some(id), "waiting")
    );
    assert!(matches!(
        w.check.restore(99),
        Err(ServiceError::NotFound(_))
    ));
}

#[test]
fn settings_and_reminders() {
    let w = world();
    let inbox = w.check.inbox();
    let bad = SettingsUpdate {
        app_password: Some("hunter2".into()),
        ..SettingsUpdate::default()
    };
    assert!(matches!(
        inbox.save_settings(bad, date(2026, 12, 20)),
        Err(ServiceError::Invalid(_))
    ));
    let bad = SettingsUpdate {
        birth_dates: [(1, date(2030, 1, 1))].into(),
        ..SettingsUpdate::default()
    };
    assert!(matches!(
        inbox.save_settings(bad, date(2026, 12, 20)),
        Err(ServiceError::Invalid(_))
    ));
    let bad = SettingsUpdate {
        member_addresses: [(9, vec!["x@example.com".into()])].into(),
        ..SettingsUpdate::default()
    };
    assert_eq!(
        inbox
            .save_settings(bad, date(2026, 12, 20))
            .expect_err("unknown"),
        ServiceError::Invalid("There is no member with ID 9.".into())
    );
    let good = SettingsUpdate {
        address: Some(" Stmts@Example.com ".into()),
        app_password: Some("abcd efgh ijkl mnop".into()),
        birth_dates: [(1, date(1990, 1, 1))].into(),
        member_addresses: [(
            1,
            vec!["asha@example.com".into(), "ASHA@example.com".into()],
        )]
        .into(),
        ..SettingsUpdate::default()
    };
    let s = inbox
        .save_settings(good, date(2026, 12, 20))
        .expect("saved");
    assert_eq!(s.address.as_deref(), Some("stmts@example.com"));
    assert!(s.app_password_set && !s.cams_password_set);
    assert_eq!(s.members_with_birth_date, [1]);
    assert_eq!(s.member_addresses[&1], ["asha@example.com"]);
    let shown = format!("{s:?}");
    assert!(!shown.contains("abcdefgh"), "no secret in what is shown");
    let _ = APP_PASSWORD;

    assert!(matches!(
        w.check.remind_later(1, "cas", date(2026, 12, 20)),
        Err(ServiceError::Invalid(_))
    ));
    assert!(matches!(
        w.check.remind_later(9, "nps", date(2026, 12, 20)),
        Err(ServiceError::NotFound(_))
    ));
    assert_eq!(
        w.check
            .remind_later(1, "nps", date(2026, 1, 31))
            .expect("hidden"),
        date(2026, 2, 28)
    );
    assert!(inbox.test_connection().expect("test").ok);
}

#[test]
fn the_schedule_runs_what_is_due_and_records_it() {
    use dhan_services::scheduler::{Job, Scheduler};
    let w = world();
    let ran = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&ran);
    let prices: Job = Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let statements: Job = Arc::new(|| Err("the mailbox is not set up yet".into()));
    let s = Scheduler::new(
        Arc::clone(&w.store),
        BTreeMap::from([("prices", prices), ("statements", statements)]),
        Arc::new(Fixed),
        w.told.clone(),
    );
    assert_eq!(s.tick().expect("tick"), ["prices", "statements"]);
    assert_eq!(
        s.tick().expect("tick"),
        ["statements"],
        "prices ran today; a failed check is tried again"
    );
    assert_eq!(ran.load(Ordering::SeqCst), 1);
    let status = s.status().expect("status");
    assert!(status["prices"].last_ok.is_some());
    assert_eq!(
        status["statements"].last_error.as_deref(),
        Some("the mailbox is not set up yet")
    );
    assert!(status["statements"].next.is_some());
    assert!(
        w.told
            .0
            .lock()
            .expect("lock")
            .iter()
            .all(|m| m == "The statement check failed: the mailbox is not set up yet")
    );
    assert!(matches!(s.run("backup"), Err(ServiceError::NotFound(_))));
}

fn share(w: &World, name: &str, isin: &str, member: i64) -> i64 {
    w.store
        .write(|r| {
            records::create_asset(
                r,
                &NewAsset {
                    name: name.into(),
                    member_id: Some(member),
                    identifier: Some(isin.into()),
                    mfapi_scheme_code: None,
                    asset_type: AssetType::StockIn,
                    asset_class: AssetClass::Equity,
                    currency: "INR".into(),
                    is_active: true,
                    notes: None,
                },
            )
        })
        .expect("asset")
        .id
}

fn trade(w: &World, asset: i64, kind: TxnType, on: Date, units: f64) {
    w.store
        .write(|r| {
            records::create_txn(
                r,
                asset,
                &NewTxn {
                    kind,
                    date: on,
                    units: Some(units),
                    price_per_unit: None,
                    forex_rate: None,
                    amount_inr: 1_000.0,
                    charges_inr: 0.0,
                    lot_id: None,
                    notes: None,
                    txn_id: None,
                },
            )
        })
        .expect("trade");
}

#[test]
fn a_demat_difference_goes_once_the_trades_are_here() {
    let _turn = turn();
    let w = world();
    let on =
        |what: &str| format!("{what}, on 31 Oct 2026. Import the tradebook if trades are missing.");
    let short = share(&w, "TITAN", "INE280A01028", 1);
    let sold = share(&w, "WIPRO", "INE075A01022", 1);
    trade(&w, short, TxnType::Buy, date(2025, 12, 1), 50.0);
    trade(&w, sold, TxnType::Buy, date(2025, 12, 1), 8.0);
    let said = [
        on("TITAN: 71 in the demat account, 50 in the tracker"),
        on(
            "HAVELLS INDIA LTD (INE176B01034): 5 in the demat account, none in the tracker under this ISIN",
        ),
        on("WIPRO: none in the demat account, 8 in the tracker"),
        "Something else about the statement".to_owned(),
    ];
    w.store
        .write(|r| {
            r.save_inbox_file(&InboxFile {
                id: 0,
                message_key: "made-up".into(),
                digest: "made-up".into(),
                filename: "demat.pdf".into(),
                sender: "someone@example.com".into(),
                subject: "Statement".into(),
                received_at: None,
                kind: Some("cdsl".into()),
                member_id: Some(1),
                status: "matched".into(),
                reasons: said.to_vec(),
                added: 0,
                matched: 1,
                batch_id: None,
                updated_at: Fixed.now(),
            })
            .map_err(ServiceError::from)
        })
        .expect("file");
    let shown = || w.check.files(None).expect("files")[0].reasons.clone();
    assert_eq!(shown(), said, "nothing changed yet");

    // Part of what is missing: the line says how many there are now.
    trade(&w, short, TxnType::Buy, date(2026, 3, 24), 10.0);
    assert_eq!(
        shown()[0],
        on("TITAN: 71 in the demat account, 60 in the tracker")
    );
    // A trade after the statement's day settles nothing.
    trade(&w, short, TxnType::Buy, date(2026, 12, 1), 11.0);
    assert_eq!(
        shown()[0],
        on("TITAN: 71 in the demat account, 60 in the tracker")
    );

    trade(&w, short, TxnType::Buy, date(2026, 3, 25), 11.0);
    trade(&w, sold, TxnType::Sell, date(2026, 5, 4), 8.0);
    let missing = share(&w, "HAVELLS", "INE176B01034", 1);
    trade(&w, missing, TxnType::Buy, date(2026, 6, 1), 5.0);
    assert_eq!(shown(), ["Something else about the statement"]);
    // The record itself stays as the statement was read.
    let kept = w.store.read(|r| r.inbox_files(None)).expect("read");
    assert_eq!(kept[0].reasons, said);
}
