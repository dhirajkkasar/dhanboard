//! Holdings valued from a passbook, a valuation or a deposit's terms: PPF, EPF, property,
//! fixed and recurring deposits. Ported from `valuation_based.py` and the asset types built
//! on it.

use dhan_domain::{Txn, TxnType, py_round, py_sum};
use dhan_engine::{
    calendar_months, fd_current_value, fd_maturity, is_pension, latest_by_date, rd_maturity,
    years_between,
};
use dhan_ports::{Deposit, Stored};
use jiff::civil::Date;

/// The longest recurring deposit worked out: 100 years of instalments. A longer one comes
/// only from a mistyped date, and would make every page add up hundreds of thousands of
/// instalments (Python does; here it is left out as having no answer).
const MAX_INSTALMENTS: u32 = 1200;

use super::{
    AssetReturns, Context, Holding, Result, ReturnsError, Strategy, alltime_pnl, base_compute,
    days, money_in, named, rupees,
};

const NO_VALUATION: &str = "No valuation entry found. Add one via /assets/{id}/valuations.";

/// The latest valuation's value; `None` without one.
fn latest_value(h: &Holding<'_>) -> Option<f64> {
    latest_by_date(h.valuations, |v| v.date).map(|v| rupees(v.value))
}

/// The common figures, the all-time profit, and a note when there is no valuation.
fn valued<S: Strategy + ?Sized>(s: &S, h: &Holding<'_>, cx: &Context<'_>) -> Result<AssetReturns> {
    let mut r = base_compute(s, h, cx)?;
    r.alltime_pnl = alltime_pnl(s, h, cx, r.current_value)?;
    if r.current_value.is_none() {
        r.message = Some(NO_VALUATION.into());
    }
    Ok(r)
}

/// What the closed holding paid out at the end: by default the last valuation.
fn last_valuation(h: &Holding<'_>) -> Option<(Date, f64)> {
    latest_by_date(h.valuations, |v| v.date).map(|v| (v.date, rupees(v.value)))
}

/// Money the investor paid in or took out. Interest stays out: it builds up inside the
/// account and is in the value already, or in the closing amount. A closed holding needs its
/// exit: a recorded withdrawal as it is, otherwise `closing`. With neither it is left out.
fn money_moved<'t>(
    txns: impl Iterator<Item = &'t Stored<Txn>>,
    h: &Holding<'_>,
    closing: impl FnOnce() -> Result<Option<(Date, f64)>>,
) -> Result<Vec<(Date, f64)>> {
    let mut flows: Vec<(Date, f64)> = txns
        .filter(|t| t.kind != TxnType::Interest && !t.kind.is_excluded_from_xirr())
        .map(|t| (t.date, rupees(t.amount)))
        .collect();
    if h.asset.is_active || flows.iter().any(|f| f.1 > 0.0) {
        return Ok(flows);
    }
    Ok(match closing()? {
        Some(end) => {
            flows.push(end);
            flows
        }
        None => Vec::new(),
    })
}

/// Property: valued as last typed in.
#[derive(Debug)]
pub struct RealEstate;

impl Strategy for RealEstate {
    fn current_value(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Option<f64>> {
        Ok(latest_value(h))
    }

    fn portfolio_cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        money_moved(h.txns.iter(), h, || Ok(last_valuation(h)))
    }

    fn compute(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<AssetReturns> {
        valued(self, h, cx)
    }
}

/// PPF: valued from the passbook.
#[derive(Debug)]
pub struct Ppf;

impl Strategy for Ppf {
    fn current_value(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Option<f64>> {
        Ok(latest_value(h))
    }

    /// Deposits and withdrawals only: the yearly interest stays in the account and is in
    /// the balance already.
    fn cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        Ok(h.txns
            .iter()
            .filter(|t| t.kind != TxnType::Interest && !t.kind.is_excluded_from_xirr())
            .map(|t| (t.date, -rupees(t.amount)))
            .collect())
    }

    fn portfolio_cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        money_moved(h.txns.iter(), h, || Ok(last_valuation(h)))
    }

    fn compute(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<AssetReturns> {
        valued(self, h, cx)
    }
}

/// EPF: what the employee and employer put in, plus interest, less withdrawals. The pension
/// share (EPS) is in none of it: it buys a pension that depends on salary and service, earns
/// no interest and cannot be withdrawn, so it is reported on its own.
#[derive(Debug)]
pub struct Epf;

impl Epf {
    fn provident<'h>(h: &Holding<'h>) -> impl Iterator<Item = &'h Stored<Txn>> {
        h.txns.iter().filter(|t| !is_pension(t.notes.as_deref()))
    }

    fn contributions(h: &Holding<'_>) -> f64 {
        py_sum(
            Self::provident(h)
                .filter(|t| t.kind == TxnType::Contribution)
                .map(|t| rupees(t.amount).abs()),
        )
    }
}

impl Strategy for Epf {
    fn invested(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Option<f64>> {
        Ok(Some(Self::contributions(h)))
    }

    fn current_value(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Option<f64>> {
        let invested = Self::contributions(h);
        if invested == 0.0 {
            return Ok(None);
        }
        let interest = py_sum(
            Self::provident(h)
                .filter(|t| t.kind == TxnType::Interest)
                .map(|t| rupees(t.amount)),
        );
        let withdrawals = py_sum(
            Self::provident(h)
                .filter(|t| matches!(t.kind, TxnType::Withdrawal | TxnType::Transfer))
                .map(|t| rupees(t.amount).abs()),
        );
        let balance = invested + interest - withdrawals;
        // Python's max(0.0, balance): the first unless the second is larger.
        Ok(Some(py_round(if balance > 0.0 { balance } else { 0.0 }, 2)))
    }

    /// Contributions only: interest builds up in the account until it is withdrawn, and is
    /// in today's value.
    fn cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        Ok(Self::provident(h)
            .filter(|t| t.kind.is_money_in())
            .map(|t| (t.date, -rupees(t.amount)))
            .collect())
    }

    fn portfolio_cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        money_moved(Self::provident(h), h, || Ok(last_valuation(h)))
    }

    fn compute(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<AssetReturns> {
        let pension = py_sum(
            h.txns
                .iter()
                .filter(|t| t.kind == TxnType::Contribution && is_pension(t.notes.as_deref()))
                .map(|t| rupees(t.amount.abs())),
        );
        Ok(AssetReturns {
            pension_contributed: (pension != 0.0).then_some(pension),
            ..valued(self, h, cx)?
        })
    }
}

/// `Some` result of a deposit formula, or the error Python would have stopped with.
fn answer(x: Option<f64>) -> Result<f64> {
    x.ok_or(ReturnsError::NoAnswer("deposit formula"))
}

/// A fixed deposit: valued by the deposit formula, not by valuations.
#[derive(Debug)]
pub struct FixedDeposit;

impl FixedDeposit {
    fn value(fd: &Deposit, today: Date) -> Result<f64> {
        if fd.is_matured
            && let Some(amount) = fd.maturity_amount
        {
            return Ok(rupees(amount));
        }
        answer(fd_current_value(
            rupees(fd.principal),
            fd.interest_rate_pct,
            fd.compounding,
            fd.start_date,
            fd.maturity_date,
            today,
        ))
    }

    /// What the formula gives at maturity.
    fn formula_maturity(fd: &Deposit) -> Result<f64> {
        answer(fd_maturity(
            rupees(fd.principal),
            fd.interest_rate_pct,
            fd.compounding,
            years_between(fd.start_date, fd.maturity_date),
        ))
    }
}

impl Strategy for FixedDeposit {
    /// The principal on the deposit's terms; without terms, the payments in.
    fn invested(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Option<f64>> {
        Ok(Some(match h.deposit {
            Some(fd) => rupees(fd.principal),
            None => money_in(h.txns.iter()),
        }))
    }

    fn current_value(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<Option<f64>> {
        h.deposit.map(|fd| Self::value(fd, cx.today)).transpose()
    }

    /// Payments in, then what the formula pays at maturity: the payment the contract makes.
    fn cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        let mut flows: Vec<(Date, f64)> = h
            .txns
            .iter()
            .filter(|t| t.kind.is_money_in())
            .map(|t| (t.date, -rupees(t.amount)))
            .collect();
        if let Some(fd) = h.deposit {
            flows.push((fd.maturity_date, -Self::formula_maturity(fd)?));
        }
        Ok(flows)
    }

    fn portfolio_cashflows(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        money_moved(h.txns.iter(), h, || match h.deposit {
            None => Ok(last_valuation(h)),
            Some(fd) => Ok(Some(match fd.maturity_amount {
                Some(amount) => (fd.maturity_date, rupees(amount)),
                // Not recorded: what the formula pays.
                None => (fd.maturity_date, Self::value(fd, cx.today)?),
            })),
        })
    }

    fn compute(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<AssetReturns> {
        let invested = self.invested(h, cx)?;
        let current = self.current_value(h, cx)?;
        let flows = self.cashflows(h, cx)?;
        let xirr = dhan_engine::compute_xirr(&flows);
        let pnl = match (current, invested) {
            (Some(c), Some(i)) => Some(c - i),
            _ => None,
        };
        let pnl_pct = match (pnl, invested) {
            (Some(p), Some(i)) if i > 0.0 => Some(p / i * 100.0),
            _ => None,
        };
        let base = AssetReturns {
            invested,
            current_value: current,
            current_pnl: pnl,
            current_pnl_pct: pnl_pct,
            alltime_pnl: alltime_pnl(self, h, cx, current)?,
            xirr,
            ..named(h)
        };
        let Some(fd) = h.deposit else {
            return Ok(AssetReturns {
                message: Some("No FD detail found".into()),
                ..base
            });
        };
        let principal = rupees(fd.principal);
        let maturity = match fd.maturity_amount {
            Some(amount) => rupees(amount),
            None => Self::formula_maturity(fd)?,
        };
        let accrued = if fd.is_matured {
            current
        } else {
            Some(answer(fd_current_value(
                principal,
                fd.interest_rate_pct,
                fd.compounding,
                fd.start_date,
                fd.maturity_date,
                cx.today,
            ))?)
        };
        // Interest already paid out, as posted; otherwise what the formula has earned so far.
        let posted: Vec<f64> = h
            .txns
            .iter()
            .filter(|t| t.kind == TxnType::Interest)
            .map(|t| rupees(t.amount).abs())
            .collect();
        let taxable = if posted.is_empty() {
            let earned = accrued.unwrap_or(f64::NAN) - principal;
            if earned > 0.0 { earned } else { 0.0 }
        } else {
            py_sum(posted)
        };
        Ok(AssetReturns {
            maturity_amount: Some(maturity),
            accrued_value_today: accrued,
            days_to_maturity: Some(days(cx.today, fd.maturity_date).max(0)),
            taxable_interest: Some(taxable),
            potential_tax_30pct: Some(py_round(taxable * 0.30, 2)),
            ..base
        })
    }
}

/// A recurring deposit: one instalment a month, valued by the RD formula.
#[derive(Debug)]
pub struct RecurringDeposit;

impl RecurringDeposit {
    fn months_paid(fd: &Deposit, today: Date) -> u32 {
        calendar_months(fd.start_date, today).min(calendar_months(fd.start_date, fd.maturity_date))
    }

    /// The first `count` instalments, each on the start date's day of the month, or the
    /// month's last day when it is shorter.
    fn instalments(fd: &Deposit, count: u32) -> Result<Vec<(Date, f64)>> {
        if calendar_months(fd.start_date, fd.maturity_date) > MAX_INSTALMENTS {
            return Err(ReturnsError::NoAnswer(
                "recurring deposit of over 100 years",
            ));
        }
        let amount = rupees(fd.principal);
        let start = fd.start_date;
        Ok((0..count)
            .filter_map(|i| {
                let raw = i32::from(start.month()) + i32::try_from(i).ok()?;
                let year = i32::from(start.year()) + (raw - 1).div_euclid(12);
                let month = (raw - 1).rem_euclid(12) + 1;
                let first =
                    Date::new(i16::try_from(year).ok()?, i8::try_from(month).ok()?, 1).ok()?;
                let day = start.day().min(first.days_in_month());
                Some((first.with().day(day).build().ok()?, -amount))
            })
            .collect())
    }

    fn maturity(fd: &Deposit) -> Result<f64> {
        if fd.is_matured
            && let Some(amount) = fd.maturity_amount
        {
            return Ok(rupees(amount));
        }
        answer(rd_maturity(
            rupees(fd.principal),
            fd.interest_rate_pct,
            calendar_months(fd.start_date, fd.maturity_date),
        ))
    }
}

impl Strategy for RecurringDeposit {
    /// The instalments paid so far; without terms, the payments in.
    fn invested(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<Option<f64>> {
        Ok(Some(match h.deposit {
            Some(fd) => f64::from(Self::months_paid(fd, cx.today)) * rupees(fd.principal),
            None => money_in(h.txns.iter()),
        }))
    }

    fn current_value(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<Option<f64>> {
        let Some(fd) = h.deposit else {
            return Ok(None);
        };
        if fd.is_matured
            && let Some(amount) = fd.maturity_amount
        {
            return Ok(Some(rupees(amount)));
        }
        Ok(Some(answer(rd_maturity(
            rupees(fd.principal),
            fd.interest_rate_pct,
            Self::months_paid(fd, cx.today),
        ))?))
    }

    /// Every instalment, and what it pays at maturity.
    fn cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        let Some(fd) = h.deposit else {
            return Ok(Vec::new());
        };
        let total = calendar_months(fd.start_date, fd.maturity_date);
        let mut flows = Self::instalments(fd, total)?;
        flows.push((fd.maturity_date, Self::maturity(fd)?));
        Ok(flows)
    }

    /// The instalments paid so far (only the first is stored as a transaction), and the
    /// payout once closed.
    fn portfolio_cashflows(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        let Some(fd) = h.deposit else {
            return money_moved(h.txns.iter(), h, || Ok(last_valuation(h)));
        };
        if h.asset.is_active {
            return Self::instalments(fd, Self::months_paid(fd, cx.today));
        }
        let total = calendar_months(fd.start_date, fd.maturity_date);
        let payout = match fd.maturity_amount {
            Some(amount) => rupees(amount),
            None => answer(rd_maturity(
                rupees(fd.principal),
                fd.interest_rate_pct,
                total,
            ))?,
        };
        let mut flows = Self::instalments(fd, total)?;
        flows.push((fd.maturity_date, payout));
        Ok(flows)
    }

    fn compute(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<AssetReturns> {
        let invested = self.invested(h, cx)?;
        let current = self.current_value(h, cx)?;
        let flows = self.cashflows(h, cx)?;
        let pnl = match (current, invested) {
            (Some(c), Some(i)) => Some(c - i),
            _ => None,
        };
        let pnl_pct = match (pnl, invested) {
            (Some(p), Some(i)) if i > 0.0 => Some(p / i * 100.0),
            _ => None,
        };
        Ok(AssetReturns {
            invested,
            current_value: current,
            current_pnl: pnl,
            current_pnl_pct: pnl_pct,
            alltime_pnl: alltime_pnl(self, h, cx, current)?,
            xirr: dhan_engine::compute_xirr(&flows),
            maturity_amount: h.deposit.map(Self::maturity).transpose()?,
            days_to_maturity: h.deposit.map(|fd| days(cx.today, fd.maturity_date).max(0)),
            ..named(h)
        })
    }
}
