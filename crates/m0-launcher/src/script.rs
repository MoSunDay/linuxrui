//! `--inject-text` scripting: keys, literal text, IME seam steps and sleeps.
//!
//! One spec drives everything the UI can receive through Slint's key input
//! path: key names reuse [`crate::keys::parse_inject_spec`]'s vocabulary,
//! any other token types as literal text (char by char, exactly what a
//! wl_keyboard would deliver), and `preedit`/`commit` toggle the
//! [`crate::ime::ImeGuard`] seam a real text-input-v3 IME would drive.
//! `sleepN` pauses like in `--inject-keys`.

use std::time::{Duration, Instant};

use crate::keys::{self, KeyAction};

/// One step of an `--inject-text` script.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Key(KeyAction),
    /// Literal text, inserted character by character.
    Text(String),
    /// Open a composition (IME preedit begins).
    Preedit,
    /// Commit the open composition.
    Commit,
    /// Sleep this many seconds before the next step.
    Sleep(f64),
}

/// Parse a comma-separated script. `key:NAME` forces the key reading for a
/// token that is also valid text (e.g. `key:Down` vs the literal "Down");
/// `text:TOKEN` forces the text reading (e.g. `text:preedit`).
pub fn parse_script(spec: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for token in spec.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let step = if let Some(rest) = token.strip_prefix("key:") {
            Step::Key(parse_key_name(rest)?)
        } else if let Some(rest) = token.strip_prefix("text:") {
            Step::Text(rest.to_string())
        } else {
            match token.to_ascii_lowercase().as_str() {
                "preedit" => Step::Preedit,
                "commit" => Step::Commit,
                _ => {
                    let lower = token.to_ascii_lowercase();
                    if let Some(rest) = lower.strip_prefix("sleep") {
                        // A sleep-looking token that fails to parse is a
                        // typo, not literal text (same contract as
                        // --inject-keys).
                        let secs =
                            parse_secs(rest).ok_or_else(|| format!("bad sleep in '{token}'"))?;
                        Step::Sleep(secs)
                    } else if is_key_name(token) {
                        Step::Key(parse_key_name(token)?)
                    } else {
                        Step::Text(token.to_string())
                    }
                }
            }
        };
        steps.push(step);
    }
    Ok(steps)
}

/// A lone token is a key name when the `--inject-keys` vocabulary accepts
/// it as its single step ("Down", "Enter", ...).
fn is_key_name(token: &str) -> bool {
    matches!(
        keys::parse_inject_spec(token),
        Ok(steps) if steps.len() == 1 && matches!(steps[0], keys::InjectStep::Key(_)))
}

fn parse_key_name(name: &str) -> Result<KeyAction, String> {
    match keys::parse_inject_spec(name) {
        Ok(steps) if steps.len() == 1 => match steps[0] {
            keys::InjectStep::Key(action) => Ok(action),
            keys::InjectStep::Sleep(_) => Err(format!("'{name}' is not a key name")),
        },
        _ => Err(format!("unknown key name '{name}'")),
    }
}

fn parse_secs(raw: &str) -> Option<f64> {
    let secs: f64 = raw.parse().ok()?;
    (0.0..=60.0).contains(&secs).then_some(secs)
}

/// Total sleep seconds in a parsed script (mirrors the INJECT_PLAN log).
pub fn total_sleep(steps: &[Step]) -> f64 {
    steps
        .iter()
        .filter_map(|s| match s {
            Step::Sleep(secs) => Some(*secs),
            _ => None,
        })
        .sum()
}

/// Absolute firing schedule for one script run; sleeps become deadlines.
#[derive(Debug)]
pub struct Scheduler {
    /// (step, fire deadline); sleeps were folded into the deadlines.
    schedule: Vec<(Step, Instant)>,
    next: usize,
}

impl Scheduler {
    /// Build from parsed steps; `delay_ms` shifts the first step.
    pub fn from_steps(steps: &[Step], delay_ms: u64, origin: Instant) -> Self {
        let start = origin + Duration::from_millis(delay_ms);
        let mut at = start;
        let mut schedule = Vec::new();
        for step in steps {
            match step {
                Step::Sleep(secs) => at += Duration::from_secs_f64(*secs),
                other => {
                    schedule.push((other.clone(), at));
                }
            }
        }
        Self { schedule, next: 0 }
    }

    /// Fire every due step; returns them in schedule order.
    pub fn poll(&mut self, now: Instant) -> Vec<Step> {
        let mut fired = Vec::new();
        while self.next < self.schedule.len() && self.schedule[self.next].1 <= now {
            fired.push(self.schedule[self.next].0.clone());
            self.next += 1;
        }
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_key_and_seam_steps_parse() {
        let steps = parse_script("m3,sleep0.5,Enter,preedit,commit").expect("valid");
        assert_eq!(
            steps,
            vec![
                Step::Text("m3".into()),
                Step::Sleep(0.5),
                Step::Key(KeyAction::Enter),
                Step::Preedit,
                Step::Commit,
            ]
        );
        assert_eq!(total_sleep(&steps), 0.5);
    }

    #[test]
    fn bare_key_names_win_over_text() {
        let steps = parse_script("Down,Up,Left,Right,Escape,Enter").expect("valid");
        assert!(steps.iter().all(|s| matches!(s, Step::Key(_))));
    }

    #[test]
    fn explicit_prefixes_override_the_reading() {
        let steps = parse_script("key:Down,text:preedit,text:Up").expect("valid");
        assert_eq!(
            steps,
            vec![
                Step::Key(KeyAction::Down),
                Step::Text("preedit".into()),
                Step::Text("Up".into()),
            ]
        );
    }

    #[test]
    fn empty_and_whitespace_specs_yield_nothing() {
        assert!(parse_script("").unwrap().is_empty());
        assert!(parse_script(" , ").unwrap().is_empty());
    }

    #[test]
    fn bad_sleeps_and_key_names_error() {
        assert!(parse_script("sleepx").is_err());
        assert!(parse_script("sleep999").is_err());
        assert!(parse_script("key:Sideways").is_err());
    }

    #[test]
    fn scheduler_respects_delay_and_sleeps() {
        let t0 = Instant::now();
        let steps = parse_script("a,sleep2,Enter").unwrap();
        let mut sched = Scheduler::from_steps(&steps, 100, t0);
        assert!(sched.poll(t0 + Duration::from_millis(99)).is_empty());
        assert_eq!(sched.poll(t0 + Duration::from_millis(150)).len(), 1);
        assert!(sched.poll(t0 + Duration::from_millis(1_900)).is_empty());
        assert_eq!(sched.poll(t0 + Duration::from_millis(2_200)).len(), 1);
        assert!(sched.poll(t0 + Duration::from_secs(60)).is_empty());
    }

    #[test]
    fn scheduler_fires_burst_steps_together() {
        let t0 = Instant::now();
        let steps = parse_script("m3,Enter").unwrap();
        let mut sched = Scheduler::from_steps(&steps, 0, t0);
        let fired = sched.poll(t0 + Duration::from_millis(1));
        assert_eq!(fired.len(), 2);
        assert_eq!(fired[0], Step::Text("m3".into()));
    }
}
