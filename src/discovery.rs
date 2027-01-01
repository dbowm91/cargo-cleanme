#![allow(clippy::collapsible_if)]
use crate::{
    domain::*,
    error::AppError,
    progress::ProgressObserver,
    traverse::{self, path_is_symlink},
};
use globset::{Glob, GlobSet, GlobSetBuilder};
use std::{
    collections::HashMap,
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone)]
struct Filters {
    globs: GlobSet,
    unignore: Vec<PathBuf>,
}
impl Filters {
    fn new(ignore: &[String], unignore: &[PathBuf]) -> Result<Self, AppError> {
        let mut b = GlobSetBuilder::new();
        for g in ignore {
            b.add(
                Glob::new(g)
                    .map_err(|e| AppError::Config(format!("invalid ignore glob {g}: {e}")))?,
            );
        }
        Ok(Self {
            globs: b.build().map_err(|e| AppError::Config(e.to_string()))?,
            unignore: unignore.to_vec(),
        })
    }
    /// Whether a user rule names this directory **itself**.
    ///
    /// Only here are globs matched, against lossy path text; a broad `*` still
    /// matches when a name is not
    /// valid UTF-8 (Linux only). A pattern that spells the valid part still
    /// only matches what it spells.
    fn directly_ignored(&self, p: &Path) -> bool {
        if self.globs.is_empty() {
            return false;
        }
        self.globs.is_match(traverse::lossy_path_text(p).as_ref())
    }
    /// Whether `p` or an ancestor is directly named by an ignore rule.
    /// A directly named directory is included in the ancestor check.
    /// so a directory a rule names outright is covered here too. The empty
    /// component a relative path would contribute is skipped: it is not a
    /// directory, and a bare `*` would otherwise match it.
    fn inherits_ignore(&self, p: &Path) -> bool {
        p.ancestors()
            .any(|a| !a.as_os_str().is_empty() && self.directly_ignored(a))
    }
    /// The disposition derives from configured rules and path ancestry: ignored
    /// state passes to descendants even when a literal ancestor rule does not
    /// textually match them. Cost is bounded by path depth and rule count, and
    /// decided before descending into the directory.
    fn disposition(&self, p: &Path) -> Disposition {
        // The exact unignore path and everything below it are in scope. Tested
        // first because it is the cheapest test and the only one that can
        // clear an inherited exclusion.
        if self.unignore.iter().any(|u| p.starts_with(u)) {
            return Disposition::ReIncluded;
        }
        // No rule names this directory or anything above it, so there is no
        // excluded state to inherit. This is also the whole explicit-scope
        // case, which arrives with an empty glob set.
        if !self.inherits_ignore(p) {
            return Disposition::Included;
        }
        // Excluded here. An exact unignore path at or below this directory means
        // the walk has to come in far enough to reach it — and no further.
        if self.unignore.iter().any(|u| u.starts_with(p)) {
            return Disposition::PassThrough;
        }
        Disposition::Pruned
    }
}
/// What the user ignore/unignore policy says about one directory.
///
/// `Pruned` refuses the subtree. `PassThrough` stays excluded but permits the
/// ancestry route to an exact `unignore` path; it does **not** include siblings.
///
/// `ReIncluded` alone clears excluded state for the exact unignore path's
/// whole subtree.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Disposition {
    Included,
    Pruned,
    PassThrough,
    ReIncluded,
}
/// Whether an on-disk name is a Cargo manifest on this platform's volumes.
///
/// On case-insensitive macOS/Windows volumes, `cargo.toml` is buildable and
/// must match. On case-sensitive Linux volumes, it is not a Cargo manifest.
fn is_manifest_name(name: &OsStr) -> bool {
    #[cfg(any(target_os = "macos", windows))]
    {
        name.to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case("Cargo.toml"))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        name == OsStr::new("Cargo.toml")
    }
}
fn vcs(n: &OsStr) -> bool {
    n == OsStr::new(".git") || n == OsStr::new(".hg") || n == OsStr::new(".svn")
}
fn system_prune(path: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        ["/proc", "/sys", "/dev", "/run"]
            .iter()
            .any(|excluded| path == Path::new(excluded))
    }
    #[cfg(target_os = "macos")]
    {
        path == Path::new("/dev")
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = path;
        false
    }
}

/// Effective rustup home when its identity is known and absolute.
pub fn effective_rustup_home() -> Option<PathBuf> {
    effective_rustup_home_from(
        env::var_os("RUSTUP_HOME"),
        directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()),
    )
}

fn effective_rustup_home_from(
    configured: Option<std::ffi::OsString>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(configured) = configured {
        let path = PathBuf::from(configured);
        return path.is_absolute().then_some(path);
    }
    home.map(|path| path.join(".rustup"))
}

/// Effective Cargo home when its path is known and absolute.
pub fn effective_cargo_home() -> Option<PathBuf> {
    if let Some(home) = env::var_os("CARGO_HOME") {
        let p = PathBuf::from(home);
        if p.is_absolute() {
            return Some(p);
        }
        return None;
    }
    directories::BaseDirs::new().map(|b| b.home_dir().join(".cargo"))
}

/// Registry/git source trees that must never trigger Cargo resolution.
pub fn cargo_home_prunes() -> Vec<PathBuf> {
    let Some(home) = effective_cargo_home() else {
        return Vec::new();
    };
    vec![home.join("registry"), home.join("git")]
}

fn is_cargo_home_pruned(path: &Path, prunes: &[PathBuf]) -> bool {
    prunes.iter().any(|p| path == *p || path.starts_with(p))
}

/// Expand prune prefixes so they match the spelling a walk emits.
///
/// Walk entries are spelled under the logical walk root, while a prune may be
/// configured through a symlinked `CARGO_HOME`/`RUSTUP_HOME` (or the walk root
/// itself may be a symlink). Adding the resolved spelling of each prune and
/// re-spelling raw and resolved prunes under the root's logical spelling keeps
/// the prune effective in both directions without canonicalizing every entry.
pub(crate) fn prune_prefixes_for_root(root: &Path, prunes: &[PathBuf]) -> Vec<PathBuf> {
    let mut expanded: Vec<PathBuf> = Vec::with_capacity(prunes.len() * 3);
    let mut push = |path: PathBuf| {
        if !expanded.contains(&path) {
            expanded.push(path);
        }
    };
    let resolved_root = crate::traverse::resolve_as_far_as_possible(root);
    for prune in prunes {
        let resolved_prune = crate::traverse::resolve_as_far_as_possible(prune);
        push(prune.clone());
        push(resolved_prune.clone());
        for candidate in [prune, &resolved_prune] {
            if let Ok(relative) = candidate.strip_prefix(&resolved_root) {
                push(root.join(relative));
            }
        }
        // When the walk root is inside the prune, map the prune's resolved
        // ancestor back to the root's logical spelling.
        if let Ok(relative) = resolved_root.strip_prefix(&resolved_prune) {
            let mut ancestor = root.to_path_buf();
            let mut popped = true;
            for _ in relative.components() {
                if !ancestor.pop() {
                    popped = false;
                    break;
                }
            }
            if popped {
                push(ancestor);
            }
        }
    }
    expanded
}

const MAX_DISCOVERY_PROFILE_WORKERS: usize = 32;
const GLOBAL_DISCOVERY_WORKER_CAP: usize = 8;

fn discovery_profile_workers(
    profiling: bool,
    requested: Option<&str>,
    default_workers: usize,
) -> usize {
    if !profiling {
        return default_workers;
    }
    requested
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|workers| *workers > 0)
        .map(|workers| workers.min(MAX_DISCOVERY_PROFILE_WORKERS))
        .unwrap_or(default_workers)
}

fn discovery_profile_skip_metadata(
    profiling: bool,
    requested: Option<&str>,
    default_skip_metadata: bool,
) -> bool {
    if !profiling {
        return default_skip_metadata;
    }
    match requested {
        Some("1" | "true") => true,
        Some("0" | "false") => false,
        _ => default_skip_metadata,
    }
}

fn discovery_profile_order(profiling: bool, requested: Option<&str>) -> dua_core::Order {
    if profiling && requested == Some("completion") {
        dua_core::Order::Completion
    } else {
        dua_core::Order::ParentFirst
    }
}

fn top_level_component<'a>(entry: &'a dua_core::Entry, root: &Path) -> Option<&'a OsStr> {
    if entry.depth == 0 {
        return None;
    }
    if entry.depth == 1 {
        return Some(&entry.file_name);
    }
    entry
        .parent_path
        .strip_prefix(root)
        .ok()
        .and_then(|relative| relative.components().next())
        .map(|component| component.as_os_str())
}

fn entry_is_within(entry: &dua_core::Entry, root: &Path, prefix: &Path) -> bool {
    if entry.depth == 0 {
        return root.starts_with(prefix);
    }
    let parent = entry.parent_path.as_ref();
    parent.starts_with(prefix)
        || (prefix.parent() == Some(parent)
            && prefix
                .file_name()
                .is_some_and(|component| component == entry.file_name))
}

fn entry_is_within_any(entry: &dua_core::Entry, root: &Path, prefixes: &[PathBuf]) -> bool {
    prefixes
        .iter()
        .any(|prefix| entry_is_within(entry, root, prefix))
}

fn record_walk_error(counts: &mut (u64, u64, u64), kind: std::io::ErrorKind) {
    counts.0 = counts.0.saturating_add(1);
    if kind == std::io::ErrorKind::PermissionDenied {
        counts.1 = counts.1.saturating_add(1);
    } else if kind == std::io::ErrorKind::NotFound {
        counts.2 = counts.2.saturating_add(1);
    }
}

/// Whether a *global-only* system prune covers this entry.
///
/// A walk root strictly inside a system prune reopens it for that subtree, so
/// macOS's `/usr/local` exception is not swallowed by `/usr` (`parent_path`
/// would otherwise match every descendant). Cargo and rustup homes remain
/// pruned even when the walk root is inside them.
fn entry_is_system_pruned(entry: &dua_core::Entry, root: &Path, prefixes: &[PathBuf]) -> bool {
    prefixes.iter().any(|prefix| {
        !(root != prefix && root.starts_with(prefix)) && entry_is_within(entry, root, prefix)
    })
}

/// Why a subtree was refused by an internal prune.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PruneKind {
    System,
    Cargo,
    Rustup,
}

/// Which internal prune covers `entry`, in walk priority order.
///
/// The descend decision and refusal counter share this priority so reported
/// reasons cannot diverge from the prune the walk enforced.
fn prune_kind(
    entry: &dua_core::Entry,
    root: &Path,
    cargo_prunes: &[PathBuf],
    rustup_prunes: &[PathBuf],
    system_prunes: &[PathBuf],
) -> Option<PruneKind> {
    if entry_is_system_pruned(entry, root, system_prunes) {
        Some(PruneKind::System)
    } else if entry_is_within_any(entry, root, cargo_prunes) {
        Some(PruneKind::Cargo)
    } else if entry_is_within_any(entry, root, rustup_prunes) {
        Some(PruneKind::Rustup)
    } else {
        None
    }
}

fn top_level_entry_map(
    roots: &[(usize, PathBuf)],
    root_counts: &HashMap<usize, u64>,
    counts: &HashMap<usize, HashMap<OsString, u64>>,
) -> std::collections::BTreeMap<PathBuf, u64> {
    let mut result = std::collections::BTreeMap::new();
    for (&root_idx, &count) in root_counts {
        if let Some((_, root)) = roots.get(root_idx) {
            *result.entry(root.clone()).or_insert(0) += count;
        }
    }
    for (&root_idx, components) in counts {
        let Some((_, root)) = roots.get(root_idx) else {
            continue;
        };
        for (component, &count) in components {
            *result.entry(root.join(component)).or_insert(0) += count;
        }
    }
    result
}

pub struct ManifestDiscovery {
    pub manifests: Vec<PathBuf>,
    pub visited_entries: u64,
    pub pruned_dirs: u64,
    pub diagnostics: Vec<ScanDiagnostic>,
    pub counters: ScanCounters,
    /// Bounded top-level subtree attribution for `--stats` qualification.
    pub top_level_entries: std::collections::BTreeMap<PathBuf, u64>,
    /// False when traversal skipped any region whose exact location was not
    /// supplied by dua-core. Such a walk is positive inventory only.
    pub coverage_complete: bool,
    /// The per-walk-root coverage verdict.
    ///
    /// One entry per walk root, in walk-root order. A root with no
    /// traversal error and no unusable-root condition is *proven*; every other
    /// root is *unproven* and carries the reason in its `detail`.
    pub root_coverage: Vec<RootCoverage>,
}

/// Manifest-first discovery: every plausible user `Cargo.toml` without
/// requiring a sibling `target/`. Cheap prunes run before manifest handling;
/// ignored/pruned paths never invoke Cargo.
pub fn discover_manifests(
    policy: &EffectiveScanPolicy,
    observer: &dyn ProgressObserver,
) -> Result<ManifestDiscovery, AppError> {
    discover_manifests_with_attribution(policy, observer, false)
}

pub fn discover_manifests_with_attribution(
    policy: &EffectiveScanPolicy,
    observer: &dyn ProgressObserver,
    attribution: bool,
) -> Result<ManifestDiscovery, AppError> {
    let global = matches!(policy.scope, ScanScope::Global(_) | ScanScope::Routine(_));
    let configured_global_policy =
        matches!(policy.scope, ScanScope::Global(_)).then(crate::policy::global_discovery_policy);
    let global_policy = match (&policy.scope, configured_global_policy) {
        (ScanScope::Global(roots), Some(candidate))
            if canonical_roots(roots) == canonical_roots(&candidate.roots) =>
        {
            Some(candidate)
        }
        _ => None,
    };
    let roots = match (&policy.scope, &global_policy) {
        (ScanScope::Explicit(p), _) => vec![p.clone()],
        (ScanScope::ExplicitRoots(roots), _) => roots.clone(),
        (ScanScope::Global(_), Some(p)) => p.roots.clone(),
        (ScanScope::Global(v), None) => v.clone(),
        (ScanScope::Routine(v), _) => v.clone(),
    };
    let (ignore, unignore) = match &policy.discovery_filters {
        DiscoveryFilters::Active { ignore, unignore } => (ignore.as_slice(), unignore.as_slice()),
        DiscoveryFilters::Bypassed => (&[][..], &[][..]),
    };
    let filters = Filters::new(ignore, unignore)?;
    let prunes = cargo_home_prunes();
    let rustup_prunes = if global {
        global_policy
            .as_ref()
            .map_or_else(Vec::new, |p| p.managed_tool_prunes.clone())
    } else {
        Vec::new()
    };
    let mut manifests = Vec::new();
    let mut diagnostics = Vec::new();
    let mut visited = 0u64;
    let mut pruned = 0u64;
    let mut coverage_complete = true;
    if global {
        if roots.is_empty() && matches!(policy.scope, ScanScope::Routine(_)) {
            diagnostics.push(ScanDiagnostic {
                severity: DiagnosticSeverity::Info,
                category: DiagnosticCategory::PlatformRoot,
                path: None,
                message: "no Routine roots are available; run `scan` or scan an explicit root"
                    .into(),
            });
        }
        let profile_subtrees = env::var_os("CARGO_CLEANME_PROFILE_SUBTREES").is_some();
        let knobs = global_walk_knobs();
        let discovery_workers = knobs.workers;
        let skip_metadata = knobs.skip_metadata;
        let order = knobs.order;
        return discover_global_roots(
            &roots,
            &filters,
            &prunes,
            &rustup_prunes,
            global_policy
                .as_ref()
                .map_or(&[], |p| p.global_only_prunes.as_slice()),
            &mut manifests,
            &mut diagnostics,
            &mut visited,
            &mut pruned,
            &mut coverage_complete,
            observer,
            discovery_workers,
            profile_subtrees,
            profile_subtrees || attribution,
            skip_metadata,
            order,
        );
    }
    // Only a bounded `scan ROOT` (`Explicit`) bypasses `scan.ignore`
    // unconditionally. `ExplicitRoots` is the cleanup-only boundary and honors
    // the `DiscoveryFilters` its caller supplies: automatic Routine/Full
    // cleanup applies the configured filters, explicit roots bypass them by
    // passing `DiscoveryFilters::Bypassed`.
    let explicit = matches!(policy.scope, ScanScope::Explicit(_));
    let mut visited_dirs = 0u64;
    let mut coverage_complete = true;
    for root in roots {
        if !root_is_usable(&root, &mut diagnostics) {
            coverage_complete = false;
            continue;
        }
        discover_manifests_root(
            &root,
            &filters,
            explicit,
            &prunes,
            &mut manifests,
            &mut diagnostics,
            &mut visited,
            &mut visited_dirs,
            &mut pruned,
            observer,
            &mut coverage_complete,
            explicit_walk_skips_metadata(),
        )?;
    }
    manifests.sort();
    manifests.dedup();
    let counters = ScanCounters {
        directories_visited: visited_dirs,
        directories_pruned: pruned,
        manifests_found: manifests.len() as u64,
        ..Default::default()
    };
    Ok(ManifestDiscovery {
        manifests,
        visited_entries: visited,
        pruned_dirs: pruned,
        diagnostics,
        counters,
        top_level_entries: std::collections::BTreeMap::new(),
        coverage_complete,
        // A bounded walk is not a global walk: it has one root, and the
        // per-root verdict is only about the Full cleanup's learned roots.
        root_coverage: Vec::new(),
    })
}

fn canonical_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots: Vec<_> = roots
        .iter()
        .map(|p| traverse::canonical_or_raw(p))
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

/// A scan root must be an existing, real directory.
///
/// Refuse symlink roots explicitly: the walker does not follow them, and would
/// otherwise report a successful *empty* scan for the requested directory.
fn root_is_usable(root: &Path, diagnostics: &mut Vec<ScanDiagnostic>) -> bool {
    match root_unusable_reason(root) {
        None => true,
        Some(message) => {
            diagnostics.push(ScanDiagnostic {
                severity: DiagnosticSeverity::Error,
                category: DiagnosticCategory::PlatformRoot,
                path: Some(root.to_path_buf()),
                message: message.into(),
            });
            false
        }
    }
}

/// Why a root cannot be walked, using the diagnostic's wording.
/// The coverage verdict reuses this cause rather than inventing another.
fn root_unusable_reason(root: &Path) -> Option<&'static str> {
    if path_is_symlink(root) {
        Some("scan root is a symlink; pass the real directory instead")
    } else if !root.is_dir() {
        Some("scan root is unavailable")
    } else {
        None
    }
}

/// The traversal knobs shared by the global walk and verification pass.
/// A verdict under different settings cannot replace the platform walk's.
struct GlobalWalkKnobs {
    workers: usize,
    profile_subtrees: bool,
    skip_metadata: bool,
    order: dua_core::Order,
}

/// Read once the knobs shared by the platform walk and verification pass.
fn global_walk_knobs() -> GlobalWalkKnobs {
    let profile_subtrees = env::var_os("CARGO_CLEANME_PROFILE_SUBTREES").is_some();
    GlobalWalkKnobs {
        workers: discovery_profile_workers(
            profile_subtrees,
            env::var("CARGO_CLEANME_PROFILE_THREADS").ok().as_deref(),
            traverse::worker_threads().min(GLOBAL_DISCOVERY_WORKER_CAP),
        ),
        profile_subtrees,
        skip_metadata: discovery_profile_skip_metadata(
            profile_subtrees,
            env::var("CARGO_CLEANME_PROFILE_SKIP_METADATA")
                .ok()
                .as_deref(),
            cfg!(any(target_os = "linux", target_os = "macos")),
        ),
        order: discovery_profile_order(
            profile_subtrees,
            env::var("CARGO_CLEANME_PROFILE_ORDER").ok().as_deref(),
        ),
    }
}

/// The explicit walk's unprofiled default: Linux/macOS skip metadata; Windows
/// does not. This ignores profiling overrides so verification uses the same
/// default knobs as the platform walk.
fn explicit_walk_skips_metadata() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
}

/// Verify each root as its own walk root and report its coverage.
///
/// The Full cleanup's proof boundary is the learned root. Each root is proven
/// only when its traversal has no error or unusable-root condition; otherwise
/// it is unproven with the reason.
///
/// Use the platform walk's prune/filter sets so verdicts are comparable. This
/// pass collects no manifests: it measures coverage, not a second discovery.
pub fn verify_root_coverage(
    roots: &[PathBuf],
    policy: &EffectiveScanPolicy,
    observer: &dyn ProgressObserver,
) -> Result<(Vec<RootCoverage>, Vec<ScanDiagnostic>), AppError> {
    let (ignore, unignore) = match &policy.discovery_filters {
        DiscoveryFilters::Active { ignore, unignore } => (ignore.as_slice(), unignore.as_slice()),
        DiscoveryFilters::Bypassed => (&[][..], &[][..]),
    };
    let filters = Filters::new(ignore, unignore)?;
    let platform = crate::policy::global_discovery_policy();
    let knobs = global_walk_knobs();
    let mut manifests = Vec::new();
    let mut diagnostics = Vec::new();
    let mut visited = 0u64;
    let mut pruned = 0u64;
    let mut coverage_complete = true;
    let discovery = discover_global_roots(
        roots,
        &filters,
        &cargo_home_prunes(),
        &platform.managed_tool_prunes,
        &platform.global_only_prunes,
        &mut manifests,
        &mut diagnostics,
        &mut visited,
        &mut pruned,
        &mut coverage_complete,
        observer,
        knobs.workers,
        knobs.profile_subtrees,
        false,
        knobs.skip_metadata,
        knobs.order,
    )?;
    Ok((discovery.root_coverage, discovery.diagnostics))
}

#[allow(clippy::too_many_arguments)]
fn discover_global_roots(
    roots: &[PathBuf],
    filters: &Filters,
    cargo_prunes: &[PathBuf],
    rustup_prunes: &[PathBuf],
    system_prunes: &[PathBuf],
    manifests: &mut Vec<PathBuf>,
    diagnostics: &mut Vec<ScanDiagnostic>,
    visited: &mut u64,
    pruned: &mut u64,
    coverage_complete: &mut bool,
    observer: &dyn ProgressObserver,
    discovery_workers: usize,
    profile_subtrees: bool,
    collect_attribution: bool,
    skip_metadata: bool,
    order: dua_core::Order,
) -> Result<ManifestDiscovery, AppError> {
    let mut canonical_roots = Vec::new();
    // One coverage entry per walk root, in walk-root order. The ledger
    // is built here rather than after the walk so an unusable root — which
    // never reaches the walker at all — still has a verdict.
    let mut coverage: Vec<RootCoverage> = Vec::new();
    for root in roots {
        let canonical = traverse::canonical_or_raw(root);
        let coverage_index = coverage.len();
        if !root_is_usable(root, diagnostics) {
            *coverage_complete = false;
            coverage.push(RootCoverage {
                root: root.clone(),
                canonical_root: canonical,
                complete: false,
                error_events: 0,
                permission_denied: 0,
                vanished: 0,
                detail: Some(format!(
                    "{} could not be walked: {}",
                    root.display(),
                    root_unusable_reason(root).unwrap_or("the root is unavailable")
                )),
            });
            continue;
        }
        coverage.push(RootCoverage {
            root: root.clone(),
            canonical_root: canonical.clone(),
            complete: true,
            error_events: 0,
            permission_denied: 0,
            vanished: 0,
            detail: None,
        });
        canonical_roots.push((canonical, root.clone(), coverage_index));
    }
    canonical_roots.sort_by(|a, b| a.0.cmp(&b.0));
    canonical_roots.dedup_by(|a, b| a.0 == b.0);
    // Use canonical identities for de-duplication while preserving each
    // selected root's spelling for ignore globs and diagnostics.
    let roots: Vec<_> = canonical_roots
        .iter()
        .map(|(_, logical, _)| logical.clone())
        .collect();
    let roots: Vec<_> = roots.into_iter().enumerate().collect();
    // Walk-root index → coverage-ledger index. The walk reports errors by
    // walk-root index, and the ledger is keyed by the root's own identity.
    let walk_to_coverage: Vec<usize> = canonical_roots
        .iter()
        .map(|(_, _, coverage_index)| *coverage_index)
        .collect();
    let filters = Filters {
        globs: filters.globs.clone(),
        unignore: filters.unignore.clone(),
    };
    let cargo_prunes = cargo_prunes.to_vec();
    let rustup_prunes = rustup_prunes.to_vec();
    let system_prunes = system_prunes.to_vec();
    let cargo_prunes_by_root: Vec<Vec<PathBuf>> = roots
        .iter()
        .map(|(_, root)| prune_prefixes_for_root(root, &cargo_prunes))
        .collect();
    let rustup_prunes_by_root: Vec<Vec<PathBuf>> = roots
        .iter()
        .map(|(_, root)| prune_prefixes_for_root(root, &rustup_prunes))
        .collect();
    let roots_for_walk = roots.clone();
    let descend_filters = filters.clone();
    let descend_cargo_prunes = cargo_prunes.clone();
    let descend_rustup_prunes = rustup_prunes.clone();
    let descend_system_prunes = system_prunes.clone();
    let descend_cargo_prunes_by_root = cargo_prunes_by_root.clone();
    let descend_rustup_prunes_by_root = rustup_prunes_by_root.clone();
    let walk = dua_core::walk_roots(
        roots.iter().map(|(i, p)| (*i, p.clone())),
        discovery_workers,
        order,
        if skip_metadata {
            dua_core::Options::default().skip_metadata()
        } else {
            dua_core::Options::default()
        },
        move |root_idx, entry| {
            if !entry.file_type.is_dir() || entry.file_type.is_symlink() {
                return false;
            }
            let Some((_, root)) = roots_for_walk.get(root_idx) else {
                return false;
            };
            if entry.depth > 0 && (entry.file_name == "target" || vcs(&entry.file_name)) {
                return false;
            }
            let cargo_prunes_for_root = descend_cargo_prunes_by_root
                .get(root_idx)
                .map_or(descend_cargo_prunes.as_slice(), Vec::as_slice);
            let rustup_prunes_for_root = descend_rustup_prunes_by_root
                .get(root_idx)
                .map_or(descend_rustup_prunes.as_slice(), Vec::as_slice);
            if prune_kind(
                entry,
                root,
                cargo_prunes_for_root,
                rustup_prunes_for_root,
                &descend_system_prunes,
            )
            .is_some()
            {
                return false;
            }
            if descend_filters.globs.is_empty() {
                return true;
            }
            let path = entry.path();
            // `PassThrough` descends, and so does `ReIncluded`; only `Pruned`
            // refuses. The internal prunes above are tested first, so a
            // `target`, `.git`, symlink, or Cargo/rustup home stays refused even
            // when it is also a `PassThrough` or `ReIncluded` directory.
            !matches!(descend_filters.disposition(&path), Disposition::Pruned)
        },
    );
    let mut system_count = 0;
    let mut cargo_count = 0;
    let mut rustup_count = 0;
    let mut target_count = 0;
    let mut ignore_count = 0;
    let mut batch_visited = 0;
    let mut batch_pruned = 0;
    let mut top_level_root_counts = collect_attribution.then(HashMap::new);
    let mut top_level_counts: Option<HashMap<usize, HashMap<OsString, u64>>> =
        collect_attribution.then(HashMap::new);
    let mut finished_roots = 0u64;
    let mut manifest_candidates = 0u64;
    let mut manifest_validated = 0u64;
    let mut manifest_validation_time = std::time::Duration::ZERO;
    let mut last_profile = std::time::Instant::now();
    let traversal_started = std::time::Instant::now();
    // Keep bounded aggregate counts per selected root; never retain one
    // diagnostic allocation per traversal event.
    let mut walk_errors: HashMap<usize, (u64, u64, u64)> = HashMap::new();
    let mut visited_dirs = 0u64;
    for (root_idx, event) in walk {
        let entry = match event {
            dua_core::RootEvent::Entry(Ok(e)) => e,
            dua_core::RootEvent::Entry(Err(e)) => {
                *coverage_complete = false;
                let counts = walk_errors.entry(root_idx).or_default();
                record_walk_error(counts, e.kind());
                continue;
            }
            dua_core::RootEvent::Finished => {
                finished_roots += 1;
                continue;
            }
        };
        *visited = visited.saturating_add(1);
        if collect_attribution
            && let Some((_, root)) = roots.get(root_idx)
            && let (Some(root_counts), Some(all_counts)) =
                (top_level_root_counts.as_mut(), top_level_counts.as_mut())
        {
            if entry.depth == 0 {
                *root_counts.entry(root_idx).or_insert(0) += 1;
            } else if let Some(component) = top_level_component(&entry, root) {
                let subtrees = all_counts.entry(root_idx).or_default();
                if let Some(count) = subtrees.get_mut(component) {
                    *count += 1;
                } else {
                    subtrees.insert(component.to_owned(), 1);
                }
            }
        }
        batch_visited += 1;
        if entry.file_type.is_dir() {
            // `directories_visited` counts directories only; `visited` keeps
            // counting every entry (files included) as the traversal total.
            visited_dirs += 1;
        }
        if batch_visited >= 512 {
            observer.dirs_visited(batch_visited);
            batch_visited = 0;
        }
        if entry.file_type.is_dir() {
            let Some((_, root)) = roots.get(root_idx) else {
                continue;
            };
            // A depth-zero entry is a walk root, and a root inside a prune is
            // the root's own problem, not a refused subtree, so it is not
            // counted here.
            let pruned_kind = if entry.depth > 0 {
                let cargo_prunes_for_root = cargo_prunes_by_root
                    .get(root_idx)
                    .map_or(cargo_prunes.as_slice(), Vec::as_slice);
                let rustup_prunes_for_root = rustup_prunes_by_root
                    .get(root_idx)
                    .map_or(rustup_prunes.as_slice(), Vec::as_slice);
                prune_kind(
                    &entry,
                    root,
                    cargo_prunes_for_root,
                    rustup_prunes_for_root,
                    &system_prunes,
                )
            } else {
                None
            };
            let target = entry.depth > 0 && (entry.file_name == "target" || vcs(&entry.file_name));
            // Counted only when the walk actually refused the subtree, so the
            // counter reports skips and nothing else. A `PassThrough` ancestor
            // was entered, and a `ReIncluded` directory is in scope, so neither
            // is a user-ignore prune; the inherited sibling that stays excluded
            // is. Unlike the other reasons this is counted at `depth == 0` as
            // well: a scan root that inherits exclusion from a literal ignored
            // ancestor is now refused outright, and an empty result that reports
            // zero prunes would be unexplainable.
            let ignored = if !filters.globs.is_empty() {
                matches!(filters.disposition(&entry.path()), Disposition::Pruned)
            } else {
                false
            };
            if pruned_kind == Some(PruneKind::System) {
                system_count += 1;
            } else if pruned_kind == Some(PruneKind::Cargo) {
                cargo_count += 1;
            } else if pruned_kind == Some(PruneKind::Rustup) {
                rustup_count += 1;
            } else if target {
                target_count += 1;
            } else if ignored {
                ignore_count += 1;
            }
            if pruned_kind.is_some() || target || ignored {
                *pruned += 1;
                batch_pruned += 1;
            }
        }
        if entry.file_type.is_file() && is_manifest_name(&entry.file_name) {
            manifest_candidates += 1;
            let path = entry.path();
            let validation_started = profile_subtrees.then(std::time::Instant::now);
            let valid = fs::symlink_metadata(&path)
                .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink());
            if let Some(started) = validation_started {
                manifest_validation_time += started.elapsed();
            }
            if valid {
                // A manifest directly under a `PassThrough` directory is
                // still excluded; only `Included`/`ReIncluded` parents are in scope.
                let dir: &Path = path.parent().unwrap_or(path.as_path());
                if !matches!(
                    filters.disposition(dir),
                    Disposition::Included | Disposition::ReIncluded
                ) {
                    continue;
                }
                manifest_validated += 1;
                manifests.push(path);
                observer.manifests_found(1);
            }
        }
        if batch_pruned >= 64 {
            observer.dirs_pruned(batch_pruned);
            batch_pruned = 0;
        }
        if profile_subtrees && last_profile.elapsed() >= std::time::Duration::from_secs(5) {
            // Avoid `unwrap` on coupled flag/maps; a desync yields an
            // empty profile instead of a panic.
            let top_level_entries =
                match (top_level_root_counts.as_ref(), top_level_counts.as_ref()) {
                    (Some(a), Some(b)) => top_level_entry_map(&roots, a, b),
                    _ => std::collections::BTreeMap::new(),
                };
            let profile = top_level_entries
                .iter()
                .map(|(path, count)| format!("{:?}={count}", path))
                .collect::<Vec<_>>()
                .join(" ");
            crate::output::stderr_line(&format!(
                "scan subtree profile: workers={discovery_workers} skip_metadata={skip_metadata} order={} visited={} roots_finished={finished_roots} manifest_candidates={manifest_candidates} manifests_validated={manifest_validated} manifest_validation_seconds={:.3} {profile}",
                if matches!(order, dua_core::Order::Completion) {
                    "completion"
                } else {
                    "parent-first"
                },
                *visited,
                manifest_validation_time.as_secs_f64()
            ));
            last_profile = std::time::Instant::now();
        }
    }
    if batch_visited > 0 {
        observer.dirs_visited(batch_visited);
    }
    if batch_pruned > 0 {
        observer.dirs_pruned(batch_pruned);
    }
    let mut buffered: Vec<_> = walk_errors.into_iter().collect();
    buffered.sort_by_key(|(idx, _)| *idx);
    for (idx, (events, denied, vanished)) in buffered {
        // dua-core's error event carries no child path, only the root
        // index. Keep `path: None` (a root would falsely identify the entire
        // root as unreadable) but name the root in the message so the failure
        // is locatable. Fail-closed: `coverage_complete` stays false.
        let root_hint = roots
            .get(idx)
            .map(|(_, r)| format!(" under {}", r.display()))
            .unwrap_or_default();
        // The same failure, recorded against the root that produced it.
        // The verdict is per root because the error event's granularity *is*
        // the root: no child path is available, so a subtree's incompleteness
        // cannot be attributed below it.
        if let Some(coverage_index) = walk_to_coverage.get(idx).copied()
            && let Some(entry) = coverage.get_mut(coverage_index)
        {
            entry.complete = false;
            entry.error_events = events;
            entry.permission_denied = denied;
            entry.vanished = vanished;
            entry.detail = Some(format!(
                "{events} traversal error(s) under {}: {denied} permission-denied, {vanished} vanished, {} other; the skipped region's location is unknown",
                entry.root.display(),
                events.saturating_sub(denied).saturating_sub(vanished)
            ));
        }
        diagnostics.push(ScanDiagnostic {
            severity: DiagnosticSeverity::Warning,
            category: if denied > 0 {
                DiagnosticCategory::PermissionDenied
            } else if vanished > 0 {
                DiagnosticCategory::Vanished
            } else {
                DiagnosticCategory::Metadata
            },
            path: None,
            message: format!(
                "{events} traversal error(s){root_hint}: {denied} permission-denied, {vanished} vanished, {} other; skipped region location unknown",
                events.saturating_sub(denied).saturating_sub(vanished)
            ),
        });
    }
    if profile_subtrees {
        crate::output::stderr_line(&format!(
            "scan phase: traversal_complete elapsed={:.3}s visited={} manifest_candidates={manifest_candidates} manifests_validated={manifest_validated} manifest_validation_seconds={:.3} diagnostics={}",
            traversal_started.elapsed().as_secs_f64(),
            *visited,
            manifest_validation_time.as_secs_f64(),
            diagnostics.len()
        ));
    }
    let sort_started = profile_subtrees.then(std::time::Instant::now);
    manifests.sort();
    let sort_elapsed = sort_started.map_or(std::time::Duration::ZERO, |started| started.elapsed());
    let before_dedup = manifests.len();
    manifests.dedup();
    if profile_subtrees {
        crate::output::stderr_line(&format!(
            "scan phase: manifest_sort_complete seconds={:.3} manifests_before_dedup={before_dedup} manifests_after_dedup={}",
            sort_elapsed.as_secs_f64(),
            manifests.len()
        ));
    }
    let counters = ScanCounters {
        directories_visited: visited_dirs,
        directories_pruned: *pruned,
        platform_system_prunes: system_count,
        cargo_home_prunes: cargo_count,
        rustup_home_prunes: rustup_count,
        target_vcs_prunes: target_count,
        user_ignore_prunes: ignore_count,
        manifests_found: manifests.len() as u64,
        ..Default::default()
    };
    let attribution_started = collect_attribution.then(std::time::Instant::now);
    // Avoid `unwrap` on coupled flag/maps; a desync yields empty
    // attribution instead of a panic.
    let top_level_entries = match (top_level_root_counts.as_ref(), top_level_counts.as_ref()) {
        (Some(a), Some(b)) => top_level_entry_map(&roots, a, b),
        _ => std::collections::BTreeMap::new(),
    };
    if profile_subtrees && let Some(started) = attribution_started {
        crate::output::stderr_line(&format!(
            "scan phase: attribution_finalized seconds={:.3} paths={}",
            started.elapsed().as_secs_f64(),
            top_level_entries.len()
        ));
    }
    Ok(ManifestDiscovery {
        manifests: manifests.clone(),
        visited_entries: *visited,
        pruned_dirs: *pruned,
        diagnostics: std::mem::take(diagnostics),
        counters,
        top_level_entries,
        coverage_complete: *coverage_complete,
        root_coverage: coverage,
    })
}

#[allow(clippy::too_many_arguments)]
fn discover_manifests_root(
    root: &Path,
    filters: &Filters,
    explicit: bool,
    prunes: &[PathBuf],
    manifests: &mut Vec<PathBuf>,
    diagnostics: &mut Vec<ScanDiagnostic>,
    visited: &mut u64,
    visited_dirs: &mut u64,
    pruned: &mut u64,
    observer: &dyn ProgressObserver,
    coverage_complete: &mut bool,
    skip_metadata: bool,
) -> Result<(), AppError> {
    let walker_root = root.to_path_buf();
    let root_path = walker_root.clone();
    let root_for_closure = root_path.clone();
    let descend_filters = Filters {
        globs: filters.globs.clone(),
        unignore: filters.unignore.clone(),
    };
    let root_prunes = prune_prefixes_for_root(&walker_root, prunes);
    let descend_prunes = root_prunes.clone();
    let mut batch_visited = 0u64;
    let mut batch_pruned = 0u64;
    let mut traversal_errors = (0u64, 0u64, 0u64);
    let walk_options = if skip_metadata {
        dua_core::Options::default().skip_metadata()
    } else {
        dua_core::Options::default()
    };
    let mut walk = dua_core::walk(
        &walker_root,
        traverse::worker_threads(),
        dua_core::Order::ParentFirst,
        walk_options,
        move |entry| {
            let path = entry.path();
            if !entry.file_type.is_dir() {
                return false;
            }
            // Symlink directories are never followed (dua-core also refuses).
            if entry.file_type.is_symlink() {
                return false;
            }
            if path != root_for_closure && path.file_name().is_some_and(|n| n == "target" || vcs(n))
            {
                return false;
            }
            if system_prune(&path) {
                return false;
            }
            if is_cargo_home_pruned(&path, &descend_prunes) {
                return false;
            }
            explicit || !matches!(descend_filters.disposition(&path), Disposition::Pruned)
        },
    );
    for item in &mut walk {
        let entry = match item {
            Ok(e) => e,
            Err(e) => {
                *coverage_complete = false;
                record_walk_error(&mut traversal_errors, e.kind());
                continue;
            }
        };
        *visited = visited.saturating_add(1);
        if entry.file_type.is_dir() {
            // `directories_visited` counts directories only; `visited` keeps
            // counting every entry (files included) as the traversal total.
            *visited_dirs = visited_dirs.saturating_add(1);
        }
        batch_visited += 1;
        if batch_visited >= 512 {
            observer.dirs_visited(batch_visited);
            batch_visited = 0;
        }
        let path = entry.path();
        // Count pruned dirs for instrumentation (target/VCS/system/cargo/ignored).
        // The ignore term is the same `Pruned` disposition the descend predicate
        // above uses, so a directory that was entered to reach an `unignore`
        // exception is not counted as a skip.
        if entry.file_type.is_dir()
            && path != root_path
            && (path.file_name().is_some_and(|n| n == "target" || vcs(n))
                || system_prune(&path)
                || is_cargo_home_pruned(&path, &root_prunes)
                || (!explicit && matches!(filters.disposition(&path), Disposition::Pruned)))
        {
            *pruned = pruned.saturating_add(1);
            batch_pruned += 1;
            if batch_pruned >= 64 {
                observer.dirs_pruned(batch_pruned);
                batch_pruned = 0;
            }
        }
        if entry.file_type.is_file() && path.file_name().is_some_and(is_manifest_name) {
            // Require a real file; symlinked manifests are ignored.
            if let Ok(meta) = fs::symlink_metadata(&path)
                && meta.is_file()
                && !meta.file_type().is_symlink()
            {
                // Same `PassThrough` exclusion as the global walk. An
                // explicit root bypasses ignore entirely.
                if !explicit {
                    let dir: &Path = path.parent().unwrap_or(path.as_path());
                    if !matches!(
                        filters.disposition(dir),
                        Disposition::Included | Disposition::ReIncluded
                    ) {
                        continue;
                    }
                }
                manifests.push(path.clone());
                observer.manifests_found(1);
            }
        }
    }
    if batch_visited > 0 {
        observer.dirs_visited(batch_visited);
    }
    if batch_pruned > 0 {
        observer.dirs_pruned(batch_pruned);
    }
    if traversal_errors.0 > 0 {
        // dua-core's error carries no child path; name the explicit root
        // so the diagnostic is locatable. Keep `path: None` and fail-closed.
        diagnostics.push(ScanDiagnostic {
            severity: DiagnosticSeverity::Warning,
            category: if traversal_errors.1 > 0 {
                DiagnosticCategory::PermissionDenied
            } else if traversal_errors.2 > 0 {
                DiagnosticCategory::Vanished
            } else {
                DiagnosticCategory::Metadata
            },
            path: None,
            message: format!(
                "{} traversal error(s) under {}: {} permission-denied, {} vanished, {} other; skipped region location unknown",
                traversal_errors.0,
                root_path.display(),
                traversal_errors.1,
                traversal_errors.2,
                traversal_errors.0.saturating_sub(traversal_errors.1).saturating_sub(traversal_errors.2)
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::NoopObserver;
    use tempfile::tempdir;

    #[test]
    fn more_than_one_thousand_walk_errors_stay_one_bounded_root_record() {
        let mut by_root = HashMap::<usize, (u64, u64, u64)>::new();
        for _ in 0..1_001 {
            record_walk_error(
                by_root.entry(0).or_default(),
                std::io::ErrorKind::PermissionDenied,
            );
        }
        assert_eq!(by_root.len(), 1, "the accumulator stores roots, not events");
        assert_eq!(by_root[&0], (1_001, 1_001, 0));
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_child_keeps_accessible_inventory_and_unknown_coverage_bounded() {
        use std::os::unix::fs::PermissionsExt;

        let d = tempdir().unwrap();
        let root = d.path();
        let readable = root.join("readable");
        let unreadable = root.join("unreadable");
        fs::create_dir(&readable).unwrap();
        fs::create_dir(&unreadable).unwrap();
        fs::write(
            readable.join("Cargo.toml"),
            "[package]\nname='ok'\nversion='0.1.0'\n",
        )
        .unwrap();
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(
            fs::read_dir(&unreadable).is_err(),
            "premise: effective user cannot read child"
        );

        let mut manifests = Vec::new();
        let mut diagnostics = Vec::new();
        let mut visited = 0;
        let mut visited_dirs = 0;
        let mut pruned = 0;
        let mut coverage_complete = true;
        discover_manifests_root(
            root,
            &Filters::new(&[], &[]).unwrap(),
            false,
            &[],
            &mut manifests,
            &mut diagnostics,
            &mut visited,
            &mut visited_dirs,
            &mut pruned,
            &NoopObserver,
            &mut coverage_complete,
            explicit_walk_skips_metadata(),
        )
        .unwrap();
        assert_eq!(manifests, vec![readable.join("Cargo.toml")]);
        assert!(!coverage_complete);
        assert_eq!(diagnostics.len(), 1, "one aggregate per selected root");
        assert_eq!(
            diagnostics[0].category,
            DiagnosticCategory::PermissionDenied
        );
        assert!(
            diagnostics[0].path.is_none(),
            "the engine supplies no child path"
        );
        assert!(diagnostics[0].message.contains("location unknown"));
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o700)).unwrap();
    }

    /// Collect real walk entries through the same `walk_roots` machinery used
    /// by production, so fixtures always use the platform's `dua_core::Entry`
    /// representation.
    fn walk_entries(roots: &[(usize, PathBuf)]) -> Vec<(usize, dua_core::Entry)> {
        let mut collected = Vec::new();
        let walk = dua_core::walk_roots(
            roots.iter().cloned(),
            2,
            dua_core::Order::ParentFirst,
            dua_core::Options::default().skip_metadata(),
            |_, _| true,
        );
        for (root_idx, event) in walk {
            if let dua_core::RootEvent::Entry(Ok(entry)) = event {
                collected.push((root_idx, entry));
            }
        }
        collected
    }

    /// The single entry named `relative` seen while walking `root_idx`.
    ///
    /// Panics when the tree does not actually produce that entry, so a fixture
    /// that stops matching production enumeration fails loudly instead of
    /// quietly asserting nothing.
    fn entry_under<'a>(
        entries: &'a [(usize, dua_core::Entry)],
        root_idx: usize,
        relative: &str,
    ) -> &'a dua_core::Entry {
        entries
            .iter()
            .find(|(idx, entry)| *idx == root_idx && entry.path() == Path::new(relative))
            .map(|(_, entry)| entry)
            .unwrap_or_else(|| panic!("walk did not yield {relative} under root {root_idx}"))
    }

    #[test]
    fn a_root_inside_a_global_prune_reopens_that_prune() {
        // macOS lists both `/` and `/usr/local` as roots and `/usr` as a
        // global-only prune. Matched on `parent_path`, that prune also covers
        // every entry below `/usr/local`, so the exception root would never be
        // walked — the reason developer content under it stays invisible.
        //
        // The tree is a real one under a temp root rather than the literal
        // `/usr`, so the same premise is exercised identically on every lane;
        // the predicates compare prefixes, never absolute spellings.
        let d = tempdir().unwrap();
        let top = d.path();
        for relative in [
            "usr/System",
            "usr/local/bin",
            "usr/local/src/cargo",
            "usr/local/.git",
            "usr/local/cargo/registry/src/serde",
        ] {
            fs::create_dir_all(top.join(relative)).unwrap();
        }

        let prunes = vec![top.join("usr"), top.join("usr/System")];
        let roots = [(0, top.to_path_buf()), (1, top.join("usr/local"))];
        let entries = walk_entries(&roots);

        // From the top root, `usr` and `System` are still refused.
        assert!(entry_is_system_pruned(
            entry_under(&entries, 0, &top.join("usr").to_string_lossy()),
            top,
            &prunes
        ));
        assert!(entry_is_system_pruned(
            entry_under(&entries, 0, &top.join("usr/System").to_string_lossy()),
            top,
            &prunes
        ));

        // From the `/usr/local` root, `/usr` no longer applies at any depth,
        // and nothing else in the list does either.
        for relative in ["usr/local/bin", "usr/local/src/cargo", "usr/local/.git"] {
            assert!(
                !entry_is_system_pruned(
                    entry_under(&entries, 1, &top.join(relative).to_string_lossy()),
                    &top.join("usr/local"),
                    &prunes
                ),
                "{relative} under the /usr/local root must not be pruned by /usr"
            );
        }

        // The exemption is scoped to the root that re-opened the prune: the
        // same entry, walked from the top, is still refused.
        assert!(entry_is_system_pruned(
            entry_under(&entries, 0, &top.join("usr/local").to_string_lossy()),
            top,
            &prunes
        ));

        // Cargo and rustup homes get no such exemption: an explicitly rooted
        // subtree of one is still a registry cache that must not be walked.
        let cargo_prunes = vec![top.join("usr/local/cargo/registry")];
        assert!(entry_is_within_any(
            entry_under(
                &entries,
                1,
                &top.join("usr/local/cargo/registry/src/serde")
                    .to_string_lossy()
            ),
            &top.join("usr/local"),
            &cargo_prunes
        ));
    }

    /// The production walk must apply the `/usr/local` exception with a
    /// non-empty `system_prunes` list. A temp-root fixture exercises its prefix
    /// comparison identically on every platform.
    #[test]
    fn global_walk_descends_into_a_root_that_reopens_a_system_prune() {
        let d = tempdir().unwrap();
        let top = d.path();
        // macOS lists `/` and `/usr/local` as roots and `/usr` as a global-only
        // prune. Matched on `parent_path`, that prune also covers every entry
        // below `/usr/local`, so without the exemption the exception root is
        // never walked and developer content under it stays invisible.
        let usr_local = top.join("usr/local");
        for relative in [
            // Developer content: must be found, from the `/usr/local` root.
            "usr/local/bin",
            "usr/local/src/cargo",
            // A Cargo home: the re-opened system prune must not re-open this.
            "usr/local/cargo/registry/src/serde",
            // The protected region: must stay refused.
            "usr/System/Library",
        ] {
            let dir = top.join(relative);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("Cargo.toml"), "").unwrap();
        }

        let found = discover_global_roots(
            &[top.to_path_buf(), usr_local.clone()],
            &Filters::new(&[], &[]).unwrap(),
            &[usr_local.join("cargo/registry")],
            &[],
            &[top.join("usr"), top.join("usr/System")],
            &mut Vec::new(),
            &mut Vec::new(),
            &mut 0,
            &mut 0,
            &mut true,
            &NoopObserver,
            traverse::worker_threads(),
            false,
            false,
            cfg!(target_os = "linux"),
            dua_core::Order::ParentFirst,
        )
        .unwrap();

        // The exact set, not a containment check: `usr/System` and the registry
        // appearing here would mean the prune list is not holding.
        assert_eq!(
            found.manifests,
            vec![
                usr_local.join("bin/Cargo.toml"),
                usr_local.join("src/cargo/Cargo.toml"),
            ],
            "a walk root inside a system prune must be walked; /usr/System and \
             the Cargo registry must stay refused"
        );
        // The reporting half travels with the walk: the re-opened prune must not
        // inflate the system-prune tally, or `--stats`/JSON claims directories
        // were skipped that were in fact visited.
        assert_eq!(
            found.counters.platform_system_prunes, 1,
            "only `usr` itself is refused from the top root"
        );
        assert_eq!(found.counters.cargo_home_prunes, 1);
        assert_eq!(found.counters.directories_pruned, 2);
    }

    #[test]
    fn rustup_home_uses_absolute_override_or_platform_home_only() {
        let home = PathBuf::from("/home/tester");
        let override_home = std::env::current_dir().unwrap().join("tool").join("rustup");
        assert_eq!(
            effective_rustup_home_from(None, Some(home.clone())),
            Some(home.join(".rustup"))
        );
        assert_eq!(
            effective_rustup_home_from(
                Some(override_home.as_os_str().to_owned()),
                Some(home.clone())
            ),
            Some(override_home)
        );
        assert_eq!(
            effective_rustup_home_from(Some("relative/rustup".into()), Some(home)),
            None
        );
        assert_eq!(effective_rustup_home_from(None, None), None);
    }

    #[test]
    fn global_rustup_prune_keeps_adjacent_user_project_reachable() {
        let d = tempdir().unwrap();
        let root = d.path();
        let rustup = root.join("managed/rustup");
        let project = root.join("managed/project");
        fs::create_dir_all(&rustup).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(rustup.join("Cargo.toml"), "").unwrap();
        fs::write(project.join("Cargo.toml"), "").unwrap();
        let found = discover_global_roots(
            &[root.to_path_buf()],
            &Filters::new(&[], &[]).unwrap(),
            &[],
            &[rustup],
            &[],
            &mut Vec::new(),
            &mut Vec::new(),
            &mut 0,
            &mut 0,
            &mut true,
            &NoopObserver,
            traverse::worker_threads(),
            false,
            false,
            cfg!(target_os = "linux"),
            dua_core::Order::ParentFirst,
        )
        .unwrap();
        assert_eq!(found.manifests, vec![project.join("Cargo.toml")]);
        assert_eq!(found.counters.rustup_home_prunes, 1);
        assert_eq!(
            found.counters.directories_pruned,
            found.counters.platform_system_prunes
                + found.counters.cargo_home_prunes
                + found.counters.rustup_home_prunes
                + found.counters.target_vcs_prunes
                + found.counters.user_ignore_prunes
        );

        let explicit = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Explicit(rustup_root_for_test(root)),
            discovery_filters: DiscoveryFilters::Bypassed,
        };
        let explicit_found = discover_manifests(&explicit, &NoopObserver).unwrap();
        assert_eq!(
            explicit_found.manifests.len(),
            1,
            "explicit scopes are authoritative"
        );
    }

    fn rustup_root_for_test(root: &Path) -> PathBuf {
        root.join("managed/rustup")
    }

    #[test]
    fn global_multi_root_walk_deduplicates_equivalent_roots_and_manifests() {
        let d = tempdir().unwrap();
        let root = d.path();
        let project = root.join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Cargo.toml"), "").unwrap();
        let found = discover_global_roots(
            &[root.to_path_buf(), root.to_path_buf()],
            &Filters::new(&[], &[]).unwrap(),
            &[],
            &[],
            &[],
            &mut Vec::new(),
            &mut Vec::new(),
            &mut 0,
            &mut 0,
            &mut true,
            &NoopObserver,
            traverse::worker_threads(),
            false,
            false,
            cfg!(target_os = "linux"),
            dua_core::Order::ParentFirst,
        )
        .unwrap();
        assert_eq!(found.manifests, vec![project.join("Cargo.toml")]);
    }

    #[test]
    fn profiling_worker_override_is_opt_in_and_bounded() {
        assert_eq!(discovery_profile_workers(false, Some("2"), 4), 4);
        assert_eq!(discovery_profile_workers(true, Some("2"), 6), 2);
        assert_eq!(discovery_profile_workers(true, Some("64"), 6), 32);
        assert_eq!(discovery_profile_workers(true, Some("0"), 6), 6);
        assert_eq!(discovery_profile_workers(true, Some("invalid"), 6), 6);
        assert!(!discovery_profile_skip_metadata(false, Some("1"), false));
        assert!(discovery_profile_skip_metadata(true, Some("1"), false));
        assert!(!discovery_profile_skip_metadata(true, Some("0"), true));
        assert!(matches!(
            discovery_profile_order(false, Some("completion")),
            dua_core::Order::ParentFirst
        ));
        assert!(matches!(
            discovery_profile_order(true, Some("completion")),
            dua_core::Order::Completion
        ));
    }

    #[test]
    fn synthetic_wide_and_deep_manifest_set_is_stable_across_worker_caps() {
        let d = tempdir().unwrap();
        let root = d.path().join("tree");
        let mut expected = Vec::new();
        for branch in 0..24 {
            for leaf in 0..12 {
                let project = root
                    .join(format!("branch-{branch:02}"))
                    .join(format!("leaf-{leaf:02}"));
                fs::create_dir_all(&project).unwrap();
                let manifest = project.join("Cargo.toml");
                fs::write(&manifest, "[package]\nname='fixture'\nversion='0.1.0'\n").unwrap();
                fs::write(project.join("payload.dat"), [0u8; 64]).unwrap();
                expected.push(manifest);
            }
        }
        let deep = root.join("deep/a/b/c/d/e/f/g/h/i/j");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("Cargo.toml"), "[workspace]\n").unwrap();
        expected.push(deep.join("Cargo.toml"));
        let hidden = root.join(".hidden-project");
        fs::create_dir_all(&hidden).unwrap();
        fs::write(hidden.join("Cargo.toml"), "[workspace]\n").unwrap();
        expected.push(hidden.join("Cargo.toml"));
        let archive_keep = root.join("archive/keep");
        fs::create_dir_all(&archive_keep).unwrap();
        fs::write(archive_keep.join("Cargo.toml"), "[workspace]\n").unwrap();
        expected.push(archive_keep.join("Cargo.toml"));
        let archive_drop = root.join("archive/drop");
        fs::create_dir_all(&archive_drop).unwrap();
        fs::write(archive_drop.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::create_dir_all(root.join("branch-00/leaf-00/target/nested")).unwrap();
        fs::write(
            root.join("branch-00/leaf-00/target/nested/Cargo.toml"),
            "[workspace]\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            let outside = d.path().join("outside");
            fs::create_dir_all(&outside).unwrap();
            fs::write(outside.join("Cargo.toml"), "[workspace]\n").unwrap();
            std::os::unix::fs::symlink(&outside, root.join("linked-outside")).unwrap();
        }
        expected.sort();
        let filters = Filters::new(
            &[format!("{}/archive/*", root.display())],
            std::slice::from_ref(&archive_keep),
        )
        .unwrap();

        for workers in [1, 2, 4, 8, 16, 32] {
            for skip_metadata in [false, true] {
                for order in [dua_core::Order::ParentFirst, dua_core::Order::Completion] {
                    let started = std::time::Instant::now();
                    let found = discover_global_roots(
                        std::slice::from_ref(&root),
                        &filters,
                        &[],
                        &[],
                        &[],
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut 0,
                        &mut 0,
                        &mut true,
                        &NoopObserver,
                        workers,
                        false,
                        true,
                        skip_metadata,
                        order,
                    )
                    .unwrap();
                    eprintln!(
                        "synthetic global discovery: workers={workers} skip_metadata={skip_metadata} order={} elapsed={:.3}s entries={} manifests={}",
                        if matches!(order, dua_core::Order::Completion) {
                            "completion"
                        } else {
                            "parent-first"
                        },
                        started.elapsed().as_secs_f64(),
                        found.visited_entries,
                        found.manifests.len()
                    );
                    assert_eq!(
                        found.manifests, expected,
                        "workers={workers} skip_metadata={skip_metadata}"
                    );
                    assert_eq!(found.counters.manifests_found, expected.len() as u64);
                    assert_eq!(
                        found.top_level_entries.values().sum::<u64>(),
                        found.visited_entries,
                        "top-level attribution must account for every visited entry"
                    );
                }
            }
        }
    }
    /// Explicit-root discovery, as `scan <dir>` runs it. An explicit root is
    /// scanned exactly as asked: `scan.ignore` deliberately does not apply.
    fn explicit_manifests(root: &Path) -> ManifestDiscovery {
        discover_manifests(
            &EffectiveScanPolicy {
                recency: std::time::Duration::from_secs(300),
                scope: ScanScope::Explicit(root.to_path_buf()),
                discovery_filters: DiscoveryFilters::Bypassed,
            },
            &NoopObserver,
        )
        .unwrap()
    }

    /// Materialise `Cargo.toml` at each of `projects` under `root`.
    ///
    /// Discovery only requires the manifest to be a real regular file, so an
    /// empty one is enough and keeps these fixtures about scope selection rather
    /// than about workspace resolution.
    fn project_fixtures(root: &Path, projects: &[&str]) {
        for name in projects {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("Cargo.toml"), "").unwrap();
        }
    }

    /// Routine-scope discovery, as `scan --config` runs it: the mode that
    /// consults `scan.ignore` against canonical walk paths.
    fn routine_manifests(
        roots: Vec<PathBuf>,
        ignore: &[String],
        unignore: &[PathBuf],
    ) -> ManifestDiscovery {
        discover_manifests(
            &EffectiveScanPolicy {
                recency: std::time::Duration::from_secs(300),
                scope: ScanScope::Routine(roots),
                discovery_filters: DiscoveryFilters::Active {
                    ignore: ignore.to_vec(),
                    unignore: unignore.to_vec(),
                },
            },
            &NoopObserver,
        )
        .unwrap()
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn manifest_name_is_matched_case_insensitively_where_the_volume_is() {
        // On a case-insensitive volume a project may be stored as
        // `cargo.toml`. Cargo opens it, so the tool must find it too.
        let d = tempdir().unwrap();
        let p = d.path().join("lowercase");
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("cargo.toml"), "").unwrap();
        let canonical = fs::canonicalize(d.path()).unwrap();
        let found = routine_manifests(vec![canonical.clone()], &[], &[]);
        assert_eq!(
            found.manifests,
            vec![canonical.join("lowercase/cargo.toml")],
            "lowercase manifest must be discovered"
        );
    }

    // Only Linux (and other Unix filesystems with raw byte names) can hold a
    // non-UTF-8 name; APFS/NTFS reject one.
    #[cfg(target_os = "linux")]
    #[test]
    fn non_utf8_directory_still_matches_a_broad_ignore_pattern() {
        // A non-UTF-8 name must not bypass every ignore glob: `*` has to prune
        // it so the walker does not descend into a directory the user excluded.
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        let d = tempdir().unwrap();
        let p = d.path().join("keep");
        fs::create_dir_all(&p).unwrap();
        // The walker descends from the *resolved* root, so the directory it
        // visits is spelled under the canonical prefix — not under the
        // caller's. Building the fixture there is what makes the pattern and
        // the path comparable; a temp root that is a symlink (macOS's `/var`)
        // otherwise makes them differ, and the case fails for that reason
        // rather than for the one it names.
        let canonical = fs::canonicalize(&p).unwrap();
        let odd = canonical.join(OsString::from_vec(b"weird-\xff".to_vec()));
        fs::create_dir_all(&odd).unwrap();
        fs::write(odd.join("Cargo.toml"), "").unwrap();
        let filters = Filters::new(&[format!("{}/*", canonical.display())], &[]).unwrap();
        assert!(
            filters.directly_ignored(&odd),
            "a broad pattern must match a non-UTF-8 name"
        );
        assert_eq!(
            filters.disposition(&odd),
            Disposition::Pruned,
            "a directly matched name with no exception below it is refused"
        );
        // The finder itself is unchanged for valid paths.
        assert!(!filters.directly_ignored(&canonical));
    }

    #[test]
    fn directories_visited_counts_directories_not_files() {
        // The counter claimed directories but tallied every entry.
        let d = tempdir().unwrap();
        let p = d.path().join("p");
        fs::create_dir_all(p.join("sub/deeper")).unwrap();
        for file in ["a", "sub/b", "sub/deeper/c"] {
            fs::write(p.join(file), "").unwrap();
        }
        fs::write(p.join("Cargo.toml"), "").unwrap();
        let found = explicit_manifests(d.path());
        assert_eq!(found.manifests, vec![p.join("Cargo.toml")]);
        // d.path(), p, p/sub, p/sub/deeper = 4 directories; entries = 8.
        assert_eq!(found.counters.directories_visited, 4);
        assert_eq!(found.visited_entries, 8);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_scan_root_is_refused_instead_of_scanning_nothing() {
        // `is_dir` follows symlinks, so a symlinked root would produce a
        // successful *empty* scan.
        use std::os::unix::fs::symlink;
        let d = tempdir().unwrap();
        let real = d.path().join("real");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("Cargo.toml"), "").unwrap();
        let link = d.path().join("link");
        symlink(&real, &link).unwrap();
        let mut diagnostics = Vec::new();
        let found = discover_manifests(
            &EffectiveScanPolicy {
                recency: std::time::Duration::from_secs(300),
                scope: ScanScope::Explicit(link.clone()),
                discovery_filters: DiscoveryFilters::Bypassed,
            },
            &NoopObserver,
        )
        .unwrap();
        diagnostics.extend(found.diagnostics);
        assert!(found.manifests.is_empty());
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("symlink") && d.severity == DiagnosticSeverity::Error),
            "{diagnostics:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_scan_root_with_trailing_slash_is_refused() {
        // B1: `symlink_metadata("link/")` follows the link on POSIX, so the
        // trailing-slash spelling must refuse exactly like without one.
        use std::os::unix::fs::symlink;
        let d = tempdir().unwrap();
        let real = d.path().join("real");
        fs::create_dir_all(&real).unwrap();
        let link = d.path().join("link");
        symlink(&real, &link).unwrap();
        let slashed = PathBuf::from(format!("{}/", link.display()));
        let mut diagnostics = Vec::new();
        assert!(
            !root_is_usable(&slashed, &mut diagnostics),
            "a symlinked scan root with a trailing slash must be refused"
        );
        assert!(
            diagnostics.iter().any(|d| d.message.contains("symlink")),
            "{diagnostics:?}"
        );
        let with_dot = PathBuf::from(format!("{}/.", link.display()));
        let mut diagnostics = Vec::new();
        assert!(
            !root_is_usable(&with_dot, &mut diagnostics),
            "a symlinked scan root with a trailing /. must be refused"
        );
    }

    #[test]
    fn discovers_real_manifest_and_prunes_target() {
        let d = tempdir().unwrap();
        let p = d.path().join("p");
        fs::create_dir_all(p.join("target/nested")).unwrap();
        fs::write(p.join("Cargo.toml"), "").unwrap();
        fs::write(p.join("target/nested/Cargo.toml"), "").unwrap();
        let found = explicit_manifests(d.path());
        // Only the real manifest: a nested manifest inside `target/` is pruned.
        assert_eq!(found.manifests, vec![p.join("Cargo.toml")]);
        assert_eq!(
            found.visited_entries, 4,
            "target descendants must be pruned during discovery"
        );
    }

    #[test]
    fn global_attribution_is_unallocated_when_not_requested() {
        let d = tempdir().unwrap();
        let project = d.path().join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Cargo.toml"), "").unwrap();
        let policy = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Global(vec![d.path().to_path_buf()]),
            discovery_filters: DiscoveryFilters::Bypassed,
        };
        let ordinary = discover_manifests_with_attribution(&policy, &NoopObserver, false).unwrap();
        let qualified = discover_manifests_with_attribution(&policy, &NoopObserver, true).unwrap();
        assert!(ordinary.top_level_entries.is_empty());
        assert_eq!(ordinary.manifests, qualified.manifests);
        assert_eq!(ordinary.counters, qualified.counters);
        assert!(!qualified.top_level_entries.is_empty());
    }
    /// Coverage is per learned root: only the unreadable root is unproven,
    /// and its diagnostic names that root.
    #[cfg(unix)]
    #[test]
    fn verification_pass_attributes_coverage_to_the_root_that_failed() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempdir().unwrap();
        let readable = d.path().join("readable");
        let unreadable = d.path().join("unreadable");
        fs::create_dir_all(readable.join("project")).unwrap();
        fs::create_dir_all(unreadable.join("project")).unwrap();
        let locked = unreadable.join("locked");
        fs::create_dir_all(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(
            fs::read_dir(&locked).is_err(),
            "premise: the fixture must produce an unreadable region"
        );
        let policy = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Global(vec![d.path().to_path_buf()]),
            discovery_filters: DiscoveryFilters::Bypassed,
        };
        let (coverage, diagnostics) = verify_root_coverage(
            &[readable.clone(), unreadable.clone()],
            &policy,
            &NoopObserver,
        )
        .unwrap();
        assert_eq!(coverage.len(), 2, "{coverage:?}");
        let readable_verdict = &coverage[0];
        let unreadable_verdict = &coverage[1];
        assert!(
            readable_verdict.complete,
            "a fully readable root must be proven: {readable_verdict:?}"
        );
        assert!(
            !unreadable_verdict.complete,
            "a root with an unreadable region must not be proven: {unreadable_verdict:?}"
        );
        let detail = unreadable_verdict.detail.as_deref().unwrap_or_default();
        assert!(
            detail.contains(&unreadable.display().to_string()),
            "the verdict must name the root that failed: {detail}"
        );
        assert!(
            !detail.contains(&readable.display().to_string()),
            "the verdict must not blame the other root: {detail}"
        );
        // The diagnostic names the same root, not its neighbour.
        let named: Vec<&ScanDiagnostic> = diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message.contains("traversal error"))
            .collect();
        assert_eq!(named.len(), 1, "{diagnostics:?}");
        assert!(
            named[0].message.contains(&unreadable.display().to_string()),
            "the diagnostic must name the failing root: {}",
            named[0].message
        );
    }

    /// The gate must judge a code produced by a real traversal, not a literal.
    #[cfg(unix)]
    #[test]
    fn a_real_traversal_produces_the_code_the_gate_judges() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempdir().unwrap();
        let readable = d.path().join("readable");
        let unreadable = d.path().join("unreadable");
        fs::create_dir_all(readable.join("project")).unwrap();
        fs::create_dir_all(unreadable.join("project")).unwrap();
        let locked = unreadable.join("locked");
        fs::create_dir_all(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(
            fs::read_dir(&locked).is_err(),
            "premise: the fixture must produce an unreadable region"
        );
        let policy = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Global(vec![d.path().to_path_buf()]),
            discovery_filters: DiscoveryFilters::Bypassed,
        };
        // The production traversal over the bounded fixture. It must report
        // that it could not complete — that report is the fact the Full
        // cleanup's exit code is derived from.
        let found = discover_manifests_with_attribution(&policy, &NoopObserver, false).unwrap();
        assert!(
            !found.coverage_complete,
            "the real traversal must report that it could not complete"
        );
        let reconciliation_code = i32::from(!found.coverage_complete);
        // The per-root verdict the verification pass produces.
        let (coverage, _) = verify_root_coverage(
            &[readable.clone(), unreadable.clone()],
            &policy,
            &NoopObserver,
        )
        .unwrap();
        let canonical = |path: &Path| traverse::canonical_or_raw(path);
        let state = crate::discovery_state::DiscoveryState {
            schema_version: crate::discovery_state::CURRENT_SCHEMA,
            last_full_at: Some(1),
            learned_roots: vec![
                crate::discovery_state::LearnedRoot {
                    path: canonical(&readable),
                    last_project_seen_at: 1,
                },
                crate::discovery_state::LearnedRoot {
                    path: canonical(&unreadable),
                    last_project_seen_at: 1,
                },
            ],
            ..Default::default()
        };
        // The gate, fed the real code and the real coverage, proves the
        // readable root and refuses the other.
        let verdict =
            crate::policy::full_cleanup_roots(reconciliation_code, Some(state), Some(&coverage))
                .expect("the gate returns a verdict");
        assert_eq!(verdict.proven.len(), 1, "{verdict:?}");
        assert_eq!(verdict.proven[0].0, canonical(&readable));
        assert_eq!(verdict.unproven.len(), 1, "{verdict:?}");
        assert_eq!(verdict.unproven[0].root, canonical(&unreadable));
    }

    #[test]
    fn manifest_discovery_finds_project_without_target() {
        let d = tempdir().unwrap();
        let p = d.path().join("proj");
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("Cargo.toml"), "").unwrap();
        let policy = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Explicit(d.path().to_path_buf()),
            discovery_filters: DiscoveryFilters::Bypassed,
        };
        let noop = NoopObserver;
        let found = discover_manifests(&policy, &noop).unwrap();
        assert_eq!(found.manifests.len(), 1);
        assert_eq!(found.manifests[0], p.join("Cargo.toml"));
    }
    #[test]
    fn manifest_discovery_prunes_target_children() {
        let d = tempdir().unwrap();
        let p = d.path().join("p");
        fs::create_dir_all(p.join("target/nested")).unwrap();
        fs::write(p.join("Cargo.toml"), "").unwrap();
        fs::write(p.join("target/nested/Cargo.toml"), "").unwrap();
        let policy = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Explicit(d.path().to_path_buf()),
            discovery_filters: DiscoveryFilters::Bypassed,
        };
        let noop = NoopObserver;
        let found = discover_manifests(&policy, &noop).unwrap();
        assert_eq!(
            found.manifests.len(),
            1,
            "nested target manifest must be pruned"
        );
    }
    /// The Cargo home's registry is pruned from the scan.
    ///
    /// *Fails if:* a registry under `CARGO_HOME` is walked as a candidate
    /// workspace. The environment mutation runs in a child process:
    /// `CARGO_HOME` is process-global, and a lock over the writers only
    /// leaves another thread free to read it while it is being rewritten.
    #[test]
    #[cfg(unix)]
    fn prune_prefixes_match_both_symlink_spellings() {
        use std::os::unix::fs::symlink;
        let d = tempdir().unwrap();
        let real = d.path().join("real");
        let cargo_dir = real.join("home/.cargo/registry");
        fs::create_dir_all(&cargo_dir).unwrap();
        let alias = d.path().join("alias");
        symlink(&real, &alias).unwrap();

        // Root through the alias, prune through the real path.
        let alias_root = alias.join("home");
        let real_prune = real.join("home/.cargo/registry");
        let expanded = prune_prefixes_for_root(&alias_root, std::slice::from_ref(&real_prune));
        let alias_prune = alias_root.join(".cargo/registry");
        assert!(
            expanded.contains(&alias_prune),
            "the resolved prune must be re-spelled under the logical root: {expanded:?}"
        );
        assert!(is_cargo_home_pruned(&alias_prune, &expanded));

        // Root through the real path, prune through the alias.
        let real_root = real.join("home");
        let alias_prune = alias.join("home/.cargo/registry");
        let expanded = prune_prefixes_for_root(&real_root, &[alias_prune]);
        assert!(
            expanded.contains(&cargo_dir),
            "the logical prune must resolve to the walked spelling: {expanded:?}"
        );
        assert!(is_cargo_home_pruned(&cargo_dir, &expanded));

        // Root inside the prune: the prune as an ancestor must be re-spelled
        // under the root's logical path too.
        let nested_root = alias.join("home/.cargo/registry/crate");
        fs::create_dir_all(&nested_root).unwrap();
        let expanded = prune_prefixes_for_root(&nested_root, &[real.join("home/.cargo")]);
        let logical_ancestor = alias.join("home/.cargo");
        assert!(
            expanded.contains(&logical_ancestor),
            "an ancestor prune must be re-spelled for a nested root: {expanded:?}"
        );
        assert!(is_cargo_home_pruned(
            &alias.join("home/.cargo/registry/crate/src"),
            &expanded
        ));
    }

    #[test]
    fn manifest_discovery_prunes_cargo_home_registry() {
        let out = crate::progress::test_env::run_in_child(
            "DISCOVERY_ENV_PROBE_ARMED",
            "discovery::tests::cargo_home_registry_prune_probe",
        );
        crate::progress::test_env::assert_probe_ran(&out);
    }

    /// Probe for the test above.
    ///
    /// Passes vacuously without the arming marker, so a direct `cargo test`
    /// run never mutates the shared environment. With the marker — a child
    /// process running exactly this one test — it points `CARGO_HOME` at a
    /// temporary home and asserts the prune.
    #[test]
    fn cargo_home_registry_prune_probe() {
        if std::env::var("DISCOVERY_ENV_PROBE_ARMED").is_err() {
            return;
        }
        let d = tempdir().unwrap();
        let cargo_home = d.path().join("cargo-home");
        fs::create_dir_all(cargo_home.join("registry/src/pkg")).unwrap();
        fs::write(cargo_home.join("registry/src/pkg/Cargo.toml"), "").unwrap();
        let proj = d.path().join("proj");
        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("Cargo.toml"), "").unwrap();
        // SAFETY: this process runs exactly this one test, so no other
        // thread can observe the mutation.
        unsafe { std::env::set_var("CARGO_HOME", &cargo_home) };
        let policy = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Explicit(d.path().to_path_buf()),
            discovery_filters: DiscoveryFilters::Bypassed,
        };
        let noop = NoopObserver;
        let found = discover_manifests(&policy, &noop).unwrap();
        assert_eq!(found.manifests.len(), 1);
        assert_eq!(found.manifests[0], proj.join("Cargo.toml"));
    }

    #[test]
    fn manifest_discovery_prunes_registry_under_symlinked_cargo_home() {
        let out = crate::progress::test_env::run_in_child(
            "DISCOVERY_SYMLINK_PRUNE_PROBE_ARMED",
            "discovery::tests::symlinked_cargo_home_prune_probe",
        );
        crate::progress::test_env::assert_probe_ran(&out);
    }

    #[test]
    #[cfg(unix)]
    fn symlinked_cargo_home_prune_probe() {
        use std::os::unix::fs::symlink;
        if std::env::var("DISCOVERY_SYMLINK_PRUNE_PROBE_ARMED").is_err() {
            return;
        }
        let d = tempdir().unwrap();
        let real = d.path().join("real");
        let real_home = real.join("cargo-home");
        fs::create_dir_all(real_home.join("registry/src/pkg")).unwrap();
        fs::write(real_home.join("registry/src/pkg/Cargo.toml"), "").unwrap();
        let alias = d.path().join("cargo-home-link");
        symlink(&real_home, &alias).unwrap();
        let proj = real.join("proj");
        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("Cargo.toml"), "").unwrap();
        // SAFETY: this process runs exactly this one test, so no other
        // thread can observe the mutation.
        unsafe { std::env::set_var("CARGO_HOME", &alias) }
        let policy = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Explicit(real.clone()),
            discovery_filters: DiscoveryFilters::Bypassed,
        };
        let noop = NoopObserver;
        let found = discover_manifests(&policy, &noop).unwrap();
        assert_eq!(
            found.manifests,
            vec![proj.join("Cargo.toml")],
            "a registry under a symlinked CARGO_HOME must still be pruned"
        );
    }

    #[test]
    fn ignored_subtree_never_invokes_cargo_manifest_count_zero_for_pruned() {
        // Fail-fast instrumentation: ignored trees contribute pruned counts and
        // no manifests, so no Cargo subprocess would be invoked for them.
        let d = tempdir().unwrap();
        let archive = d.path().join("archive");
        let skip = archive.join("skip");
        fs::create_dir_all(&skip).unwrap();
        fs::write(skip.join("Cargo.toml"), "").unwrap();
        let policy = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Global(vec![d.path().to_path_buf()]),
            discovery_filters: DiscoveryFilters::Active {
                ignore: vec![format!("{}/*", archive.display())],
                unignore: vec![],
            },
        };
        let noop = NoopObserver;
        let found = discover_manifests(&policy, &noop).unwrap();
        assert!(found.manifests.is_empty());
        assert!(found.counters.directories_pruned > 0 || found.pruned_dirs > 0);
        assert_eq!(
            found.counters.user_ignore_prunes,
            found.counters.directories_pruned
        );
    }
    #[test]
    fn discovery_reaches_unignored_project_without_entering_ignored_sibling() {
        let d = tempdir().unwrap();
        let archive = d.path().join("archive");
        for name in ["keep", "skip"] {
            let p = archive.join(name);
            fs::create_dir_all(p.join("target")).unwrap();
            fs::write(p.join("Cargo.toml"), "").unwrap();
            // literal prefix; the walker itself compares canonical spellings.
        }
        // Global and routine scans walk canonical roots, so ignore patterns are
        // matched against canonical paths. `config::load` normalizes a pattern's
        // literal prefix; the walker itself compares canonical spellings.
        let canonical = fs::canonicalize(d.path()).unwrap();
        let canonical_archive = canonical.join("archive");
        let found = routine_manifests(
            vec![canonical.clone()],
            &[format!("{}/*", canonical_archive.display())],
            &[canonical_archive.join("keep")],
        );
        assert_eq!(
            found.manifests,
            vec![canonical_archive.join("keep/Cargo.toml")]
        );
        // Without the exception the whole archive is pruned.
        let pruned = routine_manifests(
            vec![canonical],
            &[format!("{}/*", canonical_archive.display())],
            &[],
        );
        assert!(pruned.manifests.is_empty());
    }
    #[cfg(unix)]
    #[test]
    fn discovery_rejects_symlink_target() {
        use std::os::unix::fs::symlink;
        let d = tempdir().unwrap();
        let external = d.path().join("external");
        fs::create_dir_all(&external).unwrap();
        let project = d.path().join("p");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Cargo.toml"), "").unwrap();
        symlink(&external, project.join("target")).unwrap();
        // Manifest-first discovery still finds the manifest; eligibility is
        // decided later by output grouping (symlink -> Uncertain).
        let policy = EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope: ScanScope::Explicit(d.path().to_path_buf()),
            discovery_filters: DiscoveryFilters::Bypassed,
        };
        let noop = NoopObserver;
        let found = discover_manifests(&policy, &noop).unwrap();
        assert_eq!(found.manifests.len(), 1);
    }
    #[test]
    fn filters_ignored_parent_keeps_exception_route() {
        // The parent is included, the directly ignored child is refused, and
        // the exact `keep` exception re-includes its subtree.
        let f = Filters::new(
            &["/tmp/archive/*".into()],
            &[PathBuf::from("/tmp/archive/keep")],
        )
        .unwrap();
        assert_eq!(
            f.disposition(Path::new("/tmp/archive")),
            Disposition::Included
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/old")),
            Disposition::Pruned
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/keep")),
            Disposition::ReIncluded
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/keep/child")),
            Disposition::ReIncluded
        );
    }

    #[test]
    fn literal_ignored_ancestor_becomes_pass_through_and_not_inherited_by_siblings() {
        // A literal ignored ancestor excludes `other` by inheritance while
        // permitting traversal through it to reach `keep`.
        let f = Filters::new(
            &["/tmp/archive".into()],
            &[
                PathBuf::from("/tmp/archive/keep"),
                PathBuf::from("/tmp/archive/nested/keep-b"),
            ],
        )
        .unwrap();
        assert_eq!(
            f.disposition(Path::new("/tmp/archive")),
            Disposition::PassThrough,
            "the ignored ancestor is entered only as the route to an exception"
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/other")),
            Disposition::Pruned,
            "an unrelated sibling inherits the exclusion"
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/keep")),
            Disposition::ReIncluded
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/nested")),
            Disposition::PassThrough,
            "intermediate ancestry for a nested exception is entered"
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/nested/other")),
            Disposition::Pruned,
            "a sibling below that intermediate level is still excluded"
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/nested/keep-b")),
            Disposition::ReIncluded
        );
        // A sibling name that merely shares a string prefix is not an ancestor.
        assert_eq!(
            f.disposition(Path::new("/tmp/archive-old")),
            Disposition::Included,
            "`/tmp/archive-old` is not under `/tmp/archive`"
        );
    }

    #[test]
    fn disposition_of_a_recursive_ignore_pattern_is_still_pass_through() {
        // The documented `/**` workaround keeps working, and it reaches the
        // exception through the same pass-through state rather than a special
        // case: `**` names the base directory itself.
        let f = Filters::new(
            &["/tmp/archive/**".into()],
            &[PathBuf::from("/tmp/archive/keep")],
        )
        .unwrap();
        assert_ne!(
            f.disposition(Path::new("/tmp/archive")),
            Disposition::Pruned,
            "the base directory must not be refused, or the exception is unreachable"
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/other")),
            Disposition::Pruned
        );
        assert_eq!(
            f.disposition(Path::new("/tmp/archive/keep/deep")),
            Disposition::ReIncluded
        );
    }

    #[test]
    fn literal_ignored_ancestor_does_not_readmit_ignored_siblings() {
        // Only inherited exclusion from the literal `/archive` rule keeps
        // `other` out; no pattern matches it directly.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(&archive, &["keep", "other"]);

        let found = routine_manifests(
            vec![root.clone()],
            &[archive.to_string_lossy().into_owned()],
            &[archive.join("keep")],
        );
        assert_eq!(
            found.manifests,
            vec![archive.join("keep/Cargo.toml")],
            "the ignored sibling must not re-enter through the exception route"
        );
        // The same tree with no exception at all is still wholly excluded, so
        // the assertion above cannot be satisfied by ignoring the rules.
        let none = routine_manifests(vec![root], &[archive.to_string_lossy().into_owned()], &[]);
        assert!(none.manifests.is_empty());
    }

    #[test]
    fn pass_through_directory_manifest_itself_stays_excluded() {
        // `/archive` is `PassThrough` only to reach `keep`; its direct manifest
        // is a sibling of the exception and must remain excluded.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(&archive, &["", "keep", "other"]);

        let found = routine_manifests(
            vec![root],
            &[archive.to_string_lossy().into_owned()],
            &[archive.join("keep")],
        );
        assert_eq!(
            found.manifests,
            vec![archive.join("keep/Cargo.toml")],
            "only the unignored subtree is in scope; /archive/Cargo.toml is excluded"
        );
    }

    /// `skip_metadata` preserves manifests and prune counts because manifest
    /// validation independently re-stats each path with `symlink_metadata`.
    #[test]
    fn explicit_walk_manifest_and_prune_counts_agree_across_metadata_modes() {
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::write(
            root.join("nested/Cargo.toml"),
            "[package]\nname='nested'\nversion='0.1.0'\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(
            root.join("target/Cargo.toml"),
            "[package]\nname='hidden'\nversion='0.1.0'\n",
        )
        .unwrap();
        #[cfg(unix)]
        let outside_dir = tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = outside_dir.path().join("pkg");
            fs::create_dir_all(&outside).unwrap();
            fs::write(
                outside.join("Cargo.toml"),
                "[package]\nname='out'\nversion='0.1.0'\n",
            )
            .unwrap();
            symlink(&outside, root.join("linked-outside")).unwrap();
            fs::create_dir_all(root.join("alias")).unwrap();
            symlink(root.join("Cargo.toml"), root.join("alias/Cargo.toml")).unwrap();
        }

        let mut observed = Vec::new();
        for skip_metadata in [false, true] {
            let mut manifests = Vec::new();
            let mut diagnostics = Vec::new();
            let mut visited = 0;
            let mut visited_dirs = 0;
            let mut pruned = 0;
            let mut coverage_complete = true;
            discover_manifests_root(
                &root,
                &Filters::new(&[], &[]).unwrap(),
                true,
                &[],
                &mut manifests,
                &mut diagnostics,
                &mut visited,
                &mut visited_dirs,
                &mut pruned,
                &NoopObserver,
                &mut coverage_complete,
                skip_metadata,
            )
            .unwrap();
            manifests.sort();
            observed.push((manifests, pruned, coverage_complete, diagnostics));
        }
        assert_eq!(observed[0].0, observed[1].0, "manifest set");
        assert_eq!(observed[0].1, observed[1].1, "prune total");
        assert_eq!(observed[0].2, observed[1].2, "coverage_complete");
        assert!(observed[0].2, "the fixture is fully readable");
        assert!(observed[0].1 >= 1, "target/ must be counted as pruned");
        let mut expected = vec![root.join("Cargo.toml"), root.join("nested/Cargo.toml")];
        expected.sort();
        assert_eq!(observed[0].0, expected);
        assert!(
            observed[0]
                .0
                .iter()
                .all(|path| !path.ends_with("target/Cargo.toml")),
            "a manifest under target/ is pruned"
        );
    }

    #[test]
    fn explicit_walk_respects_explicit_flag_for_pass_through_manifest() {
        // Explicit half: with `explicit=false` the same `PassThrough`
        // exclusion applies; with `explicit=true` the root bypasses ignore.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(&archive, &["", "keep", "other"]);
        let filters = Filters::new(
            &[archive.to_string_lossy().into_owned()],
            &[archive.join("keep")],
        )
        .unwrap();

        let mut manifests = Vec::new();
        let mut diagnostics = Vec::new();
        let mut visited = 0;
        let mut visited_dirs = 0;
        let mut pruned = 0;
        let mut coverage_complete = true;
        discover_manifests_root(
            &archive,
            &filters,
            false,
            &[],
            &mut manifests,
            &mut diagnostics,
            &mut visited,
            &mut visited_dirs,
            &mut pruned,
            &NoopObserver,
            &mut coverage_complete,
            explicit_walk_skips_metadata(),
        )
        .unwrap();
        manifests.sort();
        assert_eq!(
            manifests,
            vec![archive.join("keep/Cargo.toml")],
            "non-explicit walk must exclude the PassThrough manifest"
        );

        let mut manifests = Vec::new();
        let mut diagnostics = Vec::new();
        let mut visited = 0;
        let mut visited_dirs = 0;
        let mut pruned = 0;
        let mut coverage_complete = true;
        discover_manifests_root(
            &archive,
            &filters,
            true,
            &[],
            &mut manifests,
            &mut diagnostics,
            &mut visited,
            &mut visited_dirs,
            &mut pruned,
            &NoopObserver,
            &mut coverage_complete,
            explicit_walk_skips_metadata(),
        )
        .unwrap();
        manifests.sort();
        let mut expected = vec![
            archive.join("Cargo.toml"),
            archive.join("keep/Cargo.toml"),
            archive.join("other/Cargo.toml"),
        ];
        expected.sort();
        assert_eq!(
            manifests, expected,
            "an explicit root bypasses ignore entirely"
        );
    }

    #[test]
    fn user_ignore_prune_counts_only_the_subtrees_the_walk_refused() {
        // 's instrumentation contract: a sibling pruned because it inherits
        // exclusion is a user-ignore prune; the pass-through ancestor that was
        // entered on purpose, and the re-included directory, are not.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(&archive, &["keep", "other", "third"]);

        let found = routine_manifests(
            vec![root],
            &[archive.to_string_lossy().into_owned()],
            &[archive.join("keep")],
        );
        assert_eq!(
            found.counters.user_ignore_prunes, 2,
            "only `other` and `third` were refused; `archive` was entered and `keep` is in scope"
        );
        assert_eq!(found.counters.directories_pruned, 2);
        assert_eq!(
            found.counters.directories_pruned,
            found.counters.platform_system_prunes
                + found.counters.cargo_home_prunes
                + found.counters.rustup_home_prunes
                + found.counters.target_vcs_prunes
                + found.counters.user_ignore_prunes,
            "the five specific counters must still sum to the total"
        );
    }

    #[test]
    fn wildcard_and_recursive_ignore_patterns_keep_their_documented_behavior() {
        // The two shapes 0.1.6 documented as the workaround must still admit
        // only the exception. They are in one test on purpose: the assertion is
        // that correcting the literal rule left them alone.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(&archive, &["keep", "other"]);
        for pattern in ["*", "**"] {
            let found = routine_manifests(
                vec![root.clone()],
                &[format!("{}/{}", archive.display(), pattern)],
                &[archive.join("keep")],
            );
            assert_eq!(
                found.manifests,
                vec![archive.join("keep/Cargo.toml")],
                "ignore = archive/{pattern} must admit only the exception"
            );
        }
    }

    #[test]
    fn several_exceptions_under_one_ignored_ancestor_are_each_reachable() {
        // One direct exception and one nested exception, with siblings at both
        // levels. Only the two exception subtrees may be discovered.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(
            &archive,
            &["keep-a", "other", "nested/keep-b", "nested/other", "plain"],
        );

        let found = routine_manifests(
            vec![root],
            &[archive.to_string_lossy().into_owned()],
            &[archive.join("keep-a"), archive.join("nested/keep-b")],
        );
        let mut expected = vec![archive.join("keep-a/Cargo.toml")];
        expected.push(archive.join("nested/keep-b/Cargo.toml"));
        expected.sort();
        assert_eq!(found.manifests, expected);
        assert_eq!(
            found.counters.user_ignore_prunes, 3,
            "`other`, `nested/other`, and `plain` are refused; `archive` and `nested` are entered"
        );
    }

    #[test]
    fn a_deeply_nested_exception_never_visits_a_pruned_siblings_subtree() {
        // The strongest form of the containment claim: the pruned sibling holds
        // its own project, so finding it would prove the subtree was walked
        // rather than refused.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(
            &archive,
            &[
                "a/b/c/keep",
                "a/b/sibling/inner",
                "a/sibling/inner",
                "sibling/inner",
            ],
        );

        let found = routine_manifests(
            vec![root],
            &[archive.to_string_lossy().into_owned()],
            &[archive.join("a/b/c/keep")],
        );
        assert_eq!(
            found.manifests,
            vec![archive.join("a/b/c/keep/Cargo.toml")],
            "only the exception subtree is in scope, at every intermediate level"
        );
        assert_eq!(
            found.visited_entries, 10,
            "the three refused siblings' subtrees are never read, so the traversal \
             total counts only root + archive + the pass-through route + the \
             exception + its manifest"
        );
    }

    #[test]
    fn an_exact_unignore_reincludes_the_whole_subtree_at_its_root() {
        // Re-inclusion is for the subtree rooted at the exact path, so a nested
        // project beneath the exception root stays discoverable even though the
        // literal ancestor above it is ignored.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(&archive, &["keep", "keep/nested", "other"]);

        let found = routine_manifests(
            vec![root],
            &[archive.to_string_lossy().into_owned()],
            &[archive.join("keep")],
        );
        let mut expected = vec![archive.join("keep/Cargo.toml")];
        expected.push(archive.join("keep/nested/Cargo.toml"));
        expected.sort();
        assert_eq!(found.manifests, expected);
        assert_eq!(found.counters.user_ignore_prunes, 1, "only `other`");
    }

    /// The cleanup-only boundary (`ExplicitRoots`) honors active discovery
    /// filters, while a bounded `scan ROOT` (`Explicit`) keeps its
    /// unconditional bypass even when filters are supplied.
    #[test]
    fn explicit_roots_honors_active_filters_while_explicit_scope_bypasses_them() {
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(&root, &["keep"]);
        project_fixtures(&archive, &["skipped"]);
        let ignore = [archive.to_string_lossy().into_owned()];
        let policy = |scope| EffectiveScanPolicy {
            recency: std::time::Duration::from_secs(300),
            scope,
            discovery_filters: DiscoveryFilters::Active {
                ignore: ignore.to_vec(),
                unignore: Vec::new(),
            },
        };
        let cleaned = discover_manifests(
            &policy(ScanScope::ExplicitRoots(vec![root.clone()])),
            &NoopObserver,
        )
        .unwrap();
        assert_eq!(
            cleaned.manifests,
            vec![root.join("keep/Cargo.toml")],
            "an automatic cleanup walk must prune scan.ignore subtrees"
        );
        let bounded =
            discover_manifests(&policy(ScanScope::Explicit(root.clone())), &NoopObserver).unwrap();
        assert_eq!(
            bounded.manifests,
            vec![
                root.join("archive/skipped/Cargo.toml"),
                root.join("keep/Cargo.toml"),
            ],
            "a bounded scan ROOT keeps its unconditional bypass"
        );
    }

    #[test]
    fn an_explicit_root_still_bypasses_a_literal_ignore_entirely() {
        // Requirement: a named root means it. The corrected filter must not
        // narrow an explicit scope, or `scan <dir>` would silently lose
        // projects the caller asked for.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(&archive, &["keep", "other"]);

        let mut expected = vec![archive.join("keep/Cargo.toml")];
        expected.push(archive.join("other/Cargo.toml"));
        expected.sort();
        assert_eq!(explicit_manifests(&archive).manifests, expected);
    }

    #[test]
    fn an_exact_unignore_does_not_reopen_an_internal_prune() {
        // Internal target/VCS/symlink prunes precede user filters; unignore
        // cannot bypass them.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        let keep = archive.join("keep");
        project_fixtures(&keep, &["", "target", ".git", "target/nested"]);
        fs::create_dir_all(archive.join("other")).unwrap();

        let found = routine_manifests(
            vec![root],
            &[archive.to_string_lossy().into_owned()],
            &[keep.clone(), keep.join("target"), keep.join(".git")],
        );
        assert_eq!(
            found.manifests,
            vec![keep.join("Cargo.toml")],
            "only the plain project under the exception root is in scope"
        );
        assert_eq!(
            found.counters.target_vcs_prunes, 2,
            "`target` and `.git` are internal prunes"
        );
        assert_eq!(
            found.counters.user_ignore_prunes, 1,
            "only `other`, and an internal prune is never also counted as a user-ignore prune"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_exact_unignore_does_not_reopen_a_symlinked_directory() {
        use std::os::unix::fs::symlink;
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        let keep = archive.join("keep");
        // The target has to sit outside the scan root, or the walk would reach
        // it directly and the assertion would not be about the symlink at all.
        let outside_dir = tempdir().unwrap();
        let outside = fs::canonicalize(outside_dir.path()).unwrap();
        project_fixtures(&keep, &[""]);
        project_fixtures(&outside, &[""]);
        symlink(&outside, keep.join("link")).unwrap();

        let found = routine_manifests(
            vec![root],
            &[archive.to_string_lossy().into_owned()],
            &[keep.clone(), keep.join("link")],
        );
        assert_eq!(
            found.manifests,
            vec![keep.join("Cargo.toml")],
            "a symlinked directory stays refused even when unignored by name"
        );
    }

    #[test]
    fn a_broad_ignored_region_is_pruned_before_its_siblings_are_read() {
        // A refused sibling must not be traversed or discovered; each contains
        // a project, so entering it would inflate the traversal count.
        const SIBLINGS: usize = 200;
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        project_fixtures(&archive, &["keep"]);
        for index in 0..SIBLINGS {
            project_fixtures(&archive, &[&format!("s{index}/inner")]);
        }

        let found = routine_manifests(
            vec![root],
            &[archive.to_string_lossy().into_owned()],
            &[archive.join("keep")],
        );
        assert_eq!(found.manifests, vec![archive.join("keep/Cargo.toml")]);
        assert_eq!(
            found.counters.user_ignore_prunes, SIBLINGS as u64,
            "every sibling is refused, and each refusal is counted once"
        );
        assert_eq!(
            found.visited_entries,
            (SIBLINGS + 4) as u64,
            "root + archive + the exception directory + its manifest: a refused \
             sibling yields its directory entry and nothing beneath it"
        );
    }

    #[test]
    fn an_explicit_unignore_of_the_scan_root_prunes_the_whole_root_visibly() {
        // A scan root inside a literal ignored region is refused outright, and
        // unlike the other reasons that refusal is counted even at depth 0, so
        // an empty scan says why instead of reporting zero prunes.
        let d = tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let archive = root.join("archive");
        let inside = archive.join("inside");
        project_fixtures(&inside, &[""]);

        let found = routine_manifests(
            vec![inside.clone()],
            &[archive.to_string_lossy().into_owned()],
            &[],
        );
        assert!(found.manifests.is_empty());
        assert_eq!(found.counters.directories_pruned, 1);
        assert_eq!(found.counters.user_ignore_prunes, 1);
    }

    #[test]
    fn an_empty_policy_includes_everything() {
        // The explicit-scope case arrives with no rules at all; there is no
        // exclusion to inherit and nothing to re-include.
        let f = Filters::new(&[], &[]).unwrap();
        assert_eq!(
            f.disposition(Path::new("/any/archive")),
            Disposition::Included
        );
        assert!(!f.inherits_ignore(Path::new("/any/archive")));
    }
}
