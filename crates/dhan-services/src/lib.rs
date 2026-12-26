//! Use cases: returns, tax, imports, inbox, ITR, goals, snapshots, schedule.

mod error;
pub mod records;
pub mod returns;
pub mod tax;

pub use error::{ServiceError, ServiceResult};
