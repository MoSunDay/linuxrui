//! Pure-Rust Linux `/proc/net/dev` network throughput sampling and NIC selection
//! for the native frosted-glass System Monitor popover (zero external tools).

use std::fs;
use std::path::PathBuf;

/// Raw byte counters for one network interface from `/proc/net/dev`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetDevCounters {
    pub iface: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Timestamped snapshot of `/proc/net/dev` counters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetSnapshot {
    pub timestamp_ms: u64,
    pub counters: Vec<NetDevCounters>,
}

/// Computed real-time network throughput for the selected NIC.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetRate {
    pub active_iface: String,
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub bar_pct: u8,
}

/// Parse `/proc/net/dev` into per-interface `(rx_bytes, tx_bytes)` counters.
pub fn parse_proc_net_dev(text: &str) -> Vec<NetDevCounters> {
    let mut out = Vec::new();
    for line in text.lines().skip(2) {
        let Some((lhs, rhs)) = line.split_once(':') else {
            continue;
        };
        let iface = lhs.trim();
        if iface.is_empty() {
            continue;
        }
        let mut nums = rhs.split_whitespace().filter_map(|s| s.parse::<u64>().ok());
        let Some(rx_bytes) = nums.next() else {
            continue;
        };
        // Skip rx packets/errs/drop/fifo/frame/compressed/multicast (7 fields).
        let Some(tx_bytes) = nums.nth(7) else {
            continue;
        };
        out.push(NetDevCounters {
            iface: iface.to_string(),
            rx_bytes,
            tx_bytes,
        });
    }
    out
}

/// Read a fresh timestamped snapshot directly from `/proc/net/dev`.
pub fn read_net_snapshot(timestamp_ms: u64) -> NetSnapshot {
    let counters = fs::read_to_string("/proc/net/dev")
        .ok()
        .map(|s| parse_proc_net_dev(&s))
        .unwrap_or_default();
    NetSnapshot {
        timestamp_ms,
        counters,
    }
}

/// Build the selectable NIC list for System Monitor: `"auto"` first, then physical/VPN
/// interfaces (skipping transient container veths), followed by `"lo"` if present.
pub fn list_monitor_ifaces(counters: &[NetDevCounters]) -> Vec<String> {
    let mut out = vec!["auto".to_string()];
    let mut has_lo = false;
    for dev in counters {
        if dev.iface == "lo" {
            has_lo = true;
            continue;
        }
        if dev.iface.starts_with("veth") {
            continue;
        }
        out.push(dev.iface.clone());
    }
    if has_lo {
        out.push("lo".to_string());
    }
    out
}

fn is_iface_up(iface: &str) -> bool {
    fs::read_to_string(format!("/sys/class/net/{iface}/operstate"))
        .map(|s| s.trim() == "up")
        .unwrap_or(false)
}

/// Resolve which interface name is actively monitored given `selected` (`"auto"` or NIC).
pub fn resolve_active_iface(counters: &[NetDevCounters], selected: &str) -> String {
    let sel = selected.trim();
    if !sel.is_empty() && sel != "auto" && counters.iter().any(|c| c.iface == sel) {
        return sel.to_string();
    }
    // Auto mode: prefer an operstate=up non-loopback/non-docker NIC, else highest-traffic non-lo.
    let non_lo: Vec<&NetDevCounters> = counters
        .iter()
        .filter(|c| {
            c.iface != "lo"
                && !c.iface.starts_with("docker")
                && !c.iface.starts_with("br-")
                && !c.iface.starts_with("veth")
        })
        .collect();
    if let Some(up) = non_lo.iter().find(|c| is_iface_up(&c.iface)) {
        return up.iface.clone();
    }
    if let Some(busiest) = non_lo
        .iter()
        .max_by_key(|c| c.rx_bytes.saturating_add(c.tx_bytes))
    {
        return busiest.iface.clone();
    }
    counters
        .first()
        .map(|c| c.iface.clone())
        .unwrap_or_else(|| "none".to_string())
}

/// Compute real-time RX/TX bytes per second between `prev` and `cur` for `selected_iface`.
pub fn compute_net_rate(
    prev: Option<&NetSnapshot>,
    cur: &NetSnapshot,
    selected_iface: &str,
) -> NetRate {
    let active = resolve_active_iface(&cur.counters, selected_iface);
    let Some(prev) = prev else {
        return NetRate {
            active_iface: active,
            rx_bps: 0,
            tx_bps: 0,
            bar_pct: 0,
        };
    };
    let dt_ms = cur.timestamp_ms.saturating_sub(prev.timestamp_ms);
    if dt_ms == 0 {
        return NetRate {
            active_iface: active,
            rx_bps: 0,
            tx_bps: 0,
            bar_pct: 0,
        };
    }
    let cur_dev = cur.counters.iter().find(|c| c.iface == active);
    let prev_dev = prev.counters.iter().find(|c| c.iface == active);
    let (rx_bps, tx_bps) = match (prev_dev, cur_dev) {
        (Some(p), Some(c)) => {
            let drx = c.rx_bytes.saturating_sub(p.rx_bytes);
            let dtx = c.tx_bytes.saturating_sub(p.tx_bytes);
            (
                drx.saturating_mul(1000) / dt_ms,
                dtx.saturating_mul(1000) / dt_ms,
            )
        }
        _ => (0, 0),
    };
    let bar_pct = rate_to_bar_pct(rx_bps.saturating_add(tx_bps));
    NetRate {
        active_iface: active,
        rx_bps,
        tx_bps,
        bar_pct,
    }
}

/// Smooth logarithmic throughput-to-bar percentage (0 B/s -> 0%, 100 MB/s -> 100%).
pub fn rate_to_bar_pct(total_bps: u64) -> u8 {
    if total_bps == 0 {
        return 0;
    }
    // log10(1024) ≈ 3.01 (1 KB/s ~ 12%), log10(100 MiB) ≈ 8.02 (100%)
    let log_v = (total_bps as f64).log10();
    let norm = ((log_v - 2.0) / 6.0).clamp(0.04, 1.0);
    (norm * 100.0).round().clamp(1.0, 100.0) as u8
}

/// Format bytes/sec into compact human-readable rate (`0 B/s`, `12.4 KB/s`, `3.8 MB/s`).
pub fn format_net_rate(bps: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let v = bps as f64;
    if bps < 1024 {
        format!("{bps} B/s")
    } else if v < MIB {
        format!("{:.1} KB/s", v / KIB)
    } else if v < GIB {
        format!("{:.2} MB/s", v / MIB)
    } else {
        format!("{:.2} GB/s", v / GIB)
    }
}

fn pref_file_path() -> Option<PathBuf> {
    crate::font_sync::resolve_config_home().map(|d| d.join("m0/monitor-iface"))
}

/// Load the user's persisted System Monitor NIC preference (`"auto"` if unset).
pub fn load_selected_iface() -> String {
    pref_file_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "auto".to_string())
}

/// Persist the user's chosen System Monitor NIC preference (`"auto"` or interface name).
pub fn save_selected_iface(iface: &str) {
    let Some(path) = pref_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let clean = iface.trim();
    let val = if clean.is_empty() { "auto" } else { clean };
    let _ = fs::write(path, format!("{val}\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_DEV: &str = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000 10 0 0 0 0 0 0 2000 20 0 0 0 0 0 0
wlp0s20f3: 500000 400 0 0 0 0 0 0 100000 100 0 0 0 0 0 0
  eth0: 250000 200 0 0 0 0 0 0 50000 50 0 0 0 0 0 0
";

    #[test]
    fn parses_proc_net_dev_and_lists_ifaces() {
        let devs = parse_proc_net_dev(SAMPLE_DEV);
        assert_eq!(devs.len(), 3);
        assert_eq!(devs[1].iface, "wlp0s20f3");
        assert_eq!((devs[1].rx_bytes, devs[1].tx_bytes), (500000, 100000));
        let list = list_monitor_ifaces(&devs);
        assert_eq!(list, vec!["auto", "wlp0s20f3", "eth0", "lo"]);
    }

    #[test]
    fn computes_delta_rate_for_selected_iface_and_formats() {
        let prev = NetSnapshot {
            timestamp_ms: 1000,
            counters: parse_proc_net_dev(SAMPLE_DEV),
        };
        let mut cur_counters = parse_proc_net_dev(SAMPLE_DEV);
        cur_counters[2].rx_bytes += 2 * 1024 * 1024;
        cur_counters[2].tx_bytes += 512 * 1024;
        let cur = NetSnapshot {
            timestamp_ms: 2000,
            counters: cur_counters,
        };
        let rate = compute_net_rate(Some(&prev), &cur, "eth0");
        assert_eq!(rate.active_iface, "eth0");
        assert_eq!(rate.rx_bps, 2 * 1024 * 1024);
        assert_eq!(rate.tx_bps, 512 * 1024);
        assert!(rate.bar_pct > 50);
        assert_eq!(format_net_rate(0), "0 B/s");
        assert_eq!(format_net_rate(512 * 1024), "512.0 KB/s");
        assert_eq!(format_net_rate(2 * 1024 * 1024), "2.00 MB/s");
    }
}
