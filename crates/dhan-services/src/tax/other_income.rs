//! Income the tracker cannot see: salary, rent, other. Each source says what it knows per
//! year; the first source that knows a kind wins. Ported from
//! `app/services/tax/other_income.py`.

use std::collections::BTreeMap;

use dhan_domain::{Fy, Paise};
use dhan_itr::{ReturnInput, salary_parts};
use dhan_ports::{ItrReturn, Stored, TaxYear};
use dhan_rules::{IncomeTax, Regime, TaxRules};
use serde::Serialize;

/// Kinds in the order the page lists them.
pub const KINDS: [&str; 3] = ["SALARY", "RENT", "OTHER"];
/// Last year's figure stands in until this year's is known.
const REPEATS: [&str; 2] = ["SALARY", "RENT"];
/// What a typed total holds beyond the tracked income: treated as salary.
pub const UNSPLIT: &str = "UNSPLIT";
/// Allowed on rent for repairs and collection, whatever was spent.
const RENT_DEDUCTION_PCT: f64 = 30.0;

/// One kind of income in one year.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IncomeLine {
    pub kind: String,
    pub amount_inr: f64,
    pub taxable_inr: f64,
    /// `TYPED` or `FORM16`.
    pub source: &'static str,
    /// The year it was given for.
    pub fy: String,
}

/// The largest stored return read, as the filed-return reader allows.
const MAX_RETURN_BYTES: usize = 2 * 1024 * 1024;

/// Year, then kind, then line; years sort as their labels do.
type Known = BTreeMap<String, Vec<(String, IncomeLine)>>;

fn put(known: &mut Known, year: &str, kind: &str, line: IncomeLine) {
    let lines = known.entry(year.to_owned()).or_default();
    if !lines.iter().any(|(k, _)| k == kind) {
        lines.push((kind.to_owned(), line));
    }
}

/// The year's income-tax rules, or, for a year without rules, rules with no standard
/// deduction: what Python's empty block gives.
fn income_rules(rules: &TaxRules, fy_label: &str) -> Option<IncomeTax> {
    let found = fy_label
        .parse::<Fy>()
        .ok()
        .filter(|fy| fy.label() == fy_label)
        .and_then(|fy| rules.year(fy).ok())
        .and_then(|y| y.income_tax().ok())
        .cloned();
    found.or_else(|| {
        let any = rules
            .years()
            .next()
            .and_then(|fy| rules.year(fy).ok())?
            .income_tax()
            .ok()?;
        let mut none = any.clone();
        none.new.standard_deduction = Paise::ZERO;
        none.old.standard_deduction = Paise::ZERO;
        Some(none)
    })
}

/// Salary of the Form 16s attached to each year's returns.
fn form16(rules: &TaxRules, returns: &[Stored<ItrReturn>], known: &mut Known) {
    let mut found: Vec<(String, IncomeLine)> = Vec::new();
    for record in returns {
        // A stored return above the size of any real one is not read on every page.
        let Some(json) = record
            .input_json
            .as_deref()
            .filter(|j| !j.is_empty() && j.len() <= MAX_RETURN_BYTES)
        else {
            continue;
        };
        // Python leaves out a return it cannot read, with a warning.
        let Ok(inp) = ReturnInput::parse_validated(json) else {
            continue;
        };
        let Some(year_rules) = income_rules(rules, &inp.fy_label) else {
            continue;
        };
        let parts = salary_parts(&inp, Regime::New, &year_rules);
        if parts.net != 0 || parts.gross != 0 {
            #[allow(clippy::cast_precision_loss)] // whole rupees
            let line = IncomeLine {
                kind: "SALARY".into(),
                amount_inr: if parts.gross == 0 {
                    parts.net
                } else {
                    parts.gross
                } as f64,
                taxable_inr: parts.net as f64,
                source: "FORM16",
                fy: record.fy_label.clone(),
            };
            // A later return of the same year replaces the earlier one, as in Python's dict.
            found.retain(|(y, _)| *y != record.fy_label);
            found.push((record.fy_label.clone(), line));
        }
    }
    for (year, line) in found {
        put(known, &year, "SALARY", line);
    }
}

fn taxable(rules: &TaxRules, kind: &str, amount: f64, fy: &str) -> f64 {
    match kind {
        "SALARY" => {
            let deduction =
                income_rules(rules, fy).map_or(0.0, |r| r.new.standard_deduction.to_rupees_f64());
            let left = amount - deduction;
            if left > 0.0 { left } else { 0.0 }
        }
        "RENT" => amount * (100.0 - RENT_DEDUCTION_PCT) / 100.0,
        _ => amount,
    }
}

/// Figures the member typed per year.
fn typed(rules: &TaxRules, years: &[TaxYear], known: &mut Known) {
    for year in years {
        for (kind, paise) in &year.income {
            let amount = crate::returns::rupees(Paise(*paise));
            let line = IncomeLine {
                kind: kind.clone(),
                amount_inr: amount,
                taxable_inr: taxable(rules, kind, amount, &year.fy_label),
                source: "TYPED",
                fy: year.fy_label.clone(),
            };
            put(known, &year.fy_label, kind, line);
        }
    }
}

/// The year's lines. `tracked` gives a year's income from holdings, which a typed total
/// includes; only the latest such year's is asked for.
pub fn other_income(
    rules: &TaxRules,
    returns: &[Stored<ItrReturn>],
    years: &[TaxYear],
    fy: &str,
    tracked: impl FnOnce(&str) -> f64,
) -> Vec<IncomeLine> {
    let mut known = Known::new();
    form16(rules, returns, &mut known);
    typed(rules, years, &mut known);
    let totals: BTreeMap<&str, f64> = years
        .iter()
        .filter_map(|y| y.total_income_inr.map(|t| (y.fy_label.as_str(), t)))
        .collect();
    let mut labels: Vec<&str> = known
        .keys()
        .map(String::as_str)
        .chain(totals.keys().copied())
        .collect();
    labels.sort_unstable();
    labels.dedup();
    let mut found: Vec<(String, IncomeLine)> = Vec::new();
    let has = |found: &[(String, IncomeLine)], k: &str| found.iter().any(|(kind, _)| kind == k);
    for year in labels.into_iter().rev().filter(|y| *y <= fy) {
        let Some(lines) = known.get(year) else {
            if found.is_empty() {
                let left = totals[year] - tracked(year);
                let rest = if left > 0.0 { left } else { 0.0 };
                found.push((
                    UNSPLIT.into(),
                    IncomeLine {
                        kind: UNSPLIT.into(),
                        amount_inr: rest,
                        taxable_inr: rest,
                        source: "TYPED",
                        fy: year.into(),
                    },
                ));
            }
            break; // a total covers every kind: nothing older is looked at
        };
        for (kind, line) in lines {
            if (year == fy || REPEATS.contains(&kind.as_str())) && !has(&found, kind) {
                found.push((kind.clone(), line.clone()));
            }
        }
        if REPEATS.iter().all(|k| has(&found, k)) {
            break;
        }
    }
    KINDS
        .iter()
        .chain(std::iter::once(&UNSPLIT))
        .filter_map(|k| {
            found
                .iter()
                .find(|(kind, _)| kind == k)
                .map(|(_, l)| l.clone())
        })
        .filter(|l| l.amount_inr > 0.0)
        .collect()
}
