//! XIRR, CAGR and absolute return. Ported from `app/engine/returns.py`.
//!
//! `xirr` is a port of pyxirr 0.10.8's solver (public domain, github.com/Anexen/pyxirr:
//! `src/core/scheduled/xirr.rs` and `src/core/optimize.rs`), the library the Python app
//! calls, with its defaults: ACT/365F year fractions from the earliest date, the closed form
//! for two payments, then Newton-Raphson from pyxirr's initial guess, Brent's method on
//! (-1, 100), and a scan of Newton starts. Same operations in the same order, so the result
//! agrees with pyxirr to the last bit on the same platform.

use dhan_domain::py_round;
use jiff::civil::Date;

const MAX_ERROR: f64 = 1e-9;
const MAX_ITERATIONS: u32 = 50;
const MAX_FX_TOL: f64 = 1e-3;

/// pyxirr's `xirr(dates, amounts)`: the annual rate at which the payments' present value is
/// zero, or `None` where pyxirr gives `None` (no solution found) or raises (lengths differ, no
/// payment of one sign). Negative amounts are money paid in. Like pyxirr it can return an
/// infinite rate (two payments on one day); [`compute_xirr`] refuses that.
pub fn xirr(flows: &[(Date, f64)]) -> Option<f64> {
    let amounts: Vec<f64> = flows.iter().map(|f| f.1).collect();
    if !(amounts.iter().any(|&a| a > 0.0) && amounts.iter().any(|&a| a < 0.0)) {
        return None;
    }
    let first = flows.iter().map(|f| f.0).min()?;
    let deltas: Vec<f64> = flows
        .iter()
        .map(|f| f64::from((f.0 - first).get_days()) / 365.0)
        .collect();
    let rate = solve(&amounts, &deltas);
    (!rate.is_nan()).then_some(rate)
}

fn solve(amounts: &[f64], deltas: &[f64]) -> f64 {
    if amounts.len() == 2 {
        return (-amounts[1] / amounts[0]).powf(1. / (deltas[1] - deltas[0])) - 1.0;
    }
    let fd = |rate| npv_with_deriv(amounts, deltas, rate);
    let rate = newton(initial_guess(amounts), &fd);
    if rate.is_finite() {
        return rate;
    }
    let rate = brentq(
        &|rate| npv(amounts, deltas, rate),
        -0.999_999_999_999_999,
        100.,
        100,
    );
    if rate.is_finite() {
        return rate;
    }
    let mut step = 0.01;
    let mut guess = -0.999_999_999_999_99;
    while guess < 1.0 {
        let rate = newton(guess, &fd);
        if rate.is_finite() {
            return rate;
        }
        guess += step;
        step = (step * 1.1_f64).min(0.1);
    }
    f64::NAN
}

/// `a^b` the way pyxirr computes it (only for positive `a`).
fn fast_pow(a: f64, b: f64) -> f64 {
    (a.log2() * b).exp2()
}

fn initial_guess(amounts: &[f64]) -> f64 {
    let (outflows, inflows) = amounts.iter().fold((0., 0.), |acc: (f64, f64), &x| {
        if x.is_sign_negative() {
            (acc.0 + x, acc.1)
        } else {
            (acc.0, acc.1 + x)
        }
    });
    (inflows / -outflows - 1.0).clamp(-0.9, 0.1)
}

fn npv(amounts: &[f64], deltas: &[f64], rate: f64) -> f64 {
    if rate <= -1.0 {
        return f64::INFINITY;
    }
    amounts
        .iter()
        .zip(deltas)
        .map(|(p, &e)| p * fast_pow(1.0 + rate, -e))
        .sum()
}

fn npv_with_deriv(amounts: &[f64], deltas: &[f64], rate: f64) -> (f64, f64) {
    if rate <= -1.0 {
        return (f64::INFINITY, f64::INFINITY);
    }
    amounts.iter().zip(deltas).fold((0.0, 0.0), |acc, (p, e)| {
        let y0 = p * fast_pow(1.0 + rate, -e);
        let y1 = y0 * -e / (1.0 + rate);
        (acc.0 + y0, acc.1 + y1)
    })
}

fn newton(start: f64, fd: &impl Fn(f64) -> (f64, f64)) -> f64 {
    let mut x = start;
    for _ in 0..MAX_ITERATIONS {
        let (y0, y1) = fd(x);
        if y0.abs() < MAX_ERROR {
            return x;
        }
        let delta = y0 / y1;
        if delta.abs() < MAX_ERROR && y0.abs() < MAX_FX_TOL {
            return x;
        }
        x -= delta;
    }
    f64::NAN
}

/// Brent's method as in scipy's `brentq.c`, via pyxirr. Kept operation for operation
/// (`(a + b) / 2`, not `f64::midpoint`) so the floats match.
#[allow(
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::manual_midpoint
)]
fn brentq(f: &impl Fn(f64) -> f64, xa: f64, xb: f64, iter: usize) -> f64 {
    const XTOL: f64 = 2e-14;
    const RTOL: f64 = 8.881_784_197_001_252e-16;

    let mut xpre = xa;
    let mut xcur = xb;
    let (mut xblk, mut fblk, mut spre, mut scur) = (0., 0., 0., 0.);
    let mut fpre = f(xpre);
    let mut fcur = f(xcur);

    if fpre.signum() == fcur.signum() {
        return f64::NAN;
    }
    if fpre == 0. {
        return xpre;
    }
    if fcur == 0. {
        return xcur;
    }

    for _ in 0..iter {
        if fpre != 0. && fcur != 0. && fpre.signum() != fcur.signum() {
            xblk = xpre;
            fblk = fpre;
            spre = xcur - xpre;
            scur = spre;
        }
        if fblk.abs() < fcur.abs() {
            xpre = xcur;
            xcur = xblk;
            xblk = xpre;
            fpre = fcur;
            fcur = fblk;
            fblk = fpre;
        }

        let delta = (XTOL + RTOL * xcur.abs()) / 2.;
        let sbis = (xblk - xcur) / 2.;
        if fcur == 0. || sbis.abs() < delta {
            return if fcur.abs() < MAX_FX_TOL {
                xcur
            } else {
                f64::NAN
            };
        }

        if spre.abs() > delta && fcur.abs() < fpre.abs() {
            let stry = if xpre == xblk {
                -fcur * (xcur - xpre) / (fcur - fpre)
            } else {
                let dpre = (fpre - fcur) / (xpre - xcur);
                let dblk = (fblk - fcur) / (xblk - xcur);
                -fcur * (fblk * dblk - fpre * dpre) / (dblk * dpre * (fblk - fpre))
            };
            if 2. * stry.abs() < spre.abs().min(3. * sbis.abs() - delta) {
                spre = scur;
                scur = stry;
            } else {
                spre = sbis;
                scur = sbis;
            }
        } else {
            spre = sbis;
            scur = sbis;
        }

        xpre = xcur;
        fpre = fcur;
        if scur.abs() > delta {
            xcur += scur;
        } else {
            xcur += if sbis > 0. { delta } else { -delta };
        }
        fcur = f(xcur);
    }
    f64::NAN
}

/// The app's XIRR (`compute_xirr`): `None` for fewer than two payments, payments all of one
/// sign, payments all on one day (no holding period), no solution, or a rate outside -100% to
/// 100,000% a year (almost certainly bad data). Rounded to 6 decimals, as Python rounds it.
pub fn compute_xirr(flows: &[(Date, f64)]) -> Option<f64> {
    if flows.len() < 2 {
        return None;
    }
    let first = flows[0].0;
    if flows.iter().all(|f| f.0 == first) {
        return None;
    }
    let rate = xirr(flows)?;
    (-1.0..=1000.0).contains(&rate).then(|| py_round(rate, 6))
}

/// Compound annual growth rate; `None` for no time or no starting value. Where Python fails
/// (a complex number for a negative end value, `OverflowError` for a huge rate over a short
/// time, which stops the holding's returns) this gives `None`.
pub fn cagr(start_value: f64, end_value: f64, years: f64) -> Option<f64> {
    if years <= 0.0 || start_value <= 0.0 {
        return None;
    }
    let rate = (end_value / start_value).powf(1.0 / years) - 1.0;
    rate.is_finite().then_some(rate)
}

/// Gain as a share of what was invested; 0 when nothing was invested.
#[allow(clippy::float_cmp)] // Python tests `invested == 0`
pub fn absolute_return(invested: f64, current: f64) -> f64 {
    if invested == 0.0 {
        0.0
    } else {
        (current - invested) / invested
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    // Ported from tests/unit/test_returns.py.
    #[test]
    fn xirr_known_inputs() {
        let r = compute_xirr(&[
            (date(2020, 1, 1), -100_000.0),
            (date(2023, 1, 1), 150_000.0),
        ])
        .unwrap();
        assert!((r - 0.1447).abs() < 0.005);
        assert!(
            compute_xirr(&[(date(2021, 1, 1), -50_000.0), (date(2024, 1, 1), 75_000.0)]).is_some()
        );
    }

    #[test]
    fn xirr_refuses_what_has_no_rate() {
        assert_eq!(compute_xirr(&[(date(2020, 1, 1), -100_000.0)]), None);
        assert_eq!(
            compute_xirr(&[
                (date(2020, 1, 1), -100_000.0),
                (date(2021, 1, 1), -50_000.0)
            ]),
            None
        );
        assert_eq!(
            compute_xirr(&[(date(2020, 1, 1), -1.0), (date(2020, 1, 1), 1.0)]),
            None
        );
        assert_eq!(
            compute_xirr(&[(date(2020, 1, 1), -1.0), (date(2020, 1, 1), 0.5)]),
            None
        );
        assert_eq!(compute_xirr(&[]), None);
    }

    #[test]
    fn xirr_is_rounded_to_six_places() {
        let r = compute_xirr(&[
            (date(2022, 1, 1), -100_000.0),
            (date(2023, 1, 1), 108_000.0),
        ])
        .unwrap();
        assert_eq!(r, 0.08);
    }

    #[test]
    fn cagr_cases() {
        assert!((cagr(100_000.0, 200_000.0, 5.0).unwrap() - 0.1487).abs() < 0.001);
        assert_eq!(cagr(100_000.0, 150_000.0, 0.0), None);
        assert_eq!(cagr(0.0, 150_000.0, 3.0), None);
        assert_eq!(cagr(100.0, -50.0, 2.0), None);
    }

    #[test]
    fn absolute_return_cases() {
        assert!((absolute_return(100_000.0, 125_000.0) - 0.25).abs() < 1e-4);
        assert_eq!(absolute_return(0.0, 100_000.0), 0.0);
    }

    /// Inputs that take each path of the solver, with pyxirr 0.10.8's answers.
    #[test]
    fn every_solver_path_matches_pyxirr() {
        fn flows(days: &[&str], amounts: &[f64]) -> Vec<(Date, f64)> {
            days.iter()
                .map(|d| d.parse().unwrap())
                .zip(amounts.iter().copied())
                .collect()
        }
        // Brent's method.
        let f = flows(
            &["2022-04-19", "2019-06-28", "2019-07-24"],
            &[-70.4, 880000.0, 0.913],
        );
        assert_eq!(xirr(&f), Some(-0.9651243699023718));
        let f = flows(
            &["2022-02-04", "2017-02-09", "2018-10-09"],
            &[-0.462, 4540.0, 8960.0],
        );
        assert_eq!(xirr(&f), Some(-0.9486664449432715));
        // The scan of Newton starts.
        let f = flows(
            &["2015-08-25", "2018-12-31", "2021-05-30", "2019-10-14"],
            &[9620.0, 729000.0, -46.5, -9570.0],
        );
        assert_eq!(xirr(&f), Some(-0.9791187493607055));
        let f = flows(
            &[
                "2017-09-13",
                "2016-06-05",
                "2016-07-29",
                "2019-07-30",
                "2019-12-18",
                "2017-11-19",
                "2016-12-10",
            ],
            &[38.5, 88.2, -19.1, -1330.0, 550.0, 75.2, 7440.0],
        );
        assert_eq!(xirr(&f), Some(-0.8937097449221959));
        // No solution: pyxirr gives None.
        let f = flows(
            &[
                "2018-04-12",
                "2017-09-01",
                "2022-12-09",
                "2021-09-23",
                "2022-05-03",
                "2017-10-18",
            ],
            &[-72.0, 22000.0, 550000.0, 0.524, 101000.0, 3850.0],
        );
        assert_eq!(xirr(&f), None);
        // Two payments on one day: infinite, which compute_xirr refuses.
        let day = date(2020, 1, 1);
        assert_eq!(xirr(&[(day, -1.0), (day, 2.0)]), Some(f64::INFINITY));
    }
}
