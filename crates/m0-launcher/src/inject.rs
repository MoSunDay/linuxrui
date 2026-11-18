//! Injection scheduler for the `--inject-keys` test hook.
//!
//! Injection starts after the first committed frame (the popup is mapped
//! then), plus a configurable delay. Keys enter exactly where sctk's xkb
//! translation would hand them to us, so everything after libxkbcommon is
//! under test; the translation layer itself is upstream sctk's contract.

use std::time::{Duration, Instant};

use crate::keys::{parse_inject_spec, InjectStep, KeyAction};

/// Absolute firing schedule for one injection run.
#[derive(Debug)]
pub struct Injector {
    /// (action, fire deadline); sleeps became part of the deadlines.
    schedule: Vec<(KeyAction, Instant)>,
    next: usize,
}

impl Injector {
    /// Build from a spec string; `Err` propagates parse problems.
    pub fn from_spec(spec: &str, delay_ms: u64, origin: Instant) -> Result<Self, String> {
        let steps = parse_inject_spec(spec)?;
        Ok(Self::from_steps(&steps, delay_ms, origin))
    }

    /// Build from parsed steps (testable without parsing).
    pub fn from_steps(steps: &[InjectStep], delay_ms: u64, origin: Instant) -> Self {
        let start = origin + Duration::from_millis(delay_ms);
        let mut at = start;
        let mut schedule = Vec::new();
        for step in steps {
            match step {
                InjectStep::Key(action) => schedule.push((*action, at)),
                InjectStep::Sleep(secs) => {
                    at += Duration::from_secs_f64(*secs);
                }
            }
        }
        Self { schedule, next: 0 }
    }

    /// Fire every due step; returns the actions to dispatch.
    pub fn poll(&mut self, now: Instant) -> Vec<KeyAction> {
        let mut fired = Vec::new();
        while self.next < self.schedule.len() && self.schedule[self.next].1 <= now {
            fired.push(self.schedule[self.next].0);
            self.next += 1;
        }
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_fire_after_the_delay_and_sleeps() {
        let t0 = Instant::now();
        let steps = parse_inject_spec("Down,Down,sleep1.5,Enter").unwrap();
        let mut inj = Injector::from_steps(&steps, 800, t0);
        // Nothing before delay elapses.
        assert!(inj.poll(t0 + Duration::from_millis(700)).is_empty());
        // Both Downs fire once the delay passes.
        assert_eq!(
            inj.poll(t0 + Duration::from_millis(900)),
            vec![KeyAction::Down, KeyAction::Down]
        );
        // Enter only after the sleep.
        assert!(inj.poll(t0 + Duration::from_millis(2200)).is_empty());
        assert_eq!(
            inj.poll(t0 + Duration::from_millis(2400)),
            vec![KeyAction::Enter]
        );
        assert!(inj.poll(t0 + Duration::from_secs(60)).is_empty());
    }

    #[test]
    fn spec_errors_propagate() {
        assert!(Injector::from_spec("Nope", 0, Instant::now()).is_err());
        assert!(Injector::from_spec("", 0, Instant::now())
            .unwrap()
            .poll(Instant::now())
            .is_empty());
    }
}
