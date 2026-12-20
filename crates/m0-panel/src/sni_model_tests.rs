use super::*;

fn item(name: &str, id: &str) -> SniItem {
    SniItem {
        bus_name: name.to_string(),
        path: ITEM_DEFAULT_PATH.to_string(),
        id: id.to_string(),
        ..SniItem::default()
    }
}

fn solid_icon(r: u8, g: u8, b: u8, a: u8) -> RgbaIcon {
    RgbaIcon {
        width: 2,
        height: 2,
        rgba: [r, g, b, a].repeat(4),
    }
}

#[test]
fn service_parsing_covers_both_dialects() {
    assert_eq!(
        parse_service("org.m0.SniMockA").unwrap(),
        ("org.m0.SniMockA".to_string(), ITEM_DEFAULT_PATH.to_string())
    );
    assert_eq!(
        parse_service("org.x/StatusNotifierItem").unwrap(),
        ("org.x".to_string(), "/StatusNotifierItem".to_string())
    );
    assert_eq!(
        parse_service("org.x/custom/menu").unwrap(),
        ("org.x".to_string(), "/custom/menu".to_string())
    );
    assert!(parse_service("").is_err());
    assert!(parse_service("/leading").is_err());
    assert!(parse_service("org.x/").is_err());
}

#[test]
fn re_registration_updates_in_place() {
    let mut m = SniModel::default();
    assert!(m.upsert(item("org.a", "A")));
    assert!(!m.upsert(item("org.a", "A")), "same item: no change");
    let mut refreshed = item("org.a", "A2");
    refreshed.title = "New Title".into();
    assert!(m.upsert(refreshed));
    assert_eq!(m.len(), 1);
    assert_eq!(m.chips(), vec!["A2".to_string()]);
}

#[test]
fn owner_vanish_removes_all_its_paths() {
    let mut m = SniModel::default();
    m.upsert(item("org.a", "A"));
    let mut second = item("org.a", "A2");
    second.path = "/custom".into();
    m.upsert(second);
    m.upsert(item("org.b", "B"));
    assert_eq!(m.len(), 3);
    let removed = m.remove_by_bus_name("org.a");
    assert_eq!(removed.len(), 2);
    assert!(removed.contains(&"org.a".to_string()));
    assert!(removed.contains(&"org.a/custom".to_string()));
    assert_eq!(m.registered_strings(), vec!["org.b".to_string()]);
}

#[test]
fn chip_falls_back_id_title_name() {
    let mut a = item("org.m0.SniMockA", "SNIID-A");
    assert_eq!(a.chip(), "SNIID-A");
    a.id = String::new();
    a.title = "Tray Thing".into();
    assert_eq!(a.chip(), "TRAY THING");
    a.title = String::new();
    assert_eq!(a.chip(), "?");
}

#[test]
fn display_patch_reaches_the_right_slot() {
    let mut m = SniModel::default();
    m.upsert(item("org.a", "A"));
    assert!(m.patch_display(
        "org.a",
        ITEM_DEFAULT_PATH,
        "ID".into(),
        "T".into(),
        "icon".into(),
        Some("/MenuBar".into()),
        false,
        None,
    ));
    assert!(!m.patch_display(
        "org.z",
        ITEM_DEFAULT_PATH,
        "X".into(),
        String::new(),
        String::new(),
        None,
        false,
        None,
    ));
    assert_eq!(m.items[0].menu.as_deref(), Some("/MenuBar"));
}

#[test]
fn redundant_system_tray_items_are_filtered_while_user_apps_stay() {
    let mk = |id: &str, icon: &str, path: &str| SniItem {
        bus_name: ":1.99".into(),
        path: path.into(),
        id: id.into(),
        title: id.into(),
        icon_name: icon.into(),
        menu: Some("/MenuBar".into()),
        ..SniItem::default()
    };
    assert!(SniModel::is_redundant_system_item(&mk(
        "nm-applet",
        "nm-signal-50",
        "/org/ayatana/NotificationItem/nm_applet"
    )));
    assert!(SniModel::is_redundant_system_item(&mk(
        "blueman",
        "blueman-tray",
        "/org/blueman/sni"
    )));
    assert!(SniModel::is_redundant_system_item(&mk(
        "livepatch",
        "livepatch",
        "/org/ayatana/NotificationItem/livepatch"
    )));
    assert!(SniModel::is_redundant_system_item(&mk(
        "software-update-available",
        "software-update-available",
        "/org/ayatana/NotificationItem/software_update_available"
    )));
    assert!(!SniModel::is_redundant_system_item(&mk(
        "wechat",
        "",
        "/StatusNotifierItem"
    )));
    assert!(!SniModel::is_redundant_system_item(&mk(
        "CopyQ_copyq",
        "",
        "/StatusNotifierItem"
    )));
    assert!(!SniModel::is_redundant_system_item(&mk(
        "Fcitx",
        "ior",
        "/StatusNotifierItem"
    )));
}

#[test]
fn sender_matching_resolves_well_known_items_and_reaps_by_unique_owner() {
    let mut m = SniModel::default();
    assert!(m.register(
        "org.kde.StatusNotifierItem-3059-1".into(),
        ITEM_DEFAULT_PATH.into(),
        Some(":1.73".into()),
    ));
    assert_eq!(
        m.find_by_sender(":1.73", ITEM_DEFAULT_PATH),
        Some((
            "org.kde.StatusNotifierItem-3059-1".into(),
            ITEM_DEFAULT_PATH.into()
        ))
    );
    assert!(m.patch_id(
        "org.kde.StatusNotifierItem-3059-1",
        ITEM_DEFAULT_PATH,
        "wechat".into()
    ));
    assert!(!m.register(
        "org.kde.StatusNotifierItem-3059-1".into(),
        ITEM_DEFAULT_PATH.into(),
        Some(":1.99".into()),
    ));
    assert_eq!(m.items()[0].id, "wechat");
    assert_eq!(
        m.find_by_sender(":1.99", ITEM_DEFAULT_PATH),
        Some((
            "org.kde.StatusNotifierItem-3059-1".into(),
            ITEM_DEFAULT_PATH.into()
        ))
    );
    let removed = m.remove_by_bus_name(":1.99");
    assert_eq!(removed, vec!["org.kde.StatusNotifierItem-3059-1"]);
    assert!(m.is_empty());
}

#[test]
fn blank_blink_burst_latches_continuously_until_window_activated_or_tray_clicked() {
    let mut m = SniModel::default();
    m.register(
        "org.kde.StatusNotifierItem-3059-1".into(),
        ITEM_DEFAULT_PATH.into(),
        Some(":1.73".into()),
    );
    m.patch_id(
        "org.kde.StatusNotifierItem-3059-1",
        ITEM_DEFAULT_PATH,
        "wechat".into(),
    );
    let green = solid_icon(7, 193, 96, 255);
    let transparent = solid_icon(0, 0, 0, 0);

    // Initial visible icon does not latch.
    assert!(m.patch_icon_at(
        "org.kde.StatusNotifierItem-3059-1",
        ITEM_DEFAULT_PATH,
        String::new(),
        None,
        Some(green.clone()),
        1_000,
    ));
    assert!(!m.has_attention_item());

    // WeChat flashes twice (visible -> transparent -> visible) and stops.
    assert!(m.patch_icon_at(
        "org.kde.StatusNotifierItem-3059-1",
        ITEM_DEFAULT_PATH,
        String::new(),
        None,
        Some(transparent),
        5_000,
    ));
    assert!(m.has_attention_item(), "blank frame must latch attention");
    assert!(m.patch_icon_at(
        "org.kde.StatusNotifierItem-3059-1",
        ITEM_DEFAULT_PATH,
        String::new(),
        None,
        Some(green.clone()),
        5_500,
    ));
    // Must stay latched after WeChat restores normal icon and stops emitting!
    assert!(m.has_attention_item());
    assert_eq!(m.items()[0].last_visible_icon_pixmap.as_deref(), Some(&green));

    // Activating the WeChat window clears the latch immediately.
    assert!(m.sync_active_windows(vec![("wechat".into(), "微信".into())], 8_000));
    assert!(!m.has_attention_item());
}

#[test]
fn pixmap_oscillation_latches_while_fcitx_icon_name_switch_never_latches() {
    let mut m = SniModel::default();
    m.register(":1.73".into(), ITEM_DEFAULT_PATH.into(), None);
    m.patch_id(":1.73", ITEM_DEFAULT_PATH, "wechat".into());
    let green = solid_icon(7, 193, 96, 255);
    let red_badge = solid_icon(240, 40, 40, 255);

    m.patch_icon_at(
        ":1.73",
        ITEM_DEFAULT_PATH,
        String::new(),
        None,
        Some(green.clone()),
        1_000,
    );
    assert!(!m.has_attention_item());
    m.patch_icon_at(
        ":1.73",
        ITEM_DEFAULT_PATH,
        String::new(),
        None,
        Some(red_badge),
        5_000,
    );
    assert!(
        !m.has_attention_item(),
        "single non-blank change alone does not latch"
    );
    m.patch_icon_at(
        ":1.73",
        ITEM_DEFAULT_PATH,
        String::new(),
        None,
        Some(green),
        5_500,
    );
    assert!(
        m.has_attention_item(),
        "A -> B -> A within 2.5s latches continuous blink"
    );
    assert!(m.clear_attention(":1.73", ITEM_DEFAULT_PATH, 6_000));
    assert!(!m.has_attention_item());

    // Fcitx5 switching IconName back and forth rapidly must NEVER latch.
    m.register(":1.49".into(), ITEM_DEFAULT_PATH.into(), None);
    m.patch_id(":1.49", ITEM_DEFAULT_PATH, "Fcitx".into());
    m.patch_icon_at(":1.49", ITEM_DEFAULT_PATH, "ior".into(), None, None, 10_000);
    assert!(
        !m.items()[1].had_icon,
        "unresolved theme icon_name alone must not lock blank icon slot"
    );
    m.patch_icon_at(
        ":1.49",
        ITEM_DEFAULT_PATH,
        "input-keyboard".into(),
        None,
        None,
        10_300,
    );
    m.patch_icon_at(":1.49", ITEM_DEFAULT_PATH, "ior".into(), None, None, 10_600);
    assert!(!m.has_attention_item());
}

#[test]
fn status_needs_attention_and_desktop_notification_latch_until_window_opened() {
    assert_eq!(
        SniStatus::parse("NeedsAttention"),
        SniStatus::NeedsAttention
    );
    assert_eq!(SniStatus::parse("passive"), SniStatus::Passive);
    assert_eq!(SniStatus::parse("Active"), SniStatus::Active);

    let mut m = SniModel::default();
    m.register(":1.73".into(), ITEM_DEFAULT_PATH.into(), None);
    m.patch_id(":1.73", ITEM_DEFAULT_PATH, "wechat".into());

    assert!(m.patch_status_at(":1.73", ITEM_DEFAULT_PATH, SniStatus::NeedsAttention, 1_000));
    assert!(m.has_attention_item());
    // Transient revert back to Active keeps latched blinking until user opens window.
    assert!(m.patch_status_at(":1.73", ITEM_DEFAULT_PATH, SniStatus::Active, 2_500));
    assert!(m.has_attention_item());
    assert!(m.sync_active_windows(vec![("wechat".into(), "微信".into())], 4_000));
    assert!(!m.has_attention_item());

    // Notification while window is active does not latch.
    assert!(!m.latch_matching_app("微信", "wechat", Some("wechat")));
    assert!(!m.has_attention_item());

    // Switch away -> notification latches immediately!
    m.sync_active_windows(vec![("google-chrome".into(), "Chrome".into())], 5_000);
    assert!(m.latch_matching_app("微信", "wechat", Some("wechat")));
    assert!(m.has_attention_item());
}

#[test]
fn service_with_sender_handles_leading_slash_dialect() {
    assert_eq!(
        parse_service_with_sender("/StatusNotifierItem", Some(":1.42")).unwrap(),
        (":1.42".into(), "/StatusNotifierItem".into())
    );
    assert!(parse_service_with_sender("/", Some(":1.42")).is_err());
    assert!(parse_service_with_sender("/StatusNotifierItem", None).is_err());
    assert_eq!(
        parse_service_with_sender("org.kde.StatusNotifierItem-3059-1", Some(":1.73")).unwrap(),
        (
            "org.kde.StatusNotifierItem-3059-1".into(),
            ITEM_DEFAULT_PATH.into()
        )
    );
}

#[test]
fn well_known_sni_name_filter_matches_existing_tray_items_only() {
    assert!(is_sni_well_known_name(
        "org.kde.StatusNotifierItem-1196056-1"
    ));
    assert!(is_sni_well_known_name(
        "org.freedesktop.StatusNotifierItem-42-1"
    ));
    assert!(!is_sni_well_known_name("org.kde.StatusNotifierItem-"));
    assert!(!is_sni_well_known_name("org.kde.StatusNotifierWatcher"));
    assert!(!is_sni_well_known_name(":1.380"));
    assert!(!is_sni_well_known_name("org.freedesktop.DBus"));

    let filtered = filter_existing_sni_names(vec![
        ":1.380".into(),
        "org.kde.StatusNotifierWatcher".into(),
        "org.kde.StatusNotifierItem-408429-1".into(),
        "org.kde.StatusNotifierItem-1196056-1".into(),
        "org.kde.StatusNotifierItem-1196056-1".into(),
        "org.freedesktop.StatusNotifierItem-99-1".into(),
    ]);
    assert_eq!(
        filtered,
        vec![
            "org.freedesktop.StatusNotifierItem-99-1",
            "org.kde.StatusNotifierItem-1196056-1",
            "org.kde.StatusNotifierItem-408429-1",
        ]
    );
}

#[test]
fn register_deduplicates_adopted_well_known_name_and_unique_sender_reregistration() {
    let mut m = SniModel::default();
    let (added, canonical) = m.register_canonical(
        "org.kde.StatusNotifierItem-2593-1".into(),
        ITEM_DEFAULT_PATH.into(),
        Some(":1.25".into()),
    );
    assert!(added);
    assert_eq!(canonical, "org.kde.StatusNotifierItem-2593-1");
    assert!(m.has_owner(
        "org.kde.StatusNotifierItem-2593-1",
        Some(":1.25"),
        ITEM_DEFAULT_PATH
    ));
    assert!(m.has_owner(":1.25", Some(":1.25"), ITEM_DEFAULT_PATH));

    // Same connection later re-registers via "/StatusNotifierItem" (unique sender):
    // must deduplicate into the existing well-known slot instead of creating a duplicate icon.
    let (added2, canonical2) = m.register_canonical(
        ":1.25".into(),
        ITEM_DEFAULT_PATH.into(),
        Some(":1.25".into()),
    );
    assert!(!added2);
    assert_eq!(canonical2, "org.kde.StatusNotifierItem-2593-1");
    assert_eq!(m.len(), 1);

    // Reverse order: unique sender registers first, then well-known adoption runs.
    let mut m2 = SniModel::default();
    assert!(m2.register(
        ":1.77".into(),
        ITEM_DEFAULT_PATH.into(),
        Some(":1.77".into())
    ));
    assert!(m2.has_owner(
        "org.kde.StatusNotifierItem-999-1",
        Some(":1.77"),
        ITEM_DEFAULT_PATH
    ));
    let (added3, canonical3) = m2.register_canonical(
        "org.kde.StatusNotifierItem-999-1".into(),
        ITEM_DEFAULT_PATH.into(),
        Some(":1.77".into()),
    );
    assert!(!added3);
    assert_eq!(canonical3, ":1.77");
    assert_eq!(m2.len(), 1);
}
