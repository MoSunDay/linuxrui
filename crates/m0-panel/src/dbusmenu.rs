//! Minimal `com.canonical.dbusmenu` client subset (T4.4, plan §4 tray
//! row): GetLayout(depth 2) → rows, AboutToShow + Event("clicked") on
//! activation. A hung item can only stall this worker thread, never the
//! panel loop (same philosophy as `sni.rs` display refreshes).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

use crate::menu_model::{MenuAnchor, MenuItem};
use crate::wake::Waker;

/// DBusMenu interface constants.
pub const DBUSMENU_IFACE: &str = "com.canonical.dbusmenu";

/// A fetch result keyed by the requesting generation.
/// A finished `GetLayout` reply (generation, result) — or `None` while
/// the worker is still fetching.
type MenuReply = Option<(u64, Result<Vec<MenuItem>, String>)>;

struct MenuShared {
    done: Mutex<MenuReply>,
    dirty: AtomicBool,
    /// T6.5: a published result wakes the panel loop (poll(2), no tick).
    wake: Waker,
}

/// Handle the panel loop polls; the worker owns one session-bus
/// connection for every menu call.
pub struct MenuHandle {
    tx: Sender<MenuRequest>,
    shared: Arc<MenuShared>,
    rx: Receiver<String>,
}

enum MenuRequest {
    Fetch { generation: u64, anchor: MenuAnchor },
    Activate { anchor: MenuAnchor, id: i32 },
}

impl MenuHandle {
    /// Non-blocking drain of queued log lines (MENU_* tokens).
    pub fn drain_log(&self) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(line) = self.rx.try_recv() {
            out.push(line);
        }
        out
    }

    /// Latest completed fetch, if any.
    pub fn take_result(&self) -> Option<(u64, Result<Vec<MenuItem>, String>)> {
        self.shared.done.lock().unwrap().take()
    }

    pub fn request_fetch(&self, generation: u64, anchor: MenuAnchor) {
        let _ = self.tx.send(MenuRequest::Fetch { generation, anchor });
    }

    pub fn request_activate(&self, anchor: MenuAnchor, id: i32) {
        let _ = self.tx.send(MenuRequest::Activate { anchor, id });
    }
}

/// Start the menu worker. Never fails: no session bus degrades to a
/// MENU_DISABLED log line and requests are dropped.
pub fn spawn(wake: Waker) -> MenuHandle {
    let (tx, rx) = channel();
    let (log_tx, log_rx) = channel();
    let shared = Arc::new(MenuShared {
        done: Mutex::new(None),
        dirty: AtomicBool::new(false),
        wake,
    });
    let worker_shared = shared.clone();
    std::thread::spawn(move || run(rx, log_tx, worker_shared));
    MenuHandle {
        tx,
        shared,
        rx: log_rx,
    }
}

fn run(rx: Receiver<MenuRequest>, log: Sender<String>, shared: Arc<MenuShared>) {
    // D1 route A: zbus' tokio backend spawns through `tokio::spawn`.
    let _rt = crate::dbus_rt::enter();
    let conn = match Connection::session() {
        Ok(conn) => conn,
        Err(_) => {
            let _ = log.send("MENU_DISABLED reason=no-session-bus".to_string());
            // Drain requests so senders never block.
            for _ in rx {}
            return;
        }
    };
    for req in rx {
        match req {
            MenuRequest::Fetch { generation, anchor } => {
                let result = fetch_layout(&conn, &anchor);
                match &result {
                    Ok(items) => {
                        let _ = log.send(format!("MENU_OPENED n={}", items.len()));
                    }
                    Err(e) => {
                        let _ = log.send(format!("MENU_OPEN_FAILED reason={e}"));
                    }
                }
                *shared.done.lock().unwrap() = Some((generation, result));
                shared.dirty.store(true, Ordering::SeqCst);
            }
            MenuRequest::Activate { anchor, id } => {
                activate(&conn, &anchor, id);
                let _ = log.send(format!("MENU_ACTIVATED id={id}"));
            }
        }
        shared.wake.wake();
    }
}

/// Spec-compliant wire layout tuple `(ia{sv}av)` returned by real
/// `com.canonical.dbusmenu.GetLayout` implementations (CopyQ, Qt, GTK, fcitx5).
type WireLayoutTuple = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

/// AboutToShow(0) + GetLayout(parentId=0, depth=2, all properties) → parsed top rows.
fn fetch_layout(conn: &Connection, anchor: &MenuAnchor) -> Result<Vec<MenuItem>, String> {
    let (bus_name, path) = anchor;
    let path: ObjectPath<'_> =
        ObjectPath::try_from(path.as_str()).map_err(|e| format!("menu-path {e}"))?;
    let proxy = zbus::blocking::Proxy::new(conn, bus_name.as_str(), path, DBUSMENU_IFACE)
        .map_err(|e| format!("menu-proxy {e}"))?;
    // Notify dynamic menus (e.g. CopyQ clipboard history) to refresh before querying layout.
    let _: zbus::Result<_> = proxy.call_method("AboutToShow", &(0i32));
    let msg = proxy
        .call_method("GetLayout", &(0i32, 2i32, Vec::<&str>::new()))
        .map_err(|e| format!("get-layout {e}"))?;
    let body = msg.body();
    // Standard DBusMenu wire signature is `u(ia{sv}av)` (tuple struct, NOT variant).
    if let Ok((_, (_, _, children))) = body.deserialize::<(u32, WireLayoutTuple)>() {
        return Ok(parse_owned_children(&children));
    }
    // Backwards-compatible fallback for mocks returning `uv`.
    let (_, layout): (u32, Value<'_>) =
        body.deserialize().map_err(|e| format!("layout-body {e}"))?;
    parse_layout_root(&layout).ok_or_else(|| "layout-shape".to_string())
}

/// Parse owned `av` children from a standard `u(ia{sv}av)` DBusMenu root.
pub fn parse_owned_children(children: &[OwnedValue]) -> Vec<MenuItem> {
    children
        .iter()
        .filter_map(|child| {
            let v: &Value<'_> = child;
            let inner = match v {
                Value::Value(b) => b.as_ref(),
                other => other,
            };
            parse_row(inner)
        })
        .collect()
}

/// AboutToShow + Event("clicked"): fire-and-forget activation.
fn activate(conn: &Connection, anchor: &MenuAnchor, id: i32) {
    let (bus_name, path) = anchor;
    let Ok(path) = ObjectPath::try_from(path.as_str()) else {
        return;
    };
    let Ok(proxy) = zbus::blocking::Proxy::new(conn, bus_name.as_str(), path, DBUSMENU_IFACE)
    else {
        return;
    };
    let _: zbus::Result<_> = proxy.call_method("AboutToShow", &(id));
    let _: zbus::Result<_> = proxy.call_method("Event", &(id, "clicked", Value::new(0u32), 0u32));
}

/// Root layout item `(ia{sv}av)` -> its children as rows.
pub fn parse_layout_root(root: &Value<'_>) -> Option<Vec<MenuItem>> {
    let Value::Structure(structure) = root else {
        return None;
    };
    let fields = structure.fields();
    let children = match fields.get(2)? {
        Value::Array(array) => array.inner(),
        _ => return None,
    };
    Some(
        children
            .iter()
            .map(|child| match child {
                Value::Value(inner) => inner.as_ref(),
                child => child,
            })
            .filter_map(parse_row)
            .collect(),
    )
}

/// Clean GTK/Qt DBusMenu mnemonic underscores (`_1.` -> `1.`, `显示(_S)` -> `显示(S)`, `__` -> `_`).
pub fn clean_mnemonic_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if let Some(&next) = chars.peek() {
                if next == '_' {
                    out.push('_');
                    chars.next();
                } else {
                    // Single underscore marks keyboard accelerator; drop the underscore.
                    continue;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// One row from an item: separators (type=separator), hidden (`visible=false`)
/// and label-less entries are dropped.
fn parse_row(value: &Value<'_>) -> Option<MenuItem> {
    let Value::Structure(structure) = value else {
        return None;
    };
    let fields = structure.fields();
    let id = match fields.first()? {
        Value::I32(id) => *id,
        _ => return None,
    };
    let mut label = None;
    let mut enabled = true;
    let mut visible = true;
    let mut separator = false;
    if let Some(Value::Dict(dict)) = fields.get(1) {
        for (key, val) in dict.iter() {
            let val = match val {
                Value::Value(inner) => inner.as_ref(),
                val => val,
            };
            let Value::Str(key) = key else { continue };
            match key.as_str() {
                "label" => {
                    if let Value::Str(s) = val {
                        label = Some(clean_mnemonic_label(s.as_str()));
                    }
                }
                "enabled" => {
                    if let Value::Bool(b) = val {
                        enabled = *b;
                    }
                }
                "visible" => {
                    if let Value::Bool(b) = val {
                        visible = *b;
                    }
                }
                "type" => {
                    if let Value::Str(t) = val {
                        separator = t == "separator";
                    }
                }
                _ => {}
            }
        }
    }
    if separator || !visible {
        return None;
    }
    let label = label?.trim().to_string();
    if label.is_empty() {
        return None;
    }
    Some(MenuItem { id, label, enabled })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{Dict, Signature};

    /// Build the `(ia{sv}av)` value the same way the wire format nests
    /// it: structure of (id, dict, array-of-variant).
    fn layout_item(
        id: i32,
        props: Vec<(String, Value<'static>)>,
        children: Vec<Value<'static>>,
    ) -> Value<'static> {
        let mut dict = Dict::new(
            &Signature::try_from("s").unwrap(),
            &Signature::try_from("v").unwrap(),
        );
        for (k, v) in props {
            dict.append(Value::new(k), Value::new(v)).unwrap();
        }
        let child_array = Value::Array({
            let mut a = zbus::zvariant::Array::new(&Signature::try_from("v").unwrap());
            for c in children {
                a.append(Value::new(c)).unwrap();
            }
            a
        });
        let structure = zbus::zvariant::StructureBuilder::new()
            .add_field(id)
            .append_field(Value::Dict(dict))
            .append_field(child_array)
            .build()
            .unwrap();
        Value::Structure(structure)
    }

    #[test]
    fn parses_children_labels_and_enabled() {
        let root = layout_item(
            0,
            vec![("children-display".into(), Value::new("submenu"))],
            vec![
                layout_item(1, vec![("label".into(), Value::new("OPEN"))], vec![]),
                layout_item(
                    2,
                    vec![
                        ("label".into(), Value::new("NOPE")),
                        ("enabled".into(), Value::new(false)),
                    ],
                    vec![],
                ),
                layout_item(3, vec![("type".into(), Value::new("separator"))], vec![]),
            ],
        );
        let rows = parse_layout_root(&root).unwrap();
        assert_eq!(
            rows,
            vec![
                MenuItem {
                    id: 1,
                    label: "OPEN".into(),
                    enabled: true
                },
                MenuItem {
                    id: 2,
                    label: "NOPE".into(),
                    enabled: false
                },
            ]
        );
    }

    #[test]
    fn rejects_non_structures() {
        assert!(parse_layout_root(&Value::new(7u32)).is_none());
    }

    #[test]
    fn skips_items_without_labels() {
        let root = layout_item(
            0,
            vec![],
            vec![layout_item(
                5,
                vec![("icon".into(), Value::new("x"))],
                vec![],
            )],
        );
        assert!(parse_layout_root(&root).unwrap().is_empty());
    }

    #[test]
    fn filters_invisible_items_and_cleans_mnemonics() {
        let root = layout_item(
            0,
            vec![("children-display".into(), Value::new("submenu"))],
            vec![
                layout_item(
                    20,
                    vec![
                        ("label".into(), Value::new("输入文字进行搜索")),
                        ("visible".into(), Value::new(false)),
                    ],
                    vec![],
                ),
                layout_item(
                    22,
                    vec![("label".into(), Value::new("_1. 剪贴板项"))],
                    vec![],
                ),
                layout_item(
                    3,
                    vec![("label".into(), Value::new("显示/隐藏(_S)"))],
                    vec![],
                ),
                layout_item(
                    4,
                    vec![("label".into(), Value::new("a__b"))],
                    vec![],
                ),
            ],
        );
        let rows = parse_layout_root(&root).unwrap();
        assert_eq!(
            rows,
            vec![
                MenuItem {
                    id: 22,
                    label: "1. 剪贴板项".into(),
                    enabled: true
                },
                MenuItem {
                    id: 3,
                    label: "显示/隐藏(S)".into(),
                    enabled: true
                },
                MenuItem {
                    id: 4,
                    label: "a_b".into(),
                    enabled: true
                },
            ]
        );
    }
}
