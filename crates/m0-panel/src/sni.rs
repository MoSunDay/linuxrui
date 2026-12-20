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

use glass_ui::icons::RgbaIcon;
use zbus::blocking::Connection;
use zbus::object_server::SignalEmitter;

use crate::lifecycle::reactivate_delay;
use crate::sni_attention::now_ms;
use crate::sni_model::{
    filter_existing_sni_names, parse_service, parse_service_with_sender, SniItem, SniModel,
    SniStatus, ITEM_DEFAULT_PATH, ITEM_IFACE, WATCHER_NAME, WATCHER_PATH,
};
use crate::sni_props;
use crate::sni_sync::{self, RefreshMask, RefreshQueue};
use crate::wake::Waker;

/// Activation command dispatched asynchronously to the SNI worker thread.
enum SniAction {
    Activate {
        bus_name: String,
        path: String,
        x: i32,
        y: i32,
        fallback_menu: Option<(crate::menu_model::MenuAnchor, u32)>,
    },
    SecondaryActivate {
        bus_name: String,
        path: String,
        x: i32,
        y: i32,
    },
}

/// Handle the panel loop polls. Cheap to keep alive; the thread ends with
/// the process.
pub struct SniHandle {
    rx: Receiver<String>,
    cmd_tx: Sender<SniAction>,
    fallback_menu: Arc<Mutex<Option<(crate::menu_model::MenuAnchor, u32)>>>,
    dirty: Arc<AtomicBool>,
    model: Arc<Mutex<SniModel>>,
}

/// Rich SNI tray entry for the frosted-glass panel (with icon name, pixmap,
/// attention/overlay icons, status, latched blink, & full label).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayEntry {
    pub bus_name: String,
    pub path: String,
    pub id: String,
    pub label: String,
    pub status: SniStatus,
    pub latched_attention: bool,
    pub icon_name: String,
    pub icon_pixmap: Option<Arc<RgbaIcon>>,
    pub fallback_icon_name: String,
    pub fallback_icon_pixmap: Option<Arc<RgbaIcon>>,
    pub attention_icon_name: String,
    pub attention_icon_pixmap: Option<Arc<RgbaIcon>>,
    pub overlay_icon_name: String,
    pub overlay_icon_pixmap: Option<Arc<RgbaIcon>>,
    pub had_icon: bool,
    pub item_is_menu: bool,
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

    /// Take a pending DBusMenu fallback queued when `SNI.Activate()` failed.
    pub fn take_fallback_menu(&self) -> Option<(crate::menu_model::MenuAnchor, u32)> {
        self.fallback_menu.lock().unwrap().take()
    }

    /// Invoke `org.kde.StatusNotifierItem.Activate(x, y)` asynchronously on the SNI worker.
    /// If the item rejects `Activate`, falls back to opening `fallback_menu` when present.
    pub fn request_activate(
        &self,
        bus_name: String,
        path: String,
        x: i32,
        y: i32,
        fallback_menu: Option<(crate::menu_model::MenuAnchor, u32)>,
    ) {
        let _ = self.cmd_tx.send(SniAction::Activate {
            bus_name,
            path,
            x,
            y,
            fallback_menu,
        });
    }

    /// Invoke `org.kde.StatusNotifierItem.SecondaryActivate(x, y)` (middle-click).
    #[allow(dead_code)]
    pub fn request_secondary_activate(&self, bus_name: String, path: String, x: i32, y: i32) {
        let _ = self.cmd_tx.send(SniAction::SecondaryActivate {
            bus_name,
            path,
            x,
            y,
        });
    }

    #[allow(dead_code, reason = "legacy ASCII tray view retained for parity")]
    pub fn tray_chips(&self) -> Vec<String> {
        self.model.lock().unwrap().chips()
    }

    /// True when any visible tray item currently requests or latches attention.
    pub fn has_attention_item(&self) -> bool {
        self.model.lock().unwrap().has_attention_item()
    }

    /// Sync focused toplevel windows and clear latched blinking for any matching app.
    pub fn sync_active_windows(&self, active: Vec<(String, String)>) -> bool {
        self.model
            .lock()
            .unwrap()
            .sync_active_windows(active, now_ms())
    }

    /// Clear latched blinking for a tray item after the user clicks it.
    pub fn clear_attention(&self, bus_name: &str, path: &str) -> bool {
        self.model
            .lock()
            .unwrap()
            .clear_attention(bus_name, path, now_ms())
    }

    /// Latch continuous blinking when a desktop notification arrives for a background tray app.
    pub fn notify_app_message(
        &self,
        app_name: &str,
        app_icon: &str,
        desktop_entry: Option<&str>,
    ) -> bool {
        self.model
            .lock()
            .unwrap()
            .latch_matching_app(app_name, app_icon, desktop_entry)
    }

    /// Rich SNI tray entries (full title/id + icon_name/pixmap + attention/overlay + ItemIsMenu + DBusMenu anchor),
    /// filtering out redundant OS/system applets already served natively by right-side panel pills.
    pub fn tray_entries(&self) -> Vec<TrayEntry> {
        self.model
            .lock()
            .unwrap()
            .items()
            .iter()
            .filter(|i| !SniModel::is_redundant_system_item(i))
            .map(|i| {
                let label = if !i.title.trim().is_empty() {
                    i.title.trim().to_string()
                } else if !i.id.trim().is_empty() {
                    i.id.trim().to_string()
                } else {
                    i.bus_name.clone()
                };
                TrayEntry {
                    bus_name: i.bus_name.clone(),
                    path: i.path.clone(),
                    id: i.id.clone(),
                    label,
                    status: i.status,
                    latched_attention: i.latched_attention,
                    icon_name: i.icon_name.clone(),
                    icon_pixmap: i.icon_pixmap.clone(),
                    fallback_icon_name: i.last_visible_icon_name.clone(),
                    fallback_icon_pixmap: i.last_visible_icon_pixmap.clone(),
                    attention_icon_name: i.attention_icon_name.clone(),
                    attention_icon_pixmap: i.attention_icon_pixmap.clone(),
                    overlay_icon_name: i.overlay_icon_name.clone(),
                    overlay_icon_pixmap: i.overlay_icon_pixmap.clone(),
                    had_icon: i.had_icon,
                    item_is_menu: i.item_is_menu,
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
    let (cmd_tx, cmd_rx) = channel();
    let model = Arc::new(Mutex::new(SniModel::default()));
    let dirty = Arc::new(AtomicBool::new(false));
    let fallback_menu = Arc::new(Mutex::new(None));
    let handle = SniHandle {
        rx,
        cmd_tx,
        fallback_menu: fallback_menu.clone(),
        dirty: dirty.clone(),
        model: model.clone(),
    };
    let act_tx = tx.clone();
    let act_wake = wake.clone();
    std::thread::spawn(move || run_actions(cmd_rx, act_tx, fallback_menu, act_wake));
    std::thread::spawn(move || run(tx, model, dirty, wake));
    handle
}

fn run_actions(
    cmd_rx: Receiver<SniAction>,
    log: Sender<String>,
    fallback_menu: Arc<Mutex<Option<(crate::menu_model::MenuAnchor, u32)>>>,
    wake: Waker,
) {
    let _rt = crate::dbus_rt::enter();
    let Ok(conn) = Connection::session() else {
        for _ in cmd_rx {}
        return;
    };
    for cmd in cmd_rx {
        match cmd {
            SniAction::Activate {
                bus_name,
                path,
                x,
                y,
                fallback_menu: fb,
            } => {
                let res = conn.call_method(
                    Some(bus_name.as_str()),
                    path.as_str(),
                    Some(ITEM_IFACE),
                    "Activate",
                    &(x, y),
                );
                match res {
                    Ok(_) => {
                        let _ = log.send(format!("SNI_ACTIVATED bus={bus_name}"));
                    }
                    Err(e) => {
                        let _ = log.send(format!("SNI_ACTIVATE_FALLBACK bus={bus_name} err={e}"));
                        if let Some(menu_req) = fb {
                            *fallback_menu.lock().unwrap() = Some(menu_req);
                        }
                    }
                }
                wake.wake();
            }
            SniAction::SecondaryActivate {
                bus_name,
                path,
                x,
                y,
            } => {
                let _ = conn.call_method(
                    Some(bus_name.as_str()),
                    path.as_str(),
                    Some(ITEM_IFACE),
                    "SecondaryActivate",
                    &(x, y),
                );
            }
        }
    }
}

pub(crate) struct Shared {
    tx: Sender<String>,
    pub(crate) model: Arc<Mutex<SniModel>>,
    pub(crate) queue: RefreshQueue,
    dirty: Arc<AtomicBool>,
    host_registered: Arc<AtomicBool>,
    is_watcher: Arc<AtomicBool>,
    watcher_signals_started: Arc<AtomicBool>,
    /// T6.5: every publication wakes the panel loop (it sleeps in poll(2)
    /// on the Wayland socket, not on a 50 ms tick).
    wake: Waker,
}

impl Shared {
    pub(crate) fn log(&self, line: String) {
        let _ = self.tx.send(line);
        self.wake.wake();
    }

    /// Request a repaint and wake the loop for it.
    pub(crate) fn touch(&self) {
        self.dirty.store(true, Ordering::SeqCst);
        self.wake.wake();
    }

    /// Insert an item (dedup by name+path or unique_owner+path, preserving display
    /// on re-register) and announce it. Returns `(added, canonical_bus_name)`.
    fn item_registered(
        &self,
        bus_name: String,
        path: String,
        unique_name: Option<String>,
    ) -> (bool, String) {
        let (added, canonical, n) = {
            let mut model = self.model.lock().unwrap();
            let (added, canonical) = model.register_canonical(bus_name, path, unique_name);
            (added, canonical, model.len())
        };
        if added {
            self.touch();
            self.log(format!("SNI_ITEM_ADDED n={n}"));
        }
        (added, canonical)
    }

    fn owner_changed(&self, bus_name: &str, unique_name: &str) {
        let _ = self
            .model
            .lock()
            .unwrap()
            .update_unique_name(bus_name, unique_name);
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

    fn owner_vanished(&self, bus_name: &str) -> Vec<String> {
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
        removed
    }
}

/// The Watcher service (watcher mode).
struct WatcherIface {
    shared: Arc<Shared>,
}

#[zbus::interface(interface = "org.kde.StatusNotifierWatcher")]
impl WatcherIface {
    async fn register_status_notifier_item(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        service: &str,
    ) -> zbus::fdo::Result<()> {
        let sender = header.sender().map(|s| s.as_str());
        let (bus_name, path) = parse_service_with_sender(service, sender)
            .map_err(|e| zbus::fdo::Error::InvalidArgs(format!("service: {e}")))?;
        let unique = if bus_name.starts_with(':') {
            Some(bus_name.clone())
        } else {
            sender.map(str::to_string)
        };
        let (_added, canonical) = self.shared.item_registered(bus_name, path.clone(), unique);
        self.shared
            .queue
            .enqueue(canonical.clone(), path.clone(), RefreshMask::ALL);
        // The model guard must drop before the await: the future has to
        // be Send, and MutexGuard is not.
        let registered = self
            .shared
            .model
            .lock()
            .unwrap()
            .items()
            .iter()
            .find(|i| i.bus_name == canonical && i.path == path)
            .map(|i| i.registered_string())
            .unwrap_or(canonical);
        let _ = emitter.status_notifier_item_registered(&registered).await;
        Ok(())
    }

    async fn register_status_notifier_host(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        service: &str,
    ) {
        self.shared.host_registered.store(true, Ordering::SeqCst);
        self.shared.log(format!("SNI_HOST_REGISTERED by={service}"));
        let _ = emitter.status_notifier_host_registered().await;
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

    #[zbus(signal)]
    async fn status_notifier_host_registered(_emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Announce a newly adopted registration to hosts (watcher mode only).
fn emit_registered(conn: &Connection, service: &str) {
    if let Ok(iface_ref) = conn
        .object_server()
        .interface::<_, WatcherIface>(WATCHER_PATH)
    {
        let emitter = iface_ref.signal_emitter().clone();
        let _ = zbus::block_on(emitter.status_notifier_item_registered(service));
    }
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

/// Announce host availability so running SNI items (e.g. Qt QDBusTrayIcon) re-register.
fn emit_host_registered(conn: &Connection) {
    if let Ok(iface_ref) = conn
        .object_server()
        .interface::<_, WatcherIface>(WATCHER_PATH)
    {
        let emitter = iface_ref.signal_emitter().clone();
        let _ = zbus::block_on(emitter.status_notifier_host_registered());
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
        if !new.is_empty() {
            shared.owner_changed(&name, &new);
        }
        if shared.is_watcher.load(Ordering::SeqCst) {
            if new.is_empty() {
                let removed = shared.owner_vanished(&name);
                for registered in &removed {
                    emit_unregistered(conn, registered);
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
    };
    if let Err(e) = conn.object_server().at(WATCHER_PATH, iface) {
        shared.log(format!("SNI_DISABLED reason=export {e}"));
        return false;
    }
    let flags = zbus::fdo::RequestNameFlags::DoNotQueue;
    // Publish host_registered before claiming the well-known name so items reacting
    // to NameOwnerChanged immediately observe IsStatusNotifierHostRegistered == true.
    shared.host_registered.store(true, Ordering::SeqCst);
    match conn.request_name_with_flags(WATCHER_NAME, flags.into()) {
        Ok(zbus::fdo::RequestNameReply::PrimaryOwner)
        | Ok(zbus::fdo::RequestNameReply::AlreadyOwner) => {
            shared.is_watcher.store(true, Ordering::SeqCst);
            emit_host_registered(conn);
            spawn_adopt_existing_items(conn, shared);
            true
        }
        _ => {
            shared.host_registered.store(false, Ordering::SeqCst);
            false
        }
    }
}

/// Discover pre-existing `org.kde.StatusNotifierItem-*` / `org.freedesktop.StatusNotifierItem-*`
/// services already on the session bus so running apps that do not re-register on Watcher
/// restart (such as WeChat and ior-daemon) immediately reappear in the tray.
fn spawn_adopt_existing_items(conn: &Connection, shared: &Arc<Shared>) {
    let conn = conn.clone();
    let shared = shared.clone();
    std::thread::spawn(move || {
        let _rt = crate::dbus_rt::enter();
        adopt_existing_items(&conn, &shared);
    });
}

fn adopt_existing_items(conn: &Connection, shared: &Shared) {
    let candidates = filter_existing_sni_names(sni_props::list_bus_names(conn));
    for bus_name in candidates {
        if !shared.is_watcher.load(Ordering::SeqCst) {
            return;
        }
        let Some(owner) = sni_props::resolve_unique_owner(conn, &bus_name) else {
            continue;
        };
        let already_tracked =
            shared
                .model
                .lock()
                .unwrap()
                .has_owner(&bus_name, Some(&owner), ITEM_DEFAULT_PATH);
        if already_tracked {
            continue;
        }
        if !sni_props::probe_sni_item(conn, &owner, ITEM_DEFAULT_PATH) {
            continue;
        }
        if !shared.is_watcher.load(Ordering::SeqCst) {
            return;
        }
        let (added, canonical) = shared.item_registered(
            bus_name.clone(),
            ITEM_DEFAULT_PATH.to_string(),
            Some(owner.clone()),
        );
        if !added {
            continue;
        }
        if sni_props::resolve_unique_owner(conn, &bus_name).as_deref() != Some(owner.as_str()) {
            shared.item_removed(&canonical, ITEM_DEFAULT_PATH);
            continue;
        }
        shared.queue.enqueue(
            canonical.clone(),
            ITEM_DEFAULT_PATH.to_string(),
            RefreshMask::ALL,
        );
        emit_registered(conn, &canonical);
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
                let unique = sni_props::resolve_unique_owner(conn, &name);
                let (added, canonical) = shared.item_registered(name, path.clone(), unique);
                if added {
                    shared.queue.enqueue(canonical, path, RefreshMask::ALL);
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
    if !shared.watcher_signals_started.swap(true, Ordering::SeqCst) {
        spawn_watcher_signal_watcher(conn, shared.clone(), "StatusNotifierItemRegistered", true);
        spawn_watcher_signal_watcher(
            conn,
            shared.clone(),
            "StatusNotifierItemUnregistered",
            false,
        );
    }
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
                let unique = sni_props::resolve_unique_owner(&conn, &name);
                let (_added, canonical) = shared.item_registered(name, path.clone(), unique);
                shared.queue.enqueue(canonical, path, RefreshMask::ALL);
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
        queue: RefreshQueue::default(),
        dirty,
        host_registered: Arc::new(AtomicBool::new(false)),
        is_watcher: Arc::new(AtomicBool::new(false)),
        watcher_signals_started: Arc::new(AtomicBool::new(false)),
        wake,
    });
    let conn = match Connection::session() {
        Ok(conn) => conn,
        Err(_) => {
            shared.log("SNI_DISABLED reason=no-session-bus".to_string());
            return;
        }
    };
    sni_sync::spawn_refresh_worker(&conn, shared.clone());
    sni_sync::spawn_signal_monitors(&conn, shared.clone());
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
