//! The portfolio view (the Python app's `PortfolioReader`, `test_portfolio_reader.py`), the
//! trial copy an import is tried on (`workspace.py`), and the count of queries pages keep to.

use std::sync::Arc;

use dhan_domain::{
    Asset, AssetClass, AssetType, Compounding, DepositType, Instrument, Paise, Txn, TxnType,
};
use dhan_ports::{
    AssetFilter, Clock, Deposit, Goal, GoalAllocation, Price, RepoError, Repos, Store, TrialCopy,
    Valuation,
};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::date;

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
    }
}

fn store() -> SqliteStore {
    SqliteStore::new(
        Database::open_in_memory().expect("database"),
        Arc::new(Fixed),
    )
}

fn write<T>(db: &SqliteStore, work: impl FnOnce(&mut dyn Repos) -> Result<T, RepoError>) -> T {
    db.write(work).expect("written")
}

fn holding(name: &str, kind: AssetType, active: bool, member_id: Option<i64>) -> Asset {
    Asset {
        id: 0,
        member_id,
        name: name.into(),
        identifier: Some(name.into()),
        mfapi_scheme_code: None,
        scheme_category: None,
        asset_type: kind,
        asset_class: AssetClass::Equity,
        currency: "INR".into(),
        is_active: active,
        notes: None,
    }
}

fn buy(asset_id: i64, txn_id: String, day: jiff::civil::Date) -> Txn {
    Txn {
        id: 0,
        txn_id,
        asset_id,
        kind: TxnType::Buy,
        date: day,
        units: Some(1.0),
        price_per_unit: None,
        forex_rate: None,
        amount: Paise(-100),
        charges: Paise(0),
        lot_id: None,
        notes: None,
    }
}

/// Two holdings, one closed, each with two buys on each of two days: the order of a tie
/// decides which lot is sold first.
fn two_assets(db: &SqliteStore) -> [i64; 2] {
    let mut ids = [0; 2];
    for (n, active) in [true, false].into_iter().enumerate() {
        let id = write(db, |r| {
            r.create_asset(&holding(&format!("A{n}"), AssetType::Mf, active, None))
        })
        .id;
        for k in 0..4 {
            write(db, |r| {
                r.create_txn(&buy(id, format!("{n}-{k}"), date(2024, 1, 1 + k / 2)))
            });
        }
        ids[n] = id;
    }
    ids
}

#[test]
fn rows_come_in_the_same_order_as_the_repositories_give_them() {
    let db = store();
    let ids = two_assets(&db);
    let view = db.read(|r| r.portfolio()).expect("read");
    for id in ids {
        let from_repo: Vec<i64> = write(&db, |r| r.txns_of_asset(id))
            .into_iter()
            .map(|t| t.id)
            .collect();
        let from_view: Vec<i64> = view.txns_of(id).iter().map(|t| t.id).collect();
        assert_eq!(from_view, from_repo);
    }
}

#[test]
fn open_and_closed_holdings_are_told_apart() {
    let db = store();
    let [open, closed] = two_assets(&db);
    let view = db.read(|r| r.portfolio()).expect("read");
    let ids = |active| {
        view.holdings(active, None)
            .iter()
            .map(|a| a.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(None), [open, closed]);
    assert_eq!(ids(Some(true)), [open]);
    assert_eq!(ids(Some(false)), [closed]);
    assert_eq!(view.holdings(None, Some(&[])).len(), 0);
}

#[test]
fn an_unknown_asset_has_nothing() {
    let view = store().read(|r| r.portfolio()).expect("read");
    assert!(view.asset(99).is_none());
    assert_eq!(
        (view.txns_of(99).len(), view.valuations_of(99).len()),
        (0, 0)
    );
    assert!(view.price(99).is_none() && view.deposit(99).is_none());
}

#[test]
fn the_rate_of_a_day_is_the_stored_one() {
    let db = store();
    let view = db.read(|r| r.portfolio()).expect("read");
    assert!(
        view.rate_on(Instrument::Epf, date(2021, 4, 1)).is_none(),
        "none stored"
    );
    let mut view = view;
    view.interest_rates.insert(
        Instrument::Epf,
        vec![
            dhan_domain::InterestRate {
                instrument: Instrument::Epf,
                rate_pct: 8.1,
                effective_from: date(2021, 4, 1),
                effective_to: None,
                fy_label: "b".into(),
            },
            dhan_domain::InterestRate {
                instrument: Instrument::Epf,
                rate_pct: 8.5,
                effective_from: date(2020, 4, 1),
                effective_to: Some(date(2021, 3, 31)),
                fy_label: "a".into(),
            },
        ],
    );
    let rate = |d| view.rate_on(Instrument::Epf, d).map(|r| r.rate_pct);
    assert_eq!(rate(date(2019, 1, 1)), None);
    assert_eq!(rate(date(2020, 4, 1)), Some(8.5));
    assert_eq!(rate(date(2021, 3, 31)), Some(8.5));
    assert_eq!(rate(date(2021, 4, 1)), Some(8.1));
    assert_eq!(rate(date(2030, 1, 1)), Some(8.1));
}

/// A household like the Python suite's `test_query_counts`: every kind of holding, `count`
/// times over.
fn household(db: &SqliteStore, count: usize) {
    write(db, |r| {
        let goal = r
            .create_goal(&Goal {
                id: 0,
                name: "House".into(),
                target_amount: Paise(1),
                target_date: date(2040, 1, 1),
                assumed_return_pct: 12.0,
                monthly_contribution: Paise(0),
                notes: None,
            })?
            .id;
        for n in 0..count {
            let fund = r
                .create_asset(&holding(&format!("F{n}"), AssetType::Mf, true, None))?
                .id;
            r.create_txn(&buy(fund, format!("F{n}"), date(2024, 5, 1)))?;
            r.set_price(
                fund,
                &Price {
                    price: Paise(15_000),
                    fetched_at: Timestamp::UNIX_EPOCH,
                    source: None,
                    is_stale: false,
                },
            )?;
            let fd = r
                .create_asset(&holding(&format!("D{n}"), AssetType::Fd, true, None))?
                .id;
            r.create_deposit(&Deposit {
                asset_id: fd,
                bank: "B".into(),
                fd_type: DepositType::Fd,
                principal: Paise(1),
                interest_rate_pct: 7.0,
                compounding: Compounding::Quarterly,
                start_date: date(2025, 1, 1),
                maturity_date: date(2099, 1, 1),
                maturity_amount: None,
                is_matured: false,
                tds_applicable: true,
                notes: None,
            })?;
            let ppf = r
                .create_asset(&holding(&format!("P{n}"), AssetType::Ppf, true, None))?
                .id;
            r.create_valuation(&Valuation {
                id: 0,
                asset_id: ppf,
                date: date(2025, 4, 1),
                value: Paise(5),
                source: "manual".into(),
                notes: None,
            })?;
            r.create_allocation(&GoalAllocation {
                id: 0,
                goal_id: goal,
                asset_id: fund,
                allocation_pct: 50,
            })?;
        }
        Ok(())
    });
}

#[test]
fn the_view_reads_each_table_once_however_many_holdings_there_are() {
    let mut reads = Vec::new();
    for count in [2, 20] {
        let db = store();
        household(&db, count);
        let before = db.reads();
        let view = db.read(|r| r.portfolio()).expect("read");
        reads.push(db.reads() - before);
        assert_eq!(view.assets.len(), 3 * count);
        assert_eq!(view.prices.len(), count);
        assert_eq!(view.deposits.len(), count);
        assert_eq!(view.allocations_of_goal(view.goals[0].id).len(), count);
    }
    assert_eq!(
        reads[0], reads[1],
        "the same queries for 2 holdings as for 20"
    );
    assert!(reads[0] <= 7, "{} queries", reads[0]);
}

#[test]
fn a_trial_copy_starts_as_the_store_is_and_its_changes_stay_in_it() {
    let db = store();
    household(&db, 2);
    let trial = db.trial_copy().expect("copied");
    let count = |s: &SqliteStore| write(s, |r| r.assets(&AssetFilter::default())).len();
    assert_eq!(count(&trial), 6);
    write(&trial, |r| {
        r.create_asset(&holding("Trial", AssetType::Mf, true, None))
    });
    assert_eq!((count(&trial), count(&db)), (7, 6));
    // The copy keeps the database's rules.
    assert!(
        trial
            .write(|r| r.create_txn(&buy(999, "nowhere".into(), date(2025, 1, 1))))
            .is_err()
    );
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("dhan-portfolio-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    dir.join("dhanboard.db")
}

#[test]
fn the_view_carries_the_rates_kept_in_the_database_each_under_its_own_instrument() {
    let path = scratch("rates");
    drop(Database::open(&path).expect("made"));
    let rates = r#"[
        {"instrument": "PPF", "rate_pct": 7.1, "effective_from": "2018-04-01", "effective_to": null, "fy_label": "c"},
        {"instrument": "EPF", "rate_pct": 8.5, "effective_from": "2020-04-01", "effective_to": "2021-03-31", "fy_label": "a"},
        {"instrument": "EPF", "rate_pct": 8.1, "effective_from": "2021-04-01", "effective_to": null, "fy_label": "b"}
    ]"#;
    rusqlite::Connection::open(&path)
        .expect("opened")
        .execute(
            "INSERT INTO settings (key, value) VALUES ('interest_rates', ?1)",
            [rates],
        )
        .expect("stored");
    let db = SqliteStore::new(Database::open(&path).expect("opened"), Arc::new(Fixed));
    let view = db.read(|r| r.portfolio()).expect("read");
    let rate = |i, d| view.rate_on(i, d).map(|r| r.rate_pct);
    assert_eq!(rate(Instrument::Epf, date(2019, 1, 1)), None);
    assert_eq!(rate(Instrument::Epf, date(2021, 3, 31)), Some(8.5));
    assert_eq!(rate(Instrument::Epf, date(2030, 1, 1)), Some(8.1));
    assert_eq!(rate(Instrument::Ppf, date(2021, 3, 31)), Some(7.1));
    for instrument in [Instrument::Epf, Instrument::Ppf] {
        let stored = db
            .read(|r| r.stored_interest_rates(instrument))
            .expect("read");
        assert_eq!(
            stored.as_deref(),
            view.interest_rates.get(&instrument).map(Vec::as_slice)
        );
    }

    // A copy of a database on disk, open in WAL mode, has the same and changes only itself.
    let trial = db.trial_copy().expect("copied");
    assert_eq!(trial.read(|r| r.portfolio()).expect("read"), view);
    write(&trial, |r| {
        r.create_asset(&holding("Trial", AssetType::Mf, true, None))
    });
    assert_eq!(db.read(|r| r.portfolio()).expect("read").assets.len(), 0);
}
