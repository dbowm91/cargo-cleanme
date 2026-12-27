# Domain & Errors — the vocabulary everything else speaks

> Component deep dive · part of the [architecture overview](overview.md)

Covers three files: `src/domain.rs` (507 lines), `src/error.rs` (17 lines),
`src/lib.rs` (16 lines).

---

## 1. Responsibility

**What these modules own.** `domain.rs` is the single place where the crate's
nouns are defined: what was asked for (`ScanRequest`, `EffectiveScanPolicy`),
what a workspace is (`ResolvedWorkspace`, `OutputSet`, `OutputRoot`), what a
candidate for deletion is (`PhysicalOutputGroup`), and — most importantly — the
vocabulary of *safety* (`OutputOwnershipClass`, `UnknownCapability`,
`DiagnosticCategory`, `ScanDiagnostic`, `UnresolvedOwnershipParticipant`).
`error.rs` owns the one error type the binary propagates, `AppError`, whose six
variants are the complete set of ways a run can fail fatally. `lib.rs` owns
nothing but the list of `pub mod` declarations. Together they are the
vocabulary; `discovery`, `workspace`, `traverse`, `cleanup`, `output` and
`report` are the verbs.

**What they deliberately do not own.** There is no behaviour here beyond
formatting and merging: no filesystem access, no subprocess spawning, no policy
decision, no I/O, no serialization. `domain.rs`'s only imports are
`std::path::PathBuf` and `std::time::{Duration, SystemTime}` (`domain.rs:1-4`);
`error.rs`'s only import is `thiserror::Error` (`error.rs:1`). Neither file
contains `use crate::` or `use super::` **outside a `#[cfg(test)]` module** —
the one `use super::*;` is `domain.rs:481`, inside the module that holds the
file's single test — so this is still a verifiable leaf, and the load-bearing
structural claim in [the overview](overview.md) §5.1. The safety vocabulary has no
compile-time dependency on the machinery that could be tempted to misuse it.
Three absences are conspicuous: the cleanup-side report type `CleanReport`
lives in `cleanup.rs:438`, not here; Cargo version → capability *derivation*
lives in `workspace.rs:224-253` even though the capability *types* live here;
and `Serialize` is derived on no domain type — the JSON contract belongs to
`output.rs`, which maps domain structs to DTOs by hand.

---

## 2. Public surface

### 2.1 `domain.rs` — request, scope and policy

| Item | Kind | Meaning |
|---|---|---|
| `ScanRequest` | struct | Raw user intent for `policy::resolve`: `cli_root: Option<PathBuf>`, `full: bool` (`domain.rs:7-10`). |
| `ScanScope` | enum | The *resolved* discovery boundary (`domain.rs:12-18`). |
| `DiscoveryFilters` | enum | Whether ignore rules apply to the walk (`domain.rs:20-26`). |
| `EffectiveScanPolicy` | struct | `recency: Duration` + `scope` + `discovery_filters` (`domain.rs:28-32`). |

| Enum | Variant | Meaning |
|---|---|---|
| `ScanScope` | `Explicit(PathBuf)` | One user-named root; forces `DiscoveryFilters::Bypassed` (`policy.rs:43`). |
| | `ExplicitRoots(Vec<PathBuf>)` | Several explicit roots forming one boundary; doc comment restricts it to *cleanup only* (`domain.rs:14`). Constructed only at `cleanup.rs:1397`, `cleanup.rs:1863` and `cleanup.rs:3320`. |
| | `Global(Vec<PathBuf>)` | Machine-wide discovery roots (`policy.rs:23`). |
| | `Routine(Vec<PathBuf>)` | The learned-root set from the state file (`policy.rs:46`). |
| `DiscoveryFilters` | `Active { ignore, unignore }` | `Vec<String>` patterns and `Vec<PathBuf>` re-inclusions, handed to the walker (`discovery.rs:414-417`). |
| | `Bypassed` | No filtering; used for explicit and cleanup-internal scans. |

### 2.2 `domain.rs` — project and activity

| Item | Kind | Meaning |
|---|---|---|
| `DiscoveredProject` | struct | Manifest + logical/target paths (`domain.rs:34-38`). **Never constructed or referenced anywhere in `src/` or `tests/`.** |
| `ActivityState` | enum | `Active` / `Inactive` / `Uncertain` (`domain.rs:40-44`). **Never referenced outside its own definition** — inactivity is enforced by a cutoff comparison plus `GroupSkipReason` (`workspace.rs:1889-1899`). |
| `SizeMetric` | enum | `Allocated` (block-rounded) or `Apparent` (logical length) (`domain.rs:46-49`). Selected by `#[cfg]`: `Allocated` on unix/windows (`workspace.rs:2145-2153`). |

### 2.3 `domain.rs` — diagnostics (the uncertainty channel)

| Item | Kind | Meaning |
|---|---|---|
| `DiagnosticSeverity` | enum | `Info` / `Warning` / `Error` (`domain.rs:51-55`). |
| `ScanDiagnostic` | struct | `severity`, `category`, `path: Option<PathBuf>`, `message` (`domain.rs:80-85`). |
| `DiagnosticCategory` | enum | The closed set of *why we might be wrong* (`domain.rs:68-78`). |

| `DiagnosticCategory` | Meaning |
|---|---|
| `PermissionDenied` | The walk could not read a directory. |
| `Vanished` | A path disappeared between discovery and inspection. |
| `Metadata` | Metadata could not be established. |
| `InvalidEntry` | A directory entry is malformed (bad name, wrong file type). |
| `PlatformRoot` | A root is a filesystem root or otherwise not a real project root; at `Error` severity this makes a Full scan incomplete (`main.rs:1743-1747`). |
| `CandidateUncertain` | A *candidate* was dropped or refused: source-tree overlap, filesystem-root target, unmeasurable output. |
| `OutOfScope` | ADR 007: an unprovable participant *outside* the selected proof boundary. Reported, never blocking; informational by construction (`domain.rs:75-77`, raised at `cleanup.rs:2739-2749`). |

`DiagnosticSeverity::as_str(self) -> &'static str` (`domain.rs:59-65`) maps to
`"info"` / `"warning"` / `"error"`. Its doc comment gives the reason it exists:
the JSON contract must not depend on `Debug` formatting.

### 2.4 `domain.rs` — workspace and output identity

| Item | Kind | Meaning |
|---|---|---|
| `WorkspaceId(pub PathBuf)` | newtype | Stable identity: the canonical workspace root. Derives `Hash`/`Ord` so it can key maps and sort (`domain.rs:96-97`). |
| `WorkspaceMember` | struct | `manifest_path` + `source_root` of one member (`domain.rs:100-103`). |
| `WorkspacePackage` | struct | Package identity for selector validation; doc comment forbids resolving specs by filesystem substring or target-dir inference (`domain.rs:105-113`). |
| `CargoBuildDirCapability` | enum | `Unavailable` / `Equal` / `Distinct` / `Unknown` (`domain.rs:116-125`). |
| `CargoCapabilities` | struct | `build_dir` + evidence flags `metadata_had_build_directory`, `env_build_dir_set` (`domain.rs:128-132`). |
| `CargoCleanCapabilities` | struct | `profile_selector`, `package_selector`, both defaulting `false` (`domain.rs:135-138`). |
| `OutputRootKind` | enum | `Target` or `Build` (`domain.rs:141-144`). |
| `OutputRoot` | struct | One probed output root: `kind`, `logical_path`, `physical_path: Option`, `exists`, `is_symlink` (`domain.rs:157-163`). |
| `OutputSet` | struct | Exactly the pair `target` + `build` (`domain.rs:166-169`). |
| `ResolvedWorkspace` | struct | A workspace proven by successful `cargo metadata`: id, root, root manifest, members, packages, `OutputSet`, `CargoCapabilities` (`domain.rs:172-180`). |

`CargoBuildDirCapability` variants carry their justification in doc comments
(`domain.rs:117-124`): `Unavailable` = pre-1.91 metadata with no
`build_directory` and no env evidence; `Equal` = modern Cargo reports
target == build; `Distinct` = reports them separately; `Unknown` = malformed,
unknown or env-only evidence, handled conservatively. Derivation:
`workspace.rs:231-236`.

### 2.5 `domain.rs` — coverage ("we could not prove everything")

| Item | Kind | Meaning |
|---|---|---|
| `UnknownCapability` | enum | What an unresolved manifest proves about its own byte-ownership: `RefusedByCargo` (Cargo ran and refused the manifest — it owns no bytes) or `Unproven` (byte-capability unproven, so it merges everything) (`domain.rs:193-194`). |
| `UnresolvedOwnershipParticipant` | struct | `manifest: PathBuf`, `stage: &'static str`, `reason: String`, `capability: UnknownCapability` — a discovered manifest no successful Cargo response covered (`domain.rs:198-203`). `stage` ∈ `"locate"` / `"metadata"` / `"identity"`. |
| `ResolutionCoverage` | struct | `workspaces` + `unresolved` + `discovered_manifest_count: usize` (`domain.rs:207-211`). `Default`-able, so an empty coverage is constructible. |

`stage` and `capability` are **recorded where the failure is classified**, not
re-parsed from the diagnostic text (`workspace.rs:1061-1073`): the resolver
keeps an `unresolved_stage` map and stamps each participant as the diagnostic
is pushed. A copy-edit to a diagnostic message therefore cannot silently
reclassify a participant. The `reason` string, by contrast, *is* still parsed
for the believed owner (`workspace.rs:529-536`) — that is a separate, narrower
concern, covered in §3.8.

### 2.6 `domain.rs` — ownership, report, counters

| Item | Kind | Meaning |
|---|---|---|
| `OutputOwnershipClass` | enum | `PrivateBounded` / `ExternalUnproven` / `Shared` / `Uncertain` (`domain.rs:254-259`). |
| `PhysicalOutputGroup` | struct | A measured group, pre-report: `covering_roots`, `physical_paths`, `display_path`, `owners: Vec<WorkspaceId>`, `ownership`, `bytes`, `metric`, `newest_mtime`, `artifact_entries`, `uncertain` (`domain.rs:274-287`). |
| `EligibleOutputGroup` | struct | The report projection: same identity/size fields, but `workspace_roots: Vec<PathBuf>` instead of `owners`, and **no `covering_roots`, no `uncertain`** (`domain.rs:290-299`). |
| `ScanReport` | struct | `groups: Vec<EligibleOutputGroup>`, `diagnostics`, `discovered: u64`, `visited_entries: u64`, `counters: ScanCounters` (`domain.rs:87-93`). Rendered by mutable reference (`report.rs:128`). |
| `ScanCounters` | struct | 35 `u64` fields spanning prune attribution, Cargo call counts, gate exits, per-phase timings (`domain.rs:306-350`). |
| `elapsed_nanos(Duration) -> u64` | free fn | Saturating `Duration` → nanosecond conversion (`domain.rs:365-371`). |

`impl` blocks in `domain.rs`:

| Method | Signature | Notes |
|---|---|---|
| `DiagnosticSeverity::as_str` | `self -> &'static str` | `domain.rs:59`. Used at `output.rs:139`. |
| `OutputOwnershipClass::label` | `self -> &'static str` | `domain.rs:262`: `private` / `external-unproven` / `shared` / `uncertain`. Used at `report.rs:147`, `cleanup.rs:836`, `cleanup.rs:1150`, `cleanup.rs:3607`, `output.rs:132`, `output.rs:186`. |
| `ScanCounters::stats_line` | `&self -> String` | `domain.rs:363`. The `key=value` scan line. It *fuses* two fields into one key: `empty_skipped` = `empty_no_output_skipped + missing_output_skipped` (`domain.rs:373-378`). |
| `ScanCounters::timings_line` | `&self -> String` | `domain.rs:380`. Six phases as `ms`, 2 decimals. |
| `ScanCounters::merge_proof` | `&mut self, proof: &ScanCounters` | `domain.rs:435-454`. Six `saturating_add`s into `proof_*` fields only. |
| `ScanCounters::proof_stats_line` | `&self -> String` | `domain.rs:425-430`. Adds `proof_workspaces_refreshed` and `proof_metadata_peak`. |
| `ScanCounters::proof_timings_line` | `&self -> String` | `domain.rs:435`. Four proof phases as `ms`. |

### 2.7 `error.rs` — `AppError`

`#[derive(Debug, Error)]` from `thiserror` (`error.rs:2-16`).

| Variant | Fields | `Display` | Constructed at |
|---|---|---|---|
| `Config` | `String` | `configuration error: {0}` | `config.rs` ×18, `main.rs` ×15, `cleanup.rs` ×4, `discovery.rs` ×2, `policy.rs` ×2 |
| `InvalidRoot` | `{ path: String, reason: String }` | `invalid scan root {path}: {reason}` | `cleanup.rs` ×6, `policy.rs` ×4, `cli.rs` ×1 |
| `Io` | `#[from] std::io::Error` | `I/O error: {0}` | `config.rs` ×2 (explicitly wrapped, not `?`-converted) |
| `Scan` | `String` | `scanner failed: {0}` | **never constructed** |
| `Provenance` | `String` | `self-update refused: {0}` | `update.rs` ×1 |
| `Update` | `String` | `self-update failed: {0}` | `update.rs` ×1 |

`Io` is the only variant with `#[from]`, so it is the only one that
`?`-converts implicitly from `std::io::Error` — though in practice both `Io`
sites wrap the error by hand (`config.rs:417`, `config.rs:474`) so the
step-specific message survives. `AppError` implements no other trait the crate
relies on — notably no `Clone`/`PartialEq` — so it cannot be embedded in a
comparable struct or asserted on directly. Text is printed through `fatal_human_message` at `main.rs:34`,
prefixed `cargo-cleanme: ` and escaped onto one line, then mapped to exit
code `2` at `main.rs:36`. A `--format log` invocation instead writes one
bounded typed line
(`main.rs:29-32`).

### 2.8 `lib.rs` — the module manifest

Sixteen `pub mod` declarations, one per line, alphabetical (`lib.rs:1-16`):
`cleanup`, `cli`, `config`, `discovery`, `discovery_state`, `domain`, `editor`,
`error`, `interactive`, `output`, `policy`, `progress`, `report`, `traverse`,
`update`, `workspace`. Implications:

- **Everything is public API.** There is no `pub(crate)`, no private module and
  no re-export layer, so every type in §2 is part of the library's surface
  whether or not it is meaningfully consumable. (The
  [architecture overview](overview.md) §3 counts 18 source files over 16 library
  modules; `lib.rs` declares the 16.)
- **`main.rs` is not a 17th module.** It is the binary crate root and reaches
  the library via the external-crate path `cargo_cleanme::domain::…`, which is
  why the same symbol appears in `src/` greps both as `domain::X` and
  `cargo_cleanme::domain::X`.
- **Adding a module is a one-line change here**, but every `pub mod` also
  implicitly promises that module's types to downstream users.

---

## 3. Core types

### 3.1 `OutputOwnershipClass` and `OutputRootKind`

`OutputOwnershipClass` is the crate's central safety token
(`domain.rs:254-259`); its meaning is fixed by the classifier at
`workspace.rs:1528-1564`.

| Variant | Label | Assigned when | Permitted at cleanup time |
|---|---|---|---|
| `PrivateBounded` | `private` | Single owner, every covering root strictly below the workspace root, no source overlap, and the group does **not** overlap an unrepresentable root's known aliases (`workspace.rs:2000-2001`) | Cleanable when idle, and only when every covering root sits inside a cleanup root or an allowed root (`cleanup.rs:1509-1531`). |
| `Shared` | `shared` | More than one owner maps to the group (`workspace.rs:1997-1998`), *or* it is inside the root but not provably exclusive because it overlaps an unrepresentable root's known aliases (`workspace.rs:2002-2006`). A directory that contains a source tree is `Uncertain`, not `Shared`. | Cleanable when every owner is idle. An active co-owner keeps the directory (`cleanup.rs:4611-4655`). |
| `ExternalUnproven` | `external-unproven` | Single owner, output outside the workspace root (`workspace.rs:2011-2012`) | Cleanable when that project is idle. An allow-list entry does not change the class (`cleanup.rs:1509-1510`). |
| `Uncertain` | `uncertain` | Source overlap, a nested package directory, a conventional source directory, a symlink, or no physical identity (`workspace.rs:1806-1811`) | Never. `cleanable_artifact_class` omits it (`cleanup.rs:1544-1555`). |

The `Uncertain` source-overlap case deserves attention: a user who sets
`target-dir` to their source tree would otherwise get silence, so the group is
dropped with a warning explaining why nothing is reported or cleaned.

**Exclusivity is per group, not per universe (M-1).** A root that contributes
no physical node — a symlink, or a root with no physical identity — is
invisible to the union-find, yet it can still point into a group. The
classifier therefore demotes only the groups an unrepresentable root actually
overlaps (`workspace.rs:1511-1514`, `workspace.rs:1547-1555`); disjoint groups keep
their private claim. An earlier reading of this code as "one unresolved
workspace anywhere demotes everything" is wrong, and the distinction is
load-bearing: it is the difference between one poisoned group and a poisoned
run.

The order of checks in `AuthorizationContext::admits` (`cleanup.rs:1509`) is
load-bearing. `cleanable_artifact_class` (`cleanup.rs:1544-1547`) is tested first.
`Uncertain` returns `Ok(false)` before any allowed root is consulted.
`Shared` and `ExternalUnproven` then return `Ok(true)`: they are artifact
directories, and an allow-list entry is not what admits them. Only
`PrivateBounded` is checked against the cleanup roots and
`allowed_output_roots` (`cleanup.rs:1509-1531`). The allow-list still cannot
turn `ExternalUnproven` into `PrivateBounded`. The unit gate
(`cleanup.rs:1713-1727`) and the fresh proof (`cleanup.rs:4716`) repeat the same
class rule. `provably_private` (`cleanup.rs:3366-3372`) is a presentation hint,
not the eligibility verdict.

`OutputRootKind` (`domain.rs:141-144`) is the smaller, purely descriptive
sibling: `Target` and `Build`. Since Cargo 1.91 these can be distinct
directories, and one `cargo clean` can affect both, so the kind is carried on
every `OutputRoot` and ordered `Target` before `Build` in the human kind label
(`workspace.rs:2284-2288`). Four exhaustive matches over it live outside
`domain.rs`: `workspace.rs:361-364`, `workspace.rs:406-409`,
`workspace.rs:2285-2288` and `cleanup.rs:1633-1636`. The *label builder* at
`workspace.rs:2060-2065`, whose `[Target, Build]` arm renders `"target+build"`,
is a slice match with a `_` arm and is therefore **not** compile-checked.

### 3.2 `OutputRoot`, `OutputSet`, `ResolvedWorkspace`

`OutputRoot` is the *probed* form of one output directory. The distinction
between `logical_path` and `physical_path` is what makes symlinked output roots
safe: grouping runs over canonical physical paths, so two logical roots pointing
at the same bytes collapse into one group instead of being counted twice.
`exists: false` is not an error state — it is the normal answer for a never-built
project, and also for a filesystem root (refused with a `CandidateUncertain`
warning, `workspace.rs:354-374`) and for an unreadable directory, where the code
insists that *unreadable is not absent* (`workspace.rs:394`).

`OutputSet` is simply the mandatory pair. `ResolvedWorkspace` is the proof
object: a workspace plus everything needed to reason about its output without
touching disk again. It only exists if a `cargo metadata` call succeeded;
manifests that did not produce one are represented by
`UnresolvedOwnershipParticipant` instead.

### 3.3 `PhysicalOutputGroup` vs `EligibleOutputGroup`

Same idea at two stages, and the field differences are the point.
`PhysicalOutputGroup` is produced by `workspace::analyze_groups` for every group
that survived the gates, and is the *candidate* form: it carries `covering_roots`
(the minimal outermost canonical roots, used for measurement and per-group
authorization, `domain.rs:274-275`) and an `uncertain: bool`.
`EligibleOutputGroup` is the *report* form, built by the map at `main.rs:1985-1995`
and the equivalent in `tests/end_to_end.rs:177-186`.

Two asymmetries are worth stating. First, `owners: Vec<WorkspaceId>` becomes
`workspace_roots: Vec<PathBuf>`; the `main.rs` map is
`g.owners.iter().map(|w| w.0.clone())`, the only place `WorkspaceId`'s field is
projected. Second, `covering_roots` and `uncertain` are **dropped**. Dropping
`covering_roots` is consistent with keeping authorization a cleanup-side concern
(`cleanup.rs:1003`); dropping `uncertain` is sound only because a group is never
constructed as uncertain (§5.6).

"Eligible" means *included in the inventory*, not eligible for deletion. An
`EligibleOutputGroup` can carry `ownership: ExternalUnproven`; only
`PrivateBounded` is actionable, and even then only after proof.

### 3.4 The input half: `ScanRequest` → `EffectiveScanPolicy`

`ScanRequest` is the smallest possible encoding of user intent — a root and a
`full` flag — and deliberately contains no recency window, no scope and no
filters. `policy::resolve` is its only real consumer, converting intent into
three decisions: scope, filters, recency (`policy.rs:19-58`). The visible design
rule is that *explicit scope bypasses filtering*: `policy.rs:43` pairs
`ScanScope::Explicit` with `DiscoveryFilters::Bypassed` — if the user named the
directory, cargo-cleanme does not second-guess them with ignore rules.

`cleanup.rs` constructs `EffectiveScanPolicy` directly, three times
(`cleanup.rs:1981-1985`, `cleanup.rs:2808-2812`, `cleanup.rs:4290-4294`),
always as `ScanScope::ExplicitRoots(roots)` with `DiscoveryFilters::Bypassed`.
That is why `ExplicitRoots` is documented as cleanup-only: a scan is driven by
`policy::resolve` and would never produce it. `Bypassed` is the safe default for
internal callers — `discovery.rs:419-420` destructures it to empty slices.

### 3.5 The output half: `DiscoveredProject`, `ActivityState`, `SizeMetric`

`DiscoveredProject` and `ActivityState` are the two types in this file the rest
of the crate does not use. Discovery actually returns `Vec<PathBuf>` manifests
plus a parallel `Vec<ScanDiagnostic>`; the manifest→project structuring never
happened, or was superseded. `ActivityState` is the same story: recency is
enforced as a cutoff comparison at `workspace.rs:1889-1899` and surfaced as
`GroupSkipReason::ActiveOutput` plus `counters.active_skipped`, never as a value
on a group.

`SizeMetric` is load-bearing in the output contract. `output.rs:127-130` maps it
exhaustively to `"allocated"` / `"apparent"`, and `tests/end_to_end.rs:205-210`
asserts the *allocated* metric by checking the byte figure is block-rounded
(`bytes >= 8192`) rather than assuming an exact filesystem value. The field
exists because allocated and apparent sizes differ by orders of magnitude on
sparse files; a report that did not say which it meant would be meaningless.

### 3.6 `ScanDiagnostic` and the uncertainty channel

A `ScanDiagnostic` is the answer to "I could not be sure, and here is where".
`path: Option<PathBuf>` is optional because some uncertainties are about a whole
scan rather than a location. Consumers treat diagnostics four different ways,
which is why `category` is a closed enum:

1. **Rendering** — every diagnostic reaches the human report and `DiagnosticV1`
   (`output.rs:135-153`).
2. **Uncertainty extraction** — `main.rs:1752-1764` filters *exactly*
   `PermissionDenied | Metadata | Vanished` and maps them to a `Vec<PathBuf>`
   via `filter_map` on `d.path.clone()`, so a diagnostic with `path: None`
   contributes nothing. This vector decides whether the learned-root state file
   may be trusted and reconciled.
3. **Scan incompleteness** — a `PlatformRoot` diagnostic at `Error` severity
   makes a Full scan `full_incomplete` (`main.rs:1743-1747`),
   suppressing state-destroying reconciliation.
4. **Durable uncertainty** — the `Uncertain` ownership class exists so
   candidate-level uncertainty becomes a *property attached to a group*, not
   just a transient log line.

`main.rs:1752-1764` is the single most important thing to know about this enum,
and it is a `matches!` listing three of seven variants. It compiles whether or
not an eighth exists. That asymmetry — compile-checked in `output.rs:140-148`,
silently exhaustive in `main.rs` — is review item 1 in §7. `OutOfScope` is
*not* in that filter, which is correct: an out-of-boundary unprovable is not an
uncertainty about the scanned boundary.

### 3.7 `ScanCounters` — scan counters vs proof counters

35 `u64` fields: 27 in five base families plus 8 `proof_*` fields.

| Family | Fields | Purpose |
|---|---|---|
| Prune attribution | `directories_visited`, `directories_pruned`, `platform_system_prunes`, `cargo_home_prunes`, `rustup_home_prunes`, `target_vcs_prunes`, `user_ignore_prunes` | "Why was this subtree not searched?" — the fail-fast instrumentation named in the struct doc (`domain.rs:302-304`). |
| Cargo call counts | `cargo_locate_calls`, `cargo_metadata_calls`, `cargo_failures`, `unique_workspaces`, `manifests_found` | Cost and success of the subprocess boundary. |
| Ownership honesty | `unresolved_ownership` | Discovered cleanup-scope manifests *not* authoritatively covered by Cargo metadata. Its doc comment insists this is kept separate from subprocess failures (`domain.rs:332-334`): a manifest no Cargo response covered is a different event from a Cargo call that failed. |
| Gate exits | `empty_no_output_skipped`, `missing_output_skipped`, `active_skipped`, `uncertain_skipped`, `groups_measured`, `bytes_measured`, `reportable_groups`, `deduped_workspace_hits` | Where candidates died. |
| Timings (ns) | `discovery_nanos`, `resolution_nanos`, `cargo_locate_nanos`, `cargo_metadata_nanos`, `source_activity_nanos`, `output_sizing_nanos` | Wall time per phase, as `u64` specifically to preserve `Eq` (`domain.rs:303-304`). |

The **`proof_*` fields are a separate accounting universe** — a deliberate
decision, not duplication. The proof pass re-resolves the ownership universe at
the destructive boundary (`cleanup.rs:4447` and `cleanup.rs:4568` call
`merge_proof`), and that work is real cost. The `proof_*` doc comment gives the
reason: proof work is kept separate from initial discovery counters "so
`--stats` cannot hide it" (`domain.rs:353-355`). Accordingly `main.rs:717-737` composes
**one** `cleanup --stats` line from four counter groups — `stats_line`,
`timings_line`, `proof_stats_line`, `proof_timings_line` — while
`main.rs:2136-2141` prints one stats line for a plain scan, plus an optional
top-level-entries line at `main.rs:2142-2151`.

`merge_proof` is one-directional: six specific fields are copied into `proof_*`
and **no** base counter is ever touched. Two `proof_*` fields are not merged
because they are not additive — `proof_workspaces_refreshed` is incremented at
`cleanup.rs:4448-4449` and `cleanup.rs:4569`, and `proof_metadata_peak_concurrency`
is a `.max()` (`cleanup.rs:4479-4483`, `cleanup.rs:4485-4488`).
`proof_workspaces_refreshed` counts *workspaces*, not processes, because the
universe is refreshed once per run and each candidate re-resolves its own
workspace (`domain.rs:425-430`).

### 3.8 `UnresolvedOwnershipParticipant` and `ResolutionCoverage`

These are the crate's admission that a scan can be incomplete. A participant
records one discovered manifest for which no successful `cargo metadata`
response gave authoritative coverage, plus the `stage` at which resolution gave
up, a human-readable `reason`, and the `capability` class that says what the
manifest's own byte-ownership is.

**`stage` is recorded, not parsed.** The resolver stamps the stage where the
diagnostic is pushed (`workspace.rs:1094-1106`), rather than re-deriving it by
substring-matching the message. `reason` is a copy of that message, or the
literal `"no successful Cargo workspace metadata covered this manifest"`
(`workspace.rs:1058-1060`). One parse from message text survives, and it is
narrower: `believed_workspace_manifest` reads the *named* owner out of a
Cargo refusal message (`workspace.rs:461-474`) to decide whether a refused
manifest is a passenger of a resolved workspace. A parse that returns `None`
fails closed to `ScopeNote` (`workspace.rs:544-561`).

**ADR 007 changed how unresolved participants affect cleanup.** Resolution
records the unresolved ledger (`cleanup.rs:3747-3756`); the boundary split
(`cleanup.rs:3624-3665`) separates out-of-boundary diagnostics, in-boundary
reported entries, and potential blockers:

- **Out of boundary** — reported as informational `OutOfScope` diagnostics
  (`cleanup.rs:3771-3780`), never blocking. The count is retained in
  `CleanReport.out_of_scope_unresolved` (`cleanup.rs:875-879`).
- **In boundary, `PassengerOf` or `ScopeNote`** — reported, never blocking
  (`cleanup.rs:3656-3665`).
- **In boundary, `MergeAll`** — blocks only while the manifest may still be
  active (`cleanup.rs:3656-3665`). Finite claims do not stop unit construction;
  unbounded claims block the boundary, except Full cleanup blocks per learned
  root (`cleanup.rs:3784-3785`).

Grouping and unit construction still use the complete resolved universe
(`cleanup.rs:3787-3802`), so cross-boundary claims still force `Shared` at
grouping time. The unresolved participants remain on
`CleanReport.unresolved_ownership` (`cleanup.rs:871-874`) for audit and are
projected to JSON as `unresolved_participants` (`output.rs:237-246`).

---

## 4. How the pieces are used by the rest of the crate

From `grep -rho "domain::[A-Za-z_]*" src/`: **49 matches**, of which 6 are the
`use crate::domain::` import paths, leaving **43 qualified references**. Per
file: `output.rs` 14, `cleanup.rs` 14, `main.rs` 12, `workspace.rs` 5,
`discovery.rs` 1, `interactive.rs` 1, `policy.rs` 1, `report.rs` 1. Six files
import by glob or explicit list in production code (`cleanup.rs:8`,
`discovery.rs:2`, `output.rs:3`, `policy.rs:3`, `report.rs:1`, `workspace.rs:9`);
everything else qualifies the path inline.

| Type | Qualified `domain::` refs | Consuming modules |
|---|---:|---|
| `DiagnosticCategory` | 13 | `main.rs`, `output.rs`, `cleanup.rs` |
| `elapsed_nanos` | 353 | `workspace.rs`, `cleanup.rs`, `main.rs` |
| `ScanReport` | 3 | `output.rs`, `main.rs` |
| `EffectiveScanPolicy` | 3 | `cleanup.rs` |
| `DiscoveryFilters` | 3 | `cleanup.rs` |
| `ScanRequest` | 2 | `main.rs` |
| `DiagnosticSeverity` | 2 | `main.rs`, `cleanup.rs` |
| `SizeMetric` | 2 | `output.rs` (via glob) |
| `UnknownCapability` | 1 | `output.rs` (test module only, `output.rs:745`) |
| `UnresolvedOwnershipParticipant` | 1 | `output.rs` (test module only, `output.rs:741`) |
| `ScanScope`, `ScanDiagnostic`, `EligibleOutputGroup`, `OutputRootKind` | 1 each | `main.rs`, `cleanup.rs` |
| `OutputOwnershipClass` | 1 | `interactive.rs` (test module only, `interactive.rs:1152`) |
| `OutputRoot`, `OutputSet`, `ResolvedWorkspace`, `WorkspaceId`, `WorkspaceMember`, `WorkspacePackage` | 0 (glob) | `workspace.rs`, `cleanup.rs` |
| `CargoBuildDirCapability`, `CargoCapabilities`, `CargoCleanCapabilities` | 0 (glob) | `workspace.rs`, `cleanup.rs` |
| `UnresolvedOwnershipParticipant`, `ResolutionCoverage` | 0 (glob, production) | `workspace.rs`, `cleanup.rs` |
| `ScanCounters` | 0 (glob) | `workspace.rs`, `cleanup.rs`, `discovery.rs` (glob) |
| `DiscoveredProject`, `ActivityState` | 0 | **none** — no consumer in `src/` or `tests/` |

`AppError` is referenced 64 times in production code across seven files:
`config.rs` 21, `main.rs` 21, `cleanup.rs` 11, `policy.rs` 6, `discovery.rs` 2,
`update.rs` 2, `cli.rs` 1. `workspace.rs` never constructs it; `cli.rs` now
does, once (`cli.rs:734-740`).

**No type is used only from tests.** The four test-referenced types
(`ScanRequest`, `ScanReport`, `EligibleOutputGroup`, `OutputOwnershipClass`) are
all used in production too; `tests/end_to_end.rs` names them because it drives
the library directly rather than the binary.

---

## 5. Invariants and edge cases

**5.1 The pure-data rule.** No type in `domain.rs` may acquire behaviour that
touches the filesystem, spawns `cargo`, or makes a policy decision. The moment a
`domain` method needed to know about Cargo versions it would stop being a leaf,
and `CargoCapabilities` would become a place where safety logic hides. All
domain types derive `Clone + Debug`, and all but the `Copy` enums derive
`Eq + PartialEq` — which is what lets `assert_eq!` be the primary testing
technique of every other module.

**5.2 Exhaustiveness is the compiler's job — except where it is not.** Verified
match sites outside `domain.rs`:

| Adding a variant to | Consequence |
|---|---|
| `DiagnosticCategory` | `output.rs:140-148` has no `_` arm → **compile error** |
| `OutputOwnershipClass` | `cleanup.rs:1093-1102`, `cleanup.rs:1203-1208` and `cleanup.rs:2284-2292` all list all four → **compile error**. The classifier at `workspace.rs:1528-1564` is an if/else chain, so it compiles — but the new variant would simply be unproducible. |
| `OutputRootKind` | `workspace.rs:361-364`, `workspace.rs:406-409`, `workspace.rs:2285-2288`, `cleanup.rs:1136-1139` → **compile error**. The label builder at `workspace.rs:2060-2065` has a `_` arm and is *not* checked. |
| `SizeMetric` | `output.rs:127-130` → **compile error** |
| `DiagnosticSeverity` | `as_str()` at `domain.rs:60-64` is exhaustive → **compile error** |
| **`DiagnosticCategory` at `main.rs:1435-1436`** | **nothing — compiles silently.** A new uncertainty class would default to *not* feeding the `uncertainty` vector, so an incomplete scan would be treated as complete. The sharpest edge in this file. |
| **`OutputOwnershipClass` at `cleanup.rs:1517`, `cleanup.rs:3371`, `cleanup.rs:3603`, `cleanup.rs:3660`, `cleanup.rs:4716`, `cleanup.rs:5558`** | **nothing — all are `==`/`!=` comparisons.** A new class falls through as "not private", i.e. fails closed. Safe direction, but safe by accident rather than by construction. |
| **`UnknownCapability` at `workspace.rs:529-536`** | **nothing — an `!=` comparison.** A new class falls through to `MergeAll`, which merges everything. Fails closed, and again by accident. |

**5.3 `ScanCounters` merge semantics.** `merge_proof` is additive, saturating,
and one-directional into `proof_*`. It is called twice — once for the
whole-universe refresh (`cleanup.rs:4447`), once per candidate
(`cleanup.rs:4568`) — so repeated calls are expected, but it is *not* an
idempotent replace: calling it twice with the same proof double-counts. The doc
claim that proof work "is merged into separate `proof_*` fields (never into the
initial-scan counters)" (`domain.rs:391-396`) is accurate and is the property to
preserve.

**5.4 `elapsed_nanos` and its siblings.** `elapsed_nanos`
(`domain.rs:365-371`) uses `u64::try_from(...).unwrap_or(u64::MAX)`, with a doc
comment explaining that a `Duration` cannot actually reach u64 nanoseconds
(~584 years) and that this is defensive: a truncating cast on a user-visible
counter is "a silent-wrong-number bug waiting for a slow machine"
(`domain.rs:352-356`).

**That reasoning is now applied consistently.** Eight call sites use the helper
(`main.rs:1367`, `cleanup.rs:1410-1416`, `cleanup.rs:3692-3696`, `cleanup.rs:3711`,
`workspace.rs:621-623`, `workspace.rs:735-738`, `workspace.rs:1735-1739`,
`workspace.rs:1818`) and **no** site in `src/` writes
`elapsed().as_nanos() as u64`. The `cargo_locate_nanos` and
`cargo_metadata_nanos` accumulators in `workspace.rs`, which `merge_proof` then
saturating-adds, now call the helper (`workspace.rs:621-623`, `workspace.rs:735-738`).

**5.5 Saturating vs checked arithmetic.** `saturating_add` appears on 43 lines
in `src/`, 6 of them in `merge_proof` (`domain.rs:435-454`).
`saturating_sub` appears 21 times in production: the `SystemTime` clamps where
clamping to the epoch is intended (`policy.rs:657`, `policy.rs:707`,
`discovery_state.rs:351`), the byte-decrease clamp at
`cleanup.rs:2012` (`proof.pre_bytes.saturating_sub(after)` — clamping to `0`
when output *grew* between proof and verification, the only safe reading), the
count clamps at `cleanup.rs:532`, `cleanup.rs:2374-2375`,
`discovery.rs:993`, `discovery.rs:1209` and `main.rs:1730`, and the
scroll/index clamps in the interactive list (`interactive.rs:256-261`,
`interactive.rs:313`, `interactive.rs:393`, `interactive.rs:423`,
`interactive.rs:483-488`, `interactive.rs:576`, `interactive.rs:578`,
`interactive.rs:627`, `interactive.rs:739`, `interactive.rs:753`,
`interactive.rs:768`, `interactive.rs:770`).
`checked_sub` appears 21 times but only **7** in production code (`main.rs:1957`,
`cleanup.rs:2970`, `cleanup.rs:3758`, `cleanup.rs:3897`, `cleanup.rs:4881`,
`cleanup.rs:5053`, `cleanup.rs:5209`); the other 14 are `…checked_sub(…).unwrap()`
inside test modules. The production uses are all `SystemTime` cutoff computations:
three map to `AppError::Config` (`main.rs:1957`, `cleanup.rs:2970`, `cleanup.rs:3898`),
three map to a `ProofFailure` carrying `SkippedSafety` (`cleanup.rs:4881`,
`cleanup.rs:5053`, `cleanup.rs:5209`),
and one fails safe by treating the output as active (`cleanup.rs:3758`). `checked_add`
appears only at `traverse.rs:440`, `traverse.rs:450`, `traverse.rs:556` and
`traverse.rs:562-572`, where overflow is not silently clamped but sets
`stats.uncertain = true` and aborts the walk. Byte accumulation in hot paths
is `saturating_add` (`workspace.rs:2044-2045`, `workspace.rs:2140`,
`report.rs:148`, `output.rs:154`).

**5.6 `PhysicalOutputGroup.uncertain` is structurally always `false`.** The
field exists (`domain.rs:286`) but the single production construction site sets
it to `false` (`workspace.rs:2168`). That is not a bug: the real gate is a
*local* `uncertain` flag computed at `workspace.rs:2037-2051`, which when set
drops the group with an `Error`/`CandidateUncertain` diagnostic
(`workspace.rs:1862-1876`). `EligibleOutputGroup` then has no `uncertain` field
to lose. A reader who assumes the field carries live information will
misunderstand the pipeline.

**5.7 `ScanReport` is mutable and `render` re-sorts it.** `report::render` takes
`&mut ScanReport` and sorts `groups` in place by descending bytes then display
path (`report.rs:140-144`). Rendering is therefore not order-preserving; a caller
needing the pre-sort order must copy first.

**5.8 `ActivityState` and `DiscoveredProject` are dead public API.** Both are
`pub`, reachable from outside the crate, and used by nothing in this repository.
They are a trap: a reader who greps for how inactivity is represented finds
`ActivityState` and concludes it is the mechanism, when the mechanism is a
`clock_cutoff` comparison plus `GroupSkipReason` in `workspace.rs`.

---

## 6. Testing

**`domain.rs` has one test; `error.rs` has none.** `domain.rs:490-506` pins
`elapsed_nanos`'s saturation, including the two unreachable-by-construction
durations that a truncating `as u64` cast would read as plausible numbers. It
is the only test in the file, and the only `#[cfg(test)]` module
(`domain.rs:479-507`). `error.rs` contains zero `#[test]` attributes and zero
`#[cfg(test)]` modules.

The crate has **481** `#[test]` functions in `src/` — `cleanup.rs` 114,
`workspace.rs` 79, `update.rs` 47, `interactive.rs` 58, `discovery.rs` 39,
`cli.rs` 32, `output.rs` 21, `config.rs` 20, `discovery_state.rs` 17,
`policy.rs` 21, `progress.rs` 13, `report.rs` 7, `traverse.rs` 6, `editor.rs` 2,
`domain.rs` 1, `main.rs` 4 — and `error.rs` and `lib.rs` contribute none.

**The consequence: this layer is covered mostly indirectly**, by tests that
live in the modules that consume it. That is the right place for them — a test
of `format_bytes` belongs in `report.rs`, not in a data module. Concretely, the
only domain-owned behaviour (`stats_line`, `timings_line`, `proof_stats_line`,
`proof_timings_line`, `merge_proof`, `label`, `as_str`, `elapsed_nanos`) is
asserted in `cleanup.rs:12854-12863`, ten lines, one of which only checks that
`proof_timings_line()` contains `proof_metadata=`. That is thin. **Do not
overstate the coverage:** there is no unit test pinning the full `stats_line` key
list, and none for the `unresolved_ownership`-vs-`cargo_failures` separation the
doc comment at `domain.rs:332-334` insists on. `elapsed_nanos` saturation *is*
now covered, in `domain.rs:490-506`.

The integration surfaces that exercise this vocabulary:

- **`tests/cli_contract.rs`** (5345 lines, 83 `#[test]`s) drives the real binary
  via `CARGO_BIN_EXE_cargo-cleanme` and asserts the JSON/stderr contract that
  `output.rs` and the counter lines produce.
  `json_scan_is_one_versioned_document_and_stats_stay_on_stderr`
  (`tests/cli_contract.rs:479-507`) asserts `schema_version == 1`,
  `operation == "scan"`, `scope == "explicit"`, exactly one newline on stdout,
  byte-identical stdout with and without `--stats`, and `"scan stats:"` on
  stderr — a direct end-to-end test of `stats_line` and `timings_line` plus the
  stdout/stderr split. `json_scope_block_is_emitted_with_nonzero_exit_status`
  (`tests/cli_contract.rs:1044-1076`) covers the whole-scope block that
  `UnresolvedOwnershipParticipant` feeds.
- **`tests/end_to_end.rs`** (840 lines, 4 `#[test]`s) is the only suite that
  constructs the domain types directly. Its first case,
  `end_to_end_reports_only_inactive_artifact_projects`
  (`tests/end_to_end.rs:114-211`), runs policy → discovery → resolution →
  grouping → analysis → report with a fake `cargo metadata`, then asserts both
  physical groups are `OutputOwnershipClass::PrivateBounded`
  (`tests/end_to_end.rs:155-159`), that only the backdated project is reported,
  and that the machine projection agrees with the human one — including
  `json["result"]["groups"][0]["ownership"] == "private"`
  (`tests/end_to_end.rs:203`), which is a test of `label()`. The other three
  cases (`tests/end_to_end.rs:285`, `tests/end_to_end.rs:590`,
  `tests/end_to_end.rs:772`) drive the same library surface through
  `run_scan` (`tests/end_to_end.rs:716`).

---

## 7. Review checklist

1. **Adding a `DiagnosticCategory` variant.** Three things must happen; only one
   is compiler-enforced: fix the exhaustive match at `output.rs:140-148`; decide
   whether it belongs in the uncertainty filter at `main.rs:1752-1764` (a
   `matches!` that will *not* warn); and decide whether it makes a scan
   incomplete in the `PlatformRoot` + `Error` sense at `main.rs:1743-1747` /
   `main.rs:1980`. If it is a new way for the walk to be incomplete and it is
   absent from the `main.rs` filter, an incomplete Full scan is treated as
   complete and may delete learned roots it never observed.
2. **Adding an `OutputOwnershipClass` variant.** It needs a `label()` arm at
   `domain.rs:276-281`, and the exhaustive matches at `cleanup.rs:1630-1641` and
   `cleanup.rs:1760-1765` will fail to compile — but the two *inequality* gates
   (`cleanup.rs:1517`, `cleanup.rs:3660`) will silently accept it as
   "not private". Confirm the new class fails closed in both, and that
   `workspace::build_groups` (`workspace.rs:2026-2051`) cannot produce it.
3. **Changing `ScanCounters`.** A new field must be classified: is it in
   `stats_line` or `proof_stats_line`? If it is proof-phase work it must be a
   `proof_*` field merged by `merge_proof` (`domain.rs:435-454`) so
   `cleanup --stats` (`main.rs:717-737`) cannot hide it. If it is a maximum
   rather than a sum (like `proof_metadata_peak_concurrency`, set by `.max()` at
   `cleanup.rs:4479-4481`), it must *not* be added to `merge_proof`.
4. **Any change to `elapsed_nanos` usage.** The helper exists to avoid a silent
   truncation, and every call site now uses it — `grep -rn "as_nanos() as u64"
   src/` returns nothing. Do not reintroduce a by-hand cast; if you touch the
   helper, fix any site in the same change.
5. **Is `merge_proof` still one-directional and non-idempotent-safe?** Any edit
   that lets proof work land in a base counter silently re-breaks the property
   stated at `domain.rs:425-430`. Also confirm the repeated calls at
   `cleanup.rs:4447` and `cleanup.rs:4568` remain intentional.
6. **Does a change to `ScanReport` / `EligibleOutputGroup` reach the JSON
   contract?** Neither type is `Serialize`. A new field changes nothing on the
   wire until `output.rs` maps it (`output.rs:118-172`), and that mapping is the
   only place a stable name can be given. Separately, `visited_entries` is
   written at `main.rs:1631` and read nowhere — if you add a report field,
   decide who reads it.
7. **Is `PhysicalOutputGroup.uncertain` still meaningful?** It is `false` at the
   only construction site (`workspace.rs:2168`) because uncertainty is decided by
   a local flag at `workspace.rs:2037-2051`. If a new path can construct a group
   without passing that gate, the field becomes load-bearing and
   `EligibleOutputGroup`'s lack of it becomes real information loss.
8. **Adding a module to `lib.rs` is not free.** Every `pub mod` is public API
   (`lib.rs:1-16`); there is no `pub(crate)` anywhere, so a new module's types
   join the library contract immediately. If the module is internal, consider
   whether it belongs under an existing public module instead.
9. **Adding an `AppError` variant.** Check whether it needs `#[from]`
   (`error.rs:9` is the only conversion), and remember `AppError` is neither
   `Clone` nor `PartialEq`, so it cannot be compared or stored in a test
   fixture. `Scan` is currently never constructed (`error.rs:11`) — if a new
   error is genuinely a scan failure, reuse that variant rather than adding a
   seventh. Note that every variant is matched in `error_code`
   (`main.rs:71-77`), so a new one is a compile error there.
10. **Two dead types are still public.** `DiscoveredProject` (`domain.rs:34`) and
    `ActivityState` (`domain.rs:40`) have no consumer in `src/` or `tests/`. A
    change that starts using them is a behaviour change, not a refactor; a
    change that does not is a chance to remove them from the public surface
    deliberately rather than leaving them as misleading vocabulary.
11. **Does a new participant field reach the wire?** `UnresolvedOwnershipParticipant`
    grew a `capability` field (`domain.rs:202`) that the JSON DTO does not yet
    carry (`output.rs:72-76`). If a consumer needs the capability class, add it
    to `UnresolvedParticipantV1` — and remember the ADR 007 split
    (`cleanup.rs:2409-2432`) is what makes it decision-relevant.
