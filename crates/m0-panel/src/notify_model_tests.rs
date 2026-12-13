//! Unit tests for the T4.5 notification store (`notify_model.rs`).

use super::*;

fn actions(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, l)| (k.to_string(), l.to_string()))
        .collect()
}

#[test]
fn notify_stores_and_ids_increase() {
    let mut m = NotifyModel::default();
    let (id1, ev, v) = m.notify(":1.1", 0, "S1", "B1", &[], None, -1);
    assert_eq!(id1, 1);
    assert!(ev.is_empty());
    assert_eq!(v, vec![Verdict::Added]);
    let (id2, _, _) = m.notify(":1.1", 0, "S2", "B2", &[], None, -1);
    assert_eq!(id2, 2);
    assert_eq!(m.len(), 2);
}

#[test]
fn owner_replaces_same_sender_new_id_for_foreign() {
    let mut m = NotifyModel::default();
    let (id, _, _) = m.notify(":1.1", 0, "First", "B", &[], None, -1);
    let (again, _, v) = m.notify(":1.1", id, "Second", "B", &[], None, -1);
    assert_eq!(again, id);
    assert!(v.contains(&Verdict::Replaced));
    assert_eq!(m.len(), 1);
    // A different sender "replacing" gets a fresh id + verdict.
    let (fresh, _, v2) = m.notify(":1.2", id, "Foreign", "B", &[], None, -1);
    assert_ne!(fresh, id);
    assert!(v2.contains(&Verdict::ForeignReplace));
    assert_eq!(m.len(), 2);
}

#[test]
fn close_is_owner_checked() {
    let mut m = NotifyModel::default();
    let (id, _, _) = m.notify(":1.1", 0, "S", "B", &[], None, -1);
    assert_eq!(m.close(":1.2", id).0, CloseOutcome::Foreign);
    assert_eq!(m.len(), 1);
    let (outcome, ev) = m.close(":1.1", id);
    assert_eq!(outcome, CloseOutcome::Closed);
    assert_eq!(
        ev,
        Some(ModelEvent::Closed {
            id,
            reason: CloseReason::CloseCalled
        })
    );
    assert_eq!(m.close(":1.1", 99).0, CloseOutcome::Unknown);
}

#[test]
fn expiry_ticks_close_with_reason_one() {
    let mut m = NotifyModel::default();
    let (_, _, _) = m.notify(":1.1", 0, "S", "B", &[], None, 1000);
    assert!(m.tick(Duration::from_millis(999)).is_empty());
    let ev = m.tick(Duration::from_millis(50));
    assert_eq!(
        ev,
        vec![ModelEvent::Closed {
            id: 1,
            reason: CloseReason::Expired
        }]
    );
    assert!(m.is_empty());
}

#[test]
fn expire_zero_never_expires_but_caps_do() {
    let mut m = NotifyModel::default();
    let (id, _, _) = m.notify(":1.1", 0, "S", "B", &[], None, 0);
    assert!(m.tick(MAX_EXPIRE * 2).is_empty());
    assert_eq!(m.len(), 1);
    // Client-supplied huge timeout is clamped to MAX_EXPIRE.
    let (_, _, _) = m.notify(":1.1", 0, "S2", "B", &[], None, i32::MAX);
    let ev = m.tick(MAX_EXPIRE);
    assert_eq!(ev.len(), 1); // the clamped one expired
    assert_eq!(m.len(), 1); // the never-expiring one stays
    let _ = id;
}

#[test]
fn next_expiry_is_the_soonest_countdown() {
    let mut m = NotifyModel::default();
    assert_eq!(m.next_expiry(), None); // nothing to age: the ticker sleeps
    let (_, _, _) = m.notify(":1.1", 0, "S", "B", &[], None, 0); // never
    assert_eq!(m.next_expiry(), None);
    let (_, _, _) = m.notify(":1.1", 0, "S2", "B", &[], None, 5000);
    let (_, _, _) = m.notify(":1.1", 0, "S3", "B", &[], None, 2000);
    assert_eq!(m.next_expiry(), Some(Duration::from_millis(2000)));
    assert!(m.tick(Duration::from_millis(1500)).is_empty());
    assert_eq!(m.next_expiry(), Some(Duration::from_millis(500)));
    let ev = m.tick(Duration::from_millis(501));
    assert_eq!(ev.len(), 1);
    assert_eq!(m.next_expiry(), Some(Duration::from_millis(2999)));
}

#[test]
fn oversized_text_is_truncated_on_char_boundaries() {
    let mut m = NotifyModel::default();
    let body: String = "界".repeat(400); // 3-byte chars
    let (_, _, v) = m.notify(":1.1", 0, "S", &body, &[], None, -1);
    assert!(v.contains(&Verdict::Truncated));
    let n = m.view().unwrap();
    assert!(n.body.len() <= MAX_BODY_BYTES);
    // The ellipsis landed on a boundary: re-parse must not panic.
    assert_eq!(n.body.chars().last(), Some('…'));
}

#[test]
fn action_pairs_are_bounded_and_validated() {
    let mut m = NotifyModel::default();
    let many = actions(&[
        ("a", "A"),
        ("b", "B"),
        ("c", "C"),
        ("d", "D"),
        ("", "empty key is dropped"),
    ]);
    let (_, _, v) = m.notify(":1.1", 0, "S", "B", &many, None, -1);
    assert_eq!(v, vec![Verdict::ActionsDropped { kept: 3 }, Verdict::Added]);
    assert_eq!(m.view().unwrap().actions.len(), 3);
}

#[test]
fn global_cap_evicts_oldest_with_reason_four() {
    let mut m = NotifyModel::default();
    for i in 0..MAX_ACTIVE {
        let sender = format!(":1.{}", i % 2);
        let _ = m.notify(&sender, 0, &format!("S{i}"), "B", &[], None, -1);
    }
    assert_eq!(m.len(), MAX_ACTIVE);
    let (_, ev, v) = m.notify(":1.9", 0, "Newest", "B", &[], None, -1);
    assert!(v.contains(&Verdict::Evicted { id: 1 }));
    assert_eq!(
        ev,
        vec![ModelEvent::Closed {
            id: 1,
            reason: CloseReason::Unspecified
        }]
    );
    assert_eq!(m.len(), MAX_ACTIVE);
    // The newest view is the just-added one.
    assert_eq!(m.view().unwrap().summary, "Newest");
}

#[test]
fn per_sender_flood_cap_drops_without_storing() {
    let mut m = NotifyModel::default();
    for i in 0..MAX_PER_SENDER {
        let _ = m.notify(":1.7", 0, &format!("S{i}"), "B", &[], None, -1);
    }
    let (id, ev, v) = m.notify(":1.7", 0, "Fifth", "B", &[], None, -1);
    assert!(v.contains(&Verdict::RateDrop));
    assert!(ev.is_empty());
    assert_eq!(m.len(), MAX_PER_SENDER);
    // A replace never counts as flood (same slot).
    let (rid, _, v2) = m.notify(":1.7", id - 1, "Replaced", "B", &[], None, -1);
    assert_eq!(rid, id - 1);
    assert!(v2.contains(&Verdict::Replaced));
    assert_eq!(m.len(), MAX_PER_SENDER);
}

#[test]
fn invoke_emits_action_and_closes() {
    let mut m = NotifyModel::default();
    let (id, _, _) = m.notify(
        ":1.1",
        0,
        "S",
        "B",
        &actions(&[("default", "Open"), ("open", "Open2")]),
        Some("org.m0.X.desktop"),
        -1,
    );
    assert_eq!(m.desktop_entry_of(id), Some("org.m0.X.desktop"));
    // Unknown key: refused, notification stays.
    assert!(m.invoke(id, "nope").is_none());
    assert_eq!(m.len(), 1);
    let ev = m.invoke(id, "open").unwrap();
    assert_eq!(
        ev,
        (
            ModelEvent::Invoked {
                id,
                key: "open".into()
            },
            ModelEvent::Closed {
                id,
                reason: CloseReason::Dismissed
            }
        )
    );
    assert!(m.is_empty());
}

#[test]
fn dismiss_closes_with_reason_two() {
    let mut m = NotifyModel::default();
    let (id, _, _) = m.notify(":1.1", 0, "S", "B", &[], None, -1);
    assert_eq!(
        m.dismiss(id),
        Some(ModelEvent::Closed {
            id,
            reason: CloseReason::Dismissed
        })
    );
    assert_eq!(m.dismiss(id), None);
}

#[test]
fn desktop_entry_hint_is_bounded_and_kept() {
    let mut m = NotifyModel::default();
    let long = "x".repeat(300);
    let (id, _, _) = m.notify(":1.1", 0, "S", "B", &[], Some(&long), -1);
    let entry = m.desktop_entry_of(id).unwrap();
    assert!(entry.len() <= 128);
    // Empty hint is not a hint.
    let (id2, _, _) = m.notify(":1.1", 0, "S", "B", &[], Some(""), -1);
    assert_eq!(m.desktop_entry_of(id2), None);
}

#[test]
fn view_shows_newest_notification() {
    let mut m = NotifyModel::default();
    let _ = m.notify(":1.1", 0, "Old", "B", &[], None, -1);
    let _ = m.notify(":1.2", 0, "New", "B", &[], None, -1);
    assert_eq!(m.view().unwrap().summary, "New");
}

#[test]
fn dnd_suppresses_toast_view_while_keeping_history_and_unread() {
    let mut m = NotifyModel::default();
    assert!(!m.dnd());
    assert!(m.toggle_dnd());
    assert!(m.dnd());

    let (id, _, v) = m.notify(":1.1", 0, "Silent", "Stored in center", &[], None, -1);
    assert_eq!(id, 1);
    assert!(v.contains(&Verdict::Added));
    // Live toast suppressed while DND is enabled.
    assert!(m.view().is_none());
    // History & unread still recorded.
    assert_eq!(m.unread(), 1);
    assert_eq!(m.history().len(), 1);
    assert_eq!(m.history()[0].summary, "Silent");

    m.mark_read();
    assert_eq!(m.unread(), 0);
    assert_eq!(m.history().len(), 1);

    // Disabling DND reveals active (unexpired) toast again.
    assert!(!m.toggle_dnd());
    assert_eq!(m.view().unwrap().summary, "Silent");

    m.clear_history();
    assert!(m.history().is_empty());
    assert_eq!(m.unread(), 0);
}

#[test]
fn with_dnd_and_set_dnd_reflect_persisted_state() {
    let mut m = NotifyModel::with_dnd(true);
    assert!(m.dnd());
    assert!(!m.set_dnd(true), "no-op returns false");
    let _ = m.notify(":1.1", 0, "Boot", "Quiet", &[], None, -1);
    assert!(m.view().is_none());
    assert!(m.set_dnd(false), "state change returns true");
    assert!(!m.dnd());
    assert_eq!(m.view().unwrap().summary, "Boot");
}

mod render_notify {
    use crate::notify_model::NotifyView;

    fn view(summary: &str, body: &str, actions: &[(&str, &str)]) -> NotifyView {
        NotifyView {
            id: 1,
            summary: summary.into(),
            body: body.into(),
            actions: actions
                .iter()
                .map(|(k, l)| (k.to_string(), l.to_string()))
                .collect(),
        }
    }

    #[test]
    fn size_grows_with_rows_and_is_bounded() {
        let bare = crate::render::notify_size(&view("S", "", &[]));
        assert_eq!(bare.0, 360);
        let two_actions =
            crate::render::notify_size(&view("S", "body", &[("default", "D"), ("open", "O")]));
        assert_eq!(two_actions.1, bare.1 + 16 /* one body line */ + 2 * 24);
        // A huge body stays bounded to NOTIFY_MAX_BODY_LINES rows.
        let huge = crate::render::notify_size(&view("S", &"word ".repeat(500), &[]));
        assert!(huge.1 <= bare.1 + 3 * 16 + 24);
    }

    #[test]
    fn action_hit_test_splits_rows_from_dismiss_zone() {
        let v = view("S", "one line", &[("default", "D"), ("open", "O")]);
        let (_, _, y0) = crate::render::notify_layout(&v);
        assert_eq!(crate::render::notify_action_at(&v, 4.0), None);
        assert_eq!(
            crate::render::notify_action_at(&v, (y0 + 5) as f64),
            Some(0)
        );
        assert_eq!(
            crate::render::notify_action_at(&v, (y0 + 24 + 5) as f64),
            Some(1)
        );
        assert_eq!(crate::render::notify_action_at(&v, (y0 + 99) as f64), None);
    }

    #[test]
    fn paint_marks_border_and_hover_band() {
        let v = view("SUM", "body text", &[("open", "Open")]);
        let (w, h) = crate::render::notify_size(&v);
        let pal = crate::theme::from_preference(config_core::ThemePreference::Dark);
        let px = crate::render::notify_paint(w, h, &pal, &v, Some(0));
        let at = |x: u32, y: u32| {
            let o = ((y * w + x) * 4) as usize;
            [px[o + 2], px[o + 1], px[o]]
        };
        assert_eq!(at(0, 0), pal.accent);
        assert_eq!(at(w - 1, h - 1), pal.accent);
        let (_, _, y0) = crate::render::notify_layout(&v);
        assert_eq!(at(w / 2, y0 + 10), pal.accent); // hover band
        assert_eq!(at(w / 2, 5), pal.bg); // interior
    }
}
