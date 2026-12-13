use super::*;
use glass_ui::fonts::FontScale;
use glass_ui::palette::GlassPalette;

fn mk_tray(icon_pixmap: Option<RgbaIcon>, had_icon: bool, status: SniStatus) -> TrayEntry {
    TrayEntry {
        bus_name: "org.kde.StatusNotifierItem-3059-1".into(),
        path: "/StatusNotifierItem".into(),
        id: "wechat".into(),
        label: "wechat".into(),
        status,
        latched_attention: false,
        icon_name: String::new(),
        icon_pixmap: icon_pixmap.clone(),
        fallback_icon_name: String::new(),
        fallback_icon_pixmap: icon_pixmap,
        attention_icon_name: String::new(),
        attention_icon_pixmap: None,
        overlay_icon_name: String::new(),
        overlay_icon_pixmap: None,
        had_icon,
        item_is_menu: false,
        menu: None,
    }
}

#[test]
fn tray_blink_off_empty_icon_preserves_slot_width_and_changes_pixels() {
    let pal = GlassPalette::from_params(config_core::ThemePreference::Dark, 85, true);
    let (fonts, _) = glass_ui::fonts::load_fonts_for_pair("", "");
    let font = FontScale::from_pt(11);
    let mut icons = IconCache::new("hicolor");
    let sys = SysStatus::default();
    let green = RgbaIcon {
        width: 16,
        height: 16,
        rgba: [0x07, 0xc1, 0x60, 0xff].repeat(16 * 16),
    };
    let on_item = [mk_tray(Some(green.clone()), true, SniStatus::Active)];
    let off_item = [mk_tray(None, true, SniStatus::Active)];

    let (px_on, z_on) = paint_glass_bar(
        800,
        42,
        1,
        &pal,
        &fonts,
        font,
        &mut icons,
        &[],
        &on_item,
        &sys,
        "21:20",
        0,
        false,
        None,
        true,
        false,
        true,
    );
    let (px_off, z_off) = paint_glass_bar(
        800,
        42,
        1,
        &pal,
        &fonts,
        font,
        &mut icons,
        &[],
        &off_item,
        &sys,
        "21:20",
        0,
        false,
        None,
        true,
        false,
        true,
    );
    let tray_on = z_on
        .iter()
        .find(|z| matches!(z.hit, BarHit::Tray { .. }))
        .unwrap();
    let tray_off = z_off
        .iter()
        .find(|z| matches!(z.hit, BarHit::Tray { .. }))
        .unwrap();
    assert_eq!((tray_on.x, tray_on.w), (tray_off.x, tray_off.w));
    assert_ne!(px_on, px_off);

    let attn = [mk_tray(Some(green), true, SniStatus::NeedsAttention)];
    let (px_a_on, _) = paint_glass_bar(
        800,
        42,
        1,
        &pal,
        &fonts,
        font,
        &mut icons,
        &[],
        &attn,
        &sys,
        "21:20",
        0,
        false,
        None,
        true,
        false,
        true,
    );
    let (px_a_off, _) = paint_glass_bar(
        800,
        42,
        1,
        &pal,
        &fonts,
        font,
        &mut icons,
        &[],
        &attn,
        &sys,
        "21:20",
        0,
        false,
        None,
        true,
        false,
        false,
    );
    assert_ne!(px_a_on, px_a_off);
}
