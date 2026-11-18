//! Offline application index for the launcher popup (pure filesystem reads).
//!
//! Scans one or more `applications` roots for `*.desktop` files through the
//! `desktop-entry` crate (parsing + visibility filtering) and turns the
//! visible entries into popup rows sorted by name, mirroring the M0 shell's
//! appfinder ordering.

use std::fs;
use std::path::{Path, PathBuf};

use desktop_entry::{parse_desktop_entry, visible_entries, EntryType, FilterEnv, LocatedEntry};

/// One popup row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRow {
    pub desktop_id: String,
    pub name: String,
    pub comment: String,
    pub exec: String,
    pub terminal: bool,
}

/// Default XDG `applications` roots resolved from the process environment.
pub fn env_roots() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_else(|_| String::from("/"));
    let data_home = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(&home).join(".local/share"));
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| String::from("/usr/local/share:/usr/share"));
    let mut roots = vec![data_home];
    roots.extend(
        data_dirs
            .split(':')
            .filter(|p| !p.is_empty())
            .map(PathBuf::from),
    );
    roots.iter().map(|r| r.join("applications")).collect()
}

/// Parse one root directory into located entries. Unreadable files are
/// skipped: a launcher must never fail because one desktop file is broken.
pub fn scan_root(root: &Path) -> Vec<LocatedEntry> {
    let Ok(dir) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for file in dir.flatten() {
        let path = file.path();
        if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
            continue;
        }
        let Some(desktop_id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        if let Ok(entry) = parse_desktop_entry(&text) {
            entries.push(LocatedEntry {
                entry,
                desktop_id: desktop_id.to_string(),
                source_path: path,
                priority: 0,
            });
        }
    }
    entries
}

/// Build the popup rows: visibility filter + name sort.
pub fn rows_from_entries(scanned: &[LocatedEntry], current_desktops: &[String]) -> Vec<AppRow> {
    let env = FilterEnv {
        current_desktops: current_desktops.to_vec(),
        try_exec_available: |_name| false,
    };
    let mut rows: Vec<AppRow> = visible_entries(scanned, &env)
        .into_iter()
        .filter(|e| {
            e.entry
                .entry_type
                .as_ref()
                .is_some_and(EntryType::is_application)
        })
        .map(row_of)
        .filter(|row| !row.name.is_empty() && !row.exec.is_empty())
        .collect();
    rows.sort_by_key(|r| r.name.to_lowercase());
    rows
}

fn row_of(located: &LocatedEntry) -> AppRow {
    let entry = &located.entry;
    AppRow {
        desktop_id: located.desktop_id.clone(),
        name: entry.name.get(None).unwrap_or_default().to_string(),
        comment: entry.comment.get(None).unwrap_or_default().to_string(),
        exec: entry.exec.clone().unwrap_or_default(),
        terminal: entry.terminal,
    }
}

/// Convenience: scan + filter a list of roots.
pub fn build_index(roots: &[PathBuf], current_desktops: &[String]) -> Vec<AppRow> {
    let scanned: Vec<LocatedEntry> = roots.iter().flat_map(|r| scan_root(r)).collect();
    rows_from_entries(&scanned, current_desktops)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_entry(dir: &Path, file: &str, body: &str) {
        fs::write(dir.join(file), body).unwrap();
    }

    fn fixture(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("m0-launcher-idx-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rows_are_visible_apps_sorted_by_name() {
        let dir = fixture("sorted");
        write_entry(
            &dir,
            "zeta.desktop",
            "[Desktop Entry]\nType=Application\nName=Zeta\nExec=/bin/true\n",
        );
        write_entry(
            &dir,
            "alpha.desktop",
            "[Desktop Entry]\nType=Application\nName=Alpha\nExec=/bin/true\n",
        );
        // hidden: NoDisplay
        write_entry(
            &dir,
            "hidden.desktop",
            "[Desktop Entry]\nType=Application\nName=Hidden\nExec=/bin/true\nNoDisplay=true\n",
        );
        // not an application
        write_entry(
            &dir,
            "link.desktop",
            "[Desktop Entry]\nType=Link\nName=Link\nURL=https://example.com\n",
        );
        let rows = build_index(std::slice::from_ref(&dir), &[]);
        let names: Vec<_> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "Zeta"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn try_exec_unavailable_rows_are_filtered() {
        // We resolve TryExec as unavailable (no PATH scanning at popup build
        // time), so entries carrying TryExec must not appear.
        let dir = fixture("tryexec");
        write_entry(
            &dir,
            "with-tryexec.desktop",
            "[Desktop Entry]\nType=Application\nName=WithTryExec\nExec=/bin/true\nTryExec=/nonexistent/binary\n",
        );
        let rows = build_index(std::slice::from_ref(&dir), &[]);
        assert!(rows.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scan_root_skips_broken_files_and_missing_dirs() {
        let dir = fixture("broken");
        write_entry(
            &dir,
            "good.desktop",
            "[Desktop Entry]\nType=Application\nName=Good\nExec=/bin/true\n",
        );
        fs::write(dir.join("bad.desktop"), "not an ini at all\x00\u{ff}").unwrap();
        assert!(scan_root(&dir).len() == 1);
        // missing root is not an error
        assert!(scan_root(Path::new("/nonexistent-m0-launcher")).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
