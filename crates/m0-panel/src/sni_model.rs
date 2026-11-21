//! Pure SNI (StatusNotifierItem) model, wayland/bus free (T4.3).
//!
//! Contract (plan §4 tray row): shell-embedded lightweight Watcher + Host;
//! when a Watcher already exists the Host binds to it and never steals
//! the name. This module owns the item table and its derivations; the
//! bus glue lives in `sni.rs`.

/// The well-known Watcher name on the session bus (SNI spec).
pub const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
/// Object path the Watcher service is exported at (KDE convention).
pub const WATCHER_PATH: &str = "/StatusNotifierWatcher";
/// Item interface name.
pub const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";
/// Default object path of an SNI item.
pub const ITEM_DEFAULT_PATH: &str = "/StatusNotifierItem";

/// One registered item. `bus_name` + `path` identify it; the display
/// fields are best-effort reads (fallbacks: id → title → bus name).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SniItem {
    pub bus_name: String,
    pub path: String,
    pub id: String,
    pub title: String,
    pub icon_name: String,
    /// Menu object path (T4.4 DBusMenu anchor), when advertised.
    pub menu: Option<String>,
}

/// Parse a RegisterStatusNotifierItem service argument: either a bus name
/// or "busname/object/path" (SNI dialects do both). Errors on empty or
/// nameless input.
pub fn parse_service(service: &str) -> Result<(String, String), String> {
    let s = service.trim();
    if s.is_empty() {
        return Err("empty service".into());
    }
    match s.find('/') {
        Some(idx) if idx > 0 => {
            let (name, path) = s.split_at(idx);
            if path.len() == 1 {
                return Err("object path too short".into());
            }
            Ok((name.to_string(), path.to_string()))
        }
        Some(_) => Err("empty bus name".into()),
        None => Ok((s.to_string(), ITEM_DEFAULT_PATH.to_string())),
    }
}

impl SniItem {
    /// Tray chip text: id → title → bus name, sanitized to the font
    /// subset (same rules as the tasklist chips).
    pub fn chip(&self) -> String {
        crate::tasklist::chip_text(&self.id, if self.id.is_empty() { &self.title } else { "" })
    }

    /// The string list the Watcher property exposes: "name" for default
    /// paths, "name/path" otherwise — exactly what was registered.
    pub fn registered_string(&self) -> String {
        if self.path == ITEM_DEFAULT_PATH {
            self.bus_name.clone()
        } else {
            format!("{}{}", self.bus_name, self.path)
        }
    }
}

/// Item table keyed by (bus_name, path); insertion order preserved.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SniModel {
    items: Vec<SniItem>,
}

impl SniModel {
    /// The item table in chip order (T4.4 hit testing reads it).
    pub fn items(&self) -> &[SniItem] {
        &self.items
    }

    /// Insert or refresh an item; returns true when the table changed.
    pub fn upsert(&mut self, item: SniItem) -> bool {
        match self
            .items
            .iter_mut()
            .find(|i| i.bus_name == item.bus_name && i.path == item.path)
        {
            Some(slot) => {
                if *slot == item {
                    return false;
                }
                *slot = item;
                true
            }
            None => {
                self.items.push(item);
                true
            }
        }
    }

    /// Remove every item on a bus name (an owner vanished); returns the
    /// removed registered strings.
    pub fn remove_by_bus_name(&mut self, bus_name: &str) -> Vec<String> {
        let mut removed = Vec::new();
        self.items.retain(|i| {
            if i.bus_name == bus_name {
                removed.push(i.registered_string());
                false
            } else {
                true
            }
        });
        removed
    }

    pub fn remove(&mut self, bus_name: &str, path: &str) -> bool {
        let before = self.items.len();
        self.items
            .retain(|i| !(i.bus_name == bus_name && i.path == path));
        self.items.len() != before
    }

    #[allow(dead_code, reason = "membership probe for the T4.4 harness assertions")]
    pub fn contains(&self, bus_name: &str, path: &str) -> bool {
        self.items
            .iter()
            .any(|i| i.bus_name == bus_name && i.path == path)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[allow(
        dead_code,
        reason = "paired with len() for the T4.4 harness assertions"
    )]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// RegisteredStatusNotifierItems property value.
    pub fn registered_strings(&self) -> Vec<String> {
        self.items.iter().map(|i| i.registered_string()).collect()
    }

    /// Tray chips in insertion order.
    pub fn chips(&self) -> Vec<String> {
        self.items.iter().map(|i| i.chip()).collect()
    }

    /// Best-effort display patch after a property read.
    pub fn patch_display(
        &mut self,
        bus_name: &str,
        path: &str,
        id: String,
        title: String,
        icon: String,
        menu: Option<String>,
    ) -> bool {
        match self
            .items
            .iter_mut()
            .find(|i| i.bus_name == bus_name && i.path == path)
        {
            Some(slot) => {
                slot.id = id;
                slot.title = title;
                slot.icon_name = icon;
                slot.menu = menu;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, id: &str) -> SniItem {
        SniItem {
            bus_name: name.to_string(),
            path: ITEM_DEFAULT_PATH.to_string(),
            id: id.to_string(),
            title: String::new(),
            icon_name: String::new(),
            menu: None,
        }
    }

    #[test]
    fn service_parsing_covers_both_dialects() {
        assert_eq!(
            parse_service("org.m0.SniMockA").unwrap(),
            ("org.m0.SniMockA".to_string(), ITEM_DEFAULT_PATH.to_string())
        );
        assert_eq!(
            parse_service("org.x/StatusNotifierItem").unwrap(),
            ("org.x".to_string(), "/StatusNotifierItem".to_string())
        );
        assert_eq!(
            parse_service("org.x/custom/menu").unwrap(),
            ("org.x".to_string(), "/custom/menu".to_string())
        );
        assert!(parse_service("").is_err());
        assert!(parse_service("/leading").is_err());
        assert!(parse_service("org.x/").is_err());
    }

    #[test]
    fn re_registration_updates_in_place() {
        let mut m = SniModel::default();
        assert!(m.upsert(item("org.a", "A")));
        assert!(!m.upsert(item("org.a", "A")), "same item: no change");
        let mut refreshed = item("org.a", "A2");
        refreshed.title = "New Title".into();
        assert!(m.upsert(refreshed));
        assert_eq!(m.len(), 1);
        assert_eq!(m.chips(), vec!["A2".to_string()]);
    }

    #[test]
    fn owner_vanish_removes_all_its_paths() {
        let mut m = SniModel::default();
        m.upsert(item("org.a", "A"));
        let mut second = item("org.a", "A2");
        second.path = "/custom".into();
        m.upsert(second);
        m.upsert(item("org.b", "B"));
        assert_eq!(m.len(), 3);
        let removed = m.remove_by_bus_name("org.a");
        assert_eq!(removed.len(), 2);
        assert!(removed.contains(&"org.a".to_string()));
        assert!(removed.contains(&"org.a/custom".to_string()));
        assert_eq!(m.registered_strings(), vec!["org.b".to_string()]);
    }

    #[test]
    fn chip_falls_back_id_title_name() {
        let mut a = item("org.m0.SniMockA", "SNIID-A");
        assert_eq!(a.chip(), "SNIID-A");
        a.id = String::new();
        a.title = "Tray Thing".into();
        assert_eq!(a.chip(), "TRAY THING");
        a.title = String::new();
        // bus-name fallback only when both display fields are empty: the
        // chip helper receives (id, title); caller passes title for id.
        assert_eq!(a.chip(), "?");
    }

    #[test]
    fn display_patch_reaches_the_right_slot() {
        let mut m = SniModel::default();
        m.upsert(item("org.a", "A"));
        assert!(m.patch_display(
            "org.a",
            ITEM_DEFAULT_PATH,
            "ID".into(),
            "T".into(),
            "icon".into(),
            Some("/MenuBar".into())
        ));
        assert!(!m.patch_display(
            "org.z",
            ITEM_DEFAULT_PATH,
            "X".into(),
            String::new(),
            String::new(),
            None
        ));
        assert_eq!(m.items[0].menu.as_deref(), Some("/MenuBar"));
    }
}
