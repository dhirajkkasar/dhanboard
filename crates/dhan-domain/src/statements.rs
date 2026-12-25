//! What the tax department's own statements say: Form 26AS (tax deducted and collected),
//! the AIS (income reported by others) and a tax challan's receipt. The importers read them
//! from the PDFs; the ITR puts them on the return. Ported from the dataclasses of
//! `app/engine/tax_statement_parser.py`.

/// One deductor's or collector's credit under one section.
#[derive(Clone, Default, PartialEq)]
pub struct TaxCredit {
    pub name: String,
    pub tan: String,
    pub section: String,
    pub gross: f64,
    /// Booked against the PAN, so claimable.
    pub tax: f64,
    /// Deducted, but not booked against the PAN yet.
    pub unconfirmed: f64,
}

/// Form 26AS for one PAN and year. (Its PAN is only checked against the member's.)
#[derive(Clone, PartialEq, Default)]
pub struct Form26As {
    pub pan: String,
    pub fy_label: String,
    pub tds: Vec<TaxCredit>,
    pub tcs: Vec<TaxCredit>,
    pub warnings: Vec<String>,
}

/// A tax challan's receipt: advance or self-assessment tax paid.
#[derive(Clone, PartialEq, Default)]
pub struct ChallanReceipt {
    pub pan: String,
    pub fy_label: String,
    pub bsr_code: String,
    pub date: String,
    pub serial: String,
    pub amount: f64,
}

/// The Annual Information Statement's income totals.
#[derive(Clone, PartialEq, Default)]
pub struct AnnualInformation {
    pub pan: String,
    pub fy_label: String,
    pub savings_interest: f64,
    pub deposit_interest: f64,
    pub other_interest: f64,
    pub refund_interest: f64,
    pub dividends: f64,
    /// Shares and fund units sold.
    pub sales: f64,
    /// Kind of income to payer to amount, in the statement's order.
    pub payers: Vec<(String, Vec<(String, f64)>)>,
    pub warnings: Vec<String>,
}

/// Debug output leaves out the PAN, names and warnings, which are text read from a PDF and
/// can quote a payer's PAN.
macro_rules! debug_without_pan {
    ($($name:ident { $($field:ident),* })*) => {$(
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name))$(.field(stringify!($field), &self.$field))*.finish_non_exhaustive()
            }
        }
    )*};
}

debug_without_pan! {
    TaxCredit { section, gross, tax, unconfirmed }
    Form26As { fy_label, tds, tcs }
    ChallanReceipt { fy_label, bsr_code, date, amount }
    AnnualInformation { fy_label, savings_interest, deposit_interest, other_interest, refund_interest, dividends, sales }
}
