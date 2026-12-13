//! Offline unit tests: valid round-trips, corrupt input, future versions,
//! unknown fields and atomic replace. All file I/O goes to fresh temp dirs.

use crate::io::{load, parse, save};
use crate::{
    AnimationConfig, AppearanceConfig, ClockConfig, Config, ConfigError, LauncherConfig,
    NotificationConfig, PanelConfig, PanelPosition, ThemePreference, CURRENT_SCHEMA_VERSION,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static DIR_SEQ: AtomicU32 = AtomicU32::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = DIR_SEQ.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("config-core-{}-{}-{seq}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn sample() -> Config {
    Config {
        schema_version: CURRENT_SCHEMA_VERSION,
        appearance: AppearanceConfig {
            theme: ThemePreference::Dark,
            icon_theme: "Papirus".into(),
            opacity: 80,
            blur: true,
            corner_radius_px: 12,
            font_family: "Noto Sans".into(),
            font_cjk_family: "Noto Sans CJK SC DemiLight".into(),
            font_mono_family: "DejaVu Sans Mono".into(),
            font_size_pt: 12,
        },
        animation: AnimationConfig {
            enable_animations: false,
            max_duration_ms: 90,
        },
        clock: ClockConfig {
            hour12: true,
            timezone: "UTC".into(),
        },
        panel: PanelConfig {
            position: PanelPosition::Top,
            height_px: 32,
            modules: vec!["window-list".into(), "clock".into()],
        },
        launcher: LauncherConfig {
            remember_search_history: true,
        },
        notification: NotificationConfig::default(),
    }
}

#[test]
fn valid_document_parses_with_defaults() {
    // A bare v1 document migrates to v2 on the way in.
    let cfg = parse("schema_version = 1\n").expect("minimal doc parses");
    assert_eq!(cfg.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(cfg.appearance.theme, ThemePreference::Auto);
    // T5.1: schema defaults mirror the shipped panel (top bar, 42 px).
    assert_eq!(cfg.panel.position, PanelPosition::Top);
    assert_eq!(cfg.panel.height_px, 42);
    assert!(!cfg.launcher.remember_search_history);
    assert!(!cfg.notification.dnd);
    assert!(cfg.notification.privacy.show_body);
    // T5.2: [clock] seeds from the migration (24h, system local time).
    assert_eq!(cfg.clock, ClockConfig::default());
    assert!(!cfg.clock.hour12);
    assert_eq!(cfg.clock.timezone, "");
}

#[test]
fn migration_v1_renames_duration_and_adds_clock() {
    let cfg =
        parse("schema_version = 1\n[animation]\nenable_animations = true\nduration_ms = 250\n")
            .expect("v1 file with the legacy animation field parses");
    assert_eq!(cfg.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(cfg.animation.enable_animations);
    assert_eq!(cfg.animation.max_duration_ms, 250);
    assert_eq!(cfg.clock, ClockConfig::default());
}

#[test]
fn migration_v1_prefers_max_duration_when_both_present() {
    // Hand-merged file: the v2 spelling wins, the legacy key is dropped.
    let cfg = parse(
        "schema_version = 1\n[animation]\nenable_animations = true\nduration_ms = 250\nmax_duration_ms = 90\n",
    )
    .expect("both spellings parse");
    assert_eq!(cfg.animation.max_duration_ms, 90);
}

#[test]
fn migration_v1_without_animation_uses_defaults() {
    let cfg = parse("schema_version = 1\n[appearance]\ntheme = \"light\"\n")
        .expect("v1 file without [animation] parses");
    assert_eq!(cfg.animation.max_duration_ms, 150);
    assert!(cfg.animation.enable_animations);
}

#[test]
fn v2_document_round_trips_byte_stable() {
    let dir = temp_dir("v2-roundtrip");
    let path = dir.join("config.toml");
    let cfg = sample();
    save(&path, &cfg).expect("v2 save");
    let text = fs::read_to_string(&path).expect("read back");
    assert_eq!(parse(&text).expect("reparse"), cfg);
    // Byte-stable: a second save of the reparsed config is identical.
    save(&path, &cfg).expect("second save");
    assert_eq!(fs::read_to_string(&path).expect("reread"), text);
}

#[test]
fn v1_unknown_field_survives_migration() {
    // Migration runs first; unknown keys must still be reported after it
    // (never silently swallowed by the table rewrite).
    let err = parse("schema_version = 1\nbogus = 1\n").unwrap_err();
    let ConfigError::UnknownField { detail } = err else {
        panic!("expected UnknownField, got {err:?}")
    };
    assert!(detail.contains("bogus"), "detail names the key: {detail}");
}

#[test]
fn save_then_load_round_trips() {
    let dir = temp_dir("roundtrip");
    let path = dir.join("desktop.toml");
    save(&path, &sample()).expect("save");
    let loaded = load(&path).expect("load after save");
    assert_eq!(loaded, sample());
}

#[test]
fn atomic_replace_is_readable_and_leaves_no_temp_files() {
    let dir = temp_dir("atomic");
    let path = dir.join("desktop.toml");
    save(&path, &sample()).expect("first save");
    let mut next = sample();
    next.panel.height_px = 40;
    next.appearance.theme = ThemePreference::Light;
    save(&path, &next).expect("second save replaces atomically");
    let loaded = load(&path).expect("load after atomic replace");
    assert_eq!(loaded, next);
    let leftovers: Vec<_> = fs::read_dir(&dir)
        .expect("list dir")
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files must be renamed away, found {leftovers:?}"
    );
    assert_eq!(fs::read_dir(&dir).expect("list dir").count(), 1);
}

#[test]
fn corrupt_toml_is_a_parse_error() {
    let err = parse("schema_version = 1\n[panel\nbroken").unwrap_err();
    assert!(matches!(err, ConfigError::Parse { .. }), "got {err:?}");
}

#[test]
fn future_version_is_read_only() {
    let future = CURRENT_SCHEMA_VERSION + 1;
    let doc = format!("schema_version = {future}\n[panel]\nheight_px = 10\n");
    let err = parse(&doc).unwrap_err();
    assert_eq!(
        err,
        ConfigError::FutureVersion {
            found: future,
            supported: CURRENT_SCHEMA_VERSION
        }
    );
    let text = err.to_string();
    assert!(
        text.contains("read-only"),
        "error must explain read-only protection: {text}"
    );
}

#[test]
fn missing_schema_version_is_explicit() {
    assert_eq!(
        parse("[panel]\nheight_px = 10\n").unwrap_err(),
        ConfigError::MissingSchemaVersion
    );
}

#[test]
fn non_integer_schema_version_is_explicit() {
    let err = parse("schema_version = \"one\"\n").unwrap_err();
    assert!(
        matches!(err, ConfigError::InvalidSchemaVersion { .. }),
        "got {err:?}"
    );
}

#[test]
fn unknown_field_is_explicit() {
    let err = parse("schema_version = 1\n[panel]\nheigth_px = 10\n").unwrap_err();
    assert!(
        matches!(err, ConfigError::UnknownField { .. }),
        "got {err:?}"
    );
    let ConfigError::UnknownField { detail } = err else {
        panic!()
    };
    assert!(
        detail.contains("heigth_px"),
        "detail should name the key: {detail}"
    );
}

#[test]
fn wrong_value_type_is_a_parse_error() {
    let err = parse("schema_version = 1\n[panel]\nposition = \"diagonal\"\n").unwrap_err();
    assert!(matches!(err, ConfigError::Parse { .. }), "got {err:?}");
}

#[test]
fn out_of_range_values_are_invalid() {
    let mut cfg = sample();
    cfg.animation.max_duration_ms = 60_000;
    assert!(matches!(
        crate::validate(&cfg).unwrap_err(),
        ConfigError::Invalid { .. }
    ));
    let mut cfg = sample();
    cfg.panel.height_px = 2;
    assert!(matches!(
        crate::validate(&cfg).unwrap_err(),
        ConfigError::Invalid { .. }
    ));
    let mut cfg = sample();
    cfg.appearance.opacity = 10;
    assert!(matches!(
        crate::validate(&cfg).unwrap_err(),
        ConfigError::Invalid { .. }
    ));
    let mut cfg = sample();
    cfg.appearance.corner_radius_px = 40;
    assert!(matches!(
        crate::validate(&cfg).unwrap_err(),
        ConfigError::Invalid { .. }
    ));
    let mut cfg = sample();
    cfg.appearance.font_size_pt = 4;
    assert!(matches!(
        crate::validate(&cfg).unwrap_err(),
        ConfigError::Invalid { .. }
    ));
    let mut cfg = sample();
    cfg.appearance.font_family = "Bad\nFont".into();
    assert!(matches!(
        crate::validate(&cfg).unwrap_err(),
        ConfigError::Invalid { .. }
    ));
    let mut cfg = sample();
    cfg.appearance.font_cjk_family = "  ".into();
    assert!(matches!(
        crate::validate(&cfg).unwrap_err(),
        ConfigError::Invalid { .. }
    ));
    let mut cfg = sample();
    cfg.appearance.font_mono_family = "Bad\tMono".into();
    assert!(matches!(
        crate::validate(&cfg).unwrap_err(),
        ConfigError::Invalid { .. }
    ));
}

#[test]
fn save_refuses_future_version_struct() {
    let dir = temp_dir("refuse-future");
    let path = dir.join("desktop.toml");
    let mut cfg = sample();
    cfg.schema_version = 99;
    assert_eq!(
        save(&path, &cfg).unwrap_err(),
        ConfigError::FutureVersion {
            found: 99,
            supported: CURRENT_SCHEMA_VERSION
        }
    );
    assert!(
        !path.exists(),
        "refused save must not touch the target file"
    );
}

#[test]
fn default_path_prefers_m0_config_then_xdg_then_home() {
    use crate::io::default_path_from;
    use std::collections::HashMap;
    use std::ffi::OsString;
    let env = |pairs: &[(&str, &str)]| {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        move |key: &str| map.get(key).cloned()
    };
    // M0_CONFIG wins outright (used verbatim, even when relative).
    assert_eq!(
        default_path_from(env(&[
            ("M0_CONFIG", "/run/m0.toml"),
            ("XDG_CONFIG_HOME", "/xdg")
        ])),
        Some(PathBuf::from("/run/m0.toml"))
    );
    // XDG_CONFIG_HOME next, empty values ignored like the spec says.
    assert_eq!(
        default_path_from(env(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/home/u")])),
        Some(PathBuf::from("/xdg/m0/config.toml"))
    );
    assert_eq!(
        default_path_from(env(&[("XDG_CONFIG_HOME", ""), ("HOME", "/home/u")])),
        Some(PathBuf::from("/home/u/.config/m0/config.toml"))
    );
    assert_eq!(default_path_from(env(&[])), None);
}

#[test]
fn fallback_kind_maps_every_variant_to_a_stable_token() {
    use crate::ConfigError;
    assert_eq!(ConfigError::MissingSchemaVersion.fallback_kind(), "parse");
    assert_eq!(
        ConfigError::InvalidSchemaVersion { value: "x".into() }.fallback_kind(),
        "parse"
    );
    assert_eq!(
        ConfigError::Parse {
            detail: String::new(),
        }
        .fallback_kind(),
        "parse"
    );
    assert_eq!(
        ConfigError::Io {
            path: String::new(),
            source: String::new(),
        }
        .fallback_kind(),
        "io"
    );
    assert_eq!(
        ConfigError::FutureVersion {
            found: 99,
            supported: CURRENT_SCHEMA_VERSION
        }
        .fallback_kind(),
        "future"
    );
    assert_eq!(
        ConfigError::UnknownVersion { found: 0 }.fallback_kind(),
        "unknown"
    );
    assert_eq!(
        ConfigError::UnknownField {
            detail: String::new(),
        }
        .fallback_kind(),
        "unknown_field"
    );
    assert_eq!(
        ConfigError::Invalid {
            detail: String::new(),
        }
        .fallback_kind(),
        "invalid"
    );
}

#[test]
fn watcher_rejects_missing_dir_watches_missing_file_and_fires_on_saves() {
    use crate::watch::{Watcher, COALESCE_WINDOW};
    use std::time::Instant;

    let dir = temp_dir("watch");
    // No parent dir: Err — the rename signal would be lost.
    let nowhere = dir.join("no").join("such").join("config.toml");
    assert!(Watcher::new(&nowhere).is_err());
    // Existing dir, missing file: Ok — the dir watch covers a later save
    // creating it (documented choice in watch.rs).
    let path = dir.join("config.toml");
    let mut w = Watcher::new(&path).expect("missing file is watchable");
    assert!(!w.poll_change(Instant::now()));

    // Real saves (temp+fsync+rename, exactly what settings does): the
    // parent-dir IN_MOVED_TO of the config name must fire, the watch must
    // re-arm over the replaced inode, and bursts must coalesce.
    let cfg = sample();
    save(&path, &cfg).expect("save");
    let t0 = Instant::now();
    assert!(w.poll_change(t0), "MOVED_TO must fire");
    assert!(!w.poll_change(t0), "queue drained");
    save(&path, &cfg).expect("save 2");
    // Synthetic instants keep the window math deterministic: this save
    // lands inside burst one's deadline.
    assert!(
        !w.poll_change(t0 + COALESCE_WINDOW / 2),
        "coalesced into the first burst"
    );
    let t1 = t0 + COALESCE_WINDOW * 4;
    save(&path, &cfg).expect("save 3");
    assert!(w.poll_change(t1), "post-window burst fires");
    assert!(!w.poll_change(t1), "drained again");
}

#[test]
fn notification_dnd_round_trips_and_defaults_false_for_legacy_v3() {
    let legacy = parse("schema_version = 3\n[notification.privacy]\nshow_body = false\n")
        .expect("legacy v3 without dnd parses");
    assert!(!legacy.notification.dnd);
    assert!(!legacy.notification.privacy.show_body);

    let dir = temp_dir("dnd-roundtrip");
    let path = dir.join("config.toml");
    let mut cfg = sample();
    cfg.notification.dnd = true;
    save(&path, &cfg).expect("save dnd=true");
    let loaded = load(&path).expect("reload dnd=true");
    assert!(loaded.notification.dnd);
    assert_eq!(loaded, cfg);
}
