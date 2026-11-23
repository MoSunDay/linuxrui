//! The panel event loop (T6.5 idle fix, plan §9.2): calloop owns the
//! blocking wait, no 50 ms polling anywhere on the panel path.
//!
//! Three sources wake the loop: the Wayland socket (configures, buffer
//! releases, pointer samples), the inotify config descriptor (live
//! reload) and the worker wake socket (`wake.rs`). Every wakeup runs one
//! `housekeeping` pass — the same drain/reconcile/paint sequence the old
//! tick loop ran 20 times per second. With no events the only periodic
//! wakeup is the 1 Hz clock repaint, which is exactly what the idle
//! budget reports as "periodic UI" rather than "external event".

use std::os::unix::io::AsFd;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use smithay_client_toolkit::reexports::calloop::generic::Generic;
use smithay_client_toolkit::reexports::calloop::{
    EventLoop, Interest, LoopHandle, Mode, PostAction,
};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::Connection;
use wayland_client::{EventQueue, QueueHandle};

use crate::lifecycle::Phase;
use crate::menu_model::{MenuAnchor, MenuModel};
use crate::notify_model::NotifyView;
use crate::reload::{ConfigWatch, PanelRuntime};
use crate::state::PanelState;
use crate::wake::WakeRx;
use crate::{dbusmenu::MenuHandle, notifyd::NotifydHandle, sni::SniHandle};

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
    pub(crate) menu: MenuModel,
    /// The (anchor, chip x) of the fetch currently in flight.
    pub(crate) pending: Option<(MenuAnchor, u32)>,
    pub(crate) popup_dirty: bool,
    pub(crate) notifyd: NotifydHandle,
    pub(crate) notify_view: Option<Arc<NotifyView>>,
    pub(crate) notify_hover: Option<usize>,
    pub(crate) notify_popup_dirty: bool,
    pub(crate) phase: Phase,
    pub(crate) last_busy: bool,
    pub(crate) lifecycle_now: std::time::Instant,
    pub(crate) drawn_second: u64,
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
    )?;
    while state.quit.is_none() && !state.panel.closed {
        // The only periodic deadline: the clock flips once per second.
        let timeout = next_second_delay();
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
                    crate::reload::poll_and_apply(watch, &mut state.runtime, &mut state.panel);
                }
                Ok(PostAction::Continue)
            })
            .map_err(|e| format!("config watch source: {e}"))?;
    }
    Ok(())
}

/// Time until the next whole second plus a small margin, so the boundary
/// has actually flipped when the housekeeping pass reads the clock.
fn next_second_delay() -> Duration {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let into = now.as_nanos() % 1_000_000_000;
    Duration::from_nanos((1_000_000_000 - into) as u64).saturating_add(Duration::from_millis(2))
}
