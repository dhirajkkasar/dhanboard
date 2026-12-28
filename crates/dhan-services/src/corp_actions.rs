//! Bonuses, splits and dividends of listed shares, from NSE's corporate action notices.
//! Ported from `app/services/corp_actions_service.py`. The notices are read through
//! [`CorpActionFeed`]; an import reads them before it takes the write lock, so that no
//! network call holds up other writes.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use dhan_domain::{Asset, AssetType, Paise, Txn, TxnType, py_round, py_sum};
use dhan_ports::{CorpActionFeed, CorpNotice, RepoResult, Repos, Stored};
use dhan_pytext::{py_float, py_float_str, py_int, py_regex, py_word_view};
use jiff::civil::Date;
use regex::Regex;
use serde::Serialize;

/// One action a notice announces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CorpAction {
    /// New shares per share held.
    Bonus(f64),
    /// New shares per old share.
    Split(f64),
    /// Rupees per share.
    Dividend(f64),
}

/// The notice has a figure Python cannot work with (a zero ratio, `1.2.3`): Python fails on
/// the whole holding, and so the holding is left as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadNotice;

/// The most new shares per old share a notice may give. Notices come from the network, so
/// an absurd figure is refused rather than written (Python wrote any figure).
const MAX_RATIO: f64 = 1000.0;
/// The most rupees per share a dividend notice may give.
const MAX_DIVIDEND: f64 = 1_000_000.0;

fn sane_ratio(r: f64) -> Result<f64, BadNotice> {
    if (1.0 / MAX_RATIO..=MAX_RATIO).contains(&r) {
        Ok(r)
    } else {
        Err(BadNotice)
    }
}

static DIVIDEND: LazyLock<Regex> =
    LazyLock::new(|| py_regex(r"(?i)dividend.*?\br[se]\.?\s*(\d+(?:\.\d+)?)"));

fn dividend_total(subject: &str) -> Result<Option<f64>, BadNotice> {
    let view = py_word_view(subject);
    let amounts: Vec<f64> = DIVIDEND
        .captures_iter(&view)
        .map(|c| py_float(&subject[c.get(1).expect("group").range()]).ok_or(BadNotice))
        .collect::<Result<_, _>>()?;
    if amounts.is_empty() {
        return Ok(None);
    }
    let total = py_sum(amounts);
    if !(total.is_finite() && (0.0..=MAX_DIVIDEND).contains(&total)) {
        return Err(BadNotice);
    }
    Ok(Some(total))
}

/// The first action a notice announces (`parse_corp_action_subject`); `None` for one the
/// app does not handle (buyback, rights).
///
/// # Errors
/// [`BadNotice`] where Python fails.
pub fn parse_notice(subject: &str) -> Result<Option<CorpAction>, BadNotice> {
    static BONUS: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?i)bonus\b.*?(\d+)\s*:\s*(\d+)"));
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(r"(?i)(?:sub.?division|split).*?from\s+rs\.?\s*([\d.]+).*?to\s+rs\.?\s*([\d.]+)")
    });
    let view = py_word_view(subject);
    let group = |c: &regex::Captures<'_>, i: usize| &subject[c.get(i).expect("group").range()];
    if let Some(c) = BONUS.captures(&view) {
        let new = py_int(group(&c, 1)).ok_or(BadNotice)?;
        let existing = py_int(group(&c, 2)).ok_or(BadNotice)?;
        if existing == 0 {
            return Err(BadNotice);
        }
        #[allow(clippy::cast_precision_loss)] // Python's int / int
        let ratio = new as f64 / existing as f64;
        return sane_ratio(ratio).map(|r| Some(CorpAction::Bonus(r)));
    }
    if let Some(c) = SPLIT.captures(&view) {
        let old = py_float(group(&c, 1)).ok_or(BadNotice)?;
        let new = py_float(group(&c, 2)).ok_or(BadNotice)?;
        // A zero figure fails in Python, part way through its writes; nothing is written here.
        if new == 0.0 || old == 0.0 {
            return Err(BadNotice);
        }
        return sane_ratio(old / new).map(|r| Some(CorpAction::Split(r)));
    }
    Ok(dividend_total(subject)?.map(CorpAction::Dividend))
}

/// Every action of a notice: a bonus or split may be announced with a dividend.
///
/// # Errors
/// [`BadNotice`] where Python fails.
pub fn parse_notices(subject: &str) -> Result<Vec<CorpAction>, BadNotice> {
    let Some(first) = parse_notice(subject)? else {
        return Ok(Vec::new());
    };
    if matches!(first, CorpAction::Dividend(_)) {
        return Ok(vec![first]);
    }
    let mut out = vec![first];
    out.extend(dividend_total(subject)?.map(CorpAction::Dividend));
    Ok(out)
}

/// Why a holding's actions were not applied.
#[derive(Debug, thiserror::Error)]
pub enum CorpError {
    /// A notice of this share has a figure that cannot be used; nothing was written for it.
    #[error(
        "A corporate action notice of {0} has figures that cannot be used, so nothing was saved."
    )]
    BadNotice(String),
    #[error(transparent)]
    Store(#[from] dhan_ports::RepoError),
}

/// What processing a holding did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CorpResult {
    pub bonus_created: u32,
    pub bonus_skipped: u32,
    pub split_applied: u32,
    pub split_skipped: u32,
    pub dividend_created: u32,
    pub dividend_updated: u32,
    pub dividend_skipped: u32,
}

impl CorpResult {
    pub fn add(&mut self, o: &CorpResult) {
        self.bonus_created += o.bonus_created;
        self.bonus_skipped += o.bonus_skipped;
        self.split_applied += o.split_applied;
        self.split_skipped += o.split_skipped;
        self.dividend_created += o.dividend_created;
        self.dividend_updated += o.dividend_updated;
        self.dividend_skipped += o.dividend_skipped;
    }
}

/// Notices read ahead of a write, by symbol, with the first day they were read from.
#[derive(Debug, Default)]
pub struct NoticeCache {
    by_symbol: Mutex<HashMap<String, Kept>>,
}

/// Notices read for a symbol, and the days they were read for.
type Kept = (Date, Date, Vec<CorpNotice>);

impl NoticeCache {
    /// Reads a share's notices from `from` to `to` and keeps them, unless notices from as
    /// early to as late are kept already.
    pub fn fetch(&self, feed: &dyn CorpActionFeed, symbol: &str, from: Date, to: Date) {
        if self.covers(symbol, from, to) {
            return;
        }
        let notices = feed.notices(symbol, from, to);
        self.by_symbol
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(symbol.to_owned(), (from, to, notices));
    }

    fn covers(&self, symbol: &str, from: Date, to: Date) -> bool {
        self.by_symbol
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(symbol)
            .is_some_and(|(since, until, _)| *since <= from && to <= *until)
    }

    /// The share's notices from `from` to `to`: those kept, or else read now.
    pub fn notices(
        &self,
        feed: &dyn CorpActionFeed,
        symbol: &str,
        from: Date,
        to: Date,
    ) -> Vec<CorpNotice> {
        let kept = self
            .by_symbol
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((since, until, notices)) = kept.get(symbol)
            && *since <= from
            && to <= *until
        {
            return notices
                .iter()
                .filter(|n| n.ex_date >= from && n.ex_date <= to)
                .cloned()
                .collect();
        }
        drop(kept);
        feed.notices(symbol, from, to)
    }
}

fn held_on(txns: &[Stored<Txn>], day: Date) -> f64 {
    let mut net = 0.0;
    for t in txns {
        if t.date > day {
            continue;
        }
        if t.kind.adds_stock_units() {
            net += t.units.unwrap_or(0.0);
        } else if t.kind.removes_stock_units() {
            net -= t.units.unwrap_or(0.0);
        }
    }
    net
}

fn day_before(d: Date) -> Date {
    d.yesterday().unwrap_or(d)
}

/// The first day a share was bought, vested or bought by SIP.
pub fn first_purchase(txns: &[Stored<Txn>]) -> Option<Date> {
    txns.iter()
        .filter(|t| matches!(t.kind, TxnType::Buy | TxnType::Sip | TxnType::Vest))
        .map(|t| t.date)
        .min()
}

/// Applies a share's corporate actions.
#[derive(Clone, Copy)]
pub struct CorpActions<'a> {
    pub feed: &'a dyn CorpActionFeed,
    pub cache: &'a NoticeCache,
    pub today: Date,
}

impl std::fmt::Debug for CorpActions<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CorpActions")
            .field("today", &self.today)
            .finish_non_exhaustive()
    }
}

impl CorpActions<'_> {
    /// Applies one holding's actions, oldest first.
    ///
    /// # Errors
    /// [`CorpError::BadNotice`] for a notice Python fails on, before anything is written;
    /// [`CorpError::Store`] when the store refuses a write.
    pub fn process_asset(&self, r: &mut dyn Repos, asset: &Asset) -> Result<CorpResult, CorpError> {
        let mut result = CorpResult::default();
        // NSE's notices are for Indian shares: a US ticker that is also an NSE symbol (an ADR
        // such as INFY) is another company (owner's decision, migration log item 11).
        if asset.asset_type != AssetType::StockIn {
            return Ok(result);
        }
        let isin = asset.identifier.as_deref().unwrap_or("");
        let symbol = asset.name.as_str();
        if isin.is_empty() && symbol.is_empty() {
            return Ok(result);
        }
        let mut txns = r.txns_of_asset(asset.id)?;
        let Some(from) = first_purchase(&txns) else {
            return Ok(result);
        };
        let mut actions: Vec<(Date, CorpAction)> = Vec::new();
        for notice in self.cache.notices(self.feed, symbol, from, self.today) {
            match parse_notices(&notice.subject) {
                Ok(parsed) => actions.extend(parsed.into_iter().map(|a| (notice.ex_date, a))),
                Err(BadNotice) => return Err(CorpError::BadNotice(asset.name.clone())),
            }
        }
        // Dividends sharing an ex-date become one row; a repeated notice counts once.
        let mut dividends: Vec<(Date, Vec<f64>)> = Vec::new();
        for (day, a) in &actions {
            if let CorpAction::Dividend(x) = a {
                match dividends.iter_mut().find(|d| d.0 == *day) {
                    Some(d) if d.1.iter().any(|y| y.to_bits() == x.to_bits()) => {}
                    Some(d) => d.1.push(*x),
                    None => dividends.push((*day, vec![*x])),
                }
            }
        }
        actions.retain(|a| !matches!(a.1, CorpAction::Dividend(_)));
        for (day, mut amounts) in dividends {
            amounts.sort_by(f64::total_cmp);
            actions.push((day, CorpAction::Dividend(py_sum(amounts))));
        }
        // Oldest first: each action changes the share count the next one applies to.
        actions.sort_by_key(|a| a.0);
        let id = IdMaker {
            isin: asset.identifier.as_deref(),
        };
        for &(ex, action) in &actions {
            // Shares must be held before the ex-date to qualify.
            if held_on(&txns, day_before(ex)) <= 0.0 {
                continue;
            }
            match action {
                CorpAction::Bonus(ratio) => {
                    bonus(r, asset, &id, &txns, ex, ratio, &mut result)?;
                    txns = r.txns_of_asset(asset.id)?;
                }
                CorpAction::Split(ratio) => {
                    split(r, asset, &id, &txns, ex, ratio, &mut result)?;
                    txns = r.txns_of_asset(asset.id)?;
                }
                CorpAction::Dividend(per_share) => {
                    // Applied splits rescaled the earlier purchases; undo those still to come.
                    let mut later_splits = 1.0;
                    for &(day, other) in &actions {
                        if let CorpAction::Split(ratio) = other
                            && day > ex
                            && recorded(r, asset.id, "split", day)?.is_some()
                        {
                            later_splits *= ratio;
                        }
                    }
                    let held = held_on(&txns, day_before(ex)).max(0.0) / later_splits;
                    dividend(r, asset, &id, held, ex, per_share, &mut result)?;
                }
            }
        }
        Ok(result)
    }
}

/// The IDs of the rows actions add: by ISIN and ex-date, numbered on when another member
/// holds the same share.
struct IdMaker<'a> {
    isin: Option<&'a str>,
}

impl IdMaker<'_> {
    fn new_id(&self, r: &mut dyn Repos, kind: &str, ex: Date) -> RepoResult<String> {
        // Python's f-string prints a missing ISIN as None.
        let base = format!("corp_{kind}_{}_{ex}", self.isin.unwrap_or("None"));
        let mut id = base.clone();
        let mut n = 1;
        while r.txn_by_txn_id(&id)?.is_some() {
            n += 1;
            id = format!("{base}_{n}");
        }
        Ok(id)
    }
}

/// This holding's row for an action. Not looked up by ID: that has the ISIN of the time,
/// which can change.
fn recorded(
    r: &mut dyn Repos,
    asset_id: i64,
    kind: &str,
    ex: Date,
) -> RepoResult<Option<Stored<Txn>>> {
    let prefix = format!("corp_{kind}_");
    Ok(r.txns_of_asset(asset_id)?
        .into_iter()
        .find(|t| t.date == ex && t.txn_id.starts_with(&prefix)))
}

fn row(asset: &Asset, txn_id: String, kind: TxnType, ex: Date, notes: String) -> Txn {
    Txn {
        id: 0,
        txn_id,
        asset_id: asset.id,
        kind,
        date: ex,
        units: None,
        price_per_unit: None,
        forex_rate: None,
        amount: Paise(0),
        charges: Paise(0),
        lot_id: None,
        notes: Some(notes),
    }
}

fn bonus(
    r: &mut dyn Repos,
    asset: &Asset,
    id: &IdMaker<'_>,
    txns: &[Stored<Txn>],
    ex: Date,
    ratio: f64,
    result: &mut CorpResult,
) -> RepoResult<()> {
    let txn_id = id.new_id(r, "bonus", ex)?;
    // A bonus typed in by hand may carry the record or allotment date instead.
    if txns
        .iter()
        .any(|t| t.kind == TxnType::Bonus && crate::returns::days(ex, t.date).abs() <= 90)
    {
        result.bonus_skipped += 1;
        return Ok(());
    }
    let held = held_on(txns, day_before(ex)).max(0.0);
    let units = py_round(held * ratio, 6);
    if units <= 0.0 {
        return Ok(());
    }
    let mut t = row(
        asset,
        txn_id,
        TxnType::Bonus,
        ex,
        format!("Corporate action: Bonus {}:1 (NSE)", py_float_str(ratio)),
    );
    t.units = Some(units);
    t.price_per_unit = Some(0.0);
    r.create_txn(&t)?;
    result.bonus_created += 1;
    Ok(())
}

fn split(
    r: &mut dyn Repos,
    asset: &Asset,
    id: &IdMaker<'_>,
    txns: &[Stored<Txn>],
    ex: Date,
    ratio: f64,
    result: &mut CorpResult,
) -> RepoResult<()> {
    if recorded(r, asset.id, "split", ex)?.is_some() {
        result.split_skipped += 1;
        return Ok(());
    }
    let marker = id.new_id(r, "split", ex)?;
    let mut updated = 0;
    // Purchases and sales before the ex-date in new shares, so that counts stay consistent.
    for t in txns {
        let rescaled = matches!(
            t.kind,
            TxnType::Buy
                | TxnType::Sip
                | TxnType::Vest
                | TxnType::Bonus
                | TxnType::Sell
                | TxnType::Redemption
        );
        if t.date >= ex || !rescaled {
            continue;
        }
        let mut changed = t.row.clone();
        changed.units = Some(t.units.unwrap_or(0.0) * ratio);
        let price = t.price_per_unit.unwrap_or(0.0);
        changed.price_per_unit = Some(if price > 0.0 { price / ratio } else { 0.0 });
        r.update_txn(&changed)?;
        updated += 1;
    }
    let notes = format!(
        "Corporate action: Split ratio {}:1 (NSE). Updated {updated} transactions.",
        py_float_str(ratio)
    );
    r.create_txn(&row(asset, marker, TxnType::Split, ex, notes))?;
    result.split_applied += 1;
    Ok(())
}

fn dividend(
    r: &mut dyn Repos,
    asset: &Asset,
    id: &IdMaker<'_>,
    held: f64,
    ex: Date,
    per_share: f64,
    result: &mut CorpResult,
) -> RepoResult<()> {
    if held <= 0.0 {
        return Ok(());
    }
    let Ok(amount) = Paise::from_rupees_f64(held * per_share) else {
        return Ok(());
    };
    let notes = format!(
        "Corporate action: Dividend ₹{}/share (auto-imported from NSE)",
        py_float_str(per_share)
    );
    if let Some(mut existing) = recorded(r, asset.id, "div", ex)? {
        if existing.amount == amount {
            result.dividend_skipped += 1;
            return Ok(());
        }
        // Our own row, worked out from a share count or notice since corrected.
        existing.row.units = Some(held);
        existing.row.price_per_unit = Some(per_share);
        existing.row.amount = amount;
        existing.row.notes = Some(notes);
        r.update_txn(&existing)?;
        result.dividend_updated += 1;
        return Ok(());
    }
    let txn_id = id.new_id(r, "div", ex)?;
    let mut t = row(asset, txn_id, TxnType::Dividend, ex, notes);
    t.units = Some(held);
    t.price_per_unit = Some(per_share);
    t.amount = amount;
    r.create_txn(&t)?;
    result.dividend_created += 1;
    Ok(())
}

/// The listed Indian shares whose actions the daily job applies: sold ones too, as they
/// earned dividends while held.
pub fn indian_shares(assets: &[Stored<Asset>]) -> Vec<&Stored<Asset>> {
    assets
        .iter()
        .filter(|a| a.asset_type == AssetType::StockIn)
        .collect()
}

impl From<CorpError> for crate::ServiceError {
    fn from(e: CorpError) -> crate::ServiceError {
        match e {
            CorpError::BadNotice(_) => crate::ServiceError::Failed(e.to_string()),
            CorpError::Store(s) => crate::ServiceError::Store(s),
        }
    }
}

/// Whether a name can be an NSE symbol, and so is worth asking NSE about: a file can hold
/// any text where a symbol should be.
pub fn looks_like_symbol(name: &str) -> bool {
    (1..=20).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"&-_.".contains(&b))
}

/// The most shares whose notices one import or job reads.
pub const MAX_SYMBOLS: usize = 200;
