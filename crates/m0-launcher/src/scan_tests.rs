//! Unit tests for the bounded applications-tree scanner (`scan.rs`).

use super::*;

fn limits() -> ScanLimits {
    ScanLimits::default()
}

fn small_limits(max_entries: usize, max_file_bytes: u64, max_cache: usize) -> ScanLimits {
    ScanLimits {
        max_file_bytes,
        max_entries,
        max_cache_entries: max_cache,
    }
}

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("m0-launcher-scan-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
}

fn entry_body(name: &str) -> String {
    format!("[Desktop Entry]\nType=Application\nName={name}\nExec=/bin/true\n")
}

fn ids(outcome: &ScanOutcome) -> Vec<String> {
    outcome
        .entries
        .iter()
        .map(|e| e.desktop_id.clone())
        .collect()
}

#[test]
fn desktop_id_derives_hyphenated_relative_path() {
    let root = Path::new("/share/applications");
    assert_eq!(
        desktop_id_for(root, Path::new("/share/applications/foo.desktop")),
        Some("foo.desktop".to_string())
    );
    assert_eq!(
        desktop_id_for(root, Path::new("/share/applications/kde4/kate.desktop")),
        Some("kde4-kate.desktop".to_string())
    );
    assert_eq!(
        desktop_id_for(root, Path::new("/share/applications/a/b/c/app.desktop")),
        Some("a-b-c-app.desktop".to_string())
    );
    assert_eq!(
        desktop_id_for(root, Path::new("/elsewhere/foo.desktop")),
        None
    );
    assert_eq!(desktop_id_for(root, root), None);
}

#[test]
fn missing_root_is_silently_empty() {
    let mut cache = empty_cache(&limits());
    let outcome = scan_roots(
        &[PathBuf::from("/nonexistent-m0-launcher")],
        &limits(),
        &mut cache,
    );
    assert!(outcome.entries.is_empty());
    assert!(outcome.issues.is_empty());
}

#[test]
fn nested_directories_yield_hyphenated_ids() {
    let dir = fixture("nested");
    fs::create_dir_all(dir.join("kde4")).unwrap();
    write(&dir.join("kate.desktop"), &entry_body("Kate"));
    write(&dir.join("kde4/kate.desktop"), &entry_body("Kate nested"));
    let mut cache = empty_cache(&limits());
    let outcome = scan_roots(std::slice::from_ref(&dir), &limits(), &mut cache);
    assert_eq!(ids(&outcome), vec!["kate.desktop", "kde4-kate.desktop"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn scan_order_is_sorted_not_readdir_order() {
    let dir = fixture("order");
    // Written in reverse; the scan must still report sorted by file name.
    write(&dir.join("z-app.desktop"), &entry_body("Z"));
    write(&dir.join("a-app.desktop"), &entry_body("A"));
    write(&dir.join("m-app.desktop"), &entry_body("M"));
    let mut cache = empty_cache(&limits());
    let outcome = scan_roots(std::slice::from_ref(&dir), &limits(), &mut cache);
    assert_eq!(
        ids(&outcome),
        vec!["a-app.desktop", "m-app.desktop", "z-app.desktop"]
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn priority_follows_root_order() {
    let first = fixture("prio-a");
    let second = fixture("prio-b");
    write(&first.join("app.desktop"), &entry_body("From first"));
    write(&second.join("app.desktop"), &entry_body("From second"));
    let mut cache = empty_cache(&limits());
    let outcome = scan_roots(&[first.clone(), second.clone()], &limits(), &mut cache);
    let prio: Vec<(u8, u8)> = outcome
        .entries
        .iter()
        .map(|e| {
            (
                e.priority,
                if e.entry.name.default_value() == Some("From first") {
                    0
                } else {
                    1
                },
            )
        })
        .collect();
    assert_eq!(prio, vec![(0, 0), (1, 1)]);
    fs::remove_dir_all(&first).unwrap();
    fs::remove_dir_all(&second).unwrap();
}

#[test]
fn oversized_file_is_rejected_not_truncated() {
    let dir = fixture("oversize");
    let body = format!(
        "[Desktop Entry]\nType=Application\nName=Big\nExec=/bin/true\n#pad{}\n",
        "x".repeat(64)
    );
    write(&dir.join("big.desktop"), &body);
    write(&dir.join("small.desktop"), &entry_body("Small"));
    let mut cache = empty_cache(&small_limits(100, 64, 100));
    let outcome = scan_roots(
        std::slice::from_ref(&dir),
        &small_limits(100, 64, 100),
        &mut cache,
    );
    assert_eq!(ids(&outcome), vec!["small.desktop"]);
    assert_eq!(outcome.issues.len(), 1);
    assert!(matches!(
        outcome.issues[0].kind,
        ScanIssueKind::TooLarge { limit: 64 }
    ));
    assert!(outcome.issues[0].path.ends_with("big.desktop"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn broken_and_invalid_utf8_files_are_isolated() {
    let dir = fixture("broken");
    write(&dir.join("good.desktop"), &entry_body("Good"));
    // Not valid UTF-8: read fails, must not abort the scan.
    fs::write(dir.join("binary.desktop"), b"\xff\xfe\x00not ini").unwrap();
    // Valid UTF-8 but no [Desktop Entry] group.
    write(&dir.join("nogroup.desktop"), "Name=Orphan\n");
    let mut cache = empty_cache(&limits());
    let outcome = scan_roots(std::slice::from_ref(&dir), &limits(), &mut cache);
    assert_eq!(ids(&outcome), vec!["good.desktop"]);
    assert_eq!(outcome.issues.len(), 2);
    let kinds: Vec<_> = outcome.issues.iter().map(|i| i.kind).collect();
    assert!(kinds.contains(&ScanIssueKind::Unreadable));
    assert!(kinds.contains(&ScanIssueKind::ParseFailed));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn entry_cap_stops_scan_with_one_diagnostic() {
    let dir = fixture("capped");
    for i in 0..4 {
        write(
            &dir.join(format!("app{i}.desktop")),
            &entry_body(&format!("App{i}")),
        );
    }
    let small = small_limits(2, 1 << 20, 100);
    let mut cache = empty_cache(&small);
    let outcome = scan_roots(std::slice::from_ref(&dir), &small, &mut cache);
    assert_eq!(outcome.entries.len(), 2);
    assert_eq!(outcome.issues.len(), 1);
    assert!(matches!(
        outcome.issues[0].kind,
        ScanIssueKind::TooManyEntries { limit: 2 }
    ));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn deep_trees_are_skipped_at_the_depth_cap() {
    let dir = fixture("deep");
    let mut deep = dir.clone();
    for _ in 0..(MAX_DIRECTORY_DEPTH + 2) {
        deep = deep.join("d");
    }
    fs::create_dir_all(&deep).unwrap();
    write(&deep.join("x.desktop"), &entry_body("Deep"));
    let mut cache = empty_cache(&limits());
    let outcome = scan_roots(std::slice::from_ref(&dir), &limits(), &mut cache);
    assert!(outcome.entries.is_empty());
    assert_eq!(outcome.issues.len(), 1);
    assert!(matches!(
        outcome.issues[0].kind,
        ScanIssueKind::TooDeep {
            limit: MAX_DIRECTORY_DEPTH
        }
    ));
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn symlinks_are_not_followed() {
    let dir = fixture("symlink");
    write(&dir.join("real.desktop"), &entry_body("Real"));
    #[allow(unsafe_code)]
    let link = {
        use std::os::unix::fs::symlink;
        symlink(dir.join("real.desktop"), dir.join("alias.desktop")).unwrap();
        dir.join("alias.desktop")
    };
    assert!(link.exists(), "sanity: symlink resolves");
    let mut cache = empty_cache(&limits());
    let outcome = scan_roots(std::slice::from_ref(&dir), &limits(), &mut cache);
    assert_eq!(ids(&outcome), vec!["real.desktop"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cache_hits_and_invalidates_by_file_signature() {
    let dir = fixture("cache");
    let file = dir.join("app.desktop");
    write(&file, &entry_body("One"));
    let meta = fs::metadata(&file).unwrap();
    let cache_cap = ScanLimits {
        max_cache_entries: 4,
        ..ScanLimits::default()
    };
    let mut cache = empty_cache(&cache_cap);
    let first = scan_roots(std::slice::from_ref(&dir), &cache_cap, &mut cache);
    assert_eq!(first.entries.len(), 1);
    // Signature unchanged: hit.
    assert!(cache_get(&cache, &file, meta.len(), meta.modified().ok()).is_some());
    // Signature changed (different size): miss.
    assert!(cache_get(&cache, &file, meta.len() + 1, meta.modified().ok()).is_none());
    // Unknown path: miss.
    assert!(cache_get(&cache, &dir.join("nope.desktop"), 1, None).is_none());
    // Rewrite -> new signature cached, old invalidated. The mtime is
    // forced because (size, mtime) is the cache signature and a
    // same-length rewrite inside one filesystem timestamp tick would
    // otherwise legitimately count as unchanged.
    write(&file, &entry_body("Two"));
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))
        .unwrap();
    let second = scan_roots(std::slice::from_ref(&dir), &cache_cap, &mut cache);
    assert_eq!(
        second.entries[0].entry.name.default_value(),
        Some("Two"),
        "rescan must reparse after the file changed"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cache_evicts_oldest_insert_beyond_cap() {
    let dir = fixture("evict");
    let a = dir.join("a.desktop");
    let b = dir.join("b.desktop");
    let c = dir.join("c.desktop");
    for (path, name) in [(&a, "A"), (&b, "B"), (&c, "C")] {
        write(path, &entry_body(name));
    }
    let capped = small_limits(100, 1 << 20, 2);
    let mut cache = empty_cache(&capped);
    let outcome = scan_roots(std::slice::from_ref(&dir), &capped, &mut cache);
    assert_eq!(
        outcome.entries.len(),
        3,
        "cap is on the cache, not the index"
    );
    // `a` was evicted when `c` was inserted; b and c stay.
    let meta = |p: &Path| fs::metadata(p).unwrap();
    assert!(cache_get(&cache, &a, meta(&a).len(), meta(&a).modified().ok()).is_none());
    assert!(cache_get(&cache, &b, meta(&b).len(), meta(&b).modified().ok()).is_some());
    assert!(cache_get(&cache, &c, meta(&c).len(), meta(&c).modified().ok()).is_some());
    fs::remove_dir_all(&dir).unwrap();
}
