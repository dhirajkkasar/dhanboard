//! Reads a Form 16's text (`app/engine/form16_parser.py`). The parser never guesses: a
//! label it cannot find leaves its figure at zero and adds a warning, so the user can be
//! asked to put it right rather than a wrong number being filed.
//!
//! Two layouts: the government's (TRACES) form, whose labels wrap around their own values,
//! and a plain one with a label and its figure on a line. The importers turn the PDF into
//! text; this module only reads the text.

use std::sync::LazyLock;

use dhan_domain::py_sum;
use dhan_pytext::{
    self as pytext, float_or_error, py_regex, py_regex_cached, strptime_d_b_y, thousands,
};
use regex::Regex;

use crate::input::{Dict, Form16SummaryIn};

const PAN: &str = r"[A-Z]{5}[0-9]{4}[A-Z]";
const TAN: &str = r"[A-Z]{4}[0-9]{5}[A-Z]";

const EMPLOYER_NAME_LABELS: [&str; 3] = [
    "Name and address of the Employer",
    "Name of the Employer",
    "Employer Name",
];
const EMPLOYER_TAN_LABELS: [&str; 4] = [
    "TAN of the Deductor",
    "TAN of the Employer",
    "TAN of Employer",
    "TAN",
];
const EMPLOYEE_NAME_LABELS: [&str; 3] = [
    "Name and address of the Employee",
    "Name of the Employee",
    "Employee Name",
];
const EMPLOYEE_PAN_LABELS: [&str; 3] = ["PAN of the Employee", "PAN of Employee", "Employee PAN"];

const GROSS: &[&str] = &["Gross Salary"];
const STANDARD: &[&str] = &[
    "Standard deduction under section 16(ia)",
    "Standard deduction",
];
const TDS: &[&str] = &[
    "Total amount of tax deducted",
    "Total Tax Deducted",
    "Total TDS",
];

/// The plain layout's figures: label alternatives, in the order they are looked for.
const MONEY_FIELDS: [(Money, &[&str]); 7] = [
    (Money::Gross, GROSS),
    (
        Money::Exemptions,
        &["Exemptions under section 10", "Exemptions u/s 10"],
    ),
    (Money::Perquisites, &["Perquisites"]),
    (Money::Standard, STANDARD),
    (
        Money::Professional,
        &["Professional tax under section 16(iii)", "Professional tax"],
    ),
    (Money::Taxable, &["Total Taxable Income", "Taxable Income"]),
    (Money::Tds, TDS),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Money {
    Gross,
    Exemptions,
    Perquisites,
    Standard,
    Professional,
    Taxable,
    Tds,
}

impl Money {
    fn field(self, f: &mut Form16SummaryIn) -> &mut f64 {
        match self {
            Money::Gross => &mut f.gross_salary,
            Money::Exemptions => &mut f.exemptions_10,
            Money::Perquisites => &mut f.perquisites,
            Money::Standard => &mut f.standard_deduction,
            Money::Professional => &mut f.professional_tax,
            Money::Taxable => &mut f.total_taxable_income,
            Money::Tds => &mut f.tds,
        }
    }
}

/// A case-insensitive pattern starting with a label's literal text.
fn labelled(label: &str, rest: &str) -> Regex {
    py_regex_cached(&format!("(?i){}{rest}", regex::escape(label)))
}

/// The first `pattern` on (or just after) a label's line, in capitals.
fn find_code(text: &str, labels: &[&str], pattern: &str) -> Option<String> {
    labels.iter().find_map(|label| {
        labelled(label, &format!(r"[^\n]*?({pattern})"))
            .captures(text)
            .map(|m| pytext::upper(&m[1]))
    })
}

/// The rest of the first label's line (names and addresses).
fn find_line(text: &str, labels: &[&str]) -> Option<String> {
    labels.iter().find_map(|label| {
        labelled(label, r"[ \t]*[:\-]?[ \t]*(.*)")
            .captures(text)
            .map(|m| pytext::strip(&m[1]).to_owned())
            .filter(|rest| !rest.is_empty())
    })
}

/// The last number on the first label line that carries one; the figure may spill to the
/// next line. Taking the last skips the digits of a label such as "section 16(ia)".
///
/// Linear in the text: a stretch already found to hold no digit (and so no number) is not
/// read again for a later match of the same label.
fn find_amount(text: &str, labels: &[&str]) -> Result<Option<f64>, String> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\d[\d,]*(?:\.\d+)?"));
    // The next line break after `from`, remembered: matches only move forward, so a break
    // found once serves every match before it.
    let mut known: Option<(usize, usize)> = None;
    let mut line_end = |from: usize| match known {
        Some((start, end)) if (start..=end).contains(&from) => end,
        _ => {
            let end = text[from..].find('\n').map_or(text.len(), |n| from + n);
            known = Some((from, end));
            end
        }
    };
    for label in labels {
        let mut clean_until = 0;
        for m in labelled(label, "").find_iter(text) {
            let first_end = line_end(m.end());
            let mut segments = vec![(m.end(), first_end)];
            if first_end < text.len() {
                segments.push((first_end + 1, line_end(first_end + 1)));
            }
            for (start, end) in segments {
                if end <= clean_until {
                    continue;
                }
                // No digit before `clean_until`, so no number starts there.
                if let Some(last) = NUMBER.find_iter(&text[start.max(clean_until)..end]).last() {
                    let cleaned = last.as_str().replace([',', '₹'], "");
                    let cleaned = pytext::strip(&cleaned);
                    if !cleaned.is_empty() {
                        return float_or_error(cleaned).map(Some);
                    }
                }
                clean_until = end;
            }
        }
    }
    Ok(None)
}

fn iso(text: &str) -> Result<String, String> {
    let (y, m, d) = strptime_d_b_y(text)?;
    Ok(format!("{y:04}-{m:02}-{d:02}"))
}

/// The period of employment: from a "Period" line, from the first pair of printed dates,
/// or from the first two ISO dates.
fn find_period(text: &str) -> Result<(Option<String>, Option<String>), String> {
    static PERIOD: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(r"Period[^\n]*?(\d{4}-\d{2}-\d{2})\s*(?:to|To|-)\s*(\d{4}-\d{2}-\d{2})")
    });
    static PRINTED: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(\d{2}-[A-Z][a-z]{2}-\d{4})\s+(\d{2}-[A-Z][a-z]{2}-\d{4})"));
    static ISO: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\d{4}-\d{2}-\d{2}"));
    if let Some(m) = PERIOD.captures(text) {
        return Ok((Some(m[1].to_owned()), Some(m[2].to_owned())));
    }
    if let Some(m) = PRINTED.captures(text) {
        return Ok((Some(iso(&m[1])?), Some(iso(&m[2])?)));
    }
    let mut dates = ISO.find_iter(text).map(|d| d.as_str().to_owned());
    Ok(match (dates.next(), dates.next()) {
        (Some(a), Some(b)) => (Some(a), Some(b)),
        _ => (None, None),
    })
}

// ── Government (TRACES) layout ────────────────────────────────────────────────
// Labels wrap around their own value ("Value of perquisites under section 17(2)
// (as per Form No. 12BA,\n(b) 480000.00\nwherever applicable)"), so an amount is a
// number with paise, read from the stretch between one label and the next.

/// Python's `(?<![\d.])\d[\d,]*\.\d{2}(?!\d)` found all through `text`, as numbers.
/// Linear and without copying the text: a run of digits and commas that fails is skipped
/// whole, since every start inside it ends at the same place.
fn paise(text: &str) -> Result<Vec<f64>, String> {
    let digit = |c: char| pytext::decimal(c).is_some();
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if !digit(c) || prev.is_some_and(|p| digit(p) || p == '.') {
            prev = Some(c);
            at += c.len_utf8();
            continue;
        }
        let mut end = at + c.len_utf8();
        let mut last = c;
        for d in text[end..].chars() {
            if !(digit(d) || d == ',') {
                break;
            }
            end += d.len_utf8();
            last = d;
        }
        let mut tail = text[end..].chars();
        let cents = match (tail.next(), tail.next(), tail.next(), tail.next()) {
            (Some('.'), Some(a), Some(b), after)
                if digit(a) && digit(b) && !after.is_some_and(digit) =>
            {
                Some((a, b))
            }
            _ => None,
        };
        if let Some((a, b)) = cents {
            let stop = end + 1 + a.len_utf8() + b.len_utf8();
            out.push(float_or_error(&text[at..stop].replace(',', ""))?);
            prev = Some(b);
            at = stop;
        } else {
            prev = Some(last);
            at = end;
        }
    }
    Ok(out)
}

/// The amounts between two label patterns; `None` when there are none.
fn between(text: &str, start: &str, stop: &str) -> Result<Option<Vec<f64>>, String> {
    let found = match py_regex_cached(&format!("(?is){start}(.*?){stop}")).captures(text) {
        Some(m) => paise(&m[1])?,
        None => Vec::new(),
    };
    Ok((!found.is_empty()).then_some(found))
}

/// Chapter VI-A sections, the first that matches a row wins: specific before general.
const VIA_SECTIONS: [(&str, &str); 10] = [
    (r"80CCD\s*\(1B\)", "Section80CCD1B"),
    (r"80CCD\s*\(2\)", "Section80CCDEmployer"),
    (r"80CCD\s*\(1\)", "Section80CCDEmployeeOrSE"),
    (r"80CCH", "AnyOthSec80CCH"),
    (r"80CCC", "Section80CCC"),
    (r"80C\b", "Section80C"),
    (r"80D\b", "Section80D"),
    (r"80E\b", "Section80E"),
    (r"80G\b", "Section80G"),
    (r"80TTA", "Section80TTA"),
];

/// Splits the deductions block where a row starts: Python's
/// `re.split(r"\n(?=(?:\(\w\) )?(?:Total )?(?:Deductions? |Amount Deductible|of amount))")`.
fn via_rows(block: &str) -> Vec<&str> {
    static ROW_START: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(r"\A(?:\(\w\) )?(?:Total )?(?:Deductions? |Amount Deductible|of amount)")
    });
    let mut rows = Vec::new();
    let mut start = 0;
    for (at, _) in block.match_indices('\n') {
        if ROW_START.is_match(&block[at + 1..]) {
            rows.push(&block[start..at]);
            start = at + 1;
        }
    }
    rows.push(&block[start..]);
    rows
}

fn traces_chapter_via(text: &str, warnings: &mut Vec<String>) -> Result<Dict<f64>, String> {
    static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"(?is)10\.\s*Deductions under Chapter VI-A(.*?)Aggregate of deductible amount(.*?)12\.\s*Total taxable income",
        )
    });
    static SUBTOTAL: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)Total deduction under section 80C"));
    static SECTIONS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        VIA_SECTIONS
            .iter()
            .map(|(p, k)| (py_regex(p), *k))
            .collect()
    });
    let Some(m) = BLOCK.captures(text) else {
        warnings.push("Could not parse 'Deductions under Chapter VI-A' from Form 16".into());
        return Ok(Dict::new());
    };
    let mut claims = Dict::new();
    for row in via_rows(&m[1]) {
        let amounts = paise(row)?;
        let Some(&amount) = amounts.last() else {
            continue;
        };
        if SUBTOTAL.is_match(row) {
            continue;
        }
        // The deductible column is the last.
        let key = SECTIONS
            .iter()
            .find(|(p, _)| p.is_match(row))
            .map(|(_, k)| *k);
        if let Some(key) = key
            && amount != 0.0
        {
            *claims.entry(key.to_owned()).or_insert(0.0) += amount;
        }
    }
    let stated = paise(&m[2])?;
    if stated
        .first()
        .is_none_or(|s| (s - py_sum(claims.values().copied())).abs() > 1.0)
    {
        warnings.push(
            "The Chapter VI-A deductions read from Form 16 do not add up to its total — check them"
                .into(),
        );
    }
    Ok(claims)
}

/// The government layout's figures, in the order Python reads them (and warns of them):
/// label for the warning, the pattern before the figure, the pattern after it, required.
const TRACES_FIGURES: [(&str, &str, &str, bool); 13] = [
    (
        "Salary under section 17(1)",
        r"contained in section 17\(1\)",
        r"Value of perquisites",
        true,
    ),
    (
        "Perquisites under section 17(2)",
        r"perquisites under section 17\(2\)",
        r"Profits in lieu",
        true,
    ),
    (
        "Profits in lieu under section 17(3)",
        r"in lieu of salary under section 17\(3\)",
        r"\(d\) Total",
        true,
    ),
    ("Gross Salary", r"\(d\) Total", r"\(e\) Reported", true),
    (
        "Salary from other employers",
        r"from other employer\(s\)",
        r"2\. Less",
        false,
    ),
    (
        "Exemptions under section 10",
        r"Total amount of exemption claimed under section 10",
        r"Total amount of salary received",
        true,
    ),
    (
        "Standard deduction under section 16(ia)",
        r"section 16\(ia\)",
        r"\n",
        true,
    ),
    ("Entertainment allowance", r"section 16\(ii\)", r"\n", false),
    (
        "Tax on employment under section 16(iii)",
        r"section 16\(iii\)",
        r"\n",
        true,
    ),
    (
        "Income chargeable under the head Salaries",
        r"chargeable under the head .Salaries.",
        r"7\. Add",
        true,
    ),
    (
        "House property",
        r"from house property reported by",
        r"\(b\) Income under",
        false,
    ),
    (
        "Other sources",
        r"Other Sources offered for TDS",
        r"\n",
        false,
    ),
    (
        "Total taxable income",
        r"12\. Total taxable income",
        r"\n",
        true,
    ),
];

/// The tax deducted from Part A's total line (paid, deducted, deposited).
fn part_a_tds(text: &str, warnings: &mut Vec<String>) -> Result<f64, String> {
    static PART_A_TOTAL: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"Total \(Rs\.\)\s+([\d,.]+)\s+([\d,.]+)\s+([\d,.]+)"));
    let Some(m) = PART_A_TOTAL.captures(text) else {
        warnings.push("Could not parse 'Total amount of tax deducted' from Form 16".into());
        return Ok(0.0);
    };
    let tds = float_or_error(&m[2].replace(',', ""))?;
    if m[2] != m[3] {
        warnings.push(
            "Form 16 shows less tax deposited than deducted — check Form 26AS before claiming it"
                .into(),
        );
    }
    Ok(tds)
}

/// The figures of the government layout, warnings in the order Python adds them.
fn parse_traces(
    text: &str,
    f: &mut Form16SummaryIn,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    static EMPLOYER: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"Name and address of the Employer/[^\n]*\n([^\n]+)"));
    static OPTED: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)opting out of taxation u/s 115BAC\(1A\)\?\s*(Yes|No)"));
    let mut figures = [0.0; TRACES_FIGURES.len()];
    for (value, (label, start, stop, required)) in figures.iter_mut().zip(TRACES_FIGURES) {
        if let Some(found) = between(text, start, stop)? {
            *value = found[0];
        } else if required {
            warnings.push(format!("Could not parse '{label}' from Form 16"));
        }
    }
    let [
        salary,
        perquisites,
        profits,
        gross,
        others,
        exempt,
        standard,
        entertainment,
        professional,
        head,
        house,
        other,
        taxable,
    ] = figures;

    // The form states its own arithmetic: a misread figure breaks it.
    if (salary + perquisites + profits - gross).abs() > 1.0 {
        warnings.push(
            "Form 16 salary parts 17(1) + 17(2) + 17(3) do not add up to Gross Salary — check them"
                .into(),
        );
    }
    if (gross - exempt - standard - entertainment - professional + others - head).abs() > 1.0 {
        warnings.push(
            "Form 16 figures do not add up to 'Income chargeable under Salaries' — check them"
                .into(),
        );
    }
    if others != 0.0 {
        warnings.push(format!(
            "Form 16 includes Rs {} from other employer(s) — attach their Form 16 too",
            thousands(others)
        ));
    }
    if entertainment != 0.0 {
        warnings.push("Form 16 has an entertainment allowance deduction, which is not supported — add it by hand".into());
    }
    if house != 0.0 || other != 0.0 {
        warnings.push("Form 16 includes other income you reported to the employer — enter it under other income".into());
    }
    f.tds = part_a_tds(text, warnings)?;
    f.employer_name = EMPLOYER
        .captures(text)
        .map_or_else(String::new, |m| pytext::strip(&m[1]).to_owned());
    f.employer_address = String::new();
    // Both names share one line here, so they cannot be told apart.
    f.employee_name = String::new();
    f.gross_salary = gross;
    f.perquisites = perquisites;
    f.profits_in_lieu = profits;
    f.basic_salary = basic_pay(text, salary)?;
    f.exemptions_10 = exempt;
    f.standard_deduction = standard;
    f.professional_tax = professional;
    f.total_taxable_income = taxable;
    f.chapter_via = traces_chapter_via(text, warnings)?;
    f.opted_out_115bac = OPTED
        .captures(text)
        .is_some_and(|m| pytext::lower(&m[1]) == "yes");
    Ok(())
}

/// Words a salary component may be named with and still be basic pay or dearness allowance.
const BASIC_WORDS: [&str; 12] = [
    "ann",
    "annual",
    "basic",
    "pay",
    "salary",
    "da",
    "dearness",
    "allowance",
    "arrear",
    "arrears",
    "of",
    "and",
];

/// Basic pay with dearness allowance, from the annexure some employers add that lists the
/// parts of the salary under 17(1). `None` unless its parts reach the salary on the form.
///
/// # Errors
/// Python's message where a figure is not a number.
pub fn basic_pay(text: &str, salary_17_1: f64) -> Result<Option<f64>, String> {
    static ANNEXURE: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"(?ism)Annexure to Form No\.? ?16\b.*?Sec(?:tion)? ?17\(1\)[^\n]*\n(.*?)^Total\s+([\d,]+\.\d{2})",
        )
    });
    static ROW: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?m)^(.+?)\s+([\d,]+\.\d{2})\s*$"));
    static WORD: LazyLock<Regex> = LazyLock::new(|| py_regex("[a-z]+"));
    let Some(m) = ANNEXURE.captures(text) else {
        return Ok(None);
    };
    let mut rows = Vec::new();
    for row in ROW.captures_iter(&m[1]) {
        rows.push((row[1].to_owned(), float_or_error(&row[2].replace(',', ""))?));
    }
    let total = float_or_error(&m[2].replace(',', ""))?;
    if (total - salary_17_1).abs() > 1.0 || (py_sum(rows.iter().map(|r| r.1)) - total).abs() > 1.0 {
        return Ok(None);
    }
    let (mut basic, mut found) = (0.0, false);
    for (name, value) in rows {
        let lower = pytext::lower(&name);
        let words: Vec<&str> = WORD.find_iter(&lower).map(|w| w.as_str()).collect();
        let all_basic = words.iter().all(|w| BASIC_WORDS.contains(w));
        let names_basic = words
            .iter()
            .any(|w| matches!(*w, "basic" | "da" | "dearness"));
        if all_basic && names_basic {
            basic += value;
            found = found || words.contains(&"basic");
        }
    }
    Ok(found.then_some(basic))
}

/// `"Name, address"` split at the first comma.
fn split_name_address(blob: Option<&str>) -> (String, String) {
    let Some(blob) = blob else {
        return (String::new(), String::new());
    };
    match blob.split_once(',') {
        Some((name, address)) => (
            pytext::strip(name).to_owned(),
            pytext::strip(address).to_owned(),
        ),
        None => (pytext::strip(blob).to_owned(), String::new()),
    }
}

/// Reads a Form 16's text.
///
/// # Errors
/// Python's message where a printed date or figure cannot be read; a label that is missing
/// is a warning instead.
pub fn parse_form16_text(text: &str) -> Result<Form16SummaryIn, String> {
    static TRACES_MARK: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)provisions contained in section 17\(1\)"));
    let mut warnings = Vec::new();
    let (employer_name, employer_address) =
        split_name_address(find_line(text, &EMPLOYER_NAME_LABELS).as_deref());
    let (employee_name, _) = split_name_address(find_line(text, &EMPLOYEE_NAME_LABELS).as_deref());
    let employer_tan = find_code(text, &EMPLOYER_TAN_LABELS, TAN);
    let employee_pan = find_code(text, &EMPLOYEE_PAN_LABELS, PAN);
    let (period_from, period_to) = find_period(text)?;
    let mut f = Form16SummaryIn {
        employer_name,
        employer_address,
        employer_tan: employer_tan.clone().unwrap_or_default(),
        employee_pan: employee_pan.clone().unwrap_or_default(),
        employee_name,
        period_from,
        period_to,
        ..Form16SummaryIn::default()
    };
    if TRACES_MARK.is_match(text) {
        for (value, label) in [
            (&employer_tan, "TAN of the Deductor"),
            (&employee_pan, "PAN of the Employee"),
        ] {
            if value.is_none() {
                warnings.push(format!("Could not parse '{label}' from Form 16"));
            }
        }
        parse_traces(text, &mut f, &mut warnings)?;
        f.warnings = warnings;
        return Ok(f);
    }
    let mut found = Vec::with_capacity(MONEY_FIELDS.len());
    for (field, labels) in MONEY_FIELDS {
        let amount = find_amount(text, labels)?;
        *field.field(&mut f) = amount.unwrap_or(0.0);
        found.push((field, amount));
    }
    let resolved = |field: Money| {
        found
            .iter()
            .any(|(f, a)| *f == field && a.is_some_and(|a| a != 0.0))
    };
    let required = [
        (employer_tan.is_some(), EMPLOYER_TAN_LABELS[0]),
        (employee_pan.is_some(), EMPLOYEE_PAN_LABELS[0]),
        (resolved(Money::Gross), GROSS[0]),
        (resolved(Money::Standard), STANDARD[0]),
        (resolved(Money::Tds), TDS[0]),
    ];
    for (ok, label) in required {
        if !ok {
            warnings.push(format!("Could not parse '{label}' from Form 16"));
        }
    }
    f.warnings = warnings;
    Ok(f)
}
