# C060 — Second Repository Interrogation Corrective

Status: **closing** (implemented 2026-12-26; open until a published release carries it)

Date: 2026-12-26.

Repository baseline: `main` at `8bbef5e` (C059 committed; 0.2.18 published).

Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.

Corrects: the cleanup proof/dispatch contract from M017/M018/M022 (`architecture/09-cleanup.md`),
the output-sanitization and human-surface contract from M020/C053 and C059 D9/D10
(`architecture/10-reporting.md`), the installer contracts from C012/C027 and C059 D5/D8
(`architecture/15-distribution-and-release.md`), the interactive frame-geometry contract from
C043 and C059 D13 (`architecture/16-interactive.md`), the release-qualification surfaces from
C058 and C059 D19, and the documentation-drift corrective C036
(`architecture/01-domain-and-errors.md` through `15-distribution-and-release.md`).

Original closure records:
`plans/closure/artifact-discovery-cleanup/m017-status.md`,
`m018-status.md`, `m020-status.md`, `m022-status.md`, `c036-status.md`,
`c042-status.md`, `c043-status.md`, `c055-status.md`;
`plans/closure/distribution-release-update/c012-status.md`, `c027-status.md`.
None of those records is edited; this plan corrects forward. The documentation defects
first are recorded as new rows in C036 (its stated home for a newly found documentation
defect) and also listed here as D10 so this plan's defect set is complete.

Related: `architecture/overview.md` §10 findings 87, 99, 123–141; ADR 001 (build output is
rebuildable; ownership proof), ADR 007 (scoped proof boundary);
`architecture/09-cleanup.md`, `architecture/14-testing-and-verification.md`,
`architecture/15-distribution-and-release.md`.

## Objective

Fix ten defects found by the second full-repository interrogation of the tree after C059:
a stale first-spawn proof window and a conventional-target co-owner blind spot in cleanup
safety; a POSIX installer signal trap that resumes, an installer identity/Final-destination
validation gap, and false-green installer/smoke contract guard checks; unpinned CI actions;
remaining unescaped human stderr/report detail surfaces; interactive resize below the
height floor; incomplete Unicode Cf escaping; and architecture test-table/citation drift.
The defects are D1–D10; each corresponds one-to-one with B1–B10 in the working `bugs.md`
(deleted after this plan was written, per the interrogation procedure).

## Non-goals

- **Not** a change to the cleanup mechanism. Deletion stays `cargo clean`, never direct
  filesystem removal.
- **Not** a change to the JSON envelope schema (`schema_version` stays 1) or to the three-exit-code
  contract.
- **Not** a re-report of the 151 findings in `architecture/overview.md` §10 or the open
  registry items (C033, C034, C036, C041, C053, C054, C056, C057, C058, C059); D10 extends C036
  with newly verified table drift only.
- **Not** the C035 branch, any closed plan, or any closed closure record.
- **Not** a publication. The corrective stays closing/open until a published release carries it.

## Defects, why verification missed them, and regression evidence

### D1 — HIGH safety — first/shared `cargo clean` spawn uses a proof invalidated by post-proof rediscovery

**Corrects:** M017/M018/M022 execution proof and dispatch; `src/cleanup.rs:2988`, `:3047-3167`, `:5139`.

**Defect.** `cleanup_proof_phase` runs `revalidate_manifest_universe_after_proof` after
`final_cleanup_proof_roots`, then dispatch rechecks activity/package contents only for later
isolated targets (`index != 0`). The shared target/build invocation is index 0, so a build
writing during rediscovery is cleaned while active.

**Why verification missed it.** Race fixtures mutate before final proof (e.g. `RaceRunner`
`src/cleanup.rs:10184`); none mutates between proof and dispatch.

**Fix.** Before the index-0 spawn, run the same `recheck_pending_output` gate used for later
targets when the target exists, and record a skipped row (not a failed row) if it refuses
before any command ran.

**Regression evidence.** A dispatch-level test constructing a proof and mutating the shared
target's mtime (or adding a package dir) before dispatch asserts zero `clean` spawns and a
Skipped row with the active/changed reason code; it must fail on the pre-fix tree.

### D2 — MEDIUM safety — co-owner proof blind to conventional `<member>/target` co-owners

**Corrects:** M017/M022 cross-workspace ownership proof; `src/cleanup.rs:4811-4846`; `src/workspace.rs:1858-1889`.

**Defect.** Classification includes existing conventional package `target/` nodes in the
shared graph, but `verify_fresh_co_owner_safety` builds overlap and activity-exclusion paths
only from `output.target`/`output.build`. A workspace sharing only via `<member>/target` is
never activity-checked.

**Why verification missed it.** Active-co-owner tests use metadata-shared fixtures;
conventional-target tests assert classification only.

**Fix.** Include existing non-symlink conventional package targets from `owned_package_roots`
in both the overlap comparison and the activity-exclusion roots.

**Regression evidence.** A shared-target fixture where workspace B's member conventional
`target/` aliases workspace A's metadata target and B's source is recent must skip A with
`SkippedActive` and spawn no clean; without the fix it cleans.

### D3 — MEDIUM — POSIX installer trap resumes after INT/HUP/TERM

**Corrects:** C012/C027 installer interruption behavior and C059 D5 placement trap claim; `packaging/install.sh:52-60`.

**Defect.** `trap cleanup EXIT HUP INT TERM` runs cleanup but does not exit, so a signal
during download/Cargo install deletes the temp tree underneath the running command and the
script continues.

**Why verification missed it.** No installer test sends a signal; `case_temp_cleanup` covers
ordinary failure exits only.

**Fix.** Keep EXIT cleanup and make HUP/INT/TERM handlers exit (129/130/143), so cleanup
runs once via EXIT.

**Regression evidence.** A POSIX installer case starts a stalled install (fake curl or
fixture server delay), sends SIGINT, and asserts prompt termination with the signal exit
code and no temp directory residue; it fails against the current trap.

### D4 — MEDIUM-LOW — installer/smoke contract guards pass for the wrong reason

**Corrects:** C059 D19 and the installer-wrapper/contract guard self-tests;
`scripts/check-post-release-smoke-contract.py:296-318`, `scripts/check-installer-contract.py:240-260`.

**Defect.** The smoke checker only matches `|| true` with a space and accepts failure
markers anywhere including comments; the installer checker tests placement strings against
raw script text including comments, so commented-out `mktemp` passes.

**Why verification missed it.** Each self-test mutates only the spelling the guard already
matches.

**Fix.** Use regex `\|\|\s*true\b` over comment-stripped text and require markers in
code-only text; run placement checks against comment-stripped POSIX/PowerShell bodies.

**Regression evidence.** Self-test cases feed `||true`, a comment-only marker, and a
commented-out `mktemp`; each must be rejected, and the happy path accepted.

### D5 — LOW — POSIX installer ignores candidate exit status and final destination failure

**Corrects:** C059 D8 product-identity parity; `packaging/install.sh:322-324`, `:727-729`.

**Defect.** `candidate_identity` pipes `--version` to `head` without checking its status
(PowerShell checks `$LASTEXITCODE`); final identity is read with `|| true` and success prints
even when the placed binary reports nothing.

**Why verification missed it.** Fixtures use a well-behaved stub and never test a candidate
that prints a version then exits non-zero or a post-placement execution failure.

**Fix.** Propagate `--version` exit status; fail when the placed destination cannot report a
valid version; verify placement is executable.

**Regression evidence.** A fixture candidate that prints the expected line and exits 1 is
rejected; a candidate whose placed destination cannot execute fails instead of printing
`installed`.

### D6 — LOW — `ci.yml` floats action tags and lacks token permissions

**Corrects:** CI supply-chain hardening; `.github/workflows/ci.yml`.

**Defect.** Only `ci.yml` uses floating tags (`actions/checkout@v4`, `actions/setup-python@v5`
and `dtolnay/rust-toolchain@stable`/`@master`) and declares no `permissions:` block, while all
other workflows pin SHAs and declare `contents: read`.

**Why verification missed it.** No guard checks workflow pinning/permissions.

**Fix.** Pin to the SHAs already used by the other workflows and add `permissions: contents: read`.

**Regression evidence.** Static check/diff verifying every `uses:` in `ci.yml` is a full SHA
with a version comment and the file declares read-only permissions; hosted lanes remain the
execution evidence.

### D7 — LOW — remaining human detail surfaces interpolate raw paths/Cargo text

**Corrects:** M020/C053/C059 D9/D10 human sanitization coverage;
`src/main.rs:603`, `:615`, `:1040-1041`, `:1068`, `:1208`, `:2003`, `:2076-2078`;
`src/cleanup.rs:1323`; `src/policy.rs:668-684`.

**Defect.** Omitted diagnostics, unproven-root details, state-load diagnostics, notices, Cargo
failure causes, and human cleanup row details can carry raw ESC/CR/bidi characters despite
finding 87/99's claim that every human stderr surface escapes.

**Why verification missed it.** D9 tested only the fatal line; finding 99's tests cover
already-sanitized path fields, not details that embed paths.

**Fix.** Escape dynamic human fragments through `report::escape_path_text` at the human
(non-log) stderr and cleanup-detail render sites, including the Routine-roots warning in
`src/policy.rs`.

**Regression evidence.** Tests feed a control/bidi character through each detail path and
assert no raw control byte reaches human output; log mode remains code-only.

### D8 — LOW — interactive mid-session height below the session floor hides the list but keeps acting

**Corrects:** C043/C059 D13 frame geometry; `src/interactive.rs:1400-1405`.

**Defect.** Resize checks width < floor and height == 0 only; at height 1–5 the list is empty
or absent while keys still commit a selection.

**Why verification missed it.** Resize tests cover width/zero height; layout tests use
height 10–12.

**Fix.** Cancel cleanly when mid-session height < `MIN_SESSION_HEIGHT`.

**Regression evidence.** A scripted terminal resize to height 5 and to height 1 asserts
`SessionResult::Cancelled`, no frame painted, and no selection committed.

### D9 — LOW — `escape_path_text` misses 41 Unicode Cf format codepoints

**Corrects:** C059 D10 Unicode format escaping; `src/report.rs:76-94`.

**Defect.** Ten Unicode Cf ranges are unescaped (Arabic signs, Kaithi signs,
Egyptian hieroglyph format controls, shorthand/musical format controls), so paths containing
them render invisible/format controls.

**Why verification missed it.** D10's test enumerated only the ranges added then.

**Fix.** Add the missing ranges to `is_unsafe_human_char`.

**Regression evidence.** Unit test asserts each newly covered representative escapes to
`\\u{...}` and ordinary printable text stays borrowed.

### D10 — MEDIUM documentation drift — stale architecture test tables, counts, and citations

**Corrects:** C036 documentation-drift corrective (new D107 row) and C059's corpus claim;
`architecture/02-cli.md:934-1030`, `10-reporting.md:1658-1665`, `13-orchestration.md:1371-1428`,
`14-testing-and-verification.md:413-530`, `overview.md:855`.

**Defect.** 166 of 179 test-table rows cite wrong or missing-target lines; four test names no longer exist (eight row occurrences);
doc02's test counts/spans are stale (61→63, 77→87, 2885/1893→2868/1894); doc14's
machine-contract checklist and inline refs are stale; doc13's end_to_end and doc14's
`assert_bounded_log_line`/`EmitReport` refs are stale; overview finding 23 still says C036 D3
is not fixed although it is Corrected.

**Why verification missed it.** `check-doc-citations.py` gates only `file.rs:N` forms; test
tables use bare integers, and C036's open audit sweep did not cover these tables.

**Fix.** Re-derive every table line cell from the final source tree (after D1–D9 edits),
rewrite the four phantom-name rows to current tests/prose, refresh doc02 counts/spans,
re-derive doc14 checklist and inline refs, fix doc13 end_to_end refs and overview row 23;
record a D107 row in C036; regenerate the citation manifest and re-run the citation gate.

**Regression evidence.** A verification script/check during implementation resolves every
`Test | Line` row against the actual `fn` line and reports zero mismatches; the existing
citation gate and manifest regeneration pass; no phantom test names remain in the four docs.

## Implementation notes

All ten defects are implemented in this tree; the plan remains **closing** (open) until a
published release carries it, per the registry rule that publication is not closure. No closed
plan or closure record was edited.

- **D1 (first/shared spawn recheck).** `src/cleanup.rs:3153-3173` re-runs
  `recheck_pending_output` before the `index == 0` shared target/build invocation, and a refusal
  before any Cargo command records a skipped row. Regression:
  `first_spawn_rechecks_output_and_skips_when_it_became_active` (`src/cleanup.rs:14550`).
- **D2 (conventional co-owner outputs).** `conventional_co_owner_outputs` (`src/cleanup.rs:4854`)
  includes existing non-symlink `<member>/target` directories in both the overlap comparison and
  the activity-exclusion paths (call sites `src/cleanup.rs:4894`, `:4907`). Regression:
  `a_conventional_target_co_owner_is_activity_checked` (`src/cleanup.rs:14605`).
- **D3 (POSIX installer signals).** `packaging/install.sh:60` keeps EXIT cleanup and makes
  HUP/INT/TERM exit 129/130/143 instead of resuming; the POSIX installer fixture suite verifies
  prompt termination with no temporary residue for all three signals.
- **D4 (contract-guard false greens).** `scripts/check-post-release-smoke-contract.py` now
  matches `|| true` in its compact form over comment-stripped text and requires failure markers
  in code-only text; `scripts/check-installer-contract.py` checks comment-stripped POSIX and
  PowerShell bodies. Both self-tests cover the previously accepted commented-out cases.
- **D5 (POSIX candidate/final-destination identity).** `packaging/install.sh` propagates the
  `--version` exit status from `candidate_identity`, requires a valid product/version report at
  the final destination and fails when placement is not executable. Regressions:
  `case_candidate_version_exit_status` and `case_final_destination_unexecutable` in
  `packaging/tests/test_installers.py` (both POSIX-only; a `fixture-scope:` comment records why
  the shebang payload is safe).
- **D6 (CI supply-chain hardening).** `.github/workflows/ci.yml` pins every action to a full
  SHA with a version comment and declares read-only top-level `permissions:`;
  `.github/workflows/windows-update-qualification.yml` is pinned as well, and
  `scripts/check-release-contract.py` rejects floating tags, commentless SHAs and missing or
  write-scoped permissions in its self-test.
- **D7 (remaining human escaping).** Dynamic human fragments are escaped through
  `report::escape_path_text` at the omitted/unproven note path, state-load diagnostics, notices,
  Cargo failure causes, cleanup row details and the Routine-roots warning
  (`src/main.rs:597-630`, `:1052-1053`, `:1080-1084`, `:1223-1224`, `:2019-2022`,
  `:2095-2104`; `src/cleanup.rs:1322-1325`; `src/policy.rs:677-682`). Regressions:
  `omitted_and_unproven_note_lines_escape_dynamic_details` (`src/main.rs:2707`) and
  `fatal_human_message_keeps_multiline_and_hostile_text_on_one_line` (`src/main.rs:2680`).
- **D8 (interactive height floor).** `paint_frames` (`src/interactive.rs:1399-1405`) cancels
  cleanly when a mid-session resize falls below `MIN_SESSION_HEIGHT`. Regression:
  `a_mid_session_resize_below_the_session_height_cancels_before_a_commit_key`
  (`src/interactive.rs:2561`).
- **D9 (Unicode Cf coverage).** `is_unsafe_human_char` (`src/report.rs:76-103`) covers the ten
  missing Cf ranges; `escape_path_text_covers_every_format_control_range`
  (`src/report.rs:244`) checks every codepoint in them and confirms ordinary text stays borrowed.
- **D10 (documentation and citation drift).** Every `Test | Line` row in the architecture corpus
  was re-derived against the final source tree (baseline: 166 of 179 rows wrong, four phantom test names across eight rows; final tree: 180 rows, zero mismatches; the eight
  `10-reporting.md` cells were corrected, and the doc13 two-test range was checked at both
  endpoints); doc02 counts/spans, doc14 checklist and inline refs, doc13 end-to-end and Full-branch
  anchors, doc14 policy ranges, doc04/08/09/11/15 citations and the doc15 version/release-check
  prose were brought to the current tree; 391 malformed double-backtick citation spans in docs
  05/06/13 were repaired. C036 carries the new D107 row, overview finding 23 is confirmed fixed,
  and the citation manifest was regenerated (2,459 cited blocks across 19 files; 45 added,
  19 removed). The temporary table validator and manifest regeneration both passed.

**Assumptions and what is left out.** This host is aarch64 Linux; the hosted Windows and macOS
lanes are the execution proof for platform-gated tests, and the PowerShell installer block did not
run here (the POSIX block executed 56 passed, 0 failed, 0 skipped). Per-platform test counts for
Windows and macOS remain the derived figures documented in `AGENTS.md`, not re-executed here.
No new CLI flag, configuration key, reason code, JSON schema field, or publication is introduced.
Two pre-existing observations were left for the next audit rather than folded into D10: a possible
duplicate discovery-state warning on a bare maintenance run from both `policy::routine_roots` and
`main.rs::resolve_cleanup_roots`, and remaining pre-existing prose-citation staleness outside the
D10 surface (for example doc13 §9's state-generation anchors and doc14's "no live clean --full
run" wording against doc13's documented live runs).

**Verification actually run on the final tree (2026-12-26).**

- `cargo fmt --all -- --check` - passed.
- `cargo clippy --all-targets --all-features -- -D warnings` - passed (only the pre-existing
  cargo manifest `redundant_homepage` warning).
- `cargo test --all-targets --all-features` - passed: 654 library + 14 binary + 2 generator
  tests (670 host tests), 89 `cli_contract`, 4 `end_to_end`, 1 `git_worktrees`, 0 example
  tests; 764 executed in total, zero failures.
- `python3 scripts/check-fixture-portability.py --self-test` and main - passed (41 fixture files
  clean, including the new `fixture-scope:` justification).
- `python3 scripts/check-doc-citations.py --self-test` and main - passed (17 documents clean;
  manifest regenerated with 2,459 cited blocks, 45 added, 19 removed).
- `python3 scripts/check-selector-qualification.py --self-test` and main - passed (9
  profile-qualified and 2 package-qualified Cargo releases agree).
- `python3 scripts/check-source-comments.py --self-test` and main - passed.
- `python3 scripts/check-proof-reason-codes.py --self-test` and main - passed.
- `python3 scripts/check-published-counts.py --self-test` and main - passed.
- `cargo run --quiet --features dev-tools --bin generate-docs -- --check` - passed (13 artifacts
  match the clap model).
- `cargo +1.89 check --locked --all-targets` - passed.
- `cargo +1.89 test --locked --all-targets` - passed (654 library, 14 binary, 89 contract, 4
  end-to-end, 1 worktree, 0 example).
- `python3 scripts/check-release-contract.py --self-test` and main - passed (5 contracted targets,
  11 release assets, wrappers aligned).
- `python3 scripts/check-installer-contract.py --self-test` and main - passed.
- `bash -n scripts/post-release-smoke.sh` - passed; `python3 scripts/check-post-release-smoke-contract.py --self-test` and main - passed.
- `python3 packaging/tests/test_installers.py --self-test` and main - passed (56 passed, 0 failed,
  0 skipped; POSIX block ran, PowerShell block skipped on this host).
- `cargo test --lib --bins -- --list` - 668 names (654 library + 14 binary), matching the host
  census in `architecture/14-testing-and-verification.md`.
- `git diff --check` - passed.

