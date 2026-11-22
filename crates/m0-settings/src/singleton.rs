//! Session singleton via the ADR 0007 dbus-name pattern (T5.4).
//!
//! Unlike m0-launcher (socket channel + optional name), the settings
//! window has no forwarding semantics: at most one window may exist per
//! session, period. The owner claims `org.m0.Settings` with `DoNotQueue`
//! **before** mapping the window and keeps the connection for its
//! process lifetime; a second instance sees the name taken, logs
//! `SETTINGS_SINGLETON_EXIT` and exits 0 — the running window stays the
//! single source of truth.
//!
//! A missing/unreachable session bus never blocks startup: the instance
//! degrades to "singleton unenforced" with one
//! `SETTINGS_SINGLETON_DEGRADED reason=...` line (same philosophy as
//! m0-launcher's DBUS_NAME_DEGRADED). zbus is default-on here because
//! the singleton is core UX, matching m0-panel's dependency posture.

/// The well-known session-bus name (ADR 0007 naming scheme).
pub const WELL_KNOWN_NAME: &str = "org.m0.Settings";

/// Outcome of a name claim attempt.
#[derive(Debug)]
pub enum Claim {
    /// We own the name; keep `conn` alive for the process lifetime
    /// (dropping it releases the name).
    Owner(zbus::blocking::Connection),
    /// Another settings window runs; exit 0 immediately.
    AlreadyOwned,
    /// No enforceable singleton; run anyway.
    Degraded(DegradeReason),
}

/// Why the singleton could not be enforced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DegradeReason {
    NoSessionBus,
    ConnectFailed,
}

impl DegradeReason {
    /// Stable token for `SETTINGS_SINGLETON_DEGRADED reason=...`.
    pub fn token(&self) -> &'static str {
        match self {
            DegradeReason::NoSessionBus => "no-session-bus",
            DegradeReason::ConnectFailed => "connect-failed",
        }
    }
}

/// Stable log token for a claim outcome.
#[allow(dead_code)] // checked by unit tests
pub fn claim_token(claim: &Claim) -> &'static str {
    match claim {
        Claim::Owner(_) => "SETTINGS_SINGLETON_OWNER",
        Claim::AlreadyOwned => "SETTINGS_SINGLETON_EXIT",
        Claim::Degraded(_) => "SETTINGS_SINGLETON_DEGRADED",
    }
}

/// Claim [`WELL_KNOWN_NAME`] on the session bus. Never panics; every
/// failure is a diagnosable [`Claim::Degraded`].
pub fn claim() -> Claim {
    claim_with(std::env::var("DBUS_SESSION_BUS_ADDRESS").ok())
}

/// Decision core, parameterized over the bus address for tests.
pub fn claim_with(bus_addr: Option<String>) -> Claim {
    let Some(addr) = bus_addr else {
        return Claim::Degraded(DegradeReason::NoSessionBus);
    };
    // Build from the *given* address (not the ambient env) so the
    // classification is deterministic under test even when the host
    // session bus exists.
    let conn = match zbus::blocking::connection::Builder::address(addr.as_str())
        .map_err(|_| ())
        .and_then(|b| b.build().map_err(|_| ()))
    {
        Ok(conn) => conn,
        Err(_) => return Claim::Degraded(DegradeReason::ConnectFailed),
    };
    // DoNotQueue: a taken name is an immediate exit, never a queue that
    // would leave the session without a settings window.
    let flags = zbus::fdo::RequestNameFlags::DoNotQueue;
    match conn.request_name_with_flags(WELL_KNOWN_NAME, flags.into()) {
        Ok(zbus::fdo::RequestNameReply::PrimaryOwner)
        | Ok(zbus::fdo::RequestNameReply::AlreadyOwner) => Claim::Owner(conn),
        Ok(_) => Claim::AlreadyOwned,
        Err(zbus::Error::NameTaken) => Claim::AlreadyOwned,
        Err(_) => Claim::Degraded(DegradeReason::ConnectFailed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_well_known_name_is_the_adr_constant() {
        assert_eq!(WELL_KNOWN_NAME, "org.m0.Settings");
    }

    #[test]
    fn claim_tokens_are_log_stable() {
        assert_eq!(
            claim_token(&Claim::Degraded(DegradeReason::NoSessionBus)),
            "SETTINGS_SINGLETON_DEGRADED"
        );
        assert_eq!(claim_token(&Claim::AlreadyOwned), "SETTINGS_SINGLETON_EXIT");
    }

    #[test]
    fn no_bus_address_degrades_without_touching_the_system() {
        match claim_with(None) {
            Claim::Degraded(reason) => assert_eq!(reason, DegradeReason::NoSessionBus),
            other => panic!("expected degraded, got {other:?}"),
        }
    }

    #[test]
    fn an_unreachable_bus_address_degrades_to_connect_failed() {
        // A unix socket path that cannot exist: zbus fails the connect,
        // which must classify as connect-failed (never a panic).
        match claim_with(Some("unix:path=/nonexistent-m0-settings/bus".into())) {
            Claim::Degraded(reason) => assert_eq!(reason, DegradeReason::ConnectFailed),
            other => panic!("expected degraded, got {other:?}"),
        }
    }
}
