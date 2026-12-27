//! Statements that should have come by now. Ported from `app/services/inbox/expected.py`.
//!
//! Only sources that send one every month are expected, and only for a member who has
//! received one before: CAMS, FD advices, EPF and PPF come when something happens or when
//! asked for. Statements arrive between about the 3rd and the 20th, so 35 days without one
//! means a month was missed.

use std::collections::BTreeMap;

use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

pub const MONTHLY: [&str; 6] = ["cdsl", "mfcentral", "nps", "ibkr", "fidelity_open", "paasa"];

const LATE_AFTER: SignedDuration = SignedDuration::from_hours(35 * 24);

/// A monthly statement that has not come.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Missing {
    pub member_id: i64,
    pub kind: String,
    #[serde(serialize_with = "crate::pytime::local_time")]
    pub last_received: Timestamp,
}

/// The same day next month, or its last day when that is shorter.
pub fn one_month_after(day: Date) -> Date {
    let first = day
        .first_of_month()
        .checked_add(jiff::Span::new().months(1))
        .unwrap_or(day);
    let last = first.last_of_month();
    let wanted = first
        .with()
        .day(day.day().min(28))
        .build()
        .ok()
        .and_then(|d| {
            d.checked_add(jiff::Span::new().days(i64::from((day.day() - 28).max(0))))
                .ok()
        })
        .unwrap_or(last);
    wanted.min(last)
}

/// From every file read: (member, kind, when it came).
pub fn missing_statements(
    files: impl IntoIterator<Item = (Option<i64>, Option<String>, Option<Timestamp>)>,
    now: Timestamp,
) -> Vec<Missing> {
    let mut last: BTreeMap<(i64, String), Timestamp> = BTreeMap::new();
    for (member_id, kind, received) in files {
        if let (Some(m), Some(k), Some(at)) = (member_id, kind, received)
            && MONTHLY.contains(&k.as_str())
        {
            let entry = last.entry((m, k)).or_insert(at);
            *entry = (*entry).max(at);
        }
    }
    last.into_iter()
        .filter(|(_, at)| now.duration_since(*at) > LATE_AFTER)
        .map(|((member_id, kind), last_received)| Missing {
            member_id,
            kind,
            last_received,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn a_month_on() {
        for (day, want) in [
            (date(2026, 1, 31), date(2026, 2, 28)),
            (date(2026, 1, 15), date(2026, 2, 15)),
            (date(2026, 12, 30), date(2027, 1, 30)),
            (date(2024, 1, 30), date(2024, 2, 29)),
            (date(2026, 3, 31), date(2026, 4, 30)),
        ] {
            assert_eq!(one_month_after(day), want, "{day}");
        }
    }

    #[test]
    fn late_statements() {
        let at = |s: &str| s.parse::<Timestamp>().expect("time");
        let files = vec![
            (
                Some(1),
                Some("cdsl".to_owned()),
                Some(at("2026-01-01T00:00:00Z")),
            ),
            (
                Some(1),
                Some("cdsl".to_owned()),
                Some(at("2026-03-01T00:00:00Z")),
            ),
            (
                Some(2),
                Some("nps".to_owned()),
                Some(at("2026-01-01T00:00:00Z")),
            ),
            (
                Some(2),
                Some("cas".to_owned()),
                Some(at("2025-01-01T00:00:00Z")),
            ),
            (
                None,
                Some("nps".to_owned()),
                Some(at("2025-01-01T00:00:00Z")),
            ),
        ];
        let late = missing_statements(files, at("2026-03-20T00:00:00Z"));
        assert_eq!(late.len(), 1);
        assert_eq!((late[0].member_id, late[0].kind.as_str()), (2, "nps"));
    }
}
