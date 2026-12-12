//! Launch execution for the popup: `launch-core` plan -> real child process.
//!
//! This is the M1 exit-condition rehearsal: the selected desktop entry is
//! expanded and tokenized by `launch-core`, spawned directly (never a shell),
//! and reaped opportunistically on every tick; children still alive when the
//! popup exits are reparented by the session's init, not zombied.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use launch_core::{plan_launch, LaunchRequest, TokenKind};

use crate::index::AppRow;
use crate::terminal;

/// Result of one activation attempt, with the child when one was spawned.
#[derive(Debug)]
pub enum SpawnOutcome {
    /// Child spawned; `argv[0]` recorded for the run summary.
    Spawned { program: String, child: Child },
    /// Spawn syscall failed (missing binary, sandbox, ...).
    SpawnError { detail: String },
}

/// Resolve the configured terminal adapter for a `Terminal=true` entry,
/// logging the diagnosable absence/misconfiguration (ADR 0007 #4) so the
/// remedy is one grep away. `Ok(None)` = no adapter configured.
fn terminal_adapter_for(entry_hint: &str) -> Option<Vec<String>> {
    match terminal::adapter_from_env() {
        Ok(Some(adapter)) => Some(adapter),
        Ok(None) => {
            println!(
                "TERMINAL_ADAPTER_ABSENT env={} entry={entry_hint}",
                terminal::TERMINAL_ENV
            );
            None
        }
        Err(err) => {
            println!(
                "TERMINAL_ADAPTER_INVALID env={} entry={entry_hint} error={err}",
                terminal::TERMINAL_ENV
            );
            None
        }
    }
}

/// Build the launch plan for a row, optionally carrying the one-shot
/// activation token resolved by the caller (`runner::begin_launch`).
/// Pure except for the argv it copies and the adapter diagnosis above.
pub fn plan_for(
    row: &AppRow,
    token: Option<&str>,
) -> Result<launch_core::LaunchPlan, launch_core::LaunchPlanError> {
    let adapter = row
        .terminal
        .then(|| terminal_adapter_for(&row.desktop_id))
        .flatten();
    let request = LaunchRequest {
        exec: &row.exec,
        terminal: row.terminal,
        display_name: Some(&row.name),
        desktop_file_path: Some(&row.desktop_id),
        activation: token.map(|t| (t, TokenKind::XdgActivationToken)),
        terminal_adapter: adapter.as_deref(),
        // T3.6 (ADR 0008): DBusActivatable rows plan a bus activation; for
        // plain rows these fields are inert.
        dbus_activatable: row.d_bus_activatable,
        desktop_id: Some(&row.desktop_id),
        action: None,
        ..LaunchRequest::default()
    };
    plan_launch(&request)
}

/// Build a launch plan for one [Desktop Action] of a row. Actions inherit
/// the entry's Terminal flag; they do not carry their own desktop file.
pub fn plan_for_action(
    row: &AppRow,
    action: &crate::index::RowAction,
    token: Option<&str>,
) -> Result<launch_core::LaunchPlan, launch_core::LaunchPlanError> {
    let adapter = row
        .terminal
        .then(|| terminal_adapter_for(&row.desktop_id))
        .flatten();
    let request = LaunchRequest {
        exec: &action.exec,
        terminal: row.terminal,
        display_name: Some(&action.name),
        desktop_file_path: None,
        activation: token.map(|t| (t, TokenKind::XdgActivationToken)),
        terminal_adapter: adapter.as_deref(),
        // A [Desktop Action] of an activatable entry goes over the bus as
        // ActivateAction(action, av, platform_data) (ADR 0008 #3).
        dbus_activatable: row.d_bus_activatable,
        desktop_id: Some(&row.desktop_id),
        action: Some(&action.id),
        ..LaunchRequest::default()
    };
    plan_launch(&request)
}

/// Spawn one planned launch. Never involves a shell: `argv[0]` is exec'd
/// directly and inherits the launcher environment plus the activation token
/// when the plan carries one.
pub fn spawn_plan(plan: &launch_core::LaunchPlan) -> SpawnOutcome {
    let mut command = Command::new(&plan.argv[0]);
    command
        .args(&plan.argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(dir) = &plan.working_directory {
        command.current_dir(PathBuf::from(dir));
    }
    if let Some((value, var)) = &plan.activation_env {
        command.env(var, value);
        // Startup-notification compatibility (ADR 0007 #5): readers that
        // predate xdg-activation (GLib/GTK) look at DESKTOP_STARTUP_ID.
        // Same value, second env var; the value itself is never logged.
        command.env(TokenKind::DesktopStartupId.env_var(), value);
        println!(
            "STARTUP_ID_EXPORTED len={} var={}",
            value.len(),
            TokenKind::DesktopStartupId.env_var()
        );
    }
    match command.spawn() {
        Ok(child) => SpawnOutcome::Spawned {
            program: plan.argv[0].clone(),
            child,
        },
        Err(err) => SpawnOutcome::SpawnError {
            detail: err.to_string(),
        },
    }
}

/// Children still needing a reap, plus bookkeeping for the run summary.
#[derive(Debug, Default)]
pub struct Reaper {
    children: Vec<Child>,
    spawned: usize,
    reaped: usize,
    /// Children that exited non-zero (reported, not fatal: launch errors of
    /// the launched app are not launcher errors).
    failed: Vec<String>,
}

impl Reaper {
    pub fn track(&mut self, child: Child) {
        self.children.push(child);
        self.spawned += 1;
    }

    /// Non-blocking reap pass; call from the event loop tick.
    pub fn poll(&mut self) {
        self.children.retain_mut(|child| match child.try_wait() {
            Ok(Some(status)) => {
                self.reaped += 1;
                if !status.success() {
                    self.failed.push(status.to_string());
                }
                false
            }
            Ok(None) => true,
            Err(_) => false,
        });
    }

    /// Blocking final reap with a deadline; returns false on timeout.
    pub fn drain(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while !self.children.is_empty() {
            if Instant::now() > deadline {
                return false;
            }
            self.poll();
            if !self.children.is_empty() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        true
    }

    pub fn summary_line(&self) -> String {
        format!(
            "SPAWNED={} REAPED={} FAILED={}",
            self.spawned,
            self.reaped,
            self.failed.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(exec: &str, terminal: bool) -> AppRow {
        AppRow {
            desktop_id: "test.entry".into(),
            name: "Test".into(),
            comment: String::new(),
            generic_name: String::new(),
            keywords: Vec::new(),
            exec: exec.into(),
            icon: None,
            terminal,
            d_bus_activatable: false,
            actions: Vec::new(),
        }
    }

    #[test]
    fn terminal_rows_are_rejected_by_the_plan() {
        let err = plan_launch(&LaunchRequest {
            exec: "xterm -e vim",
            terminal: true,
            display_name: Some("Test"),
            desktop_file_path: Some("test.entry"),
            terminal_adapter: None,
            desktop_id: Some("test.entry"),
            ..LaunchRequest::default()
        })
        .unwrap_err();
        assert!(matches!(
            err,
            launch_core::LaunchPlanError::UnsupportedTerminal { .. }
        ));
    }

    #[test]
    fn field_codes_expand_into_a_real_argv() {
        let plan = plan_for(&row("touch /tmp/m0-launcher-spawn-unit-%%", false), None).unwrap();
        assert_eq!(plan.argv[0], "touch");
        assert_eq!(plan.argv[1], "/tmp/m0-launcher-spawn-unit-%");
    }

    #[test]
    #[cfg(unix)]
    fn activation_token_is_exported_to_both_env_vars() {
        // ADR 0007 #5: one token, two env vars — XDG_ACTIVATION_TOKEN and
        // the startup-notification compat DESKTOP_STARTUP_ID.
        let env_file = std::env::temp_dir().join(format!(
            "m0-launcher-startup-id-unit-{}",
            std::process::id()
        ));
        let plan = launch_core::LaunchPlan {
            argv: vec![
                "/bin/sh".into(),
                "-c".into(),
                format!("env > {}", env_file.display()),
            ],
            working_directory: None,
            activation_env: Some(("unit-h-token".into(), "XDG_ACTIVATION_TOKEN")),
            dbus: None,
        };
        match spawn_plan(&plan) {
            SpawnOutcome::Spawned { child, .. } => {
                let _ = child.wait_with_output();
            }
            SpawnOutcome::SpawnError { detail } => panic!("spawn sh: {detail}"),
        }
        let env = std::fs::read_to_string(&env_file).expect("recorded env");
        let _ = std::fs::remove_file(&env_file);
        assert!(env
            .lines()
            .any(|l| l == "XDG_ACTIVATION_TOKEN=unit-h-token"));
        assert!(env.lines().any(|l| l == "DESKTOP_STARTUP_ID=unit-h-token"));
    }

    #[test]
    #[cfg(unix)]
    fn reaper_reaps_a_real_child() {
        let mut reaper = Reaper::default();
        let child = Command::new("/bin/sh")
            .arg("-c")
            .arg("exit 0")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sh");
        reaper.track(child);
        assert!(reaper.drain(Duration::from_secs(5)));
        assert_eq!(reaper.summary_line(), "SPAWNED=1 REAPED=1 FAILED=0");
    }
}
