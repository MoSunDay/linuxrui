//! t55-pool-repro: T5.5 debugging client — reproduces the panel's
//! pool lifecycle (RawPool + two slots + resize-on-configure) against
//! any compositor, with no surface role, to isolate the
//! "invalid width, height or stride" protocol error the live geometry
//! change triggers on this host's libwayland 1.20.
//!
//! Usage: t55-pool-repro [grow|fresh|nodestroy]
//! Prints POOL_REPRO_OK / POOL_REPRO_ERR ... lines and exits.

use smithay_client_toolkit::shm::raw::RawPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle};

struct Repro {
    shm: Option<Shm>,
    compositor: Option<wl_compositor::WlCompositor>,
}

impl Dispatch<wl_compositor::WlCompositor, ()> for Repro {
    fn event(
        _: &mut Self,
        _: &wl_compositor::WlCompositor,
        _: wl_compositor::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for Repro {
    fn event(
        _: &mut Self,
        _: &wl_surface::WlSurface,
        _: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

smithay_client_toolkit::delegate_shm!(Repro);

impl Dispatch<wl_buffer::WlBuffer, ()> for Repro {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Repro {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl ShmHandler for Repro {
    fn shm_state(&mut self) -> &mut Shm {
        self.shm.as_mut().expect("shm bound")
    }
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "grow".into());
    let conn = Connection::connect_to_env().expect("WAYLAND_DISPLAY");
    let (globals, mut queue) = registry_queue_init::<Repro>(&conn).expect("registry");
    let qh = queue.handle();
    let comp = globals
        .bind(&qh, 1..=1, ())
        .expect("wl_compositor");
    let mut state = Repro { shm: Some(Shm::bind(&globals, &qh).expect("wl_shm")), compositor: Some(comp) };
    queue.roundtrip(&mut state).expect("roundtrip");

    let mut pool = RawPool::new(64 * 1024, state.shm.as_ref().unwrap()).expect("pool");
    // Phase 1: 1280x42, stride 5120 — exactly the panel at startup.
    pool.resize(1280 * 42 * 4 * 2).expect("resize 1");
    let mut bufs = Vec::new();
    for slot in 0..2 {
        bufs.push(pool.create_buffer(
            (slot * 1280 * 42 * 4) as i32,
            1280,
            42,
            5120,
            wl_shm::Format::Xrgb8888,
            (),
            &qh,
        ));
    }
    queue.roundtrip(&mut state).expect("roundtrip 1");
    eprintln!("POOL_REPRO phase1=ok (two 1280x42 buffers)");

    let surface = state.compositor.as_ref().unwrap().create_surface(&qh, ());
    if mode.starts_with("attach") {
        // Exactly the panel's startup frame: attach slot 0 and commit
        // (the compositor holds the buffer; slot 1 stays free).
        surface.attach(Some(&bufs[0]), 0, 0);
        surface.damage(0, 0, 1280, 42);
        surface.commit();
        queue.roundtrip(&mut state).expect("roundtrip attach");
        eprintln!("POOL_REPRO phase1b=ok (slot0 attached+committed)");
    }

    // Phase 2: the live geometry change — 1280x96.
    let frame = 1280 * 96 * 4;
    let mode_eff = mode.as_str();
    match mode_eff {
        // resize the pool FIRST, then destroy the old buffers, then
        // create the new ones (ordering probe for the pool bug).
        "attach-rf" => {
            pool.resize(frame * 2).expect("resize 2 (first)");
            for b in bufs.drain(..) {
                b.destroy();
            }
        }
        "nodestroy" | "attach-hold" => {}
        "attach-fresh" | "fresh" => {
            for b in bufs.drain(..) {
                b.destroy();
            }
            pool = RawPool::new(frame * 2, state.shm.as_ref().unwrap()).expect("fresh pool");
        }
        _ => {
            for b in bufs.drain(..) {
                b.destroy();
            }
            pool.resize(frame * 2).expect("resize 2");
        }
    }
    if !matches!(mode_eff, "attach-rf" | "attach-fresh" | "fresh") {
        pool.resize(frame * 2).expect("resize 2 (default)");
    }
    for slot in 0..2 {
        bufs.push(pool.create_buffer(
            (slot * frame) as i32,
            1280,
            96,
            5120,
            wl_shm::Format::Xrgb8888,
            (),
            &qh,
        ));
    }
    match queue.roundtrip(&mut state) {
        Ok(_) => eprintln!("POOL_REPRO_OK mode={mode}"),
        Err(e) => eprintln!("POOL_REPRO_ERR mode={mode} err={e}"),
    }
}
