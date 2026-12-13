//! Native frosted-glass System Monitor popover (CPU / Memory / Network + NIC selector + top processes).

use glass_ui::canvas::Canvas;
use glass_ui::fonts::{shape_elided, FontScale};
use glass_ui::palette::{GlassPalette, Rgba};
use glass_ui::sysinfo_extra::{format_net_rate, SysLoadDetail};
use text_core::FontStack;

use super::{PopoverAction, Rect, PAD};

const MAX_SHOWN_IFACES: usize = 4;

pub(crate) fn btn_h_of(font: FontScale) -> u32 {
    (font.body_px + 16).max(34)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_button(
    c: &mut Canvas<'_>,
    rect: Rect,
    s: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    px: u32,
    label: &str,
    active: bool,
    danger: bool,
) {
    let bg = if danger {
        Rgba::new(pal.danger.r, pal.danger.g, pal.danger.b, 190)
    } else if active {
        pal.accent_soft
    } else {
        pal.pill_bg
    };
    let ink = if active || danger {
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
    let sh = shape_elided(fonts, label, px, (rect.w * s).saturating_sub(12 * s));
    let tx = (rect.x * s) as i32 + ((rect.w * s).saturating_sub(sh.width_px) / 2) as i32;
    let ty = (rect.y * s) as i32 + ((rect.h * s).saturating_sub(sh.height_px) / 2) as i32;
    c.draw_shaped(tx, ty, &sh, ink);
}

pub(crate) fn sys_size(font: FontScale, sys: &SysLoadDetail) -> (u32, u32) {
    let header_h = (font.title_px + 16).max(32);
    let btn_h = btn_h_of(font);
    let w = (font.body_px * 23).clamp(340, 440);
    let metric_h = (font.small_px + 22).max(34);
    let nic_row_h = (font.small_px + 16).max(28);
    let procs = sys.top_procs.len().min(6) as u32;
    let proc_h = (font.small_px + 12).max(24);
    let procs_block = if procs == 0 {
        proc_h
    } else {
        procs * proc_h + 22
    };
    let h = PAD * 2 + header_h + 10 + metric_h * 3 + 6 + nic_row_h + 12 + procs_block + 12 + btn_h;
    (w, h)
}

struct SysLayout {
    refresh: Rect,
    metrics_y: u32,
    metric_h: u32,
    nic_y: u32,
    nic_h: u32,
    nic_rects: Vec<Rect>,
    procs_y: u32,
    proc_h: u32,
    terminal_btn: Rect,
}

fn sys_layout(w: u32, h: u32, font: FontScale, iface_count: usize) -> SysLayout {
    let header_h = (font.title_px + 16).max(32);
    let btn_h = btn_h_of(font);
    let ref_w = (font.small_px * 4 + 20).clamp(58, 90);
    let refresh = Rect {
        x: w.saturating_sub(PAD + ref_w),
        y: PAD + 2,
        w: ref_w,
        h: header_h.saturating_sub(4),
    };
    let metrics_y = PAD + header_h + 10;
    let metric_h = (font.small_px + 22).max(34);
    let nic_y = metrics_y + metric_h * 3 + 4;
    let nic_h = (font.small_px + 14).max(26);
    let label_w = (font.small_px * 3 + 10).clamp(40, 56);
    let shown = iface_count.min(MAX_SHOWN_IFACES);
    let mut nic_rects = Vec::with_capacity(shown);
    if shown > 0 {
        let gap = 6u32;
        let x0 = PAD + label_w;
        let avail = w.saturating_sub(x0 + PAD);
        let total_gaps = gap * (shown as u32).saturating_sub(1);
        let pill_w = (avail.saturating_sub(total_gaps) / shown as u32).max(46);
        for i in 0..shown {
            nic_rects.push(Rect {
                x: x0 + i as u32 * (pill_w + gap),
                y: nic_y,
                w: pill_w,
                h: nic_h,
            });
        }
    }
    let procs_y = nic_y + nic_h + 12;
    let proc_h = (font.small_px + 12).max(24);
    let terminal_btn = Rect {
        x: PAD,
        y: h.saturating_sub(PAD + btn_h),
        w: w.saturating_sub(PAD * 2),
        h: btn_h,
    };
    SysLayout {
        refresh,
        metrics_y,
        metric_h,
        nic_y,
        nic_h,
        nic_rects,
        procs_y,
        proc_h,
        terminal_btn,
    }
}

pub(crate) fn sys_hit_test(
    size: (u32, u32),
    font: FontScale,
    sys: &SysLoadDetail,
    x: f64,
    y: f64,
) -> Option<PopoverAction> {
    let l = sys_layout(size.0, size.1, font, sys.net_ifaces.len());
    if l.refresh.contains(x, y) {
        return Some(PopoverAction::SysRefresh);
    }
    for (idx, rect) in l.nic_rects.iter().enumerate() {
        if rect.contains(x, y) {
            return Some(PopoverAction::SelectNetIface(idx));
        }
    }
    if l.terminal_btn.contains(x, y) {
        return Some(PopoverAction::OpenTerminalMonitor);
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_sys_load(
    c: &mut Canvas<'_>,
    w: u32,
    s: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    font: FontScale,
    sys: &SysLoadDetail,
    hover: Option<PopoverAction>,
    zh: bool,
) {
    let h = sys_size(font, sys).1;
    let f = font.scaled(s);
    let l = sys_layout(w, h, font, sys.net_ifaces.len());

    let title = if zh {
        "系统资源监视"
    } else {
        "System Monitor"
    };
    let tsh = shape_elided(
        fonts,
        title,
        f.title_px,
        l.refresh.x.saturating_sub(PAD + 8) * s,
    );
    c.draw_shaped((PAD * s) as i32, ((PAD + 3) * s) as i32, &tsh, pal.text);
    draw_button(
        c,
        l.refresh,
        s,
        pal,
        fonts,
        f.small_px,
        if zh { "刷新" } else { "Refresh" },
        hover == Some(PopoverAction::SysRefresh),
        false,
    );

    let inner_w = w.saturating_sub(PAD * 2) * s;
    let mem_txt = format!(
        "{:.1} / {:.1} GiB ({}%)",
        sys.mem_used_mb as f32 / 1024.0,
        (sys.mem_total_mb.max(1)) as f32 / 1024.0,
        sys.mem_pct
    );
    let cpu_txt = if sys.load_avg.is_empty() {
        format!("{}%", sys.cpu_pct)
    } else {
        format!("{}% · {}", sys.cpu_pct, sys.load_avg)
    };
    let net_label = if sys.net_iface.is_empty() || sys.net_iface == "none" {
        if zh {
            "网络".to_string()
        } else {
            "Network".to_string()
        }
    } else if zh {
        format!("网络 · {}", sys.net_iface)
    } else {
        format!("Net · {}", sys.net_iface)
    };
    let net_txt = format!(
        "↓ {} · ↑ {}",
        format_net_rate(sys.net_rx_bps),
        format_net_rate(sys.net_tx_bps)
    );
    let net_col = Rgba::new(56, 189, 248, 235);
    let bars = [
        ("CPU".to_string(), cpu_txt, sys.cpu_pct, pal.accent),
        (
            if zh { "内存".into() } else { "Memory".into() },
            mem_txt,
            sys.mem_pct,
            pal.success,
        ),
        (net_label, net_txt, sys.net_bar_pct, net_col),
    ];
    for (idx, (name, val, pct, col)) in bars.iter().enumerate() {
        let y0 = (l.metrics_y + idx as u32 * l.metric_h) * s;
        let nsh = shape_elided(fonts, name, f.small_px, inner_w * 48 / 100);
        c.draw_shaped((PAD * s) as i32, y0 as i32, &nsh, pal.text);
        let vsh = shape_elided(
            fonts,
            val,
            f.small_px,
            inner_w.saturating_sub(nsh.width_px + 10 * s),
        );
        let vx = PAD * s + inner_w.saturating_sub(vsh.width_px);
        c.draw_shaped(vx as i32, y0 as i32, &vsh, pal.text_muted);
        let bar_y = y0 + (font.small_px + 8) * s;
        let bar_h = 8 * s;
        c.fill_rounded_rect(
            (PAD * s) as i32,
            bar_y as i32,
            inner_w,
            bar_h,
            (4 * s) as f32,
            pal.pill_bg,
        );
        let fw = ((inner_w as u64 * u64::from((*pct).min(100))) / 100) as u32;
        if fw > 0 {
            c.fill_rounded_rect(
                (PAD * s) as i32,
                bar_y as i32,
                fw.max(bar_h).min(inner_w),
                bar_h,
                (4 * s) as f32,
                *col,
            );
        }
    }

    // NIC selector row ("网卡" / "NIC")
    let nic_lbl = if zh { "网卡" } else { "NIC" };
    let nlsh = fonts.shape(nic_lbl, f.small_px);
    let nly = (l.nic_y * s) as i32 + ((l.nic_h * s).saturating_sub(nlsh.height_px) / 2) as i32;
    c.draw_shaped((PAD * s) as i32, nly, &nlsh, pal.text_muted);
    for (idx, rect) in l.nic_rects.iter().enumerate() {
        let Some(iface) = sys.net_ifaces.get(idx) else {
            continue;
        };
        let is_selected =
            sys.net_selected == *iface || (sys.net_selected.is_empty() && iface == "auto");
        let is_hover = hover == Some(PopoverAction::SelectNetIface(idx));
        let label = if iface == "auto" {
            if zh {
                "自动"
            } else {
                "Auto"
            }
        } else {
            iface.as_str()
        };
        draw_button(
            c,
            *rect,
            s,
            pal,
            fonts,
            f.small_px,
            label,
            is_selected || is_hover,
            false,
        );
    }

    let hdr = if zh {
        "内存占用 Top 进程"
    } else {
        "Top Processes (RAM)"
    };
    let hsh = fonts.shape(hdr, f.small_px);
    c.draw_shaped(
        (PAD * s) as i32,
        (l.procs_y * s) as i32,
        &hsh,
        pal.text_muted,
    );
    for (idx, proc_item) in sys.top_procs.iter().take(6).enumerate() {
        let py = (l.procs_y + 22 + idx as u32 * l.proc_h) * s;
        let mem_s = format!("{} MiB", proc_item.mem_mb);
        let msh = fonts.shape(&mem_s, f.small_px);
        let mx = PAD * s + inner_w.saturating_sub(msh.width_px);
        c.draw_shaped(mx as i32, py as i32, &msh, pal.accent);
        let name_s = format!("{} ({})", proc_item.name, proc_item.pid);
        let psh = shape_elided(
            fonts,
            &name_s,
            f.small_px,
            inner_w.saturating_sub(msh.width_px + 12 * s),
        );
        c.draw_shaped((PAD * s) as i32, py as i32, &psh, pal.text);
    }

    draw_button(
        c,
        l.terminal_btn,
        s,
        pal,
        fonts,
        f.body_px,
        if zh {
            "在终端打开实时 top"
        } else {
            "Open Terminal Monitor (top)"
        },
        hover == Some(PopoverAction::OpenTerminalMonitor),
        false,
    );
}
