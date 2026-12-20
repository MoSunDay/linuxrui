//! `m0-xconsoler`: LinuxRUI's zero-Slint self-drawn pure-CUI unified launcher
//! backed directly by `xconsoler-core`, `xconsoler-cui`, and `xconsoler-wayland`.

mod activation;
mod app_provider;
mod blur_bridge;
mod cli;
mod hooks_impl;
mod reload;
mod theme_bridge;
#[cfg(test)]
mod launch_tests;
#[cfg(test)]
mod theme_render_tests;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, RwLock};

use calloop::channel;
use xconsoler_wayland::singleton::{self, Acquisition, Intent, IpcRequest};
use xconsoler_wayland::{default_runtime_config, run_overlay, HostSignal};

use cli::{parse_args, Cli, DEFAULT_APP_ID, USAGE};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().skip(1).any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    let cli = match parse_args(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("m0-xconsoler: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    if let Some(query) = cli.query.as_deref() {
        run_headless_query(&cli, query);
        return ExitCode::SUCCESS;
    }

    match run_ui(&cli) {
        Ok(code) => ExitCode::from((code.clamp(0, 255)) as u8),
        Err(e) => {
            eprintln!("m0-xconsoler: {e}");
            ExitCode::FAILURE
        }
    }
}

fn current_locale() -> Option<String> {
    std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LC_MESSAGES"))
        .or_else(|_| std::env::var("LANG"))
        .ok()
        .filter(|s| !s.trim().is_empty())
}

fn run_ui(cli: &Cli) -> Result<i32, String> {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let display = std::env::var("WAYLAND_DISPLAY").ok();
    let sock = singleton::socket_path(runtime_dir, display.as_deref());
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();

    if cli.dismiss {
        if let Some(path) = sock.as_deref() {
            let req = IpcRequest {
                intent: Intent::Dismiss,
                token,
            };
            singleton::send_if_running(path, &req)?;
        }
        return Ok(0);
    }

    let isolated_test = cli.inject_keys.is_some() || cli.inject_text.is_some();
    let singleton_owner = if isolated_test {
        None
    } else if let Some(path) = sock.as_deref() {
        let intent = if cli.settings {
            Intent::Settings
        } else if cli.toggle {
            Intent::Toggle
        } else {
            Intent::Show
        };
        let req = IpcRequest {
            intent,
            token: token.clone(),
        };
        match singleton::acquire(path, &req)? {
            Acquisition::Owner(owner) => Some(owner),
            Acquisition::Forwarded => return Ok(0),
        }
    } else {
        None
    };

    let cfg_path = config_core::io::default_path();
    let lr_cfg = theme_bridge::load_config_safe(cfg_path.as_deref());
    let raw_locale = current_locale();
    let _ui_locale = theme_bridge::detect_locale(raw_locale.as_deref());

    let app_dirs = match cli.apps_dir.clone() {
        Some(dir) => vec![dir],
        None => app_provider::default_app_dirs(),
    };
    let catalog = if isolated_test {
        Arc::new(RwLock::new(app_provider::scan_catalog(
            &app_dirs,
            raw_locale.as_deref(),
        )))
    } else {
        Arc::new(RwLock::new(app_provider::AppCatalog::default()))
    };
    let reaper = activation::new_reaper();
    let vault = activation::new_vault(token);

    let (host_tx, host_rx) = channel::channel::<HostSignal>();
    if !isolated_test {
        let bg_catalog = Arc::clone(&catalog);
        let bg_tx = host_tx.clone();
        let bg_locale = raw_locale.clone();
        std::thread::spawn(move || {
            let scanned = app_provider::scan_catalog(&app_dirs, bg_locale.as_deref());
            let metas = scanned.records.iter().map(|r| r.meta.clone()).collect();
            if let Ok(mut guard) = bg_catalog.write() {
                *guard = scanned;
            }
            let _ = bg_tx.send(HostSignal::UpdateApps(metas));
        });
    }
    let _reload_guard = cfg_path
        .filter(|_| !isolated_test)
        .and_then(|p| reload::start_config_watcher(p, lr_cfg.clone(), host_tx));

    let blur_policy = Arc::new(Mutex::new(blur_bridge::blur_policy_from_config(
        &lr_cfg,
        DEFAULT_APP_ID,
    )));

    let mut cfg = default_runtime_config(cli.store.clone());
    cfg.surface.mode = cli.mode;
    cfg.surface.app_id = DEFAULT_APP_ID.to_string();
    cfg.surface.margin_top = (lr_cfg.panel.height_px as i32) + 12;
    cfg.surface.blur = lr_cfg.appearance.blur;
    cfg.theme = theme_bridge::cui_theme_from_config(&lr_cfg);
    cfg.fonts = Some(theme_bridge::font_stack_from_config(&lr_cfg));
    cfg.hooks = hooks_impl::build_platform_hooks(catalog, reaper.clone());
    cfg.surface_hooks = blur_bridge::make_surface_hooks(blur_policy);
    cfg.on_activation = Some(activation::make_activation_callback(vault));
    cfg.host_rx = Some(host_rx);
    cfg.close_on_focus_loss = cli.close_on_focus_loss;
    cfg.initial_settings = cli.settings;
    // Initial env token lives in the one-shot `vault` above; keep
    // `WaylandState.forwarded_token` exclusively for subsequent IPC requests.
    cfg.initial_token = None;
    cfg.singleton_owner = singleton_owner;
    cfg.inject_keys = cli.inject_keys.clone();
    cfg.inject_text = cli.inject_text.clone();
    cfg.inject_delay_ms = cli.inject_delay_ms;

    let result = run_overlay(cfg);
    activation::reap_exited(&reaper);
    result
}

/// Headless `--query` compatibility with `m0-launcher`: prints
/// `desktop-id<TAB>name` lines ranked by `xconsoler_core::matcher_app`.
fn run_headless_query(cli: &Cli, query: &str) {
    let dirs = match cli.apps_dir.clone() {
        Some(dir) => vec![dir],
        None => app_provider::default_app_dirs(),
    };
    let locale = current_locale();
    let catalog = app_provider::scan_catalog(&dirs, locale.as_deref());
    for (id, name) in app_provider::rank_query_with_boost(&catalog, query, &cli.boost, 50) {
        println!("{id}\t{name}");
    }
}
