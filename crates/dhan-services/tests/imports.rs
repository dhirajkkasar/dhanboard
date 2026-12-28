//! The import service's guards: notices it refuses, a commit that can run once, risks that
//! must be accepted, members that must exist.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dhan_domain::{Member, Pan};
use dhan_importers::ImportOptions;
use dhan_ports::{Backup, Clock, CorpActionFeed, CorpNotice, Store};
use dhan_services::ServiceError;
use dhan_services::corp_actions::{CorpAction, looks_like_symbol, parse_notices};
use dhan_services::imports::{FileToRead, ImportService};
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

/// Counts what it is asked; has a notice Python fails on for one share.
#[derive(Default)]
struct Feed {
    asked: AtomicUsize,
}

impl CorpActionFeed for Feed {
    fn notices(&self, symbol: &str, _from: Date, _to: Date) -> Vec<CorpNotice> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if symbol == "TCS" {
            vec![CorpNotice {
                ex_date: date(2023, 6, 15),
                subject: "Bonus 1:0".into(),
            }]
        } else {
            Vec::new()
        }
    }
}

struct Backups {
    ok: bool,
    taken: AtomicUsize,
}

impl Backup for Backups {
    fn take(&self) -> Result<(), String> {
        self.taken.fetch_add(1, Ordering::SeqCst);
        if self.ok {
            Ok(())
        } else {
            Err("disk full".into())
        }
    }
}

const TRADEBOOK: &[u8] =
    include_bytes!("../../../tools/parity/reference/csv/zerodha_tradebook.csv");

fn service(backup_ok: bool) -> (ImportService<SqliteStore>, Arc<Feed>, Arc<Backups>) {
    let store = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ));
    store
        .write(|r| {
            r.create_member(&Member {
                id: 0,
                pan: "ABCDE1234F".parse::<Pan>().expect("pan"),
                name: "Asha".into(),
                is_default: true,
            })?;
            Ok::<_, dhan_ports::RepoError>(())
        })
        .expect("member");
    let feed = Arc::new(Feed::default());
    let backups = Arc::new(Backups {
        ok: backup_ok,
        taken: AtomicUsize::new(0),
    });
    let svc = ImportService::new(store, Arc::new(Fixed), None, feed.clone(), backups.clone());
    (svc, feed, backups)
}

fn tradebook(member_id: Option<i64>) -> FileToRead<'static> {
    FileToRead {
        source: "zerodha",
        format: "csv",
        content: TRADEBOOK,
        member_id,
        options: ImportOptions {
            filename: "tradebook.csv".into(),
            user_inputs: None,
        },
        subject: None,
    }
}

#[test]
fn notices_with_unusable_figures_are_refused() {
    for bad in [
        "Bonus 1:0",
        "Split From Rs 0 To Rs 1",
        "Sub-Division From Rs 10 To Rs 0",
        "Bonus 5000:1",
        "Split From Rs 1.2.3 To Rs 1",
        "Dividend Rs 99999999 Per Share",
    ] {
        assert!(parse_notices(bad).is_err(), "{bad}");
    }
    assert_eq!(
        parse_notices("Bonus 1:1").expect("ok"),
        vec![CorpAction::Bonus(1.0)]
    );
    assert_eq!(
        parse_notices("Bonus 1:2 And Dividend - Rs 2 Per Share").expect("ok"),
        vec![CorpAction::Bonus(0.5), CorpAction::Dividend(2.0)]
    );
    assert!(
        parse_notices("Buyback").expect("ok").is_empty(),
        "not handled"
    );
}

#[test]
fn only_names_that_can_be_symbols_are_asked_about() {
    assert!(looks_like_symbol("M&M"));
    assert!(looks_like_symbol("MCDOWELL-N"));
    assert!(!looks_like_symbol("Alpha Growth Fund"));
    assert!(!looks_like_symbol(""));
    assert!(!looks_like_symbol(&"A".repeat(21)));
}

#[test]
fn a_preview_commits_once_and_only_after_a_backup() {
    let (svc, feed, backups) = service(true);
    let preview = svc.preview(&tradebook(Some(1))).expect("preview");
    assert!(
        feed.asked.load(Ordering::SeqCst) > 0,
        "notices are read with the preview"
    );
    let asked = feed.asked.load(Ordering::SeqCst);
    let done = svc
        .commit(&preview.preview_id, true)
        .expect("commit")
        .expect("kept");
    assert_eq!(done.inserted, 5);
    assert_eq!(
        feed.asked.load(Ordering::SeqCst),
        asked,
        "no notice is read while saving"
    );
    assert_eq!(backups.taken.load(Ordering::SeqCst), 1);
    assert!(
        svc.commit(&preview.preview_id, true)
            .expect("second")
            .is_none()
    );
}

#[test]
fn risks_must_be_accepted_and_a_failed_backup_saves_nothing() {
    let (svc, _, _) = service(false);
    let preview = svc.preview(&tradebook(Some(1))).expect("preview");
    if !preview.risks.is_empty() {
        assert!(matches!(
            svc.commit(&preview.preview_id, false),
            Err(ServiceError::NeedsConfirmation(_))
        ));
    }
    assert!(matches!(
        svc.commit(&preview.preview_id, true),
        Err(ServiceError::BackupFailed(_))
    ));
    assert!(
        svc.pending(&preview.preview_id).is_some(),
        "kept to try again"
    );
    assert!(svc.batches(None).expect("list").is_empty(), "nothing saved");
}

#[test]
fn an_unknown_member_is_not_found() {
    let (svc, _, _) = service(true);
    assert!(matches!(
        svc.preview(&tradebook(Some(9))),
        Err(ServiceError::NotFound(_))
    ));
}

#[test]
fn a_bad_notice_fails_the_daily_job_but_not_an_import() {
    let (svc, _, _) = service(true);
    let preview = svc.preview(&tradebook(Some(1))).expect("preview");
    svc.commit(&preview.preview_id, true)
        .expect("commit")
        .expect("kept");
    assert!(matches!(
        svc.corp_actions_all(),
        Err(ServiceError::Failed(_))
    ));
}

#[test]
fn a_file_for_nobody_never_fills_a_members_holding() {
    // Python matched every member's holdings, so rows could land in someone's holding
    // (migration log item 12).
    let store = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ));
    let asha = store
        .write(|r| {
            let m = r.create_member(&Member {
                id: 0,
                pan: "ABCDE1234F".parse::<Pan>().expect("pan"),
                name: "Asha".into(),
                is_default: true,
            })?;
            let a = r.create_asset(&dhan_domain::Asset {
                id: 0,
                member_id: Some(m.id),
                name: "TCS".into(),
                identifier: Some("INE467B01029".into()),
                mfapi_scheme_code: None,
                scheme_category: None,
                asset_type: dhan_domain::AssetType::StockIn,
                asset_class: dhan_domain::AssetClass::Equity,
                currency: "INR".into(),
                is_active: true,
                notes: None,
            })?;
            Ok::<_, dhan_ports::RepoError>(a.id)
        })
        .expect("Asha's TCS");
    let backups = Arc::new(Backups {
        ok: true,
        taken: AtomicUsize::new(0),
    });
    let svc = ImportService::new(
        Arc::clone(&store),
        Arc::new(Fixed),
        None,
        Arc::new(Feed::default()),
        backups,
    );
    let preview = svc.preview(&tradebook(None)).expect("preview");
    svc.commit(&preview.preview_id, true)
        .expect("commit")
        .expect("kept");
    let (mine, nobodys) = store
        .read(|r| {
            let mine = r.txns_of_asset(asha)?.len();
            let tcs: Vec<_> = r
                .assets(&dhan_ports::AssetFilter::default())?
                .into_iter()
                .filter(|a| a.name == "TCS" && a.member_id.is_none())
                .collect();
            Ok::<_, dhan_ports::RepoError>((mine, tcs.len()))
        })
        .expect("read");
    assert_eq!(mine, 0, "Asha's holding is left alone");
    assert_eq!(nobodys, 1, "the rows go to a holding of nobody's");
    // What every step of an import reads, the statements' matching of earlier rows included.
    let p = store.read(|r| r.portfolio()).expect("portfolio");
    let for_nobody = dhan_services::imports::holdings_for(&p, None);
    assert_ne!(for_nobody.len(), 0);
    assert!(for_nobody.iter().all(|a| a.member_id.is_none()));
    let for_asha = dhan_services::imports::holdings_for(&p, Some(1));
    assert_eq!(for_asha.iter().map(|a| a.id).collect::<Vec<_>>(), [asha]);
}
