//! T5.5 apply loop (ADR 0011), launcher side: minimal and honest.
//!
//! The panel precedent (m0-panel/src/reload.rs) with less to apply: the
//! launcher runs seconds-long sessions, so on a config change it simply
//! re-reads the file and replaces `SessionState.config` — the stored
//! document *is* the apply. The UI is Slint and animation-free (no
//! animate/transition in ui/): the animation flag is carried
//! structurally in the session config with nothing to gate yet, and a
//! Slint theme runtime swap is out of M3 scope. Failures keep the
//! current config with one stable token; the file is never rewritten.

use std::path::PathBuf;
use std::time::Instant;

use config_core::watch::Watcher;
use config_core::{Config, ThemePreference};

/// Resolve the startup config (T5.1): `$M0_CONFIG`, else the XDG
/// location, else none; any failure falls back to
/// [`Config::default`] — never raw file content in the log, never a
/// crash. Mirrors m0-panel's scheme with this binary's prefix.
pub fn load_config() -> Config {
    let Some(path) = config_core::io::default_path() else {
        eprintln!("m0-launcher: CONFIG_FALLBACK kind=missing");
        return Config::default();
    };
    if !path.is_file() {
        eprintln!("m0-launcher: CONFIG_FALLBACK kind=missing");
        return Config::default();
    }
    match config_core::io::load(&path) {
        Ok(cfg) => {
            eprintln!(
                "m0-launcher: CONFIG_LOADED path={} theme={}",
                path.display(),
                theme_token(cfg.appearance.theme)
            );
            cfg
        }
        Err(e) => {
            eprintln!("m0-launcher: CONFIG_FALLBACK kind={}", e.fallback_kind());
            Config::default()
        }
    }
}

/// Log-safe theme token (matches m0-panel's CONFIG_LOADED names).
pub fn theme_token(theme: ThemePreference) -> &'static str {
    match theme {
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
        ThemePreference::Auto => "auto",
    }
}

/// REDUCED_MOTION value: animations on → "off" (motion not reduced).
pub fn motion_token(animations: bool) -> &'static str {
    if animations {
        "off"
    } else {
        "on"
    }
}

/// Pure token decision for one reload (unit-tested): CONFIG_RELOADED
/// plus a REDUCED_MOTION line only when the animation flag flips.
pub fn reload_tokens(prev: &Config, new: &Config) -> Vec<String> {
    let mut tokens = Vec::new();
    if prev.animation.enable_animations != new.animation.enable_animations {
        tokens.push(format!(
            "REDUCED_MOTION={}",
            motion_token(new.animation.enable_animations)
        ));
    }
    tokens.push(format!(
        "CONFIG_RELOADED theme={}",
        theme_token(new.appearance.theme)
    ));
    tokens
}

/// The launcher's config watch (None when no path resolves or the fs
/// refuses inotify — that session simply doesn't live-reload).
pub struct ConfigWatch {
    watcher: Watcher,
    path: PathBuf,
}

/// Watch the resolved default config path, if any.
pub fn watch_startup() -> Option<ConfigWatch> {
    let path = config_core::io::default_path()?;
    let watcher = Watcher::new(&path).ok()?;
    Some(ConfigWatch { watcher, path })
}

/// One tick of the apply loop: coalesced poll → reload → replace the
/// session config. Returns `true` when the config changed so the runner can
/// live-update the Slint frosted-glass theme properties.
pub fn poll_reload(watch: &mut ConfigWatch, session_config: &mut Config) -> bool {
    if !watch.watcher.poll_change(Instant::now()) {
        return false;
    }
    match config_core::io::load(&watch.path) {
        Ok(cfg) => {
            for token in reload_tokens(session_config, &cfg) {
                eprintln!("m0-launcher: {token}");
            }
            *session_config = cfg;
            true
        }
        Err(e) => {
            eprintln!("m0-launcher: CONFIG_RELOAD_ERR kind={}", e.fallback_kind());
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_stable() {
        assert_eq!(theme_token(ThemePreference::Light), "light");
        assert_eq!(motion_token(true), "off");
        assert_eq!(motion_token(false), "on");
    }

    #[test]
    fn reload_tokens_report_theme_and_only_motion_flips() {
        let mut prev = Config::default();
        let same = Config::default();
        assert_eq!(
            reload_tokens(&prev, &same),
            vec!["CONFIG_RELOADED theme=auto".to_string()]
        );
        prev.animation.enable_animations = true;
        let mut off = Config::default();
        off.animation.enable_animations = false;
        off.appearance.theme = ThemePreference::Dark;
        assert_eq!(
            reload_tokens(&prev, &off),
            vec![
                "REDUCED_MOTION=on".to_string(),
                "CONFIG_RELOADED theme=dark".to_string(),
            ]
        );
    }
}
