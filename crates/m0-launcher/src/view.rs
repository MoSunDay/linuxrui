//! Slint model glue: filtered item models, UI construction, and the
//! property syncs the runner drives. Pure ranking stays in `rank.rs`; this
//! module only maps `AppRow`s to `LauncherItem`s and resets selection
//! state when the query changes.

use crate::index::AppRow;
use crate::rank::{self, FrequencyTable};
use crate::ui_state::{self, SharedUiHub, UiAction};
use crate::{LauncherItem, LauncherPopup};

/// Indices of `rows` matching `query`, in rank order. The empty query is
/// the identity mapping (the index is already name-sorted).
pub fn filter_indices(rows: &[AppRow], query: &str, freq: &FrequencyTable) -> Vec<usize> {
    rank::rank(rows, query, freq)
}

/// Map filtered row indices to the UI model (names only for actions; the
/// exec stays in Rust and is looked up on activation).
pub fn launcher_items(rows: &[AppRow], filtered: &[usize]) -> Vec<LauncherItem> {
    filtered
        .iter()
        .filter_map(|i| rows.get(*i))
        .map(|row| LauncherItem {
            name: row.name.clone().into(),
            comment: row.comment.clone().into(),
            desktop_id: row.desktop_id.clone().into(),
            exec_preview: row.exec.clone().into(),
            action_names: slint::ModelRc::new(slint::VecModel::from(
                row.actions
                    .iter()
                    .map(|a| a.name.clone().into())
                    .collect::<Vec<slint::SharedString>>(),
            )),
        })
        .collect()
}

/// Build the component with the unfiltered model and wire every callback
/// to the shared action hub.
pub fn build_ui(rows: &[AppRow], hub: &SharedUiHub) -> Result<LauncherPopup, String> {
    let ui = LauncherPopup::new().map_err(|e| format!("slint: {e}"))?;
    let identity: Vec<usize> = (0..rows.len()).collect();
    ui.set_items(slint::ModelRc::new(slint::VecModel::from(launcher_items(
        rows, &identity,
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

/// Push a new filtered model and reset selection state; called on every
/// query change (and once at startup).
pub fn apply_query(ui: &LauncherPopup, rows: &[AppRow], filtered: &[usize]) {
    ui.set_items(slint::ModelRc::new(slint::VecModel::from(launcher_items(
        rows, filtered,
    ))));
    ui.set_selected_index(0);
    ui.set_action_index(-1);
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
        let items = launcher_items(&rows, &[1]);
        assert_eq!(items.len(), 1);
        let actions = items[0].action_names.iter().collect::<Vec<_>>();
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].as_str(), "New Window");
        assert_eq!(actions[1].as_str(), "Preferences");
    }

    #[test]
    fn out_of_range_indices_are_dropped_not_panicking() {
        let rows = rows();
        let items = launcher_items(&rows, &[0, 99]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].desktop_id.as_str(), "a");
    }
}
