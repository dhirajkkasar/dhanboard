use dhan_domain::{AssetType, Ay, Fy};
use thiserror::Error;

/// Errors from the bundled rules and the lookups on them.
#[derive(Debug, Error, PartialEq)]
pub enum RulesError {
    #[error("No tax rate config for FY {0}")]
    NoRulesForYear(Fy),
    #[error("No {asset_type} tax rules for FY {fy}")]
    NoRuleFor { fy: Fy, asset_type: AssetType },
    #[error("No income tax rules for FY {0}")]
    NoIncomeTaxRules(Fy),
    /// A rules file that does not read: a bug in bundled data, or a bad user file.
    #[error("{file}: {reason}")]
    Invalid { file: String, reason: String },
    #[error("No bundled {form} schema for AY {ay}")]
    MissingItrSchema { ay: Ay, form: String },
    #[error(
        "No TT Buy rates for {currency:?} in the rate table (sbi_ttbr.yaml): add the month(s) \
         from the SBI TT Buy card, or pass an explicit fx_rate"
    )]
    NoFxRates { currency: String },
    #[error(
        "No TT Buy rate for {currency:?} on or before {month} in the rate table (sbi_ttbr.yaml), \
         whose earliest entry is {earliest}: add it or pass an explicit fx_rate"
    )]
    MissingFxRate {
        currency: String,
        month: String,
        earliest: String,
    },
}

impl RulesError {
    /// The reason is cut to 120 characters: a parser's message can quote a whole bad value.
    pub(crate) fn invalid(file: &str, reason: &dyn std::fmt::Display) -> RulesError {
        let reason = reason.to_string();
        let mut cut: String = reason.chars().take(120).collect();
        if cut.len() < reason.len() {
            cut.push('…');
        }
        RulesError::Invalid {
            file: file.to_owned(),
            reason: cut,
        }
    }
}
