//! Zero-polling `inotify` live configuration hot-reload for `m0-xconsoler`.
//!
//! Uses `config_core::watch::Watcher` inside a tiny blocking `calloop`
//! background loop (0% idle CPU, zero sleep/poll timers). Whenever
//! `~/.config/m0/config.toml` changes (atomic rename or close-write from
//! `m0-settings`), it safely reloads `Config` and pushes `HostSignal` updates
//! into `xconsoler-wayland`'s main `calloop` loop.

use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::Instant;

use calloop::channel::{self, Event as ChannelEvent, Sender};
use calloop::generic::Generic;
use calloop::{EventLoop, Interest, Mode, PostAction};
use config_core::watch::Watcher;
use config_core::Config;
use xconsoler_wayland::HostSignal;

use crate::theme_bridge;

/// RAII stop handle for the `inotify` config watcher thread.
pub struct ReloadGuard {
    stop_tx: Option<Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl Drop for ReloadGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

struct WatchState {
    path: PathBuf,
    watcher: Watcher,
    current: Config,
    host_tx: Sender<HostSignal>,
    stop: bool,
}

/// Start a zero-polling `inotify` watcher on `config_path`, pushing
/// [`HostSignal::ReloadTheme`] and [`HostSignal::ReloadFonts`] into `host_tx`
/// whenever `config.toml` updates. Returns `None` if parent directory cannot
/// be watched (never aborts startup).
pub fn start_config_watcher(
    config_path: PathBuf,
    initial: Config,
    host_tx: Sender<HostSignal>,
) -> Option<ReloadGuard> {
    let watcher = Watcher::new(&config_path).ok()?;
    let (stop_tx, stop_rx) = channel::channel::<()>();

    let join = thread::Builder::new()
        .name("m0-xconsoler-cfg".to_string())
        .spawn(move || {
            let Ok(mut ev_loop) = EventLoop::<WatchState>::try_new() else {
                return;
            };
            let handle = ev_loop.handle();
            let Ok(dup_fd) = watcher.as_fd().try_clone_to_owned() else {
                return;
            };

            let src = Generic::new(dup_fd, Interest::READ, Mode::Level);
            if handle
                .insert_source(src, |_, _, st| {
                    if st.watcher.poll_change(Instant::now()) {
                        on_config_changed(st);
                    }
                    Ok(PostAction::Continue)
                })
                .is_err()
            {
                return;
            }
            if handle
                .insert_source(stop_rx, |ev, _, st| {
                    if matches!(ev, ChannelEvent::Msg(()) | ChannelEvent::Closed) {
                        st.stop = true;
                    }
                })
                .is_err()
            {
                return;
            }

            let mut state = WatchState {
                path: config_path,
                watcher,
                current: initial,
                host_tx,
                stop: false,
            };
            while !state.stop {
                if ev_loop.dispatch(None, &mut state).is_err() {
                    break;
                }
            }
        })
        .ok()?;

    Some(ReloadGuard {
        stop_tx: Some(stop_tx),
        join: Some(join),
    })
}

fn on_config_changed(st: &mut WatchState) {
    let Ok(next) = config_core::io::load(&st.path) else {
        // Ignore transient or corrupt writes; preserve current valid theme.
        return;
    };
    if next.appearance == st.current.appearance {
        return;
    }
    let rebuild_fonts = theme_bridge::fonts_changed(&st.current.appearance, &next.appearance);
    let theme = theme_bridge::cui_theme_from_config(&next);
    let blur = next.appearance.blur;
    st.current = next;

    let _ = st.host_tx.send(HostSignal::ReloadTheme { theme, blur });
    if rebuild_fonts {
        let fonts = theme_bridge::font_stack_from_config(&st.current);
        let _ = st.host_tx.send(HostSignal::ReloadFonts(fonts));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use config_core::ThemePreference;
    use std::time::Duration;

    #[test]
    fn inotify_watcher_emits_reload_signal_on_atomic_config_save() {
        let dir = std::env::temp_dir().join(format!("m0-xc-reload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");

        let mut initial = Config {
            schema_version: config_core::CURRENT_SCHEMA_VERSION,
            ..Config::default()
        };
        initial.appearance.theme = ThemePreference::Dark;
        config_core::io::save(&cfg_path, &initial).unwrap();

        let (tx, rx) = channel::channel::<HostSignal>();
        let guard = start_config_watcher(cfg_path.clone(), initial.clone(), tx)
            .expect("watcher starts");

        // Trigger atomic save (Light 85% blur) and receive HostSignal via calloop.
        let mut updated = initial;
        updated.appearance.theme = ThemePreference::Light;
        updated.appearance.opacity = 85;
        updated.appearance.blur = true;
        config_core::io::save(&cfg_path, &updated).unwrap();

        let mut recv_loop = EventLoop::<Option<(bool, u8)>>::try_new().unwrap();
        recv_loop
            .handle()
            .insert_source(rx, |ev, _, got| {
                if let ChannelEvent::Msg(HostSignal::ReloadTheme { theme, blur }) = ev {
                    *got = Some((theme.palette.is_light && blur, theme.palette.opacity_pct));
                }
            })
            .unwrap();

        let mut got = None;
        for _ in 0..20 {
            recv_loop
                .dispatch(Some(Duration::from_millis(25)), &mut got)
                .unwrap();
            if got.is_some() {
                break;
            }
        }
        assert_eq!(got, Some((true, 85)));

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
