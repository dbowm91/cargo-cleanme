# C051 — Decompose the oversized functions: closure record

Status: **closing — implemented and verified in the working tree; not yet
published.** The milestone stays **open** until a published release carries
it (`AGENTS.md` §6). This record does not authorize a release.

Plan: `plans/implementation/code-quality/c051-decompose-oversized-functions.md`
Corrects: nothing. This is the second milestone of the code-quality workstream.
Repository baseline: `main` at `9d324b86f4b004cbd1aa2a13bb04116a4783d95a`
(published v0.2.15)
Date: 2026-12-08
Implementation commit: `3c19dcd`

## The hazard this closes

None of the five functions was wrong. Each was long because it did several
things in sequence, and each had grown that way under test. The cost was
review: a reviewer could not see whether a change touched selection,
attribution, blocking, or dispatch, because all four were in one body and the
diff was the whole body.

The plan measured the five bodies at 2,247 lines, under five percent of the
crate's 46,593 lines, and they were the most-tested functions in the crate:
`cleanup.rs` held 154 inline tests and `workspace.rs` held 93.

The milestone did not make the crate safer. It made the crate's risk
*visible*: after the split, a change to dispatch is a diff against
`cleanup_dispatch_phase` and nothing else.

## Requirement-to-evidence matrix

| Acceptance criterion | Evidence |
|---|---|
| 1. Each of the five functions is split into named phase helpers. | All five were split. The helper sets are listed in "The split" below, and each helper name is the name of a phase, not of a step. No statement was rewritten, reordered, or merged in the move; the extraction was checked statement-by-statement against the pre-change baseline before each commit. |
| 2. No function body in `src/` exceeds 250 lines, except where the remainder is a single linear sequence with no branching. | The five functions are now 212, 182, 80, 33 and 26 lines. The largest helper they own is `size_and_assemble_group_outcomes` at 199 lines. Every function this milestone added is under 250 lines. |
| 3. The test counts are unchanged: 627 declared, 621 on macOS, 706 in the suite. | The suite at `3c19dcd` was **609 lib + 12 bin + 2 generate-docs + 79 cli_contract + 4 end_to_end = 706 passed, 0 failed**, which is the plan's 706. The 621 that compile on macOS is the 609 lib plus the 12 bin. The declared inline count is 627. No test was added, removed, or renamed by this milestone. |
| 4. The full ladder is green. | See the verification table. Every step was run against the tree carrying `3c19dcd` and every step exited zero. |
| 5. No public item is removed and no public signature changes. | The `src/` diff is a body-for-body move. `clean_with_roots_policy_selector_guarded`, `final_cleanup_proof_roots`, `build_groups` and `analyze_groups_detailed` keep their signatures; `run_cleanup` is private. The public API surface is unchanged, and the crate's published API is unchanged. |

## The split

Measured by brace-tracking each function body at `3c19dcd`.

| Function | Before | After | Helpers extracted |
|---|---:|---:|---|
| `clean_with_roots_policy_selector_guarded` | 945 lines, `src/cleanup.rs:2268-3212` | 212 lines, `src/cleanup.rs:2524-2735` | `assess_cleanup_boundary`, `filter_blocked_root_units`, `report_unselected_cleanup_units`, `cleanup_selection_phase`, `cleanup_blocking_phase`, `revalidate_manifest_universe_after_proof`, `cleanup_proof_phase`, `cleanup_dispatch_phase`, `push_skipped_cleanup_result_with_size` |
| `final_cleanup_proof_roots` | 510 lines, `src/cleanup.rs:4523-5032` | 182 lines, `src/cleanup.rs:5194-5375` | `refresh_candidate_proof_universe`, `compare_fresh_proof_universe`, `revalidate_output_measurement`, `verify_fresh_co_owner_safety` |
| `analyze_groups_detailed` | 369 lines, `src/workspace.rs:2077-2445` | 33 lines, `src/workspace.rs:2500-2532` | `classify_group_candidates` (187 lines), `size_and_assemble_group_outcomes` (199 lines) |
| `run_cleanup` | 217 lines, `src/main.rs:432-648` | 80 lines, `src/main.rs:432-511` | `build_policy` (27), `emit_omitted_and_unproven_notes` (23), `emit_blocked_or_empty` (76), `emit_cleanup_result` (43) |
| `build_groups` | 206 lines, `src/workspace.rs:1784-1989` | 26 lines, `src/workspace.rs:1991-2016` | `collect_nodes` (68), `union_groups` (53), `classify_group` (79) |

The five functions went from 2,247 lines to 533. The 1,714 lines that left
them are in the helpers, and every helper is under the 250-line ceiling.

**The dispatch phase stayed a single readable sequence.** WP-E's stop
condition was that the dispatch phase, which decides which units are cleaned
and which are not, must remain legible as one sequence after the split.
`cleanup_dispatch_phase` is that sequence, and `clean_with_roots_policy_guarded`
now reads as the phase list that calls it. The condition was met; the
milestone did not escalate.

## The extraction was checked, not asserted

The plan's invariant is that the extraction is mechanical: statements move,
they are not rewritten, reordered, or merged. That is a claim about a diff,
and a claim about a diff can be checked mechanically.

Each of the five splits was extracted and then checked statement-by-statement
against the pre-change baseline: the statements of the original body were
compared, in order, against the statements of the new body plus its helpers.
A statement that was dropped, reordered, or rewritten would show up as a
difference in that comparison rather than as a reviewer having to notice it.
All five passed.

That check is what makes "no observable behavior changes" a measured claim
rather than an intention.

## The deep-dive citations were re-derived

The split moved lines in three modules, so the deep dives that cite line
ranges inside the five functions were stale by construction. They were
re-derived by reading the source, not by shifting the numbers:

- `architecture/09-cleanup.md` and `architecture/07-workspace.md` cite the
  functions and their phases; the ranges were re-derived against the tree at
  `3c19dcd`.
- The re-derivation was checked by the citation gate this milestone added
  (`scripts/check-doc-citations.py`), which was introduced in the same commit
  because a gate that lands after the citations it guards is a gate that
  never ran on them.

**The corpus was already drifted when the split landed.** The gate's first
run against the corpus found hundreds of citations whose content no longer
matched what the documents recorded, including citations in documents this
milestone did not touch. Those are C036's defect D50, they are tracked there,
and they are not this milestone's to close. This milestone's own
re-derivation is complete for the documents it changed.

## Verification commands

Run on this host (macOS 26.6.2 arm64). `cargo` on `PATH` is rustc 1.100.0.

| Step | Command | Result |
|---|---|---|
| 1 | `cargo fmt --all -- --check` | clean |
| 2 | `cargo clippy --all-targets --all-features -- -D warnings` | clean |
| 3 | `cargo test --all-targets --all-features` | **609 lib + 12 bin + 2 generate-docs + 79 cli_contract + 4 end_to_end + 0 example = 706 passed, 0 failed** |
| 4 | `python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py` | self test passed; fixture files clean |
| 5 | `python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py` | self test passed; 17 documents clean against the manifest introduced with this milestone |
| 6 | `python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py` | self test passed; profile-qualified and package-qualified Cargo releases agree |
| 7 | `python3 scripts/check-source-comments.py --self-test && python3 scripts/check-source-comments.py` | self test passed; no comment in `src/` names a plan, corrective, ADR, or section identifier |
| 8 | `python3 scripts/check-proof-reason-codes.py --self-test && python3 scripts/check-proof-reason-codes.py` | self test passed; every `ProofFailure` carries an explicit reason code |
| 9 | `python3 scripts/check-published-counts.py --self-test && python3 scripts/check-published-counts.py` | self test passed; every published count matches the tree it describes |
| 10 | `cargo run --quiet --features dev-tools --bin generate-docs -- --check` | 13 artifacts match the clap model |

### MSRV

The MSRV lane ran on this host against the implementation commit `3c19dcd`,
in a detached worktree at `/Users/davidbowman/projects/cc351-msrv` (outside
the system temp root, because the fixture-portability defect recorded below
makes a worktree under `/tmp` red on every toolchain):

```sh
CARGO_TARGET_DIR=/tmp/cc-msrv-351b-target cargo +1.89 check --locked --all-targets
CARGO_TARGET_DIR=/tmp/cc-msrv-351b-target cargo +1.89 test --locked --all-targets
```

| Command | Result |
|---|---|
| `cargo +1.89 check --locked --all-targets` | clean; `Finished dev profile in 10.22s`, exit 0 |
| `cargo +1.89 test --locked --all-targets` | **609 lib + 12 bin + 79 cli_contract + 4 end_to_end = 704 passed, 0 failed** |

The `+2 generate-docs` tests are absent from the MSRV run because
`--all-targets` does not enable the optional `dev-tools` feature that
compiles that binary.
**The hosted Linux, macOS and Windows lanes did not run.** They are CI-only
and this host is macOS.

## Known limitations

- **The progress-bar ordering test was not added.** The plan's "Required
  tests" section asks for one test that pins the ordering the cleanup
  progress bar is cleared *before* the fallible cleanup call, and it allows
  the alternative: "record explicitly that the gap remains and is covered by
  C051's own closure record." This record takes the alternative. The gap
  remains: the ordering is not pinned by a test, because the ordering lives
  in `src/main.rs` and the renderer only draws on an attended terminal, so a
  test would have to reach through a seam the split did not introduce.
  The gap is recorded in `architecture/overview.md` §10 as an open finding,
  not as a defect this milestone closed.
- **The split does not make the crate smaller or faster.** It moves code
  between functions. The number of statements in `src/` went up by the
  helpers' signatures and doc comments, and that is the only size change.
- **The corpus was already drifted.** The citation gate introduced with this
  milestone found hundreds of stale citations across the corpus, in documents
  this milestone did not touch. They belong to C036's D50.
- **The hosted OS lanes did not run.**
- **The production-line column of `architecture/overview.md` §3.1 is not
  gated.** `scripts/check-published-counts.py` deliberately does not check it;
  deriving it needs a brace-matching scanner that understands Rust's string
  and comment forms, and a subtly wrong scanner publishes a wrong number
  rather than failing. The column is re-derived by hand and recorded as not
  gated.

## Unresolved findings

| Severity | Finding | Where it is recorded |
|---|---|---|
| Medium | The cleanup progress bar's clearing order is not pinned by a test. The plan allowed this to be recorded instead of closed. | This record; `architecture/overview.md` §10 |
| Medium | The corpus carried hundreds of stale citations before this milestone landed, in documents it did not touch. | C036 defect D50; `architecture/overview.md` §10 |
| Low | The deep dives' bare `:N` citations are not machine-gated and were not re-derived for the documents this milestone did not touch. | `architecture/overview.md` §10 finding 34; C036 work package WP-10 |

No defect was found that changes product behaviour.

## What deliberately did not change

- **No message, reason code, JSON field, exit code, threshold, ordering, or
  proof step changed.** The statements moved; the values they carry did not.
- **No public item was removed and no public signature changed.**
- **No function moved between modules.** Every helper is private to the module
  it came from.
- **The proof at the moment of deletion is unchanged.** The order of the
  proof steps is unchanged; `cleanup_proof_phase` and
  `verify_fresh_co_owner_safety` run in the order they ran before.
- **No helper was made public.** A public helper would be a new API surface
  and would need its own decision.

## Disposition

**Conditionally closed.** The implementation landed and every acceptance
criterion is satisfied with evidence. The named qualifications are the hosted
OS lanes, which did not run, the progress-bar ordering test, which the plan
permitted to be recorded rather than closed, and publication: the plan stays
open until a published release carries it (`AGENTS.md` §6).
