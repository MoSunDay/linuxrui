//! m2-cursor: virtual pointer for the T4.4 harness. Headless sway
//! seats report no pointer capability (WLR_LIBINPUT_NO_DEVICES=1) and
//! wlroots rejects wl_pointer binds without it, so the menu acceptance
//! flow injects input through zwlr_virtual_pointer_v1 instead: while
//! this client lives, the seat has a pointer and the panel binds
//! wl_pointer through the ordinary capability event.
//!
//! Usage: m2-cursor hold [--extent W H]   (default 1280x800)
//! Prints CURSOR_READY after the virtual pointer exists, then reads
//! one command per line from stdin:
//!   move X Y | press | release | click | quit
//! Every command is flushed immediately; the process exits on quit or
//! EOF (the seat loses the pointer again, which the panel tolerates).

use std::io::{BufRead, Write};

use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::wl_pointer::ButtonState;
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

/// BTN_LEFT from linux/input-event-codes.h; the wire uses raw codes.
const BTN_LEFT: u32 = 0x110;

struct CursorState {
    pointer: Option<ZwlrVirtualPointerV1>,
    extent: (u32, u32),
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

// The virtual pointer protocol sends no events to the client; these
// impls exist to satisfy the bind bounds.
impl Dispatch<ZwlrVirtualPointerManagerV1, ()> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwlrVirtualPointerManagerV1,
        _event: <ZwlrVirtualPointerManagerV1 as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrVirtualPointerV1, ()> for CursorState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwlrVirtualPointerV1,
        _event: <ZwlrVirtualPointerV1 as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

fn main() {
    let mut extent = (1280u32, 800u32);
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next().as_deref()) {
        (Some("hold"), Some("--extent")) => {
            let w = std::env::args().nth(4).and_then(|v| v.parse().ok());
            let h = std::env::args().nth(5).and_then(|v| v.parse().ok());
            if let (Some(w), Some(h)) = (w, h) {
                extent = (w, h);
            }
        }
        (Some("hold"), None) => {}
        _ => {
            eprintln!("usage: m2-cursor hold [--extent W H]");
            std::process::exit(64);
        }
    }

    let conn = match Connection::connect_to_env() {
        Ok(conn) => conn,
        Err(e) => {
            eprintln!("m2-cursor: wayland connect failed: {e}");
            std::process::exit(2);
        }
    };
    let (globals, mut event_queue) =
        match wayland_client::globals::registry_queue_init::<CursorState>(&conn) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("m2-cursor: globals failed: {e}");
                std::process::exit(2);
            }
        };
    let qh = event_queue.handle();

    let (name, version) = match globals.contents().with_list(|list| {
        list.iter()
            .filter(|g| g.interface == ZwlrVirtualPointerManagerV1::interface().name)
            .map(|g| (g.name, g.version))
            .next()
    }) {
        Some(v) => v,
        None => {
            eprintln!("m2-cursor: no zwlr_virtual_pointer_manager_v1 global");
            std::process::exit(2);
        }
    };

    let mut state = CursorState {
        pointer: None,
        extent,
    };
    let manager: ZwlrVirtualPointerManagerV1 =
        globals.registry().bind(name, version.min(2), &qh, ());
    let pointer = manager.create_virtual_pointer(None, &qh, ());
    let _ = event_queue.roundtrip(&mut state);
    state.pointer = Some(pointer);
    let _ = conn.flush();

    println!("CURSOR_READY");
    let _ = std::io::stdout().flush();

    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Some(pointer) = state.pointer.clone() else {
            break;
        };
        let mut parts = line.split_whitespace();
        let time = 0u32;
        match parts.next() {
            Some("move") => {
                if let (Some(x), Some(y)) = (parts.next(), parts.next()) {
                    if let (Ok(x), Ok(y)) = (x.parse::<u32>(), y.parse::<u32>()) {
                        pointer.motion_absolute(time, x, y, state.extent.0, state.extent.1);
                        pointer.frame();
                    }
                }
            }
            Some("press") => {
                pointer.button(time, BTN_LEFT, ButtonState::Pressed);
                pointer.frame();
            }
            Some("release") => {
                pointer.button(time, BTN_LEFT, ButtonState::Released);
                pointer.frame();
            }
            Some("click") => {
                pointer.button(time, BTN_LEFT, ButtonState::Pressed);
                pointer.frame();
                pointer.button(time, BTN_LEFT, ButtonState::Released);
                pointer.frame();
            }
            Some("quit") => break,
            _ => {}
        }
        let _ = conn.flush();
    }
}
