//! Pure app-identity matching and latched-attention helpers for SNI tray items.
//!
//! Many Linux chat apps (notably WeChat 4.x Qt) only flash their SNI icon a
//! couple of times or briefly emit a desktop notification on new messages.
//! This module matches SNI items against Wayland toplevel windows and desktop
//! notification metadata so `m0-panel` can keep blinking the tray icon until
//! the user actually opens/activates the app window or clicks the tray icon.

/// Canonical application key for well-known chat/tray apps whose localized
/// titles, `.desktop` IDs, X11 classes, and SNI IDs differ across protocols.
pub(crate) fn canonical_app_key(raw: &str) -> Option<&'static str> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    let s = s.strip_suffix(".desktop").unwrap_or(&s);
    let tail = s.rsplit(['.', '/']).next().unwrap_or(s);
    match tail {
        "wechat" | "wechatappex" | "wechatappex.real" | "xwechat" | "weixin" | "微信" => {
            Some("wechat")
        }
        "qq" | "linuxqq" => Some("qq"),
        "telegram" | "telegramdesktop" | "telegram-desktop" => Some("telegram"),
        "dingtalk" | "com.alibabainc.dingtalk" | "钉钉" => Some("dingtalk"),
        "feishu" | "lark" | "bytedance-feishu" | "飞书" => Some("feishu"),
        "slack" => Some("slack"),
        "discord" => Some("discord"),
        "copyq" | "copyq_copyq" => Some("copyq"),
        _ => {
            if s.contains("wechat") || s.contains("微信") {
                Some("wechat")
            } else if s.contains("telegram") {
                Some("telegram")
            } else if s.contains("dingtalk") || s.contains("钉钉") {
                Some("dingtalk")
            } else if s.contains("feishu") || s.contains("飞书") {
                Some("feishu")
            } else {
                None
            }
        }
    }
}

fn normalized_tokens(raw: &str) -> Vec<String> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return Vec::new();
    }
    let stripped = lower.strip_suffix(".desktop").unwrap_or(&lower);
    let mut out = vec![stripped.to_string()];
    if let Some(tail) = stripped.rsplit(['.', '/']).next() {
        if !tail.is_empty() && tail != stripped {
            out.push(tail.to_string());
        }
    }
    if let Some((head, _)) = stripped.split_once('_') {
        if head.len() >= 3 && head != stripped {
            out.push(head.to_string());
        }
    }
    out
}

/// True when any candidate identifier from an SNI item (`id`, `title`) matches
/// any candidate identifier from a toplevel window (`app_id`, `title`) or
/// desktop notification (`app_name`, `app_icon`, `desktop_entry`).
pub(crate) fn app_identifiers_match(lhs: &[&str], rhs: &[&str]) -> bool {
    let lhs_canon = lhs.iter().find_map(|s| canonical_app_key(s));
    let rhs_canon = rhs.iter().find_map(|s| canonical_app_key(s));
    if let (Some(a), Some(b)) = (lhs_canon, rhs_canon) {
        return a == b;
    }
    let lhs_tokens: Vec<String> = lhs.iter().flat_map(|s| normalized_tokens(s)).collect();
    let rhs_tokens: Vec<String> = rhs.iter().flat_map(|s| normalized_tokens(s)).collect();
    lhs_tokens
        .iter()
        .any(|a| a.len() >= 3 && rhs_tokens.iter().any(|b| a == b))
}

/// Monotonic millisecond timestamp (process-relative) for pure oscillation & grace checks.
pub(crate) fn now_ms() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let origin = EPOCH.get_or_init(Instant::now);
    origin.elapsed().as_millis() as u64
}

/// Cooldown window after a user clears attention (clicking tray or focusing window)
/// so a trailing `NewIcon` cleanup frame does not immediately re-latch blinking.
pub(crate) const CLEAR_GRACE_MS: u64 = 1_200;

/// Maximum gap between `A -> B -> A` pixmap swaps treated as an app-driven blink cycle.
pub(crate) const OSCILLATION_WINDOW_MS: u64 = 2_500;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wechat_matches_across_sni_wayland_and_localized_titles() {
        assert!(app_identifiers_match(
            &["wechat", "wechat"],
            &["wechat", "微信"]
        ));
        assert!(app_identifiers_match(&["wechat", ""], &["", "微信"]));
        assert!(app_identifiers_match(
            &["wechat", "wechat"],
            &["WeChat", "/opt/wechat/icon.png", "wechat.desktop"]
        ));
        assert!(!app_identifiers_match(
            &["Fcitx", "输入法"],
            &["wechat", "微信"]
        ));
        assert!(!app_identifiers_match(
            &["CopyQ_copyq", "CopyQ"],
            &["wechat", "微信"]
        ));
    }

    #[test]
    fn generic_app_tokens_match_without_false_positives() {
        assert!(app_identifiers_match(
            &["org.telegram.desktop", "Telegram"],
            &["telegram-desktop", "Telegram"]
        ));
        assert!(app_identifiers_match(
            &["CopyQ_copyq", "CopyQ"],
            &["copyq", "CopyQ"]
        ));
        assert!(!app_identifiers_match(
            &["Fcitx", "输入法"],
            &["foot", "foot"]
        ));
    }
}
