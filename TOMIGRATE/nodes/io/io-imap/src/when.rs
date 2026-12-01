//! Instants as io.imap reads and writes them: `io.take_since`, an RFC 3339 instant in UTC, and
//! the dates IMAP's `SINCE` takes (docs/io/io-imap.md §3).
//!
//! The node takes a mail whose INTERNALDATE (the server's arrival time, in whole seconds) is at or
//! after `io.take_since`. IMAP's `SINCE` compares dates only, in the server's own time zone, so the
//! search asks from the day before the instant's UTC date ([`UtcInstant::coarse_since`]), which no
//! time zone can push a later mail before; the exact cut is the INTERNALDATE's
//! ([`UtcInstant::admits`]).

use std::ops::Range;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// An instant in UTC: seconds since the epoch and the nanoseconds past them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcInstant {
    pub secs: i64,
    pub nanos: u32,
}

impl UtcInstant {
    /// An RFC 3339 instant in UTC: `YYYY-MM-DDTHH:MM:SS`, an optional fraction of a second, and
    /// `Z` (or `+00:00`); `T` and `Z` may be lowercase (RFC 3339 §5.6). Any other offset is
    /// refused, `-00:00` (an unknown offset) among them, as is a leap second.
    pub fn parse_rfc3339(text: &str) -> Result<Self, String> {
        let bytes = text.as_bytes();
        let number = |range: Range<usize>, what: &str| -> Result<u32, String> {
            let digits = bytes
                .get(range.clone())
                .filter(|digits| digits.iter().all(u8::is_ascii_digit))
                .ok_or_else(|| format!("its {what} is not {} digits", range.len()))?;
            Ok(digits
                .iter()
                .fold(0, |value, digit| value * 10 + u32::from(digit - b'0')))
        };
        let mark = |at: usize, expected: &[u8], what: &str| -> Result<(), String> {
            if bytes.get(at).is_some_and(|byte| expected.contains(byte)) {
                Ok(())
            } else {
                Err(format!("{what} is missing"))
            }
        };
        let year = number(0..4, "year")?;
        mark(4, b"-", "the '-' after the year")?;
        let month = number(5..7, "month")?;
        mark(7, b"-", "the '-' after the month")?;
        let day = number(8..10, "day")?;
        mark(10, b"Tt", "the 'T' between the date and the time")?;
        let hour = number(11..13, "hour")?;
        mark(13, b":", "the ':' after the hour")?;
        let minute = number(14..16, "minute")?;
        mark(16, b":", "the ':' after the minute")?;
        let second = number(17..19, "second")?;

        let mut rest = text.get(19..).unwrap_or_default();
        let mut nanos = 0u32;
        if let Some(fraction) = rest.strip_prefix('.') {
            let digits = fraction
                .find(|ch: char| !ch.is_ascii_digit())
                .unwrap_or(fraction.len());
            if digits == 0 {
                return Err("its fraction of a second has no digits".to_string());
            }
            let kept = &fraction[..digits.min(9)];
            nanos = format!("{kept:0<9}")
                .parse()
                .map_err(|_| "its fraction of a second does not read".to_string())?;
            rest = &fraction[digits..];
        }
        match rest {
            "Z" | "z" | "+00:00" => {}
            "-00:00" => return Err("-00:00 says its offset is unknown; write Z".to_string()),
            "" => return Err("it names no offset; write Z".to_string()),
            other => return Err(format!("its offset {other:?} is not UTC; write Z")),
        }

        if !(1..=12).contains(&month) {
            return Err(format!("month {month} does not exist"));
        }
        if day == 0 || day > days_in_month(i64::from(year), month) {
            return Err(format!("{year:04}-{month:02} has no day {day}"));
        }
        if hour > 23 || minute > 59 || second > 59 {
            return Err(format!(
                "{hour:02}:{minute:02}:{second:02} is no time of day"
            ));
        }
        let days = days_from_civil(i64::from(year), month, day);
        Ok(Self {
            secs: days * 86_400
                + i64::from(hour) * 3_600
                + i64::from(minute) * 60
                + i64::from(second),
            nanos,
        })
    }

    /// The instant as RFC 3339 writes it in UTC: `YYYY-MM-DDTHH:MM:SS`, its fraction without
    /// trailing zeros when it has one, and `Z`.
    pub fn to_rfc3339(self) -> String {
        let (year, month, day) = civil_from_days(self.secs.div_euclid(86_400));
        let seconds_of_day = self.secs.rem_euclid(86_400);
        let mut text = format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
            seconds_of_day / 3_600,
            seconds_of_day / 60 % 60,
            seconds_of_day % 60
        );
        if self.nanos > 0 {
            let fraction = format!("{:09}", self.nanos);
            text.push('.');
            text.push_str(fraction.trim_end_matches('0'));
        }
        text.push('Z');
        text
    }

    /// Whether a mail that arrived at `secs` (its INTERNALDATE, whole seconds) is at or after this
    /// instant.
    pub fn admits(self, secs: i64) -> bool {
        (secs, 0) >= (self.secs, self.nanos)
    }

    /// The coarse filter's date: the day before this instant's UTC date, as IMAP's `SINCE` takes
    /// it. A server compares the dates of its own time zone, which may put a mail of the instant's
    /// day on the day before; never two days before.
    pub fn coarse_since(self) -> String {
        imap_day(self.secs - 86_400)
    }
}

/// Whether the node takes a mail that arrived at `internal_secs` (None when the server named no
/// INTERNALDATE), under `take_since`: every mail the search found, without one; with one, the
/// mails at or after it, and a mail whose arrival is not known.
pub fn takes(take_since: Option<UtcInstant>, internal_secs: Option<i64>) -> bool {
    match (take_since, internal_secs) {
        (Some(bound), Some(secs)) => bound.admits(secs),
        _ => true,
    }
}

/// The UTC date of `secs`, as IMAP's `SINCE` takes it (`21-Nov-2026`).
pub fn imap_day(secs: i64) -> String {
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    format!("{day}-{}-{year}", MONTHS[(month - 1) as usize])
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(year) => 29,
        _ => 28,
    }
}

/// Days since the epoch of a civil date (Howard Hinnant's days_from_civil).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = i64::from(month);
    let day_of_year =
        (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date of a day since the epoch (Howard Hinnant's civil_from_days).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-28T14:02:11Z.
    const AT: i64 = 1_795_874_531;

    #[test]
    fn an_rfc3339_instant_in_utc_reads_and_is_written_back_canonically() {
        for (text, secs, nanos, canonical) in [
            ("2026-11-28T14:02:11Z", AT, 0, "2026-11-28T14:02:11Z"),
            ("2026-11-28t14:02:11z", AT, 0, "2026-11-28T14:02:11Z"),
            ("2026-11-28T14:02:11+00:00", AT, 0, "2026-11-28T14:02:11Z"),
            (
                "2026-11-28T14:02:11.500Z",
                AT,
                500_000_000,
                "2026-11-28T14:02:11.5Z",
            ),
            (
                "2026-11-28T14:02:11.123456789123Z",
                AT,
                123_456_789,
                "2026-11-28T14:02:11.123456789Z",
            ),
            ("1970-01-01T00:00:00Z", 0, 0, "1970-01-01T00:00:00Z"),
            (
                "2000-02-29T00:00:00Z",
                951_782_400,
                0,
                "2000-02-29T00:00:00Z",
            ),
        ] {
            let instant = UtcInstant::parse_rfc3339(text).unwrap();
            assert_eq!((instant.secs, instant.nanos), (secs, nanos), "{text}");
            assert_eq!(instant.to_rfc3339(), canonical, "{text}");
        }
    }

    #[test]
    fn anything_but_an_rfc3339_instant_in_utc_is_refused() {
        for (text, why) in [
            ("2026-11-28T14:02:11", "names no offset"),
            ("2026-11-28T14:02:11+02:00", "is not UTC"),
            ("2026-11-28T11:02:11-03:00", "is not UTC"),
            ("2026-11-28T14:02:11-00:00", "unknown"),
            ("2026-11-28", "'T'"),
            ("2026-11-28 14:02:11Z", "'T'"),
            ("2026-02-29T00:00:00Z", "has no day 29"),
            ("2026-13-01T00:00:00Z", "month 13"),
            ("2026-11-28T24:00:00Z", "no time of day"),
            ("2026-11-28T23:59:60Z", "no time of day"),
            ("2026-11-28T14:02:11.Z", "no digits"),
            ("26-11-28T14:02:11Z", "year"),
            ("Sat, 28 Nov 2026 14:02:11 +0000", "year"),
            ("", "year"),
        ] {
            let error = UtcInstant::parse_rfc3339(text).unwrap_err();
            assert!(error.contains(why), "{text:?}: {error}");
        }
    }

    #[test]
    fn a_mail_is_taken_at_or_after_the_instant_to_the_second() {
        let bound = UtcInstant::parse_rfc3339("2026-11-28T14:02:11Z").unwrap();
        assert!(!bound.admits(AT - 86_400), "a day before");
        assert!(!bound.admits(AT - 1), "a second before");
        assert!(bound.admits(AT), "at the instant");
        assert!(bound.admits(AT + 1), "a second after");

        // INTERNALDATE has whole seconds: a fraction puts the cut at the next one.
        let half = UtcInstant::parse_rfc3339("2026-11-28T14:02:11.5Z").unwrap();
        assert!(!half.admits(AT));
        assert!(half.admits(AT + 1));

        // Without io.take_since every mail the search found is taken; with it, one with no
        // INTERNALDATE too.
        assert!(takes(None, Some(AT - 86_400 * 30)));
        assert!(takes(Some(bound), None));
        assert!(!takes(Some(bound), Some(AT - 1)));
        assert!(takes(Some(bound), Some(AT)));
    }

    #[test]
    fn the_coarse_filter_asks_from_the_day_before() {
        assert_eq!(imap_day(AT), "28-Nov-2026");
        let early = UtcInstant::parse_rfc3339("2026-11-28T00:30:00Z").unwrap();
        let late = UtcInstant::parse_rfc3339("2026-11-28T23:30:00Z").unwrap();
        assert_eq!(early.coarse_since(), "27-Nov-2026");
        assert_eq!(late.coarse_since(), "27-Nov-2026");
        let first = UtcInstant::parse_rfc3339("2026-03-01T08:00:00Z").unwrap();
        assert_eq!(first.coarse_since(), "28-Feb-2026");
        let new_year = UtcInstant::parse_rfc3339("2027-01-01T00:00:00Z").unwrap();
        assert_eq!(new_year.coarse_since(), "31-Dec-2026");
    }
}
