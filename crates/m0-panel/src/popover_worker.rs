//! On-demand background workers for panel audio/brightness/SysLoad and
//! network/battery/persistence/asset-reload commands.
//!
//! Uses two zero-polling `mpsc::Receiver` threads:
//! - **Fast worker**: Volume, Brightness, and SysLoad — coalesces bursty wheel
//!   scroll / slider drag events via `try_recv()` and only queries `pactl` sink
//!   lists when `include_sinks` is true.
//! - **Slow I/O worker**: `nmcli` Wi-Fi scans/connects, ACPI battery sysfs
//!   reads, atomic `config.toml`/NIC-pref writes, and live-reload font/icon
//!   loading — so multi-second network or disk operations never head-of-line
//!   block volume/brightness controls or the Wayland event loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use glass_ui::icons::IconCache;
use glass_ui::sysinfo::{self, BatteryDetail, VolumeStatus};
use glass_ui::sysinfo_extra::{self, AudioSink, NetDetail, NetSnapshot, SysLoadDetail};
use text_core::FontStack;

use crate::wake::Waker;

pub enum SysCmd {
    RefreshAudio,
    SetVolume {
        pct: u8,
        include_sinks: bool,
    },
    StepVolume {
        delta: i32,
        include_sinks: bool,
    },
    ToggleMute {
        include_sinks: bool,
    },
    SetDefaultSink(String),
    SetBrightness(u8),
    StepBrightness(i32),
    RefreshNet {
        rescan: bool,
    },
    SetWifiEnabled(bool),
    ConnectWifi(String),
    RefreshSysLoad {
        cpu_pct: u8,
        net_prev: Option<NetSnapshot>,
        now_ms: u64,
        iface: String,
    },
    PersistDnd(bool),
    PersistNetIface(String),
    ReloadAssets {
        font_pair: Option<(String, String)>,
        icon_theme: Option<String>,
    },
}

pub enum SysReply {
    Volume(Option<VolumeStatus>),
    Audio {
        volume: Option<VolumeStatus>,
        sinks: Vec<AudioSink>,
    },
    Brightness(Option<u8>),
    Battery(Option<BatteryDetail>),
    Network(NetDetail),
    SysLoad {
        detail: SysLoadDetail,
        net_prev: Option<NetSnapshot>,
    },
    Assets {
        fonts: Option<FontStack>,
        icons: Option<IconCache>,
    },
}

enum FastCmd {
    RefreshVolume,
    RefreshAudio,
    SetVolume {
        pct: u8,
        include_sinks: bool,
    },
    StepVolume {
        delta: i32,
        include_sinks: bool,
    },
    ToggleMute {
        include_sinks: bool,
    },
    SetDefaultSink(String),
    SetBrightness(u8),
    StepBrightness(i32),
    RefreshSysLoad {
        cpu_pct: u8,
        net_prev: Option<NetSnapshot>,
        now_ms: u64,
        iface: String,
    },
}

enum SlowCmd {
    RefreshNet {
        rescan: bool,
    },
    SetWifiEnabled(bool),
    ConnectWifi(String),
    RefreshBattery,
    PersistDnd(bool),
    PersistNetIface(String),
    ReloadAssets {
        font_pair: Option<(String, String)>,
        icon_theme: Option<String>,
    },
}

pub struct SysWorkerHandle {
    fast_tx: Sender<FastCmd>,
    slow_tx: Sender<SlowCmd>,
    replies: Arc<Mutex<Vec<SysReply>>>,
    vol_refresh_queued: Arc<AtomicBool>,
    audio_refresh_queued: Arc<AtomicBool>,
    bat_refresh_queued: Arc<AtomicBool>,
}

impl SysWorkerHandle {
    pub fn send(&self, cmd: SysCmd) {
        match cmd {
            SysCmd::RefreshAudio => {
                let _ = self.fast_tx.send(FastCmd::RefreshAudio);
            }
            SysCmd::SetVolume { pct, include_sinks } => {
                let _ = self.fast_tx.send(FastCmd::SetVolume { pct, include_sinks });
            }
            SysCmd::StepVolume {
                delta,
                include_sinks,
            } => {
                let _ = self.fast_tx.send(FastCmd::StepVolume {
                    delta,
                    include_sinks,
                });
            }
            SysCmd::ToggleMute { include_sinks } => {
                let _ = self.fast_tx.send(FastCmd::ToggleMute { include_sinks });
            }
            SysCmd::SetDefaultSink(id) => {
                let _ = self.fast_tx.send(FastCmd::SetDefaultSink(id));
            }
            SysCmd::SetBrightness(pct) => {
                let _ = self.fast_tx.send(FastCmd::SetBrightness(pct));
            }
            SysCmd::StepBrightness(delta) => {
                let _ = self.fast_tx.send(FastCmd::StepBrightness(delta));
            }
            SysCmd::RefreshSysLoad {
                cpu_pct,
                net_prev,
                now_ms,
                iface,
            } => {
                let _ = self.fast_tx.send(FastCmd::RefreshSysLoad {
                    cpu_pct,
                    net_prev,
                    now_ms,
                    iface,
                });
            }
            SysCmd::RefreshNet { rescan } => {
                let _ = self.slow_tx.send(SlowCmd::RefreshNet { rescan });
            }
            SysCmd::SetWifiEnabled(on) => {
                let _ = self.slow_tx.send(SlowCmd::SetWifiEnabled(on));
            }
            SysCmd::ConnectWifi(ssid) => {
                let _ = self.slow_tx.send(SlowCmd::ConnectWifi(ssid));
            }
            SysCmd::PersistDnd(dnd) => {
                let _ = self.slow_tx.send(SlowCmd::PersistDnd(dnd));
            }
            SysCmd::PersistNetIface(iface) => {
                let _ = self.slow_tx.send(SlowCmd::PersistNetIface(iface));
            }
            SysCmd::ReloadAssets {
                font_pair,
                icon_theme,
            } => {
                let _ = self.slow_tx.send(SlowCmd::ReloadAssets {
                    font_pair,
                    icon_theme,
                });
            }
        }
    }

    /// Coalesced fast volume-only refresh (used by external Fn / audio-change
    /// events so rapid key repeat never builds a subprocess backlog).
    pub fn request_volume_refresh(&self) {
        if !self.vol_refresh_queued.swap(true, Ordering::AcqRel) {
            let _ = self.fast_tx.send(FastCmd::RefreshVolume);
        }
    }

    /// Coalesced full audio refresh (volume + sink list) when the Volume
    /// popover is open and output topology changes.
    pub fn request_audio_refresh(&self) {
        if !self.audio_refresh_queued.swap(true, Ordering::AcqRel) {
            let _ = self.fast_tx.send(FastCmd::RefreshAudio);
        }
    }

    /// Coalesced off-thread ACPI battery sysfs refresh.
    pub fn request_battery_refresh(&self) {
        if !self.bat_refresh_queued.swap(true, Ordering::AcqRel) {
            let _ = self.slow_tx.send(SlowCmd::RefreshBattery);
        }
    }

    pub fn drain_replies(&self) -> Vec<SysReply> {
        let mut guard = self.replies.lock().unwrap();
        std::mem::take(&mut *guard)
    }
}

pub fn spawn(wake: Waker) -> SysWorkerHandle {
    let (fast_tx, fast_rx) = channel();
    let (slow_tx, slow_rx) = channel();
    let replies = Arc::new(Mutex::new(Vec::new()));
    let vol_refresh_queued = Arc::new(AtomicBool::new(false));
    let audio_refresh_queued = Arc::new(AtomicBool::new(false));
    let bat_refresh_queued = Arc::new(AtomicBool::new(false));

    let fast_replies = replies.clone();
    let fast_wake = wake.clone();
    let fast_vol = vol_refresh_queued.clone();
    let fast_audio = audio_refresh_queued.clone();
    std::thread::spawn(move || {
        run_fast(fast_rx, fast_replies, fast_wake, fast_vol, fast_audio);
    });

    let slow_replies = replies.clone();
    let slow_bat = bat_refresh_queued.clone();
    std::thread::spawn(move || {
        run_slow(slow_rx, slow_replies, wake, slow_bat);
    });

    SysWorkerHandle {
        fast_tx,
        slow_tx,
        replies,
        vol_refresh_queued,
        audio_refresh_queued,
        bat_refresh_queued,
    }
}

fn push_reply(replies: &Arc<Mutex<Vec<SysReply>>>, wake: &Waker, reply: SysReply) {
    replies.lock().unwrap().push(reply);
    wake.wake();
}

fn emit_volume_reply(
    replies: &Arc<Mutex<Vec<SysReply>>>,
    wake: &Waker,
    include_sinks: bool,
) {
    let volume = sysinfo::read_volume();
    if include_sinks {
        let sinks = sysinfo_extra::list_audio_sinks();
        push_reply(replies, wake, SysReply::Audio { volume, sinks });
    } else {
        push_reply(replies, wake, SysReply::Volume(volume));
    }
}

fn run_fast(
    rx: Receiver<FastCmd>,
    replies: Arc<Mutex<Vec<SysReply>>>,
    wake: Waker,
    vol_refresh_queued: Arc<AtomicBool>,
    audio_refresh_queued: Arc<AtomicBool>,
) {
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        while let Ok(more) = rx.try_recv() {
            batch.push(more);
        }
        // Coalesce bursty wheel scroll / slider drag updates within the batch.
        let mut vol_set: Option<u8> = None;
        let mut vol_delta: i32 = 0;
        let mut vol_sinks = false;
        let mut br_set: Option<u8> = None;
        let mut br_delta: i32 = 0;
        let mut sysload_req: Option<(u8, Option<NetSnapshot>, u64, String)> = None;
        let mut other: Vec<FastCmd> = Vec::new();

        for cmd in batch {
            match cmd {
                FastCmd::SetVolume { pct, include_sinks } => {
                    vol_set = Some(pct);
                    vol_delta = 0;
                    vol_sinks |= include_sinks;
                }
                FastCmd::StepVolume {
                    delta,
                    include_sinks,
                } => {
                    if let Some(p) = vol_set.as_mut() {
                        *p = (*p as i32 + delta).clamp(0, 150) as u8;
                    } else {
                        vol_delta = vol_delta.saturating_add(delta);
                    }
                    vol_sinks |= include_sinks;
                }
                FastCmd::SetBrightness(pct) => {
                    br_set = Some(pct);
                    br_delta = 0;
                }
                FastCmd::StepBrightness(delta) => {
                    if let Some(p) = br_set.as_mut() {
                        *p = (*p as i32 + delta).clamp(5, 100) as u8;
                    } else {
                        br_delta = br_delta.saturating_add(delta);
                    }
                }
                FastCmd::RefreshSysLoad {
                    cpu_pct,
                    net_prev,
                    now_ms,
                    iface,
                } => {
                    sysload_req = Some((cpu_pct, net_prev, now_ms, iface));
                }
                rest => other.push(rest),
            }
        }

        if let Some(pct) = vol_set {
            sysinfo_extra::set_volume_percent(pct);
            emit_volume_reply(&replies, &wake, vol_sinks);
        } else if vol_delta != 0 {
            sysinfo::adjust_volume(Some(vol_delta));
            emit_volume_reply(&replies, &wake, vol_sinks);
        }

        if let Some(pct) = br_set {
            sysinfo::set_brightness(pct);
            push_reply(&replies, &wake, SysReply::Brightness(sysinfo::read_brightness()));
        } else if br_delta != 0 {
            sysinfo::adjust_brightness(br_delta);
            push_reply(&replies, &wake, SysReply::Brightness(sysinfo::read_brightness()));
        }

        for cmd in other {
            match cmd {
                FastCmd::RefreshVolume => {
                    vol_refresh_queued.store(false, Ordering::Release);
                    let volume = sysinfo::read_volume();
                    push_reply(&replies, &wake, SysReply::Volume(volume));
                }
                FastCmd::RefreshAudio => {
                    audio_refresh_queued.store(false, Ordering::Release);
                    emit_volume_reply(&replies, &wake, true);
                }
                FastCmd::ToggleMute { include_sinks } => {
                    sysinfo::adjust_volume(None);
                    emit_volume_reply(&replies, &wake, include_sinks);
                }
                FastCmd::SetDefaultSink(id) => {
                    sysinfo_extra::set_default_sink(&id);
                    emit_volume_reply(&replies, &wake, true);
                }
                _ => {}
            }
        }

        if let Some((cpu_pct, mut net_prev, now_ms, iface)) = sysload_req {
            let detail =
                sysinfo_extra::read_sys_load_detail(cpu_pct, 6, &mut net_prev, now_ms, &iface);
            push_reply(&replies, &wake, SysReply::SysLoad { detail, net_prev });
        }
    }
}

fn run_slow(
    rx: Receiver<SlowCmd>,
    replies: Arc<Mutex<Vec<SysReply>>>,
    wake: Waker,
    bat_refresh_queued: Arc<AtomicBool>,
) {
    let mut last_battery: Option<Option<BatteryDetail>> = None;
    for cmd in rx {
        match cmd {
            SlowCmd::RefreshNet { rescan } => {
                let detail = sysinfo_extra::read_net_detail(rescan);
                push_reply(&replies, &wake, SysReply::Network(detail));
            }
            SlowCmd::SetWifiEnabled(on) => {
                sysinfo_extra::set_wifi_enabled(on);
                std::thread::sleep(std::time::Duration::from_millis(200));
                let detail = sysinfo_extra::read_net_detail(false);
                push_reply(&replies, &wake, SysReply::Network(detail));
            }
            SlowCmd::ConnectWifi(ssid) => {
                sysinfo_extra::connect_wifi_ssid(&ssid);
                let detail = sysinfo_extra::read_net_detail(false);
                push_reply(&replies, &wake, SysReply::Network(detail));
            }
            SlowCmd::RefreshBattery => {
                bat_refresh_queued.store(false, Ordering::Release);
                let detail = sysinfo::read_battery_detail();
                // Avoid waking calloop on batteryless desktops or unchanged readings.
                if last_battery.as_ref() != Some(&detail) {
                    last_battery = Some(detail.clone());
                    push_reply(&replies, &wake, SysReply::Battery(detail));
                }
            }
            SlowCmd::PersistDnd(dnd) => {
                crate::reload::persist_dnd(dnd);
            }
            SlowCmd::PersistNetIface(iface) => {
                sysinfo_extra::save_selected_iface(&iface);
            }
            SlowCmd::ReloadAssets {
                font_pair,
                icon_theme,
            } => {
                let fonts = font_pair.map(|(ui, cjk)| {
                    glass_ui::fonts::load_fonts_for_pair(&ui, &cjk).0
                });
                let icons = icon_theme.map(|theme| IconCache::new(&theme));
                push_reply(&replies, &wake, SysReply::Assets { fonts, icons });
            }
        }
    }
}
