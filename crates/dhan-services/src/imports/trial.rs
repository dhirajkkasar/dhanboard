//! What trying an import on a copy of the data showed: doubts, and things worth telling.
//! Ported from `app/services/imports/trial.py` and `app/services/inbox/checks.py`.

use std::sync::LazyLock;

use dhan_domain::{Asset, AssetType, Txn, py_sum};
use dhan_importers::{DematHolding, ImportResult, PAASA_ID_PREFIX, Source};
use dhan_ports::{AssetFilter, RepoResult, Repos, Stored};
use dhan_pytext::{py_g, py_regex};
use indexmap::IndexMap;
use jiff::civil::Date;
use regex::Regex;

use super::statements::{epf_balance_differences, scheme_key};

const TOLERANCE: f64 = 0.001;
/// A trade reaches the demat account a few days after its date.
pub const SETTLEMENT_DAYS: i64 = 4;
/// CDSL can date a purchase some days after CAMS does.
const MAX_DAYS_APART: i64 = 7;

fn show(d: Date) -> String {
    d.strftime("%d %b %Y").to_string()
}

/// Units of one holding on a day: as printed, and as the tracker has them after the import.
#[derive(Clone, PartialEq)]
pub struct Balance {
    pub name: String,
    pub day: Date,
    pub printed: f64,
    pub tracker: f64,
}

impl std::fmt::Debug for Balance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Balance")
            .field("day", &self.day)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("txns", &self.txns.len())
            .finish_non_exhaustive()
    }
}

pub fn balance_problems(balances: &[Balance]) -> Vec<String> {
    balances
        .iter()
        .filter(|b| (b.tracker - b.printed).abs() > TOLERANCE)
        .map(|b| {
            format!(
                "{}: on {} the tracker would have {:.4} units, the statement {:.4}",
                b.name,
                show(b.day),
                b.tracker,
                b.printed
            )
        })
        .collect()
}

/// Units held at the end of a day.
pub fn units_on(txns: &[Stored<Txn>], day: Date) -> f64 {
    let mut total = 0.0;
    for t in txns {
        if t.date <= day
            && let Some(u) = t.units.filter(|u| *u != 0.0)
        {
            if t.kind.adds_units() {
                total += u;
            } else if t.kind.removes_units() {
                total -= u;
            }
        }
    }
    total
}

/// Units on the day, or the printed number if the tracker has it within some days: sources
/// date a trade differently.
pub fn units_near(txns: &[Stored<Txn>], day: Date, printed: f64, back: i64, ahead: i64) -> f64 {
    let held: Vec<f64> = (-back..=ahead)
        .map(|n| {
            units_on(
                txns,
                day.checked_add(jiff::Span::new().days(n)).unwrap_or(day),
            )
        })
        .collect();
    held.iter()
        .copied()
        .find(|h| (h - printed).abs() <= TOLERANCE)
        .unwrap_or_else(|| held[usize::try_from(back).unwrap_or(0)])
}

/// A security in the tracker; `isin` may be out of date or something else entirely.
#[derive(Clone)]
pub struct Held {
    pub name: String,
    pub isin: String,
    pub txns: Vec<Stored<Txn>>,
}

fn held_of(a: &Asset, txns: Vec<Stored<Txn>>) -> Held {
    Held {
        name: a.name.clone(),
        isin: a.identifier.clone().unwrap_or_default(),
        txns,
    }
}

/// Where the demat account and the tracker disagree on the number of units.
pub fn demat_differences(printed: &[DematHolding], held: &[Held]) -> Vec<String> {
    static HASH: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\s*#"));
    static ISIN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\AIN[A-Z0-9]{10}\z"));
    let Some(first) = printed.first() else {
        return Vec::new();
    };
    let day = first.day;
    let mut units: IndexMap<&str, f64> = IndexMap::new();
    let mut names: IndexMap<&str, &str> = IndexMap::new();
    for p in printed {
        *units.entry(p.isin.as_str()).or_insert(0.0) += p.units;
        names.insert(p.isin.as_str(), HASH.split(&p.name).next().unwrap_or(""));
    }
    let mut left: Vec<&Held> = held.iter().collect();
    let mut pairs: Vec<(&str, Vec<&Held>)> = Vec::new();
    // A new face value changes only the end of the ISIN.
    let exact = |a: &str, b: &str| a == b;
    let prefix = |a: &str, b: &str| a.starts_with("INE") && a.chars().take(9).eq(b.chars().take(9));
    for matches in [&exact as &dyn Fn(&str, &str) -> bool, &prefix] {
        let unpaired: Vec<&str> = units
            .keys()
            .copied()
            .filter(|i| !pairs.iter().any(|p| p.0 == *i))
            .collect();
        for isin in unpaired {
            let same: Vec<&Held> = left
                .iter()
                .copied()
                .filter(|h| matches(isin, &h.isin))
                .collect();
            if !same.is_empty() {
                left.retain(|h| !same.iter().any(|s| std::ptr::eq(*s, *h)));
                pairs.push((isin, same));
            }
        }
    }
    let mut found = Vec::new();
    for (isin, printed_units) in &units {
        let Some((_, same)) = pairs.iter().find(|p| p.0 == *isin) else {
            found.push(format!(
                "{} ({isin}): {} in the demat account, none in the tracker under this ISIN",
                names[isin],
                py_g(*printed_units)
            ));
            continue;
        };
        let txns: Vec<Stored<Txn>> = same.iter().flat_map(|h| h.txns.iter().cloned()).collect();
        let tracker = units_near(&txns, day, *printed_units, SETTLEMENT_DAYS, 0);
        if (tracker - printed_units).abs() > TOLERANCE {
            found.push(format!(
                "{}: {} in the demat account, {} in the tracker",
                same[0].name,
                py_g(*printed_units),
                py_g(tracker)
            ));
        }
    }
    for h in left {
        let tracker = units_near(&h.txns, day, 0.0, SETTLEMENT_DAYS, 0);
        if tracker > TOLERANCE && ISIN.is_match(&h.isin) {
            found.push(format!(
                "{}: none in the demat account, {} in the tracker",
                h.name,
                py_g(tracker)
            ));
        }
    }
    found
        .into_iter()
        .map(|f| {
            format!(
                "{f}, on {}. Import the tradebook if trades are missing.",
                show(day)
            )
        })
        .collect()
}

/// A saved line of `demat_differences`, compared with the holdings as they are now: `None` once
/// they agree. Trades can be imported after the statement was read.
fn difference_now(note: &str, held: &[Held]) -> Option<String> {
    static LINE: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"(?s)\A(?P<name>.+?)(?: \((?P<isin>IN[A-Z0-9]{10})\))?: (?P<printed>none|[0-9.e+]+) in the demat account, (?P<tracker>none|[0-9.e+-]+) in the tracker(?: under this ISIN)?, on (?P<day>\d{2} [A-Z][a-z]{2} \d{4})\.",
        )
    });
    let same = || Some(note.to_owned());
    let Some(line) = LINE.captures(note) else {
        return same();
    };
    let printed = match &line["printed"] {
        "none" => Some(0.0),
        units => units.parse::<f64>().ok(),
    };
    let (Some(printed), Ok(day)) = (printed, Date::strptime("%d %b %Y", &line["day"])) else {
        return same();
    };
    // The statement's ISIN, or that of the holding the line names.
    let isin = line.name("isin").map(|i| i.as_str()).or_else(|| {
        held.iter()
            .find(|h| h.name == line["name"])
            .map(|h| h.isin.as_str())
    });
    let Some(isin) = isin else {
        return same();
    };
    let exact: Vec<&Held> = held.iter().filter(|h| h.isin == isin).collect();
    let matching = if exact.is_empty() && isin.starts_with("INE") {
        // A new face value changes only the end of the ISIN.
        held.iter()
            .filter(|h| h.isin.chars().take(9).eq(isin.chars().take(9)))
            .collect()
    } else {
        exact
    };
    if matching.is_empty() {
        return same();
    }
    let txns: Vec<Stored<Txn>> = matching
        .iter()
        .flat_map(|h| h.txns.iter().cloned())
        .collect();
    let tracker = units_near(&txns, day, printed, SETTLEMENT_DAYS, 0);
    if (tracker - printed).abs() <= TOLERANCE {
        return None;
    }
    if &line["tracker"] == "none" {
        return same();
    }
    let was = format!(", {} in the tracker", &line["tracker"]);
    Some(note.replacen(&was, &format!(", {} in the tracker", py_g(tracker)), 1))
}

/// What a demat statement read earlier said, less the differences that are gone since.
pub(crate) fn demat_notes_now(
    r: &mut dyn Repos,
    member_id: Option<i64>,
    notes: &[String],
) -> RepoResult<Vec<String>> {
    if notes.is_empty() {
        return Ok(Vec::new());
    }
    let held = demat_holdings(r, member_id)?;
    Ok(notes
        .iter()
        .filter_map(|n| difference_now(n, &held))
        .collect())
}

/// The holdings a demat account can have.
fn demat_holdings(r: &mut dyn Repos, member_id: Option<i64>) -> RepoResult<Vec<Held>> {
    let mut held = Vec::new();
    for kind in [AssetType::StockIn, AssetType::Gold, AssetType::Sgb] {
        for a in member_assets(r, member_id, Some(kind))? {
            let txns = r.txns_of_asset(a.id)?;
            held.push(held_of(&a, txns));
        }
    }
    Ok(held)
}

/// Paasa's weekly holdings next to the Paasa trades in the tracker: a difference means an
/// order email is missing.
pub fn account_differences(printed: &[DematHolding], held: &[Held]) -> Vec<String> {
    let Some(first) = printed.first() else {
        return Vec::new();
    };
    let day = first.day;
    let mut tracker: IndexMap<&str, f64> = IndexMap::new();
    for h in held {
        tracker.insert(h.isin.as_str(), units_on(&h.txns, day));
    }
    let mut found = Vec::new();
    for p in printed {
        let units = tracker.shift_remove(p.isin.as_str()).unwrap_or(0.0);
        if (units - p.units).abs() > TOLERANCE {
            let have = if units > TOLERANCE {
                format!("{} from Paasa orders", py_g(units))
            } else {
                "none from Paasa orders".to_owned()
            };
            found.push(format!(
                "{}: {} in the Paasa account, {have} in the tracker",
                p.isin,
                py_g(p.units)
            ));
        }
    }
    for (ticker, units) in tracker {
        if units > TOLERANCE {
            found.push(format!(
                "{ticker}: none in the Paasa account, {} from Paasa orders in the tracker",
                py_g(units)
            ));
        }
    }
    found
        .into_iter()
        .map(|f| format!("{f}, on {}. Forward the missing order emails.", show(day)))
        .collect()
}

pub fn oversold(held: &[Held]) -> Vec<String> {
    held.iter()
        .filter_map(|h| {
            let units = units_on(&h.txns, Date::MAX);
            (units < -TOLERANCE).then(|| {
                format!(
                    "{}: {} more units sold than bought, so an earlier purchase is missing. Import older files first.",
                    h.name,
                    py_g(-units)
                )
            })
        })
        .collect()
}

/// What trying an import showed. Debug output gives counts only.
#[derive(Clone, Default, PartialEq)]
pub struct Assessment {
    pub doubts: Vec<String>,
    pub notes: Vec<String>,
    pub balances_differ: bool,
    pub changes: i64,
}

impl std::fmt::Debug for Assessment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Assessment")
            .field("doubts", &self.doubts.len())
            .field("notes", &self.notes.len())
            .field("balances_differ", &self.balances_differ)
            .field("changes", &self.changes)
            .finish()
    }
}

fn secondary(s: Source) -> bool {
    matches!(s, Source::Cdsl | Source::MfCentral)
}

fn member_assets(
    r: &mut dyn Repos,
    member_id: Option<i64>,
    kind: Option<AssetType>,
) -> RepoResult<Vec<Stored<Asset>>> {
    let mut found = r.assets(&AssetFilter {
        asset_type: kind,
        member_ids: member_id.map(|m| vec![m]),
        ..AssetFilter::default()
    })?;
    // As `holdings_for`: a file for nobody is weighed against holdings of nobody's.
    if member_id.is_none() {
        found.retain(|a| a.member_id.is_none());
    }
    Ok(found)
}

/// `r` is the copy that already holds the import of `result` as batch `batch_id`.
///
/// # Errors
/// When the copy cannot be read.
pub fn assess(
    r: &mut dyn Repos,
    result: &ImportResult,
    batch_id: i64,
    member_id: Option<i64>,
) -> RepoResult<Assessment> {
    let (mut differ, mut notes) = (Vec::new(), Vec::new());
    if let Some(m) = member_id {
        differ = balance_problems(&balances(r, result, m)?);
        if !differ.is_empty() && secondary(result.source) {
            differ.push(statement_needed(r, result, m)?);
        }
        let p = r.portfolio()?;
        differ.extend(epf_balance_differences(result, &p, member_id));
        notes = demat_notes(r, result, m)?;
        if !result.account.is_empty() {
            // A missing order email: wait, and try again once other files are saved.
            differ = std::mem::take(&mut notes);
        }
    }
    let changes = r.batch(batch_id)?.map_or(0, |b| b.change_count);
    let missing = missing_purchases(r, result, member_id)?;
    let balances_differ = !differ.is_empty() || !missing.is_empty() || result.needs_another_file;
    Ok(Assessment {
        doubts: result
            .warnings
            .iter()
            .cloned()
            .chain(differ)
            .chain(missing)
            .collect(),
        notes: result.notes.iter().cloned().chain(notes).collect(),
        balances_differ,
        changes,
    })
}

fn missing_purchases(
    r: &mut dyn Repos,
    result: &ImportResult,
    member_id: Option<i64>,
) -> RepoResult<Vec<String>> {
    // Their closing units are compared instead.
    if matches!(
        result.source,
        Source::Cas | Source::Cdsl | Source::MfCentral | Source::Nps
    ) {
        return Ok(Vec::new());
    }
    let touched: Vec<&str> = result
        .transactions
        .iter()
        .filter(|t| t.units.is_some_and(|u| u != 0.0))
        .map(|t| t.asset_identifier.as_str())
        .collect();
    let mut held = Vec::new();
    for a in member_assets(r, member_id, None)? {
        if a.identifier
            .as_deref()
            .is_some_and(|i| touched.contains(&i))
        {
            let txns = r.txns_of_asset(a.id)?;
            held.push(held_of(&a, txns));
        }
    }
    Ok(oversold(&held))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Scheme(String, String, String),
    Name(String),
}

fn nps_key(name: &str, identifier: Option<&str>) -> Key {
    scheme_key(name, identifier).map_or_else(
        || Key::Name(name.to_owned()),
        |(a, b, c)| Key::Scheme(a, b, c),
    )
}

/// Printed closing units next to the tracker's, per holding. A holding can have several
/// folios or plans.
fn balances(r: &mut dyn Repos, result: &ImportResult, member_id: i64) -> RepoResult<Vec<Balance>> {
    let cas = matches!(
        result.source,
        Source::Cas | Source::Cdsl | Source::MfCentral
    );
    let (kind, printed): (AssetType, Vec<(Key, String, Date, f64)>) = if cas {
        (
            AssetType::Mf,
            result
                .snapshots
                .iter()
                .map(|s| {
                    let day = result.period_end.map_or(s.date, |e| s.date.max(e));
                    (
                        Key::Name(s.isin.clone()),
                        s.asset_name.clone(),
                        day,
                        s.closing_units,
                    )
                })
                .collect(),
        )
    } else if result.source == Source::Nps {
        (
            AssetType::Nps,
            result
                .closing_units
                .iter()
                .map(|c| (nps_key(&c.name, None), c.name.clone(), c.day, c.units))
                .collect(),
        )
    } else {
        return Ok(Vec::new());
    };
    let mut assets: IndexMap<Option<Key>, Stored<Asset>> = IndexMap::new();
    for a in member_assets(r, Some(member_id), Some(kind))? {
        let key = if cas {
            a.identifier.clone().map(Key::Name)
        } else {
            Some(nps_key(&a.name, a.identifier.as_deref()))
        };
        assets.insert(key, a);
    }
    let mut grouped: IndexMap<Key, Vec<(String, Date, f64)>> = IndexMap::new();
    for (k, name, day, units) in printed {
        grouped.entry(k).or_default().push((name, day, units));
    }
    let mut found = Vec::new();
    for (k, parts) in grouped {
        let day = parts.iter().map(|p| p.1).max().unwrap_or(Date::MIN);
        let total = py_sum(parts.iter().map(|p| p.2).collect::<Vec<_>>());
        let rows = match assets.get(&Some(k)) {
            Some(a) => r.txns_of_asset(a.id)?,
            None => Vec::new(),
        };
        // A purchase near the end of a month can be in the next month's CDSL statement.
        let held = if secondary(result.source) {
            units_near(&rows, day, total, MAX_DAYS_APART, MAX_DAYS_APART)
        } else {
            units_on(&rows, day)
        };
        let name = parts.last().map_or_else(String::new, |p| p.0.clone());
        found.push(Balance {
            name,
            day,
            printed: total,
            tracker: held,
        });
    }
    Ok(found)
}

/// Which CAMS statement would fill the gap: from the last balance on record to the end of
/// this one.
fn statement_needed(
    r: &mut dyn Repos,
    result: &ImportResult,
    member_id: i64,
) -> RepoResult<String> {
    let end = result
        .snapshots
        .iter()
        .map(|s| s.date)
        .max()
        .unwrap_or(Date::MIN);
    let isins: Vec<&str> = result.snapshots.iter().map(|s| s.isin.as_str()).collect();
    let mut dates = Vec::new();
    for a in member_assets(r, Some(member_id), Some(AssetType::Mf))? {
        if a.identifier.as_deref().is_some_and(|i| isins.contains(&i))
            && let Some(s) = r.latest_cas_snapshot(a.id, result.statement_start)?
        {
            dates.push(s.date);
        }
    }
    let start = dates.into_iter().max().map_or_else(
        || "from your first investment".to_owned(),
        |d| format!("from {}", show(d.tomorrow().unwrap_or(d))),
    );
    Ok(format!(
        "If a month is missing, request a CAMS statement {start} to {}.",
        show(end)
    ))
}

fn demat_notes(
    r: &mut dyn Repos,
    result: &ImportResult,
    member_id: i64,
) -> RepoResult<Vec<String>> {
    if !result.account.is_empty() {
        let mut held = Vec::new();
        for a in member_assets(r, Some(member_id), Some(AssetType::StockUs))? {
            let txns = r
                .txns_of_asset(a.id)?
                .into_iter()
                .filter(|t| t.txn_id.starts_with(PAASA_ID_PREFIX))
                .collect();
            held.push(held_of(&a, txns));
        }
        return Ok(account_differences(&result.account, &held));
    }
    if result.demat.is_empty() {
        return Ok(Vec::new());
    }
    let held = demat_holdings(r, Some(member_id))?;
    Ok(demat_differences(&result.demat, &held))
}
