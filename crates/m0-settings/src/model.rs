//! Pure settings UI state + reducer (T5.4).
//!
//! [`key_action`] is a total function over (`model`, key) → (model,
//! effects): no I/O, no clocks — the Wayland glue feeds it keys and
//! executes the returned [`Effect`]s (log tokens, save, quit). Rows are
//! fixed (theme → height → position → hour12 → animations → save → quit);
//! the focus index addresses them and every token uses [`row_name`]'s
//! stable names.

use config_core::{Config, PanelPosition, ThemePreference};

/// One addressable settings row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Theme,
    PanelHeight,
    PanelPosition,
    Hour12,
    Animations,
    Save,
    Quit,
}

/// Keys the UI understands (translated from keysyms in `input.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Space,
    Tab,
    Escape,
    /// `d`/`D` — toggle the protocol-diagnostics page (T5.5).
    DiagToggle,
}

/// Which page the window shows. The settings page edits schema-v2
/// fields; the diagnostics page (T5.5) is read-only protocol/config
/// introspection reusing wayland-probe's pure classify functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Settings,
    Diagnostics,
}

/// Stable token for the SETTINGS_DIAG page field.
pub fn page_token(page: Page) -> &'static str {
    match page {
        Page::Settings => "closed",
        Page::Diagnostics => "open",
    }
}

/// One row of the diagnostics page (pure data; the view localizes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagRow {
    /// Compositor family heuristic (wayland-probe `compositor_family`).
    Compositor { family: String },
    /// `name tier=ok|degraded|missing`, capped to [`DIAG_PROTOCOL_CAP`].
    Protocol { name: String, tier: &'static str },
    /// Resolved config path (paths are logged elsewhere already; file
    /// *content* never is).
    Config { path: String },
    /// Schema version of the in-session document.
    Schema { version: i64 },
    /// Whether unsaved edits exist.
    Saved { unsaved: bool },
}

/// Maximum protocol rows on the diagnostics page (the window is 420 px
/// tall; 12 rows at 26 px fit between header and footer).
pub const DIAG_PROTOCOL_CAP: usize = 12;

/// wayland-probe status → stable tier token for the diag rows.
pub fn tier_token(status: wayland_probe::ProtocolStatus) -> &'static str {
    use wayland_probe::ProtocolStatus;
    match status {
        ProtocolStatus::Ok => "ok",
        ProtocolStatus::Outdated => "degraded",
        ProtocolStatus::Missing => "missing",
    }
}

/// Build the diagnostics rows (pure; unit-tested): compositor family,
/// up to [`DIAG_PROTOCOL_CAP`] protocol entries in report order
/// (required before recommended before optional), then the config
/// path/schema/save-state rows.
pub fn diag_rows(
    family: &str,
    protocols: &[(String, &'static str)],
    config_path: &str,
    schema_version: i64,
    unsaved: bool,
) -> Vec<DiagRow> {
    let mut rows = vec![DiagRow::Compositor {
        family: family.to_string(),
    }];
    for (name, tier) in protocols.iter().take(DIAG_PROTOCOL_CAP) {
        rows.push(DiagRow::Protocol {
            name: name.clone(),
            tier,
        });
    }
    rows.push(DiagRow::Config {
        path: config_path.to_string(),
    });
    rows.push(DiagRow::Schema {
        version: schema_version,
    });
    rows.push(DiagRow::Saved { unsaved });
    rows
}

/// Side effects the reducer requests; the glue executes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// One log-stable token line (already formatted, no prefix).
    Token(String),
    /// Persist `edits` through config-core (see `apply.rs`).
    Save,
    /// Leave the settings window.
    Quit,
}

/// Height step per Left/Right press, px.
pub const HEIGHT_STEP: u32 = 4;
/// UI clamp range for panel height. The schema allows 8..=256
/// (`config_core::PANEL_HEIGHT_PX_RANGE`); the UI deliberately clamps
/// tighter so arrow keys cannot walk the bar off usability, while a
/// loaded config value outside the UI range still displays (and is
/// preserved verbatim until the user edits the row).
pub const HEIGHT_UI_MIN: u32 = 24;
pub const HEIGHT_UI_MAX: u32 = 96;

/// The editable settings surface (schema-v2 fields the UI exposes).
/// `panel_position` is top/bottom only in the UI: config Left/Right map
/// to Top on load and the toggle switches between the two edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edits {
    pub theme: ThemePreference,
    pub panel_height: u32,
    pub panel_position: PanelPosition,
    pub hour12: bool,
    pub animations: bool,
}

/// Complete UI state; pure data, evolved only by [`key_action`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsModel {
    /// Focused row index into `rows`.
    pub focus: usize,
    pub rows: Vec<RowKind>,
    pub edits: Edits,
    /// Which page is visible (T5.5 diagnostics).
    pub page: Page,
    /// Diagnostics rows snapshot (filled by the glue at startup from
    /// the live registry; pure data afterwards).
    pub diag: Vec<DiagRow>,
    /// Any edit not saved yet (drives the save row's emphasis).
    pub dirty: bool,
    /// Brief "saved" acknowledgement state after Effect::Save.
    pub saved_flash: bool,
    /// Reducer decided to leave; glue turns this into process exit.
    pub quit: bool,
}

/// The fixed row order (row 5 = Save, row 6 = Quit).
pub fn default_rows() -> Vec<RowKind> {
    use RowKind as R;
    vec![
        R::Theme,
        R::PanelHeight,
        R::PanelPosition,
        R::Hour12,
        R::Animations,
        R::Save,
        R::Quit,
    ]
}

/// Log-stable row name for tokens (`SETTINGS_FOCUS row=...` indexes are
/// also stable, but names survive row reordering).
#[allow(dead_code)] // checked by unit tests
pub fn row_name(row: RowKind) -> &'static str {
    match row {
        RowKind::Theme => "theme",
        RowKind::PanelHeight => "height",
        RowKind::PanelPosition => "position",
        RowKind::Hour12 => "hour12",
        RowKind::Animations => "animations",
        RowKind::Save => "save",
        RowKind::Quit => "quit",
    }
}

/// Log-stable theme value token (matches m0-panel's CONFIG_LOADED names).
pub fn theme_token(theme: ThemePreference) -> &'static str {
    match theme {
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
        ThemePreference::Auto => "auto",
    }
}

/// Log-stable on/off token.
pub fn on_off(value: bool) -> &'static str {
    if value {
        "on"
    } else {
        "off"
    }
}

/// Theme cycle order: light → dark → auto → light.
pub fn cycle_theme(theme: ThemePreference) -> ThemePreference {
    match theme {
        ThemePreference::Light => ThemePreference::Dark,
        ThemePreference::Dark => ThemePreference::Auto,
        ThemePreference::Auto => ThemePreference::Light,
    }
}

/// Build the initial model from the loaded config (pure; the caller
/// loaded/validated it). Unsupported positions degrade to Top for the UI.
pub fn from_config(cfg: &Config) -> SettingsModel {
    let position = match cfg.panel.position {
        PanelPosition::Bottom => PanelPosition::Bottom,
        // Top stays Top; Left/Right are not offered by the UI.
        _ => PanelPosition::Top,
    };
    SettingsModel {
        focus: 0,
        rows: default_rows(),
        edits: Edits {
            theme: cfg.appearance.theme,
            panel_height: cfg.panel.height_px,
            panel_position: position,
            hour12: cfg.clock.hour12,
            animations: cfg.animation.enable_animations,
        },
        page: Page::Settings,
        diag: Vec::new(),
        dirty: false,
        saved_flash: false,
        quit: false,
    }
}

/// The reducer: apply one key, return the next model and its effects.
pub fn key_action(model: &SettingsModel, key: Key) -> (SettingsModel, Vec<Effect>) {
    let mut next = model.clone();
    let mut effects = Vec::new();
    let len = next.rows.len().max(1);
    // The diagnostics page is read-only: `d`/`D` leaves it, Esc still
    // quits, everything else is a no-op (no focus to move).
    if next.page == Page::Diagnostics {
        match key {
            Key::DiagToggle => {
                next.page = Page::Settings;
                next.dirty = true;
                effects.push(Effect::Token(format!(
                    "SETTINGS_DIAG page={}",
                    page_token(next.page)
                )));
            }
            Key::Escape => request_quit(&mut next, &mut effects),
            _ => {}
        }
        return (next, effects);
    }
    match key {
        Key::Up => {
            next.focus = (next.focus + len - 1) % len;
            focus_token(&mut effects, next.focus);
        }
        Key::Down | Key::Tab => {
            next.focus = (next.focus + 1) % len;
            focus_token(&mut effects, next.focus);
        }
        Key::DiagToggle => {
            next.page = Page::Diagnostics;
            next.dirty = true;
            effects.push(Effect::Token(format!(
                "SETTINGS_DIAG page={} rows={}",
                page_token(next.page),
                next.diag.len()
            )));
        }
        Key::Escape => request_quit(&mut next, &mut effects),
        Key::Enter | Key::Space => activate(&mut next, &mut effects),
        Key::Left => step_height(&mut next, &mut effects, false),
        Key::Right => step_height(&mut next, &mut effects, true),
    }
    (next, effects)
}

fn focus_token(effects: &mut Vec<Effect>, row: usize) {
    effects.push(Effect::Token(format!("SETTINGS_FOCUS row={row}")));
}

fn request_quit(next: &mut SettingsModel, effects: &mut Vec<Effect>) {
    next.quit = true;
    effects.push(Effect::Token("SETTINGS_QUIT".to_string()));
    effects.push(Effect::Quit);
}

/// Enter/Space on the focused row.
fn activate(next: &mut SettingsModel, effects: &mut Vec<Effect>) {
    let Some(row) = next.rows.get(next.focus).copied() else {
        return;
    };
    match row {
        RowKind::Theme => {
            next.edits.theme = cycle_theme(next.edits.theme);
            next.dirty = true;
            effects.push(Effect::Token(format!(
                "SETTINGS_EDIT row=theme value={}",
                theme_token(next.edits.theme)
            )));
        }
        RowKind::PanelPosition => {
            next.edits.panel_position = match next.edits.panel_position {
                PanelPosition::Bottom => PanelPosition::Top,
                _ => PanelPosition::Bottom,
            };
            next.dirty = true;
            effects.push(Effect::Token(format!(
                "SETTINGS_EDIT row=position value={}",
                if next.edits.panel_position == PanelPosition::Top {
                    "top"
                } else {
                    "bottom"
                }
            )));
        }
        RowKind::Hour12 => {
            next.edits.hour12 = !next.edits.hour12;
            next.dirty = true;
            effects.push(Effect::Token(format!(
                "SETTINGS_EDIT row=hour12 value={}",
                on_off(next.edits.hour12)
            )));
        }
        RowKind::Animations => {
            next.edits.animations = !next.edits.animations;
            next.dirty = true;
            effects.push(Effect::Token(format!(
                "SETTINGS_EDIT row=animations value={}",
                on_off(next.edits.animations)
            )));
        }
        RowKind::Save => {
            effects.push(Effect::Token("SETTINGS_SAVED".to_string()));
            effects.push(Effect::Save);
            next.saved_flash = true;
            next.dirty = false;
        }
        RowKind::Quit => request_quit(next, effects),
        RowKind::PanelHeight => {
            // Height edits are Left/Right only; Enter is a deliberate
            // no-op (documented in --help and the footer hint).
        }
    }
}

/// Left/Right on the height row: ∓/± 4 px clamped to the UI range; a
/// press that changes nothing (already at the clamp) emits no token.
fn step_height(next: &mut SettingsModel, effects: &mut Vec<Effect>, up: bool) {
    let Some(row) = next.rows.get(next.focus).copied() else {
        return;
    };
    if row != RowKind::PanelHeight {
        return;
    }
    let raw = next.edits.panel_height as i64
        + if up {
            HEIGHT_STEP as i64
        } else {
            -(HEIGHT_STEP as i64)
        };
    let clamped = raw.clamp(HEIGHT_UI_MIN as i64, HEIGHT_UI_MAX as i64) as u32;
    if clamped != next.edits.panel_height {
        next.edits.panel_height = clamped;
        next.dirty = true;
        effects.push(Effect::Token(format!(
            "SETTINGS_EDIT row=height value={clamped}"
        )));
    }
}
