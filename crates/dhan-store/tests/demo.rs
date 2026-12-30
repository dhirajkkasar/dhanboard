//! `dhan demo`'s own copy of the made-up household, brought up to date.

use std::path::Path;

use dhan_store::{migrate_from_python, renew_demo};
use jiff::civil::date;
use rusqlite::Connection;

#[test]
fn the_demo_has_history_up_to_today_and_no_unreadable_return() {
    let folder = std::env::temp_dir().join(format!("dhan-renew-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let target = folder.join("demo.db");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parity/reference/store/demo.sqlite");
    migrate_from_python(&source, &target).unwrap();

    renew_demo(&target, date(2027, 3, 5)).unwrap();

    let db = Connection::open(&target).unwrap();
    let points: Vec<(String, i64, i64)> = db
        .prepare(
            "SELECT date, sum(total_value_paise), count(DISTINCT member_id)
             FROM portfolio_snapshots GROUP BY date ORDER BY date",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // A point a week for two years, for each of the two members.
    assert_eq!(points.len(), 105);
    assert!(points.iter().all(|p| p.2 == 2));
    assert_eq!(points[0].0, "2025-03-07");
    assert_eq!(points[104].0, "2027-03-05");
    // It ends at what the holdings are worth, having grown on the way, with falls too.
    assert_eq!(points[104].1, 2_011_448_000);
    assert!(points[0].1 < 1_700_000_000, "{:?}", points[0]);
    assert!(points.windows(2).filter(|w| w[1].1 < w[0].1).count() > 10);
    let returns: i64 = db
        .query_row("SELECT count(*) FROM itr_returns", [], |r| r.get(0))
        .unwrap();
    assert_eq!(returns, 0);
    // Entered before the history starts, or the app takes the history for incomplete.
    let entered_late: i64 = db
        .query_row(
            "SELECT count(*) FROM assets WHERE created_at >= '2025-03-07'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(entered_late, 0);
    drop(db);
    std::fs::remove_dir_all(folder).unwrap();
}
