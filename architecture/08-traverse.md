# Traverse — parallel measurement and activity classification

> Component deep dive · part of the [architecture overview](overview.md)
> **Status:** the reachable panic described in §8 has been **fixed**. A repeated
> `candidate_index` is now measured once and every occurrence of that index
> reports the same measurement, covered by a new unit test. The dead
> `source_activity` noted in §6 was reviewed and **kept** (see
> [overview §10.1](overview.md)).

`src/traverse.rs` — 1582 lines, 581 of them inline tests (`traverse.rs:1002-1582`).

## 1. Responsibility

`traverse.rs` is the only module in `src/` that answers two questions about a directory tree:
  **how many bytes does it occupy** and **when was anything in it last written**. It answers them
  by walking the tree and re-`stat`ing every entry. It is the leaf that discovery's candidate list
  and workspace's ownership graph both bottom out in.

**Owns:** the crate-wide worker-count policy (`:250-254`); the single-root size/recency measurement
  (`:416-485`); the batched multi-root measurement over one pool (`:594-674`); source-activity
  scanning in both its single-output and workspace-member forms (`:698-762`, `:774-838`); the
  VCS-exclusion predicate `.git`/`.hg`/`.svn` (`:97-99`, applied at `:399-405` and `:498-504`);
  the rule that *pruned boundary entries carry no evidence* (`:419-431`, mirrored at `:518`); and
  the only naming of the `filesize` types in the crate, plus the single ownership point for
  `dua-core` in the measurement path (`:256-257`, `:320`, `:422`, `:486`, `:540`).

**Does not own:**

- **Verdicts.** It emits `SourceActivity`, never an activity *state*. The
   domain's `ActivityState` (`domain.rs:40-44`) has **no construction site anywhere in `src/`** — a
    grep returns the definition and nothing else. Classification of evidence into a decision
    happens in `workspace.rs:2861-2865` and `cleanup.rs:5316-5334`.
- **Sizing policy.** It reports bytes and an mtime; `workspace.rs:1920` applies
   the recency window, `:1817` the emptiness gate, `:1847-1856` the metric label. The window is
    supplied by the caller (`main.rs:859`, `cleanup.rs:5290-5297`).
- **Workspaces, manifests, ownership, authorization.** No knowledge of Cargo,
   `Cargo.toml`, or who owns what.
- **Progress reporting.** It holds no observer. The `observer.group_measured` /
   `unit_completed` calls bracketing a measurement live in the caller (`workspace.rs:2171-2172`,
    `:1773`, `:1809`, `:1820`, `:1833`) — which is what lets this stay a leaf.
- **Cleanup.** The post-clean measurement referenced in the module doc
   (`:3-4`) is a re-measurement *supplied to* `cleanup.rs`; nothing here deletes.

**Why the separation is load-bearing.** Activity is *evidence*, not a verdict. A module whose
  output type can only be `Recent(t)` / `Quiet(Option<t>)` / `Err(())` has no vocabulary for "safe
  to delete" and therefore cannot be tempted into producing one. The safety decision stays one
  layer up, in `workspace.rs` and `cleanup.rs`, where the ownership proof also lives (invariant 1
  in [the overview](overview.md)).

**Leaf property: verified.** A grep for `crate::` and `use super` in `traverse.rs` yields exactly
one hit, inside the test module: `use super::*;` at `traverse.rs:555`. There is **no
`crate::progress` import** in this file at any point, test or otherwise; the only imports are
`std::collections::HashSet`, `std::fs`, `std::path`, `std::sync::{Arc, Mutex}`, and
`std::time::SystemTime` (`traverse.rs:18-24`). This matches the leaf claim in
[the overview](overview.md) §5.1.

> **History, retained because the doc table got this wrong twice.** The first
> `overview.md` module index listed `traverse.rs` as "544" with no inline-test
> annotation, while every other tested module in that table carried one. It
> *does* have an inline `#[cfg(test)]` module (`traverse.rs:553`). The 544 total
> was then correct; the implied "no inline tests" was not. It later went stale
> in the other direction when the duplicate-index fix added 55 lines, and the
> index now reads 624 / 494 / 6 ([the overview](overview.md) §3.1). See §9.

## 2. Public surface

```rust
pub fn worker_threads() -> usize;                                        // :299
pub fn measure_single_target(target: &Path) -> TargetStats;             // :416
pub fn measure_many_targets(targets: &[(usize, PathBuf)])
    -> Vec<(usize, TargetStats)>;                                       // :594
pub fn source_activity(project: &Path, target: &Path,
                       start: SystemTime, cutoff: SystemTime)
    -> Result<SourceActivity, ()>;                                      // :698
pub fn workspace_member_activity(member_root: &Path, output_roots: &[PathBuf],
                                 start: SystemTime, cutoff: SystemTime)
    -> Result<SourceActivity, ()>;                                      // :785
```

### `worker_threads()` — `traverse.rs:297-301`

Derivation, in order: `std::thread::available_parallelism()`, `map_or(1, ..)` on error, then
  `.clamp(1, 8)` — **available parallelism, hard-capped at 8, floor 1**. There is **no environment
  override on this function**; the crate does have `CARGO_CLEANME_PROFILE_THREADS`
  (`discovery.rs:537`) but that feeds discovery's profiling pool only. `discovery.rs:559` then
  applies `.min(GLOBAL_DISCOVERY_WORKER_CAP /* 8 */)` on top, redundant with the clamp already
  inside. Because this is a leaf, `discovery.rs` reaches it for its own walks (`:592`, `:1043`,
  `:1451`, `:1544`) — the single worker-count policy really is shared crate-wide, as
  `traverse.rs:67-71` claims.

### `TargetStats` — `traverse.rs:309-330`

| Field | Type | Meaning |
|---|---|---|
| `bytes` | `u64` | **Byte count.** Sum of allocated bytes over regular files only. Not a `usize`; no 32-bit overflow exposure. |
| `entries` | `u64` | **Count of entries, not bytes.** Every walked entry except the root — directories, symlinks, sockets, FIFOs, device nodes all count. |
| `newest` | `Option<SystemTime>` | **Maximum** mtime over the same entry set. `None` iff nothing but the root was walked. |
| `uncertain` | `bool` | `true` if any walk, metadata, or sizing step failed. Contract: "callers must treat the candidate as ineligible rather than promoting a partial measurement" (`:260-262`). |
| `package_dir` | `Option<PathBuf>` | **The package directory found under the measured root, if any.** `None` means no manifest-shaped file was found under the root, *or* the one that was found belongs to Cargo's own `cargo package` staging area. A `Some` value disqualifies the root: `cargo clean --target-dir <root>` removes the whole root, so a package directory inside it means the root holds checked-in sources and not only build output (`:318-329`). |

`Default` is derived, so an all-zero `TargetStats` is indistinguishable from a genuinely empty
  directory. Callers must read `uncertain` to tell them apart — `workspace.rs:2068-2082` does
  exactly that, treating a *missing* map entry as uncertain too.

### Cargo's own packaging staging area

`cargo package` stages the crate it is about to publish under
`<target-dir>/package/<name>-<version>/`, and it writes the manifest it
normalized beside the manifest it read: `Cargo.toml` next to
`Cargo.toml.orig`. That pair is Cargo's own signature for a directory it
made, and `cargo clean` removes it with the rest of the target directory
(`:346-358`).

**The discriminator is structural, not a name.** `is_cargo_staging_dir`
(`:359-377`) reads the directory and looks for a regular file named
`<manifest-name>.orig` beside the manifest-shaped file. The parent
directory's *name* is deliberately not consulted: `package` is not a
reserved name, and a `target-dir` need not be called `target`.

**The classifier fails closed** (`:354-358`): a directory that cannot be
read, a staging area that has not finished being written, and an ordinary
package directory are all treated as *not* provably staging. The costs are
not symmetric — a refused cleanup is recoverable, a deleted source tree is
not.

**A staging hit does not end the search.** `note_package_dir` (`:379-396`)
records the first package directory it finds and ignores a staging area, but
a genuine package directory *below* a staging area is still a package
directory, so the root is still refused. Both measurement paths call it:
`measure_single_target` at `:467`, and the batch path at `:568` inside
`accumulate_inventory_entry` (`:553-578`).

The consumer is `workspace.rs`: a root with a `package_dir` is refused
rather than sized, and the refusal is re-proved at the moment of the spawn.

### `SourceActivity` — `traverse.rs:674-683`

| Variant | Payload | Caller should |
|---|---|---|
| `Recent(SystemTime)` | The **first** recent timestamp encountered, not the maximum (`:758`, `:834`) | Treat the candidate as active; do not size it. `workspace.rs:2862`, `cleanup.rs:5317`. |
| `Quiet(Option<SystemTime>)` | Newest observed source timestamp, `None` if nothing could be stat'ed (`:761`, `:837`) | Not-active is *permitted*, not *required* — the timestamp is evidence for the caller's own bookkeeping. `cleanup.rs:5323-5327` folds it into `newest_activity`. |

`Err(())` is a third, implicit outcome: any walk or metadata failure is conservative
  (`traverse.rs:414`, `:514`). `cleanup.rs:5328-5333` turns it into a hard block;
  `workspace.rs:1767-1776` into a workspace-level uncertainty that later becomes
  `GroupSkipReason::UncertainSource` (`:1732-1735`).

### Private helpers worth explaining

| Helper | Line | Why it exists |
|---|---|---|
| `contains_vcs_marker()` | `:254-262` | One definition of "does this directory hold a nested checkout?", shared by the descend decision and the evidence rule. |
| `NestedRepoMarkers` | `:277-292` | `Arc<Mutex<HashSet<PathBuf>>>` memo of directories already known to hold a marker. Only *positives* are recorded, so it is bounded by the number of nested repositories rather than by tree size. |
| `walk_options()` | `:305-307` | Single choke point returning `dua_core::Options::default()`. Note this keeps `skip_metadata` **off**. |
| `newest_time()` | `:398-400` | `old.max(next)` fold, used by every accumulator in the module. |
| `is_vcs_name()` | `:402-404` | The `.git`/`.hg`/`.svn` set, in one place. |
| `is_excluded()` | `:764-772` | The evidence rule for the single-output form. |
| `is_excluded_multi()` | `:840-864` | The same rule, parameterised over N output roots. |

## 3. Threading model

**`measure_many_targets` does not use `std::thread::scope` and does not manage threads at all.**
  It calls `dua_core::walk_roots(roots, worker_threads(), ..)` (`traverse.rs:220-226`). Thread
  creation, work distribution, and joining are entirely the engine's (`dua-core` 4.1.0,
  `start_pool` at `lib.rs:784`).

- **How many threads:** `worker_threads()`, i.e. ≤ 8, independent of candidate
   count — one pool for the whole batch, the point of `traverse.rs:489-490` and the property
    asserted by `traverse.rs:626-640` (32 roots, pool still ≤ 8).
- **How work is distributed:** a **work-stealing pool**, not chunking.
   `PoolShared` (`dua-core lib.rs:283-301`) holds a crossbeam `Injector<Job>` plus per-worker
    `Stealer`s, an `idle` flag per worker, and a round-robin `next_wake` cursor with an atomic
    "claim one idle worker" step. Directories are pushed as `Job::ReadDir` and claimed
    dynamically. No static partition, no chunk size, no chunk-size heuristic anywhere in
    `traverse.rs`.
- **`Order::ParentFirst`** on all four walks (`:323`, `:489`, `:599`, `:706`),
   so a parent always precedes its descendants. The engine's `Order::Completion` is used by
    `discovery.rs` in profiling mode (`discovery.rs:229-233`) and by the qualification example
    (`examples/traversal-qualification.rs:78`); no walk in this module uses it.
- **Not chunked because roots are not partitioned:** every root enters one
   shared queue, so a 40 GB `target/` cannot starve nine 4 KB ones.

### Order preservation — definitive answer

**The returned `Vec` is in ascending-`usize` order, not completion order.** `traverse.rs:291-294`
  rebuilds the output by iterating `ordered` (stable-sorted by index at `:499-500`) and looking
  each index up in `stats_by_index`. The engine's arrival order is discarded entirely. This
  satisfies the doc contract at `traverse.rs:180` ("Results are returned in input order") *only
  because* callers pass ascending indices.

**Do callers depend on it? The production caller does not.** `workspace.rs:2394-2397` re-keys
  every result into a `HashMap<usize, TargetStats>` and looks up by explicit position at
  `workspace.rs:2422`. Order is irrelevant there. The test at `traverse.rs:577` does depend
  on it (`batched.iter().zip(singles.iter())`, positional) and is the only order-sensitive
  consumer.

**The nuance:** the implementation guarantees *index-sorted* order; the doc promises *input*
  order. Those differ for unsorted indices. `workspace.rs:1856` uses `.enumerate()`, so they
  coincide today. Duplicated indices are a second, worse hazard — see §8.

**Open directory handles.** There is **no explicit bound in this module**, and the module makes
  exactly one `fs::read_dir` call — `contains_vcs_marker` (`:252`) — which consumes its iterator
  inside the `is_some_and` closure and drops it there, so no handle outlives the callback that
  opened it. The effective bound is the engine's worker count (≤ 8) plus buffered-entry depth,
  not a number anyone chose. If the OS refuses an open — EMFILE, or a vanished directory — the
  engine surfaces it as `RootEvent::Entry(Err(_))` (`:549-553`) or an `Err` item from `walk`
  (`:333-339`); the module marks that root `uncertain` and never reports a partial size as
  complete.

## 4. Measuring a target

`measure_single_target(target: &Path) -> TargetStats` — `traverse.rs:414-483`.

### Algorithm

Root guard → `dua_core::walk` with `Order::ParentFirst` and a constant `|_| true` descend
  predicate (`:311-325`) → linear fold over the yielded entries. The recursion lives in the engine's
  heap-allocated job queue, so **this module contains no recursion of its own** and no explicit
  stack. Every entry is then re-`stat`ed from scratch (`fs::symlink_metadata` at `:396`),
  deliberately — `traverse.rs:9-12` gives the reason as keeping platform behaviour, error
  conservatism, and the allocated-bytes metric from drifting with the engine change.

### What it counts

- The root is yielded then **explicitly skipped** (`:340-343`), so a target with
   one file reports `entries == 1`, not 2.
- Every other entry increments `entries` and folds into `newest` (`:410-417`).
- **Only `meta.is_file()` contributes bytes** (`:421-435`).

### The cases that make a naive walk wrong

**Symlinks — not followed, and no loop detection is needed.** Two independent guards.
  `traverse.rs:414-420` rejects a root whose `symlink_metadata` says symlink, and the engine never
  follows symlinks during descent (`dua-core lib.rs:432`, `:913`: *"Walk `root` without following
  symlinks"*). The mechanism is structural: descent is gated on `entry.file_type.is_dir()`
  (`dua-core lib.rs:1288`), and on Unix a symlink's `d_type` reports `is_symlink()`, not
  `is_dir()` — so a symlink-to-directory is never queued as a `ReadDir` job. Since a hard link to
  a directory cannot exist on Unix or Windows, **no cycle is constructible and no visited-set is
  required.** A symlink still counts in `entries` and contributes its own mtime; it contributes 0
  bytes. (`discovery.rs:1041` carries the same note.)

**Hard links — counted once per directory entry, no dedup.** `st_blocks` is a property of the
  inode, so N dirents pointing at one inode each report the same allocation and the walk sums them
  N times: **a file with N hard links contributes N× its size.** This is conservative-by-direction
  rather than by-design — `bytes` is shown to the user as reclaimable space, and under-counting
  would over-promise. It is *not* `du` semantics (§7).

**Sparse files — allocated size, not apparent size.** `bytes` comes from
  `filesize::file_real_size_fast` (`:422`), which on Unix is literally `metadata.blocks() * 512`
  (`filesize-0.2.0/src/lib.rs:68-73`). A 1 GiB file with one 4 KiB block reports ~4 KiB — the
  correct number for a reclaimable-bytes estimate, and why `workspace.rs:2174-2183` labels the
  metric `SizeMetric::Allocated` on unix/windows.

**Unreadable entries — the information is genuinely lost, and that is the architectural cost of
  this design.** There is no `ScanDiagnostic` parameter and no error return on the size path: a
  permission error, a vanished file, and a failed `modified()` all collapse to the same two-word
  outcome — `stats.uncertain = true; break` (`:333-338`, `:396-402`, `:403-409`, `:430-434`). The
  *cause* is discarded. The consequence is contained because `uncertain` is fail-closed:
  `workspace.rs:1892-1907` drops the group and emits a generic `CandidateUncertain` error naming
  only the group display path. A user learns *that* a root could not be measured, never *why*.
  That is a deliberate trade — measurement must not be able to abort a scan — but it is the
  sharpest cost in the module.

**Special files are safe.** Sockets, FIFOs, and device nodes fail `is_file()` (`:421`): one entry,
  one mtime, zero bytes. Critically, **the module never opens an entry for reading** — `read_dir`
  is called only on paths already known to be directories: the single `fs::read_dir` at `:202` is
  reached only through `NestedRepoMarkers::probe`, and every call site guards on `is_dir` first
  (`:615`, `:680`, `:505`, `:581`). A FIFO in a `target/` tree cannot block the walk.

### Why `newest` is the *maximum* mtime

`newest` is `max` over every entry's mtime (`:291-293`, `:410`). For an inactivity test the question
  is "has *anything* here been touched since the cutoff?", and the max answers exactly that: the
  tree is inactive iff `max(mtimes) < cutoff`. The obvious alternative — the root directory's own
  mtime — is wrong in the common case: a `target/` root's mtime tracks only direct-child
  create/rename, not writes deeper inside, so `target/debug/deps/` churning for an hour leaves it
  untouched. The minimum is worse: one ancient file would make an actively-built project look
  inactive. The cost of the max is that it is a *lower bound on activity* — it proves a tree was
  touched, never that it was not. That is precisely why it is evidence rather than a verdict. The
  root is excluded from the max (`:340-343`), so `newest` describes the tree's contents, not the
  directory entry pointing at it.

## 5. Measuring many targets

`measure_many_targets(targets: &[(usize, PathBuf)]) -> Vec<(usize, TargetStats)>` —
  `traverse.rs:592-672`.

Sequence: copy + stable-sort by index (`:186-187`) → drop repeated indices, then classify each
  remaining path with `symlink_metadata`, pushing only real directories into `roots` and
  pre-seeding `stats_by_index` for the rest (`:401-422`) → one `walk_roots` over `roots`
  (`:486-492`) → re-emit in sorted index order (`:560-563`). The empty-input short circuit
  (`:479-484`) exists so a zero-valid-root batch never constructs a pool at all.

**Why the index is threaded through.** Roots must be identified across a shared, interleaved
  stream, and `PathBuf` is the wrong key: the same physical output root can be a `covering` entry
  of several groups, and `workspace.rs` emits one entry per *group position*, not per path. The
  `usize` lets the caller address results positionally while the engine addresses them by root id.
  `workspace.rs:2027-2031` produces indices with `.enumerate()`, which is why index order equals
  input order there. **The index must be unique** — the engine asserts it — and this module now
  enforces that itself rather than inheriting the engine's panic; see §8.

### Divergence risk — flagging for review

**The batch path duplicates the single path; it does not share it.**

| Step | Single | Batch |
|---|---|---|
| root guard | `:418-424` | `:613-622` |
| root skip | `:442-444` | `:651-653` |
| `symlink_metadata` | `:445-451` | `:498-504` |
| `modified()` | `:452-458` | `:505-511` |
| `newest` fold | `:459` | `:560` |
| `entries` `checked_add` | `:460-466` | `:561-567` |
| `filesize` + `checked_add` | `:469-481` | `:570-577` |
| package-directory note | `:467` | `:568` |

Seven near-identical steps, differing in one respect: the single path `break`s on error
  (`:437-439`, `:447-450`, `:454-457`, `:462-465`, `:472-475`, `:477-480`) while the batch path
  gives up on that one root only (`:501-503`, `:507-510`, `:520-521`, `:525-527`, `:532-534`,
  `:564-566`). That difference is *deliberate and correct* —
  the single path can stop its own private pool, whereas in a batch a failure must not abandon
  the other roots — and the `if stats.uncertain { continue; }` guard at `:643-645` restores the
  single path's semantics at root granularity. (The batch's two *sizing* arms do not `continue`
  at all: they set `uncertain` and fall through, and the same guard stops the root on the next
  iteration.) So the two agree *behaviourally*, and `traverse.rs:1014-1056` asserts it on a
  three-root fixture. But nothing structural keeps them in agreement: the arithmetic is written
  out twice, so a change to the size metric in one place and not the other would still pass every
  test in the file. That is the divergence risk.

## 6. Source activity

This is a conceptually different question from §4. `TargetStats` answers "is this *output*
  stale?". `SourceActivity` answers "is anyone still working on this *project*?" A project can
  have two-year-old artifacts and a source file touched five minutes ago — the first question says
  delete, the second says no. The recency *window* is the same in both cases; the *evidence* is
  different.

### `source_activity(project, target, start, cutoff)` — `traverse.rs:696-760`

The recency rule is `time >= cutoff || time > start` (`:590`). Both clauses matter: `cutoff` is
  the inactivity window, and `time > start` catches **future-dated** timestamps (clock skew, a
  restored backup, a deliberately touched file). Production constructs `start` as
  `SystemTime::now()` (`cleanup.rs:3945`); the `+1s` future-clock that keeps the future
  test live exists only in test (`cleanup.rs:13464`) alongside `traverse.rs:1353-1361`.

Evidence is the **maximum** mtime over *non-excluded* entries, with early exit at the first recent
  one (`:707-710`). Excluded from evidence, including their own boundary mtime (`:419-431` and
  `is_excluded` at `:708-728`):

1. `target` and everything under it (`:454-456`);
2. any entry named `.git` / `.hg` / `.svn` (`:674-679`);
3. any directory that *contains* a nested VCS marker, i.e. a nested checkout
   (`:680`).

Rule 3's exclusion of the boundary directory's own mtime is the subtle one, commented as such at
  `:628-635`: a directory's mtime updates when its children change, so without this a nested
  repository's activity would leak into the parent through the boundary directory's timestamp and
  permanently protect it. The predicate is expressed twice — as the descent closure (`:601-619`)
  and as `is_excluded` (`:764-772`) — because the engine's callback decides *where to go* while
  the loop body decides *what counts as evidence*. Both are needed, and both must agree.

Timestamps come from `fs::metadata` (`:649`), which **follows** symlinks, in contrast to the size
  path's `symlink_metadata`. `traverse.rs:313-314` states this preserves the previous
  source-activity semantics for included entries. It is a genuine asymmetry between the two halves
  of the module, and a reviewer should confirm it is intentional rather than a leftover.

### What the guard actually measures — directories count

**This is the load-bearing detail for anyone writing a fixture.** The activity guard reads the
  mtime of **every entry it walks, including directories**: `fs::metadata(&path)` is called on
  each yielded entry with no file-type filter (`:649-656` in the single-output form, `:521-528` in
  the member form), and the walk root itself is *not* excluded — `is_excluded` returns `false` for
  `path == project` (`:851-853`) and `is_excluded_multi` does the same for `path == member_root`
  (`:758-760`). So:

- a member root's own directory mtime is source activity;
- a subdirectory's mtime is source activity, and a directory's mtime moves whenever its
  *children* are created, renamed, or removed.

Consequence: **backdating a workspace's files is not sufficient to make it eligible.** The
  containing directories' mtimes count too and must be backdated as well. A fixture that backdates
  only files will always observe a `Recent` verdict, and a `Quiet` result is unreachable — which
  reads as a bug in the tool when it is the fixture that is wrong. The repository's own end-to-end
  fixture does this correctly (`tests/end_to_end.rs:50-70` backdates the project directory and
  `src/`, `target/`, and `target/debug/` alongside the files, with the comment "The workspace
  directory's own mtime is part of the recency verdict"), and the portable in-repo helper that
  does it is `workspace.rs:6460-6570` (`set_path_modified` plus `backdate_tree`).

> **Known defect (C036 D4, ready since 2026-12-08 — not fixed).** `README.md:138-140` tells a user whose scan
> reports zero groups to "backdate the sources", which is incomplete advice: the guard also keys
> on directory mtimes. The corrective
> ([C036](../plans/implementation/artifact-discovery-cleanup/c036-cli-surface-truthfulness-and-documentation-drift-corrective.md)
> D4) records it as open; this deep dive states the behaviour the README omits.

### `workspace_member_activity(member_root, output_roots, start, cutoff)` — `traverse.rs:772-836`

Structurally identical; the only differences are (a) one output root becomes N (`:708-728`,
  `is_excluded_multi` at `:786-806`) and (b) it excludes *all* of them, including any outside the
  member tree.

**Why a member-aware version is required.** In a Cargo workspace the source activity of the
  *virtual* root is meaningless — the root typically has only `Cargo.toml` and member directories.
  Worse, all members may share one `target/`, so excluding only "the" output root is not
  expressible. `workspace.rs:2215-2222` therefore loops over `workspace_member_roots(ws)` and ORs
  the members: any one recent member protects the whole workspace. `cleanup.rs:5314-5335` repeats
  the loop during revalidation. The single-output `source_activity` is the one-project shape.

### Which function is actually live

**`source_activity` has no production caller.** A repo-wide grep returns the definition
  (`traverse.rs:696`) and exactly one call site: the inline test at `:1527`. Production reaches
   source activity only through `workspace_member_activity`, via `workspace.rs:2217` and
   `cleanup.rs:5316`. `measure_single_target` *is* live in production (`cleanup.rs:5049`,
   `:5841`). `source_activity` is `pub`, so nothing warns about it; it is recorded as
   deliberately-kept dead public API in [overview §10.1](overview.md).

### Combining with a size measurement

The cutoff never enters this module's arithmetic; it arrives as a parameter (`:585-586`) and is
  applied per entry (`:654`). Composition lives upstream:

```text
main.rs:1582        clock_cutoff = scan_start.checked_sub(recency)
workspace.rs:1751   workspace_source_activity(ws, &all_outputs, clock_start, clock_cutoff)
workspace.rs:1797   any owner source-recent -> GroupSkipReason::ActiveSource
workspace.rs:1805   any owner uncertain     -> GroupSkipReason::UncertainSource
workspace.rs:1844   traverse::measure_many_targets(&measure_targets)
workspace.rs:1920   output gate: newest >= clock_cutoff || newest > clock_start
```

Source activity is the **cheap gate that runs before the expensive one**: a recent member
  short-circuits at `workspace.rs:1794-1804` and the group's output roots are never walked at all.
  A candidate the source gate clears is then re-checked in the opposite direction by the output
  gate (`workspace.rs:1920`) — *both* must agree the group is idle.

### What this signal can and cannot prove

**Can prove:** at least one non-excluded entry under a member root has an mtime at or after the
  cutoff, or in the future. A direct observation, and sufficient to refuse action.

**Cannot prove:** that a project is *inactive*. `Quiet` means "no source entry carried a recent
  mtime" — not "no one is working here". A project edited only through a symlinked or out-of-tree
  source directory, one whose edits preserve mtimes, one edited while its member root was
  momentarily unreadable, and one whose only recent file sits inside a nested repo all report
  `Quiet`. A pruned subtree is invisible by construction (`:628-648`). The signal is a **one-sided
  safety test**: `Recent` is authoritative, `Quiet` is merely permissive. Both production callers
  treat it that way (`workspace.rs:1755-1777` skips a group only on `true`; `cleanup.rs:5317-5322`
  aborts only on `true`).

## 7. Dependencies and trade-offs

### `dua-core = "4.1"` — `Cargo.toml:67`

**Verified: used here, and also in `discovery.rs`.** Grep for `dua_core` in `*.rs` returns
  `traverse.rs` (`:256-257`, `:320`, `:323`, `:486`, `:489`, `:495`, `:549`, `:554`, `:596`, `:599`,
  `:703`, `:487`) and `discovery.rs` (`:220-224`, `:228`, `:243`, `:255`, `:283`, `:602`, `:636`,
  `:641-643`, `:694-701`, `:792`, `:881-885`, `:1108-1118`). So `traverse.rs` is the *single
  ownership point* for `dua-core` in the **measurement** path (as `traverse.rs:3-5` claims), not
  the only user of the crate. `examples/traversal-qualification.rs` also uses it directly.

What it buys: a work-stealing parallel directory-read pool with a `ParentFirst` ordering
  guarantee, per-root identity, and a hard no-follow-symlink rule — all of which would otherwise
  be a few hundred lines of hand-rolled concurrency. It is the single biggest reason a
  whole-machine scan is tractable.

**What it does *not* buy — and the module's own doc is careful about this:** `dua-core` supplies
  **no disk-usage semantics at all**. It is a traversal engine. Per-file size comes from
  `filesize` (`:422`, `:540`) and timestamps from `std::fs`. `traverse.rs:8-14` says exactly this,
  and the code matches: `entry.metadata()` is never read; every entry is re-`stat`ed from the
  path.

**The `dua-core` boundary and error attribution.** `dua_core::RootEvent::Entry` carries a bare
  `io::Result<Entry>` (`dua-core lib.rs:276-278`): the payload is an `io::Error` with **no path**,
  and the accompanying root index identifies the *root*, not the failing subtree. Per-subtree
  error attribution is therefore impossible without re-walking a root as its own walk root. This
  module does not attempt one: a `RootEvent::Entry(Err(_))` marks the whole root `uncertain`
  (`:549-553`) and the cause is discarded, exactly as in the single-root path (`:335-338`). The
  pinned version is `dua-core` 4.1.0 (`Cargo.lock`).

**`filesize = "0.2"` — `Cargo.toml:68`. Verified: used *only* here.** A repo-wide grep for
  `filesize` in `*.rs` returns exactly two call sites, both in `traverse.rs` (`:422`, `:540`). If
  this module were deleted the dependency would be orphaned. All three platform branches are real:

| Platform | Implementation | Reported number |
|---|---|---|
| unix | `metadata.blocks() * 512` (`filesize-0.2.0/src/lib.rs:68-73`) | **Allocated.** Sparse files shrink; empty files report 0. |
| windows | `GetCompressedFileSizeW` on a **canonicalized** path (`:263-311`) | On-disk, compression-aware. |
| other | `metadata.len()` (`:323-333`) | **Apparent.** |

**The accuracy story, stated precisely — and its limit.** This is real allocated-bytes accounting,
  not `len()`: sparse files, compression, and block rounding are all reflected, which is what
  makes "bytes you would reclaim" honest. **It is not `du`, and the difference matters.** `du`
  dedups inodes; this sums `st_blocks` per directory entry, so hard-linked trees are over-counted
  and shared/reflinked blocks (APFS clones, btrfs) are counted once per dirent rather than once
  per physical extent. The figure is a *per-entry allocated-bytes estimate*, not a filesystem-wide
  disk-usage figure. For Cargo `target/` trees — overwhelmingly non-hard-linked, non-reflinked
  regular files — it is close; for anything else it is an upper bound in the safe direction.
  `workspace.rs:1938-1947` independently re-derives the same label from `cfg(any(unix, windows))`.
  The two cfg pairs agree today, which is what makes the label true, but it *is* a duplicated
  claim about a dependency's internals.

One Windows-specific hazard, verifiable and worth stating: that path calls `std::fs::canonicalize`
  (`filesize-0.2.0/src/lib.rs:86`) before querying size. Canonicalize fails on a file that exists
  but is unopenable, and fails if the file vanishes between walk and sizing — turning a race into
  `Err` → `uncertain`, i.e. fail-closed, not a miscount. A symlinked *file* inside a target tree
  would be canonicalized to its target and sized there; that is a plausible but unverified Windows
  path, and this environment has no Windows fixture to test it.

### Performance trade-offs visible in the code

| Cost | Where | Note |
|---|---|---|
| **Proof sizing re-stats; Linux and macOS inventory does not.** `measure_single_target` (`:416`) re-stats every entry, and so does Windows inventory inside `note_inventory_entry` (`:494`). Linux inventory passes the walker's `std::fs::Metadata` to `filesize`. macOS inventory uses `allocated_size()` (`blocks * 512`) and `modified()`. A missing stat, a metadata error, or a missing mtime marks that root `uncertain`. | `:416`, `:494` | The proof re-stat is the vanish check. Inventory on Linux and macOS trusts the walker because that metadata is the same allocated-size figure. Windows compressed size is a different number, so that inventory path keeps the re-stat. |
| `PathBuf` allocated per entry. `entry.path()` joins parent + filename and returns an owned `PathBuf` (`dua-core lib.rs:748`). | `:340`, `:502` | O(entries) heap allocations. Unavoidable given the re-stat design. |
| **Double directory read in source activity.** The descend closure and the entry classification used to ask the same question of the same directory, each costing a `fs::read_dir`. | `:615` + `:680`, and `:505` + `:552` | **Fixed.** One definition, `contains_vcs_marker` (`:254-262`), behind a `NestedRepoMarkers` memo (`:49-65`) shared by both. Only *positives* are recorded, so the memo is bounded by the number of nested repositories rather than by the size of the tree, and a miss costs exactly what it cost before — the entry loop degrades to the old behaviour rather than to a wrong answer. |
| O(entries) with two passes for roots. `symlink_metadata` runs once in the batch pre-pass and again per entry inside the walk. | `:468`, `:514` | |
| `root_paths` clones every path. | `:485` | O(roots) `PathBuf` clones per batch, for a comparison that only ever needs the root's own `path()`. |
| Sizing is O(bytes-of-inodes), not O(bytes). | — | Measuring a 40 GB tree costs one `st_blocks` lookup per file, not a read. This is the property that makes whole-machine sizing affordable. |

Hot spots for a whole-machine scan, in order: the double `stat` per entry; and — outside
  this module — the sheer number of
  entries, which is why `worker_threads()`'s cap of 8 is a *deliberate* limit (`:241-245`:
  "candidate count never spawns unbounded worker pools") rather than a missing feature.

## 8. Invariants and edge cases

**Are results deterministic given identical filesystem state?** **Yes for all measured values,
  with one exception.** `bytes` and `entries` are `checked_add` sums over the entry set and
  `newest` is a `max` fold (`:291-293`, `:411-417`, `:529-535`). All three are commutative and
  associative, so the traversal interleaving cannot change them. The `ParentFirst` order plus the
  `|| _` `Finished` no-op (`:554`) means no event is counted twice. `Ordering` is restored by
  index at `:560-563`, so even the `Vec` is deterministic.

**The exception:** `SourceActivity::Recent(t)` carries the **first** recent timestamp found, not
  the maximum (`:655`, `:527`), so `t` depends on which worker reached the entry first. In
  practice no production consumer reads the payload — `workspace.rs:2862` and `cleanup.rs:5317`
  both match `Recent(_)`. `Quiet(Option<SystemTime>)` *is* read (`cleanup.rs:5323-5325`) and *is*
  deterministic, because it is the `max`. If a future caller starts reading the `Recent` payload,
  it inherits scheduling nondeterminism.

**Does thread count change measured values, or only how fast they arrive?** **Only the speed.**
  `worker_threads()` (`:250-254`) reaches the engine as `threads` and nothing else; it appears in no
  accumulator, no threshold, no comparison. `traverse.rs:1286-1300` asserts the *pool* does not grow
  with candidate count, and `traverse.rs:1014-1056` asserts single/batch agreement — but neither
  runs the same measurement at two different thread counts. The
  `sequential_and_parallel_refreshes_produce_the_same_workspace_graph_and_disposition` test
  (`cleanup.rs:13404-13481`) compares 1 vs 4 workers in `refresh_proof_universe_with_limit`, which
  is a *different* concurrency knob; it proves parity for the workspace-graph refresh, not for
  `traverse`.

**32-bit overflow.** **No risk, and the premise in the brief is wrong.** Both accumulators are
  `u64` (`:265-266`), not `usize`, and both additions go through `checked_add`, which sets
  `uncertain` rather than wrapping (`:411`, `:423`, `:529`, `:541`). The only
  `usize` in the public surface is `worker_threads()`'s return. The one width-sensitive value is
  internal to `dua-core`: `DirectoryId` is `NonZeroU32` and its constructor carries
  `.expect("directory identifier overflow")` (`dua-core lib.rs:188`, `:1547`) — reachable only
  past 2^32 directories in one walk.

**Edge cases:**

| Input | Result | Location |
|---|---|---|
| Nonexistent path | `TargetStats { bytes: 0, entries: 0, newest: None, uncertain: true }` | `:311-317` |
| A regular file, not a directory | Identical to nonexistent — `is_dir()` fails the match | `:311-317` |
| An empty directory | `entries: 0, bytes: 0, newest: None, **uncertain: false**` | `:340-343` |
| A path the process cannot open | Root guard passes, walk yields `Err` → `uncertain: true` | `:333-339` |
| An unreadable *sub*directory | Entry error → `uncertain`, `break` | `:333-339` |
| A directory of only empty files | `bytes: 0` but `entries: N`, `uncertain: false` — not "empty" | `:421-435` |
| A symlink as the target root | `uncertain: true` (rejected by the guard) | `:311-317` |

The empty-directory row is why `workspace.rs:1908` gates on `entries == 0` rather than `bytes == 0`: a target containing 10 000 zero-byte files is a real build artifact tree with real
  reclaimable inodes, and gating on bytes would silently classify it as empty.

**Max depth or file-count budget?** **None, in this module.** There is no depth cap, no entry cap,
  and no timeout anywhere in `traverse.rs`. A pathological tree is bounded only by the filesystem,
  by the error-to-`uncertain` path, and — for the activity functions only — by the early exit at
  `:654-656`, which is an emergent budget for *active* projects rather than a designed one.
  Nothing truncates silently, because there is no truncation; a run that cannot finish simply runs
  longer. Note the asymmetry: the size walks have no early exit at all, so a single enormous
  output root costs its full traversal no matter how many siblings are measured concurrently.

**Can this module panic? Not any more — the one reachable path is closed.** It used to.
  `dua_core::walk_roots` asserts root-index uniqueness:
  `assert_eq!(indices.len(), roots.len(), "root indices must be unique")` (`dua-core lib.rs:659`).
  `measure_many_targets` used to copy indices straight from its input (`:454-455`) into `roots`
  (`:1846`) and pass them to `walk_roots` (`:517-523`) with no dedup, so **a caller passing two
  targets with the same `usize` panicked inside the engine.** The fix is a `seen_indices` set
  (`:459`) and a `continue` on a repeat (`:408-410`): the first occurrence wins, later duplicates
  are dropped, and every occurrence of that index reports the one measurement. The behaviour is
  stated in the function's own doc comment (`:443-447`) and pinned by
  `duplicate_candidate_indices_do_not_panic_and_are_measured_once` (`:1060`).

  The invariant that matters now is enforced *in this module* rather than in the engine: the
  caller may repeat an index, and the module guarantees one result per input with identical
  statistics for identical indices. What it no longer guarantees is that a repeated index means
  two distinct physical targets — the second path is silently not measured. A caller that passes
  the same index for two distinct roots and expects both to be sized now gets the first one's
  numbers twice.

Otherwise: no `unwrap`, no `expect`, no slicing, and no integer casts in the production half of
  `traverse.rs` — every fallible step is a `match` that sets `uncertain`. The `unwrap_or_default()`
  at `:482` and `:562` is a `HashMap` miss fallback that yields a default `TargetStats`; it is
  reached only if a root was somehow neither walked nor pre-seeded, and the caller treats the
  resulting `uncertain: false, entries: 0` as empty rather than failed. The only `panic!` in the
  file is a test assertion (`:968`).

**Filesystem changes during the walk.** The walk **skips and marks uncertain**; it neither aborts
  nor silently miscounts. A file deleted between `readdir` and `symlink_metadata` yields `Err` at
  `:398-401` (single) or `:515-519` (batch) → `uncertain = true`. In the batch path the `if
  stats.uncertain { continue; }` guard at `:499-501` then stops that root from accumulating
  anything further, so **no partial measurement is ever presented as a complete one** — the
  property `traverse.rs:13-14` claims. On Windows the extra `fs::canonicalize` inside `filesize`
  (§7) is a second TOCTOU window that also resolves to `Err` → `uncertain`.

**This is measurement, not authorization.** A measurement taken at scan time says nothing about
  the state at delete time — a build can start between the two. The architecture handles that one
  layer up: `cleanup.rs:5310-5335` re-runs `workspace_member_activity` *and*
  `measure_single_target` immediately before deletion and converts any `Recent` verdict, any fresh
  `newest`, and any `uncertain` into a hard `Err` that blocks the transaction
  (`cleanup.rs:5049`, `:5333-5338`, `:5084-5092`, `:5344-5349`). That is invariant 3 in [the
  overview](overview.md) implemented, and it is the reason this module can be as trusting as it
  is.

## 9. Testing

**The briefing's premise is wrong: `traverse.rs` does have an inline test module.**
  `traverse.rs:1002-1582` — 581 lines, 18 tests, all under `#[cfg(test)] mod tests`:

| Test | Line | What it establishes |
|---|---|---|
| `worker_pool_is_bounded` | `:1010` | `worker_threads()` is in `1..=8` |
| `single_and_batched_target_measures_agree` | `:1016` | Batch and single agree on `entries` and `bytes` for 3 roots — the cross-check for §5's duplication |
| `duplicate_candidate_indices_do_not_panic_and_are_measured_once` | `:1060` | A repeated `candidate_index` is measured once and every occurrence reports that one measurement, instead of tripping `dua_core::walk_roots`' `assert_eq!` |
| `candidate_count_does_not_grow_worker_pool` | `:1285` | 32 roots still measure, pool still ≤ 8 |
| `synthetic_wide_and_deep_trees_count_entries` | `:1302` | 64 flat files → 64 entries; 12 nested dirs + 1 file → 13 entries (root excluded) |
| `source_scan_short_circuits_recent_files` | `:1353` | A fresh file yields `Recent`, not `Quiet` |

`tests/end_to_end.rs` and `tests/cli_contract.rs` give indirect end-to-end coverage:
  `end_to_end.rs:205-210` asserts a real artifact is *sized* through the JSON contract (`bytes >= 8192`, and the human formatter agrees), and `end_to_end.rs:50-70` backdates both files and
  directories — with a `windows`-specific helper, because directory mtime is part of the verdict
  (`workspace.rs:6460-6570`).

`scripts/release-benchmark.py` is a genuine indirect gate: `COUNTER_KEYS` (`:230-240`) includes
  `groups_measured`, `reportable`, and `bytes`, and `TIMING_KEYS` (`:212-223`) includes
  `source_activity` and `output_sizing`. `bytes` and `reportable` are produced entirely by this
  module, so a semantic change to sizing or to the uncertainty rule moves those counters and fails
  `.github/workflows/ci.yml:156`. Wall-clock timings are recorded but never gated
  (`release-benchmark.py:12-14`).

`examples/traversal-qualification.rs` is **not** a test of this module. It re-implements its own
  walk over `policy::global_discovery_policy()`'s roots (`:220-294`) to qualify the *engine and the
  prune callback*, and its stage 6 calls `discovery::discover_manifests_with_attribution`
  (`:205-210`). It does not call into `traverse.rs` at all — it re-uses the same `dua-core` engine
  over the same production roots. It is run manually —
  `cargo run --release --example traversal-qualification -- <stage> [workers] [completion]` (`:3`) —
  and a repo-wide grep finds
  **no CI reference to it**. Its `workers` argument is clamped to 32 (`:254`) and defaults to 8
  (`:23`), so it can explore thread-count effects production cannot; nothing asserts anything
  about its output.

### Under-verified properties

Filesystem measurement is the easiest thing in this project to test against a fixture that does
  not represent reality, and the project's own `plans/registry.md` lesson applies verbatim: *a
  green test proves only that its own premises hold* ([the overview](overview.md)
  §11). Four gaps:

1. **Allocated-vs-apparent is asserted for one sparse file, and nowhere else.**
   `single_and_batched_target_measures_agree` (`src/traverse.rs:1014`) creates
   a hole with `set_len` and requires the batched inventory and
   `measure_single_target` to report the same `bytes`, and on Unix requires
   that figure to be below the apparent length. A compressed NTFS file, an
   APFS clone, and a hard link are still untested. A `filesize` change that
   preserved sparse-file agreement would still pass. The Windows inventory
   path re-stats, so the same assertion is what fails an accidental Windows
   shortcut that reported a different byte count.
2. **The uncertainty paths are almost entirely untested.** No test in
   `traverse.rs` constructs a permission error, a mid-walk deletion, an EMFILE, or a vanished
     file; the batch-vs-single parity test (`:1016-1059`) runs on a healthy temp dir where every
  `stat` succeeds. The *consequences* of uncertainty are well covered
   (`workspace.rs:2280-2289`, `cleanup.rs:5050-5055`), but the module's ability to *produce*
     `uncertain` from each failure mode (walk error `:333-338`, `symlink_metadata` error
     `:396-402`, `modified()` error `:403-409`, `filesize` error `:430-434`, `entries` overflow
     `:411-417`, `bytes` overflow `:423-429`) is untested per mode. The two overflow branches are
     unreachable in practice and untestable without injection.
3. **The nested-repository boundary rule** — specifically the decision to
   exclude the boundary directory's own mtime (`:589-592`) — is verified only indirectly, by
   `workspace.rs:3021-3051`, which tests that a *recent output file* does not protect a
   workspace and a *recent source file* does. The nested-repo case the comment describes is not
   covered by any test I could find.
4. **The directory-mtime rule is untested, and the one test that looks like it covers the rule
   does not discriminate it.** `source_scan_short_circuits_recent_files` (`:1353`) writes one
   fresh file into a freshly created temp directory, and the walk root is the temp directory
   itself — whose own mtime is fresh and is *not* excluded (`:621-623`). The walk yields the root
   first, so `Recent` is returned on the root's directory mtime before the file is ever examined.
   The test would still pass if the file were deleted, if the guard ignored files entirely, or
   if directories were excluded from the evidence. What would discriminate the behaviour is a
   pair of fixtures with opposite signs: a backdated file under a *fresh* directory (expect
   `Recent`) and a fresh file under a *backdated* directory (expect `Recent` as well, because the
   directory's mtime moved when the file was written). Neither exists.

## 10. Review checklist

1. **`traverse.rs:174` / `:291-294`** — the two exits. Any change that can
   return a `TargetStats` without `uncertain` being set is a safety regression:
    `traverse.rs:13-14` promises no partial scan is presented as complete, and `cleanup.rs:5050-5055`
      turns `uncertain` into a block.
2. **`traverse.rs:191` + `:531-533`** — the dedup guard that keeps caller indices unique before
   `walk_roots` (`:533-539`) can assert uniqueness (`dua-core lib.rs:659`). If you add a second
     producer of indices, keep the dedup — and remember that the *first* occurrence of an index
     wins, so a repeated index now silently drops the second path rather than measuring it.
3. **`traverse.rs:186-187` vs `:180`** — the doc promises "input order", the
   code delivers "index-sorted order". They agree only because `workspace.rs:1835-1839` uses
     `.enumerate()`. Either fix the doc or document the uniqueness + ascending precondition.
4. **`measure_single_target` (`traverse.rs:414`) and the Windows arm of
   `note_inventory_entry` (`:494`)** — the re-stat. Linux and macOS inventory
   read the walker's metadata instead. The proof path must keep the re-stat:
   it is the vanish check immediately before `cargo clean`. An inventory
   shortcut that disagrees with `measure_single_target` on a stable tree is
   a stop, not a fix to the proof function.
5. **`workspace.rs:2174-2183` vs `filesize-0.2.0/src/lib.rs:58-126`**
   — the `SizeMetric` label is a second, hand-maintained statement about which platform branch of
     a dependency actually ran. Change one cfg, change both.
6. **`traverse.rs:340-408` vs `:500-520`** (and `:545-565` vs `:587-607`) —
   the exclusion rule is written twice per function, once for descent and once for evidence. Any
     change to one copy must be made to the other, and nothing enforces it.
7. **`traverse.rs:694` vs `:499`** — `fs::metadata` (follows symlinks) in the
   activity path against `fs::symlink_metadata` (does not) in the sizing path. The asymmetry is
     documented at `traverse.rs:313-314`; confirm it is still wanted rather than inherited.
8. **`traverse.rs:432-435`, `:501-504`, `:508-511`, `:531-534`** — the four
   `uncertain` sites in the single path. They discard the error, so the diagnostic a user can
     eventually see (`workspace.rs:1894-1898`) names the group but not the cause. If the project
     ever wants actionable "permission denied on X", this is the place to thread it.
9. **`traverse.rs:158`** — `meta.is_file()` is the only byte-contributing
   branch. Adding sockets, or trusting `entry.file_type` from the walk instead of the fresh
     `symlink_metadata`, changes the byte total and the Windows behaviour of `filesize`'s
     `canonicalize` in ways nothing in the suite would catch.
10. **`traverse.rs:436` / `:581`** — `Recent(t)` carries the first recent
    timestamp, not the max. Every current caller discards it (`workspace.rs:2218`,
      `cleanup.rs:5317`), which is the only reason this is not a determinism bug. A caller that
      starts reading `t` inherits scheduling nondeterminism.
11. **`traverse.rs:430-437` / `:575-582`** — the activity guard reads the mtime of every entry
    it walks, **including directories**, and the walk root is not excluded. Any change that
    filters the guard down to regular files silently changes which projects count as active, and
    the existing test (`traverse.rs:667-679`) would not notice.
