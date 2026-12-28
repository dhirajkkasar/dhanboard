//! The monthly EPF contribution, filled in until a passbook confirms it. Ported from
//! `app/services/epf_auto_contrib_service.py`.
//!
//! For each open EPF holding, the months after the last employee share up to last month are
//! filled with that month's employee, employer and pension shares. A filled month is an
//! estimate, marked by a lot ID that starts `auto-`. When a passbook confirms other amounts
//! (a raise, another pension share), the estimates after its last month are made again from
//! the latest amounts it confirmed. Only contributions are filled; interest and transfers
//! come from passbooks or are typed in.

use std::collections::BTreeSet;
use std::sync::Arc;

use dhan_domain::{AssetType, Paise, Txn, TxnType};
use dhan_importers::epf_txn_id;
use dhan_ports::{AssetFilter, Clock, Repos, Store, Stored};
use jiff::civil::Date;
use serde::Serialize;

use crate::{ServiceError, ServiceResult};

/// The start of the lot ID of a month filled here.
pub const ESTIMATE: &str = "auto-";
/// The import source of an EPF passbook.
const PASSBOOK: &str = "epf_pdf";

const EMPLOYEE: &str = "Employee Share";
const EMPLOYER: &str = "Employer Share";
const PENSION: &str = "Pension Contribution (EPS)";

/// What a fill did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct EpfFill {
    pub assets_checked: usize,
    pub assets_updated: usize,
    /// Months that got a row, with or without a pension share.
    pub months_inserted: usize,
}

pub struct EpfFillService<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
}

impl<S> std::fmt::Debug for EpfFillService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EpfFillService").finish_non_exhaustive()
    }
}

impl<S: Store> EpfFillService<S> {
    pub fn new(store: Arc<S>, clock: Arc<dyn Clock>) -> EpfFillService<S> {
        EpfFillService { store, clock }
    }

    /// Fills each open EPF holding up to the end of last month, in one write.
    ///
    /// # Errors
    /// When the store cannot be read or written; nothing is kept then.
    pub fn fill(&self) -> ServiceResult<EpfFill> {
        self.fill_on(self.clock.today())
    }

    /// As [`EpfFillService::fill`], as if today were `today`.
    ///
    /// # Errors
    /// When the store cannot be read or written; nothing is kept then.
    pub fn fill_on(&self, today: Date) -> ServiceResult<EpfFill> {
        // This month's contribution may not have been made yet.
        let up_to = if today.month() == 1 {
            (today.year() - 1, 12)
        } else {
            (today.year(), today.month() - 1)
        };
        self.store.write(|r| {
            let assets = r.assets(&AssetFilter {
                asset_type: Some(AssetType::Epf),
                active: Some(true),
                ..AssetFilter::default()
            })?;
            let mut done = EpfFill {
                assets_checked: assets.len(),
                ..EpfFill::default()
            };
            for asset in assets {
                let asset = asset.row;
                drop_outdated_estimates(r, asset.id)?;
                // Rows are named by the EPF account, as the passbook importer names them; a
                // holding with none is named by itself, so two such holdings with the same
                // amounts are both filled (owner's decision, migration log item 19).
                let identifier = asset
                    .identifier
                    .clone()
                    .filter(|i| !i.trim().is_empty())
                    .unwrap_or_else(|| format!("asset-{}", asset.id));
                let months = fill_asset(r, asset.id, &identifier, up_to)?;
                if months > 0 {
                    done.assets_updated += 1;
                    done.months_inserted += months;
                }
            }
            Ok::<_, ServiceError>(done)
        })
    }
}

fn contributions(r: &mut dyn Repos, asset_id: i64) -> ServiceResult<Vec<Txn>> {
    // Oldest first, and on one day in the order saved, as Python's queries read them.
    let mut rows: Vec<Txn> = r
        .txns_of_asset(asset_id)?
        .into_iter()
        .map(|t: Stored<Txn>| t.row)
        .filter(|t| t.kind == TxnType::Contribution)
        .collect();
    rows.sort_by_key(|t| (t.date, t.id));
    Ok(rows)
}

fn is_estimate(t: &Txn) -> bool {
    t.lot_id.as_deref().is_some_and(|l| l.starts_with(ESTIMATE))
}

/// Removes the estimates after the last passbook when they differ from its last month; the
/// fill then makes them again.
fn drop_outdated_estimates(r: &mut dyn Repos, asset_id: i64) -> ServiceResult<()> {
    let Some(confirmed) = r.latest_period_end(asset_id, PASSBOOK)? else {
        return Ok(());
    };
    let rows: Vec<Txn> = contributions(r, asset_id)?
        .into_iter()
        .filter(|t| !t.notes.as_deref().unwrap_or("").starts_with("Transfer In"))
        .collect();
    let last = rows
        .iter()
        .filter(|t| t.date <= confirmed)
        .map(|t| t.date)
        .max();
    let shares = |day: Option<Date>, only_estimates: bool| -> BTreeSet<(Option<String>, Paise)> {
        rows.iter()
            .filter(|t| Some(t.date) == day && (!only_estimates || is_estimate(t)))
            .map(|t| (t.notes.clone(), t.amount))
            .collect()
    };
    let latest = shares(last, false);
    let estimates: Vec<&Txn> = rows
        .iter()
        .filter(|t| t.date > confirmed && is_estimate(t))
        .collect();
    let months: BTreeSet<Date> = estimates.iter().map(|t| t.date).collect();
    if months.iter().any(|m| shares(Some(*m), true) != latest) {
        for t in &estimates {
            r.delete_txn(t.id)?;
        }
    }
    Ok(())
}

/// Fills the months after the last employee share up to `up_to`; the months that got a row.
/// Python counted rows over three, so months without a pension share were undercounted
/// (migration log item 19).
fn fill_asset(
    r: &mut dyn Repos,
    asset_id: i64,
    identifier: &str,
    up_to: (i16, i8),
) -> ServiceResult<usize> {
    let rows = contributions(r, asset_id)?;
    let note = |t: &Txn, n: &str| t.notes.as_deref() == Some(n);
    // The latest employee share; on that day the last saved, as SQLite reads Python's
    // `ORDER BY date DESC` backwards along its (asset, date) index.
    let Some(last) = rows
        .iter()
        .filter(|t| note(t, EMPLOYEE))
        .max_by_key(|t| (t.date, t.id))
    else {
        return Ok(0);
    };
    if (last.date.year(), last.date.month()) >= up_to {
        return Ok(0);
    }
    let same_month = |n: &str| {
        rows.iter()
            .find(|t| {
                note(t, n)
                    && (t.date.year(), t.date.month()) == (last.date.year(), last.date.month())
            })
            .map(|t| t.amount)
    };
    let employee = last.amount;
    let employer = same_month(EMPLOYER).unwrap_or(employee);
    let pension = same_month(PENSION).unwrap_or(Paise(0));

    let mut months = 0;
    let mut month = last.date.first_of_month();
    loop {
        month = month
            .checked_add(jiff::Span::new().months(1))
            .map_err(|e| ServiceError::Invalid(e.to_string()))?;
        if (month.year(), month.month()) > up_to {
            break;
        }
        let key = format!("{:02}{}", month.month(), month.year());
        let day = month.last_of_month();
        let mut filled = false;
        for (tag, amount, notes) in [
            ("CONTRIB_EMP", employee, EMPLOYEE),
            ("CONTRIB_ER", employer, EMPLOYER),
            ("CONTRIB_EPS", pension, PENSION),
        ] {
            if tag == "CONTRIB_EPS" && amount == Paise(0) {
                continue;
            }
            let txn_id = epf_txn_id(&[identifier, tag, &key, &amount.0.abs().to_string()]);
            if r.txn_by_txn_id(&txn_id)?.is_some() {
                continue;
            }
            let lot: String = uuid::Uuid::new_v4().simple().to_string()[..31].to_owned();
            r.create_txn(&Txn {
                id: 0,
                txn_id,
                asset_id,
                kind: TxnType::Contribution,
                date: day,
                units: None,
                price_per_unit: None,
                forex_rate: None,
                amount,
                charges: Paise(0),
                lot_id: Some(format!("{ESTIMATE}{lot}")),
                notes: Some(notes.into()),
            })?;
            filled = true;
        }
        months += usize::from(filled);
    }
    Ok(months)
}
