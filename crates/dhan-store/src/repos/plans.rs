//! Goals and their shares, net worth snapshots, and family information cards.

use dhan_domain::Paise;
use dhan_ports::{
    FamilyCategory, FamilyInfo, FamilyInfos, Goal, GoalAllocation, Goals, PortfolioSnapshot,
    RepoResult, SnapshotTotal, Snapshots, Stored,
};
use jiff::civil::Date;
use rusqlite::{Row, ToSql, params, params_from_iter};

use super::members::found;
use crate::sql::{At, Day, Sql, at, day, named, placeholders};
use crate::store::Tx;

pub(super) const GOAL: &str = "id, name, target_amount_inr, target_date, assumed_return_pct, \
                    monthly_contribution_inr, notes, created_at";

pub(super) fn goal(row: &Row<'_>) -> rusqlite::Result<Stored<Goal>> {
    Ok(Stored {
        row: Goal {
            id: row.get(0)?,
            name: row.get(1)?,
            target_amount: Paise(row.get(2)?),
            target_date: day(row, 3)?,
            assumed_return_pct: row.get(4)?,
            monthly_contribution: Paise(row.get(5)?),
            notes: row.get(6)?,
        },
        created_at: at(row, 7)?,
    })
}

pub(super) const ALLOCATION: &str = "id, goal_id, asset_id, allocation_pct";

pub(super) fn allocation(row: &Row<'_>) -> rusqlite::Result<GoalAllocation> {
    Ok(GoalAllocation {
        id: row.get(0)?,
        goal_id: row.get(1)?,
        asset_id: row.get(2)?,
        allocation_pct: row.get(3)?,
    })
}

const SNAPSHOT: &str = "id, member_id, date, total_value_paise, breakdown_json, created_at";

fn snapshot(row: &Row<'_>) -> rusqlite::Result<Stored<PortfolioSnapshot>> {
    Ok(Stored {
        row: PortfolioSnapshot {
            id: row.get(0)?,
            member_id: row.get(1)?,
            date: day(row, 2)?,
            total_value: Paise(row.get(3)?),
            breakdown_json: row.get(4)?,
        },
        created_at: at(row, 5)?,
    })
}

const FAMILY: &str = "id, member_id, category, label, fields_json, notes, created_at";

fn family(row: &Row<'_>) -> rusqlite::Result<Stored<FamilyInfo>> {
    Ok(Stored {
        row: FamilyInfo {
            id: row.get(0)?,
            member_id: row.get(1)?,
            category: named(row, 2)?,
            label: row.get(3)?,
            fields_json: row.get(4)?,
            notes: row.get(5)?,
        },
        created_at: at(row, 6)?,
    })
}

/// `AND <column> IN (...)` for a member filter, and its values.
fn whose(column: &str, member_ids: Option<&[i64]>, values: &mut Vec<Box<dyn ToSql>>) -> String {
    match member_ids {
        None => String::new(),
        Some(ids) => {
            values.extend(ids.iter().map(|&i| Box::new(i) as Box<dyn ToSql>));
            format!(" AND {column} IN {}", placeholders(ids.len()))
        }
    }
}

/// `AND date >= ? AND date <= ?` for the days given.
fn between(from: Option<Date>, to: Option<Date>, values: &mut Vec<Box<dyn ToSql>>) -> String {
    let mut sql = String::new();
    if let Some(from) = from {
        sql.push_str(" AND date >= ?");
        values.push(Box::new(Day(from)));
    }
    if let Some(to) = to {
        sql.push_str(" AND date <= ?");
        values.push(Box::new(Day(to)));
    }
    sql
}

impl Tx<'_> {
    fn query_with<T>(
        &self,
        sql: &str,
        values: &[Box<dyn ToSql>],
        map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> RepoResult<Vec<T>> {
        let mut query = self.sql.prepare(sql).sql()?;
        let rows = query
            .query_map(params_from_iter(values.iter()), map)
            .sql()?;
        rows.collect::<Result<_, _>>().sql()
    }
}

impl Goals for Tx<'_> {
    fn create_goal(&mut self, g: &Goal) -> RepoResult<Stored<Goal>> {
        self.sql
            .execute(
                "INSERT INTO goals (name, target_amount_inr, target_date, assumed_return_pct,
                                    monthly_contribution_inr, notes, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    g.name,
                    g.target_amount.0,
                    Day(g.target_date),
                    g.assumed_return_pct,
                    g.monthly_contribution.0,
                    g.notes,
                    At(self.now)
                ],
            )
            .sql()?;
        Ok(Stored {
            row: Goal {
                id: self.sql.last_insert_rowid(),
                ..g.clone()
            },
            created_at: self.now,
        })
    }

    fn goal(&mut self, id: i64) -> RepoResult<Option<Stored<Goal>>> {
        self.row(
            &format!("SELECT {GOAL} FROM goals WHERE id = ?1"),
            &[&id],
            goal,
        )
    }

    fn goals(&mut self) -> RepoResult<Vec<Stored<Goal>>> {
        self.rows(&format!("SELECT {GOAL} FROM goals ORDER BY id"), &[], goal)
    }

    fn update_goal(&mut self, g: &Goal) -> RepoResult<()> {
        let n = self
            .sql
            .execute(
                "UPDATE goals SET name = ?2, target_amount_inr = ?3, target_date = ?4,
                        assumed_return_pct = ?5, monthly_contribution_inr = ?6, notes = ?7
                 WHERE id = ?1",
                params![
                    g.id,
                    g.name,
                    g.target_amount.0,
                    Day(g.target_date),
                    g.assumed_return_pct,
                    g.monthly_contribution.0,
                    g.notes
                ],
            )
            .sql()?;
        found(n, "goal", g.id)
    }

    fn delete_goal(&mut self, id: i64) -> RepoResult<()> {
        let n = self
            .sql
            .execute("DELETE FROM goals WHERE id = ?1", [id])
            .sql()?;
        found(n, "goal", id)
    }

    fn create_allocation(&mut self, a: &GoalAllocation) -> RepoResult<GoalAllocation> {
        self.sql
            .execute(
                "INSERT INTO goal_allocations (goal_id, asset_id, allocation_pct) VALUES (?1, ?2, ?3)",
                params![a.goal_id, a.asset_id, a.allocation_pct],
            )
            .sql()?;
        Ok(GoalAllocation {
            id: self.sql.last_insert_rowid(),
            ..a.clone()
        })
    }

    fn allocation(&mut self, id: i64) -> RepoResult<Option<GoalAllocation>> {
        self.row(
            &format!("SELECT {ALLOCATION} FROM goal_allocations WHERE id = ?1"),
            &[&id],
            allocation,
        )
    }

    fn allocation_of(&mut self, goal_id: i64, asset_id: i64) -> RepoResult<Option<GoalAllocation>> {
        self.row(
            &format!(
                "SELECT {ALLOCATION} FROM goal_allocations WHERE goal_id = ?1 AND asset_id = ?2"
            ),
            &[&goal_id, &asset_id],
            allocation,
        )
    }

    fn allocations_of_goal(&mut self, goal_id: i64) -> RepoResult<Vec<GoalAllocation>> {
        self.rows(
            &format!("SELECT {ALLOCATION} FROM goal_allocations WHERE goal_id = ?1 ORDER BY id"),
            &[&goal_id],
            allocation,
        )
    }

    fn allocations_of_asset(&mut self, asset_id: i64) -> RepoResult<Vec<GoalAllocation>> {
        self.rows(
            &format!("SELECT {ALLOCATION} FROM goal_allocations WHERE asset_id = ?1 ORDER BY id"),
            &[&asset_id],
            allocation,
        )
    }

    fn update_allocation(&mut self, id: i64, allocation_pct: i64) -> RepoResult<()> {
        let n = self
            .sql
            .execute(
                "UPDATE goal_allocations SET allocation_pct = ?2 WHERE id = ?1",
                params![id, allocation_pct],
            )
            .sql()?;
        found(n, "goal share", id)
    }

    fn delete_allocation(&mut self, id: i64) -> RepoResult<()> {
        let n = self
            .sql
            .execute("DELETE FROM goal_allocations WHERE id = ?1", [id])
            .sql()?;
        found(n, "goal share", id)
    }
}

impl Snapshots for Tx<'_> {
    fn upsert_snapshot(&mut self, s: &PortfolioSnapshot) -> RepoResult<Stored<PortfolioSnapshot>> {
        // One per member (or household) and day: the unique index on coalesce(member_id, 0).
        self.sql
            .execute(
                "INSERT INTO portfolio_snapshots (member_id, date, total_value_paise, breakdown_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (coalesce(member_id, 0), date)
                 DO UPDATE SET total_value_paise = excluded.total_value_paise,
                               breakdown_json = excluded.breakdown_json",
                params![s.member_id, Day(s.date), s.total_value.0, s.breakdown_json, At(self.now)],
            )
            .sql()?;
        self.row(
            &format!(
                "SELECT {SNAPSHOT} FROM portfolio_snapshots
                 WHERE coalesce(member_id, 0) = coalesce(?1, 0) AND date = ?2"
            ),
            &[&s.member_id, &Day(s.date)],
            snapshot,
        )?
        .ok_or_else(|| dhan_ports::RepoError::Storage("the snapshot saved is not there".into()))
    }

    fn snapshots(
        &mut self,
        from: Option<Date>,
        to: Option<Date>,
        member_ids: Option<&[i64]>,
    ) -> RepoResult<Vec<Stored<PortfolioSnapshot>>> {
        let mut values = Vec::new();
        let mut sql = format!("SELECT {SNAPSHOT} FROM portfolio_snapshots WHERE 1");
        sql.push_str(&whose("member_id", member_ids, &mut values));
        sql.push_str(&between(from, to, &mut values));
        sql.push_str(" ORDER BY date, id");
        self.query_with(&sql, &values, snapshot)
    }

    fn snapshot_totals(
        &mut self,
        from: Option<Date>,
        to: Option<Date>,
        member_ids: Option<&[i64]>,
    ) -> RepoResult<Vec<SnapshotTotal>> {
        let mut values = Vec::new();
        let mut sql =
            "SELECT date, sum(total_value_paise) FROM portfolio_snapshots WHERE 1".to_owned();
        sql.push_str(&whose("member_id", member_ids, &mut values));
        sql.push_str(&between(from, to, &mut values));
        sql.push_str(" GROUP BY date ORDER BY date");
        self.query_with(&sql, &values, |r| {
            Ok(SnapshotTotal {
                date: day(r, 0)?,
                total_value: Paise(r.get(1)?),
            })
        })
    }

    fn snapshot_on(&mut self, date: Date) -> RepoResult<Option<Stored<PortfolioSnapshot>>> {
        self.row(
            &format!(
                "SELECT {SNAPSHOT} FROM portfolio_snapshots WHERE date = ?1 ORDER BY id LIMIT 1"
            ),
            &[&Day(date)],
            snapshot,
        )
    }
}

impl FamilyInfos for Tx<'_> {
    fn create_family_info(&mut self, f: &FamilyInfo) -> RepoResult<Stored<FamilyInfo>> {
        self.sql
            .execute(
                "INSERT INTO family_info (member_id, category, label, fields_json, notes, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![f.member_id, f.category.as_str(), f.label, f.fields_json, f.notes, At(self.now)],
            )
            .sql()?;
        Ok(Stored {
            row: FamilyInfo {
                id: self.sql.last_insert_rowid(),
                ..f.clone()
            },
            created_at: self.now,
        })
    }

    fn family_info(&mut self, id: i64) -> RepoResult<Option<Stored<FamilyInfo>>> {
        self.row(
            &format!("SELECT {FAMILY} FROM family_info WHERE id = ?1"),
            &[&id],
            family,
        )
    }

    fn family_infos(
        &mut self,
        category: Option<FamilyCategory>,
        member_ids: Option<&[i64]>,
    ) -> RepoResult<Vec<Stored<FamilyInfo>>> {
        let mut values = Vec::new();
        let mut sql = format!("SELECT {FAMILY} FROM family_info WHERE 1");
        sql.push_str(&whose("member_id", member_ids, &mut values));
        if let Some(c) = category {
            sql.push_str(" AND category = ?");
            values.push(Box::new(c.as_str()));
        }
        sql.push_str(" ORDER BY id");
        self.query_with(&sql, &values, family)
    }

    fn update_family_info(&mut self, f: &FamilyInfo) -> RepoResult<()> {
        let n = self
            .sql
            .execute(
                "UPDATE family_info SET member_id = ?2, category = ?3, label = ?4, fields_json = ?5,
                        notes = ?6
                 WHERE id = ?1",
                params![f.id, f.member_id, f.category.as_str(), f.label, f.fields_json, f.notes],
            )
            .sql()?;
        found(n, "family information card", f.id)
    }

    fn delete_family_info(&mut self, id: i64) -> RepoResult<()> {
        let n = self
            .sql
            .execute("DELETE FROM family_info WHERE id = ?1", [id])
            .sql()?;
        found(n, "family information card", id)
    }
}
