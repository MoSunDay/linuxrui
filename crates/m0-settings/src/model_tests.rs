//! Unit tests for the pure settings reducer (T5.4): focus movement,
//! row activation, height clamping, save/quit effects, config mapping.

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

#[test]
fn rows_are_seven_with_save_before_quit() {
    let rows = default_rows();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[5], RowKind::Save);
    assert_eq!(rows[6], RowKind::Quit);
}

#[test]
fn down_and_tab_move_focus_down_up_wraps() {
    let m = model();
    let (m1, e1) = press(&m, Key::Down);
    assert_eq!(m1.focus, 1);
    assert_eq!(tokens(&e1), vec!["SETTINGS_FOCUS row=1"]);
    let (m2, e2) = press(&m1, Key::Tab);
    assert_eq!(m2.focus, 2);
    assert_eq!(tokens(&e2), vec!["SETTINGS_FOCUS row=2"]);
    // Up from row 0 wraps to the Quit row.
    let (m3, e3) = press(&m, Key::Up);
    assert_eq!(m3.focus, 6);
    assert_eq!(tokens(&e3), vec!["SETTINGS_FOCUS row=6"]);
    // Down from the last row wraps to the top.
    let (m4, _) = press(&m3, Key::Down);
    assert_eq!(m4.focus, 0);
}

#[test]
fn enter_cycles_theme_light_dark_auto() {
    let m = model();
    assert_eq!(m.edits.theme, ThemePreference::Auto); // config default
                                                      // Defaults start at auto; first Enter → light.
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
fn space_toggles_hour12_with_on_off_tokens() {
    let mut m = model();
    m.focus = 3; // hour12 row
    let (m1, e1) = press(&m, Key::Space);
    assert!(m1.edits.hour12);
    assert_eq!(tokens(&e1), vec!["SETTINGS_EDIT row=hour12 value=on"]);
    let (_, e2) = press(&m1, Key::Enter);
    assert_eq!(tokens(&e2), vec!["SETTINGS_EDIT row=hour12 value=off"]);
}

#[test]
fn enter_toggles_animations() {
    let mut m = model();
    m.focus = 4; // animations row
    let (m1, e1) = press(&m, Key::Enter);
    assert!(!m1.edits.animations); // default true → toggled off
    assert_eq!(tokens(&e1), vec!["SETTINGS_EDIT row=animations value=off"]);
    assert!(m1.dirty);
}

#[test]
fn enter_toggles_position_between_top_and_bottom_only() {
    let mut m = model();
    m.focus = 2; // position row; the config default is top
    let (m1, e1) = press(&m, Key::Enter);
    assert_eq!(m1.edits.panel_position, PanelPosition::Bottom);
    assert_eq!(tokens(&e1), vec!["SETTINGS_EDIT row=position value=bottom"]);
    let (m2, e2) = press(&m1, Key::Enter);
    assert_eq!(m2.edits.panel_position, PanelPosition::Top);
    assert_eq!(tokens(&e2), vec!["SETTINGS_EDIT row=position value=top"]);
}

#[test]
fn left_right_step_height_by_four_and_clamp() {
    let mut m = model();
    m.edits.panel_height = 32;
    m.focus = 1;
    let (m1, e1) = press(&m, Key::Left);
    assert_eq!(m1.edits.panel_height, 28);
    assert_eq!(tokens(&e1), vec!["SETTINGS_EDIT row=height value=28"]);
    let (m2, _) = press(&m1, Key::Left);
    let (m3, _) = press(&m2, Key::Left);
    assert_eq!(m3.edits.panel_height, 24);
    // At the clamp a further Left changes nothing and stays silent.
    let (m4, e4) = press(&m3, Key::Left);
    assert_eq!(m4.edits.panel_height, 24);
    assert!(tokens(&e4).is_empty());
    let (m5, e5) = press(&m4, Key::Right);
    assert_eq!(m5.edits.panel_height, 28);
    assert_eq!(tokens(&e5), vec!["SETTINGS_EDIT row=height value=28"]);
    let mut hi = m.clone();
    hi.edits.panel_height = 96;
    let (hi1, ehi) = press(&hi, Key::Right);
    assert_eq!(hi1.edits.panel_height, 96);
    assert!(tokens(&ehi).is_empty());
}

#[test]
fn height_edits_only_apply_on_the_height_row() {
    let mut m = model();
    m.edits.panel_height = 32;
    // focus 0 = theme: Left/Right must not touch the height.
    let (m1, _) = press(&m, Key::Left);
    assert_eq!(m1.edits.panel_height, 32);
    assert!(!m1.dirty);
}

#[test]
fn enter_on_the_height_row_is_a_noop() {
    let mut m = model();
    m.focus = 1;
    let (m1, e1) = press(&m, Key::Enter);
    assert_eq!(m1.edits, m.edits);
    assert!(!m1.dirty);
    assert!(e1.is_empty());
}

#[test]
fn save_row_emits_save_effect_and_flash() {
    let mut m = model();
    m.focus = 5;
    m.dirty = true;
    let (m1, e1) = press(&m, Key::Enter);
    assert!(m1.saved_flash);
    assert!(!m1.dirty);
    assert_eq!(tokens(&e1), vec!["SETTINGS_SAVED"]);
    assert!(e1.contains(&Effect::Save));
    assert!(!m1.quit);
}

#[test]
fn quit_row_and_escape_both_quit() {
    let mut m = model();
    m.focus = 6;
    let (m1, e1) = press(&m, Key::Enter);
    assert!(m1.quit);
    assert_eq!(tokens(&e1), vec!["SETTINGS_QUIT"]);
    assert!(e1.contains(&Effect::Quit));
    let (m2, e2) = press(&model(), Key::Escape);
    assert!(m2.quit);
    assert_eq!(tokens(&e2), vec!["SETTINGS_QUIT"]);
    assert!(e2.contains(&Effect::Quit));
}

#[test]
fn from_config_maps_fields_and_degrades_side_positions() {
    let mut cfg = Config::default();
    cfg.appearance.theme = ThemePreference::Dark;
    cfg.panel.height_px = 64;
    cfg.panel.position = PanelPosition::Left;
    cfg.clock.hour12 = true;
    cfg.animation.enable_animations = false;
    let m = from_config(&cfg);
    assert_eq!(m.edits.theme, ThemePreference::Dark);
    assert_eq!(m.edits.panel_height, 64);
    assert_eq!(m.edits.panel_position, PanelPosition::Top);
    assert!(m.edits.hour12);
    assert!(!m.edits.animations);
    assert!(!m.dirty);
    assert_eq!(m.focus, 0);
}

#[test]
fn a_loaded_out_of_ui_range_height_survives_until_edited() {
    let mut cfg = Config::default();
    cfg.panel.height_px = 256; // schema-legal, above the UI clamp
    let m = from_config(&cfg);
    assert_eq!(m.edits.panel_height, 256);
    let mut focused = m.clone();
    focused.focus = 1;
    let (edited, e) = press(&focused, Key::Right);
    // First edit pulls the value into the UI range.
    assert_eq!(edited.edits.panel_height, HEIGHT_UI_MAX);
    assert_eq!(
        tokens(&e),
        vec![format!("SETTINGS_EDIT row=height value={HEIGHT_UI_MAX}")]
    );
}

#[test]
fn row_names_are_log_stable() {
    assert_eq!(row_name(RowKind::Theme), "theme");
    assert_eq!(row_name(RowKind::PanelHeight), "height");
    assert_eq!(row_name(RowKind::PanelPosition), "position");
    assert_eq!(row_name(RowKind::Hour12), "hour12");
    assert_eq!(row_name(RowKind::Animations), "animations");
    assert_eq!(row_name(RowKind::Save), "save");
    assert_eq!(row_name(RowKind::Quit), "quit");
    assert_eq!(on_off(true), "on");
    assert_eq!(on_off(false), "off");
}

#[test]
fn diag_key_toggles_the_page_with_stable_tokens() {
    let mut m = model();
    m.diag = diag_rows("wlroots", &[], "/tmp/c.toml", 2, false);
    let (open, e) = press(&m, Key::DiagToggle);
    assert_eq!(open.page, Page::Diagnostics);
    assert_eq!(
        tokens(&e),
        vec!["SETTINGS_DIAG page=open rows=4".to_string()]
    );
    // Read-only page: focus keys are no-ops, d toggles back, Esc quits.
    let (same, e2) = press(&open, Key::Down);
    assert_eq!(same, open);
    assert!(tokens(&e2).is_empty());
    let (closed, e3) = press(&open, Key::DiagToggle);
    assert_eq!(closed.page, Page::Settings);
    assert_eq!(tokens(&e3), vec!["SETTINGS_DIAG page=closed".to_string()]);
    let (quit, e4) = press(&open, Key::Escape);
    assert!(quit.quit);
    assert_eq!(tokens(&e4), vec!["SETTINGS_QUIT".to_string()]);
}

#[test]
fn diag_rows_cap_protocol_entries_at_twelve() {
    let many: Vec<(String, &'static str)> = (0..20).map(|i| (format!("proto_{i}"), "ok")).collect();
    let rows = diag_rows("wlroots", &many, "/tmp/c.toml", 2, true);
    // 1 family + 12 protocols + config + schema + saved.
    assert_eq!(rows.len(), 1 + DIAG_PROTOCOL_CAP + 3);
    assert_eq!(
        rows[1],
        DiagRow::Protocol {
            name: "proto_0".into(),
            tier: "ok"
        }
    );
    assert_eq!(
        rows[DIAG_PROTOCOL_CAP],
        DiagRow::Protocol {
            name: "proto_11".into(),
            tier: "ok"
        },
        "first twelve in report order"
    );
    assert_eq!(
        rows.last(),
        Some(&DiagRow::Saved { unsaved: true }),
        "cap truncates protocols, never the config rows"
    );
    assert_eq!(diag_rows("unknown", &[], "", 0, false).len(), 4);
}

#[test]
fn tier_tokens_map_probe_statuses() {
    use wayland_probe::ProtocolStatus;
    assert_eq!(tier_token(ProtocolStatus::Ok), "ok");
    assert_eq!(tier_token(ProtocolStatus::Outdated), "degraded");
    assert_eq!(tier_token(ProtocolStatus::Missing), "missing");
}
