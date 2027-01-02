# Workspace — Cargo resolution, physical grouping, and cleanup units

> Component deep dive · part of the [architecture overview](overview.md)

`src/workspace.rs` — 8069 lines: 2856 production, 5193 inline `#[cfg(test)]`,
102 `#[test]` functions. The test module begins at `workspace.rs:2877`.

It is the bridge between "we found some `Cargo.toml` files" and "we know which
physical bytes we are allowed to touch". Everything downstream of it — grouping,
measurement, cleanup units, and the ownership vocabulary `cleanup.rs` authorizes
against — is downstream of the picture it builds.

---

## 1. Responsibility

**Owns:** turning a flat list of discovered manifest paths into a *proven* set of
physical output groups with an ownership class, measured once each, assembled
into per-workspace cleanup units.

The production half imports exactly three things from the crate
(`workspace.rs:8-12`): `domain::*` for the whole shared vocabulary,
`progress::{ProgressObserver, ScanPhase}` to report gate transitions without
knowing the renderer, and `traverse` — path helpers (`traverse::absolute_or_raw` at `workspace.rs:38`,
`traverse::canonical_or_raw` at `workspace.rs:483`, `traverse::path_is_symlink`
at `workspace.rs:418`, `:1908`), target measurement
(`traverse::measure_many_targets` at `workspace.rs:2405`, with
`traverse::TargetStats` at `:2410`), and source activity
(`traverse::inventory_member_roots_activity` at `workspace.rs:2854-2856`).
Plus four fully-qualified `crate::domain::elapsed_nanos` uses
(`workspace.rs:701`, `:803`, `:2283`, `:2409`).

**Does not own:**

- **Activity / inactivity.** Source recency comes from `traverse::workspace_member_activity`
  (`workspace.rs:2280`); byte sizing and output recency come from
  `traverse::measure_many_targets` (`workspace.rs:2405`). This module decides
  *whether to ask* and *what the answer means for a group*, never the answer.
- **Deletion.** Nothing here removes a byte. `cleanup.rs` invokes `cargo clean`.
- **Cargo configuration semantics.** The module doc states it outright
  (`workspace.rs:8`): it never reimplements Cargo's config merge rules, it asks
  Cargo. The only parsing of Cargo output is JSON — with exactly one narrow
  parse of a Cargo *message* (§4, `believed_workspace_manifest`).
- **Reporting.** This module produces `PhysicalOutputGroup`; the report-facing
  `EligibleOutputGroup` is built in `main.rs:2159-2168`.

**The workspace → cleanup edge is one-way, and in this file it is test-only.**
The production half of `workspace.rs` contains *zero* references to
`crate::cleanup`. The two calls are at `workspace.rs:5004` and `:6077`
(`crate::cleanup::covering_is_authorized`), both inside the test module,
asserting that source-overlapping groups are refused even by the most
permissive caller.
So the dependency direction that [the overview](overview.md) calls out is
`cleanup → workspace` in production (`src/cleanup.rs:3976` resolves,
`src/cleanup.rs:4027` groups, `src/cleanup.rs:4032` analyses, `cleanup.rs:4042` builds
units, `src/cleanup.rs:4312` refreshes a root manifest, `src/cleanup.rs:4850` re-maps
groups, `src/cleanup.rs:4883` reduces the covering union, `src/cleanup.rs:5232` reads
member roots) plus a test-only back-reference. There is no cycle and no
production import from `workspace` into `cleanup`.

Call sites in the read-only scan: `main.rs:1938` (runner), `main.rs:1939`
(`resolve_workspaces`), `main.rs:2127` (`build_groups`), `main.rs:2143`
(`analyze_groups`).

---

## 2. Public surface

Twenty-nine public items: twenty-six types and functions, plus three public
methods. Nothing else in the file is reachable from outside.

### Process / IO

| Item | Signature | Contract |
|---|---|---|
| `ProcessOutput` | `struct { success: bool, code: Option<i32>, stdout: Vec<u8>, stderr: Vec<u8> }` (`:22-27`) | A cargo subprocess result. Raw `Vec<u8>` on both streams, so a non-UTF-8 filename in cargo's output cannot break the decoder. Failed locate/metadata stderr is converted to a bounded causal excerpt (`workspace.rs:336-346`). |
| `CargoRunner` | `trait { fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput> }` (`:29-31`) | The project's only external-process boundary. No supertraits, no associated types. |
| `SystemCargoRunner` | `struct SystemCargoRunner;` (`:63`) | The real implementation. Zero-sized. |
| `refresh_workspace_from_root_manifest` | `(root_manifest: &Path, runner: &dyn CargoRunner, counters, diagnostics, observer) -> Option<ResolvedWorkspace>` (`:44-61`) | Re-resolve one *known* root directly through `cargo metadata`: one process, no `locate-project`. Never discovers anything. Used by the cleanup final proof (`src/cleanup.rs:4312`). |

### Resolution

| Item | Signature | Contract |
|---|---|---|
| `resolve_workspaces` | `(manifests: &[PathBuf], runner, counters, diagnostics, observer) -> Vec<ResolvedWorkspace>` (`:596`) | Thin wrapper: `resolve_workspaces_with_coverage(..).workspaces`. Read-only scan entry point. |
| `resolve_workspaces_with_coverage` | same params `-> ResolutionCoverage` (`:988-1327`) | The real implementation: bulk-parallel locate plus grouped metadata with a sequential emulation (§4). Also returns the *unresolved* set, which is what makes the destructive scope fail-closed. |
| `enclosing_workspace_root` | `(dir: &Path, runner: &dyn CargoRunner) -> Option<PathBuf>` (`:740-758`) | **ADR 009.** The workspace that encloses `dir`, by asking Cargo: `cargo locate-project --workspace` run *in* the directory, with **no** `--manifest-path`. `None` for "there is no enclosing workspace" — which Cargo signals by failing, and which is a normal answer here, not an error. |
| `working_directory_scope_roots` | `(dir: &Path, runner: &dyn CargoRunner) -> Vec<PathBuf>` (`:764-773`) | **ADR 009.** The two roots the operator's position contributes to the maintenance scope: the enclosing workspace, when there is one, and the directory itself. |
| `capability_from_metadata` | `(had_build_field: bool, target: &str, build: Option<&str>, env_set: bool) -> CargoCapabilities` (`:260-278`) | Pure state machine over metadata evidence. No IO. |
| `clean_capabilities_from_version` | `(version: &str) -> CargoCleanCapabilities` (`:286-305`) | Exact-string allowlist of Cargo versions whose `cargo clean` selector behaviour was qualified. |
| `UnknownDisposition` | 3-variant enum (`:543-552`) | Failure-class attribution for one unresolved manifest: `PassengerOf { named_manifest }`, `ScopeNote`, `MergeAll`. |
| `attribute_unknown` | `(participant: &UnresolvedOwnershipParticipant, workspaces: &[ResolvedWorkspace]) -> UnknownDisposition` (`:562-588`) | Pure failure-class attribution. No spawns, no mutation, no counter or diagnostic changes. |

### Grouping

| Item | Signature | Contract |
|---|---|---|
| `outermost` | `(roots: &[PathBuf]) -> Vec<PathBuf>` (`:1788-1806`) | Collapse a root set to its minimal non-nested antichain, sorted. The primitive that makes "counted once" possible. |
| `build_groups` | `(workspaces: &[ResolvedWorkspace]) -> Vec<RawGroup>` (`:2068-2097`) | Union-find over canonical physical roots; assigns an `OutputOwnershipClass` to each connected component. |
| `RawGroup` | `struct { physicals, covering, display, owners: Vec<usize>, ownership, source_overlap, nested_source_overlap }` (`:2100-2117`) | Pre-measurement group. `owners` are indices into the caller's `workspaces` slice, not IDs. |
| `has_artifact_entries` | `(path: &Path) -> Option<bool>` (`:2121-2124`) | `Some(true)` if the directory has ≥1 entry, `Some(false)` if empty, `None` if unreadable. One `read_dir` + one `next()`. |
| `GroupAnalysisInput` | `struct { group: RawGroup, owner_workspaces: Vec<ResolvedWorkspace> }` (`:2126-2129`) | **Dead.** Declared, never constructed, never referenced anywhere in `src/` or `tests/`. `analyze_groups_detailed` does not take it — see §7. |
| `workspace_member_roots` | `(ws: &ResolvedWorkspace) -> Vec<PathBuf>` (`:2131-2136`) | Member `source_root`s, deduped, passed through `outermost`. Also used by `src/cleanup.rs:5232`. |
| `GroupSkipReason` | 7-variant enum (`:2140-2148`) + `detail(self) -> &'static str` (`workspace.rs:2151-2161`) | Why a group produced no candidate. Full table in §7. |
| `GroupOutcome` | `struct { group: RawGroup, measured: Option<PhysicalOutputGroup>, skip: Option<GroupSkipReason> }` (`:2170-2174`) | One per input group, in input order. Exactly one of `measured`/`skip` is `Some`. |
| `analyze_groups_detailed` | 8 params `-> Vec<GroupOutcome>` (`:2575-2607`) | **The real implementation.** Fail-fast gate pipeline. |
| `analyze_groups` | identical params `-> Vec<PhysicalOutputGroup>` (`:2613-2643`) | **Delegates** to `analyze_groups_detailed`, drops outcomes with no `measured`, sorts by bytes descending then `display_path`. Used by the read-only scan. |
| `map_workspace_groups` | `(ws: &ResolvedWorkspace, groups: &[RawGroup]) -> Vec<usize>` (`:2658-2660`) | The inverse direction: which group indices this workspace's `OutputSet` can touch. |

### Units

| Item | Signature | Contract |
|---|---|---|
| `AffectedGroup` | `struct { display, covering, ownership, kinds: Vec<OutputRootKind>, measured, skip }` (`:2703-2712`) | One physical group as seen *through one workspace's* output set. |
| `AffectedGroup::kind_label` | `(&self) -> String` (`:2716-2730`) | `"target"`, `"build"`, `"target+build"`, or `"output"` when there are no kinds. **Not compile-checked** — the final `_` arm at `:2667` catches any future kind instead of failing the build. |
| `CleanupUnit` | `struct { workspace_idx, id, root, root_manifest, output, capability, groups, unmapped, covering, bytes }` (`:2740-2753`) | One `cargo clean` invocation's full footprint. |
| `CleanupUnit::fully_measured` | `(&self) -> bool` (`:2757-2759`) | `unmapped.is_empty() && groups.iter().all(\|g\| g.measured.is_some())`. |
| `build_cleanup_units` | `(workspaces, outcomes: &[GroupOutcome]) -> Vec<CleanupUnit>` (`:2767-2838`) | One unit per workspace that has ≥1 measured affected group. |

---

## 3. The CargoRunner seam

```rust
pub trait CargoRunner: Sync {                              // workspace.rs:29
    fn run(&self, cwd: &Path, args: &[OsString]) -> io::Result<ProcessOutput>;
}
```

One method. No associated types. The `: Sync` bound is what makes
`std::thread::scope` legal in the bulk resolution phases below: one
`&dyn CargoRunner` is shared across worker threads, exactly as
`CleanupRunner: Sync` (`cleanup.rs:936`) already allows for the parallel proof
refresh (`cleanup.rs:2952`). All six production `&dyn CargoRunner` sites
(`:46`, `:513-520`, `:590`, `:703`, `:756`, `:1078`) share through the bound; the
pre-existing `WorkspaceCleanupAdapter` (`cleanup.rs:4065-4079`) stays valid
because the trait it adapts from is already `Sync`.
`WorkspaceCleanupAdapter` (`cleanup.rs:4065-4079`) implements `CargoRunner` over
a `&dyn CleanupRunner` so `cleanup.rs` can reuse this module's resolver without
inheriting its unbounded trait. Identical method signatures, matching bounds.

Because `run` takes `&self`, stateful fakes need interior mutability: this file's
own doubles use `AtomicU64` (`CountingRunner`, `:3671`) and `Mutex`
(`RecordingRunner`, `workspace.rs:7289`). Every test double is field-read-only or
synchronized, so all of them satisfy the bound with no changes.

### What `SystemCargoRunner` actually runs

`:63-111`. `SystemCargoRunner::run` delegates to `run_cargo_probe` (`:97-111`),
which builds the child through `cargo_command` (`:70-74`):
`std::process::Command::new("cargo")` plus `.current_dir(cwd)`. The parent
environment is inherited, so Cargo honors `CARGO_TARGET_DIR` and
`CARGO_BUILD_BUILD_DIR` exactly as the cleanup claim selector reads them. The
`metadata`, `locate-project`, and `--version` probes use the bounded timeout
capture (`cargo_probe_output`, `:139`); every other argv uses `.output()` —
which captures both streams as `Vec<u8>` and blocks. A non-zero exit is **not**
an error: it becomes `ProcessOutput { success: false, code: Some(n), .. }` and
the caller decides. An `io::Result::Err` (cargo absent from `PATH`, permission
denied on the binary) is the only transport-level failure.

Test fixtures isolate ambient redirects through the test-only
`run_cargo_probe_isolated` (`:120-137`), which removes `CARGO_TARGET_DIR` and
`CARGO_BUILD_BUILD_DIR` before spawning. `IsolatedCargoRunner` (`:2939`) uses it
so a CI sandbox's global override cannot redirect a fixture out of its
temporary tree; production deliberately inherits both variables so the probe
and cleanup agree.

Three subcommands, all built by the module:

| Subcommand | argv | Built at |
|---|---|---|
| locate | `locate-project --workspace --manifest-path <manifest>` | `:621-629` |
| metadata | `metadata --offline --locked --no-deps --format-version 1 --manifest-path <root_manifest>` | `:729-740` |
| locate-in-place | `locate-project --workspace` — **no** `--manifest-path` | `:695-698` |

The third shape is ADR 009's, and the missing option is the point. The
child's working directory is the operator's directory and Cargo walks up from
there to the nearest manifest, so the answer is "the workspace that owns the
place I am standing". `--manifest-path` would name a manifest to report on
rather than a place to search from, so it would answer for a manifest instead
of for the operator's position (`workspace.rs:691-694`).

`cwd` is the manifest's own parent in the first two cases (`:655-658`,
`:719-722`), and the operator's directory in the third.
Because `--manifest-path` is resolved by the *child*, and the child's cwd is the
manifest's parent, a relative manifest would be composed against the wrong
directory — the `fixture/Cargo.toml` + cwd `fixture/` defect documented at
`workspace.rs:33-36` and fixed by `manifest_path_for_cargo` (`:37-39`), which
lexically absolutizes against the process cwd without resolving symlinks.
`cleanup.rs` adds `--profile` / `--package` and a frozen environment via
`run_with_env` on its own trait; `cargo clean` builds its command through
`workspace::cargo_command` (`cleanup.rs:1414`), not through the resolver.

### Why this trait costs 5053 lines of tests

Every external process crosses this one method, so a fake can substitute for all
of Cargo. The test doubles in this file — `IsolatedCargoRunner` (`:2939`),
`FailingCargo` (`:3100`), `RelativeMemberRunner` (`:3331`), `FakeCargo` (`:3392`),
`JsonRunner` (`:3477`), `RootTargetRunner` (`:3554`), `CountingRunner`
(`:3671`), `MemberFirstFails` (`:3989`), the scenario-local `RecordingRunner`
(`:4309`, `:7289`, `:7924`), `SplitRunner` (`:4390`), `FailMetadata` (`:4508`),
`CountingFailRunner` (`:4588`), `SleepRunner` (`:4657`), `OrderRunner`
(`:4733`), `TwoWsRunner` (`:4818`), `FailFirstRunner` (`:4887`),
`BelievesRunner` (`:5007`), `BelievesOrphanRunner` (`:5108`),
`RefusedRunner` (`:5342`), `MetadataFailRunner` (`:5387`), `RefusingRunner`
(`:7979`), `BrokenRunner` (`:7997`), `GarbageRunner` (`:8009`), and
`FixedRunner` (`:8030`) — plus `ForwardFixture` (`:7250`), the recording fixture
for the real-argument-shape case, and a large number of hand-built
`ResolvedWorkspace` values exercise resolution, grouping, and units with no
subprocess at all. That is the seam paying for itself, and it is the same seam
[the overview](overview.md) names as cross-cutting invariant 5.

**The honest cost.** A trait that broad is a contract with a large surface, and
`FakeCargo` is a *model* of Cargo, not Cargo. It answers `locate-project` with a
fixed root for every input, so it cannot represent a member and a root resolving
differently; it cannot represent a real `cargo metadata` failure mode, cargo's
config merge, or a `build_directory` that only appears under a nightly flag. A
green test against `FakeCargo` proves the module's logic over the premises
`FakeCargo` encodes, and nothing else — the project's own standing lesson, from
`plans/registry.md`, is that *a green test proves only that its own premises
hold*.

That risk is not hypothetical in this file, and the module has already been
corrected for it. `a_relative_root_resolves_the_same_workspaces_as_its_absolute_spelling`
(`:7351`) uses `IsolatedCargoRunner` and the *real* Cargo, with the reason stated
in its own doc comment (`:6444-6449`): a stub that ignores the manifest path
would not have detected the C015 defect. The test module's most recent
deliberate design choice is therefore to add a *real*-Cargo case and a premise
assertion (`RecordingRunner` asserts `!seen.is_empty()` at `workspace.rs:7330-7333` with the
message "the locate path was never exercised, so nothing was proven") rather
than to trust the fake.

---

## 4. Metadata resolution

`resolve_workspaces_with_coverage` (`:934-1273`) resolves in bulk phases, not
in one sequential loop: locate runs bounded-parallel over all manifests
(`:830-832`), manifests group by located root first-seen-first (`:837-863`),
one metadata runs bounded-parallel per group (`:868-879`), and a sequential
emulation replays manifest order over the precomputed results (`:900-1065`).
Cargo has no batch metadata mode, so batching still means in-process
deduplication — but the subprocess wall time, not the spawn sequence, is now
parallel. There is exactly one deliberate semantic delta from the old
sequential loop, and it is spawn accounting only (see below); coverage sets,
diagnostic order and content, workspace order, and the unresolved ledger are
identical by construction.

### The enclosing workspace of the operator's directory (ADR 009)

`enclosing_workspace_root` (`:699-717`) and `working_directory_scope_roots`
(`:723-732`) answer a question the bulk resolver never asked: *which
workspace owns the directory the operator is standing in?* It is not the bulk
resolver's job — that one resolves a manifest it was given — so it is a
separate, single-purpose call.

The enclosing workspace is **not optional**. A member directory's manifest
sits *above* the member, so a root at the member cannot discover it, and an
operator standing in `workspace/crates/member/src` expects that workspace's
output to be reclaimed exactly as `cargo clean` would. The anchor already
admits that workspace in both directions (`CleanupSelection::Ancestry`); this
is the discovery half of the same rule.

Every failure mode — a transport error, a Cargo refusal, an unparseable
answer — yields "no enclosing workspace", and the working directory remains a
scope root on its own. The worst case is therefore that the enclosing
workspace is not cleaned, never that something is cleaned without proof.

### The resolution phases

1. **Wave-1 locate, in parallel (`workspace.rs:684-734`, worker `locate_one` at `:641`).**
   A discovered manifest is located in this wave when no other discovered
   manifest's directory is a strict ancestor of its directory
   (`wave1_indices`, `:816`). Path ancestry only schedules the spawn. It
   never marks a manifest covered. The wave runs in input-order chunks of
   [`resolution_concurrency`] (`:572`, capped at
   `RESOLUTION_CONCURRENCY_CAP = 4`, `:570`) and joins in order. The worker
   classifies into `LocateOutcome` (`:608`): transport failure,
   Cargo-reported failure, unparseable stdout, located root, or lost worker
   slot. A lost slot degrades to a deterministic spawn-failure diagnostic.
2. **Wave-1 metadata, in parallel (`metadata_one` at `:743`).** One spawn per
   distinct located root, `--offline --locked --no-deps --format-version 1`.
   A successful result names the manifests it covers
   (`manifests_named_by_successful_metadata`, `:902`), compared with
   `canonical_manifest_key`. A failure, a transport error, or an unparseable
   result covers nothing. The classification discards its diagnostics; the
   emulation is the only publisher.
3. **Wave-2 locate, then metadata for new roots (`:981-983`).** A manifest that
   was not in wave 1 is located only when no successful wave-1 metadata
   result names it. Sibling members whose workspace-root manifest was not
   discovered are both in wave 1, because neither directory contains the
   other. A nested manifest metadata does not name is located here. New
   roots get one metadata spawn; a root wave 1 already located does not.
4. **Emulation, sequential (`:1021-1022`).** The manifest loop replays
   per-manifest decisions over the precomputed results. Diagnostics,
   coverage, workspace order, and the unresolved ledger stay those of the
   sequential loop. The allowed delta is which locate processes spawned.
   - **Locate accounting (`:1028`).** A manifest that was located increments
     `cargo_locate_calls`, including one the fast path then reuses. A covered
     member that was never located does not.
   - **Fast path (`:1033`).** If the manifest is already in `member_to_root`
     and that root is in `cache`, count `deduped_workspace_hits` and stop.
     Coverage was recorded when the workspace was created; the fast path
     does not record it again.
   - **Locate outcomes.** Transport (`could not start`), Cargo-reported
     failure, unparseable stdout, and a lost worker slot each push the same
     `Warning` / `CandidateUncertain` diagnostic, in input order.
   - **Covered without a locate.** A manifest successful metadata named, and
     that this pass did not locate, is a dedup hit once its workspace is in
     the cache. If it is the first manifest of that workspace in input
     order, it is still the metadata trigger, so workspace order does not
     move.
   - **Workspace cache.** A located root already known: count a dedup hit,
     register the manifest, stop. No metadata process.
   - **Metadata trigger.** First manifest of a root: account one metadata
     call plus the recorded wall time, then
     `complete_workspace_from_metadata` (`:1298-1307`) with this manifest as the
     diagnostic path.
   - **Repeat triggers of a failed root** reuse `failed_templates`
     (`:1149`): one accounted metadata call, one diagnostic, no second
     spawn.

### What changed about spawn counts, and what did not

Metadata is still one spawn per distinct canonical workspace root, plus
re-accounting (not re-spawning) for repeat triggers of failed roots.
`cargo_metadata_calls`, `cargo_failures`, `unique_workspaces`,
`deduped_workspace_hits`, workspace order, diagnostic order and content, and
the unresolved set stay those of sequential evaluation.

Locate does not. A workspace whose root manifest was discovered pays one
`locate-project` for that root. Members metadata names are not located, in
either input order (`n_member_workspace_requires_one_metadata_regardless_of_order`,
`:4122-4123`). Sibling members whose root manifest is absent from the input are
still both located, because ancestry is not membership
(`repeated_members_invoke_metadata_once`, `:3495`): two locates, one
metadata. A nested manifest metadata does not name is located
(`nested_non_member_is_located_when_metadata_does_not_name_it`). A failed
metadata result covers nothing, so the members are still located
(`metadata_failure_does_not_cover_member_manifests`).
`shared_failing_root_reaccounts_metadata_per_manifest_from_one_spawn`
(`:4410`) still pins one actual metadata spawn and two accounted calls.
`resolution_overlaps_locate_spawns` (`:4488`) proves wave-1 spawns overlap
(peak concurrency ≥ 2 on multi-core hosts), and
`mixed_locate_and_metadata_failures_keep_manifest_order` (`:4556`) pins
diagnostic order. `cargo_locate_calls` counts spawned locates. It is a
stderr `--stats` counter, not a machine-contract field.

### Does a member manifest short-circuit a nested metadata call?

Yes — through the group structure rather than through discovery order. All of
a workspace's manifests locate (possibly to the same root), exactly one group
forms, and one metadata runs against the **root** manifest. If a member's
locate *fails*, nothing is seeded for it and the later root manifest's success
still repairs the coverage for the members it lists:
`failed_member_first_is_cleared_by_later_authoritative_workspace_metadata`
(`:3812`) asserts `coverage.unresolved.is_empty()` **and**
`cargo_failures == 1` — the failed attempt's diagnostic is deliberately *not*
retracted.

A member can cause a second, independent resolution only when `locate-project`
reports a genuinely different root, in which case two workspaces and two metadata
calls are correct. When membership *conflicts*, first-writer-wins in group
first-seen order applies and the conflict is neither detected nor reported;
combined with the fast path, a manifest mapped to the wrong root is never
re-located in that pass. No test covers a genuine conflict.

### Failure handling

One bad manifest never aborts anything. Every failure path is `continue`, so the
loop keeps going and the scan degrades to a partial result. Diagnostics are
`Warning` + `CandidateUncertain` and accumulate in the caller's vector; the
counters split the concepts — `cargo_failures` counts subprocess problems,
`unresolved_ownership` counts uncovered manifests (`domain.rs:319-321`).

Metadata-parse failures mirror the locate ones (`complete_workspace_from_metadata`
(`:1309-1490`) handles transport at `:1119-1136`, Cargo-reported failure at
`:1138-1157`, and parse failure at `:1163-1182`). Two further `None` cases inside
the same function: a relative
`workspace_root` from Cargo (`:1391-1408`) and a member whose physical source root
cannot be established (`:1211-1235`) — the latter drops the *whole workspace*, not
just the member, because a member without a source root would make the
`PrivateBounded` source-disjointness test meaningless. Only the first three
kinds count as Cargo failures; the last two record diagnostics without one —
and the repeat-trigger template (`MetadataFailure`, `:785-788`) carries that distinction so
replays account identically.

For non-zero Cargo exits, `cargo_failure_reason` (`:306-335`) keeps up to three
non-empty stderr lines in a 480-byte UTF-8-safe excerpt. Line breaks are
collapsed, terminal controls are removed, and truncation is marked. This keeps
the useful `Caused by:` context Cargo often places after its generic first line
without embedding unbounded stderr in diagnostics. Failure presentation never
changes the exact unresolved-manifest set.

### `ResolutionCoverage` and `UnresolvedOwnershipParticipant`

`ResolutionCoverage` (`domain.rs:220-224`) = `workspaces` + `unresolved` +
`discovered_manifest_count`. `UnresolvedOwnershipParticipant`
(`domain.rs:207-216`) = `{ manifest, stage: &'static str, reason: String,
capability: UnknownCapability, located_manifest: Option<PathBuf> }`, where
`stage` is one of `"locate"`, `"metadata"`, `"identity"`, and `capability` is
`RefusedByCargo` or `Unproven` (`domain.rs:194-203`). `located_manifest` is
the root manifest locate named for a metadata failure (`src/workspace.rs:1223`,
`src/workspace.rs:1263`, copied at `src/workspace.rs:1297`). It is absent when
locate never succeeded. It is not serialized. Cleanup uses it to build one
output claim per located workspace (ADR 010); a participant without it is an
unbounded claim.

Populated at `:1017-1058`: every discovered manifest not in `authoritative_coverage`
becomes one entry. The `reason` is found by scanning `diagnostics` **backwards**
for the last one whose `path` equals the manifest (`:1024-1031`), falling back to
"no successful Cargo workspace metadata covered this manifest". Sorted by path,
then deduped on the canonical key (`:1047-1058`).

**Stage and capability are recorded where the diagnostic is pushed, not parsed
back out of the message.** Each failure branch inserts its own
`(stage, capability)` pair into `unresolved_stage` as it pushes the diagnostic:
transport, unparseable output, and a lost worker record `("locate", Unproven)`
(`:873`, `:895-900`, `:913`); a Cargo-reported locate failure records
`("locate", RefusedByCargo)` (`:885-888`); the unreachable "no resolution group"
branch records `("identity", Unproven)` (`:951`); metadata failures record
`("metadata", Unproven)` (`:1918`, `:1004-1012`). The ledger reads that map back with
`("identity", Unproven)` as the fallback (`:1032-1044`). The rationale is in the
comment at `:1032-1034`: a copy-edit to a diagnostic must not silently
reclassify the stage or the merge behavior. Pinned by
`unresolved_stage_is_recorded_not_parsed_from_message` (`:3233-3235`), whose premise
is a diagnostic containing neither "locate-project" nor "metadata" — a message
substring match would have labelled it "identity".

**This is the safety hinge.** Per ADR 001's C004 clarification
(`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:217-229`):
because cargo-cleanme delegates configuration
semantics to Cargo, it cannot prove that an uncovered manifest does not overlap
another workspace's output. So CargoPreview, Simulate and Execute **fail closed
for the proof boundary** while an in-boundary participant remains — no `cargo
clean`, not even `--dry-run`.

> **The boundary is the selection, not the discovered universe.** ADR 007 §1–§4
> and M017 replaced the earlier whole-scope block: an unresolved manifest
> **outside** the boundary is reported as an `out_of_scope` diagnostic and
> **never blocks**. An in-boundary unknown owner is a finite output claim
> when locate named the workspace and `finite_output_directories` can account
> for every config and environment source (`src/cleanup.rs:274-400`); units that
> miss that claim proceed, and units that intersect it are
> `skipped_output_claim`. An unbounded claim still blocks the current
> boundary. On `--full` that boundary is the proven learned root (C047).
> `split_unresolved_for_boundary` is `src/cleanup.rs:3844-3874`, and
> `out_of_anchor_poison_does_not_block_anchor` fails by construction against
> the old whole-scope rule.

`resolve_workspaces` (`:555-563`) discards the `unresolved`
vector, which is exactly why the doc comment at `:783-786` says its
partial-result behaviour is "intentionally unchanged" and the read-only scan
stays tolerant.

**Failure-class attribution classifies; cleanup decides whether to block.** A
Cargo refusal stays in `unresolved` for reporting. Outside the selected boundary
it becomes an `out_of_scope` diagnostic; inside, it is a passenger when Cargo
names a resolved workspace or a scope note otherwise. Both dispositions are
report-only (`src/cleanup.rs:3862-3871`).

`attribute_unknown` (`src/workspace.rs:562-588`) returns `PassengerOf` when a
refused manifest names a workspace resolved in this run, otherwise `ScopeNote`
(`believed_workspace_manifest`, `src/workspace.rs:486-499`). Other failure
classes return `MergeAll`; cleanup blocks them only while the manifest may
still be active (`src/cleanup.rs:3862-3867`). The capability is recorded at
failure time, never inferred from message text. Missing or truncated workspace
names fail closed to `ScopeNote` (`src/workspace.rs:558-587`).

Pinned by `misconfigured_member_with_resolved_parent_still_blocks_but_attributes_as_passenger`
(`src/workspace.rs:5005-5105`),
`attribute_unknown_merges_every_unproven_class` (`src/workspace.rs:5095`),
`attribute_unknown_reports_refused_manifest_as_scope_note_without_naming_evidence`
(`src/workspace.rs:5228-5251`),
`attribute_unknown_assigns_refused_believed_manifest_to_resolved_island`
(`src/workspace.rs:5252-5303`), and
`attribute_unknown_with_unresolved_named_parent_is_scope_note_not_passenger`
(`src/workspace.rs:5304-5320`).

### Progress

Resolution reports through the observer only, and only sparsely:
`observer.workspaces_resolved(1)` per unique workspace (`:1025-1027`) and
`observer.cargo_failure()` for every failed Cargo command. The TTY renderer
keeps this failure total separate from filesystem discovery diagnostics; it
does not display diagnostic text or paths. There is no `units_total` for the
resolution phase — only analysis announces a determinate total.

---

## 5. Capability probing

Two independent probes answer two different questions.

### `capability_from_metadata` (`:219-237`) — "what did this Cargo tell me?"

`CargoBuildDirCapability` (`domain.rs:116-125`) is a four-state answer about
whether a *separate* build directory exists:

| `had_build_field` | `build` | `env_set` | Result | Reading |
|---|---|---|---|---|
| false | any | false | `Unavailable` | Pre-1.91 stable Cargo: `build_directory` did not exist, and no env evidence contradicts it. |
| false | any | true | `Unknown` | Field absent **but** `CARGO_BUILD_BUILD_DIR` is set in our environment. Absence is not proof. |
| true | `None` | any | `Unknown` | Field present but empty/null — malformed. |
| true | `Some(b)`, `b == target` | any | `Equal` | Modern Cargo; build and target are the same directory. |
| true | `Some(_)` | any | `Distinct` | Modern Cargo; two real directories. |

The two raw booleans travel alongside in `CargoCapabilities`
(`:221-225`, `domain.rs:128-132`) so downstream code never has to re-derive them.

`had_build_field` is detected by a **JSON field pattern** over the whole stdout
(`:1160-1162`, `stdout_str.contains("\"build_directory\":")`) rather than by
serde. It cannot be a serde field, because serde's `Option<String>`
(`RawMetadata::build_directory`, `:202-203`) collapses "field absent" and
"field null" into the same value, and the two cases need different answers.
The pattern is deliberately *not* a bare `build_directory` substring: a package
name or path containing that text must not flip `Unavailable` to `Unknown`
(the reason is recorded at `:1160-1161`, defect L-5).

The `Unknown` arm exists because of ADR 001 §3
(`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:54-64`): *"Absence of `build_directory` is never blindly
treated as proof that a configured nightly build directory does not exist."*
The env probe (`cargo_env_build_dir_set`, `:215-217`) is the only evidence that
can contradict absence, and it reads **our** process environment, not the child
cargo's. If the two differ the answer is wrong in the `Unknown` direction, which
is the safe direction. Four tests cover the table: `:2872`, `:2878`, `:2886`,
`:2891-2897`.

### `clean_capabilities_from_version` (`:245-264`) — "may I pass selectors to `cargo clean`?"

```rust
let profile_selector = matches!(version,
    "1.89.0" | "1.90.0" | "1.91.1" | "1.92.0" | "1.93.1"
  | "1.94.1" | "1.95.0" | "1.98.1" | "1.99.0");
let package_selector = matches!(version, "1.98.1" | "1.99.0");
```

**Why version sniffing exists at all.** This is feature detection for Cargo
*behaviour*, not a floor check. The comment at `:228-229` is explicit:
"Selector capabilities are qualified against real Cargo behavior, not the
cargo-cleanme crate MSRV. Unknown/future versions are deliberately false." The
crate's own MSRV is 1.89 (`Cargo.toml:5`), yet `1.88.0` → false and `2.0.0` →
false: the gates track what was empirically observed from a real `cargo clean`,
per M008D's closure record
(`plans/closure/artifact-discovery-cleanup/008d-status.md:26-27`: configured
`build.target` and explicit `--target` package dry-run outputs agree for 1.98.1
and 1.99.0, and the hosted Linux/macOS/Windows and Rust 1.89 gates passed).

**The qualification lifecycle (M011D).** This table used to be a bare allowlist
whose only evidence was a characterization script that defaulted to
`1.89 1.91 1.92 stable` and was wired into nothing. Nothing connected it to the
hosted matrix, so a version could be added, removed, or left behind with no
signal at all — and because the table fails *closed*, no signal was needed for
correctness. That is precisely why the drift was invisible: correctness and
verifiability are different properties, and only the second one was missing.

`release/selector-qualification.json` is now the single machine-readable
authority, holding three deliberately separate lists: `profile_selector`,
`package_selector`, and `exploratory`. Four artifacts are proved to agree by
`scripts/check-selector-qualification.py`:

| Artifact | Role |
| --- | --- |
| `release/selector-qualification.json` | the authority; profile, package, and exploratory held apart |
| `clean_capabilities_from_version` | what the product actually does, and therefore what gets proved |
| `.github/workflows/qualify-cargo-selectors.yml` | the hosted matrix, naming toolchains explicitly so a dropped version is detectable |
| `scripts/qualify-cargo-selectors.sh` | the real-Cargo assertions, consuming the policy rather than carrying a second copy |

Two properties are worth stating because both are the non-obvious direction. The
matrix names its toolchains **literally** rather than reading the policy at run
time — reading it would make a missing version impossible to detect, which is the
defect the gate exists to catch. And `exploratory` is structurally incapable of
becoming a claim: a leaked entry is rejected by both the checker and
`exploratory_toolchains_are_never_promoted_by_accident` (`:2973`), and the hosted
exploratory job is `continue-on-error` so a stable-Cargo regression is reported
without reading as a product regression.

`read_cargo_record`'s sibling here is the same idea in the updater: a support
claim that cannot fail its own check is decoration.

The asymmetry between the two selectors is the substantive part.
`package_selector` is gated to exactly the two releases where the
*configured* `build.target` discrepancy was resolved — the comment at `:239-244`
bounds it to "exact tested releases where configured and explicit target
dry-runs agree". `profile_selector` covers a wider, older set.

Consequences, all verified in `cleanup.rs:4611-4626`: `1.96.0` → both false;
`1.99.1` → both false; `1.99.0-nightly` → both false; `"unknown"` → both false.
`runtime_cargo_release` (`cleanup.rs:5605-5633`) shells `cargo --version`,
takes whitespace token 1, and **returns `CargoCleanCapabilities::default()` —
all false — on any failure whatsoever**. So a user on an old, new, nightly, or
absent Cargo gets the reduced behaviour: the clean still runs, just without
`--profile` / `--package` selectors, i.e. at whole-target scope rather than a
narrower one. Safe and boring, never broken. That is the whole design intent of
this function.

### The build-directory version boundary

`CargoBuildDirCapability` splits at Cargo 1.91 (`domain.rs:117`:
"Pre-1.91 metadata without `build_directory`"; ADR §3 lines 60-62). Note this
1.91 boundary is expressed as a *metadata field* observation, not a version
match — the code never parses a version to decide it, which is why it survives
nightlies and future releases. Only the clean-selector gates use version
strings.

---

## 6. Physical grouping

The central idea: many *logical* output roots (one per workspace, up to two
kinds each) collapse into few *physical* groups, and each physical group is
measured once.

### `outermost` (`:1788-1806`)

Sort, dedup, then sweep: skip a candidate already contained in a kept root;
otherwise evict any kept root the candidate contains; push; final sort. Result
is the minimal antichain under path-prefix containment — a deterministic,
idempotent reduction used in four places: per-group `covering` (`:1998`),
`workspace_member_roots` (`:2135`), and the cleanup unit's deduplicated union
(`:2813`), plus `src/cleanup.rs:4883`.

### `build_groups` (`:2068-2097`)

1. **Node collection (`collect_nodes`, `:1860-1927`).** Per workspace, for each of
   `output.target` and `output.build` (an identical target/build physical pair is
   pushed once, `:1874-1879`): `is_symlink` -> mark the workspace uncertain and
   record known aliases, with no node (`:1883-1887`); `!exists` -> nothing, and
   *not* marked (`:1888-1890`), because a missing directory has no bytes to share;
   an existing root without `physical_path` -> mark uncertain and record known
   aliases (`:1896-1899`); otherwise push `Node { ws, physical }`. The collector
   also adds each owned package's canonical non-symlink `target/` directory,
   unless that physical root is already present (`:1905-1924`).

2. **Union-find (`union_groups`, `:1929-1980`).** For each node, union it with its
   nearest already marked ancestor path; identical physical paths are unioned too.
   This connects every comparable pair through the chain of marked ancestors,
   without an all-pairs comparison. `contains` (`:1555-1557`) is equality or a
   path-component `starts_with` test; equality counts, as its doc says
   (`workspace.rs:1554`).

3. **Components → groups (`classify_group`, `:1983-2066`).** `physicals`
   sorted+deduped (`:1992-1994`), `owners` sorted+deduped (`:1995-1997`),
   `covering = outermost(physicals)` (`:1998`), `display = covering[0]`
   (`:2000-2003`).

4. **Classification (`:2004-2056`),** in this exact order:

| Condition | Class |
|---|---|
| `source_overlap`: a covering root contains a resolved member source root, lies inside a resolved or on-disk source tree, or lies in a nested package other than an owned conventional `target/`; a conventional source-directory name also overlaps — **except** a covering root that is exactly a resolved workspace's own output directory (`workspace.rs:1607-1615`) | `Uncertain` |
| `owners.len() > 1` | `Shared` |
| single owner is in `uncertain_ws` | `Uncertain` |
| single owner, every covering root `strictly_below(ws.root)`, and the group overlaps **none** of the unrepresentable roots' known aliases | `PrivateBounded` |
| single owner, inside the root, but the group **does** overlap an unrepresentable root's known aliases | `Shared` |
| single owner, some covering root outside the workspace root | `ExternalUnproven` |

#### The package-directory rule has two directions

The rule that refuses an output root because it holds a *package directory*
runs in two directions, and only one of them was ever a defect.

| Direction | Shape | Verdict |
|---|---|---|
| the output root lies **inside** a package directory | `other/target`, where `other` is a package the universe does not contain, or `other/assets` for any resolved or unresolved package | Refused — **unless** the root is exactly an owned conventional `<package>/target` (`workspace.rs:1681-1714`). `cargo clean --target-dir <root>` removes everything under the root, so the victim package's checked-in sources go with it. This is C044's D1, and the rule stays. |
| a package directory lies **inside** the output root | `root/nested/Cargo.toml` | Refused — **unless** the directory is Cargo's own `cargo package` staging area. |

**The inverse direction consults every resolved workspace and includes its root.**
`nested_package_overlap` (`workspace.rs:1681-1714`) refuses a covering root
inside any resolved workspace's package tree, not only the group's owner's, and
walks up to and including that workspace's root, so a custom `build.target-dir`
directly inside a root package (`<ws>/assets`) is refused too. The one exemption
is an owned conventional `<package>/target` of any resolved workspace — a
member, a refused nested package, or the workspace root itself
(`conventional_target_roots`, `:1665-1674`; `owned_package_roots`, `:1722-1728`;
`is_owned_conventional_target`, `:1731-1736`). Ordinary `target/` directories
stay cleanable while an arbitrary path inside a package is not. `classify_group`
calls the check at `:2035-2036`, and the preflight proof mirrors it against the
fresh universe (`src/cleanup.rs:5157-5169`).

The second direction is the one this module *measures* rather than infers
(`workspace.rs:2472-2498`): the discovery does not descend into an output
root, so a nested package is never resolved and never enters the universe,
and the classification cannot see it either — it works from the resolved
universe. The measurement is where the shape has to be caught.

**Cargo's own staging area is not a package directory.** `cargo package`
stages the crate it is about to publish under `<target-dir>/package/`, and
Cargo removes that area with the rest of the target directory. The
measurement tells the two apart — a manifest beside a sibling regular file
named for that exact manifest name plus `.orig` (case-sensitive, so a
case-variant sibling does not prove staging) is Cargo's signature for a
directory it made — so a target directory that holds build output and a staging
area stays eligible (`traverse.rs:352-375`, `workspace.rs:2469-2471`). A
directory that cannot be read, or one that has not finished being written, is
**not** provably staging, and is refused.

#### A workspace's own output directory is exempt from the source-tree clause

`classify_group` decides source overlap in one place
(`workspace.rs:2013-2029`), and the source-tree clause is one of its four
alternatives. A covering root that is **exactly** a resolved workspace's own
output directory — its `target` or its `build`, physical or logical
(`is_workspace_output_path`, `workspace.rs:1607-1615`) — is exempt from
that clause: Cargo's metadata named it, so it is build output by
construction rather than by inference.

The exemption is deliberately narrow. The other three alternatives are
untouched, and two of them name the *victim* package rather than the
covering root: the conventional-source-directory name and the on-disk
containment check still refuse a root that lives inside another package's
source tree, so a `target-dir` pointed into a source tree stays refused
(`workspace.rs:2017`, `:2028`).

The exemption exists because a nested **independent** workspace's own target
directory can sit inside an enclosing workspace's source tree — under a
`tests/` directory, say. The overlap is incidental: the enclosing
workspace's `cargo clean` cannot reach it, and the directory holds build
output rather than sources. Without the exemption the same directory is
cleanable when it is selected on its own and refused when it is reached
through the enclosing scope, and the operator's answer would depend on
which spelling they used.

The same exemption is applied at the spawn-time re-proof
(`src/cleanup.rs:5189-5190`), so a directory judged eligible at sizing time
is judged the same way at the moment of the spawn.

5. **Sort by `display` (`:2095`).**

**The load-bearing detail: exclusivity is decided per group (M-1).** A root that
contributes no node — a symlink, or one with no physical identity — is invisible
to the union-find, yet it can still point into a group. So the graph is
incomplete, and the code refuses to let a group that *could* contain those bytes
claim `PrivateBounded`.

The mechanism is two small functions plus one comparison:

- `uncertain_root_aliases` (`:1817-1837`) enumerates the *known aliases* of a
  root with no provable identity: always the declared logical spelling, plus
  the symlink's resolved target when the link can be read and the target
  canonicalized. A link *into* a group's covering must block that group, and a
  purely logical check would miss it.
- `group_overlaps_uncertain` (`:1843-1847`) returns true when any known alias
  contains, or sits inside, a covering root — either direction means
  `cargo clean` on the covering could destroy the other workspace's bytes.
- The classification consumes it at `:2046`:
  `inside_root && !group_overlaps_uncertain(&covering, &uncertain_aliases)`.

**This used to be a global flag.** An earlier shape computed
`exclusivity_unproven = !uncertain_ws.is_empty()` and let one unrepresentable
root anywhere demote *every* disjoint group to `Shared`. M-1 made the check
per group: a group disjoint from every known alias of every unrepresentable
root keeps its claim, and only an *overlapping* group loses it. Both shapes
are pinned: `another_workspaces_unrepresentable_root_blocks_a_private_claim`
(`:6091`, unix-only) is the overlapping case, and
`disjoint_groups_stay_private_despite_a_far_away_unrepresentable_root`
(`:6119`) is the disjoint case — the latter fails on the old global flag and
passes on per-group overlap.

Note the residual asymmetry: a single-owner group whose covering root lies
*outside* the workspace root still gets `ExternalUnproven` even when an
unrepresentable root overlaps it, because that arm is guarded by `inside_root`
(`:2042-2056`). An idle external artifact directory is cleanable when the
cache marker holds; an allow-list entry is not what admits it. `Uncertain`
stays uncleaned.

`strictly_below` (`:1723-1724`) exists because `contains` is inclusive: grouping
*needs* equality, but an artifact must sit strictly inside its workspace, so the
workspace root itself can never be an output root. `is_conventional_source_dir`
(`:1505-1509`) is a name-based backstop for `target-dir = "src"`; its doc comment
states the design rule: it "can only ever *withhold* a cleanup, never authorize
one."

### `has_artifact_entries` (`:2121-2124`)

`fs::read_dir(path).ok()?` then `entries.next().is_some()`. One syscall pair. It
exists because `analyze_groups_detailed` must reject empty and missing output
*before* any source walk or deep sizing (`:2200-2230`) — sizing a tree is the
expensive step, and a `read_dir` returning no entries is a complete negative
answer for the price of one directory read. The trade-off is in the signature:
`Option<bool>` cannot distinguish "empty" from "unreadable", and the caller folds
the `None` case into `missing_all` (`workspace.rs:2217`), so an **unreadable** covering root is
reported as `MissingOutput` rather than as a diagnostic. That is a real, if
narrow, regression against `output_root`'s own care ("Unreadable is not absent",
`:377-404`); the window is small, since `read_dir` needs only read permission on
the directory itself, but it is the one place where fail-closed reporting is
weaker than the rest of the module.

### `workspace_member_roots` (`:2131-2136`)

Member `source_root`s, sorted, deduped, `outermost`-reduced. Two reasons members
participate, not just the workspace root:

1. **Source-activity coverage.** ADR §9 (`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:117-123`): "A
   workspace is protected by recent source activity in any workspace member."
   `workspace_source_activity` (`:2780-2798`) walks every member root and returns
   `Ok(true)` on the first `Recent`, `Err(())` on the first uncertainty.
   `out_of_tree_member_is_included_and_protects` (`:6947`) is the test — a member
   outside the workspace directory still protects.
2. **Source/output disjointness.** `build_groups:1424-1429` tests every member's
   `source_root` against every covering root. A target dir that contains a
   member's sources is a misconfiguration that would delete the project.

The `outermost` reduction matters for a nested layout: a workspace whose members
are `ws/` and `ws/inner/` must not have `ws/inner/` walked twice, and `inner`'s
own entries are already covered by the `ws/` walk.

---

## 7. Group analysis

### `GroupAnalysisInput` is not an input

`analyze_groups_detailed` (`:2575-2607`) takes `workspaces: &[ResolvedWorkspace]`
and `groups: Vec<RawGroup>` as separate parameters. `GroupAnalysisInput` (`:2126-2129`)
is never constructed and never referenced in `src/` or `tests/`. The real inputs
are the two slice parameters plus `clock_start`, `clock_cutoff`, `recency`,
`counters`, `diagnostics`, `observer` — six more, which is why the function
carries `#[allow(clippy::too_many_arguments)]` (`:1734`) and threads cross-phase
state explicitly.

`analyze_groups` (`:2613`) is the delegating wrapper: same eight parameters,
calls the detailed form, keeps only `measured`, and sorts by
`(bytes desc, display_path)`.

### Gate order

Documented at `:2176-2179` as existence/type → artifact presence → source
activity → deep sizing. The implementation, in order:

**Stage 0** — announce the total (`:2588`):
`observer.units_total(ScanPhase::Analysis, groups.len())`.

**Stage 1 — cheap presence (`:2210-2228`).** Probe every `covering` root per group,
building `group_has_entries` and `group_missing_all`. All-empty groups bump
`empty_no_output_skipped` + `observer.empty_skipped()`; all-missing groups bump
`missing_output_skipped`. Nothing expensive runs for either.

**Stage 2 — source activity, once per workspace (`:2257-2308`).** Two fail-fast
skips before any walk: a workspace with no existing output (`:2265-2273`), and one
whose every group is already empty (`:2310-2315`). Otherwise
`workspace_source_activity(ws, &all_outputs, clock_start, clock_cutoff)` at
`:2280`: `Ok(true)` → `active_skipped += 1` + `observer.active_skipped()`;
`Err(())` → mark `ws_source_uncertain` and push an `Error` /
`CandidateUncertain` diagnostic (`:2296-2305`) — note the severity, unlike
almost everything else in the module. `all_outputs` (`:2237-2248`) is every workspace's `physical_path` (or
`logical_path` when there is none), so a source walk never counts the project's
own artifacts as source activity.

**Stage 3 — pre-skip survivors (`:2317-2377`),** first match wins:

| Order | Condition | `GroupSkipReason` | Counter |
|---|---|---|---|
| 1 | no covering root had an entry, and all were missing/unreadable | `MissingOutput` | `missing_output_skipped` (stage 1) |
| 2 | no covering root had an entry, at least one was readable-and-empty | `EmptyOutput` | `empty_no_output_skipped` (stage 1) |
| 3 | any owner's source is recent | `ActiveSource` | `active_skipped` (per group, stage 3) |
| 4 | any owner's source is uncertain | `UncertainSource` | `uncertain_skipped += 1` |
| 5 | `ownership == Uncertain` | `UncertainOwnership` | `uncertain_skipped += 1` |

Arm 5 additionally emits the source-overlap diagnostic when `g.source_overlap`
(`:2340-2362`): *"output root … contains a workspace source tree, not a build
artifact; it is not sized and not eligible for cleanup"*. The comment above it
gives the reason — the user configured `target-dir` that way and must be told,
rather than being met with silence.

The overlap test walks **every** resolved workspace's members, not just the
group's own owner. `cargo clean` removes whatever is under the covering root, so
a *second* resolved project whose sources live inside it is destroyed just as
surely as the owner's own; consulting only the owner's `members` ratified exactly
the shape the check exists to refuse — an outer workspace whose output directory
was not literally named `target`, containing a real nested project, lost four
files with exit 0 and no diagnostic. The preflight proof closes the same gap
independently at `src/cleanup.rs:4940-4949`.

**Stage 4 — deep sizing (`:2395-2413`).** One bounded pool, one call:
`traverse::measure_many_targets` at `:2405` over `(survivor_position, covering_path)` pairs.
Wall time → `output_sizing_nanos`. Results are re-indexed into a
`HashMap<usize, TargetStats>` (`:2410-2413`), so parallel completion order is
irrelevant.

**Stage 5 — aggregate per group (`:2380-2572`).** Sum `bytes` and `entries` with
`saturating_add` (`:2443-2444`), take the max `newest` mtime, and — critically —
**break and mark uncertain if any contributing root is uncertain or missing from
the result map** (`:2436-2452`). A partial measurement is never promoted. Then,
in order:

| Condition | Outcome |
|---|---|
| any contributor uncertain | `UncertainMeasurement` + `Error` diagnostic (`:2453-2468`) |
| a covering root reports a nested package directory | `UncertainOwnership` + diagnostic (`:2472-2500`) |
| `entries == 0` | `EmptyOutput` (`:2501-2511`) |
| `newest.is_some_and(\|t\| t >= clock_cutoff)` | `ActiveOutput` (`:2519-2530`) |
| otherwise | **survivor** → `PhysicalOutputGroup` (`:2531-2570`) |

Every branch, including the early-skipped ones at `:2421-2432`, calls
`observer.unit_completed(ScanPhase::Analysis)` exactly once, which is what makes
the analysis progress bar determinate. The survivor branch also fires
`observer.group_measured(bytes)` (`:2534`) and
`observer.reportable_group(&g.display, bytes)` (`:2563`).

### Clock handling

`clock_start` and `clock_cutoff` come from the caller; `main.rs:2131-2140` computes
`clock_cutoff = scan_start - recency` and turns an overflow into
`AppError::Config`.

**The `recency: Duration` parameter is accepted and deliberately ignored**
(`:2547-2550`):

```rust
// `recency` is deliberately not consulted here: the inactivity window is
// applied by the caller through `clock_cutoff`. Accepting a duration and
// ignoring it invited the belief that the policy lived here.
let _ = recency;
```

`analyze_groups` forwards it unchanged (`:2628`). A deliberate API wart, and the
comment explains why it was kept.

The output-recency predicate is `t >= clock_cutoff` (`:2519`). Because
`clock_cutoff = clock_start - recency` with an unsigned recency, the cutoff is
never later than `clock_start`; a future-dated timestamp is therefore at or
after the cutoff and still counts as active. The second disjunct this predicate
once carried was subsumed and removed (`:2513-2518`). The identical predicate
lives in `traverse.rs:335`, so source and output agree on what "recent" means. ADR §9 (`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:121-123`): "A physical output group
is protected by recent activity anywhere in that group. When a shared physical
group is recent, all owners are protected" — which is what arm 3 and this stage
jointly implement for multi-owner groups.

### `PhysicalOutputGroup` vs `EligibleOutputGroup`

**This module produces only `PhysicalOutputGroup`** (`src/domain.rs:286-300`), with
`covering_roots`, `owners: Vec<WorkspaceId>`, and `uncertain`. It never
constructs `EligibleOutputGroup`; that flattening happens in `main.rs:2159-2168`,
which drops `covering_roots` and `uncertain` and maps `owners` to
`workspace_roots`. The distinction is the scan's report-facing projection versus
the internal working type.

`SizeMetric` is chosen at compile time, not runtime (`:2537-2546`):
`Allocated` on `unix`/`windows`, `Apparent` everywhere else.

### `GroupSkipReason` — the "why is my project not in the report" table

`detail()` (`:2151-2161`) is the user-facing text.

| Variant | `detail()` | Produced when |
|---|---|---|
| `MissingOutput` | `output directory is missing` | No covering root yielded a dir entry, and every root was missing or unreadable (`:2255-2256`). |
| `EmptyOutput` | `output directory contains no artifacts` | Every covering root was readable and empty (`:2257-2258`), **or** a measured group aggregated to `entries == 0` (`:2501-2511`). |
| `ActiveSource` | `workspace source activity is recent` | Any owner's member source was touched at/after the cutoff (`:2265-2271`). |
| `UncertainSource` | `workspace source activity could not be established` | Any owner's member walk returned `Err(())` (`:2273-2277`). |
| `UncertainOwnership` | `output ownership could not be established` | `g.ownership == Uncertain` — symlinked root, unresolvable identity, or source overlap (`:2278-2304`). |
| `UncertainMeasurement` | `output activity or size could not be established` | A covering root's stats were uncertain or absent from the result map (`:2436-2468`). |
| `ActiveOutput` | `output activity is recent` | Newest mtime in the group is at/after the cutoff, or in the future (`workspace.rs:2519-2520`). |

### `GroupOutcome` and `map_workspace_groups`

`GroupOutcome` (`:2170-2174`) is one entry per input group, in input order, with
exactly one of `measured` / `skip` set. Its reason for existing is in the comment
at `:2181-2183` and ADR C003 (`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:207-212`): a workspace-level
cleanup decision must be able to *name* the sibling physical group that blocks
the whole unit, rather than silently dropping one group from a multi-group
`OutputSet`.

`map_workspace_groups` (`:2658-2659`, with `map_workspace_groups_indexed` at
`:2662-2699`) is the many-to-many inverse. Why
many-to-many:

- **one group → many workspaces.** A `Shared` group's single `cargo clean` from
  workspace A's perspective affects bytes workspace B also claims.
- **many groups → one workspace.** A workspace with a distinct `target/` and
  `build/` yields two groups (`:5324`, `distinct_sibling_target_build_measured_once_per_root`).
- **nested/equal roots collapse.** Both kinds pointing at the same physical path
  resolve to one group index, deduplicated by `!idxs.contains(&gi)` (`:8`).

It skips roots that are symlinks, missing, or have no `physical_path` (`:2608-2613`)
— precisely the roots `build_groups` never made a node for, so the mapping is
total over the graph. Output is sorted by group display path (`:2248-2249`).
`src/cleanup.rs:4850` uses it during final revalidation to compute the
`fresh_covering` union that `outermost` then reduces (`src/cleanup.rs:4883`).

---

## 8. Cleanup units

Unit-of-atomicity is the concept: **one `cargo clean` invocation is the
transaction**, so the unit must describe everything that invocation can touch.
ADR C003 (`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:201-214`): "One Cargo clean invocation is
authorized as a workspace-level CleanupUnit covering the complete resolved
OutputSet that the invocation can affect. Every physical group touched by that
OutputSet must independently satisfy the destructive ownership and authorization
boundary before Cargo clean may run. A PrivateBounded target group cannot
authorize a sibling build group that is ExternalUnproven, Shared, Uncertain, or
unauthorized."

### `AffectedGroup` (`:2642-2651`)

A `RawGroup` re-expressed through *one* workspace's lens: the same
`RawGroup.display` / `covering` / `ownership`, plus `kinds` — the
`OutputRootKind`s of this workspace whose `physical_path` appears in
`o.group.physicals` (`:2351-2358`). Both kinds appear when target and build
collapse into one physical group; the test asserts
`kinds == [Target, Build]` and `kind_label() == "target+build"`.
`kind_label()` (`:2655-2669`) sorts Target before Build, dedups, and falls back to
`"output"` for the empty case.

**The label builder is not compile-checked.** The sort key at `:2356-2359`
*is* exhaustive over `OutputRootKind` — a new variant breaks the build there.
The `match kinds.as_slice()` that produces the label ends in a `_` arm
(`:2279`), so a *third* kind would silently render as `"output"` rather than
failing to compile. This is recorded as an open finding in
[the overview](overview.md) § 10 (finding 18); it is not a safety issue, only a
label-accuracy one.

### `CleanupUnit` (`:2679-2692`)

| Field | Meaning |
|---|---|
| `workspace_idx`, `id`, `root`, `root_manifest` | identity, copied from `ResolvedWorkspace` (`workspace.rs:2741-2744`) |
| `output`, `capability` | the full `OutputSet` and Cargo capability evidence, needed to rebuild the command and the proof |
| `groups: Vec<AffectedGroup>` | every physical group this workspace's output set can touch, each with its own `measured`/`skip` |
| `unmapped: Vec<OutputRoot>` | existing, non-symlink roots with `physical_path == None` (`:2336-2344`) — an unbounded cleanup footprint |
| `covering: Vec<PathBuf>` | `outermost` of the union of all affected `covering` roots (`:2752-2757`) — the deduplicated footprint |
| `bytes: u64` | sum of the affected groups' measured bytes (`:2451-2457`) |

### `fully_measured()` (`:2696-2698`)

```rust
self.unmapped.is_empty() && self.groups.iter().all(|g| g.measured.is_some())
```

**Confirmed: a partially-measured unit cannot be acted on.** The two halves fail
closed for different reasons. A missing `measured` means some physical group the
invocation can affect was skipped for a *reason* — empty, active, uncertain, or
unclassified ownership — and ADR C003 requires *every* touched group to clear the
bar independently, so one bad sibling withholds the whole. A non-empty `unmapped`
means there is existing output whose physical identity could not be proven, so
the deletion footprint cannot even be enumerated.

`unit_with_unmeasured_sibling_is_not_fully_measured` (`:7541`) is the exact
case: a measured 4 KiB `target/` beside an existing-but-never-populated `build/`
directory. The unit exists (so the user sees it and learns why it is blocked) but
`fully_measured()` is false, and the unmeasured sibling carries
`skip == Some(EmptyOutput)` and `kinds == [Build]`.

### `build_cleanup_units` (`:2707-2777`)

Per workspace: map to groups (`:2408-2410`), collect `unmapped` (`:2715-2723`), skip
entirely if both are empty (`:2418-2420`), build `AffectedGroup`s, then **skip
again if no affected group is measured** (`:2441-2445`) — "a workspace with no
reportable affected output is not a cleanup unit at all." Then the deduplicated
union and byte sum, and finally a deterministic sort by
`(bytes desc, root)` (`:2469`).

Note the consequence, verified by `unprovable_output_identity_makes_the_group_uncertain`
(`:7623`): one unprovable output root makes the workspace `Uncertain`
through `build_groups:1355-1358`, every one of its groups is skipped, and
`build_cleanup_units` produces **no unit at all** — so the unprovable root never
even reaches `unmapped`, because `affected` is empty first.

### Ownership classes that can appear in a unit

`AffectedGroup.ownership` is copied from `RawGroup.ownership`
(`domain.rs:254-259`), so a unit can carry any of the four classes across
different groups. The safety property is not that a unit is uniformly
`PrivateBounded`; it is that `cleanup.rs` re-checks each group independently
through `covering_is_authorized_roots` (`cleanup.rs:1472-1480`), which returns
`Ok(true)` for an idle `Shared` or `ExternalUnproven` artifact directory and
`Ok(false)` for `Uncertain`. ADR 001 §7's inventory-only rule was amended on
2026-11-10 (`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md`). And even a `PrivateBounded` group is
still gated by the location check, so user authorization can never manufacture
proof.

---

## 9. Invariants and edge cases

**Is physical grouping a true partition?** **Yes over output-root nodes and
canonical directory trees; no over inodes or mount points.** The union-find is a
connected-components computation over a symmetric relation, so the components
partition `nodes` by construction (`:1915-1919`) and no path is emitted in two
groups. The stronger property holds too: if two *different* components held
overlapping bytes, one path would have to be an ancestor of the other — and
`contains` is checked in both directions (`:1782-1786`) — so they would have been
unioned. Equal and ancestor–descendant roots therefore cannot straddle a group
boundary, which is what makes "counted and acted on exactly once" true, and what
ADR §5 (`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:76-86`) requires. Three ways a byte can still count
twice: **hard links** between two target directories (the walker sums
`file_real_size_fast` per path, `traverse.rs:572-582`, so each name counts);
**mount points** inside a target tree (`dua_core` descends into them; nothing here
or in `traverse.rs` checks for a mount boundary); and **case-insensitive
aliasing**, defended only by the single `fs::canonicalize` per root at `:418`,
not per entry. I did not empirically verify canonicalization on case-insensitive
macOS volumes; on Windows `canonicalize` returns verbatim paths, which is the
expected mitigation — reasoning, not a measurement in this repo.

**Can two different workspaces share one `target/`?** Yes, and that is a
first-class supported case, not an error. Two independent workspaces with the
same redirected `target-dir` produce two nodes at the same path, the union-find
merges them, and `owners.len() > 1` makes the group `Shared`
(`:1585-1586`) — measurable, reportable, never cleanable
(ADR §7). Asserted by `output_grouping_equal_nested_shared` (`:5315`).
Within one workspace, the same physics gives a `PrivateBounded` group with
`kinds == [Target, Build]`. Note the *deliberate* asymmetry: a missing root is
invisible to the graph (`:1511-1519`) and does not block exclusivity, because no
bytes exist to share.

**Is the report order deterministic and independent of `cargo metadata`
completion order?** **Yes, unconditionally.** Resolution spawns run on worker
threads, but every spawn result joins in input order and every decision —
diagnostics, coverage inserts, workspace registration — replays sequentially
in the emulation pass (`:841-1012`), so "completion order" cannot leak into any
output. Downstream, every source of potential
nondeterminism is erased before return:

| Site | Non-determinism | How it is removed |
|---|---|---|
| `:931-936` | `cache` / `locate_cache` / `member_to_root` / `authoritative_coverage` HashMaps | Lookup only; never iterated |
| `:2070-2095` | `groups_map` **is** a `HashMap` **and is iterated** (`workspace.rs:2083`) | Every group's `physicals` (`:1992-1994`), `owners` (`:1995-1997`) and `covering` (`outermost` → sorted, `:1998`) are individually sorted, and the group list is sorted by `display` (`:2095`) |
| `:1017-1058` | `unresolved` | Sorted by manifest (`:1246`, `:1246`), deduped on the canonical key (`:1255-1257`) |
| `:2395-2413` | `traverse::measure_many_targets` is parallel | Results are re-indexed into a `HashMap<usize, _>` keyed by input position (`workspace.rs:2410-2413`); completion order is discarded |
| `:941-943`, `:809-820` | locate/metadata spawns run on worker threads | Outcomes join in input order and every decision replays sequentially (`:841-1012`); completion order is discarded |
| `:2115-2122` | `analyze_groups` output | Sorted `(bytes desc, display_path)` |
| `:2226-2229` | `map_workspace_groups` | Sorted by group display |
| `:2321` | `build_cleanup_units` | Sorted `(bytes desc, root)` |

One residual worth stating precisely: `resolve_workspaces` returns workspaces in
**first-seen discovery order** (`:988`, collected at `:1013-1016`), not sorted. The doc comment's "in
deterministic order" (`:655-656`) means "deterministic given a fixed input list", and
it holds because `ordered_keys` is a `Vec` appended in iteration order. No
consumer depends on it. The *other* parallel resolution in the
project lives in
`cleanup.rs` (`refresh_proof_universe_with_limit`, `src/cleanup.rs:4554`); it
threads `batch` with `std::thread::scope` (`cleanup.rs:4575`), zips outcomes back
against the input batch in order, and `cleanup.rs:10776` asserts sequential ==
parallel. So the determinism claim survives the parallel path too.

**`cargo` not on `PATH`?** A **diagnostic, not a hard error.** `Command::new("cargo")
.output()` returns `io::ErrorKind::NotFound`, which becomes `Err` from `run` and
is caught at `:640-645` (locate transport) and `:754-758` (metadata transport),
then surfaced as `Warning` / `CandidateUncertain` diagnostics at `:1046-1058` and
`:1157-1175`: `cargo_failures += 1`,
`observer.cargo_failure()`, a message saying
"cargo metadata could not start" or "cargo locate-project could not start", then
`continue` / `None`. The scan exits 0 with zero workspaces, and — via
`cleanup.rs`'s use of `resolve_workspaces_with_coverage` — every discovered
manifest lands in `unresolved`, failing the destructive scope closed. Note the
trade-off this creates: "cargo is not installed" and "nothing to clean" are
indistinguishable in a bare scan, which is precisely the C015-class silent-zero
shape the module's own comments at `:33-36` and `:6143-6147` guard against.
(`cleanup.rs`'s `runtime_cargo_release` returns all-false on the same
condition, `cleanup.rs:5626-5633`.)

**Warnings on stderr with a successful exit?** Ignored. `ProcessOutput.stderr`
is inspected only after a non-zero locate/metadata exit; successful stdout remains
authoritative and warning text cannot affect resolution. The same process-output
type is shared with `CleanupRunner` (`cleanup.rs:934`).

**Malformed or unexpected metadata JSON?** A warning diagnostic, the workspace is
dropped, resolution continues (`:1163-1182`). Same for unparseable `locate-project`
output (`:665-668`) and for a relative `workspace_root` (`:1391-1408`). The
`UnresolvedOwnershipParticipant.stage` for the first two is `"metadata"` /
`"locate"` — **recorded at the failure site**, not recovered by substring match
on the message (`:911`, `:881-883`, `:938`, `:951`, `:989`, `:1004-1012`, `:1048`;
read back at `:1070-1082`) — see §4. Because `serde_json` is non-strict about
*unknown* fields, a future Cargo that
adds fields still parses; only a *changed* `target_directory`/`workspace_root`
contract would break it.

**Is a symlinked `target/` followed, and can it escape the scope?** Not followed,
and it cannot escape — this module is a consistent no-op on symlinks.
`output_root` uses `fs::symlink_metadata` (`:367`), detects
`file_type().is_symlink()` — and, because `symlink_metadata("link/")` follows
the final component on POSIX, also re-checks the spelling with its trailing
separators and dot components stripped (`path_is_symlink`, `src/traverse.rs:69-85`) — and
records `is_symlink: true` with `physical_path: None` **without canonicalizing**
(`:366-374`) — deliberately, because canonicalizing is what would resolve the
link. From there: `build_groups` contributes no node and marks the workspace
uncertain (`:1646-1649`); `map_workspace_groups` skips it (`:2597-2599`);
`build_cleanup_units` skips it for both the mapped *and* the `unmapped` list
(`:2411-2413`); and `traverse` never follows links either
(`traverse.rs:20`, `symlink_metadata` guards at `traverse.rs:408`, `136`,
`202`, `244`, plus `Options::default()` with no follow flag at `traverse.rs:320` — I
read this module's usage, not dua-core's default). Consequences worth naming: a
workspace whose *only* output is a symlink produces **no groups and no
diagnostic** — `symlink_output_is_uncertain` (`:6348`) asserts exactly
`groups.is_empty()`. ADR §5 says symlink roots "are inventory diagnostics"
(`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:86`); the code makes them *inert*, not *reported*.
The safety property still holds — the symlinked workspace is in `uncertain_ws`,
so its own groups are `Uncertain`, and under M-1 an unrepresentable root blocks
only the groups whose covering overlaps its known aliases (`:1605`), never a
disjoint group — but the user gets no message. **This is a real gap between ADR
wording and implementation**, and it is the one I would file. What the *spawned* `cargo
clean` does with such a root is outside this module; `cleanup.rs`'s final proof
(`cleanup.rs:3573`) is the only thing that could catch a change between scan
and clean, and I did not audit that path in full.

**Can a member's manifest produce a disagreeing nested resolution?** Only by
being in a *different* workspace, which is correct behaviour. Within one
workspace, a member never gets its own metadata call (step 4 above). The
untested case is a *conflicting* mapping: `member_to_root.entry(..).or_insert(..)`
(`:1028-1040`) is first-writer-wins in group first-seen order and a conflict is neither detected nor
diagnosed. Combined with the fast path at `:893`, a manifest mapped to the
wrong root is never re-located within that pass. `TwoWsRunner` (`:4649`) proves
the *legitimate* two-workspace case; no test constructs a genuine conflict.

**Bounded, or O(manifests)?** **Bounded by unique workspaces for spawns that
matter, and asymptotically O(manifests) overall — with bounded parallelism.**

- `cargo metadata`: exactly **one spawn per unique canonical workspace root**
  (`:847-858`), counted at `:1004-1012` (trigger) and `:997` (repeat-trigger
  re-accounting, which replays the recorded outcome without re-spawning). So
  ≤ O(unique workspaces) ≤ O(manifests) spawns.
- `cargo locate-project`: one spawn for each wave-1 manifest, plus one for
  each later manifest that no successful metadata result named
  (`wave1_indices`, `:816`; wave 2 at `:954`). A workspace whose root
  manifest was discovered costs one locate. A machine of N unrelated
  single-crate projects still costs N locate + N metadata, because those
  manifests are siblings.
- `refresh_workspace_from_root_manifest` (`:44-61`) costs one metadata and zero
  locate per call; `src/cleanup.rs:4312` calls it per candidate at the destructive
  boundary, tracked in the separate `proof_*` counters so `--stats` cannot hide
  it (`domain.rs:355-362`, `merge_proof` at `domain.rs:435-454`).

Performance implication: the cost is **N subprocess round-trips at
`RESOLUTION_CONCURRENCY_CAP = 4` lanes** (`:530-532`, `:534-538`), and
`--locked` (`:707`) means a stale `Cargo.lock` fails metadata for that workspace
outright. The `cargo_locate_nanos` / `cargo_metadata_nanos` split
(`:24`, `:719-722`) exists so the user can see which half dominates.

---

## 10. Testing

**99 `#[test]` functions** — confirmed by count. The inline module starts at
`workspace.rs:2876` (`#[cfg(test)] mod tests {`).

| Area | Count | Tests (line) |
|---|---|---|
| Probe, diagnostics & qualification | 16 | `:2879`, `:2888`, `:2915`, `:2994`, `:3067`, `:3084`, `:3149`, `:3167`, `:3193`, `:3224`, `:3254`, `:3290`, `:3327`, `:3476`, `:3553`, `:3629` |
| Capability probing | 4 | `:3637`, `:3643`, `:3651`, `:3657` |
| Metadata resolution, coverage & unknown attribution | 31 | `:3663`, `:3726`, `:3780`, `:3835`, `:3980`, `:4060`, `:4090`, `:4127`, `:4163`, `:4232`, `:4290`, `:4372`, `:4493`, `:4578`, `:4656`, `:4724`, `:4816`, `:4886`, `:4954`, `:4974`, `:5005`, `:5106`, `:5176`, `:5228`, `:5252`, `:5304`, `:5321`, `:5341`, `:5386`, `:5442`, `:5456` |
| Grouping & ownership classification | 16 | `:5483`, `:5625`, `:5662`, `:5684`, `:5860`, `:5889`, `:5917`, `:5942`, `:5972`, `:6011`, `:6081`, `:6153`, `:6208`, `:6261`, `:6289`, `:6350` |
| Analysis, measurement & progress | 16 | `:6386`, `:6474`, `:6518`, `:6559`, `:6572`, `:6671`, `:6787`, `:6836`, `:6858`, `:6886`, `:6942`, `:6980`, `:7065`, `:7117`, `:7163`, `:7208` |
| Real-Cargo & premise qualification | 5 | `:7288`, `:7351`, `:7442`, `:7484`, `:7533` |
| Cleanup units & working-directory scope | 11 | `:7593`, `:7646`, `:7713`, `:7746`, `:7768`, `:7794`, `:7836`, `:7875`, `:7923`, `:7978`, `:8029` |

Most significant: `n_member_workspace_requires_one_metadata_regardless_of_order`
(`:4290`) — one metadata per workspace in both discovery orders, with one
locate per manifest under bulk resolution;
`another_workspaces_unrepresentable_root_blocks_a_private_claim` (`:6261`) and
`disjoint_groups_stay_private_despite_a_far_away_unrepresentable_root` (`:6289`) —
the two halves of the per-group exclusivity rule;
`failed_member_first_is_cleared_by_later_authoritative_workspace_metadata`
(`:3980`) — coverage completeness under partial failure;
`unit_with_unmeasured_sibling_is_not_fully_measured` (`:7713`) — the atomicity
gate; `the_composed_locate_arguments_resolve_against_the_supplied_working_directory`
(`:7288`) — the C015 regression.

### Test doubles and what each uniquely proves

| Double | Line | Uniquely proves |
|---|---|---|
| `FakeCargo` | `:3392` | The general scripted shape: one locate root, N synthetic members, optional `build_directory`, three failure switches (`fail_locate`, `fail_metadata`, `malformed`). It **records nothing**, so it structurally cannot prove call counts. |
| `CountingRunner` | `:3671` | *Call counts.* Wraps `FakeCargo` with an `AtomicU64` on `argv[0] == "metadata"`, supplying the one observation `FakeCargo` cannot make — that one metadata per workspace holds. Locate counts are asserted on `ScanCounters`, not on this double. |
| `MemberFirstFails` | `:3989` | A member listed before its root is covered by the root's metadata and is not located. The runner would fail that member's locate, and the test asserts the failure is not spawned (`cargo_locate_calls == 1`, `cargo_failures == 0`) while `unresolved` stays empty. |
| `TwoWsRunner` | `:4818` | The *opposite* failure — over-eager member caching. Routes locate by substring on the manifest path to two independent roots and requires 2 locate + 2 metadata. If `member_to_root` were seeded wrongly, workspace B would be silently folded into A. |
| `FailFirstRunner` | `:4887` | A poisoned cache: one workspace's locate failure must not suppress an unrelated workspace's resolution. |
| `RecordingRunner` | `:7289` | *Argument composition*, with no Cargo at all. Records `(cwd, argv)` and returns failure; asserts `cwd.join(args.last()).exists()`. Carries an explicit anti-false-green assertion at `workspace.rs:7330-7333`: "the locate path was never exercised, so nothing was proven." |
| `BelievesRunner` / `BelievesOrphanRunner` | `workspace.rs:5007` / `:5106` | The M015 *believed workspace* message shapes: one whose named parent workspace resolved here (passenger) and one whose named parent did not (scope note). |
| `RefusedRunner` / `MetadataFailRunner` | `workspace.rs:5342` / `:5385` | The two capability classes at the resolution boundary: a Cargo-refused locate records `RefusedByCargo`; a metadata failure records `Unproven`. |

### Platform risk — and it is real in this file

The brief's premise that "the CI never needs a real `cargo`" is **not true for
`workspace.rs`**. Four tests drive `IsolatedCargoRunner` against real fixtures
(`:7351`, `:7442`, `:7484`, `:7533`), one drives a recording runner against the
real argument shape (`:7288`), and one calls `Command::new("cargo")`
directly (`:7354`).

That is defensible and deliberate — `:7349` states the reason: a stub that
ignores the manifest path would not have caught C015. But it puts this file in
the same class as the project's documented false-green incidents. `plans/registry.md:275-277`
records C012: "a Windows case that had
never executed and was green only because an unrelated real `cargo install`
failed". The exact shape of that hazard is reproduced in this file's
own history: the version gate at `:7351-7377` once compared the **patch**
component, so `1.99.0` read as patch 0, fell under the threshold, and the case
"silently skipped -- passing without proving anything, **twice**". The gate now
compares the **minor** component against 77, which is below the 1.89 MSRV, so on
any supported toolchain it cannot fire. That is a real, verifiable mitigation.

Residual risks, honestly stated:

1. The skip is a bare `return` inside a passing test (`:7208`). It is
self-documenting via `eprintln!`, but nothing makes it *fail*. A toolchain
older than 1.77 would quietly convert the real-Cargo tests into skips.
2. `:6848` writes a `.cargo/config.toml` with a forward-slashed path and a
   `Cargo.lock`, with the Windows rationale in a comment (`:6501-6503`) — the lane
   risk is at least partly handled by hand, and `--offline --locked` makes a
   network-dependent false green impossible.
3. `scripts/check-fixture-portability.py` **does** cover this file:
   `SCANNED_GLOBS` includes `src/**/*.rs` (script lines 70-75), with production
   explicitly *not* excluded — "a cleanup tool that shells out to cargo is not a
   fixture" (script lines 67-69). So the literal-`PATH`-separator and
   unjustified-shebang
   rules apply here. But the script's own docstring disclaims the check this
   module most needs: "whether a case's pass condition proves the intended branch
   … Reviewing that is the point of the C013 inventory" (script lines 46-47).

**Honest gaps:** no test for a *conflicting* member→root mapping (`:1044-1056`);
no test asserting a diagnostic for a
symlink-only output root, because none is emitted; and
`observer_counts_progress_without_allocation_per_entry` (`:6402`) asserts one
atomic on a `TestObserver` without exercising this module at all.
The unreadable-covering-root → `MissingOutput` path through the `None` branch of
`has_artifact_entries` (`:2058`) is now *partly* covered from the other side —
`unreadable_output_root_is_uncertain_never_absent` (`:7705`) proves the probe
reports `exists: true` with no physical identity — but the `read_dir` failure
inside `has_artifact_entries` itself is still unpinned.

---

## 11. Review checklist

1. **Every new failure path is a diagnostic, never a `return` from the loop.**
   Any `?`/`?`-like early exit added to `resolve_workspaces_with_coverage`
   (`:814-1126`) would silently shrink the ownership universe. Compare `:922`
   and `:1172-1189`.
2. **Any new output root must be added to all four consuming sites** or it will
   be invisible to some: `collect_nodes` (`:1860-1927`),
   `all_outputs` exclusion (`:2237-2248`), `map_workspace_groups` (`:2658-2659`),
   `build_cleanup_units` `unmapped` (`:2776-2786`).
3. **Exclusivity is per group, and it is the only thing standing between an
   incomplete graph and a `PrivateBounded` claim.** A root that contributes no
   node must contribute its known aliases to `uncertain_aliases`
   (`:1885`, `:1898`), and the classification must consult
   `group_overlaps_uncertain` (`:2046`) before granting `PrivateBounded`.
   Widening the alias set is safe; narrowing it is not. Tests: `:5138` and
   `:5166`.
4. **Never canonicalize a symlink.** `output_root` (`:344-435`) checks
   `symlink_metadata` *before* `canonicalize`; reordering those two lines would
   turn a refused root into a followed one. Also keep `traverse`'s
   `symlink_metadata` guards (`traverse.rs:408`, `136`, `202`, `244`).
5. **Record the stage and capability where the diagnostic is pushed**, not by
   parsing the message back. Every new failure branch needs its own
   `unresolved_stage.insert(..)` entry (`:873`, `:885-888`, `:895-900`, `:913`,
   `:951`, `:1918`, `:1004-1012`); a copy-edit to a diagnostic string must never
   reclassify a participant.
6. **Do not start consulting the `recency: Duration` parameter** (`:2547-2550`).
   The window is the caller's `clock_cutoff`; the `let _ = recency;` is a
   deliberate scar.
7. **Preserve determinism at every `HashMap` iteration point.** `groups_map` is
   iterated at `:2083` and neutralized by the sort at `:2095`; the
   `bytes_by_survivor` map (`:2410-2413`) is what makes the parallel
   `measure_many_targets` order-independent. Removing either sort reintroduces
   nondeterminism into the report.
8. **Any new `GroupSkipReason` variant needs a `detail()` arm (`:2151-2161`) and a
   route through `analyze_groups_detailed`** — and the detail string is the user
   answer to "why isn't my project listed".
9. **Keep `bytes` a deduplicated union, never a sum of overlapping groups**
   (`:2287-2296`, and the aggregation at `:2433-2452` which must keep breaking on
   the first uncertain contributor). Test: `:6386`.
10. **Keep `fully_measured()` the sole atomicity gate** (`:2696-2698`). Adding a
    per-group cleanable flag would let a `PrivateBounded` target authorize a
    sibling `Shared` build root, which ADR C003 forbids.
11. **Version-gated capability changes are empirical, not documented.** The
    allowlist at `:388-404` may only gain a release after real `cargo clean`
    qualification with a *configured* `build.target`; unknown versions stay
    `false` (tests `cleanup.rs:4611-4626`).
12. **New real-Cargo tests need a premise assertion, not a stub.** Follow
    `:7536-7539` (the case ran) and `:6220-6228` (cargo is present and
    responded) — and check the new file against
    `scripts/check-fixture-portability.py`.
