//! Key translation + the `--inject-keys` test hook (T5.4).
//!
//! Real keys arrive from sctk already xkb-translated; this module maps a
//! keysym to a [`Key`] for the pure reducer. The injector replays a
//! comma-separated script (key names and bare-second sleeps, e.g.
//! `Down,Down,Enter,0.3,Escape`) through the same [`Key`] values, so
//! injected keys exercise every line after the xkb seam. Keysym values
//! are the stable X11 constants (what the `xkeysym` crate spells `key::Up`
//! etc.); they are defined locally to keep the dependency closure closed.

use std::time::{Duration, Instant};

use crate::model::Key;

// X11 keysyms (xkeysym::key::* values).
const XK_LEFT: u32 = 0xff51;
const XK_RIGHT: u32 = 0xff53;
const XK_UP: u32 = 0xff52;
const XK_DOWN: u32 = 0xff54;
const XK_TAB: u32 = 0xff09;
const XK_RETURN: u32 = 0xff0d;
const XK_KP_ENTER: u32 = 0xff8d;
const XK_ESCAPE: u32 = 0xff1b;
const XK_SPACE: u32 = 0x0020;
const XK_LOWER_D: u32 = 0x0064;
const XK_UPPER_D: u32 = 0x0044;

/// Map a raw keysym to a UI key, if the settings UI cares about it.
/// Modifier-only keysyms are ignored by design (no shortcuts yet).
pub fn action_from_keysym(keysym: u32) -> Option<Key> {
    match keysym {
        XK_UP => Some(Key::Up),
        XK_DOWN => Some(Key::Down),
        XK_LEFT => Some(Key::Left),
        XK_RIGHT => Some(Key::Right),
        XK_TAB => Some(Key::Tab),
        XK_RETURN | XK_KP_ENTER => Some(Key::Enter),
        XK_ESCAPE => Some(Key::Escape),
        XK_SPACE => Some(Key::Space),
        XK_LOWER_D | XK_UPPER_D => Some(Key::DiagToggle),
        _ => None,
    }
}

/// One step of an `--inject-keys` script.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InjectStep {
    Key(Key),
    /// Sleep this many seconds before the next step.
    Sleep(f64),
}

/// Parse a spec: comma-separated key names (`Down`, `Enter`, `Esc`, …)
/// and bare fractional numbers (`0.3`) as sleeps.
pub fn parse_inject_spec(spec: &str) -> Result<Vec<InjectStep>, String> {
    let mut steps = Vec::new();
    for token in spec.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let step = if let Ok(secs) = token.parse::<f64>() {
            if !(0.0..=60.0).contains(&secs) {
                return Err(format!("sleep duration out of range in '{token}'"));
            }
            InjectStep::Sleep(secs)
        } else {
            InjectStep::Key(key_from_name(token)?)
        };
        steps.push(step);
    }
    Ok(steps)
}

fn key_from_name(name: &str) -> Result<Key, String> {
    match name.to_ascii_lowercase().as_str() {
        "up" => Ok(Key::Up),
        "down" => Ok(Key::Down),
        "left" => Ok(Key::Left),
        "right" => Ok(Key::Right),
        "tab" => Ok(Key::Tab),
        "enter" | "return" => Ok(Key::Enter),
        "escape" | "esc" => Ok(Key::Escape),
        "space" => Ok(Key::Space),
        "d" => Ok(Key::DiagToggle),
        _ => Err(format!("unknown key name '{name}'")),
    }
}

/// Total sleep time of a script (harness timing sanity).
pub fn total_sleep(steps: &[InjectStep]) -> f64 {
    // `sum()` over no sleeps yields -0.0 (f64 fold identity), which
    // would log `sleep=-0.00s`; normalize the zero.
    let secs: f64 = steps
        .iter()
        .filter_map(|s| match s {
            InjectStep::Sleep(secs) => Some(*secs),
            _ => None,
        })
        .sum();
    if secs == 0.0 {
        0.0
    } else {
        secs
    }
}

/// Absolute firing schedule for one injection run: sleeps are folded
/// into the deadlines. Poll it from the dispatch loop.
#[derive(Debug)]
pub struct Injector {
    schedule: Vec<(Key, Instant)>,
    next: usize,
}

impl Injector {
    /// Build from a spec string, firing from `origin + delay_ms`.
    pub fn from_spec(spec: &str, delay_ms: u64, origin: Instant) -> Result<Self, String> {
        let steps = parse_inject_spec(spec)?;
        Ok(Self::from_steps(&steps, delay_ms, origin))
    }

    /// Build from parsed steps (testable without parsing).
    pub fn from_steps(steps: &[InjectStep], delay_ms: u64, origin: Instant) -> Self {
        let mut at = origin + Duration::from_millis(delay_ms);
        let mut schedule = Vec::new();
        for step in steps {
            match step {
                InjectStep::Key(key) => schedule.push((*key, at)),
                InjectStep::Sleep(secs) => at += Duration::from_secs_f64(*secs),
            }
        }
        Self { schedule, next: 0 }
    }

    /// Fire every due step; returns the keys to dispatch this poll.
    pub fn poll(&mut self, now: Instant) -> Vec<Key> {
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
    fn keysyms_map_to_ui_keys() {
        assert_eq!(action_from_keysym(0xff52), Some(Key::Up));
        assert_eq!(action_from_keysym(0xff54), Some(Key::Down));
        assert_eq!(action_from_keysym(0xff51), Some(Key::Left));
        assert_eq!(action_from_keysym(0xff53), Some(Key::Right));
        assert_eq!(action_from_keysym(0xff09), Some(Key::Tab));
        assert_eq!(action_from_keysym(0xff0d), Some(Key::Enter));
        assert_eq!(action_from_keysym(0xff8d), Some(Key::Enter)); // keypad
        assert_eq!(action_from_keysym(0xff1b), Some(Key::Escape));
        assert_eq!(action_from_keysym(0x0020), Some(Key::Space));
        assert_eq!(action_from_keysym(0x0061), None); // 'a'
        assert_eq!(action_from_keysym(0x0064), Some(Key::DiagToggle)); // 'd'
        assert_eq!(action_from_keysym(0x0044), Some(Key::DiagToggle)); // 'D'
        assert_eq!(action_from_keysym(0xffe1), None); // Shift_L
    }

    #[test]
    fn spec_parses_keys_and_bare_second_sleeps() {
        let steps = parse_inject_spec("Down, Down, Enter, 0.3 ,Escape").expect("valid");
        assert_eq!(
            steps,
            vec![
                InjectStep::Key(Key::Down),
                InjectStep::Key(Key::Down),
                InjectStep::Key(Key::Enter),
                InjectStep::Sleep(0.3),
                InjectStep::Key(Key::Escape),
            ]
        );
        assert!((total_sleep(&steps) - 0.3).abs() < 1e-9);
    }

    #[test]
    fn spec_accepts_aliases_and_rejects_garbage() {
        assert_eq!(
            parse_inject_spec("ESC").unwrap(),
            vec![InjectStep::Key(Key::Escape)]
        );
        assert_eq!(
            parse_inject_spec("Return,SPACE").unwrap(),
            vec![InjectStep::Key(Key::Enter), InjectStep::Key(Key::Space)]
        );
        assert!(parse_inject_spec("Sideways").is_err());
        assert!(parse_inject_spec("61").is_err());
        assert!(parse_inject_spec("999").is_err());
        assert!(parse_inject_spec("").unwrap().is_empty());
    }

    #[test]
    fn injector_fires_after_delay_and_respects_sleeps() {
        let t0 = Instant::now();
        let mut inj = Injector::from_steps(
            &[
                InjectStep::Key(Key::Down),
                InjectStep::Sleep(0.2),
                InjectStep::Key(Key::Enter),
            ],
            100,
            t0,
        );
        assert!(inj.poll(t0).is_empty(), "nothing before the delay");
        let later = t0 + std::time::Duration::from_millis(150);
        assert_eq!(inj.poll(later), vec![Key::Down]);
        assert!(inj.poll(later).is_empty(), "sleep not over yet");
        let end = t0 + std::time::Duration::from_millis(350);
        assert_eq!(inj.poll(end), vec![Key::Enter]);
        assert!(inj.poll(end).is_empty(), "schedule exhausted");
    }
}
