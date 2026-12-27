//! What runs when. Ported from `app/services/scheduler.py`. Decided from the last
//! successful runs stored in the database, so a computer that sleeps or is off only delays
//! work: the next tick catches up.
//!
//! - prices (and a snapshot): when the last success is over a day old
//! - statements (the inbox check): from the 20th, when there was no success since the last
//!   20th. Statements arrive between about the 3rd and the 20th; one check reads every email
//!   not read before.
//! - backup: when a statement check or an import came after the last one. After a failure,
//!   a day later.

use std::collections::BTreeMap;
use std::sync::Arc;

use dhan_ports::{Clock, JobRun, Notifier, Store};
use jiff::civil::DateTime;
use jiff::{SignedDuration, tz::TimeZone};
use serde::Serialize;

use crate::error::{ServiceError, ServiceResult};

pub const STATEMENT_DAY: i8 = 20;
/// In this order: the backup holds what the check saved.
pub const JOBS: [&str; 3] = ["prices", "statements", "backup"];

const DAY: SignedDuration = SignedDuration::from_hours(24);

fn name_of(job: &str) -> &'static str {
    match job {
        "prices" => "The price refresh",
        "statements" => "The statement check",
        _ => "The Google Drive backup",
    }
}

/// The 20th the statement check last became due.
fn period_start(now: DateTime) -> DateTime {
    let this = now
        .date()
        .with()
        .day(STATEMENT_DAY)
        .build()
        .map_or(now, |d| d.to_datetime(jiff::civil::Time::midnight()));
    if now >= this {
        return this;
    }
    let before = this
        .date()
        .first_of_month()
        .yesterday()
        .unwrap_or(this.date());
    before
        .with()
        .day(STATEMENT_DAY)
        .build()
        .map_or(this, |d| d.to_datetime(jiff::civil::Time::midnight()))
}

/// The last success of each job, and under `saved` the last import.
pub type LastOk = BTreeMap<&'static str, DateTime>;

fn backup_due(now: DateTime, last_ok: &LastOk, last_try: Option<DateTime>) -> bool {
    let Some(latest) = [last_ok.get("statements"), last_ok.get("saved")]
        .into_iter()
        .flatten()
        .max()
        .copied()
    else {
        return false;
    };
    if last_ok.get("backup").is_some_and(|b| *b >= latest) {
        return false;
    }
    last_try.is_none_or(|t| t < latest || now.duration_since(t) >= DAY)
}

/// The jobs due now.
pub fn due(
    now: DateTime,
    last_ok: &LastOk,
    last_backup_try: Option<DateTime>,
) -> Vec<&'static str> {
    let mut found = Vec::new();
    if last_ok
        .get("prices")
        .is_none_or(|p| now.duration_since(*p) >= DAY)
    {
        found.push("prices");
    }
    if last_ok
        .get("statements")
        .is_none_or(|s| *s < period_start(now))
    {
        found.push("statements");
    }
    if backup_due(now, last_ok, last_backup_try) {
        found.push("backup");
    }
    found
}

/// When the statement check runs next.
pub fn next_check(now: DateTime, last_ok: Option<DateTime>) -> DateTime {
    let mut last = LastOk::new();
    last.insert("prices", now);
    if let Some(l) = last_ok {
        last.insert("statements", l);
    }
    if due(now, &last, None).contains(&"statements") {
        return now;
    }
    let start = period_start(now);
    start
        .date()
        .first_of_month()
        .checked_add(jiff::Span::new().months(1))
        .ok()
        .and_then(|d| d.with().day(STATEMENT_DAY).build().ok())
        .map_or(start, |d| d.to_datetime(jiff::civil::Time::midnight()))
}

/// A job: what it runs, with the message of a failure safe to show.
pub type Job = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JobStatus {
    #[serde(serialize_with = "crate::pytime::naive_opt")]
    pub last_ok: Option<DateTime>,
    pub last_error: Option<String>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::pytime::naive_opt"
    )]
    pub next: Option<DateTime>,
}

pub struct Scheduler<S> {
    store: Arc<S>,
    jobs: BTreeMap<&'static str, Job>,
    clock: Arc<dyn Clock>,
    notifier: Arc<dyn Notifier>,
}

impl<S> std::fmt::Debug for Scheduler<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scheduler")
            .field("jobs", &self.jobs.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl<S: Store> Scheduler<S> {
    pub fn new(
        store: Arc<S>,
        jobs: BTreeMap<&'static str, Job>,
        clock: Arc<dyn Clock>,
        notifier: Arc<dyn Notifier>,
    ) -> Scheduler<S> {
        Scheduler {
            store,
            jobs,
            clock,
            notifier,
        }
    }

    /// This computer's local time now, which the schedule goes by.
    fn now(&self) -> DateTime {
        self.clock
            .now()
            .to_zoned_datetime(TimeZone::system())
            .datetime()
    }

    fn due_now(&self) -> ServiceResult<Vec<&'static str>> {
        let (mut last_ok, last_try, saved) = self.store.read(|r| -> ServiceResult<_> {
            let mut last = LastOk::new();
            for job in ["prices", "statements"] {
                if let Some(run) = r.last_job_run(job, true)? {
                    last.insert(job, run.finished_at);
                }
            }
            // A backup holds what was there when it started, not what was saved during it.
            if let Some(run) = r.last_job_run("backup", true)? {
                last.insert("backup", run.started_at);
            }
            let last_try = r.last_job_run("backup", false)?.map(|run| run.started_at);
            Ok((last, last_try, r.last_saved_at()?))
        })?;
        if let Some(at) = saved {
            // Import times are UTC; the schedule is local.
            last_ok.insert("saved", at.to_zoned_datetime(TimeZone::system()).datetime());
        }
        Ok(due(self.now(), &last_ok, last_try)
            .into_iter()
            .filter(|j| self.jobs.contains_key(j))
            .collect())
    }

    /// Runs what is due. A failure is recorded and tried again at the next tick.
    ///
    /// # Errors
    /// When the store cannot be read or written.
    pub fn tick(&self) -> ServiceResult<Vec<&'static str>> {
        let mut ran = Vec::new();
        for job in JOBS {
            // Asked again each time: a check makes the backup due.
            if !self.due_now()?.contains(&job) {
                continue;
            }
            if let Err(why) = self.run(job)? {
                self.notifier.notify(
                    "Portfolio tracker",
                    &format!("{} failed: {why}", name_of(job)),
                );
            }
            ran.push(job);
        }
        Ok(ran)
    }

    /// Runs one job now and records how it went: `Ok(Err(why))` when the job failed.
    ///
    /// # Errors
    /// `NotFound` for a job not set up; when the run cannot be recorded.
    pub fn run(&self, job: &str) -> ServiceResult<Result<(), String>> {
        let work = self
            .jobs
            .get(job)
            .ok_or_else(|| ServiceError::NotFound(format!("There is no job {job}.")))?;
        let started_at = self.now();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work()))
            .unwrap_or_else(|_| Err("it stopped unexpectedly".into()));
        self.record(job, started_at, outcome.as_ref().err().map(String::as_str))?;
        Ok(outcome)
    }

    /// Runs `work` as one of `job`'s runs, as Check now does for the statement check, and
    /// records how it went.
    ///
    /// # Errors
    /// What `work` answers; when the run cannot be recorded.
    pub fn run_with<T>(
        &self,
        job: &'static str,
        work: impl FnOnce() -> ServiceResult<T>,
    ) -> ServiceResult<T> {
        let started_at = self.now();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
            .unwrap_or_else(|_| Err(ServiceError::Failed("it stopped unexpectedly".into())));
        let why = outcome.as_ref().err().map(ToString::to_string);
        self.record(job, started_at, why.as_deref())?;
        outcome
    }

    fn record(&self, job: &str, started_at: DateTime, failed: Option<&str>) -> ServiceResult<()> {
        let run = JobRun {
            started_at,
            finished_at: self.now(),
            ok: failed.is_none(),
            // As Python keeps it: at most 2,000 characters, and none when empty.
            detail: failed
                .filter(|d| !d.is_empty())
                .map(|d| d.chars().take(2000).collect()),
        };
        self.store.write(|r| r.record_job_run(job, &run))?;
        Ok(())
    }

    /// Each job's last success and last error, and when the statement check runs next.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn status(&self) -> ServiceResult<BTreeMap<&'static str, JobStatus>> {
        let now = self.now();
        let mut found = BTreeMap::new();
        self.store.read(|r| -> ServiceResult<()> {
            for job in JOBS {
                let ok = r.last_job_run(job, true)?;
                let last = r.last_job_run(job, false)?;
                found.insert(
                    job,
                    JobStatus {
                        last_ok: ok.map(|o| o.finished_at),
                        last_error: last.filter(|l| !l.ok).and_then(|l| l.detail),
                        next: None,
                    },
                );
            }
            Ok(())
        })?;
        if let Some(s) = found.get_mut("statements") {
            s.next = Some(next_check(now, s.last_ok));
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn at(y: i16, m: i8, d: i8, h: i8) -> DateTime {
        date(y, m, d).at(h, 0, 0, 0)
    }

    #[test]
    fn what_is_due() {
        let now = at(2026, 5, 21, 9);
        assert_eq!(due(now, &LastOk::new(), None), vec!["prices", "statements"]);
        let mut last = LastOk::new();
        last.insert("prices", at(2026, 5, 20, 10));
        last.insert("statements", at(2026, 5, 20, 1));
        assert_eq!(
            due(now, &last, None),
            vec!["backup"],
            "the check came after any backup"
        );
        last.insert("backup", at(2026, 5, 20, 2));
        assert_eq!(due(now, &last, None), Vec::<&str>::new());
        last.insert("saved", at(2026, 5, 21, 8));
        assert_eq!(due(now, &last, None), vec!["backup"]);
        assert!(
            due(
                now,
                &last,
                Some(at(2026, 5, 21, 8) + SignedDuration::from_mins(5))
            )
            .is_empty(),
            "tried after it"
        );
        assert_eq!(
            due(
                at(2026, 5, 23, 9),
                &last,
                Some(at(2026, 5, 21, 8) + SignedDuration::from_mins(5))
            )
            .len(),
            2
        );
        // Before the 20th, the last period began on the 20th of the month before.
        last.insert("statements", at(2026, 4, 25, 1));
        assert!(!due(at(2026, 5, 10, 9), &last, None).contains(&"statements"));
        last.insert("statements", at(2026, 4, 19, 1));
        assert!(due(at(2026, 5, 10, 9), &last, None).contains(&"statements"));
        assert_eq!(period_start(at(2026, 1, 5, 0)), at(2025, 12, 20, 0));
    }

    #[test]
    fn next_statement_check() {
        assert_eq!(
            next_check(at(2026, 5, 21, 9), Some(at(2026, 5, 20, 1))),
            at(2026, 6, 20, 0)
        );
        assert_eq!(
            next_check(at(2026, 5, 10, 9), Some(at(2026, 4, 20, 1))),
            at(2026, 5, 20, 0)
        );
        assert_eq!(
            next_check(at(2026, 12, 25, 9), Some(at(2026, 12, 20, 1))),
            at(2027, 1, 20, 0)
        );
        assert_eq!(next_check(at(2026, 5, 21, 9), None), at(2026, 5, 21, 9));
    }
}
