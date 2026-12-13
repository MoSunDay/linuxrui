//! config-core — headless configuration core (M0/M1 boundary).
//!
//! M0/M1 scope: pure data model over TOML with an integer `schema_version`,
//! pure `load`/`save` functions (same-dir temp file + fsync + atomic rename),
//! and a pure-function version migration framework. Explicit errors for
//! corrupt files, future schema versions and unknown fields.
//!
//! Out of scope (later milestones): config daemon, change notification / file
//! watching, revision re-read under write lock, conflict replay. This crate
//! must stay usable without any UI toolkit or async runtime.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Schema version written and understood by this build.
///
/// v2 (T5.2): adds `[clock]` (`hour12`, `timezone`) and renames
/// `animation.duration_ms` to `animation.max_duration_ms`.
/// v3 (Glass UI): adds frosted-glass appearance fields (`opacity`, `blur`,
/// `corner_radius_px`) under `[appearance]`.
pub const CURRENT_SCHEMA_VERSION: i64 = 3;
/// Oldest schema version this build can migrate from.
pub const MIN_SCHEMA_VERSION: i64 = 1;

/// Bounds used by [`Config::validate`]; documented so settings UI can clamp.
pub const ANIMATION_DURATION_MS_RANGE: (u32, u32) = (0, 2000);
pub const PANEL_HEIGHT_PX_RANGE: (u32, u32) = (8, 256);
pub const PANEL_MODULES_MAX: usize = 32;
/// Translucent glass surface opacity percentage (30%..=100%).
pub const OPACITY_RANGE: (u8, u8) = (30, 100);
/// Rounded corner radius in logical pixels (0..=24).
pub const CORNER_RADIUS_PX_RANGE: (u32, u32) = (0, 24);
/// Default frosted glass opacity (78%).
pub const DEFAULT_OPACITY: u8 = 78;
/// Default rounded corner radius in logical pixels.
pub const DEFAULT_CORNER_RADIUS_PX: u32 = 12;
/// Unified UI font size bounds in points (`8..=20` pt @ 96 logical DPI).
pub const FONT_SIZE_PT_RANGE: (u8, u8) = (8, 20);
/// Default system UI font family (matches system `sans-serif`; CJK falls back via fontconfig).
pub const DEFAULT_FONT_FAMILY: &str = "Noto Sans";
/// Default Chinese (CJK) fallback font family.
pub const DEFAULT_CJK_FONT_FAMILY: &str = "Noto Sans CJK SC DemiLight";
/// Default monospace / terminal font family.
pub const DEFAULT_MONO_FONT_FAMILY: &str = "DejaVu Sans Mono";
/// Default unified UI font size in points (`12pt` = `16px` logical @ 96 DPI, matching `terminator-rust`).
pub const DEFAULT_FONT_SIZE_PT: u8 = 12;

/// Errors for loading, validating and saving configuration.
/// Every variant is diagnosable without logging raw user content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// Filesystem failure (read/write/rename/fsync) with path context.
    Io { path: String, source: String },
    /// TOML syntax is corrupt.
    Parse { detail: String },
    /// Top-level integer `schema_version` key is absent.
    MissingSchemaVersion,
    /// `schema_version` is present but not a non-negative integer.
    InvalidSchemaVersion { value: String },
    /// File was written by a newer build; it must never be migrated down or
    /// overwritten by this process (read-only protection).
    FutureVersion { found: i64, supported: i64 },
    /// Version below [`MIN_SCHEMA_VERSION`] (e.g. 0 or negative).
    UnknownVersion { found: i64 },
    /// Structurally valid TOML but contains keys outside the schema.
    UnknownField { detail: String },
    /// Semantically invalid values (out-of-range numbers, empty strings).
    Invalid { detail: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Io { path, source } => {
                write!(f, "config io error at {path}: {source}")
            }
            ConfigError::Parse { detail } => write!(f, "config parse error: {detail}"),
            ConfigError::MissingSchemaVersion => {
                write!(f, "config missing required integer key `schema_version`")
            }
            ConfigError::InvalidSchemaVersion { value } => {
                write!(
                    f,
                    "config `schema_version` must be an integer, got {value:?}"
                )
            }
            ConfigError::FutureVersion { found, supported } => write!(
                f,
                "config schema_version {found} is newer than supported {supported}; \
                 file is treated read-only, upgrade the application instead of downgrading it"
            ),
            ConfigError::UnknownVersion { found } => write!(
                f,
                "config schema_version {found} is below the minimum {MIN_SCHEMA_VERSION}"
            ),
            ConfigError::UnknownField { detail } => write!(f, "config unknown field: {detail}"),
            ConfigError::Invalid { detail } => write!(f, "config invalid value: {detail}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl ConfigError {
    /// Stable diagnostics kind for the shell apps' `CONFIG_FALLBACK`
    /// tokens (T5.1). Apps log this tag instead of the error detail so
    /// fallback lines stay greppable and never echo raw file content.
    pub fn fallback_kind(&self) -> &'static str {
        match self {
            ConfigError::Io { .. } => "io",
            ConfigError::Parse { .. }
            | ConfigError::MissingSchemaVersion
            | ConfigError::InvalidSchemaVersion { .. } => "parse",
            ConfigError::FutureVersion { .. } => "future",
            ConfigError::UnknownVersion { .. } => "unknown",
            ConfigError::UnknownField { .. } => "unknown_field",
            ConfigError::Invalid { .. } => "invalid",
        }
    }
}

/// Root configuration document. Sections cover launcher / panel /
/// notification / settings surfaces minimally but usefully.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub schema_version: i64,
    #[serde(default)]
    pub appearance: AppearanceConfig,
    #[serde(default)]
    pub animation: AnimationConfig,
    #[serde(default)]
    pub clock: ClockConfig,
    #[serde(default)]
    pub panel: PanelConfig,
    #[serde(default)]
    pub launcher: LauncherConfig,
    #[serde(default)]
    pub notification: NotificationConfig,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: ThemePreference::Auto,
            icon_theme: "hicolor".to_string(),
            opacity: DEFAULT_OPACITY,
            blur: true,
            corner_radius_px: DEFAULT_CORNER_RADIUS_PX,
            font_family: DEFAULT_FONT_FAMILY.to_string(),
            font_cjk_family: DEFAULT_CJK_FONT_FAMILY.to_string(),
            font_mono_family: DEFAULT_MONO_FONT_FAMILY.to_string(),
            font_size_pt: DEFAULT_FONT_SIZE_PT,
        }
    }
}

/// Look-and-feel shared by launcher, panel, notifications and settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AppearanceConfig {
    /// Light/dark preference; `auto` defers to the portal/compositor.
    pub theme: ThemePreference,
    /// Icon theme name; empty means the default `hicolor`.
    pub icon_theme: String,
    /// Surface opacity percentage (`30..=100`); `78` by default for frosted glass.
    pub opacity: u8,
    /// Enable frosted-glass backdrop blur and specular glass borders.
    pub blur: bool,
    /// Surface/popup rounded corner radius in logical pixels (`0..=24`).
    pub corner_radius_px: u32,
    /// Unified UI font family shared across m0-shell, GTK, Qt, Wayfire, fcitx5.
    pub font_family: String,
    /// Chinese / CJK fallback font family paired with `font_family`.
    pub font_cjk_family: String,
    /// Monospace / terminal font family synced to `foot`, GTK/X11, and fontconfig.
    pub font_mono_family: String,
    /// Unified UI font size in points (`8..=20` @ 96 logical DPI).
    pub font_size_pt: u8,
}

/// Motion settings; reduced-footprint devices may disable all animation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationConfig {
    pub enable_animations: bool,
    /// Upper bound for one animation, in milliseconds.
    /// Renamed from v1 `duration_ms` in schema v2 (T5.2); the v1->v2
    /// migration rewrites old files, so there is no serde alias.
    pub max_duration_ms: u32,
}

impl Default for AnimationConfig {
    fn default() -> Self {
        Self {
            enable_animations: true,
            max_duration_ms: 150,
        }
    }
}

/// Clock rendering (schema v2, T5.2). The panel reads `hour12` for its
/// right-hand clock; `timezone` names an IANA zone but the M3 shell only
/// renders system local time (see the panel's CLOCK_TZ_UTC_ONLY token).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ClockConfig {
    /// 12-hour ("9:41 PM") vs 24-hour display; default 24h.
    pub hour12: bool,
    /// IANA zone name; empty (default) means system local time.
    pub timezone: String,
}

/// Panel geometry and module order (rendered left-to-right / top-to-bottom).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelConfig {
    pub position: PanelPosition,
    pub height_px: u32,
    pub modules: Vec<String>,
}

impl Default for PanelConfig {
    fn default() -> Self {
        // T5.1: schema defaults track the shipped panel reality — a top
        // bar 42 px tall is what every M2 harness assumes (and what
        // main.rs drew hardcoded before config wiring existed).
        Self {
            position: PanelPosition::Top,
            height_px: 42,
            modules: vec!["clock".into()],
        }
    }
}

/// Launcher behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LauncherConfig {
    /// Search history switch: when false nothing about queries is persisted.
    pub remember_search_history: bool,
}

/// Notification behaviour and privacy surface.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct NotificationConfig {
    /// Do-Not-Disturb: when true, toast popups are suppressed while incoming
    /// notifications continue to accumulate in Notification Center history.
    pub dnd: bool,
    /// Privacy: when false notification bodies are never stored or relayed to
    /// the popup; only the summary is displayed.
    pub privacy: NotificationPrivacy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotificationPrivacy {
    /// Whether popup surfaces may render notification bodies at all.
    pub show_body: bool,
}

impl Default for NotificationPrivacy {
    fn default() -> Self {
        Self { show_body: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Light,
    Dark,
    #[default]
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelPosition {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

/// Pure semantic validation on top of serde's structural checks.
pub fn validate(cfg: &Config) -> Result<(), ConfigError> {
    let (lo, hi) = ANIMATION_DURATION_MS_RANGE;
    if cfg.animation.max_duration_ms < lo || cfg.animation.max_duration_ms > hi {
        return Err(ConfigError::Invalid {
            detail: format!(
                "animation.max_duration_ms {} outside {}..={hi}",
                cfg.animation.max_duration_ms, lo
            ),
        });
    }
    let (plo, phi) = PANEL_HEIGHT_PX_RANGE;
    if cfg.panel.height_px < plo || cfg.panel.height_px > phi {
        return Err(ConfigError::Invalid {
            detail: format!(
                "panel.height_px {} outside {}..={}",
                cfg.panel.height_px, plo, phi
            ),
        });
    }
    if cfg.panel.modules.len() > PANEL_MODULES_MAX {
        return Err(ConfigError::Invalid {
            detail: format!(
                "panel.modules count {} exceeds {PANEL_MODULES_MAX}",
                cfg.panel.modules.len()
            ),
        });
    }
    if cfg.appearance.icon_theme.is_empty() {
        return Err(ConfigError::Invalid {
            detail: "appearance.icon_theme must not be empty".into(),
        });
    }
    let (olo, ohi) = OPACITY_RANGE;
    if cfg.appearance.opacity < olo || cfg.appearance.opacity > ohi {
        return Err(ConfigError::Invalid {
            detail: format!(
                "appearance.opacity {} outside {}..={}",
                cfg.appearance.opacity, olo, ohi
            ),
        });
    }
    let (rlo, rhi) = CORNER_RADIUS_PX_RANGE;
    if cfg.appearance.corner_radius_px < rlo || cfg.appearance.corner_radius_px > rhi {
        return Err(ConfigError::Invalid {
            detail: format!(
                "appearance.corner_radius_px {} outside {}..={}",
                cfg.appearance.corner_radius_px, rlo, rhi
            ),
        });
    }
    for (field, raw) in [
        (
            "appearance.font_family",
            cfg.appearance.font_family.as_str(),
        ),
        (
            "appearance.font_cjk_family",
            cfg.appearance.font_cjk_family.as_str(),
        ),
        (
            "appearance.font_mono_family",
            cfg.appearance.font_mono_family.as_str(),
        ),
    ] {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
            return Err(ConfigError::Invalid {
                detail: format!("{field} must be non-empty without control characters"),
            });
        }
    }
    let (flo, fhi) = FONT_SIZE_PT_RANGE;
    if cfg.appearance.font_size_pt < flo || cfg.appearance.font_size_pt > fhi {
        return Err(ConfigError::Invalid {
            detail: format!(
                "appearance.font_size_pt {} outside {}..={}",
                cfg.appearance.font_size_pt, flo, fhi
            ),
        });
    }
    if cfg.panel.modules.iter().any(|m| m.trim().is_empty()) {
        return Err(ConfigError::Invalid {
            detail: "panel.modules must not contain empty names".into(),
        });
    }
    Ok(())
}

/// Classify a serde/toml message into an explicit error kind. Messages are
/// prefixed with TOML position information, so match on substrings.
pub(crate) fn classify_message(detail: String) -> ConfigError {
    if detail.contains("unknown field") {
        ConfigError::UnknownField { detail }
    } else {
        ConfigError::Parse { detail }
    }
}

pub mod io;
pub mod migrate;
pub mod watch;

#[cfg(test)]
mod tests;
