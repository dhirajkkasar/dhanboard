//! The records routes against Python's: the same calls on the same made-up household, as
//! `tools/parity/python/record_records_api.py` recorded them, give the same answers.
#![allow(clippy::unwrap_used)] // a test file

mod common;

use dhan_store::{Database, SqliteStore};
use serde_json::Value;

const RECORDED: &str = include_str!("../../../tools/parity/reference/api/records.json");

async fn scenario(name: &str, manual_entry: bool) -> Vec<String> {
    let recorded: Value = serde_json::from_str(RECORDED).unwrap();
    let store = SqliteStore::new(Database::open_in_memory().unwrap(), common::clock());
    let r = common::router(store, manual_entry);
    common::replay(&r, name, &recorded[name]).await
}

#[tokio::test]
async fn records_routes_answer_as_python_with_manual_entry() {
    let problems = scenario("manual", true).await;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[tokio::test]
async fn entry_rules_answer_as_python() {
    let problems = scenario("rules", false).await;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
