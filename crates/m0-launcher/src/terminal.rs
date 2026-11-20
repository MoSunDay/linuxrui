//! Terminal adapter configuration for `Terminal=true` entries (T3.4,
//! ADR 0007 #4).
//!
//! The adapter is an argv *prefix* configured through the `M0_TERMINAL`
//! environment variable (e.g. `M0_TERMINAL='foot -e'`); the launch plan
//! becomes `adapter_argv ++ entry_argv`. The value is tokenized with
//! launch-core's Exec tokenizer — the same quoting rules as `Exec`, never
//! a shell. Unset or blank means *no adapter*: `Terminal=true` entries
//! then keep the diagnosable `UnsupportedTerminal` rejection and the
//! caller logs `TERMINAL_ADAPTER_ABSENT` with the remedy. There is
//! deliberately no default: a fabricated default would silently launch
//! the wrong emulator on someone's system.

use launch_core::{tokenize, ExecToken, Piece};

/// Environment variable holding the terminal command line.
pub const TERMINAL_ENV: &str = "M0_TERMINAL";

/// Diagnosable adapter-configuration failures. Values are logged in one
/// line; they never abort the launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalAdapterError {
    Tokenize {
        detail: String,
    },
    /// The configured command contains a desktop-entry field code (`%f`
    /// etc.). Field codes belong to the wrapped `Exec` line, not to the
    /// terminal command; expanding them there would be a silent no-op.
    FieldCode {
        code: char,
    },
}

impl std::fmt::Display for TerminalAdapterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TerminalAdapterError::Tokenize { detail } => {
                write!(f, "tokenize failed: {detail}")
            }
            TerminalAdapterError::FieldCode { code } => {
                write!(f, "field code %{code} is not valid in a terminal command")
            }
        }
    }
}

impl std::error::Error for TerminalAdapterError {}

/// Pure core: parse a configured terminal command line into the adapter
/// argv prefix. `None` (unset) and blank values mean "no adapter"
/// (`Ok(None)`); quoting follows the Exec rules; field codes are
/// rejected with a dedicated diagnosis.
pub fn adapter_from_value(raw: Option<&str>) -> Result<Option<Vec<String>>, TerminalAdapterError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let tokens = tokenize(raw).map_err(|e| TerminalAdapterError::Tokenize {
        detail: e.to_string(),
    })?;
    Ok(Some(join_tokens(&tokens)?))
}

/// Turn tokens into argv strings, rejecting field codes on the way.
fn join_tokens(tokens: &[ExecToken]) -> Result<Vec<String>, TerminalAdapterError> {
    let mut argv = Vec::with_capacity(tokens.len());
    for token in tokens {
        let mut arg = String::new();
        for piece in &token.0 {
            match piece {
                Piece::Literal(text) => arg.push_str(text),
                Piece::Code(code) => {
                    return Err(TerminalAdapterError::FieldCode { code: *code });
                }
            }
        }
        argv.push(arg);
    }
    Ok(argv)
}

/// Environment wrapper around [`adapter_from_value`]; reads `M0_TERMINAL`.
pub fn adapter_from_env() -> Result<Option<Vec<String>>, TerminalAdapterError> {
    adapter_from_value(std::env::var(TERMINAL_ENV).ok().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_or_blank_means_no_adapter() {
        assert_eq!(adapter_from_value(None), Ok(None));
        assert_eq!(adapter_from_value(Some("")), Ok(None));
        assert_eq!(adapter_from_value(Some("  \t ")), Ok(None));
    }

    #[test]
    fn simple_command_splits_on_whitespace() {
        assert_eq!(
            adapter_from_value(Some("foot -e")).unwrap(),
            Some(vec!["foot".into(), "-e".into()])
        );
    }

    #[test]
    fn quoting_follows_the_exec_rules() {
        assert_eq!(
            adapter_from_value(Some("wezterm start --class \"my term\" --")).unwrap(),
            Some(vec![
                "wezterm".into(),
                "start".into(),
                "--class".into(),
                "my term".into(),
                "--".into()
            ])
        );
    }

    #[test]
    fn percent_percent_is_a_literal_not_a_code() {
        assert_eq!(
            adapter_from_value(Some("term 100%%")).unwrap(),
            Some(vec!["term".into(), "100%".into()])
        );
    }

    #[test]
    fn field_codes_are_rejected_with_the_code_named() {
        assert_eq!(
            adapter_from_value(Some("term -T %f")),
            Err(TerminalAdapterError::FieldCode { code: 'f' })
        );
    }

    #[test]
    fn unterminated_quote_is_a_tokenize_error() {
        assert!(matches!(
            adapter_from_value(Some("term \"oops")),
            Err(TerminalAdapterError::Tokenize { .. })
        ));
    }
}
