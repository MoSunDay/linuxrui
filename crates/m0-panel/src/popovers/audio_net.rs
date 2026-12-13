//! Native frosted-glass Audio Volume & Network/Wi-Fi popovers.

use glass_ui::canvas::Canvas;
use glass_ui::fonts::{shape_elided, FontScale};
use glass_ui::palette::GlassPalette;
use glass_ui::sysinfo::{NetStatus, VolumeStatus};
use glass_ui::sysinfo_extra::{AudioSink, NetDetail};
use text_core::FontStack;

use super::sys_load::{btn_h_of, draw_button};
use super::{PopoverAction, PopoverKind, Rect, MAX_SHOWN_SINKS, MAX_SHOWN_WIFIS, PAD};

fn row_h_of(font: FontScale) -> u32 {
    (font.body_px + 14).max(32)
}

pub(crate) fn audio_net_size(
    kind: PopoverKind,
    font: FontScale,
    sinks_len: usize,
    net: &NetDetail,
) -> (u32, u32) {
    let header_h = (font.title_px + 16).max(32);
    let btn_h = btn_h_of(font);
    let row_h = row_h_of(font);
    match kind {
        PopoverKind::Volume => {
            let w = (font.body_px * 21).clamp(300, 400);
            let shown = sinks_len.min(MAX_SHOWN_SINKS) as u32;
            let sinks_block = if shown == 0 {
                0
            } else {
                24 + shown * (row_h + 6)
            };
            let h = PAD * 2
                + header_h
                + 12
                + 28
                + 12
                + btn_h
                + if sinks_block > 0 { 12 + sinks_block } else { 0 };
            (w, h)
        }
        PopoverKind::Network => {
            let w = (font.body_px * 22).clamp(320, 420);
            let info_h = (font.small_px + 12).max(24);
            let shown = net.networks.len().min(MAX_SHOWN_WIFIS) as u32;
            let list_h = if !net.wifi_enabled || shown == 0 {
                row_h + 8
            } else {
                shown * (row_h + 6)
            };
            let h = PAD * 2 + header_h + 8 + info_h + 10 + list_h + 10 + btn_h;
            (w, h)
        }
        _ => (320, 220),
    }
}

struct VolLayout {
    mute: Rect,
    slider: Rect,
    minus: Rect,
    plus: Rect,
    sinks_y: u32,
    row_h: u32,
}

fn vol_layout(w: u32, font: FontScale) -> VolLayout {
    let header_h = (font.title_px + 16).max(32);
    let btn_h = btn_h_of(font);
    let row_h = row_h_of(font);
    let mute_w = (font.small_px * 5 + 22).clamp(68, 108);
    let mute = Rect {
        x: w.saturating_sub(PAD + mute_w),
        y: PAD + 2,
        w: mute_w,
        h: header_h.saturating_sub(4),
    };
    let slider_y = PAD + header_h + 12;
    let slider = Rect {
        x: PAD,
        y: slider_y,
        w: w.saturating_sub(PAD * 2),
        h: 28,
    };
    let btn_y = slider_y + slider.h + 12;
    let half_w = slider.w.saturating_sub(10) / 2;
    let minus = Rect {
        x: PAD,
        y: btn_y,
        w: half_w,
        h: btn_h,
    };
    let plus = Rect {
        x: PAD + half_w + 10,
        y: btn_y,
        w: slider.w.saturating_sub(half_w + 10),
        h: btn_h,
    };
    VolLayout {
        mute,
        slider,
        minus,
        plus,
        sinks_y: btn_y + btn_h + 12,
        row_h,
    }
}

struct NetLayout {
    toggle: Rect,
    rescan: Rect,
    info_y: u32,
    list_y: u32,
    row_h: u32,
    adv_btn: Rect,
    bt_btn: Rect,
}

fn net_layout(w: u32, h: u32, font: FontScale) -> NetLayout {
    let header_h = (font.title_px + 16).max(32);
    let btn_h = btn_h_of(font);
    let row_h = row_h_of(font);
    let rescan_w = (font.small_px * 4 + 18).clamp(56, 86);
    let toggle_w = (font.small_px * 5 + 20).clamp(68, 108);
    let rescan = Rect {
        x: w.saturating_sub(PAD + rescan_w),
        y: PAD + 2,
        w: rescan_w,
        h: header_h.saturating_sub(4),
    };
    let toggle = Rect {
        x: rescan.x.saturating_sub(toggle_w + 8),
        y: PAD + 2,
        w: toggle_w,
        h: header_h.saturating_sub(4),
    };
    let info_y = PAD + header_h + 8;
    let info_h = (font.small_px + 12).max(24);
    let list_y = info_y + info_h + 10;
    let footer_y = h.saturating_sub(PAD + btn_h);
    let full_w = w.saturating_sub(PAD * 2);
    let bt_w = (full_w * 42 / 100).max(88);
    let adv_w = full_w.saturating_sub(bt_w + 8);
    let adv_btn = Rect {
        x: PAD,
        y: footer_y,
        w: adv_w,
        h: btn_h,
    };
    let bt_btn = Rect {
        x: PAD + adv_w + 8,
        y: footer_y,
        w: bt_w,
        h: btn_h,
    };
    NetLayout {
        toggle,
        rescan,
        info_y,
        list_y,
        row_h,
        adv_btn,
        bt_btn,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn audio_net_hit_test(
    kind: PopoverKind,
    size: (u32, u32),
    font: FontScale,
    sinks_len: usize,
    net: &NetDetail,
    x: f64,
    y: f64,
) -> Option<PopoverAction> {
    match kind {
        PopoverKind::Volume => {
            let l = vol_layout(size.0, font);
            if l.mute.contains(x, y) {
                Some(PopoverAction::VolumeToggleMute)
            } else if l.slider.contains(x, y) {
                let ratio = ((x - l.slider.x as f64) / l.slider.w.max(1) as f64).clamp(0.0, 1.0);
                let pct = (ratio * 100.0).round().clamp(0.0, 100.0) as u8;
                Some(PopoverAction::VolumeSet(pct))
            } else if l.minus.contains(x, y) {
                Some(PopoverAction::VolumeStep(-5))
            } else if l.plus.contains(x, y) {
                Some(PopoverAction::VolumeStep(5))
            } else {
                let shown = sinks_len.min(MAX_SHOWN_SINKS);
                let start_y = l.sinks_y + 24;
                for idx in 0..shown {
                    let row = Rect {
                        x: PAD,
                        y: start_y + idx as u32 * (l.row_h + 6),
                        w: size.0.saturating_sub(PAD * 2),
                        h: l.row_h,
                    };
                    if row.contains(x, y) {
                        return Some(PopoverAction::SelectSink(idx));
                    }
                }
                None
            }
        }
        PopoverKind::Network => {
            let l = net_layout(size.0, size.1, font);
            if l.toggle.contains(x, y) {
                Some(PopoverAction::ToggleWifi)
            } else if l.rescan.contains(x, y) {
                Some(PopoverAction::WifiRescan)
            } else if l.adv_btn.contains(x, y) {
                Some(PopoverAction::OpenNetAdvanced)
            } else if l.bt_btn.contains(x, y) {
                Some(PopoverAction::OpenBluetooth)
            } else if net.wifi_enabled {
                let shown = net.networks.len().min(MAX_SHOWN_WIFIS);
                for idx in 0..shown {
                    let row = Rect {
                        x: PAD,
                        y: l.list_y + idx as u32 * (l.row_h + 6),
                        w: size.0.saturating_sub(PAD * 2),
                        h: l.row_h,
                    };
                    if row.contains(x, y) {
                        return Some(PopoverAction::ConnectWifi(idx));
                    }
                }
                None
            } else {
                None
            }
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_volume(
    c: &mut Canvas<'_>,
    w: u32,
    s: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    font: FontScale,
    vol: Option<VolumeStatus>,
    sinks: &[AudioSink],
    hover: Option<PopoverAction>,
    zh: bool,
) {
    let f = font.scaled(s);
    let l = vol_layout(w, font);
    let (pct, muted) = match vol {
        Some(v) => (v.percent, v.muted),
        None => (0, false),
    };
    let icon_sz = font.body_px.clamp(16, 22) * s;
    c.draw_volume_icon(
        (PAD * s) as i32,
        ((PAD + 4) * s) as i32,
        icon_sz,
        muted,
        pal.accent,
    );
    let title = if zh {
        format!("音量 {pct}%")
    } else {
        format!("Volume {pct}%")
    };
    let tsh = shape_elided(
        fonts,
        &title,
        f.title_px,
        l.mute.x.saturating_sub(PAD + 34) * s,
    );
    c.draw_shaped(
        (PAD * s + icon_sz + 8 * s) as i32,
        ((PAD + 3) * s) as i32,
        &tsh,
        pal.text,
    );
    draw_button(
        c,
        l.mute,
        s,
        pal,
        fonts,
        f.small_px,
        match (zh, muted) {
            (true, true) => "已静音",
            (true, false) => "静音",
            (false, true) => "Muted",
            (false, false) => "Mute",
        },
        hover == Some(PopoverAction::VolumeToggleMute),
        muted,
    );

    let tr_x = l.slider.x * s;
    let tr_y = (l.slider.y + 8) * s;
    let tr_w = l.slider.w * s;
    let tr_h = 12 * s;
    c.fill_rounded_rect(
        tr_x as i32,
        tr_y as i32,
        tr_w,
        tr_h,
        (6 * s) as f32,
        pal.pill_bg,
    );
    let fill_w = ((tr_w as u64 * u64::from(pct.min(100))) / 100) as u32;
    if fill_w > 0 {
        let fill_col = if muted { pal.text_muted } else { pal.accent };
        c.fill_rounded_rect(
            tr_x as i32,
            tr_y as i32,
            fill_w.max(tr_h).min(tr_w),
            tr_h,
            (6 * s) as f32,
            fill_col,
        );
    }

    draw_button(
        c,
        l.minus,
        s,
        pal,
        fonts,
        f.body_px,
        "-5%",
        hover == Some(PopoverAction::VolumeStep(-5)),
        false,
    );
    draw_button(
        c,
        l.plus,
        s,
        pal,
        fonts,
        f.body_px,
        "+5%",
        hover == Some(PopoverAction::VolumeStep(5)),
        false,
    );

    if !sinks.is_empty() {
        let hdr = if zh { "输出设备" } else { "Output Devices" };
        let hsh = fonts.shape(hdr, f.small_px);
        c.draw_shaped(
            (PAD * s) as i32,
            (l.sinks_y * s) as i32,
            &hsh,
            pal.text_muted,
        );
        let row_w = w.saturating_sub(PAD * 2);
        for (idx, sink) in sinks.iter().take(MAX_SHOWN_SINKS).enumerate() {
            let rect = Rect {
                x: PAD,
                y: l.sinks_y + 24 + idx as u32 * (l.row_h + 6),
                w: row_w,
                h: l.row_h,
            };
            let is_h = hover == Some(PopoverAction::SelectSink(idx));
            let bg = if sink.is_default {
                pal.accent_soft
            } else if is_h {
                pal.pill_hover
            } else {
                pal.pill_bg
            };
            let ink = if sink.is_default {
                pal.text_on_accent
            } else {
                pal.text
            };
            c.fill_rounded_rect(
                (rect.x * s) as i32,
                (rect.y * s) as i32,
                rect.w * s,
                rect.h * s,
                (7 * s) as f32,
                bg,
            );
            let label = if sink.is_default {
                format!("● {}", sink.name)
            } else {
                sink.name.clone()
            };
            let sh = shape_elided(
                fonts,
                &label,
                f.small_px,
                (rect.w * s).saturating_sub(20 * s),
            );
            let ty = (rect.y * s) as i32 + ((rect.h * s).saturating_sub(sh.height_px) / 2) as i32;
            c.draw_shaped(((rect.x + 10) * s) as i32, ty, &sh, ink);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_network(
    c: &mut Canvas<'_>,
    w: u32,
    s: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    font: FontScale,
    net: &NetDetail,
    hover: Option<PopoverAction>,
    zh: bool,
) {
    let h = audio_net_size(PopoverKind::Network, font, 0, net).1;
    let f = font.scaled(s);
    let l = net_layout(w, h, font);

    let title = if zh {
        "网络与 Wi-Fi"
    } else {
        "Network & Wi-Fi"
    };
    let tsh = shape_elided(
        fonts,
        title,
        f.title_px,
        l.toggle.x.saturating_sub(PAD + 8) * s,
    );
    c.draw_shaped((PAD * s) as i32, ((PAD + 3) * s) as i32, &tsh, pal.text);
    draw_button(
        c,
        l.toggle,
        s,
        pal,
        fonts,
        f.small_px,
        match (zh, net.wifi_enabled) {
            (true, true) => "Wi-Fi 开",
            (true, false) => "Wi-Fi 关",
            (false, true) => "Wi-Fi On",
            (false, false) => "Wi-Fi Off",
        },
        net.wifi_enabled || hover == Some(PopoverAction::ToggleWifi),
        false,
    );
    draw_button(
        c,
        l.rescan,
        s,
        pal,
        fonts,
        f.small_px,
        if zh { "扫描" } else { "Scan" },
        hover == Some(PopoverAction::WifiRescan),
        false,
    );

    let info_line = match &net.status {
        NetStatus::Wifi(ifname) => {
            let ssid = if net.active_ssid.is_empty() {
                ifname.as_str()
            } else {
                net.active_ssid.as_str()
            };
            if net.ip_addr.is_empty() {
                format!("Wi-Fi: {ssid}")
            } else {
                format!("Wi-Fi: {ssid} · {}", net.ip_addr)
            }
        }
        NetStatus::Ethernet(ifname) => {
            if net.ip_addr.is_empty() {
                format!("Ethernet: {ifname}")
            } else {
                format!("Ethernet: {ifname} · {}", net.ip_addr)
            }
        }
        NetStatus::Offline => {
            if zh {
                "未连接网络".into()
            } else {
                "Offline".into()
            }
        }
    };
    let ish = shape_elided(fonts, &info_line, f.small_px, w.saturating_sub(PAD * 2) * s);
    c.draw_shaped((PAD * s) as i32, (l.info_y * s) as i32, &ish, pal.accent);

    let row_w = w.saturating_sub(PAD * 2);
    if !net.wifi_enabled || net.networks.is_empty() {
        let msg = if !net.wifi_enabled {
            if zh {
                "Wi-Fi 已关闭"
            } else {
                "Wi-Fi is turned off"
            }
        } else if zh {
            "正在扫描附近 Wi-Fi..."
        } else {
            "Scanning Wi-Fi networks..."
        };
        let msh = shape_elided(fonts, msg, f.small_px, row_w * s);
        c.draw_shaped(
            (PAD * s) as i32,
            ((l.list_y + 8) * s) as i32,
            &msh,
            pal.text_muted,
        );
    } else {
        for (idx, ap) in net.networks.iter().take(MAX_SHOWN_WIFIS).enumerate() {
            let rect = Rect {
                x: PAD,
                y: l.list_y + idx as u32 * (l.row_h + 6),
                w: row_w,
                h: l.row_h,
            };
            let is_h = hover == Some(PopoverAction::ConnectWifi(idx));
            let bg = if ap.active {
                pal.accent_soft
            } else if is_h {
                pal.pill_hover
            } else {
                pal.pill_bg
            };
            let ink = if ap.active {
                pal.text_on_accent
            } else {
                pal.text
            };
            c.fill_rounded_rect(
                (rect.x * s) as i32,
                (rect.y * s) as i32,
                rect.w * s,
                rect.h * s,
                (7 * s) as f32,
                bg,
            );
            let sig = format!("{}%{}", ap.signal, if ap.secured { " ·" } else { "" });
            let ssh = fonts.shape(&sig, f.small_px);
            let sx = (rect.x + rect.w) * s - ssh.width_px - 10 * s;
            let sy = (rect.y * s) as i32 + ((rect.h * s).saturating_sub(ssh.height_px) / 2) as i32;
            c.draw_shaped(
                sx as i32,
                sy,
                &ssh,
                if ap.active {
                    pal.text_on_accent
                } else {
                    pal.text_muted
                },
            );
            let name = if ap.active {
                format!("● {}", ap.ssid)
            } else {
                ap.ssid.clone()
            };
            let nsh = shape_elided(
                fonts,
                &name,
                f.small_px,
                (rect.w * s).saturating_sub(ssh.width_px + 28 * s),
            );
            let ny = (rect.y * s) as i32 + ((rect.h * s).saturating_sub(nsh.height_px) / 2) as i32;
            c.draw_shaped(((rect.x + 10) * s) as i32, ny, &nsh, ink);
        }
    }

    draw_button(
        c,
        l.adv_btn,
        s,
        pal,
        fonts,
        f.small_px,
        if zh {
            "高级网络配置"
        } else {
            "Network Editor"
        },
        hover == Some(PopoverAction::OpenNetAdvanced),
        false,
    );
    draw_button(
        c,
        l.bt_btn,
        s,
        pal,
        fonts,
        f.small_px,
        if zh { "蓝牙管理" } else { "Bluetooth" },
        hover == Some(PopoverAction::OpenBluetooth),
        false,
    );
}
