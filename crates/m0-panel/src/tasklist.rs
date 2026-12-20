//! wlr-foreign-toplevel tasklist adapter (T4.2, plan §4 row "tasklist").
//!
//! Plan contract: M2 ships the wlr adapter only — a compositor without
//! `zwlr_foreign_toplevel_management_v1` gets a *hidden* tasklist plus a
//! one-line diagnosis, never a fake generic window list. The pure model
//! (`ToplevelModel`) is wayland-free and unit-tested; `TasklistState` is
//! the protocol adapter, and the `Dispatch` impls feed it from the panel
//! queue. Chip text is sanitized to the panel's bitmap-font subset
//! (see `render`).

use std::collections::HashMap;

use wayland_client::backend::ObjectId;
use wayland_client::globals::GlobalList;
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    Event as HandleEvent, ZwlrForeignToplevelHandleV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self, Event as MgrEvent, ZwlrForeignToplevelManagerV1,
};

use crate::render;
use crate::state::PanelState;

/// One compositor toplevel as the tasklist sees it (wayland-free).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Toplevel {
    pub title: String,
    pub app_id: String,
    pub activated: bool,
    pub minimized: bool,
    /// Distinct output_enter minus output_leave events; 0 = shown on no
    /// output, so the chip hides without dropping the model entry.
    pub outputs: u32,
}

/// Longest chip text before truncation (keeps N windows from starving the
/// bar; render drops whole chips that no longer fit anyway).
pub const CHIP_MAX_CHARS: usize = 14;

/// Map a title/app_id string to a chip the 5x7 subset font can draw:
/// uppercase, unsupported glyphs dropped, truncated with '-'.
pub fn chip_text(app_id: &str, title: &str) -> String {
    let base = if !app_id.is_empty() { app_id } else { title };
    let mut out: String = base
        .chars()
        .map(|c| c.to_ascii_uppercase())
        .filter(|c| render::text_width(&c.to_string(), render::SCALE).is_some())
        .collect();
    if out.chars().count() > CHIP_MAX_CHARS {
        out = out.chars().take(CHIP_MAX_CHARS - 1).collect();
        out.push('-');
    }
    if out.is_empty() {
        out.push('?');
    }
    out
}

/// Rich tasklist item for the frosted-glass CJK bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskItem {
    pub id: u64,
    pub title: String,
    pub app_id: String,
    pub activated: bool,
    pub minimized: bool,
}

impl TaskItem {
    /// Human-readable display label (title preferred when non-empty, else app_id).
    #[allow(dead_code, reason = "retained for tooltip / accessibility parity")]
    pub fn display_label(&self) -> &str {
        if !self.title.trim().is_empty() {
            self.title.trim()
        } else if !self.app_id.trim().is_empty() {
            self.app_id.trim()
        } else {
            "Window"
        }
    }
}

/// True when a toplevel belongs to a background/system/helper process rather than
/// a user-launched desktop application.
pub fn is_system_task(app_id: &str, title: &str) -> bool {
    let app = app_id.trim().to_ascii_lowercase();
    let ttl = title.trim().to_ascii_lowercase();
    if app.is_empty() && ttl.is_empty() {
        return true;
    }
    let prefixes = [
        "polkit",
        "fcitx",
        "ibus",
        "nm-applet",
        "blueman-applet",
        "blueman-tray",
        "update-notifier",
        "xdg-desktop-portal",
        "pinentry",
        "gcr-prompter",
        "xfce4-",
        "xfdesktop",
        "m0-panel",
        "m0-launcher",
        "m0-xconsoler",
        "xconsoler",
        "xconsoler-dismiss",
        "xcbar",
        "at-spi",
        "system-config-printer",
        "org.freedesktop.policykit",
        "org.freedesktop.notifications",
    ];
    prefixes
        .iter()
        .any(|p| app.starts_with(p) || ttl.starts_with(p))
        || app == "applet.py"
}

/// Filter out OS/system background processes while preserving one taskbar entry
/// per open user application window (XFCE-style window buttons).
pub fn filter_user_windows(tasks: &[TaskItem]) -> Vec<&TaskItem> {
    tasks
        .iter()
        .filter(|t| !is_system_task(&t.app_id, &t.title))
        .collect()
}

impl Toplevel {
    /// Chip label: app_id wins, title falls back, '?' when both are empty.
    #[allow(dead_code, reason = "legacy ASCII chip kept for unit tests")]
    pub fn chip(&self) -> String {
        chip_text(&self.app_id, &self.title)
    }
    /// A chip is drawn only for toplevels currently on some output.
    pub fn visible(&self) -> bool {
        self.outputs > 0
    }
}

/// Pure, wayland-free tasklist model. Insertion order = compositor
/// announcement order; stable across title/state churn.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToplevelModel {
    entries: Vec<(u64, Toplevel)>,
    next_id: u64,
}

/// State bitmask values from the protocol's `state` enum.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "documents the full protocol enum")
)]
pub const STATE_MAXIMIZED: u32 = 0;
pub const STATE_MINIMIZED: u32 = 1;
pub const STATE_ACTIVATED: u32 = 2;
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "documents the full protocol enum")
)]
pub const STATE_FULLSCREEN: u32 = 3;

impl ToplevelModel {
    pub fn add_new(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.entries.push((id, Toplevel::default()));
        id
    }

    fn slot(&mut self, id: u64) -> Option<&mut Toplevel> {
        self.entries
            .iter_mut()
            .find(|(i, _)| *i == id)
            .map(|(_, t)| t)
    }

    pub fn set_title(&mut self, id: u64, title: String) {
        if let Some(t) = self.slot(id) {
            t.title = title;
        }
    }

    pub fn set_app_id(&mut self, id: u64, app_id: String) {
        if let Some(t) = self.slot(id) {
            t.app_id = app_id;
        }
    }

    /// Replace the state set from a packed little-endian u32 array;
    /// returns the parsed values (adapter logs, tests assert).
    pub fn set_states_packed(&mut self, id: u64, packed: &[u8]) -> Vec<u32> {
        let states: Vec<u32> = packed
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        self.set_states(id, &states);
        states
    }

    pub fn set_states(&mut self, id: u64, states: &[u32]) {
        if let Some(t) = self.slot(id) {
            t.activated = states.contains(&STATE_ACTIVATED);
            t.minimized = states.contains(&STATE_MINIMIZED);
        }
    }

    pub fn output_delta(&mut self, id: u64, delta: i32) {
        if let Some(t) = self.slot(id) {
            t.outputs = (t.outputs as i64 + delta as i64).clamp(0, u32::MAX as i64) as u32;
        }
    }

    pub fn remove(&mut self, id: u64) -> Option<Toplevel> {
        let idx = self.entries.iter().position(|(i, _)| *i == id)?;
        Some(self.entries.remove(idx).1)
    }

    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used by tests; the bar renders via chips()")
    )]
    pub fn get(&self, id: u64) -> Option<&Toplevel> {
        self.entries.iter().find(|(i, _)| *i == id).map(|(_, t)| t)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// (chip, activated) pairs for every *visible* toplevel, in order.
    #[allow(dead_code, reason = "legacy ASCII chip list kept for unit tests")]
    pub fn chips(&self) -> Vec<(String, bool)> {
        self.entries
            .iter()
            .filter(|(_, t)| t.visible())
            .map(|(_, t)| (t.chip(), t.activated))
            .collect()
    }

    /// Rich items for every visible (or minimized) toplevel, in order.
    pub fn items(&self) -> Vec<TaskItem> {
        self.entries
            .iter()
            .filter(|(_, t)| t.visible() || t.minimized)
            .map(|(id, t)| TaskItem {
                id: *id,
                title: t.title.clone(),
                app_id: t.app_id.clone(),
                activated: t.activated,
                minimized: t.minimized,
            })
            .collect()
    }
}

/// Why the tasklist is not shown. Tokens are log-stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disabled {
    /// The compositor does not advertise the manager global.
    NoProtocol,
    /// The manager was destroyed mid-session (compositor finished it).
    Finished,
}

impl Disabled {
    pub fn token(self) -> &'static str {
        match self {
            Disabled::NoProtocol => "no-protocol",
            Disabled::Finished => "finished",
        }
    }
}

/// Protocol-facing adapter state owned by [`PanelState`].
#[derive(Debug)]
pub struct TasklistState {
    disabled: Option<Disabled>,
    model: ToplevelModel,
    #[allow(
        dead_code,
        reason = "kept alive for the object lifetime; stop() is M3 scope"
    )]
    manager: Option<ZwlrForeignToplevelManagerV1>,
    // Read by the dispatch callbacks below (trait impls the dead-code
    // lint cannot see through, same as `manager`).
    #[allow(dead_code, reason = "kept alive for the handle's lifetime")]
    handles: HashMap<ObjectId, (u64, ZwlrForeignToplevelHandleV1)>,
    /// Log lines the main loop drains once per tick.
    pending: Vec<String>,
    last_logged_len: usize,
    dirty: bool,
}

impl TasklistState {
    /// Bind the manager global, or come back Disabled with the diagnosis
    /// already queued. Called once from `PanelState::new`.
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<PanelState>) -> Self {
        let mut me = Self {
            disabled: None,
            model: ToplevelModel::default(),
            manager: None,
            handles: HashMap::new(),
            pending: Vec::new(),
            last_logged_len: usize::MAX,
            dirty: true,
        };
        match globals.bind::<ZwlrForeignToplevelManagerV1, PanelState, ()>(qh, 1..=3, ()) {
            Ok(manager) => {
                me.manager = Some(manager);
                me.pending.push("TASKLIST_OK n=0".to_string());
                me.last_logged_len = 0;
            }
            Err(_) => {
                me.disabled = Some(Disabled::NoProtocol);
                me.pending.push(format!(
                    "TASKLIST_DISABLED reason={}",
                    Disabled::NoProtocol.token()
                ));
            }
        }
        me
    }

    #[allow(dead_code, reason = "legacy ASCII chip list kept for unit tests")]
    pub fn chips(&self) -> Vec<(String, bool)> {
        if self.disabled.is_some() {
            Vec::new()
        } else {
            self.model.chips()
        }
    }

    /// Rich task items (full Unicode/CJK titles + app_id + minimized state).
    pub fn items(&self) -> Vec<TaskItem> {
        if self.disabled.is_some() {
            Vec::new()
        } else {
            self.model.items()
        }
    }

    /// Activate (focus/unminimize) or minimize the clicked tasklist window.
    pub fn click_window(&self, id: u64, seat: &wayland_client::protocol::wl_seat::WlSeat) -> bool {
        let Some((_, handle)) = self.handles.values().find(|(entry_id, _)| *entry_id == id) else {
            return false;
        };
        let Some(entry) = self.model.get(id) else {
            return false;
        };
        if entry.minimized {
            handle.unset_minimized();
            handle.activate(seat);
        } else if entry.activated {
            handle.set_minimized();
        } else {
            handle.activate(seat);
        }
        true
    }

    /// Drain queued diagnostics; count changes collapse into one line.
    pub fn take_log(&mut self) -> Vec<String> {
        let n = self.model.len();
        if self.disabled.is_none()
            && self.last_logged_len != usize::MAX
            && n != self.last_logged_len
        {
            self.pending.push(format!("TASKLIST_CHANGED n={n}"));
            self.last_logged_len = n;
        }
        std::mem::take(&mut self.pending)
    }

    /// Return `true` once after any committed toplevel change (`Done`/`Closed`).
    pub fn take_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.dirty, false)
    }

    // Both callbacks run from the Dispatch impls below; the dead-code
    // lint cannot see through the trait-object call sites.
    #[allow(dead_code)]
    fn on_manager_event(&mut self, _mgr: &ZwlrForeignToplevelManagerV1, event: MgrEvent) -> bool {
        match event {
            MgrEvent::Toplevel { toplevel } => {
                let id = self.model.add_new();
                self.handles.insert(toplevel.id(), (id, toplevel));
                false
            }
            MgrEvent::Finished => {
                self.disabled = Some(Disabled::Finished);
                self.manager = None;
                self.pending.push(format!(
                    "TASKLIST_DISABLED reason={}",
                    Disabled::Finished.token()
                ));
                self.dirty = true;
                true
            }
            _ => false,
        }
    }

    #[allow(dead_code)]
    fn on_handle_event(
        &mut self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: HandleEvent,
    ) -> bool {
        let Some(id) = self.handles.get(&handle.id()).map(|(id, _)| *id) else {
            return false; // events for an already-closed handle: model dropped it
        };
        match event {
            HandleEvent::Title { title } => {
                self.model.set_title(id, title);
                false
            }
            HandleEvent::AppId { app_id } => {
                self.model.set_app_id(id, app_id);
                false
            }
            HandleEvent::State { state } => {
                self.model.set_states_packed(id, &state);
                false
            }
            HandleEvent::OutputEnter { .. } => {
                self.model.output_delta(id, 1);
                false
            }
            HandleEvent::OutputLeave { .. } => {
                self.model.output_delta(id, -1);
                false
            }
            HandleEvent::Done => {
                self.dirty = true;
                true
            }
            HandleEvent::Closed => {
                self.model.remove(id);
                if let Some((_, proxy)) = self.handles.remove(&handle.id()) {
                    proxy.destroy();
                }
                self.dirty = true;
                true
            }
            _ => false, // `parent` (v3) and anything newer: not needed for a bar
        }
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for PanelState {
    fn event(
        state: &mut Self,
        mgr: &ZwlrForeignToplevelManagerV1,
        event: MgrEvent,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.tasklist.on_manager_event(mgr, event) {
            state.dirty = true;
        }
    }

    // The server creates handle objects inside the `toplevel` event; the
    // queue needs their type + udata before the event reaches `event()`.
    event_created_child!(PanelState, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE =>
            (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for PanelState {
    fn event(
        state: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: HandleEvent,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.tasklist.on_handle_event(handle, event) {
            state.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chip_prefers_app_id_then_title_then_placeholder() {
        assert_eq!(chip_text("org.m0.TaskWin", "some title"), "ORG.M0.TASKWIN");
        assert_eq!(chip_text("", "Terminal"), "TERMINAL");
        assert_eq!(chip_text("", ""), "?");
        assert_eq!(chip_text("中文", ""), "?", "unsupported glyphs all dropped");
    }

    #[test]
    fn chip_truncates_with_dash() {
        let long = "A".repeat(40);
        let chip = chip_text(&long, "");
        assert_eq!(chip.chars().count(), CHIP_MAX_CHARS);
        assert!(chip.ends_with('-'));
    }

    #[test]
    fn model_tracks_lifecycle_in_order() {
        let mut m = ToplevelModel::default();
        let a = m.add_new();
        let b = m.add_new();
        m.set_app_id(b, "b.app".into());
        m.set_title(a, "Window A".into());
        m.set_states(a, &[STATE_ACTIVATED]);
        // No output_enter yet -> hidden chips, entries kept.
        assert_eq!(m.get(b).unwrap().app_id, "b.app");
        assert!(m.chips().is_empty());
        m.output_delta(a, 1);
        m.output_delta(b, 2);
        assert_eq!(m.len(), 2);
        let chips = m.chips();
        assert_eq!(chips.len(), 2);
        assert_eq!(chips[0], ("WINDOW A".to_string(), true));
        assert_eq!(chips[1], ("B.APP".to_string(), false));
        assert!(m.remove(a).is_some());
        assert_eq!(m.len(), 1);
        assert_eq!(m.chips(), vec![("B.APP".to_string(), false)]);
    }

    #[test]
    fn packed_state_parses_little_endian_u32() {
        let mut m = ToplevelModel::default();
        let id = m.add_new();
        // activated(2) + minimized(1) packed LE.
        let packed: [u8; 8] = [1, 0, 0, 0, 2, 0, 0, 0];
        let parsed = m.set_states_packed(id, &packed);
        assert_eq!(parsed, vec![1, 2]);
        let t = m.get(id).unwrap();
        assert!(t.activated && t.minimized);
    }

    #[test]
    fn output_count_never_goes_negative() {
        let mut m = ToplevelModel::default();
        let id = m.add_new();
        m.output_delta(id, -5);
        assert_eq!(m.get(id).unwrap().outputs, 0);
        m.output_delta(id, 1);
        assert_eq!(m.get(id).unwrap().outputs, 1);
    }

    #[test]
    fn unknown_ids_are_ignored() {
        let mut m = ToplevelModel::default();
        m.set_title(99, "x".into());
        m.set_states(99, &[STATE_FULLSCREEN]);
        m.output_delta(99, 1);
        assert!(m.remove(99).is_none());
        assert_eq!(m.len(), 0);
    }

    #[test]
    fn state_constants_match_the_protocol() {
        assert_eq!(STATE_MAXIMIZED, 0);
        assert_eq!(STATE_MINIMIZED, 1);
        assert_eq!(STATE_ACTIVATED, 2);
        assert_eq!(STATE_FULLSCREEN, 3);
    }

    #[test]
    fn disabled_tokens_are_log_stable() {
        assert_eq!(Disabled::NoProtocol.token(), "no-protocol");
        assert_eq!(Disabled::Finished.token(), "finished");
    }

    #[test]
    fn user_window_filter_keeps_one_entry_per_window_and_drops_system_procs() {
        let mk = |id: u64, app_id: &str, title: &str, activated: bool| TaskItem {
            id,
            app_id: app_id.into(),
            title: title.into(),
            activated,
            minimized: false,
        };
        let tasks = vec![
            mk(1, "polkit-gnome-authentication-agent-1", "Auth", false),
            mk(2, "google-chrome", "Tab 1", true),
            mk(3, "Google-chrome", "Tab 2", false),
            mk(4, "nm-applet", "Network", false),
            mk(5, "pcmanfm", "linuxrui", false),
            mk(6, "xconsoler", "xconsoler", false),
            mk(7, "fcitx", "fcitx", false),
            mk(8, "m0-xconsoler", "m0-xconsoler", true),
            mk(9, "xconsoler-dismiss", "", false),
            mk(10, "xcbar", "xcbar", false),
        ];
        let wins = filter_user_windows(&tasks);
        assert_eq!(wins.len(), 3);
        assert_eq!(wins[0].id, 2);
        assert_eq!(wins[1].id, 3);
        assert_eq!(wins[2].id, 5);
    }
}
