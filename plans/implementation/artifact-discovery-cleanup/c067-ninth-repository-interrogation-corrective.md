# C067 — Ninth Repository Interrogation Corrective

Status: **closing** (implemented 2027-01-02; open until a published release carries it)

Date: 2027-01-02.

Repository baseline: `main` at `50b2147` (C066 committed; 0.2.18 published).

Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.

Corrects: the package-directory ownership guard and root collapse
(`src/workspace.rs`, `src/cleanup.rs`, `src/traverse.rs`), the human
empty-report predicate (`src/main.rs`), escape-bounded policy diagnostics
(`src/policy.rs`, `src/report.rs`), literal config path canonicalization
(`src/config.rs`), updater remediation quoting (`src/update.rs`), the
PowerShell installer's redirect diagnostic (`packaging/install.ps1`), and the
installer test's PATH-guidance assertion
(`packaging/tests/test_installers.py`). The documentation drift corrections
are recorded as new rows D119-D121 in C036 and also listed here. C059-C066 are
not edited; this plan corrects forward.

Related: `architecture/overview.md` §10 findings 1-225; ADR 001, ADR 007,
ADR 009; C036, C044, C055-C066; `architecture/01-domain-and-errors.md`,
`architecture/03-config-and-editor.md`, `architecture/07-workspace.md`,
`architecture/08-traverse.md`, `architecture/09-cleanup.md`,
`architecture/10-reporting.md`, `architecture/12-self-update.md`,
`architecture/14-testing-and-verification.md`,
`architecture/15-distribution-and-release.md`.

## Objective

Fix eleven defects found by the ninth full-repository interrogation of the tree
after C066: one MEDIUM and ten LOW. The MEDIUM defect: the package-directory
safety guard misses the workspace root package and every non-owner workspace,
so a custom `build.target-dir` inside those package trees is classified
cleanable and `cargo clean` deletes checked-in files. The LOW set: root
collapse can keep an unresolved descendant beside its resolved ancestor; the
human empty-report predicate ignores `unproven_roots`; the policy omission
examples can truncate inside an escape token; a literal `scan.unignore` path
ending in a backslash is never canonicalized on Unix; the Windows remediation
path leaves a trailing backslash unescaped before the closing quote; the
PowerShell installer's post-redirect refusal is swallowed by its transport
catch and reported as HTTP 0; the unset-HOME installer case omits the
PATH-guidance assertion C066 D7 promised; `architecture/09-cleanup.md`
publishes pre-C066 counts; `architecture/14-testing-and-verification.md`
carries shifted `test_installers.py` script-line anchors; and
`architecture/01-domain-and-errors.md` points `CleanReport` and the
version-to-capability derivation at wrong lines (a concrete D50 residual). The
defects are D1-D11, matching B1-B11 in the working `bugs.md` (deleted after
this plan was written, per the interrogation procedure).

## Non-goals

- **Not** a change to the cleanup mechanism. Deletion stays `cargo clean`,
  never direct filesystem removal.
- **Not** a change to the JSON envelope schema (`schema_version` stays 1), the
  three-exit-code contract, or the canonical `cargo cleanme` invocation.
- **Not** a CLI flag, config key, JSON field, or reason code.
- **Not** a re-report of the 225 findings in `architecture/overview.md` §10 or
  the open registry items; C036 gains new rows for newly verified
  documentation/message defects only.
- **Not** the C035 branch, any closed plan, or any closed closure record.
- **Not** a publication. The corrective stays closing/open until a published
  release carries it.
- **Not** a new `scripts/` file: the count stays at 20; guard work edits
  existing checkers and their self-tests.
- **Not** a new dependency: no new crate, no Cargo.lock change.
- One additive library function is introduced (`report::bounded_escaped_text`)
  to collapse three copies of the same escape-and-bound rule; no existing
  public signature changes.

## Defects, why verification missed them, and regression evidence

### D1 — MEDIUM safety — package-directory guard misses the workspace root package and non-owner workspaces

**Corrects:** the package-directory ownership invariant;
`src/workspace.rs:1660-1718`, `:2015-2019`, `:2051-2072`;
`src/cleanup.rs:5166-5184`; `architecture/07-workspace.md:656-711`,
`architecture/09-cleanup.md:641-664`.

**Defect (B1).** `nested_package_overlap` checks only the group's owners and
stops walking at `workspace_root` before testing it. A custom
`build.target-dir` inside the workspace root package (`C/assets`) or inside
another resolved workspace's package tree (`B/assets`) is classified
`PrivateBounded`/`ExternalUnproven` and cleaned; checked-in files under the
directory are deleted. Reproduced against the checked-out binary: `keep.txt`
under `B/assets` and under `C/assets` disappeared with exit 0 and zero
diagnostics.

**Fix.** Make the rule consult every resolved workspace, as the source-overlap
check already does, and walk each covering root's ancestors up to and including
that workspace's root. Exempt a covering root that is the owned conventional
`<package>/target` of any resolved workspace (including `<workspace_root>/target`
for a virtual workspace), so ordinary targets, member targets, refused nested
targets and a nested workspace's own target stay cleanable. Precompute the
conventional-target roots once per scan in `build_groups` (like
`source_tree_dirs`) and pass them to `classify_group`; mirror the same check
in `final_cleanup_proof_roots` against the whole fresh universe. Add tests for
`<root>/assets` (own root package) and `<other-workspace>/assets` asserting
`Uncertain`, `nested_source_overlap`, and that `covering_is_authorized` is
false, plus a direct helper test. Re-run the existing conventional-target and
nested-workspace tests unchanged.

### D2 — LOW collapse — spelling sort with identity containment keeps an unresolved descendant

**Corrects:** `src/traverse.rs:239-258`; `architecture/08-traverse.md` where
the shared collapse is described.

**Defect (B2).** `collapse_resolved_protecting` sorts and dedups by
`spelling`, then drops a root only when its `identity` starts with an
already-kept root's identity. An unresolved descendant spelled through a
symlinked prefix can sort before its resolved ancestor and survive beside it.

**Fix.** Order by `(identity, spelling)` before the containment loop (keeping
`dedup_by` on spelling) so every ancestor identity precedes its descendants.
Add a Unix test with a symlinked prefix and an unresolved descendant asserting
the resolved ancestor alone survives, and a control asserting disjoint roots
both survive.

### D3 — LOW reporting — `report_has_nothing_to_report` ignores `unproven_roots`

**Corrects:** `src/main.rs:1747-1761`, `:2808-2859`;
`architecture/10-reporting.md` / `architecture/13-orchestration.md` wherever
the empty-report sentence is specified.

**Defect (B3).** `CleanReport::unproven_roots` is set before the predicate and
`cleanup_exit_code` returns 1 when it is non-empty, but the predicate never
tests it, so the human surface can print `Nothing to clean.` while exiting 1.
JSON and log already disclose the field (overview row 115).

**Fix.** Add `&& report.unproven_roots.is_empty()` to the predicate and a case
beside `a_report_that_says_anything_is_not_the_empty_case` that sets one
`UnprovenRoot` and asserts the report is not the empty case.

### D4 — LOW reporting — policy omission examples can truncate inside an escape token

**Corrects:** `src/policy.rs:196-204`; duplicate bound logic at
`src/cleanup.rs:968-989` and `src/main.rs:1501-1523`;
`architecture/09-cleanup.md`, `architecture/10-reporting.md`,
`architecture/02-cli.md`.

**Defect (B4).** `escape_path_text(...).chars().take(200)` cuts after escaping
and can leave a dangling `\u{20`. C064 D5 and C066 D3 fixed the same class at
the other two sites.

**Fix.** Add one shared `pub fn bounded_escaped_text(text: &str, max_chars:
usize) -> String` in `src/report.rs`: escape first, then walk source
characters accumulating escaped widths so the bound never splits a token.
Route `policy.rs`, `cleanup.rs`'s `bounded_escaped_field` (now a delegate) and
`main.rs`'s `sanitize_path_text` through it. Add a report unit test for the
boundary, a policy test with U+202E straddling the 200-character mark asserting
no half-escape, and keep the existing `sanitize_path_text` boundary test green.
Document the additive helper in `architecture/10-reporting.md`.

### D5 — LOW config — literal `scan.unignore` path ending in a backslash is never canonicalized on Unix

**Corrects:** `src/config.rs:286-288`, `:305-327`;
`architecture/03-config-and-editor.md:163-242`.

**Defect (B5).** `canonical_literal_path` refuses a trailing backslash via
`dangling_trailing_escape` (true on Unix because `\\` is not a separator)
and trims `\\` as a separator. `scan.unignore` is a literal path, never a
glob, and on Unix a trailing `\\` is an ordinary filename character; the
literal path is therefore left uncanonicalized and fails to match canonical
walked paths.

**Fix.** In `canonical_literal_path`, drop the glob-escape refusal and trim
only platform separators (`std::path::is_separator`); leave the glob prefix
path's escape handling unchanged. Add a Unix test creating a directory whose
name ends in `\\` behind a symlinked prefix and assert the loaded
`scan.unignore` equals the canonical path. Update the config deep dive's
dangling-escape paragraph to scope the refusal to globs.

### D6 — LOW updater (Windows) — Windows `shell_quoted_path` leaves a trailing backslash before the closing quote unescaped

**Corrects:** `src/update.rs:174-203`; `architecture/12-self-update.md:57`,
the remediation-quoting paragraph.

**Defect (B6).** The Windows branch returns `format!("\"{text}\")` without
doubling a trailing run of backslashes. Under Windows argv parsing a
backslash before the closing quote escapes it, so a quoted UNC share root
ending in `\\` reaches `cargo` with a trailing quote in the path.

**Fix.** Extract the transformation into a pure `fn windows_quoted_path(text:
&str) -> String` that doubles the trailing backslash run before the closing
quote (kept available on non-Windows for its unit test), and call it from the
`#[cfg(windows)]` branch. Add a platform-independent unit test for
`my tools`, `\\\\server\\My Share\\` and a path with no trailing
backslash; keep `remediation_quotes_a_root_path_containing_whitespace` green.
The Windows runtime branch remains unexecuted on this Linux host.

### D7 — LOW installer (Windows) — `install.ps1` post-redirect refusal is swallowed by the transport catch

**Corrects:** `packaging/install.ps1:145-176`;
`architecture/15-distribution-and-release.md` §3.1a TLS/transport text.

**Defect (B7).** The post-redirect scheme check calls `Stop-Install` inside
`Get-RemoteFile`'s `try`; `Stop-Install`'s `Write-Error` is a terminating
error under `$ErrorActionPreference = 'Stop'`, caught by `catch { return 0 }`,
so callers report `HTTP 0` and the redirect message is lost. Fail-closed but
diagnostically wrong.

**Fix.** Restructure `Get-RemoteFile` so the transport `try/catch/finally`
records failure in a flag and returns 0 only for transport errors, while a
rejected redirect URI is recorded in a variable and passed to `Stop-Install`
after the `finally` block (still before reading the body). The existing
static guard keeps requiring the `RequestMessage.RequestUri` check; extend
its self-test only if the checker's structural requirement changes. PowerShell
runtime remains unexecuted on this host (no `pwsh`/`dotnet`); label
unverified.

### D8 — LOW test evidence — `case_home_unset_does_not_abort` omits the PATH-guidance assertion

**Corrects:** `packaging/tests/test_installers.py:2052-2064`; C066 D7's
promise at `plans/implementation/artifact-discovery-cleanup/c066-eighth-repository-interrogation-corrective.md:203-205`.

**Defect (B8).** The case asserts exit status, absence of `unbound
variable` and destination existence, but not the PATH guidance the installer
actually prints, so a regression suppressing the guidance stays green.

**Fix.** Add a failure branch requiring `is not on your PATH` and
`export PATH="` in the combined output before recording success. Verify the
case passes with the current installer and fails against a temporary variant
that suppresses the guidance (restored afterwards).

### D9 — LOW documentation — `architecture/09-cleanup.md` publishes pre-C066 counts

**Corrects:** `architecture/09-cleanup.md:5-6`, `:1358-1362`.
**C036 D119.**

**Defect (B9).** The deep dive still reports 15,531 lines / 5,824 production /
166 tests and test module at `:5830`, while `src/cleanup.rs` is 15,646 lines
and 169 tests after C066.

**Fix.** Re-derive the final `src/cleanup.rs` total, production, test count,
test-module range, `#[cfg(test)]`/module lines and the `runtime_clean_capabilities`
helper span after all source edits, and update the header and §10 numbers (and
the percentage) to match `architecture/overview.md` and
`architecture/14-testing-and-verification.md`.

### D10 — LOW documentation — stale `test_installers.py` script-line anchors in `architecture/14-testing-and-verification.md`

**Corrects:** `architecture/14-testing-and-verification.md:881`, `:1171`.
**C036 D120.**

**Defect (B10).** C066 inserted cases above `self_test()` and its success
message without re-deriving the two `script line N` anchors (2034/2157).

**Fix.** After D8's edit, re-derive and update both anchors (or name the
symbol without a line); record the new values in the verification notes.

### D11 — LOW documentation — `architecture/01-domain-and-errors.md` wrong `CleanReport` / capability-derivation pointers

**Corrects:** `architecture/01-domain-and-errors.md:34-36`.
**C036 D121.**

**Defect (B11).** The paragraph cites `cleanup.rs:461` for `CleanReport` and
`workspace.rs:249-278` for version-to-capability derivation; the current lines
are `src/cleanup.rs:894` and `src/workspace.rs:286-305`. Pre-existing and a
concrete instance of overview row 64 / C036 D50's open residual; fixed now.

**Fix.** Update the two pointers to `cleanup.rs:894` and
`workspace.rs:286-305` (verify after edits), and note in C036 D121 that this
does not discharge D50's gate gap.

## Implementation notes

Implemented on 2027-01-02 against `main` at `50b2147`. All eleven work
packages landed with regression tests or guard self-tests; no new CLI flag,
config key, JSON field, reason code, dependency, or script file was added.

- **D1** (`src/workspace.rs`, `src/cleanup.rs`):
  `conventional_target_roots` collects every resolved workspace's owned package
  roots plus its root; `nested_package_overlap` now takes the full workspace
  slice and the precomputed roots, walks through the workspace root, and is
  applied to all workspaces in `classify_group` and at the spawn-time re-proof.
- **D2** (`src/traverse.rs`): collapse orders by `(identity, spelling)`.
- **D3** (`src/main.rs`): the empty-report predicate includes
  `unproven_roots`.
- **D4** (`src/report.rs`, `src/policy.rs`, `src/cleanup.rs`, `src/main.rs`):
  one shared `bounded_escaped_text` helper; all three surfaces delegate.
- **D5** (`src/config.rs`): literal paths trim only platform separators and no
  longer treat a trailing backslash as a glob escape.
- **D6** (`src/update.rs`): `windows_quoted_path` doubles a trailing
  backslash run before the closing quote.
- **D7** (`packaging/install.ps1`): transport errors return 0 via a flag; a
  rejected redirect URI reaches `Stop-Install` after the `finally`.
- **D8** (`packaging/tests/test_installers.py`): the unset-HOME case asserts
  the printed PATH guidance.
- **D9-D11**: the cleanup deep dive counts, the `test_installers.py` anchors and
  the domain deep dive pointers are re-derived and recorded as C036 D119-D121.

## Verification

Run on 2027-01-02 on the aarch64 Linux host (Ubuntu 24.04, cargo 1.100.1;
MSRV lane cargo 1.89.0) against the final working tree.

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --all-targets --all-features -- -D warnings`: clean.
- `cargo test --all-targets --all-features`: 689 library + 20 binary +
  2 generate-docs + 93 `cli_contract` + 4 `end_to_end` + 1 `git_worktrees`;
  809 passed, 0 failed.
- `cargo +1.89 check --locked --all-targets` and
  `cargo +1.89 test --locked --all-targets`: clean; 809 passed, 0 failed on
  the MSRV toolchain.
- The ordinary ladder (all scripts with `--self-test` first):
  `check-fixture-portability` (41 fixtures clean),
  `check-doc-citations` (17 documents clean, after regenerating the manifest:
  2,606 cited blocks across 19 files, 69 added and 45 removed),
  `check-selector-qualification` (9 profile-qualified and 2 package-qualified
  releases agree),
  `check-source-comments` (no comment in `src/` names a plan, corrective,
  ADR, or section identifier),
  `check-proof-reason-codes` (explanation is bound to `ProofFailure::reason_code`),
  `check-published-counts` (counts match the tree),
  `generate-docs -- --check` (13 artifacts match the clap model).
- Supplementary gates: `check-release-contract.py` (5 targets, 11 assets),
  `check-installer-contract.py --self-test` and main (5 targets, 1 Cargo-only
  family), `check-staged-validation-contract.py --self-test` and main,
  `check-post-release-smoke-contract.py --self-test` and main (5 runners),
  `bash -n scripts/post-release-smoke.sh`,
  `bash scripts/qualify-cargo-selectors.sh --self-test`,
  `python3 packaging/tests/test_installers.py --self-test` and the full suite
  (58 passed, 0 failed, 0 skipped), and `git diff --check`.
- Per-module test census and test-table cross-check: 715 inline tests across
  `src/`; the eight stale `cleanup.rs` test-line cells in
  `architecture/10-reporting.md` were re-derived (9397, 10065, 14245, 14275,
  14302, 14337, 14374, 14395) and the external table validator is clean.
- **Not executed on this host:** the `#[cfg(windows)]` branch in
  `src/update.rs` (D6) and the PowerShell `Get-RemoteFile` redirect path in
  `packaging/install.ps1` (D7) have no Windows PowerShell on the Linux host;
  the hosted Windows/macOS lanes have not been re-run for this tree, so their
  derived counts (649 and 706) and the Linux x86_64 lane (710) remain derived
  rather than executed.

C036 gains D119-D121 for the documentation residuals (D9-D11); C067 stays
open until a published release carries it.
