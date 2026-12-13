//! Deterministic query ranking for the launcher (pure functions).
//!
//! Rules (fixed and reproducible): a row matches when its localized `name`,
//! `generic_name` or any `keyword` matches the trimmed, lowercased query as
//! a word prefix or as a subsequence. Prefix beats subsequence; remaining
//! ties break by in-memory launch frequency (higher first), then name
//! (case-insensitive), then desktop ID. The frequency table is process-local
//! and never persisted.

use std::collections::HashMap;

use crate::index::AppRow;

/// Launch frequency per desktop ID. In-memory only: cleared when the
/// launcher process exits, never written to disk.
pub type FrequencyTable = HashMap<String, u64>;

/// Count one activation of `desktop_id`.
pub fn record_launch(freq: &mut FrequencyTable, desktop_id: &str) {
    *freq.entry(desktop_id.to_string()).or_insert(0) += 1;
}

/// Launches recorded for `desktop_id` (0 when never launched).
pub fn launches(freq: &FrequencyTable, desktop_id: &str) -> u64 {
    freq.get(desktop_id).copied().unwrap_or(0)
}

/// Match strength; lower ordinal ranks first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MatchTier {
    /// Some primary field has a word starting with the query.
    Prefix,
    /// The query's characters appear in order inside a primary field.
    Subsequence,
    /// Case-insensitive substring match against comment, desktop_id, or exec basename.
    Metadata,
}

/// Prefix at a word boundary: the query lowercased matches the start of any
/// whitespace-separated word (`GNU Image Manipulation` prefixes on `gnu`
/// and `image`, not on `nux`).
fn word_prefix(field: &str, query_lower: &str) -> bool {
    field
        .to_lowercase()
        .split_whitespace()
        .any(|word| word.starts_with(query_lower))
}

/// Subsequence: every query character appears in the field, in order.
fn subsequence(field: &str, query_lower: &str) -> bool {
    let mut rest = query_lower;
    let hay = field.to_lowercase();
    for needle in hay.chars() {
        if rest.is_empty() {
            return true;
        }
        if rest.starts_with(needle) {
            rest = &rest[needle.len_utf8()..];
        }
    }
    rest.is_empty()
}

fn exec_basename(exec: &str) -> &str {
    let first = exec.split_whitespace().next().unwrap_or("");
    let trimmed = first.trim_matches('"').trim_matches('\'');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// Best tier over all searchable fields of one row.
fn tier_of(row: &AppRow, query_lower: &str) -> Option<MatchTier> {
    let mut fields: Vec<&str> = vec![row.name.as_str(), row.generic_name.as_str()];
    fields.extend(row.keywords.iter().map(String::as_str));
    if fields.iter().any(|f| word_prefix(f, query_lower)) {
        return Some(MatchTier::Prefix);
    }
    if fields.iter().any(|f| subsequence(f, query_lower)) {
        return Some(MatchTier::Subsequence);
    }
    let id_stem = row
        .desktop_id
        .strip_suffix(".desktop")
        .unwrap_or(&row.desktop_id);
    let bin = exec_basename(&row.exec);
    if row.comment.to_lowercase().contains(query_lower)
        || id_stem.to_lowercase().contains(query_lower)
        || bin.to_lowercase().contains(query_lower)
    {
        return Some(MatchTier::Metadata);
    }
    None
}

/// Indices into `rows`, best match first. Empty query returns every index
/// in row order (the index is already name-sorted).
pub fn rank(rows: &[AppRow], query: &str, freq: &FrequencyTable) -> Vec<usize> {
    let query_lower = query.trim().to_lowercase();
    if query_lower.is_empty() {
        // The index is already name-sorted; skip the comparator entirely.
        return (0..rows.len()).collect();
    }
    let mut scored: Vec<(MatchTier, usize)> = (0..rows.len())
        .filter_map(|index| tier_of(&rows[index], &query_lower).map(|tier| (tier, index)))
        .collect();
    scored.sort_by(|&(tier_a, index_a), &(tier_b, index_b)| {
        tier_a
            .cmp(&tier_b)
            .then_with(|| {
                launches(freq, &rows[index_b].desktop_id)
                    .cmp(&launches(freq, &rows[index_a].desktop_id))
            })
            .then_with(|| {
                rows[index_a]
                    .name
                    .to_lowercase()
                    .cmp(&rows[index_b].name.to_lowercase())
            })
            .then_with(|| rows[index_a].desktop_id.cmp(&rows[index_b].desktop_id))
    });
    scored.into_iter().map(|(_, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::RowAction;

    fn row(id: &str, name: &str) -> AppRow {
        AppRow {
            desktop_id: id.to_string(),
            name: name.to_string(),
            comment: String::new(),
            generic_name: String::new(),
            keywords: Vec::new(),
            exec: "/bin/true".to_string(),
            icon: None,
            terminal: false,
            d_bus_activatable: false,
            actions: Vec::<RowAction>::new(),
        }
    }

    fn row_full(id: &str, name: &str, generic: &str, keywords: &[&str]) -> AppRow {
        AppRow {
            generic_name: generic.to_string(),
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            ..row(id, name)
        }
    }

    fn ranked_names<'a>(rows: &'a [AppRow], query: &str, freq: &FrequencyTable) -> Vec<&'a str> {
        rank(rows, query, freq)
            .into_iter()
            .map(|i| rows[i].name.as_str())
            .collect()
    }

    #[test]
    fn empty_query_returns_all_rows_in_index_order() {
        let rows = vec![row("b.desktop", "Beta"), row("a.desktop", "Alpha")];
        assert_eq!(
            ranked_names(&rows, "", &FrequencyTable::new()),
            vec!["Beta", "Alpha"]
        );
        assert_eq!(
            ranked_names(&rows, "   ", &FrequencyTable::new()),
            vec!["Beta", "Alpha"]
        );
    }

    #[test]
    fn prefix_beats_subsequence() {
        let rows = vec![
            row("sub.desktop", "Fast Index Runner"), // f..i..r subsequence
            row("pre.desktop", "Firefox"),           // "fir" prefix
        ];
        assert_eq!(
            ranked_names(&rows, "fir", &FrequencyTable::new()),
            vec!["Firefox", "Fast Index Runner"]
        );
    }

    #[test]
    fn prefix_matches_at_word_boundaries_only() {
        let rows = vec![
            row("gimp.desktop", "GNU Image Manipulation Program"),
            row("term.desktop", "Terminal Window"),
        ];
        // "image" prefixes the second word; "nux" is mid-word -> no match.
        assert_eq!(
            ranked_names(&rows, "image", &FrequencyTable::new()),
            vec!["GNU Image Manipulation Program"]
        );
        assert!(rank(&rows, "nux", &FrequencyTable::new()).is_empty());
        assert_eq!(
            ranked_names(&rows, "term", &FrequencyTable::new()),
            vec!["Terminal Window"]
        );
        // "gnu" prefixes the first word.
        assert_eq!(
            ranked_names(&rows, "gnu", &FrequencyTable::new()),
            vec!["GNU Image Manipulation Program"]
        );
    }

    #[test]
    fn subsequence_respects_character_order() {
        let rows = vec![row("gimp.desktop", "GIMP")];
        assert_eq!(
            ranked_names(&rows, "gp", &FrequencyTable::new()),
            vec!["GIMP"]
        );
        assert!(rank(&rows, "pg", &FrequencyTable::new()).is_empty());
    }

    #[test]
    fn matching_is_case_insensitive_both_sides() {
        let rows = vec![row("ff.desktop", "FireFox")];
        assert_eq!(
            ranked_names(&rows, "FIR", &FrequencyTable::new()),
            vec!["FireFox"]
        );
        assert_eq!(
            ranked_names(&rows, "fir", &FrequencyTable::new()),
            vec!["FireFox"]
        );
    }

    #[test]
    fn generic_name_and_keywords_are_searchable() {
        let rows = vec![
            row_full("a.desktop", "Files", "File Manager", &["folder"; 1]),
            row_full("b.desktop", "Viewer", "Image Viewer", &["photo", "album"]),
            row("c.desktop", "Standalone"),
        ];
        assert_eq!(
            ranked_names(&rows, "file", &FrequencyTable::new()),
            vec!["Files"],
            "generic-name prefix"
        );
        assert_eq!(
            ranked_names(&rows, "album", &FrequencyTable::new()),
            vec!["Viewer"],
            "keyword prefix"
        );
        assert_eq!(
            ranked_names(&rows, "vw", &FrequencyTable::new()),
            vec!["Viewer"],
            "subsequence over generic name"
        );
    }

    #[test]
    fn frequency_breaks_ties_higher_first() {
        let rows = vec![
            row("aa.desktop", "Alpha Editor"),
            row("bb.desktop", "Another Editor"),
        ];
        // Both prefix-match "a"; no history -> name order.
        assert_eq!(
            ranked_names(&rows, "a", &FrequencyTable::new()),
            vec!["Alpha Editor", "Another Editor"]
        );
        let mut freq = FrequencyTable::new();
        record_launch(&mut freq, "bb.desktop");
        record_launch(&mut freq, "bb.desktop");
        assert_eq!(
            ranked_names(&rows, "a", &freq),
            vec!["Another Editor", "Alpha Editor"],
            "two recorded launches outrank name order"
        );
    }

    #[test]
    fn name_then_desktop_id_break_remaining_ties() {
        let rows = vec![row("z.desktop", "Same Name"), row("a.desktop", "Same Name")];
        assert_eq!(
            ranked_names(&rows, "s", &FrequencyTable::new()),
            vec!["Same Name", "Same Name"]
        );
        let order = rank(&rows, "s", &FrequencyTable::new());
        assert_eq!(order, vec![1, 0], "same name: lower desktop_id first");
        let case_rows = vec![row("b.desktop", "beta"), row("a.desktop", "Beta")];
        // Case-insensitive name compare, then id.
        let order = rank(&case_rows, "b", &FrequencyTable::new());
        assert_eq!(order, vec![1, 0]);
    }

    #[test]
    fn frequency_cannot_let_a_subsequence_outrank_a_prefix() {
        let rows = vec![
            row("pre.desktop", "Firefox"),
            row("sub.desktop", "Fast Index Runner"),
        ];
        let mut freq = FrequencyTable::new();
        for _ in 0..10 {
            record_launch(&mut freq, "sub.desktop");
        }
        assert_eq!(
            ranked_names(&rows, "fir", &freq),
            vec!["Firefox", "Fast Index Runner"],
            "tier dominates frequency"
        );
    }

    #[test]
    fn record_launch_accumulates_and_reads_default_zero() {
        let mut freq = FrequencyTable::new();
        assert_eq!(launches(&freq, "x.desktop"), 0);
        record_launch(&mut freq, "x.desktop");
        record_launch(&mut freq, "x.desktop");
        assert_eq!(launches(&freq, "x.desktop"), 2);
    }

    #[test]
    fn non_matching_rows_are_excluded() {
        let rows = vec![row("a.desktop", "Alpha"), row("z.desktop", "Zeta")];
        assert_eq!(
            ranked_names(&rows, "alp", &FrequencyTable::new()),
            vec!["Alpha"]
        );
        assert!(rank(&rows, "zzz", &FrequencyTable::new()).is_empty());
    }
}
