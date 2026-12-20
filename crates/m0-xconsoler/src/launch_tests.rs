//! Unit tests for `app_provider` (XDG filtering, priority shadowing, zh/pinyin
//! matching, `--boost` frequency tie-breaking) and `activation` (one-shot
//! `TokenVault`, `M0_TERMINAL` quoting, `launch-core` field expansion,
//! `XDG_ACTIVATION_TOKEN`/`DESKTOP_STARTUP_ID` propagation, non-blocking child
//! reaping, and `SIGCHLD` preservation).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use launch_core::LaunchPlan;
use xconsoler_core::hooks::build_app_meta;

use crate::activation::{
    decide, drain_reaper, new_reaper, plan_desktop_launch, reaper_stats, resolve_terminal_adapter,
    spawn_plan, store_forwarded, store_fresh, take_once, TokenDecision, TokenVault,
};
use crate::app_provider::{
    find_record, rank_query_with_boost, scan_catalog_with_env, DesktopAppRecord,
};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("m0-xc-launch-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample_record(exec: &str, terminal: bool) -> DesktopAppRecord {
    DesktopAppRecord {
        meta: build_app_meta(
            "demo.desktop".into(),
            "Demo".into(),
            None,
            None,
            None,
            "/tmp/demo.desktop".into(),
            vec![],
            false,
        ),
        desktop_id: "demo.desktop".into(),
        source_path: PathBuf::from("/tmp/demo.desktop"),
        display_name: "Demo".into(),
        exec: Some(exec.into()),
        working_dir: None,
        icon: Some("demo-icon".into()),
        terminal,
        dbus_activatable: false,
    }
}

#[test]
fn scan_filters_hidden_nodisplay_tryexec_and_supports_zh_pinyin_and_boost() {
    let hi = temp_dir("hi");
    let lo = temp_dir("lo");
    fs::write(
        hi.join("wechat.desktop"),
        "[Desktop Entry]\nType=Application\nName=WeChat\nName[zh_CN]=微信\nGenericName[zh_CN]=即时通讯\nExec=/bin/true %u\nPath=/tmp\n",
    )
    .unwrap();
    fs::write(
        hi.join("hidden.desktop"),
        "[Desktop Entry]\nType=Application\nName=Hidden\nExec=/bin/true\nHidden=true\n",
    )
    .unwrap();
    fs::write(
        hi.join("nodisp.desktop"),
        "[Desktop Entry]\nType=Application\nName=NoDisp\nExec=/bin/true\nNoDisplay=true\n",
    )
    .unwrap();
    fs::write(
        hi.join("badtry.desktop"),
        "[Desktop Entry]\nType=Application\nName=BadTry\nExec=/bin/true\nTryExec=nosuchbin_m0_xc_999\n",
    )
    .unwrap();
    fs::write(
        lo.join("wechat.desktop"),
        "[Desktop Entry]\nType=Application\nName=OldWeChat\nExec=/bin/false\n",
    )
    .unwrap();
    fs::write(
        lo.join("alpha.desktop"),
        "[Desktop Entry]\nType=Application\nName=Tool Alpha\nExec=/bin/true\n",
    )
    .unwrap();
    fs::write(
        lo.join("beta.desktop"),
        "[Desktop Entry]\nType=Application\nName=Tool Beta\nExec=/bin/true\n",
    )
    .unwrap();

    let cat = scan_catalog_with_env(
        &[hi.clone(), lo.clone()],
        Some("zh_CN.UTF-8"),
        None,
        Some("/bin:/usr/bin"),
    );
    assert_eq!(cat.records.len(), 3);
    let wx = rank_query_with_boost(&cat, "wx", &[], 10);
    assert_eq!(wx[0], ("wechat.desktop".to_string(), "微信".to_string()));
    let rec = find_record(
        &cat,
        &cat.records
            .iter()
            .find(|r| r.desktop_id == "wechat.desktop")
            .unwrap()
            .meta,
    )
    .unwrap();
    assert_eq!(rec.exec.as_deref(), Some("/bin/true %u"));
    assert_eq!(rec.working_dir.as_deref(), Some(Path::new("/tmp")));

    // Under en_US locale, Chinese pinyin `wx` still resolves WeChat.
    let cat_en = scan_catalog_with_env(
        std::slice::from_ref(&hi),
        Some("en_US.UTF-8"),
        None,
        Some("/bin:/usr/bin"),
    );
    assert_eq!(
        rank_query_with_boost(&cat_en, "wx", &[], 5)[0].0,
        "wechat.desktop"
    );

    // Boost breaks tie between equally scored apps.
    let boosted = rank_query_with_boost(&cat, "tool", &["beta.desktop".to_string()], 10);
    assert_eq!(boosted[0].0, "beta.desktop");

    let _ = fs::remove_dir_all(&hi);
    let _ = fs::remove_dir_all(&lo);
}

#[test]
fn activation_decide_and_one_shot_vault_enforce_non_replay() {
    assert_eq!(
        decide(false, false, Some(7)),
        TokenDecision::Omit {
            reason: "no-xdg-activation"
        }
    );
    assert_eq!(
        decide(true, false, None),
        TokenDecision::Omit {
            reason: "no-input-serial"
        }
    );
    assert_eq!(
        decide(true, false, Some(7)),
        TokenDecision::RequestFresh { serial: 7 }
    );

    let mut vault = TokenVault::default();
    store_forwarded(&mut vault, "fwd-1".into());
    store_fresh(&mut vault, "fresh-1".into());
    assert_eq!(take_once(&mut vault).as_deref(), Some("fresh-1"));
    assert_eq!(take_once(&mut vault).as_deref(), Some("fwd-1"));
    assert_eq!(take_once(&mut vault), None);
}

#[test]
fn terminal_adapter_and_launch_core_plan_expand_correctly() {
    assert_eq!(resolve_terminal_adapter(None), Ok(None));
    assert_eq!(resolve_terminal_adapter(Some("  ")), Ok(None));
    assert_eq!(
        resolve_terminal_adapter(Some("foot -a \"my term\" -e")).unwrap(),
        Some(vec![
            "foot".into(),
            "-a".into(),
            "my term".into(),
            "-e".into()
        ])
    );
    assert!(resolve_terminal_adapter(Some("foot -e %f")).is_err());

    let rec = sample_record("/bin/echo %c %i %k 100%%", false);
    let plan = plan_desktop_launch(&rec, Some("tok-abc"), None).unwrap();
    assert_eq!(
        plan.argv,
        vec![
            "/bin/echo",
            "Demo",
            "--icon",
            "demo-icon",
            "/tmp/demo.desktop",
            "100%"
        ]
    );
    assert_eq!(
        plan.activation_env,
        Some(("tok-abc".to_string(), "XDG_ACTIVATION_TOKEN"))
    );

    let term_rec = sample_record("htop", true);
    assert!(plan_desktop_launch(&term_rec, None, None).is_err());
    let adapter = vec!["foot".to_string(), "-e".to_string()];
    let wrapped = plan_desktop_launch(&term_rec, None, Some(&adapter)).unwrap();
    assert_eq!(wrapped.argv, vec!["foot", "-e", "htop"]);
}

#[test]
fn spawn_exports_tokens_reaps_children_and_preserves_sigchld() {
    let env_out = std::env::temp_dir().join(format!("m0-xc-act-env-{}", std::process::id()));
    let plan = LaunchPlan {
        argv: vec![
            "/bin/sh".into(),
            "-c".into(),
            format!("env > {}", env_out.display()),
        ],
        working_directory: None,
        activation_env: Some(("unit-token-xyz".into(), "XDG_ACTIVATION_TOKEN")),
        dbus: None,
    };
    let reaper = new_reaper();
    assert_eq!(spawn_plan(&plan, &reaper).unwrap(), "/bin/sh");
    assert!(drain_reaper(&reaper, Duration::from_secs(3)));
    assert_eq!(reaper_stats(&reaper), (1, 1));

    let env_dump = fs::read_to_string(&env_out).unwrap();
    let _ = fs::remove_file(&env_out);
    assert!(env_dump
        .lines()
        .any(|l| l == "XDG_ACTIVATION_TOKEN=unit-token-xyz"));
    assert!(env_dump
        .lines()
        .any(|l| l == "DESKTOP_STARTUP_ID=unit-token-xyz"));

    // Proves SIGCHLD was NOT ignored: Command::output() captures exit cleanly.
    let out = Command::new("/bin/sh")
        .args(["-c", "printf ok"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, b"ok");
}
