//! NPS transaction statements as PDF, both tiers in one file
//! (`app/importers/nps_pdf_importer.py`). Until August 2026 the schemes stood side by side
//! in one table; since then each has its own. Either is turned into the rows of the CSV
//! statement, which the CSV reader reads.

use std::collections::HashMap;
use std::sync::LazyLock;

use dhan_domain::AssetType;
use dhan_pdf::{Page, Pdf};
use dhan_pytext::{self as pytext, py_regex};
use indexmap::IndexMap;
use regex::Regex;

use crate::cdsl::{LOCKED_STATEMENT, clean, stopped};
use crate::importer::{ImportOptions, Importer};
use crate::nps::{Row, UnitTotals, amount, read_scheme};
use crate::result::{Format, ImportResult, Source};
use crate::text::clip;

const UNIT_TOLERANCE: f64 = 0.001;

/// The most schemes side by side in one table: real statements have two to six. Each row is
/// copied once per scheme, so a crafted table with hundreds would take gigabytes. Python
/// set no limit.
const MAX_SCHEMES: usize = 16;

/// Whether a cell names a scheme: `SCHEME ... TIER`, any case.
fn is_scheme(cell: &str) -> bool {
    static SCHEME: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?i)\bSCHEME\b.*\bTIER\b"));
    SCHEME.is_match(&pytext::py_word_view(cell))
}

/// `dd-Mon-yy` or `dd-Mon-yyyy`, the whole cell.
fn is_date(cell: &str) -> bool {
    static DATE: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\A\d{2}-[A-Za-z]{3}-\d{2,4}\z"));
    DATE.is_match(cell)
}

/// The CSV has no comma in "March,2025" and "Q4, 2024-2025" (`_words`).
fn words(description: &str) -> String {
    static MONTH_YEAR: LazyLock<Regex> = LazyLock::new(|| py_regex(r"([A-Za-z]),(\d{4})\b"));
    static QUARTER: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\b(Q\d), "));
    let joined = pytext::py_sub_words_expand(&MONTH_YEAR, description, "${1}${2}");
    pytext::py_sub_words_expand(&QUARTER, &joined, "${1} ")
}

/// What the tables hold (`_Statement`).
#[derive(Debug, Default)]
struct Statement {
    /// Scheme to its rows, as in the CSV, in the order first seen.
    blocks: IndexMap<String, Vec<Row>>,
    /// Scheme to the units the summary shows, in the order first seen.
    held: IndexMap<String, String>,
    /// Side by side: each scheme and its first column.
    columns: Vec<(String, usize)>,
    /// One by one: the scheme being read.
    scheme: Option<String>,
    width: usize,
}

/// Python's message where it stopped on a row of the wrong shape.
const BAD_ROW: &str = "a table row is not of the shape expected";

impl Statement {
    fn add(&mut self, table: &[Vec<Option<String>>]) -> Result<(), String> {
        let rows: Vec<Vec<String>> = table
            .iter()
            .map(|r| r.iter().map(|c| clean(c.as_deref())).collect())
            .collect();
        let first = rows.first().ok_or(BAD_ROW)?;
        let head = first.first().ok_or(BAD_ROW)?;
        let starts = |a: &str, b: &str| first.len() >= 2 && first[0] == a && first[1] == b;
        if head == "Particulars" {
            self.summary(&rows)?;
        } else if starts("Date", "Particulars") && first.iter().any(|c| is_scheme(c)) {
            self.scheme = None;
            self.columns = first
                .iter()
                .enumerate()
                .filter(|(_, c)| is_scheme(c))
                .map(|(i, c)| (clip(c).to_owned(), i))
                .collect();
            if self.columns.len() > MAX_SCHEMES {
                return Err(format!("more than {MAX_SCHEMES} schemes side by side"));
            }
            self.width = first.len();
            self.side_by_side(&rows[1..])?;
        } else if is_scheme(head)
            && rows
                .get(1)
                .is_some_and(|r| r.len() >= 2 && r[0] == "Date" && r[1] == "Description")
        {
            self.columns.clear();
            self.scheme = Some(clip(head).to_owned());
            self.width = first.len();
            self.one_by_one(&rows[2..])?;
        } else if first.len() == self.width && (is_date(head) || head.is_empty()) {
            // The rest of a table from the page before, which has no heading of its own.
            if self.scheme.is_some() {
                self.one_by_one(&rows)?;
            } else {
                self.side_by_side(&rows)?;
            }
        } else {
            self.columns.clear();
            self.scheme = None;
            self.width = 0;
        }
        Ok(())
    }

    fn summary(&mut self, rows: &[Vec<String>]) -> Result<(), String> {
        let head = &rows[0];
        for r in &rows[1..] {
            let first = r.first().ok_or(BAD_ROW)?;
            if first == "Total Units" {
                for (i, name) in head.iter().enumerate() {
                    if is_scheme(name) {
                        let units = r.get(i).ok_or(BAD_ROW)?;
                        self.held
                            .insert(clip(name).to_owned(), clip(units).to_owned());
                    }
                }
            } else if is_scheme(first) && r.len() > 2 {
                self.held
                    .insert(clip(first).to_owned(), clip(&r[2]).to_owned());
            }
        }
        Ok(())
    }

    fn one_by_one(&mut self, rows: &[Vec<String>]) -> Result<(), String> {
        let scheme = self.scheme.clone().unwrap_or_default();
        for r in rows {
            let [day, words, amount, nav, units] = r.as_slice() else {
                return Err(BAD_ROW.into());
            };
            if is_date(day) {
                self.add_row(&scheme, day, words, amount, units, nav);
            }
        }
        Ok(())
    }

    fn side_by_side(&mut self, rows: &[Vec<String>]) -> Result<(), String> {
        static FIGURE: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\A[\d,.]+\z"));
        let columns = self.columns.clone();
        for r in rows {
            let first = r.first().ok_or(BAD_ROW)?;
            for (scheme, i) in &columns {
                if is_date(first) {
                    let cell = |at: usize| r.get(at).ok_or(BAD_ROW);
                    let (words, amount, units) = (cell(1)?, cell(*i)?, cell(i + 1)?);
                    self.add_row(scheme, first, words, amount, units, "");
                } else if first.is_empty() && self.blocks.get(scheme).is_some_and(|b| !b.is_empty())
                {
                    let nav = r.get(*i).ok_or(BAD_ROW)?;
                    if FIGURE.is_match(nav) {
                        // Printed below the amount.
                        if let Some(last) = self.blocks.get_mut(scheme).and_then(|b| b.last_mut()) {
                            clip(nav).clone_into(&mut last.nav);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn add_row(
        &mut self,
        scheme: &str,
        day: &str,
        said: &str,
        amount: &str,
        units: &str,
        nav: &str,
    ) {
        // Cells are kept to a length real statements never reach, as each is copied.
        let row = Row {
            date: clip(day).to_owned(),
            description: words(clip(said)),
            amount: clip(amount).to_owned(),
            nav: clip(nav).to_owned(),
            units: clip(units).to_owned(),
        };
        if let Some(rows) = self.blocks.get_mut(scheme) {
            rows.push(row);
        } else {
            self.blocks.insert(scheme.to_owned(), vec![row]);
        }
    }
}

/// Reads an NPS statement PDF.
#[derive(Clone, Copy, Debug, Default)]
pub struct NpsPdfImporter;

impl NpsPdfImporter {
    pub fn make(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(NpsPdfImporter)
    }
}

impl Importer for NpsPdfImporter {
    fn source(&self) -> Source {
        Source::Nps
    }

    fn asset_type(&self) -> AssetType {
        AssetType::Nps
    }

    fn format(&self) -> Format {
        Format::Pdf
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let Ok(pdf) = Pdf::open_for_tables(file, None) else {
            let mut result = ImportResult::new(Source::Nps);
            result.errors.push(LOCKED_STATEMENT.to_owned());
            return result;
        };
        parse_nps_pages(&pdf.pages())
    }
}

/// Reads an NPS statement's pages, as pdfplumber extracts them.
pub fn parse_nps_pages(pages: &[Page]) -> ImportResult {
    read(pages).unwrap_or_else(|e| stopped(Source::Nps, "NPS statement", &e))
}

fn read(pages: &[Page]) -> Result<ImportResult, String> {
    static TIER_TWO: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?i)TIER\s*-?\s*II\b"));
    let mut result = ImportResult::new(Source::Nps);
    let mut statement = Statement::default();
    for page in pages {
        for table in &page.tables {
            statement.add(table)?;
        }
    }
    if statement.blocks.is_empty() {
        result
            .errors
            .push("The layout of this NPS statement was not recognised.".into());
        return Ok(result);
    }
    let mut totals = UnitTotals::default();
    for (scheme, rows) in &statement.blocks {
        let tier = if TIER_TWO.is_match(&pytext::py_word_view(scheme)) {
            "II"
        } else {
            "I"
        };
        read_scheme(scheme, rows, tier, &mut result, &mut totals);
    }
    let closing: HashMap<&str, f64> = result
        .closing_units
        .iter()
        .map(|c| (c.name.as_str(), c.units))
        .collect();
    let mut warnings = Vec::new();
    for (scheme, units) in &statement.held {
        let printed = amount(units).unwrap_or(0.0);
        let read = closing.get(scheme.as_str()).copied().unwrap_or(0.0);
        if (printed - read).abs() > UNIT_TOLERANCE {
            warnings.push(format!(
                "{scheme}: the summary shows {units} units, but its transactions do not end there."
            ));
        }
    }
    result.warnings.extend(warnings);
    Ok(result)
}
