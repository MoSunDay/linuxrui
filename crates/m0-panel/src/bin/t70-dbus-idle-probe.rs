//! T7.0 spike probe (plan §9.2 / D1 route A): hold one live session-bus
//! connection for N seconds and report the context switches it cost.
//!
//! zbus latches its I/O backend per connection at build time: outside a
//! tokio runtime it picks `async-io` (poll + a timer-assisted reactor),
//! inside one it picks tokio (epoll). The M4 idle attribution charges
//! 4.0/s to two async-io reactor threads; this probe measures the same
//! connection with both backends so the route-A decision rests on a
//! number instead of an argument.
//!
//! Usage: t70-dbus-idle-probe <async-io|tokio|tokio-blocking> [secs]
//!   tokio-blocking = the production shape for D1 route A: a dedicated
//!   thread owns the runtime and the connections, other threads use the
//!   blocking API under `Handle::enter()`.
//! Metric: voluntary + nonvoluntary context switches of this process
//! over the window (the same proxy the 0024 idle attribution reports).

use std::time::Duration;

struct ProbeIface;

#[zbus::interface(interface = "org.m0.Probe")]
impl ProbeIface {
    fn ping(&self) -> String {
        "pong".to_string()
    }
}

const NAME: &str = "org.m0.Probe";
const PATH: &str = "/org/m0/Probe";

fn ctxt_switches() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .filter(|l| {
            l.starts_with("voluntary_ctxt_switches:")
                || l.starts_with("nonvoluntary_ctxt_switches:")
        })
        .filter_map(|l| {
            l.rsplit(':')
                .next()
                .and_then(|v| v.trim().parse::<u64>().ok())
        })
        .sum()
}

/// Sleep in 30 s windows and report each one: startup traffic must not
/// be averaged into the steady state the budget talks about.
fn idle_windows(secs: u64) {
    let mut prev = ctxt_switches();
    let mut left = secs;
    while left > 0 {
        let step = left.min(30);
        std::thread::sleep(Duration::from_secs(step));
        let now = ctxt_switches();
        println!(
            "PROBE_WINDOW secs={step} ctxt={} rate_hz={:.3}",
            now - prev,
            (now - prev) as f64 / step as f64
        );
        prev = now;
        left -= step;
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "tokio".to_string());
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(60);
    let before = ctxt_switches();
    let start = std::time::Instant::now();
    match mode.as_str() {
        "async-io" => run_async_io(secs),
        "tokio" => run_tokio(secs),
        "tokio-blocking" => run_tokio_blocking(secs),
        other => {
            eprintln!(
                "usage: t70-dbus-idle-probe <async-io|tokio|tokio-blocking> [secs] (got {other})"
            );
            std::process::exit(2);
        }
    }
    let elapsed = start.elapsed().as_secs_f64();
    let delta = ctxt_switches().saturating_sub(before);
    println!(
        "PROBE mode={mode} secs={elapsed:.1} ctxt_delta={delta} rate_hz={:.3}",
        delta as f64 / elapsed
    );
}

/// Backend as shipped today: blocking connection built outside any
/// runtime, so zbus picks `async-io`.
fn run_async_io(secs: u64) {
    let conn = zbus::blocking::Connection::session().expect("session bus");
    conn.object_server()
        .at(PATH, ProbeIface)
        .expect("export probe interface");
    conn.request_name(NAME).expect("own probe name");
    println!("PROBE_READY pid={}", std::process::id());
    idle_windows(secs);
}

/// Route A, production shape: one thread owns a current_thread runtime
/// and the three session-bus connections (the panel has one per worker:
/// notifyd, SNI, DBusMenu). The blocking API is then used from other
/// threads under `Handle::enter()`, which is what the panel's worker
/// threads would do.
fn run_tokio_blocking(secs: u64) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("m0-dbus-rt".to_string())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("build tokio runtime");
            let conns = rt.block_on(async {
                let mut v = Vec::new();
                for _ in 0..3 {
                    v.push(zbus::Connection::session().await.expect("session bus"));
                }
                v
            });
            let _ = tx.send((rt.handle().clone(), conns));
            rt.block_on(std::future::pending::<()>());
        })
        .expect("spawn runtime thread");
    let (handle, mut conns) = rx.recv().expect("runtime handoff");
    let _guard = handle.enter();
    let conn = zbus::blocking::Connection::from(conns.pop().expect("one connection"));
    conn.object_server()
        .at(PATH, ProbeIface)
        .expect("export probe interface");
    conn.request_name(NAME).expect("own probe name");
    drop(conns);
    println!("PROBE_READY pid={}", std::process::id());
    idle_windows(secs);
}

/// Route A, minimal shape: the whole lifetime inside one runtime.
fn run_tokio(secs: u64) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");
    rt.block_on(async {
        let conn = zbus::Connection::session().await.expect("session bus");
        conn.object_server()
            .at(PATH, ProbeIface)
            .await
            .expect("export probe interface");
        conn.request_name(NAME).await.expect("own probe name");
        println!("PROBE_READY pid={}", std::process::id());
        tokio::time::sleep(Duration::from_secs(secs)).await;
    });
}
