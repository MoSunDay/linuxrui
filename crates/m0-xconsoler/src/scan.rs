//! Lightweight desktop-entry scanner bridging `linuxrui`'s `desktop-entry`
//! parser into `xconsoler_core::hooks::AppCandidateMeta`.

use std::fs;
use std::path::{Path, PathBuf};

use desktop_entry::{find_in_path, parse_desktop_entry, visible_entries, FilterEnv, LocatedEntry};
use xconsoler_core::hooks::{build_app_meta, AppCandidateMeta};

/// Default XDG `applications` search roots in priority order.
pub fn default_app_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(home).join("applications"));
    } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
    for part in data_dirs.split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(part).join("applications"));
    }
    dirs
}

/// Scan `.desktop` files via `desktop-entry` and convert them into
/// `xconsoler_core::hooks::AppCandidateMeta`.
pub fn scan_apps_in_dirs(roots: &[PathBuf]) -> Vec<AppCandidateMeta> {
    let mut located = Vec::new();
    for (priority, root) in roots.iter().enumerate() {
        let prio = u8::try_from(priority).unwrap_or(u8::MAX);
        collect_dir(root, root, prio, &mut located);
    }
    let desktops_env = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let path_env = std::env::var("PATH").ok();
    let env = FilterEnv {
        current_desktops: desktop_entry::parse_current_desktops(desktops_env.as_deref()),
        try_exec_available: |t: &str| find_in_path(t, path_env.as_deref()).is_some(),
    };
    let locale = std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LC_MESSAGES"))
        .or_else(|_| std::env::var("LANG"))
        .ok();
    let loc_ref = locale.as_deref();

    visible_entries(&located, &env)
        .into_iter()
        .filter_map(|loc| {
            let name = loc.entry.name.get(loc_ref)?.to_string();
            let generic = loc.entry.generic_name.get(loc_ref).map(str::to_string);
            let exec_hint = loc
                .entry
                .exec
                .as_deref()
                .and_then(|e| e.split_whitespace().next())
                .and_then(|w| Path::new(w).file_name())
                .map(|s| s.to_string_lossy().into_owned());
            let keywords: Vec<String> = loc.entry.keywords.get(loc_ref).to_vec();
            Some(build_app_meta(
                loc.desktop_id.clone(),
                name,
                generic,
                exec_hint,
                loc.entry.icon.clone(),
                loc.source_path.display().to_string(),
                keywords,
                loc.entry.no_display,
            ))
        })
        .collect()
}

fn collect_dir(root: &Path, dir: &Path, priority: u8, out: &mut Vec<LocatedEntry>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_dir(root, &path, priority, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("desktop") {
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

#[cfg(test)]
mod tests {
    use super::*;
    use xconsoler_core::matcher_app;

    #[test]
    fn scan_apps_in_dirs_parses_desktop_entry_into_xconsoler_meta() {
        let dir = std::env::temp_dir().join(format!("m0-xc-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("wechat.desktop"),
            "[Desktop Entry]\nType=Application\nName=WeChat\nName[zh_CN]=微信\nGenericName=IM\nExec=wechat %u\nKeywords=wx;chat;\n",
        )
        .unwrap();
        let apps = scan_apps_in_dirs(std::slice::from_ref(&dir));
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].id, "wechat.desktop");
        assert!(!matcher_app::rank_apps(&apps, "wx", 5, false).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
