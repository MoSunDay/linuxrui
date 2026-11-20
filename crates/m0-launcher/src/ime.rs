//! IME-safe dismissal guard (pure state machine).
//!
//! A real input method can leave the popup in a *composing* state: the
//! preedit text is visible but not yet committed into the query. Closing
//! the popup on the first Escape (or on focus loss) would throw the
//! composition away — the classic launcher IME bug. Until text-input-v3 is
//! wired (blocked on a sway >= 1.8 headless harness, see ADR 0005), the
//! composing state lives in this guard: the dismissal/submit paths consult
//! it, and the `--inject-text preedit/commit` steps drive it through the
//! same seam a real IME would.

/// What a dismissal (Escape or focus loss) means right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DismissOutcome {
    /// A composition is open: commit it (keep its text, leave the popup up).
    CommitPreedit,
    /// Nothing is composing: close the popup.
    ClosePopup,
}

/// What Enter (submit) means right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitOutcome {
    /// A composition is open: commit it first; do not launch yet.
    CommitPreedit,
    /// Nothing is composing: launch the selection.
    LaunchSelection,
}

/// Whether a composition (preedit) is open. Deliberately minimal: the
/// preedit *text* stays in the TextInput; only the yes/no state and the
/// dismissal semantics are guarded here.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ImeGuard {
    composing: bool,
}

impl ImeGuard {
    /// True while a composition is open.
    pub fn is_composing(&self) -> bool {
        self.composing
    }

    /// Open a composition (text-input `preedit_string` with content).
    pub fn begin_preedit(&mut self) {
        self.composing = true;
    }

    /// Close the composition, keeping its text (text-input `commit`).
    pub fn commit_preedit(&mut self) {
        self.composing = false;
    }

    /// Decide what a dismissal means; consumes an open composition.
    pub fn on_dismiss(&mut self) -> DismissOutcome {
        if self.composing {
            self.composing = false;
            DismissOutcome::CommitPreedit
        } else {
            DismissOutcome::ClosePopup
        }
    }

    /// Decide what a submit means; consumes an open composition.
    pub fn on_submit(&mut self) -> SubmitOutcome {
        if self.composing {
            self.composing = false;
            SubmitOutcome::CommitPreedit
        } else {
            SubmitOutcome::LaunchSelection
        }
    }
}

/// Configurable focus-loss behavior (§6.1): what a true->false keyboard
/// focus transition does. An open composition is always committed first
/// and survives that transition — even with the option enabled, focus
/// loss never discards text and never closes mid-composition; a clean
/// loss closes only when the user opted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusLossOutcome {
    /// Not a loss transition (or the option is off): nothing happens.
    None,
    /// Commit the open composition; the popup stays up.
    Commit,
    /// No composition and the option is on: close.
    Close,
}

/// Pure decision over the focus transition, composition state and the
/// `--close-on-focus-loss` configuration flag (default off).
pub fn focus_loss(
    had_focus: bool,
    focus: bool,
    composing: bool,
    close_on_loss: bool,
) -> FocusLossOutcome {
    if !(had_focus && !focus) {
        return FocusLossOutcome::None;
    }
    if composing {
        return FocusLossOutcome::Commit;
    }
    if close_on_loss {
        return FocusLossOutcome::Close;
    }
    FocusLossOutcome::None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismissal_without_composition_closes() {
        let mut ime = ImeGuard::default();
        assert_eq!(ime.on_dismiss(), DismissOutcome::ClosePopup);
        assert!(!ime.is_composing());
    }

    #[test]
    fn first_escape_commits_second_closes() {
        let mut ime = ImeGuard::default();
        ime.begin_preedit();
        // Escape during composition: commit, popup stays up.
        assert_eq!(ime.on_dismiss(), DismissOutcome::CommitPreedit);
        assert!(!ime.is_composing());
        // The next dismissal finds nothing composing and closes.
        assert_eq!(ime.on_dismiss(), DismissOutcome::ClosePopup);
    }

    #[test]
    fn enter_during_composition_commits_instead_of_launching() {
        let mut ime = ImeGuard::default();
        ime.begin_preedit();
        assert_eq!(ime.on_submit(), SubmitOutcome::CommitPreedit);
        assert!(!ime.is_composing());
        // After the commit, Enter launches.
        assert_eq!(ime.on_submit(), SubmitOutcome::LaunchSelection);
    }

    #[test]
    fn explicit_commit_ends_the_composition() {
        let mut ime = ImeGuard::default();
        ime.begin_preedit();
        ime.commit_preedit();
        assert!(!ime.is_composing());
        assert_eq!(ime.on_dismiss(), DismissOutcome::ClosePopup);
    }

    #[test]
    fn focus_loss_only_fires_on_a_true_to_false_transition() {
        use FocusLossOutcome::None;
        assert_eq!(focus_loss(false, true, false, true), None);
        assert_eq!(focus_loss(true, true, false, true), None);
        assert_eq!(focus_loss(false, false, false, true), None);
    }

    #[test]
    fn focus_loss_commits_composition_even_with_close_enabled() {
        // The composition guard outranks the close option: commit and
        // stay open, the next clean loss may close.
        assert_eq!(
            focus_loss(true, false, true, true),
            FocusLossOutcome::Commit
        );
        assert_eq!(
            focus_loss(true, false, true, false),
            FocusLossOutcome::Commit
        );
    }

    #[test]
    fn focus_loss_closes_only_when_configured() {
        assert_eq!(
            focus_loss(true, false, false, false),
            FocusLossOutcome::None
        );
        assert_eq!(
            focus_loss(true, false, false, true),
            FocusLossOutcome::Close
        );
    }

    #[test]
    fn focus_loss_commit_then_dismiss_still_closes() {
        // The runner commits on focus loss by calling commit_preedit
        // directly; the guard must then let the next dismissal close.
        let mut ime = ImeGuard::default();
        ime.begin_preedit();
        ime.commit_preedit();
        assert_eq!(ime.on_dismiss(), DismissOutcome::ClosePopup);
    }
}
