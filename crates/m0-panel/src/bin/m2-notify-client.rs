//! T4.5 harness client: a scripted `org.freedesktop.Notifications`
//! caller (like m2-sni-item for the tray). One process = one bus
//! connection = one stable sender, so ownership rules (replace/close
//! of *own* notifications) are exercised for real; a second process
//! plays the foreign sender.
//!
//! Script lines (`|`-separated so summaries never need quoting):
//!   send|<replaces_id>|<expire_ms>|<summary>|<body>|<actions>|<entry>
//!       actions: `key:label;key:label` or `-`; entry: hint or `-`
//!   close|<id>
//!   sleep|<ms>
//!   echo|<marker>
//!   wait-signal|<substr>   (polls captured signals, 10 s bound)
//!
//! stdout (line-buffered, harness greps):
//!   CLIENT_READY / CLIENT_SENT id=<n> / CLIENT_CLOSE_OK id=<n> /
//!   CLIENT_ECHO <text> / CLIENT_WAIT_OK <substr> |
//!   CLIENT_WAIT_TIMEOUT <substr> / CLIENT_SIGNAL <name> id=.. [key=..]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zbus::blocking::Connection;
use zbus::zvariant::Value;

// D1 route A: zbus latches its tokio backend per process (feature
// unification), and every thread touching zbus must sit in a runtime
// context. This helper shares the panel's dedicated runtime thread.
#[path = "../dbus_rt.rs"]
mod dbus_rt;

/// Mirrors notifyd.rs (kept in sync by the harness assertions).
const NOTIFY_NAME: &str = "org.freedesktop.Notifications";
const NOTIFY_PATH: &str = "/org/freedesktop/Notifications";

fn main() {
    let _rt = dbus_rt::enter();
    let path = std::env::args().nth(1).unwrap_or_default();
    if path.is_empty() {
        eprintln!("usage: m2-notify-client <script-file>");
        std::process::exit(2);
    }
    let script = std::fs::read_to_string(&path).expect("read script");
    let conn = Connection::session().expect("session bus");
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    spawn_monitor(&conn, seen.clone(), "NotificationClosed");
    spawn_monitor(&conn, seen.clone(), "ActionInvoked");
    println!("CLIENT_READY");
    let proxy = zbus::blocking::Proxy::new(&conn, NOTIFY_NAME, NOTIFY_PATH, NOTIFY_NAME)
        .expect("notifications proxy");
    for line in script.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split('|');
        match parts.next() {
            Some("send") => {
                let replaces: u32 = parts.next().unwrap_or("0").parse().unwrap_or(0);
                let expire: i32 = parts.next().unwrap_or("-1").parse().unwrap_or(-1);
                let summary = parts.next().unwrap_or("s").to_string();
                let body = parts.next().unwrap_or("b").to_string();
                let actions = parse_actions(parts.next().unwrap_or("-"));
                let entry = parts.next().unwrap_or("-");
                let entry = (entry != "-").then(|| entry.to_string());
                let mut hints: HashMap<String, Value> = HashMap::new();
                if let Some(e) = &entry {
                    hints.insert("desktop-entry".to_string(), Value::new(e.clone()));
                }
                let msg = proxy
                    .call_method(
                        "Notify",
                        &(
                            "m2-notify-client",
                            replaces,
                            "",
                            summary,
                            body,
                            actions,
                            hints,
                            expire,
                        ),
                    )
                    .expect("Notify call");
                let id: u32 = msg.body().deserialize().expect("id reply");
                println!("CLIENT_SENT id={id}");
            }
            Some("close") => {
                let id: u32 = parts.next().unwrap_or("0").parse().unwrap_or(0);
                proxy
                    .call_method("CloseNotification", &(id,))
                    .expect("Close call");
                println!("CLIENT_CLOSE_OK id={id}");
            }
            Some("sleep") => {
                let ms: u64 = parts.next().unwrap_or("0").parse().unwrap_or(0);
                std::thread::sleep(Duration::from_millis(ms));
            }
            Some("echo") => {
                println!("CLIENT_ECHO {}", parts.next().unwrap_or(""));
            }
            Some("wait-signal") => {
                let substr = parts.next().unwrap_or("");
                let deadline = Instant::now() + Duration::from_secs(10);
                loop {
                    let found = seen.lock().unwrap().iter().any(|l| l.contains(substr));
                    if found {
                        println!("CLIENT_WAIT_OK {substr}");
                        break;
                    }
                    if Instant::now() > deadline {
                        println!("CLIENT_WAIT_TIMEOUT {substr}");
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            other => println!("CLIENT_ECHO UNKNOWN_CMD {other:?}"),
        }
    }
}

fn parse_actions(spec: &str) -> Vec<String> {
    if spec == "-" {
        return Vec::new();
    }
    let mut flat = Vec::new();
    for pair in spec.split(';') {
        let (k, l) = pair.split_once(':').unwrap_or((pair, pair));
        flat.push(k.to_string());
        flat.push(l.to_string());
    }
    flat
}

fn spawn_monitor(conn: &Connection, seen: Arc<Mutex<Vec<String>>>, signal: &'static str) {
    let proxy = zbus::blocking::Proxy::new(conn, NOTIFY_NAME, NOTIFY_PATH, NOTIFY_NAME)
        .expect("monitor proxy");
    let it = proxy.receive_signal(signal).expect("signal subscribe");
    std::thread::spawn(move || {
        let _rt = dbus_rt::enter();
        for msg in it {
            let Ok((id, extra)) = msg.body().deserialize::<(u32, u32)>() else {
                let Ok((id, key)) = msg.body().deserialize::<(u32, String)>() else {
                    continue;
                };
                let line = format!("CLIENT_SIGNAL ActionInvoked id={id} key={key}");
                println!("{line}");
                seen.lock().unwrap().push(line);
                continue;
            };
            let line = format!("CLIENT_SIGNAL NotificationClosed id={id} reason={extra}");
            println!("{line}");
            seen.lock().unwrap().push(line);
        }
    });
}
