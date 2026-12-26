//! Times as stored: UTC, `YYYY-MM-DD HH:MM:SS.ffffff`, the form the Python app wrote.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

/// `2026-12-20 09:30:00.123456` for a moment, in UTC to the microsecond.
pub fn format_utc(at: Timestamp) -> String {
    let t = at.to_zoned_datetime(TimeZone::UTC).datetime();
    format!(
        "{} {:02}:{:02}:{:02}.{:06}",
        t.date(),
        t.hour(),
        t.minute(),
        t.second(),
        t.subsec_nanosecond() / 1000
    )
}

/// The moment a stored time names; `None` for text that is not one.
pub fn parse_utc(text: &str) -> Option<Timestamp> {
    let at: DateTime = text.replace(' ', "T").parse().ok()?;
    at.to_zoned_datetime(TimeZone::UTC)
        .ok()
        .map(|z| z.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_as_python_wrote_them_and_read_back() {
        let at = parse_utc("2026-12-20 09:30:00.123456").expect("a time");
        assert_eq!(format_utc(at), "2026-12-20 09:30:00.123456");
        let whole = parse_utc("2026-12-20 09:30:00").expect("a time");
        assert_eq!(format_utc(whole), "2026-12-20 09:30:00.000000");
        assert_eq!(parse_utc("yesterday"), None);
    }
}
