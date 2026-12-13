//! T4.5 pure notification store (plan §6.5, §9.3 notification rows).
//!
//! Contract: the shell owns `org.freedesktop.Notifications` and shows a
//! **bounded** popup. Untrusted input is bounded here, in one place —
//! summary/body are truncated, invalid or excess actions dropped, the
//! queue has a global and a per-sender cap — and **senders can only
//! replace/close their own notifications** (§9.3 "sender 只能
//! replace/close/触发自己的通知"). No clocks, no sockets: time enters
//! as `tick(dt)`, ownership as sender strings (unique bus names).
//!
//! The bus glue (`notifyd.rs`) owns one instance behind a mutex and
//! maps events/verdicts to D-Bus signals and log-stable tokens.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Popup + store bounds (§9.3 notification row: truncate / drop / drop).
pub const MAX_SUMMARY_BYTES: usize = 160;
pub const MAX_BODY_BYTES: usize = 640;
/// Maximum recent notifications kept in Notification Center history.
pub const MAX_HISTORY: usize = 20;
/// Maximum action pairs kept (bounded popup rows).
pub const MAX_ACTIONS: usize = 3;
/// Maximum simultaneously active notifications (global queue cap).
pub const MAX_ACTIVE: usize = 8;
/// Maximum simultaneously active notifications per sender (flood bound).
pub const MAX_PER_SENDER: usize = 4;
/// `expire_timeout == -1` maps to this default.
pub const DEFAULT_EXPIRE: Duration = Duration::from_secs(5);
/// Client-provided timeouts are clamped ("有界 popup"); `0` = never.
pub const MAX_EXPIRE: Duration = Duration::from_secs(60);
/// Byte cap per action key / label.
pub const MAX_KEY_BYTES: usize = 64;
pub const MAX_LABEL_BYTES: usize = 96;

// Popup layout (shared by render.rs and the T4.5 harness audits).
pub const NOTIFY_W: u32 = 360;
pub const NOTIFY_PAD_V: u32 = 10;
pub const NOTIFY_PAD_H: u32 = 12;
pub const NOTIFY_SUMMARY_H: u32 = 26;
pub const NOTIFY_GAP: u32 = 6;
pub const NOTIFY_BODY_LINE_H: u32 = 16;
pub const NOTIFY_ACTION_H: u32 = 24;
pub const NOTIFY_MAX_BODY_LINES: u32 = 3;

/// Spec close reasons (notification-spec §"Signals").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// Expired.
    Expired = 1,
    /// Dismissed by the user.
    Dismissed = 2,
    /// `CloseNotification` called.
    CloseCalled = 3,
    /// Unspecified/other (queue eviction).
    Unspecified = 4,
}

impl CloseReason {
    pub fn reason(self) -> u32 {
        self as u32
    }
}

/// One stored notification; every string already bounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: u32,
    /// Unique bus name of the sender (ownership checks).
    pub sender: String,
    pub summary: String,
    pub body: String,
    /// (key, label) pairs; `default` is the activation key.
    pub actions: Vec<(String, String)>,
    /// `hints["desktop-entry"]` — drives action→app activation.
    pub desktop_entry: Option<String>,
    /// `None` = never expires.
    pub remaining: Option<Duration>,
}

/// Renderable snapshot of the newest notification (drives the popup).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyView {
    pub id: u32,
    pub summary: String,
    pub body: String,
    pub actions: Vec<(String, String)>,
}

/// One retained Notification Center history entry (survives toast expiry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryItem {
    pub id: u32,
    pub summary: String,
    pub body: String,
    pub timestamp_secs: u64,
}

/// Outward model events the caller maps to D-Bus signals / tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelEvent {
    Closed { id: u32, reason: CloseReason },
    Invoked { id: u32, key: String },
}

/// Diagnosable verdicts of one `notify` call (log tokens).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Added,
    Replaced,
    /// `replaces_id` exists but belongs to another sender: a fresh id was
    /// returned and a new notification stored (§9.3 sender ownership).
    ForeignReplace,
    Truncated,
    ActionsDropped {
        kept: usize,
    },
    /// Oldest notification evicted to respect `MAX_ACTIVE`.
    Evicted {
        id: u32,
    },
    /// Per-sender flood cap hit: nothing stored.
    RateDrop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOutcome {
    Closed,
    /// The id exists but belongs to another sender.
    Foreign,
    /// Unknown id: ignored per spec.
    Unknown,
}

/// Char-boundary-safe byte truncation with an ellipsis marker. The
/// result never exceeds `max_bytes` (the ellipsis counts).
fn truncate(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_string(), false);
    }
    let mut cut = max_bytes.saturating_sub("…".len());
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    (format!("{}…", &text[..cut]), true)
}

/// The bounded store. `next_id` never repeats an id within a process.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct NotifyModel {
    next_id: u32,
    /// Newest last.
    items: Vec<Notification>,
    /// Bounded notification history (newest first).
    history: Vec<HistoryItem>,
    /// Unread count since Notification Center was last opened.
    unread: usize,
    /// Do-Not-Disturb: records into history without showing live toast popups.
    dnd: bool,
}

impl NotifyModel {
    /// Construct an empty notification store seeded with a persisted DND state.
    pub fn with_dnd(dnd: bool) -> Self {
        Self {
            dnd,
            ..Self::default()
        }
    }

    /// Store one notification (already-bounded copies in, verdicts out).
    /// Returns the reply id, closed events (evictions) and verdicts.
    #[allow(clippy::too_many_arguments)]
    pub fn notify(
        &mut self,
        sender: &str,
        replaces_id: u32,
        summary: &str,
        body: &str,
        actions: &[(String, String)],
        desktop_entry: Option<&str>,
        expire_timeout: i32,
    ) -> (u32, Vec<ModelEvent>, Vec<Verdict>) {
        let mut verdicts = Vec::new();
        // Replace-or-new under sender ownership.
        let replaced = self
            .items
            .iter()
            .position(|n| n.id == replaces_id && replaces_id != 0 && n.sender == sender);
        let id = match replaced {
            Some(i) => {
                verdicts.push(Verdict::Replaced);
                self.items[i].id
            }
            None => {
                if replaces_id != 0 {
                    // Unknown *or* foreign: a fresh notification either
                    // way; the verdict says which (harness token).
                    if self.items.iter().any(|n| n.id == replaces_id) {
                        verdicts.push(Verdict::ForeignReplace);
                    }
                }
                self.next_id += 1;
                self.next_id
            }
        };
        // Bound the untrusted text.
        let (summary, s_trunc) = truncate(summary, MAX_SUMMARY_BYTES);
        let (body, b_trunc) = truncate(body, MAX_BODY_BYTES);
        if s_trunc || b_trunc {
            verdicts.push(Verdict::Truncated);
        }
        // Actions: pairs only, bounded counts and lengths.
        let mut kept_actions = Vec::new();
        let mut dropped = 0usize;
        for (k, l) in actions {
            if kept_actions.len() == MAX_ACTIONS {
                dropped += 1;
                continue;
            }
            if k.is_empty() || k.len() > MAX_KEY_BYTES {
                dropped += 1;
                continue;
            }
            let (l, l_trunc) = truncate(l, MAX_LABEL_BYTES);
            if l_trunc {
                verdicts.push(Verdict::Truncated);
            }
            kept_actions.push((k.clone(), l));
        }
        if dropped > 0 {
            verdicts.push(Verdict::ActionsDropped {
                kept: kept_actions.len(),
            });
        }
        // Expire semantics: -1 default, 0 never, else clamped.
        let remaining = match expire_timeout {
            i32::MIN..=-1 => Some(DEFAULT_EXPIRE),
            0 => None,
            1.. => Some(Duration::from_millis(expire_timeout as u64).min(MAX_EXPIRE)),
        };
        let entry = desktop_entry
            .filter(|e| !e.is_empty())
            .map(|e| truncate(e, 128).0);
        let notification = Notification {
            id,
            sender: sender.to_string(),
            summary,
            body,
            actions: kept_actions,
            desktop_entry: entry,
            remaining,
        };
        // Per-sender flood cap first: never stored at all.
        let sender_active = self.items.iter().filter(|n| n.sender == sender).count();
        if sender_active >= MAX_PER_SENDER && replaced.is_none() {
            verdicts.push(Verdict::RateDrop);
            return (id, Vec::new(), verdicts);
        }
        let hist_entry = HistoryItem {
            id,
            summary: notification.summary.clone(),
            body: notification.body.clone(),
            timestamp_secs: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        };
        match replaced {
            Some(i) => {
                self.items[i] = notification;
                if let Some(h) = self.history.iter_mut().find(|h| h.id == id) {
                    *h = hist_entry;
                } else {
                    self.history.insert(0, hist_entry);
                }
            }
            None => {
                verdicts.push(Verdict::Added);
                self.items.push(notification);
                self.history.insert(0, hist_entry);
                self.unread = self.unread.saturating_add(1).min(99);
            }
        }
        if self.history.len() > MAX_HISTORY {
            self.history.truncate(MAX_HISTORY);
        }
        // Global cap: evict oldest with a diagnosable close.
        let mut events = Vec::new();
        while self.items.len() > MAX_ACTIVE {
            let oldest = self.items.remove(0);
            verdicts.push(Verdict::Evicted { id: oldest.id });
            events.push(ModelEvent::Closed {
                id: oldest.id,
                reason: CloseReason::Unspecified,
            });
        }
        (id, events, verdicts)
    }

    /// `CloseNotification`: only the owner may close (§9.3).
    pub fn close(&mut self, sender: &str, id: u32) -> (CloseOutcome, Option<ModelEvent>) {
        match self.items.iter().position(|n| n.id == id) {
            Some(i) if self.items[i].sender == sender => {
                self.items.remove(i);
                (
                    CloseOutcome::Closed,
                    Some(ModelEvent::Closed {
                        id,
                        reason: CloseReason::CloseCalled,
                    }),
                )
            }
            Some(_) => (CloseOutcome::Foreign, None),
            None => (CloseOutcome::Unknown, None),
        }
    }

    /// Advance every countdown; expired notifications leave with reason 1.
    pub fn tick(&mut self, dt: Duration) -> Vec<ModelEvent> {
        let mut expired = Vec::new();
        self.items.retain_mut(|n| {
            if let Some(r) = n.remaining.as_mut() {
                *r = r.saturating_sub(dt);
                if r.is_zero() {
                    expired.push(ModelEvent::Closed {
                        id: n.id,
                        reason: CloseReason::Expired,
                    });
                    return false;
                }
            }
            true
        });
        expired
    }

    /// User dismissed the popup (reason 2).
    pub fn dismiss(&mut self, id: u32) -> Option<ModelEvent> {
        self.items
            .iter()
            .position(|n| n.id == id)
            .map(|i| self.items.remove(i))
            .map(|_| ModelEvent::Closed {
                id,
                reason: CloseReason::Dismissed,
            })
    }

    /// User invoked an action row: `ActionInvoked`, then closed (reason 2,
    /// notifyd convention — an acted-on notification is done).
    pub fn invoke(&mut self, id: u32, key: &str) -> Option<(ModelEvent, ModelEvent)> {
        let i = self.items.iter().position(|n| n.id == id)?;
        if self.items[i].actions.iter().any(|(k, _)| k == key) {
            self.items.remove(i);
            Some((
                ModelEvent::Invoked {
                    id,
                    key: key.to_string(),
                },
                ModelEvent::Closed {
                    id,
                    reason: CloseReason::Dismissed,
                },
            ))
        } else {
            None
        }
    }

    /// The entry the `default` action should activate, if any.
    pub fn desktop_entry_of(&self, id: u32) -> Option<&str> {
        self.items
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.desktop_entry.as_deref())
    }

    /// Newest notification as a popup snapshot (suppressed when Do-Not-Disturb is on).
    pub fn view(&self) -> Option<NotifyView> {
        if self.dnd {
            return None;
        }
        self.items.last().map(|n| NotifyView {
            id: n.id,
            summary: n.summary.clone(),
            body: n.body.clone(),
            actions: n.actions.clone(),
        })
    }

    pub fn dnd(&self) -> bool {
        self.dnd
    }

    /// Set Do-Not-Disturb explicitly; returns true when the state changed.
    pub fn set_dnd(&mut self, dnd: bool) -> bool {
        if self.dnd == dnd {
            return false;
        }
        self.dnd = dnd;
        true
    }

    pub fn toggle_dnd(&mut self) -> bool {
        self.dnd = !self.dnd;
        self.dnd
    }

    pub fn history(&self) -> &[HistoryItem] {
        &self.history
    }

    pub fn unread(&self) -> usize {
        self.unread
    }

    pub fn mark_read(&mut self) {
        self.unread = 0;
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.unread = 0;
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Soonest countdown in the store; `None` when nothing expires (the
    /// ticker then sleeps until the next model change instead of polling).
    pub fn next_expiry(&self) -> Option<Duration> {
        self.items.iter().filter_map(|n| n.remaining).min()
    }

    #[allow(
        dead_code,
        reason = "unit-test symmetry with len(); busy() drives the loop"
    )]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
#[cfg(test)]
#[path = "notify_model_tests.rs"]
mod tests;
