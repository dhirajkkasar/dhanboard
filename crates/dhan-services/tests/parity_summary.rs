//! The monthly summary email matches Python's character for character on made-up figures
//! (`tools/parity/python/record_summary.py`), and amounts and masking match on their own.

use std::path::Path;

use dhan_domain::Paise;
use dhan_ports::SnapshotTotal;
use dhan_services::inbox::summary::{
    Facts, FdTerms, LateStatement, TypeFigures, compose, inr, inr_short, safe,
};
use dhan_services::inbox::{CheckResponse, CheckedFile};
use jiff::civil::Date;
use serde_json::Value;

fn reference() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parity/reference/summary/cases.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("cases")).expect("json")
}

fn day(v: &Value) -> Date {
    v.as_str().expect("date").parse().expect("date")
}

fn text(v: &Value) -> String {
    v.as_str().expect("text").to_owned()
}

fn float(v: &Value) -> f64 {
    v.as_f64().expect("number")
}

fn id(v: &Value) -> Option<i64> {
    v.as_i64()
}

fn facts(c: &Value) -> Facts {
    Facts {
        today: day(&c["today"]),
        names: c["names"]
            .as_object()
            .expect("names")
            .iter()
            .map(|(k, v)| (k.parse().expect("id"), text(v)))
            .collect(),
        snapshots: c["snapshots"]
            .as_array()
            .expect("snapshots")
            .iter()
            .map(|s| SnapshotTotal {
                date: day(&s[0]),
                total_value: Paise(s[1].as_i64().expect("paise")),
            })
            .collect(),
        fds: c["fds"]
            .as_array()
            .expect("fds")
            .iter()
            .map(|f| FdTerms {
                member_id: id(&f["member_id"]),
                bank: text(&f["bank"]),
                principal: Paise(f["principal"].as_i64().expect("paise")),
                maturity_date: day(&f["maturity_date"]),
                maturity_amount: f["maturity_amount"].as_i64().map(Paise),
            })
            .collect(),
        total: c["total"].as_f64().unwrap_or(0.0),
        breakdown: c["breakdown"]
            .as_array()
            .expect("breakdown")
            .iter()
            .map(|b| TypeFigures {
                asset_type: text(&b["asset_type"]),
                invested: float(&b["total_invested"]),
                value: float(&b["total_current_value"]),
                xirr: b["xirr"].as_f64(),
            })
            .collect(),
        late: c["missing"]
            .as_array()
            .expect("missing")
            .iter()
            .map(|m| LateStatement {
                member_id: m["member_id"].as_i64().expect("member"),
                kind: text(&m["kind"]),
                since: day(&m["since"]),
            })
            .collect(),
        goals: c["goals"]
            .as_array()
            .expect("goals")
            .iter()
            .map(|g| {
                (
                    float(&g["target_amount_inr"]),
                    float(&g["current_value_inr"]),
                )
            })
            .collect(),
    }
}

fn check(c: &Value) -> CheckResponse {
    CheckResponse {
        dry_run: false,
        ignored: 0,
        files: c["files"]
            .as_array()
            .expect("files")
            .iter()
            .map(|f| CheckedFile {
                id: None,
                filename: text(&f["filename"]),
                sender: text(&f["sender"]),
                subject: text(&f["subject"]),
                received_at: None,
                kind: f["kind"].as_str().map(str::to_owned),
                member_id: id(&f["member_id"]),
                status: text(&f["status"]),
                reasons: f["reasons"]
                    .as_array()
                    .expect("reasons")
                    .iter()
                    .map(text)
                    .collect(),
                added: f["added"].as_i64().expect("added"),
                matched: 0,
                batch_id: None,
                new: Vec::new(),
            })
            .collect(),
    }
}

#[test]
fn the_email_matches_python() {
    let all = reference();
    let cases = all["cases"].as_array().expect("cases");
    assert!(cases.len() >= 200);
    for (i, c) in cases.iter().enumerate() {
        let (subject, plain, html) = compose(&facts(c), &check(c)).expect("composed");
        assert_eq!(subject, text(&c["subject"]), "case {i}");
        assert_eq!(plain, text(&c["text"]), "case {i}");
        assert_eq!(html, text(&c["html"]), "case {i}");
    }
}

#[test]
fn amounts_and_masking_match_python() {
    let all = reference();
    for m in all["money"].as_array().expect("money") {
        let v = float(&m["amount"]);
        assert_eq!(inr(v), text(&m["inr"]), "{v}");
        assert_eq!(inr_short(v), text(&m["inr_short"]), "{v}");
    }
    for s in all["safe"].as_array().expect("safe") {
        assert_eq!(safe(&text(&s["text"])), text(&s["safe"]), "{s}");
    }
}

#[test]
fn an_amount_that_is_not_a_number_sends_nothing() {
    let all = reference();
    let mut f = facts(&all["cases"][0]);
    let c = check(&all["cases"][0]);
    f.total = f64::NAN;
    assert!(compose(&f, &c).is_err());
    f.total = 1.0;
    f.breakdown = vec![TypeFigures {
        asset_type: "MF".into(),
        invested: 1.0,
        value: 2.0,
        xirr: Some(f64::NAN),
    }];
    let (_, text, _) = compose(&f, &c).expect("composed");
    assert!(text.contains("Mutual Funds: ₹1 · ₹2 · nan%"), "{text}");
}
