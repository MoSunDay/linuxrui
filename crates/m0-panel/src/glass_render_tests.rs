use super::*;
use glass_ui::fonts::FontScale;
use glass_ui::palette::GlassPalette;

#[allow(clippy::too_many_arguments)]
fn paint_glass_bar(
    width: u32,
    height: u32,
    scale: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    font: FontScale,
    icons: &mut IconCache,
    tasks: &[TaskItem],
    tray: &[TrayEntry],
    sys: &SysStatus,
    clock: &str,
    notify_unread: usize,
    notify_dnd: bool,
    hover_x: Option<u32>,
    launcher_active: bool,
    zh: bool,
    popup_above: bool,
    tray_blink_on: bool,
) -> (Vec<u8>, Vec<BarZone>) {
    let s = scale.clamp(1, 4);
    let mut buf = vec![0u8; (width * s * height * s * 4) as usize];
    let zones = paint_glass_bar_into(
        &mut buf,
        width,
        height,
        s,
        pal,
        fonts,
        font,
        icons,
        tasks,
        tray,
        sys,
        clock,
        notify_unread,
        notify_dnd,
        hover_x,
        launcher_active,
        zh,
        popup_above,
        tray_blink_on,
    );
    (buf, zones)
}

fn mk_tray(icon_pixmap: Option<RgbaIcon>, had_icon: bool, status: SniStatus) -> TrayEntry {
    let icon_pixmap = icon_pixmap.map(std::sync::Arc::new);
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
        false,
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
        false,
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
        false,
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
        false,
        true,
        false,
        false,
    );
    assert_ne!(px_a_on, px_a_off);
}

#[test]
fn desktop_without_builtin_battery_hides_battery_pill_and_laptop_shows_both_battery_and_brightness()
{
    let pal = GlassPalette::from_params(config_core::ThemePreference::Dark, 78, true);
    let (fonts, _) = glass_ui::fonts::load_fonts_for_pair("", "");
    let font = FontScale::from_pt(11);
    let mut icons = IconCache::new("hicolor");

    // Desktop without built-in battery: no Battery zone, Brightness still works if present.
    let desktop_sys = SysStatus {
        battery: None,
        brightness: Some(80),
        ..SysStatus::default()
    };
    let (_, desktop_zones) = paint_glass_bar(
        1280,
        42,
        2,
        &pal,
        &fonts,
        font,
        &mut icons,
        &[],
        &[],
        &desktop_sys,
        "19:05",
        0,
        false,
        None,
        false,
        true,
        false,
        true,
    );
    assert!(
        !desktop_zones.iter().any(|z| z.hit == BarHit::Battery),
        "desktop without built-in battery must not show Battery pill"
    );
    assert!(
        desktop_zones.iter().any(|z| z.hit == BarHit::Brightness),
        "brightness pill renders when backlight exists"
    );

    // Laptop / Surface with built-in battery + backlight: both pills render without overlap.
    let laptop_charging = SysStatus {
        battery: Some(BatteryStatus {
            percent: 27,
            state: BatteryState::Charging,
            ac_online: true,
        }),
        brightness: Some(60),
        ..SysStatus::default()
    };
    let (px_chg, laptop_zones) = paint_glass_bar(
        1280,
        42,
        2,
        &pal,
        &fonts,
        font,
        &mut icons,
        &[],
        &[],
        &laptop_charging,
        "19:05",
        0,
        false,
        None,
        false,
        true,
        false,
        true,
    );
    let bat_z = laptop_zones
        .iter()
        .find(|z| z.hit == BarHit::Battery)
        .expect("laptop must show Battery pill");
    let br_z = laptop_zones
        .iter()
        .find(|z| z.hit == BarHit::Brightness)
        .expect("laptop must also keep Brightness pill");
    let bell_z = laptop_zones
        .iter()
        .find(|z| z.hit == BarHit::NotifyBell)
        .expect("NotifyBell pill exists");
    // Left-to-right ordering: Brightness -> Battery -> NotifyBell
    assert!(br_z.x + br_z.w < bat_z.x);
    assert!(bat_z.x + bat_z.w < bell_z.x);

    // Discharging low battery paints distinct warning/danger colors vs charging green.
    let laptop_low = SysStatus {
        battery: Some(BatteryStatus {
            percent: 10,
            state: BatteryState::Discharging,
            ac_online: false,
        }),
        brightness: Some(60),
        ..SysStatus::default()
    };
    let (px_low, _) = paint_glass_bar(
        1280,
        42,
        2,
        &pal,
        &fonts,
        font,
        &mut icons,
        &[],
        &[],
        &laptop_low,
        "19:05",
        0,
        false,
        None,
        false,
        true,
        false,
        true,
    );
    assert_ne!(px_chg, px_low);
}

#[test]
fn launcher_active_highlights_apps_pill_with_same_hit_zone() {
    let pal = GlassPalette::from_params(config_core::ThemePreference::Dark, 78, true);
    let (fonts, _) = glass_ui::fonts::load_fonts_for_pair("", "");
    let font = FontScale::from_pt(11);
    let mut icons = IconCache::new("hicolor");
    let sys = SysStatus::default();

    let (px_idle, z_idle) = paint_glass_bar(
        800, 42, 1, &pal, &fonts, font, &mut icons, &[], &[], &sys, "19:05", 0, false, None, false,
        true, false, true,
    );
    let (px_active, z_active) = paint_glass_bar(
        800, 42, 1, &pal, &fonts, font, &mut icons, &[], &[], &sys, "19:05", 0, false, None, true,
        true, false, true,
    );
    let l_idle = z_idle.iter().find(|z| z.hit == BarHit::Launcher).unwrap();
    let l_active = z_active.iter().find(|z| z.hit == BarHit::Launcher).unwrap();
    assert_eq!((l_idle.x, l_idle.w), (l_active.x, l_active.w));
    assert_ne!(px_idle, px_active);
}
