//! Live SNI signal monitoring and coalesced property-refresh scheduling.
//!
//! Subscribes to `org.kde.StatusNotifierItem` signals (`NewIcon`, `NewStatus`,
//! `NewAttentionIcon`, `NewOverlayIcon`, `NewTitle`, `NewMenu`, `NewIconThemePath`)
//! and `org.freedesktop.DBus.Properties.PropertiesChanged` so dynamic tray icons
//! (such as WeChat unread-message blinking and Fcitx5 IME switches) update
//! immediately without spawning per-signal threads or polling.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};

use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::OwnedValue;
use zbus::{message::Type as MsgType, MatchRule};

use crate::sni::Shared;
use crate::sni_attention::now_ms;
use crate::sni_model::{SniStatus, ITEM_IFACE};
use crate::sni_props::{fetch_and_patch, resolve_unique_owner, PROPS_IFACE};

/// Bitmask of SNI property groups queued for refresh on a single item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct RefreshMask(u8);

impl RefreshMask {
    pub const EMPTY: Self = Self(0);
    pub const ID: Self = Self(1 << 0);
    pub const TITLE: Self = Self(1 << 1);
    pub const STATUS: Self = Self(1 << 2);
    pub const ICON: Self = Self(1 << 3);
    pub const ATTENTION_ICON: Self = Self(1 << 4);
    pub const OVERLAY_ICON: Self = Self(1 << 5);
    pub const MENU: Self = Self(1 << 6);
    pub const ALL: Self = Self(0b0111_1111);

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Map `PropertiesChanged` property names to the minimal [`RefreshMask`].
pub(crate) fn mask_from_property_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> RefreshMask {
    let mut mask = RefreshMask::EMPTY;
    for name in names {
        let bit = match name {
            "Id" => RefreshMask::ID,
            "Title" => RefreshMask::TITLE,
            "Status" => RefreshMask::STATUS,
            "IconName" | "IconPixmap" | "IconThemePath" => RefreshMask::ICON,
            "AttentionIconName" | "AttentionIconPixmap" => RefreshMask::ATTENTION_ICON,
            "OverlayIconName" | "OverlayIconPixmap" => RefreshMask::OVERLAY_ICON,
            "Menu" | "ItemIsMenu" => RefreshMask::MENU,
            _ => RefreshMask::EMPTY,
        };
        mask = mask.or(bit);
    }
    mask
}

/// Coalescing FIFO queue of `(bus_name, path, RefreshMask)` tasks served by one
/// dedicated D-Bus refresh thread so bursts stay strictly ordered with zero thread churn.
#[derive(Default)]
pub(crate) struct RefreshQueue {
    inner: Mutex<QueueState>,
    cv: Condvar,
}

#[derive(Default)]
struct QueueState {
    order: VecDeque<(String, String)>,
    masks: HashMap<(String, String), RefreshMask>,
}

impl RefreshQueue {
    pub fn enqueue(&self, bus_name: String, path: String, mask: RefreshMask) {
        if mask.is_empty() {
            return;
        }
        let mut st = self.inner.lock().unwrap();
        let key = (bus_name, path);
        if let Some(existing) = st.masks.get_mut(&key) {
            *existing = existing.or(mask);
        } else {
            st.masks.insert(key.clone(), mask);
            st.order.push_back(key);
        }
        self.cv.notify_one();
    }

    pub fn pop_blocking(&self) -> (String, String, RefreshMask) {
        let mut st = self.inner.lock().unwrap();
        loop {
            if let Some(key) = st.order.pop_front() {
                if let Some(mask) = st.masks.remove(&key) {
                    return (key.0, key.1, mask);
                }
            }
            st = self.cv.wait(st).unwrap();
        }
    }
}

fn lookup_or_resolve_sender(
    conn: &Connection,
    shared: &Shared,
    sender: &str,
    path: &str,
) -> Option<(String, String)> {
    if let Some(found) = shared.model.lock().unwrap().find_by_sender(sender, path) {
        return Some(found);
    }
    let unresolved = shared.model.lock().unwrap().items_needing_owner();
    if unresolved.is_empty() {
        return None;
    }
    for bus_name in unresolved {
        if let Some(owner) = resolve_unique_owner(conn, &bus_name) {
            shared
                .model
                .lock()
                .unwrap()
                .update_unique_name(&bus_name, &owner);
        }
    }
    shared.model.lock().unwrap().find_by_sender(sender, path)
}

/// Spawn the single coalescing SNI property-refresh worker thread.
pub(crate) fn spawn_refresh_worker(conn: &Connection, shared: Arc<Shared>) {
    let conn = conn.clone();
    std::thread::spawn(move || {
        let _rt = crate::dbus_rt::enter();
        loop {
            let (bus_name, path, mask) = shared.queue.pop_blocking();
            fetch_and_patch(&conn, &shared, &bus_name, &path, mask);
        }
    });
}

/// Spawn sleeping signal-monitor threads for `org.kde.StatusNotifierItem` signals
/// and `org.freedesktop.DBus.Properties.PropertiesChanged` on SNI items.
pub(crate) fn spawn_signal_monitors(conn: &Connection, shared: Arc<Shared>) {
    let sni_conn = conn.clone();
    let sni_shared = shared.clone();
    std::thread::spawn(move || {
        let _rt = crate::dbus_rt::enter();
        let Ok(rule) = MatchRule::builder()
            .msg_type(MsgType::Signal)
            .interface(ITEM_IFACE)
            .map(zbus::match_rule::Builder::build)
        else {
            return;
        };
        let Ok(iter) = MessageIterator::for_match_rule(rule, &sni_conn, None) else {
            return;
        };
        for msg in iter.flatten() {
            let hdr = msg.header();
            let (Some(sender), Some(path), Some(member)) = (hdr.sender(), hdr.path(), hdr.member())
            else {
                continue;
            };
            let Some((bus_name, item_path)) =
                lookup_or_resolve_sender(&sni_conn, &sni_shared, sender.as_str(), path.as_str())
            else {
                continue;
            };
            match member.as_str() {
                "NewStatus" => {
                    if let Ok(raw) = msg.body().deserialize::<String>() {
                        let status = SniStatus::parse(&raw);
                        if sni_shared.model.lock().unwrap().patch_status_at(
                            &bus_name,
                            &item_path,
                            status,
                            now_ms(),
                        ) {
                            sni_shared.touch();
                        }
                        if status == SniStatus::NeedsAttention {
                            sni_shared.queue.enqueue(
                                bus_name,
                                item_path,
                                RefreshMask::ATTENTION_ICON,
                            );
                        }
                    } else {
                        sni_shared
                            .queue
                            .enqueue(bus_name, item_path, RefreshMask::STATUS);
                    }
                }
                "NewIcon" | "NewIconThemePath" => {
                    sni_shared
                        .queue
                        .enqueue(bus_name, item_path, RefreshMask::ICON);
                }
                "NewAttentionIcon" => {
                    sni_shared
                        .queue
                        .enqueue(bus_name, item_path, RefreshMask::ATTENTION_ICON);
                }
                "NewOverlayIcon" => {
                    sni_shared
                        .queue
                        .enqueue(bus_name, item_path, RefreshMask::OVERLAY_ICON);
                }
                "NewTitle" => {
                    sni_shared
                        .queue
                        .enqueue(bus_name, item_path, RefreshMask::TITLE);
                }
                "NewMenu" => {
                    sni_shared
                        .queue
                        .enqueue(bus_name, item_path, RefreshMask::MENU);
                }
                _ => {}
            }
        }
    });

    let prop_conn = conn.clone();
    std::thread::spawn(move || {
        let _rt = crate::dbus_rt::enter();
        let Ok(rule) = MatchRule::builder()
            .msg_type(MsgType::Signal)
            .interface(PROPS_IFACE)
            .and_then(|b| b.member("PropertiesChanged"))
            .and_then(|b| b.arg(0, ITEM_IFACE))
            .map(zbus::match_rule::Builder::build)
        else {
            return;
        };
        let Ok(iter) = MessageIterator::for_match_rule(rule, &prop_conn, None) else {
            return;
        };
        for msg in iter.flatten() {
            let hdr = msg.header();
            let (Some(sender), Some(path)) = (hdr.sender(), hdr.path()) else {
                continue;
            };
            let Ok((iface, changed, invalidated)) =
                msg.body()
                    .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
            else {
                continue;
            };
            if iface != ITEM_IFACE {
                continue;
            }
            let Some((bus_name, item_path)) =
                lookup_or_resolve_sender(&prop_conn, &shared, sender.as_str(), path.as_str())
            else {
                continue;
            };
            let mask = mask_from_property_names(
                changed
                    .keys()
                    .map(String::as_str)
                    .chain(invalidated.iter().map(String::as_str)),
            );
            shared.queue.enqueue(bus_name, item_path, mask);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_maps_properties_changed_keys() {
        let m = mask_from_property_names(["IconPixmap", "Status", "Unknown"]);
        assert!(m.contains(RefreshMask::ICON));
        assert!(m.contains(RefreshMask::STATUS));
        assert!(!m.contains(RefreshMask::MENU));
    }

    #[test]
    fn refresh_queue_coalesces_duplicate_item_masks_in_order() {
        let q = RefreshQueue::default();
        q.enqueue(
            ":1.1".into(),
            "/StatusNotifierItem".into(),
            RefreshMask::ICON,
        );
        q.enqueue(
            ":1.2".into(),
            "/StatusNotifierItem".into(),
            RefreshMask::TITLE,
        );
        q.enqueue(
            ":1.1".into(),
            "/StatusNotifierItem".into(),
            RefreshMask::STATUS,
        );
        let (b1, _, m1) = q.pop_blocking();
        assert_eq!(b1, ":1.1");
        assert!(m1.contains(RefreshMask::ICON) && m1.contains(RefreshMask::STATUS));
        let (b2, _, m2) = q.pop_blocking();
        assert_eq!(b2, ":1.2");
        assert!(m2.contains(RefreshMask::TITLE));
    }
}
