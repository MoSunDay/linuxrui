//! Reload tests (T5.5): the pure half of the apply loop — startup
//! runtime derivation and `apply_reload` token/field decisions. Lives
//! outside `reload.rs` so its 200-line budget holds.

use super::*;
use config_core::{ClockConfig, PanelPosition, ThemePreference};
use smithay_client_toolkit::shell::wlr_layer::Anchor;

fn cfg(theme: ThemePreference, hour12: bool, height: u32, animations: bool) -> Config {
    let mut cfg = Config::default();
    cfg.appearance.theme = theme;
    cfg.clock.hour12 = hour12;
    cfg.panel.height_px = height;
    cfg.animation.enable_animations = animations;
    cfg
}

#[test]
fn startup_runtime_tokens_and_fields() {
    let (rt, tokens) = PanelRuntime::new(cfg(ThemePreference::Light, true, 56, false), true, 42);
    assert_eq!(rt.palette.bg, [245, 246, 248], "light palette is live");
    assert!(rt.hour12);
    assert_eq!(rt.bar_height, 56, "file value wins over the fallback");
    assert_eq!(rt.anchor, Anchor::TOP);
    assert!(!rt.popup_above);
    assert_eq!(tokens, vec!["REDUCED_MOTION=on".to_string()]);

    // No file: the shipped fallback height applies, motion defaults on
    // (enable_animations default true) → REDUCED_MOTION=off.
    let (rt2, tokens2) = PanelRuntime::new(Config::default(), false, 42);
    assert_eq!(rt2.bar_height, 42);
    assert_eq!(tokens2, vec!["REDUCED_MOTION=off".to_string()]);
}

#[test]
fn startup_degrades_log_stable_tokens() {
    let mut c = cfg(ThemePreference::Dark, false, 42, true);
    c.panel.position = PanelPosition::Left;
    c.clock = ClockConfig {
        hour12: false,
        timezone: "Europe/Berlin".into(),
    };
    let (rt, tokens) = PanelRuntime::new(c, true, 42);
    assert_eq!(
        tokens,
        vec![
            "CONFIG_FALLBACK kind=unsupported_position".to_string(),
            "CLOCK_TZ_UTC_ONLY".to_string(),
            "REDUCED_MOTION=off".to_string(),
        ]
    );
    assert_eq!(rt.anchor, Anchor::TOP, "Left degrades to Top");
}

#[test]
fn apply_reload_swaps_palette_clock_and_geometry_live() {
    let (mut rt, _) = PanelRuntime::new(cfg(ThemePreference::Dark, false, 42, true), true, 42);
    let tokens = apply_reload(&mut rt, cfg(ThemePreference::Light, true, 60, true));
    assert_eq!(rt.palette.bg, [245, 246, 248]);
    assert!(rt.hour12);
    assert_eq!(rt.bar_height, 60);
    assert_eq!(
        tokens.last().unwrap(),
        "CONFIG_RELOADED theme=light hour12=1"
    );
    // No animation flip → no REDUCED_MOTION token in the reload burst.
    assert!(!tokens.iter().any(|t| t.starts_with("REDUCED_MOTION")));
}

#[test]
fn apply_reload_reports_motion_flips_and_bottom_position() {
    let (mut rt, _) = PanelRuntime::new(cfg(ThemePreference::Dark, false, 42, true), true, 42);
    let mut c = cfg(ThemePreference::Dark, false, 48, false);
    c.panel.position = PanelPosition::Bottom;
    let tokens = apply_reload(&mut rt, c);
    assert!(tokens.contains(&"REDUCED_MOTION=on".to_string()));
    assert_eq!(rt.anchor, Anchor::BOTTOM);
    assert!(rt.popup_above, "popups hang above a bottom bar");
    assert_eq!(
        tokens.last().unwrap(),
        "CONFIG_RELOADED theme=dark hour12=0"
    );
}

#[test]
fn supported_positions_map_to_their_edges() {
    assert_eq!(panel_anchor(PanelPosition::Top), Anchor::TOP);
    assert_eq!(panel_anchor(PanelPosition::Bottom), Anchor::BOTTOM);
    // Unsupported edges degrade to Top (the caller logs the token).
    assert_eq!(panel_anchor(PanelPosition::Left), Anchor::TOP);
    assert_eq!(panel_anchor(PanelPosition::Right), Anchor::TOP);
}

#[test]
fn theme_names_are_stable_tokens() {
    assert_eq!(theme_name(ThemePreference::Light), "light");
    assert_eq!(theme_name(ThemePreference::Dark), "dark");
    assert_eq!(theme_name(ThemePreference::Auto), "auto");
}

#[test]
fn persist_dnd_round_trips_and_preserves_other_sections() {
    let dir = std::env::temp_dir().join(format!("m0-panel-dnd-test-{}-1", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("config.toml");

    // First write creates the parent dir + config file with dnd = true.
    persist_dnd_at(&path, true).expect("create config with dnd=true");
    let loaded = config_core::io::load(&path).expect("reload created config");
    assert!(loaded.notification.dnd);
    assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);

    // Custom fields on disk survive a subsequent DND toggle.
    let mut custom = loaded;
    custom.appearance.theme = ThemePreference::Light;
    custom.clock.hour12 = true;
    custom.notification.privacy.show_body = false;
    config_core::io::save(&path, &custom).expect("save custom config");

    persist_dnd_at(&path, false).expect("toggle dnd=false");
    let after = config_core::io::load(&path).expect("reload after toggle");
    assert!(!after.notification.dnd);
    assert_eq!(after.appearance.theme, ThemePreference::Light);
    assert!(after.clock.hour12);
    assert!(!after.notification.privacy.show_body);

    // Runtime tracks notification.dnd on both startup and live reload.
    let (mut rt, _) = PanelRuntime::new(after, true, 42);
    assert!(!rt.dnd);
    let mut reloaded = custom;
    reloaded.notification.dnd = true;
    let _ = apply_reload(&mut rt, reloaded);
    assert!(rt.dnd);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn persist_dnd_refuses_future_or_corrupt_config_without_clobbering() {
    let dir = std::env::temp_dir().join(format!("m0-panel-dnd-test-{}-2", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("config.toml");
    let raw = "schema_version = 99\n";
    std::fs::write(&path, raw).expect("write future config");

    let err = persist_dnd_at(&path, true).expect_err("must refuse future schema");
    assert_eq!(err.fallback_kind(), "future");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);

    let _ = std::fs::remove_dir_all(&dir);
}
