//! m2-sni-item: a mock StatusNotifierItem for the T4.3 harness (same
//! role m2-toplevel-client plays for the tasklist). Registers itself
//! with the org.kde.StatusNotifierWatcher, exports the SNI property
//! subset the panel reads (Id/Title/IconName/Menu), and stays on the
//! bus so the harness can assert add/remove by chip pixels and log
//! tokens.
//!
//! Usage: m2-sni-item [--id ID] [--title TEXT] [--icon NAME]
//!                    [--menu PATH] [--calls FILE] [--re-register]
//! Prints: MOCK_SNI_READY name=.. path=.. service=..
//! `--calls FILE` appends one line per registration attempt.
//! `--re-register` re-registers whenever a (new) watcher owns the name,
//! which proves the panel's watcher-takeover path (scenario 4).

use std::io::Write;

use zbus::blocking::Connection;
use zbus::zvariant::ObjectPath;

/// The mock item's D-Bus face: only what the panel probes.
struct MockItem {
    id: String,
    title: String,
    icon: String,
    menu: ObjectPath<'static>,
}

#[zbus::interface(interface = "org.kde.StatusNotifierItem")]
impl MockItem {
    #[zbus(property)]
    fn category(&self) -> &str {
        "SystemServices"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        &self.id
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        &self.title
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        &self.icon
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        self.menu.clone()
    }
}

struct Args {
    id: String,
    title: String,
    icon: String,
    menu: String,
    calls: Option<String>,
    re_register: bool,
}

fn parse_args() -> Args {
    let mut args = Args {
        id: "MOCK".to_string(),
        title: "Mock Tray".to_string(),
        icon: "icon-mock".to_string(),
        menu: "/MenuBar".to_string(),
        calls: None,
        re_register: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--id" => args.id = it.next().unwrap_or_default(),
            "--title" => args.title = it.next().unwrap_or_default(),
            "--icon" => args.icon = it.next().unwrap_or_default(),
            "--menu" => args.menu = it.next().unwrap_or_default(),
            "--calls" => args.calls = it.next(),
            "--re-register" => args.re_register = true,
            _ => {}
        }
    }
    args
}

/// Register with the current watcher (freedesktop dialect: the
/// "busname/path" pair, exercising the panel's dual-dialect parser).
fn register(conn: &Connection, service: &str, calls: &Option<String>) -> bool {
    let ok: bool = zbus::blocking::Proxy::new(
        conn,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .and_then(|watcher| watcher.call_method("RegisterStatusNotifierItem", &service))
    .is_ok();
    if let Some(path) = calls {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "REGISTER ok={ok} service={service}");
        }
    }
    ok
}

fn main() {
    let args = parse_args();
    let conn = match Connection::session() {
        Ok(conn) => conn,
        Err(e) => {
            eprintln!("m2-sni-item: no session bus: {e}");
            std::process::exit(2);
        }
    };
    let name = format!("org.m0.mock.sni.p{}", std::process::id());
    if let Err(e) = conn.object_server().at(
        "/StatusNotifierItem",
        MockItem {
            id: args.id.clone(),
            title: args.title.clone(),
            icon: args.icon.clone(),
            menu: ObjectPath::try_from(args.menu.clone())
                .unwrap_or_else(|_| ObjectPath::from_static_str_unchecked("/MenuBar")),
        },
    ) {
        eprintln!("m2-sni-item: export failed: {e}");
        std::process::exit(2);
    }
    if let Err(e) = conn.request_name(name.as_str()) {
        eprintln!("m2-sni-item: name request failed: {e}");
        std::process::exit(2);
    }
    let service = format!("{name}/StatusNotifierItem");
    register(&conn, &service, &args.calls);
    println!("MOCK_SNI_READY name={name} path=/StatusNotifierItem service={service}");
    if !args.re_register {
        // Serve properties until killed; item death is the T4.3
        // removal scenario.
        loop {
            std::thread::park();
        }
    }
    // Watcher churn: whenever a watcher (re)gains the name, register
    // again — the takeover panel must accept the re-registration.
    let dbus = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .expect("bus proxy");
    let it = dbus
        .receive_signal("NameOwnerChanged")
        .expect("NameOwnerChanged subscription");
    for msg in it {
        let Ok((n, _old, new)) = msg.body().deserialize::<(String, String, String)>() else {
            continue;
        };
        if n == "org.kde.StatusNotifierWatcher" && !new.is_empty() {
            register(&conn, &service, &args.calls);
            println!("MOCK_SNI_REREGISTERED");
        }
    }
}
