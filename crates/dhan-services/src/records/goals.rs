//! Goals and the shares of holdings set aside for them. Ported from `goal_service.py`.

use std::collections::BTreeMap;

use dhan_domain::{AssetType, py_round};
use dhan_engine::project;
use dhan_ports::{Goal, GoalAllocation, Portfolio, Repos, Stored};
use jiff::Timestamp;
use jiff::civil::{Date, date};
use serde::Serialize;

use super::holdings::paise;
use crate::error::{ServiceError, ServiceResult};
use crate::returns::{Context, Holding, rupees, strategy};

fn invalid(msg: impl Into<String>) -> ServiceError {
    ServiceError::Invalid(msg.into())
}

fn goal_not_found(id: i64) -> ServiceError {
    ServiceError::NotFound(format!("Goal {id} not found"))
}

/// A goal as typed in, in rupees; `None` in a change keeps the stored value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GoalInput {
    pub name: Option<String>,
    pub target_amount_inr: Option<f64>,
    pub target_date: Option<Date>,
    pub monthly_contribution_inr: Option<f64>,
    pub assumed_return_pct: Option<f64>,
    pub notes: Option<String>,
}

/// The checks of Python's request schema: a name of 1 to 255 characters once trimmed, a
/// target above 0, a date by the end of 2100 (a slip like 9999 would overflow the
/// projection), a monthly amount of 0 or more and an assumed return from 0 to 30%.
fn checked(g: &GoalInput) -> ServiceResult<GoalInput> {
    let mut g = g.clone();
    if let Some(name) = &g.name {
        let name = dhan_pytext::strip(name).to_owned();
        if name.is_empty() || name.chars().count() > 255 {
            return Err(invalid("A goal needs a name of up to 255 characters."));
        }
        g.name = Some(name);
    }
    if g.target_amount_inr
        .is_some_and(|t| !(t.is_finite() && t > 0.0))
    {
        return Err(invalid("The target must be more than 0."));
    }
    if let Some(d) = g.target_date {
        super::holdings::day(d)?;
    }
    if g.target_date.is_some_and(|d| d > date(2100, 12, 31)) {
        return Err(invalid("The target date must be by the end of 2100."));
    }
    if g.monthly_contribution_inr
        .is_some_and(|m| !(m.is_finite() && m >= 0.0))
    {
        return Err(invalid("The monthly amount must be 0 or more."));
    }
    if g.assumed_return_pct
        .is_some_and(|r| !(r.is_finite() && (0.0..=30.0).contains(&r)))
    {
        return Err(invalid("The assumed return must be from 0 to 30%."));
    }
    Ok(g)
}

/// The projection of a goal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProjectionView {
    pub projected_inr: f64,
    pub status: &'static str,
    /// What closes the gap when behind.
    pub extra_monthly_inr: Option<f64>,
}

/// A holding's share of a goal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ShareView {
    pub id: i64,
    pub goal_id: i64,
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub allocation_pct: i64,
    pub current_value_inr: Option<f64>,
    pub value_toward_goal: Option<f64>,
}

/// A goal with its progress and projection.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GoalView {
    pub id: i64,
    pub name: String,
    pub target_amount_inr: f64,
    pub target_date: Date,
    pub notes: Option<String>,
    pub created_at: Timestamp,
    pub current_value_inr: f64,
    pub remaining_inr: f64,
    pub progress_pct: f64,
    pub monthly_contribution_inr: f64,
    pub assumed_return_pct: f64,
    pub projection: ProjectionView,
    pub allocations: Vec<ShareView>,
}

/// The projection with these numbers, or the goal's own.
///
/// # Errors
/// `Unworkable` where Python computes a complex number.
fn projection(
    goal: &Goal,
    current: f64,
    monthly: f64,
    return_pct: f64,
    today: Date,
) -> ServiceResult<ProjectionView> {
    let p = project(
        current,
        monthly,
        return_pct,
        rupees(goal.target_amount),
        goal.target_date,
        today,
    )
    .ok_or_else(|| {
        ServiceError::Unworkable("The projection has no answer for these numbers.".into())
    })?;
    Ok(ProjectionView {
        projected_inr: py_round(p.projected, 2),
        status: p.status.as_str(),
        extra_monthly_inr: p.extra_monthly.map(|x| py_round(x, 2)),
    })
}

/// A goal's progress from the holdings that count towards it: open ones only. A closed
/// holding's share stays stored, for a holding reopened, but counts towards nothing.
pub fn goal_view(p: &Portfolio, cx: &Context<'_>, goal: &Stored<Goal>) -> ServiceResult<GoalView> {
    let mut shares = Vec::new();
    let mut total = 0.0;
    for alloc in p.allocations_of_goal(goal.id) {
        let Some(asset) = p.asset(alloc.asset_id).filter(|a| a.is_active) else {
            continue;
        };
        let value = strategy(asset.asset_type)
            .compute(&Holding::of(p, asset), cx)
            .ok()
            .and_then(|r| r.current_value)
            .filter(|v| *v != 0.0)
            .unwrap_or(0.0);
        #[allow(clippy::cast_precision_loss)] // a percent
        let toward = value * alloc.allocation_pct as f64 / 100.0;
        total += toward;
        shares.push(ShareView {
            id: alloc.id,
            goal_id: alloc.goal_id,
            asset_id: alloc.asset_id,
            asset_name: asset.name.clone(),
            asset_type: asset.asset_type,
            allocation_pct: alloc.allocation_pct,
            current_value_inr: Some(value),
            value_toward_goal: Some(toward),
        });
    }
    let target = rupees(goal.target_amount);
    let left = target - total;
    let progress = if target > 0.0 {
        total / target * 100.0
    } else {
        0.0
    };
    Ok(GoalView {
        id: goal.id,
        name: goal.name.clone(),
        target_amount_inr: target,
        target_date: goal.target_date,
        notes: goal.notes.clone(),
        created_at: goal.created_at,
        current_value_inr: py_round(total, 2),
        remaining_inr: py_round(if left > 0.0 { left } else { 0.0 }, 2),
        // Python's min(100.0, progress): the first unless the second is smaller.
        progress_pct: py_round(if progress < 100.0 { progress } else { 100.0 }, 2),
        monthly_contribution_inr: rupees(goal.monthly_contribution),
        assumed_return_pct: goal.assumed_return_pct,
        projection: projection(
            goal,
            total,
            rupees(goal.monthly_contribution),
            goal.assumed_return_pct,
            cx.today,
        )?,
        allocations: shares,
    })
}

/// Every goal, by ID.
///
/// # Errors
/// `Unworkable` for a goal whose projection has no answer.
pub fn goal_views(p: &Portfolio, cx: &Context<'_>) -> ServiceResult<Vec<GoalView>> {
    p.goals.iter().map(|g| goal_view(p, cx, g)).collect()
}

/// The projection of a goal with other numbers; nothing is saved.
///
/// # Errors
/// `NotFound` for an unknown goal.
pub fn try_projection(
    p: &Portfolio,
    cx: &Context<'_>,
    goal_id: i64,
    monthly: f64,
    return_pct: f64,
) -> ServiceResult<ProjectionView> {
    // As Python's query checks, before the goal is looked up.
    if !(monthly.is_finite() && monthly >= 0.0) {
        return Err(invalid("The monthly amount must be 0 or more."));
    }
    if !(return_pct.is_finite() && (0.0..=30.0).contains(&return_pct)) {
        return Err(invalid("The assumed return must be from 0 to 30%."));
    }
    let goal = p
        .goals
        .iter()
        .find(|g| g.id == goal_id)
        .ok_or_else(|| goal_not_found(goal_id))?;
    projection(
        goal,
        goal_view(p, cx, goal)?.current_value_inr,
        monthly,
        return_pct,
        cx.today,
    )
}

/// # Errors
/// `Invalid` for a goal the request schema refuses.
pub fn create_goal(r: &mut dyn Repos, g: &GoalInput) -> ServiceResult<Stored<Goal>> {
    let g = checked(g)?;
    let (Some(name), Some(target), Some(target_date)) =
        (g.name, g.target_amount_inr, g.target_date)
    else {
        return Err(invalid("A goal needs a name, a target and a target date."));
    };
    Ok(r.create_goal(&Goal {
        id: 0,
        name,
        target_amount: paise(target)?,
        target_date,
        assumed_return_pct: g.assumed_return_pct.unwrap_or(12.0),
        monthly_contribution: paise(g.monthly_contribution_inr.unwrap_or(0.0))?,
        notes: g.notes,
    })?)
}

/// # Errors
/// `NotFound` for an unknown goal; `Invalid` for values the request schema refuses.
pub fn update_goal(r: &mut dyn Repos, id: i64, c: &GoalInput) -> ServiceResult<Stored<Goal>> {
    let c = checked(c)?;
    let mut goal = r.goal(id)?.ok_or_else(|| goal_not_found(id))?;
    let row = &mut goal.row;
    if let Some(v) = c.name {
        row.name = v;
    }
    if let Some(v) = c.target_amount_inr {
        row.target_amount = paise(v)?;
    }
    if let Some(v) = c.target_date {
        row.target_date = v;
    }
    if let Some(v) = c.monthly_contribution_inr {
        row.monthly_contribution = paise(v)?;
    }
    if let Some(v) = c.assumed_return_pct {
        row.assumed_return_pct = v;
    }
    if let Some(v) = c.notes {
        row.notes = Some(v);
    }
    r.update_goal(row)?;
    Ok(goal)
}

fn shares_elsewhere(r: &mut dyn Repos, asset_id: i64, except: i64) -> ServiceResult<i64> {
    Ok(r.allocations_of_asset(asset_id)?
        .iter()
        .filter(|a| a.id != except)
        .map(|a| a.allocation_pct)
        .sum())
}

/// Deletes a goal. A holding that also counts towards another goal must first be given in
/// full to the goals that stay; a closed holding loses its shares in other goals too, so
/// that reopened it is not left with part of them.
///
/// # Errors
/// `NotFound` for an unknown goal; `Invalid` while a holding is shared with another goal.
pub fn delete_goal(r: &mut dyn Repos, id: i64) -> ServiceResult<()> {
    if r.goal(id)?.is_none() {
        return Err(goal_not_found(id));
    }
    let allocations = r.allocations_of_goal(id)?;
    let mut shared = Vec::new();
    let mut closed = Vec::new();
    for a in &allocations {
        let Some(asset) = r.asset(a.asset_id)? else {
            continue;
        };
        if !asset.is_active {
            closed.push(a.asset_id);
        } else if shares_elsewhere(r, a.asset_id, a.id)? != 0 {
            shared.push(asset.name.clone());
        }
    }
    if let Some(first) = shared.first() {
        let more = if shared.len() > 1 {
            format!(" and {} more", shared.len() - 1)
        } else {
            String::new()
        };
        return Err(invalid(format!(
            "{first}{more} also counts towards another goal. Assign it in full to the goals that stay \
             (Goals, Assign holdings), then delete this one."
        )));
    }
    for asset_id in closed {
        for other in r.allocations_of_asset(asset_id)? {
            if other.goal_id != id {
                r.delete_allocation(other.id)?;
            }
        }
    }
    Ok(r.delete_goal(id)?)
}

/// One holding's shares by goal: together 100, or none at all.
#[derive(Clone, Debug, PartialEq)]
pub struct HoldingShares {
    pub asset_id: i64,
    pub shares: BTreeMap<i64, i64>,
}

/// Replaces the shares of the holdings given, all or none of them; the others keep theirs.
///
/// # Errors
/// `NotFound` for an unknown holding or goal; `Invalid` for shares of a closed holding,
/// shares not in steps of 10, or shares that do not add up to 100.
pub fn share_out(r: &mut dyn Repos, holdings: &[HoldingShares]) -> ServiceResult<()> {
    let goals: Vec<i64> = r.goals()?.iter().map(|g| g.id).collect();
    for h in holdings {
        let asset = r
            .asset(h.asset_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("Asset {} not found", h.asset_id)))?;
        let shares: BTreeMap<i64, i64> = h
            .shares
            .iter()
            .filter(|(_, pct)| **pct != 0)
            .map(|(g, p)| (*g, *p))
            .collect();
        if !shares.is_empty() && !asset.is_active {
            return Err(invalid(format!(
                "{} is closed, so it cannot count towards a goal.",
                asset.name
            )));
        }
        if let Some(unknown) = shares.keys().find(|g| !goals.contains(g)) {
            return Err(goal_not_found(*unknown));
        }
        if shares
            .values()
            .any(|p| !(0..=100).contains(p) || p % 10 != 0)
        {
            return Err(invalid(format!(
                "{}: shares go in steps of 10, from 0 to 100%.",
                asset.name
            )));
        }
        let sum: i64 = shares.values().sum();
        if !shares.is_empty() && sum != 100 {
            return Err(invalid(format!(
                "{}: the shares add up to {sum}%. They need to add up to 100%, or to nothing.",
                asset.name
            )));
        }
        let stored = r.allocations_of_asset(h.asset_id)?;
        for a in &stored {
            if !shares.contains_key(&a.goal_id) {
                r.delete_allocation(a.id)?;
            }
        }
        for (goal_id, pct) in &shares {
            match stored.iter().find(|a| a.goal_id == *goal_id) {
                Some(a) => r.update_allocation(a.id, *pct)?,
                None => {
                    r.create_allocation(&GoalAllocation {
                        id: 0,
                        goal_id: *goal_id,
                        asset_id: h.asset_id,
                        allocation_pct: *pct,
                    })?;
                }
            }
        }
    }
    Ok(())
}
