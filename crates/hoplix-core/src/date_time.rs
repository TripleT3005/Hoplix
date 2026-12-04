use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

// Constants

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const LEAP_SECOND: i64 = 60;

// Conversion

pub fn unix_seconds(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX),
        Err(error) => -i64::try_from(error.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

pub fn system_time(seconds: i64) -> Option<SystemTime> {
    match u64::try_from(seconds) {
        Ok(seconds) => UNIX_EPOCH.checked_add(Duration::from_secs(seconds)),
        Err(_) => UNIX_EPOCH.checked_sub(Duration::from_secs(seconds.unsigned_abs())),
    }
}

pub fn utc(seconds: i64) -> Option<DateTime> {
    let timestamp = Timestamp::from_second(seconds).ok()?;
    Some(TimeZone::UTC.to_datetime(timestamp))
}

pub fn format_utc(seconds: i64, pattern: &str) -> Option<String> {
    let timestamp = Timestamp::from_second(seconds).ok()?;
    Some(timestamp.strftime(pattern).to_string())
}

pub(crate) fn seconds_from_utc(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
) -> Option<i64> {
    // Servers may report a leap second; it counts as the first second of the next minute.
    let leap = i64::from(second == LEAP_SECOND);
    let time = DateTime::new(
        i16::try_from(year).ok()?,
        i8::try_from(month).ok()?,
        i8::try_from(day).ok()?,
        i8::try_from(hour).ok()?,
        i8::try_from(minute).ok()?,
        i8::try_from(second - leap).ok()?,
        0,
    )
    .ok()?;
    let timestamp = TimeZone::UTC.to_timestamp(time).ok()?;
    Some(timestamp.as_second() + leap)
}

// Parsing

pub(crate) fn parse_iso8601(text: &str) -> Option<i64> {
    let (date, time) = text.trim().split_once('T')?;
    let mut date_parts = date.split('-').map(|part| part.parse::<i64>().ok());
    let year = date_parts.next()??;
    let month = date_parts.next()??;
    let day = date_parts.next()??;
    if date_parts.next().is_some() {
        return None;
    }
    let time = time.strip_suffix('Z').unwrap_or(time);
    let (hour, minute, second) = parse_clock(time.split(['.', '+']).next()?)?;
    seconds_from_utc(year, month, day, hour, minute, second)
}

pub(crate) fn parse_http_date(text: &str) -> Option<i64> {
    let mut month = None;
    let mut day = None;
    let mut year = None;
    let mut clock = None;
    for token in text
        .split([' ', ',', '-'])
        .filter(|token| !token.is_empty())
    {
        let lower = token.to_ascii_lowercase();
        let alphabetic = lower.len() >= 3 && lower.bytes().all(|byte| byte.is_ascii_alphabetic());
        if alphabetic && let Some(index) = MONTHS.iter().position(|name| lower.starts_with(name)) {
            month.get_or_insert(i64::try_from(index).ok()? + 1);
        } else if token.contains(':') {
            clock.get_or_insert(parse_clock(token)?);
        } else if token.bytes().all(|byte| byte.is_ascii_digit()) {
            let value: i64 = token.parse().ok()?;
            match token.len() {
                1 | 2 if day.is_none() => day = Some(value),
                // RFC 850 dates have two-digit years.
                2 => {
                    year = Some(if value < 70 {
                        2000 + value
                    } else {
                        1900 + value
                    })
                }
                4 => year = Some(value),
                _ => return None,
            }
        }
    }
    let (hour, minute, second) = clock?;
    seconds_from_utc(year?, month?, day?, hour, minute, second)
}

fn parse_clock(token: &str) -> Option<(i64, i64, i64)> {
    let mut parts = token.split(':').map(|part| part.parse::<i64>().ok());
    let hour = parts.next()??;
    let minute = parts.next()??;
    let second = parts.next().unwrap_or(Some(0))?;
    let valid = parts.next().is_none()
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..=LEAP_SECOND).contains(&second);
    valid.then_some((hour, minute, second))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARCH_15: i64 = 1_773_579_600;

    #[test]
    fn iso_dates_parse() {
        assert_eq!(parse_iso8601("2026-03-15T13:00:00.000Z"), Some(MARCH_15));
        assert_eq!(parse_iso8601("2026-03-15T13:00:00Z"), Some(MARCH_15));
        assert_eq!(parse_iso8601("2026-03-15T13:00:00"), Some(MARCH_15));
        for text in [
            "",
            "2026-13-15T13:00:00Z",
            "2026-02-30T13:00:00Z",
            "2026-03-15",
            "2026-03-15T25:00:00Z",
            "2026-03-15-01T13:00:00Z",
        ] {
            assert_eq!(parse_iso8601(text), None, "{text}");
        }
    }

    #[test]
    fn http_dates_parse() {
        for text in [
            "Sun, 15 Mar 2026 13:00:00 GMT",
            "15 Mar 2026 13:00:00 GMT",
            "Sunday, 15-Mar-26 13:00:00 GMT",
            "Sun Mar 15 13:00:00 2026",
        ] {
            assert_eq!(parse_http_date(text), Some(MARCH_15), "{text}");
        }
        assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(
            parse_http_date("Sun, 29 Feb 2004 23:59:59 GMT"),
            Some(1_078_099_199)
        );
        assert_eq!(parse_http_date("Wed, 31 Dec 1969 23:59:59 GMT"), Some(-1));
        assert_eq!(
            parse_http_date("Sun, 15 Mar 2026 12:59:60 GMT"),
            Some(MARCH_15)
        );
    }

    #[test]
    fn broken_http_dates_are_ignored() {
        for text in [
            "",
            "yesterday",
            "Sun, 15 Mar 2026",
            "Sun, 32 Mar 2026 13:00:00 GMT",
            "Sun, 15 Foo 2026 13:00:00 GMT",
            "Sun, 15 Mar 2026 25:00:00 GMT",
            "Sun, 15 Mar 2026 13:00:xx GMT",
        ] {
            assert_eq!(parse_http_date(text), None, "{text}");
        }
    }

    #[test]
    fn utc_fields_and_formats() {
        let check = |seconds, expected: (i16, i8, i8, i8, i8, i8)| {
            let time = utc(seconds).expect("in range");
            assert_eq!(
                (
                    time.year(),
                    time.month(),
                    time.day(),
                    time.hour(),
                    time.minute(),
                    time.second()
                ),
                expected,
                "{seconds}"
            );
        };
        check(0, (1970, 1, 1, 0, 0, 0));
        check(951_782_400, (2000, 2, 29, 0, 0, 0));
        check(-1, (1969, 12, 31, 23, 59, 59));
        check(4_102_444_800, (2100, 1, 1, 0, 0, 0));
        assert_eq!(
            format_utc(MARCH_15 + 59, "%Y%m%dT%H%M%SZ").as_deref(),
            Some("20260315T130059Z")
        );
        assert_eq!(utc(i64::MAX), None);
    }

    #[test]
    fn system_times_round_trip() {
        for seconds in [-86_400, -1, 0, MARCH_15] {
            let time = system_time(seconds).expect("in range");
            assert_eq!(unix_seconds(time), seconds);
        }
    }
}
