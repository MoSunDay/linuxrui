//! Interactive frosted-glass panel popovers (zero XFCE / external heavy daemons):
//! - Calendar (`Clock` click)
//! - Notification Center (`NotifyBell` click)
//! - Brightness & Display (`Brightness` click)
//! - Battery Status (`Battery` click, on devices with a built-in battery)
//! - System Monitor (`SysLoad` click or `Ctrl+Shift+Esc`)
//! - Audio Volume & Output Devices (`Volume` click)
//! - Network & Wi-Fi (`Network` click)

mod audio_net;
mod basic;
mod battery;
mod sys_load;

use glass_ui::canvas::Canvas;
use glass_ui::fonts::FontScale;
use glass_ui::palette::GlassPalette;
use glass_ui::sysinfo::{BatteryDetail, VolumeStatus};
use glass_ui::sysinfo_extra::{AudioSink, NetDetail, SysLoadDetail};
use glass_ui::time::ClockParts;
use text_core::FontStack;

use crate::notify_model::HistoryItem;

pub(crate) const PAD: u32 = 14;
pub(crate) const MAX_SHOWN_HISTORY: usize = 6;
pub(crate) const MAX_SHOWN_SINKS: usize = 4;
pub(crate) const MAX_SHOWN_WIFIS: usize = 6;

/// Which interactive popover is currently mapped in `PanelState::popover_popup`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopoverKind {
    Calendar { year: i32, month: u32 },
    NotifyCenter,
    Battery,
    Brightness,
    SysLoad,
    Volume,
    Network,
}

/// Interactive hit target inside a popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopoverAction {
    CalendarPrev,
    CalendarNext,
    CalendarToday,
    ToggleDnd,
    ClearHistory,
    BrightnessStep(i32),
    BrightnessSet(u8),
    OpenDisplays,
    SysRefresh,
    SelectNetIface(usize),
    OpenTerminalMonitor,
    VolumeSet(u8),
    VolumeStep(i32),
    VolumeToggleMute,
    SelectSink(usize),
    ToggleWifi,
    WifiRescan,
    ConnectWifi(usize),
    OpenNetAdvanced,
    OpenBluetooth,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub(crate) fn contains(self, px: f64, py: f64) -> bool {
        px >= self.x as f64
            && px < (self.x + self.w) as f64
            && py >= self.y as f64
            && py < (self.y + self.h) as f64
    }
}

/// Immutable state snapshot passed into `paint_popover`.
pub struct PopoverView<'a> {
    pub today: ClockParts,
    pub history: &'a [HistoryItem],
    pub dnd: bool,
    pub battery_detail: Option<&'a BatteryDetail>,
    pub brightness: Option<u8>,
    pub sys_detail: &'a SysLoadDetail,
    pub volume: Option<VolumeStatus>,
    pub sinks: &'a [AudioSink],
    pub net_detail: &'a NetDetail,
    pub hover: Option<PopoverAction>,
    pub zh: bool,
    pub timezone: &'a str,
}

/// Compute logical `(width, height)` for the active popover.
#[allow(clippy::too_many_arguments)]
pub fn popover_size(
    kind: PopoverKind,
    font: FontScale,
    history_len: usize,
    battery_detail: Option<&BatteryDetail>,
    sys_detail: &SysLoadDetail,
    sinks_len: usize,
    net_detail: &NetDetail,
    zh: bool,
) -> (u32, u32) {
    match kind {
        PopoverKind::Calendar { .. } | PopoverKind::NotifyCenter | PopoverKind::Brightness => {
            basic::basic_size(kind, font, history_len)
        }
        PopoverKind::Battery => battery::battery_size(font, battery_detail, zh),
        PopoverKind::SysLoad => sys_load::sys_size(font, sys_detail),
        PopoverKind::Volume | PopoverKind::Network => {
            audio_net::audio_net_size(kind, font, sinks_len, net_detail)
        }
    }
}

/// Hit-test a logical `(x, y)` inside the active popover.
#[allow(clippy::too_many_arguments)]
pub fn hit_test(
    kind: PopoverKind,
    size: (u32, u32),
    font: FontScale,
    sys_detail: &SysLoadDetail,
    sinks_len: usize,
    net_detail: &NetDetail,
    x: f64,
    y: f64,
) -> Option<PopoverAction> {
    match kind {
        PopoverKind::Calendar { .. } | PopoverKind::NotifyCenter | PopoverKind::Brightness => {
            basic::basic_hit_test(kind, size, font, x, y)
        }
        PopoverKind::Battery => None,
        PopoverKind::SysLoad => sys_load::sys_hit_test(size, font, sys_detail, x, y),
        PopoverKind::Volume | PopoverKind::Network => {
            audio_net::audio_net_hit_test(kind, size, font, sinks_len, net_detail, x, y)
        }
    }
}

/// Paint the active frosted-glass popover directly into caller-owned SHM `dst`.
#[allow(clippy::too_many_arguments)]
pub fn paint_popover_into(
    dst: &mut [u8],
    kind: PopoverKind,
    width: u32,
    height: u32,
    scale: u32,
    pal: &GlassPalette,
    radius: u32,
    fonts: &FontStack,
    font: FontScale,
    view: &PopoverView<'_>,
) {
    let s = scale.clamp(1, 4);
    let bw = width * s;
    let bh = height * s;
    let mut c = Canvas::new(dst, bw, bh);
    c.clear_transparent();
    c.fill_glass_surface(0, 0, bw, bh, (radius * s) as f32, pal);

    match kind {
        PopoverKind::Calendar { year, month } => {
            basic::paint_calendar(
                &mut c, width, s, pal, fonts, font, year, month, view.today, view.hover, view.zh,
            );
        }
        PopoverKind::NotifyCenter => {
            basic::paint_notify_center(
                &mut c,
                width,
                s,
                pal,
                fonts,
                font,
                view.history,
                view.dnd,
                view.hover,
                view.zh,
                view.timezone,
            );
        }
        PopoverKind::Battery => {
            battery::paint_battery(
                &mut c,
                width,
                s,
                pal,
                fonts,
                font,
                view.battery_detail,
                view.zh,
            );
        }
        PopoverKind::Brightness => {
            basic::paint_brightness(
                &mut c,
                width,
                s,
                pal,
                fonts,
                font,
                view.brightness,
                view.hover,
                view.zh,
            );
        }
        PopoverKind::SysLoad => {
            sys_load::paint_sys_load(
                &mut c,
                width,
                s,
                pal,
                fonts,
                font,
                view.sys_detail,
                view.hover,
                view.zh,
            );
        }
        PopoverKind::Volume => {
            audio_net::paint_volume(
                &mut c,
                width,
                s,
                pal,
                fonts,
                font,
                view.volume,
                view.sinks,
                view.hover,
                view.zh,
            );
        }
        PopoverKind::Network => {
            audio_net::paint_network(
                &mut c,
                width,
                s,
                pal,
                fonts,
                font,
                view.net_detail,
                view.hover,
                view.zh,
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn paint_popover(
    kind: PopoverKind,
    width: u32,
    height: u32,
    scale: u32,
    pal: &GlassPalette,
    radius: u32,
    fonts: &FontStack,
    font: FontScale,
    view: &PopoverView<'_>,
) -> Vec<u8> {
    let s = scale.clamp(1, 4);
    let mut buf = vec![0u8; (width * s * height * s * 4) as usize];
    paint_popover_into(&mut buf, kind, width, height, s, pal, radius, fonts, font, view);
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use config_core::ThemePreference;
    use glass_ui::sysinfo::NetStatus;
    use glass_ui::sysinfo_extra::{ProcSummary, WifiNetwork};
    use glass_ui::time;

    #[test]
    fn calendar_brightness_and_system_hit_testing_works() {
        let font = FontScale::from_pt(12);
        let sys = SysLoadDetail {
            cpu_pct: 25,
            mem_used_mb: 4096,
            mem_total_mb: 16384,
            mem_pct: 25,
            net_iface: "wlp0s20f3".into(),
            net_selected: "auto".into(),
            net_ifaces: vec!["auto".into(), "wlp0s20f3".into(), "lo".into()],
            net_rx_bps: 1_250_000,
            net_tx_bps: 180_000,
            net_bar_pct: 68,
            load_avg: "0.42 0.38 0.30".into(),
            top_procs: vec![ProcSummary {
                pid: 100,
                name: "wayfire".into(),
                mem_mb: 120,
            }],
        };
        let net = NetDetail {
            status: NetStatus::Wifi("wlan0".into()),
            wifi_enabled: true,
            active_ssid: "HomeWiFi".into(),
            ip_addr: "192.168.1.5".into(),
            networks: vec![WifiNetwork {
                ssid: "HomeWiFi".into(),
                signal: 90,
                active: true,
                secured: true,
            }],
        };
        let cal_sz = popover_size(
            PopoverKind::Calendar {
                year: 2026,
                month: 12,
            },
            font,
            0,
            None,
            &sys,
            0,
            &net,
            true,
        );
        assert_eq!(
            hit_test(
                PopoverKind::Calendar {
                    year: 2026,
                    month: 12
                },
                cal_sz,
                font,
                &sys,
                0,
                &net,
                20.0,
                24.0
            ),
            Some(PopoverAction::CalendarPrev)
        );

        let vol_sz = popover_size(PopoverKind::Volume, font, 0, None, &sys, 2, &net, true);
        let vol_hit = hit_test(
            PopoverKind::Volume,
            vol_sz,
            font,
            &sys,
            2,
            &net,
            (vol_sz.0 / 2) as f64,
            65.0,
        );
        assert!(matches!(vol_hit, Some(PopoverAction::VolumeSet(_))));

        let net_sz = popover_size(PopoverKind::Network, font, 0, None, &sys, 0, &net, true);
        let pal = GlassPalette::from_params(ThemePreference::Dark, 78, true);
        let (fonts, _) = glass_ui::fonts::load_fonts_for_family("Noto Sans");
        let bat_detail = BatteryDetail {
            status: glass_ui::sysinfo::BatteryStatus {
                percent: 27,
                state: glass_ui::sysinfo::BatteryState::Charging,
                ac_online: true,
            },
            power_uw: Some(30_000_000),
            energy_now_uwh: Some(13_900_000),
            energy_full_uwh: Some(50_700_000),
            energy_design_uwh: Some(46_530_000),
            time_remaining_mins: Some(74),
            health_pct: Some(100),
            cycle_count: Some(1),
            units: vec![],
        };
        let view = PopoverView {
            today: time::utc_parts(1_796_900_000),
            history: &[],
            dnd: false,
            battery_detail: Some(&bat_detail),
            brightness: Some(70),
            sys_detail: &sys,
            volume: Some(VolumeStatus {
                percent: 60,
                muted: false,
            }),
            sinks: &[],
            net_detail: &net,
            hover: None,
            zh: true,
            timezone: "local",
        };
        let buf = paint_popover(
            PopoverKind::Network,
            net_sz.0,
            net_sz.1,
            1,
            &pal,
            12,
            &fonts,
            font,
            &view,
        );
        assert_eq!(buf.len(), (net_sz.0 * net_sz.1 * 4) as usize);
        let sys_sz = popover_size(PopoverKind::SysLoad, font, 0, None, &sys, 0, &net, true);
        let buf2 = paint_popover(
            PopoverKind::SysLoad,
            sys_sz.0,
            sys_sz.1,
            1,
            &pal,
            12,
            &fonts,
            font,
            &view,
        );
        assert_eq!(buf2.len(), (sys_sz.0 * sys_sz.1 * 4) as usize);
        let bat_sz = popover_size(
            PopoverKind::Battery,
            font,
            0,
            Some(&bat_detail),
            &sys,
            0,
            &net,
            true,
        );
        let buf3 = paint_popover(
            PopoverKind::Battery,
            bat_sz.0,
            bat_sz.1,
            2,
            &pal,
            12,
            &fonts,
            font,
            &view,
        );
        assert_eq!(buf3.len(), (bat_sz.0 * 2 * bat_sz.1 * 2 * 4) as usize);
    }
}
