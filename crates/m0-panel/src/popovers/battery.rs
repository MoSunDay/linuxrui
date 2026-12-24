//! Native frosted-glass Battery Status popover (pure sysfs telemetry, zero daemons).

use glass_ui::canvas::Canvas;
use glass_ui::fonts::{shape_elided, FontScale};
use glass_ui::palette::{GlassPalette, Rgba};
use glass_ui::sysinfo::{format_duration, BatteryDetail, BatteryState};
use text_core::FontStack;

use super::PAD;
use crate::glass_render::battery_pill_colors;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowTone {
    Normal,
    Success,
    Warning,
    Accent,
}

fn state_label(state: BatteryState, zh: bool) -> &'static str {
    match (state, zh) {
        (BatteryState::Charging, true) => "充电中",
        (BatteryState::Charging, false) => "Charging",
        (BatteryState::Discharging, true) => "使用电池",
        (BatteryState::Discharging, false) => "On Battery",
        (BatteryState::Full, true) => "已充满",
        (BatteryState::Full, false) => "Fully Charged",
        (BatteryState::NotCharging, true) => "已接通电源（未充电）",
        (BatteryState::NotCharging, false) => "Plugged In (Not Charging)",
        (BatteryState::Unknown, true) => "状态未知",
        (BatteryState::Unknown, false) => "Unknown",
    }
}

fn build_rows(detail: &BatteryDetail, zh: bool) -> Vec<(String, String, RowTone)> {
    let mut rows = Vec::with_capacity(6);
    rows.push((
        if zh { "电源来源" } else { "Power Source" }.to_string(),
        match (detail.status.is_plugged_in(), zh) {
            (true, true) => "电源适配器 (AC)",
            (true, false) => "AC Adapter",
            (false, true) => "内置电池",
            (false, false) => "Built-in Battery",
        }
        .to_string(),
        if detail.status.is_plugged_in() {
            RowTone::Success
        } else {
            RowTone::Normal
        },
    ));

    if let Some(mins) = detail.time_remaining_mins {
        let lbl = match (detail.status.is_charging(), zh) {
            (true, true) => "预计充满",
            (true, false) => "Time to Full",
            (false, true) => "预计剩余",
            (false, false) => "Time Remaining",
        };
        rows.push((lbl.to_string(), format_duration(mins, zh), RowTone::Accent));
    }

    if matches!(
        detail.status.state,
        BatteryState::Charging | BatteryState::Discharging
    ) {
        if let Some(uw) = detail.power_uw.filter(|&uw| uw >= 100_000) {
            let watts = uw as f64 / 1_000_000.0;
            let lbl = match (detail.status.is_charging(), zh) {
                (true, true) => "充电功率",
                (true, false) => "Charge Power",
                (false, true) => "当前功耗",
                (false, false) => "Power Draw",
            };
            let val = if detail.status.is_charging() {
                format!("+{watts:.1} W")
            } else {
                format!("{watts:.1} W")
            };
            let tone = if detail.status.is_charging() {
                RowTone::Success
            } else {
                RowTone::Normal
            };
            rows.push((lbl.to_string(), val, tone));
        }
    }

    if let (Some(now), Some(full)) = (detail.energy_now_uwh, detail.energy_full_uwh) {
        if full > 0 {
            let now_wh = now as f64 / 1_000_000.0;
            let full_wh = full as f64 / 1_000_000.0;
            rows.push((
                if zh { "当前能量" } else { "Energy" }.to_string(),
                format!("{now_wh:.1} / {full_wh:.1} Wh"),
                RowTone::Normal,
            ));
        }
    }

    match (detail.health_pct, detail.cycle_count) {
        (Some(h), Some(c)) => rows.push((
            if zh { "电池健康" } else { "Health" }.to_string(),
            if zh {
                format!("{h}% · {c} 次循环")
            } else {
                format!("{h}% · {c} cycles")
            },
            if h < 80 {
                RowTone::Warning
            } else {
                RowTone::Normal
            },
        )),
        (Some(h), None) => rows.push((
            if zh { "电池健康" } else { "Health" }.to_string(),
            format!("{h}%"),
            if h < 80 {
                RowTone::Warning
            } else {
                RowTone::Normal
            },
        )),
        (None, Some(c)) => rows.push((
            if zh { "循环次数" } else { "Cycles" }.to_string(),
            if zh {
                format!("{c} 次")
            } else {
                format!("{c}")
            },
            RowTone::Normal,
        )),
        (None, None) => {}
    }

    if detail.units.len() > 1 {
        for unit in &detail.units {
            let unit_state = if detail.status.ac_online
                && matches!(
                    unit.state,
                    BatteryState::Discharging | BatteryState::Unknown
                ) {
                BatteryState::NotCharging
            } else {
                unit.state
            };
            rows.push((
                unit.name.clone(),
                format!("{}% · {}", unit.percent, state_label(unit_state, zh)),
                RowTone::Normal,
            ));
        }
    }
    rows
}

fn tone_color(tone: RowTone, pal: &GlassPalette) -> Rgba {
    match tone {
        RowTone::Normal => pal.text,
        RowTone::Success => pal.success,
        RowTone::Warning => pal.warning,
        RowTone::Accent => pal.accent,
    }
}

pub(crate) fn battery_size(
    font: FontScale,
    detail: Option<&BatteryDetail>,
    zh: bool,
) -> (u32, u32) {
    let w = (font.body_px * 20).clamp(290, 390);
    let header_h = (font.title_px + 8).max(26);
    let Some(detail) = detail else {
        let empty_h = (font.body_px * 2 + 16).max(44);
        return (w, PAD * 2 + header_h + 10 + empty_h);
    };
    let sub_h = (font.small_px + 6).max(20);
    let bar_h = 12;
    let row_h = (font.small_px + 12).max(24);
    let rows = build_rows(detail, zh).len() as u32;
    let card_h = if rows == 0 { 0 } else { 16 + rows * row_h };
    let h = PAD * 2 + header_h + 2 + sub_h + 10 + bar_h + if card_h > 0 { 12 + card_h } else { 0 };
    (w, h)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_battery(
    c: &mut Canvas<'_>,
    w: u32,
    s: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    font: FontScale,
    detail: Option<&BatteryDetail>,
    zh: bool,
) {
    let f = font.scaled(s);
    let header_h = (font.title_px + 8).max(26);
    let icon_h = font.title_px.clamp(16, 22) * s;
    let icon_w = (icon_h as f32 * 1.42).round() as u32;

    let Some(detail) = detail else {
        let title = if zh { "电池" } else { "Battery" };
        let tsh = fonts.shape(title, f.title_px);
        c.draw_shaped((PAD * s) as i32, ((PAD + 2) * s) as i32, &tsh, pal.text);
        let msg = if zh {
            "未检测到内置电池"
        } else {
            "No built-in battery detected"
        };
        let msh = shape_elided(fonts, msg, f.body_px, w.saturating_sub(PAD * 2) * s);
        let mx = ((w * s).saturating_sub(msh.width_px) / 2) as i32;
        c.draw_shaped(mx, ((PAD + header_h + 16) * s) as i32, &msh, pal.text_muted);
        return;
    };

    let bat = detail.status;
    let (outline_col, fill_col, pct_col) = battery_pill_colors(bat, pal);
    let icon_y = (PAD * s) as i32 + ((header_h * s).saturating_sub(icon_h) / 2) as i32;
    c.draw_battery_icon(
        (PAD * s) as i32,
        icon_y,
        icon_w,
        icon_h,
        bat.percent,
        bat.is_charging(),
        outline_col,
        fill_col,
        Rgba::rgb(255, 255, 255),
    );

    let title = if zh { "电池" } else { "Battery" };
    let tsh = fonts.shape(title, f.title_px);
    let ty = (PAD * s) as i32 + ((header_h * s).saturating_sub(tsh.height_px) / 2) as i32;
    c.draw_shaped((PAD * s + icon_w + 8 * s) as i32, ty, &tsh, pal.text);

    let pstr = format!("{}%", bat.percent);
    let psh = fonts.shape(&pstr, f.title_px);
    let py = (PAD * s) as i32 + ((header_h * s).saturating_sub(psh.height_px) / 2) as i32;
    c.draw_shaped(
        (w * s).saturating_sub(PAD * s + psh.width_px) as i32,
        py,
        &psh,
        pct_col,
    );

    // Status subtitle line
    let sub_y = PAD + header_h + 2;
    let sub_h = (font.small_px + 6).max(20);
    let sub_text = state_label(bat.state, zh);
    let ssh = shape_elided(fonts, sub_text, f.small_px, w.saturating_sub(PAD * 2) * s);
    c.draw_shaped((PAD * s) as i32, (sub_y * s) as i32, &ssh, pal.text_muted);

    // Wide charge progress bar
    let bar_y = (sub_y + sub_h + 10) * s;
    let bar_h = 12 * s;
    let bar_w = w.saturating_sub(PAD * 2) * s;
    c.fill_rounded_rect(
        (PAD * s) as i32,
        bar_y as i32,
        bar_w,
        bar_h,
        (6 * s) as f32,
        pal.pill_bg,
    );
    let bar_fill_col = match bat.state {
        BatteryState::Charging | BatteryState::Full => pal.success,
        BatteryState::NotCharging => pal.accent,
        BatteryState::Discharging | BatteryState::Unknown => {
            if bat.percent <= 10 {
                pal.danger
            } else if bat.percent <= 20 {
                pal.warning
            } else {
                pal.accent
            }
        }
    };
    if bat.percent > 0 {
        let fw = ((bar_w as u64 * u64::from(bat.percent.min(100)) + 50) / 100)
            .max(bar_h as u64)
            .min(bar_w as u64) as u32;
        c.fill_rounded_rect(
            (PAD * s) as i32,
            bar_y as i32,
            fw,
            bar_h,
            (6 * s) as f32,
            bar_fill_col,
        );
    }

    // Telemetry key-value card
    let rows = build_rows(detail, zh);
    if rows.is_empty() {
        return;
    }
    let row_h = (font.small_px + 12).max(24);
    let card_y = (sub_y + sub_h + 10 + 12 + 12) * s;
    let card_h = (16 + rows.len() as u32 * row_h) * s;
    c.fill_rounded_rect(
        (PAD * s) as i32,
        card_y as i32,
        bar_w,
        card_h,
        (8 * s) as f32,
        pal.pill_bg,
    );
    let inner_pad = 10 * s;
    let inner_w = bar_w.saturating_sub(inner_pad * 2);
    for (idx, (label, value, tone)) in rows.iter().enumerate() {
        let ry = card_y + 8 * s + idx as u32 * row_h * s;
        let vsh = shape_elided(fonts, value, f.small_px, inner_w * 64 / 100);
        let lsh = shape_elided(
            fonts,
            label,
            f.small_px,
            inner_w.saturating_sub(vsh.width_px + 8 * s),
        );
        let ly = ry as i32 + ((row_h * s).saturating_sub(lsh.height_px) / 2) as i32;
        let vy = ry as i32 + ((row_h * s).saturating_sub(vsh.height_px) / 2) as i32;
        c.draw_shaped((PAD * s + inner_pad) as i32, ly, &lsh, pal.text_muted);
        let vx = PAD * s + inner_pad + inner_w.saturating_sub(vsh.width_px);
        c.draw_shaped(vx as i32, vy, &vsh, tone_color(*tone, pal));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::sysinfo::{BatteryStatus, BatteryUnit};

    #[test]
    fn not_charging_on_ac_hides_spurious_battery_draw_and_keeps_ac_labels() {
        let detail = BatteryDetail {
            status: BatteryStatus {
                percent: 78,
                state: BatteryState::NotCharging,
                ac_online: true,
            },
            power_uw: Some(1_446_000),
            energy_now_uwh: Some(39_330_000),
            energy_full_uwh: Some(50_170_000),
            energy_design_uwh: Some(46_530_000),
            time_remaining_mins: None,
            health_pct: Some(100),
            cycle_count: Some(2),
            units: vec![
                BatteryUnit {
                    name: "BAT1".into(),
                    percent: 78,
                    state: BatteryState::Discharging,
                    energy_now_uwh: Some(39_330_000),
                    energy_full_uwh: Some(50_170_000),
                    energy_design_uwh: Some(46_530_000),
                    power_now_uw: Some(1_446_000),
                    cycle_count: Some(2),
                },
                BatteryUnit {
                    name: "BAT2".into(),
                    percent: 80,
                    state: BatteryState::NotCharging,
                    energy_now_uwh: None,
                    energy_full_uwh: None,
                    energy_design_uwh: None,
                    power_now_uw: None,
                    cycle_count: None,
                },
            ],
        };
        let rows = build_rows(&detail, true);
        assert_eq!(rows[0].1, "电源适配器 (AC)");
        assert!(!rows.iter().any(|(k, _, _)| k == "当前功耗"));
        assert!(!rows.iter().any(|(_, v, _)| v.contains("使用电池")));
    }
}
