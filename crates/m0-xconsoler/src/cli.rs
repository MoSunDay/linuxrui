//! CLI parser for `m0-xconsoler` (LinuxRUI's zero-Slint self-drawn CUI
//! launcher adapter over `xconsoler-{core,cui,wayland}`).

use std::path::PathBuf;

use xconsoler_core::storage;
use xconsoler_wayland::SurfaceMode;

/// Wayland layer namespace / XDG `app_id` aligned with Wayfire frosted-glass rules.
pub const DEFAULT_APP_ID: &str = "m0-xconsoler";
/// Wayland layer namespace / XDG `app_id` for the OpenCoder voice overlay (`Ctrl+K`).
pub const VOICE_APP_ID: &str = "m0-xconsoler-voice";

pub const USAGE: &str = "\
m0-xconsoler — LinuxRUI self-drawn pure-CUI unified launcher (zero Slint)

USAGE:
    m0-xconsoler [OPTIONS]

OPTIONS:
    --toggle                single-instance toggle (open if closed, IME-safe dismiss if open)
    --dismiss               dismiss active overlay if running and exit 0
    --settings              open or switch directly to /settings
    --mode <overlay|window> Wayland surface mode (default: overlay)
    --close-on-focus-loss   close on clean keyboard focus loss (IME-safe)
    --store <path>          xconsoler store.json location (default: $HOME/xconsoler/store.json)
    --apps-dir <dir>        override XDG desktop entry scan directory
    --query <text>          headless search printing 'desktop-id<TAB>name' lines (m0-launcher compat)
    --boost <id>            (with --query, repeatable) boost desktop ID priority in headless output
    --inject-keys <spec>    scripted key sequence for automated Wayland tests
    --inject-text <spec>    scripted IME preedit/commit sequence for tests
    --inject-delay-ms <n>   delay before scripted injection starts (default: 80)
    --opencoder-toggle      toggle continuous full-duplex OpenCoder voice overlay (Ctrl+K)
    --opencoder-stop        stop active OpenCoder voice session and exit 0
    --opencoder-cancel      cancel active speech/turn/TTS while keeping session
    --opencoder-flush       immediately submit currently spoken utterance
    --opencoder-status      print active OpenCoder voice session JSON status
    --opencoder-config <p>  override voice/OpenCoder TOML config file path
    -h, --help              show this help";

/// OpenCoder full-duplex voice-control sub-action (`Ctrl+K`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpencoderAction {
    Toggle,
    Stop,
    Cancel,
    Flush,
    Status,
}

/// Parsed command line (plain immutable data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cli {
    pub toggle: bool,
    pub dismiss: bool,
    pub settings: bool,
    pub mode: SurfaceMode,
    pub close_on_focus_loss: bool,
    pub store: PathBuf,
    pub apps_dir: Option<PathBuf>,
    pub query: Option<String>,
    pub boost: Vec<String>,
    pub inject_keys: Option<String>,
    pub inject_text: Option<String>,
    pub inject_delay_ms: u64,
    pub opencoder_action: Option<OpencoderAction>,
    pub opencoder_config: Option<PathBuf>,
}

/// Parse argv (skipping argv[0]).
pub fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli {
        toggle: false,
        dismiss: false,
        settings: false,
        mode: SurfaceMode::Overlay,
        close_on_focus_loss: false,
        store: storage::default_path(),
        apps_dir: None,
        query: None,
        boost: Vec::new(),
        inject_keys: None,
        inject_text: None,
        inject_delay_ms: 80,
        opencoder_action: None,
        opencoder_config: None,
    };

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--toggle" => cli.toggle = true,
            "--dismiss" => cli.dismiss = true,
            "--settings" => cli.settings = true,
            "--close-on-focus-loss" => cli.close_on_focus_loss = true,
            "--mode" => {
                let raw = next_val(args, &mut i, "--mode")?;
                cli.mode = match raw.as_str() {
                    "overlay" => SurfaceMode::Overlay,
                    "window" => SurfaceMode::Window,
                    other => return Err(format!("unsupported --mode {other:?} (overlay|window)")),
                };
            }
            "--store" => cli.store = PathBuf::from(next_val(args, &mut i, "--store")?),
            "--apps-dir" => cli.apps_dir = Some(PathBuf::from(next_val(args, &mut i, "--apps-dir")?)),
            "--query" => cli.query = Some(next_val(args, &mut i, "--query")?),
            "--boost" => cli.boost.push(next_val(args, &mut i, "--boost")?),
            "--inject-keys" => cli.inject_keys = Some(next_val(args, &mut i, "--inject-keys")?),
            "--inject-text" => cli.inject_text = Some(next_val(args, &mut i, "--inject-text")?),
            "--inject-delay-ms" => {
                let raw = next_val(args, &mut i, "--inject-delay-ms")?;
                cli.inject_delay_ms = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --inject-delay-ms {raw:?}"))?;
            }
            "--opencoder-toggle" | "--opencoder" => {
                cli.opencoder_action = Some(OpencoderAction::Toggle);
            }
            "--opencoder-stop" => cli.opencoder_action = Some(OpencoderAction::Stop),
            "--opencoder-cancel" => cli.opencoder_action = Some(OpencoderAction::Cancel),
            "--opencoder-flush" => cli.opencoder_action = Some(OpencoderAction::Flush),
            "--opencoder-status" => cli.opencoder_action = Some(OpencoderAction::Status),
            "--opencoder-config" => {
                cli.opencoder_config = Some(PathBuf::from(next_val(
                    args,
                    &mut i,
                    "--opencoder-config",
                )?));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        i += 1;
    }

    if cli.query.is_none() && !cli.boost.is_empty() {
        return Err("--boost requires --query".to_string());
    }
    if cli.query.is_some() && (cli.toggle || cli.dismiss) {
        return Err("--query cannot be combined with --toggle or --dismiss".to_string());
    }
    Ok(cli)
}

fn next_val(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("{flag} requires a value"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(xs: &[&str]) -> Vec<String> {
        std::iter::once("m0-xconsoler".to_string())
            .chain(xs.iter().map(|s| s.to_string()))
            .collect()
    }

    #[test]
    fn defaults_and_full_option_set_parse_cleanly() {
        let def = parse_args(&argv(&[])).unwrap();
        assert_eq!(def.mode, SurfaceMode::Overlay);
        assert!(!def.toggle && !def.dismiss && !def.settings && !def.close_on_focus_loss);
        assert_eq!(def.inject_delay_ms, 80);

        let full = parse_args(&argv(&[
            "--toggle",
            "--settings",
            "--mode",
            "window",
            "--close-on-focus-loss",
            "--store",
            "/tmp/s.json",
            "--apps-dir",
            "/tmp/apps",
            "--inject-keys",
            "Down,Esc",
            "--inject-text",
            "commit:微信",
            "--inject-delay-ms",
            "150",
        ]))
        .unwrap();
        assert!(full.toggle && full.settings && full.close_on_focus_loss);
        assert_eq!(full.mode, SurfaceMode::Window);
        assert_eq!(full.store, PathBuf::from("/tmp/s.json"));
        assert_eq!(full.apps_dir, Some(PathBuf::from("/tmp/apps")));
        assert_eq!(full.inject_delay_ms, 150);
    }

    #[test]
    fn query_and_invalid_combinations_validate_strictly() {
        let q = parse_args(&argv(&["--query", "firefox", "--boost", "firefox.desktop"])).unwrap();
        assert_eq!(q.query.as_deref(), Some("firefox"));
        assert_eq!(q.boost, vec!["firefox.desktop"]);

        for bad in [
            &["--boost", "a.desktop"][..],
            &["--query", "ff", "--toggle"][..],
            &["--mode", "invalid"][..],
            &["--inject-delay-ms", "nope"][..],
            &["--unknown"][..],
        ] {
            assert!(parse_args(&argv(bad)).is_err(), "expected err for {bad:?}");
        }
    }

    #[test]
    fn opencoder_voice_flags_parse_cleanly() {
        let tog = parse_args(&argv(&[
            "--opencoder-toggle",
            "--opencoder-config",
            "/tmp/oc.toml",
        ]))
        .unwrap();
        assert_eq!(tog.opencoder_action, Some(OpencoderAction::Toggle));
        assert_eq!(tog.opencoder_config, Some(PathBuf::from("/tmp/oc.toml")));

        assert_eq!(
            parse_args(&argv(&["--opencoder-status"])).unwrap().opencoder_action,
            Some(OpencoderAction::Status)
        );
        assert_eq!(
            parse_args(&argv(&["--opencoder-stop"])).unwrap().opencoder_action,
            Some(OpencoderAction::Stop)
        );
        assert_eq!(
            parse_args(&argv(&["--opencoder-cancel"])).unwrap().opencoder_action,
            Some(OpencoderAction::Cancel)
        );
        assert_eq!(
            parse_args(&argv(&["--opencoder-flush"])).unwrap().opencoder_action,
            Some(OpencoderAction::Flush)
        );
    }
}
