//! Every holding's returns, lots and payments, and every portfolio page, against the Python
//! app's on the same made-up household (`tools/parity/python/record_returns.py`), with today
//! fixed. Also the pages of the demo database, read through `dhan migrate` and the store.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhan_domain::{Asset, AssetType, Compounding, DepositType, Paise, Txn, TxnType};
use dhan_ports::{AllocationPlan, Clock, Deposit, Portfolio, Price, Store, Stored, Valuation};
use dhan_rules::{SchemeList, TaxRules};
use dhan_services::returns::portfolio::{self, Allocation};
use dhan_services::returns::{Context, Holding, strategy};
use dhan_store::{Database, SqliteStore, migrate_from_python};
use jiff::Timestamp;
use jiff::civil::Date;
use serde_json::{Value, json};

fn reference(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parity/reference/returns")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).expect("reference")).expect("json")
}

fn s(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

fn day(v: &Value) -> Date {
    v.as_str().expect("date").parse().expect("date")
}

/// A naive time as Python's isoformat writes it, taken as UTC.
fn at(v: &Value) -> Timestamp {
    let text = v.as_str().expect("time");
    format!("{text}Z").parse().expect("time")
}

fn paise(v: &Value) -> Paise {
    Paise(v.as_i64().expect("paise"))
}

fn stored<T>(row: T, created_at: Timestamp) -> Stored<T> {
    Stored { row, created_at }
}

/// The portfolio the Python recorder built, rows in the order its repositories gave them.
fn portfolio_of(holdings: &[Value]) -> Portfolio {
    let mut p = Portfolio::default();
    for h in holdings {
        let a = &h["asset"];
        let id = a["id"].as_i64().expect("id");
        p.assets.push(stored(
            Asset {
                id,
                member_id: a["member_id"].as_i64(),
                name: s(&a["name"]).expect("name"),
                identifier: s(&a["identifier"]),
                mfapi_scheme_code: None,
                scheme_category: s(&a["scheme_category"]),
                asset_type: a["asset_type"]
                    .as_str()
                    .expect("type")
                    .parse()
                    .expect("type"),
                asset_class: a["asset_class"]
                    .as_str()
                    .expect("class")
                    .parse()
                    .expect("class"),
                currency: "INR".into(),
                is_active: a["is_active"].as_bool().expect("active"),
                notes: None,
            },
            at(&a["created_at"]),
        ));
        let txns = h["txns"].as_array().expect("txns").iter().map(|t| {
            stored(
                Txn {
                    id: t["id"].as_i64().expect("id"),
                    txn_id: s(&t["txn_id"]).expect("txn id"),
                    asset_id: id,
                    kind: t["type"]
                        .as_str()
                        .expect("type")
                        .parse::<TxnType>()
                        .expect("type"),
                    date: day(&t["date"]),
                    units: t["units"].as_f64(),
                    price_per_unit: None,
                    forex_rate: None,
                    amount: paise(&t["amount"]),
                    charges: Paise(0),
                    lot_id: s(&t["lot_id"]),
                    notes: s(&t["notes"]),
                },
                Timestamp::UNIX_EPOCH,
            )
        });
        p.txns.insert(id, txns.collect());
        let valuations = h["valuations"]
            .as_array()
            .expect("valuations")
            .iter()
            .map(|v| {
                stored(
                    Valuation {
                        id: v["id"].as_i64().expect("id"),
                        asset_id: id,
                        date: day(&v["date"]),
                        value: paise(&v["value"]),
                        source: s(&v["source"]).expect("source"),
                        notes: None,
                    },
                    Timestamp::UNIX_EPOCH,
                )
            });
        p.valuations.insert(id, valuations.collect());
        add_terms(&mut p, id, &h["deposit"], &h["price"]);
    }
    p.assets.sort_by_key(|a| a.id);
    p
}

/// The deposit terms and the price, when the holding has them.
fn add_terms(p: &mut Portfolio, id: i64, d: &Value, pr: &Value) {
    {
        if !d.is_null() {
            p.deposits.insert(
                id,
                stored(
                    Deposit {
                        asset_id: id,
                        bank: "B".into(),
                        fd_type: d["fd_type"]
                            .as_str()
                            .expect("type")
                            .parse::<DepositType>()
                            .expect("type"),
                        principal: paise(&d["principal"]),
                        interest_rate_pct: d["rate"].as_f64().expect("rate"),
                        compounding: d["compounding"]
                            .as_str()
                            .expect("c")
                            .parse::<Compounding>()
                            .expect("c"),
                        start_date: day(&d["start"]),
                        maturity_date: day(&d["maturity"]),
                        maturity_amount: d["maturity_amount"].as_i64().map(Paise),
                        is_matured: d["is_matured"].as_bool().expect("matured"),
                        tds_applicable: true,
                        notes: None,
                    },
                    Timestamp::UNIX_EPOCH,
                ),
            );
        }
        if !pr.is_null() {
            p.prices.insert(
                id,
                Price {
                    price: paise(&pr["price"]),
                    fetched_at: at(&pr["fetched_at"]),
                    source: s(&pr["source"]),
                    is_stale: pr["is_stale"].as_bool().expect("stale"),
                },
            );
        }
    }
}

/// Differences between two JSON documents, numbers compared as floats. Python writes 0 for
/// an empty sum where Rust writes 0.0; both are the same number.
fn differences(path: &str, rust: &Value, python: &Value, out: &mut Vec<String>) {
    match (rust, python) {
        #[allow(clippy::float_cmp)] // the port must give Python's figures exactly
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().expect("f64"), b.as_f64().expect("f64"));
            if a != b && !(a.is_nan() && b.is_nan()) {
                out.push(format!("{path}: rust {a:?}, python {b:?}"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
                differences(
                    &format!("{path}.{key}"),
                    a.get(key).unwrap_or(&Value::String("<missing>".into())),
                    b.get(key).unwrap_or(&Value::String("<missing>".into())),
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

fn check(found: &mut Vec<String>, path: &str, rust: &impl serde::Serialize, python: &Value) {
    differences(
        path,
        &serde_json::to_value(rust).expect("json"),
        python,
        found,
    );
}

fn context(today: Date) -> Context<'static> {
    Context {
        today,
        rules: TaxRules::bundled(),
        schemes: SchemeList::bundled(),
    }
}

fn lot_match_json(m: &dhan_engine::LotMatch) -> Value {
    json!({
        "lot_id": m.lot_id, "sell_date": m.sell_date, "buy_date": m.buy_date, "units_sold": m.units_sold,
        "units_remaining": m.units_remaining, "buy_price_per_unit": m.buy_price_per_unit,
        "sell_price_per_unit": m.sell_price_per_unit, "realised_gain_inr": m.realised_gain,
        "is_short_term": m.is_short_term,
    })
}

fn flows_json(flows: &[(Date, f64)]) -> Value {
    Value::Array(flows.iter().map(|(d, a)| json!([d, a])).collect())
}

/// Each holding's figures against Python's.
fn check_holdings(p: &Portfolio, cx: &Context<'_>, python: &[Value], found: &mut Vec<String>) {
    for h in python {
        let id = h["asset_id"]
            .as_i64()
            .or_else(|| h["asset"]["id"].as_i64())
            .expect("id");
        let asset = p.asset(id).expect("asset");
        let holding = Holding::of(p, asset);
        let st = strategy(asset.asset_type);
        let here = format!("asset {id} ({})", asset.asset_type.as_str());
        match (st.compute(&holding, cx), h.get("returns")) {
            (Ok(r), Some(py)) => check(found, &format!("{here} returns"), &r, py),
            (Err(_), None) => {}
            (r, py) => found.push(format!(
                "{here}: rust {r:?}, python {py:?} {:?}",
                h.get("returns_error")
            )),
        }
        match (st.open_lots(&holding, cx), h.get("lots")) {
            (Ok(lots), Some(py)) => check(found, &format!("{here} lots"), &lots, py),
            (Err(_), None) => {}
            (r, py) => found.push(format!("{here} lots: rust {r:?}, python {py:?}")),
        }
        if let Some(py) = h.get("matched") {
            let matched = st.matched_sells(&holding).expect("matched");
            let rust = Value::Array(matched.iter().map(lot_match_json).collect());
            differences(&format!("{here} matched"), &rust, py, found);
        }
        if let Some(py) = h.get("portfolio_cashflows") {
            let flows = st.portfolio_cashflows(&holding, cx).expect("cashflows");
            differences(&format!("{here} cashflows"), &flows_json(&flows), py, found);
        }
    }
}

fn allocation_json(a: &Allocation) -> Value {
    json!({
        "total_value": a.total_value,
        "allocations": a.allocations.iter().map(|s| json!({
            "asset_class": s.asset_class.as_str(), "value_inr": s.value, "pct_of_total": s.pct_of_total,
        })).collect::<Vec<_>>(),
        "plan": {
            "targets_apply": a.targets_apply,
            "band": a.band,
            "classes": a.classes.iter().map(|r| json!({
                "asset_class": r.asset_class.as_str(), "value_inr": r.value, "pct": r.pct,
                "target_pct": r.target_pct, "drift_pts": r.drift_pts, "outside_range": r.outside_range,
                "move_inr": r.move_inr, "new_money_inr": r.new_money_inr,
            })).collect::<Vec<_>>(),
        },
    })
}

/// Every page, for each member filter, against Python's.
fn check_pages(
    p: &Portfolio,
    cx: &Context<'_>,
    plan: &AllocationPlan,
    members: &[i64],
    pages: &[Value],
    found: &mut Vec<String>,
) {
    let mf_gold = [AssetType::Mf, AssetType::Sgb];
    let deposits = [AssetType::Fd, AssetType::Rd];
    for page in pages {
        let ids: Option<Vec<i64>> = page["member_ids"]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_i64().expect("id")).collect());
        let ids = ids.as_deref();
        let here = format!("members {ids:?}");
        check(
            found,
            &format!("{here} holdings"),
            &portfolio::holdings_page(p, cx, ids, None),
            &page["holdings"],
        );
        check(
            found,
            &format!("{here} holdings MF and gold"),
            &portfolio::holdings_page(p, cx, ids, Some(&mf_gold)),
            &page["holdings_mf_gold"],
        );
        check(
            found,
            &format!("{here} breakdown"),
            &portfolio::breakdown(p, cx, ids),
            &page["breakdown"]["breakdown"],
        );
        let alloc = portfolio::allocation_of(p, cx, ids, plan, members);
        differences(
            &format!("{here} allocation"),
            &allocation_json(&alloc),
            &page["allocation"],
            found,
        );
        let (gainers, losers) = portfolio::movers(p, cx, 5, ids);
        check(
            found,
            &format!("{here} gainers"),
            &gainers,
            &page["gainers"]["gainers"],
        );
        check(
            found,
            &format!("{here} losers"),
            &losers,
            &page["gainers"]["losers"],
        );
        check(
            found,
            &format!("{here} overview"),
            &portfolio::overview(p, cx, ids, None),
            &page["overview"],
        );
        check(
            found,
            &format!("{here} overview of deposits"),
            &portfolio::overview(p, cx, ids, Some(&deposits)),
            &page["overview_fd"],
        );
        let tracked: Vec<Value> = portfolio::tracked_holdings(p, cx, ids)
            .iter()
            .map(|t| json!({"entered_on": t.entered_on, "cashflows": flows_json(&t.cashflows), "closed_on": t.closed_on}))
            .collect();
        differences(
            &format!("{here} tracked"),
            &Value::Array(tracked),
            &page["tracked"],
            found,
        );
    }
}

fn report(found: &[String]) {
    assert!(
        found.is_empty(),
        "{} differences, the first:\n{}",
        found.len(),
        found
            .iter()
            .take(25)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn every_made_up_holding_and_page_matches_python() {
    let doc = reference("synthetic.json");
    let holdings = doc["holdings"].as_array().expect("holdings");
    let p = portfolio_of(holdings);
    let cx = context(day(&doc["today"]));
    let mut found = Vec::new();
    check_holdings(&p, &cx, holdings, &mut found);
    let mut targets = indexmap::IndexMap::new();
    for (class, pct) in [("EQUITY", 60), ("DEBT", 30), ("GOLD", 10)] {
        targets.insert(class.to_owned(), pct);
    }
    let plan = AllocationPlan {
        targets,
        band_pts: 5,
    };
    check_pages(
        &p,
        &cx,
        &plan,
        &[1, 2, 3],
        doc["pages"].as_array().expect("pages"),
        &mut found,
    );
    report(&found);
    // Every kind of holding was there.
    let kinds: std::collections::HashSet<AssetType> =
        p.assets.iter().map(|a| a.asset_type).collect();
    assert_eq!(kinds.len(), 12);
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

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dhan-returns-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

#[test]
fn the_demo_database_reads_the_same_through_the_store() {
    let doc = reference("demo.json");
    let dir = scratch("demo");
    let source = dir.join("demo.sqlite");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/parity/reference/store/demo.sqlite"),
        &source,
    )
    .expect("copied");
    let target = dir.join("dhanboard.db");
    migrate_from_python(&source, &target).expect("migrated");
    let today = day(&doc["today"]);
    let store = Arc::new(SqliteStore::new(
        Database::open(&target).expect("opened"),
        Arc::new(Fixed(today)),
    ));
    let (p, plan, members) = store
        .read(|r| {
            let members: Vec<i64> = r.members()?.iter().map(|m| m.id).collect();
            Ok::<_, dhan_ports::RepoError>((r.portfolio()?, r.allocation_plan()?, members))
        })
        .expect("read");
    let cx = context(today);
    let mut found = Vec::new();
    check_holdings(
        &p,
        &cx,
        doc["holdings"].as_array().expect("holdings"),
        &mut found,
    );
    check_pages(
        &p,
        &cx,
        &plan,
        &members,
        doc["pages"].as_array().expect("pages"),
        &mut found,
    );
    report(&found);

    // The service reads the same through the store, in a fixed number of queries.
    let service =
        dhan_services::returns::ReturnsService::new(Arc::clone(&store), Arc::new(Fixed(today)));
    let before = store.reads();
    let page = service.holdings(None, None).expect("page");
    assert!(
        store.reads() - before <= 7,
        "{} queries",
        store.reads() - before
    );
    check(
        &mut found,
        "service holdings",
        &page,
        &doc["pages"][0]["holdings"],
    );
    report(&found);
}
