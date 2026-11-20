//! Bounded recursive scan of XDG `applications` trees into located entries.
//!
//! Pure filesystem layer under `index.rs`: walks each root in sorted order
//! (reproducible scans), derives XDG desktop IDs from the path relative to
//! the root (`kde4/kate.desktop` -> `kde4-kate.desktop`), assigns search
//! priority by root order (0 = `$XDG_DATA_HOME`), and enforces the §9.3
//! resource limits: per-file byte cap, indexed-entry cap, bounded parse
//! cache, directory depth cap. Oversized or broken files are isolated into
//! diagnostics instead of aborting the scan.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use desktop_entry::{parse_desktop_entry, DesktopEntry, LocatedEntry};

/// §9.3 working contract; T3.5 freezes the measured values. Largest desktop
/// file we accept to read and parse.
pub const MAX_DESKTOP_FILE_BYTES: u64 = 1024 * 1024;
/// Total indexed entries across all roots; scanning stops once reached.
pub const MAX_INDEXED_ENTRIES: usize = 5_000;
/// Parsed-entry cache capacity (one slot per scanned file).
pub const MAX_SCAN_CACHE_ENTRIES: usize = 8_192;
/// Directory depth cap under one `applications` root (XDG trees are shallow;
/// the cap bounds symlink-free recursion runaway).
const MAX_DIRECTORY_DEPTH: usize = 8;

/// Tunable limits; defaults are the constants above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanLimits {
    pub max_file_bytes: u64,
    pub max_entries: usize,
    pub max_cache_entries: usize,
}

impl Default for ScanLimits {
    fn default() -> Self {
        ScanLimits {
            max_file_bytes: MAX_DESKTOP_FILE_BYTES,
            max_entries: MAX_INDEXED_ENTRIES,
            max_cache_entries: MAX_SCAN_CACHE_ENTRIES,
        }
    }
}

/// Why one file (or the tail of a scan) was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanIssueKind {
    /// IO error: unreadable, or not valid UTF-8.
    Unreadable,
    /// File bytes over the per-file limit; rejected, not truncated.
    TooLarge { limit: u64 },
    /// Parsed as a desktop file but rejected by the spec's required keys.
    ParseFailed,
    /// Entry cap reached; the rest of the scan was skipped.
    TooManyEntries { limit: usize },
    /// Directory deeper than the depth cap; the subtree was skipped.
    TooDeep { limit: usize },
}

/// One isolated scan problem: the path, why, and a human detail. Never fatal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanIssue {
    pub path: PathBuf,
    pub kind: ScanIssueKind,
    pub detail: String,
}

/// Result of scanning all roots.
#[derive(Debug, Default)]
pub struct ScanOutcome {
    pub entries: Vec<LocatedEntry>,
    pub issues: Vec<ScanIssue>,
}

/// Bounded FIFO cache: source path -> parsed entry, valid while the file's
/// `(size, mtime)` signature is unchanged (same-tick rewrites that keep both
/// are treated as unchanged, like make/stat). Index rebuilds (popup reopen
/// in T3.2) reuse parses for unchanged files; the cap bounds memory by
/// evicting the oldest insert.
#[derive(Debug)]
pub struct ScanCache {
    map: HashMap<PathBuf, CachedEntry>,
    order: VecDeque<PathBuf>,
    cap: usize,
}

#[derive(Debug, Clone)]
struct CachedEntry {
    size: u64,
    modified: Option<SystemTime>,
    entry: DesktopEntry,
}

/// New cache honoring `limits.max_cache_entries`.
pub fn empty_cache(limits: &ScanLimits) -> ScanCache {
    ScanCache {
        map: HashMap::new(),
        order: VecDeque::new(),
        cap: limits.max_cache_entries,
    }
}

/// Cached parse for `path`, but only if the file signature still matches.
pub fn cache_get<'a>(
    cache: &'a ScanCache,
    path: &Path,
    size: u64,
    modified: Option<SystemTime>,
) -> Option<&'a DesktopEntry> {
    cache.map.get(path).and_then(|hit| {
        if hit.size == size && hit.modified == modified {
            Some(&hit.entry)
        } else {
            None
        }
    })
}

fn cache_put(
    cache: &mut ScanCache,
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    entry: DesktopEntry,
) {
    if cache.cap == 0 {
        return;
    }
    if !cache.map.contains_key(&path) {
        cache.order.push_back(path.clone());
        while cache.map.len() >= cache.cap {
            match cache.order.pop_front() {
                Some(evict) => {
                    cache.map.remove(&evict);
                }
                None => break,
            }
        }
    }
    cache.map.insert(
        path,
        CachedEntry {
            size,
            modified,
            entry,
        },
    );
}

/// XDG desktop ID: path relative to the `applications` root with `/`
/// replaced by `-` (spec: `kde4/kate.desktop` -> `kde4-kate.desktop`).
/// `None` when the path is not a normal relative path under `root`.
pub fn desktop_id_for(root: &Path, file: &Path) -> Option<String> {
    let rel = file.strip_prefix(root).ok()?;
    let mut parts: Vec<&str> = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => parts.push(seg.to_str()?),
            _ => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("-"))
}

/// Scan all roots; root `i` gets priority `i` (lower wins, per
/// `$XDG_DATA_HOME` > `$XDG_DATA_DIRS` order). Missing roots are silent
/// (applications dirs are routinely absent); real problems are isolated
/// into `issues`.
pub fn scan_roots(roots: &[PathBuf], limits: &ScanLimits, cache: &mut ScanCache) -> ScanOutcome {
    let mut outcome = ScanOutcome::default();
    for (i, root) in roots.iter().enumerate() {
        let mut state = ScanState {
            root,
            priority: u8::try_from(i).unwrap_or(u8::MAX),
            limits,
            cache,
            issues: &mut outcome.issues,
            entries: &mut outcome.entries,
        };
        scan_dir(&mut state, root, 0);
        let entry_count = state.entries.len();
        if entry_count >= limits.max_entries {
            state.issues.push(ScanIssue {
                path: root.clone(),
                kind: ScanIssueKind::TooManyEntries {
                    limit: limits.max_entries,
                },
                detail: format!("entry cap reached; scan stopped at {entry_count} entries"),
            });
            break;
        }
    }
    outcome
}

/// Everything that changes while walking one root.
struct ScanState<'a> {
    root: &'a Path,
    priority: u8,
    limits: &'a ScanLimits,
    cache: &'a mut ScanCache,
    issues: &'a mut Vec<ScanIssue>,
    entries: &'a mut Vec<LocatedEntry>,
}

fn scan_dir(state: &mut ScanState, dir: &Path, depth: usize) {
    if depth > MAX_DIRECTORY_DEPTH {
        state.issues.push(ScanIssue {
            path: dir.to_path_buf(),
            kind: ScanIssueKind::TooDeep {
                limit: MAX_DIRECTORY_DEPTH,
            },
            detail: format!("deeper than {MAX_DIRECTORY_DEPTH} levels under applications root"),
        });
        return;
    }
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    // Sorted by name so two scans of the same tree agree, whatever the
    // filesystem's readdir order is.
    let mut children: Vec<_> = read.flatten().collect();
    children.sort_by_key(|child| child.file_name());
    for child in children {
        if state.entries.len() >= state.limits.max_entries {
            return;
        }
        let Ok(ftype) = child.file_type() else {
            continue;
        };
        let path = child.path();
        if ftype.is_dir() {
            scan_dir(state, &path, depth + 1);
        } else if ftype.is_file() && path.extension().and_then(|e| e.to_str()) == Some("desktop") {
            scan_file(state, &path);
        }
        // Symlinks (file or dir) are skipped: desktop trees are real files,
        // and following links invites cycles.
    }
}

fn scan_file(state: &mut ScanState, path: &Path) {
    let Some(desktop_id) = desktop_id_for(state.root, path) else {
        return;
    };
    let Ok(meta) = fs::metadata(path) else {
        state.issues.push(ScanIssue {
            path: path.to_path_buf(),
            kind: ScanIssueKind::Unreadable,
            detail: "metadata unavailable".to_string(),
        });
        return;
    };
    let size = meta.len();
    let modified = meta.modified().ok();
    if let Some(entry) = cache_get(state.cache, path, size, modified) {
        state.entries.push(LocatedEntry {
            entry: entry.clone(),
            desktop_id,
            source_path: path.to_path_buf(),
            priority: state.priority,
        });
        return;
    }
    if size > state.limits.max_file_bytes {
        state.issues.push(ScanIssue {
            path: path.to_path_buf(),
            kind: ScanIssueKind::TooLarge {
                limit: state.limits.max_file_bytes,
            },
            detail: format!("{size} bytes over the per-file limit"),
        });
        return;
    }
    match fs::read_to_string(path) {
        Err(err) => state.issues.push(ScanIssue {
            path: path.to_path_buf(),
            kind: ScanIssueKind::Unreadable,
            detail: err.to_string(),
        }),
        Ok(text) => match parse_desktop_entry(&text) {
            Err(err) => state.issues.push(ScanIssue {
                path: path.to_path_buf(),
                kind: ScanIssueKind::ParseFailed,
                detail: err.to_string(),
            }),
            Ok(entry) => {
                cache_put(
                    state.cache,
                    path.to_path_buf(),
                    size,
                    modified,
                    entry.clone(),
                );
                state.entries.push(LocatedEntry {
                    entry,
                    desktop_id,
                    source_path: path.to_path_buf(),
                    priority: state.priority,
                });
            }
        },
    }
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
