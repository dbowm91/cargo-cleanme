---
name: discovery-and-ownership
description: cargo-cleanme discovery, workspace resolution, physical grouping, and the learned-state Routine/Full split — including the mistakes that resolve zero workspaces
version: 1.0.0
tags:
  - discovery
  - workspace
  - grouping
  - state
---

# Discovery and Ownership

This is the path that decides *which paths cargo-cleanme is even allowed to
consider*. It never deletes anything, but every cleanup guarantee rests on it
being complete, and completeness is where this subsystem has failed twice.

Reference: `architecture/05-discovery.md`, `06-discovery-state.md`,
`07-workspace.md`, `04-policy-and-scope.md`.

## When to Load

- Editing `discovery.rs`, `discovery_state.rs`, `workspace.rs`, or `policy.rs`
- Changing how manifests are found, filtered, or attributed
- Changing the Routine/Full scope decision
- Anything touching learned state, or `scan.root`

## The resolution chain

```
scan root set
  -> discovery (bounded walk, bounded worker pool, attribution for every prune)
  -> workspace::resolve_workspaces (one `cargo metadata` per unique canonical root)
  -> workspace::build_groups (physical grouping)
  -> workspace::analyze_groups (measure + classify activity)
```

Two independent bounded walks cover the filesystem — one for discovery, one for
measurement — so a root can be discoverable yet unmeasurable, and the report
distinguishes those cases. Do not unify them to save a pass; the duplication is
what makes the attribution honest.

`cargo metadata` is the only binary dependency that matters for safety. It is
invoked through a `CargoRunner` trait precisely so tests can substitute a runner
that **fails**, which is how the fail-closed blocking behaviour is testable at
all.

## C015: the mistake to not repeat

A relative scan root resolved **zero** Cargo workspaces. The walk ran correctly;
the root it produced was relative; `cargo metadata` was then invoked against a
relative path, which resolves against the *child's* working directory, not the
parent's. The result was an empty workspace set and a clean-looking report.

The lesson is about `cli::absolutize_root_for_test` existing at all. An absolute
root must be produced **before** the boundary is crossed, and the test helper
exists because the production path was not testable that way. When adding a new
root source, add its absolutization and a test that would fail without it.

## Grouping: physical, not logical

`build_groups` groups by **physical output roots**, not by workspace membership.
Two rules make the byte union correct:

- **Nested and equal roots are deduplicated.** `<ws>/target` and
  `<ws>/target/debug/build` must produce one `PhysicalOutputGroup` containing
  both, and `dua_core::walk_roots` asserts that the **root indices are unique**
  (`dua-core-4.1.0/src/lib.rs:659`:
  `assert_eq!(indices.len(), roots.len(), "root indices must be unique")`) so we
  never hand the engine two roots under one index.
- **Ordering is normalised, not assumed.** Output roots are sorted
  (by path length, then by path) before being handed to the walk, so the result
  vector is in ascending `usize` order rather than completion order. A test
  asserts the *consequence* — that no two outputs overlap, with
  `outputs[i].1 != outputs[i+1].1` — instead of asserting the sort itself,
  which would make the test a tautology on a different sort.

Do not "optimise" by asserting the comparator. See
[`test-evidence`](../test-evidence/SKILL.md).

## Candidate indices must be unique — and the panic is already fixed

A repeat `candidate_index` is measured once and every occurrence reports that
one measurement. `measure_many_targets` keeps a `seen_indices` set
(`src/traverse.rs:598`) and `continue`s on a repeat (`:607-609`): the first
occurrence wins, later duplicates are dropped rather than measured twice.

This was **not always so**. An earlier version fed two roots under one index
straight into `dua_core::walk_roots` and tripped its uniqueness assertion into
a panic. The fix is in, and the regression test is
`duplicate_candidate_indices_do_not_panic_and_are_measured_once`
(`src/traverse.rs:1058`).

Two consequences for you:

- The test **pins the fix**. If you change the deduplication, that test must
  still say "does not panic".
- The assertion in `dua-core` is about **unique indices**, not about
  `target != build_root`. An earlier version of this skill described it as the
  latter, which is a different (and weaker) invariant. Do not rely on it to
  catch a nested-root mistake — the deduplication above does that.

## The package-directory rule has two directions

A **package directory** is a directory that holds a manifest-shaped file. Two
rules use it, and they point in opposite directions:

- **An output root *inside* a package directory** is refused outright. A
  cleanup there would take that package's checked-in sources with it. This
  direction is a real destructive defect and its rule stays.
- **A package directory *inside* a measured output root** disqualifies the
  root — unless the directory is **Cargo's own `cargo package` staging area**.

The second direction is the one that was wrong. `cargo package` stages the
crate it is about to publish under `<target-dir>/package/<name>-<version>/`,
and `cargo clean` removes that staging area with the rest of the target
directory. It holds no checked-in sources, so it does not make the root a
source tree.

The discriminator is **structural, not name-based** (`src/traverse.rs:359-375`):
a staging directory is a directory that holds a manifest-shaped file **and** a
sibling `<manifest-name>.orig` regular file — the manifest Cargo wrote beside
the one it normalized. The parent directory's name is deliberately not
consulted: a name-based rule would exempt a directory that genuinely holds the
operator's sources, and it would fail for a `target-dir` that is not named
`target`.

It **fails closed** (`src/traverse.rs:383-394`). A directory that cannot be
read, a staging directory that has not finished being written (Cargo's
transient `tmp-crate/` shape), and an ordinary package directory all fail
closed: the root is refused and not sized. The costs are not symmetric — a
refused cleanup is recoverable, a deleted source tree is not.

A staging hit does **not** end the search: a package directory *below* a
staging area is still a package directory, and the root is still refused.

The spawn-time re-proof uses the **same** measurement
(`src/cleanup.rs:5049-5070`), so a staging area that appears between the
sizing and the spawn is judged the same way at both points. See
[`cleanup-safety`](../cleanup-safety/SKILL.md).

## Routine vs Full, and what state is allowed to do

`policy::resolve` turns `{cli_root, full}` into a concrete scope. Full walks
every root under the scan root; Routine uses the learned state plus a recency
window (default 300 seconds, `config.toml`).

Learned state is **advisory, never authority**. Rules that are not negotiable:

- Manifests carrying `ignore.unignore` **are** literal **absolute** paths, **not**
  filesystem globs. `unignore` is absolute-checked (`src/config.rs:133-134` →
  `require_absolute(p, "unignore")`) and matched as `PatternKind::Literal`
  (`src/config.rs:172-174`), so it supports neither `*`, `**`, nor `?` — it
  predates glob support by design. Editing it needs a plan, not a doc update.
  By contrast `scan.ignore` **is** a glob (`src/config.rs:156-159`) and must be
  absolute (`src/config.rs:126-131`).
- There is **no `[package] ignore` feature.** An earlier version of this skill
  claimed manifests carrying one are pruned from discovery; nothing in `src/`
  reads it. Do not reintroduce the claim.
- State written by a **newer** binary, or unreadable, is never overwritten.

### The working directory joins the maintenance scope (ADR 009)

Since ADR 009, a bare `cargo cleanme` run's scope is the Routine scope
**plus the operator's position**: the workspace that encloses the working
directory, when there is one, and the working directory itself
(`src/workspace.rs:742`). The rules that make it safe are the ones to carry:

- **The universe may only ever grow.** The operator's roots are *added* to the
  Routine roots, never substituted for them (`src/main.rs:1203-1214`). A wider
  universe can only reclassify `private` bytes as `shared`: adding a
  participant reveals a co-owner, never hides one. The reverse — narrowing,
  which could promote a shared output to private and let the engine delete
  bytes an unseen project still uses — is unreachable by construction.
- **The working directory joins only when the Routine scope does not already
  reach it** (`src/main.rs:1365-1378`). It may not be *inside* a routine root,
  and it may not *contain* one. The second exclusion is a measurement, not a
  taste: without it, a bare run from the home directory became a 65-second
  sweep of 264,183 directories that ended **blocked** on 1,357 unresolvable
  manifests in `~/.local/share/Trash`. `cargo cleanme ROOT` is the spelling for
  that wider sweep.
- **The decision is made against the *admitted* routine roots**, so a root the
  maintainability rule refuses — an agent worktree, say — does not count as
  the Routine scope reaching the operator's directory.
- **The operator's roots carry `RootProvenance::Operator`**
  (`src/policy.rs:100`). They are exempt from the maintainability rule only —
  standing there is an explicit act, and `clean ROOT` already permits the same
  subtree. Every other defect keeps the automatic root's handling: a symlink
  blocks the scope, an absent or non-directory root is omitted.
- **`cargo cleanme ROOT` and `cargo cleanme --full` are unchanged**, and the
  JSON `scope` label stays `"routine"`.
- **The read-only `scan --known` inventory applies the same rule**
  (`src/main.rs:1456-1465`). An inventory that described a smaller universe
  than the cleanup would not be an inventory of it.

### The Full cleanup's proof boundary is the learned root (M018)

`cargo cleanme --full` proves ownership **per learned root**. When the platform
walk could not complete, each learned root is re-walked as its own walk root
and the per-root attribution decides whether that root's subtree was fully read
(`src/discovery.rs:586-592`). The gate's verdict then splits the roots into
proven and unproven (`src/policy.rs:551-620`).

The rule that keeps this honest:

> **The exclusion removes candidates, never participants.** An unproven learned
> root's workspaces are still discovered, resolved, sized and classified; only
> then are they dropped from the *candidate* set. So a shared output between a
> proven root and an unproven one stays `Shared`. An idle one is still cleanable.
> Narrowing the *universe* would reclassify `shared` bytes to `private` — the
> one direction that authorises deletion — so that is not available here.

The exclusion is a filter on top of the declared selection
(`src/cleanup.rs:103-129`, `src/cleanup.rs:198-219`), applied **after**
ownership classification. It removes candidates only: it cannot add one or
reclassify one.

It is also the one filter shape that may move the **proof boundary**, and the
reason is not a loophole: it states a *proof* fact — that root's traversal did
not complete — and ADR 008 §5 makes the Full cleanup's boundary the *proven*
learned root, so an unreadable region inside an unproven root blocks that root
and not the whole scope. The engine therefore walks **per root**, so a
traversal error (which carries no path) can be attributed to the root that
produced it. Every other unreadable root still blocks the scope that contains
it.

The reconciliation mode decides what an incomplete traversal may do to the
learned state (`src/discovery_state.rs:211-235`). An incomplete traversal
proves **no absence**, so:

- the read-only `scan --all` **discards** the generation — an incomplete
  reconciliation must not rewrite the learned state;
- the Full *cleanup* **retains** every prior learned root in memory: nothing
  expires and no root narrows (`src/discovery_state.rs:320-335`). The retained
  generation is consumed in memory and never published.

Learned roots still expire only on a complete reconciliation.

### `scan.root` is honoured *except* by a Full scan

`policy::resolve` (`src/policy.rs:19-30`) has two arms:

- The **Full** arm returns at `:21-29` **before the config is read**. A Full
  scan therefore **ignores `scan.root` entirely** — it is a machine-wide
  reconciliation, and the configured root is not a filter on it.
- Every other arm takes `request.cli_root.or_else(|| config.root.clone())`
  (`:31`), so `scan --known` and `scan ROOT` *do* honour it.

"Always overrides the discovered root set" was the old, wrong version of this
claim. The other half is easy to get wrong too: `scan.root` narrows the
**scan scope**, but the **working-directory anchor still narrows the
selection** for a cleanup (`src/cli.rs:673-681` →
`CleanupSelection::WorkingDirectory`). A configured root therefore does *not*
mean "cleanup targets exactly that root" — running from outside it yields
zero units.

## Uncertainty is reported, and the vector that would carry it is empty

Diagnostics carry a `kind` (`Untraversable`, `Unreadable`, `IoError`,
`Vanished`) and a `severity` (`Warning`, `Error`, `PlatformRoot`). Three
consequences:

- Diagnostics with `path: None` are **dropped before retention**, so a
  diagnostic change that starts emitting `None` can silently stop retaining
  anything.
- A walk-root path (on unix, `/`) retains **everything** under it, which is why
  platform-root errors force Full scans to stay partial.
- `PlatformRoot` + `Error` is what makes a Full scan `incomplete`. That
  predicate is computed **once**, as `full_traversal_complete`
  (`src/main.rs:1732-1736`), and reused: as `complete` for reconciliation
  (`:1800`) and as `full_incomplete` for the exit code (`:2133-2135`). It is not
  two copies of one expression, and you should not make it two.

> **The uncertainty vector is empty in production.** The filter at
> `src/main.rs:1741-1753` selects `PermissionDenied`, `Metadata`, and `Vanished`,
> then collects their paths. Both emission sites use `path: None`
> (`src/discovery.rs:924-938` and `:1125-1131`), so the vector is empty for
> those diagnostics. The overall empty-vector invariant is unverified by a test.
>
> Two traps follow. First, the filter is a `matches!` over **three of the seven**
> `DiagnosticCategory` variants (`src/domain.rs:68-78`) with **no `_` arm**, so
> a newly-added category is *silently* excluded. Second, do not describe the
> path-carrying protection as if it were live — an earlier version of this skill
> did, and `architecture/05-discovery.md` still carried the same error until
> this pass corrected it.

## State is an optimization only

A failure to persist state must never change a scan result or the exit code. It
did once: a failed Full publish returned `Ok(1)`, contradicting the module's own
stated invariant, and the Routine branch ignored the byte-identical warning.
The `state_reconciled` flag was removed. Do not reintroduce a save-result branch
into the exit decision.

## Before you claim the change is safe

- A `scan --full` from a relative root and from an absolute root produce the
  same workspace count. (C015's regression test.)
- Unresolved manifests appear in the report as `manifest_observed_unresolved`,
  and — for cleanup — block the **boundary** they are inside. An unresolved
  manifest *outside* the boundary is reported and never blocks. See
  [`cleanup-safety`](../cleanup-safety/SKILL.md).
- A `scan.root` set in config produces `scope: "explicit"` in JSON. The label is
  derived from the **resolved** `policy.scope`, never from the CLI flags.
- Repeated output roots do not panic and do not double-count bytes.
- A Full scan still ignores `scan.root`, and a non-Full scan still honours it.
- An incomplete traversal does not rewrite the learned state: the read-only
  Full scan discards the generation, and the Full cleanup retains every prior
  root in memory without publishing it.
- An unproven learned root removes **candidates**, not participants: its
  workspaces are still discovered and classified, and appear in the report as
  `skipped_incomplete_coverage`.

Then run the full gate and `scripts/check-doc-citations.py`.

## Related

- [`cleanup-safety`](../cleanup-safety/SKILL.md) — what this subsystem's output
  is allowed to authorise
- [`json-and-exit-contract`](../json-and-exit-contract/SKILL.md)
- [`cli-surface-and-argv`](../cli-surface-and-argv/SKILL.md) — the selectors
  that decide which of these arms runs
