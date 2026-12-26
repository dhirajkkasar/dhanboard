//! The portfolio view: every holding and what hangs off it, in one query per table.

use std::collections::HashMap;

use dhan_domain::Paise;
use dhan_ports::{Portfolio, PortfolioReads, Price, RepoResult};

use super::holdings::{ASSET, DEPOSIT, TXN, VALUATION, asset, deposit, txn, valuation};
use super::plans::{ALLOCATION, GOAL, allocation, goal};
use crate::sql::at;
use crate::store::Tx;

/// Rows of one asset after another, each group in the order the query gave.
fn by_asset<T>(rows: Vec<(i64, T)>) -> HashMap<i64, Vec<T>> {
    let mut out: HashMap<i64, Vec<T>> = HashMap::new();
    for (asset_id, row) in rows {
        out.entry(asset_id).or_default().push(row);
    }
    out
}

impl PortfolioReads for Tx<'_> {
    fn portfolio(&mut self) -> RepoResult<Portfolio> {
        let mut prices = HashMap::new();
        let assets = self.rows(
            &format!(
                "SELECT {ASSET}, price_inr, price_fetched_at, price_source, price_is_stale
                 FROM assets ORDER BY id"
            ),
            &[],
            |r| {
                let a = asset(r)?;
                if let Some(p) = r.get::<_, Option<i64>>(12)? {
                    prices.insert(
                        a.id,
                        Price {
                            price: Paise(p),
                            fetched_at: at(r, 13)?,
                            source: r.get(14)?,
                            is_stale: r.get(15)?,
                        },
                    );
                }
                Ok(a)
            },
        )?;
        let txns = self.rows(
            &format!("SELECT {TXN} FROM transactions ORDER BY asset_id, date DESC, id DESC"),
            &[],
            |r| Ok((r.get(2)?, txn(r)?)),
        )?;
        let valuations = self.rows(
            &format!("SELECT {VALUATION} FROM valuations ORDER BY asset_id, date DESC, id"),
            &[],
            |r| Ok((r.get(1)?, valuation(r)?)),
        )?;
        let deposits = self.rows(&format!("SELECT {DEPOSIT} FROM deposits"), &[], |r| {
            Ok((r.get(0)?, deposit(r)?))
        })?;
        let goals = self.rows(&format!("SELECT {GOAL} FROM goals ORDER BY id"), &[], goal)?;
        let allocations = self.rows(
            &format!("SELECT {ALLOCATION} FROM goal_allocations ORDER BY id"),
            &[],
            allocation,
        )?;
        let interest_rates = self.all_stored_rates()?.unwrap_or_default();
        Ok(Portfolio {
            assets,
            txns: by_asset(txns),
            valuations: by_asset(valuations),
            deposits: deposits.into_iter().collect(),
            prices,
            goals,
            allocations,
            interest_rates,
        })
    }
}
