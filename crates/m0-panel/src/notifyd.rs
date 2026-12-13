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
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use zbus::blocking::Connection;

use crate::notify_launch;
use crate::notify_model::{CloseReason, HistoryItem, ModelEvent, NotifyModel, NotifyView, Verdict};
use crate::notifyd_iface::{emit_closed, emit_invoked, NotificationsIface};
use crate::wake::Waker;

pub const NOTIFY_NAME: &str = "org.freedesktop.Notifications";
pub const NOTIFY_PATH: &str = "/org/freedesktop/Notifications";

/// App identity metadata captured from an incoming `Notifications.Notify` call
/// so the panel can latch continuous tray blinking for background chat apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyOrigin {
    pub app_name: String,
    pub app_icon: String,
    pub desktop_entry: Option<String>,
}

/// Popup-driven requests the panel loop sends back into the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserAction {
    Dismiss { id: u32 },
    Invoke { id: u32, key: String },
}

/// What wakes the ticker: a popup action from the panel loop, or a
/// model change from the bus thread (a new notification re-arms the
/// countdown). Both land on one channel so one blocking recv covers them.
pub(crate) enum TickerMsg {
    User(UserAction),
    Changed,
}

/// State shared by the worker, its ticker and the polled handle.
pub(crate) struct Shared {
    pub(crate) log: Sender<String>,
    pub(crate) model: Mutex<NotifyModel>,
    /// Wall-clock of the last aging pass (`with_model`); guards the
    /// model lock's inner ordering (always locked after `model`).
    pub(crate) aged: Mutex<Instant>,
    pub(crate) view: Mutex<Option<Arc<NotifyView>>>,
    pub(crate) origins: Mutex<Vec<NotifyOrigin>>,
    pub(crate) dirty: AtomicBool,
    pub(crate) queue: AtomicUsize,
    pub(crate) bus_lost: AtomicBool,
    pub(crate) serving: AtomicBool,
    /// Cross-thread wakeups: the panel loop (log/popup state) and the
    /// ticker (model changes) both sleep until the next published event.
    pub(crate) wake: Waker,
    /// Same channel as [`NotifydHandle::tx`]: popup actions and model
    /// changes land on one receiver so the ticker's blocking recv covers
    /// both.
    pub(crate) changed: Sender<TickerMsg>,
}

impl Shared {
    pub(crate) fn say(&self, line: String) {
        let _ = self.log.send(line);
        self.wake.wake();
    }

    /// Age every countdown by the gap since the previous pass, then apply
    /// `f`; returns `f`'s value plus what expired during that gap.
    ///
    /// Aging happens on *every* pass — the bus thread's own mutations
    /// included — so a notification landing after a long idle sleep is
    /// never aged by time that passed before it existed (the ticker no
    /// longer ticks every 50 ms, so a naive "time since last tick" could
    /// span minutes).
    pub(crate) fn with_model<R>(
        &self,
        f: impl FnOnce(&mut NotifyModel) -> R,
    ) -> (R, Vec<(u32, CloseReason)>) {
        let mut model = self.model.lock().unwrap();
        let now = Instant::now();
        let mut aged = self.aged.lock().unwrap();
        let expired: Vec<(u32, CloseReason)> = model
            .tick(now.saturating_duration_since(*aged))
            .into_iter()
            .filter_map(|ev| match ev {
                ModelEvent::Closed { id, reason } => Some((id, reason)),
                _ => None,
            })
            .collect();
        *aged = now;
        drop(aged);
        let out = f(&mut model);
        (out, expired)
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
        self.wake.wake();
        let _ = self.changed.send(TickerMsg::Changed);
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
    tx: Sender<TickerMsg>,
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
        let _ = self.tx.send(TickerMsg::User(action));
    }

    /// Set once an emission failed after ownership: session bus gone.
    pub fn take_bus_lost(&self) -> bool {
        self.shared.bus_lost.swap(false, Ordering::SeqCst)
    }

    pub fn dnd(&self) -> bool {
        self.shared.model.lock().unwrap().dnd()
    }

    pub fn set_dnd(&self, dnd: bool) -> bool {
        let changed = self.shared.model.lock().unwrap().set_dnd(dnd);
        if changed {
            self.shared.publish();
        }
        changed
    }

    pub fn toggle_dnd(&self) -> bool {
        let now = self.shared.model.lock().unwrap().toggle_dnd();
        self.shared.publish();
        now
    }

    pub fn history(&self) -> Vec<HistoryItem> {
        self.shared.model.lock().unwrap().history().to_vec()
    }

    pub fn unread(&self) -> usize {
        self.shared.model.lock().unwrap().unread()
    }

    pub fn mark_read(&self) {
        self.shared.model.lock().unwrap().mark_read();
    }

    pub fn clear_history(&self) {
        self.shared.model.lock().unwrap().clear_history();
    }

    /// Non-blocking drain of newly arrived notification app origins.
    pub fn drain_origins(&self) -> Vec<NotifyOrigin> {
        std::mem::take(&mut *self.shared.origins.lock().unwrap())
    }
}

/// Start the notification worker. Never fails: every problem degrades
/// to a NOTIFY_* log line (panel stays alive, plan §6.5).
pub fn spawn(wake: Waker, initial_dnd: bool) -> NotifydHandle {
    let (tx, rx) = channel();
    let (log_tx, log_rx) = channel();
    let shared = Arc::new(Shared {
        log: log_tx,
        model: Mutex::new(NotifyModel::with_dnd(initial_dnd)),
        aged: Mutex::new(Instant::now()),
        view: Mutex::new(None),
        origins: Mutex::new(Vec::new()),
        dirty: AtomicBool::new(false),
        queue: AtomicUsize::new(0),
        bus_lost: AtomicBool::new(false),
        serving: AtomicBool::new(false),
        wake,
        changed: tx.clone(),
    });
    let worker = shared.clone();
    thread::spawn(move || run(worker, rx));
    NotifydHandle {
        rx: log_rx,
        shared,
        tx,
    }
}

fn run(shared: Arc<Shared>, rx: Receiver<TickerMsg>) {
    // Every zbus call on this thread (connection setup, name request,
    // signal emission from the ticker) needs the runtime context: the
    // tokio backend spawns its tasks through `tokio::spawn`.
    let _rt = crate::dbus_rt::enter();
    let conn = match Connection::session() {
        Ok(conn) => conn,
        Err(_) => {
            shared.say("NOTIFYD_DISABLED reason=no-session-bus".to_string());
            park(rx);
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
        park(rx);
        return;
    }
    let flags = zbus::fdo::RequestNameFlags::DoNotQueue;
    match conn.request_name_with_flags(NOTIFY_NAME, flags.into()) {
        Ok(zbus::fdo::RequestNameReply::PrimaryOwner)
        | Ok(zbus::fdo::RequestNameReply::AlreadyOwner) => {
            shared.serving.store(true, Ordering::SeqCst);
            shared.say(format!("NOTIFYD_OK name={NOTIFY_NAME}"));
            ticker(shared, rx, &conn);
        }
        _ => {
            let owner = current_owner(&conn).unwrap_or_else(|| "unknown".into());
            shared.say(format!("NOTIFYD_NAME_TAKEN owner={owner}"));
            park(rx);
        }
    }
}

/// Keep the receiver alive without serving, so no sender ever blocks on
/// a dropped channel (the bus thread may still publish diagnostics).
fn park(rx: Receiver<TickerMsg>) {
    for _ in rx {}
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
///
/// T6.5 idle fix: the thread sleeps until the next countdown is due
/// (`NotifyModel::next_expiry`) or work arrives on the channel — the old
/// 50 ms poll is gone, so an idle notifyd costs zero wakeups.
fn ticker(shared: Arc<Shared>, rx: Receiver<TickerMsg>, conn: &Connection) {
    loop {
        // Age first and emit what expired: the deadline read below is then
        // exact, and every wakeup path — timeout, model change or popup
        // action — passes through here before sleeping again.
        let (_, expired) = shared.with_model(|_| ());
        if !expired.is_empty() {
            shared.publish();
            for (id, reason) in expired {
                shared.say(format!("NOTIFY_EXPIRED id={id}"));
                if emit_closed(conn, id, reason.reason()).is_err() {
                    bus_gone(&shared);
                }
            }
        }
        // Sleep until the next countdown is due or work arrives. The
        // deadline is read into a local first: a `match` scrutinee keeps
        // its temporaries (here: the model guard) alive for the whole
        // `match`, which would hold the lock across the blocking recv.
        let due = shared.model.lock().unwrap().next_expiry();
        match due {
            Some(due) => match rx.recv_timeout(due.saturating_add(Duration::from_millis(1))) {
                Ok(TickerMsg::User(action)) => apply_user(&shared, conn, action),
                Ok(TickerMsg::Changed) => {}
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match rx.recv() {
                Ok(TickerMsg::User(action)) => apply_user(&shared, conn, action),
                Ok(TickerMsg::Changed) => {}
                Err(_) => return,
            },
        }
        // Coalesce the burst that queued while this thread was awake.
        loop {
            match rx.try_recv() {
                Ok(TickerMsg::User(action)) => apply_user(&shared, conn, action),
                Ok(TickerMsg::Changed) => {}
                Err(_) => break,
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
