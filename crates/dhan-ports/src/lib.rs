//! Traits for everything outside the core: the database behind [`Store`], and the clock.
//!
//! Services are written against these traits; `dhan-store` implements them on SQLite, and
//! tests may implement them however suits.

mod error;
mod inbox;
mod login;
mod market;
mod offsite;
mod records;
mod repos;
mod store;

pub use error::{RepoError, RepoResult};
pub use inbox::{
    ADDRESS, APP_PASSWORD, CAMS_PASSWORD, LOGO, MailSender, Mailbox, MailboxError, Notifier,
    NullNotifier, RawHeader, SecretError, SecretStore, birth_date_key,
};
pub use login::{LoginStatus, StartAtLogin};
pub use market::{
    CorpActionFeed, CorpNotice, NoCorpActions, UsdRates, Web, WebRequest, WebResponse,
};
pub use offsite::{Offsite, OffsiteCopy, OffsiteError, OffsitePlace, OffsiteStatus};
pub use records::{
    AllocationPlan, AssetFilter, CasSnapshot, Deposit, FamilyCategory, FamilyInfo, Goal,
    GoalAllocation, ImportBatch, InboxFile, ItrReturn, JobRun, LossCarryforward, LossType,
    NewImportBatch, Portfolio, PortfolioSnapshot, Price, RowChange, SetupChoices, SnapshotTotal,
    Stored, TaxPayment, TaxYear, Valuation,
};
pub use repos::{
    Assets, CasSnapshots, Deposits, FamilyInfos, Goals, ImportBatches, Inbox, ItrReturns, Losses,
    Members, PortfolioReads, Repos, Settings, Snapshots, TaxPayments, TaxYears, Transactions,
    Valuations,
};
pub use store::{Backup, Clock, Store, TrialCopy};
