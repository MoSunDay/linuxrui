//! `org.freedesktop.Notifications` session-bus glue (T4.5, plan §6.5).
//!
//! One worker thread owns a `zbus::blocking::Connection` and requests
//! the well-known name with DoNotQueue — **a taken name is never
//! grabbed** ("已有 owner 时不抢名、不双弹窗"): the panel keeps running
//! with a diagnosable token and shows nothing. When owned, the pure
//! store (`notify_model.rs`) backs every call; the ticker thread ages
//! expiries and serves the popup's user actions (dismiss / invoke →
//! `ActionInvoked`; the `default` action also activates the hinted
//! application through `notify_launch.rs`). The panel loop polls
//! [`NotifydHandle`] for the popup snapshot, log lines and lifecycle
//! work flags, mirroring the SNI/DBusMenu glue.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use zbus::blocking::Connection;

use crate::notify_launch;
use crate::notify_model::{ModelEvent, NotifyModel, NotifyView, Verdict};
use crate::notifyd_iface::{emit_closed, emit_invoked, NotificationsIface};

pub const NOTIFY_NAME: &str = "org.freedesktop.Notifications";
pub const NOTIFY_PATH: &str = "/org/freedesktop/Notifications";
/// Ticker cadence; also the expiry resolution.
const TICK: Duration = Duration::from_millis(50);

/// Popup-driven requests the panel loop sends back into the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserAction {
    Dismiss { id: u32 },
    Invoke { id: u32, key: String },
}

/// State shared by the worker, its ticker and the polled handle.
pub(crate) struct Shared {
    pub(crate) log: Sender<String>,
    pub(crate) model: Mutex<NotifyModel>,
    pub(crate) view: Mutex<Option<Arc<NotifyView>>>,
    pub(crate) dirty: AtomicBool,
    pub(crate) queue: AtomicUsize,
    pub(crate) bus_lost: AtomicBool,
    pub(crate) serving: AtomicBool,
}

impl Shared {
    pub(crate) fn say(&self, line: String) {
        let _ = self.log.send(line);
    }

    /// Re-publish the popup snapshot + work flags after any change.
    pub(crate) fn publish(&self) {
        let model = self.model.lock().unwrap();
        let snapshot = model.view().map(Arc::new);
        let len = model.len();
        drop(model);
        *self.view.lock().unwrap() = snapshot;
        self.queue.store(len, Ordering::SeqCst);
        self.dirty.store(true, Ordering::SeqCst);
    }

    pub(crate) fn verdict_tokens(&self, id: u32, verdicts: &[Verdict]) {
        for v in verdicts {
            let token = match v {
                Verdict::Added => format!("NOTIFY_ADDED id={id}"),
                Verdict::Replaced => format!("NOTIFY_REPLACED id={id}"),
                Verdict::ForeignReplace => format!("NOTIFY_FOREIGN_REPLACE id={id}"),
                Verdict::Truncated => format!("NOTIFY_TRUNCATED id={id}"),
                Verdict::ActionsDropped { kept } => {
                    format!("NOTIFY_ACTIONS_DROPPED id={id} kept={kept}")
                }
                Verdict::Evicted { id: old } => format!("NOTIFY_EVICTED id={old}"),
                Verdict::RateDrop => format!("NOTIFY_RATE_DROP id={id}"),
            };
            self.say(token);
        }
    }
}

/// Handle the panel loop polls; the worker thread ends with the process.
pub struct NotifydHandle {
    rx: Receiver<String>,
    shared: Arc<Shared>,
    tx: Sender<UserAction>,
}

impl NotifydHandle {
    /// Non-blocking drain of queued log lines (NOTIFY_* tokens).
    pub fn drain_log(&self) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(line) = self.rx.try_recv() {
            out.push(line);
        }
        out
    }

    /// Current popup snapshot (the newest notification), if any.
    pub fn view(&self) -> Option<Arc<NotifyView>> {
        self.shared.view.lock().unwrap().clone()
    }

    pub fn take_dirty(&self) -> bool {
        self.shared.dirty.swap(false, Ordering::SeqCst)
    }

    /// Lifecycle work flag: the queue is non-empty (pending action rows
    /// ride on displayed notifications, so non-empty covers both).
    pub fn busy(&self) -> bool {
        self.shared.queue.load(Ordering::SeqCst) > 0
    }

    /// True while this process owns `org.freedesktop.Notifications`.
    pub fn serving(&self) -> bool {
        self.shared.serving.load(Ordering::SeqCst)
    }

    pub fn request(&self, action: UserAction) {
        let _ = self.tx.send(action);
    }

    /// Set once an emission failed after ownership: session bus gone.
    pub fn take_bus_lost(&self) -> bool {
        self.shared.bus_lost.swap(false, Ordering::SeqCst)
    }
}

/// Start the notification worker. Never fails: every problem degrades
/// to a NOTIFY_* log line (panel stays alive, plan §6.5).
pub fn spawn() -> NotifydHandle {
    let (tx, rx) = channel();
    let (log_tx, log_rx) = channel();
    let shared = Arc::new(Shared {
        log: log_tx,
        model: Mutex::new(NotifyModel::default()),
        view: Mutex::new(None),
        dirty: AtomicBool::new(false),
        queue: AtomicUsize::new(0),
        bus_lost: AtomicBool::new(false),
        serving: AtomicBool::new(false),
    });
    let worker = shared.clone();
    thread::spawn(move || run(worker, rx));
    NotifydHandle {
        rx: log_rx,
        shared,
        tx,
    }
}

fn run(shared: Arc<Shared>, user_rx: Receiver<UserAction>) {
    let conn = match Connection::session() {
        Ok(conn) => conn,
        Err(_) => {
            shared.say("NOTIFYD_DISABLED reason=no-session-bus".to_string());
            for _ in user_rx {}
            return;
        }
    };
    if let Err(e) = conn.object_server().at(
        NOTIFY_PATH,
        NotificationsIface {
            shared: shared.clone(),
        },
    ) {
        shared.say(format!("NOTIFYD_DISABLED reason=export {e}"));
        for _ in user_rx {}
        return;
    }
    let flags = zbus::fdo::RequestNameFlags::DoNotQueue;
    match conn.request_name_with_flags(NOTIFY_NAME, flags.into()) {
        Ok(zbus::fdo::RequestNameReply::PrimaryOwner)
        | Ok(zbus::fdo::RequestNameReply::AlreadyOwner) => {
            shared.serving.store(true, Ordering::SeqCst);
            shared.say(format!("NOTIFYD_OK name={NOTIFY_NAME}"));
            ticker(shared, user_rx, &conn);
        }
        _ => {
            let owner = current_owner(&conn).unwrap_or_else(|| "unknown".into());
            shared.say(format!("NOTIFYD_NAME_TAKEN owner={owner}"));
            for _ in user_rx {}
        }
    }
}

/// Best-effort `GetNameOwner` for the taken-name diagnostic.
fn current_owner(conn: &Connection) -> Option<String> {
    let dbus = zbus::blocking::Proxy::new(
        conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .ok()?;
    let msg = dbus.call_method("GetNameOwner", &(NOTIFY_NAME)).ok()?;
    msg.body().deserialize::<String>().ok()
}

/// Ages expiries, serves popup actions; exits on the first failed
/// emission (bus gone → `bus_lost`, plan §5.3 断连即退出).
fn ticker(shared: Arc<Shared>, user_rx: Receiver<UserAction>, conn: &Connection) {
    let mut last = Instant::now();
    loop {
        thread::sleep(TICK);
        while let Ok(action) = user_rx.try_recv() {
            apply_user(&shared, conn, action);
        }
        let dt = last.elapsed().min(Duration::from_secs(1));
        last = Instant::now();
        let events = shared.model.lock().unwrap().tick(dt);
        if events.is_empty() {
            continue;
        }
        shared.publish();
        for ev in events {
            let ModelEvent::Closed { id, reason } = ev else {
                continue;
            };
            shared.say(format!("NOTIFY_EXPIRED id={id}"));
            if emit_closed(conn, id, reason.reason()).is_err() {
                bus_gone(&shared);
                return;
            }
        }
    }
}

fn bus_gone(shared: &Shared) {
    shared.bus_lost.store(true, Ordering::SeqCst);
    shared.say("NOTIFY_BUS_LOST".to_string());
}

fn apply_user(shared: &Arc<Shared>, conn: &Connection, action: UserAction) {
    match action {
        UserAction::Dismiss { id } => {
            let event = shared.model.lock().unwrap().dismiss(id);
            shared.publish();
            if let Some(ModelEvent::Closed { reason, .. }) = event {
                shared.say(format!("NOTIFY_DISMISSED id={id}"));
                if emit_closed(conn, id, reason.reason()).is_err() {
                    bus_gone(shared);
                }
            }
        }
        UserAction::Invoke { id, key } => {
            // The entry must be read before invoke() removes the row.
            let entry = shared
                .model
                .lock()
                .unwrap()
                .desktop_entry_of(id)
                .map(str::to_string);
            let invoked = shared.model.lock().unwrap().invoke(id, &key);
            shared.publish();
            let Some((ModelEvent::Invoked { key, .. }, ModelEvent::Closed { reason, .. })) =
                invoked
            else {
                return;
            };
            shared.say(format!("NOTIFY_INVOKED id={id} key={key}"));
            if emit_invoked(conn, id, &key).is_err()
                || emit_closed(conn, id, reason.reason()).is_err()
            {
                bus_gone(shared);
                return;
            }
            if key == "default" {
                if let Some(entry) = entry {
                    match notify_launch::activate(&entry) {
                        Ok(argv0) => {
                            shared.say(format!("NOTIFY_APP_ACTIVATED entry={entry} argv0={argv0}"))
                        }
                        Err(reason) => shared.say(format!(
                            "NOTIFY_APP_ACTIVATION_FAILED entry={entry} reason={reason}"
                        )),
                    }
                }
            }
        }
    }
}
