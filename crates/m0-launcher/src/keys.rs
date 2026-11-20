//! Key translation and test injection planning (pure logic).
//!
//! Real keys arrive from sctk as already-xkb-translated keysyms; this module
//! maps a keysym to a [`KeyAction`] and then to the Slint key text that the
//! popup's FocusScope understands. The `--inject-keys` test hook reuses the
//! same [`KeyAction`] values, so injected keys exercise every line of our own
//! logic after the xkb translation seam (which belongs to sctk/libxkbcommon).

use slint::SharedString;

/// The keys the popup cares about. Left/Right steer the action list
/// (T3.2); everything else stays as the T2.3 probe defined it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Up,
    Down,
    Enter,
    Escape,
    Left,
    Right,
    Backspace,
}

/// One step of an `--inject-keys` script: a key press or a pause.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InjectStep {
    Key(KeyAction),
    /// Sleep this many seconds before the next step.
    Sleep(f64),
}

/// Map a raw keysym (xkeysym value) to a popup action, if interesting.
pub fn action_from_keysym(keysym: u32) -> Option<KeyAction> {
    use xkeysym::key as k;
    match keysym {
        k::Up => Some(KeyAction::Up),
        k::Down => Some(KeyAction::Down),
        k::Return | k::KP_Enter => Some(KeyAction::Enter),
        k::Escape => Some(KeyAction::Escape),
        k::Left => Some(KeyAction::Left),
        k::Right => Some(KeyAction::Right),
        k::BackSpace => Some(KeyAction::Backspace),
        _ => None,
    }
}

/// The Slint key text for an action: exactly what `Key::Up.into()` produces.
pub fn slint_text(action: KeyAction) -> SharedString {
    use slint::platform::Key;
    match action {
        KeyAction::Up => Key::UpArrow.into(),
        KeyAction::Down => Key::DownArrow.into(),
        KeyAction::Enter => Key::Return.into(),
        KeyAction::Escape => Key::Escape.into(),
        KeyAction::Left => Key::LeftArrow.into(),
        KeyAction::Right => Key::RightArrow.into(),
        KeyAction::Backspace => Key::Backspace.into(),
    }
}

/// Parse an `--inject-keys` script: comma separated key names
/// ("Up"/"Down"/"Enter"/"Escape"/"Left"/"Right", case-insensitive) and
/// `sleep<seconds>`
/// pauses such as `sleep1.5`. Empty input yields no steps.
pub fn parse_inject_spec(spec: &str) -> Result<Vec<InjectStep>, String> {
    let mut steps = Vec::new();
    for token in spec.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let step = match token.to_ascii_lowercase().as_str() {
            "up" => InjectStep::Key(KeyAction::Up),
            "down" => InjectStep::Key(KeyAction::Down),
            "enter" | "return" => InjectStep::Key(KeyAction::Enter),
            "escape" | "esc" => InjectStep::Key(KeyAction::Escape),
            "left" => InjectStep::Key(KeyAction::Left),
            "right" => InjectStep::Key(KeyAction::Right),
            "backspace" | "bs" => InjectStep::Key(KeyAction::Backspace),
            other => {
                let secs = other
                    .strip_prefix("sleep")
                    .ok_or_else(|| format!("unknown inject token '{token}'"))?;
                let secs: f64 = secs
                    .parse()
                    .map_err(|_| format!("bad sleep duration in '{token}'"))?;
                if !(0.0..=60.0).contains(&secs) {
                    return Err(format!("sleep duration out of range in '{token}'"));
                }
                InjectStep::Sleep(secs)
            }
        };
        steps.push(step);
    }
    Ok(steps)
}

/// Total sleep time of a script (used to sanity-check harness timing).
pub fn total_sleep(steps: &[InjectStep]) -> f64 {
    steps
        .iter()
        .filter_map(|s| match s {
            InjectStep::Sleep(secs) => Some(*secs),
            _ => None,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_and_enter_keysyms_map_to_actions() {
        assert_eq!(action_from_keysym(0xff52), Some(KeyAction::Up));
        assert_eq!(action_from_keysym(0xff54), Some(KeyAction::Down));
        assert_eq!(action_from_keysym(0xff0d), Some(KeyAction::Enter));
        assert_eq!(action_from_keysym(0xff8d), Some(KeyAction::Enter)); // keypad
        assert_eq!(action_from_keysym(0xff1b), Some(KeyAction::Escape));
        assert_eq!(action_from_keysym(0xff51), Some(KeyAction::Left));
        assert_eq!(action_from_keysym(0xff53), Some(KeyAction::Right));
        assert_eq!(action_from_keysym(0xff08), Some(KeyAction::Backspace));
        assert_eq!(action_from_keysym(0x0061), None); // 'a''
    }

    #[test]
    fn slint_text_matches_the_key_enum() {
        use slint::platform::Key;
        assert_eq!(slint_text(KeyAction::Up), SharedString::from(Key::UpArrow));
        assert_eq!(
            slint_text(KeyAction::Down),
            SharedString::from(Key::DownArrow)
        );
        assert_eq!(
            slint_text(KeyAction::Enter),
            SharedString::from(Key::Return)
        );
        assert_eq!(
            slint_text(KeyAction::Escape),
            SharedString::from(Key::Escape)
        );
        assert_eq!(
            slint_text(KeyAction::Left),
            SharedString::from(Key::LeftArrow)
        );
        assert_eq!(
            slint_text(KeyAction::Right),
            SharedString::from(Key::RightArrow)
        );
    }

    #[test]
    fn inject_spec_accepts_left_and_right_names() {
        assert_eq!(
            parse_inject_spec("Left,Right").unwrap(),
            vec![
                InjectStep::Key(KeyAction::Left),
                InjectStep::Key(KeyAction::Right),
            ]
        );
    }

    #[test]
    fn inject_spec_parses_keys_and_sleeps() {
        let steps = parse_inject_spec("Down, Down, sleep1.5 , Enter").expect("valid spec");
        assert_eq!(
            steps,
            vec![
                InjectStep::Key(KeyAction::Down),
                InjectStep::Key(KeyAction::Down),
                InjectStep::Sleep(1.5),
                InjectStep::Key(KeyAction::Enter),
            ]
        );
        assert_eq!(total_sleep(&steps), 1.5);
    }

    #[test]
    fn inject_spec_rejects_garbage() {
        assert!(parse_inject_spec("Sideeways").is_err());
        assert!(parse_inject_spec("sleep").is_err());
        assert!(parse_inject_spec("sleepx").is_err());
        assert!(parse_inject_spec("sleep999").is_err());
        assert!(parse_inject_spec("").unwrap().is_empty());
        // case-insensitive names and the Esc shorthand
        assert_eq!(
            parse_inject_spec("ESC").unwrap(),
            vec![InjectStep::Key(KeyAction::Escape)]
        );
    }
}
