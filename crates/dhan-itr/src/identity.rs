//! Who the taxpayer is: what a return must state, and how both forms state it.
//! [`missing_facts`] keeps the builders' schema placeholders out of a real file: a return
//! with any of these outstanding may be drafted but not generated. Ported from
//! `itr/identity.py`.

use std::sync::LazyLock;

use dhan_engine::pytext;
use regex::Regex;
use serde_json::{Map, Value, json};

use crate::input::{AccountType, BankAccountIn, ResidentialStatus, ReturnInput, parse_day};

fn pattern(p: &str) -> Regex {
    Regex::new(p).expect("fixed pattern")
}

// `\d` is any Unicode decimal digit in both Rust and Python; Python's `\s` also covers the
// separators 0x1C to 0x1F.
static PAN: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A[A-Z]{5}\d{4}[A-Z]\z"));
static IFSC: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A[A-Z]{4}0[A-Z0-9]{6}\z"));
static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\A[^@\s\x1c-\x1f]+@[^@\s\x1c-\x1f]+\.[^@\s\x1c-\x1f]+\z"));
static PIN: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A[1-9]\d{5}\z"));
static NOT_DIGIT: LazyLock<Regex> = LazyLock::new(|| pattern(r"\D"));

fn digits(value: &str) -> String {
    NOT_DIGIT.replace_all(value, "").into_owned()
}

/// A state code from 1 to 37: Python's `code.strip().isdigit() and 1 <= int(code) <= 37`,
/// digits of any script included. Where Python raises (a superscript digit, which `isdigit`
/// accepts and `int` refuses), the code is not a state.
fn is_state(code: &str) -> bool {
    let code = pytext::strip(code);
    !code.is_empty()
        && code.chars().all(|c| pytext::decimal(c).is_some())
        && pytext::py_int(code).is_some_and(|n| (1..=37).contains(&n))
}

/// What the user still has to supply, in words.
pub fn missing_facts(inp: &ReturnInput) -> Vec<String> {
    let a = &inp.address;
    let mut out = Vec::new();
    let mut need = |ok: bool, what: &str| {
        if !ok {
            out.push(format!("Enter {what}"));
        }
    };
    let huf = inp.is_huf();
    need(
        PAN.is_match(&pytext::strip(&inp.pan).to_uppercase()),
        "a valid PAN",
    );
    need(
        !inp.full_name().is_empty(),
        "the taxpayer's name as on the PAN card",
    );
    need(
        inp.dob.as_deref().is_some_and(|d| parse_day(d).is_some()),
        "the date of birth (for an HUF, the date it was formed)",
    );
    if !huf && inp.residential_status == ResidentialStatus::Res {
        need(
            digits(&inp.aadhaar).chars().count() == 12,
            "the 12-digit Aadhaar number",
        );
    }
    need(
        inp.residential_status != ResidentialStatus::Nor || !inp.residence_condition.is_empty(),
        "why you are resident but not ordinarily resident",
    );
    need(
        !pytext::strip(&a.line1).is_empty() && !pytext::strip(&a.line2).is_empty(),
        "the address: flat or house, and area",
    );
    need(!pytext::strip(&a.city).is_empty(), "the city or district");
    need(is_state(&a.state_code), "the state");
    need(
        a.pin
            .is_some_and(|p| p != 0 && PIN.is_match(&p.to_string())),
        "the 6-digit PIN code",
    );
    need(
        digits(a.mobile.as_deref().unwrap_or("")).chars().count() >= 10,
        "a 10-digit mobile number",
    );
    need(
        EMAIL.is_match(pytext::strip(a.email.as_deref().unwrap_or(""))),
        "an email address",
    );
    let said = |k: &str| inp.verification.get(k).map_or("", String::as_str);
    need(
        !said("father_name").is_empty(),
        if huf {
            "the Karta's father's name"
        } else {
            "the father's name"
        },
    );
    if huf {
        need(
            !said("name").is_empty() && PAN.is_match(said("pan")),
            "the name and own PAN of the Karta, who signs the HUF's return",
        );
    }
    need(!inp.bank_accounts.is_empty(), "at least one bank account");
    for (i, b) in inp.bank_accounts.iter().enumerate() {
        let i = i + 1;
        need(
            !pytext::strip(&b.bank_name).is_empty() && !pytext::strip(&b.account_number).is_empty(),
            &format!("the bank name and account number of bank account {i}"),
        );
        need(
            IFSC.is_match(&pytext::strip(&b.ifsc).to_uppercase()),
            &format!("a valid IFSC for bank account {i}"),
        );
    }
    if !inp.bank_accounts.is_empty() {
        need(
            inp.bank_accounts.iter().any(|b| b.is_refund_account),
            "which bank account should get a refund",
        );
    }
    out
}

// ── the same facts, in the forms' shape ───────────────────────────────────────

/// The `AssesseeName` block.
pub fn assessee_name(inp: &ReturnInput) -> Map<String, Value> {
    let mut out = Map::new();
    if inp.is_huf() || pytext::strip(&inp.last_name).is_empty() {
        let full = inp.full_name();
        out.insert(
            "SurNameOrOrgName".into(),
            (if full.is_empty() {
                "NA".to_owned()
            } else {
                full
            })
            .into(),
        );
        return out;
    }
    for (cell, part) in [
        ("FirstName", &inp.first_name),
        ("MiddleName", &inp.middle_name),
        ("SurNameOrOrgName", &inp.last_name),
    ] {
        let part = pytext::strip(part);
        if !part.is_empty() {
            out.insert(cell.into(), part.into());
        }
    }
    out
}

/// `(PersonalInfo cells, Address cells)` the schema allows but does not require.
pub fn optional_cells(inp: &ReturnInput) -> (Map<String, Value>, Map<String, Value>) {
    let a = &inp.address;
    let mut personal = Map::new();
    if !inp.aadhaar.is_empty() && !inp.is_huf() {
        personal.insert("AadhaarCardNo".into(), digits(&inp.aadhaar).into());
    }
    let mut address = Map::new();
    for (cell, text) in [("ResidenceName", &a.building), ("RoadOrStreet", &a.road)] {
        let text = pytext::strip(text);
        if !text.is_empty() {
            address.insert(cell.into(), text.into());
        }
    }
    if let Some(pin) = a.pin.filter(|p| *p != 0) {
        address.insert("PinCode".into(), pin.into());
    }
    (personal, address)
}

/// Which test of section 6 the taxpayer meets. Most residents spent 182 days in India.
pub fn residence_condition(inp: &ReturnInput) -> String {
    if inp.is_huf() {
        return String::new();
    }
    if !inp.residence_condition.is_empty() {
        return inp.residence_condition.clone();
    }
    match inp.residential_status {
        ResidentialStatus::Res => "1".into(),
        ResidentialStatus::Nri => "5".into(),
        ResidentialStatus::Nor => String::new(),
    }
}

/// The forms ask for a second address; ours is always the first one again. `personal` is
/// the form's `PersonalInfo` block, with its `Address`.
pub fn same_second_address(personal: &Map<String, Value>) -> Map<String, Value> {
    const CELLS: [&str; 8] = [
        "ResidenceNo",
        "ResidenceName",
        "RoadOrStreet",
        "LocalityOrArea",
        "CityOrTownOrDistrict",
        "StateCode",
        "CountryCode",
        "PinCode",
    ];
    let alternate: Map<String, Value> = personal
        .get("Address")
        .and_then(Value::as_object)
        .map_or_else(Map::new, |a| {
            a.iter()
                .filter(|(k, _)| CELLS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        });
    let mut out = Map::new();
    out.insert("SecondaryAdd".into(), "Y".into());
    out.insert("AlternateAddress".into(), alternate.into());
    out
}

/// Answers that need details the file cannot carry.
pub fn notes(inp: &ReturnInput) -> Vec<String> {
    [(inp.company_director, "being a company director"), (inp.unlisted_shares, "holding unlisted shares")]
        .into_iter()
        .filter(|(yes, _)| *yes)
        .map(|(_, what)| {
            format!("You answered yes to {what}: add the details in the official utility after importing the file")
        })
        .collect()
}

/// The schema's code for an account type; it has none for NRE.
fn account_code(t: AccountType) -> &'static str {
    match t {
        AccountType::Sba => "SB",
        AccountType::Nre => "OTH",
        other => other.as_str(),
    }
}

/// The bank accounts as the forms list them.
pub fn bank_rows(accounts: &[BankAccountIn]) -> Vec<Value> {
    accounts
        .iter()
        .map(|b| {
            json!({
                "IFSCCode": pytext::strip(&b.ifsc).to_uppercase(),
                "BankName": pytext::strip(&b.bank_name),
                "BankAccountNo": pytext::strip(&b.account_number),
                "AccountType": account_code(b.account_type),
                "UseForRefund": if b.is_refund_account { "true" } else { "false" },
            })
        })
        .collect()
}
