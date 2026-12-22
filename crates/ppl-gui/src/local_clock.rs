//! The Native calculator's wall clock: the computer's local date and time,
//! daylight saving included. The status bar and programs (`DATE`, `TIME`)
//! both read it here, so they always agree. The firmware engine keeps its
//! own time.
use jiff::{Timestamp, tz::TimeZone};
use std::time::SystemTime;

/// `(year, month, day, hour, minute, second)`, as `ppl_vm::Host::local_time`.
pub type CivilTime = (i64, i64, i64, i64, i64, f64);

/// Now, in the computer's time zone.
pub fn now() -> CivilTime {
    civil(SystemTime::now(), &system_zone())
}

/// `HH:MM`, as the calculator's status bar shows it.
pub fn status_text((_, _, _, hour, minute, _): CivilTime) -> String {
    format!("{hour:02}:{minute:02}")
}

/// The computer's time zone; UTC, with one warning, when it is unknown.
fn system_zone() -> TimeZone {
    static WARNING: std::sync::Once = std::sync::Once::new();
    TimeZone::try_system().unwrap_or_else(|error| {
        WARNING.call_once(|| {
            tracing::warn!("the calculator's clock shows UTC: no system time zone: {error}")
        });
        TimeZone::UTC
    })
}

fn civil(time: SystemTime, zone: &TimeZone) -> CivilTime {
    let time = zone.to_datetime(Timestamp::try_from(time).unwrap_or_default());
    (
        time.year().into(),
        time.month().into(),
        time.day().into(),
        time.hour().into(),
        time.minute().into(),
        f64::from(time.second()) + f64::from(time.subsec_nanosecond()) / 1e9,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn at(zone: &str, utc: &str) -> CivilTime {
        let time = SystemTime::try_from(utc.parse::<Timestamp>().unwrap()).unwrap();
        civil(time, &TimeZone::get(zone).unwrap())
    }

    #[test]
    fn the_epoch_and_fractions_of_a_second() {
        assert_eq!(civil(UNIX_EPOCH, &TimeZone::UTC), (1970, 1, 1, 0, 0, 0.0));
        let half = UNIX_EPOCH + Duration::from_millis(61_500);
        assert_eq!(civil(half, &TimeZone::UTC), (1970, 1, 1, 0, 1, 1.5));
    }

    #[test]
    fn zones_with_and_without_daylight_saving() {
        for (zone, utc, local) in [
            (
                "America/New_York",
                "2026-01-15T12:00:00Z",
                (2026, 1, 15, 7, 0, 0.0),
            ),
            (
                "America/New_York",
                "2026-07-15T12:00:00Z",
                (2026, 7, 15, 8, 0, 0.0),
            ),
            (
                "Africa/Johannesburg",
                "2026-01-15T12:00:00Z",
                (2026, 1, 15, 14, 0, 0.0),
            ),
            (
                "Africa/Johannesburg",
                "2026-07-15T12:00:00Z",
                (2026, 7, 15, 14, 0, 0.0),
            ),
            // A half-hour offset that also crosses into the next year.
            (
                "Asia/Kolkata",
                "2026-12-31T20:15:30Z",
                (2027, 1, 1, 1, 45, 30.0),
            ),
        ] {
            assert_eq!(at(zone, utc), local, "{zone} {utc}");
        }
    }

    #[test]
    fn the_clock_jumps_when_daylight_saving_starts_and_ends() {
        let clock = |utc| status_text(at("America/New_York", utc));
        // 8 March 2026: 01:59 is followed by 03:00.
        assert_eq!(clock("2026-03-08T06:59:59Z"), "01:59");
        assert_eq!(clock("2026-03-08T07:00:00Z"), "03:00");
        // 1 November 2026: 01:59 is followed by 01:00.
        assert_eq!(clock("2026-11-01T05:59:59Z"), "01:59");
        assert_eq!(clock("2026-11-01T06:00:00Z"), "01:00");
    }
}
