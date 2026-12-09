//! SNI Watcher + Host session-bus glue (T4.3, plan §4 tray row).
//!
//! One worker thread owns a `zbus::blocking::Connection` and the role
//! decision: own `org.kde.StatusNotifierWatcher` (DoNotQueue — a taken
//! name is never grabbed, plan: "不抢名"), or bind this panel's Host to
//! the existing Watcher. The pure table lives in `sni_model.rs`; the
//! panel loop polls [`SniHandle`] for tray chips, log lines and dirty
//! flags, mirroring the tasklist glue. If the external Watcher dies, the
//! Host takes the name over with the bounded reactivation backoff from
//! `lifecycle.rs` (scenario ④ of the M2 acceptance).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use zbus::blocking::Connection;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::Value;

use crate::lifecycle::reactivate_delay;
use crate::sni_model::{
    parse_service, SniItem, SniModel, ITEM_DEFAULT_PATH, ITEM_IFACE, WATCHER_NAME, WATCHER_PATH,
};
use crate::wake::Waker;

/// Handle the panel loop polls. Cheap to keep alive; the thread ends with
/// the process.
pub struct SniHandle {
    rx: Receiver<String>,
    dirty: Arc<AtomicBool>,
    model: Arc<Mutex<SniModel>>,
}

/// Rich SNI tray entry for the frosted-glass panel (with icon name & full label).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayEntry {
    pub label: String,
    pub icon_name: String,
    pub menu: Option<crate::menu_model::MenuAnchor>,
}

impl SniHandle {
    /// Non-blocking drain of queued log lines.
    pub fn drain_log(&self) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(line) = self.rx.try_recv() {
            out.push(line);
        }
        out
    }

    /// Consume the redraw request.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::SeqCst)
    }

    #[allow(dead_code, reason = "legacy ASCII tray view retained for parity")]
    pub fn tray_chips(&self) -> Vec<String> {
        self.model.lock().unwrap().chips()
    }

    /// Rich SNI tray entries (full title/id + icon_name + DBusMenu anchor).
    pub fn tray_entries(&self) -> Vec<TrayEntry> {
        self.model
            .lock()
            .unwrap()
            .items()
            .iter()
            .map(|i| {
                let label = if !i.title.trim().is_empty() {
                    i.title.trim().to_string()
                } else if !i.id.trim().is_empty() {
                    i.id.trim().to_string()
                } else {
                    i.bus_name.clone()
                };
                TrayEntry {
                    label,
                    icon_name: i.icon_name.clone(),
                    menu: i.menu.as_ref().map(|p| (i.bus_name.clone(), p.clone())),
                }
            })
            .collect()
    }

    /// Tray chips paired with their DBusMenu anchors, in the same
    /// order `tray_chips()` renders (T4.4): (chip, Some((bus, path)))
    /// per item, `None` menu path when the item advertises no menu.
    /// Chips that cannot render are pre-filtered so indexes align with
    /// `render::tray_layout` survivors (a prefix of this list).
    #[allow(dead_code, reason = "retained for compatibility")]
    pub fn tray_with_menus(&self) -> Vec<(String, Option<crate::menu_model::MenuAnchor>)> {
        self.model
            .lock()
            .unwrap()
            .items()
            .iter()
            .filter(|i| crate::render::chip_renderable(&i.chip()))
            .map(|i| {
                (
                    i.chip(),
                    i.menu.as_ref().map(|p| (i.bus_name.clone(), p.clone())),
                )
            })
            .collect()
    }
}

/// Start the SNI worker. Never fails: every problem degrades to a log
/// line (the `SINGLETON_DISABLED` philosophy).
pub fn spawn(wake: Waker) -> SniHandle {
    let (tx, rx) = channel();
    let model = Arc::new(Mutex::new(SniModel::default()));
    let dirty = Arc::new(AtomicBool::new(false));
    let handle = SniHandle {
        rx,
        dirty: dirty.clone(),
        model: model.clone(),
    };
    std::thread::spawn(move || run(tx, model, dirty, wake));
    handle
}

struct Shared {
    tx: Sender<String>,
    model: Arc<Mutex<SniModel>>,
    dirty: Arc<AtomicBool>,
    host_registered: Arc<AtomicBool>,
    is_watcher: Arc<AtomicBool>,
    /// T6.5: every publication wakes the panel loop (it sleeps in poll(2)
    /// on the Wayland socket, not on a 50 ms tick).
    wake: Waker,
}

impl Shared {
    fn log(&self, line: String) {
        let _ = self.tx.send(line);
        self.wake.wake();
    }

    /// Request a repaint and wake the loop for it.
    fn touch(&self) {
        self.dirty.store(true, Ordering::SeqCst);
        self.wake.wake();
    }

    /// Insert an item (dedup by name+path) and announce it.
    fn item_registered(&self, bus_name: String, path: String) -> bool {
        let (changed, n) = {
            let mut model = self.model.lock().unwrap();
            let changed = model.upsert(SniItem {
                bus_name,
                path,
                ..SniItem::default()
            });
            (changed, model.len())
        };
        if changed {
            self.touch();
            self.log(format!("SNI_ITEM_ADDED n={n}"));
        }
        changed
    }

    fn item_removed(&self, bus_name: &str, path: &str) -> bool {
        let removed = {
            let mut model = self.model.lock().unwrap();
            model.remove(bus_name, path)
        };
        if removed {
            self.touch();
            self.log(format!("SNI_ITEM_REMOVED name={bus_name}"));
        }
        removed
    }

    fn owner_vanished(&self, bus_name: &str) -> usize {
        let removed = {
            let mut model = self.model.lock().unwrap();
            model.remove_by_bus_name(bus_name)
        };
        if !removed.is_empty() {
            self.touch();
            self.log(format!(
                "SNI_ITEM_REMOVED name={bus_name} paths={}",
                removed.len()
            ));
        }
        removed.len()
    }
}

/// Best-effort display refresh (Id/Title/IconName/Menu) on a detached
/// thread: a hung item can delay its own chip label, never the tray.
fn refresh_display(conn: &Connection, shared: Arc<Shared>, bus_name: String, path: String) {
    let conn = conn.clone();
    std::thread::spawn(move || {
        let _rt = crate::dbus_rt::enter();
        let props = zbus::blocking::Proxy::new(
            &conn,
            bus_name.as_str(),
            path.as_str(),
            "org.freedesktop.DBus.Properties",
        );
        let Ok(props) = props else { return };
        let get = |prop: &str| -> Option<String> {
            let msg = props.call_method("Get", &(ITEM_IFACE, prop)).ok()?;
            let body = msg.body();
            let value: Value = body.deserialize().ok()?;
            match value {
                Value::Str(s) => Some(s.to_string()),
                Value::ObjectPath(p) => Some(p.to_string()),
                _ => None,
            }
        };
        let id = get("Id");
        let title = get("Title");
        let icon = get("IconName");
        let menu = get("Menu");
        let changed = {
            let mut model = shared.model.lock().unwrap();
            model.patch_display(
                &bus_name,
                &path,
                id.clone().unwrap_or_default(),
                title.unwrap_or_default(),
                icon.unwrap_or_default(),
                menu,
            )
        };
        if changed {
            shared.touch();
            if let Some(id) = id {
                shared.log(format!("SNI_ITEM_DISPLAY id={id}"));
            }
        }
    });
}

/// The Watcher service (watcher mode).
struct WatcherIface {
    shared: Arc<Shared>,
    conn: Connection,
}

#[zbus::interface(interface = "org.kde.StatusNotifierWatcher")]
impl WatcherIface {
    async fn register_status_notifier_item(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        service: &str,
    ) -> zbus::fdo::Result<()> {
        let (bus_name, path) = parse_service(service)
            .map_err(|e| zbus::fdo::Error::InvalidArgs(format!("service: {e}")))?;
        let known = self.shared.item_registered(bus_name.clone(), path.clone());
        let _ = known;
        refresh_display(&self.conn, self.shared.clone(), bus_name, path.clone());
        // The model guard must drop before the await: the future has to
        // be Send, and MutexGuard is not.
        let registered = self
            .shared
            .model
            .lock()
            .unwrap()
            .registered_strings()
            .into_iter()
            .find(|s| s.starts_with(service))
            .unwrap_or_default();
        let _ = emitter.status_notifier_item_registered(&registered).await;
        Ok(())
    }

    fn register_status_notifier_host(&self, service: &str) {
        self.shared.host_registered.store(true, Ordering::SeqCst);
        self.shared.log(format!("SNI_HOST_REGISTERED by={service}"));
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        self.shared.host_registered.load(Ordering::SeqCst)
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.shared.model.lock().unwrap().registered_strings()
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(
        _emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        _emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;
}

/// Announce an unregistration to hosts (watcher mode only).
fn emit_unregistered(conn: &Connection, service: &str) {
    if let Ok(iface_ref) = conn
        .object_server()
        .interface::<_, WatcherIface>(WATCHER_PATH)
    {
        let emitter = iface_ref.signal_emitter().clone();
        let _ = zbus::block_on(emitter.status_notifier_item_unregistered(service));
    }
}

/// Watch `NameOwnerChanged` forever; drives item reaping and (in host
/// mode) Watcher-death takeover with the bounded backoff.
fn monitor_names(conn: &Connection, shared: Arc<Shared>) {
    let dbus = zbus::blocking::Proxy::new(
        conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .expect("Names proxy");
    let it = match dbus.receive_signal("NameOwnerChanged") {
        Ok(it) => it,
        Err(e) => {
            shared.log(format!("SNI_DISABLED reason=name-monitor {e}"));
            return;
        }
    };
    for msg in it {
        let Ok((name, _old, new)) = msg.body().deserialize::<(String, String, String)>() else {
            continue;
        };
        if shared.is_watcher.load(Ordering::SeqCst) {
            if new.is_empty() {
                let removed = shared.owner_vanished(&name);
                if removed > 0 {
                    // One Unregistered per vanished path (SNI semantics).
                    let strings = vec![name.clone(); removed];
                    for _ in strings {
                        emit_unregistered(conn, &name);
                    }
                }
            }
        } else if name == WATCHER_NAME {
            if new.is_empty() {
                takeover(conn, &shared);
            } else {
                shared.log(format!("SNI_WATCHER_REBOUND owner={new}"));
                bind_host_to_watcher(conn, &shared);
            }
        }
    }
}

/// Try to become the Watcher after the old one died: bounded backoff,
/// then visible give-up (never spin).
fn takeover(conn: &Connection, shared: &Arc<Shared>) {
    shared.log("SNI_WATCHER_LOST".to_string());
    for attempt in 0u32.. {
        let Some(delay) = reactivate_delay(attempt) else {
            shared.log("SNI_WATCHER_GAVE_UP".to_string());
            return;
        };
        std::thread::sleep(delay);
        if become_watcher(conn, shared) {
            shared.log("SNI_WATCHER_TAKEOVER".to_string());
            return;
        }
    }
}

/// Export the interface and (re)request the Watcher name, DoNotQueue.
fn become_watcher(conn: &Connection, shared: &Arc<Shared>) -> bool {
    let iface = WatcherIface {
        shared: shared.clone(),
        conn: conn.clone(),
    };
    if let Err(e) = conn.object_server().at(WATCHER_PATH, iface) {
        shared.log(format!("SNI_DISABLED reason=export {e}"));
        return false;
    }
    let flags = zbus::fdo::RequestNameFlags::DoNotQueue;
    match conn.request_name_with_flags(WATCHER_NAME, flags.into()) {
        Ok(zbus::fdo::RequestNameReply::PrimaryOwner)
        | Ok(zbus::fdo::RequestNameReply::AlreadyOwner) => {
            shared.is_watcher.store(true, Ordering::SeqCst);
            // We are our own host.
            shared.host_registered.store(true, Ordering::SeqCst);
            true
        }
        _ => false,
    }
}

/// Host mode: subscribe to the external Watcher's signals and register us.
fn bind_host_to_watcher(conn: &Connection, shared: &Arc<Shared>) {
    let proxy = zbus::blocking::Proxy::new(
        conn,
        WATCHER_NAME,
        WATCHER_PATH,
        "org.kde.StatusNotifierWatcher",
    );
    let Ok(proxy) = proxy else { return };
    if let Ok(items) = proxy.get_property::<Vec<String>>("RegisteredStatusNotifierItems") {
        for s in items {
            if let Ok((name, path)) = parse_service(&s) {
                if shared.item_registered(name.clone(), path.clone()) {
                    refresh_display(conn, shared.clone(), name, path);
                }
            }
        }
    }
    let host_name = format!("org.m0.tray.{}", std::process::id());
    if proxy
        .call_method("RegisterStatusNotifierHost", &(host_name.as_str()))
        .is_ok()
    {
        shared.host_registered.store(true, Ordering::SeqCst);
    }
    spawn_watcher_signal_watcher(conn, shared.clone(), "StatusNotifierItemRegistered", true);
    spawn_watcher_signal_watcher(
        conn,
        shared.clone(),
        "StatusNotifierItemUnregistered",
        false,
    );
}

fn spawn_watcher_signal_watcher(
    conn: &Connection,
    shared: Arc<Shared>,
    signal: &'static str,
    added: bool,
) {
    let proxy = zbus::blocking::Proxy::new(
        conn,
        WATCHER_NAME,
        WATCHER_PATH,
        "org.kde.StatusNotifierWatcher",
    )
    .expect("watcher proxy");
    let it = match proxy.receive_signal(signal) {
        Ok(it) => it,
        Err(_) => return,
    };
    let conn = conn.clone();
    std::thread::spawn(move || {
        let _rt = crate::dbus_rt::enter();
        for msg in it {
            let Ok(service) = msg.body().deserialize::<String>() else {
                continue;
            };
            let Ok((name, path)) = parse_service(&service) else {
                continue;
            };
            if added {
                if shared.item_registered(name.clone(), path.clone()) {
                    refresh_display(&conn, shared.clone(), name, path);
                }
            } else {
                shared.item_removed(&name, &path);
            }
        }
    });
}

fn run(tx: Sender<String>, model: Arc<Mutex<SniModel>>, dirty: Arc<AtomicBool>, wake: Waker) {
    // D1 route A: zbus' tokio backend spawns through `tokio::spawn`.
    let _rt = crate::dbus_rt::enter();
    let shared = Arc::new(Shared {
        tx,
        model,
        dirty,
        host_registered: Arc::new(AtomicBool::new(false)),
        is_watcher: Arc::new(AtomicBool::new(false)),
        wake,
    });
    let conn = match Connection::session() {
        Ok(conn) => conn,
        Err(_) => {
            shared.log("SNI_DISABLED reason=no-session-bus".to_string());
            return;
        }
    };
    if become_watcher(&conn, &shared) {
        shared.log(format!("SNI_WATCHER_OK name={WATCHER_NAME} host=self"));
    } else {
        shared.log("SNI_WATCHER_TAKEN".to_string());
        bind_host_to_watcher(&conn, &shared);
    }
    monitor_names(&conn, shared);
    // Unreachable while the bus lives; keep the connection alive after.
    loop {
        std::thread::park();
    }
}

/// Path used by tests / the T4.4 tray to reach the model's menu anchors.
#[allow(dead_code, reason = "wired into the pointer path by T4.4 tray menus")]
pub fn menu_path_of(item: &SniItem) -> Option<&str> {
    item.menu.as_deref().filter(|m| !m.is_empty())
}

/// Re-export for the harness doc: default item path constant.
#[allow(dead_code, reason = "asserted by the T4.4 DBusMenu mock")]
pub const DEFAULT_ITEM_PATH: &str = ITEM_DEFAULT_PATH;
