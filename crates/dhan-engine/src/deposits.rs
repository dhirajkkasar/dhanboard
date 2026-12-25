//! Fixed and recurring deposits, and PPF/EPF rate lookups. Ported from
//! `app/engine/fd_engine.py` and `app/engine/ppf_epf_engine.py`.

use dhan_domain::{Compounding, DepositType, DomainError, Instrument, InterestRate, Paise};
use jiff::civil::Date;

/// `Some` when the result is a finite number. Where Python stops with an exception (a
/// complex result, `OverflowError`, `ZeroDivisionError`) the maths here gives NaN or an
/// infinity, which becomes `None`.
fn finite(x: f64) -> Option<f64> {
    x.is_finite().then_some(x)
}

/// A fixed deposit's value after `years`: `P(1 + r/n)^(nt)`, or `P(1 + rt)` for simple
/// interest. `None` for inputs with no real answer (a rate below -100%, say).
pub fn fd_maturity(
    principal: f64,
    rate_pct: f64,
    compounding: Compounding,
    years: f64,
) -> Option<f64> {
    let r = rate_pct / 100.0;
    if compounding == Compounding::Simple {
        return finite(principal * (1.0 + r * years));
    }
    let n = f64::from(compounding.per_year());
    finite(principal * (1.0 + r / n).powf(n * years))
}

/// A recurring deposit's value after `months` instalments: each instalment compounded
/// quarterly for the months it stays in.
///
/// `months` comes from [`calendar_months`] of dates checked with `dhan_domain::check_date`,
/// which keeps it below 13,200; the loop runs once per month.
pub fn rd_maturity(monthly_instalment: f64, rate_pct: f64, months: u32) -> Option<f64> {
    if months == 0 {
        return Some(0.0);
    }
    let r = rate_pct / 100.0 / 4.0;
    let mut total = 0.0;
    for i in 0..months {
        let quarters = f64::from(months - i) / 3.0;
        total += monthly_instalment * (1.0 + r).powf(quarters);
    }
    finite(total)
}

/// Whole calendar months from `start` to `end`, as banks count an RD's tenure (a month
/// counts once its day is reached); never negative.
pub fn calendar_months(start: Date, end: Date) -> u32 {
    let mut months = (i32::from(end.year()) - i32::from(start.year())) * 12
        + i32::from(end.month())
        - i32::from(start.month());
    if end.day() < start.day() {
        months -= 1;
    }
    u32::try_from(months).unwrap_or(0)
}

/// Days from `from` to `to` divided by 365, as the Python app measures a deposit's tenure.
pub fn years_between(from: Date, to: Date) -> f64 {
    f64::from((to - from).get_days()) / 365.0
}

/// What a deposit pays at maturity. For an RD, `principal` is the monthly instalment. Rounded
/// to the paisa as Python's `round(rupees * 100)`. An error where there is no real answer, or
/// where the amount is beyond the app's limit of ±₹10^13 (Python would store any size).
pub fn deposit_maturity(
    kind: DepositType,
    principal: Paise,
    rate_pct: f64,
    compounding: Compounding,
    start: Date,
    maturity: Date,
) -> Result<Paise, DomainError> {
    let principal = principal.to_rupees_f64();
    let rupees = match kind {
        DepositType::Fd => fd_maturity(
            principal,
            rate_pct,
            compounding,
            years_between(start, maturity),
        ),
        DepositType::Rd => rd_maturity(principal, rate_pct, calendar_months(start, maturity)),
    };
    Paise::from_rupees_f64(rupees.unwrap_or(f64::NAN))
}

/// A fixed deposit's value on `as_of`: interest accrued so far, the maturity value once
/// matured, the principal before it starts. `None` for inputs with no real answer.
pub fn fd_current_value(
    principal: f64,
    rate_pct: f64,
    compounding: Compounding,
    start: Date,
    maturity: Date,
    as_of: Date,
) -> Option<f64> {
    if as_of >= maturity {
        return fd_maturity(
            principal,
            rate_pct,
            compounding,
            years_between(start, maturity),
        );
    }
    let years = years_between(start, as_of);
    if years <= 0.0 {
        return Some(principal);
    }
    fd_maturity(principal, rate_pct, compounding, years)
}

/// The rate of `instrument` on `on`: of the rates in force that day, the one that started
/// last (the first such in the list on a tie, as Python's `max`). `None` when there is none,
/// where Python raises `NotFoundError`.
pub fn applicable_rate(
    instrument: Instrument,
    on: Date,
    rates: &[InterestRate],
) -> Option<&InterestRate> {
    let mut best: Option<&InterestRate> = None;
    for r in rates.iter().filter(|r| {
        r.instrument == instrument
            && r.effective_from <= on
            && r.effective_to.is_none_or(|to| to >= on)
    }) {
        if best.is_none_or(|b| r.effective_from > b.effective_from) {
            best = Some(r);
        }
    }
    best
}

/// Whether an EPF row is of the pension share (EPS), told by its notes.
pub fn is_pension(notes: Option<&str>) -> bool {
    notes.is_some_and(|n| n.contains("EPS"))
}

/// The item with the latest date (the first such on a tie, as Python's `max`).
pub fn latest_by_date<T>(items: &[T], date: impl Fn(&T) -> Date) -> Option<&T> {
    let mut best: Option<&T> = None;
    for item in items {
        if best.is_none_or(|b| date(item) > date(b)) {
            best = Some(item);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    // Values from the Python engine (fd_engine.py), to the last bit.
    #[test]
    fn fixed_deposits_match_python() {
        for (p, rate, c, years, want) in [
            (
                100000.0,
                8.75,
                Compounding::Quarterly,
                3.0,
                129650.23016074355,
            ),
            (100000.0, 8.0, Compounding::Monthly, 1.0, 108299.95068075098),
            (250000.0, 7.1, Compounding::HalfYearly, 2.5, 297639.47157062),
            (99999.99, 6.5, Compounding::Yearly, 5.0, 137008.65264069583),
            (50000.0, 7.25, Compounding::Simple, 1.5, 55437.49999999999),
        ] {
            assert_eq!(fd_maturity(p, rate, c, years), Some(want), "{c}");
        }
    }

    #[test]
    fn recurring_deposits_match_python() {
        assert_eq!(rd_maturity(5000.0, 7.0, 12), Some(62310.66053751944));
        assert_eq!(rd_maturity(1234.56, 6.8, 37), Some(50916.82058120887));
        assert_eq!(rd_maturity(10000.0, 7.5, 1), Some(10062.113393837102));
        assert_eq!(rd_maturity(5000.0, 7.0, 0), Some(0.0));
    }

    #[test]
    fn calendar_months_count_whole_months() {
        assert_eq!(calendar_months(date(2023, 1, 31), date(2023, 2, 28)), 0);
        assert_eq!(calendar_months(date(2023, 1, 15), date(2024, 1, 15)), 12);
        assert_eq!(calendar_months(date(2024, 3, 31), date(2024, 1, 1)), 0);
        assert_eq!(calendar_months(date(2020, 2, 29), date(2021, 2, 28)), 11);
    }

    // Ported from tests/unit/test_fd_engine.py, plus exact Python values.
    #[test]
    fn current_value() {
        let full = fd_maturity(100000.0, 8.0, Compounding::Quarterly, 3.0).unwrap();
        let mid = fd_current_value(
            100000.0,
            8.0,
            Compounding::Quarterly,
            date(2023, 1, 1),
            date(2026, 1, 1),
            date(2024, 7, 1),
        )
        .unwrap();
        assert_eq!(mid, 112604.02287719706);
        assert!(mid > 100000.0 && mid < full);
        let year = fd_maturity(100000.0, 8.0, Compounding::Quarterly, 1.0).unwrap();
        let after = fd_current_value(
            100000.0,
            8.0,
            Compounding::Quarterly,
            date(2023, 1, 1),
            date(2024, 1, 1),
            date(2025, 1, 1),
        )
        .unwrap();
        assert!((after - year).abs() < 1.0);
        let start = fd_current_value(
            100000.0,
            8.0,
            Compounding::Quarterly,
            date(2023, 1, 1),
            date(2024, 1, 1),
            date(2023, 1, 1),
        );
        assert_eq!(start, Some(100000.0));
    }

    #[test]
    fn no_real_answer_is_none() {
        // Python: a complex number, OverflowError, ZeroDivisionError.
        assert_eq!(fd_maturity(1e5, -500.0, Compounding::Quarterly, 1.3), None);
        assert_eq!(
            fd_current_value(
                1e5,
                1e4,
                Compounding::Monthly,
                date(2000, 1, 1),
                date(2090, 1, 1),
                date(2080, 1, 1)
            ),
            None
        );
        assert_eq!(fd_maturity(1e5, -400.0, Compounding::Quarterly, -1.0), None);
    }

    #[test]
    fn maturity_in_paise_matches_python() {
        let fd = deposit_maturity(
            DepositType::Fd,
            Paise(10_000_000),
            7.1,
            Compounding::Quarterly,
            date(2023, 4, 10),
            date(2026, 4, 10),
        );
        assert_eq!(fd, Ok(Paise(12_353_132)));
        let rd = deposit_maturity(
            DepositType::Rd,
            Paise(500_000),
            6.9,
            Compounding::Quarterly,
            date(2024, 1, 31),
            date(2025, 1, 30),
        );
        assert_eq!(rd, Ok(Paise(5_692_312)));
        assert!(
            deposit_maturity(
                DepositType::Fd,
                Paise(100),
                1e6,
                Compounding::Monthly,
                date(2000, 1, 1),
                date(2090, 1, 1)
            )
            .is_err()
        );
    }

    fn rate(pct: f64, from: Date, to: Option<Date>) -> InterestRate {
        InterestRate {
            instrument: Instrument::Ppf,
            rate_pct: pct,
            effective_from: from,
            effective_to: to,
            fy_label: String::new(),
        }
    }

    fn pct(r: Option<&InterestRate>) -> Option<f64> {
        r.map(|r| r.rate_pct)
    }

    // Ported from tests/unit/test_ppf_epf_engine.py.
    #[test]
    fn applicable_rates() {
        let rates = [
            rate(7.1, date(2021, 4, 1), None),
            rate(7.9, date(2017, 4, 1), Some(date(2019, 12, 31))),
        ];
        assert_eq!(
            pct(applicable_rate(Instrument::Ppf, date(2022, 6, 1), &rates)),
            Some(7.1)
        );
        let rates = [
            rate(7.1, date(2021, 4, 1), None),
            rate(7.9, date(2017, 4, 1), Some(date(2021, 3, 31))),
        ];
        assert_eq!(
            pct(applicable_rate(Instrument::Ppf, date(2021, 4, 1), &rates)),
            Some(7.1)
        );
        assert_eq!(
            applicable_rate(Instrument::Ppf, date(2022, 1, 1), &[]),
            None
        );
        assert_eq!(
            applicable_rate(Instrument::Epf, date(2022, 6, 1), &rates),
            None
        );
        // Two rates from the same day: the first listed, as Python's max().
        let tie = [
            rate(7.0, date(2021, 4, 1), None),
            rate(8.0, date(2021, 4, 1), None),
        ];
        assert_eq!(
            pct(applicable_rate(Instrument::Ppf, date(2022, 1, 1), &tie)),
            Some(7.0)
        );
    }

    #[test]
    fn latest_valuation() {
        let v = [
            (date(2023, 3, 31), 1),
            (date(2024, 3, 31), 2),
            (date(2022, 3, 31), 3),
            (date(2024, 3, 31), 4),
        ];
        assert_eq!(latest_by_date(&v, |x| x.0).map(|x| x.1), Some(2));
        assert_eq!(latest_by_date(&[] as &[(Date, i32)], |x| x.0), None);
    }

    #[test]
    fn pension_rows() {
        assert!(is_pension(Some("EPS contribution")));
        assert!(!is_pension(Some("employee share")));
        assert!(!is_pension(None));
    }
}
