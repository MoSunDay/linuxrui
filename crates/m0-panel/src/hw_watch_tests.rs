use super::*;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn backlight_uevent_filter_matches_only_backlight_actions() {
    let valid = b"change@/devices/pci0000:00/drm/card1/intel_backlight\0ACTION=change\0DEVPATH=/devices/pci0000:00/drm/card1/intel_backlight\0SUBSYSTEM=backlight\0SOURCE=sysfs\0";
    assert!(is_backlight_uevent(valid));

    let hotkey = b"change@/devices/backlight\0ACTION=change\0SUBSYSTEM=backlight\0SOURCE=hotkey\0";
    assert!(is_backlight_uevent(hotkey));

    let added = b"add@/devices/backlight\0ACTION=add\0SUBSYSTEM=backlight\0";
    assert!(is_backlight_uevent(added));

    let removed = b"remove@/devices/backlight\0ACTION=remove\0SUBSYSTEM=backlight\0";
    assert!(is_backlight_uevent(removed));

    let power = b"change@/devices/power_supply/BAT1\0ACTION=change\0SUBSYSTEM=power_supply\0";
    assert!(!is_backlight_uevent(power));

    let drm = b"change@/devices/drm/card1\0ACTION=change\0SUBSYSTEM=drm\0";
    assert!(!is_backlight_uevent(drm));

    let bind_only = b"bind@/devices/backlight\0ACTION=bind\0SUBSYSTEM=backlight\0";
    assert!(!is_backlight_uevent(bind_only));

    assert!(!is_backlight_uevent(b""));
}

#[test]
fn classify_audio_event_filters_clients_and_maps_sink_and_server() {
    assert_eq!(
        classify_audio_event("Event 'change' on sink #143"),
        AudioEventKind::Volume
    );
    assert_eq!(
        classify_audio_event("Event 'new' on sink #144\n"),
        AudioEventKind::Topology
    );
    assert_eq!(
        classify_audio_event("Event 'remove' on sink #144"),
        AudioEventKind::Topology
    );
    assert_eq!(
        classify_audio_event("Event 'change' on server #0"),
        AudioEventKind::Topology
    );
    // Read-only `wpctl` / `pactl` calls generate client events; must stay None.
    assert_eq!(
        classify_audio_event("Event 'new' on client #3387"),
        AudioEventKind::None
    );
    assert_eq!(
        classify_audio_event("Event 'remove' on client #3387"),
        AudioEventKind::None
    );
    assert_eq!(
        classify_audio_event("Event 'change' on card #142"),
        AudioEventKind::None
    );
    assert_eq!(
        classify_audio_event("Event 'change' on sink-input #208"),
        AudioEventKind::None
    );
    assert_eq!(
        classify_audio_event("Connection failure: Connection refused"),
        AudioEventKind::None
    );
}

#[test]
fn drain_lines_handles_split_chunks_and_coalesces_batch() {
    let mut buf = Vec::new();
    assert_eq!(
        drain_lines_and_classify(&mut buf, b"Event 'change' on si"),
        AudioEventKind::None
    );
    assert_eq!(
        drain_lines_and_classify(
            &mut buf,
            b"nk #143\nEvent 'new' on client #9\nEvent 'change' on sink #143\nEvent 'new' on s"
        ),
        AudioEventKind::Volume
    );
    assert_eq!(
        drain_lines_and_classify(&mut buf, b"ink #144\n"),
        AudioEventKind::Topology
    );
    assert!(buf.is_empty());
}

#[test]
fn audio_retry_backoff_is_bounded() {
    assert_eq!(audio_retry_backoff(0), Duration::from_secs(2));
    assert_eq!(audio_retry_backoff(1), Duration::from_secs(5));
    assert_eq!(audio_retry_backoff(2), Duration::from_secs(15));
    assert_eq!(audio_retry_backoff(3), Duration::from_secs(30));
    assert_eq!(audio_retry_backoff(99), Duration::from_secs(30));
}

#[test]
fn audio_server_presence_check_detects_env_and_runtime_sockets() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "m0-panel-audio-detect-{}-{stamp}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&tmp);

    assert!(!audio_server_present_in(None, None));
    assert!(!audio_server_present_in(Some("  "), Some(&tmp)));
    assert!(audio_server_present_in(Some("unix:/tmp/pa"), Some(&tmp)));

    fs::write(tmp.join("pipewire-0"), b"").unwrap();
    assert!(audio_server_present_in(None, Some(&tmp)));
    let _ = fs::remove_file(tmp.join("pipewire-0"));
    assert!(!audio_server_present_in(None, Some(&tmp)));

    fs::create_dir_all(tmp.join("pulse")).unwrap();
    fs::write(tmp.join("pulse").join("native"), b"").unwrap();
    assert!(audio_server_present_in(None, Some(&tmp)));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn backlight_watch_opens_and_drains_without_blocking() {
    if let Some(watch) = BacklightWatch::open() {
        assert!(!watch.drain_backlight_change());
    }
}
