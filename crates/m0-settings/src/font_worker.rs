//! Off-thread font catalog discovery (`fc-list`) and font-pair loading worker
//! for `m0-settings`, paired with a non-blocking wake pipe so `poll(2)` wakes
//! the Wayland event loop immediately without any polling timer.

use std::os::unix::io::RawFd;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use glass_ui::font_catalog::{self, FontCatalog};
use glass_ui::fonts;
use text_core::FontStack;

pub enum FontReply {
    Catalog(FontCatalog),
    Fonts {
        ui: String,
        cjk: String,
        stack: FontStack,
    },
}

enum FontReq {
    DiscoverCatalog {
        ui: String,
        cjk: String,
        mono: String,
    },
    LoadPair {
        ui: String,
        cjk: String,
    },
}

struct WakePipe {
    read_fd: RawFd,
    write_fd: RawFd,
}

impl WakePipe {
    fn open() -> Option<Self> {
        let mut fds = [-1 as libc::c_int; 2];
        let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if rc != 0 {
            return None;
        }
        Some(Self {
            read_fd: fds[0],
            write_fd: fds[1],
        })
    }

    fn wake(&self) {
        let b: u8 = 1;
        let _ = unsafe { libc::write(self.write_fd, (&b as *const u8).cast(), 1) };
    }

    fn drain(&self) {
        let mut buf = [0u8; 64];
        loop {
            let n = unsafe { libc::read(self.read_fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
        }
    }
}

impl Drop for WakePipe {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.read_fd);
            libc::close(self.write_fd);
        }
    }
}

pub struct FontWorker {
    tx: Sender<FontReq>,
    replies: Arc<Mutex<Vec<FontReply>>>,
    pipe: Option<Arc<WakePipe>>,
}

impl FontWorker {
    pub fn spawn(initial_ui: String, initial_cjk: String, initial_mono: String) -> Self {
        let (tx, rx) = mpsc::channel();
        let replies = Arc::new(Mutex::new(Vec::new()));
        let pipe = WakePipe::open().map(Arc::new);
        let worker_replies = Arc::clone(&replies);
        let worker_pipe = pipe.clone();
        std::thread::spawn(move || run_worker(rx, worker_replies, worker_pipe));
        let _ = tx.send(FontReq::DiscoverCatalog {
            ui: initial_ui,
            cjk: initial_cjk,
            mono: initial_mono,
        });
        Self { tx, replies, pipe }
    }

    pub fn wake_fd(&self) -> Option<RawFd> {
        self.pipe.as_ref().map(|p| p.read_fd)
    }

    pub fn drain_wake(&self) {
        if let Some(p) = self.pipe.as_ref() {
            p.drain();
        }
    }

    pub fn request_pair(&self, ui: String, cjk: String) {
        let _ = self.tx.send(FontReq::LoadPair { ui, cjk });
    }

    pub fn drain_replies(&self) -> Vec<FontReply> {
        let mut guard = self.replies.lock().unwrap();
        std::mem::take(&mut *guard)
    }
}

fn push_reply(
    replies: &Arc<Mutex<Vec<FontReply>>>,
    pipe: &Option<Arc<WakePipe>>,
    reply: FontReply,
) {
    replies.lock().unwrap().push(reply);
    if let Some(p) = pipe.as_ref() {
        p.wake();
    }
}

fn run_worker(
    rx: Receiver<FontReq>,
    replies: Arc<Mutex<Vec<FontReply>>>,
    pipe: Option<Arc<WakePipe>>,
) {
    while let Ok(first) = rx.recv() {
        let mut catalog_req = None;
        let mut pair_req = None;
        let mut apply = |req: FontReq| match req {
            FontReq::DiscoverCatalog { ui, cjk, mono } => catalog_req = Some((ui, cjk, mono)),
            FontReq::LoadPair { ui, cjk } => pair_req = Some((ui, cjk)),
        };
        apply(first);
        // Coalesce bursty font clicks/scrolls into the latest requested pair.
        while let Ok(more) = rx.try_recv() {
            apply(more);
        }
        if let Some((ui, cjk, mono)) = catalog_req {
            let cat = font_catalog::discover_catalog(&ui, &cjk, &mono);
            push_reply(&replies, &pipe, FontReply::Catalog(cat));
        }
        if let Some((ui, cjk)) = pair_req {
            let (stack, _) = fonts::load_fonts_for_pair(&ui, &cjk);
            push_reply(&replies, &pipe, FontReply::Fonts { ui, cjk, stack });
        }
    }
}

/// Spawn a detached external tool off the Wayland thread and reap its child
/// exit status so closing or launching never blocks or leaves zombie processes.
pub fn spawn_launch_detached(program: &'static str) {
    std::thread::spawn(move || {
        if program == "m0-sysmon" {
            let ok = std::process::Command::new("pkill")
                .args(["-USR1", "-x", "m0-panel"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                if let Ok(mut child) = std::process::Command::new("foot")
                    .args(["-T", "System Monitor", "top"])
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                {
                    let _ = child.wait();
                }
            }
            return;
        }
        if let Ok(mut child) = std::process::Command::new(program)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            let _ = child.wait();
        }
    });
}
