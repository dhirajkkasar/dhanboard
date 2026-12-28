//! Times written as the Python app's answers wrote them: `isoformat()` of a time without a
//! zone, in this computer's local time, with six digits of microseconds when there are any.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use serde::Serializer;

/// `2026-12-20T10:00:00`, or `2026-12-20T10:00:00.120000`.
#[must_use]
pub fn naive(t: DateTime) -> String {
    let whole = t.strftime("%Y-%m-%dT%H:%M:%S").to_string();
    match t.subsec_nanosecond() / 1000 {
        0 => whole,
        micros => format!("{whole}.{micros:06}"),
    }
}

/// A moment as this computer's clock showed it, as Python's `astimezone()` without its zone.
#[must_use]
pub fn local(at: Timestamp) -> String {
    naive(at.to_zoned_datetime(TimeZone::system()).datetime())
}

/// # Errors
/// The serializer's.
pub fn local_time<S: Serializer>(at: &Timestamp, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&local(*at))
}

/// # Errors
/// The serializer's.
#[allow(clippy::ref_option, reason = "serde passes the field by reference")]
pub fn local_time_opt<S: Serializer>(at: &Option<Timestamp>, s: S) -> Result<S::Ok, S::Error> {
    match at {
        Some(at) => s.serialize_str(&local(*at)),
        None => s.serialize_none(),
    }
}

/// # Errors
/// The serializer's.
#[allow(clippy::ref_option, reason = "serde passes the field by reference")]
pub fn naive_opt<S: Serializer>(t: &Option<DateTime>, s: S) -> Result<S::Ok, S::Error> {
    match t {
        Some(t) => s.serialize_str(&naive(*t)),
        None => s.serialize_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without jiff's `tz-system` feature the zone is unknown and every local time is UTC.
    #[test]
    fn this_computers_time_zone_is_known() {
        TimeZone::try_system().expect("the system time zone, from jiff's tz-system feature");
    }

    #[test]
    fn microseconds_are_six_digits_or_none() {
        let t: DateTime = "2026-12-20T10:00:00.12".parse().unwrap_or_default();
        assert_eq!(naive(t), "2026-12-20T10:00:00.120000");
        let t: DateTime = "2026-12-20T10:00:00.123456789".parse().unwrap_or_default();
        assert_eq!(naive(t), "2026-12-20T10:00:00.123456");
        let t: DateTime = "2026-12-20T10:00:00".parse().unwrap_or_default();
        assert_eq!(naive(t), "2026-12-20T10:00:00");
    }
}
