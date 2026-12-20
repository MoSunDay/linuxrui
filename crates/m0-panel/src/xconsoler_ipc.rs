//! Non-blocking per-session IPC bridge between `m0-panel`'s top-left
//! 「应用」/Apps pill and `xconsoler` (`m0-xconsoler` / standalone `xconsoler`).
//!
//! Uses `$XDG_RUNTIME_DIR/xconsoler-<WAYLAND_DISPLAY>.sock` (`xc-ipc-1`) with a
//! strict `<= 25ms` timeout so `m0-panel`'s `calloop` main thread never blocks.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::power_menu;

const XCONSOLER_PROTO: &str = "xc-ipc-1";
const LEGACY_TOGGLE_LINE: &[u8] = b"m0-toggle-1\ttoggle\t-\n";
const IPC_TIMEOUT: Duration = Duration::from_millis(25);
const LAUNCH_GRACE: Duration = Duration::from_millis(600);
const RECONCILE_INTERVAL: Duration = Duration::from_millis(400);
const LAUNCH_ARGS: &[&str] = &["--toggle", "--close-on-focus-loss"];

/// Active-pill state tracker for the top-left Apps button (zero socket storms).
#[derive(Debug, Default, Clone, Copy)]
pub struct LauncherState {
    pub active: bool,
    pending_until: Option<Instant>,
    last_reconcile: Option<Instant>,
}

fn cached_xconsoler_socket() -> Option<&'static Path> {
    static SOCK: OnceLock<Option<PathBuf>> = OnceLock::new();
    SOCK.get_or_init(|| {
        let (rt, disp) = env_session();
        xconsoler_socket_path(rt, disp.as_deref())
    })
    .as_deref()
}

/// Fast stat-only check whether the session's `xconsoler` socket file exists
/// (never opens a Unix connection or wakes `m0-xconsoler`).
pub fn has_active_socket() -> bool {
    cached_xconsoler_socket().is_some_and(Path::exists)
}

fn sanitize_display(display: Option<&str>) -> Option<String> {
    let d = display?.trim();
    if d.is_empty() {
        return None;
    }
    Some(
        d.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect(),
    )
}

fn session_socket(
    runtime_dir: Option<PathBuf>,
    display: Option<&str>,
    prefix: &str,
) -> Option<PathBuf> {
    let key = sanitize_display(display)?;
    let mut path = runtime_dir?;
    path.push(format!("{prefix}-{key}.sock"));
    Some(path)
}

/// Compute `$XDG_RUNTIME_DIR/xconsoler-<display>.sock`.
pub fn xconsoler_socket_path(runtime_dir: Option<PathBuf>, display: Option<&str>) -> Option<PathBuf> {
    session_socket(runtime_dir, display, "xconsoler")
}

/// Compute legacy `$XDG_RUNTIME_DIR/m0-launcher-<display>.sock` for fallback dismissal.
pub fn legacy_launcher_socket_path(
    runtime_dir: Option<PathBuf>,
    display: Option<&str>,
) -> Option<PathBuf> {
    session_socket(runtime_dir, display, "m0-launcher")
}

fn env_session() -> (Option<PathBuf>, Option<String>) {
    (
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
        std::env::var("WAYLAND_DISPLAY").ok(),
    )
}

/// Encode one `xc-ipc-1` wire frame (`toggle` / `dismiss` / `show` / `settings`).
pub fn encode_intent(intent: &str) -> String {
    format!("{XCONSOLER_PROTO}\t{intent}\t-\n")
}

fn write_socket_line(path: &Path, payload: &[u8]) -> bool {
    if !path.exists() {
        return false;
    }
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(IPC_TIMEOUT));
    let _ = stream.set_read_timeout(Some(IPC_TIMEOUT));
    if stream.write_all(payload).is_ok() {
        let _ = stream.shutdown(std::net::Shutdown::Write);
        return true;
    }
    false
}

/// Send one `xc-ipc-1` intent to a live socket at `path` (bounded `<= 25ms`).
pub fn send_xconsoler_intent(path: &Path, intent: &str) -> bool {
    write_socket_line(path, encode_intent(intent).as_bytes())
}

/// Non-blocking liveness probe for `xconsoler`'s session socket (used in tests).
#[cfg(test)]
pub fn is_xconsoler_open_at(path: &Path) -> bool {
    path.exists() && UnixStream::connect(path).is_ok()
}

/// Dismiss a legacy `m0-launcher` socket at `path` if still listening.
pub fn dismiss_legacy_launcher_at(path: &Path) -> bool {
    write_socket_line(path, LEGACY_TOGGLE_LINE)
}

/// Best-effort dismissal of a legacy `m0-launcher` instance if still running.
pub fn dismiss_legacy_launcher() -> bool {
    let (rt, disp) = env_session();
    legacy_launcher_socket_path(rt, disp.as_deref())
        .as_deref()
        .is_some_and(dismiss_legacy_launcher_at)
}

/// Resolve executable: `M0_XCONSOLER_BIN` → sibling `m0-xconsoler` → PATH
/// `m0-xconsoler` → PATH `xconsoler` → `"m0-xconsoler"`.
pub fn resolve_xconsoler_command(
    override_bin: Option<&str>,
    sibling_dir: Option<&Path>,
    path_env: Option<&str>,
) -> String {
    if let Some(bin) = override_bin.map(str::trim).filter(|s| !s.is_empty()) {
        return bin.to_string();
    }
    if let Some(sib) = sibling_dir.map(|d| d.join("m0-xconsoler")).filter(|p| p.is_file()) {
        return sib.display().to_string();
    }
    for name in ["m0-xconsoler", "xconsoler"] {
        if desktop_entry::find_in_path(name, path_env).is_some() {
            return name.to_string();
        }
    }
    "m0-xconsoler".to_string()
}

fn cached_xconsoler_command() -> &'static str {
    static CMD: OnceLock<String> = OnceLock::new();
    CMD.get_or_init(|| {
        let override_bin = std::env::var("M0_XCONSOLER_BIN").ok();
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let path_env = std::env::var("PATH").ok();
        resolve_xconsoler_command(
            override_bin.as_deref(),
            exe_dir.as_deref(),
            path_env.as_deref(),
        )
    })
}

/// Toggle `xconsoler`: dismiss via IPC when running (`false`), else cold-start (`true`).
pub fn toggle_xconsoler() -> bool {
    let _ = dismiss_legacy_launcher();
    if let Some(sock) = cached_xconsoler_socket() {
        if send_xconsoler_intent(sock, "toggle") {
            return false;
        }
    }
    power_menu::spawn_detached(cached_xconsoler_command(), LAUNCH_ARGS);
    true
}

/// Non-blocking toggle for the Wayland event loop: predicts open/close state
/// immediately from the cached socket file stat and offloads Unix socket I/O
/// + fallback cold-start to a detached thread so bar clicks never block.
pub fn toggle_xconsoler_async() -> bool {
    let likely_open = has_active_socket();
    std::thread::spawn(|| {
        let _ = toggle_xconsoler();
    });
    !likely_open
}

/// Dismiss a running `xconsoler` (and legacy `m0-launcher`) without spawning.
pub fn dismiss_xconsoler() -> bool {
    let legacy = dismiss_legacy_launcher();
    let live = cached_xconsoler_socket().is_some_and(|p| send_xconsoler_intent(p, "dismiss"));
    live || legacy
}

/// Non-blocking dismissal for the Wayland event loop.
pub fn dismiss_xconsoler_async() {
    std::thread::spawn(|| {
        let _ = dismiss_xconsoler();
    });
}

pub fn mark_toggled(state: &mut LauncherState, opened: bool, dirty: &mut bool) {
    state.pending_until = opened.then(|| Instant::now() + LAUNCH_GRACE);
    if state.active != opened {
        state.active = opened;
        *dirty = true;
    }
}

pub fn mark_dismissed(state: &mut LauncherState, dirty: &mut bool) {
    state.pending_until = None;
    if state.active {
        state.active = false;
        *dirty = true;
    }
}

/// Reconcile `LauncherState` against socket presence without opening any Unix
/// connections (throttled stat-only check avoids waking `m0-xconsoler` during
/// high-frequency pointer motion over the panel).
pub fn reconcile_launcher_state(state: &mut LauncherState, dirty: &mut bool) {
    let now = Instant::now();
    if state.pending_until.is_none()
        && state
            .last_reconcile
            .is_some_and(|t| now.saturating_duration_since(t) < RECONCILE_INTERVAL)
    {
        return;
    }
    state.last_reconcile = Some(now);
    let open = has_active_socket();
    if open {
        state.pending_until = None;
    } else if state.pending_until.is_some_and(|dl| now < dl) {
        return;
    } else {
        state.pending_until = None;
    }
    if state.active != open {
        state.active = open;
        *dirty = true;
    }
}
