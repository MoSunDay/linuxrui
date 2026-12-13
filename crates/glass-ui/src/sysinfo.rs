//! Lightweight system status readers (sysfs + lazy audio query, zero background daemons).

use std::fs;
use std::path::Path;
use std::process::Command;

/// Network connectivity summary read directly from `/sys/class/net`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetStatus {
    Wifi(String),
    Ethernet(String),
    Offline,
}

/// Battery status read directly from `/sys/class/power_supply/BAT*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryStatus {
    pub percent: u8,
    pub charging: bool,
}

/// Audio volume snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeStatus {
    pub percent: u8,
    pub muted: bool,
}

/// Raw CPU jiffies snapshot from `/proc/stat` for delta-based utilization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSnapshot {
    pub total: u64,
    pub idle: u64,
}

/// CPU / Memory / Network activity utilization percentages (`0..=100`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SysLoad {
    pub cpu_pct: u8,
    pub mem_pct: u8,
    pub net_pct: u8,
}

/// Snapshot of system status pills shown on the right side of the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysStatus {
    pub net: NetStatus,
    pub battery: Option<BatteryStatus>,
    pub volume: Option<VolumeStatus>,
    pub load: Option<SysLoad>,
    pub brightness: Option<u8>,
}

impl Default for SysStatus {
    fn default() -> Self {
        Self {
            net: NetStatus::Offline,
            battery: None,
            volume: None,
            load: None,
            brightness: None,
        }
    }
}

/// Read network, battery, brightness, and memory/load from sysfs/procfs
/// (fast, non-blocking) and volume lazily.
pub fn sample_sys_status(include_volume: bool) -> SysStatus {
    let mut cpu_prev = None;
    SysStatus {
        net: read_network(),
        battery: read_battery(),
        volume: if include_volume { read_volume() } else { None },
        load: sample_sys_load(&mut cpu_prev),
        brightness: read_brightness(),
    }
}

/// Sample CPU% (delta against `prev_cpu`) + Memory% from `/proc` (`net_pct` filled by caller).
pub fn sample_sys_load(prev_cpu: &mut Option<CpuSnapshot>) -> Option<SysLoad> {
    let cur_cpu = read_cpu_snapshot();
    let cpu_pct = match (*prev_cpu, cur_cpu) {
        (Some(p), Some(c)) => cpu_percent_between(p, c),
        _ => 0,
    };
    if cur_cpu.is_some() {
        *prev_cpu = cur_cpu;
    }
    let (mem_pct, _) = read_mem_swap()?;
    Some(SysLoad {
        cpu_pct,
        mem_pct,
        net_pct: 0,
    })
}

pub fn read_cpu_snapshot() -> Option<CpuSnapshot> {
    let text = fs::read_to_string("/proc/stat").ok()?;
    parse_proc_stat_cpu(&text)
}

pub fn parse_proc_stat_cpu(text: &str) -> Option<CpuSnapshot> {
    let line = text.lines().find(|l| l.starts_with("cpu "))?;
    let mut nums = line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok());
    let user = nums.next()?;
    let nice = nums.next()?;
    let system = nums.next()?;
    let idle = nums.next()?;
    let iowait = nums.next().unwrap_or(0);
    let irq = nums.next().unwrap_or(0);
    let softirq = nums.next().unwrap_or(0);
    let steal = nums.next().unwrap_or(0);
    let total = user
        .saturating_add(nice)
        .saturating_add(system)
        .saturating_add(idle)
        .saturating_add(iowait)
        .saturating_add(irq)
        .saturating_add(softirq)
        .saturating_add(steal);
    // Only pure `idle` counts as idle; `iowait` is included in CPU utilization (`1 - idle / total`).
    Some(CpuSnapshot { total, idle })
}

pub fn cpu_percent_between(prev: CpuSnapshot, cur: CpuSnapshot) -> u8 {
    let dt = cur.total.saturating_sub(prev.total);
    if dt == 0 {
        return 0;
    }
    let di = cur.idle.saturating_sub(prev.idle);
    let busy = dt.saturating_sub(di);
    ((busy.saturating_mul(100) + dt / 2) / dt).min(100) as u8
}

pub fn read_mem_swap() -> Option<(u8, u8)> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    parse_proc_meminfo(&text)
}

pub fn parse_proc_meminfo(text: &str) -> Option<(u8, u8)> {
    let mut mem_total = 0u64;
    let mut mem_avail = None;
    let mut mem_free = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(val) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        match key {
            "MemTotal:" => mem_total = val,
            "MemAvailable:" => mem_avail = Some(val),
            "MemFree:" => mem_free = val,
            "SwapTotal:" => swap_total = val,
            "SwapFree:" => swap_free = val,
            _ => {}
        }
    }
    if mem_total == 0 {
        return None;
    }
    let avail = mem_avail.unwrap_or(mem_free).min(mem_total);
    let used = mem_total.saturating_sub(avail);
    let mem_pct = ((used.saturating_mul(100) + mem_total / 2) / mem_total).min(100) as u8;
    let swap_pct = if swap_total > 0 {
        let s_used = swap_total.saturating_sub(swap_free.min(swap_total));
        ((s_used.saturating_mul(100) + swap_total / 2) / swap_total).min(100) as u8
    } else {
        0
    };
    Some((mem_pct, swap_pct))
}

/// Read display backlight percentage (`0..=100`) from `/sys/class/backlight`.
pub fn read_brightness() -> Option<u8> {
    let entries = fs::read_dir("/sys/class/backlight").ok()?;
    for entry in entries.flatten() {
        let base = entry.path();
        let cur: u64 = fs::read_to_string(base.join("brightness"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let max: u64 = fs::read_to_string(base.join("max_brightness"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        if let Some(pct) = cur
            .saturating_mul(100)
            .saturating_add(max / 2)
            .checked_div(max)
        {
            return Some(pct.min(100) as u8);
        }
    }
    None
}

/// Adjust display brightness by `delta_pct` (clamped so backlight never goes pitch black).
pub fn adjust_brightness(delta_pct: i32) {
    if delta_pct == 0 {
        return;
    }
    if let Some(cur) = read_brightness() {
        let target = (cur as i32 + delta_pct).clamp(5, 100) as u8;
        set_brightness(target);
        return;
    }
    let arg = if delta_pct > 0 {
        format!("+{delta_pct}%")
    } else {
        format!("{}%-", -delta_pct)
    };
    let _ = Command::new("brightnessctl")
        .args(["set", &arg])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Parse `busctl get-property ... Seat ActiveSession` output such as
/// `(so) "12" "/org/freedesktop/login1/session/_312"` and return the session path.
pub fn parse_active_seat_session(text: &str) -> Option<String> {
    let mut quoted = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else { break };
        quoted.push(&after[..end]);
        rest = &after[end + 1..];
    }
    quoted
        .into_iter()
        .find(|s| s.starts_with("/org/freedesktop/login1/session/"))
        .map(str::to_string)
}

fn active_seat_session_path() -> Option<String> {
    let out = Command::new("busctl")
        .args([
            "get-property",
            "org.freedesktop.login1",
            "/org/freedesktop/login1/seat/seat0",
            "org.freedesktop.login1.Seat",
            "ActiveSession",
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_active_seat_session(&String::from_utf8_lossy(&out.stdout))
}

fn logind_set_brightness(session_path: &str, dev: &str, raw: u64) -> bool {
    Command::new("busctl")
        .args([
            "call",
            "org.freedesktop.login1",
            session_path,
            "org.freedesktop.login1.Session",
            "SetBrightness",
            "ssu",
            "backlight",
            dev,
            &raw.to_string(),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Set display brightness directly to `pct` (`5..=100`).
/// Tries direct sysfs write first (<0.1ms when `video` group or user ACL is active),
/// then `brightnessctl`, then `systemd-logind` `Session.SetBrightness` targeting the
/// active foreground `seat0` session (works across TTYs without root or `video` group).
pub fn set_brightness(pct: u8) {
    let clamped = pct.clamp(5, 100);
    if let Ok(entries) = fs::read_dir("/sys/class/backlight") {
        for entry in entries.flatten() {
            let base = entry.path();
            let dev = entry.file_name().to_string_lossy().into_owned();
            let max: u64 = match fs::read_to_string(base.join("max_brightness"))
                .ok()
                .and_then(|s| s.trim().parse().ok())
            {
                Some(v) if v > 0 => v,
                _ => continue,
            };
            let raw = ((max.saturating_mul(u64::from(clamped)) + 50) / 100).clamp(1, max);
            if fs::write(base.join("brightness"), raw.to_string()).is_ok() {
                return;
            }
            let ctl_ok = Command::new("brightnessctl")
                .args(["set", &format!("{clamped}%")])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if ctl_ok {
                return;
            }
            if let Some(active) = active_seat_session_path() {
                if logind_set_brightness(&active, &dev, raw) {
                    return;
                }
            }
            let _ = logind_set_brightness("/org/freedesktop/login1/session/auto", &dev, raw);
            return;
        }
    }
    let _ = Command::new("brightnessctl")
        .args(["set", &format!("{clamped}%")])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

pub fn read_network() -> NetStatus {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return NetStatus::Offline;
    };
    let mut wired = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "lo"
            || name.starts_with("docker")
            || name.starts_with("br-")
            || name.starts_with("veth")
            || name.starts_with("virbr")
        {
            continue;
        }
        let base = entry.path();
        let state = fs::read_to_string(base.join("operstate"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if state != "up" {
            continue;
        }
        if base.join("wireless").is_dir() {
            return NetStatus::Wifi(name);
        }
        if wired.is_none() {
            wired = Some(name);
        }
    }
    match wired {
        Some(ifname) => NetStatus::Ethernet(ifname),
        None => NetStatus::Offline,
    }
}

pub fn read_battery() -> Option<BatteryStatus> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("BAT") {
            continue;
        }
        let base = entry.path();
        let cap: u8 = fs::read_to_string(base.join("capacity"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let status = fs::read_to_string(base.join("status")).unwrap_or_default();
        let charging = matches!(status.trim(), "Charging" | "Full");
        return Some(BatteryStatus {
            percent: cap.min(100),
            charging,
        });
    }
    None
}

pub fn read_volume() -> Option<VolumeStatus> {
    // Prefer WirePlumber `wpctl`, fall back to PulseAudio `pactl`.
    if let Ok(out) = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(parsed) = parse_wpctl_volume(&text) {
                return Some(parsed);
            }
        }
    }
    if let Ok(out) = Command::new("pactl")
        .args(["get-sink-volume", "@DEFAULT_SINK@"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(pct) = parse_pactl_percent(&text) {
                let muted = Command::new("pactl")
                    .args(["get-sink-mute", "@DEFAULT_SINK@"])
                    .output()
                    .ok()
                    .is_some_and(|m| String::from_utf8_lossy(&m.stdout).contains("yes"));
                return Some(VolumeStatus {
                    percent: pct,
                    muted,
                });
            }
        }
    }
    None
}

/// Adjust default audio sink volume by delta percent (e.g. +5 or -5) or toggle mute.
pub fn adjust_volume(delta_pct: Option<i32>) {
    if Path::new("/usr/bin/wpctl").exists() {
        let args: Vec<String> = match delta_pct {
            Some(d) if d >= 0 => vec![
                "set-volume".into(),
                "-l".into(),
                "1.0".into(),
                "@DEFAULT_AUDIO_SINK@".into(),
                format!("{d}%+"),
            ],
            Some(d) => vec![
                "set-volume".into(),
                "@DEFAULT_AUDIO_SINK@".into(),
                format!("{}%-", -d),
            ],
            None => vec![
                "set-mute".into(),
                "@DEFAULT_AUDIO_SINK@".into(),
                "toggle".into(),
            ],
        };
        let _ = Command::new("wpctl")
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        return;
    }
    let args: Vec<String> = match delta_pct {
        Some(d) if d >= 0 => vec![
            "set-sink-volume".into(),
            "@DEFAULT_SINK@".into(),
            format!("+{d}%"),
        ],
        Some(d) => vec![
            "set-sink-volume".into(),
            "@DEFAULT_SINK@".into(),
            format!("{d}%"),
        ],
        None => vec![
            "set-sink-mute".into(),
            "@DEFAULT_SINK@".into(),
            "toggle".into(),
        ],
    };
    let _ = Command::new("pactl")
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

pub fn parse_wpctl_volume(text: &str) -> Option<VolumeStatus> {
    // Format: "Volume: 0.72" or "Volume: 0.72 [MUTED]"
    let muted = text.contains("MUTED");
    let after = text.split("Volume:").nth(1)?.trim();
    let num = after.split_whitespace().next()?;
    let f: f32 = num.parse().ok()?;
    Some(VolumeStatus {
        percent: (f * 100.0).round().clamp(0.0, 150.0) as u8,
        muted,
    })
}

pub fn parse_pactl_percent(text: &str) -> Option<u8> {
    for tok in text.split_whitespace() {
        if let Some(num) = tok.strip_suffix('%') {
            if let Ok(v) = num.parse::<u16>() {
                return Some(v.min(150) as u8);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_and_pactl_outputs() {
        assert_eq!(
            parse_wpctl_volume("Volume: 0.65\n"),
            Some(VolumeStatus {
                percent: 65,
                muted: false
            })
        );
        assert_eq!(
            parse_wpctl_volume("Volume: 0.40 [MUTED]\n"),
            Some(VolumeStatus {
                percent: 40,
                muted: true
            })
        );
        assert_eq!(
            parse_pactl_percent("Volume: front-left: 45875 /  70% / -9.29 dB"),
            Some(70)
        );
    }

    #[test]
    fn parses_proc_stat_and_meminfo() {
        let s1 = parse_proc_stat_cpu("cpu  100 0 50 850 0 0 0 0 0 0\n").unwrap();
        let s2 = parse_proc_stat_cpu("cpu  140 0 60 900 0 0 0 0 0 0\n").unwrap();
        assert_eq!(cpu_percent_between(s1, s2), 50);

        let s3 = parse_proc_stat_cpu("cpu  140 0 60 950 50 0 0 0 0 0\n").unwrap();
        assert_eq!(cpu_percent_between(s2, s3), 50);

        let mem = "MemTotal:       16000000 kB\nMemFree:         2000000 kB\nMemAvailable:    8000000 kB\nSwapTotal:       4000000 kB\nSwapFree:        3000000 kB\n";
        assert_eq!(parse_proc_meminfo(mem), Some((50, 25)));
    }

    #[test]
    fn parses_active_logind_seat_session_path() {
        assert_eq!(
            parse_active_seat_session("(so) \"12\" \"/org/freedesktop/login1/session/_312\"\n"),
            Some("/org/freedesktop/login1/session/_312".into())
        );
        assert_eq!(
            parse_active_seat_session("(so) \"c2\" \"/org/freedesktop/login1/session/c2\""),
            Some("/org/freedesktop/login1/session/c2".into())
        );
        assert_eq!(parse_active_seat_session("(so) \"\" \"\""), None);
    }
}
