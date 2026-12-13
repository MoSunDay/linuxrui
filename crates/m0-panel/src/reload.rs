//! T5.5 apply loop (ADR 0011): startup config load + live self-reload.
//!
//! No daemon and no new dbus face: the panel owns an inotify watcher over
//! the config file (`config_core::watch`) polled from the 50 ms tick.
//! Successful reloads apply **live** — palette swap, clock hour12 and
//! layer geometry (height/anchor/exclusive zone via layer requests; the
//! existing configure path reallocates buffers). A failed reload keeps
//! the current config and logs one stable token; the file is never
//! rewritten and nothing here can crash the bar.

use std::os::unix::io::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::time::Instant;

use config_core::watch::Watcher;
use config_core::{Config, ConfigError, PanelPosition, ThemePreference, CURRENT_SCHEMA_VERSION};
use smithay_client_toolkit::shell::wlr_layer::Anchor;

use crate::state::PanelState;
use crate::theme::{self, Palette};
use glass_ui::fonts::FontScale;
use glass_ui::palette::GlassPalette;

/// Everything the render/geometry paths derive from the config. Owned by
/// the main loop; [`apply_reload`] mutates it in place.
pub struct PanelRuntime {
    pub palette: Palette,
    pub glass: GlassPalette,
    pub corner_radius: u32,
    pub font_family: String,
    pub font_cjk_family: String,
    pub font_scale: FontScale,
    pub timezone: String,
    pub icon_theme: String,
    pub hour12: bool,
    pub bar_height: u32,
    pub anchor: Anchor,
    /// Menus drop below a top bar, hang above a bottom bar.
    pub popup_above: bool,
    /// `animation.enable_animations` (drives the REDUCED_MOTION tokens).
    pub animations: bool,
    /// Persisted Do-Not-Disturb preference (`notification.dnd`).
    pub dnd: bool,
}

/// Resolve the startup config (T5.1): `$M0_CONFIG`, else the XDG
/// location, else none. Exactly one `CONFIG_*` line is logged; any
/// failure degrades to [`Config::default`] so the panel always draws;
/// the bool says whether a real file produced the config (its validated
/// `panel.height_px` then wins over the built-in fallback).
pub fn load_config() -> (Config, bool) {
    let Some(path) = config_core::io::default_path() else {
        eprintln!("m0-panel: CONFIG_FALLBACK kind=missing");
        return (Config::default(), false);
    };
    if !path.is_file() {
        eprintln!("m0-panel: CONFIG_FALLBACK kind=missing");
        return (Config::default(), false);
    }
    match config_core::io::load(&path) {
        Ok(cfg) => {
            eprintln!(
                "m0-panel: CONFIG_LOADED path={} theme={}",
                path.display(),
                theme_name(cfg.appearance.theme)
            );
            (cfg, true)
        }
        Err(e) => {
            // fallback_kind is a stable tag; the error detail itself
            // never reaches the log (it may quote raw file content).
            eprintln!("m0-panel: CONFIG_FALLBACK kind={}", e.fallback_kind());
            (Config::default(), false)
        }
    }
}

/// Vertical layer-shell anchor; Left/Right are not bars this milestone
/// (the callers log the fallback token).
pub fn panel_anchor(position: PanelPosition) -> Anchor {
    match position {
        PanelPosition::Top => Anchor::TOP,
        PanelPosition::Bottom => Anchor::BOTTOM,
        PanelPosition::Left | PanelPosition::Right => Anchor::TOP,
    }
}

/// Log-safe theme name for the CONFIG_LOADED/RELOADED tokens.
pub fn theme_name(theme: ThemePreference) -> &'static str {
    match theme {
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
        ThemePreference::Auto => "auto",
    }
}

impl PanelRuntime {
    /// Derive the runtime from the startup config. Returns the extra
    /// startup tokens (degrades + REDUCED_MOTION); CONFIG_LOADED/
    /// CONFIG_FALLBACK was already logged by [`load_config`].
    pub fn new(cfg: Config, from_file: bool, fallback_height: u32) -> (Self, Vec<String>) {
        let mut tokens = Vec::new();
        if matches!(
            cfg.panel.position,
            PanelPosition::Left | PanelPosition::Right
        ) {
            // Vertical-only edges are not a bar: degrade to Top.
            tokens.push("CONFIG_FALLBACK kind=unsupported_position".to_string());
        }
        if !cfg.clock.timezone.is_empty() && cfg.clock.timezone != "UTC" {
            // M3 renders system local time only (no tz database dep).
            tokens.push("CLOCK_TZ_UTC_ONLY".to_string());
        }
        let animations = cfg.animation.enable_animations;
        tokens.push(format!(
            "REDUCED_MOTION={}",
            if animations { "off" } else { "on" }
        ));
        (
            Self {
                palette: theme::from_preference(cfg.appearance.theme),
                glass: theme::glass_from_config(&cfg.appearance),
                corner_radius: cfg.appearance.corner_radius_px,
                font_family: cfg.appearance.font_family.clone(),
                font_cjk_family: cfg.appearance.font_cjk_family.clone(),
                font_scale: FontScale::from_pt(cfg.appearance.font_size_pt),
                timezone: cfg.clock.timezone.clone(),
                icon_theme: cfg.appearance.icon_theme.clone(),
                hour12: cfg.clock.hour12,
                bar_height: if from_file {
                    cfg.panel.height_px
                } else {
                    fallback_height
                },
                anchor: panel_anchor(cfg.panel.position),
                popup_above: matches!(cfg.panel.position, PanelPosition::Bottom),
                animations,
                dnd: cfg.notification.dnd,
            },
            tokens,
        )
    }
}

/// Pure apply of a reloaded config onto the runtime; returns log tokens
/// (the glue prints them with the `m0-panel:` prefix). Only validated
/// configs get this far — callers keep the old runtime on any Err.
pub fn apply_reload(current: &mut PanelRuntime, new: Config) -> Vec<String> {
    let mut tokens = Vec::new();
    if matches!(
        new.panel.position,
        PanelPosition::Left | PanelPosition::Right
    ) {
        tokens.push("CONFIG_FALLBACK kind=unsupported_position".to_string());
    }
    if !new.clock.timezone.is_empty() && new.clock.timezone != "UTC" {
        tokens.push("CLOCK_TZ_UTC_ONLY".to_string());
    }
    let animations = new.animation.enable_animations;
    if animations != current.animations {
        tokens.push(format!(
            "REDUCED_MOTION={}",
            if animations { "off" } else { "on" }
        ));
    }
    tokens.push(format!(
        "CONFIG_RELOADED theme={} hour12={}",
        theme_name(new.appearance.theme),
        if new.clock.hour12 { 1 } else { 0 }
    ));
    current.palette = theme::from_preference(new.appearance.theme);
    current.glass = theme::glass_from_config(&new.appearance);
    current.corner_radius = new.appearance.corner_radius_px;
    current.font_family = new.appearance.font_family;
    current.font_cjk_family = new.appearance.font_cjk_family;
    current.font_scale = FontScale::from_pt(new.appearance.font_size_pt);
    current.timezone = new.clock.timezone;
    current.icon_theme = new.appearance.icon_theme;
    current.hour12 = new.clock.hour12;
    // A reload always comes from a real, validated file.
    current.bar_height = new.panel.height_px;
    current.anchor = panel_anchor(new.panel.position);
    current.popup_above = matches!(new.panel.position, PanelPosition::Bottom);
    current.animations = animations;
    current.dnd = new.notification.dnd;
    tokens
}

/// Pure helper: overlay a Do-Not-Disturb preference onto a base config,
/// stamping `schema_version` to [`CURRENT_SCHEMA_VERSION`].
pub fn apply_dnd_to_config(base: &Config, dnd: bool) -> Config {
    let mut next = base.clone();
    next.schema_version = CURRENT_SCHEMA_VERSION;
    next.notification.dnd = dnd;
    next
}

/// Atomically persist `notification.dnd` to `path`, preserving all other
/// sections on disk. Refuses to clobber corrupt or future-schema files.
pub fn persist_dnd_at(path: &Path, dnd: bool) -> Result<(), ConfigError> {
    let base = if path.is_file() {
        config_core::io::load(path)?
    } else {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| ConfigError::Io {
                path: parent.display().to_string(),
                source: e.to_string(),
            })?;
        }
        Config::default()
    };
    let next = apply_dnd_to_config(&base, dnd);
    config_core::io::save(path, &next)
}

/// Persist Do-Not-Disturb to the resolved default config path, logging one
/// stable token without ever quoting raw file content.
pub fn persist_dnd(dnd: bool) {
    let Some(path) = config_core::io::default_path() else {
        eprintln!("m0-panel: DND_SAVE_ERR kind=no-path");
        return;
    };
    match persist_dnd_at(&path, dnd) {
        Ok(()) => eprintln!("m0-panel: DND_SAVED dnd={}", if dnd { 1 } else { 0 }),
        Err(e) => eprintln!("m0-panel: DND_SAVE_ERR kind={}", e.fallback_kind()),
    }
}

/// Live geometry: layer requests now; the compositor's configure (the
/// existing `apply_pending` path) reallocates the buffers.
pub fn apply_geometry(panel: &mut PanelState, runtime: &PanelRuntime) {
    panel
        .layer
        .set_anchor(runtime.anchor | Anchor::LEFT | Anchor::RIGHT);
    panel.layer.set_exclusive_zone(runtime.bar_height as i32);
    panel.layer.set_size(0, runtime.bar_height);
    panel.surface.commit();
}

/// The panel's config watch (None when no path resolves or the fs
/// refuses inotify — then this session simply doesn't live-reload).
pub struct ConfigWatch {
    watcher: Watcher,
    path: PathBuf,
}

impl AsFd for ConfigWatch {
    /// The inotify descriptor: the panel event loop polls it directly
    /// (T6.5 idle fix — no 50 ms tick on the apply loop either).
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.watcher.as_fd()
    }
}
/// Watch the resolved default config path, if any (see struct doc).
pub fn watch_startup() -> Option<ConfigWatch> {
    let path = config_core::io::default_path()?;
    let watcher = Watcher::new(&path).ok()?;
    Some(ConfigWatch { watcher, path })
}

/// One tick of the apply loop: poll (coalesced), reload, apply. Never
/// crashes and never writes the file; a bad file keeps the current
/// runtime with one `CONFIG_RELOAD_ERR kind=…` token.
pub fn poll_and_apply(watch: &mut ConfigWatch, runtime: &mut PanelRuntime, panel: &mut PanelState) {
    if !watch.watcher.poll_change(Instant::now()) {
        return;
    }
    match config_core::io::load(&watch.path) {
        Ok(cfg) => {
            let (h, a) = (runtime.bar_height, runtime.anchor);
            for token in apply_reload(runtime, cfg) {
                eprintln!("m0-panel: {token}");
            }
            if runtime.bar_height != h || runtime.anchor != a {
                apply_geometry(panel, runtime);
            }
            // Theme/clock changes must repaint even mid-second.
            panel.dirty = true;
        }
        Err(e) => eprintln!("m0-panel: CONFIG_RELOAD_ERR kind={}", e.fallback_kind()),
    }
}

#[cfg(test)]
#[path = "reload_tests.rs"]
mod reload_tests;
