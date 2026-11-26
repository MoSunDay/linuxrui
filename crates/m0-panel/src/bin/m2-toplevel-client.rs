//! m2-toplevel-client: a deterministic xdg-shell toplevel for the T4.2
//! harness (same role mock-dbus-app plays for the launcher). Maps one
//! 1x1 window with a caller-chosen title and app_id so tasklist
//! assertions have stable chips to grep and pixel-audit.
//!
//! Usage: m2-toplevel-client [--title TEXT] [--app-id ID] [--hold-secs N]
//! Prints: TOPLEVEL_CLIENT_MAPPED title=.. app_id=.. then TOPLEVEL_CLIENT_EXIT.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay_client_toolkit::shm::raw::RawPool;
use smithay_client_toolkit::shm::Shm;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

struct Client {
    running: bool,
    mapped: bool,
    title: String,
    app_id: String,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<Shm>,
    pool: Option<RawPool>,
    surface: Option<wl_surface::WlSurface>,
    xdg_surface: Option<XdgSurface>,
    #[allow(dead_code, reason = "kept alive; requests beyond setup are unused")]
    toplevel: Option<XdgToplevel>,
    buffer: Option<wl_buffer::WlBuffer>,
}

impl Client {
    /// Surface + toplevel setup happens once the globals are bound.
    fn setup_surface(&mut self, qh: &QueueHandle<Self>, wm_base: &XdgWmBase) {
        if self.surface.is_some() {
            return;
        }
        let surface = self.compositor.as_ref().unwrap().create_surface(qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, qh, ());
        let toplevel = xdg_surface.get_toplevel(qh, ());
        toplevel.set_title(self.title.clone());
        toplevel.set_app_id(self.app_id.clone());
        surface.commit();
        self.surface = Some(surface);
        self.xdg_surface = Some(xdg_surface);
        self.toplevel = Some(toplevel);
    }

    /// First configure: ack, attach a 1x1 XRGB buffer, commit -> mapped.
    fn first_frame(&mut self, qh: &QueueHandle<Self>) {
        if self.mapped {
            return;
        }
        let shm = self.shm.as_ref().unwrap();
        let surface = self.surface.as_ref().unwrap();
        let mut pool = RawPool::new(4096, shm).expect("wl_shm pool");
        let free = Arc::new(AtomicBool::new(true));
        let buffer = pool.create_buffer(0, 1, 1, 4, wl_shm::Format::Xrgb8888, free, qh);
        pool.mmap()[..4].copy_from_slice(&[0x1d, 0x18, 0x16, 0xff]);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        self.pool = Some(pool);
        self.buffer = Some(buffer);
        self.mapped = true;
        println!(
            "TOPLEVEL_CLIENT_MAPPED title={} app_id={}",
            self.title, self.app_id
        );
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Client {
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

impl Dispatch<wl_buffer::WlBuffer, Arc<AtomicBool>> for Client {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        data: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            data.store(true, Ordering::SeqCst);
        }
    }
}

impl Dispatch<XdgWmBase, ()> for Client {
    fn event(
        state: &mut Self,
        base: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
            let _ = state; // setup already done at bind time
        }
    }
}

impl Dispatch<XdgSurface, ()> for Client {
    fn event(
        state: &mut Self,
        xdg: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            state.first_frame(qh);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for Client {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, xdg_toplevel::Event::Close) {
            state.running = false;
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for Client {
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

impl Dispatch<wl_shm::WlShm, ()> for Client {
    fn event(
        _: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for Client {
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

fn main() {
    let mut title = String::from("M2 TASKWIN");
    let mut app_id = String::from("org.m0.taskwin");
    let mut hold = Duration::from_secs(3600);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--title" => title = args.next().expect("--title needs a value"),
            "--app-id" => app_id = args.next().expect("--app-id needs a value"),
            "--hold-secs" => {
                hold = Duration::from_secs(
                    args.next()
                        .expect("--hold-secs needs a value")
                        .parse()
                        .expect("secs"),
                )
            }
            other => panic!("unknown arg {other}"),
        }
    }

    let conn = Connection::connect_to_env().expect("wayland compositor from $WAYLAND_DISPLAY");
    let (globals, mut queue) = registry_queue_init::<Client>(&conn).expect("registry roundtrip");
    let qh = queue.handle();

    let mut client = Client {
        running: true,
        mapped: false,
        title,
        app_id,
        compositor: None,
        shm: None,
        pool: None,
        surface: None,
        xdg_surface: None,
        toplevel: None,
        buffer: None,
    };
    client.compositor = Some(globals.bind(&qh, 1..=4, ()).expect("wl_compositor"));
    let wl_shm_global: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).expect("wl_shm");
    client.shm = Some(Shm::from(wl_shm_global));
    let wm_base: XdgWmBase = globals.bind(&qh, 1..=2, ()).expect("xdg_wm_base");
    client.setup_surface(&qh, &wm_base);

    let started = Instant::now();
    while client.running && started.elapsed() < hold {
        queue
            .blocking_dispatch(&mut client)
            .expect("event dispatch");
    }
    println!("TOPLEVEL_CLIENT_EXIT mapped={}", client.mapped);
}
