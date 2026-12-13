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

use std::collections::HashMap;
use std::io::Write;

use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

// D1 route A: zbus latches its tokio backend per process (feature
// unification), and every thread touching zbus must sit in a runtime
// context. This helper shares the panel's dedicated runtime thread.
#[path = "../dbus_rt.rs"]
mod dbus_rt;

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

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        true
    }
}

/// The mock's DBusMenu face (T4.4): a static 3-row menu whose
/// activation events land in the --calls file.
struct MenuServer {
    calls: Option<String>,
}

/// Wire shape of one DBusMenu layout node: `(ia{sv}av)` — id, props,
/// children-as-variants — built the same way the panel's parser
/// unwraps it (see dbusmenu.rs tests).
fn layout_item(
    id: i32,
    props: Vec<(&str, zbus::zvariant::Value<'static>)>,
    children: Vec<zbus::zvariant::Value<'static>>,
) -> zbus::zvariant::Value<'static> {
    use zbus::zvariant::{Array, Dict, Signature, StructureBuilder};
    let mut dict = Dict::new(
        &Signature::try_from("s").expect("s signature"),
        &Signature::try_from("v").expect("v signature"),
    );
    for (k, v) in props {
        dict.append(Value::new(k.to_string()), Value::new(v))
            .expect("dict append");
    }
    let child_array = Value::Array({
        let mut a = Array::new(&Signature::try_from("v").expect("v signature"));
        for c in children {
            a.append(Value::new(c)).expect("array append");
        }
        a
    });
    let structure = StructureBuilder::new()
        .add_field(id)
        .append_field(Value::Dict(dict))
        .append_field(child_array)
        .build()
        .expect("structure build");
    Value::Structure(structure)
}

type LayoutReply = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));

#[zbus::interface(interface = "com.canonical.dbusmenu")]
impl MenuServer {
    /// GetLayout(parentId, recursionDepth, propertyNames) ->
    /// (revision, layout) with the real spec `u(ia{sv}av)` shape: three
    /// rows, one of them disabled.
    fn get_layout(
        &self,
        _parent_id: i32,
        _recursion_depth: i32,
        _property_names: Vec<&str>,
    ) -> zbus::fdo::Result<LayoutReply> {
        let mut root_props = HashMap::new();
        root_props.insert(
            "children-display".to_string(),
            OwnedValue::try_from(Value::new("submenu")).expect("owned value"),
        );
        let children = vec![
            layout_item(10, vec![("label", Value::new("OPEN"))], vec![]),
            layout_item(20, vec![("label", Value::new("SETTINGS"))], vec![]),
            layout_item(
                30,
                vec![
                    ("label", Value::new("DISABLED ENTRY")),
                    ("enabled", Value::new(false)),
                ],
                vec![],
            ),
        ]
        .into_iter()
        .map(|v| OwnedValue::try_from(v).expect("owned child"))
        .collect();
        Ok((3, (0, root_props, children)))
    }

    fn event(&self, id: i32, event_id: &str, _data: OwnedValue, _timestamp: u32) {
        if let Some(path) = &self.calls {
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(f, "MENU_EVENT id={id} event={event_id}");
            }
        }
        println!("MOCK_MENU_EVENT id={id} event={event_id}");
    }

    fn about_to_show(&self, _id: i32) -> bool {
        true
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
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
    let _rt = dbus_rt::enter();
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
    if let Err(e) = conn.object_server().at(
        "/MenuBar",
        MenuServer {
            calls: args.calls.clone(),
        },
    ) {
        eprintln!("m2-sni-item: menu export failed: {e}");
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
