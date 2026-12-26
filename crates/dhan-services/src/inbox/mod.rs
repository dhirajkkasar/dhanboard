//! The statements mailbox: its settings, what waits in it, and the check that imports it.

pub mod check;
pub mod expected;
pub mod service;

pub use check::{CheckResponse, CheckedFile, Imports, StatementCheckService};
pub use expected::{MONTHLY, Missing, missing_statements, one_month_after};
pub use service::{
    ConnectionTest, IdentifiedFile, IdentifiedMessage, InboxService, InboxSettings, OpenedFile,
    OpenedMessage, SettingsUpdate,
};
