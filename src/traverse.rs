//! Owns filesystem traversal and path identity.
//!
//! Discovery, source-activity scanning, target sizing, and post-clean
//! measurement all go through `dua-core` here. Domain and CLI layers never
//! see `dua-core` types; they work with paths, sizes, and timestamps only.
//!
//! `dua-core` supplies parallel directory reads from a bounded worker pool
//! and never follows symlinks. The proof measurements re-stat every entry
//! with `std::fs::symlink_metadata` (target sizing) or `std::fs::metadata`
//! (source activity), so a vanished entry is still observed at deletion time.
//! Linux/macOS inventory reuses allocated-size metadata; `filesize` reports
//! compressed size absent from directory enumeration, so Windows re-stats.
//! Dropping any walk stops and joins its workers; no partial scan is ever
//! presented as complete.
//!
//! The shared path helpers live here too: `canonical_or_raw`,
//! `absolute_or_raw`, `canonical_or_joined` and `lossy_path_text` keep every
//! fallback spelling consistent across the crate.

#![allow(clippy::result_unit_err)]

use std::{
    borrow::Cow,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

/// A relative path is joined to the working directory; a path that is
/// already absolute is left alone; an unreadable working directory leaves
/// the path as spelled. This is a different answer from [`canonical_or_raw`],
/// and the difference is load-bearing, so the two helpers stay separate.
pub(crate) fn absolute_or_raw(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

/// Canonicalize `path`, falling back to the raw spelling.
///
/// A path that cannot be canonicalized still has to be comparable - two paths
/// are matched for containment - and comparing the spelling is what these call
/// sites already did. One definition, so the rule is stated once.
pub fn canonical_or_raw(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Canonicalize `path`, falling back to the working-directory-joined
/// spelling rather than the raw one.
pub(crate) fn canonical_or_joined(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| absolute_or_raw(path))
}

/// The lossy text spelling of `path`.
///
/// The lossy form is load-bearing for a name that is not valid UTF-8: the
/// glob matcher compares text, and a decoded path would name a different
/// file than the one on disk.
pub(crate) fn lossy_path_text(path: &Path) -> Cow<'_, str> {
    path.to_string_lossy()
}

/// Detects symlinks even when a trailing separator or `/.` makes the initial stat follow
/// the link. Re-probes a `Path`-trimmed spelling: `Path` applies platform separators (`\`
/// separates on Windows and is an ordinary Unix filename character), while raw path bytes
/// preserve non-UTF-8 names. Keep this predicate shared so output-root classifiers agree.
pub fn path_is_symlink(path: &Path) -> bool {
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return true;
    }
    match trimmed_spelling(path) {
        // The trimmed spelling is the same path when the original spelling
        // hides nothing, so there is nothing left to probe.
        Some(trimmed) if trimmed.as_os_str() != path.as_os_str() => {
            fs::symlink_metadata(&trimmed).is_ok_and(|m| m.file_type().is_symlink())
        }
        _ => false,
    }
}

/// The path with its trailing separators and trailing `.` component removed.
///
/// `Path` already knows the platform's separators, so the result is the same
/// path on every platform: `link/` and `link/.` both become `link`, while a
/// Unix path whose name ends in `\` is left alone — that is a directory of
/// that name, not a spelling of a link.
fn trimmed_spelling(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?;
    let parent = path.parent()?;
    Some(parent.join(name))
}

/// The lexical identity of a path: `.` and `..` resolved textually, with no
/// filesystem access.
///
/// `..` is popped lexically rather than resolved through the filesystem,
/// because the path may not exist — and a path that does not exist still has
/// to be comparable with its siblings. A relative path is returned unchanged:
/// there is no absolute spelling to reduce it to.
pub fn lexical_identity(path: &Path) -> PathBuf {
    if !path.is_absolute() {
        return path.to_path_buf();
    }
    let mut out = PathBuf::from(std::path::MAIN_SEPARATOR_STR);
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolve a path as far as the filesystem allows.
///
/// Canonicalizes the deepest existing ancestor and re-appends the remaining
/// components, so a path that does not exist yet is still compared in its
/// physical location instead of lexically. This keeps the cross-workspace
/// overlap check sound when a path component (for example macOS `/var`, or a
/// symlinked ancestor of a configured output directory) is not canonical.
pub fn resolve_as_far_as_possible(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }
    resolve_beneath_existing_ancestor(path)
}

/// The walk-up half of [`resolve_as_far_as_possible`], for a caller that has
/// already established that the path does not resolve. A relative path is
/// joined to the working directory first, so an unresolved relative root still
/// compares by an absolute identity.
fn resolve_beneath_existing_ancestor(path: &Path) -> PathBuf {
    let absolute = absolute_or_raw(path);
    let path = absolute.as_path();
    let mut current = path;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while let Some(name) = current.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = current.parent() else {
            break;
        };
        if let Ok(canonical) = fs::canonicalize(parent) {
            let mut resolved = canonical;
            for part in tail.iter().rev() {
                resolved.push(part);
            }
            return resolved;
        }
        if parent.as_os_str().is_empty() {
            break;
        }
        current = parent;
    }
    path.to_path_buf()
}

/// A scope root, resolved for comparison and kept for reporting.
///
/// The two are separate because a root that does not resolve still has to be
/// *compared* in its physical location — otherwise a symlinked prefix makes
/// one physical root look like two — while it still has to be *reported* by
/// the name the operator gave it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedRoot {
    /// The identity the root is compared by: its physical location, resolved
    /// as far as the filesystem allows.
    pub identity: PathBuf,
    /// The spelling the root is reported as: the canonical one when the root
    /// resolves, and the caller's own spelling when it does not.
    pub spelling: PathBuf,
    /// The error that stopped the root from resolving, if it did not resolve.
    pub error: Option<String>,
}

/// Resolve one scope root.
pub fn resolve_root(path: &Path) -> ResolvedRoot {
    match fs::canonicalize(path) {
        Ok(canonical) => ResolvedRoot {
            identity: lexical_identity(&canonical),
            spelling: canonical,
            error: None,
        },
        Err(e) => {
            let resolved = resolve_beneath_existing_ancestor(path);
            ResolvedRoot {
                identity: lexical_identity(&resolved),
                spelling: path.to_path_buf(),
                error: Some(e.to_string()),
            }
        }
    }
}

/// Resolves and deduplicates scope roots, then drops descendants covered by an ancestor.
/// Callers retain policy for unresolved roots; identity comparison prevents a symlinked
/// prefix (such as macOS `/var` and `/private/var`) from splitting one physical root.
pub fn collapse_outermost(roots: Vec<PathBuf>) -> Vec<ResolvedRoot> {
    collapse_resolved_protecting(resolve_roots(roots), &[])
}

/// Collapse a set of scope roots to the outermost ones, keeping every root
/// whose identity is in `protected` even when an ancestor contains it.
///
/// The protection is the only part that is specific to a surface that has one:
/// the policy surface's protected roots are their ancestor's exceptions, and
/// collapsing them would re-create the ambiguity the caller resolved. The
/// mechanism — resolve, sort, dedup, drop nested roots — is the shared one.
pub fn collapse_outermost_protecting(
    roots: Vec<PathBuf>,
    protected: &[PathBuf],
) -> Vec<ResolvedRoot> {
    collapse_resolved_protecting(resolve_roots(roots), protected)
}

/// Collapse roots that are already resolved.
///
/// The cleanup surface resolves its roots itself, because a root that does not
/// resolve fails the run there; collapsing the roots it already resolved
/// keeps the filesystem from being asked the same question twice.
pub fn collapse_resolved(resolved: Vec<ResolvedRoot>) -> Vec<ResolvedRoot> {
    collapse_resolved_protecting(resolved, &[])
}

/// Resolve every root once.
fn resolve_roots(roots: Vec<PathBuf>) -> Vec<ResolvedRoot> {
    roots.into_iter().map(|root| resolve_root(&root)).collect()
}

/// The collapse itself, over roots that are already resolved.
fn collapse_resolved_protecting(
    mut resolved: Vec<ResolvedRoot>,
    protected: &[PathBuf],
) -> Vec<ResolvedRoot> {
    // Dedup by the reported spelling first, so the surviving root of a
    // duplicated pair is the one the per-surface implementations kept.
    resolved.sort_by(|a, b| a.spelling.cmp(&b.spelling));
    resolved.dedup_by(|a, b| a.spelling == b.spelling);
    // Order by identity before the containment scan: a resolved ancestor must
    // precede its descendants, or an unresolved descendant spelled through a
    // symlinked prefix can sort before the ancestor and survive beside it.
    resolved.sort_by(|a, b| {
        a.identity
            .cmp(&b.identity)
            .then_with(|| a.spelling.cmp(&b.spelling))
    });
    let mut collapsed: Vec<ResolvedRoot> = Vec::new();
    for root in resolved {
        if protected.contains(&root.identity)
            || !collapsed
                .iter()
                .any(|parent: &ResolvedRoot| root.identity.starts_with(&parent.identity))
        {
            collapsed.push(root);
        }
    }
    // Keep the reported order stable and spelling-sorted for callers.
    collapsed.sort_by(|a, b| a.spelling.cmp(&b.spelling));
    collapsed
}

fn is_vcs_name_os(name: &std::ffi::OsStr) -> bool {
    is_vcs_name(&name.to_string_lossy())
}

/// Whether `path` is a directory holding a nested-repository marker.
///
/// One definition, four call sites: the descend decision and the entry
/// classification both ask this question, and they must agree or a boundary
/// entry would be treated differently depending on which one ran.
fn contains_vcs_marker(path: &Path) -> bool {
    fs::read_dir(path).ok().is_some_and(|mut children| {
        children.any(|child| {
            child
                .ok()
                .is_some_and(|child| is_vcs_name_os(&child.file_name()))
        })
    })
}

/// Memoize positive and negative marker probes so descend and entry passes do not read each directory twice.
/// The per-walk mutex is bounded by visited directories; its lock never spans I/O.
#[derive(Clone, Default)]
struct NestedRepoMarkers(Arc<Mutex<HashMap<PathBuf, bool>>>);

impl NestedRepoMarkers {
    fn probe(&self, path: &Path) -> bool {
        if let Ok(known) = self.0.lock()
            && let Some(found) = known.get(path)
        {
            return *found;
        }
        let found = contains_vcs_marker(path);
        if let Ok(mut known) = self.0.lock() {
            known.insert(path.to_path_buf(), found);
        }
        found
    }
}

/// Bounded worker count shared by every traversal.
///
/// One pool of at most eight workers is used per walk, and batched target
/// analysis shares a single pool across all candidate roots so candidate
/// count never spawns unbounded worker pools.
pub fn worker_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, usize::from)
        .clamp(1, 8)
}

fn walk_options() -> dua_core::Options {
    dua_core::Options::default()
}

/// Summarized target-tree observation. `uncertain` means at least one walk,
/// metadata, or sizing step failed; callers must treat the candidate as
/// ineligible rather than promoting a partial measurement.
#[derive(Clone, Debug, Default)]
pub struct TargetStats {
    pub bytes: u64,
    pub entries: u64,
    pub newest: Option<SystemTime>,
    pub uncertain: bool,
    /// A package directory was found under the measured root that was not
    /// Proven staging is target output and does not disqualify the root.
    pub package_dir: Option<PathBuf>,
}

/// The package directory a manifest file belongs to, if `path` names one.
///
/// A manifest directly under the measured root makes the root itself the
/// package directory.
fn manifest_package_dir(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?;
    if !crate::domain::is_manifest_shaped_name(name) {
        return None;
    }
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

/// Recognizes Cargo staging only by the regular-file pair `Cargo.toml` and
/// True when `dir` is Cargo's own `cargo package` staging directory.
/// `Cargo.toml.orig` must also be a regular file; path components are not proof.
/// Unreadable, incomplete, and ordinary package directories fail closed.
/// Proven staging copies are removed with the target tree; refusing cleanup is safer than
/// deleting a source tree.
/// refused cleanup is recoverable, a deleted source tree is not.
fn is_cargo_staging_dir(dir: &Path, manifest_path: &Path) -> bool {
    let Some(manifest_name) = manifest_path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let original = format!("{manifest_name}.orig");
    fs::read_dir(dir).ok().is_some_and(|mut children| {
        children.any(|child| {
            child.ok().is_some_and(|child| {
                child.file_type().is_ok_and(|file_type| file_type.is_file())
                    && child
                        .file_name()
                        .to_str()
                        .is_some_and(|name| name == original)
            })
        })
    })
}

/// Record the package directory a manifest belongs to, if it is one.
///
/// A manifest directory that is not Cargo's own packaging staging area
/// disqualifies the measured root, and the first one found is the one
/// reported. A staging area does not end the search: a package directory
/// below one is still a package directory, and the root is still refused.
fn note_package_dir(stats: &mut TargetStats, path: &Path) {
    if stats.package_dir.is_some() {
        return;
    }
    let Some(dir) = manifest_package_dir(path) else {
        return;
    };
    if is_cargo_staging_dir(&dir, path) {
        return;
    }
    stats.package_dir = Some(dir);
}

fn newest_time(current: Option<SystemTime>, next: SystemTime) -> Option<SystemTime> {
    Some(current.map_or(next, |old| old.max(next)))
}

fn is_vcs_name(name: &str) -> bool {
    matches!(name, ".git" | ".hg" | ".svn")
}

/// Proof measurement via `dua-core`: excludes the root, counts other entries,
/// adds allocated file bytes, and marks any walk/stat/size failure uncertain.
/// trusting the engine's cached metadata, so an entry that vanished between
/// the walk and the measurement is still observed.
pub fn measure_single_target(target: &Path) -> TargetStats {
    let mut stats = TargetStats::default();
    match fs::symlink_metadata(target) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
        _ => {
            stats.uncertain = true;
            return stats;
        }
    }
    let root = target.to_path_buf();
    let walk = dua_core::walk(
        &root,
        worker_threads(),
        dua_core::Order::ParentFirst,
        walk_options(),
        |_| true,
    );
    for item in walk {
        let entry = match item {
            Ok(entry) => entry,
            Err(_) => {
                stats.uncertain = true;
                break;
            }
        };
        let path = entry.path();
        if path == root {
            continue;
        }
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(_) => {
                stats.uncertain = true;
                break;
            }
        };
        let modified = match meta.modified() {
            Ok(time) => time,
            Err(_) => {
                stats.uncertain = true;
                break;
            }
        };
        stats.newest = newest_time(stats.newest, modified);
        stats.entries = match stats.entries.checked_add(1) {
            Some(n) => n,
            None => {
                stats.uncertain = true;
                break;
            }
        };
        note_package_dir(&mut stats, &path);
        if meta.is_file() {
            match filesize::file_real_size_fast(&path, &meta) {
                Ok(size) => match stats.bytes.checked_add(size) {
                    Some(n) => stats.bytes = n,
                    None => {
                        stats.uncertain = true;
                        break;
                    }
                },
                Err(_) => {
                    stats.uncertain = true;
                    break;
                }
            }
        }
    }
    stats
}

/// Record one walked entry on the inventory path.
///
/// Linux uses the walker's `std::fs::Metadata` with `filesize`. macOS uses
/// `allocated_size` (`blocks * 512`) and `modified()`. Windows re-stats with
/// `symlink_metadata`, because `filesize` asks for the compressed size and
/// directory enumeration does not have it. A missing stat, a metadata error,
/// or a missing mtime marks the root uncertain.
fn note_inventory_entry(stats: &mut TargetStats, path: &Path, entry: &dua_core::Entry) {
    #[cfg(windows)]
    {
        let _ = entry;
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(_) => {
                stats.uncertain = true;
                return;
            }
        };
        let modified = match meta.modified() {
            Ok(time) => time,
            Err(_) => {
                stats.uncertain = true;
                return;
            }
        };
        let is_file = meta.is_file();
        let file_size = is_file.then(|| filesize::file_real_size_fast(path, &meta));
        accumulate_inventory_entry(stats, path, modified, is_file, file_size);
    }
    #[cfg(not(windows))]
    {
        let Some(recorded) = entry.metadata.as_ref() else {
            stats.uncertain = true;
            return;
        };
        let meta = match recorded {
            Ok(meta) => meta,
            Err(_) => {
                stats.uncertain = true;
                return;
            }
        };
        let modified = match meta.modified() {
            Ok(time) => time,
            Err(_) => {
                stats.uncertain = true;
                return;
            }
        };
        #[cfg(target_os = "macos")]
        let (is_file, file_size) = {
            let is_file = entry.file_type.is_file();
            (is_file, is_file.then(|| Ok(meta.allocated_size())))
        };
        #[cfg(not(target_os = "macos"))]
        let (is_file, file_size) = {
            let is_file = meta.is_file();
            (
                is_file,
                is_file.then(|| filesize::file_real_size_fast(path, meta)),
            )
        };
        accumulate_inventory_entry(stats, path, modified, is_file, file_size);
    }
}

fn accumulate_inventory_entry(
    stats: &mut TargetStats,
    path: &Path,
    modified: SystemTime,
    is_file: bool,
    file_size: Option<std::io::Result<u64>>,
) {
    stats.newest = newest_time(stats.newest, modified);
    match stats.entries.checked_add(1) {
        Some(count) => stats.entries = count,
        None => {
            stats.uncertain = true;
            return;
        }
    }
    note_package_dir(stats, path);
    if is_file {
        match file_size {
            Some(Ok(size)) => match stats.bytes.checked_add(size) {
                Some(total) => stats.bytes = total,
                None => stats.uncertain = true,
            },
            _ => stats.uncertain = true,
        }
    }
}

/// Measures roots with one bounded pool; results return in input order.
/// input order. If the same `candidate_index` appears more than once it is
/// measured once from the first path; every occurrence reports that measurement.
/// reports that measurement. Any per-root failure marks only that root
/// uncertain; other roots still complete. The pool size is [`worker_threads],
/// independent of candidate count.
/// Inventory reuses walker allocated-size metadata on Linux/macOS; Windows re-stats because compressed size is unavailable.
/// re-stats, because compressed size is a different number. The proof
/// measurement ([`measure_single_target]) re-stats on every platform.
/// refused cleanup is recoverable, a deleted source tree is not.
/// Proof measurement re-stats on every platform.
pub fn measure_many_targets(targets: &[(usize, PathBuf)]) -> Vec<(usize, TargetStats)> {
    let mut ordered: Vec<(usize, PathBuf)> = targets.iter().map(|(i, p)| (*i, p.clone())).collect();
    ordered.sort_by_key(|(i, _)| *i);
    let mut stats_by_index: std::collections::HashMap<usize, TargetStats> =
        std::collections::HashMap::new();
    let mut roots: Vec<(usize, PathBuf)> = Vec::new();
    let mut seen_indices: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for (index, path) in &ordered {
        // `dua_core::walk_roots` asserts that root indices are unique, so a
        // repeated index would panic inside the engine. The first occurrence
        // wins; later duplicates are dropped rather than measured twice, which
        // also stops one target's bytes being accumulated into another's stats
        // through the shared `stats_by_index` entry.
        if !seen_indices.insert(*index) {
            continue;
        }
        let mut stats = TargetStats::default();
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {
                roots.push((*index, path.clone()));
                stats_by_index.insert(*index, stats);
            }
            _ => {
                stats.uncertain = true;
                stats_by_index.insert(*index, stats);
            }
        }
    }
    if roots.is_empty() {
        return targets
            .iter()
            .map(|(i, _)| (*i, stats_by_index.get(i).cloned().unwrap_or_default()))
            .collect();
    }
    let root_paths: std::collections::HashMap<usize, PathBuf> = roots.iter().cloned().collect();
    let walk = dua_core::walk_roots(
        roots,
        worker_threads(),
        dua_core::Order::ParentFirst,
        walk_options(),
        |_, _| true,
    );
    for (index, event) in walk {
        match event {
            dua_core::RootEvent::Entry(Ok(entry)) => {
                let Some(stats) = stats_by_index.get_mut(&index) else {
                    continue;
                };
                if stats.uncertain {
                    continue;
                }
                let path = entry.path();
                let Some(root) = root_paths.get(&index) else {
                    stats.uncertain = true;
                    continue;
                };
                if path == *root {
                    continue;
                }
                // A walker metadata error, a missing mtime, or an entry the
                // walker did not stat marks this root uncertain and stops
                // accumulating it. Windows re-stats instead; see
                // [`note_inventory_entry`].
                note_inventory_entry(stats, &path, &entry);
            }
            dua_core::RootEvent::Entry(Err(_)) => {
                if let Some(stats) = stats_by_index.get_mut(&index) {
                    stats.uncertain = true;
                }
            }
            dua_core::RootEvent::Finished => {}
        }
    }
    // One result per input, in input order. A repeated `candidate_index` gets
    // the same measurement as its first occurrence: stats are a function of the
    // index, so every occurrence of that index must agree.
    targets
        .iter()
        .map(|(i, _)| (*i, stats_by_index.get(i).cloned().unwrap_or_default()))
        .collect()
}

/// Outcome of a source-activity scan.
#[derive(Clone, Debug)]
pub enum SourceActivity {
    /// A recent (or future) source timestamp was observed; the value is that
    /// timestamp. Callers treat the candidate as active without sizing it.
    Recent(SystemTime),
    /// No recent source timestamp; the value is the newest observed source
    /// timestamp, if any entry could be stat'ed.
    Quiet(Option<SystemTime>),
}

/// Scan one project source tree for recent activity with early exit.
///
/// The target subtree, VCS directories, and directories containing a nested
/// VCS marker are excluded from activity evidence, including the boundary
/// entries themselves. Any walk or metadata failure is conservative
/// (`Err(())`). Timestamps use `fs::metadata` (following) to preserve the
/// previous source-activity semantics for included entries.
///
/// `_start` is the instant the scan began; the cutoff is derived from it as
/// `start - recency`, so `cutoff <= start`. The parameter is kept because the
/// signature is public API, but the verdict is decided by the cutoff alone.
pub fn source_activity(
    project: &Path,
    target: &Path,
    _start: SystemTime,
    cutoff: SystemTime,
) -> Result<SourceActivity, ()> {
    let project_root = project.to_path_buf();
    let target_root = target.to_path_buf();
    // The cutoff is `start - recency` with an *unsigned* recency, so
    // `cutoff <= start` and "modified since the scan began" is already inside
    // "modified since the cutoff". The second disjunct was subsumed by the
    // first and could never change the verdict.
    let is_recent = move |time: SystemTime| time >= cutoff;
    let walk_root = project_root.clone();
    let descend_project = project_root.clone();
    let descend_target = target_root.clone();
    let markers = NestedRepoMarkers::default();
    let descend_markers = markers.clone();
    let walk = dua_core::walk(
        &walk_root,
        worker_threads(),
        dua_core::Order::ParentFirst,
        walk_options(),
        move |entry| {
            let path = entry.path();
            !is_excluded_multi(
                &descend_project,
                std::iter::once(descend_target.as_path()),
                &descend_markers,
                &path,
                entry.file_type.is_dir(),
            )
        },
    );
    let mut newest: Option<SystemTime> = None;
    for item in walk {
        let entry = match item {
            Ok(entry) => entry,
            Err(_) => return Err(()),
        };
        let path = entry.path();
        // Pruned boundary entries carry no source-activity evidence, even for
        // their own directory mtime (which updates when excluded descendants
        // change). This keeps nested-repository activity from protecting the
        // parent through the boundary directory's own timestamp.
        if is_excluded(
            &project_root,
            &target_root,
            &markers,
            &path,
            entry.file_type.is_dir(),
        ) {
            continue;
        }
        let modified = fs::metadata(&path)
            .map_err(|_| ())?
            .modified()
            .map_err(|_| ())?;
        newest = newest_time(newest, modified);
        if is_recent(modified) {
            return Ok(SourceActivity::Recent(modified));
        }
    }
    Ok(SourceActivity::Quiet(newest))
}

fn is_excluded(
    project: &Path,
    target: &Path,
    markers: &NestedRepoMarkers,
    path: &Path,
    is_dir: bool,
) -> bool {
    is_excluded_multi(project, std::iter::once(target), markers, path, is_dir)
}

/// Scan one workspace member root for recent activity, excluding *all*
/// resolved output roots contained in the member tree.
///
/// VCS directories and nested-repository boundaries (directories containing a
/// nested VCS marker) are excluded including their own boundary mtime, so
/// activity inside an independent nested repo never protects the outer member.
/// Any walk/metadata failure is conservative (`Err(())`).
///
/// `_start` is the instant the scan began; the cutoff is derived from it as
/// `start - recency`, so `cutoff <= start`. The parameter is kept because the
/// signature is public API, but the verdict is decided by the cutoff alone.
pub fn workspace_member_activity(
    member_root: &Path,
    output_roots: &[PathBuf],
    _start: SystemTime,
    cutoff: SystemTime,
) -> Result<SourceActivity, ()> {
    let root = member_root.to_path_buf();
    let outputs = output_roots.to_vec();
    let outputs_for_closure = outputs.clone();
    // The cutoff is `start - recency` with an *unsigned* recency, so
    // `cutoff <= start` and "modified since the scan began" is already inside
    // "modified since the cutoff". The second disjunct was subsumed by the
    // first and could never change the verdict.
    let is_recent = move |time: SystemTime| time >= cutoff;
    let descend_root = root.clone();
    let markers = NestedRepoMarkers::default();
    let descend_markers = markers.clone();
    let walk = dua_core::walk(
        &root,
        worker_threads(),
        dua_core::Order::ParentFirst,
        walk_options(),
        move |entry| {
            let path = entry.path();
            !is_excluded_multi(
                &descend_root,
                &outputs_for_closure,
                &descend_markers,
                &path,
                entry.file_type.is_dir(),
            )
        },
    );
    let mut newest: Option<SystemTime> = None;
    for item in walk {
        let entry = match item {
            Ok(entry) => entry,
            Err(_) => return Err(()),
        };
        let path = entry.path();
        if is_excluded_multi(&root, &outputs, &markers, &path, entry.file_type.is_dir()) {
            continue;
        }
        let modified = fs::metadata(&path)
            .map_err(|_| ())?
            .modified()
            .map_err(|_| ())?;
        newest = newest_time(newest, modified);
        if is_recent(modified) {
            return Ok(SourceActivity::Recent(modified));
        }
    }
    Ok(SourceActivity::Quiet(newest))
}

fn is_excluded_multi<I, O>(
    member_root: &Path,
    outputs: I,
    markers: &NestedRepoMarkers,
    path: &Path,
    is_dir: bool,
) -> bool
where
    I: IntoIterator<Item = O>,
    O: AsRef<Path>,
{
    if path == member_root {
        return false;
    }
    if outputs.into_iter().any(|output| {
        let output = output.as_ref();
        path == output || path.starts_with(output)
    }) {
        return true;
    }
    if path.file_name().is_some_and(is_vcs_name_os) {
        return true;
    }
    is_dir && markers.probe(path)
}

/// Inventory source activity for every outermost member root, in one pool.
///
/// The verdict is folded in root order, which is the order
/// [`workspace_member_activity`] would have walked the roots: the first
/// `Recent` or `Err` wins, and a later root does not change it. A non-symlink
/// uses the walker's `modified()`. A symlink keeps `fs::metadata`, so the
/// followed mtime is the one the proof function reports. Dropping the walk
/// joins the pool.
pub fn inventory_member_roots_activity(
    member_roots: &[PathBuf],
    output_roots: &[PathBuf],
    cutoff: SystemTime,
) -> Result<SourceActivity, ()> {
    if member_roots.is_empty() {
        return Ok(SourceActivity::Quiet(None));
    }
    let outputs = output_roots.to_vec();
    let markers = NestedRepoMarkers::default();
    let descend_roots = member_roots.to_vec();
    let descend_outputs = outputs.clone();
    let descend_markers = markers.clone();
    let roots: Vec<(usize, PathBuf)> = member_roots.iter().cloned().enumerate().collect();
    let walk = dua_core::walk_roots(
        roots,
        worker_threads(),
        dua_core::Order::ParentFirst,
        walk_options(),
        move |root_idx, entry| {
            let Some(root) = descend_roots.get(root_idx) else {
                return false;
            };
            let path = entry.path();
            !is_excluded_multi(
                root,
                &descend_outputs,
                &descend_markers,
                &path,
                entry.file_type.is_dir(),
            )
        },
    );
    let mut verdicts: Vec<RootActivity> = (0..member_roots.len())
        .map(|_| RootActivity::Pending { newest: None })
        .collect();
    for (index, event) in walk {
        if fold_member_activity(&verdicts).is_some() {
            break;
        }
        let Some(verdict) = verdicts.get_mut(index) else {
            return Err(());
        };
        match event {
            dua_core::RootEvent::Entry(Ok(entry)) => {
                let Some(root) = member_roots.get(index) else {
                    return Err(());
                };
                let path = entry.path();
                if is_excluded_multi(root, &outputs, &markers, &path, entry.file_type.is_dir()) {
                    continue;
                }
                let modified = if entry.file_type.is_symlink() {
                    fs::metadata(&path).and_then(|meta| meta.modified()).ok()
                } else {
                    walker_modified(&entry).ok()
                };
                let Some(modified) = modified else {
                    if matches!(verdict, RootActivity::Pending { .. }) {
                        *verdict = RootActivity::Failed;
                    }
                    continue;
                };
                match verdict {
                    RootActivity::Pending { newest } => {
                        *newest = newest_time(*newest, modified);
                        if modified >= cutoff {
                            *verdict = RootActivity::Recent(modified);
                        }
                    }
                    RootActivity::Recent(_) | RootActivity::Failed | RootActivity::Quiet(_) => {}
                }
            }
            dua_core::RootEvent::Entry(Err(_)) => {
                if matches!(verdict, RootActivity::Pending { .. }) {
                    *verdict = RootActivity::Failed;
                }
            }
            dua_core::RootEvent::Finished => {
                if let RootActivity::Pending { newest } = *verdict {
                    *verdict = RootActivity::Quiet(newest);
                }
            }
        }
    }
    for verdict in &mut verdicts {
        if matches!(verdict, RootActivity::Pending { .. }) {
            *verdict = RootActivity::Failed;
        }
    }
    fold_member_activity(&verdicts).unwrap_or(Err(()))
}

enum RootActivity {
    Pending { newest: Option<SystemTime> },
    Recent(SystemTime),
    Quiet(Option<SystemTime>),
    Failed,
}

fn fold_member_activity(verdicts: &[RootActivity]) -> Option<Result<SourceActivity, ()>> {
    let mut newest: Option<SystemTime> = None;
    for verdict in verdicts {
        match verdict {
            RootActivity::Pending { .. } => return None,
            RootActivity::Failed => return Some(Err(())),
            RootActivity::Recent(time) => return Some(Ok(SourceActivity::Recent(*time))),
            RootActivity::Quiet(time) => {
                newest = match (newest, *time) {
                    (Some(current), Some(next)) => Some(current.max(next)),
                    (Some(current), None) => Some(current),
                    (None, next) => next,
                };
            }
        }
    }
    Some(Ok(SourceActivity::Quiet(newest)))
}

fn walker_modified(entry: &dua_core::Entry) -> Result<SystemTime, ()> {
    entry
        .metadata
        .as_ref()
        .ok_or(())?
        .as_ref()
        .map_err(|_| ())?
        .modified()
        .map_err(|_| ())
}

/// Backdate the modification time of `path` to `when`.
///
/// One copy for every suite that needs it. The Windows branch opens a
/// directory handle with `FILE_FLAG_BACKUP_SEMANTICS` so a workspace root's
/// mtime can actually be backdated; a second copy is a second set of fixture
/// semantics to keep in step with the first.
#[cfg(test)]
pub(crate) fn set_path_modified(path: &Path, when: SystemTime) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, SetFileTime,
        };

        // Windows file times count 100-nanosecond intervals since
        // 1601-01-01, which is 11644473600 seconds after the Unix epoch.
        const EPOCH_OFFSET_TICKS: u128 = 11_644_473_600 * 10_000_000;
        // FILE_WRITE_ATTRIBUTES: the minimum right that permits setting a
        // timestamp, and the one right a directory handle can be granted.
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        let since_epoch = when.duration_since(SystemTime::UNIX_EPOCH).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "timestamp predates the Unix epoch",
            )
        })?;
        let ticks =
            u64::try_from(since_epoch.as_nanos() / 100 + EPOCH_OFFSET_TICKS).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "timestamp out of range")
            })?;
        let filetime = FILETIME {
            dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        // SAFETY: `wide` is a NUL-terminated UTF-16 buffer that outlives
        // the call, the security-attributes pointer is null as documented,
        // and the returned handle is closed on every path below.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_WRITE_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `handle` was opened above and is closed exactly once;
        // `filetime` outlives the call.
        let ok = unsafe {
            SetFileTime(
                handle,
                std::ptr::null(),
                std::ptr::null(),
                &filetime as *const FILETIME,
            )
        };
        // SAFETY: `handle` was successfully opened above.
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if fs::symlink_metadata(path)?.is_dir() {
            fs::File::open(path)?.set_modified(when)
        } else {
            fs::OpenOptions::new()
                .write(true)
                .open(path)?
                .set_modified(when)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn worker_pool_is_bounded() {
        let threads = worker_threads();
        assert!((1..=8).contains(&threads));
    }

    #[cfg(unix)]
    #[test]
    fn collapse_drops_an_unresolved_descendant_below_its_resolved_ancestor() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(dir.path()).unwrap();
        let real = base.join("real");
        fs::create_dir_all(&real).unwrap();
        let link = base.join("link");
        symlink(&real, &link).unwrap();
        let sibling = base.join("sibling");
        fs::create_dir_all(&sibling).unwrap();
        let missing = link.join("missing");

        let collapsed = collapse_outermost(vec![missing.clone(), real.clone(), sibling.clone()]);
        let spellings: Vec<_> = collapsed.iter().map(|r| r.spelling.clone()).collect();
        assert!(
            spellings.contains(&real),
            "the resolved ancestor must survive: {collapsed:?}"
        );
        assert!(
            spellings.contains(&sibling),
            "a disjoint root must survive: {collapsed:?}"
        );
        assert!(
            !spellings.contains(&missing),
            "the unresolved descendant must be dropped: {collapsed:?}"
        );
    }

    #[test]
    fn single_and_batched_target_measures_agree() {
        let dir = tempfile::tempdir().unwrap();
        let mut targets = Vec::new();
        for name in ["a", "b", "c"] {
            let target = dir.path().join(name);
            fs::create_dir_all(&target).unwrap();
            fs::write(target.join("artifact.bin"), vec![9u8; 4096]).unwrap();
            targets.push(target);
        }
        let sparse_dir = dir.path().join("sparse");
        fs::create_dir_all(&sparse_dir).unwrap();
        let sparse = sparse_dir.join("hole.bin");
        fs::File::create(&sparse).unwrap().set_len(1 << 20).unwrap();
        targets.push(sparse_dir);
        let singles: Vec<TargetStats> = targets.iter().map(|t| measure_single_target(t)).collect();
        assert!(singles.iter().all(|s| !s.uncertain && s.entries >= 1));
        let indexed: Vec<(usize, PathBuf)> = targets.iter().cloned().enumerate().collect();
        let batched = measure_many_targets(&indexed);
        assert_eq!(batched.len(), targets.len());
        for ((_, batch), single) in batched.iter().zip(singles.iter()) {
            assert!(!batch.uncertain);
            assert_eq!(batch.entries, single.entries);
            assert_eq!(batch.bytes, single.bytes);
            assert_eq!(batch.newest, single.newest);
        }
        let sparse_stats = singles.last().unwrap();
        assert!(sparse.is_file(), "the sparse fixture exists");
        #[cfg(unix)]
        {
            let apparent = fs::symlink_metadata(&sparse).unwrap().len();
            assert!(
                apparent > sparse_stats.bytes,
                "the fixture must be sparse, apparent={apparent} allocated={}",
                sparse_stats.bytes
            );
        }
        assert_eq!(
            batched.last().unwrap().1.bytes,
            sparse_stats.bytes,
            "inventory bytes and the proof measurement agree on a sparse file"
        );
    }

    #[test]
    fn duplicate_candidate_indices_do_not_panic_and_are_measured_once() {
        // `dua_core::walk_roots` asserts that root indices are unique, so a
        // repeated index used to panic inside the engine. The first occurrence
        // wins and later duplicates are dropped, which also keeps one target's
        // bytes from accumulating into another's shared stats entry.
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::write(first.join("artifact.bin"), vec![9u8; 4096]).unwrap();
        fs::write(second.join("artifact.bin"), vec![9u8; 8192]).unwrap();

        let targets = vec![
            (7usize, first.clone()),
            (7usize, second.clone()),
            (9usize, second.clone()),
        ];
        let measured = measure_many_targets(&targets);
        assert_eq!(measured.len(), 3, "one result per input, in input order");

        // Index 7 is reported twice, measured from the first path only.
        let seven: Vec<&TargetStats> = measured
            .iter()
            .filter(|(i, _)| *i == 7)
            .map(|(_, s)| s)
            .collect();
        assert_eq!(seven.len(), 2);
        assert!(seven.iter().all(|s| !s.uncertain && s.entries == 1));
        assert!(
            seven.windows(2).all(|w| w[0].bytes == w[1].bytes),
            "the duplicated index must not accumulate bytes twice"
        );
        assert_eq!(seven[0].bytes, measure_single_target(&first).bytes);

        // The distinct index is unaffected.
        let nine = measured.iter().find(|(i, _)| *i == 9).unwrap();
        assert_eq!(nine.1.bytes, measure_single_target(&second).bytes);
    }

    #[test]
    fn the_batched_measurement_returns_its_results_in_input_order() {
        // The contract is "one result per input, in input order". A caller
        // that zipped the results with its own inputs would otherwise
        // attribute one target's measurement to another target.
        let dir = tempfile::tempdir().unwrap();
        let mut targets = Vec::new();
        for name in ["a", "b", "c"] {
            let target = dir.path().join(name);
            fs::create_dir_all(&target).unwrap();
            fs::write(target.join("artifact.bin"), vec![9u8; 4096]).unwrap();
            targets.push(target);
        }
        // Deliberately not in index order.
        let indexed = vec![
            (2usize, targets[0].clone()),
            (0usize, targets[1].clone()),
            (1usize, targets[2].clone()),
        ];
        let measured = measure_many_targets(&indexed);
        assert_eq!(measured.len(), 3, "one result per input");
        assert_eq!(
            measured.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
            vec![2, 0, 1],
            "the results come back in the order the inputs were given"
        );
        for ((index, batch), (input_index, target)) in measured.iter().zip(indexed.iter()) {
            assert_eq!(*index, *input_index);
            let single = measure_single_target(target);
            assert_eq!(batch.bytes, single.bytes);
            assert_eq!(batch.entries, single.entries);
        }
    }

    #[test]
    fn a_manifest_directory_under_the_root_is_reported() {
        // `cargo clean --target-dir <root>` removes the whole root, so a
        // package directory inside it means the root holds checked-in
        // sources and not only build output. The measurement is where the
        // shape is caught, because the classification works from the resolved
        // universe and cannot see it.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::create_dir_all(target.join("nested/src")).unwrap();
        fs::write(target.join("nested/Cargo.toml"), b"[package]\n").unwrap();
        fs::write(target.join("artifact.bin"), vec![9u8; 4096]).unwrap();
        let stats = measure_single_target(&target);
        assert_eq!(
            stats.package_dir.as_deref(),
            Some(target.join("nested").as_path()),
            "a manifest under the root makes its directory a package directory"
        );

        // The batched measurement reports it too.
        let batched = measure_many_targets(&[(0usize, target.clone())]);
        assert_eq!(
            batched[0].1.package_dir.as_deref(),
            Some(target.join("nested").as_path())
        );
    }

    #[test]
    fn a_manifest_at_the_root_makes_the_root_the_package_directory() {
        // The other half of the shape above: the manifest sits directly in
        // the measured root, so the root itself is the package directory.
        let dir = tempfile::tempdir().unwrap();
        let with_manifest = dir.path().join("root-with-manifest");
        fs::create_dir_all(&with_manifest).unwrap();
        fs::write(with_manifest.join("Cargo.toml"), b"[package]\n").unwrap();
        let stats = measure_single_target(&with_manifest);
        assert_eq!(
            stats.package_dir.as_deref(),
            Some(with_manifest.as_path()),
            "a manifest at the root makes the root the package directory"
        );
    }

    #[test]
    fn a_cargo_package_staging_area_does_not_disqualify_the_root() {
        // `cargo package` stages the crate it is about to publish under
        // `<target-dir>/package/<name>-<version>/` and writes the manifest it
        // normalized beside the manifest it read. The staging tree is Cargo's
        // own output and `cargo clean` removes it with the rest of the target
        // directory, so it is not checked-in sources.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let staging = target.join("package/probe-0.1.0");
        fs::create_dir_all(staging.join("src")).unwrap();
        fs::write(staging.join("Cargo.toml"), b"[package]\nname = \"probe\"\n").unwrap();
        fs::write(
            staging.join("Cargo.toml.orig"),
            b"[package]\nname = \"probe\"\n",
        )
        .unwrap();
        fs::write(staging.join("src/lib.rs"), b"pub fn f() {}\n").unwrap();
        fs::write(target.join("artifact.bin"), vec![9u8; 4096]).unwrap();
        let stats = measure_single_target(&target);
        assert_eq!(
            stats.package_dir, None,
            "Cargo's own packaging staging area is not checked-in sources"
        );

        // The batched measurement agrees with the proof measurement.
        let batched = measure_many_targets(&[(0usize, target.clone())]);
        assert_eq!(batched[0].1.package_dir, None);
    }

    #[test]
    fn a_package_directory_below_a_staging_area_still_disqualifies_the_root() {
        // The walk does not stop at a staging area. A package directory below
        // one is still a package directory, and the root is still refused —
        // and the directory that is reported is the package directory, not
        // the staging area that sits above it.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let staging = target.join("package/probe-0.1.0");
        let nested = staging.join("target/vendor");
        fs::create_dir_all(staging.join("src")).unwrap();
        fs::create_dir_all(&nested).unwrap();
        fs::write(staging.join("Cargo.toml"), b"[package]\nname = \"probe\"\n").unwrap();
        fs::write(
            staging.join("Cargo.toml.orig"),
            b"[package]\nname = \"probe\"\n",
        )
        .unwrap();
        fs::write(nested.join("Cargo.toml"), b"[package]\nname = \"vendor\"\n").unwrap();
        let stats = measure_single_target(&target);
        assert_eq!(
            stats.package_dir.as_deref(),
            Some(nested.as_path()),
            "the package directory below the staging area is the one that disqualifies the root"
        );
    }

    #[test]
    fn a_half_written_staging_area_is_not_proven_to_be_staging() {
        // A staging area that has not finished being written carries the
        // normalized manifest but not yet the original one. It is not
        // provably Cargo's staging area, so the root is refused: an
        // unfamiliar shape fails closed.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let staging = target.join("package/probe-0.1.0");
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("Cargo.toml"), b"[package]\nname = \"probe\"\n").unwrap();
        let stats = measure_single_target(&target);
        assert_eq!(
            stats.package_dir.as_deref(),
            Some(staging.as_path()),
            "a manifest without the original manifest beside it is not provably staging"
        );
    }

    #[test]
    fn a_staging_area_requires_the_exact_original_manifest_case() {
        // Cargo writes `Cargo.toml` and `Cargo.toml.orig` with the exact case.
        // A case-variant sibling is not Cargo's staging shape, and accepting it
        // on a case-sensitive filesystem could exempt a real checked-in package
        // directory from the refusal.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let package = target.join("package/probe-0.1.0");
        fs::create_dir_all(package.join("src")).unwrap();
        fs::write(package.join("Cargo.toml"), b"[package]\nname = \"probe\"\n").unwrap();
        fs::write(package.join("CARGO.TOML.ORIG"), b"original\n").unwrap();
        fs::write(package.join("src/lib.rs"), b"pub fn f() {}\n").unwrap();
        fs::write(target.join("artifact.bin"), vec![9u8; 4096]).unwrap();
        let stats = measure_single_target(&target);
        assert_eq!(
            stats.package_dir.as_deref(),
            Some(package.as_path()),
            "a case-variant .orig sibling is not Cargo's staging shape"
        );
    }

    #[test]
    fn an_unresolved_relative_path_resolves_to_an_absolute_identity() {
        let cwd = std::env::current_dir().unwrap();
        let missing = PathBuf::from("cargo-cleanme-definitely-missing-relative-root");
        let resolved = resolve_as_far_as_possible(&missing);
        assert!(
            resolved.is_absolute(),
            "an unresolved relative path must still compare by an absolute identity: {}",
            resolved.display()
        );
        assert!(
            resolved.ends_with(&missing),
            "the unresolved tail is preserved: {}",
            resolved.display()
        );
        let canonical_cwd = fs::canonicalize(&cwd).unwrap_or(cwd);
        assert!(
            resolved.starts_with(&canonical_cwd)
                || resolved.starts_with(std::env::current_dir().unwrap()),
            "the resolved path sits under the working directory: {}",
            resolved.display()
        );
        let resolved_root = resolve_root(&missing);
        assert!(resolved_root.identity.is_absolute());
    }

    #[test]
    fn a_staging_area_that_appears_after_the_sizing_is_judged_the_same_way() {
        // The spawn-time re-proof measures the region again. A staging area
        // that appeared after the sizing must not change the verdict: it is
        // the same measurement, so it gives the same answer.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("artifact.bin"), vec![9u8; 4096]).unwrap();
        let before = measure_single_target(&target);
        assert_eq!(
            before.package_dir, None,
            "no manifest, no package directory"
        );

        let staging = target.join("package/probe-0.1.0");
        fs::create_dir_all(staging.join("src")).unwrap();
        fs::write(staging.join("Cargo.toml"), b"[package]\nname = \"probe\"\n").unwrap();
        fs::write(
            staging.join("Cargo.toml.orig"),
            b"[package]\nname = \"probe\"\n",
        )
        .unwrap();
        let after = measure_single_target(&target);
        assert_eq!(
            after.package_dir, None,
            "a staging area that appears late does not change the verdict"
        );
        assert!(
            after.bytes >= before.bytes,
            "the root grew, and the verdict did not change with it"
        );
    }

    #[test]
    fn candidate_count_does_not_grow_worker_pool() {
        let dir = tempfile::tempdir().unwrap();
        let targets: Vec<(usize, PathBuf)> = (0..32)
            .map(|i| {
                let target = dir.path().join(format!("target-{i}"));
                fs::create_dir_all(&target).unwrap();
                fs::write(target.join("file.bin"), [i as u8; 64]).unwrap();
                (i, target)
            })
            .collect();
        assert!(worker_threads() <= 8);
        let results = measure_many_targets(&targets);
        assert_eq!(results.len(), 32);
        assert!(results.iter().all(|(_, s)| !s.uncertain && s.entries == 1));
    }

    #[test]
    fn synthetic_wide_and_deep_trees_count_entries() {
        let dir = tempfile::tempdir().unwrap();
        let wide = dir.path().join("wide");
        fs::create_dir(&wide).unwrap();
        for i in 0..64 {
            fs::write(wide.join(format!("file-{i}.bin")), vec![1u8; 128]).unwrap();
        }
        let stats = measure_single_target(&wide);
        assert!(!stats.uncertain);
        assert_eq!(stats.entries, 64);

        let mut deep = dir.path().join("deep");
        for _ in 0..12 {
            deep = deep.join("level");
            fs::create_dir_all(&deep).unwrap();
        }
        fs::write(deep.join("leaf.bin"), vec![2u8; 256]).unwrap();
        let stats = measure_single_target(&dir.path().join("deep"));
        assert!(!stats.uncertain);
        // 12 directories + 1 file beneath the measured root.
        assert_eq!(stats.entries, 13);
    }

    /// Memoize positive and negative marker probes so descend and entry passes do not read each directory twice.
    /// The per-walk mutex is bounded by visited directories; its lock never spans I/O.
    #[test]
    fn the_marker_memo_records_both_answers() {
        let d = tempfile::tempdir().unwrap();
        let plain = d.path().join("plain");
        let nested = d.path().join("nested");
        fs::create_dir_all(&plain).unwrap();
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join(".git"), b"").unwrap();
        let markers = NestedRepoMarkers::default();
        assert!(!markers.probe(&plain), "a plain directory holds no marker");
        assert!(markers.probe(&nested), "a nested repository holds a marker");
        let recorded = markers.0.lock().unwrap();
        assert_eq!(
            recorded.get(&plain),
            Some(&false),
            "a negative answer must be recorded: the miss is the common one"
        );
        assert_eq!(recorded.get(&nested), Some(&true));
    }

    /// A recent included directory mtime keeps a project active even when its files are old.
    /// *Fails if:* the guard stops counting a directory's own mtime, so a
    /// fixture that backdates its files but not their directories reports quiet.
    #[test]
    fn a_fresh_directory_mtime_keeps_the_project_active() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        fs::create_dir(&project).unwrap();
        let source = project.join("src");
        fs::create_dir(&source).unwrap();
        let file = source.join("lib.rs");
        fs::write(&file, "fn main() {}").unwrap();
        let target = project.join("target");
        fs::create_dir(&target).unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        // The project root and the only source file are old. `src/` is not:
        // creating the file touched it, and that is the only fresh evidence
        // the walk can find. The target is fresh too, but it is excluded.
        set_path_modified(&project, old).unwrap();
        set_path_modified(&file, old).unwrap();
        let now = SystemTime::now();
        let cutoff = now - Duration::from_secs(300);
        match source_activity(&project, &target, now, cutoff).unwrap() {
            SourceActivity::Recent(_) => {}
            SourceActivity::Quiet(_) => {
                panic!("a fresh directory mtime keeps the project active")
            }
        }
    }
    #[test]
    fn source_scan_short_circuits_recent_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("fresh.rs"), "recent").unwrap();
        let now = SystemTime::now() + Duration::from_secs(1);
        let start = now;
        let cutoff = now - Duration::from_secs(300);
        let target = dir.path().join("target");
        fs::create_dir(&target).unwrap();
        match source_activity(dir.path(), &target, start, cutoff).unwrap() {
            SourceActivity::Recent(_) => {}
            SourceActivity::Quiet(_) => panic!("fresh source must short-circuit"),
        }
    }

    /// Both `link/` and `link/.` must still be recognized as symlinks because the initial stat follows their final component.
    #[test]
    #[cfg(unix)]
    fn path_is_symlink_recognises_every_spelling_of_a_link() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("target");
        fs::create_dir(&target).unwrap();
        let link = d.path().join("link");
        symlink(&target, &link).unwrap();

        assert!(path_is_symlink(&link), "the plain spelling");
        assert!(
            path_is_symlink(&link.join("")),
            "a trailing separator must not hide the link"
        );
        assert!(
            path_is_symlink(Path::new(&format!("{}/.", link.display()))),
            "a trailing dot component must not hide the link"
        );

        // The negative cases: a plain directory is not a link, and a path that
        // does not exist is not a link.
        let plain = d.path().join("plain");
        fs::create_dir(&plain).unwrap();
        assert!(!path_is_symlink(&plain), "a plain directory is not a link");
        assert!(
            !path_is_symlink(&d.path().join("nowhere")),
            "a path that does not exist is not a link"
        );
    }

    /// A directory whose name ends in a backslash is not a symlink.
    ///
    /// *Fails if:* the trailing-separator trimming is not platform-aware. `\`
    /// is a separator on Windows and an ordinary filename character on Unix,
    /// so trimming it unconditionally rewrites the path to a *different* one:
    /// the predicate then answered about some other directory and reported a
    /// symlink that was not there. Every caller treats a true answer as "this
    /// is a symlink", so a real directory was refused as one.
    #[test]
    #[cfg(unix)]
    fn a_unix_directory_named_with_a_trailing_backslash_is_not_a_symlink() {
        let d = tempfile::tempdir().unwrap();
        let plain = d.path().join("link\\");
        fs::create_dir_all(&plain).unwrap();
        assert!(
            plain.exists(),
            "the fixture is a real directory with a backslash in its name"
        );
        assert!(
            !path_is_symlink(&plain),
            "a backslash is an ordinary filename character on Unix"
        );
    }

    /// A non-UTF-8 symlink spelling must remain detectable without lossy conversion.
    /// The fixture is Linux-only because macOS cannot represent such filenames; behavior is
    /// platform-independent, with other spellings covered by the Unix-gated test.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_non_utf8_link_spelled_with_a_trailing_separator_is_still_a_symlink() {
        use std::os::unix::ffi::OsStringExt;
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("target");
        fs::create_dir(&target).unwrap();
        let name = std::ffi::OsString::from_vec(b"bad-\xff".to_vec());
        let link = d.path().join(name);
        symlink(&target, &link).unwrap();
        assert!(path_is_symlink(&link), "the plain spelling");

        // The trailing separator is what hides the link from `symlink_metadata`.
        // It is built with `join`, not with `display`, so the bytes of the
        // name survive: a lossy rendering would spell a different path.
        let slashed = link.join("");
        assert!(
            path_is_symlink(&slashed),
            "a trailing separator must not hide a link whose name is not UTF-8"
        );
    }
}
