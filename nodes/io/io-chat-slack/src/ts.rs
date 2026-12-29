//! A Slack message's `ts`: its id in its conversation, and its time (docs/io/io-slack-v1.md §3).
//! The node keeps it as Slack wrote it, to give it back in a call, and orders it as a number.

use std::cmp::Ordering;

/// `1700000000.000100`: the seconds, a dot, and the digits that tell one second's messages apart.
#[derive(Debug, Clone)]
pub struct Ts {
    raw: String,
    secs: u64,
    /// The digits after the dot, as billionths of a second.
    part: u64,
}

impl Ts {
    /// One as Slack writes it. None for anything else.
    pub fn read(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let (secs, part) = raw.split_once('.')?;
        let digits =
            |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        if !digits(secs) || !digits(part) || part.len() > 9 {
            return None;
        }
        let mut billionths = part.to_string();
        while billionths.len() < 9 {
            billionths.push('0');
        }
        Some(Self {
            raw: raw.to_string(),
            secs: secs.parse().ok()?,
            part: billionths.parse().ok()?,
        })
    }

    /// The start of a second, for a time that is no message's.
    pub fn at_second(secs: u64) -> Self {
        Self {
            raw: format!("{secs}.000000"),
            secs,
            part: 0,
        }
    }

    /// As Slack wrote it.
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Its second, since 1970.
    pub fn secs(&self) -> u64 {
        self.secs
    }

    /// Its time, in UTC, as RFC 3339 writes it to the second.
    pub fn utc(&self) -> String {
        let days = self.secs / 86_400;
        let rest = self.secs % 86_400;
        // The civil date of a day's count, by eras of 400 years that start on a 1st of March.
        let shifted = days + 719_468;
        let era = shifted / 146_097;
        let day_of_era = shifted % 146_097;
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_from_march = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
        let month = if month_from_march < 10 {
            month_from_march + 3
        } else {
            month_from_march - 9
        };
        let year = year_of_era + era * 400 + u64::from(month <= 2);
        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            rest / 3_600,
            rest % 3_600 / 60,
            rest % 60
        )
    }
}

impl PartialEq for Ts {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Ts {}

impl PartialOrd for Ts {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ts {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.secs, self.part).cmp(&(other.secs, other.part))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(raw: &str) -> Ts {
        Ts::read(raw).expect("a ts")
    }

    #[test]
    fn a_ts_is_kept_as_written_and_ordered_as_a_number() {
        let first = ts("1700000000.000100");
        assert_eq!(first.as_str(), "1700000000.000100");
        assert_eq!(first.secs(), 1_700_000_000);
        assert!(first < ts("1700000000.000200"));
        assert!(
            ts("999999999.999999") < first,
            "by its number, not by its text"
        );
        assert_eq!(ts(" 1700000000.5 "), ts("1700000000.500000"));
        assert!(Ts::at_second(1_700_000_000) < first);
        assert_eq!(Ts::at_second(7).as_str(), "7.000000");
    }

    #[test]
    fn what_is_no_ts_is_not_read() {
        for raw in [
            "",
            "1700000000",
            ".000100",
            "1700000000.",
            "17e8.000100",
            "1700000000.0001000000",
            "D0123/1700000000.000100",
            "-1.000100",
        ] {
            assert!(Ts::read(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn its_time_is_written_in_utc() {
        for (secs, utc) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_700_000_000, "2023-11-14T22:13:20Z"),
            (1_709_251_199, "2024-02-29T23:59:59Z"),
            (1_767_225_600, "2026-01-01T00:00:00Z"),
            (1_798_761_599, "2026-12-31T23:59:59Z"),
            (4_102_444_800, "2100-01-01T00:00:00Z"),
        ] {
            assert_eq!(Ts::at_second(secs).utc(), utc);
        }
        assert_eq!(ts("1700000000.000100").utc(), "2023-11-14T22:13:20Z");
    }
}
