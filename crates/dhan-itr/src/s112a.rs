//! Schedule 112A, scrip by scrip, from the official ITR-2 schema (AY 2026-27) and CBDT
//! validation rules 84 to 90. Shares bought on or before 31 January 2018 get one row each,
//! with grandfathering; everything bought later is one consolidated row. The 112A exemption
//! is not applied here: it is claimed in Schedule SI. Ported from `itr/schedule_112a.py`.

use dhan_domain::py_sum;
use dhan_engine::{GRANDFATHERING_CUTOFF, py_quantize};
use jiff::civil::Date;

use crate::rounding::rupees;
use crate::taxes_paid::total;

const AE_ISIN: &str = "INNOTREQUIRD";
const AE_NAME: &str = "CONSOLIDATED";

/// One FIFO-matched sale of a listed share or equity fund unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Schedule112ALot {
    pub isin: String,
    pub name: String,
    pub units: f64,
    pub buy_date: Date,
    pub cost_per_unit: f64,
    pub sale_price_per_unit: f64,
    pub fmv_31jan2018_per_unit: f64,
    pub transfer_expenses: f64,
}

/// One row of the schedule, the columns as the schema numbers them.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Schedule112ARow {
    /// `BE` (on or before 31 January 2018) or `AE`.
    pub share_on_or_before: &'static str,
    pub isin: String,
    pub name: String,
    pub units: f64,
    pub sale_price_per_unit: f64,
    pub tot_sale_value: i64,
    pub cost_acq_without_indx: i64,
    pub acquisition_cost: f64,
    pub ltcg_before_lower: i64,
    pub fmv_per_unit: f64,
    pub tot_fmv: i64,
    pub exp_transfer: f64,
    pub total_deductions: i64,
    pub balance: i64,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Schedule112A {
    pub rows: Vec<Schedule112ARow>,
    pub sale_value: i64,
    pub cost_acq_without_indx: i64,
    pub acquisition_cost: i64,
    pub ltcg_before_lower: i64,
    pub tot_fmv: i64,
    pub exp_transfer: i64,
    pub deductions: i64,
    pub balance: i64,
    pub total_balance: i64,
}

/// Four decimal places, halves away from zero. Beyond 28 digits Python raises; the figure
/// passes through here.
fn q4(x: f64) -> f64 {
    py_quantize(x, 4).unwrap_or(x)
}

#[allow(clippy::cast_precision_loss)] // whole rupees well within 2^53
fn be_row(lot: &Schedule112ALot) -> Schedule112ARow {
    let tot_sale = rupees(lot.units * lot.sale_price_per_unit);
    let cost_acq = rupees(lot.units * lot.cost_per_unit);
    let tot_fmv = rupees(lot.units * lot.fmv_31jan2018_per_unit);
    let lower = tot_sale.min(tot_fmv);
    let acquisition_cost = cost_acq.max(lower) as f64;
    let deductions = rupees(acquisition_cost + lot.transfer_expenses);
    Schedule112ARow {
        share_on_or_before: "BE",
        isin: lot.isin.clone(),
        name: lot.name.clone(),
        units: q4(lot.units),
        sale_price_per_unit: q4(lot.sale_price_per_unit),
        tot_sale_value: tot_sale,
        cost_acq_without_indx: cost_acq,
        acquisition_cost,
        ltcg_before_lower: lower,
        fmv_per_unit: q4(lot.fmv_31jan2018_per_unit),
        tot_fmv,
        exp_transfer: q4(lot.transfer_expenses),
        total_deductions: deductions,
        balance: tot_sale.saturating_sub(deductions),
    }
}

#[allow(clippy::cast_precision_loss)] // whole rupees well within 2^53
fn ae_row(lots: &[&Schedule112ALot]) -> Schedule112ARow {
    let units = py_sum(lots.iter().map(|l| l.units));
    let tot_sale = total(lots.iter().map(|l| rupees(l.units * l.sale_price_per_unit)));
    let cost_acq = total(lots.iter().map(|l| rupees(l.units * l.cost_per_unit)));
    let expenses = py_sum(lots.iter().map(|l| l.transfer_expenses));
    let deductions = rupees(cost_acq as f64 + expenses);
    let price = if units == 0.0 {
        0.0
    } else {
        q4(tot_sale as f64 / units)
    };
    Schedule112ARow {
        share_on_or_before: "AE",
        isin: AE_ISIN.into(),
        name: AE_NAME.into(),
        units: q4(units),
        sale_price_per_unit: price,
        tot_sale_value: tot_sale,
        cost_acq_without_indx: cost_acq,
        acquisition_cost: cost_acq as f64,
        ltcg_before_lower: 0,
        fmv_per_unit: 0.0,
        tot_fmv: 0,
        exp_transfer: q4(expenses),
        total_deductions: deductions,
        balance: tot_sale.saturating_sub(deductions),
    }
}

pub fn build_schedule_112a(lots: &[Schedule112ALot]) -> Schedule112A {
    let mut be: Vec<&Schedule112ALot> = lots
        .iter()
        .filter(|l| l.buy_date <= GRANDFATHERING_CUTOFF)
        .collect();
    be.sort_by(|a, b| (a.buy_date, &a.isin).cmp(&(b.buy_date, &b.isin)));
    let ae: Vec<&Schedule112ALot> = lots
        .iter()
        .filter(|l| l.buy_date > GRANDFATHERING_CUTOFF)
        .collect();
    let mut rows: Vec<Schedule112ARow> = be.into_iter().map(be_row).collect();
    if !ae.is_empty() {
        rows.push(ae_row(&ae));
    }
    let sum = |f: fn(&Schedule112ARow) -> i64| total(rows.iter().map(f));
    let balance = sum(|r| r.balance);
    Schedule112A {
        sale_value: sum(|r| r.tot_sale_value),
        cost_acq_without_indx: sum(|r| r.cost_acq_without_indx),
        acquisition_cost: rupees(py_sum(rows.iter().map(|r| r.acquisition_cost))),
        ltcg_before_lower: sum(|r| r.ltcg_before_lower),
        tot_fmv: sum(|r| r.tot_fmv),
        exp_transfer: rupees(py_sum(rows.iter().map(|r| r.exp_transfer))),
        deductions: sum(|r| r.total_deductions),
        balance,
        total_balance: balance,
        rows,
    }
}
