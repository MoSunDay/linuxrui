//! Popup row model + index assembly for the launcher (pure layer).
//!
//! Pipeline: bounded scan (`scan.rs`, XDG desktop IDs + root priorities) ->
//! visibility filter (`desktop-entry`: desktop-ID dedup with `Hidden`
//! masking, `NoDisplay`, `OnlyShowIn`/`NotShowIn`, real TryExec lookup) ->
//! locale-resolved rows (name/comment/generic name/keywords/actions) sorted
//! by name. Ranking lives in `rank.rs` and consumes these rows.

use std::path::PathBuf;

use desktop_entry::{find_in_path, visible_entries, FilterEnv, LocatedEntry};

use crate::scan::{self, ScanIssue, ScanLimits};

/// One launchable extra from the entry's `[Desktop Action ...]` groups.
/// The UI consumes these in T3.2; the index only carries them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowAction {
    pub id: String,
    pub name: String,
    pub exec: String,
}

/// One popup row. Text fields are already locale-resolved; search inputs
/// (`name`, `generic_name`, `keywords`) feed `rank.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRow {
    pub desktop_id: String,
    pub name: String,
    pub comment: String,
    pub generic_name: String,
    pub keywords: Vec<String>,
    pub exec: String,
    pub icon: Option<String>,
    pub terminal: bool,
    /// `DBusActivatable` (T3.6, ADR 0008): the row is launchable over the
    /// session bus even with an empty Exec.
    pub d_bus_activatable: bool,
    pub actions: Vec<RowAction>,
}

/// Rows plus the scan's isolated problems (surfaced as a stderr summary).
#[derive(Debug, Default)]
pub struct IndexBuild {
    pub rows: Vec<AppRow>,
    pub issues: Vec<ScanIssue>,
}

/// Locale per the desktop-entry spec: `$LC_ALL` > `$LC_MESSAGES` > `$LANG`,
/// first set (non-empty) variable wins. An explicit `C`/`POSIX` value is a
/// terminal "unlocalized" answer — it must not fall through to the next
/// variable (POSIX: LC_ALL=C overrides LANG). Empty variables count as
/// unset. Pure core for tests.
pub fn locale_from(
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
) -> Option<String> {
    fn set(raw: Option<&str>) -> Option<&str> {
        raw.map(str::trim).filter(|v| !v.is_empty())
    }
    fn value(raw: &str) -> Option<String> {
        match raw {
            "C" | "POSIX" => None,
            other => Some(other.to_string()),
        }
    }
    set(lc_all)
        .or_else(|| set(lc_messages))
        .or_else(|| set(lang))
        .and_then(value)
}

/// [`locale_from`] for the process environment, falling back to `$M0_LANG` or
/// `$LANGUAGE` when `$LANG` is `C`/`C.UTF-8`/unset (common in Wayland sessions).
pub fn env_locale() -> Option<String> {
    let var = |k: &str| std::env::var(k).ok();
    let (all, messages, lang) = (var("LC_ALL"), var("LC_MESSAGES"), var("LANG"));
    if let Some(loc) = locale_from(all.as_deref(), messages.as_deref(), lang.as_deref()) {
        if !loc.starts_with("C.") && !loc.eq_ignore_ascii_case("c.utf8") {
            return Some(loc);
        }
    }
    if let Some(m0) = var("M0_LANG")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        return Some(m0);
    }
    if let Some(langs) = var("LANGUAGE") {
        for part in langs.split(':') {
            let p = part.trim();
            if !p.is_empty() && p != "C" && p != "POSIX" && !p.starts_with("C.") {
                return Some(p.to_string());
            }
        }
    }
    locale_from(all.as_deref(), messages.as_deref(), lang.as_deref())
}

/// Default XDG `applications` roots resolved from the process environment:
/// `$XDG_DATA_HOME` first, then `$XDG_DATA_DIRS` in order.
pub fn env_roots() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_else(|_| String::from("/"));
    let data_home = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(home).join(".local/share"));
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

/// Real TryExec resolution against the process `$PATH`: the binary must
/// exist and carry an executable bit (T3.1 replaces the always-false stub,
/// so entries with an available TryExec now show up).
pub fn try_exec_via_path(name: &str) -> bool {
    let path = std::env::var("PATH").ok();
    find_in_path(name, path.as_deref()).is_some()
}

/// Filter + localize scanned entries into rows. `env` supplies current
/// desktops and the TryExec resolver; `locale` drives the `Name` fallback
/// chain. Output is sorted by name (then desktop ID) so the empty-query
/// listing is reproducible.
pub fn rows_from_entries<F>(
    scanned: &[LocatedEntry],
    env: &FilterEnv<F>,
    locale: Option<&str>,
) -> Vec<AppRow>
where
    F: Fn(&str) -> bool,
{
    let mut rows: Vec<AppRow> = visible_entries(scanned, env)
        .into_iter()
        .map(|located| row_of(located, locale))
        // Launchable = a process plan (Exec) or a D-Bus activation plan
        // (T3.6: exec-less DBusActivatable entries are rows too).
        .filter(|row| !row.name.is_empty() && (!row.exec.is_empty() || row.d_bus_activatable))
        .collect();
    rows.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.desktop_id.cmp(&b.desktop_id))
    });
    rows
}

fn row_of(located: &LocatedEntry, locale: Option<&str>) -> AppRow {
    let entry = &located.entry;
    let actions = entry
        .actions
        .iter()
        .filter(|action| action.exec.as_deref().is_some_and(|exec| !exec.is_empty()))
        .map(|action| RowAction {
            id: action.id.clone(),
            name: action.name.get(locale).unwrap_or_default().to_string(),
            exec: action.exec.clone().unwrap_or_default(),
        })
        .collect();
    AppRow {
        desktop_id: located.desktop_id.clone(),
        name: entry.name.get(locale).unwrap_or_default().to_string(),
        comment: entry.comment.get(locale).unwrap_or_default().to_string(),
        generic_name: entry
            .generic_name
            .get(locale)
            .unwrap_or_default()
            .to_string(),
        keywords: entry.keywords.get(locale).to_vec(),
        exec: entry.exec.clone().unwrap_or_default(),
        icon: entry.icon.clone(),
        terminal: entry.terminal,
        d_bus_activatable: entry.d_bus_activatable,
        actions,
    }
}

/// Scan + filter with explicit limits (§9.3).
pub fn build_index_bounded(
    roots: &[PathBuf],
    current_desktops: &[String],
    locale: Option<&str>,
    limits: &ScanLimits,
) -> IndexBuild {
    let mut cache = scan::empty_cache(limits);
    let outcome = scan::scan_roots(roots, limits, &mut cache);
    let env = FilterEnv {
        current_desktops: current_desktops.to_vec(),
        try_exec_available: try_exec_via_path,
    };
    IndexBuild {
        rows: rows_from_entries(&outcome.entries, &env, locale),
        issues: outcome.issues,
    }
}

/// Scan + filter with the default §9.3 limits.
pub fn build_index(
    roots: &[PathBuf],
    current_desktops: &[String],
    locale: Option<&str>,
) -> IndexBuild {
    build_index_bounded(roots, current_desktops, locale, &ScanLimits::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn write_entry(dir: &Path, file: &str, body: &str) {
        if let Some(parent) = dir.join(file).parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(dir.join(file), body).unwrap();
    }

    fn fixture(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("m0-launcher-idx-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Build rows with a TryExec resolver the test controls.
    fn rows_with_tryexec(
        roots: &[PathBuf],
        current_desktops: &[&str],
        locale: Option<&str>,
        try_exec: fn(&str) -> bool,
    ) -> Vec<AppRow> {
        let mut cache = scan::empty_cache(&ScanLimits::default());
        let outcome = scan::scan_roots(roots, &ScanLimits::default(), &mut cache);
        let env = FilterEnv {
            current_desktops: current_desktops.iter().map(|s| s.to_string()).collect(),
            try_exec_available: try_exec,
        };
        rows_from_entries(&outcome.entries, &env, locale)
    }

    fn rows(dir: &Path, current_desktops: &[&str], locale: Option<&str>) -> Vec<AppRow> {
        rows_with_tryexec(
            std::slice::from_ref(&dir.to_path_buf()),
            current_desktops,
            locale,
            |_| true,
        )
    }

    fn names(rows: &[AppRow]) -> Vec<&str> {
        rows.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn locale_chain_lc_all_beats_lc_messages_beats_lang() {
        assert_eq!(
            locale_from(Some("zh_CN.UTF-8"), Some("de_DE"), Some("fr_FR")),
            Some("zh_CN.UTF-8".into())
        );
        assert_eq!(
            locale_from(None, Some("de_DE"), Some("fr_FR")),
            Some("de_DE".into())
        );
        assert_eq!(locale_from(None, None, Some("fr_FR")), Some("fr_FR".into()));
        assert_eq!(locale_from(Some("C"), Some("C"), Some("POSIX")), None);
        // Explicit C terminates the chain: no fallthrough to LANG.
        assert_eq!(locale_from(Some("C"), None, Some("zh_CN.UTF-8")), None);
        // Empty variables count as unset.
        assert_eq!(
            locale_from(Some(""), None, Some("de_DE")),
            Some("de_DE".into())
        );
        assert_eq!(locale_from(None, None, None), None);
        assert_eq!(locale_from(Some("  "), None, None), None);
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
        write_entry(
            &dir,
            "hidden.desktop",
            "[Desktop Entry]\nType=Application\nName=Hidden\nExec=/bin/true\nNoDisplay=true\n",
        );
        write_entry(
            &dir,
            "link.desktop",
            "[Desktop Entry]\nType=Link\nName=Link\nURL=https://example.com\n",
        );
        let rows = rows(&dir, &[], None);
        assert_eq!(names(&rows), vec!["Alpha", "Zeta"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn name_sort_ties_break_on_desktop_id() {
        let dir = fixture("tie");
        write_entry(
            &dir,
            "bbb.desktop",
            "[Desktop Entry]\nType=Application\nName=Same\nExec=/bin/true\n",
        );
        write_entry(
            &dir,
            "aaa.desktop",
            "[Desktop Entry]\nType=Application\nName=Same\nExec=/bin/true\n",
        );
        let rows = rows(&dir, &[], None);
        assert_eq!(
            rows.iter()
                .map(|r| r.desktop_id.as_str())
                .collect::<Vec<_>>(),
            vec!["aaa.desktop", "bbb.desktop"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn localized_name_comment_keywords_follow_fallback_chain() {
        let dir = fixture("locale");
        write_entry(
            &dir,
            "app.desktop",
            "[Desktop Entry]\nType=Application\nName=Editor\nName[zh_CN]=编辑器\nGenericName=Text Editor\nGenericName[zh]=文本编辑器\nComment=Edits text\nComment[zh_CN]=编辑文本\nKeywords=text;editor;文本;\nKeywords[zh_CN]=编辑;文本;\nExec=/bin/true\n",
        );
        // Exact zh_CN hit.
        let zh_cn = rows(&dir, &[], Some("zh_CN.UTF-8"));
        assert_eq!(names(&zh_cn), vec!["编辑器"]);
        assert_eq!(zh_cn[0].comment, "编辑文本");
        assert_eq!(zh_cn[0].generic_name, "文本编辑器");
        assert_eq!(zh_cn[0].keywords, vec!["编辑", "文本"]);
        // zh falls back to the zh entries for name (only zh_CN exists -> default)
        // but GenericName[zh] exists.
        let zh = rows(&dir, &[], Some("zh"));
        assert_eq!(zh[0].name, "Editor");
        assert_eq!(zh[0].generic_name, "文本编辑器");
        assert_eq!(zh[0].keywords, vec!["text", "editor", "文本"]);
        // Unset locale: defaults.
        let unset = rows(&dir, &[], None);
        assert_eq!(unset[0].name, "Editor");
        assert_eq!(unset[0].comment, "Edits text");
        // Unknown locale falls back to defaults.
        let fr = rows(&dir, &[], Some("fr_FR"));
        assert_eq!(fr[0].name, "Editor");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_show_in_matches_colon_separated_current_desktops() {
        let dir = fixture("onlyshowin");
        write_entry(&dir, "gnome.desktop", "[Desktop Entry]\nType=Application\nName=GNOME Only\nExec=/bin/true\nOnlyShowIn=GNOME;Unity;\n");
        write_entry(
            &dir,
            "sway.desktop",
            "[Desktop Entry]\nType=Application\nName=Sway Only\nExec=/bin/true\nOnlyShowIn=sway;\n",
        );
        write_entry(&dir, "excluded.desktop", "[Desktop Entry]\nType=Application\nName=Not In GNOME\nExec=/bin/true\nNotShowIn=GNOME;\n");
        // XDG_CURRENT_DESKTOP=GNOME:sway -> the colon list is the env's value.
        let both = rows(&dir, &["GNOME", "sway"], None);
        assert_eq!(names(&both), vec!["GNOME Only", "Sway Only"]);
        let gnome = rows(&dir, &["GNOME"], None);
        assert_eq!(names(&gnome), vec!["GNOME Only"]);
        let none = rows(&dir, &[], None);
        assert_eq!(
            names(&none),
            vec!["Not In GNOME"],
            "OnlyShowIn items hide without a matching desktop; NotShowIn only hides listed ones"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hidden_in_higher_priority_root_masks_the_id() {
        let home_root = fixture("mask-home");
        let dirs_root = fixture("mask-dirs");
        write_entry(
            &home_root,
            "app.desktop",
            "[Desktop Entry]\nType=Application\nName=Masked\nExec=/bin/true\nHidden=true\n",
        );
        write_entry(
            &dirs_root,
            "app.desktop",
            "[Desktop Entry]\nType=Application\nName=Visible\nExec=/bin/true\n",
        );
        let rows = rows_with_tryexec(&[home_root.clone(), dirs_root.clone()], &[], None, |_| true);
        assert!(
            rows.is_empty(),
            "Hidden=true in the winning root masks the whole desktop ID"
        );
        fs::remove_dir_all(&home_root).unwrap();
        fs::remove_dir_all(&dirs_root).unwrap();
    }

    #[test]
    fn duplicate_ids_dedupe_to_the_first_root() {
        let first = fixture("dup-a");
        let second = fixture("dup-b");
        write_entry(
            &first,
            "app.desktop",
            "[Desktop Entry]\nType=Application\nName=From first\nExec=/bin/true\n",
        );
        write_entry(
            &second,
            "app.desktop",
            "[Desktop Entry]\nType=Application\nName=From second\nExec=/bin/true\n",
        );
        let rows = rows_with_tryexec(&[first.clone(), second.clone()], &[], None, |_| true);
        assert_eq!(names(&rows), vec!["From first"]);
        fs::remove_dir_all(&first).unwrap();
        fs::remove_dir_all(&second).unwrap();
    }

    #[test]
    fn nested_directory_dedupes_by_hyphenated_id() {
        let first = fixture("nest-dup-a");
        let second = fixture("nest-dup-b");
        write_entry(
            &first,
            "org/app.desktop",
            "[Desktop Entry]\nType=Application\nName=First nested\nExec=/bin/true\n",
        );
        write_entry(
            &second,
            "org/app.desktop",
            "[Desktop Entry]\nType=Application\nName=Second nested\nExec=/bin/true\n",
        );
        let rows = rows_with_tryexec(&[first.clone(), second.clone()], &[], None, |_| true);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].desktop_id, "org-app.desktop");
        assert_eq!(rows[0].name, "First nested");
        fs::remove_dir_all(&first).unwrap();
        fs::remove_dir_all(&second).unwrap();
    }

    #[test]
    fn try_exec_filters_by_resolver() {
        let dir = fixture("tryexec");
        write_entry(
            &dir,
            "yes.desktop",
            "[Desktop Entry]\nType=Application\nName=Yes\nExec=/bin/true\nTryExec=present-bin\n",
        );
        write_entry(
            &dir,
            "no.desktop",
            "[Desktop Entry]\nType=Application\nName=No\nExec=/bin/true\nTryExec=missing-bin\n",
        );
        let none_available = rows_with_tryexec(std::slice::from_ref(&dir), &[], None, |_| false);
        assert!(none_available.is_empty());
        let all_available = rows_with_tryexec(std::slice::from_ref(&dir), &[], None, |n| {
            n == "present-bin"
        });
        assert_eq!(names(&all_available), vec!["Yes"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn actions_surface_localized_and_execless_dropped() {
        let dir = fixture("actions");
        write_entry(
            &dir,
            "app.desktop",
            "[Desktop Entry]\nType=Application\nName=App\nExec=/bin/true\nActions=New;Broken;\n\n[Desktop Action New]\nName=New Window\nName[zh_CN]=新建窗口\nExec=app --new\n\n[Desktop Action Broken]\nName=No Exec\n",
        );
        let localized = rows(&dir, &[], Some("zh_CN"));
        assert_eq!(localized.len(), 1);
        assert_eq!(
            localized[0].actions.len(),
            1,
            "action without Exec is dropped at the data layer"
        );
        assert_eq!(localized[0].actions[0].id, "New");
        assert_eq!(localized[0].actions[0].name, "新建窗口");
        assert_eq!(localized[0].actions[0].exec, "app --new");
        let unlocalized = rows(&dir, &[], None);
        assert_eq!(unlocalized[0].actions[0].name, "New Window");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn exec_less_dbus_activatable_rows_are_launchable() {
        // T3.6 (ADR 0008): DBusActivatable=true without Exec is a row; a
        // plain entry with an empty Exec stays filtered out.
        let dir = fixture("dbus-activatable");
        write_entry(
            &dir,
            "org.m0.MockApp.desktop",
            "[Desktop Entry]\nType=Application\nName=ZzDbus\nExec=\nDBusActivatable=true\n",
        );
        write_entry(
            &dir,
            "broken.desktop",
            "[Desktop Entry]\nType=Application\nName=Broken\nExec=\n",
        );
        let rows = rows(&dir, &[], None);
        assert_eq!(names(&rows), vec!["ZzDbus"]);
        assert!(rows[0].exec.is_empty());
        assert!(rows[0].d_bus_activatable);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn build_index_carries_scan_issues() {
        let dir = fixture("issues");
        write_entry(
            &dir,
            "good.desktop",
            "[Desktop Entry]\nType=Application\nName=Good\nExec=/bin/true\n",
        );
        write_entry(&dir, "bad.desktop", "Name=Orphan\n");
        let build = build_index(std::slice::from_ref(&dir), &[], None);
        assert_eq!(names(&build.rows), vec!["Good"]);
        assert_eq!(build.issues.len(), 1);
        assert!(matches!(
            build.issues[0].kind,
            crate::scan::ScanIssueKind::ParseFailed
        ));
        fs::remove_dir_all(&dir).unwrap();
    }
}
