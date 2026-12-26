//! Income tax returns and their revisions.

use dhan_ports::{ItrReturn, ItrReturns, RepoError, RepoResult, Stored};
use rusqlite::{Row, params};

use crate::sql::{At, Sql, at, opt_at};
use crate::store::Tx;

const RETURN: &str = "id, member_id, fy_label, ay_label, revision, form_type, status, input_json, \
                      draft_json, output_json, schema_version, generated_at, updated_at, created_at";

fn itr(row: &Row<'_>) -> rusqlite::Result<Stored<ItrReturn>> {
    Ok(Stored {
        row: ItrReturn {
            id: row.get(0)?,
            member_id: row.get(1)?,
            fy_label: row.get(2)?,
            ay_label: row.get(3)?,
            revision: row.get(4)?,
            form_type: row.get(5)?,
            status: row.get(6)?,
            input_json: row.get(7)?,
            draft_json: row.get(8)?,
            output_json: row.get(9)?,
            schema_version: row.get(10)?,
            generated_at: opt_at(row, 11)?,
            updated_at: at(row, 12)?,
        },
        created_at: at(row, 13)?,
    })
}

impl Tx<'_> {
    fn saved_itr(&mut self, id: i64) -> RepoResult<Stored<ItrReturn>> {
        self.itr_return(id)?.ok_or(RepoError::NotFound {
            what: "ITR return",
            id,
        })
    }

    /// Runs an update of one return and gives the return as it now is.
    fn change_itr(
        &mut self,
        id: i64,
        set: &str,
        values: &[&dyn rusqlite::ToSql],
    ) -> RepoResult<Stored<ItrReturn>> {
        let mut all: Vec<&dyn rusqlite::ToSql> = vec![&id];
        let now = At(self.now);
        all.push(&now);
        all.extend_from_slice(values);
        let n = self
            .sql
            .execute(
                &format!("UPDATE itr_returns SET {set}, updated_at = ?2 WHERE id = ?1"),
                all.as_slice(),
            )
            .sql()?;
        if n == 0 {
            return Err(RepoError::NotFound {
                what: "ITR return",
                id,
            });
        }
        self.saved_itr(id)
    }

    fn insert_itr(
        &mut self,
        member_id: i64,
        fy_label: &str,
        ay_label: &str,
        form_type: &str,
        revision: i64,
    ) -> RepoResult<Stored<ItrReturn>> {
        self.sql
            .execute(
                "INSERT INTO itr_returns (member_id, fy_label, ay_label, revision, form_type, status,
                                          created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'draft', ?6, ?6)",
                params![member_id, fy_label, ay_label, revision, form_type, At(self.now)],
            )
            .sql()?;
        let id = self.sql.last_insert_rowid();
        self.saved_itr(id)
    }
}

impl ItrReturns for Tx<'_> {
    fn itr_return(&mut self, id: i64) -> RepoResult<Option<Stored<ItrReturn>>> {
        self.row(
            &format!("SELECT {RETURN} FROM itr_returns WHERE id = ?1"),
            &[&id],
            itr,
        )
    }

    fn latest_itr_return(
        &mut self,
        member_id: i64,
        ay_label: &str,
    ) -> RepoResult<Option<Stored<ItrReturn>>> {
        self.row(
            &format!(
                "SELECT {RETURN} FROM itr_returns WHERE member_id = ?1 AND ay_label = ?2
                 ORDER BY revision DESC LIMIT 1"
            ),
            &[&member_id, &ay_label],
            itr,
        )
    }

    fn itr_returns(&mut self, member_id: i64) -> RepoResult<Vec<Stored<ItrReturn>>> {
        self.rows(
            &format!(
                "SELECT {RETURN} FROM itr_returns WHERE member_id = ?1 ORDER BY ay_label, revision"
            ),
            &[&member_id],
            itr,
        )
    }

    fn itr_return_or_new(
        &mut self,
        member_id: i64,
        fy_label: &str,
        ay_label: &str,
    ) -> RepoResult<Stored<ItrReturn>> {
        if let Some(found) = self.latest_itr_return(member_id, ay_label)? {
            return Ok(found);
        }
        self.insert_itr(member_id, fy_label, ay_label, "ITR2", 0)
    }

    fn add_revision(&mut self, first: &ItrReturn) -> RepoResult<Stored<ItrReturn>> {
        self.insert_itr(
            first.member_id,
            &first.fy_label,
            &first.ay_label,
            &first.form_type,
            first.revision + 1,
        )
    }

    fn save_itr_input(&mut self, id: i64, input_json: &str) -> RepoResult<Stored<ItrReturn>> {
        self.change_itr(id, "input_json = ?3, status = 'draft'", &[&input_json])
    }

    fn save_itr_draft(
        &mut self,
        id: i64,
        draft_json: &str,
        form_type: Option<&str>,
    ) -> RepoResult<Stored<ItrReturn>> {
        self.change_itr(
            id,
            "status = CASE WHEN draft_json IS ?3 THEN status ELSE 'draft' END,
             draft_json = ?3, form_type = coalesce(nullif(?4, ''), form_type)",
            &[&draft_json, &form_type],
        )
    }

    fn save_itr_filed(
        &mut self,
        id: i64,
        input_json: &str,
        output_json: &str,
        form_type: &str,
    ) -> RepoResult<Stored<ItrReturn>> {
        self.change_itr(
            id,
            "input_json = ?3, output_json = ?4, form_type = ?5, draft_json = NULL,
             schema_version = NULL, status = 'filed'",
            &[&input_json, &output_json, &form_type],
        )
    }

    fn save_itr_output(
        &mut self,
        id: i64,
        output_json: &str,
        schema_version: Option<&str>,
    ) -> RepoResult<Stored<ItrReturn>> {
        self.change_itr(
            id,
            "output_json = ?3, schema_version = ?4, status = 'generated', generated_at = ?2",
            &[&output_json, &schema_version],
        )
    }

    fn filed_through(&mut self, member_id: i64) -> RepoResult<Option<String>> {
        Ok(self
            .row(
                "SELECT max(fy_label) FROM itr_returns WHERE member_id = ?1 AND status = 'filed'",
                &[&member_id],
                |r| r.get(0),
            )?
            .flatten())
    }
}
