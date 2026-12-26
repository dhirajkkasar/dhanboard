//! Members and their email addresses.

use std::collections::BTreeMap;

use dhan_domain::{Member, Pan};
use dhan_ports::{Members, RepoError, RepoResult, Stored};
use rusqlite::{OptionalExtension, Row, params};

use crate::sql::{At, Sql, at};
use crate::store::Tx;

const COLUMNS: &str = "id, pan, name, is_default, created_at";

fn member(row: &Row<'_>) -> rusqlite::Result<Stored<Member>> {
    let pan: String = row.get(1)?;
    let pan: Pan = pan.parse().map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            1,
            rusqlite::types::Type::Text,
            "not a PAN".into(),
        )
    })?;
    Ok(Stored {
        row: Member {
            id: row.get(0)?,
            pan,
            name: row.get(2)?,
            is_default: row.get(3)?,
        },
        created_at: at(row, 4)?,
    })
}

impl Tx<'_> {
    fn one_member(
        &self,
        filter: &str,
        value: &dyn rusqlite::ToSql,
    ) -> RepoResult<Option<Stored<Member>>> {
        self.sql
            .query_row(
                &format!("SELECT {COLUMNS} FROM members WHERE {filter} ORDER BY id LIMIT 1"),
                [value],
                member,
            )
            .optional()
            .sql()
    }
}

impl Members for Tx<'_> {
    fn create_member(&mut self, m: &Member) -> RepoResult<Stored<Member>> {
        self.sql
            .execute(
                "INSERT INTO members (pan, name, is_default, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![m.pan.as_str(), m.name, m.is_default, At(self.now)],
            )
            .sql()?;
        let id = self.sql.last_insert_rowid();
        Ok(Stored {
            row: Member { id, ..m.clone() },
            created_at: self.now,
        })
    }

    fn member(&mut self, id: i64) -> RepoResult<Option<Stored<Member>>> {
        self.one_member("id = ?1", &id)
    }

    fn member_by_pan(&mut self, pan: &str) -> RepoResult<Option<Stored<Member>>> {
        self.one_member("pan = ?1", &pan)
    }

    fn default_member(&mut self) -> RepoResult<Option<Stored<Member>>> {
        self.one_member("is_default = ?1", &1)
    }

    fn members(&mut self) -> RepoResult<Vec<Stored<Member>>> {
        let mut query = self
            .sql
            .prepare_cached(&format!("SELECT {COLUMNS} FROM members ORDER BY id"))
            .sql()?;
        let rows = query.query_map([], member).sql()?;
        rows.collect::<Result<_, _>>().sql()
    }

    fn update_member(&mut self, m: &Member) -> RepoResult<()> {
        let n = self
            .sql
            .execute(
                "UPDATE members SET pan = ?2, name = ?3, is_default = ?4 WHERE id = ?1",
                params![m.id, m.pan.as_str(), m.name, m.is_default],
            )
            .sql()?;
        found(n, "member", m.id)
    }

    fn addresses(&mut self) -> RepoResult<BTreeMap<i64, Vec<String>>> {
        let mut query = self
            .sql
            .prepare_cached("SELECT id, addresses FROM members WHERE addresses <> '[]' ORDER BY id")
            .sql()?;
        let rows = query
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .sql()?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (id, list) = row.sql()?;
            let list: Vec<String> = serde_json::from_str(&list).map_err(|_| {
                RepoError::Storage(format!("member {id}'s addresses are not a list"))
            })?;
            out.insert(id, list);
        }
        Ok(out)
    }

    fn replace_addresses(&mut self, addresses: &BTreeMap<i64, Vec<String>>) -> RepoResult<()> {
        for (id, list) in addresses {
            let n = self
                .sql
                .execute(
                    "UPDATE members SET addresses = ?2 WHERE id = ?1",
                    params![id, serde_json::Value::from(list.clone()).to_string()],
                )
                .sql()?;
            found(n, "member", *id)?;
        }
        // An address belongs to one member at most, as the Python app's unique key had it.
        let repeated: Option<String> = self
            .sql
            .query_row(
                "SELECT a.value FROM members, json_each(members.addresses) a
                 GROUP BY a.value HAVING count(*) > 1 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .sql()?;
        match repeated {
            Some(_) => Err(RepoError::Conflict(
                "an email address can belong to one member only".into(),
            )),
            None => Ok(()),
        }
    }
}

/// `NotFound` when a write touched no row.
pub(crate) fn found(rows: usize, what: &'static str, id: i64) -> RepoResult<()> {
    if rows == 0 {
        Err(RepoError::NotFound { what, id })
    } else {
        Ok(())
    }
}
