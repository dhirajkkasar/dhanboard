//! The summary email says what Python's said, line for line, on made-up figures
//! (`tools/parity/python/record_summary.py`), and amounts and masking match on their own. Its
//! look, subject and footer are Dhanboard's own (migration log, 2026-12-30).

use std::path::Path;

use dhan_domain::Paise;
use dhan_ports::SnapshotTotal;
use dhan_services::inbox::summary::{
    Facts, FdTerms, LateStatement, TypeFigures, compose, inr, inr_short, safe,
};
use dhan_services::inbox::summary_view::FOOTER;
use dhan_services::inbox::{CheckResponse, CheckedFile};
use dhan_services::records::LoanRow;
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
        loans: Vec::new(),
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
        ignored_by: Vec::new(),
        ignored_emails: Vec::new(),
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

/// What Dhanboard says where Python left a part out.
const NO_CHANGE: &str = "There is no figure from a month ago to compare with yet.";
const NO_GOALS: &str = "No goals yet. Add one on the Goals page to follow it here.";
const PYTHON_FOOTER: &str = "Details are on the Imports page of the tracker.";

/// The words a reader sees in the HTML, from the net worth on, without the footer.
fn seen(html: &str, footer: &str) -> Vec<String> {
    let mut words: Vec<String> = html
        .split('<')
        .filter_map(|part| part.split_once('>'))
        .map(|(_, said)| said.trim().to_owned())
        .filter(|said| !said.is_empty() && said != NO_CHANGE && said != NO_GOALS)
        .skip_while(|said| !said.starts_with("Net worth, "))
        .collect();
    assert_eq!(words.pop().as_deref(), Some(footer));
    words
}

#[test]
fn the_email_says_what_python_said() {
    let all = reference();
    let cases = all["cases"].as_array().expect("cases");
    assert!(cases.len() >= 200);
    for (i, c) in cases.iter().enumerate() {
        let (subject, plain, html) = compose(&facts(c), &check(c)).expect("composed");
        let month = text(&c["subject"]).replace("Portfolio for ", "");
        assert_eq!(subject, format!("Dhanboard: your portfolio for {month}"));
        let python = decided(&all, &text(&c["text"]));
        let said: Vec<&str> = plain
            .lines()
            .skip(2)
            .filter(|l| *l != NO_CHANGE && *l != NO_GOALS)
            .collect();
        let theirs: Vec<&str> = python.lines().collect();
        assert_eq!(said.last(), Some(&FOOTER), "case {i}");
        assert_eq!(theirs.last(), Some(&PYTHON_FOOTER), "case {i}");
        assert_eq!(
            said[..said.len() - 1],
            theirs[..theirs.len() - 1],
            "case {i}"
        );
        assert_eq!(
            seen(&html, FOOTER),
            seen(&decided(&all, &text(&c["html"])), PYTHON_FOOTER),
            "case {i}"
        );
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
        let (said, python) = (text(&s["text"]), text(&s["safe"]));
        let got = safe(&said);
        // The owner's decision (migration log item 18): more is masked than Python masked.
        let want = DECIDED
            .iter()
            .find(|(t, _)| *t == said)
            .map_or(python.as_str(), |(_, w)| w);
        assert_eq!(got, want, "{s}");
    }
}

#[test]
fn the_email_is_branded_and_says_when_a_part_is_empty() {
    let all = reference();
    let mut f = facts(&all["cases"][0]);
    let c = check(&all["cases"][0]);
    f.goals = vec![(400_000.0, 100_000.0)];
    let (_, _, html) = compose(&f, &c).expect("composed");
    assert!(html.contains(&format!("src=\"{}\"", dhan_ports::LOGO)));
    assert!(html.contains("All goals together") && html.contains("25.0%"));
    assert!(!html.contains(NO_GOALS));
    // The line an inbox shows beside the subject, also on a locked phone, has no amount.
    let shown_first: String = html
        .split_once("<body")
        .expect("body")
        .1
        .split('<')
        .filter_map(|part| part.split_once('>'))
        .map(|(_, said)| said)
        .take(2)
        .collect();
    assert!(shown_first.starts_with("Your net worth, goals and statements"));
    assert!(!shown_first.contains('₹'));
    assert!(shown_first.matches("&zwnj;").count() >= 80);

    f.goals.clear();
    f.snapshots.clear();
    let (_, plain, html) = compose(&f, &c).expect("composed");
    for part in [&plain, &html] {
        assert!(
            part.contains(NO_GOALS) && part.contains(NO_CHANGE),
            "{part}"
        );
    }
}

fn loan(label: &str, member_id: Option<i64>, owed: Option<f64>, ends: Option<Date>) -> LoanRow {
    LoanRow {
        card_id: 1,
        member_id,
        label: label.into(),
        owed,
        paid_off: ends,
        note: owed
            .is_none()
            .then(|| "Add \"Balance Owed\" and \"Balance As Of\" to work out what is owed".into()),
    }
}

#[test]
fn open_loans_are_taken_off_net_worth_and_listed_after_the_holdings() {
    let all = reference();
    let mut f = facts(&all["cases"][0]);
    let c = check(&all["cases"][0]);
    f.total = 1_000_000.0;
    f.names = [(1, "Asha".to_owned())].into();
    f.snapshots = vec![SnapshotTotal {
        date: f.today.saturating_sub(jiff::ToSpan::days(40)),
        total_value: Paise(80_000_000),
    }];
    f.loans = vec![
        loan(
            "Home Loan",
            Some(1),
            Some(300_000.0),
            Some("2035-12-01".parse().unwrap()),
        ),
        loan("Car Loan A/c 12345678", None, Some(50_000.0), None),
        loan("Personal Loan", Some(1), None, None),
    ];
    let (subject, plain, html) = compose(&f, &c).expect("composed");
    assert!(!subject.contains('₹'));
    for part in [&plain, &html] {
        for said in [
            "₹6,50,000",
            "₹10,00,000 in holdings, less ₹3,50,000 owed on loans.",
            "1 loan has no balance yet, so it is not taken off.",
            // Past balances of the loans are not kept, so the change is of the holdings.
            "Holdings up ₹2,00,000 (25.0%) since",
            "Home Loan",
            "Asha",
            "₹3,00,000",
            "Dec 2035",
            "Not known",
        ] {
            assert!(part.contains(said), "{said}: {part}");
        }
        assert!(
            !part.contains("12345678"),
            "a typed label can hold a number"
        );
        let at = |s: &str| part.find(s).unwrap_or_else(|| panic!("{s}: {part}"));
        assert!(at("By type") < at("Home Loan"));
        assert!(at("Home Loan") < at("This month's statements"));
    }

    // Owing nothing that is known, net worth is the holdings, as it was.
    f.loans.clear();
    let (_, plain, html) = compose(&f, &c).expect("composed");
    assert!(plain.contains("Net worth ₹10,00,000, up ₹2,00,000 (25.0%) since"));
    assert!(!plain.contains("Loan") && !html.contains("Loan"));

    f.loans = vec![loan("Home Loan", None, Some(f64::INFINITY), None)];
    assert!(compose(&f, &c).is_err());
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

/// Python's cases where the mask now takes out more (migration log item 18), and what it gives.
const DECIDED: &[(&str, &str)] = &[
    ("Folio 1234567/89 differs", "Folio … differs"),
    ("Account XXXXXX7777 is not known", "Account … is not known"),
    (
        "ABCPF1234GX is not a PAN, nor is xABCPF1234G",
        "the PANX is not a PAN, nor is xthe PAN",
    ),
    ("abcpf1234g", "the PAN"),
    ("ABCPF1234G1", "the PAN1"),
    ("_ABCPF1234G", "_the PAN"),
    ("a12345b", "…b"),
    ("folio 12345/67", "folio …"),
    (
        "Balance 12345 and 1234 and X1234 and 12X34",
        "Balance … and 1234 and … and …",
    ),
    ("X1234", "…"),
];

/// Python's email as it reads with the owner's mask: each masked reason Python wrote is
/// replaced by the one the stricter mask writes.
fn decided(all: &Value, python: &str) -> String {
    // A line starts with a capital now.
    let mut out = python.replace("contract note for", "Contract note for");
    for s in all["safe"].as_array().expect("safe") {
        let said = text(&s["text"]);
        if let Some((_, now)) = DECIDED.iter().find(|(t, _)| *t == said) {
            let theirs = text(&s["safe"]);
            if theirs.len() > 3 {
                out = out.replace(&theirs, now);
            }
        }
    }
    out
}
