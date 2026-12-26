//! Indian financial years (1 April to 31 March) and the assessment years that assess them.

use std::fmt;
use std::str::FromStr;

use jiff::civil::{Date, date};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::DomainError;
use crate::error::echo;

/// The first financial year the app accepts (starting in this calendar year).
pub const FIRST_YEAR: i32 = 1900;
/// The last financial year the app accepts. Keeping years in this range means every
/// calendar date the app works out from them exists.
pub const LAST_YEAR: i32 = 2998;

/// India's time zone. Dates of statements, schedules and "today" are Indian dates.
pub fn india() -> TimeZone {
    TimeZone::get("Asia/Kolkata").expect("the bundled time zone database has Asia/Kolkata")
}

/// Checks that a date from outside (a statement, a form, JSON) lies in a supported year, so
/// [`Fy::containing`] and the date maths built on it cannot fail later.
pub fn check_date(day: Date) -> Result<Date, DomainError> {
    let year = i32::from(day.year());
    if (FIRST_YEAR..=LAST_YEAR + 1).contains(&year) {
        Ok(day)
    } else {
        Err(DomainError::YearOutOfRange(year))
    }
}

/// Parses `YYYY-YY` or `YYYY-YYYY` into its start year; the years must be consecutive, as in
/// Python's `parse_fy` and `ay._split` (`2024-25`, `2024-2025`, `2024-025`, `02024-25`).
/// Unlike Python, only ASCII digits count and the year must be in the supported range.
fn parse_label(label: &str) -> Result<i32, DomainError> {
    let bad = || DomainError::InvalidYearLabel(echo(label));
    let (start, end) = label.split_once('-').ok_or_else(bad)?;
    let number = |s: &str| -> Result<i32, DomainError> {
        let digits = s.trim_start_matches('0');
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || digits.len() > 6 {
            return Err(bad());
        }
        if digits.is_empty() {
            Ok(0)
        } else {
            digits.parse().map_err(|_| bad())
        }
    };
    let start = number(start)?;
    let suffix = number(end)?;
    let end = if suffix < 100 {
        start / 100 * 100 + suffix
    } else {
        suffix
    };
    if end != start + 1 {
        return Err(bad());
    }
    if (FIRST_YEAR..=LAST_YEAR).contains(&start) {
        Ok(start)
    } else {
        Err(DomainError::YearOutOfRange(start))
    }
}

fn label(start: i32) -> String {
    format!("{start}-{:02}", (start + 1) % 100)
}

fn checked(start: i32) -> Result<i32, DomainError> {
    if (FIRST_YEAR..=LAST_YEAR).contains(&start) {
        Ok(start)
    } else {
        Err(DomainError::YearOutOfRange(start))
    }
}

/// A calendar year inside the supported range, as jiff wants it.
fn jiff_year(y: i32) -> i16 {
    i16::try_from(y).expect("supported years fit in i16")
}

macro_rules! year_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name {
            start: i32,
        }

        impl $name {
            /// The year starting on 1 April of `start`.
            pub fn new(start: i32) -> Result<Self, DomainError> {
                checked(start).map(|start| Self { start })
            }

            /// The calendar year it starts in.
            pub const fn start_year(self) -> i32 {
                self.start
            }

            pub fn next(self) -> Result<Self, DomainError> {
                Self::new(self.start + 1)
            }

            pub fn previous(self) -> Result<Self, DomainError> {
                Self::new(self.start - 1)
            }

            /// The label, e.g. `2025-26`.
            pub fn label(self) -> String {
                label(self.start)
            }
        }

        impl FromStr for $name {
            type Err = DomainError;
            fn from_str(s: &str) -> Result<Self, DomainError> {
                parse_label(s).map(|start| Self { start })
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.label())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.label())
            }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&self.label())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

year_type! {
    /// A financial year, 1 April to 31 March: the year income is earned and taxed by.
    Fy
}

year_type! {
    /// An assessment year: the year after a financial year, in which its return is filed.
    Ay
}

impl Fy {
    /// The financial year a date falls in.
    pub fn containing(day: Date) -> Result<Fy, DomainError> {
        let year = i32::from(day.year());
        Fy::new(if day.month() >= 4 { year } else { year - 1 })
    }

    /// 1 April of the start year.
    pub fn first_day(self) -> Date {
        date(jiff_year(self.start), 4, 1)
    }

    /// 31 March of the following year.
    pub fn last_day(self) -> Date {
        date(jiff_year(self.start + 1), 3, 31)
    }

    pub fn contains(self, day: Date) -> bool {
        (self.first_day()..=self.last_day()).contains(&day)
    }

    /// The assessment year that assesses this year's income (FY 2024-25 → AY 2025-26).
    /// Assessment years run one past the last financial year.
    pub const fn ay(self) -> Ay {
        Ay {
            start: self.start + 1,
        }
    }
}

impl Ay {
    /// The financial year whose income this assessment year assesses.
    pub fn fy(self) -> Result<Fy, DomainError> {
        Fy::new(self.start - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn fy(s: &str) -> Fy {
        s.parse().unwrap()
    }

    // Ported from tests/unit/test_itr_ay.py.
    #[test]
    fn fy_to_ay_2024_25() {
        assert_eq!(fy("2024-25").ay().label(), "2025-26");
    }

    #[test]
    fn fy_to_ay_2025_26() {
        assert_eq!(fy("2025-26").ay().label(), "2026-27");
    }

    #[test]
    fn ay_to_fy_2026_27() {
        assert_eq!(
            "2026-27".parse::<Ay>().unwrap().fy().unwrap().label(),
            "2025-26"
        );
    }

    #[test]
    fn fy_to_ay_rejects_bad_label() {
        assert!("2024/25".parse::<Fy>().is_err());
    }

    #[test]
    fn fy_to_ay_rejects_non_consecutive() {
        assert!("2024-27".parse::<Fy>().is_err());
    }

    #[test]
    fn parse_ay_returns_income_year_dates() {
        let fy = "2025-26".parse::<Ay>().unwrap().fy().unwrap();
        assert_eq!(
            (fy.first_day(), fy.last_day()),
            (date(2024, 4, 1), date(2025, 3, 31))
        );
    }

    #[test]
    fn accepts_what_python_accepts() {
        for ok in [
            "2024-25",
            "2024-2025",
            "2024-025",
            "2024-0025",
            "02024-25",
            "00002024-25",
            "2024-00000025",
        ] {
            assert_eq!(fy(ok).label(), "2024-25", "{ok}");
        }
    }

    #[test]
    fn rejects_junk_and_out_of_range() {
        for bad in [
            "",
            "2024",
            "2024-",
            "-25",
            "2024-25-26",
            "abcd-ef",
            "2024-5",
            "2024-+5",
            " 2024-25",
            "٢٠٢٤-٢٥",
            "1999-00",
        ] {
            assert!(bad.parse::<Fy>().is_err(), "{bad}");
        }
        assert_eq!("0000-01".parse::<Fy>(), Err(DomainError::YearOutOfRange(0)));
        assert!("2999-3000".parse::<Fy>().is_err());
        assert!("2998-99".parse::<Fy>().is_ok());
    }

    #[test]
    fn errors_echo_at_most_a_little() {
        let long = format!("{}-25", "9".repeat(500));
        let msg = long.parse::<Fy>().unwrap_err().to_string();
        assert!(msg.len() < 100, "{msg}");
    }

    #[test]
    fn edges_never_panic() {
        assert!(Fy::new(LAST_YEAR).unwrap().next().is_err());
        assert!(Fy::new(FIRST_YEAR).unwrap().previous().is_err());
        assert!(Fy::new(40_000).is_err());
        assert!(Fy::containing(Date::MIN).is_err());
        assert!(Fy::containing(Date::MAX).is_err());
        assert_eq!(Fy::new(LAST_YEAR).unwrap().last_day(), date(2999, 3, 31));
        assert!(check_date(date(1899, 12, 31)).is_err());
        assert!(check_date(date(2999, 3, 31)).is_ok());
    }

    #[test]
    fn containing_splits_on_1_april() {
        assert_eq!(
            Fy::containing(date(2025, 3, 31)).unwrap().label(),
            "2024-25"
        );
        assert_eq!(Fy::containing(date(2025, 4, 1)).unwrap().label(), "2025-26");
        assert!(fy("2025-26").contains(date(2026, 3, 31)));
        assert!(!fy("2025-26").contains(date(2026, 4, 1)));
    }

    #[test]
    fn serde_uses_the_label() {
        assert_eq!(
            serde_json::to_string(&fy("2025-26")).unwrap(),
            "\"2025-26\""
        );
        assert!(serde_json::from_str::<Fy>("\"2025-27\"").is_err());
    }

    proptest! {
        #[test]
        fn label_round_trips(start in FIRST_YEAR..=LAST_YEAR) {
            // Python cannot read back a label like "1999-00" (it takes "00" as 1900), so neither
            // can this. No such year is in use.
            prop_assume!(start % 100 != 99);
            let fy = Fy::new(start).unwrap();
            let back: Fy = fy.label().parse().unwrap();
            prop_assert_eq!(back, fy);
            prop_assert_eq!(fy.ay().fy().unwrap(), fy);
        }

        #[test]
        fn every_supported_date_is_in_its_year(days in 90_i64..400_000) {
            let day = date(1900, 1, 1).checked_add(jiff::Span::new().days(days)).unwrap();
            prop_assume!(check_date(day).is_ok());
            let fy = Fy::containing(day).unwrap();
            prop_assert!(fy.contains(day));
        }
    }
}

/// Python's `date.fromisoformat` (the C version in Python 3.13): `YYYY-MM-DD`, `YYYYMMDD`, and ISO
/// week dates (`YYYY-Www`, `YYYY-Www-D`, `YYYYWwwD`), years 1 to 9999. Like Python it reads
/// a 10-character text without a dash (`20250401xx`) by its first 8 characters.
pub fn py_date_fromisoformat(text: &str) -> Option<Date> {
    let b = text.as_bytes();
    if !matches!(b.len(), 7 | 8 | 10) {
        return None;
    }
    let digits = |at: usize, n: usize| -> Option<i32> {
        let part = b.get(at..at + n)?;
        part.iter()
            .all(u8::is_ascii_digit)
            .then(|| part.iter().fold(0, |v, d| v * 10 + i32::from(d - b'0')))
    };
    let year = digits(0, 4)?;
    let dash = b.get(4) == Some(&b'-');
    let mut at = 4 + usize::from(dash);
    let found = if b.get(at) == Some(&b'W') {
        at += 1;
        let week = digits(at, 2)?;
        at += 2;
        let day = if at < b.len() {
            if dash {
                if b.get(at) != Some(&b'-') {
                    return None;
                }
                at += 1;
            }
            digits(at, 1)?
        } else {
            1
        };
        let weekday = jiff::civil::Weekday::from_monday_one_offset(i8::try_from(day).ok()?).ok()?;
        jiff::civil::ISOWeekDate::new(i16::try_from(year).ok()?, i8::try_from(week).ok()?, weekday)
            .ok()?
            .date()
    } else {
        let month = digits(at, 2)?;
        at += 2;
        if dash {
            if b.get(at) != Some(&b'-') {
                return None;
            }
            at += 1;
        }
        let day = digits(at, 2)?;
        Date::new(
            i16::try_from(year).ok()?,
            i8::try_from(month).ok()?,
            i8::try_from(day).ok()?,
        )
        .ok()?
    };
    (1..=9999).contains(&found.year()).then_some(found)
}

/// Python's `datetime.fromisoformat(text).date()` (the C version in Python 3.13), `None`
/// where it raises. The separator between date and time is any one character; the time is
/// `HH[:MM[:SS[.ffffff]]]` or the same without colons, a fraction after minutes or seconds,
/// and an optional `Z` or `±HH[:MM[:SS[.ffffff]]]` offset under a day.
pub fn py_datetime_fromisoformat(text: &str) -> Option<Date> {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    if len < 7 {
        return None;
    }
    let digit_at = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    // `_find_isoformat_datetime_separator`.
    let sep = if len == 7 {
        7
    } else if chars[4] == '-' {
        if chars[5] == 'W' {
            if len > 8 && chars[8] == '-' {
                if len == 9 {
                    return None;
                }
                if len > 10 && digit_at(10) { 8 } else { 10 }
            } else {
                8
            }
        } else {
            10
        }
    } else if chars[4] == 'W' {
        let mut idx = 7;
        while idx < len && digit_at(idx) {
            idx += 1;
        }
        if idx < 9 {
            idx
        } else if idx % 2 == 0 {
            7
        } else {
            8
        }
    } else {
        8
    };
    let date_part: String = chars.get(..sep)?.iter().collect();
    let day = iso_date_part(date_part.as_bytes())?;
    if len > sep {
        let time: String = chars[sep + 1..].iter().collect();
        if !iso_time_ok(time.as_bytes()) {
            return None;
        }
    }
    Some(day)
}

/// `parse_isoformat_date`: digits read in order; reading past the end fails.
fn iso_date_part(b: &[u8]) -> Option<Date> {
    let mut at = 0;
    let digits = |n: usize, at: &mut usize| -> Option<i32> {
        let part = b.get(*at..*at + n)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        *at += n;
        Some(part.iter().fold(0, |v, d| v * 10 + i32::from(d - b'0')))
    };
    let year = digits(4, &mut at)?;
    let dash = b.get(at) == Some(&b'-');
    at += usize::from(dash);
    let found = if b.get(at) == Some(&b'W') {
        at += 1;
        let week = digits(2, &mut at)?;
        let day = if at < b.len() {
            if dash {
                if b.get(at) != Some(&b'-') {
                    return None;
                }
                at += 1;
            }
            digits(1, &mut at)?
        } else {
            1
        };
        if !(1..=9999).contains(&year) {
            return None;
        }
        let weekday = jiff::civil::Weekday::from_monday_one_offset(i8::try_from(day).ok()?).ok()?;
        jiff::civil::ISOWeekDate::new(i16::try_from(year).ok()?, i8::try_from(week).ok()?, weekday)
            .ok()?
            .date()
    } else {
        let month = digits(2, &mut at)?;
        if dash {
            if b.get(at) != Some(&b'-') {
                return None;
            }
            at += 1;
        }
        let day = digits(2, &mut at)?;
        Date::new(
            i16::try_from(year).ok()?,
            i8::try_from(month).ok()?,
            i8::try_from(day).ok()?,
        )
        .ok()?
    };
    (1..=9999).contains(&found.year()).then_some(found)
}

/// `parse_hh_mm_ss_ff` from `start` up to `end`: the values, and whether anything is left.
fn iso_clock(b: &[u8], start: usize, end: usize) -> Option<([u32; 4], bool)> {
    // The C code reads a NUL past the end of the text.
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    let two = |i: usize| -> Option<u32> {
        let (x, y) = (at(i), at(i + 1));
        (x.is_ascii_digit() && y.is_ascii_digit())
            .then(|| u32::from(x - b'0') * 10 + u32::from(y - b'0'))
    };
    let mut vals = [0u32; 4];
    let mut p = start;
    let mut has_sep = true;
    for i in 0..3 {
        vals[i] = two(p)?;
        p += 2;
        let c = at(p);
        p += 1;
        if i == 0 {
            has_sep = c == b':';
        }
        if c == b'.' || c == b',' {
            // A fraction needs a digit after its mark.
            if p >= end {
                return None;
            }
            break;
        } else if p >= end {
            return Some((vals, c != 0));
        } else if !has_sep {
            p -= 1;
        } else if c != b':' {
            return None;
        }
    }
    let to_parse = (end - p).min(6);
    let mut micro = 0u32;
    for k in 0..to_parse {
        let d = at(p + k);
        if !d.is_ascii_digit() {
            return None;
        }
        micro = micro * 10 + u32::from(d - b'0');
    }
    if to_parse == 0 {
        return None;
    }
    micro *= 10u32.pow(u32::try_from(6 - to_parse).unwrap_or(0));
    vals[3] = micro;
    p += to_parse;
    while at(p).is_ascii_digit() {
        p += 1;
    }
    Some((vals, at(p) != 0))
}

/// `parse_isoformat_time`, then the range checks `datetime()` and `timezone()` make.
fn iso_time_ok(b: &[u8]) -> bool {
    let end = b.len();
    let tz = b
        .iter()
        .position(|c| matches!(c, b'Z' | b'+' | b'-'))
        .unwrap_or(end);
    let Some((clock, rest)) = iso_clock(b, 0, tz) else {
        return false;
    };
    if tz == end {
        if rest {
            return false;
        }
    } else if b[tz] == b'Z' {
        // The C code only looks at the byte after `Z`: the end, or a NUL in the text.
        if !matches!(b.get(tz + 1), None | Some(0)) {
            return false;
        }
    } else {
        let Some((offset, rest)) = iso_clock(b, tz + 1, end) else {
            return false;
        };
        if rest {
            return false;
        }
        let micros =
            (i64::from(offset[0]) * 3600 + i64::from(offset[1]) * 60 + i64::from(offset[2]))
                * 1_000_000
                + i64::from(offset[3]);
        if micros >= 86_400_000_000 {
            return false;
        }
    }
    clock[0] < 24 && clock[1] < 60 && clock[2] < 60
}

#[cfg(test)]
mod fromisoformat_tests {
    use super::*;

    #[test]
    fn as_python() {
        let ok = [
            ("2025-04-01", "2025-04-01"),
            ("20250401", "2025-04-01"),
            ("20250401xx", "2025-04-01"),
            ("2025-W01", "2024-12-30"),
            ("2025W011", "2024-12-30"),
            ("2025-W01-1", "2024-12-30"),
            ("2026-W53-1", "2026-12-28"),
        ];
        for (text, want) in ok {
            assert_eq!(
                py_date_fromisoformat(text)
                    .map(|d| d.to_string())
                    .as_deref(),
                Some(want),
                "{text}"
            );
        }
        for text in [
            "2025-W011",
            "2025W01-1",
            "2025-04",
            "2025-4-01",
            "0000-01-01",
            "2025-02-30",
            " 2025-04-01",
            "2025-04-01 ",
            "2025-0401",
            "२०२५-04-01",
            "2025-W53-1",
            "2025W01xx",
            "2025-W01xx",
            "2025-04-0x",
            "2025-04-01T00",
            "2025/04/01",
            "2025-W00-1",
            "2025-W01-8",
            "2025-W01-0",
            "9999-W52-7",
            "",
        ] {
            assert_eq!(py_date_fromisoformat(text), None, "{text}");
        }
    }

    #[test]
    fn datetime_fromisoformat_as_python() {
        let ok = [
            ("2024-01-05X10", "2024-01-05"),
            ("2024-01-05é10:00", "2024-01-05"),
            ("2024-01-05T10:00.5", "2024-01-05"),
            ("2024-01-05T10:00:00:00", "2024-01-05"),
            ("20240105T100000", "2024-01-05"),
            ("2024W011T10", "2024-01-01"),
            ("2024-W01-1-10", "2024-01-01"),
            ("2024-01-05T10:00+0099", "2024-01-05"),
            ("2024-01-05T10:00:-00", "2024-01-05"),
            ("20240105T10000Z", "2024-01-05"),
            ("2024-01-05T10:00:00Z\0", "2024-01-05"),
            ("2024-01-05T10:00:00Z\0x", "2024-01-05"),
            ("2024-01-05T23:59:59,999999é-23:59", "2024-01-05"),
        ];
        for (text, want) in ok {
            assert_eq!(
                py_datetime_fromisoformat(text)
                    .map(|d| d.to_string())
                    .as_deref(),
                Some(want),
                "{text}"
            );
        }
        for text in [
            "2024-01-05T24:00",
            "2024-01-05T10:00+24:00",
            "2024-01-05T1",
            "2024-01-05T",
            "2024-01-05 ",
            "2024-01-05T10:00.Z",
            "2024-01-05T10:00:00Z\u{1}",
            "2024-01-05T10Zx",
            "2024W0110",
            "2024-W53",
            "2024-02-30",
            "0000-01-01",
            "2024-01-05T10:61",
            "202",
        ] {
            assert_eq!(py_datetime_fromisoformat(text), None, "{text}");
        }
    }
}
