//! The monthly EPF contribution filled in, as Python's `test_epf_auto_contrib_service.py`
//! and `test_epf_recurring.py` check it, on made-up holdings.

use std::sync::Arc;

use dhan_domain::{Asset, AssetClass, AssetType, Paise, Txn, TxnType};
use dhan_ports::{Clock, NewImportBatch, Repos, RowChange, Store};
use dhan_services::ServiceError;
use dhan_services::epf::{ESTIMATE, EpfFill, EpfFillService};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::{Date, date};

const NOTES: [&str; 3] = [
    "Employee Share",
    "Employer Share",
    "Pension Contribution (EPS)",
];
const TAGS: [&str; 3] = ["CONTRIB_EMP", "CONTRIB_ER", "CONTRIB_EPS"];
const ROW: [i64; 3] = [5000, 3750, 1250];
const RAISED: [i64; 3] = [6000, 4500, 1500];

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        "2026-03-25T06:00:00Z".parse().expect("time")
    }
    fn today(&self) -> Date {
        date(2026, 3, 25)
    }
}

fn setup() -> (Arc<SqliteStore>, EpfFillService<SqliteStore>) {
    let store = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ));
    let service = EpfFillService::new(Arc::clone(&store), Arc::new(Fixed));
    (store, service)
}

fn write<T>(s: &SqliteStore, work: impl FnOnce(&mut dyn Repos) -> Result<T, ServiceError>) -> T {
    s.write(work).expect("write")
}

fn epf(s: &SqliteStore, identifier: &str, active: bool) -> i64 {
    write(s, |r| {
        Ok(r.create_asset(&Asset {
            id: 0,
            member_id: None,
            name: format!("EPF {identifier}"),
            identifier: Some(identifier.into()),
            mfapi_scheme_code: None,
            scheme_category: None,
            asset_type: AssetType::Epf,
            asset_class: AssetClass::Debt,
            currency: "INR".into(),
            is_active: active,
            notes: None,
        })?
        .row
        .id)
    })
}

/// A month's shares in rupees, as a passbook gives them; a zero share is left out.
fn month(
    s: &SqliteStore,
    asset_id: i64,
    (y, m): (i16, i8),
    rupees: [i64; 3],
    lot: Option<&str>,
) -> Vec<i64> {
    let day = date(y, m, 1).last_of_month();
    write(s, |r| {
        let mut ids = Vec::new();
        for ((note, tag), amount) in NOTES.iter().zip(TAGS).zip(rupees) {
            if amount == 0 {
                continue;
            }
            let txn_id = format!("test_{asset_id}_{tag}_{day}_{amount}_{}", lot.unwrap_or(""));
            ids.push(
                r.create_txn(&Txn {
                    id: 0,
                    txn_id,
                    asset_id,
                    kind: TxnType::Contribution,
                    date: day,
                    units: None,
                    price_per_unit: None,
                    forex_rate: None,
                    amount: Paise(-amount * 100),
                    charges: Paise(0),
                    lot_id: lot.map(str::to_owned),
                    notes: Some((*note).into()),
                })?
                .row
                .id,
            );
        }
        Ok(ids)
    })
}

/// A passbook import that confirmed the holding up to `end`.
fn passbook(s: &SqliteStore, asset_id: i64, rows: &[i64], end: Date) {
    write(s, |r| {
        let changes: Vec<RowChange> = rows
            .iter()
            .map(|id| RowChange {
                table_name: "transactions".into(),
                row_id: *id,
                asset_id,
                before: None,
                after: Some(serde_json::Map::new()),
            })
            .collect();
        r.create_batch(
            &NewImportBatch {
                source: "epf_pdf".into(),
                period_end: Some(end),
                ..NewImportBatch::default()
            },
            &changes,
        )?;
        Ok(())
    });
}

/// The shares of a month in rupees, each note at most once.
fn shares(s: &SqliteStore, asset_id: i64, (y, m): (i16, i8)) -> [i64; 3] {
    let rows: Vec<Txn> = write(s, |r| Ok(r.txns_of_asset(asset_id)?))
        .into_iter()
        .map(|t| t.row)
        .filter(|t| (t.date.year(), t.date.month()) == (y, m))
        .collect();
    NOTES.map(|n| {
        let found: Vec<&Txn> = rows
            .iter()
            .filter(|t| t.notes.as_deref() == Some(n))
            .collect();
        assert!(found.len() <= 1, "{n} twice in {y}-{m}");
        found.first().map_or(0, |t| -t.amount.0 / 100)
    })
}

fn filled(months: usize, assets: usize, checked: usize) -> EpfFill {
    EpfFill {
        assets_checked: checked,
        assets_updated: assets,
        months_inserted: months,
    }
}

#[test]
fn nothing_to_fill() {
    let (s, service) = setup();
    assert_eq!(service.fill().expect("fill"), filled(0, 0, 0));
    epf(&s, "AB/1234/567", false);
    assert_eq!(
        service.fill().expect("fill"),
        filled(0, 0, 0),
        "a closed EPF is left alone"
    );

    let a = epf(&s, "AB/1234/568", true);
    assert_eq!(
        service.fill().expect("fill"),
        filled(0, 0, 1),
        "no contribution yet"
    );
    month(&s, a, (2026, 2), ROW, None);
    assert_eq!(
        service.fill().expect("fill"),
        filled(0, 0, 1),
        "last month is there"
    );
    let b = epf(&s, "AB/1234/569", true);
    month(&s, b, (2026, 3), ROW, None);
    assert_eq!(
        service.fill().expect("fill"),
        filled(0, 0, 2),
        "this month is there"
    );
}

#[test]
fn missing_months_take_the_last_amounts() {
    let (s, service) = setup();
    let a = epf(&s, "AB/1234/567", true);
    month(&s, a, (2025, 11), ROW, None);
    assert_eq!(service.fill().expect("fill"), filled(3, 1, 1));
    for m in [(2025, 12), (2026, 1), (2026, 2)] {
        assert_eq!(shares(&s, a, m), ROW);
    }
    assert_eq!(shares(&s, a, (2026, 3)), [0; 3]);

    let rows: Vec<Txn> = write(&s, |r| Ok(r.txns_of_asset(a)?))
        .into_iter()
        .map(|t| t.row)
        .filter(|t| t.date == date(2026, 2, 28))
        .collect();
    assert_eq!(rows.len(), 3, "on the last day of the month");
    assert!(rows.iter().all(|t| {
        t.lot_id
            .as_deref()
            .is_some_and(|l| l.starts_with(ESTIMATE) && l.len() == 36)
    }));
    // The ID a passbook or the CLI gives the same row.
    let found =
        write(&s, |r| {
            Ok(r.txn_by_txn_id(
                "epf_36a026f9bd3f64ce9a22eb53b8237b63294f79b75a6beba4f1eb09c979e99b80",
            )?)
        });
    assert_eq!(found.expect("row").row.date, date(2026, 2, 28));

    assert_eq!(
        service.fill().expect("fill"),
        filled(0, 0, 1),
        "a second fill adds nothing"
    );
}

#[test]
fn across_the_new_year_and_without_a_pension_share() {
    let (s, service) = setup();
    let a = epf(&s, "AA/0001/111", true);
    month(&s, a, (2025, 12), ROW, None);
    assert_eq!(
        service.fill_on(date(2026, 2, 15)).expect("fill"),
        filled(1, 1, 1)
    );
    assert_eq!(shares(&s, a, (2026, 1)), ROW);

    let b = epf(&s, "BB/0002/222", true);
    month(&s, b, (2025, 11), [5000, 0, 0], None);
    // In January, up to December: one month, though without a pension share it is two rows
    // (Python counted rows over three, so none: migration log item 19).
    assert_eq!(
        service.fill_on(date(2026, 1, 15)).expect("fill"),
        filled(1, 1, 2)
    );
    assert_eq!(
        shares(&s, b, (2025, 12)),
        [5000, 5000, 0],
        "the employer share as the employee's"
    );
}

#[test]
fn every_holding_is_filled() {
    let (s, service) = setup();
    for id in ["AA/0001/111", "BB/0002/222"] {
        let a = epf(&s, id, true);
        month(&s, a, (2026, 1), ROW, None);
    }
    assert_eq!(service.fill().expect("fill"), filled(2, 2, 2));
}

#[test]
fn months_filled_before_a_raise_take_the_raised_amount() {
    let (s, service) = setup();
    let a = epf(&s, "AB/1234/567", true);
    let mut rows = Vec::new();
    for m in 6..=8 {
        rows.extend(month(&s, a, (2025, m), ROW, None));
    }
    passbook(&s, a, &rows, date(2025, 8, 31));
    service.fill_on(date(2025, 11, 5)).expect("fill");
    assert_eq!(shares(&s, a, (2025, 10)), ROW);

    // A later passbook confirms August at a raised amount; the estimates after it are made
    // again from it.
    let raised = month(&s, a, (2025, 8), RAISED, Some("passbook"));
    passbook(&s, a, &raised, date(2025, 8, 31));
    let rows: Vec<i64> = write(&s, |r| Ok(r.txns_of_asset(a)?))
        .into_iter()
        .filter(|t| t.row.date == date(2025, 8, 31) && t.row.lot_id.is_none())
        .map(|t| t.row.id)
        .collect();
    write(&s, |r| {
        for id in rows {
            r.delete_txn(id)?;
        }
        Ok(())
    });
    service.fill_on(date(2025, 12, 5)).expect("fill");
    let got: Vec<[i64; 3]> = (6..=12).map(|m| shares(&s, a, (2025, m))).collect();
    assert_eq!(got, [ROW, ROW, RAISED, RAISED, RAISED, RAISED, [0; 3]]);

    let before: Vec<(i64, String)> = write(&s, |r| Ok(r.txns_of_asset(a)?))
        .into_iter()
        .map(|t| (t.row.id, t.row.txn_id))
        .collect();
    assert_eq!(
        service
            .fill_on(date(2025, 12, 6))
            .expect("fill")
            .months_inserted,
        0
    );
    let after: Vec<(i64, String)> = write(&s, |r| Ok(r.txns_of_asset(a)?))
        .into_iter()
        .map(|t| (t.row.id, t.row.txn_id))
        .collect();
    assert_eq!(before, after, "estimates that match are kept as they are");
}

#[test]
fn rows_from_a_passbook_are_never_taken_for_estimates() {
    let (s, service) = setup();
    let a = epf(&s, "AB/1234/567", true);
    let rows = month(&s, a, (2025, 6), ROW, None);
    passbook(&s, a, &rows, date(2025, 6, 30));
    // Stored before imports were recorded, so no import says they are confirmed.
    month(&s, a, (2025, 7), RAISED, Some("a-lot-of-its-own"));
    service.fill_on(date(2025, 9, 5)).expect("fill");
    assert_eq!(shares(&s, a, (2025, 7)), RAISED);
    assert_eq!(shares(&s, a, (2025, 8)), RAISED);
}

#[test]
fn on_a_day_with_two_employee_shares_the_last_saved_sets_the_amount() {
    let (s, service) = setup();
    let a = epf(&s, "AB/1234/567", true);
    month(&s, a, (2026, 1), [5000, 0, 0], None);
    month(&s, a, (2026, 1), [6000, 3750, 1250], Some("second"));
    service.fill().expect("fill");
    assert_eq!(shares(&s, a, (2026, 2)), [6000, 3750, 1250]);
}

#[test]
fn two_holdings_without_an_account_are_both_filled() {
    // Python named their rows by the empty account, so the second got the first's IDs and was
    // left out (migration log item 19).
    let (s, service) = setup();
    let a = epf(&s, "", true);
    let b = epf(&s, "", true);
    month(&s, a, (2025, 10), ROW, None);
    month(&s, b, (2025, 10), ROW, None);
    assert_eq!(
        service.fill_on(date(2025, 12, 5)).expect("fill"),
        filled(2, 2, 2)
    );
    assert_eq!(shares(&s, a, (2025, 11)), ROW);
    assert_eq!(shares(&s, b, (2025, 11)), ROW);
}
