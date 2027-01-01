# C065 — Seventh Repository Interrogation Corrective

Status: **closing** (implemented 2027-01-01; open until a published release carries it)

Date: 2027-01-01.

Repository baseline: `main` at `4f1a4a5` (C064 committed; 0.2.18 published).

Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.

Corrects: discovery filters on the cleanup path (`src/discovery.rs`,
`src/cleanup.rs`, `src/main.rs`), the cleanup proof claim refresh
(`src/cleanup.rs`), Cargo launch detection and root absolutization
(`src/cli.rs`, `tests/cli_contract.rs`), bounded learned-root reconciliation
(`src/discovery_state.rs`), the interactive status line and display width
(`src/interactive.rs`), updater Cargo-record parsing (`src/update.rs`), Unix
editor resolution (`src/editor.rs`), the guarded admission retry and output
environment snapshot (`src/main.rs`, `src/cleanup.rs`), and the selector,
staged-release and source-comment guards and release smoke
(`scripts/qualify-cargo-selectors.sh`,
`scripts/validate-staged-release.py`, `scripts/check-source-comments.py`,
`scripts/check-fixture-portability.py`,
`scripts/smoke-release-candidate.py`). C059-C064 are not edited; this plan
corrects forward.

Original closure records: none is edited. The documentation/message defects
are recorded as new rows D113-D115 in C036 (its stated home for a newly found
documentation defect) and also listed here so this plan's defect set is
complete.

Related: `architecture/overview.md` §10 findings 1-192; ADR 001, ADR 007,
ADR 009, ADR 010; C036, C055-C064; `architecture/02-cli.md`,
`architecture/04-policy-and-scope.md`, `architecture/05-discovery.md`,
`architecture/06-discovery-state.md`, `architecture/09-cleanup.md`,
`architecture/12-self-update.md`, `architecture/13-orchestration.md`,
`architecture/15-distribution-and-release.md`,
`architecture/16-interactive.md`.

## Objective

Fix nineteen defects found by the seventh full-repository interrogation of the
tree after C064. Five are safety or state-correctness defects: cleanup
never applied `scan.ignore`/`scan.unignore` and a stale unresolved finite
claimant could become active without a per-dispatch recheck; the updater's
non-string executable arrays fail open; `launched_by_cargo()` misreads any
`CARGO` environment as an external-subcommand launch; and a bounded
`scan ROOT` learns nothing when ROOT is itself a project. Five are guard or
script defects: selector qualification A3 has no failure branch, the selector
phase rebuilds swallow failures, staged-release manifest checks accept missing
size or SHA-256, the release smoke `--help` check is vacuous for the hidden
`clean` command and its argv-normalization check does not set `CARGO`, the
source-comment block scanner never closes, and the fixture-portability scanner
skips wrapped signatures. Three are low-severity correctness or reporting
defects: the status line lets a long position indicator hide the filter, the
output-environment snapshot omits `CARGO_BUILD_TARGET_DIR`, and isolation
helpers omit that same variable. The remaining defects are display-width
emoji ranges, Unix effective execute-permission checks, a second
`InvalidRoot` escaping the guarded retry, and Windows drive-relative root
resolution. The defects are D1-D19; each corresponds one-to-one with B1-B19 in
the working `bugs.md` (deleted after this plan was written, per the
interrogation procedure).

## Non-goals

- **Not** a change to the cleanup mechanism. Deletion stays `cargo clean`,
  never direct filesystem removal.
- **Not** a change to the JSON envelope schema (`schema_version` stays 1), the
  three-exit-code contract, or the canonical `cargo cleanme` invocation.
- **Not** a CLI flag, config key, JSON field, or reason code.
- **Not** a re-report of the 192 findings in `architecture/overview.md` §10 or
  the open registry items (C033, C034, C036, C041, C048, C053, C054, C057,
  C058); C036 gains new rows for newly verified message/doc defects only.
- **Not** the C035 branch, any closed plan, or any closed closure record.
- **Not** a publication. The corrective stays closing/open until a published
  release carries it.
- **Not** a new `scripts/` file: the count stays at 20; guard work edits
  existing checkers and their self-tests.
- **Not** a new dependency: the Unix effective-permission check uses
  `unsafe extern "C"` declarations for `geteuid`/`getegid` rather than
  adding `libc`.

## Defects, why verification missed them, and regression evidence

### D1 — MEDIUM safety — stale unresolved finite claimant can become active mid-run without a per-dispatch recheck

**Corrects:** M017/ADR 010 output-claim proof; `src/cleanup.rs:3040-3062`,
`:4275-4447`; `architecture/09-cleanup.md`.

**Defect (B1).** `cleanup_proof_phase` reclassified the boundary assessment's
`blocking_participants` snapshot before every spawn, but
`refresh_combined_universe` computed the fresh split and discarded its finite
claims (`let (unbounded, _) = classify_output_claims(&blocking);`). A
participant that was stale at boundary assessment and became active during the
run was never in `finite_claims`, so a claim fingerprint comparison against
the initial snapshot could not see it.

**Fix.** Return the refreshed blocking participants with the refreshed
workspaces from `refresh_combined_universe` and store them on `ProofUniverse`.
Use the fresh participants for the pre-dispatch `classify_output_claims` and
keep comparison against the initial `finite_fingerprint` and `unbounded_count`
so any claimant-set change blocks remaining units with
`OwnershipUnproven`. Add an `output_claim_probe` case where the unresolved
manifest is backdated (stale at boundary assessment) and a runner touches its
sources during the refresh metadata call, making it active before dispatch;
assert no `cargo clean` and an `OwnershipUnproven` scope block.

### D2 — MEDIUM CLI — `launched_by_cargo()` treats any `CARGO` environment as an external-subcommand launch

**Corrects:** `src/cli.rs:920-927`, the normalization contract at `:880-904`;
`tests/cli_contract.rs:391-425`; `architecture/02-cli.md`.

**Defect (B2).** `cargo run` and other Cargo-launched children also carry
`CARGO`, so `cargo-cleanme cleanme --dry-run` under `cargo run` lost the
`cleanme` positional and widened an explicit bounded root into the Routine
scope. The comment claimed a direct invocation has no `CARGO`.

**Fix.** Require `CARGO` to be set **and** no Cargo package-context variable
(`CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH`, `CARGO_PKG_NAME`) to be present;
update the doc comment to state the actual rule and why false negatives are the
safe direction. Extend the CLI integration test to model direct (no `CARGO`,
package variables removed), cargo-external (`CARGO` only), and `cargo run`
(`CARGO` plus package variables). Record the false premise as C036 D115.

### D3 — MEDIUM state — bounded `scan ROOT` learns nothing when ROOT is itself a project directory

**Corrects:** C033/C040 learned-root reconciliation; `src/discovery_state.rs:468-479`;
`architecture/06-discovery-state.md`.

**Defect (B3).** `reconcile_scoped` promotes a project to its parent when the
parent is a maintainable container, then drops the candidate when it is not
under the scan scope. For `scan ~/ws/proj`, the promoted parent is `~/ws`,
outside the scope, so no learned root is written.

**Fix.** Use the promoted parent only when it lies under the scan scope and is
not a broad root; otherwise fall back to the canonical project itself. Add a
unit test scanning a project directory itself and asserting the learned root is
the project, while the existing parent-scan test remains green.

### D4 — MEDIUM guard — selector qualification A3 has no failure branch

**Corrects:** `scripts/qualify-cargo-selectors.sh:435-439`, self-test `:72-190`;
`architecture/15-distribution-and-release.md`.

**Defect (B4).** `custom_profile_isolation` records a pass only inside an
`if` and the clean invocation ends `|| true`; a failed clean or a crossed
profile boundary records no row, and `require_claims_produced` is satisfied
by other rows.

**Fix.** Capture the clean exit status and record an explicit
`fail_assertion` on a non-zero exit or unmet preservation condition through a
testable `record_custom_profile_isolation` helper. Extend `--self-test` with
pass, command-failure, and profile-crossing cases.

### D5 — MEDIUM guard — selector qualification swallows phase rebuild failures

**Corrects:** `scripts/qualify-cargo-selectors.sh:408`, `:500`, self-test;
`architecture/15-distribution-and-release.md`.

**Defect (B5).** `ensure_built "$toolchain" "$fixture" || return 0` exits the
phase with no verdict. A failed package-phase rebuild skips every K assertion
while earlier profile rows satisfy `require_claims_produced`; a profile-phase
failure is misreported as a claims regression.

**Fix.** Add `require_phase_built toolchain fixture phase` which records a
`fail_premise` row naming the phase when `ensure_built` fails and returns
non-zero so the phase stops. Use it in `qualify_profile` and
`qualify_package`. Extend `--self-test` by stubbing `ensure_built` for one
call and asserting a `premise_failed` row plus phase stop.

### D6 — LOW guard — staged-release manifest agreement accepts missing size or SHA-256 fields

**Corrects:** `scripts/validate-staged-release.py:276-283`, docstring `:16-18`;
`architecture/15-distribution-and-release.md`.

**Defect (B6).** Missing or null `size` and missing or empty `sha256` skip the
comparison entirely, so a manifest with neither passes and prints that it
agrees.

**Fix.** Require a present integer-convertible `size` (not null) and a
present non-empty string `sha256` for every listed artifact; fail with a
clear message when either is missing or malformed. Verify by running the
script against a synthetic manifest fixture (no self-test mode exists for this
script; the six-script no-self-test inventory is unchanged).

### D7 — LOW guard — release-candidate smoke `--help` check is vacuous for `clean`

**Corrects:** `scripts/smoke-release-candidate.py:8-9`, `:130-134`;
`architecture/15-distribution-and-release.md`; C036 D113.

**Defect (B7).** `require(subcommand in result.stdout)` for `"clean"` always
matches the product name `cargo-cleanme`; `clean` is a hidden compatibility
alias and is not in the top-level command list at all.

**Fix.** Match command-list entries for `scan`, `config`, and `update` with an
anchored pattern, then run `clean --help` and require exit 0 and the
`Usage: cargo-cleanme clean` line. Correct the module docstring to say the
top-level help advertises the canonical commands and the hidden alias answers
its own help. Record in C036 D113.

### D8 — LOW guard — `check-source-comments.py` block-comment scanner never closes

**Corrects:** `scripts/check-source-comments.py:88-138`, self-test `:266-419`;
`architecture/14-testing-and-verification.md`.

**Defect (B8).** On `/*` the scanner appended `text[i:]` (the remainder of the
file) as a comment line, then consumed every later line as comment text
without ever searching for `*/` or tracking nesting. A block comment turned
all following code into comments, and identifiers on the opening line were
reported twice.

**Fix.** Rewrite `comment_lines` to scan character-wise with a block depth
count, capture only comment text per line (including nested `/* ... */`),
flush one segment per line, and resume normal string/char/line-comment scanning
after `*/`. Add self-tests for a multi-line block with an identifier on a later
line, a nested block, and a block followed by code containing a quoted
identifier (must stay clean).

### D9 — LOW guard — `check-fixture-portability.py` skips multi-line function signatures

**Corrects:** `scripts/check-fixture-portability.py:243-271`, self-test
`:376-560`; `architecture/14-testing-and-verification.md`.

**Defect (B9).** `function_blocks` skipped any `fn` line not ending in `{`, so
a rustfmt-wrapped signature produced no block and the raw-byte-name rule could
not inspect the body.

**Fix.** Locate the opening brace on the `fn` line or a later signature line
(bounded search), stop and skip a bodyless `fn ...;` declaration, then brace
match from the body's opening line. Keep the attribute back-scan. Add
self-tests with a wrapped raw-byte write fixture (flagged) and a wrapped
Linux-gated fixture (clean).

### D10 — LOW safety/reporting — output-environment snapshot omits `CARGO_BUILD_TARGET_DIR`

**Corrects:** C063 D2/C064 D13 output-environment provenance;
`src/cleanup.rs:851-880`; `architecture/09-cleanup.md`.

**Defect (B10).** `finite_output_directories` reads `CARGO_BUILD_TARGET_DIR`,
but `OutputProvenanceSnapshot` and its comparison cover only
`CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR`. A mid-run change to
`CARGO_BUILD_TARGET_DIR` does not trigger the promised scope block; spawns
stay pinned so no wrong bytes are cleaned, but the block is missed.

**Fix.** Add `cargo_build_target_dir` to the snapshot and comparison, update
the doc comment, and extend the snapshot unit test with a
`CARGO_BUILD_TARGET_DIR` move. Extend the mid-run environment probe to prove
the wired block for this variable.

### D11 — LOW tests — isolation helpers do not strip `CARGO_BUILD_TARGET_DIR`

**Corrects:** C063 D2/C064 D13 test isolation; `tests/common/mod.rs:15-45`,
`src/workspace.rs:60-130`, `src/cleanup.rs:5725-5760`,
`tests/cli_contract.rs:36-46`.

**Defect (B11).** Five helper sites removed only `CARGO_TARGET_DIR` and
`CARGO_BUILD_BUILD_DIR`, so a host exporting `CARGO_BUILD_TARGET_DIR` could
make fixtures resolve to an ambient target and, in an Execute fixture, clean
it. Three other sites already removed all three.

**Fix.** Add `.env_remove("CARGO_BUILD_TARGET_DIR")` and update the comments at
all five sites to name all three variables.

### D12 — LOW orchestration — a second `InvalidRoot` during the guarded admission retry escapes as exit 2

**Corrects:** C062 D5/C064 D7 guarded admission; `src/main.rs:878-958`;
`architecture/13-orchestration.md`.

**Defect (B12).** The retry result was returned directly, so a second
`InvalidRoot` reached `run_cleanup`'s `cleanup?` and became a fatal configuration
error instead of the typed `IncompleteDiscovery` scope block promised by the
doc comment.

**Fix.** Extract the typed empty-report builder and a retry-result mapper; wrap
a second `InvalidRoot` in the retry branch with the same
`ScopeBlockReason::IncompleteDiscovery` report, keeping other errors as-is.
Add unit tests for the mapper that distinguish a wrapped `InvalidRoot` from a
propagated `Config` error and a success.

### D13 — MEDIUM safety — `scan.ignore`/`scan.unignore` never reach cleanup discovery

**Corrects:** `docs/USAGE.md:33`, `:88`, `docs/TROUBLESHOOTING.md:52`,
`config.toml:24-28`; `src/discovery.rs:471-473`, `:1118-1168`;
`src/cleanup.rs:1959-2010`, `:2340-2360`, `:2814-2840`, `:3473-3482`,
`:4330-4360`; `src/main.rs:495`, `:831`, `:897`;
`architecture/05-discovery.md`, `architecture/09-cleanup.md`,
`architecture/13-orchestration.md`.

**Defect (B13).** Cleanup hardcoded `DiscoveryFilters::Bypassed` for every
per-root walk (initial discovery, post-proof revalidation, combined refresh,
candidate listing), and neither the guarded engine nor the listing received
filter state from `main.rs`. The documented filters therefore did nothing on
cleanup, while explicit roots including configured `scan.root` are documented
to bypass them.

**Fix.** Make `ScanScope::ExplicitRoots` honor `DiscoveryFilters` while
`ScanScope::Explicit` keeps its unconditional bypass (the cleanup-only
`ExplicitRoots` scope is never a bounded `scan ROOT`). Thread a
`DiscoveryFilters` value through `discover_and_resolve_universe`,
`revalidate_manifest_universe_after_proof`, `refresh_combined_universe` and
`ProofUniverse::refresh`, adding public `*_with_filters` variants for
`clean_with_roots_policy_selector_guarded` and `list_cleanup_candidates` while
keeping the existing public signatures delegating with `Bypassed`.
`run_cleanup` computes `Active { ignore, unignore }` from `config.scan` when
`resolved.automatic` is true (Routine without `scan.root`, Full) and
`Bypassed` otherwise (explicit `ROOT`, configured `scan.root`), passing the
same value to the engine and to interactive listing so both see one universe.
Add discovery unit tests for `ExplicitRoots` + `Active` vs `Explicit` +
`Active`, a cleanup unit test proving listing and engine filter an ignored
subtree, and a CLI contract test proving `scan.ignore` applies to bare routine
cleanup and is bypassed by explicit `ROOT` and configured `scan.root`.

### D14 — MEDIUM interactive — status line's position indicator crowds out the filter at large list sizes

**Corrects:** C041/C042/C064 D4 interactive layout; `src/interactive.rs:164-187`,
`:652-716`; `architecture/16-interactive.md`.

**Defect (B14).** The layout budgeted only `MIN_FILTER_WIDTH = 3` and the hint
slot, while `position_indicator` grows with the visible list size and its width
is subtracted from the left budget. At width 20 with a 1000-item list the full
indicator consumed the remaining cells and the filter vanished; the fallback
branch also ignored head/filter entirely.

**Fix.** Keep the armed hint slot and filter visible by compressing the
position indicator when the full `—/{total}` or `{cursor}/{total}` cannot
fit. Try full hint/head/full position, compact hint/full head/full position,
compact hint/compact head/full position, then compact hint/compact head/compact
position (`—` at cursor 0, else the cursor number). When even that is too wide
at an admitted width, keep the compact slot, compact head, `MIN_FILTER_WIDTH`,
the caret and one gap cell, then truncate the compact position to the remaining
budget. Below `MIN_SESSION_WIDTH` retain the narrow frame-fitting fallback so
width-6 frame tests still fit. Extend the narrow-width regression test with a
1000-candidate list at width 20 before and after arming (and with the cursor
moved into the list, where the compact position is multi-digit); preserve the
existing armed-hint, filter, resize-unaffected-by-arming and frame-fit tests.

### D15 — MEDIUM state — updater malformed non-string `executables` array fails open

**Corrects:** C022 updater provenance contract; `src/update.rs:746-771`;
`architecture/12-self-update.md`.

**Defect (B15).** A matching package entry whose `executables` array contains
non-string elements (for example `[1]`) was silently treated as not claiming
the binary, so `read_cargo_record` returned `DoesNotClaim`, the ancestor
`--root` loop continued, and `classify_provenance_in` hashed the binary into
`VerifiableSelfManaged` instead of `UnprovableOwnership`.

**Fix.** When inspecting a matching package's array, mark the record malformed
if any element is not a string; a valid matching string still returns
`Recorded`. If no valid match was found and a malformed element was seen,
return `Uninterpretable`. Add a test with `[1]` under an ancestor root
(`cargo_home: None`) asserting not self-managed and `UnprovableOwnership`,
plus a mixed `[1, "cargo-cleanme"]` case that still records `CargoManaged`.

### D16 — LOW interactive — `char_width` omits wide emoji and supplementary ranges

**Corrects:** C042 display width; `src/interactive.rs:1150-1185`;
`architecture/16-interactive.md:437-443`.

**Defect (B16).** The wide table omitted `U+1FA70-U+1FAFF`, `U+1F000-U+1F2FF`,
`U+1B000-U+1B2FF`, `U+16FE0-U+16FE4`, `U+17000-U+18DFF`, the regional
indicators and standalone East Asian Wide emoji symbols such as `U+231A` and
`U+2705`, so those characters counted as one cell and mis-sized the layout.

**Fix.** Add the omitted wide ranges and standalone East Asian Wide symbols
(no new dependency). Add a unit test asserting width 2 for representative
emoji, regional indicators, Tangut and symbols and width 1 for a non-wide
character. Update `architecture/16-interactive.md` if its widths/references
move.

### D17 — LOW CLI/editor — Unix editor resolution accepts owner-execute-less files

**Corrects:** `src/editor.rs:39-61`, `:87-95`, probe `:360+`;
`docs/USAGE.md:74` (editor resolution description unchanged).

**Defect (B17).** `runnable_file` tested `mode & 0o111 != 0`, accepting a file
with only an other-execute bit when the effective user owns it. The launch
then failed with EACCES instead of falling through to the next candidate.

**Fix.** On Unix compare the file's uid/gid with the effective uid/gid
(`MetadataExt` plus `unsafe extern "C"` `geteuid`/`getegid`) and require the
matching class execute bit (owner, group, else other; supplementary groups
treated as other, a safe false negative). Add a direct permission test and
extend the child probe with a `0o001` VISUAL that must fall through to EDITOR.

### D18 — LOW Windows CLI — drive-relative ROOT is absolutized then rejected

**Corrects:** `src/cli.rs:915-999`; `src/cleanup.rs:4121-4127`;
`architecture/02-cli.md`.

**Defect (B18).** `absolutize_relative` reset the output to the bare drive
prefix at `Component::Prefix`, so `D:work` stayed drive-relative;
`absolutize_root` returned it as absolute and `validate_cleanup_root` rejected
it with the generic absolute-root error.

**Fix.** Keep the base when its leading prefix equals the incoming prefix so a
same-drive `D:work` resolves lexically under the current directory; otherwise
build the drive-relative path and have `absolutize_against` (factored from
`absolutize_root`) reject a still-relative result with a typed `InvalidRoot`
whose reason explains the ambiguity and suggests an absolute spelling. Add
`#[cfg(windows)]` tests for same-drive resolution and different-drive
rejection. Not executable on this Linux host; mark unverified.

### D19 — LOW guard — release smoke's external-subcommand check does not set `CARGO` and passes unnormalized

**Corrects:** `scripts/smoke-release-candidate.py:14-16`, `:106-117`,
`:277-283`; `architecture/15-distribution-and-release.md`; C036 D114.

**Defect (B19).** The script ran `["cleanme", "--version"]` with the inherited
environment and only checked stdout shape. `--version` is handled by clap
before positional validation, so the check passes even when `CARGO` is unset
and the leading `cleanme` token is not stripped. It did not prove the
normalization its docstring claimed.

**Fix.** Set `CARGO` in a copy of the smoke environment for the external
invocation (Cargo sets it for every external subcommand), and prove
normalization with a command that distinguishes normalized from unnormalized
argv: run the candidate as `cleanme --config <app-config> config path` and
compare its output with the direct `--config <app-config> config path`
answer, asserting exit 0 and identical configured path. Keep the direct
external `--version` identity check as well. Correct the docstring and record
in C036 D114.

## Implementation notes

Implemented on 2027-01-01 against baseline `4f1a4a5`; all nineteen work packages
(D1-D19) are in the working tree for one commit. D1/D10/D13 touched
`src/cleanup.rs`, `src/discovery.rs`, `src/main.rs`; D2/D18 `src/cli.rs`; D3
`src/discovery_state.rs`; D4/D5 `scripts/qualify-cargo-selectors.sh`; D6
`scripts/validate-staged-release.py`; D7/D19 `scripts/smoke-release-candidate.py`;
D8 `scripts/check-source-comments.py`; D9 `scripts/check-fixture-portability.py`;
D11 touched the isolation helpers in `src/workspace.rs`, `src/cleanup.rs` and
`tests/common/mod.rs`; D12 `src/main.rs`; D14/D16 `src/interactive.rs`; D15
`src/update.rs`; D17 `src/editor.rs`. The corpus counts are 49,552 lines /
21,656 production / 697 tests; C036 carries D113-D115; the architecture test
tables and citations were refreshed by function and the citation manifest was
regenerated. D18 is Windows-only and could not be executed on this Linux host,
the limit the plan records.

## Verification

All gates were run in the repository's verification-ladder order on this Linux
aarch64 host (cargo 1.100.1; no ambient `CARGO`/`CARGO_TARGET_DIR`/
`CARGO_BUILD_TARGET_DIR`/`CARGO_BUILD_BUILD_DIR`):

- `cargo fmt --all -- --check` — clean.
- `cargo clippy --all-targets --all-features -- -D warnings` — clean (one
  pre-existing Cargo `package.homepage` warning, not a clippy failure).
- `cargo test --all-targets --all-features` — 792 passed: 672 lib, 20 bin, 2
  xtask, 93 cli_contract, 4 end_to_end, 1 git_worktrees.
- `check-fixture-portability.py` self-test + run — pass (41 fixture files).
- `check-doc-citations.py` self-test + run — pass (17 documents clean; manifest
  regenerated with 2,579 cited blocks).
- `check-selector-qualification.py` self-test + run — pass.
- `check-source-comments.py` self-test + run — pass.
- `check-proof-reason-codes.py` self-test + run — pass.
- `check-published-counts.py` self-test + run — pass.
- `cargo run --quiet --features dev-tools --bin generate-docs -- --check` — 13
  artifacts match.

Supplementary gates: `check-release-contract.py`, `check-installer-contract.py`,
`check-staged-validation-contract.py`, `check-post-release-smoke-contract.py`
(self-test + run each), `bash -n scripts/post-release-smoke.sh`,
`qualify-cargo-selectors.sh --self-test`, `packaging/tests/test_installers.py`
(self-test + suite: 56 passed, 0 failed, 0 skipped), `cargo +1.89 check --locked
--all-targets`, `cargo +1.89 test --locked --all-targets`, the
release-candidate smoke (`scripts/smoke-release-candidate.py target/debug/
cargo-cleanme`), table-line validation, and `git diff --check` — all pass.

**Unverified (host limits):** D18's `#[cfg(windows)]` tests were compiled but not
executed on this Linux host; Windows PowerShell 5.1, the hosted Windows/macOS
lanes, the Windows cross-compile, and non-host platform test counts remain
unexecuted and are recorded as derived, not executed.
