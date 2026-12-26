//! Use cases: returns, tax, imports, inbox, ITR, goals, snapshots, schedule.

pub mod corp_actions;
mod error;
pub mod imports;
pub mod inbox;
pub mod market;
pub mod records;
pub mod returns;
pub mod scheduler;
pub mod tax;

pub use error::{ServiceError, ServiceResult};
