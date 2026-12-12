//! Unit tests for the pure settings reducer (schema-v3 frosted glass + mouse clicks).

use crate::model::*;
use config_core::{Config, PanelPosition, ThemePreference};

fn model() -> SettingsModel {
    from_config(&Config::default())
}

fn press(m: &SettingsModel, key: Key) -> (SettingsModel, Vec<Effect>) {
    key_action(m, key)
}

fn tokens(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Token(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

fn row_idx(kind: RowKind) -> usize {
    default_rows()
        .iter()
        .position(|r| *r == kind)
        .expect("row exists")
}

#[test]
fn rows_include_glass_controls_and_grouped_fonts_with_save_before_quit() {
    let rows = default_rows();
    assert_eq!(rows.len(), 19);
    assert_eq!(rows[0], RowKind::Theme);
    assert_eq!(rows[1], RowKind::Blur);
    assert_eq!(rows[2], RowKind::Opacity);
    assert_eq!(rows[3], RowKind::CornerRadius);
    // All four font settings are grouped contiguously together.
    assert_eq!(rows[4], RowKind::FontFamily);
    assert_eq!(rows[5], RowKind::FontCjkFamily);
    assert_eq!(rows[6], RowKind::FontMonoFamily);
    assert_eq!(rows[7], RowKind::FontSize);
    assert!(rows[4..=7].iter().all(|r| is_font_row(*r)));
    assert!(rows.contains(&RowKind::Display));
    assert!(rows.contains(&RowKind::Bluetooth));
    assert!(rows.contains(&RowKind::TaskManager));
    assert_eq!(rows[rows.len() - 2], RowKind::Save);
    assert_eq!(rows[rows.len() - 1], RowKind::Quit);
}

#[test]
fn down_and_tab_move_focus_down_up_wraps() {
    let m = model();
    let last = m.rows.len() - 1;
    let (m1, e1) = press(&m, Key::Down);
    assert_eq!(m1.focus, 1);
    assert_eq!(tokens(&e1), vec!["SETTINGS_FOCUS row=1"]);
    let (m2, e2) = press(&m1, Key::Tab);
    assert_eq!(m2.focus, 2);
    assert_eq!(tokens(&e2), vec!["SETTINGS_FOCUS row=2"]);
    let (m3, e3) = press(&m, Key::Up);
    assert_eq!(m3.focus, last);
    assert_eq!(tokens(&e3), vec![format!("SETTINGS_FOCUS row={last}")]);
    let (m4, _) = press(&m3, Key::Down);
    assert_eq!(m4.focus, 0);
}

#[test]
fn enter_cycles_theme_light_dark_auto() {
    let m = model();
    assert_eq!(m.edits.theme, ThemePreference::Auto);
    let (m1, e1) = press(&m, Key::Enter);
    assert_eq!(m1.edits.theme, ThemePreference::Light);
    assert_eq!(tokens(&e1), vec!["SETTINGS_EDIT row=theme value=light"]);
    assert!(m1.dirty);
    let (m2, _) = press(&m1, Key::Enter);
    assert_eq!(m2.edits.theme, ThemePreference::Dark);
    let (m3, e3) = press(&m2, Key::Enter);
    assert_eq!(m3.edits.theme, ThemePreference::Auto);
    assert_eq!(tokens(&e3), vec!["SETTINGS_EDIT row=theme value=auto"]);
}

#[test]
fn blur_opacity_and_radius_edit_cleanly() {
    let mut m = model();
    m.focus = row_idx(RowKind::Blur);
    let (m1, e1) = press(&m, Key::Enter);
    assert!(!m1.edits.blur);
    assert_eq!(tokens(&e1), vec!["SETTINGS_EDIT row=blur value=off"]);

    m.focus = row_idx(RowKind::Opacity);
    let (m2, e2) = press(&m, Key::Left);
    assert_eq!(m2.edits.opacity, 73);
    assert_eq!(tokens(&e2), vec!["SETTINGS_EDIT row=opacity value=73"]);

    m.focus = row_idx(RowKind::CornerRadius);
    let (m3, e3) = press(&m, Key::Right);
    assert_eq!(m3.edits.corner_radius, 14);
    assert_eq!(tokens(&e3), vec!["SETTINGS_EDIT row=radius value=14"]);

    m.focus = row_idx(RowKind::FontFamily);
    let (m_ui, e_ui) = press(&m, Key::Right);
    assert_ne!(m_ui.edits.font_family, m.edits.font_family);
    assert!(tokens(&e_ui)[0].starts_with("SETTINGS_EDIT row=font_family value="));

    m.focus = row_idx(RowKind::FontCjkFamily);
    let (m_cjk, e_cjk) = press(&m, Key::Enter);
    assert_ne!(m_cjk.edits.font_cjk_family, m.edits.font_cjk_family);
    assert!(tokens(&e_cjk)[0].starts_with("SETTINGS_EDIT row=font_cjk_family value="));

    m.focus = row_idx(RowKind::FontMonoFamily);
    let (m_mono, e_mono) = press(&m, Key::Left);
    assert_ne!(m_mono.edits.font_mono_family, m.edits.font_mono_family);
    assert!(tokens(&e_mono)[0].starts_with("SETTINGS_EDIT row=font_mono_family value="));

    m.focus = row_idx(RowKind::FontSize);
    let (m4, e4) = press(&m, Key::Right);
    assert_eq!(m4.edits.font_size, config_core::DEFAULT_FONT_SIZE_PT + 1);
    assert_eq!(
        tokens(&e4),
        vec![format!(
            "SETTINGS_EDIT row=font_size value={}",
            config_core::DEFAULT_FONT_SIZE_PT + 1
        )]
    );
}

#[test]
fn mouse_click_activates_toggles_and_steps_sliders() {
    let m = model();
    let (m1, _) = click_row(&m, row_idx(RowKind::Blur), true);
    assert!(!m1.edits.blur);
    let (m2, _) = click_row(&m, row_idx(RowKind::Opacity), false);
    assert_eq!(m2.edits.opacity, m.edits.opacity - OPACITY_STEP);
    let (m_font_next, _) = click_row(&m, row_idx(RowKind::FontFamily), true);
    assert_ne!(m_font_next.edits.font_family, m.edits.font_family);
    let (m_font_back, _) = click_row(&m_font_next, row_idx(RowKind::FontFamily), false);
    assert_eq!(m_font_back.edits.font_family, m.edits.font_family);
    let (m_op0, e_op0) = set_slider_ratio(&m, row_idx(RowKind::Opacity), 0.0);
    assert_eq!(m_op0.edits.opacity, OPACITY_UI_MIN);
    assert_eq!(tokens(&e_op0), vec!["SETTINGS_EDIT row=opacity value=30"]);
    let (m_op1, e_op1) = set_slider_ratio(&m_op0, row_idx(RowKind::Opacity), 1.0);
    assert_eq!(m_op1.edits.opacity, OPACITY_UI_MAX);
    assert_eq!(tokens(&e_op1), vec!["SETTINGS_EDIT row=opacity value=100"]);
    let (m_fs, _) = set_slider_ratio(&m, row_idx(RowKind::FontSize), 0.5);
    assert_eq!(m_fs.edits.font_size, 14);
    let (m3, e3) = click_row(&m, row_idx(RowKind::Audio), true);
    assert_eq!(m3.focus, row_idx(RowKind::Audio));
    assert!(e3.contains(&Effect::Launch("pavucontrol")));
    let (_, e4) = click_row(&m, row_idx(RowKind::Display), true);
    assert!(e4.contains(&Effect::Launch("wdisplays")));
    let (_, e5) = click_row(&m, row_idx(RowKind::Bluetooth), true);
    assert!(e5.contains(&Effect::Launch("blueman-manager")));
    let (_, e6) = click_row(&m, row_idx(RowKind::TaskManager), true);
    assert!(e6.contains(&Effect::Launch("m0-sysmon")));
}

#[test]
fn space_toggles_hour12_and_animations_and_position() {
    let mut m = model();
    m.focus = row_idx(RowKind::Hour12);
    let (m1, e1) = press(&m, Key::Space);
    assert!(m1.edits.hour12);
    assert_eq!(tokens(&e1), vec!["SETTINGS_EDIT row=hour12 value=on"]);

    m.focus = row_idx(RowKind::Animations);
    let (m2, e2) = press(&m, Key::Enter);
    assert!(!m2.edits.animations);
    assert_eq!(tokens(&e2), vec!["SETTINGS_EDIT row=animations value=off"]);

    m.focus = row_idx(RowKind::PanelPosition);
    let (m3, e3) = press(&m, Key::Enter);
    assert_eq!(m3.edits.panel_position, PanelPosition::Bottom);
    assert_eq!(tokens(&e3), vec!["SETTINGS_EDIT row=position value=bottom"]);
}

#[test]
fn left_right_step_height_by_four_and_clamp() {
    let mut m = model();
    m.edits.panel_height = 32;
    m.focus = row_idx(RowKind::PanelHeight);
    let (m1, e1) = press(&m, Key::Left);
    assert_eq!(m1.edits.panel_height, 28);
    assert_eq!(tokens(&e1), vec!["SETTINGS_EDIT row=height value=28"]);
    let (m2, _) = press(&m1, Key::Left);
    let (m3, _) = press(&m2, Key::Left);
    assert_eq!(m3.edits.panel_height, 24);
    let (m4, e4) = press(&m3, Key::Left);
    assert_eq!(m4.edits.panel_height, 24);
    assert!(tokens(&e4).is_empty());
}

#[test]
fn save_row_and_quit_row_emit_effects() {
    let mut m = model();
    m.focus = row_idx(RowKind::Save);
    m.dirty = true;
    let (m1, e1) = press(&m, Key::Enter);
    assert!(m1.saved_flash);
    assert!(!m1.dirty);
    assert_eq!(tokens(&e1), vec!["SETTINGS_SAVED"]);
    assert!(e1.contains(&Effect::Save));

    m.focus = row_idx(RowKind::Quit);
    let (m2, e2) = press(&m, Key::Enter);
    assert!(m2.quit);
    assert!(e2.contains(&Effect::Quit));
}

#[test]
fn from_config_maps_fields_and_degrades_side_positions() {
    let mut cfg = Config::default();
    cfg.appearance.theme = ThemePreference::Dark;
    cfg.appearance.opacity = 65;
    cfg.appearance.blur = false;
    cfg.appearance.corner_radius_px = 16;
    cfg.panel.height_px = 64;
    cfg.panel.position = PanelPosition::Left;
    cfg.clock.hour12 = true;
    cfg.animation.enable_animations = false;
    let m = from_config(&cfg);
    assert_eq!(m.edits.theme, ThemePreference::Dark);
    assert_eq!(m.edits.opacity, 65);
    assert!(!m.edits.blur);
    assert_eq!(m.edits.corner_radius, 16);
    assert_eq!(m.edits.panel_height, 64);
    assert_eq!(m.edits.panel_position, PanelPosition::Top);
    assert!(m.edits.hour12);
    assert!(!m.edits.animations);
}

#[test]
fn diag_key_toggles_the_page_with_stable_tokens() {
    let mut m = model();
    m.diag = diag_rows("wlroots", &[], "/tmp/c.toml", 3, false);
    let (open, e) = press(&m, Key::DiagToggle);
    assert_eq!(open.page, Page::Diagnostics);
    assert_eq!(
        tokens(&e),
        vec!["SETTINGS_DIAG page=open rows=4".to_string()]
    );
    let (closed, e3) = press(&open, Key::DiagToggle);
    assert_eq!(closed.page, Page::Settings);
    assert_eq!(tokens(&e3), vec!["SETTINGS_DIAG page=closed".to_string()]);
}
