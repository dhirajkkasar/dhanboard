//! Taxable interest on an employee's own provident fund contributions (Rule 9D, from
//! FY 2021-22). Ported from `app/engine/epf_interest.py`.

/// Contributions before April 2021 are never in the taxable account.
pub const FIRST_YEAR: i32 = 2021;
/// The yearly contribution above which interest is taxable, when the employer contributes.
pub const LIMIT: f64 = 250_000.0;
/// The same when the employer does not.
pub const LIMIT_WITHOUT_EMPLOYER: f64 = 500_000.0;

/// One financial year; amounts in rupees.
#[derive(Clone, Debug, PartialEq)]
pub struct EpfYear {
    pub rate_pct: f64,
    /// Employee contributions by month: `[0]` is April, `[11]` March. A month with none is 0,
    /// which gives the same result as Python leaving it out of its dict.
    pub contributions: [f64; 12],
    pub employer_pays: bool,
    /// Interest EPFO credited on the employee's whole balance; 0 until it is credited.
    pub interest_credited: f64,
    pub tds: f64,
}

// Python's max(0.0, x) and min(a, b), argument order kept.
fn py_max0(x: f64) -> f64 {
    if x > 0.0 { x } else { 0.0 }
}

fn py_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// Interest of the last of these consecutive years on the taxable account. What is
/// contributed above the year's limit goes into that account and stays there, with its
/// interest and less the TDS on it. Interest runs on each month's opening balance, as EPFO
/// computes it, and never exceeds what EPFO credited.
pub fn taxable_interest(years: &[EpfYear]) -> f64 {
    let (mut balance, mut interest) = (0.0, 0.0);
    for year in years {
        let limit = if year.employer_pays {
            LIMIT
        } else {
            LIMIT_WITHOUT_EMPLOYER
        };
        let (mut paid, mut added, mut product) = (0.0, 0.0, 0.0);
        for (month, &amount) in (0_u8..).zip(&year.contributions) {
            let excess = py_max0(paid + amount - limit) - py_max0(paid - limit);
            paid += amount;
            added += excess;
            product += excess * (11.0 - f64::from(month));
        }
        interest = (balance * 12.0 + product) * year.rate_pct / 1200.0;
        interest = py_min(interest, py_max0(year.interest_credited));
        balance += added + interest - year.tds;
    }
    interest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn year(
        rate_pct: f64,
        contributions: &[(u8, f64)],
        employer_pays: bool,
        interest_credited: f64,
        tds: f64,
    ) -> EpfYear {
        let mut by_month = [0.0; 12];
        for &(m, amount) in contributions {
            by_month[usize::from(m)] += amount;
        }
        EpfYear {
            rate_pct,
            contributions: by_month,
            employer_pays,
            interest_credited,
            tds,
        }
    }

    // Values from the Python engine, to the last bit.
    #[test]
    fn taxable_interest_matches_python() {
        let monthly: Vec<(u8, f64)> = (0..12).map(|m| (m, 30000.0)).collect();
        let y1 = year(8.25, &monthly, true, 1e9, 0.0);
        let y2 = year(8.15, &[(0, 300000.0), (5, 50000.0)], false, 1e9, 1500.0);
        let less: Vec<(u8, f64)> = (0..12).map(|m| (m, 25000.0)).collect();
        let y3 = year(8.25, &less, true, 12345.67, 0.0);
        let y4 = year(8.25, &[(3, 100000.0), (11, 300000.0)], true, 0.0, 0.0);
        assert_eq!(taxable_interest(std::slice::from_ref(&y1)), 1031.25);
        assert_eq!(taxable_interest(&[y1.clone(), y2.clone()]), 9049.046875);
        assert_eq!(taxable_interest(&[y1.clone(), y2, y3]), 9954.7494921875);
        assert_eq!(taxable_interest(std::slice::from_ref(&y4)), 0.0);
        assert_eq!(taxable_interest(&[y1, y4]), 0.0);
        assert_eq!(taxable_interest(&[]), 0.0);
    }
}
