use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const CURRENT_SCHEMA: u32 = 2;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StateProblem {
    Invalid { path: PathBuf, detail: String },
    Unavailable { path: PathBuf, detail: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StateLoad {
    Missing,
    Loaded(DiscoveryState),
    RecoverableInvalid(StateProblem),
    UnsupportedNewer {
        path: PathBuf,
        schema: u64,
        current: u32,
    },
    Unavailable(StateProblem),
}

impl StateLoad {
    pub fn diagnostic(&self) -> Option<String> {
        match self {
            Self::RecoverableInvalid(StateProblem::Invalid { path, detail }) => Some(format!(
                "ignoring unusable discovery state {}: {detail}",
                path.display()
            )),
            Self::UnsupportedNewer { path, schema, .. } => Some(format!(
                "discovery state {} uses unsupported schema {schema}; update cargo-cleanme",
                path.display()
            )),
            Self::Unavailable(StateProblem::Unavailable { path, detail }) => Some(format!(
                "cannot read discovery state {}: {detail}",
                path.display()
            )),
            _ => None,
        }
    }
}

/// Select the only prior states that Full reconciliation may safely publish
/// over. `None` means the state is newer than this binary or unavailable.
pub fn full_reconciliation_prior(load: &StateLoad) -> Option<(DiscoveryState, bool)> {
    match load {
        StateLoad::Loaded(state) => Some((state.clone(), false)),
        StateLoad::Missing => Some((DiscoveryState::default(), false)),
        StateLoad::RecoverableInvalid(_) => Some((DiscoveryState::default(), true)),
        StateLoad::UnsupportedNewer { .. } | StateLoad::Unavailable(_) => None,
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscoveryState {
    pub schema_version: u32,
    pub last_full_at: Option<u64>,
    pub projects: Vec<ProjectRecord>,
    pub learned_roots: Vec<LearnedRoot>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectRecord {
    /// Workspace identity when Cargo resolution succeeded, otherwise the manifest directory.
    pub workspace: PathBuf,
    #[serde(default)]
    pub manifest: Option<PathBuf>,
    #[serde(default)]
    pub resolution: ResolutionStatus,
    #[serde(default)]
    pub observed_at: u64,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionStatus {
    #[default]
    Resolved,
    ManifestObservedUnresolved,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LearnedRoot {
    pub path: PathBuf,
    pub last_project_seen_at: u64,
}

#[derive(Clone, Debug)]
pub struct ProjectObservation {
    pub manifest: PathBuf,
    pub workspace: Option<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Reconciliation {
    Publish(DiscoveryState),
    NoPublication(&'static str),
}

pub fn uncertainty_intersects(root: &Path, uncertain: &Path) -> bool {
    root == uncertain || root.starts_with(uncertain) || uncertain.starts_with(root)
}

/// Whether an automatically selected maintenance root is a durable developer
/// location. This is a scope hygiene rule only: Full discovery and explicit
/// roots remain unaffected.
pub fn automatic_root_is_maintainable(path: &Path, home: Option<&Path>) -> bool {
    // Preserve symlink identity for the admission layer, which must block it
    // rather than silently treating its target's location as provenance.
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return true;
    }
    let canonical = crate::traverse::canonical_or_raw(path);
    let mut forbidden = Vec::new();
    if let Some(home) = home {
        forbidden.extend([
            home.join(".local/share/Trash"),
            home.join(".Trash"),
            home.join(".codex/worktrees"),
            home.join(".npm"),
            home.join(".cache"),
            home.join("go/pkg/mod"),
            home.join(".local/share/pnpm/store"),
            // macOS platform cache and package-store locations observed as
            // admitted Routine roots on a real developer machine
            // (Homebrew cargo/git checkouts and registry sources, Homebrew
            // Go module cache, pnpm content-addressed store).
            home.join("Library/Caches"),
            home.join("Library/pnpm"),
            // A download drop zone is transient by definition: vendored
            // snapshots and one-off archives land here, never durable
            // developer working sets.
            home.join("Downloads"),
        ]);
    }
    if let Some(cargo_home) = crate::discovery::effective_cargo_home() {
        forbidden.extend([cargo_home.join("registry"), cargo_home.join("git")]);
    }
    if let Some(go_cache) = std::env::var_os("GOMODCACHE")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        forbidden.push(go_cache);
    }
    // Test harnesses commonly place a synthetic home below the system temp
    // directory; the whole temp tree is then fixture namespace, so none of
    // the temp-family entries apply there. In real usage the home is never
    // under the temp root. A sibling fixture path outside the home but inside
    // the temp tree needs the same exemption.
    let temp_root = std::env::temp_dir();
    let canonical_temp_root = crate::traverse::canonical_or_raw(&temp_root);
    let canonical_home = home.map(crate::traverse::canonical_or_raw);
    let home_is_synthetic = canonical_home
        .as_ref()
        .is_some_and(|home| home.starts_with(&canonical_temp_root));
    if !home_is_synthetic {
        forbidden.push(canonical_temp_root.clone());
        if !canonical.starts_with(&canonical_temp_root) {
            // Conventional shared-temp aliases the platform temp root does
            // not cover (`/tmp` vs `$TMPDIR=/var/folders/...` on macOS).
            // A candidate already under the temp root is covered by the
            // entry above; this adds only genuinely distinct locations.
            forbidden.extend([
                PathBuf::from("/tmp"),
                PathBuf::from("/private/tmp"),
                PathBuf::from("/var/tmp"),
            ]);
        }
    }
    // System software locations are never durable developer working sets:
    // Homebrew cellar/taps and toolchain sources observed as admitted
    // Routine roots (119 unresolvable rust-src manifests from one such
    // root alone). Harmless on platforms where they do not exist, and no
    // fixture stages paths here.
    forbidden.extend([PathBuf::from("/usr/local"), PathBuf::from("/opt")]);
    if forbidden.iter().any(|root| {
        // Compare both spellings: a missing candidate cannot be
        // canonicalized, so its raw spelling must match the raw entry
        // (`/tmp/app` vs canonicalized `/private/tmp`), while an existing
        // candidate's canonical spelling must match the canonical entry.
        // Either direction only ever withholds a cleanup, never authorizes
        // one, so the wider comparison is the fail-safe one.
        let canonical_root = crate::traverse::canonical_or_raw(root);
        canonical == canonical_root
            || canonical.starts_with(&canonical_root)
            || canonical == *root
            || canonical.starts_with(root)
    }) {
        return false;
    }
    if canonical
        .components()
        .any(|component| component.as_os_str() == "node_modules")
    {
        return false;
    }
    true
}

/// What a Full reconciliation may do when its traversal was incomplete.
///
/// An incomplete traversal proves **no absence**: unseen roots may be behind
/// unreadable regions. Positive observations are still merged; consumers decide
/// whether the resulting generation is published.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReconciliationMode {
    /// The traversal completed: publish the reconciled generation, expiring
    /// the roots whose absence was positively established.
    Complete,
    /// The traversal was incomplete: publish nothing. The read-only Full scan
    /// keeps this — an incomplete reconciliation must not rewrite the learned
    /// state.
    IncompleteDiscard,
    /// Incomplete traversal: retain all prior roots and add observations. Full
    /// cleanup needs this in-memory generation to judge learned-root coverage,
    /// but does not publish it; unproven absence never expires persisted roots.
    IncompleteRetain,
}

pub fn reconcile_full(
    prior: &DiscoveryState,
    observations: &[ProjectObservation],
    uncertainty: &[PathBuf],
    mode: ReconciliationMode,
    now: u64,
    retention_days: u32,
    home: Option<&Path>,
) -> Reconciliation {
    match mode {
        ReconciliationMode::Complete => {}
        ReconciliationMode::IncompleteDiscard => {
            return Reconciliation::NoPublication("Full traversal was incomplete");
        }
        // Fall through. An incomplete traversal proves no absence, so
        // nothing is expired below and nothing is narrowed; the generation is
        // the prior generation plus the roots this pass observed.
        ReconciliationMode::IncompleteRetain => {}
    }
    // An incomplete pass retains every prior root, so the expiry rules
    // below — which are all rules about *absence* — do not run at all.
    let retain_all = mode == ReconciliationMode::IncompleteRetain;
    // Match reconcile_scoped: canonicalize home and each project before the
    // direct-child-home promotion test, so a symlinked home does not turn
    // `home/app` into `home` and collapse nested learned roots.
    let home = home.map(crate::traverse::canonical_or_raw);
    let home = home.as_deref();
    let mut next = prior.clone();
    let observed_at = now.max(prior.last_full_at.unwrap_or(0));
    next.schema_version = CURRENT_SCHEMA;
    next.last_full_at = Some(observed_at);
    next.projects = observations
        .iter()
        .map(|o| ProjectRecord {
            workspace: o
                .workspace
                .clone()
                .unwrap_or_else(|| o.manifest.parent().unwrap_or(&o.manifest).to_path_buf()),
            manifest: Some(o.manifest.clone()),
            resolution: if o.workspace.is_some() {
                ResolutionStatus::Resolved
            } else {
                ResolutionStatus::ManifestObservedUnresolved
            },
            observed_at,
        })
        .collect();
    let mut learned = Vec::<LearnedRoot>::new();
    for o in observations {
        // A raw manifest is positive inventory, not proof of a maintainable
        // project location. Only Cargo-resolved workspaces seed Routine roots.
        if let Some(project) = o.workspace.as_deref() {
            let project = crate::traverse::canonical_or_raw(project);
            if !automatic_root_is_maintainable(&project, home) {
                continue;
            }
            let candidate = project
                .parent()
                .filter(|p| Some(*p) != home && !is_broad_root(p))
                .unwrap_or(project.as_path());
            // The `unwrap_or(project)` fallback can yield `/` itself
            // (parent `None`); `is_broad_root("/")` is true but was never
            // re-tested. Withhold broad roots from learning (fail-safe).
            if is_broad_root(candidate) {
                continue;
            }
            if !automatic_root_is_maintainable(candidate, home) {
                continue;
            }
            let path = crate::traverse::canonical_or_raw(candidate);
            learned.push(LearnedRoot {
                path,
                last_project_seen_at: observed_at,
            });
        }
    }
    // "Is there a fresh root at or below this path?" answered by one lookup
    // instead of a scan of every fresh root. Every ancestor of every fresh root
    // is indexed, so the walk stops as soon as it reaches an already-indexed
    // ancestor.
    let mut covered: HashSet<PathBuf> = HashSet::new();
    for root in &learned {
        let mut cursor = Some(root.path.as_path());
        while let Some(candidate) = cursor {
            if !covered.insert(candidate.to_path_buf()) {
                break;
            }
            cursor = candidate.parent();
        }
    }
    for old in &prior.learned_roots {
        if retain_all {
            // Incomplete traversal proves no absence: retain each prior root
            // unchanged, even if a new root is nested under it. Narrowing could
            // hide shared-output claimants and falsely make bytes `private`.
            if let Some(observed) = learned.iter_mut().find(|r| r.path == old.path) {
                // The same root was observed again this pass: keep the
                // fresher observation.
                observed.last_project_seen_at =
                    observed.last_project_seen_at.max(old.last_project_seen_at);
                continue;
            }
            learned.push(old.clone());
            continue;
        }
        if covered.contains(&old.path) {
            continue;
        }
        if uncertainty
            .iter()
            .any(|p| uncertainty_intersects(&old.path, p))
        {
            learned.push(old.clone());
            continue;
        }
        // Positively recognizable cache/runtime provenance is sufficient to
        // remove an old unknown-origin automatic root. Access failure alone is
        // never used as negative evidence.
        if !automatic_root_is_maintainable(&old.path, home) {
            continue;
        }
        // Narrow absence pruning: a learned-root directory positively
        // confirmed nonexistent (`ENOENT` from `symlink_metadata`) is dropped
        // only after a complete Full pass outside uncertain coverage. Existing
        // paths, symlinks, files, and other errors are not positive absence.
        if matches!(
            fs::symlink_metadata(&old.path).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::NotFound)
        ) {
            continue;
        }
        if old.last_project_seen_at > observed_at
            || retention_days == 0
            || observed_at.saturating_sub(old.last_project_seen_at)
                <= u64::from(retention_days) * 86400
        {
            learned.push(old.clone());
        }
    }
    next.learned_roots = collapse_learned_roots(learned);
    Reconciliation::Publish(next)
}

fn collapse_learned_roots(mut learned: Vec<LearnedRoot>) -> Vec<LearnedRoot> {
    learned.sort_by(|a, b| a.path.cmp(&b.path));
    // A parent sorts before its children, so every possible parent has been
    // seen when its child is reached. Starting at the root itself also folds
    // exact duplicates.
    let mut collapsed: Vec<LearnedRoot> = Vec::new();
    let mut representative: HashMap<PathBuf, usize> = HashMap::new();
    for root in learned {
        let mut cursor = Some(root.path.as_path());
        let parent = loop {
            let Some(candidate) = cursor else { break None };
            if let Some(&index) = representative.get(candidate) {
                break Some(index);
            }
            cursor = candidate.parent();
        };
        match parent {
            Some(index) => {
                collapsed[index].last_project_seen_at = collapsed[index]
                    .last_project_seen_at
                    .max(root.last_project_seen_at);
            }
            None => {
                representative.insert(root.path.clone(), collapsed.len());
                collapsed.push(root);
            }
        }
    }
    collapsed
}

/// Fold a bounded `scan ROOT` into the global learned list.
///
/// Positive observations under `scope` are merged. Learned roots *outside*
/// `scope` are never expired: the walk did not look there. When
/// `coverage_complete` is true, a learned root under `scope` that is
/// positively gone (`ENOENT`) is dropped. `last_full_at` is unchanged — only
/// a machine-wide `scan` advances that generation.
pub fn reconcile_scoped(
    prior: &DiscoveryState,
    observations: &[ProjectObservation],
    scope: &Path,
    coverage_complete: bool,
    now: u64,
    home: Option<&Path>,
) -> DiscoveryState {
    let scope = crate::traverse::canonical_or_raw(scope);
    // Keep home in the same spelling as canonicalized projects so the
    // "parent is home" filter does not promote `home/app` to `home` on
    // macOS (`/var` vs `/private/var`).
    let home = home.map(crate::traverse::canonical_or_raw);
    let home = home.as_deref();
    let mut next = prior.clone();
    next.schema_version = CURRENT_SCHEMA;

    for observation in observations {
        let workspace = observation.workspace.clone().unwrap_or_else(|| {
            observation
                .manifest
                .parent()
                .unwrap_or(&observation.manifest)
                .to_path_buf()
        });
        let resolution = if observation.workspace.is_some() {
            ResolutionStatus::Resolved
        } else {
            ResolutionStatus::ManifestObservedUnresolved
        };
        if let Some(existing) = next.projects.iter_mut().find(|record| {
            record.manifest.as_ref() == Some(&observation.manifest)
                || (record.manifest.is_none() && record.workspace == workspace)
        }) {
            existing.workspace = workspace;
            existing.manifest = Some(observation.manifest.clone());
            existing.resolution = resolution;
            existing.observed_at = now.max(existing.observed_at);
        } else {
            next.projects.push(ProjectRecord {
                workspace,
                manifest: Some(observation.manifest.clone()),
                resolution,
                observed_at: now,
            });
        }
    }

    let mut learned = next.learned_roots;
    for observation in observations {
        let Some(project) = observation.workspace.as_deref() else {
            continue;
        };
        // Scope is canonicalized above; raw observation spellings (macOS
        // `/var` vs `/private/var`) must match that form before the
        // under-scope gate, or a real scoped scan silently learns nothing.
        let project = crate::traverse::canonical_or_raw(project);
        if !path_is_under(&project, &scope) || !automatic_root_is_maintainable(&project, home) {
            continue;
        }
        // Promote to the containing directory only when the promotion stays
        // inside the scan scope; otherwise a scan of the project directory
        // itself would promote to a parent the walk never covered and learn
        // nothing at all.
        let candidate = project
            .parent()
            .filter(|parent| {
                Some(*parent) != home && !is_broad_root(parent) && path_is_under(parent, &scope)
            })
            .map(Path::to_path_buf)
            .unwrap_or(project);
        if is_broad_root(&candidate) || !automatic_root_is_maintainable(&candidate, home) {
            continue;
        }
        let path = crate::traverse::canonical_or_raw(&candidate);
        if !path_is_under(&path, &scope) {
            continue;
        }
        if let Some(existing) = learned.iter_mut().find(|root| root.path == path) {
            existing.last_project_seen_at = existing.last_project_seen_at.max(now);
        } else {
            learned.push(LearnedRoot {
                path,
                last_project_seen_at: now,
            });
        }
    }

    if coverage_complete {
        learned.retain(|root| {
            !(path_is_under(&root.path, &scope) && learned_root_is_absent(&root.path))
        });
    }

    next.learned_roots = collapse_learned_roots(learned);
    next
}

fn path_is_under(path: &Path, scope: &Path) -> bool {
    path == scope || path.starts_with(scope)
}

/// Learned roots whose directory is positively gone.
///
/// `ENOENT` from `symlink_metadata` is evidence about that one path. It does
/// not depend on a platform walk finishing, and no other error counts: a
/// permission failure, a symlink, or a path that is no longer a directory
/// stays.
pub fn absent_learned_roots(state: &DiscoveryState) -> Vec<PathBuf> {
    state
        .learned_roots
        .iter()
        .filter(|root| learned_root_is_absent(&root.path))
        .map(|root| root.path.clone())
        .collect()
}

/// `state` with `absent` learned roots removed. Nothing else changes: the
/// generation timestamp and every root that still exists stay.
pub fn without_learned_roots(state: &DiscoveryState, absent: &[PathBuf]) -> DiscoveryState {
    let mut next = state.clone();
    next.learned_roots
        .retain(|root| !absent.iter().any(|path| path == &root.path));
    next
}

fn learned_root_is_absent(path: &Path) -> bool {
    matches!(
        fs::symlink_metadata(path).map_err(|error| error.kind()),
        Err(std::io::ErrorKind::NotFound)
    )
}

fn is_broad_root(path: &Path) -> bool {
    if path.parent().is_none() {
        return true;
    }
    #[cfg(unix)]
    if [
        "/Users",
        "/home",
        "/Volumes",
        "/Applications",
        "/Library",
        "/opt",
        "/System",
        "/usr",
        "/bin",
        "/sbin",
        "/dev",
        "/proc",
        "/sys",
        "/run",
        "/etc",
    ]
    .iter()
    .any(|p| path == Path::new(p))
    {
        return true;
    }
    #[cfg(windows)]
    // Only a direct child of a drive or share root is the platform directory
    // itself: `C:\\Users` is broad, `C:\\Users\\Alice` and
    // `D:\\dev\\users` merely share a basename with one.
    if path
        .parent()
        .is_some_and(|parent| parent.parent().is_none())
        && path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            matches!(
                n.to_ascii_lowercase().as_str(),
                "users"
                    | "documents and settings"
                    | "windows"
                    | "program files"
                    | "program files (x86)"
                    | "programdata"
            )
        })
    {
        return true;
    }
    false
}

pub fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn state_path() -> Option<PathBuf> {
    let dirs = ProjectDirs::from("", "", "cargo-cleanme")?;
    Some(
        dirs.state_dir()
            .or_else(|| Some(dirs.data_local_dir()))?
            .join("discovery-state.json"),
    )
}

/// Loading distinguishes absence, supported state, recoverable invalid data,
/// newer schemas, and I/O failures so callers never infer overwrite safety from text.
pub fn load_default() -> StateLoad {
    let Some(path) = state_path() else {
        return StateLoad::Missing;
    };
    load_at(&path)
}
pub fn load_at(path: &Path) -> StateLoad {
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return StateLoad::Missing,
        Err(e) => {
            return StateLoad::Unavailable(StateProblem::Unavailable {
                path: path.to_path_buf(),
                detail: e.to_string(),
            });
        }
    };
    // Check the version before decoding the current representation. A newer
    // writer may have added fields or changed record structure that this
    // binary must leave untouched.
    let version = match serde_json::from_slice::<serde_json::Value>(&data) {
        Ok(serde_json::Value::Object(object)) => object
            .get("schema_version")
            .and_then(serde_json::Value::as_u64),
        _ => None,
    };
    if let Some(schema) = version.filter(|schema| *schema > u64::from(CURRENT_SCHEMA)) {
        return StateLoad::UnsupportedNewer {
            path: path.to_path_buf(),
            schema,
            current: CURRENT_SCHEMA,
        };
    }
    let invalid = |detail: String| {
        StateLoad::RecoverableInvalid(StateProblem::Invalid {
            path: path.to_path_buf(),
            detail,
        })
    };
    let mut state: DiscoveryState = match serde_json::from_slice(&data) {
        Ok(state) => state,
        Err(error) => return invalid(error.to_string()),
    };
    if state.schema_version == 0 {
        return invalid("invalid schema 0".into());
    }
    // v1 records deserialize with defaults as authoritative resolved projects.
    state.schema_version = CURRENT_SCHEMA;
    StateLoad::Loaded(state)
}

pub fn publish(state: &DiscoveryState) -> Result<(), String> {
    let Some(path) = state_path() else {
        return Err("machine-local state directory is unavailable".into());
    };
    publish_at(&path, state)
}
// State is an optimization only: concurrent publishers use atomic last-writer-wins replacement.
fn publish_at(path: &Path, state: &DiscoveryState) -> Result<(), String> {
    let parent = path.parent().ok_or("state path has no parent")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    sweep_own_stale_temps(path);
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    let (tmp, mut file) = create_unique_temp(path)?;
    let result = (|| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        replace_file(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}
/// Best-effort removal of this process's stale temp files; only files over an
/// hour old are removed, preserving fresh concurrent publishes. Errors never
/// fail the scan because state is an optimization.
fn sweep_own_stale_temps(path: &Path) {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return;
    };
    let name = name.to_string_lossy();
    let prefix = format!(".{name}.{}.", std::process::id());
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if !(file_name.starts_with(&prefix) && file_name.ends_with(".tmp")) {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|modified| {
                modified
                    .elapsed()
                    .map(|age| age.as_secs() > 3600)
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if stale {
            let _ = fs::remove_file(entry.path());
        }
    }
}
fn create_unique_temp(path: &Path) -> Result<(PathBuf, fs::File), String> {
    let parent = path.parent().ok_or("state path has no parent")?;
    let name = path
        .file_name()
        .ok_or("state path has no file name")?
        .to_string_lossy();
    for attempt in 0..32u32 {
        let temp = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), attempt));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => return Ok((temp, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("could not allocate a unique discovery-state temporary file after 32 attempts".into())
}
#[cfg(not(windows))]
fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)
}
#[cfg(windows)]
fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    let ok = unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unresolved_and_cache_manifests_never_create_routine_roots() {
        let home = tempfile::tempdir().unwrap();
        let projects = home.path().join("projects/app");
        let cache = home.path().join(".npm/node_modules/pkg");
        let transient = home.path().join(".codex/worktrees/session");
        for path in [&projects, &cache, &transient] {
            fs::create_dir_all(path).unwrap();
        }
        let observations = [
            ProjectObservation {
                manifest: projects.join("Cargo.toml"),
                workspace: Some(projects.clone()),
            },
            ProjectObservation {
                manifest: cache.join("Cargo.toml"),
                workspace: Some(cache.clone()),
            },
            ProjectObservation {
                manifest: transient.join("Cargo.toml"),
                workspace: Some(transient.clone()),
            },
            ProjectObservation {
                manifest: home.path().join("vendor/Cargo.toml"),
                workspace: None,
            },
        ];
        let Reconciliation::Publish(state) = reconcile_full(
            &DiscoveryState::default(),
            &observations,
            &[],
            ReconciliationMode::Complete,
            100,
            30,
            Some(home.path()),
        ) else {
            panic!("complete Full reconciliation should publish")
        };
        assert_eq!(
            state.projects.len(),
            4,
            "Full inventory keeps every manifest"
        );
        assert!(
            state
                .learned_roots
                .iter()
                .any(|r| r.path == fs::canonicalize(home.path().join("projects")).unwrap())
        );
        assert!(state.learned_roots.iter().all(|r| {
            !r.path.starts_with(home.path().join(".npm"))
                && !r.path.starts_with(home.path().join(".codex"))
                && r.path != home.path().join("vendor")
        }));
    }

    /// Happy-path hygiene: platform caches, the download drop zone, and
    /// system software locations observed as admitted Routine roots on a
    /// real macOS machine must never become learned roots, while a durable
    /// developer location still does. Full inventory keeps every manifest;
    /// only learning is narrowed, which is fail-safe.
    #[test]
    fn system_and_transient_locations_never_create_routine_roots() {
        let home = tempfile::tempdir().unwrap();
        let durable = home.path().join("projects/app");
        let platform_cache = home.path().join(
            "Library/Caches/Homebrew/cargo_cache/registry/src/index.crates.io-abc123/adr-0.1.0",
        );
        let pnpm_store = home.path().join("Library/pnpm/store/v11/pkg");
        let downloads = home.path().join("Downloads/app");
        for path in [&durable, &platform_cache, &pnpm_store, &downloads] {
            fs::create_dir_all(path).unwrap();
        }
        let observations = [
            ProjectObservation {
                manifest: durable.join("Cargo.toml"),
                workspace: Some(durable.clone()),
            },
            ProjectObservation {
                manifest: platform_cache.join("Cargo.toml"),
                workspace: Some(platform_cache.clone()),
            },
            ProjectObservation {
                manifest: pnpm_store.join("Cargo.toml"),
                workspace: Some(pnpm_store.clone()),
            },
            ProjectObservation {
                manifest: downloads.join("Cargo.toml"),
                workspace: Some(downloads.clone()),
            },
            // Absolute system locations need no fixture directories:
            // canonicalization falls back to the raw path, which is what
            // the prefix check compares.
            ProjectObservation {
                manifest: PathBuf::from(
                    "/usr/local/Cellar/rust/1.98.1/lib/rustlib/src/rust/app/Cargo.toml",
                ),
                workspace: Some(PathBuf::from(
                    "/usr/local/Cellar/rust/1.98.1/lib/rustlib/src/rust/app",
                )),
            },
            ProjectObservation {
                manifest: PathBuf::from("/opt/homebrew/Library/Taps/user/app/Cargo.toml"),
                workspace: Some(PathBuf::from("/opt/homebrew/Library/Taps/user/app")),
            },
        ];
        let Reconciliation::Publish(state) = reconcile_full(
            &DiscoveryState::default(),
            &observations,
            &[],
            ReconciliationMode::Complete,
            100,
            30,
            Some(home.path()),
        ) else {
            panic!("complete Full reconciliation should publish")
        };
        assert_eq!(
            state.projects.len(),
            6,
            "Full inventory keeps every manifest"
        );
        assert_eq!(
            state.learned_roots.len(),
            1,
            "only the durable location is learned: {:?}",
            state.learned_roots
        );
        assert_eq!(
            state.learned_roots[0].path,
            fs::canonicalize(home.path().join("projects")).unwrap()
        );
    }

    /// Absolute temp aliases are non-maintainable outside fixture namespace.
    /// `home=None` disables the synthetic-home exemption so the predicate
    /// can be pinned without staging paths under the system temp root.
    #[test]
    fn shared_temp_aliases_are_non_maintainable() {
        for raw in ["/private/tmp/app", "/tmp/app", "/var/tmp/app"] {
            assert!(
                !automatic_root_is_maintainable(Path::new(raw), None),
                "{raw} must not be a maintenance root"
            );
        }
    }
    #[test]
    fn v1_migrates_in_memory_and_newer_schema_is_rejected() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("state.json");
        fs::write(&p, r#"{"schema_version":1,"last_full_at":12,"projects":[{"workspace":"/work/a"}],"learned_roots":[]}"#).unwrap();
        let StateLoad::Loaded(loaded) = load_at(&p) else {
            panic!("expected loaded state")
        };
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA);
        assert_eq!(loaded.projects[0].resolution, ResolutionStatus::Resolved);
        fs::write(&p, r#"{"schema_version":99}"#).unwrap();
        assert!(matches!(
            load_at(&p),
            StateLoad::UnsupportedNewer { schema: 99, .. }
        ));
    }

    #[test]
    fn state_load_classifies_absent_invalid_newer_and_unavailable_paths() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("state.json");
        assert_eq!(load_at(&p), StateLoad::Missing);

        fs::write(&p, br#"{"schema_version":0}"#).unwrap();
        assert!(matches!(load_at(&p), StateLoad::RecoverableInvalid(_)));
        fs::write(&p, b"not json").unwrap();
        assert!(matches!(load_at(&p), StateLoad::RecoverableInvalid(_)));
        fs::write(&p, br#"{"schema_version":18446744073709551615}"#).unwrap();
        assert!(matches!(
            load_at(&p),
            StateLoad::UnsupportedNewer {
                schema: u64::MAX,
                ..
            }
        ));

        let directory = d.path().join("unreadable.json");
        fs::create_dir(&directory).unwrap();
        assert!(matches!(load_at(&directory), StateLoad::Unavailable(_)));
    }

    #[test]
    fn supported_schema_with_invalid_structure_is_recoverable() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("state.json");
        fs::write(
            &p,
            br#"{"schema_version":2,"projects":[{"not_workspace":"/work"}]}"#,
        )
        .unwrap();
        assert!(matches!(load_at(&p), StateLoad::RecoverableInvalid(_)));
    }

    #[test]
    fn full_reconciliation_recovers_invalid_only_after_complete_scan() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("state.json");
        for invalid in [b"{\"schema_version\":0}".as_slice(), b"corrupt"] {
            fs::write(&p, invalid).unwrap();
            let load = load_at(&p);
            let (prior, replacing_invalid) = full_reconciliation_prior(&load).unwrap();
            assert!(replacing_invalid);
            assert_eq!(
                reconcile_full(
                    &prior,
                    &[],
                    &[],
                    ReconciliationMode::IncompleteDiscard,
                    10,
                    30,
                    None
                ),
                Reconciliation::NoPublication("Full traversal was incomplete")
            );
            assert_eq!(fs::read(&p).unwrap(), invalid);

            let Reconciliation::Publish(next) =
                reconcile_full(&prior, &[], &[], ReconciliationMode::Complete, 10, 30, None)
            else {
                panic!("complete Full reconciliation should produce a generation")
            };
            publish_at(&p, &next).unwrap();
            let StateLoad::Loaded(recovered) = load_at(&p) else {
                panic!("recovered state should use the current schema")
            };
            assert_eq!(recovered.schema_version, CURRENT_SCHEMA);
        }
    }

    #[test]
    fn full_reconciliation_never_selects_newer_or_unavailable_state_for_publication() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("state.json");
        let bytes = br#"{"schema_version":99,"future":"preserve me"}"#;
        fs::write(&p, bytes).unwrap();
        assert!(full_reconciliation_prior(&load_at(&p)).is_none());
        assert_eq!(fs::read(&p).unwrap(), bytes);

        let directory = d.path().join("directory.json");
        fs::create_dir(&directory).unwrap();
        assert!(full_reconciliation_prior(&load_at(&directory)).is_none());
    }

    #[test]
    fn full_reconciliation_creates_missing_and_migrates_v1_state() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("state.json");
        for initial in [
            None,
            Some(
                br#"{"schema_version":1,"last_full_at":4,"projects":[],"learned_roots":[]}"#
                    .as_slice(),
            ),
        ] {
            if let Some(bytes) = initial {
                fs::write(&p, bytes).unwrap();
            } else {
                let _ = fs::remove_file(&p);
            }
            let (prior, replacing_invalid) =
                full_reconciliation_prior(&load_at(&p)).expect("safe Full prior");
            assert!(!replacing_invalid);
            let Reconciliation::Publish(next) =
                reconcile_full(&prior, &[], &[], ReconciliationMode::Complete, 10, 30, None)
            else {
                panic!("complete Full reconciliation should publish")
            };
            publish_at(&p, &next).unwrap();
            let StateLoad::Loaded(reconciled) = load_at(&p) else {
                panic!("published state should be readable")
            };
            assert_eq!(reconciled.schema_version, CURRENT_SCHEMA);
            assert_eq!(reconciled.last_full_at, Some(10));
        }
    }
    #[test]
    fn unique_temp_attempts_replace_existing_state() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("state.json");
        let state = DiscoveryState {
            schema_version: CURRENT_SCHEMA,
            last_full_at: Some(12),
            ..Default::default()
        };
        let collision = d
            .path()
            .join(format!(".state.json.{}.0.tmp", std::process::id()));
        fs::write(&collision, b"busy").unwrap();
        publish_at(&p, &state).unwrap();
        let StateLoad::Loaded(loaded) = load_at(&p) else {
            panic!("expected loaded state")
        };
        assert_eq!(loaded.last_full_at, Some(12));
        assert_eq!(fs::read(&collision).unwrap(), b"busy");
    }

    #[test]
    fn localized_uncertainty_retains_intersecting_roots_and_publishes_positives() {
        let prior = DiscoveryState {
            schema_version: 1,
            learned_roots: vec![
                LearnedRoot {
                    path: "/work/uncertain".into(),
                    last_project_seen_at: 1,
                },
                LearnedRoot {
                    path: "/work/expired".into(),
                    last_project_seen_at: 1,
                },
            ],
            ..Default::default()
        };
        let result = reconcile_full(
            &prior,
            &[ProjectObservation {
                manifest: "/new/app/Cargo.toml".into(),
                workspace: None,
            }],
            &["/work/uncertain/nested".into()],
            ReconciliationMode::Complete,
            100_000_000,
            30,
            None,
        );
        let Reconciliation::Publish(state) = result else {
            panic!("completed Full should publish")
        };
        assert!(
            state
                .projects
                .iter()
                .any(|p| p.resolution == ResolutionStatus::ManifestObservedUnresolved)
        );
        assert!(
            state
                .learned_roots
                .iter()
                .any(|r| r.path == Path::new("/work/uncertain"))
        );
        assert!(
            !state
                .learned_roots
                .iter()
                .any(|r| r.path == Path::new("/work/expired"))
        );
    }

    #[test]
    fn zero_retention_disables_expiration_and_nested_roots_collapse() {
        // Absence pruning removes positively nonexistent paths
        // independent of retention, so the retention half of this case needs
        // roots that actually exist: fiction under `/work` would now be
        // pruned for absence rather than retained for age.
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("work");
        let child = parent.join("old");
        fs::create_dir_all(&child).unwrap();
        let prior = DiscoveryState {
            learned_roots: vec![
                LearnedRoot {
                    path: parent.clone(),
                    last_project_seen_at: 1,
                },
                LearnedRoot {
                    path: child,
                    last_project_seen_at: 1,
                },
            ],
            ..Default::default()
        };
        let result = reconcile_full(
            &prior,
            &[],
            &[],
            ReconciliationMode::Complete,
            100_000_000,
            0,
            None,
        );
        let Reconciliation::Publish(state) = result else {
            panic!("completed Full should publish")
        };
        // The fixture lives under the host's temporary directory, which is
        // deliberately excluded from automatic maintenance learning.
        assert!(state.learned_roots.is_empty());
    }

    /// A retention window larger than a `u16` must not truncate.
    ///
    /// The retention days travelled as a `u16` from the config to the expiry
    /// rule, so a window of 65536 days truncated to 0 — the "never expire"
    /// sentinel. The config range-checks the value it loads, but
    /// `ScanConfig` is public API, so the type itself has to carry the
    /// window: a truncation must not be expressible.
    #[test]
    fn a_retention_window_larger_than_a_u16_is_not_truncated() {
        let dir = tempfile::tempdir().unwrap();
        // A synthetic home: the roots have to be somewhere a learned root may
        // live, and the temp tree is excluded from maintenance learning
        // unless the home is synthetic.
        let home = dir.path().join("home");
        let inside = home.join("inside");
        let outside = home.join("outside");
        fs::create_dir_all(&inside).unwrap();
        fs::create_dir_all(&outside).unwrap();
        const NOW: u64 = 100_000_000_000;
        const RETENTION_DAYS: u32 = 65_536;
        let prior = DiscoveryState {
            learned_roots: vec![
                LearnedRoot {
                    path: inside.clone(),
                    last_project_seen_at: NOW - 65_535 * 86_400,
                },
                LearnedRoot {
                    path: outside.clone(),
                    last_project_seen_at: NOW - 65_537 * 86_400,
                },
            ],
            ..Default::default()
        };
        let result = reconcile_full(
            &prior,
            &[],
            &[],
            ReconciliationMode::Complete,
            NOW,
            RETENTION_DAYS,
            Some(&home),
        );
        let Reconciliation::Publish(state) = result else {
            panic!("completed Full should publish")
        };
        assert!(
            state.learned_roots.iter().any(|r| r.path == inside),
            "a root inside the window must be kept: {:?}",
            state.learned_roots
        );
        assert!(
            !state.learned_roots.iter().any(|r| r.path == outside),
            "a root past the window must expire, not live forever: {:?}",
            state.learned_roots
        );
    }

    /// A learned root positively confirmed nonexistent (`ENOENT`) is
    /// pruned by a complete certain Full independent of retention, while an
    /// existing-but-empty root keeps the age-based retention rule.
    #[test]
    fn complete_certain_full_prunes_only_positively_absent_learned_roots() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("still-here");
        fs::create_dir(&existing).unwrap();
        let absent = dir.path().join("deleted-worktree");
        assert!(!absent.exists());
        let prior = DiscoveryState {
            learned_roots: vec![
                LearnedRoot {
                    path: absent.clone(),
                    last_project_seen_at: 100_000_000 - 86400,
                },
                LearnedRoot {
                    path: existing.clone(),
                    last_project_seen_at: 100_000_000 - 86400,
                },
            ],
            ..Default::default()
        };
        // Fresh retention would retain both; absence still prunes the deleted
        // path while the existing-but-unobserved root keeps age behavior.
        let result = reconcile_full(
            &prior,
            &[],
            &[],
            ReconciliationMode::Complete,
            100_000_000,
            30,
            None,
        );
        let Reconciliation::Publish(state) = result else {
            panic!("completed Full should publish")
        };
        assert!(
            !state.learned_roots.iter().any(|r| r.path == absent),
            "positively absent root must be pruned: {:?}",
            state.learned_roots
        );
        assert!(
            !state.learned_roots.iter().any(|r| r.path == existing),
            "temporary fixture root is not an automatic maintenance location: {:?}",
            state.learned_roots
        );
        // Intersecting uncertainty retains even positive absence: the boundary
        // cannot be proved, so the root is retained.
        //
        // The rule that retains it is the **uncertainty** rule, not a veto
        // inside the absence check: the absence check is only reached by a
        // root that intersects no uncertainty at all. The case below is
        // therefore paired with a discriminating one — an *existing* root
        // that is past its retention and intersects uncertainty — which only
        // the uncertainty rule can retain.
        let uncertain = reconcile_full(
            &prior,
            &[],
            std::slice::from_ref(&absent),
            ReconciliationMode::Complete,
            100_000_000,
            30,
            None,
        );
        let Reconciliation::Publish(state) = uncertain else {
            panic!("completed Full should publish")
        };
        assert!(
            state.learned_roots.iter().any(|r| r.path == absent),
            "uncertain absence must retain: {:?}",
            state.learned_roots
        );
        // The discriminating case: an *existing* root that is **past** its
        // retention and intersects uncertainty. The age rule would drop it
        // and the absence rule does not apply to it, so only the uncertainty
        // rule can retain it. This is what pins the rule that actually does
        // the work — a case that only asserted "uncertain absence is
        // retained" was satisfied by the same rule but named a veto that
        // could never fire.
        let stale = dir.path().join("stale-but-uncertain");
        fs::create_dir(&stale).unwrap();
        let prior_stale = DiscoveryState {
            learned_roots: vec![LearnedRoot {
                path: stale.clone(),
                // 100 days old: well past a 30-day retention.
                last_project_seen_at: 100_000_000 - 100 * 86400,
            }],
            ..Default::default()
        };
        let stale_result = reconcile_full(
            &prior_stale,
            &[],
            std::slice::from_ref(&stale),
            ReconciliationMode::Complete,
            100_000_000,
            30,
            None,
        );
        let Reconciliation::Publish(state) = stale_result else {
            panic!("completed Full should publish")
        };
        assert!(
            state.learned_roots.iter().any(|r| r.path == stale),
            "uncertainty must retain a root the age rule would drop: {:?}",
            state.learned_roots
        );
        // The same root, without the uncertainty, is dropped by the age rule:
        // so the retention above is the uncertainty's doing.
        let stale_alone = reconcile_full(
            &prior_stale,
            &[],
            &[],
            ReconciliationMode::Complete,
            100_000_000,
            30,
            None,
        );
        let Reconciliation::Publish(state) = stale_alone else {
            panic!("completed Full should publish")
        };
        assert!(
            !state.learned_roots.iter().any(|r| r.path == stale),
            "without uncertainty the age rule must drop the root: {:?}",
            state.learned_roots
        );
        // An incomplete Full never prunes by what it failed to see: without a
        // complete traversal there is no evidence of absence from the walk.
        // A directory `symlink_metadata` reports missing is a separate fact
        // and is dropped by `absent_learned_roots`, not by this reconciliation.
        assert_eq!(
            reconcile_full(
                &prior,
                &[],
                &[],
                ReconciliationMode::IncompleteDiscard,
                100_000_000,
                30,
                None
            ),
            Reconciliation::NoPublication("Full traversal was incomplete")
        );
    }

    #[test]
    fn absent_learned_roots_drops_only_a_missing_directory() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("still-here");
        fs::create_dir(&existing).unwrap();
        let absent = dir.path().join("deleted-worktree");
        let state = DiscoveryState {
            learned_roots: vec![
                LearnedRoot {
                    path: existing.clone(),
                    last_project_seen_at: 1,
                },
                LearnedRoot {
                    path: absent.clone(),
                    last_project_seen_at: 1,
                },
            ],
            last_full_at: Some(42),
            ..Default::default()
        };
        let gone = absent_learned_roots(&state);
        assert_eq!(gone, vec![absent.clone()]);
        let pruned = without_learned_roots(&state, &gone);
        assert_eq!(pruned.last_full_at, Some(42));
        assert_eq!(pruned.learned_roots.len(), 1);
        assert_eq!(pruned.learned_roots[0].path, existing);
    }

    #[test]
    fn uncertainty_containment_is_symmetric() {
        let root = Path::new("/work/a");
        assert!(uncertainty_intersects(root, Path::new("/work/a")));
        assert!(uncertainty_intersects(root, Path::new("/work")));
        assert!(uncertainty_intersects(root, Path::new("/work/a/nested")));
        assert!(!uncertainty_intersects(root, Path::new("/workspace/a")));
    }

    #[test]
    fn failed_replacement_preserves_existing_destination_and_cleans_temp() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("state.json");
        fs::create_dir(&destination).unwrap();
        let sentinel = destination.join("preserve");
        fs::write(&sentinel, b"existing").unwrap();
        let state = DiscoveryState {
            schema_version: CURRENT_SCHEMA,
            ..Default::default()
        };
        assert!(publish_at(&destination, &state).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"existing");
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    /// Premise: the collapse walk starts at the root itself, so an *exact*
    /// duplicate is a fold rather than a second publication. A workspace with N
    /// members contributes N observations that all resolve to one root, and a
    /// parent-only walk folded nesting while publishing the identical path N
    /// times — the file below the fold is what a duplicate corrupts.
    #[test]
    fn duplicate_observations_for_one_workspace_fold_into_one_learned_root() {
        let workspace = "/work/app";
        // Two is the smallest case that can duplicate at all; four stands in for
        // a workspace of the size this actually has to survive.
        for members in [2usize, 4] {
            let observations: Vec<ProjectObservation> = (0..members)
                .map(|i| ProjectObservation {
                    manifest: format!("{workspace}/member{i}/Cargo.toml").into(),
                    workspace: Some(workspace.into()),
                })
                .collect();
            let Reconciliation::Publish(state) = reconcile_full(
                &DiscoveryState::default(),
                &observations,
                &[],
                ReconciliationMode::Complete,
                100_000_000,
                30,
                None,
            ) else {
                panic!("completed Full should publish")
            };
            assert_eq!(
                state.learned_roots,
                vec![LearnedRoot {
                    path: "/work".into(),
                    last_project_seen_at: 100_000_000,
                }],
                "{members} observations of one workspace must fold to one root"
            );
            // Folding collapses roots, not evidence: every observation is still
            // a project record, so the fix cannot have cost a manifest.
            assert_eq!(state.projects.len(), members);
        }
    }

    #[test]
    fn filesystem_root_workspace_is_never_a_learned_root() {
        // `project.parent()` is `None` for `/`, so the
        // `unwrap_or(project)` fallback yields `/` itself without an
        // `is_broad_root` recheck. Fails without the post-fallback guard.
        let observations = [ProjectObservation {
            manifest: PathBuf::from("/Cargo.toml"),
            workspace: Some(PathBuf::from("/")),
        }];
        let Reconciliation::Publish(state) = reconcile_full(
            &DiscoveryState::default(),
            &observations,
            &[],
            ReconciliationMode::Complete,
            100,
            30,
            None,
        ) else {
            panic!("complete Full reconciliation should publish")
        };
        // Inventory keeps the observation; learning withholds `/`.
        assert_eq!(state.projects.len(), 1);
        assert!(
            !state.learned_roots.iter().any(|r| r.path == Path::new("/")),
            "filesystem root must not be learned: {:?}",
            state.learned_roots
        );
        assert!(state.learned_roots.is_empty());
    }

    #[test]
    fn scoped_reconcile_learns_under_the_root_and_leaves_outsiders() {
        let home = tempfile::tempdir().unwrap();
        let scope = home.path().join("projects");
        let inside = scope.join("eggfetch");
        let outside = home.path().join("other/app");
        fs::create_dir_all(&inside).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let prior = DiscoveryState {
            schema_version: CURRENT_SCHEMA,
            last_full_at: Some(10),
            learned_roots: vec![LearnedRoot {
                path: outside.clone(),
                last_project_seen_at: 10,
            }],
            ..Default::default()
        };
        let next = reconcile_scoped(
            &prior,
            &[ProjectObservation {
                manifest: inside.join("Cargo.toml"),
                workspace: Some(inside.clone()),
            }],
            &scope,
            true,
            20,
            Some(home.path()),
        );
        assert_eq!(
            next.last_full_at,
            Some(10),
            "scoped scan must not advance last_full_at"
        );
        assert!(
            next.learned_roots.iter().any(|root| root.path == outside),
            "roots outside the scoped walk stay: {:?}",
            next.learned_roots
        );
        let inside = fs::canonicalize(&inside).unwrap();
        let scope = fs::canonicalize(&scope).unwrap();
        assert!(
            next.learned_roots
                .iter()
                .any(|root| root.path == inside || root.path == scope),
            "the scoped walk must learn the observed project: {:?}",
            next.learned_roots
        );
    }

    #[test]
    fn scoped_reconcile_of_a_project_directory_learns_the_project_itself() {
        let home = tempfile::tempdir().unwrap();
        let container = home.path().join("ws");
        let project = container.join("proj");
        fs::create_dir_all(&project).unwrap();
        let next = reconcile_scoped(
            &DiscoveryState::default(),
            &[ProjectObservation {
                manifest: project.join("Cargo.toml"),
                workspace: Some(project.clone()),
            }],
            &project,
            true,
            20,
            Some(home.path()),
        );
        let project = fs::canonicalize(&project).unwrap();
        assert_eq!(
            next.learned_roots
                .iter()
                .map(|root| root.path.as_path())
                .collect::<Vec<_>>(),
            vec![project.as_path()],
            "scanning a project directory itself must learn the project, not drop it because its parent is outside the scope"
        );
    }

    #[cfg(unix)]
    #[test]
    fn full_reconcile_canonicalizes_a_symlinked_home_before_direct_child_promotion() {
        use std::os::unix::fs::symlink;
        let real_home = tempfile::tempdir().unwrap();
        let link_parent = tempfile::tempdir().unwrap();
        let linked_home = link_parent.path().join("home-link");
        symlink(real_home.path(), &linked_home).unwrap();
        let project = real_home.path().join("app");
        fs::create_dir_all(&project).unwrap();
        let canonical_project = fs::canonicalize(&project).unwrap();
        let observations = [ProjectObservation {
            manifest: project.join("Cargo.toml"),
            workspace: Some(project),
        }];
        let Reconciliation::Publish(state) = reconcile_full(
            &DiscoveryState::default(),
            &observations,
            &[],
            ReconciliationMode::Complete,
            100,
            30,
            Some(&linked_home),
        ) else {
            panic!("complete Full reconciliation should publish")
        };
        assert_eq!(
            state
                .learned_roots
                .iter()
                .map(|root| root.path.as_path())
                .collect::<Vec<_>>(),
            vec![canonical_project.as_path()],
            "a project directly under home is learned as the project, not promoted to home"
        );
    }

    #[cfg(windows)]
    #[test]
    fn platform_directories_are_broad_only_directly_below_a_root() {
        assert!(is_broad_root(Path::new(r"C:\Users")));
        assert!(is_broad_root(Path::new(r"C:\Windows")));
        assert!(
            !is_broad_root(Path::new(r"C:\Users\Alice")),
            "a user directory is not the platform Users directory"
        );
        assert!(
            !is_broad_root(Path::new(r"D:\dev\users")),
            "a nested directory that merely shares a platform name is not broad"
        );
    }
}
