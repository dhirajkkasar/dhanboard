//! What a retirement plan starts from: the open holdings, by when each can be spent, and the
//! assumptions with the defaults filled in. Every person and figure is made up.

use std::sync::Arc;

use dhan_domain::{AssetClass, AssetType, TxnType};
use dhan_engine::retirement::PotKind;
use dhan_ports::{Clock, Store};
use dhan_services::records::{self, NewAsset, NewTxn};
use dhan_services::returns::ReturnsService;
use dhan_services::returns::retirement::{RetirementInput, ppf_maturity};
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

fn asset(name: &str, asset_type: AssetType, member_id: i64) -> NewAsset {
    NewAsset {
        name: name.into(),
        member_id: Some(member_id),
        identifier: None,
        mfapi_scheme_code: None,
        asset_type,
        asset_class: AssetClass::Debt,
        currency: "INR".into(),
        is_active: true,
        notes: None,
    }
}

fn contribution(day: Date, amount: f64) -> NewTxn {
    NewTxn {
        kind: TxnType::Contribution,
        date: day,
        units: None,
        price_per_unit: None,
        forex_rate: None,
        amount_inr: amount,
        charges_inr: 0.0,
        txn_id: None,
        lot_id: None,
        notes: None,
    }
}

/// Asha with EPF, one PPF account first paid into in June 2015, and a flat; Ravi with EPF.
fn household() -> Arc<SqliteStore> {
    let s = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ));
    s.write(|r| {
        let asha = records::create_member(r, "ABCPE1234F", "Asha")?.id;
        let ravi = records::create_member(r, "ABCPF1234G", "Ravi")?.id;
        let valued = |r: &mut dyn dhan_ports::Repos, name, kind, member, value| {
            let a = records::create_asset(r, &asset(name, kind, member))?;
            records::create_valuation(r, a.id, date(2026, 12, 1), value, "manual", None)?;
            Ok::<_, dhan_services::ServiceError>(a.id)
        };
        let paid = |r: &mut dyn dhan_ports::Repos, id, day, amount| {
            records::create_txn(r, id, &contribution(day, amount)).map(|_| ())
        };
        let epf = records::create_asset(r, &asset("EPF of Asha", AssetType::Epf, asha))?.id;
        paid(r, epf, date(2020, 4, 1), 2_000_000.0)?;
        let epf = records::create_asset(r, &asset("EPF of Ravi", AssetType::Epf, ravi))?.id;
        paid(r, epf, date(2020, 4, 1), 500_000.0)?;
        valued(r, "Flat", AssetType::RealEstate, asha, 8_000_000.0)?;
        let ppf = valued(r, "PPF of Asha", AssetType::Ppf, asha, 1_000_000.0)?;
        paid(r, ppf, date(2015, 6, 10), 150_000.0)?;
        Ok::<_, dhan_services::ServiceError>(())
    })
    .expect("household");
    s
}

#[test]
fn ppf_matures_fifteen_years_after_the_end_of_its_first_financial_year() {
    assert_eq!(ppf_maturity(date(2015, 6, 10)), date(2031, 4, 1));
    assert_eq!(ppf_maturity(date(2016, 3, 31)), date(2031, 4, 1));
    assert_eq!(ppf_maturity(date(2016, 4, 1)), date(2032, 4, 1));
}

#[test]
fn the_plan_starts_from_the_chosen_peoples_holdings_and_leaves_out_property() {
    let s = household();
    let svc = ReturnsService::new(s, Arc::new(Fixed));
    let r = svc
        .retirement(Some(&[1]), &RetirementInput::default())
        .expect("start");
    let pots: Vec<_> = r
        .pots
        .iter()
        .map(|p| (p.kind, p.label.as_str(), p.value, p.matures_on))
        .collect();
    assert_eq!(
        pots,
        vec![
            (
                PotKind::Ppf,
                "PPF of Asha",
                1_000_000.0,
                Some(date(2031, 4, 1))
            ),
            (PotKind::Epf, "EPF", 2_000_000.0, None),
        ]
    );
    assert_eq!(r.property, 8_000_000.0);
    // Until the age and the spending are given there is nothing to work out.
    assert_eq!((r.plan.as_ref(), r.problem.as_ref()), (None, None));
    // The defaults, with today's EPF and PPF rates.
    assert_eq!((r.assumptions.retire_at, r.assumptions.plan_to), (60, 85));
    assert_eq!((r.assumptions.epf_pct, r.assumptions.ppf_pct), (8.25, 7.1));

    let everyone = svc
        .retirement(None, &RetirementInput::default())
        .expect("everyone");
    assert!(
        everyone
            .pots
            .iter()
            .any(|p| p.kind == PotKind::Epf && (p.value - 2_500_000.0).abs() < 0.01)
    );
}

#[test]
fn with_an_age_and_spending_it_works_out_the_plan_or_says_what_is_wrong() {
    let svc = ReturnsService::new(household(), Arc::new(Fixed));
    let input = RetirementInput {
        age_now: Some(40),
        monthly_spending: Some(50_000.0),
        ..RetirementInput::default()
    };
    let r = svc.retirement(Some(&[1]), &input).expect("plan");
    let plan = r.plan.expect("a plan");
    assert!(plan.at_retirement > 3_000_000.0);
    assert!(plan.runs_out_at.is_some(), "30 lakh does not last 25 years");
    assert!(plan.extra_monthly.expect("an amount") > 0.0);

    let wrong = RetirementInput {
        retire_at: Some(30),
        ..input
    };
    let r = svc.retirement(Some(&[1]), &wrong).expect("answer");
    assert_eq!(r.plan, None);
    assert_eq!(
        r.problem.as_deref(),
        Some("Retirement age must not be before your age now")
    );
}
