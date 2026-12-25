//! The pre-filled JSON a taxpayer downloads for the department's own utility.
//!
//! It holds what the department already knows: identity, bank accounts, salary, tax
//! deducted and paid, interest, dividends, and losses brought forward. It fills the blanks
//! of a return and is kept beside it, so that every difference can be shown. Capital gains,
//! provident fund interest and foreign shares are not in it.
//!
//! Most keys are null in a real file, and which ones vary. Only cells seen in a real file are
//! read; a filled block that is not understood is a note, never a guess. No message quotes
//! the file.

use dhan_domain::py_date_fromisoformat;
use dhan_engine::pytext;
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::al::truthy;
use crate::cfl::MAX_CARRY_YEARS;
use crate::error::ItrError;
use crate::input::{
    AccountType, AddressIn, BankAccountIn, BroughtForwardLossIn, ChallanIn, Dict, FilingIn,
    FilingKind, Form16Source, Form16SummaryIn, LossType, MAX_ROWS, PrefillIn, ReturnInput,
    TdsCreditIn, TdsSource,
};
use crate::rounding::AMOUNT_LIMIT;
use crate::taxes_paid::{TDS_SECTIONS, challan_key, section_key};
use crate::text::{py_float, py_repr, py_str, py_zfill};

/// What the file reports, and the cell of the return it fills.
pub const CELLS: [(&str, &str); 5] = [
    ("savings_interest", "savings_interest"),
    ("deposit_interest", "term_deposit_interest_override"),
    ("other_interest", "other_interest"),
    ("refund_interest", "interest_on_it_refund"),
    ("dividends", "dividends"),
];

const INCOME: [(&str, &str); 5] = [
    ("SAV", "savings_interest"),
    ("IFD", "deposit_interest"),
    ("OTH", "other_interest"),
    ("TAX", "refund_interest"),
    ("DIV", "dividends"),
];

const ACCOUNTS: [(&str, AccountType); 5] = [
    ("SB", AccountType::Sba),
    ("CA", AccountType::Ca),
    ("CC", AccountType::Cc),
    ("OD", AccountType::Od),
    ("NRO", AccountType::Nro),
];

const NOT_READ: [(&str, &str, &str); 3] = [
    ("form26as", "tcs", "tax collected at source (TCS)"),
    ("form26as", "scheduleTCS", "tax collected at source (TCS)"),
    (
        "form26as",
        "tdsOnOthThanSal26QC",
        "tax deducted on property or rent",
    ),
];

/// The largest file read: a real one is a few hundred kilobytes.
pub const MAX_PREFILL_BYTES: usize = 2 << 20;

const NOT_JSON: &str = "This file is not valid JSON. Choose the pre-filled .json file";
const MALFORMED: &str = "Could not read this pre-filled file: parts of it are malformed";

/// The identity part of the file: the blanks of a return it can fill.
#[derive(Clone, Default, PartialEq, Serialize)]
pub struct PrefillIdentity {
    pub name: String,
    /// `None` for a Hindu undivided family, which has one name.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub parts: Option<NameParts>,
    pub dob: Option<String>,
    pub aadhaar: String,
    pub address: AddressIn,
    pub bank_accounts: Vec<BankAccountIn>,
    pub verification: Dict<String>,
}

/// A person's name in parts.
#[derive(Clone, Default, PartialEq, Serialize)]
pub struct NameParts {
    pub first_name: String,
    pub middle_name: String,
    pub last_name: String,
}

/// The pre-filled file, read.
#[derive(Clone, PartialEq, Serialize)]
pub struct PrefillFile {
    pub pan: String,
    /// `None` when the file does not say.
    pub ay_label: Option<String>,
    pub identity: PrefillIdentity,
    pub figures: PrefillIn,
    /// Set when a return was already filed.
    pub filing: Option<FilingIn>,
    pub warnings: Vec<String>,
}

/// A part of the file that is not what a real file has: Python's `TypeError`,
/// `ValueError` or `AttributeError`, which all end as one message.
struct Malformed;

type Read<T> = Result<T, Malformed>;

fn get<'a>(node: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter()
        .try_fold(node, |node, key| node.as_object()?.get(*key))
}

/// [`get`] from an object already in hand.
fn get_in<'a>(node: Option<&'a Map<String, Value>>, path: &[&str]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    get(node?.get(*first)?, rest)
}

/// Python's `_get(...) or {}` followed by `.get`: a truthy value that is not an object fails.
fn object_or_empty(v: Option<&Value>) -> Read<Option<&Map<String, Value>>> {
    match v {
        Some(Value::Object(m)) => Ok(Some(m)),
        Some(other) if truthy(other) => Err(Malformed),
        _ => Ok(None),
    }
}

fn field<'a>(m: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a Value> {
    m.and_then(|m| m.get(key))
}

fn rows<'a>(node: &'a Value, path: &[&str]) -> Vec<&'a Map<String, Value>> {
    match get(node, path) {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_object).collect(),
        _ => Vec::new(),
    }
}

/// Python's `max(0.0, float(value or 0))`. What it gives may be beyond any real figure;
/// [`within_limits`] checks what is kept.
fn amount(v: Option<&Value>) -> Read<f64> {
    let x = match v {
        Some(v) if truthy(v) => match v {
            Value::Bool(_) => 1.0,
            Value::Number(n) => n.as_f64().ok_or(Malformed)?,
            Value::String(s) => py_float(s).ok_or(Malformed)?,
            _ => return Err(Malformed),
        },
        _ => 0.0,
    };
    Ok(if x > 0.0 { x } else { 0.0 })
}

/// Every figure kept is finite and within ±1e15. Python keeps any figure, infinite ones
/// included; such a file is malformed here.
fn within_limits(p: &PrefillIn) -> bool {
    let salary = p.salary.iter().flat_map(|f| {
        [
            f.gross_salary,
            f.perquisites,
            f.profits_in_lieu,
            f.professional_tax,
            f.tds,
        ]
    });
    let tds = p.tds.iter().flat_map(|t| [t.gross_amount, t.tds]);
    let income = [
        p.savings_interest,
        p.deposit_interest,
        p.other_interest,
        p.refund_interest,
        p.dividends,
    ];
    salary
        .chain(tds)
        .chain(income)
        .chain(p.challans.iter().map(|c| c.amount))
        .chain(p.losses.iter().map(|x| x.amount))
        .chain(p.deductions.values().copied())
        .all(|x| x.is_finite() && x.abs() <= AMOUNT_LIMIT)
}

/// Python's `" ".join(str(value).split())`, empty for `None`. A list or an object where text
/// belongs is written as Python's `repr` when small; a large one, which Python would write out
/// whole however large, is malformed here.
fn text(v: Option<&Value>) -> Read<String> {
    match v {
        None | Some(Value::Null) => Ok(String::new()),
        Some(v @ (Value::Array(_) | Value::Object(_))) if !small(v, &mut 64) => Err(Malformed),
        Some(v) => Ok(pytext::split(&py_str(v)).collect::<Vec<_>>().join(" ")),
    }
}

/// At most `budget` values in all, and no long text.
fn small(v: &Value, budget: &mut usize) -> bool {
    let Some(left) = budget.checked_sub(1) else {
        return false;
    };
    *budget = left;
    match v {
        Value::Array(items) => items.iter().all(|x| small(x, budget)),
        Value::Object(m) => m.iter().all(|(k, x)| k.len() <= 256 && small(x, budget)),
        Value::String(t) => t.len() <= 256,
        _ => true,
    }
}

fn digits(s: &str, n: usize) -> bool {
    s.chars().count() == n && s.chars().all(|c| pytext::decimal(c).is_some())
}

/// A six-figure PIN not starting with 0. Python checks the text, then reads the value as it
/// was with `int()`, which may still refuse it.
fn pin(v: Option<&Value>) -> Read<Option<i64>> {
    let t = text(v)?;
    let mut chars = t.chars();
    let six = chars.next().is_some_and(|c| ('1'..='9').contains(&c)) && digits(chars.as_str(), 5);
    if !six {
        return Ok(None);
    }
    let n = match v {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => pytext::py_int(s).and_then(|n| i64::try_from(n).ok()),
        _ => None,
    };
    n.map(Some).ok_or(Malformed)
}

/// The first ten characters as an ISO date, or empty.
fn day(v: Option<&Value>) -> Read<String> {
    let t: String = text(v)?.chars().take(10).collect();
    Ok(py_date_fromisoformat(&t).map_or_else(String::new, |d| d.to_string()))
}

fn upper(v: Option<&Value>) -> Read<String> {
    Ok(pytext::upper(&text(v)?))
}

/// Python's dict lookup with a JSON value as key: text matches text, lists and objects
/// cannot be keys at all.
fn lookup<'a, T>(table: &'a [(&str, T)], key: Option<&Value>) -> Read<Option<&'a T>> {
    match key {
        Some(Value::String(s)) => Ok(table.iter().find(|(k, _)| *k == s.as_str()).map(|(_, v)| v)),
        Some(Value::Array(_) | Value::Object(_)) => Err(Malformed),
        _ => Ok(None),
    }
}

/// Python's `json.loads` of bytes: UTF-8, with or without a byte-order mark, or UTF-16 or
/// UTF-32 as the first bytes show.
fn decode(raw: &[u8]) -> Option<String> {
    let units = |width: usize, big: bool, skip: usize| -> Option<Vec<u32>> {
        let body = raw.get(skip..)?;
        if body.len() % width != 0 {
            return None;
        }
        Some(
            body.chunks(width)
                .map(|c| {
                    let mut b = [0u8; 4];
                    b[..width].copy_from_slice(c);
                    if big {
                        b[..width].reverse();
                    }
                    u32::from_le_bytes(b)
                })
                .collect(),
        )
    };
    let utf16 = |big: bool, skip: usize| -> Option<String> {
        let words: Vec<u16> = units(2, big, skip)?
            .into_iter()
            .map(|u| u16::try_from(u).ok())
            .collect::<Option<_>>()?;
        char::decode_utf16(words)
            .collect::<Result<String, _>>()
            .ok()
    };
    let utf32 = |big: bool, skip: usize| -> Option<String> {
        units(4, big, skip)?
            .into_iter()
            .map(char::from_u32)
            .collect()
    };
    match raw {
        [0, 0, 0xFE, 0xFF, ..] => utf32(true, 4),
        [0xFF, 0xFE, 0, 0, ..] => utf32(false, 4),
        [0xFE, 0xFF, ..] => utf16(true, 2),
        [0xFF, 0xFE, ..] => utf16(false, 2),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        [0, b, _, _, ..] => {
            if *b == 0 {
                utf32(true, 0)
            } else {
                utf16(true, 0)
            }
        }
        [_, 0, c, d, ..] => {
            if *c != 0 || *d != 0 {
                utf16(false, 0)
            } else {
                utf32(false, 0)
            }
        }
        [0, _] => utf16(true, 0),
        [_, 0] => utf16(false, 0),
        _ => String::from_utf8(raw.to_vec()).ok(),
    }
}

/// Reads the pre-filled file. Errors never quote it.
pub fn parse_prefill(raw: &[u8]) -> Result<PrefillFile, ItrError> {
    if raw.len() > MAX_PREFILL_BYTES {
        return Err(ItrError::Refused(
            "This file is too large to be the pre-filled file".into(),
        ));
    }
    let doc: Value = decode(raw)
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| ItrError::Refused(NOT_JSON.into()))?;
    if doc.as_object().is_some_and(|d| d.contains_key("ITR")) {
        return Err(ItrError::Refused(
            "This is a finished return, not the pre-filled file. Add it as a filed return instead"
                .into(),
        ));
    }
    // A list or an object as the PAN is no PAN.
    let pan = upper(get(&doc, &["personalInfo", "pan"])).unwrap_or_default();
    let known = doc
        .as_object()
        .is_some_and(|d| d.contains_key("form26as") || d.contains_key("insights"));
    if pan.is_empty() || !known {
        return Err(ItrError::Refused(
            "This is not the tax department's pre-filled JSON file".into(),
        ));
    }
    let mut warnings: Vec<String> = NOT_READ
        .iter()
        .filter(|(a, b, _)| get(&doc, &[a, b]).is_some_and(truthy))
        .map(|(_, _, what)| {
            format!("The file also has {what}, which is not read from it: add it by hand")
        })
        .collect();
    read(&doc, pan, &mut warnings).map_err(|Malformed| ItrError::Refused(MALFORMED.into()))
}

fn read(doc: &Value, pan: String, warnings: &mut Vec<String>) -> Read<PrefillFile> {
    let ay_label = assessment_year(doc)?;
    let identity = identity(doc)?;
    let salary = salary(doc)?;
    let tds = tds(doc)?;
    let challans = challans(doc)?;
    let income = income(doc)?;
    let losses = losses(doc, warnings)?;
    let figures = PrefillIn {
        salary,
        savings_interest: income[0],
        deposit_interest: income[1],
        other_interest: income[2],
        refund_interest: income[3],
        dividends: income[4],
        tds,
        challans,
        losses,
        has_losses: get(doc, &["scheduleCFL"]).is_some_and(truthy),
        deductions: deductions(doc)?,
    };
    let too_many = [
        identity.bank_accounts.len(),
        figures.salary.len(),
        figures.tds.len(),
        figures.challans.len(),
        figures.losses.len(),
    ]
    .iter()
    .any(|n| *n > MAX_ROWS);
    if too_many || !within_limits(&figures) {
        return Err(Malformed);
    }
    let filing = filing(doc)?;
    Ok(PrefillFile {
        pan,
        ay_label,
        identity,
        figures,
        filing,
        warnings: std::mem::take(warnings),
    })
}

fn year_label(start: i128) -> String {
    let next = (start + 1).to_string();
    let tail: String = next
        .chars()
        .skip(next.chars().count().saturating_sub(2))
        .collect();
    format!("{start}-{tail}")
}

fn assessment_year(doc: &Value) -> Read<Option<String>> {
    for row in rows(doc, &["incDeductionsOthIncCPC"]) {
        let t = text(row.get("itrAy"))?;
        let mut chars = t.chars();
        if chars.next() == Some('2') && chars.next() == Some('0') && digits(chars.as_str(), 2) {
            // Python reads the raw value with `int()`, which may still refuse it.
            let year = match row.get("itrAy") {
                Some(Value::Number(n)) => n.as_i64().map(i128::from),
                Some(Value::String(s)) => pytext::py_int(s),
                _ => None,
            };
            return year.map(|y| Some(year_label(y))).ok_or(Malformed);
        }
    }
    let filed = day(get(doc, &["filingStatus", "origRetFiledDate"]))?;
    Ok(py_date_fromisoformat(&filed).map(|d| {
        let year = i128::from(d.year());
        year_label(if d.month() >= 4 { year } else { year - 1 })
    }))
}

fn identity(doc: &Value) -> Read<PrefillIdentity> {
    let p = get(doc, &["personalInfo"]).and_then(Value::as_object);
    let a = object_or_empty(field(p, "address"))?;
    let name = object_or_empty(field(p, "assesseeName"))?;
    let is_huf = upper(field(p, "pan"))?.chars().nth(3) == Some('H');
    let parts: Vec<String> = ["firstName", "middleName", "surNameOrOrgName"]
        .iter()
        .map(|k| text(field(name, k)))
        .collect::<Read<_>>()?;
    let aadhaar = text(field(p, "aadhaarCardNo"))?;
    let mut verification: Dict<String> = Dict::new();
    verification.insert("father_name".into(), text(field(p, "fatherName"))?);
    if is_huf {
        // The Karta signs.
        verification.insert("name".into(), text(field(p, "assesseeVerName"))?);
        verification.insert("pan".into(), upper(field(p, "assesseVerPan"))?);
    }
    let dob_from = if is_huf {
        get_in(p, &["orgFirmInfo", "DateOFFormOrIncorp"])
    } else {
        field(p, "dob")
    };
    let dob = Some(day(dob_from)?).filter(|d| !d.is_empty());
    let optional = |v: String| Some(v).filter(|v| !v.is_empty());
    let address = AddressIn {
        line1: text(field(a, "residenceNo"))?,
        building: text(field(a, "residenceName"))?,
        road: text(field(a, "roadOrStreet"))?,
        line2: text(field(a, "localityOrArea"))?,
        city: text(field(a, "cityOrTownOrDistrict"))?,
        state_code: text(field(a, "stateCode"))?,
        pin: pin(field(a, "pinCode"))?,
        country_code: optional(text(field(a, "countryCode"))?).unwrap_or_else(|| "91".into()),
        mobile: optional(text(field(a, "mobileNo"))?),
        email: optional(text(field(a, "emailAddress"))?),
    };
    let mut bank_accounts = Vec::new();
    for block in rows(doc, &["bankAccountDtls"]) {
        let details = match block.get("addtnlBankDetails") {
            Some(Value::Array(items)) => items.iter().filter_map(Value::as_object).collect(),
            _ => Vec::new(),
        };
        for b in details {
            if !b.get("bankAccountNo").is_some_and(truthy) {
                continue;
            }
            bank_accounts.push(BankAccountIn {
                bank_name: text(b.get("bankName"))?,
                account_number: text(b.get("bankAccountNo"))?,
                ifsc: upper(b.get("ifsccode"))?,
                account_type: lookup(&ACCOUNTS, b.get("AccountType"))?
                    .copied()
                    .unwrap_or(AccountType::Oth),
                is_refund_account: pytext::lower(&text(b.get("useForRefund"))?) == "true",
            });
        }
    }
    let [first_name, middle_name, last_name] =
        <[String; 3]>::try_from(parts).map_err(|_| Malformed)?;
    Ok(PrefillIdentity {
        name: [&first_name, &middle_name, &last_name]
            .into_iter()
            .filter(|x| !x.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" "),
        parts: (!is_huf).then_some(NameParts {
            first_name,
            middle_name,
            last_name,
        }),
        dob,
        // Usually scrambled in the file.
        aadhaar: if digits(&aadhaar, 12) {
            aadhaar
        } else {
            String::new()
        },
        address,
        bank_accounts,
        verification: verification
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .collect(),
    })
}

fn salary(doc: &Value) -> Read<Vec<Form16SummaryIn>> {
    let mut tax: IndexMap<String, f64> = IndexMap::new();
    let mut jobs: IndexMap<String, Form16SummaryIn> = IndexMap::new();
    for row in rows(doc, &["form26as", "tdsOnSalaries", "tdsOnSalary"]) {
        let who = object_or_empty(row.get("employerOrDeductorOrCollectDetl"))?;
        let tan = upper(field(who, "tan"))?;
        let paid = amount(row.get("totalTDSSal"))?;
        *tax.entry(tan.clone()).or_insert(0.0) += paid;
        let job = Form16SummaryIn {
            employer_name: text(field(who, "employerOrDeductorOrCollecterName"))?,
            employer_tan: tan.clone(),
            gross_salary: amount(row.get("incChrgSal"))?,
            source: Form16Source::Prefill,
            ..Form16SummaryIn::default()
        };
        jobs.insert(tan, job);
    }
    let mut reported = rows(doc, &["form24q", "salaries", "salary"]);
    if reported.is_empty() {
        reported = rows(doc, &["insights", "salaries", "salary"]);
    }
    for row in &reported {
        let pay = object_or_empty(row.get("salarys"))?;
        let at = object_or_empty(row.get("addressDetail"))?;
        let perquisites = amount(field(pay, "valueOfPerquisites"))?;
        let profits = amount(field(pay, "profitsinLieuOfSalary"))?;
        let tan = upper(row.get("tanOfEmployer"))?;
        let job = Form16SummaryIn {
            employer_name: text(row.get("nameOfEmployer"))?,
            employer_tan: tan.clone(),
            employer_address: text(field(at, "addDetail"))?,
            employer_city: text(field(at, "cityOrTownOrDistrict"))?,
            employer_state_code: text(field(at, "stateCode"))?,
            employer_pin: pin(field(at, "pinCode"))?,
            gross_salary: amount(field(pay, "salary"))? + perquisites + profits,
            perquisites,
            profits_in_lieu: profits,
            // The only state-wide cell: with two employers it cannot be split between them.
            professional_tax: if reported.len() == 1 {
                amount(get(
                    doc,
                    &["form24q", "incomeDeductions", "professionalTaxUs16Iii"],
                ))?
            } else {
                0.0
            },
            source: Form16Source::Prefill,
            ..Form16SummaryIn::default()
        };
        jobs.insert(tan, job);
    }
    for (tan, job) in &mut jobs {
        job.tds = tax.get(tan).copied().unwrap_or(0.0);
    }
    Ok(jobs
        .into_values()
        .filter(|j| j.gross_salary != 0.0 || j.tds != 0.0)
        .collect())
}

/// Section code to section as printed: the last section of a code wins, as in Python's dict.
fn printed_section(code: &str) -> String {
    if code == "2AA" {
        return "192A".into();
    }
    TDS_SECTIONS
        .iter()
        .rev()
        .find(|(_, c, _)| *c == code)
        .map_or_else(|| code.to_owned(), |(printed, _, _)| (*printed).to_owned())
}

fn tds(doc: &Value) -> Read<Vec<TdsCreditIn>> {
    let mut out: IndexMap<(String, String), TdsCreditIn> = IndexMap::new();
    for r in rows(doc, &["form26as", "tdsOnOthThanSals", "tdSonOthThanSal"]) {
        let who = object_or_empty(r.get("employerOrDeductorOrCollectDetl"))?;
        let code = upper(r.get("sectionCode"))?;
        let tan = upper(field(who, "tan"))?;
        let section = printed_section(&code);
        let deductor_name = text(field(who, "employerOrDeductorOrCollecterName"))?;
        let row = out
            .entry((tan.clone(), section.clone()))
            .or_insert_with(|| TdsCreditIn {
                deductor_name,
                tan,
                section,
                gross_amount: 0.0,
                tds: 0.0,
                source: TdsSource::Prefill,
            });
        row.gross_amount += amount(r.get("grossAmount"))?;
        row.tds += amount(get_in(
            Some(r),
            &["taxDeductCreditDtls", "taxDeductedOwnHands"],
        ))?;
    }
    Ok(out.into_values().filter(|r| r.tds != 0.0).collect())
}

fn challans(doc: &Value) -> Read<Vec<ChallanIn>> {
    rows(doc, &["form26as", "taxPayments", "taxPayment"])
        .into_iter()
        .filter(|c| c.get("amt").is_some_and(truthy))
        .map(|c| {
            Ok(ChallanIn {
                bsr_code: py_zfill(&text(c.get("bsrCode"))?, 7),
                date: day(c.get("dateDep"))?,
                serial: text(c.get("srlNoOfChaln"))?,
                amount: amount(c.get("amt"))?,
            })
        })
        .collect()
}

/// Savings, deposit, other and refund interest and dividends, in the order of [`CELLS`].
fn income(doc: &Value) -> Read<[f64; 5]> {
    let mut out = [0.0; 5];
    let mut source = rows(doc, &["form26as", "incomeDeductionsOthersInc"]);
    if source.is_empty() {
        source = rows(doc, &["insights", "incomeDeductionsOthersInc"]);
    }
    for row in source {
        if let Some(name) = lookup(&INCOME, row.get("othSrcNatureDesc"))? {
            let at = CELLS.iter().position(|(n, _)| n == name).unwrap_or(0);
            out[at] += amount(row.get("othSrcOthAmount"))?;
        }
    }
    Ok(out)
}

fn losses(doc: &Value, warnings: &mut Vec<String>) -> Read<Vec<BroughtForwardLossIn>> {
    let mut out = Vec::new();
    for row in rows(doc, &["scheduleCFL", "CarryFwdLossDetail"]) {
        let ay = text(row.get("AssessmentYear"))?;
        for (kind, cell) in [
            (LossType::Stcl, "StcgLossCF"),
            (LossType::Ltcl, "LtcgLossCF"),
        ] {
            let loss = amount(row.get(cell))?;
            if loss != 0.0 {
                out.push(BroughtForwardLossIn {
                    loss_type: kind,
                    ay_label: ay.clone(),
                    amount: loss,
                    filing_date: day(row.get("DateOfFiling"))?,
                });
            }
        }
        if row.get("HpLossCF").is_some_and(truthy)
            || row.get("OthSrcLossRaceHorseCF").is_some_and(truthy)
        {
            warnings.push(format!(
                "The file carries a house property or race-horse loss of {}, which this app cannot use",
                dhan_domain::echo(&ay)
            ));
        }
    }
    Ok(out)
}

/// The employer's report only: 80TTA and 80TTB are worked out from the interest.
fn deductions(doc: &Value) -> Read<Dict<f64>> {
    let Some(claimed) = object_or_empty(get(doc, &["form24q", "usrDeductUndChapVIAType"]))? else {
        return Ok(Dict::new());
    };
    let mut out = Dict::new();
    for (k, v) in claimed {
        if let Some(rest) = k.strip_prefix("section")
            && truthy(v)
        {
            out.insert(format!("Section{rest}"), amount(Some(v))?);
        }
    }
    out.retain(|k, _| k != "Section80TTA" && k != "Section80TTB");
    Ok(out)
}

fn filing(doc: &Value) -> Read<Option<FilingIn>> {
    let status = object_or_empty(get(doc, &["filingStatus"]))?;
    let receipt = text(field(status, "receiptNo"))?;
    let section_17 = match field(status, "returnFileSec") {
        Some(Value::Number(n)) => n.as_f64() == Some(17.0),
        _ => false,
    };
    if !section_17 || !digits(&receipt, 15) {
        return Ok(None);
    }
    Ok(Some(FilingIn {
        kind: FilingKind::Revised,
        receipt_no: receipt,
        filed_on: day(field(status, "origRetFiledDate"))?,
    }))
}

// ── filling a return ─────────────────────────────────────────────────────────

/// One of the return's cells that the file fills, by the file's name for it.
fn cell<'a>(inp: &'a mut ReturnInput, name: &str) -> CellRef<'a> {
    let oi = &mut inp.other_income;
    match name {
        "savings_interest" => CellRef::Plain(&mut oi.savings_interest),
        "deposit_interest" => CellRef::Optional(&mut oi.term_deposit_interest_override),
        "other_interest" => CellRef::Plain(&mut oi.other_interest),
        "refund_interest" => CellRef::Plain(&mut oi.interest_on_it_refund),
        _ => CellRef::Plain(&mut oi.dividends),
    }
}

enum CellRef<'a> {
    Plain(&'a mut f64),
    Optional(&'a mut Option<f64>),
}

impl CellRef<'_> {
    fn get(&self) -> Option<f64> {
        match self {
            CellRef::Plain(v) => Some(**v),
            CellRef::Optional(v) => **v,
        }
    }

    fn set(&mut self, value: f64) {
        match self {
            CellRef::Plain(v) => **v = value,
            CellRef::Optional(v) => **v = Some(value),
        }
    }
}

/// A reported figure by the file's name for it.
pub fn reported(p: &PrefillIn, name: &str) -> f64 {
    match name {
        "savings_interest" => p.savings_interest,
        "deposit_interest" => p.deposit_interest,
        "other_interest" => p.other_interest,
        "refund_interest" => p.refund_interest,
        _ => p.dividends,
    }
}

/// Fills the return's blanks. What was typed or read elsewhere stays, and shows as a
/// difference.
pub fn merge_prefill(inp: &mut ReturnInput, file: &PrefillFile) -> Vec<String> {
    let mut notes = file.warnings.clone();
    let earlier = inp.prefill.clone().unwrap_or_default();
    let had_prefill = inp.prefill.is_some();
    let figures = &file.figures;
    fill_identity(inp, &file.identity);

    merge_salary(inp, &figures.salary);
    if inp.salary.iter().any(|f| f.source == Form16Source::Prefill) {
        notes.push(
            "Salary was filled in from this file. Add the Form 16 too: it has the exemptions and deductions"
                .into(),
        );
    }

    for (name, _) in CELLS {
        let (now, before) = (reported(figures, name), reported(&earlier, name));
        let mut c = cell(inp, name);
        let current = c.get();
        let blank = current.is_none_or(|v| v == 0.0);
        let unchanged = had_prefill && current == Some(before);
        if (blank || unchanged) && (now != 0.0 || before != 0.0) {
            c.set(now);
        }
    }

    merge_taxes(inp, figures);

    if let Some(filing) = &file.filing {
        if inp.filing.kind == FilingKind::Revised {
            if inp.filing.receipt_no.is_empty() {
                inp.filing.receipt_no.clone_from(&filing.receipt_no);
            }
            if inp.filing.filed_on.is_empty() {
                inp.filing.filed_on.clone_from(&filing.filed_on);
            }
        } else {
            inp.filing = filing.clone();
            let on = if filing.filed_on.is_empty() {
                "an unknown date"
            } else {
                &filing.filed_on
            };
            notes.push(format!(
                "A return was already filed for this year, on {on}: this one is now set to revise it"
            ));
        }
    }
    inp.prefill = Some(figures.clone());
    notes
}

/// Salary: a Form 16 knows more, so it always wins over the row made from the file.
fn merge_salary(inp: &mut ReturnInput, reported: &[Form16SummaryIn]) {
    let basic: IndexMap<String, Option<f64>> = inp
        .salary
        .iter()
        .map(|f| (f.employer_tan.clone(), f.basic_salary))
        .collect();
    let read: std::collections::HashSet<String> = inp
        .salary
        .iter()
        .filter(|f| f.source != Form16Source::Prefill)
        .map(|f| f.employer_tan.clone())
        .collect();
    inp.salary.retain(|f| f.source != Form16Source::Prefill);
    inp.salary.extend(
        reported
            .iter()
            .filter(|f| !read.contains(&f.employer_tan))
            .cloned(),
    );
    for f in &mut inp.salary {
        if f.basic_salary.is_none() {
            f.basic_salary = basic.get(&f.employer_tan).copied().flatten();
        }
    }
    let known: IndexMap<&str, &Form16SummaryIn> = reported
        .iter()
        .map(|f| (f.employer_tan.as_str(), f))
        .collect();
    for f in &mut inp.salary {
        if let Some(k) = known.get(f.employer_tan.as_str()) {
            if f.employer_address.is_empty() {
                f.employer_address.clone_from(&k.employer_address);
            }
            if f.employer_city.is_empty() {
                f.employer_city.clone_from(&k.employer_city);
            }
            if f.employer_state_code.is_empty() {
                f.employer_state_code.clone_from(&k.employer_state_code);
            }
            if f.employer_pin.is_none_or(|p| p == 0) {
                f.employer_pin = k.employer_pin;
            }
        }
    }
}

/// Tax deducted and paid: rows typed or read from a statement stay.
fn merge_taxes(inp: &mut ReturnInput, figures: &PrefillIn) {
    let taken: std::collections::HashSet<(String, String)> = inp
        .tds_credits
        .iter()
        .filter(|t| t.source != TdsSource::Prefill)
        .map(|t| {
            (
                pytext::upper(pytext::strip(&t.tan)),
                section_key(&t.section),
            )
        })
        .collect();
    inp.tds_credits.retain(|t| t.source != TdsSource::Prefill);
    inp.tds_credits.extend(
        figures
            .tds
            .iter()
            .filter(|t| !taken.contains(&(t.tan.clone(), t.section.clone())))
            .cloned(),
    );
    let paid: std::collections::HashSet<_> = inp.challans.iter().map(challan_key).collect();
    inp.challans.extend(
        figures
            .challans
            .iter()
            .filter(|c| !paid.contains(&challan_key(c)))
            .cloned(),
    );
}

fn fill_identity(inp: &mut ReturnInput, found: &PrefillIdentity) {
    let named = !pytext::strip(&inp.last_name).is_empty();
    if inp.name.is_empty() && !found.name.is_empty() {
        inp.name.clone_from(&found.name);
    }
    if inp.dob.as_deref().is_none_or(str::is_empty)
        && let Some(dob) = found.dob.as_ref().filter(|d| !d.is_empty())
    {
        inp.dob = Some(dob.clone());
    }
    if inp.aadhaar.is_empty() && !found.aadhaar.is_empty() {
        inp.aadhaar.clone_from(&found.aadhaar);
    }
    if let (false, Some(parts)) = (named, &found.parts) {
        for (mine, theirs) in [
            (&mut inp.first_name, &parts.first_name),
            (&mut inp.middle_name, &parts.middle_name),
            (&mut inp.last_name, &parts.last_name),
        ] {
            if mine.is_empty() && !theirs.is_empty() {
                mine.clone_from(theirs);
            }
        }
    }
    // An address is taken whole, or half of two would be mixed.
    if pytext::strip(&inp.address.line1).is_empty() {
        let mobile = inp.address.mobile.clone().filter(|m| !m.is_empty());
        let email = inp.address.email.clone().filter(|e| !e.is_empty());
        inp.address = found.address.clone();
        if mobile.is_some() {
            inp.address.mobile = mobile;
        }
        if email.is_some() {
            inp.address.email = email;
        }
    }
    if inp.address.mobile.as_deref().is_none_or(str::is_empty) {
        inp.address.mobile.clone_from(&found.address.mobile);
    }
    if inp.address.email.as_deref().is_none_or(str::is_empty) {
        inp.address.email.clone_from(&found.address.email);
    }
    let have: std::collections::HashSet<String> = inp
        .bank_accounts
        .iter()
        .map(|b| {
            pytext::strip(&b.account_number)
                .trim_start_matches('0')
                .to_owned()
        })
        .collect();
    let refund = inp.bank_accounts.iter().any(|b| b.is_refund_account);
    for row in &found.bank_accounts {
        if !have.contains(row.account_number.trim_start_matches('0')) {
            let mut account = row.clone();
            account.is_refund_account = account.is_refund_account && !refund;
            inp.bank_accounts.push(account);
        }
    }
    let mut verification = found.verification.clone();
    for (k, v) in &inp.verification {
        if !v.is_empty() {
            verification.insert(k.clone(), v.clone());
        }
    }
    inp.verification = verification;
}

fn year_start(label: &str) -> Result<i128, ItrError> {
    let head: String = label.chars().take(4).collect();
    if head.is_empty() {
        return Ok(0);
    }
    pytext::py_int(&head).ok_or_else(|| {
        ItrError::Refused(format!(
            "invalid literal for int() with base 10: {}",
            py_repr(&head)
        ))
    })
}

/// The losses still usable: a loss is used within eight assessment years of the one it
/// arose in.
pub fn usable_losses(
    figures: &PrefillIn,
    ay_label: &str,
) -> Result<Vec<BroughtForwardLossIn>, ItrError> {
    let start = match year_start(ay_label)? {
        // Python's `int("")` refuses an empty label, unlike a loss's own empty year.
        0 if ay_label.is_empty() => {
            return Err(ItrError::Refused(
                "invalid literal for int() with base 10: ''".into(),
            ));
        }
        s => s,
    };
    let mut out = Vec::new();
    for x in &figures.losses {
        let year = year_start(&x.ay_label)?;
        if start - i128::from(MAX_CARRY_YEARS) <= year && year < start {
            out.push(x.clone());
        }
    }
    Ok(out)
}

/// A message when the file is for another year than the return.
pub fn wrong_year(file: &PrefillFile, ay_label: &str) -> Result<Option<String>, ItrError> {
    match &file.ay_label {
        Some(theirs) if !theirs.is_empty() && theirs != ay_label => Ok(Some(format!(
            "This file is for FY {}, but this return is for FY {}",
            ay_to_fy(theirs)?,
            ay_to_fy(ay_label)?
        ))),
        _ => Ok(None),
    }
}

/// Python's `ay_to_fy`: `2025-26` (or `2025-2026`) to `2024-25`. Years beyond `i128` are
/// refused as not a year label.
fn ay_to_fy(label: &str) -> Result<String, ItrError> {
    let bad = |why: &str| {
        ItrError::Refused(format!(
            "Invalid year label {}. {why}",
            crate::text::quoted(label)
        ))
    };
    let parts: Vec<&str> = label.split('-').collect();
    let [start, suffix] = parts[..] else {
        return Err(bad("Expected format 'YYYY-YY'."));
    };
    if [start, suffix]
        .iter()
        .any(|p| p.is_empty() || !p.chars().all(pytext::is_digit))
    {
        return Err(bad("Expected format 'YYYY-YY'."));
    }
    // `str.isdigit()` takes superscripts, which `int()` then refuses.
    let number = |s: &str| {
        pytext::py_int(s).ok_or_else(|| {
            ItrError::Refused(format!(
                "invalid literal for int() with base 10: {}",
                crate::text::quoted(s)
            ))
        })
    };
    let (start, suffix) = (number(start)?, number(suffix)?);
    // The year before the end year, which cannot overflow where the end year itself would.
    let before_end = if suffix < 100 {
        start
            .checked_div(100)
            .and_then(|h| h.checked_mul(100))
            .and_then(|h| h.checked_add(suffix - 1))
    } else {
        Some(suffix - 1)
    };
    match before_end {
        Some(year) if year == start => Ok(year_label(start - 1)),
        Some(_) => Err(bad("End year must be start year + 1.")),
        None => Err(bad("Expected format 'YYYY-YY'.")),
    }
}

shown_in_debug! {
    PrefillFile { ay_label }
    PrefillIdentity {}
    NameParts {}
}
