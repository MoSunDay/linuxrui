//! Popover pointer/scroll/click interaction and action execution.

use glass_ui::sysinfo;

use crate::apploop::PanelLoop;
use crate::housekeeping::{close_popover, refresh_sys_detail};
use crate::popover_worker::SysCmd;
use crate::popovers::{self, PopoverAction, PopoverKind};
use crate::power_menu;
use crate::state::SampleKind;

/// Toggle Do-Not-Disturb in memory, offload atomic `config.toml` persistence to
/// `sys_worker` (zero `fsync` stall on the Wayland event loop), and schedule
/// repaints for both the top bar bell and Notification Center.
pub(crate) fn toggle_dnd_and_persist(state: &mut PanelLoop) {
    let dnd = state.notifyd.toggle_dnd();
    state.runtime.dnd = dnd;
    state.sys_worker.send(SysCmd::PersistDnd(dnd));
    state.notify_badge_key = (state.notifyd.unread(), dnd);
    state.panel.dirty = true;
    if matches!(state.popover, Some(PopoverKind::NotifyCenter)) {
        state.popover_dirty = true;
    }
}

pub(crate) fn handle_popover_sample(
    state: &mut PanelLoop,
    kind: SampleKind,
    x: f64,
    y: f64,
    scroll_y: f64,
    now: u64,
) {
    match kind {
        SampleKind::Enter | SampleKind::Motion => {
            if let (Some(pkind), Some(p)) = (state.popover, state.panel.popover_popup.as_ref()) {
                let raw_hover = popovers::hit_test(
                    pkind,
                    p.size,
                    state.runtime.font_scale,
                    &state.sys_detail,
                    state.audio_sinks.len(),
                    &state.net_detail,
                    x,
                    y,
                );
                // Slider tracks have no hover visual; normalize away continuous
                // pct changes so moving the pointer across a slider never
                // triggers identical full-popover software repaints.
                let hover = match raw_hover {
                    Some(PopoverAction::BrightnessSet(_)) | Some(PopoverAction::VolumeSet(_)) => {
                        None
                    }
                    other => other,
                };
                if hover != state.popover_hover {
                    state.popover_hover = hover;
                    state.popover_dirty = true;
                }
            }
        }
        SampleKind::Leave => {
            if state.popover_hover.take().is_some() {
                state.popover_dirty = true;
            }
        }
        SampleKind::Scroll => match state.popover {
            Some(PopoverKind::Brightness) => {
                let delta = if scroll_y < 0.0 { 5 } else { -5 };
                state.sys_worker.send(SysCmd::StepBrightness(delta));
            }
            Some(PopoverKind::Volume) => {
                let delta = if scroll_y < 0.0 { 5 } else { -5 };
                state.sys_worker.send(SysCmd::StepVolume {
                    delta,
                    include_sinks: false,
                });
            }
            Some(PopoverKind::Calendar { year, month }) => {
                let delta = if scroll_y < 0.0 { -1 } else { 1 };
                let (ny, nm) = glass_ui::time::shift_month(year, month, delta);
                state.popover = Some(PopoverKind::Calendar {
                    year: ny,
                    month: nm,
                });
                state.popover_dirty = true;
            }
            _ => {}
        },
        SampleKind::Press => {
            let hit = match (state.popover, state.panel.popover_popup.as_ref()) {
                (Some(pkind), Some(p)) => popovers::hit_test(
                    pkind,
                    p.size,
                    state.runtime.font_scale,
                    &state.sys_detail,
                    state.audio_sinks.len(),
                    &state.net_detail,
                    x,
                    y,
                )
                .map(|act| (pkind, act)),
                _ => None,
            };
            if let Some((pkind, act)) = hit {
                execute_popover_action(state, pkind, act, now);
            }
        }
        _ => {}
    }
}

fn execute_popover_action(
    state: &mut PanelLoop,
    kind: PopoverKind,
    action: PopoverAction,
    now: u64,
) {
    match action {
        PopoverAction::CalendarPrev => {
            if let PopoverKind::Calendar { year, month } = kind {
                let (ny, nm) = glass_ui::time::shift_month(year, month, -1);
                state.popover = Some(PopoverKind::Calendar {
                    year: ny,
                    month: nm,
                });
                state.popover_dirty = true;
            }
        }
        PopoverAction::CalendarNext => {
            if let PopoverKind::Calendar { year, month } = kind {
                let (ny, nm) = glass_ui::time::shift_month(year, month, 1);
                state.popover = Some(PopoverKind::Calendar {
                    year: ny,
                    month: nm,
                });
                state.popover_dirty = true;
            }
        }
        PopoverAction::CalendarToday => {
            let today = glass_ui::time::current_date_parts(now, &state.runtime.timezone);
            state.popover = Some(PopoverKind::Calendar {
                year: today.year,
                month: today.month,
            });
            state.popover_dirty = true;
        }
        PopoverAction::ToggleDnd => {
            toggle_dnd_and_persist(state);
        }
        PopoverAction::ClearHistory => {
            state.notifyd.clear_history();
            state.notify_badge_key = (state.notifyd.unread(), state.notifyd.dnd());
            state.popover_dirty = true;
            state.panel.dirty = true;
        }
        PopoverAction::BrightnessStep(delta) => {
            if let Some(cur) = state.sys.brightness {
                state.sys.brightness = Some((cur as i32 + delta).clamp(5, 100) as u8);
                state.popover_dirty = true;
                state.panel.dirty = true;
            }
            state.sys_worker.send(SysCmd::StepBrightness(delta));
        }
        PopoverAction::BrightnessSet(pct) => {
            let clamped = pct.clamp(5, 100);
            state.sys.brightness = Some(clamped);
            state.popover_dirty = true;
            state.panel.dirty = true;
            state.sys_worker.send(SysCmd::SetBrightness(clamped));
        }
        PopoverAction::OpenDisplays => {
            close_popover(state);
            power_menu::spawn_detached("wdisplays", &[]);
        }
        PopoverAction::SysRefresh => {
            state.sys.load = sysinfo::sample_sys_load(&mut state.cpu_prev);
            refresh_sys_detail(state);
            state.panel.dirty = true;
        }
        PopoverAction::SelectNetIface(idx) => {
            if let Some(iface) = state.sys_detail.net_ifaces.get(idx).cloned() {
                state.net_selected_iface = iface.clone();
                state.sys_worker.send(SysCmd::PersistNetIface(iface));
                state.net_prev = None;
                refresh_sys_detail(state);
            }
        }
        PopoverAction::OpenTerminalMonitor => {
            close_popover(state);
            power_menu::spawn_terminal_monitor();
        }
        PopoverAction::VolumeSet(pct) => {
            state.sys.volume = Some(sysinfo::VolumeStatus {
                percent: pct,
                muted: false,
            });
            state.popover_dirty = true;
            state.panel.dirty = true;
            state.sys_worker.send(SysCmd::SetVolume {
                pct,
                include_sinks: false,
            });
        }
        PopoverAction::VolumeStep(delta) => {
            state.sys_worker.send(SysCmd::StepVolume {
                delta,
                include_sinks: false,
            });
        }
        PopoverAction::VolumeToggleMute => {
            state.sys_worker.send(SysCmd::ToggleMute {
                include_sinks: false,
            });
        }
        PopoverAction::SelectSink(idx) => {
            if let Some(sink) = state.audio_sinks.get(idx) {
                state
                    .sys_worker
                    .send(SysCmd::SetDefaultSink(sink.id.clone()));
            }
        }
        PopoverAction::ToggleWifi => {
            let target = !state.net_detail.wifi_enabled;
            state.net_detail.wifi_enabled = target;
            state.popover_dirty = true;
            state.sys_worker.send(SysCmd::SetWifiEnabled(target));
        }
        PopoverAction::WifiRescan => {
            state.sys_worker.send(SysCmd::RefreshNet { rescan: true });
        }
        PopoverAction::ConnectWifi(idx) => {
            if let Some(ap) = state.net_detail.networks.get(idx) {
                state.sys_worker.send(SysCmd::ConnectWifi(ap.ssid.clone()));
            }
        }
        PopoverAction::OpenNetAdvanced => {
            close_popover(state);
            power_menu::spawn_detached("nm-connection-editor", &[]);
        }
        PopoverAction::OpenBluetooth => {
            close_popover(state);
            power_menu::spawn_detached("blueman-manager", &[]);
        }
    }
}
