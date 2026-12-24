//! Built-in system battery detection and telemetry from `/sys/class/power_supply`.
//!
//! Strictly filters to built-in system batteries (`type == "Battery"`,
//! `scope` absent or `"System"`, `present != "0"`), excluding peripheral
//! device batteries (`scope == "Device"`, e.g. HID stylus, wireless mice/keyboards)
//! so desktops never show a spurious battery pill while laptops and Surface
//! devices (including dual-battery models and ARM/non-`BAT*` drivers) work reliably.

use std::fs;
use std::path::Path;

/// High-level charging state of the system battery (or aggregated battery bank).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryState {
    Charging,
    Discharging,
    Full,
    NotCharging,
    Unknown,
}

/// Compact battery snapshot rendered on the top panel bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryStatus {
    pub percent: u8,
    pub state: BatteryState,
    pub ac_online: bool,
}

impl BatteryStatus {
    /// True when the battery is actively charging.
    pub const fn is_charging(self) -> bool {
        matches!(self.state, BatteryState::Charging)
    }

    /// True when external power is connected (charging, full, or holding charge on AC).
    pub const fn is_plugged_in(self) -> bool {
        self.ac_online
            || matches!(
                self.state,
                BatteryState::Charging | BatteryState::Full | BatteryState::NotCharging
            )
    }
}

/// Per-unit built-in battery telemetry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatteryUnit {
    pub name: String,
    pub percent: u8,
    pub state: BatteryState,
    pub energy_now_uwh: Option<u64>,
    pub energy_full_uwh: Option<u64>,
    pub energy_design_uwh: Option<u64>,
    pub power_now_uw: Option<u64>,
    pub cycle_count: Option<u32>,
}

/// Aggregated built-in battery telemetry for the native Battery popover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatteryDetail {
    pub status: BatteryStatus,
    pub power_uw: Option<u64>,
    pub energy_now_uwh: Option<u64>,
    pub energy_full_uwh: Option<u64>,
    pub energy_design_uwh: Option<u64>,
    pub time_remaining_mins: Option<u32>,
    pub health_pct: Option<u8>,
    pub cycle_count: Option<u32>,
    pub units: Vec<BatteryUnit>,
}

/// Read compact built-in battery status from `/sys/class/power_supply`.
/// Returns `None` on desktops / devices without a present built-in system battery.
pub fn read_battery() -> Option<BatteryStatus> {
    read_battery_detail().map(|d| d.status)
}

/// Read detailed built-in battery telemetry from `/sys/class/power_supply`.
pub fn read_battery_detail() -> Option<BatteryDetail> {
    read_battery_detail_from(Path::new("/sys/class/power_supply"))
}

/// Testable sysfs reader rooted at `root` (normally `/sys/class/power_supply`).
pub fn read_battery_detail_from(root: &Path) -> Option<BatteryDetail> {
    let entries = fs::read_dir(root).ok()?;
    let mut dirs: Vec<(String, std::path::PathBuf)> = entries
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    dirs.sort_by(|a, b| a.0.cmp(&b.0));

    let mut ac_online = false;
    let mut units = Vec::new();
    for (name, base) in dirs {
        let Some(kind) = read_trimmed(&base.join("type")) else {
            continue;
        };
        if is_external_power_type(&kind) {
            if is_device_scoped(&base) {
                continue;
            }
            if read_trimmed(&base.join("online")).as_deref() == Some("1") {
                ac_online = true;
            }
            continue;
        }
        if !kind.eq_ignore_ascii_case("battery") {
            continue;
        }
        if !is_builtin_battery(&name, &base) {
            continue;
        }
        if let Some(unit) = read_battery_unit(&name, &base) {
            units.push(unit);
        }
    }
    aggregate_battery(units, ac_online)
}

/// Format an estimated remaining / time-to-full duration in Chinese or English.
pub fn format_duration(mins: u32, zh: bool) -> String {
    let clamped = mins.max(1);
    let h = clamped / 60;
    let m = clamped % 60;
    if zh {
        match (h, m) {
            (0, m) => format!("{m} 分钟"),
            (h, 0) => format!("{h} 小时"),
            (h, m) => format!("{h} 小时 {m} 分钟"),
        }
    } else {
        match (h, m) {
            (0, m) => format!("{m}m"),
            (h, 0) => format!("{h}h"),
            (h, m) => format!("{h}h {m}m"),
        }
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    let s = fs::read_to_string(path).ok()?;
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn read_u64(path: &Path) -> Option<u64> {
    read_trimmed(path)?.parse::<u64>().ok()
}

fn read_abs_u64(path: &Path) -> Option<u64> {
    read_trimmed(path)?
        .parse::<i64>()
        .ok()
        .map(i64::unsigned_abs)
}

fn is_external_power_type(kind: &str) -> bool {
    let k = kind.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "mains" | "usb" | "usb_pd" | "usb_c" | "usb_dcp" | "usb_cdp" | "usb_aca"
    )
}

fn is_peripheral_battery_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const PREFIXES: &[&str] = &[
        "hid-",
        "hidpp_",
        "wacom_",
        "sony_controller",
        "ps-controller",
        "nintendo_switch",
        "dualsense",
        "xbox",
        "bluez_",
        "bluetooth",
    ];
    PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn is_device_scoped(base: &Path) -> bool {
    read_trimmed(&base.join("scope"))
        .is_some_and(|scope| !scope.eq_ignore_ascii_case("system"))
}

fn is_builtin_battery(name: &str, base: &Path) -> bool {
    if is_peripheral_battery_name(name) {
        return false;
    }
    if is_device_scoped(base) {
        return false;
    }
    read_trimmed(&base.join("present")).as_deref() != Some("0")
}

fn parse_battery_state(raw: &str) -> BatteryState {
    match raw.trim().to_ascii_lowercase().as_str() {
        "charging" => BatteryState::Charging,
        "discharging" => BatteryState::Discharging,
        "full" => BatteryState::Full,
        "not charging" => BatteryState::NotCharging,
        _ => BatteryState::Unknown,
    }
}

fn charge_to_uwh(charge_uah: u64, voltage_uv: u64) -> Option<u64> {
    if voltage_uv == 0 {
        return None;
    }
    let uwh = (u128::from(charge_uah) * u128::from(voltage_uv)) / 1_000_000;
    u64::try_from(uwh).ok()
}

fn ratio_percent(now: u64, full: u64) -> Option<u8> {
    now.saturating_mul(100)
        .saturating_add(full / 2)
        .checked_div(full)
        .map(|v| v.min(100) as u8)
}

fn read_battery_unit(name: &str, base: &Path) -> Option<BatteryUnit> {
    let voltage_uv = read_u64(&base.join("voltage_now"))
        .or_else(|| read_u64(&base.join("voltage_min_design")))
        .unwrap_or(0);
    let charge_now = read_u64(&base.join("charge_now"));
    let charge_full = read_u64(&base.join("charge_full"));
    let charge_design = read_u64(&base.join("charge_full_design"));

    let energy_now_uwh = read_u64(&base.join("energy_now"))
        .or_else(|| charge_now.and_then(|c| charge_to_uwh(c, voltage_uv)));
    let energy_full_uwh = read_u64(&base.join("energy_full"))
        .or_else(|| charge_full.and_then(|c| charge_to_uwh(c, voltage_uv)));
    let energy_design_uwh = read_u64(&base.join("energy_full_design"))
        .or_else(|| charge_design.and_then(|c| charge_to_uwh(c, voltage_uv)));

    let percent = read_u64(&base.join("capacity"))
        .map(|v| v.min(100) as u8)
        .or_else(|| match (energy_now_uwh, energy_full_uwh) {
            (Some(now), Some(full)) => ratio_percent(now, full),
            _ => None,
        })
        .or_else(|| match (charge_now, charge_full) {
            (Some(now), Some(full)) => ratio_percent(now, full),
            _ => None,
        })?;

    let power_now_uw = read_abs_u64(&base.join("power_now")).or_else(|| {
        read_abs_u64(&base.join("current_now")).and_then(|cur| charge_to_uwh(cur, voltage_uv))
    });
    let state = read_trimmed(&base.join("status"))
        .map(|s| parse_battery_state(&s))
        .unwrap_or(BatteryState::Unknown);
    let cycle_count = read_u64(&base.join("cycle_count"))
        .filter(|&c| c > 0 && c < 100_000)
        .map(|c| c as u32);

    Some(BatteryUnit {
        name: name.to_string(),
        percent,
        state,
        energy_now_uwh,
        energy_full_uwh,
        energy_design_uwh,
        power_now_uw,
        cycle_count,
    })
}

fn sum_all_some(units: &[BatteryUnit], f: fn(&BatteryUnit) -> Option<u64>) -> Option<u64> {
    let mut total = 0u64;
    for unit in units {
        total = total.saturating_add(f(unit)?);
    }
    Some(total)
}

fn aggregate_battery(units: Vec<BatteryUnit>, mut ac_online: bool) -> Option<BatteryDetail> {
    if units.is_empty() {
        return None;
    }
    if units.iter().any(|u| u.state == BatteryState::Charging) {
        ac_online = true;
    }

    let all_have_energy = units
        .iter()
        .all(|u| u.energy_now_uwh.is_some() && u.energy_full_uwh.is_some_and(|f| f > 0));
    let energy_now_uwh = all_have_energy
        .then(|| sum_all_some(&units, |u| u.energy_now_uwh))
        .flatten();
    let energy_full_uwh = all_have_energy
        .then(|| sum_all_some(&units, |u| u.energy_full_uwh))
        .flatten();
    let energy_design_uwh = sum_all_some(&units, |u| u.energy_design_uwh.filter(|&d| d > 0));

    let percent = if units.len() == 1 {
        units[0].percent
    } else if let (Some(now), Some(full)) = (energy_now_uwh, energy_full_uwh) {
        ratio_percent(now, full).unwrap_or_else(|| average_percent(&units))
    } else {
        average_percent(&units)
    };

    let state = if units.iter().any(|u| u.state == BatteryState::Charging) {
        BatteryState::Charging
    } else if units.iter().all(|u| u.state == BatteryState::Full) {
        BatteryState::Full
    } else if ac_online {
        // When external AC power is online (e.g. holding charge at an 80%
        // smart-charging threshold), EC firmware may transiently report
        // `Unknown` or `Discharging` during brief trickle/hybrid draws.
        // External power is still supplying the system, so never flip to
        // `Discharging` ("On Battery") while AC is online.
        if units.iter().any(|u| u.state == BatteryState::NotCharging) {
            BatteryState::NotCharging
        } else if percent >= 99 {
            BatteryState::Full
        } else {
            BatteryState::NotCharging
        }
    } else if units.iter().any(|u| u.state == BatteryState::Discharging) {
        BatteryState::Discharging
    } else if units.iter().any(|u| u.state == BatteryState::NotCharging) {
        BatteryState::NotCharging
    } else {
        BatteryState::Unknown
    };

    let power_sum: u64 = units
        .iter()
        .filter_map(|u| u.power_now_uw)
        .fold(0u64, u64::saturating_add);
    let power_uw = (power_sum > 0).then_some(power_sum);

    let time_remaining_mins = estimate_minutes(state, energy_now_uwh, energy_full_uwh, power_uw);
    let health_pct = match (energy_full_uwh, energy_design_uwh) {
        (Some(full), Some(design)) if full > 0 => ratio_percent(full, design),
        _ => None,
    };
    let cycle_count = units.iter().filter_map(|u| u.cycle_count).max();

    Some(BatteryDetail {
        status: BatteryStatus {
            percent,
            state,
            ac_online,
        },
        power_uw,
        energy_now_uwh,
        energy_full_uwh,
        energy_design_uwh,
        time_remaining_mins,
        health_pct,
        cycle_count,
        units,
    })
}

fn average_percent(units: &[BatteryUnit]) -> u8 {
    let sum: u32 = units.iter().map(|u| u32::from(u.percent)).sum();
    let n = units.len().max(1) as u32;
    ((sum + n / 2) / n).min(100) as u8
}

fn estimate_minutes(
    state: BatteryState,
    energy_now_uwh: Option<u64>,
    energy_full_uwh: Option<u64>,
    power_uw: Option<u64>,
) -> Option<u32> {
    // Ignore sub-0.5 W noise to prevent wild multi-day estimates when nearly full/idle.
    let p = power_uw.filter(|&uw| uw >= 500_000)?;
    let target_uwh = match state {
        BatteryState::Discharging => energy_now_uwh.filter(|&e| e > 0)?,
        BatteryState::Charging => {
            let now = energy_now_uwh?;
            let full = energy_full_uwh?;
            full.checked_sub(now).filter(|&rem| rem > 0)?
        }
        _ => return None,
    };
    let mins = (u128::from(target_uwh) * 60 + u128::from(p) / 2) / u128::from(p);
    if mins == 0 || mins > 6000 {
        return None;
    }
    Some(mins as u32)
}

#[cfg(test)]
#[path = "sysinfo_battery_tests.rs"]
mod tests;
