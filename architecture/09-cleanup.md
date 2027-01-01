# Cleanup — authorization, ownership proof, and the three modes

> Component deep dive · part of the [architecture overview](overview.md)

Module under review: `src/cleanup.rs`, 15531 lines (5824 production, 9702 lines
of test code, 166 `#[test]` functions). It is the largest module in the crate
and the densest concentration of safety logic. Every other module decides *what
to look at*; this one decides *what may be destroyed*, proves the decision
still holds, and only then acts.

---

## 1. Responsibility

`cleanup.rs` owns the entire destructive path: mode selection semantics
(`CleanMode` `:29`, mapped by `cli::clean_mode` at `cli.rs:421`), the
authorization gate (`covering_is_authorized_roots` `:1474`), the unit-wide
destructive gate (`unit_block_reason_roots` `:1716`), the final ownership proof
(`final_cleanup_proof_roots` `:5129`), the frozen Cargo invocation
(`frozen_env` `:5454`, `clean_args_for` `:5533`), the spawn itself
(`SystemCleanupRunner` `:1398-1424`), post-clean accounting (`measure_union`
`:5807`), and the human report (`CleanReport::render` `:1016`).

It explicitly does **not** own:

- **Activity measurement.** `traverse::workspace_member_activity`
  `traverse.rs:453`, `traverse::measure_single_target` `traverse.rs:394-397`. This
  module consumes timestamps; it never turns them into eligibility. See
  [Traverse](08-traverse.md).
- **Grouping and classification.** Every physical-group decision is delegated to
  `workspace.rs`: `resolve_workspaces_with_coverage` `workspace.rs:988`,
  `build_groups` `workspace.rs:2051`, `analyze_groups_detailed`
  `workspace.rs:2554`, `build_cleanup_units` `workspace.rs:2746`,
  `refresh_workspace_from_root_manifest` `workspace.rs:44`,
  `map_workspace_groups` `workspace.rs:2637`, `outermost` `workspace.rs:1770`,
  `workspace_member_roots` `workspace.rs:2110`.
- **Manifest discovery** — `discovery::discover_manifests`, called at `:2011`,
  `:1901`, and `:3004`.
- **JSON rendering** — `output::cleanup` `output.rs:174` maps `CleanReport` to
  `CleanupV1` `output.rs:49`.
- **Progress presentation** — emits `ProgressObserver` events
  (`progress.rs:39`).

Actual crate imports (`cleanup.rs:7-13`): `discovery`, `domain::*`,
`error::AppError`, `progress::{ProgressObserver, ScanPhase}`, `traverse`,
`workspace::{self, CargoRunner}`. Additional fully-qualified uses:
`crate::report::format_bytes` (`:1108`, `:1229-1235`, `:1355-1357`, `:1362-1364`, `:1362-1364`, `:1369-1373`),
`crate::domain::{EffectiveScanPolicy, ScanScope, DiscoveryFilters, elapsed_nanos}`
(`:1604-1607`, `:1643`, `:2149-2152`, `:2933-2936`, `:3529`, `:3573`),
`crate::progress::NoopObserver` (`:1821`, `:2876`, `:4292`, `:4413`, `:4453-4459`).
Line `:947` re-exports
`workspace::{ProcessOutput, SystemCargoRunner}` so tests can inject I/O through
this module's own seam.

**The "one-way edge" is test-only.** `workspace.rs:4983` and `workspace.rs:5251`
call `crate::cleanup::covering_is_authorized`, but both lines sit inside
`workspace.rs`'s own `#[cfg(test)] mod tests`, which begins at
`workspace.rs:2221`. There is no production edge from `workspace.rs` into
`cleanup.rs`.

**Test-only back edges.** `cleanup.rs`'s `#[cfg(test)]` module begins at
`cleanup.rs:5829`; only that module reaches `crate::cli::clean_mode`
(`cleanup.rs:6361`, `cleanup.rs:6366`, `cleanup.rs:6370`, `cleanup.rs:6374`),
`crate::output::cleanup` (`cleanup.rs:7955`, `cleanup.rs:8197`, `cleanup.rs:14613`),
`crate::domain::OutputRootKind` (`cleanup.rs:6046`) and
`crate::progress::TestObserver` (`cleanup.rs:11396`). `domain`, `policy` and `progress`
are **production** dependencies and should be read as import edges, not
test-only ones: `crate::policy::AutomaticOmission` (`cleanup.rs:1919`),
`crate::policy::recheck_admission_premise` (`cleanup.rs:2839`, `cleanup.rs:3175`)
and `crate::progress::NoopObserver` (`cleanup.rs:1824`) are production uses.

---

## 2. Public surface

### Modes, outcomes, reporting

| Item | Signature (line) | Contract |
| --- | --- | --- |
| `CleanMode` | `enum { Execute, Simulate, CargoPreview }` `:29` | Which semantics to run. **No `Preview` variant and no `#[default]`** — the doc comment at `cleanup.rs:23-27` says "every cleanup entry point states its mode explicitly". |
| `CleanMode::as_str` | `-> &'static str` `:43-49` | `"preview"`/`"simulate"`/`"execute"`; JSON `mode` field. Note `CargoPreview.as_str()` is `"preview"`: the machine label is stable, the variant name is not. |
| `CleanOutcome` | `enum { Previewed, Simulated, Cleaned, Skipped, Failed }` `:615` | Per-unit terminal state. |
| `CleanOutcome::as_str` | `-> &'static str` `:626-634` | `"previewed"`/`"simulated"`/`"cleaned"`/`"skipped"`/`"failed"`. Comment `:624-625`: the JSON contract must not depend on `Debug`. |
| `CleanResult` | `struct` `:638-653` | One row per workspace CleanupUnit: `display_path`, `workspace_roots`, `output_roots` (the dedup covering union one invocation can affect), `ownership`, `outcome`, `policy_disposition`, `reason_code`, `before_bytes`, `after_bytes`, `observed_decrease`, `detail`. |
| `CleanReport` | `struct` `:894-931` | Run-level result; field table in §8. |
| `CleanReport::render` | `-> String` `:1016` | Human projection. On `scope_blocked` emits the block message, then — only for `OwnershipUnproven` with retained participants — a bounded listing (at most 5 `unresolved [stage] manifest: reason` rows plus an overflow line, `append_unresolved_listing` `cleanup.rs:973`) with a `[workspace]`-detach hint for the believes-in-workspace class. |
| `CleanupReasonCode` | 23-variant `enum` `:656` | The machine-facing reason vocabulary, tabled below. |
| `CleanupReasonCode::as_str` | `-> &'static str` `:762` | Stable snake_case, consumed at `output.rs:189`. |
| `ProofFailure` | `struct { code, detail }` `:707` | A failed final proof. |
| `ProofFailure::new` | constructor `:722` | Proof gates assign an explicit code at the failure site; new gates must use this. |
| `From<String>` / `From<&str>` | `:741` / `:755` | Legacy fallback retained for external callers only. It derives `code` via `proof_skip_code`. Proof gates must not rely on it. |
| `PolicyDisposition` | 6-variant `enum` `:793` | `#[serde(rename_all="snake_case")]`; mapped at `output.rs:271-282`. |
| `ScopeBlockReason` | 2-variant `enum` `:811-823` | `IncompleteDiscovery` or `OwnershipUnproven`; the only whole-scope reason taxonomy in the crate (`:811-823`). `as_str` `:827`. |
| `ScopeBlock` | `struct { reason, message }` `:837` | A typed whole-scope block plus the prose a human reads; `new` `:843`. |

Every `CleanupReasonCode` variant and wire name (`:656-704`):

| Variant | `as_str()` | Meaning |
| --- | --- | --- |
| `Previewed` | `previewed` | `cargo clean --dry-run` succeeded. |
| `Simulated` | `simulated` | Full proof passed; no `cargo clean` invoked. |
| `Cleaned` | `cleaned` | Real `cargo clean` succeeded; post-clean union measured. |
| `BelowMinimumSize` | `below_minimum_size` | Rejected by `min_reclaimable_bytes`. |
| `TooRecentForPolicy` | `too_recent_for_policy` | Rejected by `min_inactive_seconds`, or the required timestamp was unavailable (`:3025-3035`). |
| `NotIncluded` | `not_included` | Workspace root failed the `include` globs (`cleanup.rs:2663`). |
| `Excluded` | `excluded` | Workspace root matched `exclude` globs (`cleanup.rs:2674`). |
| `SkippedActive` | `skipped_active` | Source or output became/recent active. |
| `SkippedShared` | `skipped_shared` | A group in the unit is `Shared`. |
| `SkippedUncertain` | `skipped_uncertain` | `Uncertain` group, or an output root with unprovable physical identity (`:1785`). |
| `SkippedUnauthorized` | `skipped_unauthorized` | Private unit outside the authorized boundary, or the gate fell through with no specific cause (`cleanup.rs:3734`). An `ExternalUnproven` group reports `SkippedOwnershipUnproven`, not this. |
| `SkippedMarkerInvalid` | `skipped_marker_invalid` | Missing/malformed/unsigned `CACHEDIR.TAG`. |
| `SkippedChangedBeforeCleanup` | `skipped_changed_before_cleanup` | The workspace demonstrably changed between scan and delete. |
| `SkippedOwnershipUnproven` | `skipped_ownership_unproven` | Ownership could not be re-proven *at all* — Cargo refused, discovery incomplete, manifest did not re-resolve. Doc comment `cleanup.rs:670-672` insists this is distinct from a real change. |
| `SkippedSafety` | `skipped_safety` | Fail-fast skip that is not active/uncertain (`:3728`), and the `proof_skip_code` catch-all (`:3761`). |
| `SkippedOutsideSelection` | `skipped_outside_selection` | The unit was discovered, resolved, sized and proven, but the operator's selection removed it (M014 anchor, or an interactive selection). Emitted at `cleanup.rs:2320`. Deliberately not an ownership or safety code. |
| `SkippedIncompleteCoverage` | `skipped_incomplete_coverage` | The unit's learned root could not be proven: that root's own traversal did not complete. The unit stays in the discovery set but is excluded from the candidate set. |
| `SkippedRootBlocked` | `skipped_root_blocked` | A Full-cleanup learned root contained a blocking unknown or discovery diagnostic; the unit stayed in the discovery set and was not spawned. Distinct from `SkippedIncompleteCoverage`. |
| `SkippedOutputClaim` | `skipped_output_claim` | The unit's output intersects a directory an unresolved manifest may have written; the unresolved manifest stays discovered and is not itself cleaned. |
| `CargoFailed` | `cargo_failed` | Spawn error (`:3327`) or non-zero exit (`:3331-3337`). |
| `MeasurementFailed` | `measurement_failed` | Cargo succeeded, post-clean union unmeasurable; outcome stays `Cleaned`, no bytes fabricated (`:3398-3415`). |
| `SelectorUnsupported` | `selector_unsupported` | Runtime Cargo lacks the selector (`:2687`, `:2700`), or selector-scoped bytes make a min-size policy unevaluable (`cleanup.rs:2737`). |
| `SelectorInvalid` | `selector_invalid` | `--package` spec unknown or ambiguous here (`:2727`). |

**Verified gap:** `cleanup_reason_codes_have_stable_contract_names`
(`:6401-6429`) asserts 18 of 23 wire names — omitting `SkippedOwnershipUnproven`,
`SkippedOutsideSelection`, `SkippedIncompleteCoverage`, `SelectorUnsupported`,
`SelectorInvalid`. The first two wire-name literals are also asserted elsewhere
in the module's own tests (`:6031`, `:13190`); the last three are not.
`policy_dispositions_have_stable_json_names` (`:6381-6398`) covers 5 of 6
variants, omitting `SelectorEstimateUnavailable` (emitted as
`"selector_estimate_unavailable"` at `output.rs:279`).

### Policy, selection, runner seams, proof, authorization, entry points

| Item | Signature (line) | Contract |
| --- | --- | --- |
| `CleanupPolicy` | `struct { min_reclaimable_bytes: u64, min_inactive_seconds: Option<u64>, include: Vec<String>, exclude: Vec<String> }` `:954-959` | `Default` ⇒ no filtering. §8. |
| `CleanupSelector` | `enum { Profile(String), Package(String) }` `:934` | Narrows a unit's clean. |
| `CleanupSelector::kind` / `::value` | `-> &'static str` `:940` / `-> &str` `cleanup.rs:946` | `"profile"`/`"package"`; the user spec. |
| `CleanupSelection` | `enum { All, WorkingDirectory, Ancestry(PathBuf), Roots(Vec<PathBuf>) }` `:58-93` | Which resolved units are candidates. `admits` `:99`, `resolved` `:131`, `describe` `:182`. §8. |
| `CleanupRunner` | `pub trait CleanupRunner: Sync` `:1388` | The spawn seam: `run` `:1389`, `run_with_env` `:1390-1395`. |
| `SystemCleanupRunner` | `pub struct SystemCleanupRunner;` `:1398` | Real impl; also `impl CargoRunner` `:1400` so one value serves resolution too. |
| `WorkspaceCleanupAdapter` | private `:4078` | Adapts `&dyn CleanupRunner` to `&dyn CargoRunner`. |
| `ProofRefreshMeter` | private `:4283-4287` | Measures concurrent `cargo metadata` activity. |
| `ExecutionProof` | `struct` `:4101` | Frozen pre-spawn state of one unit; 12 fields, §6. |
| `ProofUniverse` | private `:4373` | One hoisted re-resolution of the complete universe. |
| `final_cleanup_proof` | `pub fn (unit, universe, clean_root, allowed_output_roots, runner, recency_seconds, counters) -> Result<ExecutionProof, ProofFailure>` `:4665` | Single-root wrapper, `refresh_candidate=false`. **No production caller** — §7. |
| `execute_pre_spawn_decision` | `pub fn (unit, universe, clean_root, allowed_output_roots, runner, recency_seconds) -> Result<ExecutionProof, ProofFailure>` `:5434` | Same gate set with throwaway counters. **No caller at all** — §7. |
| `is_authorized` | `pub fn (group: &workspace::RawGroup, clean_root: &Path, allowed_roots: &[PathBuf]) -> Result<bool, String>` `:1443` | Wrapper. **Test-only callers**. |
| `covering_is_authorized` | `pub fn (ownership, covering: &[PathBuf], clean_root: &Path, allowed_roots: &[PathBuf]) -> Result<bool, String>` `:1460` | Single-root wrapper. **Test-only** (`workspace.rs:5629-5633`, `workspace.rs:5690`). |
| `covering_is_authorized_roots` | `pub fn (ownership, covering, clean_roots: &[PathBuf], allowed_roots) -> Result<bool, String>` `:1474` | The real gate. |
| `ownership_skip_detail` | `pub fn (ownership: OutputOwnershipClass) -> String` `:1655` | The "why wasn't this cleaned" sentence. |
| `unit_block_reason` | `pub fn (unit: &workspace::CleanupUnit, clean_root: &Path, allowed_output_roots: &[PathBuf]) -> Result<(), String>` `:1702` | Single-root wrapper. **Test-only**. |
| `list_cleanup_candidates` | `pub fn (roots, recency_seconds, mode, runner, observer, selection) -> Result<CandidateListing, AppError>` `:3532` | The interactive listing. Runs the *same* `discover_and_resolve_universe` pipeline, spawns `cargo metadata` and never `cargo clean`. |
| `CleanupCandidate` | `struct` `:3434` | One offered row; `provably_private` `:3452`. |

Production uses the private multi-root variants `unit_block_reason_roots`
(`:1716`, `:1702`) and `covering_is_authorized_roots` (`:1474`, `cleanup.rs:1460`). The
public single-root wrappers are test/consumer surface and carry no production
weight.

**Entry-point delegation chain.**

```text
clean_with_roots_policy_selector   :1890   ← public legacy wrapper (premise = None)
run_engine_guarded (main.rs:906)
  └─ clean_with_roots_policy_selector_guarded_with_filters :2375   ← passes &DiscoveryFilters (C065 D13)
       └─ clean_with_roots_policy_selector_guarded :2342   (premise = None, selection = All for the unguarded path)
            └─ clean_with_roots_policy       :1868   (selector = None)
                 └─ clean_with_roots         :1848   (policy = CleanupPolicy::default())
                      └─ clean_with          :1829   (roots = [root])
                           └─ clean          :1812   (SystemCleanupRunner + NoopObserver)
```

`list_cleanup_candidates_with_filters` (`:3553`) is the listing twin: it and
`clean_with_roots_policy_selector_guarded_with_filters` accept a
`&DiscoveryFilters`, while the legacy wrappers pass `DiscoveryFilters::Bypassed`.
`main.rs:473-484` selects `Active` (the configured `scan.ignore`/`scan.unignore`)
for automatic Routine/Full scopes and `Bypassed` for explicit roots;
`cleanup_listing_and_engine_prune_an_ignored_subtree` (`:6586`) pins that the
listing and the engine prune the same ignored subtree.

Each layer supplies only the defaults its caller omitted. `clean` is the only
wrapper injecting a concrete runner and observer. Grepping `src/` finds no
in-crate caller of `clean`, `clean_with`, or `clean_with_roots` other than
tests — `main.rs` goes through `run_engine_guarded` and supplies
`SystemCleanupRunner` itself. The unguarded `clean_with_roots_policy_selector`
delegates with `premise = None` and `selection = CleanupSelection::All`
(`:1909-1910`) and exists so the public root contract stays strict: every
selected root is still validated, whatever the caller proved beforehand.

---

## 3. The runner seams

```rust
// workspace.rs:29-31
pub trait CargoRunner: Sync {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput>;
}

// cleanup.rs:1388-1396
pub trait CleanupRunner: Sync {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput>;
    fn run_with_env(&self, cwd: &Path, args: &[OsString],
                     env: &[(OsString, OsString)]) -> io::Result<ProcessOutput>;
}
```

`CleanupRunner: Sync` is what makes `std::thread::scope` legal in
`refresh_proof_universe_with_limit` (`:4521-4619`): one `&dyn CleanupRunner` is
shared across up to `PROOF_REFRESH_CONCURRENCY_CAP = 4` threads (`:2909`).
`CargoRunner` has no such bound because `resolve_workspaces_with_coverage` is
sequential and cached (`workspace.rs:988`).

**What `SystemCleanupRunner` executes.** `run` delegates to
`workspace::run_cargo_probe` (`:1400-1404`), and `run_with_env` (`:1410-1423`)
builds the child through `workspace::cargo_command(cwd)`, applies each `(k, v)`
with `cmd.env(k, v)`, calls `.output()`, and maps the four fields through
`workspace::process_output_from`. Because `cargo_command` inherits the parent
environment, the explicit pairs from `frozen_env` override ambient
`CARGO_TARGET_DIR`/`CARGO_BUILD_TARGET_DIR`/`CARGO_BUILD_BUILD_DIR`; the
test-only `IsolatedSystemCleanupRunner` (`:5840`) strips all three ambient
variables before applying explicit pairs so fixtures stay isolated (C065 D11). Args come from
`clean_args_for` (`:5533-5567`):

```text
clean [--dry-run --verbose] --offline --locked
      --manifest-path <root_manifest> [--target-dir <target>]
      [--profile <p> | --package <q>]
```

**`CleanMode::CargoPreview` versus `Execute` is exactly the `--dry-run
--verbose` pair** (`:5541-5544`); everything else is identical. This is ADR 001
`:151-156` ("invokes Cargo rather than recursively deleting output") made literal.
`--target-dir` is passed only when the target has a valid cache marker
(`explicit_target_dir`, `:5549-5557`); `CARGO_TARGET_DIR` is always pinned by
`frozen_env` so a nested package target can still be cleaned when the flag must
be omitted.

`frozen_env` (`:5454-5505`) pins the child's world: `CARGO_TARGET_DIR` always to
the proven target; `CARGO_BUILD_BUILD_DIR` **always** set — to the resolved
build dir when Cargo reported one, or to the target when it did not, asserting
exactly the measured world and acting as a no-op if ignored. Two refusal
branches: a parent `CARGO_BUILD_BUILD_DIR` with an unprovable build dir
(`:5471-5478`), and a reported separate build dir under
`Unavailable`/`Unknown` capability (`:5489-5494`).

**Why an adapter.** The two traits do not convert. `workspace.rs` needs a
`&dyn CargoRunner` to resolve; cleanup needs `&dyn CleanupRunner` to run the
clean *with a frozen env*. `CleanupRunner` is the richer trait, so
`WorkspaceCleanupAdapter` (`:4040-4042`) is the widening direction: it copies
all four `ProcessOutput` fields (`workspace.rs:22-26`) and drops the env, which
resolution calls do not need. Constructed at `:2743-2745`, `:3017`, `:2907`.
Production therefore makes every Cargo call through one injected seam regardless
of phase.

**Testability payoff and its risk.** The 165 tests need no real cargo binary for
decision logic. Eight fakes are defined in-module: `FakeCleanupRunner` `:6091`,
`ChangingTargetRunner` `:9540`, `PerPathFailRunner` `:9687` (function-local),
`RaceRunner` `:10658`, `BuildChangingRunner` `:10942` (function-local),
`StagedCargo` `:11507`, `ParallelProbeRunner` `:11799`, `MetadataMutationRunner`
`:11838`. Two tests drive `IsolatedSystemCleanupRunner` (production runner
except for stripping ambient output redirects) against real Cargo:
`real_temp_project_preview_and_execute_with_redirected_target` `:10050` and
`real_cargo_package_selector_preserves_sibling_workspace_artifacts` `:10243`.
A third name says "real" and means it — `scan_analysis_total_is_determinate_through_real_path`
`:11430` — but it drives `FakeCleanupRunner` over a real path.

The risk is the false-green class this project has already been bitten by
([the overview](overview.md) §11 — "*a green test proves only that its own premises hold*").
Concrete instances here: every fake ignores
`--offline --locked`; `StagedCargo`'s clean block deletes only files the test
told it to, so a wrong `--target-dir` would not surface unless a test asserts
the arg vector; `FakeCleanupRunner::unresolved_manifest` models
`locate-project` failure only for a manifest whose last arg canonicalizes to
the configured path; and no fake models a `cargo clean` that actually fails on
a real target tree.

---

## 4. Modes and the clean entry points

| Variant | `as_str()` | CLI | Guarantees | Does not guarantee |
| --- | --- | --- | --- | --- |
| `Execute` | `execute` | **default** (no mode flag) | Every gate through the final proof ran; a real `cargo clean` with a frozen env, then a post-clean union measurement. | — |
| `Simulate` | `simulate` | `--dry-run` (hidden alias `--dryrun`) | Identical gate set; the unit reached the spawn point. | No `cargo clean` of any kind, and no Cargo process for the clean at all. Reported as `Simulated`, never as recovered space (`:3150-3156`). |
| `CargoPreview` | `preview` | `--cargo-preview` | Every gate through the final proof ran; Cargo itself reported what it *would* remove. | Nothing removed by us — but Cargo *was* spawned. |

The mapping lives in `cli::clean_mode` (`cli.rs:421-433`): `--dry-run` (or the
hidden `--dryrun`) ⇒ `Simulate`; `--cargo-preview` ⇒ `CargoPreview`; no mode
flag ⇒ `Execute`. Clap makes the three flags mutually exclusive
(`cli.rs:40-88`), and `clean_mode` carries a `debug_assert!` that the
conflicting pair never reaches it (`cli.rs:421-425`). The `clean` subcommand
resolves the same way at `cli.rs:399-403`, and a root-level `--dry-run` is
honoured on the bare front door too (`cli.rs:332`), so
`cargo cleanme --dry-run clean ROOT` never silently falls back to Execute.

**`--yes` is now a hidden no-op alias.** It used to be the only way to ask for
Execute; Execute is the default, so the flag carries no intent of its own
(`cli.rs:204`, and the comment at `cli.rs:424-427`). The comment there is explicit that
printing nothing about it is what keeps unattended runs quiet.

**Bare `cargo cleanme` is Routine Execute** (ADR 003), with `--dry-run` the
canonical zero-mutation preview. That is a behavioural change from the earlier
design in which the default was a Cargo-spawning preview: a reader who assumes
"the default does not clean" will be wrong.

**Where roots come from** (C028), all funnelled into
`clean_with_roots_policy_selector_guarded` via `run_engine_guarded`
(`main.rs:906`):

| Source | Roots |
| --- | --- |
| Explicit `ROOT` | `cli::absolutize_root` — relative input accepted for ergonomics, absolutized before becoming the safety boundary. Any defect is fatal. |
| `--full` | The in-memory generation the just-finished Full reconciliation proved (`policy::full_cleanup_roots`), so a failed save cannot resurrect stale roots. |
| Maintenance / `--known` | Raw Routine candidates classified `Automatic` before any collapse; a configured `scan.root` takes the strict explicit path instead. |
| None | `AppError` (unknown scope) or a typed `ScopeBlock` (symlink/unreadable automatic root) — never a silent subset. |

`run_engine_guarded` (`main.rs:906-983`) additionally defends the
admission→validation race: a fatal `InvalidRoot` over an automatic scope
triggers one fresh reclassification through `retry_candidates`
(`main.rs:1071-1084`), which preserves each root's provenance, and only a
now-proven-omittable offender rebuilds the universe from scratch
(`main.rs:933-982`); anything else becomes a typed block, never a sibling
cleanup against a stale proof.
`cleanup.rs:4229` applies `collapse_roots` again and re-validates the collapsed
set at `:1578` with the comment at `:1576-1577` that collapsing only
narrows the set, so survivors still need checking. The roots are validated
*before* any observable work at `:1563-1565`, so a malformed root can neither
spawn a process nor be masked by the runtime capability verdict. An empty admitted set short-circuits in
`run_cleanup` and never reaches this module; a blocked set reports without
traversing anything.

### The admission premise and its late recheck (C028)

`AdmissionPremise` (`cleanup.rs:1521`) carries the safely omitted automatic
roots alongside the admitted set. The engine re-examines the premise with
fresh `symlink_metadata` — no timers, sleeps, or cached metadata — at two
moments: before the first candidate reaches final proof (`cleanup.rs:2111-2115`)
and before every later Cargo spawn (`cleanup.rs:2303-2306`). A violated premise
returns the completed results plus a whole-scope `IncompleteDiscovery` block
instead of spawning. Policy-skipped units never reach proof and need no
guard. `violated_admission_premise_blocks_with_zero_cargo_spawns`
(`:9423) proves the block with zero spawns in both directions.

---

## 5. Authorization

Authorization is a *location* gate, kept strictly separate from the *ownership*
gate. `is_authorized`'s doc comment (`:1440-1452`) states the rule set;
`covering_is_authorized_roots` (`:1471-1479`) implements it.

**What makes a location authorized.** (1) Ownership first, as a hard filter
(`:1171-1173`). (2) Each allowed root is validated then canonicalized
(`:1210-1252`): non-absolute → `Err` `:1211-1216`; missing → `continue`,
non-matching but not fatal `:1218-1222`; other fs error → `Err` `:1223-1228`;
symlink → `Err` `:1229-1234`; not a directory → `continue` `:1616-1618`; else
canonicalize and push `:1244-1252`. (3) Clean roots are canonicalized or the
call fails `:1254-1260`. (4) Every covering root must sit inside *some* boundary
— `clean_roots` (`cleanup.rs:1550-1553`) or `canonical_allowed` (`cleanup.rs:1557-1560`), compared with
`==` or `starts_with`; one miss → `Ok(false)` (`cleanup.rs:1564`).

**Absolute directory roots, not globs.** `config.toml:32-33` requires absolute
directory roots and invalidates symlink roots. Verified: the absoluteness `Err`
is `:1211-1216`, the symlink `Err` is `:1229-1234`, and there is no glob machinery
anywhere in the function. **Precision worth recording:** the "not globs" rule is
enforced by construction, not validation. A mistyped glob such as `/tmp/*/out`
*is* absolute, so it passes `:1218-1222`; `symlink_metadata` returns `NotFound`,
`:1218-1222` `continue`s, and the entry silently authorizes nothing — outcome
`Ok(false)` with the message at `:1385-1389`, not a configuration error.
Fail-closed but silent.

**The critical property: an allow-list cannot admit `Uncertain`, and it does
not reclassify a class.** `AuthorizationContext::admits` (`cleanup.rs:1535`)
rejects anything `cleanable_artifact_class` (`cleanup.rs:1574`) does not name.
That set is `PrivateBounded`, `Shared`, and `ExternalUnproven`. `Uncertain`
returns `Ok(false)` before any path is inspected. `Shared` and
`ExternalUnproven` return `Ok(true)` without a location check: an idle
artifact directory is cleanable, and an allow-list entry is not what admits
it. Only `PrivateBounded` must sit inside a cleanup root or an allowed root
(`cleanup.rs:1543-1565`). The allow-list still cannot turn `ExternalUnproven`
into `PrivateBounded`.

The fresh proof repeats the class rule at the spawn: `Uncertain` fails
(`cleanup.rs:4883`), and an active co-owner — or one whose sources cannot be
statted — keeps a shared directory (`cleanup.rs:5037-5044`).

`provably_private` (`cleanup.rs:3452`) is still true only for
`PrivateBounded`. It is a presentation hint, not the eligibility verdict.
`unit_blocking_class` (`cleanup.rs:3769`) reports the first non-private group
so a cleaned shared unit is labeled `shared`.

`config.toml` states the same boundary: an allow-list entry does not admit
`uncertain` output and does not reclassify `external-unproven`. Overview §8
is the crate-wide statement. `external_outside_root_allowed_via_configured_root`
runs the real Cargo path and skips an external directory whose
`CACHEDIR.TAG` is present but not Cargo's signature; the invalid marker is
what refuses it, not the ownership class. A missing marker does not.

**One naming trap.** The test at `:1911-1913` is named
`external_outside_root_allowed_via_configured_root`, which reads as "an allowed
root makes external output cleanable". The fixture's `CACHEDIR.TAG` is not
Cargo's signature, so both the bare run and the allow-listed run skip on the
marker proof. The allow list is not what admits an external artifact
directory, and it cannot admit one that fails the marker.

**`ownership_skip_detail`** (`:1652-1665`) exists to state both halves of the rule
(doc comment `:1267-1270`): the class is unproven *and* configuration does not fix
it. `Uncertain` → "…remains inventory-only". `Shared` and `ExternalUnproven`
are artifact classes: an idle directory is cleanable, and the detail is only
reached when the class is not. The `PrivateBounded` arm —
"external output requires explicit cleanup authorization" — is **unreachable in
production**: its only two call sites (`:1377`, `:3819`) sit inside branches
already guarded by `ownership != PrivateBounded` (`:1371`, `:3806`), and its text
is a *location* message that cannot apply to a group that passed the location
check. Harmless, but a trap for a future caller.

**`unit_block_reason`** (`cleanup.rs:1702`) is a single-root wrapper.
`unit_block_reason_roots_with` (`cleanup.rs:1728`) runs three ordered checks
over one `CleanupUnit`: (a) `unit.unmapped` non-empty blocks the unit, because
an output root with no physical identity has no bounded footprint
(`cleanup.rs:1732-1738`); (b) every group must be a cleanable artifact class,
and a private group must pass `admits` (`cleanup.rs:1535-1567`) — an idle
shared or external sibling stays in the invocation, an `Uncertain` sibling
does not; (c) every group must have `measured.is_some()`
(`cleanup.rs:1767-1776`). One `cargo clean` touches every group, so the unit
is skipped whole rather than cleaned in part.

**Authorization-infrastructure errors are scope blocks, not per-unit skips.**
`is_authorization_infrastructure_error` (`:1259-1271`) recognises only the two
`Err` prefixes ("cleanup authorization root", "cannot resolve cleanup root").
`Ok(false)` — private but outside the boundary — stays a per-unit
`SkippedUnauthorized` row, so authorization still cannot promote. The
infrastructure path raises `scope_blocked` and exits 1 (`:2775-2784`,
`:10559-10667`), pinned by `authorization_infrastructure_failure_scope_blocks_instead_of_per_unit_skip`
(`:13361-13365`).

**Is `allowed_output_roots` actually redundant?** `config.toml:37-38` claims it
is "currently operationally redundant because PrivateBounded output is normally
workspace-contained." **Assessment: consistent with the code, with a caveat.** The
reason is the classification rule at `workspace.rs:1734-1748`:
`PrivateBounded` means "every covering root **strictly below the workspace
root**"; `ExternalUnproven` means "output **outside workspace root**."
Classification depends on the *workspace root*, not on the clean root or allowed
roots — `build_groups` (`workspace.rs:2051`) takes only `&[ResolvedWorkspace]`. So
a `PrivateBounded` group's covering roots are always beneath the workspace root
and are already authorized by the `canonical_clean` branch at `:1638-1644` whenever
the workspace root is inside a clean root. That is the ordinary case.

The caveat: if `cargo locate-project` resolves a workspace root *above* the clean
root — legal for a member manifest whose workspace root is an ancestor — then
`PrivateBounded` covering roots can fall outside every clean root, and
`allowed_output_roots` becomes the only route to cleanability. The code
anticipates this: the error at `:1424-1429` tells the user to "add a
`cleanup.allowed_output_roots` entry or use a clean ROOT that contains it".
`missing_and_file_allowed_roots_authorize_nothing_but_are_not_fatal` (`:9327`)
covers the *negative* branches of the allowed-root validation, but I found no
end-to-end test of the positive path — a `PrivateBounded` group with covering
roots outside every clean root becoming `Cleaned` once an allowed root is
configured. An under-verified property, not a defect.

**A separate divergence.** ADR 001 `:62-64` defines `PrivateBounded` as "every
destructive output path is contained by an *authorized cleanup boundary*" — a
predicate over authorization roots. The code defines it over the *workspace root*
(`workspace.rs:2020-2039`). Reconciled by the argument above, but not the same
predicate, and the ADR's phrasing cannot be read literally alongside
`workspace.rs`.

---

## 6. Ownership and the proof universe

### The universe concept

A proof of exclusive ownership is meaningful only relative to a **complete set of
claimants**. If a second workspace under the same root cannot be resolved, you do
not know what it points at, so you do not know the first workspace's output is
really private. That is why the module carries a `ProofUniverse`: it holds the
complete set of output roots in play, and an incomplete universe makes every
proof inside it untrustworthy.

The mechanism flows in through `domain.rs`: `UnresolvedOwnershipParticipant
{ manifest, stage, reason, capability }` (`domain.rs:198-203`) is a discovered
manifest without authoritative Cargo coverage, and `ResolutionCoverage
{ workspaces, unresolved, discovered_manifest_count }` (`domain.rs:207-211`) is
resolution output *plus* explicit accounting of the discovered set, so "I
resolved some of them" cannot be confused with "I resolved all of them".

`cleanup.rs` obtains coverage from `workspace::resolve_workspaces_with_coverage`
(`:950`) and re-derives the guarantee at proof time in `refresh_combined_universe`
(`:4389-4519`). The refresh has four failure shapes: combined-root rediscovery
produced diagnostics; a manifest failed to re-resolve; an initial workspace id is
absent from the fresh set; a per-workspace refresh returned `None`, or a
different id/root. Each is a `ProofFailure` carrying an explicit code — the
`ProofFailure::new` discipline at `:719` exists so a prose edit cannot
silently reclassify the machine contract.

Two layers: `refresh_combined_universe` rediscovers *and* re-resolves from the
roots, then calls `refresh_proof_universe` (`:4310-4323`) to refresh each workspace a
second time — catching a change landing between the snapshot and the
per-candidate gate.

### `ProofUniverse` and hoisting

```rust
// cleanup.rs:4373-4376
struct ProofUniverse {
    fresh: Option<Vec<ResolvedWorkspace>>,
    failure: Option<ProofFailure>,
}
```

`RefreshedUniverse` (`:4368-4371`) pairs the fresh workspaces with the
refresh's own `blocking_participants`. `refresh_combined_universe` returns it
(`:4429-4565`), and `cleanup_proof_phase` reclassifies those fresh participants
before every dispatch (`:3081-3110`), so a participant stale at boundary
assessment that becomes active mid-run cannot slip past the fingerprint
comparison. The `broken-late-activity` case (`:14900`) with
`TouchOnSecondMetadataRunner` (`:15182`) asserts an `OwnershipUnproven` scope
block and zero clean spawns (C065 D1).

`get()` (`:4377-4387`) returns the fresh set or the typed reason it could not
be re-proven; the `(None, None)` arm is a defensive "ownership could not be
re-proven: no refreshed universe". Hoisting happens at `:2951` via
`get_or_insert_with`, so it is **lazy**: a run where every unit is skipped by
policy still spawns nothing. That is the mechanism behind the zero-spawn
property, not an accident of ordering.

Hoisting does not weaken the per-candidate guarantee. Each candidate is
*additionally* re-resolved immediately before its own gates
(`refresh_candidate = true` at `:2981`, implemented `:3349-3385`). The comment at
`:4682-4684` states it: "Each candidate still re-resolves its *own* workspace
through Cargo, so a workspace that changed after this snapshot is still caught
before anything is cleaned."

### `ProofRefreshMeter` and the concurrency cap

`PROOF_REFRESH_CONCURRENCY_CAP = 4` (`:3185-3188`). `ProofRefreshMeter`
(`:2853-2887`) counts in-flight `cargo metadata` only — it checks
`args.first() == "metadata"` at `:4253`, and `run_with_env` (`:4276`) passes
straight through un-metered, correctly, since env-carrying calls are the clean
itself. `refresh_proof_universe` (`:4310-4323`) sizes the pool as
`available_parallelism().clamp(1, 4)`. Work runs in batches
(`universe.chunks(concurrency)`); results are joined in input order and sorted
by root, so output is deterministic regardless of completion order. A thread
panic degrades to `(ScanCounters::default(), None)`, treated by the caller as a
re-resolve failure — fail-closed. Peak concurrency lands in
`counters.proof_metadata_peak_concurrency` and reaches the user through the
`--stats` line in `main.rs:755-775`.

This apparatus is an efficiency concern the project tracked explicitly, not a
safety mechanism: it keeps the *cost* of proving linear. Pinned by
`final_proof_cost_is_linear_in_the_number_of_workspaces` (`:12868-12870`), which
asserts the proof spawn count grows linearly, not quadratically.

### `ExecutionProof` field by field

`cleanup.rs:4101-4116`. The doc comment `:3968-3972` is the contract: it "binds
the complete frozen state of ONE workspace CleanupUnit … all re-proven against
the complete bounded ownership universe discovered under clean ROOT", and is
"consumed with no intervening mutation window beyond the spawn itself. This
minimizes (but does not eliminate) TOCTOU races and fails closed."

| Field | Asserts |
| --- | --- |
| `workspace_roots: Vec<PathBuf>` | The unit's workspace roots; set to `vec![unit.root.clone()]` (`:5229`). |
| `workspace_root: PathBuf` | Workspace root; becomes the spawn `cwd` (`:3205`). |
| `root_manifest: PathBuf` | The manifest for `--manifest-path` (`:5477-5478`). |
| `canonical_members: Vec<PathBuf>` | Sorted, deduped canonical member roots. |
| `target: PathBuf` | Proven target; becomes `--target-dir` and `CARGO_TARGET_DIR`. |
| `build: Option<PathBuf>` | Proven distinct build dir (`:5216-5222`), or `None` when build == target (`:5223-5227`). |
| `capability: CargoCapabilities` | `CargoBuildDirCapability` + env evidence; drives `frozen_env`'s refusals. |
| `covering: Vec<PathBuf>` | Complete dedup union of every affected physical covering root. The blast radius. |
| `pre_bytes: u64` | Pre-clean bytes of *that same union* — not a whole-workspace total. |
| `newest_activity: Option<SystemTime>` | Newest activity observed during the proof; feeds `min_inactive_seconds`. |
| `ownership: OutputOwnershipClass` | The **broadest** class among the fresh groups (`:4833`, `:4855`) — a postcondition of the re-proof, not a measurement. `Uncertain` is refused outright (`:4845-4854`). |
| `frozen_env: Vec<(OsString, OsString)>` | The exact env for the child; the provisional proof carries an empty vec (`:5249`), `frozen_env` is computed from it (`:5251`, fn `:5360`) and attached (`:5252-5255`). |

`type RevalidatedContext = ExecutionProof` (`:4081`) is a compatibility alias
still used by `frozen_env` and `clean_args`.

### `final_cleanup_proof` — the walkthrough

The doc comment `:4621-4625` enumerates the frozen state. Execution order in
`final_cleanup_proof_roots` (`:5067-5256`):

1. `:5079-5094` — `unit_block_reason_roots` re-run "defensive: the caller gates before
   dispatch, and the final proof must be the single authority consumed by any
   spawn."
2. `:4677-4681` — `hoisted.get()?`. If the universe could not be re-proven, the
   candidate dies with the typed `ProofFailure`.
3. `:4682-4723` — re-resolve *this* candidate, looked up by identity in the
   refreshed universe (`:4690-4695`); a changed identity (`:4704-4712`) and a
   failed re-resolution (`:4713-4722`) both fail.
4. `:4731-4732` — rebuild the complete fresh physical output graph; the
   candidate is then re-located in the fresh universe (`:4734-4745`) and the
   original candidate re-located in the scan-time universe (`:4746-4754`).
5. `:4733-4822` — member set (canonicalized with `canon_strict`, sorted,
   compared `:4783-4790`), package identity set (`:4791-4796`), target physical
   identity (`:4797-4815`), build-dir identity (`:4803-4822`). Comparisons are
   canonicalized so `/tmp` vs `/private/tmp` on macOS does not read as a change
   (`canon_strict` `:4757`, `:4771`).
6. `:4823-4864` — remap the fresh OutputSet onto the fresh graph; affected-group
   count must match (`:4826-4831`), no fresh group may be `Uncertain`
   (`:4845-4854`), and `workspace::outermost` + `sorted_same` must reproduce
   exactly the same covering union (`:4858-4864`).
7. `:4958-5065` — no *other* workspace in the fresh universe may overlap the
   candidate's affected output in either direction, and no other workspace's
   *source* tree may lie inside the cleaned region. This covers symlink and
   unresolvable roots the physical graph cannot represent, via
   `provable_output_paths` (`:4228`) and `resolve_as_far_as_possible`
   (`workspace.rs`). Fails closed.
8. `:5103-5121` — the cleaned region must not be nested inside a **package
   directory**. `cargo clean` removes whatever is under the root it is given, and
   a root inside another package's tree destroys that package's checked-in
   files.
9. `:5122-5151` — the cleaned region must not live inside a workspace's
   **source tree**. A resolved workspace's own output directory is exempt from
   the source-tree clause (`workspace.rs:1607`), exactly as it is in the
   classification; the on-disk containment check (`workspace.rs:1626`) still
   refuses a root that lives inside the victim package's own source
   directories.
10. `:5152-5154` — every covering root must exist, be a real directory, not be a
    symlink; "preflight changed: disappeared / became symlink / changed type"
    (`prove_covering_roots` `:5265`).
11. `:5155-5208` — the recency window (`:5158-5165`), fresh source activity per
    member (`:5183-5203`), and fresh output activity + sizing per covering root
    (`:4872-4950`). Both `t >= cutoff` and `t > start` are rejected
    (`:4918`, refusing at `:4914-4925`) — a future-dated mtime reads as active, not as old.
12. `require_cargo_markers` (call `:4927`, fn `:5728`): a covering root whose `CACHEDIR.TAG` is present
    must be a regular non-symlink file starting with Cargo's signature. A
    missing marker does not defer the root. Cargo refuses
    `cargo clean --target-dir` in that case and accepts the same directory,
    including a nested package `target/`, when `CARGO_TARGET_DIR` pins it and
    the flag is omitted. An invalid marker still defers.
13. `:5209-5227` — target/build resolution and the build==target collapse.
14. `:5228-5250` — assemble the provisional proof, compute `frozen_env` (`:5251`, fn `:5360`), attach (`:5252-5255`).

### The spawn-time re-proof of the package-directory rule

The proof re-proves, against the filesystem at the moment of the spawn, that
the cleaned region holds build output and nothing else. The package-directory
check lives inside the re-measurement (`:4899-4913`): each covering root is
re-measured with `traverse::measure_single_target` (`:4892`) and the unit is
refused if that measurement reports a package directory.

**The re-proof shares the classifier's discriminator because it shares its
measurement.** It does not re-implement the rule; it asks the same function the
sizing-time classification asked, and reads the same `TargetStats.package_dir`
field (`traverse.rs:323-325`). A directory that is Cargo's own `cargo package`
staging area is therefore judged identically at both points: the discriminator
is structural — a manifest beside the `<manifest>.orig` Cargo wrote when it
normalized the crate — and it fails closed on an unreadable or half-written
shape ([08-traverse](08-traverse.md)). A staging area that appears **between**
the sizing and the spawn is judged the same way both times, because the second
judgement is a fresh run of the same measurement rather than a different rule.

The source-tree clause is re-proved separately, at step 9 of the walkthrough
(`:5122-5151`), and it carries the same exemption the classification does: a
resolved workspace's own output directory is not a source tree
(`workspace.rs:1607`). The two exemptions are the same exemption; the
spawn-time check is where the proof catches a classification that was right
when it ran and wrong by the time the spawn happens.

**Why the work is repeated rather than reusing the scan's result: TOCTOU.** The
initial analysis (`resolve_cleanup_scope:2369`) ran at `scan_start`; the proof
runs immediately before the spawn. In between a workspace can be re-pointed,
gain a member, have its target redirected, gain a second owner, or be touched.
The comment `:3163-3169` is the honest statement of the residual risk: the proof
"was generated immediately before spawn and is consumed here with no
intervening mutation window beyond the spawn itself (fail-closed TOCTOU
minimization, not elimination)."

**On a conflict the proof aborts the candidate. It does not narrow, and it does
not continue.** Every gate above returns `Err(...)`; there is no partial-success
path and no "clean the subset that still looks safe." The rationale is
structural: one `cargo clean` affects the whole covering union, so no narrower
destructive action exists. Confirmed at the call site (`:2537-2558`): an `Err`
becomes a `Skipped` row via `failure.code` and the loop `continue`s.

### How a proof failure becomes observable

`ProofFailure { code, detail }` → `push_skipped_cleanup_result` (`cleanup.rs:2597-2617`) → a
`CleanResult { outcome: Skipped, reason_code: failure.code, before_bytes:
Some(unit.bytes), detail: failure.detail }`. `code` is assigned explicitly at
each proof gate via `ProofFailure::new`, so rewording an error string cannot
reclassify a machine-facing reason code; the unit-wide gate derives its code
from the unit itself (`unit_skip_code` `:3706`). Only the Cargo-refresh boundary
still derives `code` from text through `proof_skip_code` (`:3734-3760`), a
substring matcher kept as a fallback for pass-through Cargo/discovery strings
with no typed site. The comment at `:3747-3752` records the L9 correction:
"changed identity", "vanished", "disappeared" classify as *change*, while a
genuine Cargo/discovery failure classifies as *unproven*. The test
`proof_failures_distinguish_a_change_from_an_unproven_ownership` (`:12903-12929`)
pins those mappings.

---

## 7. The pre-spawn decision

`execute_pre_spawn_decision` (`:5340-5358`) is a thin wrapper: allocate
`ScanCounters::default()`, call `final_cleanup_proof`. Its doc comment
(`:5335-5339`) says it exposes "the same non-mutating gate set Execute runs
before spawn so tests can compare candidate dispositions with Simulate on
identical state without invoking Cargo clean."

**Verified finding: it has no callers.** `grep -rn 'execute_pre_spawn_decision'
src/` returns exactly one hit — its own definition at `:5340`. Not `main.rs`,
not `lib.rs`, not the test module. The public `final_cleanup_proof` is likewise
production-dead: its only references are `execute_pre_spawn_decision:3522`
(itself dead) and the tests at `:7381` and `:7737`.

The production pre-spawn authority is the **private**
`final_cleanup_proof_roots`, called at `:2972` with `refresh_candidate = true`
(`:2981`). This is *stricter* than the public wrappers, which pass
`refresh_candidate = false` (`:3405`, `:3233`): production re-resolves the
candidate itself; the public path does not.

So, corrected against the common framing: the last gate before any external
process is spawned is `final_cleanup_proof_roots` as invoked at `:2972`, not
`execute_pre_spawn_decision`. The latter is an unused public affordance —
possibly useful to an external consumer, but a reviewer must know it is not what
protects a real run.

### Why the zero-spawn property matters

For a blocked or empty cleanup the correct behaviour is to spawn no processes at
all — not "spawn, then decide not to delete." The concrete assertions in this
module:

| Test | Lines | Assertion |
| --- | --- | --- |
| `unresolved_scope_note_is_reported_without_blocking_any_mode` | `:7411` | All three modes; a reported in-boundary note never blocks and no clean runs. |
| `initial_shared_overlap_is_decided_conservatively_without_proof` | `:12691` | `proof_workspaces_refreshed == 0` — the gate blocks before any ownership proof. |
| `fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean` | `:11152` | All three modes; policy rejection precedes any clean. |
| `fresh_source_and_output_age_policy_rejects_before_any_cargo_clean` | `:11202` | All three modes. |
| `preview_is_default_and_simulate_invokes_no_clean` | `:7367` | Simulate: no clean call. |
| `simulation_parity_valid_private_reaches_cleanable_with_zero_clean_calls` | `:10562` | Simulate reaches cleanable with zero clean calls. |
| `combined_roots_share_one_ownership_proof_and_simulation_never_cleans` | `:13257` | Two roots, one shared universe proof; zero cleans. |
| `simulation_parity_missing_and_invalid_markers_both_skip` | `:10517` | A missing marker is cleanable in Simulate; an invalid signature skips in Simulate and CargoPreview. |
| `the_listing_never_spawns_a_clean` | `:7254` | The interactive listing never spawns a clean. |
| `metadata_failure_with_a_disjoint_claim_cleans_the_sibling` | `:8472` | A metadata failure whose conventional `target` claim does not intersect a sibling's does not block the boundary; the failed workspace is not a unit and the sibling cleans. |
| `nested_outputs_skip_at_unit_gate_with_zero_spawns` | `:8427` | A nested output is rejected at the unit gate with zero spawns. |

**Precision required:** "zero-spawn" here means **zero `clean` invocations**, not
zero processes. `cargo locate-project` and `cargo metadata` still run during
discovery and resolution, and the selector branch uses `runtime_cargo_release`
(`:2387-2390`, `:5547-5574`) to query `cargo --version`. No test in this module asserts
that *no* subprocess is created.

**Relationship between the two functions.** `execute_pre_spawn_decision` is
`final_cleanup_proof` with fresh counters; `final_cleanup_proof` is
`final_cleanup_proof_roots` with a locally built universe and
`refresh_candidate = false`. The gate logic is identical in all three — the same
numbered gate set (1–12 in the source comments, `:3454-3456`–`:3648`), same
`unit_block_reason_roots` first line. The only differences
are who supplies the universe and whether the candidate is re-resolved
individually. `final_cleanup_proof_roots` at `:5068` is the single authority
consumed by any spawn, and `:3454-3456` says so.

---

## 8. Selection policy and outcome

### `CleanupSelection` — which units are candidates (M014, M018)

`cleanup.rs:68-93`:

| Variant | Meaning |
| --- | --- |
| `All` | Every resolved unit is a candidate. `clean ROOT` and `clean --full`, which are already bounded by their own root selection. |
| `WorkingDirectory` | An **unresolved** anchor on the process working directory. Deliberately fail-closed: `admits` returns `false` until `resolved` has been called, so a caller that forgets to resolve it cleans nothing rather than everything. |
| `Ancestry(PathBuf)` | Units whose canonical workspace root is the anchor, an ancestor of it, or a descendant of it. |
| `Roots(Vec<PathBuf>)` | Units whose canonical workspace root is exactly one of these. The interactive selection produces this. |
| `ExcludeRoots { inner, roots }` | M018: every unit the **inner** selection admits, **except** those under (or equal to) an unproven learned root. |

`admits` (`:99-118`) matches `Ancestry` in **both** directions on purpose: an
operator standing inside a member of a virtual workspace must still select that
enclosing workspace, and an operator standing above several projects must be
able to select one of them. A descendant-only rule would make the common
virtual-workspace layout a silent no-op. `resolved` (`:126-144`) turns
`WorkingDirectory` into `Ancestry(cwd)`; an unresolvable working directory is
an `AppError::InvalidRoot` usage error, never a silent fallback to `All`.

`cli.rs` resolves argv but must not perform IO, so the maintenance spellings
emit the *unresolved* `CleanupSelection::WorkingDirectory` (through
`selection_for`, `cli.rs:675-683`), and `main.rs` calls
`CleanupSelection::resolved` before the engine runs. The `CleanupRequest`
doc comment says so at `cli.rs:298-306`. `clean ROOT` and `clean --full`
use `CleanupSelection::All` because they already bound their own scope.

**Units removed by the selection are reported, never dropped.** The engine
emits one `Skipped` row per excluded unit with `SkippedOutsideSelection`
(`:2309-2334`), carrying the unit's measured bytes and a detail naming the
anchor (`selection.describe()` `:152-168`). Silence here would be the M012A
silent-no-op defect in a new place. `outside_selection_is_reported_rather_than_silently_dropped`
pins it.

#### `ExcludeRoots` — the coverage exclusion (M018)

`ExcludeRoots` (`cleanup.rs:87`) is a **narrowing filter**, not an
allow-list: "every unit the inner selection admits, except those under an
unproven learned root". The doc comment states the asymmetry with the
`Roots` variant that `-i` produces — *"the verdict's granularity is the whole
learned root"*, so an exclude-list is the honest shape.

Four properties are load-bearing, and each is a separate guarantee:

1. **It is applied AFTER ownership classification.** The selection is consulted
   at `cleanup.rs:3438-3443`, in the loop that partitions the resolved units into
   `units` and `unselected` — *after* `build_groups` has classified ownership
   across the complete resolved universe (`cleanup.rs:3435-3448`). A shared
   output between a proven root and an unproven one therefore stays `Shared`.
   An idle shared artifact directory is still cleanable. Applying the exclusion earlier — to the roots, or
   to discovery — would be the ADR 006 defect.
2. **It removes candidates only.** It cannot add one or reclassify one.
   `admits` (`:99-118`) is the *inner* selection's answer AND-ed with "not
   under an unproven root"; there is no path by which an excluded unit becomes
   a candidate. It is also the one filter shape that may move the **proof
   boundary**, and that is a deliberate exception with its own authority, not
   a loophole — see the note below.
3. **It composes with any declared selection.** `excluding` (`:152-173`) wraps
   the current selection in an `ExcludeRoots`; if the selection is *already* an
   `ExcludeRoots`, the two root lists are merged and the inner selection is
   kept (`:252-262`). An empty root list is a no-op (`:248-250`).
4. **The comparison is canonical on both sides.** `path_is_within`
   (`:206-208`) canonicalizes both the unit's root and the unproven root, so a
   symlinked prefix (macOS `/var` vs `/private/var`) cannot fail open and leave
   an unproven workspace a candidate.

`resolved` recurses into the inner selection (`:126-144`), so an unresolved
`WorkingDirectory` inside an `ExcludeRoots` is still resolved before the engine
runs — the exclusion does not become a way to skip the resolution.

**The one exception, and why it is not the ADR 006 shortcut.** The exclusion
also places the unproven root outside the **proof boundary**: an unreadable
region inside it blocks *that root*, not the whole scope. ADR 008's acceptance
record decides this — *"an unreadable region inside a learned root blocks
**that root**"* — and ADR 007's amendment of the same date says it from the
other side: *"`clean --full` no longer blocks whole-scope on any unprovable
participant."* The exclusion states a **proof** fact (that root's traversal did
not complete), not an operator's narrowing, which is why it is the one shape
that may move the boundary.

Two things did **not** move with it, and both are load-bearing:

- **Discovery does not narrow.** The excluded root's manifests are still
  discovered, resolved, sized and classified — property 1 above — so a shared
  output between a proven root and an unproven one stays `Shared`.
- **Every other unreadable root still blocks the scope that contains it.** An
  unreadable automatic root is indeterminate coverage, not absence, and
  `unreadable_automatic_root_blocks_instead_of_omitting` keeps saying so.

The engine can only implement the per-root rule because it walks **per root**:
a traversal error carries **no path** — the upstream walk's error event has no
child path — so the root that produced it is the only attribution available.
`CleanupSelection::excludes_coverage_root` is the predicate that says "this
root's incompleteness was already judged and disclosed"; a pathless diagnostic
from any other root is in-boundary and blocks.

**The removal has a reason of its own.** `exclusion_reason`
(`cleanup.rs:203-222`) returns the typed reason a unit was removed, when the
removal has one: `CleanupReasonCode::SkippedIncompleteCoverage`
(`cleanup.rs:418`, spelled `skipped_incomplete_coverage` at `cleanup.rs:418`).
Every other variant returns `None`, and the report then uses the ordinary
`SkippedOutsideSelection`. The two facts are deliberately not conflated: one
says "you did not ask for this", the other says "this could not be proven".
The engine reads it at `cleanup.rs:1942-1953`, where the excluded unit's row is
built.

**It is a filter, not a block.** The unproven root's workspaces are still
*discovered, resolved, sized and classified* — they are removed from the
candidate set, not from the discovery set. That is why the exclusion carries a
typed *skip* reason rather than an ownership failure.

### `CleanupPolicy`

`cleanup.rs:580-585`, `#[derive(Default)]`:

| Field | Default | Enforced at | Notes |
| --- | --- | --- | --- |
| `min_reclaimable_bytes: u64` | `0` | `:1964-1978` (scan `unit.bytes`) and `:1751` (fresh `proof.pre_bytes`) | Checked **twice** — cheaply before the proof, authoritatively after. |
| `min_inactive_seconds: Option<u64>` | `None` | `:2097-2122` | Only **after** the proof, against `proof.newest_activity`. A missing timestamp is treated as too recent (`:3022-3032`), not as "no data, allow". |
| `include: Vec<String>` | empty | `:1902-1909` | Empty ⇒ no include filtering. |
| `exclude: Vec<String>` | empty | `:2665-2674` | Always applied; an empty `GlobSet` never matches. |

Config interaction is `main.rs:354-370`. CLI overrides configured per field, and
for the two list fields an **empty CLI list falls back to config**:
`min_reclaimable_bytes: min_reclaimable_bytes.unwrap_or(configured.min_reclaimable_bytes)`,
`min_inactive_seconds: older_than.or(configured.min_inactive_seconds)`,
`include`/`exclude`: `if … .is_empty() { configured.… .clone() } else { … }`.
Consequence: a user cannot express "ignore the configured exclude list" from the
CLI, because omitting the flag is indistinguishable from passing an empty list.

### Where selection sits relative to proof

`config.toml:41` says the policy is "applied after complete ownership
resolution." **Verified — and the real ordering is more granular.** Within the
unit loop (`:1856-2408`):

```text
1467  include globs           ─┐
1477  exclude globs            │
1488  package capability        ├─ BEFORE the unit gate and BEFORE the proof
1500  profile capability        │   (no clean call, no proof)
1511  package spec resolvable   │
1537  selector + min-size       │
1547  min_reclaimable_bytes     ─┘   (uses scan-time unit.bytes)
1568  unit_block_reason_roots  ─┐
1610  ProofUniverse::refresh    │
1629  final_cleanup_proof_roots│  proof
1661  min_reclaimable_bytes     │   (uses FRESH proof.pre_bytes)
1674  min_inactive_seconds     ─┘   (needs proof.newest_activity)
1756  mode dispatch → spawn
```

Ownership resolution does complete before the loop, so `config.toml:41` is
accurate. But selection is *split*: glob and capability filtering plus the first
size check are pre-proof; the authoritative size check and the age check are
post-proof. No path lets a selector narrow a proof — a selector only reaches
`clean_args` (`:4133-4159`) and affects the spawn.

### `CleanupSelector` and globset

`Profile(String)` / `Package(String)` filter what the *invocation* cleans, not
which units are considered: `--profile <p>` / `--package <q>`. Package specs
are resolved against the workspace's own package list before any spawn, via
`resolve_package_spec` (`:5583-5614`): exact name, exact id, `name@version`, and
`name@1.2`-style partial versions through `semver_spec_matches` (`:5628`, which
accepts a 1- or 2-component numeric prefix). Ambiguity is rejected twice —
multiple matches, and, even with one match, a duplicate package *name* anywhere
in the workspace. A spec that fails becomes `SelectorInvalid` (`:2718-2725`).

Selectors interact with policy in a way that is easy to miss: a selector plus a
non-zero `min_reclaimable_bytes` skips the unit with
`SelectorEstimateUnavailable` (`:2730-2735`), because `before_bytes` is the whole
output union, not the selector's share. There is also a runtime capability gate:
`runtime_cargo_release` (`:5547-5575`) parses `cargo --version` and asks
`workspace::clean_capabilities_from_version` (`workspace.rs:280-285`); an
unsupported runtime yields `SelectorUnsupported` before the unit is considered
(`:1911-1930`).

Matching uses `globset`. `compile_policy_globs` (`:3694-3704`) builds a
`GlobSet` per field, mapping a bad pattern to
`AppError::Config("invalid cleanup policy glob ...")`. Patterns match
`unit.root` — the **workspace root**, not the output directory (`:1902`,
`:1551`). Full `globset` syntax is available (`*`, `**`, `?`, `[…]`, `{a,b}`), and
because `Glob::new` is called without `literal_separator(true)`, a single `*`
crosses `/` — `**` is the correct way to say "any depth".

### Disposition, outcome, result, report

`PolicyDisposition` (`:790-797`) is serde snake_case, mapped at
`output.rs:271-282`. It is set only on rows that reached the policy stage:
`Selected` on a row that passed every gate and spawned, or one of the five
other dispositions on a policy skip. A row blocked by the ownership gate or the
proof carries `None` — so **`policy_disposition` is not a "was it considered"
flag**; it means "policy made this call."

`CleanResult` (`:635-650`) is one row per unit. `CleanReport` (`:891-928`):

| Field | Set at | Meaning |
| --- | --- | --- |
| `results` | loop `:1856-2408` | One `CleanResult` per unit that produced a row. |
| `diagnostics` | `:2421`, `:3411` | Diagnostic count; also incremented on post-clean measurement failure (`:3411`). |
| `failed` | `:2422`, `:3342`, `:3342` | Cargo spawn/exit failures. Drives exit code 1. |
| `mode` | `:898` | The run's `CleanMode`. |
| `counters` | `:2437-2439`, `:2424`, `:2584` | `ScanCounters` including all `proof_*` fields. |
| `scope_blocked` | `:2148`, `:2161`, `:2175`, `:2198`, `:2242`, `:2776`, `:2838`, `:2903` | `Some` only for a typed whole-scope block. Renders alone and returns early. |
| `unresolved_ownership` | `:2426` | `UnresolvedOwnershipParticipant` list — ADR 007: boundary-relevant only. |
| `out_of_scope_unresolved` | `:2427` | Count of manifests that did not resolve **outside** the selected scope. Reported, never blocking. |
| `selected_roots` | `:2428` | The collapsed root set actually cleaned. |
| `discovered_manifests` / `resolved_workspaces` / `units_considered` | `cleanup.rs:2432`/`cleanup.rs:2433`/`:2388` | Counts for the combined scope header. |
| `effective_policy` | `:2432` | The config/CLI merge result, echoed so JSON consumers see what applied. |
| `selector` | `:2433` | The active selector, if any. |

`render()` (`:1013-1019`) sorts rows size-descending with a stable path tie-break,
prints the combined scope header when roots are set (`:832-842`), emits the
out-of-scope line when the count is non-zero (`:623-628`), and closes with a
mode-specific footer (`:753-769`). With a selector active, size labels switch from
"before"/"after" to "output-union before"/"output-union after" because the
numbers are the whole union — the same distinction `output.rs:190-203` makes: with a
selector active, `before_bytes` and `selector_estimate_bytes` are both `None`
and `output_union_before_bytes` carries the union.

---

## 9. Invariants and edge cases

### Can any code path reach a clean spawn or a deletion without a fresh proof?

**No.** The clean spawn's three `runner` arms (`cleanup.rs:3318`, `cleanup.rs:3320`,
`cleanup.rs:3322`) sit inside `CleanMode::CargoPreview | CleanMode::Execute`
(`cleanup.rs:3165`); `proof` is bound at `cleanup.rs:2540` and passed by value
to `cleanup_dispatch_phase` (`cleanup.rs:2565-2567`) with no `continue`.
Other production calls: the proof-refresh meter (`cleanup.rs:4300`, `cleanup.rs:4314`)
and the selector-gated `--version` query (`cleanup.rs:5619`). `ExecutionProof`
(`cleanup.rs:4094-4098`) says "earlier `RawGroup` data cannot drive mutation
decisions", and the spawn arm's `CleanResult` literals copy from `proof.*`,
never `unit.*`; `unit_block_reason_roots` is gate 1 (`cleanup.rs:5148`).

Two gates sit *between* the proof and the spawn, both re-verifying rather than
re-proving: `prove_covering_roots` (`:5265-5333`) and `require_cargo_markers`
(`:5728-5735`). Both are the same functions the proof uses, so both refuse the
same states with the same codes. A failure in either skips the unit instead of
spawning.

**Caveat stated precisely:** non-clean spawns happen without a proof and
legitimately so — `cargo locate-project` and `cargo metadata` during resolution,
and `cargo --version` for selector capability. The invariant is about the
*destructive* spawn.

### Is `Simulate` guaranteed to spawn nothing destructive?

**Structurally, not by convention.** The `match mode` at `:2204` routes
`CleanMode::Simulate` to an arm (`:3143-3161`) containing no `runner` call at
all — it pushes a `CleanResult` and moves on. `clean_args` is reachable only from
the `CargoPreview | Execute` arm (`:2266`) and adds `--dry-run --verbose` only
for `CargoPreview` (`:5471-5474`). So `Simulate` is prevented twice over: it
never reaches the dispatch, and if it somehow did, the arg builder would not
produce a non-dry-run clean. No flag combination turns `Simulate` into a clean;
`cli.rs:149-162` makes the mode flags mutually exclusive. `Simulate` does run
the *full* proof — it is a rehearsal of the destructive path, not a cheaper one.

### What happens when the ownership universe is incomplete?

**Three different answers depending on when incompleteness is detected, and
which side of the boundary it sits on. This is the most important distinction in
the module.**

**(a) Incomplete *inside* the boundary at scan time.** What blocks depends
on the selection and on whether the unknown's output can be named.

- An explicit root and the maintenance anchor (`CleanupSelection::All` and
  `Ancestry`) still abort the boundary when an in-boundary discovery
  diagnostic remains, or when an in-boundary `MergeAll` participant's claim
  is unbounded (`:2163-2188`). `resolve_cleanup_scope` returns no units in
  that unbounded case (`:3613-3625`).
- A finite claim does not abort. `classify_output_claims` (`:405-441`)
  groups located manifests by the workspace root locate named, and
  `finite_output_directories` (`:274-400`) selects each directory's legacy
  `config` by following metadata (a broken symlink falls through to
  `config.toml`), treats a top-level `include` as unbounded, reads
  `build.target-dir` / `build.build-dir` against the parent of the containing
  directory with fail-closed base resolution, and resolves environment output
  paths against `workspace_root`: `CARGO_TARGET_DIR` over
  `CARGO_BUILD_TARGET_DIR` over config over `<workspace>/target`, plus
  `CARGO_BUILD_BUILD_DIR`. Unreadable or unparseable selected config, an
  explicitly non-absolute `CARGO_HOME`, a missing located root, or an
  unaccounted source is unbounded. Before each spawn the fingerprint is
  compared again (`:3100-3101`); a change blocks the units not yet spawned.
  A unit whose covering path intersects a claim is `skipped_output_claim`
  (`cleanup.rs:3110-3121`).
- `cargo cleanme --full` is `CleanupSelection::PerLearnedRoot`
  (`src/cli.rs:695-702`). `boundary_admits` treats it like `All`
  (`:3431`). `attribute_learned_root_blocks` (`:472-473`) attributes unbounded
  unknowns and walk diagnostics to the proven learned roots that contain
  them. Those units are `skipped_root_blocked` (`cleanup.rs:2276-2288`). Other proven
  roots proceed. An unattributable diagnostic is
  `IncompleteDiscovery` (`:2148-2155`). Every proven root blocked is the
  existing scope block, zero rows, zero spawns (`:2222-2244`).

Pinned by `an_unbounded_unknown_blocks_only_its_learned_root`,
`an_explicit_root_with_an_unbounded_unknown_still_blocks`,
`metadata_failure_with_a_disjoint_claim_cleans_the_sibling`, and
`output_claim_probe`.

**(b) Incomplete *outside* the boundary → reported, never blocking.** This is
ADR 007's central correction. The three-way split is computed by
`split_unresolved_for_boundary` (`:3857-3887`) over two boundary predicates:
`manifest_boundary_admits` (`:3825-3850`) for unresolved participants, which
tests the manifest against the root in both directions so an ancestor manifest
owning a selected member is in-boundary for `Ancestry`, `Roots`, and
`WorkingDirectory`, and `boundary_admits` (`:3792-3814`) for directory/path
diagnostics. Both recurse through `ExcludeRoots`; excluded roots narrow the
proof boundary without dropping manifests from discovery. The tests
`ancestor_manifest_is_admitted_for_anchor_and_root_selections` (`:8041`) and
`exclude_roots_admits_manifests_for_roots_and_working_directory_inner`
(`:8075`) pin both halves.

| Bucket | Predicate | Effect |
| --- | --- | --- |
| Out-of-boundary | `!manifest_boundary_admits(selection, &participant.manifest)` (`:3871-3874`) | Informational `out_of_scope` diagnostic; **never blocks** (`:4013-4022`). |
| In-boundary `MergeAll` | `workspace::attribute_unknown` returns `UnknownDisposition::MergeAll` (`src/workspace.rs:562-570`) | A finite claim holds intersecting units (`skipped_output_claim`). An unbounded claim blocks the current boundary. On `PerLearnedRoot` that boundary is the proven learned root (`cleanup.rs:2225-2294`). |
| In-boundary `PassengerOf` / `ScopeNote` | `attribute_unknown` names an owner or a scope note (`src/workspace.rs:562-588`) | Reported, never blocking. `RefusedByCargo` does not grow a claim. |

The counts that drive the decision are: `unbounded_blocking_count` (`:3918-3927`),
`boundary_discovery_diagnostic_count` (`:3930-3955`), and the out-of-scope
diagnostic count (`:2074`). The count of out-of-boundary unprovables
travels to the report as `out_of_scope_unresolved` (`:2419`) and is rendered as
one bounded human line (`:1034-1038`) so "the boundary is clean" can never read as
"the system is clean". The flagship twin is
`out_of_anchor_poison_does_not_block_anchor` (`:7987`), which fails against the
old whole-scope rule by construction; the twin
`scope_note_in_second_root_does_not_block_first_root` (`:13382`) covers the
cross-root case.

**(c) Incomplete at *proof* time → the transaction aborts.** The hoisted
universe is built once (`:2030-2036`) and shared, so a `ProofUniverse.failure`
makes `hoisted.get()` (`:2041`) fail for *every* candidate, and the engine
raises a typed `ScopeBlock` and returns (`:2965-2970`) rather than emitting N
skipped rows. This is the M-2 correction: an unprovable universe is a scope
block (exit 1), not a run of silent per-unit skips. Pinned by
`universe_workspace_that_cannot_reresolve_fails_closed` (`:12382`).

**(d) The zero-unit edge.** A run that proves zero units while anything is
unproven proves nothing: `units.is_empty() && unselected.is_empty() &&
!unresolved_ownership.is_empty()` raises the standard unproven-ownership block
(`:1464-1478`). Units merely *unselected* do not count — the M014 elsewhere case
reports skipped rows and stays exit 0.

**The residual asymmetry.** The *human* surface reports the out-of-scope count
(`:629-634`), but `CleanupV1` has no field for it: the JSON DTO
(`output.rs:49-68`) carries `unresolved_ownership` as a *count* (`output.rs:55`)
and `unresolved_participants` (`output.rs:56`), but nothing for the
out-of-scope population. "the system is not clean, the boundary is" exists in
prose only. The JSON *does* carry the block itself — `scope_blocked` and
`scope_reason` (`output.rs:53-54`) — so the block/no-block distinction survives
JSON even though the out-of-scope count does not.

### Scoped proof is the default (M017, ADR 007)

Out-of-scope blocking was the product defect, so the proof boundary is the
selected scope and there is no opt-in. Discovery, resolution, grouping, and unit
construction still run combined over the whole selected-root scope (M014
measurement: narrowing discovery would promote `Shared` to `PrivateBounded`);
cross-boundary claims still force `Shared`/skip at grouping time. Only the
block decision is boundary-scoped.

Mechanically, in `clean_with_roots_policy_selector_guarded` (`:2342`):

1. `resolve_cleanup_scope` (`:3977`) splits every unresolved participant three
   ways (`split_unresolved_for_boundary`, `:3857-3887`): out-of-boundary
   manifests become informational `out_of_scope` diagnostics; in-boundary
   passengers and scope notes join `unresolved_ownership` as
   reported-but-never-blocking. An unbounded in-boundary `MergeAll` returns
   no units, except on `PerLearnedRoot`, where units are still built so the
   other learned roots can proceed (`:4028-4038`). A finite claim never
   suppresses unit construction. Grouping still sees every resolved
   workspace.
2. The scan-time block sites then attribute. On `PerLearnedRoot`,
   `attribute_learned_root_blocks` (`:477`) skips the proven roots that
   contain an unbounded unknown or a walk diagnostic and proceeds with the
   rest (`:2141-2162`). On every other selection, an in-boundary discovery
   diagnostic or an unbounded claim returns the typed scope block
   (`:2163-2191`). Out-of-boundary participants are already diagnostics.
3. `refresh_combined_universe` (`:4429`) re-applies the boundary rule against
   the fresh workspaces instead of carrying a scan-time tolerated list:
   out-of-boundary and in-boundary passenger/note unknowns stay tolerated; only a
   fresh in-boundary `MergeAll` invalidates the refresh. H-2 rediscovery stays
   combined (mid-run change detection is not poison reporting) — see
   `universe_manifests_stable` (`:3504`) and
   `mid_run_manifest_growth_blocks_remaining_scope` (`:7578`).
4. The output environment — all three variables `CARGO_TARGET_DIR`,
   `CARGO_BUILD_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR`
   (`OutputProvenanceSnapshot` `:857-861`, `snapshot_output_env` `:866`) — is
   re-verified before every unit dispatch (`output_env_matches` `:878`, against
   the snapshot taken at `cleanup.rs:2446`); any mismatch blocks the remaining
   units before any further spawn, in every mode (Simulate rehearses it). C065
   D10 added the third variable; the snapshot unit test (`:7605-7653`) and
   `environment_change_blocks_remaining_units` / `environment_change_probe`
   (`:8739`, `:8770`) cover the wired block.

The machine surface *lost* a field: `CleanupV1.islands` / `IslandV1` are gone.
The key-set test was updated deliberately rather than deleted
(`output.rs:760-770`), so a future field addition fails that test and forces a
conscious contract decision. `unresolved_ownership` is boundary-relevant only
and out-of-boundary poison travels in `diagnostics` as `out_of_scope`
(`DiagnosticCategory::OutOfScope`, `domain.rs`). Exit aggregation is
untouched: `scope_blocked` stays set, so exit 1 falls out structurally.
`-i` lists the selected units and refuses on a boundary block exactly as before
(`list_cleanup_candidates` `:3529`, `listing_offers_rows_with_no_block` `:8672`,
`listing_refuses_blocked_boundary` `:7070`).

**What M015/M016 left behind.** The M015 proof-island certificate and the M016
`--partitioned` flag were removed before publication; the flag and the `islands`
axis never shipped. What carries forward is the certificate's load-bearing
remainder, now the default rule: byte-capability is still the sharp edge; the
environment snapshot and mismatch detector (`snapshot_output_env` `:866`,
`output_env_matches` `:878`) are still re-verified before every unit dispatch;
and the "from the Nth metadata call" race-injection idiom survives as the
module's core test mechanism. History (M015 parity proof, hostile controls) is
in the M015/M016 closure records; the computation, the flag, and the human/JSON
island sections are gone.

### What happens when the proof detects a mid-transaction change?

The candidate is skipped; the run continues to the next unit.

| Change | Line | Message |
| --- | --- | --- |
| Member set changed | `:3768-3773` | "workspace changed before cleanup; skipped: member set changed" |
| Package identity set changed | `:3776-3779` | "…Cargo package identity set changed" |
| Target redirected | `:3789` | "…target changed (was X, now Y)" |
| Build dir changed | `:3789-3790` | "…build-dir changed (was X, now Y)" |
| Group count changed | `:3796-3801` | "…physical output group set changed" |
| Ownership degraded | `:3806-3812` | "ownership changed before cleanup; skipped: output X is now Y" |
| Another workspace now overlaps | `:3826-3841` | "…another discovered workspace (W) now overlaps cleaned output P" |
| Another workspace's source inside the region | `:3846-3857` | "…source tree S of another discovered workspace (W) lies inside cleaned output C" |
| Covering root gone/type/symlink | `:4032-4054` → `:3704-3732` | "preflight changed: …" |
| Source became active | `:3906-3913` | "…source became active" |
| Output became active | `:3953-3958` | "…output became active" |
| Marker invalid | `read_cache_marker` | "Cargo CACHEDIR.TAG is not a regular file…" or "…cache marker signature…" A missing marker is not this row. |

Covered by `RaceRunner`-based tests: `race_target_replacement_skips_before_clean`
`:10592`, `race_covering_root_disappears_skips` `:10834`,
`race_output_becomes_recent_skips` `:10849`,
`race_source_becomes_recent_skips` `:10871`,
`race_marker_disappears_and_changes_skip` `:11065`,
`race_covering_becomes_symlink_skips_and_changes_classification` `:11096`.
The cross-workspace variants use `StagedCargo` instead:
`cross_workspace_overlap_race_into_target_skips_candidate` `:12213`,
`cross_workspace_overlap_race_into_distinct_build_skips_candidate` `:12253`,
`candidate_target_or_build_change_still_skips` `:12467`.
`BuildChangingRunner` covers the build-dir capability flip (Equal → Distinct) in
`simulation_parity_changed_build_dir_and_unsupported_capability_both_skip` `:10726`.
`MetadataMutationRunner` covers a workspace-root change, a newly added member,
and malformed metadata JSON from the second metadata call onward, in
`direct_metadata_refresh_detects_workspace_root_and_member_changes` `:10619`.

### Are two units sharing physical bytes prevented from racing?

**Yes, by construction rather than by locking.** Three independent mechanisms:

1. **Classification.** Two workspaces pointing at the same physical output produce
   one group with two owners, classified `Shared`, failing
   `unit_block_reason_roots:946` for every unit that touches it.
2. **Initial-graph decision.** Overlap present in the *initial* complete graph is
   decided conservatively from that graph alone, before any proof work —
   `initial_shared_overlap_is_decided_conservatively_without_proof` (`:12428`)
   asserts `proof_workspaces_refreshed == 0`, i.e. the gate blocks before the
   proof is even built. A shared pair cannot reach a spawn via either unit.
3. **Fresh re-check.** Proof step 7 (`:5097-5102`) re-derives the graph and
   re-checks that *no other* workspace overlaps the candidate's covering union in
   either direction, including symlink and unresolvable roots the graph cannot
   represent. The unit loop at `:1856` is strictly sequential — no unit spawns
   until the previous spawn has returned.

`PerPathFailRunner` (`:9507-9510`) tests a different property: that one unresolvable
manifest blocks a *sibling* workspace that is perfectly clean — the completeness
property of the third question, not a byte race. The byte-race property is
covered by `StagedCargo`'s multi-workspace fixtures (`cleanup.rs:12476`, `cleanup.rs:12516`; stage at `cleanup.rs:12496`, `cleanup.rs:12534`).

### Is deletion by `cargo clean`, by `std::fs::remove_dir_all`, or both?

**By `cargo clean` only.** Verified three ways: `grep -n 'remove_dir_all'
src/cleanup.rs` finds only four hits, all inside the test module (`:8178`,
`:8441`, `:9742`, `:9763`), and the module's own trailing comment `:3917`
says "direct deletion remains prohibited (no `remove_dir_all` in production)";
the only mutation path is the child process at `:3313-3320`; and ADR 001
`:135-167` requires "invokes Cargo rather than recursively deleting output…
Cargo-cleanme never deletes Cargo output trees directly."

**Can a direct filesystem removal bypass Cargo's bookkeeping? No — because there
is none.** Cargo's invariants (lock files, `CACHEDIR.TAG` handling, fingerprint
bookkeeping) stay consistent by construction, and the tool cannot accidentally
delete a `target/` tree Cargo believes is live. The cost is inheriting Cargo's
deletion semantics wholesale, including future changes to what `cargo clean`
removes — the intended trade (ADR 001 `:247`). The module does read the
filesystem (measures, reads `CACHEDIR.TAG` `:4318`, touches mtimes through
measurement) but never writes.

### Worst case if the process is killed mid-transaction

**No cleanup.rs operation is non-atomic in a way that can corrupt a workspace,
because cleanup.rs performs no mutation of its own.** The only mutation happens
inside the `cargo clean` child. Killed before the spawn: nothing happened.
Killed during `cargo clean`: the observable state is a partially emptied target
directory, which Cargo treats as a cache miss and rebuilds; no workspace *sources*
are damaged, because a source tree used as an output root is classified
`Uncertain` upstream and can never be a cleanup target
(`workspace.rs:1572-1580`; test `source_tree_as_output_root_is_never_cleaned` `:12488-12491`). Killed after the spawn but before `measure_union` (`:3300`): the
cleanup happened but no `after_bytes`/`observed_decrease` is reported —
under-reporting, never over-reporting.

The two variables that could redirect a child to the wrong directory are both
pinned: `--target-dir` (`:5519-5522`), `CARGO_TARGET_DIR` (`:5444-5447`),
`CARGO_BUILD_BUILD_DIR` (`:5450-5453`, `:5464-5467`). `--locked` (`cleanup.rs:5546`) prevents a
lockfile update. I found no non-atomic window here that could leave a workspace
in an unintended state.

### Can a symlinked output root redirect a deletion outside the intended scope?

**Within one process, no. Across the proof→spawn window the race is real and the
code says so.**

| Site | Check |
| --- | --- |
| `validate_cleanup_root:2627-2645` | A clean ROOT must be absolute (`:2754-2759`) and a real, non-symlink directory (`:2764-2769`). |
| `covering_is_authorized_roots:836-841` | A symlink allowed root is `Err`. |
| `workspace.rs:1572-1580` | A symlink output root marks the whole workspace `Uncertain` upstream. |
| Proof `:3892` → `prove_covering_roots:3478-3506` | Every covering root re-checked with `symlink_metadata`; a symlink is "preflight changed: covering root became symlink". |
| Proof `:5006-5015` | Symlink/unresolvable *other* roots compared via `provable_output_paths` so they cannot be silently ignored. |
| `measure_union:3723-3741` | Post-clean measurement refuses a path that changed type or became a symlink (`:4347-4349`). |
| Pre-spawn `:1874-1878` | The covering-root proof is re-run at the last moment, immediately before the spawn. |

Tests: `symlink_allowed_root_rejected_and_shared_forbidden` `:9029`,
`symlink_build_identity_skips_entire_unit` `:12001`,
`cross_workspace_symlink_into_candidate_output_fails_closed` `:12285`,
`cross_workspace_symlinked_ancestor_into_candidate_output_fails_closed` `:12355`,
`race_covering_becomes_symlink_skips_and_changes_classification` `:11096`,
`prove_covering_roots_refuses_symlink_swap_with_change_code` `:9262`. The
honest limit is `:1845-1847`: between the symlink check and the child's own
`open()` there is a window, minimized rather than eliminated. Closing it entirely
would require `cargo clean` to re-verify, outside this design.

### Does cleanup ever delete anything outside a workspace's own `target/`?

**No, and the code is stricter than the ADR's framing.** ADR 001 `:88-89` defines
`PrivateBounded` relative to "authorized cleanup boundaries". The implementation
is narrower: `workspace.rs:2020-2039` requires every covering root to be **strictly
below the workspace root**, disjoint from every member source root, with every
universe root represented in the graph. Anything outside the workspace root is
`ExternalUnproven` (`workspace.rs:2037`). An idle one is cleanable when it is a
real artifact directory with Cargo's cache marker and it does not contain a
source tree (§5).

Two secondary facts: the *invocation* is still
`cargo clean --manifest-path <workspace root>`, so what Cargo removes is whatever
Cargo believes belongs to that workspace — the module's job is to ensure that
belief is safe, which it does by proving the union before the spawn and freezing
the target via two independent mechanisms. And `build` output is a distinct root
from `target` inside the same unit (`:4068-4069`), covered by the same
workspace-root rule, with the union deduplicated so an equal build==target counts
once (`equal_and_nested_target_build_are_one_unit_and_one_invocation` `:12171`).

### Is the exit-code behaviour correct?

`main.rs:1119-1136` returns `1` if `report.failed > 0 || report.scope_blocked.is_some() || !unproven.is_empty() || held`, where `held` covers `report.roots_blocked > 0` and any result row whose reason is `SkippedRootBlocked` or `SkippedOutputClaim`.
`report.failed` is incremented only at `:2276` (spawn error) and `:1911-1913` (non-zero
exit). `scope_blocked` is set only at the typed block sites listed in §8 — the
two scan-time boundary sites, the zero-unit edge, and the mid-run block sites
(the premise recheck, the universe refresh failure, the H-2 rediscovery, and the
environment mismatch).

**Is `scope_blocked` the right signal for "partial failure"? Partly.** It is
right for *scope-level* blocking and correctly forces exit 1 there. Two gaps:

1. **A run where every unit is legitimately `Skipped` also exits 0** — correct,
   since skipping is not failure. But a machine consumer then cannot distinguish
   "nothing to clean" from "could not prove, so cleaned nothing" without
   inspecting `reason_code` per row. The data is available, since
   `CleanupReasonCode` is a stable vocabulary; only the aggregate conflates it.
2. **The out-of-scope count is not in the JSON.** `out_of_scope_unresolved` is
   rendered in the human report but has no field in `CleanupV1`, so a machine
   consumer cannot tell "the boundary is clean" from "the system is clean".

I found no case where exit 0 follows an unsafe clean, and no case where a Cargo
failure goes uncounted. The gap is consistency of the *blocked* signal, not a
safety hole.

---

## 10. Testing

**Numbers (verified by grep):** 166 `#[test]` functions; the test module opens at
`:5830` (`#[cfg(test)]` at 5829), so production is everything outside
every `#[cfg(test)]` scope — 5824 lines — and the test module runs 5830–15531
(9702 lines, 62% of the file). One earlier item is test-only but is *not* the
module: the `#[cfg(test)]` helper `runtime_clean_capabilities` at 5648–5651.
No fixture
files are needed: workspaces are built on disk and mtimes backdated so recency
gates run without sleeping.

### Grouped by invariant protected

| Group | Tests (line) |
| --- | --- |
| Authorization cannot promote Uncertain | `idle_external_and_shared_are_authorized_and_uncertain_is_not`; `private_bounded_inside_workspace_is_authorized` `:9092`; `external_unproven_outside_root_never_authorized_by_allowed_root` `:9146`; `symlink_allowed_root_rejected_and_shared_forbidden` `:9209`; `external_outside_root_allowed_via_configured_root` `:10395`; `missing_and_file_allowed_roots_authorize_nothing_but_are_not_fatal` `:9507`; `authorization_infrastructure_failure_scope_blocks_instead_of_per_unit_skip` `:13623`; `external_unproven_skip_code_names_ownership_not_authorization` `:7514`; `ownership_degraded_code_matches_scan_time_vocabulary` `:13726`; `covering_inspect_failure_maps_permission_denied_to_uncertain` `:13710` |
| Ownership gating / unit gate | `gate_blocks_mixed_class_units_in_every_combination` `:10277`; `private_target_with_external_unproven_build_skips_entire_unit` `:12128`; `private_target_with_shared_build_skips_entire_unit` `:12164`; `external_unproven_target_with_private_build_skips_entire_unit` `:12195`; `uncertain_build_identity_skips_entire_unit` `:12223`; `symlink_build_identity_skips_entire_unit` `:12264`; `gate_blocks_unmeasured_and_unmapped_unit_members` `:12404`; `distinct_private_target_and_build_is_one_cleanable_unit` `:12036`; `equal_and_nested_target_build_are_one_unit_and_one_invocation` `:12434` |
| Proof universe completeness | `universe_workspace_that_cannot_reresolve_fails_closed` `:12645`; `cross_workspace_symlink_into_candidate_output_fails_closed` `:12548`; `cross_workspace_unresolvable_root_into_candidate_output_fails_closed` `:12580`; `cross_workspace_symlinked_ancestor_into_candidate_output_fails_closed` `:12618`; `combined_roots_classify_cross_root_output_as_shared_in_every_mode` `:13331`; `scope_note_in_second_root_does_not_block_first_root` `:13382`; `refused_empty_manifest_is_reported_without_blocking_scope` `:9686`; `proof_fails_closed_when_a_member_source_no_longer_resolves` `:9466` |
| Pre-spawn / proof refresh | `revalidation_detects_changed_target_and_skips` `:9581`; `direct_metadata_refresh_detects_workspace_root_and_member_changes` `:10823`; `initial_shared_overlap_is_decided_conservatively_without_proof` `:12691`; `candidate_target_or_build_change_still_skips` `:12730`; `missing_marker_skips_instead_of_failing` `:10458`; `race_marker_disappears_and_changes_skip` `:11328`; `race_covering_root_disappears_skips` `:11097`; `race_covering_becomes_symlink_skips_and_changes_classification` `:11359`; `fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean` `:11152`; `fresh_source_and_output_age_policy_rejects_before_any_cargo_clean` `:11202`; `race_output_becomes_recent_skips` `:11112`; `race_source_becomes_recent_skips` `:11134`; `race_target_replacement_skips_before_clean` `:10796`; `new_manifest_after_proof_blocks_remaining_scope` `:13831`; `prove_covering_roots_refuses_symlink_swap_with_change_code` `:9442`; `missing_output_identity_pair_compares_equal_not_unproven` `:6045` |
| Coverage exclusion (M018) | `a_unit_under_an_unproven_root_is_reported_as_incomplete_coverage` `:7050`; `a_shared_output_with_an_unproven_root_stays_shared_and_is_not_cleaned` `:5556`; `the_coverage_exclusion_removes_candidates_and_names_the_cause` `:7166` |
| Selection policy | `profile_selector_capability_is_bounded_to_qualified_runtime_versions` `:6432`; `package_specs_require_one_authoritative_workspace_identity` `:6449`; `package_selector_with_valid_workspace_index_evaluates_spec` `:13755`; `excluded_workspace_still_makes_nonexcluded_shared_output_non_cleanable` `:11255`; `simulation_parity_changed_build_dir_and_unsupported_capability_both_skip` `:10930`; `policy_dispositions_have_stable_json_names` `:6381`; `ancestry_selection_matches_in_both_directions` `:5972`; `roots_selection_matches_exactly` `:6012`; `outside_selection_is_reported_rather_than_silently_dropped` `:6025` |
| Mode semantics / parity | `preview_is_default_and_simulate_invokes_no_clean` `:7367`; `simulation_candidate_set_matches_execute_preflight` `:8942`; `simulation_parity_missing_and_invalid_markers_both_skip` `:10517`; `simulation_parity_valid_private_reaches_cleanable_with_zero_clean_calls` `:10562`; `simulation_parity_recent_source_and_output_both_skip` `:10611`; `combined_private_roots_keep_preview_simulate_execute_parity` `:13291`; `combined_roots_share_one_ownership_proof_and_simulation_never_cleans` `:13257`; `cli_modes_map_to_preview_simulate_execute` `:6350` |
| Concurrency / cost | `proof_refresh_parallelism_is_bounded_and_results_stay_deterministic` `:13448`; `sequential_and_parallel_refreshes_produce_the_same_workspace_graph_and_disposition` `:13543`; `final_proof_cost_is_linear_in_the_number_of_workspaces` `:13130` |
| Accounting / reporting | `execution_reports_observed_decrease_deduped` `:9330`; `final_report_lists_all_groups_and_deduped_total` `:9998`; `union_accounting_counts_each_output_root_once` `:12750`; `post_clean_disappearing_sibling_is_measured_normally` `:12788`; `post_clean_measurement_uncertainty_fabricates_no_decrease` `:12809`; `stats_account_for_final_ownership_universe_proof_work` `:13219`; `cleanup_progress_is_determinate_through_observer_path` `:11395`; `scan_analysis_total_is_determinate_through_real_path` `:11430`; `blocked_scope_render_lists_unresolved_participants_with_workspace_hint` `:7493`; `blocked_scope_render_bounds_unresolved_participant_listing` `:7558`; `one_invocation_one_result_progress_total_and_no_sibling_row` `:12087` |
| Real Cargo integration | `real_temp_project_preview_and_execute_with_redirected_target` `:10050`; `real_cargo_package_selector_preserves_sibling_workspace_artifacts` `:10243`; `multi_member_private_workspace_can_be_cleaned` `:10368` |
| Selector composition (host-independent) | `a_selector_reaches_the_cargo_command_line` `:13971`; `profile_selector_capability_is_bounded_to_qualified_runtime_versions` `:6432` |
| Root validation / frozen env | `clean_requires_absolute_root` `:9353`; `frozen_env_sets_target_and_build_dir` `:9289`; `frozen_env_pins_the_build_directory_so_an_inherited_redirect_cannot_apply` `:13195`; `collapse_roots_fails_closed_when_a_root_no_longer_resolves` `:9396`; `violated_admission_premise_blocks_with_zero_cargo_spawns` `:9603`; `cleanup_root_symlink_with_trailing_slash_is_refused` `:9371` (`#[cfg(unix)]`) |
| Misc | `cleanup_reason_codes_have_stable_contract_names` `:6401`; `source_tree_as_output_root_is_never_cleaned` `:13074`; `another_workspaces_source_tree_inside_the_cleaned_region_is_never_cleaned` `:12834`; `proof_failures_distinguish_a_change_from_an_unproven_ownership` `:13166`; `cross_workspace_overlap_race_into_target_skips_candidate` `:12476`; `cross_workspace_overlap_race_into_distinct_build_skips_candidate` `:12516` |
| Scoped proof default (M017 / ADR 007) | `scope_note_does_not_block_in_boundary_execute` `:7889`; `simulate_and_preview_predict_without_spawning_or_blocking` `:8121`; `out_of_anchor_poison_does_not_block_anchor` `:7987`; `refused_passenger_rides_along_without_blocking` `:8158`; `redirected_outputs_skip_both_sides_without_blocking` `:8215`; `nested_outputs_skip_at_unit_gate_with_zero_spawns` `:8427`; `metadata_failure_with_a_disjoint_claim_cleans_the_sibling` `:8472`; `symlinked_output_produces_no_unit_while_sibling_cleans` `:8535`; `mid_run_growth_blocks_remaining_scope_with_reported_note` `:8589`; `proof_refuses_where_stale_universe_would_proceed` `:8637`; `passenger_host_never_cleans_alone_after_redirect` `:8673`; `environment_change_blocks_remaining_units` `:8739` + `environment_change_probe` `:8770`; `listing_offers_rows_with_no_block` `:8864`; `listing_refuses_blocked_boundary` `:6483-6493`; `empty_proof_universe_blocks_listing` `:7288`; `unresolved_scope_note_is_reported_without_blocking_any_mode` `:7411`; `the_candidate_listing_is_the_engines_own_unit_set` `:6670`; `the_listing_never_spawns_a_clean` `:7254`; `a_candidate_row_states_when_it_cannot_be_cleaned` `:7324`; `blocked_listing_detail_names_participants_and_hints_workspace_membership` `:5902`; `mid_run_manifest_growth_blocks_remaining_scope` `:7688`; `universe_stability_predicate_detects_growth_that_naive_stub_misses` `:7659`; `build_dir_move_detected_by_full_env_check_but_missed_by_target_only_naive` `:7609` |

### What each fake runner exists to catch

The highest-value mapping in the module: each runner is a purpose-built
counterexample generator.

| Fake | Mechanism | Unique failure mode it catches |
| --- | --- | --- |
| `FakeCleanupRunner` `:5990` | Synthetic `locate-project`/`metadata` JSON; deletes `artifact.bin` on non-dry-run cleans; `unresolved_manifest` fails one manifest. | The baseline: that a real clean changes the filesystem and the reported decrease matches. The only fake making post-clean measurement non-trivial. `unresolved_manifest` drives the scope-block path. |
| `ChangingTargetRunner` `:9360-9364` | First `metadata` returns the base target; **every later** one a different `target_directory`. | A target redirected by Cargo's *own resolution* between scan and proof — the TOCTOU failure at the module's heart, caught by a proof that trusted the scan's cached `OutputSet`. |
| `RaceRunner` `:10510` | Arbitrary mutation closure on the **second and later** `metadata` calls — precisely the scan→proof window. Optional `second_target`/`second_build`. | Filesystem changes landing *between* two different Cargo invocations. The general race injector: covering-root deletion (`cleanup.rs:11097`), mtime bump to now (`cleanup.rs:11112`, `cleanup.rs:11134`), marker removal or content change (`cleanup.rs:11328`), covering root replaced by a symlink (`cleanup.rs:11359`), target replacement (`cleanup.rs:10796`). |
| `PerPathFailRunner` `:9507` | `locate-project` fails for any manifest path containing `"bad"`; everything else resolves cleanly. | **Partial resolution** — the dangerous shape is one unresolvable manifest plus one perfectly cleanable workspace, and the temptation to clean the cleanable one. Asserts `unresolved_ownership == 1`, `results.is_empty()`, and a `scope_blocked` render. The direct test of §9's incomplete-universe answer. |
| `BuildChangingRunner` `:10738` | `build_directory` starts equal to `target_directory`, becomes distinct on later `metadata` calls. Explicitly does *not* consume a metadata call for `clean`. | A build-dir capability flip (`Equal` → `Distinct`) mid-transaction, where the *shape* of the affected output changes rather than its location. Also guards a subtle fake bug: a fake counting a `clean` as a `metadata` call would corrupt the call-index arithmetic. |
| `StagedCargo` `:11244` | Multi-workspace Cargo; `stage(index, from_call, target, build)` changes output from the Nth `metadata` onward; `fail_metadata_from`; `on_clean` hook mutates the filesystem *during* the clean; `removes_on_clean`; `dry_run_calls()` separates preview from real clean. | The general N-workspace instrument. Cross-workspace contamination (one workspace's change affecting another's proof), per-workspace metadata failure at a chosen call index, and mutation *between* proof and spawn. The `on_clean` hook is what makes the post-spawn window testable at all. |
| `ParallelProbeRunner` `:11536-11539` | Wraps `StagedCargo` with an active/peak counter and a 4 ms sleep on `metadata`. | **Unbounded parallelism** — if the pool were unbounded or mis-chunked, `peak` would exceed `PROOF_REFRESH_CONCURRENCY_CAP`. Also asserts the peak equals what is reported in `counters`, i.e. that the *meter* is honest, not just bounded. The sleep is what makes `peak >= 2` non-flaky. |
| `MetadataMutationRunner` `:11575` | Wraps `StagedCargo`; from the **second** `metadata` call onward mutates the returned JSON: change `workspace_root`, append a member to `packages`+`workspace_members` (also writing a real manifest file), or emit non-JSON. | The three ways a workspace's *identity* changes without its paths changing: root moved, membership grew, Cargo's own output unparseable. A proof comparing only paths, or trusting cached JSON, misses all three. |

Two patterns deserve naming. The **"from the Nth metadata call"** idiom
(`stage`, `fail_metadata_from`, the `MetadataMutation` threshold) is the module's
core race-injection mechanism: it pins the mutation to the exact scan→proof
boundary rather than to wall-clock time, which is what makes these tests
deterministic. And `BuildChangingRunner` documents a fake-implementation hazard
in a comment — good practice, and rare.

### Platform guards

`scripts/check-fixture-portability.py` scans `SCANNED_GLOBS`
(`scripts/check-fixture-portability.py:70-75`), which covers `src/**/*.rs`, so
**it does cover `src/cleanup.rs`**. Its four rules — no literal `:`/`;` PATH
separator assembly (`:264`), no unjustified POSIX-shebang executable written
into a fixture (`:290`), no raw byte file name that needs Linux (`:391`), no
platform-specific `dua_core::Entry` literal (`:52-56`) — are not triggered by
anything here: no PATH is built, no shebang is used, no byte-literal file name
is created, and all fixtures are constructed through `std::fs` in Rust.

Within `cleanup.rs` the platform guards are narrow and correct: `#[cfg(unix)]`
appears eight times — `:6393-6399`, `:6577`, `:6804`, `:6871`, `:8442`, `:9215`,
`:9488`, `:9562` — all on symlink-manipulating tests, which is right since
creating a symlink and asserting `symlink_metadata(...).file_type().is_symlink()`
are the platform-sensitive operations. The three real-Cargo tests (`:7748`,
`:7398`, `:8497`) carry **no platform guard** and depend on the host Cargo
supporting the flags cleanup passes.

### Honest gaps

1. **The positive `allowed_output_roots` path is unverified end to end.** The
   only test supplying a non-empty `allowed_output_roots` for a group that passes
   the ownership filter is `external_outside_root_allowed_via_configured_root`
   (`:8244-8245`) — and it asserts the group is **skipped**. No test shows a
   `PrivateBounded` group with covering roots outside every clean root becoming
   `Cleaned` once an allowed root is configured. Given `config.toml:37-38` calls
   the field "operationally redundant" this is consistent, but it leaves the
   positive branch of `:1007-1012` unverified while `:1075-1082` advertises the
   capability to users.
2. **`execute_pre_spawn_decision` is untested and unused** — no caller at all
   (§7). No test validates the function its name refers to. Small in production
   terms (production uses the stricter `final_cleanup_proof_roots`), but the
   naming misleads a reviewer about coverage.
3. **The reason-code contract test covers 16 of 20 variants**, and the
   disposition test 5 of 6 (§2). For a vocabulary documented as the
   machine-facing contract, that is thin. `SkippedOutsideSelection` — the code
   that makes a selection non-silent — is one of the four uncovered.
4. **`ownership_skip_detail`'s `PrivateBounded` arm is unreachable** (§5) and
   untested — consistent with unreachability, but a future caller would get a
   misleading message with no test to catch it.
5. **The out-of-scope count has no machine surface.** `out_of_scope_unresolved`
   is rendered in the human report (`:661-666`) but has no field in `CleanupV1`
   (§9). A JSON consumer cannot distinguish "the boundary is clean" from "the
   system is clean".

**The installer-fixture question.** [The overview](overview.md) §11 records the project's
recurring lesson — "a green test proves only that its own premises hold" — and
`check-fixture-portability.py`'s docstring
(`scripts/check-fixture-portability.py:39-47`) names the same failure: whether
"a substituted tool is actually the one the subject resolves" and whether
"a case's pass condition proves the intended branch" are both *not* checked
statically. Does that risk exist here? **Partly, in a narrower form.**

- The *class* of risk is present in the real-Cargo tests. A test like `:7748`
  uses `SystemCleanupRunner` against host cargo; if that invocation failed for an
  unrelated reason (lockfile semantics, a network-less index, an unsupported
  flag), the setup assertions could pass while the intended branch went
  unexercised. `check-fixture-portability.py` cannot catch this — its own
  docstring concedes it "deliberately does **not** check… whether a substituted
  tool is actually the one the subject resolves" and "whether a case's pass
  condition proves the intended branch"
  (`scripts/check-fixture-portability.py:39-47`).
- The *specific* installer failure cannot recur here: no installer, no PATH
  substitution, no shell fixture. The portability rules apply to
  `src/cleanup.rs` and currently find nothing.
- What is **not** defended: no test asserts a *premise* about the host cargo
  before relying on it. The closest is
  `profile_selector_capability_is_bounded_to_qualified_runtime_versions`
  (`:4677-4680`), which tests the version parser in isolation rather than the host
  version. Treat the three real-Cargo tests as environment-dependent and confirm
  they are not silently short-circuiting on the CI lanes.

---

## 11. Review checklist

1. **Any change reaching `:2049-2060` must have a live `proof` from `:2972`.**
   Nothing may read `unit.*` for a mutation decision afterwards; the spawn-arm
   `CleanResult` literals should cite `proof.*` exclusively.
2. **`covering_is_authorized_roots` (`cleanup.rs:1474-1482`) delegates to `admits`.**
   The class check must stay first: `admits` rejects a non-cleanable class
   (`cleanup.rs:1540`), admits a non-`PrivateBounded` class (`cleanup.rs:1543`),
   and only then resolves and checks the roots (`cleanup.rs:1546`, `cleanup.rs:1548-1565`).
3. **`unit_block_reason_roots_with` keeps that order**: the class check
   (`cleanup.rs:1743`) precedes `authorization.admits` (`cleanup.rs:1753`). One
   `cargo clean` touches every group — the C003 unit invariant.
4. **Error strings feed the machine contract only at the refresh boundary.**
   `proof_skip_code` (`:3734`) classifies pass-through Cargo/discovery strings
   by substring; proof gates themselves carry explicit codes
   (`ProofFailure::new`), so rewording a `format!` in
   `final_cleanup_proof_roots` cannot reclassify a `CleanupReasonCode`. When
   touching the refresh boundary or the "changed identity"/"vanished" cases,
   check `:2678-2680`.
5. **A new `CleanupReasonCode` or `PolicyDisposition` variant must be added to
   its contract test** (`:4874`, `:4027`) *and* to `output.rs:189` / `:267-278`.
   Four reason codes and one disposition are currently missing from their tests.
6. **The universe is shared, so a `ProofUniverse` failure is a run-wide scope
   block, not a unit failure.** Touching `hoisted.get()` (`:2041`) or the
   `get_or_insert_with` at `:2948` flips §9's answer from a whole-run
   block to per-unit skips.
7. **`refresh_candidate` is the difference between production and the public
   wrappers.** `:2058` passes `true`; `:1897` and `:1897` pass `false` (via
   `final_cleanup_proof`; `execute_pre_spawn_decision` delegates through it). A
   refactor unifying the call sites must not drop the per-candidate
   re-resolution.
8. **`cargo --version` is a real spawn at `:4219`, outside the proof**, gated on
   `selector.is_some()` (`:1698-1702`). Any new runtime probe should follow the
   same gating so a zero-selector run keeps its spawn count at
   locate+metadata only.
9. **`min_reclaimable_bytes` is checked twice on different numbers** — scan bytes
   at `:1964`, fresh proof bytes at `:1751`. Removing the second check would let a
   unit that *shrank* between scan and spawn pass a size policy.
   `fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean` (`:10889`)
   covers exactly this.
10. **`frozen_env` (`:5360`) is the only thing between an inherited
    `CARGO_BUILD_BUILD_DIR` and a silent redirect.** Both refusal branches
    (`:4088-4095`, `:3789`) are load-bearing; covered by
    `frozen_env_sets_target_and_build_dir` (`:9109`) and the M5/M9 test
    (`:9953`). Likewise `--offline --locked` (`:3800-3804`) are unconditional
    and must not become conditional; a networked cleanup path is a behaviour
    change, not a fix.
11. **Post-clean measurement failure must not fabricate bytes.** The `Err` branch
    at `:2341-2394` sets `after_bytes: None`, increments `diagnostics`, and keeps
    `outcome: Cleaned` with `MeasurementFailed`. Guarded by
    `post_clean_measurement_uncertainty_fabricates_no_decrease` (`:12546`).
12. **Adding a filesystem deletion to this module would be a contract-level
    regression.** There is none in production (`:5759`) and ADR 001
    `:135-167` forbids it. Any `fs::remove_*` in cleanup.rs production code
    should fail review outright.
13. **The parallelism cap (`:3185-3188`) and the meter's honesty.** If
    `ProofRefreshMeter` stops counting, `proof_metadata_peak_concurrency` becomes
    a fiction while the refresh still works.
    `proof_refresh_parallelism_is_bounded_and_results_stay_deterministic` (`:13188`)
    asserts meter-equals-reported.
14. **Determinism under parallel refresh is load-bearing for report ordering.**
    The refresh sorts by root; `render()` re-sorts by size then path.
    `sequential_and_parallel_refreshes_produce_the_same_workspace_graph_and_disposition`
    (`:11339`) keeps both honest.
15. **`config.toml:37-38`'s "operationally redundant" claim should be revisited.**
    It holds because `PrivateBounded` requires covering roots below the
    *workspace* root (`workspace.rs:1572-1580`), but the positive
    `allowed_output_roots` branch (`cleanup.rs:1557-1563`) and its advertised remediation
    (`:1036-1043`) have no end-to-end test. Add one or soften the comment.
16. **The public wrappers with no production caller are a growing dead-code
    surface** — `clean` `:1809`, `is_authorized` `:1440`,
    `covering_is_authorized` `:1457`, `unit_block_reason` `:1699`, plus
    `final_cleanup_proof` `:4627` and `execute_pre_spawn_decision` `:5340`. Each
    is a place where a future edit can diverge from the live path with no compile
    error. Mark them clearly as test/consumer surface or delete them.
17. **The ADR 007 boundary rule has three homes that must not drift:**
    `split_unresolved_for_boundary` (`:3857`), `unbounded_blocking_count`
    (`:3918`), and `boundary_discovery_diagnostic_count` (`:3930`). A finite
    claim is `classify_output_claims` (`:405-441`); a Full-cleanup root block is
    `attribute_learned_root_blocks` (`:477`). The engine and the interactive
    listing both consume those predicates. A new block site must ask the
    same ones. `PerLearnedRoot` must not be collapsed back into `All`: that
    is the C047 defect. A finite claim must not be treated as unbounded:
    that is the M022 defect. An unreadable config must not become a finite
    claim.
18. **The mode surface changed under the reader's feet.** `CleanMode` has no
    `Preview` variant, `--dry-run` now means `Simulate` (not "discarded"), and
    bare `cargo cleanme` is `Execute`. Any prose, test name, or downstream
    script that says "the default is a preview" or "the default does not
    clean" is wrong and must be corrected, not preserved.
19. **The coverage exclusion removes candidates and nothing else (M018).**
    `CleanupSelection::ExcludeRoots` (`:87-92`) is a *narrowing* filter: it
    composes with any declared selection (`:111-116`), it is applied after
    ownership classification (`:1815-1825`), and it can only remove. A refactor
    that applies it earlier — to the roots, or to discovery — is the ADR 006
    defect: an out-of-scope workspace that shares an output root would become
    invisible, and its bytes would be promoted from `Shared` to `PrivateBounded`.
    The reason code it produces (`SkippedIncompleteCoverage`, `:687`) is
    distinct from `SkippedOwnershipUnproven` on purpose — one says "you did
    not ask for this", the other "this could not be proven" — so a consumer can
    tell which question it is looking at.

---

## Related

- [Architecture overview](overview.md) — cross-cutting invariants
- [Domain & errors](01-domain-and-errors.md) — `OutputOwnershipClass`, `OutputSet`, `ScanCounters`
- [Workspace](07-workspace.md) — grouping, `CleanupUnit`, `RawGroup`, ownership classification
- [Traverse](08-traverse.md) — activity and sizing measurement
- [Config and editor](03-config-and-editor.md) — `allowed_output_roots` schema
- [Testing & verification](14-testing-and-verification.md) — the false-green discipline this module is subject to
