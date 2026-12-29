//! Files imported by hand or from the mailbox: read, tried on a copy, kept for a commit, and
//! saved after a backup; past imports listed and undone. Ported from
//! `file_import_service.py`, `batch_service.py` and the orchestrator's `preview`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dhan_domain::{AssetType, TxnType};
use dhan_importers::{ImportOptions, ImportResult, Registry};
use dhan_ports::{
    AssetFilter, Backup, Clock, CorpActionFeed, ImportBatch, Portfolio, Store, Stored, TrialCopy,
};
use dhan_rules::SchemeList;
use jiff::civil::Date;

use super::commit::{Committed, Preview, PreviewStore, Staged, commit, preview_of, read_file};
use super::trial::{Assessment, assess};
use super::us::MonthlyRates;
use crate::corp_actions::{CorpActions, MAX_SYMBOLS, NoticeCache, looks_like_symbol};
use crate::error::{ServiceError, ServiceResult};

/// A file to read, with what came with it.
#[derive(Clone, Debug, Default)]
pub struct FileToRead<'a> {
    pub source: &'a str,
    pub format: &'a str,
    pub content: &'a [u8],
    pub member_id: Option<i64>,
    pub options: ImportOptions,
    /// The subject of the email the file came in; it can name the share.
    pub subject: Option<&'a str>,
}

pub struct ImportService<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
    registry: Registry,
    schemes: &'static SchemeList,
    previews: Arc<PreviewStore>,
    rates: Option<MonthlyRates>,
    feed: Arc<dyn CorpActionFeed>,
    backup: Arc<dyn Backup>,
}

impl<S> std::fmt::Debug for ImportService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportService").finish_non_exhaustive()
    }
}

const NOT_TRIED: &str =
    "It could not be tried on a copy first, so what it would change is not known.";

impl<S: Store + TrialCopy> ImportService<S> {
    /// Where the holdings are kept.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// With every importer, the bundled scheme list, and the given outside services.
    pub fn new(
        store: Arc<S>,
        clock: Arc<dyn Clock>,
        rates: Option<MonthlyRates>,
        feed: Arc<dyn CorpActionFeed>,
        backup: Arc<dyn Backup>,
    ) -> ImportService<S> {
        ImportService {
            store,
            clock,
            registry: Registry::standard(),
            schemes: SchemeList::bundled(),
            previews: Arc::new(PreviewStore::default()),
            rates,
            feed,
            backup,
        }
    }

    /// Keeps previews in `previews`, which outlives this service: a server makes one service
    /// a request, and a file previewed in one is saved in the next.
    #[must_use]
    pub fn keeping(mut self, previews: Arc<PreviewStore>) -> ImportService<S> {
        self.previews = previews;
        self
    }

    /// Reads a file and matches it against what is stored; nothing is kept.
    ///
    /// # Errors
    /// `UnknownImporter`; `NotFound` for an unknown member; `Invalid` when the file cannot be
    /// read or does not fit.
    pub(crate) fn read(&self, file: &FileToRead<'_>) -> ServiceResult<Staged> {
        let (p, pan) = self.store.read(|r| -> ServiceResult<_> {
            let pan = match file.member_id {
                Some(m) => Some(
                    r.member(m)?
                        .ok_or_else(|| ServiceError::NotFound(format!("Member {m} not found")))?
                        .pan
                        .as_str()
                        .to_owned(),
                ),
                None => None,
            };
            Ok((r.portfolio()?, pan))
        })?;
        let result = read_file(
            &self.registry,
            &p,
            pan.as_deref(),
            self.rates.as_ref(),
            file.source,
            file.format,
            file.content,
            file.member_id,
            file.subject,
            file.options.clone(),
        )?;
        let notices = Arc::new(NoticeCache::default());
        self.read_notices(&p, &result, file.member_id, &notices);
        Ok(Staged {
            result,
            member_id: file.member_id,
            filename: Some(file.options.filename.clone()),
            notices,
        })
    }

    /// Reads the corporate action notices of the shares a file touches, before any write,
    /// so that the commit and its trial need no network call while they hold the store.
    /// Rows of one security (by ISIN) share their names and first purchase, as the commit
    /// puts them in one holding; only names that can be NSE symbols are asked about.
    fn read_notices(
        &self,
        p: &Portfolio,
        result: &ImportResult,
        member_id: Option<i64>,
        cache: &NoticeCache,
    ) {
        let today = self.clock.today();
        let buys = |k: TxnType| matches!(k, TxnType::Buy | TxnType::Sip | TxnType::Vest);
        let held = super::holdings_for(p, member_id);
        // A holding's first purchase, worked out once.
        let first: HashMap<i64, Date> = held
            .iter()
            .filter_map(|a| {
                p.txns_of(a.id)
                    .iter()
                    .filter(|t| buys(t.kind))
                    .map(|t| t.date)
                    .min()
                    .map(|d| (a.id, d))
            })
            .collect();
        // Groups of rows: by ISIN where there is one, else by name.
        let mut groups: HashMap<&str, (HashSet<&str>, Option<Date>)> = HashMap::new();
        for t in result
            .transactions
            .iter()
            .chain(result.superseded.iter().map(|(_, t)| t))
            .filter(|t| {
                matches!(
                    t.asset_type,
                    AssetType::StockIn | AssetType::StockUs | AssetType::Rsu
                )
            })
        {
            let key = if t.asset_identifier.is_empty() {
                t.asset_name.as_str()
            } else {
                t.asset_identifier.as_str()
            };
            let g = groups.entry(key).or_default();
            g.0.insert(t.asset_name.as_str());
            if buys(t.txn_type) {
                g.1 = Some(g.1.map_or(t.date, |d| d.min(t.date)));
            }
        }
        let mut wanted: BTreeMap<String, Date> = BTreeMap::new();
        for (key, (names, mut from)) in groups {
            let mut symbols: HashSet<&str> = names.clone();
            for a in &held {
                let same_id = a
                    .identifier
                    .as_deref()
                    .is_some_and(|i| !i.is_empty() && i == key);
                if same_id || names.contains(a.name.as_str()) {
                    symbols.insert(a.name.as_str());
                    if let Some(d) = first.get(&a.id) {
                        from = Some(from.map_or(*d, |f| f.min(*d)));
                    }
                }
            }
            let Some(from) = from else { continue };
            for s in symbols.into_iter().filter(|s| looks_like_symbol(s)) {
                let e = wanted.entry(s.to_owned()).or_insert(from);
                *e = (*e).min(from);
            }
        }
        for (symbol, from) in wanted.into_iter().take(MAX_SYMBOLS) {
            cache.fetch(self.feed.as_ref(), &symbol, from, today);
        }
    }

    fn corp<'a>(&'a self, notices: &'a NoticeCache) -> CorpActions<'a> {
        CorpActions {
            feed: self.feed.as_ref(),
            cache: notices,
            today: self.clock.today(),
        }
    }

    /// Commits a read file on a copy of the data and says what it showed; nothing real
    /// changes.
    ///
    /// # Errors
    /// When the copy cannot be made or the import fails on it.
    pub fn try_on_copy(&self, staged: &Staged) -> ServiceResult<(Committed, Assessment)> {
        let copy = self.store.trial_copy()?;
        let done = copy.write(|r| commit(r, staged, self.schemes, &self.corp(&staged.notices)))?;
        let batch_id = done.batch_id.unwrap_or(0);
        let found = copy.read(|r| {
            Ok::<_, ServiceError>(assess(r, &staged.result, batch_id, staged.member_id)?)
        })?;
        Ok((done, found))
    }

    /// Reads a file and tries it on a copy. What the trial doubts comes back as `risks`;
    /// a file with risks is saved only when they are accepted.
    ///
    /// # Errors
    /// `UnknownImporter`, or `Invalid` when the file cannot be read or does not fit.
    pub fn preview(&self, file: &FileToRead<'_>) -> ServiceResult<Preview> {
        self.preview_doubting(file, None)
    }

    /// [`preview`](Self::preview), with a doubt the caller already has as its first risk.
    pub(super) fn preview_doubting(
        &self,
        file: &FileToRead<'_>,
        doubt: Option<String>,
    ) -> ServiceResult<Preview> {
        let mut staged = self.read(file)?;
        let (found, notes): (Vec<String>, _) = if let Ok((done, found)) = self.try_on_copy(&staged)
        {
            (
                done.errors.into_iter().chain(found.doubts).collect(),
                found.notes,
            )
        } else {
            let mut risks = staged.result.warnings.clone();
            risks.push(NOT_TRIED.into());
            (risks, Vec::new())
        };
        let risks: Vec<String> = doubt.into_iter().chain(found).collect();
        staged.result.risks.clone_from(&risks);
        let mut preview = preview_of(String::new(), &staged.result);
        preview.preview_id = self.previews.put(staged);
        preview.risks = risks;
        preview.notes = notes;
        Ok(preview)
    }

    /// What a kept read will commit; `None` when unknown or expired.
    pub fn pending(&self, preview_id: &str) -> Option<Arc<Staged>> {
        self.previews.get(preview_id)
    }

    /// Saves a kept read after a backup; `None` when it is unknown or expired.
    ///
    /// # Errors
    /// `NeedsConfirmation` for risks not accepted; `Failed` when the backup fails, and
    /// nothing is then saved.
    pub fn commit(&self, preview_id: &str, accept_risks: bool) -> ServiceResult<Option<Committed>> {
        // Taken out while it is saved, so a second commit of it at the same time finds
        // nothing; put back when nothing was saved.
        let Some((staged, kept_at)) = self.previews.take(preview_id) else {
            return Ok(None);
        };
        let put_back = |e: ServiceError| {
            self.previews
                .put_back(preview_id, Arc::clone(&staged), kept_at);
            e
        };
        if !staged.result.risks.is_empty() && !accept_risks {
            return Err(put_back(ServiceError::NeedsConfirmation(
                staged.result.risks.join(" "),
            )));
        }
        self.backup.take().map_err(|_| {
            put_back(ServiceError::BackupFailed(
                "The backup before saving failed, so nothing was saved.".into(),
            ))
        })?;
        let done = self.commit_staged(&staged).map_err(put_back)?;
        Ok(Some(done))
    }

    /// Saves a read without a backup or a look at its risks: for callers that did both.
    ///
    /// # Errors
    /// When the store refuses it; nothing is then saved.
    pub(crate) fn commit_staged(&self, staged: &Staged) -> ServiceResult<Committed> {
        self.store
            .write(|r| commit(r, staged, self.schemes, &self.corp(&staged.notices)))
    }

    /// Saves a read without a backup, or nothing at all when the import reports errors:
    /// `Ok(Err(errors))` then, with nothing written.
    ///
    /// # Errors
    /// When the store refuses it.
    pub(crate) fn commit_or_nothing(
        &self,
        staged: &Staged,
    ) -> ServiceResult<Result<Committed, Vec<String>>> {
        enum Stop {
            Errors(Vec<String>),
            Service(ServiceError),
        }
        impl From<dhan_ports::RepoError> for Stop {
            fn from(e: dhan_ports::RepoError) -> Stop {
                Stop::Service(e.into())
            }
        }
        let corp = self.corp(&staged.notices);
        let done = self.store.write(|r| {
            let done = commit(r, staged, self.schemes, &corp).map_err(Stop::Service)?;
            if done.errors.is_empty() {
                Ok(done)
            } else {
                Err(Stop::Errors(done.errors))
            }
        });
        match done {
            Ok(done) => Ok(Ok(done)),
            Err(Stop::Errors(errors)) => Ok(Err(errors)),
            Err(Stop::Service(e)) => Err(e),
        }
    }

    /// Past imports, newest first.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn batches(&self, member_ids: Option<&[i64]>) -> ServiceResult<Vec<Stored<ImportBatch>>> {
        Ok(self.store.read(|r| r.batches(member_ids))?)
    }

    /// Puts back every row an import changed, or refuses and changes nothing.
    ///
    /// # Errors
    /// `NotFound`, or `Conflict` when it was undone, added nothing, or later changes rest on it.
    pub fn undo(&self, batch_id: i64) -> ServiceResult<Stored<ImportBatch>> {
        self.store.write(|r| {
            let batch = r
                .batch(batch_id)?
                .ok_or_else(|| ServiceError::NotFound(format!("Import #{batch_id} not found")))?;
            if batch.undone_at.is_some() {
                return Err(ServiceError::Conflict(format!("Import #{batch_id} has already been undone.")));
            }
            if batch.changes.is_empty() {
                return Err(ServiceError::Conflict(format!(
                    "Import #{batch_id} added nothing, so there is nothing to undo."
                )));
            }
            let later = r.later_on_same_assets(&batch)?;
            if !later.is_empty() {
                let names: Vec<String> = later.iter().rev().map(|i| format!("#{i}")).collect();
                return Err(ServiceError::Conflict(format!(
                    "Later imports changed the same holdings. Undo these first: {}.",
                    names.join(", ")
                )));
            }
            if r.changed_since(&batch)? {
                return Err(ServiceError::Conflict(format!(
                    "The holdings from import #{batch_id} were changed afterwards, so undoing it would lose those changes."
                )));
            }
            r.undo_batch(&batch)?;
            Ok(r.batch(batch_id)?.unwrap_or(batch))
        })
    }

    /// Applies the corporate actions of every listed Indian share, sold ones too: notices
    /// are read first, then written in one go.
    ///
    /// # Errors
    /// When the store refuses it.
    pub fn corp_actions_all(&self) -> ServiceResult<crate::corp_actions::CorpResult> {
        let shares = self.store.read(|r| {
            r.assets(&AssetFilter {
                asset_type: Some(AssetType::StockIn),
                ..AssetFilter::default()
            })
        })?;
        self.corp_actions_of(&shares.iter().map(|a| a.id).collect::<Vec<_>>())
    }

    /// Applies one share's corporate actions.
    ///
    /// # Errors
    /// `NotFound`; `Invalid` for a holding that is not a listed Indian share.
    pub fn corp_actions_one(
        &self,
        asset_id: i64,
    ) -> ServiceResult<crate::corp_actions::CorpResult> {
        let asset = self
            .store
            .read(|r| r.asset(asset_id))?
            .ok_or_else(|| ServiceError::NotFound(format!("Asset {asset_id} not found")))?;
        if asset.asset_type != AssetType::StockIn {
            return Err(ServiceError::Invalid(
                "Corp actions only apply to STOCK_IN assets".into(),
            ));
        }
        self.corp_actions_of(&[asset_id])
    }

    fn corp_actions_of(&self, ids: &[i64]) -> ServiceResult<crate::corp_actions::CorpResult> {
        let today = self.clock.today();
        let cache = NoticeCache::default();
        let p = self.store.read(|r| r.portfolio())?;
        // Shares of the same name are asked about once, from the earliest purchase.
        let mut wanted: BTreeMap<&str, Date> = BTreeMap::new();
        for id in ids {
            if let Some(a) = p.asset(*id)
                && let Some(from) = crate::corp_actions::first_purchase(p.txns_of(a.id))
            {
                let e = wanted.entry(a.name.as_str()).or_insert(from);
                *e = (*e).min(from);
            }
        }
        for (symbol, from) in wanted {
            cache.fetch(self.feed.as_ref(), symbol, from, today);
        }
        let corp = self.corp(&cache);
        self.store.write(|r| {
            let mut total = crate::corp_actions::CorpResult::default();
            for id in ids {
                if let Some(a) = r.asset(*id)? {
                    // A notice Python fails on fails the whole job, as there.
                    total.add(&corp.process_asset(r, &a)?);
                }
            }
            Ok::<_, ServiceError>(total)
        })
    }
}
