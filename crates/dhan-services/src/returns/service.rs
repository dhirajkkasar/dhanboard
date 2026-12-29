//! Returns as the pages ask for them: each read once from the store. Ported from
//! `returns_service.py` and `portfolio_returns_service.py`.

use std::sync::Arc;

use dhan_domain::AssetType;
use dhan_engine::{LotMatch, TrackedHolding, check_targets};
use dhan_ports::{AllocationPlan, Clock, Portfolio, Store};
use dhan_rules::{SchemeList, TaxRules};
use serde::Serialize;

use super::portfolio::{self, Allocation, BreakdownRow, HoldingsPage, Mover, Overview};
use super::{AssetReturns, Context, Holding, OpenLotRow, ReturnsError, strategy};
use crate::error::{ServiceError, ServiceResult};

/// Why a holding's figures cannot be worked out, in words that quote nothing stored (a lot
/// ID or a row number would mean nothing to the reader, and may be long).
fn unworkable(e: &ReturnsError) -> ServiceError {
    ServiceError::Unworkable(
        match e {
            ReturnsError::Lots(_) => {
                "This holding's purchases and sales do not add up to lots: check their units."
            }
            ReturnsError::NoAnswer(_) => {
                "This holding's figures cannot be worked out: check its dates, rate and amounts."
            }
        }
        .into(),
    )
}

/// Everything the overview screen shows, worked out from one read of the store.
#[derive(Clone, Debug, PartialEq)]
pub struct PortfolioPage {
    pub overview: Overview,
    pub breakdown: Vec<BreakdownRow>,
    pub allocation: Allocation,
    pub gainers: Vec<Mover>,
    pub losers: Vec<Mover>,
}

/// A page of a holding's open lots.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LotsPage {
    pub items: Vec<OpenLotRow>,
    pub total: usize,
    pub page: usize,
    pub size: usize,
}

pub struct ReturnsService<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
    rules: &'static TaxRules,
    schemes: &'static SchemeList,
}

impl<S> std::fmt::Debug for ReturnsService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReturnsService").finish_non_exhaustive()
    }
}

impl<S: Store> ReturnsService<S> {
    /// With the tax rules and scheme list built into the app.
    pub fn new(store: Arc<S>, clock: Arc<dyn Clock>) -> ReturnsService<S> {
        ReturnsService {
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

    /// Runs `work` on one asset of the portfolio.
    fn with_asset<T>(
        &self,
        asset_id: i64,
        work: impl FnOnce(&Holding<'_>, &Context<'_>) -> ServiceResult<T>,
    ) -> ServiceResult<T> {
        let p = self.portfolio()?;
        let asset = p
            .asset(asset_id)
            .ok_or_else(|| ServiceError::NotFound(format!("Asset {asset_id} not found")))?;
        work(&Holding::of(&p, asset), &self.context())
    }

    /// One holding's returns.
    ///
    /// # Errors
    /// `NotFound` for an unknown asset; `Unworkable` when its figures have no answer.
    pub fn asset_returns(&self, asset_id: i64) -> ServiceResult<AssetReturns> {
        self.with_asset(asset_id, |h, cx| {
            strategy(h.asset.asset_type)
                .compute(h, cx)
                .map_err(|e| unworkable(&e))
        })
    }

    /// Every holding's returns, open and closed; one whose figures have no answer is left out.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn all_returns(&self) -> ServiceResult<Vec<AssetReturns>> {
        let p = self.portfolio()?;
        let cx = self.context();
        Ok(p.assets
            .iter()
            .filter_map(|a| {
                strategy(a.asset_type)
                    .compute(&Holding::of(&p, a), &cx)
                    .ok()
            })
            .collect())
    }

    /// A page of a holding's open lots, `page` counted from 1.
    ///
    /// # Errors
    /// `NotFound` for an unknown asset; `Unworkable` when its lots cannot be built.
    pub fn asset_lots(&self, asset_id: i64, page: usize, size: usize) -> ServiceResult<LotsPage> {
        let lots = self.with_asset(asset_id, |h, cx| {
            strategy(h.asset.asset_type)
                .open_lots(h, cx)
                .map_err(|e| unworkable(&e))
        })?;
        // Python slices [-size:0] for page 0: nothing.
        let start = if page == 0 {
            lots.len()
        } else {
            page.saturating_sub(1).saturating_mul(size).min(lots.len())
        };
        let end = start.saturating_add(size).min(lots.len());
        Ok(LotsPage {
            total: lots.len(),
            items: lots[start..end].to_vec(),
            page,
            size,
        })
    }

    /// A holding's open lots and each sale matched against the lots it closed.
    ///
    /// # Errors
    /// `NotFound` for an unknown asset; `Unworkable` when its lots cannot be built.
    pub fn lots_and_sales(&self, asset_id: i64) -> ServiceResult<(Vec<OpenLotRow>, Vec<LotMatch>)> {
        self.with_asset(asset_id, |h, cx| {
            let s = strategy(h.asset.asset_type);
            Ok((
                s.open_lots(h, cx).map_err(|e| unworkable(&e))?,
                s.matched_sells(h).map_err(|e| unworkable(&e))?,
            ))
        })
    }

    /// # Errors
    /// When the store cannot be read.
    pub fn holdings(
        &self,
        member_ids: Option<&[i64]>,
        asset_types: Option<&[AssetType]>,
    ) -> ServiceResult<HoldingsPage> {
        let p = self.portfolio()?;
        Ok(portfolio::holdings_page(
            &p,
            &self.context(),
            member_ids,
            asset_types,
        ))
    }

    /// A retirement plan from the open holdings of these members, with `input`'s
    /// assumptions and the defaults for the rest.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn retirement(
        &self,
        member_ids: Option<&[i64]>,
        input: &super::retirement::RetirementInput,
    ) -> ServiceResult<super::retirement::Retirement> {
        let p = self.portfolio()?;
        Ok(super::retirement::retirement(
            &p,
            &self.context(),
            member_ids,
            input,
        ))
    }

    /// # Errors
    /// When the store cannot be read.
    pub fn breakdown(&self, member_ids: Option<&[i64]>) -> ServiceResult<Vec<BreakdownRow>> {
        let p = self.portfolio()?;
        Ok(portfolio::breakdown(&p, &self.context(), member_ids))
    }

    /// # Errors
    /// When the store cannot be read.
    pub fn tracked_holdings(
        &self,
        member_ids: Option<&[i64]>,
    ) -> ServiceResult<Vec<TrackedHolding>> {
        let p = self.portfolio()?;
        Ok(portfolio::tracked_holdings(&p, &self.context(), member_ids))
    }

    /// # Errors
    /// When the store cannot be read.
    pub fn allocation(&self, member_ids: Option<&[i64]>) -> ServiceResult<Allocation> {
        let (p, plan, members) = self.store.read(|r| {
            let members: Vec<i64> = r.members()?.iter().map(|m| m.id).collect();
            Ok::<_, ServiceError>((r.portfolio()?, r.allocation_plan()?, members))
        })?;
        Ok(portfolio::allocation_of(
            &p,
            &self.context(),
            member_ids,
            &plan,
            &members,
        ))
    }

    /// Saves the household's allocation targets.
    ///
    /// # Errors
    /// `Invalid` for a class that cannot have a target, a target outside 0 to 100, targets
    /// over 100 in all, or a range outside 1 to 20 points.
    pub fn save_targets(&self, plan: &AllocationPlan) -> ServiceResult<()> {
        let targets: Vec<(String, i64)> =
            plan.targets.iter().map(|(c, t)| (c.clone(), *t)).collect();
        if let Some(problem) = check_targets(&targets, plan.band_pts) {
            return Err(ServiceError::Invalid(problem));
        }
        self.store
            .write(|r| Ok::<_, ServiceError>(r.save_allocation_plan(plan)?))
    }

    /// The `n` open holdings with the best return and the `n` with the worst.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn movers(
        &self,
        n: usize,
        member_ids: Option<&[i64]>,
    ) -> ServiceResult<(Vec<Mover>, Vec<Mover>)> {
        let p = self.portfolio()?;
        Ok(portfolio::movers(&p, &self.context(), n, member_ids))
    }

    /// # Errors
    /// When the store cannot be read.
    pub fn overview(
        &self,
        member_ids: Option<&[i64]>,
        asset_types: Option<&[AssetType]>,
    ) -> ServiceResult<Overview> {
        let p = self.portfolio()?;
        Ok(portfolio::overview(
            &p,
            &self.context(),
            member_ids,
            asset_types,
        ))
    }

    /// The payments of these members' holdings (all with `None`), or of one holding, as the
    /// portfolio's XIRR takes them (money in negative), and what the open ones are worth today.
    ///
    /// # Errors
    /// `NotFound` for an unknown holding; `Unworkable` when its figures have no answer.
    pub fn money_moved(
        &self,
        member_ids: Option<&[i64]>,
        asset_id: Option<i64>,
    ) -> ServiceResult<(Vec<(jiff::civil::Date, f64)>, f64)> {
        let p = self.portfolio()?;
        if let Some(id) = asset_id {
            p.asset(id)
                .ok_or_else(|| ServiceError::NotFound(format!("Asset {id} not found")))?;
        }
        let cx = self.context();
        let all = portfolio::holdings(
            &p,
            &cx,
            if asset_id.is_some() { None } else { member_ids },
            None,
        );
        let chosen: Vec<_> = all
            .iter()
            .filter(|f| asset_id.is_none_or(|id| f.asset.id == id))
            .collect();
        if asset_id.is_some() && chosen.is_empty() {
            return Err(ServiceError::Unworkable(
                "This holding's figures cannot be worked out".into(),
            ));
        }
        let flows = chosen
            .iter()
            .flat_map(|f| f.cashflows.iter().copied())
            .collect();
        let value = dhan_domain::py_sum(
            chosen
                .iter()
                .filter(|f| f.asset.is_active)
                .map(|f| f.returns.current_value.unwrap_or(0.0)),
        );
        Ok((flows, value))
    }

    /// The overview, breakdown, allocation and the `n` best and worst holdings, of the members
    /// given; `asset_types` narrows the overview alone, as Python's pages did.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn page(
        &self,
        member_ids: Option<&[i64]>,
        asset_types: Option<&[AssetType]>,
        n: usize,
    ) -> ServiceResult<PortfolioPage> {
        let (p, plan, members) = self.store.read(|r| {
            let members: Vec<i64> = r.members()?.iter().map(|m| m.id).collect();
            Ok::<_, ServiceError>((r.portfolio()?, r.allocation_plan()?, members))
        })?;
        let cx = self.context();
        let (gainers, losers) = portfolio::movers(&p, &cx, n, member_ids);
        Ok(PortfolioPage {
            overview: portfolio::overview(&p, &cx, member_ids, asset_types),
            breakdown: portfolio::breakdown(&p, &cx, member_ids),
            allocation: portfolio::allocation_of(&p, &cx, member_ids, &plan, &members),
            gainers,
            losers,
        })
    }
}
