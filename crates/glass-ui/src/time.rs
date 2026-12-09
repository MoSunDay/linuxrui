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
/// - When `timezone == "UTC"`, formats deterministic UTC time (`"HH:MM:SS UTC"` or `"H:MM AM/PM"`).
/// - Otherwise uses the system local timezone (e.g. `"12-09  21:05"` or `"12-09  9:05 PM"`).
pub fn format_panel_clock(unix_secs: u64, hour12: bool, timezone: &str) -> String {
    if timezone.eq_ignore_ascii_case("UTC") {
        let p = utc_parts(unix_secs);
        if !hour12 {
            return format!("{:02}:{:02}:{:02} UTC", p.hour, p.minute, p.second);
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
        format!(
            "{:02}-{:02}  {:02}:{:02}:{:02}",
            p.month, p.day, p.hour, p.minute, p.second
        )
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
        assert_eq!(format_panel_clock(0, false, "UTC"), "00:00:00 UTC");
        assert_eq!(format_panel_clock(3661, false, "UTC"), "01:01:01 UTC");
        assert_eq!(format_panel_clock(5 * 60, true, "UTC"), "12:05 AM");
        assert_eq!(
            format_panel_clock(13 * 3600 + 5 * 60, true, "UTC"),
            "1:05 PM"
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
}
