//! Rule 115 foreign-exchange conversion at the SBI TT Buy rate (`sbi_ttbr.yaml`).
//!
//! Capital gains use the rate of the month before the month of transfer; everything else the
//! rate of the month of the event. A missing month falls back to the closest earlier one, and
//! failing that the conversion is refused rather than guessed. An explicit rate always wins.
//! Ported from `app/engine/itr/fx.py`. The bundled table is empty on purpose; the user keeps
//! their own table, filled from the SBI card, in the app's data directory.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;

use jiff::civil::Date;
use serde::Deserialize;

use crate::RulesError;
use crate::serde_util::UniqueMap;

/// A calendar month, written `YYYY-MM`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Month {
    year: i16,
    month: i8,
}

impl Month {
    pub fn of(day: Date) -> Month {
        Month {
            year: day.year(),
            month: day.month(),
        }
    }

    /// The month before; `None` before year 1.
    pub fn previous(self) -> Option<Month> {
        if self.month > 1 {
            Some(Month {
                year: self.year,
                month: self.month - 1,
            })
        } else if self.year > 1 {
            Some(Month {
                year: self.year - 1,
                month: 12,
            })
        } else {
            None
        }
    }
}

impl FromStr for Month {
    type Err = String;
    fn from_str(s: &str) -> Result<Month, String> {
        let bad = || format!("month {s:?} is not written YYYY-MM");
        let (y, m) = s.split_once('-').ok_or_else(bad)?;
        if y.len() != 4 || m.len() != 2 || !(y.bytes().chain(m.bytes())).all(|b| b.is_ascii_digit())
        {
            return Err(bad());
        }
        let (year, month) = (y.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
        if year == 0 || !(1..=12).contains(&month) {
            return Err(bad());
        }
        Ok(Month { year, month })
    }
}

impl fmt::Display for Month {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}

/// TT Buy rates by currency and month.
#[derive(Debug, Default, PartialEq)]
pub struct FxRates {
    by_currency: BTreeMap<String, BTreeMap<Month, f64>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    rates: Option<UniqueMap<Option<UniqueMap<f64>>>>,
}

/// The highest TT Buy rate accepted, in rupees per unit: far above any real currency, low
/// enough that a slip of the finger (or a value meant as paise) is caught.
const MAX_RATE: f64 = 10_000.0;

fn check_rate(rate: f64) -> Result<f64, String> {
    if rate.is_finite() && rate > 0.0 && rate <= MAX_RATE {
        Ok(rate)
    } else {
        Err(format!("rate {rate} is not between 0 and {MAX_RATE}"))
    }
}

static BUNDLED: LazyLock<FxRates> = LazyLock::new(|| {
    FxRates::from_yaml(include_str!("../data/fx/sbi_ttbr.yaml"))
        .expect("bundled rate table reads (checked by tests)")
});

impl FxRates {
    /// The table shipped with the app, which has no rates. It is a default only: the user's
    /// own table is a file in the app's data directory, read with [`FxRates::from_yaml`].
    pub fn bundled() -> &'static FxRates {
        &BUNDLED
    }

    /// Reads a table: `rates: {USD: {"2025-05": 84.55}}`. Currency codes are upper-cased. A
    /// repeated month or currency (also `usd` beside `USD`), a malformed month or a rate that
    /// is not a sensible positive number is refused, since a wrong rate goes straight into tax.
    pub fn from_yaml(text: &str) -> Result<FxRates, RulesError> {
        let file = "sbi_ttbr.yaml";
        // An empty file means no rates.
        let raw: Option<RawFile> =
            serde_norway::from_str(text).map_err(|e| RulesError::invalid(file, &e))?;
        let mut by_currency: BTreeMap<String, BTreeMap<Month, f64>> = BTreeMap::new();
        for (currency, months) in raw
            .and_then(|r| r.rates)
            .map_or_else(BTreeMap::new, |m| m.0)
        {
            let shown = dhan_domain::echo(&currency);
            let mut table = BTreeMap::new();
            for (month, rate) in months.map_or_else(BTreeMap::new, |m| m.0) {
                let month: Month = month.parse().map_err(|e| RulesError::invalid(file, &e))?;
                let rate = check_rate(rate)
                    .map_err(|e| RulesError::invalid(file, &format!("{shown} {month}: {e}")))?;
                table.insert(month, rate);
            }
            if by_currency.insert(currency.to_uppercase(), table).is_some() {
                return Err(RulesError::invalid(file, &format!("{shown} appears twice")));
            }
        }
        by_currency.retain(|_, months| !months.is_empty());
        Ok(FxRates { by_currency })
    }

    pub fn is_empty(&self) -> bool {
        self.by_currency.is_empty()
    }

    /// The rate for the month of `on`, or the closest earlier month that has one.
    pub fn ttbr_rate(&self, currency: &str, on: Date) -> Result<f64, RulesError> {
        self.rate_for(currency, Month::of(on))
    }

    /// The rate for a capital-gains transfer on `on`: the month before the month of transfer.
    pub fn rule115_rate(&self, currency: &str, on: Date) -> Result<f64, RulesError> {
        match Month::of(on).previous() {
            Some(month) => self.rate_for(currency, month),
            None => Err(RulesError::NoFxRates {
                currency: currency.to_uppercase(),
            }),
        }
    }

    /// `amount` of `currency` in rupees. An explicit `override_rate` wins; rupees pass through.
    pub fn convert_inr(
        &self,
        amount: f64,
        currency: &str,
        on: Date,
        capital_gains: bool,
        override_rate: Option<f64>,
    ) -> Result<f64, RulesError> {
        if let Some(rate) = override_rate {
            let rate = check_rate(rate).map_err(|e| RulesError::invalid("fx_rate", &e))?;
            return Ok(amount * rate);
        }
        if currency.to_uppercase() == "INR" {
            return Ok(amount);
        }
        let rate = if capital_gains {
            self.rule115_rate(currency, on)?
        } else {
            self.ttbr_rate(currency, on)?
        };
        Ok(amount * rate)
    }

    fn rate_for(&self, currency: &str, wanted: Month) -> Result<f64, RulesError> {
        let code = currency.to_uppercase();
        let months = self
            .by_currency
            .get(&code)
            .ok_or_else(|| RulesError::NoFxRates {
                currency: dhan_domain::echo(&code),
            })?;
        match months.range(..=wanted).next_back() {
            Some((_, rate)) => Ok(*rate),
            None => Err(RulesError::MissingFxRate {
                currency: dhan_domain::echo(&code),
                month: wanted.to_string(),
                earliest: months
                    .keys()
                    .next()
                    .map_or_else(String::new, ToString::to_string),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    // Ported from tests/unit/test_itr_fx.py.
    fn table() -> FxRates {
        FxRates::from_yaml("rates:\n  USD:\n    \"2025-01\": 86.00\n    \"2025-03\": 87.00\n    \"2025-06\": 85.50\n").unwrap()
    }

    #[test]
    fn rate_is_the_months_entry() {
        assert_eq!(table().ttbr_rate("USD", date(2025, 3, 17)).unwrap(), 87.00);
    }

    #[test]
    fn a_month_with_no_entry_falls_back_to_the_earlier_month() {
        assert_eq!(table().ttbr_rate("USD", date(2025, 2, 10)).unwrap(), 86.00);
    }

    #[test]
    fn a_month_after_the_last_entry_uses_the_last_entry() {
        assert_eq!(table().ttbr_rate("usd", date(2025, 12, 31)).unwrap(), 85.50);
    }

    #[test]
    fn rule115_uses_the_month_preceding_the_transfer() {
        assert_eq!(
            table().rule115_rate("USD", date(2025, 6, 15)).unwrap(),
            87.00
        );
        assert!(matches!(
            table().rule115_rate("USD", date(2025, 1, 15)),
            Err(RulesError::MissingFxRate { .. })
        ));
    }

    #[test]
    fn a_missing_currency_is_refused() {
        assert!(matches!(
            table().ttbr_rate("EUR", date(2025, 6, 1)),
            Err(RulesError::NoFxRates { .. })
        ));
    }

    #[test]
    fn convert_inr_uses_the_ttbr_and_honours_an_override() {
        assert_eq!(
            table()
                .convert_inr(1_000.0, "USD", date(2025, 6, 1), false, None)
                .unwrap(),
            85_500.0
        );
        assert_eq!(
            table()
                .convert_inr(1_000.0, "USD", date(2025, 6, 1), false, Some(90.0))
                .unwrap(),
            90_000.0
        );
    }

    #[test]
    fn convert_inr_passes_rupees_through() {
        assert_eq!(
            table()
                .convert_inr(5_000.0, "INR", date(2025, 6, 1), false, None)
                .unwrap(),
            5_000.0
        );
    }

    #[test]
    fn capital_gains_mode_uses_the_preceding_month() {
        assert_eq!(
            table()
                .convert_inr(100.0, "USD", date(2025, 6, 15), true, None)
                .unwrap(),
            8_700.0
        );
    }

    #[test]
    fn shipped_table_is_empty_and_its_refusal_says_what_to_do() {
        assert!(FxRates::bundled().is_empty());
        let msg = FxRates::bundled()
            .ttbr_rate("USD", date(2025, 6, 1))
            .unwrap_err()
            .to_string();
        assert!(
            msg.contains("sbi_ttbr.yaml") && msg.contains("fx_rate"),
            "{msg}"
        );
    }

    #[test]
    fn bad_tables_are_refused() {
        for bad in [
            "rates:\n  USD:\n    \"2025-5\": 86.0\n",
            "rates:\n  USD:\n    \"2025-13\": 86.0\n",
            "rates:\n  USD:\n    \"2025-05\": -1\n",
            "rates:\n  USD:\n    \"2025-05\": .nan\n",
            "rate: {}\n",
            "rates:\n  USD:\n    \"2025-05\": 86.0\n    \"2025-05\": 70.0\n",
            "rates:\n  USD:\n    \"2025-05\": 86.0\n  usd:\n    \"2025-06\": 70.0\n",
            "rates:\n  USD:\n    \"2025-05\": 1e308\n",
        ] {
            assert!(FxRates::from_yaml(bad).is_err(), "{bad}");
        }
        assert!(FxRates::from_yaml("").unwrap().is_empty());
        let nan = table().convert_inr(1.0, "USD", date(2025, 6, 1), false, Some(f64::NAN));
        assert!(matches!(nan, Err(RulesError::Invalid { .. })));
        let long = "X".repeat(500);
        assert!(
            table()
                .ttbr_rate(&long, date(2025, 6, 1))
                .unwrap_err()
                .to_string()
                .len()
                < 300
        );
        assert!(FxRates::from_yaml("rates:\n  USD:\n").unwrap().is_empty());
    }
}
