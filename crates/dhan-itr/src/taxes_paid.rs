//! Tax already paid: TDS, TCS and challans, in each form's own shape, and filling them in
//! from Form 26AS, the AIS and challan receipts. ITR-1 and ITR-2 hold the same facts under
//! different names; totals are summed from the rounded rows, so the schedules tie to Part
//! B's taxes paid. Ported from `itr/schedule_taxes_paid.py`.

use std::collections::HashSet;
use std::sync::LazyLock;

use dhan_domain::statements::{AnnualInformation, ChallanReceipt, Form26As, TaxCredit};
use dhan_domain::{py_max, py_sum};
use dhan_pytext as pytext;
use dhan_rules::IncomeTax;
use indexmap::IndexMap;
use jiff::civil::Date;
use regex::Regex;
use serde_json::{Map, Value, json};

use crate::input::{
    AisIncomeIn, ChallanIn, ReturnInput, TcsCreditIn, TcsSource, TdsCreditIn, TdsSource, parse_day,
};
use crate::rounding::rupees;
use crate::salary::salary_parts;
use crate::text::thousands;

/// Section as printed in Form 26AS, the schema's code for it, and the head it belongs to.
pub const TDS_SECTIONS: [(&str, &str, &str); 6] = [
    ("192A", "192A", "OS"), // PF withdrawal
    ("193", "193", "OS"),   // interest on securities
    ("194", "194", "OS"),   // dividends
    ("194A", "94A", "OS"),  // bank and deposit interest
    ("194DA", "4DA", "OS"), // life insurance
    ("194K", "94K", "OS"),  // mutual fund income
];
const INTEREST: [&str; 2] = ["193", "194A"];
const DIVIDEND: [&str; 2] = ["194", "194K"];

fn pattern(p: &str) -> Regex {
    pytext::py_regex(p)
}
static TAN: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A[A-Z]{4}\d{5}[A-Z]\z"));
static BSR: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A\d{3}[0-9A-Z]{4}\z"));
static SERIAL: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A\d{1,5}\z"));

fn sections_entry(key: &str) -> Option<(&'static str, &'static str)> {
    TDS_SECTIONS
        .iter()
        .find(|(printed, _, _)| *printed == key)
        .map(|(_, code, head)| (*code, *head))
}

/// A section as the tables compare it: stripped, upper case, without spaces.
pub fn section_key(value: &str) -> String {
    pytext::upper(pytext::strip(value)).replace(' ', "")
}

fn upper(s: &str) -> String {
    pytext::upper(pytext::strip(s))
}

fn fy_start(inp: &ReturnInput) -> i32 {
    inp.fy_start().unwrap_or(0)
}

fn april_first(year: i32) -> Date {
    i16::try_from(year)
        .ok()
        .and_then(|y| Date::new(y, 4, 1).ok())
        .unwrap_or(Date::MIN)
}

// ── checks ────────────────────────────────────────────────────────────────────

/// Rows that cannot be filed as they stand.
pub fn problems(inp: &ReturnInput) -> Vec<String> {
    let mut out = Vec::new();
    for f in &inp.salary {
        if f.tds != 0.0 && !TAN.is_match(&f.employer_tan) {
            let who = if f.employer_name.is_empty() {
                "an employer"
            } else {
                &f.employer_name
            };
            out.push(format!(
                "Form 16 of {who}: its TDS needs the employer's TAN"
            ));
        }
    }
    for (i, t) in inp.tds_credits.iter().enumerate() {
        let i = i + 1;
        let who = if t.deductor_name.is_empty() {
            format!("TDS row {i}")
        } else {
            format!("TDS row {i} ({})", t.deductor_name)
        };
        if pytext::strip(&t.deductor_name).is_empty() {
            out.push(format!("{who}: enter the deductor's name"));
        }
        if !TAN.is_match(&upper(&t.tan)) {
            out.push(format!("{who}: the deductor's TAN is missing or malformed"));
        }
        if sections_entry(&section_key(&t.section)).is_none() {
            let section = if t.section.is_empty() {
                "(blank)"
            } else {
                &t.section
            };
            let known: Vec<&str> = TDS_SECTIONS.iter().map(|s| s.0).collect();
            out.push(format!(
                "{who}: section {section} is not supported; use one of {}",
                known.join(", ")
            ));
        }
        if t.tds > t.gross_amount {
            out.push(format!(
                "{who}: the tax deducted is more than the amount paid"
            ));
        }
    }
    for (i, t) in inp.tcs_credits.iter().enumerate() {
        if pytext::strip(&t.collector_name).is_empty() || !TAN.is_match(&upper(&t.tan)) {
            out.push(format!(
                "TCS row {}: enter the collector's name and TAN",
                i + 1
            ));
        }
    }
    let start = fy_start(inp);
    for (i, c) in inp.challans.iter().enumerate() {
        let i = i + 1;
        if !BSR.is_match(&upper(&c.bsr_code)) {
            out.push(format!("Challan {i}: the BSR code must be 7 characters"));
        }
        if !SERIAL.is_match(pytext::strip(&c.serial)) {
            out.push(format!(
                "Challan {i}: the challan number must be up to 5 digits"
            ));
        }
        match parse_day(&c.date) {
            Some(paid) if paid < april_first(start) => out.push(format!(
                "Challan {i}: the date must be on or after 1 April {start}"
            )),
            None => out.push(format!(
                "Challan {i}: the date must be on or after 1 April {start}"
            )),
            // Python takes 20260315 or 2026-W11-7 too, and writes it as typed, which the
            // form refuses (fixed, as the owner decided).
            Some(paid) if paid.to_string() != c.date => {
                out.push(format!("Challan {i}: enter the date as YYYY-MM-DD"));
            }
            Some(_) => {}
        }
    }
    out
}

/// Income reported by others that the return does not declare in full.
pub fn undeclared_income(inp: &ReturnInput, interest: f64, dividends: f64) -> Vec<String> {
    if let Some(ais) = &inp.ais {
        let reported_interest =
            ais.savings_interest + ais.deposit_interest + ais.other_interest + ais.refund_interest;
        return [("interest", reported_interest, interest), ("dividends", ais.dividends, dividends)]
            .into_iter()
            .filter(|(_, reported, declared)| reported - declared > 1.0)
            .map(|(label, reported, declared)| {
                format!(
                    "The AIS reports Rs {} of {label} but the return declares Rs {}, Rs {} less. Declare it, or if the AIS is wrong send feedback on it from the tax portal",
                    thousands(reported),
                    thousands(declared),
                    thousands(reported - declared)
                )
            })
            .collect();
    }
    let mut out = Vec::new();
    for (label, sections, declared) in [
        ("interest", INTEREST, interest),
        ("dividends", DIVIDEND, dividends),
    ] {
        let reported = py_sum(
            inp.tds_credits
                .iter()
                .filter(|t| sections.contains(&section_key(&t.section).as_str()))
                .map(|t| t.gross_amount),
        );
        if reported - declared > 1.0 {
            out.push(format!(
                "Your deductors reported Rs {} of {label} but the return declares Rs {}: Rs {} is missing",
                thousands(reported),
                thousands(declared),
                thousands(reported - declared)
            ));
        }
    }
    out
}

// ── filling them in from the official documents ────────────────────────────────

/// Puts a Form 26AS's credits on the return and says what needs attention. Rows from an
/// earlier upload, and typed rows for the same TAN and section, are replaced; other typed
/// rows stay.
pub fn merge_26as(inp: &mut ReturnInput, statement: &Form26As) -> Vec<String> {
    let mut notes = statement.warnings.clone();
    let mut tds: Vec<TdsCreditIn> = Vec::new();
    for c in &statement.tds {
        if c.unconfirmed > 1.0 {
            notes.push(format!(
                "{}: Rs {} of tax is not confirmed in Form 26AS yet, so it is not claimed. Ask them to correct their statement, then upload again",
                c.name,
                thousands(c.unconfirmed)
            ));
        }
        if c.section == "192" {
            notes.extend(salary_notes(inp, c));
        } else if sections_entry(&c.section).is_some() || c.tax != 0.0 {
            tds.push(TdsCreditIn {
                deductor_name: c.name.clone(),
                tan: c.tan.clone(),
                section: c.section.clone(),
                gross_amount: py_max(0.0, c.gross),
                tds: py_max(0.0, c.tax),
                source: TdsSource::Form26as,
            });
        } else if c.gross != 0.0 {
            notes.push(format!(
                "{}: Rs {} under section {} is not supported; add it by hand",
                c.name,
                thousands(c.gross),
                c.section
            ));
        }
        if c.section == "192A" && c.gross != 0.0 {
            notes.push(format!(
                "{}: you withdrew Rs {} of PF. If it is taxable, add it to the income",
                c.name,
                thousands(c.gross)
            ));
        }
    }
    let found: HashSet<(String, String)> = tds
        .iter()
        .map(|t| (t.tan.clone(), section_key(&t.section)))
        .collect();
    let mut kept: Vec<TdsCreditIn> = inp
        .tds_credits
        .iter()
        .filter(|t| {
            t.source == TdsSource::Own && !found.contains(&(upper(&t.tan), section_key(&t.section)))
        })
        .cloned()
        .collect();
    kept.extend(tds.iter().cloned());
    inp.tds_credits = kept;

    let mut tcs_by_tan: IndexMap<String, TcsCreditIn> = IndexMap::new();
    for c in &statement.tcs {
        let row = tcs_by_tan
            .entry(c.tan.clone())
            .or_insert_with(|| TcsCreditIn {
                collector_name: c.name.clone(),
                tan: c.tan.clone(),
                amount: 0.0,
                source: TcsSource::Form26as,
            });
        row.amount += py_max(0.0, c.tax);
    }
    let mut tcs: Vec<TcsCreditIn> = inp
        .tcs_credits
        .iter()
        .filter(|t| t.source != TcsSource::Form26as && !tcs_by_tan.contains_key(&upper(&t.tan)))
        .cloned()
        .collect();
    tcs.extend(tcs_by_tan.into_values().filter(|t| t.amount != 0.0));
    inp.tcs_credits = tcs;

    let dividends = py_sum(
        tds.iter()
            .filter(|t| DIVIDEND.contains(&section_key(&t.section).as_str()))
            .map(|t| t.gross_amount),
    );
    if dividends != 0.0 && inp.other_income.dividends == 0.0 {
        inp.other_income.dividends = dividends;
        notes.push(format!(
            "Filled in Rs {} of dividends. Form 26AS may not list every company; check the AIS",
            thousands(dividends)
        ));
    }
    notes
}

/// The AIS's totals, by the name it gives them.
fn ais_figure(a: &AnnualInformation, name: &str) -> f64 {
    match name {
        "savings_interest" => a.savings_interest,
        "deposit_interest" => a.deposit_interest,
        "other_interest" => a.other_interest,
        "refund_interest" => a.refund_interest,
        _ => a.dividends,
    }
}

fn earlier_figure(a: &AisIncomeIn, name: &str) -> f64 {
    match name {
        "savings_interest" => a.savings_interest,
        "deposit_interest" => a.deposit_interest,
        "other_interest" => a.other_interest,
        "refund_interest" => a.refund_interest,
        _ => a.dividends,
    }
}

const AIS_FIELDS: [&str; 5] = [
    "savings_interest",
    "deposit_interest",
    "other_interest",
    "refund_interest",
    "dividends",
];

/// The cell of the return each AIS total fills. `deposit_interest` fills an optional cell.
fn cell<'a>(oi: &'a mut crate::input::OtherIncomeIn, name: &str) -> Cell<'a> {
    match name {
        "savings_interest" => Cell::Plain(&mut oi.savings_interest),
        "deposit_interest" => Cell::Optional(&mut oi.term_deposit_interest_override),
        "other_interest" => Cell::Plain(&mut oi.other_interest),
        "refund_interest" => Cell::Plain(&mut oi.interest_on_it_refund),
        _ => Cell::Plain(&mut oi.dividends),
    }
}

pub(crate) enum Cell<'a> {
    Plain(&'a mut f64),
    Optional(&'a mut Option<f64>),
}

impl Cell<'_> {
    pub(crate) fn get(&self) -> Option<f64> {
        match self {
            Cell::Plain(v) => Some(**v),
            Cell::Optional(v) => **v,
        }
    }

    pub(crate) fn set(&mut self, value: f64) {
        match self {
            Cell::Plain(v) => **v = value,
            Cell::Optional(v) => **v = Some(value),
        }
    }
}

/// Capitalises the first letter and lowers the rest, as Python's `str.capitalize` does for
/// the AIS's own names of income, which are ASCII (Python titlecases a first letter such as
/// `ǆ`, which upper case does not match).
fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |first| {
        first
            .to_uppercase()
            .chain(chars.flat_map(char::to_lowercase))
            .collect()
    })
}

/// Fills interest and dividends from the AIS; amounts the taxpayer typed stay.
#[allow(clippy::float_cmp)] // Python compares the figures exactly
pub fn merge_ais(inp: &mut ReturnInput, statement: &AnnualInformation) -> Vec<String> {
    let earlier = inp.ais.clone().unwrap_or_default();
    let from_26as = py_sum(
        inp.tds_credits
            .iter()
            .filter(|t| {
                t.source == TdsSource::Form26as
                    && DIVIDEND.contains(&section_key(&t.section).as_str())
            })
            .map(|t| t.gross_amount),
    );
    let mut notes: Vec<String> = Vec::new();
    if !statement.payers.is_empty() {
        notes.push(
            "The AIS can repeat, misstate or miss income. Check these figures against bank interest certificates and your own dividend records"
                .into(),
        );
    }
    for (name, payers) in &statement.payers {
        let listed: Vec<String> = payers
            .iter()
            .map(|(p, v)| format!("{p} Rs {}", thousands(*v)))
            .collect();
        notes.push(format!(
            "{}: {}",
            capitalize(&name.replace('_', " ")),
            listed.join(", ")
        ));
    }
    notes.extend(statement.warnings.iter().cloned());
    inp.ais = Some(AisIncomeIn {
        savings_interest: statement.savings_interest,
        deposit_interest: statement.deposit_interest,
        other_interest: statement.other_interest,
        refund_interest: statement.refund_interest,
        dividends: statement.dividends,
    });
    for name in AIS_FIELDS {
        let (reported, before) = (ais_figure(statement, name), earlier_figure(&earlier, name));
        let mut slot = cell(&mut inp.other_income, name);
        let current = slot.get();
        let ours = current
            .is_none_or(|c| c == 0.0 || c == before || (name == "dividends" && c == from_26as));
        if ours && (reported != 0.0 || before != 0.0) {
            slot.set(reported);
        } else if let Some(current) = current
            && reported != 0.0
            && (current - reported).abs() > 1.0
        {
            notes.push(format!(
                "Kept the Rs {} you entered for {}; the AIS reports Rs {}",
                thousands(current),
                name.replace('_', " "),
                thousands(reported)
            ));
        }
    }
    notes
}

fn salary_notes(inp: &ReturnInput, credit: &TaxCredit) -> Vec<String> {
    let forms: Vec<_> = inp
        .salary
        .iter()
        .filter(|f| f.employer_tan == credit.tan)
        .collect();
    if forms.is_empty() {
        return vec![format!(
            "{} paid you a salary: attach its Form 16",
            credit.name
        )];
    }
    let claimed = py_sum(forms.iter().map(|f| f.tds));
    if (claimed - credit.tax).abs() > 1.0 {
        return vec![format!(
            "{}: the Form 16 shows Rs {} of tax but Form 26AS shows Rs {}",
            credit.name,
            thousands(claimed),
            thousands(credit.tax)
        )];
    }
    Vec::new()
}

/// Adds a challan, replacing one with the same key.
pub fn merge_challan(inp: &mut ReturnInput, receipt: &ChallanReceipt) {
    let row = ChallanIn {
        bsr_code: receipt.bsr_code.clone(),
        date: receipt.date.clone(),
        serial: receipt.serial.clone(),
        amount: receipt.amount,
    };
    let key = challan_key(&row);
    inp.challans.retain(|c| challan_key(c) != key);
    inp.challans.push(row);
}

/// A challan's serial number as Python's `int()` reads it: its digits with leading zeros
/// dropped (so `007` and `7` are one), of any script and any length.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Serial {
    Number(String),
    /// Not a number; Python's -1. Python raises for a superscript digit, which counts here.
    NotANumber,
}

/// A challan's identity: BSR code, date and serial number.
pub fn challan_key(c: &ChallanIn) -> (String, String, Serial) {
    let serial = pytext::strip(&c.serial);
    let digits: Option<String> = (!serial.is_empty())
        .then(|| {
            serial
                .chars()
                .map(|ch| pytext::decimal(ch).and_then(|d| char::from_digit(d, 10)))
                .collect()
        })
        .flatten();
    let number = digits.map_or(Serial::NotANumber, |d| {
        let trimmed = d.trim_start_matches('0');
        Serial::Number(if trimmed.is_empty() {
            "0".into()
        } else {
            trimmed.into()
        })
    });
    (
        pytext::strip(&c.bsr_code).to_owned(),
        c.date.clone(),
        number,
    )
}

// ── rows ──────────────────────────────────────────────────────────────────────

fn party(tan: &str, name: &str) -> Value {
    let name = pytext::strip(name);
    json!({"TAN": upper(tan), "EmployerOrDeductorOrCollecterName": if name.is_empty() { "NA" } else { name }})
}

fn salary_rows(inp: &ReturnInput, rules: &IncomeTax) -> Vec<Value> {
    inp.salary
        .iter()
        .zip(salary_parts(inp, inp.regime, rules).by_employer)
        .filter(|(f, _)| f.tds != 0.0)
        .map(|(f, net)| {
            json!({
                "EmployerOrDeductorOrCollectDetl": party(&f.employer_tan, &f.employer_name),
                "IncChrgSal": net.max(0),
                "TotalTDSSal": rupees(f.tds),
            })
        })
        .collect()
}

fn challan_rows(inp: &ReturnInput) -> Vec<(Value, String, i64)> {
    inp.challans
        .iter()
        .filter(|c| c.amount != 0.0)
        .map(|c| {
            // `problems` refuses a serial that is not a number before a file is made.
            let serial = i64::try_from(pytext::py_int(&c.serial).unwrap_or(0)).unwrap_or(0);
            let amount = rupees(c.amount);
            // The day as the form writes it; `problems` refuses one that cannot be read.
            let day = parse_day(&c.date).map_or_else(|| c.date.clone(), |d| d.to_string());
            let row = json!({"BSRCode": upper(&c.bsr_code), "DateDep": day, "SrlNoOfChaln": serial, "Amt": amount});
            (row, day, amount)
        })
        .collect()
}

/// A sum of whole rupees that holds at the largest figure instead of overflowing (a return
/// may list many rows of up to ±1e15 each).
pub(crate) fn total(values: impl IntoIterator<Item = i64>) -> i64 {
    values.into_iter().fold(0, i64::saturating_add)
}

fn block(rows: &[Value], rows_key: &str, total_key: &str, total: i64) -> Option<Value> {
    (!rows.is_empty()).then(|| json!({rows_key: rows, total_key: total}))
}

/// The names of the form's schedules, and its rows of other TDS and of TCS.
fn form_rows(
    form: &str,
    other: &[&TdsCreditIn],
    tcs: &[&TcsCreditIn],
    year: &str,
) -> ([&'static str; 3], &'static str, Vec<Value>, Vec<Value>) {
    // `problems` refuses an unsupported section before a file is made.
    let entry = |t: &TdsCreditIn| sections_entry(&section_key(&t.section)).unwrap_or(("", "OS"));

    if form == "ITR-1" {
        (
            ["TDSonSalaries", "TDSonOthThanSals", "TaxPayments"],
            "TDSonOthThanSal",
            other
                .iter()
                .map(|t| {
                    json!({
                        "EmployerOrDeductorOrCollectDetl": party(&t.tan, &t.deductor_name),
                        "TDSSection": entry(t).0,
                        "AmtForTaxDeduct": rupees(t.gross_amount),
                        "DeductedYr": year,
                        "TotTDSOnAmtPaid": rupees(t.tds),
                        "ClaimOutOfTotTDSOnAmtPaid": rupees(t.tds),
                    })
                })
                .collect(),
            tcs.iter()
                .map(|t| {
                    json!({
                        "EmployerOrDeductorOrCollectDetl": party(&t.tan, &t.collector_name),
                        "AmtTaxCollected": rupees(t.amount), "CollectedYr": year,
                        "TotalTCS": rupees(t.amount), "AmtTCSClaimedThisYear": rupees(t.amount),
                    })
                })
                .collect(),
        )
    } else {
        (
            ["ScheduleTDS1", "ScheduleTDS2", "ScheduleIT"],
            "TDSOthThanSalaryDtls",
            other
                .iter()
                .map(|t| {
                    json!({
                        "TDSCreditName": "S",
                        "TANOfDeductor": upper(&t.tan),
                        "TDSSection": entry(t).0,
                        "TaxDeductCreditDtls": {"TaxDeductedOwnHands": rupees(t.tds), "TaxClaimedOwnHands": rupees(t.tds)},
                        "GrossAmount": rupees(t.gross_amount),
                        "HeadOfIncome": entry(t).1,
                        "AmtCarriedFwd": 0,
                    })
                })
                .collect(),
            tcs.iter()
                .map(|t| {
                    json!({
                        "TCSCreditOwner": "1",
                        "EmployerOrDeductorOrCollectTAN": upper(&t.tan),
                        "TCSCurrFYDtls": {"TCSAmtCollOwnHand": rupees(t.amount)},
                        "TCSClaimedThisYearDtls": {"TCSAmtCollOwnHand": rupees(t.amount)},
                        "AmtCarriedFwd": 0,
                    })
                })
                .collect(),
        )
    }
}

/// `(schedules to add to the form body, the TaxesPaid cells)`. `form` is `ITR-1` or `ITR-2`.
pub fn build(
    inp: &ReturnInput,
    form: &str,
    rules: &IncomeTax,
) -> (Map<String, Value>, Map<String, Value>) {
    let salary = salary_rows(inp, rules);
    let challans = challan_rows(inp);
    let other: Vec<&TdsCreditIn> = inp.tds_credits.iter().filter(|t| t.tds != 0.0).collect();
    let tcs: Vec<&TcsCreditIn> = inp.tcs_credits.iter().filter(|t| t.amount != 0.0).collect();
    let salary_tds = total(
        salary
            .iter()
            .map(|r| r["TotalTDSSal"].as_i64().unwrap_or(0)),
    );
    let other_tds = total(other.iter().map(|t| rupees(t.tds)));
    let tcs_total = total(tcs.iter().map(|t| rupees(t.amount)));
    let start = fy_start(inp);
    let year = start.to_string();

    let (names, other_key, other_rows, tcs_rows) = form_rows(form, &other, &tcs, &year);

    let challan_total = total(challans.iter().map(|c| c.2));
    // Paid within the year is advance tax; after it, self-assessment tax.
    let year_end = format!("{}-03-31", i64::from(start) + 1);
    let advance = total(
        challans
            .iter()
            .filter(|c| c.1.as_str() <= year_end.as_str())
            .map(|c| c.2),
    );
    let mut blocks = Map::new();
    for (name, value) in [
        (
            names[0],
            block(&salary, "TDSonSalary", "TotalTDSonSalaries", salary_tds),
        ),
        (
            names[1],
            block(&other_rows, other_key, "TotalTDSonOthThanSals", other_tds),
        ),
        (
            names[2],
            block(
                &challans.into_iter().map(|c| c.0).collect::<Vec<_>>(),
                "TaxPayment",
                "TotalTaxPayments",
                challan_total,
            ),
        ),
        (
            "ScheduleTCS",
            block(&tcs_rows, "TCS", "TotalSchTCS", tcs_total),
        ),
    ] {
        if let Some(v) = value {
            blocks.insert(name.into(), v);
        }
    }
    let mut paid = Map::new();
    let figures = [
        ("AdvanceTax", advance),
        ("TDS", salary_tds.saturating_add(other_tds)),
        ("TCS", tcs_total),
        ("SelfAssessmentTax", challan_total.saturating_sub(advance)),
    ];
    for (k, v) in figures {
        paid.insert(k.into(), v.into());
    }
    paid.insert(
        "TotalTaxesPaid".into(),
        total(figures.iter().map(|f| f.1)).into(),
    );
    (blocks, paid)
}
