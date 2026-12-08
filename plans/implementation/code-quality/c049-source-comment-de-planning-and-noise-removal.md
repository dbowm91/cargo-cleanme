# C049 — Source comment de-planning and noise removal

Status: **closing** (implemented 2026-12-08; closure record at
`plans/closure/code-quality/c049-status.md`; not yet published)
Date: 2026-12-08
Repository baseline: `main` at `9d324b86f4b004cbd1aa2a13bb04116a4783d95a`
(published v0.2.15)
Source roadmap: `plans/subsystems/code-quality-roadmap.md`
Corrects: nothing. This is the first milestone of the code-quality
workstream.
Related: C036, `AGENTS.md` §6, `architecture/overview.md` §10 finding 107,
and `plans/closure/README.md`.

## Objective

Decouple the source from the planning record.

The comments in `src/` currently name the plan, corrective, or ADR that
introduced the code they sit on. A reader of the source learns that "M018"
or "C047" is the reason, and learns nothing about the reason itself. Worse,
the identifier rots: it points at a decision record that is itself
superseded, amended, or closed, so the comment becomes a pointer to a
pointer.

After this milestone, every comment in `src/` states a mechanism, an
invariant, or a failure mode, and none of them names a ticket. The safety
invariants the comments carry survive word for word, minus the ticket label.

## Why previous verification missed it

Three passes over the source comments exist in the decision record, and each
one preserved the ticket labels it was meant to remove.

C036's 2026-10-19 documentation-and-skills re-derivation pass re-derived
the eight skills, `AGENTS.md`, `README.md`, and the six `docs/` files
against the current source. It did not touch `src/` comments, because the
brief was the user-facing surface.

The 2026-10-25 citation re-derivation pass rewrote the architecture corpus
against the current tree and found 10,218 lines of drift in the citations.
It re-derived the *line numbers*. It never questioned the *content* of a
comment, so a comment that said "ADR 007 §3" was corrected to point at
ADR 007 §3 in a new place, and stayed.

The 2026-11-22 comment polish (commit `9d324b8`) condensed comment prose
in five files. It rewrote wording and kept every identifier, because the
brief was prose polish and the identifiers looked like factual content.

The pattern is the repository's own: a defect that is measured by counting
one thing is only removed when a gate counts that thing. Nothing counted
the identifiers in comments, so nothing removed them.

## Current implementation evidence

Measured on the baseline commit, 2026-12-08.

| Measure | Value |
|---|---|
| Comment lines in `src/` | 8,450 of 46,593 lines (18.1 percent), counting every line that starts with `//` and every line inside a `/* */` block |
| Comment lines carrying a numbered plan, corrective, or ADR identifier | 272, on 104 distinct comment lines |
| Comment lines carrying planning vocabulary or a bare ADR reference | 394 lines, across 14 of 18 files |
| Source lines (not comments) carrying a planning identifier | 4, all test environment variable names |
| `TODO` / `FIXME` / `XXX` / `HACK` markers | 0 |

Per file, for the broad pattern:

| File | Hits | File | Hits |
|---|---:|---|---:|
| `src/cleanup.rs` | 166 | `src/progress.rs` | 9 |
| `src/cli.rs` | 65 | `src/config.rs` | 7 |
| `src/main.rs` | 36 | `src/interactive.rs` | 6 |
| `src/policy.rs` | 26 | `src/domain.rs` | 6 |
| `src/workspace.rs` | 25 | `src/report.rs` | 1 |
| `src/discovery.rs` | 21 | `src/output.rs` | 1 |
| `src/update.rs` | 14 | | |
| `src/discovery_state.rs` | 11 | | |

Reproduce:

```sh
grep -rnE '^\s*(//|/\*)' src/ --include=*.rs \
  | grep -E 'C0[0-9]{2}|M0[0-9]{2}|ADR|corrective|milestone|closure record|governed by|the plan says|recorded in' \
  | wc -l
```

The four non-comment references are test environment variable names that
embed a plan identifier: `M017_ENV_PROBE_ARMED` at
`src/cleanup.rs:8304` and `src/cleanup.rs:8356`, and
`M022_CLAIM_PROBE` at `src/cleanup.rs:14009` and
`src/cleanup.rs:14040`.

## Invariants

- No comment change alters behavior. This milestone touches comments, one
  doc comment on a public type, one stale flag spelling in a module doc,
  and two test environment variable names.
- The safety invariant is untouched: deletion stays `cargo clean`, mediated
  by the `CargoRunner` and `CleanupRunner` traits, and the proof at the
  moment of deletion is unchanged.
- No comment that states a safety invariant, a proof boundary, a
  fail-closed rule, or a non-obvious constraint is deleted. Only its ticket
  label is removed.
- The public CLI surface, the JSON envelope, the reason codes, and the exit
  codes are untouched.
- Every test name, test body, and assertion is untouched except for the two
  environment variable names.

## In scope

- The 394 comment lines carrying planning artifacts.
- The comments the audit listed as redundant or as history narration.
- The missing doc comment on `AppError`.
- The stale `--dryrun` spelling in the `src/cleanup.rs` module doc.
- The two test environment variable names.
- One new guard script.

## Out of scope

- Rewording a comment beyond label removal. A comment that is awkward but
  accurate stays awkward and accurate.
- Merging comments that state different invariants.
- Any change to code, to a function signature, or to a control flow.
- The source duplication and idiom work. That is C050.
- The user-facing guides and the skills. That is the C036 extension.

## Work packages

### WP-A — Remove planning identifiers from production comments

Every comment line in `src/` that carries a numbered plan, corrective, or
ADR identifier loses that identifier and keeps its content.

The transformations, in the order they apply:

1. A prefix that is only an identifier, for example `// M018: the walk is
   per root`, becomes `// The walk is per root.`
2. A parenthetical identifier, for example `/// rejected (ADR 006):
   narrowing discovery hides out-of-scope claimants`, becomes
   `/// rejected: narrowing discovery hides out-of-scope claimants`.
3. A section-scoped identifier, for example `ADR 007 §3`, loses the whole
   prefix, including the section number.
4. A comment whose entire content is the identifier is deleted.

The sentence after the identifier is preserved verbatim. Do not reword it,
do not reorder it, do not merge two comments, and do not move a comment to
a different line.

Comments that state a safety invariant keep every other word. The
following are the load-bearing blocks and must survive with only their
labels removed:

- `src/cleanup.rs:60-85` the selection-after-classification invariant.
- `src/cleanup.rs:109-129` the `ExcludeRoots` proof fact.
- `src/cleanup.rs:3574-3597` the proof boundary versus candidate
  selection.
- `src/cleanup.rs:3900-3916` and `src/cleanup.rs:4458-4483` the
  final-proof binding.
- `src/cleanup.rs:5097-5110` the `CARGO_TARGET_DIR` pinning.
- `src/traverse.rs:28-50` `path_is_symlink`.
- `src/workspace.rs:652-707` the enclosing-workspace resolution.
- `src/workspace.rs:1580-1600` the covering-root-inside-package check.
- `src/workspace.rs:408-425` the structured-versus-sentence Cargo refusal
  detection.
- `src/main.rs:662-680` and `src/main.rs:1235-1259` the post-classification
  filter and the bounded-sweep rationale.
- `src/policy.rs:526-547` `full_cleanup_roots` and the
  `coverage=None`-means-completed rule.
- `src/config.rs:302-330` the glob canonicalization limits.
- `src/config.rs:621-637` the Windows `\\U` escape fixture trap.
- `src/config.rs:1472-1490` the `create_new` fallback.
- `src/progress.rs:201-219` the one-line renderer.
- `src/progress.rs:542-560` the child-process environment harness.
- `src/update.rs:587-650` the cargo-root search bound and the four-state
  `CargoRecord`.
- `src/interactive.rs:1-31` the selection-surface-never-deletes rule.
- `src/discovery.rs:55-75` the ancestry-based ignore inheritance.
- `src/domain.rs:222-258` the per-root coverage granularity.

### WP-B — Delete the history narration

These comments narrate a past attempt or a past decision rather than the
code. Each is replaced by at most one sentence, or deleted.

| Site | Action |
|---|---|
| `src/cleanup.rs:5508-5510` | Delete the "keep for reference?" question and the `M005B` sentence. Keep the prohibition on direct deletion. |
| `src/config.rs:906-910` | Collapse the five-line test-philosophy narration to one premise line. The `assert!` messages already state the premise. |
| `src/update.rs:2185-2194` | Replace the eight-line history banner with one line: an unreadable or unparseable record must never classify as self-managed. |
| `src/update.rs:2620-2630` | Keep the first sentence. Delete the past-draft narration. |
| `src/workspace.rs:6865-6875` | Keep the premise about a forward-relative spelling. Delete the "not a valid test of" narration. |

### WP-C — De-plan the test code

- Test doc comments titled with a plan identifier, for example
  `M019 test 4: ...` or `C045 test N: ...`, are retitled with a
  description of what the test asserts. The test bodies are untouched.
  `src/cli.rs:986` through `src/cli.rs:1835` holds about 26 such titles.
- The two test environment variable names lose the plan identifier:
  `M017_ENV_PROBE_ARMED` becomes `CLEANME_ENV_PROBE_ARMED` and
  `M022_CLAIM_PROBE` becomes `CLEANME_CLAIM_PROBE`. Both are test-only
  names read by the test itself; no production code reads them. Update all
  four sites together.

### WP-D — Two small corrections

- `src/cleanup.rs:1-13`: the module doc names `--dryrun` as the
  canonical spelling. The canonical spelling is `--dry-run`; `--dryrun`
  is the hidden alias. Correct the doc.
- `src/error.rs:3`: `AppError` has no doc comment. Add one line: every
  variant exits 2, and the log-format `reason=` code is a separate axis.

### WP-E — The guard

Add `scripts/check-source-comments.py`.

- It scans the `src/` tree for comment lines carrying a numbered plan,
  corrective, or ADR identifier, and exits non-zero when it finds one.
- It ships with `--self-test`, which feeds it a known-bad sample and
  requires a failure, and a known-good sample and requires a pass.
- It is registered in `architecture/14-testing-and-verification.md` §5,
  which is machine-gated against the contents of `scripts/`.
- The published script count is re-derived and corrected in the same pass.
  The count appears in `AGENTS.md` §9, in `architecture/overview.md` §3 and
  §9, and in the `release-and-distribution` skill; all of them move from
  17 to 18 and are corrected together, not copied.

The guard must not flag the word "plan" on its own. `src/update.rs`
legitimately uses `UpdatePlan` and an "install plan". The pattern is the
numbered identifiers only.

### WP-F — Re-derive the published counts

Deleting a label-only comment removes a line. The published `src/` line
count, the production line count, and the per-module table in
`architecture/overview.md` §3 and §3.1 therefore move again. Re-derive
every figure with the method §3.1 names, and correct `AGENTS.md` and the
architecture corpus in the same pass.

The re-derived figures at the baseline are:

| Measure | Published | Measured |
|---|---:|---:|
| Total lines in `src/` | 46,269 (table) and 46,596 (shape paragraph and `AGENTS.md`) | 46,593 |
| Declared inline tests | 625 | 627 |
| Tests compiling on macOS | 619 | 621 |
| Inline tests in `src/discovery_state.rs` | 18 | 20 |

## Compatibility and configuration effects

None. No flag, config key, output field, reason code, or exit code changes.

## Required tests

No new test is required: this milestone changes no behavior.

The existing suite is the regression gate, and it must remain green and
unchanged in count except for the two renamed environment variables, which
are not tests.

## Verification commands

Run in order and stop at the first failure.

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
python3 scripts/check-source-comments.py --self-test
python3 scripts/check-source-comments.py
python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py
python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py
python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py
cargo run --quiet --features dev-tools --bin generate-docs -- --check
```

The `generate-docs` gate matters here even though the CLI surface does not
change: a comment edit can shift a line that a generated artifact quotes.

The MSRV lane (`cargo +1.89 check --locked --all-targets`) and the hosted
Linux, macOS, and Windows lanes are **not** covered by the local ladder and
are closure evidence, not local verification. A comment-only change should
not need them, but the closure record must say so explicitly rather than
imply they ran.

## Documentation updates

- `architecture/overview.md` §3 and §3.1: the re-derived counts from
  WP-F.
- `AGENTS.md` §9: the script count.
- `architecture/14-testing-and-verification.md` §5: the new script row.
- No change to `README.md`, `docs/`, or `.skills/`.

## Acceptance criteria

1. `scripts/check-source-comments.py` exits zero on the tree and non-zero
   on a tree with one inserted identifier, and its `--self-test` passes.
2. The broad grep in "Current implementation evidence" returns zero.
3. The numbered-identifier grep returns zero.
4. No source line anywhere in `src/` contains a plan, corrective, or ADR
   identifier, including the four test environment-variable sites: WP-C has
   renamed `M017_ENV_PROBE_ARMED` to `CLEANME_ENV_PROBE_ARMED` and
   `M022_CLAIM_PROBE` to `CLEANME_CLAIM_PROBE`.
5. Every load-bearing comment listed in WP-A is still present, with its
   label removed and its mechanism sentence intact.
6. The test count is unchanged: 627 declared, 621 compiling on macOS.
7. The full ladder above is green.

## Stop conditions

Stop and escalate rather than continuing if:

- removing a label would leave a comment with no content and the comment
  turns out to be load-bearing. Add the invariant as a plain sentence
  instead, and record the case.
- a comment's meaning would change under label removal. Keep the label and
  record why.
- any change outside comments, doc comments, and the two environment
  variable names appears in the diff.
- the `generate-docs` gate reports drift that a comment edit caused. Fix the
  source and regenerate; do not hand-edit `completions/` or `man/`.

## Closure evidence required

A closure record at
`plans/closure/code-quality/c049-status.md` carrying:

- the implementation commit;
- the requirement-to-evidence matrix against the seven acceptance criteria;
- the verification commands **actually run**, with their results;
- the before-and-after grep counts;
- the list of comments deleted outright, so the removal is reviewable
  rather than inferred;
- known limitations, including the fact that the MSRV and hosted lanes did
  not run locally;
- a disposition: `closed`, `conditionally closed`, `corrective required`,
  or `blocked`.
