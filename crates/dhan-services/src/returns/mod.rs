//! Returns of each holding, by kind. Ported from `app/services/returns/strategies`.
//!
//! Each asset type has a strategy. A strategy answers a few questions (what was invested,
//! what it is worth, which payments XIRR sees) and [`Strategy::compute`] puts the answers
//! together; most strategies answer only some questions themselves and keep the defaults
//! for the rest, as the Python classes override only some hooks.

mod benchmark;
mod market;
pub mod portfolio;
pub mod retirement;
mod service;
mod valuation;

use dhan_domain::{Asset, AssetType, Fy, Txn, py_round, py_sum};
use dhan_engine::{LotError, LotMatch, compute_xirr};
use dhan_ports::{Deposit, Portfolio, Price, Stored, Valuation};
use dhan_rules::{Holding as RuleHolding, SchemeList, TaxRules};
use jiff::civil::Date;
use serde::Serialize;

pub use benchmark::{Benchmark, BenchmarkService, Comparison, FundPrices, INDEX_FUND, IndexFund};
pub use market::Market;
pub use service::{LotsPage, PortfolioPage, ReturnsService};
pub use valuation::{Epf, FixedDeposit, Ppf, RealEstate, RecurringDeposit};

/// What a holding has returned, as each strategy reports it. Money in rupees, as in Python.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AssetReturns {
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub is_active: bool,
    pub invested: Option<f64>,
    pub current_value: Option<f64>,
    /// Unrealised profit.
    pub current_pnl: Option<f64>,
    pub current_pnl_pct: Option<f64>,
    /// Realised and unrealised profit, dividends and fees, over the holding's life.
    pub alltime_pnl: Option<f64>,
    pub xirr: Option<f64>,
    pub cagr: Option<f64>,
    /// Why a figure is missing.
    pub message: Option<String>,
    pub total_units: Option<f64>,
    pub avg_price: Option<f64>,
    pub current_price: Option<f64>,
    pub price_is_stale: Option<bool>,
    /// As Python's `isoformat()` of the stored time.
    pub price_fetched_at: Option<String>,
    pub st_unrealised_gain: Option<f64>,
    pub lt_unrealised_gain: Option<f64>,
    pub st_realised_gain: Option<f64>,
    pub lt_realised_gain: Option<f64>,
    pub maturity_amount: Option<f64>,
    pub accrued_value_today: Option<f64>,
    pub days_to_maturity: Option<i64>,
    pub taxable_interest: Option<f64>,
    pub potential_tax_30pct: Option<f64>,
    /// EPF: paid into the pension scheme (EPS), in none of the figures above.
    pub pension_contributed: Option<f64>,
}

/// One open lot, with its unrealised gain at today's price.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OpenLotRow {
    pub lot_id: String,
    pub buy_date: Date,
    pub units: f64,
    pub buy_price_per_unit: f64,
    pub buy_amount_inr: f64,
    pub current_price: f64,
    pub current_value: f64,
    pub holding_days: i64,
    pub is_short_term: bool,
    pub unrealised_gain: f64,
    pub unrealised_gain_pct: f64,
}

/// Why a holding's returns cannot be worked out. Python stops with an exception in each case,
/// and the pages that list holdings leave the holding out.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ReturnsError {
    #[error(transparent)]
    Lots(#[from] LotError),
    /// The deposit or growth formula has no real answer for these figures.
    #[error("the {0} has no answer for this holding's figures")]
    NoAnswer(&'static str),
}

pub type Result<T> = std::result::Result<T, ReturnsError>;

/// A holding and everything its figures come from.
#[derive(Clone, Copy, Debug)]
pub struct Holding<'a> {
    pub asset: &'a Stored<Asset>,
    /// Newest first, the last saved first on a day: the repositories' order, which decides
    /// the order of sums and of lots bought on one day.
    pub txns: &'a [Stored<Txn>],
    /// Newest first.
    pub valuations: &'a [Stored<Valuation>],
    pub deposit: Option<&'a Deposit>,
    pub price: Option<&'a Price>,
}

impl<'a> Holding<'a> {
    /// The holding as the portfolio has it.
    pub fn of(portfolio: &'a Portfolio, asset: &'a Stored<Asset>) -> Holding<'a> {
        Holding {
            asset,
            txns: portfolio.txns_of(asset.id),
            valuations: portfolio.valuations_of(asset.id),
            deposit: portfolio.deposit(asset.id).map(|d| &**d),
            price: portfolio.price(asset.id),
        }
    }
}

/// What is the same for every holding: the day, and the tax rules that decide which lots are
/// short term.
#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    pub today: Date,
    pub rules: &'a TaxRules,
    pub schemes: &'a SchemeList,
}

impl Context<'_> {
    /// Days held below which a lot bought on `bought` and sold (or valued) on `on` is short
    /// term, by the rules of the financial year of `on`; `fallback` when the rules have no
    /// answer (a year without a file, say), as in Python.
    pub fn stcg_days(&self, asset: &Asset, bought: Date, on: Date, fallback: u32) -> u32 {
        let Ok(fy) = Fy::containing(on) else {
            return fallback;
        };
        self.rules
            .year(fy)
            .and_then(|rules| {
                rules.capital_gains(
                    &RuleHolding {
                        asset_type: asset.asset_type,
                        class: Some(asset.asset_class.into()),
                        isin: asset.identifier.as_deref(),
                        bought: Some(bought),
                    },
                    self.schemes,
                )
            })
            .map_or(fallback, |rule| rule.stcg_days)
    }
}

/// Rupees from stored paise, as Python's `amount_inr / 100`.
#[allow(clippy::cast_precision_loss)] // paise far below 2^53
pub fn rupees(paise: dhan_domain::Paise) -> f64 {
    paise.0 as f64 / 100.0
}

/// Days from `from` to `to`, as Python's `(to - from).days`.
pub(crate) fn days(from: Date, to: Date) -> i64 {
    i64::from((to - from).get_days())
}

/// How one kind of holding answers the questions its returns are made of. The defaults are
/// Python's `AssetReturnsStrategy`.
pub trait Strategy: Sync {
    /// Money put in: by default every purchase, contribution and vest.
    fn invested(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Option<f64>> {
        Ok(Some(money_in(h.txns.iter())))
    }

    /// What the holding is worth today; `None` when it cannot be told.
    fn current_value(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<Option<f64>>;

    /// Payments for the holding's XIRR, money in positive (the opposite of how they are
    /// stored); [`Strategy::compute`] adds today's value. By default every row that moves money.
    fn cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        Ok(h.txns
            .iter()
            .filter(|t| !t.kind.is_excluded_from_xirr())
            .map(|t| (t.date, -rupees(t.amount)))
            .collect())
    }

    /// Payments for the portfolio's XIRR, as stored (money in negative), without today's
    /// value, which is added once for the whole portfolio.
    fn portfolio_cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        Ok(h.txns
            .iter()
            .filter(|t| !t.kind.is_excluded_from_xirr())
            .map(|t| (t.date, rupees(t.amount)))
            .collect())
    }

    /// The lots still held. Only holdings bought in units have lots.
    fn open_lots(&self, _h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<OpenLotRow>> {
        Ok(Vec::new())
    }

    /// Each sale matched against the lots it closed, for holdings bought in units.
    fn matched_sells(&self, _h: &Holding<'_>) -> Result<Vec<LotMatch>> {
        Ok(Vec::new())
    }

    /// The holding's returns.
    fn compute(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<AssetReturns> {
        base_compute(self, h, cx)
    }
}

/// Every purchase, contribution and vest, in rupees: Python's sum of outflows, 0 for none.
pub(crate) fn money_in<'t>(txns: impl Iterator<Item = &'t Stored<Txn>>) -> f64 {
    py_sum(
        txns.filter(|t| t.kind.is_money_in())
            .map(|t| rupees(t.amount).abs()),
    )
}

/// The returns every strategy starts from: invested, value, unrealised profit and XIRR.
pub(crate) fn base_compute<S: Strategy + ?Sized>(
    s: &S,
    h: &Holding<'_>,
    cx: &Context<'_>,
) -> Result<AssetReturns> {
    let invested = s.invested(h, cx)?;
    let current = s.current_value(h, cx)?;
    let mut flows = s.cashflows(h, cx)?;
    if let Some(value) = current.filter(|v| *v > 0.0) {
        flows.push((cx.today, -value));
    }
    let xirr = compute_xirr(&flows);
    let pnl = match (current, invested) {
        (Some(c), Some(i)) if c > 0.0 && i > 0.0 => Some(c - i),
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
        alltime_pnl: pnl,
        xirr,
        ..named(h)
    })
}

/// The holding's names and nothing else.
pub(crate) fn named(h: &Holding<'_>) -> AssetReturns {
    AssetReturns {
        asset_id: h.asset.id,
        asset_name: h.asset.name.clone(),
        asset_type: h.asset.asset_type,
        is_active: h.asset.is_active,
        invested: None,
        current_value: None,
        current_pnl: None,
        current_pnl_pct: None,
        alltime_pnl: None,
        xirr: None,
        cagr: None,
        message: None,
        total_units: None,
        avg_price: None,
        current_price: None,
        price_is_stale: None,
        price_fetched_at: None,
        st_unrealised_gain: None,
        lt_unrealised_gain: None,
        st_realised_gain: None,
        lt_realised_gain: None,
        maturity_amount: None,
        accrued_value_today: None,
        days_to_maturity: None,
        taxable_interest: None,
        potential_tax_30pct: None,
        pension_contributed: None,
    }
}

/// Money out plus today's value less money in, over the holding's whole life: realised and
/// unrealised profit, dividends and fees in one sum, from the payments the portfolio's XIRR
/// uses. `None` with no payments, or for an open holding without a value.
pub(crate) fn alltime_pnl<S: Strategy + ?Sized>(
    s: &S,
    h: &Holding<'_>,
    cx: &Context<'_>,
    current: Option<f64>,
) -> Result<Option<f64>> {
    let flows = s.portfolio_cashflows(h, cx)?;
    if flows.is_empty() || (h.asset.is_active && current.is_none()) {
        return Ok(None);
    }
    let held = if h.asset.is_active {
        current.unwrap_or(0.0)
    } else {
        0.0
    };
    Ok(Some(py_round(py_sum(flows.iter().map(|f| f.1)) + held, 2)))
}

/// The strategy of an asset type.
pub fn strategy(asset_type: AssetType) -> &'static dyn Strategy {
    static STOCK_IN: Market = Market::plain(365);
    static STOCK_US: Market = Market::plain(730);
    static RSU: Market = Market::plain(730);
    static NPS: Market = Market::plain(365);
    static SGB: Market = Market::plain(365);
    static MF: Market = Market::by_rule(365);
    static GOLD: Market = Market::by_rule(730);
    match asset_type {
        AssetType::StockIn => &STOCK_IN,
        AssetType::StockUs => &STOCK_US,
        AssetType::Rsu => &RSU,
        AssetType::Mf => &MF,
        AssetType::Nps => &NPS,
        AssetType::Gold => &GOLD,
        AssetType::Sgb => &SGB,
        AssetType::Fd => &FixedDeposit,
        AssetType::Rd => &RecurringDeposit,
        AssetType::Ppf => &Ppf,
        AssetType::RealEstate => &RealEstate,
        AssetType::Epf => &Epf,
    }
}

#[cfg(test)]
mod tests;
