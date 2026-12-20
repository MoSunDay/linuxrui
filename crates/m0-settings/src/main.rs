//! m0-settings — the T5.4 settings application.
//!
//! An xdg-shell toplevel window, software-rendered through text-core
//! (no slint): localized rows (en / zh_CN) edit the frozen schema-v2
//! config, saving it atomically via config-core. One window per session,
//! enforced by the `org.m0.Settings` dbus name claimed before the window
//! maps (ADR 0007). Apply-to-panel is T5.5; here a save is a token line
//! only. Keys come from wl_keyboard or the `--inject-keys` test hook;
//! both feed the same pure reducer (`model.rs`).

use std::env;
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use text_core::FontStack;
use wayland_client::Connection;

mod apply;
mod font_worker;
mod input;
mod messages;
mod model;
#[cfg(test)]
mod model_tests;
mod paint;
mod save_once;
mod save_worker;
mod seat;
mod singleton;
mod view;
#[cfg(test)]
mod view_tests;
mod window;

use config_core::Config;
use model::Effect;
use save_worker::SaveWorker;
use window::App;

const HELP_TEXT: &str = "m0-settings - settings window for the M0 desktop prototype (T5.4)

Usage: m0-settings [--lang LANG] [--inject-keys SPEC] [--inject-delay-ms N]
       m0-settings --save-once [--config PATH] [--set KEY=VALUE]...

Maps an xdg-shell toplevel (480x420, app_id m0-settings) listing the
editable schema-v2 settings rows: theme, panel height (Left/Right ±4 px,
clamped 24..96), panel position (top/bottom), 12-hour clock, animations,
then Save and Quit rows. Enter/Space activates a row, Up/Down/Tab move
focus, Esc quits. The display language follows $M0_LANG / the OS locale
(en, zh_CN); CJK renders through the system Noto CJK font when present.
Saving is atomic (config-core) and logs SETTINGS_SAVE_OK only — config
content is never logged. The apply-to-panel loop is a later task.

--save-once           non-interactive mode: no Wayland, no dbus, no
                      window — apply the --set edits to the config and
                      exit 0 (SETTINGS_SAVE_OK) / nonzero (ERR or
                      REFUSED; a file this build cannot parse is never
                      clobbered)
--config PATH         config path override for --save-once
--set KEY=VALUE       canned edit, repeatable: theme=light|dark|auto,
                      hour12=0|1, height=N, position=top|bottom,
                      animations=0|1

Key d (or D) toggles a read-only protocol-diagnostics page
(SETTINGS_DIAG page=open rows=N), built from the live registry via
wayland-probe's pure classify functions.

Only one settings window may exist per session: the process claims
org.m0.Settings on the session bus before mapping; a second instance
logs SETTINGS_SINGLETON_EXIT and exits 0. Without a session bus the
singleton degrades (SETTINGS_SINGLETON_DEGRADED) and the window still
opens.

--lang LANG           override the display language (zh*/en*, same
                      parsing as $M0_LANG)
--inject-keys SPEC    test-only: comma-separated key names with bare
                      fractional sleeps, e.g. Down,Down,Enter,0.3,Escape
--inject-delay-ms N   delay before the first injected key (default 800)
";

/// Options collected from the CLI.
#[derive(Debug, Default, PartialEq, Eq)]
struct Cli {
    lang: Option<String>,
    inject_keys: String,
    inject_delay_ms: u64,
    /// `--save-once`: non-interactive single save (see save_once.rs).
    save_once: bool,
    /// `--sync-fonts`: non-interactive desktop font fan-out sync from config.
    sync_fonts: bool,
    /// `--config PATH` override (only meaningful with --save-once / --sync-fonts).
    config: Option<PathBuf>,
    /// Parsed `--set key=value` flags (validated at parse time).
    sets: Vec<save_once::SetEdit>,
}

fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli {
        lang: None,
        inject_keys: String::new(),
        inject_delay_ms: 800,
        save_once: false,
        sync_fonts: false,
        config: None,
        sets: Vec::new(),
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--help" | "-h" => return Err(String::new()),
            "--save-once" => cli.save_once = true,
            "--sync-fonts" => cli.sync_fonts = true,
            "--config" => {
                let value = it.next().ok_or("--config needs a value")?;
                cli.config = Some(PathBuf::from(value));
            }
            "--set" => {
                let value = it.next().ok_or("--set needs a value")?;
                cli.sets.push(save_once::parse_set(value)?);
            }
            "--lang" => {
                let value = it.next().ok_or("--lang needs a value")?;
                cli.lang = Some(value.to_string());
            }
            "--inject-keys" => {
                let value = it.next().ok_or("--inject-keys needs a value")?;
                // Validate immediately; a typo'd script wastes a harness cycle.
                input::parse_inject_spec(value)?;
                cli.inject_keys = value.to_string();
            }
            "--inject-delay-ms" => {
                let value = it.next().ok_or("--inject-delay-ms needs a value")?;
                cli.inject_delay_ms = value
                    .parse()
                    .map_err(|_| format!("bad --inject-delay-ms '{value}'"))?;
            }
            other => return Err(format!("unexpected argument '{other}'; try --help")),
        }
    }
    Ok(cli)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let cli = match parse_args(&args) {
        Ok(cli) => cli,
        Err(detail) if detail.is_empty() => {
            print!("{HELP_TEXT}");
            return ExitCode::SUCCESS;
        }
        Err(detail) => {
            eprintln!("m0-settings: {detail}");
            return ExitCode::FAILURE;
        }
    };

    // --save-once: no Wayland, no dbus, no window (T5.5 fault-matrix
    // entry point) — run before anything session-scoped happens.
    if cli.save_once {
        return ExitCode::from(save_once::run(cli.config.clone(), &cli.sets) as u8);
    }
    if cli.sync_fonts {
        let cfg = cli
            .config
            .clone()
            .or_else(config_core::io::default_path)
            .and_then(|p| config_core::io::load(&p).ok())
            .unwrap_or_default();
        let mode = glass_ui::font_sync::SyncMode::from_env();
        if mode != glass_ui::font_sync::SyncMode::Disabled {
            if let Some(cfg_home) = glass_ui::font_sync::resolve_config_home() {
                let rep = glass_ui::font_sync::sync_all_in(
                    &cfg.appearance,
                    &cfg_home,
                    mode == glass_ui::font_sync::SyncMode::Full,
                );
                println!(
                    "m0-settings: FONT_SYNC files={} daemons={} pt={} family={}",
                    rep.files_updated,
                    rep.daemons_notified,
                    cfg.appearance.font_size_pt,
                    cfg.appearance.font_family
                );
            }
        } else if let Some(cfg_home) = glass_ui::font_sync::resolve_config_home() {
            // Explicit CLI invocation still syncs files even outside m0-wayfire.
            let live = std::env::var("WAYLAND_DISPLAY")
                .ok()
                .is_some_and(|v| !v.is_empty());
            let rep = glass_ui::font_sync::sync_all_in(&cfg.appearance, &cfg_home, live);
            println!(
                "m0-settings: FONT_SYNC files={} daemons={} pt={} family={}",
                rep.files_updated,
                rep.daemons_notified,
                cfg.appearance.font_size_pt,
                cfg.appearance.font_family
            );
        }
        return ExitCode::SUCCESS;
    }

    // Singleton claim BEFORE the window maps (ADR 0007 pattern): a taken
    // name means another settings window is already serving the session.
    let _name_guard = match singleton::claim() {
        singleton::Claim::Owner(conn) => {
            eprintln!(
                "m0-settings: SETTINGS_SINGLETON_OWNER name={}",
                singleton::WELL_KNOWN_NAME
            );
            Some(conn)
        }
        singleton::Claim::AlreadyOwned => {
            eprintln!(
                "m0-settings: SETTINGS_SINGLETON_EXIT name={}",
                singleton::WELL_KNOWN_NAME
            );
            return ExitCode::SUCCESS;
        }
        singleton::Claim::Degraded(reason) => {
            eprintln!(
                "m0-settings: SETTINGS_SINGLETON_DEGRADED name={} reason={}",
                singleton::WELL_KNOWN_NAME,
                reason.token()
            );
            None
        }
    };

    let (base, save_path) = load_config();
    let lang = cli
        .lang
        .as_deref()
        .and_then(messages::lang_from_override)
        .unwrap_or_else(messages::detect_lang);
    let (fonts, font_paths) = glass_ui::fonts::load_fonts_for_pair(
        &base.appearance.font_family,
        &base.appearance.font_cjk_family,
    );
    eprintln!(
        "m0-settings: SETTINGS_START lang={} fonts={}",
        messages::lang_token(lang),
        font_paths.len()
    );
    // T5.5 reduced motion: one stable startup line; the flash gate in
    // the tick uses the same flag.
    eprintln!(
        "m0-settings: REDUCED_MOTION={}",
        if base.animation.enable_animations {
            "off"
        } else {
            "on"
        }
    );
    match run_window(&cli, lang, fonts, &base, save_path, _name_guard) {
        Ok(code) => ExitCode::from(code as u8),
        Err(detail) => {
            eprintln!("m0-settings: {detail}");
            ExitCode::FAILURE
        }
    }
}

/// Resolve the startup config (same tokens as m0-panel): `$M0_CONFIG`,
/// else the XDG location. Exactly one `CONFIG_*` line; any failure
/// degrades to defaults. The path is kept for Save (T5.5 keeps this
/// seam). Log lines never carry config content.
fn load_config() -> (Config, Option<PathBuf>) {
    let Some(path) = config_core::io::default_path() else {
        eprintln!("m0-settings: CONFIG_FALLBACK kind=missing");
        return (Config::default(), None);
    };
    if !path.is_file() {
        eprintln!("m0-settings: CONFIG_FALLBACK kind=missing");
        return (Config::default(), Some(path));
    }
    match config_core::io::load(&path) {
        Ok(cfg) => {
            eprintln!(
                "m0-settings: CONFIG_LOADED path={} theme={}",
                path.display(),
                model::theme_token(cfg.appearance.theme)
            );
            (cfg, Some(path))
        }
        Err(e) => {
            eprintln!("m0-settings: CONFIG_FALLBACK kind={}", e.fallback_kind());
            (Config::default(), Some(path))
        }
    }
}

/// Collect the diagnostics rows (T5.5) from the live registry: reuse
/// wayland-probe's pure classify pipeline (dedupe → family → report)
/// over a fresh snapshot of the globals on this connection.
fn diag_rows_for(
    globals: &wayland_client::globals::GlobalList,
    save_path: Option<&std::path::Path>,
    base: &Config,
    unsaved: bool,
) -> Vec<model::DiagRow> {
    let raw: Vec<wayland_probe::RawGlobal> = globals
        .contents()
        .clone_list()
        .into_iter()
        .map(|g| wayland_probe::RawGlobal {
            id: g.name,
            interface: g.interface,
            version: g.version,
        })
        .collect();
    let connection = wayland_probe::ConnectionInfo {
        status: wayland_probe::ConnectionStatus::Connected,
        wayland_display: std::env::var("WAYLAND_DISPLAY").ok(),
        xdg_runtime_dir: std::env::var("XDG_RUNTIME_DIR").ok(),
        error: None,
    };
    let report = wayland_probe::classify::build_report(connection, &raw);
    let protocols: Vec<(String, &'static str)> = report
        .required
        .iter()
        .chain(report.recommended.iter())
        .chain(report.optional.iter())
        .map(|e| (e.name.clone(), model::tier_token(e.status)))
        .collect();
    model::diag_rows(
        &report.compositor.family,
        &protocols,
        &save_path
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        base.schema_version,
        unsaved,
    )
}

/// Wait for Wayland socket readability without 50ms polling: blocks in kernel
/// `poll()` with `timeout_ms` (`-1` when completely idle, short timeout only
/// while saved-flash or scripted key injection is active).
fn wait_wayland_events(
    conn: &Connection,
    event_queue: &mut wayland_client::EventQueue<App>,
    app: &mut App,
    wake_fd: Option<std::os::unix::io::RawFd>,
    timeout_ms: i32,
) -> Result<(), String> {
    let _ = conn.flush();
    let Some(guard) = event_queue.prepare_read() else {
        event_queue
            .dispatch_pending(app)
            .map_err(|e| format!("dispatch failed ({e})"))?;
        return Ok(());
    };
    let mut pfds = [
        libc::pollfd {
            fd: guard.connection_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: wake_fd.unwrap_or(-1),
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    let nfds = if wake_fd.is_some() { 2 } else { 1 };
    let rc = unsafe { libc::poll(pfds.as_mut_ptr(), nfds, timeout_ms) };
    if rc > 0 && (pfds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0 {
        match guard.read() {
            Ok(_) => {}
            Err(wayland_client::backend::WaylandError::Io(e))
                if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(format!("wayland read failed ({e})")),
        }
    } else {
        drop(guard);
    }
    event_queue
        .dispatch_pending(app)
        .map_err(|e| format!("dispatch failed ({e})"))?;
    Ok(())
}

/// Connect, map the toplevel, run the dispatch loop; returns the exit code.
fn run_window(
    cli: &Cli,
    lang: messages::Lang,
    mut fonts: FontStack,
    base: &Config,
    save_path: Option<PathBuf>,
    name_guard: Option<zbus::blocking::Connection>,
) -> Result<i32, String> {
    // Declare `save_worker` first so `app` (Wayland toplevel) and `name_guard`
    // (D-Bus singleton) release immediately on return while `save_worker`
    // finishes flushing off-screen.
    let save_worker = SaveWorker::spawn(save_path.clone(), base.clone());
    let conn = Connection::connect_to_env()
        .map_err(|e| format!("could not connect to a Wayland compositor ({e})"))?;
    let (globals, mut event_queue) =
        registry_queue_init::<App>(&conn).map_err(|e| format!("registry: {e}"))?;
    let qh = event_queue.handle();
    let mut app = App::new(conn.clone(), &globals, &qh, view::WINDOW_W, view::WINDOW_H)?;

    if !cli.inject_keys.is_empty() {
        // Already validated in parse_args; log the plan for harness timing.
        let steps = input::parse_inject_spec(&cli.inject_keys).expect("validated");
        let keys = steps
            .iter()
            .filter(|s| matches!(s, input::InjectStep::Key(_)))
            .count();
        eprintln!(
            "m0-settings: INJECT_PLAN keys={keys} sleep={:.2}s delay_ms={}",
            input::total_sleep(&steps),
            cli.inject_delay_ms
        );
    }

    // Seed with fast built-in catalog so Frame 1 maps immediately, then
    // discover installed fonts & load font-pair switches off-thread.
    let catalog = glass_ui::font_catalog::default_catalog(
        &base.appearance.font_family,
        &base.appearance.font_cjk_family,
        &base.appearance.font_mono_family,
    );
    let mut model = model::from_config_with_catalog(base, catalog);
    let font_worker = font_worker::FontWorker::spawn(
        base.appearance.font_family.clone(),
        base.appearance.font_cjk_family.clone(),
        base.appearance.font_mono_family.clone(),
    );
    let mut requested_font_pair = (
        model.edits.font_family.clone(),
        model.edits.font_cjk_family.clone(),
    );
    let mut font_gen: u64 = 0;
    model.diag = diag_rows_for(&globals, save_path.as_deref(), base, model.dirty);
    let mut flash_from: Option<Instant> = None;
    let mut injector: Option<input::Injector> = None;
    let mut dragging_slider: Option<usize> = None;

    // Initial roundtrip so the compositor configure arrives before the first paint.
    event_queue
        .roundtrip(&mut app)
        .map_err(|e| format!("initial roundtrip failed ({e})"))?;

    let exit_code = loop {
        if let Some(code) = app.quit {
            break code;
        }
        if app.closed {
            break 0;
        }
        font_worker.drain_wake();
        for reply in font_worker.drain_replies() {
            match reply {
                font_worker::FontReply::Catalog(cat) => {
                    model.fonts = cat;
                    app.dirty = true;
                }
                font_worker::FontReply::Fonts { ui, cjk, stack } => {
                    if ui == model.edits.font_family && cjk == model.edits.font_cjk_family {
                        fonts = stack;
                        font_gen = font_gen.wrapping_add(1);
                        app.dirty = true;
                    }
                }
            }
        }
        if model.edits.font_family != requested_font_pair.0
            || model.edits.font_cjk_family != requested_font_pair.1
        {
            requested_font_pair = (
                model.edits.font_family.clone(),
                model.edits.font_cjk_family.clone(),
            );
            font_worker.request_pair(requested_font_pair.0.clone(), requested_font_pair.1.clone());
        }
        event_queue
            .dispatch_pending(&mut app)
            .map_err(|e| format!("dispatch failed ({e})"))?;
        app.apply_pending();

        if app.configured && app.dirty && app.buffer_free() {
            let first = app.draw(&model, lang, &fonts, font_gen, &qh)?;
            app.dirty = false;
            if first {
                eprintln!("m0-settings: SETTINGS_READY");
            }
        }

        // Injection starts after the first committed frame, through the
        // same key queue wl_keyboard fills.
        if let Some(origin) = app.first_frame {
            if injector.is_none() && !cli.inject_keys.is_empty() {
                injector = Some(input::Injector::from_spec(
                    &cli.inject_keys,
                    cli.inject_delay_ms,
                    origin,
                )?);
            }
        }
        if let Some(sched) = injector.as_mut() {
            let due = sched.poll(Instant::now());
            app.key_queue.extend(due);
        }

        for key in app.take_keys() {
            let (next, effects) = model::key_action(&model, key);
            if next != model || !effects.is_empty() {
                model = next;
                app.dirty = true;
                run_effects(effects, &save_worker, &model.edits, &mut app, &mut flash_from);
            }
        }
        for ev in app.take_pointer() {
            match ev {
                window::PointerInput::Move { x, y } => {
                    if let Some(drag_idx) = dragging_slider {
                        if let Some(&row) = model.rows.get(drag_idx) {
                            let ratio =
                                view::slider_ratio_for_x(app.size.0, model::is_font_row(row), x);
                            let (next, effects) = model::set_slider_ratio(&model, drag_idx, ratio);
                            if next.edits != model.edits {
                                model = next;
                                app.dirty = true;
                                run_effects(
                                    effects,
                                    &save_worker,
                                    &model.edits,
                                    &mut app,
                                    &mut flash_from,
                                );
                            }
                        }
                    }
                    let hit = view::hit_test(app.size.0, x, y, &model);
                    let next_hover = view::HoverState {
                        row: match hit {
                            Some(view::HitTarget::Row { index, .. }) => Some(index),
                            _ => None,
                        },
                        close: hit == Some(view::HitTarget::CloseButton),
                        diag: hit == Some(view::HitTarget::DiagButton),
                    };
                    if next_hover != app.hover {
                        app.hover = next_hover;
                        app.dirty = true;
                    }
                }
                window::PointerInput::Leave => {
                    dragging_slider = None;
                    if app.hover != view::HoverState::default() {
                        app.hover = view::HoverState::default();
                        app.dirty = true;
                    }
                }
                window::PointerInput::Release { button } => {
                    if button == 272 || button == 0 {
                        dragging_slider = None;
                    }
                }
                window::PointerInput::Press {
                    x,
                    y,
                    button,
                    serial,
                } => {
                    if button == 272 || button == 0 {
                        dragging_slider = None;
                        match view::hit_test(app.size.0, x, y, &model) {
                            Some(view::HitTarget::CloseButton) => {
                                let (next, effects) = model::key_action(&model, model::Key::Escape);
                                model = next;
                                run_effects(
                                    effects,
                                    &save_worker,
                                    &model.edits,
                                    &mut app,
                                    &mut flash_from,
                                );
                            }
                            Some(view::HitTarget::DiagButton) => {
                                let (next, effects) =
                                    model::key_action(&model, model::Key::DiagToggle);
                                model = next;
                                app.dirty = true;
                                run_effects(
                                    effects,
                                    &save_worker,
                                    &model.edits,
                                    &mut app,
                                    &mut flash_from,
                                );
                            }
                            Some(view::HitTarget::TitlebarDrag) => {
                                app.start_interactive_move(serial);
                            }
                            Some(view::HitTarget::Row {
                                index,
                                right_half,
                                slider_ratio,
                            }) => {
                                let (next, effects) = if let Some(ratio) = slider_ratio {
                                    dragging_slider = Some(index);
                                    model::set_slider_ratio(&model, index, ratio)
                                } else {
                                    model::click_row(&model, index, right_half)
                                };
                                model = next;
                                app.dirty = true;
                                run_effects(
                                    effects,
                                    &save_worker,
                                    &model.edits,
                                    &mut app,
                                    &mut flash_from,
                                );
                            }
                            None => {}
                        }
                    }
                }
                window::PointerInput::Scroll { x, y, dy } => {
                    if let Some(view::HitTarget::Row { index, .. }) =
                        view::hit_test(app.size.0, x, y, &model)
                    {
                        let prev_focus = model.focus;
                        model.focus = index;
                        let key = if dy < 0.0 {
                            model::Key::Right
                        } else {
                            model::Key::Left
                        };
                        let (next, effects) = model::key_action(&model, key);
                        if next != model || prev_focus != index || !effects.is_empty() {
                            model = next;
                            app.dirty = true;
                            run_effects(
                                effects,
                                &save_worker,
                                &model.edits,
                                &mut app,
                                &mut flash_from,
                            );
                        }
                    }
                }
            }
        }
        // T5.5 reduced-motion flash gate: time-based only when
        // animations are on; otherwise the next cycle clears it.
        if model.saved_flash
            && !view::flash_active(flash_from, Instant::now(), model.edits.animations)
        {
            model.saved_flash = false;
            flash_from = None;
            app.dirty = true;
        }
        if app.quit.is_some() || app.closed {
            continue;
        }
        if app.configured && app.dirty && app.buffer_free() {
            let first = app.draw(&model, lang, &fonts, font_gen, &qh)?;
            app.dirty = false;
            if first {
                eprintln!("m0-settings: SETTINGS_READY");
            }
        }
        let timeout_ms = if injector.is_some() {
            16
        } else if model.saved_flash {
            flash_from
                .map(|t| {
                    view::FLASH_MS
                        .saturating_sub(t.elapsed().as_millis() as u64)
                        .clamp(1, view::FLASH_MS) as i32
                })
                .unwrap_or(1)
        } else {
            -1
        };
        wait_wayland_events(
            &conn,
            &mut event_queue,
            &mut app,
            font_worker.wake_fd(),
            timeout_ms,
        )?;
    };
    drop(app);
    let _ = conn.flush();
    drop(name_guard);
    Ok(exit_code)
}

fn run_effects(
    effects: Vec<Effect>,
    save_worker: &SaveWorker,
    edits: &model::Edits,
    app: &mut App,
    flash_from: &mut Option<Instant>,
) {
    for effect in effects {
        match effect {
            Effect::Token(token) => eprintln!("m0-settings: {token}"),
            Effect::Save => {
                save_worker.enqueue(edits.clone());
                *flash_from = Some(Instant::now());
            }
            Effect::Launch(program) => font_worker::spawn_launch_detached(program),
            Effect::Quit => app.request_quit(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(v: &[&str]) -> Result<Cli, String> {
        let owned: Vec<String> = v.iter().map(|s| s.to_string()).collect();
        parse_args(&owned)
    }

    #[test]
    fn defaults_and_help() {
        let cli = arg(&[]).expect("empty args");
        assert_eq!(
            cli,
            Cli {
                lang: None,
                inject_keys: String::new(),
                inject_delay_ms: 800,
                save_once: false,
                sync_fonts: false,
                config: None,
                sets: Vec::new()
            }
        );
        assert_eq!(arg(&["--help"]), Err(String::new()));
        assert!(arg(&["--wat"]).is_err());
    }

    #[test]
    fn lang_and_delay_flags_parse() {
        let cli = arg(&["--lang", "zh-CN", "--inject-delay-ms", "400"]).expect("valid");
        assert_eq!(cli.lang.as_deref(), Some("zh-CN"));
        assert_eq!(cli.inject_delay_ms, 400);
        assert!(arg(&["--lang"]).is_err(), "missing value");
        assert!(arg(&["--inject-delay-ms", "fast"]).is_err(), "non-numeric");
    }

    #[test]
    fn inject_spec_validated_at_parse_time() {
        assert!(arg(&["--inject-keys", "Down,0.3,Escape"]).is_ok());
        assert!(arg(&["--inject-keys", "Sideways"]).is_err());
        assert!(arg(&["--inject-keys"]).is_err(), "missing value");
        assert!(arg(&["--inject-keys", "d,0.2,d"]).is_ok(), "diag key");
    }

    #[test]
    fn save_once_flags_parse_and_validate() {
        let cli = arg(&["--save-once", "--set", "theme=dark", "--set", "height=64"]).expect("ok");
        assert!(cli.save_once);
        assert_eq!(cli.sets.len(), 2);
        assert!(arg(&["--set", "bogus=1"]).is_err(), "unknown key");
        assert!(arg(&["--set", "theme=blue"]).is_err(), "bad value");
        assert!(arg(&["--set"]).is_err(), "missing value");
        assert!(arg(&["--config"]).is_err(), "missing path value");
        let with_path = arg(&["--save-once", "--config", "/tmp/x.toml"]).expect("ok");
        assert_eq!(with_path.config, Some(PathBuf::from("/tmp/x.toml")));
    }
}
