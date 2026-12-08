# C054 — Worktree Scope and Reporting Corrective

Status: **proposed**

Date: 2026-12-08.

Draft. Raised by the operator-directed review of 2026-12-08, whose stated
usecase is:

> to be able to run "cargo cleanme" from a directory from ~/projects for
> example and we enumerate every repo, including repos which may contain
> multiple worktrees and clean them all if needed successfully. or, same
> behavior with "cargo cleanme --full" and ("cargo cleanme scan" in terms of
> locating directories).

Not implementation-ready: D1 and D3 amend deliberate safety decisions
(ADR 001's C003 clarification and `architecture/07-workspace.md:937-943`),
which needs owner authority. D2 and D4 are behaviour defects with no
authority question.

Repository baseline: `main` at `d482391` (0.2.15 published).
Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.
Corrects: the scope and reporting behaviour of ADR 001's C003 clarification
(`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:207-212`)
as it applies to worktree layouts.
Amends: ADR 001's C003 clarification, if the owner approves D1 and D3.
Related: C048 (idle artifact cleanup), M020 (the quiet human surface),
C040 (working-directory scope), M018 (the Full cleanup gate), C047
(per-learned-root blocking), C053 (the default output surface).

## Objective

Make the usecase work end to end: **every repository under a `~/projects`
shaped directory, and every worktree inside each repository, is enumerated,
cleaned, and accounted for.**

The enumeration half already works. The cleaning half does not, for two
reasons that have nothing to do with each other:

1. An **empty** output directory in one group withholds the whole
   workspace's cleanup, including the sibling groups' real bytes.
2. A recent timestamp anywhere in the **worktree subtree** makes the
   **parent** repository look like it is being worked on, so the parent's
   own `target/` is skipped — and, because that is the parent's only
   group, the parent vanishes from every surface rather than appearing as
   a skip.

And underneath both sits a third defect: **a workspace that is skipped for
a reason produces no unit, no row, and no diagnostic.** It does not appear
in the report, it does not appear in the JSON, and `summary.skipped` stays
zero. Only `--stats` reveals it.

## Non-goals

- **Not** the ownership proof. C048's classification, ADR 001's boundary,
  and `allowed_output_roots` are untouched.
- **Not** the deletion mechanism. Cleanup stays `cargo clean`.
- **Not** the selection anchor. ADR 008's spellings, `clean --known`, and
  the working-directory anchor (C040, ADR 009) are untouched.
- **Not** the exit codes, the JSON envelope's shape, or the reason-code
  vocabulary. D3's fix uses the existing `skipped_outside_selection`
  precedent rather than adding a code.
- **Not** the Full cleanup's proof boundary (ADR 008 `5). The Full cleanup
  reproduced the Routine cleanup's units exactly in the measurements below;
  that is a fact this plan records, not a target it changes.
- **Not** C053. The print-volume contract is C053's.

## Readiness

**Proposed, not ready.** D1 and D3 amend deliberate safety decisions and
need owner authority:

1. **D1** narrows ADR 001's C003 clarification. The amendment is narrow by
   construction — it removes exactly one reason (`EmptyOutput`) from the
   bar list — but it is still an amendment to an accepted ADR, and
   `plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md`
   is amended by reference with the change dated and attributed.
2. **D3** adds a reported row where there was none. It follows a precedent
   already in the code (`src/cleanup.rs:4034-4040`), so it is the weaker
   of the two requests, but it changes what the report contains.

D2 and D4 need no authority: D2 is a defect with no rule behind it, and
D4 is an evidence gap.

**WP-A is the gating dependency for D1.** The amendment's premise is that
`cargo clean` against an empty sibling output root is a no-op. That is an
assumption until WP-A proves it, and if it is false the amendment is
wrong. Run WP-A before taking D1 to the owner.

**No dependency on another plan.** C054 is independent of C053. Its
documentation half (D5) is discharged into C036.

## The measured baseline

All measurements are from 2026-12-08, against the prebuilt
`target/debug/cargo-cleanme`, with the operator's real learned state
backed up and md5-verified unchanged. The fixture lived under a real path
(`/tmp` is a symlink on macOS) and has been removed.

### A bounded `~/projects`-shaped fixture

Six repositories and worktrees under one directory:

| Repository | Shape |
|---|---|
| `repo-a` | plain, one member |
| `repo-b` | plus two worktrees in `.worktrees/` |
| `repo-c` | plus one worktree whose member crate `crates/member` has an **empty** `target/` |
| `repo-broken` | malformed `Cargo.toml` |

**Bare `cargo cleanme --dry-run` from the fixture root produced 6 units** —
every repository *and* every worktree, each as its own `private` unit. Five
were simulated; one was `skipped_safety`. `scope: "routine"`,
`selected_roots: […/projects]`.

**`cargo cleanme scan .` then `cargo cleanme --full --dry-run` produced
the identical 6 units.** The scan found 7 manifests and 6 groups, learned
one root, and `--full` reproduced the Routine result exactly. The usecase's
`--full` and `scan` spellings are therefore **equivalent to the bare
spelling today** — they inherit its defects rather than adding to them.

### The real machine

`/Users/davidbowman/projects` **is** a learned root (18 roots in the
learned state; **0** of them under a `.worktrees` directory). A real dry
run from it produced 6 units (3 worktrees and 3 others), **51 unresolved
participants** (40 `locate`, 11 `metadata`), `scope_blocked: false`, and
0 stderr lines. `scan .` produced 9 groups and a 44.80 GiB inventory, with
1 stderr line (the diagnostics count, `src/main.rs:2015`).

The learned-state diff after the scan showed **0 roots added and 0 removed**
— only observation timestamps changed, which is `scan ROOT`'s documented
job.

### The live Full-cleanup rehearsal

4 units cleaned, 1 skipped:

| Unit | Bytes | Outcome |
|---|---|---|
| `codegg/.worktrees/feat-auto-20261128-eff72923` | 107.01 GiB | cleaned |
| `eggui/.worktrees/feat-auto-20261108-d00a2f2b` | 1.67 GiB | cleaned |
| `gregg/.worktrees/feat-auto-20261114-5a9d5203` | 3.65 GiB | **`skipped_safety`** |

The 107 GiB case is the proof that the happy path works: a worktree's
`target/` is a first-class, private, cleanable unit.

## Defects

### D1 — An empty sibling output group withholds the whole unit

**Severity:** high / destructive capability withheld.

An output group with **zero entries** is skipped with
`GroupSkipReason::EmptyOutput` (`src/workspace.rs:2461-2470`). At unit
level, `unit_skip_code` (`src/cleanup.rs:3760-3786`) maps any group whose
`measured` is `None`: `ActiveSource` and `ActiveOutput` become
`SkippedActive`; `UncertainSource`, `UncertainOwnership` and
`UncertainMeasurement` become `SkippedUncertain`; **everything else —
including `EmptyOutput` — becomes `SkippedSafety`**.

The unit-wide destructive gate at `src/cleanup.rs:2906-2911` then refuses
the whole unit:

> Every physical group the invocation can affect must be an idle artifact
> directory: private, shared, or external, and measured. Uncertain output
> blocks the unit. No Cargo process is spawned for any subset of a unit.

So a workspace whose `crates/member/target/` exists but is empty cannot
clean its own `target/`, which holds the actual bytes.

**Live instance.** `gregg/.worktrees/feat-auto-20261114-5a9d5203` has a
member crate `crates/greggd/target` that exists with **0 entries**, while
the worktree's own `target/` holds 5 entries. The unit was reported
`skipped_safety` and **3.65 GiB were not cleaned**.

**This is a deliberate safety rule, not an oversight.** ADR 001's C003
clarification (`plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md:207-212`)
requires that "every physical group touched by that OutputSet must
independently satisfy the destructive ownership and authorization boundary
before Cargo clean may run", and `architecture/07-workspace.md:937-943`
records the consequence: "one bad sibling withholds the whole". C054
proposes a **narrow amendment** to that rule, and the amendment needs owner
authority.

**The proposed amendment.** An output group with zero entries is not a
barrier, because `cargo clean` pointed at an empty artifact directory
removes nothing: there is no destructive consequence to gate. The
amendment does **not** touch `ActiveSource`, `ActiveOutput`, or any
`Uncertain*` reason — those stay bars. The amendment is therefore
*strictly* a reduction in over-refusal, never a relaxation of an activity
or uncertainty bar.

**The amendment must be proved, not assumed.** The work package below
includes a test that runs `cargo clean` against a workspace with an empty
sibling output root and shows that the sibling's contents are unaffected —
because "cargo clean against an empty directory is a no-op" is the premise
the whole amendment rests on, and it is currently an assumption.

**A test pins the current behaviour.** `unit_with_unmeasured_sibling_is_not_fully_measured`
(`src/workspace.rs:7464-7494`) asserts that a measured `target/` beside
an existing-but-never-populated `build/` yields a unit that is **not**
`fully_measured()`, with `assert_eq!(unmeasured.skip, Some(GroupSkipReason::EmptyOutput))`
at `src/workspace.rs:7492`. Under `AGENTS.md` `5, that test is rewritten
**first**, so the fix cannot leave a green test pinning the new bug.

### D2 — Recent timestamps in the worktree subtree protect the parent repository's target

**Severity:** high / silent capability withheld.

The mechanism, isolated by experiment and then traced to source:

1. A workspace's source-activity verdict comes from
   `workspace_source_activity` (`src/workspace.rs:2811-2830`), which calls
   `inventory_member_roots_activity` (`src/traverse.rs:820-910`). That
   walk descends the workspace's member roots and stats **every entry**,
   directories included.
2. The walk treats a directory as a nested-repository boundary when it
   contains a child whose *name* is `.git`, `.hg` or `.svn`
   (`src/traverse.rs:254-262`, `src/traverse.rs:344-346`). It matches
   **names, not types**.
3. A `git worktree` checkout holds a `.git` **file**, not a directory —
   so the checkout directory *is* a boundary. The **container** directory
   `.worktrees/` holds a child named `wt-a`, which is not a VCS name, so
   **the container is not a boundary** and the walk descends into it and
   stats it.
4. `git worktree add` bumps the container's mtime and creates a checkout
   beneath it. The walk stats the container and the checkout, so a recent
   timestamp **anywhere in the `.worktrees` subtree** reads as the
   parent's source activity.
5. A group whose owner is source-recent is skipped with
   `GroupSkipReason::ActiveSource` at `src/workspace.rs:2280-2287`, and
   `counters.active_skipped` is incremented.

**The discriminating experiment** (bounded fixture, one repo with two
worktrees):

| Action | Result |
|---|---|
| touch the parent's own source file | parent **protected** (`active_skipped=3`, parent absent from the units) |
| touch only the parent's `target/` mtime | parent **present** (`active_skipped=2`) |
| bump only `.worktrees/` | parent **absent** (protected) |
| backdate the `.worktrees/` subtree | parent **returns** |

So the parent's verdict is decided by the `.worktrees` subtree's
timestamps, and the parent's own `target/` timestamp does not protect it.

**What the experiment does and does not isolate.** It isolates the
*subtree*: the parent's verdict flips when the `.worktrees` subtree's
timestamps change, and it does not flip when only the parent's `target/`
is touched. It does **not** separate the container's own mtime from its
children's — the backdating pass covered the subtree, the container
included — so the claim here is "a recent timestamp anywhere in the
`.worktrees` subtree", not "the container's mtime alone". T7 is the test
that separates them, and it is written to fail if the fix excludes only
the container.

**The consequence is silent.** The parent's target is skipped; the parent
is its own workspace with its own group; that group is the only measured
one; so D3 applies and the parent **disappears entirely** — no row, no
diagnostic, `summary.skipped` still zero.

**A related case, distinct from D1.** The real `eggui` has a `target/`
with **150 entries but no `CACHEDIR.TAG`**. The group is never measured
(`groups_measured=0`), so **no unit exists at all** — not a skip, not a
row. That is the "no measured output → no unit" rule, and it is separate
from both D1 and D2; it is recorded here because it has the same *visible*
effect (nothing on any surface) and must not be conflated with them.

### D3 — A skipped workspace produces no unit, no row, and no diagnostic

**Severity:** high / silent accounting gap.

`build_cleanup_units` (`src/workspace.rs:2738-2810`) skips a workspace
whose affected groups are all unmeasured:

```rust
// A workspace with no reportable affected output is not a
// cleanup unit at all.
if !affected.iter().any(|g| g.measured.is_some()) {
    continue;
}
```

(`src/workspace.rs:2779-2783`.) The consequences compound D1 and D2:

- the workspace has **no row** in the human report and **no entry** in the
  JSON `results`;
- `summary.skipped` stays **0** — the skipped count counts *units*, and
  there is no unit;
- **no diagnostic** is emitted, because a diagnostic is attached to a group
  or a workspace, and neither reaches the report;
- the only place the fact exists is the `--stats` counters
  (`active_skipped`, `empty_skipped`, `groups_measured`).

**A test pins this too.** `workspace_without_reportable_output_is_not_a_cleanup_unit`
(`src/workspace.rs:7497-7517`) asserts `units.is_empty()` with the
message "an empty output directory is not a unit". That assertion is
*correct for the empty case* — there is genuinely nothing to clean — and
*wrong for the skipped case*, where there is something to clean and a
reason not to. The test is rewritten **first**, split into the two cases.

**The precedent is already in the code.** `src/cleanup.rs:4034-4040`:

> They are reported with `SkippedOutsideSelection` rather than dropped: a
> selection that silently discarded units would recreate the silent-no-op
> defect, where a configured `scan.root` made the `--known` spelling
> report a successful run it never performed.

That is precisely D3's shape, and the code already names the anti-pattern
("the silent-no-op defect"). The fix follows the precedent: a workspace
whose groups were all skipped for a reason is **reported as a skipped
unit**, with the reason code that matches its skip reason.

### D4 — The "empty" measurement semantics are not pinned

**Severity:** medium / evidence gap.

Two different situations both look empty from the outside, and the plan
above must not conflate them:

| Situation | Measured | Unit |
|---|---|---|
| `target/` exists and has entries, but its measured entry count is 0 (for example `target/debug` present and empty) | 0 bytes | a **0-byte unit** |
| `target/` exists with **0 entries** | none | `EmptyOutput` → no unit (D3) |

The first is a real, cleanable, zero-byte unit. The second is the
`EmptyOutput` case. A prior derivation of this area could not establish
how a target containing only a subdirectory yields `entries == 0`, because
`src/workspace.rs:2461` is a presence check while
`src/traverse.rs:344-408` counts every non-root entry including
directories; the two readings were reconciled by measurement, not by
reading. That reconciliation is exactly what a test must carry, so the
distinction is pinned rather than re-derived.

### D5 — Newly found citation drift in the deep dive this corrective touches

**Severity:** low / documentation.

`architecture/07-workspace.md:925-958` cites the functions C054 changes
with the **bare `:N`** form, which `scripts/check-doc-citations.py` does
not resolve (it resolves the `file.rs:N` form only). Re-derived against
the current source on 2026-12-08, **every one of those citations is
stale**:

| Deep dive claim | Current source |
|---|---|
| `fully_measured()` at `:2410-2412` | `src/workspace.rs:2728` |
| map to groups `:2428` | `src/workspace.rs:2633` |
| collect `unmapped` `:2429-2437` | `src/workspace.rs:2747` |
| skip if both empty `:2438-2440` | `src/workspace.rs:2756` |
| skip if no affected group measured `:2461-2465` | `src/workspace.rs:2781` |
| `covering` `:2466-2471` | `src/workspace.rs:2784` |
| `bytes` `:2472-2475` | `src/workspace.rs:2790` |
| sort `:2489` | `src/workspace.rs:2807` |

The section's own heading (`build_cleanup_units (:2738-2809)`) is
correct, which is what makes the inner citations look right on a skim. This
is the drift `AGENTS.md` `6 warns about, in the one form the citation
gate cannot catch. It is a documentation defect and therefore extends
**C036**, which `plans/registry.md:50` names as the home for one.

## Invariants

- **I1 — The universe may only grow.** Nothing here narrows the discovery
  scope, the classification universe, or the selection anchor. ADR 006's
  shared-output protection stays structurally intact.
- **I2 — Activity and uncertainty remain bars.** `ActiveSource`,
  `ActiveOutput`, `UncertainSource`, `UncertainOwnership` and
  `UncertainMeasurement` continue to withhold their units. D1's amendment
  removes exactly one reason — `EmptyOutput` — from the bar list, and
  nothing else.
- **I3 — The destructive mechanism is unchanged.** Deletion stays
  `cargo clean`, one invocation per unit, with no subset-of-unit spawn.
- **I4 — The machine contract's shape is unchanged.** The JSON envelope,
  the reason-code vocabulary, and the exit codes are untouched. D3's fix
  produces rows of the existing shapes.
- **I5 — Ownership proof is unchanged.** No path becomes cleanable that
  was not already proven cleanable by its own group's classification.
- **I6 — No new spawn site.** Every external `cargo` invocation still goes
  through the `CargoRunner` / `CleanupRunner` seams.

## Production changes

**`src/workspace.rs`**

- **WP-B.** The group outcome must distinguish "zero entries" from
  "measured zero bytes". `EmptyOutput` currently means both, and
  `unit_skip_code` (`src/cleanup.rs:3760-3786`) maps it to
  `SkippedSafety`. The split is in the data, not in the gate: a group with
  zero entries is not a barrier, and the unit-level gate must be able to
  read that difference.
- **WP-C.** `build_cleanup_units` (`src/workspace.rs:2738-2810`) skips a
  workspace whose affected groups are all unmeasured. The skip now yields
  a unit carrying the matching reason code, so the workspace is reported
  rather than dropped.

**`src/traverse.rs`**

- **WP-D.** The nested-repository boundary check
  (`src/traverse.rs:254-262`) matches child *names*. The worktree case
  needs it to recognise a checkout directory — a child holding a `.git`
  **file** — as a boundary for the *parent's* source-activity walk, so
  that `git worktree add` no longer makes the parent look active. The
  check is structural; a name-based exclusion is rejected (see "Rejected
  alternatives").

**`src/cleanup.rs`**

- No change is required if WP-B and WP-C land as described: the existing
  `unit_skip_code` already maps a group's skip reason to a reason code, and
  `push_skipped_cleanup_result` (`src/cleanup.rs:2721`) already builds the
  row. The fix is in producing the unit, not in rendering it.

## Work packages

- **WP-A — Prove the premise.** A test that runs `cargo clean` against a
  workspace with an empty sibling output root and shows the sibling's
  contents are untouched. D1's amendment rests on this; if it fails, D1 is
  not a narrow amendment and the plan is wrong.
- **WP-B — Split the empty case.** In `src/workspace.rs`, distinguish a
  group with **zero entries** from a group that measured **zero bytes**.
  The former no longer withholds its siblings (D1); the latter is
  unchanged.
- **WP-C — Report the skipped workspace.** In `build_cleanup_units`, a
  workspace whose affected groups were all skipped becomes a unit with the
  matching reason code, following the `skipped_outside_selection`
  precedent at `src/cleanup.rs:4034-4040` (D3).
- **WP-D — Exclude worktree containers from the parent's source activity.**
  In `src/traverse.rs`, treat a directory that holds worktree checkouts as
  a boundary for the *parent's* source-activity walk, the way a nested
  repository already is (D2). The check must recognise the checkout's
  `.git` **file**, not only a `.git` directory.
- **WP-E — Rewrite the pinning tests first.** `unit_with_unmeasured_sibling_is_not_fully_measured`
  (`src/workspace.rs:7464-7494`) and
  `workspace_without_reportable_output_is_not_a_cleanup_unit`
  (`src/workspace.rs:7497-7517`) are rewritten **before** WP-B and WP-C,
  split into the cases they currently conflate.
- **WP-F — Fixture.** A fixture that reproduces the usecase exactly: a
  `~/projects`-shaped directory with a plain repository, a repository with
  two worktrees, a repository whose worktree has an empty member
  `target/`, and a repository whose worktree container was bumped after
  the last build. Every assertion below is made against it.
- **WP-G — Artifacts and documentation.** Regenerate `man/` and
  `completions/` only if the CLI surface moves (it does not, on this
  plan); re-derive the deep dives' citations; extend C036 with D5.

## Required tests

Each test names the input that makes it fail.

- **T1** — A workspace with a measured `target/` and an **empty** sibling
  `build/` is cleanable, and the sibling's contents are unchanged
  afterwards.
  *Fails if:* the empty sibling still withholds the unit (D1).
- **T2** — `cargo clean` against a workspace with an empty sibling output
  root leaves the sibling's contents untouched.
  *Fails if:* the amendment's premise is false (WP-A).
- **T3** — A workspace whose **only** group is source-recent produces a
  **reported skipped unit** with the reason code matching its skip reason.
  *Fails if:* the workspace vanishes from every surface (D3).
- **T4** — The skipped unit of T3 appears in the JSON `results` and in
  `summary.skipped`.
  *Fails if:* the row exists but the counters do not count it, or the
  counters count it but the row does not exist.
- **T5** — A workspace whose only group is empty produces **no** unit and
  **no** skipped row.
  *Fails if:* the empty case is conflated with the skipped case (D4).
- **T6** — A group that measured **zero bytes** is a zero-byte unit, not a
  skipped one.
  *Fails if:* the two "empty" situations are conflated (D4).
- **T7** — A recent timestamp anywhere in the worktree subtree — the
  container's own mtime, and a checkout's mtime — does not make the parent
  repository source-recent.
  *Fails if:* `git worktree add` still protects the parent's target (D2).
- **T8** — A worktree checkout's own source activity does not make the
  parent repository source-recent either.
  *Fails if:* WP-D recognises the `.git` **file** but the boundary check
  still descends into the checkout.
- **T9** — A repository whose **own** source file was modified recently is
  still source-recent and is still protected.
  *Fails if:* D2's fix over-reaches and protects nothing (the failure mode
  a "just exclude `.worktrees`" patch invites).
- **T10** — Every worktree in the fixture is its own private unit, and
  every repository is its own private unit, in both the bare and the
  `--full` spellings.
  *Fails if:* the usecase's enumeration regresses.
- **T11** — `cargo cleanme scan .` and `cargo cleanme --full --dry-run`
  over the fixture produce the same unit set as the bare spelling.
  *Fails if:* the three spellings drift apart.
- **T12** — A run over the fixture writes **no** stderr line beyond the
  documented channels, and the report accounts for every unit the fixture
  contains.
  *Fails if:* a unit is silently dropped.

## Verification commands

The ladder in `AGENTS.md` `3, in order, plus:

```sh
cargo test --all-features --test cli_contract <each new case>
```

The fixture-portability gate matters here: WP-F's fixture manipulates
mtimes, and `scripts/check-fixture-portability.py` exists precisely
because a fixture that cannot run where it reports success is a green test
that proves nothing.

`scripts/release-check.sh` is the pre-release gate and is **not** part of
routine verification.

## Documentation updates

- `architecture/07-workspace.md` — the atomicity rule as amended by D1
  and D3, and the citations in D5 re-derived from the new source rather
  than shifted arithmetically.
- `architecture/08-traverse.md` — the nested-repository boundary rule and
  the worktree-container exclusion.
- `architecture/09-cleanup.md` — `unit_skip_code`'s reason mapping.
- `architecture/overview.md` `10 — findings for the defects this
  corrective corrects.
- `docs/USAGE.md` — the worktree layout, and what a skipped workspace
  now reports.
- `docs/TROUBLESHOOTING.md` — "my repository did not appear in the
  report".
- `plans/adr/001-workspace-output-ownership-and-cleanup-authorization.md` —
  amended by reference with the C003 clarification's narrowed rule, dated
  and attributed, not edited to imply the original decision was never made.
- `plans/registry.md` — this row.
- `.skills/discovery-and-ownership/SKILL.md` — the ownership rules and the
  worktree boundary. The skills are not machine-gated, so their claims are
  re-derived from the source.
- `CHANGELOG.md` — the `[Unreleased]` entry.

## Compatibility

- **No CLI surface change.** No flag moves, so `man/` and `completions/`
  do not move.
- **The JSON envelope's shape is unchanged** (I4): the rows D3 adds are
  rows of the existing `results` shape, with existing reason codes. The
  *content* changes — a workspace that used to be absent is now present as
  a skipped row — and that is the point of D3.
- **`summary.skipped` changes value, not meaning.** It counts units that
  were skipped, and D3 gives a skipped workspace a unit to be counted as.
  A consumer that asserted `summary.skipped == 0` would see a change; that
  assertion would have been asserting the defect.
- **No exit-code change.** The three exit codes stay `0`, `1`, `2`, and a
  skipped workspace does not change the exit code.
- **No configuration change.** `config.toml` is untouched, including
  `[scan] recency_seconds = 300`, which is the knob that decides how long
  a source tree counts as active.
- **No new spawn site** (I6).

## Rejected alternatives

- **Delete the empty sibling directory before cleanup.** Rejected: it is a
  direct filesystem removal of a path the tool has not proven it owns, and
  deletion is always `cargo clean`.
- **Treat an empty group as cleanable without changing the unit gate.**
  Rejected: the unit gate reads `measured.is_none()`, so the two cases
  must be separated in the data model, not in the gate.
- **Add a new reason code for "skipped because empty".** Rejected: D3
  reuses the existing vocabulary, and the empty case produces no unit at
  all, so it needs no code.
- **Exclude `.worktrees` by name.** Rejected: a name-based rule fails for
  `worktrees/`, `../worktree-a/`, or any other layout, and it would
  exclude a directory that is genuinely the parent's source. WP-D detects
  the *structure* — a child that holds a `.git` file — not a name.
- **Report skipped workspaces as diagnostics only.** Rejected in favour of
  rows: the precedent at `src/cleanup.rs:4034-4040` says a selection that
  silently discards units recreates the silent-no-op defect, and a
  diagnostic is not counted by `summary.skipped`.

## Acceptance criteria

1. The usecase works: from a `~/projects`-shaped directory, the bare
   spelling, `--full` and `scan` all enumerate every repository and every
   worktree, and every cleanable one is cleaned.
2. A repository's own `target/` is cleaned even when the worktree subtree
   was touched after the last build (D2).
3. A repository's own `target/` is cleaned even when a sibling member
   crate has an empty `target/` (D1).
4. Every workspace that was skipped for a reason appears in the report, in
   the JSON, and in `summary.skipped` (D3).
5. The two "empty" situations are distinguished by tests (D4).
6. T1 through T12 exist, are green, and each has been shown to fail against
   the pre-C054 behaviour.
7. The ladder is green and the hosted lanes are green, including the
   mtime-sensitive fixture on all three platforms.
8. C036 carries D5.

## Stop conditions

- If WP-A shows that `cargo clean` against a workspace with an empty
  sibling output root is **not** a no-op for the sibling, stop. D1 is
  then not a narrow amendment, the safety rule stands, and the usecase
  needs a different answer.
- If WP-D cannot distinguish a worktree checkout from a nested repository
  without a name-based rule, stop and re-derive the boundary detection.
  A name-based exclusion is not acceptable: it would exempt a directory
  that is genuinely the parent's source.
- If D3's fix cannot be expressed in the existing JSON envelope and reason
  code vocabulary, stop. That is a contract change and needs its own plan
  and a version bump.
- If the 51 unresolved participants observed on the real machine turn out
  to be caused by this corrective's scope, stop and re-derive the scope.
  They are currently a property of the machine's data, not of the code.

## Closure evidence requirements

- The implementation commit or PR.
- A requirement-to-evidence matrix over I1–I6 and T1–T12.
- The verification commands actually run, with their results.
- Hosted evidence: the CI run on ubuntu, macOS and Windows, because D2 and
  D4 are mtime-sensitive and the fixture is platform-shaped.
- The live rehearsal on the operator's machine: the usecase run, before and
  after, with the byte totals.
- Known limitations and unresolved findings, classified by severity.
- Disposition: closed, conditionally closed, corrective required, or
  blocked.
- A statement that the corrective remains **open** until a published
  release carries it.

## Handoff notes

- **Rewrite the pinning tests first.**
  `unit_with_unmeasured_sibling_is_not_fully_measured`
  (`src/workspace.rs:7464-7494`) and
  `workspace_without_reportable_output_is_not_a_cleanup_unit`
  (`src/workspace.rs:7497-7517`) currently assert the behaviour D1 and D3
  change. Under `AGENTS.md` `5 they are rewritten **before** the fix, so
  the fix cannot leave a green test pinning the new bug.
- **WP-A gates D1.** Prove that `cargo clean` against a workspace with an
  empty sibling output root leaves that sibling untouched before asking
  the owner to approve the amendment.
- **WP-D must not be a name-based exclusion.** A rule that says "ignore
  `.worktrees`" fails for `worktrees/` and for `../worktree-a/`, and it
  would exempt a directory that is genuinely the parent's source. T9 is
  the test that catches the over-reach.
- **The fixture manipulates mtimes.** That is exactly the case
  `scripts/check-fixture-portability.py` exists to police, and D2 and D4
  are platform-sensitive: the hosted lanes are part of the closure
  evidence, not an optional extra.
- **Do not copy the measured numbers forward.** The byte totals, the unit
  counts, and the 51 unresolved participants are a measurement of one
  machine on one day. Re-derive them.
- **D5 goes into C036.** Do not open a second documentation corrective.
