//! The rows the repositories read and write, beside the core types of `dhan-domain`
//! (members, assets, transactions). IDs given to `create` methods are ignored: the store
//! gives each new row its own.

use std::ops::{Deref, DerefMut};

use dhan_domain::{AssetClass, AssetType, Compounding, DepositType, Paise, string_enum};
use indexmap::IndexMap;
use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use serde_json::{Map, Value};

/// A row as stored, with the time it was first saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Stored<T> {
    pub row: T,
    pub created_at: Timestamp,
}

impl<T> Deref for Stored<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.row
    }
}

impl<T> DerefMut for Stored<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.row
    }
}

/// Which assets to list. `None` lets every value through.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetFilter {
    pub asset_type: Option<AssetType>,
    pub asset_class: Option<AssetClass>,
    pub active: Option<bool>,
    /// Assets of these members only; an empty list matches none.
    pub member_ids: Option<Vec<i64>>,
}

/// The last price looked up for a holding, per unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Price {
    pub price: Paise,
    pub fetched_at: Timestamp,
    pub source: Option<String>,
    /// Looked up long ago, or the lookup failed and an old price stands in.
    pub is_stale: bool,
}

/// The terms of a fixed or recurring deposit, one per holding.
#[derive(Clone, Debug, PartialEq)]
pub struct Deposit {
    pub asset_id: i64,
    pub bank: String,
    pub fd_type: DepositType,
    pub principal: Paise,
    pub interest_rate_pct: f64,
    pub compounding: Compounding,
    pub start_date: Date,
    pub maturity_date: Date,
    pub maturity_amount: Option<Paise>,
    pub is_matured: bool,
    pub tds_applicable: bool,
    pub notes: Option<String>,
}

/// A holding's value on a day, typed in or from a statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Valuation {
    pub id: i64,
    pub asset_id: i64,
    pub date: Date,
    pub value: Paise,
    /// `manual` when typed in.
    pub source: String,
    pub notes: Option<String>,
}

/// A fund's closing position on a consolidated account statement.
#[derive(Clone, Debug, PartialEq)]
pub struct CasSnapshot {
    pub id: i64,
    pub asset_id: i64,
    /// The NAV date.
    pub date: Date,
    pub closing_units: f64,
    /// Per unit.
    pub nav_price: Paise,
    pub market_value: Paise,
    pub total_cost: Paise,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    pub id: i64,
    pub name: String,
    pub target_amount: Paise,
    pub target_date: Date,
    pub assumed_return_pct: f64,
    pub monthly_contribution: Paise,
    pub notes: Option<String>,
}

/// The share of a holding set aside for a goal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoalAllocation {
    pub id: i64,
    pub goal_id: i64,
    pub asset_id: i64,
    pub allocation_pct: i64,
}

/// The household's or one member's total on a day, for the net worth chart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortfolioSnapshot {
    pub id: i64,
    /// `None` for the whole household.
    pub member_id: Option<i64>,
    pub date: Date,
    pub total_value: Paise,
    pub breakdown_json: String,
}

/// The total of every snapshot of a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotTotal {
    pub date: Date,
    pub total_value: Paise,
}

string_enum! {
    /// What a family information card holds.
    pub enum FamilyCategory {
        Bank = "BANK",
        MfFolio = "MF_FOLIO",
        Identity = "IDENTITY",
        Insurance = "INSURANCE",
        Account = "ACCOUNT",
        Employer = "EMPLOYER",
        Card = "CARD",
        Loan = "LOAN",
        Property = "PROPERTY",
        Vehicle = "VEHICLE",
        Utility = "UTILITY",
        Contact = "CONTACT",
        Document = "DOCUMENT",
        Link = "LINK",
        Other = "OTHER",
    }
}

/// A family information card: an account, document or contact, as named fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FamilyInfo {
    pub id: i64,
    pub member_id: Option<i64>,
    pub category: FamilyCategory,
    pub label: String,
    /// A JSON object of field names and values, as the screen saved it.
    pub fields_json: Option<String>,
    pub notes: Option<String>,
}

/// A member's financial year: the total income typed in, and the rough income by kind.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaxYear {
    pub member_id: i64,
    pub fy_label: String,
    /// `None` when no total was typed.
    pub total_income_inr: Option<f64>,
    /// Paise by kind (`SALARY`, `RENT`, `OTHER`, `UNSPLIT`), in the order typed.
    pub income: IndexMap<String, i64>,
}

/// Tax paid: TDS, TCS, advance or self-assessment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaxPayment {
    pub id: i64,
    pub member_id: i64,
    pub fy_label: String,
    pub kind: String,
    pub description: Option<String>,
    pub paid_on: Option<Date>,
    /// The challan number.
    pub reference: Option<String>,
    pub amount: Paise,
}

string_enum! {
    /// A capital loss carried forward: short or long term.
    pub enum LossType {
        Stcl = "STCL",
        Ltcl = "LTCL",
    }
}

/// A year's capital loss, carried forward until it is used up or expires.
#[derive(Clone, Debug, PartialEq)]
pub struct LossCarryforward {
    pub id: i64,
    pub member_id: i64,
    pub fy_label: String,
    pub loss_type: LossType,
    pub amount_inr: f64,
    pub remaining_inr: f64,
    pub expires_fy_label: String,
    /// As printed on the return that carried it, `YYYY-MM-DD`.
    pub date_of_filing: Option<String>,
    pub updated_at: Timestamp,
}

/// An income tax return of a member for an assessment year, or a revision of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItrReturn {
    pub id: i64,
    pub member_id: i64,
    pub fy_label: String,
    pub ay_label: String,
    /// 0 for the first return.
    pub revision: i64,
    pub form_type: String,
    /// `draft`, `generated` or `filed`.
    pub status: String,
    pub input_json: Option<String>,
    pub draft_json: Option<String>,
    pub output_json: Option<String>,
    pub schema_version: Option<String>,
    pub generated_at: Option<Timestamp>,
    pub updated_at: Timestamp,
}

/// One row an import wrote, before and after, so that the import can be undone.
#[derive(Clone, Debug, PartialEq)]
pub struct RowChange {
    pub table_name: String,
    pub row_id: i64,
    pub asset_id: i64,
    /// `None` when the import made the row.
    pub before: Option<Map<String, Value>>,
    /// `None` when the import removed the row.
    pub after: Option<Map<String, Value>>,
}

/// What an import was and what it did, before its changes are known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewImportBatch {
    pub source: String,
    pub filename: Option<String>,
    pub member_id: Option<i64>,
    pub period_start: Option<Date>,
    pub period_end: Option<Date>,
    pub inserted: i64,
    pub skipped: i64,
    pub pruned: i64,
}

/// A saved import.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportBatch {
    pub id: i64,
    pub batch: NewImportBatch,
    /// How many rows it changed.
    pub change_count: i64,
    /// The rows themselves; left empty in lists of imports.
    pub changes: Vec<RowChange>,
    pub undone_at: Option<Timestamp>,
}

/// A file of an email the inbox read, and what became of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxFile {
    pub id: i64,
    pub message_key: String,
    /// SHA-256 of the file as sent.
    pub digest: String,
    pub filename: String,
    pub sender: String,
    pub subject: String,
    pub received_at: Option<Timestamp>,
    pub kind: Option<String>,
    pub member_id: Option<i64>,
    /// `waiting`, `saved`, `matched`, `dismissed` or `duplicate`.
    pub status: String,
    pub reasons: Vec<String>,
    pub added: i64,
    pub matched: i64,
    pub batch_id: Option<i64>,
    pub updated_at: Timestamp,
}

/// The targets of the asset allocation, in percent by class, and how far off is worth
/// mentioning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationPlan {
    /// `EQUITY`, `DEBT` and `GOLD`, each only when set.
    pub targets: IndexMap<String, i64>,
    pub band_pts: i64,
}

impl Default for AllocationPlan {
    fn default() -> AllocationPlan {
        AllocationPlan {
            targets: IndexMap::new(),
            band_pts: 5,
        }
    }
}

/// A finished run of a scheduled job. Times are the computer's local clock, as the
/// scheduler reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobRun {
    pub started_at: DateTime,
    pub finished_at: DateTime,
    pub ok: bool,
    pub detail: Option<String>,
}
