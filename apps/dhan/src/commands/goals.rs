//! Goals and the holdings' shares of them. A holding's shares add up to 100% or to nothing,
//! so a change sends the holding's whole set.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::cli::{Delete, Remove, Update};
use crate::client::{Client, Stop};
use crate::lookup::{self, Goal, Holding};
use crate::show::thousands;
use crate::term::Term;

/// Shares of a goal typed as `Name:pct`.
fn parse_shares(specs: &[String]) -> Result<Vec<(String, i64)>, Stop> {
    specs
        .iter()
        .map(|spec| {
            let wrong = || {
                Stop::say(format!(
                    "Invalid --asset format '{spec}'. Use 'AssetName:pct' (e.g. 'HDFC MF:50')"
                ))
            };
            let (name, pct) = spec.rsplit_once(':').ok_or_else(wrong)?;
            let pct: i64 = pct.trim().parse().map_err(|_| wrong())?;
            if pct % 10 != 0 || !(10..=100).contains(&pct) {
                return Err(Stop::say(format!(
                    "Allocation % must be a multiple of 10 between 10 and 100, got {pct} for '{name}'"
                )));
            }
            Ok((name.trim().to_owned(), pct))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn add(
    api: &Client,
    term: &mut dyn Term,
    name: &str,
    target: f64,
    date: &str,
    assets: &[String],
    notes: Option<&str>,
    assumed_return: f64,
) -> Result<(), Stop> {
    let shares = parse_shares(assets)?;
    let goal: Value = api.post(
        "/goals",
        &[],
        Some(&json!({
            "name": name, "target_amount_inr": target, "target_date": date, "notes": notes,
            "assumed_return_pct": assumed_return,
        })),
    )?;
    let goal_id = goal["id"].as_i64().unwrap_or_default();
    term.say(&format!(
        "✓ Goal created: {} (id={goal_id}) — ₹{} by {date}",
        goal["name"].as_str().unwrap_or(name),
        thousands(target)
    ));
    let (wanted, mut refused) = (shares.len(), 0);
    for (asset_name, pct) in shares {
        let found = lookup::find_asset(api, term, &asset_name)?;
        let result = shares_of(api, found.id).and_then(|mut set| {
            set.insert(goal_id, pct);
            share_out(api, &found, &set)
        });
        match result {
            Ok(()) => term.say(&format!("  + {}: {pct}%", found.name)),
            Err(e) => {
                refused += 1;
                term.say(&format!(
                    "  ! Failed to allocate '{asset_name}' {pct}%: {e}"
                ));
            }
        }
    }
    if refused > 0 {
        return Err(Stop::say(format!(
            "The goal was created, but {refused} of {wanted} holdings could not be given a share."
        )));
    }
    Ok(())
}

pub(super) fn update(u: Update, api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    let Update::GoalAllocation { share, pct } = u;
    let (goal, found, mut set) = held(api, term, &share.goal, &share.asset)?;
    set.insert(goal.id, pct);
    share_out(api, &found, &set)?;
    term.say(&format!(
        "✓ Updated: {} → {}: {pct}%",
        goal.name, found.name
    ));
    Ok(())
}

pub(super) fn remove(r: Remove, api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    let Remove::GoalAllocation(share) = r;
    let (goal, found, mut set) = held(api, term, &share.goal, &share.asset)?;
    set.remove(&goal.id);
    share_out(api, &found, &set)?;
    term.say(&format!(
        "✓ Removed: '{}' from goal '{}'",
        found.name, goal.name
    ));
    Ok(())
}

pub(super) fn delete(d: Delete, api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    let Delete::Goal { name } = d;
    let goal = lookup::find_goal(api, term, &name)?;
    api.delete(&format!("/goals/{}", goal.id), &[])?;
    term.say(&format!("✓ Goal deleted: {} (id={})", goal.name, goal.id));
    Ok(())
}

/// The goal, the holding and the holding's shares, which must include this goal.
fn held(
    api: &Client,
    term: &mut dyn Term,
    goal: &str,
    asset: &str,
) -> Result<(Goal, Holding, BTreeMap<i64, i64>), Stop> {
    let goal = lookup::find_goal(api, term, goal)?;
    let found = lookup::find_asset(api, term, asset)?;
    let set = shares_of(api, found.id)?;
    if !set.contains_key(&goal.id) {
        return Err(Stop::say(format!(
            "No allocation found for '{}' in goal '{}'",
            found.name, goal.name
        )));
    }
    Ok((goal, found, set))
}

/// A holding's shares, by goal.
fn shares_of(api: &Client, asset_id: i64) -> Result<BTreeMap<i64, i64>, Stop> {
    Ok(lookup::goals(api)?
        .iter()
        .flat_map(|g| &g.allocations)
        .filter(|a| a.asset_id == asset_id)
        .map(|a| (a.goal_id, a.allocation_pct))
        .collect())
}

fn share_out(api: &Client, found: &Holding, set: &BTreeMap<i64, i64>) -> Result<(), Stop> {
    let shares: BTreeMap<String, i64> = set.iter().map(|(g, p)| (g.to_string(), *p)).collect();
    api.put::<Value>(
        "/goals/allocations",
        &json!({"holdings": [{"asset_id": found.id, "shares": shares}]}),
    )
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_are_typed_as_name_and_percent() {
        let specs = ["HDFC: MF:50".to_owned(), "PPF:100".to_owned()];
        assert_eq!(
            parse_shares(&specs).unwrap(),
            vec![("HDFC: MF".to_owned(), 50), ("PPF".to_owned(), 100)]
        );
        assert!(
            parse_shares(&["x".into()])
                .unwrap_err()
                .to_string()
                .contains("Invalid --asset")
        );
        assert!(
            parse_shares(&["x:55".into()])
                .unwrap_err()
                .to_string()
                .contains("multiple of 10")
        );
        assert!(parse_shares(&["x:0".into()]).is_err());
    }
}
