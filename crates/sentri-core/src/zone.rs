//! IANA time zones for calendar events: wall-clock time in a zone ↔ UTC
//! instant, with daylight saving time.
//!
//! Instants are stored in UTC; the zone an event was written in is kept
//! next to them so it can be shown and sent back unchanged.

use chrono::{DateTime, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;

/// Why a wall-clock time cannot become an instant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ZoneError {
    #[error("unknown time zone {0:?} (use an IANA name such as America/Lima)")]
    Unknown(String),
    /// Skipped by a daylight saving change (e.g. 02:30 on a spring-forward
    /// night).
    #[error("{time} does not exist in {zone} (daylight saving change)")]
    Nonexistent { time: NaiveDateTime, zone: String },
}

/// The zone named `name` (`America/Lima`, `UTC`).
pub fn parse(name: &str) -> Result<Tz, ZoneError> {
    name.trim()
        .parse::<Tz>()
        .map_err(|_| ZoneError::Unknown(name.trim().to_owned()))
}

/// The instant of `date time` on the wall clocks of `zone`. An ambiguous
/// time (repeated when clocks go back) is its first occurrence.
pub fn instant(date: NaiveDate, time: NaiveTime, zone: &str) -> Result<DateTime<Utc>, ZoneError> {
    let tz = parse(zone)?;
    let local = date.and_time(time);
    match tz.from_local_datetime(&local) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Ok(t.with_timezone(&Utc)),
        LocalResult::None => Err(ZoneError::Nonexistent {
            time: local,
            zone: tz.name().to_owned(),
        }),
    }
}

/// The wall-clock time of `at` in `zone`.
pub fn wall_clock(at: DateTime<Utc>, zone: &str) -> Result<NaiveDateTime, ZoneError> {
    Ok(at.with_timezone(&parse(zone)?).naive_local())
}

/// `at` as RFC 3339 with the offset `zone` has at that moment
/// (`2026-03-29T10:00:00+02:00`), as Google Calendar expects with a
/// `timeZone`.
pub fn rfc3339_in(at: DateTime<Utc>, zone: &str) -> Result<String, ZoneError> {
    Ok(at.with_timezone(&parse(zone)?).to_rfc3339())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn t(h: u32, min: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, min, 0).unwrap()
    }

    #[test]
    fn converts_wall_clock_time_with_daylight_saving() {
        // Lima has no DST: always UTC-5.
        let lima = instant(d(2026, 7, 1), t(18, 0), "America/Lima").unwrap();
        assert_eq!(lima.to_rfc3339(), "2026-07-01T23:00:00+00:00");
        // Madrid: UTC+1 in winter, UTC+2 in summer.
        let winter = instant(d(2026, 1, 15), t(10, 0), "Europe/Madrid").unwrap();
        let summer = instant(d(2026, 7, 15), t(10, 0), "Europe/Madrid").unwrap();
        assert_eq!(winter.to_rfc3339(), "2026-01-15T09:00:00+00:00");
        assert_eq!(summer.to_rfc3339(), "2026-07-15T08:00:00+00:00");
        assert_eq!(
            rfc3339_in(summer, "Europe/Madrid").unwrap(),
            "2026-07-15T10:00:00+02:00"
        );
        assert_eq!(
            wall_clock(summer, "Europe/Madrid").unwrap(),
            d(2026, 7, 15).and_time(t(10, 0))
        );
    }

    #[test]
    fn rejects_skipped_times_and_unknown_zones() {
        // 2026-03-29 02:30 does not exist in Madrid (clocks jump to 03:00).
        assert!(matches!(
            instant(d(2026, 3, 29), t(2, 30), "Europe/Madrid"),
            Err(ZoneError::Nonexistent { .. })
        ));
        // 2026-10-25 02:30 happens twice: the first (summer time) is used.
        let twice = instant(d(2026, 10, 25), t(2, 30), "Europe/Madrid").unwrap();
        assert_eq!(twice.to_rfc3339(), "2026-10-25T00:30:00+00:00");
        assert!(matches!(parse("Mars/Base"), Err(ZoneError::Unknown(_))));
        assert!(parse("UTC").is_ok());
    }

    #[test]
    fn events_crossing_midnight_keep_their_order() {
        let start = instant(d(2026, 12, 31), t(22, 0), "America/Lima").unwrap();
        let end = instant(d(2027, 1, 1), t(2, 0), "America/Lima").unwrap();
        assert_eq!((end - start).num_hours(), 4);
    }
}
