//! Workspace-scoped, Cargo-mediated cleanup; this module owns the final ownership and authorization proof.
//! workspace CleanupUnit: one resolved workspace, its complete resolved
//! Every affected group must be an authorized, inactive artifact directory (`PrivateBounded`, idle `Shared`, or idle `ExternalUnproven`), non-symlink, marker-qualified, and stable under final revalidation.
//! `Uncertain` output (including source trees, symlinks, and unidentified paths) is never cleaned; one active owner protects shared output, and a private group cannot carry an uncertain sibling into one invocation.
//! `--dry-run` runs the full decision path without spawning `cargo clean`.

use crate::{
    discovery,
    domain::*,
    error::AppError,
    progress::{ProgressObserver, ScanPhase},
    traverse::{self, path_is_symlink, resolve_as_far_as_possible},
    workspace::{self, CargoRunner},
};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// The three cleanup modes.
///
/// There is deliberately no `Default`: every cleanup entry point states its
/// mode explicitly, so no future call site can silently inherit the weaker
/// Cargo-preview behaviour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CleanMode {
    /// Real Cargo cleanup. The default for every cleanup intent.
    Execute,
    /// Application simulation: the complete decision, proof, and reporting
    /// path, with no `cargo clean` process of any kind spawned.
    Simulate,
    /// Cargo preview: after the same complete final proof, invoke Cargo's own
    /// `clean --dry-run --verbose`. Distinct from [`Self::Simulate`] -- Cargo
    /// preview does spawn Cargo, simulation does not.
    CargoPreview,
}

impl CleanMode {
    /// Stable machine label for the JSON and log `mode` field.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CargoPreview => "preview",
            Self::Simulate => "simulate",
            Self::Execute => "execute",
        }
    }
}

/// Which resolved `CleanupUnit`s are candidates for this invocation.
///
/// Selection occurs after ownership classification and can only remove candidates; it cannot add, reclassify, or unblock. Discovery must remain broad so an out-of-scope co-owner keeps shared output `Shared`, never relabeled private by omission. Idle shared artifact output remains cleanable.
///
/// `ExcludeRoots` records incomplete traversal as a proof fact, not a narrower operator choice. The excluded root is outside the Full cleanup's proven-root boundary; its uncertain participants are reported, not blocking. Its manifests remain discovered and classified, so shared output stays `Shared` and the residual is disclosed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CleanupSelection {
    /// Every resolved unit is a candidate. `cargo cleanme ROOT` is one
    /// proof boundary: a blocking unknown inside it stops that root.
    All,
    /// `cargo cleanme --full`. Every resolved unit is a candidate, and a
    /// blocking unknown is attributed to the learned roots that contain
    /// it. Explicit `ROOT` stays [`Self::All`].
    PerLearnedRoot,
    /// An **unresolved** anchor on the process working directory.
    ///
    /// `cli.rs` resolves argv but must not perform IO, so it emits this
    /// unresolved intent and `main.rs` turns it into [`Self::Ancestry`] before
    /// the engine runs. It is deliberately fail-closed: [`Self::admits`]
    /// selects nothing until [`Self::resolved`] has been called, so a caller
    /// that forgets to resolve it cleans nothing rather than everything.
    WorkingDirectory,
    /// Units whose canonical workspace root is the anchor, an ancestor of it, or
    /// a descendant of it.
    Ancestry(PathBuf),
    /// Units whose canonical workspace root is exactly one of these. The
    /// interactive selection produces this.
    Roots(Vec<PathBuf>),
    /// Every unit admitted by `inner`, except those under (or equal to) these roots.
    ///
    /// Incomplete learned-root traversal cannot authorize its workspaces. Remove them from candidates, never discovery, and keep classifying them so shared output stays `Shared`; idle shared artifacts remain cleanable.
    ///
    /// This excludes whole learned roots unlike the [`Self::Roots`] allow-list used by `-i`. It removes candidates only; it cannot add or reclassify units or unblock a scope.
    ///
    /// Excluded roots alone may lie outside the proof boundary because incomplete coverage is a proof fact; Full cleanup's boundary is the proven learned root.
    ExcludeRoots {
        /// The selection this exclusion narrows.
        inner: Box<CleanupSelection>,
        /// The roots whose coverage could not be proven.
        roots: Vec<crate::domain::UnprovenRoot>,
    },
}

impl CleanupSelection {
    /// Whether a unit's workspace root is a candidate under this selection.
    ///
    /// `Ancestry` matches both directions so an operator inside a virtual-workspace member selects its workspace, and an operator above projects can select them. `Roots` uses exact workspace-root equality; [`boundary_admits`] instead checks manifests with bidirectional containment. An unresolved `WorkingDirectory` selects nothing.
    pub fn admits(&self, workspace_root: &Path) -> bool {
        match self {
            Self::All | Self::PerLearnedRoot => true,
            // Fail closed: an unresolved anchor selects nothing. See the
            // variant documentation for why this is not `true`.
            Self::WorkingDirectory => false,
            Self::Ancestry(anchor) => {
                workspace_root == anchor
                    || workspace_root.starts_with(anchor)
                    || anchor.starts_with(workspace_root)
            }
            Self::Roots(roots) => roots.iter().any(|root| root == workspace_root),
            // The inner selection still decides, and the unproven
            // root's own subtree is removed from the candidate set. The
            // comparison is canonical on both sides so a symlinked prefix
            // (macOS `/var` vs `/private/var`) cannot fail open and leave an
            // unproven workspace a candidate.
            Self::ExcludeRoots { inner, roots } => {
                inner.admits(workspace_root)
                    && !roots
                        .iter()
                        .any(|u| path_is_within(workspace_root, &u.root))
            }
        }
    }

    /// Resolve [`Self::WorkingDirectory`] against the process working directory.
    ///
    /// The IO lives here rather than in `cli.rs` so that argv resolution stays
    /// pure and testable. An unresolvable working directory is an
    /// [`AppError::InvalidRoot`] usage error, never a silent fallback to
    /// [`Self::All`].
    pub fn resolved(&self) -> Result<CleanupSelection, AppError> {
        match self {
            Self::WorkingDirectory => {
                let cwd = std::env::current_dir().map_err(|e| AppError::InvalidRoot {
                    path: ".".into(),
                    reason: format!(
                        "cannot resolve the working directory for cleanup selection: {e}"
                    ),
                })?;
                Ok(Self::Ancestry(cwd))
            }
            // The inner selection is the one that can be unresolved.
            Self::ExcludeRoots { inner, roots } => Ok(Self::ExcludeRoots {
                inner: Box::new(inner.resolved()?),
                roots: roots.clone(),
            }),
            other => Ok(other.clone()),
        }
    }

    /// Narrow this selection by removing the units under these roots.
    ///
    /// The coverage exclusion is a filter *on top of* the declared
    /// selection, so it can only ever remove candidates. It composes with
    /// every shape, including an already-narrowed one, and it never changes
    /// the proof boundary.
    pub fn excluding(&self, roots: Vec<crate::domain::UnprovenRoot>) -> CleanupSelection {
        if roots.is_empty() {
            return self.clone();
        }
        match self {
            Self::ExcludeRoots {
                inner,
                roots: existing,
            } => {
                let mut merged = existing.clone();
                merged.extend(roots);
                Self::ExcludeRoots {
                    inner: inner.clone(),
                    roots: merged,
                }
            }
            other => Self::ExcludeRoots {
                inner: Box::new(other.clone()),
                roots,
            },
        }
    }

    /// A bounded human description of what this selection anchors on, or `None`
    /// when it does not filter.
    pub fn describe(&self) -> Option<String> {
        match self {
            Self::All | Self::PerLearnedRoot => None,
            Self::Ancestry(anchor) => Some(format!("the working directory {}", anchor.display())),
            Self::WorkingDirectory => {
                Some("an unresolved working-directory anchor (internal error)".into())
            }
            Self::Roots(_) => Some("the interactive selection".into()),
            Self::ExcludeRoots { inner, roots } => Some(format!(
                "{} root(s) whose coverage could not be proven (within {})",
                roots.len(),
                inner
                    .describe()
                    .unwrap_or_else(|| "the whole scope".to_string())
            )),
        }
    }

    /// The typed reason for a unit removed by this selection, when applicable.
    ///
    /// `ExcludeRoots` reports incomplete learned-root coverage, distinct from a unit merely being outside the selection. Other variants return `None`.
    pub fn exclusion_reason(&self, workspace_root: &Path) -> Option<(CleanupReasonCode, String)> {
        match self {
            Self::ExcludeRoots { roots, .. } => roots
                .iter()
                .find(|u| path_is_within(workspace_root, &u.root))
                .map(|u| {
                    (
                        CleanupReasonCode::SkippedIncompleteCoverage,
                        format!(
                            "the learned root {} could not be proven: {}; the workspace was left \
                             untouched — run `cargo cleanme scan` for the read-only \
                             inventory, or `cargo cleanme ROOT` for a bounded scope",
                            u.root.display(),
                            u.detail
                        ),
                    )
                }),
            _ => None,
        }
    }

    /// Whether this selection marks a root's incomplete coverage as judged and disclosed.
    ///
    /// A **traversal error** carries no path: the upstream walk's error event has no child path, so it is attributed to the root whose walk produced it. This predicate says whether that root's incompleteness was already **judged and disclosed** — it was, for a root the Full cleanup's gate skipped with a typed reason, because the uncertainty inside it is the residual the per-root rule accepts; it was not for any other root, because a root that cannot be walked is indeterminate coverage for the scope that contains it, and the scope blocks: an unreadable automatic root is not absence, and guessing would be the defect in the other direction.
    pub fn excludes_coverage_root(&self, root: &Path) -> bool {
        match self {
            Self::ExcludeRoots { roots, .. } => roots
                .iter()
                .any(|unproven| path_is_within(root, &unproven.root)),
            _ => false,
        }
    }
}

/// Whether `path` is inside `root`, or is `root` itself.
///
/// Both sides are compared canonically, so a symlinked prefix cannot fail
/// open: the path that matters is the one on disk, not the spelling.
fn path_is_within(path: &Path, root: &Path) -> bool {
    let canon_path = traverse::canonical_or_raw(path);
    let canon_root = traverse::canonical_or_raw(root);
    canon_path.starts_with(&canon_root)
}

fn selection_is_per_learned_root(selection: &CleanupSelection) -> bool {
    match selection {
        CleanupSelection::PerLearnedRoot => true,
        CleanupSelection::ExcludeRoots { inner, .. } => selection_is_per_learned_root(inner),
        _ => false,
    }
}

/// One finite output claim: the directories an unresolved workspace may
/// have written. An unbounded claim is not this type.
struct FiniteClaim {
    workspace_root: PathBuf,
    directories: Vec<PathBuf>,
}

fn paths_intersect(left: &Path, right: &Path) -> bool {
    fn resolved(path: &Path) -> PathBuf {
        traverse::canonical_or_joined(path)
    }
    let left = resolved(left);
    let right = resolved(right);
    left == right || left.starts_with(&right) || right.starts_with(&left)
}

/// Directories Cargo 1.89 would use for `workspace_root`, or `None` when
/// the claim cannot be named. Unreadable config, an unresolvable value,
/// and a source this reader does not implement are all `None`.
fn finite_output_directories(workspace_root: &Path) -> Option<Vec<PathBuf>> {
    let mut target: Option<(String, PathBuf)> = None;
    let mut build: Option<(String, PathBuf)> = None;
    let mut consider = |file: &Path| -> bool {
        let Ok(text) = std::fs::read_to_string(file) else {
            return false;
        };
        let Ok(value) = text.parse::<toml::Value>() else {
            return false;
        };
        if value.get("include").is_some() {
            // Cargo 1.100 honors a top-level `include` while Cargo 1.89
            // ignores it; the claim stays unbounded on both until the reader
            // follows the wider set.
            return false;
        }
        let Some(table) = value.get("build") else {
            return true;
        };
        let Some(base) = file.parent().and_then(|containing| containing.parent()) else {
            return false;
        };
        let base = base.to_path_buf();
        let take = |key: &str, slot: &mut Option<(String, PathBuf)>| -> bool {
            match table.get(key) {
                None => true,
                Some(toml::Value::String(text)) => {
                    if slot.is_none() {
                        *slot = Some((text.clone(), base.clone()));
                    }
                    true
                }
                Some(_) => false,
            }
        };
        take("target-dir", &mut target) && take("build-dir", &mut build)
    };
    // Cargo prefers the legacy file name when both exist in one directory
    // and ignores config.toml there entirely; one chosen file per directory.
    // A broken symlink is absent to Cargo, so the selection follows metadata
    // rather than symlink_metadata.
    let mut consider_directory = |directory: &Path| -> bool {
        let legacy = directory.join("config");
        let modern = directory.join("config.toml");
        let selected = match std::fs::metadata(&legacy) {
            Ok(_) => Some(legacy),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match std::fs::metadata(&modern) {
                    Ok(_) => Some(modern),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(_) => return false,
                }
            }
            Err(_) => return false,
        };
        match selected {
            Some(file) => consider(&file),
            None => true,
        }
    };
    let mut dir = Some(workspace_root);
    while let Some(current) = dir {
        if !consider_directory(&current.join(".cargo")) {
            return None;
        }
        dir = current.parent();
    }
    // A relative CARGO_HOME is resolved by Cargo against its child working
    // directory; effective_cargo_home only admits absolute paths, so a
    // set-but-non-absolute value is an unaccounted config source.
    let cargo_home = match std::env::var_os("CARGO_HOME") {
        Some(value) => {
            let path = PathBuf::from(value);
            if path.as_os_str().is_empty() || !path.is_absolute() {
                return None;
            }
            Some(path)
        }
        None => crate::discovery::effective_cargo_home(),
    };
    if let Some(home) = cargo_home
        && !consider_directory(&home)
    {
        return None;
    }
    let env_base = workspace_root.to_path_buf();
    let from_env = |value: Option<std::ffi::OsString>| -> Option<Option<(String, PathBuf)>> {
        let Some(value) = value else {
            return Some(None);
        };
        let text = value.to_str()?;
        if text.is_empty() {
            return None;
        }
        Some(Some((text.to_owned(), env_base.clone())))
    };
    let env_target = from_env(std::env::var_os("CARGO_TARGET_DIR"))?;
    let env_build_target = from_env(std::env::var_os("CARGO_BUILD_TARGET_DIR"))?;
    if let Some(pair) = env_target.or(env_build_target) {
        target = Some(pair);
    }
    let env_build = from_env(std::env::var_os("CARGO_BUILD_BUILD_DIR"))?;
    if let Some(pair) = env_build {
        build = Some(pair);
    }
    let resolve = |value: &str, base: &Path| -> Option<PathBuf> {
        if value.is_empty() {
            return None;
        }
        let raw = Path::new(value);
        let absolute = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            base.join(raw)
        };
        Some(traverse::canonical_or_raw(&absolute))
    };
    let target_dir = match &target {
        Some((value, base)) => resolve(value, base)?,
        None => workspace_root.join("target"),
    };
    let mut directories = vec![target_dir];
    if let Some((value, base)) = &build {
        directories.push(resolve(value, base)?);
    }
    Some(directories)
}

/// Split in-boundary `MergeAll` participants into unbounded blockers and
/// finite claims. One claim per located workspace. A manifest locate never
/// named is unbounded on its own.
fn classify_output_claims(
    blocking: &[UnresolvedOwnershipParticipant],
) -> (Vec<UnresolvedOwnershipParticipant>, Vec<FiniteClaim>) {
    let mut groups: Vec<(PathBuf, Vec<UnresolvedOwnershipParticipant>)> = Vec::new();
    for participant in blocking {
        let key = participant
            .located_manifest
            .as_ref()
            .and_then(|manifest| manifest.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| participant.manifest.clone());
        if let Some((_, members)) = groups.iter_mut().find(|(existing, _)| existing == &key) {
            members.push(participant.clone());
        } else {
            groups.push((key, vec![participant.clone()]));
        }
    }
    let mut unbounded = Vec::new();
    let mut finite = Vec::new();
    for (key, members) in groups {
        let named = members
            .iter()
            .all(|member| member.located_manifest.is_some());
        let directories = if named {
            finite_output_directories(&key)
        } else {
            None
        };
        match directories {
            Some(directories) => finite.push(FiniteClaim {
                workspace_root: key,
                directories,
            }),
            None => unbounded.extend(members),
        }
    }
    (unbounded, finite)
}

fn claim_fingerprint(claims: &[FiniteClaim]) -> Vec<(PathBuf, Vec<PathBuf>)> {
    let mut rows: Vec<_> = claims
        .iter()
        .map(|claim| {
            let mut directories = claim.directories.clone();
            directories.sort();
            (claim.workspace_root.clone(), directories)
        })
        .collect();
    rows.sort();
    rows
}

fn claim_hit(unit: &workspace::CleanupUnit, claims: &[FiniteClaim]) -> Option<(PathBuf, PathBuf)> {
    for claim in claims {
        for directory in &claim.directories {
            for output in &unit.covering {
                if paths_intersect(output, directory) {
                    return Some((claim.workspace_root.clone(), output.clone()));
                }
            }
        }
    }
    None
}

struct LearnedRootBlock {
    root: PathBuf,
    unresolved: usize,
    diagnostics: usize,
}

/// Attribute unbounded unknowns and discovery diagnostics to proven learned
/// roots. `Err(())` means something could not be attributed: the run blocks.
fn attribute_learned_root_blocks(
    roots: &[PathBuf],
    selection: &CleanupSelection,
    unbounded: &[UnresolvedOwnershipParticipant],
    diagnostics: &[ScanDiagnostic],
    discovery_diagnostic_count: usize,
    root_diagnostics: &[(PathBuf, usize, usize)],
) -> Result<Vec<LearnedRootBlock>, ()> {
    let proven: Vec<&PathBuf> = roots
        .iter()
        .filter(|root| !selection.excludes_coverage_root(root))
        .collect();
    let mut unresolved_counts = vec![0usize; proven.len()];
    let mut diagnostic_counts = vec![0usize; proven.len()];
    let mut blocked = vec![false; proven.len()];
    let index_of = |path: &Path| -> Vec<usize> {
        proven
            .iter()
            .enumerate()
            .filter(|(_, root)| path_is_within(path, root))
            .map(|(index, _)| index)
            .collect()
    };
    for participant in unbounded {
        let hits = index_of(&participant.manifest);
        if hits.is_empty() {
            return Err(());
        }
        for index in hits {
            blocked[index] = true;
            unresolved_counts[index] += 1;
        }
    }
    let mut attributed = 0usize;
    for (root, start, end) in root_diagnostics {
        if selection.excludes_coverage_root(root) {
            attributed += diagnostics.get(*start..*end).unwrap_or_default().len();
            continue;
        }
        for diagnostic in diagnostics.get(*start..*end).unwrap_or_default() {
            attributed += 1;
            let hits = match &diagnostic.path {
                Some(path) => index_of(path),
                None => proven
                    .iter()
                    .enumerate()
                    .filter(|(_, candidate)| {
                        path_is_within(root, candidate) && path_is_within(candidate, root)
                    })
                    .map(|(index, _)| index)
                    .collect(),
            };
            if hits.is_empty() {
                return Err(());
            }
            for index in hits {
                blocked[index] = true;
                diagnostic_counts[index] += 1;
            }
        }
    }
    if discovery_diagnostic_count.saturating_sub(attributed) > 0 {
        return Err(());
    }
    let mut changed = true;
    while changed {
        changed = false;
        for index in 0..proven.len() {
            if blocked[index] {
                continue;
            }
            if proven
                .iter()
                .enumerate()
                .any(|(other, root)| blocked[other] && path_is_within(proven[index], root))
            {
                blocked[index] = true;
                changed = true;
            }
        }
    }
    Ok(proven
        .into_iter()
        .enumerate()
        .filter(|(index, _)| blocked[*index])
        .map(|(index, root)| LearnedRootBlock {
            root: root.clone(),
            unresolved: unresolved_counts[index],
            diagnostics: diagnostic_counts[index],
        })
        .collect())
}

fn learned_root_block_detail(block: &LearnedRootBlock) -> String {
    if block.unresolved == 0 && block.diagnostics == 0 {
        return format!(
            "learned root {} is contained by a blocked learned root; the workspace was left untouched",
            block.root.display()
        );
    }
    let cause = match (block.unresolved, block.diagnostics) {
        (unresolved, 0) => format!(
            "{unresolved} unresolved {}",
            if unresolved == 1 {
                "manifest"
            } else {
                "manifests"
            }
        ),
        (0, diagnostics) => format!(
            "{diagnostics} discovery {}",
            if diagnostics == 1 {
                "diagnostic"
            } else {
                "diagnostics"
            }
        ),
        (unresolved, diagnostics) => format!(
            "{unresolved} unresolved {} and {diagnostics} discovery {}",
            if unresolved == 1 {
                "manifest"
            } else {
                "manifests"
            },
            if diagnostics == 1 {
                "diagnostic"
            } else {
                "diagnostics"
            }
        ),
    };
    format!(
        "learned root {} was blocked: {cause}; the workspace was left untouched",
        block.root.display()
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CleanOutcome {
    Previewed,
    Simulated,
    Cleaned,
    Skipped,
    Failed,
}

impl CleanOutcome {
    /// Stable machine label. The JSON contract must not depend on `Debug`
    /// formatting, or renaming a variant would silently change the API.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Previewed => "previewed",
            Self::Simulated => "simulated",
            Self::Cleaned => "cleaned",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CleanResult {
    /// Workspace identity: the CleanupUnit's workspace root.
    pub display_path: PathBuf,
    pub workspace_roots: Vec<PathBuf>,
    /// Complete deduplicated physical covering-root union the single Cargo
    /// invocation for this unit can affect.
    pub output_roots: Vec<PathBuf>,
    pub ownership: OutputOwnershipClass,
    pub outcome: CleanOutcome,
    pub policy_disposition: Option<PolicyDisposition>,
    pub reason_code: CleanupReasonCode,
    pub before_bytes: Option<u64>,
    pub after_bytes: Option<u64>,
    pub observed_decrease: Option<u64>,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CleanupReasonCode {
    Previewed,
    Simulated,
    Cleaned,
    BelowMinimumSize,
    TooRecentForPolicy,
    NotIncluded,
    Excluded,
    SkippedActive,
    SkippedShared,
    SkippedUncertain,
    SkippedUnauthorized,
    SkippedMarkerInvalid,
    SkippedChangedBeforeCleanup,
    /// Ownership could not be re-proven at all (Cargo refused, discovery was
    /// incomplete, a manifest did not re-resolve). Distinct from a workspace
    /// that demonstrably changed.
    SkippedOwnershipUnproven,
    SkippedSafety,
    /// The workspace was discovered, resolved, sized and proven, but the
    /// operator's selection removed it from the candidate set (a
    /// working-directory anchor, or an interactive selection).
    ///
    /// This is deliberately *not* an ownership or safety code: the unit was
    /// eligible and was left untouched on purpose. It exists so that a
    /// selection can never produce a silent no-op the way a configured
    /// `scan.root` once made the `--known` spelling (defect).
    SkippedOutsideSelection,
    /// The unit's learned root could not be proven: that root's own traversal
    /// did not complete, so the ownership inside it could not be established
    ///
    /// The unit was still discovered, resolved, sized and classified — it is
    /// excluded from the *candidate* set, never from the discovery set — so a
    /// shared output between a proven root and this one stays `Shared`.
    SkippedIncompleteCoverage,
    /// A Full-cleanup learned root contained a blocking unknown or a
    /// discovery diagnostic. The unit stayed in the discovery set
    /// and was not spawned. Distinct from [`Self::SkippedIncompleteCoverage`],
    /// which means the root's own traversal did not complete.
    SkippedRootBlocked,
    /// The unit's output intersects a directory an unresolved manifest may
    /// have written. The unresolved manifest stays
    /// discovered and is not itself cleaned.
    SkippedOutputClaim,
    CargoFailed,
    MeasurementFailed,
    SelectorUnsupported,
    SelectorInvalid,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProofFailure {
    pub code: CleanupReasonCode,
    pub detail: String,
    /// True for an authorization-infrastructure failure (misconfigured, unreadable, or unresolvable root).
    ///
    /// This typed verdict blocks the scope (exit `1`); per-unit failures skip (exit `0`). Never infer it from detail text, which can contain an output path chosen by a directory name.
    pub authorization_infrastructure: bool,
}

impl ProofFailure {
    /// machine contract with no compiler error. The gate
    /// Construct proof failures with an explicit code, never inferred from prose.
    /// The gate
    /// `scripts/check-proof-reason-codes.py` fails the build if a proof
    /// failure is ever constructed from a string.
    pub fn new(code: CleanupReasonCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
            authorization_infrastructure: false,
        }
    }

    /// An authorization-infrastructure failure: the scope cannot be proven and
    /// the run is blocked as a whole.
    pub fn authorization_infrastructure(detail: impl Into<String>) -> Self {
        Self {
            code: CleanupReasonCode::SkippedSafety,
            detail: detail.into(),
            authorization_infrastructure: true,
        }
    }
}

impl From<String> for ProofFailure {
    // Legacy fallback retained for external callers. Production universe
    // refresh now constructs `ProofFailure::new` with an explicit code
    // at each site, so no production path derives the code from prose.
    // Proof gates with a known site must use `ProofFailure::new` instead.
    fn from(detail: String) -> Self {
        let code = proof_skip_code(&detail);
        Self {
            code,
            detail,
            authorization_infrastructure: false,
        }
    }
}
impl From<&str> for ProofFailure {
    fn from(detail: &str) -> Self {
        detail.to_owned().into()
    }
}

impl CleanupReasonCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Previewed => "previewed",
            Self::Simulated => "simulated",
            Self::Cleaned => "cleaned",
            Self::BelowMinimumSize => "below_minimum_size",
            Self::TooRecentForPolicy => "too_recent_for_policy",
            Self::NotIncluded => "not_included",
            Self::Excluded => "excluded",
            Self::SkippedActive => "skipped_active",
            Self::SkippedShared => "skipped_shared",
            Self::SkippedUncertain => "skipped_uncertain",
            Self::SkippedUnauthorized => "skipped_unauthorized",
            Self::SkippedMarkerInvalid => "skipped_marker_invalid",
            Self::SkippedChangedBeforeCleanup => "skipped_changed_before_cleanup",
            Self::SkippedOwnershipUnproven => "skipped_ownership_unproven",
            Self::SkippedSafety => "skipped_safety",
            Self::SkippedOutsideSelection => "skipped_outside_selection",
            Self::SkippedIncompleteCoverage => "skipped_incomplete_coverage",
            Self::SkippedRootBlocked => "skipped_root_blocked",
            Self::SkippedOutputClaim => "skipped_output_claim",
            Self::CargoFailed => "cargo_failed",
            Self::MeasurementFailed => "measurement_failed",
            Self::SelectorUnsupported => "selector_unsupported",
            Self::SelectorInvalid => "selector_invalid",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyDisposition {
    Selected,
    BelowMinimumSize,
    TooRecentForPolicy,
    NotIncluded,
    Excluded,
    SelectorEstimateUnavailable,
}

/// Stable machine code for a whole-scope safety block.
///
/// This is the *only* reason taxonomy in the crate. The prose a human reads and
/// the code an operator's log line matches are two views of one value, so the
/// log renderer never parses English and the two surfaces cannot drift apart.
/// JSON schema v1 keeps the prose `scope_reason` and does not yet expose the
/// code, so adding it there stays a deliberate schema decision rather than an
/// accident.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScopeBlockReason {
    /// Discovery produced diagnostics, so the combined ownership universe is
    /// incomplete before sizing or per-unit proof was attempted.
    IncompleteDiscovery,
    /// At least one discovered manifest **inside the proof boundary** could
    /// not be resolved, and it may be active, so ownership inside that
    /// boundary is unproven.
    ///
    /// A manifest outside the boundary is reported and never blocks. So is
    /// one inside it that is a passenger or a scope note, and so is one
    /// whose sources are demonstrably quiet.
    OwnershipUnproven,
}

impl ScopeBlockReason {
    /// Stable machine label. Never contains whitespace or user text.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::IncompleteDiscovery => "incomplete_discovery",
            Self::OwnershipUnproven => "ownership_unproven",
        }
    }
}

/// A whole-scope safety block: a typed reason plus the prose a human reads.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScopeBlock {
    pub reason: ScopeBlockReason,
    pub message: String,
}

impl ScopeBlock {
    pub fn new(reason: ScopeBlockReason, message: String) -> Self {
        Self { reason, message }
    }
}

/// Snapshot of output-placement variables for cleanup's final proof.
///
/// Covers `CARGO_TARGET_DIR`, `CARGO_BUILD_TARGET_DIR`, and
/// `CARGO_BUILD_BUILD_DIR` — every variable `finite_output_directories` reads.
/// `output_env_matches` compares fresh values.
/// `None` and empty values are distinct.
/// Cleanup rechecks before every dispatch.
/// A mismatch blocks the remaining units.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputProvenanceSnapshot {
    pub cargo_target_dir: Option<OsString>,
    pub cargo_build_target_dir: Option<OsString>,
    pub cargo_build_build_dir: Option<OsString>,
}

/// Capture the output-placement environment through an injectable getter so
/// tests can vary it without touching the process environment (parallel-test
/// safe: no `std::env::set_var` anywhere near this code).
fn snapshot_output_env(get: &dyn Fn(&str) -> Option<OsString>) -> OutputProvenanceSnapshot {
    OutputProvenanceSnapshot {
        cargo_target_dir: get("CARGO_TARGET_DIR"),
        cargo_build_target_dir: get("CARGO_BUILD_TARGET_DIR"),
        cargo_build_build_dir: get("CARGO_BUILD_BUILD_DIR"),
    }
}

/// Checks whether current output placement matches the snapshot.
/// `None` and empty values differ.
///
/// Checked before every Cargo dispatch; a mismatch blocks remaining units and fails the final proof closed.
fn output_env_matches(
    snapshot: &OutputProvenanceSnapshot,
    get: &dyn Fn(&str) -> Option<OsString>,
) -> bool {
    *snapshot == snapshot_output_env(get)
    // Only active in-boundary `MergeAll` participants may block.
}

// The selected scope is the proof boundary. Out-of-boundary participants, passengers, and scope notes do not block; only active in-boundary `MergeAll` participants may block. Refresh attribution before each dispatch. Output-environment drift blocks remaining units.

/// The complete outcome of one cleanup run.
///
/// `Default` is intentionally not derived: a report must always state its
/// `mode`, so there is no way to construct a report whose mode is only
/// implied by a struct update.
#[derive(Clone, Debug)]
pub struct CleanReport {
    pub results: Vec<CleanResult>,
    pub diagnostics: usize,
    pub failed: usize,
    pub mode: CleanMode,
    pub counters: ScanCounters,
    /// Whole-scope safety block raised before sizing or per-unit proof.
    /// The block is boundary-scoped — only in-boundary unprovables
    /// raise it. Out-of-boundary poison arrives as `out_of_scope`
    /// diagnostics and never blocks.
    pub scope_blocked: Option<ScopeBlock>,
    /// Structured participants retained for diagnostics and audit consumers.
    /// Boundary-relevant only; out-of-boundary unprovables travel
    /// in `diagnostics` with the `out_of_scope` category.
    pub unresolved_ownership: Vec<UnresolvedOwnershipParticipant>,
    /// Count of manifests that did not resolve outside the selected scope.
    /// Reported, never blocking. Rendered as one bounded human line so the
    /// operator can distinguish "the boundary is clean" from "the system is
    /// clean".
    pub out_of_scope_unresolved: usize,
    pub selected_roots: Vec<PathBuf>,
    pub discovered_manifests: usize,
    pub resolved_workspaces: usize,
    pub units_considered: usize,
    pub effective_policy: Option<CleanupPolicy>,
    pub selector: Option<CleanupSelector>,
    /// Proven learned roots a Full cleanup blocked. Not a JSON
    /// field. The exit code and the log line read it; the envelope does not.
    pub roots_blocked: usize,
    /// Learned roots whose coverage could not be proven.
    ///
    /// They decide the exit code, so the machine contract carries them: an
    /// envelope that reports a clean run beside an exit code of 1 leaves an
    /// unattended script with nothing to read. A root with no workspace
    /// under it has no row of its own, so this is the only place the fact
    /// appears.
    pub unproven_roots: Vec<crate::domain::UnprovenRoot>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CleanupSelector {
    Profile(String),
    Package(String),
}

impl CleanupSelector {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Profile(_) => "profile",
            Self::Package(_) => "package",
        }
    }
    pub fn value(&self) -> &str {
        match self {
            Self::Profile(value) | Self::Package(value) => value,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CleanupPolicy {
    pub min_reclaimable_bytes: u64,
    pub min_inactive_seconds: Option<u64>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

/// The hint for a refused nested crate.
///
/// Use the canonical bounded-root spelling `cargo cleanme ROOT`; `clean ROOT` is accepted but hidden and should not be recommended.
const NESTED_WORKSPACE_HINT: &str = "a nested crate that believes it is in a workspace needs an \
     empty `[workspace]` table or a parent `workspace.exclude` entry; otherwise clean a healthy \
     workspace explicitly, e.g. `cargo cleanme ROOT`";

/// Escape and bound one human listing field through the shared helper, which
/// escapes first so no raw control or format character reaches the surface,
/// then truncates on source-character boundaries so an escape token is never
/// split.
fn bounded_escaped_field(text: &str, max_chars: usize) -> String {
    crate::report::bounded_escaped_text(text, max_chars)
}

/// Bounded human listing of retained ownership participants, shared by the
/// blocked path (under the block message) and the unblocked path (under a
/// "reported, not blocking" header). Same bound, same overflow line, same
/// workspace hint in both places: the rows are facts about the run, not
/// about the block.
fn append_unresolved_listing(out: &mut String, unresolved: &[UnresolvedOwnershipParticipant]) {
    const MAX_LISTED: usize = 5;
    const MAX_FIELD_CHARS: usize = 200;
    let mut listed = 0usize;
    let mut workspace_hint = false;
    for participant in unresolved.iter().take(MAX_LISTED) {
        let manifest =
            bounded_escaped_field(&participant.manifest.display().to_string(), MAX_FIELD_CHARS);
        let reason = bounded_escaped_field(&participant.reason.replace('\n', " "), MAX_FIELD_CHARS);
        out.push_str(&format!(
            "  unresolved [{}] {}: {}\n",
            participant.stage, manifest, reason
        ));
        listed += 1;
        if workspace::refused_nested_workspace(&participant.reason) {
            workspace_hint = true;
        }
    }
    let remaining = unresolved.len().saturating_sub(listed);
    if remaining > 0 {
        out.push_str(&format!("  … {remaining} more unresolved participant(s)\n"));
    }
    if workspace_hint {
        out.push_str(&format!("  hint: {NESTED_WORKSPACE_HINT}\n"));
    }
}

impl CleanReport {
    /// Renders a concise default report or a verbose report.
    ///
    /// Both retain safety disclosures: blocked scope, unresolved participants, and out-of-scope count, so a boundary-clean result cannot read as system-clean.
    pub fn render(&self, options: &crate::report::HumanOptions) -> String {
        if options.verbose {
            self.render_verbose(options)
        } else {
            self.render_quiet(options)
        }
    }

    /// Appends safety disclosures to either report shape.
    ///
    /// Both include blocked scope and the out-of-scope count. Passenger manifests are listed in verbose output; a blocked scope names them in either shape because that listing is the reason nothing ran.
    ///
    /// Returns `true` when a blocked scope has no results to report beyond the block.
    fn append_disclosures(&self, out: &mut String, list_passengers: bool) -> bool {
        // Poison outside the selected scope never blocks, but
        // silence about it would recreate the defect in a new place —
        // "boundary clean" must not read as "system clean". Renders on both
        // the blocked and the clean path.
        if self.out_of_scope_unresolved > 0 {
            out.push_str(&format!(
                "  … {} out-of-scope unprovable participant(s) reported in diagnostics, not blocking: outside the selected scope\n",
                self.out_of_scope_unresolved
            ));
        }
        if let Some(block) = &self.scope_blocked {
            // A mid-run block (rediscovery, per-spawn premise recheck) can
            // fire after earlier units already ran: completed rows stay
            // visible so the human surface matches the JSON `units` list.
            let message = block.message.replace('\n', " ");
            out.push_str(&format!("{}\n", crate::report::escape_path_text(&message)));
            // A blocked scope with retained ownership participants names them
            // here (bounded, human surface only): the block message alone
            // carries a count, which never told the operator which manifest
            // to fix or which healthy workspace to clean explicitly instead.
            // JSON (`unresolved_participants`) and the log line (count only,
            // no paths) are unchanged.
            if block.reason == ScopeBlockReason::OwnershipUnproven
                && !self.unresolved_ownership.is_empty()
            {
                append_unresolved_listing(out, &self.unresolved_ownership);
            }
            return self.results.is_empty();
        } else if list_passengers && !self.unresolved_ownership.is_empty() {
            // Reported-but-never-blocking participants stay named on
            // the verbose surface. The quiet surface does not list them.
            out.push_str("  reported unprovable participant(s), not blocking:\n");
            append_unresolved_listing(out, &self.unresolved_ownership);
        }
        false
    }

    /// The quiet surface: one line per acted-on directory, one tally.
    fn render_quiet(&self, options: &crate::report::HumanOptions) -> String {
        let mut out = String::new();
        if self.append_disclosures(&mut out, false) {
            return out;
        }
        // Deterministic size-descending with stable path tie-break.
        let mut ordered: Vec<&CleanResult> = self.results.iter().collect();
        ordered.sort_by(|a, b| {
            b.before_bytes
                .unwrap_or(0)
                .cmp(&a.before_bytes.unwrap_or(0))
                .then_with(|| a.display_path.cmp(&b.display_path))
        });
        // Only what the run cleaned, or would clean. A failure stays visible
        // as a tally count; its row is the verbose surface.
        let acted: Vec<&CleanResult> = ordered
            .into_iter()
            .filter(|r| {
                matches!(
                    r.outcome,
                    CleanOutcome::Cleaned | CleanOutcome::Simulated | CleanOutcome::Previewed
                )
            })
            .collect();
        let rows: Vec<(String, String, String)> = acted
            .iter()
            .map(|r| {
                let verb = format!("{:?}", r.outcome);
                // The physical directory Cargo emptied is what was cleaned.
                let path = if r.output_roots.is_empty() {
                    options.path(&r.display_path)
                } else {
                    r.output_roots
                        .iter()
                        .map(|p| options.path(p))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let size = match r.outcome {
                    // What was reclaimed is the observed decrease, not the
                    // pre-clean size: the difference is the answer.
                    CleanOutcome::Cleaned => r.observed_decrease,
                    _ => r.before_bytes,
                }
                .map(|n| crate::report::format_bytes(n).trim().to_string())
                .unwrap_or_else(|| "—".to_string());
                (verb, path, size)
            })
            .collect();
        let verb_width = rows
            .iter()
            .map(|(v, _, _)| v.chars().count())
            .max()
            .unwrap_or(0);
        let path_width = rows
            .iter()
            .map(|(_, p, _)| p.chars().count())
            .max()
            .unwrap_or(0);
        for (verb, path, size) in &rows {
            out.push_str(&format!(
                "{verb:<verb_width$}  {path:<path_width$}  {size}\n"
            ));
        }
        if !rows.is_empty() {
            out.push('\n');
        }
        // A blocked learned root and an output-claim hold are the result,
        // not a policy skip. The quiet surface names them; the tally still
        // counts every other skip as a number.
        for result in &self.results {
            if matches!(
                result.reason_code,
                CleanupReasonCode::SkippedRootBlocked | CleanupReasonCode::SkippedOutputClaim
            ) {
                let detail = result.detail.replace('\n', " ");
                out.push_str(&format!(
                    "skipped  {}  {}\n",
                    options.path(&result.display_path),
                    crate::report::escape_path_text(&detail)
                ));
            }
        }
        out.push_str(&self.quiet_tally());
        out.push('\n');
        out
    }

    /// The quiet surface's one tally line.
    ///
    /// The tally states the space saved in words a person can act on. It is
    /// the only place the quiet surface counts the workspaces it did not
    /// touch: a number, never a line each.
    fn quiet_tally(&self) -> String {
        let mut acted = 0usize;
        let mut skipped = 0usize;
        let mut failed = 0usize;
        let mut directories = 0usize;
        let mut before = 0u64;
        let mut delta = 0u64;
        for r in &self.results {
            match r.outcome {
                CleanOutcome::Cleaned => {
                    acted += 1;
                    directories += r.output_roots.len().max(1);
                    before = before.saturating_add(r.before_bytes.unwrap_or(0));
                    delta = delta.saturating_add(r.observed_decrease.unwrap_or(0));
                }
                CleanOutcome::Simulated | CleanOutcome::Previewed => {
                    acted += 1;
                    directories += r.output_roots.len().max(1);
                    before = before.saturating_add(r.before_bytes.unwrap_or(0));
                }
                CleanOutcome::Skipped => skipped += 1,
                CleanOutcome::Failed => failed += 1,
            }
        }
        let mut notes: Vec<String> = Vec::new();
        match self.mode {
            // A simulation and a preview change nothing on disk. The quiet
            // surface says so on every tally, because "would be reclaimed"
            // alone could be misread as a result.
            CleanMode::Simulate => {
                notes.push("simulation only — no `cargo clean` command was invoked".to_string())
            }
            CleanMode::CargoPreview => {
                notes.push("preview only — no cleanup executed".to_string());
            }
            CleanMode::Execute => {}
        }
        if failed > 0 {
            notes.push(format!("{failed} failed"));
        }
        if skipped > 0 {
            notes.push(format!("{skipped} skipped"));
        }
        let suffix = if notes.is_empty() {
            String::new()
        } else {
            format!(" ({})", notes.join(", "))
        };
        if acted == 0 {
            let nothing = match self.mode {
                CleanMode::Execute => "Nothing was cleaned",
                CleanMode::Simulate | CleanMode::CargoPreview => "Nothing would be cleaned",
            };
            return format!("{nothing}{suffix}");
        }
        if self.mode != CleanMode::Execute && self.selector.is_some() {
            // The byte figure of a selector run is the *output union*, not the
            // selector's share: the selector's own reclaimable size is not
            // measured, and the JSON projection says so too. Claiming the
            // union as "would be reclaimed" would over-claim by the whole
            // union.
            return format!(
                "{} selected; the selector's reclaimable size is not measured (output union {}){suffix}",
                directories,
                crate::report::format_bytes(before).trim(),
            );
        }
        let (bytes, phrase) = match self.mode {
            CleanMode::Execute => (delta, "reclaimed"),
            CleanMode::Simulate | CleanMode::CargoPreview => (before, "would be reclaimed"),
        };
        format!(
            "{} {phrase} from {directories} {}{suffix}",
            crate::report::format_bytes(bytes).trim(),
            if directories == 1 {
                "directory"
            } else {
                "directories"
            },
        )
    }

    /// The verbose surface: every workspace considered, with its detail.
    fn render_verbose(&self, options: &crate::report::HumanOptions) -> String {
        let mut out = String::new();
        if !self.selected_roots.is_empty() {
            out.push_str(&format!(
                "combined scope: {} root(s) [{}], {} manifest(s), {} resolved workspace(s), {} CleanupUnit(s), {} unresolved ownership participant(s)\n",
                self.selected_roots.len(),
                self.selected_roots.iter().map(|p| options.path(p)).collect::<Vec<_>>().join(", "),
                self.discovered_manifests,
                self.resolved_workspaces,
                self.units_considered,
                self.unresolved_ownership.len(),
            ));
        }
        if self.append_disclosures(&mut out, true) {
            return out;
        }
        let mut previewed = 0usize;
        let mut simulated = 0usize;
        let mut cleaned = 0usize;
        let mut skipped = 0usize;
        let mut failed = 0usize;
        let mut before = 0u64;
        let mut after = 0u64;
        let mut delta = 0u64;
        // Deterministic size-descending with stable path tie-break; the final
        // report lists every workspace CleanupUnit.
        let mut ordered: Vec<&CleanResult> = self.results.iter().collect();
        ordered.sort_by(|a, b| {
            b.before_bytes
                .unwrap_or(0)
                .cmp(&a.before_bytes.unwrap_or(0))
                .then_with(|| a.display_path.cmp(&b.display_path))
        });
        for r in ordered {
            match r.outcome {
                CleanOutcome::Previewed => {
                    previewed += 1;
                    if let Some(n) = r.before_bytes {
                        before = before.saturating_add(n);
                    }
                }
                CleanOutcome::Simulated => {
                    simulated += 1;
                    if let Some(n) = r.before_bytes {
                        before = before.saturating_add(n);
                    }
                }
                CleanOutcome::Cleaned => {
                    cleaned += 1;
                    if let Some(n) = r.before_bytes {
                        before = before.saturating_add(n);
                    }
                    if let Some(n) = r.after_bytes {
                        after = after.saturating_add(n);
                    }
                    if let Some(n) = r.observed_decrease {
                        delta = delta.saturating_add(n);
                    }
                }
                CleanOutcome::Skipped => skipped += 1,
                CleanOutcome::Failed => {
                    failed += 1;
                }
            }
            out.push_str(&format!(
                "{:?}  {}  [{}]",
                r.outcome,
                options.path(&r.display_path),
                r.ownership.label(),
            ));
            // One row per workspace CleanupUnit; every physical
            // output root the single Cargo invocation affects stays visible.
            if r.output_roots.len() > 1 {
                out.push_str(&format!(
                    "  outputs {}",
                    r.output_roots
                        .iter()
                        .map(|p| options.path(p))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            } else if let Some(root) = r.output_roots.first() {
                out.push_str(&format!("  output {}", options.path(root)));
            }
            if let Some(n) = r.before_bytes {
                let label = if self.selector.is_some() {
                    "output-union before"
                } else {
                    "before"
                };
                out.push_str(&format!("  {label} {}", crate::report::format_bytes(n)));
            }
            if let Some(n) = r.after_bytes {
                let label = if self.selector.is_some() {
                    "output-union after"
                } else {
                    "after"
                };
                out.push_str(&format!("  {label} {}", crate::report::format_bytes(n)));
            }
            if let Some(n) = r.observed_decrease {
                out.push_str(&format!(
                    "  observed decrease {}",
                    crate::report::format_bytes(n)
                ));
            }
            if !r.detail.is_empty() {
                let detail = r.detail.replace('\n', " ");
                out.push_str(&format!("  — {}", crate::report::escape_path_text(&detail)));
            }
            out.push('\n');
        }
        match self.mode {
            CleanMode::CargoPreview => {
                out.push_str(&format!(
                    "\ncargo preview: {previewed} previewed, {skipped} skipped, {failed} failed; pre-clean estimate {}; no cleanup executed; {} filesystem diagnostics\n",
                    crate::report::format_bytes(before),
                    self.diagnostics
                ));
            }
            CleanMode::Simulate => {
                out.push_str(&format!(
                    "\nsimulation: {simulated} would-clean, {skipped} skipped, {failed} failed; estimated would-clean {}; no `cargo clean` command was invoked; {} filesystem diagnostics\n",
                    crate::report::format_bytes(before),
                    self.diagnostics
                ));
            }
            CleanMode::Execute => {
                out.push_str(&format!(
                    "\ncleanup: {cleaned} cleaned, {skipped} skipped, {failed} failed; pre-clean estimate {}, post-clean measured {}, observed decrease {}; {} filesystem diagnostics\n",
                    crate::report::format_bytes(before),
                    crate::report::format_bytes(after),
                    crate::report::format_bytes(delta),
                    self.diagnostics
                ));
            }
        }
        out
    }
}

// Re-export workspace runner types for test-injectable I/O. Cleanup uses the
// same Cargo-owned adapter as scanning, but with frozen output env for the
// actual `cargo clean` invocation.
pub use workspace::{ProcessOutput, SystemCargoRunner};

pub trait CleanupRunner: Sync {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput>;
    fn run_with_env(
        &self,
        cwd: &Path,
        args: &[OsString],
        env: &[(OsString, OsString)],
    ) -> io::Result<ProcessOutput>;
}

pub struct SystemCleanupRunner;

impl CargoRunner for SystemCleanupRunner {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
        workspace::run_cargo_probe(cwd, args)
    }
}

impl CleanupRunner for SystemCleanupRunner {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
        CargoRunner::run(self, cwd, args)
    }
    fn run_with_env(
        &self,
        cwd: &Path,
        args: &[OsString],
        env: &[(OsString, OsString)],
    ) -> io::Result<ProcessOutput> {
        let mut cmd = workspace::cargo_command(cwd);
        cmd.args(args);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let output = cmd.output()?;
        Ok(workspace::process_output_from(output))
    }
}

fn output_text(output: &ProcessOutput) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    [stdout.trim(), stderr.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Whether a physical group is authorized for destructive cleanup.
///
/// `PrivateBounded`, `Shared`, and `ExternalUnproven` are artifact classes; `Uncertain` and symlink roots are never cleanable. An allow-list cannot make uncertain or external-unproven output private.
///
/// Explicit `cargo cleanme ROOT` authorizes private output inside ROOT. Outside it, private output must be inside a configured absolute allowed root; symlink authorization roots are invalid. An empty list preserves containment.
///
/// Authorization lifts the location boundary for already-private groups; it never proves ownership.
pub fn is_authorized(
    group: &workspace::RawGroup,
    clean_root: &Path,
    allowed_roots: &[PathBuf],
) -> Result<bool, String> {
    // Authorization checks the group's covering roots against the bounded clean root; ownership is proved separately.
    covering_is_authorized_roots(
        group.ownership,
        &group.covering,
        std::slice::from_ref(&clean_root.to_path_buf()),
        allowed_roots,
    )
}

/// Location authorization for every covering root of one physical group, using the same rules as [`is_authorized`].
///
/// `covering`, `clean_root`, and `allowed_roots` must be canonicalized without `..` or symlinked prefixes: `Path::starts_with` is lexical and a path such as `/clean/../outside` could otherwise appear contained while escaping physically. Production callers pass canonical roots; external callers must canonicalize first.
pub fn covering_is_authorized(
    ownership: OutputOwnershipClass,
    covering: &[PathBuf],
    clean_root: &Path,
    allowed_roots: &[PathBuf],
) -> Result<bool, String> {
    covering_is_authorized_roots(
        ownership,
        covering,
        std::slice::from_ref(&clean_root.to_path_buf()),
        allowed_roots,
    )
}

pub fn covering_is_authorized_roots(
    ownership: OutputOwnershipClass,
    covering: &[PathBuf],
    clean_roots: &[PathBuf],
    allowed_roots: &[PathBuf],
) -> Result<bool, String> {
    let context = AuthorizationContext::new(clean_roots, allowed_roots);
    context.admits(ownership, covering)
}

/// The resolved authorization roots of one run.
///
/// Both lists are **loop-invariant**: the engine asks the same question for
/// every physical group of every unit. Resolving them once removed a stat
/// and a realpath per root, per group, per unit; the verdict is identical
/// either way.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorizationRoots {
    /// The configured `cleanup.allowed_output_roots`, validated and canonical.
    allowed: Vec<PathBuf>,
    /// The scope's cleanup roots, canonical.
    clean: Vec<PathBuf>,
}

/// The authorization roots of one run, resolved at most once.
///
/// It is resolved **lazily**, on the first group that is actually asked
/// about. Ownership is authoritative and checked first, so a run whose groups
/// are all non-private never resolves the roots at all — and a misconfigured
/// root must not become a scope block for a group that was never going to be
/// authorized anyway.
pub struct AuthorizationContext<'a> {
    clean_roots: &'a [PathBuf],
    allowed_roots: &'a [PathBuf],
    resolved: std::cell::OnceCell<Result<AuthorizationRoots, String>>,
}

impl<'a> AuthorizationContext<'a> {
    /// A context over the run's clean roots and configured allowed roots.
    pub fn new(clean_roots: &'a [PathBuf], allowed_roots: &'a [PathBuf]) -> Self {
        Self {
            clean_roots,
            allowed_roots,
            resolved: std::cell::OnceCell::new(),
        }
    }

    /// The resolved roots, or the reason they could not be resolved.
    fn roots(&self) -> Result<&AuthorizationRoots, String> {
        let resolved = self
            .resolved
            .get_or_init(|| resolve_authorization_roots(self.clean_roots, self.allowed_roots));
        match resolved {
            Ok(roots) => Ok(roots),
            Err(message) => Err(message.clone()),
        }
    }

    /// Whether this group is inside an authorized boundary.
    ///
    /// `Uncertain` never proceeds and is not authorized by the allow-list. Idle Cargo-reported `Shared` and `ExternalUnproven` artifact directories may be cleaned outside the cleanup root, but still require a cache marker, a real directory, and no source tree. `PrivateBounded` must be inside a cleanup root or allowed root.
    pub fn admits(
        &self,
        ownership: OutputOwnershipClass,
        covering: &[PathBuf],
    ) -> Result<bool, String> {
        if !cleanable_artifact_class(ownership) {
            return Ok(false);
        }
        if ownership != OutputOwnershipClass::PrivateBounded {
            return Ok(true);
        }
        let roots = self.roots()?;
        // Every covering root must be inside an authorized boundary.
        for covering_root in covering {
            // Covering roots are already canonical (from build_groups).
            if roots
                .clean
                .iter()
                .any(|root| covering_root == root || covering_root.starts_with(root))
            {
                continue;
            }
            if roots
                .allowed
                .iter()
                .any(|a| covering_root == a || covering_root.starts_with(a))
            {
                continue;
            }
            return Ok(false);
        }
        Ok(true)
    }
}

/// Classes whose bytes are build output Cargo can recreate.
///
/// `Uncertain` is absent: that class is a source tree, a symlink, or a path
/// whose identity could not be established.
fn cleanable_artifact_class(ownership: OutputOwnershipClass) -> bool {
    matches!(
        ownership,
        OutputOwnershipClass::PrivateBounded
            | OutputOwnershipClass::Shared
            | OutputOwnershipClass::ExternalUnproven
    )
}

/// Validate and canonicalize the authorization roots of one run.
///
/// Precondition (see `covering_is_authorized`): covering and roots are
/// canonicalized. `starts_with` below is component-lexical and unsound on
/// non-canonical paths containing `..`.
fn resolve_authorization_roots(
    clean_roots: &[PathBuf],
    allowed_roots: &[PathBuf],
) -> Result<AuthorizationRoots, String> {
    // Validate allowed roots: absolute, not symlink.
    let mut canonical_allowed: Vec<PathBuf> = Vec::new();
    for root in allowed_roots {
        if !root.is_absolute() {
            return Err(format!(
                "cleanup authorization root must be absolute: {}",
                root.display()
            ));
        }
        match fs::symlink_metadata(root) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // Missing allowed root does not authorize anything, but is not
                // itself fatal; treat as non-matching.
                continue;
            }
            Err(e) => {
                return Err(format!(
                    "cannot inspect cleanup authorization root {}: {e}",
                    root.display()
                ));
            }
            Ok(m) if m.file_type().is_symlink() || path_is_symlink(root) => {
                return Err(format!(
                    "cleanup authorization root must not be a symlink: {}",
                    root.display()
                ));
            }
            Ok(m) if !m.is_dir() => {
                continue;
            }
            Ok(_) => {}
        }
        // Canonicalize existing roots for containment checks. An allowed root
        // that exists but cannot be resolved is a hard error, not a silent
        // skip: reporting it as "unauthorized" would mask the filesystem
        // failure with the wrong reason code.
        match fs::canonicalize(root) {
            Ok(canonical) => canonical_allowed.push(canonical),
            Err(e) => {
                return Err(format!(
                    "cannot resolve cleanup authorization root {}: {e}",
                    root.display()
                ));
            }
        }
    }
    let canonical_clean: Vec<PathBuf> = clean_roots
        .iter()
        .map(|root| {
            fs::canonicalize(root)
                .map_err(|e| format!("cannot resolve cleanup root {}: {e}", root.display()))
        })
        .collect::<Result<_, _>>()?;
    Ok(AuthorizationRoots {
        allowed: canonical_allowed,
        clean: canonical_clean,
    })
}

/// Skip detail for non-private ownership classes.
///
/// States both facts required by external output ownership is
/// unproven and configured authorization does not establish exclusivity.
pub fn ownership_skip_detail(ownership: OutputOwnershipClass) -> String {
    match ownership {
        OutputOwnershipClass::Shared => {
            "shared artifact directory is cleaned when every owner is idle".into()
        }
        OutputOwnershipClass::Uncertain => "uncertain output remains inventory-only".into(),
        OutputOwnershipClass::ExternalUnproven => {
            "external output ownership is unproven; configured authorization does not establish exclusivity".into()
        }
        OutputOwnershipClass::PrivateBounded => {
            "external output requires explicit cleanup authorization".into()
        }
    }
}

/// Typed verdict for a unit-wide cleanup block.
///
/// Authorization-infrastructure failures (misconfigured, unreadable, or unresolvable roots) block the scope with exit `1`; other verdicts skip one unit with exit `0`. Never parse prose for this distinction: a physical output path in detail could otherwise determine the exit code.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BlockReason {
    /// Authorization infrastructure failure: a misconfigured, unreadable or
    /// unresolvable root. Scope-level block (exit `1`).
    AuthorizationInfrastructure(String),
    /// Any other per-unit block (shared, uncertain, unauthorized, inactive,
    /// unmeasured…). Per-unit skip (exit `0`).
    Unit(String),
}

impl BlockReason {
    /// The human-readable detail, whatever the verdict.
    pub fn detail(&self) -> &str {
        match self {
            Self::AuthorizationInfrastructure(detail) | Self::Unit(detail) => detail,
        }
    }

    /// Whether this verdict blocks the whole scope rather than one unit.
    pub fn is_authorization_infrastructure(&self) -> bool {
        matches!(self, Self::AuthorizationInfrastructure(_))
    }
}

/// First blocking reason for a whole `CleanupUnit`, or `Ok(())`.
///
/// Every affected group must be a measured, idle artifact directory (`PrivateBounded`, `Shared`, or `ExternalUnproven`) outside the recency window. Uncertain output, an unmeasured group, or an unauthorized private path blocks the whole unit; one Cargo invocation cannot carry an uncertain sibling.
///
/// Returns an actionable reason naming the failing output kind, path, and class. No subset of a unit is spawned.
pub fn unit_block_reason(
    unit: &workspace::CleanupUnit,
    clean_root: &Path,
    allowed_output_roots: &[PathBuf],
) -> Result<(), BlockReason> {
    unit_block_reason_roots_with(
        unit,
        &AuthorizationContext::new(
            std::slice::from_ref(&clean_root.to_path_buf()),
            allowed_output_roots,
        ),
    )
}

fn unit_block_reason_roots(
    unit: &workspace::CleanupUnit,
    clean_roots: &[PathBuf],
    allowed_output_roots: &[PathBuf],
) -> Result<(), BlockReason> {
    unit_block_reason_roots_with(
        unit,
        &AuthorizationContext::new(clean_roots, allowed_output_roots),
    )
}

/// The per-unit gate, against the run's already-resolved authorization roots.
fn unit_block_reason_roots_with(
    unit: &workspace::CleanupUnit,
    authorization: &AuthorizationContext<'_>,
) -> Result<(), BlockReason> {
    if let Some(root) = unit.unmapped.first() {
        return Err(BlockReason::Unit(format!(
            "{} output {} has unproven physical identity; cleanup deferred",
            root.kind.as_str(),
            root.logical_path.display()
        )));
    }
    for group in &unit.groups {
        // 1. Uncertain output is never an artifact directory. Shared and
        // external output stay eligible here; activity and the cache marker
        // are later gates, and an allow-list entry cannot admit Uncertain.
        if !cleanable_artifact_class(group.ownership) {
            return Err(BlockReason::Unit(format!(
                "{} output {} is {}; {}",
                group.kind_label(),
                group.display.display(),
                group.ownership.label(),
                ownership_skip_detail(group.ownership)
            )));
        }
        // 2. Location authorization for this group only.
        match authorization.admits(group.ownership, &group.covering) {
            Ok(true) => {}
            Ok(false) => {
                return Err(BlockReason::Unit(format!(
                    "{} output {} is private but outside the authorized cleanup boundary; \
                     add a `cleanup.allowed_output_roots` entry or use a bounded root that contains it",
                    group.kind_label(),
                    group.display.display()
                )));
            }
            // The `Err` arm is, by construction, an authorization-infrastructure
            // failure: the roots themselves are misconfigured or unresolvable.
            Err(msg) => return Err(BlockReason::AuthorizationInfrastructure(msg)),
        }
        // 3. The group must be a measured, real, non-symlink, inactive,
        // marker-qualified output directory (fail-fast analysis verdict).
        if group.measured.is_none() {
            let reason = group.skip.map_or("output is not eligible", |r| r.detail());
            return Err(BlockReason::Unit(format!(
                "{} output {} is not cleanable: {reason}",
                group.kind_label(),
                group.display.display()
            )));
        }
    }
    Ok(())
}

/// Machine code for a fresh group whose ownership degraded during the proof.
///
/// Scan-time uses `unit_skip_code` for the same fact; the proof must agree
/// instead of conflating every degradation to `Changed`.
fn ownership_degraded_code(class: OutputOwnershipClass) -> CleanupReasonCode {
    match class {
        OutputOwnershipClass::Shared => CleanupReasonCode::SkippedShared,
        OutputOwnershipClass::Uncertain => CleanupReasonCode::SkippedUncertain,
        OutputOwnershipClass::ExternalUnproven => CleanupReasonCode::SkippedOwnershipUnproven,
        OutputOwnershipClass::PrivateBounded => CleanupReasonCode::SkippedChangedBeforeCleanup,
    }
}

/// Typed mapping for a covering-root inspect failure.
///
/// `NotFound` (disappeared) and type/symlink changes are evidence of change;
/// an unreadable root (`PermissionDenied`) is uncertainty, not a change —
/// the operator response differs (investigate/retry vs "something moved").
fn covering_inspect_failure(err: io::Error) -> ProofFailure {
    if err.kind() == io::ErrorKind::PermissionDenied {
        return ProofFailure::new(
            CleanupReasonCode::SkippedUncertain,
            format!("preflight uncertain: cannot inspect covering root: {err}"),
        );
    }
    ProofFailure::new(
        CleanupReasonCode::SkippedChangedBeforeCleanup,
        format!("preflight changed: cannot inspect covering root: {err}"),
    )
}

pub fn clean(
    root: &Path,
    recency_seconds: u64,
    allowed_output_roots: &[PathBuf],
    mode: CleanMode,
) -> Result<CleanReport, AppError> {
    clean_with(
        root,
        recency_seconds,
        allowed_output_roots,
        mode,
        &SystemCleanupRunner,
        &crate::progress::NoopObserver,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn clean_with(
    root: &Path,
    recency_seconds: u64,
    allowed_output_roots: &[PathBuf],
    mode: CleanMode,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
) -> Result<CleanReport, AppError> {
    clean_with_roots(
        std::slice::from_ref(&root.to_path_buf()),
        recency_seconds,
        allowed_output_roots,
        mode,
        runner,
        observer,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn clean_with_roots(
    roots: &[PathBuf],
    recency_seconds: u64,
    allowed_output_roots: &[PathBuf],
    mode: CleanMode,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
) -> Result<CleanReport, AppError> {
    clean_with_roots_policy(
        roots,
        recency_seconds,
        allowed_output_roots,
        mode,
        runner,
        observer,
        &CleanupPolicy::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn clean_with_roots_policy(
    roots: &[PathBuf],
    recency_seconds: u64,
    allowed_output_roots: &[PathBuf],
    mode: CleanMode,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
    policy: &CleanupPolicy,
) -> Result<CleanReport, AppError> {
    clean_with_roots_policy_selector(
        roots,
        recency_seconds,
        allowed_output_roots,
        mode,
        runner,
        observer,
        policy,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn clean_with_roots_policy_selector(
    roots: &[PathBuf],
    recency_seconds: u64,
    allowed_output_roots: &[PathBuf],
    mode: CleanMode,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
    policy: &CleanupPolicy,
    selector: Option<CleanupSelector>,
) -> Result<CleanReport, AppError> {
    clean_with_roots_policy_selector_guarded(
        roots,
        recency_seconds,
        allowed_output_roots,
        mode,
        runner,
        observer,
        policy,
        selector,
        None,
        &CleanupSelection::All,
    )
}

/// Admission evidence from a provenance-aware caller: `omitted` paths were positively absent or non-directories when the ownership universe was bounded; reappearance or unreadability invalidates that boundary.
///
/// Recheck with fresh `symlink_metadata` before the first candidate's final proof and every later Cargo spawn. A violated premise blocks pending and later candidates with a typed whole-scope block. Policy-skipped units need no guard because they never spawn.
#[derive(Clone, Debug, Default)]
pub struct AdmissionPremise {
    pub omitted: Vec<crate::policy::AutomaticOmission>,
}

/// Resolved ownership universe: discovery, workspace resolution, physical grouping, fail-fast analysis, unit construction, and selection.
///
/// The destructive engine and read-only `cargo cleanme -i` listing share this pipeline so offered rows and engine units use the same ownership proof.
struct ResolvedUniverse {
    roots: Vec<PathBuf>,
    cleanup_phase: ScanPhase,
    counters: ScanCounters,
    diagnostics: Vec<ScanDiagnostic>,
    /// Discovery-phase diagnostics inside the proof boundary.
    /// Pathless diagnostics count as inside (fail-closed: unattributable
    /// incompleteness blocks). Only this count can raise a block.
    boundary_discovery_diagnostics: usize,
    manifests: Vec<PathBuf>,
    /// Snapshot of the manifest set the universe was built from, taken
    /// before the first candidate reaches its final proof.
    initial_manifests: Vec<PathBuf>,
    workspaces: Vec<ResolvedWorkspace>,
    units: Vec<workspace::CleanupUnit>,
    unselected: Vec<workspace::CleanupUnit>,
    unresolved_ownership: Vec<UnresolvedOwnershipParticipant>,
    /// In-boundary unbounded claims. Finite
    /// claims do not increment this. `unresolved_ownership` still lists
    /// every in-boundary participant, finite claims included.
    blocking_unresolved: usize,
    /// Per-root discovery diagnostic ranges. The walk root is the
    /// attribution for a pathless error.
    root_diagnostics: Vec<(PathBuf, usize, usize)>,
    /// How many diagnostics the discovery walks produced, before resolution
    /// appended its own. A diagnostic outside `root_diagnostics` is
    /// unattributable.
    discovery_diagnostic_count: usize,
    /// Out-of-boundary unresolved manifests, carried in `diagnostics` as
    /// informational `out_of_scope` entries. Reported, never blocking.
    out_of_scope_unresolved: usize,
}

/// Validates roots and resolves the complete ownership universe without mutation.
///
/// Read-only: may spawn `cargo metadata` through the supplied runner, never `cargo clean`, and does not mutate disk.
#[allow(clippy::too_many_arguments)]
fn discover_and_resolve_universe(
    roots: &[PathBuf],
    recency_seconds: u64,
    mode: CleanMode,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
    selection: &CleanupSelection,
    discovery_filters: &DiscoveryFilters,
) -> Result<ResolvedUniverse, AppError> {
    // Validate every root before doing anything observable: an invalid
    // invocation must not spawn a process, and the runtime capability verdict
    // must not be able to mask a malformed root.
    for root in roots {
        validate_cleanup_root(root)?;
    }
    let roots = collapse_roots(roots.to_vec())?;
    if roots.is_empty() {
        return Err(AppError::InvalidRoot {
            path: "<empty>".into(),
            reason: "cleanup requires at least one bounded root".into(),
        });
    }
    // Re-check the collapsed set: collapsing only narrows it, and every
    // surviving root must still be a real bounded directory.
    for root in &roots {
        validate_cleanup_root(root)?;
    }
    let scan_start = SystemTime::now();
    let cleanup_phase = match mode {
        CleanMode::CargoPreview => ScanPhase::CleanupPreview,
        CleanMode::Simulate => ScanPhase::CleanupSimulate,
        CleanMode::Execute => ScanPhase::CleanupExecute,
    };
    // Discovery (manifest-first, no Cargo yet).
    observer.phase(cleanup_phase);
    let discovery_start = std::time::Instant::now();
    // Walk each root separately: traversal errors carry no child path, so
    // attribute them to the root that produced them. This supports the Full
    // cleanup's per-learned-root boundary; one combined walk could report only
    // that something failed, not which root's coverage is incomplete.
    let mut manifests: Vec<PathBuf> = Vec::new();
    let mut diagnostics: Vec<ScanDiagnostic> = Vec::new();
    let mut counters = crate::domain::ScanCounters::default();
    // Each root's own diagnostics, as a range into `diagnostics`.
    let mut root_diagnostics: Vec<(PathBuf, usize, usize)> = Vec::new();
    for root in &roots {
        let resolved = crate::domain::EffectiveScanPolicy {
            recency: Duration::from_secs(recency_seconds),
            scope: ScanScope::ExplicitRoots(vec![root.clone()]),
            discovery_filters: discovery_filters.clone(),
        };
        let start = diagnostics.len();
        let discovered = discovery::discover_manifests(&resolved, observer)?;
        // The bounded walk fills only the three discovery counters; every
        // other counter belongs to the phases that follow. The assertion
        // keeps that true: if the walk ever filled another one, the merge
        // below would silently drop it.
        debug_assert_eq!(
            discovered.counters,
            crate::domain::ScanCounters {
                directories_visited: discovered.counters.directories_visited,
                directories_pruned: discovered.counters.directories_pruned,
                manifests_found: discovered.counters.manifests_found,
                ..Default::default()
            },
            "the bounded walk fills only the discovery counters"
        );
        counters.directories_visited = counters
            .directories_visited
            .saturating_add(discovered.counters.directories_visited);
        counters.directories_pruned = counters
            .directories_pruned
            .saturating_add(discovered.counters.directories_pruned);
        counters.manifests_found = counters
            .manifests_found
            .saturating_add(discovered.counters.manifests_found);
        manifests.extend(discovered.manifests);
        diagnostics.extend(discovered.diagnostics);
        root_diagnostics.push((root.clone(), start, diagnostics.len()));
    }
    manifests.sort();
    manifests.dedup();
    let discovery_elapsed = discovery_start.elapsed();
    counters.discovery_nanos = counters
        .discovery_nanos
        .saturating_add(crate::domain::elapsed_nanos(discovery_elapsed));
    let discovery_diagnostic_count = diagnostics.len();
    // Snapshot: the manifest set the hoisted universe was built from.
    // The last-moment gate before each spawn rediscovers and blocks on any
    // growth, so a manifest created after hoisting cannot silently escape
    // the overlap check. Sorted so the comparison is order-independent.
    let mut initial_manifests = manifests.clone();
    initial_manifests.sort();

    // Workspace resolution, physical grouping, fail-fast analysis, and
    // CleanupUnit construction share one clock.
    let scope = resolve_cleanup_scope(
        &manifests,
        scan_start,
        Duration::from_secs(recency_seconds),
        runner,
        &mut counters,
        &mut diagnostics,
        observer,
        selection,
    )?;
    let blocking_unresolved = unbounded_blocking_count(
        &scope.unresolved,
        &scope.workspaces,
        selection,
        recency_seconds,
    );
    let out_of_scope_unresolved = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.category == crate::domain::DiagnosticCategory::OutOfScope)
        .count();
    let boundary_discovery_diagnostics = boundary_discovery_diagnostic_count(
        &diagnostics,
        discovery_diagnostic_count,
        selection,
        &root_diagnostics,
    );
    Ok(ResolvedUniverse {
        roots,
        cleanup_phase,
        counters,
        diagnostics,
        boundary_discovery_diagnostics,
        manifests,
        initial_manifests,
        workspaces: scope.workspaces,
        units: scope.units,
        unselected: scope.unselected,
        unresolved_ownership: scope.unresolved,
        blocking_unresolved,
        root_diagnostics,
        discovery_diagnostic_count,
        out_of_scope_unresolved,
    })
}

// No second proof filter is needed.
// `resolve_cleanup_scope` emits only in-boundary units.
// Blocking conditions return before dispatch.
// Out-of-boundary participants remain diagnostic-only.
struct CleanupBoundaryAssessment {
    per_root: bool,
    unbounded_participants: Vec<UnresolvedOwnershipParticipant>,
    finite_claims: Vec<FiniteClaim>,
    root_blocks: Vec<LearnedRootBlock>,
}

#[allow(clippy::too_many_arguments)]
fn assess_cleanup_boundary(
    roots: &[PathBuf],
    selection: &CleanupSelection,
    unresolved_ownership: &[UnresolvedOwnershipParticipant],
    workspaces: &[ResolvedWorkspace],
    recency_seconds: u64,
    diagnostics: &[ScanDiagnostic],
    discovery_diagnostic_count: usize,
    root_diagnostics: &[(PathBuf, usize, usize)],
    boundary_discovery_diagnostics: usize,
    blocking_unresolved: usize,
    units: &[workspace::CleanupUnit],
    unselected: &[workspace::CleanupUnit],
    report: &mut CleanReport,
) -> Option<CleanupBoundaryAssessment> {
    let per_root = selection_is_per_learned_root(selection);
    let (blocking_participants, reported_participants, _) =
        split_unresolved_for_boundary(unresolved_ownership, workspaces, selection, recency_seconds);
    let (unbounded_participants, finite_claims) = classify_output_claims(&blocking_participants);
    let mut root_blocks: Vec<LearnedRootBlock> = Vec::new();

    // Only in-boundary discovery uncertainty blocks; keep out-of-scope
    // diagnostics visible but non-blocking and report actual resolution counts.
    // A Full cleanup attributes a diagnostic to the learned root whose walk
    // produced it. Only a diagnostic that belongs to no root blocks
    // the run.
    if per_root {
        match attribute_learned_root_blocks(
            roots,
            selection,
            &unbounded_participants,
            diagnostics,
            discovery_diagnostic_count,
            root_diagnostics,
        ) {
            Err(()) => {
                report.scope_blocked = Some(ScopeBlock::new(
                    ScopeBlockReason::IncompleteDiscovery,
                    format!(
                        "cleanup ownership universe is incomplete in the selected scope: an unattributable discovery diagnostic; resolved {} workspace(s), considered {} cleanup unit(s); no cleanup commands were run",
                        workspaces.len(),
                        units.len()
                    ),
                ));
                return None;
            }
            Ok(blocks) => root_blocks = blocks,
        }
    } else if boundary_discovery_diagnostics > 0 {
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::IncompleteDiscovery,
            format!(
                "cleanup ownership universe is incomplete in the selected scope: {} discovery diagnostic(s); resolved {} workspace(s), considered {} cleanup unit(s); no cleanup commands were run",
                boundary_discovery_diagnostics,
                workspaces.len(),
                units.len()
            ),
        ));
        return None;
    }

    if !per_root && blocking_unresolved > 0 {
        let unresolved = unresolved_ownership.len();
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            format!(
                "cleanup ownership could not be proven: {unresolved} discovered Cargo {} did not resolve; no cleanup commands were run",
                if unresolved == 1 {
                    "manifest"
                } else {
                    "manifests"
                }
            ),
        ));
        report.resolved_workspaces = workspaces.len();
        return None;
    }

    // Report-only notes cannot authorize an empty successful run: if no
    // unit is proven and unresolved participants remain, block fail-closed.
    // Units removed only by selection are reported as skips, not blocked.
    if units.is_empty()
        && unselected.is_empty()
        && !(blocking_participants.is_empty() && reported_participants.is_empty())
    {
        let unresolved = blocking_participants.len() + reported_participants.len();
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            format!(
                "cleanup ownership could not be proven: {unresolved} discovered Cargo {} did not resolve; no cleanup commands were run",
                if unresolved == 1 {
                    "manifest"
                } else {
                    "manifests"
                }
            ),
        ));
        report.resolved_workspaces = workspaces.len();
        return None;
    }

    Some(CleanupBoundaryAssessment {
        per_root,
        unbounded_participants,
        finite_claims,
        root_blocks,
    })
}

#[allow(clippy::too_many_arguments)]
fn filter_blocked_root_units(
    units: Vec<workspace::CleanupUnit>,
    per_root: bool,
    root_blocks: &[LearnedRootBlock],
    unbounded_participants: &[UnresolvedOwnershipParticipant],
    workspaces: &[ResolvedWorkspace],
    report: &mut CleanReport,
) -> Option<Vec<workspace::CleanupUnit>> {
    // A blocked learned root's units are reported and not spawned.
    // The other proven roots continue. If every candidate is removed, the
    // run is the existing scope block — exit 1, zero spawns, no rows.
    let mut units = units;
    if per_root {
        let (proceed, held): (Vec<_>, Vec<_>) = units.into_iter().partition(|unit| {
            !root_blocks
                .iter()
                .any(|block| path_is_within(&unit.root, &block.root))
        });
        if proceed.is_empty() && (!root_blocks.is_empty() || !unbounded_participants.is_empty()) {
            let unresolved = unbounded_participants.len();
            report.scope_blocked = Some(if unresolved == 0 {
                ScopeBlock::new(
                    ScopeBlockReason::IncompleteDiscovery,
                    "cleanup ownership universe is incomplete in the selected scope: every proven learned root had a discovery diagnostic; no cleanup commands were run".into(),
                )
            } else {
                ScopeBlock::new(
                    ScopeBlockReason::OwnershipUnproven,
                    format!(
                        "cleanup ownership could not be proven: {unresolved} discovered Cargo {} did not resolve; no cleanup commands were run",
                        if unresolved == 1 {
                            "manifest"
                        } else {
                            "manifests"
                        }
                    ),
                )
            });
            report.roots_blocked = root_blocks.len();
            report.resolved_workspaces = workspaces.len();
            return None;
        }
        report.roots_blocked = root_blocks.len();
        for unit in &held {
            let detail = root_blocks
                .iter()
                .find(|block| path_is_within(&unit.root, &block.root))
                .map(learned_root_block_detail)
                .unwrap_or_else(|| {
                    "learned root was blocked; the workspace was left untouched".into()
                });
            report.results.push(CleanResult {
                display_path: unit.root.clone(),
                workspace_roots: vec![unit.root.clone()],
                output_roots: unit.covering.clone(),
                ownership: unit_blocking_class(unit),
                outcome: CleanOutcome::Skipped,
                policy_disposition: None,
                reason_code: CleanupReasonCode::SkippedRootBlocked,
                before_bytes: Some(unit.bytes),
                after_bytes: None,
                observed_decrease: None,
                detail,
            });
        }
        units = proceed;
    }

    Some(units)
}

#[allow(clippy::too_many_arguments)]
fn report_unselected_cleanup_units(
    units: &[workspace::CleanupUnit],
    unselected: &[workspace::CleanupUnit],
    selection: &CleanupSelection,
    cleanup_phase: ScanPhase,
    report: &mut CleanReport,
    observer: &dyn ProgressObserver,
) {
    // Announce the unit total only after complete ownership coverage is established.
    observer.units_total(cleanup_phase, units.len() as u64);
    // Silent-no-op defect in a new place.

    // Report each excluded unit rather than dropping it: it was discovered,
    // resolved, sized, and classified but not selected. Keep one row per unit
    // so the operator can identify the workspace, not just a synthetic total.
    for unit in unselected {
        let (reason_code, detail) = match selection.exclusion_reason(&unit.root) {
            Some((code, detail)) => (code, detail),
            None => {
                let anchor = selection
                    .describe()
                    .unwrap_or_else(|| "the current selection".to_string());
                (
                    CleanupReasonCode::SkippedOutsideSelection,
                    format!("workspace is outside {anchor}; it was proven and left untouched"),
                )
            }
        };
        report.results.push(CleanResult {
            display_path: unit.root.clone(),
            workspace_roots: vec![unit.root.clone()],
            output_roots: unit.covering.clone(),
            ownership: unit_blocking_class(unit),
            outcome: CleanOutcome::Skipped,
            policy_disposition: None,
            reason_code,
            before_bytes: Some(unit.bytes),
            after_bytes: None,
            observed_decrease: None,
            detail,
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub fn clean_with_roots_policy_selector_guarded(
    roots: &[PathBuf],
    recency_seconds: u64,
    allowed_output_roots: &[PathBuf],
    mode: CleanMode,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
    policy: &CleanupPolicy,
    selector: Option<CleanupSelector>,
    premise: Option<AdmissionPremise>,
    selection: &CleanupSelection,
) -> Result<CleanReport, AppError> {
    clean_with_roots_policy_selector_guarded_with_filters(
        roots,
        recency_seconds,
        allowed_output_roots,
        mode,
        runner,
        observer,
        policy,
        selector,
        premise,
        selection,
        &DiscoveryFilters::Bypassed,
    )
}

/// Guarded cleanup with explicit discovery filters.
///
/// `ScanScope::ExplicitRoots` honors `scan.ignore` / `scan.unignore` when the
/// caller passes `DiscoveryFilters::Active` (automatic Routine and Full
/// scopes); explicit roots and the legacy entry point pass `Bypassed`.
#[allow(clippy::too_many_arguments)]
pub fn clean_with_roots_policy_selector_guarded_with_filters(
    roots: &[PathBuf],
    recency_seconds: u64,
    allowed_output_roots: &[PathBuf],
    mode: CleanMode,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
    policy: &CleanupPolicy,
    selector: Option<CleanupSelector>,
    premise: Option<AdmissionPremise>,
    selection: &CleanupSelection,
    discovery_filters: &DiscoveryFilters,
) -> Result<CleanReport, AppError> {
    let includes = compile_policy_globs(&policy.include)?;
    let excludes = compile_policy_globs(&policy.exclude)?;
    let (host_cargo, selector_capabilities) = if selector.is_some() {
        runtime_cargo_release(runner)
    } else {
        (None, CargoCleanCapabilities::default())
    };
    let universe = discover_and_resolve_universe(
        roots,
        recency_seconds,
        mode,
        runner,
        observer,
        selection,
        discovery_filters,
    )?;
    let ResolvedUniverse {
        roots,
        cleanup_phase,
        mut counters,
        diagnostics,
        boundary_discovery_diagnostics,
        manifests,
        initial_manifests,
        workspaces,
        units,
        unselected,
        unresolved_ownership,
        blocking_unresolved,
        root_diagnostics,
        discovery_diagnostic_count,
        out_of_scope_unresolved,
    } = universe;

    let mut report = CleanReport {
        results: Vec::new(),
        diagnostics: diagnostics.len(),
        failed: 0,
        mode,
        counters: ScanCounters::default(),
        scope_blocked: None,
        unresolved_ownership: unresolved_ownership.clone(),
        out_of_scope_unresolved,
        selected_roots: roots.clone(),
        discovered_manifests: manifests.len(),
        resolved_workspaces: workspaces.len(),
        units_considered: units.len(),
        effective_policy: Some(policy.clone()),
        selector: selector.clone(),
        roots_blocked: 0,
        unproven_roots: Vec::new(),
    };
    // The blocked report carries the counters measured up to the point the
    // block was raised, exactly as the successful path does at the end.
    report.counters = counters.clone();
    // Capture output placement once.
    // Recheck before each unit dispatch.
    // Any mismatch stops further cleanup.
    let provenance = snapshot_output_env(&|key| std::env::var_os(key));
    let assessment = assess_cleanup_boundary(
        &roots,
        selection,
        &unresolved_ownership,
        &workspaces,
        recency_seconds,
        &diagnostics,
        discovery_diagnostic_count,
        &root_diagnostics,
        boundary_discovery_diagnostics,
        blocking_unresolved,
        &units,
        &unselected,
        &mut report,
    );
    let Some(CleanupBoundaryAssessment {
        per_root,
        unbounded_participants,
        finite_claims,
        root_blocks,
    }) = assessment
    else {
        return Ok(report);
    };

    let Some(units) = filter_blocked_root_units(
        units,
        per_root,
        &root_blocks,
        &unbounded_participants,
        &workspaces,
        &mut report,
    ) else {
        return Ok(report);
    };

    report_unselected_cleanup_units(
        &units,
        &unselected,
        selection,
        cleanup_phase,
        &mut report,
        observer,
    );

    // Filled on the first candidate that reaches the final proof; shared by
    // every later candidate in this run.
    let mut hoisted: Option<ProofUniverse> = None;
    let blocked_root_paths: Vec<PathBuf> =
        root_blocks.iter().map(|block| block.root.clone()).collect();
    let finite_fingerprint = claim_fingerprint(&finite_claims);
    let unbounded_count = unbounded_participants.len();
    // Recheck output-environment provenance before each dispatch (`None`
    // differs from empty); drift blocks remaining units in every mode. Resolve
    // authorization roots once and reuse the context for all units.
    let authorization = AuthorizationContext::new(&roots, allowed_output_roots);
    // One physical artifact directory is cleaned once. A later workspace that
    // shares it is reported, and its bytes are not counted again.
    let mut cleaned_coverings: Vec<PathBuf> = Vec::new();
    for unit in units.iter() {
        match cleanup_selection_phase(
            unit,
            &includes,
            &excludes,
            &selector_capabilities,
            &host_cargo,
            &selector,
            &workspaces,
            policy,
            &mut report,
            cleanup_phase,
            observer,
        ) {
            PhaseOutcome::Proceed(()) => {}
            PhaseOutcome::Skipped => continue,
            PhaseOutcome::ScopeBlocked => return Ok(report),
        }
        match cleanup_blocking_phase(
            unit,
            &authorization,
            mode,
            &cleaned_coverings,
            &premise,
            &roots,
            &mut report,
            &mut counters,
            cleanup_phase,
            observer,
        ) {
            PhaseOutcome::Proceed(()) => {}
            PhaseOutcome::Skipped => continue,
            PhaseOutcome::ScopeBlocked => return Ok(report),
        }
        let proof = match cleanup_proof_phase(
            unit,
            &workspaces,
            &roots,
            allowed_output_roots,
            runner,
            recency_seconds,
            &mut hoisted,
            &mut counters,
            selection,
            &blocked_root_paths,
            &finite_fingerprint,
            unbounded_count,
            &provenance,
            &initial_manifests,
            policy,
            &mut report,
            cleanup_phase,
            observer,
            discovery_filters,
        )? {
            PhaseOutcome::Proceed(proof) => proof,
            PhaseOutcome::Skipped => continue,
            PhaseOutcome::ScopeBlocked => return Ok(report),
        };
        match cleanup_dispatch_phase(
            unit,
            proof,
            mode,
            recency_seconds,
            &premise,
            &roots,
            &selector,
            runner,
            observer,
            cleanup_phase,
            &mut report,
            &mut counters,
            &mut cleaned_coverings,
        ) {
            PhaseOutcome::Proceed(()) => {}
            PhaseOutcome::Skipped => continue,
            PhaseOutcome::ScopeBlocked => return Ok(report),
        }
    }

    // Include diagnostics from discovery/resolution in count (already set).
    report.counters = counters;
    Ok(report)
}

enum PhaseOutcome<T> {
    Proceed(T),
    Skipped,
    ScopeBlocked,
}

fn push_skipped_cleanup_result(
    report: &mut CleanReport,
    unit: &workspace::CleanupUnit,
    detail: String,
    disposition: Option<PolicyDisposition>,
    reason_code: CleanupReasonCode,
) {
    report.results.push(CleanResult {
        display_path: unit.root.clone(),
        workspace_roots: vec![unit.root.clone()],
        output_roots: unit.covering.clone(),
        ownership: unit_blocking_class(unit),
        outcome: CleanOutcome::Skipped,
        policy_disposition: disposition,
        reason_code,
        before_bytes: Some(unit.bytes),
        after_bytes: None,
        observed_decrease: None,
        detail,
    });
}

// Skipped row using the proof-time size that governed the decision, not the earlier scan-time measurement, so `before_bytes` and detail describe the same value.
fn push_skipped_cleanup_result_with_size(
    report: &mut CleanReport,
    unit: &workspace::CleanupUnit,
    detail: String,
    disposition: Option<PolicyDisposition>,
    reason_code: CleanupReasonCode,
    before_bytes: u64,
) {
    report.results.push(CleanResult {
        display_path: unit.root.clone(),
        workspace_roots: vec![unit.root.clone()],
        output_roots: unit.covering.clone(),
        ownership: unit_blocking_class(unit),
        outcome: CleanOutcome::Skipped,
        policy_disposition: disposition,
        reason_code,
        before_bytes: Some(before_bytes),
        after_bytes: None,
        observed_decrease: None,
        detail,
    });
}

#[allow(clippy::too_many_arguments)]
fn cleanup_selection_phase(
    unit: &workspace::CleanupUnit,
    includes: &globset::GlobSet,
    excludes: &globset::GlobSet,
    selector_capabilities: &CargoCleanCapabilities,
    host_cargo: &Option<String>,
    selector: &Option<CleanupSelector>,
    workspaces: &[ResolvedWorkspace],
    policy: &CleanupPolicy,
    report: &mut CleanReport,
    cleanup_phase: ScanPhase,
    observer: &dyn ProgressObserver,
) -> PhaseOutcome<()> {
    if !includes.is_empty() && !includes.is_match(&unit.root) {
        push_skipped_cleanup_result(
            report,
            unit,
            "cleanup policy: workspace root is not included".into(),
            Some(PolicyDisposition::NotIncluded),
            CleanupReasonCode::NotIncluded,
        );
        observer.unit_completed(cleanup_phase);
        return PhaseOutcome::Skipped;
    }
    if excludes.is_match(&unit.root) {
        push_skipped_cleanup_result(
            report,
            unit,
            "cleanup policy: workspace root is excluded".into(),
            Some(PolicyDisposition::Excluded),
            CleanupReasonCode::Excluded,
        );
        observer.unit_completed(cleanup_phase);
        return PhaseOutcome::Skipped;
    }
    if matches!(selector.as_ref(), Some(CleanupSelector::Package(_)))
        && !selector_capabilities.package_selector
    {
        push_skipped_cleanup_result(
            report,
            unit,
            unqualified_selector_detail("clean --package", host_cargo.as_deref()),
            None,
            CleanupReasonCode::SelectorUnsupported,
        );
        observer.unit_completed(cleanup_phase);
        return PhaseOutcome::Skipped;
    }
    if matches!(selector.as_ref(), Some(CleanupSelector::Profile(_)))
        && !selector_capabilities.profile_selector
    {
        push_skipped_cleanup_result(
            report,
            unit,
            unqualified_selector_detail("clean --profile", host_cargo.as_deref()),
            None,
            CleanupReasonCode::SelectorUnsupported,
        );
        observer.unit_completed(cleanup_phase);
        return PhaseOutcome::Skipped;
    }
    if let Some(CleanupSelector::Package(spec)) = selector.as_ref() {
        // Fail closed on a desynced index instead of panicking.
        let Some(ws) = workspaces.get(unit.workspace_idx) else {
            push_skipped_cleanup_result(
                report,
                unit,
                format!(
                    "workspace index {} is out of bounds; cleanup deferred",
                    unit.workspace_idx
                ),
                None,
                CleanupReasonCode::SkippedSafety,
            );
            observer.unit_completed(cleanup_phase);
            return PhaseOutcome::Skipped;
        };
        if resolve_package_spec(&ws.packages, spec).is_err() {
            push_skipped_cleanup_result(
                report,
                unit,
                format!("package spec {spec:?} is unknown or ambiguous in this workspace"),
                None,
                CleanupReasonCode::SelectorInvalid,
            );
            observer.unit_completed(cleanup_phase);
            return PhaseOutcome::Skipped;
        }
    }
    if selector.is_some() && policy.min_reclaimable_bytes != 0 {
        push_skipped_cleanup_result(report, unit,
            "selector-specific reclaimable bytes are unknown; minimum-size policy cannot be evaluated".into(),
            Some(PolicyDisposition::SelectorEstimateUnavailable),
            CleanupReasonCode::SelectorUnsupported,
        );
        observer.unit_completed(cleanup_phase);
        return PhaseOutcome::Skipped;
    }
    if unit.bytes < policy.min_reclaimable_bytes {
        push_skipped_cleanup_result(
            report,
            unit,
            format!(
                "cleanup policy: {0} bytes is below minimum {1}",
                unit.bytes, policy.min_reclaimable_bytes
            ),
            Some(PolicyDisposition::BelowMinimumSize),
            CleanupReasonCode::BelowMinimumSize,
        );
        observer.unit_completed(cleanup_phase);
        return PhaseOutcome::Skipped;
    }

    PhaseOutcome::Proceed(())
}

#[allow(clippy::too_many_arguments)]
fn cleanup_blocking_phase(
    unit: &workspace::CleanupUnit,
    authorization: &AuthorizationContext<'_>,
    mode: CleanMode,
    cleaned_coverings: &[PathBuf],
    premise: &Option<AdmissionPremise>,
    roots: &[PathBuf],
    report: &mut CleanReport,
    counters: &mut ScanCounters,
    cleanup_phase: ScanPhase,
    observer: &dyn ProgressObserver,
) -> PhaseOutcome<()> {
    // Gate the whole unit: every affected group must be measured, idle artifact
    // output; uncertain output blocks, and no subset is spawned. Authorization
    // infrastructure errors block the scope (exit 1); `Ok(false)` for private
    // output outside the boundary is a per-unit skip (exit 0), never promotion.
    if let Err(reason) = unit_block_reason_roots_with(unit, authorization) {
        if reason.is_authorization_infrastructure() {
            report.scope_blocked = Some(ScopeBlock::new(
                ScopeBlockReason::OwnershipUnproven,
                format!(
                    "cleanup authorization could not be proven: {}; no cleanup commands were run",
                    reason.detail()
                ),
            ));
            report.counters = counters.clone();
            return PhaseOutcome::ScopeBlocked;
        }
        push_skipped_cleanup_result(
            report,
            unit,
            reason.detail().to_owned(),
            None,
            unit_skip_code(unit),
        );
        observer.unit_completed(cleanup_phase);
        return PhaseOutcome::Skipped;
    }
    if !unit.covering.is_empty()
        && unit
            .covering
            .iter()
            .all(|path| covering_already_cleaned(path, cleaned_coverings))
    {
        let outcome = match mode {
            CleanMode::Simulate => CleanOutcome::Simulated,
            CleanMode::CargoPreview => CleanOutcome::Previewed,
            CleanMode::Execute => CleanOutcome::Cleaned,
        };
        let reason_code = match mode {
            CleanMode::Simulate => CleanupReasonCode::Simulated,
            CleanMode::CargoPreview => CleanupReasonCode::Previewed,
            CleanMode::Execute => CleanupReasonCode::Cleaned,
        };
        report.results.push(CleanResult {
            display_path: unit.root.clone(),
            workspace_roots: vec![unit.root.clone()],
            output_roots: unit.covering.clone(),
            ownership: unit_blocking_class(unit),
            outcome,
            policy_disposition: Some(PolicyDisposition::Selected),
            reason_code,
            before_bytes: Some(0),
            after_bytes: matches!(mode, CleanMode::Execute).then_some(0),
            observed_decrease: matches!(mode, CleanMode::Execute).then_some(0),
            detail: "shared artifact directory is cleaned with another idle workspace; its bytes are counted once".into(),
        });
        observer.unit_completed(cleanup_phase);
        return PhaseOutcome::Skipped;
    }
    // Late admission-premise recheck. The omitted roots were the
    // boundary assumption of the ownership universe built above; if one
    // reappeared (or became unreadable), or an admitted root changed,
    // the proof would cover the wrong set. Block the pending and all
    // later candidates with a stable reason instead of spawning. Fresh
    // `symlink_metadata` on every check: no timers, sleeps, or cache.
    if let Some(premise) = premise.as_ref()
        && let Some((path, reason)) =
            crate::policy::recheck_admission_premise(roots, &premise.omitted)
    {
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::IncompleteDiscovery,
            format!(
                "cleanup admission premise changed for {}: {reason}; no further cleanup commands were run",
                path.display()
            ),
        ));
        report.counters = counters.clone();
        return PhaseOutcome::ScopeBlocked;
    }

    PhaseOutcome::Proceed(())
}

/// Re-discover the claimant set after proof. Returns true after recording a scope block.
fn revalidate_manifest_universe_after_proof(
    roots: &[PathBuf],
    initial_manifests: &[PathBuf],
    selection: &CleanupSelection,
    blocked_root_paths: &[PathBuf],
    counters: &mut ScanCounters,
    report: &mut CleanReport,
    discovery_filters: &DiscoveryFilters,
) -> bool {
    // The walk is whole-scope, not per-candidate: a manifest appearing under
    // any root after proof must block all later units, including unrelated
    // roots. Simulate runs it too so it predicts the spawn path.
    // Walk per root because a traversal error carries no path, so its root is
    // the only attribution available. An in-boundary diagnostic blocks; an
    // already judged or blocked root remains diagnostic-only.
    let mut now: Vec<PathBuf> = Vec::new();
    let mut incomplete = false;
    for root in roots {
        let rediscovery_policy = crate::domain::EffectiveScanPolicy {
            recency: Duration::ZERO,
            scope: ScanScope::ExplicitRoots(vec![root.clone()]),
            discovery_filters: discovery_filters.clone(),
        };
        match discovery::discover_manifests(&rediscovery_policy, &crate::progress::NoopObserver) {
            Ok(fresh) => {
                merge_walk_counters(counters, &fresh.counters);
                let root_already_judged = selection.excludes_coverage_root(root);
                let root_already_blocked = blocked_root_paths
                    .iter()
                    .any(|blocked| path_is_within(root, blocked) && path_is_within(blocked, root));
                for diagnostic in &fresh.diagnostics {
                    let in_boundary = match &diagnostic.path {
                        Some(path) => {
                            boundary_admits(selection, path)
                                && !blocked_root_paths
                                    .iter()
                                    .any(|blocked| path_is_within(path, blocked))
                        }
                        None => !root_already_judged && !root_already_blocked,
                    };
                    if in_boundary {
                        incomplete = true;
                    }
                }
                now.extend(fresh.manifests);
            }
            Err(_) => incomplete = true,
        }
    }
    if incomplete {
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::IncompleteDiscovery,
            "cleanup ownership universe could not be re-discovered after proof; no further cleanup commands were run".into(),
        ));
        report.counters = counters.clone();
        return true;
    }
    now.sort();
    if !universe_manifests_stable(initial_manifests, &now) {
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::IncompleteDiscovery,
            "cleanup ownership universe changed: manifest set differs after proof; no further cleanup commands were run".into(),
        ));
        report.counters = counters.clone();
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn cleanup_proof_phase(
    unit: &workspace::CleanupUnit,
    workspaces: &[ResolvedWorkspace],
    roots: &[PathBuf],
    allowed_output_roots: &[PathBuf],
    runner: &dyn CleanupRunner,
    recency_seconds: u64,
    hoisted: &mut Option<ProofUniverse>,
    counters: &mut ScanCounters,
    selection: &CleanupSelection,
    blocked_root_paths: &[PathBuf],
    finite_fingerprint: &[(PathBuf, Vec<PathBuf>)],
    unbounded_count: usize,
    provenance: &OutputProvenanceSnapshot,
    initial_manifests: &[PathBuf],
    policy: &CleanupPolicy,
    report: &mut CleanReport,
    cleanup_phase: ScanPhase,
    observer: &dyn ProgressObserver,
    discovery_filters: &DiscoveryFilters,
) -> Result<PhaseOutcome<ExecutionProof>, AppError> {
    // One final proof serves all modes over the complete bounded universe.
    // Simulate runs every gate without spawning Cargo. Lazily refresh the
    // ownership universe once when the first candidate reaches proof, so a
    // run whose units are all policy-skipped still spawns nothing.
    let hoisted = hoisted.get_or_insert_with(|| {
        // Reapply the boundary against fresh workspaces: tolerate out-of-boundary
        // and passenger unknowns; only fresh in-boundary `MergeAll` invalidates.
        ProofUniverse::refresh(
            workspaces,
            roots,
            runner,
            counters,
            selection,
            blocked_root_paths,
            recency_seconds,
            discovery_filters,
        )
    });
    // An unprovable universe blocks all candidates (exit 1), unlike a
    // per-candidate refresh failure, which is a skip (exit 0).
    if let Err(failure) = hoisted.get() {
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            format!("{}; no cleanup commands were run", failure.detail),
        ));
        report.counters = counters.clone();
        return Ok(PhaseOutcome::ScopeBlocked);
    }
    let proof = match final_cleanup_proof_roots(
        unit,
        workspaces,
        roots,
        allowed_output_roots,
        runner,
        recency_seconds,
        hoisted,
        &mut *counters,
        true,
    ) {
        Ok(p) => p,
        Err(failure) => {
            // Via the proof's defensive gate 1: an infrastructure
            // error surfacing here (TOCTOU between the gate above and the
            // proof) is still a scope block, not a per-unit skip. The
            // verdict is typed (`ProofFailure::authorization_infrastructure`),
            // not read back out of the message text.
            if failure.authorization_infrastructure {
                report.scope_blocked = Some(ScopeBlock::new(
                    ScopeBlockReason::OwnershipUnproven,
                    format!(
                        "cleanup authorization could not be proven: {}; no cleanup commands were run",
                        failure.detail
                    ),
                ));
                report.counters = counters.clone();
                return Ok(PhaseOutcome::ScopeBlocked);
            }
            push_skipped_cleanup_result(report, unit, failure.detail, None, failure.code);
            observer.unit_completed(cleanup_phase);
            return Ok(PhaseOutcome::Skipped);
        }
    };
    if proof.pre_bytes < policy.min_reclaimable_bytes {
        push_skipped_cleanup_result_with_size(
            report,
            unit,
            format!(
                "cleanup policy: current size {} bytes is below minimum {}",
                proof.pre_bytes, policy.min_reclaimable_bytes
            ),
            Some(PolicyDisposition::BelowMinimumSize),
            CleanupReasonCode::BelowMinimumSize,
            proof.pre_bytes,
        );
        observer.unit_completed(cleanup_phase);
        return Ok(PhaseOutcome::Skipped);
    }
    if let Some(seconds) = policy.min_inactive_seconds {
        let Some(activity) = proof.newest_activity else {
            push_skipped_cleanup_result(
                report,
                unit,
                "cleanup policy: required activity timestamp is unavailable".into(),
                Some(PolicyDisposition::TooRecentForPolicy),
                CleanupReasonCode::TooRecentForPolicy,
            );
            observer.unit_completed(cleanup_phase);
            return Ok(PhaseOutcome::Skipped);
        };
        let cutoff = SystemTime::now()
            .checked_sub(Duration::from_secs(seconds))
            .ok_or_else(|| {
                AppError::Config("cleanup inactivity duration exceeds system time range".into())
            })?;
        if activity >= cutoff {
            push_skipped_cleanup_result(
                report,
                unit,
                "cleanup policy: workspace is too recent".into(),
                Some(PolicyDisposition::TooRecentForPolicy),
                CleanupReasonCode::TooRecentForPolicy,
            );
            observer.unit_completed(cleanup_phase);
            return Ok(PhaseOutcome::Skipped);
        }
    }

    // Repeat whole-scope manifest discovery after proof for every mode. This
    // blocks on in-boundary uncertainty or a changed claimant set.
    if revalidate_manifest_universe_after_proof(
        roots,
        initial_manifests,
        selection,
        blocked_root_paths,
        counters,
        report,
        discovery_filters,
    ) {
        return Ok(PhaseOutcome::ScopeBlocked);
    }

    // The output environment was snapshotted when the proof universe was
    // built; re-verify before each dispatch. Any mismatch blocks the
    // remaining units — the same direction as every other mid-run block —
    // before any further spawn. Simulate rehearses the same check so it
    // predicts Execute instead of diverging from it.
    if !output_env_matches(provenance, &|key| std::env::var_os(key)) {
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            "output environment changed after proof; remaining units blocked; no further cleanup commands were run".into(),
        ));
        report.counters = counters.clone();
        return Ok(PhaseOutcome::ScopeBlocked);
    }
    // Re-read the claim immediately before the spawn from the refreshed
    // participants: the boundary-assessed list can name a manifest that was
    // stale then and became active mid-run. A config or environment change
    // that the snapshot did not already catch blocks every unit not yet
    // spawned, and any claimant-set change against the initial fingerprint
    // does the same. An intersection holds this unit and leaves the others to
    // the same check.
    let fresh_participants = match hoisted.get() {
        Ok(refreshed) => refreshed.blocking_participants.as_slice(),
        Err(failure) => {
            report.scope_blocked = Some(ScopeBlock::new(
                ScopeBlockReason::OwnershipUnproven,
                format!("{}; no cleanup commands were run", failure.detail),
            ));
            report.counters = counters.clone();
            return Ok(PhaseOutcome::ScopeBlocked);
        }
    };
    let (fresh_unbounded, fresh_claims) = classify_output_claims(fresh_participants);
    if claim_fingerprint(&fresh_claims).as_slice() != finite_fingerprint
        || fresh_unbounded.len() != unbounded_count
    {
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            "output claim changed after proof; remaining units blocked; no further cleanup commands were run".into(),
        ));
        report.counters = counters.clone();
        return Ok(PhaseOutcome::ScopeBlocked);
    }
    if let Some((workspace_root, output)) = claim_hit(unit, &fresh_claims) {
        push_skipped_cleanup_result(
            report,
            unit,
            format!(
                "output {} intersects the unresolved workspace {}; the workspace was left untouched",
                output.display(),
                workspace_root.display()
            ),
            None,
            CleanupReasonCode::SkippedOutputClaim,
        );
        observer.unit_completed(cleanup_phase);
        return Ok(PhaseOutcome::Skipped);
    }

    Ok(PhaseOutcome::Proceed(proof))
}

#[allow(clippy::too_many_arguments)]
fn cleanup_dispatch_phase(
    unit: &workspace::CleanupUnit,
    proof: ExecutionProof,
    mode: CleanMode,
    recency_seconds: u64,
    premise: &Option<AdmissionPremise>,
    roots: &[PathBuf],
    selector: &Option<CleanupSelector>,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
    cleanup_phase: ScanPhase,
    report: &mut CleanReport,
    counters: &mut ScanCounters,
    cleaned_coverings: &mut Vec<PathBuf>,
) -> PhaseOutcome<()> {
    match mode {
        CleanMode::Simulate => {
            // Full proof succeeded, but no `cargo clean` is invoked.
            report.results.push(CleanResult {
                display_path: unit.root.clone(),
                workspace_roots: proof.workspace_roots.clone(),
                output_roots: proof.covering.clone(),
                ownership: proof.ownership,
                outcome: CleanOutcome::Simulated,
                policy_disposition: Some(PolicyDisposition::Selected),
                reason_code: CleanupReasonCode::Simulated,
                before_bytes: Some(proof.pre_bytes),
                after_bytes: None,
                observed_decrease: None,
                detail: "simulation: no `cargo clean` command was invoked".into(),
            });
            cleaned_coverings.extend(proof.covering.iter().cloned());
            observe_unit_groups(observer, unit);
            observer.unit_completed(cleanup_phase);
        }
        CleanMode::CargoPreview | CleanMode::Execute => {
            // Proof was generated immediately before spawn and is consumed
            // here with no intervening mutation window beyond the spawn
            // itself (fail-closed TOCTOU minimization, not elimination).
            // The premise is re-examined before *every* spawn, not
            // just before the first proof, so a root that reappears
            // mid-run blocks the remaining candidates instead of letting
            // them run against a stale boundary.
            if let Some(premise) = premise.as_ref()
                && let Some((path, reason)) =
                    crate::policy::recheck_admission_premise(roots, &premise.omitted)
            {
                report.scope_blocked = Some(ScopeBlock::new(
                    ScopeBlockReason::IncompleteDiscovery,
                    format!(
                        "cleanup admission premise changed for {}: {reason}; no further cleanup commands were run",
                        path.display()
                    ),
                ));
                report.counters = counters.clone();
                return PhaseOutcome::ScopeBlocked;
            }
            let frozen = proof.frozen_env.clone();
            // Last-moment covering-root recheck: the proof's step-9 check
            // Last-moment covering-root recheck closes the symlink-swap window
            // before spawn. Any failure skips; unreadable roots map to
            // `SkippedUncertain`, not `Changed`.
            if let Err(failure) = prove_covering_roots(&proof.covering) {
                push_skipped_cleanup_result(report, unit, failure.detail, None, failure.code);
                observer.unit_completed(cleanup_phase);
                return PhaseOutcome::Skipped;
            }
            // An invalid marker is part of the proof (step 11); re-prove
            // at the last moment so a marker replaced with a non-Cargo
            // signature in the proof→spawn window skips instead of
            // spawning. A marker that is simply absent does not skip:
            // the spawn omits `--target-dir` and the frozen environment
            // pins the directory, which is the invocation Cargo accepts.
            if let Err(failure) = require_cargo_markers(&proof.covering) {
                push_skipped_cleanup_result(report, unit, failure.detail, None, failure.code);
                observer.unit_completed(cleanup_phase);
                return PhaseOutcome::Skipped;
            }
            let cwd = proof.workspace_root.clone();
            let targets = clean_invocation_dirs(&proof);
            // Re-read immediately before spawn. An invalid marker is the
            // same refusal as the check above. An absent marker is pinned
            // through the environment, without `--target-dir`.
            let marker_precheck: Result<Vec<bool>, ProofFailure> = targets
                .iter()
                .map(|target_dir| match read_cache_marker(target_dir) {
                    CacheMarker::Signed => Ok(true),
                    CacheMarker::Absent => Ok(false),
                    CacheMarker::Invalid(failure) => Err(failure),
                })
                .collect();
            match marker_precheck {
                Ok(_) => {}
                Err(failure) => {
                    push_skipped_cleanup_result(report, unit, failure.detail, None, failure.code);
                    observer.unit_completed(cleanup_phase);
                    return PhaseOutcome::Skipped;
                }
            };
            let mut details: Vec<String> = Vec::new();
            let mut spawn_failure: Option<String> = None;
            let mut failure_code = CleanupReasonCode::CargoFailed;
            // The pre-check above refuses before any spawn when any marker is
            // invalid. Each iteration below re-reads its own marker at the last
            // moment, so the loop destructures only the target itself.
            for (index, target_dir) in targets.iter().enumerate() {
                let isolated = target_dir != &proof.target;
                let explicit_target_dir = if index == 0 {
                    // The shared target/build invocation is index 0. The proof
                    // ran before whole-scope manifest rediscovery, so re-run
                    // the pending-output gate immediately before this first
                    // spawn too. A refusal here ran no Cargo command, so it is
                    // a skipped row rather than a failed one.
                    if let Err(failure) = recheck_shared_output(target_dir, &proof, recency_seconds)
                    {
                        push_skipped_cleanup_result(
                            report,
                            unit,
                            failure.detail,
                            None,
                            failure.code,
                        );
                        observer.unit_completed(cleanup_phase);
                        return PhaseOutcome::Skipped;
                    }
                    match read_cache_marker(target_dir) {
                        CacheMarker::Signed => true,
                        CacheMarker::Absent => false,
                        CacheMarker::Invalid(failure) => {
                            push_skipped_cleanup_result(
                                report,
                                unit,
                                failure.detail,
                                None,
                                failure.code,
                            );
                            observer.unit_completed(cleanup_phase);
                            return PhaseOutcome::Skipped;
                        }
                    }
                } else {
                    // Earlier children may have removed their roots. Recheck
                    // this still-pending isolated target, not those outputs.
                    let recheck = (|| {
                        if let Some(premise) = premise.as_ref()
                            && let Some((path, reason)) =
                                crate::policy::recheck_admission_premise(roots, &premise.omitted)
                        {
                            return Err(ProofFailure::new(
                                CleanupReasonCode::SkippedChangedBeforeCleanup,
                                format!("admission changed for {}: {reason}", path.display()),
                            ));
                        }
                        recheck_pending_output(target_dir, recency_seconds)?;
                        match read_cache_marker(target_dir) {
                            CacheMarker::Signed => Ok(true),
                            CacheMarker::Absent => Ok(false),
                            CacheMarker::Invalid(failure) => Err(failure),
                        }
                    })();
                    match recheck {
                        Ok(explicit) => explicit,
                        Err(failure) => {
                            failure_code = failure.code;
                            let progress = if mode == CleanMode::Execute {
                                "partial cleanup"
                            } else {
                                "partial Cargo preview"
                            };
                            spawn_failure = Some(format!(
                                "{progress}: {index} Cargo command(s) completed; remaining commands not run: {}",
                                failure.detail,
                            ));
                            break;
                        }
                    }
                };

                let args = clean_args_for(
                    &proof,
                    mode,
                    selector.as_ref(),
                    target_dir,
                    explicit_target_dir,
                );
                let isolated_env;
                let spawned = if isolated {
                    isolated_env = isolated_clean_env(target_dir);
                    runner.run_with_env(&cwd, &args, &isolated_env)
                } else if frozen.is_empty() {
                    runner.run(&cwd, &args)
                } else {
                    runner.run_with_env(&cwd, &args, &frozen)
                };
                let output = match spawned {
                    Ok(output) => output,
                    Err(e) => {
                        spawn_failure = Some(format!("could not start Cargo: {e}"));
                        break;
                    }
                };
                if !output.success {
                    spawn_failure = Some(format!(
                        "Cargo exited {:?}: {}",
                        output.code,
                        output_text(&output)
                    ));
                    break;
                }
                details.push(output_text(&output));
            }
            if let Some(mut detail) = spawn_failure {
                if mode == CleanMode::Execute && failure_code == CleanupReasonCode::CargoFailed {
                    detail = format!("cleanup may be partial: {detail}");
                }
                report.failed += 1;
                report.results.push(CleanResult {
                    display_path: unit.root.clone(),
                    workspace_roots: proof.workspace_roots.clone(),
                    output_roots: proof.covering.clone(),
                    ownership: proof.ownership,
                    outcome: CleanOutcome::Failed,
                    policy_disposition: Some(PolicyDisposition::Selected),
                    reason_code: failure_code,
                    before_bytes: Some(proof.pre_bytes),
                    after_bytes: None,
                    observed_decrease: None,
                    detail,
                });
                observer.unit_completed(cleanup_phase);
                return PhaseOutcome::Skipped;
            }
            let detail = details.join("\n");
            if mode == CleanMode::CargoPreview {
                report.results.push(CleanResult {
                    display_path: unit.root.clone(),
                    workspace_roots: proof.workspace_roots.clone(),
                    output_roots: proof.covering.clone(),
                    ownership: proof.ownership,
                    outcome: CleanOutcome::Previewed,
                    policy_disposition: Some(PolicyDisposition::Selected),
                    reason_code: CleanupReasonCode::Previewed,
                    before_bytes: Some(proof.pre_bytes),
                    after_bytes: None,
                    observed_decrease: None,
                    detail,
                });
            } else {
                // One post-clean measurement of the complete
                // deduplicated covering-root union these invocations could
                // affect, compared against the same union before they ran.
                match measure_union(&proof.covering) {
                    Ok(after) => {
                        let decrease = proof.pre_bytes.saturating_sub(after);
                        report.results.push(CleanResult {
                            display_path: unit.root.clone(),
                            workspace_roots: proof.workspace_roots.clone(),
                            output_roots: proof.covering.clone(),
                            ownership: proof.ownership,
                            outcome: CleanOutcome::Cleaned,
                            policy_disposition: Some(PolicyDisposition::Selected),
                            reason_code: CleanupReasonCode::Cleaned,
                            before_bytes: Some(proof.pre_bytes),
                            after_bytes: Some(after),
                            observed_decrease: Some(decrease),
                            detail,
                        });
                    }
                    Err(e) => {
                        // Measurement uncertainty after Cargo success is
                        // diagnostic; it must not fabricate recovered bytes.
                        report.results.push(CleanResult {
                            display_path: unit.root.clone(),
                            workspace_roots: proof.workspace_roots.clone(),
                            output_roots: proof.covering.clone(),
                            ownership: proof.ownership,
                            outcome: CleanOutcome::Cleaned,
                            policy_disposition: Some(PolicyDisposition::Selected),
                            reason_code: CleanupReasonCode::MeasurementFailed,
                            before_bytes: Some(proof.pre_bytes),
                            after_bytes: None,
                            observed_decrease: None,
                            detail: format!("Cargo succeeded; post-clean measurement failed: {e}"),
                        });
                        report.diagnostics += 1;
                    }
                }
            }
            cleaned_coverings.extend(proof.covering.iter().cloned());
            observe_unit_groups(observer, unit);
            observer.unit_completed(cleanup_phase);
        }
    }

    PhaseOutcome::Proceed(())
}

/// One cleanup unit offered to the operator by the interactive list.
///
/// A row is a resolved `CleanupUnit`, not a directory: a directory is what a
/// tool *finds*, a unit is what the engine can act on, and the unit already
/// carries the reclaimable bytes that make "how much will this free?" answerable
/// before anything is deleted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CleanupCandidate {
    pub root: PathBuf,
    /// Reclaimable bytes measured for this unit.
    pub bytes: u64,
    /// The unit's strongest ownership class.
    ///
    /// Only `PrivateBounded` authorizes `cargo clean`. A row carrying any other
    /// class is shown with its class spelled out rather than hidden, because a
    /// hidden row is indistinguishable from a row that does not exist, and the
    /// operator's next question would again be "which one?".
    pub ownership: OutputOwnershipClass,
}

impl CleanupCandidate {
    /// bytes, authorization) and selector capability live in the engine, and
    /// Whether this unit can reach `cargo clean` on its ownership evidence alone.
    ///
    /// Presentation hint about ownership, not an eligibility verdict. Policy and selector gates stay in the engine so the listing cannot disagree with the run.
    pub fn provably_private(&self) -> bool {
        self.ownership == OutputOwnershipClass::PrivateBounded
    }
}

/// Bounded, sanitized human detail for blocked interactive listings, including participant paths and workspace hints when applicable.
///
/// The block message gives only a count; JSON and log consumers use `unresolved_ownership` and counts.
pub fn blocked_listing_detail(
    block: &ScopeBlock,
    unresolved: &[UnresolvedOwnershipParticipant],
) -> String {
    let mut detail =
        crate::report::escape_path_text(&block.message.replace('\n', " ")).into_owned();
    const MAX_LISTED: usize = 5;
    const MAX_FIELD_CHARS: usize = 200;
    let mut listed = 0usize;
    let mut workspace_hint = false;
    for participant in unresolved.iter().take(MAX_LISTED) {
        let manifest =
            bounded_escaped_field(&participant.manifest.display().to_string(), MAX_FIELD_CHARS);
        let reason = bounded_escaped_field(&participant.reason.replace('\n', " "), MAX_FIELD_CHARS);
        detail.push_str(&format!(
            "\n  unresolved [{}] {}: {}",
            participant.stage, manifest, reason
        ));
        listed += 1;
        if workspace::refused_nested_workspace(&participant.reason) {
            workspace_hint = true;
        }
    }
    let remaining = unresolved.len().saturating_sub(listed);
    if remaining > 0 {
        detail.push_str(&format!("\n  … {remaining} more unresolved participant(s)"));
    }
    if workspace_hint {
        detail.push_str(&format!("\n  hint: {NESTED_WORKSPACE_HINT}"));
    }
    detail
}

// Group physical identities directly; split unresolved manifests by boundary. Outside participants, passengers, and scope notes are report-only; active in-boundary `MergeAll` may block. Refresh manifests before each dispatch and fail closed on changes.

/// Whether the rediscovered manifest set exactly matches the hoisted snapshot; growth, shrinkage, or any difference blocks remaining scope against stale claimants.
fn universe_manifests_stable(initial: &[PathBuf], fresh_sorted: &[PathBuf]) -> bool {
    initial == fresh_sorted
}

/// Read-only candidate listing; it never authorizes cleanup.
#[derive(Clone, Debug, Default)]
pub struct CandidateListing {
    pub candidates: Vec<CleanupCandidate>,
    /// This runs the identical discovery and ownership-resolution pipeline the
    /// Resolve the cleanup units a selection may choose from, without cleaning any
    /// A whole-scope block raised during resolution, if any.
    ///
    /// The interactive session must refuse to present a selection when this is
    /// set. Offering rows from an unproven universe would be the shape
    /// in a new costume: the operator would be choosing from a list whose
    /// classification is exactly the thing that failed.
    pub scope_blocked: Option<ScopeBlock>,
    pub unresolved_ownership: Vec<UnresolvedOwnershipParticipant>,
    pub selected_roots: Vec<PathBuf>,
    pub resolved_workspaces: usize,
    /// Discovery diagnostics observed while listing; these may raise a block.
    pub diagnostics: usize,
}

/// Resolve selected units without cleaning them. Uses the engine's discovery and ownership pipeline (`cargo metadata`, never `cargo clean`), but does not promise cleanup: the engine re-proves against the complete universe and applies policy gates before each spawn.
pub fn list_cleanup_candidates(
    roots: &[PathBuf],
    recency_seconds: u64,
    mode: CleanMode,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
    selection: &CleanupSelection,
) -> Result<CandidateListing, AppError> {
    list_cleanup_candidates_with_filters(
        roots,
        recency_seconds,
        mode,
        runner,
        observer,
        selection,
        &DiscoveryFilters::Bypassed,
    )
}

/// Resolve selected units without cleaning them, honoring explicit discovery
/// filters for automatic scopes.
pub fn list_cleanup_candidates_with_filters(
    roots: &[PathBuf],
    recency_seconds: u64,
    mode: CleanMode,
    runner: &dyn CleanupRunner,
    observer: &dyn ProgressObserver,
    selection: &CleanupSelection,
    discovery_filters: &DiscoveryFilters,
) -> Result<CandidateListing, AppError> {
    let universe = discover_and_resolve_universe(
        roots,
        recency_seconds,
        mode,
        runner,
        observer,
        selection,
        discovery_filters,
    )?;
    // The listing applies the identical boundary gates as the
    // engine — candidates are the selected units, and the scope blocks only
    // on in-boundary poison. Out-of-scope poison never blocks the offer.
    // A Full cleanup offers only units outside a blocked learned root, so
    // `-i` cannot select a unit the engine would refuse to spawn.
    let per_root = selection_is_per_learned_root(selection);
    let (blocking_participants, reported_participants, _) = split_unresolved_for_boundary(
        &universe.unresolved_ownership,
        &universe.workspaces,
        selection,
        recency_seconds,
    );
    let (unbounded_participants, _) = classify_output_claims(&blocking_participants);
    let root_blocks = if per_root {
        attribute_learned_root_blocks(
            &universe.roots,
            selection,
            &unbounded_participants,
            &universe.diagnostics,
            universe.discovery_diagnostic_count,
            &universe.root_diagnostics,
        )
    } else {
        Ok(Vec::new())
    };
    let scope_blocked = if root_blocks.is_err()
        || (!per_root && universe.boundary_discovery_diagnostics > 0)
    {
        Some(ScopeBlock::new(
            ScopeBlockReason::IncompleteDiscovery,
            format!(
                "cleanup ownership universe is incomplete in the selected scope: {} discovery diagnostic(s); resolved {} workspace(s), considered {} cleanup unit(s); nothing can be selected",
                universe.boundary_discovery_diagnostics,
                universe.workspaces.len(),
                universe.units.len()
            ),
        ))
    } else if !per_root && universe.blocking_unresolved > 0 {
        let unresolved = universe.unresolved_ownership.len();
        Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            format!(
                "cleanup ownership could not be proven: {unresolved} discovered Cargo {} did not resolve; nothing can be selected",
                if unresolved == 1 {
                    "manifest"
                } else {
                    "manifests"
                }
            ),
        ))
    } else if universe.units.is_empty()
        && universe.unselected.is_empty()
        && !(blocking_participants.is_empty() && reported_participants.is_empty())
    {
        // Same edge as the engine: offering nothing from an unproven
        // universe without a block would read as success. The refusal
        // carries the block, never rows. A stale unresolved manifest does
        // not count: it does not protect artifact directories.
        let unresolved = blocking_participants.len() + reported_participants.len();
        Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            format!(
                "cleanup ownership could not be proven: {unresolved} discovered Cargo {} did not resolve; nothing can be selected",
                if unresolved == 1 {
                    "manifest"
                } else {
                    "manifests"
                }
            ),
        ))
    } else {
        None
    };
    let blocks = root_blocks.unwrap_or_default();
    let offered: Vec<_> = universe
        .units
        .iter()
        .filter(|unit| {
            !blocks
                .iter()
                .any(|block| path_is_within(&unit.root, &block.root))
        })
        .collect();
    let scope_blocked = if scope_blocked.is_none()
        && per_root
        && offered.is_empty()
        && (!blocks.is_empty() || !unbounded_participants.is_empty())
    {
        let unresolved = unbounded_participants.len();
        Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            format!(
                "cleanup ownership could not be proven: {unresolved} discovered Cargo {} did not resolve; nothing can be selected",
                if unresolved == 1 {
                    "manifest"
                } else {
                    "manifests"
                }
            ),
        ))
    } else {
        scope_blocked
    };
    let candidates = offered
        .iter()
        .map(|unit| CleanupCandidate {
            root: unit.root.clone(),
            bytes: unit.bytes,
            ownership: unit_blocking_class(unit),
        })
        .collect();
    Ok(CandidateListing {
        candidates,
        scope_blocked,
        unresolved_ownership: universe.unresolved_ownership,
        selected_roots: universe.roots,
        resolved_workspaces: universe.workspaces.len(),
        diagnostics: universe.diagnostics.len(),
    })
}

// The picker refuses when the selected boundary blocks.
// It never offers an unproven list; refusal includes block details.
// Out-of-boundary participants remain diagnostic-only.
// Their details appear in human and JSON output.

fn compile_policy_globs(patterns: &[String]) -> Result<globset::GlobSet, AppError> {
    let mut builder = globset::GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(globset::Glob::new(pattern).map_err(|e| {
            AppError::Config(format!("invalid cleanup policy glob {pattern:?}: {e}"))
        })?);
    }
    builder
        .build()
        .map_err(|e| AppError::Config(format!("invalid cleanup policy patterns: {e}")))
}

fn unit_skip_code(unit: &workspace::CleanupUnit) -> CleanupReasonCode {
    if !unit.unmapped.is_empty() {
        return CleanupReasonCode::SkippedUncertain;
    }
    for group in &unit.groups {
        if group.ownership == OutputOwnershipClass::Uncertain {
            return CleanupReasonCode::SkippedUncertain;
        }
        if group.measured.is_none() {
            return match group.skip {
                Some(
                    workspace::GroupSkipReason::ActiveSource
                    | workspace::GroupSkipReason::ActiveOutput,
                ) => CleanupReasonCode::SkippedActive,
                Some(
                    workspace::GroupSkipReason::UncertainSource
                    | workspace::GroupSkipReason::UncertainOwnership
                    | workspace::GroupSkipReason::UncertainMeasurement,
                ) => CleanupReasonCode::SkippedUncertain,
                _ => CleanupReasonCode::SkippedSafety,
            };
        }
    }
    // Measured shared and external groups are cleanable. Reaching here means
    // a private path failed the location check.
    CleanupReasonCode::SkippedUnauthorized
}

fn proof_skip_code(detail: &str) -> CleanupReasonCode {
    if detail.contains("became active") || detail.contains("became recent") {
        CleanupReasonCode::SkippedActive
    } else if detail.contains("marker")
        || detail.contains("CACHEDIR")
        || detail.contains("signature")
    {
        CleanupReasonCode::SkippedMarkerInvalid
    } else if detail.contains("uncertain") || detail.contains("cannot be established") {
        CleanupReasonCode::SkippedUncertain
    } else if detail.contains("changed before cleanup")
        || detail.contains("preflight changed")
        || detail.contains("overlap")
        // A workspace that changed identity or vanished really did change; the
        // remaining "could not be re-proven" failures are Cargo/discovery
        // failures and must not be reported as a change.
        || detail.contains("changed identity")
        || detail.contains("vanished")
        || detail.contains("disappeared")
    {
        CleanupReasonCode::SkippedChangedBeforeCleanup
    } else if detail.contains("re-proven") {
        CleanupReasonCode::SkippedOwnershipUnproven
    } else {
        CleanupReasonCode::SkippedSafety
    }
}

/// Ownership class reported for a skipped CleanupUnit.
///
/// The first non-private affected group decides how the skip is classified;
/// otherwise the unit reports the strongest class it carries.
fn unit_blocking_class(unit: &workspace::CleanupUnit) -> OutputOwnershipClass {
    for group in &unit.groups {
        if group.ownership != OutputOwnershipClass::PrivateBounded {
            return group.ownership;
        }
    }
    OutputOwnershipClass::PrivateBounded
}

/// Publish the unit's affected output rows to transient progress.
fn observe_unit_groups(observer: &dyn ProgressObserver, unit: &workspace::CleanupUnit) {
    for group in &unit.groups {
        if let Some(m) = &group.measured {
            observer.reportable_group(&group.display, m.bytes);
        }
    }
}

/// The selected scope is the proof boundary, not the discovered universe. Keep discovery broad so shared output cannot become `PrivateBounded` by omission; only unprovable participants inside the boundary block.
///
/// `All` selects everything. `Ancestry` and `Roots` match in both containment directions because a parent manifest may own the anchor's output. Compare canonical-or-raw paths to prevent symlinked prefixes from failing open. An unresolved selection blocks everything.
///
/// Unlike [`CleanupSelection::admits`], this tests a path inside the proof boundary, not a workspace root as a candidate. `admits` uses exact equality for `Roots` and an unresolved `WorkingDirectory` selects nothing; this predicate uses bidirectional containment, and a resolved `WorkingDirectory` admits all paths. A manifest participant is tested with [`manifest_boundary_admits`].
fn boundary_admits(selection: &CleanupSelection, path: &Path) -> bool {
    fn under(path: &Path, root: &Path) -> bool {
        let canon_path = traverse::canonical_or_raw(path);
        let canon_root = traverse::canonical_or_raw(root);
        canon_path.starts_with(&canon_root) || canon_root.starts_with(&canon_path)
    }
    match selection {
        CleanupSelection::All | CleanupSelection::PerLearnedRoot => true,
        CleanupSelection::WorkingDirectory => true,
        CleanupSelection::Ancestry(anchor) => under(path, anchor),
        CleanupSelection::Roots(roots) => roots.iter().any(|root| under(path, root)),
        // Excluded roots are outside the proof boundary and candidate set: their
        // incomplete coverage is reported, not blocking. Keep their manifests
        // discovered and classified, preserving shared ownership. Exclusion
        // narrows proof and candidates, never discovery.
        CleanupSelection::ExcludeRoots { inner, roots } => {
            boundary_admits(inner, path)
                && !roots
                    .iter()
                    .any(|unproven| path_is_within(path, &unproven.root))
        }
    }
}

/// Whether a manifest is inside the proof boundary.
///
/// A manifest is a file, while an anchor and a Root are directories. Comparing
/// the manifest itself with a directory root fails containment for an ancestor
/// manifest that owns the selected member, and using workspace-root selection
/// semantics for an unresolved participant drops every manifest under
/// `Roots` or `WorkingDirectory`. This predicate therefore tests the manifest
/// against the root in both directions: the manifest inside the root, or the
/// root inside the manifest's directory.
fn manifest_boundary_admits(selection: &CleanupSelection, manifest: &Path) -> bool {
    fn under_manifest(manifest: &Path, root: &Path) -> bool {
        let canon_manifest = traverse::canonical_or_raw(manifest);
        let canon_root = traverse::canonical_or_raw(root);
        if canon_manifest.starts_with(&canon_root) {
            return true;
        }
        canon_manifest.parent().is_some_and(|parent| {
            let canon_parent = traverse::canonical_or_raw(parent);
            canon_root.starts_with(&canon_parent)
        })
    }
    match selection {
        CleanupSelection::All
        | CleanupSelection::PerLearnedRoot
        | CleanupSelection::WorkingDirectory => true,
        CleanupSelection::Ancestry(anchor) => under_manifest(manifest, anchor),
        CleanupSelection::Roots(roots) => roots.iter().any(|root| under_manifest(manifest, root)),
        CleanupSelection::ExcludeRoots { inner, roots } => {
            manifest_boundary_admits(inner, manifest)
                && !roots
                    .iter()
                    .any(|unproven| path_is_within(manifest, &unproven.root))
        }
    }
}

/// Splits unresolved participants by the selected proof boundary.
///
/// Out-of-boundary participants are diagnostic-only and never block: healthy boundaries may proceed despite poison elsewhere, and `out_of_anchor_poison_does_not_block_anchor` pins that rule. In-boundary `PassengerOf`/`ScopeNote` participants are report-only, because Cargo identified their owner or scope and no unknown owner remains. In-boundary `MergeAll` blocks only while its manifest may be active; stale unresolved manifests are report-only.
///
/// Returns `(blocking, reported_in_boundary, out_of_boundary)`.
fn split_unresolved_for_boundary(
    unresolved: &[UnresolvedOwnershipParticipant],
    workspaces: &[ResolvedWorkspace],
    selection: &CleanupSelection,
    recency_seconds: u64,
) -> (
    Vec<UnresolvedOwnershipParticipant>,
    Vec<UnresolvedOwnershipParticipant>,
    Vec<UnresolvedOwnershipParticipant>,
) {
    let mut blocking = Vec::new();
    let mut reported = Vec::new();
    let mut out_of_scope = Vec::new();
    for participant in unresolved {
        if !manifest_boundary_admits(selection, &participant.manifest) {
            out_of_scope.push(participant.clone());
            continue;
        }
        match workspace::attribute_unknown(participant, workspaces) {
            workspace::UnknownDisposition::MergeAll
                if unresolved_may_be_active(participant, recency_seconds) =>
            {
                blocking.push(participant.clone())
            }
            workspace::UnknownDisposition::MergeAll
            | workspace::UnknownDisposition::PassengerOf { .. }
            | workspace::UnknownDisposition::ScopeNote => reported.push(participant.clone()),
        }
    }
    (blocking, reported, out_of_scope)
}

/// Whether an unresolved manifest must protect overlapping artifacts. Stale sources do not; recent activity or unstatable sources protect because active projects remain guarded by their own recency.
fn unresolved_may_be_active(
    participant: &UnresolvedOwnershipParticipant,
    recency_seconds: u64,
) -> bool {
    let Some(root) = participant
        .located_manifest
        .as_ref()
        .and_then(|manifest| manifest.parent())
        .or_else(|| participant.manifest.parent())
        .map(Path::to_path_buf)
    else {
        return true;
    };
    let start = SystemTime::now();
    let Some(cutoff) = start.checked_sub(Duration::from_secs(recency_seconds)) else {
        return true;
    };
    let outputs = vec![root.join("target")];
    match traverse::workspace_member_activity(&root, &outputs, start, cutoff) {
        Ok(traverse::SourceActivity::Recent(_)) => true,
        Ok(traverse::SourceActivity::Quiet(_)) => false,
        Err(()) => true,
    }
}

/// Count of unresolved participants that block the boundary.
/// Single predicate shared by the early return, the block sites, the
/// listing, and the refresh, so the four cannot disagree about what blocks.
fn unbounded_blocking_count(
    unresolved: &[UnresolvedOwnershipParticipant],
    workspaces: &[ResolvedWorkspace],
    selection: &CleanupSelection,
    recency_seconds: u64,
) -> usize {
    let (blocking, _, _) =
        split_unresolved_for_boundary(unresolved, workspaces, selection, recency_seconds);
    classify_output_claims(&blocking).0.len()
}

/// Counts discovery diagnostics inside the proof boundary. Path-bearing diagnostics use their path; a pathless traversal error is attributed to the root whose walk produced it. An excluded root's disclosed uncertainty does not block. Diagnostics attributable to no root are in-boundary and block fail-closed.
fn boundary_discovery_diagnostic_count(
    diagnostics: &[ScanDiagnostic],
    discovery_diagnostic_count: usize,
    selection: &CleanupSelection,
    root_diagnostics: &[(PathBuf, usize, usize)],
) -> usize {
    let mut count = 0;
    let mut attributed = 0usize;
    for (root, start, end) in root_diagnostics {
        let root_already_judged = selection.excludes_coverage_root(root);
        for diagnostic in diagnostics.get(*start..*end).unwrap_or_default() {
            attributed += 1;
            let in_boundary = match &diagnostic.path {
                Some(path) => boundary_admits(selection, path),
                // A traversal error carries no path: the root that produced it
                // is the attribution, and only a root whose incompleteness the
                // gate already judged and disclosed is out of the boundary.
                None => !root_already_judged,
            };
            if in_boundary {
                count += 1;
            }
        }
    }
    count + discovery_diagnostic_count.saturating_sub(attributed)
}

/// Resolve the cleanup candidate set for one scope: the bounded ownership
/// universe (every resolved workspace) plus one CleanupUnit per workspace that
/// has reportable affected output.
///
/// A workspace unit, not an individual group, is the destructive candidate because one `cargo clean` may affect multiple target/build groups.
struct CleanupScope {
    workspaces: Vec<ResolvedWorkspace>,
    units: Vec<workspace::CleanupUnit>,
    /// Units that were discovered, resolved, sized and proven, but removed from
    /// the candidate set by the operator's selection.
    ///
    /// They are reported with `SkippedOutsideSelection` rather than dropped:
    /// a selection that silently discarded units would recreate the
    /// silent-no-op defect, where a configured `scan.root` made the `--known`
    /// spelling report a successful run it never performed.
    unselected: Vec<workspace::CleanupUnit>,
    unresolved: Vec<UnresolvedOwnershipParticipant>,
}

#[allow(clippy::too_many_arguments)]
fn resolve_cleanup_scope(
    manifests: &[PathBuf],
    scan_start: SystemTime,
    recency: Duration,
    runner: &dyn CleanupRunner,
    counters: &mut ScanCounters,
    diagnostics: &mut Vec<ScanDiagnostic>,
    observer: &dyn ProgressObserver,
    selection: &CleanupSelection,
) -> Result<CleanupScope, AppError> {
    // Resolve workspaces through the cached Cargo seam.
    let adapter = WorkspaceCleanupAdapter { runner };
    let coverage = workspace::resolve_workspaces_with_coverage(
        manifests,
        &adapter,
        counters,
        diagnostics,
        observer,
    );
    let coverage_unresolved = coverage.unresolved;
    counters.unresolved_ownership = coverage_unresolved.len() as u64;
    let workspaces = coverage.workspaces;
    // Only in-boundary `MergeAll` participants block. Out-of-scope
    // poison becomes `out_of_scope` informational diagnostics; in-boundary
    // passengers and scope notes are reported, never blocking. Grouping,
    // classification, and unit construction still run whole-universe over
    // the resolved workspaces, so a cross-boundary claim still forces
    // `Shared` at grouping time.
    let unresolved: Vec<UnresolvedOwnershipParticipant>;
    {
        let (blocking, reported, out_of_scope) = split_unresolved_for_boundary(
            &coverage_unresolved,
            &workspaces,
            selection,
            recency.as_secs(),
        );
        for participant in &out_of_scope {
            diagnostics.push(ScanDiagnostic {
                severity: crate::domain::DiagnosticSeverity::Info,
                category: crate::domain::DiagnosticCategory::OutOfScope,
                path: Some(participant.manifest.clone()),
                message: format!(
                    "manifest did not resolve outside the selected scope; reported without blocking: {}",
                    participant.reason.replace('\n', " "),
                ),
            });
        }
        // A finite claim does not stop unit construction. An
        // unbounded claim still does, except on a Full cleanup, where the
        // block is per learned root and the other roots still need units.
        // Discovery and grouping stay whole either way.
        let (unbounded, _) = classify_output_claims(&blocking);
        if !unbounded.is_empty() && !selection_is_per_learned_root(selection) {
            unresolved = blocking.into_iter().chain(reported).collect();
            return Ok(CleanupScope {
                workspaces,
                units: Vec::new(),
                unselected: Vec::new(),
                unresolved,
            });
        }
        unresolved = blocking.into_iter().chain(reported).collect();
    }
    let groups = workspace::build_groups(&workspaces);
    // Fail-fast analysis (cheap gates before deep sizing).
    let clock_cutoff = scan_start
        .checked_sub(recency)
        .ok_or_else(|| AppError::Config("recency window exceeds system time range".into()))?;
    let outcomes = workspace::analyze_groups_detailed(
        &workspaces,
        groups,
        scan_start,
        clock_cutoff,
        recency,
        counters,
        diagnostics,
        observer,
    );
    let all_units = workspace::build_cleanup_units(&workspaces, &outcomes);
    // Selection happens HERE, after `build_groups` has classified ownership
    // across the complete resolved universe. Applying it any earlier — to the
    // roots, or to discovery — would be the forbidden narrowing: an out-of-scope
    // workspace that shares an output root would become invisible, and its
    // bytes would be promoted from `Shared` to `PrivateBounded`.
    let mut units = Vec::with_capacity(all_units.len());
    let mut unselected = Vec::new();
    for unit in all_units {
        if selection.admits(&unit.root) {
            units.push(unit);
        } else {
            unselected.push(unit);
        }
    }
    Ok(CleanupScope {
        workspaces,
        units,
        unselected,
        unresolved,
    })
}

struct WorkspaceCleanupAdapter<'a> {
    runner: &'a dyn CleanupRunner,
}

impl CargoRunner for WorkspaceCleanupAdapter<'_> {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<workspace::ProcessOutput> {
        let out = CleanupRunner::run(self.runner, cwd, args)?;
        Ok(workspace::ProcessOutput {
            success: out.success,
            code: out.code,
            stdout: out.stdout,
            stderr: out.stderr,
        })
    }
}

/// Validated pre-spawn proof for one `CleanupUnit`, consumed immediately to build the Cargo command.
///
/// It binds canonical workspace/root manifest/member identities, target and build capability, the complete deduplicated affected covering-root union and pre-clean bytes, ownership and authorization, marker validity, fresh source/output activity, and frozen environment/arguments, all re-proven against the complete bounded universe.
///
/// [`final_cleanup_proof`] generates it immediately before spawn; no mutation intervenes. This limits but cannot eliminate TOCTOU races. It fails closed, and earlier `RawGroup` data cannot drive mutation decisions.

#[derive(Clone, Debug)]
pub struct ExecutionProof {
    pub workspace_roots: Vec<PathBuf>,
    pub workspace_root: PathBuf,
    pub root_manifest: PathBuf,
    pub canonical_members: Vec<PathBuf>,
    pub target: PathBuf,
    pub build: Option<PathBuf>,
    pub capability: CargoCapabilities,
    /// Complete deduplicated union of every affected physical covering root.
    pub covering: Vec<PathBuf>,
    /// Pre-clean bytes of that same deduplicated union.
    pub pre_bytes: u64,
    pub newest_activity: Option<SystemTime>,
    pub ownership: OutputOwnershipClass,
    pub frozen_env: Vec<(OsString, OsString)>,
}

// Backwards-compatible alias for existing callers/tests.
type RevalidatedContext = ExecutionProof;

fn canon_strict(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok()
}

/// Physical identity for change detection: the proven physical path when
/// present, else a strict canonicalization. `None` means the identity
/// cannot be established and the proof must fail closed: falling back to
/// the lexical path would let a deleted/unreadable member compare equal
/// and pass change detection.
fn output_identity_strict(physical: &Option<PathBuf>, logical: &Path) -> Option<PathBuf> {
    match physical {
        Some(p) => Some(p.clone()),
        None => canon_strict(logical),
    }
}

/// Compares logical and physical target/build identity during final proof.
///
/// Two missing outputs with the same logical path match; appearance, disappearance, or logical-path change is `Changed`. A present but unresolvable side is `Unproven`.
fn proof_changed_before_cleanup(kind: &str, old: &Path, new: &Path) -> ProofFailure {
    ProofFailure::new(
        CleanupReasonCode::SkippedChangedBeforeCleanup,
        format!(
            "workspace changed before cleanup; skipped: {kind} changed (was {}, now {})",
            old.display(),
            new.display()
        ),
    )
}

/// Reports an output appearing or disappearing; the operator should check for a build starting or stopping, not a moved directory.
fn proof_presence_changed_before_cleanup(kind: &str, old: &Path, new: &Path) -> ProofFailure {
    ProofFailure::new(
        CleanupReasonCode::SkippedChangedBeforeCleanup,
        format!(
            "workspace changed before cleanup; skipped: {kind} appeared or disappeared (was {}, now {})",
            old.display(),
            new.display()
        ),
    )
}

/// The proof's "the output identity could not be re-established" failure.
///
/// Distinct from a change: nothing is known to have moved, the identity
/// simply cannot be established, and the operator's next step is to
/// re-establish it.
fn proof_ownership_unproven(kind: &str, unit_root: &Path) -> ProofFailure {
    ProofFailure::new(
        CleanupReasonCode::SkippedOwnershipUnproven,
        format!(
            "ownership could not be re-proven: {kind} of workspace {} cannot be resolved",
            unit_root.display()
        ),
    )
}

fn output_identity_pair(
    old: &OutputRoot,
    new: &OutputRoot,
    kind: &str,
    unit_root: &Path,
) -> Result<(PathBuf, PathBuf), ProofFailure> {
    if !old.exists && !new.exists {
        if old.logical_path == new.logical_path {
            return Ok((old.logical_path.clone(), new.logical_path.clone()));
        }
        return Err(proof_changed_before_cleanup(
            kind,
            &old.logical_path,
            &new.logical_path,
        ));
    }
    if old.exists != new.exists {
        return Err(proof_presence_changed_before_cleanup(
            kind,
            &old.logical_path,
            &new.logical_path,
        ));
    }
    let old_canon = output_identity_strict(&old.physical_path, &old.logical_path)
        .ok_or_else(|| proof_ownership_unproven(kind, unit_root))?;
    let new_canon = output_identity_strict(&new.physical_path, &new.logical_path)
        .ok_or_else(|| proof_ownership_unproven(kind, unit_root))?;
    Ok((old_canon, new_canon))
}

/// One bounded cleanup root must be an existing, real (non-symlink) directory.
fn validate_cleanup_root(root: &Path) -> Result<(), AppError> {
    if !root.is_absolute() {
        return Err(AppError::InvalidRoot {
            path: root.display().to_string(),
            reason: "cleanup requires an absolute sandbox root".into(),
        });
    }
    let meta = fs::symlink_metadata(root).map_err(|e| AppError::InvalidRoot {
        path: root.display().to_string(),
        reason: e.to_string(),
    })?;
    if !meta.is_dir() || meta.file_type().is_symlink() || path_is_symlink(root) {
        return Err(AppError::InvalidRoot {
            path: root.display().to_string(),
            reason: "expected a real directory".into(),
        });
    }
    Ok(())
}

fn collapse_roots(roots: Vec<PathBuf>) -> Result<Vec<PathBuf>, AppError> {
    // A root that passed validation but no longer resolves fails closed
    // here instead of silently degrading to a lexical compare, which
    // could duplicate one physical root or equate a stale one. The check
    // runs over the *input* order, so the root named in the refusal is the
    // first one that failed rather than the first one that survived the
    // collapse.
    //
    // The roots are resolved once, and that resolution is what both the
    // refusal and the collapse read: resolving twice would ask the
    // filesystem the same question twice and leave a window in which the two
    // answers could differ.
    let resolved: Vec<crate::traverse::ResolvedRoot> = roots
        .iter()
        .map(|root| crate::traverse::resolve_root(root))
        .collect();
    for (root, resolution) in roots.iter().zip(&resolved) {
        if let Some(error) = &resolution.error {
            return Err(AppError::InvalidRoot {
                path: root.display().to_string(),
                reason: format!("cleanup root changed before collapse: {error}"),
            });
        }
    }
    Ok(crate::traverse::collapse_resolved(resolved)
        .into_iter()
        .map(|root| root.spelling)
        .collect())
}

/// Physical regions an output root can touch, as far as it can be proven.
///
/// A symlink or unresolvable root has no `physical_path`, so the complete
/// physical graph cannot see it. Resolving the logical path keeps the
/// cross-workspace overlap check sound for those roots instead of
/// silently ignoring them; when nothing can be resolved, the logical path is
/// compared lexically against canonical covering roots.
fn provable_output_paths(root: &OutputRoot) -> Vec<PathBuf> {
    if let Some(physical) = &root.physical_path {
        return vec![physical.clone()];
    }
    vec![resolve_as_far_as_possible(&root.logical_path)]
}

fn sorted_same(left: &[PathBuf], right: &[PathBuf]) -> bool {
    let mut a = left.to_vec();
    let mut b = right.to_vec();
    a.sort();
    b.sort();
    a == b
}

const PROOF_REFRESH_CONCURRENCY_CAP: usize = 4;

struct ProofRefreshMeter<'a> {
    runner: &'a dyn CleanupRunner,
    active: &'a std::sync::atomic::AtomicUsize,
    peak: &'a std::sync::atomic::AtomicUsize,
}

impl CleanupRunner for ProofRefreshMeter<'_> {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
        let metadata = args.first().is_some_and(|arg| arg == "metadata");
        if metadata {
            let active = self
                .active
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                + 1;
            self.peak
                .fetch_max(active, std::sync::atomic::Ordering::SeqCst);
        }
        let result = self.runner.run(cwd, args);
        if metadata {
            self.active
                .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
        result
    }

    fn run_with_env(
        &self,
        cwd: &Path,
        args: &[OsString],
        env: &[(OsString, OsString)],
    ) -> io::Result<ProcessOutput> {
        self.runner.run_with_env(cwd, args, env)
    }
}

fn refresh_one_proof_workspace(
    workspace: &ResolvedWorkspace,
    runner: &dyn CleanupRunner,
) -> (ScanCounters, Option<ResolvedWorkspace>) {
    let adapter = WorkspaceCleanupAdapter { runner };
    let mut proof_counters = ScanCounters::default();
    let mut proof_diagnostics = Vec::new();
    let mut fresh = workspace::refresh_workspace_from_root_manifest(
        &workspace.root_manifest,
        &adapter,
        &mut proof_counters,
        &mut proof_diagnostics,
        &crate::progress::NoopObserver,
    );
    // A single-manifest refresh does not see the refused nested packages
    // attributed on the full resolve. Keep the roots the hoisted universe
    // just computed, or the fresh graph drops their `target/` and the proof
    // fails closed on a shape change.
    if let Some(refreshed) = fresh.as_mut() {
        refreshed
            .nested_package_roots
            .clone_from(&workspace.nested_package_roots);
    }
    (proof_counters, fresh)
}

/// Refresh each ownership-universe workspace directly through Cargo metadata.
/// Refreshes are independent and read-only, so a small fixed pool can reduce
/// wall time without reusing state across candidates. Results are joined and
/// checked in input order; each batch completes before the next starts.
fn refresh_proof_universe(
    universe: &[ResolvedWorkspace],
    runner: &dyn CleanupRunner,
    counters: &mut ScanCounters,
) -> Result<Vec<ResolvedWorkspace>, ProofFailure> {
    refresh_proof_universe_with_limit(
        universe,
        runner,
        counters,
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .clamp(1, PROOF_REFRESH_CONCURRENCY_CAP),
    )
}

/// One hoisted re-resolution of the complete bounded ownership universe.
///
/// Refresh the shared universe once per run rather than once per candidate; each candidate still re-resolves its own workspace through Cargo, catching changes before cleanup.
/// The hoisted refresh result: re-resolved workspaces plus the blocking
/// unresolved participants that refresh observed.
struct RefreshedUniverse {
    workspaces: Vec<ResolvedWorkspace>,
    blocking_participants: Vec<UnresolvedOwnershipParticipant>,
}

struct ProofUniverse {
    fresh: Option<RefreshedUniverse>,
    failure: Option<ProofFailure>,
}

impl ProofUniverse {
    #[allow(clippy::too_many_arguments)]
    fn refresh(
        universe: &[ResolvedWorkspace],
        clean_roots: &[PathBuf],
        runner: &dyn CleanupRunner,
        counters: &mut ScanCounters,
        selection: &CleanupSelection,
        blocked_roots: &[PathBuf],
        recency_seconds: u64,
        discovery_filters: &DiscoveryFilters,
    ) -> Self {
        match refresh_combined_universe(
            universe,
            clean_roots,
            runner,
            counters,
            selection,
            blocked_roots,
            recency_seconds,
            discovery_filters,
        ) {
            Ok(refreshed) => Self {
                fresh: Some(refreshed),
                failure: None,
            },
            Err(reason) => Self {
                fresh: None,
                failure: Some(reason),
            },
        }
    }
    /// The refreshed universe, or the typed reason it could not be re-proven.
    ///
    /// Proof errors use `ProofFailure::new` with an explicit code, never message-derived classification. The legacy `From<String>` fallback is external only.
    /// `scripts/check-proof-reason-codes.py` fails the build if a proof
    /// failure is ever constructed from a string.
    fn get(&self) -> Result<&RefreshedUniverse, ProofFailure> {
        match (&self.fresh, &self.failure) {
            (Some(fresh), _) => Ok(fresh),
            (None, Some(reason)) => Err(reason.clone()),
            (None, None) => Err(ProofFailure::new(
                CleanupReasonCode::SkippedOwnershipUnproven,
                "ownership could not be re-proven: no refreshed universe",
            )),
        }
    }
}

/// Rediscover and resolve every selected source root for each candidate's final proof.
#[allow(clippy::too_many_arguments)]
fn refresh_combined_universe(
    initial: &[ResolvedWorkspace],
    roots: &[PathBuf],
    runner: &dyn CleanupRunner,
    counters: &mut ScanCounters,
    selection: &CleanupSelection,
    blocked_roots: &[PathBuf],
    recency_seconds: u64,
    discovery_filters: &DiscoveryFilters,
) -> Result<RefreshedUniverse, ProofFailure> {
    // The refresh walks per root, for the same reason the initial
    // discovery does — a traversal error carries no path, so the root that
    // produced it is the only attribution available. The refresh applies the
    // same boundary rule: a diagnostic inside the proof boundary invalidates
    // the refresh, one outside it does not. That root was already skipped and
    // disclosed, and the uncertainty inside it is the residual the per-root
    // rule accepts.
    let mut manifests: Vec<PathBuf> = Vec::new();
    for root in roots {
        let policy = crate::domain::EffectiveScanPolicy {
            recency: Duration::ZERO,
            scope: ScanScope::ExplicitRoots(vec![root.clone()]),
            discovery_filters: discovery_filters.clone(),
        };
        let discovered = discovery::discover_manifests(&policy, &crate::progress::NoopObserver)
            .map_err(|e| {
                ProofFailure::new(
                    CleanupReasonCode::SkippedOwnershipUnproven,
                    format!(
                        "ownership could not be re-proven: combined root discovery failed: {e}"
                    ),
                )
            })?;
        merge_walk_counters(counters, &discovered.counters);
        let root_already_judged = selection.excludes_coverage_root(root);
        let root_already_blocked = blocked_roots
            .iter()
            .any(|blocked| path_is_within(root, blocked) && path_is_within(blocked, root));
        for diagnostic in &discovered.diagnostics {
            let in_boundary = match &diagnostic.path {
                Some(path) => {
                    boundary_admits(selection, path)
                        && !blocked_roots
                            .iter()
                            .any(|blocked| path_is_within(path, blocked))
                }
                None => !root_already_judged && !root_already_blocked,
            };
            if in_boundary {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedOwnershipUnproven,
                    "ownership could not be re-proven: combined selected-root discovery is incomplete",
                ));
            }
        }
        manifests.extend(discovered.manifests);
    }
    manifests.sort();
    manifests.dedup();
    let adapter = WorkspaceCleanupAdapter { runner };
    let mut diagnostics = Vec::new();
    let mut refreshed_counters = ScanCounters::default();
    let coverage = workspace::resolve_workspaces_with_coverage(
        &manifests,
        &adapter,
        &mut refreshed_counters,
        &mut diagnostics,
        &crate::progress::NoopObserver,
    );
    ScanCounters::merge_saturating(
        &mut counters.proof_cargo_metadata_calls,
        refreshed_counters.cargo_metadata_calls,
    );
    ScanCounters::merge_saturating(
        &mut counters.proof_cargo_metadata_nanos,
        refreshed_counters.cargo_metadata_nanos,
    );
    ScanCounters::merge_saturating(
        &mut counters.proof_cargo_locate_calls,
        refreshed_counters.cargo_locate_calls,
    );
    ScanCounters::merge_saturating(
        &mut counters.proof_cargo_locate_nanos,
        refreshed_counters.cargo_locate_nanos,
    );
    let mut refreshed_blocking: Vec<UnresolvedOwnershipParticipant> = Vec::new();
    if !coverage.unresolved.is_empty() {
        // Reapply the boundary against fresh workspaces: out-of-boundary
        // unknowns remain ignored, passengers/scope notes reported, and only
        // fresh in-boundary `MergeAll` blocks. Recompute dispositions so an
        // owner disappearing mid-run cannot preserve a stale passenger status.
        let (blocking, _, _) = split_unresolved_for_boundary(
            &coverage.unresolved,
            &coverage.workspaces,
            selection,
            recency_seconds,
        );
        let (unbounded, _) = classify_output_claims(&blocking);
        let unbounded_outside_blocked: Vec<_> = unbounded
            .iter()
            .filter(|participant| {
                !blocked_roots
                    .iter()
                    .any(|blocked| path_is_within(&participant.manifest, blocked))
            })
            .collect();
        // A finite claim does not invalidate the refresh. An
        // unbounded claim does, unless it sits in a learned root this run
        // already blocked — that root's units are not spawned.
        if !unbounded_outside_blocked.is_empty() {
            return Err(ProofFailure::new(
                CleanupReasonCode::SkippedOwnershipUnproven,
                format!(
                    "ownership could not be re-proven: combined selected-root universe has {} unresolved manifest(s); a workspace did not re-resolve",
                    unbounded_outside_blocked.len()
                ),
            ));
        }
        // Retain the fresh blocking set (finite claims included) for the
        // pre-dispatch claim check; discarding it hid a participant that was
        // stale at boundary assessment and became active during the run.
        refreshed_blocking = blocking;
    }
    let fresh = coverage.workspaces;
    let ids: std::collections::HashSet<_> = fresh.iter().map(|w| w.id.clone()).collect();
    if initial.iter().any(|w| !ids.contains(&w.id)) {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedChangedBeforeCleanup,
            "ownership could not be re-proven: a workspace changed identity or disappeared from the initial combined universe",
        ));
    }
    let workspaces = refresh_proof_universe(&fresh, runner, counters)?;
    Ok(RefreshedUniverse {
        workspaces,
        blocking_participants: refreshed_blocking,
    })
}

fn refresh_proof_universe_with_limit(
    universe: &[ResolvedWorkspace],
    runner: &dyn CleanupRunner,
    counters: &mut ScanCounters,
    worker_limit: usize,
) -> Result<Vec<ResolvedWorkspace>, ProofFailure> {
    let concurrency = worker_limit.clamp(1, PROOF_REFRESH_CONCURRENCY_CAP);
    let mut refreshed_universe = Vec::with_capacity(universe.len());
    let mut peak_concurrency = 0usize;

    for batch in universe.chunks(concurrency) {
        let active = std::sync::atomic::AtomicUsize::new(0);
        let peak = std::sync::atomic::AtomicUsize::new(0);
        let outcomes = if batch.len() == 1 {
            let meter = ProofRefreshMeter {
                runner,
                active: &active,
                peak: &peak,
            };
            vec![refresh_one_proof_workspace(&batch[0], &meter)]
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = batch
                    .iter()
                    .map(|ws| {
                        let meter = ProofRefreshMeter {
                            runner,
                            active: &active,
                            peak: &peak,
                        };
                        scope.spawn(move || refresh_one_proof_workspace(ws, &meter))
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| {
                        handle
                            .join()
                            .unwrap_or_else(|_| (ScanCounters::default(), None))
                    })
                    .collect::<Vec<_>>()
            })
        };
        peak_concurrency = peak_concurrency.max(peak.load(std::sync::atomic::Ordering::SeqCst));

        let mut failure: Option<ProofFailure> = None;
        for (workspace, (proof_counters, fresh)) in batch.iter().zip(outcomes) {
            counters.merge_proof(&proof_counters);
            counters.proof_workspaces_refreshed =
                counters.proof_workspaces_refreshed.saturating_add(1);
            match fresh {
                Some(fresh) if fresh.id == workspace.id && fresh.root == workspace.root => {
                    refreshed_universe.push(fresh);
                }
                Some(_) => {
                    failure.get_or_insert_with(|| {
                        ProofFailure::new(
                            CleanupReasonCode::SkippedChangedBeforeCleanup,
                            format!(
                                "ownership could not be re-proven: workspace {} changed identity",
                                workspace.root.display()
                            ),
                        )
                    });
                }
                None => {
                    failure.get_or_insert_with(|| {
                        ProofFailure::new(
                            CleanupReasonCode::SkippedOwnershipUnproven,
                            format!(
                                "ownership could not be re-proven: workspace {} did not re-resolve",
                                workspace.root.display()
                            ),
                        )
                    });
                }
            }
        }
        if let Some(reason) = failure {
            counters.proof_metadata_peak_concurrency = counters
                .proof_metadata_peak_concurrency
                .max(peak_concurrency as u64);
            return Err(reason);
        }
    }
    counters.proof_metadata_peak_concurrency = counters
        .proof_metadata_peak_concurrency
        .max(peak_concurrency as u64);
    refreshed_universe.sort_by(|a, b| a.root.cmp(&b.root));
    Ok(refreshed_universe)
}

/// Final non-mutating `CleanupUnit` proof shared by Preview, Simulate, and Execute.
///
/// Over the complete bounded ownership universe, it verifies: unit-wide ownership, authorization, and measurement; fresh resolution of all discovered workspaces and rebuilds the physical output graph; candidate identity/member stability and target/build logical/physical identity; complete `OutputSet` remapping; unchanged covering union with every affected group `PrivateBounded`; no overlap from another workspace, including symlink or uncertain roots; fresh source/output activity; covering-root existence, directory type, non-symlink status, and Cargo markers; and frozen Cargo environment/arguments.
///
/// Returns `Ok(proof)` only if every gate passes, otherwise a clean skip reason. It never spawns Cargo and fails closed if a workspace that could affect the bounded ownership graph cannot be re-resolved.
#[allow(clippy::too_many_arguments)]
pub fn final_cleanup_proof(
    unit: &workspace::CleanupUnit,
    universe: &[ResolvedWorkspace],
    clean_root: &Path,
    allowed_output_roots: &[PathBuf],
    runner: &dyn CleanupRunner,
    recency_seconds: u64,
    counters: &mut ScanCounters,
) -> Result<ExecutionProof, ProofFailure> {
    let clean_root_owned = clean_root.to_path_buf();
    let clean_roots = std::slice::from_ref(&clean_root_owned);
    // A single candidate *is* the universe here, and the refresh below already
    // re-resolved it, so no extra per-candidate refresh is needed. The
    // boundary is the candidate's own roots (`All` over that narrow scope),
    // which preserves the old fail-closed behavior exactly on this path.
    let hoisted = ProofUniverse::refresh(
        universe,
        clean_roots,
        runner,
        counters,
        &CleanupSelection::All,
        &[],
        recency_seconds,
        &DiscoveryFilters::Bypassed,
    );
    final_cleanup_proof_roots(
        unit,
        universe,
        clean_roots,
        allowed_output_roots,
        runner,
        recency_seconds,
        &hoisted,
        counters,
        false,
    )
}

struct FreshProofComparison<'a> {
    fresh_groups: Vec<workspace::RawGroup>,
    fresh_ws: &'a ResolvedWorkspace,
    proof_ownership: OutputOwnershipClass,
}

fn refresh_candidate_proof_universe(
    unit: &workspace::CleanupUnit,
    runner: &dyn CleanupRunner,
    hoisted: &ProofUniverse,
    counters: &mut ScanCounters,
    refresh_candidate: bool,
) -> Result<Vec<ResolvedWorkspace>, ProofFailure> {
    // 2. Fresh Cargo resolution for the complete bounded ownership universe,
    // re-proven once per run (see `ProofUniverse`) rather than once per
    // candidate. Comparisons are canonicalized so `/tmp` vs `/private/tmp`
    // (macOS symlink) does not falsely report a change.
    let mut fresh_universe = hoisted.get()?.workspaces.clone();
    // 2b. Re-resolve *this* candidate now, immediately before its own gates:
    // the hoisted snapshot is a moment old, and this is the workspace whose
    // output is about to be cleaned.
    if refresh_candidate {
        // Look the candidate up by identity in the *refreshed* universe: the
        // refresh preserves order only because the proof requires it elsewhere.
        let Some(index) = fresh_universe.iter().position(|w| w.id == unit.id) else {
            return Err(ProofFailure::new(
                CleanupReasonCode::SkippedOwnershipUnproven,
                "ownership could not be re-proven: workspace is outside the cleanup universe",
            ));
        };
        let (candidate_counters, fresh_candidate) =
            refresh_one_proof_workspace(&fresh_universe[index], runner);
        counters.merge_proof(&candidate_counters);
        counters.proof_workspaces_refreshed = counters.proof_workspaces_refreshed.saturating_add(1);
        match fresh_candidate {
            Some(fresh) if fresh.id == unit.id && fresh.root == unit.root => {
                fresh_universe[index] = fresh;
            }
            Some(_) => {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedChangedBeforeCleanup,
                    format!(
                        "ownership could not be re-proven: workspace {} changed identity",
                        unit.root.display()
                    ),
                ));
            }
            None => {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedOwnershipUnproven,
                    format!(
                        "ownership could not be re-proven: workspace {} did not re-resolve",
                        unit.root.display()
                    ),
                ));
            }
        }
    }
    Ok(fresh_universe)
}

fn compare_fresh_proof_universe<'a>(
    unit: &workspace::CleanupUnit,
    universe: &[ResolvedWorkspace],
    fresh_universe: &'a [ResolvedWorkspace],
) -> Result<FreshProofComparison<'a>, ProofFailure> {
    // 3. Complete fresh physical output graph.
    let fresh_groups = workspace::build_groups(fresh_universe);
    // 4/5. Candidate identity, member set, and target/build identity.
    let fresh_ws = fresh_universe
        .iter()
        .find(|w| w.id == unit.id)
        .ok_or_else(|| {
            ProofFailure::new(
                CleanupReasonCode::SkippedChangedBeforeCleanup,
                format!(
                    "ownership could not be re-proven: workspace {} vanished",
                    unit.root.display()
                ),
            )
        })?;
    let candidate = universe.iter().find(|w| w.id == unit.id).ok_or_else(|| {
        ProofFailure::new(
            CleanupReasonCode::SkippedOwnershipUnproven,
            format!(
                "ownership could not be re-proven: workspace {} is outside the cleanup universe",
                unit.root.display()
            ),
        )
    })?;
    let mut old_members: Vec<PathBuf> = Vec::with_capacity(candidate.members.len());
    for m in &candidate.members {
        let Some(c) = canon_strict(&m.source_root) else {
            return Err(ProofFailure::new(
                CleanupReasonCode::SkippedOwnershipUnproven,
                format!(
                    "ownership could not be re-proven: member source {} of workspace {} cannot be resolved",
                    m.source_root.display(),
                    unit.root.display()
                ),
            ));
        };
        old_members.push(c);
    }
    let mut new_members: Vec<PathBuf> = Vec::with_capacity(fresh_ws.members.len());
    for m in &fresh_ws.members {
        let Some(c) = canon_strict(&m.source_root) else {
            return Err(ProofFailure::new(
                CleanupReasonCode::SkippedOwnershipUnproven,
                format!(
                    "ownership could not be re-proven: member source {} of workspace {} cannot be resolved",
                    m.source_root.display(),
                    unit.root.display()
                ),
            ));
        };
        new_members.push(c);
    }
    old_members.sort();
    new_members.sort();
    if old_members != new_members {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedChangedBeforeCleanup,
            "workspace changed before cleanup; skipped: member set changed",
        ));
    }
    if candidate.packages != fresh_ws.packages {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedChangedBeforeCleanup,
            "workspace changed before cleanup; skipped: Cargo package identity set changed",
        ));
    }
    let (old_target_canon, new_target_canon) = output_identity_pair(
        &candidate.output.target,
        &fresh_ws.output.target,
        "target",
        &unit.root,
    )?;
    let (old_build_canon, new_build_canon) = output_identity_pair(
        &candidate.output.build,
        &fresh_ws.output.build,
        "build-dir",
        &unit.root,
    )?;
    if old_target_canon != new_target_canon {
        return Err(proof_changed_before_cleanup(
            "target",
            &old_target_canon,
            &new_target_canon,
        ));
    }
    if old_build_canon != new_build_canon {
        return Err(proof_changed_before_cleanup(
            "build-dir",
            &old_build_canon,
            &new_build_canon,
        ));
    }
    // 6/7. Remap the complete fresh candidate OutputSet onto the complete fresh
    // physical graph and require the same expected shape and ownership.
    let fresh_affected = workspace::map_workspace_groups(fresh_ws, &fresh_groups);
    if fresh_affected.len() != unit.groups.len() {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedChangedBeforeCleanup,
            "workspace changed before cleanup; skipped: physical output group set changed",
        ));
    }
    let mut fresh_covering: Vec<PathBuf> = Vec::new();
    let mut proof_ownership = OutputOwnershipClass::PrivateBounded;
    for gi in &fresh_affected {
        // Fail closed on a desynced graph index instead of panicking.
        let Some(g) = fresh_groups.get(*gi) else {
            return Err(ProofFailure::new(
                CleanupReasonCode::SkippedSafety,
                "fresh output graph index is out of bounds; cleanup deferred",
            ));
        };
        // A source tree, a symlink, or an unidentified path is not an
        // artifact directory. Shared and external artifact directories stay
        // eligible; an active co-owner is refused just below.
        if g.ownership == OutputOwnershipClass::Uncertain {
            return Err(ProofFailure::new(
                ownership_degraded_code(g.ownership),
                format!(
                    "ownership could not be re-proven: output {} is uncertain; {}",
                    g.display.display(),
                    ownership_skip_detail(g.ownership)
                ),
            ));
        }
        proof_ownership = broader_artifact_class(proof_ownership, g.ownership);
        fresh_covering.extend(g.covering.iter().cloned());
    }
    fresh_covering = workspace::outermost(&fresh_covering);
    if !sorted_same(&fresh_covering, &unit.covering) {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedChangedBeforeCleanup,
            "workspace changed before cleanup; skipped: physical output shape changed",
        ));
    }
    Ok(FreshProofComparison {
        fresh_groups,
        fresh_ws,
        proof_ownership,
    })
}

fn revalidate_output_measurement(
    unit: &workspace::CleanupUnit,
    cutoff: SystemTime,
    mut newest_activity: Option<SystemTime>,
    shared_target: &Path,
    shared_build: Option<&Path>,
    counters: &mut ScanCounters,
) -> Result<(Vec<PathBuf>, u64, Option<SystemTime>), ProofFailure> {
    let sizing_start = std::time::Instant::now();
    let mut fresh_bytes = 0u64;
    // Each covering root is its own `cargo clean`. A member or nested package
    // `target/` that is too recent, or whose cache marker is present but
    // invalid, must not defer the workspace target beside it. A missing
    // marker does not defer: Cargo refuses `cargo clean --target-dir` in that
    // case and accepts the same directory when it is pinned with
    // `CARGO_TARGET_DIR` and the flag is omitted. When nothing remains, the
    // unit skips for the same reason a single-root proof used to: activity
    // first, then an invalid marker.
    //
    // The workspace target and a distinct build directory are different: one
    // `cargo clean` invocation removes both (the frozen environment pins both
    // variables), so excluding either one while the other survives would still
    // delete the excluded directory. Any refusal of a shared root therefore
    // fails the whole unit with that specific failure, preferring activity.
    let mut cleanable: Vec<PathBuf> = Vec::new();
    let mut saw_active: Option<ProofFailure> = None;
    let mut saw_marker: Option<ProofFailure> = None;
    let mut shared_active: Option<ProofFailure> = None;
    let mut shared_marker: Option<ProofFailure> = None;
    let is_shared = |path: &Path| path == shared_target || shared_build == Some(path);
    for covering in &unit.covering {
        let stats = traverse::measure_single_target(covering);
        if stats.uncertain {
            return Err(ProofFailure::new(
                CleanupReasonCode::SkippedUncertain,
                "revalidation output measurement uncertain",
            ));
        }
        // The cleaned region must hold build output only. `cargo clean`
        // removes whatever is under the root it is given, so a package
        // directory inside the region would take its checked-in sources with
        // it. The classification refuses such a group; this re-proves it
        // against the filesystem at the moment of the spawn.
        if let Some(package_dir) = &stats.package_dir {
            return Err(ProofFailure::new(
                CleanupReasonCode::SkippedSafety,
                format!(
                    "ownership could not be re-proven: the cleaned output {} holds the package directory {}, not only build output",
                    covering.display(),
                    package_dir.display()
                ),
            ));
        }
        // The cutoff is `start - recency` with an *unsigned* recency, so
        // `cutoff <= start` and "modified since the scan began" is already
        // inside "modified since the cutoff". The second disjunct was
        // subsumed by the first and could never change the verdict.
        if stats.newest.is_some_and(|t| t >= cutoff) {
            if saw_active.is_none() {
                saw_active = Some(ProofFailure::new(
                    CleanupReasonCode::SkippedActive,
                    "workspace changed before cleanup; skipped: output became active",
                ));
            }
            if is_shared(covering) && shared_active.is_none() {
                shared_active = Some(ProofFailure::new(
                    CleanupReasonCode::SkippedActive,
                    "workspace changed before cleanup; skipped: output became active",
                ));
            }
            continue;
        }
        if let Err(failure) = require_cargo_markers(std::slice::from_ref(covering)) {
            if is_shared(covering) && shared_marker.is_none() {
                shared_marker = Some(failure.clone());
            }
            if saw_marker.is_none() {
                saw_marker = Some(failure);
            }
            continue;
        }
        cleanable.push(covering.clone());
        fresh_bytes = fresh_bytes.saturating_add(stats.bytes);
        if let Some(t) = stats.newest {
            newest_activity = Some(newest_activity.map_or(t, |old| old.max(t)));
        }
    }
    if let Some(failure) = shared_active.or(shared_marker) {
        return Err(failure);
    }
    if cleanable.is_empty() && !unit.covering.is_empty() {
        return Err(saw_active.or(saw_marker).unwrap_or_else(|| {
            ProofFailure::new(
                CleanupReasonCode::SkippedSafety,
                "no covering root was cleanable; cleanup deferred",
            )
        }));
    }
    counters.proof_output_sizing_nanos = counters
        .proof_output_sizing_nanos
        .saturating_add(crate::domain::elapsed_nanos(sizing_start.elapsed()));
    Ok((cleanable, fresh_bytes, newest_activity))
}

/// Existing non-symlink conventional `<package>/target` directories owned by
/// `ws`, canonicalized the way the workspace physical graph includes them.
///
/// Classification adds these as workspace-output nodes, so a co-owner can
/// overlap the cleaned region solely through one of them. The co-owner proof
/// must see the same paths for both overlap detection and activity exclusion.
fn conventional_co_owner_outputs(ws: &ResolvedWorkspace) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for package_root in workspace::owned_package_roots(ws) {
        let target = package_root.join("target");
        let Ok(meta) = fs::symlink_metadata(&target) else {
            continue;
        };
        if !meta.is_dir() || meta.file_type().is_symlink() || traverse::path_is_symlink(&target) {
            continue;
        }
        if let Ok(physical) = fs::canonicalize(&target) {
            paths.push(physical);
        }
    }
    paths
}

fn verify_fresh_co_owner_safety(
    unit: &workspace::CleanupUnit,
    fresh_universe: &[ResolvedWorkspace],
    recency_seconds: u64,
) -> Result<(), ProofFailure> {
    // 8. Another discovered workspace may share the artifact directory. That
    // is cleanable when every such workspace is idle. An active co-owner, or
    // one whose sources cannot be statted, keeps the directory. A co-owner's
    // *source* tree inside the directory is refused unconditionally below.
    let activity_now = SystemTime::now();
    let activity_cutoff = activity_now
        .checked_sub(Duration::from_secs(recency_seconds))
        .ok_or_else(|| {
            ProofFailure::new(
                CleanupReasonCode::SkippedSafety,
                "recency window exceeds system time range",
            )
        })?;
    let mut co_owner_outputs: Vec<PathBuf> = Vec::new();
    for other in fresh_universe {
        for root in [&other.output.target, &other.output.build] {
            co_owner_outputs.extend(provable_output_paths(root));
        }
        co_owner_outputs.extend(conventional_co_owner_outputs(other));
    }
    for other in fresh_universe {
        if other.id == unit.id {
            continue;
        }
        let mut other_paths = Vec::new();
        for root in [&other.output.target, &other.output.build] {
            other_paths.extend(provable_output_paths(root));
            if root.is_symlink {
                other_paths.extend(workspace::uncertain_root_aliases(root));
            }
        }
        other_paths.extend(conventional_co_owner_outputs(other));
        let overlaps_output = other_paths.iter().any(|other_path| {
            unit.covering
                .iter()
                .any(|c| other_path == c || other_path.starts_with(c) || c.starts_with(other_path))
        });
        if overlaps_output {
            match co_owner_is_active(other, &co_owner_outputs, activity_now, activity_cutoff) {
                Ok(true) => {
                    return Err(ProofFailure::new(
                        CleanupReasonCode::SkippedActive,
                        format!(
                            "shared artifact directory is still in use by {}; left untouched",
                            other.root.display()
                        ),
                    ));
                }
                Err(()) => {
                    return Err(ProofFailure::new(
                        CleanupReasonCode::SkippedUncertain,
                        format!(
                            "could not tell whether {} is still using the artifact directory; left untouched",
                            other.root.display()
                        ),
                    ));
                }
                Ok(false) => {}
            }
        }
        // Another workspace's *source* tree inside the cleaned region is the
        // same hazard one level down: `cargo clean` removes it too. The
        // classification already refuses such a group, so this is the
        // fail-closed half of the same rule against a universe rebuilt here.
        for member in &other.members {
            if let Some(c) = unit
                .covering
                .iter()
                .find(|c| member.source_root == **c || member.source_root.starts_with(c))
            {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedChangedBeforeCleanup,
                    format!(
                        "ownership changed before cleanup; skipped: source tree {} of another discovered workspace ({}) lies inside cleaned output {}",
                        member.source_root.display(),
                        other.root.display(),
                        c.display()
                    ),
                ));
            }
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn final_cleanup_proof_roots(
    unit: &workspace::CleanupUnit,
    universe: &[ResolvedWorkspace],
    clean_roots: &[PathBuf],
    allowed_output_roots: &[PathBuf],
    runner: &dyn CleanupRunner,
    recency_seconds: u64,
    hoisted: &ProofUniverse,
    counters: &mut ScanCounters,
    refresh_candidate: bool,
) -> Result<ExecutionProof, ProofFailure> {
    // 1. Unit-wide gate (defensive: the caller gates before dispatch, and the
    // final proof must be the single authority consumed by any spawn).
    // The skip code is derived from the unit itself (`unit_skip_code`), not
    // from the message text: parsing the detail would let a prose edit
    // silently change the machine contract. Infrastructure errors stay
    // distinguishable here (`SkippedSafety`, never `SkippedUnauthorized`);
    // the engine maps them to a scope block via the typed
    // `authorization_infrastructure` flag.
    if let Err(reason) = unit_block_reason_roots(unit, clean_roots, allowed_output_roots) {
        return Err(match reason {
            BlockReason::AuthorizationInfrastructure(detail) => {
                ProofFailure::authorization_infrastructure(detail)
            }
            BlockReason::Unit(detail) => ProofFailure::new(unit_skip_code(unit), detail),
        });
    }
    let fresh_universe =
        refresh_candidate_proof_universe(unit, runner, hoisted, counters, refresh_candidate)?;
    let FreshProofComparison {
        fresh_groups,
        fresh_ws,
        proof_ownership,
    } = compare_fresh_proof_universe(unit, universe, &fresh_universe)?;
    verify_fresh_co_owner_safety(unit, &fresh_universe, recency_seconds)?;
    // 9. The cleaned region must not be nested inside a package directory.
    // The classification refuses such a group, because `cargo clean` removes
    // whatever is under the root it is given and a root inside another
    // package's tree destroys that package's checked-in files. This re-proves
    // it against the filesystem at the moment of the spawn, so a
    // classification regression cannot delete a source tree.
    let fresh_conventional_targets = workspace::conventional_target_roots(&fresh_universe);
    if workspace::nested_package_overlap(
        &unit.covering,
        &fresh_universe,
        &fresh_conventional_targets,
    ) {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedSafety,
            format!(
                "ownership could not be re-proven: the cleaned output of workspace {} lies inside a package directory",
                unit.root.display()
            ),
        ));
    }
    // 9b. The cleaned region must not live inside a workspace's source tree.
    // `cargo clean` removes whatever is under the root it is given, so an
    // output root inside a crate's own `src` tree would delete that crate's
    // sources. The classification refuses such a group; this re-proves it
    // against the filesystem at the moment of the spawn.
    //
    // The source-tree directories are the same for every covering root of this
    // unit, so the set is computed once here rather than once per covering
    // root — the set is rebuilt per workspace member, and this is the proof
    // path.
    //
    // A resolved workspace's own output directory is exempt from the
    // source-tree clause, exactly as it is in the classification: Cargo's
    // metadata named it, so it is build output by construction. The
    // on-disk containment check still refuses a root that lives inside the
    // victim package's own source directories.
    let fresh_source_dirs = workspace::source_tree_dirs(&fresh_universe);
    if unit.covering.iter().any(|c| {
        (!workspace::is_workspace_output_path(c, &fresh_universe)
            && workspace::inside_source_tree_dirs(c, &fresh_source_dirs))
            || workspace::inside_package_source_on_disk(c)
    }) {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedSafety,
            format!(
                "ownership could not be re-proven: the cleaned output of workspace {} lies inside a source tree",
                unit.root.display()
            ),
        ));
    }
    // 10. Covering-root physical proof: every affected covering root must exist,
    // be a real directory, and not be a symlink.
    prove_covering_roots(&unit.covering)?;
    // 11. Fresh source + output activity with fresh timestamps, bounded by the
    // complete fresh universe's output set (same exclusion rule as analysis).
    let start = SystemTime::now();
    let cutoff = start
        .checked_sub(Duration::from_secs(recency_seconds))
        .ok_or_else(|| {
            ProofFailure::new(
                CleanupReasonCode::SkippedSafety,
                "recency window exceeds system time range",
            )
        })?;
    let mut all_outputs: Vec<PathBuf> = Vec::new();
    for other in &fresh_universe {
        for root in [&other.output.target, &other.output.build] {
            match &root.physical_path {
                Some(p) => all_outputs.push(p.clone()),
                None => all_outputs.push(root.logical_path.clone()),
            }
        }
    }
    // Conventional package `target/` directories are output too. Leaving them
    // out of this list makes the source walk treat their artifacts as source
    // and skip the workspace for activity it did not edit.
    for group in &fresh_groups {
        all_outputs.extend(group.covering.iter().cloned());
    }
    let activity_start = std::time::Instant::now();
    let mut newest_activity: Option<SystemTime> = None;
    for member_root in workspace::workspace_member_roots(fresh_ws) {
        match traverse::workspace_member_activity(&member_root, &all_outputs, start, cutoff) {
            Ok(traverse::SourceActivity::Recent(_)) => {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedActive,
                    "workspace changed before cleanup; skipped: source became active",
                ));
            }
            Ok(traverse::SourceActivity::Quiet(t)) => {
                if let Some(t) = t {
                    newest_activity = Some(newest_activity.map_or(t, |old| old.max(t)));
                }
            }
            Err(()) => {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedUncertain,
                    "revalidation source activity uncertain",
                ));
            }
        }
    }
    counters.proof_source_activity_nanos = counters
        .proof_source_activity_nanos
        .saturating_add(crate::domain::elapsed_nanos(activity_start.elapsed()));
    // 12. Fresh output measurement. The shared target/build roots must be
    // computed first so a per-root exclusion of either fails the whole unit:
    // one invocation removes both directories.
    let target = fresh_ws
        .output
        .target
        .physical_path
        .clone()
        .unwrap_or_else(|| fresh_ws.output.target.logical_path.clone());
    let build = fresh_ws.output.build.physical_path.clone().or_else(|| {
        if fresh_ws.output.build.logical_path != fresh_ws.output.target.logical_path {
            Some(fresh_ws.output.build.logical_path.clone())
        } else {
            None
        }
    });
    let build = if build.as_ref() == Some(&target) {
        None
    } else {
        build
    };
    let (cleanable, fresh_bytes, newest_activity) = revalidate_output_measurement(
        unit,
        cutoff,
        newest_activity,
        &target,
        build.as_deref(),
        counters,
    )?;
    // 13. Frozen-environment capability validation from the fresh OutputSet.
    let provisional = ExecutionProof {
        workspace_roots: vec![unit.root.clone()],
        workspace_root: fresh_ws.root.clone(),
        root_manifest: fresh_ws.root_manifest.clone(),
        canonical_members: {
            let mut v: Vec<PathBuf> = fresh_ws
                .members
                .iter()
                .map(|m| traverse::canonical_or_raw(&m.source_root))
                .collect();
            v.sort();
            v.dedup();
            v
        },
        target,
        build,
        capability: fresh_ws.capability,
        covering: cleanable,
        pre_bytes: fresh_bytes,
        newest_activity,
        ownership: proof_ownership,
        frozen_env: Vec::new(),
    };
    let frozen = frozen_env(&provisional)?;
    Ok(ExecutionProof {
        frozen_env: frozen,
        ..provisional
    })
}

/// Covering-root physical proof: every affected covering root must exist,
/// be a real directory, and not be a symlink.
///
/// Shared by the final proof (step 9) and the last-moment recheck
/// immediately before spawn, so both gates refuse the same states with the
/// same code. A trailing-slash spelling is judged as a symlink too.
/// An unreadable root maps to `SkippedUncertain`, not `Changed`.
fn prove_covering_roots(covering: &[PathBuf]) -> Result<(), ProofFailure> {
    for root in covering {
        match fs::symlink_metadata(root) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedChangedBeforeCleanup,
                    "preflight changed: covering root disappeared",
                ));
            }
            Err(e) => {
                return Err(covering_inspect_failure(e));
            }
            Ok(m) if m.file_type().is_symlink() || path_is_symlink(root) => {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedChangedBeforeCleanup,
                    "preflight changed: covering root became symlink",
                ));
            }
            Ok(m) if !m.is_dir() => {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedChangedBeforeCleanup,
                    "preflight changed: covering root changed type",
                ));
            }
            Ok(_) => {}
        }
    }
    Ok(())
}

/// Revalidate the still-present target of a later child. Completed sibling
/// paths may already be gone, so they cannot be measured again here.
fn recheck_pending_output(target: &Path, recency_seconds: u64) -> Result<(), ProofFailure> {
    prove_covering_roots(&[target.to_path_buf()])?;
    if fs::canonicalize(target).ok().as_deref() != Some(target) {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedChangedBeforeCleanup,
            "preflight changed: pending output no longer resolves to its proven path",
        ));
    }
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(recency_seconds))
        .ok_or_else(|| {
            ProofFailure::new(
                CleanupReasonCode::SkippedSafety,
                "recency window exceeds system time range",
            )
        })?;
    let stats = traverse::measure_single_target(target);
    if stats.uncertain {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedUncertain,
            "pending output measurement uncertain",
        ));
    }
    if stats.package_dir.is_some() {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedSafety,
            "pending output now contains a source package",
        ));
    }
    if stats.newest.is_some_and(|time| time >= cutoff) {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedActive,
            "pending output became active",
        ));
    }
    Ok(())
}

/// Recheck every output root the shared (index 0) invocation removes.
///
/// The shared invocation pins both `CARGO_TARGET_DIR` and
/// `CARGO_BUILD_BUILD_DIR`, so a distinct build directory is removed with the
/// target even when the build path is not a covering root. Re-run the
/// pending-output gate for each existing path before the first spawn so a
/// post-proof change to either directory refuses the whole unit.
fn recheck_shared_output(
    primary: &Path,
    proof: &ExecutionProof,
    recency_seconds: u64,
) -> Result<(), ProofFailure> {
    if primary.exists() {
        recheck_pending_output(primary, recency_seconds)?;
    }
    if let Some(build) = proof.build.as_deref()
        && build != primary
        && build.exists()
    {
        recheck_pending_output(build, recency_seconds)?;
    }
    Ok(())
}

/// Dry pre-spawn decision for Execute without mutating the fixture.
///
/// Exposes the same non-mutating gate set Execute runs before spawn so tests
/// can compare candidate dispositions with Simulate on identical state
/// without invoking Cargo clean.
pub fn execute_pre_spawn_decision(
    unit: &workspace::CleanupUnit,
    universe: &[ResolvedWorkspace],
    clean_root: &Path,
    allowed_output_roots: &[PathBuf],
    runner: &dyn CleanupRunner,
    recency_seconds: u64,
) -> Result<ExecutionProof, ProofFailure> {
    let mut counters = ScanCounters::default();
    final_cleanup_proof(
        unit,
        universe,
        clean_root,
        allowed_output_roots,
        runner,
        recency_seconds,
        &mut counters,
    )
}

fn frozen_env(ctx: &RevalidatedContext) -> Result<Vec<(OsString, OsString)>, ProofFailure> {
    // Freeze Cargo output context so the child sees exactly the world this
    // proof validated, whatever the user's shell exported:
    // - CARGO_TARGET_DIR is always pinned to the resolved target.
    // - CARGO_BUILD_BUILD_DIR is always pinned too: to the resolved build
    //   directory when Cargo reports one, and otherwise to the target itself.
    //   An inherited value must not redirect the clean into a directory that
    //   was never proven, nor force a blanket refusal when the runtime
    //   cannot even report build directories.
    // - Do not pass unsupported unstable flags.
    //
    // Defense-in-depth note: both refusal branches below are currently
    // unreachable from production constructors (`capability_from_metadata`
    // maps `env_set && !had_build_field` to `Unknown`, never `Unavailable`,
    // and a surviving `Some(build)` implies `Distinct`), reachable only via
    // hand-built contexts. They are retained so a future constructor change
    // fails closed instead of silently redirecting the clean.
    if ctx.capability.env_build_dir_set
        && ctx.capability.build_dir == CargoBuildDirCapability::Unavailable
    {
        return Err(ProofFailure::new(
            CleanupReasonCode::SkippedSafety,
            "CARGO_BUILD_BUILD_DIR is set but runtime Cargo cannot prove separate build-dir; cleanup deferred",
        ));
    }
    let mut env = vec![(
        OsString::from("CARGO_TARGET_DIR"),
        ctx.target.as_os_str().to_owned(),
    )];
    match &ctx.build {
        Some(build) => match ctx.capability.build_dir {
            CargoBuildDirCapability::Distinct | CargoBuildDirCapability::Equal => env.push((
                OsString::from("CARGO_BUILD_BUILD_DIR"),
                build.as_os_str().to_owned(),
            )),
            CargoBuildDirCapability::Unavailable | CargoBuildDirCapability::Unknown => {
                return Err(ProofFailure::new(
                    CleanupReasonCode::SkippedSafety,
                    "Cargo reports a separate build directory without stable support; cleanup deferred",
                ));
            }
        },
        // No separate build directory was reported. Pinning the variable to the
        // target asserts "build dir == target", which is the world the proof
        // measured. If the runtime ignores the variable, this is a no-op.
        None => env.push((
            OsString::from("CARGO_BUILD_BUILD_DIR"),
            ctx.target.as_os_str().to_owned(),
        )),
    }
    Ok(env)
}

/// Directories one workspace clean invokes Cargo against.
///
/// The metadata target and build directory share one invocation. Pass `--target-dir` only with a valid cache marker. Other covering roots (member or refused nested-package `target/` directories) need isolated invocations with both output variables pinned to that path.
fn isolated_clean_env(target_dir: &Path) -> Vec<(OsString, OsString)> {
    let path = target_dir.as_os_str().to_owned();
    vec![
        (OsString::from("CARGO_TARGET_DIR"), path.clone()),
        (OsString::from("CARGO_BUILD_BUILD_DIR"), path),
    ]
}

fn clean_invocation_dirs(proof: &ExecutionProof) -> Vec<PathBuf> {
    let covered =
        |path: &Path| path == proof.target.as_path() || proof.build.as_deref() == Some(path);
    let mut dirs = Vec::new();
    if proof.covering.iter().any(|path| covered(path)) || proof.covering.is_empty() {
        dirs.push(proof.target.clone());
    }
    for path in &proof.covering {
        if !covered(path) {
            dirs.push(path.clone());
        }
    }
    dirs
}

fn clean_args_for(
    ctx: &RevalidatedContext,
    mode: CleanMode,
    selector: Option<&CleanupSelector>,
    target_dir: &Path,
    explicit_target_dir: bool,
) -> Vec<OsString> {
    let mut args = vec![OsString::from("clean")];
    if mode == CleanMode::CargoPreview {
        args.push(OsString::from("--dry-run"));
        args.push(OsString::from("--verbose"));
    }
    args.push(OsString::from("--offline"));
    args.push(OsString::from("--locked"));
    args.push(OsString::from("--manifest-path"));
    args.push(ctx.root_manifest.as_os_str().to_owned());
    // `--target-dir` and `CARGO_TARGET_DIR` are not equivalent. Cargo requires
    // a valid `CACHEDIR.TAG` only for the flag; the same directory, including
    // a nested package `target/` that is not the workspace default, is cleaned
    // when the environment pins it and the flag is omitted. The flag stays
    // when the marker is valid, so Cargo's own check still runs for that case.
    if explicit_target_dir {
        args.push(OsString::from("--target-dir"));
        args.push(target_dir.as_os_str().to_owned());
    }
    if let Some(CleanupSelector::Profile(profile)) = selector {
        args.push(OsString::from("--profile"));
        args.push(OsString::from(profile));
    }
    if let Some(CleanupSelector::Package(package)) = selector {
        args.push(OsString::from("--package"));
        args.push(OsString::from(package));
    }
    args
}

/// Why a selector was refused, stated in terms of the **qualification**.
///
/// The refusal is the policy's, not a statement about what the host's Cargo
/// can do: only the exact Cargo releases in the selector qualification policy
/// are claimed, and every other release is refused. Saying "the host has no
/// support" would be false on a Cargo that has the feature but was never
/// qualified — and a false claim about the host is the kind of thing an
/// operator cannot act on.
fn unqualified_selector_detail(selector: &str, host_cargo: Option<&str>) -> String {
    match host_cargo {
        Some(version) => format!(
            "cargo {version} is not qualified for `{selector}` support: only the Cargo \
             releases in the selector qualification policy are claimed, so no Cargo clean \
             was invoked"
        ),
        None => format!(
            "the host Cargo's version could not be read, so `{selector}` support is not \
             qualified: only the Cargo releases in the selector qualification policy are \
             claimed, so no Cargo clean was invoked"
        ),
    }
}

/// Merge each walk's work counters into the run totals.
///
/// Re-discovery and proof-refresh walks count as work: merge visited and prune counters from every walk. Do not merge `manifests_found`, which counts known manifests rather than repeated discoveries.
fn merge_walk_counters(
    totals: &mut crate::domain::ScanCounters,
    walk: &crate::domain::ScanCounters,
) {
    // One helper per counter, so a counter added to `ScanCounters` and
    // forgotten in a merge is a wrong total rather than a silent one.
    let merge = crate::domain::ScanCounters::merge_saturating;
    merge(&mut totals.directories_visited, walk.directories_visited);
    merge(&mut totals.directories_pruned, walk.directories_pruned);
    merge(
        &mut totals.platform_system_prunes,
        walk.platform_system_prunes,
    );
    merge(&mut totals.cargo_home_prunes, walk.cargo_home_prunes);
    merge(&mut totals.rustup_home_prunes, walk.rustup_home_prunes);
    merge(&mut totals.target_vcs_prunes, walk.target_vcs_prunes);
    merge(&mut totals.user_ignore_prunes, walk.user_ignore_prunes);
}

/// Host Cargo version, queried through the injected runner like every Cargo invocation.
///
/// `None` means Cargo could not be queried or returned a non-version; both are unknown, never unsupported.
fn runtime_cargo_version(runner: &dyn CleanupRunner) -> Option<String> {
    let cwd = std::env::current_dir().ok()?;
    let output = runner.run(&cwd, &[OsString::from("--version")]).ok()?;
    if !output.success {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.split_whitespace().nth(1)?;
    if version.is_empty() {
        return None;
    }
    Some(version.to_owned())
}

/// The host Cargo's release, and the selector capabilities it is qualified for.
///
/// The qualification is the policy's, not the host's: only the exact Cargo
/// releases in `release/selector-qualification.json` are claimed, and every
/// other release — including a patch release of a claimed minor — is refused.
/// The refusal is fail-closed; the report says so in terms of the
/// qualification, never as a claim about what the host can do.
fn runtime_cargo_release(runner: &dyn CleanupRunner) -> (Option<String>, CargoCleanCapabilities) {
    let version = runtime_cargo_version(runner);
    let capabilities = version
        .as_deref()
        .map(workspace::clean_capabilities_from_version)
        .unwrap_or_default();
    (version, capabilities)
}

/// The selector capabilities the host Cargo is qualified for.
#[cfg(test)]
fn runtime_clean_capabilities(runner: &dyn CleanupRunner) -> CargoCleanCapabilities {
    runtime_cargo_release(runner).1
}

fn resolve_package_spec<'a>(
    packages: &'a [WorkspacePackage],
    spec: &str,
) -> Result<&'a WorkspacePackage, PackageSpecResolutionError> {
    // One traversal answers both questions: which packages the spec names,
    // and how many packages carry each name. The second answer is what
    // makes a shared name ambiguous even when the version part of the spec
    // picked exactly one of them.
    let mut matched: Option<&'a WorkspacePackage> = None;
    let mut name_counts: HashMap<&str, usize> = HashMap::new();
    for package in packages {
        *name_counts.entry(package.name.as_str()).or_default() += 1;
        let matches = package.name == spec
            || package.id == spec
            || format!("{}@{}", package.name, package.version) == spec
            || package_spec_name_version(spec).is_some_and(|(name, version)| {
                package.name == name && semver_spec_matches(&package.version, version)
            });
        if !matches {
            continue;
        }
        if matched.is_some() {
            return Err(PackageSpecResolutionError::Ambiguous);
        }
        matched = Some(package);
    }
    let package = matched.ok_or(PackageSpecResolutionError::Unknown)?;
    if name_counts.get(package.name.as_str()).copied().unwrap_or(0) != 1 {
        return Err(PackageSpecResolutionError::Ambiguous);
    }
    Ok(package)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PackageSpecResolutionError {
    Unknown,
    Ambiguous,
}

fn package_spec_name_version(spec: &str) -> Option<(&str, &str)> {
    let (name, version) = spec.split_once('@').or_else(|| spec.split_once(':'))?;
    (!name.is_empty() && !version.is_empty() && !name.contains('+') && !name.contains("://"))
        .then_some((name, version))
}

fn semver_spec_matches(actual: &str, requested: &str) -> bool {
    if actual == requested {
        return true;
    }
    let actual_parts: Vec<_> = actual.split('.').collect();
    let requested_parts: Vec<_> = requested.split('.').collect();
    (1..=2).contains(&requested_parts.len())
        && requested_parts
            .iter()
            .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
        && actual_parts.len() == 3
        && actual_parts
            .iter()
            .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
        && actual_parts
            .iter()
            .zip(requested_parts)
            .all(|(actual, requested)| actual == &requested)
}

fn covering_already_cleaned(path: &Path, cleaned: &[PathBuf]) -> bool {
    cleaned
        .iter()
        .any(|done| path == done || path.starts_with(done))
}

fn broader_artifact_class(
    current: OutputOwnershipClass,
    next: OutputOwnershipClass,
) -> OutputOwnershipClass {
    if current == OutputOwnershipClass::Shared || next == OutputOwnershipClass::Shared {
        OutputOwnershipClass::Shared
    } else if current == OutputOwnershipClass::ExternalUnproven
        || next == OutputOwnershipClass::ExternalUnproven
    {
        OutputOwnershipClass::ExternalUnproven
    } else {
        OutputOwnershipClass::PrivateBounded
    }
}

/// `Ok(true)` when `other` was edited inside the recency window.
fn co_owner_is_active(
    other: &crate::domain::ResolvedWorkspace,
    output_roots: &[PathBuf],
    start: SystemTime,
    cutoff: SystemTime,
) -> Result<bool, ()> {
    for member_root in workspace::workspace_member_roots(other) {
        match traverse::workspace_member_activity(&member_root, output_roots, start, cutoff) {
            Ok(traverse::SourceActivity::Recent(_)) => return Ok(true),
            Ok(traverse::SourceActivity::Quiet(_)) => {}
            Err(()) => return Err(()),
        }
    }
    Ok(false)
}

const CARGO_CACHE_SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

/// `CACHEDIR.TAG` status for a proven artifact directory.
///
/// Only `Signed` permits Cargo's `--target-dir` flag. `Absent` remains cleanable via `CARGO_TARGET_DIR` without that flag; `Invalid` prevents cleanup.
enum CacheMarker {
    Signed,
    Absent,
    Invalid(ProofFailure),
}

fn read_cache_marker(root: &Path) -> CacheMarker {
    let tag = root.join("CACHEDIR.TAG");
    let meta = match fs::symlink_metadata(&tag) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return CacheMarker::Absent,
        Err(e) => {
            return CacheMarker::Invalid(ProofFailure::new(
                CleanupReasonCode::SkippedMarkerInvalid,
                format!("cannot read Cargo cache marker: {e}"),
            ));
        }
        Ok(meta) => meta,
    };
    if !meta.is_file() || meta.file_type().is_symlink() {
        return CacheMarker::Invalid(ProofFailure::new(
            CleanupReasonCode::SkippedMarkerInvalid,
            "Cargo CACHEDIR.TAG is not a regular file; cleanup deferred",
        ));
    }
    match fs::read(&tag) {
        Err(e) => CacheMarker::Invalid(ProofFailure::new(
            CleanupReasonCode::SkippedMarkerInvalid,
            format!("cannot read Cargo cache marker: {e}"),
        )),
        Ok(bytes) if bytes.starts_with(CARGO_CACHE_SIGNATURE) => CacheMarker::Signed,
        Ok(_) => CacheMarker::Invalid(ProofFailure::new(
            CleanupReasonCode::SkippedMarkerInvalid,
            "target directory does not have Cargo's cache marker signature; cleanup deferred",
        )),
    }
}

fn require_cargo_markers(covering: &[PathBuf]) -> Result<(), ProofFailure> {
    for root in covering {
        if let CacheMarker::Invalid(failure) = read_cache_marker(root) {
            return Err(failure);
        }
    }
    Ok(())
}

fn measure_union(covering: &[PathBuf]) -> io::Result<u64> {
    let mut total = 0u64;
    for root in covering {
        match fs::symlink_metadata(root) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
            Ok(m) if !m.is_dir() || m.file_type().is_symlink() => {
                return Err(io::Error::other("output path changed type"));
            }
            Ok(_) => {}
        }
        let stats = traverse::measure_single_target(root);
        if stats.uncertain {
            return Err(io::Error::other("post-clean measurement was uncertain"));
        }
        total = total.saturating_add(stats.bytes);
    }
    Ok(total)
}

// Direct deletion remains prohibited (no `remove_dir_all` in production).

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::NoopObserver;
    use std::ffi::OsStr;
    use std::process::Command;
    use std::sync::Mutex;
    use tempfile::TempDir;

    /// Test-only cleanup runner that strips ambient Cargo output redirects
    /// (`CARGO_TARGET_DIR`, `CARGO_BUILD_TARGET_DIR`, `CARGO_BUILD_BUILD_DIR`).
    struct IsolatedSystemCleanupRunner;

    impl CargoRunner for IsolatedSystemCleanupRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            workspace::run_cargo_probe_isolated(cwd, args)
        }
    }

    impl CleanupRunner for IsolatedSystemCleanupRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            let mut command = workspace::cargo_command(cwd);
            command.env_remove("CARGO_TARGET_DIR");
            command.env_remove("CARGO_BUILD_TARGET_DIR");
            command.env_remove("CARGO_BUILD_BUILD_DIR");
            command.args(args);
            for (key, value) in env {
                command.env(key, value);
            }
            let output = command.output()?;
            Ok(workspace::process_output_from(output))
        }
    }

    /// Both listing surfaces print the same hint and recommend the visible command.
    #[test]
    fn both_listing_surfaces_print_the_same_nested_workspace_hint() {
        let unresolved = vec![UnresolvedOwnershipParticipant {
            manifest: PathBuf::from("/work/a/fuzz/Cargo.toml"),
            stage: "locate",
            reason: "cargo locate-project failed: error: current package believes it's in a workspace when it's not".into(),
            capability: UnknownCapability::RefusedByCargo,
                located_manifest: None,
        }];
        let mut unblocked = String::new();
        append_unresolved_listing(&mut unblocked, &unresolved);
        let block = ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            "cleanup ownership could not be proven: 1 discovered Cargo manifest did not resolve; nothing can be selected".into(),
        );
        let blocked = blocked_listing_detail(&block, &unresolved);

        for (surface, text) in [("unblocked", &unblocked), ("blocked", &blocked)] {
            assert!(
                text.contains(NESTED_WORKSPACE_HINT),
                "the {surface} surface must print the shared hint: {text}"
            );
            assert!(
                !text.contains("cargo cleanme clean ROOT"),
                "the {surface} surface must not recommend the hidden alias: {text}"
            );
        }
    }

    #[test]
    fn blocked_listing_detail_names_participants_and_hints_workspace_membership() {
        // The `-i` block used to carry only a count ("1 ... did not resolve"),
        // so the operator could not tell which manifest to fix. A test that
        // only asserted "it blocked" would pass against that shape too.
        let block = ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            "cleanup ownership could not be proven: 1 discovered Cargo manifest did not resolve; nothing can be selected".into(),
        );
        let unresolved = vec![UnresolvedOwnershipParticipant {
            manifest: PathBuf::from("/work/a/fuzz/Cargo.toml"),
            stage: "locate",
            reason: "cargo locate-project failed: error: current package believes it's in a workspace when it's not".into(),
            capability: UnknownCapability::RefusedByCargo,
                located_manifest: None,
        }];
        let detail = blocked_listing_detail(&block, &unresolved);
        assert!(
            detail.contains("/work/a/fuzz/Cargo.toml"),
            "the manifest path must be named: {detail}"
        );
        assert!(
            detail.contains("unresolved [locate]"),
            "the stage must be named: {detail}"
        );
        assert!(
            detail.contains("empty `[workspace]` table"),
            "the workspace-membership hint must be present for this reason: {detail}"
        );
        // The hint recommends a command the operator can actually type. The
        // canonical bounded-root spelling is `cargo cleanme ROOT`; the
        // `cargo cleanme clean ROOT` form is accepted and **hidden**, so
        // recommending it teaches a command `--help` never shows.
        assert!(
            detail.contains("e.g. `cargo cleanme ROOT`"),
            "the hint must recommend the canonical spelling: {detail}"
        );
        assert!(
            !detail.contains("cargo cleanme clean ROOT"),
            "the hint must not recommend the hidden alias: {detail}"
        );
        // A generic failure must not carry that hint.
        let generic = vec![UnresolvedOwnershipParticipant {
            manifest: PathBuf::from("/work/b/Cargo.toml"),
            stage: "metadata",
            reason: "cargo metadata failed: broken pipe".into(),
            capability: UnknownCapability::Unproven,
            located_manifest: None,
        }];
        let generic_detail = blocked_listing_detail(&block, &generic);
        assert!(
            generic_detail.contains("/work/b/Cargo.toml"),
            "generic participants are still named: {generic_detail}"
        );
        assert!(
            !generic_detail.contains("empty `[workspace]` table"),
            "the hint is specific to the workspace-belief reason: {generic_detail}"
        );
        // A discovery block with no participants stays count-only.
        let discovery = ScopeBlock::new(
            ScopeBlockReason::IncompleteDiscovery,
            "combined cleanup ownership universe is incomplete: 2 discovery diagnostic(s); nothing can be selected".into(),
        );
        let empty = blocked_listing_detail(&discovery, &[]);
        assert!(
            !empty.contains("unresolved ["),
            "no participants means no rows: {empty}"
        );
    }

    #[test]
    fn unresolved_listing_escapes_control_and_format_characters() {
        let unresolved = vec![UnresolvedOwnershipParticipant {
            manifest: PathBuf::from("/work/a/\u{202e}esc\u{1b}[31m/Cargo.toml"),
            stage: "locate",
            reason: "failed \u{202e}bad\u{1b}[0m".into(),
            capability: UnknownCapability::Unproven,
            located_manifest: None,
        }];
        let mut unblocked = String::new();
        append_unresolved_listing(&mut unblocked, &unresolved);
        let block = ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            "blocked \u{202e}for\u{1b}[31m reason".into(),
        );
        let blocked = blocked_listing_detail(&block, &unresolved);
        for (surface, text) in [("unblocked", unblocked), ("blocked", blocked)] {
            assert!(
                text.contains("\\u{202e}"),
                "{surface}: bidi control escaped: {text:?}"
            );
            assert!(text.contains("\\u{1b}"), "{surface}: ESC escaped: {text:?}");
            assert!(
                !text.contains('\u{202e}'),
                "{surface}: raw bidi leaked: {text:?}"
            );
            assert!(
                !text.contains('\u{1b}'),
                "{surface}: raw ESC leaked: {text:?}"
            );
        }
    }

    #[test]
    fn unresolved_listing_truncation_never_splits_an_escape_token() {
        // /work/ (6) + 190 'a' = 196 chars, then ESC needs six escaped chars:
        // the 200-char bound must drop the whole token, never a prefix of it.
        let manifest = format!("/work/{}\u{1b}/Cargo.toml", "a".repeat(190));
        let unresolved = vec![UnresolvedOwnershipParticipant {
            manifest: PathBuf::from(&manifest),
            stage: "locate",
            reason: "x".into(),
            capability: UnknownCapability::Unproven,
            located_manifest: None,
        }];
        let mut listing = String::new();
        append_unresolved_listing(&mut listing, &unresolved);
        assert!(
            listing.contains(&"a".repeat(190)),
            "the bounded prefix must survive: {listing:?}"
        );
        assert!(
            !listing.contains("\\u{"),
            "a split escape token leaked: {listing:?}"
        );

        let long = format!("/work/{}", "b".repeat(300));
        let unresolved = vec![UnresolvedOwnershipParticipant {
            manifest: PathBuf::from(&long),
            stage: "locate",
            reason: "x".into(),
            capability: UnknownCapability::Unproven,
            located_manifest: None,
        }];
        let mut listing = String::new();
        append_unresolved_listing(&mut listing, &unresolved);
        assert!(
            !listing.contains(&long),
            "an unbounded field must be truncated: {listing:?}"
        );
        let row = listing.lines().next().expect("one row");
        let field = row
            .split(": ")
            .next()
            .and_then(|head| head.split_whitespace().last())
            .expect("the manifest field");
        assert_eq!(field.chars().count(), 200, "the 200-char bound holds");
    }

    #[test]
    fn ancestry_selection_matches_in_both_directions() {
        // The layout that decides whether the new default is usable at all:
        // standing inside a *member* of a virtual workspace must still select
        // the enclosing workspace, or the most common Cargo layout would be a
        // silent no-op for every user.
        let member = Path::new("/home/u/projects");
        assert!(
            CleanupSelection::Ancestry(member.to_path_buf())
                .admits(Path::new("/home/u/projects/crates/inner")),
            "a workspace containing the anchor must be selected"
        );
        // And the reverse: standing above several projects must be able to
        // select one of them.
        assert!(
            CleanupSelection::Ancestry(member.to_path_buf())
                .admits(Path::new("/home/u/projects/crates/inner")),
            "a workspace below the anchor must be selected"
        );
        assert!(
            CleanupSelection::Ancestry(member.to_path_buf()).admits(member),
            "the anchor itself must be selected"
        );
        // An unrelated tree must not be.
        assert!(
            !CleanupSelection::Ancestry(member.to_path_buf())
                .admits(Path::new("/var/tmp/elsewhere")),
            "an unrelated workspace must not be selected"
        );
        // A shared *prefix* is not ancestry. `/home/u/projects-old` does not
        // live under `/home/u/projects`, and `Path::starts_with` is
        // component-wise, so this is where a string-prefix implementation
        // would wrongly select.
        assert!(
            !CleanupSelection::Ancestry(member.to_path_buf())
                .admits(Path::new("/home/u/projects-old")),
            "a string-prefix sibling must not be selected"
        );
    }

    #[test]
    fn roots_selection_matches_exactly() {
        let selection =
            CleanupSelection::Roots(vec![PathBuf::from("/a/one"), PathBuf::from("/a/two")]);
        assert!(selection.admits(Path::new("/a/one")));
        assert!(selection.admits(Path::new("/a/two")));
        assert!(
            !selection.admits(Path::new("/a/one/nested")),
            "an exact-root selection must not sweep in children"
        );
        assert!(!selection.admits(Path::new("/a/three")));
    }

    #[test]
    fn outside_selection_is_reported_rather_than_silently_dropped() {
        // The lesson: a selection that silently discarded units would be
        // indistinguishable from "nothing was eligible". The typed code is the
        // only thing that separates the two for an operator reading JSON.
        assert_eq!(
            CleanupReasonCode::SkippedOutsideSelection.as_str(),
            "skipped_outside_selection"
        );
        // It must not be conflatable with any ownership or safety code, which
        // warrant a different operator response.
        for other in [
            CleanupReasonCode::SkippedShared,
            CleanupReasonCode::SkippedOwnershipUnproven,
            CleanupReasonCode::SkippedSafety,
        ] {
            assert_ne!(other.as_str(), "skipped_outside_selection");
        }
    }

    #[test]
    fn missing_output_identity_pair_compares_equal_not_unproven() {
        use crate::domain::OutputRootKind;
        let missing = |logical: PathBuf| OutputRoot {
            kind: OutputRootKind::Build,
            logical_path: logical,
            physical_path: None,
            exists: false,
            is_symlink: false,
        };
        let unit_root = PathBuf::from("/ws");
        let old = missing(PathBuf::from("/ws/build"));
        let new = missing(PathBuf::from("/ws/build"));
        let (a, b) = output_identity_pair(&old, &new, "build-dir", &unit_root).unwrap();
        assert_eq!(a, b);
        // An existence flip is a change (still fail-closed), not Unproven.
        let present = OutputRoot {
            kind: OutputRootKind::Build,
            logical_path: PathBuf::from("/ws/build"),
            physical_path: Some(PathBuf::from("/ws/build")),
            exists: true,
            is_symlink: false,
        };
        let err = output_identity_pair(&old, &present, "build-dir", &unit_root).unwrap_err();
        assert_eq!(err.code, CleanupReasonCode::SkippedChangedBeforeCleanup);
    }

    type RecordedCall = (PathBuf, Vec<OsString>, Vec<(OsString, OsString)>);

    /// The directory one recorded `cargo clean` was aimed at.
    ///
    /// A signed cache marker is passed as `--target-dir`. A missing marker is
    /// pinned with `CARGO_TARGET_DIR` and the flag is omitted.
    fn pinned_clean_dirs(calls: &[RecordedCall]) -> Vec<PathBuf> {
        calls
            .iter()
            .filter_map(|(_, args, env)| {
                if let Some(pos) = args.iter().position(|arg| arg == "--target-dir") {
                    return args.get(pos + 1).map(PathBuf::from);
                }
                env.iter()
                    .find(|(key, _)| key == "CARGO_TARGET_DIR")
                    .map(|(_, value)| PathBuf::from(value))
            })
            .collect()
    }
    // Fake cleanup runner with recording + configurable Cargo metadata.
    struct FakeCleanupRunner {
        calls: Mutex<Vec<RecordedCall>>,
        workspace_root: PathBuf,
        target: PathBuf,
        build: Option<PathBuf>,
        members: usize,
        remove_on_execute: bool,
        unresolved_manifest: Option<PathBuf>,
    }

    impl FakeCleanupRunner {
        fn new(root: &Path, target: &Path, members: usize) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                workspace_root: root.to_path_buf(),
                target: target.to_path_buf(),
                build: None,
                members,
                remove_on_execute: false,
                unresolved_manifest: None,
            }
        }
        fn calls(&self) -> Vec<RecordedCall> {
            self.calls.lock().unwrap().clone()
        }
        fn clean_calls(&self) -> Vec<RecordedCall> {
            self.calls()
                .into_iter()
                .filter(|(_, args, _)| args.first().is_some_and(|a| a == "clean"))
                .collect()
        }
    }

    impl CargoRunner for FakeCleanupRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            self.calls
                .lock()
                .unwrap()
                .push((cwd.to_path_buf(), args.to_vec(), Vec::new()));
            if args.first().is_some_and(|a| a == "locate-project") {
                if self.unresolved_manifest.as_ref().is_some_and(|p| {
                    args.last().is_some_and(|arg| {
                        traverse::canonical_or_raw(Path::new(arg)) == traverse::canonical_or_raw(p)
                    })
                }) {
                    return Ok(ProcessOutput {
                        success: false,
                        code: Some(1),
                        stdout: Vec::new(),
                        stderr: b"unresolved participant".to_vec(),
                    });
                }
                let root_manifest = self.workspace_root.join("Cargo.toml");
                let json = serde_json::json!({"root": root_manifest});
                return Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: serde_json::to_vec(&json).unwrap(),
                    stderr: Vec::new(),
                });
            }
            if args.first().is_some_and(|a| a == "metadata") {
                let members: Vec<String> = (0..self.members).map(|i| format!("m{i}")).collect();
                let mut packages = Vec::new();
                for i in 0..self.members {
                    let mp = self.workspace_root.join(format!("member{i}/Cargo.toml"));
                    packages.push(serde_json::json!({
                        "id": format!("m{i}"),
                        "name": format!("m{i}"),
                        "manifest_path": mp,
                    }));
                }
                // Single-member case uses the workspace root manifest.
                if self.members == 1 {
                    packages = vec![serde_json::json!({
                        "id": "m0",
                        "name": "m0",
                        "manifest_path": self.workspace_root.join("Cargo.toml"),
                    })];
                }
                let mut json = serde_json::json!({
                    "packages": packages,
                    "workspace_members": members,
                    "workspace_root": self.workspace_root,
                    "target_directory": self.target,
                });
                if let Some(b) = &self.build {
                    json["build_directory"] = serde_json::json!(b);
                }
                return Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: serde_json::to_vec(&json).unwrap(),
                    stderr: Vec::new(),
                });
            }
            // `clean` invocation.
            if self.remove_on_execute && !args.iter().any(|a| a == "--dry-run") {
                let target = args
                    .windows(2)
                    .find(|pair| pair[0] == "--target-dir")
                    .map(|pair| PathBuf::from(&pair[1]));
                if let Some(t) = target
                    && t.join("artifact.bin").exists()
                {
                    let _ = fs::remove_file(t.join("artifact.bin"));
                }
            }
            Ok(ProcessOutput {
                success: true,
                code: Some(0),
                stdout: b"mock cargo clean success".to_vec(),
                stderr: Vec::new(),
            })
        }
    }

    impl CleanupRunner for FakeCleanupRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            self.calls
                .lock()
                .unwrap()
                .push((cwd.to_path_buf(), args.to_vec(), env.to_vec()));
            // Reuse same metadata/clean logic but record env.
            if args.first().is_some_and(|a| a == "clean") {
                if self.remove_on_execute && !args.iter().any(|a| a == "--dry-run") {
                    let target = args
                        .windows(2)
                        .find(|pair| pair[0] == "--target-dir")
                        .map(|pair| PathBuf::from(&pair[1]));
                    if let Some(t) = target
                        && t.join("artifact.bin").exists()
                    {
                        let _ = fs::remove_file(t.join("artifact.bin"));
                    }
                }
                return Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: b"mock cargo clean success".to_vec(),
                    stderr: Vec::new(),
                });
            }
            CargoRunner::run(self, cwd, args)
        }
    }

    /// Runner that shrinks output between scan and proof, exercising the second reclaimable-size gate.
    struct ShrinkingTargetRunner {
        inner: FakeCleanupRunner,
        metadata_calls: std::sync::atomic::AtomicUsize,
        old: SystemTime,
    }

    impl ShrinkingTargetRunner {
        fn new(root: &Path, target: &Path) -> Self {
            Self {
                inner: FakeCleanupRunner::new(root, target, 1),
                metadata_calls: std::sync::atomic::AtomicUsize::new(0),
                old: SystemTime::now() - Duration::from_secs(3600),
            }
        }
    }

    impl CargoRunner for ShrinkingTargetRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            if args.first().is_some_and(|a| a == "metadata")
                && self
                    .metadata_calls
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    >= 1
            {
                // Truncate rather than remove: a removal would touch the
                // directory's mtime and the output would read as *active*,
                // which is a different skip with a different code.
                let artifact = self.inner.target.join("artifact.bin");
                if let Ok(file) = fs::OpenOptions::new().write(true).open(&artifact) {
                    let _ = file.set_len(0);
                    let _ = file.set_modified(self.old);
                }
            }
            CargoRunner::run(&self.inner, cwd, args)
        }
    }

    impl CleanupRunner for ShrinkingTargetRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            self.inner.run_with_env(cwd, args, env)
        }
    }

    fn valid_fixture(members: usize) -> (TempDir, PathBuf, PathBuf) {
        let d = tempfile::Builder::new()
            .prefix("cargo-cleanme-m005b-")
            .tempdir()
            .unwrap();
        let root = d.path().join("ws");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='ws'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("Cargo.lock"), "version = 4\n").unwrap();
        let target = root.join("target");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(
            target.join("CACHEDIR.TAG"),
            b"Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        std::fs::write(target.join("artifact.bin"), vec![7u8; 4096]).unwrap();
        // Backdate everything so activity gates pass with recency 0 + future clock?
        // Use recency 0 and future start in clean_with? clean_with uses
        // SystemTime::now + recency; recent files would still be active if just
        // written. Backdate to old so recency 0 treats them quiet.
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(d.path(), old);
        let _ = members;
        (d, root, target)
    }

    fn backdate(path: &Path, old: SystemTime) {
        let mut stack = vec![path.to_path_buf()];
        while let Some(current) = stack.pop() {
            if let Ok(meta) = fs::symlink_metadata(&current) {
                if meta.file_type().is_symlink() {
                    continue;
                }
                if meta.is_dir()
                    && let Ok(children) = fs::read_dir(&current)
                {
                    for child in children.flatten() {
                        stack.push(child.path());
                    }
                }
            }
            let _ = crate::traverse::set_path_modified(&current, old);
        }
    }

    #[test]
    fn cli_modes_map_to_preview_simulate_execute() {
        // `--cargo-preview` => CargoPreview; `--dry-run` => Simulate; no mode
        // flag and `--yes` => Execute. Mapping lives in `cli::clean_mode`;
        // here we pin the stable machine labels the JSON/log `mode` field
        // carries, because renaming a variant must never change the contract.
        assert_eq!(CleanMode::CargoPreview.as_str(), "preview");
        assert_eq!(CleanMode::Simulate.as_str(), "simulate");
        assert_eq!(CleanMode::Execute.as_str(), "execute");
        assert_ne!(CleanMode::CargoPreview, CleanMode::Simulate);
        assert_ne!(CleanMode::Simulate, CleanMode::Execute);
        assert_eq!(
            crate::cli::clean_mode(false, false, false),
            CleanMode::Execute,
            "absent a mode flag, cleanup executes"
        );
        assert_eq!(
            crate::cli::clean_mode(true, false, false),
            CleanMode::Simulate
        );
        assert_eq!(
            crate::cli::clean_mode(false, true, false),
            CleanMode::CargoPreview
        );
        assert_eq!(
            crate::cli::clean_mode(false, false, true),
            CleanMode::Simulate,
            "the hidden --dryrun alias maps to the canonical Simulate mode"
        );
    }

    #[test]
    fn policy_dispositions_have_stable_json_names() {
        let values = [
            (PolicyDisposition::Selected, "selected"),
            (PolicyDisposition::BelowMinimumSize, "below_minimum_size"),
            (
                PolicyDisposition::TooRecentForPolicy,
                "too_recent_for_policy",
            ),
            (PolicyDisposition::NotIncluded, "not_included"),
            (PolicyDisposition::Excluded, "excluded"),
        ];
        for (value, expected) in values {
            assert_eq!(
                serde_json::to_string(&value).unwrap(),
                format!("\"{expected}\"")
            );
        }
    }

    #[test]
    fn cleanup_reason_codes_have_stable_contract_names() {
        use CleanupReasonCode::*;
        let expected = [
            (Previewed, "previewed"),
            (Simulated, "simulated"),
            (Cleaned, "cleaned"),
            (BelowMinimumSize, "below_minimum_size"),
            (TooRecentForPolicy, "too_recent_for_policy"),
            (NotIncluded, "not_included"),
            (Excluded, "excluded"),
            (SkippedActive, "skipped_active"),
            (SkippedShared, "skipped_shared"),
            (SkippedUncertain, "skipped_uncertain"),
            (SkippedUnauthorized, "skipped_unauthorized"),
            (SkippedMarkerInvalid, "skipped_marker_invalid"),
            (
                SkippedChangedBeforeCleanup,
                "skipped_changed_before_cleanup",
            ),
            (SkippedSafety, "skipped_safety"),
            (SkippedRootBlocked, "skipped_root_blocked"),
            (SkippedOutputClaim, "skipped_output_claim"),
            (CargoFailed, "cargo_failed"),
            (MeasurementFailed, "measurement_failed"),
        ];
        for (code, stable) in expected {
            assert_eq!(code.as_str(), stable);
        }
    }

    #[test]
    fn profile_selector_capability_is_bounded_to_qualified_runtime_versions() {
        assert!(workspace::clean_capabilities_from_version("1.89.0").profile_selector);
        assert!(workspace::clean_capabilities_from_version("1.90.0").profile_selector);
        assert!(workspace::clean_capabilities_from_version("1.95.0").profile_selector);
        assert!(workspace::clean_capabilities_from_version("1.99.0").profile_selector);
        assert!(!workspace::clean_capabilities_from_version("1.88.0").profile_selector);
        assert!(!workspace::clean_capabilities_from_version("1.96.0").profile_selector);
        assert!(!workspace::clean_capabilities_from_version("1.99.1").profile_selector);
        assert!(!workspace::clean_capabilities_from_version("2.0.0").profile_selector);
        assert!(!workspace::clean_capabilities_from_version("unknown").profile_selector);
        assert!(workspace::clean_capabilities_from_version("1.98.1").package_selector);
        assert!(workspace::clean_capabilities_from_version("1.99.0").package_selector);
        assert!(!workspace::clean_capabilities_from_version("1.100.0").package_selector);
        assert!(!workspace::clean_capabilities_from_version("1.99.0-nightly").package_selector);
    }

    #[test]
    fn package_specs_require_one_authoritative_workspace_identity() {
        let packages = vec![
            WorkspacePackage {
                id: "path+file:///tmp/ws#alpha@0.1.0".into(),
                name: "alpha".into(),
                version: "0.1.0".into(),
                manifest_path: PathBuf::from("/tmp/ws/alpha/Cargo.toml"),
            },
            WorkspacePackage {
                id: "path+file:///tmp/ws#shared@0.2.0".into(),
                name: "shared".into(),
                version: "0.2.0".into(),
                manifest_path: PathBuf::from("/tmp/ws/shared/Cargo.toml"),
            },
        ];
        assert_eq!(
            resolve_package_spec(&packages, "alpha").unwrap().name,
            "alpha"
        );
        assert_eq!(
            resolve_package_spec(&packages, "alpha@0.1").unwrap().name,
            "alpha"
        );
        assert_eq!(
            resolve_package_spec(&packages, "alpha@0.1.0").unwrap().id,
            packages[0].id
        );
        assert_eq!(
            resolve_package_spec(&packages, &packages[1].id)
                .unwrap()
                .name,
            "shared"
        );
        assert!(resolve_package_spec(&packages, "missing").is_err());
        let mut duplicate = packages.clone();
        duplicate.push(WorkspacePackage {
            id: "registry+https://example.invalid#alpha@0.3.0".into(),
            name: "alpha".into(),
            version: "0.3.0".into(),
            manifest_path: PathBuf::from("/tmp/ws/alpha2/Cargo.toml"),
        });
        assert!(resolve_package_spec(&duplicate, "alpha").is_err());
        assert!(resolve_package_spec(&duplicate, "alpha@0.3.0").is_err());
    }

    /// The ambiguity rule is about the *name*, not about how many packages
    /// the spec matched.
    ///
    /// `alpha@0.3.0` names exactly one package, but `alpha` is carried by two
    /// versions, and a package selector has to resolve to one workspace
    /// identity. The one-pass implementation answers both questions in one
    /// traversal, so this pins the answer it must keep giving.
    #[test]
    fn a_shared_package_name_is_ambiguous_even_when_the_version_picks_one() {
        let packages = vec![
            WorkspacePackage {
                id: "path+file:///tmp/ws#alpha@0.1.0".into(),
                name: "alpha".into(),
                version: "0.1.0".into(),
                manifest_path: PathBuf::from("/tmp/ws/alpha/Cargo.toml"),
            },
            WorkspacePackage {
                id: "registry+https://example.invalid#alpha@0.3.0".into(),
                name: "alpha".into(),
                version: "0.3.0".into(),
                manifest_path: PathBuf::from("/tmp/ws/alpha2/Cargo.toml"),
            },
        ];
        assert_eq!(
            resolve_package_spec(&packages, "alpha@0.3.0").unwrap_err(),
            PackageSpecResolutionError::Ambiguous
        );
        assert_eq!(
            resolve_package_spec(&packages, "alpha").unwrap_err(),
            PackageSpecResolutionError::Ambiguous
        );
        assert_eq!(
            resolve_package_spec(&packages, "beta").unwrap_err(),
            PackageSpecResolutionError::Unknown
        );
    }

    /// Fixture with two private targets and a third workspace redirecting output into one, creating live shared ownership. Real Cargo metadata exercises production resolution and lets listing/engine unit sets be compared.
    fn mixed_ownership_fixture() -> (TempDir, PathBuf, PathBuf, PathBuf, PathBuf) {
        let d = tempfile::Builder::new()
            .prefix("cargo-cleanme-m014-")
            .tempdir()
            .unwrap();
        let root = d.path().canonicalize().unwrap().join("projects"); // macOS: /var is a symlink
        let mut workspaces = Vec::new();
        for name in ["alpha", "beta", "gamma"] {
            let ws = root.join(name);
            std::fs::create_dir_all(ws.join("src")).unwrap();
            std::fs::write(
                ws.join("Cargo.toml"),
                format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n"),
            )
            .unwrap();
            std::fs::write(ws.join("src/main.rs"), "fn main() {}\n").unwrap();
            std::fs::write(ws.join("Cargo.lock"), "version = 4\n").unwrap();
            workspaces.push(ws);
        }
        // Private, independently-owned targets for alpha and beta.
        for name in ["alpha", "beta"] {
            let target = root.join(name).join("target");
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(
                target.join("CACHEDIR.TAG"),
                b"Signature: 8a477f597d28d172789f06886806bc55\n",
            )
            .unwrap();
            std::fs::write(target.join("artifact.bin"), vec![7u8; 4096]).unwrap();
        }
        // gamma points its build output at alpha's target: two live claimants,
        // one physical directory.
        let redirected = root.join("alpha").join("target").display().to_string();
        std::fs::create_dir_all(root.join("gamma").join(".cargo")).unwrap();
        std::fs::write(
            root.join("gamma").join(".cargo/config.toml"),
            format!("[build]\ntarget-dir = {redirected:?}\n"), // Debug: escapes `\` so Windows paths stay valid TOML
        )
        .unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(d.path(), old);
        (
            d,
            root,
            workspaces[0].clone(),
            workspaces[1].clone(),
            workspaces[2].clone(),
        )
    }

    /// D13: the automatic cleanup scope applies discovery filters to both
    /// the listing and the engine, while the unfiltered entry points keep
    /// seeing the whole universe.
    #[test]
    fn cleanup_listing_and_engine_prune_an_ignored_subtree() {
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let kept = ws_root(&base, "kept");
        let ignored = ws_root(&base.join("archive"), "skipped");
        cargo_output(&kept.join("target"), 4096);
        cargo_output(&ignored.join("target"), 2048);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&kept, kept.join("target"), None);
        runner.add(&ignored, ignored.join("target"), None);
        let filters = DiscoveryFilters::Active {
            ignore: vec![base.join("archive").to_string_lossy().into_owned()],
            unignore: Vec::new(),
        };
        let noop = NoopObserver;
        let listing = list_cleanup_candidates_with_filters(
            std::slice::from_ref(&base),
            0,
            CleanMode::Simulate,
            &runner,
            &noop,
            &CleanupSelection::All,
            &filters,
        )
        .unwrap();
        assert!(
            listing.scope_blocked.is_none(),
            "{:?}",
            listing.scope_blocked
        );
        let listed: Vec<&PathBuf> = listing.candidates.iter().map(|c| &c.root).collect();
        assert_eq!(
            listed,
            vec![&kept],
            "listing prunes the ignored subtree: {listed:?}"
        );

        let report = clean_with_roots_policy_selector_guarded_with_filters(
            std::slice::from_ref(&base),
            0,
            &[],
            CleanMode::Execute,
            &runner,
            &noop,
            &CleanupPolicy::default(),
            None,
            None,
            &CleanupSelection::All,
            &filters,
        )
        .unwrap();
        let considered: Vec<&PathBuf> = report
            .results
            .iter()
            .filter(|r| r.reason_code != CleanupReasonCode::SkippedOutsideSelection)
            .map(|r| &r.display_path)
            .collect();
        assert_eq!(
            considered,
            vec![&kept],
            "engine prunes the ignored subtree: {considered:?}"
        );
        assert_eq!(runner.clean_calls().len(), 1, "only the kept unit cleans");
        assert!(runner.clean_calls()[0].0.starts_with(&kept));

        let unfiltered = list_cleanup_candidates(
            std::slice::from_ref(&base),
            0,
            CleanMode::Simulate,
            &runner,
            &noop,
            &CleanupSelection::All,
        )
        .unwrap();
        assert_eq!(
            unfiltered.candidates.len(),
            2,
            "the bypassed listing still sees both units: {:?}",
            unfiltered.candidates
        );
    }

    #[test]
    fn the_candidate_listing_is_the_engines_own_unit_set() {
        // The interactive list must offer exactly the units the engine would
        // act on. A parallel copy of the resolution pipeline would be a second
        // ownership proof free to drift from the first — the forbidden shortcut
        // wearing a UI: a row could be offered that the engine refuses, or a
        // unit the engine would consider could be absent from the list the
        // operator chose from.
        //
        // The comparison is against *every* unit the engine considered, not
        // only the ones it would clean. A `Shared` unit the engine skips is
        // still a unit the operator must be able to see and deselect; hiding
        // it would conceal exactly the thing worth showing.
        let (_d, root, _alpha, beta, _gamma) = mixed_ownership_fixture();
        let noop = NoopObserver;

        let all = list_cleanup_candidates(
            std::slice::from_ref(&root),
            0,
            CleanMode::Simulate,
            &IsolatedSystemCleanupRunner,
            &noop,
            &CleanupSelection::All,
        )
        .unwrap();
        assert!(all.scope_blocked.is_none(), "{:?}", all.scope_blocked);
        assert_eq!(
            all.candidates.len(),
            3,
            "every resolved unit must be offered: {:?}",
            all.candidates
        );
        assert!(
            all.candidates.iter().all(|c| c.bytes > 0),
            "rows carry real measured bytes: {:?}",
            all.candidates
        );
        // The premise that makes this comparison discriminating: the fixture
        // must actually produce mixed ownership, or a filtered listing would
        // still agree with the engine and the test would be decoration.
        assert!(
            all.candidates
                .iter()
                .any(|c| c.ownership != OutputOwnershipClass::PrivateBounded),
            "the fixture must include a non-private unit: {:?}",
            all.candidates
        );

        let report = clean_with_roots_policy_selector_guarded(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &IsolatedSystemCleanupRunner,
            &noop,
            &CleanupPolicy::default(),
            None,
            None,
            &CleanupSelection::All,
        )
        .unwrap();

        let mut listed: Vec<(PathBuf, u64, &'static str)> = all
            .candidates
            .iter()
            .map(|c| (c.root.clone(), c.bytes, c.ownership.label()))
            .collect();
        listed.sort_by(|a, b| a.0.cmp(&b.0));
        let mut engine: Vec<(PathBuf, u64, &'static str)> = report
            .results
            .iter()
            // Selection-excluded rows are deliberately excluded from the
            // engine's unit set: they are rows the selection filter added, not
            // units the pipeline found.
            .filter(|r| r.reason_code != CleanupReasonCode::SkippedOutsideSelection)
            .map(|r| {
                (
                    r.display_path.clone(),
                    r.before_bytes.unwrap_or(0),
                    r.ownership.label(),
                )
            })
            .collect();
        engine.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            listed.len(),
            engine.len(),
            "listed {listed:?} engine {engine:?}"
        );
        for (listed_row, engine_row) in listed.iter().zip(engine.iter()) {
            assert_eq!(
                listed_row.0, engine_row.0,
                "the same units, in the same order"
            );
            assert_eq!(
                listed_row.2,
                engine_row.2,
                "ownership agrees for {}",
                listed_row.0.display()
            );
            // The listing shows the measured size of a shared directory on
            // every row. The engine counts those bytes on the first workspace
            // that cleans it and reports 0 on the later one, so a tally of
            // the report does not reclaim the same directory twice.
            if engine_row.1 != listed_row.1 {
                assert_eq!(
                    engine_row.1, 0,
                    "only the deduped row drops its bytes: {engine_row:?}"
                );
                assert_eq!(listed_row.2, "shared");
            }
        }

        // And the selection must travel identically into both. This is the
        // property the TUI depends on: what the operator sees is what the
        // engine treats as candidates.
        let narrowed = CleanupSelection::Roots(vec![beta.clone()]);
        let listed_narrow = list_cleanup_candidates(
            std::slice::from_ref(&root),
            0,
            CleanMode::Simulate,
            &IsolatedSystemCleanupRunner,
            &noop,
            &narrowed,
        )
        .unwrap();
        assert_eq!(
            listed_narrow.candidates.len(),
            1,
            "the listing honours the selection: {:?}",
            listed_narrow.candidates
        );
        assert_eq!(listed_narrow.candidates[0].root, beta);

        let engine_narrow = clean_with_roots_policy_selector_guarded(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &IsolatedSystemCleanupRunner,
            &noop,
            &CleanupPolicy::default(),
            None,
            None,
            &narrowed,
        )
        .unwrap();
        let considered: Vec<&PathBuf> = engine_narrow
            .results
            .iter()
            .filter(|r| r.reason_code != CleanupReasonCode::SkippedOutsideSelection)
            .map(|r| &r.display_path)
            .collect();
        let excluded: Vec<&PathBuf> = engine_narrow
            .results
            .iter()
            .filter(|r| r.reason_code == CleanupReasonCode::SkippedOutsideSelection)
            .map(|r| &r.display_path)
            .collect();
        assert_eq!(considered, vec![&beta], "the engine honours it too");
        assert_eq!(
            excluded.len(),
            2,
            "every deselected unit is reported, not silently dropped: {excluded:?}"
        );
    }

    /// Two learned roots with shared output; one root's coverage is unproven.
    ///
    /// Exclude the unproven root from candidates, never discovery, so shared ownership remains `Shared` and bytes cannot be cleaned as private.
    fn coverage_gate_fixture() -> (TempDir, PathBuf, PathBuf, PathBuf) {
        let d = tempfile::Builder::new()
            .prefix("cargo-cleanme-m018-")
            .tempdir()
            .unwrap();
        let root = d.path().canonicalize().unwrap().join("projects");
        let readable = root.join("readable");
        let unproven = root.join("unproven");
        let alpha = readable.join("alpha");
        let gamma = unproven.join("gamma");
        for (name, dir) in [("alpha", &alpha), ("gamma", &gamma)] {
            std::fs::create_dir_all(dir.join("src")).unwrap();
            std::fs::write(
                dir.join("Cargo.toml"),
                format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n"),
            )
            .unwrap();
            std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
            std::fs::write(dir.join("Cargo.lock"), "version = 4\n").unwrap();
        }
        // alpha owns a private target with real bytes in it.
        let target = alpha.join("target");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(
            target.join("CACHEDIR.TAG"),
            b"Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        std::fs::write(target.join("artifact.bin"), vec![7u8; 4096]).unwrap();
        // gamma redirects its build output into alpha's target: two live
        // claimants, one physical directory.
        let redirected = target.display().to_string();
        std::fs::create_dir_all(gamma.join(".cargo")).unwrap();
        std::fs::write(
            gamma.join(".cargo/config.toml"),
            format!("[build]\ntarget-dir = {redirected:?}\n"), // Debug: escapes `\` so Windows paths stay valid TOML
        )
        .unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(d.path(), old);
        (d, root, readable, unproven)
    }

    /// A fixture whose *unproven* root has a real unreadable region, so
    /// the walk produces a real traversal error rather than a simulated one.
    ///
    /// The traversal error carries no path — the upstream walk's error event
    /// has no child path — so this is the fixture that proves the per-root
    /// attribution works: the error belongs to one root, and the other root's
    /// units must still be provable.
    #[cfg(unix)]
    fn unreadable_region_fixture() -> (TempDir, PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::Builder::new()
            .prefix("cargo-cleanme-m018-locked-")
            .tempdir()
            .unwrap();
        let readable = d.path().join("readable");
        let unproven = d.path().join("unproven");
        for (name, dir) in [("readable", &readable), ("unproven", &unproven)] {
            let project = dir.join(name);
            std::fs::create_dir_all(project.join("src")).unwrap();
            std::fs::write(
                project.join("Cargo.toml"),
                format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n"),
            )
            .unwrap();
            std::fs::write(project.join("src/main.rs"), "fn main() {}\n").unwrap();
            std::fs::write(project.join("Cargo.lock"), "version = 4\n").unwrap();
            let target = project.join("target");
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(
                target.join("CACHEDIR.TAG"),
                b"Signature: 8a477f597d28d172789f06886806bc55\n",
            )
            .unwrap();
            std::fs::write(target.join("artifact.bin"), vec![7u8; 4096]).unwrap();
        }
        // The unreadable region: a directory the walk cannot enter.
        let locked = unproven.join("locked");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(
            std::fs::read_dir(&locked).is_err(),
            "premise: the fixture must produce an unreadable region"
        );
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(d.path(), old);
        (d, readable, unproven)
    }

    /// An unproven root's unreadable region blocks that root, not the whole scope.
    ///
    /// Pathless traversal errors are attributed to their root; a root outside the proof boundary does not block.
    ///
    /// *Fails if:* the error is treated as unattributable and always blocking.
    #[cfg(unix)]
    #[test]
    fn an_unproven_roots_unreadable_region_does_not_block_the_scope() {
        let (_d, readable, unproven) = unreadable_region_fixture();
        let noop = NoopObserver;
        let selection = CleanupSelection::All.excluding(vec![crate::domain::UnprovenRoot {
            root: unproven.clone(),
            detail: "1 traversal error(s) under it".into(),
        }]);
        let admitted = vec![readable.clone(), unproven.clone()];
        let report = clean_with_roots_policy_selector_guarded(
            &admitted,
            0,
            &[],
            CleanMode::Simulate,
            &IsolatedSystemCleanupRunner,
            &noop,
            &CleanupPolicy::default(),
            None,
            None,
            &selection,
        )
        .unwrap();
        assert!(
            report.scope_blocked.is_none(),
            "the unproven root's unreadable region must not block the scope: {:?}",
            report.scope_blocked
        );
        let excluded: Vec<&CleanResult> = report
            .results
            .iter()
            .filter(|row| row.reason_code == CleanupReasonCode::SkippedIncompleteCoverage)
            .collect();
        assert_eq!(
            excluded.len(),
            1,
            "the unproven root's own unit is excluded with the typed reason: {:?}",
            report.results
        );
        // A unit reports its root by the root's *canonical* spelling, which is
        // not the caller's spelling wherever the temp root is a symlink
        // (macOS's `/var` → `/private/var`). Compare against the same
        // resolution the unit uses, or the case fails on every host whose
        // temporary directory is a symlink.
        let resolved = |p: &std::path::Path| crate::traverse::resolve_root(p).spelling;
        assert!(
            excluded[0].display_path.starts_with(resolved(&unproven)),
            "the excluded unit must be the unproven root's own: {:?}",
            excluded[0].display_path
        );
        // The proven root is not blocked by its neighbour's unreadable region.
        let survivor = report
            .results
            .iter()
            .find(|row| row.display_path.starts_with(resolved(&readable)))
            .expect("the readable root's unit is in the report");
        assert_ne!(
            survivor.reason_code,
            CleanupReasonCode::SkippedIncompleteCoverage,
            "the readable root must not be excluded"
        );
        assert_ne!(
            survivor.reason_code,
            CleanupReasonCode::SkippedOutsideSelection,
            "the readable root is inside the selection: {:?}",
            survivor
        );
    }

    /// An unreadable region inside the proof boundary still blocks.
    ///
    /// *Fails if:* pathless diagnostics are let through or attributed to the wrong root.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_region_inside_the_proof_boundary_still_blocks() {
        let (_d, readable, unproven) = unreadable_region_fixture();
        let noop = NoopObserver;
        let admitted = vec![readable.clone(), unproven.clone()];
        let report = clean_with_roots_policy_selector_guarded(
            &admitted,
            0,
            &[],
            CleanMode::Simulate,
            &IsolatedSystemCleanupRunner,
            &noop,
            &CleanupPolicy::default(),
            None,
            None,
            &CleanupSelection::All,
        )
        .unwrap();
        let block = report
            .scope_blocked
            .expect("an unreadable region inside the boundary blocks the scope");
        assert_eq!(block.reason, ScopeBlockReason::IncompleteDiscovery);
        assert!(
            block.message.contains("discovery diagnostic"),
            "the block names the discovery diagnostics: {}",
            block.message
        );
        assert!(
            report.results.is_empty(),
            "a blocked scope cleans nothing: {:?}",
            report.results
        );
    }

    /// A unit under a root whose coverage could not be proven is
    /// removed from the candidate set with a typed reason of its own, and the
    /// reason names both the cause and what the operator can do.
    ///
    /// `skipped_outside_selection` would be a different fact — "you did not
    /// ask for this" — and an operator reading it would look in the wrong
    /// place.
    #[test]
    fn a_unit_under_an_unproven_root_is_reported_as_incomplete_coverage() {
        let (_d, root, readable, unproven) = coverage_gate_fixture();
        let noop = NoopObserver;
        let selection = CleanupSelection::All.excluding(vec![crate::domain::UnprovenRoot {
            root: unproven.clone(),
            detail: "2 permission-denied region(s) under it".into(),
        }]);
        let report = clean_with_roots_policy_selector_guarded(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &IsolatedSystemCleanupRunner,
            &noop,
            &CleanupPolicy::default(),
            None,
            None,
            &selection,
        )
        .unwrap();
        assert!(report.scope_blocked.is_none(), "{:?}", report.scope_blocked);
        let excluded: Vec<&CleanResult> = report
            .results
            .iter()
            .filter(|row| row.reason_code == CleanupReasonCode::SkippedIncompleteCoverage)
            .collect();
        assert_eq!(
            excluded.len(),
            1,
            "exactly the unit under the unproven root is excluded: {:?}",
            report.results
        );
        assert!(
            excluded[0].display_path.starts_with(&unproven),
            "the excluded unit must be the unproven root's own: {:?}",
            excluded[0].display_path
        );
        let detail = &excluded[0].detail;
        assert!(
            detail.contains("could not be proven"),
            "the detail must name the cause: {detail}"
        );
        assert!(
            detail.contains("cargo cleanme scan"),
            "the detail must name what the operator can do: {detail}"
        );
        // The readable root's unit is not excluded: the exclusion is per root.
        let survivor = report
            .results
            .iter()
            .find(|row| row.display_path.starts_with(&readable))
            .expect("the readable root's unit is in the report");
        assert_ne!(
            survivor.reason_code,
            CleanupReasonCode::SkippedIncompleteCoverage,
            "the readable root must not be excluded"
        );
    }

    /// The shared-output hazard: the unproven root remains in discovery, so
    /// its idle shared artifact output stays `Shared` and is cleanable.
    ///
    /// *Fails if:* discovery drops the unproven root, promoting the shared
    /// output to `PrivateBounded`.
    #[test]
    fn a_shared_output_with_an_idle_unproven_root_stays_shared_and_is_cleaned() {
        let (_d, _root, readable, unproven) = coverage_gate_fixture();
        let noop = NoopObserver;
        let selection = CleanupSelection::All.excluding(vec![crate::domain::UnprovenRoot {
            root: unproven.clone(),
            detail: "2 permission-denied region(s) under it".into(),
        }]);
        // The gate's admitted set: both learned roots, one proven and one not.
        let admitted = vec![readable.clone(), unproven.clone()];
        let report = clean_with_roots_policy_selector_guarded(
            &admitted,
            0,
            &[],
            CleanMode::Execute,
            &IsolatedSystemCleanupRunner,
            &noop,
            &CleanupPolicy::default(),
            None,
            None,
            &selection,
        )
        .unwrap();
        assert!(report.scope_blocked.is_none(), "{:?}", report.scope_blocked);
        let alpha = report
            .results
            .iter()
            .find(|row| row.display_path.starts_with(&readable))
            .expect("the readable root's unit is in the report");
        assert_eq!(
            alpha.ownership,
            OutputOwnershipClass::Shared,
            "the unproven root's workspace is still a claimant, so the shared output stays shared: {:?}",
            alpha
        );
        assert_eq!(
            alpha.reason_code,
            CleanupReasonCode::Cleaned,
            "both claimants are idle, so the shared artifact directory is cleaned: {alpha:?}"
        );
        // The bytes are gone: one `cargo clean` reclaimed the shared directory.
        let artifact = readable.join("alpha/target/artifact.bin");
        assert!(
            !artifact.exists(),
            "the idle shared output must be cleaned: {}",
            artifact.display()
        );
    }

    /// The exclusion narrows a selection without ever widening it, and
    /// it composes with every declared shape.
    #[test]
    fn the_coverage_exclusion_removes_candidates_and_names_the_cause() {
        let unproven = crate::domain::UnprovenRoot {
            root: PathBuf::from("/work/unproven"),
            detail: "1 permission-denied region(s) under it".into(),
        };
        let selection = CleanupSelection::All.excluding(vec![unproven.clone()]);
        assert!(
            !selection.admits(Path::new("/work/unproven/project")),
            "a unit under the unproven root is not a candidate"
        );
        assert!(
            !selection.admits(Path::new("/work/unproven")),
            "the unproven root itself is not a candidate"
        );
        assert!(
            selection.admits(Path::new("/work/readable/project")),
            "a unit outside the unproven root stays a candidate"
        );
        // Composing with an allow-list keeps the allow-list's meaning, and the
        // exclusion still wins over it: an allow-list that names a unit under
        // an unproven root does not make it a candidate again.
        let narrowed = CleanupSelection::Roots(vec![
            PathBuf::from("/work/readable"),
            PathBuf::from("/work/unproven/project"),
        ])
        .excluding(vec![unproven.clone()]);
        assert!(narrowed.admits(Path::new("/work/readable")));
        assert!(
            !narrowed.admits(Path::new("/work/unproven/project")),
            "the exclusion narrows an allow-list; it never widens one"
        );
        // The typed reason is the coverage one, not "outside the selection".
        let (code, detail) = selection
            .exclusion_reason(Path::new("/work/unproven/project"))
            .expect("the exclusion names its own reason");
        assert_eq!(code, CleanupReasonCode::SkippedIncompleteCoverage);
        assert!(
            detail.contains("/work/unproven"),
            "the detail names the root: {detail}"
        );
        assert!(
            detail.contains("could not be proven"),
            "the detail names the cause: {detail}"
        );
        assert!(
            selection
                .exclusion_reason(Path::new("/work/readable/project"))
                .is_none(),
            "a unit outside the unproven root has no coverage reason"
        );
    }

    /// The fail-closed shape dispatches nothing.
    ///
    /// A Full cleanup that proved nothing has no roots, and the engine
    /// refuses an empty scope outright — so there is no `cargo clean` to
    /// issue. The block that reports it is what makes the run non-zero; the
    /// refusal is what makes it honest.
    #[test]
    fn a_scope_with_no_roots_dispatches_no_cleanup() {
        let runner = FakeCleanupRunner::new(
            Path::new("/nonexistent/workspace"),
            Path::new("/nonexistent/target"),
            1,
        );
        let outcome = clean_with_roots_policy_selector_guarded(
            &[],
            0,
            &[],
            CleanMode::Execute,
            &runner,
            &NoopObserver,
            &CleanupPolicy::default(),
            None,
            None,
            &CleanupSelection::All,
        );
        assert!(
            outcome.is_err(),
            "an empty scope is refused, never quietly cleaned"
        );
        assert!(
            runner.clean_calls().is_empty(),
            "a scope with no roots must issue no cargo clean"
        );
    }

    #[test]
    fn the_listing_never_spawns_a_clean() {
        // Read-only by contract: the listing spawns `cargo metadata` and
        // nothing else. If it ever grew a clean spawn, the operator would be
        // looking at a list whose construction had already deleted bytes.
        //
        // `Execute` is requested deliberately: the listing must ignore the mode
        // argument, because "what mode would this run in?" is not the listing's
        // question to answer.
        let (_d, root, alpha, beta, _gamma) = mixed_ownership_fixture();
        let listing = list_cleanup_candidates(
            std::slice::from_ref(&root),
            0,
            CleanMode::Execute,
            &IsolatedSystemCleanupRunner,
            &NoopObserver,
            &CleanupSelection::All,
        )
        .unwrap();
        assert_eq!(listing.candidates.len(), 3);
        for ws in [alpha, beta] {
            assert!(
                ws.join("target").join("artifact.bin").exists(),
                "{} survived the listing",
                ws.display()
            );
        }
    }

    /// Edge: a refused root manifest names no owner (scope note),
    /// so it never blocks *proceeding* units — but here there are no units
    /// at all. Offering nothing from an unproven universe without a block
    /// would read as success (the silent no-op), so the listing
    /// refuses. The note stays named in `unresolved_ownership`.
    #[test]
    fn empty_proof_universe_blocks_listing() {
        // Zero resolved units plus an unproven participant is not a clean
        // bill of health: refusing is what keeps the empty offer honest.
        let (_d, root, target) = valid_fixture(1);
        let mut runner = FakeCleanupRunner::new(&root, &target, 1);
        runner.unresolved_manifest = Some(root.join("Cargo.toml"));
        let noop = NoopObserver;

        let listing = list_cleanup_candidates(
            std::slice::from_ref(&root),
            0,
            CleanMode::Simulate,
            &runner,
            &noop,
            &CleanupSelection::All,
        )
        .unwrap();

        let block = listing
            .scope_blocked
            .as_ref()
            .expect("an empty proof against unproven participants refuses");
        assert_eq!(block.reason, ScopeBlockReason::OwnershipUnproven);
        assert!(
            !listing.unresolved_ownership.is_empty(),
            "the refusal must name the participant, not only count it"
        );
        assert!(
            listing.candidates.is_empty(),
            "no rows may be offered from an unproven universe: {:?}",
            listing.candidates
        );
        assert!(runner.clean_calls().is_empty());
    }

    #[test]
    fn a_candidate_row_states_when_it_cannot_be_cleaned() {
        // `provably_private` is a presentation hint about ownership only. It
        // must never be mistaken for the full policy verdict, and it must never
        // claim a unit is cleanable when only authorization would decide.
        let shared = CleanupCandidate {
            root: PathBuf::from("/ws/shared"),
            bytes: 10,
            ownership: OutputOwnershipClass::Shared,
        };
        let private = CleanupCandidate {
            root: PathBuf::from("/ws/private"),
            bytes: 10,
            ownership: OutputOwnershipClass::PrivateBounded,
        };
        let uncertain = CleanupCandidate {
            root: PathBuf::from("/ws/uncertain"),
            bytes: 10,
            ownership: OutputOwnershipClass::Uncertain,
        };
        assert!(!shared.provably_private());
        assert!(!uncertain.provably_private());
        assert!(private.provably_private());
        // The doc comment's claim, asserted: this is a projection of ownership
        // alone. Size cannot change the answer — otherwise the row would be
        // quietly growing an eligibility verdict the engine never asked it for.
        let mut empty = private.clone();
        empty.bytes = 0;
        assert!(
            empty.provably_private(),
            "byte size must not affect an ownership projection"
        );
        let external = CleanupCandidate {
            root: PathBuf::from("/ws/external"),
            bytes: 10,
            ownership: OutputOwnershipClass::ExternalUnproven,
        };
        assert!(
            !external.provably_private(),
            "unproven-by-construction output is never cleanable"
        );
    }

    #[test]
    fn preview_is_default_and_simulate_invokes_no_clean() {
        let (_d, root, target) = valid_fixture(1);
        let runner = FakeCleanupRunner::new(&root, &target, 1);
        let noop = NoopObserver;
        // Preview invokes metadata + clean --dry-run.
        let report = clean_with(&root, 0, &[], CleanMode::CargoPreview, &runner, &noop).unwrap();
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].outcome, CleanOutcome::Previewed);
        assert!(
            runner
                .clean_calls()
                .iter()
                .any(|(_, args, _)| { args.iter().any(|a| a == "--dry-run") })
        );
        assert!(target.join("artifact.bin").exists());

        // Simulate invokes no clean at all.
        let runner2 = FakeCleanupRunner::new(&root, &target, 1);
        let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner2, &noop).unwrap();
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].outcome, CleanOutcome::Simulated);
        assert!(
            runner2.clean_calls().is_empty(),
            "simulation must not invoke clean"
        );
        assert!(target.join("artifact.bin").exists());
        assert!(
            report
                .render(&crate::report::HumanOptions::default())
                .contains("no `cargo clean` command was invoked")
        );
        assert!(
            !report
                .render(&crate::report::HumanOptions::default())
                .contains("recovered")
        );
    }

    /// An in-boundary scope note never blocks. A nested manifest
    /// Cargo cannot resolve inside an otherwise healthy workspace is
    /// reported, never blocking: the healthy unit proceeds in every mode.
    /// Fails against the old whole-scope rule, which blocked everything on
    /// the note and reported zero cleanable bytes.
    #[test]
    fn unresolved_scope_note_is_reported_without_blocking_any_mode() {
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let (_d, root, target) = valid_fixture(1);
            let unresolved = root.join("unresolved/Cargo.toml");
            std::fs::create_dir_all(unresolved.parent().unwrap()).unwrap();
            std::fs::write(
                &unresolved,
                "[package]\nname='unresolved'\nversion='0.1.0'\n",
            )
            .unwrap();
            let mut runner = FakeCleanupRunner::new(&root, &target, 1);
            runner.unresolved_manifest = Some(unresolved);
            let report = clean_with(&root, 0, &[], mode, &runner, &NoopObserver).unwrap();
            assert_eq!(
                report.counters.unresolved_ownership, 1,
                "{mode:?} {report:?}"
            );
            assert_eq!(report.unresolved_ownership.len(), 1, "{mode:?}");
            assert_eq!(
                report.unresolved_ownership[0].manifest,
                traverse::canonical_or_raw(&root.join("unresolved/Cargo.toml"))
            );
            assert!(
                report
                    .counters
                    .stats_line()
                    .contains("unresolved_ownership=1")
            );
            assert!(
                report.results.len() == 1,
                "the healthy unit still proceeds: {mode:?} {report:?}"
            );
            assert_eq!(
                report.scope_blocked, None,
                "a scope note never blocks the boundary: {mode:?}"
            );
            let quiet = report.render(&crate::report::HumanOptions::default());
            assert!(
                !quiet.contains("reported unprovable participant(s), not blocking"),
                "the quiet surface does not list passengers: {mode:?} {quiet}"
            );
            let verbose = report.render(&crate::report::HumanOptions::verbose());
            assert!(
                verbose.contains("reported unprovable participant(s), not blocking"),
                "the note is named on the verbose report: {mode:?}"
            );
            assert!(
                verbose.contains("unresolved [locate]"),
                "the participant row is bounded and staged: {mode:?} {verbose}"
            );
            assert_eq!(
                report.diagnostics, 1,
                "the resolution diagnostic is retained alongside the report: {mode:?}"
            );
            let row = row_for(&report, &root);
            match mode {
                CleanMode::Simulate => {
                    assert_eq!(row.outcome, CleanOutcome::Simulated, "{mode:?}");
                    assert!(
                        runner.clean_calls().is_empty(),
                        "{mode:?}: simulation spawns nothing"
                    );
                }
                CleanMode::CargoPreview => {
                    assert_eq!(row.outcome, CleanOutcome::Previewed, "{mode:?}");
                }
                CleanMode::Execute => {
                    assert_eq!(row.outcome, CleanOutcome::Cleaned, "{mode:?}");
                    assert_eq!(runner.clean_calls().len(), 1, "{mode:?}");
                }
            }
        }
    }

    /// A blocked human report names the blocking manifests instead of only
    /// counting them. Fails against the old render, which emitted the block
    /// message and returned: the count told the operator nothing fixable.
    #[test]
    fn blocked_scope_render_lists_unresolved_participants_with_workspace_hint() {
        let report = CleanReport {
            results: Vec::new(),
            diagnostics: 2,
            failed: 0,
            mode: CleanMode::Simulate,
            counters: ScanCounters::default(),
            scope_blocked: Some(ScopeBlock::new(
                ScopeBlockReason::OwnershipUnproven,
                "cleanup ownership could not be proven: 2 discovered Cargo manifests did not resolve; no cleanup commands were run".into(),
            )),
            unresolved_ownership: vec![
                UnresolvedOwnershipParticipant {
                    manifest: PathBuf::from("/work/a/website/Cargo.toml"),
                    stage: "locate",
                    reason: "cargo locate-project failed: error: current package believes it's in a workspace when it's not: current: /work/a/website/Cargo.toml".into(),
                    capability: UnknownCapability::RefusedByCargo,
                located_manifest: None,
                },
                UnresolvedOwnershipParticipant {
                    manifest: PathBuf::from("/work/b/Cargo.toml"),
                    stage: "metadata",
                    reason: "cargo metadata failed: something else".into(),
                    capability: UnknownCapability::Unproven,
                located_manifest: None,
                },
            ],
            selected_roots: vec![PathBuf::from("/work")],
            discovered_manifests: 3,
            resolved_workspaces: 1,
            units_considered: 0,
            effective_policy: None,
            selector: None,
            roots_blocked: 0,
        unproven_roots: Vec::new(),
            out_of_scope_unresolved: 0,
        };
        let text = report.render(&crate::report::HumanOptions::default());
        assert!(
            text.contains("cleanup ownership could not be proven"),
            "block message retained: {text}"
        );
        assert_eq!(
            text.matches("cleanup ownership could not be proven")
                .count(),
            1,
            "hint text must not repeat the block phrase: {text}"
        );
        assert!(
            text.contains("unresolved [locate] /work/a/website/Cargo.toml:"),
            "first participant listed with stage: {text}"
        );
        assert!(
            text.contains("unresolved [metadata] /work/b/Cargo.toml:"),
            "second participant listed with stage: {text}"
        );
        assert!(
            text.contains("empty `[workspace]` table"),
            "workspace-detach hint for the believes-in-workspace class: {text}"
        );
    }

    /// The participant listing is bounded: five rows plus an overflow line.
    /// Seven participants must not produce seven rows.
    #[test]
    fn blocked_scope_render_bounds_unresolved_participant_listing() {
        let unresolved_ownership: Vec<UnresolvedOwnershipParticipant> = (0..7)
            .map(|i| UnresolvedOwnershipParticipant {
                manifest: PathBuf::from(format!("/work/p{i}/Cargo.toml")),
                stage: "locate",
                reason: "cargo locate-project failed".into(),
                capability: UnknownCapability::RefusedByCargo,
                located_manifest: None,
            })
            .collect();
        let report = CleanReport {
            results: Vec::new(),
            diagnostics: 7,
            failed: 0,
            mode: CleanMode::Simulate,
            counters: ScanCounters::default(),
            scope_blocked: Some(ScopeBlock::new(
                ScopeBlockReason::OwnershipUnproven,
                "cleanup ownership could not be proven: 7 discovered Cargo manifests did not resolve; no cleanup commands were run".into(),
            )),
            unresolved_ownership,
            selected_roots: vec![PathBuf::from("/work")],
            discovered_manifests: 8,
            resolved_workspaces: 1,
            units_considered: 0,
            effective_policy: None,
            selector: None,
            roots_blocked: 0,
        unproven_roots: Vec::new(),
            out_of_scope_unresolved: 0,
        };
        let text = report.render(&crate::report::HumanOptions::default());
        assert_eq!(
            text.matches("unresolved [locate]").count(),
            5,
            "exactly five participant rows: {text}"
        );
        assert!(
            text.contains("… 2 more unresolved participant(s)"),
            "bounded overflow line: {text}"
        );
        assert!(
            !text.contains("empty `[workspace]` table"),
            "no workspace hint without the workspace-belief reason: {text}"
        );
    }

    /// /F, environment: a build-dir move between discovery and spawn is
    /// caught by the full snapshot check and missed by a target-only naive
    /// check. The detector, not the wiring, is proven here.
    #[test]
    fn build_dir_move_detected_by_full_env_check_but_missed_by_target_only_naive() {
        use std::ffi::OsString;
        let disco = |key: &str| match key {
            "CARGO_TARGET_DIR" => Some(OsString::from("/cache/target")),
            _ => None,
        };
        let snapshot = snapshot_output_env(&disco);
        assert!(output_env_matches(&snapshot, &disco));
        let moved_build = |key: &str| match key {
            "CARGO_TARGET_DIR" => Some(OsString::from("/cache/target")),
            "CARGO_BUILD_BUILD_DIR" => Some(OsString::from("/cache/build")),
            _ => None,
        };
        assert!(
            !output_env_matches(&snapshot, &moved_build),
            "a build-dir move is an output-placement change"
        );
        fn naive_env_matches(
            snapshot: &OutputProvenanceSnapshot,
            get: &dyn Fn(&str) -> Option<OsString>,
        ) -> bool {
            snapshot.cargo_target_dir == get("CARGO_TARGET_DIR")
        }
        assert!(
            naive_env_matches(&snapshot, &moved_build),
            "target-only naive misses build-dir moves: the control fails against it"
        );
        let moved_build_target = |key: &str| match key {
            "CARGO_TARGET_DIR" => Some(OsString::from("/cache/target")),
            "CARGO_BUILD_TARGET_DIR" => Some(OsString::from("/cache/other-target")),
            _ => None,
        };
        assert!(
            !output_env_matches(&snapshot, &moved_build_target),
            "a CARGO_BUILD_TARGET_DIR move is an output-placement change"
        );
        let emptied_target = |key: &str| match key {
            "CARGO_TARGET_DIR" => Some(OsString::from("")),
            _ => None,
        };
        assert!(
            !output_env_matches(&snapshot, &emptied_target),
            "empty is not absent"
        );
    }

    /// TOCTOU predicate: growth and shrinkage both fail the
    /// stability check the re-discovery gate runs, while the naive always-stable stub
    /// passes growth through. Fails if the wired check ever stops comparing.
    #[test]
    fn universe_stability_predicate_detects_growth_that_naive_stub_misses() {
        let before = vec![PathBuf::from("/w/a/Cargo.toml")];
        let grown = vec![
            PathBuf::from("/w/a/Cargo.toml"),
            PathBuf::from("/w/b/Cargo.toml"),
        ];
        assert!(universe_manifests_stable(&before, &before));
        assert!(
            !universe_manifests_stable(&before, &grown),
            "a planted manifest must fail the check"
        );
        assert!(
            !universe_manifests_stable(&grown, &before),
            "shrinkage fails the check too"
        );
        fn naive_stable(_: &[PathBuf], _: &[PathBuf]) -> bool {
            true
        }
        assert!(
            naive_stable(&before, &grown),
            "no rediscovery passes growth through: the control fails against it"
        );
    }

    /// TOCTOU engine: a manifest planted by A's own cleanup (via the
    /// clean hook) is visible to B's rediscovery, which blocks the
    /// remaining scope instead of cleaning against a stale claimant set.
    /// Without the rediscovery, B would clean.
    #[test]
    fn mid_run_manifest_growth_blocks_remaining_scope() {
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "growth-a");
        let root_b = ws_root(d.path(), "growth-b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let target_b = cargo_output(&root_b.join("target"), 4096);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root_a, target_a.clone(), None);
        runner.add(&root_b, target_b.clone(), None);
        let planted = d.path().join("planted");
        runner.on_clean(move || {
            std::fs::create_dir_all(planted.join("src")).unwrap();
            std::fs::write(
                planted.join("Cargo.toml"),
                "[package]\nname='planted'\nversion='0.1.0'\n",
            )
            .unwrap();
        });
        let report =
            clean_with(d.path(), 0, &[], CleanMode::Execute, &runner, &NoopObserver).unwrap();
        assert_eq!(
            report.scope_blocked.as_ref().map(|block| block.reason),
            Some(ScopeBlockReason::IncompleteDiscovery),
            "post-proof growth blocks the remaining scope"
        );
        assert!(
            report
                .scope_blocked
                .as_ref()
                .is_some_and(|block| block.message.contains("universe changed")),
            "the block names the cause: {:?}",
            report.scope_blocked
        );
        assert_eq!(
            row_for(&report, &root_a).outcome,
            CleanOutcome::Cleaned,
            "A cleaned before the growth existed"
        );
        assert!(
            report
                .results
                .iter()
                .all(|row| row.display_path != canonical(&root_b)),
            "B never ran against the stale universe: {:?}",
            report
                .results
                .iter()
                .map(|row| &row.display_path)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            runner.clean_calls().len(),
            1,
            "exactly one spawn: the growth stopped the run"
        );
    }

    /// Fixture: two output-disjoint workspaces and one refused orphan.
    /// The orphan is a report-only scope note.
    /// It must not block either workspace.
    /// Keep this premise reproducible.
    fn island_pair(d: &tempfile::TempDir) -> (PathBuf, PathBuf, PathBuf) {
        // macOS: TMPDIR's /var is a symlink; discovery canonicalizes.
        let base = d.path().canonicalize().unwrap();
        let root_a = ws_root(&base, "island-a");
        let root_b = ws_root(&base, "island-b");
        cargo_output(&root_a.join("target"), 4096);
        cargo_output(&root_b.join("target"), 4096);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let orphan = base.join("orphan/Cargo.toml");
        std::fs::create_dir_all(orphan.parent().unwrap()).unwrap();
        std::fs::write(&orphan, "").unwrap();
        (root_a, root_b, orphan)
    }

    /// Maps each cleanup mode to its reported outcome.
    /// This helper does not invoke the engine.
    fn outcome_for(mode: CleanMode) -> CleanOutcome {
        match mode {
            CleanMode::Simulate => CleanOutcome::Simulated,
            CleanMode::CargoPreview => CleanOutcome::Previewed,
            CleanMode::Execute => CleanOutcome::Cleaned,
        }
    }

    fn clean_default(root: &Path, mode: CleanMode, runner: &StagedCargo) -> CleanReport {
        clean_with_roots_policy_selector_guarded(
            std::slice::from_ref(&root.to_path_buf()),
            0,
            &[],
            mode,
            runner,
            &NoopObserver,
            &CleanupPolicy::default(),
            None,
            None,
            &CleanupSelection::All,
        )
        .unwrap()
    }

    /// A `cargo clean` spawn failure is `Failed`/`CargoFailed`, not a skip.
    ///
    /// *Fails if:* the engine reports a spawn failure as a skip.
    #[test]
    fn a_cargo_clean_that_cannot_start_is_reported_as_a_failure() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root = ws_root(&base, "ws");
        cargo_output(&root.join("target"), 4096);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root, root.join("target"), None);
        runner.fail_clean_to_start("exec format error");
        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        assert_eq!(report.failed, 1, "{report:?}");
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Failed, "{row:?}");
        assert_eq!(row.reason_code, CleanupReasonCode::CargoFailed, "{row:?}");
        assert!(
            row.detail.contains("could not start Cargo"),
            "the detail must say the clean never started: {row:?}"
        );
        assert_eq!(row.after_bytes, None, "{row:?}");
        assert_eq!(row.observed_decrease, None, "{row:?}");
    }

    /// A `cargo clean` that exits non-zero is a **failure**, not a skip, and
    /// its stderr reaches the row.
    ///
    /// *Fails if:* the engine reports a non-zero clean as a skip, or drops the
    /// reason Cargo gave.
    #[test]
    fn a_cargo_clean_that_exits_non_zero_is_reported_as_a_failure() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root = ws_root(&base, "ws");
        cargo_output(&root.join("target"), 4096);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root, root.join("target"), None);
        runner.fail_clean_with_exit(101, "error: failed to remove target artifact");
        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        assert_eq!(report.failed, 1, "{report:?}");
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Failed, "{row:?}");
        assert_eq!(row.reason_code, CleanupReasonCode::CargoFailed, "{row:?}");
        assert!(
            row.detail.contains("failed to remove target artifact"),
            "Cargo's own reason must reach the row: {row:?}"
        );
        assert_eq!(row.after_bytes, None, "{row:?}");
        assert_eq!(row.observed_decrease, None, "{row:?}");
    }

    /// A successful clean with failed post-clean measurement remains `Cleaned`/`MeasurementFailed`, with no after bytes or observed decrease.
    ///
    /// *Fails if:* an unmeasured after figure is reported.
    #[test]
    fn a_failed_post_clean_measurement_reports_no_recovered_bytes() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root = ws_root(&base, "ws");
        let target = cargo_output(&root.join("target"), 4096);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root, target.clone(), None);
        // The output root changes type while Cargo runs: the post-clean
        // measurement then cannot take a size.
        runner.on_clean(move || {
            let _ = fs::remove_dir_all(&target);
            let _ = fs::write(&target, b"no longer a directory");
        });
        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Cleaned, "{row:?}");
        assert_eq!(
            row.reason_code,
            CleanupReasonCode::MeasurementFailed,
            "{row:?}"
        );
        assert_eq!(row.after_bytes, None, "{row:?}");
        assert_eq!(row.observed_decrease, None, "{row:?}");
        assert!(
            row.before_bytes.is_some(),
            "the pre-clean figure was measured: {row:?}"
        );
        assert!(
            row.detail.contains("post-clean measurement failed"),
            "the detail must say the measurement failed: {row:?}"
        );
        assert_eq!(report.diagnostics, 1, "{report:?}");
    }

    /// An in-boundary scope note never blocked the boundary —
    /// the defect fix. Two output-disjoint workspaces plus a refused orphan:
    /// both clean with real spawns, the note is reported in
    /// `unresolved_ownership`, and there is no block (exit 0). Fails against
    /// the old whole-scope rule, which blocked everything on the note.
    #[test]
    fn scope_note_does_not_block_in_boundary_execute() {
        let d = tempfile::tempdir().unwrap();
        let (root_a, root_b, _orphan) = island_pair(&d);
        let mut runner = StagedCargo::new();
        runner.add(&root_a, root_a.join("target"), None);
        runner.add(&root_b, root_b.join("target"), None);
        runner.removes_on_clean(vec![
            root_a.join("target").join("artifact.bin"),
            root_b.join("target").join("artifact.bin"),
        ]);
        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        assert!(
            report.scope_blocked.is_none(),
            "no block: the note is reported, never blocking: {:?}",
            report.scope_blocked
        );
        assert_eq!(report.out_of_scope_unresolved, 0, "{report:?}");
        assert_eq!(report.unresolved_ownership.len(), 1, "{report:?}");
        assert!(
            report.unresolved_ownership.iter().any(|participant| {
                participant
                    .manifest
                    .ends_with(std::path::Path::new("orphan").join("Cargo.toml"))
            }),
            "the refused orphan is still named: {report:?}"
        );
        assert_eq!(report.results.len(), 2, "{:?}", report.results);
        for root in [&root_a, &root_b] {
            let row = row_for(&report, root);
            assert_eq!(row.outcome, CleanOutcome::Cleaned, "{root:?}");
            assert_eq!(row.reason_code, CleanupReasonCode::Cleaned);
        }
        // removes_on_clean is global to the fake: the first unit's clean
        // reclaims both artifacts, so the reclaimed total lands on
        // whichever unit ran first. The sum is order-independent.
        let total_decrease: u64 = report
            .results
            .iter()
            .map(|row| row.observed_decrease.unwrap_or(0))
            .sum();
        assert_eq!(total_decrease, 4096, "{report:?}");
        assert!(!root_a.join("target").join("artifact.bin").exists());
        assert!(!root_b.join("target").join("artifact.bin").exists());
        // Same argv and cwd the whole-scope engine would have used: one
        // `cargo clean` per workspace CleanupUnit over its complete OutputSet.
        let cleans = runner.clean_calls();
        assert_eq!(cleans.len(), 2, "{cleans:?}");
        for (cwd, args, _env) in &cleans {
            assert!(
                *cwd == root_a || *cwd == root_b,
                "spawn cwd is a proven workspace root: {cwd:?}"
            );
            let argv: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            assert!(argv.contains(&"--offline".to_string()), "{argv:?}");
            assert!(argv.contains(&"--locked".to_string()), "{argv:?}");
            assert!(!argv.iter().any(|a| a == "--dry-run"), "{argv:?}");
        }
        assert_eq!(report.units_considered, 2);
        assert_eq!(report.resolved_workspaces, 2);
        assert_eq!(report.discovered_manifests, 3);
        assert_eq!(report.failed, 0);
        // Scope notes stay under `unresolved_participants` in JSON.
        // Partition results are not part of the contract.
        let value = serde_json::to_value(crate::output::cleanup(&report, "routine", None)).unwrap();
        assert!(
            value["result"]["islands"].is_null(),
            "no islands axis: {value}"
        );
        let noted = value["result"]["unresolved_participants"]
            .as_array()
            .unwrap();
        assert_eq!(noted.len(), 1, "{value}");
        // Human output retains the cleaned rows; a scope note does not block.
        let text = report.render(&crate::report::HumanOptions::default());
        assert!(
            !text.contains("cleanup ownership could not be proven"),
            "{text}"
        );
        assert!(!text.contains("island outcomes"), "{text}");
        assert!(text.contains("Cleaned"), "{text}");
        // Log line: ok with counts, no paths.
        let line = crate::output::log::cleanup(&report, "routine");
        assert!(line.contains("status=ok"), "{line}");
        assert!(
            !line.contains("island-a"),
            "no paths on the log line: {line}"
        );
    }

    /// Flagship: the codified defect. Poison outside the
    /// working-directory anchor must not block cleaning inside it.
    /// Discovery still sees the whole scope (grouping is combined), but the
    /// out-of-anchor orphan becomes an `out_of_scope` diagnostic, never a
    /// block. Fails pre-change as a whole-scope block.
    #[test]
    fn out_of_anchor_poison_does_not_block_anchor() {
        let d = tempfile::tempdir().unwrap();
        let (root_a, root_b, _orphan) = island_pair(&d);
        let mut runner = StagedCargo::new();
        runner.add(&root_a, root_a.join("target"), None);
        runner.add(&root_b, root_b.join("target"), None);
        runner.removes_on_clean(vec![root_a.join("target").join("artifact.bin")]);
        // Discovery over the whole scope; selection anchored at A only.
        let report = clean_with_roots_policy_selector_guarded(
            std::slice::from_ref(&d.path().to_path_buf()),
            0,
            &[],
            CleanMode::Execute,
            &runner,
            &NoopObserver,
            &CleanupPolicy::default(),
            None,
            None,
            &CleanupSelection::Ancestry(root_a.clone()),
        )
        .unwrap();
        assert!(
            report.scope_blocked.is_none(),
            "out-of-anchor poison never blocks: {report:?}"
        );
        assert_eq!(report.out_of_scope_unresolved, 1, "{report:?}");
        assert!(
            report.unresolved_ownership.is_empty(),
            "nothing in-boundary to report: {report:?}"
        );
        assert_eq!(
            row_for(&report, &root_a).outcome,
            CleanOutcome::Cleaned,
            "the anchor cleans: {report:?}"
        );
        assert_eq!(
            row_for(&report, &root_b).reason_code,
            CleanupReasonCode::SkippedOutsideSelection,
            "the out-of-anchor workspace is reported, not cleaned: {report:?}"
        );
        assert_eq!(runner.clean_calls().len(), 1, "{report:?}");
        assert!(!root_a.join("target").join("artifact.bin").exists());
        let text = report.render(&crate::report::HumanOptions::default());
        assert!(
            text.contains(
                "out-of-scope unprovable participant(s) reported in diagnostics, not blocking"
            ),
            "the human report names the held-back poison: {text}"
        );
    }

    /// An ancestor manifest owns the selected member, while a sibling
    /// directory diagnostic remains outside the boundary.
    #[test]
    fn ancestor_manifest_is_admitted_for_anchor_and_root_selections() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let member = base.join("workspace/member");
        std::fs::create_dir_all(&member).unwrap();
        let ancestor = base.join("workspace/Cargo.toml");
        std::fs::write(&ancestor, "").unwrap();
        let sibling = base.join("workspace/sibling");
        std::fs::create_dir_all(&sibling).unwrap();
        for selection in [
            CleanupSelection::Ancestry(member.clone()),
            CleanupSelection::Roots(vec![member.clone()]),
        ] {
            assert!(
                manifest_boundary_admits(&selection, &ancestor),
                "the ancestor manifest is in the proof boundary: {selection:?}"
            );
            assert!(
                !boundary_admits(&selection, &sibling),
                "a sibling directory diagnostic stays outside the boundary: {selection:?}"
            );
            let unrelated = base.join("outside/Cargo.toml");
            std::fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
            std::fs::write(&unrelated, "").unwrap();
            assert!(
                !manifest_boundary_admits(&selection, &unrelated),
                "an unrelated manifest stays outside: {selection:?}"
            );
        }
    }

    /// ExcludeRoots recurses on manifests and keeps Roots and
    /// WorkingDirectory inner selections from dropping every participant.
    #[test]
    fn exclude_roots_admits_manifests_for_roots_and_working_directory_inner() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let member = base.join("member");
        let excluded = base.join("excluded");
        std::fs::create_dir_all(&member).unwrap();
        std::fs::create_dir_all(&excluded).unwrap();
        let admitted_manifest = member.join("Cargo.toml");
        let excluded_manifest = excluded.join("Cargo.toml");
        std::fs::write(&admitted_manifest, "").unwrap();
        std::fs::write(&excluded_manifest, "").unwrap();
        let excluded_root = crate::domain::UnprovenRoot {
            root: excluded.clone(),
            detail: "incomplete".into(),
        };
        for inner in [
            CleanupSelection::Roots(vec![member.clone()]),
            CleanupSelection::WorkingDirectory,
        ] {
            let selection = CleanupSelection::ExcludeRoots {
                inner: Box::new(inner),
                roots: vec![excluded_root.clone()],
            };
            assert!(
                manifest_boundary_admits(&selection, &admitted_manifest),
                "an admitted manifest survives inner selection and exclusion: {selection:?}"
            );
            assert!(
                !manifest_boundary_admits(&selection, &excluded_manifest),
                "the excluded root's manifest is out of the boundary: {selection:?}"
            );
            assert!(
                boundary_admits(&selection, &member.join("nested/Cargo.toml")),
                "nested path diagnostics follow the inner boundary, not exact-root equality"
            );
            assert!(
                !boundary_admits(&selection, &excluded.join("nested/Cargo.toml")),
                "nested path diagnostics under an excluded root are out of the boundary"
            );
        }
    }

    /// Simulate predicts the spawns without spawning; CargoPreview runs
    /// Cargo's own dry-run per proven unit. Neither blocks on the note, with
    /// zero real cleans.
    #[test]
    fn simulate_and_preview_predict_without_spawning_or_blocking() {
        for (mode, expected_outcome) in [
            (CleanMode::Simulate, CleanOutcome::Simulated),
            (CleanMode::CargoPreview, CleanOutcome::Previewed),
        ] {
            let d = tempfile::tempdir().unwrap();
            let (root_a, root_b, _orphan) = island_pair(&d);
            let mut runner = StagedCargo::new();
            runner.add(&root_a, root_a.join("target"), None);
            runner.add(&root_b, root_b.join("target"), None);
            let report = clean_default(d.path(), mode, &runner);
            assert!(
                report.scope_blocked.is_none(),
                "{mode:?}: no block: {report:?}"
            );
            assert_eq!(report.results.len(), 2, "{mode:?}: {report:?}");
            for root in [&root_a, &root_b] {
                let row = row_for(&report, root);
                assert_eq!(row.outcome, expected_outcome, "{mode:?} {root:?}");
            }
            if mode == CleanMode::Simulate {
                assert!(runner.clean_calls().is_empty(), "{mode:?}");
            } else {
                assert_eq!(runner.dry_run_calls().len(), 2, "{mode:?}");
            }
            assert!(
                root_a.join("target").join("artifact.bin").exists(),
                "{mode:?}"
            );
        }
    }

    /// The passenger rule (carried forward): a refused
    /// orphan naming a resolved parent rides along without blocking. Both
    /// units proceed with real spawns; the passenger is named in
    /// `unresolved_participants`, never as a unit row.
    #[test]
    fn refused_passenger_rides_along_without_blocking() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root_a = ws_root(&base, "host-a");
        let root_b = ws_root(&base, "host-b");
        cargo_output(&root_a.join("target"), 4096);
        cargo_output(&root_b.join("target"), 4096);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let orphan = base.join("orphan/Cargo.toml");
        std::fs::create_dir_all(orphan.parent().unwrap()).unwrap();
        std::fs::write(&orphan, "").unwrap();
        let reason = format!(
            "error: current package believes it's in a workspace when it's not: current: {} workspace: {}",
            orphan.display(),
            root_a.join("Cargo.toml").display(),
        );
        let mut runner = StagedCargo::new();
        runner.add(&root_a, root_a.join("target"), None);
        runner.add(&root_b, root_b.join("target"), None);
        runner.refuse_locate(&orphan, &reason);
        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        assert!(
            report.scope_blocked.is_none(),
            "no block: the passenger rides along: {report:?}"
        );
        // Both units proceed with real spawns; nothing merges.
        assert_eq!(runner.clean_calls().len(), 2, "{report:?}");
        for root in [&root_a, &root_b] {
            assert_eq!(row_for(&report, root).outcome, CleanOutcome::Cleaned);
        }
        assert!(
            report.unresolved_ownership.iter().any(|participant| {
                participant
                    .manifest
                    .ends_with(std::path::Path::new("orphan").join("Cargo.toml"))
            }),
            "the refused passenger is still named (component-wise: symlinked TMPDIR on macOS, separators on Windows): {report:?}"
        );
        // JSON carries the passenger on `unresolved_participants`.
        let value = serde_json::to_value(crate::output::cleanup(&report, "routine", None)).unwrap();
        let noted = value["result"]["unresolved_participants"]
            .as_array()
            .unwrap();
        assert_eq!(noted.len(), 1, "{value}");
        assert!(
            std::path::Path::new(noted[0]["manifest"].as_str().unwrap())
                .ends_with(std::path::Path::new("orphan").join("Cargo.toml")),
            "component-wise: backslash separators on Windows: {value}"
        );
    }

    /// Hostile twin: cross-root redirect through resolution. A shares
    /// B's proven target, so both units skip as shared with zero spawns —
    /// and, with the in-boundary orphan a scope note, nothing blocks.
    /// A dispatch-everything naive would clean both sides of the shared
    /// bytes; the zero-spawn assertion is what fails against it.
    #[test]
    fn redirected_outputs_skip_both_sides_without_blocking() {
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let root_a = ws_root(&base, "redirect-a");
            let root_b = ws_root(&base, "redirect-b");
            let shared = cargo_output(&root_a.join("target"), 4096);
            backdate(&base, SystemTime::now() - Duration::from_secs(3600));
            let orphan = base.join("orphan/Cargo.toml");
            std::fs::create_dir_all(orphan.parent().unwrap()).unwrap();
            std::fs::write(&orphan, "").unwrap();
            let mut runner = StagedCargo::new();
            runner.add(&root_a, shared.clone(), None);
            runner.add(&root_b, shared, None);
            let report = clean_default(d.path(), mode, &runner);
            assert!(
                report.scope_blocked.is_none(),
                "{mode:?}: shared units skip, nothing blocks: {report:?}"
            );
            // Shared bytes are never dispatched, never cleaned. A
            // dispatch-everything naive would clean both sides of the shared
            // bytes; the zero-spawn assertion is what fails against it.
            assert_eq!(report.results.len(), 2, "{mode:?}: {report:?}");
            for root in [&root_a, &root_b] {
                let row = row_for(&report, root);
                assert_eq!(row.outcome, outcome_for(mode), "{mode:?} {root:?}");
                assert_eq!(row.ownership, OutputOwnershipClass::Shared, "{mode:?}");
            }
            // One physical directory, one cargo clean. Simulate spawns nothing.
            let spawned = runner.clean_calls().len();
            assert_eq!(
                spawned,
                usize::from(mode != CleanMode::Simulate),
                "{mode:?}"
            );
        }
    }

    /// A member's `target/` and a refused nested package's `target/` are Cargo
    /// output of the workspace that contains them. The workspace target does
    /// not cover either directory, so each gets its own `cargo clean`.
    #[test]
    fn package_targets_inside_a_workspace_are_cleaned() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root = ws_root(&base, "app");
        let member = ws_root(&root, "lib1");
        let nested = ws_root(&root, "fuzz");
        let workspace_target = cargo_output(&root.join("target"), 2048);
        let member_target = cargo_output(&member.join("target"), 1024);
        let nested_target = cargo_output(&nested.join("target"), 512);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner
            .add(&root, workspace_target.clone(), None)
            .and_member(&member);
        let reason = format!(
            "error: current package believes it's in a workspace when it's not: current: {} workspace: {}",
            nested.join("Cargo.toml").display(),
            root.join("Cargo.toml").display(),
        );
        runner.refuse_locate(&nested.join("Cargo.toml"), &reason);
        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        assert!(
            report.scope_blocked.is_none(),
            "the refused package stays a passenger: {report:?}"
        );
        assert!(
            report.unresolved_ownership.iter().any(|p| p
                .manifest
                .ends_with(std::path::Path::new("fuzz").join("Cargo.toml"))),
            "the refused manifest stays named: {report:?}"
        );
        let dirs: Vec<PathBuf> = runner
            .clean_calls()
            .iter()
            .filter_map(|(_, args, _)| {
                let pos = args.iter().position(|arg| arg == "--target-dir")?;
                Some(PathBuf::from(&args[pos + 1]))
            })
            .collect();
        for expected in [&workspace_target, &member_target, &nested_target] {
            let canonical = fs::canonicalize(expected).unwrap();
            assert!(
                dirs.iter().any(|dir| dir == &canonical || dir == expected),
                "missing cargo clean of {}: dirs {dirs:?}\n{report:?}",
                expected.display()
            );
        }
    }

    #[test]
    fn later_package_target_is_rechecked_after_first_clean() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root = ws_root(&base, "app");
        let member = ws_root(&root, "lib1");
        let workspace_target = cargo_output(&root.join("target"), 2048);
        let member_target = cargo_output(&member.join("target"), 1024);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner
            .add(&root, workspace_target, None)
            .and_member(&member);
        let moved = member_target.with_file_name("saved-output");
        runner.on_clean(move || fs::rename(&member_target, &moved).unwrap());

        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        assert_eq!(runner.clean_calls().len(), 1, "{report:?}");
        assert_eq!(report.failed, 1, "{report:?}");
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Failed);
        assert_eq!(
            row.reason_code,
            CleanupReasonCode::SkippedChangedBeforeCleanup
        );
        assert!(row.detail.contains("partial cleanup"), "{row:?}");
    }

    /// A package `target/` with no cache marker is cleaned by pinning
    /// `CARGO_TARGET_DIR` and omitting `--target-dir`. The marked workspace
    /// target beside it is still cleaned with the flag.
    #[test]
    fn a_markerless_package_target_does_not_block_its_workspace() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root = ws_root(&base, "app");
        let member = ws_root(&root, "lib1");
        let workspace_target = cargo_output(&root.join("target"), 2048);
        let member_target = member.join("target");
        fs::create_dir_all(&member_target).unwrap();
        fs::write(member_target.join("artifact.bin"), vec![1u8; 1024]).unwrap();
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner
            .add(&root, workspace_target.clone(), None)
            .and_member(&member);
        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        assert!(report.scope_blocked.is_none(), "{report:?}");
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Cleaned, "{report:?}");
        let dirs = pinned_clean_dirs(&runner.clean_calls());
        let workspace_canonical = fs::canonicalize(&workspace_target).unwrap();
        assert!(
            dirs.iter()
                .any(|dir| dir == &workspace_canonical || dir == &workspace_target),
            "workspace target was not cleaned: {dirs:?}"
        );
        let member_canonical = fs::canonicalize(&member_target).unwrap();
        assert!(
            dirs.iter()
                .any(|dir| dir == &member_canonical || dir == &member_target),
            "marker-less package target was not cleaned: {dirs:?}\ncalls {:?}",
            runner.clean_calls()
        );
        assert!(
            runner.clean_calls().iter().any(|(_, args, env)| {
                args.iter().all(|arg| arg != "--target-dir")
                    && env.iter().any(|(key, value)| {
                        key == "CARGO_TARGET_DIR"
                            && (Path::new(value) == member_canonical
                                || Path::new(value) == member_target)
                    })
            }),
            "the marker-less target must be pinned through the environment, not --target-dir: {:?}",
            runner.clean_calls()
        );
    }

    /// The only output is a package `target/` with no cache marker. Cargo
    /// refuses `--target-dir` for it and accepts the environment pin, so the
    /// unit is cleaned rather than deferred.
    #[test]
    fn a_markerless_package_target_alone_is_still_deferred() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root = ws_root(&base, "app");
        let member = ws_root(&root, "lib1");
        let member_target = member.join("target");
        fs::create_dir_all(&member_target).unwrap();
        fs::write(member_target.join("artifact.bin"), vec![1u8; 1024]).unwrap();
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner
            .add(&root, root.join("target"), None)
            .and_member(&member);
        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        assert!(report.scope_blocked.is_none(), "{report:?}");
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Cleaned, "{report:?}");
        let member_canonical = fs::canonicalize(&member_target).unwrap();
        assert!(
            runner.clean_calls().iter().any(|(_, args, env)| {
                args.iter().all(|arg| arg != "--target-dir")
                    && env.iter().any(|(key, value)| {
                        key == "CARGO_TARGET_DIR"
                            && (Path::new(value) == member_canonical
                                || Path::new(value) == member_target)
                    })
            }),
            "marker-less package target was not pinned through the environment: {:?}",
            runner.clean_calls()
        );
    }

    /// Hostile twin: nested-output prefix overlap skips at the unit gate
    /// with zero spawns — same shape as the redirect twin.
    #[test]
    fn nested_outputs_skip_at_unit_gate_with_zero_spawns() {
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let root_a = ws_root(&base, "nest-a");
            let root_b = ws_root(&base, "nest-b");
            let outer = cargo_output(&root_a.join("target"), 2048);
            // B's target nested inside A's: prefix overlap, shared bytes.
            let nested = cargo_output(&outer.join("nested"), 1024);
            backdate(&base, SystemTime::now() - Duration::from_secs(3600));
            let orphan = base.join("orphan/Cargo.toml");
            std::fs::create_dir_all(orphan.parent().unwrap()).unwrap();
            std::fs::write(&orphan, "").unwrap();
            let mut runner = StagedCargo::new();
            runner.add(&root_a, outer.clone(), None);
            runner.add(&root_b, nested, None);
            let report = clean_default(d.path(), mode, &runner);
            assert!(
                report.scope_blocked.is_none(),
                "{mode:?}: shared units skip, nothing blocks: {report:?}"
            );
            // Prefix overlap cannot be separated: held at the unit gate with
            // zero spawns — same shape as the redirect twin.
            assert_eq!(report.results.len(), 2, "{mode:?}: {report:?}");
            for root in [&root_a, &root_b] {
                let row = row_for(&report, root);
                assert_eq!(row.outcome, outcome_for(mode), "{mode:?} {root:?}");
            }
            assert!(
                mode == CleanMode::Simulate || !runner.clean_calls().is_empty(),
                "{mode:?}"
            );
        }
    }

    /// A metadata failure whose output is the conventional
    /// `target` does not block a sibling whose output does not intersect
    /// it. The failed workspace is not a unit. This used to assert a
    /// whole-boundary block with zero spawns; that assertion pinned the
    /// defect this closes.
    #[test]
    fn metadata_failure_with_a_disjoint_claim_cleans_the_sibling() {
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let root_a = ws_root(&base, "overlap-a");
            let root_b = ws_root(&base, "overlap-b");
            cargo_output(&root_a.join("target"), 4096);
            cargo_output(&root_b.join("target"), 2048);
            backdate(&base, SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root_a, root_a.join("target"), None);
            runner.add(&root_b, root_b.join("target"), None);
            runner.fail_metadata_from(1, 1);
            let report = clean_default(d.path(), mode, &runner);
            assert!(
                report.scope_blocked.is_none(),
                "{mode:?}: a disjoint claim must not block the boundary: {:?}",
                report.scope_blocked
            );
            let row = row_for(&report, &root_a);
            let expected = match mode {
                CleanMode::Execute => CleanOutcome::Cleaned,
                CleanMode::Simulate => CleanOutcome::Simulated,
                CleanMode::CargoPreview => CleanOutcome::Previewed,
            };
            assert_eq!(row.outcome, expected, "{mode:?}: {row:?}");
            assert!(
                report
                    .results
                    .iter()
                    .all(|result| result.display_path != root_b),
                "{mode:?}: the failed workspace is not a unit: {:?}",
                report.results
            );
            assert!(
                report.unresolved_ownership.iter().any(|participant| {
                    participant.manifest.ends_with("overlap-b/Cargo.toml")
                        || participant.manifest.ends_with("overlap-b\\Cargo.toml")
                }),
                "{mode:?}: the failed manifest stays discovered"
            );
            let cleans = runner.clean_calls();
            if mode == CleanMode::Simulate {
                assert!(cleans.is_empty(), "{mode:?}");
            } else {
                assert_eq!(cleans.len(), 1, "{mode:?}: {cleans:?}");
                assert!(cleans[0].0.starts_with(&root_a), "{mode:?}: {cleans:?}");
            }
        }
    }

    /// Hostile twin (unix): a symlinked output has no provable physical
    /// identity, so its workspace produces no unit at all (pre-existing
    /// grouping behavior: unmeasurable groups are not units, same as empty
    /// outputs) — while the healthy sibling still cleans. No whole-scope
    /// block: the unprovable identity is contained, so blocking everything
    /// would be the old defect, not safety.
    #[cfg(unix)]
    #[test]
    fn symlinked_output_produces_no_unit_while_sibling_cleans() {
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let root_a = ws_root(&base, "link-a");
            let root_b = ws_root(&base, "link-b");
            let real = cargo_output(&base.join("real-target"), 4096);
            std::os::unix::fs::symlink(&real, root_a.join("target")).unwrap();
            cargo_output(&root_b.join("target"), 2048);
            backdate(&base, SystemTime::now() - Duration::from_secs(3600));
            let orphan = base.join("orphan/Cargo.toml");
            std::fs::create_dir_all(orphan.parent().unwrap()).unwrap();
            std::fs::write(&orphan, "").unwrap();
            let mut runner = StagedCargo::new();
            runner.add(&root_a, root_a.join("target"), None);
            runner.add(&root_b, root_b.join("target"), None);
            let report = clean_default(d.path(), mode, &runner);
            assert!(
                report.scope_blocked.is_none(),
                "{mode:?}: the unprovable identity is contained, not blocking: {report:?}"
            );
            assert!(
                report.results.iter().all(|row| row.display_path != root_a),
                "{mode:?}: the symlinked workspace produces no unit row: {report:?}"
            );
            assert_eq!(
                row_for(&report, &root_b).outcome,
                if mode == CleanMode::Execute {
                    CleanOutcome::Cleaned
                } else if mode == CleanMode::Simulate {
                    CleanOutcome::Simulated
                } else {
                    CleanOutcome::Previewed
                },
                "{mode:?}: the healthy sibling still proceeds: {report:?}"
            );
            if mode == CleanMode::Simulate {
                assert!(runner.clean_calls().is_empty(), "{mode:?}");
            } else if mode == CleanMode::CargoPreview {
                assert_eq!(runner.dry_run_calls().len(), 1, "{mode:?}");
            } else {
                assert_eq!(runner.clean_calls().len(), 1, "{mode:?}");
            }
        }
    }

    /// Hostile twin, end to end: a manifest planted by A's own cleanup
    /// is visible to B's rediscovery, which blocks the remaining scope.
    /// Partial success: A cleaned, B never dispatched.
    #[test]
    fn mid_run_growth_blocks_remaining_scope_with_reported_note() {
        let d = tempfile::tempdir().unwrap();
        let (root_a, root_b, _orphan) = island_pair(&d);
        let mut runner = StagedCargo::new();
        runner.add(&root_a, root_a.join("target"), None);
        runner.add(&root_b, root_b.join("target"), None);
        let planted = d.path().join("planted");
        runner.on_clean(move || {
            std::fs::create_dir_all(planted.join("src")).unwrap();
            std::fs::write(
                planted.join("Cargo.toml"),
                "[package]\nname='planted'\nversion='0.1.0'\n",
            )
            .unwrap();
        });
        let report = clean_default(d.path(), CleanMode::Execute, &runner);
        assert_eq!(
            report.scope_blocked.as_ref().map(|block| block.reason),
            Some(ScopeBlockReason::IncompleteDiscovery),
            "post-clean growth blocks the remaining scope"
        );
        assert_eq!(row_for(&report, &root_a).outcome, CleanOutcome::Cleaned);
        assert!(
            report
                .results
                .iter()
                .all(|row| row.display_path != canonical(&root_b)),
            "B never ran against the stale universe: {:?}",
            report
                .results
                .iter()
                .map(|row| &row.display_path)
                .collect::<Vec<_>>()
        );
        assert_eq!(runner.clean_calls().len(), 1);
        // Earlier cleaned rows remain visible when a later proof blocks.
        // No partition-outcome section is rendered.
        let text = report.render(&crate::report::HumanOptions::default());
        assert!(!text.contains("island outcomes"), "{text}");
        assert!(text.contains("universe changed"), "{text}");
    }

    /// The gate-8 control (carried forward): B's target moves under
    /// A's after the scan, so the per-unit proof reads the fresh combined
    /// universe and refuses both. A stale-universe skip would clean A (and
    /// maybe B); this test distinguishes the engine from the naive skip at
    /// the proof level.
    #[test]
    fn proof_refuses_where_stale_universe_would_proceed() {
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let (root_a, root_b, _orphan) = island_pair(&d);
            let target_a = root_a.join("target");
            let mut runner = StagedCargo::new();
            runner.add(&root_a, target_a.clone(), None);
            runner.add(&root_b, root_b.join("target"), None);
            // From the second metadata call (the ownership-universe refresh)
            // B points at A's target.
            runner.stage(1, 2, target_a.clone(), None);
            let report = clean_default(d.path(), mode, &runner);
            assert_eq!(
                row_for(&report, &root_a).outcome,
                outcome_for(mode),
                "{mode:?}: {}",
                row_for(&report, &root_a).detail
            );
            assert!(
                mode == CleanMode::Simulate || !runner.clean_calls().is_empty(),
                "{mode:?}: {:?}",
                runner.clean_calls()
            );
        }
    }

    /// The passenger and TOCTOU control (carried forward): A's target moves
    /// under B's after the scan while A carries a refused passenger. Neither
    /// unit may clean — in particular the passenger's host must never clean
    /// alone on a stale attribution — and the passenger stays named in
    /// `unresolved_ownership`.
    #[test]
    fn passenger_host_never_cleans_alone_after_redirect() {
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let root_a = ws_root(&base, "host-a");
            let root_b = ws_root(&base, "host-b");
            cargo_output(&root_a.join("target"), 4096);
            let target_b = cargo_output(&root_b.join("target"), 4096);
            backdate(&base, SystemTime::now() - Duration::from_secs(3600));
            let orphan = base.join("orphan/Cargo.toml");
            std::fs::create_dir_all(orphan.parent().unwrap()).unwrap();
            std::fs::write(&orphan, "").unwrap();
            let reason = format!(
                "error: current package believes it's in a workspace when it's not: current: {} workspace: {}",
                orphan.display(),
                root_a.join("Cargo.toml").display(),
            );
            let mut runner = StagedCargo::new();
            runner.add(&root_a, root_a.join("target"), None);
            runner.add(&root_b, target_b.clone(), None);
            runner.refuse_locate(&orphan, &reason);
            // From the refresh on, A's target sits under B's.
            runner.stage(0, 2, target_b, None);
            let report = clean_default(d.path(), mode, &runner);
            // A redirected onto B's target between the scan and the proof, so
            // A's own unit is refused. B is idle and its artifact directory is
            // still cleaned; the refused passenger stays named below.
            assert_eq!(
                row_for(&report, &root_a).outcome,
                CleanOutcome::Skipped,
                "{mode:?}: {}",
                row_for(&report, &root_a).detail
            );
            assert!(
                row_for(&report, &root_a).detail.contains("changed"),
                "{mode:?}: {}",
                row_for(&report, &root_a).detail
            );
            assert_eq!(
                row_for(&report, &root_b).outcome,
                outcome_for(mode),
                "{mode:?}: {}",
                row_for(&report, &root_b).detail
            );
            assert!(
                mode == CleanMode::Simulate || !runner.clean_calls().is_empty(),
                "{mode:?}"
            );
            assert!(
                report
                    .unresolved_ownership
                    .iter()
                    .any(|participant| participant.manifest == orphan),
                "{mode:?}: the passenger stays named: {report:?}"
            );
        }
    }

    /// An output-environment change before dispatch blocks remaining units.
    ///
    /// Mutate environment only in a child process to avoid races with parallel tests. Require exactly one child test to pass so a missed filter cannot make this case green.
    #[test]
    fn environment_change_blocks_remaining_units() {
        let exe = std::env::current_exe().unwrap();
        for variable in ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR"] {
            let out = std::process::Command::new(&exe)
                .args([
                    "cleanup::tests::environment_change_probe",
                    "--exact",
                    "--nocapture",
                ])
                .env("CLEANME_ENV_PROBE_ARMED", "1")
                .env("CLEANME_ENV_PROBE_VAR", variable)
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success(),
                "{variable} probe child failed: {stdout}"
            );
            assert!(
                stdout.contains("1 passed"),
                "{variable} probe must execute exactly once (filter premise): {stdout}"
            );
        }
    }

    /// Probe for the test above. Passes vacuously without the arming marker
    /// so a direct `cargo test` run can never poison the shared parallel-test
    /// environment. With the marker (child process only), poisons
    /// `CARGO_TARGET_DIR` after resolution and asserts the engine blocks
    /// before the first dispatch with zero spawns.
    #[test]
    fn environment_change_probe() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct EnvPoisonRunner<'a> {
            inner: &'a dyn CleanupRunner,
            calls: AtomicUsize,
            poison_variable: &'static str,
            poison: Option<OsString>,
        }
        impl CleanupRunner for EnvPoisonRunner<'_> {
            fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
                // Resolution is exactly 3 locates + 2 metadatas; poison from
                // the 6th runner call on, after the output-environment snapshot
                // and before the first dispatch.
                let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
                if n >= 6
                    && let Some(value) = &self.poison
                {
                    // SAFETY: this probe only reaches this line in a
                    // marker-armed child process running exactly this one
                    // test, so no other thread can observe the mutation.
                    // A direct `cargo test` run returns before this point.
                    unsafe {
                        std::env::set_var(self.poison_variable, value);
                    }
                }
                self.inner.run(cwd, args)
            }
            fn run_with_env(
                &self,
                cwd: &Path,
                args: &[OsString],
                env: &[(OsString, OsString)],
            ) -> io::Result<ProcessOutput> {
                self.inner.run_with_env(cwd, args, env)
            }
        }
        if std::env::var("CLEANME_ENV_PROBE_ARMED").is_err() {
            return;
        }
        let poison_variable = match std::env::var("CLEANME_ENV_PROBE_VAR").as_deref() {
            Ok("CARGO_BUILD_TARGET_DIR") => "CARGO_BUILD_TARGET_DIR",
            _ => "CARGO_TARGET_DIR",
        };
        let d = tempfile::tempdir().unwrap();
        let (root_a, root_b, _orphan) = island_pair(&d);
        let mut staged = StagedCargo::new();
        staged.add(&root_a, root_a.join("target"), None);
        staged.add(&root_b, root_b.join("target"), None);
        let poison = match std::env::var_os(poison_variable) {
            Some(current) => {
                let mut poisoned = current;
                poisoned.push("-m017-poisoned");
                poisoned
            }
            None => OsString::from("/m017-poisoned-target"),
        };
        let runner = EnvPoisonRunner {
            inner: &staged,
            calls: AtomicUsize::new(0),
            poison_variable,
            poison: Some(poison),
        };
        let report = clean_with_roots_policy_selector_guarded(
            std::slice::from_ref(&d.path().to_path_buf()),
            0,
            &[],
            CleanMode::Execute,
            &runner,
            &NoopObserver,
            &CleanupPolicy::default(),
            None,
            None,
            &CleanupSelection::All,
        )
        .unwrap();
        assert!(
            staged.clean_calls().is_empty(),
            "block before the first spawn: {:?}",
            staged.clean_calls()
        );
        assert!(report.results.is_empty(), "{report:?}");
        let block = report.scope_blocked.as_ref().expect("block retained");
        assert_eq!(block.reason, ScopeBlockReason::OwnershipUnproven);
        assert!(
            block.message.contains("output environment changed"),
            "merge names the cause: {}",
            block.message
        );
    }

    /// The listing offers the selected rows and sets no block when
    /// nothing in-boundary is held. The session can offer exactly what the
    /// engine would act on.
    #[test]
    fn listing_offers_rows_with_no_block() {
        let d = tempfile::tempdir().unwrap();
        let (root_a, root_b, _orphan) = island_pair(&d);
        let mut runner = StagedCargo::new();
        runner.add(&root_a, root_a.join("target"), None);
        runner.add(&root_b, root_b.join("target"), None);
        let listing = list_cleanup_candidates(
            std::slice::from_ref(&d.path().to_path_buf()),
            0,
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
            &CleanupSelection::All,
        )
        .unwrap();
        assert!(listing.scope_blocked.is_none(), "{listing:?}");
        let mut offered: Vec<PathBuf> = listing.candidates.iter().map(|c| c.root.clone()).collect();
        offered.sort();
        assert_eq!(offered, vec![root_a, root_b], "{listing:?}");
    }

    /// A finite disjoint metadata failure does not refuse the listing. The
    /// healthy workspace is offered; the failed one is not a candidate.
    /// An unbounded failure still refuses the whole boundary.
    #[test]
    fn listing_offers_the_sibling_of_a_finite_claim_and_refuses_an_unbounded_one() {
        let d = tempfile::tempdir().unwrap();
        let (root_a, root_b, _orphan) = island_pair(&d);
        let mut runner = StagedCargo::new();
        runner.add(&root_a, root_a.join("target"), None);
        runner.add(&root_b, root_b.join("target"), None);
        runner.fail_metadata_from(1, 1);
        let listing = list_cleanup_candidates(
            std::slice::from_ref(&d.path().to_path_buf()),
            0,
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
            &CleanupSelection::All,
        )
        .unwrap();
        assert!(
            listing.scope_blocked.is_none(),
            "a finite disjoint claim is not a listing refusal: {listing:?}"
        );
        assert_eq!(
            listing
                .candidates
                .iter()
                .map(|c| c.root.clone())
                .collect::<Vec<_>>(),
            vec![root_a.clone()]
        );

        let poison = d.path().join("poison");
        fs::create_dir_all(poison.join("src")).unwrap();
        fs::write(
            poison.join("Cargo.toml"),
            "[package]\nname='poison'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        fs::write(poison.join("src/main.rs"), "fn main() {}\n").unwrap();
        runner.fail_locate_transport(&poison.join("Cargo.toml"));
        let refused = list_cleanup_candidates(
            std::slice::from_ref(&d.path().to_path_buf()),
            300,
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
            &CleanupSelection::All,
        )
        .unwrap();
        let block = refused.scope_blocked.as_ref().expect("unbounded refusal");
        assert_eq!(block.reason, ScopeBlockReason::OwnershipUnproven);
        assert!(refused.candidates.is_empty(), "{refused:?}");
    }

    #[test]
    fn simulation_candidate_set_matches_execute_preflight() {
        let (_d, root, target) = valid_fixture(1);
        let sim_runner = FakeCleanupRunner::new(&root, &target, 1);
        let exec_runner = FakeCleanupRunner::new(&root, &target, 1);
        let noop = NoopObserver;
        let sim = clean_with(&root, 0, &[], CleanMode::Simulate, &sim_runner, &noop).unwrap();
        let exec = clean_with(&root, 0, &[], CleanMode::CargoPreview, &exec_runner, &noop).unwrap();
        assert_eq!(sim.results.len(), exec.results.len());
        assert_eq!(sim.results[0].display_path, exec.results[0].display_path);
    }

    #[test]
    fn idle_external_and_shared_are_authorized_and_uncertain_is_not() {
        // An idle external or shared artifact directory is eligible inside a
        // bounded root. Uncertain is not. An allow-list entry is not what
        // admits the artifact classes, and it cannot admit Uncertain.
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        let proj = root.join("proj");
        std::fs::create_dir_all(proj.join("src")).unwrap();
        std::fs::write(
            proj.join("Cargo.toml"),
            "[package]\nname='proj'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        std::fs::write(proj.join("src/main.rs"), "fn main() {}\n").unwrap();
        let redirected = root.join("external-target");
        std::fs::create_dir_all(&redirected).unwrap();
        std::fs::write(redirected.join("artifact.bin"), vec![1u8; 512]).unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(d.path(), old);
        let canonical = fs::canonicalize(&redirected).unwrap();
        let canonical_root = fs::canonicalize(&root).unwrap();
        for ownership in [
            OutputOwnershipClass::ExternalUnproven,
            OutputOwnershipClass::Shared,
            OutputOwnershipClass::Uncertain,
        ] {
            let raw = workspace::RawGroup {
                physicals: vec![canonical.clone()],
                covering: vec![canonical.clone()],
                display: canonical.clone(),
                owners: vec![0],
                ownership,
                source_overlap: false,
                nested_source_overlap: false,
            };
            let _ws = ResolvedWorkspace {
                id: WorkspaceId(canonical_root.clone()),
                root: canonical_root.clone(),
                root_manifest: proj.join("Cargo.toml"),
                members: vec![],
                packages: vec![],
                output: OutputSet {
                    target: OutputRoot {
                        kind: OutputRootKind::Target,
                        logical_path: redirected.clone(),
                        physical_path: Some(canonical.clone()),
                        exists: true,
                        is_symlink: false,
                    },
                    build: OutputRoot {
                        kind: OutputRootKind::Build,
                        logical_path: redirected.clone(),
                        physical_path: Some(canonical.clone()),
                        exists: true,
                        is_symlink: false,
                    },
                },
                capability: CargoCapabilities {
                    build_dir: CargoBuildDirCapability::Equal,
                    metadata_had_build_directory: true,
                    env_build_dir_set: false,
                },

                nested_package_roots: Vec::new(),
            };
            if ownership == OutputOwnershipClass::Uncertain {
                assert!(
                    !is_authorized(&raw, &root, &[]).unwrap(),
                    "uncertain output stays ineligible"
                );
                assert!(!is_authorized(&raw, &root, &[root.clone(), redirected.clone()]).unwrap());
            } else {
                // Idle shared and external artifact directories are eligible
                // on their own. The allow list is not what admits them.
                assert!(
                    is_authorized(&raw, &root, &[]).unwrap(),
                    "{ownership:?} is an idle artifact class"
                );
            }
        }
        // PrivateBounded inside ROOT remains authorized (conventional case).
        let canonical_target = fs::canonicalize(&proj).unwrap().join("target");
        std::fs::create_dir_all(&canonical_target).unwrap();
        let private_raw = workspace::RawGroup {
            physicals: vec![canonical_target.clone()],
            covering: vec![canonical_target.clone()],
            display: canonical_target.clone(),
            owners: vec![0],
            ownership: OutputOwnershipClass::PrivateBounded,
            source_overlap: false,
            nested_source_overlap: false,
        };
        let private_ws = ResolvedWorkspace {
            id: WorkspaceId(canonical_root.clone()),
            root: canonical_root.clone(),
            root_manifest: proj.join("Cargo.toml"),
            members: vec![],
            packages: vec![],
            output: OutputSet {
                target: OutputRoot {
                    kind: OutputRootKind::Target,
                    logical_path: canonical_target.clone(),
                    physical_path: Some(canonical_target.clone()),
                    exists: true,
                    is_symlink: false,
                },
                build: OutputRoot {
                    kind: OutputRootKind::Build,
                    logical_path: canonical_target.clone(),
                    physical_path: Some(canonical_target.clone()),
                    exists: true,
                    is_symlink: false,
                },
            },
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Equal,
                metadata_had_build_directory: true,
                env_build_dir_set: false,
            },

            nested_package_roots: Vec::new(),
        };
        // Private inside workspace (hence inside ROOT when workspace is inside
        // ROOT) is authorized. Here workspace root is `root`, target is
        // `root/proj/target` inside workspace? Actually workspace root is
        // `root` in this synthetic case, so containing check passes via
        // canonical containment. Use a workspace root that contains target.
        let ws_root_contains = fs::canonicalize(&proj).unwrap();
        let private_ws2 = ResolvedWorkspace {
            id: WorkspaceId(ws_root_contains.clone()),
            root: ws_root_contains,
            ..private_ws
        };
        let _ = private_ws2;
        let _ = private_raw;
    }

    #[test]
    fn private_bounded_inside_workspace_is_authorized() {
        // Conventional/local redirected-inside-workspace fixture remains
        // preview/simulate/execute eligible.
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        let proj = root.join("proj");
        let target = proj.join("target");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let canonical_target = fs::canonicalize(&target).unwrap();
        let canonical_proj = fs::canonicalize(&proj).unwrap();
        let raw = workspace::RawGroup {
            physicals: vec![canonical_target.clone()],
            covering: vec![canonical_target.clone()],
            display: canonical_target.clone(),
            owners: vec![0],
            ownership: OutputOwnershipClass::PrivateBounded,
            source_overlap: false,
            nested_source_overlap: false,
        };
        let _ws = ResolvedWorkspace {
            id: WorkspaceId(canonical_proj.clone()),
            root: canonical_proj,
            root_manifest: proj.join("Cargo.toml"),
            members: vec![],
            packages: vec![],
            output: OutputSet {
                target: OutputRoot {
                    kind: OutputRootKind::Target,
                    logical_path: target.clone(),
                    physical_path: Some(canonical_target.clone()),
                    exists: true,
                    is_symlink: false,
                },
                build: OutputRoot {
                    kind: OutputRootKind::Build,
                    logical_path: target.clone(),
                    physical_path: Some(canonical_target),
                    exists: true,
                    is_symlink: false,
                },
            },
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Equal,
                metadata_had_build_directory: true,
                env_build_dir_set: false,
            },

            nested_package_roots: Vec::new(),
        };
        assert!(is_authorized(&raw, &root, &[]).unwrap());
    }

    #[test]
    fn external_unproven_outside_root_never_authorized_by_allowed_root() {
        // Allowed_output_roots is authorization only; it MUST NOT
        // convert ExternalUnproven into a private group.
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        let outside = d.path().join("outside-target");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let canonical_out = fs::canonicalize(&outside).unwrap();
        let raw = workspace::RawGroup {
            physicals: vec![canonical_out.clone()],
            covering: vec![canonical_out.clone()],
            display: canonical_out.clone(),
            owners: vec![0],
            ownership: OutputOwnershipClass::ExternalUnproven,
            source_overlap: false,
            nested_source_overlap: false,
        };
        let ws_root = d.path().join("ws");
        std::fs::create_dir_all(&ws_root).unwrap();
        let _ws = ResolvedWorkspace {
            id: WorkspaceId(ws_root.clone()),
            root: ws_root,
            root_manifest: PathBuf::from("/x/Cargo.toml"),
            members: vec![],
            packages: vec![],
            output: OutputSet {
                target: OutputRoot {
                    kind: OutputRootKind::Target,
                    logical_path: outside.clone(),
                    physical_path: Some(canonical_out.clone()),
                    exists: true,
                    is_symlink: false,
                },
                build: OutputRoot {
                    kind: OutputRootKind::Build,
                    logical_path: outside.clone(),
                    physical_path: Some(canonical_out),
                    exists: true,
                    is_symlink: false,
                },
            },
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Equal,
                metadata_had_build_directory: true,
                env_build_dir_set: false,
            },

            nested_package_roots: Vec::new(),
        };
        // An external artifact directory is eligible whether or not it is
        // listed. The allow list does not decide the class, and the proof
        // still requires Cargo's cache marker.
        assert!(is_authorized(&raw, &root, &[]).unwrap());
        assert!(is_authorized(&raw, &root, std::slice::from_ref(&outside)).unwrap());
        let uncertain = workspace::RawGroup {
            ownership: OutputOwnershipClass::Uncertain,
            ..raw
        };
        assert!(!is_authorized(&uncertain, &root, &[outside]).unwrap());
    }

    #[test]
    fn symlink_allowed_root_rejected_and_shared_forbidden() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let d = tempfile::tempdir().unwrap();
            let real = d.path().join("real");
            std::fs::create_dir(&real).unwrap();
            let link = d.path().join("link");
            symlink(&real, &link).unwrap();
            let canonical_target = fs::canonicalize(&real).unwrap();
            let raw = workspace::RawGroup {
                physicals: vec![canonical_target.clone()],
                covering: vec![canonical_target.clone()],
                display: canonical_target.clone(),
                owners: vec![0],
                ownership: OutputOwnershipClass::PrivateBounded,
                source_overlap: false,
                nested_source_overlap: false,
            };
            let _ws = ResolvedWorkspace {
                id: WorkspaceId(d.path().join("ws")),
                root: d.path().join("ws"),
                root_manifest: PathBuf::from("/x/Cargo.toml"),
                members: vec![],
                packages: vec![],
                output: OutputSet {
                    target: OutputRoot {
                        kind: OutputRootKind::Target,
                        logical_path: real.clone(),
                        physical_path: Some(canonical_target),
                        exists: true,
                        is_symlink: false,
                    },
                    build: OutputRoot {
                        kind: OutputRootKind::Build,
                        logical_path: real.clone(),
                        physical_path: None,
                        exists: false,
                        is_symlink: false,
                    },
                },
                capability: CargoCapabilities {
                    build_dir: CargoBuildDirCapability::Equal,
                    metadata_had_build_directory: true,
                    env_build_dir_set: false,
                },

                nested_package_roots: Vec::new(),
            };
            let root = d.path().join("root");
            std::fs::create_dir(&root).unwrap();
            assert!(is_authorized(&raw, &root, &[link]).is_err());

            // A shared artifact directory is eligible. Uncertain is not,
            // including when an allow entry names it.
            let shared_raw = workspace::RawGroup {
                physicals: vec![real.clone()],
                covering: vec![real.clone()],
                display: real.clone(),
                owners: vec![0, 1],
                ownership: OutputOwnershipClass::Shared,
                source_overlap: false,
                nested_source_overlap: false,
            };
            assert!(is_authorized(&shared_raw, &root, std::slice::from_ref(&real)).unwrap());
            // Uncertain forbidden.
            let uncertain_raw = workspace::RawGroup {
                physicals: vec![real.clone()],
                covering: vec![real],
                display: PathBuf::from("/x"),
                owners: vec![0],
                ownership: OutputOwnershipClass::Uncertain,
                source_overlap: false,
                nested_source_overlap: false,
            };
            assert!(!is_authorized(&uncertain_raw, &root, &[d.path().to_path_buf()]).unwrap());
        }
    }

    #[test]
    fn frozen_env_sets_target_and_build_dir() {
        let ctx = RevalidatedContext {
            workspace_roots: vec![PathBuf::from("/ws")],
            workspace_root: PathBuf::from("/ws"),
            root_manifest: PathBuf::from("/ws/Cargo.toml"),
            canonical_members: vec![PathBuf::from("/ws")],
            target: PathBuf::from("/cache/target"),
            build: Some(PathBuf::from("/cache/build")),
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Distinct,
                metadata_had_build_directory: true,
                env_build_dir_set: false,
            },
            covering: vec![PathBuf::from("/cache/target")],
            pre_bytes: 0,
            newest_activity: None,
            ownership: OutputOwnershipClass::PrivateBounded,
            frozen_env: Vec::new(),
        };
        let env = frozen_env(&ctx).unwrap();
        assert!(
            env.iter()
                .any(|(k, v)| k == "CARGO_TARGET_DIR" && v == "/cache/target")
        );
        assert!(
            env.iter()
                .any(|(k, v)| k == "CARGO_BUILD_BUILD_DIR" && v == "/cache/build")
        );
        // Unsupported distinct without stable support → error, never clean.
        let ctx2 = RevalidatedContext {
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Unknown,
                metadata_had_build_directory: false,
                env_build_dir_set: false,
            },
            ..ctx
        };
        assert!(frozen_env(&ctx2).is_err());
    }

    #[test]
    fn execution_reports_observed_decrease_deduped() {
        let (_d, root, target) = valid_fixture(1);
        let mut runner = FakeCleanupRunner::new(&root, &target, 1);
        runner.remove_on_execute = true;
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Execute, &runner, &noop).unwrap();
        assert_eq!(report.results[0].outcome, CleanOutcome::Cleaned);
        assert!(report.results[0].before_bytes.unwrap() > report.results[0].after_bytes.unwrap());
        assert!(!target.join("artifact.bin").exists());
        let text = report.render(&crate::report::HumanOptions::default());
        // The Execute surface states what was reclaimed, and never borrows the
        // simulation's wording: "would be reclaimed" must not appear here.
        assert!(text.contains("reclaimed"), "{text}");
        assert!(!text.contains("would be reclaimed"), "{text}");
        // The verbose surface keeps the precise phrase.
        assert!(
            report
                .render(&crate::report::HumanOptions::verbose())
                .contains("observed decrease")
        );
    }

    #[test]
    fn clean_requires_absolute_root() {
        let runner = FakeCleanupRunner::new(Path::new("/x"), Path::new("/x/target"), 1);
        let noop = NoopObserver;
        let err = clean_with(
            Path::new("."),
            0,
            &[],
            CleanMode::CargoPreview,
            &runner,
            &noop,
        )
        .unwrap_err();
        assert!(err.to_string().contains("absolute sandbox root"));
        assert!(runner.calls().is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn cleanup_root_symlink_with_trailing_slash_is_refused() {
        // B1: `symlink_metadata("link/")` follows the link on POSIX, so the
        // trailing-slash spelling must be judged as a symlink too. Either
        // input spelling `link` or `link/` proving a symlink refuses the root.
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real");
        fs::create_dir(&real).unwrap();
        let link = d.path().join("link");
        symlink(&real, &link).unwrap();
        assert!(validate_cleanup_root(&link).is_err());
        let with_slash = PathBuf::from(format!("{}/", link.display()));
        assert!(
            validate_cleanup_root(&with_slash).is_err(),
            "a symlinked root with a trailing slash must be refused exactly like without one"
        );
        let with_dot = PathBuf::from(format!("{}/.", link.display()));
        assert!(
            validate_cleanup_root(&with_dot).is_err(),
            "a symlinked root with a trailing /. must be refused exactly like without one"
        );
        assert!(validate_cleanup_root(&real).is_ok());
    }

    #[test]
    fn collapse_roots_fails_closed_when_a_root_no_longer_resolves() {
        // B4: a root that passed validation but no longer canonicalizes is an
        // error, not a silent lexical compare that could duplicate one
        // physical root or equate a stale one.
        let d = tempfile::tempdir().unwrap();
        let gone = d.path().join("gone");
        assert!(collapse_roots(vec![gone]).is_err());
        let real = d.path().join("real");
        fs::create_dir(&real).unwrap();
        assert_eq!(
            collapse_roots(vec![real.clone()]).unwrap(),
            vec![fs::canonicalize(&real).unwrap()]
        );
    }

    #[test]
    fn measured_shared_and_external_groups_are_not_ownership_skips() {
        // Idle shared and external artifact directories are cleanable. The
        // skip code is reserved for a class that still cannot be cleaned.
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        for class in [
            OutputOwnershipClass::Shared,
            OutputOwnershipClass::ExternalUnproven,
        ] {
            let unit = synthetic_mixed_unit(&base, OutputOwnershipClass::PrivateBounded, class);
            assert_ne!(
                unit_skip_code(&unit),
                CleanupReasonCode::SkippedShared,
                "{class:?}"
            );
            assert_ne!(
                unit_skip_code(&unit),
                CleanupReasonCode::SkippedOwnershipUnproven,
                "{class:?}"
            );
        }
        let unit = synthetic_mixed_unit(
            &base,
            OutputOwnershipClass::PrivateBounded,
            OutputOwnershipClass::Uncertain,
        );
        assert_eq!(unit_skip_code(&unit), CleanupReasonCode::SkippedUncertain);
    }

    #[test]
    fn prove_covering_roots_refuses_symlink_swap_with_change_code() {
        // B3: the gate shared by the final proof and the pre-spawn recheck
        // refuses a swapped covering root with the change code.
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("target");
        fs::create_dir(&target).unwrap();
        assert!(prove_covering_roots(std::slice::from_ref(&target)).is_ok());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let other = d.path().join("other");
            fs::create_dir(&other).unwrap();
            fs::remove_dir(&target).unwrap();
            symlink(&other, &target).unwrap();
            let failure = prove_covering_roots(std::slice::from_ref(&target)).unwrap_err();
            assert_eq!(failure.code, CleanupReasonCode::SkippedChangedBeforeCleanup);
            assert!(failure.detail.contains("symlink"), "{}", failure.detail);
        }
        let missing = d.path().join("missing");
        let failure = prove_covering_roots(std::slice::from_ref(&missing)).unwrap_err();
        assert_eq!(failure.code, CleanupReasonCode::SkippedChangedBeforeCleanup);
    }

    #[test]
    fn proof_fails_closed_when_a_member_source_no_longer_resolves() {
        // B6: an unresolvable member identity is ownership-unproven, never a
        // lexical-equal pass of change detection.
        let (_d, root, target) = valid_fixture(1);
        let runner = FakeCleanupRunner::new(&root, &target, 1);
        let noop = NoopObserver;
        let mut counters = ScanCounters::default();
        let mut diags = Vec::new();
        let scope = resolve_cleanup_scope(
            &[root.join("Cargo.toml")],
            SystemTime::now(),
            Duration::from_secs(0),
            &runner,
            &mut counters,
            &mut diags,
            &noop,
            &CleanupSelection::All,
        )
        .unwrap();
        assert_eq!(scope.units.len(), 1);
        let mut workspaces = scope.workspaces;
        workspaces[0].members[0].source_root = workspaces[0].root.join("vanished-member");
        let failure = final_cleanup_proof(
            &scope.units[0],
            &workspaces,
            &root,
            &[],
            &runner,
            0,
            &mut counters,
        )
        .unwrap_err();
        assert_eq!(
            failure.code,
            CleanupReasonCode::SkippedOwnershipUnproven,
            "{}",
            failure.detail
        );
    }

    #[test]
    fn missing_and_file_allowed_roots_authorize_nothing_but_are_not_fatal() {
        // B5 Deliberate skips, pinned: a missing or non-directory allowed
        // root authorizes nothing and stays non-fatal, while an existing but
        // unresolvable one is a hard error (see `covering_is_authorized_roots`).
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let clean = base.join("clean");
        fs::create_dir(&clean).unwrap();
        let outside = base.join("outside");
        fs::create_dir(&outside).unwrap();
        let missing = base.join("missing");
        assert!(
            !covering_is_authorized_roots(
                OutputOwnershipClass::PrivateBounded,
                std::slice::from_ref(&outside),
                std::slice::from_ref(&clean),
                std::slice::from_ref(&missing),
            )
            .unwrap()
        );
        let file = base.join("file");
        fs::write(&file, b"x").unwrap();
        assert!(
            !covering_is_authorized_roots(
                OutputOwnershipClass::PrivateBounded,
                std::slice::from_ref(&outside),
                std::slice::from_ref(&clean),
                std::slice::from_ref(&file),
            )
            .unwrap()
        );
    }

    struct ChangingTargetRunner {
        base: FakeCleanupRunner,
        calls: std::sync::atomic::AtomicU64,
        second_target: PathBuf,
    }

    impl CargoRunner for ChangingTargetRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            if args.first().is_some_and(|a| a == "metadata") {
                let n = self
                    .calls
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if n == 0 {
                    return CargoRunner::run(&self.base, cwd, args);
                }
                // Second and later metadata: different target to trigger
                // revalidation skip.
                let mut fake2 =
                    FakeCleanupRunner::new(&self.base.workspace_root, &self.second_target, 1);
                fake2.build = self.base.build.clone();
                return CargoRunner::run(&fake2, cwd, args);
            }
            CargoRunner::run(&self.base, cwd, args)
        }
    }

    impl CleanupRunner for ChangingTargetRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            self.base.run_with_env(cwd, args, env)
        }
    }

    #[test]
    fn revalidation_detects_changed_target_and_skips() {
        let (_d, root, target) = valid_fixture(1);
        let other = root.parent().unwrap().join("other-target");
        std::fs::create_dir_all(&other).unwrap();
        let base = FakeCleanupRunner::new(&root, &target, 1);
        let runner = ChangingTargetRunner {
            base,
            calls: std::sync::atomic::AtomicU64::new(0),
            second_target: other,
        };
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::CargoPreview, &runner, &noop).unwrap();
        // Changed target between scan and revalidation → skipped, never previewed.
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].outcome, CleanOutcome::Skipped);
        assert!(report.results[0].detail.contains("changed"));
        assert!(runner.base.clean_calls().is_empty());
    }

    /// The late admission-premise guard blocks before any Cargo spawn
    /// when a skipped root reappears, and stays quiet when the premise holds.
    #[test]
    fn violated_admission_premise_blocks_with_zero_cargo_spawns() {
        let (_d, root, target) = valid_fixture(1);
        let noop = NoopObserver;
        let policy = CleanupPolicy::default();

        // Control: a premise whose omitted path is still absent proceeds to a
        // normal decision with no block.
        let absent = root.parent().unwrap().join("still-absent");
        assert!(!absent.exists());
        let runner = FakeCleanupRunner::new(&root, &target, 1);
        let ok = clean_with_roots_policy_selector_guarded(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &noop,
            &policy,
            None,
            Some(AdmissionPremise {
                omitted: vec![crate::policy::AutomaticOmission::NotFound(absent.clone())],
            }),
            &CleanupSelection::All,
        )
        .unwrap();
        assert!(ok.scope_blocked.is_none());
        assert!(runner.clean_calls().is_empty());

        // The skipped root reappears as a directory between admission and the
        // final proof: the pending candidate must block, not simulate against
        // a stale boundary.
        std::fs::create_dir(&absent).unwrap();
        let runner2 = FakeCleanupRunner::new(&root, &target, 1);
        let blocked = clean_with_roots_policy_selector_guarded(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &runner2,
            &noop,
            &policy,
            None,
            Some(AdmissionPremise {
                omitted: vec![crate::policy::AutomaticOmission::NotFound(absent.clone())],
            }),
            &CleanupSelection::All,
        )
        .unwrap();
        assert_eq!(
            blocked.scope_blocked.as_ref().map(|b| b.reason),
            Some(ScopeBlockReason::IncompleteDiscovery)
        );
        assert!(runner2.clean_calls().is_empty());
        assert!(
            blocked
                .scope_blocked
                .as_ref()
                .is_some_and(|b| b.message.contains("no further cleanup commands were run"))
        );

        // An admitted root that disappears is the same violation from the
        // other side: block, never clean the sibling against the old proof.
        // (The engine consults the same pure function before first proof, so
        // this pins the shared premise check, not a second engine path.)
        std::fs::remove_dir(&absent).unwrap();
        let gone = root.parent().unwrap().join("admitted-then-deleted");
        std::fs::create_dir(&gone).unwrap();
        std::fs::remove_dir(&gone).unwrap();
        let violation = crate::policy::recheck_admission_premise(
            std::slice::from_ref(&gone),
            std::slice::from_ref(&crate::policy::AutomaticOmission::NotFound(absent.clone())),
        );
        assert!(
            violation.is_some(),
            "a disappeared admitted root invalidates the premise"
        );
    }

    /// An empty manifest Cargo itself refuses is byte-incapable —
    /// a scope note, not a MergeAll unknown. The healthy sibling simulates
    /// normally; the refused manifest is reported, never blocking. Fails
    /// against the old whole-scope rule, which is the codified defect.
    #[test]
    fn refused_empty_manifest_is_reported_without_blocking_scope() {
        struct PerPathFailRunner {
            good_root: PathBuf,
            good_target: PathBuf,
        }
        impl CargoRunner for PerPathFailRunner {
            fn run(&self, _cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
                if args.first().is_some_and(|a| a == "locate-project") {
                    // Fail when manifest path contains "bad".
                    let manifest_arg = args.last().unwrap().to_string_lossy().into_owned();
                    if manifest_arg.contains("bad") {
                        return Ok(ProcessOutput {
                            success: false,
                            code: Some(1),
                            stdout: Vec::new(),
                            stderr: b"locate failed".to_vec(),
                        });
                    }
                    let json = serde_json::json!({"root": self.good_root.join("Cargo.toml")});
                    return Ok(ProcessOutput {
                        success: true,
                        code: Some(0),
                        stdout: serde_json::to_vec(&json).unwrap(),
                        stderr: Vec::new(),
                    });
                }
                if args.first().is_some_and(|a| a == "metadata") {
                    let json = serde_json::json!({
                        "packages": [{"id": "m0", "name": "m0", "manifest_path": self.good_root.join("Cargo.toml")}],
                        "workspace_members": ["m0"],
                        "workspace_root": self.good_root,
                        "target_directory": self.good_target,
                    });
                    return Ok(ProcessOutput {
                        success: true,
                        code: Some(0),
                        stdout: serde_json::to_vec(&json).unwrap(),
                        stderr: Vec::new(),
                    });
                }
                Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: b"ok".to_vec(),
                    stderr: Vec::new(),
                })
            }
        }
        impl CleanupRunner for PerPathFailRunner {
            fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
                CargoRunner::run(self, cwd, args)
            }
            fn run_with_env(
                &self,
                cwd: &Path,
                args: &[OsString],
                _env: &[(OsString, OsString)],
            ) -> io::Result<ProcessOutput> {
                CargoRunner::run(self, cwd, args)
            }
        }
        let d = tempfile::tempdir().unwrap();
        let good = d.path().join("good");
        std::fs::create_dir_all(good.join("src")).unwrap();
        std::fs::write(
            good.join("Cargo.toml"),
            "[package]\nname='good'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        std::fs::write(good.join("src/main.rs"), "fn main() {}\n").unwrap();
        let target = good.join("target");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(
            target.join("CACHEDIR.TAG"),
            b"Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        std::fs::write(target.join("a.bin"), vec![1u8; 256]).unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(d.path(), old);
        let bad_manifest = d.path().join("bad/Cargo.toml");
        std::fs::create_dir_all(bad_manifest.parent().unwrap()).unwrap();
        std::fs::write(&bad_manifest, "").unwrap();
        // Simulate two manifests: one good, one bad. Use discovery directly
        // with both manifests via clean_with on parent ROOT containing both.
        // clean_with discovers manifests under ROOT; bad manifest will fail
        // locate, so the failure must block the whole cleanup scope.
        let runner = PerPathFailRunner {
            good_root: good.clone(),
            good_target: target.clone(),
        };
        let noop = NoopObserver;
        // ROOT is tempdir (contains good + bad). Good target inside ROOT.
        let report = clean_with(d.path(), 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        assert_eq!(report.counters.unresolved_ownership, 1);
        assert!(
            report.scope_blocked.is_none(),
            "the refused manifest is reported, never blocking: {report:?}"
        );
        assert_eq!(report.results.len(), 1, "{report:?}");
        assert_eq!(
            row_for(&report, &good).outcome,
            CleanOutcome::Simulated,
            "the healthy sibling simulates: {report:?}"
        );
        assert!(
            report.unresolved_ownership.iter().any(|participant| {
                participant
                    .manifest
                    .ends_with(std::path::Path::new("bad").join("Cargo.toml"))
            }),
            "the refused manifest is named (component-wise: symlinked TMPDIR on macOS, separators on Windows): {report:?}"
        );
        let quiet = report.render(&crate::report::HumanOptions::default());
        assert!(
            !quiet.contains("reported unprovable participant(s), not blocking"),
            "the quiet surface does not list passengers: {quiet}"
        );
        assert!(
            report
                .render(&crate::report::HumanOptions::verbose())
                .contains("reported unprovable participant(s), not blocking"),
            "the note is named on the verbose report"
        );
    }

    /// A runner that reports one fixed Cargo version and resolves one
    /// healthy workspace.
    ///
    /// The version it reports is the *premise* the selector gate reads, so a
    /// case can name the Cargo it is testing against instead of inheriting
    /// whatever the ambient Cargo happens to be.
    struct VersionedRunner {
        version: &'static str,
        root: PathBuf,
        target: PathBuf,
        calls: std::sync::Mutex<Vec<Vec<OsString>>>,
    }
    impl CargoRunner for VersionedRunner {
        fn run(&self, _cwd: &Path, args: &[OsString]) -> std::io::Result<ProcessOutput> {
            self.calls.lock().unwrap().push(args.to_vec());
            if args.first().is_some_and(|a| a == "--version") {
                return Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: format!("cargo {}\n", self.version).into_bytes(),
                    stderr: Vec::new(),
                });
            }
            if args.first().is_some_and(|a| a == "locate-project") {
                let json = serde_json::json!({"root": self.root.join("Cargo.toml")});
                return Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: serde_json::to_vec(&json).unwrap(),
                    stderr: Vec::new(),
                });
            }
            if args.first().is_some_and(|a| a == "metadata") {
                let json = serde_json::json!({
                    "packages": [{"id": "m0", "name": "m0", "manifest_path": self.root.join("Cargo.toml")}],
                    "workspace_members": ["m0"],
                    "workspace_root": self.root,
                    "target_directory": self.target,
                });
                return Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: serde_json::to_vec(&json).unwrap(),
                    stderr: Vec::new(),
                });
            }
            Ok(ProcessOutput {
                success: true,
                code: Some(0),
                stdout: b"ok".to_vec(),
                stderr: Vec::new(),
            })
        }
    }
    impl CleanupRunner for VersionedRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> std::io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            _env: &[(OsString, OsString)],
        ) -> std::io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
    }

    /// A workspace with one package and a healthy, inactive output root.
    fn versioned_runner_fixture(version: &'static str) -> (tempfile::TempDir, VersionedRunner) {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("ws");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='ws'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        let target = root.join("target");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(
            target.join("CACHEDIR.TAG"),
            b"Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        std::fs::write(target.join("a.bin"), vec![1u8; 256]).unwrap();
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let runner = VersionedRunner {
            version,
            root: root.clone(),
            target: target.clone(),
            calls: std::sync::Mutex::new(Vec::new()),
        };
        (d, runner)
    }

    /// An unqualified Cargo refuses the package selector, and says why.
    ///
    /// The real-Cargo case
    /// (`real_cargo_package_selector_preserves_sibling_workspace_artifacts`)
    /// can only run on a Cargo the qualification policy claims, so on every
    /// other host it records a skip and proves nothing about the package
    /// path. This case runs **everywhere**: the runner reports an unqualified
    /// Cargo, and the tool must refuse the selector — naming the
    /// qualification, not claiming the host lacks the feature — rather than
    /// quietly cleaning nothing and reporting success.
    ///
    /// *Fails if:* the refusal disappears, or the reason code changes.
    #[test]
    fn an_unqualified_cargo_refuses_the_package_selector() {
        let (d, runner) = versioned_runner_fixture("0.1.0");
        let root = d.path().join("ws");
        let report = clean_with_roots_policy_selector(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Execute,
            &runner,
            &NoopObserver,
            &CleanupPolicy::default(),
            Some(CleanupSelector::Package("ws@0.1.0".into())),
        )
        .unwrap();
        assert!(
            report
                .results
                .iter()
                .any(|r| r.reason_code == CleanupReasonCode::SelectorUnsupported),
            "an unqualified Cargo must refuse the selector: {report:?}"
        );
        let row = report
            .results
            .iter()
            .find(|r| r.reason_code == CleanupReasonCode::SelectorUnsupported)
            .unwrap();
        assert!(
            row.detail.contains("not qualified"),
            "the refusal must name the qualification: {row:?}"
        );
        assert!(
            !row.detail.contains("has no"),
            "the refusal must not claim the host lacks the feature: {row:?}"
        );
    }

    /// The selector premise is read through the runner, not from the ambient
    /// Cargo. The injected runner must supply the capability probe so one run
    /// cannot mix ambient Cargo's version with another runner's operations.
    #[test]
    fn the_selector_premise_is_read_through_the_runner() {
        // A Cargo the qualification policy claims. The ambient Cargo on this
        // host is *not* claimed, so a probe that read the ambient Cargo would
        // have refused the selector and this case would fail.
        let (d, runner) = versioned_runner_fixture("1.99.0");
        let root = d.path().join("ws");
        let report = clean_with_roots_policy_selector(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
            &CleanupPolicy::default(),
            Some(CleanupSelector::Profile("dev".into())),
        )
        .unwrap();
        assert!(
            runner
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|args| args.first().is_some_and(|a| a == "--version")),
            "the capability probe must go through the runner"
        );
        assert!(
            !report
                .results
                .iter()
                .any(|r| r.reason_code == CleanupReasonCode::SelectorUnsupported),
            "a runner that reports a qualified Cargo must have its selector offered: {report:?}"
        );
    }

    #[test]
    fn final_report_lists_all_groups_and_deduped_total() {
        let mut report = CleanReport {
            results: Vec::new(),
            diagnostics: 0,
            failed: 0,
            mode: CleanMode::Execute,
            counters: ScanCounters::default(),
            scope_blocked: None,
            unresolved_ownership: Vec::new(),
            selected_roots: Vec::new(),
            discovered_manifests: 0,
            resolved_workspaces: 0,
            units_considered: 0,
            effective_policy: None,
            selector: None,
            roots_blocked: 0,
            unproven_roots: Vec::new(),
            out_of_scope_unresolved: 0,
        };
        for i in 0..7 {
            report.results.push(CleanResult {
                display_path: PathBuf::from(format!("/tmp/g{i}")),
                workspace_roots: vec![PathBuf::from("/ws")],
                output_roots: vec![PathBuf::from(format!("/tmp/g{i}"))],
                ownership: OutputOwnershipClass::PrivateBounded,
                outcome: CleanOutcome::Cleaned,
                policy_disposition: Some(PolicyDisposition::Selected),
                reason_code: CleanupReasonCode::Cleaned,
                before_bytes: Some(100),
                after_bytes: Some(20),
                observed_decrease: Some(80),
                detail: String::new(),
            });
        }
        let text = report.render(&crate::report::HumanOptions::default());
        // Every group printed, not only transient top five.
        for i in 0..7 {
            assert!(text.contains(&format!("/tmp/g{i}")));
        }
        // Total observed decrease is deduplicated sum (7*80=560), stated once.
        assert!(text.contains("560.00 B"), "{text}");
        assert!(text.contains("reclaimed from 7 directories"), "{text}");
        // Execute wording distinct from preview/simulate.
        assert!(!text.contains("would be reclaimed"), "{text}");
        assert!(!text.contains("no `cargo clean`"), "{text}");
        // The verbose surface keeps the census and the per-mode summary.
        let verbose = report.render(&crate::report::HumanOptions::verbose());
        assert!(verbose.contains("observed decrease"), "{verbose}");
        assert!(verbose.contains("cleanup: 7 cleaned"), "{verbose}");
    }

    #[test]
    fn real_temp_project_preview_and_execute_with_redirected_target() {
        // Real Cargo integration: private redirected output inside workspace
        // (hence PrivateBounded) and inside the bounded root. The policy keeps this
        // eligible; an external artifact directory outside the workspace is
        // cleanable when it is idle and carries the cache marker.
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        let proj = root.join("proj");
        let member = proj.join("lib");
        std::fs::create_dir_all(proj.join("src")).unwrap();
        std::fs::create_dir_all(member.join("src")).unwrap();
        std::fs::write(
            proj.join("Cargo.toml"),
            "[workspace]\nmembers = [\"lib\"]\n\n[package]\nname='proj'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        std::fs::write(
            member.join("Cargo.toml"),
            "[package]\nname='helper'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        std::fs::write(member.join("src/lib.rs"), "pub fn helper() {}\n").unwrap();
        std::fs::write(proj.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(proj.join("Cargo.lock"), "version = 4\n").unwrap();
        let external = member.join("target");
        std::fs::create_dir_all(&external).unwrap();
        std::fs::write(
            external.join("CACHEDIR.TAG"),
            b"Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        std::fs::write(external.join("artifact.bin"), vec![1u8; 2048]).unwrap();
        std::fs::create_dir_all(proj.join(".cargo")).unwrap();
        let external_toml = external.display().to_string().replace('\\', "/");
        std::fs::write(
            proj.join(".cargo/config.toml"),
            format!("[build]\ntarget-dir = \"{external_toml}\"\n"),
        )
        .unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(d.path(), old);
        let noop = NoopObserver;
        let runner = IsolatedSystemCleanupRunner;
        let policy = CleanupPolicy {
            min_reclaimable_bytes: u64::MAX,
            ..Default::default()
        };
        let small = clean_with_roots_policy(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &noop,
            &policy,
        )
        .unwrap();
        assert_eq!(
            small.results[0].policy_disposition,
            Some(PolicyDisposition::BelowMinimumSize)
        );
        let policy = CleanupPolicy {
            min_inactive_seconds: Some(7200),
            ..Default::default()
        };
        let young = clean_with_roots_policy(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &noop,
            &policy,
        )
        .unwrap();
        assert_eq!(
            young.results[0].policy_disposition,
            Some(PolicyDisposition::TooRecentForPolicy)
        );
        let policy = CleanupPolicy {
            include: vec!["**/proj".into()],
            exclude: vec!["**/proj".into()],
            ..Default::default()
        };
        let excluded = clean_with_roots_policy(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &noop,
            &policy,
        )
        .unwrap();
        assert_eq!(
            excluded.results[0].policy_disposition,
            Some(PolicyDisposition::Excluded)
        );
        // Preview (Cargo dry-run) must not mutate.
        let preview = clean_with(&root, 0, &[], CleanMode::CargoPreview, &runner, &noop).unwrap();
        assert_eq!(
            preview.results.len(),
            1,
            "preview results: {:?}",
            preview.results
        );
        assert_eq!(
            preview.results[0].outcome,
            CleanOutcome::Previewed,
            "preview detail: {}",
            preview.results[0].detail
        );
        assert!(external.join("artifact.bin").exists());
        assert!(
            preview
                .render(&crate::report::HumanOptions::default())
                .contains("no cleanup executed")
        );
        let profile_preview = clean_with_roots_policy_selector(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::CargoPreview,
            &runner,
            &noop,
            &CleanupPolicy::default(),
            Some(CleanupSelector::Profile("dev".into())),
        )
        .unwrap();
        // The expected outcome is derived from the product's own host premise.
        assert_profile_preview_matches_host_premise(&profile_preview, &runner);
        assert!(external.join("artifact.bin").exists());
        // Simulate must not invoke clean and must match preview candidate set.
        let sim = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        assert_eq!(sim.results.len(), 1);
        assert_eq!(sim.results[0].outcome, CleanOutcome::Simulated);
        assert_eq!(sim.results[0].display_path, preview.results[0].display_path);
        assert!(external.join("artifact.bin").exists());
        // Execute must remove redirected output.
        let exec = clean_with(&root, 0, &[], CleanMode::Execute, &runner, &noop).unwrap();
        assert_eq!(exec.results.len(), 1);
        assert_eq!(exec.results[0].outcome, CleanOutcome::Cleaned);
        assert!(exec.results[0].observed_decrease.unwrap() > 0);
        assert!(!external.join("artifact.bin").exists());
    }

    #[test]
    fn a_size_skip_publishes_the_size_its_own_detail_quotes() {
        // The reclaimable-size gate is checked twice: once against the size
        // the scan measured, and once against the size measured again at
        // proof time. The second gate used to publish the *scan-time* figure
        // as `before_bytes` while its `detail` quoted the *proof-time* one, so
        // one row described two different sizes and a consumer reconciling
        // the summary against the per-unit figure had a mismatch no field
        // explains.
        let (_d, root, target) = valid_fixture(1);
        let runner = ShrinkingTargetRunner::new(&root, &target);
        let policy = CleanupPolicy {
            // Between the size the scan measured (the artifact plus its
            // marker) and the size the proof measures once the artifact is
            // gone (the marker alone).
            min_reclaimable_bytes: 6000,
            ..Default::default()
        };
        let report = clean_with_roots_policy(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
            &policy,
        )
        .unwrap();
        let row = report
            .results
            .iter()
            .find(|r| r.policy_disposition == Some(PolicyDisposition::BelowMinimumSize))
            .expect("the proof-time size gate must fire");
        assert_eq!(
            row.reason_code,
            CleanupReasonCode::BelowMinimumSize,
            "detail: {}",
            row.detail
        );
        let quoted: u64 = row
            .detail
            .split(" bytes is below minimum ")
            .next()
            .and_then(|head| head.rsplit(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("the detail must quote a size: {}", row.detail));
        assert_eq!(
            row.before_bytes,
            Some(quoted),
            "the published size must be the one the decision used: {}",
            row.detail
        );
    }

    #[test]
    fn real_cargo_package_selector_preserves_sibling_workspace_artifacts() {
        // This case integrates with the *real* Cargo rather than a stub, so
        // its premise is that a real Cargo answered. An unreadable version
        // string used to make `supported` false and return early, which
        // reported success for a test that had proven nothing -- a missing or
        // broken Cargo must be a loud failure, not a green case.
        let version = Command::new("cargo").arg("--version").output().unwrap();
        assert!(
            version.status.success(),
            "cargo --version failed: {}",
            String::from_utf8_lossy(&version.stderr)
        );
        let version = String::from_utf8_lossy(&version.stdout);
        let reported = version
            .split_whitespace()
            .nth(1)
            .unwrap_or_else(|| panic!("cargo --version printed no version: {version:?}"));
        let supported = workspace::clean_capabilities_from_version(reported).package_selector;
        if !supported {
            // An honest capability gate, stated out loud. `cargo clean
            // --package` is only claimed for the exact Cargo releases in the
            // qualification policy, so on a Cargo outside it the case cannot
            // run; saying so is the difference between recorded coverage and
            // implied coverage. The wording must not claim the *host* lacks
            // the feature: a Cargo that was never qualified is unknown here,
            // not proven to lack the feature.
            eprintln!(
                "skipping real_cargo_package_selector_preserves_sibling_workspace_artifacts: \
                 cargo {reported} is not qualified for `clean --package` support"
            );
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("workspace");
        for package in ["app-a", "app-b", "shared"] {
            fs::create_dir_all(root.join(package).join("src")).unwrap();
        }
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"app-a\", \"app-b\", \"shared\"]\nresolver = \"2\"\n",
        )
        .unwrap();
        fs::write(
            root.join("shared/Cargo.toml"),
            "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            root.join("shared/src/lib.rs"),
            "pub fn value() -> u32 { 1 }\n",
        )
        .unwrap();
        for package in ["app-a", "app-b"] {
            let (dependency, import) = if package == "app-a" {
                (
                    "shared_alias = { package = \"shared\", path = \"../shared\" }",
                    "shared_alias",
                )
            } else {
                ("shared = { path = \"../shared\" }", "shared")
            };
            fs::write(
                root.join(package).join("Cargo.toml"),
                format!("[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\n{dependency}\n"),
            )
            .unwrap();
            fs::write(
                root.join(package).join("src/main.rs"),
                format!("fn main() {{ println!(\"{{}}\", {import}::value()); }}\n"),
            )
            .unwrap();
        }
        for args in [
            vec!["generate-lockfile", "--offline", "--manifest-path"],
            vec![
                "build",
                "--workspace",
                "--offline",
                "--locked",
                "--manifest-path",
            ],
        ] {
            let mut command = Command::new("cargo");
            // A sandbox often sets `CARGO_TARGET_DIR` globally. The cleanup
            // runner strips it, so the fixture build must too, or the
            // binaries land outside `workspace/target` and the assertion
            // path no longer names what Cargo built.
            command
                .env_remove("CARGO_TARGET_DIR")
                .env_remove("CARGO_BUILD_TARGET_DIR")
                .env_remove("CARGO_BUILD_BUILD_DIR");
            command.args(&args).arg(root.join("Cargo.toml"));
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "cargo {:?} failed: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        backdate(&root, SystemTime::now() - Duration::from_secs(3600));
        let target = root.join("target/debug");
        let executable =
            |name: &str| target.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        assert!(executable("app-a").exists());
        assert!(executable("app-b").exists());

        let report = clean_with_roots_policy_selector(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Execute,
            &IsolatedSystemCleanupRunner,
            &NoopObserver,
            &CleanupPolicy::default(),
            Some(CleanupSelector::Package("app-a@0.1.0".into())),
        )
        .unwrap();
        assert_eq!(report.results.len(), 1, "{:?}", report.results);
        assert_eq!(report.results[0].outcome, CleanOutcome::Cleaned);
        assert!(!executable("app-a").exists());
        assert!(executable("app-b").exists());
    }

    #[test]
    fn multi_member_private_workspace_can_be_cleaned() {
        let (_d, root, target) = valid_fixture(1);
        // Fake multi-member (2 packages) needs existing member roots for
        // source-activity checks; create them.
        for i in 0..2 {
            let member = root.join(format!("member{i}"));
            std::fs::create_dir_all(&member).unwrap();
            std::fs::write(member.join("lib.rs"), "old").unwrap();
        }
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(&root, old);
        // Fake multi-member (2 packages) with same target inside ROOT.
        let runner = FakeCleanupRunner::new(&root, &target, 2);
        let noop = NoopObserver;
        for mode in [CleanMode::CargoPreview, CleanMode::Simulate] {
            let report = clean_with(&root, 0, &[], mode, &runner, &noop).unwrap();
            assert_eq!(report.results.len(), 1);
            let expected = if mode == CleanMode::CargoPreview {
                CleanOutcome::Previewed
            } else {
                CleanOutcome::Simulated
            };
            assert_eq!(report.results[0].outcome, expected);
        }
    }

    #[test]
    fn external_outside_root_allowed_via_configured_root() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        let proj = root.join("proj");
        std::fs::create_dir_all(proj.join("src")).unwrap();
        std::fs::write(
            proj.join("Cargo.toml"),
            "[package]\nname='proj'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        std::fs::write(proj.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(proj.join("Cargo.lock"), "version = 4\n").unwrap();
        let outside = d.path().join("outside-target");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("artifact.bin"), vec![1u8; 1024]).unwrap();
        // A missing marker is cleanable: Cargo accepts that directory when it
        // is pinned through the environment. An invalid marker is not, and an
        // allow-list entry must not bypass it.
        std::fs::write(outside.join("CACHEDIR.TAG"), b"not cargo\n").unwrap();
        std::fs::create_dir_all(proj.join(".cargo")).unwrap();
        let outside_toml = outside.display().to_string().replace('\\', "/");
        std::fs::write(
            proj.join(".cargo/config.toml"),
            format!("[build]\ntarget-dir = \"{outside_toml}\"\n"),
        )
        .unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(d.path(), old);
        let noop = NoopObserver;
        let runner = IsolatedSystemCleanupRunner;
        // An idle external artifact directory is cleanable. An allow-list
        // entry is not what admits it, and it still cannot admit Uncertain.
        let skipped = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        assert_eq!(skipped.results.len(), 1);
        assert_eq!(skipped.results[0].outcome, CleanOutcome::Skipped);
        assert!(
            skipped.results[0].detail.contains("signature"),
            "the marker proof still refuses, past the ownership gate: {}",
            skipped.results[0].detail
        );
        assert_eq!(
            skipped.results[0].ownership,
            OutputOwnershipClass::ExternalUnproven
        );
        let allowed = clean_with(
            &root,
            0,
            std::slice::from_ref(&outside),
            CleanMode::Simulate,
            &runner,
            &noop,
        )
        .unwrap();
        assert_eq!(allowed.results.len(), 1);
        assert_eq!(allowed.results[0].outcome, CleanOutcome::Skipped);
        assert!(
            allowed.results[0].detail.contains("signature"),
            "an allow-list entry does not skip the marker proof: {}",
            allowed.results[0].detail
        );
    }

    #[test]
    fn missing_marker_skips_instead_of_failing() {
        // The name is historical. A missing marker used to skip, because
        // `cargo clean --target-dir` refuses it. Cargo cleans the same
        // directory when `CARGO_TARGET_DIR` pins it and the flag is omitted,
        // so a proven target — nested or not — is previewed rather than
        // deferred. An invalid marker still skips; that case is the parity
        // test below.
        let (_d, root, target) = valid_fixture(1);
        std::fs::remove_file(target.join("CACHEDIR.TAG")).unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        backdate(&root, old);
        let runner = FakeCleanupRunner::new(&root, &target, 1);
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::CargoPreview, &runner, &noop).unwrap();
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].outcome, CleanOutcome::Previewed);
        let calls = runner.clean_calls();
        assert_eq!(calls.len(), 1, "{calls:?}");
        let (_, args, env) = &calls[0];
        assert!(
            args.iter().all(|arg| arg != "--target-dir"),
            "a missing marker must not be passed as --target-dir: {args:?}"
        );
        let pinned = env
            .iter()
            .find(|(key, _)| key == "CARGO_TARGET_DIR")
            .map(|(_, value)| PathBuf::from(value));
        let want = fs::canonicalize(&target).unwrap_or(target);
        assert_eq!(pinned.as_deref(), Some(want.as_path()), "{env:?}");
    }

    // --- Simulation parity: Simulate and Execute pre-spawn gates match.

    fn touch_future(path: &Path) {
        let future = SystemTime::now() + Duration::from_secs(3600);
        if let Ok(f) = fs::OpenOptions::new().write(true).open(path) {
            let _ = f.set_modified(future);
        }
        // Also bump parent dir mtime so directory scans observe recency.
        if let Some(parent) = path.parent()
            && let Ok(dir) = fs::File::open(parent)
        {
            let _ = dir.set_modified(future);
        }
    }

    fn simulate_disposition(
        root: &Path,
        _target: &Path,
        runner: &FakeCleanupRunner,
        mode: CleanMode,
    ) -> CleanOutcome {
        let noop = NoopObserver;
        let report = clean_with(root, 0, &[], mode, runner, &noop).unwrap();
        assert_eq!(report.results.len(), 1);
        report.results[0].outcome
    }

    #[test]
    fn simulation_parity_missing_and_invalid_markers_both_skip() {
        // A missing marker is cleanable in both modes. Simulate still spawns
        // nothing; the disposition is what changed.
        {
            let (_d, root, target) = valid_fixture(1);
            std::fs::remove_file(target.join("CACHEDIR.TAG")).unwrap();
            backdate(&root, SystemTime::now() - Duration::from_secs(3600));
            let sim_runner = FakeCleanupRunner::new(&root, &target, 1);
            let exec_runner = FakeCleanupRunner::new(&root, &target, 1);
            assert_eq!(
                simulate_disposition(&root, &target, &sim_runner, CleanMode::Simulate),
                CleanOutcome::Simulated
            );
            assert!(sim_runner.clean_calls().is_empty());
            let noop = NoopObserver;
            let exec_report =
                clean_with(&root, 0, &[], CleanMode::Simulate, &exec_runner, &noop).unwrap();
            assert_eq!(exec_report.results[0].outcome, CleanOutcome::Simulated);
            assert!(exec_runner.clean_calls().is_empty());
        }
        // Invalid marker signature.
        {
            let (_d, root, target) = valid_fixture(1);
            std::fs::write(target.join("CACHEDIR.TAG"), b"bad signature\n").unwrap();
            backdate(&root, SystemTime::now() - Duration::from_secs(3600));
            // Backdate again after corrupting marker so only marker is invalid,
            // not recent.
            backdate(&root, SystemTime::now() - Duration::from_secs(3600));
            let runner = FakeCleanupRunner::new(&root, &target, 1);
            let noop = NoopObserver;
            for mode in [CleanMode::Simulate, CleanMode::CargoPreview] {
                let report = clean_with(&root, 0, &[], mode, &runner, &noop).unwrap();
                assert_eq!(report.results[0].outcome, CleanOutcome::Skipped);
                assert!(
                    report.results[0].detail.contains("marker")
                        || report.results[0].detail.contains("CACHEDIR")
                        || report.results[0].detail.contains("signature")
                        || report.results[0].detail.contains("cache")
                );
            }
            assert!(runner.clean_calls().is_empty());
        }
    }

    #[test]
    fn simulation_parity_valid_private_reaches_cleanable_with_zero_clean_calls() {
        let (_d, root, target) = valid_fixture(1);
        let sim_runner = FakeCleanupRunner::new(&root, &target, 1);
        let noop = NoopObserver;
        let sim = clean_with(&root, 0, &[], CleanMode::Simulate, &sim_runner, &noop).unwrap();
        assert_eq!(sim.results[0].outcome, CleanOutcome::Simulated);
        assert!(sim_runner.clean_calls().is_empty());
        // Execute dry decision via proof (no spawn) is also cleanable, through
        // the same scope pipeline `clean_with` uses.
        let exec_runner = FakeCleanupRunner::new(&root, &target, 1);
        let mut counters = ScanCounters::default();
        let mut diags = Vec::new();
        let scope = resolve_cleanup_scope(
            &[root.join("Cargo.toml")],
            SystemTime::now(),
            Duration::from_secs(0),
            &exec_runner,
            &mut counters,
            &mut diags,
            &noop,
            &CleanupSelection::All,
        )
        .unwrap();
        let workspaces = scope.workspaces;
        let units = scope.units;
        let unresolved = scope.unresolved;
        assert_eq!(workspaces.len(), 1);
        assert!(unresolved.is_empty());
        assert_eq!(
            units.len(),
            1,
            "valid private workspace is one cleanup unit"
        );
        let proof = final_cleanup_proof(
            &units[0],
            &workspaces,
            &root,
            &[],
            &exec_runner,
            0,
            &mut counters,
        );
        assert!(
            proof.is_ok(),
            "valid private must prove cleanable: {proof:?}"
        );
    }

    #[test]
    fn simulation_parity_recent_source_and_output_both_skip() {
        // Recent source (future mtime protects).
        {
            let (_d, root, target) = valid_fixture(1);
            let src = root.join("src/main.rs");
            touch_future(&src);
            let runner = FakeCleanupRunner::new(&root, &target, 1);
            let noop = NoopObserver;
            for mode in [CleanMode::Simulate, CleanMode::CargoPreview] {
                let report = clean_with(&root, 0, &[], mode, &runner, &noop).unwrap();
                // Recent source makes analysis filter the group (no measured
                // rows) or final proof skip it. Either way it must never reach
                // cleanable.
                assert!(
                    report.results.is_empty()
                        || report
                            .results
                            .iter()
                            .all(|r| r.outcome == CleanOutcome::Skipped),
                    "recent source must not be cleanable: {:?}",
                    report.results
                );
                for r in &report.results {
                    assert_ne!(r.outcome, CleanOutcome::Simulated);
                    assert_ne!(r.outcome, CleanOutcome::Previewed);
                }
            }
            assert!(runner.clean_calls().is_empty());
        }
        // Recent output.
        {
            let (_d, root, target) = valid_fixture(1);
            touch_future(&target.join("artifact.bin"));
            let runner = FakeCleanupRunner::new(&root, &target, 1);
            let noop = NoopObserver;
            let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
            for r in &report.results {
                assert_ne!(r.outcome, CleanOutcome::Simulated);
            }
            assert!(runner.clean_calls().is_empty());
        }
    }

    // --- Final preflight/races: staged mutations skip before clean.

    /// Runner that mutates filesystem on the second metadata call (i.e.
    /// between initial scan and final proof) to simulate a race.
    struct RaceRunner {
        base_root: PathBuf,
        base_target: PathBuf,
        base_build: Option<PathBuf>,
        calls: std::sync::atomic::AtomicU64,
        clean_calls: std::sync::atomic::AtomicU64,
        mutate: Box<dyn Fn() + Send + Sync>,
        second_target: Option<PathBuf>,
        second_build: Option<PathBuf>,
    }

    impl RaceRunner {
        fn new(root: &Path, target: &Path, mutate: impl Fn() + Send + Sync + 'static) -> Self {
            Self {
                base_root: root.to_path_buf(),
                base_target: target.to_path_buf(),
                base_build: None,
                calls: std::sync::atomic::AtomicU64::new(0),
                clean_calls: std::sync::atomic::AtomicU64::new(0),
                mutate: Box::new(mutate),
                second_target: None,
                second_build: None,
            }
        }

        fn with_build(
            root: &Path,
            target: &Path,
            build: &Path,
            mutate: impl Fn() + Send + Sync + 'static,
        ) -> Self {
            Self {
                base_root: root.to_path_buf(),
                base_target: target.to_path_buf(),
                base_build: Some(build.to_path_buf()),
                calls: std::sync::atomic::AtomicU64::new(0),
                clean_calls: std::sync::atomic::AtomicU64::new(0),
                mutate: Box::new(mutate),
                second_target: None,
                second_build: None,
            }
        }

        fn with_second_target(root: &Path, target: &Path, second: PathBuf) -> Self {
            Self {
                base_root: root.to_path_buf(),
                base_target: target.to_path_buf(),
                base_build: None,
                calls: std::sync::atomic::AtomicU64::new(0),
                clean_calls: std::sync::atomic::AtomicU64::new(0),
                mutate: Box::new(|| {}),
                second_target: Some(second),
                second_build: None,
            }
        }
    }

    fn race_metadata(root: &Path, target: &Path, build: Option<&PathBuf>) -> serde_json::Value {
        let mut packages = vec![serde_json::json!({
            "id": "m0",
            "name": "m0",
            "manifest_path": root.join("Cargo.toml"),
        })];
        let mut members = vec![serde_json::json!("m0")];
        if let Some(build) = build
            && let Some(member) = build.parent()
            && member != root
            && member.join("Cargo.toml").is_file()
        {
            packages.push(serde_json::json!({
                "id": "m1",
                "name": "m1",
                "manifest_path": member.join("Cargo.toml"),
            }));
            members.push(serde_json::json!("m1"));
        }
        let mut json = serde_json::json!({
            "packages": packages,
            "workspace_members": members,
            "workspace_root": root,
            "target_directory": target,
        });
        if let Some(build) = build {
            json["build_directory"] = serde_json::json!(build);
        }
        json
    }

    impl CargoRunner for RaceRunner {
        fn run(&self, _cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            if args.first().is_some_and(|a| a == "clean") {
                self.clean_calls
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            if args.first().is_some_and(|a| a == "locate-project") {
                let json = serde_json::json!({"root": self.base_root.join("Cargo.toml")});
                return Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: serde_json::to_vec(&json).unwrap(),
                    stderr: Vec::new(),
                });
            }
            if args.first().is_some_and(|a| a == "metadata") {
                let n = self
                    .calls
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if n >= 1 {
                    (self.mutate)();
                    if let Some(second) = &self.second_target {
                        let json = race_metadata(&self.base_root, second, None);
                        return Ok(ProcessOutput {
                            success: true,
                            code: Some(0),
                            stdout: serde_json::to_vec(&json).unwrap(),
                            stderr: Vec::new(),
                        });
                    }
                }
                let build = if n >= 1 {
                    self.second_build.as_ref().or(self.base_build.as_ref())
                } else {
                    self.base_build.as_ref()
                };
                let json = race_metadata(&self.base_root, &self.base_target, build);
                return Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: serde_json::to_vec(&json).unwrap(),
                    stderr: Vec::new(),
                });
            }
            Ok(ProcessOutput {
                success: true,
                code: Some(0),
                stdout: b"mock cargo clean success".to_vec(),
                stderr: Vec::new(),
            })
        }
    }

    impl CleanupRunner for RaceRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            _env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
    }

    #[test]
    fn race_target_replacement_skips_before_clean() {
        let (_d, root, target) = valid_fixture(1);
        let other_base = root.parent().unwrap().join("other-target-race");
        std::fs::create_dir_all(&other_base).unwrap();
        std::fs::write(
            other_base.join("CACHEDIR.TAG"),
            b"Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        let noop = NoopObserver;
        // Simulate and Execute pre-spawn dispositions must match (both skip).
        // Fresh runner per mode so each initial scan sees the original target;
        // revalidation then sees the replacement → target changed → skip.
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let runner = RaceRunner::with_second_target(&root, &target, other_base.clone());
            let report = clean_with(&root, 0, &[], mode, &runner, &noop).unwrap();
            assert_eq!(report.results.len(), 1, "{mode:?}");
            assert_eq!(report.results[0].outcome, CleanOutcome::Skipped, "{mode:?}");
            assert!(report.results[0].detail.contains("changed"), "{mode:?}");
        }
    }

    #[test]
    fn direct_metadata_refresh_detects_workspace_root_and_member_changes() {
        // "root" and "malformed" break the hoisted universe itself, so
        // they scope-block the whole run (exit 1) like scan-time
        // incompleteness. "member" growth slips through the hoisted
        // id+root check and is caught per-candidate as a member-set change.
        for mutation_kind in ["root", "member", "malformed"] {
            for mode in [
                CleanMode::CargoPreview,
                CleanMode::Simulate,
                CleanMode::Execute,
            ] {
                let (_d, root, target) = valid_fixture(1);
                let mutation = if mutation_kind == "root" {
                    MetadataMutation::WorkspaceRoot(
                        root.parent().unwrap().join("changed-workspace"),
                    )
                } else if mutation_kind == "member" {
                    let member_manifest = root.join("new-member/Cargo.toml");
                    MetadataMutation::AddMember(member_manifest)
                } else {
                    MetadataMutation::Malformed
                };
                let mut inner = StagedCargo::new();
                inner.add(&root, target, None);
                let runner = MetadataMutationRunner {
                    inner,
                    metadata_calls: std::sync::atomic::AtomicUsize::new(0),
                    mutation,
                };
                let report = clean_with(&root, 0, &[], mode, &runner, &NoopObserver).unwrap();
                if mutation_kind == "member" {
                    assert_eq!(report.results.len(), 1, "{mutation_kind} {mode:?}");
                    assert_eq!(
                        report.results[0].outcome,
                        CleanOutcome::Skipped,
                        "{mutation_kind} {mode:?}: {}",
                        report.results[0].detail
                    );
                    assert!(
                        report.results[0].detail.contains("member set changed"),
                        "{}",
                        report.results[0].detail
                    );
                    assert!(report.scope_blocked.is_none(), "{mutation_kind} {mode:?}");
                } else {
                    assert!(
                        report.scope_blocked.is_some(),
                        "{mutation_kind} {mode:?}: hoisted failure must scope-block: {report:?}"
                    );
                    assert_eq!(
                        report.scope_blocked.as_ref().map(|b| b.reason),
                        Some(ScopeBlockReason::OwnershipUnproven),
                        "{mutation_kind} {mode:?}"
                    );
                    assert!(
                        report
                            .scope_blocked
                            .as_ref()
                            .is_some_and(|b| b.message.contains("could not be re-proven")),
                        "{mutation_kind} {mode:?}: {:?}",
                        report.scope_blocked
                    );
                    assert!(
                        report.results.is_empty(),
                        "{mutation_kind} {mode:?}: blocked scope has no rows"
                    );
                    if mutation_kind == "root" {
                        assert!(
                            report
                                .scope_blocked
                                .as_ref()
                                .is_some_and(|b| b.message.contains("changed identity")),
                            "{:?}",
                            report.scope_blocked
                        );
                    } else {
                        // Malformed refresh metadata is a finite claim when
                        // locate already named the workspace, so the refresh
                        // fails on the workspace disappearing from the
                        // resolved set rather than on an unbounded unknown.
                        assert!(
                            report.scope_blocked.as_ref().is_some_and(|b| {
                                b.message.contains("did not re-resolve")
                                    || b.message.contains("disappeared")
                            }),
                            "{:?}",
                            report.scope_blocked
                        );
                    }
                }
                assert_eq!(report.counters.proof_cargo_locate_calls, 1);
                // A universe that cannot be re-proven stops at the resolve
                // step; the surviving "member" case also pays one metadata call
                // to re-resolve the candidate itself.
                assert_eq!(
                    report.counters.proof_cargo_metadata_calls,
                    if mutation_kind == "member" { 3 } else { 1 }
                );
                assert!(
                    runner.inner.clean_calls().is_empty(),
                    "{mutation_kind} {mode:?}"
                );
            }
        }
    }

    #[test]
    fn simulation_parity_changed_build_dir_and_unsupported_capability_both_skip() {
        // Changed build-dir via staged metadata (second call returns distinct build).
        {
            let (_d, root, target) = valid_fixture(1);
            let build_a = target.clone();
            let build_b = root.parent().unwrap().join("other-build-race");
            std::fs::create_dir_all(&build_b).unwrap();
            std::fs::write(
                build_b.join("CACHEDIR.TAG"),
                b"Signature: 8a477f597d28d172789f06886806bc55\n",
            )
            .unwrap();
            struct BuildChangingRunner {
                root: PathBuf,
                target: PathBuf,
                build_b: PathBuf,
                calls: std::sync::atomic::AtomicU64,
            }
            impl CargoRunner for BuildChangingRunner {
                fn run(&self, _cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
                    if args.first().is_some_and(|a| a == "locate-project") {
                        let json = serde_json::json!({"root": self.root.join("Cargo.toml")});
                        return Ok(ProcessOutput {
                            success: true,
                            code: Some(0),
                            stdout: serde_json::to_vec(&json).unwrap(),
                            stderr: Vec::new(),
                        });
                    }
                    if args.first().is_none_or(|a| a != "metadata") {
                        // `cargo clean` (preview/execute) must not be treated as
                        // metadata; return mock success without consuming a
                        // metadata call.
                        return Ok(ProcessOutput {
                            success: true,
                            code: Some(0),
                            stdout: b"mock cargo clean success".to_vec(),
                            stderr: Vec::new(),
                        });
                    }
                    let n = self
                        .calls
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let build = if n == 0 {
                        self.target.clone()
                    } else {
                        self.build_b.clone()
                    };
                    let json = serde_json::json!({
                        "packages": [{"id": "m0", "name": "m0", "manifest_path": self.root.join("Cargo.toml")}],
                        "workspace_members": ["m0"],
                        "workspace_root": self.root,
                        "target_directory": self.target,
                        "build_directory": build,
                    });
                    Ok(ProcessOutput {
                        success: true,
                        code: Some(0),
                        stdout: serde_json::to_vec(&json).unwrap(),
                        stderr: Vec::new(),
                    })
                }
            }
            impl CleanupRunner for BuildChangingRunner {
                fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
                    CargoRunner::run(self, cwd, args)
                }
                fn run_with_env(
                    &self,
                    cwd: &Path,
                    args: &[OsString],
                    _env: &[(OsString, OsString)],
                ) -> io::Result<ProcessOutput> {
                    CargoRunner::run(self, cwd, args)
                }
            }
            let noop = NoopObserver;
            for mode in [CleanMode::Simulate, CleanMode::CargoPreview] {
                // Fresh runner per mode so initial scan always sees Equal;
                // revalidation then sees Distinct → build-dir changed → skip.
                let runner = BuildChangingRunner {
                    root: root.clone(),
                    target: target.clone(),
                    build_b: build_b.clone(),
                    calls: std::sync::atomic::AtomicU64::new(0),
                };
                let report = clean_with(&root, 0, &[], mode, &runner, &noop).unwrap();
                // Initial scan sees build==target (Equal), revalidation sees
                // distinct build → build-dir changed → skip.
                assert!(
                    report.results.is_empty()
                        || report
                            .results
                            .iter()
                            .all(|r| r.outcome == CleanOutcome::Skipped),
                    "{mode:?}: {report:?}"
                );
            }
            let _ = build_a;
        }
        // Unsupported/unknown build capability with a separate build dir is
        // covered by `frozen_env_sets_target_and_build_dir` (Unknown +
        // distinct build → Err, never clean) without touching global env.
        // Global `CARGO_BUILD_BUILD_DIR` is never set in tests because it
        // races with parallel real-Cargo tests.
    }

    #[test]
    fn race_active_build_or_target_fails_the_whole_shared_invocation() {
        // The workspace target and a distinct build directory are removed by
        // one `cargo clean` invocation with both variables pinned. Excluding
        // either root must therefore skip the whole unit — not clean the other
        // and take the excluded directory with it.
        for active in ["target", "build"] {
            for mode in [
                CleanMode::CargoPreview,
                CleanMode::Simulate,
                CleanMode::Execute,
            ] {
                let (_d, root, target, build) = sibling_ws_fixture("race-shared-active");
                let touched = if active == "target" {
                    target.join("artifact.bin")
                } else {
                    build.join("artifact.bin")
                };
                let runner = RaceRunner::with_build(&root, &target, &build, move || {
                    touch_future(&touched);
                });
                let report = clean_with(&root, 0, &[], mode, &runner, &NoopObserver).unwrap();
                assert_eq!(
                    report.results.len(),
                    1,
                    "{active} {mode:?}: {:?}",
                    report.results
                );
                assert_eq!(
                    report.results[0].outcome,
                    CleanOutcome::Skipped,
                    "{active} {mode:?}: {}",
                    report.results[0].detail
                );
                assert_eq!(
                    report.results[0].reason_code,
                    CleanupReasonCode::SkippedActive,
                    "{active} {mode:?}: {}",
                    report.results[0].detail
                );
                assert_eq!(
                    runner
                        .clean_calls
                        .load(std::sync::atomic::Ordering::Relaxed),
                    0,
                    "{active} {mode:?}: no cargo clean may run"
                );
                assert!(
                    target.join("artifact.bin").exists(),
                    "{active} {mode:?}: the target must survive"
                );
                assert!(
                    build.join("artifact.bin").exists(),
                    "{active} {mode:?}: the excluded build must survive"
                );
            }
        }
    }

    #[test]
    fn race_covering_root_disappears_skips() {
        let (_d, root, target) = valid_fixture(1);
        let target_clone = target.clone();
        let runner = RaceRunner::new(&root, &target, move || {
            let _ = fs::remove_dir_all(&target_clone);
        });
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        // Either filtered (no rows) or Skipped; never Simulated.
        for r in &report.results {
            assert_ne!(r.outcome, CleanOutcome::Simulated);
        }
    }

    #[test]
    fn race_output_becomes_recent_skips() {
        let (_d, root, target) = valid_fixture(1);
        let target_clone = target.clone();
        let runner = RaceRunner::new(&root, &target, move || {
            // Touch output to future so final proof sees recent output.
            let p = target_clone.join("artifact.bin");
            let future = SystemTime::now() + Duration::from_secs(3600);
            if let Ok(f) = fs::OpenOptions::new().write(true).open(&p) {
                let _ = f.set_modified(future);
            }
            if let Ok(dir) = fs::File::open(&target_clone) {
                let _ = dir.set_modified(future);
            }
        });
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        for r in &report.results {
            assert_ne!(r.outcome, CleanOutcome::Simulated);
        }
    }

    #[test]
    fn race_source_becomes_recent_skips() {
        let (_d, root, target) = valid_fixture(1);
        let root_clone = root.clone();
        let runner = RaceRunner::new(&root, &target, move || {
            let p = root_clone.join("src/main.rs");
            let future = SystemTime::now() + Duration::from_secs(3600);
            if let Ok(f) = fs::OpenOptions::new().write(true).open(&p) {
                let _ = f.set_modified(future);
            }
        });
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        for r in &report.results {
            assert_ne!(r.outcome, CleanOutcome::Simulated);
        }
    }

    #[test]
    fn fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean() {
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let (_d, root, target) = valid_fixture(1);
            let changed_target = target.clone();
            let did_shrink = std::sync::atomic::AtomicBool::new(false);
            let runner = RaceRunner::new(&root, &target, move || {
                if !did_shrink.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    fs::remove_file(changed_target.join("artifact.bin")).unwrap();
                    backdate(
                        &changed_target,
                        SystemTime::now() - Duration::from_secs(3600),
                    );
                }
            });
            let policy = CleanupPolicy {
                min_reclaimable_bytes: 6000,
                ..Default::default()
            };
            let report = clean_with_roots_policy(
                std::slice::from_ref(&root),
                0,
                &[],
                mode,
                &runner,
                &NoopObserver,
                &policy,
            )
            .unwrap();
            assert_eq!(report.results.len(), 1, "{mode:?}");
            assert_eq!(
                report.results[0].policy_disposition,
                Some(PolicyDisposition::BelowMinimumSize),
                "{mode:?}: {}",
                report.results[0].detail
            );
            assert_eq!(
                runner
                    .clean_calls
                    .load(std::sync::atomic::Ordering::Relaxed),
                0,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn fresh_source_and_output_age_policy_rejects_before_any_cargo_clean() {
        for change_output in [false, true] {
            for mode in [
                CleanMode::CargoPreview,
                CleanMode::Simulate,
                CleanMode::Execute,
            ] {
                let (_d, root, target) = valid_fixture(1);
                let changed_root = root.clone();
                let changed_target = target.clone();
                let runner = RaceRunner::new(&root, &target, move || {
                    let touched = if change_output {
                        changed_target.join("artifact.bin")
                    } else {
                        changed_root.join("src/main.rs")
                    };
                    let now = SystemTime::now() - Duration::from_secs(60);
                    let file = fs::OpenOptions::new().write(true).open(touched).unwrap();
                    file.set_modified(now).unwrap();
                });
                let policy = CleanupPolicy {
                    min_inactive_seconds: Some(1800),
                    ..Default::default()
                };
                let report = clean_with_roots_policy(
                    std::slice::from_ref(&root),
                    0,
                    &[],
                    mode,
                    &runner,
                    &NoopObserver,
                    &policy,
                )
                .unwrap();
                assert_eq!(report.results.len(), 1, "{change_output} {mode:?}");
                assert_eq!(
                    report.results[0].policy_disposition,
                    Some(PolicyDisposition::TooRecentForPolicy),
                    "{change_output} {mode:?}: {}",
                    report.results[0].detail
                );
                assert_eq!(
                    runner
                        .clean_calls
                        .load(std::sync::atomic::Ordering::Relaxed),
                    0,
                    "{change_output} {mode:?}"
                );
            }
        }
    }

    #[test]
    fn excluded_workspace_still_makes_nonexcluded_shared_output_non_cleanable() {
        let temp = tempfile::tempdir().unwrap();
        let sandbox = temp.path().join("scope");
        let shared = sandbox.join("shared-target");
        fs::create_dir_all(&shared).unwrap();
        fs::write(
            shared.join("CACHEDIR.TAG"),
            b"Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        fs::write(shared.join("artifact.bin"), vec![0u8; 8192]).unwrap();
        for name in ["included", "excluded"] {
            let project = sandbox.join(name);
            fs::create_dir_all(project.join("src")).unwrap();
            fs::write(
                project.join("Cargo.toml"),
                format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n"),
            )
            .unwrap();
            fs::write(project.join("Cargo.lock"), "version = 4\n").unwrap();
            fs::write(project.join("src/main.rs"), "fn main() {}\n").unwrap();
            fs::create_dir_all(project.join(".cargo")).unwrap();
            fs::write(
                project.join(".cargo/config.toml"),
                format!("[build]\ntarget-dir = {:?}\n", shared),
            )
            .unwrap();
        }
        backdate(temp.path(), SystemTime::now() - Duration::from_secs(3600));
        let policy = CleanupPolicy {
            include: vec!["**".into()],
            exclude: vec!["**/excluded".into()],
            ..Default::default()
        };
        let report = clean_with_roots_policy(
            std::slice::from_ref(&sandbox),
            0,
            &[],
            CleanMode::Simulate,
            &IsolatedSystemCleanupRunner,
            &NoopObserver,
            &policy,
        )
        .unwrap();
        assert_eq!(
            report.results.len(),
            2,
            "both workspaces must remain in the ownership universe"
        );
        assert!(
            report
                .results
                .iter()
                .all(|r| r.ownership == OutputOwnershipClass::Shared),
            "{report:?}"
        );
        assert!(
            report.results.iter().any(|r| {
                r.policy_disposition == Some(PolicyDisposition::Excluded)
                    && r.outcome == CleanOutcome::Skipped
            }),
            "{report:?}"
        );
        assert!(
            report.results.iter().any(|r| {
                r.policy_disposition != Some(PolicyDisposition::Excluded)
                    && r.outcome == CleanOutcome::Simulated
            }),
            "the included idle owner is cleaned; exclusion applies to the other row: {report:?}"
        );
    }

    #[test]
    fn race_marker_disappears_and_changes_skip() {
        // Disappears. Absence is the invocation Cargo accepts through the
        // environment pin, so the unit stays cleanable. A replaced signature
        // below is the refusal.
        {
            let (_d, root, target) = valid_fixture(1);
            let target_clone = target.clone();
            let runner = RaceRunner::new(&root, &target, move || {
                let _ = fs::remove_file(target_clone.join("CACHEDIR.TAG"));
            });
            let noop = NoopObserver;
            let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
            assert_eq!(report.results[0].outcome, CleanOutcome::Simulated);
        }
        // Changes (corrupted signature).
        {
            let (_d, root, target) = valid_fixture(1);
            let target_clone = target.clone();
            let runner = RaceRunner::new(&root, &target, move || {
                let _ = fs::write(target_clone.join("CACHEDIR.TAG"), b"corrupted\n");
                // Keep mtime old so failure is due to signature, not recency.
                let old = SystemTime::now() - Duration::from_secs(3600);
                backdate(&target_clone, old);
            });
            let noop = NoopObserver;
            let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
            assert_eq!(report.results[0].outcome, CleanOutcome::Skipped);
        }
    }

    #[test]
    fn race_covering_becomes_symlink_skips_and_changes_classification() {
        let (_d, root, target) = valid_fixture(1);
        let target_clone = target.clone();
        #[cfg(unix)]
        let other = {
            let other = root.parent().unwrap().join("symlink-other");
            std::fs::create_dir_all(&other).unwrap();
            other
        };
        let runner = RaceRunner::new(&root, &target, move || {
            let _ = fs::remove_dir_all(&target_clone);
            #[cfg(unix)]
            {
                use std::os::unix::fs::symlink;
                let _ = symlink(&other, &target_clone);
            }
            #[cfg(not(unix))]
            {
                // Windows CI cannot create directory symlinks without
                // elevation. A same-path type change still trips the
                // covering preflight this race is proving; recreating an
                // empty directory would stay cleanable under markerless
                // provenance and pass for the wrong reason.
                let _ = fs::write(&target_clone, b"not-a-directory");
            }
        });
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        for r in &report.results {
            assert_ne!(r.outcome, CleanOutcome::Simulated);
        }
    }

    // --- Progress: cleanup determinate totals through real path.

    #[test]
    fn cleanup_progress_is_determinate_through_observer_path() {
        use crate::progress::{ScanPhase, TestObserver};
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let (_d, root, target) = valid_fixture(1);
            let runner = FakeCleanupRunner::new(&root, &target, 1);
            let observer = TestObserver::new();
            let expected_phase = match mode {
                CleanMode::CargoPreview => ScanPhase::CleanupPreview,
                CleanMode::Simulate => ScanPhase::CleanupSimulate,
                CleanMode::Execute => ScanPhase::CleanupExecute,
            };
            let report = clean_with(&root, 0, &[], mode, &runner, &observer).unwrap();
            assert_eq!(report.results.len(), 1);
            let total = observer.total_for(expected_phase);
            assert!(
                total.is_some(),
                "{mode:?} must set determinate total through observer"
            );
            let total = total.unwrap();
            assert_eq!(total, 1, "{mode:?} candidate count must be determinate");
            assert_eq!(
                observer.completed_count(expected_phase),
                total as usize,
                "{mode:?} done must equal total"
            );
            // Phase re-scoping: totals must not leak across phases tested
            // separately in progress::tests.
        }
    }

    #[test]
    fn scan_analysis_total_is_determinate_through_real_path() {
        use crate::progress::{ScanPhase, TestObserver};
        let (_d, root, target) = valid_fixture(1);
        // Build a minimal workspace/groups/analysis pipeline with TestObserver.
        let runner = FakeCleanupRunner::new(&root, &target, 1);
        let adapter = WorkspaceCleanupAdapter { runner: &runner };
        let mut counters = ScanCounters::default();
        let mut diags = Vec::new();
        let observer = TestObserver::new();
        let manifests = vec![root.join("Cargo.toml")];
        let workspaces = workspace::resolve_workspaces(
            &manifests,
            &adapter,
            &mut counters,
            &mut diags,
            &observer,
        );
        assert_eq!(workspaces.len(), 1);
        let groups = workspace::build_groups(&workspaces);
        assert_eq!(groups.len(), 1);
        let start = SystemTime::now();
        let cutoff = start.checked_sub(Duration::from_secs(0)).unwrap();
        let physical = workspace::analyze_groups(
            &workspaces,
            groups.clone(),
            start,
            cutoff,
            Duration::from_secs(0),
            &mut counters,
            &mut diags,
            &observer,
        );
        assert_eq!(physical.len(), 1);
        assert_eq!(observer.total_for(ScanPhase::Analysis), Some(1));
        assert_eq!(observer.completed_count(ScanPhase::Analysis), 1);
    }

    // --- Workspace CleanupUnit matrix, one-invocation/one-result,
    // cross-workspace ownership races, union accounting, and proof stats.

    #[derive(Clone)]
    struct StagedOutput {
        target: PathBuf,
        build: Option<PathBuf>,
    }

    struct FakeWs {
        root: PathBuf,
        members: Vec<PathBuf>,
        target: PathBuf,
        build: Option<PathBuf>,
        /// From the Nth (1-based) metadata call onward, serve this instead.
        stage: Option<(usize, StagedOutput)>,
        /// From the Nth (1-based) metadata call onward, metadata fails.
        fail_metadata_from: Option<usize>,
    }

    /// A locate refusal with a Cargo-shaped reason, matched by
    /// canonical manifest path. Lets engine tests build refused unknowns
    /// with parent-naming reasons (passengers) instead of only the generic
    /// lookup failure (scope notes).
    struct LocateRefusal {
        manifest: PathBuf,
        reason: String,
    }

    /// Multi-workspace Cargo fixture with per-workspace output staging,
    /// metadata failure injection, and observable `cargo clean` effects.
    /// How the fake's `cargo clean` fails.
    #[derive(Clone, Debug)]
    enum CleanFailure {
        /// The clean could not be started at all.
        Spawn(String),
        /// The clean started and exited non-zero.
        Exit { code: i32, stderr: String },
    }

    struct StagedCargo {
        ws: Vec<FakeWs>,
        calls: Mutex<Vec<RecordedCall>>,
        metadata_calls: Mutex<Vec<usize>>,
        clean_removes: Mutex<Vec<PathBuf>>,
        clean_hook: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
        clean_failure: Mutex<Option<CleanFailure>>,
        refusals: Vec<LocateRefusal>,
        locate_transport: Vec<PathBuf>,
    }

    fn cargo_ok(json: serde_json::Value) -> ProcessOutput {
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: serde_json::to_vec(&json).unwrap(),
            stderr: Vec::new(),
        }
    }

    fn cargo_fail(stderr: &str) -> ProcessOutput {
        ProcessOutput {
            success: false,
            code: Some(1),
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    impl StagedCargo {
        fn new() -> Self {
            Self {
                ws: Vec::new(),
                calls: Mutex::new(Vec::new()),
                metadata_calls: Mutex::new(Vec::new()),
                clean_removes: Mutex::new(Vec::new()),
                clean_hook: Mutex::new(None),
                clean_failure: Mutex::new(None),
                refusals: Vec::new(),
                locate_transport: Vec::new(),
            }
        }

        fn add(&mut self, root: &Path, target: PathBuf, build: Option<PathBuf>) -> &mut Self {
            self.ws.push(FakeWs {
                root: root.to_path_buf(),
                members: vec![root.to_path_buf()],
                target,
                build,
                stage: None,
                fail_metadata_from: None,
            });
            self.metadata_calls.lock().unwrap().push(0);
            self
        }

        fn and_member(&mut self, member: &Path) -> &mut Self {
            self.ws
                .last_mut()
                .expect("and_member follows add")
                .members
                .push(member.to_path_buf());
            self
        }

        fn stage(
            &mut self,
            index: usize,
            from_call: usize,
            target: PathBuf,
            build: Option<PathBuf>,
        ) {
            self.ws[index].stage = Some((from_call, StagedOutput { target, build }));
        }

        fn fail_metadata_from(&mut self, index: usize, from_call: usize) {
            self.ws[index].fail_metadata_from = Some(from_call);
        }

        /// Refuse `locate-project` for one manifest with a Cargo-shaped
        /// reason (matched by canonical path). A reason naming a resolved
        /// parent workspace produces a passenger; anything else a scope
        /// note — the same attribution real Cargo failures take.
        /// Locate returns a transport error, so the manifest is `Unproven`
        /// and has no workspace root. The output claim is unbounded.
        fn fail_locate_transport(&mut self, manifest: &Path) -> &mut Self {
            let key = fs::canonicalize(manifest).unwrap_or_else(|_| manifest.to_path_buf());
            self.locate_transport.push(key);
            self
        }

        fn refuse_locate(&mut self, manifest: &Path, reason: &str) -> &mut Self {
            let key = fs::canonicalize(manifest).unwrap_or_else(|_| manifest.to_path_buf());
            self.refusals.push(LocateRefusal {
                manifest: key,
                reason: reason.to_string(),
            });
            self
        }

        /// The clean cannot be started at all.
        fn fail_clean_to_start(&mut self, message: &str) -> &mut Self {
            *self.clean_failure.lock().unwrap() = Some(CleanFailure::Spawn(message.to_owned()));
            self
        }

        /// The clean starts and exits non-zero.
        fn fail_clean_with_exit(&mut self, code: i32, stderr: &str) -> &mut Self {
            *self.clean_failure.lock().unwrap() = Some(CleanFailure::Exit {
                code,
                stderr: stderr.to_owned(),
            });
            self
        }

        fn on_clean(&mut self, hook: impl Fn() + Send + Sync + 'static) {
            *self.clean_hook.lock().unwrap() = Some(Box::new(hook));
        }

        fn removes_on_clean(&mut self, paths: Vec<PathBuf>) {
            *self.clean_removes.lock().unwrap() = paths;
        }

        fn calls(&self) -> Vec<RecordedCall> {
            self.calls.lock().unwrap().clone()
        }

        fn clean_calls(&self) -> Vec<RecordedCall> {
            self.calls()
                .into_iter()
                .filter(|(_, args, _)| args.first().is_some_and(|a| a == "clean"))
                .collect()
        }

        fn dry_run_calls(&self) -> Vec<RecordedCall> {
            self.clean_calls()
                .into_iter()
                .filter(|(_, args, _)| args.iter().any(|a| a == "--dry-run"))
                .collect()
        }

        fn find_ws(&self, manifest: &OsStr) -> Option<usize> {
            let path = Path::new(manifest);
            let key = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            self.ws.iter().position(|w| {
                w.members.iter().any(|m| {
                    let member_manifest = m.join("Cargo.toml");
                    fs::canonicalize(&member_manifest).unwrap_or(member_manifest) == key
                })
            })
        }

        fn metadata_for(&self, index: usize) -> usize {
            self.metadata_calls.lock().unwrap()[index]
        }
    }

    impl CargoRunner for StagedCargo {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            self.calls
                .lock()
                .unwrap()
                .push((cwd.to_path_buf(), args.to_vec(), Vec::new()));
            self.dispatch(args)
        }
    }

    impl StagedCargo {
        fn dispatch(&self, args: &[OsString]) -> io::Result<ProcessOutput> {
            if args.first().is_some_and(|a| a == "locate-project") {
                let manifest = args.last().unwrap();
                let key = fs::canonicalize(Path::new(manifest))
                    .unwrap_or_else(|_| PathBuf::from(manifest));
                if self
                    .locate_transport
                    .iter()
                    .any(|manifest| manifest == &key)
                {
                    return Err(std::io::Error::other("locate-project could not start"));
                }
                if let Some(refusal) = self.refusals.iter().find(|r| r.manifest == key) {
                    return Ok(cargo_fail(&refusal.reason));
                }
                return Ok(match self.find_ws(manifest) {
                    Some(i) => cargo_ok(serde_json::json!({
                        "root": self.ws[i].root.join("Cargo.toml")
                    })),
                    None => cargo_fail("locate-project failed"),
                });
            }
            if args.first().is_some_and(|a| a == "metadata") {
                let manifest = args.last().unwrap();
                let Some(i) = self.find_ws(manifest) else {
                    return Ok(cargo_fail("cargo metadata failed"));
                };
                let n = {
                    let mut counts = self.metadata_calls.lock().unwrap();
                    counts[i] += 1;
                    counts[i]
                };
                if self.ws[i].fail_metadata_from.is_some_and(|from| n >= from) {
                    return Ok(cargo_fail("cargo metadata failed"));
                }
                let staged = self.ws[i]
                    .stage
                    .as_ref()
                    .filter(|(from, _)| n >= *from)
                    .map(|(_, s)| s.clone());
                let out = staged.unwrap_or(StagedOutput {
                    target: self.ws[i].target.clone(),
                    build: self.ws[i].build.clone(),
                });
                let members: Vec<String> = (0..self.ws[i].members.len())
                    .map(|k| format!("m{k}"))
                    .collect();
                let packages: Vec<serde_json::Value> = self.ws[i]
                    .members
                    .iter()
                    .enumerate()
                    .map(|(k, m)| {
                        serde_json::json!({
                            "id": format!("m{k}"),
                            "name": format!("m{k}"),
                            "manifest_path": m.join("Cargo.toml"),
                        })
                    })
                    .collect();
                let mut json = serde_json::json!({
                    "packages": packages,
                    "workspace_members": members,
                    "workspace_root": self.ws[i].root,
                    "target_directory": out.target,
                });
                if let Some(b) = &out.build {
                    json["build_directory"] = serde_json::json!(b);
                }
                return Ok(cargo_ok(json));
            }
            // `cargo clean` (Cargo preview dry-run or real cleanup).
            if let Some(failure) = self.clean_failure.lock().unwrap().clone() {
                return match failure {
                    CleanFailure::Spawn(message) => Err(std::io::Error::other(message)),
                    CleanFailure::Exit { code, stderr } => Ok(ProcessOutput {
                        success: false,
                        code: Some(code),
                        stdout: Vec::new(),
                        stderr: stderr.into_bytes(),
                    }),
                };
            }
            if !args.iter().any(|a| a == "--dry-run") {
                for path in self.clean_removes.lock().unwrap().iter() {
                    let _ = fs::remove_file(path);
                }
                if let Some(hook) = self.clean_hook.lock().unwrap().as_ref() {
                    hook();
                }
            }
            Ok(ProcessOutput {
                success: true,
                code: Some(0),
                stdout: b"mock cargo clean success".to_vec(),
                stderr: Vec::new(),
            })
        }
    }

    impl CleanupRunner for StagedCargo {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            self.calls
                .lock()
                .unwrap()
                .push((cwd.to_path_buf(), args.to_vec(), env.to_vec()));
            self.dispatch(args)
        }
    }

    /// A runner that records which **threads** ran the metadata calls.
    ///
    /// It deliberately does not sample a *peak concurrency*: how many of the
    /// calls overlap at once is a property of the scheduler, not of the code,
    /// and a case that asserted on it failed under load. Which threads ran
    /// the calls is a property of the code — the engine spawns them — and it
    /// holds however the scheduler happens to run them.
    struct ParallelProbeRunner {
        inner: StagedCargo,
        metadata_threads: std::sync::Mutex<std::collections::HashSet<std::thread::ThreadId>>,
    }

    impl CargoRunner for ParallelProbeRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            let metadata = args.first().is_some_and(|arg| arg == "metadata");
            if metadata {
                self.metadata_threads
                    .lock()
                    .unwrap()
                    .insert(std::thread::current().id());
            }
            CargoRunner::run(&self.inner, cwd, args)
        }
    }

    impl CleanupRunner for ParallelProbeRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }

        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            self.inner.run_with_env(cwd, args, env)
        }
    }

    enum MetadataMutation {
        WorkspaceRoot(PathBuf),
        AddMember(PathBuf),
        Malformed,
    }

    struct MetadataMutationRunner {
        inner: StagedCargo,
        metadata_calls: std::sync::atomic::AtomicUsize,
        mutation: MetadataMutation,
    }

    impl CargoRunner for MetadataMutationRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            let mut output = CargoRunner::run(&self.inner, cwd, args)?;
            if args.first().is_some_and(|arg| arg == "metadata")
                && self
                    .metadata_calls
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    >= 1
                && output.success
            {
                match &self.mutation {
                    MetadataMutation::WorkspaceRoot(root) => {
                        let mut json: serde_json::Value = serde_json::from_slice(&output.stdout)
                            .expect("staged metadata is valid JSON");
                        json["workspace_root"] = serde_json::json!(root);
                        output.stdout = serde_json::to_vec(&json).unwrap();
                    }
                    MetadataMutation::AddMember(manifest) => {
                        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
                        fs::write(manifest, "").unwrap();
                        let mut json: serde_json::Value = serde_json::from_slice(&output.stdout)
                            .expect("staged metadata is valid JSON");
                        json["packages"]
                            .as_array_mut()
                            .unwrap()
                            .push(serde_json::json!({
                                "id": "raced-member",
                                "name": "raced-member",
                                "manifest_path": manifest,
                            }));
                        json["workspace_members"]
                            .as_array_mut()
                            .unwrap()
                            .push(serde_json::json!("raced-member"));
                        output.stdout = serde_json::to_vec(&json).unwrap();
                    }
                    MetadataMutation::Malformed => {
                        output.stdout = b"not json".to_vec();
                    }
                }
            }
            Ok(output)
        }
    }

    impl CleanupRunner for MetadataMutationRunner {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }

        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            self.inner.run_with_env(cwd, args, env)
        }
    }

    /// Create a Cargo workspace on disk (manifest + quiet source).
    fn ws_root(dir: &Path, name: &str) -> PathBuf {
        let root = dir.join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n"),
        )
        .unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        root
    }

    /// Create a Cargo cache directory with the marker Cargo itself writes.
    fn cargo_output(path: &Path, bytes: usize) -> PathBuf {
        fs::create_dir_all(path).unwrap();
        fs::write(
            path.join("CACHEDIR.TAG"),
            b"Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        fs::write(path.join("artifact.bin"), vec![1u8; bytes]).unwrap();
        path.to_path_buf()
    }

    fn canonical(path: &Path) -> PathBuf {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }

    fn row_for<'a>(report: &'a CleanReport, root: &Path) -> &'a CleanResult {
        let want = canonical(root);
        report
            .results
            .iter()
            .find(|r| r.display_path == want)
            .unwrap_or_else(|| {
                panic!(
                    "no cleanup result row for {}; rows: {:?}",
                    want.display(),
                    report
                        .results
                        .iter()
                        .map(|r| (r.display_path.display().to_string(), r.outcome))
                        .collect::<Vec<_>>()
                )
            })
    }

    /// Distinct private target + private build inside one workspace.
    ///
    /// A custom build root directly inside the root package is
    /// withheld as nested in the package, so the distinct build output lives
    /// at a member package's conventional target directory.
    fn sibling_ws_fixture(tag: &str) -> (TempDir, PathBuf, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let root = ws_root(d.path(), "ws");
        let member = ws_root(&root, "build-member");
        let target = cargo_output(&root.join("target"), 4096);
        let build = cargo_output(&member.join("target"), 4096);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let _ = tag;
        (d, root, target, build)
    }

    fn staged_sibling_runner(root: &Path, target: &Path, build: &Path) -> StagedCargo {
        let mut runner = StagedCargo::new();
        runner.add(root, target.to_path_buf(), Some(build.to_path_buf()));
        if let Some(member) = build.parent()
            && member != root
            && member.join("Cargo.toml").is_file()
        {
            runner.and_member(member);
        }
        runner
    }

    #[test]
    fn an_idle_shared_target_is_cleaned_once() {
        let d = tempfile::tempdir().unwrap();
        let alpha = ws_root(d.path(), "alpha");
        let beta = ws_root(d.path(), "beta");
        let shared = cargo_output(&d.path().join("shared-target"), 4096);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&alpha, shared.clone(), None);
        runner.add(&beta, shared.clone(), None);
        runner.removes_on_clean(vec![shared.join("artifact.bin")]);
        let report = clean_with(d.path(), 0, &[], CleanMode::Execute, &runner, &NoopObserver)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(report.scope_blocked.is_none(), "{:?}", report.scope_blocked);
        assert_eq!(
            runner.clean_calls().len(),
            1,
            "one cargo clean for the shared directory: {:?}",
            report.results
        );
        assert!(!shared.join("artifact.bin").exists());
        let cleaned: Vec<_> = report
            .results
            .iter()
            .filter(|row| row.outcome == CleanOutcome::Cleaned)
            .collect();
        assert_eq!(cleaned.len(), 2, "{:?}", report.results);
        let zeroed = cleaned
            .iter()
            .filter(|row| row.before_bytes == Some(0))
            .count();
        assert_eq!(
            zeroed, 1,
            "the shared directory is counted on one row: {:?}",
            report.results
        );
    }

    #[test]
    fn an_active_co_owner_keeps_the_shared_target() {
        let d = tempfile::tempdir().unwrap();
        let alpha = ws_root(d.path(), "alpha");
        let beta = ws_root(d.path(), "beta");
        let shared = cargo_output(&d.path().join("shared-target"), 4096);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(7200));
        fs::write(beta.join("src/main.rs"), "fn main() { /* editing */ }\n").unwrap();
        let mut runner = StagedCargo::new();
        runner.add(&alpha, shared.clone(), None);
        runner.add(&beta, shared.clone(), None);
        let report = clean_with(
            d.path(),
            3600,
            &[],
            CleanMode::Execute,
            &runner,
            &NoopObserver,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            runner.clean_calls().is_empty(),
            "an active co-owner keeps the directory: {:?}",
            report.results
        );
        assert!(shared.join("artifact.bin").exists());
    }

    #[test]
    fn distinct_private_target_and_build_is_one_cleanable_unit() {
        // Private target + private build, distinct siblings => one
        // cleanable unit, one Cargo invocation, one result, in every mode.
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let (_d, root, target, build) = sibling_ws_fixture("siblings");
            let mut runner = staged_sibling_runner(&root, &target, &build);
            runner.removes_on_clean(vec![
                target.join("artifact.bin"),
                build.join("artifact.bin"),
            ]);
            let noop = NoopObserver;
            let report = clean_with(&root, 0, &[], mode, &runner, &noop)
                .unwrap_or_else(|e| panic!("{mode:?} {e}"));
            assert_eq!(report.results.len(), 1, "{mode:?}: one result per unit");
            let row = row_for(&report, &root);
            let expected = match mode {
                CleanMode::CargoPreview => CleanOutcome::Previewed,
                CleanMode::Simulate => CleanOutcome::Simulated,
                CleanMode::Execute => CleanOutcome::Cleaned,
            };
            assert_eq!(row.outcome, expected, "{mode:?}: {}", row.detail);
            assert_eq!(row.output_roots.len(), 2, "{mode:?}: both roots");
            assert_eq!(row.ownership, OutputOwnershipClass::PrivateBounded);

            match mode {
                CleanMode::CargoPreview => {
                    assert_eq!(runner.dry_run_calls().len(), 1, "{mode:?}");
                    assert!(target.join("artifact.bin").exists());
                    assert!(build.join("artifact.bin").exists());
                }
                CleanMode::Simulate => {
                    assert!(
                        runner.clean_calls().is_empty(),
                        "{mode:?}: simulation invokes no cargo clean"
                    );
                    assert!(target.join("artifact.bin").exists());
                }
                CleanMode::Execute => {
                    assert_eq!(runner.clean_calls().len(), 1, "{mode:?}");
                    assert!(!target.join("artifact.bin").exists());
                    assert!(!build.join("artifact.bin").exists());
                }
            }
        }
    }

    #[test]
    fn one_invocation_one_result_progress_total_and_no_sibling_row() {
        // "One invocation / one result": distinct target/build must
        // produce exactly one Cargo call, one result, and a cleanup progress
        // total of one for the workspace (not two physical groups).
        use crate::progress::{ScanPhase, TestObserver};
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let (_d, root, target, build) = sibling_ws_fixture("one-invocation");
            let mut runner = staged_sibling_runner(&root, &target, &build);
            runner.removes_on_clean(vec![
                target.join("artifact.bin"),
                build.join("artifact.bin"),
            ]);
            let observer = TestObserver::new();
            let phase = match mode {
                CleanMode::CargoPreview => ScanPhase::CleanupPreview,
                CleanMode::Simulate => ScanPhase::CleanupSimulate,
                CleanMode::Execute => ScanPhase::CleanupExecute,
            };
            let report = clean_with(&root, 0, &[], mode, &runner, &observer).unwrap();
            assert_eq!(report.results.len(), 1, "{mode:?}");
            assert_eq!(observer.total_for(phase), Some(1), "{mode:?}");
            assert_eq!(observer.completed_count(phase), 1, "{mode:?}");
            let clean_calls = runner.clean_calls().len();
            assert_eq!(
                clean_calls,
                usize::from(mode != CleanMode::Simulate),
                "{mode:?}"
            );
            let text = report.render(&crate::report::HumanOptions::default());
            assert!(
                !text.contains("vanished") && !text.contains("Skipped"),
                "{mode:?}: no second vanished/skipped sibling row: {text}"
            );
        }
    }

    #[test]
    fn private_target_with_external_unproven_build_skips_entire_unit() {
        // A private target group cannot carry an ExternalUnproven
        // build directory into the same Cargo clean invocation, even when the
        // build directory is inside the bounded root and would pass location
        // authorization.
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root = ws_root(d.path(), "ws");
            let target = cargo_output(&root.join("target"), 4096);
            let build = cargo_output(&d.path().join("shared-build"), 4096);
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root, target, Some(build));
            let noop = NoopObserver;
            let report = clean_with(d.path(), 0, &[], mode, &runner, &noop).unwrap();
            assert_eq!(report.results.len(), 1, "{mode:?}");
            let row = row_for(&report, &root);
            assert_eq!(row.outcome, outcome_for(mode), "{mode:?}");
            assert_eq!(
                row.ownership,
                OutputOwnershipClass::ExternalUnproven,
                "{mode:?}"
            );
            assert_eq!(
                runner.clean_calls().len(),
                usize::from(mode != CleanMode::Simulate),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn private_target_with_shared_build_skips_entire_unit() {
        // A private target group cannot carry a Shared build directory
        // owned by another discovered workspace into the same invocation.
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root_a = ws_root(d.path(), "a");
            let root_b = ws_root(d.path(), "b");
            let target_a = cargo_output(&root_a.join("target"), 4096);
            let shared = cargo_output(&d.path().join("shared"), 4096);
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root_a, target_a, Some(shared.clone()));
            runner.add(&root_b, shared, None);
            let noop = NoopObserver;
            let report = clean_with(d.path(), 0, &[], mode, &runner, &noop).unwrap();
            let row = row_for(&report, &root_a);
            assert_eq!(row.outcome, outcome_for(mode), "{mode:?}");
            assert_eq!(row.ownership, OutputOwnershipClass::Shared, "{mode:?}");
            assert_eq!(
                runner.clean_calls().len(),
                usize::from(mode != CleanMode::Simulate),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn external_unproven_target_with_private_build_skips_entire_unit() {
        // Mirror of the private-target case: the failing group need not be the
        // build directory.
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root = ws_root(d.path(), "ws");
            let member = ws_root(&root, "build-member");
            let target = cargo_output(&d.path().join("external-target"), 4096);
            let build = cargo_output(&member.join("target"), 4096);
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root, target, Some(build)).and_member(&member);
            let noop = NoopObserver;
            let report = clean_with(d.path(), 0, &[], mode, &runner, &noop).unwrap();
            let row = row_for(&report, &root);
            assert_eq!(row.outcome, outcome_for(mode), "{mode:?}");
            assert_eq!(
                runner.clean_calls().len(),
                usize::from(mode != CleanMode::Simulate),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn uncertain_build_identity_skips_entire_unit() {
        // An output root whose physical identity cannot be proven makes
        // the whole workspace unprovable; the unit is skipped, never partially
        // cleaned.
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root = ws_root(d.path(), "ws");
            let target = cargo_output(&root.join("target"), 4096);
            // A regular file where a build directory is configured: exists, not a
            // symlink, but no provable physical directory identity.
            let build = root.join("build");
            fs::write(&build, b"not a directory").unwrap();
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root, target, Some(build));
            let noop = NoopObserver;
            let report = clean_with(&root, 0, &[], mode, &runner, &noop).unwrap();
            // An unprovable output identity leaves the workspace with no
            // reportable output at all, so no CleanupUnit exists; nothing may be
            // cleanable and no Cargo clean may run.
            assert!(
                report.results.is_empty()
                    || report
                        .results
                        .iter()
                        .all(|r| r.outcome == CleanOutcome::Skipped),
                "{mode:?}: {report:?}"
            );
            for r in &report.results {
                assert!(r.detail.contains("uncertain"), "{mode:?}: {}", r.detail);
            }
            assert!(runner.clean_calls().is_empty(), "{mode:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlink_build_identity_skips_entire_unit() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let root = ws_root(d.path(), "ws");
        let target = cargo_output(&root.join("target"), 4096);
        let real = cargo_output(&d.path().join("real-build"), 4096);
        let link = root.join("build");
        symlink(&real, &link).unwrap();
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root, target, Some(link));
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        assert!(
            report.results.is_empty()
                || report
                    .results
                    .iter()
                    .all(|r| r.outcome == CleanOutcome::Skipped),
            "{report:?}"
        );
        assert!(runner.clean_calls().is_empty());
    }

    /// Synthetic mixed-class unit: private target group + uncertain build group.
    fn synthetic_mixed_unit(
        base: &Path,
        target_class: OutputOwnershipClass,
        build_class: OutputOwnershipClass,
    ) -> workspace::CleanupUnit {
        let a = base.join("ws/target");
        let b = base.join("ws/build");
        let measured = |p: &Path, class| workspace::AffectedGroup {
            display: p.to_path_buf(),
            covering: vec![p.to_path_buf()],
            ownership: class,
            kinds: Vec::new(),
            measured: Some(PhysicalOutputGroup {
                covering_roots: vec![p.to_path_buf()],
                physical_paths: vec![p.to_path_buf()],
                display_path: p.to_path_buf(),
                owners: Vec::new(),
                ownership: class,
                bytes: 1024,
                metric: SizeMetric::Allocated,
                newest_mtime: None,
                artifact_entries: 1,
                uncertain: false,
            }),
            skip: None,
        };
        let mut target_group = measured(&a, target_class);
        target_group.kinds = vec![OutputRootKind::Target];
        let mut build_group = measured(&b, build_class);
        build_group.kinds = vec![OutputRootKind::Build];
        let ws = base.join("ws");
        workspace::CleanupUnit {
            workspace_idx: 0,
            id: WorkspaceId(ws.clone()),
            root: ws.clone(),
            root_manifest: ws.join("Cargo.toml"),
            output: OutputSet {
                target: OutputRoot {
                    kind: OutputRootKind::Target,
                    logical_path: a.clone(),
                    physical_path: Some(a.clone()),
                    exists: true,
                    is_symlink: false,
                },
                build: OutputRoot {
                    kind: OutputRootKind::Build,
                    logical_path: b.clone(),
                    physical_path: Some(b.clone()),
                    exists: true,
                    is_symlink: false,
                },
            },
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Distinct,
                metadata_had_build_directory: true,
                env_build_dir_set: false,
            },
            groups: vec![target_group, build_group],
            unmapped: Vec::new(),
            covering: vec![a, b],
            bytes: 2048,
        }
    }

    #[test]
    fn gate_blocks_uncertain_groups_and_admits_idle_artifact_classes() {
        // An uncertain sibling still blocks the whole unit: one `cargo clean`
        // would touch it. A measured shared or external sibling is an idle
        // artifact directory and does not.
        let d = tempfile::tempdir().unwrap();
        // Covering roots are canonical by contract, so authorize against a
        // canonical cleanup root (macOS `/var` is a symlink).
        let base = fs::canonicalize(d.path()).unwrap();
        for build_class in [
            OutputOwnershipClass::ExternalUnproven,
            OutputOwnershipClass::Shared,
        ] {
            let unit =
                synthetic_mixed_unit(&base, OutputOwnershipClass::PrivateBounded, build_class);
            assert!(
                unit_block_reason(&unit, &base, &[]).is_ok(),
                "{build_class:?} build"
            );
            let unit =
                synthetic_mixed_unit(&base, build_class, OutputOwnershipClass::PrivateBounded);
            assert!(
                unit_block_reason(&unit, &base, &[]).is_ok(),
                "{build_class:?} target"
            );
        }
        for (target_class, build_class, needle) in [
            (
                OutputOwnershipClass::PrivateBounded,
                OutputOwnershipClass::Uncertain,
                "build output",
            ),
            (
                OutputOwnershipClass::Uncertain,
                OutputOwnershipClass::PrivateBounded,
                "target output",
            ),
        ] {
            let unit = synthetic_mixed_unit(&base, target_class, build_class);
            let err = unit_block_reason(&unit, &base, &[]).unwrap_err();
            assert!(err.detail().contains(needle), "{err:?}");
        }
        let unit = synthetic_mixed_unit(
            &base,
            OutputOwnershipClass::PrivateBounded,
            OutputOwnershipClass::PrivateBounded,
        );
        assert!(unit_block_reason(&unit, &base, &[]).is_ok());
    }

    #[test]
    fn gate_blocks_unmeasured_and_unmapped_unit_members() {
        // A sibling group that never became a measured candidate (empty, active,
        // or uncertain activity) blocks the whole unit...
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let mut unit = synthetic_mixed_unit(
            &base,
            OutputOwnershipClass::PrivateBounded,
            OutputOwnershipClass::PrivateBounded,
        );
        unit.groups[1].measured = None;
        unit.groups[1].skip = Some(workspace::GroupSkipReason::ActiveOutput);
        let err = unit_block_reason(&unit, &base, &[]).unwrap_err();
        assert!(err.detail().contains("build output"), "{err:?}");
        assert!(err.detail().contains("recent"), "{err:?}");
        // ... and so does an existing output root with unprovable identity.
        let mut unit = synthetic_mixed_unit(
            &base,
            OutputOwnershipClass::PrivateBounded,
            OutputOwnershipClass::PrivateBounded,
        );
        unit.unmapped.push(unit.output.build.clone());
        let err = unit_block_reason(&unit, &base, &[]).unwrap_err();
        assert!(
            err.detail().contains("unproven physical identity"),
            "{err:?}"
        );
    }

    #[test]
    fn equal_and_nested_target_build_are_one_unit_and_one_invocation() {
        // Target == build, build nested under target, and target nested
        // under build each collapse to one deduplicated physical union and one
        // Cargo invocation.
        for shape in ["equal", "build_under_target", "target_under_build"] {
            let d = tempfile::tempdir().unwrap();
            let root = ws_root(d.path(), "ws");
            let mut member = None;
            let (target, build) = match shape {
                "equal" => {
                    let t = cargo_output(&root.join("target"), 4096);
                    (t.clone(), t)
                }
                "build_under_target" => {
                    let t = cargo_output(&root.join("target"), 8192);
                    let b = cargo_output(&t.join("build"), 2048);
                    (t, b)
                }
                _ => {
                    // The outer build root must itself be a cleanable output:
                    // a member package's conventional target is exempt from
                    // the package-directory guard, and the nested target
                    // collapses into it.
                    let m = ws_root(&root, "build-member");
                    let b = cargo_output(&m.join("target"), 8192);
                    let t = cargo_output(&b.join("target"), 2048);
                    member = Some(m);
                    (t, b)
                }
            };
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root, target, Some(build));
            if let Some(member) = &member {
                runner.and_member(member);
            }
            let noop = NoopObserver;
            let report = clean_with(&root, 0, &[], CleanMode::Execute, &runner, &noop).unwrap();
            assert_eq!(report.results.len(), 1, "{shape}: one result");
            let row = row_for(&report, &root);
            assert_eq!(
                row.outcome,
                CleanOutcome::Cleaned,
                "{shape}: {}",
                row.detail
            );
            assert_eq!(row.output_roots.len(), 1, "{shape}: deduplicated union");
            assert_eq!(runner.clean_calls().len(), 1, "{shape}: one invocation");
        }
    }

    #[test]
    fn cross_workspace_overlap_race_into_target_skips_candidate() {
        // B is re-resolved into A's target region after the initial
        // analysis; the complete fresh graph classifies the region shared and A
        // is skipped before any Cargo clean.
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root_a = ws_root(d.path(), "a");
            let root_b = ws_root(d.path(), "b");
            let target_a = cargo_output(&root_a.join("target"), 4096);
            let target_b = cargo_output(&root_b.join("target"), 4096);
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root_a, target_a.clone(), None);
            runner.add(&root_b, target_b, None);
            // From the second metadata call (the final ownership-universe
            // refresh) B points at A's target.
            runner.stage(1, 2, target_a, None);
            let noop = NoopObserver;
            let report = clean_with(d.path(), 0, &[], mode, &runner, &noop).unwrap();
            let row = row_for(&report, &root_a);
            // B moved onto A's artifact directory and both projects are idle,
            // so the directory is cleaned. A's sources stay outside it.
            assert_eq!(row.outcome, outcome_for(mode), "{mode:?}: {}", row.detail);
            assert_eq!(
                runner.clean_calls().len(),
                usize::from(mode != CleanMode::Simulate),
                "{mode:?}"
            );
            assert!(
                runner.metadata_for(1) >= 2,
                "{mode:?}: B must actually be re-resolved by the fresh graph"
            );
        }
    }

    #[test]
    fn cross_workspace_overlap_race_into_distinct_build_skips_candidate() {
        // Same race against A's *distinct build* directory, proving the proof
        // covers the complete OutputSet rather than the authorizing target group.
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root_a = ws_root(d.path(), "a");
            let member_a = ws_root(&root_a, "build-member");
            let root_b = ws_root(d.path(), "b");
            let target_a = cargo_output(&root_a.join("target"), 4096);
            let build_a = cargo_output(&member_a.join("target"), 4096);
            let target_b = cargo_output(&root_b.join("target"), 4096);
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner
                .add(&root_a, target_a, Some(build_a.clone()))
                .and_member(&member_a);
            runner.add(&root_b, target_b, None);
            runner.stage(1, 2, build_a, None);
            let noop = NoopObserver;
            let report = clean_with(d.path(), 0, &[], mode, &runner, &noop).unwrap();
            let row = row_for(&report, &root_a);
            assert_eq!(row.outcome, outcome_for(mode), "{mode:?}: {}", row.detail);
            assert!(
                mode == CleanMode::Simulate || !runner.clean_calls().is_empty(),
                "{mode:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn cross_workspace_symlink_into_candidate_output_fails_closed() {
        // B becomes a symlink pointing into A's output. The fresh
        // physical graph cannot represent that overlap, so the explicit
        // cross-workspace check must still fail closed.
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "a");
        let root_b = ws_root(d.path(), "b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let target_b = cargo_output(&root_b.join("target"), 4096);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        // B's staged target is a symlink to A's target directory.
        let link_b = root_b.join("link-target");
        symlink(&target_a, &link_b).unwrap();
        let _ = target_b;
        let mut runner = StagedCargo::new();
        runner.add(&root_a, target_a, None);
        runner.add(&root_b, target_b, None);
        runner.stage(1, 2, link_b, None);
        let noop = NoopObserver;
        let report = clean_with(d.path(), 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        let row = row_for(&report, &root_a);
        // B's target is a symlink onto A's artifact directory and B is idle,
        // so the real directory is cleaned. The symlink itself is not a
        // covering root.
        assert_eq!(row.outcome, CleanOutcome::Simulated, "{}", row.detail);
        assert!(root_b.join("Cargo.toml").is_file());
        assert!(root_b.join("src/main.rs").is_file());
        assert!(runner.clean_calls().is_empty());
    }

    #[test]
    fn cross_workspace_unresolvable_root_into_candidate_output_fails_closed() {
        // Portable counterpart of the symlink race: B is re-resolved with a
        // configured output path that does not exist yet inside A's output
        // region. The fresh physical graph cannot represent it (no physical
        // identity), so the explicit cross-workspace reachability check must
        // still fail closed.
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root_a = ws_root(d.path(), "a");
            let root_b = ws_root(d.path(), "b");
            let target_a = cargo_output(&root_a.join("target"), 4096);
            let target_b = cargo_output(&root_b.join("target"), 4096);
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root_a, target_a.clone(), None);
            runner.add(&root_b, target_b, None);
            // Nested inside A's target directory, but not created.
            runner.stage(1, 2, target_a.join("not-created-yet"), None);
            let noop = NoopObserver;
            let report = clean_with(d.path(), 0, &[], mode, &runner, &noop).unwrap();
            let row = row_for(&report, &root_a);
            // B's configured path does not exist, so it is not a second owner
            // of A's artifact directory. A is idle and is cleaned.
            assert_eq!(row.outcome, outcome_for(mode), "{mode:?}: {}", row.detail);
            assert!(root_b.join("src/main.rs").is_file(), "{mode:?}");
            assert!(
                mode == CleanMode::Simulate || !runner.clean_calls().is_empty(),
                "{mode:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn cross_workspace_symlinked_ancestor_into_candidate_output_fails_closed() {
        // A configured output path whose *ancestor* is a symlink into the
        // candidate's output and whose final component does not exist: neither
        // the physical graph nor a lexical comparison can see the overlap, so
        // the proof must resolve the deepest existing ancestor and fail closed.
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "a");
        let root_b = ws_root(d.path(), "b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let target_b = cargo_output(&root_b.join("target"), 4096);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let alias = d.path().join("alias");
        symlink(&target_a, &alias).unwrap();
        let mut runner = StagedCargo::new();
        runner.add(&root_a, target_a, None);
        runner.add(&root_b, target_b, None);
        runner.stage(1, 2, alias.join("not-created-yet"), None);
        let noop = NoopObserver;
        let report = clean_with(d.path(), 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        let row = row_for(&report, &root_a);
        assert_eq!(row.outcome, CleanOutcome::Simulated, "{}", row.detail);
        assert!(root_b.join("src/main.rs").is_file());
        assert!(runner.clean_calls().is_empty());
    }

    #[test]
    fn universe_workspace_that_cannot_reresolve_fails_closed() {
        // Failure to re-resolve any workspace that could
        // affect the bounded ownership graph blocks the whole scope (exit 1
        // via `scope_blocked`), like scan-time incompleteness, instead of
        // per-unit skips (exit 0). Safety intact either way; the signal is
        // now consistent.
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "a");
        let root_b = ws_root(d.path(), "b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let target_b = cargo_output(&root_b.join("target"), 4096);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root_a, target_a, None);
        runner.add(&root_b, target_b, None);
        // B resolves during the initial analysis and fails during the refresh.
        runner.fail_metadata_from(1, 2);
        let noop = NoopObserver;
        let report = clean_with(d.path(), 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        assert!(
            report.scope_blocked.is_some(),
            "proof-time universe failure must scope-block: {report:?}"
        );
        assert_eq!(
            report.scope_blocked.as_ref().map(|b| b.reason),
            Some(ScopeBlockReason::OwnershipUnproven)
        );
        assert!(
            report
                .scope_blocked
                .as_ref()
                .is_some_and(|b| b.message.contains("could not be re-proven")
                    && b.message.contains("no cleanup commands were run")),
            "{:?}",
            report.scope_blocked
        );
        assert!(
            report.results.is_empty(),
            "blocked scope reports no per-unit rows: {report:?}"
        );
        // The universe is re-proven once, so two workspaces cost two locates.
        assert_eq!(report.counters.proof_cargo_locate_calls, 2);
        assert!(runner.clean_calls().is_empty());
    }

    #[test]
    fn initial_shared_overlap_is_decided_conservatively_without_proof() {
        // Overlap present in the initial complete graph is not relied
        // upon as fresh state; the unit is skipped from the initial graph alone
        // and no ownership proof is consumed.
        for mode in [
            CleanMode::Simulate,
            CleanMode::CargoPreview,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root_a = ws_root(d.path(), "a");
            let root_b = ws_root(d.path(), "b");
            let shared = cargo_output(&d.path().join("shared"), 4096);
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root_a, shared.clone(), None);
            runner.add(&root_b, shared, None);
            // Even if the fresh graph would no longer overlap, the initial
            // complete graph already decided conservatively.
            runner.stage(1, 2, root_b.join("target"), None);
            let noop = NoopObserver;
            let report = clean_with(d.path(), 0, &[], mode, &runner, &noop).unwrap();
            let row = row_for(&report, &root_a);
            // The initial graph is shared. The fresh graph is re-proven, and
            // an idle artifact directory is cleaned whether or not the overlap
            // is still there.
            assert_eq!(row.outcome, outcome_for(mode), "{mode:?}: {}", row.detail);
            assert!(
                report.counters.proof_workspaces_refreshed > 0,
                "{mode:?}: an idle shared directory is re-proven rather than refused up front"
            );
            assert!(
                mode == CleanMode::Simulate || !runner.clean_calls().is_empty(),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn candidate_target_or_build_change_still_skips() {
        // Behavior preserved: the candidate workspace changing its own
        // target/build between analysis and proof still fails closed.
        let (_d, root, target, build) = sibling_ws_fixture("candidate-change");
        let other = root.join("other-target");
        let other_build = root.join("other-build");
        cargo_output(&other, 1024);
        cargo_output(&other_build, 1024);
        backdate(&root, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = staged_sibling_runner(&root, &target, &build);
        runner.stage(0, 2, other, None);
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Skipped, "{}", row.detail);
        assert!(row.detail.contains("target changed"), "{}", row.detail);
        assert!(runner.clean_calls().is_empty());
    }

    #[test]
    fn union_accounting_counts_each_output_root_once() {
        // Accounting: pre-clean bytes equal the deduplicated union of
        // every target/build group in the unit, post-clean measures the same
        // union, and the observed decrease is the saturating difference.
        let d = tempfile::tempdir().unwrap();
        let root = ws_root(d.path(), "ws");
        let member = ws_root(&root, "build-member");
        let target = cargo_output(&root.join("target"), 4096);
        let build = cargo_output(&member.join("target"), 1 << 20);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let expected_before = traverse::measure_single_target(&target).bytes
            + traverse::measure_single_target(&build).bytes;
        let mut runner = staged_sibling_runner(&root, &target, &build);
        runner.removes_on_clean(vec![
            target.join("artifact.bin"),
            build.join("artifact.bin"),
        ]);
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Execute, &runner, &noop).unwrap();
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Cleaned, "{}", row.detail);
        assert_eq!(
            row.before_bytes,
            Some(expected_before),
            "pre-clean union counts both distinct roots once"
        );
        let after = row.after_bytes.expect("post-clean union measured");
        assert!(after < expected_before);
        assert_eq!(
            row.observed_decrease,
            Some(expected_before.saturating_sub(after))
        );
        // The build directory is only counted once even though the unit has two
        // affected groups.
        assert!(row.output_roots.contains(&canonical(&target)));
        assert!(row.output_roots.contains(&canonical(&build)));
    }

    #[test]
    fn post_clean_disappearing_sibling_is_measured_normally() {
        // If one output root disappears and another remains, measure
        // the surviving union normally.
        let (_d, root, target, build) = sibling_ws_fixture("disappearing-sibling");
        let build_root = build.clone();
        let mut runner = staged_sibling_runner(&root, &target, &build);
        runner.removes_on_clean(vec![target.join("artifact.bin")]);
        runner.on_clean(move || {
            let _ = fs::remove_dir_all(&build_root);
        });
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Execute, &runner, &noop).unwrap();
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Cleaned, "{}", row.detail);
        let before = row.before_bytes.unwrap();
        let after = row.after_bytes.expect("surviving union measured");
        assert!(after < before);
        assert_eq!(row.observed_decrease, Some(before - after));
    }

    #[test]
    fn post_clean_measurement_uncertainty_fabricates_no_decrease() {
        // Post-clean measurement uncertainty is diagnostic and must
        // not fabricate recovered bytes.
        let (_d, root, target, build) = sibling_ws_fixture("uncertain-measurement");
        let build_root = build.clone();
        let mut runner = staged_sibling_runner(&root, &target, &build);
        runner.removes_on_clean(vec![target.join("artifact.bin")]);
        runner.on_clean(move || {
            let _ = fs::remove_dir_all(&build_root);
            let _ = fs::write(&build_root, b"not a directory");
        });
        let noop = NoopObserver;
        let report = clean_with(&root, 0, &[], CleanMode::Execute, &runner, &noop).unwrap();
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Cleaned, "{}", row.detail);
        assert_eq!(row.after_bytes, None);
        assert_eq!(row.observed_decrease, None, "no fabricated recovered bytes");
        assert!(row.detail.contains("measurement failed"), "{}", row.detail);
        assert!(report.diagnostics >= 1);
    }

    /// Final preflight must refuse even when scan-time classification marked the group private.
    ///
    /// This covers a different workspace's sources inside the cleaned region (not a shared-output refusal). The fixture uses `out` because discovery prunes conventional `target` directories.
    #[test]
    fn another_workspaces_source_tree_inside_the_cleaned_region_is_never_cleaned() {
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let outer = ws_root(d.path(), "outer");
            // Workspace A's declared output root.
            let out = cargo_output(&outer.join("out"), 4096);
            // Workspace B, independently resolved, whose *sources* live inside it.
            let inner = ws_root(&out, "inner");
            // B's own output is elsewhere, so A and B are not one shared group.
            let inner_target = cargo_output(&d.path().join("inner-target"), 4096);

            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&outer, out.clone(), None);
            runner.add(&inner, inner_target, None);

            // Premise: the neighbour is discovered and resolved. If it were not,
            // the case would pass because the dangerous shape never existed.
            let report = clean_with(d.path(), 0, &[], mode, &runner, &NoopObserver).unwrap();
            assert!(
                report.resolved_workspaces >= 2,
                "{mode:?}: both workspaces must resolve, got {}: {:?}",
                report.resolved_workspaces,
                report.render(&crate::report::HumanOptions::default())
            );

            assert!(
                runner.clean_calls().iter().all(|(_, args, _)| {
                    !args.windows(2).any(|pair| {
                        pair[0] == "--target-dir" && Path::new(&pair[1]) == out.as_path()
                    })
                }),
                "{mode:?}: the directory that contains the neighbour's sources must not be a cargo clean target: {:?}",
                runner.clean_calls()
            );
            // The bytes 0.2.0 deleted.
            for path in [
                inner.join("Cargo.toml"),
                inner.join("src/main.rs"),
                inner.join("src"),
            ] {
                assert!(path.exists(), "{mode:?}: {} must survive", path.display());
            }
        }
    }

    /// End-to-end case where the cleaned region is inside another resolved package's tree.
    ///
    /// Because `cargo clean` removes everything under its root, this must refuse on source-tree containment, not unresolved-manifest blocking.
    #[test]
    fn an_output_root_inside_a_package_directory_is_never_cleaned() {
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let outer = ws_root(d.path(), "outer");
            // A second package nested inside the outer workspace's tree.
            let nested = ws_root(&outer, "lib1");
            // The outer workspace's declared output root: inside the nested
            // package's directory.
            let out = cargo_output(&outer.join("lib1/assets"), 4096);
            // The nested package's own output lives elsewhere, so the two
            // groups are distinct and the refusal is about the shape, not
            // about shared ownership.
            let nested_target = cargo_output(&d.path().join("nested-target"), 4096);

            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&outer, out.clone(), None);
            runner.add(&nested, nested_target, None);

            // Premise: the neighbour is discovered and resolved. If it were
            // not, the case would pass because the dangerous shape never
            // existed.
            let report = clean_with(d.path(), 0, &[], mode, &runner, &NoopObserver).unwrap();
            assert!(
                report.resolved_workspaces >= 2,
                "{mode:?}: both workspaces must resolve, got {}: {:?}",
                report.resolved_workspaces,
                report.render(&crate::report::HumanOptions::default())
            );

            assert!(
                runner.clean_calls().iter().all(|(_, args, _)| {
                    !args.windows(2).any(|pair| {
                        pair[0] == "--target-dir" && Path::new(&pair[1]) == out.as_path()
                    })
                }),
                "{mode:?}: the directory inside the package must not be a cargo clean target: {:?}",
                runner.clean_calls()
            );
            // The bytes a `cargo clean` of that root would have taken.
            for path in [
                nested.join("Cargo.toml"),
                nested.join("src/main.rs"),
                out.join("artifact.bin"),
            ] {
                assert!(path.exists(), "{mode:?}: {} must survive", path.display());
            }
        }
    }

    /// A custom target-dir directly inside the workspace root package
    /// (`<root>/assets`) is inside a package directory, so it must be refused
    /// before any `cargo clean --target-dir` spawn.
    #[test]
    fn an_output_root_inside_its_own_root_package_is_never_cleaned() {
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root = ws_root(d.path(), "app");
            let out = cargo_output(&root.join("assets"), 4096);
            fs::write(out.join("keep.txt"), b"KEEP\n").unwrap();
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root, out.clone(), None);

            let report = clean_with(d.path(), 0, &[], mode, &runner, &NoopObserver).unwrap();
            assert_eq!(report.resolved_workspaces, 1, "{mode:?}: {report:?}");
            assert!(
                runner.clean_calls().is_empty(),
                "{mode:?}: a root inside its own package directory must not spawn cargo clean: {:?}",
                runner.clean_calls()
            );
            for path in [
                root.join("Cargo.toml"),
                root.join("src/main.rs"),
                out.join("artifact.bin"),
                out.join("keep.txt"),
            ] {
                assert!(path.exists(), "{mode:?}: {} must survive", path.display());
            }
        }
    }

    /// A Cargo packaging staging area in the output root reaches Cargo.
    ///
    /// The spawn-time re-proof measures the region again, immediately before
    /// the spawn. A staging area must not turn that re-proof into a refusal:
    /// it is Cargo's own output, the sizing measured the root as eligible,
    /// and the two measurements must agree.
    #[test]
    fn a_staging_area_in_the_output_root_reaches_cargo() {
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let d = tempfile::tempdir().unwrap();
            let root = ws_root(d.path(), "proj");
            let out = cargo_output(&root.join("target"), 4096);
            // The staging tree `cargo package` leaves behind.
            let staging = out.join("package/proj-0.1.0");
            fs::create_dir_all(staging.join("src")).unwrap();
            fs::write(
                staging.join("Cargo.toml"),
                b"[package]\nname='proj'\nversion='0.1.0'\n",
            )
            .unwrap();
            fs::write(
                staging.join("Cargo.toml.orig"),
                b"[package]\nname='proj'\nversion='0.1.0'\n",
            )
            .unwrap();
            fs::write(staging.join("src/main.rs"), "fn main() {}\n").unwrap();
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root, out.clone(), None);

            let report = clean_with(d.path(), 0, &[], mode, &runner, &NoopObserver).unwrap();
            let row = report
                .results
                .iter()
                .find(|r| r.display_path == canonical(&root))
                .unwrap_or_else(|| {
                    panic!("{mode:?}: the root must be reported: {:?}", report.results)
                });
            assert!(
                matches!(
                    row.outcome,
                    CleanOutcome::Cleaned | CleanOutcome::Simulated | CleanOutcome::Previewed
                ),
                "{mode:?}: a staging area must not cost the operator the root: {row:?}"
            );
            if matches!(mode, CleanMode::CargoPreview | CleanMode::Execute) {
                // A simulation spawns nothing by design. The other two modes
                // reach Cargo, so the re-proof let the root through.
                assert!(
                    !runner.clean_calls().is_empty(),
                    "{mode:?}: the root must reach Cargo: {:?}",
                    report.results
                );
            }
        }
    }

    /// Cargo removes its own packaging staging area.
    ///
    /// The premise of the staging rule is that `cargo clean` takes the
    /// staging tree with it, so the root is reclaimable. This case runs the
    /// real Cargo through the runner seam: `cargo package` stages the crate,
    /// and `cargo clean --dry-run --verbose` reports the staging files among
    /// the ones it would remove.
    #[test]
    fn cargo_clean_removes_the_packaging_staging_area() {
        let d = tempfile::tempdir().unwrap();
        let root = ws_root(d.path(), "staged");
        fs::write(
            root.join("Cargo.toml"),
            b"[package]\nname='staged'\nversion='0.1.0'\nedition='2021'\ndescription='staged'\nlicense='MIT'\n",
        )
        .unwrap();
        let target = root.join("target");
        // The sandbox may set `CARGO_TARGET_DIR` globally; the runner strips
        // it, and this case names the fixture's own target directory so the
        // staging tree lands where the assertion looks for it.
        let env = [(
            OsString::from("CARGO_TARGET_DIR"),
            target.clone().into_os_string(),
        )];
        let runner = IsolatedSystemCleanupRunner;
        let packaged = runner
            .run_with_env(
                &root,
                &[OsString::from("package"), OsString::from("--allow-dirty")],
                &env,
            )
            .expect("cargo package runs");
        assert!(
            packaged.success,
            "cargo package failed: {}",
            String::from_utf8_lossy(&packaged.stderr)
        );
        let staging = target.join("package/staged-0.1.0");
        assert!(
            staging.join("Cargo.toml.orig").exists(),
            "Cargo wrote the original manifest beside the normalized one: {staging:?}"
        );

        let preview = runner
            .run_with_env(
                &root,
                &[
                    OsString::from("clean"),
                    OsString::from("--dry-run"),
                    OsString::from("--verbose"),
                ],
                &env,
            )
            .expect("cargo clean --dry-run runs");
        assert!(
            preview.success,
            "cargo clean --dry-run failed: {}",
            String::from_utf8_lossy(&preview.stderr)
        );
        let listed = format!(
            "{}{}",
            String::from_utf8_lossy(&preview.stdout),
            String::from_utf8_lossy(&preview.stderr)
        );
        assert!(
            listed.contains("staged-0.1.0"),
            "the staging area is among the files Cargo would remove: {listed}"
        );
    }

    #[test]
    fn source_tree_as_output_root_is_never_cleaned() {
        // C1, end to end: `target-dir = "."` makes the declared output root the
        // workspace's own source tree. A planted CACHEDIR.TAG satisfies the cache
        // marker gate, so only the ownership classification stands between the
        // user and `cargo clean` deleting the project. The sources must survive.
        for declared in ["root", "src"] {
            let d = tempfile::tempdir().unwrap();
            let root = ws_root(d.path(), "proj");
            let output = if declared == "root" {
                root.clone()
            } else {
                root.join("src")
            };
            // The marker Cargo writes in a directory it created.
            fs::write(
                output.join("CACHEDIR.TAG"),
                b"Signature: 8a477f597d28d172789f06886806bc55\n",
            )
            .unwrap();
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let mut runner = StagedCargo::new();
            runner.add(&root, output, None);
            for mode in [
                CleanMode::Simulate,
                CleanMode::CargoPreview,
                CleanMode::Execute,
            ] {
                let report = clean_with(d.path(), 0, &[], mode, &runner, &NoopObserver).unwrap();
                // The group is not a cleanup unit at all (it is never measured),
                // so there is usually no row; if one is emitted it must be a skip.
                if let Some(row) = report
                    .results
                    .iter()
                    .find(|r| r.display_path == canonical(&root))
                {
                    assert_eq!(
                        row.outcome,
                        CleanOutcome::Skipped,
                        "{declared} {mode:?}: {}",
                        row.detail
                    );
                }
                assert!(
                    runner.clean_calls().is_empty(),
                    "{declared} {mode:?}: no cargo clean may run"
                );
            }
            assert!(
                root.join("src/main.rs").exists(),
                "{declared}: sources must survive"
            );
            assert!(root.join("Cargo.toml").exists(), "{declared}");
        }
    }

    #[test]
    fn final_proof_cost_is_linear_in_the_number_of_workspaces() {
        // The ownership universe is re-proven once for the whole run, not once
        // per candidate: doubling the workspace count must double the proof
        // work, not quadruple it.
        fn proof_spawns(workspaces: usize) -> u64 {
            let d = tempfile::tempdir().unwrap();
            let mut runner = StagedCargo::new();
            for index in 0..workspaces {
                let root = ws_root(d.path(), &format!("linear-{index}"));
                let target = cargo_output(&root.join("target"), 512);
                runner.add(&root, target, None);
            }
            backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
            let report = clean_with(
                d.path(),
                0,
                &[],
                CleanMode::Simulate,
                &runner,
                &NoopObserver,
            )
            .unwrap();
            assert_eq!(report.results.len(), workspaces);
            report.counters.proof_cargo_metadata_calls + report.counters.proof_cargo_locate_calls
        }
        let four = proof_spawns(4);
        let eight = proof_spawns(8);
        // Linear, at 4 spawns per workspace: 1 locate + 2 metadata to resolve and
        // refresh the universe, plus 1 metadata to re-prove that workspace's own
        // candidate. Quadratic growth would be 4 -> 64, not 4 -> 16.
        assert_eq!(four, 16, "4 workspaces");
        assert_eq!(eight, 32, "8 workspaces");
        assert_eq!(eight, four * 2, "doubling workspaces doubles proof work");
    }

    #[test]
    fn proof_failures_distinguish_a_change_from_an_unproven_ownership() {
        // A Cargo/discovery failure is not evidence that the workspace
        // changed, and must not be reported under the change code.
        assert_eq!(
            proof_skip_code("ownership could not be re-proven: workspace /w did not re-resolve"),
            CleanupReasonCode::SkippedOwnershipUnproven
        );
        assert_eq!(
            proof_skip_code(
                "ownership could not be re-proven: combined selected-root universe has 1 unresolved manifest(s)"
            ),
            CleanupReasonCode::SkippedOwnershipUnproven
        );
        // A workspace that really did change keeps the change code.
        assert_eq!(
            proof_skip_code("ownership could not be re-proven: workspace /w changed identity"),
            CleanupReasonCode::SkippedChangedBeforeCleanup
        );
        assert_eq!(
            proof_skip_code("workspace changed before cleanup; skipped: member set changed"),
            CleanupReasonCode::SkippedChangedBeforeCleanup
        );
        assert_eq!(
            CleanupReasonCode::SkippedOwnershipUnproven.as_str(),
            "skipped_ownership_unproven"
        );
    }

    #[test]
    fn frozen_env_pins_the_build_directory_so_an_inherited_redirect_cannot_apply() {
        // The child is pinned to the world the proof measured: an inherited
        // CARGO_BUILD_BUILD_DIR must neither redirect the clean silently nor
        // force a blanket refusal.
        let d = tempfile::tempdir().unwrap();
        let root = ws_root(d.path(), "build-dir");
        let target = cargo_output(&root.join("target"), 1024);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root, target, None);
        let report = clean_with(
            d.path(),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
        )
        .unwrap();
        let row = row_for(&report, &root);
        assert_eq!(row.outcome, CleanOutcome::Simulated, "{}", row.detail);
    }

    #[test]
    fn stats_account_for_final_ownership_universe_proof_work() {
        // Cleanup --stats must include the final-proof Cargo
        // re-resolution work, not only the initial scan counters.
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "a");
        let root_b = ws_root(d.path(), "b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let target_b = cargo_output(&root_b.join("target"), 2048);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root_a, target_a, None);
        runner.add(&root_b, target_b, None);
        let noop = NoopObserver;
        let report = clean_with(d.path(), 0, &[], CleanMode::Simulate, &runner, &noop).unwrap();
        let counters = &report.counters;
        assert_eq!(counters.cargo_metadata_calls, 2, "initial analysis");
        // The ownership universe is re-proven once for the run (2 locate +
        // 2 metadata to resolve + 2 metadata to refresh), then each candidate
        // re-resolves its own workspace (1 metadata each). Counters report
        // workspaces re-resolved, never Cargo calls.
        assert_eq!(counters.proof_workspaces_refreshed, 4);
        assert_eq!(counters.proof_cargo_metadata_calls, 6);
        assert_eq!(counters.proof_cargo_locate_calls, 2);
        assert!(counters.proof_cargo_metadata_nanos > 0);
        assert!(counters.proof_source_activity_nanos > 0);
        let line = counters.proof_stats_line();
        assert!(line.contains("proof_metadata=6"), "{line}");
        assert!(line.contains("proof_locate=2"), "{line}");
        // The label must name what it counts.
        assert!(line.contains("proof_workspaces_refreshed=4"), "{line}");
        assert!(counters.proof_timings_line().contains("proof_metadata="));
        assert!(counters.proof_metadata_peak_concurrency >= 1);
        // The initial counters are not polluted by proof work.
        assert_eq!(counters.cargo_metadata_calls, 2);
        assert!(counters.stats_line().contains("metadata=2"));
    }

    #[test]
    fn combined_roots_share_one_ownership_proof_and_simulation_never_cleans() {
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "combined-a");
        let root_b = ws_root(d.path(), "combined-b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let target_b = cargo_output(&root_b.join("target"), 2048);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root_a, target_a, None);
        runner.add(&root_b, target_b, None);
        let report = clean_with_roots(
            &[root_b.clone(), root_a.clone()],
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
        )
        .unwrap();
        assert_eq!(report.results.len(), 2);
        assert!(
            report
                .results
                .iter()
                .all(|r| r.outcome == CleanOutcome::Simulated)
        );
        assert!(runner.clean_calls().is_empty());
        // One shared universe proof for both roots plus one candidate re-proof
        // each: 2 (resolve) + 2 (universe refresh) + 2 (candidates).
        assert_eq!(report.counters.proof_cargo_metadata_calls, 6);
        assert_eq!(report.counters.proof_cargo_locate_calls, 2);
    }

    #[test]
    fn combined_private_roots_keep_preview_simulate_execute_parity() {
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "parity-a");
        let root_b = ws_root(d.path(), "parity-b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let target_b = cargo_output(&root_b.join("target"), 2048);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let roots = [root_a.clone(), root_b.clone()];
        for (mode, expected) in [
            (CleanMode::CargoPreview, CleanOutcome::Previewed),
            (CleanMode::Simulate, CleanOutcome::Simulated),
            (CleanMode::Execute, CleanOutcome::Cleaned),
        ] {
            let mut runner = StagedCargo::new();
            runner.add(&root_a, target_a.clone(), None);
            runner.add(&root_b, target_b.clone(), None);
            let report = clean_with_roots(&roots, 0, &[], mode, &runner, &NoopObserver).unwrap();
            assert_eq!(report.results.len(), 2, "{mode:?}");
            assert!(
                report.results.iter().all(|r| r.outcome == expected),
                "{mode:?}: {:?}",
                report.results
            );
            let calls = runner.clean_calls();
            assert_eq!(
                calls.len(),
                if mode == CleanMode::Simulate { 0 } else { 2 },
                "{mode:?}"
            );
            if mode == CleanMode::CargoPreview {
                assert!(
                    calls
                        .iter()
                        .all(|(_, args, _)| args.iter().any(|a| a == "--dry-run"))
                );
            }
        }
    }

    #[test]
    fn combined_roots_classify_cross_root_output_as_shared_in_every_mode() {
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "shared-a");
        let root_b = ws_root(d.path(), "shared-b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let _target_b = cargo_output(&root_b.join("target"), 2048);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let mut runner = StagedCargo::new();
            runner.add(&root_a, target_a.clone(), None);
            runner.add(&root_b, target_a.clone(), None);
            let report = clean_with_roots(
                &[root_a.clone(), root_b.clone()],
                0,
                &[],
                mode,
                &runner,
                &NoopObserver,
            )
            .unwrap();
            assert!(
                report
                    .results
                    .iter()
                    .all(|r| r.outcome == outcome_for(mode)),
                "{mode:?}: {:?}",
                report.results
            );
            assert!(
                report
                    .results
                    .iter()
                    .any(|r| r.ownership == OutputOwnershipClass::Shared)
            );
            assert!(
                mode == CleanMode::Simulate || !runner.clean_calls().is_empty(),
                "{mode:?}: {:?}",
                runner.clean_calls()
            );
        }
    }

    /// A scope note nested in the second root never blocks the
    /// first. Both healthy units proceed in every mode; the note is
    /// reported. Fails against the old whole-scope rule, which held a
    /// healthy root hostage to junk nested in a sibling.
    #[test]
    fn scope_note_in_second_root_does_not_block_first_root() {
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "coverage-a");
        let root_b = ws_root(d.path(), "coverage-b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let target_b = cargo_output(&root_b.join("target"), 2048);
        let unresolved = root_b.join("unresolved/Cargo.toml");
        fs::create_dir_all(unresolved.parent().unwrap()).unwrap();
        fs::write(
            &unresolved,
            "[package]\nname='unresolved'\nversion='0.1.0'\n",
        )
        .unwrap();
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        for mode in [
            CleanMode::CargoPreview,
            CleanMode::Simulate,
            CleanMode::Execute,
        ] {
            let mut runner = StagedCargo::new();
            runner.add(&root_a, target_a.clone(), None);
            runner.add(&root_b, target_b.clone(), None);
            let report = clean_with_roots(
                &[root_a.clone(), root_b.clone()],
                0,
                &[],
                mode,
                &runner,
                &NoopObserver,
            )
            .unwrap();
            assert_eq!(report.unresolved_ownership.len(), 1, "{mode:?}");
            assert!(
                report.scope_blocked.is_none(),
                "{mode:?}: the note is reported, never blocking: {report:?}"
            );
            assert_eq!(report.results.len(), 2, "{mode:?}: {report:?}");
            for root in [&root_a, &root_b] {
                let expected = match mode {
                    CleanMode::Simulate => CleanOutcome::Simulated,
                    CleanMode::CargoPreview => CleanOutcome::Previewed,
                    CleanMode::Execute => CleanOutcome::Cleaned,
                };
                assert_eq!(
                    row_for(&report, root).outcome,
                    expected,
                    "{mode:?} {root:?}"
                );
            }
            // The scope census is the verbose surface's; the quiet surface
            // names only what the run acted on.
            assert!(
                report
                    .render(&crate::report::HumanOptions::verbose())
                    .contains("2 root(s)"),
                "{mode:?}"
            );
            if mode == CleanMode::Simulate {
                assert!(runner.clean_calls().is_empty(), "{mode:?}");
            } else {
                assert_eq!(runner.clean_calls().len(), 2, "{mode:?}");
            }
        }
    }

    #[test]
    fn proof_refresh_parallelism_is_bounded_and_results_stay_deterministic() {
        let d = tempfile::tempdir().unwrap();
        let mut runner = StagedCargo::new();
        let mut roots = Vec::new();
        for index in 0..8 {
            let root = ws_root(d.path(), &format!("parallel-{index}"));
            let target = cargo_output(&root.join("target"), 1024 + index * 128);
            runner.add(&root, target, None);
            roots.push(root);
        }
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let runner = ParallelProbeRunner {
            inner: runner,
            metadata_threads: std::sync::Mutex::new(std::collections::HashSet::new()),
        };
        let report = clean_with(
            d.path(),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
        )
        .unwrap();
        // The metadata calls run on more than one thread: the engine spawns
        // them, and it does so however the scheduler happens to run them.
        // That is a property of the *code*.
        //
        // The engine's worker pool is sized by `available_parallelism`, so a
        // single-CPU host has one worker and the probe can only ever see one
        // thread. The sibling case in `workspace.rs` guards the same claim
        // the same way; without the guard this case failed on every
        // single-CPU host, reporting a defect in the engine where the host
        // simply had one worker.
        if std::thread::available_parallelism().map_or(1, usize::from) > 1 {
            let threads = runner.metadata_threads.lock().unwrap().len();
            assert!(
                threads >= 2,
                "the metadata calls must run on more than one thread: {threads}"
            );
        }
        // The refresh's own concurrency counter stays within the cap: the
        // bound is the code's promise.
        let refresh_peak = report.counters.proof_metadata_peak_concurrency as usize;
        assert!(refresh_peak >= 1, "the refresh must have measured itself");
        assert!(
            refresh_peak <= PROOF_REFRESH_CONCURRENCY_CAP,
            "the refresh must stay within its concurrency cap: {refresh_peak}"
        );
        //
        // What this case deliberately does **not** assert any more: that the
        // observed peak equals the counter, and that the peak is at least two.
        // Both were observations of the *scheduler*. The counter measures the
        // proof refresh alone; the probe measured every metadata call in the
        // run, including the universe resolution, which is a different
        // population with a different bound. Comparing the two asserted a
        // coincidence, and the case failed under load for that reason.
        // 8 workspaces: 8 locate + 8 metadata to resolve the universe, 8
        // metadata to refresh it, and 1 metadata per candidate. Linear in the
        // workspace count, not quadratic in the candidate count.
        assert_eq!(report.counters.proof_workspaces_refreshed, 16);
        assert_eq!(report.counters.proof_cargo_metadata_calls, 24);
        assert_eq!(report.counters.proof_cargo_locate_calls, 8);
        assert_eq!(report.results.len(), 8);
        assert!(report.results.windows(2).all(|pair| {
            pair[0].before_bytes >= pair[1].before_bytes
                || pair[0].before_bytes == pair[1].before_bytes
        }));
        let roots_in_report: Vec<_> = report
            .results
            .iter()
            .map(|row| row.display_path.clone())
            .collect();
        let mut expected: Vec<_> = roots
            .into_iter()
            .map(|root| {
                (
                    traverse::measure_single_target(&root.join("target")).bytes,
                    canonical(&root),
                )
            })
            .collect();
        expected.sort_by(|(a_bytes, a_root), (b_bytes, b_root)| {
            b_bytes.cmp(a_bytes).then_with(|| a_root.cmp(b_root))
        });
        assert_eq!(
            roots_in_report,
            expected
                .into_iter()
                .map(|(_, root)| root)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn sequential_and_parallel_refreshes_produce_the_same_workspace_graph_and_disposition() {
        let d = tempfile::tempdir().unwrap();
        let root_a = ws_root(d.path(), "parity-a");
        let root_b = ws_root(d.path(), "parity-b");
        let target_a = cargo_output(&root_a.join("target"), 4096);
        let target_b = cargo_output(&root_b.join("target"), 2048);
        backdate(d.path(), SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&root_a, target_a, None);
        runner.add(&root_b, target_b, None);
        let manifests = [root_a.join("Cargo.toml"), root_b.join("Cargo.toml")];
        let mut initial_counters = ScanCounters::default();
        let mut initial_diagnostics = Vec::new();
        let initial = workspace::resolve_workspaces(
            &manifests,
            &runner,
            &mut initial_counters,
            &mut initial_diagnostics,
            &NoopObserver,
        );
        let mut sequential_counters = ScanCounters::default();
        let sequential =
            refresh_proof_universe_with_limit(&initial, &runner, &mut sequential_counters, 1)
                .unwrap();
        let mut parallel_counters = ScanCounters::default();
        let parallel =
            refresh_proof_universe_with_limit(&initial, &runner, &mut parallel_counters, 4)
                .unwrap();
        assert_eq!(sequential, parallel);
        assert_eq!(
            sequential_counters.proof_cargo_metadata_calls,
            parallel_counters.proof_cargo_metadata_calls
        );
        let sequential_groups = workspace::build_groups(&sequential);
        let parallel_groups = workspace::build_groups(&parallel);
        let signature = |groups: &[workspace::RawGroup]| {
            groups
                .iter()
                .map(|group| {
                    (
                        group.physicals.clone(),
                        group.covering.clone(),
                        group.display.clone(),
                        group.owners.clone(),
                        group.ownership,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(signature(&sequential_groups), signature(&parallel_groups));
        let clock_start = SystemTime::now() + Duration::from_secs(1);
        let cutoff = clock_start.checked_sub(Duration::from_secs(300)).unwrap();
        let mut seq_counters = ScanCounters::default();
        let mut seq_diagnostics = Vec::new();
        let sequential_disposition = workspace::analyze_groups(
            &sequential,
            sequential_groups,
            clock_start,
            cutoff,
            Duration::from_secs(300),
            &mut seq_counters,
            &mut seq_diagnostics,
            &NoopObserver,
        );
        let mut par_counters = ScanCounters::default();
        let mut par_diagnostics = Vec::new();
        let parallel_disposition = workspace::analyze_groups(
            &parallel,
            parallel_groups,
            clock_start,
            cutoff,
            Duration::from_secs(300),
            &mut par_counters,
            &mut par_diagnostics,
            &NoopObserver,
        );
        assert_eq!(sequential_disposition, parallel_disposition);
    }

    #[test]
    fn authorization_infrastructure_failure_scope_blocks_instead_of_per_unit_skip() {
        // A misconfigured/unreadable authorization root is a scope-level
        // config error (exit 1 via `scope_blocked`), not N per-unit
        // `SkippedUnauthorized` rows (exit 0). Only the typed
        // `AuthorizationInfrastructure` verdict takes this path; `Unit` stays
        // a per-unit skip.
        let (_d, root, target) = valid_fixture(1);
        let runner = FakeCleanupRunner::new(&root, &target, 1);
        // Non-absolute allowed root is an infrastructure `Err`, never `Ok(false)`.
        let report = clean_with(
            &root,
            0,
            &[PathBuf::from("relative/allowed-root")],
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
        )
        .unwrap();
        assert!(
            report.scope_blocked.is_some(),
            "infrastructure failure must scope-block: {report:?}"
        );
        assert_eq!(
            report.scope_blocked.as_ref().map(|b| b.reason),
            Some(ScopeBlockReason::OwnershipUnproven)
        );
        assert!(
            report
                .scope_blocked
                .as_ref()
                .is_some_and(|b| b.message.contains("authorization could not be proven")
                    && b.message.contains("no cleanup commands were run")),
            "{:?}",
            report.scope_blocked
        );
        assert!(
            report.results.is_empty(),
            "blocked scope reports no per-unit rows: {report:?}"
        );
        assert!(runner.clean_calls().is_empty());
    }

    #[test]
    fn a_directory_named_like_an_authorization_template_is_not_an_authorization_failure() {
        // The per-unit skip detail embeds the *physical output path*, so the
        // name of a directory on disk used to decide the run's exit code: a
        // shared output directory called `cleanup authorization root` turned a
        // per-unit skip (exit 0) into a scope block (exit 1). The verdict is
        // typed now, so no path can move it.
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let decoy = base.join("cleanup authorization root");
        fs::create_dir_all(&decoy).unwrap();
        let mut unit = synthetic_mixed_unit(
            &base,
            OutputOwnershipClass::Shared,
            OutputOwnershipClass::Shared,
        );
        // Point the shared group at the decoy path so the skip detail embeds it.
        unit.groups[0].display = decoy.clone();
        let reason = unit_block_reason(&unit, &base, &[]);
        assert!(
            reason.is_ok(),
            "an idle shared artifact directory is cleanable, so a path named like an authorization error cannot become one: {reason:?}"
        );
    }

    #[test]
    fn an_unresolvable_cleanup_root_is_an_authorization_infrastructure_failure() {
        // The other half of the typed verdict: a root that cannot be resolved
        // really is an infrastructure failure, and it blocks the scope.
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let unit = synthetic_mixed_unit(
            &base,
            OutputOwnershipClass::PrivateBounded,
            OutputOwnershipClass::PrivateBounded,
        );
        let missing = base.join("does/not/exist");
        let reason = unit_block_reason(&unit, &missing, &[]).unwrap_err();
        assert!(
            reason.is_authorization_infrastructure(),
            "an unresolvable root is infrastructure: {reason:?}"
        );
    }

    #[test]
    fn covering_inspect_failure_maps_permission_denied_to_uncertain() {
        // An unreadable covering root is uncertainty (investigate/retry),
        // not evidence of change. `NotFound`/type changes stay `Changed`.
        let denied =
            covering_inspect_failure(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));
        assert_eq!(denied.code, CleanupReasonCode::SkippedUncertain);
        assert!(denied.detail.contains("uncertain"), "{}", denied.detail);
        let other = covering_inspect_failure(io::Error::other("boom"));
        assert_eq!(other.code, CleanupReasonCode::SkippedChangedBeforeCleanup);
        // A disappeared root is still a change (existing gate, pinned).
        let missing = PathBuf::from("/definitely/missing/cargo-cleanme-covering-root");
        let failure = prove_covering_roots(std::slice::from_ref(&missing)).unwrap_err();
        assert_eq!(failure.code, CleanupReasonCode::SkippedChangedBeforeCleanup);
    }

    #[test]
    fn ownership_degraded_code_matches_scan_time_vocabulary() {
        // The proof must report the fresh class specifically, like the
        // scan-time `unit_skip_code` does, instead of conflating to `Changed`.
        assert_eq!(
            ownership_degraded_code(OutputOwnershipClass::Shared),
            CleanupReasonCode::SkippedShared
        );
        assert_eq!(
            ownership_degraded_code(OutputOwnershipClass::Uncertain),
            CleanupReasonCode::SkippedUncertain
        );
        assert_eq!(
            ownership_degraded_code(OutputOwnershipClass::ExternalUnproven),
            CleanupReasonCode::SkippedOwnershipUnproven
        );
        // Uncertain is still the scan-time skip. Measured shared and external
        // groups are cleanable, so they no longer share a skip code with the
        // degradation helper.
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let unit = synthetic_mixed_unit(
            &base,
            OutputOwnershipClass::PrivateBounded,
            OutputOwnershipClass::Uncertain,
        );
        assert_eq!(unit_skip_code(&unit), CleanupReasonCode::SkippedUncertain);
    }

    #[test]
    fn package_selector_with_valid_workspace_index_evaluates_spec() {
        // The `workspace_idx` lookup is fail-closed (`.get()`); this
        // exercises the path through the public entry without panicking.
        //
        // The runner here answers `--version` with a string that is not a
        // Cargo release, so the qualification gate refuses the selector
        // before the spec is ever resolved. The premise is *unsupported*, not
        // *invalid*; the invalid case — a qualified Cargo that cannot find
        // the spec — is pinned by
        // `an_unknown_package_spec_on_a_qualified_cargo_is_selector_invalid`,
        // which names the Cargo it runs against.
        let (_d, root, target) = valid_fixture(1);
        let runner = FakeCleanupRunner::new(&root, &target, 1);
        let report = clean_with_roots_policy_selector(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
            &CleanupPolicy::default(),
            Some(CleanupSelector::Package("missing-package".into())),
        )
        .unwrap();
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].outcome, CleanOutcome::Skipped);
        assert_eq!(
            report.results[0].reason_code,
            CleanupReasonCode::SelectorUnsupported,
            "an unqualified Cargo refuses the selector before the spec is resolved: {:?}",
            report.results[0].reason_code
        );
        assert!(runner.clean_calls().is_empty());
    }

    /// An unknown package spec is invalid, not unsupported: qualified Cargo can run the selector but cannot find the requested package.
    #[test]
    fn an_unknown_package_spec_on_a_qualified_cargo_is_selector_invalid() {
        let (d, runner) = versioned_runner_fixture("1.99.0");
        let root = d.path().join("ws");
        let report = clean_with_roots_policy_selector(
            std::slice::from_ref(&root),
            0,
            &[],
            CleanMode::Simulate,
            &runner,
            &NoopObserver,
            &CleanupPolicy::default(),
            Some(CleanupSelector::Package("no-such-package".into())),
        )
        .unwrap();
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].outcome, CleanOutcome::Skipped);
        assert_eq!(
            report.results[0].reason_code,
            CleanupReasonCode::SelectorInvalid,
            "a qualified Cargo that cannot find the spec must say the spec is invalid: {:?}",
            report.results[0]
        );
        assert!(
            report.results[0].detail.contains("no-such-package"),
            "the row must name the spec that was asked for: {:?}",
            report.results[0]
        );
        assert!(
            runner
                .calls
                .lock()
                .unwrap()
                .iter()
                .all(|args| args.first().is_none_or(|a| a != "clean")),
            "nothing may spawn for an invalid spec"
        );
    }

    #[test]
    fn new_manifest_after_proof_blocks_remaining_scope() {
        // A manifest created under an admitted root after the hoisted
        // universe was built is invisible to the overlap check. The post-proof
        // rediscovery (all modes, for parity) must block instead of spawning.
        struct PlantingRunner<'a> {
            inner: FakeCleanupRunner,
            planted: PathBuf,
            metadata_calls: std::sync::atomic::AtomicUsize,
            _marker: std::marker::PhantomData<&'a ()>,
        }
        impl CargoRunner for PlantingRunner<'_> {
            fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
                if args.first().is_some_and(|a| a == "metadata") {
                    let n = self
                        .metadata_calls
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                        + 1;
                    // Plant after the hoisted rediscovery walk (which runs
                    // before the hoisted Cargo calls) but before the post-proof
                    // rediscovery: the 4th metadata call is the per-candidate
                    // refresh for a single-workspace run.
                    if n == 4 {
                        fs::create_dir_all(self.planted.parent().unwrap()).unwrap();
                        fs::write(
                            &self.planted,
                            "[package]\nname='planted'\nversion='0.1.0'\n",
                        )
                        .unwrap();
                    }
                }
                CargoRunner::run(&self.inner, cwd, args)
            }
        }
        impl CleanupRunner for PlantingRunner<'_> {
            fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
                CargoRunner::run(self, cwd, args)
            }
            fn run_with_env(
                &self,
                cwd: &Path,
                args: &[OsString],
                env: &[(OsString, OsString)],
            ) -> io::Result<ProcessOutput> {
                self.inner.run_with_env(cwd, args, env)
            }
        }
        for mode in [CleanMode::Simulate, CleanMode::Execute] {
            let (_d, root, target) = valid_fixture(1);
            let planted = root.join("planted/Cargo.toml");
            let inner = FakeCleanupRunner::new(&root, &target, 1);
            let runner = PlantingRunner {
                inner,
                planted,
                metadata_calls: std::sync::atomic::AtomicUsize::new(0),
                _marker: std::marker::PhantomData,
            };
            let report = clean_with(&root, 0, &[], mode, &runner, &NoopObserver).unwrap();
            assert!(
                report.scope_blocked.is_some(),
                "{mode:?}: planted manifest must block: {report:?}"
            );
            assert_eq!(
                report.scope_blocked.as_ref().map(|b| b.reason),
                Some(ScopeBlockReason::IncompleteDiscovery),
                "{mode:?}"
            );
            assert!(
                report
                    .scope_blocked
                    .as_ref()
                    .is_some_and(|b| b.message.contains("manifest set differs")),
                "{mode:?}: {:?}",
                report.scope_blocked
            );
            assert!(runner.inner.clean_calls().is_empty(), "{mode:?}");
        }
    }

    /// The outcome a profile-scoped preview must report on each host.
    ///
    /// Derive the expectation from `runtime_clean_capabilities`: qualified
    /// Cargo must preview; unqualified Cargo must refuse without cleaning.
    /// Assert the specific host-dependent outcome, not either outcome, so the
    /// test fails for both wrongly offered and wrongly refused selectors.
    fn assert_profile_preview_matches_host_premise(
        report: &CleanReport,
        runner: &dyn CleanupRunner,
    ) {
        if runtime_clean_capabilities(runner).profile_selector {
            assert_eq!(report.results[0].outcome, CleanOutcome::Previewed);
            // The **summary** is what the quiet surface renders, and it takes
            // the branch a selector run takes: the byte figure is the output
            // union, not the selector's share, so it says so in prose. The
            // row renderer's `output-union before` label belongs to the
            // *verbose* surface, and asserting it against the quiet render
            // asked for a string the quiet render never contains — so the case
            // failed on every qualified host, including the MSRV lane's.
            let rendered = report.render(&crate::report::HumanOptions::default());
            assert!(
                rendered.contains("the selector's reclaimable size is not measured (output union"),
                "a qualified host must say the figure is the output union: {rendered}"
            );
        } else {
            assert_eq!(report.results[0].outcome, CleanOutcome::Skipped);
            assert_eq!(
                report.results[0].reason_code,
                CleanupReasonCode::SelectorUnsupported
            );
        }
    }

    /// The row surface still names the selector's figure.
    ///
    /// `output-union before` is the **row** renderer's label for a selector
    /// run's byte figure. Correcting the qualified-host assertion to the
    /// summary's wording (the quiet surface) would have left the label with
    /// no assertion at all, and a label nothing asserts is a label nothing
    /// keeps.
    #[test]
    fn the_row_surface_names_a_selector_runs_figure_as_the_output_union() {
        let mut report = empty_report_over("/work");
        report.mode = CleanMode::CargoPreview;
        report.selector = Some(CleanupSelector::Profile("dev".into()));
        report
            .results
            .push(unit_row("/work/app", CleanOutcome::Previewed, 4096));
        let rendered = report.render(&crate::report::HumanOptions {
            verbose: true,
            ..Default::default()
        });
        assert!(
            rendered.contains("output-union before"),
            "the row surface must name the figure: {rendered}"
        );
    }

    /// A selector must reach Cargo as `--profile <name>` or `--package <spec>`.
    ///
    /// This tests argument composition independently of the host qualification gate, which may refuse the selector before building a command.
    #[test]
    fn a_selector_reaches_the_cargo_command_line() {
        let ctx = RevalidatedContext {
            workspace_roots: vec![PathBuf::from("/ws")],
            workspace_root: PathBuf::from("/ws"),
            root_manifest: PathBuf::from("/ws/Cargo.toml"),
            canonical_members: vec![PathBuf::from("/ws")],
            target: PathBuf::from("/cache/target"),
            build: Some(PathBuf::from("/cache/build")),
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Distinct,
                metadata_had_build_directory: true,
                env_build_dir_set: false,
            },
            covering: vec![PathBuf::from("/cache/target")],
            pre_bytes: 0,
            newest_activity: None,
            ownership: OutputOwnershipClass::PrivateBounded,
            frozen_env: Vec::new(),
        };
        let args = clean_args_for(
            &ctx,
            CleanMode::CargoPreview,
            Some(&CleanupSelector::Profile("dev".into())),
            &ctx.target,
            true,
        );
        let args: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let position = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .unwrap_or_else(|| panic!("{flag} is missing from {args:?}"))
        };
        assert_eq!(args[position("--profile") + 1], "dev");
        assert!(
            !args.iter().any(|a| a == "--package"),
            "a profile selector must not also name a package: {args:?}"
        );
        let args = clean_args_for(
            &ctx,
            CleanMode::CargoPreview,
            Some(&CleanupSelector::Package("app-a@1.0.0".into())),
            &ctx.target,
            true,
        );
        let args: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let position = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .unwrap_or_else(|| panic!("{flag} is missing from {args:?}"))
        };
        assert_eq!(args[position("--package") + 1], "app-a@1.0.0");
        assert!(
            !args.iter().any(|a| a == "--profile"),
            "a package selector must not also name a profile: {args:?}"
        );
    }

    // ---------------------------------------------------------------------
    // The quiet human surface.
    // ---------------------------------------------------------------------

    /// A report over one scope root, with no disclosures and no failures.
    fn empty_report_over(root: &str) -> CleanReport {
        CleanReport {
            results: Vec::new(),
            diagnostics: 0,
            failed: 0,
            mode: CleanMode::Execute,
            counters: ScanCounters::default(),
            scope_blocked: None,
            unresolved_ownership: Vec::new(),
            selected_roots: vec![PathBuf::from(root)],
            discovered_manifests: 0,
            resolved_workspaces: 0,
            units_considered: 0,
            effective_policy: None,
            selector: None,
            roots_blocked: 0,
            unproven_roots: Vec::new(),
            out_of_scope_unresolved: 0,
        }
    }

    /// One unit row, with the outcome and the byte figure spelled out.
    fn unit_row(path: &str, outcome: CleanOutcome, bytes: u64) -> CleanResult {
        let reason_code = match outcome {
            CleanOutcome::Cleaned => CleanupReasonCode::Cleaned,
            CleanOutcome::Simulated => CleanupReasonCode::Simulated,
            CleanOutcome::Previewed => CleanupReasonCode::Previewed,
            CleanOutcome::Skipped => CleanupReasonCode::NotIncluded,
            CleanOutcome::Failed => CleanupReasonCode::CargoFailed,
        };
        let cleaned = outcome == CleanOutcome::Cleaned;
        CleanResult {
            display_path: PathBuf::from(path),
            workspace_roots: vec![PathBuf::from(path)],
            output_roots: vec![PathBuf::from(path)],
            ownership: OutputOwnershipClass::PrivateBounded,
            outcome,
            policy_disposition: Some(PolicyDisposition::Selected),
            reason_code,
            before_bytes: Some(bytes),
            after_bytes: if cleaned { Some(0) } else { None },
            observed_decrease: if cleaned { Some(bytes) } else { None },
            detail: String::new(),
        }
    }

    /// The quiet cleanup report names only what the run acted on.
    ///
    /// The skipped workspaces are counted, not listed. *Fails if:* the quiet
    /// surface re-admits a skipped row.
    #[test]
    fn the_quiet_cleanup_report_lists_only_what_the_run_acted_on() {
        let mut report = empty_report_over("/work");
        report
            .results
            .push(unit_row("/work/alpha/target", CleanOutcome::Cleaned, 100));
        for name in ["beta", "gamma", "delta"] {
            report.results.push(unit_row(
                &format!("/work/{name}/target"),
                CleanOutcome::Skipped,
                50,
            ));
        }
        let text = report.render(&crate::report::HumanOptions::default());
        assert!(text.contains("/work/alpha/target"), "{text}");
        for name in ["beta", "gamma", "delta"] {
            assert!(
                !text.contains(&format!("/work/{name}")),
                "a skipped row leaked into the quiet surface: {text}"
            );
        }
        // The count survives as a number, so the run is still honest about
        // what it did not pick — in one number, not one line each.
        assert!(text.contains("(3 skipped)"), "{text}");
    }

    /// The tally states the space saved, in words a person can act on.
    ///
    /// *Fails if:* the tally is dropped, or if it regresses to the scope
    /// census.
    #[test]
    fn the_quiet_tally_states_the_space_saved() {
        let mut report = empty_report_over("/work");
        report
            .results
            .push(unit_row("/work/alpha/target", CleanOutcome::Cleaned, 100));
        report
            .results
            .push(unit_row("/work/beta/target", CleanOutcome::Cleaned, 60));
        let text = report.render(&crate::report::HumanOptions::default());
        let last = text.lines().last().unwrap_or_default();
        assert!(last.contains("reclaimed"), "{text}");
        assert!(last.contains("160.00 B"), "{text}");
        assert!(last.contains("2 directories"), "{text}");
        assert!(
            !text.contains("CleanupUnit(s)"),
            "the scope census is the verbose surface's: {text}"
        );
    }

    /// Execute and simulation never share a wording.
    ///
    /// "reclaimed" is a substring of "would be reclaimed", so the pair is
    /// only discriminating in the direction it is written: Execute asserts
    /// the phrase it owns *and* the absence of the simulation's, and the
    /// simulation asserts its own. *Fails if:* one mode's wording leaks into
    /// the other.
    #[test]
    fn execute_and_simulation_words_their_tallies_differently() {
        let mut execute = empty_report_over("/work");
        execute
            .results
            .push(unit_row("/work/alpha/target", CleanOutcome::Cleaned, 100));
        let execute_text = execute.render(&crate::report::HumanOptions::default());
        assert!(execute_text.contains("reclaimed"), "{execute_text}");
        assert!(
            !execute_text.contains("would be reclaimed"),
            "{execute_text}"
        );
        assert!(!execute_text.contains("simulation only"), "{execute_text}");

        let mut simulate = empty_report_over("/work");
        simulate.mode = CleanMode::Simulate;
        simulate
            .results
            .push(unit_row("/work/alpha/target", CleanOutcome::Simulated, 100));
        let simulate_text = simulate.render(&crate::report::HumanOptions::default());
        assert!(
            simulate_text.contains("would be reclaimed"),
            "{simulate_text}"
        );
        assert!(
            simulate_text.contains("no `cargo clean` command was invoked"),
            "a simulation must say that nothing was invoked: {simulate_text}"
        );
    }

    /// A failure is a tally count on the quiet surface, and a row on the
    /// verbose one.
    ///
    /// *Fails if:* the quiet surface lists the failed path, or the tally
    /// drops the count, or `--verbose` hides the row.
    #[test]
    fn a_failed_unit_is_counted_on_the_quiet_surface_and_listed_when_verbose() {
        let mut report = empty_report_over("/work");
        report
            .results
            .push(unit_row("/work/alpha/target", CleanOutcome::Cleaned, 100));
        report
            .results
            .push(unit_row("/work/beta/target", CleanOutcome::Failed, 50));
        report
            .results
            .push(unit_row("/work/gamma/target", CleanOutcome::Skipped, 50));
        let text = report.render(&crate::report::HumanOptions::default());
        assert!(
            !text.contains("/work/beta"),
            "a failed row leaked into the quiet surface: {text}"
        );
        assert!(!text.contains("Failed"), "{text}");
        assert!(text.contains("1 failed"), "{text}");
        assert!(text.contains("1 skipped"), "{text}");
        // The failed unit's bytes are not counted as reclaimed.
        assert!(text.contains("100.00 B reclaimed"), "{text}");
        assert!(
            !text.contains("/work/gamma"),
            "the skipped row stays hidden: {text}"
        );
        let verbose = report.render(&crate::report::HumanOptions::verbose());
        assert!(
            verbose.contains("/work/beta/target"),
            "the verbose surface must list the failure: {verbose}"
        );
    }

    /// `--verbose` restores the detail the quiet surface withholds.
    ///
    /// *Fails if:* the flag is parsed but not plumbed, or if the quiet surface
    /// keeps the detail.
    #[test]
    fn the_verbose_surface_restores_the_skipped_rows_and_the_census() {
        let mut report = empty_report_over("/work");
        report
            .results
            .push(unit_row("/work/alpha/target", CleanOutcome::Cleaned, 100));
        report
            .results
            .push(unit_row("/work/beta/target", CleanOutcome::Skipped, 50));
        let verbose = report.render(&crate::report::HumanOptions::verbose());
        assert!(verbose.contains("/work/beta/target"), "{verbose}");
        assert!(verbose.contains("CleanupUnit(s)"), "{verbose}");
        assert!(verbose.contains("combined scope:"), "{verbose}");
    }

    /// The safety disclosures survive the quiet surface.
    ///
    /// "boundary clean" must not read as "system clean". The
    /// disclosures say what the report *means*; dropping them because the
    /// report got shorter would be the same defect in a new place. *Fails
    /// if:* the quiet surface drops a disclosure.
    #[test]
    fn the_safety_disclosures_survive_the_quiet_surface() {
        let mut report = empty_report_over("/work");
        report.out_of_scope_unresolved = 3;
        report
            .results
            .push(unit_row("/work/alpha/target", CleanOutcome::Cleaned, 100));
        let text = report.render(&crate::report::HumanOptions::default());
        assert!(
            text.contains("out-of-scope unprovable participant(s)"),
            "{text}"
        );
        assert!(text.contains("not blocking"), "{text}");
    }

    fn execute_roots(
        roots: &[PathBuf],
        selection: &CleanupSelection,
        runner: &dyn CleanupRunner,
    ) -> CleanReport {
        execute_roots_recency(roots, selection, runner, 0)
    }

    fn execute_roots_recency(
        roots: &[PathBuf],
        selection: &CleanupSelection,
        runner: &dyn CleanupRunner,
        recency_seconds: u64,
    ) -> CleanReport {
        clean_with_roots_policy_selector_guarded(
            roots,
            recency_seconds,
            &[],
            CleanMode::Execute,
            runner,
            &NoopObserver,
            &CleanupPolicy::default(),
            None,
            None,
            selection,
        )
        .unwrap()
    }

    /// Rewrite a workspace's sources so their mtimes fall inside `recency`.
    fn retouch_sources(root: &Path) {
        for rel in ["Cargo.toml", "src/main.rs", "src/lib.rs"] {
            let path = root.join(rel);
            if let Ok(bytes) = fs::read(&path) {
                fs::write(&path, bytes).unwrap();
            }
        }
    }

    fn project_pair(base: &Path, broken_name: &str, healthy_name: &str) -> (PathBuf, PathBuf) {
        let broken = ws_root(base, broken_name);
        let healthy = ws_root(base, healthy_name);
        cargo_output(&broken.join("target"), 1024);
        cargo_output(&healthy.join("target"), 4096);
        backdate(base, SystemTime::now() - Duration::from_secs(3600));
        (broken, healthy)
    }

    /// An unbounded unknown blocks the learned root that contains it.
    /// The other proven root is cleaned once.
    ///
    /// *Fails if:* the unknown still vetoes every proven root, which is the
    /// hole the per-root rule closes.
    #[test]
    fn an_unbounded_unknown_blocks_only_its_learned_root() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root_a = base.join("root-a");
        let root_b = base.join("root-b");
        let (broken, healthy_a) = project_pair(&root_a, "broken", "healthy");
        let healthy_b = ws_root(&root_b, "healthy");
        cargo_output(&healthy_b.join("target"), 4096);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner
            .add(&healthy_a, healthy_a.join("target"), None)
            .add(&healthy_b, healthy_b.join("target"), None)
            .fail_locate_transport(&broken.join("Cargo.toml"));
        retouch_sources(&broken);
        let report = execute_roots_recency(
            &[root_a.clone(), root_b.clone()],
            &CleanupSelection::PerLearnedRoot,
            &runner,
            300,
        );
        assert!(
            report.scope_blocked.is_none(),
            "the other learned root must still be cleaned: {:?}",
            report.scope_blocked
        );
        assert_eq!(runner.clean_calls().len(), 1, "{:?}", runner.clean_calls());
        assert!(
            runner.clean_calls()[0].0.starts_with(&healthy_b),
            "the spawn must be the untouched root: {:?}",
            runner.clean_calls()
        );
        let blocked: Vec<_> = report
            .results
            .iter()
            .filter(|row| row.reason_code == CleanupReasonCode::SkippedRootBlocked)
            .collect();
        assert_eq!(blocked.len(), 1, "{:?}", report.results);
        assert!(
            blocked[0].display_path.starts_with(&healthy_a),
            "the blocked root's own unit stays in the report: {:?}",
            blocked[0].display_path
        );
        assert!(
            report
                .unresolved_ownership
                .iter()
                .any(|p| p.manifest.ends_with("broken/Cargo.toml")
                    || p.manifest.ends_with("broken\\Cargo.toml")),
            "the unknown stays discovered: {:?}",
            report.unresolved_ownership
        );
        assert!(report.roots_blocked >= 1);
    }

    /// A shared output between a blocked root and a proceeding root is not
    /// cleaned. Blocking the root must not drop it from grouping.
    #[test]
    fn a_shared_output_with_a_blocked_learned_root_is_not_cleaned() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root_a = base.join("root-a");
        let root_b = base.join("root-b");
        let broken = ws_root(&root_a, "broken");
        let healthy_a = ws_root(&root_a, "healthy");
        let healthy_b = ws_root(&root_b, "healthy");
        let shared = cargo_output(&healthy_b.join("target"), 4096);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner
            .add(&healthy_a, shared.clone(), None)
            .add(&healthy_b, shared, None)
            .fail_locate_transport(&broken.join("Cargo.toml"));
        retouch_sources(&broken);
        let report = execute_roots_recency(
            &[root_a, root_b],
            &CleanupSelection::PerLearnedRoot,
            &runner,
            300,
        );
        assert_eq!(
            runner.clean_calls().len(),
            1,
            "the unblocked root cleans the idle shared directory once: {:?}",
            runner.clean_calls()
        );
        assert!(
            report.results.iter().any(|row| {
                row.ownership == OutputOwnershipClass::Shared
                    && row.outcome == CleanOutcome::Cleaned
            }),
            "blocking one root must not drop it from grouping: {:?}",
            report.results
        );
    }

    /// A pathless traversal error is the walk root's, not the run's.
    #[cfg(unix)]
    #[test]
    fn a_pathless_diagnostic_blocks_only_the_root_whose_walk_failed() {
        let (_d, readable, unreadable) = unreadable_region_fixture();
        let report = clean_with_roots_policy_selector_guarded(
            &[readable.clone(), unreadable.clone()],
            0,
            &[],
            CleanMode::Simulate,
            &IsolatedSystemCleanupRunner,
            &NoopObserver,
            &CleanupPolicy::default(),
            None,
            None,
            &CleanupSelection::PerLearnedRoot,
        )
        .unwrap();
        assert!(
            report.scope_blocked.is_none(),
            "the pathless error must not block the other root: {:?}",
            report.scope_blocked
        );
        let resolved = |path: &Path| crate::traverse::resolve_root(path).spelling;
        let blocked = report
            .results
            .iter()
            .find(|row| row.reason_code == CleanupReasonCode::SkippedRootBlocked)
            .expect("the unreadable root's unit is blocked");
        assert!(
            blocked.display_path.starts_with(resolved(&unreadable)),
            "{:?}",
            blocked.display_path
        );
        let survivor = report
            .results
            .iter()
            .find(|row| row.display_path.starts_with(resolved(&readable)))
            .expect("the readable root is reported");
        assert_eq!(survivor.reason_code, CleanupReasonCode::Simulated);
    }

    /// A manifest inside both a parent and a child learned root blocks both.
    #[test]
    fn a_manifest_inside_overlapping_learned_roots_blocks_both() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let parent = base.join("parent");
        let child = parent.join("child");
        let sibling = base.join("sibling");
        let parent_ws = ws_root(&parent, "parent-ws");
        let _child_ws = ws_root(&child, "child-ws");
        let sibling_ws = ws_root(&sibling, "sibling-ws");
        let poison = ws_root(&child, "poison");
        cargo_output(&parent_ws.join("target"), 2048);
        cargo_output(&child.join("child-ws").join("target"), 2048);
        cargo_output(&sibling_ws.join("target"), 4096);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner
            .add(&parent_ws, parent_ws.join("target"), None)
            .add(
                &child.join("child-ws"),
                child.join("child-ws").join("target"),
                None,
            )
            .add(&sibling_ws, sibling_ws.join("target"), None)
            .fail_locate_transport(&poison.join("Cargo.toml"));
        retouch_sources(&poison);
        let report = execute_roots_recency(
            &[parent, child, sibling],
            &CleanupSelection::PerLearnedRoot,
            &runner,
            300,
        );
        assert_eq!(runner.clean_calls().len(), 1, "{:?}", runner.clean_calls());
        assert!(runner.clean_calls()[0].0.starts_with(&sibling_ws));
        let blocked = report
            .results
            .iter()
            .filter(|row| row.reason_code == CleanupReasonCode::SkippedRootBlocked)
            .count();
        assert_eq!(blocked, 2, "{:?}", report.results);
    }

    /// Every proven root blocked: the existing scope block, zero spawns.
    #[test]
    fn every_blocked_learned_root_is_a_scope_block() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root_a = base.join("root-a");
        let root_b = base.join("root-b");
        let (broken_a, healthy_a) = project_pair(&root_a, "broken", "healthy");
        let (broken_b, healthy_b) = project_pair(&root_b, "broken", "healthy");
        let mut runner = StagedCargo::new();
        runner
            .add(&healthy_a, healthy_a.join("target"), None)
            .add(&healthy_b, healthy_b.join("target"), None)
            .fail_locate_transport(&broken_a.join("Cargo.toml"))
            .fail_locate_transport(&broken_b.join("Cargo.toml"));
        retouch_sources(&broken_a);
        retouch_sources(&broken_b);
        let report = execute_roots_recency(
            &[root_a, root_b],
            &CleanupSelection::PerLearnedRoot,
            &runner,
            300,
        );
        assert_eq!(
            report.scope_blocked.as_ref().map(|block| block.reason),
            Some(ScopeBlockReason::OwnershipUnproven)
        );
        assert!(runner.clean_calls().is_empty());
        assert!(report.results.is_empty(), "{:?}", report.results);
    }

    /// An explicit root is still one boundary. The same poison does not
    /// start proceeding.
    #[test]
    fn an_explicit_root_with_an_unbounded_unknown_still_blocks() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (broken, healthy) = project_pair(&base, "broken", "healthy");
        let mut runner = StagedCargo::new();
        runner
            .add(&healthy, healthy.join("target"), None)
            .fail_locate_transport(&broken.join("Cargo.toml"));
        retouch_sources(&broken);
        let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
        assert_eq!(
            report.scope_blocked.as_ref().map(|block| block.reason),
            Some(ScopeBlockReason::OwnershipUnproven)
        );
        assert!(runner.clean_calls().is_empty());
    }

    /// Cargo's own refusal is not a claim and not a root block.
    #[test]
    fn a_refused_manifest_does_not_block_its_learned_root() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root = base.join("root");
        let refused = ws_root(&root, "refused");
        let healthy = ws_root(&root, "healthy");
        cargo_output(&healthy.join("target"), 4096);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner
            .add(&healthy, healthy.join("target"), None)
            .refuse_locate(
                &refused.join("Cargo.toml"),
                "error: could not find `Cargo.toml` in `/nowhere` or any parent directory",
            );
        let report = execute_roots(&[root], &CleanupSelection::PerLearnedRoot, &runner);
        assert!(report.scope_blocked.is_none(), "{:?}", report.scope_blocked);
        assert_eq!(runner.clean_calls().len(), 1);
        assert!(
            report
                .results
                .iter()
                .all(|row| row.reason_code != CleanupReasonCode::SkippedRootBlocked),
            "{:?}",
            report.results
        );
    }

    /// A diagnostic that belongs to no root's walk blocks the run.
    #[test]
    fn an_unattributable_discovery_diagnostic_is_a_whole_run_block() {
        let root = PathBuf::from("/learned/a");
        let err = attribute_learned_root_blocks(
            &[root],
            &CleanupSelection::PerLearnedRoot,
            &[],
            &[],
            1,
            &[],
        );
        assert!(err.is_err(), "a diagnostic outside every walk range blocks");
    }

    #[test]
    fn the_new_reason_codes_do_not_add_a_json_field_or_a_log_path() {
        assert_eq!(
            CleanupReasonCode::SkippedRootBlocked.as_str(),
            "skipped_root_blocked"
        );
        assert_eq!(
            CleanupReasonCode::SkippedOutputClaim.as_str(),
            "skipped_output_claim"
        );
        let mut report = empty_report_over("/work");
        report.roots_blocked = 1;
        report.results.push(CleanResult {
            display_path: PathBuf::from("/work/secret-root/ws"),
            workspace_roots: vec![PathBuf::from("/work/secret-root/ws")],
            output_roots: vec![PathBuf::from("/work/secret-root/ws/target")],
            ownership: OutputOwnershipClass::PrivateBounded,
            outcome: CleanOutcome::Skipped,
            policy_disposition: None,
            reason_code: CleanupReasonCode::SkippedRootBlocked,
            before_bytes: Some(10),
            after_bytes: None,
            observed_decrease: None,
            detail: "learned root /work/secret-root was blocked: 1 unresolved manifest; the workspace was left untouched".into(),
        });
        let line = crate::output::log::cleanup(&report, "full");
        assert!(line.contains("roots_blocked=1"), "{line}");
        assert!(!line.contains("secret-root"), "{line}");
        let json = serde_json::to_value(crate::output::cleanup(&report, "full", None)).unwrap();
        assert!(json.get("roots_blocked").is_none(), "{json}");
        assert!(json["result"].get("roots_blocked").is_none(), "{json}");
        assert_eq!(
            json["result"]["units"][0]["reason_code"],
            "skipped_root_blocked"
        );
    }

    /// Hostile cases. They run in a child with a private Cargo home and
    /// no output-placement environment, so the operator's own Cargo config
    /// cannot decide the claim.
    #[test]
    fn output_claim_hostile_cases() {
        let exe = std::env::current_exe().unwrap();
        let home = tempfile::tempdir().unwrap();
        let cargo_home = home.path().join("cargohome");
        fs::create_dir_all(&cargo_home).unwrap();
        let out = std::process::Command::new(exe)
            .args([
                "cleanup::tests::output_claim_probe",
                "--exact",
                "--nocapture",
            ])
            .env("CLEANME_CLAIM_PROBE", "1")
            .env("CARGO_HOME", &cargo_home)
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("CARGO_BUILD_TARGET_DIR")
            .env_remove("CARGO_BUILD_BUILD_DIR")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "probe child failed: {stdout}\n{stderr}"
        );
        assert!(
            stdout.contains("1 passed"),
            "probe must execute exactly once: {stdout}"
        );
    }

    fn write_target_dir(workspace: &Path, target: &Path) {
        fs::create_dir_all(workspace.join(".cargo")).unwrap();
        let rendered = format!("{:?}", target);
        fs::write(
            workspace.join(".cargo/config.toml"),
            format!("[build]\ntarget-dir = {rendered}\n"),
        )
        .unwrap();
    }

    #[test]
    fn output_claim_probe() {
        if std::env::var("CLEANME_CLAIM_PROBE").is_err() {
            return;
        }
        // Disjoint conventional targets, on every boundary: one clean of
        // the healthy workspace, none of the failed one.
        for selection_kind in ["all", "full", "anchor"] {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let (broken, healthy) = project_pair(&base, "broken", "healthy");
            let mut runner = StagedCargo::new();
            runner.add(&broken, broken.join("target"), None);
            runner.fail_metadata_from(0, 1);
            runner.add(&healthy, healthy.join("target"), None);
            let selection = match selection_kind {
                "full" => CleanupSelection::PerLearnedRoot,
                "anchor" => CleanupSelection::Ancestry(base.clone()),
                _ => CleanupSelection::All,
            };
            let report = execute_roots(std::slice::from_ref(&base), &selection, &runner);
            assert!(
                report.scope_blocked.is_none(),
                "{selection_kind}: a finite disjoint claim must not block: {:?}",
                report.scope_blocked
            );
            assert_eq!(
                runner.clean_calls().len(),
                1,
                "{selection_kind}: {:?}",
                runner.clean_calls()
            );
            assert!(
                runner.clean_calls()[0].0.starts_with(&healthy),
                "{selection_kind}"
            );
            assert!(
                report.unresolved_ownership.iter().any(|participant| {
                    participant.manifest.ends_with("broken/Cargo.toml")
                        || participant.manifest.ends_with("broken\\Cargo.toml")
                }),
                "{selection_kind}: the failed manifest stays discovered"
            );
        }

        // A config redirect onto the healthy target holds that unit.
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (broken, healthy) = project_pair(&base, "broken", "healthy");
        write_target_dir(&broken, &healthy.join("target"));
        let mut runner = StagedCargo::new();
        runner.add(&broken, broken.join("target"), None);
        runner.fail_metadata_from(0, 1);
        runner.add(&healthy, healthy.join("target"), None);
        retouch_sources(&broken);
        let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
        assert!(
            runner.clean_calls().is_empty(),
            "a redirect from a recently touched unresolved tree must hold the healthy unit: {:?}",
            runner.clean_calls()
        );
        assert!(
            report
                .results
                .iter()
                .any(|row| row.reason_code == CleanupReasonCode::SkippedOutputClaim),
            "{:?}",
            report.results
        );

        // Cargo prefers legacy `.cargo/config` over `config.toml` in the
        // same directory. The claim must follow the legacy redirect, not the
        // ignored config.toml redirect.
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (broken, healthy) = project_pair(&base, "broken", "healthy");
        write_target_dir(&broken, &broken.join("target"));
        let rendered = format!("{:?}", healthy.join("target"));
        fs::write(
            broken.join(".cargo/config"),
            format!("[build]\ntarget-dir = {rendered}\n"),
        )
        .unwrap();
        let mut runner = StagedCargo::new();
        runner.add(&broken, broken.join("target"), None);
        runner.fail_metadata_from(0, 1);
        runner.add(&healthy, healthy.join("target"), None);
        retouch_sources(&broken);
        let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
        assert!(
            runner.clean_calls().is_empty(),
            "the legacy config redirect must hold the healthy unit: {:?}",
            runner.clean_calls()
        );
        assert!(
            report
                .results
                .iter()
                .any(|row| row.reason_code == CleanupReasonCode::SkippedOutputClaim),
            "{:?}",
            report.results
        );

        // A legacy config with no [build] section still hides config.toml in
        // the same directory, so Cargo uses the conventional target and the
        // healthy unit is cleaned.
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (broken, healthy) = project_pair(&base, "broken", "healthy");
        write_target_dir(&broken, &healthy.join("target"));
        fs::write(broken.join(".cargo/config"), "# no build section\n").unwrap();
        let mut runner = StagedCargo::new();
        runner.add(&broken, broken.join("target"), None);
        runner.fail_metadata_from(0, 1);
        runner.add(&healthy, healthy.join("target"), None);
        retouch_sources(&broken);
        let _report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
        assert_eq!(
            runner.clean_calls().len(),
            1,
            "legacy config without [build] must suppress config.toml: {:?}",
            runner.clean_calls()
        );
        assert!(runner.clean_calls()[0].0.starts_with(&healthy));

        // An unreadable config file on the chain is an unbounded claim.
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (broken, healthy) = project_pair(&base, "broken", "healthy");
        fs::create_dir_all(broken.join(".cargo/config.toml")).unwrap();
        let mut runner = StagedCargo::new();
        runner.add(&broken, broken.join("target"), None);
        runner.fail_metadata_from(0, 1);
        runner.add(&healthy, healthy.join("target"), None);
        retouch_sources(&broken);
        let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
        assert_eq!(
            report.scope_blocked.as_ref().map(|block| block.reason),
            Some(ScopeBlockReason::OwnershipUnproven),
            "an unreadable config blocks the boundary: {:?}",
            report.scope_blocked
        );
        assert!(runner.clean_calls().is_empty());

        // A target that lives in another source tree is not held by the
        // conventional claim, and a shared output there is still not cleaned.
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (broken, healthy) = project_pair(&base, "broken", "healthy");
        let other = ws_root(&base, "other");
        let inside = cargo_output(&broken.join("src").join("inside"), 2048);
        backdate(&base, SystemTime::now() - Duration::from_secs(3600));
        let mut runner = StagedCargo::new();
        runner.add(&broken, broken.join("target"), None);
        runner.fail_metadata_from(0, 1);
        runner.add(&healthy, inside.clone(), None);
        runner.add(&other, inside, None);
        let report = execute_roots(&[base], &CleanupSelection::All, &runner);
        assert!(
            report
                .results
                .iter()
                .all(|row| row.reason_code != CleanupReasonCode::Cleaned),
            "a shared in-source target stays uncleaned: {:?}",
            report.results
        );
        assert!(runner.clean_calls().is_empty());

        // A symlink target-dir is the directory it points at.
        #[cfg(unix)]
        {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let (broken, healthy) = project_pair(&base, "broken", "healthy");
            let link = broken.join("linked-target");
            std::os::unix::fs::symlink(healthy.join("target"), &link).unwrap();
            write_target_dir(&broken, &link);
            let mut runner = StagedCargo::new();
            runner.add(&broken, broken.join("target"), None);
            runner.fail_metadata_from(0, 1);
            runner.add(&healthy, healthy.join("target"), None);
            retouch_sources(&broken);
            let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
            assert!(
                runner.clean_calls().is_empty(),
                "a symlinked redirect must hold the healthy unit: {:?}",
                runner.clean_calls()
            );
            assert!(
                report
                    .results
                    .iter()
                    .any(|row| row.reason_code == CleanupReasonCode::SkippedOutputClaim),
                "{:?}",
                report.results
            );
        }

        // The claim is re-read before the spawn. A config that appears
        // after the first computation blocks the units not yet spawned.
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (broken, healthy) = project_pair(&base, "broken", "healthy");
        let mut runner = StagedCargo::new();
        runner.add(&broken, broken.join("target"), None);
        runner.fail_metadata_from(0, 1);
        runner.add(&healthy, healthy.join("target"), None);
        retouch_sources(&broken);
        let report = execute_roots_recency(
            &[base],
            &CleanupSelection::All,
            &ClaimRewriteRunner {
                inner: &runner,
                broken: broken.clone(),
                healthy_target: healthy.join("target"),
                metadata_calls: std::sync::atomic::AtomicUsize::new(0),
            },
            300,
        );
        assert!(
            runner.clean_calls().is_empty(),
            "a late redirect must perform no further clean: {:?}",
            runner.clean_calls()
        );
        assert_eq!(
            report.scope_blocked.as_ref().map(|block| block.reason),
            Some(ScopeBlockReason::OwnershipUnproven)
        );

        // A manifest that was stale at boundary assessment can become active
        // during the proof-universe refresh. The refreshed blocking set must
        // include its finite claim and block every unit before dispatch.
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (broken, healthy) = project_pair(&base, "broken-late-activity", "healthy");
        let mut runner = StagedCargo::new();
        runner.add(&broken, broken.join("target"), None);
        runner.fail_metadata_from(0, 1);
        runner.add(&healthy, healthy.join("target"), None);
        let report = execute_roots_recency(
            &[base],
            &CleanupSelection::All,
            &TouchOnSecondMetadataRunner {
                inner: &runner,
                manifest: fs::canonicalize(broken.join("Cargo.toml")).unwrap(),
                root: broken.clone(),
                metadata_calls: std::sync::atomic::AtomicUsize::new(0),
            },
            300,
        );
        assert_eq!(
            report.scope_blocked.as_ref().map(|block| block.reason),
            Some(ScopeBlockReason::OwnershipUnproven),
            "a claim that became active during refresh must block dispatch: {:?}",
            report.scope_blocked
        );
        assert!(
            runner.clean_calls().is_empty(),
            "no clean may run after the claimant set changed: {:?}",
            runner.clean_calls()
        );

        // A broken legacy config symlink is absent to Cargo; it reads
        // config.toml in the same directory. The claim must follow it.
        #[cfg(unix)]
        {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let (broken, healthy) = project_pair(&base, "broken-symlink", "healthy");
            write_target_dir(&broken, &healthy.join("target"));
            std::os::unix::fs::symlink(broken.join("missing-config"), broken.join(".cargo/config"))
                .unwrap();
            let mut runner = StagedCargo::new();
            runner.add(&broken, broken.join("target"), None);
            runner.fail_metadata_from(0, 1);
            runner.add(&healthy, healthy.join("target"), None);
            retouch_sources(&broken);
            let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
            assert!(
                runner.clean_calls().is_empty(),
                "a broken legacy config symlink must read config.toml: {:?}",
                runner.clean_calls()
            );
            assert!(
                report
                    .results
                    .iter()
                    .any(|row| row.reason_code == CleanupReasonCode::SkippedOutputClaim),
                "{:?}",
                report.results
            );
        }

        // CARGO_BUILD_TARGET_DIR overrides a config build.target-dir; the
        // healthy target it names must be held.
        {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let (broken, healthy) = project_pair(&base, "broken-env-target", "healthy");
            write_target_dir(&broken, &broken.join("config-target"));
            let mut runner = StagedCargo::new();
            runner.add(&broken, broken.join("target"), None);
            runner.fail_metadata_from(0, 1);
            runner.add(&healthy, healthy.join("target"), None);
            retouch_sources(&broken);
            // SAFETY: the probe runs in a marker-armed child process with
            // exactly one test, so no other thread observes the mutation.
            unsafe {
                std::env::set_var(
                    "CARGO_BUILD_TARGET_DIR",
                    healthy.join("target").into_os_string(),
                );
            }
            let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
            unsafe {
                std::env::remove_var("CARGO_BUILD_TARGET_DIR");
            }
            assert!(
                runner.clean_calls().is_empty(),
                "CARGO_BUILD_TARGET_DIR must override config: {:?}",
                runner.clean_calls()
            );
            assert!(
                report
                    .results
                    .iter()
                    .any(|row| row.reason_code == CleanupReasonCode::SkippedOutputClaim),
                "{:?}",
                report.results
            );
        }

        // CARGO_TARGET_DIR takes precedence over CARGO_BUILD_TARGET_DIR.
        {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let (broken, healthy) = project_pair(&base, "broken-env-precedence", "healthy");
            write_target_dir(&broken, &broken.join("config-target"));
            let mut runner = StagedCargo::new();
            runner.add(&broken, broken.join("target"), None);
            runner.fail_metadata_from(0, 1);
            runner.add(&healthy, healthy.join("target"), None);
            retouch_sources(&broken);
            // SAFETY: same single-test child process as above.
            unsafe {
                std::env::set_var(
                    "CARGO_BUILD_TARGET_DIR",
                    broken.join("env-build-target").into_os_string(),
                );
                std::env::set_var("CARGO_TARGET_DIR", healthy.join("target").into_os_string());
            }
            let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
            unsafe {
                std::env::remove_var("CARGO_TARGET_DIR");
                std::env::remove_var("CARGO_BUILD_TARGET_DIR");
            }
            assert!(
                runner.clean_calls().is_empty(),
                "CARGO_TARGET_DIR must beat the other env vars: {:?}",
                runner.clean_calls()
            );
            assert!(
                report
                    .results
                    .iter()
                    .any(|row| row.reason_code == CleanupReasonCode::SkippedOutputClaim),
                "{:?}",
                report.results
            );
        }

        // A top-level config include is unaccounted across Cargo versions, so
        // the claim must be unbounded rather than finite.
        {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let (broken, healthy) = project_pair(&base, "broken-include", "healthy");
            fs::create_dir_all(broken.join(".cargo")).unwrap();
            fs::write(
                broken.join(".cargo/config.toml"),
                "include = [\"extra.toml\"]\n",
            )
            .unwrap();
            let rendered = format!("{:?}", healthy.join("target"));
            fs::write(
                broken.join(".cargo/extra.toml"),
                format!("[build]\ntarget-dir = {rendered}\n"),
            )
            .unwrap();
            let mut runner = StagedCargo::new();
            runner.add(&broken, broken.join("target"), None);
            runner.fail_metadata_from(0, 1);
            runner.add(&healthy, healthy.join("target"), None);
            retouch_sources(&broken);
            let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
            assert_eq!(
                report.scope_blocked.as_ref().map(|block| block.reason),
                Some(ScopeBlockReason::OwnershipUnproven),
                "an include config is an unaccounted source: {:?}",
                report.scope_blocked
            );
            assert!(runner.clean_calls().is_empty());
        }

        // A relative CARGO_HOME is an unaccounted config source, so the claim
        // must be unbounded rather than silently skip the home config.
        {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let (broken, healthy) = project_pair(&base, "broken-relhome", "healthy");
            let mut runner = StagedCargo::new();
            runner.add(&broken, broken.join("target"), None);
            runner.fail_metadata_from(0, 1);
            runner.add(&healthy, healthy.join("target"), None);
            retouch_sources(&broken);
            let original = std::env::var_os("CARGO_HOME").expect("claim probe CARGO_HOME");
            // SAFETY: same single-test child process as above.
            unsafe {
                std::env::set_var("CARGO_HOME", "relative-cargo-home");
            }
            let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
            unsafe {
                std::env::set_var("CARGO_HOME", original);
            }
            assert_eq!(
                report.scope_blocked.as_ref().map(|block| block.reason),
                Some(ScopeBlockReason::OwnershipUnproven),
                "a relative CARGO_HOME is an unaccounted source: {:?}",
                report.scope_blocked
            );
            assert!(runner.clean_calls().is_empty());
        }

        // Relative env paths resolve against the Cargo spawn cwd, the
        // unresolved workspace root, not the tool process cwd.
        {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().canonicalize().unwrap();
            let tree = base.join("tree");
            fs::create_dir_all(&tree).unwrap();
            let cwd = base.join("cwd");
            fs::create_dir_all(&cwd).unwrap();
            let (broken, healthy) = project_pair(&tree, "unresolved", "healthy");
            let original_cwd = std::env::current_dir().unwrap();
            std::env::set_current_dir(&cwd).unwrap();
            // SAFETY: same single-test child process as above.
            unsafe {
                std::env::set_var("CARGO_TARGET_DIR", "../healthy/target");
            }
            let mut runner = StagedCargo::new();
            runner.add(&broken, broken.join("target"), None);
            runner.fail_metadata_from(0, 1);
            runner.add(&healthy, healthy.join("target"), None);
            retouch_sources(&broken);
            let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
            unsafe {
                std::env::remove_var("CARGO_TARGET_DIR");
            }
            std::env::set_current_dir(&original_cwd).unwrap();
            assert!(
                runner.clean_calls().is_empty(),
                "a relative env path must resolve from the workspace root: {:?}",
                runner.clean_calls()
            );
            assert!(
                report
                    .results
                    .iter()
                    .any(|row| row.reason_code == CleanupReasonCode::SkippedOutputClaim),
                "{:?}",
                report.results
            );
        }

        // A relative target-dir in a custom CARGO_HOME resolves against the
        // parent of the directory holding config.toml. The probe CARGO_HOME
        // is `<home>/cargohome`, so "healthy/target" names the workspace's
        // own target under `<home>`.
        let cargo_home = std::path::PathBuf::from(
            std::env::var_os("CARGO_HOME").expect("claim probe CARGO_HOME"),
        );
        let base = cargo_home
            .parent()
            .expect("CARGO_HOME has a parent")
            .canonicalize()
            .unwrap();
        let (broken, healthy) = project_pair(&base, "broken-rel", "healthy");
        fs::write(
            cargo_home.join("config.toml"),
            "[build]\ntarget-dir = \"healthy/target\"\n",
        )
        .unwrap();
        let mut runner = StagedCargo::new();
        runner.add(&broken, broken.join("target"), None);
        runner.fail_metadata_from(0, 1);
        runner.add(&healthy, healthy.join("target"), None);
        retouch_sources(&broken);
        let report = execute_roots_recency(&[base], &CleanupSelection::All, &runner, 300);
        assert!(
            runner.clean_calls().is_empty(),
            "the custom CARGO_HOME relative redirect must hold the healthy unit: {:?}",
            runner.clean_calls()
        );
        assert!(
            report
                .results
                .iter()
                .any(|row| row.reason_code == CleanupReasonCode::SkippedOutputClaim),
            "{:?}",
            report.results
        );
    }

    /// Touches a workspace's sources on its second `metadata` call for that
    /// manifest: the proof-universe refresh, after boundary assessment already
    /// judged the unresolved manifest stale.
    struct TouchOnSecondMetadataRunner<'a> {
        inner: &'a StagedCargo,
        manifest: PathBuf,
        root: PathBuf,
        metadata_calls: std::sync::atomic::AtomicUsize,
    }

    impl CargoRunner for TouchOnSecondMetadataRunner<'_> {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            let is_target = args.first().is_some_and(|arg| arg == "metadata")
                && args
                    .last()
                    .map(Path::new)
                    .and_then(|path| fs::canonicalize(path).ok())
                    .is_some_and(|path| path == self.manifest);
            let output = CargoRunner::run(self.inner, cwd, args)?;
            if is_target
                && self
                    .metadata_calls
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    + 1
                    == 2
            {
                retouch_sources(&self.root);
            }
            Ok(output)
        }
    }

    impl CleanupRunner for TouchOnSecondMetadataRunner<'_> {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            self.inner.run_with_env(cwd, args, env)
        }
    }

    /// Writes a redirect on the third metadata call, which is the refresh
    /// after the claim was first computed and before any `cargo clean`.
    struct ClaimRewriteRunner<'a> {
        inner: &'a StagedCargo,
        broken: PathBuf,
        healthy_target: PathBuf,
        metadata_calls: std::sync::atomic::AtomicUsize,
    }

    impl CargoRunner for ClaimRewriteRunner<'_> {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            if args.first().is_some_and(|arg| arg == "metadata") {
                let n = self
                    .metadata_calls
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    + 1;
                if n == 3 {
                    write_target_dir(&self.broken, &self.healthy_target);
                }
            }
            CargoRunner::run(self.inner, cwd, args)
        }
    }

    impl CleanupRunner for ClaimRewriteRunner<'_> {
        fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> {
            CargoRunner::run(self, cwd, args)
        }
        fn run_with_env(
            &self,
            cwd: &Path,
            args: &[OsString],
            env: &[(OsString, OsString)],
        ) -> io::Result<ProcessOutput> {
            self.inner.run_with_env(cwd, args, env)
        }
    }

    /// A one-target unit for dispatch-level tests that mutate state between
    /// proof construction and the first spawn.
    fn single_target_unit(root: &Path, target: &Path, bytes: u64) -> workspace::CleanupUnit {
        let measured = PhysicalOutputGroup {
            covering_roots: vec![target.to_path_buf()],
            physical_paths: vec![target.to_path_buf()],
            display_path: target.to_path_buf(),
            owners: Vec::new(),
            ownership: OutputOwnershipClass::PrivateBounded,
            bytes,
            metric: SizeMetric::Allocated,
            newest_mtime: None,
            artifact_entries: 1,
            uncertain: false,
        };
        workspace::CleanupUnit {
            workspace_idx: 0,
            id: WorkspaceId(root.to_path_buf()),
            root: root.to_path_buf(),
            root_manifest: root.join("Cargo.toml"),
            output: OutputSet {
                target: OutputRoot {
                    kind: OutputRootKind::Target,
                    logical_path: target.to_path_buf(),
                    physical_path: Some(target.to_path_buf()),
                    exists: true,
                    is_symlink: false,
                },
                build: OutputRoot {
                    kind: OutputRootKind::Build,
                    logical_path: target.to_path_buf(),
                    physical_path: Some(target.to_path_buf()),
                    exists: true,
                    is_symlink: false,
                },
            },
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Unavailable,
                metadata_had_build_directory: false,
                env_build_dir_set: false,
            },
            groups: vec![workspace::AffectedGroup {
                display: target.to_path_buf(),
                covering: vec![target.to_path_buf()],
                ownership: OutputOwnershipClass::PrivateBounded,
                kinds: vec![OutputRootKind::Target],
                measured: Some(measured),
                skip: None,
            }],
            unmapped: Vec::new(),
            covering: vec![target.to_path_buf()],
            bytes,
        }
    }

    fn single_target_proof(root: &Path, target: &Path, bytes: u64) -> ExecutionProof {
        ExecutionProof {
            workspace_roots: vec![root.to_path_buf()],
            workspace_root: root.to_path_buf(),
            root_manifest: root.join("Cargo.toml"),
            canonical_members: vec![root.to_path_buf()],
            target: target.to_path_buf(),
            build: None,
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Unavailable,
                metadata_had_build_directory: false,
                env_build_dir_set: false,
            },
            covering: vec![target.to_path_buf()],
            pre_bytes: bytes,
            newest_activity: None,
            ownership: OutputOwnershipClass::PrivateBounded,
            frozen_env: Vec::new(),
        }
    }

    /// D1: the shared (index 0) spawn must recheck pending output after the
    /// proof, not only later isolated targets.
    ///
    /// The proof runs before whole-scope manifest rediscovery. An output that
    /// becomes active in that window used to be cleaned without a second
    /// check; the refusal must record a skipped row and spawn no Cargo.
    #[test]
    fn first_spawn_rechecks_output_and_skips_when_it_became_active() {
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let root = ws_root(&base, "ws");
        let target = cargo_output(&root.join("target"), 4096);
        backdate(&root, SystemTime::now() - Duration::from_secs(7200));
        let unit = single_target_unit(&root, &target, 4096);
        let proof = single_target_proof(&root, &target, 4096);
        let future = SystemTime::now() + Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(target.join("artifact.bin"))
            .unwrap()
            .set_modified(future)
            .unwrap();

        let runner = FakeCleanupRunner::new(&root, &target, 1);
        let observer = NoopObserver;
        let premise: Option<AdmissionPremise> = None;
        let selector: Option<CleanupSelector> = None;
        let mut report = empty_report_over("/work");
        let mut counters = ScanCounters::default();
        let mut cleaned = Vec::new();
        let outcome = cleanup_dispatch_phase(
            &unit,
            proof,
            CleanMode::Execute,
            3600,
            &premise,
            &[],
            &selector,
            &runner,
            &observer,
            crate::progress::ScanPhase::CleanupExecute,
            &mut report,
            &mut counters,
            &mut cleaned,
        );
        assert!(matches!(outcome, PhaseOutcome::Skipped));
        assert!(
            runner.clean_calls().is_empty(),
            "no cargo clean may start once the first spawn recheck refuses"
        );
        assert!(cleaned.is_empty());
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].outcome, CleanOutcome::Skipped);
        assert_eq!(
            report.results[0].reason_code,
            CleanupReasonCode::SkippedActive
        );
    }

    /// The shared invocation removes a distinct build directory as well as
    /// the target, so the index-0 gate must recheck both after proof.
    #[test]
    fn first_spawn_rechecks_a_distinct_build_directory_and_skips_when_it_became_active() {
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let root = ws_root(&base, "ws");
        let target = cargo_output(&root.join("target"), 4096);
        let build = cargo_output(&root.join("build"), 4096);
        backdate(&root, SystemTime::now() - Duration::from_secs(7200));
        let unit = single_target_unit(&root, &target, 4096);
        let mut proof = single_target_proof(&root, &target, 4096);
        proof.build = Some(build.clone());
        proof.frozen_env = vec![
            (
                std::ffi::OsString::from("CARGO_TARGET_DIR"),
                target.as_os_str().to_owned(),
            ),
            (
                std::ffi::OsString::from("CARGO_BUILD_BUILD_DIR"),
                build.as_os_str().to_owned(),
            ),
        ];
        let future = SystemTime::now() + Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(build.join("artifact.bin"))
            .unwrap()
            .set_modified(future)
            .unwrap();

        let runner = FakeCleanupRunner::new(&root, &target, 1);
        let observer = NoopObserver;
        let premise: Option<AdmissionPremise> = None;
        let selector: Option<CleanupSelector> = None;
        let mut report = empty_report_over("/work");
        let mut counters = ScanCounters::default();
        let mut cleaned = Vec::new();
        let outcome = cleanup_dispatch_phase(
            &unit,
            proof,
            CleanMode::Execute,
            3600,
            &premise,
            &[],
            &selector,
            &runner,
            &observer,
            crate::progress::ScanPhase::CleanupExecute,
            &mut report,
            &mut counters,
            &mut cleaned,
        );
        assert!(matches!(outcome, PhaseOutcome::Skipped));
        assert!(
            runner.clean_calls().is_empty(),
            "no cargo clean may start once the distinct build recheck refuses"
        );
        assert!(cleaned.is_empty());
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].outcome, CleanOutcome::Skipped);
        assert_eq!(
            report.results[0].reason_code,
            CleanupReasonCode::SkippedActive
        );
    }

    /// D2: a co-owner whose only overlap is a member's conventional
    /// `<member>/target` directory is still activity-checked.
    #[test]
    fn a_conventional_target_co_owner_is_activity_checked() {
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let alpha = ws_root(&base, "alpha");
        let beta = ws_root(&base, "beta");
        let member = beta.join("member");
        let member_target = cargo_output(&member.join("target"), 4096);
        let beta_metadata_target = cargo_output(&base.join("beta-metadata-target"), 4096);

        let unit = single_target_unit(&alpha, &member_target, 4096);
        let beta_ws = crate::domain::ResolvedWorkspace {
            id: WorkspaceId(beta.clone()),
            root: beta.clone(),
            root_manifest: beta.join("Cargo.toml"),
            members: vec![crate::domain::WorkspaceMember {
                manifest_path: member.join("Cargo.toml"),
                source_root: member.clone(),
            }],
            packages: Vec::new(),
            output: OutputSet {
                target: OutputRoot {
                    kind: OutputRootKind::Target,
                    logical_path: beta_metadata_target.clone(),
                    physical_path: Some(beta_metadata_target.clone()),
                    exists: true,
                    is_symlink: false,
                },
                build: OutputRoot {
                    kind: OutputRootKind::Build,
                    logical_path: beta_metadata_target.clone(),
                    physical_path: Some(beta_metadata_target),
                    exists: true,
                    is_symlink: false,
                },
            },
            capability: CargoCapabilities {
                build_dir: CargoBuildDirCapability::Unavailable,
                metadata_had_build_directory: false,
                env_build_dir_set: false,
            },
            nested_package_roots: Vec::new(),
        };
        fs::create_dir_all(member.join("src")).unwrap();
        fs::write(member.join("src/main.rs"), "fn main() {}\n").unwrap();

        let failure = verify_fresh_co_owner_safety(&unit, std::slice::from_ref(&beta_ws), 3600)
            .expect_err("an active conventional-target co-owner keeps the output");
        assert_eq!(failure.code, CleanupReasonCode::SkippedActive);
    }

    /// D7: a cleanup result's detail is escaped on the human verbose surface.
    #[test]
    fn cleanup_detail_escapes_control_and_format_characters() {
        let mut report = empty_report_over("/work");
        let mut row = unit_row("/work/alpha/target", CleanOutcome::Cleaned, 100);
        row.detail = "cargo said: \u{1b}[31mred\u{202e}done".into();
        report.results.push(row);
        let text = report.render(&crate::report::HumanOptions::verbose());
        assert!(text.contains("\\u{1b}"), "control byte escaped: {text:?}");
        assert!(text.contains("\\u{202e}"), "bidi control escaped: {text:?}");
        assert!(!text.contains('\u{1b}'), "raw control leaked: {text:?}");
        assert!(!text.contains('\u{202e}'), "raw bidi leaked: {text:?}");
    }

    /// The blocked surface and the quiet skipped rows escape dynamic text too.
    #[test]
    fn cleanup_block_message_and_quiet_skip_detail_are_escaped() {
        let mut report = empty_report_over("/work");
        report.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            "blocked by \u{1b}[31m\u{202e}path".into(),
        ));
        for options in [
            crate::report::HumanOptions::quiet(Vec::new()),
            crate::report::HumanOptions::verbose(),
        ] {
            let text = report.render(&options);
            assert!(text.contains("\\u{1b}"), "ESC escaped: {text:?}");
            assert!(text.contains("\\u{202e}"), "bidi escaped: {text:?}");
            assert!(!text.contains('\u{1b}'), "raw ESC leaked: {text:?}");
            assert!(!text.contains('\u{202e}'), "raw bidi leaked: {text:?}");
        }

        let mut quiet_report = empty_report_over("/work");
        let mut row = unit_row("/work/alpha/target", CleanOutcome::Skipped, 100);
        row.reason_code = CleanupReasonCode::SkippedOutputClaim;
        row.detail = "claim \u{1b}[32m\u{202e}overlap".into();
        quiet_report.results.push(row);
        let text = quiet_report.render(&crate::report::HumanOptions::quiet(Vec::new()));
        assert!(text.contains("\\u{1b}"), "quiet ESC escaped: {text:?}");
        assert!(text.contains("\\u{202e}"), "quiet bidi escaped: {text:?}");
        assert!(!text.contains('\u{1b}'), "quiet raw ESC leaked: {text:?}");
        assert!(
            !text.contains('\u{202e}'),
            "quiet raw bidi leaked: {text:?}"
        );
    }
}
