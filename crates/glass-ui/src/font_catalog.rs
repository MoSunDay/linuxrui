//! Pure installed-font catalog discovery, family cycling, and exact file lookup
//! for unified UI / CJK / Monospace fonts.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use config_core::{DEFAULT_CJK_FONT_FAMILY, DEFAULT_FONT_FAMILY, DEFAULT_MONO_FONT_FAMILY};

/// Curated, de-duplicated lists of selectable font families for the settings UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontCatalog {
    pub ui: Vec<String>,
    pub cjk: Vec<String>,
    pub mono: Vec<String>,
}

const UI_PRIORITY: &[&str] = &[
    "Inter",
    "Noto Sans",
    "Ubuntu Sans",
    "Ubuntu",
    "DejaVu Sans",
    "Liberation Sans",
    "Cantarell",
    "Nimbus Sans",
    "Noto Serif",
    "DejaVu Serif",
    "Liberation Serif",
];

const CJK_PRIORITY: &[&str] = &[
    "Noto Sans CJK SC DemiLight",
    "Noto Sans CJK SC",
    "Noto Sans CJK SC Light",
    "Noto Sans CJK SC Medium",
    "Noto Serif CJK SC",
    "PingFang SC",
    "Maple Mono Normal NF CN",
    "Noto Sans Mono CJK SC",
    "Droid Sans Fallback",
];

const MONO_PRIORITY: &[&str] = &[
    "Maple Mono Normal NF CN",
    "DejaVu Sans Mono",
    "Ubuntu Sans Mono",
    "Ubuntu Mono",
    "Noto Sans Mono CJK SC",
    "Noto Mono",
    "Liberation Mono",
    "JetBrains Mono",
    "Fira Code",
    "Cascadia Code",
    "Hack",
    "Iosevka",
    "Courier 10 Pitch",
    "Nimbus Mono PS",
];

const EXTREME_WEIGHT_SUFFIXES: &[&str] = &[
    " Black",
    " Thin",
    " ExtraLight",
    " ExtraBold",
    " SemiBold",
    " Bold",
    " Italic",
    " Oblique",
];

const UI_SKIP_SUFFIXES: &[&str] = &[
    " Black",
    " Thin",
    " ExtraLight",
    " ExtraBold",
    " SemiBold",
    " Light",
    " Medium",
    " DemiLight",
    " Narrow",
    " Condensed",
    " Display",
];

const VALID_FONT_EXTS: &[&str] = &["ttf", "otf", "ttc", "otb"];

/// Pure deterministic offline catalog used as fallback and in unit tests.
pub fn default_catalog(current_ui: &str, current_cjk: &str, current_mono: &str) -> FontCatalog {
    let ui_base = [
        "Inter",
        "Noto Sans",
        "Ubuntu Sans",
        "DejaVu Sans",
        "Liberation Sans",
    ];
    let cjk_base = [
        "Noto Sans CJK SC DemiLight",
        "Noto Sans CJK SC",
        "Noto Sans CJK SC Light",
        "Noto Sans CJK SC Medium",
        "Noto Serif CJK SC",
        "Maple Mono Normal NF CN",
        "Droid Sans Fallback",
    ];
    let mono_base = [
        "Maple Mono Normal NF CN",
        "DejaVu Sans Mono",
        "Ubuntu Sans Mono",
        "Ubuntu Mono",
        "Noto Sans Mono CJK SC",
        "Liberation Mono",
    ];
    FontCatalog {
        ui: ensure_present(&ui_base.map(String::from), current_ui, DEFAULT_FONT_FAMILY),
        cjk: ensure_present(
            &cjk_base.map(String::from),
            current_cjk,
            DEFAULT_CJK_FONT_FAMILY,
        ),
        mono: ensure_present(
            &mono_base.map(String::from),
            current_mono,
            DEFAULT_MONO_FONT_FAMILY,
        ),
    }
}

/// Discover installed UI, CJK, and Monospace fonts via `fc-list`, falling back
/// cleanly to [`default_catalog`] when fontconfig is unavailable.
pub fn discover_catalog(current_ui: &str, current_cjk: &str, current_mono: &str) -> FontCatalog {
    let fallback = default_catalog(current_ui, current_cjk, current_mono);
    let ui_raw = run_fc_list(&[":spacing=0", "family"]);
    let cjk_raw = run_fc_list(&[":lang=zh", "family"]);
    let mono_raw = format!(
        "{}\n{}",
        run_fc_list(&[":spacing=100", "family"]),
        run_fc_list(&[":spacing=90", "family"])
    );
    FontCatalog {
        ui: if ui_raw.trim().is_empty() {
            fallback.ui
        } else {
            parse_ui_families(&ui_raw, current_ui)
        },
        cjk: if cjk_raw.trim().is_empty() {
            fallback.cjk
        } else {
            parse_cjk_families(&cjk_raw, current_cjk)
        },
        mono: if mono_raw.trim().is_empty() {
            fallback.mono
        } else {
            parse_mono_families(&mono_raw, current_mono)
        },
    }
}

/// Pure cyclic step forward or backward through a font catalog slice.
pub fn cycle_family(list: &[String], current: &str, forward: bool) -> String {
    if list.is_empty() {
        return current.to_string();
    }
    let idx = list
        .iter()
        .position(|f| f.eq_ignore_ascii_case(current.trim()));
    let next = match (idx, forward) {
        (Some(i), true) => (i + 1) % list.len(),
        (Some(i), false) => (i + list.len() - 1) % list.len(),
        (None, true) => 0,
        (None, false) => list.len() - 1,
    };
    list[next].clone()
}

/// Pure parser + curated ordering for proportional UI font families.
pub fn parse_ui_families(raw: &str, current: &str) -> Vec<String> {
    let filtered: Vec<String> = split_fc_families(raw)
        .into_iter()
        .filter(|n| is_clean_ui_family(n))
        .collect();
    ensure_present(
        &prioritize(&filtered, UI_PRIORITY),
        current,
        DEFAULT_FONT_FAMILY,
    )
}

/// Pure parser + curated ordering for Chinese (CJK) font families.
pub fn parse_cjk_families(raw: &str, current: &str) -> Vec<String> {
    let names = split_fc_families(raw);
    let has_sc = names.iter().any(|n| n.contains("CJK SC"));
    let filtered: Vec<String> = names
        .into_iter()
        .filter(|n| is_clean_cjk_or_mono(n, has_sc))
        .collect();
    ensure_present(
        &prioritize(&filtered, CJK_PRIORITY),
        current,
        DEFAULT_CJK_FONT_FAMILY,
    )
}

/// Pure parser + curated ordering for monospace / terminal font families.
pub fn parse_mono_families(raw: &str, current: &str) -> Vec<String> {
    let names = split_fc_families(raw);
    let has_sc = names.iter().any(|n| n.contains("CJK SC"));
    let filtered: Vec<String> = names
        .into_iter()
        .filter(|n| is_clean_cjk_or_mono(n, has_sc))
        .collect();
    ensure_present(
        &prioritize(&filtered, MONO_PRIORITY),
        current,
        DEFAULT_MONO_FONT_FAMILY,
    )
}

/// Resolve the best regular TrueType/OpenType font file path for `family` via `fc-list`.
pub fn resolve_font_file(family: &str) -> Option<PathBuf> {
    let cleaned = family.trim();
    if cleaned.is_empty() {
        return None;
    }
    let pattern = format!(":family={cleaned}");
    let raw = run_fc_list(&["--format=%{file}\t%{weight}\t%{style}\n", &pattern]);
    select_best_font_file(&raw, cleaned)
}

/// Pure selector over `fc-list --format=%{file}\t%{weight}\t%{style}\n` output.
pub fn select_best_font_file(raw: &str, family: &str) -> Option<PathBuf> {
    let target_weight = target_weight_for_family(family);
    let mut best: Option<(u32, String, PathBuf)> = None;
    for line in raw.lines() {
        let mut parts = line.split('\t');
        let Some(file) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let path = PathBuf::from(file);
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| VALID_FONT_EXTS.contains(&e.to_ascii_lowercase().as_str()));
        if !ext_ok {
            continue;
        }
        let weight = parts
            .next()
            .and_then(|w| w.trim().parse::<i32>().ok())
            .unwrap_or(80);
        let style = parts.next().unwrap_or("").to_ascii_lowercase();
        let italic_penalty: u32 = if style.contains("italic") || style.contains("oblique") {
            10_000
        } else {
            0
        };
        let score = italic_penalty + (weight - target_weight).unsigned_abs();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if best.as_ref().is_none_or(|b| (score, &name) < (b.0, &b.1)) {
            best = Some((score, name, path));
        }
    }
    best.map(|(_, _, p)| p)
}

fn target_weight_for_family(family: &str) -> i32 {
    if family.contains("DemiLight") {
        55
    } else if family.contains("ExtraLight") {
        40
    } else if family.contains("Light") {
        50
    } else if family.contains("Medium") {
        100
    } else if family.contains("SemiBold") {
        180
    } else if family.contains("Bold") {
        200
    } else {
        80
    }
}

fn split_fc_families(raw: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for line in raw.lines() {
        for part in line.split(',') {
            let name = part.trim().replace("\\-", "-");
            if !name.is_empty() && !name.chars().any(|c| c.is_control()) {
                set.insert(name);
            }
        }
    }
    set
}

fn is_noise_family(name: &str) -> bool {
    name.starts_with("MathJax")
        || name.starts_with("Noto Kufi")
        || name.starts_with("Noto Looped")
        || name.starts_with("Noto Naskh")
        || name.starts_with("Noto Nastaliq")
        || name.starts_with("Noto Rashi")
        || name.starts_with("Noto Music")
        || name.contains("Emoji")
        || name.contains("SignWrit")
        || matches!(name, "D050000L" | "C059" | "P052" | "Z003")
        || name.starts_with("Standard Symbols")
        || name.starts_with("URW ")
}

fn is_single_script_noto(name: &str) -> bool {
    if let Some(rest) = name.strip_prefix("Noto Sans ") {
        return !rest.starts_with("CJK") && !rest.starts_with("Mono");
    }
    if let Some(rest) = name.strip_prefix("Noto Serif ") {
        return !rest.starts_with("CJK");
    }
    false
}

fn is_non_sc_cjk(name: &str) -> bool {
    name.contains("CJK HK")
        || name.contains("CJK JP")
        || name.contains("CJK KR")
        || name.contains("CJK TC")
}

fn is_clean_ui_family(name: &str) -> bool {
    if is_noise_family(name)
        || is_single_script_noto(name)
        || is_non_sc_cjk(name)
        || name.contains("CJK")
        || name.contains("Mono")
        || name == "Droid Sans Fallback"
    {
        return false;
    }
    !UI_SKIP_SUFFIXES.iter().any(|s| name.ends_with(s))
        && !EXTREME_WEIGHT_SUFFIXES.iter().any(|s| name.ends_with(s))
}

fn is_clean_cjk_or_mono(name: &str, has_sc: bool) -> bool {
    if is_noise_family(name) || (has_sc && is_non_sc_cjk(name)) {
        return false;
    }
    !EXTREME_WEIGHT_SUFFIXES.iter().any(|s| name.ends_with(s))
}

fn prioritize(candidates: &[String], priority: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for &pref in priority {
        if let Some(hit) = candidates.iter().find(|c| c.eq_ignore_ascii_case(pref)) {
            push_unique(&mut out, hit);
        }
    }
    for cand in candidates {
        push_unique(&mut out, cand);
    }
    out
}

fn ensure_present(list: &[String], current: &str, fallback: &str) -> Vec<String> {
    let mut out = list.to_vec();
    let cur = current.trim();
    if !cur.is_empty() && !out.iter().any(|f| f.eq_ignore_ascii_case(cur)) {
        out.insert(0, cur.to_string());
    }
    if out.is_empty() {
        out.push(fallback.to_string());
    }
    out
}

fn push_unique(out: &mut Vec<String>, item: &str) {
    if !item.is_empty() && !out.iter().any(|e| e.eq_ignore_ascii_case(item)) {
        out.push(item.to_string());
    }
}

fn run_fc_list(args: &[&str]) -> String {
    Command::new("fc-list")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "font_catalog_tests.rs"]
mod tests;
