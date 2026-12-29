//! Assets and what hangs off them: transactions, valuations, deposit terms, statement
//! snapshots and the cached price.

use std::fmt::Write as _;

use dhan_domain::{Asset, Paise, Txn};
use dhan_ports::{
    AssetFilter, Assets, CasSnapshot, CasSnapshots, Deposit, Deposits, Price, RepoResult, Stored,
    Transactions, Valuation, Valuations,
};
use jiff::civil::Date;
use rusqlite::{OptionalExtension, Row, ToSql, params, params_from_iter};

use super::members::found;
use crate::sql::{At, Day, Sql, at, day, named, placeholders};
use crate::store::Tx;

pub(super) const ASSET: &str = "id, member_id, name, identifier, mfapi_scheme_code, scheme_category, \
                     asset_type, asset_class, currency, is_active, notes, created_at";

pub(super) fn asset(row: &Row<'_>) -> rusqlite::Result<Stored<Asset>> {
    Ok(Stored {
        row: Asset {
            id: row.get(0)?,
            member_id: row.get(1)?,
            name: row.get(2)?,
            identifier: row.get(3)?,
            mfapi_scheme_code: row.get(4)?,
            scheme_category: row.get(5)?,
            asset_type: named(row, 6)?,
            asset_class: named(row, 7)?,
            currency: row.get(8)?,
            is_active: row.get(9)?,
            notes: row.get(10)?,
        },
        created_at: at(row, 11)?,
    })
}

pub(super) const TXN: &str = "id, txn_id, asset_id, type, date, units, price_per_unit, forex_rate, \
                   amount_inr, charges_inr, lot_id, notes, created_at";

pub(super) fn txn(row: &Row<'_>) -> rusqlite::Result<Stored<Txn>> {
    Ok(Stored {
        row: Txn {
            id: row.get(0)?,
            txn_id: row.get(1)?,
            asset_id: row.get(2)?,
            kind: named(row, 3)?,
            date: day(row, 4)?,
            units: row.get(5)?,
            price_per_unit: row.get(6)?,
            forex_rate: row.get(7)?,
            amount: Paise(row.get(8)?),
            charges: Paise(row.get(9)?),
            lot_id: row.get(10)?,
            notes: row.get(11)?,
        },
        created_at: at(row, 12)?,
    })
}

pub(super) const VALUATION: &str = "id, asset_id, date, value_inr, source, notes, created_at";

pub(super) fn valuation(row: &Row<'_>) -> rusqlite::Result<Stored<Valuation>> {
    Ok(Stored {
        row: Valuation {
            id: row.get(0)?,
            asset_id: row.get(1)?,
            date: day(row, 2)?,
            value: Paise(row.get(3)?),
            source: row.get(4)?,
            notes: row.get(5)?,
        },
        created_at: at(row, 6)?,
    })
}

pub(super) const DEPOSIT: &str = "asset_id, bank, fd_type, principal_amount, interest_rate_pct, compounding, \
                       start_date, maturity_date, maturity_amount, is_matured, tds_applicable, \
                       notes, created_at";

pub(super) fn deposit(row: &Row<'_>) -> rusqlite::Result<Stored<Deposit>> {
    Ok(Stored {
        row: Deposit {
            asset_id: row.get(0)?,
            bank: row.get(1)?,
            fd_type: named(row, 2)?,
            principal: Paise(row.get(3)?),
            interest_rate_pct: row.get(4)?,
            compounding: named(row, 5)?,
            start_date: day(row, 6)?,
            maturity_date: day(row, 7)?,
            maturity_amount: row.get::<_, Option<i64>>(8)?.map(Paise),
            is_matured: row.get(9)?,
            tds_applicable: row.get(10)?,
            notes: row.get(11)?,
        },
        created_at: at(row, 12)?,
    })
}

const CAS: &str = "id, asset_id, date, closing_units, nav_price_inr, market_value_inr, \
                   total_cost_inr, created_at";

fn cas(row: &Row<'_>) -> rusqlite::Result<Stored<CasSnapshot>> {
    Ok(Stored {
        row: CasSnapshot {
            id: row.get(0)?,
            asset_id: row.get(1)?,
            date: day(row, 2)?,
            closing_units: row.get(3)?,
            nav_price: Paise(row.get(4)?),
            market_value: Paise(row.get(5)?),
            total_cost: Paise(row.get(6)?),
        },
        created_at: at(row, 7)?,
    })
}

impl Tx<'_> {
    pub(crate) fn rows<T>(
        &self,
        sql: &str,
        params: &[&dyn ToSql],
        map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> RepoResult<Vec<T>> {
        let mut query = self.sql.prepare_cached(sql).sql()?;
        let rows = query.query_map(params, map).sql()?;
        rows.collect::<Result<_, _>>().sql()
    }

    pub(crate) fn row<T>(
        &self,
        sql: &str,
        params: &[&dyn ToSql],
        map: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
    ) -> RepoResult<Option<T>> {
        let mut query = self.sql.prepare_cached(sql).sql()?;
        query.query_row(params, map).optional().sql()
    }
}

impl Assets for Tx<'_> {
    fn create_asset(&mut self, a: &Asset) -> RepoResult<Stored<Asset>> {
        self.sql
            .execute(
                "INSERT INTO assets (member_id, name, identifier, mfapi_scheme_code, scheme_category,
                                     asset_type, asset_class, currency, is_active, notes, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    a.member_id,
                    a.name,
                    a.identifier,
                    a.mfapi_scheme_code,
                    a.scheme_category,
                    a.asset_type.as_str(),
                    a.asset_class.as_str(),
                    a.currency,
                    a.is_active,
                    a.notes,
                    At(self.now)
                ],
            )
            .sql()?;
        Ok(Stored {
            row: Asset {
                id: self.sql.last_insert_rowid(),
                ..a.clone()
            },
            created_at: self.now,
        })
    }

    fn asset(&mut self, id: i64) -> RepoResult<Option<Stored<Asset>>> {
        self.row(
            &format!("SELECT {ASSET} FROM assets WHERE id = ?1"),
            &[&id],
            asset,
        )
    }

    fn asset_by_identifier(&mut self, identifier: &str) -> RepoResult<Option<Stored<Asset>>> {
        self.row(
            &format!("SELECT {ASSET} FROM assets WHERE identifier = ?1 ORDER BY id LIMIT 1"),
            &[&identifier],
            asset,
        )
    }

    fn assets(&mut self, filter: &AssetFilter) -> RepoResult<Vec<Stored<Asset>>> {
        let mut sql = format!("SELECT {ASSET} FROM assets WHERE 1");
        let mut values: Vec<Box<dyn ToSql>> = Vec::new();
        if let Some(ids) = &filter.member_ids {
            let _ = write!(sql, " AND member_id IN {}", placeholders(ids.len()));
            values.extend(ids.iter().map(|&i| Box::new(i) as Box<dyn ToSql>));
        }
        if let Some(t) = filter.asset_type {
            sql.push_str(" AND asset_type = ?");
            values.push(Box::new(t.as_str()));
        }
        if let Some(c) = filter.asset_class {
            sql.push_str(" AND asset_class = ?");
            values.push(Box::new(c.as_str()));
        }
        if let Some(active) = filter.active {
            sql.push_str(" AND is_active = ?");
            values.push(Box::new(active));
        }
        sql.push_str(" ORDER BY id");
        let mut query = self.sql.prepare(&sql).sql()?;
        let rows = query
            .query_map(params_from_iter(values.iter()), asset)
            .sql()?;
        rows.collect::<Result<_, _>>().sql()
    }

    fn update_asset(&mut self, a: &Asset) -> RepoResult<()> {
        let n = self
            .sql
            .execute(
                "UPDATE assets SET member_id = ?2, name = ?3, identifier = ?4, mfapi_scheme_code = ?5,
                        scheme_category = ?6, asset_type = ?7, asset_class = ?8, currency = ?9,
                        is_active = ?10, notes = ?11
                 WHERE id = ?1",
                params![
                    a.id,
                    a.member_id,
                    a.name,
                    a.identifier,
                    a.mfapi_scheme_code,
                    a.scheme_category,
                    a.asset_type.as_str(),
                    a.asset_class.as_str(),
                    a.currency,
                    a.is_active,
                    a.notes
                ],
            )
            .sql()?;
        found(n, "asset", a.id)
    }

    fn delete_asset(&mut self, id: i64) -> RepoResult<()> {
        let n = self
            .sql
            .execute("DELETE FROM assets WHERE id = ?1", [id])
            .sql()?;
        found(n, "asset", id)
    }

    fn unmatured_past_maturity(&mut self, today: Date) -> RepoResult<Vec<Stored<Asset>>> {
        let columns = ASSET
            .split(", ")
            .map(|c| format!("a.{}", c.trim()))
            .collect::<Vec<_>>()
            .join(", ");
        self.rows(
            &format!(
                "SELECT {columns} FROM assets a JOIN deposits d ON d.asset_id = a.id
                 WHERE a.asset_type IN ('FD', 'RD') AND a.is_active = 1 AND d.is_matured = 0
                   AND d.maturity_date <= ?1
                 ORDER BY a.id"
            ),
            &[&Day(today)],
            asset,
        )
    }

    fn price(&mut self, asset_id: i64) -> RepoResult<Option<Price>> {
        let found = self.row(
            "SELECT price_inr, price_fetched_at, price_source, price_is_stale FROM assets WHERE id = ?1",
            &[&asset_id],
            |r| {
                let price: Option<i64> = r.get(0)?;
                Ok(match price {
                    Some(p) => Some(Price {
                        price: Paise(p),
                        fetched_at: at(r, 1)?,
                        source: r.get(2)?,
                        is_stale: r.get(3)?,
                    }),
                    None => None,
                })
            },
        )?;
        Ok(found.flatten())
    }

    fn set_price(&mut self, asset_id: i64, p: &Price) -> RepoResult<()> {
        let n = self
            .sql
            .execute(
                "UPDATE assets SET price_inr = ?2, price_fetched_at = ?3, price_source = ?4,
                        price_is_stale = ?5
                 WHERE id = ?1",
                params![asset_id, p.price.0, At(p.fetched_at), p.source, p.is_stale],
            )
            .sql()?;
        found(n, "asset", asset_id)
    }
}

impl Transactions for Tx<'_> {
    fn create_txn(&mut self, t: &Txn) -> RepoResult<Stored<Txn>> {
        self.sql
            .execute(
                "INSERT INTO transactions (txn_id, asset_id, type, date, units, price_per_unit,
                                           forex_rate, amount_inr, charges_inr, lot_id, notes,
                                           created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    t.txn_id,
                    t.asset_id,
                    t.kind.as_str(),
                    Day(t.date),
                    t.units,
                    t.price_per_unit,
                    t.forex_rate,
                    t.amount.0,
                    t.charges.0,
                    t.lot_id,
                    t.notes,
                    At(self.now)
                ],
            )
            .sql()?;
        Ok(Stored {
            row: Txn {
                id: self.sql.last_insert_rowid(),
                ..t.clone()
            },
            created_at: self.now,
        })
    }

    fn txn(&mut self, id: i64) -> RepoResult<Option<Stored<Txn>>> {
        self.row(
            &format!("SELECT {TXN} FROM transactions WHERE id = ?1"),
            &[&id],
            txn,
        )
    }

    fn txn_by_txn_id(&mut self, txn_id: &str) -> RepoResult<Option<Stored<Txn>>> {
        self.row(
            &format!("SELECT {TXN} FROM transactions WHERE txn_id = ?1"),
            &[&txn_id],
            txn,
        )
    }

    fn txns_of_asset(&mut self, asset_id: i64) -> RepoResult<Vec<Stored<Txn>>> {
        self.rows(
            &format!(
                "SELECT {TXN} FROM transactions WHERE asset_id = ?1 ORDER BY date DESC, id DESC"
            ),
            &[&asset_id],
            txn,
        )
    }

    fn txns_page(
        &mut self,
        asset_id: i64,
        page: u32,
        page_size: u32,
    ) -> RepoResult<Vec<Stored<Txn>>> {
        let offset = i64::from(page.max(1) - 1).saturating_mul(i64::from(page_size));
        self.rows(
            &format!(
                "SELECT {TXN} FROM transactions WHERE asset_id = ?1
                 ORDER BY date DESC, id DESC LIMIT ?2 OFFSET ?3"
            ),
            &[&asset_id, &i64::from(page_size), &offset],
            txn,
        )
    }

    fn count_txns(&mut self, asset_id: i64) -> RepoResult<i64> {
        Ok(self
            .row(
                "SELECT count(*) FROM transactions WHERE asset_id = ?1",
                &[&asset_id],
                |r| r.get(0),
            )?
            .unwrap_or(0))
    }

    fn all_txns(&mut self) -> RepoResult<Vec<Stored<Txn>>> {
        self.rows(
            &format!("SELECT {TXN} FROM transactions ORDER BY date DESC, id DESC"),
            &[],
            txn,
        )
    }

    fn update_txn(&mut self, t: &Txn) -> RepoResult<()> {
        let n = self
            .sql
            .execute(
                "UPDATE transactions SET txn_id = ?2, asset_id = ?3, type = ?4, date = ?5, units = ?6,
                        price_per_unit = ?7, forex_rate = ?8, amount_inr = ?9, charges_inr = ?10,
                        lot_id = ?11, notes = ?12
                 WHERE id = ?1",
                params![
                    t.id,
                    t.txn_id,
                    t.asset_id,
                    t.kind.as_str(),
                    Day(t.date),
                    t.units,
                    t.price_per_unit,
                    t.forex_rate,
                    t.amount.0,
                    t.charges.0,
                    t.lot_id,
                    t.notes
                ],
            )
            .sql()?;
        found(n, "transaction", t.id)
    }

    fn delete_txn(&mut self, id: i64) -> RepoResult<()> {
        let n = self
            .sql
            .execute("DELETE FROM transactions WHERE id = ?1", [id])
            .sql()?;
        found(n, "transaction", id)
    }
}

impl Valuations for Tx<'_> {
    fn create_valuation(&mut self, v: &Valuation) -> RepoResult<Stored<Valuation>> {
        self.sql
            .execute(
                "INSERT INTO valuations (asset_id, date, value_inr, source, notes, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    v.asset_id,
                    Day(v.date),
                    v.value.0,
                    v.source,
                    v.notes,
                    At(self.now)
                ],
            )
            .sql()?;
        Ok(Stored {
            row: Valuation {
                id: self.sql.last_insert_rowid(),
                ..v.clone()
            },
            created_at: self.now,
        })
    }

    fn valuation(&mut self, id: i64) -> RepoResult<Option<Stored<Valuation>>> {
        self.row(
            &format!("SELECT {VALUATION} FROM valuations WHERE id = ?1"),
            &[&id],
            valuation,
        )
    }

    fn valuations_of_asset(&mut self, asset_id: i64) -> RepoResult<Vec<Stored<Valuation>>> {
        self.rows(
            &format!(
                "SELECT {VALUATION} FROM valuations WHERE asset_id = ?1 ORDER BY date DESC, id"
            ),
            &[&asset_id],
            valuation,
        )
    }

    fn delete_valuation(&mut self, id: i64) -> RepoResult<()> {
        let n = self
            .sql
            .execute("DELETE FROM valuations WHERE id = ?1", [id])
            .sql()?;
        found(n, "valuation", id)
    }
}

impl Deposits for Tx<'_> {
    fn create_deposit(&mut self, d: &Deposit) -> RepoResult<Stored<Deposit>> {
        self.sql
            .execute(
                &format!("INSERT INTO deposits ({DEPOSIT}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"),
                params![
                    d.asset_id,
                    d.bank,
                    d.fd_type.as_str(),
                    d.principal.0,
                    d.interest_rate_pct,
                    d.compounding.as_str(),
                    Day(d.start_date),
                    Day(d.maturity_date),
                    d.maturity_amount.map(|p| p.0),
                    d.is_matured,
                    d.tds_applicable,
                    d.notes,
                    At(self.now)
                ],
            )
            .sql()?;
        Ok(Stored {
            row: d.clone(),
            created_at: self.now,
        })
    }

    fn deposit(&mut self, asset_id: i64) -> RepoResult<Option<Stored<Deposit>>> {
        self.row(
            &format!("SELECT {DEPOSIT} FROM deposits WHERE asset_id = ?1"),
            &[&asset_id],
            deposit,
        )
    }

    fn update_deposit(&mut self, d: &Deposit) -> RepoResult<()> {
        let n = self
            .sql
            .execute(
                "UPDATE deposits SET bank = ?2, fd_type = ?3, principal_amount = ?4,
                        interest_rate_pct = ?5, compounding = ?6, start_date = ?7,
                        maturity_date = ?8, maturity_amount = ?9, is_matured = ?10,
                        tds_applicable = ?11, notes = ?12
                 WHERE asset_id = ?1",
                params![
                    d.asset_id,
                    d.bank,
                    d.fd_type.as_str(),
                    d.principal.0,
                    d.interest_rate_pct,
                    d.compounding.as_str(),
                    Day(d.start_date),
                    Day(d.maturity_date),
                    d.maturity_amount.map(|p| p.0),
                    d.is_matured,
                    d.tds_applicable,
                    d.notes
                ],
            )
            .sql()?;
        found(n, "deposit", d.asset_id)
    }
}

impl CasSnapshots for Tx<'_> {
    fn create_cas_snapshot(&mut self, c: &CasSnapshot) -> RepoResult<Stored<CasSnapshot>> {
        self.sql
            .execute(
                "INSERT INTO cas_snapshots (asset_id, date, closing_units, nav_price_inr,
                                            market_value_inr, total_cost_inr, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    c.asset_id,
                    Day(c.date),
                    c.closing_units,
                    c.nav_price.0,
                    c.market_value.0,
                    c.total_cost.0,
                    At(self.now)
                ],
            )
            .sql()?;
        Ok(Stored {
            row: CasSnapshot {
                id: self.sql.last_insert_rowid(),
                ..c.clone()
            },
            created_at: self.now,
        })
    }

    fn latest_cas_snapshot(
        &mut self,
        asset_id: i64,
        before: Option<Date>,
    ) -> RepoResult<Option<Stored<CasSnapshot>>> {
        let before = before.map(Day);
        self.row(
            &format!(
                "SELECT {CAS} FROM cas_snapshots WHERE asset_id = ?1 AND (?2 IS NULL OR date < ?2)
                 ORDER BY date DESC, created_at DESC, id DESC LIMIT 1"
            ),
            &[&asset_id, &before],
            cas,
        )
    }
}
