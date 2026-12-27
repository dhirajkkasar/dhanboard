//! `dhan import`: a preview of what a file adds, a question, then the save.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{ask, file_name, read_file};
use crate::cli::{FileImport, Import};
use crate::client::{Client, FilePart, Stop};
use crate::lookup;
use crate::show::{cut, pad, pad_right, py_g, thousands_2};
use crate::term::Term;

#[derive(Debug, Deserialize)]
struct Preview {
    #[serde(rename = "preview_id")]
    id: String,
    new_count: usize,
    duplicate_count: usize,
    #[serde(default)]
    transactions: Vec<Row>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    risks: Vec<String>,
    #[serde(default)]
    notes: Vec<String>,
}

impl Preview {
    /// Whether the file had nothing to import, new or old.
    fn is_empty(&self) -> bool {
        self.new_count == 0 && self.duplicate_count == 0 && self.transactions.is_empty()
    }
}

#[derive(Debug, Deserialize)]
struct Row {
    date: String,
    txn_type: String,
    asset_name: String,
    units: Option<f64>,
    amount_inr: f64,
}

#[derive(Debug, Deserialize)]
struct Committed {
    inserted: usize,
    skipped: usize,
    #[serde(default)]
    errors: Vec<String>,
    #[serde(default)]
    pruned: usize,
}

/// One file of a kind the server reads.
struct Source<'a> {
    name: &'a str,
    format: &'a str,
    content_type: &'a str,
}

/// A statement the server reads alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Statement {
    Ppf,
    Epf,
    Cas,
    Nps,
    Zerodha,
}

impl Statement {
    fn label(self) -> &'static str {
        match self {
            Statement::Ppf => "PPF",
            Statement::Epf => "EPF",
            Statement::Cas => "CAS",
            Statement::Nps => "NPS",
            Statement::Zerodha => "Zerodha",
        }
    }

    /// The file endings it comes in.
    fn kinds(self) -> &'static [&'static str] {
        match self {
            Statement::Ppf | Statement::Zerodha => &[".csv"],
            Statement::Epf | Statement::Cas => &[".pdf"],
            Statement::Nps => &[".csv", ".pdf"],
        }
    }

    /// What the server reads it as, by the file's ending.
    fn source(self, ext: &str) -> Source<'static> {
        let name = match self {
            Statement::Ppf => "ppf",
            Statement::Epf => "epf",
            Statement::Cas => "cas",
            Statement::Nps => "nps",
            Statement::Zerodha => "zerodha",
        };
        if ext == ".pdf" { pdf(name) } else { csv(name) }
    }
}

pub(super) fn run(import: Import, api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    let (kind, f) = match import {
        Import::Ppf(f) => (Statement::Ppf, f),
        Import::Epf(f) => (Statement::Epf, f),
        Import::Cas(f) => (Statement::Cas, f),
        Import::Nps(f) => (Statement::Nps, f),
        Import::Zerodha(f) => (Statement::Zerodha, f),
        Import::FidelityLots {
            open,
            closed,
            ticker,
            exchange_rates,
            whose,
            yes,
        } => {
            // As Python: the member first, then the rates.
            let member = lookup::member(api, term, &whose.pan, whose.member_name.as_deref())?;
            let rates = exchange_rates.as_deref().map(parse_rates).transpose()?;
            return fidelity(api, term, member, &open, &closed, ticker, rates, yes);
        }
        Import::Ibkr {
            file,
            exchange_rates,
            whose,
            yes,
        } => {
            // As Python: the member first, then the rates.
            let member = lookup::member(api, term, &whose.pan, whose.member_name.as_deref())?;
            let rates = exchange_rates.as_deref().map(parse_rates).transpose()?;
            return ibkr(api, term, member, &file, rates, yes);
        }
    };
    let FileImport { file, whose, yes } = f;
    let member = lookup::member(api, term, &whose.pan, whose.member_name.as_deref())?;
    statement(api, term, member, kind, &file, yes)
}

fn csv(name: &str) -> Source<'_> {
    Source {
        name,
        format: "csv",
        content_type: "text/csv",
    }
}

fn pdf(name: &str) -> Source<'_> {
    Source {
        name,
        format: "pdf",
        content_type: "application/pdf",
    }
}

/// A statement the server reads alone: preview, ask, save. NPS prices are fetched after.
pub(super) fn statement(
    api: &Client,
    term: &mut dyn Term,
    member: i64,
    kind: Statement,
    file: &Path,
    yes: bool,
) -> Result<(), Stop> {
    let bytes = read_file(file, kind.kinds())?;
    let source = kind.source(&super::extension(file));
    let preview = preview(api, &source, member, file, &bytes, None)?;
    let risks = show(term, &preview, "Preview");
    confirm(term, &risks, yes)?;
    let done = commit(api, &preview, !risks.is_empty())?;
    if kind == Statement::Nps {
        super::market::refresh_prices(api, term)?;
    }
    summary(term, kind.label(), &done);
    Ok(())
}

fn preview(
    api: &Client,
    kind: &Source<'_>,
    member: i64,
    path: &Path,
    bytes: &[u8],
    inputs: Option<&Value>,
) -> Result<Preview, Stop> {
    let member = member.to_string();
    let inputs = inputs.map(Value::to_string);
    let fields: Vec<(&str, &str)> = inputs.iter().map(|i| ("user_inputs", i.as_str())).collect();
    let name = file_name(path);
    api.upload(
        "/imports/preview",
        &[
            ("source", kind.name),
            ("format", kind.format),
            ("member_id", &member),
        ],
        &FilePart {
            name: &name,
            content_type: kind.content_type,
            bytes,
        },
        &fields,
    )
}

/// Prints what a file would add; answers its risks.
fn show(term: &mut dyn Term, p: &Preview, label: &str) -> Vec<String> {
    term.say("");
    term.say(&format!(
        "{label}: {} new, {} already there",
        p.new_count, p.duplicate_count
    ));
    for t in p.transactions.iter().take(10) {
        let units = match t.units {
            Some(u) if u != 0.0 => format!("{} units", py_g(u)),
            _ => String::new(),
        };
        term.say(&format!(
            "  {}  {} {} {}  ₹{}",
            t.date,
            pad(&t.txn_type, 12),
            pad(&cut(&t.asset_name, 45), 45),
            pad_right(&units, 18),
            thousands_2(t.amount_inr.abs())
        ));
    }
    if p.transactions.len() > 10 {
        term.say(&format!("  … and {} more", p.transactions.len() - 10));
    }
    for w in &p.warnings {
        term.say(&format!("  ⚠ {w}"));
    }
    for note in &p.notes {
        term.say(&format!("  - {note}"));
    }
    p.risks.clone()
}

/// The first question (which `--yes` answers), then each risk, which only a person can accept.
fn confirm(term: &mut dyn Term, risks: &[String], yes: bool) -> Result<(), Stop> {
    if !yes && ask(term, "Save this? [y/N] ")?.to_lowercase() != "y" {
        return Err(Stop::say("Nothing was saved."));
    }
    if !risks.is_empty() {
        term.say("");
        term.say("Risks:");
        for risk in risks {
            term.say(&format!("  ! {risk}"));
        }
        // --yes does not cover this: a script cannot judge a risk.
        if ask(term, "Type YES to save it in spite of this: ")? != "YES" {
            return Err(Stop::say("Nothing was saved."));
        }
    }
    Ok(())
}

fn commit(api: &Client, p: &Preview, accept_risks: bool) -> Result<Committed, Stop> {
    let query: &[(&str, &str)] = if accept_risks {
        &[("accept_risks", "true")]
    } else {
        &[]
    };
    api.post(
        &format!("/imports/{}/commit", encode_id(&p.id)),
        query,
        None,
    )
}

/// A preview ID goes into the path: anything but its own characters is refused.
fn encode_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect()
}

fn summary(term: &mut dyn Term, label: &str, done: &Committed) {
    let errors = if done.errors.is_empty() {
        String::new()
    } else {
        format!(", {} errors", done.errors.len())
    };
    term.say(&format!(
        "✓ {label}: {} inserted, {} skipped{errors}",
        done.inserted, done.skipped
    ));
}

/// `--exchange-rates`: a JSON object of months to positive rates.
fn parse_rates(raw: &str) -> Result<BTreeMap<String, f64>, Stop> {
    let parsed: Value = serde_json::from_str(raw)
        .map_err(|e| Stop::say(format!("Invalid --exchange-rates JSON: {e}")))?;
    let Some(map) = parsed.as_object().filter(|m| !m.is_empty()) else {
        return Err(Stop::say(
            "--exchange-rates must be a non-empty JSON object, e.g. '{\"2025-03\": 86.5}'",
        ));
    };
    let mut rates = BTreeMap::new();
    for (month, rate) in map {
        let value = rate
            .as_f64()
            .or_else(|| rate.as_str().and_then(|s| s.trim().parse().ok()))
            .ok_or_else(|| {
                Stop::say(format!(
                    "Invalid rate for month '{month}': {} (must be a number)",
                    dhan_pytext::py_value_repr(rate)
                ))
            })?;
        if value <= 0.0 || !value.is_finite() {
            return Err(Stop::say(format!(
                "Invalid rate for month '{month}': {} (must be positive)",
                dhan_pytext::py_value_repr(rate)
            )));
        }
        rates.insert(month.clone(), value);
    }
    Ok(rates)
}

/// Fidelity's two exports: the open lots first (what is still held), then the closed ones,
/// whose share sources come from the open file by acquisition date.
#[allow(clippy::too_many_arguments)]
pub(super) fn fidelity(
    api: &Client,
    term: &mut dyn Term,
    member: i64,
    open: &Path,
    closed: &Path,
    ticker: Option<String>,
    rates: Option<BTreeMap<String, f64>>,
    yes: bool,
) -> Result<(), Stop> {
    let open_bytes = read_file(open, &[".csv"])?;
    let closed_bytes = read_file(closed, &[".csv"])?;
    let sources = share_sources(&open_bytes);
    let ticker = match ticker {
        Some(t) => t,
        None => ask_ticker(term)?,
    };
    let ticker = ticker.trim().to_uppercase();
    if ticker.is_empty() {
        return Err(Stop::say("Ticker is required (e.g. --ticker AMZN)."));
    }
    let rates = rates.unwrap_or_default();
    let open_preview = preview(
        api,
        &csv("fidelity_open"),
        member,
        open,
        &open_bytes,
        Some(&json!({"ticker": ticker, "exchange_rates": rates})),
    )?;
    let closed_preview = preview(
        api,
        &csv("fidelity_closed"),
        member,
        closed,
        &closed_bytes,
        Some(&json!({"ticker": ticker, "exchange_rates": rates, "sources": sources})),
    )?;
    if open_preview.is_empty() && closed_preview.is_empty() {
        term.say("No lot rows found in files.");
        return Ok(());
    }
    let mut risks = show(term, &open_preview, "Open lots");
    risks.extend(show(term, &closed_preview, "Closed lots"));
    if open_preview.new_count == 0 && closed_preview.new_count == 0 {
        term.say("Nothing to import.");
        return Ok(());
    }
    confirm(term, &risks, yes)?;
    if open_preview.new_count > 0 {
        let done = commit(api, &open_preview, true)?;
        summary(term, "Fidelity open lots", &done);
        if done.pruned > 0 {
            term.say(&format!("  → pruned {} stale holding lot(s)", done.pruned));
        }
    }
    if closed_preview.new_count > 0 {
        let done = commit(api, &closed_preview, true)?;
        summary(term, "Fidelity closed lots", &done);
    }
    super::market::refresh_prices(api, term)
}

pub(super) fn ibkr(
    api: &Client,
    term: &mut dyn Term,
    member: i64,
    file: &Path,
    rates: Option<BTreeMap<String, f64>>,
    yes: bool,
) -> Result<(), Stop> {
    let bytes = read_file(file, &[".csv"])?;
    let p = preview(
        api,
        &csv("ibkr"),
        member,
        file,
        &bytes,
        Some(&json!(rates.unwrap_or_default())),
    )?;
    if p.is_empty() {
        term.say("No trade rows found in file.");
        return Ok(());
    }
    if p.new_count == 0 {
        term.say("Nothing to import.");
        return Ok(());
    }
    let risks = show(term, &p, "Preview");
    confirm(term, &risks, yes)?;
    let done = commit(api, &p, !risks.is_empty())?;
    super::market::refresh_prices(api, term)?;
    summary(
        term,
        "IBKR",
        &Committed {
            errors: Vec::new(),
            ..done
        },
    );
    Ok(())
}

fn ask_ticker(term: &mut dyn Term) -> Result<String, Stop> {
    if !term.interactive() {
        return Err(Stop::say(
            "Refusing to prompt for ticker: stdin is not interactive. Pass --ticker AMZN.",
        ));
    }
    Ok(term
        .ask("Ticker for these lots (e.g. AMZN): ")
        .unwrap_or_default())
}

/// The open lots' share sources (RS, ESPP, ...) by acquisition date, as the Python command
/// line read them; the importer reads everything else.
fn share_sources(open: &[u8]) -> BTreeMap<String, String> {
    let mut by_date = BTreeMap::new();
    for row in csv_rows(open) {
        let acquired = row.get("Date acquired").map_or("", |s| s.trim());
        let source = row
            .get("Share source")
            .map_or("", |s| s.trim())
            .to_uppercase();
        if let Some(day) = fidelity_date(acquired)
            && !source.is_empty()
        {
            by_date.insert(day, source);
        }
    }
    by_date
}

fn csv_rows(bytes: &[u8]) -> Vec<BTreeMap<String, String>> {
    let text = dhan_pytext::decode_utf8_sig_lossy(bytes);
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.as_bytes());
    let Ok(headers) = reader.headers().cloned() else {
        return Vec::new();
    };
    reader
        .records()
        .filter_map(Result::ok)
        .map(|r| {
            headers
                .iter()
                .zip(r.iter())
                .map(|(h, v)| (h.to_owned(), v.to_owned()))
                .collect()
        })
        .collect()
}

/// Fidelity's `Mar-05-2024`, as an ISO date.
fn fidelity_date(text: &str) -> Option<String> {
    dhan_pytext::strptime(text, "%b-%d-%Y")
        .ok()
        .map(|t| format!("{:04}-{:02}-{:02}", t.year, t.month, t.day))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_must_be_positive_numbers() {
        assert_eq!(
            parse_rates(r#"{"2025-03": 86.5}"#).unwrap()["2025-03"],
            86.5
        );
        assert!(parse_rates("{}").is_err());
        assert!(parse_rates("[1]").is_err());
        assert!(
            parse_rates(r#"{"2025-03": -1}"#)
                .unwrap_err()
                .to_string()
                .contains("positive")
        );
        assert!(
            parse_rates(r#"{"2025-03": "x"}"#)
                .unwrap_err()
                .to_string()
                .contains("number")
        );
    }

    #[test]
    fn share_sources_come_from_the_open_lots() {
        let open = "\u{feff}Date acquired,Share source,Quantity\nMar-05-2024,rs,3\nbad,ESPP,1\n";
        let s = share_sources(open.as_bytes());
        assert_eq!(s.len(), 1);
        assert_eq!(s["2024-03-05"], "RS");
    }

    #[test]
    fn a_preview_id_cannot_leave_its_path() {
        assert_eq!(encode_id("../a b?c=1"), "abc1");
    }
}
