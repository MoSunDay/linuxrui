//! XDG desktop-entry scanner & catalog bridging `linuxrui`'s `desktop-entry`
//! parser into `xconsoler_core::hooks::AppCandidateMeta` and preserving full
//! launch fields (`Exec`, `Path`, `Icon`, `Terminal`, `DBusActivatable`) for
//! `launch-core`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use desktop_entry::{find_in_path, parse_desktop_entry, visible_entries, FilterEnv, LocatedEntry};
use xconsoler_core::hooks::{build_app_meta, AppCandidateMeta};
use xconsoler_core::matcher::Candidate;
use xconsoler_core::matcher_app;

const MAX_SCAN_DEPTH: usize = 8;
const MAX_DESKTOP_FILES: usize = 4096;

/// One visible desktop application with both `xconsoler-core` search metadata
/// and `launch-core` execution fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopAppRecord {
    pub meta: AppCandidateMeta,
    pub desktop_id: String,
    pub source_path: PathBuf,
    pub display_name: String,
    pub exec: Option<String>,
    pub working_dir: Option<PathBuf>,
    pub icon: Option<String>,
    pub terminal: bool,
    pub dbus_activatable: bool,
}

/// Immutable scanned catalog indexed for O(1) lookup on launch.
#[derive(Debug, Clone, Default)]
pub struct AppCatalog {
    pub records: Vec<DesktopAppRecord>,
    by_key: HashMap<(String, String), usize>,
    by_id: HashMap<String, usize>,
}

/// Default XDG `applications` search roots in spec priority order (deduped).
pub fn default_app_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    if let Some(home) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        push_unique(PathBuf::from(home).join("applications"));
    } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        push_unique(PathBuf::from(home).join(".local/share/applications"));
    }
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
    for part in data_dirs.split(':').filter(|s| !s.is_empty()) {
        push_unique(PathBuf::from(part).join("applications"));
    }
    dirs
}

/// Build an indexed [`AppCatalog`] directly from pre-scanned/cached records.
pub fn from_records(records: Vec<DesktopAppRecord>) -> AppCatalog {
    let mut by_key = HashMap::with_capacity(records.len());
    let mut by_id = HashMap::with_capacity(records.len());
    for (idx, rec) in records.iter().enumerate() {
        by_key.insert((rec.desktop_id.clone(), rec.meta.source.clone()), idx);
        by_id.entry(rec.desktop_id.clone()).or_insert(idx);
    }
    AppCatalog {
        records,
        by_key,
        by_id,
    }
}

/// Scan `.desktop` files across `roots` using `desktop-entry` filtering
/// (`Hidden`, `NoDisplay`, `OnlyShowIn`/`NotShowIn`, `TryExec`, directory
/// priority deduplication) and build an [`AppCatalog`].
pub fn scan_catalog(roots: &[PathBuf], locale: Option<&str>) -> AppCatalog {
    let desktops_env = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let path_env = std::env::var("PATH").ok();
    scan_catalog_with_env(roots, locale, desktops_env.as_deref(), path_env.as_deref())
}

/// Deterministic scan variant taking explicit environment values (ideal for tests).
pub fn scan_catalog_with_env(
    roots: &[PathBuf],
    locale: Option<&str>,
    current_desktop: Option<&str>,
    path_env: Option<&str>,
) -> AppCatalog {
    let mut located = Vec::new();
    let mut seen_files = 0usize;
    for (priority, root) in roots.iter().enumerate() {
        let prio = u8::try_from(priority).unwrap_or(u8::MAX);
        collect_dir(root, root, prio, 0, &mut seen_files, &mut located);
    }

    let env = FilterEnv {
        current_desktops: desktop_entry::parse_current_desktops(current_desktop),
        try_exec_available: |t: &str| find_in_path(t, path_env).is_some(),
    };

    let mut records = Vec::new();
    let mut by_key = HashMap::new();
    let mut by_id = HashMap::new();

    for loc in visible_entries(&located, &env) {
        let Some(name) = loc.entry.name.get(locale).map(str::to_string) else {
            continue;
        };
        let generic = loc.entry.generic_name.get(locale).map(str::to_string);
        let exec_hint = loc
            .entry
            .exec
            .as_deref()
            .and_then(|e| e.split_whitespace().next())
            .and_then(|w| Path::new(w).file_name())
            .map(|s| s.to_string_lossy().into_owned());

        let mut keywords: Vec<String> = loc.entry.keywords.get(locale).to_vec();
        // Preserve both unlocalized English and zh_CN/zh names as search aliases
        // so Chinese, English, and pinyin queries all resolve regardless of locale.
        for extra in [
            loc.entry.name.default_value(),
            loc.entry.name.locale_value("zh_CN"),
            loc.entry.name.locale_value("zh"),
        ]
        .into_iter()
        .flatten()
        {
            if extra != name && !keywords.iter().any(|k| k == extra) {
                keywords.push(extra.to_string());
            }
        }

        let source_str = loc.source_path.display().to_string();
        let meta = build_app_meta(
            loc.desktop_id.clone(),
            name.clone(),
            generic,
            exec_hint,
            loc.entry.icon.clone(),
            source_str.clone(),
            keywords,
            loc.entry.no_display,
        );
        let idx = records.len();
        by_key.insert((loc.desktop_id.clone(), source_str), idx);
        by_id.entry(loc.desktop_id.clone()).or_insert(idx);
        records.push(DesktopAppRecord {
            meta,
            desktop_id: loc.desktop_id.clone(),
            source_path: loc.source_path.clone(),
            display_name: name,
            exec: loc.entry.exec.clone(),
            working_dir: loc
                .entry
                .path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(PathBuf::from),
            icon: loc.entry.icon.clone(),
            terminal: loc.entry.terminal,
            dbus_activatable: loc.entry.d_bus_activatable,
        });
    }

    AppCatalog {
        records,
        by_key,
        by_id,
    }
}

/// Extract normalized `xconsoler-core` candidate metadata list from a catalog.
pub fn metas(catalog: &AppCatalog) -> Vec<AppCandidateMeta> {
    catalog.records.iter().map(|r| r.meta.clone()).collect()
}

/// Look up the full [`DesktopAppRecord`] corresponding to an [`AppCandidateMeta`].
pub fn find_record<'a>(
    catalog: &'a AppCatalog,
    meta: &AppCandidateMeta,
) -> Option<&'a DesktopAppRecord> {
    catalog
        .by_key
        .get(&(meta.id.clone(), meta.source.clone()))
        .or_else(|| catalog.by_id.get(&meta.id))
        .and_then(|&idx| catalog.records.get(idx))
}

/// Rank applications for headless `--query` compatibility with `m0-launcher`,
/// breaking ties by `--boost` launch frequency and then `desktop_id`.
pub fn rank_query_with_boost(
    catalog: &AppCatalog,
    query: &str,
    boost_ids: &[String],
    limit: usize,
) -> Vec<(String, String)> {
    let app_metas = metas(catalog);
    let mut boost_counts: HashMap<&str, usize> = HashMap::new();
    for id in boost_ids {
        *boost_counts.entry(id.as_str()).or_insert(0) += 1;
    }
    let mut ranked = matcher_app::rank_apps_scored(&app_metas, query, limit, query.trim().is_empty());
    ranked.sort_by(|(sa, ca), (sb, cb)| {
        let id_a = match ca {
            Candidate::App { id, .. } => id.as_str(),
            _ => "",
        };
        let id_b = match cb {
            Candidate::App { id, .. } => id.as_str(),
            _ => "",
        };
        let ba = boost_counts.get(id_a).copied().unwrap_or(0);
        let bb = boost_counts.get(id_b).copied().unwrap_or(0);
        sb.cmp(sa).then(bb.cmp(&ba)).then(id_a.cmp(id_b))
    });
    ranked
        .into_iter()
        .filter_map(|(_, cand)| match cand {
            Candidate::App { id, name, .. } => Some((id, name)),
            _ => None,
        })
        .collect()
}

fn collect_dir(
    root: &Path,
    dir: &Path,
    priority: u8,
    depth: usize,
    seen_files: &mut usize,
    out: &mut Vec<LocatedEntry>,
) {
    if depth > MAX_SCAN_DEPTH || *seen_files >= MAX_DESKTOP_FILES {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if *seen_files >= MAX_DESKTOP_FILES {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() && path.is_dir() {
            continue;
        }
        if ft.is_dir() {
            collect_dir(root, &path, priority, depth + 1, seen_files, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("desktop") {
            *seen_files += 1;
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(entry) = parse_desktop_entry(&text) else {
                continue;
            };
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let desktop_id = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("-");
            out.push(LocatedEntry {
                desktop_id,
                priority,
                source_path: path,
                entry,
            });
        }
    }
}
