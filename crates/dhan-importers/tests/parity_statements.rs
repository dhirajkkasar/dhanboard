//! Form 16, Form 26AS, AIS and challan texts read as the Python app reads them: its made-up
//! samples and 1,200 variations of them, recorded by
//! `tools/parity/python/record_statement_cases.py`.

use std::fmt::Write as _;
use std::path::Path;

use dhan_domain::py_float_str;
use dhan_domain::statements::TaxCredit;
use dhan_importers::{TaxStatement, parse_tax_statement_text};
use dhan_itr::form16::{basic_pay, parse_form16_text};
use dhan_itr::input::Form16SummaryIn;
use serde_json::{Map, Value, json};

fn folder() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference/statements")
}

/// The case's text: its sample with the recorded edits made to its lines.
fn text_of(case: &Value) -> String {
    let base = case["base"].as_str().expect("recorded case");
    let read = |name: &str| {
        std::fs::read_to_string(folder().join(format!("{name}.txt"))).expect("recorded case")
    };
    let text = if base == "form16_traces_annexure" {
        let annexure = [
            "Part B",
            "BASIC 1.00",
            "ANNEXURE TO FORM NO. 16",
            "Details of Salary Paid",
            "1. Salary as per provisions contained in Sec 17(1)",
            "ANN_BASIC 12,00,000.00",
            "Dearness Allowance 60,000.00",
            "ANN_SPL 7,40,000.00",
            "Total",
            "20,00,000.00",
            "Place : X",
        ];
        format!("{}\n{}", read("form16_traces_sample"), annexure.join("\n"))
    } else {
        read(base)
    };
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    for edit in case["edits"].as_array().expect("recorded case") {
        let at = usize::try_from(edit[1].as_u64().expect("recorded case")).expect("recorded case");
        match edit[0].as_str().expect("recorded case") {
            "set" => edit[2]
                .as_str()
                .expect("recorded case")
                .clone_into(&mut lines[at]),
            "del" => {
                lines.remove(at);
            }
            "ins" => lines.insert(
                at.min(lines.len()),
                edit[2].as_str().expect("recorded case").to_owned(),
            ),
            other => panic!("unknown edit {other}"),
        }
    }
    lines.join("\n")
}

/// Floats as Python's repr, as the recording writes them.
fn floats(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => {
            Value::String(py_float_str(n.as_f64().expect("recorded case")))
        }
        Value::Array(items) => Value::Array(items.into_iter().map(floats).collect()),
        Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, floats(v))).collect()),
        other => other,
    }
}

fn f(x: f64) -> Value {
    Value::String(py_float_str(x))
}

fn form16_json(form: &Form16SummaryIn) -> Value {
    let blank = serde_json::to_value(Form16SummaryIn::default()).expect("recorded case");
    let Value::Object(all) = serde_json::to_value(form).expect("recorded case") else {
        unreachable!()
    };
    let changed: Map<String, Value> = all.into_iter().filter(|(k, v)| blank[k] != *v).collect();
    floats(Value::Object(changed))
}

fn credits(list: &[TaxCredit]) -> Value {
    list.iter()
        .map(|c| {
            json!({"name": c.name, "tan": c.tan, "section": c.section,
                   "gross": f(c.gross), "tax": f(c.tax), "unconfirmed": f(c.unconfirmed)})
        })
        .collect()
}

fn statement_json(s: &TaxStatement) -> Value {
    match s {
        TaxStatement::Form26As(s) => json!({"type": "Form26AS", "pan": s.pan,
            "fy_label": s.fy_label, "tds": credits(&s.tds), "tcs": credits(&s.tcs),
            "warnings": s.warnings}),
        TaxStatement::Challan(s) => json!({"type": "ChallanReceipt", "pan": s.pan,
            "fy_label": s.fy_label, "bsr_code": s.bsr_code, "date": s.date, "serial": s.serial,
            "amount": f(s.amount)}),
        TaxStatement::Ais(s) => {
            let payers: Vec<Value> = s
                .payers
                .iter()
                .map(|(k, v)| {
                    json!([
                        k,
                        v.iter().map(|(n, a)| json!([n, f(*a)])).collect::<Vec<_>>()
                    ])
                })
                .collect();
            json!({"type": "AnnualInformation", "pan": s.pan, "fy_label": s.fy_label,
                "savings_interest": f(s.savings_interest),
                "deposit_interest": f(s.deposit_interest),
                "other_interest": f(s.other_interest), "refund_interest": f(s.refund_interest),
                "dividends": f(s.dividends), "sales": f(s.sales), "payers": payers,
                "warnings": s.warnings})
        }
    }
}

/// Whether Rust's result is Python's: the same value, or for a `ValueError` the same
/// message. Where Python crashed with anything else, Rust must report an error too.
fn same<E: ToString>(want: &Value, got: Result<Value, E>) -> bool {
    match (want.get("ok"), got) {
        (Some(w), Ok(g)) => *w == g,
        (None, Err(e)) => {
            want["error"] != "ValueError" || want["message"].as_str() == Some(&e.to_string())
        }
        _ => false,
    }
}

#[test]
fn statements_read_as_python_reads_them() {
    let recording = std::fs::read_to_string(folder().join("cases.jsonl")).expect("recorded case");
    let (mut checked, mut wrong) = (0, String::new());
    let mut bad = 0;
    for (n, line) in recording.lines().enumerate() {
        let case: Value = serde_json::from_str(line).expect("recorded case");
        let text = text_of(&case);
        let mut check = |what: &str, want: &Value, got: Result<Value, String>| {
            checked += 1;
            if !same(want, got.clone()) {
                bad += 1;
                if bad <= 5 {
                    let _ = writeln!(wrong, "case {n} {what}:\n want {want}\n got  {got:?}");
                }
            }
        };
        check(
            "form16",
            &case["form16"],
            parse_form16_text(&text).map(|f| form16_json(&f)),
        );
        check(
            "statement",
            &case["statement"],
            parse_tax_statement_text(&text)
                .map(|s| statement_json(&s))
                .map_err(|e| e.to_string()),
        );
        if let Some(salary) = case["salary"].as_str() {
            let salary: f64 = salary.parse().expect("recorded case");
            check(
                "basic_pay",
                &case["basic_pay"],
                basic_pay(&text, salary).map(|b| b.map_or(Value::Null, f)),
            );
        }
    }
    assert!(checked > 2500, "only {checked} checks");
    assert!(wrong.is_empty(), "{bad} of {checked} differ:\n{wrong}");
}
