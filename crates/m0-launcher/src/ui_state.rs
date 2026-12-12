//! Shared UI action channel between slint callbacks and the event loop.
//!
//! Slint callbacks run inside `dispatch_event` (re-entrantly, while the
//! runner holds `&mut App`), so they must not touch protocol state directly:
//! they record an action here and the next tick executes it.

use std::cell::RefCell;
use std::collections::VecDeque;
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
/// the filtered view over `rows` (indices, in rank order), the
/// in-memory launch frequencies (never persisted, ADR 0005) and the
/// startup config (T5.1). `launcher.remember_search_history` is carried
/// here for later milestones: no query history is persisted today, so
/// there is nothing to gate yet — the flag must be in place before any
/// persistence lands.
#[derive(Debug, Default)]
pub struct SessionState {
    pub ime: ImeGuard,
    pub filtered: Vec<usize>,
    pub freq: FrequencyTable,
    /// Config loaded once at startup (T5.1); defaults on any failure.
    pub config: config_core::Config,
}

/// Shared FIFO queue; cloned into slint callback closures so rapid typing
/// followed by Enter in the same tick never drops a `QueryChanged` event.
#[derive(Debug, Default)]
pub struct UiHub {
    pub actions: VecDeque<UiAction>,
}

pub type SharedUiHub = Rc<RefCell<UiHub>>;

/// Record an action (coalesces consecutive `QueryChanged` updates while
/// preserving ordering relative to `Activate` / `Dismiss`).
pub fn post(hub: &SharedUiHub, action: UiAction) {
    let mut h = hub.borrow_mut();
    if matches!(action, UiAction::QueryChanged(_))
        && matches!(h.actions.back(), Some(UiAction::QueryChanged(_)))
    {
        h.actions.pop_back();
    }
    h.actions.push_back(action);
}

/// Drain all pending actions in FIFO order.
pub fn drain(hub: &SharedUiHub) -> Vec<UiAction> {
    hub.borrow_mut().actions.drain(..).collect()
}

/// Take the next pending action, if any.
#[allow(dead_code)]
pub fn take(hub: &SharedUiHub) -> Option<UiAction> {
    hub.borrow_mut().actions.pop_front()
}

pub fn shared() -> SharedUiHub {
    Rc::new(RefCell::new(UiHub::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_then_drain_preserves_order_and_coalesces_queries() {
        let hub = shared();
        assert_eq!(take(&hub), None);
        post(&hub, UiAction::QueryChanged("f".into()));
        post(&hub, UiAction::QueryChanged("fi".into()));
        post(&hub, UiAction::Activate(0));
        assert_eq!(
            drain(&hub),
            vec![UiAction::QueryChanged("fi".into()), UiAction::Activate(0)]
        );
        assert!(drain(&hub).is_empty());
    }
}
