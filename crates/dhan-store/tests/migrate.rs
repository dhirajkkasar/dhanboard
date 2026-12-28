//! `dhan migrate` on the Python app's demo database (made-up data, written by
//! `tools/parity/python/record_store.py`): every row reads back as Python wrote it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use dhan_domain::Instrument;
use dhan_ports::{AssetFilter, Clock, RepoError, Store};
use dhan_store::{Database, PYTHON_HEAD, SqliteStore, StoreError, migrate_from_python};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::{Map, Value, json};

fn reference() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference/store")
}

/// A fresh folder for one test.
fn scratch() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "dhan-store-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

/// The demo database copied into a scratch folder, with `change` applied to the copy.
fn python_copy(change: &str) -> (PathBuf, PathBuf) {
    let dir = scratch();
    let source = dir.join("portfolio.db");
    std::fs::copy(reference().join("demo.sqlite"), &source).expect("copy");
    if !change.is_empty() {
        Connection::open(&source)
            .expect("open")
            .execute_batch(change)
            .expect("change");
    }
    (dir.clone(), source)
}

fn rows(conn: &Connection, sql: &str) -> Vec<Map<String, Value>> {
    let mut query = conn.prepare(sql).expect("query");
    let names: Vec<String> = query.column_names().map(str::to_owned).collect();
    let mut found = query.query([]).expect("rows");
    let mut out = Vec::new();
    while let Some(row) = found.next().expect("row") {
        let mut fields = Map::new();
        for (i, name) in names.iter().enumerate() {
            let value = match row.get_ref(i).expect("value") {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(x) => json!(x),
                ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                ValueRef::Blob(_) => panic!("blob"),
            };
            fields.insert(name.clone(), value);
        }
        out.push(fields);
    }
    out
}

fn as_json(v: &Value) -> Value {
    v.as_str()
        .map_or(Value::Null, |t| serde_json::from_str(t).expect("json"))
}

fn python_rows(table: &str) -> Vec<Map<String, Value>> {
    let all: Value = serde_json::from_str(
        &std::fs::read_to_string(reference().join("rows.json")).expect("rows.json"),
    )
    .expect("json");
    all[table]
        .as_array()
        .expect("table")
        .iter()
        .map(|r| r.as_object().expect("row").clone())
        .collect()
}

fn without(mut row: Map<String, Value>, keys: &[&str]) -> Map<String, Value> {
    for k in keys {
        row.shift_remove(*k);
    }
    row
}

fn migrated() -> Connection {
    let (dir, source) = python_copy("");
    let target = dir.join("dhanboard.db");
    let report = migrate_from_python(&source, &target).expect("migrated");
    assert_eq!(report.notes, Vec::<String>::new());
    assert_eq!(
        report.tables.len(),
        25,
        "every Python table but alembic_version"
    );
    Connection::open(target).expect("open")
}

/// A time of this computer's clock, as the UTC text the store keeps.
fn in_utc(local: &Value) -> Value {
    let at: jiff::civil::DateTime = local
        .as_str()
        .and_then(|t| t.replace(' ', "T").parse().ok())
        .expect("a time");
    let utc = jiff::tz::TimeZone::system()
        .to_timestamp(at)
        .expect("a moment")
        .to_zoned_datetime(jiff::tz::TimeZone::UTC);
    utc.strftime("%Y-%m-%d %H:%M:%S%.6f").to_string().into()
}

#[test]
fn tables_copied_row_for_row_read_back_unchanged() {
    let conn = migrated();
    for (python, ours, dropped) in [
        ("transactions", "transactions", &[][..]),
        ("valuations", "valuations", &[]),
        ("cas_snapshots", "cas_snapshots", &[]),
        ("goals", "goals", &[]),
        ("goal_allocations", "goal_allocations", &[]),
        ("tax_payments", "tax_payments", &[]),
        ("tax_loss_carryforwards", "loss_carryforwards", &[]),
        ("import_batches", "import_batches", &[]),
        ("inbox_files", "inbox_files", &[]),
        ("inbox_messages", "inbox_messages", &[]),
        ("important_data", "family_info", &[]),
        ("portfolio_snapshots", "portfolio_snapshots", &[]),
        ("itr_returns", "itr_returns", &[]),
        ("import_changes", "import_changes", &[]),
        ("fd_details", "deposits", &["id"][..]),
        ("members", "members", &[]),
    ] {
        let want: Vec<_> = python_rows(python)
            .into_iter()
            .map(|r| without(r, dropped))
            .collect();
        let got: Vec<_> = rows(&conn, &format!("SELECT * FROM {ours} ORDER BY rowid"))
            .into_iter()
            .map(|r| without(r, &["addresses"]))
            .collect();
        assert_eq!(got.len(), want.len(), "{python}");
        for (g, w) in got.iter().zip(&want) {
            for (k, v) in w {
                if matches!(k.as_str(), "before" | "after") {
                    // JSON as text: the same values, written more tightly.
                    assert_eq!(g.get(k).map(as_json), Some(as_json(v)), "{python}.{k}");
                    continue;
                }
                if k == "received_at" && !v.is_null() {
                    // Python's was this computer's time; ours is UTC.
                    assert_eq!(g.get(k), Some(&in_utc(v)), "{python}.{k}");
                    continue;
                }
                assert_eq!(g.get(k), Some(v), "{python}.{k}");
            }
            assert_eq!(g.len(), w.len(), "{python}: {g:?}");
        }
    }
}

#[test]
fn folded_tables_read_back_unchanged() {
    let conn = migrated();
    // Assets, with the cached price beside them.
    let assets = rows(&conn, "SELECT * FROM assets ORDER BY id");
    let price = [
        "price_inr",
        "price_fetched_at",
        "price_source",
        "price_is_stale",
    ];
    let bare: Vec<_> = assets.iter().map(|a| without(a.clone(), &price)).collect();
    assert_eq!(bare, python_rows("assets"));
    let prices: BTreeSet<String> = assets
        .iter()
        .filter(|a| !a["price_inr"].is_null())
        .map(|a| {
            json!([
                a["id"],
                a["price_inr"],
                a["price_fetched_at"],
                a["price_source"],
                a["price_is_stale"]
            ])
            .to_string()
        })
        .collect();
    let want: BTreeSet<String> = python_rows("price_cache")
        .iter()
        .map(|p| {
            json!([
                p["asset_id"],
                p["price_inr"],
                p["fetched_at"],
                p["source"],
                p["is_stale"]
            ])
            .to_string()
        })
        .collect();
    assert_eq!(prices, want);
    // Members' addresses, in the order they were added.
    let members = rows(&conn, "SELECT id, addresses FROM members ORDER BY id");
    let mut addresses = Vec::new();
    for m in &members {
        let list: Vec<String> =
            serde_json::from_str(m["addresses"].as_str().expect("json")).expect("list");
        addresses.extend(
            list.into_iter()
                .map(|a| (m["id"].clone(), Value::String(a))),
        );
    }
    let want: Vec<_> = python_rows("member_addresses")
        .into_iter()
        .map(|a| (a["member_id"].clone(), a["address"].clone()))
        .collect();
    assert_eq!(addresses, want);
}

#[test]
fn tax_years_hold_the_typed_totals_and_income_by_kind() {
    let conn = migrated();
    let years = rows(&conn, "SELECT * FROM tax_years");
    let year = |member: &Value, fy: &Value| {
        years
            .iter()
            .find(|y| &y["member_id"] == member && &y["fy_label"] == fy)
            .expect("a year")
            .clone()
    };
    for p in python_rows("member_tax_profiles") {
        let y = year(&p["member_id"], &p["fy_label"]);
        for k in ["total_income_inr", "created_at", "updated_at"] {
            assert_eq!(y[k], p[k], "{k}");
        }
    }
    let items = python_rows("income_items");
    for i in &items {
        let y = year(&i["member_id"], &i["fy_label"]);
        let income: Value =
            serde_json::from_str(y["income"].as_str().expect("json")).expect("json");
        assert_eq!(income[i["kind"].as_str().expect("kind")], i["amount_inr"]);
    }
    // A year with income and no typed total has no total.
    let only_income = years
        .iter()
        .find(|y| y["fy_label"] == "2026-27")
        .expect("income alone");
    assert_eq!(only_income["total_income_inr"], Value::Null);
}

#[test]
fn small_tables_become_settings() {
    let conn = migrated();
    let settings: Map<String, Value> = rows(&conn, "SELECT key, value FROM settings")
        .into_iter()
        .map(|r| {
            (
                r["key"].as_str().expect("key").to_owned(),
                serde_json::from_str(r["value"].as_str().expect("value")).expect("json"),
            )
        })
        .collect();
    let plan = python_rows("allocation_plan").remove(0);
    assert_eq!(
        settings["allocation_plan"],
        Value::Object(without(plan, &["id"]))
    );
    let reminders: Vec<Value> = python_rows("statement_reminders")
        .into_iter()
        .map(|r| Value::Object(without(r, &["id"])))
        .collect();
    assert_eq!(settings["statement_reminders"], Value::Array(reminders));
    let rates: Vec<Value> = python_rows("interest_rates")
        .into_iter()
        .map(|r| Value::Object(without(r, &["id"])))
        .collect();
    assert_eq!(settings["interest_rates"], Value::Array(rates));
    // The last finished run of a job, and its last good one; one still running is no run.
    let jobs = &settings["job_runs"];
    assert_eq!(jobs["prices"]["last"]["ok"], json!(false));
    assert_eq!(
        jobs["prices"]["last"]["detail"],
        json!("Yahoo did not answer")
    );
    assert_eq!(jobs["prices"]["last_ok"]["ok"], json!(true));
    assert_eq!(
        jobs["prices"]["last"]["started_at"],
        json!("2026-12-21 09:00:00.000000")
    );
    assert_eq!(
        jobs["prices"]["last"]["finished_at"],
        json!("2026-12-21 09:01:00.000000")
    );
    assert_eq!(
        jobs["prices"]["last_ok"]["finished_at"],
        json!("2026-12-20 09:30:00.123456")
    );
    assert!(jobs.get("backup").is_none());
}

#[test]
fn the_copy_opens_as_a_dhanboard_database_and_the_python_file_is_unchanged() {
    let (dir, source) = python_copy("");
    let before = std::fs::read(&source).expect("read");
    let target = dir.join("dhanboard.db");
    migrate_from_python(&source, &target).expect("migrated");
    assert_eq!(std::fs::read(&source).expect("read"), before);
    let db = Database::open(&target).expect("opens");
    assert_eq!(db.tables().expect("tables"), dhan_store::TABLES);
    assert!(!dir.join("dhanboard.db.partial").exists());
    // The Python file itself is refused by Dhanboard, with the way out.
    assert!(matches!(Database::open(&source), Err(StoreError::Python)));
}

fn refused(change: &str, target_exists: bool) -> String {
    let (dir, source) = python_copy(change);
    let target = dir.join("dhanboard.db");
    if target_exists {
        std::fs::write(&target, b"mine").expect("write");
    }
    let err = migrate_from_python(&source, &target).expect_err("refused");
    let left: Vec<_> = std::fs::read_dir(&dir)
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("partial"))
        .collect();
    assert_eq!(left, Vec::<String>::new(), "nothing half-written is left");
    if target_exists {
        assert_eq!(std::fs::read(&target).expect("read"), b"mine");
    }
    err.to_string()
}

#[test]
fn an_existing_target_is_never_overwritten() {
    assert!(refused("", true).contains("already exists"));
}

#[test]
fn a_python_database_at_another_migration_is_refused() {
    let message = refused(
        "UPDATE alembic_version SET version_num = 'f3b7d4e9a1c6'",
        false,
    );
    assert!(message.contains("f3b7d4e9a1c6") && message.contains(PYTHON_HEAD));
}

#[test]
fn a_row_that_cannot_be_copied_as_it_is_stops_the_copy() {
    let message = refused(
        "UPDATE transactions SET amount_inr = 'lots' WHERE id = 3",
        false,
    );
    assert!(message.contains("transactions"), "{message}");
    assert!(!message.contains("lots"), "values stay out of messages");
}

#[test]
fn rows_pointing_nowhere_stop_the_copy() {
    let message = refused(
        "PRAGMA foreign_keys = OFF; UPDATE valuations SET asset_id = 9999 WHERE id = 1",
        false,
    );
    assert!(message.contains("valuations"), "{message}");
}

#[test]
fn a_file_that_is_not_a_python_database_is_refused() {
    let dir = scratch();
    let other = dir.join("other.db");
    Connection::open(&other)
        .expect("open")
        .execute_batch("CREATE TABLE notes (x)")
        .expect("make");
    let err = migrate_from_python(&other, &dir.join("new.db")).expect_err("refused");
    assert!(err.to_string().contains("not a database of the Python app"));
    let text = dir.join("text.db");
    std::fs::write(&text, b"hello").expect("write");
    assert!(migrate_from_python(&text, &dir.join("new2.db")).is_err());
    assert!(!dir.join("new2.db").exists());
}

#[test]
fn repeated_household_snapshots_keep_the_latest() {
    let (dir, source) = python_copy(
        "INSERT INTO portfolio_snapshots (date, total_value_paise, breakdown_json, created_at, member_id)
         SELECT date, total_value_paise + 1, breakdown_json, created_at, NULL
         FROM portfolio_snapshots WHERE member_id IS NULL ORDER BY date LIMIT 1",
    );
    let target = dir.join("dhanboard.db");
    let report = migrate_from_python(&source, &target).expect("migrated");
    assert_eq!(report.notes.len(), 1, "{:?}", report.notes);
    let conn = Connection::open(&target).expect("open");
    let kept: i64 = conn
        .query_row(
            "SELECT total_value_paise FROM portfolio_snapshots WHERE member_id IS NULL ORDER BY date LIMIT 1",
            [],
            |r| r.get(0),
        )
        .expect("kept");
    let first = python_rows("portfolio_snapshots")
        .into_iter()
        .filter(|s| s["member_id"].is_null())
        .min_by_key(|s| s["date"].as_str().expect("date").to_owned())
        .expect("one");
    assert_eq!(
        kept,
        first["total_value_paise"].as_i64().expect("paise") + 1
    );
}

#[test]
fn leftover_journal_files_of_the_target_stop_the_copy() {
    let (dir, source) = python_copy("");
    let target = dir.join("dhanboard.db");
    std::fs::write(dir.join("dhanboard.db-wal"), b"old").expect("write");
    let err = migrate_from_python(&source, &target).expect_err("refused");
    assert!(err.to_string().contains("dhanboard.db-wal"), "{err}");
    assert!(!target.exists());
}

#[test]
fn a_source_named_like_a_partial_file_is_kept() {
    let (dir, source) = python_copy("");
    let odd = dir.join("dhanboard.db.partial");
    std::fs::rename(&source, &odd).expect("rename");
    let before = std::fs::read(&odd).expect("read");
    migrate_from_python(&odd, &dir.join("dhanboard.db")).expect("migrated");
    assert_eq!(std::fs::read(&odd).expect("still there"), before);
}

#[cfg(unix)]
#[test]
fn the_new_database_is_private_to_its_owner() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, source) = python_copy("");
    let target = dir.join("dhanboard.db");
    migrate_from_python(&source, &target).expect("migrated");
    let mode = std::fs::metadata(&target)
        .expect("meta")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_source_with_views_is_refused() {
    let message = refused(
        "DROP TABLE member_addresses;
         CREATE VIEW member_addresses AS SELECT 1 AS id, 1 AS member_id, 'a@example.com' AS address",
        false,
    );
    assert!(message.contains("views"), "{message}");
}

#[test]
fn a_python_database_in_wal_mode_is_read_whole() {
    let (dir, source) = python_copy("");
    let writer = Connection::open(&source).expect("open");
    writer
        .pragma_update(None, "journal_mode", "WAL")
        .expect("wal");
    writer
        .pragma_update(None, "wal_autocheckpoint", 0)
        .expect("no checkpoint");
    writer
        .execute(
            "INSERT INTO members (pan, name, is_default, created_at) VALUES ('ABCPX1234F', 'Late', 0, '2026-12-22 00:00:00.000000')",
            [],
        )
        .expect("insert");
    // The row is in the write-ahead log only, with the writer still open.
    let target = dir.join("dhanboard.db");
    migrate_from_python(&source, &target).expect("migrated");
    let conn = Connection::open(&target).expect("open");
    let (name, addresses): (String, String) = conn
        .query_row(
            "SELECT name, addresses FROM members WHERE pan = 'ABCPX1234F'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("copied");
    assert_eq!((name.as_str(), addresses.as_str()), ("Late", "[]"));
    drop(writer);
}

#[test]
fn undo_log_entries_of_deposits_are_named_by_their_holding() {
    let (dir, source) = python_copy(
        r#"INSERT INTO import_changes (batch_id, table_name, row_id, asset_id, before, after)
           VALUES (1, 'fd_details', 7, 3, NULL,
                   '{"id": 7, "asset_id": 3, "bank": "SBI", "is_matured": false, "tds_applicable": true, "created_at": "2026-12-21T09:00:00"}')"#,
    );
    let target = dir.join("dhanboard.db");
    migrate_from_python(&source, &target).expect("migrated");
    let conn = Connection::open(&target).expect("open");
    let (table, row, after): (String, i64, String) = conn
        .query_row(
            "SELECT table_name, row_id, after FROM import_changes ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("entry");
    assert_eq!((table.as_str(), row), ("deposits", 3));
    let after: Value = serde_json::from_str(&after).expect("json");
    assert_eq!(
        after,
        json!({"asset_id": 3, "bank": "SBI", "is_matured": 0, "tds_applicable": 1,
               "created_at": "2026-12-21 09:00:00.000000"})
    );
}

struct Now;

impl Clock for Now {
    fn now(&self) -> jiff::Timestamp {
        jiff::Timestamp::UNIX_EPOCH
    }
}

#[test]
fn every_migrated_row_reads_through_the_repositories() {
    let (dir, source) = python_copy("");
    let target = dir.join("dhanboard.db");
    migrate_from_python(&source, &target).expect("migrated");
    let store = SqliteStore::new(
        Database::open(&target).expect("opens"),
        std::sync::Arc::new(Now),
    );
    let counts = store
        .read(|r| {
            let members = r.members()?;
            let assets = r.assets(&AssetFilter::default())?;
            let mut txns = 0;
            let mut valuations = 0;
            let mut deposits = 0;
            let mut prices = 0;
            for a in &assets {
                txns += r.txns_of_asset(a.id)?.len();
                valuations += r.valuations_of_asset(a.id)?.len();
                deposits += usize::from(r.deposit(a.id)?.is_some());
                prices += usize::from(r.price(a.id)?.is_some());
                r.latest_cas_snapshot(a.id, None)?;
                r.allocations_of_asset(a.id)?;
            }
            let goals = r.goals()?.len();
            let family = r.family_infos(None, None)?.len();
            let snapshots = r.snapshots(None, None, None)?.len();
            let mut years = 0;
            for m in &members {
                years += r.tax_years(m.id)?.len();
                r.tax_payments(m.id, "2025-26")?;
                r.losses(m.id)?;
                r.itr_returns(m.id)?;
            }
            let batches = r.batches(None)?;
            let batch = r.batch(batches[0].id)?.expect("batch");
            let files = r.inbox_files(None)?.len();
            let plan = r.allocation_plan()?;
            let ppf = r.stored_interest_rates(Instrument::Ppf)?.expect("copied");
            let ran = r.last_job_run("prices", true)?.expect("a good run");
            assert!(ran.ok);
            Ok::<_, RepoError>(vec![
                members.len(),
                assets.len(),
                txns,
                valuations,
                deposits,
                prices,
                goals,
                family,
                snapshots,
                years,
                batch.changes.len(),
                files,
                plan.targets.len(),
                ppf.len(),
            ])
        })
        .expect("read");
    let rows = |t: &str| python_rows(t).len();
    assert_eq!(
        counts,
        vec![
            rows("members"),
            rows("assets"),
            rows("transactions"),
            rows("valuations"),
            rows("fd_details"),
            rows("price_cache"),
            rows("goals"),
            rows("important_data"),
            rows("portfolio_snapshots"),
            3,
            rows("import_changes"),
            rows("inbox_files"),
            2,
            python_rows("interest_rates")
                .iter()
                .filter(|r| r["instrument"] == "PPF")
                .count(),
        ]
    );
}
