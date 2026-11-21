//! Offline unit tests for tokenization semantics surfaced through
//! `plan_launch`: quoting, escaping, file-list spreading, icon/name codes,
//! deprecated and unknown codes, and the explicit terminal refusal.

use crate::{
    bus_name_from_desktop_id, plan_launch, LaunchFile, LaunchPlanError, LaunchRequest, TokenKind,
};

fn plan(exec: &str) -> LaunchRequest<'_> {
    LaunchRequest {
        exec,
        ..Default::default()
    }
}

fn argv(exec: &str) -> Vec<String> {
    plan_launch(&plan(exec)).expect("plan").argv
}

#[test]
fn quoting_and_escaping_survive_into_argv() {
    assert_eq!(argv("prog"), ["prog"]);
    assert_eq!(argv("prog \"one two\" three"), ["prog", "one two", "three"]);
    assert_eq!(argv("prog --title=\"My App\""), ["prog", "--title=My App"]);
    assert_eq!(
        argv("prog a\\ b \\'q\\' \\\\"),
        ["prog", "a b", "'q'", "\\"]
    );
}

#[test]
fn single_file_codes_take_first_file() {
    let mut req = plan("prog --open %f");
    req.files = vec![
        LaunchFile::Path("/tmp/a.txt".into()),
        LaunchFile::Path("/tmp/b.txt".into()),
    ];
    assert_eq!(
        plan_launch(&req).unwrap().argv,
        ["prog", "--open", "/tmp/a.txt"]
    );
    let mut req = plan("prog %u");
    req.files = vec![LaunchFile::Uri("https://example.com/x".into())];
    assert_eq!(
        plan_launch(&req).unwrap().argv,
        ["prog", "https://example.com/x"]
    );
}

#[test]
fn file_list_codes_spread_into_separate_arguments() {
    let mut req = plan("prog --files %F");
    req.files = vec![
        LaunchFile::Path("/a".into()),
        LaunchFile::Path("/b".into()),
        LaunchFile::Path("/c".into()),
    ];
    assert_eq!(
        plan_launch(&req).unwrap().argv,
        ["prog", "--files", "/a", "/b", "/c"]
    );
    let mut req = plan("prog %U");
    req.files = vec![
        LaunchFile::Uri("https://a".into()),
        LaunchFile::Uri("https://b".into()),
    ];
    assert_eq!(
        plan_launch(&req).unwrap().argv,
        ["prog", "https://a", "https://b"]
    );
}

#[test]
fn missing_files_remove_the_code_argument_only() {
    // Per spec only the argument containing the field code is removed;
    // neighbouring flags stay (the spawner may still surface them).
    let req = plan("prog --open %f end");
    assert_eq!(plan_launch(&req).unwrap().argv, ["prog", "--open", "end"]);
    let req = plan("prog --file=%f");
    assert_eq!(plan_launch(&req).unwrap().argv, ["prog"]);
    let req = plan("prog %F");
    assert_eq!(plan_launch(&req).unwrap().argv, ["prog"]);
}

#[test]
fn icon_code_yields_zero_or_two_arguments() {
    let req = plan("prog %i start");
    assert_eq!(plan_launch(&req).unwrap().argv, ["prog", "start"]);
    let mut req = plan("prog %i start");
    req.icon = Some("org.example.Icon");
    assert_eq!(
        plan_launch(&req).unwrap().argv,
        ["prog", "--icon", "org.example.Icon", "start"]
    );
}

#[test]
fn name_code_uses_caller_resolved_localization() {
    let mut req = plan("prog --title %c");
    req.display_name = Some("示例编辑器");
    assert_eq!(
        plan_launch(&req).unwrap().argv,
        ["prog", "--title", "示例编辑器"]
    );
    let req = plan("prog %c");
    assert_eq!(
        plan_launch(&req).unwrap().argv,
        ["prog"],
        "missing name drops the arg"
    );
}

#[test]
fn desktop_path_code_uses_location_or_drops() {
    let mut req = plan("prog %k");
    req.desktop_file_path = Some("/usr/share/applications/x.desktop");
    assert_eq!(
        plan_launch(&req).unwrap().argv,
        ["prog", "/usr/share/applications/x.desktop"]
    );
    let req = plan("prog %k");
    assert_eq!(plan_launch(&req).unwrap().argv, ["prog"]);
}

#[test]
fn percent_percent_is_literal() {
    // `%%` collapses to one `%`; it does not escape the following space.
    assert_eq!(argv("prog 100%% of\\ it"), ["prog", "100%", "of it"]);
}

#[test]
fn deprecated_codes_are_deleted() {
    assert_eq!(argv("prog %d %D %n %N %v %m keep"), ["prog", "keep"]);
    assert_eq!(
        argv("prog --icon=%i"),
        ["prog"],
        "embedded icon without Icon drops the arg"
    );
}

#[test]
fn unknown_codes_are_rejected() {
    assert_eq!(
        plan_launch(&plan("prog %z")).unwrap_err(),
        LaunchPlanError::UnknownFieldCode { code: "%z".into() }
    );
    assert_eq!(
        plan_launch(&plan("prog trailing%")).unwrap_err(),
        LaunchPlanError::UnknownFieldCode { code: "%".into() }
    );
}

#[test]
fn terminal_true_is_explicitly_unsupported() {
    let mut req = plan("prog %f");
    req.terminal = true;
    req.display_name = Some("Terminal App");
    match plan_launch(&req).unwrap_err() {
        LaunchPlanError::UnsupportedTerminal { entry_hint } => {
            assert_eq!(entry_hint, "Terminal App");
        }
        other => panic!("expected UnsupportedTerminal, got {other:?}"),
    }
}

#[test]
fn tokenize_and_empty_errors_are_diagnosable() {
    assert!(matches!(
        plan_launch(&plan("prog \"oops")).unwrap_err(),
        LaunchPlanError::Tokenize { .. }
    ));
    assert_eq!(
        plan_launch(&plan("   ")).unwrap_err(),
        LaunchPlanError::EmptyExec
    );
}

#[test]
fn activation_token_metadata_uses_the_right_env_var() {
    let mut req = plan("prog");
    req.activation = Some(("wayland-token-1", TokenKind::XdgActivationToken));
    let planned = plan_launch(&req).unwrap();
    assert_eq!(
        planned
            .activation_env
            .as_ref()
            .map(|(v, k)| (v.as_str(), *k)),
        Some(("wayland-token-1", "XDG_ACTIVATION_TOKEN"))
    );
    let mut req = plan("prog");
    req.activation = Some(("legacy-id", TokenKind::DesktopStartupId));
    let planned = plan_launch(&req).unwrap();
    assert_eq!(
        planned.activation_env.as_ref().map(|(_, k)| *k),
        Some("DESKTOP_STARTUP_ID")
    );
    let planned = plan_launch(&plan("prog")).unwrap();
    assert!(planned.activation_env.is_none());
}

#[test]
fn working_directory_is_carried_into_the_plan() {
    let mut req = plan("prog");
    req.working_directory = Some(std::path::Path::new("/tmp"));
    let planned = plan_launch(&req).unwrap();
    assert_eq!(
        planned.working_directory.as_deref(),
        Some(std::path::Path::new("/tmp"))
    );
}

#[test]
fn terminal_adapter_prefix_wraps_the_entry_argv() {
    let adapter = ["foot".to_string(), "-e".to_string()];
    let mut req = plan("harness-child --flag");
    req.terminal = true;
    req.terminal_adapter = Some(&adapter);
    assert_eq!(
        plan_launch(&req).unwrap().argv,
        ["foot", "-e", "harness-child", "--flag"]
    );
}

#[test]
fn terminal_adapter_none_or_empty_keeps_the_rejection() {
    let mut req = plan("harness-child");
    req.terminal = true;
    assert!(matches!(
        plan_launch(&req).unwrap_err(),
        LaunchPlanError::UnsupportedTerminal { .. }
    ));
    let empty: [String; 0] = [];
    req.terminal_adapter = Some(&empty);
    assert!(matches!(
        plan_launch(&req).unwrap_err(),
        LaunchPlanError::UnsupportedTerminal { .. }
    ));
}

#[test]
fn terminal_adapter_expands_entry_field_codes_inside_the_wrap() {
    let adapter = ["term".to_string()];
    let mut req = plan("child %f");
    req.terminal = true;
    req.terminal_adapter = Some(&adapter);
    req.files = vec![LaunchFile::Path("/tmp/x".into())];
    assert_eq!(plan_launch(&req).unwrap().argv, ["term", "child", "/tmp/x"]);
}

#[test]
fn terminal_adapter_with_empty_exec_still_reports_empty_exec() {
    let adapter = ["term".to_string()];
    let mut req = plan("   ");
    req.terminal = true;
    req.terminal_adapter = Some(&adapter);
    assert_eq!(plan_launch(&req).unwrap_err(), LaunchPlanError::EmptyExec);
}

// ---- T3.6 (ADR 0008): pure D-Bus activation planning -----------------------

fn dbus_plan() -> LaunchRequest<'static> {
    LaunchRequest {
        exec: "",
        dbus_activatable: true,
        desktop_id: Some("org.m0.MockApp.desktop"),
        ..Default::default()
    }
}

#[test]
fn dbus_activation_omits_platform_data_without_a_token() {
    // §6.1: platform_data carries desktop-startup-id only when the launch
    // has a token; no token means the key is omitted entirely.
    let planned = plan_launch(&dbus_plan()).unwrap();
    let dbus = planned.dbus.as_ref().expect("dbus plan");
    assert_eq!(dbus.bus_name, "org.m0.MockApp");
    assert_eq!(dbus.platform_data, None);
    assert!(dbus.action.is_none());
    assert!(planned.argv.is_empty());
    assert!(planned.activation_env.is_none());
}

#[test]
fn dbus_activation_carries_the_token_as_platform_data() {
    let mut req = dbus_plan();
    req.activation = Some(("tok-abc123", TokenKind::XdgActivationToken));
    let planned = plan_launch(&req).unwrap();
    let dbus = planned.dbus.as_ref().expect("dbus plan");
    assert_eq!(dbus.platform_data.as_deref(), Some("tok-abc123"));
}

#[test]
fn bus_names_derive_from_desktop_ids_or_fail_visibly() {
    assert_eq!(
        bus_name_from_desktop_id("org.m0.MockApp.desktop"),
        Some("org.m0.MockApp".to_string())
    );
    assert_eq!(
        bus_name_from_desktop_id("org/m0/Mock.desktop"),
        Some("org.m0.Mock".to_string())
    );
    // A single element is not a well-known bus name; unknown ids are worse.
    assert_eq!(bus_name_from_desktop_id("zzdbus.desktop"), None);
    assert_eq!(bus_name_from_desktop_id(""), None);
    let mut req = dbus_plan();
    req.desktop_id = Some("zzdbus.desktop");
    assert!(matches!(
        plan_launch(&req).unwrap_err(),
        LaunchPlanError::InvalidBusName { .. }
    ));
    let mut req = dbus_plan();
    req.desktop_id = None;
    assert!(matches!(
        plan_launch(&req).unwrap_err(),
        LaunchPlanError::InvalidBusName { .. }
    ));
}

#[test]
fn exec_less_activatable_entries_plan_without_argv() {
    // The spec allows Type=Application with DBusActivatable=true and no
    // Exec; the dbus branch must plan even though argv stays empty.
    let planned = plan_launch(&dbus_plan()).unwrap();
    assert!(planned.argv.is_empty());
    assert!(planned.dbus.is_some());
}

#[test]
fn dbus_action_av_carries_the_launch_files() {
    // §6.1: ActivateAction(action, av, platform_data); actions define no
    // parameters of their own, so av is exactly the launch's files.
    let mut req = dbus_plan();
    req.action = Some("new");
    req.files = vec![
        LaunchFile::Path("/tmp/a.txt".into()),
        LaunchFile::Uri("https://example.com/b".into()),
    ];
    let dbus = plan_launch(&req).unwrap().dbus.expect("dbus plan");
    assert_eq!(dbus.action.as_deref(), Some("new"));
    assert_eq!(dbus.av, ["/tmp/a.txt", "https://example.com/b"]);
    // Without files av is empty (the "no extra arguments" case).
    let mut req = dbus_plan();
    req.action = Some("new");
    let dbus = plan_launch(&req).unwrap().dbus.expect("dbus plan");
    assert!(dbus.av.is_empty());
}

#[test]
fn non_activatable_entries_stay_process_plans() {
    // Plain Exec entries keep the exact pre-T3.6 shape: dbus=None.
    let planned = plan_launch(&plan("prog")).unwrap();
    assert!(planned.dbus.is_none());
    assert_eq!(planned.argv, ["prog"]);
}
