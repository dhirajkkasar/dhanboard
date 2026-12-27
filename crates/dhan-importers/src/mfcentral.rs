//! MF Central consolidated account statements (`app/importers/mfcentral_importer.py`):
//! monthly with transactions, half-yearly with holdings only. They cover the funds of both
//! registrars, so also those bought through MFU, and are read by the CDSL statement's rules.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use dhan_domain::AssetType;
use dhan_pdf::{Page, Pdf};
use dhan_pytext::{self as pytext, py_regex, py_repr, strptime};
use dhan_rules::SchemeList;
use jiff::civil::Date;
use regex::Regex;

use crate::cdsl::{
    Flavor, LOCKED_STATEMENT, Section, Tables, check_totals, clean, number, read_funds, stopped,
};
use crate::importer::{ImportOptions, Importer};
use crate::result::{Format, ImportResult, Source};
use crate::zerodha::civil;

/// The start of every MF Central row's ID.
pub const MFC_ID_PREFIX: &str = "mfc_v1_";

/// Purchases, instalments and reinvested dividends, any case (`_ACCEPTED`).
fn accepted(words: &str) -> bool {
    static KIND: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)^(SYS\w*\s+|SYSTEMATIC\s+)?(PURCHASE|INVESTMENT|SIP)\b"));
    static NOT: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?i)REVERS|REJECT|SEGREGAT|BONUS"));
    static REINVEST: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)^(GROSS\s+)?(IDCW|DIVIDEND)\s+REINVEST"));
    KIND.find(&pytext::py_word_view(words))
        .is_some_and(|m| !NOT.is_match(&words[m.end()..]))
        || REINVEST.is_match(words)
}

/// `09-Oct-2026`, as `datetime.strptime(text, "%d-%b-%Y")`.
fn date(text: &str) -> Result<Date, String> {
    let t = strptime(text, "%d-%b-%Y")?;
    civil(t.year, t.month, t.day).ok_or_else(|| format!("no such day: {}", py_repr(text)))
}

const MF_CENTRAL: Flavor = Flavor {
    source: Source::MfCentral,
    label: "MF Central statement",
    id_prefix: MFC_ID_PREFIX,
    accepted,
    date,
};

/// Reads an MF Central consolidated account statement.
#[derive(Clone, Copy, Debug, Default)]
pub struct MfCentralImporter;

impl MfCentralImporter {
    pub fn make(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(MfCentralImporter)
    }
}

impl Importer for MfCentralImporter {
    fn source(&self) -> Source {
        Source::MfCentral
    }

    fn asset_type(&self) -> AssetType {
        AssetType::Mf
    }

    fn format(&self) -> Format {
        Format::Pdf
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let Ok(pdf) = Pdf::open_for_tables(file, None) else {
            let mut result = ImportResult::new(Source::MfCentral);
            result.errors.push(LOCKED_STATEMENT.to_owned());
            return result;
        };
        parse_mfcentral_pages(&pdf.pages())
    }
}

/// Reads an MF Central statement's pages, as pdfplumber extracts them.
pub fn parse_mfcentral_pages(pages: &[Page]) -> ImportResult {
    read(pages).unwrap_or_else(|e| stopped(Source::MfCentral, MF_CENTRAL.label, &e))
}

fn read(pages: &[Page]) -> Result<ImportResult, String> {
    static PERIOD: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(r"during the period (\d{2}-[A-Za-z]{3}-\d{4}) to (\d{2}-[A-Za-z]{3}-\d{4})")
    });
    static HEADING: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?m)^(.*?)\s*ISIN\s*:\s*(IN[A-Z0-9]{10})"));
    static PAN: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"Primary Holder\s+.*?\b([A-Z]{5}\d{4}[A-Z])\b"));
    let mut result = ImportResult::new(Source::MfCentral);
    let mut tables = Tables::default();
    let mut total = None;
    for page in pages {
        for table in &page.tables {
            total = add(&mut tables, table, total)?;
        }
    }
    let text = pages
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let Some(period) = PERIOD
        .captures(&text)
        .filter(|_| !(tables.funds.is_empty() && tables.sections.is_empty()))
    else {
        result
            .errors
            .push("The layout of this MF Central statement was not recognised.".into());
        return Ok(result);
    };
    let start = date(&period[1])?;
    let end = date(&period[2])?;
    result.statement_start = Some(start);
    let headings: Vec<(String, String)> = HEADING
        .captures_iter(&text)
        .map(|m| (m[1].to_owned(), m[2].to_owned()))
        .collect();
    if headings.len() != tables.sections.len() {
        result.warnings.push(
            "Some funds' transactions could not be told apart, so some may be missing.".into(),
        );
        return Ok(result);
    }
    for (section, (_, isin)) in tables.sections.iter_mut().zip(&headings) {
        section.isin.clone_from(isin);
    }
    let pans: BTreeSet<String> = PAN
        .captures_iter(&pytext::py_word_view(&text))
        .map(|m| m[1].to_owned())
        .collect();
    if pans.len() > 1 {
        result.warnings.push(
            "The statement covers more than one PAN, so whose funds these are is not certain."
                .into(),
        );
    }
    tables.fund_total = total;
    check_totals(&tables, &mut result);
    let names: HashMap<&str, &str> = headings
        .iter()
        .map(|(name, isin)| (isin.as_str(), name.as_str()))
        .collect();
    for r in &mut tables.funds {
        let named = names
            .get(r[1].as_str())
            .filter(|n| !n.is_empty())
            .map(|n| (*n).to_owned())
            .or_else(|| {
                SchemeList::bundled()
                    .get(&r[1])
                    .map(|s| s.name.clone())
                    .filter(|n| !n.is_empty())
            });
        if let Some(name) = named {
            r[0] = name;
        }
    }
    read_funds(
        &MF_CENTRAL,
        &tables,
        end,
        pans.first().map(String::as_str),
        &mut result,
    )?;
    Ok(result)
}

/// Holdings are one cell per fund, or a column each; transactions a table of six columns,
/// its fund named above it (`_add`).
fn add(
    tables: &mut Tables,
    table: &[Vec<Option<String>>],
    mut total: Option<f64>,
) -> Result<Option<f64>, String> {
    static HOLDING: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"^(\S+)\s+(IN[A-Z0-9]{10})\s*(.*?)\s*(-?[\d,]+\.\d{3})\s+([\d,]+\.\d{4})\s+([\d,]+\.\d{2})\s+(.*)$",
        )
    });
    static ISIN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\AIN[A-Z0-9]{10}\z"));
    static VALUE: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"^Portfolio Value\s+([\d,]+\.\d{2})$"));
    static MONEY: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\A[\d,]+\.\d{2}\z"));
    static DAY: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\A\d{2}-[A-Za-z]{3}-\d{4}\z"));
    for row in table {
        let r: Vec<String> = row.iter().map(|c| clean(c.as_deref())).collect();
        let Some(first) = r.first() else {
            return Err("list index out of range".into());
        };
        if let Some(m) = HOLDING.captures(first) {
            let rest = m.get(7).map_or("", |g| g.as_str());
            let market = pytext::split(rest)
                .find(|t| MONEY.is_match(t))
                .unwrap_or("0");
            // The CDSL list's shape: name, ISIN, folio, units, NAV, cost, value.
            tables.funds.push(vec![
                without_arn(&m[3]),
                m[2].to_owned(),
                m[1].to_owned(),
                m[4].to_owned(),
                m[5].to_owned(),
                m[6].to_owned(),
                market.to_owned(),
            ]);
        } else if r.len() >= 7 && ISIN.is_match(&r[1]) {
            // A column each: folio, ISIN, name, units, NAV, value, cost.
            tables.funds.push(vec![
                r[2].clone(),
                r[1].clone(),
                r[0].clone(),
                r[3].clone(),
                r[4].clone(),
                r[6].clone(),
                r[5].clone(),
            ]);
        } else if let Some(m) = VALUE.captures(first) {
            total = Some(total.unwrap_or(0.0) + number(&m[1]));
        } else if r.len() == 6 && r[1] == "Opening Balance" {
            tables.sections.push(Section {
                opening: number(&r[5]),
                ..Section::default()
            });
        } else if r.len() == 6 && r[1] == "Closing Balance" && !tables.sections.is_empty() {
            if let Some(section) = tables.sections.last_mut() {
                section.closing = Some(number(&r[5]));
            }
        } else if r.len() == 6
            && DAY.is_match(&r[0])
            && let Some(section) = tables.sections.last_mut()
        {
            // No stamp duty, income or capital columns.
            let mut nine = r;
            nine.extend(["0", "0", "0"].map(str::to_owned));
            section.rows.push(nine);
        }
    }
    Ok(total)
}

/// The distributor's code taken out of a scheme name: ` ARN-...` or ` 12-34` before a
/// space or the end (`_ARN.sub("", name)`).
fn without_arn(name: &str) -> String {
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    let digits = |mut at: usize| {
        let from = at;
        while at < chars.len() && pytext::decimal(chars[at].1).is_some() {
            at += 1;
        }
        (at > from).then_some(at)
    };
    // The end of `ARN-\S+` or `\d+-\d+` from `at`, where a space or the end follows.
    let code = |at: usize| -> Option<usize> {
        let starts_arn = chars[at..].iter().map(|c| c.1).take(4).eq("ARN-".chars());
        if starts_arn {
            let mut end = at + 4;
            while end < chars.len() && !pytext::is_space(chars[end].1) {
                end += 1;
            }
            if end > at + 4 {
                return Some(end);
            }
        }
        let first = digits(at)?;
        if chars.get(first).map(|c| c.1) != Some('-') {
            return None;
        }
        let end = digits(first + 1)?;
        (end == chars.len() || pytext::is_space(chars[end].1)).then_some(end)
    };
    let mut out = String::with_capacity(name.len());
    let mut i = 0;
    while i < chars.len() {
        if pytext::is_space(chars[i].1)
            && let Some(end) = code(i + 1)
        {
            i = end;
            continue;
        }
        out.push(chars[i].1);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distributor_codes_come_out_as_python_takes_them() {
        // `_ARN.sub("", text)` in Python 3.13.
        for (text, want) in [
            ("Alpha Fund ARN-DIRECT", "Alpha Fund"),
            ("Alpha ARN-1 Fund", "Alpha Fund"),
            ("Alpha 12-34 Fund 5-6", "Alpha Fund"),
            ("Alpha 12-34x Fund", "Alpha 12-34x Fund"),
            ("Alpha ARN- Fund", "Alpha ARN- Fund"),
            ("Alpha 1-2-3 Fund", "Alpha 1-2-3 Fund"),
            ("A 1-2 3-4", "A"),
        ] {
            assert_eq!(without_arn(text), want, "{text}");
        }
    }
}
