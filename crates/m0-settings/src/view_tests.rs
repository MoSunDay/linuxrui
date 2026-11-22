//! Unit tests for the pure view layer (T5.4): font picking against a
//! fixture tree, localized value strings, layout geometry and paint
//! smoke checks. Layout/paint tests use the host Noto CJK font when
//! present (t53 convention: skip with a logged line otherwise).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use config_core::{PanelPosition, ThemePreference};

use crate::messages::Lang;
use crate::model::{from_config, RowKind, SettingsModel};
use crate::view::{
    layout_rows, paint, pick_fonts, row_value, DARK, FOCUS_BAR_W, ROWS_Y0, ROW_H, VALUE_RIGHT_PAD,
    WINDOW_H, WINDOW_W,
};
use text_core::FontStack;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn fixture(files: &[&str]) -> Vec<PathBuf> {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("m0-settings-view-{}-{n}", std::process::id()));
    let inner = dir.join("fonts");
    std::fs::create_dir_all(&inner).expect("fixture dir");
    for name in files {
        std::fs::write(inner.join(name), b"").expect("fixture file");
    }
    vec![inner]
}

#[test]
fn pick_fonts_prefers_tiers_and_regular_cuts() {
    let dirs = fixture(&[
        "NotoSansCJK-Bold.ttc",
        "NotoSansCJK-Regular.ttc",
        "DejaVuSans-Bold.ttf",
        "DejaVuSans.ttf",
        "NotoSerif-Regular.ttf",
        "Other.ttf",
    ]);
    let picked = pick_fonts(&dirs);
    let names: Vec<String> = picked
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        vec!["NotoSansCJK-Regular.ttc", "DejaVuSans.ttf"],
        "CJK tier first, then DejaVu; serif/noise ignored; Regular beats Bold"
    );
    let _ = std::fs::remove_dir_all(dirs[0].parent().unwrap());
}

#[test]
fn pick_fonts_fills_lower_tiers_only_when_present() {
    let dirs = fixture(&["NotoSansCJK-Medium.ttc", "NotoSansCJK-Regular.ttc"]);
    let picked = pick_fonts(&dirs);
    assert_eq!(picked.len(), 1);
    assert!(picked[0]
        .to_string_lossy()
        .ends_with("NotoSansCJK-Regular.ttc"));
    let _ = std::fs::remove_dir_all(dirs[0].parent().unwrap());
}

#[test]
fn pick_fonts_walks_nested_dirs_and_ignores_empty_trees() {
    let dirs = fixture(&[]);
    assert!(pick_fonts(&dirs).is_empty());
    let _ = std::fs::remove_dir_all(dirs[0].parent().unwrap());
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("m0-settings-view-nested-{n}"));
    let nested = dir.join("a/b");
    std::fs::create_dir_all(&nested).expect("nested dir");
    std::fs::write(nested.join("DejaVuSans.ttf"), b"").expect("file");
    let picked = pick_fonts(std::slice::from_ref(&dir));
    assert_eq!(picked.len(), 1);
    assert!(picked[0].ends_with("a/b/DejaVuSans.ttf"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pick_fonts_on_system_dirs_when_present() {
    // Environment-dependent: this host ships Noto CJK; assert the tier
    // result only when the family exists at all.
    let dirs = text_core::system_font_dirs()
        .into_iter()
        .filter(|d| d.is_dir())
        .collect::<Vec<_>>();
    let picked = pick_fonts(&dirs);
    if picked.is_empty() {
        eprintln!("SKIP: no system fonts on this host");
        return;
    }
    assert!(picked.len() <= 3);
    assert!(picked[0].to_string_lossy().contains("NotoSansCJK"));
}

fn model_with(edits: impl FnOnce(&mut SettingsModel)) -> SettingsModel {
    let cfg = config_core::Config::default();
    let mut m = from_config(&cfg);
    edits(&mut m);
    m
}

#[test]
fn row_values_are_localized_and_formatted() {
    let m = model_with(|m| {
        m.edits.theme = ThemePreference::Auto;
        m.edits.panel_height = 40;
        m.edits.panel_position = PanelPosition::Top;
        m.edits.hour12 = false;
        m.edits.animations = true;
    });
    assert_eq!(row_value(&m, RowKind::Theme, Lang::En), "Auto");
    assert_eq!(row_value(&m, RowKind::Theme, Lang::ZhCn), "自动");
    assert_eq!(row_value(&m, RowKind::PanelHeight, Lang::En), "40 px");
    assert_eq!(row_value(&m, RowKind::PanelHeight, Lang::ZhCn), "40 px");
    assert_eq!(row_value(&m, RowKind::PanelPosition, Lang::En), "Top");
    assert_eq!(row_value(&m, RowKind::PanelPosition, Lang::ZhCn), "顶部");
    assert_eq!(row_value(&m, RowKind::Hour12, Lang::En), "Off");
    assert_eq!(row_value(&m, RowKind::Hour12, Lang::ZhCn), "关");
    assert_eq!(row_value(&m, RowKind::Animations, Lang::En), "On");
    assert_eq!(row_value(&m, RowKind::Animations, Lang::ZhCn), "开");
    assert_eq!(row_value(&m, RowKind::Save, Lang::En), "");
    assert_eq!(row_value(&m, RowKind::Quit, Lang::ZhCn), "");
}

/// Host CJK font if present (layout/paint smoke tests need real shaping).
fn host_stack() -> Option<FontStack> {
    let path = PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc");
    if !path.is_file() {
        eprintln!("SKIP: host NotoSansCJK font missing");
        return None;
    }
    let dirs = vec![PathBuf::from("/usr/share/fonts")];
    let picked = pick_fonts(&dirs);
    Some(FontStack::from_paths(
        &picked.iter().map(|p| p.as_path()).collect::<Vec<_>>(),
    ))
}

#[test]
fn layout_places_labels_left_values_right_focus_marked() {
    let Some(stack) = host_stack() else { return };
    let m = model_with(|m| m.focus = 2);
    let frame = layout_rows(&m, Lang::En, &stack, WINDOW_W, WINDOW_H);
    assert_eq!(frame.rows.len(), 7);
    assert!(frame.header.y < frame.rows[0].y);
    assert_eq!(frame.rows[0].y, ROWS_Y0);
    for (i, row) in frame.rows.iter().enumerate() {
        assert_eq!(row.index, i);
        assert_eq!(row.y, ROWS_Y0 + i as u32 * ROW_H);
        assert_eq!(row.focused, i == 2);
        // Values hug the right edge; Save/Quit rows carry none.
        let expect_value = !matches!(m.rows[i], RowKind::Save | RowKind::Quit);
        assert_eq!(row.value.is_some(), expect_value);
        if let Some(v) = &row.value {
            assert_eq!(v.x + v.shaped.width_px, WINDOW_W - VALUE_RIGHT_PAD);
        }
    }
    // Chinese labels shape through the same CJK-first stack.
    let zh = layout_rows(&m, Lang::ZhCn, &stack, WINDOW_W, WINDOW_H);
    assert!(zh.header.shaped.width_px > 0);
    assert_ne!(zh.rows[0].label.shaped.glyphs.len(), 0);
}

/// Read one RGB pixel back out of a B,G,R,X wire-order buffer.
fn px(buf: &[u8], w: usize, x: usize, y: usize) -> [u8; 3] {
    let i = (y * w + x) * 4;
    [buf[i + 2], buf[i + 1], buf[i]]
}

#[test]
fn paint_fills_background_draws_ink_and_focus_bar() {
    let Some(stack) = host_stack() else { return };
    let m = model_with(|m| m.focus = 0);
    let frame = layout_rows(&m, Lang::ZhCn, &stack, WINDOW_W, WINDOW_H);
    let mut buf = vec![0u8; (WINDOW_W * WINDOW_H * 4) as usize];
    paint(&frame, &DARK, &mut buf);
    let w = WINDOW_W as usize;
    // Wire order is B,G,R,X: every comparison must read back as RGB.
    assert_eq!(px(&buf, w, WINDOW_W as usize / 2, 2), DARK.bg);
    let bg_hits = buf
        .chunks_exact(4)
        .filter(|p| [p[2], p[1], p[0]] == DARK.bg)
        .count();
    assert!(bg_hits > 0, "background fills the frame");
    assert!(bg_hits < (WINDOW_W * WINDOW_H) as usize, "ink present");
    // Focused row: accent pixels down the left bar.
    let accent_hits = (0..ROW_H)
        .flat_map(|dy| (0..FOCUS_BAR_W).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| {
            px(&buf, w, *dx as usize, (frame.rows[0].y + dy) as usize) == DARK.accent
        })
        .count();
    assert_eq!(accent_hits, (FOCUS_BAR_W * ROW_H) as usize);
}

#[test]
fn paint_never_panics_on_undersized_buffers_or_empty_stacks() {
    let empty = FontStack::from_paths(&[]);
    let m = model_with(|_| {});
    let frame = layout_rows(&m, Lang::En, &empty, 8, 8);
    let mut tiny = vec![0u8; 16];
    paint(&frame, &DARK, &mut tiny); // early return, no panic
    let mut full = vec![0u8; (WINDOW_W * WINDOW_H * 4) as usize];
    let big = layout_rows(&m, Lang::ZhCn, &empty, WINDOW_W, WINDOW_H);
    paint(&big, &DARK, &mut full); // tofu boxes, still no panic
    assert!(full.chunks_exact(4).any(|p| [p[2], p[1], p[0]] != DARK.bg));
}

#[test]
fn flash_is_time_gated_only_when_animations_are_on() {
    use crate::view::{flash_active, FLASH_MS};
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
    // Animations on: visible for FLASH_MS, then gone.
    assert!(flash_active(Some(t0), t0, true));
    assert!(flash_active(
        Some(t0),
        t0 + Duration::from_millis(FLASH_MS - 100),
        true
    ));
    assert!(!flash_active(
        Some(t0),
        t0 + Duration::from_millis(FLASH_MS + 100),
        true
    ));
    // Animations off: never time-gated ("clear instantly, no timing").
    assert!(!flash_active(Some(t0), t0, false));
    assert!(!flash_active(Some(t0), t0 + Duration::from_secs(1), false));
    // No save: nothing to show in either mode.
    assert!(!flash_active(None, t0, true));
    assert!(!flash_active(None, t0, false));
}
