//! On-demand background worker for panel audio/network popover commands.
//!
//! Sleeps on `mpsc::Receiver` when idle (zero background polling/CPU) and wakes
//! the panel calloop event loop via [`Waker`] when fresh volume/sink/Wi-Fi data
//! is ready so clicking Volume/Wi-Fi opens the popover in <1ms without blocking.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use glass_ui::sysinfo::{self, VolumeStatus};
use glass_ui::sysinfo_extra::{self, AudioSink, NetDetail};

use crate::wake::Waker;

pub enum SysCmd {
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
}

pub enum SysReply {
    Audio {
        volume: Option<VolumeStatus>,
        sinks: Vec<AudioSink>,
    },
    Brightness(Option<u8>),
    Network(NetDetail),
}

pub struct SysWorkerHandle {
    tx: Sender<SysCmd>,
    replies: Arc<Mutex<Vec<SysReply>>>,
}

impl SysWorkerHandle {
    pub fn send(&self, cmd: SysCmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn drain_replies(&self) -> Vec<SysReply> {
        let mut guard = self.replies.lock().unwrap();
        std::mem::take(&mut *guard)
    }
}

pub fn spawn(wake: Waker) -> SysWorkerHandle {
    let (tx, rx) = channel();
    let replies = Arc::new(Mutex::new(Vec::new()));
    let worker_replies = replies.clone();
    std::thread::spawn(move || run(rx, worker_replies, wake));
    SysWorkerHandle { tx, replies }
}

fn push_reply(replies: &Arc<Mutex<Vec<SysReply>>>, wake: &Waker, reply: SysReply) {
    replies.lock().unwrap().push(reply);
    wake.wake();
}

fn run(rx: Receiver<SysCmd>, replies: Arc<Mutex<Vec<SysReply>>>, wake: Waker) {
    for cmd in rx {
        match cmd {
            SysCmd::RefreshAudio => {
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
        }
    }
}
