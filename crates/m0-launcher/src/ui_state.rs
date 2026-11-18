//! Shared UI action channel between slint callbacks and the event loop.
//!
//! Slint callbacks run inside `dispatch_event` (re-entrantly, while the
//! runner holds `&mut App`), so they must not touch protocol state directly:
//! they record an action here and the next tick executes it.

use std::cell::RefCell;
use std::rc::Rc;

/// What the popup asked the runtime to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    /// Enter: launch the row at this index.
    Activate(i32),
    /// Escape: close the popup.
    Dismiss,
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
