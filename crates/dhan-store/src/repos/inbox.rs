//! What the inbox has read: emails and the files they carried.

use dhan_ports::{Inbox, InboxFile, RepoError, RepoResult, Stored};
use rusqlite::{Row, params};

use crate::sql::{At, Sql, at, opt_at};
use crate::store::Tx;

const FILE: &str = "id, message_key, digest, filename, sender, subject, received_at, kind, \
                    member_id, status, reasons, added, matched, batch_id, updated_at, created_at";

fn file(row: &Row<'_>) -> rusqlite::Result<Stored<InboxFile>> {
    let reasons: String = row.get(10)?;
    let reasons: Vec<String> = serde_json::from_str(&reasons).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, e.into())
    })?;
    Ok(Stored {
        row: InboxFile {
            id: row.get(0)?,
            message_key: row.get(1)?,
            digest: row.get(2)?,
            filename: row.get(3)?,
            sender: row.get(4)?,
            subject: row.get(5)?,
            received_at: opt_at(row, 6)?,
            kind: row.get(7)?,
            member_id: row.get(8)?,
            status: row.get(9)?,
            reasons,
            added: row.get(11)?,
            matched: row.get(12)?,
            batch_id: row.get(13)?,
            updated_at: at(row, 14)?,
        },
        created_at: at(row, 15)?,
    })
}

impl Inbox for Tx<'_> {
    fn inbox_file(&mut self, id: i64) -> RepoResult<Option<Stored<InboxFile>>> {
        self.row(
            &format!("SELECT {FILE} FROM inbox_files WHERE id = ?1"),
            &[&id],
            file,
        )
    }

    fn inbox_files(&mut self, status: Option<&str>) -> RepoResult<Vec<Stored<InboxFile>>> {
        self.rows(
            &format!("SELECT {FILE} FROM inbox_files WHERE ?1 IS NULL OR status = ?1 ORDER BY id"),
            &[&status],
            file,
        )
    }

    fn save_inbox_file(&mut self, f: &InboxFile) -> RepoResult<Stored<InboxFile>> {
        let reasons =
            serde_json::to_string(&f.reasons).map_err(|e| RepoError::Storage(e.to_string()))?;
        self.sql
            .execute(
                "INSERT INTO inbox_files (message_key, digest, filename, sender, subject, received_at,
                                          kind, member_id, status, reasons, added, matched,
                                          batch_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)
                 ON CONFLICT (message_key, digest) DO UPDATE SET
                     filename = excluded.filename, sender = excluded.sender,
                     subject = excluded.subject, received_at = excluded.received_at,
                     kind = excluded.kind, member_id = excluded.member_id,
                     status = excluded.status, reasons = excluded.reasons,
                     added = excluded.added, matched = excluded.matched,
                     batch_id = excluded.batch_id, updated_at = excluded.updated_at",
                params![
                    f.message_key,
                    f.digest,
                    f.filename,
                    f.sender,
                    f.subject,
                    f.received_at.map(At),
                    f.kind,
                    f.member_id,
                    f.status,
                    reasons,
                    f.added,
                    f.matched,
                    f.batch_id,
                    At(self.now)
                ],
            )
            .sql()?;
        self.row(
            &format!("SELECT {FILE} FROM inbox_files WHERE message_key = ?1 AND digest = ?2"),
            &[&f.message_key, &f.digest],
            file,
        )?
        .ok_or_else(|| RepoError::Storage("the inbox file saved is not there".into()))
    }

    fn message_keys(&mut self) -> RepoResult<Vec<String>> {
        self.rows(
            "SELECT message_key FROM inbox_messages ORDER BY id",
            &[],
            |r| r.get(0),
        )
    }

    fn forget_message(&mut self, key: &str) -> RepoResult<()> {
        self.sql
            .execute("DELETE FROM inbox_messages WHERE message_key = ?1", [key])
            .sql()?;
        Ok(())
    }

    fn add_message(&mut self, key: &str, status: &str, reason: Option<&str>) -> RepoResult<()> {
        self.sql
            .execute(
                "INSERT INTO inbox_messages (message_key, status, reason, created_at)
                 VALUES (?1, ?2, ?3, ?4) ON CONFLICT (message_key) DO NOTHING",
                params![key, status, reason, At(self.now)],
            )
            .sql()?;
        Ok(())
    }
}
