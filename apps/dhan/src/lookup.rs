//! Members by PAN, holdings and goals by the closest name, as the Python command line found
//! them.

use std::str::FromStr;

use dhan_domain::Pan;
use serde::Deserialize;
use serde_json::json;

use crate::client::{Client, Stop};
use crate::term::Term;

#[derive(Debug, Deserialize)]
pub(crate) struct Member {
    pub(crate) id: i64,
    pub(crate) pan: String,
    pub(crate) name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Holding {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) asset_type: String,
    pub(crate) is_active: bool,
    /// An EPF holding's account (member ID on the passbook), a fund's ISIN, and so on.
    #[serde(default)]
    pub(crate) identifier: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Goal {
    pub(crate) id: i64,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) allocations: Vec<GoalShare>,
}

/// A holding's share of a goal.
#[derive(Debug, Deserialize)]
pub(crate) struct GoalShare {
    pub(crate) goal_id: i64,
    pub(crate) asset_id: i64,
    pub(crate) allocation_pct: i64,
}

/// A PAN as typed, checked before anything is sent.
pub(crate) fn pan(typed: &str) -> Result<String, Stop> {
    Pan::from_str(typed)
        .map(|p| p.as_str().to_owned())
        .map_err(|_| {
            Stop::say(format!(
                "Invalid PAN '{}'. Expected format: 5 letters + 4 digits + 1 letter (e.g. ABCDE1234F)",
                typed.trim().to_uppercase()
            ))
        })
}

pub(crate) fn members(api: &Client) -> Result<Vec<Member>, Stop> {
    api.get("/members", &[])
}

fn with_pan<'a>(members: &'a [Member], pan: &str) -> Option<&'a Member> {
    members.iter().find(|m| m.pan.eq_ignore_ascii_case(pan))
}

/// The member with this PAN; never creates one (the commands that only read).
pub(crate) fn existing_member(api: &Client, typed: &str) -> Result<i64, Stop> {
    let pan = pan(typed)?;
    match with_pan(&members(api)?, &pan) {
        Some(m) => Ok(m.id),
        None => Err(Stop::say(format!(
            "No member with PAN '{pan}'.\n  → Run: dhan add-member --pan {pan} --member-name \"Your Name\""
        ))),
    }
}

/// The member with this PAN, created when there is none: with `name`, or a name asked for.
pub(crate) fn member(
    api: &Client,
    term: &mut dyn Term,
    typed: &str,
    name: Option<&str>,
) -> Result<i64, Stop> {
    let pan = pan(typed)?;
    if let Some(m) = with_pan(&members(api)?, &pan) {
        term.say(&format!(
            "  → matched member: {} (id={}, PAN={})",
            m.name, m.id, m.pan
        ));
        return Ok(m.id);
    }
    let name = match name {
        Some(n) => n.to_owned(),
        None if term.interactive() => {
            term.say(&format!("No member found with PAN {pan}."));
            let typed = term
                .ask("  Create new member — enter name (or Ctrl+C to cancel): ")
                .unwrap_or_default();
            let typed = typed.trim();
            if typed.is_empty() {
                return Err(Stop::say("Aborted: member name cannot be empty."));
            }
            typed.to_owned()
        }
        None => {
            return Err(Stop::say(format!(
                "No member with PAN '{pan}'.\n  → Run: dhan add-member --pan {pan} --member-name \"Your Name\"\n  → Or pass --member-name when running this command."
            )));
        }
    };
    let created = add_member(api, &pan, &name)?;
    term.say(&format!(
        "  → created member: {} (id={}, PAN={})",
        created.name, created.id, created.pan
    ));
    Ok(created.id)
}

pub(crate) fn add_member(api: &Client, pan: &str, name: &str) -> Result<Member, Stop> {
    api.post("/members", &[], Some(&json!({"pan": pan, "name": name})))
}

/// Every holding as stored, closed ones too; or one member's.
pub(crate) fn holdings(api: &Client, member: Option<i64>) -> Result<Vec<Holding>, Stop> {
    let ids = member.map(|m| m.to_string());
    let query: Vec<(&str, &str)> = ids.iter().map(|m| ("member_ids", m.as_str())).collect();
    let mut all: Vec<Holding> = api.get("/assets", &query)?;
    all.sort_by_key(|h| h.id);
    Ok(all)
}

/// The holding whose name is closest to `query`.
pub(crate) fn find_asset(api: &Client, term: &mut dyn Term, query: &str) -> Result<Holding, Stop> {
    let all = holdings(api, None)?;
    // As a dict by name in Python: of two holdings with one name, the later one.
    let named = |name: &str| all.iter().rev().find(|h| h.name == name);
    let found = closest(query, all.iter().map(|h| h.name.as_str()))
        .and_then(named)
        .ok_or_else(|| {
            Stop::say(format!(
                "No asset matching '{query}'. Run 'dhan list assets' to see all assets."
            ))
        })?;
    term.say(&format!("  → matched: {} (id={})", found.name, found.id));
    Ok(found.clone())
}

pub(crate) fn goals(api: &Client) -> Result<Vec<Goal>, Stop> {
    api.get("/goals", &[])
}

/// The goal whose name is closest to `query`.
pub(crate) fn find_goal(api: &Client, term: &mut dyn Term, query: &str) -> Result<Goal, Stop> {
    let mut all = goals(api)?;
    let name = closest(query, all.iter().map(|g| g.name.as_str()))
        .map(str::to_owned)
        .ok_or_else(|| Stop::say(format!("No goal matching '{query}'.")))?;
    let at = all
        .iter()
        .rposition(|g| g.name == name)
        .ok_or_else(|| Stop::say(format!("No goal matching '{query}'.")))?;
    let goal = all.swap_remove(at);
    term.say(&format!("  → matched goal: {} (id={})", goal.name, goal.id));
    Ok(goal)
}

/// Python's `difflib.get_close_matches(word, names, n=1, cutoff=0.4)`: the best ratio, a
/// tie going to the name that sorts last.
pub(crate) fn closest<'a>(word: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut best: Option<(f64, &str)> = None;
    for name in names {
        let ratio = dhan_pytext::sequence_ratio(name, word);
        if ratio < 0.4 {
            continue;
        }
        let better = best.is_none_or(|(r, n)| match ratio.total_cmp(&r) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Equal => name > n,
            std::cmp::Ordering::Less => false,
        });
        if better {
            best = Some((ratio, name));
        }
    }
    best.map(|(_, n)| n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_as_in_python() {
        // Checked against difflib.get_close_matches in CPython 3.13.
        let names = ["HDFC Flexi Cap", "AMZN RSU", "SBI PPF", "Gold 22k"];
        assert_eq!(
            closest("hdfc flexi", names.into_iter()),
            Some("HDFC Flexi Cap")
        );
        assert_eq!(
            closest("HDFC Flexi", names.into_iter()),
            Some("HDFC Flexi Cap")
        );
        assert_eq!(closest("AMZN", names.into_iter()), Some("AMZN RSU"));
        assert_eq!(closest("PPF", names.into_iter()), Some("SBI PPF"));
        assert_eq!(closest("nothing like it", names.into_iter()), None);
    }

    #[test]
    fn a_pan_is_checked_before_it_is_sent() {
        assert_eq!(pan(" abcde1234f ").unwrap(), "ABCDE1234F");
        assert!(
            pan("ABCDE12345")
                .unwrap_err()
                .to_string()
                .starts_with("Invalid PAN 'ABCDE12345'")
        );
    }
}
