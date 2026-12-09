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

/// Snapshot of system status pills shown on the right side of the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysStatus {
    pub net: NetStatus,
    pub battery: Option<BatteryStatus>,
    pub volume: Option<VolumeStatus>,
}

impl Default for SysStatus {
    fn default() -> Self {
        Self {
            net: NetStatus::Offline,
            battery: None,
            volume: None,
        }
    }
}

/// Read network + battery from sysfs (fast, non-blocking) and volume lazily.
pub fn sample_sys_status(include_volume: bool) -> SysStatus {
    SysStatus {
        net: read_network(),
        battery: read_battery(),
        volume: if include_volume { read_volume() } else { None },
    }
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
        let _ = Command::new("wpctl").args(&args).spawn();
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
    let _ = Command::new("pactl").args(&args).spawn();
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
}
