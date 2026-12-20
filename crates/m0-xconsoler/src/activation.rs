//! `xdg-activation-v1` one-shot token vault, `launch-core` planning,
//! `M0_TERMINAL` adapter resolution, direct-exec spawning, and non-blocking
//! child reaping (never ignoring `SIGCHLD`).

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::{Duration, Instant};

use launch_core::{plan_launch, tokenize, ExecToken, LaunchPlan, LaunchRequest, Piece, TokenKind};
use wayland_client::protocol::{wl_seat, wl_surface};
use xconsoler_wayland::ActivationTokenFn;

use crate::app_provider::DesktopAppRecord;

#[cfg(test)]
pub use xconsoler_wayland::activation::{decide, TokenDecision};

/// Environment variable configuring the argv prefix for `Terminal=true` apps.
pub const TERMINAL_ENV: &str = "M0_TERMINAL";

/// One-shot activation token vault: fresh and forwarded tokens are each
/// consumed at most once (fresh wins over forwarded; never cached or logged).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TokenVault {
    fresh: Option<String>,
    forwarded: Option<String>,
}

pub fn new_vault(initial_forwarded: Option<String>) -> Arc<Mutex<TokenVault>> {
    let mut vault = TokenVault::default();
    if let Some(tok) = initial_forwarded.filter(|t| !t.trim().is_empty()) {
        store_forwarded(&mut vault, tok);
    }
    Arc::new(Mutex::new(vault))
}

#[cfg(test)]
pub fn store_fresh(vault: &mut TokenVault, token: String) {
    if !token.trim().is_empty() {
        vault.fresh = Some(token);
    }
}

pub fn store_forwarded(vault: &mut TokenVault, token: String) {
    if !token.trim().is_empty() {
        vault.forwarded = Some(token);
    }
}

/// Consume at most one activation token (fresh first, then forwarded).
pub fn take_once(vault: &mut TokenVault) -> Option<String> {
    vault.fresh.take().or_else(|| vault.forwarded.take())
}

/// Build the fallback `ActivationTokenFn` hook wired into `RuntimeConfig`.
/// When `xconsoler-wayland` cannot mint a fresh serial-bound token (e.g.
/// compositor lacks `xdg-activation-v1` or input came without a Wayland
/// serial), this consumes any forwarded token from the one-shot vault.
pub fn make_activation_callback(vault: Arc<Mutex<TokenVault>>) -> ActivationTokenFn {
    Box::new(
        move |_surface: &wl_surface::WlSurface,
              _seat: Option<&wl_seat::WlSeat>,
              _serial: Option<u32>| {
            vault.lock().ok().and_then(|mut guard| take_once(&mut guard))
        },
    )
}

/// Parse an `M0_TERMINAL` command string into an argv prefix using `launch-core`
/// quoting rules (never a shell). Rejects desktop field codes (`%f`, etc.).
pub fn resolve_terminal_adapter(raw: Option<&str>) -> Result<Option<Vec<String>>, String> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let tokens = tokenize(raw).map_err(|e| format!("{TERMINAL_ENV} invalid: {e}"))?;
    join_adapter_tokens(&tokens).map(Some)
}

fn join_adapter_tokens(tokens: &[ExecToken]) -> Result<Vec<String>, String> {
    let mut argv = Vec::with_capacity(tokens.len());
    for token in tokens {
        let mut arg = String::new();
        for piece in &token.0 {
            match piece {
                Piece::Literal(text) => arg.push_str(text),
                Piece::Code(code) => {
                    return Err(format!(
                        "{TERMINAL_ENV} must not contain field code %{code}"
                    ));
                }
            }
        }
        argv.push(arg);
    }
    Ok(argv)
}

/// Read and parse `M0_TERMINAL` from the process environment.
pub fn terminal_adapter_from_env() -> Result<Option<Vec<String>>, String> {
    resolve_terminal_adapter(std::env::var(TERMINAL_ENV).ok().as_deref())
}

/// Build a [`LaunchPlan`] for a scanned [`DesktopAppRecord`] using `launch-core`.
pub fn plan_desktop_launch(
    record: &DesktopAppRecord,
    token: Option<&str>,
    terminal_adapter: Option<&[String]>,
) -> Result<LaunchPlan, String> {
    let desktop_path = record.source_path.display().to_string();
    let exec_line = record.exec.as_deref().unwrap_or("");
    let use_dbus = record.exec.is_none() && record.dbus_activatable;
    let request = LaunchRequest {
        exec: exec_line,
        terminal: record.terminal,
        files: Vec::new(),
        icon: record.icon.as_deref(),
        display_name: Some(&record.display_name),
        desktop_file_path: Some(&desktop_path),
        activation: token.map(|t| (t, TokenKind::XdgActivationToken)),
        working_directory: record.working_dir.as_deref(),
        terminal_adapter,
        dbus_activatable: use_dbus,
        desktop_id: Some(&record.desktop_id),
        action: None,
    };
    let plan = plan_launch(&request).map_err(|e| e.to_string())?;
    if plan.argv.is_empty() {
        if let Some(dbus) = &plan.dbus {
            return Err(format!(
                "DBusActivatable entry {} has no Exec fallback",
                dbus.bus_name
            ));
        }
        return Err("launch plan produced empty argv".to_string());
    }
    Ok(plan)
}

#[derive(Debug, Default)]
pub struct ReaperState {
    children: Vec<Child>,
    spawned: usize,
    reaped: usize,
}

/// Thread-safe non-blocking child reaper (`try_wait`, never ignores `SIGCHLD`).
pub type ChildReaper = Arc<Mutex<ReaperState>>;

pub fn new_reaper() -> ChildReaper {
    Arc::new(Mutex::new(ReaperState::default()))
}

/// Non-blocking reap pass across all tracked children; returns count reaped.
pub fn reap_exited(reaper: &ChildReaper) -> usize {
    let Ok(mut st) = reaper.lock() else {
        return 0;
    };
    let before = st.reaped;
    let mut newly_reaped = 0usize;
    st.children.retain_mut(|child| match child.try_wait() {
        Ok(Some(_)) => {
            newly_reaped += 1;
            false
        }
        Ok(None) => true,
        Err(_) => false,
    });
    st.reaped += newly_reaped;
    st.reaped - before
}

/// Bounded drain helper (for tests and graceful short-lived child cleanup).
#[cfg(test)]
pub fn drain_reaper(reaper: &ChildReaper, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        reap_exited(reaper);
        let empty = reaper.lock().map(|st| st.children.is_empty()).unwrap_or(true);
        if empty {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[cfg(test)]
pub fn reaper_stats(reaper: &ChildReaper) -> (usize, usize) {
    reaper
        .lock()
        .map(|st| (st.spawned, st.reaped))
        .unwrap_or((0, 0))
}

/// Spawn a [`LaunchPlan`] directly via `execve` (never a shell), injecting
/// `XDG_ACTIVATION_TOKEN` + `DESKTOP_STARTUP_ID` compat env vars without ever
/// logging the token value, and registering the child in [`ChildReaper`].
pub fn spawn_plan(plan: &LaunchPlan, reaper: &ChildReaper) -> Result<String, String> {
    reap_exited(reaper);
    let Some((program, args)) = plan.argv.split_first() else {
        return Err("empty launch argv".to_string());
    };
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(dir) = &plan.working_directory {
        cmd.current_dir(PathBuf::from(dir));
    }
    if let Some((value, var)) = &plan.activation_env {
        cmd.env(var, value);
        cmd.env(TokenKind::DesktopStartupId.env_var(), value);
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("failed to launch {program}: {e}"))?;
    if let Ok(mut st) = reaper.lock() {
        st.children.push(child);
        st.spawned += 1;
    }
    Ok(program.clone())
}
