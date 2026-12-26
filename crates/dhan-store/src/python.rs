//! `dhan migrate`: copies a database of the Python app into a new Dhanboard database, once.
//!
//! The Python file is only read. The new database is written beside the target name and
//! renamed into place once every row has been copied and checked, so a failed copy leaves
//! nothing behind.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};

use crate::db::Database;
use crate::error::StoreError;
use crate::file::create_private;

/// The Python app's last migration: `dhan migrate` reads databases at this one only.
pub const PYTHON_HEAD: &str = "a7c1e5d3b9f2";

/// What was copied: for each Python table, the rows read and the rows they became.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MigrateReport {
    /// Python table, rows read, Dhanboard table, rows written.
    pub tables: Vec<(String, i64, String, i64)>,
    /// Anything the owner should know, such as duplicate rows left out.
    pub notes: Vec<String>,
}

/// A Python table copied with one statement: its name, the Dhanboard table, and the
/// `INSERT ... SELECT` that copies it from the attached database `py`.
struct Copy {
    from: &'static str,
    to: &'static str,
    sql: &'static str,
}

/// The tables copied row for row, parents first. Their rows keep their IDs.
const COPIES: &[Copy] = &[
    Copy {
        from: "members",
        to: "members",
        sql: "INSERT INTO members (id, pan, name, is_default, addresses, created_at)
              SELECT m.id, m.pan, m.name, m.is_default,
                     (SELECT json_group_array(a.address ORDER BY a.id)
                        FROM py.member_addresses a WHERE a.member_id = m.id),
                     m.created_at
              FROM py.members m ORDER BY m.id",
    },
    Copy {
        from: "assets",
        to: "assets",
        sql: "INSERT INTO assets (id, member_id, name, identifier, mfapi_scheme_code, scheme_category,
                                  asset_type, asset_class, currency, is_active, notes, created_at,
                                  price_inr, price_fetched_at, price_source, price_is_stale)
              SELECT a.id, a.member_id, a.name, a.identifier, a.mfapi_scheme_code, a.scheme_category,
                     a.asset_type, a.asset_class, a.currency, a.is_active, a.notes, a.created_at,
                     p.price_inr, p.fetched_at, p.source, coalesce(p.is_stale, 0)
              FROM py.assets a LEFT JOIN py.price_cache p ON p.asset_id = a.id ORDER BY a.id",
    },
    Copy {
        from: "fd_details",
        to: "deposits",
        sql: "INSERT INTO deposits (asset_id, bank, fd_type, principal_amount, interest_rate_pct,
                                    compounding, start_date, maturity_date, maturity_amount, is_matured,
                                    tds_applicable, notes, created_at)
              SELECT asset_id, bank, fd_type, principal_amount, interest_rate_pct, compounding,
                     start_date, maturity_date, maturity_amount, is_matured, tds_applicable, notes,
                     created_at
              FROM py.fd_details ORDER BY id",
    },
    Copy {
        from: "transactions",
        to: "transactions",
        sql: "INSERT INTO transactions (id, txn_id, asset_id, type, date, units, price_per_unit,
                                        forex_rate, amount_inr, charges_inr, lot_id, notes, created_at)
              SELECT id, txn_id, asset_id, type, date, units, price_per_unit, forex_rate, amount_inr,
                     charges_inr, lot_id, notes, created_at
              FROM py.transactions ORDER BY id",
    },
    Copy {
        from: "valuations",
        to: "valuations",
        sql: "INSERT INTO valuations (id, asset_id, date, value_inr, source, notes, created_at)
              SELECT id, asset_id, date, value_inr, source, notes, created_at
              FROM py.valuations ORDER BY id",
    },
    Copy {
        from: "cas_snapshots",
        to: "cas_snapshots",
        sql: "INSERT INTO cas_snapshots (id, asset_id, date, closing_units, nav_price_inr,
                                         market_value_inr, total_cost_inr, created_at)
              SELECT id, asset_id, date, closing_units, nav_price_inr, market_value_inr,
                     total_cost_inr, created_at
              FROM py.cas_snapshots ORDER BY id",
    },
    Copy {
        from: "goals",
        to: "goals",
        sql: "INSERT INTO goals (id, name, target_amount_inr, target_date, assumed_return_pct,
                                 monthly_contribution_inr, notes, created_at)
              SELECT id, name, target_amount_inr, target_date, assumed_return_pct,
                     monthly_contribution_inr, notes, created_at
              FROM py.goals ORDER BY id",
    },
    Copy {
        from: "goal_allocations",
        to: "goal_allocations",
        sql: "INSERT INTO goal_allocations (id, goal_id, asset_id, allocation_pct)
              SELECT id, goal_id, asset_id, allocation_pct FROM py.goal_allocations ORDER BY id",
    },
    Copy {
        from: "tax_payments",
        to: "tax_payments",
        sql: "INSERT INTO tax_payments (id, member_id, fy_label, kind, description, paid_on, reference,
                                        amount_inr, created_at)
              SELECT id, member_id, fy_label, kind, description, paid_on, reference, amount_inr,
                     created_at
              FROM py.tax_payments ORDER BY id",
    },
    Copy {
        from: "tax_loss_carryforwards",
        to: "loss_carryforwards",
        sql: "INSERT INTO loss_carryforwards (id, member_id, fy_label, loss_type, amount_inr,
                                              remaining_inr, expires_fy_label, date_of_filing,
                                              created_at, updated_at)
              SELECT id, member_id, fy_label, loss_type, amount_inr, remaining_inr, expires_fy_label,
                     date_of_filing, created_at, updated_at
              FROM py.tax_loss_carryforwards ORDER BY id",
    },
    Copy {
        from: "import_batches",
        to: "import_batches",
        sql: "INSERT INTO import_batches (id, source, filename, member_id, period_start, period_end,
                                          inserted, skipped, pruned, changes, created_at, undone_at)
              SELECT id, source, filename, member_id, period_start, period_end, inserted, skipped,
                     pruned, changes, created_at, undone_at
              FROM py.import_batches ORDER BY id",
    },
    Copy {
        from: "inbox_messages",
        to: "inbox_messages",
        sql: "INSERT INTO inbox_messages (id, message_key, status, reason, created_at)
              SELECT id, message_key, status, reason, created_at FROM py.inbox_messages ORDER BY id",
    },
    Copy {
        from: "inbox_files",
        to: "inbox_files",
        sql: "INSERT INTO inbox_files (id, message_key, digest, filename, sender, subject, received_at,
                                       kind, member_id, status, reasons, added, matched, batch_id,
                                       created_at, updated_at)
              SELECT id, message_key, digest, filename, sender, subject, received_at, kind, member_id,
                     status, reasons, added, matched, batch_id, created_at, updated_at
              FROM py.inbox_files ORDER BY id",
    },
    Copy {
        from: "important_data",
        to: "family_info",
        sql: "INSERT INTO family_info (id, member_id, category, label, fields_json, notes, created_at)
              SELECT id, member_id, category, label, fields_json, notes, created_at
              FROM py.important_data ORDER BY id",
    },
    Copy {
        from: "itr_returns",
        to: "itr_returns",
        sql: "INSERT INTO itr_returns (id, member_id, fy_label, ay_label, revision, form_type, status,
                                       input_json, draft_json, output_json, schema_version,
                                       generated_at, created_at, updated_at)
              SELECT id, member_id, fy_label, ay_label, revision, form_type, status, input_json,
                     draft_json, output_json, schema_version, generated_at, created_at, updated_at
              FROM py.itr_returns ORDER BY id",
    },
];

/// Copies the Python app's database at `source` into a new Dhanboard database at `target`.
///
/// # Errors
/// When `target` or its journal files exist, `source` is not a Python app database at
/// [`PYTHON_HEAD`], or a row cannot be copied as it is; nothing is written then.
pub fn migrate_from_python(source: &Path, target: &Path) -> Result<MigrateReport, StoreError> {
    let source = std::fs::canonicalize(source)
        .ok()
        .filter(|p| p.is_file())
        .ok_or_else(|| StoreError::Migrate(format!("{} is not a file", source.display())))?;
    if target.symlink_metadata().is_ok() {
        return Err(StoreError::Migrate(format!(
            "{} already exists; name a new file for the Dhanboard database",
            target.display()
        )));
    }
    // An old journal beside the target would be read into the new database.
    for suffix in ["-wal", "-shm", "-journal"] {
        let left = with_suffix(target, suffix);
        if left.symlink_metadata().is_ok() {
            return Err(StoreError::Migrate(format!(
                "{} is left from an earlier database; move it away first",
                left.display()
            )));
        }
    }
    // A file of this run's own, so that nothing else is ever removed.
    let partial = with_suffix(target, &format!(".partial-{}", std::process::id()));
    create_private(&partial, true)
        .map_err(|e| StoreError::Migrate(format!("could not make {}: {e}", partial.display())))?;
    let result = copy(&source, &partial).and_then(|report| {
        publish(&partial, target)?;
        Ok(report)
    });
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(with_suffix(&partial, suffix));
    }
    result
}

/// Gives the finished database its name, never over a file that appeared meanwhile.
fn publish(partial: &Path, target: &Path) -> Result<(), StoreError> {
    match std::fs::hard_link(partial, target) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(StoreError::Migrate(format!(
                "{} appeared while copying; nothing was replaced",
                target.display()
            )))
        }
        // A file system without links: rename, having looked once more.
        Err(_) if target.symlink_metadata().is_err() => std::fs::rename(partial, target)
            .map_err(|e| StoreError::Migrate(format!("could not name the new database: {e}"))),
        Err(e) => Err(StoreError::Migrate(format!(
            "could not name the new database: {e}"
        ))),
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(suffix);
    path.with_file_name(name)
}

fn copy(source: &Path, partial: &Path) -> Result<MigrateReport, StoreError> {
    let mut db = Database::open(partial)?;
    let conn = db.connection();
    // The Python file is attached read-only: `dhan migrate` never changes it.
    conn.execute(
        "ATTACH DATABASE ?1 AS py",
        [format!("file:{}?mode=ro", uri_path(source))],
    )?;
    let report = {
        let tx = conn.transaction()?;
        check_source(&tx)?;
        let report = copy_rows(&tx)?;
        localize_received(&tx, &jiff::tz::TimeZone::system())?;
        tx.commit()?;
        report
    };
    conn.execute("DETACH DATABASE py", [])?;
    let problems: Vec<String> = {
        let mut check = conn.prepare("PRAGMA foreign_key_check")?;
        let rows = check.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<_, _>>()?
    };
    if !problems.is_empty() {
        return Err(StoreError::Migrate(format!(
            "rows of {} point to rows that are not there",
            problems.join(", ")
        )));
    }
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integrity != "ok" {
        return Err(StoreError::Migrate("the new database is damaged".into()));
    }
    // Leave one file: the write-ahead log goes into the database before it is named.
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
    drop(db);
    Ok(report)
}

/// A time Python kept as this computer's wall-clock time, as the UTC text the store keeps.
fn local_to_utc(text: &str, tz: &jiff::tz::TimeZone) -> Option<String> {
    let at: jiff::civil::DateTime = text.trim().replace(' ', "T").parse().ok()?;
    tz.to_timestamp(at).ok().map(crate::time::format_utc)
}

/// Python stored when each inbox email came as local time (`mailbox.py` drops the zone);
/// the store keeps UTC.
fn localize_received(tx: &Transaction<'_>, tz: &jiff::tz::TimeZone) -> Result<(), StoreError> {
    let rows: Vec<(i64, String)> = {
        let mut q =
            tx.prepare("SELECT id, received_at FROM inbox_files WHERE received_at IS NOT NULL")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    for (id, text) in rows {
        let utc = local_to_utc(&text, tz).ok_or_else(|| {
            StoreError::Migrate("an inbox file has a time that cannot be read".into())
        })?;
        tx.execute(
            "UPDATE inbox_files SET received_at = ?1 WHERE id = ?2",
            rusqlite::params![utc, id],
        )?;
    }
    Ok(())
}

/// A path as a `file:` URI wants it: `%`, `?` and `#` escaped.
fn uri_path(path: &Path) -> String {
    let mut out = String::new();
    for c in path.to_string_lossy().chars() {
        match c {
            '%' => out.push_str("%25"),
            '?' => out.push_str("%3f"),
            '#' => out.push_str("%23"),
            c => out.push(c),
        }
    }
    out
}

/// The attached file is a Python app database at [`PYTHON_HEAD`], made of plain tables.
fn check_source(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let kinds: Vec<(String, String)> = {
        let mut query = tx
            .prepare("SELECT type, name FROM py.sqlite_schema WHERE type IN ('table', 'view')")
            .map_err(|e| unreadable(&e))?;
        let rows = query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| unreadable(&e))?;
        rows.collect::<Result<_, _>>().map_err(|e| unreadable(&e))?
    };
    if !kinds.iter().any(|(_, name)| name == "alembic_version") {
        return Err(StoreError::Migrate(
            "the file to copy is not a database of the Python app".into(),
        ));
    }
    // The Python app makes tables only; a view in their place would run its own query.
    if kinds.iter().any(|(kind, _)| kind == "view") {
        return Err(StoreError::Migrate(
            "the file to copy has views, which the Python app never makes".into(),
        ));
    }
    let head: Option<String> = tx
        .query_row("SELECT version_num FROM py.alembic_version", [], |r| {
            r.get(0)
        })
        .optional()?;
    if head.as_deref() != Some(PYTHON_HEAD) {
        // Shown only when it looks like a migration name: the file's text stays off the screen.
        let named = head
            .filter(|h| h.len() <= 32 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .map_or_else(
                || "an unknown migration".to_owned(),
                |h| format!("migration {h}"),
            );
        return Err(StoreError::Migrate(format!(
            "the Python database is at {named}, not {PYTHON_HEAD}; bring it up to date by running \
             `uv run alembic upgrade head` in the Python app's backend folder, then copy it again"
        )));
    }
    Ok(())
}

fn unreadable(e: &rusqlite::Error) -> StoreError {
    if e.sqlite_error_code() == Some(rusqlite::ErrorCode::NotADatabase) {
        StoreError::Migrate("the file to copy is not an SQLite database".into())
    } else {
        StoreError::Migrate(format!(
            "the file to copy could not be read ({})",
            e.sqlite_error_code()
                .map_or_else(|| "unknown error".to_owned(), |c| format!("{c:?}"))
        ))
    }
}

fn count(tx: &Transaction<'_>, table: &str) -> Result<i64, StoreError> {
    // Table names come from the constants above, never from input.
    Ok(tx.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
}

fn copy_rows(tx: &Transaction<'_>) -> Result<MigrateReport, StoreError> {
    let mut report = MigrateReport::default();
    for c in COPIES {
        tx.execute(c.sql, []).map_err(|e| copy_error(c.from, &e))?;
        let (read, written) = record(&mut report, tx, c.from, c.to)?;
        if read != written {
            return Err(StoreError::Migrate(format!(
                "{} rows of {} became {written}",
                read, c.from
            )));
        }
    }
    copy_tax_years(tx)?;
    record(&mut report, tx, "member_tax_profiles", "tax_years")?;
    record(&mut report, tx, "income_items", "tax_years")?;
    copy_changes(tx)?;
    record(&mut report, tx, "import_changes", "import_changes")?;
    let dropped = copy_snapshots(tx)?;
    record(
        &mut report,
        tx,
        "portfolio_snapshots",
        "portfolio_snapshots",
    )?;
    if dropped > 0 {
        report.notes.push(format!(
            "{dropped} portfolio snapshots repeated a member and day; the latest of each was kept"
        ));
    }
    copy_settings(tx)?;
    for table in [
        "allocation_plan",
        "job_runs",
        "statement_reminders",
        "interest_rates",
    ] {
        record(&mut report, tx, table, "settings")?;
    }
    record(&mut report, tx, "member_addresses", "members")?;
    record(&mut report, tx, "price_cache", "assets")?;
    let unlinked_prices: i64 = tx.query_row(
        "SELECT count(*) FROM py.price_cache p WHERE p.asset_id NOT IN (SELECT id FROM py.assets)",
        [],
        |r| r.get(0),
    )?;
    if unlinked_prices > 0 {
        report.notes.push(format!(
            "{unlinked_prices} cached prices belonged to no holding and were left out"
        ));
    }
    let tables: BTreeSet<&str> = report.tables.iter().map(|t| t.0.as_str()).collect();
    debug_assert_eq!(tables.len(), 25, "every Python table but alembic_version");
    Ok(report)
}

/// Counts the rows read from a Python table and those in the Dhanboard table they went to.
fn record(
    report: &mut MigrateReport,
    tx: &Transaction<'_>,
    from: &str,
    to: &str,
) -> Result<(i64, i64), StoreError> {
    let read = count(tx, &format!("py.{from}"))?;
    let written = count(tx, to)?;
    report
        .tables
        .push((from.to_owned(), read, to.to_owned(), written));
    Ok((read, written))
}

fn copy_error(table: &str, e: &rusqlite::Error) -> StoreError {
    StoreError::Migrate(format!(
        "a row of {table} could not be copied as it is ({}); nothing was written",
        e.sqlite_error_code()
            .map_or_else(|| "unreadable".to_owned(), |c| format!("{c:?}"))
    ))
}

/// A member's year: the total income typed (`member_tax_profiles`) and the income by kind
/// (`income_items`).
fn copy_tax_years(tx: &Transaction<'_>) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO tax_years (member_id, fy_label, total_income_inr, income, created_at, updated_at)
         SELECT y.member_id, y.fy_label,
                p.total_income_inr,
                coalesce((SELECT json_group_object(i.kind, i.amount_inr ORDER BY i.id)
                            FROM py.income_items i
                           WHERE i.member_id = y.member_id AND i.fy_label = y.fy_label), '{}'),
                coalesce(p.created_at, strftime('%Y-%m-%d %H:%M:%f000', 'now')),
                coalesce(p.updated_at, strftime('%Y-%m-%d %H:%M:%f000', 'now'))
         FROM (SELECT member_id, fy_label FROM py.member_tax_profiles
               UNION SELECT member_id, fy_label FROM py.income_items) y
         LEFT JOIN py.member_tax_profiles p
                ON p.member_id = y.member_id AND p.fy_label = y.fy_label
         ORDER BY y.member_id, y.fy_label",
        [],
    )
    .map_err(|e| copy_error("member_tax_profiles", &e))?;
    Ok(())
}

/// The undo log. Rows of `fd_details` become rows of `deposits`, named by their holding,
/// and times are written as the columns hold them.
fn copy_changes(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let mut read = tx.prepare(
        "SELECT id, batch_id, table_name, row_id, asset_id, before, after
         FROM py.import_changes ORDER BY id",
    )?;
    let mut write = tx.prepare(
        "INSERT INTO import_changes (id, batch_id, table_name, row_id, asset_id, before, after)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    let mut rows = read.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let batch: i64 = row.get(1)?;
        let mut table: String = row.get(2)?;
        let mut row_id: i64 = row.get(3)?;
        let asset: i64 = row.get(4)?;
        let mut before = parse_change(row.get(5)?)?;
        let mut after = parse_change(row.get(6)?)?;
        if table == "fd_details" {
            "deposits".clone_into(&mut table);
            row_id = asset;
            for side in [&mut before, &mut after].into_iter().flatten() {
                side.shift_remove("id");
            }
        }
        for side in [&mut before, &mut after].into_iter().flatten() {
            if let Some(Value::String(at)) = side.get_mut("created_at") {
                *at = stored_time(at);
            }
            // Flags as the columns hold them.
            for value in side.values_mut() {
                if let Value::Bool(flag) = value {
                    *value = json!(i64::from(*flag));
                }
            }
        }
        let text = |side: Option<Map<String, Value>>| side.map(|m| Value::Object(m).to_string());
        write
            .execute(params![
                id,
                batch,
                table,
                row_id,
                asset,
                text(before),
                text(after)
            ])
            .map_err(|e| copy_error("import_changes", &e))?;
    }
    Ok(())
}

fn parse_change(text: Option<String>) -> Result<Option<Map<String, Value>>, StoreError> {
    match text.map(|t| serde_json::from_str::<Value>(&t)) {
        None | Some(Ok(Value::Null)) => Ok(None),
        Some(Ok(Value::Object(map))) => Ok(Some(map)),
        Some(_) => Err(StoreError::Migrate(
            "an entry of the import undo log is not readable".into(),
        )),
    }
}

/// Python's `isoformat()` (`2026-12-20T09:30:00` or with microseconds) as the columns hold
/// times (`2026-12-20 09:30:00.000000`).
fn stored_time(iso: &str) -> String {
    let mut out = iso.replacen('T', " ", 1);
    if out.len() == 19 {
        out.push_str(".000000");
    }
    out
}

/// Portfolio snapshots, one per member and day: where the Python database has more (its
/// unique key let household rows repeat), the latest is kept.
fn copy_snapshots(tx: &Transaction<'_>) -> Result<i64, StoreError> {
    tx.execute(
        "INSERT INTO portfolio_snapshots (id, member_id, date, total_value_paise, breakdown_json, created_at)
         SELECT id, member_id, date, total_value_paise, breakdown_json, created_at
         FROM py.portfolio_snapshots
         WHERE id IN (SELECT max(id) FROM py.portfolio_snapshots
                      GROUP BY coalesce(member_id, 0), date)
         ORDER BY id",
        [],
    )
    .map_err(|e| copy_error("portfolio_snapshots", &e))?;
    let read = count(tx, "py.portfolio_snapshots")?;
    let written = count(tx, "portfolio_snapshots")?;
    Ok(read - written)
}

/// The small tables that become settings: the allocation plan, the last run of each job,
/// the statement reminders put off, and the interest rates.
fn copy_settings(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let mut put = tx.prepare("INSERT INTO settings (key, value) VALUES (?1, ?2)")?;
    let plan: Option<Value> = tx
        .query_row(
            "SELECT equity_pct, debt_pct, gold_pct, band_pts FROM py.allocation_plan ORDER BY id LIMIT 1",
            [],
            |r| {
                Ok(json!({
                    "equity_pct": r.get::<_, Option<i64>>(0)?,
                    "debt_pct": r.get::<_, Option<i64>>(1)?,
                    "gold_pct": r.get::<_, Option<i64>>(2)?,
                    "band_pts": r.get::<_, i64>(3)?,
                }))
            },
        )
        .optional()?;
    if let Some(plan) = plan {
        put.execute(params!["allocation_plan", plan.to_string()])?;
    }
    put.execute(params!["job_runs", job_runs(tx)?.to_string()])?;
    let reminders = rows_as_json(
        tx,
        "SELECT member_id, kind, hidden_until FROM py.statement_reminders ORDER BY id",
        &["member_id", "kind", "hidden_until"],
    )?;
    put.execute(params!["statement_reminders", reminders.to_string()])?;
    let rates = rows_as_json(
        tx,
        "SELECT instrument, rate_pct, effective_from, effective_to, fy_label
         FROM py.interest_rates ORDER BY id",
        &[
            "instrument",
            "rate_pct",
            "effective_from",
            "effective_to",
            "fy_label",
        ],
    )?;
    put.execute(params!["interest_rates", rates.to_string()])?;
    Ok(())
}

/// For each job, its last finished run and its last successful one: all the Python app read
/// of `job_runs`.
fn job_runs(tx: &Transaction<'_>) -> Result<Value, StoreError> {
    let runs = rows_as_json(
        tx,
        "SELECT job, started_at, finished_at, ok, detail FROM py.job_runs
         WHERE finished_at IS NOT NULL ORDER BY finished_at, id",
        &["job", "started_at", "finished_at", "ok", "detail"],
    )?;
    let mut jobs = Map::new();
    for run in runs.as_array().into_iter().flatten() {
        let Some(job) = run["job"].as_str() else {
            continue;
        };
        let mut kept = run.clone();
        if let Some(fields) = kept.as_object_mut() {
            fields.shift_remove("job");
            if let Some(ok) = fields.get("ok").and_then(Value::as_i64) {
                fields.insert("ok".into(), Value::Bool(ok != 0));
            }
        }
        let entry = jobs
            .entry(job.to_owned())
            .or_insert_with(|| json!({"last": null, "last_ok": null}));
        if kept["ok"] == Value::Bool(true) {
            entry["last_ok"] = kept.clone();
        }
        entry["last"] = kept;
    }
    Ok(Value::Object(jobs))
}

fn rows_as_json(tx: &Transaction<'_>, sql: &str, names: &[&str]) -> Result<Value, StoreError> {
    let mut query = tx.prepare(sql)?;
    let mut rows = query.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let mut fields = Map::new();
        for (i, name) in names.iter().enumerate() {
            let value = match row.get_ref(i)? {
                rusqlite::types::ValueRef::Null => Value::Null,
                rusqlite::types::ValueRef::Integer(n) => json!(n),
                rusqlite::types::ValueRef::Real(x) => json!(x),
                rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                rusqlite::types::ValueRef::Blob(_) => {
                    return Err(StoreError::Migrate(format!(
                        "a value of {name} is not text or a number"
                    )));
                }
            };
            fields.insert((*name).to_owned(), value);
        }
        out.push(Value::Object(fields));
    }
    Ok(Value::Array(out))
}

#[cfg(test)]
mod local_times {
    use super::local_to_utc;

    #[test]
    fn inbox_times_become_utc() {
        let india = jiff::tz::TimeZone::get("Asia/Kolkata").expect("zone");
        assert_eq!(
            local_to_utc("2026-11-14 09:00:00.000000", &india).as_deref(),
            Some("2026-11-14 03:30:00.000000")
        );
        assert_eq!(
            local_to_utc("2026-11-14 09:00:00", &india).as_deref(),
            Some("2026-11-14 03:30:00.000000")
        );
        assert_eq!(local_to_utc("not a time", &india), None);
    }
}
