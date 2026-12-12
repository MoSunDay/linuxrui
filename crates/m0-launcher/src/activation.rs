//! xdg-activation-v1 token acquisition for launched targets (T3.3).
//!
//! Contract (plan §5.2): a token is requested by the UI/Wayland adapter
//! right before a launch, bound to the seat serial of the input that
//! triggered it; the granted token is injected into exactly that target's
//! environment — never cached, reused, or leaked to other children. With
//! no protocol or no input serial (headless seats never focus) the launch
//! proceeds tokenless with a diagnosable TOKEN_ABSENT reason. A token
//! forwarded by a second singleton invocation (§5.3) lives in the same
//! one-shot vault and is consumed at most once.

use std::time::{Duration, Instant};

use launch_core::LaunchPlan;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{wl_seat, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::{
    Event as TokenEvent, XdgActivationTokenV1,
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::{
    Event as ActivationEvent, XdgActivationV1,
};

use crate::wayland::App;

/// How long a launch may wait for the compositor's `done` event before
/// giving up and starting the target tokenless.
pub const TOKEN_DEADLINE: Duration = Duration::from_millis(120);

/// Decision for the next launch, pure over the availability inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenDecision {
    /// Ask the compositor for a fresh token bound to this serial.
    RequestFresh { serial: u32 },
    /// Start now; `reason` feeds the TOKEN_ABSENT diagnostic line.
    Omit { reason: &'static str },
}

/// Whether the next launch should request a fresh activation token.
/// Manager unbound, a request already in flight, or no input serial all
/// mean "tokenless launch".
pub fn decide(manager_bound: bool, busy: bool, serial: Option<u32>) -> TokenDecision {
    match (manager_bound, busy, serial) {
        (false, _, _) => TokenDecision::Omit {
            reason: "no-xdg-activation",
        },
        (true, true, _) => TokenDecision::Omit {
            reason: "request-in-flight",
        },
        (true, false, None) => TokenDecision::Omit {
            reason: "no-input-serial",
        },
        (true, false, Some(serial)) => TokenDecision::RequestFresh { serial },
    }
}

/// One-shot token store: freshly granted and forwarded tokens are each
/// consumed by at most one launch, fresh first.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TokenVault {
    fresh: Option<String>,
    forwarded: Option<String>,
}

impl TokenVault {
    pub fn store_fresh(&mut self, token: String) {
        self.fresh = Some(token);
    }

    pub fn store_forwarded(&mut self, token: String) {
        self.forwarded = Some(token);
    }

    /// Consume one token (fresh first). Consumed means gone: a second
    /// launch gets nothing — the no-reuse/no-cache contract.
    pub fn take(&mut self) -> Option<String> {
        self.fresh.take().or_else(|| self.forwarded.take())
    }
}

impl TokenVault {
    #[cfg(test)]
    fn len(&self) -> usize {
        usize::from(self.fresh.is_some()) + usize::from(self.forwarded.is_some())
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A launch parked until its token round trip finishes.
struct PendingLaunch {
    token: XdgActivationTokenV1,
    plan: LaunchPlan,
    deadline: Instant,
}

/// xdg-activation protocol state carried by the wayland `App`.
#[derive(Default)]
pub struct ActivationState {
    /// Bound manager, or None when the compositor lacks the protocol.
    pub manager: Option<XdgActivationV1>,
    pub vault: TokenVault,
    pending: Option<PendingLaunch>,
    /// Token string from the last `done` event; applied on the next tick
    /// (protocol handlers stay side-effect-light, `wayland.rs` contract).
    granted: Option<String>,
}

impl ActivationState {
    /// Bind xdg-activation-v1 when the compositor advertises it; a missing
    /// protocol degrades to tokenless launches (`decide` reports why).
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<App>) -> Self {
        let manager = globals.bind::<XdgActivationV1, App, ()>(qh, 1..=1, ()).ok();
        Self {
            manager,
            ..Self::default()
        }
    }

    pub fn request_in_flight(&self) -> bool {
        self.pending.is_some()
    }

    /// Start one token request and park `plan` until the `done` event or
    /// the deadline. At most one request at a time (`decide` guards it).
    pub fn begin_request(
        &mut self,
        serial: u32,
        plan: LaunchPlan,
        surface: &wl_surface::WlSurface,
        seat: Option<&wl_seat::WlSeat>,
        qh: &QueueHandle<App>,
    ) {
        let manager = self
            .manager
            .as_ref()
            .expect("decide() only requests with a bound manager");
        let token = manager.get_activation_token(qh, ());
        // The serial ties the token to the user input that triggered the
        // launch; the surface names the requesting client.
        if let Some(seat) = seat {
            token.set_serial(serial, seat);
        }
        token.set_surface(surface);
        token.commit();
        self.pending = Some(PendingLaunch {
            token,
            plan,
            deadline: Instant::now() + TOKEN_DEADLINE,
        });
    }

    /// Take the token of the last `done` event, if any (called each tick).
    pub fn take_granted(&mut self) -> Option<String> {
        self.granted.take()
    }

    /// The `done` event arrived: unpark the launch and route the fresh
    /// token through the vault (consumed once by this launch).
    pub fn on_done(&mut self, token: String) -> Option<LaunchPlan> {
        let pending = self.pending.take()?;
        pending.token.destroy();
        self.vault.store_fresh(token);
        Some(pending.plan)
    }

    /// Deadline check (each tick): unpark and launch tokenless.
    pub fn poll_expired(&mut self) -> Option<LaunchPlan> {
        if !self
            .pending
            .as_ref()
            .is_some_and(|p| Instant::now() >= p.deadline)
        {
            return None;
        }
        let pending = self.pending.take().expect("deadline checked above");
        pending.token.destroy();
        Some(pending.plan)
    }
}

impl Dispatch<XdgActivationV1, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &XdgActivationV1,
        _event: ActivationEvent,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // The manager defines no events.
    }
}

impl Dispatch<XdgActivationTokenV1, ()> for App {
    fn event(
        state: &mut Self,
        _proxy: &XdgActivationTokenV1,
        event: TokenEvent,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // Record only; the runner's tick applies it (on_done) exactly like
        // every other protocol effect.
        if let TokenEvent::Done { token } = event {
            state.activation.granted = Some(token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decide_covers_all_tokenless_reasons() {
        assert_eq!(
            decide(false, false, Some(7)),
            TokenDecision::Omit {
                reason: "no-xdg-activation"
            }
        );
        assert_eq!(
            decide(true, true, Some(7)),
            TokenDecision::Omit {
                reason: "request-in-flight"
            }
        );
        assert_eq!(
            decide(true, false, None),
            TokenDecision::Omit {
                reason: "no-input-serial"
            }
        );
        assert_eq!(
            decide(true, false, Some(7)),
            TokenDecision::RequestFresh { serial: 7 }
        );
    }

    #[test]
    fn forwarded_token_is_consumed_exactly_once() {
        let mut vault = TokenVault::default();
        assert!(vault.is_empty());
        vault.store_forwarded("fwd-1".to_string());
        assert_eq!(vault.take().as_deref(), Some("fwd-1"));
        // No reuse, no cache: the next launch gets nothing.
        assert_eq!(vault.take(), None);
        assert!(vault.is_empty());
    }

    #[test]
    fn fresh_token_wins_over_forwarded_and_both_go_exactly_once() {
        let mut vault = TokenVault::default();
        vault.store_forwarded("fwd".to_string());
        vault.store_fresh("fresh".to_string());
        assert_eq!(vault.len(), 2);
        assert_eq!(vault.take().as_deref(), Some("fresh"));
        assert_eq!(vault.take().as_deref(), Some("fwd"));
        assert_eq!(vault.take(), None);
    }
}
