//! Leaves out transactions already stored (`app/services/imports/deduplicator.py`).

use std::collections::HashSet;

use dhan_domain::TxnType;
use jiff::civil::Date;

use crate::result::{ImportResult, ParsedTransaction};

/// Takes out of a result the transactions that are already stored.
pub trait Deduplicator {
    /// The result without stored rows and without a second copy of a row in the same file;
    /// every other field kept.
    fn filter_duplicates(&self, result: ImportResult) -> ImportResult;
}

/// Deduplicates against a known set of IDs (`InMemoryDeduplicator`).
#[derive(Clone, Debug, Default)]
pub struct KnownIds {
    existing: HashSet<String>,
}

impl KnownIds {
    pub fn new(existing: HashSet<String>) -> KnownIds {
        KnownIds { existing }
    }
}

impl Deduplicator for KnownIds {
    fn filter_duplicates(&self, mut result: ImportResult) -> ImportResult {
        let all = std::mem::take(&mut result.transactions);
        let mut seen: HashSet<&str> = HashSet::new();
        let mut fresh = Vec::new();
        let mut duplicates = 0;
        for txn in &all {
            // A stored row, or the same row twice in one file (overlapping statement periods).
            if self.existing.contains(&txn.txn_id) || !seen.insert(&txn.txn_id) {
                duplicates += 1;
            } else {
                fresh.push(txn.clone());
            }
        }
        if duplicates > 0 {
            result
                .notices
                .push(format!("{duplicates} duplicate transaction(s) skipped"));
        }
        result.duplicate_count = duplicates;
        result.recognised = all
            .iter()
            .filter(|t| self.existing.contains(&t.txn_id))
            .cloned()
            .collect();
        result.all_txn_ids = all.iter().map(|t| t.txn_id.clone()).collect();
        result.period_start = all.iter().map(|t| t.date).min();
        result.period_end = all.iter().map(|t| t.date).max();
        result.transactions = fresh;
        result
    }
}

/// What a stored transaction found by its ID is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredTxn {
    pub date: Date,
    pub txn_type: TxnType,
}

/// Looks a transaction up by its ID among those stored.
pub trait StoredTxns {
    fn find(&self, txn_id: &str) -> Option<StoredTxn>;
}

/// Deduplicates against the stored transactions (`DBDeduplicator`).
#[derive(Clone, Debug)]
pub struct StoreDeduplicator<S> {
    store: S,
}

impl<S: StoredTxns> StoreDeduplicator<S> {
    pub fn new(store: S) -> StoreDeduplicator<S> {
        StoreDeduplicator { store }
    }

    /// Whether the row is stored under its former ID, which another trade may have had
    /// too: it counts only with the same date and type.
    fn stored_before(&self, txn: &ParsedTransaction) -> bool {
        txn.former_txn_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .and_then(|id| self.store.find(id))
            .is_some_and(|row| row.date == txn.date && row.txn_type == txn.txn_type)
    }
}

impl<S: StoredTxns> Deduplicator for StoreDeduplicator<S> {
    fn filter_duplicates(&self, result: ImportResult) -> ImportResult {
        let existing = result
            .transactions
            .iter()
            .filter(|t| self.store.find(&t.txn_id).is_some() || self.stored_before(t))
            .map(|t| t.txn_id.clone())
            .collect();
        KnownIds::new(existing).filter_duplicates(result)
    }
}
