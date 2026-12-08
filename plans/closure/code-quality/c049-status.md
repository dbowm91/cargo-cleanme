# C049 — Source comment de-planning and noise removal: closure record

Status: **closing — implemented and verified in the working tree; not yet
published.** The milestone stays **open** until a published release carries
it (`AGENTS.md` §6). This record does not authorize a release.

Plan: `plans/implementation/code-quality/c049-source-comment-de-planning-and-noise-removal.md`
Corrects: nothing. This is the first milestone of the code-quality workstream.
Repository baseline: `main` at `9d324b86f4b004cbd1aa2a13bb04116a4783d95a`
(published v0.2.15)
Date: 2026-12-08
Implementation commit: `1efd06d` (the de-planning, the guard, the count
corrections) and `4ad5db7` (the label families the first pass left behind).

## Requirement-to-evidence matrix

| Acceptance criterion | Evidence |
|---|---|
| 1. `scripts/check-source-comments.py` exits zero on the tree and non-zero on a tree with one inserted identifier, and its `--self-test` passes. | The script exists, is registered in `architecture/14-testing-and-verification.md` §5, and is wired into `ci.yml`'s `source-hygiene` job and into `scripts/release-check.sh`. Its `--self-test` runs 23 cases and requires each rule to fire on a known-bad sample and to stay quiet on a known-good one. It exits zero on this tree. |
| 2. The broad grep in "Current implementation evidence" returns zero. | The plan's reproduction command, re-run against this tree: `grep -rnE '^\s*(//|/\*)' src/ --include=*.rs \| grep -E 'C0[0-9]{2}\|M0[0-9]{2}\|ADR\|corrective\|milestone\|closure record\|governed by\|the plan says\|recorded in' \| wc -l` returns **0**. The same command against the baseline `9d324b8` returns **394**. |
| 3. The numbered-identifier grep returns zero. | `grep -rE 'C0[0-9]{2}\|M0[0-9]{2}\|ADR ?0[0-9]{2}' src/ --include=*.rs \| wc -l` returns **0** over the whole of `src/`, not only its comments. The same grep against the baseline returns **392** lines. |
| 4. No source line anywhere in `src/` contains a plan, corrective or ADR identifier, including the four test environment-variable sites. | The four sites are renamed at all four places: `M017_ENV_PROBE_ARMED` is now `CLEANME_ENV_PROBE_ARMED` (`src/cleanup.rs`, the `.env(...)` setter and the `std::env::var(...)` reader) and `M022_CLAIM_PROBE` is now `CLEANME_CLAIM_PROBE` (the same pair). No production code reads either name; both are read by the test that sets them. |
| 5. Every load-bearing comment listed in WP-A is still present, with its label removed and its mechanism sentence intact. | Every block in WP-A's list was checked by content, not by line number: the selection-after-classification invariant (`src/cleanup.rs`), the `ExcludeRoots` proof fact, the proof-boundary-versus-candidate-selection block, both final-proof binding blocks, the `CARGO_TARGET_DIR` pinning, `path_is_symlink` (`src/traverse.rs`), the enclosing-workspace resolution, the covering-root-inside-package check and the structured-versus-sentence Cargo refusal detection (`src/workspace.rs`), the post-classification filter and the bounded-sweep rationale (`src/main.rs`), `full_cleanup_roots` and the `coverage=None`-means-completed rule (`src/policy.rs`), the glob canonicalization limits, the Windows `\\U` escape fixture trap and the `create_new` fallback (`src/config.rs`), the one-line renderer and the child-process environment harness (`src/progress.rs`), the cargo-root search bound and the four-state `CargoRecord` (`src/update.rs`), the selection-surface-never-deletes rule (`src/interactive.rs`), and the per-root coverage granularity (`src/domain.rs`). All are present with their mechanism sentences intact. |
| 6. The test count is unchanged: 627 declared, 621 compiling on macOS. | **627** declared inline `#[test]` functions, re-derived from `src/` by brace-tracking. **621** compile on macOS, confirmed by running the suite: 609 lib + 12 bin. |
| 7. The full ladder above is green. | See the verification table. Every step was run, in order, and every step exited zero. |

## The before-and-after counts

Both greps were re-derived against the baseline commit `9d324b8` rather than
copied from the plan.

| Measure | Baseline `9d324b8` | This tree |
|---|---:|---:|
| Comment lines carrying a broad planning artefact | 394 | **0** |
| Comment lines carrying a numbered plan, corrective or ADR identifier | 388 (on 385 distinct comment lines) | **0** |
| Source lines outside comments carrying a numbered identifier | 4 | **0** |
| Files in `src/` carrying at least one | 14 | **0** |

The plan's "272, on 104 distinct comment lines" figure does not reproduce
against its own baseline. The pattern that reproduces is the broad one (394),
and the narrower numbered-only pattern yields 388 comment lines on 385
distinct comment lines. The plan's per-file table sums to 394, which is the
broad measure; the 272 is stale and is corrected here rather than carried
forward.

## Comments removed outright

Exactly two comments were deleted rather than rewritten, because their entire
content was the identifier:

- `src/cleanup.rs` — `/// (M018).`
- `src/workspace.rs` — `/// (ADR 009).`

Every other comment line kept its sentence. The `L-N`, `H-N`, `M-N` and `F<n>`
label families were removed in `4ad5db7`, which also records the six comments
the mechanical removal had left broken.

## Verification commands

Run on this host (macOS 26.6.2 arm64). `cargo` on `PATH` is rustc 1.100.0.

| Step | Command | Result |
|---|---|---|
| 1 | `cargo fmt --all -- --check` | clean |
| 2 | `cargo clippy --all-targets --all-features -- -D warnings` | clean. The one warning emitted is the pre-existing manifest note that `package.homepage` is redundant with `package.repository`; it is not a lint failure and does not fail the run. |
| 3 | `cargo test --all-targets --all-features` | **609 lib + 12 bin + 2 generate-docs + 79 cli_contract + 4 end_to_end + 0 example = 706 passed, 0 failed** |
| 4 | `python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py` | self test passed, all four rules verified in both directions; 40 fixture files clean |
| 5 | `python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py` | self test passed, all rules verified in both directions; 17 documents clean |
| 6 | `python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py` | self test passed, 27 cases; 9 profile-qualified and 2 package-qualified Cargo releases agree |
| 7 | `python3 scripts/check-source-comments.py --self-test && python3 scripts/check-source-comments.py` | self test passed; no comment in `src/` names a plan, corrective, ADR, or section identifier |
| 8 | `python3 scripts/check-proof-reason-codes.py --self-test && python3 scripts/check-proof-reason-codes.py` | self test passed; every `ProofFailure` carries an explicit reason code and the prose classifier has one caller |
| 9 | `python3 scripts/check-published-counts.py --self-test && python3 scripts/check-published-counts.py` | self test passed, every rule verified in both directions and every publication site located; every published count matches the tree it describes |
| 10 | `cargo run --quiet --features dev-tools --bin generate-docs -- --check` | 13 artifacts match the clap model |

**The MSRV lane ran.** `AGENTS.md` §3.1 places it outside the ladder, but
toolchain 1.89 is installed on this host, so it was run rather than
disclaimed:

| Command | Result |
|---|---|
| `cargo +1.89 check --locked --all-targets` | exit 0 |
| `cargo +1.89 test --locked --all-targets` | exit 0. **609 lib + 12 bin + 79 cli_contract + 4 end_to_end = 704 passed, 0 failed.** `dev-tools` is off, so the two generate-docs tests are absent. |

The lane was run against `1efd06d`. `4ad5db7` changes comment text and one
guard script only, so it cannot move the result; the lane is nevertheless
re-run against the final tree before the next publication.

**The hosted Linux, macOS and Windows lanes did not run.** They are CI-only
and this host is macOS. That is the platform evidence gap named below.

## Known limitations

- **The hosted OS lanes did not run.** The de-planning is comment-only, so it
  cannot change which tests compile, but that is an argument, not evidence.
- **The guard matches forms, not meaning.** `scripts/check-source-comments.py`
  matches the identifier forms it lists. A comment that says "the rule from
  the plan" in prose, with no identifier, is not caught. The gate's claim is
  about identifiers, and it says so.
- **The production-line column is not gated.** The counts gate
  (`scripts/check-published-counts.py`) deliberately does not check the
  `prod` column of `architecture/overview.md` §3.1: deriving it needs a
  brace-matching scanner that understands Rust's string and comment forms,
  and a subtly wrong scanner publishes a wrong number rather than failing.
  That column is re-derived by hand and is recorded as not gated.
- **The architecture corpus's bare `:N` citations were not re-derived.** The
  `file.rs:N` form is range-checked by `scripts/check-doc-citations.py`; the
  bare `:N` form, which is the dominant convention inside the deep dives, is
  not checked by any tool. The de-planning removed comment lines, so some
  bare citations now name a line one or two positions away from the text
  they describe. This is the known gap the corpus records as finding 34, and
  it is not closed by this milestone.

## Unresolved findings

| Severity | Finding | Where it is recorded |
|---|---|---|
| Low | The deep dives' bare `:N` citations were not re-derived after the de-planning. | `architecture/overview.md` §10 finding 34; `plans/implementation/artifact-discovery-cleanup/c036-cli-surface-truthfulness-and-documentation-drift-corrective.md`, work package WP-10 |
| Low | The citation gate checks that a cited line is in range, not that it still says what the sentence claims. | `architecture/overview.md` §10 finding 34; C036 WP-10 |
| Low | The per-platform test census was stale in three documents and disagreed with itself. | `AGENTS.md` §6 and `.skills/test-evidence/SKILL.md`; corrected in this cycle, see the C036 record |

No defect was found that changes product behaviour.

## What deliberately did not change

- **No behaviour change.** The entire `src/` diff across `1efd06d` and
  `4ad5db7` is comment text plus the four environment-variable rename sites.
  That was verified mechanically: every changed line in `src/` is a comment
  line or one of those four sites.
- **The public CLI surface, the JSON envelope, the reason codes and the exit
  codes are untouched.**
- **Every test name, test body and assertion is untouched** except for the two
  renamed environment variables, which are not tests.
- **No comment stating a safety invariant, a proof boundary, a fail-closed
  rule or a non-obvious constraint was deleted.** Only its ticket label was
  removed.
- **The dead public API was not touched.** Removing a `pub` item is a semver
  decision reserved for the owner (`architecture/overview.md` §10.1).

## Disposition

**Conditionally closed.** The implementation landed and every acceptance
criterion is satisfied with evidence. The named qualifications are the two
that remain: the hosted OS lanes did not run, and the plan stays open until a
published release carries it (`AGENTS.md` §6).
