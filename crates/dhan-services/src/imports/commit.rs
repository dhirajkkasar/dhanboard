//! Reads a file, matches it against what is stored, keeps it for a short while, and saves it
//! as one import batch that can be undone. Ported from
//! `app/services/imports/orchestrator.py` and `preview_store.py`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dhan_domain::{Asset, AssetClass, AssetType, Paise, Txn, TxnType, py_round};
use dhan_importers::{
    ImportError, ImportOptions, ImportResult, ParsedTransaction, Pipeline, Registry, Source,
    StoreDeduplicator, StoredTxn, StoredTxns,
};
use dhan_ports::{AssetFilter, NewImportBatch, Portfolio, Repos, Stored};
use dhan_rules::{SchemeList, classify_mf};
use jiff::civil::Date;
use serde::Serialize;

use super::cas::{Splits, keep_members_rows, match_stored_rows, parsed_splits, stored_splits};
use super::statements::{
    drop_stored_nps_rows, has_trade_numbers, match_stored_deposit, plan, replace_epf_estimates,
    scheme_key, warn_of_other_numbers,
};
use super::us::{
    MonthlyRates, UsInputs, compare_lots, complete_inputs, is_us_source, stale_open_lots,
};
use crate::corp_actions::CorpActions;
use crate::error::{ServiceError, ServiceResult};

/// What an importer read, with whom and which file it is for, as it will be committed.
/// Debug output gives counts only: the file name and rows can hold a PAN or account.
#[derive(Clone)]
pub struct Staged {
    pub result: ImportResult,
    pub member_id: Option<i64>,
    pub filename: Option<String>,
    /// Corporate action notices of the shares it touches, read before any write.
    pub notices: Arc<crate::corp_actions::NoticeCache>,
}

impl std::fmt::Debug for Staged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Staged")
            .field("result", &self.result)
            .field("member_id", &self.member_id)
            .finish_non_exhaustive()
    }
}

/// Reads kept for a commit, each for a quarter of an hour. At most `MAX_KEPT` are kept: the
/// oldest goes first (Python kept any number).
#[derive(Debug)]
pub struct PreviewStore {
    ttl: Duration,
    entries: Mutex<HashMap<String, (Arc<Staged>, Instant)>>,
}

const MAX_KEPT: usize = 32;

impl Default for PreviewStore {
    fn default() -> PreviewStore {
        PreviewStore::new(Duration::from_mins(15))
    }
}

impl PreviewStore {
    pub fn new(ttl: Duration) -> PreviewStore {
        PreviewStore {
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// Keeps it, and gives the ID to commit it by.
    pub fn put(&self, staged: Staged) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let ttl = self.ttl;
        entries.retain(|_, (_, at)| at.elapsed() <= ttl);
        while entries.len() >= MAX_KEPT {
            let oldest = entries
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => entries.remove(&k),
                None => break,
            };
        }
        entries.insert(id.clone(), (Arc::new(staged), Instant::now()));
        id
    }

    /// `None` when unknown or expired.
    pub fn get(&self, id: &str) -> Option<Arc<Staged>> {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let (staged, at) = entries.get(id)?;
        if at.elapsed() > self.ttl {
            entries.remove(id);
            return None;
        }
        Some(Arc::clone(staged))
    }

    /// Takes it out, with the time it was kept, so that no second commit can use it.
    pub fn take(&self, id: &str) -> Option<(Arc<Staged>, Instant)> {
        let (staged, at) = self
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id)?;
        (at.elapsed() <= self.ttl).then_some((staged, at))
    }

    /// Puts back what was taken out, with its old time, so it still expires when it would
    /// have.
    pub fn put_back(&self, id: &str, staged: Arc<Staged>, at: Instant) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.insert(id.to_owned(), (staged, at));
    }

    /// Replaces what is kept under an ID, keeping its time.
    pub fn replace(&self, id: &str, staged: Staged) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = entries.get_mut(id) {
            entry.0 = Arc::new(staged);
        }
    }

    pub fn delete(&self, id: &str) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
    }
}

/// One row of a preview.
#[derive(Clone, PartialEq, Serialize)]
pub struct TxnPreview {
    pub txn_id: String,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub txn_type: TxnType,
    pub date: Date,
    pub units: Option<f64>,
    pub amount_inr: f64,
    pub notes: Option<String>,
    pub is_duplicate: bool,
}

/// What a file would add. Debug output gives counts only.
#[derive(Clone, PartialEq, Serialize)]
pub struct Preview {
    pub preview_id: String,
    pub new_count: usize,
    pub duplicate_count: usize,
    pub transactions: Vec<TxnPreview>,
    pub warnings: Vec<String>,
    /// What trying it on a copy doubted: to be accepted before it is saved.
    pub risks: Vec<String>,
    pub notes: Vec<String>,
}

impl std::fmt::Debug for TxnPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TxnPreview")
            .field("txn_type", &self.txn_type)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preview")
            .field("new_count", &self.new_count)
            .field("duplicate_count", &self.duplicate_count)
            .field("risks", &self.risks.len())
            .finish_non_exhaustive()
    }
}

/// What a commit did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Committed {
    pub inserted: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
    pub pruned: usize,
    pub batch_id: Option<i64>,
}

/// The stored transactions by ID, for the deduplicator.
struct KnownTxns(HashMap<String, StoredTxn>);

impl StoredTxns for &KnownTxns {
    fn find(&self, txn_id: &str) -> Option<StoredTxn> {
        self.0.get(txn_id).copied()
    }
}

fn known_txns(p: &Portfolio) -> KnownTxns {
    KnownTxns(
        p.txns
            .values()
            .flatten()
            .map(|t| {
                let k = StoredTxn {
                    date: t.date,
                    txn_type: t.kind,
                };
                (t.txn_id.clone(), k)
            })
            .collect(),
    )
}

fn import_error(e: ImportError) -> ServiceError {
    match e {
        ImportError::NoImporter(n) => ServiceError::UnknownImporter(n.to_string()),
        other => ServiceError::Invalid(other.to_string()),
    }
}

/// Reads a file and matches it against what is stored, as Python's `preview` does before
/// it keeps the result. `portfolio` is one read of the store.
///
/// # Errors
/// `UnknownImporter`, or `Invalid` when the file cannot be read or does not fit the member.
#[allow(clippy::too_many_arguments)]
pub fn read_file(
    registry: &Registry,
    p: &Portfolio,
    member_pan: Option<&str>,
    rates: Option<&MonthlyRates>,
    source: &str,
    format: &str,
    file: &[u8],
    member_id: Option<i64>,
    subject: Option<&str>,
    mut options: ImportOptions,
) -> ServiceResult<ImportResult> {
    // The pipeline checks these too; here they come before anything reads the file.
    if file.len() > dhan_importers::MAX_FILE_BYTES {
        return Err(ServiceError::Invalid(
            "The file is too large: at most 32 MB".into(),
        ));
    }
    if options
        .user_inputs
        .as_ref()
        .is_some_and(|u| u.len() > dhan_importers::MAX_USER_INPUTS)
    {
        return Err(ServiceError::Invalid(
            "The text typed with the file is too large: at most 64 KB".into(),
        ));
    }
    let requested: Option<Source> = source.parse().ok();
    let mut inputs: Option<UsInputs> = None;
    if let (Some(s), Some(rates)) = (requested, rates)
        && is_us_source(s)
    {
        let filled = complete_inputs(
            s,
            file,
            options.user_inputs.as_deref(),
            rates,
            p,
            member_id,
            subject,
        )?;
        options.user_inputs.clone_from(&filled.user_inputs);
        inputs = Some(filled);
    }
    let known = known_txns(p);
    let dedup = StoreDeduplicator::new(&known);
    let mut result = Pipeline::new(registry, &dedup)
        .run(source, format, file, &options)
        .map_err(import_error)?;
    if matches!(
        result.source,
        Source::Cas | Source::Cdsl | Source::MfCentral
    ) {
        keep_members_rows(&mut result, member_pan)?;
        match_stored_rows(&mut result, p, member_id)?;
    }
    if has_trade_numbers(result.source) {
        warn_of_other_numbers(&mut result, p, member_id);
    }
    if source == "epf" {
        replace_epf_estimates(&mut result, p, member_id);
    }
    if result.source == Source::Nps {
        drop_stored_nps_rows(&mut result, p, member_id);
    }
    if result.deposit.is_some() {
        match_stored_deposit(&mut result, p, member_id);
    }
    if let Some(inputs) = inputs {
        result.ticker = inputs.ticker;
        result.warnings.extend(inputs.warnings);
        result.notes.extend(inputs.notes);
        if source != "ibkr" {
            compare_lots(p, &mut result, member_id);
        }
    }
    Ok(result)
}

/// The preview of a read file kept under `preview_id`.
pub fn preview_of(preview_id: String, result: &ImportResult) -> Preview {
    Preview {
        preview_id,
        new_count: result.transactions.len(),
        duplicate_count: result.duplicate_count,
        transactions: result
            .transactions
            .iter()
            .map(|t| TxnPreview {
                txn_id: t.txn_id.clone(),
                asset_name: t.asset_name.clone(),
                asset_type: t.asset_type,
                txn_type: t.txn_type,
                date: t.date,
                units: t.units,
                amount_inr: t.amount_inr,
                notes: t.notes.clone(),
                is_duplicate: false,
            })
            .collect(),
        warnings: result
            .warnings
            .iter()
            .chain(&result.notices)
            .cloned()
            .collect(),
        risks: Vec::new(),
        notes: Vec::new(),
    }
}

// ── Commit ───────────────────────────────────────────────────────────────────

fn scaled(value: Option<f64>, factor: f64) -> Option<f64> {
    #[allow(clippy::float_cmp)] // Python's `factor == 1.0`
    let same = factor == 1.0;
    value.map(|v| if same { v } else { py_round(v * factor, 6) })
}

fn paise_of(rupees: f64) -> ServiceResult<Paise> {
    Paise::from_rupees_f64(rupees).map_err(|_| {
        ServiceError::Invalid("An amount in the file is not a sensible number.".into())
    })
}

/// Keeps stored units in today's units when a statement brings a face-value change. Units
/// printed before a change are in old units: rows from the statement are scaled as they are
/// written, rows already stored once, when the change first arrives.
struct FaceValueChanges<'a> {
    from_file: HashMap<Option<&'a str>, Vec<&'a ParsedTransaction>>,
    events: HashMap<i64, Splits>,
}

impl<'a> FaceValueChanges<'a> {
    fn new(result: &'a ImportResult) -> FaceValueChanges<'a> {
        let mut from_file: HashMap<Option<&str>, Vec<&ParsedTransaction>> = HashMap::new();
        for t in result
            .transactions
            .iter()
            .chain(result.superseded.iter().map(|(_, p)| p))
        {
            from_file.entry(t.isin.as_deref()).or_default().push(t);
        }
        FaceValueChanges {
            from_file,
            events: HashMap::new(),
        }
    }

    fn factor_for(
        &mut self,
        r: &mut dyn Repos,
        asset_id: i64,
        parsed: &ParsedTransaction,
    ) -> ServiceResult<f64> {
        if !self.events.contains_key(&asset_id) {
            let rows = r.txns_of_asset(asset_id)?;
            let stored = stored_splits(&rows)?;
            let file = self
                .from_file
                .get(&parsed.isin.as_deref())
                .map_or(&[][..], Vec::as_slice);
            let incoming = parsed_splits(file.iter().copied())?.without(&stored);
            for row in &rows {
                let factor = incoming.factor(row.date);
                #[allow(clippy::float_cmp)]
                if row.units.is_some_and(|u| u != 0.0) && factor != 1.0 {
                    let mut changed = row.row.clone();
                    changed.units = scaled(row.units, factor);
                    changed.price_per_unit = scaled(row.price_per_unit, 1.0 / factor);
                    r.update_txn(&changed)?;
                }
            }
            let mut all = stored;
            all.extend(&incoming);
            self.events.insert(asset_id, all);
        }
        Ok(self.events[&asset_id].factor(parsed.date))
    }
}

/// The holdings a commit matches against, kept in step with what it writes.
struct Holdings<'s> {
    member_id: Option<i64>,
    list: Vec<Stored<Asset>>,
    schemes: &'s SchemeList,
}

impl Holdings<'_> {
    fn latest_date(r: &mut dyn Repos, asset_id: i64) -> ServiceResult<Option<Date>> {
        Ok(r.txns_of_asset(asset_id)?.iter().map(|t| t.date).max())
    }

    fn save(&mut self, r: &mut dyn Repos, i: usize) -> ServiceResult<()> {
        r.update_asset(&self.list[i])?;
        Ok(())
    }

    /// Fills in a fund's scheme code and category from the AMFI list.
    fn apply_mf_scheme(&mut self, i: usize, isin: &str) -> bool {
        let Some(scheme) = (!isin.is_empty()).then(|| self.schemes.get(isin)).flatten() else {
            return false;
        };
        let a = &mut self.list[i].row;
        a.mfapi_scheme_code = Some(scheme.code.clone());
        if a.scheme_category.as_deref().is_none_or(str::is_empty) {
            a.scheme_category = Some(scheme.category.clone());
            a.asset_class = classify_mf(Some(&scheme.category));
        }
        true
    }

    fn matched(
        &mut self,
        r: &mut dyn Repos,
        p: &ParsedTransaction,
    ) -> ServiceResult<Option<usize>> {
        let mf = p.asset_type == AssetType::Mf;
        let id = p.asset_identifier.as_str();
        // By identifier (ISIN, scheme code).
        if !id.is_empty()
            && let Some(i) = self
                .list
                .iter()
                .position(|a| a.identifier.as_deref() == Some(id))
        {
            if mf
                && self.list[i]
                    .mfapi_scheme_code
                    .as_deref()
                    .is_none_or(str::is_empty)
                && self.apply_mf_scheme(i, id)
            {
                self.save(r, i)?;
            }
            return Ok(Some(i));
        }
        // A fund keeps its AMFI scheme code when its ISIN or name changes.
        if mf
            && let Some(code) = p.mfapi_scheme_code.as_deref().filter(|c| !c.is_empty())
            && let Some(i) = self
                .list
                .iter()
                .position(|a| a.mfapi_scheme_code.as_deref() == Some(code))
        {
            let latest = Self::latest_date(r, self.list[i].id)?;
            if latest.is_none_or(|l| p.date >= l) {
                self.list[i].row.identifier = Some(id.to_owned());
                self.save(r, i)?;
            }
            return Ok(Some(i));
        }
        // An NPS holding outlives its scheme's name, code and plan.
        if p.asset_type == AssetType::Nps
            && let Some(key) = scheme_key(&p.asset_name, None)
            && let Some(i) = self.list.iter().position(|a| {
                a.asset_type == AssetType::Nps
                    && scheme_key(&a.name, a.identifier.as_deref()).as_ref() == Some(&key)
            })
        {
            if plan(&self.list[i].name) != plan(&p.asset_name) {
                let latest = Self::latest_date(r, self.list[i].id)?;
                if latest.is_none_or(|l| p.date >= l) {
                    // Each plan has its own price, looked up by this name.
                    let a = &mut self.list[i].row;
                    a.name.clone_from(&p.asset_name);
                    a.identifier = Some(p.asset_name.clone());
                    self.save(r, i)?;
                }
            }
            return Ok(Some(i));
        }
        // By name.
        if let Some(i) = self.list.iter().position(|a| a.name == p.asset_name) {
            if mf
                && self.list[i]
                    .mfapi_scheme_code
                    .as_deref()
                    .is_none_or(str::is_empty)
                && self.apply_mf_scheme(i, id)
            {
                self.save(r, i)?;
            }
            return Ok(Some(i));
        }
        Ok(None)
    }

    /// The holding a row belongs to, made when there is none. With a member, only that
    /// member's holdings are looked at: two members can hold the same fund.
    fn find_or_create(&mut self, r: &mut dyn Repos, p: &ParsedTransaction) -> ServiceResult<i64> {
        if let Some(i) = self.matched(r, p)? {
            let a = &self.list[i];
            // Older imports could not read a wrapped scheme name and stored the ISIN.
            if p.asset_type == AssetType::Mf
                && a.identifier.as_deref() == Some(a.name.as_str())
                && a.identifier.as_deref() != Some(p.asset_name.as_str())
            {
                self.list[i].row.name.clone_from(&p.asset_name);
                self.save(r, i)?;
            }
            return Ok(self.list[i].id);
        }
        let mut class = default_class(p.asset_type);
        let mut code = None;
        let mut category = None;
        if p.asset_type == AssetType::Mf
            && !p.asset_identifier.is_empty()
            && let Some(s) = self.schemes.get(&p.asset_identifier)
        {
            code = Some(s.code.clone());
            category = Some(s.category.clone());
            class = classify_mf(Some(&s.category));
        }
        let created = r.create_asset(&Asset {
            id: 0,
            member_id: self.member_id,
            name: p.asset_name.clone(),
            identifier: Some(p.asset_identifier.clone()),
            mfapi_scheme_code: code,
            scheme_category: category,
            asset_type: p.asset_type,
            asset_class: class,
            currency: if matches!(p.asset_type, AssetType::StockUs | AssetType::Rsu) {
                "USD"
            } else {
                "INR"
            }
            .into(),
            is_active: true,
            notes: None,
        })?;
        let id = created.id;
        self.list.push(created);
        Ok(id)
    }
}

/// The class a new holding of a kind gets (`ASSET_CLASS_MAP`); a fund's comes from its
/// category.
fn default_class(t: AssetType) -> AssetClass {
    match t {
        AssetType::Nps | AssetType::Fd | AssetType::Rd | AssetType::Ppf | AssetType::Epf => {
            AssetClass::Debt
        }
        AssetType::Gold | AssetType::Sgb => AssetClass::Gold,
        AssetType::RealEstate => AssetClass::RealEstate,
        _ => AssetClass::Equity,
    }
}

/// Brings a row stored by an earlier version in line with how it is read today.
fn refresh(
    r: &mut dyn Repos,
    row_id: i64,
    asset_id: i64,
    p: &ParsedTransaction,
    factor: f64,
) -> ServiceResult<()> {
    let Some(mut row) = r.txn(row_id)? else {
        return Err(ServiceError::NotFound(format!(
            "Transaction {row_id} not found"
        )));
    };
    let t = &mut row.row;
    t.txn_id.clone_from(&p.txn_id);
    t.asset_id = asset_id;
    t.date = p.date;
    t.kind = p.txn_type;
    t.units = scaled(p.units, factor);
    t.price_per_unit = scaled(p.price_per_unit, 1.0 / factor);
    t.amount = paise_of(p.amount_inr)?;
    t.notes.clone_from(&p.notes);
    r.update_txn(&row)?;
    Ok(())
}

fn new_txn(asset_id: i64, p: &ParsedTransaction, factor: f64) -> ServiceResult<Txn> {
    Ok(Txn {
        id: 0,
        txn_id: p.txn_id.clone(),
        asset_id,
        kind: p.txn_type,
        date: p.date,
        units: scaled(p.units, factor),
        price_per_unit: scaled(p.price_per_unit, 1.0 / factor),
        forex_rate: p.forex_rate,
        amount: paise_of(p.amount_inr)?,
        charges: paise_of(p.charges_inr)?,
        lot_id: p.lot_id.clone(),
        notes: p.notes.clone(),
    })
}

/// Holdings a commit refreshes though it may add nothing to them: the funds on a statement
/// (their closing balance and status) and the deposit an advice is about.
fn also_touched(
    r: &mut dyn Repos,
    result: &ImportResult,
    member_id: Option<i64>,
) -> ServiceResult<Vec<i64>> {
    let mut ids = Vec::new();
    let cas = matches!(
        result.source,
        Source::Cas | Source::Cdsl | Source::MfCentral
    );
    if cas && let Some(m) = member_id {
        let isins: HashSet<&str> = result.snapshots.iter().map(|s| s.isin.as_str()).collect();
        let funds = r.assets(&AssetFilter {
            asset_type: Some(AssetType::Mf),
            member_ids: Some(vec![m]),
            ..AssetFilter::default()
        })?;
        ids.extend(
            funds
                .iter()
                .filter(|a| a.identifier.as_deref().is_some_and(|i| isins.contains(i)))
                .map(|a| a.id),
        );
    }
    if let Some(id) = result.deposit_asset_id
        && r.asset(id)?.is_some()
    {
        ids.push(id);
    }
    Ok(ids)
}

/// Saves a read file as one import batch, inside the caller's write: every row it changes
/// is recorded, so that it can be undone.
///
/// # Errors
/// When the store refuses it, or a stored row it corrects has gone; nothing is then saved.
pub fn commit(
    r: &mut dyn Repos,
    staged: &Staged,
    schemes: &SchemeList,
    corp: &CorpActions<'_>,
) -> ServiceResult<Committed> {
    let result = &staged.result;
    let member_id = staged.member_id;
    let mut done = Committed {
        skipped: result.duplicate_count,
        ..Committed::default()
    };
    r.start_tracking()?;
    let filter = AssetFilter {
        member_ids: member_id.map(|m| vec![m]),
        ..AssetFilter::default()
    };
    let mut list = r.assets(&filter)?;
    // A file imported for nobody fills only holdings of nobody's, never a member's (owner's
    // decision, migration log item 12; Python matched every member's).
    if member_id.is_none() {
        list.retain(|a| a.member_id.is_none());
    }
    let mut holdings = Holdings {
        member_id,
        list,
        schemes,
    };
    let cas = matches!(
        result.source,
        Source::Cas | Source::Cdsl | Source::MfCentral
    );
    let mut factors = cas.then(|| FaceValueChanges::new(result));
    // In the order first touched, as Python's dict.
    let mut touched: Vec<i64> = Vec::new();
    let mut touch = |id: i64| {
        if !touched.contains(&id) {
            touched.push(id);
        }
    };

    for (row_id, parsed) in &result.superseded {
        let asset_id = holdings.find_or_create(r, parsed)?;
        touch(asset_id);
        let factor = match factors.as_mut() {
            Some(f) => f.factor_for(r, asset_id, parsed)?,
            None => 1.0,
        };
        refresh(r, *row_id, asset_id, parsed, factor)?;
    }

    for parsed in &result.transactions {
        let attempt = (|| -> ServiceResult<bool> {
            let asset_id = holdings.find_or_create(r, parsed)?;
            touch(asset_id);
            // A second look: another row of the file, or another session, may have it.
            if r.txn_by_txn_id(&parsed.txn_id)?.is_some() {
                return Ok(false);
            }
            let factor = match factors.as_mut() {
                Some(f) => f.factor_for(r, asset_id, parsed)?,
                None => 1.0,
            };
            r.create_txn(&new_txn(asset_id, parsed, factor)?)?;
            Ok(true)
        })();
        match attempt {
            Ok(true) => done.inserted += 1,
            Ok(false) => done.skipped += 1,
            Err(e) => done.errors.push(e.to_string()),
        }
    }

    // An open lots file replaces the last one: its lots that are gone are removed. Not when
    // any row failed: a partial file must not delete.
    if done.errors.is_empty() {
        let p = r.portfolio()?;
        let stale: Vec<i64> = stale_open_lots(&p, result, member_id)
            .iter()
            .map(|t| t.id)
            .collect();
        for id in stale {
            match r.delete_txn(id) {
                Ok(()) => done.pruned += 1,
                Err(e) => {
                    done.errors.push(format!("prune failed: {e}"));
                    break;
                }
            }
        }
    }

    for id in also_touched(r, result, member_id)? {
        touch(id);
    }

    for id in touched {
        super::post::process(r, id, result, corp, corp.today)?;
    }

    let changes = r.take_changes()?;
    let batch = r.create_batch(
        &NewImportBatch {
            source: result.source.as_str().to_owned(),
            filename: staged.filename.clone().filter(|f| !f.is_empty()),
            member_id,
            period_start: result.period_start,
            period_end: result.period_end,
            inserted: i64::try_from(done.inserted).unwrap_or(i64::MAX),
            skipped: i64::try_from(done.skipped).unwrap_or(i64::MAX),
            pruned: i64::try_from(done.pruned).unwrap_or(i64::MAX),
        },
        &changes,
    )?;
    done.batch_id = Some(batch.id);
    Ok(done)
}
