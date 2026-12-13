//! Edits → config mapping + the save wrapper (T5.4).
//!
//! [`edits_to_config`] is pure: it copies the loaded base document and
//! overwrites exactly the five editable schema-v2 fields (everything
//! else — modules, launcher, notification sections — survives a save
//! round-trip untouched). [`save_config`] is the only I/O here: a thin
//! wrapper over `config_core::io::save` that logs one stable token and
//! never echoes config content.

use std::path::Path;

use config_core::{Config, ConfigError};

use crate::model::Edits;

/// Resolve the base config to overlay settings edits onto: when `disk`
/// parsed cleanly, use that fresh document so concurrent external changes
/// (such as `m0-panel` persisting `notification.dnd`) survive a settings save.
/// A `FutureVersion` on disk is returned as `Err` so the caller refuses to
/// clobber a newer schema.
pub fn resolve_save_base(
    startup_base: &Config,
    disk: Option<Result<Config, ConfigError>>,
) -> Result<Config, ConfigError> {
    match disk {
        Some(Ok(fresh)) => Ok(fresh),
        Some(Err(e @ ConfigError::FutureVersion { .. })) => Err(e),
        Some(Err(_)) | None => Ok(startup_base.clone()),
    }
}

/// Overlay the UI edits onto the loaded base config. Pure: the base is
/// cloned, the five editable fields replaced, the result returned (the
/// caller decides whether to save it). The version is stamped to
/// [`config_core::CURRENT_SCHEMA_VERSION`]: a base that never came from
/// disk (missing file → `Config::default()` carries 0) still saves as a
/// fresh v2 document instead of failing `kind=unknown`.
pub fn edits_to_config(base: &Config, edits: &Edits) -> Config {
    let mut cfg = base.clone();
    cfg.schema_version = config_core::CURRENT_SCHEMA_VERSION;
    cfg.appearance.theme = edits.theme;
    cfg.appearance.blur = edits.blur;
    cfg.appearance.opacity = edits.opacity;
    cfg.appearance.corner_radius_px = edits.corner_radius;
    cfg.appearance.font_family = edits.font_family.clone();
    cfg.appearance.font_cjk_family = edits.font_cjk_family.clone();
    cfg.appearance.font_mono_family = edits.font_mono_family.clone();
    cfg.appearance.font_size_pt = edits.font_size;
    cfg.panel.height_px = edits.panel_height;
    cfg.panel.position = edits.panel_position;
    cfg.clock.hour12 = edits.hour12;
    cfg.animation.enable_animations = edits.animations;
    cfg
}

/// The stable log line for a save attempt (pure; `path` is echoed as a
/// path only, never file content).
pub fn save_token(path: &Path, result: &Result<(), ConfigError>) -> String {
    match result {
        Ok(()) => format!("SETTINGS_SAVE_OK path={}", path.display()),
        Err(e) => format!("SETTINGS_SAVE_ERR kind={}", e.fallback_kind()),
    }
}

/// `--save-once` load decision (T5.5, pure): `Ok(base)` proceeds, any
/// load error **refuses** the save (its stable kind rides the
/// `SETTINGS_SAVE_REFUSED kind=…` token) — a future or corrupt file is
/// never clobbered by a non-interactive edit.
pub fn save_once_base(loaded: Result<Config, ConfigError>) -> Result<Config, &'static str> {
    loaded.map_err(|e| e.fallback_kind())
}

/// Save `cfg` atomically (temp file + fsync + rename inside config-core),
/// logging `SETTINGS_SAVE_OK/ERR` with the `m0-settings:` prefix. The
/// schema guards live in config-core: a `schema_version` newer than this
/// build is refused (`FutureVersion`) so an old settings window can never
/// clobber a newer file.
pub fn save_config(path: &Path, cfg: &Config) -> Result<(), ConfigError> {
    let result = config_core::io::save(path, cfg);
    eprintln!("m0-settings: {}", save_token(path, &result));
    if result.is_ok() {
        let rep = glass_ui::font_sync::sync_desktop_fonts(&cfg.appearance);
        if rep.files_updated > 0 || rep.daemons_notified > 0 {
            eprintln!(
                "m0-settings: FONT_SYNC files={} daemons={} pt={}",
                rep.files_updated, rep.daemons_notified, cfg.appearance.font_size_pt
            );
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use config_core::PanelPosition;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    /// Unique scratch file under the system temp dir (no tempfile dep).
    fn scratch(name: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "m0-settings-test-{}-{n}-{name}",
            std::process::id()
        ))
    }

    fn edits() -> Edits {
        Edits {
            theme: config_core::ThemePreference::Dark,
            blur: true,
            opacity: 80,
            corner_radius: 12,
            font_family: "Inter".into(),
            font_cjk_family: "Noto Sans CJK SC DemiLight".into(),
            font_mono_family: "Maple Mono Normal NF CN".into(),
            font_size: 12,
            panel_height: 40,
            panel_position: PanelPosition::Bottom,
            hour12: true,
            animations: false,
        }
    }

    #[test]
    fn edits_overwrite_exactly_the_five_fields() {
        let mut base = Config {
            schema_version: config_core::CURRENT_SCHEMA_VERSION,
            ..Config::default()
        };
        base.panel.modules = vec!["clock".to_string(), "tray".to_string()];
        base.launcher.remember_search_history = false;
        base.notification.dnd = true;
        base.notification.privacy.show_body = false;
        let cfg = edits_to_config(&base, &edits());
        assert_eq!(cfg.schema_version, base.schema_version);
        assert_eq!(cfg.appearance.theme, config_core::ThemePreference::Dark);
        assert_eq!(cfg.appearance.font_family, "Inter");
        assert_eq!(cfg.appearance.font_cjk_family, "Noto Sans CJK SC DemiLight");
        assert_eq!(cfg.appearance.font_mono_family, "Maple Mono Normal NF CN");
        assert_eq!(cfg.panel.height_px, 40);
        assert_eq!(cfg.panel.position, PanelPosition::Bottom);
        assert!(cfg.clock.hour12);
        assert!(!cfg.animation.enable_animations);
        // Untouched sections survive.
        assert_eq!(cfg.panel.modules, base.panel.modules);
        assert!(!cfg.launcher.remember_search_history);
        assert!(cfg.notification.dnd);
        assert!(!cfg.notification.privacy.show_body);
    }

    #[test]
    fn resolve_save_base_keeps_concurrent_dnd_toggle_and_blocks_future_schema() {
        let startup = Config {
            schema_version: config_core::CURRENT_SCHEMA_VERSION,
            ..Config::default()
        };
        let mut on_disk = startup.clone();
        on_disk.notification.dnd = true;
        let chosen = resolve_save_base(&startup, Some(Ok(on_disk))).expect("fresh disk base wins");
        assert!(chosen.notification.dnd);

        let future = ConfigError::FutureVersion {
            found: config_core::CURRENT_SCHEMA_VERSION + 1,
            supported: config_core::CURRENT_SCHEMA_VERSION,
        };
        assert_eq!(
            resolve_save_base(&startup, Some(Err(future.clone()))),
            Err(future)
        );
    }

    #[test]
    fn a_missing_file_base_is_stamped_to_the_current_schema() {
        // The no-config-on-disk startup path uses `Config::default()`
        // (schema_version 0); a first Save must still write a fresh v2
        // document, not fail `kind=unknown`.
        let base = Config::default();
        assert_eq!(base.schema_version, 0);
        let cfg = edits_to_config(&base, &edits());
        assert_eq!(cfg.schema_version, config_core::CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn save_then_load_round_trips_the_edits() {
        let path = scratch("roundtrip.toml");
        let base = Config::default();
        let cfg = edits_to_config(&base, &edits());
        save_config(&path, &cfg).expect("save must succeed");
        let loaded = config_core::io::load(&path).expect("load must succeed");
        assert_eq!(loaded, cfg);
        assert_eq!(loaded.schema_version, config_core::CURRENT_SCHEMA_VERSION);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn refuse_to_overwrite_a_future_schema_version() {
        let path = scratch("future.toml");
        let future = config_core::CURRENT_SCHEMA_VERSION + 1;
        let cfg = Config {
            schema_version: future,
            ..Config::default()
        };
        let err = save_config(&path, &cfg).expect_err("must refuse");
        assert_eq!(
            err,
            ConfigError::FutureVersion {
                found: future,
                supported: config_core::CURRENT_SCHEMA_VERSION
            }
        );
        assert!(!path.exists(), "no file may be created on refusal");
    }

    #[test]
    fn save_tokens_are_log_stable() {
        let ok = save_token(Path::new("/tmp/x.toml"), &Ok(()));
        assert_eq!(ok, "SETTINGS_SAVE_OK path=/tmp/x.toml");
        let io_err = ConfigError::Io {
            path: "/tmp/x.toml".into(),
            source: "locked".into(),
        };
        assert_eq!(
            save_token(Path::new("/tmp/x.toml"), &Err(io_err)),
            "SETTINGS_SAVE_ERR kind=io"
        );
        let future = ConfigError::FutureVersion {
            found: 9,
            supported: 2,
        };
        assert_eq!(
            save_token(Path::new("/tmp/x.toml"), &Err(future)),
            "SETTINGS_SAVE_ERR kind=future"
        );
    }

    #[test]
    fn save_once_refuses_future_files_without_touching_them() {
        // The --save-once future rule: a load error of kind=future must
        // refuse the save (never clobber), with the same stable kind the
        // CONFIG_FALLBACK tokens use.
        let path = scratch("save-once-future.toml");
        std::fs::write(&path, "schema_version = 99\n").expect("write future file");
        let loaded = config_core::io::load(&path);
        let refusal = save_once_base(loaded).expect_err("future file must refuse");
        assert_eq!(refusal, "future");
        // And end-to-end through the real parser: bytes unchanged.
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "schema_version = 99\n"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_once_base_passes_valid_loads_through() {
        let cfg = Config::default();
        assert_eq!(save_once_base(Ok(cfg.clone())), Ok(cfg));
    }

    #[test]
    fn save_failure_tokens_never_echo_content() {
        // Saving into a nonexistent directory fails with kind=io and the
        // token carries only the classification — never the path, never
        // the raw filesystem error text. The config is a valid v2 doc:
        // the failure must come from the filesystem, not a version guard.
        let bad = Path::new("/nonexistent-dir-m0-settings/config.toml");
        let cfg = Config {
            schema_version: config_core::CURRENT_SCHEMA_VERSION,
            ..Config::default()
        };
        let result = config_core::io::save(bad, &cfg);
        assert_eq!(save_token(bad, &result), "SETTINGS_SAVE_ERR kind=io");
    }
}
