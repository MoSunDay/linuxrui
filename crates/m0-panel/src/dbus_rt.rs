//! D1 route A (plan §9.2 idle budget): one dedicated thread owns the
//! tokio runtime that drives every zbus connection in the panel.
//!
//! Why: zbus latches its I/O backend per connection at build time. Built
//! outside a tokio runtime it picks `async-io`, whose reactor keeps a
//! timer-assisted poll alive — the 0024 idle attribution charges 4.0/s
//! to two such threads. Built inside a tokio runtime it picks tokio's
//! epoll reactor, which sleeps until the bus actually speaks (0.083/s over
//! a 120 s window in this production shape, `t70-dbus-idle-probe` on
//! the fixed VM; the 0024 attribution charged async-io 4.0/s).
//!
//! The blocking API is still what the workers use, so the only contract
//! is: **every thread that touches zbus enters this runtime's context**
//! (`enter()`), because the backend spawns its tasks through
//! `tokio::spawn` on the calling thread. Blocking calls keep blocking
//! their own thread — this thread only drives the reactor.

use std::sync::{mpsc, OnceLock};
use std::thread;

use tokio::runtime::{EnterGuard, Handle};

static HANDLE: OnceLock<Handle> = OnceLock::new();

/// Start the runtime thread once per process; later calls are no-ops.
fn start() {
    HANDLE.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("m0-dbus-rt".to_string())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("m0-dbus-rt: build tokio runtime");
                let _ = tx.send(rt.handle().clone());
                // Park forever: a current_thread runtime only drives its
                // tasks (and the epoll reactor) while a thread is inside
                // block_on, so this thread must never return.
                rt.block_on(std::future::pending::<()>());
            })
            .expect("m0-dbus-rt: spawn runtime thread");
        rx.recv().expect("m0-dbus-rt: runtime handle")
    });
}

/// Enter the runtime's context for the current thread. Every zbus
/// blocking call that may spawn a task (connection setup, signal
/// subscription, name monitoring) must run inside this guard.
pub(crate) fn enter() -> EnterGuard<'static> {
    start();
    HANDLE.get().expect("m0-dbus-rt: started").enter()
}
