//! Pure SNI (StatusNotifierItem) model, wayland/bus free (T4.3).
//!
//! Contract (plan §4 tray row): shell-embedded lightweight Watcher + Host;
//! when a Watcher already exists the Host binds to it and never steals
//! the name. This module owns the item table and its derivations; the
//! bus glue lives in `sni.rs`.

use std::sync::Arc;

use glass_ui::icons::RgbaIcon;

use crate::sni_attention::{app_identifiers_match, CLEAR_GRACE_MS, OSCILLATION_WINDOW_MS};
use crate::sni_icon::is_icon_blank;

/// The well-known Watcher name on the session bus (SNI spec).
pub const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
/// Object path the Watcher service is exported at (KDE convention).
pub const WATCHER_PATH: &str = "/StatusNotifierWatcher";
/// Item interface name.
pub const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";
/// Default object path of an SNI item.
pub const ITEM_DEFAULT_PATH: &str = "/StatusNotifierItem";

/// True when a D-Bus well-known name follows the SNI item naming convention
/// (`org.kde.StatusNotifierItem-<pid>-<id>` or `org.freedesktop.StatusNotifierItem-<pid>-<id>`).
pub fn is_sni_well_known_name(name: &str) -> bool {
    const PREFIXES: [&str; 2] = [
        "org.kde.StatusNotifierItem-",
        "org.freedesktop.StatusNotifierItem-",
    ];
    PREFIXES.iter().any(|prefix| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty())
    })
}

/// Filter, deduplicate, and deterministically sort pre-existing SNI well-known
/// bus names returned by `org.freedesktop.DBus.ListNames`.
pub fn filter_existing_sni_names(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut matched: Vec<String> = names
        .into_iter()
        .filter(|name| is_sni_well_known_name(name))
        .collect();
    matched.sort();
    matched.dedup();
    matched
}

/// StatusNotifierItem lifecycle/attention status (`org.kde.StatusNotifierItem.Status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SniStatus {
    Passive,
    #[default]
    Active,
    NeedsAttention,
}

impl SniStatus {
    /// Parse the SNI `Status` property / `NewStatus` argument (case-insensitive).
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "passive" => Self::Passive,
            "needsattention" => Self::NeedsAttention,
            _ => Self::Active,
        }
    }
}

/// One registered item. `bus_name` + `path` identify it; the display
/// fields are best-effort reads (fallbacks: id → title → bus name).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SniItem {
    pub bus_name: String,
    pub path: String,
    /// Resolved unique D-Bus connection name (e.g. `:1.73`) so signals whose
    /// header sender is a unique name match items registered under well-known names.
    pub unique_name: Option<String>,
    pub id: String,
    pub title: String,
    pub status: SniStatus,
    pub icon_name: String,
    pub icon_theme_path: String,
    /// Menu object path (T4.4 DBusMenu anchor), when advertised.
    pub menu: Option<String>,
    /// True when the SNI item declares left-click should open its menu instead of Activate().
    pub item_is_menu: bool,
    /// Optional decoded `IconPixmap` fallback (or directly decoded file/theme-path icon).
    pub icon_pixmap: Option<Arc<RgbaIcon>>,
    pub attention_icon_name: String,
    pub attention_icon_pixmap: Option<Arc<RgbaIcon>>,
    pub overlay_icon_name: String,
    pub overlay_icon_pixmap: Option<Arc<RgbaIcon>>,
    /// Sticky flag: once an item has provided any icon, transient empty icons
    /// (e.g. WeChat's blank blink-off frame) keep a stable icon slot instead of
    /// collapsing to text.
    pub had_icon: bool,
    /// Sticky unread-message attention latch; stays true until a matching
    /// window is activated or the user clicks the tray icon.
    pub latched_attention: bool,
    /// Most recent non-blank icon so blink-ON frames always draw a visible icon.
    pub last_visible_icon_name: String,
    pub last_visible_icon_pixmap: Option<Arc<RgbaIcon>>,
    pub had_visible_icon: bool,
    /// Previous pixmap + timestamp for detecting pixmap-only `A -> B -> A` blink bursts.
    pub prev_osc_pixmap: Option<Option<Arc<RgbaIcon>>>,
    pub last_pixmap_change_ms: Option<u64>,
    /// Timestamp when user cleared a latched blink (guards trailing cleanup frames).
    pub last_cleared_ms: Option<u64>,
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

/// Like [`parse_service`], plus the leading-slash dialect (`"/StatusNotifierItem"` or
/// `"/org/ayatana/NotificationItem/..."`) where the D-Bus message `sender` supplies the bus name.
pub fn parse_service_with_sender(
    service: &str,
    sender: Option<&str>,
) -> Result<(String, String), String> {
    let s = service.trim();
    if s.starts_with('/') {
        if s.len() == 1 {
            return Err("object path too short".into());
        }
        if let Some(bus) = sender.map(str::trim).filter(|b| !b.is_empty()) {
            return Ok((bus.to_string(), s.to_string()));
        }
    }
    parse_service(s)
}

impl SniItem {
    /// True when a D-Bus signal header `sender` belongs to this item.
    pub fn matches_sender(&self, sender: &str) -> bool {
        self.bus_name == sender || self.unique_name.as_deref() == Some(sender)
    }

    /// True when this item currently holds a decoded bitmap icon (pixmap, file path,
    /// or `IconThemePath` icon). Unresolved theme `icon_name` strings intentionally
    /// do not set `had_icon`, so missing icons fall back to text labels instead of
    /// blank squares.
    pub fn has_decoded_icon(&self) -> bool {
        self.icon_pixmap.is_some() || self.attention_icon_pixmap.is_some()
    }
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
    /// `(app_id, title)` pairs of currently activated (focused, non-minimized) toplevels.
    active_windows: Vec<(String, String)>,
}

impl SniModel {
    /// The item table in chip order (T4.4 hit testing reads it).
    pub fn items(&self) -> &[SniItem] {
        &self.items
    }

    /// Register `(bus_name, path)` preserving existing display fields on
    /// re-registration; deduplicates both by `(bus_name, path)` and by
    /// `(unique_name, path)` so startup adoption and client re-registration
    /// never create duplicate tray icons. Returns `(added, canonical_bus_name)`.
    pub fn register_canonical(
        &mut self,
        bus_name: String,
        path: String,
        unique_name: Option<String>,
    ) -> (bool, String) {
        let resolved = unique_name.or_else(|| bus_name.starts_with(':').then(|| bus_name.clone()));
        if let Some(slot) = self.items.iter_mut().find(|i| {
            i.path == path
                && (i.bus_name == bus_name
                    || resolved
                        .as_deref()
                        .is_some_and(|owner| i.matches_sender(owner)))
        }) {
            if let Some(owner) = resolved {
                slot.unique_name = Some(owner);
            }
            return (false, slot.bus_name.clone());
        }
        let canonical = bus_name.clone();
        self.items.push(SniItem {
            bus_name,
            path,
            unique_name: resolved,
            ..SniItem::default()
        });
        (true, canonical)
    }

    /// Register `(bus_name, path)` preserving existing display fields on
    /// re-registration; returns true only when a new slot was inserted.
    #[cfg_attr(not(test), allow(dead_code, reason = "used by unit tests"))]
    pub fn register(
        &mut self,
        bus_name: String,
        path: String,
        unique_name: Option<String>,
    ) -> bool {
        self.register_canonical(bus_name, path, unique_name).0
    }

    /// True when `path` is already tracked for `bus_name` or its `unique_name` owner.
    pub fn has_owner(&self, bus_name: &str, unique_name: Option<&str>, path: &str) -> bool {
        self.items.iter().any(|i| {
            i.path == path
                && (i.bus_name == bus_name
                    || unique_name.is_some_and(|owner| i.matches_sender(owner)))
        })
    }

    /// Update the resolved unique owner for every item registered under `bus_name`.
    pub fn update_unique_name(&mut self, bus_name: &str, unique_name: &str) -> bool {
        let mut changed = false;
        for item in &mut self.items {
            if item.bus_name == bus_name && item.unique_name.as_deref() != Some(unique_name) {
                item.unique_name = Some(unique_name.to_string());
                changed = true;
            }
        }
        changed
    }

    /// Look up `(bus_name, path)` matching a D-Bus signal `(sender, path)`.
    pub fn find_by_sender(&self, sender: &str, path: &str) -> Option<(String, String)> {
        self.items
            .iter()
            .find(|i| i.matches_sender(sender) && i.path == path)
            .map(|i| (i.bus_name.clone(), i.path.clone()))
    }

    /// Well-known bus names currently missing a resolved unique owner.
    pub fn items_needing_owner(&self) -> Vec<String> {
        let mut out = Vec::new();
        for item in &self.items {
            if item.unique_name.is_none()
                && !item.bus_name.starts_with(':')
                && !out.iter().any(|b| b == &item.bus_name)
            {
                out.push(item.bus_name.clone());
            }
        }
        out
    }

    /// Return the stored `IconThemePath` for `(bus_name, path)`.
    pub fn icon_theme_path_of(&self, bus_name: &str, path: &str) -> String {
        self.items
            .iter()
            .find(|i| i.bus_name == bus_name && i.path == path)
            .map(|i| i.icon_theme_path.clone())
            .unwrap_or_default()
    }

    /// True when any visible (non-redundant) tray item currently requests or latches attention.
    pub fn has_attention_item(&self) -> bool {
        self.items.iter().any(|i| {
            !Self::is_redundant_system_item(i)
                && (i.status == SniStatus::NeedsAttention || i.latched_attention)
        })
    }

    fn is_item_window_active(&self, item: &SniItem) -> bool {
        self.active_windows.iter().any(|(app_id, title)| {
            app_identifiers_match(&[&item.id, &item.title], &[app_id, title])
        })
    }

    /// Update currently focused windows and clear latched blinking for any matching tray item.
    pub fn sync_active_windows(&mut self, active: Vec<(String, String)>, now_ms: u64) -> bool {
        self.active_windows = active;
        let mut cleared = false;
        for item in &mut self.items {
            let matches = self.active_windows.iter().any(|(app_id, title)| {
                app_identifiers_match(&[&item.id, &item.title], &[app_id, title])
            });
            if matches {
                item.prev_osc_pixmap = None;
                item.last_pixmap_change_ms = None;
                if item.latched_attention {
                    item.latched_attention = false;
                    item.last_cleared_ms = Some(now_ms);
                    cleared = true;
                }
            }
        }
        cleared
    }

    /// Clear latched blinking when the user clicks a tray item directly.
    pub fn clear_attention(&mut self, bus_name: &str, path: &str, now_ms: u64) -> bool {
        let Some(slot) = self.slot_mut(bus_name, path) else {
            return false;
        };
        slot.prev_osc_pixmap = None;
        slot.last_pixmap_change_ms = None;
        slot.last_cleared_ms = Some(now_ms);
        let was = slot.latched_attention;
        slot.latched_attention = false;
        was
    }

    /// Latch continuous blinking when a desktop notification arrives for a background tray app.
    pub fn latch_matching_app(
        &mut self,
        app_name: &str,
        app_icon: &str,
        desktop_entry: Option<&str>,
    ) -> bool {
        let rhs = [app_name, app_icon, desktop_entry.unwrap_or("")];
        let active_windows = self.active_windows.clone();
        let mut latched = false;
        for item in &mut self.items {
            if Self::is_redundant_system_item(item) {
                continue;
            }
            if !app_identifiers_match(&[&item.id, &item.title], &rhs) {
                continue;
            }
            let win_active = active_windows
                .iter()
                .any(|(a, t)| app_identifiers_match(&[&item.id, &item.title], &[a, t]));
            if !win_active && !item.latched_attention {
                item.latched_attention = true;
                latched = true;
            }
        }
        latched
    }

    /// Insert or refresh an item; returns true when the table changed.
    #[cfg_attr(not(test), allow(dead_code, reason = "used by unit tests"))]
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

    /// Remove every item on a bus name or unique owner; returns the
    /// removed registered strings.
    pub fn remove_by_bus_name(&mut self, bus_name: &str) -> Vec<String> {
        let mut removed = Vec::new();
        self.items.retain(|i| {
            if i.matches_sender(bus_name) {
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

    /// True when an SNI tray item duplicates a native right-hand `m0-panel` pill
    /// (Wi-Fi, Bluetooth, audio, power) or is noisy Ubuntu OS update indicator chrome.
    /// Real user apps and IMEs (WeChat, CopyQ, Fcitx5, VPN, chat, etc.) always return `false`.
    pub fn is_redundant_system_item(item: &SniItem) -> bool {
        let id = item.id.trim().to_ascii_lowercase();
        let icon = item.icon_name.trim().to_ascii_lowercase();
        let path = item.path.trim().to_ascii_lowercase();
        let redundant_exact = [
            "nm-applet",
            "nm_applet",
            "networkmanager",
            "network-manager",
            "blueman",
            "blueman-applet",
            "blueman-tray",
            "livepatch",
            "software-update-available",
            "software_update_available",
            "update-notifier",
            "ubuntu-advantage",
            "xfce4-power-manager",
            "xfce4-clipman",
            "xfce4-notifyd",
            "pasystray",
            "pa-applet",
            "mate-volume-control",
            "indicator-sound",
            "indicator-power",
            "indicator-datetime",
            "system-config-printer",
            "system-config-printer-applet",
            "scp-dbus-service",
            "applet.py",
            "ibus",
            "ibus-ui-gtk3",
        ];
        if redundant_exact.iter().any(|tok| id == *tok || icon == *tok) {
            return true;
        }
        path.contains("/nm_applet")
            || path.contains("/org/blueman/")
            || path.contains("/livepatch")
            || path.contains("/software_update_available")
            || path.contains("/update_notifier")
            || path.contains("/org/ayatana/")
            || icon.starts_with("nm-signal")
            || icon.starts_with("nm-device")
            || icon.starts_with("nm-no-connection")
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
    #[cfg_attr(not(test), allow(dead_code, reason = "retained for unit tests"))]
    #[allow(clippy::too_many_arguments)]
    pub fn patch_display(
        &mut self,
        bus_name: &str,
        path: &str,
        id: String,
        title: String,
        icon: String,
        menu: Option<String>,
        item_is_menu: bool,
        icon_pixmap: Option<RgbaIcon>,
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
                slot.item_is_menu = item_is_menu;
                slot.icon_pixmap = icon_pixmap.map(Arc::new);
                slot.had_icon |= slot.has_decoded_icon();
                true
            }
            None => false,
        }
    }

    fn slot_mut(&mut self, bus_name: &str, path: &str) -> Option<&mut SniItem> {
        self.items
            .iter_mut()
            .find(|i| i.bus_name == bus_name && i.path == path)
    }

    pub fn patch_id(&mut self, bus_name: &str, path: &str, id: String) -> bool {
        let Some(slot) = self.slot_mut(bus_name, path) else {
            return false;
        };
        if slot.id == id {
            return false;
        }
        slot.id = id;
        true
    }

    pub fn patch_title(&mut self, bus_name: &str, path: &str, title: String) -> bool {
        let Some(slot) = self.slot_mut(bus_name, path) else {
            return false;
        };
        if slot.title == title {
            return false;
        }
        slot.title = title;
        true
    }

    pub fn patch_status_at(
        &mut self,
        bus_name: &str,
        path: &str,
        status: SniStatus,
        now_ms: u64,
    ) -> bool {
        let win_active = self
            .items
            .iter()
            .find(|i| i.bus_name == bus_name && i.path == path)
            .is_some_and(|i| self.is_item_window_active(i));
        let Some(slot) = self.slot_mut(bus_name, path) else {
            return false;
        };
        let in_grace = slot
            .last_cleared_ms
            .is_some_and(|t| now_ms.saturating_sub(t) < CLEAR_GRACE_MS);
        let mut changed = slot.status != status;
        slot.status = status;
        if status == SniStatus::NeedsAttention
            && !win_active
            && !in_grace
            && !slot.latched_attention
        {
            slot.latched_attention = true;
            changed = true;
        }
        changed
    }

    pub fn patch_icon_at(
        &mut self,
        bus_name: &str,
        path: &str,
        icon_name: String,
        icon_theme_path: Option<String>,
        icon_pixmap: Option<RgbaIcon>,
        now_ms: u64,
    ) -> bool {
        let win_active = self
            .items
            .iter()
            .find(|i| i.bus_name == bus_name && i.path == path)
            .is_some_and(|i| self.is_item_window_active(i));
        let Some(slot) = self.slot_mut(bus_name, path) else {
            return false;
        };
        let icon_pixmap = icon_pixmap.map(Arc::new);
        let was_blank = is_icon_blank(&slot.icon_name, slot.icon_pixmap.as_deref());
        let now_blank = is_icon_blank(&icon_name, icon_pixmap.as_deref());
        let in_grace = slot
            .last_cleared_ms
            .is_some_and(|t| now_ms.saturating_sub(t) < CLEAR_GRACE_MS);
        let theme_changed = icon_theme_path
            .as_ref()
            .is_some_and(|p| slot.icon_theme_path != *p);
        let mut changed =
            slot.icon_name != icon_name || slot.icon_pixmap != icon_pixmap || theme_changed;

        if !win_active && !in_grace && slot.had_visible_icon {
            // Trigger 1: visible icon -> blank/transparent/empty icon (classic tray blink).
            if !was_blank && now_blank && !slot.latched_attention {
                slot.latched_attention = true;
                changed = true;
            }
            // Trigger 2: pixmap-only A -> B -> A oscillation within 2.5s (badge/alternate blink).
            if slot.icon_name.is_empty() && icon_name.is_empty() && slot.icon_pixmap != icon_pixmap
            {
                let osc_hit = slot.prev_osc_pixmap.as_ref() == Some(&icon_pixmap)
                    && slot
                        .last_pixmap_change_ms
                        .is_some_and(|t| now_ms.saturating_sub(t) <= OSCILLATION_WINDOW_MS);
                if osc_hit && !slot.latched_attention {
                    slot.latched_attention = true;
                    changed = true;
                }
                slot.prev_osc_pixmap = Some(slot.icon_pixmap.clone());
                slot.last_pixmap_change_ms = Some(now_ms);
            }
        }

        if let Some(p) = icon_theme_path {
            slot.icon_theme_path = p;
        }
        slot.icon_name = icon_name;
        slot.icon_pixmap = icon_pixmap;
        if !now_blank {
            slot.had_visible_icon = true;
            slot.last_visible_icon_name = slot.icon_name.clone();
            slot.last_visible_icon_pixmap = slot.icon_pixmap.clone();
        }
        slot.had_icon |= slot.has_decoded_icon();
        changed
    }

    pub fn patch_attention_icon(
        &mut self,
        bus_name: &str,
        path: &str,
        name: String,
        pixmap: Option<RgbaIcon>,
    ) -> bool {
        let Some(slot) = self.slot_mut(bus_name, path) else {
            return false;
        };
        let pixmap = pixmap.map(Arc::new);
        let changed = slot.attention_icon_name != name || slot.attention_icon_pixmap != pixmap;
        slot.attention_icon_name = name;
        slot.attention_icon_pixmap = pixmap;
        slot.had_icon |= slot.has_decoded_icon();
        changed
    }

    pub fn patch_overlay_icon(
        &mut self,
        bus_name: &str,
        path: &str,
        name: String,
        pixmap: Option<RgbaIcon>,
    ) -> bool {
        let Some(slot) = self.slot_mut(bus_name, path) else {
            return false;
        };
        let pixmap = pixmap.map(Arc::new);
        let changed = slot.overlay_icon_name != name || slot.overlay_icon_pixmap != pixmap;
        slot.overlay_icon_name = name;
        slot.overlay_icon_pixmap = pixmap;
        changed
    }

    pub fn patch_menu(
        &mut self,
        bus_name: &str,
        path: &str,
        menu: Option<String>,
        item_is_menu: bool,
    ) -> bool {
        let Some(slot) = self.slot_mut(bus_name, path) else {
            return false;
        };
        let changed = slot.menu != menu || slot.item_is_menu != item_is_menu;
        slot.menu = menu;
        slot.item_is_menu = item_is_menu;
        changed
    }
}

#[cfg(test)]
#[path = "sni_model_tests.rs"]
mod tests;
