//! Shared UI action channel between slint callbacks and the event loop.
//!
//! Slint callbacks run inside `dispatch_event` (re-entrantly, while the
//! runner holds `&mut App`), so they must not touch protocol state directly:
//! they record an action here and the next tick executes it.

use std::cell::RefCell;
use std::rc::Rc;

use crate::ime::ImeGuard;
use crate::rank::FrequencyTable;

/// What the popup asked the runtime to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    /// Enter: launch the (filtered) row at this index.
    Activate(i32),
    /// Enter while the action list is open: launch `action` of the
    /// (filtered) row at `row`.
    ActivateAction { row: i32, action: i32 },
    /// Escape (or window close): the IME guard decides commit vs close.
    Dismiss,
    /// The query text changed; re-rank the item model.
    QueryChanged(String),
}

/// Per-run UI session state owned by the wayland `App`: the IME guard,
/// the filtered view over `rows` (indices, in rank order) and the
/// in-memory launch frequencies (never persisted, ADR 0005).
#[derive(Debug, Default)]
pub struct SessionState {
    pub ime: ImeGuard,
    pub filtered: Vec<usize>,
    pub freq: FrequencyTable,
}

/// Shared cell; cloned into slint callback closures.
#[derive(Debug, Default)]
pub struct UiHub {
    pub action: Option<UiAction>,
}

pub type SharedUiHub = Rc<RefCell<UiHub>>;

/// Record an action, dropping stale ones (only the latest matters).
pub fn post(hub: &SharedUiHub, action: UiAction) {
    hub.borrow_mut().action = Some(action);
}

/// Take the pending action, if any.
pub fn take(hub: &SharedUiHub) -> Option<UiAction> {
    hub.borrow_mut().action.take()
}

pub fn shared() -> SharedUiHub {
    Rc::new(RefCell::new(UiHub::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_then_take_roundtrips_latest() {
        let hub = shared();
        assert_eq!(take(&hub), None);
        post(&hub, UiAction::Activate(2));
        post(&hub, UiAction::Dismiss);
        assert_eq!(take(&hub), Some(UiAction::Dismiss));
        assert_eq!(take(&hub), None);
    }
}
