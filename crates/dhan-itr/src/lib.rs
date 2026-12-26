//! Pure ITR preparation: form selection, schedules, tax computation, ITR-1 and ITR-2 builders.
//! Ported from `app/engine/itr` of the Python app, which stays the reference: every figure
//! and message is the same.

/// Debug output names these fields only, so a PAN, Aadhaar, account or policy number,
/// address, phone or email never reaches a log or a panic message.
macro_rules! shown_in_debug {
    ($($name:ident { $($field:ident),* })*) => {$(
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name))$(.field(stringify!($field), &self.$field))*.finish_non_exhaustive()
            }
        }
    )*};
}

pub mod al;
pub mod cfl;
pub mod comparison;
pub mod deductions;
pub mod draft;
pub mod error;
pub mod estimate;
pub mod family;
pub mod filed;
pub mod filing;
pub mod foreign;
pub mod form16;
pub mod form_selector;
pub mod forms;
pub mod identity;
pub mod input;
pub mod labels;
pub mod periods;
pub mod prefill;
pub mod rounding;
pub mod s112a;
pub mod salary;
pub mod tax_compute;
pub mod taxes_paid;
mod text;
pub mod validation;

pub use estimate::{ADVANCE_TAX_FROM_INR, TaxEstimate, YearIncome, estimate_tax};
pub use form_selector::{FormSelection, FormSelectionInput, select_form};
pub use input::ReturnInput;
pub use rounding::rupees;
pub use salary::{SalaryParts, salary_parts};
pub use tax_compute::{
    IncomeBuckets, ItrTaxComputation, PerRegime, RegimeComparison, TaxOptions, compare_regimes,
    compute_return_tax, round_to_ten,
};
