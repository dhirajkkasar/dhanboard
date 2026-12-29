//! Use cases: returns, tax, imports, inbox, ITR, goals, snapshots, schedule.

pub mod corp_actions;
pub mod epf;
mod error;
pub mod imports;
pub mod inbox;
pub mod itr;
pub mod market;
pub mod pytime;
pub mod records;
pub mod returns;
pub mod scheduler;
pub mod setup;
pub mod tax;

pub use error::{ServiceError, ServiceResult};
