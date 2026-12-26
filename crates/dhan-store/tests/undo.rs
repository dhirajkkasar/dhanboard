//! The undo log: every write to a holding is caught, whichever repository makes it, and an
//! import can be put back exactly, as `app/repositories/row_changes.py` did.

use std::fmt::Write as _;
use std::sync::Arc;

use dhan_domain::{Asset, AssetClass, AssetType, Compounding, DepositType, Paise, Txn, TxnType};
use dhan_ports::{
    CasSnapshot, Clock, Deposit, Goal, GoalAllocation, NewImportBatch, Price, RepoError, Repos,
    Store, Valuation,
};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::date;

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        "2026-12-20T09:30:00Z".parse().expect("time")
    }
}

fn store() -> SqliteStore {
    SqliteStore::new(
        Database::open_in_memory().expect("database"),
        Arc::new(Fixed),
    )
}

fn write<T>(s: &SqliteStore, work: impl FnOnce(&mut dyn Repos) -> Result<T, RepoError>) -> T {
    s.write(work).expect("written")
}

fn fund(name: &str) -> Asset {
    Asset {
        id: 0,
        member_id: None,
        name: name.into(),
        identifier: None,
        mfapi_scheme_code: None,
        scheme_category: None,
        asset_type: AssetType::Fd,
        asset_class: AssetClass::Debt,
        currency: "INR".into(),
        is_active: true,
        notes: None,
    }
}

fn txn(asset_id: i64, id: &str, paise: i64) -> Txn {
    Txn {
        id: 0,
        txn_id: id.into(),
        asset_id,
        kind: TxnType::Contribution,
        date: date(2025, 4, 1),
        units: None,
        price_per_unit: None,
        forex_rate: None,
        amount: Paise(-paise),
        charges: Paise(0),
        lot_id: None,
        notes: None,
    }
}

fn deposit(asset_id: i64) -> Deposit {
    Deposit {
        asset_id,
        bank: "SBI".into(),
        fd_type: DepositType::Fd,
        principal: Paise(100),
        interest_rate_pct: 7.0,
        compounding: Compounding::Quarterly,
        start_date: date(2025, 1, 1),
        maturity_date: date(2026, 1, 1),
        maturity_amount: None,
        is_matured: false,
        tds_applicable: true,
        notes: None,
    }
}

/// Everything held, as text, to compare before and after an undo.
fn everything(s: &SqliteStore) -> String {
    write(s, |r| {
        let assets = r.assets(&dhan_ports::AssetFilter::default())?;
        let mut out = format!("{assets:?}");
        for a in &assets {
            let _ = write!(
                out,
                "{:?}{:?}{:?}{:?}",
                r.txns_of_asset(a.id)?,
                r.valuations_of_asset(a.id)?,
                r.deposit(a.id)?,
                r.latest_cas_snapshot(a.id, None)?
            );
        }
        Ok(out)
    })
}

#[test]
fn every_write_to_a_holding_is_recorded_and_undone() {
    let s = store();
    let kept = write(&s, |r| r.create_asset(&fund("Kept"))).id;
    let old = write(&s, |r| r.create_txn(&txn(kept, "old", 100))).id;
    let gone = write(&s, |r| r.create_txn(&txn(kept, "gone", 200))).id;
    write(&s, |r| r.create_deposit(&deposit(kept)));
    let before = everything(&s);

    let batch = write(&s, |r| {
        r.start_tracking()?;
        // Every kind of write on every tracked table.
        let new = r.create_asset(&fund("New"))?.id;
        r.create_txn(&txn(new, "new", 300))?;
        r.create_valuation(&Valuation {
            id: 0,
            asset_id: kept,
            date: date(2025, 5, 1),
            value: Paise(9),
            source: "manual".into(),
            notes: None,
        })?;
        r.create_cas_snapshot(&CasSnapshot {
            id: 0,
            asset_id: kept,
            date: date(2025, 5, 1),
            closing_units: 1.0,
            nav_price: Paise(1),
            market_value: Paise(1),
            total_cost: Paise(1),
        })?;
        let mut changed = r.txn(old)?.expect("there").row;
        changed.notes = Some("changed".into());
        r.update_txn(&changed)?;
        r.delete_txn(gone)?;
        let mut terms = r.deposit(kept)?.expect("there").row;
        terms.is_matured = true;
        r.update_deposit(&terms)?;
        let mut asset = r.asset(kept)?.expect("there").row;
        asset.notes = Some("touched".into());
        r.update_asset(&asset)?;
        // A price is no change to the holding.
        r.set_price(
            kept,
            &Price {
                price: Paise(5),
                fetched_at: Timestamp::UNIX_EPOCH,
                source: None,
                is_stale: false,
            },
        )?;
        let changes = r.take_changes()?;
        r.create_batch(
            &NewImportBatch {
                source: "test".into(),
                ..Default::default()
            },
            &changes,
        )
    });
    let tables: Vec<(&str, bool, bool)> = batch
        .changes
        .iter()
        .map(|c| (c.table_name.as_str(), c.before.is_some(), c.after.is_some()))
        .collect();
    assert_eq!(
        tables,
        [
            ("assets", false, true),
            ("transactions", false, true),
            ("valuations", false, true),
            ("cas_snapshots", false, true),
            ("transactions", true, true),
            ("transactions", true, false),
            ("deposits", true, true),
            ("assets", true, true),
        ]
    );
    assert_eq!(batch.change_count, 8);
    assert!(batch.changes.iter().all(|c| {
        c.before
            .as_ref()
            .or(c.after.as_ref())
            .is_some_and(|r| !r.contains_key("price_inr"))
    }));

    let saved = write(&s, |r| r.batch(batch.id)).expect("saved");
    assert_eq!(saved.changes, batch.changes);
    assert!(!write(&s, |r| r.changed_since(&saved)));
    write(&s, |r| r.undo_batch(&saved));
    assert_eq!(everything(&s), before);
    // The price looked up meanwhile stays.
    assert_eq!(
        write(&s, |r| r.price(kept)).map(|p| p.price),
        Some(Paise(5))
    );
    assert!(
        write(&s, |r| r.batch(batch.id))
            .expect("there")
            .undone_at
            .is_some()
    );
    // The deleted transaction is back under its own ID.
    assert_eq!(write(&s, |r| r.txn(gone)).expect("back").txn_id, "gone");
}

#[test]
fn rows_changed_and_changed_back_are_no_change() {
    let s = store();
    let a = write(&s, |r| r.create_asset(&fund("A"))).id;
    let changes = write(&s, |r| {
        r.start_tracking()?;
        let mut asset = r.asset(a)?.expect("there").row;
        asset.notes = Some("x".into());
        r.update_asset(&asset)?;
        asset.notes = None;
        r.update_asset(&asset)?;
        r.take_changes()
    });
    assert_eq!(changes.len(), 0);
    // Tracking stopped: later writes are not recorded.
    let later = write(&s, |r| {
        r.start_tracking()?;
        r.take_changes()?;
        r.create_txn(&txn(a, "later", 1))?;
        r.start_tracking()?;
        r.take_changes()
    });
    assert_eq!(later.len(), 0);
}

#[test]
fn an_import_changed_since_or_whose_holding_is_in_use_shows_it() {
    let s = store();
    let a = write(&s, |r| r.create_asset(&fund("A"))).id;
    let import = |s: &SqliteStore| {
        write(s, |r| {
            r.start_tracking()?;
            let new = r.create_asset(&fund("New"))?.id;
            r.create_txn(&txn(new, &format!("t{new}"), 1))?;
            let mut asset = r.asset(a)?.expect("there").row;
            asset.name = format!("A{new}");
            r.update_asset(&asset)?;
            let changes = r.take_changes()?;
            r.create_batch(
                &NewImportBatch {
                    source: "test".into(),
                    ..Default::default()
                },
                &changes,
            )
        })
    };
    // A row edited after the import.
    let first = import(&s);
    let mut asset = write(&s, |r| r.asset(a)).expect("there").row;
    asset.notes = Some("edited".into());
    write(&s, |r| r.update_asset(&asset));
    assert!(write(&s, |r| r.changed_since(&first)));
    // A transaction added by hand to a holding the import made.
    let second = import(&s);
    let new = second.changes[0].row_id;
    assert!(!write(&s, |r| r.changed_since(&second)));
    let by_hand = write(&s, |r| r.create_txn(&txn(new, "by hand", 1))).id;
    assert!(write(&s, |r| r.changed_since(&second)));
    write(&s, |r| r.delete_txn(by_hand));
    assert!(!write(&s, |r| r.changed_since(&second)));
    // A goal share of that holding.
    let goal = write(&s, |r| {
        r.create_goal(&Goal {
            id: 0,
            name: "G".into(),
            target_amount: Paise(1),
            target_date: date(2030, 1, 1),
            assumed_return_pct: 12.0,
            monthly_contribution: Paise(0),
            notes: None,
        })
    })
    .id;
    write(&s, |r| {
        r.create_allocation(&GoalAllocation {
            id: 0,
            goal_id: goal,
            asset_id: new,
            allocation_pct: 10,
        })
    });
    assert!(write(&s, |r| r.changed_since(&second)));
    // A later import on the same holdings, and the last day a source confirmed.
    assert_eq!(write(&s, |r| r.later_on_same_assets(&first)), [second.id]);
}

#[test]
fn imports_are_listed_newest_first_with_the_period_they_confirmed() {
    let s = store();
    let a = write(&s, |r| r.create_asset(&fund("A"))).id;
    for (end, source) in [
        (date(2025, 3, 31), "cas"),
        (date(2025, 6, 30), "cas"),
        (date(2025, 9, 30), "other"),
    ] {
        write(&s, |r| {
            r.start_tracking()?;
            let mut asset = r.asset(a)?.expect("there").row;
            asset.notes = Some(format!("{end}"));
            r.update_asset(&asset)?;
            let changes = r.take_changes()?;
            r.create_batch(
                &NewImportBatch {
                    source: source.into(),
                    period_end: Some(end),
                    ..Default::default()
                },
                &changes,
            )
        });
    }
    let listed: Vec<i64> = write(&s, |r| r.batches(None))
        .into_iter()
        .map(|b| b.id)
        .collect();
    assert_eq!(listed, [3, 2, 1]);
    assert_eq!(
        write(&s, |r| r.latest_period_end(a, "cas")),
        Some(date(2025, 6, 30))
    );
    assert!(write(&s, |r| r.last_saved_at()).is_some());
}

#[test]
fn tracking_ends_with_the_work_that_started_it() {
    let s = store();
    let a = write(&s, |r| r.create_asset(&fund("A"))).id;
    // Started and never taken: the next piece of work records nothing.
    write(&s, |r| r.start_tracking());
    write(&s, |r| r.create_txn(&txn(a, "after", 1)));
    assert!(s.write(|r| r.take_changes()).is_err());
    // A huge page is an empty page.
    assert_eq!(write(&s, |r| r.txns_page(a, u32::MAX, u32::MAX)).len(), 0);
}
