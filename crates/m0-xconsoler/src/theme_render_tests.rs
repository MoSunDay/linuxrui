//! Offline 2x HiDPI theme fusion render test for `m0-xconsoler`:
//! compares `Dark 78% blur` vs `Light 85% blur` driven directly by
//! `config-core` + `glass-ui::palette` + `glass-ui::fonts`.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use config_core::{Config, ThemePreference};
use xconsoler_core::history;
use xconsoler_core::hooks::build_app_meta;
use xconsoler_core::ime;
use xconsoler_core::state;
use xconsoler_core::storage::Store;
use xconsoler_cui::{
    argb8888_to_straight_rgba, build_scene, default_view_state, rasterize_scene_alloc,
    CuiViewState, HitTarget,
};

use crate::theme_bridge::{cui_theme_from_config, font_stack_from_config};

fn sample_app(query: &str) -> xconsoler_core::state::App {
    let mut store = Store::default();
    if let Some(br) = store.aliases.iter_mut().find(|a| a.name == "br") {
        br.shortcuts.insert(
            "gh".to_string(),
            "https://github.com/MoSunDay/xconsoler".to_string(),
        );
    }
    for (i, (a, q)) in [
        ("br", "baidu"),
        ("app", "firefox"),
        ("br", "https://docs.rs/ab_glyph"),
    ]
    .into_iter()
    .enumerate()
    {
        history::record(&mut store, a, q, (i + 1) as u64);
    }
    let mut app = state::new(store, true);
    state::set_apps(
        &mut app,
        vec![
            build_app_meta(
                "wechat.desktop".into(),
                "微信".into(),
                Some("即时通讯 · WeChat".into()),
                Some("wechat".into()),
                None,
                "/usr/share/applications/wechat.desktop".into(),
                vec!["wx".into(), "weixin".into()],
                false,
            ),
            build_app_meta(
                "firefox.desktop".into(),
                "Firefox".into(),
                Some("Web Browser".into()),
                Some("firefox".into()),
                None,
                "/usr/share/applications/firefox.desktop".into(),
                vec!["browser".into(), "web".into()],
                false,
            ),
            build_app_meta(
                "code.desktop".into(),
                "Visual Studio Code".into(),
                Some("Code Editing Redefined".into()),
                Some("code".into()),
                None,
                "/usr/share/applications/code.desktop".into(),
                vec!["vscode".into()],
                false,
            ),
        ],
    );
    app.input = query.to_string();
    app.caret = query.chars().count();
    app
}

#[test]
fn render_dark_78_and_light_85_blur_theme_comparison() {
    let mut dark_cfg = Config::default();
    dark_cfg.appearance.theme = ThemePreference::Dark;
    dark_cfg.appearance.opacity = 78;
    dark_cfg.appearance.blur = true;
    dark_cfg.appearance.font_size_pt = 12;
    dark_cfg.appearance.corner_radius_px = 12;

    let mut light_cfg = Config::default();
    light_cfg.appearance.theme = ThemePreference::Light;
    light_cfg.appearance.opacity = 85;
    light_cfg.appearance.blur = true;
    light_cfg.appearance.font_size_pt = 12;
    light_cfg.appearance.corner_radius_px = 12;

    let dark_theme = cui_theme_from_config(&dark_cfg);
    let light_theme = cui_theme_from_config(&light_cfg);
    let fonts = font_stack_from_config(&dark_cfg);

    let app_dark = sample_app("br");
    let view_dark = CuiViewState {
        hover: Some(HitTarget::CandidateRow(2)),
        ..default_view_state(720, 480)
    };
    let scene_dark = build_scene(&app_dark, &view_dark, &fonts, &dark_theme);

    let mut app_light = sample_app("app ");
    app_light.cursor = 1;
    let view_light = CuiViewState {
        ime: ime::apply_preedit("微信", Some((0, 6))),
        hover: Some(HitTarget::SettingsButton),
        ..default_view_state(720, 480)
    };
    let scene_light = build_scene(&app_light, &view_light, &fonts, &light_theme);

    let scale = 2u32;
    let (buf_d, dw, dh) = rasterize_scene_alloc(&scene_dark, &fonts, scale);
    let (buf_l, lw, lh) = rasterize_scene_alloc(&scene_light, &fonts, scale);
    for (name, buf) in [("dark78", &buf_d), ("light85", &buf_l)] {
        for &[b, g, r, a] in buf.as_chunks::<4>().0 {
            assert!(b <= a && g <= a && r <= a, "{name} premul invalid");
        }
    }

    if let Ok(path) = std::env::var("M0_XC_THEME_PNG") {
        let pad = 20 * scale;
        let cw = dw.max(lw) + pad * 2;
        let top_h = dh + pad * 2;
        let bot_h = lh + pad * 2;
        let ch = top_h + bot_h;
        let mut canvas = vec![0u8; (cw as usize) * (ch as usize) * 4];
        fill_gradient(&mut canvas, cw, 0, top_h, [24, 34, 54], [46, 62, 92]);
        fill_gradient(&mut canvas, cw, top_h, ch, [202, 216, 236], [224, 234, 248]);
        composite(&mut canvas, cw, &buf_d, dw, dh, pad, pad);
        composite(&mut canvas, cw, &buf_l, lw, lh, pad, top_h + pad);

        let rgba = argb8888_to_straight_rgba(&canvas);
        let file = File::create(Path::new(&path)).expect("create theme comparison png");
        let mut enc = png::Encoder::new(BufWriter::new(file), cw, ch);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("png header");
        w.write_image_data(&rgba).expect("png data");
    }
}

fn fill_gradient(dst: &mut [u8], w: u32, y0: u32, y1: u32, a: [u8; 3], b: [u8; 3]) {
    let span = (y1.saturating_sub(y0)).max(1) as f32;
    for y in y0..y1 {
        let t = (y - y0) as f32 / span;
        let r = (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t) as u8;
        let g = (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t) as u8;
        let bl = (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t) as u8;
        for x in 0..w {
            let i = ((y as usize) * (w as usize) + x as usize) * 4;
            dst[i] = bl;
            dst[i + 1] = g;
            dst[i + 2] = r;
            dst[i + 3] = 255;
        }
    }
}

fn composite(dst: &mut [u8], dw: u32, src: &[u8], sw: u32, sh: u32, ox: u32, oy: u32) {
    for y in 0..sh {
        for x in 0..sw {
            let si = ((y as usize) * (sw as usize) + x as usize) * 4;
            let sa = u32::from(src[si + 3]);
            if sa == 0 {
                continue;
            }
            let di = (((oy + y) as usize) * (dw as usize) + (ox + x) as usize) * 4;
            let inv = 255 - sa;
            for c in 0..3 {
                dst[di + c] =
                    (u32::from(src[si + c]) + (u32::from(dst[di + c]) * inv + 127) / 255).min(255)
                        as u8;
            }
            dst[di + 3] = 255;
        }
    }
}
