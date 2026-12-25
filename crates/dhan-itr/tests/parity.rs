//! The ITR core against the Python app's answers on generated inputs, recorded by
//! `tools/parity/python/record_itr_core.py` into `tools/parity/reference/itr_core.json`.
//! Every figure must match to the last bit and every message word for word.
#![allow(clippy::unwrap_used, clippy::float_cmp)]

use dhan_domain::Fy;
use dhan_engine::{Bucket, PerBucket};
use dhan_itr::form_selector::FormSelectionInput;
use dhan_itr::input::{Regime, ResidentialStatus, ReturnInput};
use dhan_itr::{deductions, filing, identity, *};
use dhan_rules::{IncomeTax, TaxRules};
use serde_json::{Value, json};

fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/parity/reference/itr_core.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn rules(fy: &Value) -> &'static IncomeTax {
    let fy: Fy = fy.as_str().unwrap().parse().unwrap();
    TaxRules::bundled().year(fy).unwrap().income_tax().unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

/// The same JSON: numbers by value to the bit (sign of zero included), an integer and a
/// float alike when equal, objects with their keys in the same order.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            f(a).to_bits() == f(b).to_bits()
                || (x.as_f64().unwrap().is_nan() && y.as_f64().unwrap().is_nan())
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|((k1, v1), (k2, v2))| k1 == k2 && same(v1, v2))
        }
        _ => a == b,
    }
}

fn check(what: &str, i: usize, rust: &Value, python: &Value, bad: &mut Vec<String>) {
    if !same(rust, python) {
        bad.push(format!("{what} #{i}:\n  rust   {rust}\n  python {python}"));
    }
}

fn finish(bad: &[String]) {
    assert!(
        bad.is_empty(),
        "{} differences, first ones:\n{}",
        bad.len(),
        bad.iter().take(6).cloned().collect::<Vec<_>>().join("\n")
    );
}

fn buckets(v: &Value) -> IncomeBuckets {
    IncomeBuckets {
        salary: f(&v["salary"]),
        other_interest: f(&v["other_interest"]),
        dividends: f(&v["dividends"]),
        foreign_dividends: f(&v["foreign_dividends"]),
        stcg_slab: f(&v["stcg_slab"]),
        stcg_111a: f(&v["stcg_111a"]),
        ltcg_112a: f(&v["ltcg_112a"]),
        ltcg_other_12_5: f(&v["ltcg_other_12_5"]),
    }
}

fn regime(v: &Value) -> Regime {
    v.as_str().unwrap().parse().unwrap()
}

#[test]
fn whole_return_tax() {
    let reference = reference();
    let mut bad = Vec::new();
    for (i, case) in reference["tax"].as_array().unwrap().iter().enumerate() {
        let r = rules(&case["fy"]);
        let o = &case["options"];
        let options = TaxOptions {
            ftc_inr: f(&o["ftc_inr"]),
            chapter_via_inr: f(&o["chapter_via_inr"]),
            resident: o["resident"].as_bool().unwrap(),
            individual: o["individual"].as_bool().unwrap(),
            round_income: o["round_income"].as_bool().unwrap(),
        };
        let reg = regime(&case["regime"]);
        let t = compute_return_tax(
            &buckets(&case["buckets"]),
            reg,
            r.regime(reg),
            &r.itr_rates,
            options,
        );
        check(
            "tax",
            i,
            &serde_json::to_value(t).unwrap(),
            &case["out"],
            &mut bad,
        );
    }
    finish(&bad);
}

#[test]
fn comparison_of_regimes() {
    let reference = reference();
    let mut bad = Vec::new();
    for (i, case) in reference["compare"].as_array().unwrap().iter().enumerate() {
        let per = |v: &Value| PerRegime {
            new: v.get("new").map_or(0.0, f),
            old: v.get("old").map_or(0.0, f),
        };
        let salary = (!case["salary"].is_null()).then(|| per(&case["salary"]));
        let c = compare_regimes(
            &buckets(&case["buckets"]),
            rules(&case["fy"]),
            per(&case["chapter_via"]),
            salary,
            f(&case["ftc"]),
            case["resident"].as_bool().unwrap(),
            case["individual"].as_bool().unwrap(),
        );
        check(
            "compare",
            i,
            &serde_json::to_value(c).unwrap(),
            &case["out"],
            &mut bad,
        );
    }
    finish(&bad);
}

fn salary_json(s: &SalaryParts) -> Value {
    json!({"gross": s.gross, "exempt": s.exempt, "standard": s.standard, "professional": s.professional,
           "net": s.net, "by_employer": s.by_employer})
}

#[test]
fn returns_salary_deductions_identity_and_filing() {
    let reference = reference();
    let r = rules(&json!("2025-26"));
    let mut bad = Vec::new();
    for (i, case) in reference["returns"].as_array().unwrap().iter().enumerate() {
        let inp: ReturnInput = serde_json::from_value(case["in"].clone()).unwrap();
        let due = case["due"].as_str().map(|d| d.parse().unwrap());
        let today = case["today"].as_str().unwrap().parse().unwrap();
        let first = case["first"].as_str().map(|s| s.parse().unwrap());
        let (personal, address) = identity::optional_cells(&inp);
        let got = json!({
            "salary": {"new": salary_json(&salary_parts(&inp, Regime::New, r)), "old": salary_json(&salary_parts(&inp, Regime::Old, r))},
            "claims": deductions::claims(&inp),
            "allowed": {"new": deductions::allowed_for(&inp, Regime::New, r), "old": deductions::allowed_for(&inp, Regime::Old, r)},
            "employer_nps": deductions::employer_nps(&inp),
            "basic_pay_problems": deductions::basic_pay_problems(&inp),
            "deduction_notes": deductions::notes(&inp),
            "schedules": deductions::schedules(&inp),
            "unused_reported": deductions::unused_reported(&inp, r),
            "missing_facts": identity::missing_facts(&inp),
            "assessee_name": identity::assessee_name(&inp),
            "optional_cells": [personal, address],
            "residence_condition": identity::residence_condition(&inp),
            "identity_notes": identity::notes(&inp),
            "bank_rows": identity::bank_rows(&inp.bank_accounts),
            "full_name": inp.full_name(), "is_huf": inp.is_huf(),
            "filing_cells": filing::cells(&inp), "filing_problems": filing::problems(&inp, due),
            "filing_notes": filing::notes(&inp, due, today, first), "first_was_late": filing::first_was_late(&inp, due),
        });
        for (key, python) in case["out"].as_object().unwrap() {
            check(key, i, &got[key], python, &mut bad);
        }
    }
    finish(&bad);
}

fn per_bucket(v: &Value) -> PerBucket {
    let mut p = PerBucket::default();
    for b in [
        Bucket::Stcg111a,
        Bucket::StcgSlab,
        Bucket::Ltcg112a,
        Bucket::LtcgOther,
    ] {
        p[b] = f(&v[b.as_str()]);
    }
    p
}

#[test]
fn the_estimate() {
    let reference = reference();
    let mut bad = Vec::new();
    for (i, case) in reference["estimate"].as_array().unwrap().iter().enumerate() {
        let r = rules(&case["fy"]);
        let v = &case["in"];
        let income = YearIncome {
            salary: f(&v["salary"]),
            slab: v["slab"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, x)| (k.clone(), f(x)))
                .collect(),
            gains: per_bucket(&v["gains"]),
            losses: per_bucket(&v["losses"]),
            cf_stcl: f(&v["cf_stcl"]),
            cf_ltcl: f(&v["cf_ltcl"]),
        };
        let e = estimate_tax(
            &income,
            &r.new,
            &r.itr_rates,
            case["individual"].as_bool().unwrap(),
        );
        let got = json!({"tax": e.tax, "taxable": e.taxable, "rebate": e.rebate, "total": e.total,
                         "total_income": e.total_income, "exemption_used": e.exemption_used, "slab_pct": e.slab_pct});
        check("estimate", i, &got, &case["out"], &mut bad);
    }
    finish(&bad);
}

#[test]
fn the_choice_of_form() {
    let reference = reference();
    let mut bad = Vec::new();
    for (i, case) in reference["form"].as_array().unwrap().iter().enumerate() {
        let v = &case["in"];
        let yes = |k: &str| v[k].as_bool().unwrap();
        let input = FormSelectionInput {
            residential_status: serde_json::from_value::<ResidentialStatus>(
                v["residential_status"].clone(),
            )
            .unwrap(),
            total_income: f(&v["total_income"]),
            ltcg_112a: f(&v["ltcg_112a"]),
            stcg_111a: f(&v["stcg_111a"]),
            other_capital_gains: f(&v["other_capital_gains"]),
            house_property_count: u32::try_from(v["house_property_count"].as_u64().unwrap())
                .unwrap(),
            has_foreign_assets: yes("has_foreign_assets"),
            has_foreign_income: yes("has_foreign_income"),
            has_carry_forward_losses: yes("has_carry_forward_losses"),
            has_unlisted_shares: yes("has_unlisted_shares"),
            has_crypto: yes("has_crypto"),
            is_director: yes("is_director"),
            is_huf: yes("is_huf"),
        };
        let s = select_form(&input);
        check(
            "form",
            i,
            &json!({"form": s.form, "reasons": s.reasons}),
            &case["out"],
            &mut bad,
        );
    }
    finish(&bad);
}
