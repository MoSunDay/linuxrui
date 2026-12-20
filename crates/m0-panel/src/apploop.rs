//! The panel event loop (T6.5 idle fix, plan §9.2): calloop owns the
//! blocking wait, no 50 ms polling anywhere on the panel path.
//!
//! Three sources wake the loop: the Wayland socket (configures, buffer
//! releases, pointer samples), the inotify config descriptor (live
//! reload) and the worker wake socket (`wake.rs`). Every wakeup runs one
//! `housekeeping` pass — the same drain/reconcile/paint sequence the old
//! tick loop ran 20 times per second. With no events the only periodic
//! wakeup is the clock repaint, aligned to the rendered digits (once a
//! minute in both 24h and 12h modes) — exactly what the idle budget
//! reports as "periodic UI" rather than "external event".

use std::os::unix::io::AsFd;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use smithay_client_toolkit::reexports::calloop::generic::Generic;
use smithay_client_toolkit::reexports::calloop::{
    EventLoop, Interest, LoopHandle, Mode, PostAction,
};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::Connection;
use wayland_client::{EventQueue, QueueHandle};

use crate::glass_render::BarZone;
use crate::hw_watch::{
    self, AudioEventKind, AudioReadOutcome, AudioSpawnOutcome, AudioWatch, AudioWatchState,
    BacklightWatch,
};
use crate::lifecycle::Phase;
use crate::menu_model::{MenuAnchor, MenuModel};
use crate::notify_model::NotifyView;
use crate::popover_worker::{SysCmd, SysWorkerHandle};
use crate::popovers::{PopoverAction, PopoverKind};
use crate::reload::{ConfigWatch, PanelRuntime};
use crate::state::PanelState;
use crate::wake::WakeRx;
use crate::xconsoler_ipc::LauncherState;
use crate::{dbusmenu::MenuHandle, notifyd::NotifydHandle, sni::SniHandle};
use glass_ui::icons::IconCache;
use glass_ui::sysinfo::{BatteryDetail, CpuSnapshot, SysStatus};
use glass_ui::sysinfo_extra::{AudioSink, NetDetail, NetSnapshot, SysLoadDetail};
use text_core::FontStack;

use std::sync::Arc;

/// Everything the housekeeping pass touches. The loop owns it for the
/// whole session; `quit` carries the terminal result out of the pass
/// (a `Phase::Exited` from the lifecycle layer ends the session).
pub(crate) struct PanelLoop {
    pub(crate) conn: Connection,
    pub(crate) qh: QueueHandle<PanelState>,
    pub(crate) panel: PanelState,
    pub(crate) runtime: PanelRuntime,
    /// Live-reload watcher (ADR 0011): the loop owns it, the inotify
    /// source polls a duplicate of its descriptor (calloop's generic
    /// source hands out only `&` to the stored fd owner).
    pub(crate) watch: Option<ConfigWatch>,
    pub(crate) sni: SniHandle,
    pub(crate) menu_handle: MenuHandle,
    pub(crate) sys_worker: SysWorkerHandle,
    pub(crate) audio_watch: AudioWatchState,
    pub(crate) menu: MenuModel,
    /// The (anchor, chip x) of the fetch currently in flight.
    pub(crate) pending: Option<(MenuAnchor, u32)>,
    pub(crate) popup_dirty: bool,
    pub(crate) notifyd: NotifydHandle,
    pub(crate) notify_view: Option<Arc<NotifyView>>,
    pub(crate) notify_hover: Option<usize>,
    pub(crate) notify_popup_dirty: bool,
    pub(crate) power_open: bool,
    pub(crate) power_hover: Option<usize>,
    pub(crate) power_popup_dirty: bool,
    pub(crate) popover: Option<PopoverKind>,
    pub(crate) popover_hover: Option<PopoverAction>,
    pub(crate) popover_dirty: bool,
    pub(crate) sys_detail: SysLoadDetail,
    pub(crate) battery_detail: Option<BatteryDetail>,
    pub(crate) audio_sinks: Vec<AudioSink>,
    pub(crate) net_detail: NetDetail,
    pub(crate) notify_badge_key: (usize, bool),
    pub(crate) bar_hover_x: Option<u32>,
    pub(crate) bar_zones: Vec<BarZone>,
    pub(crate) launcher_state: LauncherState,
    pub(crate) fonts: FontStack,
    pub(crate) icons: IconCache,
    pub(crate) sys: SysStatus,
    pub(crate) cpu_prev: Option<CpuSnapshot>,
    pub(crate) net_prev: Option<NetSnapshot>,
    pub(crate) net_selected_iface: String,
    pub(crate) last_sys_poll: std::time::Instant,
    pub(crate) last_sys_detail_poll: std::time::Instant,
    pub(crate) has_backlight_watch: bool,
    pub(crate) zh: bool,
    pub(crate) phase: Phase,
    pub(crate) last_busy: bool,
    pub(crate) lifecycle_now: std::time::Instant,
    /// Clock text of the last painted frame: the repaint gate compares
    /// the rendered digits, not the raw second, so the bar does not
    /// repaint at 1 Hz for a label that changes once a minute.
    pub(crate) drawn_clock: String,
    /// Toggle phase (500 ms) for SNI items declaring `Status == NeedsAttention`.
    pub(crate) tray_blink_on: bool,
    pub(crate) last_tray_blink: std::time::Instant,
    pub(crate) quit: Option<Result<(), String>>,
}

/// Run until the compositor closes the bar (or the session bus is lost).
pub(crate) fn run(
    state: &mut PanelLoop,
    event_queue: EventQueue<PanelState>,
    wake_rx: WakeRx,
) -> Result<(), String> {
    let mut event_loop: EventLoop<'_, PanelLoop> =
        EventLoop::try_new().map_err(|e| format!("calloop: {e}"))?;
    install_sources(
        &event_loop.handle(),
        &state.conn,
        event_queue,
        state.watch.as_ref(),
        wake_rx,
        &mut state.has_backlight_watch,
    )?;
    try_attach_audio_watch(&event_loop.handle(), state);
    while state.quit.is_none() && !state.panel.closed {
        try_attach_audio_watch(&event_loop.handle(), state);
        let timeout = next_loop_timeout(
            next_clock_delay(),
            state.last_sys_poll.elapsed(),
            matches!(state.popover, Some(PopoverKind::SysLoad)),
            state.last_sys_detail_poll.elapsed(),
            state.sni.has_attention_item(),
            state.last_tray_blink.elapsed(),
        );
        if let Err(e) = event_loop.dispatch(Some(timeout), state) {
            let t = crate::lifecycle::step(state.phase, crate::lifecycle::Event::Disconnected);
            for eff in &t.effects {
                eprintln!(
                    "m0-panel: LIFECYCLE {}",
                    crate::lifecycle::effect_token(eff)
                );
            }
            return Err(format!("dispatch failed: {e}"));
        }
        crate::housekeeping::housekeeping(state)?;
    }
    match state.quit.take() {
        Some(result) => result,
        None => Ok(()),
    }
}

fn install_sources(
    handle: &LoopHandle<'_, PanelLoop>,
    conn: &Connection,
    event_queue: EventQueue<PanelState>,
    watch: Option<&ConfigWatch>,
    wake_rx: WakeRx,
    has_backlight_watch: &mut bool,
) -> Result<(), String> {
    // Wayland first: configures, buffer releases and pointer samples all
    // arrive here. The adapter owns the queue and flushes before sleeping;
    // it dispatches into the bar state the loop carries (`PanelLoop`
    // wraps it, so `WaylandSource::insert` — which requires the loop
    // data to be the queue state — is not usable).
    let source: WaylandSource<PanelState> = WaylandSource::new(conn.clone(), event_queue);
    handle
        .insert_source(source, |_, queue, state: &mut PanelLoop| {
            queue.dispatch_pending(&mut state.panel)
        })
        .map_err(|e| format!("wayland source: {e}"))?;

    // Worker wakeups: one byte per published event, drained here so the
    // level-triggered source never re-fires on stale bytes.
    let source = Generic::new(wake_rx, Interest::READ, Mode::Level);
    handle
        .insert_source(source, |_, rx, _state: &mut PanelLoop| {
            rx.drain();
            Ok(PostAction::Continue)
        })
        .map_err(|e| format!("wake source: {e}"))?;

    // Config live reload: the inotify descriptor is readable exactly when
    // a save landed. The source holds a duplicate of the descriptor (the
    // watcher itself stays in the loop state, so the apply loop keeps
    // its `&mut` access to the coalescing state).
    if let Some(watch) = watch {
        let fd = watch
            .as_fd()
            .try_clone_to_owned()
            .map_err(|e| format!("config watch fd: {e}"))?;
        let source = Generic::new(fd, Interest::READ, Mode::Level);
        handle
            .insert_source(source, |_, _fd, state: &mut PanelLoop| {
                if let Some(watch) = state.watch.as_mut() {
                    let prev_family = state.runtime.font_family.clone();
                    let prev_cjk = state.runtime.font_cjk_family.clone();
                    let prev_icon_theme = state.runtime.icon_theme.clone();
                    crate::reload::poll_and_apply(watch, &mut state.runtime, &mut state.panel);
                    if state.notifyd.set_dnd(state.runtime.dnd) {
                        state.notify_badge_key = (state.notifyd.unread(), state.runtime.dnd);
                        state.panel.dirty = true;
                        if matches!(state.popover, Some(PopoverKind::NotifyCenter)) {
                            state.popover_dirty = true;
                        }
                    }
                    if state.panel.dirty {
                        let font_pair = (state.runtime.font_family != prev_family
                            || state.runtime.font_cjk_family != prev_cjk)
                            .then(|| {
                                (
                                    state.runtime.font_family.clone(),
                                    state.runtime.font_cjk_family.clone(),
                                )
                            });
                        let icon_theme = (state.runtime.icon_theme != prev_icon_theme)
                            .then(|| state.runtime.icon_theme.clone());
                        if font_pair.is_some() || icon_theme.is_some() {
                            state.sys_worker.send(SysCmd::ReloadAssets {
                                font_pair,
                                icon_theme,
                            });
                        }
                        if state.panel.popup.is_some() {
                            state.popup_dirty = true;
                        }
                        if state.panel.notify_popup.is_some() {
                            state.notify_popup_dirty = true;
                        }
                        if state.panel.power_popup.is_some() {
                            state.power_popup_dirty = true;
                        }
                        if state.panel.popover_popup.is_some() {
                            state.popover_dirty = true;
                        }
                    }
                }
                Ok(PostAction::Continue)
            })
            .map_err(|e| format!("config watch source: {e}"))?;
    }

    // Backlight uevents: instant display brightness updates when Fn keys or
    // external tools write `/sys/class/backlight/*/brightness` (zero polling).
    if let Some(backlight) = BacklightWatch::open() {
        let source = Generic::new(backlight, Interest::READ, Mode::Level);
        if handle
            .insert_source(source, |_, watch, state: &mut PanelLoop| {
                if watch.drain_backlight_change() {
                    let next = glass_ui::sysinfo::read_brightness();
                    if next != state.sys.brightness {
                        state.sys.brightness = next;
                        state.panel.dirty = true;
                        if matches!(state.popover, Some(PopoverKind::Brightness)) {
                            state.popover_dirty = true;
                        }
                    }
                }
                Ok(PostAction::Continue)
            })
            .is_ok()
        {
            *has_backlight_watch = true;
        }
    }
    Ok(())
}

/// Attach (or re-attach after PipeWire/PulseAudio restart) the event-driven
/// `pactl subscribe` source when an audio server is reachable.
fn try_attach_audio_watch(handle: &LoopHandle<'_, PanelLoop>, state: &mut PanelLoop) {
    if state.audio_watch.active || state.audio_watch.disabled {
        return;
    }
    if state
        .audio_watch
        .retry_at
        .is_some_and(|deadline| Instant::now() < deadline)
    {
        return;
    }
    match AudioWatch::spawn() {
        AudioSpawnOutcome::Running(watch) => {
            state.audio_watch.line_buf.clear();
            let source = Generic::new(watch, Interest::READ, Mode::Level);
            let inserted = handle.insert_source(source, |_, w, st: &mut PanelLoop| {
                let (ev, eof) = match w.read_events(&mut st.audio_watch.line_buf) {
                    AudioReadOutcome::Active(ev) => (ev, false),
                    AudioReadOutcome::Eof(ev) => (ev, true),
                };
                match ev {
                    AudioEventKind::Topology if matches!(st.popover, Some(PopoverKind::Volume)) => {
                        st.sys_worker.request_audio_refresh();
                    }
                    AudioEventKind::Topology | AudioEventKind::Volume => {
                        st.sys_worker.request_volume_refresh();
                    }
                    AudioEventKind::None => {}
                }
                if eof {
                    st.audio_watch.active = false;
                    st.audio_watch.line_buf.clear();
                    if w.ran_healthily() {
                        st.audio_watch.failures = 0;
                    }
                    let delay = hw_watch::audio_retry_backoff(st.audio_watch.failures);
                    st.audio_watch.failures = st.audio_watch.failures.saturating_add(1);
                    st.audio_watch.retry_at = Some(Instant::now() + delay);
                    return Ok(PostAction::Remove);
                }
                Ok(PostAction::Continue)
            });
            if inserted.is_ok() {
                let needs_resync =
                    state.audio_watch.has_connected_once || state.sys.volume.is_none();
                state.audio_watch.active = true;
                state.audio_watch.retry_at = None;
                state.audio_watch.has_connected_once = true;
                if needs_resync {
                    if matches!(state.popover, Some(PopoverKind::Volume)) {
                        state.sys_worker.request_audio_refresh();
                    } else {
                        state.sys_worker.request_volume_refresh();
                    }
                }
            } else {
                let delay = hw_watch::audio_retry_backoff(state.audio_watch.failures);
                state.audio_watch.failures = state.audio_watch.failures.saturating_add(1);
                state.audio_watch.retry_at = Some(Instant::now() + delay);
            }
        }
        AudioSpawnOutcome::NotInstalled => {
            state.audio_watch.disabled = true;
        }
        AudioSpawnOutcome::NoServer => {
            // Re-check cheaply every 5s in case PipeWire starts after panel boot.
            state.audio_watch.retry_at = Some(Instant::now() + Duration::from_secs(5));
        }
        AudioSpawnOutcome::Failed => {
            let delay = hw_watch::audio_retry_backoff(state.audio_watch.failures);
            state.audio_watch.failures = state.audio_watch.failures.saturating_add(1);
            state.audio_watch.retry_at = Some(Instant::now() + delay);
        }
    }
}

/// Pure remaining-deadline calculation so unrelated Wayland/worker wakeups
/// never stretch the 2s sys poll (or 1s SysLoad / 500ms blink cadence).
pub(crate) fn next_loop_timeout(
    clock_delay: Duration,
    sys_elapsed: Duration,
    sysload_open: bool,
    sys_detail_elapsed: Duration,
    has_attention: bool,
    blink_elapsed: Duration,
) -> Duration {
    const MIN_SLEEP: Duration = Duration::from_millis(10);
    let sys_rem = crate::housekeeping::SYS_POLL_INTERVAL
        .saturating_sub(sys_elapsed)
        .max(MIN_SLEEP);
    let mut timeout = clock_delay.min(sys_rem);
    if sysload_open {
        let detail_rem = crate::housekeeping::SYS_DETAIL_LIVE_INTERVAL
            .saturating_sub(sys_detail_elapsed)
            .max(MIN_SLEEP);
        timeout = timeout.min(detail_rem);
    }
    if has_attention {
        let blink_rem = Duration::from_millis(500)
            .saturating_sub(blink_elapsed)
            .max(MIN_SLEEP);
        timeout = timeout.min(blink_rem);
    }
    timeout
}

/// How often the rendered clock text actually changes: both 24h and 12h
/// modes render only hours and minutes (1/60 Hz).
pub(crate) fn clock_text_period() -> Duration {
    Duration::from_secs(60)
}

/// Time until the clock text is next due to change, from `now` (elapsed
/// since the epoch), plus a small margin so the boundary has actually
/// flipped when the housekeeping pass reads the clock.
pub(crate) fn clock_delay_from(now: Duration) -> Duration {
    let period = clock_text_period();
    let into = now.as_nanos() % period.as_nanos();
    period.saturating_sub(Duration::from_nanos(into as u64)) + Duration::from_millis(2)
}

fn next_clock_delay() -> Duration {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    clock_delay_from(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_period_matches_rendered_digits() {
        // Neither 24h nor 12h renders seconds (see glass_ui::time::format_panel_clock).
        assert_eq!(clock_text_period(), Duration::from_secs(60));
    }

    #[test]
    fn clock_delay_aligns_to_the_next_text_change() {
        // 1.5 s into a minute -> 58.5 s to the next minute + margin.
        assert_eq!(
            clock_delay_from(Duration::from_millis(1_500)),
            Duration::from_millis(58_502)
        );
        // 50 s into a minute -> 10 s out + margin.
        assert_eq!(
            clock_delay_from(Duration::from_secs(50)),
            Duration::from_millis(10_002)
        );
        // Exactly on a boundary: a full period, never zero (which would
        // turn the loop into a busy spin).
        assert_eq!(
            clock_delay_from(Duration::from_secs(120)),
            Duration::from_millis(60_002)
        );
    }

    #[test]
    fn clock_delay_stays_inside_one_period() {
        let d = clock_delay_from(Duration::from_nanos(123_456_789));
        assert!(d > Duration::from_millis(2), "delay {d:?} must be positive");
        assert!(
            d <= clock_text_period() + Duration::from_millis(2),
            "delay {d:?} must not exceed one period"
        );
    }

    #[test]
    fn loop_timeout_subtracts_elapsed_time_and_clamps_minimum() {
        // An event at 1.8s into the 2s sys poll leaves 200ms, not a fresh 2s.
        let t = next_loop_timeout(
            Duration::from_secs(30),
            Duration::from_millis(1_800),
            false,
            Duration::ZERO,
            false,
            Duration::ZERO,
        );
        assert_eq!(t, Duration::from_millis(200));

        // Overdue elapsed time clamps to 10ms minimum to avoid zero-sleep spinning.
        let t_min = next_loop_timeout(
            Duration::from_secs(30),
            Duration::from_secs(5),
            false,
            Duration::ZERO,
            false,
            Duration::ZERO,
        );
        assert_eq!(t_min, Duration::from_millis(10));

        // Open SysLoad and attention blink further tighten the remaining deadline.
        let t_blink = next_loop_timeout(
            Duration::from_secs(30),
            Duration::ZERO,
            true,
            Duration::from_millis(700),
            true,
            Duration::from_millis(450),
        );
        assert_eq!(t_blink, Duration::from_millis(50));
    }
}
