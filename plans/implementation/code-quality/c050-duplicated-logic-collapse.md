# C050 — Duplicated logic and boilerplate collapse

Status: **closing** (implemented and verified in the working tree; not yet published)
Date: 2026-12-08
Repository baseline: `main` at `9d324b86f4b004cbd1aa2a13bb04116a4783d95a`
(published v0.2.15)
Source roadmap: `plans/subsystems/code-quality-roadmap.md`
Related: C049, C051, C052, and the audit recorded in this plan's
"Current implementation evidence".

## Objective

Remove the duplicated logic that a 2026-12-08 read-only audit of all 18
source modules found, without changing a single observable behavior.

The duplication is not accidental. Most of it is the residue of a design
that grew one feature at a time, and each copy is correct. The cost is
that a fix to one copy silently leaves the other behind, and the audit
found several pairs where the two copies already answer the same
question in two different ways.

Each work package below is mechanical, independently landable, and
independently revertable. None of them changes a decision, a threshold,
a message, or a reason code.

## Why previous verification missed it

The repository's verification ladder proves that behavior did not change.
It cannot prove that behavior is expressed once. Every duplication here
passes the ladder cleanly, because the two copies agree today.

The one gate that did look at shape was the C045 corrective, which
collapsed the cleanup flag surface from two declarations to one. That
work found its target by asking "what does one new flag cost?", which is
the question this plan generalizes: what does one change to a rule cost
across the copies of that rule?

The answer, in the cases below, is two edits, or three, or six. None of
those is visible from a test.

## Current implementation evidence

Audit of 2026-12-08, read-only, no build and no test run. Every site was
re-read before it was kept, and candidates that turned out to have
different safety premises were dropped.

| Duplication | Sites | Copies |
|---|---|---|
| Cargo spawn seam: command builder plus `ProcessOutput` construction | `src/workspace.rs:84`, `src/cleanup.rs:1479` | 2 |
| Canonicalize-with-fallback family | `src/workspace.rs:46`, `:207`, `:369`; `src/cleanup.rs:312`, `:333`, `:3938`, `:3942`, `:3604` | 7 |
| `OutputRootKind` to wire label | `src/workspace.rs:282`, `:328`; `src/cleanup.rs:1871` | 3 |
| Authorization wrapper chain | `src/cleanup.rs:1553`, `:1581`, `:1591` | 3 |
| Block-reason arity adapters | `src/cleanup.rs:1840`, `:1852`, `:1864` | 3 |
| `CleanReport` literal construction | `src/main.rs:505`, `:537`, `:817`, `:838`, `:2114` | 5 |
| `ResolvedCleanup` literal construction | `src/main.rs:1067` (three arms) | 3 |
| Nothing-to-do update JSON document | `src/main.rs:131`, `:167` | 2 |
| Path sanitize plus the 200-character bound | `src/main.rs:1303` and ten call sites | 11 |
| Usage-error message helpers | `src/cli.rs:696`, `:708`, `:731`, `:745`, `:757`, `:771` | 6 |
| Log summary: repeated passes over `report.results` | `src/output.rs:354` | 4 |
| Traversal exclusion predicate | `src/traverse.rs:715`, `:814`, plus three closures at `:640`, `:748`, `:844` | 5 |
| Learned-root collapse loop | `src/discovery_state.rs:382`, `:386`, `:408` and `:512`, `:513`, `:531` | 2 |
| Config glob validation | `src/config.rs:137`, `:148`, `:182`, `:186` | 4 |
| Symlink and directory admission guard | `src/policy.rs:235`, `:246`, `:278` | 3 |
| Block and omit push boilerplate | `src/policy.rs:247`, `:258`, `:279`, `:303`, `:315`, `:320`, `:338`, `:343` | 8 |
| Counter merge by `saturating_add` | `src/domain.rs:444-459`, `src/cleanup.rs:5257` | 2 |
| `ProofFailure` construction | `src/cleanup.rs:3951`, `:3969` | 2 |
| Package spec resolution, second scan | `src/cleanup.rs:5331` | 2 |
| Sanitize-then-join text assembly | `src/workspace.rs:232`, `src/cleanup.rs:1526`, `:1034` | 3 |

## Invariants

- No observable behavior changes. Not one message string, reason code,
  JSON field, exit code, threshold, or ordering changes.
- The safety invariant is untouched. Deletion stays `cargo clean`,
  mediated by the `CargoRunner` and `CleanupRunner` traits, and the
  ownership proof at the moment of deletion is unchanged.
- The discovery universe may only grow. No work package narrows it.
- The two canonicalize fallback semantics stay distinct. A path that
  cannot be canonicalized yields a raw path in one case and a
  working-directory-joined path in the other, and the difference is
  load-bearing.
- The symlink probe stays a double probe. `metadata.file_type()` and
  `path_is_symlink` disagree about `link/` and `link/.` spellings, and
  the disagreement is the point.
- The public API surface is unchanged. No `pub` item is removed, and no
  `pub` signature changes.

## In scope

The twenty duplication families above, plus the four idiom items in
WP-P.

## Out of scope

- The prose-sniffing reason-code classifier at `src/cleanup.rs:3524`.
  That is C052, because it is the one item here that can change a reason
  code.
- Decomposing the oversized functions. That is C051.
- Comment content. That is C049.
- Any change to a public signature, including the two dead parameters
  recorded in "Deferred".
- Any change to the `CargoRunner` or `CleanupRunner` traits themselves.
  They are the spawn seam and they stay exactly as they are.

## Work packages

Each package is one commit, one review, and one revert.

### WP-A — One spawn seam

`src/workspace.rs:84` and `src/cleanup.rs:1479` define byte-identical
`cargo_command_without_global_output_env` functions, and both runners
build `ProcessOutput` from a `std::process::Output` with the same four
fields.

`src/cleanup.rs:1465` already re-exports `ProcessOutput` and
`SystemCargoRunner` from `workspace`, so `cleanup` already depends on
`workspace`. Move the command builder into `workspace` as
`pub(crate)`, add a `pub(crate) fn process_output_from(output:
std::process::Output) -> ProcessOutput`, and have both runners call them.

Two copies of the safety-critical spawn seam must be kept in sync by
hand today. This is the smallest, highest-value item in the plan.

### WP-B — Path identity helpers

Seven sites spell `fs::canonicalize(p).unwrap_or_else(|_| ...)` with two
distinct fallbacks: a raw path, and a working-directory-joined path. Add
one helper per fallback semantic and route every site through it. Do not
unify the two semantics.

### WP-C — `OutputRootKind` wire label

Three sites match `OutputRootKind` to a string inside a `format!`. Add
`OutputRootKind::as_str()`.

### WP-D — Wrapper chains

`is_authorized` (1553) delegates to `covering_is_authorized` (1581),
which delegates to `covering_is_authorized_roots` (1591), which reaches
`AuthorizationContext::admits`. `unit_block_reason` (1840) wraps one
path in a slice; `unit_block_reason_roots` (1852) wraps that slice in a
context; only `unit_block_reason_roots_with` (1864) does work.

Collapse each chain by one level. Keep the signatures that other modules
call.

### WP-E — Report construction

Three literals are constructed in more than one place:

- `CleanReport` at `src/main.rs:505`, `:537`, `:817`, `:838`, and
  the test helper at `:2114`. Add a constructor that takes the varying
  fields.
- `ResolvedCleanup` at three arms of `src/main.rs:1067`. Add
  `fn resolved_explicit(roots, generation) -> ResolvedCleanup`.
- The nothing-to-do update JSON at `src/main.rs:131` and `:167`. The two
  documents are byte-identical today; a field added to one and not the
  other forks the machine contract silently. Add
  `fn update_nothing_to_do_json(current, published, dry_run) ->
  serde_json::Value`.

### WP-F — Path sanitizing

`src/main.rs:1303` defines `sanitize_path_text(&p.display().to_string())`
as a thin wrapper over `escape_path_text(path).chars().take(200)`, and
ten call sites repeat the conversion. Add
`fn sanitize_path(p: &Path) -> String` with a named
`const SANITIZED_PATH_CHARS: usize = 200`, and use it everywhere.

### WP-G — Usage-error messages

Six helpers in `src/cli.rs` (696, 708, 731, 745, 757, 771) each build one
`format!` of the same shape, and the merge layer at 783, 810, and 820
calls them. Replace the shape with one
`fn level_conflict(a: &str, b: &str, why: &str) -> String`, keeping the
exact strings as table data.

The strings are the compatibility surface: about fifteen tests in
`src/cli.rs` pin them byte for byte. A refactor that changes a message
is a failure, not an improvement.

### WP-H — Log summary in one pass

`log::cleanup` at `src/output.rs:354` walks `report.results` four
times and counts two more filtered sets. Accumulate the counts in one
`for` loop.

### WP-I — Traversal predicate

`is_excluded` (`src/traverse.rs:715`) and `is_excluded_multi`
(`:814`) are the same rule, differing in one line: the first compares
against one output directory, the second against any of them. Three
activity closures at `:640`, `:748`, and `:844` restate the same
three tests the entry loop performs.

Make `is_excluded_multi` the authority and have `is_excluded` delegate.
Then have the closures call the shared predicate, preserving the
`root != path` exception exactly.

The prune decision and the skip decision must agree. Today they agree by
visual inspection across about 150 lines.

### WP-J — Learned-root collapse

`reconcile_full` and `reconcile_scoped` each contain the same sort,
ancestor walk, and timestamp-max fold. Extract
`fn collapse_learned_roots(Vec<LearnedRoot>) -> Vec<LearnedRoot>`.

The collapse invariant, that a parent sorts before its child, that exact
duplicates fold, and that the freshest timestamp wins, currently lives in
two places. A change to one would silently make `scan` and `scan ROOT`
disagree.

### WP-K — Config glob validation

`src/config.rs` validates the cleanup include and exclude globs and the
scan ignore globs twice each: once before the canonical rewrite and once
after, because what was validated on the way in is not what is compiled
on the way out. Correct to validate twice; wasteful to spell it twice.
Add `fn validate_globs(patterns, what) -> Result<(), AppError>` and keep
the error strings identical.

### WP-L — Policy admission guard and push helpers

`src/policy.rs:235`, `:246`, and `:278` each spell the symlink and
directory admission guard. The double probe is load-bearing; copying it
per arm invites dropping one half in a future arm. Add one helper and
use it at all three.

The eight `out.blocked.push` and `out.omitted.push` sites at 247, 258,
279, 303, 315, 320, 338, and 343 repeat `path.clone()` plus a
`format!`. The provenance taxonomy is the value; the boilerplate buries
it. Add two local helpers.

### WP-M — Counter merging

`src/domain.rs:444-459` is six identical `saturating_add` statements,
and `src/cleanup.rs:5257` is seven more over a different struct. A
seventh counter added to one struct and forgotten in the merge is a
silent wrong total. Add one `merge_saturating` style helper per struct.

### WP-N — Proof-failure constructors

`src/cleanup.rs:3951` and `:3969` build four near-identical
`ProofFailure::new` values that differ only in the kind noun and the
old-versus-new rendering. Add two small constructors.

### WP-O — Package spec resolution

`resolve_package_spec` at `src/cleanup.rs:5331` builds
`format!("{}@{}", name, version)` for every package, matches one, and
then rescans `packages` to re-detect ambiguity. One pass answers both.

### WP-P — Idiom

- `src/workspace.rs:394`: `reason.find("workspace:")` plus manual
  slicing becomes `split_once("workspace:")`.
- `src/progress.rs:163`: `should_show_progress` is a chain of early
  returns with a `#[allow(clippy::needless_bool)]`; the same predicate
  is one boolean expression.
- `src/main.rs:681`: `request.selection.resolved()?.excluding(...)` is
  computed in both the interactive and the non-interactive arm; hoist it.
- `src/discovery.rs:47`, `src/traverse.rs:730`, `:782`, `:829`,
  `:878`, `src/config.rs:169`, `:226`: `to_string_lossy()` is
  decided independently at seven sites. Extract one helper per use so the
  lossy contract is stated once. Any byte-exact change to non-UTF-8
  matching is out of scope: it is behavior-changing, and this plan is not.

## Deferred, with an owner decision needed

Two dead parameters are **not** in this plan, because the repository has
already decided not to remove dead public API.

- `analyze_groups_detailed` (`src/workspace.rs:2077`) and
  `analyze_groups` (`:2451`) accept a `recency: Duration` and discard
  it at `src/workspace.rs:2423` with `let _ = recency;`. Both are
  `pub`.
- `source_activity` (`src/traverse.rs:643`) and
  `workspace_member_activity` (`:751`) accept a `_start: SystemTime`
  that the verdict never consults. Both are `pub`, and
  `source_activity` is already in the dead-public-API list at
  `architecture/overview.md` §10.1.

`architecture/overview.md` §10.1 records the policy: the crate is
published, so dropping `pub` is semver-visible, and dead public API is
kept deliberately. Removing these parameters is a semver decision, not a
quality fix. This plan records them and does not resolve them.

## Compatibility and configuration effects

None. No flag, config key, output field, reason code, message string, or
exit code changes.

## Required tests

No new test is required. Every work package is behavior-preserving and
the existing suite is the gate.

One addition is warranted and is required by WP-O: `resolve_package_spec`
currently re-detects ambiguity on a second pass. Add a test that pins the
ambiguity behavior through the single-pass implementation, so the
refactor cannot quietly change which package wins when two versions share
a name.

## Verification commands

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py
python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py
python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py
cargo run --quiet --features dev-tools --bin generate-docs -- --check
```

The test count must not move: 627 declared inline tests, 621 compiling on
macOS, 706 in the whole suite. A work package that changes those numbers
has changed behavior.

## Documentation updates

- `architecture/overview.md` §3.1: the per-module table, because
  extraction moves lines between modules.
- `architecture/overview.md` §10: a new finding recording this plan, in
  the table's own style.
- No change to `README.md`, `docs/`, or `.skills/`.

## Acceptance criteria

1. Every one of the twenty duplication families in the evidence table
   resolves to a single site.
2. The four idiom items in WP-P are applied.
3. The test counts are unchanged: 627 declared, 621 on macOS, 706 in the
   suite.
4. The full ladder is green.
5. No public item is removed and no public signature changes.

## Stop conditions

Stop and escalate if:

- a work package turns out to change a message, a reason code, an
  ordering, or a threshold. That is not a refactor and belongs in a
  behavior-changing plan.
- a canonicalize fallback turns out to be genuinely interchangeable. The
  two semantics are kept distinct on purpose; if the distinction cannot
  be preserved, stop.
- a traversal predicate consolidation would change which entries are
  pruned. Stop and report.
- any public item would have to be removed. Stop; the dead-public-API
  policy owns that decision.
- the extraction would move a function across the `workspace` to
  `cleanup` dependency direction. `cleanup` already depends on
  `workspace`; the reverse is not allowed.

## Closure evidence required

A closure record at `plans/closure/code-quality/c050-status.md` carrying
the implementation commit, the requirement-to-evidence matrix against the
five acceptance criteria, the verification commands actually run with
their results, the before-and-after duplication census, the known
limitations, and a disposition.
