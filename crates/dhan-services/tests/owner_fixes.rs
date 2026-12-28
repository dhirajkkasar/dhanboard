//! Behaviours of the Python app the owner asked to have fixed (docs/migration-log.md, "Python
//! behaviour to confirm with the owner"), each by its item number there.

use std::sync::{Arc, Mutex};

use dhan_domain::{AssetClass, AssetType, Compounding, DepositType, Paise, TxnType};
use dhan_ports::{Clock, CorpActionFeed, CorpNotice, LossType, Repos, Store};
use dhan_services::ServiceError;
use dhan_services::corp_actions::{CorpActions, NoticeCache};
use dhan_services::inbox::summary::safe;
use dhan_services::records::{
    self, AssetChange, DepositChange, EntryRules, NewAsset, NewDeposit, NewTxn, TxnChange,
};
use dhan_services::tax::TaxService;
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::{Date, date};

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        "2026-12-20T06:30:00Z".parse().expect("time")
    }
    fn today(&self) -> Date {
        date(2026, 12, 20)
    }
}

fn store() -> Arc<SqliteStore> {
    let s = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ));
    write(&s, |r| records::create_member(r, "ABCPE1234F", "Asha")).expect("member");
    s
}

fn write<T>(
    s: &SqliteStore,
    work: impl FnOnce(&mut dyn Repos) -> Result<T, ServiceError>,
) -> Result<T, ServiceError> {
    s.write(work)
}

fn asset(s: &SqliteStore, name: &str, asset_type: AssetType, identifier: Option<&str>) -> i64 {
    write(s, |r| {
        records::create_asset(
            r,
            &NewAsset {
                name: name.into(),
                member_id: Some(1),
                identifier: identifier.map(str::to_owned),
                mfapi_scheme_code: None,
                asset_type,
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

fn txn(kind: TxnType, on: Date, amount: f64, units: f64) -> NewTxn {
    NewTxn {
        kind,
        date: on,
        units: Some(units),
        price_per_unit: None,
        forex_rate: None,
        amount_inr: amount,
        charges_inr: 0.0,
        txn_id: None,
        lot_id: None,
        notes: None,
    }
}

fn is<T: std::fmt::Debug>(r: &Result<T, ServiceError>, kind: &str) -> bool {
    let got = match r {
        Err(ServiceError::Invalid(_)) => "invalid",
        Err(ServiceError::Forbidden(_)) => "forbidden",
        Err(ServiceError::Duplicate(_)) => "duplicate",
        Err(ServiceError::NeedsConfirmation(_)) => "confirm",
        Ok(_) => "ok",
        _ => "other",
    };
    got == kind
}

#[test]
fn item_7_a_loss_typed_from_a_filed_return_is_kept() {
    let s = store();
    let a = asset(&s, "MADEUPSHARE", AssetType::StockIn, None);
    write(&s, |r| {
        records::create_txn(r, a, &txn(TxnType::Buy, date(2025, 5, 2), 10_000.0, 10.0))?;
        records::create_txn(r, a, &txn(TxnType::Sell, date(2025, 8, 1), 6_000.0, 10.0))
    })
    .expect("sold at a loss");
    let tax = TaxService::new(Arc::clone(&s), Arc::new(Fixed));
    tax.summary("2025-26", Some(1)).expect("page");
    let worked_out = s
        .read(|r| r.loss(1, "2025-26", LossType::Stcl))
        .expect("read")
        .expect("recorded");
    assert!(worked_out.amount_inr > 0.0);
    // The person types the figure of the return they filed.
    write(&s, |r| {
        Ok(r.set_loss(
            1,
            "2025-26",
            LossType::Stcl,
            1_234.0,
            "2033-34",
            Some("2026-07-31"),
        )?)
    })
    .expect("typed");
    tax.summary("2025-26", Some(1)).expect("page again");
    let kept = s
        .read(|r| r.loss(1, "2025-26", LossType::Stcl))
        .expect("read")
        .expect("kept");
    assert!((kept.amount_inr - 1_234.0).abs() < 1e-9, "{kept:?}");
}

#[test]
fn item_8_a_new_kind_turns_the_amount_and_the_id() {
    let s = store();
    let a = asset(&s, "MADEUPSHARE", AssetType::StockIn, None);
    let buy = write(&s, |r| {
        records::create_txn(r, a, &txn(TxnType::Buy, date(2025, 5, 2), 10_000.0, 10.0))
    })
    .expect("buy");
    assert_eq!(buy.amount, Paise(-1_000_000));
    let change = TxnChange {
        kind: Some(TxnType::Sell),
        ..TxnChange::default()
    };
    let sold = write(&s, |r| records::update_txn(r, a, buy.id, &change)).expect("changed");
    assert_eq!(sold.amount, Paise(1_000_000), "money received is positive");
    assert_eq!(
        sold.txn_id,
        records::txn_id_for(
            a,
            TxnType::Sell,
            date(2025, 5, 2),
            Paise(1_000_000),
            Some(10.0)
        )
    );
    // An imported transaction keeps the ID its statement gave it.
    let imported = write(&s, |r| {
        records::create_txn(
            r,
            a,
            &NewTxn {
                txn_id: Some("made-up-statement-id".into()),
                ..txn(TxnType::Buy, date(2025, 6, 2), 500.0, 1.0)
            },
        )
    })
    .expect("imported");
    let changed = write(&s, |r| {
        records::update_txn(
            r,
            a,
            imported.id,
            &TxnChange {
                amount_inr: Some(600.0),
                ..TxnChange::default()
            },
        )
    })
    .expect("changed");
    assert_eq!(changed.txn_id, "made-up-statement-id");
}

fn deposit() -> NewDeposit {
    NewDeposit {
        bank: "Made-up Co-op Bank".into(),
        fd_type: DepositType::Fd,
        principal_inr: 100_000.0,
        interest_rate_pct: 7.0,
        compounding: Compounding::Quarterly,
        start_date: date(2025, 1, 1),
        maturity_date: date(2027, 1, 1),
        maturity_amount_inr: None,
        is_matured: false,
        tds_applicable: true,
        notes: None,
    }
}

#[test]
fn item_9_deposit_terms_are_checked() {
    let s = store();
    let fd = asset(&s, "Made-up FD", AssetType::Fd, None);
    let share = asset(&s, "MADEUPSHARE", AssetType::StockIn, None);
    for (bad, why) in [
        (
            NewDeposit {
                maturity_date: date(2024, 1, 1),
                ..deposit()
            },
            "matures before it starts",
        ),
        (
            NewDeposit {
                principal_inr: 0.0,
                ..deposit()
            },
            "no principal",
        ),
        (
            NewDeposit {
                interest_rate_pct: 0.0,
                ..deposit()
            },
            "no interest",
        ),
        (
            NewDeposit {
                interest_rate_pct: 700.0,
                ..deposit()
            },
            "a rate no deposit pays",
        ),
        (
            NewDeposit {
                fd_type: DepositType::Rd,
                ..deposit()
            },
            "an RD's terms on an FD",
        ),
    ] {
        assert!(
            is(
                &write(&s, |r| records::create_deposit(r, fd, &bad)),
                "invalid"
            ),
            "{why}"
        );
    }
    assert!(is(
        &write(&s, |r| records::create_deposit(r, share, &deposit())),
        "invalid"
    ));
    write(&s, |r| records::create_deposit(r, fd, &deposit())).expect("sound terms");
    let back = DepositChange {
        maturity_date: Some(date(2024, 6, 1)),
        ..DepositChange::default()
    };
    assert!(is(
        &write(&s, |r| records::update_deposit(r, fd, &back)),
        "invalid"
    ));
}

#[test]
fn items_10_and_22_a_holding_is_checked_as_it_is_and_as_it_will_be() {
    let s = store();
    let rules = EntryRules {
        mailbox_ready: false,
        off: false,
    };
    let fd = asset(&s, "Made-up FD", AssetType::Fd, None);
    write(&s, |r| {
        records::create_deposit(
            r,
            fd,
            &NewDeposit {
                bank: "HDFC Bank".into(),
                ..deposit()
            },
        )
    })
    .expect("terms");
    // Its bank's advice is imported: a change that sends no bank is refused too.
    assert!(is(
        &write(&s, |r| rules.allow_change(r, fd, true, None)),
        "forbidden"
    ));
    // A gold holding given a gold ETF's ISIN is the demat statement's to bring.
    let gold = asset(&s, "Made-up gold", AssetType::Gold, None);
    let to_etf = AssetChange {
        identifier: Some("INF000000000".into()),
        ..AssetChange::default()
    };
    let after = write(&s, |r| {
        rules.allow_change(r, gold, true, None)?;
        records::update_asset(r, gold, &to_etf)?;
        rules.allow_change(r, gold, true, None)
    });
    assert!(is(&after, "forbidden"));
}

/// Notices for every symbol asked, and the symbols asked.
#[derive(Default)]
struct Feed(Mutex<Vec<String>>);

impl CorpActionFeed for Feed {
    fn notices(&self, symbol: &str, from: Date, _to: Date) -> Vec<CorpNotice> {
        self.0.lock().expect("lock").push(symbol.to_owned());
        vec![CorpNotice {
            ex_date: from,
            subject: "Bonus 1:1".into(),
        }]
    }
}

#[test]
fn item_11_nse_notices_are_for_indian_shares_only() {
    let s = store();
    let adr = asset(&s, "INFY", AssetType::StockUs, Some("US4567881085"));
    write(&s, |r| {
        records::create_txn(r, adr, &txn(TxnType::Buy, date(2025, 5, 2), 1_000.0, 10.0))
    })
    .expect("bought");
    let feed = Feed::default();
    let cache = NoticeCache::default();
    let corp = CorpActions {
        feed: &feed,
        cache: &cache,
        today: date(2026, 12, 20),
    };
    let done = write(&s, |r| {
        let a = r.asset(adr)?.expect("asset");
        corp.process_asset(r, &a)
            .map_err(|e| ServiceError::Failed(e.to_string()))
    })
    .expect("processed");
    assert_eq!(done, dhan_services::corp_actions::CorpResult::default());
    assert!(feed.0.lock().expect("lock").is_empty(), "NSE never asked");
}

#[test]
fn item_18_the_email_masks_every_account_number_and_file_name() {
    for (said, shown) in [
        ("Account ****5678 is not known", "Account … is not known"),
        ("Card 1111 0000 1111 0000 differs", "Card … differs"),
        ("Account SB12345678 differs", "Account … differs"),
        (
            "CAS_ABCDE1234F_2026.pdf could not be read",
            "a file could not be read",
        ),
        ("pan abcde1234f is unknown", "pan the PAN is unknown"),
        ("Folio 1234567/89 differs", "Folio … differs"),
        // What the email still says.
        (
            "GOLDBEES: 710 in the demat account",
            "GOLDBEES: 710 in the demat account",
        ),
        ("₹1,23,456 for 2025-26", "₹1,23,456 for 2025-26"),
        (
            "Tax 2025 of ₹12,34,56,789 for FY 2025-2026",
            "Tax 2025 of ₹12,34,56,789 for FY 2025-2026",
        ),
        (
            "matures on 25 Mar 2026, 2026-03-31",
            "matures on 25 Mar 2026, 2026-03-31",
        ),
        (
            "Max 10 units of INE467B01029",
            "Max 10 units of INE467B01029",
        ),
        ("Account XX-1234 differs", "Account … differs"),
        ("Card XXXX XXXX 1234 differs", "Card … differs"),
        ("1234 56XX XXXX 7890 differs", "… differs"),
        ("*7777 and X7777", "… and …"),
        (
            "pan ABCDE 1234 F and ABCDE-1234-F",
            "pan the PAN and the PAN",
        ),
        ("ABCDE12345678 is unknown", "… is unknown"),
        ("paid to asha123@ybl", "paid to …"),
        ("Account 1234 and folio 123/45", "Account … and folio …"),
    ] {
        assert_eq!(safe(said), shown, "{said}");
    }
}

#[test]
fn item_13_a_price_of_zero_or_below_is_no_price() {
    use dhan_services::market::Quote;
    use dhan_services::market::feeds::price_paise;
    let quote = |price_inr| Quote {
        price_inr,
        source: "mfapi",
    };
    assert_eq!(price_paise(&quote(0.0)), None);
    assert_eq!(price_paise(&quote(-1.0)), None);
    assert_eq!(price_paise(&quote(12.34)), Some(Paise(1234)));
}

#[test]
fn item_20_a_filed_return_is_never_written_over() {
    use dhan_services::itr::{ItrArchive, ItrService};
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference");
    let doc: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(base.join("itr_service/steps.json")).expect("steps"),
    )
    .expect("json");
    let step = doc["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .find(|s| s["step"] == "import_filed" && s.get("result").is_some())
        .expect("a filed return");
    let member = step["member_id"].as_i64().expect("member");
    let dir = std::env::temp_dir().join(format!("dhan-owner-fixes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    std::fs::copy(base.join("tax/household.sqlite"), dir.join("py.sqlite")).expect("copied");
    dhan_store::migrate_from_python(&dir.join("py.sqlite"), &dir.join("db")).expect("migrated");
    let store = Arc::new(SqliteStore::new(
        Database::open(&dir.join("db")).expect("opened"),
        Arc::new(Fixed),
    ));
    let itr = ItrService::new(
        Arc::clone(&store),
        Arc::new(Fixed),
        None,
        ItrArchive::default(),
    );
    let file = |d: &serde_json::Value| serde_json::to_vec(d).expect("file");

    let (first, _) = itr
        .import_filed(member, &file(&step["document"]))
        .expect("filed");
    let (again, _) = itr
        .import_filed(member, &file(&step["document"]))
        .expect("the same file again");
    assert_eq!((again.id, again.revision), (first.id, first.revision));

    let mut other = step["document"].clone();
    other["ITR"]["ITR2"]["PartA_GEN1"]["PersonalInfo"]["Address"]["LocalityOrArea"] =
        "Another Nagar".into();
    assert!(matches!(
        itr.import_filed(member, &file(&other)),
        Err(ServiceError::Conflict(_))
    ));
    let kept = store
        .read(|r| r.itr_return(first.id))
        .expect("read")
        .expect("kept");
    assert_eq!(
        kept.output_json, first.output_json,
        "the first stays as filed"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
