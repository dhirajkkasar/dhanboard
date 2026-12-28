//! The tax page's questions, each read once from the store.

use std::sync::Arc;

use dhan_domain::{Fy, Paise};
use dhan_ports::{Clock, LossType, Repos, Store, TaxPayment};
use dhan_rules::{SchemeList, TaxRules};
use indexmap::IndexMap;
use jiff::civil::Date;

use super::other_income::{KINDS, other_income};
use super::summary::{
    Harvest, MemberYear, PaymentRow, Records, TaxSummary, Unrealised, harvest, summary, unrealised,
    year_facts,
};
use crate::error::{ServiceError, ServiceResult};
use crate::returns::Context;

/// A year's income as typed: amounts by kind and, or instead, the year's total.
#[derive(Clone, Default, PartialEq)]
pub struct IncomeUpdate {
    pub member_id: i64,
    pub fy: String,
    /// Rupees by kind (`SALARY`, `RENT`, `OTHER`); an empty set clears the year.
    pub other_income: Option<IndexMap<String, f64>>,
    /// One total that includes everything. Exactly one of the two is given.
    pub total_income_inr: Option<f64>,
}

/// A tax payment as typed, in rupees.
#[derive(Clone, PartialEq)]
pub struct NewPayment {
    pub member_id: i64,
    pub fy: String,
    pub kind: String,
    pub description: Option<String>,
    pub paid_on: Option<Date>,
    pub reference: Option<String>,
    pub amount_inr: f64,
}

impl std::fmt::Debug for IncomeUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the amounts.
        f.debug_struct("IncomeUpdate")
            .field("member_id", &self.member_id)
            .field("fy", &self.fy)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for NewPayment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the amount, description or challan number.
        f.debug_struct("NewPayment")
            .field("member_id", &self.member_id)
            .field("fy", &self.fy)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

pub struct TaxService<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
    rules: &'static TaxRules,
    schemes: &'static SchemeList,
}

impl<S> std::fmt::Debug for TaxService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaxService").finish_non_exhaustive()
    }
}

/// What a payment can be.
const PAYMENT_KINDS: [&str; 4] = ["TDS", "TCS", "ADVANCE", "SELF_ASSESSMENT"];

/// "2025-2026" is kept as "2025-26", the name everything else uses.
fn usual_label(fy: &str) -> ServiceResult<Fy> {
    fy.parse::<Fy>()
        .map_err(|_| ServiceError::Invalid("Expected a financial year such as 2024-25.".into()))
}

fn invalid(e: String) -> ServiceError {
    ServiceError::Unworkable(e)
}

/// Whether the 87A rebate applies: an HUF (a PAN with H fourth) gets none.
fn individual(r: &mut dyn Repos, member_id: Option<i64>) -> ServiceResult<bool> {
    let Some(id) = member_id else {
        return Ok(true);
    };
    Ok(r.members()?.iter().find(|m| m.id == id).is_none_or(|m| {
        m.pan
            .as_str()
            .chars()
            .nth(3)
            .is_none_or(|c| !c.eq_ignore_ascii_case(&'H'))
    }))
}

impl<S: Store> TaxService<S> {
    /// With the tax rules and scheme list built into the app.
    pub fn new(store: Arc<S>, clock: Arc<dyn Clock>) -> TaxService<S> {
        TaxService {
            store,
            clock,
            rules: TaxRules::bundled(),
            schemes: SchemeList::bundled(),
        }
    }

    fn context(&self) -> Context<'static> {
        Context {
            today: self.clock.today(),
            rules: self.rules,
            schemes: self.schemes,
        }
    }

    fn records(r: &mut dyn Repos, member_id: Option<i64>) -> ServiceResult<Records> {
        Ok(Records {
            portfolio: r.portfolio()?,
            losses: match member_id {
                Some(id) => r.losses(id)?,
                None => Vec::new(),
            },
        })
    }

    /// The member's own figures for the year: other income, typed amounts, payments.
    fn member_year(
        &self,
        r: &mut dyn Repos,
        records: &Records,
        cx: &Context<'_>,
        member_id: Option<i64>,
        fy: Fy,
        facts_tracked: f64,
    ) -> ServiceResult<MemberYear> {
        let individual = individual(r, member_id)?;
        let Some(id) = member_id else {
            return Ok(MemberYear {
                individual,
                ..MemberYear::default()
            });
        };
        let years = r.tax_years(id)?;
        let returns = r.itr_returns(id)?;
        let label = fy.label();
        let lines = other_income(self.rules, &returns, &years, &label, |year| {
            if year == label {
                return facts_tracked;
            }
            year.parse::<Fy>().map_or(0.0, |other| {
                year_facts(records, cx, member_id, other).tracked()
            })
        });
        let entered: IndexMap<String, f64> = years
            .iter()
            .filter(|y| y.fy_label == label)
            .flat_map(|y| {
                y.income
                    .iter()
                    .map(|(k, p)| (k.clone(), crate::returns::rupees(Paise(*p))))
            })
            .collect();
        Ok(MemberYear {
            lines,
            entered: (!entered.is_empty()).then_some(entered),
            payments: r
                .tax_payments(id, &label)?
                .iter()
                .map(PaymentRow::from)
                .collect(),
            individual,
        })
    }

    /// The year's tax page. Like the Python app, it records this year's losses not set off
    /// as carried forward, unless a filed return already settles the year.
    ///
    /// # Errors
    /// `Invalid` for a malformed year; `Unworkable` for a year without tax rules.
    pub fn summary(&self, fy_text: &str, member_id: Option<i64>) -> ServiceResult<TaxSummary> {
        let fy = usual_label(fy_text)?;
        if fy.label() != fy_text {
            // Python looks for the rules file under the label as given, finds none and fails.
            return Err(ServiceError::Invalid(format!(
                "Write the year as {}.",
                fy.label()
            )));
        }
        let cx = self.context();
        let (facts, member) = self.store.read(|r| {
            let records = Self::records(r, member_id)?;
            let facts = year_facts(&records, &cx, member_id, fy);
            let member = self.member_year(r, &records, &cx, member_id, fy, facts.tracked())?;
            Ok::<_, ServiceError>((facts, member))
        })?;
        let page = summary(&facts, member, &cx, member_id, fy).map_err(invalid)?;
        if let Some(id) = member_id {
            self.record_losses(id, fy, page.new_losses)?;
        }
        Ok(page)
    }

    /// Records this year's losses not set off: replaced, never added to, so asking twice is
    /// safe. Losses up to the latest filed return are settled by it. A loss typed from a filed
    /// return (it has a filing date), or one whose remainder was set by hand, is the person's
    /// own figure and stays (owner's decision, migration log item 7; Python replaced it). A
    /// return generated here also gives its losses a filing date: from then on the return's
    /// figure, not this page's, is the year's, until the return is generated again.
    fn record_losses(&self, member_id: i64, fy: Fy, (stcl, ltcl): (f64, f64)) -> ServiceResult<()> {
        if stcl <= 0.0 && ltcl <= 0.0 {
            return Ok(());
        }
        let label = fy.label();
        let start = fy.start_year();
        let expires = format!("{}-{:02}", start + 8, (start + 9) % 100);
        self.store.write(|r| {
            let filed = r
                .itr_returns(member_id)?
                .iter()
                .filter(|x| x.status == "filed")
                .map(|x| x.fy_label.clone())
                .max()
                .unwrap_or_default();
            if label <= filed || !r.members()?.iter().any(|m| m.id == member_id) {
                return Ok(());
            }
            for (kind, amount) in [(LossType::Stcl, stcl), (LossType::Ltcl, ltcl)] {
                let typed = r.loss(member_id, &label, kind)?.is_some_and(|l| {
                    l.date_of_filing.is_some() || (l.remaining_inr - l.amount_inr).abs() >= 0.005
                });
                if amount > 0.0 && !typed {
                    r.set_loss(member_id, &label, kind, amount, &expires, None)?;
                }
            }
            Ok::<_, ServiceError>(())
        })
    }

    /// The open lots of open holdings and their unrealised gains.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn unrealised(&self, member_id: Option<i64>) -> ServiceResult<Unrealised> {
        let p = self.store.read(|r| Ok::<_, ServiceError>(r.portfolio()?))?;
        Ok(unrealised(&p, &self.context(), member_id))
    }

    /// What can still be sold this year to save tax.
    ///
    /// # Errors
    /// `Unworkable` when this year has no tax rules.
    pub fn harvest(&self, member_id: Option<i64>) -> ServiceResult<Harvest> {
        let cx = self.context();
        let fy = Fy::containing(cx.today).map_err(|e| ServiceError::Unworkable(e.to_string()))?;
        let (income, member) = self.store.read(|r| {
            let records = Self::records(r, member_id)?;
            let facts = year_facts(&records, &cx, member_id, fy);
            let member = self.member_year(r, &records, &cx, member_id, fy, facts.tracked())?;
            let lots = unrealised(&records.portfolio, &cx, member_id).lots;
            Ok::<_, ServiceError>((facts.income(&member.lines), (member.individual, lots)))
        })?;
        harvest(&income, &member.1, &cx, member.0).map_err(invalid)
    }

    /// The years the app has tax rules for.
    pub fn available_years(&self) -> Vec<String> {
        self.rules.years().map(Fy::label).collect()
    }

    fn member_exists(r: &mut dyn Repos, member_id: i64) -> ServiceResult<()> {
        if r.members()?.iter().any(|m| m.id == member_id) {
            Ok(())
        } else {
            Err(ServiceError::NotFound(format!(
                "Member {member_id} not found"
            )))
        }
    }

    /// Saves a year's income; the two ways to give it replace each other.
    ///
    /// # Errors
    /// `Invalid` for a malformed year or amount; `NotFound` for an unknown member.
    pub fn set_income(&self, body: &IncomeUpdate) -> ServiceResult<String> {
        if body.other_income.is_some() == body.total_income_inr.is_some() {
            return Err(ServiceError::Invalid(
                "Give either other_income or total_income_inr".into(),
            ));
        }
        let label = usual_label(&body.fy)?.label();
        let not_amount =
            || ServiceError::Invalid("Each amount must be a number of rupees, 0 or more.".into());
        let mut amounts = Vec::new();
        for (kind, rupees) in body.other_income.iter().flatten() {
            if !KINDS.contains(&kind.as_str()) {
                return Err(ServiceError::Invalid(
                    "Income can be SALARY, RENT or OTHER.".into(),
                ));
            }
            if !(rupees.is_finite() && *rupees >= 0.0) {
                return Err(not_amount());
            }
            let paise = Paise::from_rupees_f64(*rupees).map_err(|_| not_amount())?;
            amounts.push((kind.clone(), paise.0));
        }
        if let Some(total) = body.total_income_inr
            && !(total.is_finite() && total >= 0.0 && Paise::from_rupees_f64(total).is_ok())
        {
            return Err(not_amount());
        }
        self.store.write(|r| {
            Self::member_exists(r, body.member_id)?;
            r.replace_income(body.member_id, &label, &amounts)?;
            r.set_total_income(body.member_id, &label, body.total_income_inr)?;
            Ok::<_, ServiceError>(())
        })?;
        Ok(label)
    }

    /// # Errors
    /// `Invalid` for a malformed year or amount; `NotFound` for an unknown member.
    pub fn add_payment(&self, body: &NewPayment) -> ServiceResult<PaymentRow> {
        if !PAYMENT_KINDS.contains(&body.kind.as_str()) {
            return Err(ServiceError::Invalid(
                "A payment is TDS, TCS, ADVANCE or SELF_ASSESSMENT.".into(),
            ));
        }
        let long = |text: &Option<String>, most: usize| {
            text.as_ref().is_some_and(|t| t.chars().count() > most)
        };
        if long(&body.description, 255) || long(&body.reference, 100) {
            return Err(ServiceError::Invalid(
                "The description can be 255 characters and the reference 100.".into(),
            ));
        }
        let label = usual_label(&body.fy)?.label();
        let not_amount =
            || ServiceError::Invalid("The amount must be at least 0.01 rupees.".into());
        if !(body.amount_inr.is_finite() && body.amount_inr >= 0.01) {
            return Err(not_amount());
        }
        let amount = Paise::from_rupees_f64(body.amount_inr).map_err(|_| not_amount())?;
        self.store.write(|r| {
            Self::member_exists(r, body.member_id)?;
            let row = r.create_tax_payment(&TaxPayment {
                id: 0,
                member_id: body.member_id,
                fy_label: label.clone(),
                kind: body.kind.clone(),
                description: body.description.clone(),
                paid_on: body.paid_on,
                reference: body.reference.clone(),
                amount,
            })?;
            Ok::<_, ServiceError>(PaymentRow::from(&row))
        })
    }

    /// # Errors
    /// `NotFound` for an unknown payment.
    pub fn delete_payment(&self, id: i64) -> ServiceResult<()> {
        self.store.write(|r| {
            if r.tax_payment(id)?.is_none() {
                return Err(ServiceError::NotFound(format!("Payment {id} not found")));
            }
            r.delete_tax_payment(id)?;
            Ok(())
        })
    }
}
