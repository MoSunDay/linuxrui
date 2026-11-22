//! Clock rendering tests (T5.2): `clock_text` 12/24-hour formats and the
//! pixel-level determinism of the clock zone. Lives outside `render.rs`
//! so the 800-line budget of the render module holds.

use super::*;

fn dark() -> Palette {
    crate::theme::from_preference(config_core::ThemePreference::Dark)
}

#[test]
fn clock_text_24h_formats_around_the_day() {
    assert_eq!(clock_text(0, false), "00:00:00 UTC");
    assert_eq!(clock_text(3661, false), "01:01:01 UTC");
    assert_eq!(clock_text(86_399, false), "23:59:59 UTC");
}

#[test]
fn clock_text_12h_has_no_leading_zero() {
    // 00:05 -> 12:05 AM, 13:05 -> 1:05 PM, noon and 23:59 edge cases.
    assert_eq!(clock_text(5 * 60, true), "12:05 AM");
    assert_eq!(clock_text(13 * 3_600 + 5 * 60, true), "1:05 PM");
    assert_eq!(clock_text(12 * 3_600, true), "12:00 PM");
    assert_eq!(clock_text(23 * 3_600 + 59 * 60, true), "11:59 PM");
    assert_eq!(clock_text(0, true), "12:00 AM");
    assert_eq!(clock_text(9 * 3_600 + 41 * 60, true), "9:41 AM");
}

#[test]
fn clock_zone_ink_is_deterministic_and_format_dependent() {
    // Paint the same frame twice with the two spellings of 21:41: the
    // clock zone must carry real ink in both (time-independent pixel
    // assertion, replaces harness checks tied to wall-clock text) and
    // the buffers must differ (12h vs 24h is really rendered).
    let (w, h) = (400u32, 42u32);
    let pal = dark();
    let label = "M0";
    let am_pm = paint(w, h, &pal, label, "9:41 PM", &[], &[]);
    let h24 = paint(w, h, &pal, label, "21:41", &[], &[]);
    let ink = |buf: &[u8], clock: &str| -> u32 {
        let (_, clock_x, _) = layout(w, label, clock).expect("fits");
        let top = text_top(h);
        (clock_x..w - PAD)
            .map(|x| {
                (top..top + 7 * SCALE)
                    .filter(|&y| {
                        let off = ((y * w + x) * 4) as usize;
                        [buf[off + 2], buf[off + 1], buf[off]] == pal.dim
                    })
                    .count() as u32
            })
            .sum()
    };
    let am_pm_ink = ink(&am_pm, "9:41 PM");
    let h24_ink = ink(&h24, "21:41");
    assert!(am_pm_ink > 50, "12h clock ink expected, got {am_pm_ink}");
    assert!(h24_ink > 50, "24h clock ink expected, got {h24_ink}");
    assert_ne!(am_pm, h24, "the two clock spellings must paint differently");
}
