//! m0-launcher: the T2.3 probe — a keyboard-navigable launcher popup.
//!
//! Slint renders in software into a wlr-layer-shell Overlay surface; the
//! event loop is calloop; keys arrive from wl_keyboard (or the test-only
//! `--inject-keys` hook) and are dispatched as slint key events; Enter
//! launches the selection through `launch-core` with children reaped before
//! exit. See docs/adr/0004 for the probe decision this binary feeds.

use std::path::PathBuf;
use std::process::ExitCode;

mod index;
mod inject;
mod keys;
mod pixels;
mod platform;
mod runner;
mod seat;
mod spawn;
mod ui_state;
mod wayland;

slint::include_modules!();

const HELP_TEXT: &str = "m0-launcher - layer-shell launcher popup (T2.3 probe)

Usage: m0-launcher [--apps-dir DIR] [--inject-keys SPEC] [--inject-delay-ms N]

Maps an Overlay layer surface with a keyboard-navigable app list scanned from
XDG applications dirs (or --apps-dir). Up/Down move the selection, Enter
launches it via launch-core, Escape closes the popup.

--inject-keys SPEC   test hook: comma-separated key names (Up/Down/Enter/
                     Escape) plus sleep<seconds> pauses, e.g.
                     \"Down,Down,sleep1.5,Enter\". Keys are injected after the
                     xkb translation layer, exactly where wl_keyboard keys
                     enter; production input is unaffected. Not a feature.
--inject-delay-ms N  delay before the first injected key, counted from the
                     first rendered frame (default 800).
";

struct Cli {
    apps_dir: Option<PathBuf>,
    inject_keys: String,
    inject_delay_ms: u64,
}

fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli {
        apps_dir: None,
        inject_keys: String::new(),
        inject_delay_ms: 800,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--help" | "-h" => return Err(String::new()),
            "--apps-dir" => {
                let value = it.next().ok_or("--apps-dir needs a value")?;
                cli.apps_dir = Some(PathBuf::from(value));
            }
            "--inject-keys" => {
                let value = it.next().ok_or("--inject-keys needs a value")?;
                // Validate immediately; running a typo'd script inside a
                // compositor session wastes a whole harness cycle.
                keys::parse_inject_spec(value)?;
                cli.inject_keys = value.to_string();
            }
            "--inject-delay-ms" => {
                let value = it.next().ok_or("--inject-delay-ms needs a value")?;
                cli.inject_delay_ms = value
                    .parse()
                    .map_err(|_| format!("bad --inject-delay-ms '{value}'"))?;
            }
            other => return Err(format!("unexpected argument '{other}'")),
        }
    }
    Ok(cli)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match parse_args(&args) {
        Ok(cli) => cli,
        Err(msg) if msg.is_empty() => {
            print!("{HELP_TEXT}");
            return ExitCode::SUCCESS;
        }
        Err(msg) => {
            eprintln!("m0-launcher: {msg}; try --help");
            return ExitCode::from(2);
        }
    };

    let roots: Vec<PathBuf> = match &cli.apps_dir {
        Some(dir) => vec![dir.clone()],
        None => index::env_roots(),
    };
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let current: Vec<String> = desktops
        .as_deref()
        .map(|v| v.split(':').map(str::to_string).collect())
        .unwrap_or_default();
    let rows = index::build_index(&roots, &current);
    if rows.is_empty() {
        eprintln!(
            "m0-launcher: no visible applications under {} (pass --apps-dir with a populated applications dir)",
            roots
                .iter()
                .map(|r| r.display().to_string())
                .collect::<Vec<_>>()
                .join(":")
        );
        return ExitCode::from(1);
    }

    let options = runner::RunOptions {
        rows,
        inject_spec: cli.inject_keys,
        inject_delay_ms: cli.inject_delay_ms,
    };
    match runner::run(options) {
        Ok(code) => ExitCode::from(code as u8),
        Err(msg) => {
            eprintln!("m0-launcher: {msg}");
            ExitCode::FAILURE
        }
    }
}
