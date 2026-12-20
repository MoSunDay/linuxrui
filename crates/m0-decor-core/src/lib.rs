//! Pure-functional Rust frosted-glass window decoration core (`m0-decor`) and C ABI bridge.
//!
//! Renders macOS-inspired translucent frosted-glass window titlebars with:
//! - Crisp left-padded application icon (`Papirus-Dark` / `Papirus-Light`)
//! - Horizontally AND vertically centered window title (`Inter` + `Noto Sans CJK SC DemiLight`)
//! - Right-aligned macOS-style frosted buttons (minimize / maximize / close) with hover glyphs
//! - Full Dark/Light theme support without any third-party Ubuntu decoration dependency

pub mod layout;
pub mod render;

use std::ffi::CStr;
use std::os::raw::c_char;
use std::sync::{Mutex, OnceLock};

use glass_ui::fonts::load_fonts_for_pair;
use glass_ui::icons::IconCache;
use text_core::FontStack;

pub use layout::{
    compute_layout, hit_test, Rect, TitlebarLayout, EDGE_BOTTOM, EDGE_LEFT, EDGE_RIGHT, EDGE_TOP,
    HIT_CLOSE, HIT_MAXIMIZE, HIT_MINIMIZE, HIT_NONE, HIT_RESIZE_BASE, HIT_TITLE,
};
pub use render::{render_titlebar, DecorTheme};

struct SharedAssets {
    fonts: FontStack,
    icons: IconCache,
    icon_theme: String,
}

static ASSETS: OnceLock<Mutex<SharedAssets>> = OnceLock::new();

fn with_assets<R>(icon_theme: &str, f: impl FnOnce(&FontStack, &mut IconCache) -> R) -> R {
    let initial_theme = if icon_theme.is_empty() {
        "Papirus-Dark"
    } else {
        icon_theme
    };
    let cell = ASSETS.get_or_init(|| {
        let cfg = config_core::io::default_path()
            .and_then(|p| config_core::io::load(&p).ok())
            .unwrap_or_default();
        let ui = if cfg.appearance.font_family.trim().is_empty() {
            "Inter"
        } else {
            cfg.appearance.font_family.as_str()
        };
        let (fonts, _) = load_fonts_for_pair(ui, &cfg.appearance.font_cjk_family);
        Mutex::new(SharedAssets {
            fonts,
            icons: IconCache::new(initial_theme),
            icon_theme: initial_theme.to_string(),
        })
    });
    let mut guard = cell.lock().unwrap();
    if !icon_theme.is_empty() && guard.icon_theme != icon_theme {
        guard.icons = IconCache::new(icon_theme);
        guard.icon_theme = icon_theme.to_string();
    }
    let SharedAssets { fonts, icons, .. } = &mut *guard;
    f(fonts, icons)
}

unsafe fn cstr_to_str<'a>(ptr: *const c_char) -> &'a str {
    if ptr.is_null() {
        ""
    } else {
        CStr::from_ptr(ptr).to_str().unwrap_or("")
    }
}

/// Preload shared font stack + icon theme index on a background thread during
/// Wayfire plugin init so the compositor's render thread never stalls on the
/// first decorated window.
///
/// # Safety
///
/// `icon_theme` must be either null or a valid NUL-terminated C string.
#[no_mangle]
pub unsafe extern "C" fn m0_decor_preload(icon_theme: *const c_char) {
    let theme = cstr_to_str(icon_theme).to_string();
    std::thread::spawn(move || {
        with_assets(&theme, |_, _| {});
    });
}

#[no_mangle]
pub extern "C" fn m0_decor_hit_test(
    width: u32,
    height: u32,
    title_h: u32,
    border: u32,
    x: i32,
    y: i32,
) -> u32 {
    hit_test(width, height, title_h, border, x, y)
}

/// Render titlebar into a newly allocated premultiplied BGRA buffer; caller frees via
/// `m0_decor_free_buf(ptr, len)`.
///
/// # Safety
///
/// `title`, `app_id`, and `icon_theme` must each be either null or a valid NUL-terminated C
/// string for the duration of this call. `out_len` must be either null or a valid, writable,
/// properly aligned pointer to `usize`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn m0_decor_render_titlebar(
    title: *const c_char,
    app_id: *const c_char,
    icon_theme: *const c_char,
    width: u32,
    title_h: u32,
    border: u32,
    scale: u32,
    active: u8,
    hover_hit: u32,
    dark: u8,
    opacity: u8,
    blur: u8,
    font_px: u32,
    out_len: *mut usize,
) -> *mut u8 {
    let title_s = cstr_to_str(title);
    let app_s = cstr_to_str(app_id);
    let theme_s = cstr_to_str(icon_theme);
    let theme = DecorTheme {
        dark: dark != 0,
        opacity,
        blur: blur != 0,
        font_px,
    };
    let mut pixels = with_assets(theme_s, |fonts, icons| {
        render_titlebar(
            fonts,
            icons,
            title_s,
            app_s,
            width,
            title_h,
            border,
            scale,
            active != 0,
            hover_hit,
            theme,
        )
    });
    let len = pixels.len();
    let ptr = pixels.as_mut_ptr();
    std::mem::forget(pixels);
    if !out_len.is_null() {
        *out_len = len;
    }
    ptr
}

/// Free a pixel buffer previously returned by [`m0_decor_render_titlebar`].
///
/// # Safety
///
/// `ptr` and `len` must either represent a null/empty buffer or be the exact pointer and byte
/// length returned by a prior call to [`m0_decor_render_titlebar`] that has not yet been freed.
#[no_mangle]
pub unsafe extern "C" fn m0_decor_free_buf(ptr: *mut u8, len: usize) {
    if !ptr.is_null() && len > 0 {
        let _ = Vec::from_raw_parts(ptr, len, len);
    }
}
