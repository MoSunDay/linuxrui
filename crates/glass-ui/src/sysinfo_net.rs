//! On-demand Wi-Fi & network status / control helpers via `nmcli`
//! (zero background daemons, zero `nm-applet` overhead).

use std::process::{Command, Stdio};

use crate::sysinfo::{read_network, NetStatus};

/// Visible Wi-Fi network entry for the Network popover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: u8,
    pub active: bool,
    pub secured: bool,
}

/// Detailed network snapshot for the Network / Wi-Fi popover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetDetail {
    pub status: NetStatus,
    pub wifi_enabled: bool,
    pub active_ssid: String,
    pub ip_addr: String,
    pub networks: Vec<WifiNetwork>,
}

impl Default for NetDetail {
    fn default() -> Self {
        Self {
            status: NetStatus::Offline,
            wifi_enabled: false,
            active_ssid: String::new(),
            ip_addr: String::new(),
            networks: Vec::new(),
        }
    }
}

/// Read Wi-Fi radio state, active SSID/IP, and cached/rescanned Wi-Fi list via `nmcli`.
pub fn read_net_detail(rescan: bool) -> NetDetail {
    let status = read_network();
    let wifi_enabled = Command::new("nmcli")
        .env("LC_ALL", "C")
        .args(["radio", "wifi"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "enabled");

    let mut args = vec![
        "-t",
        "-f",
        "ACTIVE,SSID,SIGNAL,SECURITY",
        "dev",
        "wifi",
        "list",
    ];
    if !rescan {
        args.push("--rescan");
        args.push("no");
    }
    let networks = if wifi_enabled {
        Command::new("nmcli")
            .env("LC_ALL", "C")
            .args(&args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_nmcli_wifi(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let active_ssid = networks
        .iter()
        .find(|n| n.active)
        .map(|n| n.ssid.clone())
        .unwrap_or_default();

    let ip_addr = read_primary_ip();

    NetDetail {
        status,
        wifi_enabled,
        active_ssid,
        ip_addr,
        networks,
    }
}

pub fn parse_nmcli_wifi(text: &str) -> Vec<WifiNetwork> {
    let mut out: Vec<WifiNetwork> = Vec::new();
    for line in text.lines() {
        let fields = split_nmcli_escaped(line);
        if fields.len() < 4 {
            continue;
        }
        let active = fields[0] == "yes";
        let ssid = fields[1].trim().to_string();
        if ssid.is_empty() {
            continue;
        }
        let signal: u8 = fields[2].trim().parse().unwrap_or(0).min(100);
        let secured = !fields[3].trim().is_empty() && fields[3].trim() != "--";
        if let Some(existing) = out.iter_mut().find(|n| n.ssid == ssid) {
            existing.active |= active;
            existing.signal = existing.signal.max(signal);
            continue;
        }
        out.push(WifiNetwork {
            ssid,
            signal,
            active,
            secured,
        });
    }
    out.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then_with(|| b.signal.cmp(&a.signal))
            .then_with(|| a.ssid.cmp(&b.ssid))
    });
    out.truncate(8);
    out
}

fn split_nmcli_escaped(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                cur.push(next);
            }
        } else if c == ':' {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    parts.push(cur);
    parts
}

fn read_primary_ip() -> String {
    let Ok(out) = Command::new("nmcli")
        .args(["-t", "-f", "IP4.ADDRESS", "dev", "show"])
        .output()
    else {
        return String::new();
    };
    if !out.status.success() {
        return String::new();
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some((_, val)) = line.split_once(':') {
            let ip = val.trim().split('/').next().unwrap_or("").trim();
            if !ip.is_empty() && !ip.starts_with("127.") {
                return ip.to_string();
            }
        }
    }
    String::new()
}

/// Enable or disable Wi-Fi radio via `nmcli`.
pub fn set_wifi_enabled(enable: bool) {
    let state = if enable { "on" } else { "off" };
    let _ = Command::new("nmcli")
        .args(["radio", "wifi", state])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Connect to a known or open Wi-Fi SSID via `nmcli`.
pub fn connect_wifi_ssid(ssid: &str) {
    let status = Command::new("nmcli")
        .args(["connection", "up", "id", ssid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if status.is_ok_and(|s| s.success()) {
        return;
    }
    let _ = Command::new("nmcli")
        .args(["dev", "wifi", "connect", ssid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nmcli_wifi_with_dedup_and_escaping() {
        let raw =
            "no:GuestNet:45:WPA2\nyes:Office\\:5G:88:WPA2\nno:Office\\:5G:60:WPA2\nno::90:WPA2\n";
        let nets = parse_nmcli_wifi(raw);
        assert_eq!(nets.len(), 2);
        assert_eq!(nets[0].ssid, "Office:5G");
        assert!(nets[0].active);
        assert_eq!(nets[0].signal, 88);
        assert_eq!(nets[1].ssid, "GuestNet");
        assert!(!nets[1].active);
    }
}
