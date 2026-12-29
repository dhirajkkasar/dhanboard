//! One trait per group of tables. [`Repos`] is all of them, as a unit of work hands them out.
//!
//! Lists come in a fixed order, the one the Python app's repositories gave, since figures
//! depend on it (which lot is sold first, for one).

use std::collections::BTreeMap;

use dhan_domain::{Asset, Instrument, InterestRate, Member, Txn};
use jiff::Timestamp;
use jiff::civil::Date;

use crate::error::RepoResult;
use crate::records::{
    AllocationPlan, AssetFilter, CasSnapshot, Deposit, FamilyCategory, FamilyInfo, Goal,
    GoalAllocation, ImportBatch, InboxFile, ItrReturn, JobRun, LossCarryforward, LossType,
    NewImportBatch, Portfolio, PortfolioSnapshot, Price, RowChange, SetupChoices, SnapshotTotal,
    Stored, TaxPayment, TaxYear, Valuation,
};

pub trait Members {
    fn create_member(&mut self, member: &Member) -> RepoResult<Stored<Member>>;
    fn member(&mut self, id: i64) -> RepoResult<Option<Stored<Member>>>;
    fn member_by_pan(&mut self, pan: &str) -> RepoResult<Option<Stored<Member>>>;
    /// The member figures default to.
    fn default_member(&mut self) -> RepoResult<Option<Stored<Member>>>;
    /// By ID.
    fn members(&mut self) -> RepoResult<Vec<Stored<Member>>>;
    fn update_member(&mut self, member: &Member) -> RepoResult<()>;
    /// Each member's email addresses, in the order added; members with none are left out.
    fn addresses(&mut self) -> RepoResult<BTreeMap<i64, Vec<String>>>;
    /// Sets the whole list of addresses of each member given.
    fn replace_addresses(&mut self, addresses: &BTreeMap<i64, Vec<String>>) -> RepoResult<()>;
}

pub trait Assets {
    fn create_asset(&mut self, asset: &Asset) -> RepoResult<Stored<Asset>>;
    fn asset(&mut self, id: i64) -> RepoResult<Option<Stored<Asset>>>;
    /// The first asset with this identifier, by ID.
    fn asset_by_identifier(&mut self, identifier: &str) -> RepoResult<Option<Stored<Asset>>>;
    /// By ID.
    fn assets(&mut self, filter: &AssetFilter) -> RepoResult<Vec<Stored<Asset>>>;
    /// Saves every field; a holding that ended is marked inactive, not deleted.
    fn update_asset(&mut self, asset: &Asset) -> RepoResult<()>;
    /// Deletes it with all that belongs to it: only for one typed in by mistake.
    fn delete_asset(&mut self, id: i64) -> RepoResult<()>;
    /// Active fixed and recurring deposits due on or before `today` and not yet marked
    /// matured.
    fn unmatured_past_maturity(&mut self, today: Date) -> RepoResult<Vec<Stored<Asset>>>;
    fn price(&mut self, asset_id: i64) -> RepoResult<Option<Price>>;
    fn set_price(&mut self, asset_id: i64, price: &Price) -> RepoResult<()>;
}

pub trait Transactions {
    fn create_txn(&mut self, txn: &Txn) -> RepoResult<Stored<Txn>>;
    fn txn(&mut self, id: i64) -> RepoResult<Option<Stored<Txn>>>;
    fn txn_by_txn_id(&mut self, txn_id: &str) -> RepoResult<Option<Stored<Txn>>>;
    /// Newest first; on one day, the last saved first.
    fn txns_of_asset(&mut self, asset_id: i64) -> RepoResult<Vec<Stored<Txn>>>;
    /// A page of [`Transactions::txns_of_asset`], counted from 1.
    fn txns_page(
        &mut self,
        asset_id: i64,
        page: u32,
        page_size: u32,
    ) -> RepoResult<Vec<Stored<Txn>>>;
    fn count_txns(&mut self, asset_id: i64) -> RepoResult<i64>;
    /// Every transaction, newest first.
    fn all_txns(&mut self) -> RepoResult<Vec<Stored<Txn>>>;
    fn update_txn(&mut self, txn: &Txn) -> RepoResult<()>;
    fn delete_txn(&mut self, id: i64) -> RepoResult<()>;
}

pub trait Valuations {
    fn create_valuation(&mut self, valuation: &Valuation) -> RepoResult<Stored<Valuation>>;
    fn valuation(&mut self, id: i64) -> RepoResult<Option<Stored<Valuation>>>;
    /// Newest first; on one day, the first saved first.
    fn valuations_of_asset(&mut self, asset_id: i64) -> RepoResult<Vec<Stored<Valuation>>>;
    fn delete_valuation(&mut self, id: i64) -> RepoResult<()>;
}

pub trait Deposits {
    fn create_deposit(&mut self, deposit: &Deposit) -> RepoResult<Stored<Deposit>>;
    fn deposit(&mut self, asset_id: i64) -> RepoResult<Option<Stored<Deposit>>>;
    fn update_deposit(&mut self, deposit: &Deposit) -> RepoResult<()>;
}

pub trait CasSnapshots {
    fn create_cas_snapshot(&mut self, snapshot: &CasSnapshot) -> RepoResult<Stored<CasSnapshot>>;
    /// The holding's latest, or its latest dated before `before`.
    fn latest_cas_snapshot(
        &mut self,
        asset_id: i64,
        before: Option<Date>,
    ) -> RepoResult<Option<Stored<CasSnapshot>>>;
}

pub trait Goals {
    fn create_goal(&mut self, goal: &Goal) -> RepoResult<Stored<Goal>>;
    fn goal(&mut self, id: i64) -> RepoResult<Option<Stored<Goal>>>;
    /// By ID.
    fn goals(&mut self) -> RepoResult<Vec<Stored<Goal>>>;
    fn update_goal(&mut self, goal: &Goal) -> RepoResult<()>;
    /// Deletes the goal with its shares.
    fn delete_goal(&mut self, id: i64) -> RepoResult<()>;
    fn create_allocation(&mut self, allocation: &GoalAllocation) -> RepoResult<GoalAllocation>;
    fn allocation(&mut self, id: i64) -> RepoResult<Option<GoalAllocation>>;
    fn allocation_of(&mut self, goal_id: i64, asset_id: i64) -> RepoResult<Option<GoalAllocation>>;
    /// By ID.
    fn allocations_of_goal(&mut self, goal_id: i64) -> RepoResult<Vec<GoalAllocation>>;
    /// By ID.
    fn allocations_of_asset(&mut self, asset_id: i64) -> RepoResult<Vec<GoalAllocation>>;
    fn update_allocation(&mut self, id: i64, allocation_pct: i64) -> RepoResult<()>;
    fn delete_allocation(&mut self, id: i64) -> RepoResult<()>;
}

pub trait Snapshots {
    /// Saves the total of a day, replacing that day's for the same member (or household).
    fn upsert_snapshot(
        &mut self,
        snapshot: &PortfolioSnapshot,
    ) -> RepoResult<Stored<PortfolioSnapshot>>;
    /// Oldest first, within the days given; `member_ids` as in [`AssetFilter`].
    fn snapshots(
        &mut self,
        from: Option<Date>,
        to: Option<Date>,
        member_ids: Option<&[i64]>,
    ) -> RepoResult<Vec<Stored<PortfolioSnapshot>>>;
    /// The sum of the snapshots of each day, oldest first.
    fn snapshot_totals(
        &mut self,
        from: Option<Date>,
        to: Option<Date>,
        member_ids: Option<&[i64]>,
    ) -> RepoResult<Vec<SnapshotTotal>>;
    /// The first snapshot of a day, by ID.
    fn snapshot_on(&mut self, date: Date) -> RepoResult<Option<Stored<PortfolioSnapshot>>>;
}

pub trait FamilyInfos {
    fn create_family_info(&mut self, info: &FamilyInfo) -> RepoResult<Stored<FamilyInfo>>;
    fn family_info(&mut self, id: i64) -> RepoResult<Option<Stored<FamilyInfo>>>;
    /// By ID.
    fn family_infos(
        &mut self,
        category: Option<FamilyCategory>,
        member_ids: Option<&[i64]>,
    ) -> RepoResult<Vec<Stored<FamilyInfo>>>;
    fn update_family_info(&mut self, info: &FamilyInfo) -> RepoResult<()>;
    fn delete_family_info(&mut self, id: i64) -> RepoResult<()>;
}

pub trait TaxYears {
    fn tax_year(&mut self, member_id: i64, fy_label: &str) -> RepoResult<Option<TaxYear>>;
    /// The member's years, oldest first.
    fn tax_years(&mut self, member_id: i64) -> RepoResult<Vec<TaxYear>>;
    /// Sets or, with `None`, removes the total income typed for the year.
    fn set_total_income(
        &mut self,
        member_id: i64,
        fy_label: &str,
        total_income_inr: Option<f64>,
    ) -> RepoResult<()>;
    /// Replaces the year's income by kind, in paise; an empty list clears it.
    fn replace_income(
        &mut self,
        member_id: i64,
        fy_label: &str,
        income: &[(String, i64)],
    ) -> RepoResult<()>;
}

pub trait TaxPayments {
    /// Undated ones (TDS through the year) first, then by date; on one date, by ID.
    fn tax_payments(
        &mut self,
        member_id: i64,
        fy_label: &str,
    ) -> RepoResult<Vec<Stored<TaxPayment>>>;
    fn tax_payment(&mut self, id: i64) -> RepoResult<Option<Stored<TaxPayment>>>;
    fn create_tax_payment(&mut self, payment: &TaxPayment) -> RepoResult<Stored<TaxPayment>>;
    fn delete_tax_payment(&mut self, id: i64) -> RepoResult<()>;
}

pub trait Losses {
    fn loss(
        &mut self,
        member_id: i64,
        fy_label: &str,
        loss_type: LossType,
    ) -> RepoResult<Option<Stored<LossCarryforward>>>;
    /// By year.
    fn losses(&mut self, member_id: i64) -> RepoResult<Vec<Stored<LossCarryforward>>>;
    /// Sets the year's loss, all of it remaining; twice with the same figures leaves one
    /// row with them. The filing date is kept when `None` is given.
    fn set_loss(
        &mut self,
        member_id: i64,
        fy_label: &str,
        loss_type: LossType,
        amount_inr: f64,
        expires_fy_label: &str,
        date_of_filing: Option<&str>,
    ) -> RepoResult<Stored<LossCarryforward>>;
    /// Adds to the year's loss and to what remains of it.
    fn add_loss(
        &mut self,
        member_id: i64,
        fy_label: &str,
        loss_type: LossType,
        amount_inr: f64,
        expires_fy_label: &str,
    ) -> RepoResult<Stored<LossCarryforward>>;
    fn delete_loss(
        &mut self,
        member_id: i64,
        fy_label: &str,
        loss_type: LossType,
    ) -> RepoResult<()>;
}

pub trait ItrReturns {
    fn itr_return(&mut self, id: i64) -> RepoResult<Option<Stored<ItrReturn>>>;
    /// The year's latest return: a revision when there is one.
    fn latest_itr_return(
        &mut self,
        member_id: i64,
        ay_label: &str,
    ) -> RepoResult<Option<Stored<ItrReturn>>>;
    /// By year, then revision.
    fn itr_returns(&mut self, member_id: i64) -> RepoResult<Vec<Stored<ItrReturn>>>;
    /// The year's latest return, or a new draft of an ITR-2.
    fn itr_return_or_new(
        &mut self,
        member_id: i64,
        fy_label: &str,
        ay_label: &str,
    ) -> RepoResult<Stored<ItrReturn>>;
    /// A new draft beside `first`, numbered after it.
    fn add_revision(&mut self, first: &ItrReturn) -> RepoResult<Stored<ItrReturn>>;
    /// Saves what was typed; a file made earlier no longer matches, so it is a draft again.
    fn save_itr_input(&mut self, id: i64, input_json: &str) -> RepoResult<Stored<ItrReturn>>;
    /// Saves the draft, a draft again if it changed.
    fn save_itr_draft(
        &mut self,
        id: i64,
        draft_json: &str,
        form_type: Option<&str>,
    ) -> RepoResult<Stored<ItrReturn>>;
    /// Stores an officially filed return; from then on it is read-only.
    fn save_itr_filed(
        &mut self,
        id: i64,
        input_json: &str,
        output_json: &str,
        form_type: &str,
    ) -> RepoResult<Stored<ItrReturn>>;
    /// Saves the generated file.
    fn save_itr_output(
        &mut self,
        id: i64,
        output_json: &str,
        schema_version: Option<&str>,
    ) -> RepoResult<Stored<ItrReturn>>;
    /// The latest financial year with a filed return imported: losses up to it are settled.
    fn filed_through(&mut self, member_id: i64) -> RepoResult<Option<String>>;
}

pub trait ImportBatches {
    /// Starts recording what is written to holdings (assets, their transactions, valuations,
    /// deposit terms and statement snapshots), whichever repository writes it.
    fn start_tracking(&mut self) -> RepoResult<()>;
    /// Stops recording, and gives each row changed since [`ImportBatches::start_tracking`]
    /// as it was then and as it is now. Rows changed and changed back are left out.
    fn take_changes(&mut self) -> RepoResult<Vec<RowChange>>;
    fn create_batch(
        &mut self,
        batch: &NewImportBatch,
        changes: &[RowChange],
    ) -> RepoResult<Stored<ImportBatch>>;
    fn batch(&mut self, id: i64) -> RepoResult<Option<Stored<ImportBatch>>>;
    /// Newest first, without their changes.
    fn batches(&mut self, member_ids: Option<&[i64]>) -> RepoResult<Vec<Stored<ImportBatch>>>;
    fn last_saved_at(&mut self) -> RepoResult<Option<Timestamp>>;
    /// Imports after this one, not undone, that changed any of the same holdings.
    fn later_on_same_assets(&mut self, batch: &ImportBatch) -> RepoResult<Vec<i64>>;
    /// The last day this source has confirmed for a holding, by imports not undone.
    fn latest_period_end(&mut self, asset_id: i64, source: &str) -> RepoResult<Option<Date>>;
    /// True if a row is no longer as the import left it, or a holding it made is in use.
    fn changed_since(&mut self, batch: &ImportBatch) -> RepoResult<bool>;
    /// Puts every row back as it was before the import. Call
    /// [`ImportBatches::changed_since`] first.
    fn undo_batch(&mut self, batch: &ImportBatch) -> RepoResult<()>;
}

pub trait Inbox {
    fn inbox_file(&mut self, id: i64) -> RepoResult<Option<Stored<InboxFile>>>;
    /// By ID.
    fn inbox_files(&mut self, status: Option<&str>) -> RepoResult<Vec<Stored<InboxFile>>>;
    /// One row per file of an email: a later check updates it (the ID and key are kept).
    fn save_inbox_file(&mut self, file: &InboxFile) -> RepoResult<Stored<InboxFile>>;
    /// The keys of every email read.
    fn message_keys(&mut self) -> RepoResult<Vec<String>>;
    /// Forgets that an email was read, so that the next check reads it again.
    fn forget_message(&mut self, key: &str) -> RepoResult<()>;
    /// Marks an email read, once.
    fn add_message(&mut self, key: &str, status: &str, reason: Option<&str>) -> RepoResult<()>;
}

pub trait Settings {
    fn allocation_plan(&mut self) -> RepoResult<AllocationPlan>;
    fn save_allocation_plan(&mut self, plan: &AllocationPlan) -> RepoResult<()>;
    fn setup_choices(&mut self) -> RepoResult<SetupChoices>;
    fn save_setup_choices(&mut self, choices: &SetupChoices) -> RepoResult<()>;
    /// The key of the place chosen for backups, if one was.
    fn backup_place(&mut self) -> RepoResult<Option<String>>;
    fn save_backup_place(&mut self, key: &str) -> RepoResult<()>;
    /// The job's last finished run, or its last successful one.
    fn last_job_run(&mut self, job: &str, ok_only: bool) -> RepoResult<Option<JobRun>>;
    fn record_job_run(&mut self, job: &str, run: &JobRun) -> RepoResult<()>;
    /// (member, kind) of the statement reminders still put off on that day.
    fn reminders_hidden_on(&mut self, day: Date) -> RepoResult<Vec<(i64, String)>>;
    fn hide_reminder(&mut self, member_id: i64, kind: &str, until: Date) -> RepoResult<()>;
    /// The rates copied from the Python app's database, latest first; `None` when there are
    /// none, and the bundled rates apply.
    fn stored_interest_rates(
        &mut self,
        instrument: Instrument,
    ) -> RepoResult<Option<Vec<InterestRate>>>;
}

pub trait PortfolioReads {
    /// Every holding and what hangs off it, in a fixed number of queries however many
    /// there are. A household's data is small: one member's figures filter it in memory.
    fn portfolio(&mut self) -> RepoResult<Portfolio>;
}

/// Every repository: what a unit of work hands out.
pub trait Repos:
    Members
    + Assets
    + Transactions
    + Valuations
    + Deposits
    + CasSnapshots
    + Goals
    + Snapshots
    + FamilyInfos
    + TaxYears
    + TaxPayments
    + Losses
    + ItrReturns
    + ImportBatches
    + Inbox
    + Settings
    + PortfolioReads
{
}

impl<T> Repos for T where
    T: Members
        + Assets
        + Transactions
        + Valuations
        + Deposits
        + CasSnapshots
        + Goals
        + Snapshots
        + FamilyInfos
        + TaxYears
        + TaxPayments
        + Losses
        + ItrReturns
        + ImportBatches
        + Inbox
        + Settings
        + PortfolioReads
{
}
