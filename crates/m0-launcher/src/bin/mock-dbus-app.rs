//! mock-dbus-app — T3.6 harness mock (ADR 0008).
//!
//! A minimal `org.freedesktop.Application` service on the session bus:
//! the launcher's activation path is proven against it under
//! `dbus-run-session`. Every received call appends one evidence line to
//! the `--calls` file; `--hang` records the call and then never replies,
//! proving the caller's 5 s timeout and single-call rule.
//!
//! Evidence format (value-free, matching the never-log-token rule):
//!   Activate startup-id=absent
//!   Activate startup-id=len:20
//!   ActivateAction name=new av=0 startup-id=len:20
//!   Open uris=0 startup-id=absent        (never expected in M1)
//!
//! The `#[interface]` struct is bus-binding glue at the seam the repo's
//! no-OOP rule stops caring about (ADR 0008 #7 records the exemption):
//! it holds no domain state, only the recording knobs.

use std::collections::HashMap;

use zbus::zvariant::OwnedValue;

struct MockApp {
    calls_path: String,
    hang: bool,
}

fn startup_id_evidence(platform_data: &HashMap<String, OwnedValue>) -> String {
    // Length only, never the value (ADR 0007 #5 rule). zvariant's Display
    // Debug-prints strings (adding quotes), so the variant is matched
    // instead; a non-string is a contract violation and gets named.
    match platform_data.get("desktop-startup-id").map(|v| &**v) {
        Some(zbus::zvariant::Value::Str(value)) => format!("startup-id=len:{}", value.len()),
        Some(_) => "startup-id=non-string".to_string(),
        None => "startup-id=absent".to_string(),
    }
}

impl MockApp {
    fn record(&self, line: &str) {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.calls_path)
            .expect("open --calls file");
        writeln!(file, "{line}").expect("record call");
    }

    /// `--hang`: the call was received (evidence line written), then the
    /// service never replies — sleep forever on the dispatch thread.
    fn maybe_hang(&self) {
        if self.hang {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            }
        }
    }
}

#[zbus::interface(interface = "org.freedesktop.Application")]
impl MockApp {
    async fn activate(&self, platform_data: HashMap<String, OwnedValue>) {
        self.record(&format!("Activate {}", startup_id_evidence(&platform_data)));
        self.maybe_hang();
    }

    async fn activate_action(
        &self,
        name: &str,
        av: Vec<OwnedValue>,
        platform_data: HashMap<String, OwnedValue>,
    ) {
        self.record(&format!(
            "ActivateAction name={name} av={} {}",
            av.len(),
            startup_id_evidence(&platform_data)
        ));
        self.maybe_hang();
    }

    /// Implemented for spec completeness; M1 never calls it (ADR 0008 #3).
    /// Any evidence line is a bug in the launcher, not the mock.
    async fn open(&self, uris: Vec<String>, platform_data: HashMap<String, OwnedValue>) {
        self.record(&format!(
            "Open uris={} {}",
            uris.len(),
            startup_id_evidence(&platform_data)
        ));
        self.maybe_hang();
    }
}

fn main() {
    let mut bus_name = String::from("org.m0.MockApp");
    let mut calls_path = String::new();
    let mut hang = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bus-name" => bus_name = args.next().expect("--bus-name needs a value"),
            "--calls" => calls_path = args.next().expect("--calls needs a value"),
            "--hang" => hang = true,
            other => {
                eprintln!("mock-dbus-app: unknown argument {other:?}");
                std::process::exit(2);
            }
        }
    }
    assert!(!calls_path.is_empty(), "--calls <path> is required");

    let connection = zbus::blocking::Connection::session()
        .expect("connect to the session bus (run under dbus-run-session)");
    connection
        .object_server()
        .at("/", MockApp { calls_path, hang })
        .expect("export / org.freedesktop.Application");
    connection
        .request_name(bus_name.as_str())
        .expect("request the bus name");
    println!("MOCK_READY bus={bus_name} hang={hang}");
    // Serve until the harness kills the process.
    loop {
        std::thread::park();
    }
}
