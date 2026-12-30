//! What the ports of the Python builder, validation and filed-return tests share: made-up
//! identities, building a draft, and comparing JSON as Python's `==` does.
#![allow(dead_code, clippy::unwrap_used)]

use dhan_domain::Fy;
use dhan_engine::{Bucket, SetOff};
use dhan_itr::al::Found;
use dhan_itr::draft::{
    CarryForward, Gross, PortfolioFacts, ReturnDraft, TaxSummary, assemble_draft,
};
use dhan_itr::input::ReturnInput;
use dhan_itr::s112a::Schedule112A;
use dhan_itr::validation::{ValidationReport, validate_itr_json};
use dhan_itr::{IncomeBuckets, ItrTaxComputation, TaxOptions, compute_return_tax};
use dhan_rules::{FxRates, IncomeTax, Regime, TaxRules};
use jiff::civil::{Date, date};
use serde_json::{Value, json};

/// Made-up identifiers only: this repository is public. The schemas want a TAN to start
/// with a real city code, so the made-up ones keep `BLR` and nothing else of a real TAN.
pub(crate) const PAN: &str = "ZZZPZ9999Z";
pub(crate) const HUF_PAN: &str = "ZZZHZ9999Z";
pub(crate) const TAN: &str = "BLRZ99999Z";
pub(crate) const TAN2: &str = "BLRZ99998Z";
pub(crate) const MOBILE: &str = "9999999999";
pub(crate) const EMAIL: &str = "taxpayer@example.com";

/// The day the Python tests date their files, where they give one.
pub(crate) const GENERATED_ON: Date = date(2026, 7, 1);

/// `tests.factories.ITR_IDENTITY`, made up.
pub(crate) fn identity() -> Value {
    json!({
        "dob": "1985-04-12",
        "address": {"line1": "1 Test Road", "line2": "Test Area", "city": "Test City",
                    "state_code": "29", "pin": 560_038, "mobile": MOBILE, "email": EMAIL},
        "bank_accounts": [{"bank_name": "Test Bank", "account_number": "123456789", "ifsc": "TEST0000001",
                           "is_refund_account": true}],
        "verification": {"father_name": "Test Father"},
    })
}

/// `base` with the keys of each of `parts` put over it.
pub(crate) fn merged(base: Value, parts: &[Value]) -> Value {
    let mut out = base;
    for part in parts {
        let m = out.as_object_mut().unwrap();
        for (k, v) in part.as_object().unwrap() {
            m.insert(k.clone(), v.clone());
        }
    }
    out
}

pub(crate) fn return_input(doc: Value) -> ReturnInput {
    serde_json::from_value(doc).unwrap()
}

pub(crate) fn summary(doc: Value) -> TaxSummary {
    serde_json::from_value(doc).unwrap()
}

/// No gains, no interest, no losses.
pub(crate) fn no_gains() -> TaxSummary {
    summary(json!({
        "stcg": {"assets": []}, "ltcg": {"assets": []}, "interest": {"assets": []},
        "carryforward_balances": {"stcl": [], "ltcl": []},
    }))
}

/// `assemble_draft(inp, summary)`, with no foreign holdings and no portfolio facts.
pub(crate) fn assemble(inp: &ReturnInput, summary: &TaxSummary) -> ReturnDraft {
    assemble_draft(
        inp,
        summary,
        &[],
        &PortfolioFacts::default(),
        FxRates::bundled(),
    )
    .unwrap()
}

pub(crate) fn rules(fy: &str) -> &'static IncomeTax {
    TaxRules::bundled()
        .year(fy.parse::<Fy>().unwrap())
        .unwrap()
        .income_tax()
        .unwrap()
}

/// `compute_return_tax(buckets, fy, regime=...)` with Python's defaults for the rest.
pub(crate) fn tax(
    buckets: &IncomeBuckets,
    fy: &str,
    regime: Regime,
    options: TaxOptions,
) -> ItrTaxComputation {
    let r = rules(fy);
    compute_return_tax(buckets, regime, r.regime(regime), &r.itr_rates, options)
}

/// `compute_return_tax(buckets, "2025-26")` in the new regime.
pub(crate) fn new_tax(buckets: &IncomeBuckets, options: TaxOptions) -> ItrTaxComputation {
    tax(buckets, "2025-26", Regime::New, options)
}

/// Python's `ReturnDraft` built with empty dicts: every figure zero, nothing listed.
pub(crate) fn blank_draft() -> ReturnDraft {
    let inp = return_input(json!({"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27"}));
    let mut d = assemble(&inp, &no_gains());
    d.form = "ITR2";
    d.form_reasons.clear();
    d.salary_taxable = 0.0;
    d.buckets = IncomeBuckets::default();
    d.gross = Gross::default();
    d.tax = new_tax(&IncomeBuckets::default(), TaxOptions::default());
    d.schedule_112a = Schedule112A::default();
    d.setoff = SetOff::default();
    d.carryforward = CarryForward::default();
    d.foreign_assets.clear();
    d.foreign_accounts.clear();
    d.foreign_income.clear();
    d.foreign_holdings.clear();
    d.dividend_periods.clear();
    d.gain_periods.clear();
    d.provident_fund_interest = 0.0;
    d.bond_interest = 0.0;
    d.portfolio_assets = Found::default();
    d.needs_assets_liabilities = false;
    d.warnings.clear();
    d.comparison.clear();
    d.blockers.clear();
    d
}

/// Python's `gross` dict without `net`: the builder reads the gains as the net, and
/// without `cyl` takes the gains after this year's losses to be the net floored at zero.
pub(crate) fn set_gross(d: &mut ReturnDraft, gains: [(Bucket, f64); 4]) {
    for (b, v) in gains {
        d.gross.gains[b] = v;
        d.gross.net[b] = v;
        d.setoff.current_year[b] = v.max(0.0);
    }
}

/// The issues of the schema alone: Python's `Draft4Validator(schema).iter_errors(doc)`.
pub(crate) fn schema_errors(doc: &Value, form: &str) -> Vec<String> {
    let report = validate_itr_json(doc, "2026-27".parse().unwrap(), form).unwrap();
    report
        .issues
        .iter()
        .filter(|i| i.rule == "schema")
        .map(|i| format!("{}: {}", i.path, i.message))
        .collect()
}

#[track_caller]
pub(crate) fn assert_schema_valid(doc: &Value, form: &str) {
    let errors = schema_errors(doc, form);
    assert!(
        errors.is_empty(),
        "{}",
        errors
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Both layers of the check, for AY 2026-27.
pub(crate) fn validate(doc: &Value, form: &str) -> ValidationReport {
    validate_itr_json(doc, "2026-27".parse().unwrap(), form).unwrap()
}

/// A number in the file, integer or not.
#[track_caller]
pub(crate) fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

/// Python's `==` on JSON: numbers by value whether integer or float, objects whatever the
/// order of their keys.
pub(crate) fn py_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => num(a) == num(b),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w)))
        }
        _ => a == b,
    }
}

#[track_caller]
pub(crate) fn assert_py_eq(got: &Value, want: &Value) {
    assert!(py_eq(got, want), "\n  got  {got}\n  want {want}");
}
