//! Shell-app lifecycle decision layer (T4.1, plan §5.3/§8-M2, ADR 0009).
//!
//! Contract (plan §5.3): the shell's autostart and Notifications D-Bus
//! activation share one single entry; **panel mode stays resident**,
//! **notify-only exits through a grace window** once the queue is empty
//! and no action is pending. A request arriving during the exit window
//! *revokes* the exit; after a crash the shell is *reactivated* through
//! the same entry. Plan §11 additionally demands a bounded state
//! machine, exit-on-disconnect, and externally bounded reactivation
//! backoff.
//!
//! This module is the pure decision core: no clocks, no sockets, no
//! threads — time enters as explicit `Tick` payloads, effects leave as
//! values the caller maps to log-stable tokens. The event loop wires it
//! with the Notifications service in T4.5.

use std::time::Duration;

/// How long notify-only stays alive after the queue drained and the last
/// pending action settled (plan §5.3 "经宽限退出"). Long enough that a
/// follow-up notification a user "stacks" (same app, seconds apart) never
/// pays a process start; short enough that an idle desktop does not carry
/// a notifyd forever.
pub const GRACE_PERIOD: Duration = Duration::from_secs(10);

/// Upper bound counted from a single `Tick` event. A stalled or
/// oversized caller tick must not let accumulated idle time jump past
/// reality in one step (bounded state machine, plan §11).
pub const TICK_MAX: Duration = Duration::from_millis(250);

/// Reactivation backoff base: the supervisor retries a crashed shell
/// through the single entry with this doubling schedule.
pub const REACTIVATE_BASE: Duration = Duration::from_millis(500);
/// Backoff ceiling.
pub const REACTIVATE_CAP: Duration = Duration::from_secs(8);
/// After this many failed reactivations the supervisor gives up (plan
/// §11 "外部有界退避" — bounded, then stop, never spin).
pub const REACTIVATE_MAX_ATTEMPTS: u32 = 5;

/// Which contract this process instance serves (ADR 0009 #2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The desktop shell: bar + tray + notifications, resident.
    Panel,
    /// Bus-activated notification daemon only; grace-exits when idle.
    NotifyOnly,
}

/// Why the decision layer reached `Phase::Exited`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitReason {
    /// Notify-only grace window elapsed while idle.
    GraceElapsed,
    /// External/session-end shutdown request.
    Shutdown,
    /// Compositor or bus connection dropped (plan §11 "断连即退出").
    Disconnected,
}

impl ExitReason {
    /// Log-stable token; the harness greps these.
    pub fn token(self) -> &'static str {
        match self {
            ExitReason::GraceElapsed => "grace-elapsed",
            ExitReason::Shutdown => "shutdown",
            ExitReason::Disconnected => "disconnected",
        }
    }
}

/// Lifecycle phase. The clock is explicit: `Grace` carries accumulated
/// idle time, so the state stays a pure value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Panel mode: resident, work events are absorbed silently.
    Panel,
    /// Notify-only with work (queue non-empty or action pending), or
    /// grace not yet started.
    Serving,
    /// Notify-only idle countdown; the payload is accumulated idle time.
    Grace(Duration),
    /// Terminal. The caller exits with the mapped reason token.
    Exited(ExitReason),
}

/// One lifecycle input. `Tick` carries the caller's elapsed time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Work exists again: a notification was queued or an action became
    /// pending. During `Grace` this *revokes* the pending exit.
    WorkArrived,
    /// Queue is empty and no action is pending.
    WorkDrained,
    /// Poll tick with elapsed time since the last tick.
    Tick(Duration),
    /// External shutdown (session end, supervisor stop).
    ShutdownRequested,
    /// Compositor or session bus connection lost.
    Disconnected,
}

/// Side effects the caller must announce (log lines / exit calls).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Grace countdown started (after the queue drained).
    GraceStarted,
    /// A request during the grace window revoked the exit.
    ExitRevoked,
    /// The terminal phase was reached; log and exit.
    Exit(ExitReason),
}

/// Log-stable token for one effect (ADR 0009 #2: the harness greps
/// `grace-started` / `exit-revoked` / `exit=<reason>`).
pub fn effect_token(effect: &Effect) -> String {
    match effect {
        Effect::GraceStarted => "grace-started".to_string(),
        Effect::ExitRevoked => "exit-revoked".to_string(),
        Effect::Exit(reason) => format!("exit={}", reason.token()),
    }
}

/// One pure transition: new phase plus the effects to announce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    pub phase: Phase,
    pub effects: Vec<Effect>,
}

fn entered(old: Phase, reason: ExitReason) -> Transition {
    if matches!(old, Phase::Exited(_)) {
        Transition {
            phase: old,
            effects: Vec::new(),
        }
    } else {
        Transition {
            phase: Phase::Exited(reason),
            effects: vec![Effect::Exit(reason)],
        }
    }
}

/// The decision core: fold one event into the next phase.
pub fn step(phase: Phase, event: Event) -> Transition {
    // Disconnect and shutdown outrank everything in every phase (plan
    // §11: 断连即退出), and Exited is terminal.
    match event {
        Event::Disconnected => return entered(phase, ExitReason::Disconnected),
        Event::ShutdownRequested => return entered(phase, ExitReason::Shutdown),
        _ => {}
    }
    match phase {
        Phase::Exited(_) => Transition {
            phase,
            effects: Vec::new(),
        },
        Phase::Panel => Transition {
            phase,
            effects: Vec::new(),
        },
        Phase::Serving => match event {
            Event::WorkArrived | Event::Tick(_) => Transition {
                phase,
                effects: Vec::new(),
            },
            Event::WorkDrained => Transition {
                phase: Phase::Grace(Duration::ZERO),
                effects: vec![Effect::GraceStarted],
            },
            Event::Disconnected | Event::ShutdownRequested => unreachable!("handled above"),
        },
        Phase::Grace(idle) => match event {
            Event::WorkArrived => Transition {
                phase: Phase::Serving,
                effects: vec![Effect::ExitRevoked],
            },
            Event::WorkDrained => {
                // Already counting; a re-assertion must not extend the
                // window (bounded exit, plan §11).
                Transition {
                    phase,
                    effects: Vec::new(),
                }
            }
            Event::Tick(dt) => {
                if dt.is_zero() {
                    return Transition {
                        phase,
                        effects: Vec::new(),
                    };
                }
                let counted = dt.min(TICK_MAX);
                let idle = idle + counted;
                if idle >= GRACE_PERIOD {
                    entered(Phase::Grace(idle), ExitReason::GraceElapsed)
                } else {
                    Transition {
                        phase: Phase::Grace(idle),
                        effects: Vec::new(),
                    }
                }
            }
            Event::Disconnected | Event::ShutdownRequested => unreachable!("handled above"),
        },
    }
}

/// Which mode a (re)start through the single entry serves: a reachable
/// compositor means the full desktop shell; a bus activation without one
/// (panel crashed on another seat, autostart disabled) degrades to
/// notify-only rather than refusing service (ADR 0009 #4).
pub fn mode_for_start(has_compositor: bool) -> Mode {
    if has_compositor {
        Mode::Panel
    } else {
        Mode::NotifyOnly
    }
}

/// Bounded reactivation backoff for a crashed shell: `None` once the
/// attempt budget is exhausted, else base·2^attempt capped. Attempt 0 is
/// the first retry after the crash.
pub fn reactivate_delay(attempt: u32) -> Option<Duration> {
    if attempt >= REACTIVATE_MAX_ATTEMPTS {
        return None;
    }
    let shift = attempt.min(16);
    let raw = REACTIVATE_BASE.saturating_mul(1u32 << shift);
    Some(raw.min(REACTIVATE_CAP))
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Phase = Phase::Serving;
    const P: Phase = Phase::Panel;

    fn grace(ms: u64) -> Phase {
        Phase::Grace(Duration::from_millis(ms))
    }

    fn tick(ms: u64) -> Event {
        Event::Tick(Duration::from_millis(ms))
    }

    #[test]
    fn panel_mode_is_resident() {
        for ev in [Event::WorkArrived, Event::WorkDrained, tick(60_000)] {
            let t = step(P, ev);
            assert_eq!(t.phase, P);
            assert!(t.effects.is_empty());
        }
    }

    #[test]
    fn panel_exits_only_on_shutdown_or_disconnect() {
        assert_eq!(
            step(P, Event::ShutdownRequested),
            Transition {
                phase: Phase::Exited(ExitReason::Shutdown),
                effects: vec![Effect::Exit(ExitReason::Shutdown)]
            }
        );
        assert_eq!(
            step(P, Event::Disconnected).phase,
            Phase::Exited(ExitReason::Disconnected)
        );
    }

    #[test]
    fn drained_starts_grace_once() {
        let t = step(S, Event::WorkDrained);
        assert_eq!(t.phase, grace(0));
        assert_eq!(t.effects, vec![Effect::GraceStarted]);
        // Re-asserting drained while already counting changes nothing.
        let t2 = step(t.phase, Event::WorkDrained);
        assert_eq!(t2.phase, grace(0));
        assert!(t2.effects.is_empty());
    }

    #[test]
    fn grace_elapses_after_period() {
        let mut ph = step(S, Event::WorkDrained).phase;
        for _ in 0..39 {
            ph = step(ph, tick(250)).phase; // 250ms == TICK_MAX
            assert!(
                matches!(ph, Phase::Grace(_)),
                "still counting at 250ms steps: {ph:?}"
            );
        }
        // 39 * 250ms = 9.75s < 10s; the next tick crosses GRACE_PERIOD.
        let t = step(ph, tick(250));
        assert_eq!(t.phase, Phase::Exited(ExitReason::GraceElapsed));
        assert_eq!(t.effects, vec![Effect::Exit(ExitReason::GraceElapsed)]);
    }

    #[test]
    fn request_during_grace_revokes_exit() {
        let g = step(S, Event::WorkDrained).phase;
        let g = step(g, tick(5_000)).phase;
        let t = step(g, Event::WorkArrived);
        assert_eq!(t.phase, S);
        assert_eq!(t.effects, vec![Effect::ExitRevoked]);
        // Revocation is repeatable: drain starts a fresh full window.
        let t2 = step(t.phase, Event::WorkDrained);
        assert_eq!(t2.phase, grace(0));
        assert_eq!(t2.effects, vec![Effect::GraceStarted]);
    }

    #[test]
    fn oversized_tick_is_clamped() {
        let g = step(S, Event::WorkDrained).phase;
        let t = step(g, tick(60_000));
        assert_eq!(t.phase, grace(250)); // TICK_MAX, not 60s
        assert!(!matches!(t.phase, Phase::Exited(_)));
    }

    #[test]
    fn zero_tick_is_absorbed() {
        let g = step(S, Event::WorkDrained).phase;
        let t = step(g, tick(0));
        assert_eq!(t.phase, grace(0));
        assert!(t.effects.is_empty());
    }

    #[test]
    fn disconnect_during_grace_exits_immediately() {
        let g = step(S, Event::WorkDrained).phase;
        assert_eq!(
            step(g, Event::Disconnected).phase,
            Phase::Exited(ExitReason::Disconnected)
        );
    }

    #[test]
    fn exited_is_terminal() {
        for ev in [Event::WorkArrived, Event::WorkDrained, tick(1)] {
            let t = step(Phase::Exited(ExitReason::GraceElapsed), ev);
            assert_eq!(t.phase, Phase::Exited(ExitReason::GraceElapsed));
            assert!(t.effects.is_empty());
        }
    }

    #[test]
    fn mode_follows_compositor_availability() {
        assert_eq!(mode_for_start(true), Mode::Panel);
        assert_eq!(mode_for_start(false), Mode::NotifyOnly);
    }

    #[test]
    fn reactivation_backoff_is_bounded_then_stops() {
        assert_eq!(reactivate_delay(0), Some(Duration::from_millis(500)));
        assert_eq!(reactivate_delay(1), Some(Duration::from_secs(1)));
        assert_eq!(reactivate_delay(4), Some(Duration::from_secs(8))); // capped
        assert_eq!(reactivate_delay(u32::MAX), None); // budget exhausted
                                                      // Monotone until the cap, then constant, then None.
        let mut prev = Duration::ZERO;
        for a in 0..REACTIVATE_MAX_ATTEMPTS {
            let d = reactivate_delay(a).unwrap();
            assert!(d >= prev && d <= REACTIVATE_CAP);
            prev = d;
        }
    }

    #[test]
    #[allow(
        clippy::assertions_on_constants,
        reason = "Duration comparison is not const-evaluable"
    )]
    fn constants_stay_coherent() {
        assert!(
            GRACE_PERIOD >= TICK_MAX * 4,
            "grace must span several ticks"
        );
        assert!(REACTIVATE_CAP >= REACTIVATE_BASE);
        assert!(REACTIVATE_MAX_ATTEMPTS >= 1);
    }

    #[test]
    fn exit_tokens_are_log_stable() {
        assert_eq!(ExitReason::GraceElapsed.token(), "grace-elapsed");
        assert_eq!(ExitReason::Shutdown.token(), "shutdown");
        assert_eq!(ExitReason::Disconnected.token(), "disconnected");
    }
}
