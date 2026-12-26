//! Saved imports and their undo log.

use std::fmt::Write as _;

use dhan_ports::{
    ImportBatch, ImportBatches, NewImportBatch, RepoError, RepoResult, RowChange, Stored,
};
use jiff::Timestamp;
use jiff::civil::Date;
use rusqlite::{Row, ToSql, params, params_from_iter};
use serde_json::{Map, Value};

use crate::changes;
use crate::sql::{At, Day, Sql, at, opt_at, opt_day, placeholders};
use crate::store::Tx;

const BATCH: &str = "id, source, filename, member_id, period_start, period_end, inserted, skipped, \
                     pruned, changes, undone_at, created_at";

fn batch(row: &Row<'_>) -> rusqlite::Result<Stored<ImportBatch>> {
    Ok(Stored {
        row: ImportBatch {
            id: row.get(0)?,
            batch: NewImportBatch {
                source: row.get(1)?,
                filename: row.get(2)?,
                member_id: row.get(3)?,
                period_start: opt_day(row, 4)?,
                period_end: opt_day(row, 5)?,
                inserted: row.get(6)?,
                skipped: row.get(7)?,
                pruned: row.get(8)?,
            },
            change_count: row.get(9)?,
            changes: Vec::new(),
            undone_at: opt_at(row, 10)?,
        },
        created_at: at(row, 11)?,
    })
}

fn side(text: Option<String>) -> rusqlite::Result<Option<Map<String, Value>>> {
    match text.map(|t| serde_json::from_str::<Value>(&t)) {
        None | Some(Ok(Value::Null)) => Ok(None),
        Some(Ok(Value::Object(map))) => Ok(Some(map)),
        Some(_) => Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            "an undo entry is not a JSON object".into(),
        )),
    }
}

fn change(row: &Row<'_>) -> rusqlite::Result<RowChange> {
    Ok(RowChange {
        table_name: row.get(0)?,
        row_id: row.get(1)?,
        asset_id: row.get(2)?,
        before: side(row.get(3)?)?,
        after: side(row.get(4)?)?,
    })
}

fn text(side: Option<&Map<String, Value>>) -> Option<String> {
    side.map(|m| Value::Object(m.clone()).to_string())
}

impl ImportBatches for Tx<'_> {
    fn start_tracking(&mut self) -> RepoResult<()> {
        // Set first: a start that fails partway still has its triggers cleaned up.
        self.logging = true;
        changes::start(&self.sql)
    }

    fn take_changes(&mut self) -> RepoResult<Vec<RowChange>> {
        let changes = changes::take(&self.sql)?;
        self.logging = false;
        Ok(changes)
    }

    fn create_batch(
        &mut self,
        b: &NewImportBatch,
        rows: &[RowChange],
    ) -> RepoResult<Stored<ImportBatch>> {
        let count =
            i64::try_from(rows.len()).map_err(|_| RepoError::Storage("too many changes".into()))?;
        self.sql
            .execute(
                "INSERT INTO import_batches (source, filename, member_id, period_start, period_end,
                                             inserted, skipped, pruned, changes, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    b.source,
                    b.filename,
                    b.member_id,
                    b.period_start.map(Day),
                    b.period_end.map(Day),
                    b.inserted,
                    b.skipped,
                    b.pruned,
                    count,
                    At(self.now)
                ],
            )
            .sql()?;
        let id = self.sql.last_insert_rowid();
        {
            let mut insert = self
                .sql
                .prepare_cached(
                    "INSERT INTO import_changes (batch_id, table_name, row_id, asset_id, before, after)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .sql()?;
            for c in rows {
                insert
                    .execute(params![
                        id,
                        c.table_name,
                        c.row_id,
                        c.asset_id,
                        text(c.before.as_ref()),
                        text(c.after.as_ref())
                    ])
                    .sql()?;
            }
        }
        Ok(Stored {
            row: ImportBatch {
                id,
                batch: b.clone(),
                change_count: count,
                changes: rows.to_vec(),
                undone_at: None,
            },
            created_at: self.now,
        })
    }

    fn batch(&mut self, id: i64) -> RepoResult<Option<Stored<ImportBatch>>> {
        let Some(mut found) = self.row(
            &format!("SELECT {BATCH} FROM import_batches WHERE id = ?1"),
            &[&id],
            batch,
        )?
        else {
            return Ok(None);
        };
        found.row.changes = self.rows(
            "SELECT table_name, row_id, asset_id, before, after FROM import_changes
             WHERE batch_id = ?1 ORDER BY id",
            &[&id],
            change,
        )?;
        Ok(Some(found))
    }

    fn batches(&mut self, member_ids: Option<&[i64]>) -> RepoResult<Vec<Stored<ImportBatch>>> {
        let mut sql = format!("SELECT {BATCH} FROM import_batches WHERE 1");
        let mut values: Vec<Box<dyn ToSql>> = Vec::new();
        if let Some(ids) = member_ids {
            let _ = write!(sql, " AND member_id IN {}", placeholders(ids.len()));
            values.extend(ids.iter().map(|&i| Box::new(i) as Box<dyn ToSql>));
        }
        sql.push_str(" ORDER BY id DESC");
        let mut query = self.sql.prepare(&sql).sql()?;
        let rows = query
            .query_map(params_from_iter(values.iter()), batch)
            .sql()?;
        rows.collect::<Result<_, _>>().sql()
    }

    fn last_saved_at(&mut self) -> RepoResult<Option<Timestamp>> {
        Ok(self
            .row("SELECT max(created_at) FROM import_batches", &[], |r| {
                r.get::<_, Option<At>>(0)
            })?
            .flatten()
            .map(|a| a.0))
    }

    fn later_on_same_assets(&mut self, b: &ImportBatch) -> RepoResult<Vec<i64>> {
        self.rows(
            "SELECT DISTINCT later.batch_id FROM import_changes later
             JOIN import_batches lb ON lb.id = later.batch_id
             WHERE lb.id > ?1 AND lb.undone_at IS NULL
               AND later.asset_id IN (SELECT asset_id FROM import_changes WHERE batch_id = ?1)
             ORDER BY later.batch_id",
            &[&b.id],
            |r| r.get(0),
        )
    }

    fn latest_period_end(&mut self, asset_id: i64, source: &str) -> RepoResult<Option<Date>> {
        Ok(self
            .row(
                "SELECT max(b.period_end) FROM import_batches b
                 WHERE b.source = ?1 AND b.undone_at IS NULL
                   AND EXISTS (SELECT 1 FROM import_changes c WHERE c.batch_id = b.id AND c.asset_id = ?2)",
                &[&source, &asset_id],
                |r| r.get::<_, Option<Day>>(0),
            )?
            .flatten()
            .map(|d| d.0))
    }

    fn changed_since(&mut self, b: &ImportBatch) -> RepoResult<bool> {
        changes::conflicts(&self.sql, &b.changes)
    }

    fn undo_batch(&mut self, b: &ImportBatch) -> RepoResult<()> {
        changes::restore(&self.sql, &b.changes)?;
        let n = self
            .sql
            .execute(
                "UPDATE import_batches SET undone_at = ?2 WHERE id = ?1",
                params![b.id, At(self.now)],
            )
            .sql()?;
        super::members::found(n, "import", b.id)
    }
}
