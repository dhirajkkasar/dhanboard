//! Contract notes: what a broker emails for each trading day
//! (`app/importers/contract_note_importer.py`). One reader per broker over a shared core;
//! Zerodha's is the only one so far.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use dhan_domain::{AssetType, TxnType, py_max, py_round};
use dhan_pdf::{Page, Pdf};
use dhan_pytext::{self as pytext, float_or_error, py_regex, strptime};
use indexmap::IndexMap;
use jiff::civil::Date;
use regex::Regex;

use crate::cdsl::clean;
use crate::importer::{ImportOptions, Importer};
use crate::result::{Format, ImportResult, ParsedTransaction, Source};
use crate::trades::{asset_type_of, trade_ids};
use crate::zerodha::civil;

/// Rupees per unit: rates are printed with two decimals, averages with four.
const VALUE_TOLERANCE: f64 = 0.01;

/// One trade on the note.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteTrade {
    pub number: String,
    pub symbol: String,
    /// Empty when it is not a share, ETF or bond.
    pub isin: String,
    /// `BUY` or `SELL`.
    pub side: &'static str,
    pub units: f64,
    /// After brokerage.
    pub rate: f64,
    pub brokerage: f64,
    pub remarks: String,
}

/// What the note says was bought or sold of one security, all trades together.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteTotal {
    pub isin: String,
    pub side: &'static str,
    pub units: f64,
    pub value: f64,
}

/// Everything a note prints that is read.
#[derive(Clone, Debug, PartialEq)]
pub struct ContractNote {
    pub day: Date,
    pub trades: Vec<NoteTrade>,
    pub totals: Vec<NoteTotal>,
}

/// The note is not in the layout known, or a value on it is not a date or a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the layout of this contract note was not recognised")]
pub struct UnknownLayout;

/// A broker's layout. Its source is shared with its tradebook, so that both give a trade the
/// same ID.
pub trait NoteLayout {
    fn source(&self) -> Source;

    /// Everything printed.
    ///
    /// # Errors
    /// When the layout is not the one known, or a value is not a date or a number.
    fn read(&self, pages: &[Page]) -> Result<ContractNote, UnknownLayout>;
}

/// `_number`: commas and a minus sign of either kind, brackets for a negative, empty as 0.
fn number(text: &str) -> Result<f64, UnknownLayout> {
    let mut t = pytext::strip(text)
        .replace(',', "")
        .replace('\u{2212}', "-");
    if t.starts_with('(') {
        t = format!("-{}", t.trim_matches(['(', ')']));
    }
    if t.is_empty() {
        return Ok(0.0);
    }
    float_or_error(&t).map_err(|_| UnknownLayout)
}

/// Zerodha's contract note.
#[derive(Clone, Copy, Debug, Default)]
pub struct ZerodhaNote;

impl ZerodhaNote {
    fn totals(row: &[String]) -> Result<[NoteTotal; 2], UnknownLayout> {
        let cell = |i: usize| row.get(i).map(String::as_str).ok_or(UnknownLayout);
        Ok([
            NoteTotal {
                isin: cell(0)?.to_owned(),
                side: "BUY",
                units: number(cell(2)?)?,
                value: number(cell(6)?)?,
            },
            NoteTotal {
                isin: cell(0)?.to_owned(),
                side: "SELL",
                units: number(cell(7)?)?,
                value: number(cell(11)?)?,
            },
        ])
    }

    fn trade(row: &IndexMap<&str, &str>) -> Result<NoteTrade, UnknownLayout> {
        static SECURITY: LazyLock<Regex> =
            LazyLock::new(|| py_regex(r"\A(.+)-[A-Z0-9]+/(IN[A-Z0-9]{10})\z"));
        static NUMBER: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\A\d+\z"));
        let cell = |name: &str| {
            row.iter()
                .find(|(column, _)| column.starts_with(name))
                .map(|(_, value)| *value)
                .ok_or(UnknownLayout)
        };
        let described = cell("Security / Contract")?.replace(' ', "");
        let security = SECURITY.captures(&described);
        let number_cell = cell("Trade No.")?;
        if !NUMBER.is_match(number_cell) {
            return Err(UnknownLayout);
        }
        let side = match cell("Buy(B)")? {
            "B" => "BUY",
            "S" => "SELL",
            _ => return Err(UnknownLayout),
        };
        Ok(NoteTrade {
            number: number_cell.to_owned(),
            symbol: security
                .as_ref()
                .map_or_else(|| described.clone(), |m| m[1].to_owned()),
            isin: security
                .as_ref()
                .map_or_else(String::new, |m| m[2].to_owned()),
            side,
            units: number(cell("Quantity")?)?,
            rate: number(cell("Net Rate")?)?,
            brokerage: number(cell("Brokerage")?)?,
            remarks: cell("Remarks")?.to_owned(),
        })
    }
}

impl NoteLayout for ZerodhaNote {
    fn source(&self) -> Source {
        Source::Zerodha
    }

    fn read(&self, pages: &[Page]) -> Result<ContractNote, UnknownLayout> {
        static DAY: LazyLock<Regex> =
            LazyLock::new(|| py_regex(r"Trade Date:\s*(\d\d/\d\d/\d{4})"));
        static ISIN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\AIN[A-Z0-9]{10}\z"));
        let text = pages
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let m = DAY.captures(&text).ok_or(UnknownLayout)?;
        let t = strptime(&m[1], "%d/%m/%Y").map_err(|_| UnknownLayout)?;
        let day = civil(t.year, t.month, t.day).ok_or(UnknownLayout)?;
        let (mut trades, mut totals, mut columns): (
            Vec<NoteTrade>,
            Vec<NoteTotal>,
            Option<Vec<String>>,
        ) = (Vec::new(), Vec::new(), None);
        for page in pages {
            for table in &page.tables {
                let mut rows: Vec<Vec<String>> = table
                    .iter()
                    .map(|r| r.iter().map(|c| clean(c.as_deref())).collect())
                    .collect();
                let first = rows.first().ok_or(UnknownLayout)?;
                if first.iter().any(|c| c == "Trade No.") {
                    columns = Some(rows.remove(0));
                } else if rows.len() > 1 && rows[1].first().ok_or(UnknownLayout)? == "ISIN" {
                    for row in &rows[2..] {
                        if ISIN.is_match(row.first().ok_or(UnknownLayout)?) {
                            totals.extend(Self::totals(row)?);
                        }
                    }
                    continue;
                } else if columns.as_ref().is_none_or(|c| first.len() != c.len()) {
                    // The list may go on over the page without a heading.
                    continue;
                }
                let names = columns.as_ref().ok_or(UnknownLayout)?;
                for row in rows.iter().filter(|r| r.iter().any(|c| !c.is_empty())) {
                    // `dict(zip(columns, row))`: a repeated column keeps its first place
                    // and its last value.
                    let mut cells: IndexMap<&str, &str> = IndexMap::new();
                    for (name, value) in names.iter().zip(row) {
                        cells.insert(name, value);
                    }
                    trades.push(Self::trade(&cells)?);
                }
            }
        }
        Ok(ContractNote {
            day,
            trades,
            totals,
        })
    }
}

/// What the note leaves in doubt (`_doubts`), each said once.
fn doubts(note: &ContractNote) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for t in &note.trades {
        if t.isin.is_empty() {
            found.push(format!(
                "{} is not a trade in shares, ETFs or bonds, such as a future or option. It is \
                 left out.",
                t.symbol
            ));
        }
        if t.brokerage != 0.0 {
            found.push(format!(
                "{}: the note charges brokerage, so the printed rate may differ from the \
                 tradebook's price.",
                t.symbol
            ));
        }
        if !t.remarks.is_empty() {
            let remark: String = t.remarks.chars().take(60).collect();
            found.push(format!(
                "{}: the note has a remark on this trade: {remark}",
                t.symbol
            ));
        }
    }
    let mut units: HashMap<(&str, &str), f64> = HashMap::new();
    let mut value: HashMap<(&str, &str), f64> = HashMap::new();
    let mut names: IndexMap<&str, &str> = IndexMap::new();
    for t in note.trades.iter().filter(|t| !t.isin.is_empty()) {
        names.insert(&t.isin, &t.symbol);
        *units.entry((&t.isin, t.side)).or_insert(0.0) += t.units;
        *value.entry((&t.isin, t.side)).or_insert(0.0) += t.units * t.rate;
    }
    let mut printed: HashMap<(&str, &str), &NoteTotal> = HashMap::new();
    for p in note.totals.iter().filter(|p| p.units != 0.0) {
        printed.insert((&p.isin, p.side), p);
    }
    let keys: BTreeSet<(&str, &str)> = units.keys().chain(printed.keys()).copied().collect();
    for key in keys {
        let (u, v) = (
            units.get(&key).copied().unwrap_or(0.0),
            value.get(&key).copied().unwrap_or(0.0),
        );
        let off = printed.get(&key).is_none_or(|p| {
            (p.units - u).abs() > 1e-6
                || (p.value - v).abs() > py_max(1.0, VALUE_TOLERANCE * p.units)
        });
        if off {
            found.push(format!(
                "{}: the trades do not add up to the note's own total, so one may be missing.",
                names.get(key.0).copied().unwrap_or(key.0)
            ));
        }
    }
    for (isin, name) in &names {
        let held = |side| units.get(&(*isin, side)).copied().unwrap_or(0.0) != 0.0;
        if held("BUY") && held("SELL") {
            found.push(format!(
                "{name} was bought and sold on the same day. Intraday trades are business \
                 income, not capital gains."
            ));
        }
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|f| seen.insert(f.clone()));
    found
}

/// Reads a broker's contract notes.
#[derive(Clone, Copy, Debug, Default)]
pub struct ContractNoteImporter<L> {
    layout: L,
}

impl ContractNoteImporter<ZerodhaNote> {
    pub fn make_zerodha(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(ContractNoteImporter {
            layout: ZerodhaNote,
        })
    }
}

impl<L: NoteLayout> ContractNoteImporter<L> {
    pub fn new(layout: L) -> ContractNoteImporter<L> {
        ContractNoteImporter { layout }
    }

    /// Reads a note's pages, as pdfplumber extracts them (`None` for a file that does not
    /// open, which Python treats as an unknown layout).
    pub fn parse_pages(&self, pages: Option<&[Page]>) -> ImportResult {
        let source = self.layout.source();
        let mut result = ImportResult::new(source);
        let note = pages
            .and_then(|p| self.layout.read(p).ok())
            .filter(|n| !n.trades.is_empty());
        let Some(note) = note else {
            result
                .errors
                .push("The layout of this contract note was not recognised.".into());
            return result;
        };
        result.transactions = note
            .trades
            .iter()
            .filter(|t| !t.isin.is_empty())
            .map(|t| transaction(source, note.day, t))
            .collect();
        result.warnings = doubts(&note);
        result
    }
}

fn transaction(source: Source, day: Date, t: &NoteTrade) -> ParsedTransaction {
    let (txn_id, former) = trade_ids(source.as_str(), &t.number, day, t.side);
    let amount = py_round(t.units * t.rate, 2);
    let side = if t.side == "BUY" {
        TxnType::Buy
    } else {
        TxnType::Sell
    };
    let mut txn = ParsedTransaction::new(
        source,
        asset_type_of(&t.symbol),
        &t.symbol,
        &t.isin,
        side,
        day,
    );
    txn.isin = Some(t.isin.clone());
    txn.units = Some(t.units);
    txn.price_per_unit = Some(t.rate);
    txn.amount_inr = if side == TxnType::Buy {
        -amount
    } else {
        amount
    };
    txn.txn_id = txn_id;
    txn.former_txn_id = Some(former);
    txn
}

impl<L: NoteLayout> Importer for ContractNoteImporter<L> {
    fn source(&self) -> Source {
        self.layout.source()
    }

    fn asset_type(&self) -> AssetType {
        AssetType::StockIn
    }

    fn format(&self) -> Format {
        Format::Pdf
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let pages = Pdf::open_for_tables(file, None).ok().map(|pdf| pdf.pages());
        self.parse_pages(pages.as_deref())
    }
}
