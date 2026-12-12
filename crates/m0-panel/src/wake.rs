//! Cross-thread wakeup for the event-ized panel loop (T6.5 idle fix).
//!
//! The two 50 ms poll loops (`main.rs` panel loop, `notifyd.rs` ticker)
//! are gone: the panel loop sleeps in poll(2) on the Wayland socket, the
//! inotify config descriptor and this socketpair; workers call `wake()`
//! after publishing state, the loop drains and re-runs its housekeeping
//! pass. A socketpair is the one primitive that serves both consumers:
//! `calloop` polls the receive end (panel mode), while notify-only mode
//! has no event loop and blocks on it with a read timeout instead.
//!
//! One byte per published event, dropped when the peer is gone: a lost
//! wakeup only delays a repaint to the next clock tick, never hangs.

use std::io::{Read, Write};
use std::os::unix::io::{AsFd, AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

/// Cheap-to-clone handle; `wake()` is one write syscall per event.
#[derive(Clone)]
pub struct Waker(Arc<UnixStream>);

/// The receiving end the event loop polls (or notify-only blocks on).
pub struct WakeRx {
    stream: UnixStream,
}

/// Create a connected pair, both ends non-blocking.
pub fn pair() -> std::io::Result<(Waker, WakeRx)> {
    let (tx, rx) = UnixStream::pair()?;
    tx.set_nonblocking(true)?;
    rx.set_nonblocking(true)?;
    Ok((Waker(Arc::new(tx)), WakeRx { stream: rx }))
}

impl Waker {
    /// Signal the loop; errors (peer gone / full buffer) are ignored.
    /// `&UnixStream` is itself a `Write`, so the handle stays cheap to
    /// clone behind the `Arc`.
    pub fn wake(&self) {
        let _ = (&*self.0).write(&[1]);
    }

    /// Raw file descriptor of the wake writer for async-signal-safe `write(2)`.
    pub fn raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}

impl WakeRx {
    /// Drain every pending byte so a level-triggered source cannot
    /// re-fire on stale events. `&self`: the event loop's generic source
    /// only hands out a shared reference to the fd owner it stores, and
    /// `&UnixStream` is itself a `Read`.
    pub fn drain(&self) {
        let mut buf = [0u8; 256];
        let mut rd: &UnixStream = &self.stream;
        while rd.read(&mut buf).map(|n| n > 0).unwrap_or(false) {}
    }

    /// Blocking wait for the next worker event, bounded by `timeout`
    /// (notify-only mode: `None` waits until a worker speaks). Only the
    /// loop thread ever touches this end, so the flag flips are private.
    pub fn wait(&self, timeout: Option<Duration>) {
        let _ = self.stream.set_nonblocking(false);
        let _ = self.stream.set_read_timeout(timeout);
        let mut buf = [0u8; 256];
        let mut rd: &UnixStream = &self.stream;
        let _ = rd.read(&mut buf);
        let _ = self.stream.set_nonblocking(true);
        self.drain();
    }
}

impl AsFd for WakeRx {
    fn as_fd(&self) -> std::os::unix::io::BorrowedFd<'_> {
        self.stream.as_fd()
    }
}
