# C051 — Decompose the oversized functions

Status: **closing** (implemented and verified in the working tree; not yet published)
Date: 2026-12-08
Repository baseline: `main` at `9d324b86f4b004cbd1aa2a13bb04116a4783d95a`
(published v0.2.15)
Source roadmap: `plans/subsystems/code-quality-roadmap.md`
Related: C050, C052, and the audit recorded in this plan's
"Current implementation evidence".

## Objective

Split five functions that each mix several concerns, so that a change to
one concern is reviewable on its own.

None of these functions is wrong. Each is long because it does several
things in sequence, and each has grown that way under test. The cost is
review: a reviewer cannot see whether a change touches selection,
attribution, blocking, or dispatch, because all four are in one body and
the diff is the whole body.

## Why previous verification missed it

The ladder proves behavior. A 945-line function that behaves correctly
passes every test, every run, and every release. Nothing in the
repository measures whether a change can be reviewed, and the one
artifact that came closest, the C045 corrective, asked a different
question: what does one new flag cost?

The answer there was three edits in two files plus a hand-maintained
list. Here the answer is one function.

## Current implementation evidence

Measured on the baseline commit by brace-tracking the function bodies.

| Function | Site | Lines | Concerns mixed in it |
|---|---|---:|---|
| `clean_with_roots_policy_selector_guarded` | `src/cleanup.rs:2268-3212` | 945 | selection, attribution, blocking, dispatch |
| `final_cleanup_proof_roots` | `src/cleanup.rs:4523-5032` | 510 | universe refresh, comparison, classification, reporting |
| `analyze_groups_detailed` | `src/workspace.rs:2077-2445` | 369 | classification, sizing, observer events, outcome assembly |
| `run_cleanup` | `src/main.rs:432-648` | 217 | preconditions, config, policy, selector, blocking, empty report, selection, renderer, engine, emission, exit code |
| `build_groups` | `src/workspace.rs:1784-1989` | 206 | node collection, union-find, covering, source overlap, ownership |

These five are 2,247 lines, measured by brace-tracking each function
body. That is under five percent of the crate's 46,593 lines, and they are
the most-tested functions in the crate:
`cleanup.rs` holds 154 inline tests and `workspace.rs` holds 93.

## Invariants

- No observable behavior changes. No message, reason code, JSON field,
  exit code, threshold, ordering, or proof step changes.
- The safety invariant is untouched. The proof at the moment of deletion
  is unchanged, and the order of the proof steps is unchanged.
- The scope of the split is only the body of one function. A helper
  extracted from one function is private to its module unless the
  original was already public.
- The extraction is mechanical. Statements move; they are not rewritten,
  reordered, or merged.
- The public API is unchanged.

## In scope

The five functions above.

## Out of scope

- Moving a function between modules. Every helper stays in the module it
  came from.
- Changing a signature of a public function. A private helper may take
  whatever arguments it needs; a public one may not change.
- Combining two of the five into one, or splitting anything else.
- The reason-code classifier. That is C052.
- The duplication inside these functions. That is C050.

## Work packages

Each package is one function, one commit, one revert.

The rule for every package is the same: **name a phase, move the
statements of that phase into a helper, call the helper.** The helper
returns what the phase produced. Nothing is rewritten in the move.

### WP-A — `run_cleanup` (`src/main.rs:432-648`, 217 lines)

Eleven phases run in sequence: preconditions, configuration, policy,
selector, omitted and unproven reporting, the blocked report, the empty
report, selection, renderer, engine, emission, exit code.

Extract at least:

- `build_policy(config, overrides) -> EffectiveScanPolicy`
- `emit_blocked_or_empty(report, ...) -> exit decision`
- the emission and exit-code decision

Keep the emission order exactly as it is. The order is observable: the
blocked report, the omitted and unproven notes, and the machine document
all reach the operator in a specific sequence, and the tests assert it.

### WP-B — `build_groups` (`src/workspace.rs:1784-1989`, 206 lines)

Five phases: collect nodes, union groups, find covering roots, detect
source overlap, classify ownership.

Extract `collect_nodes`, `union_groups`, `classify_group`. The union
find and the covering-root search are the two that a reviewer will want
to read separately from the ownership classification.

### WP-C — `analyze_groups_detailed` (`src/workspace.rs:2077-2445`, 369 lines)

Classification, sizing, observer events, and outcome assembly.

Extract the per-group classification from the per-group sizing, and the
observer emissions from both. The observer emissions are a side channel
the caller can observe; keep them in the same order relative to the work
they report.

### WP-D — `final_cleanup_proof_roots` (`src/cleanup.rs:4523-5032`, 510 lines)

Universe refresh, comparison against the earlier universe, classification,
and reporting.

Extract the refresh phase and the comparison phase separately. These two
are the reason the function is load-bearing: the refresh is what makes
the proof fresh, and the comparison is what detects that the world moved
underneath it.

### WP-E — `clean_with_roots_policy_selector_guarded` (`src/cleanup.rs:2268-3212`, 945 lines)

The largest function in the crate. It performs selection, attribution,
blocking, and dispatch.

Extract each phase as a sequenced helper, in the same order. This is the
riskiest package in the plan and is sequenced last, after the other four
have landed and proven the extraction pattern.

The dispatch phase, which decides which units are cleaned and which are
not, must remain a single readable sequence after the split, even though
it calls several helpers.

## Compatibility and configuration effects

None.

## Required tests

No new test is required. Every package is behavior-preserving and the
existing suite is the gate.

One addition is warranted for WP-E: the crate's own record notes that the
cleanup progress bar is cleared *before* the fallible cleanup call, and
that this ordering is unreachable from `src/progress.rs` because the bar
only draws on an attended terminal. Decomposing the function that owns
that ordering is exactly when that gap becomes dangerous. Add a test that
pins the ordering, using the seam the package introduces rather than a
pty, or record explicitly that the gap remains and is covered by C051's
own closure record.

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
macOS, 706 in the whole suite.

## Documentation updates

- `architecture/overview.md` §3.1: the per-module table, because the
  split moves lines between functions but not between modules.
- `architecture/overview.md` §10: a new finding recording this plan.
- `architecture/09-cleanup.md` and `architecture/07-workspace.md`: the
  deep dives cite line ranges inside the five functions, and those
  citations move. Re-derive them from the source; do not shift them
  arithmetically.

## Acceptance criteria

1. Each of the five functions is split into named phase helpers.
2. No function body in `src/` exceeds 250 lines, except where the
   remainder is a single linear sequence with no branching.
3. The test counts are unchanged: 627 declared, 621 on macOS, 706 in the
   suite.
4. The full ladder is green.
5. No public item is removed and no public signature changes.

## Stop conditions

Stop and escalate if:

- a phase cannot be named. A body that does not decompose into phases is
  one concern, and one concern does not need splitting.
- extracting a phase requires reordering statements. Reordering is a
  behavior change and belongs in a behavior-changing plan.
- a helper would need to be public. A public helper is a new API surface
  and needs its own decision.
- the `generate-docs` gate reports drift. Fix the source and regenerate;
  never hand-edit `completions/` or `man/`.
- WP-E's dispatch phase cannot be read as a single sequence after the
  split. Stop; that phase is the safety-critical part and it must stay
  legible.

## Closure evidence required

A closure record at `plans/closure/code-quality/c051-status.md` carrying
the implementation commit, the requirement-to-evidence matrix against the
five acceptance criteria, the verification commands actually run with
their results, the before-and-after function-length census, the
re-derived deep-dive citations, the known limitations including the
progress-bar ordering question, and a disposition.
