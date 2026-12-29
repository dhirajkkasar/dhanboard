//! What is typed in by hand: members, holdings, transactions, valuations, deposit terms,
//! goals, family information cards; and the checks on it, interest rates and net worth
//! snapshots. The functions take the repositories, so that the caller decides what one
//! write holds; [`RecordsService`] runs those that need today's date or the portfolio.

mod goals;
mod holdings;
mod rules;

use std::sync::Arc;

use dhan_ports::{Clock, Portfolio, Store};
use dhan_rules::{SchemeList, TaxRules};
use jiff::civil::Date;

pub use goals::{
    GoalInput, GoalView, HoldingShares, ProjectionView, ShareView, create_goal, delete_goal,
    goal_view, goal_views, share_out, try_projection, update_goal,
};
pub use holdings::{
    AssetChange, DepositChange, GoalRef, NewAsset, NewDeposit, NewTxn, PAGE_SIZES, TxnChange,
    asset_with_goals, check_stored_terms, close_asset, create_asset, create_deposit, create_member,
    create_txn, create_valuation, delete_asset, delete_txn, delete_valuation, deposit, list_assets,
    mark_matured, settle, signed_paise, txn_id_for, txns_page, update_asset, update_deposit,
    update_txn, valuations,
};
pub use rules::{
    CardChange, CardInput, CardView, EntryRule, EntryRules, IMPORTABLE, LoanRow, NetWorthDay, card,
    cards, create_card, delete_card, interest_rate_on, interest_rates, loans, missing, net_worth,
    snapshot_day, snapshots_for, update_card,
};

use crate::error::ServiceResult;
use crate::returns::Context;

/// A field of a change that can also be emptied: not sent, sent as null, or sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Patch<T> {
    #[default]
    Keep,
    Clear,
    Set(T),
}

impl<T> Patch<T> {
    pub const fn is_sent(&self) -> bool {
        !matches!(self, Patch::Keep)
    }

    /// The value sent, if one was.
    pub const fn value(&self) -> Option<&T> {
        match self {
            Patch::Set(v) => Some(v),
            _ => None,
        }
    }
}

/// The records that need today's date or the whole portfolio.
pub struct RecordsService<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
    rules: &'static TaxRules,
    schemes: &'static SchemeList,
}

impl<S> std::fmt::Debug for RecordsService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordsService").finish_non_exhaustive()
    }
}

impl<S: Store> RecordsService<S> {
    /// With the tax rules and scheme list built into the app.
    pub fn new(store: Arc<S>, clock: Arc<dyn Clock>) -> RecordsService<S> {
        RecordsService {
            store,
            clock,
            rules: TaxRules::bundled(),
            schemes: SchemeList::bundled(),
        }
    }

    fn context(&self) -> Context<'static> {
        Context {
            today: self.clock.today(),
            rules: self.rules,
            schemes: self.schemes,
        }
    }

    fn portfolio(&self) -> ServiceResult<Portfolio> {
        Ok(self.store.read(|r| r.portfolio())?)
    }

    /// Every goal with its progress.
    ///
    /// # Errors
    /// When the store cannot be read, or a projection has no answer.
    pub fn goals(&self) -> ServiceResult<Vec<GoalView>> {
        goal_views(&self.portfolio()?, &self.context())
    }

    /// One goal with its progress.
    ///
    /// # Errors
    /// `NotFound` for an unknown goal.
    pub fn goal(&self, id: i64) -> ServiceResult<GoalView> {
        let p = self.portfolio()?;
        let goal = p
            .goals
            .iter()
            .find(|g| g.id == id)
            .ok_or_else(|| crate::ServiceError::NotFound(format!("Goal {id} not found")))?;
        goal_view(&p, &self.context(), goal)
    }

    /// A goal's projection with other numbers.
    ///
    /// # Errors
    /// `NotFound` for an unknown goal.
    pub fn try_projection(
        &self,
        id: i64,
        monthly: f64,
        return_pct: f64,
    ) -> ServiceResult<ProjectionView> {
        try_projection(&self.portfolio()?, &self.context(), id, monthly, return_pct)
    }

    /// Saves today's totals, of each member (or of the household with no members), replacing
    /// any saved earlier today. The day is India's, as the Python app takes it.
    ///
    /// # Errors
    /// When the store refuses it.
    pub fn take_snapshot(&self) -> ServiceResult<Vec<dhan_ports::PortfolioSnapshot>> {
        let day = snapshot_day(self.clock.now());
        let cx = self.context();
        self.store.write(|r| {
            let members: Vec<i64> = r.members()?.iter().map(|m| m.id).collect();
            let p = r.portfolio()?;
            let rows = snapshots_for(&p, &cx, &members, day);
            for row in &rows {
                r.upsert_snapshot(row)?;
            }
            Ok(rows)
        })
    }

    /// Net worth by day, with the money put in by then.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn net_worth(
        &self,
        from: Option<Date>,
        to: Option<Date>,
        member_ids: Option<&[i64]>,
    ) -> ServiceResult<Vec<NetWorthDay>> {
        let (days, p) = self.store.read(|r| -> ServiceResult<_> {
            let days: Vec<_> = r
                .snapshot_totals(from, to, member_ids)?
                .into_iter()
                .map(|t| (t.date, t.total_value))
                .collect();
            Ok((days, r.portfolio()?))
        })?;
        if days.is_empty() {
            return Ok(Vec::new());
        }
        Ok(net_worth(
            &days,
            &crate::returns::portfolio::tracked_holdings(&p, &self.context(), member_ids),
        ))
    }

    /// Marks deposits past maturity as matured.
    ///
    /// # Errors
    /// When the store refuses it.
    pub fn mark_matured(&self) -> ServiceResult<usize> {
        let today = self.clock.today();
        self.store.write(|r| mark_matured(r, today))
    }
}
