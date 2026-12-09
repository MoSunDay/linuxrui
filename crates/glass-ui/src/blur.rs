//! Optional Wayland backdrop-blur protocol helper.
//!
//! Supports both:
//! - `ext_background_effect_v1` (standard Wayland staging protocol), and
//! - `org_kde_kwin_blur_manager` (KDE KWin / Plasma blur protocol).
//!
//! On compositors that apply backdrop blur via compositor rules (Wayfire,
//! Hyprland, SwayFX), neither global is required — translucent `Argb8888`
//! surfaces are blurred directly by the compositor.

use wayland_client::globals::GlobalList;
use wayland_client::protocol::{wl_compositor, wl_region, wl_surface};
use wayland_client::{Dispatch, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};
use wayland_protocols_plasma::blur::client::{
    org_kde_kwin_blur::OrgKdeKwinBlur, org_kde_kwin_blur_manager::OrgKdeKwinBlurManager,
};

/// Bound blur manager global (if the compositor advertises one).
#[derive(Debug, Default)]
pub struct BlurManager {
    ext: Option<ExtBackgroundEffectManagerV1>,
    kwin: Option<OrgKdeKwinBlurManager>,
}

/// Active blur handle attached to one `wl_surface`.
#[derive(Debug)]
pub enum SurfaceBlur {
    Ext(ExtBackgroundEffectSurfaceV1),
    Kwin(OrgKdeKwinBlur),
}

impl BlurManager {
    /// Best-effort bind of `ext_background_effect_manager_v1` or `org_kde_kwin_blur_manager`.
    pub fn bind<D>(globals: &GlobalList, qh: &QueueHandle<D>) -> Self
    where
        D: Dispatch<ExtBackgroundEffectManagerV1, ()>
            + Dispatch<OrgKdeKwinBlurManager, ()>
            + 'static,
    {
        let ext = globals
            .bind::<ExtBackgroundEffectManagerV1, D, ()>(qh, 1..=1, ())
            .ok();
        let kwin = if ext.is_none() {
            globals
                .bind::<OrgKdeKwinBlurManager, D, ()>(qh, 1..=1, ())
                .ok()
        } else {
            None
        };
        Self { ext, kwin }
    }

    /// Attach or refresh a rectangular blur region on `surface` (caller must commit `surface`).
    pub fn apply<D>(
        &self,
        compositor: &wl_compositor::WlCompositor,
        surface: &wl_surface::WlSurface,
        width: i32,
        height: i32,
        existing: &mut Option<SurfaceBlur>,
        qh: &QueueHandle<D>,
    ) where
        D: Dispatch<ExtBackgroundEffectSurfaceV1, ()>
            + Dispatch<OrgKdeKwinBlur, ()>
            + Dispatch<wl_region::WlRegion, ()>
            + 'static,
    {
        if self.ext.is_none() && self.kwin.is_none() {
            return;
        }
        let region = compositor.create_region(qh, ());
        region.add(0, 0, width.max(1), height.max(1));

        if let Some(mgr) = &self.ext {
            let eff = match existing {
                Some(SurfaceBlur::Ext(e)) => e,
                _ => {
                    *existing = Some(SurfaceBlur::Ext(mgr.get_background_effect(surface, qh, ())));
                    match existing.as_ref().unwrap() {
                        SurfaceBlur::Ext(e) => e,
                        _ => unreachable!(),
                    }
                }
            };
            eff.set_blur_region(Some(&region));
        } else if let Some(mgr) = &self.kwin {
            let eff = match existing {
                Some(SurfaceBlur::Kwin(k)) => k,
                _ => {
                    *existing = Some(SurfaceBlur::Kwin(mgr.create(surface, qh, ())));
                    match existing.as_ref().unwrap() {
                        SurfaceBlur::Kwin(k) => k,
                        _ => unreachable!(),
                    }
                }
            };
            eff.set_region(Some(&region));
            eff.commit();
        }
        region.destroy();
    }

    /// Remove an active blur handle from `surface`.
    pub fn clear(existing: &mut Option<SurfaceBlur>) {
        if let Some(blur) = existing.take() {
            match blur {
                SurfaceBlur::Ext(e) => {
                    e.set_blur_region(None);
                    e.destroy();
                }
                SurfaceBlur::Kwin(k) => {
                    k.release();
                }
            }
        }
    }
}

/// Helper macro implementing no-op `Dispatch` for the optional blur protocol objects.
#[macro_export]
macro_rules! delegate_blur {
    ($ty:ty) => {
        impl $crate::blur::_wayland_client::Dispatch<
            $crate::blur::_wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
            (),
        > for $ty {
            fn event(
                _state: &mut Self,
                _proxy: &$crate::blur::_wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
                _event: $crate::blur::_wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::Event,
                _data: &(),
                _conn: &$crate::blur::_wayland_client::Connection,
                _qh: &$crate::blur::_wayland_client::QueueHandle<Self>,
            ) {}
        }
        impl $crate::blur::_wayland_client::Dispatch<
            $crate::blur::_wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
            (),
        > for $ty {
            fn event(
                _state: &mut Self,
                _proxy: &$crate::blur::_wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
                _event: $crate::blur::_wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::Event,
                _data: &(),
                _conn: &$crate::blur::_wayland_client::Connection,
                _qh: &$crate::blur::_wayland_client::QueueHandle<Self>,
            ) {}
        }
        impl $crate::blur::_wayland_client::Dispatch<
            $crate::blur::_wayland_protocols_plasma::blur::client::org_kde_kwin_blur_manager::OrgKdeKwinBlurManager,
            (),
        > for $ty {
            fn event(
                _state: &mut Self,
                _proxy: &$crate::blur::_wayland_protocols_plasma::blur::client::org_kde_kwin_blur_manager::OrgKdeKwinBlurManager,
                _event: $crate::blur::_wayland_protocols_plasma::blur::client::org_kde_kwin_blur_manager::Event,
                _data: &(),
                _conn: &$crate::blur::_wayland_client::Connection,
                _qh: &$crate::blur::_wayland_client::QueueHandle<Self>,
            ) {}
        }
        impl $crate::blur::_wayland_client::Dispatch<
            $crate::blur::_wayland_protocols_plasma::blur::client::org_kde_kwin_blur::OrgKdeKwinBlur,
            (),
        > for $ty {
            fn event(
                _state: &mut Self,
                _proxy: &$crate::blur::_wayland_protocols_plasma::blur::client::org_kde_kwin_blur::OrgKdeKwinBlur,
                _event: $crate::blur::_wayland_protocols_plasma::blur::client::org_kde_kwin_blur::Event,
                _data: &(),
                _conn: &$crate::blur::_wayland_client::Connection,
                _qh: &$crate::blur::_wayland_client::QueueHandle<Self>,
            ) {}
        }
        impl $crate::blur::_wayland_client::Dispatch<
            $crate::blur::_wayland_client::protocol::wl_region::WlRegion,
            (),
        > for $ty {
            fn event(
                _state: &mut Self,
                _proxy: &$crate::blur::_wayland_client::protocol::wl_region::WlRegion,
                _event: $crate::blur::_wayland_client::protocol::wl_region::Event,
                _data: &(),
                _conn: &$crate::blur::_wayland_client::Connection,
                _qh: &$crate::blur::_wayland_client::QueueHandle<Self>,
            ) {}
        }
    };
}

/// Re-exports needed by [`delegate_blur!`].
pub use wayland_client as _wayland_client;
pub use wayland_protocols as _wayland_protocols;
pub use wayland_protocols_plasma as _wayland_protocols_plasma;
