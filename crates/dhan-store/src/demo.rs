//! The demo household is a recorded database that must not change, so its history ends when
//! it was recorded and its tax returns are placeholders. A new copy gets its own instead.

use std::path::Path;

use jiff::ToSpan as _;
use jiff::civil::Date;
use rusqlite::params;

use crate::time::format_utc;
use crate::{Database, StoreError};

/// What each member's holdings are worth in the recorded demo, in paise.
const WORTH: [(i64, i64); 2] = [(1, 2_019_849_500), (2, 88_602_300)];
/// Two years, a point a week.
const WEEKS: i32 = 104;
/// Growth in a week, and the ups and downs around it, in thousandths of today's worth.
const GROWTH: i64 = 2;
const WAVES: [i64; 13] = [0, 4, 9, 3, -5, -11, -6, 2, 8, 12, 5, -4, -9];

/// Gives a new copy of the demo a made-up net worth history that ends `today`, with its
/// holdings entered before the history starts, and removes its placeholder tax returns, which the app cannot open.
///
/// # Errors
/// When the database cannot be opened or written; nothing is changed then.
pub fn renew_demo(target: &Path, today: Date) -> Result<(), StoreError> {
    let mut db = Database::open(target)?;
    let tx = db.connection().transaction()?;
    tx.execute("DELETE FROM itr_returns", [])?;
    tx.execute("DELETE FROM portfolio_snapshots", [])?;
    // The history counts as complete only from when the holdings were entered.
    let entered = today.saturating_sub((WEEKS + 1).weeks());
    tx.execute(
        "UPDATE assets SET created_at = ?1",
        [format!("{entered} 00:00:00.000000")],
    )?;
    let now = format_utc(jiff::Timestamp::now());
    for ago in 0..=WEEKS {
        let Ok(day) = today.checked_sub(ago.weeks()) else {
            break;
        };
        let wave = WAVES[usize::try_from(ago).unwrap_or(0) % WAVES.len()];
        let share = 1000 - GROWTH * i64::from(ago) + wave;
        for (member, worth) in WORTH {
            tx.execute(
                "INSERT INTO portfolio_snapshots (member_id, date, total_value_paise, breakdown_json, created_at)
                 VALUES (?1, ?2, ?3, '{}', ?4)",
                params![member, day.to_string(), worth / 1000 * share, now],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}
