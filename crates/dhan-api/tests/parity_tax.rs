//! The tax routes against Python's, on the made-up household of the tax service's parity
//! test copied into Dhanboard's: `tools/parity/python/record_tax_api.py` recorded Python's
//! answers.
#![allow(clippy::unwrap_used)] // a test file

mod common;

use std::path::Path;

use dhan_store::{Database, SqliteStore, migrate_from_python};
use serde_json::Value;

const RECORDED: &str = include_str!("../../../tools/parity/reference/api/tax.json");

#[tokio::test]
async fn tax_routes_answer_as_python_on_the_made_up_household() {
    let dir = std::env::temp_dir().join(format!("dhan-api-tax-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("household.sqlite");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/parity/reference/tax/household.sqlite"),
        &source,
    )
    .unwrap();
    let target = dir.join("dhanboard.db");
    migrate_from_python(&source, &target).unwrap();
    let store = SqliteStore::new(Database::open(&target).unwrap(), common::clock());
    let r = common::router(store, true);
    let recorded: Value = serde_json::from_str(RECORDED).unwrap();
    let problems = common::replay(&r, "household", &recorded["household"]).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}
