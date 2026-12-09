//! Pure settings UI state + reducer (keyboard & mouse, schema-v3 frosted glass).

use config_core::{Config, PanelPosition, ThemePreference};

/// One addressable settings row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Theme,
    Blur,
    Opacity,
    CornerRadius,
    FontSize,
    PanelHeight,
    PanelPosition,
    Hour12,
    Animations,
    Audio,
    Network,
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
    /// `d`/`D` — toggle the protocol-diagnostics page.
    DiagToggle,
}

/// Which page the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Settings,
    Diagnostics,
}

pub fn page_token(page: Page) -> &'static str {
    match page {
        Page::Settings => "closed",
        Page::Diagnostics => "open",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagRow {
    Compositor { family: String },
    Protocol { name: String, tier: &'static str },
    Config { path: String },
    Schema { version: i64 },
    Saved { unsaved: bool },
}

pub const DIAG_PROTOCOL_CAP: usize = 12;

pub fn tier_token(status: wayland_probe::ProtocolStatus) -> &'static str {
    use wayland_probe::ProtocolStatus;
    match status {
        ProtocolStatus::Ok => "ok",
        ProtocolStatus::Outdated => "degraded",
        ProtocolStatus::Missing => "missing",
    }
}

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
    Token(String),
    Save,
    Launch(&'static str),
    Quit,
}

pub const HEIGHT_STEP: u32 = 4;
pub const HEIGHT_UI_MIN: u32 = 24;
pub const HEIGHT_UI_MAX: u32 = 96;

pub const OPACITY_STEP: u8 = 5;
pub const OPACITY_UI_MIN: u8 = 30;
pub const OPACITY_UI_MAX: u8 = 100;

pub const RADIUS_STEP: u32 = 2;
pub const RADIUS_UI_MIN: u32 = 0;
pub const RADIUS_UI_MAX: u32 = 24;

pub const FONT_SIZE_STEP: u8 = 1;
pub const FONT_SIZE_UI_MIN: u8 = config_core::FONT_SIZE_PT_RANGE.0;
pub const FONT_SIZE_UI_MAX: u8 = config_core::FONT_SIZE_PT_RANGE.1;

/// Editable schema-v3 fields exposed by the settings UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edits {
    pub theme: ThemePreference,
    pub blur: bool,
    pub opacity: u8,
    pub corner_radius: u32,
    pub font_size: u8,
    pub panel_height: u32,
    pub panel_position: PanelPosition,
    pub hour12: bool,
    pub animations: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsModel {
    pub focus: usize,
    pub rows: Vec<RowKind>,
    pub edits: Edits,
    pub page: Page,
    pub diag: Vec<DiagRow>,
    pub dirty: bool,
    pub saved_flash: bool,
    pub quit: bool,
}

pub fn default_rows() -> Vec<RowKind> {
    use RowKind as R;
    vec![
        R::Theme,
        R::Blur,
        R::Opacity,
        R::CornerRadius,
        R::FontSize,
        R::PanelHeight,
        R::PanelPosition,
        R::Hour12,
        R::Animations,
        R::Audio,
        R::Network,
        R::Save,
        R::Quit,
    ]
}

#[allow(dead_code)]
pub fn row_name(row: RowKind) -> &'static str {
    match row {
        RowKind::Theme => "theme",
        RowKind::Blur => "blur",
        RowKind::Opacity => "opacity",
        RowKind::CornerRadius => "radius",
        RowKind::FontSize => "font_size",
        RowKind::PanelHeight => "height",
        RowKind::PanelPosition => "position",
        RowKind::Hour12 => "hour12",
        RowKind::Animations => "animations",
        RowKind::Audio => "audio",
        RowKind::Network => "network",
        RowKind::Save => "save",
        RowKind::Quit => "quit",
    }
}

pub fn theme_token(theme: ThemePreference) -> &'static str {
    match theme {
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
        ThemePreference::Auto => "auto",
    }
}

pub fn on_off(value: bool) -> &'static str {
    if value {
        "on"
    } else {
        "off"
    }
}

pub fn cycle_theme(theme: ThemePreference) -> ThemePreference {
    match theme {
        ThemePreference::Light => ThemePreference::Dark,
        ThemePreference::Dark => ThemePreference::Auto,
        ThemePreference::Auto => ThemePreference::Light,
    }
}

pub fn from_config(cfg: &Config) -> SettingsModel {
    let position = match cfg.panel.position {
        PanelPosition::Bottom => PanelPosition::Bottom,
        _ => PanelPosition::Top,
    };
    SettingsModel {
        focus: 0,
        rows: default_rows(),
        edits: Edits {
            theme: cfg.appearance.theme,
            blur: cfg.appearance.blur,
            opacity: cfg.appearance.opacity,
            corner_radius: cfg.appearance.corner_radius_px,
            font_size: cfg.appearance.font_size_pt,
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

pub fn key_action(model: &SettingsModel, key: Key) -> (SettingsModel, Vec<Effect>) {
    let mut next = model.clone();
    let mut effects = Vec::new();
    let len = next.rows.len().max(1);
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
        Key::Left => step_numeric(&mut next, &mut effects, false),
        Key::Right => step_numeric(&mut next, &mut effects, true),
    }
    (next, effects)
}

/// Apply a mouse click on `row_index`. For numeric rows, `right_half` increments
/// and left half decrements; for toggles/actions it activates directly.
pub fn click_row(
    model: &SettingsModel,
    row_index: usize,
    right_half: bool,
) -> (SettingsModel, Vec<Effect>) {
    if model.page != Page::Settings || row_index >= model.rows.len() {
        return (model.clone(), Vec::new());
    }
    let mut next = model.clone();
    next.focus = row_index;
    let mut effects = Vec::new();
    match next.rows[row_index] {
        RowKind::Opacity | RowKind::CornerRadius | RowKind::FontSize | RowKind::PanelHeight => {
            step_numeric(&mut next, &mut effects, right_half);
        }
        _ => activate(&mut next, &mut effects),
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
        RowKind::Blur => {
            next.edits.blur = !next.edits.blur;
            next.dirty = true;
            effects.push(Effect::Token(format!(
                "SETTINGS_EDIT row=blur value={}",
                on_off(next.edits.blur)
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
        RowKind::Audio => {
            effects.push(Effect::Token("SETTINGS_LAUNCH target=pavucontrol".into()));
            effects.push(Effect::Launch("pavucontrol"));
        }
        RowKind::Network => {
            effects.push(Effect::Token(
                "SETTINGS_LAUNCH target=nm-connection-editor".into(),
            ));
            effects.push(Effect::Launch("nm-connection-editor"));
        }
        RowKind::Save => {
            effects.push(Effect::Token("SETTINGS_SAVED".to_string()));
            effects.push(Effect::Save);
            next.saved_flash = true;
            next.dirty = false;
        }
        RowKind::Quit => request_quit(next, effects),
        RowKind::Opacity | RowKind::CornerRadius | RowKind::FontSize | RowKind::PanelHeight => {}
    }
}

fn step_numeric(next: &mut SettingsModel, effects: &mut Vec<Effect>, up: bool) {
    let Some(row) = next.rows.get(next.focus).copied() else {
        return;
    };
    match row {
        RowKind::FontSize => {
            let raw = i32::from(next.edits.font_size)
                + if up {
                    i32::from(FONT_SIZE_STEP)
                } else {
                    -i32::from(FONT_SIZE_STEP)
                };
            let clamped = raw.clamp(i32::from(FONT_SIZE_UI_MIN), i32::from(FONT_SIZE_UI_MAX)) as u8;
            if clamped != next.edits.font_size {
                next.edits.font_size = clamped;
                next.dirty = true;
                effects.push(Effect::Token(format!(
                    "SETTINGS_EDIT row=font_size value={clamped}"
                )));
            }
        }
        RowKind::Opacity => {
            let raw = i32::from(next.edits.opacity)
                + if up {
                    i32::from(OPACITY_STEP)
                } else {
                    -i32::from(OPACITY_STEP)
                };
            let clamped = raw.clamp(i32::from(OPACITY_UI_MIN), i32::from(OPACITY_UI_MAX)) as u8;
            if clamped != next.edits.opacity {
                next.edits.opacity = clamped;
                next.dirty = true;
                effects.push(Effect::Token(format!(
                    "SETTINGS_EDIT row=opacity value={clamped}"
                )));
            }
        }
        RowKind::CornerRadius => {
            let raw = next.edits.corner_radius as i64
                + if up {
                    RADIUS_STEP as i64
                } else {
                    -(RADIUS_STEP as i64)
                };
            let clamped = raw.clamp(RADIUS_UI_MIN as i64, RADIUS_UI_MAX as i64) as u32;
            if clamped != next.edits.corner_radius {
                next.edits.corner_radius = clamped;
                next.dirty = true;
                effects.push(Effect::Token(format!(
                    "SETTINGS_EDIT row=radius value={clamped}"
                )));
            }
        }
        RowKind::PanelHeight => {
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
        _ => {}
    }
}
