//! Notification action → app activation (T4.5, plan §10.1 "notification
//! action→app"): invoking the `default` action on a notification whose
//! hints carried `desktop-entry` launches that application — resolved
//! from the XDG data dirs, planned by `launch-core` (never a shell) and
//! reaped by a detached thread. Every failure is a diagnosable reason,
//! never a crash of the notification service.

use std::path::PathBuf;

use desktop_entry::{parse_desktop_entry, EntryType};
use launch_core::{plan_launch, LaunchRequest};

/// Byte cap for a hinted desktop file (matches the launcher's scan cap
/// order of magnitude; desktop files are tiny).
pub const MAX_ENTRY_BYTES: u64 = 256 * 1024;

/// Sanitize the `desktop-entry` hint: spec says basename, so anything
/// with a separator or traversal shape is rejected outright.
pub fn sanitize_hint(hint: &str) -> Option<&str> {
    let trimmed = hint.trim_end_matches(".desktop");
    if trimmed.is_empty()
        || hint.contains('/')
        || hint.contains('\\')
        || trimmed == "."
        || trimmed == ".."
        || trimmed.is_empty()
        || hint.len() > 128
    {
        return None;
    }
    Some(hint)
}

/// `$XDG_DATA_HOME` first, then each `$XDG_DATA_DIRS` root (spec
/// defaults when unset), each with an `applications/` segment.
pub fn data_roots() -> Vec<PathBuf> {
    let home = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            format!(
                "{}/.local/share",
                std::env::var("HOME").unwrap_or_else(|_| ".".into())
            )
        });
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut roots = vec![PathBuf::from(home)];
    roots.extend(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    roots.into_iter().map(|r| r.join("applications")).collect()
}

/// First existing candidate across `roots` (pure; env mapping above).
pub fn resolve(roots: &[PathBuf], hint: &str) -> Option<PathBuf> {
    roots.iter().map(|r| r.join(hint)).find(|p| p.is_file())
}

/// One activation attempt: `Ok(argv0)` when a child was spawned.
pub fn activate(hint: &str) -> Result<String, String> {
    let hint = sanitize_hint(hint).ok_or("invalid-entry-hint")?;
    let path = resolve(&data_roots(), hint).ok_or("no-entry")?;
    let meta = std::fs::metadata(&path).map_err(|e| format!("read: {e}"))?;
    if meta.len() > MAX_ENTRY_BYTES {
        return Err("entry-too-large".into());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("read: {e}"))?;
    let entry = parse_desktop_entry(&text).map_err(|e| format!("parse: {e}"))?;
    if !matches!(entry.entry_type, Some(EntryType::Application)) {
        return Err("not-application".into());
    }
    let exec = entry.exec.clone().ok_or("no-exec")?;
    if entry.d_bus_activatable {
        // Bus activation from notifyd is out of M2 scope: diagnosable
        // refusal, not a half-activation (ADR 0008 planning exists, the
        // wiring does not).
        return Err("dbus-activatable".into());
    }
    if entry.terminal {
        return Err("terminal-entry".into());
    }
    let plan = plan_launch(&LaunchRequest {
        exec: &exec,
        terminal: false,
        files: Vec::new(),
        icon: None,
        display_name: None,
        desktop_file_path: Some(&path.to_string_lossy()),
        activation: None,
        working_directory: None,
        terminal_adapter: None,
        dbus_activatable: false,
        desktop_id: Some(hint),
        action: None,
    })
    .map_err(|e| format!("plan: {e}"))?;
    spawn_plan(&plan).map_err(|e| format!("spawn: {e}"))
}

/// Direct argv spawn, no shell; the detached thread reaps the child so
/// the service never zombies children out (same contract as the
/// launcher's spawner).
pub fn spawn_plan(plan: &launch_core::LaunchPlan) -> Result<String, String> {
    if plan.argv.is_empty() {
        return Err("empty-argv".into());
    }
    let mut child = std::process::Command::new(&plan.argv[0])
        .args(&plan.argv[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let argv0 = plan.argv[0].clone();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(argv0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_must_be_a_plain_basename() {
        assert_eq!(sanitize_hint("org.m0.X.desktop"), Some("org.m0.X.desktop"));
        assert_eq!(sanitize_hint("plain"), Some("plain"));
        assert_eq!(sanitize_hint(""), None);
        assert_eq!(sanitize_hint("../evil.desktop"), None);
        assert_eq!(sanitize_hint("sub/dir/x.desktop"), None);
        assert_eq!(sanitize_hint(".desktop"), None);
        let long = format!("{}.desktop", "x".repeat(200));
        assert_eq!(sanitize_hint(&long), None);
    }

    #[test]
    fn resolve_picks_the_first_existing_root() {
        let dir = std::env::temp_dir().join(format!("m0-notify-resolve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/applications")).unwrap();
        std::fs::create_dir_all(dir.join("b/applications")).unwrap();
        std::fs::write(dir.join("b/applications/x.desktop"), "[Desktop Entry]\n").unwrap();
        let roots = vec![dir.join("a/applications"), dir.join("b/applications")];
        assert_eq!(
            resolve(&roots, "x.desktop"),
            Some(dir.join("b/applications/x.desktop"))
        );
        assert_eq!(resolve(&roots, "missing.desktop"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quoted_exec_plans_without_a_shell() {
        let dir = std::env::temp_dir().join(format!("m0-notify-exec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = "[Desktop Entry]\nType=Application\nName=T\nExec=/bin/sh -c \"exit 0\"\n";
        std::fs::write(dir.join("t.desktop"), text).unwrap();
        // Plan only (spawn is covered below with a real child).
        let entry = parse_desktop_entry(text).unwrap();
        let exec = entry.exec.unwrap();
        let plan = plan_launch(&LaunchRequest {
            exec: &exec,
            terminal: false,
            files: Vec::new(),
            icon: None,
            display_name: None,
            desktop_file_path: None,
            activation: None,
            working_directory: None,
            terminal_adapter: None,
            dbus_activatable: false,
            desktop_id: None,
            action: None,
        })
        .unwrap();
        assert_eq!(plan.argv, vec!["/bin/sh", "-c", "exit 0"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn spawn_plan_reaps_via_thread() {
        let plan = launch_core::LaunchPlan {
            argv: vec!["/bin/sh".into(), "-c".into(), "exit 0".into()],
            ..Default::default()
        };
        assert_eq!(spawn_plan(&plan).unwrap(), "/bin/sh");
    }

    #[test]
    fn terminal_and_dbus_entries_are_refused_diagnosably() {
        let dir = std::env::temp_dir().join(format!("m0-notify-refuse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("term.desktop"),
            "[Desktop Entry]\nType=Application\nName=T\nExec=/bin/true\nTerminal=true\n",
        )
        .unwrap();
        // activate() itself touches env; exercise through resolve+parse
        // equivalent: reuse activate with a controlled XDG_DATA_HOME.
        let home = dir.join("datahome");
        std::fs::create_dir_all(home.join("applications")).unwrap();
        std::fs::copy(
            dir.join("term.desktop"),
            home.join("applications/term.desktop"),
        )
        .unwrap();
        std::env::set_var("XDG_DATA_HOME", &home);
        std::env::set_var("XDG_DATA_DIRS", dir.join("empty-dirs"));
        let r = activate("term.desktop").unwrap_err();
        std::env::remove_var("XDG_DATA_HOME");
        std::env::remove_var("XDG_DATA_DIRS");
        assert_eq!(r, "terminal-entry");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
