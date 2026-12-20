//! `xconsoler-core::hooks::PlatformHooks` adapter wiring `m0-xconsoler` to
//! `linuxrui`'s `desktop-entry` catalog, `launch-core` planning, Wayland
//! `xdg-activation-v1` tokens, non-blocking child reaping, and pure Wayland
//! `wl-copy` clipboard.

use std::sync::{Arc, RwLock};

use launch_core::LaunchPlan;
use xconsoler_core::clipboard;
use xconsoler_core::exec::ExecOutcome;
use xconsoler_core::hooks::{AppCandidateMeta, PlatformHooks};

use crate::activation::{self, ChildReaper};
use crate::app_provider::{self, AppCatalog};

/// Assemble the pure-functional [`PlatformHooks`] table injected into
/// `xconsoler-wayland::RuntimeConfig`.
#[cfg(test)]
pub fn build_platform_hooks(
    catalog: Arc<RwLock<AppCatalog>>,
    reaper: ChildReaper,
) -> PlatformHooks {
    build_platform_hooks_with_scan(catalog, reaper, Vec::new(), None)
}

/// Assemble [`PlatformHooks`] whose `list_apps` closure lazily populates
/// `catalog` via `app_cache::load_or_scan_catalog` on `run_overlay`'s single
/// background scan thread (avoiding a redundant second startup thread).
pub fn build_platform_hooks_with_scan(
    catalog: Arc<RwLock<AppCatalog>>,
    reaper: ChildReaper,
    app_dirs: Vec<std::path::PathBuf>,
    locale: Option<String>,
) -> PlatformHooks {
    let list_cat = catalog.clone();
    let launch_cat = catalog;
    let launch_reaper = reaper.clone();
    let url_reaper = reaper;

    PlatformHooks {
        list_apps: Arc::new(move || {
            if let Ok(guard) = list_cat.read() {
                if !guard.records.is_empty() {
                    return app_provider::metas(&guard);
                }
            }
            if app_dirs.is_empty() {
                return Vec::new();
            }
            let scanned = crate::app_cache::load_or_scan_catalog(&app_dirs, locale.as_deref());
            let metas = app_provider::metas(&scanned);
            if let Ok(mut guard) = list_cat.write() {
                *guard = scanned;
            }
            metas
        }),
        launch_app: Arc::new(move |meta, activation_token| {
            launch_desktop_app(&launch_cat, &launch_reaper, meta, activation_token)
        }),
        open_url: Arc::new(move |url| open_url_detached(&url_reaper, url)),
        copy_clipboard: Arc::new(clipboard::copy),
    }
}

fn launch_desktop_app(
    catalog: &Arc<RwLock<AppCatalog>>,
    reaper: &ChildReaper,
    meta: &AppCandidateMeta,
    activation_token: Option<&str>,
) -> ExecOutcome {
    let record = {
        let Ok(guard) = catalog.read() else {
            return ExecOutcome::Failure("application catalog unavailable".to_string());
        };
        match app_provider::find_record(&guard, meta) {
            Some(rec) => rec.clone(),
            None => {
                return ExecOutcome::Failure(format!("desktop entry not found: {}", meta.id));
            }
        }
    };

    let adapter = if record.terminal {
        match activation::terminal_adapter_from_env() {
            Ok(a) => a,
            Err(err) => return ExecOutcome::Failure(err),
        }
    } else {
        None
    };

    let plan = match activation::plan_desktop_launch(&record, activation_token, adapter.as_deref())
    {
        Ok(p) => p,
        Err(err) => return ExecOutcome::Failure(err),
    };

    match activation::spawn_plan(&plan, reaper) {
        Ok(_) => ExecOutcome::Success(record.display_name),
        Err(err) => ExecOutcome::Failure(err),
    }
}

fn open_url_detached(reaper: &ChildReaper, url: &str) -> ExecOutcome {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return ExecOutcome::Failure("url required".to_string());
    }
    let plan = LaunchPlan {
        argv: vec!["xdg-open".to_string(), trimmed.to_string()],
        working_directory: None,
        activation_env: None,
        dbus: None,
    };
    match activation::spawn_plan(&plan, reaper) {
        Ok(_) => ExecOutcome::Success(trimmed.to_string()),
        Err(err) => ExecOutcome::Failure(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;
    use xconsoler_core::action::Action;
    use xconsoler_core::app as core_app;
    use xconsoler_core::platform::Platform;
    use xconsoler_core::run;
    use xconsoler_core::state::{self, Mode};
    use xconsoler_core::storage::{self, Store};

    fn test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("m0-xc-hooks-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn launch_success_records_history_closes_overlay_and_forwards_token() {
        let dir = test_dir("ok");
        let apps_dir = dir.join("apps");
        fs::create_dir_all(&apps_dir).unwrap();
        let token_file = dir.join("token.txt");
        let store_path = dir.join("store.json");

        fs::write(
            apps_dir.join("wechat.desktop"),
            format!(
                "[Desktop Entry]\nType=Application\nName=WeChat\nName[zh_CN]=微信\nExec=/bin/sh -c \"printf %%s:%%s $XDG_ACTIVATION_TOKEN $DESKTOP_STARTUP_ID > {}\"\n",
                token_file.display()
            ),
        )
        .unwrap();

        let cat = Arc::new(RwLock::new(app_provider::scan_catalog_with_env(
            std::slice::from_ref(&apps_dir),
            Some("zh_CN.UTF-8"),
            None,
            Some("/bin:/usr/bin"),
        )));
        let reaper = activation::new_reaper();
        let hooks = build_platform_hooks(cat, reaper.clone());

        let mut app = state::new(Store::default(), true);
        state::refresh_apps(&mut app, &hooks);
        app.input = "wx".to_string();
        run::execute_with_hooks(&mut app, Platform::Linux, &store_path, &hooks, Some("tok-live-9"));

        assert!(app.quit, "successful launch must close overlay");
        assert_eq!(app.status, Some((true, "app ok: 微信".to_string())));
        assert_eq!(storage::load(&store_path).history.len(), 1);
        assert!(activation::drain_reaper(&reaper, Duration::from_secs(3)));
        assert_eq!(activation::reaper_stats(&reaper), (1, 1));
        assert_eq!(fs::read_to_string(&token_file).unwrap(), "tok-live-9:tok-live-9");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn launch_failure_keeps_overlay_open_with_red_status_and_no_history() {
        let dir = test_dir("fail");
        let apps_dir = dir.join("apps");
        fs::create_dir_all(&apps_dir).unwrap();
        let store_path = dir.join("store.json");

        fs::write(
            apps_dir.join("broken.desktop"),
            "[Desktop Entry]\nType=Application\nName=BrokenApp\nExec=/nonexistent/m0_xc_no_such_bin\n",
        )
        .unwrap();
        fs::write(
            apps_dir.join("term.desktop"),
            "[Desktop Entry]\nType=Application\nName=TermApp\nExec=htop\nTerminal=true\n",
        )
        .unwrap();

        let cat = Arc::new(RwLock::new(app_provider::scan_catalog_with_env(
            std::slice::from_ref(&apps_dir),
            None,
            None,
            Some("/bin:/usr/bin"),
        )));
        let reaper = activation::new_reaper();
        let hooks = build_platform_hooks(cat, reaper);

        let mut app = state::new(Store::default(), true);
        state::refresh_apps(&mut app, &hooks);
        app.input = "app broken".to_string();
        run::execute_with_hooks(&mut app, Platform::Linux, &store_path, &hooks, None);
        assert!(!app.quit, "failed launch must keep overlay open");
        assert!(matches!(app.status, Some((false, _))));
        assert!(app.store.history.is_empty());

        // Native xconsoler-core colon alias & /settings remain 100% intact.
        app.input = ":add ping printf %s {input}".to_string();
        core_app::apply_with_hooks(&mut app, Action::SubmitColon, Platform::Linux, &store_path, &hooks, None);
        assert!(matches!(app.status, Some((true, _))));
        app.input = "/settings".to_string();
        run::execute_with_hooks(&mut app, Platform::Linux, &store_path, &hooks, None);
        assert!(matches!(app.mode, Mode::Settings(_)));

        let _ = fs::remove_dir_all(&dir);
    }
}
