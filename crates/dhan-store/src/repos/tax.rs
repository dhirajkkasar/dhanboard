//! A member's tax years, tax paid and capital losses carried forward.

use dhan_domain::Paise;
use dhan_ports::{
    LossCarryforward, LossType, Losses, RepoError, RepoResult, Stored, TaxPayment, TaxPayments,
    TaxYear, TaxYears,
};
use indexmap::IndexMap;
use rusqlite::{Row, params};

use super::members::found;
use crate::sql::{At, Day, Sql, at, named, opt_day};
use crate::store::Tx;

fn tax_year(row: &Row<'_>) -> rusqlite::Result<TaxYear> {
    let income: String = row.get(3)?;
    let income: IndexMap<String, i64> = serde_json::from_str(&income).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, e.into())
    })?;
    Ok(TaxYear {
        member_id: row.get(0)?,
        fy_label: row.get(1)?,
        total_income_inr: row.get(2)?,
        income,
    })
}

const PAYMENT: &str =
    "id, member_id, fy_label, kind, description, paid_on, reference, amount_inr, created_at";

fn payment(row: &Row<'_>) -> rusqlite::Result<Stored<TaxPayment>> {
    Ok(Stored {
        row: TaxPayment {
            id: row.get(0)?,
            member_id: row.get(1)?,
            fy_label: row.get(2)?,
            kind: row.get(3)?,
            description: row.get(4)?,
            paid_on: opt_day(row, 5)?,
            reference: row.get(6)?,
            amount: Paise(row.get(7)?),
        },
        created_at: at(row, 8)?,
    })
}

const LOSS: &str = "id, member_id, fy_label, loss_type, amount_inr, remaining_inr, \
                    expires_fy_label, date_of_filing, updated_at, created_at";

fn loss(row: &Row<'_>) -> rusqlite::Result<Stored<LossCarryforward>> {
    Ok(Stored {
        row: LossCarryforward {
            id: row.get(0)?,
            member_id: row.get(1)?,
            fy_label: row.get(2)?,
            loss_type: named(row, 3)?,
            amount_inr: row.get(4)?,
            remaining_inr: row.get(5)?,
            expires_fy_label: row.get(6)?,
            date_of_filing: row.get(7)?,
            updated_at: at(row, 8)?,
        },
        created_at: at(row, 9)?,
    })
}

impl Tx<'_> {
    /// Makes the year's row if there is none, then drops it again once it holds nothing.
    fn edit_year(
        &mut self,
        member_id: i64,
        fy_label: &str,
        change: &str,
        value: &dyn rusqlite::ToSql,
    ) -> RepoResult<()> {
        self.sql
            .execute(
                "INSERT INTO tax_years (member_id, fy_label, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?3) ON CONFLICT (member_id, fy_label) DO NOTHING",
                params![member_id, fy_label, At(self.now)],
            )
            .sql()?;
        self.sql
            .execute(
                &format!(
                    "UPDATE tax_years SET {change}, updated_at = ?3 WHERE member_id = ?1 AND fy_label = ?2"
                ),
                params![member_id, fy_label, At(self.now), value],
            )
            .sql()?;
        self.sql
            .execute(
                "DELETE FROM tax_years WHERE member_id = ?1 AND fy_label = ?2
                   AND total_income_inr IS NULL AND income = '{}'",
                params![member_id, fy_label],
            )
            .sql()?;
        Ok(())
    }
}

impl TaxYears for Tx<'_> {
    fn tax_year(&mut self, member_id: i64, fy_label: &str) -> RepoResult<Option<TaxYear>> {
        self.row(
            "SELECT member_id, fy_label, total_income_inr, income FROM tax_years
             WHERE member_id = ?1 AND fy_label = ?2",
            &[&member_id, &fy_label],
            tax_year,
        )
    }

    fn tax_years(&mut self, member_id: i64) -> RepoResult<Vec<TaxYear>> {
        self.rows(
            "SELECT member_id, fy_label, total_income_inr, income FROM tax_years
             WHERE member_id = ?1 ORDER BY fy_label",
            &[&member_id],
            tax_year,
        )
    }

    fn set_total_income(
        &mut self,
        member_id: i64,
        fy_label: &str,
        total_income_inr: Option<f64>,
    ) -> RepoResult<()> {
        self.edit_year(
            member_id,
            fy_label,
            "total_income_inr = ?4",
            &total_income_inr,
        )
    }

    fn replace_income(
        &mut self,
        member_id: i64,
        fy_label: &str,
        income: &[(String, i64)],
    ) -> RepoResult<()> {
        let mut by_kind = IndexMap::new();
        for (kind, paise) in income {
            if by_kind.insert(kind.clone(), *paise).is_some() {
                return Err(RepoError::Conflict(
                    "an income kind is given twice for one year".into(),
                ));
            }
        }
        let text =
            serde_json::to_string(&by_kind).map_err(|e| RepoError::Storage(e.to_string()))?;
        self.edit_year(member_id, fy_label, "income = ?4", &text)
    }
}

impl TaxPayments for Tx<'_> {
    fn tax_payments(
        &mut self,
        member_id: i64,
        fy_label: &str,
    ) -> RepoResult<Vec<Stored<TaxPayment>>> {
        // Undated first, then by date; Python sorted rows read by ID, which keeps ID order
        // within a date.
        self.rows(
            &format!(
                "SELECT {PAYMENT} FROM tax_payments WHERE member_id = ?1 AND fy_label = ?2
                 ORDER BY paid_on IS NOT NULL, paid_on, id"
            ),
            &[&member_id, &fy_label],
            payment,
        )
    }

    fn tax_payment(&mut self, id: i64) -> RepoResult<Option<Stored<TaxPayment>>> {
        self.row(
            &format!("SELECT {PAYMENT} FROM tax_payments WHERE id = ?1"),
            &[&id],
            payment,
        )
    }

    fn create_tax_payment(&mut self, p: &TaxPayment) -> RepoResult<Stored<TaxPayment>> {
        self.sql
            .execute(
                "INSERT INTO tax_payments (member_id, fy_label, kind, description, paid_on, reference,
                                           amount_inr, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    p.member_id,
                    p.fy_label,
                    p.kind,
                    p.description,
                    p.paid_on.map(Day),
                    p.reference,
                    p.amount.0,
                    At(self.now)
                ],
            )
            .sql()?;
        Ok(Stored {
            row: TaxPayment {
                id: self.sql.last_insert_rowid(),
                ..p.clone()
            },
            created_at: self.now,
        })
    }

    fn delete_tax_payment(&mut self, id: i64) -> RepoResult<()> {
        let n = self
            .sql
            .execute("DELETE FROM tax_payments WHERE id = ?1", [id])
            .sql()?;
        found(n, "tax payment", id)
    }
}

impl Losses for Tx<'_> {
    fn loss(
        &mut self,
        member_id: i64,
        fy_label: &str,
        loss_type: LossType,
    ) -> RepoResult<Option<Stored<LossCarryforward>>> {
        self.row(
            &format!(
                "SELECT {LOSS} FROM loss_carryforwards
                 WHERE member_id = ?1 AND fy_label = ?2 AND loss_type = ?3"
            ),
            &[&member_id, &fy_label, &loss_type.as_str()],
            loss,
        )
    }

    fn losses(&mut self, member_id: i64) -> RepoResult<Vec<Stored<LossCarryforward>>> {
        self.rows(
            &format!(
                "SELECT {LOSS} FROM loss_carryforwards WHERE member_id = ?1 ORDER BY fy_label, loss_type"
            ),
            &[&member_id],
            loss,
        )
    }

    fn set_loss(
        &mut self,
        member_id: i64,
        fy_label: &str,
        loss_type: LossType,
        amount_inr: f64,
        expires_fy_label: &str,
        date_of_filing: Option<&str>,
    ) -> RepoResult<Stored<LossCarryforward>> {
        self.sql
            .execute(
                "INSERT INTO loss_carryforwards (member_id, fy_label, loss_type, amount_inr,
                                                 remaining_inr, expires_fy_label, date_of_filing,
                                                 created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7, ?7)
                 ON CONFLICT (member_id, fy_label, loss_type) DO UPDATE SET
                     amount_inr = excluded.amount_inr, remaining_inr = excluded.amount_inr,
                     expires_fy_label = excluded.expires_fy_label,
                     date_of_filing = coalesce(excluded.date_of_filing, date_of_filing),
                     updated_at = excluded.updated_at",
                params![
                    member_id,
                    fy_label,
                    loss_type.as_str(),
                    amount_inr,
                    expires_fy_label,
                    date_of_filing,
                    At(self.now)
                ],
            )
            .sql()?;
        self.saved_loss(member_id, fy_label, loss_type)
    }

    fn add_loss(
        &mut self,
        member_id: i64,
        fy_label: &str,
        loss_type: LossType,
        amount_inr: f64,
        expires_fy_label: &str,
    ) -> RepoResult<Stored<LossCarryforward>> {
        self.sql
            .execute(
                "INSERT INTO loss_carryforwards (member_id, fy_label, loss_type, amount_inr,
                                                 remaining_inr, expires_fy_label, created_at,
                                                 updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?6)
                 ON CONFLICT (member_id, fy_label, loss_type) DO UPDATE SET
                     amount_inr = amount_inr + excluded.amount_inr,
                     remaining_inr = remaining_inr + excluded.amount_inr,
                     expires_fy_label = excluded.expires_fy_label,
                     updated_at = excluded.updated_at",
                params![
                    member_id,
                    fy_label,
                    loss_type.as_str(),
                    amount_inr,
                    expires_fy_label,
                    At(self.now)
                ],
            )
            .sql()?;
        self.saved_loss(member_id, fy_label, loss_type)
    }

    fn delete_loss(
        &mut self,
        member_id: i64,
        fy_label: &str,
        loss_type: LossType,
    ) -> RepoResult<()> {
        self.sql
            .execute(
                "DELETE FROM loss_carryforwards WHERE member_id = ?1 AND fy_label = ?2 AND loss_type = ?3",
                params![member_id, fy_label, loss_type.as_str()],
            )
            .sql()?;
        Ok(())
    }
}

impl Tx<'_> {
    fn saved_loss(
        &mut self,
        member_id: i64,
        fy_label: &str,
        loss_type: LossType,
    ) -> RepoResult<Stored<LossCarryforward>> {
        self.loss(member_id, fy_label, loss_type)?
            .ok_or_else(|| RepoError::Storage("the loss saved is not there".into()))
    }
}
