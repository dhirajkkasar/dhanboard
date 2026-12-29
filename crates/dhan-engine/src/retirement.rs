//! A retirement plan from today's holdings and stated assumptions: whether the money lasts to
//! the age planned for, and how much more to save each month if it does not.
//!
//! It is an estimate from those assumptions, month by month: money grows at a steady rate,
//! spending rises with inflation from today's amount, and each pot can be spent only once it
//! can be withdrawn. EPF from retirement, NPS from 60 (or retirement, if later) with a share
//! buying an annuity, PPF from its maturity, and everything else at any time.

/// What kind of money a pot is, which decides when it can be spent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PotKind {
    Epf,
    Nps,
    Ppf,
    /// Everything else: shares, funds, deposits, gold. Can be spent at any time.
    Other,
}

/// Money held today.
#[derive(Clone, Debug, PartialEq)]
pub struct Pot {
    pub kind: PotKind,
    /// Its value today, in rupees.
    pub value: f64,
    /// PPF only: the months from now until it matures; `None` for the other kinds.
    pub ready_in_months: Option<u32>,
}

/// What the plan assumes. Rates are percentages a year.
#[derive(Clone, Debug, PartialEq)]
pub struct Assumptions {
    pub age_now: u32,
    pub retire_at: u32,
    /// The money should last until this age.
    pub plan_to: u32,
    /// Spending a month in retirement, in today's rupees.
    pub monthly_spending: f64,
    /// Saved each month until retirement, already.
    pub monthly_saving: f64,
    pub inflation_pct: f64,
    /// Growth of everything but EPF and PPF until retirement.
    pub return_before_pct: f64,
    /// Growth of everything but EPF and PPF after it.
    pub return_after_pct: f64,
    pub epf_pct: f64,
    pub ppf_pct: f64,
    /// The share of NPS that buys an annuity when it is withdrawn.
    pub nps_annuity_pct: f64,
    /// What the annuity pays a year, as a share of what bought it. It does not rise.
    pub annuity_rate_pct: f64,
}

/// What the plan comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Spending a month in the first month of retirement, after inflation.
    pub spending_at_retirement: f64,
    /// All the money on the first day of retirement.
    pub at_retirement: f64,
    /// What the NPS annuity pays a month once it starts.
    pub annuity_monthly: f64,
    /// The age in whose year the money runs out; `None` when it lasts to `plan_to`.
    pub runs_out_at: Option<u32>,
    /// The saving a month, on top of `monthly_saving`, that makes it last to `plan_to`: 0
    /// when it already does, `None` when there is no month left before retirement.
    pub extra_monthly: Option<f64>,
    /// All the money at the start of each year of age, from now to `plan_to`.
    pub by_age: Vec<(u32, f64)>,
}

/// Why the assumptions cannot be worked with, in a sentence for the screen.
///
/// # Errors
/// The first assumption that makes no sense.
pub fn check(a: &Assumptions) -> Result<(), String> {
    if !(18..=100).contains(&a.age_now) {
        return Err("Your age now must be between 18 and 100".into());
    }
    if a.retire_at < a.age_now {
        return Err("Retirement age must not be before your age now".into());
    }
    if a.plan_to <= a.retire_at {
        return Err("Plan to an age after retirement".into());
    }
    if a.plan_to > 110 {
        return Err("Plan to an age of 110 or less".into());
    }
    if !(a.monthly_spending.is_finite() && a.monthly_spending >= 0.0) {
        return Err("Monthly spending must not be negative".into());
    }
    if !(a.monthly_saving.is_finite() && a.monthly_saving >= 0.0) {
        return Err("Monthly saving must not be negative".into());
    }
    if !(0.0..=100.0).contains(&a.nps_annuity_pct) {
        return Err("The NPS annuity share must be between 0% and 100%".into());
    }
    let rates = [
        a.inflation_pct,
        a.return_before_pct,
        a.return_after_pct,
        a.epf_pct,
        a.ppf_pct,
        a.annuity_rate_pct,
    ];
    if rates.iter().any(|r| !(-50.0..=50.0).contains(r)) {
        return Err("Rates must be between -50% and 50% a year".into());
    }
    Ok(())
}

/// The plan for `pots` under `a`, which [`check`] has passed.
pub fn plan(a: &Assumptions, pots: &[Pot]) -> Plan {
    let base = run(a, pots, 0.0);
    let to_retire = months(a.retire_at.saturating_sub(a.age_now));
    let extra_monthly = if base.runs_out_at.is_none() {
        Some(0.0)
    } else if to_retire == 0 {
        None
    } else {
        extra(a, pots)
    };
    Plan {
        extra_monthly,
        ..base
    }
}

fn months(years: u32) -> u32 {
    years * 12
}

/// A yearly rate as the rate for one month.
fn monthly(pct: f64) -> f64 {
    (1.0 + pct / 100.0).powf(1.0 / 12.0) - 1.0
}

/// The least extra saving a month that makes the money last, to the rupee above; `None` when
/// no amount up to a thousand crore a month does.
fn extra(a: &Assumptions, pots: &[Pot]) -> Option<f64> {
    let lasts = |x: f64| run(a, pots, x).runs_out_at.is_none();
    let mut lo = 0.0;
    let mut hi = 1_000.0;
    while !lasts(hi) {
        if hi > 1e10 {
            return None;
        }
        lo = hi;
        hi *= 2.0;
    }
    for _ in 0..60 {
        let mid = f64::midpoint(lo, hi);
        if lasts(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let rounded = hi.ceil();
    Some(if lasts(rounded) { rounded } else { hi })
}

/// The plan month by month, with `extra` saved each month until retirement.
fn run(a: &Assumptions, pots: &[Pot], extra: f64) -> Plan {
    let to_retire = months(a.retire_at.saturating_sub(a.age_now));
    let nps_at = months(a.retire_at.max(60).saturating_sub(a.age_now));
    let total = months(a.plan_to - a.age_now);
    let (before, after) = (monthly(a.return_before_pct), monthly(a.return_after_pct));
    let (epf_rate, ppf_rate) = (monthly(a.epf_pct), monthly(a.ppf_pct));

    let sum = |kind| -> f64 {
        pots.iter()
            .filter(|p| p.kind == kind)
            .map(|p| p.value)
            .sum()
    };
    let mut free = sum(PotKind::Other);
    let mut epf = sum(PotKind::Epf);
    let mut nps = sum(PotKind::Nps);
    // Each PPF account with the month it matures.
    let mut ppf: Vec<(f64, u32)> = pots
        .iter()
        .filter(|p| p.kind == PotKind::Ppf)
        .map(|p| (p.value, p.ready_in_months.unwrap_or(0)))
        .collect();

    let mut annuity = 0.0;
    let mut annuity_monthly = 0.0;
    let mut at_retirement = 0.0;
    let mut runs_out_at = None;
    let mut by_age = Vec::new();
    let spending =
        |m: u32| a.monthly_spending * (1.0 + a.inflation_pct / 100.0).powf(f64::from(m) / 12.0);

    for m in 0..=total {
        let all = free + epf + nps + ppf.iter().map(|p| p.0).sum::<f64>();
        if m == to_retire {
            at_retirement = all;
        }
        if m % 12 == 0 {
            by_age.push((a.age_now + m / 12, all));
        }
        if m == total {
            break;
        }
        // What can be withdrawn from this month.
        if m == to_retire {
            free += epf;
            epf = 0.0;
        }
        if m == nps_at {
            let bought = nps * a.nps_annuity_pct / 100.0;
            annuity = bought * a.annuity_rate_pct / 1200.0;
            annuity_monthly = annuity;
            free += nps - bought;
            nps = 0.0;
        }
        for (value, ready) in &mut ppf {
            if *ready == m {
                free += *value;
                *value = 0.0;
            }
        }
        if m >= to_retire {
            let need = spending(m) - annuity;
            if runs_out_at.is_none() && need > free {
                runs_out_at = Some(a.age_now + m / 12);
                free = 0.0;
            } else if runs_out_at.is_none() {
                free -= need;
            }
        } else {
            free += a.monthly_saving + extra;
        }
        let growth = if m < to_retire { before } else { after };
        free *= 1.0 + growth;
        nps *= 1.0 + growth;
        epf *= 1.0 + epf_rate;
        for (value, _) in &mut ppf {
            *value *= 1.0 + ppf_rate;
        }
    }
    Plan {
        spending_at_retirement: spending(to_retire),
        at_retirement,
        annuity_monthly,
        runs_out_at,
        extra_monthly: None,
        by_age,
    }
}
