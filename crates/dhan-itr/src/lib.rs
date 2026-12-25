//! Pure ITR preparation: form selection, schedules, tax computation, ITR-1 and ITR-2 builders.
//! Ported from `app/engine/itr` of the Python app, which stays the reference: every figure
//! and message is the same.

pub mod cfl;
pub mod deductions;
pub mod estimate;
pub mod filing;
pub mod form_selector;
pub mod identity;
pub mod input;
pub mod periods;
pub mod rounding;
pub mod s112a;
pub mod salary;
pub mod tax_compute;
pub mod taxes_paid;
mod text;

pub use estimate::{ADVANCE_TAX_FROM_INR, TaxEstimate, YearIncome, estimate_tax};
pub use form_selector::{FormSelection, FormSelectionInput, select_form};
pub use input::ReturnInput;
pub use rounding::rupees;
pub use salary::{SalaryParts, salary_parts};
pub use tax_compute::{
    IncomeBuckets, ItrTaxComputation, PerRegime, RegimeComparison, TaxOptions, compare_regimes,
    compute_return_tax, round_to_ten,
};
