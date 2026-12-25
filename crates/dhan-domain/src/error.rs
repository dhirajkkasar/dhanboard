use thiserror::Error;

/// At most this many characters of a rejected input are repeated in an error message, so a
/// huge or sensitive value is not echoed back whole.
const ECHO_LIMIT: usize = 32;

/// The start of a bad input, for an error message: at most 32 characters.
pub fn echo(input: &str) -> String {
    let mut out: String = input.chars().take(ECHO_LIMIT).collect();
    if input.chars().count() > ECHO_LIMIT {
        out.push('…');
    }
    out
}

/// Errors from building or parsing core values.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DomainError {
    /// A stored name that is not one of the known values, e.g. an unknown asset type.
    #[error("unknown {kind} {value:?}")]
    UnknownName { kind: &'static str, value: String },
    /// A PAN that is not five letters, four digits and a letter.
    #[error("Invalid PAN format. Expected: ABCDE1234F")]
    InvalidPan,
    /// A year label that is not `YYYY-YY` (or `YYYY-YYYY`) with consecutive years.
    #[error("Invalid FY label {0:?}. Expected format: '2024-25'")]
    InvalidYearLabel(String),
    /// A year or date outside the years the app supports.
    #[error("year {0} is outside {first}..={last}", first = crate::year::FIRST_YEAR, last = crate::year::LAST_YEAR)]
    YearOutOfRange(i32),
    /// A rupee amount too large to hold in paise.
    #[error("amount {0} is out of range")]
    AmountOutOfRange(String),
}
