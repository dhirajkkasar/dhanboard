//! Reading and writing column values, and turning SQLite's errors into repository errors.

use std::str::FromStr;

use dhan_ports::RepoError;
use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ToSql, ValueRef};
use rusqlite::{ErrorCode, Row};

use crate::time::{format_utc, parse_utc};

/// A rusqlite error as a repository error. Constraint messages name the table and column
/// (`UNIQUE constraint failed: members.pan`), never the value.
pub(crate) fn repo_error(e: rusqlite::Error) -> RepoError {
    match e {
        // A unique key or a row pointed to: what the caller can be told. Other broken rules
        // (a check, a type, a missing value) are a fault of the program.
        rusqlite::Error::SqliteFailure(failure, message)
            if failure.code == ErrorCode::ConstraintViolation
                && matches!(
                    failure.extended_code.get(),
                    rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                        | rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
                        | rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY
                ) =>
        {
            RepoError::Conflict(
                message.unwrap_or_else(|| "a row breaks a rule of the database".to_owned()),
            )
        }
        other => RepoError::Storage(other.to_string()),
    }
}

pub(crate) trait Sql<T> {
    fn sql(self) -> Result<T, RepoError>;
}

impl<T> Sql<T> for rusqlite::Result<T> {
    fn sql(self) -> Result<T, RepoError> {
        self.map_err(repo_error)
    }
}

/// A stored date, `YYYY-MM-DD`.
pub(crate) struct Day(pub Date);

impl FromSql for Day {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Day> {
        let text = value.as_str()?;
        // The parser's message quotes the text: a fixed one keeps stored values out of errors.
        Date::from_str(text)
            .map(Day)
            .map_err(|_| FromSqlError::Other("not a stored date".into()))
    }
}

impl ToSql for Day {
    fn to_sql(&self, a: Assign<'_>) -> rusqlite::Result<()> {
        self.0.to_string().to_sql(a)
    }
}

/// A stored moment, UTC (`YYYY-MM-DD HH:MM:SS.ffffff`).
pub(crate) struct At(pub Timestamp);

impl FromSql for At {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<At> {
        parse_utc(value.as_str()?)
            .map(At)
            .ok_or_else(|| FromSqlError::Other("not a stored time".into()))
    }
}

impl ToSql for At {
    fn to_sql(&self, a: Assign<'_>) -> rusqlite::Result<()> {
        format_utc(self.0).to_sql(a)
    }
}

/// A local wall-clock time, written as the stored times are.
pub(crate) fn local_text(at: DateTime) -> String {
    format!(
        "{} {:02}:{:02}:{:02}.{:06}",
        at.date(),
        at.hour(),
        at.minute(),
        at.second(),
        at.subsec_nanosecond() / 1000
    )
}

pub(crate) fn parse_local(text: &str) -> Option<DateTime> {
    text.replace(' ', "T").parse().ok()
}

/// A kind stored by its upper-case name.
pub(crate) struct Named<T>(pub T);

impl<T: FromStr> FromSql for Named<T> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Named<T>> {
        let text = value.as_str()?;
        T::from_str(text)
            .map(Named)
            .map_err(|_| FromSqlError::Other("not a known kind".into()))
    }
}

pub(crate) fn day(row: &Row<'_>, i: usize) -> rusqlite::Result<Date> {
    Ok(row.get::<_, Day>(i)?.0)
}

pub(crate) fn opt_day(row: &Row<'_>, i: usize) -> rusqlite::Result<Option<Date>> {
    Ok(row.get::<_, Option<Day>>(i)?.map(|d| d.0))
}

pub(crate) fn at(row: &Row<'_>, i: usize) -> rusqlite::Result<Timestamp> {
    Ok(row.get::<_, At>(i)?.0)
}

pub(crate) fn opt_at(row: &Row<'_>, i: usize) -> rusqlite::Result<Option<Timestamp>> {
    Ok(row.get::<_, Option<At>>(i)?.map(|a| a.0))
}

pub(crate) fn named<T: FromStr>(row: &Row<'_>, i: usize) -> rusqlite::Result<T> {
    Ok(row.get::<_, Named<T>>(i)?.0)
}

/// `?` placeholders for a list, `(?, ?, ?)`; at least one value so that `IN ()` is valid.
pub(crate) fn placeholders(n: usize) -> String {
    if n == 0 {
        return "(NULL)".to_owned();
    }
    let mut out = String::from("(?");
    for _ in 1..n {
        out.push_str(", ?");
    }
    out.push(')');
    out
}
