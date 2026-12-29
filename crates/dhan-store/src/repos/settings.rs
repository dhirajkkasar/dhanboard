//! Small things kept as one JSON value each: the allocation plan, the last run of each job,
//! statement reminders put off, and the interest rates copied from the Python app.

use std::collections::HashMap;

use dhan_domain::{Instrument, InterestRate};
use dhan_ports::{AllocationPlan, JobRun, RepoError, RepoResult, Settings, SetupChoices};
use indexmap::IndexMap;
use jiff::civil::Date;
use rusqlite::params;
use serde_json::{Map, Value, json};

use crate::sql::{Sql, local_text, parse_local};
use crate::store::Tx;

/// The asset classes the plan sets targets for, in the order shown.
const CLASSES: [(&str, &str); 3] = [
    ("EQUITY", "equity_pct"),
    ("DEBT", "debt_pct"),
    ("GOLD", "gold_pct"),
];

fn bad(key: &str) -> RepoError {
    RepoError::Storage(format!("the {key} setting is not readable"))
}

impl Tx<'_> {
    fn setting(&mut self, key: &str) -> RepoResult<Option<Value>> {
        let text: Option<String> =
            self.row("SELECT value FROM settings WHERE key = ?1", &[&key], |r| {
                r.get(0)
            })?;
        text.map(|t| serde_json::from_str(&t).map_err(|_| bad(key)))
            .transpose()
    }

    fn put_setting(&mut self, key: &str, value: &Value) -> RepoResult<()> {
        self.sql
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, value.to_string()],
            )
            .sql()?;
        Ok(())
    }
}

fn run_json(run: &JobRun) -> Value {
    json!({
        "started_at": local_text(run.started_at),
        "finished_at": local_text(run.finished_at),
        "ok": run.ok,
        "detail": run.detail,
    })
}

fn run_of(value: &Value) -> Option<JobRun> {
    Some(JobRun {
        started_at: parse_local(value["started_at"].as_str()?)?,
        finished_at: parse_local(value["finished_at"].as_str()?)?,
        ok: value["ok"].as_bool()?,
        detail: value["detail"].as_str().map(str::to_owned),
    })
}

fn date_of(value: &Value) -> Option<Date> {
    value.as_str()?.parse().ok()
}

impl Settings for Tx<'_> {
    fn allocation_plan(&mut self) -> RepoResult<AllocationPlan> {
        let Some(plan) = self.setting("allocation_plan")? else {
            return Ok(AllocationPlan::default());
        };
        let mut targets = IndexMap::new();
        for (class, field) in CLASSES {
            if let Some(pct) = plan[field].as_i64() {
                targets.insert(class.to_owned(), pct);
            }
        }
        let band_pts = plan["band_pts"]
            .as_i64()
            .ok_or_else(|| bad("allocation_plan"))?;
        Ok(AllocationPlan { targets, band_pts })
    }

    fn save_allocation_plan(&mut self, plan: &AllocationPlan) -> RepoResult<()> {
        let mut value = Map::new();
        for (class, field) in CLASSES {
            value.insert(field.to_owned(), json!(plan.targets.get(class)));
        }
        value.insert("band_pts".to_owned(), json!(plan.band_pts));
        self.put_setting("allocation_plan", &Value::Object(value))
    }

    fn setup_choices(&mut self) -> RepoResult<SetupChoices> {
        let Some(kept) = self.setting("setup")? else {
            return Ok(SetupChoices::default());
        };
        let owned = kept["owned"]
            .as_array()
            .ok_or_else(|| bad("setup"))?
            .iter()
            .map(|o| Some((o["member_id"].as_i64()?, o["kind"].as_str()?.parse().ok()?)))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| bad("setup"))?;
        Ok(SetupChoices {
            owned,
            skipped: kept["skipped"].as_bool().unwrap_or(false),
            accepted: kept["accepted"].as_bool().unwrap_or(false),
        })
    }

    fn save_setup_choices(&mut self, choices: &SetupChoices) -> RepoResult<()> {
        let owned: Vec<Value> = choices
            .owned
            .iter()
            .map(|(m, k)| json!({"member_id": m, "kind": k.as_str()}))
            .collect();
        self.put_setting(
            "setup",
            &json!({"owned": owned, "skipped": choices.skipped, "accepted": choices.accepted}),
        )
    }

    fn backup_place(&mut self) -> RepoResult<Option<String>> {
        let Some(kept) = self.setting("backup_place")? else {
            return Ok(None);
        };
        kept.as_str()
            .map(|k| Some(k.to_owned()))
            .ok_or_else(|| bad("backup_place"))
    }

    fn save_backup_place(&mut self, key: &str) -> RepoResult<()> {
        self.put_setting("backup_place", &json!(key))
    }

    fn last_job_run(&mut self, job: &str, ok_only: bool) -> RepoResult<Option<JobRun>> {
        let runs = self.setting("job_runs")?.unwrap_or_else(|| json!({}));
        let which = if ok_only { "last_ok" } else { "last" };
        match &runs[job][which] {
            Value::Null => Ok(None),
            run => run_of(run).map(Some).ok_or_else(|| bad("job_runs")),
        }
    }

    fn record_job_run(&mut self, job: &str, run: &JobRun) -> RepoResult<()> {
        let mut runs = self.setting("job_runs")?.unwrap_or_else(|| json!({}));
        let Some(jobs) = runs.as_object_mut() else {
            return Err(bad("job_runs"));
        };
        let entry = jobs
            .entry(job.to_owned())
            .or_insert_with(|| json!({"last": null, "last_ok": null}));
        // The latest by finishing time, as the Python app ordered them.
        let newer = |kept: &Value| run_of(kept).is_none_or(|k| run.finished_at >= k.finished_at);
        if newer(&entry["last"]) {
            entry["last"] = run_json(run);
        }
        if run.ok && newer(&entry["last_ok"]) {
            entry["last_ok"] = run_json(run);
        }
        self.put_setting("job_runs", &runs)
    }

    fn reminders_hidden_on(&mut self, day: Date) -> RepoResult<Vec<(i64, String)>> {
        let list = self
            .setting("statement_reminders")?
            .unwrap_or_else(|| json!([]));
        let mut out = Vec::new();
        for r in list.as_array().ok_or_else(|| bad("statement_reminders"))? {
            let until = date_of(&r["hidden_until"]).ok_or_else(|| bad("statement_reminders"))?;
            if until > day {
                let member = r["member_id"]
                    .as_i64()
                    .ok_or_else(|| bad("statement_reminders"))?;
                let kind = r["kind"]
                    .as_str()
                    .ok_or_else(|| bad("statement_reminders"))?;
                out.push((member, kind.to_owned()));
            }
        }
        Ok(out)
    }

    fn hide_reminder(&mut self, member_id: i64, kind: &str, until: Date) -> RepoResult<()> {
        let mut list = self
            .setting("statement_reminders")?
            .unwrap_or_else(|| json!([]));
        let rows = list
            .as_array_mut()
            .ok_or_else(|| bad("statement_reminders"))?;
        let entry =
            json!({"member_id": member_id, "kind": kind, "hidden_until": until.to_string()});
        match rows
            .iter_mut()
            .find(|r| r["member_id"].as_i64() == Some(member_id) && r["kind"] == kind)
        {
            Some(found) => *found = entry,
            None => rows.push(entry),
        }
        self.put_setting("statement_reminders", &list)
    }

    fn stored_interest_rates(
        &mut self,
        instrument: Instrument,
    ) -> RepoResult<Option<Vec<InterestRate>>> {
        Ok(self
            .all_stored_rates()?
            .map(|mut all| all.remove(&instrument).unwrap_or_default()))
    }
}

impl Tx<'_> {
    /// Every stored rate, by instrument, latest first: `None` when none is stored and the
    /// bundled rates apply. One read of the setting.
    pub(crate) fn all_stored_rates(
        &mut self,
    ) -> RepoResult<Option<HashMap<Instrument, Vec<InterestRate>>>> {
        let Some(list) = self.setting("interest_rates")? else {
            return Ok(None);
        };
        let rows = list.as_array().ok_or_else(|| bad("interest_rates"))?;
        if rows.is_empty() {
            return Ok(None);
        }
        let mut all = HashMap::new();
        for instrument in Instrument::ALL.iter().copied() {
            let mut rates = Vec::new();
            for r in rows {
                if r["instrument"].as_str() != Some(instrument.as_str()) {
                    continue;
                }
                rates.push(InterestRate {
                    instrument,
                    rate_pct: r["rate_pct"]
                        .as_f64()
                        .ok_or_else(|| bad("interest_rates"))?,
                    effective_from: date_of(&r["effective_from"])
                        .ok_or_else(|| bad("interest_rates"))?,
                    effective_to: match &r["effective_to"] {
                        Value::Null => None,
                        to => Some(date_of(to).ok_or_else(|| bad("interest_rates"))?),
                    },
                    fy_label: r["fy_label"].as_str().unwrap_or_default().to_owned(),
                });
            }
            // Latest first, as the Python app listed them.
            rates.sort_by_key(|r| std::cmp::Reverse(r.effective_from));
            all.insert(instrument, rates);
        }
        Ok(Some(all))
    }
}
