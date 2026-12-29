//! What a retirement plan starts from: the open holdings of the people chosen, by when each
//! can be spent, and the assumptions with the app's defaults filled in.

use dhan_domain::{AssetType, Instrument, TxnType};
use dhan_engine::calendar_months;
pub use dhan_engine::retirement::{Assumptions, Plan, PotKind};
use dhan_engine::retirement::{Pot, check, plan};
use dhan_ports::Portfolio;
use jiff::civil::{Date, date};

use super::Context;
use super::portfolio;
use crate::tax::gains::rate_on;

/// Money held today, as the plan sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct RetirementPot {
    pub kind: PotKind,
    /// `EPF`, `NPS`, the PPF account's name, or `Everything else`.
    pub label: String,
    pub value: f64,
    /// PPF only: the day it matures, 15 years after the end of the financial year of its
    /// first deposit.
    pub matures_on: Option<Date>,
}

/// The assumptions as given; what is missing takes the default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RetirementInput {
    pub age_now: Option<u32>,
    pub retire_at: Option<u32>,
    pub plan_to: Option<u32>,
    pub monthly_spending: Option<f64>,
    pub monthly_saving: Option<f64>,
    pub inflation_pct: Option<f64>,
    pub return_before_pct: Option<f64>,
    pub return_after_pct: Option<f64>,
    pub epf_pct: Option<f64>,
    pub ppf_pct: Option<f64>,
    pub nps_annuity_pct: Option<f64>,
    pub annuity_rate_pct: Option<f64>,
}

/// The defaults, shown on the screen as assumptions to change.
pub const RETIRE_AT: u32 = 60;
pub const PLAN_TO: u32 = 85;
pub const INFLATION_PCT: f64 = 6.0;
pub const RETURN_BEFORE_PCT: f64 = 10.0;
pub const RETURN_AFTER_PCT: f64 = 7.0;
/// The least share of NPS that buys an annuity at 60 for most people since December 2025.
pub const NPS_ANNUITY_PCT: f64 = 20.0;
pub const ANNUITY_RATE_PCT: f64 = 6.0;

/// A plan: what it starts from, the assumptions it used, and what it comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Retirement {
    pub pots: Vec<RetirementPot>,
    /// Property, which the plan leaves out.
    pub property: f64,
    /// Every assumption, with the defaults filled in; `age_now` and `monthly_spending` are 0
    /// until given.
    pub assumptions: Assumptions,
    /// `None` until the age now and the monthly spending are given, or when `problem` says
    /// why the assumptions cannot be worked with.
    pub plan: Option<Plan>,
    pub problem: Option<String>,
}

/// The day a PPF account first paid into on `first` matures: 1 April, 15 years after the end
/// of that financial year.
pub fn ppf_maturity(first: Date) -> Date {
    let fy_end = if first.month() >= 4 {
        first.year() + 1
    } else {
        first.year()
    };
    date(fy_end + 15, 4, 1)
}

/// The plan for the open holdings of `member_ids` (everyone with `None`).
pub fn retirement(
    p: &Portfolio,
    cx: &Context<'_>,
    member_ids: Option<&[i64]>,
    input: &RetirementInput,
) -> Retirement {
    let today = cx.today;
    let mut pots = Vec::new();
    let (mut epf, mut nps, mut other, mut property) = (0.0, 0.0, 0.0, 0.0);
    for f in portfolio::holdings(p, cx, member_ids, None) {
        if !f.asset.is_active {
            continue;
        }
        let value = f.returns.current_value.unwrap_or(0.0);
        match f.asset_type {
            AssetType::RealEstate => property += value,
            AssetType::Epf => epf += value,
            AssetType::Nps => nps += value,
            AssetType::Ppf => {
                let first = p
                    .txns_of(f.asset.id)
                    .iter()
                    .filter(|t| t.kind != TxnType::Interest)
                    .map(|t| t.date)
                    .min();
                pots.push(RetirementPot {
                    kind: PotKind::Ppf,
                    label: f.asset.name.clone(),
                    value,
                    matures_on: first.map(ppf_maturity),
                });
            }
            _ => other += value,
        }
    }
    for (kind, label, value) in [
        (PotKind::Epf, "EPF", epf),
        (PotKind::Nps, "NPS", nps),
        (PotKind::Other, "Everything else", other),
    ] {
        if value != 0.0 {
            pots.push(RetirementPot {
                kind,
                label: label.into(),
                value,
                matures_on: None,
            });
        }
    }
    let rate =
        |instrument, fallback| rate_on(p, instrument, today).map_or(fallback, |r| r.rate_pct);
    let assumptions = Assumptions {
        age_now: input.age_now.unwrap_or(0),
        retire_at: input.retire_at.unwrap_or(RETIRE_AT),
        plan_to: input.plan_to.unwrap_or(PLAN_TO),
        monthly_spending: input.monthly_spending.unwrap_or(0.0),
        monthly_saving: input.monthly_saving.unwrap_or(0.0),
        inflation_pct: input.inflation_pct.unwrap_or(INFLATION_PCT),
        return_before_pct: input.return_before_pct.unwrap_or(RETURN_BEFORE_PCT),
        return_after_pct: input.return_after_pct.unwrap_or(RETURN_AFTER_PCT),
        epf_pct: input.epf_pct.unwrap_or_else(|| rate(Instrument::Epf, 8.25)),
        ppf_pct: input.ppf_pct.unwrap_or_else(|| rate(Instrument::Ppf, 7.1)),
        nps_annuity_pct: input.nps_annuity_pct.unwrap_or(NPS_ANNUITY_PCT),
        annuity_rate_pct: input.annuity_rate_pct.unwrap_or(ANNUITY_RATE_PCT),
    };
    let (plan, problem) = if input.age_now.is_none() || input.monthly_spending.is_none() {
        (None, None)
    } else if let Err(problem) = check(&assumptions) {
        (None, Some(problem))
    } else {
        let engine: Vec<Pot> = pots
            .iter()
            .map(|pot| Pot {
                kind: pot.kind,
                value: pot.value,
                ready_in_months: pot.matures_on.map(|day| {
                    if day <= today {
                        0
                    } else {
                        calendar_months(today, day)
                    }
                }),
            })
            .collect();
        (Some(plan(&assumptions, &engine)), None)
    };
    Retirement {
        pots,
        property,
        assumptions,
        plan,
        problem,
    }
}
