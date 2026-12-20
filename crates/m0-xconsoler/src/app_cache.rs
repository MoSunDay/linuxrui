//! Lightweight XDG disk caches for `m0-xconsoler` (`catalog.json` + `fonts.json`).
//!
//! Cold `--toggle` invocations validate a fast stat-only fingerprint in <1 ms
//! instead of re-reading 200+ `.desktop` files, re-probing `$PATH`, rebuilding
//! the 20k-entry pinyin table, or walking 400+ system font files twice.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use xconsoler_core::hooks::AppCandidateMeta;

use crate::app_provider::{self, AppCatalog, DesktopAppRecord};

const CATALOG_CACHE_VERSION: u32 = 1;
const FONT_CACHE_VERSION: u32 = 1;
const MAX_STAT_DEPTH: usize = 8;
const MAX_STAT_FILES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileStamp {
    path: String,
    secs: u64,
    nanos: u32,
    len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedAppRecord {
    id: String,
    name: String,
    generic_name: Option<String>,
    exec_hint: Option<String>,
    icon_name: Option<String>,
    source: String,
    keywords: Vec<String>,
    pinyin_initials: Vec<String>,
    keys: Vec<String>,
    no_display: bool,
    desktop_id: String,
    source_path: PathBuf,
    display_name: String,
    exec: Option<String>,
    working_dir: Option<PathBuf>,
    icon: Option<String>,
    terminal: bool,
    dbus_activatable: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct CatalogCacheFile {
    version: u32,
    locale: Option<String>,
    current_desktop: Option<String>,
    roots: Vec<PathBuf>,
    stamps: Vec<FileStamp>,
    records: Vec<CachedAppRecord>,
}

#[derive(Debug, Serialize, Deserialize)]
struct FontCacheFile {
    version: u32,
    font_family: String,
    font_cjk_family: String,
    font_mono_family: String,
    dir_stamps: Vec<FileStamp>,
    mono_paths: Vec<PathBuf>,
    ui_paths: Vec<PathBuf>,
}

fn cache_dir() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("m0-xconsoler"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|h| PathBuf::from(h).join(".cache/m0-xconsoler"))
}

fn stamp_meta(path: &Path, meta: &fs::Metadata) -> FileStamp {
    let (secs, nanos) = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs(), d.subsec_nanos()))
        .unwrap_or((0, 0));
    FileStamp {
        path: path.display().to_string(),
        secs,
        nanos,
        len: meta.len(),
    }
}

fn collect_desktop_stamps(roots: &[PathBuf]) -> Vec<FileStamp> {
    let mut out = Vec::new();
    let mut seen = 0usize;
    for root in roots {
        if let Ok(meta) = fs::metadata(root) {
            out.push(stamp_meta(root, &meta));
            walk_desktop_stamps(root, 0, &mut seen, &mut out);
        }
    }
    out
}

fn walk_desktop_stamps(dir: &Path, depth: usize, seen: &mut usize, out: &mut Vec<FileStamp>) {
    if depth > MAX_STAT_DEPTH || *seen >= MAX_STAT_FILES {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if *seen >= MAX_STAT_FILES {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            if let Ok(target_meta) = fs::metadata(&path) {
                if target_meta.is_dir() {
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) == Some("desktop") {
                    *seen += 1;
                    out.push(stamp_meta(&path, &target_meta));
                }
            }
            continue;
        }
        if ft.is_dir() {
            out.push(stamp_meta(&path, &meta));
            walk_desktop_stamps(&path, depth + 1, seen, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("desktop") {
            *seen += 1;
            out.push(stamp_meta(&path, &meta));
        }
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) {
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(value) else {
        return;
    };
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    if fs::write(&tmp, bytes).is_ok() {
        let _ = fs::rename(&tmp, path);
    }
}

fn to_cached(rec: &DesktopAppRecord) -> CachedAppRecord {
    CachedAppRecord {
        id: rec.meta.id.clone(),
        name: rec.meta.name.clone(),
        generic_name: rec.meta.generic_name.clone(),
        exec_hint: rec.meta.exec_hint.clone(),
        icon_name: rec.meta.icon_name.clone(),
        source: rec.meta.source.clone(),
        keywords: rec.meta.keywords.clone(),
        pinyin_initials: rec.meta.pinyin_initials.clone(),
        keys: rec.meta.keys.clone(),
        no_display: rec.meta.no_display,
        desktop_id: rec.desktop_id.clone(),
        source_path: rec.source_path.clone(),
        display_name: rec.display_name.clone(),
        exec: rec.exec.clone(),
        working_dir: rec.working_dir.clone(),
        icon: rec.icon.clone(),
        terminal: rec.terminal,
        dbus_activatable: rec.dbus_activatable,
    }
}

fn from_cached(c: CachedAppRecord) -> DesktopAppRecord {
    DesktopAppRecord {
        meta: AppCandidateMeta {
            id: c.id,
            name: c.name,
            generic_name: c.generic_name,
            exec_hint: c.exec_hint,
            icon_name: c.icon_name,
            source: c.source,
            keywords: c.keywords,
            pinyin_initials: c.pinyin_initials,
            keys: c.keys,
            no_display: c.no_display,
        },
        desktop_id: c.desktop_id,
        source_path: c.source_path,
        display_name: c.display_name,
        exec: c.exec,
        working_dir: c.working_dir,
        icon: c.icon,
        terminal: c.terminal,
        dbus_activatable: c.dbus_activatable,
    }
}

/// Load `AppCatalog` from disk when the stat-only `.desktop` fingerprint and
/// locale/desktop env match; otherwise scan fresh and atomically refresh cache.
pub fn load_or_scan_catalog(roots: &[PathBuf], locale: Option<&str>) -> AppCatalog {
    let current_desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let cache_path = cache_dir().map(|d| d.join("catalog.json"));
    let stamps = collect_desktop_stamps(roots);

    if let Some(path) = cache_path.as_deref() {
        if let Ok(bytes) = fs::read(path) {
            if let Ok(cached) = serde_json::from_slice::<CatalogCacheFile>(&bytes) {
                if cached.version == CATALOG_CACHE_VERSION
                    && cached.locale.as_deref() == locale
                    && cached.current_desktop == current_desktop
                    && cached.roots == roots
                    && cached.stamps == stamps
                {
                    let recs = cached.records.into_iter().map(from_cached).collect();
                    return app_provider::from_records(recs);
                }
            }
        }
    }

    let catalog = app_provider::scan_catalog(roots, locale);
    if let Some(path) = cache_path.as_deref() {
        let payload = CatalogCacheFile {
            version: CATALOG_CACHE_VERSION,
            locale: locale.map(str::to_string),
            current_desktop,
            roots: roots.to_vec(),
            stamps,
            records: catalog.records.iter().map(to_cached).collect(),
        };
        write_json_atomic(path, &payload);
    }
    catalog
}

fn collect_font_dir_stamps(dirs: &[PathBuf]) -> Vec<FileStamp> {
    let mut out = Vec::new();
    for dir in dirs {
        walk_dir_mtimes(dir, 0, 2, &mut out);
    }
    out
}

fn walk_dir_mtimes(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<FileStamp>) {
    let Ok(meta) = fs::metadata(dir) else {
        return;
    };
    if !meta.is_dir() {
        return;
    }
    out.push(stamp_meta(dir, &meta));
    if depth >= max_depth {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs: Vec<PathBuf> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            e.file_type().ok().filter(|ft| ft.is_dir()).map(|_| p)
        })
        .collect();
    subdirs.sort();
    for sub in subdirs {
        walk_dir_mtimes(&sub, depth + 1, max_depth, out);
    }
}

/// Load cached `(mono_paths, ui_paths)` when font config & font dir/subdir
/// mtimes match and every cached file still exists; otherwise compute & persist.
pub fn load_or_discover_font_paths(
    dirs: &[PathBuf],
    font_family: &str,
    font_cjk_family: &str,
    font_mono_family: &str,
    compute: impl FnOnce() -> (Vec<PathBuf>, Vec<PathBuf>),
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let cache_path = cache_dir().map(|d| d.join("fonts.json"));
    let dir_stamps = collect_font_dir_stamps(dirs);

    if let Some(path) = cache_path.as_deref() {
        if let Ok(bytes) = fs::read(path) {
            if let Ok(cached) = serde_json::from_slice::<FontCacheFile>(&bytes) {
                if cached.version == FONT_CACHE_VERSION
                    && cached.font_family == font_family
                    && cached.font_cjk_family == font_cjk_family
                    && cached.font_mono_family == font_mono_family
                    && cached.dir_stamps == dir_stamps
                    && !cached.mono_paths.is_empty()
                    && cached.mono_paths.iter().all(|p| p.is_file())
                    && cached.ui_paths.iter().all(|p| p.is_file())
                {
                    return (cached.mono_paths, cached.ui_paths);
                }
            }
        }
    }

    let (mono_paths, ui_paths) = compute();
    if let Some(path) = cache_path.as_deref() {
        let payload = FontCacheFile {
            version: FONT_CACHE_VERSION,
            font_family: font_family.to_string(),
            font_cjk_family: font_cjk_family.to_string(),
            font_mono_family: font_mono_family.to_string(),
            dir_stamps,
            mono_paths: mono_paths.clone(),
            ui_paths: ui_paths.clone(),
        };
        write_json_atomic(path, &payload);
    }
    (mono_paths, ui_paths)
}
