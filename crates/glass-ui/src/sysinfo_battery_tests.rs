use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn make_temp_sysfs(label: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("glass-ui-bat-{label}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_supply(root: &Path, name: &str, files: &[(&str, &str)]) {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    for (k, v) in files {
        fs::write(dir.join(k), format!("{v}\n")).unwrap();
    }
}

#[test]
fn surface_sysfs_ignores_hid_device_battery_and_reads_builtin_bat1() {
    let root = make_temp_sysfs("surface");
    write_supply(&root, "ADP1", &[("type", "Mains"), ("online", "1")]);
    write_supply(
        &root,
        "BAT1",
        &[
            ("type", "Battery"),
            ("status", "Charging"),
            ("capacity", "27"),
            ("present", "1"),
            ("energy_now", "13920000"),
            ("energy_full", "50700000"),
            ("energy_full_design", "46530000"),
            ("power_now", "30005000"),
            ("cycle_count", "1"),
        ],
    );
    write_supply(
        &root,
        "hid-0018:04F3:4374.0001-battery",
        &[
            ("type", "Battery"),
            ("scope", "Device"),
            ("status", "Unknown"),
            ("capacity", "0"),
            ("present", "0"),
        ],
    );

    let detail = read_battery_detail_from(&root).expect("built-in BAT1 detected");
    assert_eq!(detail.status.percent, 27);
    assert_eq!(detail.status.state, BatteryState::Charging);
    assert!(detail.status.ac_online);
    assert!(detail.status.is_charging());
    assert!(detail.status.is_plugged_in());
    assert_eq!(detail.units.len(), 1);
    assert_eq!(detail.units[0].name, "BAT1");
    assert_eq!(detail.power_uw, Some(30_005_000));
    assert_eq!(detail.time_remaining_mins, Some(74));
    assert_eq!(detail.health_pct, Some(100));
    assert_eq!(detail.cycle_count, Some(1));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn desktop_with_only_peripheral_batteries_returns_none() {
    let root = make_temp_sysfs("desktop");
    write_supply(
        &root,
        "hidpp_battery_0",
        &[
            ("type", "Battery"),
            ("scope", "Device"),
            ("status", "Discharging"),
            ("capacity", "85"),
            ("present", "1"),
        ],
    );
    write_supply(
        &root,
        "hid-aa:bb:cc-battery",
        &[
            ("type", "Battery"),
            ("status", "Discharging"),
            ("capacity", "60"),
            ("present", "1"),
        ],
    );
    write_supply(&root, "AC", &[("type", "Mains"), ("online", "1")]);

    assert_eq!(read_battery_detail_from(&root), None);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn non_bat_named_arm_or_mac_battery_falls_back_to_charge_and_current() {
    let root = make_temp_sysfs("arm");
    write_supply(
        &root,
        "qcom-battmgr-bat",
        &[
            ("type", "Battery"),
            ("scope", "System"),
            ("status", "Discharging"),
            ("present", "1"),
            ("charge_now", "2500000"),
            ("charge_full", "5000000"),
            ("charge_full_design", "5500000"),
            ("voltage_now", "12000000"),
            ("current_now", "-1000000"),
        ],
    );

    let detail = read_battery_detail_from(&root).expect("ARM built-in battery detected");
    assert_eq!(detail.status.percent, 50);
    assert_eq!(detail.status.state, BatteryState::Discharging);
    assert!(!detail.status.ac_online);
    assert_eq!(detail.energy_now_uwh, Some(30_000_000));
    assert_eq!(detail.energy_full_uwh, Some(60_000_000));
    assert_eq!(detail.power_uw, Some(12_000_000));
    assert_eq!(detail.time_remaining_mins, Some(150));
    assert_eq!(detail.health_pct, Some(91));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn skips_absent_bat0_and_aggregates_dual_builtin_batteries() {
    let root = make_temp_sysfs("dual");
    write_supply(&root, "BAT0", &[("type", "Battery"), ("present", "0")]);
    write_supply(
        &root,
        "BAT1",
        &[
            ("type", "Battery"),
            ("present", "1"),
            ("status", "Full"),
            ("capacity", "100"),
            ("energy_now", "18000000"),
            ("energy_full", "18000000"),
            ("power_now", "0"),
        ],
    );
    write_supply(
        &root,
        "BAT2",
        &[
            ("type", "Battery"),
            ("present", "1"),
            ("status", "Discharging"),
            ("capacity", "20"),
            ("energy_now", "10800000"),
            ("energy_full", "54000000"),
            ("power_now", "14400000"),
        ],
    );

    let detail = read_battery_detail_from(&root).expect("dual batteries detected");
    assert_eq!(detail.units.len(), 2);
    // Weighted by energy: (18 + 10.8) / (18 + 54) = 28.8 / 72 = 40%
    assert_eq!(detail.status.percent, 40);
    assert_eq!(detail.status.state, BatteryState::Discharging);
    // 28.8 Wh / 14.4 W = 2h = 120m
    assert_eq!(detail.time_remaining_mins, Some(120));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn surface_smart_charging_not_charging_on_ac() {
    let root = make_temp_sysfs("smart");
    write_supply(&root, "ADP1", &[("type", "Mains"), ("online", "1")]);
    write_supply(
        &root,
        "BAT1",
        &[
            ("type", "Battery"),
            ("present", "1"),
            ("status", "Not charging"),
            ("capacity", "80"),
        ],
    );

    let detail = read_battery_detail_from(&root).expect("smart-charging battery detected");
    assert_eq!(detail.status.percent, 80);
    assert_eq!(detail.status.state, BatteryState::NotCharging);
    assert!(detail.status.ac_online);
    assert!(!detail.status.is_charging());
    assert!(detail.status.is_plugged_in());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ac_online_overrides_transient_discharging_and_unknown_at_charge_threshold() {
    // Reproduces Surface / laptop 80% smart-charging threshold behavior:
    // ADP1 remains online=1 while BAT1 transiently reports Discharging or Unknown.
    for raw_status in ["Discharging", "Unknown"] {
        let root = make_temp_sysfs(&format!("ac-threshold-{raw_status}"));
        write_supply(&root, "ADP1", &[("type", "Mains"), ("online", "1")]);
        write_supply(
            &root,
            "BAT1",
            &[
                ("type", "Battery"),
                ("present", "1"),
                ("status", raw_status),
                ("capacity", "78"),
                ("energy_now", "39330000"),
                ("energy_full", "50170000"),
                ("power_now", "1446000"),
            ],
        );

        let detail = read_battery_detail_from(&root).expect("battery detected");
        assert_eq!(detail.status.percent, 78);
        assert_eq!(detail.status.state, BatteryState::NotCharging);
        assert!(detail.status.ac_online);
        assert!(detail.status.is_plugged_in());
        assert!(!detail.status.is_charging());
        assert_eq!(
            detail.time_remaining_mins, None,
            "must not estimate time-to-empty while AC is online"
        );

        let _ = fs::remove_dir_all(&root);
    }

    // Once AC is actually unplugged (online=0), Discharging reports normally.
    let root = make_temp_sysfs("ac-offline-discharging");
    write_supply(&root, "ADP1", &[("type", "Mains"), ("online", "0")]);
    write_supply(
        &root,
        "usb-peripheral",
        &[("type", "USB"), ("scope", "Device"), ("online", "1")],
    );
    write_supply(
        &root,
        "BAT1",
        &[
            ("type", "Battery"),
            ("present", "1"),
            ("status", "Discharging"),
            ("capacity", "78"),
            ("energy_now", "39330000"),
            ("energy_full", "50170000"),
            ("power_now", "10000000"),
        ],
    );

    let detail = read_battery_detail_from(&root).expect("battery detected");
    assert_eq!(detail.status.state, BatteryState::Discharging);
    assert!(!detail.status.ac_online);
    assert!(!detail.status.is_plugged_in());
    assert_eq!(detail.time_remaining_mins, Some(236));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn formats_durations_cleanly_in_zh_and_en() {
    assert_eq!(format_duration(74, true), "1 小时 14 分钟");
    assert_eq!(format_duration(120, true), "2 小时");
    assert_eq!(format_duration(45, true), "45 分钟");
    assert_eq!(format_duration(74, false), "1h 14m");
    assert_eq!(format_duration(120, false), "2h");
    assert_eq!(format_duration(45, false), "45m");
}
