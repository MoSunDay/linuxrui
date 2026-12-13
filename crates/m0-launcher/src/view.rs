//! Slint model glue: filtered item models, icon decoding, runtime frosted-glass
//! theming, UI construction, and property syncs driven by the runner.

use config_core::AppearanceConfig;
use glass_ui::fonts::FontScale;
use glass_ui::icons::IconCache;
use glass_ui::palette::{GlassPalette, Rgba};

use crate::index::AppRow;
use crate::rank::{self, FrequencyTable};
use crate::ui_state::{self, SharedUiHub, UiAction};
use crate::{LauncherItem, LauncherPopup};

const ICON_PX: u32 = 48;

/// Indices of `rows` matching `query`, in rank order.
pub fn filter_indices(rows: &[AppRow], query: &str, freq: &FrequencyTable) -> Vec<usize> {
    rank::rank(rows, query, freq)
}

fn to_slint_color(c: Rgba) -> slint::Color {
    slint::Color::from_argb_u8(c.a, c.r, c.g, c.b)
}

fn prefer_zh() -> bool {
    if let Ok(val) = std::env::var("M0_LANG") {
        let v = val.trim().to_ascii_lowercase();
        if !v.is_empty() {
            return v.starts_with("zh");
        }
    }
    if let Ok(val) = std::env::var("LANGUAGE") {
        for part in val.split(':') {
            let v = part.trim().to_ascii_lowercase();
            if v.is_empty() || v == "c" || v == "posix" || v.starts_with("c.") {
                continue;
            }
            return v.starts_with("zh");
        }
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key) {
            let v = val.trim().to_ascii_lowercase();
            if v.is_empty() || v == "c" || v == "posix" || v.starts_with("c.") {
                continue;
            }
            return v.starts_with("zh");
        }
    }
    false
}

/// Apply runtime frosted-glass theme (light/dark, opacity, blur, corner radius,
/// unified font family/size, and locale strings) to Slint.
pub fn apply_glass_theme(ui: &LauncherPopup, cfg: &AppearanceConfig) {
    let pal = GlassPalette::from_appearance(cfg);
    let font = FontScale::from_pt(cfg.font_size_pt);
    ui.set_font_family(cfg.font_family.clone().into());
    ui.set_font_body(font.body_px as f32);
    ui.set_font_small(font.small_px as f32);
    ui.set_font_title(font.title_px as f32);
    if prefer_zh() {
        ui.set_search_placeholder("搜索应用程序...".into());
        ui.set_empty_text("没有匹配的应用".into());
        ui.set_apps_suffix(" 项".into());
        ui.set_footer_hint(
            "输入搜索  ·  ↑/↓ 选择  ·  点击/回车启动  ·  → 动作  ·  Esc 关闭".into(),
        );
    }
    ui.set_glass_bg(to_slint_color(pal.surface));
    ui.set_glass_elevated(to_slint_color(pal.surface_elevated));
    ui.set_glass_border(to_slint_color(pal.border));
    ui.set_glass_highlight(to_slint_color(pal.highlight));
    ui.set_pill_bg(to_slint_color(pal.pill_bg));
    ui.set_pill_hover(to_slint_color(pal.pill_hover));
    ui.set_accent_color(to_slint_color(pal.accent));
    ui.set_accent_soft(to_slint_color(pal.accent_soft));
    ui.set_text_primary(to_slint_color(pal.text));
    ui.set_text_muted(to_slint_color(pal.text_muted));
    ui.set_text_on_accent(to_slint_color(pal.text_on_accent));
    ui.set_corner_radius(cfg.corner_radius_px as f32);
}

fn decode_slint_icon(cache: &mut IconCache, icon_name: Option<&str>) -> (slint::Image, bool) {
    let Some(name) = icon_name.filter(|s| !s.trim().is_empty()) else {
        return (slint::Image::default(), false);
    };
    let Some(decoded) = cache.get(name, ICON_PX) else {
        return (slint::Image::default(), false);
    };
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &decoded.rgba,
        decoded.width,
        decoded.height,
    );
    (slint::Image::from_rgba8(buf), true)
}

/// Maximum rendered rows per query so startup/typing never decodes 80+ icons upfront.
const MAX_RENDERED_ROWS: usize = 24;

/// Map filtered row indices to the UI model with cached freedesktop icons.
pub fn launcher_items(
    rows: &[AppRow],
    filtered: &[usize],
    icons: &mut IconCache,
) -> Vec<LauncherItem> {
    filtered
        .iter()
        .take(MAX_RENDERED_ROWS)
        .filter_map(|i| rows.get(*i))
        .map(|row| {
            let (icon, has_icon) = decode_slint_icon(icons, row.icon.as_deref());
            LauncherItem {
                name: row.name.clone().into(),
                comment: row.comment.clone().into(),
                desktop_id: row.desktop_id.clone().into(),
                exec_preview: row.exec.clone().into(),
                icon,
                has_icon,
                action_names: slint::ModelRc::new(slint::VecModel::from(
                    row.actions
                        .iter()
                        .map(|a| a.name.clone().into())
                        .collect::<Vec<slint::SharedString>>(),
                )),
            }
        })
        .collect()
}

/// Build the component with the unfiltered model, glass theme, icons, and callbacks.
pub fn build_ui(
    rows: &[AppRow],
    hub: &SharedUiHub,
    appearance: &AppearanceConfig,
    icons: &mut IconCache,
) -> Result<LauncherPopup, String> {
    let ui = LauncherPopup::new().map_err(|e| format!("slint: {e}"))?;
    apply_glass_theme(&ui, appearance);
    let identity: Vec<usize> = (0..rows.len()).collect();
    ui.set_items(slint::ModelRc::new(slint::VecModel::from(launcher_items(
        rows, &identity, icons,
    ))));
    ui.set_selected_index(0);

    let hub_activate = hub.clone();
    ui.on_activate(move |index| ui_state::post(&hub_activate, UiAction::Activate(index)));
    let hub_action = hub.clone();
    ui.on_activate_action(move |row, action| {
        ui_state::post(&hub_action, UiAction::ActivateAction { row, action });
    });
    let hub_dismiss = hub.clone();
    ui.on_dismiss(move || ui_state::post(&hub_dismiss, UiAction::Dismiss));
    let hub_query = hub.clone();
    ui.on_query_changed(move |text| {
        ui_state::post(&hub_query, UiAction::QueryChanged(text.to_string()));
    });
    Ok(ui)
}

/// Push a new filtered model and reset selection state.
pub fn apply_query(ui: &LauncherPopup, rows: &[AppRow], filtered: &[usize], icons: &mut IconCache) {
    ui.set_items(slint::ModelRc::new(slint::VecModel::from(launcher_items(
        rows, filtered, icons,
    ))));
    ui.set_selected_index(0);
    ui.set_action_index(-1);
    ui.set_hovered_index(-1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    fn row(id: &str, name: &str) -> AppRow {
        AppRow {
            desktop_id: id.to_string(),
            name: name.to_string(),
            comment: String::new(),
            generic_name: String::new(),
            keywords: Vec::new(),
            exec: String::new(),
            icon: None,
            terminal: false,
            d_bus_activatable: false,
            actions: Vec::new(),
        }
    }

    fn rows() -> Vec<AppRow> {
        vec![
            row("a", "Alacritty"),
            row("m", "M3Marker"),
            row("t", "Terminal"),
        ]
    }

    #[test]
    fn empty_query_is_identity() {
        let rows = rows();
        let filtered = filter_indices(&rows, "", &FrequencyTable::new());
        assert_eq!(filtered, vec![0, 1, 2]);
    }

    #[test]
    fn prefix_query_filters_and_orders() {
        let rows = rows();
        let filtered = filter_indices(&rows, "m3", &FrequencyTable::new());
        assert_eq!(filtered, vec![1]);
    }

    #[test]
    fn launcher_items_carry_action_names_in_order() {
        let mut rows = rows();
        rows[1].actions = vec![
            crate::index::RowAction {
                id: "new".into(),
                name: "New Window".into(),
                exec: "x".into(),
            },
            crate::index::RowAction {
                id: "pref".into(),
                name: "Preferences".into(),
                exec: "y".into(),
            },
        ];
        let mut icons = IconCache::new("hicolor");
        let items = launcher_items(&rows, &[1], &mut icons);
        assert_eq!(items.len(), 1);
        let actions = items[0].action_names.iter().collect::<Vec<_>>();
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].as_str(), "New Window");
        assert_eq!(actions[1].as_str(), "Preferences");
    }

    #[test]
    fn out_of_range_indices_are_dropped_not_panicking() {
        let rows = rows();
        let mut icons = IconCache::new("hicolor");
        let items = launcher_items(&rows, &[0, 99], &mut icons);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].desktop_id.as_str(), "a");
    }

    #[test]
    fn slint_search_input_accepts_typed_query_when_activated() {
        use slint::ComponentHandle;
        let window = crate::platform::new_window();
        let _ = crate::platform::install(window.clone());
        let rows = rows();
        let hub = ui_state::shared();
        let mut icons = IconCache::new("hicolor");
        let ui = build_ui(&rows, &hub, &AppearanceConfig::default(), &mut icons).unwrap();
        ui.set_apps_suffix(" 项".into());
        let twenty_four: Vec<AppRow> = (0..24)
            .map(|i| row(&format!("app-{i}"), &format!("Application {i}")))
            .collect();
        let all_idx: Vec<usize> = (0..twenty_four.len()).collect();
        apply_query(&ui, &twenty_four, &all_idx, &mut icons);
        window.set_size(slint::WindowSize::Physical(slint::PhysicalSize::new(
            580, 490,
        )));
        ui.show().unwrap();
        let mut frame = vec![crate::pixels::ArgbPixel::TRANSPARENT; 580 * 490];
        let drew = window.draw_if_needed(|renderer| {
            renderer.render(&mut frame, 580);
        });
        assert!(drew, "launcher must render initial frame");
        // Search bar sits at y = 14..62 (height 48px inside 14px card padding).
        // Sample inside the right-hand count badge (x = 540, safely inside the
        // pill regardless of locale/font width) and verify vertical centering.
        let bg_sample = frame[18 * 580 + 400].0;
        let badge_ys: Vec<usize> = (16..60)
            .filter(|&y| frame[y * 580 + 540].0 != bg_sample)
            .collect();
        assert!(
            !badge_ys.is_empty(),
            "match count badge pixels expected at right side of search bar"
        );
        let top_gap = badge_ys[0] - 14;
        let bottom_gap = 61 - *badge_ys.last().unwrap();
        assert!(
            top_gap >= 8 && top_gap.abs_diff(bottom_gap) <= 2,
            "match count badge must be vertically centered (top_gap={top_gap}, bottom_gap={bottom_gap})"
        );

        let orig_idx: Vec<usize> = (0..rows.len()).collect();
        apply_query(&ui, &rows, &orig_idx, &mut icons);
        window.dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        ui.invoke_focus_search();
        for ch in "ter".chars() {
            let s = slint::SharedString::from(ch);
            window.dispatch_event(slint::platform::WindowEvent::KeyPressed { text: s.clone() });
            window.dispatch_event(slint::platform::WindowEvent::KeyReleased { text: s });
        }
        assert_eq!(ui.get_query_text().as_str(), "ter");
        let actions = ui_state::drain(&hub);
        assert_eq!(actions, vec![UiAction::QueryChanged("ter".into())]);
        let filtered = filter_indices(&rows, "ter", &FrequencyTable::new());
        apply_query(&ui, &rows, &filtered, &mut icons);
        assert_eq!(ui.get_items().row_count(), 1);
        assert_eq!(
            ui.get_items().row_data(0).unwrap().name.as_str(),
            "Terminal"
        );
    }
}
