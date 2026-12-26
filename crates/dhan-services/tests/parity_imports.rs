//! Imports of made-up statements one after another, previewed (with the trial on a copy),
//! committed and two of them undone, against what the Python app recorded for the same
//! files (`tools/parity/python/record_imports.py`): every preview, every commit, and every
//! holding, transaction, valuation, deposit, fund balance and import batch at the end.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhan_domain::{Member, Pan};
use dhan_importers::ImportOptions;
use dhan_ports::{Backup, Clock, CorpActionFeed, CorpNotice, Store, UsdRates};
use dhan_services::ServiceError;
use dhan_services::imports::us::MonthlyRates;
use dhan_services::imports::{FileToRead, ImportService};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::{Date, date};
use serde_json::{Map, Value, json};

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        "2026-12-20T06:00:00Z".parse().expect("time")
    }
    fn today(&self) -> Date {
        date(2026, 12, 20)
    }
}

/// The recorder's made-up notices.
struct Notices;

impl CorpActionFeed for Notices {
    fn notices(&self, symbol: &str, from: Date, to: Date) -> Vec<CorpNotice> {
        let all: &[(Date, &str)] = match symbol {
            "TCS" => &[
                (date(2023, 6, 15), "Bonus 1:1"),
                (date(2023, 7, 20), "Interim Dividend - Rs 9 Per Share"),
                (date(2023, 7, 20), "Special Dividend - Rs 9 Per Share"),
            ],
            "PIDILITIND" => &[
                (
                    date(2023, 9, 1),
                    "Sub-Division / Split From Rs 2/- To Rs 1/-",
                ),
                (date(2024, 7, 10), "Final Dividend - Rs 11 Per Share"),
                (date(2023, 8, 1), "Dividend Re. 0.5 Per Share"),
            ],
            "ACME" => &[(date(2025, 2, 3), "Bonus 1:2 And Dividend - Rs 2 Per Share")],
            _ => &[],
        };
        all.iter()
            .filter(|(d, _)| from <= *d && *d <= to)
            .map(|(d, s)| CorpNotice {
                ex_date: *d,
                subject: (*s).to_owned(),
            })
            .collect()
    }
}

/// The recorder's made-up USD rate for every day of 2014 to 2026 but Sundays.
struct Rates;

impl UsdRates for Rates {
    fn usd_rates(&self) -> Result<BTreeMap<Date, f64>, String> {
        let start = date(2014, 1, 1);
        let mut out = BTreeMap::new();
        let mut day = start;
        while day <= date(2026, 12, 31) {
            if day.weekday() != jiff::civil::Weekday::Sunday {
                let days = (day - start).get_days();
                out.insert(
                    day,
                    dhan_domain::py_round(70.0 + f64::from(days) / 365.0, 2),
                );
            }
            day = day.tomorrow().expect("day");
        }
        Ok(out)
    }
}

struct NoBackup;

impl Backup for NoBackup {
    fn take(&self) -> Result<(), String> {
        Ok(())
    }
}

fn reference() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference")
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .expect("list")
        .iter()
        .map(|s| s.as_str().expect("text").to_owned())
        .collect()
}

fn error_kind(e: &ServiceError) -> &'static str {
    match e {
        ServiceError::Invalid(_) => "ValidationError",
        ServiceError::UnknownImporter(_) => "ValueError",
        ServiceError::Conflict(_) => "ConflictError",
        ServiceError::NotFound(_) => "NotFoundError",
        _ => "other",
    }
}

fn rows(conn: &rusqlite::Connection, sql: &str) -> Vec<Map<String, Value>> {
    let mut stmt = conn.prepare(sql).expect("query");
    let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    stmt.query_map([], |row| {
        let mut m = Map::new();
        for (i, name) in names.iter().enumerate() {
            let v = match row.get_ref(i)? {
                rusqlite::types::ValueRef::Integer(n) => json!(n),
                rusqlite::types::ValueRef::Real(x) => json!(x),
                rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                rusqlite::types::ValueRef::Null | rusqlite::types::ValueRef::Blob(_) => Value::Null,
            };
            m.insert(name.clone(), v);
        }
        Ok(m)
    })
    .expect("rows")
    .collect::<Result<_, _>>()
    .expect("rows")
}

/// Python's booleans and Rust's 0/1 alike; whole floats and integers alike.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Bool(x), Value::Number(n)) | (Value::Number(n), Value::Bool(x)) => {
            n.as_i64() == Some(i64::from(*x))
        }
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

fn compare_tables(want: &Value, conn: &rusqlite::Connection) -> Vec<String> {
    let queries = [
        (
            "assets",
            "SELECT id, member_id, name, identifier, mfapi_scheme_code, scheme_category, asset_type, asset_class, currency, is_active FROM assets ORDER BY id",
        ),
        (
            "transactions",
            "SELECT id, txn_id, asset_id, type, date, units, price_per_unit, forex_rate, amount_inr, charges_inr, lot_id, notes FROM transactions ORDER BY id",
        ),
        (
            "valuations",
            "SELECT id, asset_id, date, value_inr, source, notes FROM valuations ORDER BY id",
        ),
        (
            "deposits",
            "SELECT asset_id, bank, fd_type, principal_amount, interest_rate_pct, compounding, start_date, maturity_date, maturity_amount, is_matured, tds_applicable FROM deposits ORDER BY asset_id",
        ),
        (
            "cas_snapshots",
            "SELECT id, asset_id, date, closing_units, nav_price_inr, market_value_inr, total_cost_inr FROM cas_snapshots ORDER BY id",
        ),
        (
            "batches",
            "SELECT id, source, filename, member_id, period_start, period_end, inserted, skipped, pruned, undone_at IS NOT NULL AS undone FROM import_batches ORDER BY id",
        ),
    ];
    let mut lots: HashMap<String, String> = HashMap::new();
    let mut problems = Vec::new();
    for (table, sql) in queries {
        let mut got = rows(conn, sql);
        if table == "transactions" {
            for r in &mut got {
                if let Some(Value::String(l)) = r.get("lot_id").cloned() {
                    let n = lots.len();
                    let named = lots.entry(l).or_insert_with(|| format!("lot{n}")).clone();
                    r.insert("lot_id".into(), json!(named));
                }
            }
        }
        let want = want[table].as_array().expect("table");
        if want.len() != got.len() {
            problems.push(format!(
                "{table}: {} rows, Python {}",
                got.len(),
                want.len()
            ));
        }
        for (w, g) in want.iter().zip(&got) {
            for (k, wv) in w.as_object().expect("row") {
                let gv = g.get(k).unwrap_or(&Value::Null);
                if !same(wv, gv) {
                    problems.push(format!(
                        "{table} {}: {k} {gv} (Python {wv})",
                        w["id"].as_i64().or(w["asset_id"].as_i64()).unwrap_or(0)
                    ));
                }
            }
        }
    }
    problems
}

#[test]
#[allow(clippy::too_many_lines)]
fn imports_match_python() {
    let want: Value = serde_json::from_str(
        &std::fs::read_to_string(reference().join("imports/run.json")).expect("recording"),
    )
    .expect("json");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let path = std::env::temp_dir().join(format!(
        "dhan-imports-{}-{nanos}.sqlite",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let store = Arc::new(SqliteStore::new(
        Database::open(&path).expect("db"),
        Arc::new(Fixed),
    ));
    store
        .write(|r| {
            for (pan, name) in [("ABCDE1234F", "Asha"), ("ABCPB0002B", "Ravi")] {
                r.create_member(&Member {
                    id: 0,
                    pan: pan.parse::<Pan>().expect("pan"),
                    name: name.into(),
                    is_default: false,
                })?;
            }
            Ok::<_, dhan_ports::RepoError>(())
        })
        .expect("members");
    let service = ImportService::new(
        Arc::clone(&store),
        Arc::new(Fixed),
        Some(MonthlyRates::new(Arc::new(Rates))),
        Arc::new(Notices),
        Arc::new(NoBackup),
    );
    let mut problems = Vec::new();
    for (n, step) in want["steps"].as_array().expect("steps").iter().enumerate() {
        let name = step["file"].as_str().expect("file");
        let content = std::fs::read(reference().join(name)).expect("file");
        let file = FileToRead {
            source: step["source"].as_str().expect("source"),
            format: step["format"].as_str().expect("format"),
            content: &content,
            member_id: step["member_id"].as_i64(),
            options: ImportOptions {
                filename: Path::new(name)
                    .file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned(),
                user_inputs: step["user_inputs"].as_str().map(str::to_owned),
            },
            subject: step["subject"].as_str(),
        };
        let at = format!("step {} ({name})", n + 1);
        let preview = match service.preview(&file) {
            Ok(p) => p,
            Err(e) => {
                let expected = &step["error"];
                if expected.is_null() {
                    problems.push(format!("{at}: failed: {e}"));
                } else if expected[0] != error_kind(&e) || expected[1] != e.to_string() {
                    problems.push(format!("{at}: {} {e:?}, Python {expected}", error_kind(&e)));
                }
                continue;
            }
        };
        let p = &step["preview"];
        if p.is_null() {
            problems.push(format!("{at}: read, Python refused: {}", step["error"]));
            continue;
        }
        let got = json!({
            "new_count": preview.new_count,
            "duplicate_count": preview.duplicate_count,
            "txn_ids": preview.transactions.iter().map(|t| t.txn_id.clone()).collect::<Vec<_>>(),
            "warnings": preview.warnings,
            "risks": preview.risks,
            "notes": preview.notes,
        });
        for key in [
            "new_count",
            "duplicate_count",
            "txn_ids",
            "warnings",
            "risks",
            "notes",
        ] {
            if got[key] != p[key] {
                problems.push(format!("{at}: {key} {} (Python {})", got[key], p[key]));
            }
        }
        let done = service
            .commit(&preview.preview_id, true)
            .expect("commit")
            .expect("kept");
        let c = &step["commit"];
        let got = json!({"inserted": done.inserted, "skipped": done.skipped, "errors": done.errors, "pruned": done.pruned});
        if &got != c {
            problems.push(format!("{at}: commit {got} (Python {c})"));
        }
        let _ = strings(&p["warnings"]);
    }
    for undo in want["undos"].as_array().expect("undos") {
        let id = undo[0].as_i64().expect("id");
        let got = match service.undo(id) {
            Ok(_) => json!([id, "ok"]),
            Err(e) => json!([id, error_kind(&e), e.to_string()]),
        };
        if &got != undo {
            problems.push(format!("undo: {got} (Python {undo})"));
        }
    }
    let conn = rusqlite::Connection::open(&path).expect("open");
    problems.extend(compare_tables(&want["tables"], &conn));
    drop(conn);
    drop(service);
    drop(store);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    assert!(
        problems.is_empty(),
        "{} differences:\n{}",
        problems.len(),
        problems.join("\n")
    );
}
