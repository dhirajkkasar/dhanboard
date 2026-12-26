//! The tax service's checks on what is typed, and the interest rates it uses beside a
//! database's own.

use std::sync::Arc;

use dhan_domain::{Instrument, InterestRate, Member, Pan};
use dhan_ports::{Clock, Portfolio, Store};
use dhan_services::ServiceError;
use dhan_services::tax::gains::rate_on;
use dhan_services::tax::{IncomeUpdate, NewPayment, TaxService};
use dhan_store::{Database, SqliteStore};
use indexmap::IndexMap;
use jiff::Timestamp;
use jiff::civil::{Date, date};

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
    }
    fn today(&self) -> Date {
        date(2026, 12, 20)
    }
}

fn service() -> TaxService<SqliteStore> {
    let store = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ));
    store
        .write(|r| {
            r.create_member(&Member {
                id: 0,
                pan: "ABCPA0001A".parse::<Pan>().expect("pan"),
                name: "Asha".into(),
                is_default: true,
            })?;
            Ok::<_, dhan_ports::RepoError>(())
        })
        .expect("member");
    TaxService::new(store, Arc::new(Fixed))
}

fn invalid<T: std::fmt::Debug>(r: &Result<T, ServiceError>) -> bool {
    matches!(r, Err(ServiceError::Invalid(_)))
}

fn income(other: Option<&[(&str, f64)]>, total: Option<f64>) -> IncomeUpdate {
    IncomeUpdate {
        member_id: 1,
        fy: "2025-2026".into(),
        other_income: other.map(|o| {
            o.iter()
                .map(|(k, v)| ((*k).to_owned(), *v))
                .collect::<IndexMap<_, _>>()
        }),
        total_income_inr: total,
    }
}

#[test]
fn income_is_given_one_way_with_known_kinds_and_sensible_amounts() {
    let s = service();
    assert_eq!(
        s.set_income(&income(Some(&[("SALARY", 1000.0)]), None))
            .expect("saved"),
        "2025-26"
    );
    assert!(
        s.set_income(&income(Some(&[]), None)).is_ok(),
        "an empty set clears the year"
    );
    assert!(s.set_income(&income(None, Some(500_000.0))).is_ok());
    assert!(invalid(&s.set_income(&income(None, None))));
    assert!(invalid(
        &s.set_income(&income(Some(&[("SALARY", 1.0)]), Some(1.0)))
    ));
    assert!(invalid(
        &s.set_income(&income(Some(&[("UNSPLIT", 1.0)]), None))
    ));
    for bad in [-1.0, f64::NAN, f64::INFINITY, 1e300] {
        assert!(
            invalid(&s.set_income(&income(Some(&[("RENT", bad)]), None))),
            "{bad}"
        );
        assert!(invalid(&s.set_income(&income(None, Some(bad)))), "{bad}");
    }
    let mut unknown = income(None, Some(1.0));
    unknown.member_id = 9;
    assert!(matches!(
        s.set_income(&unknown),
        Err(ServiceError::NotFound(_))
    ));
}

fn payment(kind: &str, amount: f64) -> NewPayment {
    NewPayment {
        member_id: 1,
        fy: "2025-26".into(),
        kind: kind.into(),
        description: None,
        paid_on: None,
        reference: None,
        amount_inr: amount,
    }
}

#[test]
fn a_payment_is_one_of_four_kinds_of_at_least_a_paisa() {
    let s = service();
    let row = s.add_payment(&payment("ADVANCE", 1500.5)).expect("saved");
    assert_eq!((row.kind.as_str(), row.amount_inr), ("ADVANCE", 1500.5));
    assert!(invalid(&s.add_payment(&payment("tds", 1.0))));
    for bad in [0.0, 0.004, -5.0, f64::NAN, f64::INFINITY] {
        assert!(invalid(&s.add_payment(&payment("TDS", bad))), "{bad}");
    }
    let mut long = payment("TDS", 1.0);
    long.reference = Some("1".repeat(101));
    assert!(invalid(&s.add_payment(&long)));
    long.reference = Some("1".repeat(100));
    long.description = Some("é".repeat(255));
    assert!(s.add_payment(&long).is_ok(), "limits count characters");
    s.delete_payment(row.id).expect("deleted");
    assert!(matches!(
        s.delete_payment(row.id),
        Err(ServiceError::NotFound(_))
    ));
}

#[test]
fn the_page_takes_a_year_as_its_rules_name_it() {
    let s = service();
    assert!(s.summary("2025-26", Some(1)).is_ok());
    assert!(matches!(
        s.summary("2025-2026", Some(1)),
        Err(ServiceError::Unworkable(_))
    ));
    assert!(invalid(&s.summary("last year", Some(1))));
}

#[test]
fn a_rate_of_ones_own_stands_beside_the_seeded_ones() {
    let mut p = Portfolio::default();
    p.interest_rates.insert(
        Instrument::Epf,
        vec![InterestRate {
            instrument: Instrument::Epf,
            rate_pct: 9.0,
            effective_from: date(2025, 4, 1),
            effective_to: None,
            fy_label: "mine".into(),
        }],
    );
    let rate = |d| rate_on(&p, Instrument::Epf, d).map(|r| r.rate_pct);
    assert_eq!(rate(date(2025, 6, 1)), Some(9.0));
    assert_eq!(
        rate(date(2021, 6, 1)),
        Some(8.1),
        "the seeded rate of 2021-22 is still there"
    );
    assert_eq!(
        rate_on(&p, Instrument::Ppf, date(2024, 1, 1)).map(|r| r.rate_pct),
        Some(7.1)
    );
}
