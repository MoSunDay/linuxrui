//! LinuxRUI integration bridge for `m0-xconsoler` OpenCoder full-duplex voice
//! mode (`Ctrl+K`), syncing LinuxRUI theme, opacity, Kawase blur, fonts, and
//! live `inotify` config reload into `xconsoler-wayland`'s Siri voice overlay.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use calloop::channel::{self, Event as ChannelEvent, Sender};
use calloop::generic::Generic;
use calloop::{EventLoop, Interest, Mode, PostAction};
use config_core::watch::Watcher;
use config_core::{Config, ThemePreference};
use xconsoler_cui::voice::VoiceThemeMode;
use xconsoler_wayland::xconsoler_voice::ipc::{self, VoiceIpcCommand};
use xconsoler_wayland::{default_voice_overlay_config, run_voice_overlay, VoiceHostSignal};

use crate::blur_bridge;
use crate::cli::{Cli, OpencoderAction, VOICE_APP_ID};
use crate::theme_bridge;

/// Dispatches `--opencoder-{toggle,stop,cancel,flush,status}` in `m0-xconsoler`.
pub fn run_opencoder(cli: &Cli, action: OpencoderAction) -> ExitCode {
    let sock = ipc::voice_socket_path();
    match action {
        OpencoderAction::Status => {
            match ipc::send_command(&sock, VoiceIpcCommand::Status) {
                Ok(Some(json)) if !json.is_empty() => println!("{json}"),
                Ok(_) => println!("{{\"active\":false,\"phase\":\"idle\",\"phase_code\":0}}"),
                Err(e) => {
                    eprintln!("m0-xconsoler: opencoder status failed: {e}");
                    return ExitCode::FAILURE;
                }
            }
            ExitCode::SUCCESS
        }
        OpencoderAction::Stop => send_control(&sock, VoiceIpcCommand::Stop),
        OpencoderAction::Cancel => send_control(&sock, VoiceIpcCommand::Cancel),
        OpencoderAction::Flush => send_control(&sock, VoiceIpcCommand::Flush),
        OpencoderAction::Toggle => match ipc::send_command(&sock, VoiceIpcCommand::Toggle) {
            Ok(Some(_)) => ExitCode::SUCCESS,
            Ok(None) => launch_overlay(cli),
            Err(e) => {
                eprintln!("m0-xconsoler: opencoder IPC warning: {e}");
                launch_overlay(cli)
            }
        },
    }
}

fn send_control(sock: &std::path::Path, cmd: VoiceIpcCommand) -> ExitCode {
    if let Err(e) = ipc::send_command(sock, cmd) {
        eprintln!("m0-xconsoler: opencoder {} failed: {e}", cmd.wire_str());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn voice_appearance(cfg: &Config) -> (VoiceThemeMode, f32, bool) {
    let is_light = matches!(cfg.appearance.theme, ThemePreference::Light);
    let mode = if is_light {
        VoiceThemeMode::Light
    } else {
        VoiceThemeMode::Dark
    };
    let eff = theme_bridge::effective_opacity(cfg.appearance.opacity, cfg.appearance.blur, is_light);
    let opacity = (f32::from(eff) / 100.0).clamp(0.55, 1.0);
    (mode, opacity, cfg.appearance.blur)
}

fn launch_overlay(cli: &Cli) -> ExitCode {
    let cfg_path = config_core::io::default_path();
    let lr_cfg = theme_bridge::load_config_safe(cfg_path.as_deref());
    let (theme, opacity, blur) = voice_appearance(&lr_cfg);

    let (host_tx, host_rx) = channel::channel::<VoiceHostSignal>();
    let _reload_guard = cfg_path
        .and_then(|p| start_voice_config_watcher(p, lr_cfg.clone(), host_tx));

    let blur_policy = Arc::new(Mutex::new(blur_bridge::blur_policy_from_config(
        &lr_cfg,
        VOICE_APP_ID,
    )));

    let mut cfg = default_voice_overlay_config();
    cfg.app_id = VOICE_APP_ID.to_string();
    cfg.theme = theme;
    cfg.opacity = opacity;
    cfg.blur = blur;
    cfg.fonts = Some(theme_bridge::font_stack_from_config(&lr_cfg));
    cfg.opencoder_config_path = cli.opencoder_config.clone();
    cfg.surface_hooks = blur_bridge::make_surface_hooks(blur_policy);
    cfg.host_rx = Some(host_rx);

    match run_voice_overlay(cfg) {
        Ok(code) => ExitCode::from((code.clamp(0, 255)) as u8),
        Err(e) => {
            eprintln!("m0-xconsoler: opencoder voice overlay failed: {e}");
            ExitCode::FAILURE
        }
    }
}

struct VoiceReloadGuard {
    stop_tx: Option<Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl Drop for VoiceReloadGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

struct VoiceWatchState {
    path: PathBuf,
    watcher: Watcher,
    current: Config,
    host_tx: Sender<VoiceHostSignal>,
    stop: bool,
}

fn start_voice_config_watcher(
    config_path: PathBuf,
    initial: Config,
    host_tx: Sender<VoiceHostSignal>,
) -> Option<VoiceReloadGuard> {
    let watcher = Watcher::new(&config_path).ok()?;
    let (stop_tx, stop_rx) = channel::channel::<()>();
    let join = thread::Builder::new()
        .name("m0-xc-voice-cfg".to_string())
        .spawn(move || {
            let Ok(mut ev_loop) = EventLoop::<VoiceWatchState>::try_new() else {
                return;
            };
            let handle = ev_loop.handle();
            let Ok(dup_fd) = watcher.as_fd().try_clone_to_owned() else {
                return;
            };
            let src = Generic::new(dup_fd, Interest::READ, Mode::Level);
            if handle
                .insert_source(src, |_, _, st| {
                    if st.watcher.poll_change_raw() {
                        if let Ok(next) = config_core::io::load(&st.path) {
                            if next.appearance != st.current.appearance {
                                let rebuild_fonts = theme_bridge::fonts_changed(
                                    &st.current.appearance,
                                    &next.appearance,
                                );
                                let (theme, opacity, blur) = voice_appearance(&next);
                                st.current = next;
                                let _ = st.host_tx.send(VoiceHostSignal::ReloadAppearance {
                                    theme,
                                    opacity,
                                    blur,
                                });
                                if rebuild_fonts {
                                    let fonts = theme_bridge::font_stack_from_config(&st.current);
                                    let _ = st.host_tx.send(VoiceHostSignal::ReloadFonts(fonts));
                                }
                            }
                        }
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
            let mut state = VoiceWatchState {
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
    Some(VoiceReloadGuard {
        stop_tx: Some(stop_tx),
        join: Some(join),
    })
}
