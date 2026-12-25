//! Deposits (fixed and recurring) and the interest rates of PPF and EPF.

use jiff::civil::Date;

use crate::string_enum;

string_enum! {
    /// A lump-sum fixed deposit, or a recurring deposit paid monthly.
    pub enum DepositType {
        Fd = "FD",
        Rd = "RD",
    }
}

string_enum! {
    /// How often a fixed deposit's interest is added to it; `SIMPLE` never.
    pub enum Compounding {
        Monthly = "MONTHLY",
        Quarterly = "QUARTERLY",
        HalfYearly = "HALF_YEARLY",
        Yearly = "YEARLY",
        Simple = "SIMPLE",
    }
}

impl Compounding {
    /// Times a year interest is compounded (1 for simple interest, which does not use it).
    pub const fn per_year(self) -> u32 {
        match self {
            Compounding::Monthly => 12,
            Compounding::Quarterly => 4,
            Compounding::HalfYearly => 2,
            Compounding::Yearly | Compounding::Simple => 1,
        }
    }
}

string_enum! {
    /// Small-savings schemes whose rate the government sets.
    pub enum Instrument {
        Ppf = "PPF",
        Epf = "EPF",
    }
}

/// A rate in force from `effective_from` to `effective_to` (open-ended when `None`).
#[derive(Clone, Debug, PartialEq)]
pub struct InterestRate {
    pub instrument: Instrument,
    pub rate_pct: f64,
    pub effective_from: Date,
    pub effective_to: Option<Date>,
    /// The financial year the rate was announced for, as shown (`2024-25`).
    pub fy_label: String,
}
