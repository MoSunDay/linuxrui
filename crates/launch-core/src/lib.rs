//! launch-core — headless launch planning (M0/M1 boundary).
//!
//! M0/M1 scope: Desktop Entry `Exec` tokenization (double quoting, backslash
//! escaping — never a shell), field-code expansion (`%f %u %F %U %i %c %k %%`,
//! deprecated codes removed, unknown codes rejected), and producing an argv
//! plan plus activation-token metadata. `Terminal=true` yields the
//! explicit [`LaunchPlanError::UnsupportedTerminal`] unless the caller
//! supplies a terminal adapter argv prefix (T3.4, ADR 0007) — no adapter is
//! invented here.
//!
//! Spawning processes, zombie reaping and the foot adapter stay out (the
//! runtime launcher builds on this plan). D-Bus activation is planned here
//! as pure data since T3.6 (ADR 0008): `DBusActivatable=true` entries plan a
//! [`DbusActivation`] (empty argv) instead of an Exec process launch.

mod exec;
mod expand;

pub use exec::{tokenize, ExecToken, ExecTokenizeError, Piece};

use std::fmt;
use std::path::PathBuf;

/// One file/URL argument passed to the launched application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchFile {
    /// Local filesystem path.
    Path(String),
    /// URI (e.g. `file:///...` or `https://...`).
    Uri(String),
}

impl LaunchFile {
    pub fn as_str(&self) -> &str {
        match self {
            LaunchFile::Path(s) | LaunchFile::Uri(s) => s,
        }
    }
}

/// Activation token handed to the child for startup notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// Wayland `xdg-activation-v1` token -> `XDG_ACTIVATION_TOKEN`.
    XdgActivationToken,
    /// Legacy DESKTOP_STARTUP_ID / `--startup-id` style -> `DESKTOP_STARTUP_ID`.
    DesktopStartupId,
}

impl TokenKind {
    pub fn env_var(self) -> &'static str {
        match self {
            TokenKind::XdgActivationToken => "XDG_ACTIVATION_TOKEN",
            TokenKind::DesktopStartupId => "DESKTOP_STARTUP_ID",
        }
    }
}

/// Pure D-Bus activation plan (ADR 0008): `org.freedesktop.Application` on
/// the session bus. The plan carries only data — the bus client, timeout and
/// single-call rule live in the runtime launcher (`m0-launcher`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbusActivation {
    /// Destination well-known bus name, derived from the desktop ID
    /// ([`bus_name_from_desktop_id`]: strip `.desktop`, `/` -> `.`).
    pub bus_name: String,
    /// `[Desktop Action]` id: `ActivateAction(action, av, platform_data)`.
    /// `None` plans the plain `Activate(platform_data)` call.
    pub action: Option<String>,
    /// `av` argument of `ActivateAction`: the launch's files. Desktop Entry
    /// actions define no parameters of their own, so no files means `av` is
    /// empty (§6.1).
    pub av: Vec<String>,
    /// `platform_data["desktop-startup-id"]` value (string variant). `None`
    /// omits the key entirely — the startup id is written only when the
    /// launch actually carries a token (§6.1). The value is never logged.
    pub platform_data: Option<String>,
}

/// Everything needed to expand one Exec line into a plan.
#[derive(Debug, Clone, Default)]
pub struct LaunchRequest<'a> {
    /// Raw `Exec` value (already unescaped by desktop-entry parsing).
    pub exec: &'a str,
    /// `Terminal` key of the desktop entry.
    pub terminal: bool,
    /// Files/URLs for `%f %u %F %U`; empty means "no file".
    pub files: Vec<LaunchFile>,
    /// `Icon` key for `%i`.
    pub icon: Option<&'a str>,
    /// Localized display name for `%c` (resolved by the caller, e.g. zh_CN).
    pub display_name: Option<&'a str>,
    /// Location of the desktop file for `%k`; `None` removes the argument.
    pub desktop_file_path: Option<&'a str>,
    /// Activation token metadata forwarded to the child environment.
    pub activation: Option<(&'a str, TokenKind)>,
    /// `Path` key; the future spawner must chdir here successfully.
    pub working_directory: Option<&'a std::path::Path>,
    /// argv prefix wrapping `Terminal=true` entries (T3.4, ADR 0007):
    /// the caller-configured terminal command, e.g. `["foot", "-e"]`.
    /// The plan becomes `adapter ++ entry_argv`. `None` (or empty) keeps
    /// the diagnosable [`LaunchPlanError::UnsupportedTerminal`] rejection.
    pub terminal_adapter: Option<&'a [String]>,
    /// `DBusActivatable` key (T3.6, ADR 0008): when true the plan is a pure
    /// D-Bus activation — argv stays empty and `Exec` is never a fallback.
    pub dbus_activatable: bool,
    /// Desktop ID (e.g. `org.m0.MockApp.desktop`) the bus name derives from.
    pub desktop_id: Option<&'a str>,
    /// `[Desktop Action]` id when an action (not the main entry) is launched.
    pub action: Option<&'a str>,
}

/// Resulting process plan: argv created directly (execve), never a shell.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchPlan {
    pub argv: Vec<String>,
    pub working_directory: Option<PathBuf>,
    /// Token to export in the child environment (see [`TokenKind::env_var`]).
    pub activation_env: Option<(String, &'static str)>,
    /// D-Bus activation instead of a process launch (ADR 0008). When set,
    /// `argv` is empty by design: no Exec fallback, ever.
    pub dbus: Option<DbusActivation>,
}

/// Diagnosable planning failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchPlanError {
    /// Exec line has no tokens.
    EmptyExec,
    /// Unterminated quote or dangling escape.
    Tokenize { detail: String },
    /// A `%x` that is neither supported nor deprecated (rejected per spec).
    UnknownFieldCode { code: String },
    /// `Terminal=true` and the caller configured no terminal adapter; do not
    /// fabricate one. The error names the entry so callers can surface it.
    UnsupportedTerminal { entry_hint: String },
    /// `DBusActivatable=true` but the desktop ID does not map to a valid
    /// well-known bus name (missing desktop ID, single-element or otherwise
    /// invalid derived name). Visible failure, not a guess (ADR 0008 #2).
    InvalidBusName { detail: String },
}

impl fmt::Display for LaunchPlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LaunchPlanError::EmptyExec => write!(f, "Exec line produced no arguments"),
            LaunchPlanError::Tokenize { detail } => write!(f, "Exec tokenization failed: {detail}"),
            LaunchPlanError::UnknownFieldCode { code } => {
                write!(f, "Exec contains unknown field code {code:?}")
            }
            LaunchPlanError::UnsupportedTerminal { entry_hint } => write!(
                f,
                "Terminal=true needs a terminal adapter and none is configured: {entry_hint}"
            ),
            LaunchPlanError::InvalidBusName { detail } => {
                write!(f, "DBusActivatable entry has no valid bus name: {detail}")
            }
        }
    }
}

impl std::error::Error for LaunchPlanError {}

/// Derive the `org.freedesktop.Application` bus name from a desktop ID:
/// strip the `.desktop` suffix, replace `/` with `.`, then apply the D-Bus
/// well-known-name rules (>= 2 dot-separated elements, elements start with
/// `[A-Za-z_-]` then `[A-Za-z0-9_-]`, total <= 255). A desktop ID that does
/// not map (e.g. a single-element name) is a visible planning failure.
pub fn bus_name_from_desktop_id(desktop_id: &str) -> Option<String> {
    let trimmed = desktop_id.strip_suffix(".desktop").unwrap_or(desktop_id);
    let candidate = trimmed.replace('/', ".");
    let valid_element = |e: &str| {
        let mut chars = e.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '-')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    let elements: Vec<&str> = candidate.split('.').collect();
    if candidate.len() <= 255
        && elements.len() >= 2
        && !candidate.starts_with('.')
        && !candidate.ends_with('.')
        && elements.iter().all(|e| valid_element(e))
    {
        Some(candidate)
    } else {
        None
    }
}

pub use expand::plan_launch;

#[cfg(test)]
mod tests;
