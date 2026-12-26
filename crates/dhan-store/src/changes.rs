//! The undo log: what an import wrote to holdings, row by row, and how to put it back.
//!
//! While tracking, temporary triggers on the holdings tables note each row as it was before
//! its first change, so that every write is caught, whichever repository makes it. Asset
//! prices are left out: a price looked up later is no change to the holding.

use std::collections::{BTreeSet, HashSet};

use dhan_ports::{RepoError, RepoResult, RowChange};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::{Map, Value};

use crate::sql::Sql;

/// A table whose rows make up a holding, and the column that names a row.
pub(crate) struct Tracked {
    pub name: &'static str,
    pub key: &'static str,
}

/// Parents first: rows are put back in this order and removed in the reverse.
pub(crate) const TRACKED: [Tracked; 5] = [
    Tracked {
        name: "assets",
        key: "id",
    },
    Tracked {
        name: "transactions",
        key: "id",
    },
    Tracked {
        name: "valuations",
        key: "id",
    },
    Tracked {
        name: "cas_snapshots",
        key: "id",
    },
    Tracked {
        name: "deposits",
        key: "asset_id",
    },
];

/// Columns that are no part of the holding's record.
const UNTRACKED: [&str; 4] = [
    "price_inr",
    "price_fetched_at",
    "price_source",
    "price_is_stale",
];

fn tracked(name: &str) -> RepoResult<&'static Tracked> {
    TRACKED
        .iter()
        .find(|t| t.name == name)
        .ok_or_else(|| RepoError::Storage("an undo entry names a table that is not tracked".into()))
}

/// The table's tracked columns, in their order.
fn columns(tx: &Transaction<'_>, table: &Tracked) -> RepoResult<Vec<String>> {
    let mut query = tx
        .prepare_cached("SELECT name FROM pragma_table_info(?1) ORDER BY cid")
        .sql()?;
    let names = query
        .query_map([table.name], |r| r.get::<_, String>(0))
        .sql()?;
    let names: Vec<String> = names.collect::<Result<_, _>>().sql()?;
    // The names go into SQL text: only plain ones, as the schema has.
    if names.iter().any(|n| !plain(n)) {
        return Err(RepoError::Storage(format!(
            "{} has a column the schema does not",
            table.name
        )));
    }
    Ok(names
        .into_iter()
        .filter(|n| !UNTRACKED.contains(&n.as_str()))
        .collect())
}

/// A name of lower-case letters, digits and underscores, starting with a letter or `_`.
fn plain(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// `json_object('a', <alias>.a, ...)` of the tracked columns.
fn as_json(columns: &[String], alias: &str) -> String {
    let fields: Vec<String> = columns
        .iter()
        .map(|c| format!("'{c}', {alias}.\"{c}\""))
        .collect();
    format!("json_object({})", fields.join(", "))
}

pub(crate) fn start(tx: &Transaction<'_>) -> RepoResult<()> {
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS row_log (
             seq INTEGER PRIMARY KEY, table_name TEXT NOT NULL, row_id INTEGER NOT NULL, before TEXT
         );
         DELETE FROM temp.row_log;",
    )
    .sql()?;
    for table in &TRACKED {
        let cols = columns(tx, table)?;
        let (name, key) = (table.name, table.key);
        let old = as_json(&cols, "OLD");
        tx.execute_batch(&format!(
            "CREATE TEMP TRIGGER IF NOT EXISTS track_{name}_insert AFTER INSERT ON main.{name} BEGIN
                 INSERT INTO temp.row_log (table_name, row_id, before) VALUES ('{name}', NEW.{key}, NULL);
             END;
             CREATE TEMP TRIGGER IF NOT EXISTS track_{name}_update AFTER UPDATE ON main.{name} BEGIN
                 INSERT INTO temp.row_log (table_name, row_id, before) VALUES ('{name}', OLD.{key}, {old});
                 INSERT INTO temp.row_log (table_name, row_id, before)
                     SELECT '{name}', NEW.{key}, NULL WHERE NEW.{key} IS NOT OLD.{key};
             END;
             CREATE TEMP TRIGGER IF NOT EXISTS track_{name}_delete AFTER DELETE ON main.{name} BEGIN
                 INSERT INTO temp.row_log (table_name, row_id, before) VALUES ('{name}', OLD.{key}, {old});
             END;"
        ))
        .sql()?;
    }
    Ok(())
}

/// Stops tracking if it is on. Every unit of work ends with this, so that nothing is
/// tracked beyond the work that asked.
pub(crate) fn end(tx: &Transaction<'_>) -> RepoResult<()> {
    let on: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM temp.sqlite_schema WHERE name = 'row_log'",
            [],
            |r| r.get(0),
        )
        .optional()
        .sql()?;
    if on.is_some() { stop(tx) } else { Ok(()) }
}

fn stop(tx: &Transaction<'_>) -> RepoResult<()> {
    for table in &TRACKED {
        let name = table.name;
        tx.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS temp.track_{name}_insert;
             DROP TRIGGER IF EXISTS temp.track_{name}_update;
             DROP TRIGGER IF EXISTS temp.track_{name}_delete;"
        ))
        .sql()?;
    }
    tx.execute_batch("DROP TABLE IF EXISTS temp.row_log").sql()
}

/// The tracked columns of one row as it is now; `None` when it is not there.
pub(crate) fn read_row(
    tx: &Transaction<'_>,
    table: &Tracked,
    row_id: i64,
) -> RepoResult<Option<Map<String, Value>>> {
    let cols = columns(tx, table)?;
    let text: Option<String> = tx
        .query_row(
            &format!(
                "SELECT {} FROM main.{} AS r WHERE {} = ?1",
                as_json(&cols, "r"),
                table.name,
                table.key
            ),
            [row_id],
            |r| r.get(0),
        )
        .optional()
        .sql()?;
    text.map(|t| parse(&t)).transpose()
}

fn parse(text: &str) -> RepoResult<Map<String, Value>> {
    match serde_json::from_str(text) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(RepoError::Storage(
            "an undo entry is not a JSON object".into(),
        )),
    }
}

/// Each row changed since [`start`], as it was then and as it is now, in the order first
/// changed. Rows changed and changed back are left out. Tracking stops.
pub(crate) fn take(tx: &Transaction<'_>) -> RepoResult<Vec<RowChange>> {
    let logged: RepoResult<Vec<(String, i64, Option<String>)>> = (|| {
        let mut query = tx
            .prepare("SELECT table_name, row_id, before FROM temp.row_log ORDER BY seq")
            .sql()?;
        let rows = query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .sql()?;
        rows.collect::<Result<_, _>>().sql()
    })();
    stop(tx)?;
    let logged = logged?;
    let mut first: Vec<(String, i64, Option<String>)> = Vec::new();
    let mut seen: HashSet<(String, i64)> = HashSet::new();
    for (table, row, before) in logged {
        if seen.insert((table.clone(), row)) {
            first.push((table, row, before));
        }
    }
    let mut changes = Vec::new();
    for (table_name, row_id, before) in first {
        let table = tracked(&table_name)?;
        let before = before.map(|b| parse(&b)).transpose()?;
        let after = read_row(tx, table, row_id)?;
        if before == after {
            continue;
        }
        let row = after.as_ref().or(before.as_ref());
        let asset_id = if table.name == "assets" {
            row_id
        } else {
            row.and_then(|r| r.get("asset_id"))
                .and_then(Value::as_i64)
                .ok_or_else(|| RepoError::Storage("a changed row names no holding".into()))?
        };
        changes.push(RowChange {
            table_name,
            row_id,
            asset_id,
            before,
            after,
        });
    }
    Ok(changes)
}

/// The row as it is now matches what the import left, column by column of what it left.
fn as_left(now: Option<&Map<String, Value>>, left: Option<&Map<String, Value>>) -> bool {
    match (now, left) {
        (None, None) => true,
        // An entry that names no column cannot show the row is as left.
        (Some(now), Some(left)) => {
            !left.is_empty() && left.iter().all(|(k, v)| now.get(k) == Some(v))
        }
        _ => false,
    }
}

/// True if a row is no longer as the import left it, or a holding it made is in use.
pub(crate) fn conflicts(tx: &Transaction<'_>, changes: &[RowChange]) -> RepoResult<bool> {
    for c in changes {
        let now = read_row(tx, tracked(&c.table_name)?, c.row_id)?;
        if !as_left(now.as_ref(), c.after.as_ref()) {
            return Ok(true);
        }
    }
    let created: BTreeSet<(&str, i64)> = changes
        .iter()
        .filter(|c| c.before.is_none())
        .map(|c| (c.table_name.as_str(), c.row_id))
        .collect();
    let new_assets: Vec<i64> = created
        .iter()
        .filter(|(t, _)| *t == "assets")
        .map(|(_, id)| *id)
        .collect();
    for asset in &new_assets {
        for table in TRACKED.iter().filter(|t| t.name != "assets") {
            let mut query = tx
                .prepare_cached(&format!(
                    "SELECT {} FROM main.{} WHERE asset_id = ?1",
                    table.key, table.name
                ))
                .sql()?;
            let ids = query.query_map([asset], |r| r.get::<_, i64>(0)).sql()?;
            for id in ids {
                if !created.contains(&(table.name, id.sql()?)) {
                    return Ok(true);
                }
            }
        }
        let shared: Option<i64> = tx
            .query_row(
                "SELECT id FROM goal_allocations WHERE asset_id = ?1 LIMIT 1",
                [asset],
                |r| r.get(0),
            )
            .optional()
            .sql()?;
        if shared.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The columns of `row` that the table has, so that SQL names only real columns.
fn known(
    tx: &Transaction<'_>,
    table: &Tracked,
    row: &Map<String, Value>,
) -> RepoResult<Vec<String>> {
    let cols = columns(tx, table)?;
    let unknown = row.keys().find(|k| !cols.contains(k));
    if unknown.is_some() {
        return Err(RepoError::Storage(format!(
            "an undo entry of {} has a column the table does not",
            table.name
        )));
    }
    let cols: Vec<String> = cols.into_iter().filter(|c| row.contains_key(c)).collect();
    if cols.is_empty() {
        return Err(RepoError::Storage(format!(
            "an undo entry of {} names no column",
            table.name
        )));
    }
    Ok(cols)
}

/// Puts every row back as it was before. Call [`conflicts`] first.
pub(crate) fn restore(tx: &Transaction<'_>, changes: &[RowChange]) -> RepoResult<()> {
    // Remove first, so that a restored row can take back its unique transaction ID.
    for table in TRACKED.iter().rev() {
        for c in changes
            .iter()
            .filter(|c| c.table_name == table.name && c.before.is_none())
        {
            tx.execute(
                &format!("DELETE FROM main.{} WHERE {} = ?1", table.name, table.key),
                [c.row_id],
            )
            .sql()?;
        }
    }
    for table in &TRACKED {
        for c in changes.iter().filter(|c| c.table_name == table.name) {
            let Some(before) = &c.before else { continue };
            let cols = known(tx, table, before)?;
            let values: Vec<String> = cols
                .iter()
                .map(|k| format!("json_extract(?1, '$.\"{k}\"')"))
                .collect();
            let quoted: Vec<String> = cols.iter().map(|c| format!("\"{c}\"")).collect();
            let text = Value::Object(before.clone()).to_string();
            if c.after.is_none() {
                tx.execute(
                    &format!(
                        "INSERT INTO main.{} ({}) VALUES ({})",
                        table.name,
                        quoted.join(", "),
                        values.join(", ")
                    ),
                    rusqlite::params![text],
                )
                .sql()?;
            } else {
                let sets: Vec<String> = quoted
                    .iter()
                    .zip(&values)
                    .map(|(c, v)| format!("{c} = {v}"))
                    .collect();
                tx.execute(
                    &format!(
                        "UPDATE main.{} SET {} WHERE {} = ?2",
                        table.name,
                        sets.join(", "),
                        table.key
                    ),
                    rusqlite::params![text, c.row_id],
                )
                .sql()?;
            }
        }
    }
    Ok(())
}
