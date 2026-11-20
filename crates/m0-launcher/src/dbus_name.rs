//! Session-bus name wrapper around the socket singleton (T3.4, ADR 0007
//! #1–#3).
//!
//! The unix socket keyed by (runtime dir, Wayland display) stays the
//! singleton's forwarding channel (ADR 0006). The well-known name
//! `org.m0.Launcher` is a *deployment/discovery wrapper* the owner
//! additionally registers on the session bus when the `dbus` cargo
//! feature is compiled in. Every failure — feature off, no bus, connect
//! error, name already taken — degrades to socket-only with one
//! `DBUS_NAME_DEGRADED reason=<token>` line, mirroring the
//! `SINGLETON_DISABLED` philosophy: registration must never block
//! startup.
//!
//! The zbus dependency is optional and **off by default**: M1 release
//! builds keep their dependency closure (§9.2 budget review in ADR
//! 0007 #3); M2, which needs full zbus for SNI/notifications, re-runs
//! that review. The reason tokens below are log-stable — the harness
//! greps them.

/// The well-known bus name the singleton owner registers (ADR 0007 #1).
pub const WELL_KNOWN_NAME: &str = "org.m0.Launcher";

/// Why the name registration degraded to socket-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DegradeReason {
    /// The binary was built without the `dbus` feature (the M1 default).
    /// Constructed only by the feature-off path; dead by design with the
    /// feature on.
    #[cfg_attr(feature = "dbus", allow(dead_code))]
    FeatureDisabled,
    /// No `DBUS_SESSION_BUS_ADDRESS` in the environment. Constructed only
    /// by the feature-on path; dead by design with the feature off.
    #[cfg_attr(not(feature = "dbus"), allow(dead_code))]
    NoSessionBus,
    /// The bus address existed but connecting/hello/requesting failed.
    #[cfg_attr(not(feature = "dbus"), allow(dead_code))]
    ConnectFailed(String),
    /// Another peer owns the name (we never queue: `DoNotQueue`).
    #[cfg_attr(not(feature = "dbus"), allow(dead_code))]
    NameTaken,
}

impl DegradeReason {
    /// Stable log token for `DBUS_NAME_DEGRADED reason=...`.
    pub fn token(&self) -> &'static str {
        match self {
            DegradeReason::FeatureDisabled => "feature-disabled",
            DegradeReason::NoSessionBus => "no-session-bus",
            DegradeReason::ConnectFailed(_) => "connect-failed",
            DegradeReason::NameTaken => "name-taken",
        }
    }
}

/// Outcome of a registration attempt. `Owner` keeps the connection alive
/// for the whole run (dropping it would close the bus link); release on
/// clean exit via [`release`].
#[derive(Debug)]
pub enum Registration {
    #[cfg(feature = "dbus")]
    Owner {
        name: &'static str,
        conn: zbus::blocking::Connection,
    },
    Degraded {
        reason: DegradeReason,
    },
}

impl Registration {
    /// The logged name line: `DBUS_NAME_OK name=...` or
    /// `DBUS_NAME_DEGRADED reason=...`.
    pub fn log_line(&self) -> String {
        match self {
            #[cfg(feature = "dbus")]
            Registration::Owner { name, .. } => format!("DBUS_NAME_OK name={name}"),
            Registration::Degraded { reason } => {
                format!(
                    "DBUS_NAME_DEGRADED name={WELL_KNOWN_NAME} reason={}",
                    reason.token()
                )
            }
        }
    }
}

/// Attempt to register [`WELL_KNOWN_NAME`] on the session bus.
///
/// Never fails: every error path is a [`Registration::Degraded`].
pub fn register() -> Registration {
    register_with(std::env::var("DBUS_SESSION_BUS_ADDRESS").ok())
}

/// Decision core of [`register`], parameterized over the bus address so
/// the no-bus classification stays testable without a daemon.
pub fn register_with(bus_addr: Option<String>) -> Registration {
    #[cfg(feature = "dbus")]
    {
        let Some(_addr) = bus_addr else {
            return Registration::Degraded {
                reason: DegradeReason::NoSessionBus,
            };
        };
        let conn = match zbus::blocking::Connection::session() {
            Ok(conn) => conn,
            Err(err) => {
                return Registration::Degraded {
                    reason: DegradeReason::ConnectFailed(err.to_string()),
                };
            }
        };
        // DoNotQueue: a taken name is an immediate, diagnosable degrade —
        // a silent queue would leave the session without discovery while
        // the process lives.
        let flags = zbus::fdo::RequestNameFlags::DoNotQueue;
        match conn.request_name_with_flags(WELL_KNOWN_NAME, flags.into()) {
            Ok(zbus::fdo::RequestNameReply::PrimaryOwner)
            | Ok(zbus::fdo::RequestNameReply::AlreadyOwner) => Registration::Owner {
                name: WELL_KNOWN_NAME,
                conn,
            },
            Ok(_) => Registration::Degraded {
                reason: DegradeReason::NameTaken,
            },
            Err(zbus::Error::NameTaken) => Registration::Degraded {
                reason: DegradeReason::NameTaken,
            },
            Err(err) => Registration::Degraded {
                reason: DegradeReason::ConnectFailed(err.to_string()),
            },
        }
    }
    #[cfg(not(feature = "dbus"))]
    {
        let _ = bus_addr;
        Registration::Degraded {
            reason: DegradeReason::FeatureDisabled,
        }
    }
}

/// Best-effort name release on clean exit; failures are non-fatal and
/// only logged by the caller if they care (the daemon reclaims the name
/// when the connection drops regardless).
pub fn release(registration: &Registration) {
    #[cfg(feature = "dbus")]
    if let Registration::Owner { name, conn } = registration {
        let _ = conn.release_name(*name);
    }
    #[cfg(not(feature = "dbus"))]
    let _ = registration;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_well_known_name_is_the_adr_constant() {
        assert_eq!(WELL_KNOWN_NAME, "org.m0.Launcher");
    }

    #[test]
    fn degrade_reason_tokens_are_log_stable() {
        assert_eq!(DegradeReason::FeatureDisabled.token(), "feature-disabled");
        assert_eq!(DegradeReason::NoSessionBus.token(), "no-session-bus");
        assert_eq!(
            DegradeReason::ConnectFailed("x".into()).token(),
            "connect-failed"
        );
        assert_eq!(DegradeReason::NameTaken.token(), "name-taken");
    }

    #[test]
    fn degraded_registration_logs_the_reason() {
        let reg = Registration::Degraded {
            reason: DegradeReason::FeatureDisabled,
        };
        assert_eq!(
            reg.log_line(),
            "DBUS_NAME_DEGRADED name=org.m0.Launcher reason=feature-disabled"
        );
        release(&reg); // must be a silent no-op
    }

    #[cfg(not(feature = "dbus"))]
    #[test]
    fn without_the_feature_registration_degrades_regardless_of_bus() {
        assert_eq!(
            register_with(None).log_line(),
            "DBUS_NAME_DEGRADED name=org.m0.Launcher reason=feature-disabled"
        );
        assert_eq!(
            register_with(Some("unix:path=/nonexistent".into())).log_line(),
            "DBUS_NAME_DEGRADED name=org.m0.Launcher reason=feature-disabled"
        );
    }
}
