# C036 - CLI surface truthfulness and documentation drift: closure record

Status: **closing - implemented and verified in the working tree; not yet published.**

Plan: `plans/implementation/artifact-discovery-cleanup/c036-cli-surface-truthfulness-and-documentation-drift-corrective.md`
Corrects: the eighty-five numbered defect rows D1-D85 of that plan's own defect table.
Baseline: `main` at `9d324b8` (published v0.2.15 plus the documentation polish).
Date: 2026-12-08
Implementation commits: `a3f144a`, `2175a7a`, `ed7ca1c`, `8d506b8`, `c04e284`,
`83e78ca`, `217f078`, `f06ee15`, `b778794`, and the commits that close this record.

## The hazard this closes

The repository carried **eighty-five documented defects** in one plan, and the plan
was open: none of them had an implementation, and the defect table itself had
grown by thirty rows while the work was pending. The hazard was not any single
one of them. It was that **the corpus had become the place where the project's
own behaviour was described**, and it was describing a tree that no longer
existed.

Three of the defects are the load-bearing ones:

- **D1** - the root `long_about` said a bare `cargo cleanme scan` was the full
  machine reconciliation, and the CLI deep dive repeated it. The scan's ROOT is
  optional (`Scan { root: Option<PathBuf> }`), so the sentence is now *true*;
  the plan's own AC2, which demanded a test that a bare scan is a usage error,
  was unsatisfiable and was corrected rather than satisfied.
- **D50** - the architecture corpus's source citations described the v0.2.10
  tree, not the current one. A reader following a pointer landed on unrelated
  code.
- **D79 / D80** - the gate that exists to catch citation drift could not see
  the defect it exists to prevent, and had itself accumulated a false comment
  about what it checks.

The residue that made the rest urgent: **a green test proves only that its own
premises hold.** Seven milestones in this repository closed on such a test. The
correction for that is not a better test; it is a gate that re-derives the
published numbers from the tree and fails when they drift.

## Requirement-to-evidence matrix

The plan's acceptance criteria, and what discharges each.

| Acceptance criterion | Evidence |
|---|---|
| 1. `cargo cleanme --help` contains no statement that is false of the current behaviour, and no hidden alias spelling. | The root `--full` flag's help was rewritten in `src/cli.rs` to drop the `clean --full` spelling (`f06ee15`), and `man/cargo-cleanme.1` was regenerated. Pinned by `cli.rs::tests::the_root_help_names_no_hidden_alias`, which asserts the rendered long help names none of `--dryrun`, `--yes`, `scan --full`, `clean --full`, while still naming `--dry-run` and `cargo cleanme --full`. |
| 2. A bare `cargo cleanme scan` is the machine reconciliation, the help text says so, and a test pins it. | **The criterion's original wording was false and was corrected on 2026-12-08**, with the correction recorded in the plan itself: the scan's ROOT is optional, so the bare form was never a usage error. The behavioural anchor is `cli.rs::tests::a_bare_scan_is_the_machine_reconciliation`, which asserts `Cli::try_parse_from(["cargo-cleanme","scan"])` succeeds and resolves to `Command::Scan { root: None }`. |
| 3. No user-facing message or operator document names a hidden alias. | The five user-facing guides were corrected in `2175a7a`; the `clean` subcommand's own `about` still names `clean --full`, which is a hidden surface describing its own alias and not an advertisement of it - the position the corpus already took in `compatibility_aliases_are_hidden_but_accepted`. |
| 4. The activity-guard advice is accurate about directory mtimes, and a test pins the case. | `README.md` was rewritten in `9d324b8` and `2175a7a`; the case is pinned by `traverse.rs::tests::a_fresh_directory_mtime_keeps_the_project_active`, which backdates the project root and its only source file, leaves the containing directory fresh, and asserts `SourceActivity::Recent`. |
| 5. The cleanup-safety skill states ADR 007's actual rule, with citations. | `.skills/cleanup-safety/SKILL.md` was corrected in `8d506b8`: out-of-boundary unprovables are reported, never blocking; only in-boundary byte-capable unknowns block. |
| 6. A live `clean --full` run is recorded with its exit code and diagnostics, and the deep dive no longer describes the evidence as merely "partial". | See "The live Full-cleanup rehearsal" below. The evidence ADR 008 recorded on 2026-10-21 was produced by the **0.2.10** binary, before M018 implemented ADR 008 section 5 and before ADR 009 moved the Full cleanup's proof boundary to the learned root. The current tree's behaviour is different, and the deep dive now says so. |
| 7. A bare invocation outside the resolved scope emits a bounded diagnostic and does not change its exit code. | **Discharged, not implemented.** ADR 009 (C040) joins the working directory to the maintenance scope, so D8's premise - that a bare invocation whose working directory lies outside the resolved Routine scope reports `0 CleanupUnit(s)` and exits 0 - was verified false. The plan records this as "the premise no longer holds" rather than shipping a fix for a behaviour that does not exist. |
| 8. The full verification ladder above was run, in order, and the actual results are recorded in the closure record. | See "Verification commands" below. |

## The work packages and what each did

| Work package | Defects | What it did |
|---|---|---|
| WP-1 to WP-10 | D1-D48 | The original ten packages: the root `long_about`, the CLI deep dive's status block, the `scan --full` diagnostic, the README's activity-guard advice, the cleanup-safety skill, the user guides' Full-cleanup description, the live-run evidence, the include/exclude glob semantics, the `config.toml` template, the output schema, the registry's self-contradiction, the four skills that taught non-existent exit codes and reason codes, the `[package] ignore` fiction, the test-evidence census, the release-and-distribution script count, the planning-and-closure inventories, the ADR 008 / ADR 009 spellings, the production-line rule, the findings count, the milestone status lines, the corpus citation drift, the version line, the `--config` flag's missing description, the source doc comments, the README's fake transcripts, the published-release count, the skills' hidden-alias advertisement, the corpus's citation baseline, the staged-release validator's inventory summary, the machine reason codes on stderr, and the `source_activity` comment. |
| WP-11 | D51-D60 | The six user-facing guides, corrected in `2175a7a`. The no-dash house rule was kept. |
| WP-12 | D61, D68, D69, D74, D75 | The eight skills, corrected in `8d506b8`. D61 was a factual inversion of the scan contract. |
| WP-13 | D62 | Every source citation in the eight skills re-derived by reading, not by shifting arithmetically. The coverage gap is recorded in "Unresolved findings" below. |
| WP-14 | D63, D64, D65, D70, D73, D77 | Every published count re-derived and corrected in every document that carries it, in one pass, and `scripts/check-published-counts.py` was added to keep them from drifting again. |
| WP-15 | D66, D67, D74 | `AGENTS.md` corrected: the M018/M019 contradiction, the spawn-boundary citations, and the release-check step count's definition. |
| WP-16 | D72, D76 | The registry's duplicated receipt, and the D48 row that the prose had described since 2026-10-25 without a table row. |
| WP-17 | D78 | The two ADRs' surfaces made to agree with their accepted status, by rename plus dated amendment blocks, so the old paths stay discoverable. The closed and conditionally closed plans and the pinned closure records were not edited. |
| WP-18 | D79 | The citation gate's account of itself made true, with a self-test case for the behaviour it now promises. |
| WP-19 | D81 | The corpus's malformed range citations repaired: the fifty-two whose end number is below their start number, every one of them introduced by the single commit `570b6f4`. For the citations whose cited block is byte-identical in the current tree the repair is a proof; the rest were re-derived by reading the source. |
| WP-20 | D50 | The corpus's bare `:N` citations re-derived against the current tree, and the citation manifest re-based so the prefixed form is content-checked rather than only range-checked. The bare form is still not machine-gated; that gap is recorded as an open finding, not closed. |
| WP-21 | D82 | The workspace deep dive's `build_groups` section corrected: its citations re-derived by reading, and the prose brought back into agreement with the union-find algorithm and the classification order the code implements. |
| WP-22 | D83 | The orchestration deep dive's scan and publish section corrected: the reference to a field that does not exist is gone, the prose states what the code does now, and the affected citations are re-derived. |
| WP-23 | D84 | The thirteen prefixed citations that named code they did not name corrected: the `--stats` pointer now names the flag's own doc comment, `architecture/overview.md`'s items 68 and 69 are re-pointed at the `src/cli.rs` layout of the current tree, and the skill that carried the same `CleanupFlags` span is corrected with them. The citation manifest was re-based on the corrected corpus and reported zero refusals. |
| WP-24 | D85 | The two rows of the corpus's own findings table corrected: finding 30's four anchors are re-derived by reading the source, and finding 35's citation counts are re-measured with the checker's own regex. Their verdicts are untouched. |

## The counts, re-derived

Every published count was re-derived from the tree rather than copied forward,
and the gate that keeps them honest was added in the same pass.

| Quantity | Measured | Published in |
|---|---|---|
| `src/` lines | **47,232** | `AGENTS.md`, `architecture/overview.md` (shape paragraph and section 3 table) |
| Production lines | **21,433** | `architecture/overview.md` section 3 |
| Inline `#[test]` functions | **631** | `AGENTS.md`, `architecture/overview.md`, `architecture/14-testing-and-verification.md` |
| `cli.rs` | 2,872 lines / 63 tests | `architecture/overview.md` module table, `architecture/14-testing-and-verification.md` per-file table |
| `traverse.rs` | 1,415 lines / 13 tests | the same two tables |

`scripts/check-published-counts.py` re-derives the `src/` line count, the
declared inline-test count, the contract-test count, the script count, the plan
counts and the closure-record count from the tree and compares them with the
published values in `AGENTS.md` and `architecture/overview.md`. It ships with
a `--self-test` that requires a failure on a known-bad sample.

## The per-platform census, re-derived and build-verified

The census was recomputed by the method `AGENTS.md` section 6 prescribes - a
brace-tracking parser that evaluates each test's **effective** gate set against
`rustc --print cfg --target <triple>` - and then cross-checked, which the
previous derivations had not been.

| Figure | Value | How it was established |
|---|---|---|
| Declared | **631** | counted from the tree |
| Linux x86_64 | **629** | source-derived; two tests are gated to the other platforms |
| Windows x86_64 | **575** | **build-verified, then executed**: the two test binaries cross-compiled for `x86_64-pc-windows-gnu` carry exactly the derived 564 library names and 11 of the binary's 12, and none of the 56 excluded ones; the hosted Windows lane then ran that set and reported 564 library and 11 binary tests |
| macOS | **625** | **cross-checked against the host's own `cargo test --lib --bins -- --list`, which carries exactly the derived 625 names** |

The Windows lane's library line therefore reads **564**, not 575, and the
Linux lane's reads **617**, not 629: `src/main.rs`'s twelve tests live in the
binary, and one of the twelve is excluded on Windows.

The claim that 51 tests carry a `#[cfg(unix)]` gate, that a naive grep finds
only 39 of them, and that twelve carry `#[test]` before the gate was
re-derived after the C050 refactor and still holds.

**One parser defect was found and fixed during this pass.** The first census
parser read the `#[cfg(...)]` predicates out of a *masked* copy of the source,
in which string literals are blanked - so `any(target_os = "macos", windows)`
was evaluated as `any(target_os = , windows)` and the test it gated was
wrongly excluded on macOS. The parser now takes the predicate from the raw
line and uses the masked copy only for detection.

## The corpus re-derivation

The architecture corpus's citations are re-derived against the current tree.
The prefixed `file.rs:N` form is machine-gated by `scripts/check-doc-citations.py`;
the bare `:N` form is not, and is the corpus's dominant convention - 2,876
bare citations against 6,070 in total.

**What was done.** Every bare citation in the seventeen architecture documents
was re-derived against the current tree, by reading the source and never by
shifting a number arithmetically. The work was delegated to parallel agents
against per-document work lists, and each edit was required to change the
digits inside a citation and nothing else: no prose, no whitespace, no
typography.

**The defect class the sweep found.** Fifty-two of the corpus's range
citations had an **end number below their start number** - `:698-28`,
`:964-12`, `:1985-18` - and named no line at all. Every one of them was
introduced by a single commit, `570b6f4` ("fix(defects): fourteen findings
from an interrogation of the 0.2.10 tree"): its parent `570b6f4^` carries
**zero** ranges whose end is below their start, and that commit carries 52.
That is what makes the repair provable rather than a matter of taste. The
pre-corruption value of each citation is recoverable from the parent commit,
and where the cited block is byte-identical in the current tree the new range
is a **proof**: the block was relocated, not rewritten.

**How the repair was done.** 21 citations were repaired mechanically from
that proof. The remaining 26 were re-derived by reading the source: the
pre-corruption range identifies the construct the sentence describes, the
construct was located in the current tree by its content rather than by its
old line numbers, and the new range is the current extent of that construct.

**The sweep that was run.** All 2,876 bare citations were swept. The
malformed shape - an end number below its start number - is decidable without
knowing which file a citation refers to, and the corpus is clean: a sweep of
`architecture/`, `docs/`, `.skills/`, `plans/`, `README.md` and `AGENTS.md`
reports **zero** malformed ranges in the corpus, and the only six hits in the
whole repository are the **quoted examples of the defect itself** - three in
this record and three in the plan's D81 row. An **in-bounds** sweep is not
decidable this way, and the corpus cites upstream crates (`dua-core`'s `lib.rs`,
`indicatif`'s `draw_target.rs`) in the same bare shape; 6 of the 2,876 could
not be attributed to a local file at all. The gap is recorded as an open
finding below, with the specification for the gate that would close it.

**What the sweep also found: prose and anchors that describe code which does
not exist.** Re-pointing the numbers is not the same as being right, and four
places in the corpus had a sentence or a pointer that no longer described the
implementation:

- **D82.** The workspace deep dive's `build_groups` list described the
  union-find as an "O(n²) pairwise scan"; the code walks each node's ancestor
  chain to its nearest marked ancestor and says so in its own comment. Its
  classification table also put `owners.len() > 1` first, while the code
  decides source overlap first.
- **D83.** The orchestration deep dive attributed the proven Full generation
  to a `ScanOutcome::full_state` field. That field does not exist: the struct
  carries one field, `code: i32`, and it was removed when C028 moved the Full
  cleanup's proof boundary to the learned root. The source's own doc comment
  above the struct repeated the same removed design, and was corrected in the
  same pass.
- **D84.** Thirteen **prefixed** citations named code they do not name, and the
  gate could not see it: the `file.rs:N` form resolves and is in range, so the
  gate is silent while the sentence it supports points at unrelated code.
  `architecture/13-orchestration.md` supported "**`--stats`** goes to **stderr**
  via `eprintln!`, consistent with `src/cli.rs:46-50`" - and `src/cli.rs:46-50`
  is the `--dryrun` alias field and the `--full` doc comment, not the flag's own
  doc comment, which is `src/cli.rs:138-140`. `architecture/overview.md`'s items
  68 and 69 were written against the `src/cli.rs` layout of commit `026a08e`
  and still cited that layout, and `.skills/cli-surface-and-argv/SKILL.md`
  carried the same `CleanupFlags` span. Every one was re-derived by reading
  the source, and the citation manifest was re-based on the corrected corpus:
  nine cited blocks added, nine no longer cited, **zero** refusals.
- **D85.** Two rows of the corpus's **own findings table** carried the same
  defect: finding 30 cited `src/discovery.rs:941` twice where the two
  uncertainty emission sites are, `src/discovery.rs:635` twice where the two
  `coverage_complete` sites are, and `main.rs:1430` for the filter that drops
  the uncertainty entries; finding 35 published the corpus's citation counts as
  they stood in 2026-10-27. The anchors are now `src/discovery.rs:933` and
  `:1135`, `:762` and `:1060`, `src/main.rs:1746` and
  `src/discovery_state.rs:1078` and `:1230`, and the counts are re-measured
  with the checker's own regex: 2,876 bare and 3,194 explicit. The rows'
  verdicts are untouched - a finding that is still open stays open.

These drifts all predate this pass - the union-find optimisation landed in
`3df22cd`, before the corpus's last re-derivation - so the 2026-10-27 pass
re-pointed the numbers and never re-read the sentences. A systematic prose
audit of the sixteen deep dives was **not** performed; see "Unresolved
findings".


## Verification commands

The ladder was run in the order `AGENTS.md` section 3 gives, and then run again
against commit `b2b4f11`, the tree this record landed in. Every step passed,
both times, with the same results.

| Step | Command | Result |
|---|---|---|
| 1 | `cargo fmt --all -- --check` | clean, no output |
| 2 | `cargo clippy --all-targets --all-features -- -D warnings` | exit 0. The only diagnostic is the pre-existing `cargo::redundant_homepage` warning on `Cargo.toml`'s `homepage` field, a manifest lint the crate has always carried |
| 3 | `cargo test --all-targets --all-features` | **710 passed, 0 failed**: 613 library, 12 binary and 2 `xtask` tests, 79 CLI contract tests and 4 end-to-end tests |
| 4 | `python3 scripts/check-fixture-portability.py --self-test`, then the gate | self test passed; 40 fixture files clean |
| 5 | `python3 scripts/check-doc-citations.py --self-test`, then the gate | self test passed; 17 documents clean, and every `file.rs:N` citation resolves to an existing file and an in-range line |
| 6 | `python3 scripts/check-selector-qualification.py --self-test`, then the gate | self test passed; 9 profile-qualified and 2 package-qualified releases agree across the runtime allowlist, the policy, the hosted matrix and the script |
| 7 | `python3 scripts/check-source-comments.py --self-test`, then the gate | self test passed; no comment in `src/` names a plan, corrective, ADR or section identifier |
| 8 | `python3 scripts/check-proof-reason-codes.py --self-test`, then the gate | self test passed; every `ProofFailure` carries an explicit reason code and the prose classifier has one caller |
| 9 | `python3 scripts/check-published-counts.py --self-test`, then the gate | self test passed; every published count matches the tree it describes |
| 10 | `cargo run --quiet --features dev-tools --bin generate-docs -- --check` | 13 artifacts match the clap model |

Steps 7 to 9 are the three guards C049 and C052 added; they are enforced in
CI and in `scripts/release-check.sh`, and `AGENTS.md` section 3's ladder now
carries them.

## The MSRV lane

CI runs a separate lane on toolchain **1.89**
(`cargo +1.89 check --locked --all-targets` and
`cargo +1.89 test --locked --all-targets`). It was run here, against a
committed tree, in a worktree outside the system temporary root:

```sh
CARGO_TARGET_DIR=/tmp/cc-msrv-351b-target cargo +1.89 check --locked --all-targets
CARGO_TARGET_DIR=/tmp/cc-msrv-351b-target cargo +1.89 test --locked --all-targets
```

`check` was clean, and `test` reported **708 passed, 0 failed**: 613 library
tests, 12 binary tests, 79 CLI contract tests and 4 end-to-end tests. The lane
was run against commit `b2b4f11` and reported the same figures. The lane
runs without `--all-features`, exactly as `AGENTS.md` section 3 specifies, so
the two `xtask` tests behind the `dev-tools` feature are not exercised on 1.89.

The worktree is outside the system temporary root on purpose: the suite has a
fixture-portability defect that fails when it is run from a git worktree under
the system temporary root (see "Unresolved findings").

## The hosted lanes

The hosted ubuntu, macos and windows lanes are the one part of the
verification ladder that a local host cannot stand in for: the platform
fixtures only run on their own platform, and the Windows census figure
cannot be *executed* anywhere but on Windows. Run **`48172184015`** against
commit **`7964305`** reports every job green.

| Lane | Result | What it carried |
|---|---|---|
| `checks (ubuntu-latest)` | **success** | `cargo fmt`, `cargo clippy -D warnings`, `cargo test --all-targets --all-features`, the fixture-portability and citation guards, and the release-candidate smoke validator. 617 library, 12 binary, 2 `xtask`, 81 CLI contract and 4 end-to-end tests. |
| `checks (macos-latest)` | **success** | the same ladder on macOS. 613 library, 12 binary, 2 `xtask`, 79 CLI contract and 4 end-to-end tests. |
| `checks (windows-latest)` | **success** | the same ladder on Windows. 564 library, 11 binary, 2 `xtask`, 22 CLI contract and 4 end-to-end tests. |
| `installers (ubuntu-latest)` | **success** | the installer qualification against a local fixture release, and the premise guards in the failing direction. |
| `installers (macos-latest)` | **success** | the same, plus the macOS-only qualification: a fresh `zsh -l -i` resolves the exact installed fixture binary through the persisted profile entry, and the same shell without the profile does not. |
| `installers (windows-latest)` | **success** | the same, with the PowerShell wrapper exercised for real. |
| `generated-docs` | **success** | the completion and manpage drift gate, the release contract, the selector-qualification matrix, the staged-validation and installer-wrapper contracts, and the published-release smoke resolver. |
| `benchmark` | **success** | the semantic benchmark counters. |
| `msrv` | **success** | toolchain **1.89**, `cargo +1.89 check --locked --all-targets` and `cargo +1.89 test --locked --all-targets`. |
| `source-hygiene` | **success** | the source-comment, proof-reason-code and published-count guards, each proved in the failing direction first. |

**The census is now executed, not only build-verified.** The Windows lane
reported 564 library and 11 binary tests. That is the 575 the census claims
for Windows, derived by the brace-tracking parser and previously checked
only by cross-compiling the test binaries for `x86_64-pc-windows-gnu` and
confirming the derived test *names* were present. The hosted lane ran those
tests instead of merely carrying them. The Linux lane's 617 library and 12
binary tests are the 629 the census claims for Linux, and the macOS lane's
613 and 12 are the 625 it claims for macOS.

**Two lanes were cancelled for runner capacity, not for a test result.** The
`installers (macos-latest)` job was cancelled twice with no runner assigned
and zero steps executed; the annotation on the cancelled job reads *"The job
was not acquired by Runner of type hosted even after multiple attempts"*,
with a second annotation naming macOS arm64 capacity as the cause. The third
attempt was assigned a runner and reported green, including the macOS-only
fresh-shell qualification that no other lane can prove. The `installers`
matrix now sets `fail-fast: false`, so a cancelled lane cannot mask a sibling
lane's result as a red run; the cancellation here was capacity, and the lane
that reported green is the one that carries the macOS-only evidence.

## The live Full-cleanup rehearsal

The plan's WP-5 asks for a live `clean --full` run, recorded with its exit code
and its diagnostics. The evidence ADR 008 recorded on 2026-10-21 was produced by
the **0.2.10** binary, before M018 implemented ADR 008 section 5 and before
ADR 009 moved the Full cleanup's proof boundary to the learned root, so it
describes a binary that no longer exists.

The rehearsal ran on 2026-12-08, against this tree's debug binary
(`cargo cleanme --full`), on macOS 26.6.2 as a non-root user.

**The dry run first.** `cargo cleanme --full --dry-run --format json` exited
**0**, selected four units, and reported `scope_blocked` false with 311
diagnostics.

**Then the live run.** `cargo cleanme --full --format json` exited **0**:

| Field | Value |
|---|---|
| `scope_blocked` | false |
| `discovered_manifests` | 1,632 |
| `resolved_workspaces` | 641 |
| `units_considered` | 5 |
| `cleaned` | 4 |
| `skipped` | 1 (`skipped_safety`) |
| `failed` | 0 |
| `diagnostics` | 311 |
| bytes observed to decrease | 120,657,907,712 (112.37 GiB) |

The four cleaned units were `codegg/.worktrees/feat-auto-20261128-eff72923`
(105.6 GiB), the `cargo-cleanme` checkout itself (1.8 GiB, this repository's own
`target/`), `eggui/.worktrees/feat-auto-20261108-d00a2f2b` (1.7 GiB) and
`.cc-c050` (1.3 GiB). The fifth, `gregg/.worktrees/feat-auto-20261114-5a9d5203`,
was skipped with the typed reason `skipped_safety`.

**All 309 unresolved participants are `cargo locate-project` failures**: 276
"current package believes it's in a workspace when it's not", 15 "failed to
load manifest", 14 "failed to parse manifest" and four other. **Not one of
them is permission-denied.** The 2026-10-21 refusal does not recur, and the
reason is structural rather than lucky: M018 moved the Full cleanup's proof
boundary from the platform root to the learned root, so a root the
reconciliation can prove is cleaned, and a root it cannot is skipped with a
typed reason instead of refusing the whole operation.

The raw evidence is kept outside the repository: `/tmp/cc-dry.json`,
`/tmp/cc-dry.err`, `/tmp/cc-live.json`, `/tmp/cc-live.err`, `/tmp/cc-dry.status`
and `/tmp/cc-live.status`.

**What this does not close.** D7's *case* - a bounded, traversal-derived
regression test - remains open. The Full reconciliation walks the platform
root, so a bounded fixture needs either an override of the platform root,
which is a production change and needs its own plan, or a platform-gated case
that accepts a 38-second unbounded walk, which this suite does not do. The
blocker is recorded in the plan's D7 row rather than assumed away.

## Known limitations

- **The hosted ubuntu, macos and windows CI lanes now run.** Run
  `48172184015` against commit `7964305` reported every job green: the
  three `checks` lanes, the three `installers` lanes, `generated-docs`,
  `benchmark`, `msrv` and `source-hygiene`. The Windows census figure is no
  longer build-verified only: the hosted Windows lane **executed** the
  derived set and reported 564 library and 11 binary tests, the 575 the
  census claims. The `installers (macos-latest)` lane needed two re-runs
  before GitHub's macOS arm64 runner capacity released it; both earlier
  attempts were cancelled without a runner ever being assigned, which is a
  capacity condition and not a test result. The lane then reported the
  macOS-only fresh-shell qualification green.
- **The bare `:N` citation form is not machine-gated.** The gate resolves the
  `file.rs:N` form and checks that the file exists and the line is in range.
  It cannot check that the line still says what the sentence claims, and it
  does not resolve the bare form at all. See "Unresolved findings".
- **The census's Linux figure is source-derived.** The macOS figure is
  cross-checked against a real test listing on this host and the Windows
  figure is build-verified, but the Linux figure has no host-side check here.
  The hosted lanes have since run all three: the Linux lane reported 617
  library and 12 binary tests, the 629 the census claims for Linux, and the
  macOS lane reported 613 and 12, the 625 it claims for macOS.
- **The MSRV lane runs without `--all-features`**, exactly as `AGENTS.md`
  section 3 specifies, so the two `xtask` tests behind the `dev-tools`
  feature are not exercised on 1.89.

## Unresolved findings

| # | Severity | Finding | Why it is open |
|---|---|---|---|
| 1 | **High** | The bare `:N` citation form is not machine-gated. | The gate resolves the prefixed `file.rs:N` form only. The bare form carries no file: the file is implied by the sentence around it, and the corpus cites upstream crates (`dua-core`'s `lib.rs`, `indicatif`'s `draw_target.rs`, `directories-6.0.0`'s `src/win.rs`) in the same shape. A rule that guessed the file would misfire on a correct corpus, which is the D80 lesson applied to the bare form. The specification for the gate that would close this is below. |
| 2 | **Medium** | The corpus's bare citations were re-derived by reading, not by a machine. | Every bare citation in the seventeen architecture documents was re-derived against the current tree by delegated agents instructed to read the source and to change the digits inside a citation and nothing else. Every citation that was **malformed** is repaired, and that repair is evidenced. The semantic correctness of the rest rests on that reading; no tool confirms that a bare citation's line still says what its sentence claims. |
| 3 | **Medium** | The corpus's **prose** was not audited against the code, only its citations. | Re-pointing a number does not make the sentence that carries it true. Four places in the corpus described an implementation the code does not have - D82's union-find and classification order, D83's `ScanOutcome::full_state`, D84's thirteen prefixed citations, and D85's two findings rows - and all four were found by accident, while repairing citations. A systematic prose audit of the sixteen deep dives was **not** performed, so further instances may exist. |
| 4 | ~~**Medium**~~ **Closed** | The hosted ubuntu, macos and windows CI lanes did not run. | Run `48172184015` against commit `7964305` reported all eleven jobs green, including the three `checks` lanes and the three `installers` lanes. The Windows lane executed the derived set: 564 library and 11 binary tests, the 575 the census claims, which upgrades the figure from build-verified to executed. The macOS installer lane was cancelled twice while queued for a macOS arm64 runner that was never assigned - GitHub's own annotation is *"The job was not acquired by Runner of type hosted even after multiple attempts"* - and reported green on the third attempt, including the macOS-only fresh-shell qualification. |
| 5 | **Medium** | A prefixed citation is content-checked, not meaning-checked. | The v3 manifest records a fingerprint of the bytes of every cited block, so a citation whose block has changed since the baseline is refused until the change is accepted explicitly. That catches drift from the baseline; it does not catch a sentence that names a block that exists, is in range, and is the wrong block for the claim. D84's thirteen citations were found because the gate refused them, which was a coincidence of the baseline being stale relative to the code, not a semantic check. |
| 6 | **Low** | A fixture-portability defect: the suite fails `tests::an_unproven_root_is_admitted_as_a_root_and_excluded_only_as_a_candidate` when the suite is run from a git worktree under the system temporary root. | It reproduces on stable 1.100 in the same worktree, so it is path-dependent rather than a property of this change, and it passes in the real tree. It is a **test** defect, not a documentation defect, so this plan is not its home and it needs its own corrective. |
| 7 | ~~**Low**~~ **Closed** | The census's Linux figure is source-derived only. | The macOS figure is cross-checked against a real test listing on this host and the Windows figure is build-verified, but the Linux figure had no host-side check. Run `48172184015` executed all three: the Linux lane reported 617 library and 12 binary tests, the 629 claimed for Linux; the macOS lane 613 and 12, the 625 claimed for macOS; the Windows lane 564 and 11, the 575 claimed for Windows. |
| 8 | **Low** | The MSRV lane runs without `--all-features`. | Exactly as `AGENTS.md` section 3 specifies, so the two `xtask` tests behind the `dev-tools` feature are not exercised on 1.89. |

### The specification for finding 5

Recorded so that the next pass can build the check without re-deriving the
analysis.

- **The gate cannot compare the claim; it can compare the name.** A citation
  that resolves to a real file, at a line in range, whose bytes match the
  baseline fingerprint can still support a sentence that is false of those
  bytes, and no mechanical rule closes that in general. What *is* decidable
  is the *name* the citation claims: a citation that names a function, a
  struct or a test can be checked against the declaration at the cited line.
  That catches the D84 class - a span that names a different function
  entirely - and it needs no prose understanding.
- **The gate's `--self-test` must gain two cases**: a citation whose cited
  line declares a different name must fail, and a citation whose cited line
  declares the named one must pass.

### The specification for finding 1

Recorded so that the next pass can build the gate without re-deriving the analysis.

- **The bare form must carry its file.** The corpus's convention - "the file
  named earlier in the same sentence or table row" - is a convention, not a
  rule, and the corpus cites upstream crates in the same shape. A gate needs a
  citation form that is unambiguous, for example
  ``discovery.rs:698-719`` with the stem present, and the bare form must
  then be either resolved by an explicit rule or rejected.
- **Until then, only part of the sweep is decidable.** A sweep for the
  malformed shape - an end number below its start number - needs no file and is
  decidable; it is clean. A sweep for an out-of-range line is **not** decidable,
  because the file the citation refers to is not known, and a heuristic that
  guessed it produced false positives on correct citations.
- **The gate's `--self-test` must gain two cases**: a malformed bare range
  must fail, and a bare range that names an upstream crate must not fail.


## What deliberately did not change

- **Dead public API was kept.** Removing a `pub` item is an owner-reserved
  semver decision, and this plan is not the place to make one.
- **Closed plans and closure records were not edited.** `m015`, `m016`,
  `c031`, and the closure records `m022-status.md`, `c031-status.md`,
  `r025-status.md`, `r026-status.md` keep their pinned historical paths and
  wording, including the figures they published when they were true.
- **The findings table's historical numbers were de-cited, not corrected.**
  Findings rows are history; where a finding names a line number, the row now
  says "line N" in prose rather than a citation, so the corpus's own convention
  - that the findings table cites current code - does not force a historical
  finding to point at code that has since moved.
- **The `clean` subcommand's own `about` still names `clean --full`.** A
  hidden surface describing its own alias is not an advertisement of it, and
  the corpus already took that position.
- **The bare-citation gate was not built.** See "Unresolved findings".

## Disposition

**Closing.** Every defect row D1-D85 carries a disposition - in the plan's own
table, or, for the rows the 2026-10-19 and 2026-10-22 passes closed, in the
plan's prose - the verification ladder has been run in order against the
committed tree, the
counts and the census are re-derived and machine-gated, and the live rehearsal
is recorded. Per `AGENTS.md` section 6 the plan stays **open** until a
published release carries it; this record is `closing`, not `closed`.
