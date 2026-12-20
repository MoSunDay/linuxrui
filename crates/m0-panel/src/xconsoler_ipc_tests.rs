//! Unit tests for `xconsoler_ipc`: session socket paths, `xc-ipc-1` toggle /
//! dismiss framing, liveness probe, legacy launcher fallback, binary resolution,
//! and active-pill state transitions.

use std::fs;
use std::io::Read;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;

use crate::xconsoler_ipc::{
    dismiss_legacy_launcher_at, encode_intent, is_xconsoler_open_at, legacy_launcher_socket_path,
    mark_dismissed, mark_toggled, resolve_xconsoler_command, send_xconsoler_intent,
    xconsoler_socket_path, LauncherState,
};

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("m0-panel-xc-ipc-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn socket_paths_sanitize_display_and_match_xconsoler_convention() {
    let rt = PathBuf::from("/run/user/1000");
    assert_eq!(
        xconsoler_socket_path(Some(rt.clone()), Some("wayland-1")),
        Some(PathBuf::from("/run/user/1000/xconsoler-wayland-1.sock"))
    );
    assert_eq!(
        xconsoler_socket_path(Some(rt.clone()), Some("a/b c")),
        Some(PathBuf::from("/run/user/1000/xconsoler-a_b_c.sock"))
    );
    assert_eq!(
        legacy_launcher_socket_path(Some(rt.clone()), Some("wayland-1")),
        Some(PathBuf::from("/run/user/1000/m0-launcher-wayland-1.sock"))
    );
    assert_eq!(xconsoler_socket_path(Some(rt), Some("")), None);
    assert_eq!(xconsoler_socket_path(None, Some("wayland-1")), None);
}

#[test]
fn send_toggle_dismiss_and_open_probe_roundtrip_over_unix_socket() {
    let dir = tmp_dir("roundtrip");
    let sock = dir.join("xconsoler-wayland-0.sock");
    assert!(!is_xconsoler_open_at(&sock));
    assert!(!send_xconsoler_intent(&sock, "dismiss"));

    let listener = UnixListener::bind(&sock).unwrap();
    assert!(is_xconsoler_open_at(&sock));
    let (_probe_stream, _) = listener.accept().unwrap();

    assert!(send_xconsoler_intent(&sock, "toggle"));
    let (mut s1, _) = listener.accept().unwrap();
    let mut msg1 = String::new();
    s1.read_to_string(&mut msg1).unwrap();
    assert_eq!(msg1, encode_intent("toggle"));
    assert_eq!(msg1, "xc-ipc-1\ttoggle\t-\n");

    assert!(send_xconsoler_intent(&sock, "dismiss"));
    let (mut s2, _) = listener.accept().unwrap();
    let mut msg2 = String::new();
    s2.read_to_string(&mut msg2).unwrap();
    assert_eq!(msg2, "xc-ipc-1\tdismiss\t-\n");

    drop(listener);
    // Stale socket file left behind after drop reports closed & send fails cleanly.
    assert!(!is_xconsoler_open_at(&sock));
    assert!(!send_xconsoler_intent(&sock, "dismiss"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn legacy_launcher_dismiss_writes_old_toggle_protocol_when_present() {
    let dir = tmp_dir("legacy");
    let sock = dir.join("m0-launcher-wayland-0.sock");
    assert!(!dismiss_legacy_launcher_at(&sock));

    let listener = UnixListener::bind(&sock).unwrap();
    assert!(dismiss_legacy_launcher_at(&sock));
    let (mut stream, _) = listener.accept().unwrap();
    let mut msg = String::new();
    stream.read_to_string(&mut msg).unwrap();
    assert_eq!(msg, "m0-toggle-1\ttoggle\t-\n");

    drop(listener);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn resolve_command_prefers_override_then_sibling_then_path_then_default() {
    let dir = tmp_dir("cmd");
    let sib = dir.join("m0-xconsoler");
    fs::write(&sib, b"#!/bin/sh\n").unwrap();

    assert_eq!(
        resolve_xconsoler_command(Some("/custom/xc"), Some(&dir), None),
        "/custom/xc"
    );
    assert_eq!(
        resolve_xconsoler_command(None, Some(&dir), None),
        sib.display().to_string()
    );
    assert_eq!(
        resolve_xconsoler_command(None, None, Some("")),
        "m0-xconsoler"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn launcher_state_tracks_toggle_and_dismiss_dirty_transitions() {
    let mut st = LauncherState::default();
    let mut dirty = false;

    mark_toggled(&mut st, true, &mut dirty);
    assert!(st.active && dirty);

    dirty = false;
    mark_toggled(&mut st, false, &mut dirty);
    assert!(!st.active && dirty);

    dirty = false;
    mark_dismissed(&mut st, &mut dirty);
    assert!(!st.active && !dirty);

    mark_toggled(&mut st, true, &mut dirty);
    dirty = false;
    mark_dismissed(&mut st, &mut dirty);
    assert!(!st.active && dirty);
}
