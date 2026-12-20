//! Wayland backdrop-blur policy & `xconsoler_wayland::SurfaceHooks` bridge for
//! `m0-xconsoler`.
//!
//! Coordinates `config-core`'s `appearance.blur` flag with:
//! - `xconsoler-wayland`'s built-in `ext_background_effect_v1` blur region
//!   (updated on surface create, dynamic height resize, and hot reload), and
//! - compositor blur rules (`app_id = "m0-xconsoler"`, excluding
//!   `xconsoler-dismiss`), tracking live surface dimensions via `SurfaceHooks`.

use std::sync::{Arc, Mutex};

use config_core::Config;
use xconsoler_wayland::SurfaceHooks;

/// Live backdrop-blur tracking state attached via [`SurfaceHooks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlurPolicy {
    pub app_id: String,
    pub enabled: bool,
    pub last_size: Option<(u32, u32)>,
    pub last_scale: u32,
    pub created_count: usize,
    pub resize_count: usize,
    pub destroyed: bool,
}

/// Construct initial [`BlurPolicy`] from `config-core` + surface `app_id`.
pub fn blur_policy_from_config(cfg: &Config, app_id: &str) -> BlurPolicy {
    BlurPolicy {
        app_id: app_id.to_string(),
        enabled: cfg.appearance.blur,
        last_size: None,
        last_scale: 1,
        created_count: 0,
        resize_count: 0,
        destroyed: false,
    }
}

/// Build [`SurfaceHooks`] that keep `policy` synchronized with surface create,
/// dynamic resize / HiDPI scale transitions, and clean destruction.
pub fn make_surface_hooks(policy: Arc<Mutex<BlurPolicy>>) -> SurfaceHooks {
    let on_create_st = Arc::clone(&policy);
    let on_resize_st = Arc::clone(&policy);
    let on_destroy_st = policy;

    SurfaceHooks {
        on_created: Some(Box::new(move |_surface, size, scale| {
            if let Ok(mut guard) = on_create_st.lock() {
                guard.created_count += 1;
                guard.last_size = Some(size);
                guard.last_scale = scale;
                guard.destroyed = false;
            }
        })),
        on_resized: Some(Box::new(move |_surface, size, scale| {
            if let Ok(mut guard) = on_resize_st.lock() {
                guard.resize_count += 1;
                guard.last_size = Some(size);
                guard.last_scale = scale;
            }
        })),
        on_destroy: Some(Box::new(move |_surface| {
            if let Ok(mut guard) = on_destroy_st.lock() {
                guard.destroyed = true;
            }
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_policy_reflects_config_and_hooks_construct_cleanly() {
        let mut cfg = Config::default();
        cfg.appearance.blur = true;
        let pol = blur_policy_from_config(&cfg, "m0-xconsoler");
        assert!(pol.enabled);
        assert_eq!(pol.app_id, "m0-xconsoler");
        assert_eq!(pol.last_size, None);

        let shared = Arc::new(Mutex::new(pol));
        let hooks = make_surface_hooks(shared);
        assert!(hooks.on_created.is_some());
        assert!(hooks.on_resized.is_some());
        assert!(hooks.on_destroy.is_some());

        cfg.appearance.blur = false;
        assert!(!blur_policy_from_config(&cfg, "m0-xconsoler").enabled);
    }
}
