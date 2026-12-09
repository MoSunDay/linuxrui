//! Unit tests for the frosted-glass `m0-settings` view layer.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use config_core::{PanelPosition, ThemePreference};

use crate::messages::Lang;
use crate::model::{from_config, RowKind, SettingsModel};
use crate::view::{
    hit_test, layout_rows, paint, pick_fonts, row_value, HitTarget, HoverState, ROWS_Y0, ROW_H,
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
    assert_eq!(row_value(&m, RowKind::FontSize, Lang::En), "12 pt");
    assert_eq!(row_value(&m, RowKind::PanelHeight, Lang::En), "40 px");
    assert_eq!(row_value(&m, RowKind::PanelPosition, Lang::ZhCn), "顶部");
    assert_eq!(row_value(&m, RowKind::Audio, Lang::ZhCn), "打开 ›");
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
            right_half: false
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
            right_half: true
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
