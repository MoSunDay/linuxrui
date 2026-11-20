//! Surface mode for the launcher popup: layer-shell overlay or a normal
//! xdg-shell toplevel window. Parsed from `--mode`; the decision and its
//! rationale are recorded in ADR 0005.

/// Which Wayland surface role the launcher maps this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceMode {
    /// wlr-layer-shell Overlay layer, top-anchored, exclusive keyboard
    /// interactivity — the T2.3 popup behavior (default).
    #[default]
    Overlay,
    /// xdg-shell toplevel without decorations — the persistent-process
    /// shape T3.3 builds on.
    Window,
}

impl SurfaceMode {
    /// Parse the `--mode` value; unknown values are errors, not silently
    /// mapped, so a typo never hides behind the default.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "overlay" => Ok(SurfaceMode::Overlay),
            "window" => Ok(SurfaceMode::Window),
            other => Err(format!(
                "unknown mode '{other}' (expected 'overlay' or 'window')"
            )),
        }
    }

    /// Name for log lines (stable, lowercase).
    pub fn name(self) -> &'static str {
        match self {
            SurfaceMode::Overlay => "overlay",
            SurfaceMode::Window => "window",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_modes_case_insensitively() {
        assert_eq!(SurfaceMode::parse("overlay"), Ok(SurfaceMode::Overlay));
        assert_eq!(SurfaceMode::parse("Window"), Ok(SurfaceMode::Window));
        assert_eq!(SurfaceMode::parse("  WINDOW "), Ok(SurfaceMode::Window));
    }

    #[test]
    fn default_is_overlay() {
        assert_eq!(SurfaceMode::default(), SurfaceMode::Overlay);
    }

    #[test]
    fn rejects_unknown_modes() {
        assert!(SurfaceMode::parse("floating").is_err());
        assert!(SurfaceMode::parse("").is_err());
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(SurfaceMode::Overlay.name(), "overlay");
        assert_eq!(SurfaceMode::Window.name(), "window");
    }
}
