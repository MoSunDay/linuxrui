//! Shared frosted-glass UI foundation for `m0-panel`, `m0-launcher`, and `m0-settings`.
//!
//! Provides:
//! - [`palette`]: dark and light frosted-glass semantic color tokens driven by
//!   `config_core::AppearanceConfig` (`theme`, `opacity`, `blur`, `corner_radius_px`).
//! - [`canvas`]: premultiplied `Argb8888` software rasterizer with anti-aliased
//!   rounded rectangles, glass sheen + specular borders, CJK text rendering,
//!   RGBA icon blitting, and geometric UI glyphs.
//! - [`fonts`]: shared system CJK + Latin font discovery and eliding text layout.
//! - [`icons`]: bounded freedesktop PNG/SVG icon theme resolver + cache.
//! - [`time`]: local system timezone clock formatting (plus explicit UTC mode).
//! - [`sysinfo`]: lightweight sysfs network/battery & lazy audio volume readers.
//! - [`blur`]: optional Wayland `ext-background-effect-v1` + `org_kde_kwin_blur_manager`
//!   protocol adapter for client-requested compositor backdrop blur.

pub mod blur;
pub mod canvas;
mod canvas_icons;
pub mod font_catalog;
pub mod font_sync;
pub mod fontconfig_xml;
pub mod fonts;
pub mod icons;
pub mod palette;
pub mod sysinfo;
pub mod sysinfo_battery;
pub mod sysinfo_extra;
pub mod sysinfo_net;
pub mod sysinfo_netmon;
pub mod theme_sync;
pub mod time;
pub mod xwayland_dpi;
