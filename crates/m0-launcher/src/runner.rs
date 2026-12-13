//! The calloop event loop: wayland source + tick timer, one render path.
//!
//! Every wakeup comes from calloop — either wayland events (configures,
//! buffer releases, keyboard) or the 20 Hz tick that drains key and text
//! queues, applies UI actions (query re-rank, activation, IME-safe
//! dismissal), reaps children and renders the next frame under the
//! `buffer_free` gate.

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

use crate::activation::{self, TokenDecision};
use crate::dbus_activation::{self, Poll as DbusPoll, Start as DbusStart};
use crate::dbus_name;
use crate::ime;
use crate::index::AppRow;
use crate::inject::Injector;
use crate::keys;
use crate::mode::SurfaceMode;
use crate::pixels;
use crate::rank;
use crate::script::{self, Step};
use crate::singleton;
use crate::spawn::{self, SpawnOutcome};
use crate::ui_state::{self, UiAction};
use crate::view;
use crate::wayland::App;

/// Popup size, logical px.
pub const POPUP_W: u32 = 580;
pub const POPUP_H: u32 = 490;
/// Tick rate of the housekeeping timer.
const TICK: Duration = Duration::from_millis(50);
/// How long the final reap may block before giving up.
const REAP_TIMEOUT: Duration = Duration::from_secs(3);

/// Options collected from the CLI.
pub struct RunOptions {
    pub rows: Vec<AppRow>,
    pub mode: SurfaceMode,
    pub inject_spec: String,
    pub inject_text: String,
    pub inject_delay_ms: u64,
    /// Singleton owner role taken over in `main` (§5.3): the listening
    /// socket for forwarded toggles; None disables the singleton.
    pub singleton: Option<singleton::Owner>,
    /// §6.1 configurable close-on-focus-loss; default off (conservative).
    pub close_on_focus_loss: bool,
    /// Startup config (T5.1): loaded once in `main`, carried in the
    /// session (`App::session.config`) for this and later milestones.
    pub config: config_core::Config,
}

/// Both injection seams (`--inject-keys`, `--inject-text`) share one delay
/// and start once the first frame is committed; schedules are built lazily
/// at that point, exactly like the T2.3 probe did for keys.
struct Injection {
    keys: Option<Injector>,
    text: Option<script::Scheduler>,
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
        options.mode,
        POPUP_W,
        POPUP_H,
        window.clone(),
        ui_hub.clone(),
        options.rows.clone(),
    )?;

    // Enter before any typing must activate the first row, so the
    // filtered view starts as the identity mapping (the empty query).
    app.session.filtered = view::filter_indices(&options.rows, "", &app.session.freq);
    // T5.1: the startup config rides on the session (theme/history
    // flags for later milestones; nothing gates on it yet). `options`
    // stays borrowed by the tick loop, so clone the small document.
    app.session.config = options.config.clone();
    app.icons = glass_ui::icons::IconCache::new(&options.config.appearance.icon_theme);

    // The component stays alive for the whole run (also reachable through
    // App for property syncs).
    let ui = view::build_ui(
        &options.rows,
        &ui_hub,
        &options.config.appearance,
        &mut app.icons,
    )?;
    app.ui = ui.as_weak();
    app.window
        .set_size(slint::WindowSize::Physical(slint::PhysicalSize::new(
            POPUP_W, POPUP_H,
        )));
    ui.show().map_err(|e| e.to_string())?;
    // MinimalSoftwareWindow starts inactive with no focused item; activate it
    // and focus `query-input` immediately so typing searches right away.
    app.window
        .dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
    ui.invoke_focus_search();
    println!("SURFACE_MODE={}", options.mode.name());

    // Fail fast on bad --inject-keys / --inject-text specs and log both
    // plans for the harness; the real schedule starts inside tick() at the
    // first frame.
    let mut injection = Injection {
        keys: None,
        text: None,
    };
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
    if !options.inject_text.is_empty() {
        let steps = script::parse_script(&options.inject_text)
            .map_err(|e| format!("--inject-text: {e}"))?;
        println!(
            "INJECT_TEXT_PLAN steps={} sleep={:.2}s delay_ms={}",
            steps.len(),
            script::total_sleep(&steps),
            options.inject_delay_ms
        );
    }

    // Take the singleton owner role before the loop starts listening for
    // forwarded toggles (§5.3). A duplicate fd feeds the calloop source.
    if let Some(owner) = &options.singleton {
        let listener = owner
            .listener
            .try_clone()
            .map_err(|e| format!("singleton socket clone: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("singleton socket nonblocking: {e}"))?;
        app.singleton_owner = Some(singleton::Owner {
            listener,
            path: owner.path.clone(),
            recovered: owner.recovered,
        });
    }

    // Bus name wrapper (T3.4, ADR 0007 #1–#2): the socket stays the
    // channel; the name is a discovery layer that must never block
    // startup — every failure degrades to socket-only with one line.
    let dbus_registration = dbus_name::register();
    println!("{}", dbus_registration.log_line());
    app.dbus_name = Some(dbus_registration);

    let mut event_loop: EventLoop<App> =
        EventLoop::try_new().map_err(|e| format!("calloop: {e}"))?;
    install_sources(
        &event_loop.handle(),
        &conn,
        event_queue,
        app.singleton_owner
            .as_ref()
            .map(|o| o.listener.try_clone())
            .transpose()
            .map_err(|e| format!("singleton fd: {e}"))?,
    )?;

    // T5.5 apply loop (ADR 0011): same watch module as the panel; the
    // 50 ms tick below polls it.
    let mut watch = crate::reload::watch_startup();
    let mut quit: Option<i32> = None;
    while quit.is_none() {
        event_loop
            .dispatch(Some(Duration::from_millis(250)), &mut app)
            .map_err(|e| format!("event loop: {e}"))?;
        tick(&mut app, &options, &mut injection, &mut watch);
        quit = app.quit;
    }
    // Unmap the overlay surface immediately so keyboard focus returns to the
    // newly launched app (e.g. Firefox) in <1ms without any visual freeze.
    glass_ui::blur::BlurManager::clear(&mut app.surface_blur);
    crate::backdrop::destroy_backdrop(&mut app.backdrop);
    app.surface.attach(None, 0, 0);
    app.surface.commit();
    let _ = app.conn.flush();
    // Owner cleanup (§5.3): release the singleton key on clean exit; a
    // crashed owner is detected by the next invocation's connect probe.
    if let Some(owner) = &app.singleton_owner {
        let _ = std::fs::remove_file(&owner.path);
    }
    // The bus daemon reclaims the name when the connection drops; the
    // explicit release is the polite, best-effort path (ADR 0007 #2).
    if let Some(registration) = &app.dbus_name {
        dbus_name::release(registration);
    }
    // Only block on child exit during scripted acceptance harnesses (--inject-*);
    // interactive GUI launches (Firefox, Chrome, etc.) stay alive and must NEVER
    // stall launcher exit for 3 seconds.
    let scripted = !options.inject_spec.is_empty() || !options.inject_text.is_empty();
    let reaped = if scripted {
        app.reaper.drain(REAP_TIMEOUT)
    } else {
        app.reaper.poll();
        true
    };
    println!("{}", app.reaper.summary_line());
    println!("REAPED_ALL={}", reaped);
    Ok(quit.unwrap_or(0))
}

fn install_sources(
    handle: &LoopHandle<'_, App>,
    conn: &Connection,
    event_queue: wayland_client::EventQueue<App>,
    singleton_listener: Option<std::os::unix::net::UnixListener>,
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

    // Forwarded toggles from second invocations arrive here (§5.3): the
    // listen socket is readable exactly when a request waits.
    if let Some(listener) = singleton_listener {
        let source =
            calloop::generic::Generic::new(listener, calloop::Interest::READ, calloop::Mode::Level);
        handle
            .insert_source(source, |_, _, app: &mut App| {
                singleton::on_readable(app);
                Ok(calloop::PostAction::Continue)
            })
            .map_err(|e| format!("singleton source: {e}"))?;
    }
    Ok(())
}

/// One housekeeping pass: state sync, slint input dispatch, UI actions,
/// reaping, focus badge sync, injection, and (under the buffer gate) render.
fn tick(
    app: &mut App,
    options: &RunOptions,
    injection: &mut Injection,
    watch: &mut Option<crate::reload::ConfigWatch>,
) {
    app.apply_pending();
    slint::platform::update_timers_and_animations();
    // T5.5 apply loop (ADR 0011): coalesced config poll; a successful
    // reload replaces the session config (see reload.rs for what the
    // launcher honestly applies).
    if let Some(w) = watch.as_mut() {
        if crate::reload::poll_reload(w, &mut app.session.config) {
            if let Some(ui) = app.ui.upgrade() {
                view::apply_glass_theme(&ui, &app.session.config.appearance);
            }
        }
    }

    // Build the injection schedules once the popup actually mapped; input
    // then flows through the exact path real wl_keyboard keys take.
    if app.first_frame.is_some() {
        if injection.keys.is_none() && !options.inject_spec.is_empty() {
            match Injector::from_spec(
                &options.inject_spec,
                options.inject_delay_ms,
                app.first_frame.unwrap(),
            ) {
                Ok(scheduled) => injection.keys = Some(scheduled),
                Err(detail) => {
                    eprintln!("m0-launcher: {detail}");
                    app.request_quit(1);
                }
            }
        }
        if injection.text.is_none() && !options.inject_text.is_empty() {
            match script::parse_script(&options.inject_text) {
                Ok(steps) => {
                    injection.text = Some(script::Scheduler::from_steps(
                        &steps,
                        options.inject_delay_ms,
                        app.first_frame.unwrap(),
                    ))
                }
                Err(detail) => {
                    eprintln!("m0-launcher: {detail}");
                    app.request_quit(1);
                }
            }
        }
    }
    if let Some(injector) = injection.keys.as_mut() {
        app.key_queue.extend(injector.poll(Instant::now()));
    }
    if let Some(scheduler) = injection.text.as_mut() {
        for step in scheduler.poll(Instant::now()) {
            dispatch_script_step(app, step);
        }
    }

    if app.focus_dirty {
        app.focus_dirty = false;
        app.window
            .dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(
                app.keyboard_focus,
            ));
        if app.keyboard_focus {
            if let Some(ui) = app.ui.upgrade() {
                ui.invoke_focus_search();
            }
        }
    }

    let pending_keys = app.take_keys();
    let pending_text = app.take_text();
    if !pending_keys.is_empty() || !pending_text.is_empty() {
        app.window
            .dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        if let Some(ui) = app.ui.upgrade() {
            ui.invoke_focus_search();
        }
    }
    for action in pending_keys {
        dispatch_key_text(app, keys::slint_text(action));
    }
    for chunk in pending_text {
        for ch in chunk.chars() {
            dispatch_key_text(app, slint::SharedString::from(ch));
        }
    }
    for ev in app.take_pointer_events() {
        app.window.dispatch_event(ev);
    }
    sync_ime(app);

    for action in ui_state::drain(&app.ui_hub) {
        match action {
            UiAction::Dismiss => match app.session.ime.on_dismiss() {
                ime::DismissOutcome::CommitPreedit => sync_ime(app),
                ime::DismissOutcome::ClosePopup => app.request_quit(0),
            },
            UiAction::Activate(index) => match app.session.ime.on_submit() {
                ime::SubmitOutcome::CommitPreedit => sync_ime(app),
                ime::SubmitOutcome::LaunchSelection => activate(app, index),
            },
            UiAction::ActivateAction { row, action } => activate_action(app, row, action),
            UiAction::QueryChanged(query) => apply_query(app, &query),
        }
    }

    // Focus loss (§6.1): only an actual true->false transition counts
    // (headless seats never focus, and that must not auto-commit scripted
    // preedits). A composition commits and survives the transition; a
    // clean loss closes only with --close-on-focus-loss.
    match ime::focus_loss(
        app.had_keyboard_focus,
        app.keyboard_focus,
        app.session.ime.is_composing(),
        options.close_on_focus_loss,
    ) {
        ime::FocusLossOutcome::Commit => {
            app.session.ime.commit_preedit();
            sync_ime(app);
        }
        ime::FocusLossOutcome::Close => {
            println!("FOCUS_LOSS_CLOSE");
            app.request_quit(0);
        }
        ime::FocusLossOutcome::None => {}
    }
    app.had_keyboard_focus = app.keyboard_focus;

    // A token request past its deadline launches tokenless rather than
    // hanging the launch on activation (§5.2: no token still launches).
    if let Some(plan) = app.activation.poll_expired() {
        println!("TOKEN_ABSENT reason=token-deadline");
        complete_deferred_launch(app, plan);
    }
    // The compositor granted the requested token: unpark and launch with
    // it (the vault consumes the token exactly once).
    if let Some(token) = app.activation.take_granted() {
        if let Some(plan) = app.activation.on_done(token) {
            complete_deferred_launch(app, plan);
        }
    }

    // Application-side D-Bus activation (T3.6, ADR 0008 #6): the one
    // parked call, polled to OK / visible failure / timeout.
    if let Some(verdict) = app.dbus_activation.as_mut().map(dbus_activation::Job::poll) {
        let bus = app
            .dbus_activation
            .as_ref()
            .map(|job| job.bus_name().to_string())
            .unwrap_or_default();
        match verdict {
            DbusPoll::Pending => {}
            DbusPoll::TimedOut => {
                println!("DBUS_ACTIVATE_FAILED bus={bus} reason=timeout");
                app.request_quit(1);
            }
            DbusPoll::Finished(Ok(())) => {
                println!("DBUS_ACTIVATE_OK bus={bus}");
                app.request_quit(0);
            }
            DbusPoll::Finished(Err(reason)) => {
                println!("DBUS_ACTIVATE_FAILED bus={bus} reason={}", reason.token());
                app.request_quit(1);
            }
        }
    }

    app.reaper.poll();
    if app.closed {
        app.request_quit(0);
    }
    sync_focus_badge(app);
    render_if_due(app);
}

/// One `--inject-text` step: keys and characters go through the slint key
/// input path (the same `KeyPressed` dispatch real keys use), the IME seam
/// steps toggle the composing guard.
fn dispatch_script_step(app: &mut App, step: Step) {
    match step {
        Step::Key(action) => dispatch_key_text(app, keys::slint_text(action)),
        Step::Text(text) => {
            for ch in text.chars() {
                dispatch_key_text(app, slint::SharedString::from(ch));
            }
        }
        Step::Preedit => {
            app.session.ime.begin_preedit();
            sync_ime(app);
        }
        Step::Commit => {
            app.session.ime.commit_preedit();
            sync_ime(app);
        }
        Step::Sleep(_) => {}
    }
}

fn dispatch_key_text(app: &App, text: slint::SharedString) {
    app.window
        .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
    app.window
        .dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
}

/// Re-rank on query change and push the filtered model to the UI.
fn apply_query(app: &mut App, query: &str) {
    app.session.filtered = view::filter_indices(&app.rows, query, &app.session.freq);
    if let Some(ui) = app.ui.upgrade() {
        view::apply_query(&ui, &app.rows, &app.session.filtered, &mut app.icons);
    }
}

/// Activate the (filtered) row: record the launch frequency (in-memory
/// only, ADR 0005), then spawn through launch-core like T2.3 did.
fn activate(app: &mut App, index: i32) {
    let Some(row_index) = app
        .session
        .filtered
        .get(index.max(0) as usize)
        .copied()
        .filter(|i| *i < app.rows.len())
    else {
        return;
    };
    let row = &app.rows[row_index];
    rank::record_launch(&mut app.session.freq, &row.desktop_id);
    println!(
        "FREQ_RECORDED {}={}",
        row.desktop_id,
        rank::launches(&app.session.freq, &row.desktop_id)
    );
    begin_launch(app, spawn::plan_for(row, None));
}

/// Activate one [Desktop Action] of the selected row. Actions do not bump
/// the app's launch frequency (that ranks app selection, not sub-commands).
fn activate_action(app: &mut App, row_index: i32, action_index: i32) {
    // Enter during an open composition commits it first, like `activate`.
    if app.session.ime.is_composing() {
        app.session.ime.commit_preedit();
        sync_ime(app);
        return;
    }
    let Some(row_index) = app
        .session
        .filtered
        .get(row_index.max(0) as usize)
        .copied()
        .filter(|i| *i < app.rows.len())
    else {
        return;
    };
    let row = &app.rows[row_index];
    let Some(action) = row.actions.get(action_index.max(0) as usize) else {
        return;
    };
    begin_launch(app, spawn::plan_for_action(row, action, None));
}

/// Resolve the token path for a planned launch (§5.2): request a fresh
/// xdg-activation token bound to the triggering input serial and park the
/// launch for the round trip; otherwise fall back to a forwarded token
/// from the one-shot vault or start tokenless with a diagnosable reason.
fn begin_launch(
    app: &mut App,
    plan: Result<launch_core::LaunchPlan, launch_core::LaunchPlanError>,
) {
    let plan = match plan {
        Ok(plan) => plan,
        Err(err) => {
            println!("SPAWN_PLAN_REJECTED {err}");
            app.request_quit(1);
            return;
        }
    };
    match activation::decide(
        app.activation.manager.is_some(),
        app.activation.request_in_flight(),
        app.last_input_serial,
    ) {
        TokenDecision::RequestFresh { serial } => {
            // Disjoint-field borrows: clone the two protocol handles the
            // request needs, then mutate the activation state.
            let surface = app.surface.clone();
            let seat = app.seat.clone();
            app.activation
                .begin_request(serial, plan, &surface, seat.as_ref(), &app.qh);
            let _ = app.conn.flush();
            println!("TOKEN_REQUESTED serial={serial}");
        }
        TokenDecision::Omit { reason } => {
            let token = app.activation.vault.take();
            if token.is_some() {
                println!("TOKEN_INJECTED source=forwarded");
            } else {
                println!("TOKEN_ABSENT reason={reason}");
            }
            spawn_now(app, plan, token);
        }
    }
}

/// The token round trip finished (done event or deadline): consume the
/// vault token — fresh first, forwarded as fallback, at most once — and
/// spawn the parked plan.
pub(crate) fn complete_deferred_launch(app: &mut App, plan: launch_core::LaunchPlan) {
    let token = app.activation.vault.take();
    if token.is_some() {
        println!("TOKEN_INJECTED source=fresh");
    } else {
        println!("TOKEN_ABSENT reason=vault-empty");
    }
    spawn_now(app, plan, token);
}

/// Spawn one planned launch with its (optional) one-shot token injected
/// into exactly this child's environment, then close the popup. A D-Bus
/// plan (ADR 0008) never spawns: the token becomes platform_data and the
/// one bus call is parked and polled to its verdict.
fn spawn_now(app: &mut App, mut plan: launch_core::LaunchPlan, token: Option<String>) {
    if let Some(dbus) = plan.dbus.as_mut() {
        // Late token resolution (fresh grant or forwarded vault token):
        // the launch-core plan already recorded a plan-time token, if any.
        if let Some(token) = &token {
            dbus.platform_data.get_or_insert_with(|| token.clone());
        }
        match dbus_activation::start(dbus) {
            DbusStart::Started(job) => {
                println!("{}", job.request_log_line());
                app.dbus_activation = Some(job);
            }
            // Feature-off is a visible failure: no silent Exec fallback
            // (§6.1, ADR 0008 #5).
            DbusStart::SkippedFeatureDisabled => {
                println!(
                    "DBUS_ACTIVATE_SKIPPED bus={} reason=feature-disabled",
                    dbus.bus_name
                );
                app.request_quit(1);
            }
        }
        return;
    }
    if let Some(token) = token {
        // launch-core maps the token into the child env (and nothing
        // else inherits it: spawn builds a fresh Command env overlay).
        plan.activation_env = Some((token, launch_core::TokenKind::XdgActivationToken.env_var()));
    }
    match spawn::spawn_plan(&plan) {
        SpawnOutcome::Spawned { program, child } => {
            println!("SPAWN_OK program={} pid={}", program, child.id());
            app.reaper.track(child);
            app.request_quit(0);
        }
        SpawnOutcome::SpawnError { detail } => {
            println!("SPAWN_FAIL {detail}");
            app.request_quit(1);
        }
    }
}

/// Push the composing state into the query field's visual property when it
/// moved; the property change dirties the window for the next render.
fn sync_ime(app: &App) {
    if let Some(ui) = app.ui.upgrade() {
        if ui.get_ime_composing() != app.session.ime.is_composing() {
            ui.set_ime_composing(app.session.ime.is_composing());
        }
        if ui.get_ime_preedit().as_str() != app.ime_preedit_display {
            ui.set_ime_preedit(app.ime_preedit_display.clone().into());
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
    let s = app.scale.clamp(1, 4);
    let bw = w * s;
    let bh = h * s;
    // wl_shm stride is bytes, slint's pixel_stride is pixels.
    let stride_bytes = bw as usize * 4;
    let frame_bytes = (bw * bh * 4) as usize;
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
                bw as i32,
                bh as i32,
                stride_bytes as i32,
                wl_shm::Format::Argb8888,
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
    let pixels = pixels::as_argb_slice(mmap);
    let base = slot * (bw * bh) as usize;
    let frame_slice = &mut pixels[base..base + (bw * bh) as usize];
    let drew = app.window.draw_if_needed(|renderer| {
        frame_slice.fill(pixels::ArgbPixel::TRANSPARENT);
        renderer.render(frame_slice, bw as usize);
    });
    if drew {
        if app.session.config.appearance.blur {
            app.blur.apply(
                app.compositor.wl_compositor(),
                &app.surface,
                w as i32,
                h as i32,
                &mut app.surface_blur,
                &app.qh,
            );
        } else {
            glass_ui::blur::BlurManager::clear(&mut app.surface_blur);
        }
        let buffer = app.slots[slot].buffer.clone();
        app.surface.set_buffer_scale(s as i32);
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.damage_buffer(0, 0, bw as i32, bh as i32);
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
