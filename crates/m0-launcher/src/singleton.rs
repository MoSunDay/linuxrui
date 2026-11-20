//! Per-session singleton entry (§5.3, ADR 0006): one launcher per
//! graphical session, keyed by ($XDG_RUNTIME_DIR, $WAYLAND_DISPLAY) into a
//! unix socket path. A second invocation forwards its intent (toggle or
//! show) plus any compositor-injected activation token to the owner over
//! one text line and exits; the owner serially processes and dedups. A
//! socket left behind by a crashed owner fails the connect probe and is
//! rebound (self-heal). No D-Bus name ownership in M1 — ADR 0006.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ui_state::{self, UiAction};
use crate::wayland::App;

/// What a second invocation asks the owner to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// §6.1 `--toggle`: open when closed, IME-safe close when open.
    Toggle,
    /// A plain invocation with the owner already open: keep it open.
    Show,
}

pub fn intent_name(intent: Intent) -> &'static str {
    match intent {
        Intent::Toggle => "toggle",
        Intent::Show => "show",
    }
}

/// Message forwarded to the owner (one text line, no framing state).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardRequest {
    pub intent: Intent,
    /// Activation token the compositor injected into this invocation
    /// ($XDG_ACTIVATION_TOKEN); None when it was started without one.
    pub token: Option<String>,
}

pub fn encode(request: &ForwardRequest) -> String {
    format!(
        "m0-toggle-1\t{}\t{}\n",
        intent_name(request.intent),
        request.token.as_deref().unwrap_or("-")
    )
}

pub fn decode(line: &str) -> Result<ForwardRequest, String> {
    let bad = |why: &str| format!("bad singleton message ({why}): {line:?}");
    let mut parts = line.trim_end_matches(['\r', '\n']).split('\t');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("m0-toggle-1"), Some(intent), Some(token), None) => {
            let intent = match intent {
                "toggle" => Intent::Toggle,
                "show" => Intent::Show,
                other => return Err(bad(&format!("unknown intent {other:?}"))),
            };
            let token = (token != "-").then(|| token.to_string());
            Ok(ForwardRequest { intent, token })
        }
        _ => Err(bad("wrong shape")),
    }
}

/// Singleton key: the socket path for this (runtime dir, display) pair.
/// Different runtime dirs or displays never share a socket, so sessions
/// stay isolated; None when the session identity is unknown (singleton
/// disabled, e.g. --query runs or no compositor env).
pub fn socket_path(runtime_dir: Option<PathBuf>, wayland_display: Option<&str>) -> Option<PathBuf> {
    let display = wayland_display?;
    if display.is_empty() {
        return None;
    }
    let key: String = display
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut path = runtime_dir?;
    path.push(format!("m0-launcher-{key}.sock"));
    Some(path)
}

/// What acquiring the singleton produced for this invocation.
pub enum Acquisition {
    /// We are the session's launcher: keep the listener for the owner loop.
    Owner(Owner),
    /// A live owner took the message; exit 0 without mapping a surface.
    Forwarded,
}

/// Owner-side handle: the listening socket (unlink on clean exit) and
/// whether a crashed predecessor's stale socket was recovered.
pub struct Owner {
    pub listener: UnixListener,
    pub path: PathBuf,
    pub recovered: bool,
}

/// Try to become the session owner; otherwise forward `request` to the
/// live owner. A dead socket (crashed owner, §5.3) is detected by the
/// failed connect probe and rebound.
pub fn acquire(path: &Path, request: &ForwardRequest) -> Result<Acquisition, String> {
    match UnixListener::bind(path) {
        Ok(listener) => Ok(Acquisition::Owner(Owner {
            listener,
            path: path.to_path_buf(),
            recovered: false,
        })),
        Err(err) if err.kind() == ErrorKind::AddrInUse => match UnixStream::connect(path) {
            Ok(mut stream) => {
                send_request(&mut stream, request)?;
                Ok(Acquisition::Forwarded)
            }
            Err(_) => {
                // No one answers: stale socket from a crashed owner.
                std::fs::remove_file(path).map_err(|e| format!("remove stale socket: {e}"))?;
                let listener = UnixListener::bind(path)
                    .map_err(|e| format!("rebind singleton socket: {e}"))?;
                Ok(Acquisition::Owner(Owner {
                    listener,
                    path: path.to_path_buf(),
                    recovered: true,
                }))
            }
        },
        Err(err) => Err(format!("bind singleton socket: {err}")),
    }
}

fn send_request(stream: &mut UnixStream, request: &ForwardRequest) -> Result<(), String> {
    stream
        .write_all(encode(request).as_bytes())
        .map_err(|e| format!("forward write: {e}"))?;
    stream
        .shutdown(std::net::Shutdown::Write)
        .map_err(|e| format!("forward shutdown: {e}"))?;
    Ok(())
}

/// Owner side: read one request from an accepted connection. The client
/// half-closes after sending, so read-to-EOF terminates.
pub fn read_request(stream: &mut UnixStream) -> Result<ForwardRequest, String> {
    stream
        .set_read_timeout(Some(Duration::from_millis(250)))
        .map_err(|e| format!("read timeout: {e}"))?;
    let mut buf = String::new();
    stream
        .read_to_string(&mut buf)
        .map_err(|e| format!("forward read: {e}"))?;
    decode(&buf)
}

/// Owner-side resolution of a forwarded intent, pure for tests: a toggle
/// maps to the IME-safe dismissal, a show is a no-op dedup, and anything
/// arriving while the owner is already quitting is dropped (§5.3 serial
/// processing + dedup: a toggle storm must not cancel the close).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolved {
    Dismiss,
    ShowDedup,
    Dropped,
}

pub fn resolve(intent: Intent, quitting: bool) -> Resolved {
    if quitting {
        return Resolved::Dropped;
    }
    match intent {
        Intent::Toggle => Resolved::Dismiss,
        Intent::Show => Resolved::ShowDedup,
    }
}

/// Drain readable forwarded requests from the listen socket and apply
/// them to the owner state (calloop READ callback).
pub fn on_readable(app: &mut App) {
    let Some(owner) = app.singleton_owner.as_ref() else {
        return;
    };
    let mut requests = Vec::new();
    // WouldBlock (or a transient accept error) ends the drain; the socket
    // is level-triggered, so a request racing in re-fires the callback.
    while let Ok((mut stream, _)) = owner.listener.accept() {
        if let Ok(request) = read_request(&mut stream) {
            requests.push(request);
        }
    }
    for request in requests {
        apply(app, request);
    }
}

fn apply(app: &mut App, request: ForwardRequest) {
    if let Some(token) = request.token {
        // Never log the token value; length is enough evidence.
        println!("TOKEN_FORWARD_RECEIVED len={}", token.len());
        app.activation.vault.store_forwarded(token);
    }
    match resolve(request.intent, app.quit.is_some()) {
        Resolved::Dismiss => {
            println!("SINGLETON_TOGGLE_RECEIVED");
            // The IME-safe dismissal path: a composition commits first,
            // exactly like the Esc key (§5.3, no bypassing).
            ui_state::post(&app.ui_hub, UiAction::Dismiss);
        }
        Resolved::ShowDedup => println!("SINGLETON_SHOW_DEDUP"),
        Resolved::Dropped => println!(
            "SINGLETON_CLOSING_DEDUP intent={}",
            intent_name(request.intent)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("m0-singleton-test-{}-{}", std::process::id(), tag));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn codec_roundtrips_all_shapes() {
        for request in [
            ForwardRequest {
                intent: Intent::Toggle,
                token: None,
            },
            ForwardRequest {
                intent: Intent::Toggle,
                token: Some("tok-1".into()),
            },
            ForwardRequest {
                intent: Intent::Show,
                token: None,
            },
        ] {
            assert_eq!(decode(&encode(&request)).unwrap(), request);
        }
    }

    #[test]
    fn codec_rejects_malformed_lines() {
        assert!(decode("").is_err());
        assert!(decode("m0-toggle-1\ttoggle").is_err());
        assert!(decode("m0-toggle-1\tlaunch\t-").is_err());
        assert!(decode("other-1\ttoggle\t-\n").is_err());
        // The token field is one field: embedded separators change shape.
        assert!(decode("m0-toggle-1\ttoggle\t-\textra\n").is_err());
    }

    #[test]
    fn socket_path_keys_by_session_identity() {
        let runtime = tempdir("path");
        let path = socket_path(Some(runtime.clone()), Some("wayland-3")).unwrap();
        assert_eq!(path, runtime.join("m0-launcher-wayland-3.sock"));
        // Weird display names are sanitized into the key, not rejected.
        let weird = socket_path(Some(runtime.clone()), Some("a/b c")).unwrap();
        assert_eq!(weird, runtime.join("m0-launcher-a_b_c.sock"));
        // Unknown identity disables the singleton instead of guessing.
        assert_eq!(socket_path(Some(runtime.clone()), None), None);
        assert_eq!(socket_path(Some(runtime.clone()), Some("")), None);
        assert_eq!(socket_path(None, Some("wayland-0")), None);
    }

    #[test]
    fn acquire_owner_then_forwarder() {
        let dir = tempdir("acquire");
        let path = dir.join("s.sock");
        let request = ForwardRequest {
            intent: Intent::Toggle,
            token: None,
        };
        // First caller becomes the owner.
        let Acquisition::Owner(owner) = acquire(&path, &request).unwrap() else {
            panic!("first acquire must own");
        };
        assert!(!owner.recovered);
        // Second caller forwards to the live owner and exits.
        matches!(acquire(&path, &request), Ok(Acquisition::Forwarded));
        drop(owner);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn acquire_self_heals_a_stale_socket() {
        let dir = tempdir("stale");
        let path = dir.join("s.sock");
        // Simulate a crashed owner: a socket file with no listener behind
        // it (dropping UnixListener keeps the file).
        let dead = UnixListener::bind(&path).unwrap();
        drop(dead);
        let request = ForwardRequest {
            intent: Intent::Toggle,
            token: None,
        };
        let Acquisition::Owner(owner) = acquire(&path, &request).unwrap() else {
            panic!("stale socket must be recovered");
        };
        assert!(owner.recovered);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn resolve_dedups_and_never_cancels_a_close() {
        assert_eq!(resolve(Intent::Toggle, false), Resolved::Dismiss);
        assert_eq!(resolve(Intent::Show, false), Resolved::ShowDedup);
        // While quitting, even a fresh toggle is dropped: the close cannot
        // be cancelled, and no reopen is queued behind it.
        assert_eq!(resolve(Intent::Toggle, true), Resolved::Dropped);
        assert_eq!(resolve(Intent::Show, true), Resolved::Dropped);
    }

    #[test]
    fn read_request_parses_a_real_send() {
        let dir = tempdir("io");
        let path = dir.join("s.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let request = ForwardRequest {
            intent: Intent::Toggle,
            token: Some("tok".into()),
        };
        let mut client = UnixStream::connect(&path).unwrap();
        send_request(&mut client, &request).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        assert_eq!(read_request(&mut stream).unwrap(), request);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }
}
