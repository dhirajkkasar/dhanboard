//! Bundled data: tax rates per financial year, the official ITR schemas, SBI TT Buy rates
//! and the AMFI mutual fund scheme list, with the lookups built on them.
//!
//! Everything here is compiled into the binary, read once on first use and checked by tests,
//! so a typo in a rules file fails the build's tests instead of a tax computation. No I/O.

mod error;
mod fx;
mod itr_schema;
mod rates;
mod schemes;
mod serde_util;
mod tax;

pub use error::RulesError;
pub use fx::{FxRates, Month};
pub use itr_schema::{ItrSchema, itr_schema};
pub use rates::bundled_rates;
pub use schemes::{Scheme, SchemeList, classify_mf, fund_tax_class};
pub use tax::{
    CapitalGainsRule, ChapterViaLimits, Holding, IncomeTax, ItrRates, NpsPctOfPay, Rebate87a,
    Regime, RegimeRules, SharedCap, Slab, SurchargeBand, TaxClass, TaxRules, TaxYearRules,
};
