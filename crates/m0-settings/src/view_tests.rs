//! Unit tests for the frosted-glass `m0-settings` view layer.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use config_core::{PanelPosition, ThemePreference};

use crate::messages::Lang;
use crate::model::{from_config, RowKind, SettingsModel};
use crate::view::{
    font_group_rect, hit_test, layout_rows, paint, pick_fonts, row_value, row_y, slider_track_x,
    HitTarget, HoverState, ROWS_Y0, ROW_H, WINDOW_H, WINDOW_W,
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
        "Other.ttf",
    ]);
    let picked = pick_fonts(&dirs);
    let names: Vec<String> = picked
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["NotoSansCJK-Regular.ttc", "DejaVuSans.ttf"]);
    let _ = std::fs::remove_dir_all(dirs[0].parent().unwrap());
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
        m.edits.blur = true;
        m.edits.opacity = 78;
        m.edits.corner_radius = 12;
        m.edits.panel_height = 40;
        m.edits.panel_position = PanelPosition::Top;
        m.edits.hour12 = false;
        m.edits.animations = true;
    });
    assert_eq!(row_value(&m, RowKind::Theme, Lang::En), "Auto");
    assert_eq!(row_value(&m, RowKind::Theme, Lang::ZhCn), "自动");
    assert_eq!(row_value(&m, RowKind::Blur, Lang::ZhCn), "开");
    assert_eq!(row_value(&m, RowKind::Opacity, Lang::En), "78%");
    assert_eq!(row_value(&m, RowKind::CornerRadius, Lang::En), "12 px");
    assert_eq!(
        row_value(&m, RowKind::FontFamily, Lang::En),
        "‹ Noto Sans ›"
    );
    assert_eq!(
        row_value(&m, RowKind::FontCjkFamily, Lang::ZhCn),
        "‹ Noto Sans CJK SC DemiLight ›"
    );
    assert_eq!(
        row_value(&m, RowKind::FontMonoFamily, Lang::En),
        "‹ DejaVu Sans Mono ›"
    );
    assert_eq!(row_value(&m, RowKind::FontSize, Lang::En), "12 pt");
    assert_eq!(row_value(&m, RowKind::PanelHeight, Lang::En), "40 px");
    assert_eq!(row_value(&m, RowKind::PanelPosition, Lang::ZhCn), "顶部");
    assert_eq!(row_value(&m, RowKind::Display, Lang::ZhCn), "打开 ›");
    assert_eq!(row_value(&m, RowKind::Audio, Lang::ZhCn), "打开 ›");
    assert_eq!(row_value(&m, RowKind::Bluetooth, Lang::En), "Open ›");
    assert_eq!(row_value(&m, RowKind::TaskManager, Lang::ZhCn), "打开 ›");
    assert_eq!(row_value(&m, RowKind::Save, Lang::En), "");
    assert_eq!(row_value(&m, RowKind::Quit, Lang::ZhCn), "");
}

#[test]
fn hit_test_detects_close_diag_titlebar_and_rows() {
    let m = model_with(|_| {});
    assert_eq!(
        hit_test(WINDOW_W, (WINDOW_W - 20) as f64, 20.0, &m),
        Some(HitTarget::CloseButton)
    );
    assert_eq!(
        hit_test(WINDOW_W, 80.0, 20.0, &m),
        Some(HitTarget::TitlebarDrag)
    );
    assert_eq!(
        hit_test(WINDOW_W, 100.0, (ROWS_Y0 + 10) as f64, &m),
        Some(HitTarget::Row {
            index: 0,
            right_half: false,
            slider_ratio: None,
        })
    );
    assert_eq!(
        hit_test(
            WINDOW_W,
            (WINDOW_W - 40) as f64,
            (ROWS_Y0 + ROW_H + 10) as f64,
            &m
        ),
        Some(HitTarget::Row {
            index: 1,
            right_half: true,
            slider_ratio: None,
        })
    );
    // Direct click on frosted-glass Opacity slider track reports normalized ratio.
    let op_idx = m.rows.iter().position(|r| *r == RowKind::Opacity).unwrap();
    let op_y = row_y(&m.rows, op_idx);
    let (tx, tw) = slider_track_x(WINDOW_W, false);
    match hit_test(WINDOW_W, (tx + tw / 2) as f64, (op_y + 10) as f64, &m) {
        Some(HitTarget::Row {
            index,
            slider_ratio: Some(r),
            ..
        }) => {
            assert_eq!(index, op_idx);
            assert!((r - 0.5).abs() < 0.05);
        }
        other => panic!("expected opacity slider hit, got {other:?}"),
    }
    // Grouped Fonts card & rows inside and after it hit-test accurately.
    let (gx, gy, gw, gh) = font_group_rect(&m.rows, WINDOW_W).expect("fonts card exists");
    assert!(gw > 400 && gh > ROW_H * 4);
    assert_eq!(
        hit_test(WINDOW_W, (gx + 20) as f64, (gy + 4) as f64, &m),
        None
    );
    let font_idx = m
        .rows
        .iter()
        .position(|r| *r == RowKind::FontFamily)
        .unwrap();
    let font_y = row_y(&m.rows, font_idx);
    assert_eq!(
        hit_test(WINDOW_W, (WINDOW_W - 40) as f64, (font_y + 10) as f64, &m),
        Some(HitTarget::Row {
            index: font_idx,
            right_half: true,
            slider_ratio: None,
        })
    );
    let save_idx = m.rows.iter().position(|r| *r == RowKind::Save).unwrap();
    let save_y = row_y(&m.rows, save_idx);
    assert_eq!(
        hit_test(WINDOW_W, 120.0, (save_y + 10) as f64, &m),
        Some(HitTarget::Row {
            index: save_idx,
            right_half: false,
            slider_ratio: None,
        })
    );
}

#[test]
fn paint_produces_translucent_rounded_argb8888_glass_buffer() {
    let (stack, _) = glass_ui::fonts::load_system_fonts();
    let m = model_with(|m| {
        m.edits.opacity = 78;
        m.edits.corner_radius = 14;
    });
    let frame = layout_rows(&m, Lang::ZhCn, &stack, WINDOW_W, WINDOW_H);
    let mut buf = vec![0u8; (WINDOW_W * WINDOW_H * 4) as usize];
    paint(&frame, HoverState::default(), &mut buf);
    // Outer corner pixel (0, 0) must remain fully transparent for rounded window shape.
    assert_eq!(buf[3], 0);
    // Center interior pixel must be translucent (~78% alpha) rather than solid opaque 255.
    let mid = ((WINDOW_H / 2) * WINDOW_W + WINDOW_W / 2) as usize * 4;
    assert!(buf[mid + 3] > 150 && buf[mid + 3] < 245);
}

#[test]
fn paint_never_panics_on_undersized_buffers_or_empty_stacks() {
    let empty = FontStack::from_paths(&[]);
    let m = model_with(|_| {});
    let frame = layout_rows(&m, Lang::En, &empty, 8, 8);
    let mut tiny = vec![0u8; 16];
    paint(&frame, HoverState::default(), &mut tiny);
}

#[test]
fn flash_is_time_gated_only_when_animations_are_on() {
    use crate::view::{flash_active, FLASH_MS};
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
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
    assert!(!flash_active(Some(t0), t0, false));
}
