//! Application-side D-Bus activation (T3.6, ADR 0008).
//!
//! A `DBusActivatable=true` row is activated through
//! `org.freedesktop.Application` at object path `/`: `Activate(a{sv})` for
//! the main entry, `ActivateAction(s, av, a{sv})` for a `[Desktop Action]`
//! (§6.1). The bus client is one worker-thread call, never a retry: a
//! timeout or an unknown result must not risk a double launch. The runner
//! parks the job and polls it each tick (the `ActivationState` pattern),
//! so the UI thread never blocks on the bus.
//!
//! `platform_data` carries exactly one key, `desktop-startup-id` (string
//! variant), written only when the launch has a token; the value itself is
//! never logged, only its length (ADR 0007 #5 rule, extended by 0008 #4).
//!
//! The zbus dependency stays behind the `dbus` cargo feature, default off
//! (ADR 0007 #3 dependency-closure rule, kept by 0008 #5): a feature-off
//! binary meeting a `DBusActivatable` entry fails visibly
//! (`DBUS_ACTIVATE_SKIPPED reason=feature-disabled`) and never falls back
//! to Exec. The pure decision layer below always compiles and its log
//! tokens are stable — the harness greps them.

#[cfg(feature = "dbus")]
use std::sync::mpsc::Sender;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use launch_core::DbusActivation;

/// One call, then a verdict: the budget before `reason=timeout` (ADR 0008
/// #6). Short enough to keep the launch snappy, long enough for a cold
/// service start over the bus.
#[cfg_attr(not(feature = "dbus"), allow(dead_code))] // checked by unit tests
pub const METHOD_TIMEOUT: Duration = Duration::from_secs(5);
/// Object path and interface of the application service (ADR 0008 #3);
/// `Open` is deliberately not implemented in M1.
#[cfg_attr(not(feature = "dbus"), allow(dead_code))] // checked by unit tests
pub const APPLICATION_PATH: &str = "/";
#[cfg_attr(not(feature = "dbus"), allow(dead_code))] // checked by unit tests
pub const APPLICATION_INTERFACE: &str = "org.freedesktop.Application";

/// Why the one call failed; the tokens are log-stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailReason {
    /// No session bus in the environment (or it is unreachable).
    /// Constructed only by the feature-on worker; dead by design without.
    #[cfg_attr(not(feature = "dbus"), allow(dead_code))]
    NoSessionBus,
    /// The call itself errored (unknown name/method, marshal error, worker
    /// died silently). Unknown result: visible failure, never a retry.
    CallFailed,
}

impl FailReason {
    pub fn token(self) -> &'static str {
        match self {
            FailReason::NoSessionBus => "no-session-bus",
            FailReason::CallFailed => "call-failed",
        }
    }
}

/// What the worker thread reports back.
type WorkerOutcome = Result<(), FailReason>;

/// One parked activation, polled from the event-loop tick.
pub struct Job {
    bus_name: String,
    method: &'static str,
    action: Option<String>,
    startup_id_len: Option<usize>,
    rx: Receiver<WorkerOutcome>,
    deadline: Instant,
}

impl Job {
    /// `DBUS_ACTIVATE_REQUESTED ...` — method, optional action and the
    /// startup-id presence/length only (never the value).
    pub fn request_log_line(&self) -> String {
        let mut line = format!(
            "DBUS_ACTIVATE_REQUESTED bus={} method={}",
            self.bus_name, self.method
        );
        if let Some(action) = &self.action {
            line.push_str(&format!(" action={action}"));
        }
        match self.startup_id_len {
            Some(len) => line.push_str(&format!(" startup-id=len:{len}")),
            None => line.push_str(" startup-id=absent"),
        }
        line
    }

    pub fn bus_name(&self) -> &str {
        &self.bus_name
    }

    /// Non-blocking poll. `TimedOut` wins even if the worker is still
    /// mid-call: its late answer is dropped with the channel and no second
    /// call is ever issued (double-launch protection, ADR 0008 #6).
    pub fn poll(&mut self) -> Poll {
        match self.rx.try_recv() {
            Ok(outcome) => Poll::Finished(outcome),
            Err(TryRecvError::Empty) if Instant::now() >= self.deadline => Poll::TimedOut,
            Err(TryRecvError::Empty) => Poll::Pending,
            // Sender gone without a verdict: unknown result, fail visibly.
            Err(TryRecvError::Disconnected) => Poll::Finished(Err(FailReason::CallFailed)),
        }
    }
}

/// Tick-polled state of a parked job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Poll {
    Pending,
    TimedOut,
    Finished(Result<(), FailReason>),
}

/// `start()` verdict.
pub enum Start {
    /// Constructed only by the feature-on path; dead by design without.
    #[cfg_attr(not(feature = "dbus"), allow(dead_code))]
    Started(Job),
    /// The binary was built without the `dbus` feature (the M1 default).
    /// Constructed only by the feature-off path; dead by design with it.
    #[cfg_attr(feature = "dbus", allow(dead_code))]
    SkippedFeatureDisabled,
}

/// Start the one activation call. Pure decision under `#[cfg]`: with the
/// feature on it spawns the worker; without it the caller fails visibly.
pub fn start(spec: &DbusActivation) -> Start {
    let method = if spec.action.is_some() {
        "ActivateAction"
    } else {
        "Activate"
    };
    #[cfg(feature = "dbus")]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        spawn_worker(spec.clone(), tx);
        Start::Started(Job {
            bus_name: spec.bus_name.clone(),
            method,
            action: spec.action.clone(),
            startup_id_len: spec.platform_data.as_deref().map(str::len),
            rx,
            deadline: Instant::now() + METHOD_TIMEOUT,
        })
    }
    #[cfg(not(feature = "dbus"))]
    {
        let _ = method;
        Start::SkippedFeatureDisabled
    }
}

/// The single blocking bus call, off the UI thread. `tx` always receives
/// exactly one answer unless the thread dies (mapped to `call-failed` by
/// the disconnected channel).
#[cfg(feature = "dbus")]
fn spawn_worker(spec: DbusActivation, tx: Sender<WorkerOutcome>) {
    std::thread::spawn(move || {
        let _ = tx.send(call_application_service(&spec));
    });
}

#[cfg(feature = "dbus")]
fn call_application_service(spec: &DbusActivation) -> WorkerOutcome {
    use std::collections::HashMap;
    use zbus::zvariant::Value;

    let conn = match zbus::blocking::Connection::session() {
        Ok(conn) => conn,
        Err(_) => return Err(FailReason::NoSessionBus),
    };
    let proxy = match zbus::blocking::Proxy::new(
        &conn,
        spec.bus_name.as_str(),
        APPLICATION_PATH,
        APPLICATION_INTERFACE,
    ) {
        Ok(proxy) => proxy,
        Err(_) => return Err(FailReason::CallFailed),
    };
    // platform_data: exactly one optional key, a string variant (§6.1).
    let mut platform_data: HashMap<&str, Value<'_>> = HashMap::new();
    if let Some(startup_id) = &spec.platform_data {
        platform_data.insert("desktop-startup-id", Value::new(startup_id.as_str()));
    }
    let call = match &spec.action {
        None => proxy.call_method("Activate", &platform_data),
        Some(action) => {
            // av carries the launch's files; empty without them (§6.1).
            let av: Vec<Value<'_>> = spec
                .av
                .iter()
                .map(|file| Value::new(file.as_str()))
                .collect();
            proxy.call_method("ActivateAction", &(action.as_str(), av, platform_data))
        }
    };
    call.map(|_| ()).map_err(|_| FailReason::CallFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(action: Option<&str>, platform_data: Option<&str>) -> DbusActivation {
        DbusActivation {
            bus_name: "org.m0.MockApp".to_string(),
            action: action.map(str::to_string),
            av: Vec::new(),
            platform_data: platform_data.map(str::to_string),
        }
    }

    fn parked_job(
        rx: Receiver<WorkerOutcome>,
        startup_id_len: Option<usize>,
        deadline: Instant,
    ) -> Job {
        Job {
            bus_name: "org.m0.MockApp".to_string(),
            method: "ActivateAction",
            action: Some("new".to_string()),
            startup_id_len,
            rx,
            deadline,
        }
    }

    #[test]
    fn the_method_budget_is_five_seconds() {
        assert_eq!(METHOD_TIMEOUT, Duration::from_secs(5));
    }

    #[test]
    fn request_log_lines_never_carry_the_token_value() {
        let started = start(&spec(None, None));
        #[cfg(feature = "dbus")]
        {
            let Start::Started(job) = started else {
                panic!("the feature-on build must start a job");
            };
            assert_eq!(
                job.request_log_line(),
                "DBUS_ACTIVATE_REQUESTED bus=org.m0.MockApp method=Activate startup-id=absent"
            );
        }
        #[cfg(not(feature = "dbus"))]
        assert!(matches!(started, Start::SkippedFeatureDisabled));
        // The with-token line shape is pure formatting: checked under
        // both feature configurations via a directly parked job.
        let job = parked_job(
            std::sync::mpsc::channel().1,
            Some(20),
            Instant::now() + METHOD_TIMEOUT,
        );
        assert_eq!(
            job.request_log_line(),
            "DBUS_ACTIVATE_REQUESTED bus=org.m0.MockApp method=ActivateAction action=new startup-id=len:20"
        );
    }

    #[test]
    fn fail_reason_tokens_are_log_stable() {
        assert_eq!(FailReason::NoSessionBus.token(), "no-session-bus");
        assert_eq!(FailReason::CallFailed.token(), "call-failed");
    }

    #[test]
    fn a_pending_job_stays_pending_until_its_deadline() {
        let (_tx, rx) = std::sync::mpsc::channel::<WorkerOutcome>();
        let mut job = parked_job(rx, None, Instant::now() + METHOD_TIMEOUT);
        assert_eq!(job.poll(), Poll::Pending);
    }

    #[test]
    fn a_deadline_passing_without_an_answer_times_out() {
        let (_tx, rx) = std::sync::mpsc::channel::<WorkerOutcome>();
        let mut job = parked_job(rx, None, Instant::now());
        assert_eq!(job.poll(), Poll::TimedOut);
    }

    #[test]
    fn a_silent_worker_death_is_a_visible_call_failure() {
        let (tx, rx) = std::sync::mpsc::channel::<WorkerOutcome>();
        drop(tx);
        let mut job = parked_job(rx, None, Instant::now() + METHOD_TIMEOUT);
        assert_eq!(job.poll(), Poll::Finished(Err(FailReason::CallFailed)));
    }

    #[test]
    fn a_worker_answer_finishes_the_job() {
        let (tx, rx) = std::sync::mpsc::channel::<WorkerOutcome>();
        tx.send(Ok(())).unwrap();
        let mut job = parked_job(rx, None, Instant::now() + METHOD_TIMEOUT);
        assert_eq!(job.poll(), Poll::Finished(Ok(())));
    }
}
