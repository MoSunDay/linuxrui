//! The `org.freedesktop.Notifications` interface implementation
//! (T4.5): every call funnels through the bounded pure store
//! (`notify_model.rs`) and re-publishes the popup snapshot; signals are
//! emitted through the object server's emitter so both the interface
//! methods and the ticker share one object path.

use std::sync::Arc;

use zbus::blocking::Connection;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedValue;

use crate::notify_model::{CloseOutcome, ModelEvent};
use crate::notifyd::{NotifyOrigin, Shared, NOTIFY_PATH};

pub(crate) fn emit_closed(conn: &Connection, id: u32, reason: u32) -> zbus::Result<()> {
    let iface = conn
        .object_server()
        .interface::<_, NotificationsIface>(NOTIFY_PATH)?;
    let emitter = iface.signal_emitter().clone();
    zbus::block_on(emitter.notification_closed(id, reason))
}

pub(crate) fn emit_invoked(conn: &Connection, id: u32, key: &str) -> zbus::Result<()> {
    let iface = conn
        .object_server()
        .interface::<_, NotificationsIface>(NOTIFY_PATH)?;
    let emitter = iface.signal_emitter().clone();
    zbus::block_on(emitter.action_invoked(id, key))
}

pub(crate) struct NotificationsIface {
    pub(crate) shared: Arc<Shared>,
}

#[zbus::interface(interface = "org.freedesktop.Notifications")]
impl NotificationsIface {
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        #[zbus(header)] hdr: Header<'_>,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        hints: std::collections::HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> zbus::fdo::Result<u32> {
        let sender = hdr
            .sender()
            .map(|s| s.to_string())
            .unwrap_or_else(|| ":anonymous".to_string());
        let mut pairs = Vec::new();
        for pair in actions.chunks(2) {
            if pair.len() == 2 {
                pairs.push((pair[0].clone(), pair[1].clone()));
            }
        }
        let orphan = actions.len() - 2 * pairs.len();
        let desktop_entry = hints.get("desktop-entry").and_then(|v| match &**v {
            zbus::zvariant::Value::Str(s) => Some(s.as_str().to_string()),
            _ => None,
        });
        {
            let mut origins = self.shared.origins.lock().unwrap();
            if origins.len() >= 32 {
                origins.remove(0);
            }
            origins.push(NotifyOrigin {
                app_name: app_name.to_string(),
                app_icon: app_icon.to_string(),
                desktop_entry: desktop_entry.clone(),
            });
        }
        let ((id, events, verdicts), aged_out) = self.shared.with_model(|m| {
            m.notify(
                &sender,
                replaces_id,
                summary,
                body,
                &pairs,
                desktop_entry.as_deref(),
                expire_timeout,
            )
        });
        self.shared.publish();
        self.shared.verdict_tokens(id, &verdicts);
        if orphan > 0 {
            self.shared.say(format!(
                "NOTIFY_ACTIONS_DROPPED id={id} kept={} orphan={orphan}",
                pairs.len()
            ));
        }
        // Countdowns that expired while this call queued behind the model
        // lock close here too (same token, signal and thread as the
        // ticker would have used).
        for (cid, reason) in aged_out {
            self.shared.say(format!("NOTIFY_EXPIRED id={cid}"));
            let _ = emitter.notification_closed(cid, reason.reason()).await;
        }
        for ev in events {
            let ModelEvent::Closed { id: cid, reason } = ev else {
                continue;
            };
            let _ = emitter.notification_closed(cid, reason.reason()).await;
        }
        Ok(id)
    }

    async fn close_notification(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        #[zbus(header)] hdr: Header<'_>,
        id: u32,
    ) -> zbus::fdo::Result<()> {
        let sender = hdr
            .sender()
            .map(|s| s.to_string())
            .unwrap_or_else(|| ":anonymous".to_string());
        let ((outcome, event), aged_out) = self.shared.with_model(|m| m.close(&sender, id));
        let had_aged = !aged_out.is_empty();
        for (cid, reason) in aged_out {
            self.shared.say(format!("NOTIFY_EXPIRED id={cid}"));
            let _ = emitter.notification_closed(cid, reason.reason()).await;
        }
        if outcome == CloseOutcome::Closed || had_aged {
            self.shared.publish();
        }
        match outcome {
            CloseOutcome::Closed => {
                self.shared.say(format!("NOTIFY_CLOSED id={id}"));
                if let Some(ModelEvent::Closed { reason, .. }) = event {
                    let _ = emitter.notification_closed(id, reason.reason()).await;
                }
            }
            CloseOutcome::Foreign => {
                self.shared
                    .say(format!("NOTIFY_CLOSE_REJECTED id={id} sender={sender}"));
            }
            CloseOutcome::Unknown => {}
        }
        Ok(())
    }

    fn get_capabilities(&self) -> Vec<String> {
        vec!["actions".to_string(), "body".to_string()]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "m0-notifyd".to_string(),
            "linuxrui".to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
            "1.2".to_string(),
        )
    }

    #[zbus(signal)]
    async fn notification_closed(
        _emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        _emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;
}
