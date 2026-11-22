//! m0-launcher: the launcher app (T2.2/T2.3 probe grown up in T3.2).
//!
//! Slint renders in software into a Wayland surface (layer-shell Overlay
//! by default, xdg-shell toplevel via --mode window); the
//! event loop is calloop; keys arrive from wl_keyboard (or the test-only
//! `--inject-keys` hook) and are dispatched as slint key events; Enter
//! launches the selection through `launch-core` with children reaped before
//! exit. Since T3.1 the index is the bounded, spec-correct scan
//! (`scan.rs`/`index.rs`) and `--query` exposes the ranking core (`rank.rs`)
//! headless for scripts and tests.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;

mod activation;
mod dbus_activation;
mod dbus_name;
mod ime;
mod index;
mod inject;
mod keys;
mod mode;
mod pixels;
mod platform;
mod rank;
mod runner;
mod scan;
mod script;
mod seat;
mod singleton;
mod spawn;
mod terminal;
mod ui_state;
mod view;
mod wayland;

slint::include_modules!();

const HELP_TEXT: &str = "m0-launcher - launcher app on a Wayland surface (T3.2)

Usage: m0-launcher [--apps-dir DIR] [--mode overlay|window]
                   [--toggle] [--close-on-focus-loss]
                   [--query TEXT [--boost ID]...]
                   [--inject-keys SPEC] [--inject-text SPEC]
                   [--inject-delay-ms N]

Maps a launcher surface with a query-driven, ranked app list scanned from
XDG applications dirs (or --apps-dir). Desktop IDs follow the XDG spec
(nested dirs become hyphenated IDs), duplicate IDs dedupe by search priority
($XDG_DATA_HOME wins; Hidden=true masks), and TryExec is resolved against
$PATH. Rows are localized via $LC_ALL/$LC_MESSAGES/$LANG.

--mode overlay|window  surface role: overlay maps a wlr-layer-shell Overlay
                       popup (default); window maps an xdg-shell toplevel
                       without decorations (ADR 0005).
--toggle             single-instance entry (§5.3): when an owner already
                       runs, forward the toggle intent (plus any
                       compositor-injected activation token) to it and exit
                       without mapping a surface; otherwise open normally.
                       Bindings should trigger on release and disable
                       auto-repeat (docs/bindings/, ADR 0006).
--close-on-focus-loss  §6.1 configurable focus-loss exit: a clean focus
                       loss closes the popup; an open IME composition is
                       always committed first and survives the transition.
                       Default off.
--query TEXT         headless search: rank the index with the T3.1 rules and
                       print 'desktop-id<TAB>name' lines to stdout, no UI.
--boost ID           (with --query, repeatable) simulate N prior launches of
                       the given desktop ID so frequency tie-breaks are visible
                       in the output order.
--inject-keys SPEC   test-only: comma-separated key names
                       (Up/Down/Enter/Escape/Left/Right/Backspace) run
                       through the same xkb translation layer, exactly where
                       wl_keyboard keys enter. Not a feature.
--inject-text SPEC   test-only: like --inject-keys but also types literal
                       text (any token that is not a key name/sleep), and
                       drives the IME seam ('preedit' opens a composition,
                       'commit' closes it; ADR 0005). 'key:X'/'text:X'
                       force a reading. Not a feature.
--inject-delay-ms N  delay before the first injected step of either seam,
                       counted from the first rendered frame (default 800).
";

struct Cli {
    apps_dir: Option<PathBuf>,
    mode: crate::mode::SurfaceMode,
    toggle: bool,
    close_on_focus_loss: bool,
    inject_keys: String,
    inject_text: String,
    inject_delay_ms: u64,
    query: Option<String>,
    boost: Vec<String>,
}

fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli {
        apps_dir: None,
        mode: crate::mode::SurfaceMode::default(),
        toggle: false,
        close_on_focus_loss: false,
        inject_keys: String::new(),
        inject_text: String::new(),
        inject_delay_ms: 800,
        query: None,
        boost: Vec::new(),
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
            "--inject-text" => {
                let value = it.next().ok_or("--inject-text needs a value")?;
                // Same fail-fast contract as --inject-keys.
                script::parse_script(value)?;
                cli.inject_text = value.to_string();
            }
            "--mode" => {
                let value = it.next().ok_or("--mode needs a value")?;
                cli.mode = mode::SurfaceMode::parse(value)?;
            }
            "--toggle" => cli.toggle = true,
            "--close-on-focus-loss" => cli.close_on_focus_loss = true,
            "--inject-delay-ms" => {
                let value = it.next().ok_or("--inject-delay-ms needs a value")?;
                cli.inject_delay_ms = value
                    .parse()
                    .map_err(|_| format!("bad --inject-delay-ms '{value}'"))?;
            }
            "--query" => {
                let value = it.next().ok_or("--query needs a value")?;
                cli.query = Some(value.clone());
            }
            "--boost" => {
                let value = it.next().ok_or("--boost needs a value")?;
                cli.boost.push(value.clone());
            }
            other => return Err(format!("unexpected argument '{other}'")),
        }
    }
    if cli.query.is_none() && !cli.boost.is_empty() {
        return Err("--boost only makes sense together with --query".to_string());
    }
    if cli.query.is_some() && cli.toggle {
        return Err("--toggle is a UI-mode flag; it needs no --query".to_string());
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
    let current =
        desktop_entry::parse_current_desktops(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref());
    let locale = index::env_locale();
    let build = index::build_index(&roots, &current, locale.as_deref());
    report_scan_issues(&build.issues);

    if let Some(query) = &cli.query {
        return run_query_mode(&build.rows, query, &cli.boost);
    }

    let rows = build.rows;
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

    // Singleton entry (§5.3, ADR 0006) before any surface exists: forward
    // to a live owner or take over the per-session socket. Keyed by
    // ($XDG_RUNTIME_DIR, $WAYLAND_DISPLAY), so different sessions never
    // see each other's owner.
    let singleton = match singleton::socket_path(
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
        std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
    ) {
        Some(path) => {
            let intent = if cli.toggle {
                singleton::Intent::Toggle
            } else {
                singleton::Intent::Show
            };
            let request = singleton::ForwardRequest {
                intent,
                // A compositor-launched invocation may carry a token of
                // its own; the owner consumes it at most once (§5.3).
                token: std::env::var("XDG_ACTIVATION_TOKEN").ok(),
            };
            match singleton::acquire(&path, &request) {
                Ok(singleton::Acquisition::Forwarded) => {
                    println!(
                        "SINGLETON_FORWARDED intent={}",
                        singleton::intent_name(intent)
                    );
                    return ExitCode::SUCCESS;
                }
                Ok(singleton::Acquisition::Owner(owner)) => {
                    if owner.recovered {
                        println!("SINGLETON_STALE_RECOVERED=1");
                    }
                    println!("SINGLETON_OWNER_BOUND path={}", owner.path.display());
                    Some(owner)
                }
                Err(err) => {
                    // Never block the launcher on singleton trouble; run
                    // without it (the harness treats this as degenerate).
                    eprintln!("m0-launcher: singleton socket failed ({err})");
                    None
                }
            }
        }
        None => {
            println!("SINGLETON_DISABLED reason=missing-session-identity");
            None
        }
    };

    // T5.1 runtime config: same token scheme as the panel, loaded once
    // before any surface exists; every failure degrades to defaults (the
    // popup must always open, a bad file must never crash it).
    let config = load_config();

    let options = runner::RunOptions {
        rows,
        mode: cli.mode,
        inject_spec: cli.inject_keys,
        inject_text: cli.inject_text,
        inject_delay_ms: cli.inject_delay_ms,
        singleton,
        close_on_focus_loss: cli.close_on_focus_loss,
        config,
    };
    match runner::run(options) {
        Ok(code) => ExitCode::from(code as u8),
        Err(msg) => {
            eprintln!("m0-launcher: {msg}");
            ExitCode::FAILURE
        }
    }
}

/// Resolve the startup config (T5.1): `$M0_CONFIG`, else the XDG
/// location, else none. Exactly one `CONFIG_*` line; any failure falls
/// back to [`config_core::Config::default`] — never raw file content in
/// the log, never a crash. Mirrors m0-panel's scheme with this binary's
/// prefix.
fn load_config() -> config_core::Config {
    let Some(path) = config_core::io::default_path() else {
        eprintln!("m0-launcher: CONFIG_FALLBACK kind=missing");
        return config_core::Config::default();
    };
    if !path.is_file() {
        eprintln!("m0-launcher: CONFIG_FALLBACK kind=missing");
        return config_core::Config::default();
    }
    match config_core::io::load(&path) {
        Ok(cfg) => {
            eprintln!(
                "m0-launcher: CONFIG_LOADED path={} theme={}",
                path.display(),
                match cfg.appearance.theme {
                    config_core::ThemePreference::Light => "light",
                    config_core::ThemePreference::Dark => "dark",
                    config_core::ThemePreference::Auto => "auto",
                }
            );
            cfg
        }
        Err(e) => {
            eprintln!("m0-launcher: CONFIG_FALLBACK kind={}", e.fallback_kind());
            config_core::Config::default()
        }
    }
}

/// One stderr line for isolated scan problems: silent successes stay silent.
fn report_scan_issues(issues: &[scan::ScanIssue]) {
    if issues.is_empty() {
        return;
    }
    let first = &issues[0];
    eprintln!(
        "m0-launcher: {} scan issue(s) isolated (first: {}: {})",
        issues.len(),
        first.path.display(),
        first.detail
    );
}

/// `--query`: print the ranked result list and exit. This is the headless
/// seam over `rank.rs` used by scripts and future harness checks.
fn run_query_mode(rows: &[index::AppRow], query: &str, boost: &[String]) -> ExitCode {
    let mut freq: rank::FrequencyTable = HashMap::new();
    for id in boost {
        rank::record_launch(&mut freq, id);
    }
    for index in rank::rank(rows, query, &freq) {
        println!("{}\t{}", rows[index].desktop_id, rows[index].name);
    }
    ExitCode::SUCCESS
}
