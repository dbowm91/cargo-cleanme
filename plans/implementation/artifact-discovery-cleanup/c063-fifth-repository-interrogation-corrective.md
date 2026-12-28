# C063 — Fifth Repository Interrogation Corrective

Status: **closing** (implemented 2026-12-27; open until a published release carries it)

Date: 2026-12-27.

Repository baseline: `main` at `53855d5` (C062 committed; 0.2.18 published).

Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.

Corrects: the ADR 010 / M022 finite output-claim reader
(`architecture/09-cleanup.md`), including a regression introduced by C062 D3;
the release-contract YAML-subset guard from C062 D8 and installer-contract
Core-only variable guard from C062 D2
(`architecture/15-distribution-and-release.md`); the staged-release tag
resolution from C062 D9; the CLI cleanup-flag rejection message from C061 and
C062 D10 (`src/cli.rs`); and documentation/message residuals recorded in C036.
C062 is not edited; this plan corrects forward.

Original closure records:
`plans/closure/artifact-discovery-cleanup/m022-status.md`,
`c036-status.md`; `plans/closure/distribution-release-update/m011b-status.md`.
None of those records is edited. The documentation/message defects are
recorded as new row D110 in C036 (its stated home for a newly found
documentation defect) and also listed here so this plan's defect set is
complete.

Related: `architecture/overview.md` §10 findings 1–168; ADR 001 (build output is
rebuildable; ownership proof), ADR 007 (scoped proof boundary), ADR 009
(working directory joins the maintenance scope), ADR 010 (bounded output
claims); M022; C062; `architecture/09-cleanup.md`,
`architecture/14-testing-and-verification.md`,
`architecture/15-distribution-and-release.md`.

## Objective

Fix eleven defects found by the fifth full-repository interrogation of the tree
after C062. Three HIGH safety defects remain in the finite output-claim reader:
a broken `.cargo/config` symlink skips `config.toml` (a C062 D3 regression),
`CARGO_BUILD_TARGET_DIR` is ignored when any config sets `build.target-dir`,
and a top-level `include` key is unaccounted across Cargo 1.89 and current
stable. Two MEDIUM safety defects resolve relative `CARGO_HOME` and relative
environment output paths against the wrong base. A MEDIUM gate defect makes
the release-contract YAML parser mishandle multi-line flow mappings in both
directions. Five LOW defects cover an invalid CLI hint, two misshapen guard
predicates, a staged-release tag resolved outside the checkout, a fail-closed
parent predicate documented but not implemented, and a smoke-script comment
that promises a report file never written. The defects are D1–D11; each
corresponds one-to-one with B1–B11 in the working `bugs.md` (deleted after this
plan was written, per the interrogation procedure).

## Non-goals

- **Not** a change to the cleanup mechanism. Deletion stays `cargo clean`,
  never direct filesystem removal.
- **Not** a change to the JSON envelope schema (`schema_version` stays 1), the
  three-exit-code contract, or the canonical `cargo cleanme` invocation.
- **Not** a re-report of the 168 findings in `architecture/overview.md` §10 or
  the open registry items (C033, C034, C036, C041, C048, C053, C054, C056,
  C057, C058, C059, C060, C061, C062); C036 gains one new row for newly
  verified message/doc defects only.
- **Not** the C035 branch, any closed plan, or any closed closure record.
- **Not** a publication. The corrective stays closing/open until a published
  release carries it.
- **Not** a new `scripts/` file: the count stays at 20; guard work edits
  existing checkers and their self-tests.
- **Not** a new reason code, CLI flag, configuration key, or JSON field.

## Defects, why verification missed them, and regression evidence

### D1 — HIGH safety — broken `.cargo/config` symlink skips `config.toml` (C062 D3 regression)

**Corrects:** C062 D3; `src/cleanup.rs:274-380`; `architecture/09-cleanup.md`.

**Defect (B1).** `consider_directory` chose legacy `.cargo/config` when
`symlink_metadata` succeeded, treating a broken symlink as present. The
subsequent `read_to_string` returned `NotFound`, which `consider` treated as
success, so `.cargo/config.toml` in the same directory was never read. Cargo
1.100.1 and 1.89.0 both treat a broken `config` symlink as absent and read
`config.toml` (empirically verified). The resulting finite conventional claim
can miss a redirect and release a healthy unit whose output is shared.

**Fix.** Select legacy `config` only when `fs::metadata` (following symlinks)
succeeds; fall back to `config.toml` on `NotFound`; treat any other metadata
error as unbounded. Use the same selection for both the workspace ancestry and
the Cargo home config. Once a file is selected, any read or parse failure
(including a racing `NotFound`) returns `None`/unbounded rather than being
silently ignored. Add a `#[cfg(unix)]` assertion in `output_claim_probe` with a
broken `.cargo/config` symlink and a `config.toml` redirect onto the healthy
target; it must hold the healthy unit.

### D2 — HIGH safety — `CARGO_BUILD_TARGET_DIR` is ignored when config sets `target-dir`

**Corrects:** M022/ADR 010 item 5; `src/cleanup.rs:339-348`;
`architecture/09-cleanup.md`.

**Defect (B2).** `CARGO_BUILD_TARGET_DIR` was applied only when
`target.is_none()`. Any config `build.target-dir` therefore suppressed the
environment override, although Cargo gives `CARGO_BUILD_TARGET_DIR` precedence
over config and `CARGO_TARGET_DIR` precedence over both (confirmed on Cargo
1.100.1 and 1.89.0).

**Fix.** Resolve target precedence explicitly as
`CARGO_TARGET_DIR` → `CARGO_BUILD_TARGET_DIR` → config `build.target-dir` →
`<workspace_root>/target`. Keep the existing fail-closed handling of
non-UTF-8 and empty env values. Add an assertion in `output_claim_probe` where
config points at the broken target while `CARGO_BUILD_TARGET_DIR` names the
healthy target; the healthy unit must be held. Add a precedence assertion that
`CARGO_TARGET_DIR` wins over both.

### D3 — HIGH safety — top-level config `include` is unaccounted

**Corrects:** M022/ADR 010 item 6 and M022 Verification; `src/cleanup.rs:277-302`;
`architecture/09-cleanup.md`.

**Defect (B3).** The TOML reader ignored a top-level `include` key. Cargo
1.100.1 honors `include` and resolved an included `build.target-dir`; Cargo
1.89.0 ignores it. M022 requires that when the two disagree on a config source
the claim be unbounded on both until the reader accounts for the wider set; the
claim was finite and could miss the redirect.

**Fix.** If the selected config file has a top-level `include` key, return
unbounded (`None`) so the boundary blocks until the reader follows includes.
Add an assertion in `output_claim_probe` with an `include`-only config whose
included file redirects to the healthy target; the boundary must block
(`OwnershipUnproven`) with zero spawns.

### D4 — MEDIUM safety — relative `CARGO_HOME` silently skips the Cargo home config

**Corrects:** M022/ADR 010 item 5/6; `src/cleanup.rs:323-327`;
`src/discovery.rs:151-161`; `architecture/09-cleanup.md`.

**Defect (B4).** `effective_cargo_home()` returns `None` for a non-absolute
`CARGO_HOME`, and `finite_output_directories` skipped the home config when it
was `None`. Both Cargo 1.100.1 and 1.89.0 honor a relative `CARGO_HOME` and read
its config, so the claim could miss the redirect.

**Fix.** In the claim reader, treat a set-but-empty or non-absolute
`CARGO_HOME` as an unaccounted source and return `None`/unbounded (ADR 010
item 6). Keep `effective_cargo_home()` for an unset `CARGO_HOME`. Add an
assertion in `output_claim_probe` setting a relative `CARGO_HOME`; the boundary
must block with zero spawns.

### D5 — MEDIUM safety — relative env output paths resolve against tool CWD, not spawn CWD

**Corrects:** M022/ADR 010 item 5; `src/cleanup.rs:328-338`;
`architecture/09-cleanup.md`.

**Defect (B5).** `from_env` used `std::env::current_dir()` as the base for
relative values. Cleanup spawns Cargo with cwd `proof.workspace_root`, and
Cargo resolves relative env paths against its child cwd, so the claim could
name the wrong directory.

**Fix.** Make an env base a directory resolved as itself, and use
`workspace_root` for `CARGO_TARGET_DIR`, `CARGO_BUILD_TARGET_DIR`, and
`CARGO_BUILD_BUILD_DIR`. Config-file bases remain the parent of the containing
directory and fail closed when there is no parent (D10). Add an assertion in
`output_claim_probe` with the process cwd set to the base, a nested unresolved
workspace, and `CARGO_TARGET_DIR=../healthy/target`; the healthy unit must be
held. Restore cwd and environment after the call.

### D6 — MEDIUM guard — release-contract parser mishandles multi-line flow mappings

**Corrects:** C062 D8; `scripts/check-release-contract.py`;
`architecture/15-distribution-and-release.md`; `architecture/overview.md:1012`.

**Defect (B6).** `_structure_entries` never folded continuation lines of a flow
collection. Valid YAML multi-line flow mappings for top-level permissions, a
job header, or `with.toolchain` were parsed as a bare `"{"`: write grants
passed read-only checks, job-level writers were missed, and a valid toolchain
input false-redded. Self-tests covered only single-line flow forms.

**Fix.** Fold continuation lines of a flow collection inside
`_structure_entries`, preserving the first line's number and comment-splitting
each line outside quotes, until the braces/brackets balance; reparse the
combined entry. Add self-test cases for: a multi-line flow top-level
`contents: write` rejected, a multi-line flow job header with
`permissions: { contents: write }` detected as a job writer, a multi-line flow
`with.toolchain` accepted, and a multi-line flow top-level `contents: write`
accepted when `allow_write=True`.

### D7 — LOW CLI — the `config` rejection hint names an invocation that is itself a usage error

**Corrects:** C062 D10; `src/cli.rs:654-658`; `tests/cli_contract.rs`;
C036 D110.

**Defect (B7).** With a cleanup flag and `config`, the message ended "or run
`config` on its own." but `config` requires `path`, `show`, or `edit`, so
`cargo cleanme config` is a clap usage error. The contract tests asserted only
exit 2 and empty stdout, never the wording.

**Fix.** For `config`, name the valid action spellings (`config path`,
`config show`, `config edit`) without cleanup flags; keep `scan` and `update`
as "on its own". Add a CLI contract assertion that the `config` diagnostic
names an action and does not tell the operator to run bare `config`.

### D8 — LOW guard — installer contract Core-only variable check is case-sensitive and brace-blind

**Corrects:** C062 D2; `scripts/check-installer-contract.py:418-423`;
`architecture/overview.md:1006`.

**Defect (B8).** PowerShell variable names are case-insensitive and
`${IsWindows}` is equivalent to `$IsWindows`; the regex matched only the
canonical spelling, so `$iswindows` and `${IsWindows}` bypassed the guard.

**Fix.** Match case-insensitively with an optional brace form:
`(?i)\$\{?<name>\b\}?`, anchored on the variable-name boundary. Add self-test
mutations for `$iswindows`, `${IsWindows}`, and `${iswindows}`.

### D9 — LOW script — staged-release validation resolves tags in the caller's cwd

**Corrects:** C062 D9; `scripts/validate-staged-release.py:80-87`;
`scripts/check-staged-validation-contract.py`.

**Defect (B9).** `resolve_tag` ran `git rev-list -n 1 <tag>` without `cwd=ROOT`,
while all other paths are rooted at the script's checkout. From `/tmp`,
`resolve_tag("v0.2.18")` returned `None`; since C062 D9 this is a hard failure,
and from another repository carrying the same tag name it binds the wrong
commit.

**Fix.** Pass `cwd=ROOT` to the `git rev-list` call. Extend the
staged-validation contract self-test to monkeypatch `subprocess.run` and assert
`resolve_tag` supplies `cwd=validator.ROOT`.

### D10 — LOW code/doc mismatch — fail-closed parent predicate documented but not implemented

**Corrects:** C062 D4; `src/cleanup.rs:358-363`;
`architecture/overview.md:1008`.

**Defect (B10).** `resolve` used `containing.parent().unwrap_or(containing)`,
so a config file at a directory with no parent fell back to that directory
instead of failing closed; the overview row and C062 plan state
`file.parent()?.parent()?` with fail-closed `None`.

**Fix.** Compute the config base as `file.parent()?.parent()?` and fail closed
when absent (part of the D5 refactor that stores base directories directly).
No documentation change is needed once the code matches the recorded contract.

### D11 — LOW script comment — smoke-release-candidate promises a failure report file never written

**Corrects:** `scripts/smoke-release-candidate.py:284-288`; C036 D110.

**Defect (B11).** The `SmokeFailure` handler comment claimed a report is written
next to the candidate as well as to stderr, but only stderr is written; the
script's docstring also promises no writes outside its temporary directory.

**Fix.** Correct the comment to state that the failure is reported on stderr and
nothing is written beside the candidate, preserving the no-external-writes
invariant.

## Implementation notes

Implemented on 2026-12-27 against baseline `53855d5`. The defect sections above
cite the baseline tree; the final anchors are:

- **D1-D5, D10 (`src/cleanup.rs`):** `finite_output_directories` `:274-400`,
  selected-config read/parse `:278-283`, top-level `include` `:284-289`, config
  base `:293-296`, metadata-following config selection `:315-333`, explicit
  non-absolute `CARGO_HOME` `:341-358`, environment base `:359-369`, precedence
  `:370-374`, path resolution `:379-390`, `classify_output_claims` `:405-441`,
  fingerprint comparison `:3041-3042`, and claim-hit skip `:3051-3062`. The
  `output_claim_probe` assertions start at `:14303`; broken symlink
  `:14531-14549`, `CARGO_BUILD_TARGET_DIR` and precedence `:14562-14628`,
  top-level `include` `:14640-14667`, relative `CARGO_HOME` `:14673-14696`, and
  spawn-cwd relative paths `:14702-14726`.
- **D6 (`scripts/check-release-contract.py`):** `_flow_state`,
  `_entry_starts_flow`, and the folding loop in `_structure_entries` at
  `:406-473`; self-tests cover multi-line flow top-level defaults, job headers,
  toolchain inputs, and the write-allowed case.
- **D7 (`src/cli.rs`):** the `config` remedy at `:655-665`; CLI contract wording
  assertions at `tests/cli_contract.rs:5202-5211`.
- **D8 (`scripts/check-installer-contract.py`):** case-insensitive, brace-aware
  Core-only variable match at `:418-421`; self-tests at `:827-853`.
- **D9 (`scripts/validate-staged-release.py`, `scripts/check-staged-validation-contract.py`):**
  `resolve_tag` passes `cwd=ROOT` at `:80-88`; monkeypatch self-test at
  `scripts/check-staged-validation-contract.py:659-687`.
- **D11 (`scripts/smoke-release-candidate.py`):** corrected stderr-only comment
  at `:285-286`.

Record and corpus updates in the same pass: `architecture/overview.md` §10
items 169-179 and counts (48,127 lines / 21,111 production / 676 tests),
`architecture/14-testing-and-verification.md` counts and anchors,
script-anchor corrections in docs 03/14/15 and overview, the doc15
staged-validation paragraph corrected to match the four-installer docstring and
inventory, `C036` row D110, `plans/registry.md`, `CHANGELOG.md`, the
planning-and-closure skill inventory (62 correctives, C001-C034 and C036-C063),
re-derived test-table rows after the source shifts, and the regenerated
`architecture/citation-manifest.json`. The scripts count remains 20 and the
inline test count remains 676.

## Verification

Verification ladder, run in order and passing:

1. `cargo fmt --all -- --check` — passed.
2. `cargo clippy --all-targets --all-features -- -D warnings` — passed (the
   pre-existing `package.homepage` manifest warning is printed by Cargo and is
   not a denied lint).
3. `cargo test --all-targets --all-features` — passed: 657 lib, 16 bin, 2
   xtask, 89 `cli_contract`, 4 `end_to_end`, and 1 `git_worktrees` test (769
   total, 0 failed); the example target has 0 tests.
4. `python3 scripts/check-fixture-portability.py --self-test &&
   python3 scripts/check-fixture-portability.py` — passed; 41 fixture files
   clean.
5. `python3 scripts/check-doc-citations.py --self-test &&
   python3 scripts/check-doc-citations.py` — passed; 17 documents clean.
6. `python3 scripts/check-selector-qualification.py --self-test &&
   python3 scripts/check-selector-qualification.py` — passed; 9
   profile-qualified and 2 package-qualified Cargo releases agree.
7. `python3 scripts/check-source-comments.py --self-test &&
   python3 scripts/check-source-comments.py` — passed.
8. `python3 scripts/check-proof-reason-codes.py --self-test &&
   python3 scripts/check-proof-reason-codes.py` — passed.
9. `python3 scripts/check-published-counts.py --self-test &&
   python3 scripts/check-published-counts.py` — passed.
10. `cargo run --quiet --features dev-tools --bin generate-docs -- --check` —
    passed; 13 generated artifacts match the clap model.

Supplementary verification run on the final tree:

- `scripts/check-release-contract.py --self-test` and the main check passed (5
  contracted targets, 11 release assets).
- `scripts/check-installer-contract.py --self-test` and the main check passed
  (5 contracted targets reachable, 1 Cargo-only family); the new case variants
  are rejected for the intended diagnostic.
- `scripts/check-staged-validation-contract.py --self-test` and the main check
  passed, including the `resolve_tag` `cwd=ROOT` assertion.
- `scripts/check-post-release-smoke-contract.py --self-test` and the main check
  passed; `bash -n scripts/post-release-smoke.sh` passed.
- `packaging/tests/test_installers.py --self-test` and the main fixture suite
  passed: 56 passed, 0 failed, 0 skipped on this POSIX host (the PowerShell
  block is skipped here and remains a hosted-Windows responsibility).
- `cargo test --lib --bins -- --list | grep -c ': test$'` reported 673 on the
  aarch64 Linux host.
- `python3 /tmp/validate_tables_final.py` checked 180 test-table rows with 0
  problems; `git diff --check` passed.
- `cargo +1.89 check --locked --all-targets` passed.
- `cargo +1.89 test --locked --all-targets` passed: 657 lib, 16 bin, 89
  `cli_contract`, 4 `end_to_end`, and 1 `git_worktrees` test (767 total, 0
  failed).

Not verified on this host: execution of `packaging/install.ps1` under Windows
PowerShell 5.1 (no `pwsh`/Windows host), the hosted Windows/macOS/Linux lanes,
execution of the non-host platform test counts (674 Linux x86_64, 670 macOS,
618 Windows msvc are derived), and a fresh Windows cross-compile of the test
binaries. The plan stays open until a published release carries it.

