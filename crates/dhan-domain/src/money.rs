//! Money. Inside the app every amount is a whole number of paise (1 rupee = 100 paise),
//! signed: negative is money going out (a purchase), positive is money coming in. Decimal
//! rupees appear only at the API edge, as [`Inr`].

use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};

use crate::DomainError;

/// A signed amount in paise.
///
/// Amounts that come from outside (forms, statements, JSON) are limited to
/// ±[`Paise::MAX_ABS`] (₹10^13), far above any household figure. That keeps every sum of
/// realistic size inside `i64`, and release builds also stop on overflow
/// (`overflow-checks` in the workspace profile), so money never wraps silently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct Paise(pub i64);

impl Paise {
    pub const ZERO: Paise = Paise(0);
    /// The largest amount accepted from outside, in paise (₹10^13).
    pub const MAX_ABS: i64 = 1_000_000_000_000_000;

    /// An amount from outside, checked against [`Paise::MAX_ABS`].
    pub fn new(paise: i64) -> Result<Paise, DomainError> {
        if paise.checked_abs().is_some_and(|a| a <= Self::MAX_ABS) {
            Ok(Paise(paise))
        } else {
            Err(DomainError::AmountOutOfRange(paise.to_string()))
        }
    }

    /// Rupees typed as a float (a form field, a CSV cell, a JSON number), rounded to the
    /// nearest paisa the way Python's `round(amount * 100)` does: on the float product, ties
    /// to even. So `10.005` gives 1001 paise, as in Python.
    pub fn from_rupees_f64(rupees: f64) -> Result<Paise, DomainError> {
        let paise = (rupees * 100.0).round_ties_even();
        #[allow(clippy::cast_precision_loss)] // 10^15 is exact in f64
        let limit = Self::MAX_ABS as f64;
        // NaN and infinities fall outside the range too.
        if (-limit..=limit).contains(&paise) {
            #[allow(clippy::cast_possible_truncation)]
            Ok(Paise(paise as i64))
        } else {
            Err(DomainError::AmountOutOfRange(crate::error::echo(
                &rupees.to_string(),
            )))
        }
    }

    /// The amount in rupees as a float, as the Python app hands to its maths (`paise / 100`).
    #[allow(clippy::cast_precision_loss)]
    pub fn to_rupees_f64(self) -> f64 {
        self.0 as f64 / 100.0
    }

    /// The size of the amount. `i64::MIN`, which no checked amount can be, saturates.
    pub const fn abs(self) -> Paise {
        Paise(self.0.saturating_abs())
    }

    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }
}

impl<'de> Deserialize<'de> for Paise {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Paise::new(i64::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

impl Add for Paise {
    type Output = Paise;
    fn add(self, rhs: Paise) -> Paise {
        Paise(self.0 + rhs.0)
    }
}

impl AddAssign for Paise {
    fn add_assign(&mut self, rhs: Paise) {
        self.0 += rhs.0;
    }
}

impl Sub for Paise {
    type Output = Paise;
    fn sub(self, rhs: Paise) -> Paise {
        Paise(self.0 - rhs.0)
    }
}

impl SubAssign for Paise {
    fn sub_assign(&mut self, rhs: Paise) {
        self.0 -= rhs.0;
    }
}

impl Neg for Paise {
    type Output = Paise;
    fn neg(self) -> Paise {
        Paise(-self.0)
    }
}

impl Sum for Paise {
    fn sum<I: Iterator<Item = Paise>>(iter: I) -> Paise {
        Paise(iter.map(|p| p.0).sum())
    }
}

impl fmt::Display for Paise {
    /// Rupees with two decimals, e.g. `-1234.50`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", Inr::from(*self).0.round_dp(2))
    }
}

/// Decimal rupees, only at the API edge. Sent and read as a JSON number, like the Python API.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Inr(#[serde(with = "rust_decimal::serde::float")] pub Decimal);

impl From<Paise> for Inr {
    /// Exact: paise divided by 100.
    fn from(p: Paise) -> Inr {
        Inr(Decimal::new(p.0, 2))
    }
}

impl TryFrom<Inr> for Paise {
    type Error = DomainError;

    /// Rupees from the API, rounded the way the Python API rounds them: as a float, with
    /// [`Paise::from_rupees_f64`]. Rounding the exact decimal instead would turn `10.005`
    /// into 1000 paise where Python stores 1001.
    fn try_from(inr: Inr) -> Result<Paise, DomainError> {
        let too_big = || DomainError::AmountOutOfRange(crate::error::echo(&inr.0.to_string()));
        Paise::from_rupees_f64(inr.0.to_f64().ok_or_else(too_big)?).map_err(|_| too_big())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use rust_decimal_macros::dec;

    #[test]
    fn rupees_to_paise_like_python_round() {
        // Values checked against Python: round(10.005 * 100) == 1001 (the product is 1000.5000000000001),
        // round(0.125 * 100) == 12 and round(0.135 * 100) == 14 (ties to even).
        assert_eq!(Paise::from_rupees_f64(10.005).unwrap(), Paise(1001));
        assert_eq!(Paise::from_rupees_f64(0.125).unwrap(), Paise(12));
        assert_eq!(Paise::from_rupees_f64(0.135).unwrap(), Paise(14));
        assert_eq!(Paise::from_rupees_f64(-2.5).unwrap(), Paise(-250));
        assert_eq!(Paise::from_rupees_f64(1234.56).unwrap(), Paise(123_456));
    }

    #[test]
    fn matches_python_on_recorded_cases() {
        // (rupees, Python's round(rupees * 100)), generated with CPython 3.13.
        #[allow(clippy::unreadable_literal)]
        let cases: &[(f64, i64)] = &[
            (0.005, 0),
            (0.015, 2),
            (0.025, 2),
            (1.005, 100),
            (2.675, 268),
            (1.115, 112),
            (10.005, 1001),
            (123456.785, 12345678),
            (99999.995, 10000000),
            (-0.005, 0),
            (-1.125, -112),
            (0.285, 28),
            (10000000000.005, 1000000000000),
            (3.14158, 314),
            (0.30000000000000004, 30),
            (-352334.47, -35233447),
            (-210353.01, -21035301),
            (-855127.4267, -85512743),
            (-811739.9161, -81173992),
            (-884002.1505, -88400215),
            (-570603.64, -57060364),
            (-132708.63, -13270863),
            (-518673.9997, -51867400),
            (-150961.6217, -15096162),
            (-752396.08, -75239608),
            (261251.8315, 26125183),
            (895417.8849, 89541788),
            (171082.85, 17108285),
            (952510.21, 95251021),
            (113329.8, 11332980),
            (-420781.43, -42078143),
            (81371.7711, 8137177),
            (-383036.3518, -38303635),
            (-638547.2402, -63854724),
            (142408.78, 14240878),
            (-255204.9145, -25520491),
            (424221.5315, 42422153),
            (-880797.66, -88079766),
            (-7171.0098, -717101),
            (-144815.389, -14481539),
        ];
        for &(rupees, paise) in cases {
            assert_eq!(
                Paise::from_rupees_f64(rupees).unwrap(),
                Paise(paise),
                "{rupees}"
            );
        }
    }

    #[test]
    fn rejects_amounts_that_do_not_fit() {
        assert!(Paise::from_rupees_f64(f64::NAN).is_err());
        assert!(Paise::from_rupees_f64(f64::INFINITY).is_err());
        assert!(Paise::from_rupees_f64(1e18).is_err());
        assert!(Paise::from_rupees_f64(-9.223_372_036_854_776e16).is_err());
        assert!(Paise::from_rupees_f64(1e13).is_ok());
        assert!(Paise::from_rupees_f64(1.000_000_1e13).is_err());
        assert!(Paise::try_from(Inr(Decimal::from_i128_with_scale(10_i128.pow(28), 0))).is_err());
        assert!(Paise::new(i64::MIN).is_err());
        assert!(serde_json::from_str::<Paise>("9223372036854775807").is_err());
        assert!(serde_json::from_str::<Paise>("-150").is_ok());
        assert!(
            serde_json::from_str::<Inr>("1e28")
                .map(Paise::try_from)
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn inr_round_trip_is_exact() {
        assert_eq!(Inr::from(Paise(-123_456)).0, dec!(-1234.56));
        assert_eq!(
            Paise::try_from(Inr(dec!(1234.565))).unwrap(),
            Paise(123_456)
        );
        assert_eq!(
            Paise::try_from(Inr(dec!(1234.575))).unwrap(),
            Paise(123_458)
        );
        // API amounts round like Python's round(10.005 * 100) == 1001, not as exact decimals.
        assert_eq!(Paise::try_from(Inr(dec!(10.005))).unwrap(), Paise(1001));
    }

    #[test]
    fn inr_is_a_json_number() {
        assert_eq!(
            serde_json::to_string(&Inr::from(Paise(150))).unwrap(),
            "1.5"
        );
        assert_eq!(serde_json::from_str::<Inr>("12.25").unwrap().0, dec!(12.25));
    }

    #[test]
    fn arithmetic_and_display() {
        let total: Paise = [Paise(100), Paise(-250), Paise(5)].into_iter().sum();
        assert_eq!(total, Paise(-145));
        assert_eq!(total.to_string(), "-1.45");
        assert_eq!((-total).abs(), Paise(145));
        assert_eq!(Paise(123_456).to_rupees_f64(), 1234.56);
    }

    proptest! {
        #[test]
        fn paise_to_inr_and_back(p in -1_000_000_000_000_i64..1_000_000_000_000) {
            prop_assert_eq!(Paise::try_from(Inr::from(Paise(p))).unwrap(), Paise(p));
        }

        #[test]
        fn whole_paise_survive_the_float_path(p in -100_000_000_000_i64..100_000_000_000) {
            prop_assert_eq!(Paise::from_rupees_f64(Paise(p).to_rupees_f64()).unwrap(), Paise(p));
        }
    }
}
