//! Whole rupees, as the schedules and the department's utility state them.

use dhan_domain::Paise;
use dhan_engine::whole_rupees;

/// The largest amount a return may state, in rupees, either way. `ReturnInput::problems`
/// refuses larger ones; below it, sums of whole rupees cannot overflow.
pub const AMOUNT_LIMIT: f64 = 1e15;

/// The nearest rupee, halves away from zero: Python's `rupees(x)`, which rounds the shortest
/// decimal form of `x`. A figure that is not a finite number counts as 0 (Python raises), and
/// one beyond [`AMOUNT_LIMIT`] is held at it, so no sum can overflow; the API refuses both
/// before they get here.
#[allow(clippy::cast_possible_truncation)] // whole, and within ±1e15
pub fn rupees(x: f64) -> i64 {
    if x.is_finite() {
        whole_rupees(x.clamp(-AMOUNT_LIMIT, AMOUNT_LIMIT)) as i64
    } else {
        0
    }
}

/// Python's `round(x)` for a float: the nearest whole number, ties to even. A figure that is
/// not finite counts as 0, and one beyond [`AMOUNT_LIMIT`] is held at it.
#[allow(clippy::cast_possible_truncation)] // whole and within ±1e15
pub(crate) fn round_half_even(x: f64) -> i64 {
    if x.is_finite() {
        dhan_domain::py_round(x.clamp(-AMOUNT_LIMIT, AMOUNT_LIMIT), 0) as i64
    } else {
        0
    }
}

/// A rules-file amount in whole rupees.
pub fn rule_rupees(p: Paise) -> i64 {
    rupees(p.to_rupees_f64())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_go_up_from_the_shortest_decimal() {
        assert_eq!(rupees(2.5), 3);
        assert_eq!(rupees(-2.5), -3);
        assert_eq!(rupees(1.005), 1);
        assert_eq!(rupees(0.0), 0);
        assert_eq!(rupees(f64::NAN), 0);
        assert_eq!(rupees(1e30), 1_000_000_000_000_000);
        assert_eq!(rupees(-1e19), -1_000_000_000_000_000);
    }
}
