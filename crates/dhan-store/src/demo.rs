//! The demo household is a recorded database that must not change, so its history ends when
//! it was recorded and its tax returns are placeholders. A new copy gets its own instead.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhan_ports::{Clock, TrialCopy as _};
use jiff::ToSpan as _;
use jiff::civil::Date;
use rusqlite::params;

use crate::time::format_utc;
use crate::{Database, MigrateReport, SqliteStore, StoreError, migrate_from_python};

/// The made-up household the Python app's demo seed wrote, as its database.
const DEMO: &[u8] = include_bytes!("../../../tools/parity/reference/store/demo.sqlite");

/// How many scratch folders this process has made, to tell apart two made at the same tick.
static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A new folder of this user's alone, removed with what is in it when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Scratch> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        // The clock alone can give two copies made at once the same name: on Windows it moves
        // in steps far longer than a nanosecond.
        let count = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("dhan-demo-{}-{stamp}-{count}", std::process::id()));
        #[cfg_attr(not(unix), expect(unused_mut, reason = "only Unix sets the mode"))]
        let mut maker = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
        // Refused when it is there already: it is never someone else's folder.
        maker.create(&folder)?;
        Ok(Scratch(folder))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes the demo household to `target`, a new file: copied as `migrate` copies a Python
/// database, with a net worth history that ends `today`.
///
/// # Errors
/// When `target` is there already, or cannot be written.
pub fn write_demo(target: &Path, today: Date) -> Result<MigrateReport, StoreError> {
    let scratch = Scratch::new()?;
    let source = scratch.0.join("demo.sqlite");
    std::fs::write(&source, DEMO)?;
    let report = migrate_from_python(&source, target)?;
    renew_demo(target, today)?;
    Ok(report)
}

impl SqliteStore {
    /// The demo household in memory: what is changed in it is gone with it.
    ///
    /// # Errors
    /// When it cannot be made.
    pub fn demo(clock: Arc<dyn Clock>) -> Result<SqliteStore, StoreError> {
        let scratch = Scratch::new()?;
        let file = scratch.0.join("demo.db");
        write_demo(&file, clock.today())?;
        let on_disk = SqliteStore::new(Database::open(&file)?, clock);
        on_disk
            .trial_copy()
            .map_err(|e| StoreError::Migrate(e.to_string()))
    }
}

/// What each member's holdings are worth in the recorded demo, in paise.
const WORTH: [(i64, i64); 2] = [(1, 1_860_487_000), (2, 150_961_000)];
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

#[cfg(test)]
mod tests {
    use super::Scratch;

    #[test]
    fn copies_made_at_the_same_moment_get_folders_of_their_own() {
        let made: Vec<Scratch> = std::thread::scope(|s| {
            let workers: Vec<_> = (0..8).map(|_| s.spawn(Scratch::new)).collect();
            workers
                .into_iter()
                .map(|w| w.join().expect("thread").expect("folder"))
                .collect()
        });
        let mut folders: Vec<_> = made.iter().map(|m| m.0.clone()).collect();
        folders.sort();
        folders.dedup();
        assert_eq!(folders.len(), 8);
    }
}
