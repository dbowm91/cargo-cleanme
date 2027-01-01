# C064 — Sixth Repository Interrogation Corrective

Status: **closing** (implemented 2026-12-27; open until a published release carries it)

Date: 2026-12-27.

Repository baseline: `main` at `09f09c4` (C063 committed; 0.2.18 published).

Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.

Corrects: the cleanup proof-boundary predicate from ADR 007/M017
(`src/cleanup.rs`), learned-state reconciliation from C033/C040
(`src/discovery_state.rs`), updater provenance in `src/update.rs`, the
interactive status-line layout from C041/C042 (`src/interactive.rs`), the
config-path display from C036 (`src/main.rs`), the full/scan invalid-state
diagnostics from C033/C040, the guarded admission retry from C062 D5
(`src/main.rs`), duplicate-flag wording from C061/C062 (`src/cli.rs`), the
doc-generator hint in `xtask/src/main.rs`, the release-contract workflow toolchain
checks from C062 D1/C063 D6 (`scripts/check-release-contract.py`), the
installer-contract code filter from C062 D7/C063 D8
(`scripts/check-installer-contract.py`), the release-candidate smoke commentary
from C063 D11 (`scripts/smoke-release-candidate.py`), and Cargo output-environment
propagation (`src/workspace.rs`, `src/cleanup.rs`). C059-C063 are not edited;
this plan corrects forward.

Original closure records:
`plans/closure/artifact-discovery-cleanup/m017-status.md`,
`m022-status.md`, `c036-status.md`; `plans/closure/distribution-release-update/m011b-status.md`.
None of those records is edited. The documentation/message defects are
recorded as new rows D111-D112 in C036 (its stated home for a newly found
documentation defect) and also listed here so this plan's defect set is
complete.

Related: `architecture/overview.md` §10 findings 1-179; ADR 001, ADR 007,
ADR 009, ADR 010; M017, M022; C059-C063; `architecture/02-cli.md`,
`architecture/06-discovery-state.md`, `architecture/07-workspace.md`,
`architecture/09-cleanup.md`, `architecture/12-self-update.md`,
`architecture/13-orchestration.md`, `architecture/15-distribution-and-release.md`,
`architecture/16-interactive.md`.

## Objective

Fix thirteen defects found by the sixth full-repository interrogation of the tree
after C063. Four are safety or state-correctness defects: the cleanup boundary
predicate fails open for ancestor manifests and `ExcludeRoots`; Full
reconciliation compares canonical projects with a non-canonical home; updater
provenance fails open for symlinked, relative, or platform-default Cargo homes;
and production Cargo probes strip output environment overrides the cleanup
claim reads. Three are reporting/state defects: `config path` truncates long
paths, invalid learned-state recovery is silently discarded, and a guarded
admission retry leaves `ResolvedCleanup` stale. Two are interactive/CLI wording
and layout defects: the filter disappears at admitted widths and boolean
duplicate flags use value-conflict wording. Four are tooling defects: the
doc-generator hint omits the feature flag, the release-contract toolchain check
can be satisfied by unrelated YAML, the installer-contract filter hides quoted
substitutions and TLS markers, and the smoke script claims false filesystem
isolation. The defects are D1-D13; each corresponds one-to-one with B1-B13 in
the working `bugs.md` (deleted after this plan was written, per the
interrogation procedure).

## Non-goals

- **Not** a change to the cleanup mechanism. Deletion stays `cargo clean`,
  never direct filesystem removal.
- **Not** a change to the JSON envelope schema (`schema_version` stays 1), the
  three-exit-code contract, or the canonical `cargo cleanme` invocation.
- **Not** a CLI flag, config key, JSON field, or reason code.
- **Not** a re-report of the 179 findings in `architecture/overview.md` §10 or
  the open registry items (C033, C034, C036, C041, C048, C053, C054, C056,
  C057, C058); C036 gains new rows for newly verified message/doc defects
  only.
- **Not** the C035 branch, any closed plan, or any closed closure record.
- **Not** a publication. The corrective stays closing/open until a published
  release carries it.
- **Not** a new `scripts/` file: the count stays at 20; guard work edits
  existing checkers and their self-tests.

## Defects, why verification missed them, and regression evidence

### D1 — HIGH safety — cleanup boundary fails open for ancestor manifests and `ExcludeRoots`

**Corrects:** ADR 007/M017; `src/cleanup.rs:3704-3727`, `:3748`; `architecture/09-cleanup.md`.

**Defect (B1).** `boundary_admits` compared a manifest file path with a directory
root using bidirectional containment, so an ancestor manifest above an anchor or
selected root failed containment. Worse, the `ExcludeRoots` arm called
`inner.admits(manifest)` using workspace-root predicate semantics: `Roots`
requires exact equality and `WorkingDirectory` returns false, so an excluded
selection dropped every unresolved manifest. Unresolved participants inside the
proof boundary must block it, while sibling directory diagnostics outside it
remain `out_of_scope`.

**Fix.** Keep `boundary_admits(selection, path)` for directory/path diagnostics,
with its `ExcludeRoots` arm recursively calling `boundary_admits(inner, path)`.
Add `manifest_boundary_admits(selection, manifest)` for unresolved manifests:
`All`, `PerLearnedRoot`, and `WorkingDirectory` admit; `Ancestry(anchor)` and
`Roots(roots)` admit when the canonical manifest starts with the canonical root
or the canonical root starts with the canonical manifest parent;
`ExcludeRoots` recurses on the manifest helper and excludes when any excluded
root contains the manifest. `split_unresolved_for_boundary` uses the manifest
helper. Keep `out_of_anchor_poison_does_not_block_anchor` green. Add unit tests
for an ancestor manifest admitted by `Ancestry` and `Roots`, `ExcludeRoots`
with `Roots` and `WorkingDirectory` inner selections, and a sibling directory
diagnostic still rejected.

### D2 — HIGH state — `reconcile_full` uses a non-canonical home and project

**Corrects:** C033/C040 learned-root reconciliation; `src/discovery_state.rs:227-392`; `architecture/06-discovery-state.md`.

**Defect (B2).** `reconcile_scoped` canonicalizes scope, home, and each project,
but `reconcile_full` did not. With a symlinked home and canonical project, the
`project.parent() != home` test failed, promoting `home/app` to `home`; the
broad-root filter failed to exclude the per-user home; and
`collapse_learned_roots` collapsed nested roots into home.

**Fix.** Canonicalize the home and each resolved project in `reconcile_full`
before the parent, broad-root, and candidate logic, mirroring `reconcile_scoped`.
Add a Unix symlinked-home regression test where a project sits directly under
home; the learned root must be the project, not home.

### D3 — HIGH safety — updater provenance fails open on symlinked, relative, or platform-default Cargo homes

**Corrects:** `src/update.rs:405-414`, `:422-542`; `architecture/12-self-update.md`.

**Defect (B3).** `default_cargo_home` checked only `CARGO_HOME` and
`$HOME/.cargo`, omitting the platform base-directory fallback and resolving a
relative `CARGO_HOME` against the process cwd inconsistently. The direct
Cargo-home bin check compared `current_exe().parent()` lexically with the Cargo
bin directory. A symlinked Cargo home, relative `CARGO_HOME`, or non-`HOME`
platform home missed the direct check; an `Absent`/`DoesNotClaim` record then
fell through to `VerifiableSelfManaged` instead of `UnprovableOwnership`.

**Fix.** Add a testable `cargo_home_with(configured, base_home, cwd)` helper:
relative configured paths resolve against `cwd` (and yield `None` when `cwd` is
unavailable); otherwise `base_home/.cargo`. `default_cargo_home` passes
`CARGO_HOME`, `directories::BaseDirs::new().map(...)`, and `current_dir().ok()`.
Canonicalize both `current_exe().parent()` and the Cargo bin directory with
`traverse::canonical_or_raw` before the direct equality check, keeping the raw
path in the `CargoManaged` remediation. Leave `discovery::effective_cargo_home`
unchanged for its pruning use. Add helper unit tests and Unix symlinked-Cargo-home
provenance tests for absent/non-claiming (`UnprovableOwnership`) and recorded
(`CargoManaged`) cases. Update `architecture/12-self-update.md`.

### D4 — MEDIUM interactive — status line hides the filter at admitted widths

**Corrects:** C041/C042; `src/interactive.rs:150-210`, `:639-704`; `architecture/16-interactive.md`.

**Defect (B4).** The compact armed hint reserved 11 cells and the full head
reserved 13 cells without ensuring filter room. At the minimum admitted width 20
the filter vanished; it stayed hidden through width 28 and disappeared again at
width 39 when the full hint returned.

**Fix.** Shorten the compact hint to `"Esc again"`. Compute the left budget
before arming, reserve the hint slot regardless of `exit_armed` so arming only
changes text, and select the full hint only when the left budget holds the full
head plus a minimum visible filter width (3 cells), otherwise the compact hint.
Select the full head only when the remaining budget holds the full head plus the
minimum filter width; otherwise use the compact `"{mode} "` head. Keep
`MIN_SESSION_WIDTH = 20`. Add a regression test asserting filter content remains
visible at narrow admitted widths before and after arming, and keep the existing
armed-hint, narrow-title, frame-fit, and filter-resize tests green.

### D5 — MEDIUM CLI — `config path` truncates escaped paths at 200 characters

**Corrects:** C036 `config path`; `src/main.rs:259-265`, `:1365-1387`; `architecture/02-cli.md`.

**Defect (B5).** `config path` and the successful `config edit` result ran the
path through the 200-character bounded `sanitize_path`. A 273-character config
path printed exactly 200 characters, and a cut could split a `\u{...}` escape
sequence, so the answer to which file to edit was wrong.

**Fix.** Add an unbounded escaped helper using
`report::escape_path_text(&path.display().to_string())` for `config path` and
`config edit` success. Keep the bounded sanitizer for reports/errors, but make
`sanitize_path_text` iterate original characters, escape each piece, and stop
before exceeding `SANITIZED_PATH_CHARS`, so a bounded cut never splits an escape
token. Add a CLI contract test with a >200-character nested config path asserting
the exact escaped output, and a unit test for escape-safe truncation. Update
`architecture/02-cli.md`.

### D6 — MEDIUM state/reporting — invalid discovery-state recovery is silently discarded

**Corrects:** C033/C040; `src/main.rs:1069`, `:1882-1887`, `:1940-1978`; `architecture/06-discovery-state.md`,
`architecture/13-orchestration.md`.

**Defect (B6).** `full_reconciliation_prior` returns `Some((default, true))` for
`RecoverableInvalid`, but `resolve_full_from_learned` discarded `replacing_invalid`
and never emitted its diagnostic, so `--full` printed only a cold-start note. A
bounded scan that replaced corrupt state through a successful publish emitted
nothing.

**Fix.** Bind `replacing_invalid` in `resolve_full_from_learned`; when true,
emit the loaded state's escaped diagnostic with `"; Full cleanup has no learned
roots to use"` alongside the existing unsupported/unavailable diagnostic path.
In bounded scan, bind `replacing_invalid`; on a successful publish push
`"replaced unusable discovery state after successful bounded scan
reconciliation"` to `pending_notices`. Do not claim replacement on `--full`
because no reconciliation publish runs. Add integration tests using malformed
`discovery-state.json` on `--full` and bounded scan.

### D7 — MEDIUM orchestration — guarded admission retry leaves `ResolvedCleanup` stale

**Corrects:** C062 D5; `src/main.rs:485`, `:525-537`, `:873-963`, `:1475-1525`; `architecture/13-orchestration.md`.

**Defect (B7).** `run_engine_guarded` rebuilt admitted roots and reclassification
on retry but consumed `&ResolvedCleanup` and returned only `CleanReport`, so
verbose/quiet emission used stale roots, newly omitted reclassified diagnostics
were never printed, and the empty-retry count used the old omitted count.

**Fix.** Make `ResolvedCleanup` mutable in `run_cleanup` and pass `&mut` to
`run_engine_guarded`. Add `adopt_reclassified_roots(&mut ResolvedCleanup,
ClassifiedRoots)` that computes omitted diagnostics first, collapses admitted
roots, prunes operator provenance to admitted paths, then replaces `roots`,
`omitted`, and `omitted_diagnostics` without touching unrelated fields. Call it
before the empty-admitted check and retry. The empty branch reports the updated
omitted diagnostic count. In `run_cleanup`, snapshot initially emitted omission
diagnostics and after the progress bar clears emit diagnostics that are new or
changed (not in the snapshot), escaped and outside log format, before
`emit_cleanup_result`. Add a unit test for `adopt_reclassified_roots` with an
operator root that becomes unavailable, keeping
`automatic_retry_preserves_operator_provenance` green.

### D8 — LOW CLI — boolean duplicate flags use value-conflict wording

**Corrects:** C061/C062; `src/cli.rs:520-528`, `:709-716`, `:743-760`; `architecture/02-cli.md`.

**Defect (B8).** Duplicate `--full` and `--cargo-preview` called
`duplicate_override`, whose message says the two values are ambiguous even
though boolean flags carry no values.

**Fix.** Add `duplicate_flag(flag)` with `"{flag} was given at the root and on
`clean`. Give it at one level only."` and use it for `--full` and
`--cargo-preview`. Keep value wording for `ROOT`, `merge_one`, and `merge_many`.
Add CLI unit/integration assertions that duplicate boolean messages omit "two
values" and remain usage errors (exit 2).

### D9 — LOW tooling — doc-generator error text omits the required feature flag

**Corrects:** `xtask/src/main.rs:3`, `:72`, `:279`; `Cargo.toml:45-48`.

**Defect (B9).** Both hint strings said `cargo run --quiet --bin generate-docs`,
which exits 101 because the binary has `required-features = ["dev-tools"]`.

**Fix.** Change both strings and their test assertion to
`cargo run --quiet --features dev-tools --bin generate-docs`.

### D10 — MEDIUM guard — release-contract toolchain checks can be satisfied by unrelated YAML

**Corrects:** C062 D1/C063 D6; `scripts/check-release-contract.py:64-127`, `:720-749`, self-tests;
`architecture/15-distribution-and-release.md`.

**Defect (B10).** `_action_toolchain_input` treated any later more-indented YAML
entry as part of an empty `with:` mapping, so a sibling `env: toolchain:` could
satisfy it. `check_release_toolchains` used raw substring checks, so comments or
unrelated env values could satisfy or violate the toolchain check.

**Fix.** Bound `_action_toolchain_input` to the contiguous `with` block. Replace
raw substring toolchain checks with parsed action-step checks: find every
`dtolnay/rust-toolchain` / `dtolnay/rust-toolchain/*` step (regular `uses` and
flow-map entries), require at least one, require every such action's toolchain
input to equal the single `release_rust` (diagnosing missing/empty/mismatch and
floating `stable`), and check comment-stripped `run` entries for floating
`+stable`/`+'stable'`. Add self-tests for empty-`with` + sibling `env`, comments,
unrelated env, matching/mismatching/floating actions, and a real floating run.
Update the workflow-action-pinning toolchain self-tests to cover the same trap.

### D11 — MEDIUM guard — installer-contract code filter hides quoted substitutions and TLS markers

**Corrects:** C062 D7/C063 D8; `scripts/check-installer-contract.py:450-473`, self-tests;
`architecture/15-distribution-and-release.md`.

**Defect (B11).** `code_only` replaced every double-quoted span with a space,
hiding `"$(sudo ...)"`, PowerShell `"$(Start-Process -Verb RunAs ...)"` and
quoted TLS flags such as `FLAGS="--insecure"`.

**Fix.** Replace the regex with a language-aware quote scanner that blanks only
literal content inside double-quoted strings while preserving POSIX
`$(...)`/backtick substitutions and PowerShell `$(...)` subexpressions
(recursively neutralizing quoted literals inside substitutions). Handle POSIX
backslash escapes and PowerShell backtick escapes/doubled quotes. Run TLS marker
checks over comment-stripped `posix_code`/`powershell_code` directly so quoted
markers are visible. Add self-tests for double-quoted `"$(sudo ...)"`, a
PowerShell `"$(Start-Process -Verb RunAs ...)"`, quoted prose `"no sudo"`
(accepted), quoted TLS markers rejected, and existing comment/control cases.

### D12 — LOW script comment — release-candidate smoke claims false filesystem isolation

**Corrects:** C063 D11; `scripts/smoke-release-candidate.py:1-21`, `:82-99`, `:183-199`; C036 D111.

**Defect (B12).** The script claimed nothing outside its temporary directory is
read or written and that `--config` keeps program state inside the temporary
directory. Bounded `scan` publishes learned discovery state through
`ProjectDirs` to the runner's standard state location, and `HOME`/`XDG_*` are
deliberately left untouched for Cargo.

**Fix.** Correct the docstrings/comments to state that `--config` isolates the
configuration file, the fixture tree is verified unchanged, bounded scan may
update the runner's standard learned-state file outside the temporary
directory, and no destructive cleanup is invoked. Do not override HOME/XDG.
Record in C036 D111 and C064.

### D13 — MEDIUM safety/script — production Cargo probes strip output environment overrides

**Corrects:** M017/M022 cleanup claims; `src/workspace.rs:65-75`, `:98-112`, `src/cleanup.rs:1395-1421`;
`architecture/07-workspace.md`, `architecture/09-cleanup.md`.

**Defect (B13).** Production `cargo_command_without_global_output_env` removed
`CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR` from every `cargo metadata`,
`cargo locate-project`, and cleanup command. Cleanup-claim code reads the
ambient environment, so `scan` reported `<workspace>/target` while Cargo
honored a custom target directory. Actual cleanup explicitly pins both variables,
but discovery probes did not.

**Fix.** Rename the production helper to `cargo_command` and stop removing both
variables in production. Update `workspace::run_cargo_probe`,
`SystemCleanupRunner::run`, and `SystemCleanupRunner::run_with_env` to use it.
Explicit env pairs passed to `run_with_env` still override ambient values.
Isolate tests from ambient output redirects:

- add `tests/common/mod.rs::cleanme_command()` constructing the built binary
  with both variables removed, and use it for integration spawns in
  `tests/cli_contract.rs` and `tests/git_worktrees.rs` (explicit `.env(...)`
  overrides remain allowed);
- add a test-only `run_cargo_probe_isolated` helper and an
  `IsolatedCargoRunner` in `src/workspace.rs` tests, replacing the four
  `SystemCargoRunner` fixtures;
- add a test-only `IsolatedSystemCleanupRunner` in `src/cleanup.rs` tests that
  removes both variables before spawning (and calls the same bounded probe
  helper for metadata), replacing the test uses of `SystemCleanupRunner`.

Add a `tests/cli_contract.rs` end-to-end test that spawns the binary with an
explicit `CARGO_TARGET_DIR` and asserts JSON `scan` reports the custom target
and cleanup honors it. Update docs that say Cargo probes strip the variables.

## Implementation notes

Implemented on 2026-12-27 against baseline `09f09c4`; all thirteen work packages
are in the working tree for one commit.

- **D1** — `boundary_admits` (`src/cleanup.rs:3704`) retains path-diagnostic
  semantics; `manifest_boundary_admits` (`src/cleanup.rs:3737`) admits ancestor
  manifests and recurses through `ExcludeRoots`; `split_unresolved_for_boundary`
  (`src/cleanup.rs:3769`) uses it. Tests
  `ancestor_manifest_is_admitted_for_anchor_and_root_selections`
  (`src/cleanup.rs:7834`) and
  `exclude_roots_admits_manifests_for_roots_and_working_directory_inner`
  (`:7868`) pin the ancestor and excluded-selection cases, with
  `out_of_anchor_poison_does_not_block_anchor` (`:7780`) still green.
- **D2** — `reconcile_full` canonicalizes the home and each resolved project
  before promotion and learning (`src/discovery_state.rs:249-279`); regression
  test `full_reconcile_canonicalizes_a_symlinked_home_before_direct_child_promotion`
  (`src/discovery_state.rs:1529`).
- **D3** — `cargo_home_with` (`src/update.rs:416`) and `default_cargo_home`
  (`src/update.rs:429`) resolve relative and platform-default Cargo homes;
  `classify_provenance_in` compares canonical executable parent and bin root
  (`src/update.rs:483-484`). Tests at `src/update.rs:2134` and `:2169` cover
  absolute/relative/platform homes and the symlinked-home provenance outcome.
- **D4** — `status_line` (`src/interactive.rs:652-700`) reserves the hint slot
  before arming and selects the full head/hint only when the filter still has
  `MIN_FILTER_WIDTH`; regression test
  `the_filter_stays_visible_at_narrow_admitted_widths_before_and_after_arming`
  (`src/interactive.rs:3003`).
- **D5** — `config path` and successful `config edit` use `escaped_path`
  (`src/main.rs:1442`, call sites `:263`, `:323`); `sanitize_path_text`
  (`src/main.rs:1415`) cuts between source characters. Tests
  `sanitize_path_text_never_splits_an_escape_token` (`src/main.rs:2988`) and
  `config_path_prints_a_long_path_without_truncation`
  (`tests/cli_contract.rs:5406`), with
  `fatal_human_error_escapes_newlines_in_the_config_path` (`:5434`).
- **D6** — `resolve_full_from_learned` (`src/main.rs:1099`) emits the
  replacing-invalid diagnostic (`:1127`); bounded scan announces replacement
  only after a successful publish (`src/main.rs:2036-2040`). CLI test
  `invalid_discovery_state_is_disclosed_and_reported_when_bounded_scan_replaces_it`
  (`tests/cli_contract.rs:5647`).
- **D7** — `run_cleanup` holds `ResolvedCleanup` mutably; `run_engine_guarded`
  (`src/main.rs:885`) adopts reclassification through `adopt_reclassified_roots`
  (`src/main.rs:965`), and late emission prints new or changed omissions outside
  log mode (`src/main.rs:540-546`). Unit test
  `adopt_reclassified_roots_updates_operator_provenance_and_diagnostics`
  (`src/main.rs:2908`); `automatic_retry_preserves_operator_provenance`
  (`:2854`) stays green.
- **D8** — `duplicate_flag` (`src/cli.rs:720`) is used for boolean duplicates;
  value-bearing overrides keep the value wording. Unit test
  `duplicate_boolean_flags_do_not_claim_a_value_conflict` (`src/cli.rs:1905`).
- **D9** — both hints and the test assertion name `--features dev-tools`
  (`xtask/src/main.rs:3`, `:72`, `:279`).
- **D10** — `_action_toolchain_input` bounds the contiguous `with` block
  (`scripts/check-release-contract.py:743`), `check_release_toolchains`
  (`:64`) parses action steps and comment-stripped `run` commands, and
  `_rust_toolchain_actions` (`:782`) handles flow maps; self-tests cover the
  sibling-`env`, comment, mismatch, floating-action and floating-run traps.
- **D11** — `_code_only_posix` and `_code_only_powershell`
  (`scripts/check-installer-contract.py:337`, `:432`) preserve quoted
  substitutions while blanking literal content; TLS markers run on
  comment-stripped code; self-tests cover quoted privilege and TLS cases.
- **D12** — smoke-script comments (`scripts/smoke-release-candidate.py:19-22`,
  `:94-98`, `:188-190`) state the actual isolation boundary; recorded as C036
  D111.
- **D13** — `cargo_command` (`src/workspace.rs:70`) inherits both output
  variables; production probes use `run_cargo_probe` (`:97`) and cleanup uses
  it (`src/cleanup.rs:1399`, `:1413`). Integration spawns use
  `tests/common/mod.rs::cleanme_command()` (`:19`), workspace tests use
  `IsolatedCargoRunner` (`src/workspace.rs:2916`), cleanup tests use
  `IsolatedSystemCleanupRunner` (`src/cleanup.rs:5730`); the CLI case
  `cargo_output_env_overrides_are_honored_by_probe_and_cleanup`
  (`tests/cli_contract.rs:5724`) asserts a custom target is reported and
  cleaned.

**Documentation.** All gated citations and the architecture tables were
re-derived from the final source: 114 plain-number test-table citations and 165
sweep-applied table anchors across ten deep dives were corrected, the one
skipped `discover_manifests` duplicate row was fixed manually, and adjacent
stale prose in `05-discovery`, `06-discovery-state` and `13-orchestration` was
rewritten against the source. `architecture/09-cleanup.md`'s reason-code table
now lists all 23 `CleanupReasonCode` variants and the current replacement
boundary test, and the public-surface anchors were re-pointed.
`architecture/16-interactive.md` §8 records the C042 wide-character closure,
`14-testing-and-verification.md` states 41 of 55 unix-gated tests, the
test-evidence skill census is re-derived (685 declared / 683 Linux x86_64 / 682
aarch64 host / 679 macOS x86_64 / 625 Windows), and the corpus counts are
48,644 lines / 21,277 production / 685 tests (`architecture/overview.md` §3).
Overview §10 rows 180-192 record the defects; C036 carries D111-D112; the
citation manifest was regenerated (2,540 blocks across 19 files, 12 added / 8
removed, no refusals).

## Verification

Verification ladder, run in order against the final tree and passing:

1. `cargo fmt --all -- --check` — passed.
2. `cargo clippy --all-targets --all-features -- -D warnings` — passed
   (including a `cmp_owned` cleanup at `tests/cli_contract.rs:5833`).
3. `cargo test --all-targets --all-features` — 781 tests, 0 failed: 664 lib,
   18 bin, 2 xtask, 92 `cli_contract`, 4 `end_to_end`, 1 `git_worktrees`.
4. `python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py`
   — passed.
5. `python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py`
   — passed (17 documents clean; manifest regenerated to 2,540 blocks over 19
   files).
6. `python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py`
   — passed.
7. `python3 scripts/check-source-comments.py --self-test && python3 scripts/check-source-comments.py`
   — passed.
8. `python3 scripts/check-proof-reason-codes.py --self-test && python3 scripts/check-proof-reason-codes.py`
   — passed.
9. `python3 scripts/check-published-counts.py --self-test && python3 scripts/check-published-counts.py`
   — passed.
10. `cargo run --quiet --features dev-tools --bin generate-docs -- --check`
    — passed.

Supplementary verification, all passing:
`scripts/check-release-contract.py`, `scripts/check-installer-contract.py`,
`scripts/check-staged-validation-contract.py` and
`scripts/check-post-release-smoke-contract.py` (self-test and main each),
`bash -n scripts/post-release-smoke.sh`, `packaging/tests/test_installers.py
--self-test` and suite (56 passed, 0 failed, 0 skipped),
`cargo +1.89 check --locked --all-targets`, `cargo +1.89 test --locked
--all-targets` (779 tests, 0 failed), cell-targeted table sweep (33 tables, 0
changes, 0 problems), plain test-table validator (184 rows, 0 problems), and
`git diff --check`.

Not verified on this host: execution of `packaging/install.ps1` under Windows
PowerShell 5.1, hosted Windows/macOS/Linux lanes, non-host platform test counts,
and a Windows cross-compile. The plan stays open until a published release
carries it.
