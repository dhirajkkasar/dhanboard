//! The tax page, unrealised gains and harvesting of a made-up household against the Python
//! app's (`tools/parity/python/record_tax.py`), asked in the same order on a copy of the same
//! database through `dhan migrate` and the store, with today fixed. The tax page records
//! each year's losses, so the losses table must end the same too.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhan_engine::{LossSale, ProfitSale};
use dhan_ports::{Clock, Store};
use dhan_services::tax::TaxService;
use dhan_services::tax::summary::Harvest;
use dhan_store::{Database, SqliteStore, migrate_from_python};
use jiff::Timestamp;
use jiff::civil::Date;
use serde_json::{Value, json};

fn reference() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference/tax")
}

struct Fixed(Date);

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
    }
    fn today(&self) -> Date {
        self.0
    }
}

/// Differences between two JSON documents, numbers compared as floats (Python writes 0 for
/// an empty sum where Rust writes 0.0).
fn differences(path: &str, rust: &Value, python: &Value, out: &mut Vec<String>) {
    match (rust, python) {
        #[allow(clippy::float_cmp)] // the port must give Python's figures exactly
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().expect("f64"), b.as_f64().expect("f64"));
            if a != b {
                out.push(format!("{path}: rust {a:?}, python {b:?}"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
                let missing = Value::String("<missing>".into());
                differences(
                    &format!("{path}.{key}"),
                    a.get(key).unwrap_or(&missing),
                    b.get(key).unwrap_or(&missing),
                    out,
                );
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                differences(&format!("{path}[{i}]"), x, y, out);
            }
        }
        _ if rust == python => {}
        _ => out.push(format!("{path}: rust {rust}, python {python}")),
    }
}

fn sale_json(asset_id: i64, s: &dhan_engine::Sale) -> Value {
    json!({
        "asset_id": asset_id, "asset_name": s.asset_name, "asset_type": s.asset_type,
        "asset_class": s.asset_class, "units_to_sell": s.units_to_sell, "sale_value": s.sale_value,
    })
}

fn loss_json(r: &LossSale) -> Value {
    let mut v = sale_json(r.sale.asset_id, &r.sale);
    let o = v.as_object_mut().expect("object");
    o.insert("unrealised_loss".into(), json!(r.unrealised_loss));
    o.insert("st_loss".into(), json!(r.st_loss));
    o.insert("lt_loss".into(), json!(r.lt_loss));
    o.insert("tax_saved".into(), json!(r.tax_saved));
    v
}

fn profit_json(r: &ProfitSale) -> Value {
    let mut v = sale_json(r.sale.asset_id, &r.sale);
    let o = v.as_object_mut().expect("object");
    o.insert("gain".into(), json!(r.gain));
    o.insert("tax_saved".into(), json!(r.tax_saved));
    v
}

fn harvest_json(h: &Harvest) -> Value {
    json!({
        "fy": h.fy,
        "opportunities": h.opportunities.iter().map(loss_json).collect::<Vec<_>>(),
        "loss_totals": {"loss": h.loss_totals.loss, "tax_saved": h.loss_totals.tax_saved},
        "profit": {
            "exemption_limit": h.profit.exemption_limit,
            "exemption_used": h.profit.exemption_used,
            "exemption_remaining": h.profit.exemption_remaining,
            "opportunities": h.profit.opportunities.iter().map(profit_json).collect::<Vec<_>>(),
        },
    })
}

fn member(page: &Value) -> Option<i64> {
    page["member_id"].as_i64()
}

#[test]
fn the_tax_pages_of_a_made_up_household_match_python() {
    let doc: Value = serde_json::from_str(
        &std::fs::read_to_string(reference().join("pages.json")).expect("pages"),
    )
    .expect("json");
    let dir = std::env::temp_dir().join(format!("dhan-tax-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    let source = dir.join("household.sqlite");
    std::fs::copy(reference().join("household.sqlite"), &source).expect("copied");
    let target = dir.join("dhanboard.db");
    migrate_from_python(&source, &target).expect("migrated");
    let today: Date = doc["today"].as_str().expect("today").parse().expect("date");
    let clock = Arc::new(Fixed(today));
    let store = Arc::new(SqliteStore::new(
        Database::open(&target).expect("opened"),
        clock.clone(),
    ));
    let service = TaxService::new(Arc::clone(&store), clock);

    let mut found = Vec::new();
    for page in doc["pages"].as_array().expect("pages") {
        let who = member(page);
        let name = page["page"].as_str().expect("page");
        let here = format!("{name} {} member {who:?}", page["fy"]);
        let rust = match name {
            "summary" => service
                .summary(page["fy"].as_str().expect("fy"), who)
                .map(|s| serde_json::to_value(s).expect("json")),
            "unrealised" => service
                .unrealised(who)
                .map(|u| serde_json::to_value(u).expect("json")),
            _ => service.harvest(who).map(|h| harvest_json(&h)),
        };
        match (rust, page.get("result")) {
            (Ok(r), Some(py)) => differences(&here, &r, py, &mut found),
            (Err(_), None) => {}
            (r, py) => found.push(format!("{here}: rust {r:?}, python {py:?}")),
        }
    }
    let years: Vec<String> = service.available_years();
    differences("years", &json!(years), &doc["years"], &mut found);

    let losses = store
        .read(|r| {
            let mut all = Vec::new();
            for m in 1..=3 {
                all.extend(r.losses(m)?);
            }
            Ok::<_, dhan_ports::RepoError>(all)
        })
        .expect("losses");
    let mut rows: Vec<Value> = losses
        .iter()
        .map(|l| {
            json!({
                "member_id": l.member_id, "fy_label": l.fy_label, "loss_type": l.loss_type,
                "amount_inr": l.amount_inr, "remaining_inr": l.remaining_inr,
                "expires_fy_label": l.expires_fy_label, "date_of_filing": l.date_of_filing,
            })
        })
        .collect();
    rows.sort_by_key(|r| {
        (
            r["member_id"].as_i64(),
            r["fy_label"].to_string(),
            r["loss_type"].to_string(),
        )
    });
    differences("losses", &Value::Array(rows), &doc["losses"], &mut found);

    assert!(
        found.is_empty(),
        "{} differences, the first:\n{}",
        found.len(),
        found
            .iter()
            .take(30)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
