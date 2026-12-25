//! Core types for Dhanboard: assets, transactions, members, money in paise, PAN and
//! financial years.
//!
//! This crate has no I/O and no clock. Everything else in the workspace builds on it.

mod asset;
mod deposit;
mod error;
mod id;
mod macros;
mod member;
mod money;
pub mod statements;
mod txn;
mod year;

pub use asset::{Asset, AssetClass, AssetType};
pub use deposit::{Compounding, DepositType, Instrument, InterestRate};
#[doc(hidden)]
pub use error::echo as __echo;
pub use error::{DomainError, echo};
pub use id::{py_float_str, py_max, py_min, py_round, py_sum, sha256_hex, stable_hash};
pub use member::{Member, Pan};
pub use money::{Inr, Paise};
pub use txn::{Txn, TxnType};
pub use year::{Ay, FIRST_YEAR, Fy, LAST_YEAR, check_date, india, py_date_fromisoformat};
