//! `watch`: inotify change notification for the settings apply loop
//! (T5.5, ADR 0011) — no daemon, no bus, components self-reload.
//!
//! One [`Watcher`] per long-lived component watches **both** the config
//! file and its parent directory: config-core saves are temp+fsync+
//! rename, so the file inode under the path is replaced on every save
//! and the parent-dir `IN_MOVED_TO` filtered by file name is the main
//! signal (the file watch itself goes stale after the first rename-over
//! and is re-armed by the dir event). Bursty writers coalesce: events
//! inside [`COALESCE_WINDOW`] collapse into a single `true` from
//! [`Watcher::poll_change`].

use std::ffi::{CString, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::{BorrowedFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Events on the watched file itself: a writer closed a write fd, the
/// file moved away or was deleted (rename-over kills the watch with
/// `IN_IGNORED`, handled by the dir re-arm below).
const FILE_MASK: u32 = libc::IN_CLOSE_WRITE | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
/// Parent-dir events, filtered by file name: atomic saves land as
/// `IN_MOVED_TO`, non-atomic writers as `IN_CREATE`.
const DIR_MASK: u32 = libc::IN_MOVED_TO | libc::IN_CREATE;
/// Events that end a file watch (the inode under the path is gone).
const GONE_MASK: u32 = libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
/// One burst of events collapses into one `true` from `poll_change`.
pub const COALESCE_WINDOW: Duration = Duration::from_millis(120);
/// Size of the fixed part of `struct inotify_event` (wd, mask, cookie, len).
const EVENT_SIZE: usize = std::mem::size_of::<libc::inotify_event>();
/// Drain buffer: tens of events fit easily; a short read is impossible.
const BUF_LEN: usize = 4096;

/// Pure coalescing step (unit-tested): `pending` says a relevant event
/// arrived this pass; a live deadline swallows it, everything else fires
/// and (re)starts the window. Returns `(fire, new_deadline)`.
pub fn coalesce_step(
    pending: bool,
    deadline: Option<Instant>,
    now: Instant,
) -> (bool, Option<Instant>) {
    if !pending {
        return (false, deadline);
    }
    match deadline {
        Some(until) if now < until => (false, Some(until)),
        _ => (true, Some(now + COALESCE_WINDOW)),
    }
}

/// inotify handle over one config path. Poll it from the component tick;
/// never blocks (the fd is `IN_NONBLOCK`).
pub struct Watcher {
    fd: RawFd,
    /// Watch on the file inode; `-1` while the file is absent/gone (the
    /// dir watch re-arms it on the next create/rename of our name).
    wd_file: i32,
    wd_dir: i32,
    path: PathBuf,
    file_name: std::ffi::OsString,
    coalesce_until: Option<Instant>,
}

impl Watcher {
    /// Watch `path` and its parent directory.
    ///
    /// Choice (documented): a *missing file* is not an error — the dir
    /// watch alone still reports a later save creating it, which keeps a
    /// "config absent at startup" session live. A missing/unwatchable
    /// *parent directory* is an error (the rename signal would be lost).
    pub fn new(path: &Path) -> io::Result<Watcher> {
        let Some(file_name) = path.file_name().map(|n| n.to_os_string()) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path has no file name",
            ));
        };
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let wd_dir = match add_watch(fd, dir, DIR_MASK) {
            Ok(wd) => wd,
            Err(e) => {
                unsafe { libc::close(fd) };
                return Err(e);
            }
        };
        // Best effort: absent file stays unwatched until the dir event.
        let wd_file = add_watch(fd, path, FILE_MASK).unwrap_or(-1);
        Ok(Watcher {
            fd,
            wd_file,
            wd_dir,
            path: path.to_path_buf(),
            file_name,
            coalesce_until: None,
        })
    }

    /// Borrow the inotify descriptor, for an event loop that waits on
    /// it instead of polling (the descriptor stays owned by `self`).
    pub fn as_fd(&self) -> BorrowedFd<'_> {
        // SAFETY: `fd` is owned by `self` and only closed in `Drop`.
        unsafe { BorrowedFd::borrow_raw(self.fd) }
    }

    /// Drain queued events (nonblocking) and report whether any relevant change
    /// occurred, without leading-edge suppression. Ideal for event-driven
    /// (`calloop`/`epoll`) loops where a trailing save would otherwise be dropped.
    pub fn poll_change_raw(&mut self) -> bool {
        let mut relevant = false;
        let mut buf = [0u8; BUF_LEN];
        loop {
            let n = unsafe { libc::read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break; // -1 = EAGAIN (drained); 0 never happens for inotify
            }
            let n = n as usize;
            let mut off = 0usize;
            while off + EVENT_SIZE <= n {
                let ev = unsafe {
                    std::ptr::read_unaligned(buf[off..].as_ptr().cast::<libc::inotify_event>())
                };
                let name_len = ev.len as usize;
                let name_bytes = buf
                    .get(off + EVENT_SIZE..off + EVENT_SIZE + name_len)
                    .unwrap_or(&[])
                    .split(|b| *b == 0)
                    .next()
                    .unwrap_or(&[]);
                if ev.wd == self.wd_dir
                    && OsStr::from_bytes(name_bytes) == self.file_name
                    && ev.mask & DIR_MASK != 0
                {
                    // Save replaced/created the file: this is the signal.
                    relevant = true;
                    self.rearm_file();
                } else if ev.wd == self.wd_file && ev.wd >= 0 && ev.mask & FILE_MASK != 0 {
                    relevant = true;
                    if ev.mask & GONE_MASK != 0 {
                        // The watched inode is gone; the dir watch re-arms.
                        unsafe { libc::inotify_rm_watch(self.fd, self.wd_file) };
                        self.wd_file = -1;
                    }
                }
                off += EVENT_SIZE + name_len;
            }
        }
        relevant
    }

    /// Drain queued events (nonblocking) and report whether a change
    /// burst began: `true` once per burst, `false` while coalescing.
    pub fn poll_change(&mut self, now: Instant) -> bool {
        let relevant = self.poll_change_raw();
        let (fire, deadline) = coalesce_step(relevant, self.coalesce_until, now);
        self.coalesce_until = deadline;
        fire
    }

    /// Point the file watch at whatever inode now sits at `path`.
    fn rearm_file(&mut self) {
        if self.wd_file >= 0 {
            unsafe { libc::inotify_rm_watch(self.fd, self.wd_file) };
        }
        self.wd_file = add_watch(self.fd, &self.path, FILE_MASK).unwrap_or(-1);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // All watches die with the fd; no per-wd cleanup needed.
        unsafe { libc::close(self.fd) };
    }
}

fn add_watch(fd: RawFd, path: &Path, mask: u32) -> io::Result<i32> {
    let c = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path has a NUL byte"))?;
    let wd = unsafe { libc::inotify_add_watch(fd, c.as_ptr(), mask) };
    if wd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(wd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesce_math_fires_once_per_window() {
        let t0 = Instant::now();
        // First event of a burst fires and starts the window.
        let (fire, dl) = coalesce_step(true, None, t0);
        assert!(fire);
        assert_eq!(dl, Some(t0 + COALESCE_WINDOW));
        // Events inside the window coalesce into that one true.
        let (fire, dl2) = coalesce_step(true, dl, t0 + COALESCE_WINDOW * 3 / 4);
        assert!(!fire);
        assert_eq!(dl2, Some(t0 + COALESCE_WINDOW));
        // Past the deadline a new burst fires and re-arms.
        let (fire, dl3) = coalesce_step(true, dl2, t0 + COALESCE_WINDOW * 2);
        assert!(fire);
        assert_eq!(dl3, Some(t0 + COALESCE_WINDOW * 3));
        // Quiet passes keep the deadline but never fire.
        let (fire, _) = coalesce_step(false, dl3, t0 + COALESCE_WINDOW * 4);
        assert!(!fire);
    }
}
