//! Matches a mutual fund statement, from CAMS, CDSL or MF Central, against what is stored for
//! one member. Ported from `app/services/imports/cas_reconciler.py`.
//!
//! The deduplicator recognises rows by their ID. Rows stored before `CAS_ID_PREFIX` existed
//! have IDs that depended on the statement's wording and cannot be worked out again, so they
//! are matched here on content: same date, units and amount. Each stored row matches at most
//! one statement row, so two equal purchases on one day stay two.

use std::collections::{HashMap, HashSet};

use dhan_domain::{Asset, Txn};
use dhan_domain::{AssetType, Paise, TxnType};
use dhan_importers::{
    CAS_ID_PREFIX, CDSL_ID_PREFIX, ImportResult, MFC_ID_PREFIX, ParsedTransaction, Source,
    face_value_ratio,
};
use dhan_ports::{Portfolio, Stored};
use jiff::civil::Date;

use crate::error::{ServiceError, ServiceResult};

/// CDSL can date a purchase some days after CAMS does.
const MAX_DAYS_APART: i64 = 7;

/// Statements whose dates can be some days off: CAMS corrects their rows, they never
/// correct a row.
fn secondary(source: Source) -> Option<&'static str> {
    match source {
        Source::Cdsl => Some(CDSL_ID_PREFIX),
        Source::MfCentral => Some(MFC_ID_PREFIX),
        _ => None,
    }
}

/// Leaves out folios held by someone else; refuses a statement that is entirely someone
/// else's.
///
/// # Errors
/// `Invalid` when every fund on it is another PAN's.
pub fn keep_members_rows(result: &mut ImportResult, pan: Option<&str>) -> ServiceResult<()> {
    let Some(pan) = pan.filter(|p| !p.is_empty()) else {
        return Ok(());
    };
    let mine = |holder: &Option<String>| holder.as_deref().is_none_or(|h| h == pan);
    let snapshots: Vec<_> = result
        .snapshots
        .iter()
        .filter(|s| mine(&s.holder_pan))
        .cloned()
        .collect();
    if !result.snapshots.is_empty() && snapshots.is_empty() {
        return Err(ServiceError::Invalid(
            "This statement belongs to a different PAN than the selected member.".into(),
        ));
    }
    let before = result.transactions.len();
    result.transactions.retain(|t| mine(&t.holder_pan));
    let dropped = before - result.transactions.len();
    if dropped > 0 {
        result.warnings.push(format!(
            "{dropped} transaction(s) belong to another PAN and were left out."
        ));
    }
    result.snapshots = snapshots;
    Ok(())
}

/// Face-value changes: (date, new units per old unit). A set, as in Python.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Splits(Vec<(Date, f64)>);

impl Splits {
    fn add(&mut self, day: Date, ratio: f64) {
        if !self
            .0
            .iter()
            .any(|(d, r)| *d == day && r.to_bits() == ratio.to_bits())
        {
            self.0.push((day, ratio));
            self.0
                .sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        }
    }

    pub fn extend(&mut self, other: &Splits) {
        for (d, r) in &other.0 {
            self.add(*d, *r);
        }
    }

    /// Those of `self` that `other` lacks.
    pub fn without(&self, other: &Splits) -> Splits {
        Splits(
            self.0
                .iter()
                .filter(|e| !other.0.contains(e))
                .copied()
                .collect(),
        )
    }

    /// What units bought on a day must be multiplied by to be in today's units.
    pub fn factor(&self, on: Date) -> f64 {
        let mut factor = 1.0;
        for (day, ratio) in &self.0 {
            if on < *day {
                factor *= ratio;
            }
        }
        factor
    }
}

fn ratio_of(notes: Option<&str>) -> ServiceResult<Option<f64>> {
    face_value_ratio(notes.unwrap_or("")).map_err(ServiceError::Invalid)
}

/// The face-value changes among stored rows.
///
/// # Errors
/// `Invalid` for a figure Python's `float` refuses.
pub fn stored_splits<'a>(rows: impl IntoIterator<Item = &'a Stored<Txn>>) -> ServiceResult<Splits> {
    let mut out = Splits::default();
    for t in rows {
        if t.kind == TxnType::Split
            && let Some(r) = ratio_of(t.notes.as_deref())?.filter(|r| *r != 0.0)
        {
            out.add(t.date, r);
        }
    }
    Ok(out)
}

/// The face-value changes among parsed rows.
///
/// # Errors
/// `Invalid` for a figure Python's `float` refuses.
pub fn parsed_splits<'a>(
    rows: impl IntoIterator<Item = &'a ParsedTransaction>,
) -> ServiceResult<Splits> {
    let mut out = Splits::default();
    for t in rows {
        if t.txn_type == TxnType::Split
            && let Some(r) = ratio_of(t.notes.as_deref())?.filter(|r| *r != 0.0)
        {
            out.add(t.date, r);
        }
    }
    Ok(out)
}

type Pool<'a> = Vec<(&'a Stored<Asset>, &'a Stored<Txn>)>;

/// Leaves out rows that are stored already, though under another ID. A CAMS statement
/// corrects what it finds (`superseded`): rows from earlier versions on the same day, and
/// rows a CDSL or MF Central statement brought, whose dates can be some days off. Those
/// statements correct nothing; their rows that came from elsewhere are dropped.
///
/// # Errors
/// `Invalid` for a face-value figure Python's `float` refuses.
pub fn match_stored_rows(
    result: &mut ImportResult,
    p: &Portfolio,
    member_id: Option<i64>,
) -> ServiceResult<()> {
    let ids = member_id.map(|m| vec![m]);
    let assets: Vec<_> = p
        .holdings(None, ids.as_deref())
        .into_iter()
        .filter(|a| a.asset_type == AssetType::Mf)
        .collect();
    let mut stored: Pool<'_> = Vec::new();
    let mut events: HashMap<Option<String>, Splits> = HashMap::new();
    for asset in assets {
        let rows = p.txns_of(asset.id);
        events
            .entry(asset.identifier.clone())
            .or_default()
            .extend(&stored_splits(rows)?);
        stored.extend(rows.iter().map(|t| (asset, t)));
    }
    for t in &result.transactions {
        let found = parsed_splits(std::iter::once(t))?;
        events.entry(t.isin.clone()).or_default().extend(&found);
    }
    if let Some(own) = secondary(result.source) {
        let pool = stored
            .into_iter()
            .filter(|e| !e.1.txn_id.starts_with(own))
            .collect();
        let matched = match_nearby(result, &pool, &events);
        result.duplicate_count += matched.len();
        return Ok(());
    }
    let old = stored
        .iter()
        .filter(|e| e.1.txn_id.starts_with("cas_") && !e.1.txn_id.starts_with(CAS_ID_PREFIX))
        .copied()
        .collect();
    let same_day = match_same_day(result, old, &events);
    result.superseded.extend(same_day);
    let others = stored
        .into_iter()
        .filter(|e| e.1.txn_id.starts_with(CDSL_ID_PREFIX) || e.1.txn_id.starts_with(MFC_ID_PREFIX))
        .collect();
    let nearby = match_nearby(result, &others, &events);
    result.superseded.extend(nearby);
    result.duplicate_count += result.superseded.len();
    Ok(())
}

fn factor_of(events: &HashMap<Option<String>, Splits>, parsed: &ParsedTransaction) -> f64 {
    events
        .get(&parsed.isin)
        .map_or(1.0, |e| e.factor(parsed.date))
}

fn match_same_day(
    result: &mut ImportResult,
    pool: Pool<'_>,
    events: &HashMap<Option<String>, Splits>,
) -> Vec<(i64, ParsedTransaction)> {
    let mut by_date: HashMap<Date, Pool<'_>> = HashMap::new();
    for entry in pool {
        by_date.entry(entry.1.date).or_default().push(entry);
    }
    let mut fresh = Vec::new();
    let mut found = Vec::new();
    for parsed in std::mem::take(&mut result.transactions) {
        let factor = factor_of(events, &parsed);
        let candidates = by_date.entry(parsed.date).or_default();
        let matches: Vec<usize> = (0..candidates.len())
            .filter(|i| same_row(&parsed, candidates[*i].1, factor))
            .collect();
        let Some(&first) = matches.first() else {
            fresh.push(parsed);
            continue;
        };
        let best = matches
            .iter()
            .copied()
            .find(|i| candidates[*i].0.identifier == parsed.isin)
            .unwrap_or(first);
        let (_, row) = candidates.remove(best);
        found.push((row.id, parsed));
    }
    result.transactions = fresh;
    found
}

/// Pairs rows of the same fund, units and amount at most `MAX_DAYS_APART` days apart,
/// nearest first.
fn match_nearby(
    result: &mut ImportResult,
    pool: &Pool<'_>,
    events: &HashMap<Option<String>, Splits>,
) -> Vec<(i64, ParsedTransaction)> {
    let mut pairs: Vec<(i64, usize, &Stored<Txn>)> = Vec::new();
    for (i, parsed) in result.transactions.iter().enumerate() {
        let factor = factor_of(events, parsed);
        for (asset, row) in pool {
            let days = crate::returns::days(parsed.date, row.date).abs();
            if days <= MAX_DAYS_APART
                && same_fund(parsed, asset)
                && (row.amount.0 > 0) == (parsed.amount_inr > 0.0)
                && same_row(parsed, row, factor)
            {
                pairs.push((days, i, row));
            }
        }
    }
    pairs.sort_by_key(|p| (p.0, p.1, p.2.id));
    // In the order taken, as Python's dict.
    let mut taken: Vec<(usize, &Stored<Txn>)> = Vec::new();
    let mut taken_rows: HashSet<usize> = HashSet::new();
    let mut used: HashSet<i64> = HashSet::new();
    for (at, &(days, i, row)) in pairs.iter().enumerate() {
        if taken_rows.contains(&i) || used.contains(&row.id) {
            continue;
        }
        let parsed = &result.transactions[i];
        // Pairs are sorted by days, so the other pairs as near are next to this one.
        let start = pairs[..at].partition_point(|p| p.0 < days);
        let end = at + pairs[at..].partition_point(|p| p.0 == days);
        let tie = pairs[start..end].iter().any(|&(_, k, r)| {
            !taken_rows.contains(&k)
                && !used.contains(&r.id)
                && ((k == i && r.date != row.date)
                    || (r.id == row.id && result.transactions[k].date != parsed.date))
        });
        if tie {
            let warning = format!(
                "{}: the row of {} for {} units fits more than one in the tracker equally well.",
                parsed.asset_name,
                parsed.date.strftime("%d %b %Y"),
                dhan_pytext::py_g(parsed.stated_units.unwrap_or(0.0)),
            );
            result.warnings.push(warning);
        }
        taken.push((i, row));
        taken_rows.insert(i);
        used.insert(row.id);
    }
    // Python keeps the order the pairs were taken in.
    let found: Vec<(i64, ParsedTransaction)> = taken
        .iter()
        .map(|(i, row)| (row.id, result.transactions[*i].clone()))
        .collect();
    let mut i = 0;
    result.transactions.retain(|_| {
        let keep = !taken_rows.contains(&i);
        i += 1;
        keep
    });
    found
}

fn same_fund(parsed: &ParsedTransaction, asset: &Asset) -> bool {
    asset.identifier == parsed.isin
        || asset.name == parsed.asset_name
        || parsed
            .mfapi_scheme_code
            .as_deref()
            .is_some_and(|c| !c.is_empty())
            && asset.mfapi_scheme_code == parsed.mfapi_scheme_code
}

/// The first nine characters, upper-cased as Python does after slicing.
fn head9(notes: Option<&str>) -> String {
    dhan_pytext::upper(&notes.unwrap_or("").chars().take(9).collect::<String>())
}

fn same_row(parsed: &ParsedTransaction, stored: &Txn, factor: f64) -> bool {
    let split = parsed.txn_type == TxnType::Split;
    if split != (stored.kind == TxnType::Split) {
        return false;
    }
    if split {
        // "Switch In" / "Switch Ou"
        return head9(stored.notes.as_deref()) == head9(parsed.notes.as_deref());
    }
    let Ok(paise) = Paise::from_rupees_f64(parsed.stated_amount_inr.unwrap_or(0.0)) else {
        return false;
    };
    // Old rows truncated paise. Some statements count the stamp duty (0.005%) in the
    // amount, others not. Python's int() cuts towards zero.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let slack = 1 + (paise.0 as f64 * 0.00005 + 0.999).trunc() as i64;
    let near = stored
        .amount
        .0
        .saturating_abs()
        .saturating_sub(paise.0)
        .saturating_abs()
        <= slack;
    let stated_units = parsed.stated_units.unwrap_or(0.0);
    if parsed.txn_type == TxnType::Dividend && parsed.units.is_none() && stated_units != 0.0 {
        return stored.kind == TxnType::Dividend && near;
    }
    if !near {
        return false;
    }
    let units = stored.units.filter(|u| *u != 0.0).unwrap_or(0.0);
    [1.0, factor]
        .iter()
        .any(|f| (units - stated_units * f).abs() < 0.0015 * f)
}
