//! Pure tray-menu state machine (T4.4, plan §4 tray row: minimal
//! `com.canonical.dbusmenu` client subset). The bus glue lives in
//! `dbusmenu.rs`, the popup surface in `popup.rs`; this module owns the
//! open/close/hover/click decisions so they stay unit-testable without
//! a session bus.

/// One DBusMenu row the popup renders (subset: id, label, enabled).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
}

/// Popup geometry shared by render, popup and hit testing.
pub const MENU_ROW_H: u32 = 30;
pub const MENU_PAD_V: u32 = 8;
pub const MENU_PAD_H: u32 = 12;
#[allow(
    dead_code,
    reason = "legacy bitmap layout constant kept for unit tests"
)]
pub const MENU_MIN_W: u32 = 120;
/// Inner text scale matches the bar glyphs (5x7 font, 3x).
pub const MENU_SCALE: u32 = 3;

/// Which SNI item a menu belongs to: (bus_name, menu object path).
pub type MenuAnchor = (String, String);

/// Popup state. `generation` pairs an open request with its bus reply so
/// a stale fetch cannot overwrite a newer menu.
#[derive(Debug, Default)]
pub struct MenuModel {
    open: bool,
    anchor: Option<MenuAnchor>,
    items: Vec<MenuItem>,
    hover: Option<usize>,
    generation: u64,
}

impl MenuModel {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    pub fn anchor(&self) -> Option<&MenuAnchor> {
        self.anchor.as_ref()
    }

    pub fn hover(&self) -> Option<usize> {
        self.hover
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Start opening: bumps the generation the fetch reply must match.
    pub fn begin_open(&mut self) -> u64 {
        self.open = false;
        self.items.clear();
        self.hover = None;
        self.generation += 1;
        self.generation
    }

    /// A fetch reply arrived; returns true when it opened the menu.
    pub fn open_menu(&mut self, generation: u64, anchor: MenuAnchor, items: Vec<MenuItem>) -> bool {
        if generation != self.generation || items.is_empty() {
            return false;
        }
        self.anchor = Some(anchor);
        self.items = items;
        self.hover = None;
        self.open = true;
        true
    }

    pub fn close(&mut self) {
        self.open = false;
        self.items.clear();
        self.hover = None;
        self.anchor = None;
        // Bumping the generation orphanes any fetch still in flight so
        // its reply cannot reopen the menu the user just closed.
        self.generation += 1;
    }

    /// Hover the row under the pointer (None = outside the rows).
    pub fn hover_at(&mut self, row: Option<usize>) {
        self.hover = if let Some(r) = row {
            (r < self.items.len()).then_some(r)
        } else {
            None
        };
    }

    /// Activate a row: Some(item id) only for enabled rows.
    pub fn click_row(&self, row: usize) -> Option<i32> {
        self.items.get(row).filter(|i| i.enabled).map(|i| i.id)
    }
}

/// Popup pixel size for the current rows (min width keeps short menus
/// readable; width follows the longest renderable label).
#[allow(dead_code, reason = "legacy bitmap layout helper kept for unit tests")]
pub fn menu_size(items: &[MenuItem]) -> (u32, u32) {
    let w = items
        .iter()
        .map(|i| crate::render::text_width(&i.label, MENU_SCALE).unwrap_or(0))
        .max()
        .unwrap_or(0);
    (
        (w + 2 * MENU_PAD_H).max(MENU_MIN_W),
        items.len() as u32 * MENU_ROW_H + 2 * MENU_PAD_V,
    )
}

/// Row index at popup-local y, if it lands inside a row's text band.
#[allow(
    dead_code,
    reason = "legacy bitmap hit-test helper kept for unit tests"
)]
pub fn row_at(y: u32) -> Option<usize> {
    if y < MENU_PAD_V {
        return None;
    }
    let band = y - MENU_PAD_V;
    if band >= (band / MENU_ROW_H + 1) * MENU_ROW_H - 6 {
        // The last 6px of a row are the gap to the next one.
        return None;
    }
    Some((band / MENU_ROW_H) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i32, label: &str, enabled: bool) -> MenuItem {
        MenuItem {
            id,
            label: label.to_string(),
            enabled,
        }
    }

    #[test]
    fn open_requires_matching_generation_and_rows() {
        let mut m = MenuModel::default();
        let gen = m.begin_open();
        assert!(!m.open_menu(gen + 1, ("a".into(), "/m".into()), vec![item(1, "X", true)]));
        assert!(!m.open_menu(gen, ("a".into(), "/m".into()), Vec::new()));
        assert!(m.open_menu(gen, ("a".into(), "/m".into()), vec![item(1, "X", true)]));
        assert!(m.is_open());
        assert_eq!(m.items().len(), 1);
    }

    #[test]
    fn stale_reply_cannot_open() {
        let mut m = MenuModel::default();
        let first = m.begin_open();
        let second = m.begin_open();
        assert_ne!(first, second);
        assert!(!m.open_menu(first, ("a".into(), "/m".into()), vec![item(1, "X", true)]));
        assert!(m.open_menu(second, ("a".into(), "/m".into()), vec![item(1, "X", true)]));
    }

    #[test]
    fn close_clears_state_and_orphans_in_flight_replies() {
        let mut m = MenuModel::default();
        let gen = m.begin_open();
        m.open_menu(gen, ("a".into(), "/m".into()), vec![item(1, "X", true)]);
        m.hover_at(Some(0));
        m.close();
        assert!(!m.is_open());
        assert!(m.items().is_empty());
        assert!(m.anchor().is_none());
        assert_eq!(m.hover(), None);
        // close() bumps the generation so the reply to a fetch that was
        // still in flight cannot reopen the just-closed menu.
        assert_ne!(m.generation(), gen);
        assert!(!m.open_menu(gen, ("a".into(), "/m".into()), vec![item(1, "X", true)]));
    }

    #[test]
    fn click_ignores_disabled_and_out_of_range() {
        let mut m = MenuModel::default();
        let gen = m.begin_open();
        m.open_menu(
            gen,
            ("a".into(), "/m".into()),
            vec![item(1, "OPEN", true), item(2, "NOPE", false)],
        );
        assert_eq!(m.click_row(0), Some(1));
        assert_eq!(m.click_row(1), None, "disabled rows must not activate");
        assert_eq!(m.click_row(9), None);
    }

    #[test]
    fn hover_clamps_to_known_rows() {
        let mut m = MenuModel::default();
        let gen = m.begin_open();
        m.open_menu(
            gen,
            ("a".into(), "/m".into()),
            vec![item(1, "A", true), item(2, "B", true)],
        );
        m.hover_at(Some(3));
        assert_eq!(m.hover(), None, "unknown row clamps to None");
        m.hover_at(Some(0));
        assert_eq!(m.hover(), Some(0));
        m.hover_at(None);
        assert_eq!(m.hover(), None);
    }

    #[test]
    fn row_at_maps_text_bands_only() {
        // Row 0 spans popup y [8, 38); its text band ends 6px early.
        assert_eq!(row_at(7), None, "top padding");
        assert_eq!(row_at(8), Some(0));
        assert_eq!(row_at(31), Some(0));
        assert_eq!(row_at(32), None, "row gap (last 6px)");
        assert_eq!(row_at(38), Some(1));
        assert_eq!(row_at(38 + 30), Some(2));
    }

    #[test]
    fn menu_size_scales_with_longest_label() {
        let items = vec![item(1, "OPEN", true), item(2, "SETTINGS", true)];
        let (w, h) = menu_size(&items);
        assert!(w >= MENU_MIN_W);
        assert_eq!(h, 2 * MENU_ROW_H + 2 * MENU_PAD_V);
    }
}
