//! Pure geometry layout and hit-testing for `m0-decor` frosted-glass titlebars.

pub const HIT_NONE: u32 = 0;
pub const HIT_TITLE: u32 = 1;
pub const HIT_MINIMIZE: u32 = 2;
pub const HIT_MAXIMIZE: u32 = 3;
pub const HIT_CLOSE: u32 = 4;
pub const HIT_RESIZE_BASE: u32 = 0x10;

pub const EDGE_TOP: u32 = 1;
pub const EDGE_BOTTOM: u32 = 2;
pub const EDGE_LEFT: u32 = 4;
pub const EDGE_RIGHT: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TitlebarLayout {
    pub width: u32,
    pub title_h: u32,
    pub border: u32,
    pub icon: Rect,
    pub title_x0: u32,
    pub title_x1: u32,
    pub btn_min: Rect,
    pub btn_max: Rect,
    pub btn_close: Rect,
}

/// Pure geometry layout for a frosted-glass titlebar (in logical pixels).
pub fn compute_layout(width: u32, title_h: u32, border: u32) -> TitlebarLayout {
    let pad_x = 12u32;
    let icon_sz = (title_h * 58 / 100).clamp(14, 20);
    let icon = Rect {
        x: border + pad_x,
        y: border + title_h.saturating_sub(icon_sz) / 2,
        w: icon_sz,
        h: icon_sz,
    };

    let btn_d = (title_h * 46 / 100).clamp(12, 16);
    let btn_gap = 8u32;
    let btn_y = border + title_h.saturating_sub(btn_d) / 2;
    let right_edge = width.saturating_sub(border + pad_x);
    let close_x = right_edge.saturating_sub(btn_d);
    let max_x = close_x.saturating_sub(btn_gap + btn_d);
    let min_x = max_x.saturating_sub(btn_gap + btn_d);

    let title_x0 = icon.x + icon.w + 10;
    let title_x1 = min_x.saturating_sub(10).max(title_x0);

    TitlebarLayout {
        width,
        title_h,
        border,
        icon,
        title_x0,
        title_x1,
        btn_min: Rect {
            x: min_x,
            y: btn_y,
            w: btn_d,
            h: btn_d,
        },
        btn_max: Rect {
            x: max_x,
            y: btn_y,
            w: btn_d,
            h: btn_d,
        },
        btn_close: Rect {
            x: close_x,
            y: btn_y,
            w: btn_d,
            h: btn_d,
        },
    }
}

/// Pure hit-testing in view-outer coordinates `(0..w, 0..h)`.
/// Client surface `[border..w-border, border+title_h..h-border)` always returns `HIT_NONE`.
pub fn hit_test(width: u32, height: u32, title_h: u32, border: u32, x: i32, y: i32) -> u32 {
    let w = width as i32;
    let h = height as i32;
    let b = border as i32;
    let top_h = (border + title_h) as i32;
    if x < 0 || y < 0 || x >= w || y >= h {
        return HIT_NONE;
    }
    if x >= b && x < w - b && y >= top_h && y < h - b {
        return HIT_NONE;
    }

    let corner = b.max(10);
    let top_grab = if b > 0 { b.max(4) } else { 0 };

    if y < top_grab {
        let mut edges = EDGE_TOP;
        if b > 0 && x < corner {
            edges |= EDGE_LEFT;
        } else if b > 0 && x >= w - corner {
            edges |= EDGE_RIGHT;
        }
        return HIT_RESIZE_BASE | edges;
    }

    if y < top_h {
        if b > 0 && x < b {
            return HIT_RESIZE_BASE | EDGE_LEFT;
        }
        if b > 0 && x >= w - b {
            return HIT_RESIZE_BASE | EDGE_RIGHT;
        }
        let layout = compute_layout(width, title_h, border);
        let pad = 3i32;
        let hit_btn = |r: Rect| {
            x >= r.x as i32 - pad
                && x < (r.x + r.w) as i32 + pad
                && y >= r.y as i32 - pad
                && y < (r.y + r.h) as i32 + pad
        };
        if hit_btn(layout.btn_close) {
            return HIT_CLOSE;
        }
        if hit_btn(layout.btn_max) {
            return HIT_MAXIMIZE;
        }
        if hit_btn(layout.btn_min) {
            return HIT_MINIMIZE;
        }
        return HIT_TITLE;
    }

    // Side and bottom borders (with generous corner grab along outer frame).
    let mut edges = 0u32;
    if b > 0 && x < b {
        edges |= EDGE_LEFT;
    } else if b > 0 && x >= w - b {
        edges |= EDGE_RIGHT;
    }
    if b > 0 && y >= h - b {
        edges |= EDGE_BOTTOM;
    }
    if edges != 0 {
        if (edges & EDGE_BOTTOM) != 0 {
            if x < corner {
                edges |= EDGE_LEFT;
            } else if x >= w - corner {
                edges |= EDGE_RIGHT;
            }
        } else if y >= h - corner {
            edges |= EDGE_BOTTOM;
        }
        HIT_RESIZE_BASE | edges
    } else {
        HIT_NONE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_has_left_padding_and_centered_title_zone() {
        let l = compute_layout(800, 28, 2);
        assert_eq!(l.icon.x, 14);
        assert!(l.title_x0 > l.icon.x + l.icon.w);
        assert!(l.title_x1 < l.btn_min.x);
        assert!(l.btn_close.x + l.btn_close.w <= 800 - 14);
    }

    #[test]
    fn hit_test_identifies_buttons_title_edges_and_client_passthrough() {
        let l = compute_layout(800, 28, 2);
        assert_eq!(hit_test(800, 500, 28, 2, 400, 200), HIT_NONE);
        assert_eq!(hit_test(800, 500, 28, 2, 400, 16), HIT_TITLE);
        assert_eq!(
            hit_test(
                800,
                500,
                28,
                2,
                l.btn_close.x as i32 + 5,
                l.btn_close.y as i32 + 5
            ),
            HIT_CLOSE
        );
        assert_eq!(
            hit_test(
                800,
                500,
                28,
                2,
                l.btn_max.x as i32 + 5,
                l.btn_max.y as i32 + 5
            ),
            HIT_MAXIMIZE
        );
        assert_eq!(
            hit_test(
                800,
                500,
                28,
                2,
                l.btn_min.x as i32 + 5,
                l.btn_min.y as i32 + 5
            ),
            HIT_MINIMIZE
        );
        assert_eq!(
            hit_test(800, 500, 28, 2, 1, 250),
            HIT_RESIZE_BASE | EDGE_LEFT
        );
        assert_eq!(
            hit_test(800, 500, 28, 2, 798, 498),
            HIT_RESIZE_BASE | EDGE_RIGHT | EDGE_BOTTOM
        );
        assert_eq!(
            hit_test(800, 500, 28, 2, 400, 1),
            HIT_RESIZE_BASE | EDGE_TOP
        );
        // Maximized / zero-border mode: titlebar stays clickable, no outer resize grab.
        assert_eq!(hit_test(800, 500, 28, 0, 400, 2), HIT_TITLE);
    }
}
