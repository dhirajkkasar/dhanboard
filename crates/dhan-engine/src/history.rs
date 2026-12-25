//! How much money was put in by a given day, and from when the recorded net worth can be
//! compared with it. Ported from `app/engine/net_worth_history.py`.
//!
//! A snapshot holds only what was in the tracker that day. While old holdings were still
//! being entered, net worth rose because of the typing, not because of growth.

use dhan_domain::{py_round, py_sum};
use jiff::civil::Date;

/// A statement arrives up to a month after the purchase.
const LATE_DAYS: i32 = 31;
/// A late entry matters when it is above this share of the money put in by then.
const MATERIAL: f64 = 0.01;

/// A holding with the day it was entered into the tracker.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackedHolding {
    pub entered_on: Date,
    /// Money in negative, money out positive.
    pub cashflows: Vec<(Date, f64)>,
    pub closed_on: Option<Date>,
}

/// Payments less everything that came back, up to and including `day`.
pub fn net_put_in(holdings: &[TrackedHolding], day: Date) -> f64 {
    let flows: Vec<f64> = holdings
        .iter()
        .flat_map(|h| &h.cashflows)
        .filter(|(when, _)| *when <= day)
        .map(|f| f.1)
        .collect();
    // Python's -sum([]) is the integer 0, not -0.0.
    if flows.is_empty() {
        0.0
    } else {
        py_round(-py_sum(flows), 2)
    }
}

/// The last day a sizeable older holding was entered, or `None` if none ever was.
pub fn tracked_since(holdings: &[TrackedHolding]) -> Option<Date> {
    let mut late: Vec<(Date, f64)> = Vec::new();
    for h in holdings {
        // Python takes min() of (date, amount) tuples: the earliest date.
        let Some(first) = h.cashflows.iter().map(|f| f.0).min() else {
            continue;
        };
        if (h.entered_on - first).get_days() <= LATE_DAYS {
            continue;
        }
        if h.closed_on.is_none_or(|closed| closed > h.entered_on) {
            let put_in = net_put_in(std::slice::from_ref(h), h.entered_on);
            match late.iter_mut().find(|l| l.0 == h.entered_on) {
                Some(l) => l.1 += put_in,
                None => late.push((h.entered_on, 0.0 + put_in)),
            }
        }
    }
    late.iter()
        .filter(|(day, amount)| *amount > MATERIAL * net_put_in(holdings, *day))
        .map(|l| l.0)
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn h(entered: &str, flows: &[(&str, f64)], closed: Option<&str>) -> TrackedHolding {
        TrackedHolding {
            entered_on: d(entered),
            cashflows: flows.iter().map(|(w, a)| (d(w), *a)).collect(),
            closed_on: closed.map(d),
        }
    }

    // Ported from tests/unit/test_net_worth_history.py.
    #[test]
    fn money_put_in_by_a_day() {
        let hs = [h(
            "2025-01-01",
            &[
                ("2025-01-01", -100.0),
                ("2025-03-01", 30.0),
                ("2025-06-01", -50.0),
            ],
            None,
        )];
        assert_eq!(net_put_in(&hs, d("2025-02-01")), 100.0);
        assert_eq!(net_put_in(&hs, d("2025-03-01")), 70.0);
        assert_eq!(net_put_in(&hs, d("2025-12-31")), 120.0);
        assert!(net_put_in(&hs, d("2024-12-31")).is_sign_positive());
    }

    #[test]
    fn complete_from_the_last_sizeable_late_entry() {
        let hs = [
            h("2025-03-10", &[("2020-01-01", -100.0)], None),
            h("2025-03-20", &[("2021-01-01", -100.0)], None),
            h("2025-09-01", &[("2025-09-01", -100.0)], None),
        ];
        assert_eq!(tracked_since(&hs), Some(d("2025-03-20")));
        let small = [
            h("2025-03-10", &[("2020-01-01", -10000.0)], None),
            h("2025-08-01", &[("2021-01-01", -50.0)], None),
        ];
        assert_eq!(tracked_since(&small), Some(d("2025-03-10")));
        let closed = [
            h("2025-03-10", &[("2020-01-01", -100.0)], None),
            h(
                "2025-10-01",
                &[("2020-01-01", -100.0), ("2022-01-01", 120.0)],
                Some("2022-01-01"),
            ),
        ];
        assert_eq!(tracked_since(&closed), Some(d("2025-03-10")));
        assert_eq!(
            tracked_since(&[h("2025-03-10", &[("2025-03-05", -100.0)], None)]),
            None
        );
        assert_eq!(tracked_since(&[]), None);
    }
}
