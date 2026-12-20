//! Session & Power dropdown menu model + execution for the frosted-glass panel.

use std::process::{Command, Stdio};

use glass_ui::fonts::FontScale;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Settings,
    Lock,
    Suspend,
    Logout,
    Reboot,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerMenuItem {
    pub action: PowerAction,
    pub label_en: &'static str,
    pub label_zh: &'static str,
    pub danger: bool,
}

pub const POWER_PAD: u32 = 8;

pub const POWER_ITEMS: &[PowerMenuItem] = &[
    PowerMenuItem {
        action: PowerAction::Settings,
        label_en: "Settings",
        label_zh: "桌面设置",
        danger: false,
    },
    PowerMenuItem {
        action: PowerAction::Lock,
        label_en: "Lock Screen",
        label_zh: "锁定屏幕",
        danger: false,
    },
    PowerMenuItem {
        action: PowerAction::Suspend,
        label_en: "Suspend",
        label_zh: "挂起休眠",
        danger: false,
    },
    PowerMenuItem {
        action: PowerAction::Logout,
        label_en: "Log Out",
        label_zh: "注销会话",
        danger: false,
    },
    PowerMenuItem {
        action: PowerAction::Reboot,
        label_en: "Reboot",
        label_zh: "重新启动",
        danger: true,
    },
    PowerMenuItem {
        action: PowerAction::Shutdown,
        label_en: "Shut Down",
        label_zh: "关机",
        danger: true,
    },
];

pub fn row_height_for(font: FontScale) -> u32 {
    (font.body_px * 155 / 100 + 10).max(34)
}

pub fn menu_size_for(font: FontScale) -> (u32, u32) {
    let row_h = row_height_for(font);
    let w = (font.body_px * 12 + 24).clamp(180, 320);
    (w, POWER_ITEMS.len() as u32 * row_h + POWER_PAD * 2)
}

pub fn row_at_for(y: f64, font: FontScale) -> Option<usize> {
    if y < POWER_PAD as f64 {
        return None;
    }
    let idx = ((y - POWER_PAD as f64) / row_height_for(font) as f64) as usize;
    (idx < POWER_ITEMS.len()).then_some(idx)
}

/// Detect whether Simplified Chinese UI labels should be shown
/// (`$M0_LANG`, `$LANGUAGE`, `$LC_ALL`, `$LC_MESSAGES`, `$LANG`).
pub fn prefer_zh() -> bool {
    if let Ok(val) = std::env::var("M0_LANG") {
        let v = val.trim().to_ascii_lowercase();
        if !v.is_empty() {
            return v.starts_with("zh");
        }
    }
    if let Ok(val) = std::env::var("LANGUAGE") {
        for part in val.split(':') {
            let v = part.trim().to_ascii_lowercase();
            if v.is_empty() || v == "c" || v == "posix" || v.starts_with("c.") {
                continue;
            }
            return v.starts_with("zh");
        }
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key) {
            let v = val.trim().to_ascii_lowercase();
            if v.is_empty() || v == "c" || v == "posix" || v.starts_with("c.") {
                continue;
            }
            return v.starts_with("zh");
        }
    }
    false
}

/// Spawn a detached background desktop utility without blocking the Wayland
/// UI event loop or leaving zombies (offloaded to a short-lived helper thread).
pub fn spawn_detached(program: &str, args: &[&str]) {
    let prog = program.to_string();
    let owned_args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    std::thread::spawn(move || {
        let _ = Command::new("/bin/sh")
            .args(["-c", "\"$@\" </dev/null >/dev/null 2>&1 &", "_"])
            .arg(&prog)
            .args(&owned_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

/// Open an interactive terminal monitor (`top`) without pulling in XFCE tools.
pub fn spawn_terminal_monitor() {
    spawn_detached(
        "sh",
        &[
            "-c",
            "if command -v btop >/dev/null 2>&1; then cmd=btop; elif command -v htop >/dev/null 2>&1; then cmd=htop; else cmd=top; fi; \
             if command -v foot >/dev/null 2>&1; then exec foot -T 'System Monitor' $cmd; \
             elif [ -x \"$HOME/.local/bin/terminator-rust\" ]; then exec \"$HOME/.local/bin/terminator-rust\"; \
             else exec xterm -e $cmd; fi",
        ],
    );
}

/// Execute the selected session/power action.
pub fn execute(action: PowerAction) {
    match action {
        PowerAction::Settings => spawn_detached("m0-settings", &[]),
        PowerAction::Lock => spawn_detached("swaylock", &["-f", "-c", "121620"]),
        PowerAction::Suspend => spawn_detached("systemctl", &["suspend"]),
        PowerAction::Logout => {
            if let Ok(session_id) = std::env::var("XDG_SESSION_ID") {
                if !session_id.is_empty() {
                    spawn_detached("loginctl", &["terminate-session", &session_id]);
                    return;
                }
            }
            spawn_detached("pkill", &["-TERM", "-x", "wayfire"]);
        }
        PowerAction::Reboot => spawn_detached("systemctl", &["reboot"]),
        PowerAction::Shutdown => spawn_detached("systemctl", &["poweroff"]),
    }
}
