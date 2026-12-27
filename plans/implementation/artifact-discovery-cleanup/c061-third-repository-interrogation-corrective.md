# C061 — Third Repository Interrogation Corrective

Status: **closing** (implemented 2026-12-27; open until a published release carries it)

Date: 2026-12-27.

Repository baseline: `main` at `4e3f29e` (C060 committed; 0.2.18 published).

Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.

Corrects: the cleanup proof/dispatch contract from M017/M018/M022, C059 D3 and
C060 D1 (`architecture/09-cleanup.md`); the release workflow permission guard
from C012/C027, C059 D8 and C060 D6 and the installer contract guard from
C059 D4/C060 D4 (`architecture/15-distribution-and-release.md`); the human
diagnostic escaping contract from M020/C053, C059 D9/D10 and C060 D7
(`architecture/10-reporting.md`); the Maintenance scope resolution and
discovery-state diagnostic surface documented in `architecture/13-orchestration.md`
and `architecture/06-discovery-state.md`; the staged-validation ref contract
recorded in `plans/closure/distribution-release-update/m011b-status.md`; and the
documentation-drift corrective C036 (`architecture/01-domain-and-errors.md`
through `16-interactive.md`).

Original closure records:
`plans/closure/artifact-discovery-cleanup/m017-status.md`,
`m018-status.md`, `m020-status.md`, `m022-status.md`, `c036-status.md`;
`plans/closure/distribution-release-update/c012-status.md`, `c027-status.md`,
`m011b-status.md`.
None of those records is edited; this plan corrects forward. The documentation
defects are recorded as new row D108 in C036 (its stated home for a newly found
documentation defect) and also listed here as D6 so this plan's defect set is
complete.

Related: `architecture/overview.md` §10 findings 123–151; ADR 001 (build output
is rebuildable; ownership proof), ADR 007 (scoped proof boundary);
`architecture/09-cleanup.md`, `architecture/14-testing-and-verification.md`,
`architecture/15-distribution-and-release.md`, `architecture/16-interactive.md`.

## Objective

Fix seven defects found by the third full-repository interrogation of the tree
after C060: the shared index-0 dispatch recheck ignoring a distinct build
directory; a release-contract guard blind to job-level write permissions; an
installer sidecar check satisfied by comments; two unescaped staging-cleanup
diagnostics; a duplicate discovery-state warning on bare maintenance; stale
architecture citations, a contradiction and an interactive overclaim; and a dead
clause in the staged-validation checkout ref. The defects are D1–D7; each
corresponds one-to-one with B1–B7 in the working `bugs.md` (deleted after this
plan was written, per the interrogation procedure). Two further observations
(inherited `CARGO` heuristics and external-signal terminal restore) were
classified as recorded limitations rather than fixed defects; see "Classified
observations" below.

## Non-goals

- **Not** a change to the cleanup mechanism. Deletion stays `cargo clean`,
  never direct filesystem removal.
- **Not** a change to the JSON envelope schema (`schema_version` stays 1), the
  three-exit-code contract, or the canonical `cargo cleanme` invocation.
- **Not** a re-report of the 151 findings in `architecture/overview.md` §10 or
  the open registry items (C033, C034, C036, C041, C053, C054, C056, C057,
  C058, C059, C060); D6 extends C036 with newly verified drift only.
- **Not** the C035 branch, any closed plan, or any closed closure record.
- **Not** a publication. The corrective stays closing/open until a published
  release carries it.

## Defects, why verification missed them, and regression evidence

### D1 — MEDIUM safety — index-0 post-proof recheck misses a distinct build directory

**Corrects:** M017/M018/M022 execution proof and dispatch; `src/cleanup.rs:3153-3173`,
`:4744-4846`, `:5289-5313`, `:5328-5341`.

**Defect.** The first/shared `cargo clean` invocation pins both
`CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR`, so a distinct
`proof.build` directory is removed alongside the target. The index-0
post-proof recheck re-measures only `target_dir` (equal to `proof.target`).
Whole-scope manifest rediscovery runs between proof and dispatch; a distinct
build directory that becomes active or gains a package directory in that
window is deleted while active, or with sources, while the target stays quiet.

**Why verification missed it.** The C060 D1 regression
`first_spawn_rechecks_output_and_skips_when_it_became_active` uses
`single_target_proof` with `build: None`; the C059 D3 race case mutates
before final proof.

**Fix.** Add `recheck_shared_output` near `recheck_pending_output`: re-run the
pending-output gate over the primary invocation path and a distinct
`proof.build` when each exists, including a build root pinned by
`frozen_env` even if absent from `covering`. Call it in place of the
target-only check before the index-0 spawn; a refusal before any spawn records a
skipped row and no Cargo call runs.

**Regression evidence.** A dispatch-level test with a quiet target, a distinct
`proof.build` (not in `covering`), and a future mtime on a build artifact
asserts a skipped row with `SkippedActive` and zero clean spawns; it must fail
on the pre-fix tree because the old code only rechecks the target.

### D2 — MEDIUM guard false-green — release contract guard ignores job-level write permissions

**Corrects:** C060 D6 release-workflow pinning and permission guard;
`scripts/check-release-contract.py:158-218`, `:676-688`;
`.github/workflows/release-binaries.yml:1251-1252`.

**Defect.** `check_workflow_action_pinning` inspects only the top-level
`permissions:` block. A workflow whose top level is `contents: read` can
grant job-level write scope (for example a `pull-requests: write` or
`contents: write` job) and still pass. The generated `release-binaries.yml`
legitimately holds job-level `contents: write` in its `stage` job, and
`check_workflow_cannot_publish` already constrains that writer to the
contracted staging job.

**Why verification missed it.** The C060 D6 self-test cases exercise only
top-level write vs read; none adds a job-level `permissions:` block, and the
publish check is invoked only for the generated workflow.

**Fix.** Parse job-level permission blocks in the pinning guard and reject any
job-level write scope when the workflow is read-only, with an explicit
`allow_job_write` exception passed only for the generated workflow whose write
is enforced by `check_workflow_cannot_publish`. Preserve the top-level
read-only rule and `allow_write` for `validate-staged-release.yml`. Add
self-test cases rejecting a job-level write and accepting it under the explicit
allowance, and run `scripts/check-release-contract.py --self-test` and main.

**Regression evidence.** The self-test rejects a pinned read-only fixture with
a job-level `contents: write` (and another write scope), accepts the same
fixture with `allow_job_write=True`, and main accepts the generated workflow's
contracted `stage` write while still rejecting an uncontracted writer there
through `check_workflow_cannot_publish`.

### D3 — LOW guard false-green — installer sidecar checks accept comment-only markers

**Corrects:** C059 D4/C060 D4 installer contract guard;
`scripts/check-installer-contract.py:225-228`, `:277-278`.

**Defect.** The POSIX `SIDECAR=` / `"$asset.sha256"` presence check and the
PowerShell `algorithm sha256` check read the raw text. A commented-out
sidecar line satisfies them, so an installer that never fetches or verifies the
sidecar passes.

**Why verification missed it.** Comment stripping was added for placement
checks in C060 D4, not sidecar checks; the self-test commented out placement
commands only.

**Fix.** Compute comment-stripped `posix_code` and `powershell_code` once in
`check` and use them for the sidecar checks and placement checks. Add
self-test mutations that comment out the real POSIX `SIDECAR="$ASSET.sha256"`
assignment and the PowerShell `Get-FileHash -Algorithm sha256 $sidecar` line,
requiring the respective sidecar diagnostics.

**Regression evidence.** `scripts/check-installer-contract.py --self-test`
passes with the two new commented-sidecar cases, and the main check still
accepts the real wrappers after stripping.

### D4 — LOW escaping — staging-cleanup diagnostics interpolate raw paths and error details

**Corrects:** M020/C053, C059 D9/D10 and C060 D7 human escaping;
`src/config.rs:444-449`, `src/update.rs:1446-1454`.

**Defect.** Both stderr warnings interpolate `path.display()` and the I/O or
cleanup failure detail without `report::escape_path_text`. Control, newline
or bidi/format characters in a staging path or error can break the single-line
human diagnostic or rewrite terminal rendering. Other human diagnostic sites
already escape; the `{:?}` profile sites are exempt because Debug escaping is
single-line.

**Why verification missed it.** C060 D7 covered the omitted/unproven note,
state-load diagnostics, notices, Cargo failure details, cleanup rows and the
Routine-roots warning; these two library staging warnings were not in that test
set.

**Fix.** Route each message through a pure helper that formats and applies
`report::escape_path_text` (returning an owned escaped line), and pass it to
`stderr_line`; add unit tests feeding control and bidi characters in both path
and error/detail and asserting escaped single-line output.

**Regression evidence.** Unit tests in `src/config.rs` and `src/update.rs`
fail on the pre-fix raw formatting and pass after escaping; no raw control or
format character remains in the warning.

### D5 — LOW — duplicate discovery-state warning on bare maintenance runs

**Corrects:** the Maintenance scope resolution contract in
`src/main.rs:1172-1254` and `src/policy.rs:20-59`, `:668-684`; the
discovery-state diagnostic surface from C036/C060 D7.

**Defect.** Bare maintenance calls `policy::resolve`, which on the Routine
path loads state through `routine_roots` and emits its warning; the caller
discards that Routine scope and calls `routine_cleanup_candidates` with a
second `load_default()`, emitting the same warning again. A corrupt or
unsupported-schema state prints the diagnostic twice, then loads a third time
for `last_full_at`.

**Why verification missed it.** The D7 CLI test asserts containment of the
escaped diagnostic, never its occurrence count.

**Fix.** In the Maintenance arm, keep `policy::resolve` for the configured
`scan.root` Explicit override (preserving validation and errors); for the
Routine path skip the discarded resolution, keep the no-home early return, load
state once, derive `generation` from that load, pass it to
`routine_cleanup_candidates`, and print the returned warning once. Scan paths
are unchanged.

**Regression evidence.** The D7 CLI test is extended to assert exactly one
occurrence of the unsupported-schema warning on bare maintenance and one
occurrence on the full and bounded-scan notice paths; it fails on the pre-fix
tree with count 2 on bare maintenance.

### D6 — LOW documentation drift — stale citations, a live-run contradiction and an interactive overclaim

**Corrects:** C036 documentation-drift corrective (new D108 row) and C060 D10's
corpus claim; `architecture/03-config-and-editor.md`, `05-discovery.md`,
`06-discovery-state.md`, `13-orchestration.md`,
`14-testing-and-verification.md`, `16-interactive.md`, `overview.md`.

**Defect.** Verified drift includes stale bare citations in docs 03/05/06/13,
doc14 claims that no live `clean --full` run exists while doc13 records two
live runs, doc16 naming the obsolete `RawModeGuard` and overclaiming terminal
restoration on every exit path (no signal handler exists), and overview
finding 97 citing stale `cli.rs` lines.

**Why verification missed it.** `check-doc-citations.py` gates only
`file.rs:N`; these are mostly bare `:N` anchors, and C060's implementation
notes explicitly left some pre-existing prose staleness for the next audit.

**Fix.** Re-derive every affected citation by reading the current source after
D1–D5 edits; rewrite the doc14 contradiction and doc16 overclaim to state the
return/error/panic coverage and absence of signal handling; add the C036 D108
row; update module counts and the test census for the new tests; regenerate the
citation manifest and validate the architecture test tables.

**Regression evidence.** `python3 scripts/check-doc-citations.py --self-test`
and main pass with the regenerated manifest; the table validator reports zero
mismatches; every corrected anchor was read at its new location; the doc14 and
doc16 prose no longer contradict source.

### D7 — LOW dead/misleading expression — staged-validation checkout ref has a dead clause

**Corrects:** M011B staged-validation source binding;
`.github/workflows/validate-staged-release.yml:94`.

**Defect.** `github.event.workflow_run.head_sha || inputs.source_run_id && github.event.workflow_run.head_sha || github.sha`
reduces to `github.event.workflow_run.head_sha || github.sha`: on
`workflow_run` the first term short-circuits; on `workflow_dispatch` the
workflow_run payload is empty so the middle conjunction is always false. The
middle clause misleadingly suggests `inputs.source_run_id` selects a source
SHA.

**Why verification missed it.** The staged-validation checker requires only a
`head_sha` substring and effective `github.event.workflow_run.head_sha`
reference; it never simplifies the expression.

**Fix.** Simplify the ref to
`${{ github.event.workflow_run.head_sha || github.sha }}`, keeping both
trigger behaviors (workflow_run binds the upstream head SHA; manual dispatch
falls back to `github.sha`, as M011B documents). Run
`scripts/check-staged-validation-contract.py --self-test` and main before and
after the edit.

**Regression evidence.** The staged-validation contract self-test and main pass
before and after; the workflow still evaluates `head_sha` on
`workflow_run` and falls back on dispatch, and a search confirms the dead
clause is gone.

## Classified observations (examined, not fixed as defects in this cycle)

- **Inherited `CARGO` launch-context heuristic.** `src/cli.rs:905-912`
  treats any `CARGO` environment variable as proof Cargo launched the binary.
  Cargo also exports `CARGO` to `cargo run`/`cargo test` and an operator
  shell can export it directly, so a legal ROOT spelled `cleanme` can be
  stripped on those invocations. An external-subcommand launch and a direct
  invocation with exported `CARGO` are environment-identical; any heuristic
  over package variables would still misclassify the direct export and risks
  losing the canonical `cargo cleanme` token strip. Recorded as a limitation
  needing an explicit launch-context channel, not claimed fixed here.
- **External-signal terminal restoration.** `TerminalGuard`
  (`src/interactive.rs:1284-1308`) restores raw mode and cursor on return,
  error and panic; Ctrl-C in raw mode is delivered as a key and handled by the
  session. An external `SIGTERM`/`SIGHUP` terminates without running
  `Drop`. Restoring terminal state from a signal handler needs platform-specific
  handling and Windows cannot be executed on this host; the documentation
  overclaim is corrected under D6 rather than claiming a signal-handler fix.

## Non-goals for the fix set

- No new CLI flag, configuration key, reason code, JSON schema field, or
  publication.
- No new `scripts/` file: the count stays at 20, and the two guard changes are
  edits to existing checkers.
- No closed plan or closure record is edited.

## Implementation notes

Implemented on 2026-12-27 against baseline `4e3f29e`.

- **D1.** `recheck_shared_output` in `src/cleanup.rs:5245-5260` re-runs
  `recheck_pending_output` over the primary invocation path and a distinct
  `proof.build`, including a build root present only in `frozen_env`; the
  index-0 dispatch calls it at `src/cleanup.rs:3161-3162` and records a skipped
  row on refusal. Added
  `first_spawn_rechecks_a_distinct_build_directory_and_skips_when_it_became_active`
  (`src/cleanup.rs:14628`); the C060 regression remains at `:14573`.
- **D2.** `scripts/check-release-contract.py` parses job-level `permissions:`
  blocks; `check_workflow_action_pinning` rejects job-level write scopes unless
  `allow_job_write` is passed for the generated workflow, whose writer is
  constrained by `check_workflow_cannot_publish`. Self-tests cover rejecting a
  job-level write, accepting it under the allowance, and still rejecting an
  uncontracted writer in the generated workflow.
- **D3.** `scripts/check-installer-contract.py` computes comment-stripped
  `posix_code` and `powershell_code` once and uses them for the sidecar and
  placement checks; the POSIX `SIDECAR` check requires a non-empty value so an
  empty assignment cannot satisfy it. Self-test mutations comment out the real
  POSIX and PowerShell sidecar lines and require the matching diagnostics.
- **D4.** Pure helpers `staging_cleanup_warning` route path and error/detail
  through `report::escape_path_text` in `src/config.rs:370-376` (called at
  `:454`) and `src/update.rs:1281-1287` (called at `:1457`); unit tests
  `staging_cleanup_warning_escapes_path_and_error` (`src/config.rs:1387`) and
  `staging_cleanup_warning_escapes_path_and_detail` (`src/update.rs:3280`) pin
  escaped single-line output.
- **D5.** The Maintenance arm in `src/main.rs:1172-1243` keeps
  `policy::resolve` for a configured `scan.root` override, skips the discarded
  Routine resolution, loads state once, derives `generation` from that load,
  passes it to `routine_cleanup_candidates`, and prints the returned warning
  once. The CLI test
  `discovery_state_surfaces_escape_control_characters_in_the_state_path`
  (`tests/cli_contract.rs:5517`) now asserts exactly one occurrence.
- **D6.** The architecture corpus was re-derived against this tree: stale
  citations and counts were re-pointed by reading source across the affected
  deep dives; the doc14 live-run contradiction and doc16 `RawModeGuard` and
  signal-restoration overclaim were rewritten; overview row 97 was re-pointed;
  the published total was corrected to 47,669 lines (21,050 production) by
  including `src/lib.rs`, and doc14's stale `cleanup.rs` size was corrected
  to 14,758 / 9,096; the per-platform census, test tables, plan-corpus counts
  and closure-record gap were updated; the planning-and-closure skill's
  corrective inventory was brought from 55 to 60; C036 gained row D108; the
  citation manifest was regenerated.
- **D7.** `.github/workflows/validate-staged-release.yml:94` now reads
  `ref: ${{ github.event.workflow_run.head_sha || github.sha }}`; the dead
  `inputs.source_run_id` conjunction is removed and both workflow_run and
  workflow_dispatch behavior are preserved.

## Verification

Run on the final tree on 2026-12-27, in the repository's ladder order:

- \`cargo fmt --all -- --check\` — clean.
- \`cargo clippy --all-targets --all-features -- -D warnings\` — clean.
- \`cargo test --all-targets --all-features\` — 767 tests across the
  targets: 657 library, 14 binary, 2 xtask, 89 CLI-contract, 4 end-to-end and
  1 git-worktrees; 0 failed.
- \`scripts/check-fixture-portability.py --self-test\` and main — self-test
  passed; 41 fixture files clean.
- \`scripts/check-doc-citations.py --self-test\` and main — self-test
  passed; 17 documents clean after regenerating the manifest (2,489 cited
  blocks across 19 files; 117 added, 67 removed). The separate test-table
  validator checked 180 rows with 0 problems.
- \`scripts/check-selector-qualification.py --self-test\` and main —
  self-test passed; 9 profile-qualified and 2 package-qualified releases agree.
- \`scripts/check-source-comments.py --self-test\` and main — passed; no
  comment in \`src/\` names a plan or section identifier.
- \`scripts/check-proof-reason-codes.py --self-test\` and main — passed.
- \`scripts/check-published-counts.py --self-test\` and main — self-test
  passed; every published count matches the tree (including the corrected
  47,669-line total, 674 inline tests, 60 corrective plans and thirteen
  plans without closure records).
- \`cargo run --quiet --features dev-tools --bin generate-docs -- --check\` —
  13 artifacts match the clap model.

Supplementary gates:

- \`cargo +1.89 check --locked --all-targets\` and
  \`cargo +1.89 test --locked --all-targets\` — passed (89 CLI-contract,
  4 end-to-end and 1 git-worktrees tests on the MSRV toolchain).
- \`scripts/check-release-contract.py --self-test\` and main,
  \`scripts/check-installer-contract.py --self-test\` and main,
  \`scripts/check-staged-validation-contract.py --self-test\` and main, and
  \`scripts/check-post-release-smoke-contract.py --self-test\` and main —
  all passed, including the new job-level write and commented-sidecar
  self-tests.
- \`bash -n scripts/post-release-smoke.sh\` — clean.
- \`python3 packaging/tests/test_installers.py --self-test\` and main —
  56 passed, 0 failed, 0 skipped (Posix; the PowerShell block is qualified by
  the hosted Windows lane).
- \`cargo test --lib --bins -- --list\` lists 671 names on this aarch64 Linux
  host (657 library and 14 binary); \`git diff --check\` is clean.

Not executed on this host: the hosted Ubuntu, macOS and Windows CI lanes. The
Windows (616) and macOS (668) per-platform totals remain derived rather than
executed; the Windows cross-compile check has not been re-run since
2026-12-08.
