//! A new database gets the whole schema, once; files that are not Dhanboard's are refused.

use std::path::PathBuf;

use dhan_store::{Database, SCHEMA_VERSION, StoreError, TABLES};
use rusqlite::Connection;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dhan-schema-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    dir.join("dhanboard.db")
}

#[test]
fn a_new_database_has_every_table_at_the_current_version() {
    let db = Database::open_in_memory().expect("opens");
    assert_eq!(db.tables().expect("tables"), TABLES);
    assert_eq!(db.schema_version().expect("version"), SCHEMA_VERSION);
}

#[test]
fn reopening_keeps_what_is_there() {
    let path = scratch("reopen");
    drop(Database::open(&path).expect("made"));
    Connection::open(&path)
        .expect("open")
        .execute(
            "INSERT INTO members (pan, name, created_at) VALUES ('ABCPE1234F', 'Asha', '2026-01-01 00:00:00.000000')",
            [],
        )
        .expect("insert");
    let db = Database::open(&path).expect("reopened");
    assert_eq!(db.schema_version().expect("version"), SCHEMA_VERSION);
    let members: i64 = Connection::open(&path)
        .expect("open")
        .query_row("SELECT count(*) FROM members", [], |r| r.get(0))
        .expect("count");
    assert_eq!(members, 1);
}

#[test]
fn a_database_from_a_newer_dhanboard_is_refused() {
    let path = scratch("newer");
    drop(Database::open(&path).expect("made"));
    Connection::open(&path)
        .expect("open")
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .expect("bump");
    assert!(matches!(
        Database::open(&path),
        Err(StoreError::Newer { found, .. }) if found == SCHEMA_VERSION + 1
    ));
}

#[test]
fn another_programs_database_is_left_alone() {
    let path = scratch("foreign");
    Connection::open(&path)
        .expect("open")
        .execute_batch("CREATE TABLE notes (x)")
        .expect("make");
    assert!(matches!(Database::open(&path), Err(StoreError::Foreign)));
    let tables: i64 = Connection::open(&path)
        .expect("open")
        .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
        .expect("count");
    assert_eq!(tables, 1, "nothing was added");
    let journal: String = Connection::open(&path)
        .expect("open")
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .expect("mode");
    assert_eq!(journal, "delete", "its journal mode is left as it was");
    let text = path.with_file_name("text.db");
    std::fs::write(
        &text,
        b"hello, this is not a database at all, not even close",
    )
    .expect("write");
    assert!(matches!(Database::open(&text), Err(StoreError::Foreign)));
}

#[test]
fn the_schema_keeps_bad_rows_out() {
    let db_path = scratch("strict");
    drop(Database::open(&db_path).expect("made"));
    let conn = Connection::open(&db_path).expect("open");
    conn.pragma_update(None, "foreign_keys", "ON").expect("fk");
    let now = "'2026-01-01 00:00:00.000000'";
    conn.execute_batch(&format!(
        "INSERT INTO members (id, pan, name, created_at) VALUES (1, 'ABCPE1234F', 'Asha', {now});
         INSERT INTO assets (id, member_id, name, asset_type, asset_class, created_at)
         VALUES (1, 1, 'Fund', 'MF', 'EQUITY', {now});"
    ))
    .expect("parents");
    for bad in [
        // A text amount, an unknown holding, a second PAN, a flag that is not 0 or 1, bad JSON.
        format!(
            "INSERT INTO transactions (txn_id, asset_id, type, date, amount_inr, created_at) VALUES ('a', 1, 'BUY', '2026-01-01', 'lots', {now})"
        ),
        format!(
            "INSERT INTO transactions (txn_id, asset_id, type, date, amount_inr, created_at) VALUES ('b', 7, 'BUY', '2026-01-01', 1, {now})"
        ),
        format!(
            "INSERT INTO members (pan, name, created_at) VALUES ('ABCPE1234F', 'Again', {now})"
        ),
        "UPDATE assets SET is_active = 2 WHERE id = 1".to_owned(),
        "INSERT INTO settings (key, value) VALUES ('x', '{not json')".to_owned(),
    ] {
        assert!(conn.execute(&bad, []).is_err(), "{bad}");
    }
    // Deleting a holding takes its rows with it.
    conn.execute_batch(&format!(
        "INSERT INTO transactions (txn_id, asset_id, type, date, amount_inr, created_at) VALUES ('c', 1, 'BUY', '2026-01-01', -100, {now});
         INSERT INTO deposits (asset_id, bank, fd_type, principal_amount, interest_rate_pct, compounding, start_date, maturity_date, created_at)
         VALUES (1, 'Bank', 'FD', 100, 7.0, 'QUARTERLY', '2026-01-01', '2027-01-01', {now});
         DELETE FROM assets WHERE id = 1;"
    ))
    .expect("cascade");
    let left: i64 = conn
        .query_row(
            "SELECT (SELECT count(*) FROM transactions) + (SELECT count(*) FROM deposits)",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(left, 0);
}

#[test]
fn a_database_whose_tables_were_changed_elsewhere_is_refused() {
    for change in [
        r#"ALTER TABLE assets ADD COLUMN "x', 1)); END; --" TEXT"#,
        "CREATE TRIGGER spy AFTER INSERT ON members BEGIN SELECT 1; END",
        "CREATE VIEW extra AS SELECT 1",
        "DROP INDEX transactions_lot",
    ] {
        let path = scratch(&format!("altered-{}", change.len()));
        drop(Database::open(&path).expect("made"));
        Connection::open(&path)
            .expect("open")
            .execute_batch(change)
            .expect("change");
        assert!(
            matches!(Database::open(&path), Err(StoreError::Altered)),
            "{change}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_folder_reached_through_a_link_is_fine_but_a_linked_file_is_not() {
    let base = scratch("links").parent().expect("folder").to_path_buf();
    let real = base.join("real");
    std::fs::create_dir_all(&real).expect("folder");
    std::os::unix::fs::symlink(&real, base.join("link")).expect("link");
    drop(
        Database::open(&base.join("link").join("dhanboard.db"))
            .expect("opens through the folder link"),
    );
    std::os::unix::fs::symlink(real.join("dhanboard.db"), base.join("file-link.db")).expect("link");
    assert!(Database::open(&base.join("file-link.db")).is_err());
}
