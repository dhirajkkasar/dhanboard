//! Tax: a year's realised gains per holding, other income, the estimate with losses set off
//! and carried, unrealised gains, and harvesting. Ported from `app/services/tax_service.py`
//! and `app/services/tax`.

pub mod gains;
pub mod other_income;
mod service;
pub mod summary;

pub use service::{IncomeUpdate, NewPayment, TaxService};
