//! The import and inbox routes against Python's, from an empty database:
//! `tools/parity/python/record_imports_api.py` recorded Python's answers.
#![allow(clippy::unwrap_used)] // a test file

mod common;

use dhan_store::{Database, SqliteStore};
use serde_json::Value;

const RECORDED: &str = include_str!("../../../tools/parity/reference/api/imports.json");

#[tokio::test]
async fn import_and_inbox_routes_answer_as_python() {
    let store = SqliteStore::new(Database::open_in_memory().unwrap(), common::clock());
    let r = common::router(store, true);
    let recorded: Value = serde_json::from_str(RECORDED).unwrap();
    let problems = common::replay(&r, "imports", &recorded["steps"]).await;
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}
