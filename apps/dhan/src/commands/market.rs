//! Lists, prices, snapshots and corporate actions.

use serde_json::Value;

use crate::client::{Client, Stop};
use crate::lookup;
use crate::show::{pad, thousands_2};
use crate::term::Term;

pub(super) fn list_assets(api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    let mut all = lookup::holdings(api, None)?;
    all.sort_by(|a, b| a.name.cmp(&b.name));
    term.say(&format!(
        "{} {} {} Active",
        pad("ID", 5),
        pad("Name", 35),
        pad("Type", 15)
    ));
    term.say(&"─".repeat(65));
    for h in &all {
        term.say(&format!(
            "{} {} {} {}",
            pad(&h.id.to_string(), 5),
            pad(&h.name, 35),
            pad(&h.asset_type, 15),
            if h.is_active { "✓" } else { "✗" }
        ));
    }
    Ok(())
}

pub(super) fn refresh_prices(api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    api.post::<Value>("/prices/refresh", &[], None)?;
    term.say("✓ Price refresh triggered");
    Ok(())
}

pub(super) fn snapshot(api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    let taken: Value = api.post("/snapshots", &[], None)?;
    let line = |s: &Value| {
        format!(
            "{} — ₹{}",
            s["date"].as_str().unwrap_or(""),
            thousands_2(s["total_value_inr"].as_f64().unwrap_or(0.0))
        )
    };
    match taken.get("snapshots").and_then(Value::as_array) {
        Some(each) => {
            for s in each {
                term.say(&format!(
                    "✓ Snapshot taken: {} ({})",
                    line(s),
                    s["member_name"].as_str().unwrap_or("?")
                ));
            }
        }
        None => term.say(&format!("✓ Snapshot taken: {}", line(&taken))),
    }
    Ok(())
}

pub(super) fn corp_actions(
    api: &Client,
    term: &mut dyn Term,
    asset_id: Option<i64>,
) -> Result<(), Stop> {
    let id = asset_id.map(|a| a.to_string());
    let query: Vec<(&str, &str)> = id.iter().map(|a| ("asset_id", a.as_str())).collect();
    let r: Value = api.post("/corp-actions/fetch", &query, None)?;
    let n = |key: &str| r[key].as_i64().unwrap_or(0);
    let whose = id.map_or_else(|| "(all stocks)".to_owned(), |a| format!("for asset {a}"));
    term.say(&format!(
        "✓ Corp actions {whose}: bonus={}, split={}, dividend={}, dividends corrected={}",
        n("bonus_created"),
        n("split_applied"),
        n("dividend_created"),
        n("dividend_updated")
    ));
    Ok(())
}
