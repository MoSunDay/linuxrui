//! `m0-xconsoler`: LinuxRUI's zero-Slint self-drawn pure-CUI unified launcher
//! backed directly by `xconsoler-core`, `xconsoler-cui`, and `xconsoler-wayland`.

mod cli;
mod scan;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;

use config_core::{Config, ThemePreference};
use xconsoler_core::matcher::Candidate;
use xconsoler_core::matcher_app;
use xconsoler_cui::{glass_dark, glass_light, typography_from_pt, CuiTheme};
use xconsoler_wayland::singleton::{self, Acquisition, Intent, IpcRequest};
use xconsoler_wayland::{default_runtime_config, run_overlay};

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

fn load_linuxrui_config() -> Config {
    config_core::io::default_path()
        .and_then(|p| config_core::io::load(&p).ok())
        .unwrap_or_default()
}

/// Derive a frosted-glass `CuiTheme` from `config-core` (extended with live
/// reload, `glass-ui` font stack & blur bridging in `04-2`).
pub(crate) fn theme_from_config(cfg: &Config) -> CuiTheme {
    let ap = &cfg.appearance;
    let mut theme = match ap.theme {
        ThemePreference::Light => glass_light(ap.opacity, ap.blur),
        ThemePreference::Dark | ThemePreference::Auto => glass_dark(ap.opacity, ap.blur),
    };
    theme.typo = typography_from_pt(ap.font_size_pt, ap.corner_radius_px as f32);
    theme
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

    let lr_cfg = load_linuxrui_config();
    let mut cfg = default_runtime_config(cli.store.clone());
    cfg.surface.mode = cli.mode;
    cfg.surface.app_id = DEFAULT_APP_ID.to_string();
    cfg.surface.margin_top = (lr_cfg.panel.height_px as i32) + 12;
    cfg.surface.blur = lr_cfg.appearance.blur;
    cfg.theme = theme_from_config(&lr_cfg);
    cfg.close_on_focus_loss = cli.close_on_focus_loss;
    cfg.initial_settings = cli.settings;
    cfg.initial_token = token;
    cfg.singleton_owner = singleton_owner;
    cfg.inject_keys = cli.inject_keys.clone();
    cfg.inject_text = cli.inject_text.clone();
    cfg.inject_delay_ms = cli.inject_delay_ms;

    if let Some(apps_dir) = cli.apps_dir.clone() {
        let apps = scan::scan_apps_in_dirs(&[apps_dir]);
        cfg.hooks.list_apps = std::sync::Arc::new(move || apps.clone());
    }

    run_overlay(cfg)
}

/// Headless `--query` compatibility with `m0-launcher`: prints
/// `desktop-id<TAB>name` lines ranked by `xconsoler_core::matcher_app`.
fn run_headless_query(cli: &Cli, query: &str) {
    let dirs = match cli.apps_dir.clone() {
        Some(dir) => vec![dir],
        None => scan::default_app_dirs(),
    };
    let apps = scan::scan_apps_in_dirs(&dirs);
    let mut boost_counts: HashMap<&str, usize> = HashMap::new();
    for id in &cli.boost {
        *boost_counts.entry(id.as_str()).or_insert(0) += 1;
    }

    let mut ranked = matcher_app::rank_apps_scored(&apps, query, 50, query.trim().is_empty());
    ranked.sort_by(|(sa, ca), (sb, cb)| {
        let id_a = match ca {
            Candidate::App { id, .. } => id.as_str(),
            _ => "",
        };
        let id_b = match cb {
            Candidate::App { id, .. } => id.as_str(),
            _ => "",
        };
        let ba = boost_counts.get(id_a).copied().unwrap_or(0);
        let bb = boost_counts.get(id_b).copied().unwrap_or(0);
        sb.cmp(sa).then(bb.cmp(&ba)).then(id_a.cmp(id_b))
    });

    for (_, cand) in ranked {
        if let Candidate::App { id, name, .. } = cand {
            println!("{id}\t{name}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_from_config_maps_light_and_dark_presets() {
        let mut cfg = Config::default();
        cfg.appearance.theme = ThemePreference::Light;
        cfg.appearance.opacity = 85;
        let light = theme_from_config(&cfg);
        assert!(light.palette.is_light);
        assert_eq!(light.palette.opacity_pct, 85);

        cfg.appearance.theme = ThemePreference::Dark;
        let dark = theme_from_config(&cfg);
        assert!(!dark.palette.is_light);
    }
}
