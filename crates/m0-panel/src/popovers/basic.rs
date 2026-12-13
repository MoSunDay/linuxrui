//! Calendar, Notification Center, and Brightness frosted-glass popovers.

use glass_ui::canvas::Canvas;
use glass_ui::fonts::{shape_elided, wrap_lines, FontScale};
use glass_ui::palette::{GlassPalette, Rgba};
use glass_ui::time::{self, ClockParts};
use text_core::FontStack;

use super::{PopoverAction, PopoverKind, Rect, MAX_SHOWN_HISTORY, PAD};
use crate::notify_model::HistoryItem;

pub(crate) fn basic_size(kind: PopoverKind, font: FontScale, history_len: usize) -> (u32, u32) {
    match kind {
        PopoverKind::Calendar { .. } => {
            let cell = (font.body_px * 2 + 6).clamp(34, 48);
            let w = PAD * 2 + cell * 7;
            let header_h = (font.title_px + 18).max(34);
            let wk_h = (font.small_px + 12).max(24);
            let h = PAD * 2 + header_h + 10 + wk_h + 6 + cell * 6;
            (w, h)
        }
        PopoverKind::NotifyCenter => {
            let w = (font.body_px * 24).clamp(340, 460);
            let header_h = (font.title_px + 18).max(36);
            let count = history_len.min(MAX_SHOWN_HISTORY);
            let row_h = (font.body_px * 2 + font.small_px + 18).max(58);
            let body_h = if count == 0 {
                (font.body_px * 3).max(56)
            } else {
                count as u32 * row_h + (count.saturating_sub(1) as u32) * 8
            };
            (w, PAD * 2 + header_h + 12 + body_h)
        }
        PopoverKind::Brightness => {
            let w = (font.body_px * 19).clamp(270, 380);
            let header_h = (font.title_px + 14).max(30);
            let slider_h = 28;
            let btn_h = (font.body_px + 16).max(34);
            let h = PAD * 2 + header_h + 12 + slider_h + 12 + btn_h + 10 + btn_h;
            (w, h)
        }
        _ => (280, 160),
    }
}

struct CalLayout {
    prev: Rect,
    today: Rect,
    next: Rect,
    cell: u32,
    wk_y: u32,
    grid_y: u32,
}

fn cal_layout(w: u32, font: FontScale) -> CalLayout {
    let cell = (font.body_px * 2 + 6).clamp(34, 48);
    let header_h = (font.title_px + 18).max(34);
    let wk_h = (font.small_px + 12).max(24);
    let btn_w = header_h.min(36);
    let prev = Rect {
        x: PAD,
        y: PAD,
        w: btn_w,
        h: header_h,
    };
    let next = Rect {
        x: w.saturating_sub(PAD + btn_w),
        y: PAD,
        w: btn_w,
        h: header_h,
    };
    let today = Rect {
        x: prev.x + prev.w + 6,
        y: PAD,
        w: next.x.saturating_sub(prev.x + prev.w + 12),
        h: header_h,
    };
    let wk_y = PAD + header_h + 10;
    let grid_y = wk_y + wk_h + 6;
    CalLayout {
        prev,
        today,
        next,
        cell,
        wk_y,
        grid_y,
    }
}

struct NotifyLayout {
    dnd: Rect,
    clear: Rect,
    list_y: u32,
    row_h: u32,
}

fn notify_layout(w: u32, font: FontScale) -> NotifyLayout {
    let header_h = (font.title_px + 18).max(36);
    let clear_w = (font.small_px * 4 + 20).clamp(58, 92);
    let dnd_w = (font.small_px * 6 + 24).clamp(84, 130);
    let clear = Rect {
        x: w.saturating_sub(PAD + clear_w),
        y: PAD + 2,
        w: clear_w,
        h: header_h.saturating_sub(4),
    };
    let dnd = Rect {
        x: clear.x.saturating_sub(dnd_w + 8),
        y: PAD + 2,
        w: dnd_w,
        h: header_h.saturating_sub(4),
    };
    let row_h = (font.body_px * 2 + font.small_px + 18).max(58);
    NotifyLayout {
        dnd,
        clear,
        list_y: PAD + header_h + 12,
        row_h,
    }
}

struct BrightLayout {
    slider: Rect,
    minus: Rect,
    plus: Rect,
    displays: Rect,
}

fn bright_layout(w: u32, font: FontScale) -> BrightLayout {
    let header_h = (font.title_px + 14).max(30);
    let slider_y = PAD + header_h + 12;
    let slider = Rect {
        x: PAD,
        y: slider_y,
        w: w.saturating_sub(PAD * 2),
        h: 28,
    };
    let btn_y = slider_y + slider.h + 12;
    let btn_h = (font.body_px + 16).max(34);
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
    let displays = Rect {
        x: PAD,
        y: btn_y + btn_h + 10,
        w: slider.w,
        h: btn_h,
    };
    BrightLayout {
        slider,
        minus,
        plus,
        displays,
    }
}

pub(crate) fn basic_hit_test(
    kind: PopoverKind,
    size: (u32, u32),
    font: FontScale,
    x: f64,
    y: f64,
) -> Option<PopoverAction> {
    match kind {
        PopoverKind::Calendar { .. } => {
            let l = cal_layout(size.0, font);
            if l.prev.contains(x, y) {
                Some(PopoverAction::CalendarPrev)
            } else if l.next.contains(x, y) {
                Some(PopoverAction::CalendarNext)
            } else if l.today.contains(x, y) {
                Some(PopoverAction::CalendarToday)
            } else {
                None
            }
        }
        PopoverKind::NotifyCenter => {
            let l = notify_layout(size.0, font);
            if l.dnd.contains(x, y) {
                Some(PopoverAction::ToggleDnd)
            } else if l.clear.contains(x, y) {
                Some(PopoverAction::ClearHistory)
            } else {
                None
            }
        }
        PopoverKind::Brightness => {
            let l = bright_layout(size.0, font);
            if l.slider.contains(x, y) {
                let ratio = ((x - l.slider.x as f64) / l.slider.w.max(1) as f64).clamp(0.0, 1.0);
                let pct = (ratio * 100.0).round().clamp(5.0, 100.0) as u8;
                Some(PopoverAction::BrightnessSet(pct))
            } else if l.minus.contains(x, y) {
                Some(PopoverAction::BrightnessStep(-10))
            } else if l.plus.contains(x, y) {
                Some(PopoverAction::BrightnessStep(10))
            } else if l.displays.contains(x, y) {
                Some(PopoverAction::OpenDisplays)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_calendar(
    c: &mut Canvas<'_>,
    w: u32,
    s: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    font: FontScale,
    year: i32,
    month: u32,
    today: ClockParts,
    hover: Option<PopoverAction>,
    zh: bool,
) {
    let f = font.scaled(s);
    let l = cal_layout(w, font);
    for (rect, sym, act) in [
        (l.prev, "‹", PopoverAction::CalendarPrev),
        (l.next, "›", PopoverAction::CalendarNext),
    ] {
        let bg = if hover == Some(act) {
            pal.accent_soft
        } else {
            pal.pill_bg
        };
        let ink = if hover == Some(act) {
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
        let sh = fonts.shape(sym, f.title_px);
        let tx = (rect.x * s) as i32 + ((rect.w * s).saturating_sub(sh.width_px) / 2) as i32;
        let ty = (rect.y * s) as i32 + ((rect.h * s).saturating_sub(sh.height_px) / 2) as i32;
        c.draw_shaped(tx, ty, &sh, ink);
    }
    let title = if zh {
        format!("{year}年 {month}月")
    } else {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        format!(
            "{} {year}",
            MONTHS[(month.saturating_sub(1) as usize).min(11)]
        )
    };
    let tbg = if hover == Some(PopoverAction::CalendarToday) {
        pal.pill_hover
    } else {
        pal.pill_bg
    };
    c.fill_rounded_rect(
        (l.today.x * s) as i32,
        (l.today.y * s) as i32,
        l.today.w * s,
        l.today.h * s,
        (7 * s) as f32,
        tbg,
    );
    let tsh = shape_elided(
        fonts,
        &title,
        f.title_px,
        (l.today.w * s).saturating_sub(12 * s),
    );
    let ttx = (l.today.x * s) as i32 + ((l.today.w * s).saturating_sub(tsh.width_px) / 2) as i32;
    let tty = (l.today.y * s) as i32 + ((l.today.h * s).saturating_sub(tsh.height_px) / 2) as i32;
    c.draw_shaped(ttx, tty, &tsh, pal.text);

    let weekdays: [&str; 7] = if zh {
        ["一", "二", "三", "四", "五", "六", "日"]
    } else {
        ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
    };
    let cell_px = l.cell * s;
    for (col, label) in weekdays.iter().enumerate() {
        let cx = PAD * s + col as u32 * cell_px;
        let sh = fonts.shape(label, f.small_px);
        let tx = cx as i32 + (cell_px.saturating_sub(sh.width_px) / 2) as i32;
        let ink = if col >= 5 { pal.accent } else { pal.text_muted };
        c.draw_shaped(tx, (l.wk_y * s) as i32, &sh, ink);
    }
    let first_col = time::first_weekday_mon0(year, month);
    let total_days = time::days_in_month(year, month);
    for day in 1..=total_days {
        let slot = first_col + (day - 1);
        let row = slot / 7;
        let col = slot % 7;
        let cx = PAD * s + col * cell_px;
        let cy = l.grid_y * s + row * cell_px;
        let is_today = year == today.year && month == today.month && day == today.day;
        if is_today {
            let inset = 3 * s;
            let pill = cell_px.saturating_sub(inset * 2);
            c.fill_rounded_rect(
                (cx + inset) as i32,
                (cy + inset) as i32,
                pill,
                pill,
                (pill as f32 * 0.35).min(10.0 * s as f32),
                pal.accent,
            );
        }
        let dstr = day.to_string();
        let sh = fonts.shape(&dstr, f.body_px);
        let tx = cx as i32 + (cell_px.saturating_sub(sh.width_px) / 2) as i32;
        let ty = cy as i32 + (cell_px.saturating_sub(sh.height_px) / 2) as i32;
        let ink = if is_today {
            pal.text_on_accent
        } else if col >= 5 {
            pal.text_muted
        } else {
            pal.text
        };
        c.draw_shaped(tx, ty, &sh, ink);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_notify_center(
    c: &mut Canvas<'_>,
    w: u32,
    s: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    font: FontScale,
    history: &[HistoryItem],
    dnd: bool,
    hover: Option<PopoverAction>,
    zh: bool,
    timezone: &str,
) {
    let f = font.scaled(s);
    let l = notify_layout(w, font);
    let title = if zh { "通知中心" } else { "Notifications" };
    let title_w = l.dnd.x.saturating_sub(PAD + 8) * s;
    let tsh = shape_elided(fonts, title, f.title_px, title_w);
    c.draw_shaped((PAD * s) as i32, ((PAD + 4) * s) as i32, &tsh, pal.text);

    let dnd_label = match (zh, dnd) {
        (true, true) => "勿扰: 开",
        (true, false) => "勿扰: 关",
        (false, true) => "DND: On",
        (false, false) => "DND: Off",
    };
    let dnd_bg = if dnd {
        Rgba::new(pal.danger.r, pal.danger.g, pal.danger.b, 185)
    } else if hover == Some(PopoverAction::ToggleDnd) {
        pal.pill_hover
    } else {
        pal.pill_bg
    };
    let dnd_ink = if dnd { pal.text_on_accent } else { pal.text };
    c.fill_rounded_rect(
        (l.dnd.x * s) as i32,
        (l.dnd.y * s) as i32,
        l.dnd.w * s,
        l.dnd.h * s,
        (7 * s) as f32,
        dnd_bg,
    );
    let dsh = shape_elided(
        fonts,
        dnd_label,
        f.small_px,
        (l.dnd.w * s).saturating_sub(10 * s),
    );
    let dx = (l.dnd.x * s) as i32 + ((l.dnd.w * s).saturating_sub(dsh.width_px) / 2) as i32;
    let dy = (l.dnd.y * s) as i32 + ((l.dnd.h * s).saturating_sub(dsh.height_px) / 2) as i32;
    c.draw_shaped(dx, dy, &dsh, dnd_ink);

    let clr_label = if zh { "清空" } else { "Clear" };
    let clr_bg = if hover == Some(PopoverAction::ClearHistory) {
        pal.accent_soft
    } else {
        pal.pill_bg
    };
    let clr_ink = if hover == Some(PopoverAction::ClearHistory) {
        pal.text_on_accent
    } else {
        pal.text_muted
    };
    c.fill_rounded_rect(
        (l.clear.x * s) as i32,
        (l.clear.y * s) as i32,
        l.clear.w * s,
        l.clear.h * s,
        (7 * s) as f32,
        clr_bg,
    );
    let csh = shape_elided(
        fonts,
        clr_label,
        f.small_px,
        (l.clear.w * s).saturating_sub(10 * s),
    );
    let cx = (l.clear.x * s) as i32 + ((l.clear.w * s).saturating_sub(csh.width_px) / 2) as i32;
    let cy = (l.clear.y * s) as i32 + ((l.clear.h * s).saturating_sub(csh.height_px) / 2) as i32;
    c.draw_shaped(cx, cy, &csh, clr_ink);

    if history.is_empty() {
        let empty = match (zh, dnd) {
            (true, true) => "暂无通知（勿扰已开启）",
            (true, false) => "暂无历史通知",
            (false, true) => "No notifications (DND on)",
            (false, false) => "No recent notifications",
        };
        let esh = shape_elided(fonts, empty, f.body_px, (w.saturating_sub(PAD * 2)) * s);
        let ex = ((w * s).saturating_sub(esh.width_px) / 2) as i32;
        c.draw_shaped(ex, ((l.list_y + 14) * s) as i32, &esh, pal.text_muted);
        return;
    }

    let card_w = w.saturating_sub(PAD * 2) * s;
    let row_h_px = l.row_h * s;
    for (idx, item) in history.iter().take(MAX_SHOWN_HISTORY).enumerate() {
        let y0 = (l.list_y + idx as u32 * (l.row_h + 8)) * s;
        c.fill_rounded_rect(
            (PAD * s) as i32,
            y0 as i32,
            card_w,
            row_h_px,
            (8 * s) as f32,
            pal.pill_bg,
        );
        let tp = time::current_date_parts(item.timestamp_secs, timezone);
        let ts = format!("{:02}:{:02}", tp.hour, tp.minute);
        let tssh = fonts.shape(&ts, f.small_px);
        let ts_x = PAD * s + card_w.saturating_sub(tssh.width_px + 10 * s);
        c.draw_shaped(ts_x as i32, (y0 + 8 * s) as i32, &tssh, pal.text_muted);
        let sum_w = card_w.saturating_sub(tssh.width_px + 28 * s);
        let sum_sh = shape_elided(fonts, &item.summary, f.body_px, sum_w);
        c.draw_shaped(
            ((PAD + 10) * s) as i32,
            (y0 + 7 * s) as i32,
            &sum_sh,
            pal.text,
        );
        if !item.body.is_empty() {
            let lines = wrap_lines(
                fonts,
                &item.body,
                f.small_px,
                card_w.saturating_sub(20 * s),
                1,
            );
            if let Some(line) = lines.first() {
                let by = y0 + (font.body_px + 14) * s;
                c.draw_shaped(((PAD + 10) * s) as i32, by as i32, line, pal.text_muted);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_brightness(
    c: &mut Canvas<'_>,
    w: u32,
    s: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    font: FontScale,
    brightness: Option<u8>,
    hover: Option<PopoverAction>,
    zh: bool,
) {
    let f = font.scaled(s);
    let l = bright_layout(w, font);
    let pct = brightness.unwrap_or(100);
    let icon_sz = font.body_px.clamp(16, 22) * s;
    c.draw_sun_icon(
        (PAD * s) as i32,
        ((PAD + 3) * s) as i32,
        icon_sz,
        pal.accent,
    );
    let title = if zh { "屏幕亮度" } else { "Brightness" };
    let tsh = fonts.shape(title, f.title_px);
    c.draw_shaped(
        (PAD * s + icon_sz + 8 * s) as i32,
        ((PAD + 2) * s) as i32,
        &tsh,
        pal.text,
    );
    let pstr = format!("{pct}%");
    let psh = fonts.shape(&pstr, f.title_px);
    c.draw_shaped(
        (w * s).saturating_sub(PAD * s + psh.width_px) as i32,
        ((PAD + 2) * s) as i32,
        &psh,
        pal.accent,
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
    let fill_w = ((tr_w as u64 * u64::from(pct.min(100))) / 100).max(tr_h as u64) as u32;
    c.fill_rounded_rect(
        tr_x as i32,
        tr_y as i32,
        fill_w.min(tr_w),
        tr_h,
        (6 * s) as f32,
        pal.accent,
    );

    for (rect, label, act) in [
        (l.minus, "-10%", PopoverAction::BrightnessStep(-10)),
        (l.plus, "+10%", PopoverAction::BrightnessStep(10)),
    ] {
        let is_h = hover == Some(act);
        let bg = if is_h { pal.accent_soft } else { pal.pill_bg };
        let ink = if is_h { pal.text_on_accent } else { pal.text };
        c.fill_rounded_rect(
            (rect.x * s) as i32,
            (rect.y * s) as i32,
            rect.w * s,
            rect.h * s,
            (7 * s) as f32,
            bg,
        );
        let sh = fonts.shape(label, f.body_px);
        let tx = (rect.x * s) as i32 + ((rect.w * s).saturating_sub(sh.width_px) / 2) as i32;
        let ty = (rect.y * s) as i32 + ((rect.h * s).saturating_sub(sh.height_px) / 2) as i32;
        c.draw_shaped(tx, ty, &sh, ink);
    }

    let disp_h = hover == Some(PopoverAction::OpenDisplays);
    c.fill_rounded_rect(
        (l.displays.x * s) as i32,
        (l.displays.y * s) as i32,
        l.displays.w * s,
        l.displays.h * s,
        (7 * s) as f32,
        if disp_h { pal.accent_soft } else { pal.pill_bg },
    );
    let dlabel = if zh {
        "多屏显示设置 (wdisplays)"
    } else {
        "Display Settings (wdisplays)"
    };
    let dsh = shape_elided(
        fonts,
        dlabel,
        f.body_px,
        (l.displays.w * s).saturating_sub(16 * s),
    );
    let dtx =
        (l.displays.x * s) as i32 + ((l.displays.w * s).saturating_sub(dsh.width_px) / 2) as i32;
    let dty =
        (l.displays.y * s) as i32 + ((l.displays.h * s).saturating_sub(dsh.height_px) / 2) as i32;
    c.draw_shaped(
        dtx,
        dty,
        &dsh,
        if disp_h { pal.text_on_accent } else { pal.text },
    );
}
