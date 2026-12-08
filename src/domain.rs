use std::{
    path::PathBuf,
    time::{Duration, SystemTime},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScanRequest {
    pub cli_root: Option<PathBuf>,
    pub full: bool,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScanScope {
    Explicit(PathBuf),
    /// Multiple explicit roots forming one discovery boundary (cleanup only).
    ExplicitRoots(Vec<PathBuf>),
    Global(Vec<PathBuf>),
    Routine(Vec<PathBuf>),
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiscoveryFilters {
    Active {
        ignore: Vec<String>,
        unignore: Vec<PathBuf>,
    },
    Bypassed,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectiveScanPolicy {
    pub recency: Duration,
    pub scope: ScanScope,
    pub discovery_filters: DiscoveryFilters,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredProject {
    pub project_root: PathBuf,
    pub manifest_path: PathBuf,
    pub target_path: PathBuf,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityState {
    Active,
    Inactive,
    Uncertain,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SizeMetric {
    Allocated,
    Apparent,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
}

impl DiagnosticSeverity {
    /// Stable machine label; the JSON contract must not depend on `Debug`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticCategory {
    PermissionDenied,
    Vanished,
    Metadata,
    InvalidEntry,
    PlatformRoot,
    CandidateUncertain,
    /// An unprovable participant outside the selected proof
    /// boundary. Reported, never blocking. Informational by construction.
    OutOfScope,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScanDiagnostic {
    pub severity: DiagnosticSeverity,
    pub category: DiagnosticCategory,
    pub path: Option<PathBuf>,
    pub message: String,
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScanReport {
    pub groups: Vec<EligibleOutputGroup>,
    pub diagnostics: Vec<ScanDiagnostic>,
    pub discovered: u64,
    pub visited_entries: u64,
    pub counters: ScanCounters,
}

/// Stable workspace identity: canonical workspace root directory.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct WorkspaceId(pub PathBuf);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceMember {
    pub manifest_path: PathBuf,
    pub source_root: PathBuf,
}

/// Cargo package identity retained for selector validation; package specs are
/// never resolved by filesystem substring or target-directory inference.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct WorkspacePackage {
    pub id: String,
    pub name: String,
    pub version: String,
    pub manifest_path: PathBuf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CargoBuildDirCapability {
    /// Pre-1.91 metadata without `build_directory` and no env evidence.
    Unavailable,
    /// Modern Cargo reports equal target/build.
    Equal,
    /// Modern Cargo reports distinct target/build.
    Distinct,
    /// Malformed, unknown, or env-only evidence; conservative handling.
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CargoCapabilities {
    pub build_dir: CargoBuildDirCapability,
    pub metadata_had_build_directory: bool,
    pub env_build_dir_set: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CargoCleanCapabilities {
    pub profile_selector: bool,
    pub package_selector: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputRootKind {
    Target,
    Build,
}

impl OutputRootKind {
    /// The wire label this kind carries in a diagnostic or a block reason.
    ///
    /// One label per kind, so every surface that names the output
    /// directory says the same word for the same kind.
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            OutputRootKind::Target => "target",
            OutputRootKind::Build => "build",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputRoot {
    pub kind: OutputRootKind,
    pub logical_path: PathBuf,
    pub physical_path: Option<PathBuf>,
    pub exists: bool,
    pub is_symlink: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputSet {
    pub target: OutputRoot,
    pub build: OutputRoot,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedWorkspace {
    pub id: WorkspaceId,
    pub root: PathBuf,
    pub root_manifest: PathBuf,
    pub members: Vec<WorkspaceMember>,
    pub packages: Vec<WorkspacePackage>,
    pub output: OutputSet,
    pub capability: CargoCapabilities,
    /// Package directories inside this workspace that Cargo refused to treat
    /// as members ("current package believes it's in a workspace when it's
    /// not") and named this workspace as their owner.
    ///
    /// They are not members, so metadata never lists a target directory for
    /// them. A conventional `<package>/target` that exists is still Cargo
    /// output of this workspace: `cargo clean` on the package manifest fails,
    /// and `cargo clean` of the workspace target does not reach it.
    pub nested_package_roots: Vec<PathBuf>,
}

/// Evidence about an unresolved manifest's possible byte-ownership.
///
/// A Cargo refusal proves Cargo could not use the manifest.
/// Transport, parse, metadata, identity, and discovery failures do not.
/// Cleanup applies the selected boundary and activity separately.
/// Record the class when failure occurs.
/// Never infer it from diagnostic text.
/// The class alone does not decide whether cleanup blocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnknownCapability {
    /// `cargo locate-project` ran and refused the manifest.
    /// Cargo cannot assign it to a workspace, so it owns no bytes.
    /// Transport, parse, and worker failures are not refusals.
    /// In those cases Cargo never examined the manifest.
    RefusedByCargo,
    /// Byte-capability is unproven after transport, parse, metadata, identity,
    /// worker, or discovery failures. Cleanup decides whether it blocks.
    Unproven,
}

/// Why a discovered manifest did not receive authoritative Cargo coverage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnresolvedOwnershipParticipant {
    pub manifest: PathBuf,
    pub stage: &'static str,
    pub reason: String,
    pub capability: UnknownCapability,
    /// Root manifest `cargo locate-project` named for this failure, when it
    /// named one. Absent when locate never succeeded. Not part of the JSON
    /// envelope: the projection copies `manifest`, `stage`, and `reason` only.
    pub located_manifest: Option<PathBuf>,
}

/// Workspace resolution plus explicit coverage of the discovered manifest set.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ResolutionCoverage {
    pub workspaces: Vec<ResolvedWorkspace>,
    pub unresolved: Vec<UnresolvedOwnershipParticipant>,
    pub discovered_manifest_count: usize,
}

/// The coverage verdict for one walk root.
///
/// The Full cleanup's proof boundary is the learned root. A root is
/// *proven* when its own traversal completed with no traversal error and no
/// unusable-root condition, and *unproven* otherwise. The verdict is per root
/// because the granularity of the underlying failure is the whole root:
/// `dua-core`'s error event carries a bare `io::Error` with no child path,
/// only the root index — so a subtree's incompleteness cannot be attributed
/// below the root that contains it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RootCoverage {
    /// The root as it was spelled for the walk.
    pub root: PathBuf,
    /// The canonical identity of the root, used to match a learned root to its
    /// verdict.
    pub canonical_root: PathBuf,
    /// Whether this root's own traversal completed.
    pub complete: bool,
    /// Traversal errors attributed to this root.
    pub error_events: u64,
    /// Of those, the ones that were permission-denied.
    pub permission_denied: u64,
    /// Of those, the ones that were "vanished" (not found).
    pub vanished: u64,
    /// Why the root is not complete, in operator-facing words. `None` when it
    /// is complete.
    pub detail: Option<String>,
}

/// A learned root whose coverage could not be proven.
///
/// The Full cleanup cleans the learned roots it can prove and reports
/// the ones it cannot. An unproven root's workspaces stay in the discovery
/// universe — discovered, resolved, sized and classified like every other
/// unit — but they are removed from the *candidate* set, so a shared output
/// between a proven root and an unproven one stays `Shared`. An idle shared
/// artifact directory is still cleanable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnprovenRoot {
    /// The learned root as the discovery state recorded it.
    pub root: PathBuf,
    /// Why the root's coverage could not be proven, in operator-facing words.
    pub detail: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputOwnershipClass {
    PrivateBounded,
    ExternalUnproven,
    Shared,
    Uncertain,
}

impl OutputOwnershipClass {
    pub fn label(self) -> &'static str {
        match self {
            Self::PrivateBounded => "private",
            Self::ExternalUnproven => "external-unproven",
            Self::Shared => "shared",
            Self::Uncertain => "uncertain",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PhysicalOutputGroup {
    /// Minimal covering canonical roots for measurement (outermost only).
    pub covering_roots: Vec<PathBuf>,
    /// All canonical physical paths contributing to the group.
    pub physical_paths: Vec<PathBuf>,
    /// Primary display path (first covering root, deterministic).
    pub display_path: PathBuf,
    pub owners: Vec<WorkspaceId>,
    pub ownership: OutputOwnershipClass,
    pub bytes: u64,
    pub metric: SizeMetric,
    pub newest_mtime: Option<SystemTime>,
    pub artifact_entries: u64,
    pub uncertain: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EligibleOutputGroup {
    pub display_path: PathBuf,
    pub workspace_roots: Vec<PathBuf>,
    pub physical_paths: Vec<PathBuf>,
    pub bytes: u64,
    pub metric: SizeMetric,
    pub newest_mtime: Option<SystemTime>,
    pub artifact_entries: u64,
    pub ownership: OutputOwnershipClass,
}

/// Fail-fast gate instrumentation. Counts workspaces/groups exiting at each gate.
///
/// Timing fields (`*_nanos`) accumulate wall time spent in each phase/process.
/// They are `u64` nanosecond counts to preserve `Eq`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScanCounters {
    pub directories_visited: u64,
    pub directories_pruned: u64,
    pub platform_system_prunes: u64,
    pub cargo_home_prunes: u64,
    pub rustup_home_prunes: u64,
    pub target_vcs_prunes: u64,
    pub user_ignore_prunes: u64,
    pub manifests_found: u64,
    pub unique_workspaces: u64,
    pub cargo_locate_calls: u64,
    pub cargo_metadata_calls: u64,
    pub cargo_failures: u64,
    /// Discovered cleanup-scope manifests not authoritatively covered by
    /// Cargo workspace metadata. Kept separate from subprocess failures.
    pub unresolved_ownership: u64,
    pub empty_no_output_skipped: u64,
    pub active_skipped: u64,
    pub groups_measured: u64,
    pub bytes_measured: u64,
    pub reportable_groups: u64,
    pub deduped_workspace_hits: u64,
    pub missing_output_skipped: u64,
    pub uncertain_skipped: u64,
    pub discovery_nanos: u64,
    pub cargo_locate_nanos: u64,
    pub cargo_metadata_nanos: u64,
    pub source_activity_nanos: u64,
    pub output_sizing_nanos: u64,
    /// Final-proof ownership-universe re-resolution work, kept
    /// separate from the initial discovery counters so `--stats` cannot hide it.
    pub proof_workspaces_refreshed: u64,
    pub proof_metadata_peak_concurrency: u64,
    pub proof_cargo_locate_calls: u64,
    pub proof_cargo_metadata_calls: u64,
    pub proof_cargo_locate_nanos: u64,
    pub proof_cargo_metadata_nanos: u64,
    pub proof_source_activity_nanos: u64,
    pub proof_output_sizing_nanos: u64,
}

/// Elapsed time as a counter value, saturating instead of truncating (L20).
///
/// A `Duration` cannot actually reach u64 nanoseconds (~584 years), so this is
/// defensive; a truncating cast on a user-visible counter is still a
/// silent-wrong-number bug waiting for a slow machine.
pub fn elapsed_nanos(elapsed: std::time::Duration) -> u64 {
    u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
}

/// Whether `name` is a manifest-shaped file name.
///
/// Cargo opens the manifest of a package directory as `Cargo.toml`. A file
/// stored as `cargo.toml` is opened by Cargo exactly as `Cargo.toml` on a
/// case-insensitive volume, and on a case-sensitive volume it is still a
/// manifest-shaped file that a cleanup would take with it, so the spelling
/// does not decide the question.
///
/// This is deliberately broader than the discovery's own rule
/// (`discovery::is_manifest_name`), which answers a different question - would
/// Cargo *open* this file - and therefore follows the platform's resolution
/// rules. The ownership proof has to answer would a cleanup *lose* this file,
/// and it may only ever withhold a cleanup, never authorize one. A directory
/// the discovery calls a package directory is therefore always one this rule
/// protects.
pub fn is_manifest_shaped_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .is_some_and(|name| name.eq_ignore_ascii_case("Cargo.toml"))
}

impl ScanCounters {
    /// One-line semantic counters for `--stats` stderr output.
    pub fn stats_line(&self) -> String {
        format!(
            "visited_directories={} pruned_directories={} platform_prunes={} cargo_home_prunes={} rustup_prunes={} target_vcs_prunes={} user_ignore_prunes={} manifests={} workspaces={} locate={} metadata={} failures={} unresolved_ownership={} empty_skipped={} active_skipped={} groups_measured={} bytes={} reportable={} deduped_hits={} uncertain_skipped={}",
            self.directories_visited,
            self.directories_pruned,
            self.platform_system_prunes,
            self.cargo_home_prunes,
            self.rustup_home_prunes,
            self.target_vcs_prunes,
            self.user_ignore_prunes,
            self.manifests_found,
            self.unique_workspaces,
            self.cargo_locate_calls,
            self.cargo_metadata_calls,
            self.cargo_failures,
            self.unresolved_ownership,
            self.empty_no_output_skipped + self.missing_output_skipped,
            self.active_skipped,
            self.groups_measured,
            self.bytes_measured,
            self.reportable_groups,
            self.deduped_workspace_hits,
            self.uncertain_skipped,
        )
    }

    /// Phase/process timing line for `--stats` stderr output.
    pub fn timings_line(&self) -> String {
        format!(
            "discovery={:.2}ms locate={:.2}ms metadata={:.2}ms source_activity={:.2}ms output_sizing={:.2}ms",
            self.discovery_nanos as f64 / 1_000_000.0,
            self.cargo_locate_nanos as f64 / 1_000_000.0,
            self.cargo_metadata_nanos as f64 / 1_000_000.0,
            self.source_activity_nanos as f64 / 1_000_000.0,
            self.output_sizing_nanos as f64 / 1_000_000.0,
        )
    }

    /// Merge final-proof counters into the dedicated proof fields.
    ///
    /// Final ownership-universe re-resolution work is real work that
    /// `--stats` must account for. It is merged into separate `proof_*` fields
    /// (never into the initial-scan counters) so the extra bounded Cargo cost
    /// at the destructive boundary stays visible.
    ///
    /// `proof_workspaces_refreshed` counts workspace re-resolutions, never
    /// Cargo subprocess calls: the universe is refreshed once per run and each
    /// candidate re-resolves its own workspace, so the number is a count of
    /// workspaces, not of processes.
    pub(crate) fn merge_saturating(target: &mut u64, incoming: u64) {
        *target = (*target).saturating_add(incoming);
    }

    pub fn merge_proof(&mut self, proof: &ScanCounters) {
        Self::merge_saturating(&mut self.proof_cargo_locate_calls, proof.cargo_locate_calls);
        Self::merge_saturating(
            &mut self.proof_cargo_metadata_calls,
            proof.cargo_metadata_calls,
        );
        Self::merge_saturating(&mut self.proof_cargo_locate_nanos, proof.cargo_locate_nanos);
        Self::merge_saturating(
            &mut self.proof_cargo_metadata_nanos,
            proof.cargo_metadata_nanos,
        );
        Self::merge_saturating(
            &mut self.proof_source_activity_nanos,
            proof.source_activity_nanos,
        );
        Self::merge_saturating(
            &mut self.proof_output_sizing_nanos,
            proof.output_sizing_nanos,
        );
    }

    /// Final-proof counter line for `cleanup --stats` stderr output.
    pub fn proof_stats_line(&self) -> String {
        format!(
            "proof_workspaces_refreshed={} proof_locate={} proof_metadata={} proof_metadata_peak={}",
            self.proof_workspaces_refreshed,
            self.proof_cargo_locate_calls,
            self.proof_cargo_metadata_calls,
            self.proof_metadata_peak_concurrency,
        )
    }

    /// Final-proof timing line for `cleanup --stats` stderr output.
    pub fn proof_timings_line(&self) -> String {
        format!(
            "proof_locate={:.2}ms proof_metadata={:.2}ms proof_source_activity={:.2}ms proof_output_sizing={:.2}ms",
            self.proof_cargo_locate_nanos as f64 / 1_000_000.0,
            self.proof_cargo_metadata_nanos as f64 / 1_000_000.0,
            self.proof_source_activity_nanos as f64 / 1_000_000.0,
            self.proof_output_sizing_nanos as f64 / 1_000_000.0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Premise: a counter that wraps is not a large number, it is a *wrong*
    /// number that still looks plausible. A `Duration` cannot reach u64
    /// nanoseconds in production, so the fixtures below are unreachable by
    /// construction — which is the point. The value each one takes under a
    /// truncating `as u64` cast is the specific false reading the saturating
    /// conversion exists to prevent.
    #[test]
    fn elapsed_nanos_saturates_instead_of_wrapping() {
        assert_eq!(elapsed_nanos(Duration::ZERO), 0);
        assert_eq!(elapsed_nanos(Duration::from_secs(3)), 3_000_000_000);
        // Sub-second precision has to survive too: these counters are summed and
        // rendered in milliseconds, so a conversion that dropped the remainder
        // would read as zero elapsed work.
        assert_eq!(elapsed_nanos(Duration::new(1, 500)), 1_000_000_500);

        // `u64::MAX` seconds is ~584 years. Truncated, it reads as
        // 2^64 - 10^9 nanoseconds, i.e. about 9.2 seconds — a believable
        // measurement, which is the failure mode the cast invites.
        assert_eq!(elapsed_nanos(Duration::new(u64::MAX, 0)), u64::MAX);
        // 2^63 seconds is exactly 2^63 * 10^9 nanoseconds, and 10^9 carries
        // nine factors of two, so this duration is a whole multiple of 2^64:
        // the truncating cast reports *zero* elapsed time for it.
        assert_eq!(elapsed_nanos(Duration::new(1 << 63, 0)), u64::MAX);
    }
}
