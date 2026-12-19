//! Event-driven hardware watchers for display backlight and audio sink changes.
//!
//! Both sources plug directly into `calloop` with zero extra threads and zero
//! idle polling:
//! - [`BacklightWatch`] listens on a non-blocking Linux `NETLINK_KOBJECT_UEVENT`
//!   socket for `SUBSYSTEM=backlight` kernel uevents (covers `brightnessctl`,
//!   sysfs writes, logind `SetBrightness`, and ACPI/firmware Fn brightness keys).
//! - [`AudioWatch`] reads non-blocking lines from `pactl subscribe` (spawned
//!   only when a PulseAudio/PipeWire-Pulse server is reachable, with
//!   `PR_SET_PDEATHSIG(SIGTERM)` so it never outlives `m0-panel`) and filters
//!   strictly to sink/server events to avoid feedback loops from read-only
//!   `wpctl`/`pactl` queries.

use std::env;
use std::io::ErrorKind;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

const MAX_LINE_BUF_BYTES: usize = 16 * 1024;
const HEALTHY_RUN_THRESHOLD: Duration = Duration::from_secs(5);

/// Classified audio change derived from `pactl subscribe` output lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AudioEventKind {
    /// Unrelated event (e.g. `client`, `source`, `sink-input`, `card`).
    None,
    /// Sink state (volume/mute/port) changed on an existing sink.
    Volume,
    /// Server default sink changed or a sink was added/removed.
    Topology,
}

impl AudioEventKind {
    /// Combine two events, preserving the broader refresh requirement.
    pub(crate) const fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Topology, _) | (_, Self::Topology) => Self::Topology,
            (Self::Volume, _) | (_, Self::Volume) => Self::Volume,
            (Self::None, Self::None) => Self::None,
        }
    }
}

/// Result of draining currently available bytes from [`AudioWatch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AudioReadOutcome {
    Active(AudioEventKind),
    Eof(AudioEventKind),
}

/// Per-loop tracking for the optional `pactl subscribe` audio event watcher.
#[derive(Default)]
pub(crate) struct AudioWatchState {
    pub(crate) active: bool,
    pub(crate) disabled: bool,
    pub(crate) failures: u32,
    pub(crate) retry_at: Option<Instant>,
    pub(crate) line_buf: Vec<u8>,
    pub(crate) has_connected_once: bool,
}

/// Result of attempting to start [`AudioWatch`].
pub(crate) enum AudioSpawnOutcome {
    Running(AudioWatch),
    NoServer,
    NotInstalled,
    Failed,
}

/// Pure filter for Linux kernel `NETLINK_KOBJECT_UEVENT` datagrams.
///
/// Matches `SUBSYSTEM=backlight` with `ACTION=change`, `add`, or `remove`.
pub(crate) fn is_backlight_uevent(payload: &[u8]) -> bool {
    let mut is_backlight = false;
    let mut is_action = false;
    for field in payload.split(|&b| b == 0) {
        if field == b"SUBSYSTEM=backlight" {
            is_backlight = true;
        } else if matches!(field, b"ACTION=change" | b"ACTION=add" | b"ACTION=remove") {
            is_action = true;
        }
        if is_backlight && is_action {
            return true;
        }
    }
    false
}

/// Pure classifier for one `LC_ALL=C pactl subscribe` output line.
///
/// Only `sink` and `server` events trigger a volume refresh; `client` events
/// emitted by `wpctl get-volume` / `pactl list sinks` return `None` so read
/// queries can never cause a feedback loop.
pub(crate) fn classify_audio_event(line: &str) -> AudioEventKind {
    let trimmed = line.trim();
    if !trimmed.starts_with("Event '") {
        return AudioEventKind::None;
    }
    if trimmed.contains(" on server #") {
        return AudioEventKind::Topology;
    }
    if trimmed.contains(" on sink #") {
        if trimmed.starts_with("Event 'new' ") || trimmed.starts_with("Event 'remove' ") {
            return AudioEventKind::Topology;
        }
        if trimmed.starts_with("Event 'change' ") {
            return AudioEventKind::Volume;
        }
    }
    AudioEventKind::None
}

/// Append a newly read chunk to `buf`, classify every complete `\n`-terminated
/// line, and retain any trailing partial line for the next read.
pub(crate) fn drain_lines_and_classify(buf: &mut Vec<u8>, chunk: &[u8]) -> AudioEventKind {
    if buf.len().saturating_add(chunk.len()) > MAX_LINE_BUF_BYTES {
        buf.clear();
    }
    buf.extend_from_slice(chunk);
    let mut merged = AudioEventKind::None;
    let mut consumed = 0usize;
    for (idx, &b) in buf.iter().enumerate() {
        if b == b'\n' {
            if let Ok(line) = std::str::from_utf8(&buf[consumed..idx]) {
                merged = merged.merge(classify_audio_event(line));
            }
            consumed = idx + 1;
        }
    }
    if consumed > 0 {
        buf.drain(..consumed);
    }
    merged
}

/// Bounded exponential backoff after an unexpected `pactl subscribe` exit.
pub(crate) const fn audio_retry_backoff(consecutive_failures: u32) -> Duration {
    match consecutive_failures {
        0 => Duration::from_secs(2),
        1 => Duration::from_secs(5),
        2 => Duration::from_secs(15),
        _ => Duration::from_secs(30),
    }
}

/// Pure check for whether a PulseAudio / PipeWire-Pulse server looks reachable
/// in the given environment (avoids spawning `pactl` in headless CI sessions).
pub(crate) fn audio_server_present_in(
    pulse_server: Option<&str>,
    runtime_dir: Option<&Path>,
) -> bool {
    if pulse_server.is_some_and(|s| !s.trim().is_empty()) {
        return true;
    }
    let Some(dir) = runtime_dir else {
        return false;
    };
    dir.join("pulse").join("native").exists() || dir.join("pipewire-0").exists()
}

pub(crate) fn audio_server_present() -> bool {
    let pulse_server = env::var("PULSE_SERVER").ok();
    let runtime_dir = env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from);
    audio_server_present_in(pulse_server.as_deref(), runtime_dir.as_deref())
}

/// Non-blocking Linux `NETLINK_KOBJECT_UEVENT` listener for backlight changes.
pub(crate) struct BacklightWatch {
    fd: OwnedFd,
}

impl BacklightWatch {
    /// Open and bind a kernel uevent netlink socket (`nl_groups = 1`).
    /// Returns `None` gracefully in restricted sandboxes without netlink access.
    pub(crate) fn open() -> Option<Self> {
        // SAFETY: creating and binding a netlink datagram socket with valid
        // sockaddr_nl struct; owned fd is closed on error or Drop.
        let raw = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                libc::NETLINK_KOBJECT_UEVENT,
            )
        };
        if raw < 0 {
            return None;
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        addr.nl_pid = 0; // kernel assigns a unique port ID
        addr.nl_groups = 1; // NETLINK_KOBJECT_UEVENT kernel multicast group
        let rc = unsafe {
            libc::bind(
                fd.as_raw_fd(),
                (&addr as *const libc::sockaddr_nl).cast::<libc::sockaddr>(),
                std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            )
        };
        if rc != 0 {
            return None;
        }
        Some(Self { fd })
    }

    /// Drain all queued uevent datagrams; returns `true` iff any backlight
    /// event arrived (or the socket buffer overflowed with `ENOBUFS`).
    pub(crate) fn drain_backlight_change(&self) -> bool {
        let mut matched = false;
        let mut buf = [0u8; 4096];
        loop {
            // SAFETY: valid buffer pointer and length for non-blocking recv.
            let n = unsafe {
                libc::recv(
                    self.fd.as_raw_fd(),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    libc::MSG_DONTWAIT,
                )
            };
            if n > 0 {
                if is_backlight_uevent(&buf[..n as usize]) {
                    matched = true;
                }
            } else if n == 0 {
                break;
            } else {
                match std::io::Error::last_os_error().raw_os_error() {
                    Some(libc::EINTR) => continue,
                    Some(libc::EAGAIN) => break,
                    Some(libc::ENOBUFS) => {
                        matched = true;
                        break;
                    }
                    _ => break,
                }
            }
        }
        matched
    }
}

impl AsFd for BacklightWatch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// Non-blocking `pactl subscribe` child stream registered directly in `calloop`.
pub(crate) struct AudioWatch {
    child: Child,
    stdout: ChildStdout,
    started_at: Instant,
}

impl AudioWatch {
    /// Spawn `LC_ALL=C LANGUAGE=C pactl subscribe` when an audio server is
    /// reachable. The child receives `SIGTERM` automatically if `m0-panel` dies.
    pub(crate) fn spawn() -> AudioSpawnOutcome {
        if !audio_server_present() {
            return AudioSpawnOutcome::NoServer;
        }
        // SAFETY: `getpid(2)` is always safe.
        let parent_pid = unsafe { libc::getpid() };
        let mut cmd = Command::new("pactl");
        cmd.arg("subscribe")
            .env("LC_ALL", "C")
            .env("LANGUAGE", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // SAFETY: closure runs only async-signal-safe syscalls before exec.
        unsafe {
            cmd.pre_exec(move || {
                let _ = libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                if libc::getppid() != parent_pid {
                    libc::_exit(0);
                }
                Ok(())
            });
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) if e.kind() == ErrorKind::NotFound => return AudioSpawnOutcome::NotInstalled,
            Err(_) => return AudioSpawnOutcome::Failed,
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return AudioSpawnOutcome::Failed;
        };
        if !set_nonblocking(stdout.as_raw_fd()) {
            let _ = child.kill();
            let _ = child.wait();
            return AudioSpawnOutcome::Failed;
        }
        AudioSpawnOutcome::Running(Self {
            child,
            stdout,
            started_at: Instant::now(),
        })
    }

    /// True when the subscription stayed connected long enough to be considered
    /// healthy (used to reset reconnect backoff after a daemon restart).
    pub(crate) fn ran_healthily(&self) -> bool {
        self.started_at.elapsed() >= HEALTHY_RUN_THRESHOLD
    }

    /// Non-blocking drain of pending `pactl subscribe` output lines.
    pub(crate) fn read_events(&self, line_buf: &mut Vec<u8>) -> AudioReadOutcome {
        let mut merged = AudioEventKind::None;
        let mut tmp = [0u8; 1024];
        loop {
            // SAFETY: valid buffer pointer and length on non-blocking pipe fd.
            let n =
                unsafe { libc::read(self.stdout.as_raw_fd(), tmp.as_mut_ptr().cast(), tmp.len()) };
            if n > 0 {
                let ev = drain_lines_and_classify(line_buf, &tmp[..n as usize]);
                merged = merged.merge(ev);
            } else if n == 0 {
                return AudioReadOutcome::Eof(merged);
            } else {
                match std::io::Error::last_os_error().raw_os_error() {
                    Some(libc::EINTR) => continue,
                    Some(libc::EAGAIN) => return AudioReadOutcome::Active(merged),
                    _ => return AudioReadOutcome::Eof(merged),
                }
            }
        }
    }
}

impl AsFd for AudioWatch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stdout.as_fd()
    }
}

impl Drop for AudioWatch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn set_nonblocking(fd: RawFd) -> bool {
    // SAFETY: `fcntl(F_GETFL / F_SETFL)` on a valid owned file descriptor.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 {
            return false;
        }
        libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == 0
    }
}

#[cfg(test)]
#[path = "hw_watch_tests.rs"]
mod tests;
