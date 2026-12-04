//! A Digital Executive's time (docs/digital-executive-v1-tasks.md §2): the zone its conscious
//! writes dates in and reads the time in.
//!
//! - **The zone is the ED's own:** its conscious's personality `timezone`, an IANA name, which the
//!   node hands to its store (`OwnFiles::set_zone`) and hands again when its definition changes. One
//!   that is no IANA name, or none, is UTC, written `(UTC)`, and the node WARNs.
//! - **A date carries its zone:** `2026-11-30 12:25 (America/Argentina/Buenos_Aires)`, so the agent
//!   never takes one zone for another (`EdZone::stamp`).
//! - **No call per turn:** `chrono-tz` compiles the IANA database into the binary (§2.3), so neither
//!   the turn's time (`EdZone::now_line`) nor a task's due time depends on SY.timer.

use std::fmt;

use chrono::{
    DateTime, Datelike as _, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone as _,
    Timelike as _, Utc, Weekday,
};
use chrono_tz::Tz;

/// The zone an ED's dates are written in: its personality's IANA zone, or UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EdZone(Option<Tz>);

impl EdZone {
    /// UTC: the zone of an ED whose personality names none, or one that is no IANA name, and the
    /// zone of a store the node has not handed one to yet.
    pub const UTC: EdZone = EdZone(None);

    /// The zone `timezone` names, trimmed: an IANA name as the database spells it
    /// (`America/Argentina/Buenos_Aires`, `UTC`). Why not, for none or for a name that is no IANA
    /// zone: its dates are then UTC's.
    pub fn named(timezone: Option<&str>) -> Result<EdZone, String> {
        let Some(name) = timezone.map(str::trim).filter(|name| !name.is_empty()) else {
            return Err("the ED's personality names no timezone".to_string());
        };
        name.parse::<Tz>()
            .map(|tz| EdZone(Some(tz)))
            .map_err(|_| format!("{name:?} is no IANA zone name"))
    }

    /// Whether `name` is a zone exactly as the IANA database spells it: `Europe/Madrid`, `UTC`, or
    /// an old name the database keeps as a link, such as `America/Buenos_Aires`; in the database's
    /// case, with no white space around it. What a person's document and the plain ED's blank take
    /// as a zone (docs/digital-executive-v1-cloud-asks.md §1.4), so whatever they hold `named`
    /// reads.
    pub fn is_iana_name(name: &str) -> bool {
        name.trim() == name && name.parse::<Tz>().is_ok()
    }

    /// Its name, as a date is written with it: the IANA name, or `UTC`.
    pub fn name(self) -> &'static str {
        self.0.map_or("UTC", |tz| tz.name())
    }

    /// The wall clock in the zone at `at`.
    fn local(self, at: DateTime<Utc>) -> NaiveDateTime {
        match self.0 {
            Some(tz) => at.with_timezone(&tz).naive_local(),
            None => at.naive_utc(),
        }
    }

    /// `at` in the zone, to the minute: `2026-11-30 12:25`.
    pub fn date_time(self, at: DateTime<Utc>) -> String {
        let local = self.local(at);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            local.year(),
            local.month(),
            local.day(),
            local.hour(),
            local.minute()
        )
    }

    /// `at` in the zone with its weekday, as a task's template writes it: `Mon 2026-11-30 12:25`.
    pub fn day_date_time(self, at: DateTime<Utc>) -> String {
        format!(
            "{} {}",
            short_weekday(self.local(at).weekday()),
            self.date_time(at)
        )
    }

    /// `at` with the zone beside it, as EVENTS.md is dated (§2.1):
    /// `2026-11-30 12:25 (America/Argentina/Buenos_Aires)`, or `2026-11-30 15:25 (UTC)`.
    pub fn stamp(self, at: DateTime<Utc>) -> String {
        format!("{} ({})", self.date_time(at), self.name())
    }

    /// The line of the time now that starts a confirmed ED's MEMORY.md block (§2.2), the weekday in
    /// English: `Now: Monday 2026-11-30 12:25 (America/Argentina/Buenos_Aires).`
    pub fn now_line(self, now: DateTime<Utc>) -> String {
        format!(
            "Now: {} {} ({}).",
            long_weekday(self.local(now).weekday()),
            self.date_time(now),
            self.name()
        )
    }

    /// The instant `text` names, `YYYY-MM-DD HH:MM` on the zone's wall clock, as a task's `due` is
    /// written (§3.2). A time the clock passes twice, as it turns back, is its first; one the clock
    /// skips, as it moves forward, is no instant (`LocalTimeError::Skipped`).
    pub fn instant_of(self, text: &str) -> Result<DateTime<Utc>, LocalTimeError> {
        let local = parse_local(text)?;
        let Some(tz) = self.0 else {
            return Ok(Utc.from_utc_datetime(&local));
        };
        match tz.from_local_datetime(&local) {
            LocalResult::Single(at) => Ok(at.with_timezone(&Utc)),
            LocalResult::Ambiguous(first, _) => Ok(first.with_timezone(&Utc)),
            LocalResult::None => Err(LocalTimeError::Skipped),
        }
    }
}

/// Why a text names no instant on a zone's wall clock (`EdZone::instant_of`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalTimeError {
    /// It is not written `YYYY-MM-DD HH:MM`.
    Malformed,
    /// It is written so, and no such date or time exists: a February 30th, a 25:00.
    NoSuchTime,
    /// The zone's clock skips it at a change of time.
    Skipped,
}

impl fmt::Display for LocalTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LocalTimeError::Malformed => "it is not written YYYY-MM-DD HH:MM",
            LocalTimeError::NoSuchTime => "no such date and time exists",
            LocalTimeError::Skipped => "the zone's clock skips that time at a change of time",
        })
    }
}

/// `text`, trimmed, as `YYYY-MM-DD HH:MM`: four digits, two, two, a space, two and two, with the
/// separators in their places and nothing else.
fn parse_local(text: &str) -> Result<NaiveDateTime, LocalTimeError> {
    let text = text.trim();
    let shaped = text.len() == 16
        && text.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            10 => byte == b' ',
            13 => byte == b':',
            _ => byte.is_ascii_digit(),
        });
    if !shaped {
        return Err(LocalTimeError::Malformed);
    }
    let number = |from: usize, to: usize| {
        text[from..to]
            .parse::<u32>()
            .map_err(|_| LocalTimeError::Malformed)
    };
    let year = i32::try_from(number(0, 4)?).map_err(|_| LocalTimeError::Malformed)?;
    let date = NaiveDate::from_ymd_opt(year, number(5, 7)?, number(8, 10)?)
        .ok_or(LocalTimeError::NoSuchTime)?;
    let time = NaiveTime::from_hms_opt(number(11, 13)?, number(14, 16)?, 0)
        .ok_or(LocalTimeError::NoSuchTime)?;
    Ok(date.and_time(time))
}

/// A weekday's name in English, as a task's template writes it: `Mon`.
fn short_weekday(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "Mon",
        Weekday::Tue => "Tue",
        Weekday::Wed => "Wed",
        Weekday::Thu => "Thu",
        Weekday::Fri => "Fri",
        Weekday::Sat => "Sat",
        Weekday::Sun => "Sun",
    }
}

/// A weekday's whole name in English, as the line of the time now writes it: `Monday`.
fn long_weekday(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUENOS_AIRES: &str = "America/Argentina/Buenos_Aires";

    fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, hour, minute, second)
            .unwrap()
    }

    fn zone(name: &str) -> EdZone {
        EdZone::named(Some(name)).expect("an IANA zone")
    }

    /// §2.1: an IANA name is the ED's zone, as the database spells it; none, or one that is no IANA
    /// name, is UTC, with why.
    #[test]
    fn a_zone_is_an_iana_name_or_utc_with_why() {
        assert_eq!(zone(BUENOS_AIRES).name(), BUENOS_AIRES);
        assert_eq!(zone(&format!("  {BUENOS_AIRES} ")).name(), BUENOS_AIRES);
        assert_eq!(zone("UTC").name(), "UTC");
        assert_eq!(zone("Europe/Madrid").name(), "Europe/Madrid");
        assert_eq!(EdZone::UTC.name(), "UTC");
        assert_eq!(EdZone::default(), EdZone::UTC);
        for (named, said) in [
            (None, "names no timezone"),
            (Some("  "), "names no timezone"),
            (
                Some("Mars/Olympus"),
                "\"Mars/Olympus\" is no IANA zone name",
            ),
            (
                Some("america/argentina/buenos_aires"),
                "is no IANA zone name",
            ),
            (Some("-03:00"), "is no IANA zone name"),
        ] {
            let why = EdZone::named(named).expect_err("UTC");
            assert!(why.contains(said), "{named:?}: {why}");
        }
    }

    /// The zone a person's document and the plain ED's blank take (docs/digital-executive-v1-cloud-
    /// asks.md §1.4): a name as the database spells it, its old names kept as links among them, and
    /// each one `named` reads.
    #[test]
    fn an_iana_name_is_a_zone_as_the_database_spells_it() {
        for name in [BUENOS_AIRES, "America/Buenos_Aires", "Europe/Madrid", "UTC"] {
            assert!(EdZone::is_iana_name(name), "{name}");
            assert_eq!(zone(name).name(), name);
        }
        for name in [
            "",
            " ",
            "Europe/Madrid ",
            " UTC",
            "Europe/Madrid\n",
            "europe/madrid",
            "Mars/Olympus",
            "-03:00",
        ] {
            assert!(!EdZone::is_iana_name(name), "{name:?}");
        }
    }

    /// §2.1: a date is the zone's wall clock to the minute with the zone beside it, so a company's
    /// evening is never read as the next day.
    #[test]
    fn a_stamp_is_the_zones_wall_clock_with_its_name() {
        let late_evening = utc(2026, 12, 1, 2, 59, 59);
        assert_eq!(
            zone(BUENOS_AIRES).stamp(late_evening),
            "2026-11-30 23:59 (America/Argentina/Buenos_Aires)"
        );
        assert_eq!(EdZone::UTC.stamp(late_evening), "2026-12-01 02:59 (UTC)");
        assert_eq!(
            zone("Asia/Kolkata").stamp(late_evening),
            "2026-12-01 08:29 (Asia/Kolkata)"
        );
    }

    /// §2.2: the time now, its weekday in English, in the ED's zone.
    #[test]
    fn the_line_of_the_time_now_names_the_weekday_in_english() {
        let now = utc(2026, 11, 30, 15, 25, 41);
        assert_eq!(
            zone(BUENOS_AIRES).now_line(now),
            "Now: Monday 2026-11-30 12:25 (America/Argentina/Buenos_Aires)."
        );
        assert_eq!(
            EdZone::UTC.now_line(utc(2026, 12, 6, 0, 1, 0)),
            "Now: Sunday 2026-12-06 00:01 (UTC)."
        );
        // Midnight in UTC is still the evening before in Buenos Aires.
        assert_eq!(
            zone(BUENOS_AIRES).now_line(utc(2026, 12, 5, 1, 0, 0)),
            "Now: Friday 2026-12-04 22:00 (America/Argentina/Buenos_Aires)."
        );
        assert_eq!(
            zone(BUENOS_AIRES).day_date_time(utc(2026, 12, 4, 12, 0, 0)),
            "Fri 2026-12-04 09:00"
        );
    }

    /// §3.2: a due time is read on the zone's wall clock.
    #[test]
    fn a_due_time_is_read_in_the_zone() {
        assert_eq!(
            zone(BUENOS_AIRES).instant_of("2026-12-04 09:00"),
            Ok(utc(2026, 12, 4, 12, 0, 0))
        );
        assert_eq!(
            EdZone::UTC.instant_of(" 2026-12-04 09:00\n"),
            Ok(utc(2026, 12, 4, 9, 0, 0))
        );
        // Madrid in winter is an hour ahead of UTC, and two in summer.
        assert_eq!(
            zone("Europe/Madrid").instant_of("2027-01-15 10:30"),
            Ok(utc(2027, 1, 15, 9, 30, 0))
        );
        assert_eq!(
            zone("Europe/Madrid").instant_of("2027-07-15 10:30"),
            Ok(utc(2027, 7, 15, 8, 30, 0))
        );
    }

    /// §3.3 `invalid_due`: a text that is not `YYYY-MM-DD HH:MM`, a date or a time that does not
    /// exist, and a time the zone's clock skips when it moves forward; a time it passes twice, as it
    /// turns back, is its first.
    #[test]
    fn a_due_time_that_is_none_is_said_why() {
        let new_york = zone("America/New_York");
        for malformed in [
            "",
            "2026-12-04",
            "2026-12-04T09:00",
            "2026-12-4 09:00",
            "2026-12-04 9:00",
            "04/12/2026 09:00",
            "2026-12-04 09:00:00",
            "tomorrow at 9",
        ] {
            assert_eq!(
                new_york.instant_of(malformed),
                Err(LocalTimeError::Malformed),
                "{malformed:?}"
            );
        }
        for impossible in [
            "2026-02-29 09:00",
            "2026-13-01 09:00",
            "2026-12-04 24:00",
            "2026-12-04 09:60",
        ] {
            assert_eq!(
                new_york.instant_of(impossible),
                Err(LocalTimeError::NoSuchTime),
                "{impossible}"
            );
        }
        // On 2026-03-08 New York's clock goes from 02:00 to 03:00: 02:30 is never on it.
        assert_eq!(
            new_york.instant_of("2026-03-08 02:30"),
            Err(LocalTimeError::Skipped)
        );
        assert_eq!(
            zone("Europe/Madrid").instant_of("2026-03-29 02:30"),
            Err(LocalTimeError::Skipped)
        );
        // On 2026-11-01 it goes from 02:00 back to 01:00: 01:30 comes twice, and the first counts.
        assert_eq!(
            new_york.instant_of("2026-11-01 01:30"),
            Ok(utc(2026, 11, 1, 5, 30, 0))
        );
        assert_eq!(
            LocalTimeError::Skipped.to_string(),
            "the zone's clock skips that time at a change of time"
        );
    }
}
