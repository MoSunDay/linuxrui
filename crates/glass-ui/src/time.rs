//! Local system timezone clock formatting (via `libc::localtime_r`) plus explicit UTC mode.

/// Decomposed calendar + clock instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockParts {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 = Sunday .. 6 = Saturday.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub is_utc: bool,
}

/// Convert Unix epoch seconds to UTC [`ClockParts`] (pure, deterministic).
pub fn utc_parts(unix_secs: u64) -> ClockParts {
    let secs = (unix_secs % 86_400) as u32;
    let days = (unix_secs / 86_400) as i64;
    let (year, month, day) = civil_from_days(days);
    // 1970-01-01 was Thursday (4).
    let weekday = ((days + 4).rem_euclid(7)) as u32;
    ClockParts {
        year,
        month,
        day,
        weekday,
        hour: secs / 3600,
        minute: (secs % 3600) / 60,
        second: secs % 60,
        is_utc: true,
    }
}

/// Convert Unix epoch seconds to system local [`ClockParts`] using `libc::localtime_r`.
/// Falls back to UTC if `localtime_r` fails.
pub fn local_parts(unix_secs: u64) -> ClockParts {
    let t = unix_secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `localtime_r` writes into our valid stack `tm` and is thread-safe.
    let ptr = unsafe { libc::localtime_r(&t, &mut tm) };
    if ptr.is_null() {
        return utc_parts(unix_secs);
    }
    ClockParts {
        year: tm.tm_year + 1900,
        month: (tm.tm_mon + 1).max(1) as u32,
        day: tm.tm_mday.max(1) as u32,
        weekday: tm.tm_wday.clamp(0, 6) as u32,
        hour: tm.tm_hour.clamp(0, 23) as u32,
        minute: tm.tm_min.clamp(0, 59) as u32,
        second: tm.tm_sec.clamp(0, 59) as u32,
        is_utc: false,
    }
}

/// Format clock string for the panel bar.
///
/// - When `timezone == "UTC"`, formats deterministic UTC time (`"HH:MM UTC"` or `"H:MM AM/PM"`).
/// - Otherwise uses the system local timezone (e.g. `"12-09  21:05"` or `"12-09  9:05 PM"`).
pub fn format_panel_clock(unix_secs: u64, hour12: bool, timezone: &str) -> String {
    if timezone.eq_ignore_ascii_case("UTC") {
        let p = utc_parts(unix_secs);
        if !hour12 {
            return format!("{:02}:{:02} UTC", p.hour, p.minute);
        }
        let h12 = if p.hour.is_multiple_of(12) {
            12
        } else {
            p.hour % 12
        };
        return format!(
            "{h12}:{:02} {}",
            p.minute,
            if p.hour >= 12 { "PM" } else { "AM" }
        );
    }
    let p = local_parts(unix_secs);
    if !hour12 {
        format!("{:02}-{:02}  {:02}:{:02}", p.month, p.day, p.hour, p.minute)
    } else {
        let h12 = if p.hour.is_multiple_of(12) {
            12
        } else {
            p.hour % 12
        };
        format!(
            "{:02}-{:02}  {h12}:{:02} {}",
            p.month,
            p.day,
            p.minute,
            if p.hour >= 12 { "PM" } else { "AM" }
        )
    }
}

/// Return current calendar/clock parts respecting `timezone` ("UTC" vs local).
pub fn current_date_parts(unix_secs: u64, timezone: &str) -> ClockParts {
    if timezone.eq_ignore_ascii_case("UTC") {
        utc_parts(unix_secs)
    } else {
        local_parts(unix_secs)
    }
}

/// True when `year` is a Gregorian leap year.
pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Number of days in Gregorian `year`/`month` (`month` in `1..=12`).
pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Howard Hinnant's days-from-civil (days since 1970-01-01).
pub fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Weekday of the 1st of `year`/`month`, with Monday = 0 .. Sunday = 6.
pub fn first_weekday_mon0(year: i32, month: u32) -> u32 {
    let days = days_from_civil(year, month, 1);
    // 1970-01-01 was Thursday -> Mon=0 gives 3.
    ((days + 3).rem_euclid(7)) as u32
}

/// Shift `(year, month)` by `delta` months (`delta` may be negative).
pub fn shift_month(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let total = year * 12 + (month as i32 - 1) + delta;
    let ny = total.div_euclid(12);
    let nm = (total.rem_euclid(12) + 1) as u32;
    (ny, nm)
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_formatting_matches_expected_24h_and_12h() {
        assert_eq!(format_panel_clock(0, false, "UTC"), "00:00 UTC");
        assert_eq!(format_panel_clock(3661, false, "UTC"), "01:01 UTC");
        assert_eq!(format_panel_clock(3661 + 45, false, "UTC"), "01:01 UTC");
        assert_eq!(format_panel_clock(5 * 60, true, "UTC"), "12:05 AM");
        assert_eq!(
            format_panel_clock(13 * 3600 + 5 * 60, true, "UTC"),
            "1:05 PM"
        );
    }

    #[test]
    fn local_24h_omits_seconds() {
        let base = 1_765_281_600;
        let a = format_panel_clock(base, false, "");
        let b = format_panel_clock(base + 42, false, "");
        assert_eq!(a, b);
        assert_eq!(
            a.matches(':').count(),
            1,
            "expected MM-DD  HH:MM, got {a:?}"
        );
    }

    #[test]
    fn local_parts_returns_valid_calendar_ranges() {
        let p = local_parts(1_765_281_600);
        assert!((1..=12).contains(&p.month));
        assert!((1..=31).contains(&p.day));
        assert!(p.hour < 24);
        assert!(p.minute < 60);
        assert!(p.second < 60);
    }

    #[test]
    fn calendar_math_matches_known_dates() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2026, 12), 31);
        // 2026-12-01 is Tuesday (Mon=0 -> 1).
        assert_eq!(first_weekday_mon0(2026, 12), 1);
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
    }
}
