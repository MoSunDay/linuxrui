//! On-demand `/proc` system monitor & audio sink helpers for native panel popovers
//! (zero background daemons, zero XFCE dependencies).

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

pub use crate::sysinfo_net::{
    connect_wifi_ssid, parse_nmcli_wifi, read_net_detail, set_wifi_enabled, NetDetail, WifiNetwork,
};
pub use crate::sysinfo_netmon::{
    compute_net_rate, format_net_rate, list_monitor_ifaces, load_selected_iface, read_net_snapshot,
    save_selected_iface, NetSnapshot,
};

/// Lightweight process summary read directly from `/proc/<pid>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcSummary {
    pub pid: u32,
    pub name: String,
    pub mem_mb: u32,
}

/// Detailed CPU / Memory / Network + Top processes snapshot for the System Monitor popover.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SysLoadDetail {
    pub cpu_pct: u8,
    pub mem_used_mb: u32,
    pub mem_total_mb: u32,
    pub mem_pct: u8,
    pub net_iface: String,
    pub net_selected: String,
    pub net_ifaces: Vec<String>,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
    pub net_bar_pct: u8,
    pub load_avg: String,
    pub top_procs: Vec<ProcSummary>,
}

/// Audio output device entry for the Volume popover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSink {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Read detailed CPU/memory/network throughput + top `limit` processes directly from `/proc`.
pub fn read_sys_load_detail(
    cpu_pct: u8,
    limit: usize,
    prev_net: &mut Option<NetSnapshot>,
    now_ms: u64,
    selected_iface: &str,
) -> SysLoadDetail {
    let (mem_used_mb, mem_total_mb, mem_pct, _, _, _) = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| parse_meminfo_detail(&t))
        .unwrap_or((0, 0, 0, 0, 0, 0));
    let load_avg = fs::read_to_string("/proc/loadavg")
        .ok()
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    let cur_net = read_net_snapshot(now_ms);
    let net_ifaces = list_monitor_ifaces(&cur_net.counters);
    let net_rate = compute_net_rate(prev_net.as_ref(), &cur_net, selected_iface);
    *prev_net = Some(cur_net);
    let top_procs = read_top_procs_by_rss(limit);
    SysLoadDetail {
        cpu_pct,
        mem_used_mb,
        mem_total_mb,
        mem_pct,
        net_iface: net_rate.active_iface,
        net_selected: if selected_iface.trim().is_empty() {
            "auto".to_string()
        } else {
            selected_iface.trim().to_string()
        },
        net_ifaces,
        net_rx_bps: net_rate.rx_bps,
        net_tx_bps: net_rate.tx_bps,
        net_bar_pct: net_rate.bar_pct,
        load_avg,
        top_procs,
    }
}

pub fn parse_meminfo_detail(text: &str) -> Option<(u32, u32, u8, u32, u32, u8)> {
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
    let s_used = swap_total.saturating_sub(swap_free.min(swap_total));
    let swap_pct = s_used
        .saturating_mul(100)
        .saturating_add(swap_total / 2)
        .checked_div(swap_total)
        .map_or(0, |v| v.min(100) as u8);
    Some((
        (used / 1024) as u32,
        (mem_total / 1024) as u32,
        mem_pct,
        (s_used / 1024) as u32,
        (swap_total / 1024) as u32,
        swap_pct,
    ))
}

fn read_top_procs_by_rss(limit: usize) -> Vec<ProcSummary> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let page_kb = 4u64;
    let mut list = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(pid_str) = fname.to_str() else {
            continue;
        };
        if !pid_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        let base = entry.path();
        let Ok(statm) = fs::read_to_string(base.join("statm")) else {
            continue;
        };
        let rss_pages: u64 = statm
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let mem_mb = ((rss_pages.saturating_mul(page_kb)) / 1024) as u32;
        if mem_mb == 0 {
            continue;
        }
        let name = fs::read_to_string(base.join("comm"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        list.push(ProcSummary { pid, name, mem_mb });
    }
    list.sort_by(|a, b| b.mem_mb.cmp(&a.mem_mb).then_with(|| a.pid.cmp(&b.pid)));
    list.truncate(limit);
    list
}

/// Set default audio sink volume directly to `pct` (`0..=100`).
pub fn set_volume_percent(pct: u8) {
    let clamped = pct.min(100);
    if Path::new("/usr/bin/wpctl").exists() {
        let _ = Command::new("wpctl")
            .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{clamped}%")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        return;
    }
    let _ = Command::new("pactl")
        .args(["set-sink-volume", "@DEFAULT_SINK@", &format!("{clamped}%")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// List available audio output sinks via `pactl` (PipeWire-Pulse / PulseAudio).
pub fn list_audio_sinks() -> Vec<AudioSink> {
    let default_name = Command::new("pactl")
        .env("LC_ALL", "C")
        .env("LANGUAGE", "C")
        .args(["get-default-sink"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let Ok(out) = Command::new("pactl")
        .env("LC_ALL", "C")
        .env("LANGUAGE", "C")
        .args(["list", "sinks"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_pactl_sinks(&String::from_utf8_lossy(&out.stdout), &default_name)
}

pub fn parse_pactl_sinks(text: &str, default_name: &str) -> Vec<AudioSink> {
    let mut sinks = Vec::new();
    let mut cur_name = String::new();
    let mut cur_desc = String::new();
    let flush = |sinks: &mut Vec<AudioSink>, name: &mut String, desc: &mut String| {
        if !name.is_empty() {
            let label = if !desc.is_empty() {
                desc.clone()
            } else {
                name.clone()
            };
            sinks.push(AudioSink {
                is_default: !default_name.is_empty() && name == default_name,
                id: std::mem::take(name),
                name: label,
            });
            desc.clear();
        }
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Sink #") {
            flush(&mut sinks, &mut cur_name, &mut cur_desc);
        } else if let Some(v) = trimmed.strip_prefix("Name:") {
            cur_name = v.trim().to_string();
        } else if let Some(v) = trimmed.strip_prefix("Description:") {
            cur_desc = v.trim().to_string();
        }
    }
    flush(&mut sinks, &mut cur_name, &mut cur_desc);
    sinks
}

/// Switch default audio output sink (`pactl set-default-sink`).
pub fn set_default_sink(sink_id: &str) {
    let _ = Command::new("pactl")
        .args(["set-default-sink", sink_id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pactl_sinks_and_marks_default() {
        let raw = "Sink #42\n\tName: alsa_out.speaker\n\tDescription: Built-in Speaker\nSink #43\n\tName: bluez_out.buds\n\tDescription: Wireless Buds\n";
        let sinks = parse_pactl_sinks(raw, "bluez_out.buds");
        assert_eq!(sinks.len(), 2);
        assert!(!sinks[0].is_default);
        assert_eq!(sinks[0].name, "Built-in Speaker");
        assert!(sinks[1].is_default);
        assert_eq!(sinks[1].id, "bluez_out.buds");
    }

    #[test]
    fn parses_meminfo_detail_megabytes() {
        let raw = "MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\nSwapTotal:       4096000 kB\nSwapFree:        3072000 kB\n";
        let (mu, mt, mp, su, st, sp) = parse_meminfo_detail(raw).unwrap();
        assert_eq!((mu, mt, mp), (8000, 16000, 50));
        assert_eq!((su, st, sp), (1000, 4000, 25));
    }
}
