//! End-to-end integration tests for `m0-xconsoler`'s `desktop-entry` +
//! `launch-core` + `xdg-activation-v1` launch chain (never touches the user's
//! live `~/xconsoler/store.json`).

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_m0-xconsoler")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("m0-xc-e2e-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn cli_query_and_boost_use_desktop_entry_with_zh_pinyin() {
    let dir = temp_dir("query");
    let apps = dir.join("apps");
    fs::create_dir_all(&apps).unwrap();
    fs::write(
        apps.join("wechat.desktop"),
        "[Desktop Entry]\nType=Application\nName=WeChat\nName[zh_CN]=微信\nExec=/bin/true\n",
    )
    .unwrap();
    fs::write(
        apps.join("term-a.desktop"),
        "[Desktop Entry]\nType=Application\nName=Term Alpha\nExec=/bin/true\n",
    )
    .unwrap();
    fs::write(
        apps.join("term-b.desktop"),
        "[Desktop Entry]\nType=Application\nName=Term Beta\nExec=/bin/true\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .env("LC_ALL", "zh_CN.UTF-8")
        .args(["--apps-dir", apps.to_str().unwrap(), "--query", "wx"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), "wechat.desktop\t微信");

    let boosted = Command::new(bin())
        .args([
            "--apps-dir",
            apps.to_str().unwrap(),
            "--query",
            "term",
            "--boost",
            "term-b.desktop",
        ])
        .output()
        .unwrap();
    assert!(boosted.status.success());
    let lines: Vec<&str> = std::str::from_utf8(&boosted.stdout)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(lines[0], "term-b.desktop\tTerm Beta");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn live_wayland_launch_forwards_token_records_history_and_keeps_open_on_error() {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        eprintln!("skipping live Wayland test: WAYLAND_DISPLAY not set");
        return;
    }

    let dir = temp_dir("wayland");
    let apps = dir.join("apps");
    fs::create_dir_all(&apps).unwrap();
    let store_ok = dir.join("store-ok.json");
    let store_fail = dir.join("store-fail.json");
    let marker = dir.join("launched-env.txt");

    fs::write(
        apps.join("wechat.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=WeChat\nName[zh_CN]=微信\nExec=/bin/sh -c \"printf '%%s|%%s' $XDG_ACTIVATION_TOKEN $DESKTOP_STARTUP_ID > {}\"\n",
            marker.display()
        ),
    )
    .unwrap();
    fs::write(
        apps.join("broken.desktop"),
        "[Desktop Entry]\nType=Application\nName=BrokenDemo\nExec=/nonexistent/m0_xc_missing_bin\n",
    )
    .unwrap();

    // 1. Successful launch via bare pinyin `wx` + Enter: auto-closes overlay,
    //    exports XDG_ACTIVATION_TOKEN & DESKTOP_STARTUP_ID, writes store.json.
    let ok_out = Command::new(bin())
        .env("LC_ALL", "zh_CN.UTF-8")
        .env("XDG_ACTIVATION_TOKEN", "e2e-live-tok-42")
        .args([
            "--apps-dir",
            apps.to_str().unwrap(),
            "--store",
            store_ok.to_str().unwrap(),
            "--inject-text",
            "sleep0.08;commit:wx",
            "--inject-keys",
            "sleep0.18,Return",
            "--inject-delay-ms",
            "40",
        ])
        .output()
        .unwrap();
    assert!(
        ok_out.status.success(),
        "live Wayland launch failed: {}",
        String::from_utf8_lossy(&ok_out.stderr)
    );

    let deadline = Instant::now() + Duration::from_secs(3);
    while !marker.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let exported = fs::read_to_string(&marker).expect("launched app wrote marker file");
    let (xdg_tok, startup_id) = exported
        .split_once('|')
        .expect("marker contains XDG_ACTIVATION_TOKEN|DESKTOP_STARTUP_ID");
    assert!(
        !xdg_tok.is_empty(),
        "launched app must receive a non-empty activation token"
    );
    assert_eq!(
        xdg_tok, startup_id,
        "DESKTOP_STARTUP_ID must mirror XDG_ACTIVATION_TOKEN"
    );
    // On a live compositor with keyboard focus & xdg-activation-v1, a fresh
    // compositor-minted token wins; otherwise the forwarded fallback token is used.
    let is_fresh_compositor_token = xdg_tok.len() >= 16 && xdg_tok != "e2e-live-tok-42";
    assert!(
        is_fresh_compositor_token || xdg_tok == "e2e-live-tok-42",
        "unexpected activation token length={}",
        xdg_tok.len()
    );

    let saved = fs::read_to_string(&store_ok).expect("isolated store.json written");
    assert!(saved.contains("\"alias\": \"app\""), "saved store: {saved}");

    // 2. Failed launch keeps overlay open until Esc and writes no history.
    let fail_start = Instant::now();
    let fail_out = Command::new(bin())
        .args([
            "--apps-dir",
            apps.to_str().unwrap(),
            "--store",
            store_fail.to_str().unwrap(),
            "--inject-text",
            "sleep0.08;commit:broken",
            "--inject-keys",
            "sleep0.18,Return,sleep0.18,Esc",
            "--inject-delay-ms",
            "40",
        ])
        .output()
        .unwrap();
    let fail_elapsed = fail_start.elapsed();
    assert!(
        fail_out.status.success(),
        "live Wayland failure-recovery run failed: {}",
        String::from_utf8_lossy(&fail_out.stderr)
    );
    assert!(
        fail_elapsed >= Duration::from_millis(280),
        "failed launch must keep overlay open until Esc (elapsed={fail_elapsed:?})"
    );
    if store_fail.exists() {
        let content = fs::read_to_string(&store_fail).unwrap();
        assert!(
            content.contains("\"history\": []") && !content.contains("BrokenDemo"),
            "failed launch must not persist history: {content}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
