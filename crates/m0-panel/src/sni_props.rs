//! Uncached D-Bus property reads for SNI (`org.kde.StatusNotifierItem`) and
//! `org.freedesktop.DBus.GetNameOwner`.

use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

use crate::sni::Shared;
use crate::sni_attention::now_ms;
use crate::sni_icon::resolve_icon_pair;
use crate::sni_model::{SniStatus, ITEM_IFACE};
use crate::sni_sync::RefreshMask;

pub(crate) const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";

/// Resolve a well-known bus name (e.g. `org.kde.StatusNotifierItem-3059-1`) to its
/// unique connection owner (`:1.73`) for matching incoming D-Bus signal headers.
pub(crate) fn resolve_unique_owner(conn: &Connection, bus_name: &str) -> Option<String> {
    if bus_name.starts_with(':') {
        return Some(bus_name.to_string());
    }
    let msg = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetNameOwner",
            &(bus_name,),
        )
        .ok()?;
    msg.body().deserialize::<String>().ok()
}

/// Enumerate all bus names currently owned on the session D-Bus.
pub(crate) fn list_bus_names(conn: &Connection) -> Vec<String> {
    let Ok(msg) = conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "ListNames",
        &(),
    ) else {
        return Vec::new();
    };
    msg.body().deserialize::<Vec<String>>().unwrap_or_default()
}

/// Verify that `(bus_name, path)` actually exports `org.kde.StatusNotifierItem`
/// before adopting a pre-existing well-known name discovered via `ListNames`.
pub(crate) fn probe_sni_item(conn: &Connection, bus_name: &str, path: &str) -> bool {
    get_prop_val(conn, bus_name, path, "Id").is_some()
        || get_prop_val(conn, bus_name, path, "Status").is_some()
}

fn get_prop_val(conn: &Connection, bus_name: &str, path: &str, prop: &str) -> Option<OwnedValue> {
    let msg = conn
        .call_method(
            Some(bus_name),
            path,
            Some(PROPS_IFACE),
            "Get",
            &(ITEM_IFACE, prop),
        )
        .ok()?;
    msg.body().deserialize::<OwnedValue>().ok()
}

fn unwrap_value<'a>(v: &'a Value<'a>) -> &'a Value<'a> {
    match v {
        Value::Value(inner) => unwrap_value(inner.as_ref()),
        other => other,
    }
}

fn get_str(conn: &Connection, bus_name: &str, path: &str, prop: &str) -> Option<String> {
    let val = get_prop_val(conn, bus_name, path, prop)?;
    match unwrap_value(&val) {
        Value::Str(s) => Some(s.to_string()),
        Value::ObjectPath(p) => Some(p.to_string()),
        _ => None,
    }
}

fn get_bool(conn: &Connection, bus_name: &str, path: &str, prop: &str) -> Option<bool> {
    let val = get_prop_val(conn, bus_name, path, prop)?;
    match unwrap_value(&val) {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

pub(crate) fn decode_pixmap_variant(val: OwnedValue) -> Option<Vec<(i32, i32, Vec<u8>)>> {
    Vec::<(i32, i32, Vec<u8>)>::try_from(val).ok()
}

fn get_pixmap(
    conn: &Connection,
    bus_name: &str,
    path: &str,
    prop: &str,
) -> Option<Vec<(i32, i32, Vec<u8>)>> {
    decode_pixmap_variant(get_prop_val(conn, bus_name, path, prop)?)
}

/// Fetch only the SNI properties requested by `mask` (uncached) and patch `shared.model`.
pub(crate) fn fetch_and_patch(
    conn: &Connection,
    shared: &Shared,
    bus_name: &str,
    path: &str,
    mask: RefreshMask,
) {
    let mut dirty = false;
    let mut logged_id: Option<String> = None;

    if mask.contains(RefreshMask::ID) {
        if let Some(id) = get_str(conn, bus_name, path, "Id") {
            if shared
                .model
                .lock()
                .unwrap()
                .patch_id(bus_name, path, id.clone())
            {
                dirty = true;
                if !id.is_empty() {
                    logged_id = Some(id);
                }
            }
        }
    }
    if mask.contains(RefreshMask::TITLE) {
        let title = get_str(conn, bus_name, path, "Title").unwrap_or_default();
        dirty |= shared
            .model
            .lock()
            .unwrap()
            .patch_title(bus_name, path, title);
    }
    if mask.contains(RefreshMask::STATUS) {
        if let Some(raw) = get_str(conn, bus_name, path, "Status") {
            let status = SniStatus::parse(&raw);
            dirty |= shared
                .model
                .lock()
                .unwrap()
                .patch_status_at(bus_name, path, status, now_ms());
        }
    }
    let mut theme_path = shared
        .model
        .lock()
        .unwrap()
        .icon_theme_path_of(bus_name, path);
    if mask.contains(RefreshMask::ICON) {
        let fetched_theme = get_str(conn, bus_name, path, "IconThemePath");
        if let Some(tp) = fetched_theme.as_ref() {
            theme_path = tp.clone();
        }
        let icon_name = get_str(conn, bus_name, path, "IconName").unwrap_or_default();
        let raw_pix = get_pixmap(conn, bus_name, path, "IconPixmap");
        let (final_name, pixmap) = resolve_icon_pair(icon_name, &theme_path, raw_pix);
        dirty |= shared.model.lock().unwrap().patch_icon_at(
            bus_name,
            path,
            final_name,
            fetched_theme,
            pixmap,
            now_ms(),
        );
    }
    if mask.contains(RefreshMask::ATTENTION_ICON) {
        let name = get_str(conn, bus_name, path, "AttentionIconName").unwrap_or_default();
        let raw_pix = get_pixmap(conn, bus_name, path, "AttentionIconPixmap");
        let (final_name, pixmap) = resolve_icon_pair(name, &theme_path, raw_pix);
        dirty |= shared
            .model
            .lock()
            .unwrap()
            .patch_attention_icon(bus_name, path, final_name, pixmap);
    }
    if mask.contains(RefreshMask::OVERLAY_ICON) {
        let name = get_str(conn, bus_name, path, "OverlayIconName").unwrap_or_default();
        let raw_pix = get_pixmap(conn, bus_name, path, "OverlayIconPixmap");
        let (final_name, pixmap) = resolve_icon_pair(name, &theme_path, raw_pix);
        dirty |= shared
            .model
            .lock()
            .unwrap()
            .patch_overlay_icon(bus_name, path, final_name, pixmap);
    }
    if mask.contains(RefreshMask::MENU) {
        let menu = get_str(conn, bus_name, path, "Menu");
        let item_is_menu = get_bool(conn, bus_name, path, "ItemIsMenu").unwrap_or(false);
        dirty |= shared
            .model
            .lock()
            .unwrap()
            .patch_menu(bus_name, path, menu, item_is_menu);
    }

    if dirty {
        shared.touch();
    }
    if let Some(id) = logged_id {
        shared.log(format!("SNI_ITEM_DISPLAY id={id}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_pixmap_variant_roundtrips_argb_tuples() {
        let input: Vec<(i32, i32, Vec<u8>)> = vec![(2, 2, [0xff, 1, 2, 3].repeat(4))];
        let val = OwnedValue::try_from(Value::from(input.clone())).expect("owned value");
        assert_eq!(decode_pixmap_variant(val), Some(input));
    }
}
