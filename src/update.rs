//! Bounded self-update.
//!
//! cargo-cleanme owns *policy*: which release is acceptable, which host this
//! is, whether this installation may be updated at all, and what the candidate
//! must say about itself. Eggup owns acquisition, digest binding, bounded
//! execution, ownership revalidation, staging, and rollback.
//! Nothing here re-implements a checksum, a retry, a staging directory, a lock,
//! or a rollback. Adding a second copy of any of those is the failure mode this
//! module exists to avoid.
//!
//! Input is the exact release tag, contracted asset, and its `.sha256` sidecar.
//! Each target is a direct artifact; a real release workflow run must prove the
//! staged asset and consumed input agree.
//!
//! `eggup-eggfetch` is the only production transport.
//! The stack stays pinned to its qualified version; a newer unqualified stack
//! stalled Windows dry-run, with unknown cause. Curl is unqualified here;
//! embedded TLS cost is measured, not assumed. Switching transports requires
//! end-to-end qualification.
//! Requests went
//! out as `curl/x.y`, which crates.io rejected. The first live release smoke
//! found this; the fixture suite never talks to the registry.
//! pin is a remedy and not a diagnosis. The curl path has not been qualified
//! for this application.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eggup_acquisition::{
    AcquisitionError, AcquisitionRequest, AcquisitionTransport, CancelFlag, FetchLimits,
    FetchOutcome,
};
use eggup_core::{
    AbsentPolicy, ArtifactMember, ArtifactSet, CandidateValidator, CommitOwnership,
    ExactIdentityValidator, InstallPlan, IntegrityRequirement, MemberId, Ownership,
    OwnershipVerifier, PermissionsIntent, PreparedTransaction, ProductId, ReleaseId,
    Sha256Manifest, TransactionDisposition, TransactionReceipt, VerifiedTransaction,
};

use crate::error::AppError;

/// Published triples, in the contract's canonical order.
///
/// This is a compile-time copy of `release/eggpack/distribution.toml`, not an
/// independent schema. `scripts/check-release-contract.py` fails the build if
/// the two ever disagree, because a divergent copy here would produce URLs that
/// the release does not serve.
const PUBLISHED_TARGETS: &[(&str, &str)] = &[
    ("aarch64-apple-darwin", "cargo-cleanme-aarch64-apple-darwin"),
    (
        "aarch64-unknown-linux-gnu",
        "cargo-cleanme-aarch64-unknown-linux-gnu",
    ),
    ("x86_64-apple-darwin", "cargo-cleanme-x86_64-apple-darwin"),
    (
        "x86_64-pc-windows-msvc",
        "cargo-cleanme-x86_64-pc-windows-msvc.exe",
    ),
    (
        "x86_64-unknown-linux-gnu",
        "cargo-cleanme-x86_64-unknown-linux-gnu",
    ),
];

/// The crate whose published version is the release version authority.
const PRODUCT: &str = "cargo-cleanme";

/// Exact byte ceiling for the crates.io metadata document.
///
/// The real document is a few kilobytes. 1 MiB is generous while still making
/// the fetch finitely bounded, which is the point.
const MAX_METADATA_BYTES: usize = 1024 * 1024;

/// Exact byte ceiling for one release artifact.
const MAX_ARTIFACT_BYTES: u64 = 128 * 1024 * 1024;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(120);

/// The exact identity string a release candidate must print.
fn expected_identity(version: &str) -> String {
    format!("{PRODUCT} {version}\n")
}

// ---------------------------------------------------------------- host mapping

/// The contracted triple for the host this binary is running on, if published.
///
/// Mirrors the mapping in `packaging/install.sh` and `packaging/install.ps1`.
/// A host with no published artifact is a `CargoInstallOnly` provenance state,
/// not an error: the wrapper can still say so accurately.
pub fn host_target() -> Option<&'static str> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Some("x86_64-unknown-linux-gnu")
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        Some("aarch64-unknown-linux-gnu")
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Some("x86_64-apple-darwin")
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some("aarch64-apple-darwin")
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some("x86_64-pc-windows-msvc")
    }
    // Any other host is a `CargoInstallOnlyHost` provenance state, not an error.
}

/// The contracted asset name for a published triple.
pub fn asset_for_target(triple: &str) -> Option<&'static str> {
    PUBLISHED_TARGETS
        .iter()
        .find(|(t, _)| *t == triple)
        .map(|(_, asset)| *asset)
}

// -------------------------------------------------------------- release URLs

fn crates_io_metadata_url() -> String {
    format!("https://crates.io/api/v1/crates/{PRODUCT}")
}

fn release_asset_url(tag: &str, asset: &str) -> String {
    format!("https://github.com/dbowm91/{PRODUCT}/releases/download/{tag}/{asset}")
}

// ------------------------------------------------------------------ outcomes

/// Why this installation cannot be updated, in terms a user can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provenance {
    /// The running executable is positively listed in a Cargo installation
    /// root's package metadata. Cargo owns this file and its bookkeeping;
    /// replacing it here would leave `cargo install --list` and uninstall
    /// lying. The correct command is printed instead.
    CargoManaged {
        /// The `bin` directory the running executable lives in.
        bin_root: PathBuf,
        /// Cargo install root, if not Cargo home; pass --root DIR so updates
        /// target the same installation.
        install_root: Option<PathBuf>,
        version: String,
    },
    /// The running executable is not Cargo-managed and is positively identified
    /// by its exact digest, which is revalidated under Eggup's mutation lock
    /// immediately before replacement.
    VerifiableSelfManaged { digest: [u8; 32] },
    /// This host has no published artifact, so there is nothing to update to.
    CargoInstallOnlyHost { triple_hint: String },
    /// The running executable could not be positively identified, so
    /// replacement cannot be proven safe.
    UnprovableOwnership { detail: String },
}

/// Quote a Windows path argument for copy/paste when it contains shell
/// metacharacters or whitespace. A trailing run of backslashes is doubled
/// before the closing quote: Windows argv parsing treats a backslash before a
/// quote as an escape, so an unescaped trailing backslash would swallow the
/// closing quote.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_quoted_path(text: &str) -> String {
    let trailing = text.len() - text.trim_end_matches('\\').len();
    let mut quoted = String::with_capacity(text.len() + trailing + 2);
    quoted.push('"');
    quoted.push_str(text);
    quoted.push_str(&"\\".repeat(trailing));
    quoted.push('"');
    quoted
}

impl Provenance {
    /// A short, stable, machine-readable code for JSON output.
    pub fn code(&self) -> &'static str {
        match self {
            Provenance::CargoManaged { .. } => "cargo_managed",
            Provenance::VerifiableSelfManaged { .. } => "self_managed",
            Provenance::CargoInstallOnlyHost { .. } => "cargo_install_only_host",
            Provenance::UnprovableOwnership { .. } => "unprovable_ownership",
        }
    }

    /// Quote a path for a copy/paste manager command when it would otherwise be
    /// split or expanded by the shell. Paths with no special characters keep
    /// their exact spelling.
    fn shell_quoted_path(path: &Path) -> String {
        let text = path.display().to_string();
        #[cfg(windows)]
        {
            // A Windows file name cannot contain a double quote, so quoting the
            // whole path is sufficient once trailing backslashes are doubled.
            if text.chars().any(|c| {
                c.is_whitespace() || matches!(c, '&' | '|' | '<' | '>' | '^' | '%' | '(' | ')')
            }) {
                windows_quoted_path(&text)
            } else {
                text
            }
        }
        #[cfg(not(windows))]
        {
            let safe = |c: char| {
                c.is_ascii_alphanumeric()
                    || matches!(c, '/' | '.' | '_' | '-' | '+' | ':' | '@' | '%' | ',' | '=')
            };
            if !text.is_empty() && text.chars().all(safe) {
                text
            } else {
                format!("'{}'", text.replace('\'', "'\\''"))
            }
        }
    }

    /// The exact command the user should run instead, when there is one.
    pub fn remediation(&self) -> Option<String> {
        match self {
            Provenance::CargoManaged { install_root, .. } => {
                // The command has to update *this* binary. A Cargo-home
                // installation is the plain manager command; a `--root DIR`
                // installation needs the same `--root DIR`, or the new binary
                // lands in a different directory and the one the operator is
                // running stays at the old version.
                Some(match install_root {
                    Some(root) => format!(
                        "cargo install {PRODUCT} --locked --force --root {}",
                        Self::shell_quoted_path(root)
                    ),
                    None => format!("cargo install {PRODUCT} --locked --force"),
                })
            }
            Provenance::CargoInstallOnlyHost { .. } => {
                Some(format!("cargo install {PRODUCT} --locked"))
            }
            Provenance::UnprovableOwnership { .. } => Some(format!(
                "Reinstall with the published installer, then retry: \
                 https://github.com/dbowm91/{PRODUCT}"
            )),
            Provenance::VerifiableSelfManaged { .. } => None,
        }
    }
}

/// A verifier that proves ownership of the live destination by exact prior
/// SHA-256 content.
///
/// This is the whole ownership proof for a self-update: the file being replaced
/// must hash to the digest observed before the transaction began, re-read by
/// Eggup under the mutation lock. It never trusts the file name, the `PATH`
/// order, or the directory it lives in.
#[derive(Debug, Clone)]
struct LiveDigestVerifier {
    expected: HashMap<MemberId, [u8; 32]>,
}

impl OwnershipVerifier for LiveDigestVerifier {
    fn verify(&self, _member: &MemberId, destination: &Path) -> Ownership {
        let Some(expected) = self.expected.get(_member) else {
            return Ownership::Unknown;
        };
        match std::fs::symlink_metadata(destination) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ownership::Absent,
            Err(_) => Ownership::Unknown,
            Ok(meta) if meta.file_type().is_symlink() => Ownership::Foreign,
            Ok(meta) if !meta.is_file() => Ownership::Foreign,
            Ok(_) => match eggup_core::hash_file(destination) {
                Ok(actual) if &actual == expected => Ownership::Owned,
                Ok(_) => Ownership::Foreign,
                Err(_) => Ownership::Unknown,
            },
        }
    }
}

// ----------------------------------------------------------------- plan input

/// The resolved update input for one run.
#[derive(Debug, Clone)]
pub struct UpdatePlan {
    pub from_version: String,
    pub to_version: String,
    pub target: String,
    pub asset: String,
    pub tag: String,
    pub provenance: Provenance,
}

/// Where the run stopped, in a form that is stable enough to reason about.
#[derive(Debug)]
pub enum UpdateError {
    /// The chosen production transport is unavailable. The manager command is
    /// printed rather than silently switching transports.
    TransportUnavailable { detail: String },
    /// crates.io did not report a usable stable version.
    NoPublishedStableVersion { detail: String },
    /// The **running** build's version is not a plain release, so it cannot be
    /// ordered against the published one.
    /// cannot say whether the published release is newer. This is a property
    /// of the running build, not the registry.
    RunningVersionNotOrderable { running: String, published: String },
    /// The published stable version is not newer than the running one.
    AlreadyCurrent { current: String, published: String },
    /// The published stable version is *older* than the running one.
    ///
    /// This happens when the running binary is a locally bumped or development
    /// build. Replacing it with the older published release would be a
    /// downgrade, which `update` must never perform. The registry is the
    /// version authority for *releases*, not for a build that was never
    /// published.
    NewerThanPublished { current: String, published: String },
    /// The acquisition itself failed for a non-absence reason.
    Acquisition { stage: String, detail: String },
    /// The `.sha256` sidecar was absent, malformed, or did not describe the
    /// asset.
    ReleaseEvidence { detail: String },
    /// Eggup refused preparation, integrity, validation, or commit.
    Transaction { detail: String },
    /// The transaction did not reach a clean `Committed` receipt.
    /// A receipt whose disposition is not `Committed` means the transaction
    /// did not commit: old members were restored and verified (`RolledBack`), or
    /// live state could not be restored (`RecoveryRequired`). In that case,
    /// `recovery_path` names the retained backup of the prior
    /// working binary — and `rollback_failure` carries the distinct
    /// recovery-phase failure when restoration itself failed.
    Receipt {
        disposition: &'static str,
        detail: String,
        recovery_path: Option<PathBuf>,
        rollback_failure: Option<String>,
    },
    /// This installation may not be updated by this tool.
    Provenance { provenance: Provenance },
    /// The registry publishes no contracted release asset for this host's
    /// platform/architecture pair, so there is nothing this tool could install.
    HostUnsupported { detail: String },
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpdateError::TransportUnavailable { detail } => {
                write!(f, "the update transport is unavailable: {detail}")
            }
            UpdateError::RunningVersionNotOrderable { running, published } => {
                write!(
                    f,
                    "the running build {running:?} is not a plain release version, so it cannot be ordered against the published {published:?}"
                )
            }
            UpdateError::NoPublishedStableVersion { detail } => {
                write!(
                    f,
                    "the registry reported no usable stable version: {detail}"
                )
            }
            UpdateError::AlreadyCurrent { current, published } => {
                write!(
                    f,
                    "already at the latest stable version ({current}; published is {published})"
                )
            }
            UpdateError::NewerThanPublished { current, published } => {
                write!(
                    f,
                    "this build ({current}) is newer than the published release \
                     ({published}); refusing to downgrade it"
                )
            }
            UpdateError::Acquisition { stage, detail } => {
                write!(f, "could not {stage}: {detail}")
            }
            UpdateError::ReleaseEvidence { detail } => {
                write!(f, "release integrity evidence is unusable: {detail}")
            }
            UpdateError::Transaction { detail } => {
                write!(f, "the update transaction failed: {detail}")
            }
            UpdateError::Receipt {
                disposition,
                detail,
                recovery_path,
                rollback_failure,
            } => {
                write!(
                    f,
                    "the update did not commit cleanly ({disposition}): {detail}"
                )?;
                if let Some(path) = recovery_path {
                    write!(f, "; the retained backup is at {}", path.display())?;
                }
                if let Some(rollback) = rollback_failure {
                    write!(f, "; the rollback itself failed: {rollback}")?;
                }
                Ok(())
            }
            UpdateError::Provenance { provenance } => {
                write!(
                    f,
                    "this installation cannot be updated by {PRODUCT} update ({})",
                    provenance.code()
                )
            }
            UpdateError::HostUnsupported { detail } => {
                write!(
                    f,
                    "this host has no published cargo-cleanme binary: {detail}"
                )
            }
        }
    }
}

impl std::error::Error for UpdateError {}

impl From<UpdateError> for AppError {
    fn from(value: UpdateError) -> Self {
        match value {
            // A refused update is a user-actionable condition, not a crash.
            UpdateError::Provenance { provenance } => {
                AppError::Provenance(remediation_text(&provenance))
            }
            other => AppError::Update(other.to_string()),
        }
    }
}

fn remediation_text(provenance: &Provenance) -> String {
    match provenance.remediation() {
        Some(command) => format!(
            "{} is {}; run this instead:\n  {command}",
            PRODUCT,
            provenance.code()
        ),
        None => format!("{PRODUCT} is {}", provenance.code()),
    }
}

// ------------------------------------------------------------------ discovery

/// Classify the running installation without consulting a package manager's
/// opinion beyond the recorded metadata it owns.
///
/// Cargo's own `~/.cargo/.crates.toml` is read when present: it is the
/// authoritative record of what Cargo installed and owns. Nothing is inferred
/// from `PATH` order or the executable's base name.
pub fn classify_provenance(current_exe: &Path) -> Provenance {
    classify_provenance_in(current_exe, default_cargo_home())
}

/// Resolve a Cargo home from the configured variable, the platform home, and
/// the process working directory.
///
/// A relative `CARGO_HOME` is resolved against the cwd, as Cargo resolves it.
/// When no configured value exists, the platform base home supplies
/// `.cargo`, so the detection works on Windows and other platforms where
/// `HOME` is not the native variable.
fn cargo_home_with(
    configured: Option<PathBuf>,
    base_home: Option<PathBuf>,
    cwd: Option<PathBuf>,
) -> Option<PathBuf> {
    match configured {
        Some(path) if path.is_absolute() => Some(path),
        Some(path) => cwd.map(|cwd| cwd.join(path)),
        None => base_home.map(|home| home.join(".cargo")),
    }
}

/// The Cargo home this process would use, or `None` if it cannot be determined.
fn default_cargo_home() -> Option<PathBuf> {
    cargo_home_with(
        std::env::var_os("CARGO_HOME").map(PathBuf::from),
        directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()),
        std::env::current_dir().ok(),
    )
}

/// The classification itself, with the Cargo home supplied explicitly.
///
/// Taking the home as a parameter rather than reading it from the environment
/// is what makes Cargo-managed detection testable at all: `set_var` is unsafe
/// in edition 2024, and a test that mutated global state to check a pure
/// decision would be both unsound and order-dependent.
pub fn classify_provenance_in(current_exe: &Path, cargo_home: Option<PathBuf>) -> Provenance {
    let Some(target) = host_target() else {
        return Provenance::CargoInstallOnlyHost {
            triple_hint: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        };
    };
    let _ = target;

    // A non-UTF-8 file name becomes `""` in `binary_name` and can never match
    // a UTF-8 `.crates.toml` record. Short-circuit here so the ancestor loop
    // below cannot read the resulting non-match as "Cargo records nothing" and
    // fall through to hashing.
    if binary_name(current_exe).is_empty() {
        return Provenance::UnprovableOwnership {
            detail: format!(
                "the running executable {} has a non-UTF-8 file name no Cargo record can name",
                current_exe.display()
            ),
        };
    }
    // A symlinked executable hashes through the link but commit refuses it
    // (`LiveDigestVerifier` maps symlink to `Foreign`). Classify upfront as
    // unprovable rather than reporting a late `self_managed` that commit would
    // refuse.
    if std::fs::symlink_metadata(current_exe).is_ok_and(|m| m.file_type().is_symlink()) {
        return Provenance::UnprovableOwnership {
            detail: format!(
                "the running executable {} is a symlink, so its ownership cannot be proven",
                current_exe.display()
            ),
        };
    }

    // An explicitly supplied Cargo home is authoritative when the executable
    // really is inside it. Being in a Cargo root that records nothing about
    // this package is itself a reason to refuse, not a reason to adopt the
    // file: the whole premise of `CargoManaged` is that Cargo's bookkeeping
    // must not be made to lie.
    if let Some(home) = cargo_home.as_deref() {
        let bin_root = home.join("bin");
        let live_parent = current_exe.parent().map(crate::traverse::canonical_or_raw);
        let actual_bin_root = crate::traverse::canonical_or_raw(&bin_root);
        if live_parent.as_deref() == Some(actual_bin_root.as_path()) {
            return match read_cargo_record(home, PRODUCT, binary_name(current_exe)) {
                CargoRecord::Recorded { version } => Provenance::CargoManaged {
                    bin_root,
                    // The Cargo home's own `bin`: the plain manager command
                    // installs back into it.
                    install_root: None,
                    version,
                },
                CargoRecord::DoesNotClaim { reason } => Provenance::UnprovableOwnership {
                    detail: format!(
                        "{} is inside the Cargo bin root {} but {reason}",
                        current_exe.display(),
                        bin_root.display()
                    ),
                },
                // Both of these are uncertainty, and neither may fall through
                // to the self-managed path. A Cargo home whose `bin` holds this
                // executable is manager-sensitive by construction: if the
                // record that would settle ownership cannot be read, the only
                // honest answer is that ownership is unproven.
                CargoRecord::Absent => Provenance::UnprovableOwnership {
                    detail: format!(
                        "{} is inside the Cargo bin root {} but Cargo has no record file there",
                        current_exe.display(),
                        bin_root.display()
                    ),
                },
                CargoRecord::Uninterpretable { detail } => Provenance::UnprovableOwnership {
                    detail: format!(
                        "{} is inside the Cargo bin root {} and {detail}",
                        current_exe.display(),
                        bin_root.display()
                    ),
                },
            };
        }
    }

    // Otherwise look for a Cargo root anywhere above the executable. This is the
    // cargo install --root DIR shape, which every hermetic install,
    // script, CI job, and container image uses -- and where the process
    // `CARGO_HOME` is frequently *not* where the running binary came from.
    // Two states are distinguished, and the difference is the whole point:
    // No record is no evidence, so continue searching and preserve self-managed
    // installs. An uninterpretable record is positive evidence of a Cargo root:
    // refuse rather than risk replacing its binary.
    for root in cargo_roots_above(current_exe) {
        match read_cargo_record(&root, PRODUCT, binary_name(current_exe)) {
            CargoRecord::Recorded { version } => {
                return Provenance::CargoManaged {
                    bin_root: root.join("bin"),
                    // The `--root DIR` this installation used: the manager
                    // command has to carry it, or it installs somewhere else.
                    install_root: Some(root.clone()),
                    version,
                };
            }
            CargoRecord::DoesNotClaim { .. } | CargoRecord::Absent => continue,
            CargoRecord::Uninterpretable { detail } => {
                return Provenance::UnprovableOwnership {
                    detail: format!(
                        "{} sits under the Cargo root {} and {detail}",
                        current_exe.display(),
                        root.display()
                    ),
                };
            }
        }
    }

    match eggup_core::hash_file(current_exe) {
        Ok(digest) => Provenance::VerifiableSelfManaged { digest },
        Err(error) => Provenance::UnprovableOwnership {
            detail: format!(
                "the running executable {} could not be hashed: {error}",
                current_exe.display()
            ),
        },
    }
}

/// Maximum ancestor depth searched for a Cargo installation root.
///
/// Cargo installs to ROOT/bin/<exe> and records ownership in
/// ROOT/.crates.toml; nested containers and test harnesses need a bounded
/// search. Under-detection could replace a Cargo-owned binary; false positives
/// only refuse with the manager command. Positive Cargo metadata, not an
/// ancestor named bin, identifies a root.
/// What changed is not the bound but the *marker* --
/// a candidate root now needs positive Cargo metadata.
const CARGO_ROOT_SEARCH_DEPTH: usize = 4;

/// Return the executable name as UTF-8 for matching Cargo's record. A non-UTF-8
/// file name becomes the empty string, a deliberate
/// downgrade rather than an accident: a `.crates.toml` value can only ever hold
/// UTF-8, so such a name cannot match. In a Cargo root, it remains unprovable,
/// not absent.
fn binary_name(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

/// Cargo installation roots that could own `path`, nearest first.
///
/// Cargo writes `ROOT/bin/<exe>` plus `ROOT/.crates.toml`, so each candidate is
/// the parent of some ancestor `bin` directory. This is a *location* test only;
/// it never grants ownership, and the caller still has to read the root's record.
fn cargo_roots_above(path: &Path) -> Vec<PathBuf> {
    let Some(bin_dir) = path.parent() else {
        return Vec::new();
    };
    bin_dir
        .ancestors()
        .take(CARGO_ROOT_SEARCH_DEPTH + 1)
        .filter_map(Path::parent)
        .map(Path::to_path_buf)
        .collect()
}

/// Evidence from a Cargo root's record about one binary. Absence, unreadable
/// or malformed metadata, and a valid record that does not claim this package.
/// "the record is malformed", and "the record is fine and does not mention this
/// package". Collapsing uncertainty into absence could misclassify a Cargo-owned
/// executable as self-managed and replace it. The caller decides what each state
/// permits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CargoRecord {
    /// Cargo positively records `package` AND `binary` in this root.
    Recorded { version: String },
    /// The record is readable and parseable, and provably does not claim this
    /// package or binary. This is *not* uncertainty -- it is a positive
    /// statement that the root is not responsible for this file.
    DoesNotClaim { reason: &'static str },
    /// No record file at this root. The root shows no evidence of being a Cargo
    /// installation root, so the search continues upward.
    Absent,
    /// A record exists but could not be interpreted: unreadable, not valid
    /// TOML, or in a shape this parser does not support.
    ///
    /// This is the state that must never be read as absence. The presence of
    /// the file is positive evidence that this directory is a Cargo
    /// installation root, and the content that would settle ownership is
    /// exactly what could not be read.
    Uninterpretable { detail: String },
}

impl CargoRecord {
    /// Whether this state leaves ownership genuinely unknown, as opposed to
    /// positively established as "not Cargo's".
    pub fn is_uncertain(&self) -> bool {
        matches!(self, CargoRecord::Uninterpretable { .. })
    }
}

/// Read a Cargo installation root's `.crates.toml` and report what it says.
///
/// Bounded on every axis: the file is size-capped before it is read, the TOML is
/// parsed as a document rather than scanned, and `root` is the only directory
/// consulted -- no parent, no `PATH`, no other manager's metadata. An
/// unparseable entry is skipped only when the parser can *prove* it cannot be
/// the cargo-cleanme record; a malformed entry that still names this package is
/// `Uninterpretable`, not absence.
fn read_cargo_record(root: &Path, package: &str, binary: &str) -> CargoRecord {
    let path = root.join(".crates.toml");

    // Inspect the directory entry itself first: `fs::metadata` follows a
    // symlink, so a dangling link would collapse into `NotFound` and be read
    // as absence. The entry's presence is positive evidence of a Cargo root
    // even when its target is missing.
    let entry = match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return CargoRecord::Absent,
        Err(error) => {
            return CargoRecord::Uninterpretable {
                detail: format!(
                    "the Cargo record {} exists but could not be inspected: {error}",
                    path.display()
                ),
            };
        }
        Ok(meta) => meta,
    };
    let metadata = if entry.file_type().is_symlink() {
        match std::fs::metadata(&path) {
            Ok(resolved) => resolved,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return CargoRecord::Uninterpretable {
                    detail: format!("the Cargo record {} is a dangling symlink", path.display()),
                };
            }
            Err(error) => {
                return CargoRecord::Uninterpretable {
                    detail: format!(
                        "the Cargo record {} is a symlink that could not be resolved: {error}",
                        path.display()
                    ),
                };
            }
        }
    } else {
        entry
    };

    // A record that is not a regular file, or that is implausibly large, is
    // still positive evidence that this root is manager-sensitive -- the file
    // is *there*. Only its absence would justify searching further up.
    if !metadata.is_file() {
        return CargoRecord::Uninterpretable {
            detail: format!("the Cargo record {} is not a regular file", path.display()),
        };
    }
    if metadata.len() > MAX_METADATA_BYTES as u64 {
        return CargoRecord::Uninterpretable {
            detail: format!(
                "the Cargo record {} is {} bytes, above the {MAX_METADATA_BYTES} byte ceiling",
                path.display(),
                metadata.len()
            ),
        };
    }

    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            return CargoRecord::Uninterpretable {
                detail: format!(
                    "the Cargo record {} could not be read: {error}",
                    path.display()
                ),
            };
        }
    };

    let value: toml::Value = match toml::from_str(&text) {
        Ok(value) => value,
        Err(error) => {
            return CargoRecord::Uninterpretable {
                detail: format!(
                    "the Cargo record {} is not valid TOML: {error}",
                    path.display()
                ),
            };
        }
    };

    let Some(table) = value.get("v1").and_then(toml::Value::as_table) else {
        // A `.crates.toml` with no `v1` table is a shape this parser does not
        // support. Cargo has never written that for an install root, so reading
        // it as "Cargo owns nothing here" would be trusting an assumption
        // instead of the record.
        return CargoRecord::Uninterpretable {
            detail: format!(
                "the Cargo record {} has no `v1` table, which is not a supported Cargo record shape",
                path.display()
            ),
        };
    };

    let mut saw_malformed_matching_package = false;
    for (spec, executables) in table {
        // A spec string is "<name> <version> (<source>)". The source may itself
        // contain spaces, so the parenthesised tail is removed from the right
        // before the leading two fields are split off.
        let Some((head, _source)) = spec.rsplit_once(')') else {
            // A spec that cannot be parsed but names this package might still
            // be the record claiming this binary: uncertainty, not absence.
            if spec.split_whitespace().next() == Some(package) {
                saw_malformed_matching_package = true;
            }
            continue;
        };
        let mut fields = head.split_whitespace();
        let Some(name) = fields.next() else {
            continue;
        };
        if name != package {
            // Provably not ours, so its shape is irrelevant. This is what keeps
            // an unrelated broken entry from hiding a later valid record.
            continue;
        }
        let Some(version) = fields.next() else {
            // Names this package but cannot be read. It might still be the
            // record that claims this binary, so it is uncertainty.
            saw_malformed_matching_package = true;
            continue;
        };
        let Some(names) = executables.as_array() else {
            saw_malformed_matching_package = true;
            continue;
        };
        let mut saw_malformed_executable = false;
        if names.iter().any(|name| match name.as_str() {
            Some(entry) => cargo_record_name_matches(entry, binary),
            None => {
                // A non-string element in a matching package's executable list
                // might still be the record that claims this binary. A valid
                // string match wins; otherwise the record is uncertainty.
                saw_malformed_executable = true;
                false
            }
        }) {
            return CargoRecord::Recorded {
                version: version.to_owned(),
            };
        }
        if saw_malformed_executable {
            saw_malformed_matching_package = true;
        }
    }

    if saw_malformed_matching_package {
        return CargoRecord::Uninterpretable {
            detail: format!(
                "the Cargo record {} holds an entry for {package} whose version or executable \
                 list could not be interpreted",
                path.display()
            ),
        };
    }
    CargoRecord::DoesNotClaim {
        reason: "the Cargo record for this root does not name this package",
    }
}

// --------------------------------------------------------------- version check

/// Extract the stable version crates.io reports for this package.
///
/// Deliberately narrow: it reads one bounded field and rejects anything that is
/// not a plain `X.Y.Z` release. A prerelease or a yanked version is not a
/// self-update target, because a self-update cannot express "I accept that
/// tradeoff" the way an explicit `cargo install` can.
pub fn published_stable_version(metadata: &[u8]) -> Result<String, UpdateError> {
    let text =
        std::str::from_utf8(metadata).map_err(|e| UpdateError::NoPublishedStableVersion {
            detail: format!("registry metadata is not UTF-8: {e}"),
        })?;
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| UpdateError::NoPublishedStableVersion {
            detail: format!("registry metadata is not valid JSON: {e}"),
        })?;
    let version = value
        .get("crate")
        .and_then(|c| c.get("max_stable_version"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| UpdateError::NoPublishedStableVersion {
            detail: "registry metadata has no crate.max_stable_version".to_owned(),
        })?;
    if !is_release_version(version) {
        return Err(UpdateError::NoPublishedStableVersion {
            detail: format!("{version:?} is not a plain X.Y.Z release"),
        });
    }
    Ok(version.to_owned())
}

/// Compare two plain `X.Y.Z` versions.
///
/// `None` when either side is not a plain release, so a caller can never
/// accidentally order a prerelease or a malformed string.
///
/// The guard is [`is_release_version`], the same one the published-version
/// check uses. A build suffix such as `+1.0.0` is not a plain release, and
/// parsing it as one would let a *build metadata* version order against a
/// release — `+1.0.0` sorted above `0.9.0` — which is not a comparison any
/// caller of this function means to make.
pub fn compare_release_versions(left: &str, right: &str) -> Option<std::cmp::Ordering> {
    let parse = |value: &str| -> Option<[u64; 3]> {
        if !is_release_version(value) {
            return None;
        }
        let mut parts = value.split('.');
        let mut out = [0u64; 3];
        for slot in out.iter_mut() {
            *slot = parts.next()?.parse::<u64>().ok()?;
        }
        Some(out)
    };
    Some(parse(left)?.cmp(&parse(right)?))
}

/// A plain `X.Y.Z` release with no prerelease or build suffix.
pub fn is_release_version(version: &str) -> bool {
    let mut parts = version.split('.');
    for _ in 0..3 {
        match parts.next() {
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {}
            _ => return false,
        }
    }
    parts.next().is_none()
}

// -------------------------------------------------------------------- the run

/// Everything the run needs from the outside world, so tests can drive it with
/// a deterministic fixture transport instead of the network.
pub trait UpdateEnvironment {
    /// The absolute path of the running executable.
    fn current_exe(&self) -> Result<PathBuf, UpdateError>;
    /// The Cargo home this run should consult for installation provenance.
    ///
    /// Part of the seam rather than a direct environment read so the refusal
    /// path for a Cargo-managed install is reachable from a test without
    /// mutating process-global state.
    fn cargo_home(&self) -> Option<PathBuf>;
    /// The version of the running executable.
    fn current_version(&self) -> String;
    /// Create a private staging directory for acquired bytes.
    fn staging_dir(&self) -> Result<PathBuf, UpdateError>;
    /// Fetch a URL into `destination`, returning bytes written.
    fn fetch(&self, url: &str, destination: &Path) -> Result<u64, UpdateError>;
    /// Fetch a URL into memory, bounded by `limit` bytes.
    fn fetch_metadata(&self, url: &str, limit: usize) -> Result<Vec<u8>, UpdateError>;
    /// Remove only this run's own staging directory.
    ///
    /// Reports failure instead of swallowing it. Up to `MAX_ARTIFACT_BYTES` of
    /// downloaded bytes can remain in the temp directory, and a command that
    /// says "updated" while leaving them there has not described what it did.
    fn cleanup(&self, staging: &Path) -> Result<(), String>;
}

/// What a transaction's disposition means, in the operator's words.
///
/// A `RolledBack` transaction *restored* the previous executable; it did not
/// replace it. Saying otherwise would be a false claim about the user's
/// binary, so the wording follows the receipt rather than assuming the
/// outcome the update was hoping for.
fn disposition_claim(disposition: TransactionDisposition) -> &'static str {
    match disposition {
        TransactionDisposition::Committed => "committed and the executable was replaced",
        TransactionDisposition::RolledBack => {
            "rolled back and the previous executable was restored"
        }
        TransactionDisposition::RecoveryRequired => {
            "left the live state unrestored and needs manual recovery"
        }
    }
}

/// Whether a recorded executable name claims the running binary.
///
/// Cargo's `.crates.toml` records the executable name without a platform
/// suffix, while on Windows the running file is `<name>.exe`. Stripping one
/// trailing `.exe` (case-insensitively) from either side keeps a Cargo-managed
/// installation classified as Cargo-owned instead of falling through to the
/// self-managed path.
fn cargo_record_name_matches(recorded: &str, binary: &str) -> bool {
    if recorded == binary {
        return true;
    }
    fn stem(name: &str) -> &str {
        let bytes = name.as_bytes();
        if bytes.len() > 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".exe") {
            &name[..name.len() - 4]
        } else {
            name
        }
    }
    let recorded_stem = stem(recorded);
    let binary_stem = stem(binary);
    (recorded_stem.len() != recorded.len() || binary_stem.len() != binary.len())
        && recorded_stem == binary_stem
}

/// Decide the update outcome once the transaction receipt and staging cleanup
/// are both known.
///
/// A committed transaction whose staging cleanup failed stays a `Transaction`
/// error (the commit is the more important fact, and the leftover is reported).
/// A transaction that did **not** commit keeps its receipt: the recovery path,
/// rollback failure and original failure detail are what the operator needs,
/// and a cleanup failure is appended rather than replacing them.
fn finish_update_outcome(
    disposition: TransactionDisposition,
    detail: String,
    recovery_path: Option<PathBuf>,
    rollback_failure: Option<String>,
    staging: &Path,
    cleanup: Result<(), String>,
    plan: UpdatePlan,
) -> Result<UpdatePlan, UpdateError> {
    match disposition {
        TransactionDisposition::Committed => {
            if let Err(cleanup_detail) = cleanup {
                let claim = disposition_claim(disposition);
                return Err(UpdateError::Transaction {
                    detail: format!(
                        "the update transaction {claim}, but its staging directory {} could not be removed: {cleanup_detail}",
                        staging.display()
                    ),
                });
            }
            Ok(plan)
        }
        TransactionDisposition::RolledBack | TransactionDisposition::RecoveryRequired => {
            let disposition = match disposition {
                TransactionDisposition::RolledBack => "rolled_back",
                TransactionDisposition::RecoveryRequired => "recovery_required",
                TransactionDisposition::Committed => unreachable!(),
            };
            let detail = match cleanup {
                Ok(()) => detail,
                Err(cleanup_detail) => format!(
                    "{detail}; its staging directory {} could not be removed: {cleanup_detail}",
                    staging.display()
                ),
            };
            Err(UpdateError::Receipt {
                disposition,
                detail,
                recovery_path,
                rollback_failure,
            })
        }
    }
}

/// Create a directory that only its owner can read.
///
/// The staging directory holds the bytes this run is about to verify and
/// install, and the contract calls it *private*. `std::fs::create_dir` asks
/// the platform for `0o777` and lets the process umask take the rest away, so
/// under the common `0002` umask the directory is `0775` and another user on
/// the machine can read and replace what is staged in it. The mode is set at
/// creation instead of afterwards, so there is no window in which the
/// directory is wider than it should be.
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        // Windows has no mode bits; the per-user temp directory is the
        // platform's own boundary.
        std::fs::create_dir(path)
    }
}

/// The User-Agent every outbound request identifies itself with.
///
/// The registry rejects anonymous or generic clients outright: an unspecified
/// agent and a bare `curl/x.y` both return HTTP 403, while a descriptive agent
/// returns 200. This is a hard requirement of the version authority, not
/// politeness, and it is the reason the production transport is
/// `eggup-eggfetch` rather than `eggup-curl`.
const USER_AGENT: &str = concat!(
    "cargo-cleanme/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/dbowm91/cargo-cleanme)"
);

/// The real environment: the published transport plus the process's own
/// filesystem view.
struct HttpEnvironment {
    transport: eggup_eggfetch::EggfetchTransport,
}

impl HttpEnvironment {
    fn new() -> Result<Self, UpdateError> {
        // Strict: bounded deadlines, bounded redirects, explicit proxy decision,
        // and an identifying User-Agent. Request deadlines can only tighten the
        // adapter's ceilings (see FetchLimits::effective).
        let config = eggup_eggfetch::EggfetchConfig::strict()
            .user_agent(USER_AGENT)
            .timeouts(CONNECT_TIMEOUT, TOTAL_TIMEOUT);
        let transport = eggup_eggfetch::EggfetchTransport::strict(config).map_err(|error| {
            UpdateError::TransportUnavailable {
                detail: describe_acquisition(&error),
            }
        })?;
        Ok(Self { transport })
    }

    fn limits(&self) -> FetchLimits {
        FetchLimits {
            max_metadata_bytes: MAX_METADATA_BYTES,
            max_artifact_bytes: MAX_ARTIFACT_BYTES,
            connect_timeout: CONNECT_TIMEOUT,
            total_timeout: TOTAL_TIMEOUT,
        }
    }
}

impl UpdateEnvironment for HttpEnvironment {
    fn current_exe(&self) -> Result<PathBuf, UpdateError> {
        std::env::current_exe().map_err(|error| UpdateError::Transaction {
            detail: format!("could not resolve the running executable: {error}"),
        })
    }

    fn cargo_home(&self) -> Option<PathBuf> {
        default_cargo_home()
    }

    fn current_version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    fn staging_dir(&self) -> Result<PathBuf, UpdateError> {
        // A collision-resistant, invocation-owned directory name: the timestamp
        // plus pid is enough. The directory is created *fresh* — `create_dir`,
        // not `create_dir_all`, which *succeeds* on an existing path — so this
        // never adopts a directory that already exists, it fails instead, so a
        // collision cannot leave one invocation staging bytes into another's
        // tree. It is created owner-private. No retry loop is needed because
        // the name is unique per call.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let unique =
            std::env::temp_dir().join(format!("{PRODUCT}-update-{}-{nanos}", std::process::id()));
        create_private_dir(&unique).map_err(|error| UpdateError::Transaction {
            detail: format!(
                "could not create a private staging directory at {}: {error}",
                unique.display()
            ),
        })?;
        Ok(unique)
    }

    fn fetch(&self, url: &str, destination: &Path) -> Result<u64, UpdateError> {
        let request = AcquisitionRequest::new(url).map_err(|error| UpdateError::Acquisition {
            stage: "build the release request".to_owned(),
            detail: describe_acquisition(&error),
        })?;
        let cancel = CancelFlag::new();
        let limits = self.limits();
        let outcome = self
            .transport
            .fetch_artifact(&request, destination, limits, &cancel)
            .map_err(|error| UpdateError::Acquisition {
                stage: format!("download {url}"),
                detail: describe_acquisition(&error),
            })?;
        match outcome {
            FetchOutcome::Success(evidence) => Ok(evidence.bytes_written()),
            FetchOutcome::NotFound => Err(UpdateError::ReleaseEvidence {
                detail: format!("the release host reports {url} is absent"),
            }),
        }
    }

    fn fetch_metadata(&self, url: &str, limit: usize) -> Result<Vec<u8>, UpdateError> {
        let request = AcquisitionRequest::new(url).map_err(|error| UpdateError::Acquisition {
            stage: "build the registry request".to_owned(),
            detail: describe_acquisition(&error),
        })?;
        let mut bounds = self.limits();
        bounds.max_metadata_bytes = limit;
        let cancel = CancelFlag::new();
        let outcome = self
            .transport
            .fetch_metadata(&request, bounds, &cancel)
            .map_err(|error| UpdateError::Acquisition {
                stage: format!("read {url}"),
                detail: describe_acquisition(&error),
            })?;
        match outcome {
            FetchOutcome::Success(body) => Ok(body.bytes().to_vec()),
            FetchOutcome::NotFound => Err(UpdateError::NoPublishedStableVersion {
                detail: format!("the registry reports {url} is absent"),
            }),
        }
    }

    fn cleanup(&self, staging: &Path) -> Result<(), String> {
        // Only this run's own directory, created by `staging_dir` above.
        std::fs::remove_dir_all(staging).map_err(|error| error.to_string())
    }
}

fn describe_acquisition(error: &AcquisitionError) -> String {
    format!("{error:?}")
}

/// Plan and execute one update.
///
/// `check_only` resolves the plan and reports it without acquiring or mutating
/// anything, which is what `--dry-run` uses.
pub fn run(
    environment: &dyn UpdateEnvironment,
    check_only: bool,
) -> Result<UpdatePlan, UpdateError> {
    let current_exe = environment.current_exe()?;
    let current_version = environment.current_version();
    let provenance = classify_provenance_in(&current_exe, environment.cargo_home());

    let target = match host_target() {
        Some(target) => target,
        None => {
            return Err(UpdateError::Provenance { provenance });
        }
    };
    let asset = asset_for_target(target).ok_or_else(|| UpdateError::HostUnsupported {
        detail: format!("{target} has no contracted release asset"),
    })?;

    // Mutating updates refuse forbidden provenance before asking the registry.
    // Refusing only after fetching and comparing
    // registry metadata meant that a Cargo-managed or unprovable installation
    // still performed a round trip before refusal. When local
    // mutation impossible, there is nothing the registry can tell us that
    // changes the answer. --dry-run still queries the version authority to report
    // a candidate and the provenance reason a real update would stop.
    if !check_only && !matches!(provenance, Provenance::VerifiableSelfManaged { .. }) {
        return Err(UpdateError::Provenance { provenance });
    }

    let metadata = environment.fetch_metadata(&crates_io_metadata_url(), MAX_METADATA_BYTES)?;
    let to_version = published_stable_version(&metadata)?;

    match compare_release_versions(&to_version, &current_version) {
        Some(std::cmp::Ordering::Equal) => {
            return Err(UpdateError::AlreadyCurrent {
                current: current_version,
                published: to_version,
            });
        }
        Some(std::cmp::Ordering::Less) => {
            // Never downgrade. A build that is newer than the published stable
            // release is a local or unreleased build, and the registry is not
            // entitled to replace it.
            return Err(UpdateError::NewerThanPublished {
                current: current_version,
                published: to_version,
            });
        }
        Some(std::cmp::Ordering::Greater) => {}
        // An unorderable pair means one side is not a plain release. The
        // published side already is one — `published_stable_version` rejects
        // anything else — so the side that cannot be ordered is the
        // **running** build. That is a property of this build, not of the
        // registry, so it is reported as its own cause rather than as a
        // registry failure that blames the wrong party.
        None => {
            return Err(UpdateError::RunningVersionNotOrderable {
                running: current_version,
                published: to_version,
            });
        }
    }

    let plan = UpdatePlan {
        from_version: current_version,
        to_version: to_version.clone(),
        target: target.to_owned(),
        asset: asset.to_owned(),
        // The tag is constructed, never scraped from a page or a redirect.
        tag: format!("v{to_version}"),
        provenance,
    };

    if check_only {
        return Ok(plan);
    }

    // Defence in depth, not the gate. The gate that decides is the one above,
    // before `fetch_metadata`; by here `check_only` has returned and provenance
    // is known to be `VerifiableSelfManaged`, so the `else` arm cannot be
    // reached today. It stays because `plan.provenance` is a field a future
    // step could rebuild, and a commit that trusts it must be able to refuse on
    // its own. What it does *not* do is save the user bandwidth — by this point
    // the metadata fetch has already happened.
    if let Provenance::VerifiableSelfManaged { .. } = plan.provenance {
    } else {
        return Err(UpdateError::Provenance {
            provenance: plan.provenance.clone(),
        });
    }

    execute(environment, &plan, &current_exe)
}

/// How many times a candidate identity check may be attempted.
///
/// The first attempt is the normal one; the rest exist for the one failure
/// that is a property of the machine rather than of the candidate.
const CANDIDATE_EXECUTION_ATTEMPTS: usize = 5;

/// The pause before the second attempt, doubled for each further attempt.
const CANDIDATE_EXECUTION_BACKOFF: Duration = Duration::from_millis(20);

/// `ETXTBSY`: the kernel's "text file busy".
#[cfg(unix)]
const ETXTBSY: i32 = 26;

/// Whether the kernel refused the spawn because the file was busy.
///
/// The dynamic loader every dynamically linked program shares is such a file,
/// so a machine that is executing programs at that moment can make an
/// otherwise sound candidate fail to start. The condition is transient.
#[cfg(unix)]
fn is_text_file_busy(error: &eggup_core::Error) -> bool {
    match error {
        eggup_core::Error::Io { source, .. } => source.raw_os_error() == Some(ETXTBSY),
        _ => false,
    }
}

/// Windows has no `ETXTBSY`; a busy executable there is a sharing violation,
/// which the candidate's own identity check reports as a mismatch.
#[cfg(not(unix))]
fn is_text_file_busy(_error: &eggup_core::Error) -> bool {
    false
}

/// Runs `attempt` until it succeeds, until the failure is not a busy
/// executable, or until the attempts are exhausted.
///
/// The busy-executable case is the only one that is repeated: it says the
/// machine was busy at that instant, not that the candidate is wrong.
fn retry_while_busy<T>(
    mut attempt: impl FnMut() -> eggup_core::Result<T>,
) -> eggup_core::Result<T> {
    let mut attempt_number = 1;
    loop {
        match attempt() {
            Ok(value) => return Ok(value),
            Err(error) => {
                if attempt_number >= CANDIDATE_EXECUTION_ATTEMPTS || !is_text_file_busy(&error) {
                    return Err(error);
                }
                std::thread::sleep(CANDIDATE_EXECUTION_BACKOFF * attempt_number as u32);
                attempt_number += 1;
            }
        }
    }
}

/// A validator that repeats a candidate execution the kernel refused as busy.
///
/// `ETXTBSY` says nothing about the candidate: it says the machine was busy at
/// that instant. Reporting it as "the candidate did not identify itself" would
/// be a false accusation, and refusing the update over it would be a failure
/// of the machine's timing rather than of the release. The check is therefore
/// repeated a bounded number of times before the failure is reported.
///
/// The retry lives here rather than in a test, because the condition is a
/// property of the machine the updater runs on, not of the fixture.
struct RetryingCandidateValidator<'a> {
    inner: &'a dyn CandidateValidator,
}

impl CandidateValidator for RetryingCandidateValidator<'_> {
    fn validate(&self, transaction: &VerifiedTransaction) -> eggup_core::Result<()> {
        retry_while_busy(|| self.inner.validate(transaction))
    }
}

/// Format a failed-cleanup warning with human-unsafe characters escaped.
fn staging_cleanup_warning(staging: &Path, detail: &str) -> String {
    let message = format!(
        "cargo-cleanme: staging directory {} could not be removed after a failed update: {detail}",
        staging.display()
    );
    crate::report::escape_path_text(&message).into_owned()
}

fn execute(
    environment: &dyn UpdateEnvironment,
    plan: &UpdatePlan,
    current_exe: &Path,
) -> Result<UpdatePlan, UpdateError> {
    let live_digest = match &plan.provenance {
        Provenance::VerifiableSelfManaged { digest } => *digest,
        other => {
            return Err(UpdateError::Provenance {
                provenance: other.clone(),
            });
        }
    };

    let staging = environment.staging_dir()?;
    let outcome = (|| -> Result<TransactionReceipt, UpdateError> {
        let sidecar_path = staging.join(format!("{}.sha256", plan.asset));
        environment.fetch(
            &release_asset_url(&plan.tag, &format!("{}.sha256", plan.asset)),
            &sidecar_path,
        )?;
        let sidecar_text = std::fs::read_to_string(&sidecar_path).map_err(|error| {
            UpdateError::ReleaseEvidence {
                detail: format!("the release checksum sidecar is unreadable: {error}"),
            }
        })?;
        let manifest: Sha256Manifest =
            eggup_core::parse_sha256_sidecar(&sidecar_text).map_err(|error| {
                UpdateError::ReleaseEvidence {
                    detail: format!("the release checksum sidecar is malformed: {error}"),
                }
            })?;

        // The sidecar must name the asset it is evidence for, so a sidecar
        // copied from another release cannot silently authorize these bytes.
        // A bare hash with no filename skips the binding entirely, so it is
        // rejected just like a wrong name.
        //
        // The check comes before the asset is fetched: the refusal is the same
        // either way, but the bytes are not worth downloading when the
        // evidence does not name them.
        match manifest.filename() {
            Some(name) if name == plan.asset => {}
            Some(name) => {
                return Err(UpdateError::ReleaseEvidence {
                    detail: format!(
                        "the sidecar names {name:?}, not the requested asset {:?}",
                        plan.asset
                    ),
                });
            }
            None => {
                return Err(UpdateError::ReleaseEvidence {
                    detail: format!(
                        "the sidecar does not name the requested asset {:?}",
                        plan.asset
                    ),
                });
            }
        }

        let acquired = staging.join(&plan.asset);
        let written = environment.fetch(&release_asset_url(&plan.tag, &plan.asset), &acquired)?;
        if written == 0 {
            return Err(UpdateError::ReleaseEvidence {
                detail: format!("the release asset {} is empty", plan.asset),
            });
        }

        let install_root = current_exe
            .parent()
            .ok_or_else(|| UpdateError::Transaction {
                detail: "the running executable has no parent directory".to_owned(),
            })?
            .to_path_buf();

        let member_id =
            MemberId::new("cargo-cleanme").map_err(|error| UpdateError::Transaction {
                detail: format!("could not name the update member: {error}"),
            })?;
        let file_name = current_exe
            .file_name()
            .ok_or_else(|| UpdateError::Transaction {
                detail: "the running executable has no file name".to_owned(),
            })?
            .to_owned();

        let member = ArtifactMember::new(member_id.clone(), acquired, file_name)
            .map_err(|error| UpdateError::Transaction {
                detail: format!("could not declare the update member: {error}"),
            })?
            // The candidate must be executable to prove its own identity, and
            // must stay executable once committed. `Preserve` would carry a
            // freshly downloaded 0644 artifact through as non-executable, so
            // bounded candidate execution would fail with EACCES on every
            // real update. Eggup applies this intent at staging, before both
            // the identity check and the commit, and maps it to an
            // owner-private 0700.
            .with_permissions(PermissionsIntent::Executable)
            .with_integrity(IntegrityRequirement::Sha256(*manifest.digest()));
        let artifacts = ArtifactSet::single(member).map_err(|error| UpdateError::Transaction {
            detail: format!("could not assemble the update set: {error}"),
        })?;

        let install_plan = InstallPlan::new(
            ProductId::new(PRODUCT).map_err(|error| UpdateError::Transaction {
                detail: format!("invalid product identity: {error}"),
            })?,
            ReleaseId::new(plan.to_version.clone()).map_err(|error| UpdateError::Transaction {
                detail: format!("invalid release identity: {error}"),
            })?,
            install_root,
            artifacts,
        )
        .map_err(|error| UpdateError::Transaction {
            detail: format!("the install plan is invalid: {error}"),
        })?;

        let prepared: PreparedTransaction =
            install_plan
                .prepare()
                .map_err(|error| UpdateError::Transaction {
                    detail: format!("could not stage the update: {error}"),
                })?;
        let verified = prepared
            .verify_integrity()
            .map_err(|error| UpdateError::Transaction {
                detail: format!("release integrity verification failed: {error}"),
            })?;

        // Execute the acquired candidate and require its identity to match the
        // registry version. Pass --version; no arguments run a routine scan.
        // The fixture must honor argv so it cannot hide an incorrect invocation.
        let validator =
            ExactIdentityValidator::new(member_id.clone(), expected_identity(&plan.to_version))
                .args(["--version"]);
        let retrying = RetryingCandidateValidator { inner: &validator };
        let validated = verified
            .validate(&retrying)
            .map_err(|error| UpdateError::Transaction {
                detail: format!(
                    "the candidate did not identify itself as {} {}\n{error}",
                    PRODUCT, plan.to_version
                ),
            })?;

        let mut expected = HashMap::new();
        expected.insert(member_id, live_digest);
        let verifier = LiveDigestVerifier { expected };

        validated
            .commit(CommitOwnership::new(&verifier, AbsentPolicy::DenyCreate))
            .map_err(|error| UpdateError::Transaction {
                detail: format!("commit failed: {error}"),
            })
    })();

    // Cleanup runs on both the success and the failure path, so it is captured
    // rather than `?`-propagated here: the transaction's own outcome is the more
    // important fact and must not be masked by a leftover temp directory.
    let cleanup = environment.cleanup(&staging);

    let receipt = match outcome {
        Ok(receipt) => receipt,
        // Failure path: the transaction error is authoritative, but a failed
        // staging cleanup must not be swallowed silently either.
        Err(error) => {
            if let Err(detail) = cleanup {
                crate::output::stderr_line(&staging_cleanup_warning(&staging, &detail));
            }
            return Err(error);
        }
    };
    let disposition = receipt.disposition();
    let detail = receipt
        .failure()
        .map(|f| f.detail().to_owned())
        .unwrap_or_else(|| "no failure detail was recorded".to_owned());
    let recovery_path = receipt.recovery_path().map(|p| p.to_path_buf());
    let rollback_failure = receipt.rollback_failure().map(|f| f.detail().to_owned());
    // The transaction's own outcome is the more important fact, so the
    // message states what it actually did. A rolled-back transaction
    // *restored* the previous executable; it did not replace it, and
    // saying otherwise would be a false claim about the user's binary.
    finish_update_outcome(
        disposition,
        detail,
        recovery_path,
        rollback_failure,
        &staging,
        cleanup,
        plan.clone(),
    )
}

/// Convenience entry point for the CLI.
pub fn update(check_only: bool) -> Result<UpdatePlan, UpdateError> {
    let environment = HttpEnvironment::new()?;
    run(&environment, check_only)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap as Map;

    // ------------------------------------------------------------- environment

    /// A deterministic environment: no network, no curl discovery, no process
    /// globals. Every test drives the same code path a real run does, with the
    /// network and the filesystem replaced by fixtures.
    struct FixtureEnvironment {
        exe: PathBuf,
        cargo_home: Option<PathBuf>,
        version: String,
        staging: RefCell<Option<PathBuf>>,
        /// Fixture-owned staging paths in creation order; leak checks inspect
        /// only these, not parallel tests' paths.
        created_staging: RefCell<Vec<PathBuf>>,
        /// Number of cleanup callback calls; distinct from whether staging
        /// remains on disk.
        cleanup_calls: RefCell<usize>,
        /// Leave this fixture's own staging directory on disk, so the leak
        /// check can be required to reject a genuinely leaked transaction.
        suppress_cleanup: bool,
        /// Inject cleanup failure so production's reporting path can be tested
        /// without platform-specific removal conditions.
        cleanup_error: Option<String>,
        responses: Map<String, Vec<u8>>,
        /// URLs that must fail with a transport error rather than 404.
        transport_failures: Vec<String>,
        /// URLs reported as absent.
        absent: Vec<String>,
        requested: RefCell<Vec<String>>,
    }

    impl FixtureEnvironment {
        fn new(exe: PathBuf, version: &str) -> Self {
            Self {
                exe,
                cargo_home: None,
                version: version.to_owned(),
                staging: RefCell::new(None),
                created_staging: RefCell::new(Vec::new()),
                cleanup_calls: RefCell::new(0),
                suppress_cleanup: false,
                cleanup_error: None,
                responses: Map::new(),
                transport_failures: Vec::new(),
                absent: Vec::new(),
                requested: RefCell::new(Vec::new()),
            }
        }

        fn respond(mut self, url: &str, bytes: Vec<u8>) -> Self {
            self.responses.insert(url.to_owned(), bytes);
            self
        }

        fn cargo_home(mut self, home: PathBuf) -> Self {
            self.cargo_home = Some(home);
            self
        }

        fn fail_transport(mut self, url: &str) -> Self {
            self.transport_failures.push(url.to_owned());
            self
        }

        /// Reach the cleanup callback but leave the staging directory behind.
        ///
        /// The negative control for `leaked_staging`: without a fixture that
        /// can produce a real leftover, "no leftovers" is an assertion that
        /// cannot fail, and this repository does not close tests on those.
        fn leaking_staging(mut self) -> Self {
            self.suppress_cleanup = true;
            self
        }

        /// Report cleanup failure and leave staging behind; distinct from a
        /// callback that succeeds while leaking. Unix-only: caller executes a
        /// real script.
        #[cfg(unix)]
        fn failing_cleanup(mut self, detail: &str) -> Self {
            self.cleanup_error = Some(detail.to_owned());
            self
        }

        /// How many times production reached `cleanup` for this fixture.
        fn cleanup_calls(&self) -> usize {
            *self.cleanup_calls.borrow()
        }

        /// Staging paths **this fixture created** that still exist on disk.
        ///
        /// Scoped to the fixture's own recorded paths, so a concurrent test's
        /// live staging directory is invisible here — which is the property
        /// `a_foreign_staging_directory_is_not_evidence_of_a_leak` pins, and
        /// the property the historical process-wide scan did not have.
        fn leaked_staging(&self) -> Vec<PathBuf> {
            self.created_staging
                .borrow()
                .iter()
                .filter(|path| path.exists())
                .cloned()
                .collect()
        }

        /// Assert cleanup ran and this fixture's staging path is absent; callback
        /// invocation alone does not prove removal. Unix-only commit cases execute
        /// a real script, so this helper is Unix-only too.
        #[cfg_attr(not(unix), allow(dead_code))]
        fn assert_no_staging_leak(&self, what: &str) {
            assert_eq!(
                self.created_staging.borrow().len(),
                1,
                "{what}: expected exactly one staging transaction, saw {:?}",
                self.created_staging.borrow()
            );
            assert!(
                self.cleanup_calls() > 0,
                "{what}: production never reached the staging cleanup callback"
            );
            assert!(
                self.leaked_staging().is_empty(),
                "{what}: staging left behind: {:?}",
                self.leaked_staging()
            );
        }

        #[cfg_attr(not(unix), allow(dead_code))]
        fn absent(mut self, url: &str) -> Self {
            self.absent.push(url.to_owned());
            self
        }

        fn registry(&self, version: &str) -> String {
            format!(r#"{{"crate":{{"max_stable_version":"{version}"}}}}"#)
        }

        fn asset_url(tag: &str, asset: &str) -> String {
            release_asset_url(tag, asset)
        }
    }

    impl UpdateEnvironment for FixtureEnvironment {
        fn current_exe(&self) -> Result<PathBuf, UpdateError> {
            Ok(self.exe.clone())
        }
        fn cargo_home(&self) -> Option<PathBuf> {
            self.cargo_home.clone()
        }
        fn current_version(&self) -> String {
            self.version.clone()
        }
        fn staging_dir(&self) -> Result<PathBuf, UpdateError> {
            // Mirrors production: a fresh, owner-private directory, with no
            // pre-cleaning. Removing the directory first would pre-clean the
            // exact hazard the subject is supposed to refuse, so no test could
            // ever see a collision.
            let path = unique("cargo-cleanme-update-test");
            create_private_dir(&path).map_err(|e| UpdateError::Transaction {
                detail: e.to_string(),
            })?;
            *self.staging.borrow_mut() = Some(path.clone());
            self.created_staging.borrow_mut().push(path.clone());
            Ok(path)
        }
        fn fetch(&self, url: &str, destination: &Path) -> Result<u64, UpdateError> {
            self.requested.borrow_mut().push(url.to_owned());
            if self.transport_failures.iter().any(|u| u == url) {
                return Err(UpdateError::Acquisition {
                    stage: format!("download {url}"),
                    detail: "fixture transport failure".to_owned(),
                });
            }
            if self.absent.iter().any(|u| u == url) {
                return Err(UpdateError::ReleaseEvidence {
                    detail: format!("the release host reports {url} is absent"),
                });
            }
            let bytes = self
                .responses
                .get(url)
                .ok_or_else(|| UpdateError::ReleaseEvidence {
                    detail: format!("fixture has no response for {url}"),
                })?;
            std::fs::write(destination, bytes).map_err(|e| UpdateError::Acquisition {
                stage: format!("stage {url}"),
                detail: e.to_string(),
            })?;
            Ok(bytes.len() as u64)
        }
        fn fetch_metadata(&self, url: &str, _limit: usize) -> Result<Vec<u8>, UpdateError> {
            self.requested.borrow_mut().push(url.to_owned());
            if self.transport_failures.iter().any(|u| u == url) {
                return Err(UpdateError::Acquisition {
                    stage: format!("read {url}"),
                    detail: "fixture transport failure".to_owned(),
                });
            }
            self.responses
                .get(url)
                .cloned()
                .ok_or_else(|| UpdateError::NoPublishedStableVersion {
                    detail: format!("fixture has no metadata for {url}"),
                })
        }
        fn cleanup(&self, staging: &Path) -> Result<(), String> {
            *self.cleanup_calls.borrow_mut() += 1;
            if self.suppress_cleanup {
                // Deliberately leave the directory in place so
                // `leaked_staging` has something real to report.
                return Ok(());
            }
            if let Some(detail) = &self.cleanup_error {
                // Fail exactly as `remove_dir_all` would, and do not clear the
                // recorded path: the bytes are still there, which is the fact
                // production now has to report.
                return Err(detail.clone());
            }
            std::fs::remove_dir_all(staging).map_err(|e| e.to_string())?;
            *self.staging.borrow_mut() = None;
            Ok(())
        }
    }

    // -------------------------------------------------------------- fixtures

    /// A per-call unique name. Tests run in parallel, so a name derived only
    /// from the pid races with itself across cases that reuse a version.
    fn unique(prefix: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "{prefix}-{}-{nanos}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ))
    }

    /// Answer only to --version, like the real binary; no arguments run a
    /// routine scan. Honor argv so commit tests detect an incorrect invocation.
    fn candidate_bytes(version: &str) -> Vec<u8> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = unique(&format!("cargo-cleanme-candidate-{version}"));
            std::fs::write(
                &path,
                format!(
                    "#!/bin/sh\n\
                     if [ \"$1\" = \"--version\" ]; then\n\
                     \x20 printf '{PRODUCT} {version}\\n'\n\
                     \x20 exit 0\n\
                     fi\n\
                     printf 'fixture candidate: unexpected argv\\n' >&2\n\
                     exit 2\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let _ = std::fs::remove_file(&path);
            bytes
        }
        #[cfg(not(unix))]
        {
            let _ = version;
            b"MZ fixture candidate".to_vec()
        }
    }

    /// SHA-256 hex over bytes, computed by Eggup's own file hashing so the
    /// test and production agree by construction rather than through a second
    /// digest implementation.
    fn sha2_digest(bytes: &[u8]) -> String {
        let temp = unique("cc-digest");
        std::fs::write(&temp, bytes).unwrap();
        let digest = eggup_core::hash_file(&temp).unwrap();
        let _ = std::fs::remove_file(&temp);
        let mut out = String::with_capacity(64);
        for byte in digest {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }

    struct Fixture {
        // Held so the whole tree outlives the test body.
        _dir: tempfile::TempDir,
        live: PathBuf,
    }

    fn fixture(live_bytes: &[u8]) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let install_dir = dir.path().join("bin");
        std::fs::create_dir_all(&install_dir).unwrap();
        let live = install_dir.join(if cfg!(windows) {
            "cargo-cleanme.exe"
        } else {
            "cargo-cleanme"
        });
        std::fs::write(&live, live_bytes).unwrap();
        // `cfg!` is a runtime check, so the platform module must be gated with
        // `#[cfg]` or the Windows target fails to compile this test module.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&live, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Fixture { _dir: dir, live }
    }

    fn live_stub() -> Vec<u8> {
        if cfg!(unix) {
            b"#!/bin/sh\necho 'cargo-cleanme 0.0.1'\n".to_vec()
        } else {
            b"MZ live".to_vec()
        }
    }

    /// Build a complete, consistent release response set.
    fn release(
        environment: FixtureEnvironment,
        to: &str,
        candidate: Vec<u8>,
        sidecar_for: Option<&str>,
    ) -> FixtureEnvironment {
        let tag = format!("v{to}");
        let asset = asset_for_target(host_target().unwrap()).unwrap();
        let digest = sha2_digest(&candidate);
        let sidecar_name = sidecar_for.unwrap_or(asset);
        let registry = environment.registry(to).into_bytes();
        environment
            .respond(&crates_io_metadata_url(), registry)
            .respond(
                &FixtureEnvironment::asset_url(&tag, &format!("{asset}.sha256")),
                format!("{digest}  {sidecar_name}\n").into_bytes(),
            )
            .respond(
                &FixtureEnvironment::asset_url(&tag, asset),
                candidate.clone(),
            )
    }

    // ------------------------------------------------------- version authority

    #[test]
    fn version_authority_accepts_only_plain_releases() {
        assert!(is_release_version("0.1.0"));
        assert!(is_release_version("10.20.30"));
        for rejected in [
            "1.2",
            "1.2.3.4",
            "1.2.3-rc.1",
            "1.2.3+build",
            "v1.2.3",
            "1.2.x",
            "",
        ] {
            assert!(
                !is_release_version(rejected),
                "{rejected} should be rejected"
            );
        }
    }

    #[test]
    fn version_authority_reads_exactly_one_field() {
        let good = published_stable_version(br#"{"crate":{"max_stable_version":"1.4.2"}}"#)
            .expect("plain release accepted");
        assert_eq!(good, "1.4.2");
    }

    #[test]
    fn version_authority_rejects_prerelease_and_junk() {
        for junk in [
            &br#"{"crate":{"max_stable_version":"1.4.2-rc.1"}}"#[..],
            &br#"{"crate":{"newest_version":"1.4.2"}}"#[..],
            &br#"{"crate":{}}"#[..],
            &b"not json"[..],
            &b""[..],
        ] {
            assert!(
                published_stable_version(junk).is_err(),
                "{:?} should be rejected",
                String::from_utf8_lossy(junk)
            );
        }
    }

    #[test]
    fn the_release_tag_is_constructed_not_scraped() {
        // A hostile or redirected metadata document cannot influence the tag.
        let metadata = br#"{"crate":{"max_stable_version":"2.0.0"},"evil":{"tag":"../../etc"}}"#;
        let plan = FixtureEnvironment::new(PathBuf::from("/nonexistent"), "0.1.0")
            .respond(&crates_io_metadata_url(), metadata.to_vec());
        let environment = release(plan, "2.0.0", candidate_bytes("2.0.0"), None);
        let plan = run(&environment, true).expect("dry run resolves");
        assert_eq!(plan.tag, "v2.0.0");
        assert_eq!(plan.to_version, "2.0.0");
    }

    #[test]
    fn already_current_is_not_an_error_to_hide() {
        let base = FixtureEnvironment::new(PathBuf::from("/nonexistent"), "1.0.0");
        let environment = release(base, "1.0.0", candidate_bytes("1.0.0"), None);
        match run(&environment, true) {
            Err(UpdateError::AlreadyCurrent { current, published }) => {
                assert_eq!(current, "1.0.0");
                assert_eq!(published, "1.0.0");
            }
            other => panic!("expected AlreadyCurrent, got {other:?}"),
        }
    }

    /// An unorderable running version means this build is not a plain release.
    /// Report the build problem, not a registry failure.
    #[test]
    fn an_unorderable_running_version_is_not_reported_as_a_registry_failure() {
        for running in ["0.3.0-alpha.1", "0.3.0-rc.1", "0.2.10+build"] {
            let base = FixtureEnvironment::new(PathBuf::from("/nonexistent"), running).respond(
                &crates_io_metadata_url(),
                br#"{"crate":{"max_stable_version":"0.2.10"}}"#.to_vec(),
            );
            let error = run(&base, true).expect_err("an unorderable pair must not resolve");
            match error {
                UpdateError::RunningVersionNotOrderable {
                    running: got,
                    published,
                } => {
                    assert_eq!(got, running);
                    assert_eq!(published, "0.2.10");
                }
                other => panic!("{running}: expected RunningVersionNotOrderable, got {other:?}"),
            }
            // And the message must not blame the registry.
            let base = FixtureEnvironment::new(PathBuf::from("/nonexistent"), running).respond(
                &crates_io_metadata_url(),
                br#"{"crate":{"max_stable_version":"0.2.10"}}"#.to_vec(),
            );
            let error = run(&base, true).expect_err("an unorderable pair must not resolve");
            let text = error.to_string();
            assert!(
                !text.contains("registry"),
                "{running}: the registry reported a usable version: {text}"
            );
        }
    }

    #[test]
    fn a_registry_outage_is_reported_not_guessed() {
        let base = FixtureEnvironment::new(PathBuf::from("/nonexistent"), "0.1.0")
            .fail_transport(&crates_io_metadata_url());
        let error = run(&base, true).expect_err("transport failure must not resolve");
        assert!(
            matches!(error, UpdateError::Acquisition { .. }),
            "{error:?}"
        );
    }

    // ------------------------------------------------------------- provenance

    /// Build Cargo's `.crates.toml` schema from captured real output rather than
    /// hand-written test assumptions. The shared fixture is checked against the
    /// captured rendering by `the_crates_toml_we_parse_is_the_one_cargo_writes`.
    fn real_crates_toml(package: &str, version: &str, executables: &[&str]) -> String {
        let names = executables
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "[v1]\n\"{package} {version} \
             (registry+https://github.com/rust-lang/crates.io-index)\" = [{names}]\n"
        )
    }

    /// A Cargo-managed installation as `cargo install --root DIR` builds it.
    ///
    /// Returns the live binary and the root Cargo recorded it in. The point of
    /// the helper is that `cargo_root` is *not* the process `CARGO_HOME`: the
    /// binary is in `<root>/bin` and the record is in `<root>/.crates.toml`.
    fn cargo_root_install(dir: &Path, version: &str) -> PathBuf {
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let live = bin.join(PRODUCT);
        std::fs::write(&live, live_stub()).unwrap();
        std::fs::write(
            dir.join(".crates.toml"),
            real_crates_toml(PRODUCT, version, &[PRODUCT]),
        )
        .unwrap();
        live
    }

    #[test]
    fn the_crates_toml_we_parse_is_the_one_cargo_writes() {
        // Verbatim cargo 1.99.0 output, not a rendering of our own assumption.
        let captured = "[v1]\n\"cargo-cleanme 0.1.3 \
            (registry+https://github.com/rust-lang/crates.io-index)\" = [\"cargo-cleanme\"]\n";
        assert_eq!(
            real_crates_toml(PRODUCT, "0.1.3", &[PRODUCT]),
            captured,
            "our fixture drifted from the bytes cargo writes"
        );

        // And it must survive a real round trip through the parser.
        let dir = tempfile::tempdir().unwrap();
        let live = cargo_root_install(dir.path(), "0.1.3");
        assert_eq!(
            read_cargo_record(dir.path(), PRODUCT, PRODUCT),
            CargoRecord::Recorded {
                version: "0.1.3".to_owned()
            }
        );
        assert!(matches!(
            classify_provenance_in(&live, None),
            Provenance::CargoManaged { .. }
        ));
    }

    #[test]
    fn a_cargo_root_install_is_refused_even_when_it_is_not_the_cargo_home() {
        // cargo install --root DIR may place the binary outside CARGO_HOME.
        // Detect ancestors or the updater may misclassify and replace a
        // Cargo-owned file, leaving Cargo's record stale.
        let dir = tempfile::tempdir().unwrap();
        let live = cargo_root_install(dir.path(), "0.1.3");

        // A CARGO_HOME that is somewhere else entirely, as in the rehearsal.
        let elsewhere = tempfile::tempdir().unwrap();
        let provenance = classify_provenance_in(&live, Some(elsewhere.path().to_path_buf()));
        assert!(
            matches!(provenance, Provenance::CargoManaged { .. }),
            "a --root installation was not recognised as Cargo-managed: {provenance:?}"
        );
        // The manager command is the only correct answer for a Cargo-owned
        // file — and it has to name the *same* root, or the new binary lands
        // in `$CARGO_HOME/bin` while the running one stays at the old
        // version.
        let root = dir.path().to_path_buf();
        assert_eq!(
            provenance.remediation().as_deref(),
            Some(
                format!(
                    "cargo install cargo-cleanme --locked --force --root {}",
                    root.display()
                )
                .as_str()
            ),
            "the manager command must carry the --root this installation used"
        );
    }

    #[test]
    fn remediation_quotes_a_root_path_containing_whitespace() {
        let dir = tempfile::tempdir().unwrap();
        let spaced = dir.path().join("my tools");
        let provenance = Provenance::CargoManaged {
            bin_root: spaced.join("bin"),
            install_root: Some(spaced.clone()),
            version: "0.1.3".into(),
        };
        let command = provenance
            .remediation()
            .expect("cargo-managed has a command");
        let expected_arg = if cfg!(windows) {
            format!("\"{}\"", spaced.display())
        } else {
            format!("'{}'", spaced.display())
        };
        assert!(
            command.ends_with(&format!(" --root {expected_arg}")),
            "a root with whitespace must be quoted: {command}"
        );
        // A path with no special characters keeps its exact spelling.
        let plain = dir.path().join("plainroot");
        let plain_provenance = Provenance::CargoManaged {
            bin_root: plain.join("bin"),
            install_root: Some(plain.clone()),
            version: "0.1.3".into(),
        };
        assert_eq!(
            plain_provenance.remediation().as_deref(),
            Some(
                format!(
                    "cargo install {PRODUCT} --locked --force --root {}",
                    plain.display()
                )
                .as_str()
            )
        );
    }

    #[test]
    fn windows_quoted_path_doubles_trailing_backslashes() {
        assert_eq!(windows_quoted_path("my tools"), "\"my tools\"");
        assert_eq!(
            windows_quoted_path(r"\\server\My Share\"),
            r#""\\server\My Share\\""#
        );
        assert_eq!(windows_quoted_path(r"C:\dir\\"), r#""C:\dir\\\\""#);
        assert_eq!(windows_quoted_path(r"C:\plain"), r#""C:\plain""#);
    }

    #[test]
    fn cargo_managed_installation_is_refused_with_the_manager_command() {
        let dir = tempfile::tempdir().unwrap();
        let cargo_home = dir.path().to_path_buf();
        let bin = cargo_home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let live = bin.join("cargo-cleanme");
        std::fs::write(&live, live_stub()).unwrap();
        std::fs::write(
            cargo_home.join(".crates.toml"),
            real_crates_toml(PRODUCT, "0.1.0", &[PRODUCT]),
        )
        .unwrap();

        let provenance = classify_provenance_in(&live, Some(cargo_home.clone()));
        assert!(
            matches!(provenance, Provenance::CargoManaged { .. }),
            "{provenance:?}"
        );
        assert_eq!(
            provenance.remediation().as_deref(),
            Some("cargo install cargo-cleanme --locked --force")
        );

        // And a refused run must not download anything.
        let environment = FixtureEnvironment::new(live, "0.1.0").cargo_home(cargo_home.clone());
        let environment = release(environment, "9.9.9", candidate_bytes("9.9.9"), None);
        let error = run(&environment, false).expect_err("cargo-managed must be refused");
        assert!(matches!(error, UpdateError::Provenance { .. }), "{error:?}");
        let requested = environment.requested.borrow();
        assert!(
            requested.iter().all(|url| url == &crates_io_metadata_url()),
            "a refused run fetched release bytes: {requested:?}"
        );
    }

    #[test]
    fn an_unrecorded_file_in_a_cargo_root_is_not_ours_to_replace() {
        let dir = tempfile::tempdir().unwrap();
        let cargo_home = dir.path().to_path_buf();
        let bin = cargo_home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let live = bin.join("cargo-cleanme");
        std::fs::write(&live, live_stub()).unwrap();
        // Cargo's root, but no record for this package.
        std::fs::write(
            cargo_home.join(".crates.toml"),
            real_crates_toml("some-other-tool", "3.0.0", &["sot"]),
        )
        .unwrap();

        let outcome = classify_provenance_in(&live, Some(cargo_home.clone()));
        match outcome {
            Provenance::UnprovableOwnership { detail } => {
                assert!(detail.contains("does not name this package"), "{detail}");
            }
            other => panic!("expected UnprovableOwnership, got {other:?}"),
        }
    }

    #[test]
    fn cargo_home_resolution_handles_absolute_relative_and_platform_homes() {
        let work = std::env::temp_dir().join("cleanme-work");
        let absolute = std::env::temp_dir().join("cleanme-cargo-home");
        let platform_home = std::env::temp_dir().join("cleanme-platform-home");
        assert_eq!(
            cargo_home_with(
                Some(absolute.clone()),
                Some(platform_home.clone()),
                Some(work.clone()),
            ),
            Some(absolute)
        );
        assert_eq!(
            cargo_home_with(
                Some(PathBuf::from("relative-cargo")),
                None,
                Some(work.clone()),
            ),
            Some(work.join("relative-cargo"))
        );
        assert_eq!(
            cargo_home_with(Some(PathBuf::from("relative-cargo")), None, None),
            None,
            "a relative CARGO_HOME without a cwd is unknown, not the process root"
        );
        assert_eq!(
            cargo_home_with(None, Some(platform_home.clone()), Some(work)),
            Some(platform_home.join(".cargo")),
            "the platform base home supplies .cargo when CARGO_HOME is unset"
        );
        assert_eq!(cargo_home_with(None, None, None), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_cargo_home_bin_is_not_mistaken_for_self_managed() {
        use std::os::unix::fs::symlink;
        let real_home = tempfile::tempdir().unwrap();
        let link_parent = tempfile::tempdir().unwrap();
        let linked_home = link_parent.path().join("cargo-home-link");
        symlink(real_home.path(), &linked_home).unwrap();
        let bin = real_home.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let live = bin.join(PRODUCT);
        std::fs::write(&live, live_stub()).unwrap();

        let absent = classify_provenance_in(&live, Some(linked_home.clone()));
        assert_not_self_managed(&absent, "a symlinked Cargo home with no record");
        assert!(
            matches!(absent, Provenance::UnprovableOwnership { .. }),
            "expected UnprovableOwnership, got {absent:?}"
        );

        std::fs::write(
            real_home.path().join(".crates.toml"),
            real_crates_toml(PRODUCT, "0.1.3", &[PRODUCT]),
        )
        .unwrap();
        let recorded = classify_provenance_in(&live, Some(linked_home));
        assert!(
            matches!(recorded, Provenance::CargoManaged { .. }),
            "a symlinked Cargo home with a record is Cargo-managed: {recorded:?}"
        );
    }

    // An unreadable or unparseable ownership record must never classify as self-managed.

    /// A live executable inside a Cargo root, with the root's record replaced by
    /// whatever the test wants to write.
    fn broken_cargo_root(dir: &Path, record: Option<&str>) -> PathBuf {
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let live = bin.join(PRODUCT);
        std::fs::write(&live, live_stub()).unwrap();
        match record {
            Some(text) => std::fs::write(dir.join(".crates.toml"), text).unwrap(),
            None => {
                let _ = std::fs::remove_file(dir.join(".crates.toml"));
            }
        }
        live
    }

    fn assert_not_self_managed(provenance: &Provenance, context: &str) {
        assert!(
            !matches!(provenance, Provenance::VerifiableSelfManaged { .. }),
            "{context} was classified self-managed, which authorizes replacing a file whose \
             ownership was never proven: {provenance:?}"
        );
    }

    #[test]
    fn unreadable_cargo_metadata_can_never_become_self_managed() {
        // A record file that exists but is not TOML. The baseline returned
        // `None` here, fell through to `hash_file`, and returned
        // `VerifiableSelfManaged` -- the fail-open direction.
        let dir = tempfile::tempdir().unwrap();
        let live = broken_cargo_root(dir.path(), Some("this is not = valid = toml [[[\n"));
        let provenance = classify_provenance_in(&live, Some(dir.path().to_path_buf()));
        assert_not_self_managed(&provenance, "malformed Cargo metadata in a Cargo home");
        assert!(
            matches!(provenance, Provenance::UnprovableOwnership { .. }),
            "expected UnprovableOwnership, got {provenance:?}"
        );
    }

    #[test]
    fn a_malformed_cargo_cleanme_record_is_not_skipped_into_self_managed() {
        // The record names this package but its executable list is the wrong
        // shape. It might still be the entry that claims this binary, so it is
        // uncertainty -- not absence.
        let dir = tempfile::tempdir().unwrap();
        let live = broken_cargo_root(
            dir.path(),
            Some("[v1]\n\"cargo-cleanme 0.1.3 (registry+https://example.invalid)\" = 7\n"),
        );
        let provenance = classify_provenance_in(&live, Some(dir.path().to_path_buf()));
        assert_not_self_managed(
            &provenance,
            "a malformed cargo-cleanme record in a Cargo home",
        );
    }

    #[test]
    fn a_malformed_executable_list_in_an_ancestor_root_is_uncertain_not_self_managed() {
        // A non-string element in a matching package's executable array is
        // still uncertainty: the record might be the one claiming this binary,
        // and hashing it as self-managed would authorize replacing a binary
        // whose ownership was never proven.
        let dir = tempfile::tempdir().unwrap();
        let live = broken_cargo_root(
            dir.path(),
            Some("[v1]\n\"cargo-cleanme 0.1.3 (registry+https://example.invalid)\" = [1]\n"),
        );
        let provenance = classify_provenance_in(&live, None);
        assert_not_self_managed(
            &provenance,
            "a non-string executable element in an ancestor Cargo root",
        );
        assert!(
            matches!(provenance, Provenance::UnprovableOwnership { .. }),
            "expected UnprovableOwnership, got {provenance:?}"
        );
    }

    #[test]
    fn a_valid_executable_name_in_a_mixed_array_still_records_cargo_managed() {
        let dir = tempfile::tempdir().unwrap();
        let live = broken_cargo_root(
            dir.path(),
            Some(
                &real_crates_toml(PRODUCT, "0.1.3", &[PRODUCT])
                    .replace(&format!("[\"{PRODUCT}\"]"), &format!("[1, \"{PRODUCT}\"]")),
            ),
        );
        let provenance = classify_provenance_in(&live, Some(dir.path().to_path_buf()));
        assert!(
            matches!(&provenance, Provenance::CargoManaged { version, .. } if version == "0.1.3"),
            "a valid name must still be recorded: {provenance:?}"
        );
    }

    #[test]
    fn an_unrelated_malformed_entry_does_not_hide_a_valid_record() {
        // The mirror image: a broken entry for a *different* package must not
        // make the whole record unreadable, or the search would stop at a
        // refusal and never reach the valid cargo-cleanme entry after it.
        let dir = tempfile::tempdir().unwrap();
        let live = broken_cargo_root(
            dir.path(),
            Some(
                "[v1]\n\
                 \"broken-tool (registry+https://example.invalid)\" = 7\n\
                 \"cargo-cleanme 0.1.3 (registry+https://github.com/rust-lang/crates.io-index)\" \
                 = [\"cargo-cleanme\"]\n",
            ),
        );
        let provenance = classify_provenance_in(&live, Some(dir.path().to_path_buf()));
        assert!(
            matches!(&provenance, Provenance::CargoManaged { version, .. } if version == "0.1.3"),
            "a valid record after an unrelated broken entry was not found: {provenance:?}"
        );
    }

    #[test]
    fn a_cargo_record_in_an_unsupported_shape_is_uncertain_not_absent() {
        // A `.crates.toml` with no `v1` table. Its presence says "this is a
        // Cargo root"; reading it as "Cargo owns nothing" would be trusting an
        // assumption instead of the record.
        let dir = tempfile::tempdir().unwrap();
        let live = broken_cargo_root(dir.path(), Some("[v2]\n\"anything\" = []\n"));
        let provenance = classify_provenance_in(&live, Some(dir.path().to_path_buf()));
        assert_not_self_managed(&provenance, "a .crates.toml in an unsupported shape");
    }

    #[test]
    fn an_explicit_cargo_home_bin_with_a_missing_record_is_unprovable() {
        // Manager-sensitive by construction: the executable is inside a Cargo
        // home's `bin` and Cargo's record has gone missing entirely.
        let dir = tempfile::tempdir().unwrap();
        let live = broken_cargo_root(dir.path(), None);
        let provenance = classify_provenance_in(&live, Some(dir.path().to_path_buf()));
        assert_not_self_managed(&provenance, "a Cargo home bin with no record file");
        match provenance {
            Provenance::UnprovableOwnership { detail } => {
                assert!(detail.contains("no record file"), "{detail}");
            }
            other => panic!("expected UnprovableOwnership, got {other:?}"),
        }
    }

    #[test]
    fn an_ancestor_cargo_root_with_unreadable_metadata_is_unprovable() {
        // The `cargo install --root` shape, where the owning root is above the
        // executable rather than being the process CARGO_HOME.
        let dir = tempfile::tempdir().unwrap();
        let live = broken_cargo_root(dir.path(), Some("[[[ not toml at all\n"));
        let provenance = classify_provenance_in(&live, None);
        assert_not_self_managed(&provenance, "a --root install with unreadable metadata");
        assert!(
            matches!(provenance, Provenance::UnprovableOwnership { .. }),
            "expected UnprovableOwnership, got {provenance:?}"
        );
    }

    #[test]
    fn an_ancestor_cargo_root_with_a_dangling_record_symlink_is_unprovable() {
        // A dangling `.crates.toml` symlink is positive evidence of a Cargo
        // root even though its target is missing. Reading it as absence let the
        // ancestor walk fall through to hashing and replace a binary Cargo
        // still records.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let dir = tempfile::tempdir().unwrap();
            let live = broken_cargo_root(dir.path(), None);
            symlink(
                dir.path().join("missing-record.toml"),
                dir.path().join(".crates.toml"),
            )
            .unwrap();
            let provenance = classify_provenance_in(&live, None);
            assert_not_self_managed(&provenance, "a dangling .crates.toml symlink");
            match provenance {
                Provenance::UnprovableOwnership { detail } => {
                    assert!(detail.contains("dangling symlink"), "{detail}");
                }
                other => panic!("expected UnprovableOwnership, got {other:?}"),
            }

            // Control: a symlink to a real record is still read as the record.
            let target = dir.path().join("real-record.toml");
            std::fs::write(&target, real_crates_toml(PRODUCT, "0.1.3", &[PRODUCT])).unwrap();
            std::fs::remove_file(dir.path().join(".crates.toml")).unwrap();
            symlink(&target, dir.path().join(".crates.toml")).unwrap();
            let provenance = classify_provenance_in(&live, None);
            assert!(
                matches!(&provenance, Provenance::CargoManaged { version, .. } if version == "0.1.3"),
                "a symlink to a real record must still record ownership: {provenance:?}"
            );
        }
    }

    #[test]
    fn a_non_utf8_executable_name_in_a_cargo_root_is_unprovable() {
        // Cargo records are UTF-8, so a non-UTF-8 name cannot match. Linux-only:
        // other platforms may reject raw-byte names, invalidating the premise.
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::ffi::OsStrExt;
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let live = bin.join(std::ffi::OsStr::from_bytes(b"cargo-cleanme-\xff"));
            std::fs::write(&live, live_stub()).unwrap();
            std::fs::write(
                dir.path().join(".crates.toml"),
                real_crates_toml(PRODUCT, "0.1.3", &["cargo-cleanme"]),
            )
            .unwrap();
            let provenance = classify_provenance_in(&live, Some(dir.path().to_path_buf()));
            assert_not_self_managed(
                &provenance,
                "a non-UTF-8 executable name inside a Cargo root",
            );
        }
    }

    #[test]
    fn a_non_utf8_executable_name_under_an_ancestor_cargo_root_is_unprovable() {
        // The ancestor `--root` loop mapped `DoesNotClaim|Absent` to
        // `continue` and fell through to hashing, while the explicit-home
        // branch mapped the same `DoesNotClaim` to `Unprovable`. A non-UTF-8
        // name (`""` in `binary_name`) can never match a record, so both
        // paths must refuse.
        //
        // Linux only, like the explicit-home mirror: the premise is a
        // raw-byte file name on disk.
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::ffi::OsStrExt;
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let live = bin.join(std::ffi::OsStr::from_bytes(b"cargo-cleanme-\xff"));
            std::fs::write(&live, live_stub()).unwrap();
            std::fs::write(
                dir.path().join(".crates.toml"),
                real_crates_toml(PRODUCT, "0.1.3", &["cargo-cleanme"]),
            )
            .unwrap();
            // No explicit home: the ancestor walk must find the record above.
            let provenance = classify_provenance_in(&live, None);
            assert_not_self_managed(
                &provenance,
                "a non-UTF-8 executable name under an ancestor Cargo root",
            );
            assert!(
                matches!(provenance, Provenance::UnprovableOwnership { .. }),
                "expected UnprovableOwnership, got {provenance:?}"
            );
        }
    }

    #[test]
    fn a_symlinked_executable_is_unprovable_not_self_managed() {
        // Hashing through a symlink reported `self_managed` for a file
        // commit would refuse (`LiveDigestVerifier` maps symlink to `Foreign`).
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("local/bin");
            std::fs::create_dir_all(&bin).unwrap();
            let real = bin.join(PRODUCT);
            std::fs::write(&real, live_stub()).unwrap();
            let link = bin.join(format!("{PRODUCT}-link"));
            symlink(&real, &link).unwrap();
            let provenance = classify_provenance_in(&link, None);
            assert_not_self_managed(&provenance, "a symlinked executable");
            assert!(
                matches!(provenance, Provenance::UnprovableOwnership { .. }),
                "expected UnprovableOwnership, got {provenance:?}"
            );
        }
    }

    #[test]
    fn a_genuinely_self_managed_installer_layout_stays_self_managed() {
        // The invariant that stops the fix from over-correcting: an ordinary
        // installer-managed `.../bin/cargo-cleanme` with no Cargo evidence
        // anywhere above it must still be updatable, or the rule would have
        // broken every published install to fix a rarer case.
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let live = bin.join(PRODUCT);
        std::fs::write(&live, live_stub()).unwrap();
        let provenance = classify_provenance_in(&live, None);
        assert!(
            matches!(provenance, Provenance::VerifiableSelfManaged { .. }),
            "an installer layout with no Cargo evidence became {provenance:?}"
        );
    }

    #[test]
    fn the_cargo_root_search_cannot_miss_a_supported_layout() {
        // Supported layouts place Cargo's record at the root above bin/<exe>,
        // including nested container and hermetic roots; the bounded ancestor
        // search covers them.
        for nesting in 0..=CARGO_ROOT_SEARCH_DEPTH {
            let dir = tempfile::tempdir().unwrap();
            let mut root = dir.path().to_path_buf();
            for level in 0..nesting {
                root = root.join(format!("nest-{level}"));
            }
            std::fs::create_dir_all(&root).unwrap();
            let live = cargo_root_install(&root, "0.1.3");
            let roots = cargo_roots_above(&live);
            assert!(
                roots.contains(&root),
                "a Cargo root {nesting} level(s) above the executable was missed: {root:?}"
            );
            // The nearest candidate is always the executable's own parent, which
            // is the layout Cargo actually writes.
            assert_eq!(
                roots.first().map(|r| r.as_path()),
                live.parent().and_then(Path::parent),
                "the nearest candidate root is not the executable's parent"
            );
        }

        // And the search is bounded rather than a filesystem crawl. The count is
        // `min(bound, available ancestors)`, so a deep path must still produce no
        // more candidates than the bound allows -- asserted as an upper bound
        // rather than an equality, because a shallow path legitimately runs out
        // of ancestors before it runs out of budget.
        let deep = tempfile::tempdir().unwrap();
        let mut deep_root = deep.path().to_path_buf();
        for level in 0..24 {
            deep_root = deep_root.join(format!("deep-{level}"));
        }
        let deep_live = cargo_root_install(&deep_root, "0.1.3");
        let count = cargo_roots_above(&deep_live).len();
        assert!(
            count <= CARGO_ROOT_SEARCH_DEPTH + 1,
            "24 levels of nesting produced {count} candidate roots, above the {CARGO_ROOT_SEARCH_DEPTH} bound"
        );
    }

    #[test]
    fn a_mutating_run_on_forbidden_provenance_makes_zero_registry_requests() {
        // Work package D, observed rather than asserted in prose: the refused
        // run must not have contacted the version authority at all.
        for (label, record) in [
            ("malformed record", Some("[[[ not toml\n")),
            ("missing record", None),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let live = broken_cargo_root(dir.path(), record);
            let environment =
                FixtureEnvironment::new(live.clone(), "0.1.0").cargo_home(dir.path().to_path_buf());
            let environment = release(environment, "9.9.9", candidate_bytes("9.9.9"), None);
            let error = run(&environment, false).expect_err("must refuse before the registry");
            assert!(
                matches!(error, UpdateError::Provenance { .. }),
                "{label}: {error:?}"
            );
            let requested = environment.requested.borrow();
            assert!(
                requested.is_empty(),
                "{label}: a refused run still contacted {requested:?}"
            );
            // And the live bytes are untouched.
            assert_eq!(
                std::fs::read(&live).unwrap(),
                live_stub(),
                "{label}: a refused run modified the live executable"
            );
        }
    }

    #[test]
    fn a_dry_run_still_reports_a_candidate_and_names_the_real_provenance() {
        // `--dry-run` is not mutating, so it keeps the version-authority
        // lookup. What it must never do is report a candidate for an
        // installation a real run would refuse -- the ordering fix in Work
        // package D would be a lie if the dry run hid the refusal.
        let dir = tempfile::tempdir().unwrap();
        let live = broken_cargo_root(dir.path(), Some("[[[ not toml\n"));
        let environment =
            FixtureEnvironment::new(live.clone(), "0.1.0").cargo_home(dir.path().to_path_buf());
        let environment = release(environment, "9.9.9", candidate_bytes("9.9.9"), None);
        let plan = run(&environment, true).expect("a dry run still resolves a candidate");
        assert_eq!(plan.to_version, "9.9.9");
        assert!(
            matches!(plan.provenance, Provenance::UnprovableOwnership { .. }),
            "the dry run hid the provenance a real run would refuse on: {:?}",
            plan.provenance
        );
        let requested = environment.requested.borrow();
        assert!(
            !requested.is_empty(),
            "a dry run is expected to consult the version authority"
        );
        assert_eq!(
            std::fs::read(&live).unwrap(),
            live_stub(),
            "a dry run wrote to the live executable"
        );
    }

    #[test]
    fn a_recorded_cargo_root_beyond_the_cargo_home_is_still_refused_before_the_registry() {
        // 's `--root` success case must not regress: a real Cargo install
        // under `--root` is refused with the manager command and no network.
        let dir = tempfile::tempdir().unwrap();
        let live = cargo_root_install(dir.path(), "0.1.3");
        let elsewhere = tempfile::tempdir().unwrap();
        let environment =
            FixtureEnvironment::new(live, "0.1.3").cargo_home(elsewhere.path().to_path_buf());
        let environment = release(environment, "9.9.9", candidate_bytes("9.9.9"), None);
        let error = run(&environment, false).expect_err("a Cargo root must be refused");
        match error {
            UpdateError::Provenance {
                provenance: Provenance::CargoManaged { version, .. },
            } => assert_eq!(version, "0.1.3"),
            other => panic!("expected CargoManaged, got {other:?}"),
        }
        let requested = environment.requested.borrow();
        assert!(
            requested.is_empty(),
            "the refused --root install still contacted {requested:?}"
        );
    }

    #[test]
    fn the_published_installer_layout_is_not_mistaken_for_a_cargo_root() {
        // Published installs in ~/.local/bin or /usr/local/bin must remain
        // self-managed. A different package claiming our binary is a meaningful
        // near miss; the mirror case is a_cargo_record_that_omits_this_binary_does_not_claim_this_file.
        // Claim only when both package and binary match.
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".local").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let live = bin.join(PRODUCT);
        std::fs::write(&live, live_stub()).unwrap();

        std::fs::write(
            home.path().join(".crates.toml"),
            real_crates_toml("some-other-tool", "1.0.0", &[PRODUCT]),
        )
        .unwrap();

        assert!(
            matches!(
                classify_provenance_in(&live, None),
                Provenance::VerifiableSelfManaged { .. }
            ),
            "an installer placement was wrongly claimed by a neighbouring Cargo record"
        );
    }

    #[test]
    fn a_windows_exe_binary_name_matches_cargos_bare_record_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".crates.toml"),
            real_crates_toml(PRODUCT, "0.1.3", &[PRODUCT]),
        )
        .unwrap();
        for binary in [
            "cargo-cleanme.exe",
            "cargo-cleanme.EXE",
            "cargo-cleanme.Exe",
        ] {
            assert_eq!(
                read_cargo_record(dir.path(), PRODUCT, binary),
                CargoRecord::Recorded {
                    version: "0.1.3".to_owned()
                },
                "{binary} must still be claimed by Cargo's bare record name"
            );
        }
        // And the reverse spelling: a record that names the .exe still claims
        // the bare binary.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".crates.toml"),
            real_crates_toml(PRODUCT, "0.1.3", &["cargo-cleanme.exe"]),
        )
        .unwrap();
        assert_eq!(
            read_cargo_record(dir.path(), PRODUCT, PRODUCT),
            CargoRecord::Recorded {
                version: "0.1.3".to_owned()
            }
        );
        // A different executable still does not match, even with the suffix.
        assert!(matches!(
            read_cargo_record(dir.path(), PRODUCT, "cargo-cleanme-elsewhere.exe"),
            CargoRecord::DoesNotClaim { .. }
        ));
    }

    #[test]
    fn staging_cleanup_failure_keeps_the_receipt_when_the_update_did_not_commit() {
        let plan = UpdatePlan {
            from_version: "0.1.0".to_owned(),
            to_version: "0.2.0".to_owned(),
            target: "x86_64-unknown-linux-gnu".to_owned(),
            asset: "cargo-cleanme-x86_64-unknown-linux-gnu".to_owned(),
            tag: "v0.2.0".to_owned(),
            provenance: Provenance::VerifiableSelfManaged { digest: [0u8; 32] },
        };
        let staging = PathBuf::from("/tmp/cargo-cleanme-staging-test");

        // Committed + cleanup failure remains a Transaction error.
        let committed = finish_update_outcome(
            TransactionDisposition::Committed,
            "no failure".to_owned(),
            None,
            None,
            &staging,
            Err("Directory not empty".to_owned()),
            plan.clone(),
        )
        .expect_err("committed cleanup failure must be reported");
        let UpdateError::Transaction { detail } = committed else {
            panic!("committed cleanup failure must stay a Transaction error");
        };
        assert!(detail.contains("replaced"), "{detail}");
        assert!(detail.contains("staging directory"), "{detail}");
        assert!(detail.contains("Directory not empty"), "{detail}");

        // Non-committed + cleanup failure keeps the receipt and appends cleanup.
        for (disposition, label) in [
            (TransactionDisposition::RolledBack, "rolled_back"),
            (
                TransactionDisposition::RecoveryRequired,
                "recovery_required",
            ),
        ] {
            let error = finish_update_outcome(
                disposition,
                "candidate identity mismatch".to_owned(),
                Some(PathBuf::from("/tmp/retained-backup")),
                Some("restore failed".to_owned()),
                &staging,
                Err("Directory not empty".to_owned()),
                plan.clone(),
            )
            .expect_err("a non-committed update is an error");
            match error {
                UpdateError::Receipt {
                    disposition: actual,
                    detail,
                    recovery_path,
                    rollback_failure,
                } => {
                    assert_eq!(actual, label);
                    assert!(detail.contains("candidate identity mismatch"), "{detail}");
                    assert!(detail.contains("staging directory"), "{detail}");
                    assert!(detail.contains("Directory not empty"), "{detail}");
                    assert_eq!(
                        recovery_path.as_deref(),
                        Some(Path::new("/tmp/retained-backup"))
                    );
                    assert_eq!(rollback_failure.as_deref(), Some("restore failed"));
                }
                other => panic!("expected a receipt error, got {other:?}"),
            }
        }

        // Committed + clean staging still reports success.
        assert!(
            finish_update_outcome(
                TransactionDisposition::Committed,
                String::new(),
                None,
                None,
                &staging,
                Ok(()),
                plan,
            )
            .is_ok()
        );
    }

    #[test]
    fn a_cargo_record_that_omits_this_binary_does_not_claim_this_file() {
        // The record names the package but not the executable we are running.
        // Two `cargo install --root` layouts can share a root, and the value
        // list is what ties a record to a specific file.
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let live = bin.join(PRODUCT);
        std::fs::write(&live, live_stub()).unwrap();
        std::fs::write(
            dir.path().join(".crates.toml"),
            real_crates_toml(PRODUCT, "0.1.3", &["cargo-cleanme-elsewhere"]),
        )
        .unwrap();

        assert!(
            !matches!(
                classify_provenance_in(&live, None),
                Provenance::CargoManaged { .. }
            ),
            "a record for a different binary was used to claim this one"
        );
    }

    #[test]
    fn a_malformed_crates_toml_entry_does_not_hide_the_entry_after_it() {
        // `.crates.toml` is Cargo's file. One key we cannot parse -- a future
        // spec shape, say -- must not stop us reading the rest, or a Cargo
        // installation would quietly become unprovable and, on the pre-fix
        // detection, adoptable.
        //
        // The bad key has to land *inside* the `[v1]` table.
        let dir = tempfile::tempdir().unwrap();
        let live = {
            let bin = dir.path().join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let live = bin.join(PRODUCT);
            std::fs::write(&live, live_stub()).unwrap();
            live
        };
        // No version and no parenthesised source: unparseable as a spec string.
        let malformed = format!("\"{PRODUCT}\" = [\"{PRODUCT}\"]\n");
        let record = real_crates_toml(PRODUCT, "0.1.3", &[PRODUCT]);
        assert!(record.starts_with("[v1]\n"), "fixture shape changed");
        let spliced = record.replacen("[v1]\n", &format!("[v1]\n{malformed}"), 1);
        std::fs::write(dir.path().join(".crates.toml"), spliced).unwrap();

        assert!(
            matches!(
                classify_provenance_in(&live, None),
                Provenance::CargoManaged { .. }
            ),
            "an unparseable leading entry hid the real record"
        );
    }

    #[test]
    fn a_self_managed_installation_is_proven_by_its_digest() {
        let fx = fixture(&live_stub());
        let expected = eggup_core::hash_file(&fx.live).unwrap();
        match classify_provenance(&fx.live) {
            Provenance::VerifiableSelfManaged { digest } => assert_eq!(digest, expected),
            other => panic!("expected VerifiableSelfManaged, got {other:?}"),
        }
    }

    #[test]
    fn ownership_is_never_inferred_from_the_file_name() {
        // A file that merely *looks* like ours, in a directory that merely looks
        // like an install root, with a directory path it cannot be hashed from.
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("bin").join("cargo-cleanme");
        std::fs::create_dir_all(fake.parent().unwrap()).unwrap();
        std::fs::create_dir(&fake).unwrap();
        assert!(matches!(
            classify_provenance(&fake),
            Provenance::UnprovableOwnership { .. }
        ));
    }

    // ------------------------------------------------------------ transaction

    // ExactIdentityValidator executes the acquired candidate, so commit-path
    // fixtures use real scripts only on Unix; inert MZ bytes cannot exercise
    // that path on Windows. The executing cases are consequently
    // `#[cfg(unix)]`. The cases above them are not scoped, because they never
    // #[cfg(unix)]. The cases above them are not scoped, because they never
    // execute anything: planning, ownership, and refusal use fixtures and run
    // everywhere. Windows commit-path evidence must come from a live rehearsal
    // with a real release, not an unexecutable fixture.
    #[cfg(unix)]
    #[test]
    fn a_busy_executable_is_retried_and_a_real_failure_is_not() {
        // The kernel's `ETXTBSY` says the machine was busy, not that the
        // candidate is wrong, so it is repeated. Every other failure is
        // reported at once: repeating it would only delay the report.
        let busy = || eggup_core::Error::Io {
            operation: "spawning bounded candidate",
            source: std::io::Error::from_raw_os_error(ETXTBSY),
        };

        let mut calls = 0;
        let result = retry_while_busy(|| {
            calls += 1;
            if calls < 3 { Err(busy()) } else { Ok(42) }
        });
        assert_eq!(result.ok(), Some(42));
        assert_eq!(calls, 3, "the busy execution is retried, not reported");

        let mut calls = 0;
        let result: eggup_core::Result<()> = retry_while_busy(|| {
            calls += 1;
            Err(eggup_core::Error::CandidateExecution(
                "wrong identity".to_owned(),
            ))
        });
        assert!(result.is_err());
        assert_eq!(calls, 1, "a real failure is not retried");

        let mut calls = 0;
        let result: eggup_core::Result<()> = retry_while_busy(|| {
            calls += 1;
            Err(busy())
        });
        assert!(result.is_err());
        assert_eq!(
            calls, CANDIDATE_EXECUTION_ATTEMPTS,
            "a permanently busy executable is reported, not retried forever"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_verified_candidate_replaces_the_live_binary() {
        let fx = fixture(&live_stub());
        let candidate = candidate_bytes("0.2.0");
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        let environment = release(base, "0.2.0", candidate.clone(), None);
        let plan = run(&environment, false).expect("update commits");
        assert_eq!(plan.to_version, "0.2.0");
        assert_eq!(std::fs::read(&fx.live).unwrap(), candidate);
    }

    #[cfg(unix)]
    #[test]
    fn a_checksum_mismatch_leaves_the_live_binary_untouched() {
        let fx = fixture(&live_stub());
        let before = std::fs::read(&fx.live).unwrap();
        let asset = asset_for_target(host_target().unwrap()).unwrap();
        let tag = "v0.2.0";
        let environment = FixtureEnvironment::new(fx.live.clone(), "0.1.0")
            .respond(
                &crates_io_metadata_url(),
                br#"{"crate":{"max_stable_version":"0.2.0"}}"#.to_vec(),
            )
            .respond(
                &FixtureEnvironment::asset_url(tag, &format!("{asset}.sha256")),
                format!("{}  {asset}\n", "0".repeat(64)).into_bytes(),
            )
            .respond(
                &FixtureEnvironment::asset_url(tag, asset),
                candidate_bytes("0.2.0"),
            );
        let error = run(&environment, false).expect_err("mismatch must fail");
        assert!(
            matches!(error, UpdateError::Transaction { .. }),
            "{error:?}"
        );
        assert_eq!(std::fs::read(&fx.live).unwrap(), before);
    }

    #[cfg(unix)]
    #[test]
    fn a_candidate_reporting_the_wrong_version_is_rejected_before_commit() {
        let fx = fixture(&live_stub());
        let before = std::fs::read(&fx.live).unwrap();
        // Registry and sidecar agree; the *bytes* lie about who they are.
        let lying = candidate_bytes("6.6.6");
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        let environment = release(base, "0.2.0", lying.clone(), None);
        let error = run(&environment, false).expect_err("wrong identity must fail");
        let text = error.to_string();
        assert!(text.contains("0.2.0"), "{text}");
        assert_eq!(std::fs::read(&fx.live).unwrap(), before);
    }

    #[cfg(unix)]
    #[test]
    fn a_sidecar_naming_a_different_asset_is_rejected() {
        let fx = fixture(&live_stub());
        let before = std::fs::read(&fx.live).unwrap();
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        // Sidecar digest is correct for these bytes, but it is evidence for a
        // different file, so it must not authorize this download.
        let environment = release(
            base,
            "0.2.0",
            candidate_bytes("0.2.0"),
            Some("cargo-cleanme-some-other-target"),
        );
        let error = run(&environment, false).expect_err("mismatched sidecar must fail");
        assert!(
            matches!(error, UpdateError::ReleaseEvidence { .. }),
            "{error:?}"
        );
        assert_eq!(std::fs::read(&fx.live).unwrap(), before);
    }

    /// Require sidecar asset-name binding before fetching bytes; mismatched
    /// evidence must not trigger a full asset transfer.
    #[cfg(unix)]
    #[test]
    fn a_sidecar_naming_a_different_asset_is_rejected_before_the_asset_is_fetched() {
        let fx = fixture(&live_stub());
        let before = std::fs::read(&fx.live).unwrap();
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        let environment = release(
            base,
            "0.2.0",
            candidate_bytes("0.2.0"),
            Some("cargo-cleanme-some-other-target"),
        );
        let asset = asset_for_target(host_target().unwrap()).unwrap();
        let asset_url = FixtureEnvironment::asset_url("v0.2.0", asset);
        let error = run(&environment, false).expect_err("mismatched sidecar must fail");
        assert!(
            matches!(error, UpdateError::ReleaseEvidence { .. }),
            "{error:?}"
        );
        assert_eq!(std::fs::read(&fx.live).unwrap(), before);
        let requested = environment.requested.borrow();
        assert!(
            !requested.iter().any(|url| url == &asset_url),
            "the asset was fetched before the sidecar was bound to it: {requested:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_absent_release_asset_is_not_replaced_with_anything() {
        let fx = fixture(&live_stub());
        let before = std::fs::read(&fx.live).unwrap();
        let asset = asset_for_target(host_target().unwrap()).unwrap();
        let environment = FixtureEnvironment::new(fx.live.clone(), "0.1.0")
            .respond(
                &crates_io_metadata_url(),
                br#"{"crate":{"max_stable_version":"0.2.0"}}"#.to_vec(),
            )
            .respond(
                &FixtureEnvironment::asset_url("v0.2.0", &format!("{asset}.sha256")),
                format!("{}  {asset}\n", sha2_digest(&candidate_bytes("0.2.0"))).into_bytes(),
            )
            .absent(&FixtureEnvironment::asset_url("v0.2.0", asset));
        let error = run(&environment, false).expect_err("absent asset must fail");
        assert!(
            matches!(error, UpdateError::ReleaseEvidence { .. }),
            "{error:?}"
        );
        assert_eq!(std::fs::read(&fx.live).unwrap(), before);
    }

    /// Unreliable process-wide leak-scan premise: parallel fixtures share this
    /// prefix, so another transaction can make this scan pass or fail. Never
    /// use it as a leak check.
    #[cfg_attr(not(unix), allow(dead_code))]
    fn process_wide_staging_paths() -> Vec<PathBuf> {
        let mut found = Vec::new();
        if let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("cargo-cleanme-update-test-") {
                    found.push(entry.path());
                }
            }
        }
        found
    }

    #[cfg(unix)]
    #[test]
    fn staging_is_cleaned_up_on_success_and_on_failure() {
        // Failure path: the candidate reports the wrong version, so the
        // transaction aborts after staging. Its staging directory must be gone
        // all the same.
        let fx = fixture(&live_stub());
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        let environment = release(base, "0.2.0", candidate_bytes("6.6.6"), None);
        let _ = run(&environment, false);
        environment.assert_no_staging_leak("failed transaction");

        // Success path.
        let fx = fixture(&live_stub());
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        let environment = release(base, "0.2.0", candidate_bytes("0.2.0"), None);
        run(&environment, false).expect("update commits");
        environment.assert_no_staging_leak("successful transaction");
    }

    /// Cleanup failure reaches the caller even after commit: up to
    /// MAX_ARTIFACT_BYTES may remain staged. Preserve the committed outcome, but
    /// do not report success when cleanup failed. Unix-only commit path executes
    /// a real script.
    #[cfg(unix)]
    #[test]
    fn a_staging_cleanup_failure_is_reported_not_swallowed() {
        let fx = fixture(&live_stub());
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        let environment = release(base, "0.2.0", candidate_bytes("0.2.0"), None)
            .failing_cleanup("Directory not empty");
        let error = run(&environment, false)
            .expect_err("a transaction that could not clean up must not report success");

        assert!(
            environment.cleanup_calls() > 0,
            "premise: production must have reached the cleanup callback, \
             otherwise this case proves nothing about a failed cleanup"
        );
        let UpdateError::Transaction { detail } = &error else {
            panic!("expected a transaction error, got {error:?}");
        };
        assert!(
            detail.contains("staging directory") && detail.contains("Directory not empty"),
            "the failure must name the directory and the reason it survived: {detail}"
        );
        assert!(
            detail.contains(
                &environment.created_staging.borrow()[0]
                    .display()
                    .to_string()
            ),
            "the failure must name the directory it could not remove: {detail}"
        );
        // The executable *was* replaced: the error is about the leftovers, not
        // about a failed commit, and the two claims must not be confused.
        assert_eq!(
            std::fs::read(&fx.live).unwrap(),
            candidate_bytes("0.2.0"),
            "the commit is the more important fact and still happened"
        );
        for path in environment.leaked_staging() {
            let _ = std::fs::remove_dir_all(path);
        }
    }

    /// Failure text follows the receipt: rollback restored the old executable,
    /// so the message must not claim it was replaced.
    #[test]
    fn the_staging_cleanup_message_follows_the_receipt_disposition() {
        let committed = disposition_claim(TransactionDisposition::Committed);
        assert!(
            committed.contains("replaced"),
            "a committed transaction did replace the executable: {committed}"
        );
        let rolled_back = disposition_claim(TransactionDisposition::RolledBack);
        assert!(
            rolled_back.contains("restored"),
            "a rolled-back transaction restored the previous executable: {rolled_back}"
        );
        assert!(
            !rolled_back.contains("replaced"),
            "a rolled-back transaction did not replace the executable: {rolled_back}"
        );
        let recovery = disposition_claim(TransactionDisposition::RecoveryRequired);
        assert!(
            !recovery.contains("replaced"),
            "an unrecovered transaction did not replace the executable: {recovery}"
        );
    }

    /// Keep the retained backup path and rollback failure in the error so the
    /// operator can recover the previous binary.
    #[test]
    fn a_receipt_error_carries_the_retained_backup_and_the_rollback_failure() {
        let error = UpdateError::Receipt {
            disposition: "recovery_required",
            detail: "the install failed and the restoration did not complete".to_owned(),
            recovery_path: Some(PathBuf::from("/tmp/cargo-cleanme-recovery")),
            rollback_failure: Some("could not restore backup for cargo-cleanme".to_owned()),
        };
        let rendered = error.to_string();
        assert!(
            rendered.contains("/tmp/cargo-cleanme-recovery"),
            "the retained backup must be named: {rendered}"
        );
        assert!(
            rendered.contains("could not restore backup"),
            "the rollback failure must be reported: {rendered}"
        );
        assert!(
            rendered.contains("recovery_required"),
            "the disposition must be reported: {rendered}"
        );
    }

    /// The staging directory is private to its owner.
    /// A default mode could expose or let another user replace the candidate
    /// before verification; create it owner-private from the start.
    #[cfg(unix)]
    #[test]
    fn the_staging_directory_is_private_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("staging");
        create_private_dir(&path).expect("a private staging directory");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o700,
            "the staging directory must be owner-only, got {mode:o}"
        );
    }

    /// Negative control: leave this fixture's staging directory after cleanup
    /// and require the owned-path check to find it. Callback invocation and path
    /// existence are separate evidence; clearing memory alone proves no cleanup.
    #[test]
    fn a_deliberately_leaked_staging_path_is_still_reported() {
        let fx = fixture(&live_stub());
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        let environment = release(base, "0.2.0", candidate_bytes("6.6.6"), None).leaking_staging();
        let _ = run(&environment, false);

        assert!(
            environment.cleanup_calls() > 0,
            "premise: production must still have reached the cleanup callback, \
             otherwise this case proves nothing about a leaked path"
        );
        let leaked = environment.leaked_staging();
        assert_eq!(
            leaked,
            environment.created_staging.borrow().clone(),
            "the leak check must report exactly the paths this fixture created"
        );
        for path in leaked {
            let _ = std::fs::remove_dir_all(path);
        }
    }

    /// Hold another fixture's same-prefix staging directory during this run.
    /// The subject must pass its owned-path check while the process-wide scan
    /// sees the foreign path.
    #[cfg(unix)]
    #[test]
    fn a_foreign_staging_directory_is_not_evidence_of_a_leak() {
        let foreign = unique("cargo-cleanme-update-test");
        std::fs::create_dir_all(&foreign).unwrap();
        assert!(
            process_wide_staging_paths().contains(&foreign),
            "premise: the historical process-wide scan must see the foreign \
             directory, or this case proves nothing about the old detector"
        );

        let fx = fixture(&live_stub());
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        let environment = release(base, "0.2.0", candidate_bytes("0.2.0"), None);
        run(&environment, false).expect("update commits");

        // The subject completed correctly and left nothing of its own behind,
        // even though a same-prefix foreign path was live the whole time.
        environment.assert_no_staging_leak("subject beside a foreign staging path");
        assert!(
            process_wide_staging_paths().contains(&foreign),
            "premise: the foreign directory must still be live, or the \
             concurrency control did not test anything"
        );

        let _ = std::fs::remove_dir_all(&foreign);
    }

    #[test]
    fn a_dry_run_downloads_nothing() {
        let fx = fixture(&live_stub());
        let base = FixtureEnvironment::new(fx.live.clone(), "0.1.0");
        let environment = release(base, "0.2.0", candidate_bytes("0.2.0"), None);
        run(&environment, true).expect("dry run resolves");
        let requested = environment.requested.borrow();
        assert_eq!(
            requested.len(),
            1,
            "dry run fetched more than metadata: {requested:?}"
        );
        assert_eq!(requested[0], crates_io_metadata_url());
    }

    // --------------------------------------------------------------- contract

    #[test]
    fn the_published_target_table_matches_the_eggpack_contract() {
        // This table must match the release contract's five targets. The contract
        // may be absent from published/vendor trees; skip only then, and fail if
        // present but unreadable.
        let contract_path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/release/eggpack/distribution.toml"
        );
        let contract = match std::fs::read_to_string(contract_path) {
            Ok(contract) => contract,
            Err(error) => {
                assert!(
                    !std::path::Path::new(contract_path).exists(),
                    "the distribution contract is unreadable: {error}"
                );
                return;
            }
        };
        for (triple, asset) in PUBLISHED_TARGETS {
            assert!(
                contract.contains(&format!("triple = \"{triple}\"")),
                "{triple} is missing from the contract"
            );
            // The contracted asset template is `{product}-{target}` with an
            // `.exe` suffix on Windows; expanding it here must reproduce the
            // compiled-in name exactly.
            let expected = if triple.ends_with("-pc-windows-msvc") {
                format!("cargo-cleanme-{triple}.exe")
            } else {
                format!("cargo-cleanme-{triple}")
            };
            assert_eq!(
                *asset, expected,
                "asset name for {triple} is not the contracted expansion"
            );
        }
        assert_eq!(PUBLISHED_TARGETS.len(), 5);
    }

    #[test]
    fn versions_order_numerically_not_lexically() {
        use std::cmp::Ordering;
        assert_eq!(
            compare_release_versions("0.1.10", "0.1.9"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_release_versions("0.10.0", "0.9.9"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_release_versions("1.0.0", "1.0.0"),
            Some(Ordering::Equal)
        );
        assert_eq!(
            compare_release_versions("0.1.0", "0.2.0"),
            Some(Ordering::Less)
        );
        for bad in [
            ("1.2", "1.2.0"),
            ("1.2.3-rc.1", "1.2.3"),
            ("x", "1.2.3"),
            // A build suffix is not a plain release. `+1` parses as the number
            // one, so `+1.0.0` used to order *above* `0.9.0` — a build
            // metadata version compared as if it were a release.
            ("+1.0.0", "0.9.0"),
        ] {
            assert_eq!(compare_release_versions(bad.0, bad.1), None, "{bad:?}");
        }
    }

    /// Both predicates must agree on plain releases; build metadata must not be
    /// ordered against a published stable version.
    #[test]
    fn the_version_predicates_agree_about_plain_releases() {
        for version in [
            "1.0.0",
            "0.2.10",
            "10.20.30",
            "1.2.3-rc.1",
            "1.2.3+build",
            "+1.0.0",
            "1.2",
            "1.2.3.4",
            "x",
            "",
            "1..0",
            "1.2.",
        ] {
            assert_eq!(
                is_release_version(version),
                compare_release_versions(version, "1.0.0").is_some(),
                "{version:?}: the two predicates disagree"
            );
        }
    }

    #[test]
    fn a_newer_local_build_is_never_downgraded() {
        // Regression guard: `update` reached the registry, found 0.1.0, and
        // offered to "update" a 0.1.1 build down to 0.1.0. Found by the live
        // release smoke, not by a fixture.
        let base = FixtureEnvironment::new(PathBuf::from("/nonexistent"), "0.1.1");
        let environment = release(base, "0.1.0", candidate_bytes("0.1.0"), None);
        match run(&environment, true) {
            Err(UpdateError::NewerThanPublished { current, published }) => {
                assert_eq!(current, "0.1.1");
                assert_eq!(published, "0.1.0");
            }
            other => panic!("expected NewerThanPublished, got {other:?}"),
        }
    }

    #[test]
    fn an_older_published_version_is_not_offered_to_a_matching_build() {
        // A build that is exactly the published version is already current.
        let base = FixtureEnvironment::new(PathBuf::from("/nonexistent"), "0.1.0");
        let environment = release(base, "0.1.0", candidate_bytes("0.1.0"), None);
        assert!(matches!(
            run(&environment, true),
            Err(UpdateError::AlreadyCurrent { .. })
        ));
    }

    #[test]
    fn the_production_transport_identifies_itself_descriptively() {
        // The registry requires a descriptive User-Agent, and fixtures never
        // contact it. Assert the transport identifies this product rather than
        // modeling registry policy in a fixture.
        let environment =
            HttpEnvironment::new().expect("the production transport must be constructible");
        let agent = environment.transport.config().user_agent.clone();
        assert!(
            agent.contains(PRODUCT),
            "the update User-Agent must name the product, got {agent:?}"
        );
        assert!(
            !agent.starts_with("curl/") && agent != *"",
            "the update User-Agent must not be a generic tool name, got {agent:?}"
        );
        assert_eq!(agent, USER_AGENT);
        // A bare token is exactly what a registry rejects.
        assert!(
            agent.contains('/') && agent.contains(' '),
            "expected a descriptive agent, got {agent:?}"
        );
    }

    #[test]
    fn the_version_authority_url_is_https_and_product_scoped() {
        let url = crates_io_metadata_url();
        assert!(url.starts_with("https://"), "{url}");
        assert!(url.ends_with(PRODUCT), "{url}");
    }

    #[test]
    fn release_urls_are_constructed_from_the_tag_and_contracted_asset() {
        let asset = asset_for_target(host_target().unwrap()).unwrap();
        let url = release_asset_url("v9.9.9", asset);
        assert!(url.starts_with("https://github.com/dbowm91/cargo-cleanme/releases/download/"));
        assert!(url.ends_with(asset), "{url}");
        // No traversal or injection is possible from a validated tag.
        assert!(!url.contains(".."), "{url}");
    }

    #[test]
    fn the_host_target_has_a_contracted_asset() {
        let target = host_target().expect("the CI hosts are all published");
        assert!(
            asset_for_target(target).is_some(),
            "{target} has no contracted asset"
        );
    }

    #[test]
    fn staging_cleanup_warning_escapes_path_and_detail() {
        let warning = staging_cleanup_warning(
            Path::new("/tmp/\u{1b}stage\u{202e}"),
            "cleanup failed\nnext line",
        );
        assert!(
            warning.starts_with("cargo-cleanme: staging directory "),
            "the warning keeps its human prefix: {warning:?}"
        );
        assert!(warning.contains("\\u{1b}"), "{warning:?}");
        assert!(warning.contains("\\u{202e}"), "{warning:?}");
        assert!(warning.contains("\\u{a}"), "{warning:?}");
        assert!(!warning.contains('\u{1b}'), "{warning:?}");
        assert!(!warning.contains('\u{202e}'), "{warning:?}");
        assert_eq!(warning.lines().count(), 1, "{warning:?}");
    }
}
