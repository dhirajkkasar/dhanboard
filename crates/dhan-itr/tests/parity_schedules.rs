//! The ITR schedules against the Python app's answers on generated inputs, recorded by
//! `tools/parity/python/record_itr_schedules.py` into
//! `tools/parity/reference/itr_schedules.json`. Every figure must match to the bit and every
//! message word for word.
#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::too_many_lines)]

use dhan_domain::Fy;
use dhan_domain::statements::{AnnualInformation, ChallanReceipt, Form26As, TaxCredit};
use dhan_engine::{Bucket, PerBucket};
use dhan_itr::cfl::{BroughtForwardLoss, build_schedule_bfla, build_schedule_cfl};
use dhan_itr::input::{Dict, ReturnInput};
use dhan_itr::periods::{dividend_period, instalments_paid, split_dividends, split_gains};
use dhan_itr::s112a::{Schedule112ALot, build_schedule_112a};
use dhan_itr::taxes_paid as tp;
use dhan_rules::{IncomeTax, TaxRules};
use jiff::civil::Date;
use serde_json::{Value, json};

fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/parity/reference/itr_schedules.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn rules() -> &'static IncomeTax {
    TaxRules::bundled()
        .year("2025-26".parse::<Fy>().unwrap())
        .unwrap()
        .income_tax()
        .unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn s(v: &Value) -> String {
    v.as_str().unwrap().to_owned()
}

fn day(v: &Value) -> Date {
    v.as_str().unwrap().parse().unwrap()
}

/// The same JSON: numbers by value to the bit, integer and float alike when equal, objects
/// with their keys in the same order.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => f(a).to_bits() == f(b).to_bits(),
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

fn credit(v: &Value) -> TaxCredit {
    TaxCredit {
        name: s(&v["name"]),
        tan: s(&v["tan"]),
        section: s(&v["section"]),
        gross: f(&v["gross"]),
        tax: f(&v["tax"]),
        unconfirmed: f(&v["unconfirmed"]),
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(s).collect()
}

fn changed(inp: &ReturnInput) -> Value {
    let d = serde_json::to_value(inp).unwrap();
    let mut out = serde_json::Map::new();
    for k in [
        "other_income",
        "ais",
        "tds_credits",
        "tcs_credits",
        "challans",
    ] {
        out.insert(k.into(), d[k].clone());
    }
    out.into()
}

#[test]
fn taxes_paid() {
    let reference = reference();
    let r = rules();
    let mut bad = Vec::new();
    for (i, case) in reference["taxes"].as_array().unwrap().iter().enumerate() {
        let inp: ReturnInput = serde_json::from_value(case["in"].clone()).unwrap();
        check(
            "problems",
            i,
            &json!(tp::problems(&inp)),
            &case["problems"],
            &mut bad,
        );
        let undeclared = tp::undeclared_income(&inp, f(&case["interest"]), f(&case["dividends"]));
        check(
            "undeclared",
            i,
            &json!(undeclared),
            &case["undeclared"],
            &mut bad,
        );
        let keys: Vec<Value> = inp
            .challans
            .iter()
            .zip(case["challan_keys"].as_array().unwrap())
            .map(|(c, python)| {
                if python.is_null() {
                    Value::Null
                } else {
                    {
                        let (bsr, date, serial) = tp::challan_key(c);
                        let number = match serial {
                            tp::Serial::Number(d) => json!(d.parse::<i64>().unwrap()),
                            tp::Serial::NotANumber => json!(-1),
                        };
                        json!([bsr, date, number])
                    }
                }
            })
            .collect();
        check(
            "challan_keys",
            i,
            &json!(keys),
            &case["challan_keys"],
            &mut bad,
        );
        if let Some(built) = case.get("build") {
            for form in ["ITR-1", "ITR-2"] {
                let (blocks, paid) = tp::build(&inp, form, r);
                check(form, i, &json!([blocks, paid]), &built[form], &mut bad);
            }
        }
        let st = &case["26as"]["statement"];
        let statement = Form26As {
            pan: s(&st["pan"]),
            fy_label: s(&st["fy_label"]),
            tds: st["tds"].as_array().unwrap().iter().map(credit).collect(),
            tcs: st["tcs"].as_array().unwrap().iter().map(credit).collect(),
            warnings: strings(&st["warnings"]),
        };
        let mut merged = inp.clone();
        let notes = tp::merge_26as(&mut merged, &statement);
        check(
            "26as notes",
            i,
            &json!(notes),
            &case["26as"]["notes"],
            &mut bad,
        );
        check(
            "26as after",
            i,
            &changed(&merged),
            &case["26as"]["after"],
            &mut bad,
        );

        let a = &case["ais"]["statement"];
        let ais = AnnualInformation {
            pan: s(&a["pan"]),
            fy_label: s(&a["fy_label"]),
            savings_interest: f(&a["savings_interest"]),
            deposit_interest: f(&a["deposit_interest"]),
            other_interest: f(&a["other_interest"]),
            refund_interest: f(&a["refund_interest"]),
            dividends: f(&a["dividends"]),
            sales: f(&a["sales"]),
            payers: a["payers"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.as_object()
                            .unwrap()
                            .iter()
                            .map(|(p, x)| (p.clone(), f(x)))
                            .collect(),
                    )
                })
                .collect(),
            warnings: strings(&a["warnings"]),
        };
        let mut merged = inp.clone();
        let notes = tp::merge_ais(&mut merged, &ais);
        check(
            "ais notes",
            i,
            &json!(notes),
            &case["ais"]["notes"],
            &mut bad,
        );
        check(
            "ais after",
            i,
            &changed(&merged),
            &case["ais"]["after"],
            &mut bad,
        );

        if let Some(c) = case.get("challan") {
            let rc = &c["receipt"];
            let receipt = ChallanReceipt {
                pan: s(&rc["pan"]),
                fy_label: s(&rc["fy_label"]),
                bsr_code: s(&rc["bsr_code"]),
                date: s(&rc["date"]),
                serial: s(&rc["serial"]),
                amount: f(&rc["amount"]),
            };
            let mut merged = inp.clone();
            tp::merge_challan(&mut merged, &receipt);
            check("challan after", i, &changed(&merged), &c["after"], &mut bad);
        }
    }
    finish(&bad);
}

#[test]
fn losses_carried_forward() {
    let reference = reference();
    let mut bad = Vec::new();
    for (i, case) in reference["cfl"].as_array().unwrap().iter().enumerate() {
        let v = &case["in"];
        let bf: Vec<BroughtForwardLoss> = v["bf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| BroughtForwardLoss {
                loss_type: serde_json::from_value(b["loss_type"].clone()).unwrap(),
                ay_label: s(&b["ay_label"]),
                amount: f(&b["amount"]),
                remaining: f(&b["remaining"]),
                filing_date: s(&b["filing_date"]),
            })
            .collect();
        let got = build_schedule_cfl(
            v["current_ay"].as_str().unwrap(),
            &bf,
            f(&v["setoff_stcl"]),
            f(&v["setoff_ltcl"]),
            f(&v["created_stcl"]),
            f(&v["created_ltcl"]),
        );
        check("cfl", i, &got.into(), &case["out"], &mut bad);
    }
    for (i, case) in reference["bfla"].as_array().unwrap().iter().enumerate() {
        let v = &case["in"];
        let per = |x: &Value| {
            let mut p = PerBucket::default();
            for b in [
                Bucket::Stcg111a,
                Bucket::StcgSlab,
                Bucket::Ltcg112a,
                Bucket::LtcgOther,
            ] {
                p[b] = f(&x[b.as_str()]);
            }
            p
        };
        let got = build_schedule_bfla(
            &per(&v[0]),
            &per(&v[1]),
            f(&v[2]["cf_stcl_used"]),
            f(&v[2]["cf_ltcl_used"]),
            f(&v[3]),
            f(&v[4]),
            f(&v[5]),
        );
        check("bfla", i, &got.into(), &case["out"], &mut bad);
    }
    finish(&bad);
}

#[test]
fn schedule_112a() {
    let reference = reference();
    let mut bad = Vec::new();
    for (i, case) in reference["s112a"].as_array().unwrap().iter().enumerate() {
        let lots: Vec<Schedule112ALot> = case["in"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| Schedule112ALot {
                isin: s(&l["isin"]),
                name: s(&l["name"]),
                units: f(&l["units"]),
                buy_date: day(&l["buy_date"]),
                cost_per_unit: f(&l["cost_per_unit"]),
                sale_price_per_unit: f(&l["sale_price_per_unit"]),
                fmv_31jan2018_per_unit: f(&l["fmv_31jan2018_per_unit"]),
                transfer_expenses: f(&l["transfer_expenses"]),
            })
            .collect();
        let s = build_schedule_112a(&lots);
        let rows: Vec<Value> = s
            .rows
            .iter()
            .map(|r| {
                json!({
                    "share_on_or_before": r.share_on_or_before, "isin": r.isin, "name": r.name, "units": r.units,
                    "sale_price_per_unit": r.sale_price_per_unit, "tot_sale_value": r.tot_sale_value,
                    "cost_acq_without_indx": r.cost_acq_without_indx, "acquisition_cost": r.acquisition_cost,
                    "ltcg_before_lower": r.ltcg_before_lower, "fmv_per_unit": r.fmv_per_unit, "tot_fmv": r.tot_fmv,
                    "exp_transfer": r.exp_transfer, "total_deductions": r.total_deductions, "balance": r.balance,
                })
            })
            .collect();
        let got = json!({
            "rows": rows, "sale_value": s.sale_value, "cost_acq_without_indx": s.cost_acq_without_indx,
            "acquisition_cost": s.acquisition_cost, "ltcg_before_lower": s.ltcg_before_lower, "tot_fmv": s.tot_fmv,
            "exp_transfer": s.exp_transfer, "deductions": s.deductions, "balance": s.balance, "total_balance": s.total_balance,
        });
        check("112a", i, &got, &case["out"], &mut bad);
    }
    finish(&bad);
}

fn dict(v: &Value) -> Dict<f64> {
    v.as_object()
        .unwrap()
        .iter()
        .map(|(k, x)| (k.clone(), f(x)))
        .collect()
}

#[test]
fn advance_tax_periods() {
    let reference = reference();
    let mut bad = Vec::new();
    for (i, case) in reference["periods"].as_array().unwrap().iter().enumerate() {
        let dated: Vec<(Date, f64)> = case["dated"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (day(&p[0]), f(&p[1])))
            .collect();
        check(
            "gains",
            i,
            &json!(split_gains(&dated, case["left"].as_i64().unwrap(), 2025)),
            &case["gains"],
            &mut bad,
        );
        let total = case["total"].as_i64().unwrap();
        check(
            "dividends",
            i,
            &json!(split_dividends(
                total,
                &dict(&case["typed"]),
                &dict(&case["portfolio"])
            )),
            &case["dividends"],
            &mut bad,
        );
        let periods: Vec<Option<&str>> = case["days"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| dividend_period(day(d), 2025))
            .collect();
        check(
            "dividend_period",
            i,
            &json!(periods),
            &case["dividend_period"],
            &mut bad,
        );
        for p in case["instalments"].as_array().unwrap() {
            check(
                "instalments",
                i,
                &json!(instalments_paid(day(&p[0]), day(&p[1]))),
                &p[2],
                &mut bad,
            );
        }
    }
    finish(&bad);
}
