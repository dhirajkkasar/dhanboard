//! CDSL consolidated account statements, monthly PDFs (`app/importers/cdsl_importer.py`).
//!
//! Mutual fund rows are read by the CAS rules. Demat balances are only read, for comparison:
//! the statement has no trade prices. The page text mixes two languages letter by letter, so
//! everything but the period and the PAN comes from the tables.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use dhan_domain::{AssetType, py_sum};
use dhan_pdf::{Page, Pdf};
use dhan_pytext::{self as pytext, py_float, py_g, py_regex, strptime};
use jiff::civil::Date;
use regex::Regex;

use crate::importer::{ImportOptions, Importer};
use crate::mf::{
    Scheme, UNIT_TOLERANCE, build, is_reinvestment, transaction_type, txn_id, without_code,
};
use crate::result::{DematHolding, Format, ImportResult, ParsedFundSnapshot, Source};
use crate::text::clip;
use crate::zerodha::civil;

/// The start of every CDSL row's ID.
pub const CDSL_ID_PREFIX: &str = "cdsl_v1_";

/// Python's message for a PDF that does not open.
pub const LOCKED_STATEMENT: &str = "This PDF could not be opened. If it needs a password, email \
     it to the statements mailbox, which knows the passwords, or remove the password first.";

const COLUMNS: usize = 9;

/// A table cell with its spaces run together (`_clean`).
pub(crate) fn clean(cell: Option<&str>) -> String {
    pytext::split(cell.unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A printed figure; brackets make it negative, and what is not a figure is 0 (`_number`).
pub(crate) fn number(text: &str) -> f64 {
    let body: String = text
        .chars()
        .filter(|&c| !matches!(c, '(' | ')' | ',') && !pytext::is_space(c))
        .collect();
    let value = if body.is_empty() {
        0.0
    } else {
        // Python's `except ValueError: return 0.0` comes before the sign.
        let Some(value) = py_float(&body) else {
            return 0.0;
        };
        value
    };
    if text.starts_with('(') {
        -value.abs()
    } else {
        value
    }
}

/// `dd-mm-yyyy`.
pub(crate) fn day(text: &str) -> Option<Date> {
    strptime(text, "%d-%m-%Y")
        .ok()
        .and_then(|t| civil(t.year, t.month, t.day))
}

/// `05 Oct 2026`, as Python's `{day:%d %b %Y}` prints it (an early year unpadded, as on
/// Linux).
pub(crate) fn day_text(d: Date) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS[usize::try_from(d.month() - 1).unwrap_or(0)];
    format!("{:02} {month} {}", d.day(), d.year())
}

/// The transactions of one fund in one folio.
#[derive(Clone, Debug, Default)]
pub(crate) struct Section {
    pub(crate) isin: String,
    pub(crate) opening: f64,
    pub(crate) closing: Option<f64>,
    /// Nine cells each: date, words, amount, NAV, price, units, stamp duty, income, capital.
    pub(crate) rows: Vec<Vec<String>>,
}

/// What the statement's tables hold.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tables {
    pub(crate) sections: Vec<Section>,
    /// The closing list of funds: name, ISIN, folio, units, NAV, cost, value.
    pub(crate) funds: Vec<Vec<String>>,
    pub(crate) demat: Vec<Vec<String>>,
    pub(crate) fund_total: Option<f64>,
    pub(crate) demat_total: Option<f64>,
}

impl Tables {
    /// Rows are told apart by what they hold: a table that runs on to the next page has no
    /// heading there.
    ///
    /// # Errors
    /// A row with no cells, which stopped Python.
    fn add(&mut self, table: &[Vec<Option<String>>]) -> Result<(), String> {
        static HEADING: LazyLock<Regex> =
            LazyLock::new(|| py_regex(r"^ISIN\s*:\s*(IN[A-Z0-9]{10})\b"));
        static VALUE: LazyLock<Regex> =
            LazyLock::new(|| py_regex(r"Portfolio Value\D*([\d,]+\.\d+) as on"));
        static ISIN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\AIN[A-Z0-9]{10}\z"));
        for row in table {
            let r: Vec<String> = row.iter().map(|c| clean(c.as_deref())).collect();
            let Some(first) = r.first() else {
                return Err("list index out of range".into());
            };
            if let Some(m) = HEADING.captures(&pytext::py_word_view(first)) {
                self.sections.push(Section {
                    isin: m[1].to_owned(),
                    ..Section::default()
                });
            } else if let Some(m) = VALUE.captures(first) {
                self.demat_total = Some(self.demat_total.unwrap_or(0.0) + number(&m[1]));
            } else if r.len() != COLUMNS {
            } else if ISIN.is_match(&r[0]) {
                self.demat.push(r);
            } else if ISIN.is_match(&r[1]) {
                self.funds.push(r);
            } else if r[0] == "Grand Total" {
                self.fund_total = Some(number(&r[6]));
            } else if let Some(section) = self.sections.last_mut() {
                if r[1] == "Opening Balance" {
                    section.opening = number(&r[5]);
                } else if r[1] == "Closing Balance" {
                    section.closing = Some(number(&r[5]));
                } else if day(&r[0]).is_some() {
                    section.rows.push(r);
                }
            }
        }
        Ok(())
    }
}

/// How the CDSL and MF Central statements differ in reading the same tables.
pub(crate) struct Flavor {
    pub(crate) source: Source,
    pub(crate) label: &'static str,
    pub(crate) id_prefix: &'static str,
    /// Rows of a kind seen in a real statement; others are read, but the file waits for
    /// the user.
    pub(crate) accepted: fn(&str) -> bool,
    /// A row's date.
    ///
    /// # Errors
    /// Python's `strptime` message, where it stopped Python.
    pub(crate) date: fn(&str) -> Result<Date, String>,
}

/// `^(SYS\w*\s+)?(PURCHASE|INVESTMENT|SIP)\b(?!.*(REINVEST|REVERS|REJECT|SEGREGAT|BONUS))`,
/// any case.
fn cdsl_accepted(words: &str) -> bool {
    static KIND: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)^(SYS\w*\s+)?(PURCHASE|INVESTMENT|SIP)\b"));
    static NOT: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)REINVEST|REVERS|REJECT|SEGREGAT|BONUS"));
    KIND.find(&pytext::py_word_view(words))
        .is_some_and(|m| !NOT.is_match(&words[m.end()..]))
}

fn cdsl_date(text: &str) -> Result<Date, String> {
    day(text).ok_or_else(|| "a row's date is not a date".to_owned())
}

pub(crate) const CDSL: Flavor = Flavor {
    source: Source::Cdsl,
    label: "CDSL statement",
    id_prefix: CDSL_ID_PREFIX,
    accepted: cdsl_accepted,
    date: cdsl_date,
};

/// Reads a CDSL consolidated account statement.
#[derive(Clone, Copy, Debug, Default)]
pub struct CdslImporter;

impl CdslImporter {
    pub fn make(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(CdslImporter)
    }
}

impl Importer for CdslImporter {
    fn source(&self) -> Source {
        Source::Cdsl
    }

    fn asset_type(&self) -> AssetType {
        AssetType::Mf
    }

    fn format(&self) -> Format {
        Format::Pdf
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let Ok(pdf) = Pdf::open_for_tables(file, None) else {
            let mut result = ImportResult::new(Source::Cdsl);
            result.errors.push(LOCKED_STATEMENT.to_owned());
            return result;
        };
        parse_cdsl_pages(&pdf.pages())
    }
}

/// The statement's message where Python stopped with an exception.
pub(crate) fn stopped(source: Source, label: &str, error: &str) -> ImportResult {
    let mut result = ImportResult::new(source);
    result
        .errors
        .push(format!("Could not read this {label}: {error}"));
    result
}

/// Reads a CDSL statement's pages, as pdfplumber extracts them.
pub fn parse_cdsl_pages(pages: &[Page]) -> ImportResult {
    read_cdsl(pages).unwrap_or_else(|e| stopped(Source::Cdsl, CDSL.label, &e))
}

fn read_cdsl(pages: &[Page]) -> Result<ImportResult, String> {
    static PERIOD: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(r"PERIOD FROM (\d{2}-\d{2}-\d{4})[\s\S]{0,400}?\bTO (\d{2}-\d{2}-\d{4})")
    });
    static PAN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\bPAN\s*:\s*([A-Z]{5}\d{4}[A-Z])\b"));
    let mut result = ImportResult::new(Source::Cdsl);
    let mut tables = Tables::default();
    for page in pages {
        for table in &page.tables {
            tables.add(table)?;
        }
    }
    let text = pages
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let view = pytext::py_word_view(&text);
    let period = PERIOD.captures(&view);
    let end = period.as_ref().and_then(|m| day(&m[2]));
    let Some(end) = end.filter(|_| {
        !(tables.funds.is_empty() && tables.sections.is_empty() && tables.demat.is_empty())
    }) else {
        result
            .errors
            .push("The layout of this CDSL statement was not recognised.".into());
        return Ok(result);
    };
    result.statement_start = period.as_ref().and_then(|m| day(&m[1]));
    let pans: BTreeSet<String> = PAN.captures_iter(&view).map(|m| m[1].to_owned()).collect();
    if pans.len() > 1 {
        result.warnings.push(
            "The statement covers more than one PAN, so whose funds these are is not certain."
                .into(),
        );
    }
    check_totals(&tables, &mut result);
    result.demat = tables
        .demat
        .iter()
        .map(|r| DematHolding {
            isin: r[0].clone(),
            name: r[1].clone(),
            day: end,
            units: number(&r[2]),
        })
        .collect();
    read_funds(
        &CDSL,
        &tables,
        end,
        pans.first().map(String::as_str),
        &mut result,
    )?;
    Ok(result)
}

/// Warns when the funds or the demat holdings do not add up to their printed totals.
pub(crate) fn check_totals(tables: &Tables, result: &mut ImportResult) {
    for (what, rows, column, total) in [
        ("mutual funds", &tables.funds, 6, tables.fund_total),
        ("demat holdings", &tables.demat, 8, tables.demat_total),
    ] {
        let printed = total.unwrap_or(0.0);
        let listed = py_sum(rows.iter().map(|r| number(&r[column])));
        if (!rows.is_empty() || printed != 0.0) && (listed - printed).abs() > 0.05 {
            result.warnings.push(format!(
                "The {what} do not add up to their printed total, so some may be missing."
            ));
        }
    }
}

/// Each fund's snapshot, then each section's rows (`_read_funds`).
pub(crate) fn read_funds(
    flavor: &Flavor,
    tables: &Tables,
    end: Date,
    pan: Option<&str>,
    result: &mut ImportResult,
) -> Result<(), String> {
    static CODE_SPACED: LazyLock<Regex> = LazyLock::new(|| py_regex(r"^([A-Z0-9]{2,10}) - "));
    static SPACE: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\s"));
    let pan = pan.map(str::to_owned);
    let mut names: HashMap<&str, String> = HashMap::new();
    for r in &tables.funds {
        let joined = CODE_SPACED.replace(&r[0], "${1}-");
        names.insert(&r[1], clip(without_code(&joined)).to_owned());
    }
    let snapshot = |isin: &str, name: &str, units, nav, value, cost| ParsedFundSnapshot {
        isin: isin.to_owned(),
        asset_name: name.to_owned(),
        date: end,
        closing_units: units,
        nav_price_inr: nav,
        market_value_inr: value,
        total_cost_inr: cost,
        holder_pan: pan.clone(),
    };
    for r in &tables.funds {
        result.snapshots.push(snapshot(
            &r[1],
            &names[r[1].as_str()],
            number(&r[3]),
            number(&r[4]),
            number(&r[6]),
            number(&r[5]),
        ));
    }
    let mut seen = HashMap::new();
    let mut unusual = 0;
    // The holdings not yet matched to a section, by ISIN, in the list's order.
    let mut unmatched: HashMap<&str, Vec<(String, f64)>> = HashMap::new();
    for r in &tables.funds {
        unmatched
            .entry(r[1].as_str())
            .or_default()
            .push((SPACE.replace_all(&r[2], "").into_owned(), number(&r[3])));
    }
    for section in &tables.sections {
        let name = names
            .get(section.isin.as_str())
            .cloned()
            .unwrap_or_else(|| section.isin.clone());
        let closing = section.closing.unwrap_or(0.0);
        let held = unmatched.get_mut(section.isin.as_str()).and_then(|held| {
            let at = held
                .iter()
                .position(|u| (u.1 - closing).abs() < UNIT_TOLERANCE)?;
            Some(held.remove(at))
        });
        if held.is_none() {
            if closing > UNIT_TOLERANCE {
                result.warnings.push(format!(
                    "{name}: its transactions end at {} units, which the holdings list does \
                     not show.",
                    py_g(closing)
                ));
            } else {
                // Sold completely, so no longer in the holdings list.
                result
                    .snapshots
                    .push(snapshot(&section.isin, &name, 0.0, 0.0, 0.0, 0.0));
            }
        }
        let mut scheme = Scheme::new(held.as_ref().map_or("", |h| h.0.as_str()), pan.clone());
        scheme.isin = Some(section.isin.clone());
        scheme.set_name(&name);
        read_rows(flavor, section, &scheme, &mut seen, &mut unusual, result)?;
    }
    if unusual > MAX_UNUSUAL {
        result.warnings.push(format!(
            "\u{2026} and {} more rows of a kind not seen in a {} before.",
            unusual - MAX_UNUSUAL,
            flavor.label
        ));
    }
    Ok(())
}

/// The most rows of an unusual kind named one by one; the rest are counted. Python named
/// every one.
const MAX_UNUSUAL: usize = 1000;

fn read_rows(
    flavor: &Flavor,
    section: &Section,
    scheme: &Scheme,
    seen: &mut HashMap<String, u64>,
    unusual: &mut usize,
    result: &mut ImportResult,
) -> Result<(), String> {
    static REDUCES: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(r"(?i)REDEMPTION|REDEEM|WITHDRAWAL|(SWITCH|SHIFT|TRANSFER)[\s-]*OUT")
    });
    let mut units_after = section.opening;
    for r in &section.rows {
        let [
            date,
            words,
            amount,
            _nav,
            price,
            units,
            _stamp,
            income,
            capital,
        ] = r.as_slice()
        else {
            continue;
        };
        let day = (flavor.date)(date)?;
        let (mut paid, mut moved) = (number(amount), number(units));
        if moved > 0.0 && REDUCES.is_match(words) && !is_reinvestment(words) {
            (paid, moved) = (-paid.abs(), -moved);
        }
        units_after += moved;
        if !(flavor.accepted)(words)
            || moved <= 0.0
            || paid <= 0.0
            || number(income) != 0.0
            || number(capital) != 0.0
        {
            *unusual += 1;
            if *unusual <= MAX_UNUSUAL {
                result.warnings.push(format!(
                    "{}: \"{}\" on {} is a kind of row not seen in a {} before. Check it \
                     before saving.",
                    scheme.name,
                    clip(words),
                    day_text(day),
                    flavor.label
                ));
            }
        }
        let kind = transaction_type(words, moved, paid);
        let price = Some(number(price)).filter(|p| *p != 0.0);
        for mut txn in build(scheme, flavor.source, day, kind, words, paid, moved, price)? {
            txn.txn_id = txn_id(flavor.id_prefix, &scheme.folio, &txn, seen)?;
            result.transactions.push(txn);
        }
    }
    if section
        .closing
        .is_none_or(|c| (units_after - c).abs() > UNIT_TOLERANCE)
    {
        result.warnings.push(format!(
            "{}: the rows do not add up to the closing units, so some may be missing.",
            scheme.name
        ));
    }
    Ok(())
}
