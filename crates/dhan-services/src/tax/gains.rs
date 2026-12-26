//! A year's realised gains of each holding, by kind. Ported from
//! `app/services/tax/strategies`.

use dhan_domain::{Asset, AssetClass, AssetType, Fy, Instrument, InterestRate, TxnType, py_sum};
use dhan_engine::{
    EpfYear, LotMatch, build_lots_sells, calendar_months, fd_current_value, match_lots,
    rd_maturity, taxable_interest,
};
use dhan_ports::{Deposit, Portfolio};
use dhan_rules::{CapitalGainsRule, Holding as RuleHolding, bundled_rates};
use jiff::civil::Date;

use crate::returns::{Context, Holding};

/// One long-term sale of part of a lot, for Schedule 112A.
#[derive(Clone, Debug, PartialEq)]
pub struct LongTermLot {
    pub buy_date: Date,
    pub sell_date: Date,
    pub units: f64,
    pub buy_price_per_unit: f64,
    pub sell_price_per_unit: f64,
}

/// What a holding made in the year, as Python's `AssetTaxGainsResult`.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // the tax questions, one flag each
pub struct TaxGains {
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub asset_class: AssetClass,
    pub st_gain: f64,
    pub lt_gain: f64,
    /// Short-term gains are taxed at slab.
    pub has_slab: bool,
    /// Long-term gains can use the 112A exemption.
    pub ltcg_exempt_eligible: bool,
    /// Long-term gains are taxed at slab.
    pub ltcg_slab: bool,
    pub ltcg_lots: Vec<LongTermLot>,
    /// What the sales behind each gain brought; `None` when only the net gain is known.
    pub st_sale_value: Option<f64>,
    pub lt_sale_value: Option<f64>,
    /// (Sale date, gain) behind each total, for the advance-tax periods.
    pub st_dated: Vec<(Date, f64)>,
    pub lt_dated: Vec<(Date, f64)>,
    /// Interest a holding with gains of its own also paid (SGB coupons): other income.
    pub interest: f64,
}

/// Why a holding's gains cannot be worked out; Python stops with an exception, and the
/// holding is left out of the year.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum GainsError {
    #[error(transparent)]
    Lots(#[from] dhan_engine::LotError),
    #[error("no tax rules for this year or kind of holding")]
    NoRules,
    #[error("no EPF interest rate on record for FY {0}")]
    NoEpfRate(i32),
    #[error("the deposit formula has no answer for this holding's figures")]
    NoAnswer,
}

type Result<T> = std::result::Result<T, GainsError>;

fn zero(asset: &Asset, ltcg_slab: bool) -> TaxGains {
    TaxGains {
        asset_id: asset.id,
        asset_name: asset.name.clone(),
        asset_type: asset.asset_type,
        asset_class: asset.asset_class,
        st_gain: 0.0,
        lt_gain: 0.0,
        has_slab: false,
        ltcg_exempt_eligible: false,
        ltcg_slab,
        ltcg_lots: Vec::new(),
        st_sale_value: None,
        lt_sale_value: None,
        st_dated: Vec::new(),
        lt_dated: Vec::new(),
        interest: 0.0,
    }
}

/// The capital-gains rule of the year for a holding of `asset_type`, for a lot bought on
/// `bought` when given; `asset` gives the class and ISIN, when the rule should know them.
fn rule(
    cx: &Context<'_>,
    fy: Fy,
    asset: Option<&Asset>,
    asset_type: AssetType,
    bought: Option<Date>,
) -> Result<CapitalGainsRule> {
    cx.rules
        .year(fy)
        .and_then(|r| {
            r.capital_gains(
                &RuleHolding {
                    asset_type,
                    class: asset.map(|a| a.asset_class.into()),
                    isin: asset.and_then(|a| a.identifier.as_deref()),
                    bought,
                },
                cx.schemes,
            )
        })
        .map_err(|_| GainsError::NoRules)
}

fn rupees(p: dhan_domain::Paise) -> f64 {
    crate::returns::rupees(p)
}

fn days(from: Date, to: Date) -> i64 {
    i64::from((to - from).get_days())
}

/// The sales of the year matched against lots, first in first out.
fn matched_in_year(matched: &[LotMatch], fy: Fy) -> impl Iterator<Item = &LotMatch> {
    matched.iter().filter(move |m| fy.contains(m.sell_date))
}

/// Shares, funds and gold: each sale's term and rate from the rules for its lot.
fn fifo(h: &Holding<'_>, cx: &Context<'_>, fy: Fy) -> Result<TaxGains> {
    let asset = &**h.asset;
    let default = rule(cx, fy, Some(asset), asset.asset_type, None)?;
    let (lots, sells) = build_lots_sells(h.txns.iter().map(|t| &**t))?;
    if lots.is_empty() || sells.is_empty() {
        return Ok(zero(asset, false));
    }
    let matched = match_lots(&lots, &sells, default.stcg_days);
    let mut g = zero(asset, false);
    let (mut st_sale, mut lt_sale) = (0.0, 0.0);
    for m in matched_in_year(&matched, fy) {
        let r = rule(cx, fy, Some(asset), asset.asset_type, Some(m.buy_date))?;
        let held = days(m.buy_date, m.sell_date);
        let sale = m.units_sold * m.sell_price_per_unit;
        if held < i64::from(r.stcg_days) {
            g.st_gain += m.realised_gain;
            g.st_dated.push((m.sell_date, m.realised_gain));
            st_sale += sale;
            if r.stcg_rate_pct.is_none() {
                g.has_slab = true;
            }
        } else {
            g.lt_gain += m.realised_gain;
            g.lt_dated.push((m.sell_date, m.realised_gain));
            lt_sale += sale;
            if r.ltcg_rate_pct.is_none() {
                g.ltcg_slab = true;
            }
            g.ltcg_lots.push(LongTermLot {
                buy_date: m.buy_date,
                sell_date: m.sell_date,
                units: m.units_sold,
                buy_price_per_unit: m.buy_price_per_unit,
                sell_price_per_unit: m.sell_price_per_unit,
            });
        }
        if r.ltcg_exempt_eligible {
            g.ltcg_exempt_eligible = true;
        }
    }
    g.st_sale_value = Some(st_sale);
    g.lt_sale_value = Some(lt_sale);
    Ok(g)
}

/// Interest received in the year (SGB coupons).
fn interest_in_year(h: &Holding<'_>, fy: Fy) -> f64 {
    py_sum(
        h.txns
            .iter()
            .filter(|t| t.kind == TxnType::Interest && fy.contains(t.date))
            .map(|t| rupees(t.amount).abs()),
    )
}

/// Held this long, an SGB has reached its eight-year RBI redemption.
const SGB_MATURITY_DAYS: i64 = 2920;
/// From FY 2026-27 only bonds bought at issue are exempt at redemption (Budget 2026).
const NEW_SGB_RULE_FROM: i32 = 2026;

/// Sovereign gold bonds: sales on the exchange, the RBI redemption (exempt when the bond was
/// bought at issue, and before FY 2026-27 always), and the coupon as other income.
fn sgb(h: &Holding<'_>, cx: &Context<'_>, fy: Fy) -> Result<TaxGains> {
    let asset = &**h.asset;
    let (lots, sells) = build_lots_sells(h.txns.iter().map(|t| &**t))?;
    let mut g = zero(asset, false);
    g.interest = interest_in_year(h, fy);
    if lots.is_empty() || sells.is_empty() {
        return Ok(g);
    }
    let matched = match_lots(&lots, &sells, 365);
    let marks = format!(
        "{} {}",
        asset.notes.as_deref().unwrap_or(""),
        asset.identifier.as_deref().unwrap_or("")
    );
    let secondary = dhan_pytext::lower(&marks).contains("secondary");
    let new_rule = fy.start_year() >= NEW_SGB_RULE_FROM;
    for m in matched_in_year(&matched, fy) {
        let held = days(m.buy_date, m.sell_date);
        if held >= SGB_MATURITY_DAYS && (!new_rule || !secondary) {
            continue; // exempt
        }
        let r = rule(cx, fy, Some(asset), AssetType::Sgb, Some(m.buy_date))?;
        if held < i64::from(r.stcg_days) {
            g.st_gain += m.realised_gain;
            g.st_dated.push((m.sell_date, m.realised_gain));
            if r.stcg_rate_pct.is_none() {
                g.has_slab = true;
            }
        } else {
            g.lt_gain += m.realised_gain;
            g.lt_dated.push((m.sell_date, m.realised_gain));
        }
    }
    Ok(g)
}

/// RSUs: the value at vesting is salary (a perquisite, at slab), then gains on the shares.
fn rsu(h: &Holding<'_>, cx: &Context<'_>, fy: Fy) -> Result<TaxGains> {
    let asset = &**h.asset;
    let perquisite = py_sum(
        h.txns
            .iter()
            .filter(|t| t.kind == TxnType::Vest && fy.contains(t.date))
            .map(|t| rupees(t.amount).abs()),
    );
    let (lots, sells) = build_lots_sells(h.txns.iter().map(|t| &**t))?;
    let mut g = zero(asset, false);
    g.st_gain = perquisite;
    g.has_slab = perquisite > 0.0;
    if !lots.is_empty() && !sells.is_empty() {
        let matched = match_lots(&lots, &sells, 730);
        for m in matched_in_year(&matched, fy) {
            let r = rule(cx, fy, Some(asset), AssetType::Rsu, Some(m.buy_date))?;
            if days(m.buy_date, m.sell_date) < i64::from(r.stcg_days) {
                g.st_gain += m.realised_gain;
                g.st_dated.push((m.sell_date, m.realised_gain));
                if r.stcg_rate_pct.is_none() {
                    g.has_slab = true;
                }
            } else {
                g.lt_gain += m.realised_gain;
                g.lt_dated.push((m.sell_date, m.realised_gain));
            }
        }
    }
    if g.st_gain == 0.0 && g.lt_gain == 0.0 {
        return Ok(zero(asset, false));
    }
    Ok(g)
}

/// NPS: a Tier II withdrawal is taxed on its share of growth; a Tier I exit on a quarter of
/// it (20 of the 80% lump sum), unless marked as a partial withdrawal.
fn nps(h: &Holding<'_>, fy: Fy) -> TaxGains {
    let asset = &**h.asset;
    let notes = |n: Option<&str>| dhan_pytext::lower(n.unwrap_or(""));
    let tier_ii = h.txns.iter().any(|t| {
        let n = notes(t.notes.as_deref());
        n.contains("tier ii") || n.contains("tier 2")
    });
    let out = |k: TxnType| matches!(k, TxnType::Withdrawal | TxnType::Redemption | TxnType::Sell);
    let taxable = if tier_ii {
        let withdrawn = py_sum(
            h.txns
                .iter()
                .filter(|t| out(t.kind) && fy.contains(t.date))
                .map(|t| rupees(t.amount).abs()),
        );
        if withdrawn <= 0.0 {
            0.0
        } else {
            let contributed = py_sum(
                h.txns
                    .iter()
                    .filter(|t| t.kind == TxnType::Contribution)
                    .map(|t| rupees(t.amount).abs()),
            );
            let total_in = contributed
                + py_sum(
                    h.txns
                        .iter()
                        .filter(|t| {
                            matches!(
                                t.kind,
                                TxnType::Contribution | TxnType::Interest | TxnType::Dividend
                            )
                        })
                        .map(|t| rupees(t.amount).abs()),
                );
            if total_in <= 0.0 {
                withdrawn
            } else {
                let ratio = contributed / total_in;
                let principal = if ratio < 1.0 { ratio } else { 1.0 };
                let x = withdrawn * (1.0 - principal);
                if x > 0.0 { x } else { 0.0 }
            }
        }
    } else {
        let mut total = 0.0;
        for t in h.txns {
            if !out(t.kind) || !fy.contains(t.date) || notes(t.notes.as_deref()).contains("partial")
            {
                continue;
            }
            total += rupees(t.amount).abs() * 0.25;
        }
        total
    };
    if taxable <= 0.0 {
        return zero(asset, false);
    }
    TaxGains {
        st_gain: taxable,
        has_slab: true,
        ltcg_slab: true,
        ..zero(asset, false)
    }
}

/// An instrument's rates, latest first: the database's and the seeded ones the Python app
/// adds beside them on every start (each start date once, the database's first).
pub fn rates_of(p: &Portfolio, instrument: Instrument) -> Vec<InterestRate> {
    let mut rates: Vec<InterestRate> = p
        .interest_rates
        .get(&instrument)
        .cloned()
        .unwrap_or_default();
    for seeded in bundled_rates(instrument) {
        if !rates
            .iter()
            .any(|r| r.effective_from == seeded.effective_from)
        {
            rates.push(seeded);
        }
    }
    rates.sort_by_key(|r| std::cmp::Reverse(r.effective_from));
    rates
}

/// The rate in force on `day`, of [`rates_of`].
pub fn rate_on(p: &Portfolio, instrument: Instrument, day: Date) -> Option<InterestRate> {
    dhan_engine::applicable_rate(instrument, day, &rates_of(p, instrument)).cloned()
}

/// EPF: interest on the employee's contributions above ₹2.5 lakh a year (₹5 lakh with no
/// employer share) is taxed at slab (Rule 9D).
fn epf(h: &Holding<'_>, p: &Portfolio, fy: Fy) -> Result<TaxGains> {
    let asset = &**h.asset;
    let mut years: Vec<(i32, EpfYear)> = Vec::new();
    for start in dhan_engine::epf::FIRST_YEAR..=fy.start_year() {
        let day = Date::new(
            i16::try_from(start).map_err(|_| GainsError::NoEpfRate(start))?,
            4,
            1,
        )
        .map_err(|_| GainsError::NoEpfRate(start))?;
        let rate = rate_on(p, Instrument::Epf, day).ok_or(GainsError::NoEpfRate(start))?;
        years.push((
            start,
            EpfYear {
                rate_pct: rate.rate_pct,
                contributions: [0.0; 12],
                employer_pays: false,
                interest_credited: 0.0,
                tds: 0.0,
            },
        ));
    }
    for t in h.txns {
        let start = i32::from(t.date.year()) - i32::from(t.date.month() < 4);
        let Some((_, year)) = years.iter_mut().find(|(s, _)| *s == start) else {
            continue;
        };
        let notes = t.notes.as_deref().unwrap_or("");
        let amount = rupees(t.amount.abs());
        match (t.kind, notes) {
            (TxnType::Contribution, "Employee Share") => {
                let month =
                    usize::try_from((i32::from(t.date.month()) - 4).rem_euclid(12)).unwrap_or(0);
                year.contributions[month] += amount;
            }
            (TxnType::Contribution, "Employer Share") => year.employer_pays = true,
            (TxnType::Interest, "Employee Interest") => year.interest_credited += amount,
            (TxnType::Interest, "TDS Deduction") => year.tds += amount,
            _ => {}
        }
    }
    let years: Vec<EpfYear> = years.into_iter().map(|(_, y)| y).collect();
    let taxable = taxable_interest(&years);
    Ok(TaxGains {
        st_gain: taxable,
        has_slab: taxable > 0.0,
        ltcg_slab: true,
        ..zero(asset, false)
    })
}

/// Property: the year's sale proceeds less a share of the cost in proportion to all
/// proceeds ever; a sale is long term when made long enough after the first purchase.
fn real_estate(h: &Holding<'_>, cx: &Context<'_>, fy: Fy) -> Result<TaxGains> {
    let asset = &**h.asset;
    let bought: Vec<_> = h
        .txns
        .iter()
        .filter(|t| matches!(t.kind, TxnType::Buy | TxnType::Contribution))
        .collect();
    let sold = |t: &&dhan_ports::Stored<dhan_domain::Txn>| {
        matches!(t.kind, TxnType::Sell | TxnType::Withdrawal)
    };
    let sold_in_year: Vec<_> = h
        .txns
        .iter()
        .filter(sold)
        .filter(|t| fy.contains(t.date))
        .collect();
    if bought.is_empty() || sold_in_year.is_empty() {
        return Ok(zero(asset, false));
    }
    let invested = py_sum(bought.iter().map(|t| rupees(t.amount).abs()));
    if invested == 0.0 {
        return Ok(zero(asset, false));
    }
    let proceeds = py_sum(sold_in_year.iter().map(|t| rupees(t.amount).abs()));
    let lifetime = py_sum(h.txns.iter().filter(sold).map(|t| rupees(t.amount).abs()));
    let cost = if lifetime > 0.0 {
        invested * (proceeds / lifetime)
    } else {
        invested
    };
    let first = bought
        .iter()
        .map(|t| t.date)
        .min()
        .unwrap_or(fy.first_day());
    let stcg_days = rule(cx, fy, None, AssetType::RealEstate, None)?.stcg_days;
    let mut g = zero(asset, false);
    for t in sold_in_year {
        let amount = rupees(t.amount).abs();
        let share = if proceeds == 0.0 {
            0.0
        } else {
            amount / proceeds
        };
        let gain = amount - cost * share;
        if days(first, t.date) < i64::from(stcg_days) {
            g.st_gain += gain;
        } else {
            g.lt_gain += gain;
        }
    }
    g.has_slab = g.st_gain > 0.0;
    Ok(g)
}

/// Interest earned in the window by the RD formula, spread evenly over the tenure.
fn rd_interest(fd: &Deposit, from: Date, to: Date) -> Result<f64> {
    let months = calendar_months(fd.start_date, fd.maturity_date);
    if months == 0 {
        return Ok(0.0);
    }
    let monthly = rupees(fd.principal);
    let maturity =
        rd_maturity(monthly, fd.interest_rate_pct, months).ok_or(GainsError::NoAnswer)?;
    let total = maturity - monthly * f64::from(months);
    let interest = if total > 0.0 { total } else { 0.0 };
    let tenure = days(fd.start_date, fd.maturity_date) + 1;
    if tenure <= 0 {
        return Ok(0.0);
    }
    #[allow(clippy::cast_precision_loss)] // day counts
    Ok(interest * ((days(from, to) + 1) as f64 / tenure as f64))
}

/// Fixed and recurring deposits: interest that accrued in the year, taxed at slab.
fn accrued_interest(h: &Holding<'_>, fy: Fy) -> Result<TaxGains> {
    let asset = &**h.asset;
    let Some(fd) = h.deposit else {
        return Ok(zero(asset, true));
    };
    let (start, end) = (fy.first_day(), fy.last_day());
    if fd.start_date > end || fd.maturity_date < start {
        return Ok(zero(asset, true));
    }
    let effective_end = end.min(fd.maturity_date);
    let prior = fd
        .start_date
        .max(start.yesterday().map_err(|_| GainsError::NoAnswer)?);
    if prior >= effective_end {
        return Ok(zero(asset, true));
    }
    let interest = if fd.fd_type == dhan_domain::DepositType::Fd {
        let value = |on: Date| {
            fd_current_value(
                rupees(fd.principal),
                fd.interest_rate_pct,
                fd.compounding,
                fd.start_date,
                fd.maturity_date,
                on,
            )
            .ok_or(GainsError::NoAnswer)
        };
        let earned = value(effective_end)? - value(prior)?;
        if earned > 0.0 { earned } else { 0.0 }
    } else {
        rd_interest(fd, fd.start_date.max(start), end.min(fd.maturity_date))?
    };
    Ok(TaxGains {
        st_gain: interest,
        has_slab: true,
        ltcg_slab: true,
        ..zero(asset, true)
    })
}

/// The holding's gains in the year, or `None` for a kind that has none (PPF).
///
/// # Errors
/// What Python stops with: lots that cannot be built, no rules for the year, no EPF rate, or
/// a deposit formula with no answer.
pub fn gains_of(
    h: &Holding<'_>,
    p: &Portfolio,
    cx: &Context<'_>,
    fy: Fy,
) -> Result<Option<TaxGains>> {
    Ok(Some(match h.asset.asset_type {
        AssetType::Ppf => return Ok(None),
        AssetType::StockIn | AssetType::StockUs | AssetType::Mf | AssetType::Gold => {
            fifo(h, cx, fy)?
        }
        AssetType::Sgb => sgb(h, cx, fy)?,
        AssetType::Rsu => rsu(h, cx, fy)?,
        AssetType::Nps => nps(h, fy),
        AssetType::Epf => epf(h, p, fy)?,
        AssetType::RealEstate => real_estate(h, cx, fy)?,
        AssetType::Fd | AssetType::Rd => accrued_interest(h, fy)?,
    }))
}
