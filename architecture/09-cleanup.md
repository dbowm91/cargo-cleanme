# Cleanup — authorization, ownership proof, and the three modes

> Component deep dive · part of the [architecture overview](overview.md)

Module under review: `src/cleanup.rs`, 14404 lines (5572 production, 8827 lines
of test code, 159 `#[test]` functions). It is the largest module in the crate
and the densest concentration of safety logic. Every other module decides *what
to look at*; this one decides *what may be destroyed*, proves the decision
still holds, and only then acts.

---

## 1. Responsibility

`cleanup.rs` owns the entire destructive path: mode selection semantics
(`CleanMode` `:29`, mapped by `cli::clean_mode` at `cli.rs:421`), the
authorization gate (`covering_is_authorized_roots` `:1447`), the unit-wide
destructive gate (`unit_block_reason_roots` `:1689`), the final ownership proof
(`final_cleanup_proof_roots` `:4878`), the frozen Cargo invocation
(`frozen_env` `:5170`, `clean_args` `:4004`), the spawn itself (`:3808-3831`),
post-clean accounting (`measure_union` `:5523`), and the human report
(`CleanReport::render` `:990`).

It explicitly does **not** own:

- **Activity measurement.** `traverse::workspace_member_activity`
  `traverse.rs:453`, `traverse::measure_single_target` `traverse.rs:394-397`. This
  module consumes timestamps; it never turns them into eligibility. See
  [Traverse](08-traverse.md).
- **Grouping and classification.** Every physical-group decision is delegated to
  `workspace.rs`: `resolve_workspaces_with_coverage` `workspace.rs:963`,
  `build_groups` `workspace.rs:2026`, `analyze_groups_detailed`
  `workspace.rs:2529`, `build_cleanup_units` `workspace.rs:2721`,
  `refresh_workspace_from_root_manifest` `workspace.rs:44`,
  `map_workspace_groups` `workspace.rs:2612`, `outermost` `workspace.rs:1745`,
  `workspace_member_roots` `workspace.rs:2085`.
- **Manifest discovery** — `discovery::discover_manifests`, called at `:1986`,
  `:1877`, and `:2939`.
- **JSON rendering** — `output::cleanup` `output.rs:174` maps `CleanReport` to
  `CleanupV1` `output.rs:49`.
- **Progress presentation** — emits `ProgressObserver` events
  (`progress.rs:39`).

Actual crate imports (`cleanup.rs:7-13`): `discovery`, `domain::*`,
`error::AppError`, `progress::{ProgressObserver, ScanPhase}`, `traverse`,
`workspace::{self, CargoRunner}`. Additional fully-qualified uses:
`crate::report::format_bytes` (`:1085`, `:1206-1212`, `:1331-1333`, `:1338-1340`, `:1338-1340`, `:1345-1349`),
`crate::domain::{EffectiveScanPolicy, ScanScope, DiscoveryFilters, elapsed_nanos}`
(`:1580-1583`, `:1619`, `:2125-2128`, `:2869-2872`, `:3414`, `:3429`),
`crate::progress::NoopObserver` (`:1797`, `:2812`, `:4148`, `:4259`, `:4297-4303`).
Line `:924` re-exports
`workspace::{ProcessOutput, SystemCargoRunner}` so tests can inject I/O through
this module's own seam.

**The "one-way edge" is test-only.** `workspace.rs:4949` and `workspace.rs:5217`
call `crate::cleanup::covering_is_authorized`, but both lines sit inside
`workspace.rs`'s own `#[cfg(test)] mod tests`, which begins at
`workspace.rs:2196`. There is no production edge from `workspace.rs` into
`cleanup.rs`.

**Test-only back edges.** `cleanup.rs`'s `#[cfg(test)]` module begins at
`cleanup.rs:5577`; only that module reaches `crate::cli::clean_mode`
(`cleanup.rs:6076`, `cleanup.rs:6081`, `cleanup.rs:6085`, `cleanup.rs:6089`),
`crate::output::cleanup` (`cleanup.rs:7574`, `cleanup.rs:7737`),
`crate::domain::OutputRootKind` (`cleanup.rs:5761`) and
`crate::progress::TestObserver` (`cleanup.rs:10932`). `domain`, `policy` and `progress`
are **production** dependencies and should be read as import edges, not
test-only ones: `crate::policy::AutomaticOmission` (`cleanup.rs:1892`),
`crate::policy::recheck_admission_premise` (`cleanup.rs:2773`, `cleanup.rs:3092`)
and `crate::progress::NoopObserver` (`cleanup.rs:1797`) are production uses.

---

## 2. Public surface

### Modes, outcomes, reporting

| Item | Signature (line) | Contract |
| --- | --- | --- |
| `CleanMode` | `enum { Execute, Simulate, CargoPreview }` `:29` | Which semantics to run. **No `Preview` variant and no `#[default]`** — the doc comment at `cleanup.rs:23-27` says "every cleanup entry point states its mode explicitly". |
| `CleanMode::as_str` | `-> &'static str` `:43-49` | `"preview"`/`"simulate"`/`"execute"`; JSON `mode` field. Note `CargoPreview.as_str()` is `"preview"`: the machine label is stable, the variant name is not. |
| `CleanOutcome` | `enum { Previewed, Simulated, Cleaned, Skipped, Failed }` `:592` | Per-unit terminal state. |
| `CleanOutcome::as_str` | `-> &'static str` `:603-611` | `"previewed"`/`"simulated"`/`"cleaned"`/`"skipped"`/`"failed"`. Comment `:257-685`: the JSON contract must not depend on `Debug`. |
| `CleanResult` | `struct` `:615-630` | One row per workspace CleanupUnit: `display_path`, `workspace_roots`, `output_roots` (the dedup covering union one invocation can affect), `ownership`, `outcome`, `policy_disposition`, `reason_code`, `before_bytes`, `after_bytes`, `observed_decrease`, `detail`. |
| `CleanReport` | `struct` `:868-905` | Run-level result; field table in §8. |
| `CleanReport::render` | `-> String` `:990` | Human projection. On `scope_blocked` emits the block message, then — only for `OwnershipUnproven` with retained participants — a bounded listing (at most 5 `unresolved [stage] manifest: reason` rows plus an overflow line, `append_unresolved_listing` `cleanup.rs:947`) with a `[workspace]`-detach hint for the believes-in-workspace class. |
| `CleanupReasonCode` | 21-variant `enum` `:633` | The machine-facing reason vocabulary, tabled below. |
| `CleanupReasonCode::as_str` | `-> &'static str` `:739` | Stable snake_case, consumed at `output.rs:189`. |
| `ProofFailure` | `struct { code, detail }` `:684` | A failed final proof. |
| `ProofFailure::new` | constructor `:699` | Proof gates assign an explicit code at the failure site; new gates must use this. |
| `From<String>` / `From<&str>` | `:356` / `:370` | Legacy fallback retained for external callers only. It derives `code` via `proof_skip_code`. Proof gates must not rely on it. |
| `PolicyDisposition` | 6-variant `enum` `:770` | `#[serde(rename_all="snake_case")]`; mapped at `output.rs:271-282`. |
| `ScopeBlockReason` | 2-variant `enum` `:788-800` | `IncompleteDiscovery` or `OwnershipUnproven`; the only whole-scope reason taxonomy in the crate (`:791-799`). `as_str` `:804`. |
| `ScopeBlock` | `struct { reason, message }` `:814` | A typed whole-scope block plus the prose a human reads; `new` `:820`. |

Every `CleanupReasonCode` variant and wire name (`:633-681`):

| Variant | `as_str()` | Meaning |
| --- | --- | --- |
| `Previewed` | `previewed` | `cargo clean --dry-run` succeeded. |
| `Simulated` | `simulated` | Full proof passed; no `cargo clean` invoked. |
| `Cleaned` | `cleaned` | Real `cargo clean` succeeded; post-clean union measured. |
| `BelowMinimumSize` | `below_minimum_size` | Rejected by `min_reclaimable_bytes`. |
| `TooRecentForPolicy` | `too_recent_for_policy` | Rejected by `min_inactive_seconds`, or the required timestamp was unavailable (`:2956-2984`). |
| `NotIncluded` | `not_included` | Workspace root failed the `include` globs (`cleanup.rs:2597`). |
| `Excluded` | `excluded` | Workspace root matched `exclude` globs (`cleanup.rs:2608`). |
| `SkippedActive` | `skipped_active` | Source or output became/recent active. |
| `SkippedShared` | `skipped_shared` | A group in the unit is `Shared`. |
| `SkippedUncertain` | `skipped_uncertain` | `Uncertain` group, or an output root with unprovable physical identity (`:1761`). |
| `SkippedUnauthorized` | `skipped_unauthorized` | Private unit outside the authorized boundary, or the gate fell through with no specific cause (`cleanup.rs:3587`). An `ExternalUnproven` group reports `SkippedOwnershipUnproven`, not this. |
| `SkippedMarkerInvalid` | `skipped_marker_invalid` | Missing/malformed/unsigned `CACHEDIR.TAG`. |
| `SkippedChangedBeforeCleanup` | `skipped_changed_before_cleanup` | The workspace demonstrably changed between scan and delete. |
| `SkippedOwnershipUnproven` | `skipped_ownership_unproven` | Ownership could not be re-proven *at all* — Cargo refused, discovery incomplete, manifest did not re-resolve. Doc comment `cleanup.rs:647-649` insists this is distinct from a real change. |
| `SkippedSafety` | `skipped_safety` | Fail-fast skip that is not active/uncertain, and the `proof_skip_code` catch-all (`:3590`). |
| `SkippedOutsideSelection` | `skipped_outside_selection` | The unit was discovered, resolved, sized and proven, but the operator's selection removed it (M014 anchor, or an interactive selection). Emitted at `cleanup.rs:2294`. Deliberately not an ownership or safety code. |
| `CargoFailed` | `cargo_failed` | Spawn error (`:760`) or non-zero exit (`:6106`). |
| `MeasurementFailed` | `measurement_failed` | Cargo succeeded, post-clean union unmeasurable; outcome stays `Cleaned`, no bytes fabricated (`:3280-3297`). |
| `SelectorUnsupported` | `selector_unsupported` | Runtime Cargo lacks the selector (`:762`, `:762`), or selector-scoped bytes make a min-size policy unevaluable (`cleanup.rs:2671`). |
| `SelectorInvalid` | `selector_invalid` | `--package` spec unknown or ambiguous here (`:763`). |

**Verified gap:** `cleanup_reason_codes_have_stable_contract_names`
(`:6084-6112`) asserts 16 of 20 wire names — omitting `SkippedOwnershipUnproven`,
`SkippedOutsideSelection`, `SelectorUnsupported`, `SelectorInvalid`. None of
the four is covered anywhere else in the module's own tests.
`policy_dispositions_have_stable_json_names` (`:6064-6081`) covers 5 of 6
variants, omitting `SelectorEstimateUnavailable` (emitted as
`"selector_estimate_unavailable"` at `output.rs:279`).

### Policy, selection, runner seams, proof, authorization, entry points

| Item | Signature (line) | Contract |
| --- | --- | --- |
| `CleanupPolicy` | `struct { min_reclaimable_bytes: u64, min_inactive_seconds: Option<u64>, include: Vec<String>, exclude: Vec<String> }` `:928-933` | `Default` ⇒ no filtering. §8. |
| `CleanupSelector` | `enum { Profile(String), Package(String) }` `:908` | Narrows a unit's clean. |
| `CleanupSelector::kind` / `::value` | `-> &'static str` `:914` / `-> &str` `cleanup.rs:920` | `"profile"`/`"package"`; the user spec. |
| `CleanupSelection` | `enum { All, WorkingDirectory, Ancestry(PathBuf), Roots(Vec<PathBuf>) }` `:58-93` | Which resolved units are candidates. `admits` `:99`, `resolved` `:131`, `describe` `:182`. §8. |
| `CleanupRunner` | `pub trait CleanupRunner: Sync` `:1361` | The spawn seam: `run` `:1362`, `run_with_env` `:1363-1368`. |
| `SystemCleanupRunner` | `pub struct SystemCleanupRunner;` `:1371` | Real impl; also `impl CargoRunner` `:1373` so one value serves resolution too. |
| `WorkspaceCleanupAdapter` | private `:3896` | Adapts `&dyn CleanupRunner` to `&dyn CargoRunner`. |
| `ProofRefreshMeter` | private `:4101-4105` | Measures concurrent `cargo metadata` activity. |
| `ExecutionProof` | `struct` `:3919` | Frozen pre-spawn state of one unit; 12 fields, §6. |
| `ProofUniverse` | private `:4184` | One hoisted re-resolution of the complete universe. |
| `final_cleanup_proof` | `pub fn (unit, universe, clean_root, allowed_output_roots, runner, recency_seconds, counters) -> Result<ExecutionProof, ProofFailure>` `:4462` | Single-root wrapper, `refresh_candidate=false`. **No production caller** — §7. |
| `execute_pre_spawn_decision` | `pub fn (unit, universe, clean_root, allowed_output_roots, runner, recency_seconds) -> Result<ExecutionProof, ProofFailure>` `:5150` | Same gate set with throwaway counters. **No caller at all** — §7. |
| `is_authorized` | `pub fn (group: &workspace::RawGroup, clean_root: &Path, allowed_roots: &[PathBuf]) -> Result<bool, String>` `:1416` | Wrapper. **Test-only callers** (`:8517`, `:8520`, `:8525`). |
| `covering_is_authorized` | `pub fn (ownership, covering: &[PathBuf], clean_root: &Path, allowed_roots: &[PathBuf]) -> Result<bool, String>` `:1433` | Single-root wrapper. **Test-only** (`workspace.rs:5595-5599`, `workspace.rs:5656`). |
| `covering_is_authorized_roots` | `pub fn (ownership, covering, clean_roots: &[PathBuf], allowed_roots) -> Result<bool, String>` `:1447` | The real gate. Production callers `:1422` and `:1439`. |
| `ownership_skip_detail` | `pub fn (ownership: OutputOwnershipClass) -> String` `:1628` | The "why wasn't this cleaned" sentence. |
| `unit_block_reason` | `pub fn (unit: &workspace::CleanupUnit, clean_root: &Path, allowed_output_roots: &[PathBuf]) -> Result<(), String>` `:1675` | Single-root wrapper. **Test-only** (`:11782`, `:11788`, `:11805`). |
| `list_cleanup_candidates` | `pub fn (roots, recency_seconds, mode, runner, observer, selection) -> Result<CandidateListing, AppError>` `:3414` | The interactive listing. Runs the *same* `discover_and_resolve_universe` pipeline, spawns `cargo metadata` and never `cargo clean`. |
| `CleanupCandidate` | `struct` `:3316` | One offered row; `provably_private` `:3334-3336`. |

Production uses the private multi-root variants `unit_block_reason_roots`
(`:1689`, `:1675`) and `covering_is_authorized_roots` (`:1447`, `cleanup.rs:1433`). The
public single-root wrappers are test/consumer surface and carry no production
weight.

**Entry-point delegation chain.**

```text
clean_with_roots_policy_selector   :1003   ← run_engine_guarded (main.rs:855) calls the guarded form
  └─ clean_with_roots_policy_selector_guarded :1174   (premise = None, selection = All for the unguarded path)
  └─ clean_with_roots_policy       :990   (selector = None)
       └─ clean_with_roots         :971   (policy = CleanupPolicy::default())
            └─ clean_with          :952   (roots = [root])
                 └─ clean          :935-937   (SystemCleanupRunner + NoopObserver)
```

Each layer supplies only the defaults its caller omitted. `clean` is the only
wrapper injecting a concrete runner and observer. Grepping `src/` finds no
in-crate caller of `clean`, `clean_with`, or `clean_with_roots` other than
tests — `main.rs` goes through `run_engine_guarded` and supplies
`SystemCleanupRunner` itself. The unguarded `clean_with_roots_policy_selector`
delegates with `premise = None` and `selection = CleanupSelection::All`
(`:1257-1258`) and exists so the public root contract stays strict: every
selected root is still validated, whatever the caller proved beforehand.

---

## 3. The runner seams

```rust
// workspace.rs:29-31
pub trait CargoRunner: Sync {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput>;
}

// cleanup.rs:1165-1173
pub trait CleanupRunner: Sync {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput>;
    fn run_with_env(&self, cwd: &Path, args: &[OsString],
                     env: &[(OsString, OsString)]) -> io::Result<ProcessOutput>;
}
```

`CleanupRunner: Sync` is what makes `std::thread::scope` legal in
`refresh_proof_universe_with_limit` (`:4364-4454`): one `&dyn CleanupRunner` is
shared across up to `PROOF_REFRESH_CONCURRENCY_CAP = 4` threads (`:2845`).
`CargoRunner` has no such bound because `resolve_workspaces_with_coverage` is
sequential and cached (`workspace.rs:963`).

**What `SystemCleanupRunner` executes.** `run_with_env` (`:1383-1396`) builds
`Command::new("cargo").args(args).current_dir(cwd)`, applies each `(k, v)` with
`cmd.env(k, v)`, calls `.output()`. Args come from `clean_args` (`:3872-3894`):

```text
clean [--dry-run --verbose] --offline --locked
      --manifest-path <root_manifest> --target-dir <target>
      [--profile <p> | --package <q>]
```

**`CleanMode::CargoPreview` versus `Execute` is exactly the `--dry-run
--verbose` pair** (`:3656-3660`); everything else is identical. This is ADR 001
`:151-156` ("invokes Cargo rather than recursively deleting output") made literal.
The target is pinned twice — `--target-dir` (`:3656-3660`) and
`CARGO_TARGET_DIR` (`:5195-5198`) — with the comment at `:5265` calling the two
forms "equivalent, Cargo-owned".

`frozen_env` (`:5170-5221`) pins the child's world: `CARGO_TARGET_DIR` always to
the proven target; `CARGO_BUILD_BUILD_DIR` **always** set — to the resolved
build dir when Cargo reported one (`:3645`), or to the target when it did
not (`:3645-3646`), the comment at `:3645` noting that pinning it to the
target asserts exactly the measured world and is a no-op if ignored. Two refusal
branches: a parent `CARGO_BUILD_BUILD_DIR` with an unprovable build dir
(`:3633-3638`), and a reported separate build dir under
`Unavailable`/`Unknown` capability (`:5205-5210`).

**Why an adapter.** The two traits do not convert. `workspace.rs` needs a
`&dyn CargoRunner` to resolve; cleanup needs `&dyn CleanupRunner` to run the
clean *with a frozen env*. `CleanupRunner` is the richer trait, so
`WorkspaceCleanupAdapter` (`:3896-3898`) is the widening direction: it copies
all four `ProcessOutput` fields (`workspace.rs:22-26`) and drops the env, which
resolution calls do not need. Constructed at `:2680-2682`, `:2952`, `:2843`.
Production therefore makes every Cargo call through one injected seam regardless
of phase.

**Testability payoff and its risk.** The 138 tests need no real cargo binary for
decision logic. Eight fakes are defined in-module: `FakeCleanupRunner` `:5774-5782`,
`ChangingTargetRunner` `:9036`, `PerPathFailRunner` `:9183` (function-local),
`RaceRunner` `:10154`, `BuildChangingRunner` `:10414` (function-local),
`StagedCargo` `:10920`, `ParallelProbeRunner` `:11212`, `MetadataMutationRunner`
`:9527`. Two tests drive the real `SystemCleanupRunner` against real Cargo:
`real_temp_project_preview_and_execute_with_redirected_target` `:9546` and
`real_cargo_package_selector_preserves_sibling_workspace_artifacts` `:9739`.
A third name says "real" and means it — `scan_analysis_total_is_determinate_through_real_path`
`:10843` — but it drives `FakeCleanupRunner` over a real path.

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
| `Simulate` | `simulate` | `--dry-run` (hidden alias `--dryrun`) | Identical gate set; the unit reached the spawn point. | No `cargo clean` of any kind, and no Cargo process for the clean at all. Reported as `Simulated`, never as recovered space (`:3070-3076`). |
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
(`main.rs:855`):

| Source | Roots |
| --- | --- |
| Explicit `ROOT` | `cli::absolutize_root` — relative input accepted for ergonomics, absolutized before becoming the safety boundary. Any defect is fatal. |
| `--full` | The in-memory generation the just-finished Full reconciliation proved (`policy::full_cleanup_roots`), so a failed save cannot resurrect stale roots. |
| Maintenance / `--known` | Raw Routine candidates classified `Automatic` before any collapse; a configured `scan.root` takes the strict explicit path instead. |
| None | `AppError` (unknown scope) or a typed `ScopeBlock` (symlink/unreadable automatic root) — never a silent subset. |

`run_engine_guarded` (`main.rs:855-931`) additionally defends the
admission→validation race: a fatal `InvalidRoot` over an automatic scope
triggers one fresh reclassification, and only a now-proven-omittable offender
rebuilds the universe from scratch (`main.rs:899-912`); anything else becomes a
typed block, never a sibling cleanup against a stale proof.
`cleanup.rs:4047` applies `collapse_roots` again and re-validates the collapsed
set at `:1554` with the comment at `:1552-1553` that collapsing only
narrows the set, so survivors still need checking. The roots are validated
*before* any observable work at `:1539-1541`, so a malformed root can neither
spawn a process nor be masked by the runtime capability verdict. An empty admitted set short-circuits in
`run_cleanup` and never reaches this module; a blocked set reports without
traversing anything.

### The admission premise and its late recheck (C028)

`AdmissionPremise` (`cleanup.rs:1494`) carries the safely omitted automatic
roots alongside the admitted set. The engine re-examines the premise with
fresh `symlink_metadata` — no timers, sleeps, or cached metadata — at two
moments: before the first candidate reaches final proof (`cleanup.rs:2084-2088`)
and before every later Cargo spawn (`cleanup.rs:2277-2280`). A violated premise
returns the completed results plus a whole-scope `IncompleteDiscovery` block
instead of spawning. Policy-skipped units never reach proof and need no
guard. `violated_admission_premise_blocks_with_zero_cargo_spawns`
(`:9099) proves the block with zero spawns in both directions.

---

## 5. Authorization

Authorization is a *location* gate, kept strictly separate from the *ownership*
gate. `is_authorized`'s doc comment (`:1416-1428`) states the rule set;
`covering_is_authorized_roots` (`:1447-1455`) implements it.

**What makes a location authorized.** (1) Ownership first, as a hard filter
(`:1148-1150`). (2) Each allowed root is validated then canonicalized
(`:1187-1229`): non-absolute → `Err` `:1188-1193`; missing → `continue`,
non-matching but not fatal `:1195-1199`; other fs error → `Err` `:1200-1205`;
symlink → `Err` `:1206-1211`; not a directory → `continue` `:1592-1594`; else
canonicalize and push `:1221-1229`. (3) Clean roots are canonicalized or the
call fails `:1231-1237`. (4) Every covering root must sit inside *some* boundary
— `clean_roots` (`cleanup.rs:1523-1526`) or `canonical_allowed` (`cleanup.rs:1530-1533`), compared with
`==` or `starts_with`; one miss → `Ok(false)` (`cleanup.rs:1537`).

**Absolute directory roots, not globs.** `config.toml:32-33` requires absolute
directory roots and invalidates symlink roots. Verified: the absoluteness `Err`
is `:1188-1193`, the symlink `Err` is `:1206-1211`, and there is no glob machinery
anywhere in the function. **Precision worth recording:** the "not globs" rule is
enforced by construction, not validation. A mistyped glob such as `/tmp/*/out`
*is* absolute, so it passes `:1195-1199`; `symlink_metadata` returns `NotFound`,
`:1195-1199` `continue`s, and the entry silently authorizes nothing — outcome
`Ok(false)` with the message at `:1361-1365`, not a configuration error.
Fail-closed but silent.

**The critical property: an allow-list cannot admit `Uncertain`, and it does
not reclassify a class.** `AuthorizationContext::admits` (`cleanup.rs:1508`)
rejects anything `cleanable_artifact_class` (`cleanup.rs:1547`) does not name.
That set is `PrivateBounded`, `Shared`, and `ExternalUnproven`. `Uncertain`
returns `Ok(false)` before any path is inspected. `Shared` and
`ExternalUnproven` return `Ok(true)` without a location check: an idle
artifact directory is cleanable, and an allow-list entry is not what admits
it. Only `PrivateBounded` must sit inside a cleanup root or an allowed root
(`cleanup.rs:1516-1538`). The allow-list still cannot turn `ExternalUnproven`
into `PrivateBounded`.

The fresh proof repeats the class rule at the spawn: `Uncertain` fails
(`cleanup.rs:4680`), and an active co-owner — or one whose sources cannot be
statted — keeps a shared directory (`cleanup.rs:4811-4818`).

`provably_private` (`cleanup.rs:3334`) is still true only for
`PrivateBounded`. It is a presentation hint, not the eligibility verdict.
`unit_blocking_class` (`cleanup.rs:3622`) reports the first non-private group
so a cleaned shared unit is labeled `shared`.

`config.toml` states the same boundary: an allow-list entry does not admit
`uncertain` output and does not reclassify `external-unproven`. Overview §8
is the crate-wide statement. `external_outside_root_allowed_via_configured_root`
runs the real Cargo path and skips an external directory whose
`CACHEDIR.TAG` is present but not Cargo's signature; the invalid marker is
what refuses it, not the ownership class. A missing marker does not.

**One naming trap.** The test at `:1887-1889` is named
`external_outside_root_allowed_via_configured_root`, which reads as "an allowed
root makes external output cleanable". The fixture's `CACHEDIR.TAG` is not
Cargo's signature, so both the bare run and the allow-listed run skip on the
marker proof. The allow list is not what admits an external artifact
directory, and it cannot admit one that fails the marker.

**`ownership_skip_detail`** (`:1628-1641`) exists to state both halves of the rule
(doc comment `:1244-1247`): the class is unproven *and* configuration does not fix
it. `Uncertain` → "…remains inventory-only". `Shared` and `ExternalUnproven`
are artifact classes: an idle directory is cleanable, and the detail is only
reached when the class is not. The `PrivateBounded` arm —
"external output requires explicit cleanup authorization" — is **unreachable in
production**: its only two call sites (`:1353`, `:3675`) sit inside branches
already guarded by `ownership != PrivateBounded` (`:1347`, `:3662`), and its text
is a *location* message that cannot apply to a group that passed the location
check. Harmless, but a trap for a future caller.

**`unit_block_reason`** (`cleanup.rs:1675`) is a single-root wrapper.
`unit_block_reason_roots_with` (`cleanup.rs:1701`) runs three ordered checks
over one `CleanupUnit`: (a) `unit.unmapped` non-empty blocks the unit, because
an output root with no physical identity has no bounded footprint
(`cleanup.rs:1705-1711`); (b) every group must be a cleanable artifact class,
and a private group must pass `admits` (`cleanup.rs:1508-1540`) — an idle
shared or external sibling stays in the invocation, an `Uncertain` sibling
does not; (c) every group must have `measured.is_some()`
(`cleanup.rs:1740-1749`). One `cargo clean` touches every group, so the unit
is skipped whole rather than cleaned in part.

**Authorization-infrastructure errors are scope blocks, not per-unit skips.**
`is_authorization_infrastructure_error` (`:1236-1248`) recognises only the two
`Err` prefixes ("cleanup authorization root", "cannot resolve cleanup root").
`Ok(false)` — private but outside the boundary — stays a per-unit
`SkippedUnauthorized` row, so authorization still cannot promote. The
infrastructure path raises `scope_blocked` and exits 1 (`:2712-2721`,
`:10235-10343`), pinned by `authorization_infrastructure_failure_scope_blocks_instead_of_per_unit_skip`
(`:13037-13041`).

**Is `allowed_output_roots` actually redundant?** `config.toml:37-38` claims it
is "currently operationally redundant because PrivateBounded output is normally
workspace-contained." **Assessment: consistent with the code, with a caveat.** The
reason is the classification rule at `workspace.rs:1709-1723`:
`PrivateBounded` means "every covering root **strictly below the workspace
root**"; `ExternalUnproven` means "output **outside workspace root**."
Classification depends on the *workspace root*, not on the clean root or allowed
roots — `build_groups` (`workspace.rs:2026`) takes only `&[ResolvedWorkspace]`. So
a `PrivateBounded` group's covering roots are always beneath the workspace root
and are already authorized by the `canonical_clean` branch at `:1611-1617` whenever
the workspace root is inside a clean root. That is the ordinary case.

The caveat: if `cargo locate-project` resolves a workspace root *above* the clean
root — legal for a member manifest whose workspace root is an ancestor — then
`PrivateBounded` covering roots can fall outside every clean root, and
`allowed_output_roots` becomes the only route to cleanability. The code
anticipates this: the error at `:1400-1405` tells the user to "add a
`cleanup.allowed_output_roots` entry or use a clean ROOT that contains it".
`missing_and_file_allowed_roots_authorize_nothing_but_are_not_fatal` (`:9003`)
covers the *negative* branches of the allowed-root validation, but I found no
end-to-end test of the positive path — a `PrivateBounded` group with covering
roots outside every clean root becoming `Cleaned` once an allowed root is
configured. An under-verified property, not a defect.

**A separate divergence.** ADR 001 `:62-64` defines `PrivateBounded` as "every
destructive output path is contained by an *authorized cleanup boundary*" — a
predicate over authorization roots. The code defines it over the *workspace root*
(`workspace.rs:1709-1715`). Reconciled by the argument above, but not the same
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
(`:927`) and re-derives the guarantee at proof time in `refresh_combined_universe`
(`:4236-4362`). The refresh has four failure shapes: combined-root rediscovery
produced diagnostics; a manifest failed to re-resolve; an initial workspace id is
absent from the fresh set; a per-workspace refresh returned `None`, or a
different id/root. Each is a `ProofFailure` carrying an explicit code — the
`ProofFailure::new` discipline at `:699` exists so a prose edit cannot
silently reclassify the machine contract.

Two layers: `refresh_combined_universe` rediscovers *and* re-resolves from the
roots, then calls `refresh_proof_universe` (`:4166-4179`) to refresh each workspace a
second time — catching a change landing between the snapshot and the
per-candidate gate.

### `ProofUniverse` and hoisting

```rust
// cleanup.rs:3560-3563
struct ProofUniverse {
    fresh: Option<Vec<ResolvedWorkspace>>,
    failure: Option<ProofFailure>,
}
```

`get()` (`:17-3288`) returns the fresh set or the typed reason it could not
be re-proven; the `(None, None)` arm is a defensive "ownership could not be
re-proven: no refreshed universe". Hoisting happens at `:2884` via
`get_or_insert_with`, so it is **lazy**: a run where every unit is skipped by
policy still spawns nothing. That is the mechanism behind the zero-spawn
property, not an accident of ordering.

Hoisting does not weaken the per-candidate guarantee. Each candidate is
*additionally* re-resolved immediately before its own gates
(`refresh_candidate = true` at `:2916`, implemented `:3234-3270`). The comment at
`:4517-4519` states it: "Each candidate still re-resolves its *own* workspace
through Cargo, so a workspace that changed after this snapshot is still caught
before anything is cleaned."

### `ProofRefreshMeter` and the concurrency cap

`PROOF_REFRESH_CONCURRENCY_CAP = 4` (`:3105-3108`). `ProofRefreshMeter`
(`:2790-2823`) counts in-flight `cargo metadata` only — it checks
`args.first() == "metadata"` at `:4109`, and `run_with_env` (`:4132`) passes
straight through un-metered, correctly, since env-carrying calls are the clean
itself. `refresh_proof_universe` (`:4166-4179`) sizes the pool as
`available_parallelism().clamp(1, 4)`. Work runs in batches
(`universe.chunks(concurrency)`); results are joined in input order and sorted
by root, so output is deterministic regardless of completion order. A thread
panic degrades to `(ScanCounters::default(), None)`, treated by the caller as a
re-resolve failure — fail-closed. Peak concurrency lands in
`counters.proof_metadata_peak_concurrency` and reaches the user through the
`--stats` line in `main.rs:706-726`.

This apparatus is an efficiency concern the project tracked explicitly, not a
safety mechanism: it keeps the *cost* of proving linear. Pinned by
`final_proof_cost_is_linear_in_the_number_of_workspaces` (`:12544-12546`), which
asserts the proof spawn count grows linearly, not quadratically.

### `ExecutionProof` field by field

`cleanup.rs:3919-3934`. The doc comment `:3918` is the contract: it "binds
the complete frozen state of ONE workspace CleanupUnit … all re-proven against
the complete bounded ownership universe discovered under clean ROOT", and is
"consumed with no intervening mutation window beyond the spawn itself. This
minimizes (but does not eliminate) TOCTOU races and fails closed."

| Field | Asserts |
| --- | --- |
| `workspace_roots: Vec<PathBuf>` | The unit's workspace roots; set to `vec![unit.root.clone()]` (`:5039`). |
| `workspace_root: PathBuf` | Workspace root; becomes the spawn `cwd` (`:3125`). |
| `root_manifest: PathBuf` | The manifest for `--manifest-path` (`:5263-5264`). |
| `canonical_members: Vec<PathBuf>` | Sorted, deduped canonical member roots. |
| `target: PathBuf` | Proven target; becomes `--target-dir` and `CARGO_TARGET_DIR`. |
| `build: Option<PathBuf>` | Proven distinct build dir (`:5026-5032`), or `None` when build == target (`:5033-5037`). |
| `capability: CargoCapabilities` | `CargoBuildDirCapability` + env evidence; drives `frozen_env`'s refusals. |
| `covering: Vec<PathBuf>` | Complete dedup union of every affected physical covering root. The blast radius. |
| `pre_bytes: u64` | Pre-clean bytes of *that same union* — not a whole-workspace total. |
| `newest_activity: Option<SystemTime>` | Newest activity observed during the proof; feeds `min_inactive_seconds`. |
| `ownership: OutputOwnershipClass` | The **broadest** class among the fresh groups (`:4668`, `:4690`) — a postcondition of the re-proof, not a measurement. `Uncertain` is refused outright (`:4680-4689`). |
| `frozen_env: Vec<(OsString, OsString)>` | The exact env for the child; the provisional proof carries an empty vec (`:5059`), `frozen_env` is computed from it (`:5061`, fn `:5170`) and attached (`:5062-5065`). |

`type RevalidatedContext = ExecutionProof` (`:3937`) is a compatibility alias
still used by `frozen_env` and `clean_args`.

### `final_cleanup_proof` — the walkthrough

The doc comment `:4456-4460` enumerates the frozen state. Execution order in
`final_cleanup_proof_roots` (`:4877-5066`):

1. `:4889-4904` — `unit_block_reason_roots` re-run "defensive: the caller gates before
   dispatch, and the final proof must be the single authority consumed by any
   spawn."
2. `:4512-4516` — `hoisted.get()?`. If the universe could not be re-proven, the
   candidate dies with the typed `ProofFailure`.
3. `:4517-4557` — re-resolve *this* candidate, looked up by identity in the
   refreshed universe (`:4524-4529`); a changed identity (`:4538-4546`) and a
   failed re-resolution (`:4547-4556`) both fail.
4. `:4566-4567` — rebuild the complete fresh physical output graph; the
   candidate is then re-located in the fresh universe (`:4569-4580`) and the
   original candidate re-located in the scan-time universe (`:4581-4589`).
5. `:4568-4657` — member set (canonicalized with `canon_strict`, sorted,
   compared `:4618-4625`), package identity set (`:4626-4631`), target physical
   identity (`:4632-4650`), build-dir identity (`:4638-4657`). Comparisons are
   canonicalized so `/tmp` vs `/private/tmp` on macOS does not read as a change
   (`canon_strict` `:4592`, `:4606`).
6. `:4658-4699` — remap the fresh OutputSet onto the fresh graph; affected-group
   count must match (`:4661-4666`), no fresh group may be `Uncertain`
   (`:4680-4689`), and `workspace::outermost` + `sorted_same` must reproduce
   exactly the same covering union (`:4693-4699`).
7. `:4793-4875` — no *other* workspace in the fresh universe may overlap the
   candidate's affected output in either direction, and no other workspace's
   *source* tree may lie inside the cleaned region. This covers symlink and
   unresolvable roots the physical graph cannot represent, via
   `provable_output_paths` (`:4084`) and `resolve_as_far_as_possible`
   (`workspace.rs`). Fails closed.
8. `:4913-4931` — the cleaned region must not be nested inside a **package
   directory**. `cargo clean` removes whatever is under the root it is given, and
   a root inside another package's tree destroys that package's checked-in
   files.
9. `:4932-4961` — the cleaned region must not live inside a workspace's
   **source tree**. A resolved workspace's own output directory is exempt from
   the source-tree clause (`workspace.rs:1582`), exactly as it is in the
   classification; the on-disk containment check (`workspace.rs:1601`) still
   refuses a root that lives inside the victim package's own source
   directories.
10. `:4962-4964` — every covering root must exist, be a real directory, not be a
    symlink; "preflight changed: disappeared / became symlink / changed type"
    (`prove_covering_roots` `:5075`).
11. `:4965-5018` — the recency window (`:4968-4975`), fresh source activity per
    member (`:4993-5013`), and fresh output activity + sizing per covering root
    (`:4707-4785`). Both `t >= cutoff` and `t > start` are rejected
    (`:4753`, refusing at `:4749-4760`) — a future-dated mtime reads as active, not as old.
12. `require_cargo_markers` (call `:4762`, fn `:5514`): a covering root whose `CACHEDIR.TAG` is present
    must be a regular non-symlink file starting with Cargo's signature. A
    missing marker does not defer the root. Cargo refuses
    `cargo clean --target-dir` in that case and accepts the same directory,
    including a nested package `target/`, when `CARGO_TARGET_DIR` pins it and
    the flag is omitted. An invalid marker still defers.
13. `:5019-5037` — target/build resolution and the build==target collapse.
14. `:5038-5060` — assemble the provisional proof, compute `frozen_env` (`:5061`, fn `:5170`), attach (`:5062-5065`).

### The spawn-time re-proof of the package-directory rule

The proof re-proves, against the filesystem at the moment of the spawn, that
the cleaned region holds build output and nothing else. The package-directory
check lives inside the re-measurement (`:4734-4748`): each covering root is
re-measured with `traverse::measure_single_target` (`:4727`) and the unit is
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
(`:4932-4961`), and it carries the same exemption the classification does: a
resolved workspace's own output directory is not a source tree
(`workspace.rs:1582`). The two exemptions are the same exemption; the
spawn-time check is where the proof catches a classification that was right
when it ran and wrong by the time the spawn happens.

**Why the work is repeated rather than reusing the scan's result: TOCTOU.** The
initial analysis (`resolve_cleanup_scope:2369`) ran at `scan_start`; the proof
runs immediately before the spawn. In between a workspace can be re-pointed,
gain a member, have its target redirected, gain a second owner, or be touched.
The comment `:3083-3089` is the honest statement of the residual risk: the proof
"was generated immediately before spawn and is consumed here with no
intervening mutation window beyond the spawn itself (fail-closed TOCTOU
minimization, not elimination)."

**On a conflict the proof aborts the candidate. It does not narrow, and it does
not continue.** Every gate above returns `Err(...)`; there is no partial-success
path and no "clean the subset that still looks safe." The rationale is
structural: one `cargo clean` affects the whole covering union, so no narrower
destructive action exists. Confirmed at the call site (`:2474-2496`): an `Err`
becomes a `Skipped` row via `failure.code` and the loop `continue`s.

### How a proof failure becomes observable

`ProofFailure { code, detail }` → `push_skipped_cleanup_result` (`cleanup.rs:2531-2551`) → a
`CleanResult { outcome: Skipped, reason_code: failure.code, before_bytes:
Some(unit.bytes), detail: failure.detail }`. `code` is assigned explicitly at
each proof gate via `ProofFailure::new`, so rewording an error string cannot
reclassify a machine-facing reason code; the unit-wide gate derives its code
from the unit itself (`unit_skip_code` `:3562`). Only the Cargo-refresh boundary
still derives `code` from text through `proof_skip_code` (`:3590-3616`), a
substring matcher kept as a fallback for pass-through Cargo/discovery strings
with no typed site. The comment at `:3603-3608` records the L9 correction:
"changed identity", "vanished", "disappeared" classify as *change*, while a
genuine Cargo/discovery failure classifies as *unproven*. The test
`proof_failures_distinguish_a_change_from_an_unproven_ownership` (`:12579-12605`)
pins those mappings.

---

## 7. The pre-spawn decision

`execute_pre_spawn_decision` (`:5150-5168`) is a thin wrapper: allocate
`ScanCounters::default()`, call `final_cleanup_proof`. Its doc comment
(`:5145-5149`) says it exposes "the same non-mutating gate set Execute runs
before spawn so tests can compare candidate dispositions with Simulate on
identical state without invoking Cargo clean."

**Verified finding: it has no callers.** `grep -rn 'execute_pre_spawn_decision'
src/` returns exactly one hit — its own definition at `:5150`. Not `main.rs`,
not `lib.rs`, not the test module. The public `final_cleanup_proof` is likewise
production-dead: its only references are `execute_pre_spawn_decision:3522`
(itself dead) and the tests at `:7078` and `:7425`.

The production pre-spawn authority is the **private**
`final_cleanup_proof_roots`, called at `:2907` with `refresh_candidate = true`
(`:2916`). This is *stricter* than the public wrappers, which pass
`refresh_candidate = false` (`:3290`, `:3152`): production re-resolves the
candidate itself; the public path does not.

So, corrected against the common framing: the last gate before any external
process is spawned is `final_cleanup_proof_roots` as invoked at `:2907`, not
`execute_pre_spawn_decision`. The latter is an unused public affordance —
possibly useful to an external consumer, but a reviewer must know it is not what
protects a real run.

### Why the zero-spawn property matters

For a blocked or empty cleanup the correct behaviour is to spawn no processes at
all — not "spawn, then decide not to delete." The concrete assertions in this
module:

| Test | Lines | Assertion |
| --- | --- | --- |
| `unresolved_scope_note_is_reported_without_blocking_any_mode` | `:7007` | All three modes; a reported in-boundary note never blocks and no clean runs. |
| `initial_shared_overlap_is_decided_conservatively_without_proof` | `:12104` | `proof_workspaces_refreshed == 0` — the gate blocks before any ownership proof. |
| `fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean` | `:10565` | All three modes; policy rejection precedes any clean. |
| `fresh_source_and_output_age_policy_rejects_before_any_cargo_clean` | `:10615` | All three modes. |
| `preview_is_default_and_simulate_invokes_no_clean` | `:6963` | Simulate: no clean call. |
| `simulation_parity_valid_private_reaches_cleanable_with_zero_clean_calls` | `:10058` | Simulate reaches cleanable with zero clean calls. |
| `combined_roots_share_one_ownership_proof_and_simulation_never_cleans` | `:12673` | Two roots, one shared universe proof; zero cleans. |
| `simulation_parity_missing_and_invalid_markers_both_skip` | `:10013` | A missing marker is cleanable in Simulate; an invalid signature skips in Simulate and CargoPreview. |
| `the_listing_never_spawns_a_clean` | `:6850` | The interactive listing never spawns a clean. |
| `metadata_failure_blocks_boundary_with_zero_spawns` | `:6403` | A metadata failure inside the boundary blocks with zero spawns. |
| `nested_outputs_skip_at_unit_gate_with_zero_spawns` | `:7935` | A nested output is rejected at the unit gate with zero spawns. |

**Precision required:** "zero-spawn" here means **zero `clean` invocations**, not
zero processes. `cargo locate-project` and `cargo metadata` still run during
discovery and resolution, and the selector branch uses `runtime_cargo_release`
(`:2330-2333`, `:5333-5360`) to query `cargo --version`. No test in this module asserts
that *no* subprocess is created.

**Relationship between the two functions.** `execute_pre_spawn_decision` is
`final_cleanup_proof` with fresh counters; `final_cleanup_proof` is
`final_cleanup_proof_roots` with a locally built universe and
`refresh_candidate = false`. The gate logic is identical in all three — the same
numbered gate set (1–12 in the source comments, `:3339-3341`–`:3504`), same
`unit_block_reason_roots` first line. The only differences
are who supplies the universe and whether the candidate is re-resolved
individually. `final_cleanup_proof_roots` at `:4878` is the single authority
consumed by any spawn, and `:3339-3341` says so.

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
`selection_for`, `cli.rs:670-678`), and `main.rs` calls
`CleanupSelection::resolved` before the engine runs. The `CleanupRequest`
doc comment says so at `cli.rs:298-306`. `clean ROOT` and `clean --full`
use `CleanupSelection::All` because they already bound their own scope.

**Units removed by the selection are reported, never dropped.** The engine
emits one `Skipped` row per excluded unit with `SkippedOutsideSelection`
(`:2286-2311`), carrying the unit's measured bytes and a detail naming the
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
   at `cleanup.rs:3320-3325`, in the loop that partitions the resolved units into
   `units` and `unselected` — *after* `build_groups` has classified ownership
   across the complete resolved universe (`cleanup.rs:3317-3330`). A shared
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
(`cleanup.rs:395`, spelled `skipped_incomplete_coverage` at `cleanup.rs:395`).
Every other variant returns `None`, and the report then uses the ordinary
`SkippedOutsideSelection`. The two facts are deliberately not conflated: one
says "you did not ask for this", the other says "this could not be proven".
The engine reads it at `cleanup.rs:1915-1926`, where the excluded unit's row is
built.

**It is a filter, not a block.** The unproven root's workspaces are still
*discovered, resolved, sized and classified* — they are removed from the
candidate set, not from the discovery set. That is why the exclusion carries a
typed *skip* reason rather than an ownership failure.

### `CleanupPolicy`

`cleanup.rs:557-562`, `#[derive(Default)]`:

| Field | Default | Enforced at | Notes |
| --- | --- | --- | --- |
| `min_reclaimable_bytes: u64` | `0` | `:1940-1953` (scan `unit.bytes`) and `:1727` (fresh `proof.pre_bytes`) | Checked **twice** — cheaply before the proof, authoritatively after. |
| `min_inactive_seconds: Option<u64>` | `None` | `:2072-2098` | Only **after** the proof, against `proof.newest_activity`. A missing timestamp is treated as too recent (`:2957-2967`), not as "no data, allow". |
| `include: Vec<String>` | empty | `:1878-1885` | Empty ⇒ no include filtering. |
| `exclude: Vec<String>` | empty | `:2602-2611` | Always applied; an empty `GlobSet` never matches. |

Config interaction is `main.rs:348-364`. CLI overrides configured per field, and
for the two list fields an **empty CLI list falls back to config**:
`min_reclaimable_bytes: min_reclaimable_bytes.unwrap_or(configured.min_reclaimable_bytes)`,
`min_inactive_seconds: older_than.or(configured.min_inactive_seconds)`,
`include`/`exclude`: `if … .is_empty() { configured.… .clone() } else { … }`.
Consequence: a user cannot express "ignore the configured exclude list" from the
CLI, because omitting the flag is indistinguishable from passing an empty list.

### Where selection sits relative to proof

`config.toml:41` says the policy is "applied after complete ownership
resolution." **Verified — and the real ordering is more granular.** Within the
unit loop (`:1832-2344`):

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
`clean_args` (`:3989-4015`) and affects the spawn.

### `CleanupSelector` and globset

`Profile(String)` / `Package(String)` filter what the *invocation* cleans, not
which units are considered: `--profile <p>` / `--package <q>`. Package specs
are resolved against the workspace's own package list before any spawn, via
`resolve_package_spec` (`:5369-5400`): exact name, exact id, `name@version`, and
`name@1.2`-style partial versions through `semver_spec_matches` (`:5414`, which
accepts a 1- or 2-component numeric prefix). Ambiguity is rejected twice —
multiple matches, and, even with one match, a duplicate package *name* anywhere
in the workspace. A spec that fails becomes `SelectorInvalid` (`:2655-2662`).

Selectors interact with policy in a way that is easy to miss: a selector plus a
non-zero `min_reclaimable_bytes` skips the unit with
`SelectorEstimateUnavailable` (`:2667-2672`), because `before_bytes` is the whole
output union, not the selector's share. There is also a runtime capability gate:
`runtime_cargo_release` (`:5333-5361`) parses `cargo --version` and asks
`workspace::clean_capabilities_from_version` (`workspace.rs:255-260`); an
unsupported runtime yields `SelectorUnsupported` before the unit is considered
(`:1887-1906`).

Matching uses `globset`. `compile_policy_globs` (`:3550-3560`) builds a
`GlobSet` per field, mapping a bad pattern to
`AppError::Config("invalid cleanup policy glob ...")`. Patterns match
`unit.root` — the **workspace root**, not the output directory (`:1878`,
`:1527`). Full `globset` syntax is available (`*`, `**`, `?`, `[…]`, `{a,b}`), and
because `Glob::new` is called without `literal_separator(true)`, a single `*`
crosses `/` — `**` is the correct way to say "any depth".

### Disposition, outcome, result, report

`PolicyDisposition` (`:770-777`) is serde snake_case, mapped at
`output.rs:271-282`. It is set only on rows that reached the policy stage:
`Selected` on a row that passed every gate and spawned, or one of the five
other dispositions on a policy skip. A row blocked by the ownership gate or the
proof carries `None` — so **`policy_disposition` is not a "was it considered"
flag**; it means "policy made this call."

`CleanResult` (`:615-630`) is one row per unit. `CleanReport` (`:868-905`):

| Field | Set at | Meaning |
| --- | --- | --- |
| `results` | loop `:1832-2344` | One `CleanResult` per unit that produced a row. |
| `diagnostics` | `:2357`, `:3296` | Diagnostic count; also incremented on post-clean measurement failure (`:3296`). |
| `failed` | `:2358`, `:3227`, `:3227` | Cargo spawn/exit failures. Drives exit code 1. |
| `mode` | `:294` | The run's `CleanMode`. |
| `counters` | `:2373-2375`, `:2360`, `:2521` | `ScanCounters` including all `proof_*` fields. |
| `scope_blocked` | `:2124`, `:2137`, `:2151`, `:2174`, `:2219`, `:2713`, `:2775`, `:2839` | `Some` only for a typed whole-scope block. Renders alone and returns early. |
| `unresolved_ownership` | `:2362` | `UnresolvedOwnershipParticipant` list — ADR 007: boundary-relevant only. |
| `out_of_scope_unresolved` | `:2363` | Count of manifests that did not resolve **outside** the selected scope. Reported, never blocking. |
| `selected_roots` | `:2364` | The collapsed root set actually cleaned. |
| `discovered_manifests` / `resolved_workspaces` / `units_considered` | `cleanup.rs:2365`/`cleanup.rs:2366`/`:2367` | Counts for the combined scope header. |
| `effective_policy` | `:2368` | The config/CLI merge result, echoed so JSON consumers see what applied. |
| `selector` | `:2369` | The active selector, if any. |

`render()` (`:990-996`) sorts rows size-descending with a stable path tie-break,
prints the combined scope header when roots are set (`:812-822`), emits the
out-of-scope line when the count is non-zero (`:603-608`), and closes with a
mode-specific footer (`:733-749`). With a selector active, size labels switch from
"before"/"after" to "output-union before"/"output-union after" because the
numbers are the whole union — the same distinction `output.rs:190-203` makes: with a
selector active, `before_bytes` and `selector_estimate_bytes` are both `None`
and `output_union_before_bytes` carries the union.

---

## 9. Invariants and edge cases

### Can any code path reach a clean spawn or a deletion without a fresh proof?

**No.** The clean spawn's three `runner` arms (`cleanup.rs:3200`, `cleanup.rs:3202`,
`cleanup.rs:3204`) sit inside `CleanMode::CargoPreview | CleanMode::Execute`
(`cleanup.rs:3082`); `proof` is bound at `cleanup.rs:2474` and passed by value
to `cleanup_dispatch_phase` (`cleanup.rs:2499-2501`) with no `continue`.
Other production calls: the proof-refresh meter (`cleanup.rs:4118`, `cleanup.rs:4132`)
and the selector-gated `--version` query (`cleanup.rs:5367`). `ExecutionProof`
(`cleanup.rs:3912-3916`) says "earlier `RawGroup` data cannot drive mutation
decisions", and the spawn arm's `CleanResult` literals copy from `proof.*`,
never `unit.*`; `unit_block_reason_roots` is gate 1 (`cleanup.rs:4920`).

Two gates sit *between* the proof and the spawn, both re-verifying rather than
re-proving: `prove_covering_roots` (`:5075-5143`) and `require_cargo_markers`
(`:5514-5521`). Both are the same functions the proof uses, so both refuse the
same states with the same codes. A failure in either skips the unit instead of
spawning.

**Caveat stated precisely:** non-clean spawns happen without a proof and
legitimately so — `cargo locate-project` and `cargo metadata` during resolution,
and `cargo --version` for selector capability. The invariant is about the
*destructive* spawn.

### Is `Simulate` guaranteed to spawn nothing destructive?

**Structurally, not by convention.** The `match mode` at `:2180` routes
`CleanMode::Simulate` to an arm (`:3063-3081`) containing no `runner` call at
all — it pushes a `CleanResult` and moves on. `clean_args` is reachable only from
the `CargoPreview | Execute` arm (`:2243`) and adds `--dry-run --verbose` only
for `CargoPreview` (`:5257-5260`). So `Simulate` is prevented twice over: it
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
  is unbounded (`:2139-2164`). `resolve_cleanup_scope` returns no units in
  that unbounded case (`:3469-3481`).
- A finite claim does not abort. `classify_output_claims` (`:380-416`)
  groups located manifests by the workspace root locate named, and
  `finite_output_directories` (`:272-375`) names `CARGO_TARGET_DIR`, else
  `CARGO_BUILD_TARGET_DIR` or `build.target-dir`, plus
  `CARGO_BUILD_BUILD_DIR` or `build.build-dir`, else `<workspace>/target`.
  Unreadable or unparseable config, a missing located root, or an
  unaccounted source is unbounded. Before each spawn the fingerprint is
  compared again (`:2685-2689`); a change blocks the units not yet spawned.
  A unit whose covering path intersects a claim is
  `skipped_output_claim` (`cleanup.rs:3037`).
- `cargo cleanme --full` is `CleanupSelection::PerLearnedRoot`
  (`src/cli.rs:690-697`). `boundary_admits` treats it like `All`
  (`:3316`). `attribute_learned_root_blocks` (`:452-453`) attributes unbounded
  unknowns and walk diagnostics to the proven learned roots that contain
  them. Those units are `skipped_root_blocked` (`cleanup.rs:2250-2262`). Other proven
  roots proceed. An unattributable diagnostic is
  `IncompleteDiscovery` (`:2124-2131`). Every proven root blocked is the
  existing scope block, zero rows, zero spawns (`:2199-2221`).

Pinned by `an_unbounded_unknown_blocks_only_its_learned_root`,
`an_explicit_root_with_an_unbounded_unknown_still_blocks`,
`metadata_failure_with_a_disjoint_claim_cleans_the_sibling`, and
`output_claim_probe`.

**(b) Incomplete *outside* the boundary → reported, never blocking.** This is
ADR 007's central correction. The three-way split is computed by
`split_unresolved_for_boundary` (`:3675-3705`) over `boundary_admits`
(`:3645-3668`):

| Bucket | Predicate | Effect |
| --- | --- | --- |
| Out-of-boundary | `!boundary_admits(selection, &participant.manifest)` (`:3689-3691`) | Informational `out_of_scope` diagnostic; **never blocks** (`:3831-3840`). |
| In-boundary `MergeAll` | `workspace::attribute_unknown` returns `UnknownDisposition::MergeAll` (`:3693-3694`) | A finite claim holds intersecting units (`skipped_output_claim`). An unbounded claim blocks the current boundary. On `PerLearnedRoot` that boundary is the proven learned root (`cleanup.rs:2199-2268`). |
| In-boundary `PassengerOf` / `ScopeNote` | `attribute_unknown` names an owner or a scope note (`:3693`) | Reported, never blocking. `RefusedByCargo` does not grow a claim. |

The counts that drive the decision are: `unbounded_blocking_count` (`:3736-3745`),
`boundary_discovery_diagnostic_count` (`:3748-3773`), and the out-of-scope
diagnostic count (`:1310-1315`). The count of out-of-boundary unprovables
travels to the report as `out_of_scope_unresolved` (`:2363`) and is rendered as
one bounded human line (`:658-663`) so "the boundary is clean" can never read as
"the system is clean". The flagship twin is
`out_of_anchor_poison_does_not_block_anchor` (`:7574`), which fails against the
old whole-scope rule by construction; the twin
`scope_note_in_second_root_does_not_block_first_root` (`:12798`) covers the
cross-root case.

**(c) Incomplete at *proof* time → the transaction aborts.** The hoisted
universe is built once (`:2005-2011`) and shared, so a `ProofUniverse.failure`
makes `hoisted.get()` (`:2016`) fail for *every* candidate, and the engine
raises a typed `ScopeBlock` and returns (`:2900-2905`) rather than emitting N
skipped rows. This is the M-2 correction: an unprovable universe is a scope
block (exit 1), not a run of silent per-unit skips. Pinned by
`universe_workspace_that_cannot_reresolve_fails_closed` (`:12058`).

**(d) The zero-unit edge.** A run that proves zero units while anything is
unproven proves nothing: `units.is_empty() && unselected.is_empty() &&
!unresolved_ownership.is_empty()` raises the standard unproven-ownership block
(`:1440-1454`). Units merely *unselected* do not count — the M014 elsewhere case
reports skipped rows and stays exit 0.

**The residual asymmetry.** The *human* surface reports the out-of-scope count
(`:609-614`), but `CleanupV1` has no field for it: the JSON DTO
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

Mechanically, in `clean_with_roots_policy_selector_guarded` (`:2316`):

1. `resolve_cleanup_scope` (`:3795`) splits every unresolved participant three
   ways (`split_unresolved_for_boundary`, `:3675-3705`): out-of-boundary
   manifests become informational `out_of_scope` diagnostics; in-boundary
   passengers and scope notes join `unresolved_ownership` as
   reported-but-never-blocking. An unbounded in-boundary `MergeAll` returns
   no units, except on `PerLearnedRoot`, where units are still built so the
   other learned roots can proceed (`:3469-3483`). A finite claim never
   suppresses unit construction. Grouping still sees every resolved
   workspace.
2. The scan-time block sites then attribute. On `PerLearnedRoot`,
   `attribute_learned_root_blocks` (`:452-453`) skips the proven roots that
   contain an unbounded unknown or a walk diagnostic and proceeds with the
   rest (`:2117-2246`). On every other selection, an in-boundary discovery
   diagnostic or an unbounded claim returns the typed scope block
   (`:2139-2164`). Out-of-boundary participants are already diagnostics.
3. `refresh_combined_universe` (`:4236-4362`) re-applies the boundary rule against
   the fresh workspaces instead of carrying a scan-time tolerated list:
   out-of-boundary and in-boundary passenger/note unknowns stay tolerated; only a
   fresh in-boundary `MergeAll` invalidates the refresh. H-2 rediscovery stays
   combined (mid-run change detection is not poison reporting) — see
   `universe_manifests_stable` (`:3389`) and
   `mid_run_manifest_growth_blocks_remaining_scope` (`:7275`).
4. The output environment is re-verified before every unit dispatch
   (`output_env_matches` `:852`, against a snapshot taken at `cleanup.rs:2379`); any
   mismatch blocks the remaining units before any further spawn, in every mode
   (Simulate rehearses it).

The machine surface *lost* a field: `CleanupV1.islands` / `IslandV1` are gone.
The key-set test was updated deliberately rather than deleted
(`output.rs:760-770`), so a future field addition fails that test and forces a
conscious contract decision. `unresolved_ownership` is boundary-relevant only
and out-of-boundary poison travels in `diagnostics` as `out_of_scope`
(`DiagnosticCategory::OutOfScope`, `domain.rs`). Exit aggregation is
untouched: `scope_blocked` stays set, so exit 1 falls out structurally.
`-i` lists the selected units and refuses on a boundary block exactly as before
(`list_cleanup_candidates` `:3414`, `listing_offers_rows_with_no_block` `:8360`,
`listing_refuses_blocked_boundary` `:6767`).

**What M015/M016 left behind.** The M015 proof-island certificate and the M016
`--partitioned` flag were removed before publication; the flag and the `islands`
axis never shipped. What carries forward is the certificate's load-bearing
remainder, now the default rule: byte-capability is still the sharp edge; the
environment snapshot and mismatch detector (`snapshot_output_env` `:841`,
`output_env_matches` `:852`) are still re-verified before every unit dispatch;
and the "from the Nth metadata call" race-injection idiom survives as the
module's core test mechanism. History (M015 parity proof, hostile controls) is
in the M015/M016 closure records; the computation, the flag, and the human/JSON
island sections are gone.

### What happens when the proof detects a mid-transaction change?

The candidate is skipped; the run continues to the next unit.

| Change | Line | Message |
| --- | --- | --- |
| Member set changed | `:3624-3629` | "workspace changed before cleanup; skipped: member set changed" |
| Package identity set changed | `:3632-3635` | "…Cargo package identity set changed" |
| Target redirected | `:3645` | "…target changed (was X, now Y)" |
| Build dir changed | `:3645-3646` | "…build-dir changed (was X, now Y)" |
| Group count changed | `:3652-3657` | "…physical output group set changed" |
| Ownership degraded | `:3662-3668` | "ownership changed before cleanup; skipped: output X is now Y" |
| Another workspace now overlaps | `:3682-3697` | "…another discovered workspace (W) now overlaps cleaned output P" |
| Another workspace's source inside the region | `:3702-3713` | "…source tree S of another discovered workspace (W) lies inside cleaned output C" |
| Covering root gone/type/symlink | `:3888-3910` → `:3560-3588` | "preflight changed: …" |
| Source became active | `:3762-3769` | "…source became active" |
| Output became active | `:3809-3814` | "…output became active" |
| Marker invalid | `read_cache_marker` | "Cargo CACHEDIR.TAG is not a regular file…" or "…cache marker signature…" A missing marker is not this row. |

Covered by `RaceRunner`-based tests: `race_target_replacement_skips_before_clean`
`:10268`, `race_covering_root_disappears_skips` `:10510`,
`race_output_becomes_recent_skips` `:10525`,
`race_source_becomes_recent_skips` `:10547`,
`race_marker_disappears_and_changes_skip` `:10741`,
`race_covering_becomes_symlink_skips_and_changes_classification` `:10772`.
The cross-workspace variants use `StagedCargo` instead:
`cross_workspace_overlap_race_into_target_skips_candidate` `:11889`,
`cross_workspace_overlap_race_into_distinct_build_skips_candidate` `:11929`,
`candidate_target_or_build_change_still_skips` `:12143`.
`BuildChangingRunner` covers the build-dir capability flip (Equal → Distinct) in
`simulation_parity_changed_build_dir_and_unsupported_capability_both_skip` `:10402`.
`MetadataMutationRunner` covers a workspace-root change, a newly added member,
and malformed metadata JSON from the second metadata call onward, in
`direct_metadata_refresh_detects_workspace_root_and_member_changes` `:10295`.

### Are two units sharing physical bytes prevented from racing?

**Yes, by construction rather than by locking.** Three independent mechanisms:

1. **Classification.** Two workspaces pointing at the same physical output produce
   one group with two owners, classified `Shared`, failing
   `unit_block_reason_roots:946` for every unit that touches it.
2. **Initial-graph decision.** Overlap present in the *initial* complete graph is
   decided conservatively from that graph alone, before any proof work —
   `initial_shared_overlap_is_decided_conservatively_without_proof` (`:12104`)
   asserts `proof_workspaces_refreshed == 0`, i.e. the gate blocks before the
   proof is even built. A shared pair cannot reach a spawn via either unit.
3. **Fresh re-check.** Proof step 7 (`:4907-4912`) re-derives the graph and
   re-checks that *no other* workspace overlaps the candidate's covering union in
   either direction, including symlink and unresolvable roots the graph cannot
   represent. The unit loop at `:1832` is strictly sequential — no unit spawns
   until the previous spawn has returned.

`PerPathFailRunner` (`:9183-9186`) tests a different property: that one unresolvable
manifest blocks a *sibling* workspace that is perfectly clean — the completeness
property of the third question, not a byte race. The byte-race property is
covered by `StagedCargo`'s multi-workspace fixtures (`cleanup.rs:12024`, `:11904-11906`, `:11944-11946`).

### Is deletion by `cargo clean`, by `std::fs::remove_dir_all`, or both?

**By `cargo clean` only.** Verified three ways: `grep -n 'remove_dir_all'
src/cleanup.rs` finds only four hits, all inside the test module (`:7866`,
`:8129`, `:9418`, `:9439`), and the module's own trailing comment `:3773`
says "direct deletion remains prohibited (no `remove_dir_all` in production)";
the only mutation path is the child process at `:3198-3205`; and ADR 001
`:135-167` requires "invokes Cargo rather than recursively deleting output…
Cargo-cleanme never deletes Cargo output trees directly."

**Can a direct filesystem removal bypass Cargo's bookkeeping? No — because there
is none.** Cargo's invariants (lock files, `CACHEDIR.TAG` handling, fingerprint
bookkeeping) stay consistent by construction, and the tool cannot accidentally
delete a `target/` tree Cargo believes is live. The cost is inheriting Cargo's
deletion semantics wholesale, including future changes to what `cargo clean`
removes — the intended trade (ADR 001 `:247`). The module does read the
filesystem (measures, reads `CACHEDIR.TAG` `:4174`, touches mtimes through
measurement) but never writes.

### Worst case if the process is killed mid-transaction

**No cleanup.rs operation is non-atomic in a way that can corrupt a workspace,
because cleanup.rs performs no mutation of its own.** The only mutation happens
inside the `cargo clean` child. Killed before the spawn: nothing happened.
Killed during `cargo clean`: the observable state is a partially emptied target
directory, which Cargo treats as a cache miss and rebuilds; no workspace *sources*
are damaged, because a source tree used as an output root is classified
`Uncertain` upstream and can never be a cleanup target
(`workspace.rs:1547-1555`; test `source_tree_as_output_root_is_never_cleaned` `:12488-12491`). Killed after the spawn but before `measure_union` (`:3300`): the
cleanup happened but no `after_bytes`/`observed_decrease` is reported —
under-reporting, never over-reporting.

The two variables that could redirect a child to the wrong directory are both
pinned: `--target-dir` (`:4004-4005`), `CARGO_TARGET_DIR` (`:331-334`),
`CARGO_BUILD_BUILD_DIR` (`:341-344`). `--locked` (`cleanup.rs:5294`) prevents a
lockfile update. I found no non-atomic window here that could leave a workspace
in an unintended state.

### Can a symlinked output root redirect a deletion outside the intended scope?

**Within one process, no. Across the proof→spawn window the race is real and the
code says so.**

| Site | Check |
| --- | --- |
| `validate_cleanup_root:2627-2645` | A clean ROOT must be absolute (`:2691-2696`) and a real, non-symlink directory (`:2701-2706`). |
| `covering_is_authorized_roots:836-841` | A symlink allowed root is `Err`. |
| `workspace.rs:1547-1555` | A symlink output root marks the whole workspace `Uncertain` upstream. |
| Proof `:3748` → `prove_covering_roots:3478-3506` | Every covering root re-checked with `symlink_metadata`; a symlink is "preflight changed: covering root became symlink". |
| Proof `:4818-4827` | Symlink/unresolvable *other* roots compared via `provable_output_paths` so they cannot be silently ignored. |
| `measure_union:3723-3741` | Post-clean measurement refuses a path that changed type or became a symlink (`:4203-4205`). |
| Pre-spawn `:1850-1854` | The covering-root proof is re-run at the last moment, immediately before the spawn. |

Tests: `symlink_allowed_root_rejected_and_shared_forbidden` `:8705`,
`symlink_build_identity_skips_entire_unit` `:11677`,
`cross_workspace_symlink_into_candidate_output_fails_closed` `:11961`,
`cross_workspace_symlinked_ancestor_into_candidate_output_fails_closed` `:12031`,
`race_covering_becomes_symlink_skips_and_changes_classification` `:10772`,
`prove_covering_roots_refuses_symlink_swap_with_change_code` `:8938`. The
honest limit is `:1821-1823`: between the symlink check and the child's own
`open()` there is a window, minimized rather than eliminated. Closing it entirely
would require `cargo clean` to re-verify, outside this design.

### Does cleanup ever delete anything outside a workspace's own `target/`?

**No, and the code is stricter than the ADR's framing.** ADR 001 `:88-89` defines
`PrivateBounded` relative to "authorized cleanup boundaries". The implementation
is narrower: `workspace.rs:1709-1715` requires every covering root to be **strictly
below the workspace root**, disjoint from every member source root, with every
universe root represented in the graph. Anything outside the workspace root is
`ExternalUnproven` (`workspace.rs:1722`). An idle one is cleanable when it is a
real artifact directory with Cargo's cache marker and it does not contain a
source tree (§5).

Two secondary facts: the *invocation* is still
`cargo clean --manifest-path <workspace root>`, so what Cargo removes is whatever
Cargo believes belongs to that workspace — the module's job is to ensure that
belief is safe, which it does by proving the union before the spawn and freezing
the target via two independent mechanisms. And `build` output is a distinct root
from `target` inside the same unit (`:3924-3925`), covered by the same
workspace-root rule, with the union deduplicated so an equal build==target counts
once (`equal_and_nested_target_build_are_one_unit_and_one_invocation` `:11847`).

### Is the exit-code behaviour correct?

`main.rs:966-983` returns `1` if `report.failed > 0 || report.scope_blocked.is_some() || !unproven.is_empty() || held`, where `held` covers `report.roots_blocked > 0` and any result row whose reason is `SkippedRootBlocked` or `SkippedOutputClaim`.
`report.failed` is incremented only at `:2253` (spawn error) and `:1887-1889` (non-zero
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

**Numbers (verified by grep):** 158 `#[test]` functions; the test module opens at
`:5546` (`#[cfg(test)]` at 5545), so production is everything outside
every `#[cfg(test)]` scope — 5540 lines — and the test module runs 5546–14289
(8744 lines, 61% of the file). One earlier item is test-only but is *not* the
module: the `#[cfg(test)]` helper `runtime_clean_capabilities` at 5364–5367.
No fixture
files are needed: workspaces are built on disk and mtimes backdated so recency
gates run without sleeping.

### Grouped by invariant protected

| Group | Tests (line) |
| --- | --- |
| Authorization cannot promote Uncertain | `idle_external_and_shared_are_authorized_and_uncertain_is_not`; `private_bounded_inside_workspace_is_authorized` `:8587`; `external_unproven_outside_root_never_authorized_by_allowed_root` `:8641`; `symlink_allowed_root_rejected_and_shared_forbidden` `:8704`; `external_outside_root_allowed_via_configured_root` `:9890`; `missing_and_file_allowed_roots_authorize_nothing_but_are_not_fatal` `:9002`; `authorization_infrastructure_failure_scope_blocks_instead_of_per_unit_skip` `:13037-13041`; `external_unproven_skip_code_names_ownership_not_authorization` `:7211`; `ownership_degraded_code_matches_scan_time_vocabulary` `:13140-13141`; `covering_inspect_failure_maps_permission_denied_to_uncertain` `:13124-13125` |
| Ownership gating / unit gate | `gate_blocks_mixed_class_units_in_every_combination` `:9953`; `private_target_with_external_unproven_build_skips_entire_unit` `:11540`; `private_target_with_shared_build_skips_entire_unit` `:11576`; `external_unproven_target_with_private_build_skips_entire_unit` `:11607`; `uncertain_build_identity_skips_entire_unit` `:11635`; `symlink_build_identity_skips_entire_unit` `:11676`; `gate_blocks_unmeasured_and_unmapped_unit_members` `:11816`; `distinct_private_target_and_build_is_one_cleanable_unit` `:11448`; `equal_and_nested_target_build_are_one_unit_and_one_invocation` `:11846` |
| Proof universe completeness | `universe_workspace_that_cannot_reresolve_fails_closed` `:12057`; `cross_workspace_symlink_into_candidate_output_fails_closed` `:11960`; `cross_workspace_unresolvable_root_into_candidate_output_fails_closed` `:11992`; `cross_workspace_symlinked_ancestor_into_candidate_output_fails_closed` `:12030`; `combined_roots_classify_cross_root_output_as_shared_in_every_mode` `:12746`; `scope_note_in_second_root_does_not_block_first_root` `:12797`; `refused_empty_manifest_is_reported_without_blocking_scope` `:9181`; `proof_fails_closed_when_a_member_source_no_longer_resolves` `:8961` |
| Pre-spawn / proof refresh | `revalidation_detects_changed_target_and_skips` `:9076`; `direct_metadata_refresh_detects_workspace_root_and_member_changes` `:10294`; `initial_shared_overlap_is_decided_conservatively_without_proof` `:12103`; `candidate_target_or_build_change_still_skips` `:12142`; `missing_marker_skips_instead_of_failing` `:9953`; `race_marker_disappears_and_changes_skip` `:10740`; `race_covering_root_disappears_skips` `:10509`; `race_covering_becomes_symlink_skips_and_changes_classification` `:10771`; `fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean` `:10564`; `fresh_source_and_output_age_policy_rejects_before_any_cargo_clean` `:10614`; `race_output_becomes_recent_skips` `:10524`; `race_source_becomes_recent_skips` `:10546`; `race_target_replacement_skips_before_clean` `:10267`; `new_manifest_after_proof_blocks_remaining_scope` `:13245-13247`; `prove_covering_roots_refuses_symlink_swap_with_change_code` `:8937`; `missing_output_identity_pair_compares_equal_not_unproven` `:5727` |
| Coverage exclusion (M018) | `a_unit_under_an_unproven_root_is_reported_as_incomplete_coverage` `:6645`; `a_shared_output_with_an_unproven_root_stays_shared_and_is_not_cleaned` `:5342`; `the_coverage_exclusion_removes_candidates_and_names_the_cause` `:6761` |
| Selection policy | `profile_selector_capability_is_bounded_to_qualified_runtime_versions` `:6114`; `package_specs_require_one_authoritative_workspace_identity` `:6131`; `package_selector_with_valid_workspace_index_evaluates_spec` `:13169-13178`; `excluded_workspace_still_makes_nonexcluded_shared_output_non_cleanable` `:10667`; `simulation_parity_changed_build_dir_and_unsupported_capability_both_skip` `:10401`; `policy_dispositions_have_stable_json_names` `:6063`; `ancestry_selection_matches_in_both_directions` `:5654`; `roots_selection_matches_exactly` `:5694`; `outside_selection_is_reported_rather_than_silently_dropped` `:5707` |
| Mode semantics / parity | `preview_is_default_and_simulate_invokes_no_clean` `:6962`; `simulation_candidate_set_matches_execute_preflight` `:8437`; `simulation_parity_missing_and_invalid_markers_both_skip` `:10013`; `simulation_parity_valid_private_reaches_cleanable_with_zero_clean_calls` `:10058`; `simulation_parity_recent_source_and_output_both_skip` `:10107`; `combined_private_roots_keep_preview_simulate_execute_parity` `:12707`; `combined_roots_share_one_ownership_proof_and_simulation_never_cleans` `:12673`; `cli_modes_map_to_preview_simulate_execute` `:6033` |
| Concurrency / cost | `proof_refresh_parallelism_is_bounded_and_results_stay_deterministic` `:12864`; `sequential_and_parallel_refreshes_produce_the_same_workspace_graph_and_disposition` `:12959`; `final_proof_cost_is_linear_in_the_number_of_workspaces` `:12544-12546` |
| Accounting / reporting | `execution_reports_observed_decrease_deduped` `:8826`; `final_report_lists_all_groups_and_deduped_total` `:9494`; `union_accounting_counts_each_output_root_once` `:12163`; `post_clean_disappearing_sibling_is_measured_normally` `:12201`; `post_clean_measurement_uncertainty_fabricates_no_decrease` `:12222`; `stats_account_for_final_ownership_universe_proof_work` `:12635`; `cleanup_progress_is_determinate_through_observer_path` `:10808`; `scan_analysis_total_is_determinate_through_real_path` `:10843`; `blocked_scope_render_lists_unresolved_participants_with_workspace_hint` `:7089`; `blocked_scope_render_bounds_unresolved_participant_listing` `:7154`; `one_invocation_one_result_progress_total_and_no_sibling_row` `:11500` |
| Real Cargo integration | `real_temp_project_preview_and_execute_with_redirected_target` `:9546`; `real_cargo_package_selector_preserves_sibling_workspace_artifacts` `:9739`; `multi_member_private_workspace_can_be_cleaned` `:9864` |
| Selector composition (host-independent) | `a_selector_reaches_the_cargo_command_line` `:13387`; `profile_selector_capability_is_bounded_to_qualified_runtime_versions` `:6115` |
| Root validation / frozen env | `clean_requires_absolute_root` `:8849`; `frozen_env_sets_target_and_build_dir` `:8785`; `frozen_env_pins_the_build_directory_so_an_inherited_redirect_cannot_apply` `:12609-12611`; `collapse_roots_fails_closed_when_a_root_no_longer_resolves` `:8892`; `violated_admission_premise_blocks_with_zero_cargo_spawns` `:9099`; `cleanup_root_symlink_with_trailing_slash_is_refused` `:8867` (`#[cfg(unix)]`) |
| Misc | `cleanup_reason_codes_have_stable_contract_names` `:6084`; `source_tree_as_output_root_is_never_cleaned` `:12488-12491`; `another_workspaces_source_tree_inside_the_cleaned_region_is_never_cleaned` `:12247`; `proof_failures_distinguish_a_change_from_an_unproven_ownership` `:12582`; `cross_workspace_overlap_race_into_target_skips_candidate` `:11889`; `cross_workspace_overlap_race_into_distinct_build_skips_candidate` `:11929` |
| Scoped proof default (M017 / ADR 007) | `scope_note_does_not_block_in_boundary_execute` `:7476`; `simulate_and_preview_predict_without_spawning_or_blocking` `:7629`; `out_of_anchor_poison_does_not_block_anchor` `:7574`; `refused_passenger_rides_along_without_blocking` `:7666`; `redirected_outputs_skip_both_sides_without_blocking` `:7723`; `nested_outputs_skip_at_unit_gate_with_zero_spawns` `:7935`; `metadata_failure_blocks_boundary_with_zero_spawns` `:6364`; `symlinked_output_produces_no_unit_while_sibling_cleans` `:8043`; `mid_run_growth_blocks_remaining_scope_with_reported_note` `:8097`; `proof_refuses_where_stale_universe_would_proceed` `:8145`; `passenger_host_never_cleans_alone_after_redirect` `:8181`; `environment_change_blocks_remaining_units` `:8247` + `environment_change_probe` `:8272`; `listing_offers_rows_with_no_block` `:8360`; `listing_refuses_blocked_boundary` `:6267-6277`; `empty_proof_universe_blocks_listing` `:6884`; `unresolved_scope_note_is_reported_without_blocking_any_mode` `:7007`; `the_candidate_listing_is_the_engines_own_unit_set` `:6266`; `the_listing_never_spawns_a_clean` `:6850`; `a_candidate_row_states_when_it_cannot_be_cleaned` `:6920`; `blocked_listing_detail_names_participants_and_hints_workspace_membership` `:5585`; `mid_run_manifest_growth_blocks_remaining_scope` `:7275`; `universe_stability_predicate_detects_growth_that_naive_stub_misses` `:7246`; `build_dir_move_detected_by_full_env_check_but_missed_by_target_only_naive` `:7205` |

### What each fake runner exists to catch

The highest-value mapping in the module: each runner is a purpose-built
counterexample generator.

| Fake | Mechanism | Unique failure mode it catches |
| --- | --- | --- |
| `FakeCleanupRunner` `:5774` | Synthetic `locate-project`/`metadata` JSON; deletes `artifact.bin` on non-dry-run cleans; `unresolved_manifest` fails one manifest. | The baseline: that a real clean changes the filesystem and the reported decrease matches. The only fake making post-clean measurement non-trivial. `unresolved_manifest` drives the scope-block path. |
| `ChangingTargetRunner` `:9036-9040` | First `metadata` returns the base target; **every later** one a different `target_directory`. | A target redirected by Cargo's *own resolution* between scan and proof — the TOCTOU failure at the module's heart, caught by a proof that trusted the scan's cached `OutputSet`. |
| `RaceRunner` `:10154` | Arbitrary mutation closure on the **second and later** `metadata` calls — precisely the scan→proof window. Optional `second_target`/`second_build`. | Filesystem changes landing *between* two different Cargo invocations. The general race injector: covering-root deletion (`cleanup.rs:10625`), mtime bump to now (`cleanup.rs:10640`, `cleanup.rs:10662`), marker removal or content change (`cleanup.rs:10856`), covering root replaced by a symlink (`cleanup.rs:10887`), target replacement (`cleanup.rs:10324`). |
| `PerPathFailRunner` `:9183` | `locate-project` fails for any manifest path containing `"bad"`; everything else resolves cleanly. | **Partial resolution** — the dangerous shape is one unresolvable manifest plus one perfectly cleanable workspace, and the temptation to clean the cleanable one. Asserts `unresolved_ownership == 1`, `results.is_empty()`, and a `scope_blocked` render. The direct test of §9's incomplete-universe answer. |
| `BuildChangingRunner` `:10414` | `build_directory` starts equal to `target_directory`, becomes distinct on later `metadata` calls. Explicitly does *not* consume a metadata call for `clean`. | A build-dir capability flip (`Equal` → `Distinct`) mid-transaction, where the *shape* of the affected output changes rather than its location. Also guards a subtle fake bug: a fake counting a `clean` as a `metadata` call would corrupt the call-index arithmetic. |
| `StagedCargo` `:10920` | Multi-workspace Cargo; `stage(index, from_call, target, build)` changes output from the Nth `metadata` onward; `fail_metadata_from`; `on_clean` hook mutates the filesystem *during* the clean; `removes_on_clean`; `dry_run_calls()` separates preview from real clean. | The general N-workspace instrument. Cross-workspace contamination (one workspace's change affecting another's proof), per-workspace metadata failure at a chosen call index, and mutation *between* proof and spawn. The `on_clean` hook is what makes the post-spawn window testable at all. |
| `ParallelProbeRunner` `:11212-11215` | Wraps `StagedCargo` with an active/peak counter and a 4 ms sleep on `metadata`. | **Unbounded parallelism** — if the pool were unbounded or mis-chunked, `peak` would exceed `PROOF_REFRESH_CONCURRENCY_CAP`. Also asserts the peak equals what is reported in `counters`, i.e. that the *meter* is honest, not just bounded. The sleep is what makes `peak >= 2` non-flaky. |
| `MetadataMutationRunner` `:11251` | Wraps `StagedCargo`; from the **second** `metadata` call onward mutates the returned JSON: change `workspace_root`, append a member to `packages`+`workspace_members` (also writing a real manifest file), or emit non-JSON. | The three ways a workspace's *identity* changes without its paths changing: root moved, membership grew, Cargo's own output unparseable. A proof comparing only paths, or trusting cached JSON, misses all three. |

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
appears eight times — `:6177-6183`, `:6361`, `:6501`, `:6568`, `:8130`, `:8891`,
`:9164`, `:9238` — all on symlink-manipulating tests, which is right since
creating a symlink and asserting `symlink_metadata(...).file_type().is_symlink()`
are the platform-sensitive operations. The three real-Cargo tests (`:7436`,
`:7095`, `:8185`) carry **no platform guard** and depend on the host Cargo
supporting the flags cleanup passes.

### Honest gaps

1. **The positive `allowed_output_roots` path is unverified end to end.** The
   only test supplying a non-empty `allowed_output_roots` for a group that passes
   the ownership filter is `external_outside_root_allowed_via_configured_root`
   (`:7932-7933`) — and it asserts the group is **skipped**. No test shows a
   `PrivateBounded` group with covering roots outside every clean root becoming
   `Cleaned` once an allowed root is configured. Given `config.toml:37-38` calls
   the field "operationally redundant" this is consistent, but it leaves the
   positive branch of `:984-989` unverified while `:1052-1059` advertises the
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
   is rendered in the human report (`:641-646`) but has no field in `CleanupV1`
   (§9). A JSON consumer cannot distinguish "the boundary is clean" from "the
   system is clean".

**The installer-fixture question.** [The overview](overview.md) §11 records the project's
recurring lesson — "a green test proves only that its own premises hold" — and
`check-fixture-portability.py`'s docstring
(`scripts/check-fixture-portability.py:39-47`) names the same failure: whether
"a substituted tool is actually the one the subject resolves" and whether
"a case's pass condition proves the intended branch" are both *not* checked
statically. Does that risk exist here? **Partly, in a narrower form.**

- The *class* of risk is present in the real-Cargo tests. A test like `:7436`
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
  (`:4512-4515`), which tests the version parser in isolation rather than the host
  version. Treat the three real-Cargo tests as environment-dependent and confirm
  they are not silently short-circuiting on the CI lanes.

---

## 11. Review checklist

1. **Any change reaching `:2024-2035` must have a live `proof` from `:2907`.**
   Nothing may read `unit.*` for a mutation decision afterwards; the spawn-arm
   `CleanResult` literals should cite `proof.*` exclusively.
2. **`covering_is_authorized_roots` (`cleanup.rs:1447-1455`) delegates to `admits`.**
   The class check must stay first: `admits` rejects a non-cleanable class
   (`cleanup.rs:1513`), admits a non-`PrivateBounded` class (`cleanup.rs:1516`),
   and only then resolves and checks the roots (`cleanup.rs:1519`, `cleanup.rs:1521-1538`).
3. **`unit_block_reason_roots_with` keeps that order**: the class check
   (`cleanup.rs:1716`) precedes `authorization.admits` (`cleanup.rs:1726`). One
   `cargo clean` touches every group — the C003 unit invariant.
4. **Error strings feed the machine contract only at the refresh boundary.**
   `proof_skip_code` (`:3590`) classifies pass-through Cargo/discovery strings
   by substring; proof gates themselves carry explicit codes
   (`ProofFailure::new`), so rewording a `format!` in
   `final_cleanup_proof_roots` cannot reclassify a `CleanupReasonCode`. When
   touching the refresh boundary or the "changed identity"/"vanished" cases,
   check `:2615-2617`.
5. **A new `CleanupReasonCode` or `PolicyDisposition` variant must be added to
   its contract test** (`:4709`, `:3883`) *and* to `output.rs:189` / `:267-278`.
   Four reason codes and one disposition are currently missing from their tests.
6. **The universe is shared, so a `ProofUniverse` failure is a run-wide scope
   block, not a unit failure.** Touching `hoisted.get()` (`:2016`) or the
   `get_or_insert_with` at `:2884` flips §9's answer from a whole-run
   block to per-unit skips.
7. **`refresh_candidate` is the difference between production and the public
   wrappers.** `:2033` passes `true`; `:1873` and `:1873` pass `false` (via
   `final_cleanup_proof`; `execute_pre_spawn_decision` delegates through it). A
   refactor unifying the call sites must not drop the per-candidate
   re-resolution.
8. **`cargo --version` is a real spawn at `:4075`, outside the proof**, gated on
   `selector.is_some()` (`:1674-1678`). Any new runtime probe should follow the
   same gating so a zero-selector run keeps its spawn count at
   locate+metadata only.
9. **`min_reclaimable_bytes` is checked twice on different numbers** — scan bytes
   at `:1940`, fresh proof bytes at `:1727`. Removing the second check would let a
   unit that *shrank* between scan and spawn pass a size policy.
   `fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean` (`:10565`)
   covers exactly this.
10. **`frozen_env` (`:5170`) is the only thing between an inherited
    `CARGO_BUILD_BUILD_DIR` and a silent redirect.** Both refusal branches
    (`:3944-3951`, `:3645`) are load-bearing; covered by
    `frozen_env_sets_target_and_build_dir` (`:8785`) and the M5/M9 test
    (`:9629`). Likewise `--offline --locked` (`:3656-3660`) are unconditional
    and must not become conditional; a networked cleanup path is a behaviour
    change, not a fix.
11. **Post-clean measurement failure must not fabricate bytes.** The `Err` branch
    at `:2318-2337` sets `after_bytes: None`, increments `diagnostics`, and keeps
    `outcome: Cleaned` with `MeasurementFailed`. Guarded by
    `post_clean_measurement_uncertainty_fabricates_no_decrease` (`:12222`).
12. **Adding a filesystem deletion to this module would be a contract-level
    regression.** There is none in production (`:5545`) and ADR 001
    `:135-167` forbids it. Any `fs::remove_*` in cleanup.rs production code
    should fail review outright.
13. **The parallelism cap (`:3105-3108`) and the meter's honesty.** If
    `ProofRefreshMeter` stops counting, `proof_metadata_peak_concurrency` becomes
    a fiction while the refresh still works.
    `proof_refresh_parallelism_is_bounded_and_results_stay_deterministic` (`:12864`)
    asserts meter-equals-reported.
14. **Determinism under parallel refresh is load-bearing for report ordering.**
    The refresh sorts by root; `render()` re-sorts by size then path.
    `sequential_and_parallel_refreshes_produce_the_same_workspace_graph_and_disposition`
    (`:11015`) keeps both honest.
15. **`config.toml:37-38`'s "operationally redundant" claim should be revisited.**
    It holds because `PrivateBounded` requires covering roots below the
    *workspace* root (`workspace.rs:1547-1555`), but the positive
    `allowed_output_roots` branch (`cleanup.rs:1530-1536`) and its advertised remediation
    (`:1013-1020`) have no end-to-end test. Add one or soften the comment.
16. **The public wrappers with no production caller are a growing dead-code
    surface** — `clean` `:1785`, `is_authorized` `:1416`,
    `covering_is_authorized` `:1433`, `unit_block_reason` `:1675`, plus
    `final_cleanup_proof` `:4462` and `execute_pre_spawn_decision` `:5150`. Each
    is a place where a future edit can diverge from the live path with no compile
    error. Mark them clearly as test/consumer surface or delete them.
17. **The ADR 007 boundary rule has three homes that must not drift:**
    `split_unresolved_for_boundary` (`:3675`), `unbounded_blocking_count`
    (`:3736`), and `boundary_discovery_diagnostic_count` (`:3748`). A finite
    claim is `classify_output_claims` (`:379-381`); a Full-cleanup root block is
    `attribute_learned_root_blocks` (`:452-453`). The engine and the interactive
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
    ownership classification (`:1791-1801`), and it can only remove. A refactor
    that applies it earlier — to the roots, or to discovery — is the ADR 006
    defect: an out-of-scope workspace that shares an output root would become
    invisible, and its bytes would be promoted from `Shared` to `PrivateBounded`.
    The reason code it produces (`SkippedIncompleteCoverage`, `:667`) is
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
