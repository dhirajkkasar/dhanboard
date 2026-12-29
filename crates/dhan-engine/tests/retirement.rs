//! A retirement plan: whether today's money, grown and spent as assumed, lasts, and how much
//! more to save each month if it does not. Every figure here is made up.

use dhan_engine::retirement::{Assumptions, Pot, PotKind, check, plan};

fn assumptions() -> Assumptions {
    Assumptions {
        age_now: 40,
        retire_at: 60,
        plan_to: 85,
        monthly_spending: 50_000.0,
        monthly_saving: 0.0,
        inflation_pct: 0.0,
        return_before_pct: 0.0,
        return_after_pct: 0.0,
        epf_pct: 0.0,
        ppf_pct: 0.0,
        nps_annuity_pct: 20.0,
        annuity_rate_pct: 6.0,
    }
}

fn other(value: f64) -> Pot {
    Pot {
        kind: PotKind::Other,
        value,
        ready_in_months: None,
    }
}

#[test]
fn with_nothing_growing_the_money_lasts_as_many_months_as_it_pays_for() {
    // 25 years of 50,000 a month is 1.5 crore; one crore pays for 200 months, to 76 and 8 months.
    let p = plan(&assumptions(), &[other(10_000_000.0)]);
    assert_eq!(p.runs_out_at, Some(76));
    assert!((p.at_retirement - 10_000_000.0).abs() < 1e-6);
    assert!((p.spending_at_retirement - 50_000.0).abs() < 1e-6);
}

#[test]
fn enough_money_lasts_to_the_planned_age_and_needs_nothing_more() {
    let p = plan(&assumptions(), &[other(15_000_000.0)]);
    assert_eq!(p.runs_out_at, None);
    assert_eq!(p.extra_monthly, Some(0.0));
}

#[test]
fn the_extra_saving_fills_the_gap_by_retirement() {
    // Half a crore short, saved over 240 months with no growth: about 20,834 a month.
    let p = plan(&assumptions(), &[other(10_000_000.0)]);
    let extra = p.extra_monthly.expect("an amount");
    assert!((extra - 5_000_000.0 / 240.0).abs() < 100.0, "{extra}");
    let mut more = assumptions();
    more.monthly_saving = extra;
    assert_eq!(plan(&more, &[other(10_000_000.0)]).runs_out_at, None);
}

#[test]
fn prices_rise_with_inflation_before_and_after_retirement() {
    let mut a = assumptions();
    a.inflation_pct = 6.0;
    let p = plan(&a, &[other(10_000_000.0)]);
    let expected = 50_000.0 * 1.06_f64.powi(20);
    assert!((p.spending_at_retirement - expected).abs() < 1.0);
    assert!(p.runs_out_at.expect("runs out") < 76);
}

#[test]
fn money_grows_at_the_return_before_retirement() {
    let mut a = assumptions();
    a.return_before_pct = 10.0;
    let p = plan(&a, &[other(1_000_000.0)]);
    assert!((p.at_retirement - 1_000_000.0 * 1.1_f64.powi(20)).abs() < 1.0);
}

#[test]
fn nps_waits_for_sixty_and_buys_an_annuity_with_its_share() {
    let mut a = assumptions();
    a.retire_at = 55;
    let nps = Pot {
        kind: PotKind::Nps,
        value: 10_000_000.0,
        ready_in_months: None,
    };
    // Retired at 55 with only NPS: nothing can be spent until 60.
    let p = plan(&a, std::slice::from_ref(&nps));
    assert_eq!(p.runs_out_at, Some(55));
    // With enough to reach 60, a fifth of NPS pays 6% a year: 10,000 a month.
    let p = plan(&a, &[nps, other(3_000_000.0)]);
    assert!((p.annuity_monthly - 10_000.0).abs() < 1e-6);
}

#[test]
fn epf_can_be_spent_from_retirement_and_ppf_once_it_matures() {
    let epf = Pot {
        kind: PotKind::Epf,
        value: 15_000_000.0,
        ready_in_months: None,
    };
    assert_eq!(plan(&assumptions(), &[epf]).runs_out_at, None);
    // PPF that matures at 70: the ten years from 60 have nothing to spend.
    let ppf = Pot {
        kind: PotKind::Ppf,
        value: 15_000_000.0,
        ready_in_months: Some(30 * 12),
    };
    assert_eq!(plan(&assumptions(), &[ppf]).runs_out_at, Some(60));
}

#[test]
fn already_retired_has_no_saving_to_suggest() {
    let mut a = assumptions();
    a.age_now = 60;
    let p = plan(&a, &[other(1_000_000.0)]);
    assert_eq!(p.runs_out_at, Some(61));
    assert_eq!(p.extra_monthly, None);
}

#[test]
fn the_balance_is_given_for_each_year_of_age() {
    let p = plan(&assumptions(), &[other(10_000_000.0)]);
    assert_eq!(p.by_age.first().map(|r| r.0), Some(40));
    assert_eq!(p.by_age.last().map(|r| r.0), Some(85));
    let at = |age| p.by_age.iter().find(|r| r.0 == age).map(|r| r.1);
    assert_eq!(at(60), Some(10_000_000.0));
    assert_eq!(at(80), Some(0.0));
}

#[test]
fn assumptions_that_make_no_sense_are_named() {
    let mut a = assumptions();
    a.retire_at = 30;
    assert_eq!(
        check(&a),
        Err("Retirement age must not be before your age now".into())
    );
    let mut a = assumptions();
    a.plan_to = 60;
    assert_eq!(check(&a), Err("Plan to an age after retirement".into()));
    let mut a = assumptions();
    a.nps_annuity_pct = 120.0;
    assert_eq!(
        check(&a),
        Err("The NPS annuity share must be between 0% and 100%".into())
    );
    let mut a = assumptions();
    a.monthly_spending = -1.0;
    assert_eq!(
        check(&a),
        Err("Monthly spending must not be negative".into())
    );
    assert_eq!(check(&assumptions()), Ok(()));
}
