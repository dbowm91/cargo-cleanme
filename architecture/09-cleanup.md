# Cleanup — authorization, ownership proof, and the three modes

> Component deep dive · part of the [architecture overview](overview.md)

Module under review: `src/cleanup.rs`, 14622 lines (5839 production, 8783 lines
of test code, 155 `#[test]` functions). It is the largest module in the crate
and the densest concentration of safety logic. Every other module decides *what
to look at*; this one decides *what may be destroyed*, proves the decision
still holds, and only then acts.

---

## 1. Responsibility

`cleanup.rs` owns the entire destructive path: mode selection semantics
(`CleanMode` `:36`, mapped by `cli::clean_mode` at `cli.rs:423`), the
authorization gate (`covering_is_authorized_roots` `:1586`), the unit-wide
destructive gate (`unit_block_reason_roots` `:1849`), the final ownership proof
(`final_cleanup_proof_roots` `:5200`), the frozen Cargo invocation
(`frozen_env` `:5452`, `clean_args` `:4293`), the spawn itself (`:4069-4092`),
post-clean accounting (`measure_union` `:5838`), and the human report
(`CleanReport::render` `:674`).

It explicitly does **not** own:

- **Activity measurement.** `traverse::workspace_member_activity`
  `traverse.rs:469`, `traverse::measure_single_target` `traverse.rs:412`. This
  module consumes timestamps; it never turns them into eligibility. See
  [Traverse](08-traverse.md).
- **Grouping and classification.** Every physical-group decision is delegated to
  `workspace.rs`: `resolve_workspaces_with_coverage` `workspace.rs:953`,
  `build_groups` `workspace.rs:2056`, `analyze_groups_detailed`
  `workspace.rs:2571`, `build_cleanup_units` `workspace.rs:2774`,
  `refresh_workspace_from_root_manifest` `workspace.rs:53`,
  `map_workspace_groups` `workspace.rs:2665`, `outermost` `workspace.rs:1762`,
  `workspace_member_roots` `workspace.rs:2115`.
- **Manifest discovery** — `discovery::discover_manifests`, called at `:1682`,
  `:2043`, and `:3136`.
- **JSON rendering** — `output::cleanup` `output.rs:180` maps `CleanReport` to
  `CleanupV1` `output.rs:49`.
- **Progress presentation** — emits `ProgressObserver` events
  (`progress.rs:39`).

Actual crate imports (`cleanup.rs:15-21`): `discovery`, `domain::*`,
`error::AppError`, `progress::{ProgressObserver, ScanPhase}`, `traverse`,
`workspace::{self, CargoRunner}`. Additional fully-qualified uses:
`crate::report::format_bytes` (`:810`, `:907`, `:916`, `:1024`, `:1032`, `:1037-1039`),
`crate::domain::{EffectiveScanPolicy, ScanScope, DiscoveryFilters, elapsed_nanos}`
(`:1726-1729`, `:1765`, `:2309-2312`, `:3080-3083`, `:3612`, `:3636`),
`crate::progress::NoopObserver` (`:1524`, `:2316`, `:3380`, `:3477`, `:3512`).
Line `:1013` re-exports
`workspace::{ProcessOutput, SystemCargoRunner}` so tests can inject I/O through
this module's own seam.

**The "one-way edge" is test-only.** `workspace.rs:4896` and `workspace.rs:5175`
call `crate::cleanup::covering_is_authorized`, but both lines sit inside
`workspace.rs`'s own `#[cfg(test)] mod tests`, which begins at
`workspace.rs:2226`. There is no production edge from `workspace.rs` into
`cleanup.rs`.

**Test-only back edges.** `cleanup.rs` reaches back into `cli`, `domain`,
`output`, `policy`, and `progress` — but only from the `#[cfg(test)]` module
that begins at `cleanup.rs:4354`: `crate::cli::clean_mode` (`:4653`, `:4658`,
`:4425`, `:4425`), `crate::domain::OutputRootKind` (`:4425`),
`crate::output::cleanup` (`:6004`, `:6169`),
`crate::policy::{AutomaticOmission, recheck_admission_premise}` (`:7304`,
`:7327`, `:7352`), `crate::progress::{ScanPhase, TestObserver}` (`:8715`,
`:8750`, `:9283`), `crate::progress::NoopObserver` (`:4228`). None of these are
production dependencies of the module, and none should be read as an import
edge.

---

## 2. Public surface

### Modes, outcomes, reporting

| Item | Signature (line) | Contract |
| --- | --- | --- |
| `CleanMode` | `enum { Execute, Simulate, CargoPreview }` `:36` | Which semantics to run. **No `Preview` variant and no `#[default]`** — the doc comment at `:36-46` says "every cleanup entry point states its mode explicitly". |
| `CleanMode::as_str` | `-> &'static str` `:59` | `"preview"`/`"simulate"`/`"execute"`; JSON `mode` field. Note `CargoPreview.as_str()` is `"preview"`: the machine label is stable, the variant name is not. |
| `CleanOutcome` | `enum { Previewed, Simulated, Cleaned, Skipped, Failed }` `:314` | Per-unit terminal state. |
| `CleanOutcome::as_str` | `-> &'static str` `:59` | `"previewed"`/`"simulated"`/`"cleaned"`/`"skipped"`/`"failed"`. Comment `:325-756`: the JSON contract must not depend on `Debug`. |
| `CleanResult` | `struct` `:337-419` | One row per workspace CleanupUnit: `display_path`, `workspace_roots`, `output_roots` (the dedup covering union one invocation can affect), `ownership`, `outcome`, `policy_disposition`, `reason_code`, `before_bytes`, `after_bytes`, `observed_decrease`, `detail`. |
| `CleanReport` | `struct` `:581-619` | Run-level result; field table in §8. |
| `CleanReport::render` | `-> String` `:712` | Human projection. On `scope_blocked` emits the block message, then — only for `OwnershipUnproven` with retained participants — a bounded listing (at most 5 `unresolved [stage] manifest: reason` rows plus an overflow line, `append_unresolved_listing` `:1042`) with a `[workspace]`-detach hint for the believes-in-workspace class. |
| `CleanupReasonCode` | 21-variant `enum` `:347` | The machine-facing reason vocabulary, tabled below. |
| `CleanupReasonCode::as_str` | `-> &'static str` `:2317` | Stable snake_case, consumed at `output.rs:195`. |
| `ProofFailure` | `struct { code, detail }` `:383` | A failed final proof. |
| `ProofFailure::new` | constructor `:408` | Proof gates assign an explicit code at the failure site; new gates must use this. |
| `From<String>` / `From<&str>` | `:427` / `:441` | Legacy fallback retained for external callers only. It derives `code` via `proof_skip_code`. Proof gates must not rely on it. |
| `PolicyDisposition` | 6-variant `enum` `:291` | `#[serde(rename_all="snake_case")]`; mapped at `output.rs:277-288`. |
| `ScopeBlockReason` | 2-variant `enum` `:468-482` | `IncompleteDiscovery` or `OwnershipUnproven`; the only whole-scope reason taxonomy in the crate (`:474-480`). `as_str` `:50`. |
| `ScopeBlock` | `struct { reason, message }` `:516` | A typed whole-scope block plus the prose a human reads; `new` `:898`. |

Every `CleanupReasonCode` variant and wire name (`:347-387`):

| Variant | `as_str()` | Meaning |
| --- | --- | --- |
| `Previewed` | `previewed` | `cargo clean --dry-run` succeeded. |
| `Simulated` | `simulated` | Full proof passed; no `cargo clean` invoked. |
| `Cleaned` | `cleaned` | Real `cargo clean` succeeded; post-clean union measured. |
| `BelowMinimumSize` | `below_minimum_size` | Rejected by `min_reclaimable_bytes`. |
| `TooRecentForPolicy` | `too_recent_for_policy` | Rejected by `min_inactive_seconds`, or the required timestamp was unavailable (`:649-660`). |
| `NotIncluded` | `not_included` | Workspace root failed the `include` globs (`:650`). |
| `Excluded` | `excluded` | Workspace root matched `exclude` globs (`:651`). |
| `SkippedActive` | `skipped_active` | Source or output became/recent active. |
| `SkippedShared` | `skipped_shared` | A group in the unit is `Shared`. |
| `SkippedUncertain` | `skipped_uncertain` | `Uncertain` group, or an output root with unprovable physical identity (`:432`). |
| `SkippedUnauthorized` | `skipped_unauthorized` | Private unit outside the authorized boundary, or the gate fell through with no specific cause (`:433`). An `ExternalUnproven` group reports `SkippedOwnershipUnproven`, not this. |
| `SkippedMarkerInvalid` | `skipped_marker_invalid` | Missing/malformed/unsigned `CACHEDIR.TAG`. |
| `SkippedChangedBeforeCleanup` | `skipped_changed_before_cleanup` | The workspace demonstrably changed between scan and delete. |
| `SkippedOwnershipUnproven` | `skipped_ownership_unproven` | Ownership could not be re-proven *at all* — Cargo refused, discovery incomplete, manifest did not re-resolve. Doc comment `:436-439` insists this is distinct from a real change. |
| `SkippedSafety` | `skipped_safety` | Fail-fast skip that is not active/uncertain, and the `proof_skip_code` catch-all (`:2808`). |
| `SkippedOutsideSelection` | `skipped_outside_selection` | The unit was discovered, resolved, sized and proven, but the operator's selection removed it (M014 anchor, or an interactive selection). Emitted at `:438`. Deliberately not an ownership or safety code. |
| `CargoFailed` | `cargo_failed` | Spawn error (`:440`) or non-zero exit (`:440`). |
| `MeasurementFailed` | `measurement_failed` | Cargo succeeded, post-clean union unmeasurable; outcome stays `Cleaned`, no bytes fabricated (`:310-319`). |
| `SelectorUnsupported` | `selector_unsupported` | Runtime Cargo lacks the selector (`:442`, `:442`), or selector-scoped bytes make a min-size policy unevaluable (`:442`). |
| `SelectorInvalid` | `selector_invalid` | `--package` spec unknown or ambiguous here (`:443-462`). |

**Verified gap:** `cleanup_reason_codes_have_stable_contract_names`
(`:6496-6524`) asserts 16 of 20 wire names — omitting `SkippedOwnershipUnproven`,
`SkippedOutsideSelection`, `SelectorUnsupported`, `SelectorInvalid`. None of
the four is covered anywhere else in the module's own tests.
`policy_dispositions_have_stable_json_names` (`:6476-6493`) covers 5 of 6
variants, omitting `SelectorEstimateUnavailable` (emitted as
`"selector_estimate_unavailable"` at `output.rs:285`).

### Policy, selection, runner seams, proof, authorization, entry points

| Item | Signature (line) | Contract |
| --- | --- | --- |
| `CleanupPolicy` | `struct { min_reclaimable_bytes: u64, min_inactive_seconds: Option<u64>, include: Vec<String>, exclude: Vec<String> }` `:603-689` | `Default` ⇒ no filtering. §8. |
| `CleanupSelector` | `enum { Profile(String), Package(String) }` `:102` | Narrows a unit's clean. |
| `CleanupSelector::kind` / `::value` | `-> &'static str` `:589` / `-> &str` `:589` | `"profile"`/`"package"`; the user spec. |
| `CleanupSelection` | `enum { All, WorkingDirectory, Ancestry(PathBuf), Roots(Vec<PathBuf>) }` `:85` | Which resolved units are candidates. `admits` `:140`, `resolved` `:184`, `describe` `:235`. §8. |
| `CleanupRunner` | `pub trait CleanupRunner: Sync` `:1089` | The spawn seam: `run` `:1476`, `run_with_env` `:1477-1482`. |
| `SystemCleanupRunner` | `pub struct SystemCleanupRunner;` `:1099` | Real impl; also `impl CargoRunner` `:1099` so one value serves resolution too. |
| `WorkspaceCleanupAdapter` | private `:3121` | Adapts `&dyn CleanupRunner` to `&dyn CargoRunner`. |
| `ProofRefreshMeter` | private `:3324` | Measures concurrent `cargo metadata` activity. |
| `ExecutionProof` | `struct` `:3155` | Frozen pre-spawn state of one unit; 12 fields, §6. |
| `ProofUniverse` | private `:3404` | One hoisted re-resolution of the complete universe. |
| `final_cleanup_proof` | `pub fn (unit, universe, clean_root, allowed_output_roots, runner, recency_seconds, counters) -> Result<ExecutionProof, ProofFailure>` `:3668` | Single-root wrapper, `refresh_candidate=false`. **No production caller** — §7. |
| `execute_pre_spawn_decision` | `pub fn (unit, universe, clean_root, allowed_output_roots, runner, recency_seconds) -> Result<ExecutionProof, ProofFailure>` `:4182` | Same gate set with throwaway counters. **No caller at all** — §7. |
| `is_authorized` | `pub fn (group: &workspace::RawGroup, clean_root: &Path, allowed_roots: &[PathBuf]) -> Result<bool, String>` `:1117` | Wrapper. **Test-only callers** (`:1117`, `:1117`, `:1117`). |
| `covering_is_authorized` | `pub fn (ownership, covering: &[PathBuf], clean_root: &Path, allowed_roots: &[PathBuf]) -> Result<bool, String>` `:1180` | Single-root wrapper. **Test-only** (`workspace.rs:4460`, `workspace.rs:4546`). |
| `covering_is_authorized_roots` | `pub fn (ownership, covering, clean_roots: &[PathBuf], allowed_roots) -> Result<bool, String>` `:1194` | The real gate. Production callers `:1155` and `:1155`. |
| `ownership_skip_detail` | `pub fn (ownership: OutputOwnershipClass) -> String` `:1362` | The "why wasn't this cleaned" sentence. |
| `unit_block_reason` | `pub fn (unit: &workspace::CleanupUnit, clean_root: &Path, allowed_output_roots: &[PathBuf]) -> Result<(), String>` `:1272` | Single-root wrapper. **Test-only** (`:1272`, `:1272`, `:1272`). |
| `list_cleanup_candidates` | `pub fn (roots, recency_seconds, mode, runner, observer, selection) -> Result<CandidateListing, AppError>` `:2679` | The interactive listing. Runs the *same* `discover_and_resolve_universe` pipeline, spawns `cargo metadata` and never `cargo clean`. |
| `CleanupCandidate` | `struct` `:2551` | One offered row; `provably_private` `:3514-3516`. |

Production uses the private multi-root variants `unit_block_reason_roots`
(`:1849`, `:1208`) and `covering_is_authorized_roots` (`:1586`, `:1155`). The
public single-root wrappers are test/consumer surface and carry no production
weight.

**Entry-point delegation chain.**

```text
clean_with_roots_policy_selector   :1108   ← run_engine_guarded (main.rs:845) calls the guarded form
  └─ clean_with_roots_policy_selector_guarded :1288   (premise = None, selection = All for the unguarded path)
  └─ clean_with_roots_policy       :1086   (selector = None)
       └─ clean_with_roots         :1066   (policy = CleanupPolicy::default())
            └─ clean_with          :1047   (roots = [root])
                 └─ clean          :1030   (SystemCleanupRunner + NoopObserver)
```

Each layer supplies only the defaults its caller omitted. `clean` is the only
wrapper injecting a concrete runner and observer. Grepping `src/` finds no
in-crate caller of `clean`, `clean_with`, or `clean_with_roots` other than
tests — `main.rs` goes through `run_engine_guarded` and supplies
`SystemCleanupRunner` itself. The unguarded `clean_with_roots_policy_selector`
delegates with `premise = None` and `selection = CleanupSelection::All`
(`:1371-1372`) and exists so the public root contract stays strict: every
selected root is still validated, whatever the caller proved beforehand.

---

## 3. The runner seams

```rust
// workspace.rs:29-31
pub trait CargoRunner: Sync {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput>;
}

// cleanup.rs:1279-1287
pub trait CleanupRunner: Sync {
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput>;
    fn run_with_env(&self, cwd: &Path, args: &[OsString],
                     env: &[(OsString, OsString)]) -> io::Result<ProcessOutput>;
}
```

`CleanupRunner: Sync` is what makes `std::thread::scope` legal in
`refresh_proof_universe_with_limit` (`:4666-4756`): one `&dyn CleanupRunner` is
shared across up to `PROOF_REFRESH_CONCURRENCY_CAP = 4` threads (`:3056`).
`CargoRunner` has no such bound because `resolve_workspaces_with_coverage` is
sequential and cached (`workspace.rs:953`).

**What `SystemCleanupRunner` executes.** `run_with_env` (`:1500-1513`) builds
`Command::new("cargo").args(args).current_dir(cwd)`, applies each `(k, v)` with
`cmd.env(k, v)`, calls `.output()`. Args come from `clean_args` (`:4133-4156`):

```text
clean [--dry-run --verbose] --offline --locked
      --manifest-path <root_manifest> --target-dir <target>
      [--profile <p> | --package <q>]
```

**`CleanMode::CargoPreview` versus `Execute` is exactly the `--dry-run
--verbose` pair** (`:3882-3885`); everything else is identical. This is ADR 001
`:206` ("invokes Cargo rather than recursively deleting output") made literal.
The target is pinned twice — `--target-dir` (`:3891-3892`) and
`CARGO_TARGET_DIR` (`:515-518`) — with the comment at `:515` calling the two
forms "equivalent, Cargo-owned".

`frozen_env` (`:5452-5504`) pins the child's world: `CARGO_TARGET_DIR` always to
the proven target; `CARGO_BUILD_BUILD_DIR` **always** set — to the resolved
build dir when Cargo reported one (`:3852-3857`), or to the target when it did
not (`:3868-3872`), the comment at `:3864-3867` noting that pinning it to the
target asserts exactly the measured world and is a no-op if ignored. Two refusal
branches: a parent `CARGO_BUILD_BUILD_DIR` with an unprovable build dir
(`:3840-3848`), and a reported separate build dir under
`Unavailable`/`Unknown` capability (`:4144-4147`).

**Why an adapter.** The two traits do not convert. `workspace.rs` needs a
`&dyn CargoRunner` to resolve; cleanup needs `&dyn CleanupRunner` to run the
clean *with a frozen env*. `CleanupRunner` is the richer trait, so
`WorkspaceCleanupAdapter` (`:2921-2932`) is the widening direction: it copies
all four `ProcessOutput` fields (`workspace.rs:22-26`) and drops the env, which
resolution calls do not need. Constructed at `:2867`, `:3149`, `:3040`.
Production therefore makes every Cargo call through one injected seam regardless
of phase.

**Testability payoff and its risk.** The 138 tests need no real cargo binary for
decision logic. Eight fakes are defined in-module: `FakeCleanupRunner` `:4767`,
`ChangingTargetRunner` `:7811`, `PerPathFailRunner` `:7962` (function-local),
`RaceRunner` `:8914`, `BuildChangingRunner` `:9170` (function-local),
`StagedCargo` `:9666`, `ParallelProbeRunner` `:9932`, `MetadataMutationRunner`
`:9972`. Two tests drive the real `SystemCleanupRunner` against real Cargo:
`real_temp_project_preview_and_execute_with_redirected_target` `:9991` and
`real_cargo_package_selector_preserves_sibling_workspace_artifacts` `:10184`.
A third name says "real" and means it — `scan_analysis_total_is_determinate_through_real_path`
`:11288` — but it drives `FakeCleanupRunner` over a real path.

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
| `Simulate` | `simulate` | `--dry-run` (hidden alias `--dryrun`) | Identical gate set; the unit reached the spawn point. | No `cargo clean` of any kind, and no Cargo process for the clean at all. Reported as `Simulated`, never as recovered space (`:327-332`). |
| `CargoPreview` | `preview` | `--cargo-preview` | Every gate through the final proof ran; Cargo itself reported what it *would* remove. | Nothing removed by us — but Cargo *was* spawned. |

The mapping lives in `cli::clean_mode` (`cli.rs:423-435`): `--dry-run` (or the
hidden `--dryrun`) ⇒ `Simulate`; `--cargo-preview` ⇒ `CargoPreview`; no mode
flag ⇒ `Execute`. Clap makes the three flags mutually exclusive
(`cli.rs:42-90`), and `clean_mode` carries a `debug_assert!` that the
conflicting pair never reaches it (`cli.rs:423-427`). The `clean` subcommand
resolves the same way at `cli.rs:401-405`, and a root-level `--dry-run` is
honoured on the bare front door too (`cli.rs:334`), so
`cargo cleanme --dry-run clean ROOT` never silently falls back to Execute.

**`--yes` is now a hidden no-op alias.** It used to be the only way to ask for
Execute; Execute is the default, so the flag carries no intent of its own
(`cli.rs:206-209`, and the comment at `cli.rs:426-429`). The comment there is explicit that
printing nothing about it is what keeps unattended runs quiet.

**Bare `cargo cleanme` is Routine Execute** (ADR 003), with `--dry-run` the
canonical zero-mutation preview. That is a behavioural change from the earlier
design in which the default was a Cargo-spawning preview: a reader who assumes
"the default does not clean" will be wrong.

**Where roots come from** (C028), all funnelled into
`clean_with_roots_policy_selector_guarded` via `run_engine_guarded`
(`main.rs:845`):

| Source | Roots |
| --- | --- |
| Explicit `ROOT` | `cli::absolutize_root` — relative input accepted for ergonomics, absolutized before becoming the safety boundary. Any defect is fatal. |
| `--full` | The in-memory generation the just-finished Full reconciliation proved (`policy::full_cleanup_roots`), so a failed save cannot resurrect stale roots. |
| Maintenance / `--known` | Raw Routine candidates classified `Automatic` before any collapse; a configured `scan.root` takes the strict explicit path instead. |
| None | `AppError` (unknown scope) or a typed `ScopeBlock` (symlink/unreadable automatic root) — never a silent subset. |

`run_engine_guarded` (`main.rs:845-921`) additionally defends the
admission→validation race: a fatal `InvalidRoot` over an automatic scope
triggers one fresh reclassification, and only a now-proven-omittable offender
rebuilds the universe from scratch (`main.rs:889-902`); anything else becomes a
typed block, never a sibling cleanup against a stale proof.
`cleanup.rs:4336` applies `collapse_roots` again and re-validates the collapsed
set at `:1700-1702` with the comment at `:1698-1699` that collapsing only
narrows the set, so survivors still need checking. The roots are validated
*before* any observable work at `:1685-1690`, so a malformed root can neither
spawn a process nor be masked by the runtime capability verdict. An empty admitted set short-circuits in
`run_cleanup` and never reaches this module; a blocked set reports without
traversing anything.

### The admission premise and its late recheck (C028)

`AdmissionPremise` (`cleanup.rs:1632`) carries the safely omitted automatic
roots alongside the admitted set. The engine re-examines the premise with
fresh `symlink_metadata` — no timers, sleeps, or cached metadata — at two
moments: before the first candidate reaches final proof (`cleanup.rs:2266-2270`)
and before every later Cargo spawn (`cleanup.rs:2465-2470`). A violated premise
returns the completed results plus a whole-scope `IncompleteDiscovery` block
instead of spawning. Policy-skipped units never reach proof and need no
guard. `violated_admission_premise_blocks_with_zero_cargo_spawns`
(`:9538) proves the block with zero spawns in both directions.

---

## 5. Authorization

Authorization is a *location* gate, kept strictly separate from the *ownership*
gate. `is_authorized`'s doc comment (`:1138-1155`) states the rule set;
`covering_is_authorized_roots` (`:1586-1594`) implements it.

**What makes a location authorized.** (1) Ownership first, as a hard filter
(`:1262-1264`). (2) Each allowed root is validated then canonicalized
(`:1301-1343`): non-absolute → `Err` `:1302-1307`; missing → `continue`,
non-matching but not fatal `:1309-1313`; other fs error → `Err` `:1314-1319`;
symlink → `Err` `:1320-1325`; not a directory → `continue` `:1326-1328`; else
canonicalize and push `:1335-1343`. (3) Clean roots are canonicalized or the
call fails `:1345-1351`. (4) Every covering root must sit inside *some* boundary
— `clean_roots` (`:1314-1319`) or `canonical_allowed` (`:1314-1319`), compared with
`==` or `starts_with`; one miss → `Ok(false)` (`:1283`).

**Absolute directory roots, not globs.** `config.toml:32-33` requires absolute
directory roots and invalidates symlink roots. Verified: the absoluteness `Err`
is `:1302-1307`, the symlink `Err` is `:1320-1325`, and there is no glob machinery
anywhere in the function. **Precision worth recording:** the "not globs" rule is
enforced by construction, not validation. A mistyped glob such as `/tmp/*/out`
*is* absolute, so it passes `:1309-1313`; `symlink_metadata` returns `NotFound`,
`:1309-1313` `continue`s, and the entry silently authorizes nothing — outcome
`Ok(false)` with the message at `:1474-1479`, not a configuration error.
Fail-closed but silent.

**The critical property: an allow-list cannot admit `Uncertain`, and it does
not reclassify a class.** `AuthorizationContext::admits` (`cleanup.rs:1654`)
rejects anything `cleanable_artifact_class` (`cleanup.rs:1693`) does not name.
That set is `PrivateBounded`, `Shared`, and `ExternalUnproven`. `Uncertain`
returns `Ok(false)` before any path is inspected. `Shared` and
`ExternalUnproven` return `Ok(true)` without a location check: an idle
artifact directory is cleanable, and an allow-list entry is not what admits
it. Only `PrivateBounded` must sit inside a cleanup root or an allowed root
(`cleanup.rs:1662-1684`). The allow-list still cannot turn `ExternalUnproven`
into `PrivateBounded`.

The fresh proof repeats the class rule at the spawn: `Uncertain` fails
(`cleanup.rs:5002`), and an active co-owner — or one whose sources cannot be
statted — keeps a shared directory (`cleanup.rs:5110-5117`).

`provably_private` (`cleanup.rs:3514`) is still true only for
`PrivateBounded`. It is a presentation hint, not the eligibility verdict.
`unit_blocking_class` (`cleanup.rs:3829`) reports the first non-private group
so a cleaned shared unit is labeled `shared`.

`config.toml` states the same boundary: an allow-list entry does not admit
`uncertain` output and does not reclassify `external-unproven`. Overview §8
is the crate-wide statement. `external_outside_root_allowed_via_configured_root`
runs the real Cargo path and skips an external directory whose
`CACHEDIR.TAG` is present but not Cargo's signature; the invalid marker is
what refuses it, not the ownership class. A missing marker does not.

**One naming trap.** The test at `:2046` is named
`external_outside_root_allowed_via_configured_root`, which reads as "an allowed
root makes external output cleanable". The fixture's `CACHEDIR.TAG` is not
Cargo's signature, so both the bare run and the allow-listed run skip on the
marker proof. The allow list is not what admits an external artifact
directory, and it cannot admit one that fails the marker.

**`ownership_skip_detail`** (`:1362-1373`) exists to state both halves of the rule
(doc comment `:1358-1361`): the class is unproven *and* configuration does not fix
it. `Uncertain` → "…remains inventory-only". `Shared` and `ExternalUnproven`
are artifact classes: an idle directory is cleanable, and the detail is only
reached when the class is not. The `PrivateBounded` arm —
"external output requires explicit cleanup authorization" — is **unreachable in
production**: its only two call sites (`:1467`, `:3903`) sit inside branches
already guarded by `ownership != PrivateBounded` (`:1461`, `:3896`), and its text
is a *location* message that cannot apply to a group that passed the location
check. Harmless, but a trap for a future caller.

**`unit_block_reason`** (`cleanup.rs:1835`) is a single-root wrapper.
`unit_block_reason_roots_with` (`cleanup.rs:1861`) runs three ordered checks
over one `CleanupUnit`: (a) `unit.unmapped` non-empty blocks the unit, because
an output root with no physical identity has no bounded footprint
(`cleanup.rs:1865-1871`); (b) every group must be a cleanable artifact class,
and a private group must pass `admits` (`cleanup.rs:1654-1686`) — an idle
shared or external sibling stays in the invocation, an `Uncertain` sibling
does not; (c) every group must have `measured.is_some()`
(`cleanup.rs:1900-1909`). One `cargo clean` touches every group, so the unit
is skipped whole rather than cleaned in part.

**Authorization-infrastructure errors are scope blocks, not per-unit skips.**
`is_authorization_infrastructure_error` (`:1350-1362`) recognises only the two
`Err` prefixes ("cleanup authorization root", "cannot resolve cleanup root").
`Ok(false)` — private but outside the boundary — stays a per-unit
`SkippedUnauthorized` row, so authorization still cannot promote. The
infrastructure path raises `scope_blocked` and exits 1 (`:2141-2148`,
`:10680-10788`), pinned by `authorization_infrastructure_failure_scope_blocks_instead_of_per_unit_skip`
(`:13500`).

**Is `allowed_output_roots` actually redundant?** `config.toml:37-38` claims it
is "currently operationally redundant because PrivateBounded output is normally
workspace-contained." **Assessment: consistent with the code, with a caveat.** The
reason is the classification rule at `workspace.rs:1726-1740`:
`PrivateBounded` means "every covering root **strictly below the workspace
root**"; `ExternalUnproven` means "output **outside workspace root**."
Classification depends on the *workspace root*, not on the clean root or allowed
roots — `build_groups` (`workspace.rs:2056`) takes only `&[ResolvedWorkspace]`. So
a `PrivateBounded` group's covering roots are always beneath the workspace root
and are already authorized by the `canonical_clean` branch at `:1279-1284` whenever
the workspace root is inside a clean root. That is the ordinary case.

The caveat: if `cargo locate-project` resolves a workspace root *above* the clean
root — legal for a member manifest whose workspace root is an ancestor — then
`PrivateBounded` covering roots can fall outside every clean root, and
`allowed_output_roots` becomes the only route to cleanability. The code
anticipates this: the error at `:1517-1522` tells the user to "add a
`cleanup.allowed_output_roots` entry or use a clean ROOT that contains it".
`missing_and_file_allowed_roots_authorize_nothing_but_are_not_fatal` (`:9442`)
covers the *negative* branches of the allowed-root validation, but I found no
end-to-end test of the positive path — a `PrivateBounded` group with covering
roots outside every clean root becoming `Cleaned` once an allowed root is
configured. An under-verified property, not a defect.

**A separate divergence.** ADR 001 `:92` defines `PrivateBounded` as "every
destructive output path is contained by an *authorized cleanup boundary*" — a
predicate over authorization roots. The code defines it over the *workspace root*
(`workspace.rs:1726-1732`). Reconciled by the argument above, but not the same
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
{ manifest, stage, reason, capability }` (`domain.rs:207-212`) is a discovered
manifest without authoritative Cargo coverage, and `ResolutionCoverage
{ workspaces, unresolved, discovered_manifest_count }` (`domain.rs:216-220`) is
resolution output *plus* explicit accounting of the discovered set, so "I
resolved some of them" cannot be confused with "I resolved all of them".

`cleanup.rs` obtains coverage from `workspace::resolve_workspaces_with_coverage`
(`:1015`) and re-derives the guarantee at proof time in `refresh_combined_universe`
(`:4534-4664`). The refresh has four failure shapes: combined-root rediscovery
produced diagnostics; a manifest failed to re-resolve; an initial workspace id is
absent from the fresh set; a per-workspace refresh returned `None`, or a
different id/root. Each is a `ProofFailure` carrying an explicit code — the
`ProofFailure::new` discipline at `:777` exists so a prose edit cannot
silently reclassify the machine contract.

Two layers: `refresh_combined_universe` rediscovers *and* re-resolves from the
roots, then calls `refresh_proof_universe` (`:4455-4468`) to refresh each workspace a
second time — catching a change landing between the snapshot and the
per-candidate gate.

### `ProofUniverse` and hoisting

```rust
// cleanup.rs:3767-3770
struct ProofUniverse {
    fresh: Option<Vec<ResolvedWorkspace>>,
    failure: Option<ProofFailure>,
}
```

`get()` (`:25-3466`) returns the fresh set or the typed reason it could not
be re-proven; the `(None, None)` arm is a defensive "ownership could not be
re-proven: no refreshed universe". Hoisting happens at `:3098` via
`get_or_insert_with`, so it is **lazy**: a run where every unit is skipped by
policy still spawns nothing. That is the mechanism behind the zero-spawn
property, not an accident of ordering.

Hoisting does not weaken the per-candidate guarantee. Each candidate is
*additionally* re-resolved immediately before its own gates
(`refresh_candidate = true` at `:3134`, implemented `:3412-3448`). The comment at
`:4839-4841` states it: "Each candidate still re-resolves its *own* workspace
through Cargo, so a workspace that changed after this snapshot is still caught
before anything is cleaned."

### `ProofRefreshMeter` and the concurrency cap

`PROOF_REFRESH_CONCURRENCY_CAP = 4` (`:3322`). `ProofRefreshMeter`
(`:3001-3034`) counts in-flight `cargo metadata` only — it checks
`args.first() == "metadata"` at `:4398`, and `run_with_env` (`:4421`) passes
straight through un-metered, correctly, since env-carrying calls are the clean
itself. `refresh_proof_universe` (`:4455-4468`) sizes the pool as
`available_parallelism().clamp(1, 4)`. Work runs in batches
(`universe.chunks(concurrency)`); results are joined in input order and sorted
by root, so output is deterministic regardless of completion order. A thread
panic degrades to `(ScanCounters::default(), None)`, treated by the caller as a
re-resolve failure — fail-closed. Peak concurrency lands in
`counters.proof_metadata_peak_concurrency` and reaches the user through the
`--stats` line in `main.rs:695-705`.

This apparatus is an efficiency concern the project tracked explicitly, not a
safety mechanism: it keeps the *cost* of proving linear. Pinned by
`final_proof_cost_is_linear_in_the_number_of_workspaces` (`:13007`), which
asserts the proof spawn count grows linearly, not quadratically.

### `ExecutionProof` field by field

`cleanup.rs:4191-4206`. The doc comment `:4173-4189` is the contract: it "binds
the complete frozen state of ONE workspace CleanupUnit … all re-proven against
the complete bounded ownership universe discovered under clean ROOT", and is
"consumed with no intervening mutation window beyond the spawn itself. This
minimizes (but does not eliminate) TOCTOU races and fails closed."

| Field | Asserts |
| --- | --- |
| `workspace_roots: Vec<PathBuf>` | The unit's workspace roots; set to `vec![unit.root.clone()]` (`:5361`). |
| `workspace_root: PathBuf` | Workspace root; becomes the spawn `cwd` (`:3346`). |
| `root_manifest: PathBuf` | The manifest for `--manifest-path` (`:5554-5555`). |
| `canonical_members: Vec<PathBuf>` | Sorted, deduped canonical member roots. |
| `target: PathBuf` | Proven target; becomes `--target-dir` and `CARGO_TARGET_DIR`. |
| `build: Option<PathBuf>` | Proven distinct build dir (`:5348-5354`), or `None` when build == target (`:5355-5359`). |
| `capability: CargoCapabilities` | `CargoBuildDirCapability` + env evidence; drives `frozen_env`'s refusals. |
| `covering: Vec<PathBuf>` | Complete dedup union of every affected physical covering root. The blast radius. |
| `pre_bytes: u64` | Pre-clean bytes of *that same union* — not a whole-workspace total. |
| `newest_activity: Option<SystemTime>` | Newest activity observed during the proof; feeds `min_inactive_seconds`. |
| `ownership: OutputOwnershipClass` | The **broadest** class among the fresh groups (`:4990`, `:5012`) — a postcondition of the re-proof, not a measurement. `Uncertain` is refused outright (`:5002-5011`). |
| `frozen_env: Vec<(OsString, OsString)>` | The exact env for the child; the provisional proof carries an empty vec (`:5381`), `frozen_env` is computed from it (`:5383`, fn `:5452`) and attached (`:5384-5387`). |

`type RevalidatedContext = ExecutionProof` (`:4209`) is a compatibility alias
still used by `frozen_env` and `clean_args`.

### `final_cleanup_proof` — the walkthrough

The doc comment `:4758-4782` enumerates the frozen state. Execution order in
`final_cleanup_proof_roots` (`:5199-5388`):

1. `:5211-5226` — `unit_block_reason_roots` re-run "defensive: the caller gates before
   dispatch, and the final proof must be the single authority consumed by any
   spawn."
2. `:4834-4838` — `hoisted.get()?`. If the universe could not be re-proven, the
   candidate dies with the typed `ProofFailure`.
3. `:4839-4879` — re-resolve *this* candidate, looked up by identity in the
   refreshed universe (`:4846-4851`); a changed identity (`:4860-4868`) and a
   failed re-resolution (`:4869-4878`) both fail.
4. `:4888-4889` — rebuild the complete fresh physical output graph; the
   candidate is then re-located in the fresh universe (`:4891-4902`) and the
   original candidate re-located in the scan-time universe (`:4903-4911`).
5. `:4890-4979` — member set (canonicalized with `canon_strict`, sorted,
   compared `:4940-4947`), package identity set (`:4948-4953`), target physical
   identity (`:4954-4972`), build-dir identity (`:4960-4979`). Comparisons are
   canonicalized so `/tmp` vs `/private/tmp` on macOS does not read as a change
   (`canon_strict` `:4914`, `:4928`).
6. `:4980-5021` — remap the fresh OutputSet onto the fresh graph; affected-group
   count must match (`:4983-4988`), no fresh group may be `Uncertain`
   (`:5002-5011`), and `workspace::outermost` + `sorted_same` must reproduce
   exactly the same covering union (`:5015-5021`).
7. `:5115-5197` — no *other* workspace in the fresh universe may overlap the
   candidate's affected output in either direction, and no other workspace's
   *source* tree may lie inside the cleaned region. This covers symlink and
   unresolvable roots the physical graph cannot represent, via
   `provable_output_paths` (`:4373`) and `resolve_as_far_as_possible`
   (`workspace.rs`). Fails closed.
8. `:5235-5253` — the cleaned region must not be nested inside a **package
   directory**. `cargo clean` removes whatever is under the root it is given, and
   a root inside another package's tree destroys that package's checked-in
   files.
9. `:5254-5283` — the cleaned region must not live inside a workspace's
   **source tree**. A resolved workspace's own output directory is exempt from
   the source-tree clause (`workspace.rs:1585`), exactly as it is in the
   classification; the on-disk containment check (`workspace.rs:1604`) still
   refuses a root that lives inside the victim package's own source
   directories.
10. `:5284-5286` — every covering root must exist, be a real directory, not be a
    symlink; "preflight changed: disappeared / became symlink / changed type"
    (`prove_covering_roots` `:5397`).
11. `:5287-5340` — the recency window (`:5290-5297`), fresh source activity per
    member (`:5315-5335`), and fresh output activity + sizing per covering root
    (`:5029-5107`). Both `t >= cutoff` and `t > start` are rejected
    (`:5075`, refusing at `:5071-5082`) — a future-dated mtime reads as active, not as old.
12. `require_cargo_markers` (call `:5084`, fn `:5829`): a covering root whose `CACHEDIR.TAG` is present
    must be a regular non-symlink file starting with Cargo's signature. A
    missing marker does not defer the root. Cargo refuses
    `cargo clean --target-dir` in that case and accepts the same directory,
    including a nested package `target/`, when `CARGO_TARGET_DIR` pins it and
    the flag is omitted. An invalid marker still defers.
13. `:5341-5359` — target/build resolution and the build==target collapse.
14. `:5360-5382` — assemble the provisional proof, compute `frozen_env` (`:5383`, fn `:5452`), attach (`:5384-5387`).

### The spawn-time re-proof of the package-directory rule

The proof re-proves, against the filesystem at the moment of the spawn, that
the cleaned region holds build output and nothing else. The package-directory
check lives inside the re-measurement (`:5056-5070`): each covering root is
re-measured with `traverse::measure_single_target` (`:5049`) and the unit is
refused if that measurement reports a package directory.

**The re-proof shares the classifier's discriminator because it shares its
measurement.** It does not re-implement the rule; it asks the same function the
sizing-time classification asked, and reads the same `TargetStats.package_dir`
field (`traverse.rs:318-329`). A directory that is Cargo's own `cargo package`
staging area is therefore judged identically at both points: the discriminator
is structural — a manifest beside the `<manifest>.orig` Cargo wrote when it
normalized the crate — and it fails closed on an unreadable or half-written
shape ([08-traverse](08-traverse.md)). A staging area that appears **between**
the sizing and the spawn is judged the same way both times, because the second
judgement is a fresh run of the same measurement rather than a different rule.

The source-tree clause is re-proved separately, at step 9 of the walkthrough
(`:5254-5283`), and it carries the same exemption the classification does: a
resolved workspace's own output directory is not a source tree
(`workspace.rs:1585`). The two exemptions are the same exemption; the
spawn-time check is where the proof catches a classification that was right
when it ran and wrong by the time the spawn happens.

**Why the work is repeated rather than reusing the scan's result: TOCTOU.** The
initial analysis (`resolve_cleanup_scope:2369`) ran at `scan_start`; the proof
runs immediately before the spawn. In between a workspace can be re-pointed,
gain a member, have its target redirected, gain a second owner, or be touched.
The comment `:3300-3302` is the honest statement of the residual risk: the proof
"was generated immediately before spawn and is consumed here with no
intervening mutation window beyond the spawn itself (fail-closed TOCTOU
minimization, not elimination)."

**On a conflict the proof aborts the candidate. It does not narrow, and it does
not continue.** Every gate above returns `Err(...)`; there is no partial-success
path and no "clean the subset that still looks safe." The rationale is
structural: one `cargo clean` affects the whole covering union, so no narrower
destructive action exists. Confirmed at the call site (`:2674-2696`): an `Err`
becomes a `Skipped` row via `failure.code` and the loop `continue`s.

### How a proof failure becomes observable

`ProofFailure { code, detail }` → the `skipped` closure `:2730-2750` → a
`CleanResult { outcome: Skipped, reason_code: failure.code, before_bytes:
Some(unit.bytes), detail: failure.detail }`. `code` is assigned explicitly at
each proof gate via `ProofFailure::new`, so rewording an error string cannot
reclassify a machine-facing reason code; the unit-wide gate derives its code
from the unit itself (`unit_skip_code` `:3769`). Only the Cargo-refresh boundary
still derives `code` from text through `proof_skip_code` (`:3797-3823`), a
substring matcher kept as a fallback for pass-through Cargo/discovery strings
with no typed site. The comment at `:3810-3815` records the L9 correction:
"changed identity", "vanished", "disappeared" classify as *change*, while a
genuine Cargo/discovery failure classifies as *unproven*. The test
`proof_failures_distinguish_a_change_from_an_unproven_ownership` (`:13043-13069`)
pins those mappings.

---

## 7. The pre-spawn decision

`execute_pre_spawn_decision` (`:5432-5450`) is a thin wrapper: allocate
`ScanCounters::default()`, call `final_cleanup_proof`. Its doc comment
(`:5427-5431`) says it exposes "the same non-mutating gate set Execute runs
before spawn so tests can compare candidate dispositions with Simulate on
identical state without invoking Cargo clean."

**Verified finding: it has no callers.** `grep -rn 'execute_pre_spawn_decision'
src/` returns exactly one hit — its own definition at `:5432`. Not `main.rs`,
not `lib.rs`, not the test module. The public `final_cleanup_proof` is likewise
production-dead: its only references are `execute_pre_spawn_decision:3522`
(itself dead) and the tests at `:7525` and `:7878`.

The production pre-spawn authority is the **private**
`final_cleanup_proof_roots`, called at `:3125` with `refresh_candidate = true`
(`:3134`). This is *stricter* than the public wrappers, which pass
`refresh_candidate = false` (`:3468`, `:3370`): production re-resolves the
candidate itself; the public path does not.

So, corrected against the common framing: the last gate before any external
process is spawned is `final_cleanup_proof_roots` as invoked at `:3704`, not
`execute_pre_spawn_decision`. The latter is an unused public affordance —
possibly useful to an external consumer, but a reviewer must know it is not what
protects a real run.

### Why the zero-spawn property matters

For a blocked or empty cleanup the correct behaviour is to spawn no processes at
all — not "spawn, then decide not to delete." The concrete assertions in this
module:

| Test | Lines | Assertion |
| --- | --- | --- |
| `unresolved_scope_note_is_reported_without_blocking_any_mode` | `:5990` | All three modes; a reported in-boundary note never blocks and no clean runs. |
| `initial_shared_overlap_is_decided_conservatively_without_proof` | `:10776` | `proof_workspaces_refreshed == 0` — the gate blocks before any ownership proof. |
| `fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean` | `:11010` | All three modes; policy rejection precedes any clean. |
| `fresh_source_and_output_age_policy_rejects_before_any_cargo_clean` | `:11060` | All three modes. |
| `preview_is_default_and_simulate_invokes_no_clean` | `:7410` | Simulate: no clean call. |
| `simulation_parity_valid_private_reaches_cleanable_with_zero_clean_calls` | `:10503` | Simulate reaches cleanable with zero clean calls. |
| `combined_roots_share_one_ownership_proof_and_simulation_never_cleans` | `:13134` | Two roots, one shared universe proof; zero cleans. |
| `simulation_parity_missing_and_invalid_markers_both_skip` | `:10458` | A missing marker is cleanable in Simulate; an invalid signature skips in Simulate and CargoPreview. |
| `the_listing_never_spawns_a_clean` | `:7297` | The interactive listing never spawns a clean. |
| `metadata_failure_blocks_boundary_with_zero_spawns` | `:6823` | A metadata failure inside the boundary blocks with zero spawns. |
| `nested_outputs_skip_at_unit_gate_with_zero_spawns` | `:6784` | A nested output is rejected at the unit gate with zero spawns. |

**Precision required:** "zero-spawn" here means **zero `clean` invocations**, not
zero processes. `cargo locate-project` and `cargo metadata` still run during
discovery and resolution, and the selector branch uses `runtime_cargo_release`
(`:2524-2527`, `:5643-5670`) to query `cargo --version`. No test in this module asserts
that *no* subprocess is created.

**Relationship between the two functions.** `execute_pre_spawn_decision` is
`final_cleanup_proof` with fresh counters; `final_cleanup_proof` is
`final_cleanup_proof_roots` with a locally built universe and
`refresh_candidate = false`. The gate logic is identical in all three — the same
numbered gate set (1–12 in the source comments, `:3521`–`:3711`), same
`unit_block_reason_roots` first line. The only differences
are who supplies the universe and whether the candidate is re-resolved
individually. `final_cleanup_proof_roots` at `:3713` is the single authority
consumed by any spawn, and `:3522-3527` says so.

---

## 8. Selection policy and outcome

### `CleanupSelection` — which units are candidates (M014, M018)

`cleanup.rs:97-136`:

| Variant | Meaning |
| --- | --- |
| `All` | Every resolved unit is a candidate. `clean ROOT` and `clean --full`, which are already bounded by their own root selection. |
| `WorkingDirectory` | An **unresolved** anchor on the process working directory. Deliberately fail-closed: `admits` returns `false` until `resolved` has been called, so a caller that forgets to resolve it cleans nothing rather than everything. |
| `Ancestry(PathBuf)` | Units whose canonical workspace root is the anchor, an ancestor of it, or a descendant of it. |
| `Roots(Vec<PathBuf>)` | Units whose canonical workspace root is exactly one of these. The interactive selection produces this. |
| `ExcludeRoots { inner, roots }` | M018: every unit the **inner** selection admits, **except** those under (or equal to) an unproven learned root. |

`admits` (`:147-171`) matches `Ancestry` in **both** directions on purpose: an
operator standing inside a member of a virtual workspace must still select that
enclosing workspace, and an operator standing above several projects must be
able to select one of them. A descendant-only rule would make the common
virtual-workspace layout a silent no-op. `resolved` (`:179-197`) turns
`WorkingDirectory` into `Ancestry(cwd)`; an unresolvable working directory is
an `AppError::InvalidRoot` usage error, never a silent fallback to `All`.

`cli.rs` resolves argv but must not perform IO, so the maintenance spellings
emit the *unresolved* `CleanupSelection::WorkingDirectory` (through
`selection_for`, `cli.rs:673-681`), and `main.rs` calls
`CleanupSelection::resolved` before the engine runs. The `CleanupRequest`
doc comment says so at `cli.rs:300-310`. `clean ROOT` and `clean --full`
use `CleanupSelection::All` because they already bound their own scope.

**Units removed by the selection are reported, never dropped.** The engine
emits one `Skipped` row per excluded unit with `SkippedOutsideSelection`
(`:2480-2505`), carrying the unit's measured bytes and a detail naming the
anchor (`selection.describe()` `:205-221`). Silence here would be the M012A
silent-no-op defect in a new place. `outside_selection_is_reported_rather_than_silently_dropped`
pins it.

#### `ExcludeRoots` — the coverage exclusion (M018)

`ExcludeRoots` (`cleanup.rs:130-130`) is a **narrowing filter**, not an
allow-list: "every unit the inner selection admits, except those under an
unproven learned root". The doc comment states the asymmetry with the
`Roots` variant that `-i` produces — *"the verdict's granularity is the whole
learned root"*, so an exclude-list is the honest shape.

Four properties are load-bearing, and each is a separate guarantee:

1. **It is applied AFTER ownership classification.** The selection is consulted
   at `cleanup.rs:3503`, in the loop that partitions the resolved units into
   `units` and `unselected` — *after* `build_groups` has classified ownership
   across the complete resolved universe (`cleanup.rs:3495-3508`). A shared
   output between a proven root and an unproven one therefore stays `Shared`.
   An idle shared artifact directory is still cleanable. Applying the exclusion earlier — to the roots, or
   to discovery — would be the ADR 006 defect.
2. **It removes candidates only.** It cannot add one or reclassify one.
   `admits` (`:147-171`) is the *inner* selection's answer AND-ed with "not
   under an unproven root"; there is no path by which an excluded unit becomes
   a candidate. It is also the one filter shape that may move the **proof
   boundary**, and that is a deliberate exception with its own authority, not
   a loophole — see the note below.
3. **It composes with any declared selection.** `excluding` (`:205-226`) wraps
   the current selection in an `ExcludeRoots`; if the selection is *already* an
   `ExcludeRoots`, the two root lists are merged and the inner selection is
   kept (`:323-333`). An empty root list is a no-op (`:319-321`).
4. **The comparison is canonical on both sides.** `path_is_within`
   (`:265-267`) canonicalizes both the unit's root and the unproven root, so a
   symlinked prefix (macOS `/var` vs `/private/var`) cannot fail open and leave
   an unproven workspace a candidate.

`resolved` recurses into the inner selection (`:179-197`), so an unresolved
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
(`cleanup.rs:262-281`) returns the typed reason a unit was removed, when the
removal has one: `CleanupReasonCode::SkippedIncompleteCoverage`
(`cleanup.rs:466`, spelled `skipped_incomplete_coverage` at `cleanup.rs:466`).
Every other variant returns `None`, and the report then uses the ordinary
`SkippedOutsideSelection`. The two facts are deliberately not conflated: one
says "you did not ask for this", the other says "this could not be proven".
The engine reads it at `cleanup.rs:2090-2101`, where the excluded unit's row is
built.

**It is a filter, not a block.** The unproven root's workspaces are still
*discovered, resolved, sized and classified* — they are removed from the
candidate set, not from the discovery set. That is why the exclusion carries a
typed *skip* reason rather than an ownership failure.

### `CleanupPolicy`

`cleanup.rs:628-633`, `#[derive(Default)]`:

| Field | Default | Enforced at | Notes |
| --- | --- | --- | --- |
| `min_reclaimable_bytes: u64` | `0` | `:2118-2131` (scan `unit.bytes`) and `:1887` (fresh `proof.pre_bytes`) | Checked **twice** — cheaply before the proof, authoritatively after. |
| `min_inactive_seconds: Option<u64>` | `None` | `:2254-2280` | Only **after** the proof, against `proof.newest_activity`. A missing timestamp is treated as too recent (`:3175-3185`), not as "no data, allow". |
| `include: Vec<String>` | empty | `:2038-2046` | Empty ⇒ no include filtering. |
| `exclude: Vec<String>` | empty | `:2808-2817` | Always applied; an empty `GlobSet` never matches. |

Config interaction is `main.rs:339-355`. CLI overrides configured per field, and
for the two list fields an **empty CLI list falls back to config**:
`min_reclaimable_bytes: min_reclaimable_bytes.unwrap_or(configured.min_reclaimable_bytes)`,
`min_inactive_seconds: older_than.or(configured.min_inactive_seconds)`,
`include`/`exclude`: `if … .is_empty() { configured.… .clone() } else { … }`.
Consequence: a user cannot express "ignore the configured exclude list" from the
CLI, because omitting the flag is indistinguishable from passing an empty list.

### Where selection sits relative to proof

`config.toml:41` says the policy is "applied after complete ownership
resolution." **Verified — and the real ordering is more granular.** Within the
unit loop (`:1992-2538`):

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
`clean_args` (`:4278-4304`) and affects the spawn.

### `CleanupSelector` and globset

`Profile(String)` / `Package(String)` filter what the *invocation* cleans, not
which units are considered: `--profile <p>` / `--package <q>`. Package specs
are resolved against the workspace's own package list before any spawn, via
`resolve_package_spec` (`:5679-5710`): exact name, exact id, `name@version`, and
`name@1.2`-style partial versions through `semver_spec_matches` (`:5724`, which
accepts a 1- or 2-component numeric prefix). Ambiguity is rejected twice —
multiple matches, and, even with one match, a duplicate package *name* anywhere
in the workspace. A spec that fails becomes `SelectorInvalid` (`:2097-2106`).

Selectors interact with policy in a way that is easy to miss: a selector plus a
non-zero `min_reclaimable_bytes` skips the unit with
`SelectorEstimateUnavailable` (`:477-483`), because `before_bytes` is the whole
output union, not the selector's share. There is also a runtime capability gate:
`runtime_cargo_release` (`:5643-5671`) parses `cargo --version` and asks
`workspace::clean_capabilities_from_version` (`workspace.rs:164`); an
unsupported runtime yields `SelectorUnsupported` before the unit is considered
(`:2053-2081`).

Matching uses `globset`. `compile_policy_globs` (`:3757-3767`) builds a
`GlobSet` per field, mapping a bad pattern to
`AppError::Config("invalid cleanup policy glob ...")`. Patterns match
`unit.root` — the **workspace root**, not the output directory (`:2038`,
`:1673`). Full `globset` syntax is available (`*`, `**`, `?`, `[…]`, `{a,b}`), and
because `Glob::new` is called without `literal_separator(true)`, a single `*`
crosses `/` — `**` is the correct way to say "any depth".

### Disposition, outcome, result, report

`PolicyDisposition` (`:477-483`) is serde snake_case, mapped at
`output.rs:277-288`. It is set only on rows that reached the policy stage:
`Selected` on a row that passed every gate and spawned, or one of the five
other dispositions on a policy skip. A row blocked by the ownership gate or the
proof carries `None` — so **`policy_disposition` is not a "was it considered"
flag**; it means "policy made this call."

`CleanResult` (`:337-419`) is one row per unit. `CleanReport` (`:581-607`):

| Field | Set at | Meaning |
| --- | --- | --- |
| `results` | loop `:1992-2538` | One `CleanResult` per unit that produced a row. |
| `diagnostics` | `:1861`, `:2530` | Diagnostic count; also incremented on post-clean measurement failure (`:2530`). |
| `failed` | `:554`, `:554`, `:554` | Cargo spawn/exit failures. Drives exit code 1. |
| `mode` | `:365` | The run's `CleanMode`. |
| `counters` | `:1874`, `:1656`, `:1656` | `ScanCounters` including all `proof_*` fields. |
| `scope_blocked` | `:1885`, `:1899`, `:1923`, `:2141`, `:2559`, `:2559`, `:2559`, `:2559` | `Some` only for a typed whole-scope block. Renders alone and returns early. |
| `unresolved_ownership` | `:1866` | `UnresolvedOwnershipParticipant` list — ADR 007: boundary-relevant only. |
| `out_of_scope_unresolved` | `:1867` | Count of manifests that did not resolve **outside** the selected scope. Reported, never blocking. |
| `selected_roots` | `:1887` | The collapsed root set actually cleaned. |
| `discovered_manifests` / `resolved_workspaces` / `units_considered` | `:1888`/`:1889`/`:1890` | Counts for the combined scope header. |
| `effective_policy` | `:1869` | The config/CLI merge result, echoed so JSON consumers see what applied. |
| `selector` | `:1870` | The active selector, if any. |

`render()` (`:712-923`) sorts rows size-descending with a stable path tie-break,
prints the combined scope header when roots are set (`:890-900`), emits the
out-of-scope line when the count is non-zero (`:674-679`), and closes with a
mode-specific footer (`:811-827`). With a selector active, size labels switch from
"before"/"after" to "output-union before"/"output-union after" because the
numbers are the whole union — the same distinction `output.rs:196-209` makes: with a
selector active, `before_bytes` and `selector_estimate_bytes` are both `None`
and `output_union_before_bytes` carries the union.

---

## 9. Invariants and edge cases

### Can any code path reach a clean spawn or a deletion without a fresh proof?

**No.** The only two `runner` calls in the production module are at `:2434` and
`:2028`, inside the `CleanMode::CargoPreview | CleanMode::Execute` arm
(`:2199`), and `proof` is bound at `:2024` in the immediately preceding
statement with no `continue`, no loop boundary, and no intervening mutation.
The module header comment (`:3137-3153` on `ExecutionProof`) claims "No earlier
RawGroup is consulted for mutation decisions after proof generation", and the
structure backs it: the `CleanResult` literals in the spawn arm copy from
`proof.*`, never `unit.*`. `unit_block_reason_roots` is re-run as gate 1 of the
proof itself (`:3723`) precisely so the proof is self-sufficient.

Two gates sit *between* the proof and the spawn, both re-verifying rather than
re-proving: `prove_covering_roots` (`:5397-5425`) and `require_cargo_markers`
(`:5829-5836`). Both are the same functions the proof uses, so both refuse the
same states with the same codes. A failure in either skips the unit instead of
spawning.

**Caveat stated precisely:** non-clean spawns happen without a proof and
legitimately so — `cargo locate-project` and `cargo metadata` during resolution,
and `cargo --version` for selector capability. The invariant is about the
*destructive* spawn.

### Is `Simulate` guaranteed to spawn nothing destructive?

**Structurally, not by convention.** The `match mode` at `:2368` routes
`CleanMode::Simulate` to an arm (`:4658-4675`) containing no `runner` call at
all — it pushes a `CleanResult` and moves on. `clean_args` is reachable only from
the `CargoPreview | Execute` arm (`:2431`) and adds `--dry-run --verbose` only
for `CargoPreview` (`:4284-4287`). So `Simulate` is prevented twice over: it
never reaches the dispatch, and if it somehow did, the arg builder would not
produce a non-dry-run clean. No flag combination turns `Simulate` into a clean;
`cli.rs:151-164` makes the mode flags mutually exclusive. `Simulate` does run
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
  is unbounded (`:2323-2351`). `resolve_cleanup_scope` returns no units in
  that unbounded case (`:3676-3688`).
- A finite claim does not abort. `classify_output_claims` (`:451-487`)
  groups located manifests by the workspace root locate named, and
  `finite_output_directories` (`:343-446`) names `CARGO_TARGET_DIR`, else
  `CARGO_BUILD_TARGET_DIR` or `build.target-dir`, plus
  `CARGO_BUILD_BUILD_DIR` or `build.build-dir`, else `<workspace>/target`.
  Unreadable or unparseable config, a missing located root, or an
  unaccounted source is unbounded. Before each spawn the fingerprint is
  compared again (`:2891-2896`); a change blocks the units not yet spawned.
  A unit whose covering path intersects a claim is
  `skipped_output_claim` (`:2910`).
- `cargo cleanme --full` is `CleanupSelection::PerLearnedRoot`
  (`src/cli.rs:693-700`). `boundary_admits` treats it like `All`
  (`:3494`). `attribute_learned_root_blocks` (`:523`) attributes unbounded
  unknowns and walk diagnostics to the proven learned roots that contain
  them. Those units are `skipped_root_blocked` (`:2420-2432`). Other proven
  roots proceed. An unattributable diagnostic is
  `IncompleteDiscovery` (`:2310-2319`). Every proven root blocked is the
  existing scope block, zero rows, zero spawns (`:2387-2409`).

Pinned by `an_unbounded_unknown_blocks_only_its_learned_root`,
`an_explicit_root_with_an_unbounded_unknown_still_blocks`,
`metadata_failure_with_a_disjoint_claim_cleans_the_sibling`, and
`output_claim_probe`.

**(b) Incomplete *outside* the boundary → reported, never blocking.** This is
ADR 007's central correction. The three-way split is computed by
`split_unresolved_for_boundary` (`:3918-3948`) over `boundary_admits`
(`:3871-3902`):

| Bucket | Predicate | Effect |
| --- | --- | --- |
| Out-of-boundary | `!boundary_admits(selection, &participant.manifest)` (`:3932-3934`) | Informational `out_of_scope` diagnostic; **never blocks** (`:3665-3674`). |
| In-boundary `MergeAll` | `workspace::attribute_unknown` returns `UnknownDisposition::MergeAll` (`:3936-3937`) | A finite claim holds intersecting units (`skipped_output_claim`). An unbounded claim blocks the current boundary. On `PerLearnedRoot` that boundary is the proven learned root (`:2301-2434`). |
| In-boundary `PassengerOf` / `ScopeNote` | `attribute_unknown` names an owner or a scope note (`:3943-3944`) | Reported, never blocking. `RefusedByCargo` does not grow a claim. |

The counts that drive the decision are: `unbounded_blocking_count` (`:3984-3993`),
`boundary_discovery_diagnostic_count` (`:4007-4032`), and the out-of-scope
diagnostic count (`:1424-1429`). The count of out-of-boundary unprovables
travels to the report as `out_of_scope_unresolved` (`:1867`) and is rendered as
one bounded human line (`:729-734`) so "the boundary is clean" can never read as
"the system is clean". The flagship twin is
`out_of_anchor_poison_does_not_block_anchor` (`:8033`), which fails against the
old whole-scope rule by construction; the twin
`scope_note_in_second_root_does_not_block_first_root` (`:13259`) covers the
cross-root case.

**(c) Incomplete at *proof* time → the transaction aborts.** The hoisted
universe is built once (`:2187-2193`) and shared, so a `ProofUniverse.failure`
makes `hoisted.get()` (`:2198`) fail for *every* candidate, and the engine
raises a typed `ScopeBlock` and returns (`:2199-2205`) rather than emitting N
skipped rows. This is the M-2 correction: an unprovable universe is a scope
block (exit 1), not a run of silent per-unit skips. Pinned by
`universe_workspace_that_cannot_reresolve_fails_closed` (`:12503`).

**(d) The zero-unit edge.** A run that proves zero units while anything is
unproven proves nothing: `units.is_empty() && unselected.is_empty() &&
!unresolved_ownership.is_empty()` raises the standard unproven-ownership block
(`:1579-1593`). Units merely *unselected* do not count — the M014 elsewhere case
reports skipped rows and stays exit 0.

**The residual asymmetry.** The *human* surface reports the out-of-scope count
(`:680-685`), but `CleanupV1` has no field for it: the JSON DTO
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

Mechanically, in `clean_with_roots_policy_selector_guarded` (`:2510`):

1. `resolve_cleanup_scope` (`:4056`) splits every unresolved participant three
   ways (`split_unresolved_for_boundary`, `:3918-3948`): out-of-boundary
   manifests become informational `out_of_scope` diagnostics; in-boundary
   passengers and scope notes join `unresolved_ownership` as
   reported-but-never-blocking. An unbounded in-boundary `MergeAll` returns
   no units, except on `PerLearnedRoot`, where units are still built so the
   other learned roots can proceed (`:3676-3690`). A finite claim never
   suppresses unit construction. Grouping still sees every resolved
   workspace.
2. The scan-time block sites then attribute. On `PerLearnedRoot`,
   `attribute_learned_root_blocks` (`:523`) skips the proven roots that
   contain an unbounded unknown or a walk diagnostic and proceeds with the
   rest (`:2301-2434`). On every other selection, an in-boundary discovery
   diagnostic or an unbounded claim returns the typed scope block
   (`:2323-2351`). Out-of-boundary participants are already diagnostics.
3. `refresh_combined_universe` (`:4534-4664`) re-applies the boundary rule against
   the fresh workspaces instead of carrying a scan-time tolerated list:
   out-of-boundary and in-boundary passenger/note unknowns stay tolerated; only a
   fresh in-boundary `MergeAll` invalidates the refresh. H-2 rediscovery stays
   combined (mid-run change detection is not poison reporting) — see
   `universe_manifests_stable` (`:3586`) and
   `mid_run_manifest_growth_blocks_remaining_scope` (`:7722`).
4. The output environment is re-verified before every unit dispatch
   (`output_env_matches` `:932`, against a snapshot taken at `:543`); any
   mismatch blocks the remaining units before any further spawn, in every mode
   (Simulate rehearses it).

The machine surface *lost* a field: `CleanupV1.islands` / `IslandV1` are gone.
The key-set test was updated deliberately rather than deleted
(`output.rs:688-698`), so a future field addition fails that test and forces a
conscious contract decision. `unresolved_ownership` is boundary-relevant only
and out-of-boundary poison travels in `diagnostics` as `out_of_scope`
(`DiagnosticCategory::OutOfScope`, `domain.rs`). Exit aggregation is
untouched: `scope_blocked` stays set, so exit 1 falls out structurally.
`-i` lists the selected units and refuses on a boundary block exactly as before
(`list_cleanup_candidates` `:3621`, `listing_offers_rows_with_no_block` `:8799`,
`listing_refuses_blocked_boundary` `:7214`).

**What M015/M016 left behind.** The M015 proof-island certificate and the M016
`--partitioned` flag were removed before publication; the flag and the `islands`
axis never shipped. What carries forward is the certificate's load-bearing
remainder, now the default rule: byte-capability is still the sharp edge; the
environment snapshot and mismatch detector (`snapshot_output_env` `:919`,
`output_env_matches` `:932`) are still re-verified before every unit dispatch;
and the "from the Nth metadata call" race-injection idiom survives as the
module's core test mechanism. History (M015 parity proof, hostile controls) is
in the M015/M016 closure records; the computation, the flag, and the human/JSON
island sections are gone.

### What happens when the proof detects a mid-transaction change?

The candidate is skipped; the run continues to the next unit.

| Change | Line | Message |
| --- | --- | --- |
| Member set changed | `:3831-3836` | "workspace changed before cleanup; skipped: member set changed" |
| Package identity set changed | `:3837-3842` | "…Cargo package identity set changed" |
| Target redirected | `:3855-3864` | "…target changed (was X, now Y)" |
| Build dir changed | `:3865-3874` | "…build-dir changed (was X, now Y)" |
| Group count changed | `:3878-3883` | "…physical output group set changed" |
| Ownership degraded | `:3896-3906` | "ownership changed before cleanup; skipped: output X is now Y" |
| Another workspace now overlaps | `:3925-3940` | "…another discovered workspace (W) now overlaps cleaned output P" |
| Another workspace's source inside the region | `:3945-3961` | "…source tree S of another discovered workspace (W) lies inside cleaned output C" |
| Covering root gone/type/symlink | `:4149-4172` → `:3767-3795` | "preflight changed: …" |
| Source became active | `:4021-4028` | "…source became active" |
| Output became active | `:4070-4075` | "…output became active" |
| Marker invalid | `read_cache_marker` | "Cargo CACHEDIR.TAG is not a regular file…" or "…cache marker signature…" A missing marker is not this row. |

Covered by `RaceRunner`-based tests: `race_target_replacement_skips_before_clean`
`:10713`, `race_covering_root_disappears_skips` `:10955`,
`race_output_becomes_recent_skips` `:10970`,
`race_source_becomes_recent_skips` `:10992`,
`race_marker_disappears_and_changes_skip` `:11186`,
`race_covering_becomes_symlink_skips_and_changes_classification` `:11217`.
The cross-workspace variants use `StagedCargo` instead:
`cross_workspace_overlap_race_into_target_skips_candidate` `:12334`,
`cross_workspace_overlap_race_into_distinct_build_skips_candidate` `:12374`,
`candidate_target_or_build_change_still_skips` `:12588`.
`BuildChangingRunner` covers the build-dir capability flip (Equal → Distinct) in
`simulation_parity_changed_build_dir_and_unsupported_capability_both_skip` `:10847`.
`MetadataMutationRunner` covers a workspace-root change, a newly added member,
and malformed metadata JSON from the second metadata call onward, in
`direct_metadata_refresh_detects_workspace_root_and_member_changes` `:10740`.

### Are two units sharing physical bytes prevented from racing?

**Yes, by construction rather than by locking.** Three independent mechanisms:

1. **Classification.** Two workspaces pointing at the same physical output produce
   one group with two owners, classified `Shared`, failing
   `unit_block_reason_roots:946` for every unit that touches it.
2. **Initial-graph decision.** Overlap present in the *initial* complete graph is
   decided conservatively from that graph alone, before any proof work —
   `initial_shared_overlap_is_decided_conservatively_without_proof` (`:10776`)
   asserts `proof_workspaces_refreshed == 0`, i.e. the gate blocks before the
   proof is even built. A shared pair cannot reach a spawn via either unit.
3. **Fresh re-check.** Proof step 7 (`:5229-5234`) re-derives the graph and
   re-checks that *no other* workspace overlaps the candidate's covering union in
   either direction, including symlink and unresolvable roots the graph cannot
   represent. The unit loop at `:1992` is strictly sequential — no unit spawns
   until the previous spawn has returned.

`PerPathFailRunner` (`:7929`) tests a different property: that one unresolvable
manifest blocks a *sibling* workspace that is perfectly clean — the completeness
property of the third question, not a byte race. The byte-race property is
covered by `StagedCargo`'s multi-workspace fixtures (`:10507`, `:8890`, `:8890`).

### Is deletion by `cargo clean`, by `std::fs::remove_dir_all`, or both?

**By `cargo clean` only.** Verified three ways: `grep -n 'remove_dir_all'
src/cleanup.rs` finds only four hits, all inside the test module (`:8297`,
`:8560`, `:9857`, `:9878`), and the module's own trailing comment `:4032-4034`
says "direct deletion remains prohibited (no `remove_dir_all` in production)";
the only mutation path is the child process at `:3379-3386`; and ADR 001
`:188-220` requires "invokes Cargo rather than recursively deleting output…
Cargo-cleanme never deletes Cargo output trees directly."

**Can a direct filesystem removal bypass Cargo's bookkeeping? No — because there
is none.** Cargo's invariants (lock files, `CACHEDIR.TAG` handling, fingerprint
bookkeeping) stay consistent by construction, and the tool cannot accidentally
delete a `target/` tree Cargo believes is live. The cost is inheriting Cargo's
deletion semantics wholesale, including future changes to what `cargo clean`
removes — the intended trade (ADR 001 `:317`). The module does read the
filesystem (measures, reads `CACHEDIR.TAG` `:4463`, touches mtimes through
measurement) but never writes.

### Worst case if the process is killed mid-transaction

**No cleanup.rs operation is non-atomic in a way that can corrupt a workspace,
because cleanup.rs performs no mutation of its own.** The only mutation happens
inside the `cargo clean` child. Killed before the spawn: nothing happened.
Killed during `cargo clean`: the observable state is a partially emptied target
directory, which Cargo treats as a cache miss and rebuilds; no workspace *sources*
are damaged, because a source tree used as an output root is classified
`Uncertain` upstream and can never be a cleanup target
(`workspace.rs:1533-1536`; test `source_tree_as_output_root_is_never_cleaned` `:12951`). Killed after the spawn but before `measure_union` (`:3478`): the
cleanup happened but no `after_bytes`/`observed_decrease` is reported —
under-reporting, never over-reporting.

The two variables that could redirect a child to the wrong directory are both
pinned: `--target-dir` (`:4293-4294`), `CARGO_TARGET_DIR` (`:515-518`),
`CARGO_BUILD_BUILD_DIR` (`:559-573`). `--locked` (`:559`) prevents a
lockfile update. I found no non-atomic window here that could leave a workspace
in an unintended state.

### Can a symlinked output root redirect a deletion outside the intended scope?

**Within one process, no. Across the proof→spawn window the race is real and the
code says so.**

| Site | Check |
| --- | --- |
| `validate_cleanup_root:2627-2645` | A clean ROOT must be absolute (`:2897-2902`) and a real, non-symlink directory (`:2907-2912`). |
| `covering_is_authorized_roots:836-841` | A symlink allowed root is `Err`. |
| `workspace.rs:1533-1536` | A symlink output root marks the whole workspace `Uncertain` upstream. |
| Proof `:3996-3998` → `prove_covering_roots:3478-3506` | Every covering root re-checked with `symlink_metadata`; a symlink is "preflight changed: covering root became symlink". |
| Proof `:5140-5149` | Symlink/unresolvable *other* roots compared via `provable_output_paths` so they cannot be silently ignored. |
| `measure_union:3723-3741` | Post-clean measurement refuses a path that changed type or became a symlink (`:4498-4500`). |
| Pre-spawn `:2010-2014` | The covering-root proof is re-run at the last moment, immediately before the spawn. |

Tests: `symlink_allowed_root_rejected_and_shared_forbidden` `:9144`,
`symlink_build_identity_skips_entire_unit` `:12122`,
`cross_workspace_symlink_into_candidate_output_fails_closed` `:12406`,
`cross_workspace_symlinked_ancestor_into_candidate_output_fails_closed` `:12476`,
`race_covering_becomes_symlink_skips_and_changes_classification` `:11217`,
`prove_covering_roots_refuses_symlink_swap_with_change_code` `:9377`. The
honest limit is `:1981-1983`: between the symlink check and the child's own
`open()` there is a window, minimized rather than eliminated. Closing it entirely
would require `cargo clean` to re-verify, outside this design.

### Does cleanup ever delete anything outside a workspace's own `target/`?

**No, and the code is stricter than the ADR's framing.** ADR 001 `:131-132` defines
`PrivateBounded` relative to "authorized cleanup boundaries". The implementation
is narrower: `workspace.rs:1726-1732` requires every covering root to be **strictly
below the workspace root**, disjoint from every member source root, with every
universe root represented in the graph. Anything outside the workspace root is
`ExternalUnproven` (`workspace.rs:1739`). An idle one is cleanable when it is a
real artifact directory with Cargo's cache marker and it does not contain a
source tree (§5).

Two secondary facts: the *invocation* is still
`cargo clean --manifest-path <workspace root>`, so what Cargo removes is whatever
Cargo believes belongs to that workspace — the module's job is to ensure that
belief is safe, which it does by proving the union before the spawn and freezing
the target via two independent mechanisms. And `build` output is a distinct root
from `target` inside the same unit (`:4228-4248`), covered by the same
workspace-root rule, with the union deduplicated so an equal build==target counts
once (`equal_and_nested_target_build_are_one_unit_and_one_invocation` `:12292`).

### Is the exit-code behaviour correct?

`main.rs:491-495` returns `1` if `report.failed > 0 || report.scope_blocked.is_some()`.
`report.failed` is incremented only at `:2441` (spawn error) and `:2052` (non-zero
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

**Numbers (verified by grep):** 155 `#[test]` functions; the test module opens at
`:5861` (`#[cfg(test)]` at 5844), so production is everything outside
every `#[cfg(test)]` scope — 5839 lines — and the test module runs 5845–14622
(8778 lines, 60% of the file). One earlier item is test-only but is *not* the
module: the `#[cfg(test)]` helper `runtime_clean_capabilities` at 5658–5661.
No fixture
files are needed: workspaces are built on disk and mtimes backdated so recency
gates run without sleeping.

### Grouped by invariant protected

| Group | Tests (line) |
| --- | --- |
| Authorization cannot promote Uncertain | `idle_external_and_shared_are_authorized_and_uncertain_is_not`; `private_bounded_inside_workspace_is_authorized` `:9026`; `external_unproven_outside_root_never_authorized_by_allowed_root` `:9080`; `symlink_allowed_root_rejected_and_shared_forbidden` `:9143`; `external_outside_root_allowed_via_configured_root` `:10335`; `missing_and_file_allowed_roots_authorize_nothing_but_are_not_fatal` `:9441`; `authorization_infrastructure_failure_scope_blocks_instead_of_per_unit_skip` `:13499`; `external_unproven_skip_code_names_ownership_not_authorization` `:7658`; `ownership_degraded_code_matches_scan_time_vocabulary` `:13602`; `covering_inspect_failure_maps_permission_denied_to_uncertain` `:13586` |
| Ownership gating / unit gate | `gate_blocks_mixed_class_units_in_every_combination` `:10398`; `private_target_with_external_unproven_build_skips_entire_unit` `:11985`; `private_target_with_shared_build_skips_entire_unit` `:12021`; `external_unproven_target_with_private_build_skips_entire_unit` `:12052`; `uncertain_build_identity_skips_entire_unit` `:12080`; `symlink_build_identity_skips_entire_unit` `:12121`; `gate_blocks_unmeasured_and_unmapped_unit_members` `:12261`; `distinct_private_target_and_build_is_one_cleanable_unit` `:11893`; `equal_and_nested_target_build_are_one_unit_and_one_invocation` `:12291` |
| Proof universe completeness | `universe_workspace_that_cannot_reresolve_fails_closed` `:12502`; `cross_workspace_symlink_into_candidate_output_fails_closed` `:12405`; `cross_workspace_unresolvable_root_into_candidate_output_fails_closed` `:12437`; `cross_workspace_symlinked_ancestor_into_candidate_output_fails_closed` `:12475`; `combined_roots_classify_cross_root_output_as_shared_in_every_mode` `:13207`; `scope_note_in_second_root_does_not_block_first_root` `:13258`; `refused_empty_manifest_is_reported_without_blocking_scope` `:9620`; `proof_fails_closed_when_a_member_source_no_longer_resolves` `:9400` |
| Pre-spawn / proof refresh | `revalidation_detects_changed_target_and_skips` `:9515`; `direct_metadata_refresh_detects_workspace_root_and_member_changes` `:10739`; `initial_shared_overlap_is_decided_conservatively_without_proof` `:12548`; `candidate_target_or_build_change_still_skips` `:12587`; `missing_marker_skips_instead_of_failing` `:10398`; `race_marker_disappears_and_changes_skip` `:11185`; `race_covering_root_disappears_skips` `:10954`; `race_covering_becomes_symlink_skips_and_changes_classification` `:11216`; `fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean` `:11009`; `fresh_source_and_output_age_policy_rejects_before_any_cargo_clean` `:11059`; `race_output_becomes_recent_skips` `:10969`; `race_source_becomes_recent_skips` `:10991`; `race_target_replacement_skips_before_clean` `:10712`; `new_manifest_after_proof_blocks_remaining_scope` `:13714`; `prove_covering_roots_refuses_symlink_swap_with_change_code` `:9376`; `missing_output_identity_pair_compares_equal_not_unproven` `:6049` |
| Coverage exclusion (M018) | `a_unit_under_an_unproven_root_is_reported_as_incomplete_coverage` `:7083`; `a_shared_output_with_an_unproven_root_stays_shared_and_is_not_cleaned` `:5652`; `the_coverage_exclusion_removes_candidates_and_names_the_cause` `:7208` |
| Selection policy | `profile_selector_capability_is_bounded_to_qualified_runtime_versions` `:6526`; `package_specs_require_one_authoritative_workspace_identity` `:6543`; `package_selector_with_valid_workspace_index_evaluates_spec` `:13631`; `excluded_workspace_still_makes_nonexcluded_shared_output_non_cleanable` `:11112`; `simulation_parity_changed_build_dir_and_unsupported_capability_both_skip` `:10846`; `policy_dispositions_have_stable_json_names` `:6475`; `ancestry_selection_matches_in_both_directions` `:5976`; `roots_selection_matches_exactly` `:6016`; `outside_selection_is_reported_rather_than_silently_dropped` `:6029` |
| Mode semantics / parity | `preview_is_default_and_simulate_invokes_no_clean` `:7409`; `simulation_candidate_set_matches_execute_preflight` `:8876`; `simulation_parity_missing_and_invalid_markers_both_skip` `:10458`; `simulation_parity_valid_private_reaches_cleanable_with_zero_clean_calls` `:10503`; `simulation_parity_recent_source_and_output_both_skip` `:10552`; `combined_private_roots_keep_preview_simulate_execute_parity` `:13168`; `combined_roots_share_one_ownership_proof_and_simulation_never_cleans` `:13134`; `cli_modes_map_to_preview_simulate_execute` `:6445` |
| Concurrency / cost | `proof_refresh_parallelism_is_bounded_and_results_stay_deterministic` `:13325`; `sequential_and_parallel_refreshes_produce_the_same_workspace_graph_and_disposition` `:13420`; `final_proof_cost_is_linear_in_the_number_of_workspaces` `:13007` |
| Accounting / reporting | `execution_reports_observed_decrease_deduped` `:9265`; `final_report_lists_all_groups_and_deduped_total` `:9939`; `union_accounting_counts_each_output_root_once` `:12608`; `post_clean_disappearing_sibling_is_measured_normally` `:12646`; `post_clean_measurement_uncertainty_fabricates_no_decrease` `:12667`; `stats_account_for_final_ownership_universe_proof_work` `:13096`; `cleanup_progress_is_determinate_through_observer_path` `:11253`; `scan_analysis_total_is_determinate_through_real_path` `:11288`; `blocked_scope_render_lists_unresolved_participants_with_workspace_hint` `:7536`; `blocked_scope_render_bounds_unresolved_participant_listing` `:7601`; `one_invocation_one_result_progress_total_and_no_sibling_row` `:11945` |
| Real Cargo integration | `real_temp_project_preview_and_execute_with_redirected_target` `:9991`; `real_cargo_package_selector_preserves_sibling_workspace_artifacts` `:10184`; `multi_member_private_workspace_can_be_cleaned` `:10309` |
| Selector composition (host-independent) | `a_selector_reaches_the_cargo_command_line` `:13871`; `profile_selector_capability_is_bounded_to_qualified_runtime_versions` `:6527` |
| Root validation / frozen env | `clean_requires_absolute_root` `:9288`; `frozen_env_sets_target_and_build_dir` `:9224`; `frozen_env_pins_the_build_directory_so_an_inherited_redirect_cannot_apply` `:13072`; `collapse_roots_fails_closed_when_a_root_no_longer_resolves` `:9331`; `violated_admission_premise_blocks_with_zero_cargo_spawns` `:9538`; `cleanup_root_symlink_with_trailing_slash_is_refused` `:9306` (`#[cfg(unix)]`) |
| Misc | `cleanup_reason_codes_have_stable_contract_names` `:6496`; `source_tree_as_output_root_is_never_cleaned` `:12951`; `another_workspaces_source_tree_inside_the_cleaned_region_is_never_cleaned` `:12703`; `proof_failures_distinguish_a_change_from_an_unproven_ownership` `:13043`; `cross_workspace_overlap_race_into_target_skips_candidate` `:12334`; `cross_workspace_overlap_race_into_distinct_build_skips_candidate` `:12374` |
| Scoped proof default (M017 / ADR 007) | `scope_note_does_not_block_in_boundary_execute` `:7935`; `simulate_and_preview_predict_without_spawning_or_blocking` `:8088`; `out_of_anchor_poison_does_not_block_anchor` `:8033`; `refused_passenger_rides_along_without_blocking` `:8125`; `redirected_outputs_skip_both_sides_without_blocking` `:8182`; `nested_outputs_skip_at_unit_gate_with_zero_spawns` `:8366`; `metadata_failure_blocks_boundary_with_zero_spawns` `:6784`; `symlinked_output_produces_no_unit_while_sibling_cleans` `:8474`; `mid_run_growth_blocks_remaining_scope_with_reported_note` `:8528`; `proof_refuses_where_stale_universe_would_proceed` `:8576`; `passenger_host_never_cleans_alone_after_redirect` `:8612`; `environment_change_blocks_remaining_units` `:8686` + `environment_change_probe` `:8711`; `listing_offers_rows_with_no_block` `:8799`; `listing_refuses_blocked_boundary` `:6697`; `empty_proof_universe_blocks_listing` `:7331`; `unresolved_scope_note_is_reported_without_blocking_any_mode` `:7454`; `the_candidate_listing_is_the_engines_own_unit_set` `:6686`; `the_listing_never_spawns_a_clean` `:7297`; `a_candidate_row_states_when_it_cannot_be_cleaned` `:7367`; `blocked_listing_detail_names_participants_and_hints_workspace_membership` `:5907`; `mid_run_manifest_growth_blocks_remaining_scope` `:7722`; `universe_stability_predicate_detects_growth_that_naive_stub_misses` `:7693`; `build_dir_move_detected_by_full_env_check_but_missed_by_target_only_naive` `:7652` |

### What each fake runner exists to catch

The highest-value mapping in the module: each runner is a purpose-built
counterexample generator.

| Fake | Mechanism | Unique failure mode it catches |
| --- | --- | --- |
| `FakeCleanupRunner` `:4734` | Synthetic `locate-project`/`metadata` JSON; deletes `artifact.bin` on non-dry-run cleans; `unresolved_manifest` fails one manifest. | The baseline: that a real clean changes the filesystem and the reported decrease matches. The only fake making post-clean measurement non-trivial. `unresolved_manifest` drives the scope-block path. |
| `ChangingTargetRunner` `:7782` | First `metadata` returns the base target; **every later** one a different `target_directory`. | A target redirected by Cargo's *own resolution* between scan and proof — the TOCTOU failure at the module's heart, caught by a proof that trusted the scan's cached `OutputSet`. |
| `RaceRunner` `:1498` | Arbitrary mutation closure on the **second and later** `metadata` calls — precisely the scan→proof window. Optional `second_target`/`second_build`. | Filesystem changes landing *between* two different Cargo invocations. The general race injector: covering-root deletion (`:8888`), mtime bump to now (`:8154`, `:8154`), marker removal or content change (`:8154`), covering root replaced by a symlink (`:8154`), target replacement (`:8154`). |
| `PerPathFailRunner` `:7441` | `locate-project` fails for any manifest path containing `"bad"`; everything else resolves cleanly. | **Partial resolution** — the dangerous shape is one unresolvable manifest plus one perfectly cleanable workspace, and the temptation to clean the cleanable one. Asserts `unresolved_ownership == 1`, `results.is_empty()`, and a `scope_blocked` render. The direct test of §9's incomplete-universe answer. |
| `BuildChangingRunner` `:9137` | `build_directory` starts equal to `target_directory`, becomes distinct on later `metadata` calls. Explicitly does *not* consume a metadata call for `clean`. | A build-dir capability flip (`Equal` → `Distinct`) mid-transaction, where the *shape* of the affected output changes rather than its location. Also guards a subtle fake bug: a fake counting a `clean` as a `metadata` call would corrupt the call-index arithmetic. |
| `StagedCargo` `:9633` | Multi-workspace Cargo; `stage(index, from_call, target, build)` changes output from the Nth `metadata` onward; `fail_metadata_from`; `on_clean` hook mutates the filesystem *during* the clean; `removes_on_clean`; `dry_run_calls()` separates preview from real clean. | The general N-workspace instrument. Cross-workspace contamination (one workspace's change affecting another's proof), per-workspace metadata failure at a chosen call index, and mutation *between* proof and spawn. The `on_clean` hook is what makes the post-spawn window testable at all. |
| `ParallelProbeRunner` `:9899` | Wraps `StagedCargo` with an active/peak counter and a 4 ms sleep on `metadata`. | **Unbounded parallelism** — if the pool were unbounded or mis-chunked, `peak` would exceed `PROOF_REFRESH_CONCURRENCY_CAP`. Also asserts the peak equals what is reported in `counters`, i.e. that the *meter* is honest, not just bounded. The sleep is what makes `peak >= 2` non-flaky. |
| `MetadataMutationRunner` `:9938` | Wraps `StagedCargo`; from the **second** `metadata` call onward mutates the returned JSON: change `workspace_root`, append a member to `packages`+`workspace_members` (also writing a real manifest file), or emit non-JSON. | The three ways a workspace's *identity* changes without its paths changing: root moved, membership grew, Cargo's own output unparseable. A proof comparing only paths, or trusting cached JSON, misses all three. |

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
separator assembly (`:335`), no unjustified POSIX-shebang executable written
into a fixture (`:361`), no raw byte file name that needs Linux (`:462`), no
platform-specific `dua_core::Entry` literal (`:59`) — are not triggered by
anything here: no PATH is built, no shebang is used, no byte-literal file name
is created, and all fixtures are constructed through `std::fs` in Rust.

Within `cleanup.rs` the platform guards are narrow and correct: `#[cfg(unix)]`
appears eight times — `:6588`, `:6781`, `:6926`, `:7001`, `:8561`, `:9330`,
`:9603`, `:9677` — all on symlink-manipulating tests, which is right since
creating a symlink and asserting `symlink_metadata(...).file_type().is_symlink()`
are the platform-sensitive operations. The three real-Cargo tests (`:7895`,
`:7542`, `:8616`) carry **no platform guard** and depend on the host Cargo
supporting the flags cleanup passes.

### Honest gaps

1. **The positive `allowed_output_roots` path is unverified end to end.** The
   only test supplying a non-empty `allowed_output_roots` for a group that passes
   the ownership filter is `external_outside_root_allowed_via_configured_root`
   (`:8362`) — and it asserts the group is **skipped**. No test shows a
   `PrivateBounded` group with covering roots outside every clean root becoming
   `Cleaned` once an allowed root is configured. Given `config.toml:37-38` calls
   the field "operationally redundant" this is consistent, but it leaves the
   positive branch of `:1079-1084` unverified while `:1166-1173` advertises the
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
   is rendered in the human report (`:712-717`) but has no field in `CleanupV1`
   (§9). A JSON consumer cannot distinguish "the boundary is clean" from "the
   system is clean".

**The installer-fixture question.** [The overview](overview.md) §11 records the project's
recurring lesson — "a green test proves only that its own premises hold" — and
`check-fixture-portability.py`'s docstring
(`scripts/check-fixture-portability.py:39-47`) names the same failure: whether
"a substituted tool is actually the one the subject resolves" and whether
"a case's pass condition proves the intended branch" are both *not* checked
statically. Does that risk exist here? **Partly, in a narrower form.**

- The *class* of risk is present in the real-Cargo tests. A test like `:7895`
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
  (`:4834`), which tests the version parser in isolation rather than the host
  version. Treat the three real-Cargo tests as environment-dependent and confirm
  they are not silently short-circuiting on the CI lanes.

---

## 11. Review checklist

1. **Any change reaching `:2206-2217` must have a live `proof` from `:1835`.**
   Nothing may read `unit.*` for a mutation decision afterwards; the spawn-arm
   `CleanResult` literals should cite `proof.*` exclusively.
2. **`covering_is_authorized_roots:1167-1169` must remain the first thing that
   inspects anything.** Moving the ownership check after path validation would
   let a future edit return `true` for `ExternalUnproven`. Guarded by `:1262`
   and `:4`.
3. **The five `PrivateBounded` gates (`:1167`, `:1301`, `:2379-2380`, `:2654`, `:3943`)
   must stay ahead of their `covering_is_authorized_roots` calls** (`:1194` is a
   per-group call that assumes private). This is the C003 unit invariant.
4. **Error strings feed the machine contract only at the refresh boundary.**
   `proof_skip_code` (`:3797`) classifies pass-through Cargo/discovery strings
   by substring; proof gates themselves carry explicit codes
   (`ProofFailure::new`), so rewording a `format!` in
   `final_cleanup_proof_roots` cannot reclassify a `CleanupReasonCode`. When
   touching the refresh boundary or the "changed identity"/"vanished" cases,
   check `:2821-2823`.
5. **A new `CleanupReasonCode` or `PolicyDisposition` variant must be added to
   its contract test** (`:5031`, `:4144`) *and* to `output.rs:195` / `:277-288`.
   Four reason codes and one disposition are currently missing from their tests.
6. **The universe is shared, so a `ProofUniverse` failure is a run-wide scope
   block, not a unit failure.** Touching `hoisted.get()` (`:2198`) or the
   `get_or_insert_with` at `:2005` flips §9's answer from a whole-run
   block to per-unit skips.
7. **`refresh_candidate` is the difference between production and the public
   wrappers.** `:2215` passes `true`; `:2033` and `:2033` pass `false` (via
   `final_cleanup_proof`; `execute_pre_spawn_decision` delegates through it). A
   refactor unifying the call sites must not drop the per-candidate
   re-resolution.
8. **`cargo --version` is a real spawn at `:4364`, outside the proof**, gated on
   `selector.is_some()` (`:1834-1838`). Any new runtime probe should follow the
   same gating so a zero-selector run keeps its spawn count at
   locate+metadata only.
9. **`min_reclaimable_bytes` is checked twice on different numbers** — scan bytes
   at `:2118`, fresh proof bytes at `:1887`. Removing the second check would let a
   unit that *shrank* between scan and spawn pass a size policy.
   `fresh_size_policy_rejects_shrunk_output_before_any_cargo_clean` (`:11010`)
   covers exactly this.
10. **`frozen_env` (`:5452`) is the only thing between an inherited
    `CARGO_BUILD_BUILD_DIR` and a silent redirect.** Both refusal branches
    (`:4216-4223`, `:3858-3867`) are load-bearing; covered by
    `frozen_env_sets_target_and_build_dir` (`:9224`) and the M5/M9 test
    (`:10074`). Likewise `--offline --locked` (`:3886-3887`) are unconditional
    and must not become conditional; a networked cleanup path is a behaviour
    change, not a fix.
11. **Post-clean measurement failure must not fabricate bytes.** The `Err` branch
    at `:2512-2531` sets `after_bytes: None`, increments `diagnostics`, and keeps
    `outcome: Cleaned` with `MeasurementFailed`. Guarded by
    `post_clean_measurement_uncertainty_fabricates_no_decrease` (`:12667`).
12. **Adding a filesystem deletion to this module would be a contract-level
    regression.** There is none in production (`:5858-5858`) and ADR 001
    `:188-220` forbids it. Any `fs::remove_*` in cleanup.rs production code
    should fail review outright.
13. **The parallelism cap (`:3322`) and the meter's honesty.** If
    `ProofRefreshMeter` stops counting, `proof_metadata_peak_concurrency` becomes
    a fiction while the refresh still works.
    `proof_refresh_parallelism_is_bounded_and_results_stay_deterministic` (`:13325`)
    asserts meter-equals-reported.
14. **Determinism under parallel refresh is load-bearing for report ordering.**
    The refresh sorts by root; `render()` re-sorts by size then path.
    `sequential_and_parallel_refreshes_produce_the_same_workspace_graph_and_disposition`
    (`:11460`) keeps both honest.
15. **`config.toml:37-38`'s "operationally redundant" claim should be revisited.**
    It holds because `PrivateBounded` requires covering roots below the
    *workspace* root (`workspace.rs:1532-1538`), but the positive
    `allowed_output_roots` branch (`:1280-1285`) and its advertised remediation
    (`:1127-1134`) have no end-to-end test. Add one or soften the comment.
16. **The public wrappers with no production caller are a growing dead-code
    surface** — `clean` `:1945`, `is_authorized` `:1543`,
    `covering_is_authorized` `:1572`, `unit_block_reason` `:1835`, plus
    `final_cleanup_proof` `:4784` and `execute_pre_spawn_decision` `:5432`. Each
    is a place where a future edit can diverge from the live path with no compile
    error. Mark them clearly as test/consumer surface or delete them.
17. **The ADR 007 boundary rule has three homes that must not drift:**
    `split_unresolved_for_boundary` (`:3918`), `unbounded_blocking_count`
    (`:3984`), and `boundary_discovery_diagnostic_count` (`:4007`). A finite
    claim is `classify_output_claims` (`:451`); a Full-cleanup root block is
    `attribute_learned_root_blocks` (`:523`). The engine and the interactive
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
    `CleanupSelection::ExcludeRoots` (`:130-135`) is a *narrowing* filter: it
    composes with any declared selection (`:164-169`), it is applied after
    ownership classification (`:1951-1961`), and it can only remove. A refactor
    that applies it earlier — to the roots, or to discovery — is the ADR 006
    defect: an out-of-scope workspace that shares an output root would become
    invisible, and its bytes would be promoted from `Shared` to `PrivateBounded`.
    The reason code it produces (`SkippedIncompleteCoverage`, `:382`) is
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
