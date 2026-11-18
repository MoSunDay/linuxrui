//! The calloop event loop: wayland source + tick timer, one render path.
//!
//! Repays the ADR 0003 debt: instead of a sleep-poll thread, every wakeup
//! comes from calloop — either wayland events (configures, buffer releases,
//! keyboard) or the 20 Hz tick that drains key queues, executes UI actions,
//! reaps children and renders the next frame under the `buffer_free` gate.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopHandle};
use calloop_wayland_source::WaylandSource;
use slint::ComponentHandle;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::wl_shm;
use smithay_client_toolkit::reexports::client::Connection;

use crate::index::AppRow;
use crate::inject::Injector;
use crate::keys;
use crate::pixels;
use crate::spawn::{self, SpawnOutcome};
use crate::ui_state::{self, UiAction};
use crate::wayland::App;
use crate::{LauncherItem, LauncherPopup};

/// Popup size, logical px (mirrored by the audit harness).
pub const POPUP_W: u32 = 480;
pub const POPUP_H: u32 = 400;
/// Tick rate of the housekeeping timer.
const TICK: Duration = Duration::from_millis(50);
/// How long the final reap may block before giving up.
const REAP_TIMEOUT: Duration = Duration::from_secs(3);

/// Options collected from the CLI.
pub struct RunOptions {
    pub rows: Vec<AppRow>,
    pub inject_spec: String,
    pub inject_delay_ms: u64,
}

/// Connect, map the popup, run the loop, return the process exit code.
pub fn run(options: RunOptions) -> Result<i32, String> {
    // Slint must know its platform before the first component is created.
    let window = crate::platform::new_window();
    crate::platform::install(window.clone())?;

    let conn = Connection::connect_to_env()
        .map_err(|e| format!("could not connect to a Wayland compositor ({e})"))?;
    let (globals, event_queue) =
        registry_queue_init::<App>(&conn).map_err(|e| format!("registry: {e}"))?;

    let ui_hub = ui_state::shared();
    let mut app = App::new(
        conn.clone(),
        &globals,
        &event_queue.handle(),
        POPUP_W,
        POPUP_H,
        window.clone(),
        ui_hub.clone(),
        options.rows.clone(),
    )?;

    // The component stays alive for the whole run (also reachable through
    // App for property syncs such as the FOCUS badge).
    let ui = build_ui(&options.rows, &ui_hub)?;
    app.ui = ui.as_weak();
    app.window
        .set_size(slint::WindowSize::Physical(slint::PhysicalSize::new(
            POPUP_W, POPUP_H,
        )));
    ui.show().map_err(|e| e.to_string())?;

    // Fail fast on a bad --inject-keys spec and log the plan for the
    // harness; the real schedule starts inside tick() at the first frame.
    let mut injector = None;
    if !options.inject_spec.is_empty() {
        let steps = keys::parse_inject_spec(&options.inject_spec)
            .map_err(|e| format!("--inject-keys: {e}"))?;
        let key_count = steps
            .iter()
            .filter(|s| matches!(s, keys::InjectStep::Key(_)))
            .count();
        println!(
            "INJECT_PLAN keys={} sleep={:.2}s delay_ms={}",
            key_count,
            keys::total_sleep(&steps),
            options.inject_delay_ms
        );
    }

    let mut event_loop: EventLoop<App> =
        EventLoop::try_new().map_err(|e| format!("calloop: {e}"))?;
    install_sources(&event_loop.handle(), &conn, event_queue)?;

    let mut quit: Option<i32> = None;
    while quit.is_none() {
        event_loop
            .dispatch(Some(Duration::from_millis(250)), &mut app)
            .map_err(|e| format!("event loop: {e}"))?;
        tick(
            &mut app,
            options.inject_spec.as_str(),
            options.inject_delay_ms,
            &mut injector,
        );
        quit = app.quit;
    }

    let reaped = app.reaper.drain(REAP_TIMEOUT);
    println!("{}", app.reaper.summary_line());
    println!("REAPED_ALL={}", reaped);
    Ok(quit.unwrap_or(0))
}

fn install_sources(
    handle: &LoopHandle<'_, App>,
    conn: &Connection,
    event_queue: wayland_client::EventQueue<App>,
) -> Result<(), String> {
    // Wayland first: configures, buffer releases and keyboard events all
    // arrive through this source, auto-dispatched into `App`.
    WaylandSource::new(conn.clone(), event_queue)
        .insert(handle.clone())
        .map_err(|e| format!("wayland source: {e}"))?;

    // Housekeeping wakeup: tick() runs right after each loop wakeup; the
    // timer itself carries no work, it only bounds the sleep between ticks.
    handle
        .insert_source(Timer::from_duration(TICK), |_, _, _| {
            TimeoutAction::ToDuration(TICK)
        })
        .map_err(|e| format!("tick timer: {e}"))?;
    Ok(())
}

/// One housekeeping pass: state sync, slint input dispatch, UI actions,
/// reaping, focus badge sync, injection, and (under the buffer gate) render.
fn tick(app: &mut App, inject_spec: &str, inject_delay_ms: u64, injector: &mut Option<Injector>) {
    app.apply_pending();
    slint::platform::update_timers_and_animations();

    // Build the injection schedule once the popup actually mapped; keys then
    // flow through the exact path real wl_keyboard keys take.
    if app.first_frame.is_some() && injector.is_none() && !inject_spec.is_empty() {
        match Injector::from_spec(inject_spec, inject_delay_ms, app.first_frame.unwrap()) {
            Ok(scheduled) => *injector = Some(scheduled),
            Err(detail) => {
                eprintln!("m0-launcher: {detail}");
                app.request_quit(1);
            }
        }
    }
    if let Some(injector) = injector.as_mut() {
        app.key_queue.extend(injector.poll(Instant::now()));
    }

    for action in app.take_keys() {
        let text = keys::slint_text(action);
        app.window
            .dispatch_event(slint::platform::WindowEvent::KeyPressed { text });
    }

    match ui_state::take(&app.ui_hub) {
        Some(UiAction::Dismiss) => app.request_quit(0),
        Some(UiAction::Activate(index)) => activate(app, index),
        None => {}
    }

    app.reaper.poll();
    if app.closed {
        app.request_quit(0);
    }
    sync_focus_badge(app);
    render_if_due(app);
}

fn activate(app: &mut App, index: i32) {
    let Some(row) = app.rows.get(index.max(0) as usize) else {
        return;
    };
    match spawn::plan_for(row) {
        Ok(plan) => match spawn::spawn_plan(&plan) {
            SpawnOutcome::Spawned { program, child } => {
                println!("SPAWN_OK program={} pid={}", program, child.id());
                app.reaper.track(child);
                app.request_quit(0);
            }
            SpawnOutcome::SpawnError { detail } => {
                println!("SPAWN_FAIL {detail}");
                app.request_quit(1);
            }
        },
        Err(err) => {
            println!("SPAWN_PLAN_REJECTED {err}");
            app.request_quit(1);
        }
    }
}

/// Push the wl_keyboard focus state into the badge property when it moved;
/// the property change dirties the window so the next render picks it up.
fn sync_focus_badge(app: &App) {
    if let Some(ui) = app.ui.upgrade() {
        if ui.get_keyboard_focus() != app.keyboard_focus {
            ui.set_keyboard_focus(app.keyboard_focus);
        }
    }
}

/// Render + commit one frame if slint needs one and the buffer is free.
fn render_if_due(app: &mut App) {
    if app.size.0 == 0 || app.size.1 == 0 {
        return;
    }
    let (w, h) = app.size;
    // wl_shm stride is bytes, slint's pixel_stride is pixels.
    let stride_bytes = w as usize * 4;
    let frame_bytes = (w * h * 4) as usize;
    // Two slots share the pool; the release flow needs the alternation.
    if let Err(err) = app.pool.resize(frame_bytes * 2) {
        eprintln!("m0-launcher: pool resize failed ({err})");
        app.request_quit(1);
        return;
    }
    if app.slots.is_empty() {
        for slot in 0..2 {
            let free = Arc::new(AtomicBool::new(true));
            let buffer = app.pool.create_buffer(
                (slot * frame_bytes) as i32,
                w as i32,
                h as i32,
                stride_bytes as i32,
                wl_shm::Format::Xrgb8888,
                free.clone(),
                &app.qh,
            );
            app.slots.push(crate::wayland::BufferSlot { buffer, free });
        }
    }
    // A free slot that is not the one still attached: committing it releases
    // the old one and keeps the alternation going.
    let slot = (0..app.slots.len())
        .find(|i| *i != app.attached && app.slots[*i].free.load(Ordering::SeqCst));
    let slot = match slot {
        Some(slot) => slot,
        None => return,
    };
    app.slots[slot].free.store(false, Ordering::SeqCst);
    let mmap = app.pool.mmap();
    let pixels = pixels::as_xrgb_slice(mmap);
    let base = slot * (w * h) as usize;
    let drew = app.window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels[base..base + (w * h) as usize], w as usize);
    });
    if drew {
        let buffer = app.slots[slot].buffer.clone();
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.damage_buffer(0, 0, w as i32, h as i32);
        app.surface.commit();
        if let Err(err) = app.conn.flush() {
            eprintln!("m0-launcher: flush after commit failed ({err})");
            app.request_quit(1);
            return;
        }
        app.attached = slot;
        if app.first_frame.is_none() {
            app.first_frame = Some(Instant::now());
        }
    } else {
        // Nothing was drawn: the buffer never reached the compositor, so it
        // is still ours.
        app.slots[slot].free.store(true, Ordering::SeqCst);
    }
}

fn build_ui(rows: &[AppRow], hub: &crate::ui_state::SharedUiHub) -> Result<LauncherPopup, String> {
    let ui = LauncherPopup::new().map_err(|e| format!("slint: {e}"))?;
    let items: Vec<LauncherItem> = rows
        .iter()
        .map(|row| LauncherItem {
            name: row.name.clone().into(),
            comment: row.comment.clone().into(),
            desktop_id: row.desktop_id.clone().into(),
            exec_preview: row.exec.clone().into(),
        })
        .collect();
    ui.set_items(slint::ModelRc::new(slint::VecModel::from(items)));
    ui.set_selected_index(0);

    let hub_activate = hub.clone();
    ui.on_activate(move |index| ui_state::post(&hub_activate, UiAction::Activate(index)));
    let hub_dismiss = hub.clone();
    ui.on_dismiss(move || ui_state::post(&hub_dismiss, UiAction::Dismiss));
    Ok(ui)
}
