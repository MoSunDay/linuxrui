//! On-demand background worker for panel audio/network popover commands.
//!
//! Sleeps on `mpsc::Receiver` when idle (zero background polling/CPU) and wakes
//! the panel calloop event loop via [`Waker`] when fresh volume/sink/Wi-Fi data
//! is ready so clicking Volume/Wi-Fi opens the popover in <1ms without blocking.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use glass_ui::sysinfo::{self, VolumeStatus};
use glass_ui::sysinfo_extra::{self, AudioSink, NetDetail, NetSnapshot, SysLoadDetail};

use crate::wake::Waker;

pub enum SysCmd {
    RefreshVolume,
    RefreshAudio,
    SetVolume(u8),
    StepVolume(i32),
    ToggleMute,
    SetDefaultSink(String),
    SetBrightness(u8),
    StepBrightness(i32),
    RefreshNet { rescan: bool },
    SetWifiEnabled(bool),
    ConnectWifi(String),
    RefreshSysLoad {
        cpu_pct: u8,
        net_prev: Option<NetSnapshot>,
        now_ms: u64,
        iface: String,
    },
    PersistDnd(bool),
}

pub enum SysReply {
    Volume(Option<VolumeStatus>),
    Audio {
        volume: Option<VolumeStatus>,
        sinks: Vec<AudioSink>,
    },
    Brightness(Option<u8>),
    Network(NetDetail),
    SysLoad {
        detail: SysLoadDetail,
        net_prev: Option<NetSnapshot>,
    },
}

pub struct SysWorkerHandle {
    tx: Sender<SysCmd>,
    replies: Arc<Mutex<Vec<SysReply>>>,
    vol_refresh_queued: Arc<AtomicBool>,
    audio_refresh_queued: Arc<AtomicBool>,
}

impl SysWorkerHandle {
    pub fn send(&self, cmd: SysCmd) {
        let _ = self.tx.send(cmd);
    }

    /// Coalesced fast volume-only refresh (used by external Fn / audio-change
    /// events so rapid key repeat never builds a subprocess backlog).
    pub fn request_volume_refresh(&self) {
        if !self.vol_refresh_queued.swap(true, Ordering::AcqRel) {
            let _ = self.tx.send(SysCmd::RefreshVolume);
        }
    }

    /// Coalesced full audio refresh (volume + sink list) when the Volume
    /// popover is open and output topology changes.
    pub fn request_audio_refresh(&self) {
        if !self.audio_refresh_queued.swap(true, Ordering::AcqRel) {
            let _ = self.tx.send(SysCmd::RefreshAudio);
        }
    }

    pub fn drain_replies(&self) -> Vec<SysReply> {
        let mut guard = self.replies.lock().unwrap();
        std::mem::take(&mut *guard)
    }
}

pub fn spawn(wake: Waker) -> SysWorkerHandle {
    let (tx, rx) = channel();
    let replies = Arc::new(Mutex::new(Vec::new()));
    let vol_refresh_queued = Arc::new(AtomicBool::new(false));
    let audio_refresh_queued = Arc::new(AtomicBool::new(false));
    let worker_replies = replies.clone();
    let worker_vol_flag = vol_refresh_queued.clone();
    let worker_audio_flag = audio_refresh_queued.clone();
    std::thread::spawn(move || run(rx, worker_replies, wake, worker_vol_flag, worker_audio_flag));
    SysWorkerHandle {
        tx,
        replies,
        vol_refresh_queued,
        audio_refresh_queued,
    }
}

fn push_reply(replies: &Arc<Mutex<Vec<SysReply>>>, wake: &Waker, reply: SysReply) {
    replies.lock().unwrap().push(reply);
    wake.wake();
}

fn run(
    rx: Receiver<SysCmd>,
    replies: Arc<Mutex<Vec<SysReply>>>,
    wake: Waker,
    vol_refresh_queued: Arc<AtomicBool>,
    audio_refresh_queued: Arc<AtomicBool>,
) {
    for cmd in rx {
        match cmd {
            SysCmd::RefreshVolume => {
                // Clear before reading so any event arriving mid-query queues
                // one trailing refresh and never leaves a stale percentage.
                vol_refresh_queued.store(false, Ordering::Release);
                let volume = sysinfo::read_volume();
                push_reply(&replies, &wake, SysReply::Volume(volume));
            }
            SysCmd::RefreshAudio => {
                audio_refresh_queued.store(false, Ordering::Release);
                let volume = sysinfo::read_volume();
                let sinks = sysinfo_extra::list_audio_sinks();
                push_reply(&replies, &wake, SysReply::Audio { volume, sinks });
            }
            SysCmd::SetVolume(pct) => {
                sysinfo_extra::set_volume_percent(pct);
                let volume = sysinfo::read_volume();
                let sinks = sysinfo_extra::list_audio_sinks();
                push_reply(&replies, &wake, SysReply::Audio { volume, sinks });
            }
            SysCmd::StepVolume(delta) => {
                sysinfo::adjust_volume(Some(delta));
                let volume = sysinfo::read_volume();
                let sinks = sysinfo_extra::list_audio_sinks();
                push_reply(&replies, &wake, SysReply::Audio { volume, sinks });
            }
            SysCmd::ToggleMute => {
                sysinfo::adjust_volume(None);
                let volume = sysinfo::read_volume();
                let sinks = sysinfo_extra::list_audio_sinks();
                push_reply(&replies, &wake, SysReply::Audio { volume, sinks });
            }
            SysCmd::SetDefaultSink(id) => {
                sysinfo_extra::set_default_sink(&id);
                let volume = sysinfo::read_volume();
                let sinks = sysinfo_extra::list_audio_sinks();
                push_reply(&replies, &wake, SysReply::Audio { volume, sinks });
            }
            SysCmd::SetBrightness(pct) => {
                sysinfo::set_brightness(pct);
                push_reply(
                    &replies,
                    &wake,
                    SysReply::Brightness(sysinfo::read_brightness()),
                );
            }
            SysCmd::StepBrightness(delta) => {
                sysinfo::adjust_brightness(delta);
                push_reply(
                    &replies,
                    &wake,
                    SysReply::Brightness(sysinfo::read_brightness()),
                );
            }
            SysCmd::RefreshNet { rescan } => {
                let detail = sysinfo_extra::read_net_detail(rescan);
                push_reply(&replies, &wake, SysReply::Network(detail));
            }
            SysCmd::SetWifiEnabled(on) => {
                sysinfo_extra::set_wifi_enabled(on);
                std::thread::sleep(std::time::Duration::from_millis(200));
                let detail = sysinfo_extra::read_net_detail(false);
                push_reply(&replies, &wake, SysReply::Network(detail));
            }
            SysCmd::ConnectWifi(ssid) => {
                sysinfo_extra::connect_wifi_ssid(&ssid);
                let detail = sysinfo_extra::read_net_detail(false);
                push_reply(&replies, &wake, SysReply::Network(detail));
            }
            SysCmd::RefreshSysLoad {
                cpu_pct,
                mut net_prev,
                now_ms,
                iface,
            } => {
                let detail =
                    sysinfo_extra::read_sys_load_detail(cpu_pct, 6, &mut net_prev, now_ms, &iface);
                push_reply(&replies, &wake, SysReply::SysLoad { detail, net_prev });
            }
            SysCmd::PersistDnd(dnd) => {
                crate::reload::persist_dnd(dnd);
            }
        }
    }
}
