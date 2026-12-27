# C062 — Fourth Repository Interrogation Corrective

Status: **closing** (implemented 2026-12-27; open until a published release carries it)

Date: 2026-12-27.

Repository baseline: `main` at `008223c` (C061 committed; 0.2.18 published).

Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.

Corrects: the CI/qualification workflow toolchain contract from C060 D6 and
`architecture/15-distribution-and-release.md`; the Windows installer host
check and installer contract guard from C059 D4/C060 D4/C061 D3
(`architecture/15-distribution-and-release.md`); the output-claim config
precedence and relative-path rules from M022/ADR 010
(`architecture/09-cleanup.md`); the Maintenance retry provenance and lazy
working-directory join from ADR 009/C040
(`architecture/13-orchestration.md`); the release action/permission guard from
C061 D2 (`architecture/15-distribution-and-release.md`); the staged-release
source binding from M011B; and the documentation direction and CLI message
drift in C036 (`architecture/overview.md`, `04-policy-and-scope.md`,
`13-orchestration.md`, `AGENTS.md`, `src/cli.rs`).

Original closure records:
`plans/closure/artifact-discovery-cleanup/m022-status.md`,
`c036-status.md`; `plans/closure/distribution-release-update/m011b-status.md`;
the Maintenance working-directory decision is ADR 009/C040. None of those
records is edited; this plan corrects forward. The documentation/message
defects are recorded as new row D109 in C036 (its stated home for a newly found
documentation defect) and also listed here as D10 so this plan's defect set is
complete.

Related: `architecture/overview.md` §10 findings 159–168; ADR 001 (build output
is rebuildable; ownership proof), ADR 006 (working-directory anchored
selection), ADR 009 (working directory joins the maintenance scope), ADR 010
(bounded output claims); `architecture/09-cleanup.md`,
`architecture/13-orchestration.md`,
`architecture/14-testing-and-verification.md`,
`architecture/15-distribution-and-release.md`.

## Objective

Fix ten defects found by the fourth full-repository interrogation of the tree
after C061: five GitHub Actions steps that omit `dtolnay/rust-toolchain`'s
required `toolchain` input; a Windows PowerShell 5.1 StrictMode failure from
`$IsWindows`; reversed Cargo config precedence in the ADR 010 output claim; a
wrong relative-path base for output directories under a custom `$CARGO_HOME`;
operator provenance lost on the guarded admission retry; an eager
`cargo locate-project` spawn for a discarded working-directory join; installer
contract comment stripping bypassed by block comments, here-strings and
heredocs; a release contract permissions parser that both misses valid YAML
forms and accepts variant spellings; staged-release source-revision validation
failing open when a tag cannot be resolved; and documentation stating the
ownership reclassification direction backwards plus a cleanup-flag message
calling mutating subcommands read-only. The defects are D1–D10; each
corresponds one-to-one with B1–B10 in the working `bugs.md` (deleted after
this plan was written, per the interrogation procedure).

## Non-goals

- **Not** a change to the cleanup mechanism. Deletion stays `cargo clean`,
  never direct filesystem removal.
- **Not** a change to the JSON envelope schema (`schema_version` stays 1), the
  three-exit-code contract, or the canonical `cargo cleanme` invocation.
- **Not** a re-report of the 158 findings in `architecture/overview.md` §10 or
  the open registry items (C033, C034, C036, C041, C048, C053, C054, C056,
  C057, C058, C059, C060, C061); D10 extends C036 with newly verified drift
  only.
- **Not** the C035 branch, any closed plan, or any closed closure record.
- **Not** a publication. The corrective stays closing/open until a published
  release carries it.
- **Not** a new `scripts/` file: the count stays at 20; the guard work edits
  existing checkers and their self-tests.
- **Not** a new reason code, CLI flag, configuration key, or JSON field.

## Defects, why verification missed them, and regression evidence

### D1 — HIGH CI — five workflow steps omit `dtolnay/rust-toolchain`'s required `toolchain` input

**Corrects:** C060 D6 action pinning; `.github/workflows/ci.yml:17`, `:72`,
`:110`, `:158`; `.github/workflows/windows-update-qualification.yml:68`;
`scripts/check-release-contract.py`.

**Defect.** At the pinned SHA
`dtolnay/rust-toolchain@2c7215f132e9ebf062739d9130488b56d53c060c` the action
declares `toolchain` as required with no default and exits 1 when it is empty.
The four `ci.yml` steps and the Windows qualification step omit the input (one
has only `components:`), so the check, installer, generated-docs, benchmark
and Windows qualification jobs fail before running any project command. The
previous floating `@stable` branch supplied a default, which the SHA pin
removed.

**Why verification missed it.** The pinning guard verifies SHA format and
version comments only; it never checks action inputs. The self-tests use a
single `actions/checkout` step and never exercise `dtolnay/rust-toolchain`.

**Fix.** Add `with: toolchain: stable` to all five steps (preserving the
`@stable` behavior they had), including the step that already has
`components:`. Extend `check_workflow_action_pinning` in
`scripts/check-release-contract.py` to require a non-empty `with.toolchain`
on every `dtolnay/rust-toolchain` step, parsing the step mapping structurally
(quoted keys, block or flow `with`). Add self-test cases: missing `with`,
empty `toolchain`, block value accepted, flow value accepted.

**Regression evidence.** `scripts/check-release-contract.py --self-test`
rejects a pinned `dtolnay/rust-toolchain` step without the input and accepts
both block and flow forms; the main check passes on the corrected workflows
and would fail on any of the five before the edit.

### D2 — HIGH Windows installer — `packaging/install.ps1` fails under Windows PowerShell 5.1 on `$IsWindows`

**Corrects:** C059 D4/C060 D4/C061 D3 installer contract;
`packaging/install.ps1:47`, `:78`; `docs/INSTALLING.md:21-25`;
`scripts/check-installer-contract.py`.

**Defect.** `Set-StrictMode -Version Latest` is active when line 78 evaluates
`if (-not $IsWindows) {`. `$IsWindows` exists only in PowerShell 6+; Windows
PowerShell 5.1 raises an undefined-variable error under StrictMode, aborting
the install before any work. The documentation names the install command under
"Windows PowerShell" and the installer tests only run `pwsh`, so the 5.1 path
was never executed.

**Why verification missed it.** The host has no `pwsh` and no Windows lane;
the contract guard only checks mappings, sidecar/placement markers and
privilege/TLS markers, not script language compatibility.

**Fix.** Replace the host check with
`if ([System.Environment]::OSVersion.Platform -ne [System.PlatformID]::Win32NT) {`,
which works on Windows PowerShell 5.1 and PowerShell 6+ on all platforms. Add
a guard in `scripts/check-installer-contract.py` rejecting
`$IsWindows`/`$IsLinux`/`$IsMacOS` in `packaging/install.ps1` outside
comments, with a self-test mutation appending `if (-not $IsWindows) { exit 1 }`.

**Regression evidence.** The installer guard self-test rejects the injected
Core-only variable with an attributable diagnostic; the main check passes on
the corrected script. Execution on Windows PowerShell 5.1 remains unverified
on this host (no Windows/5.1 runtime available) and is reported as such.

### D3 — MEDIUM safety — Cargo legacy `.cargo/config` precedence is reversed in the output claim

**Corrects:** M022/ADR 010 finite output claims; `src/cleanup.rs:274-377`.

**Defect.** `finite_output_directories` loops over
`["config.toml", "config"]` at each ancestor and in `$CARGO_HOME`, taking the
first value into each slot. Cargo reads `.cargo/config` in preference to
`.cargo/config.toml` in the same directory and ignores `config.toml`
entirely when legacy `config` exists, even if legacy has no `[build]`
section. The ADR 010 claim can therefore name the wrong output directory and
release a healthy unit that shares Cargo's real output (or hold the wrong
one).

**Why verification missed it.** The ADR 010 tests exercised a single
`config.toml` redirect, an absent config, an unreadable config, a symlinked
target and a late rewrite, never the legacy-filename precedence or a
`config`-without-`[build]` case.

**Fix.** Per directory, inspect `config` with `symlink_metadata`; if it exists
(including a broken symlink), read only that file and fail closed on read or
parse failure; otherwise read `config.toml`. Apply the same choice to the
workspace ancestry and `$CARGO_HOME`. Do not merge a same-directory
`config.toml` when `config` exists. Add two assertions inside the existing
`output_claim_probe` child test: legacy `config` redirect holds the healthy
unit even when `config.toml` redirects elsewhere; legacy `config` without
`[build]` leaves `config.toml` ignored so the healthy unit is cleaned. Both
must fail against the pre-fix ordering.

**Regression evidence.** The existing child probe (which already runs with a
private `CARGO_HOME` and no placement env) exercises both precedence cases
through `execute_roots_recency`; the old code would clean the healthy unit in
both, the new code holds it in the first and cleans it in the second.

### D4 — MEDIUM safety — relative output paths in a custom `$CARGO_HOME` resolve against the wrong base

**Corrects:** M022/ADR 010 finite output claims; `src/cleanup.rs:345-361`;
`src/discovery.rs:152-160`.

**Defect.** `resolve` strips one directory only when the containing directory
is named `.cargo`; any other config directory (a custom absolute
`CARGO_HOME`) falls to `parent()`, resolving a relative `target-dir` or
`build-dir` against `$CARGO_HOME` itself. Cargo resolves relative config
paths against the parent of the directory containing the config file, so with
`CARGO_HOME=/tmp/x/cargohome` and `target-dir = "rel-out"`, Cargo uses
`/tmp/x/rel-out`. The claim misses the live output and can release a unit
that shares it.

**Why verification missed it.** `output_claim_hostile_cases` sets
`CARGO_HOME` to an empty temp directory and all config redirects in the probe
use absolute rendered paths; no test wrote a relative path in a non-`.cargo`
config directory.

**Fix.** In `resolve`, keep an env base (a directory) as itself and resolve a
config-file base against the parent of its containing directory
(`file.parent()?.parent()?`), removing the `.cargo` special case and failing
closed if there is no parent. Add an assertion inside `output_claim_probe`
using the child's private `$CARGO_HOME` parent: write
`cargohome/config.toml` with `target-dir = "rel-out"`, point the healthy
unit at `<home-of-cargo-home>/rel-out`, and require the healthy unit to be
held. The probe's parent test creates `home/cargohome` and sets
`CARGO_HOME` there so the relative target lands inside its tempdir; the old
code resolves to `cargohome/rel-out` and cleans the healthy unit.

**Regression evidence.** The extended `output_claim_hostile_cases` /
`output_claim_probe` pair exercises the custom-`$CARGO_HOME` relative path
through the real claim selector; the old resolver fails the hold assertion,
the new resolver passes.

### D5 — MEDIUM safety — guarded retry loses Operator provenance and narrows the universe

**Corrects:** ADR 009/C040 working-directory join; `src/main.rs:339-364`,
`:866-942`, `:1237-1242`, `:1365-1436`.

**Defect.** When `clean_with_roots_policy_selector_guarded` returns
`InvalidRoot` for an automatic scope, `run_engine_guarded` rebuilds the
candidate list from `resolved.roots` tagging every root `Automatic`. The
Maintenance arm's working-directory roots carry `Operator` provenance
specifically to bypass `automatic_root_is_maintainable`; on retry a
non-maintainable operator root (for example under `/tmp`) is omitted as
`NotMaintainable` (silent by design) or, if absent, mislabeled with the
automatic vocabulary. The retried universe is narrower than the admitted one,
violating ADR 009's grow-only rule; the race is wider under `-i`.

**Why verification missed it.** No test calls `run_engine_guarded`, and
`ResolvedCleanup` carried no provenance record after admission collapsed the
root list.

**Fix.** Add an internal `operator_roots: Vec<PathBuf>` field to
`ResolvedCleanup` (empty for explicit and Full/empty constructors), populated
in `admit_automatic` from the collapsed operator admits. Add a
`retry_candidates(&ResolvedCleanup)` helper used by `run_engine_guarded`
that maps roots present in `operator_roots` to `Operator` and the rest to
`Automatic`. Add a unit test that admits a non-maintainable tempdir as an
operator root, builds retry candidates, and asserts classification keeps it
admitted (an automatic classification of the same path would omit it as
`NotMaintainable`).

**Regression evidence.** The new unit test fails on the pre-fix behavior that
tags every retry root `Automatic` (the tempdir operator root is omitted) and
passes with the provenance-preserving mapping; existing policy tests already
pin Operator admission semantics.

### D6 — LOW performance — Routine maintenance eagerly spawns `cargo locate-project` for a discarded join

**Corrects:** ADR 009/C040 lazy working-directory join; `src/main.rs:1017`,
`:1213`, `:1237-1242`, `:1365-1390`.

**Defect.** `resolve_cleanup_roots` calls `working_directory_entries(runner)`
before `admit_automatic`, and that call runs
`workspace::working_directory_scope_roots` -> `enclosing_workspace_root`,
spawning `cargo locate-project --workspace` through the runner. Inside
`admit_automatic` the operator entries are used only when
`working_directory_is_unreached` is true; when the Routine roots already
reach the CWD the spawn is discarded, contradicting the same file's stated
economy for refused runs.

**Why verification missed it.** The join logic was tested through full cleanup
fixtures that do not assert the spawn count on the already-reached path, and
"working directory joins only when unreached" was checked by resulting roots,
not by whether the lookup ran.

**Fix.** Change `admit_automatic`'s `operator_entries` parameter to a lazy
`impl FnOnce() -> CleanupCandidates`, call it only inside the unreached
branch, and update the three call sites to pass closures (the Routine call
captures `runner`). Add a unit test where an admitted routine root is the
filesystem root (so it reaches any CWD) and the operator closure panics if
called, proving it is not evaluated.

**Regression evidence.** The new unit test panics on the pre-fix eager call
and passes after the closure becomes lazy; the existing cleanup/Maintenance
tests still prove the operator roots join when unreached.

### D7 — MEDIUM guard false-green — installer contract comment stripping is bypassed by block comments, here-strings and heredocs

**Corrects:** C059 D4/C060 D4/C061 D3 installer contract;
`scripts/check-installer-contract.py:125-152`, `:257-259`, `:584-600`.

**Defect.** `without_comments` only strips `#` line comments; it resets
quotes every line and applies POSIX backslash escaping to PowerShell. It leaves
PowerShell `<# ... #>` block comments and `@"..."@` / `@'...'@` here-string
bodies, and POSIX heredoc bodies (`<<EOF` ... `EOF`), as code. A commented
or data-only `Get-FileHash -Algorithm sha256` or `SIDECAR="..."` satisfies
the sidecar checks, and the `code_only` pass shares the blind spot. The real
files contain a PowerShell block comment header and a POSIX usage heredoc.

**Why verification missed it.** The C061 D3 self-test mutations used only
single-line `#` comments, and the fixture has no block comment, here-string
or heredoc.

**Fix.** Replace `without_comments` with language-aware stateful strippers
that preserve quoted strings for the sidecar checks: PowerShell strips
`<# ... #>` and `#` comments and blanks here-string bodies; POSIX strips
`#` comments and heredoc bodies (including `<<-`, quoted delimiters and
optional tabs) while respecting quotes and `<<<` here-strings. Use the same
stripped text in `code_only` before its double-quote removal. Add self-test
mutations that hide the sidecar markers in a PowerShell block comment, a
PowerShell here-string and a POSIX heredoc, each requiring the matching sidecar
diagnostic.

**Regression evidence.** `scripts/check-installer-contract.py --self-test`
passes with the three new mutations and rejects all three for the exact sidecar
reason; the main check still accepts the real wrappers (whose comments now
include the PowerShell header and POSIX usage heredoc).

### D8 — LOW guard false-green/false-red — release contract permission parser misses YAML variants

**Corrects:** C061 D2 release workflow permission guard;
`scripts/check-release-contract.py:139-206`, `:214-270`.

**Defect.** `job_blocks` matches only `^  name:\s*$` and is not scoped to
`jobs:` (so top-level `on:` children can be mistaken for job blocks);
`top_level_permissions` requires literal `permissions:\n` plus indented
lines; `job_level_write_jobs` only recognizes four-space `permissions:` and
six-space unquoted scope keys. Quoted keys/values, flow maps, `write-all`,
other indentation or trailing whitespace evade job-level write detection,
while valid `permissions: read-all`, `permissions: {}`,
`permissions: { contents: read }` and trailing whitespace are rejected.

**Why verification missed it.** The C061 self-tests only used the canonical
two/four/six-space block shape with unquoted keys.

**Fix.** Add a shared indentation-aware YAML subset reader that strips comments
and skips block-scalar bodies, parses quoted keys/values, flow mappings,
`read-all`/`write-all`/`{}`, and scopes job extraction to the top-level
`jobs:` map. Use it for top-level permissions, job blocks, job-level
permissions and the D1 toolchain-input check, preserving the read-only,
`allow_write` and `allow_job_write` policies. Add self-test cases covering
the valid read-only forms and quoted/flow/write-all write forms at both levels.

**Regression evidence.** `scripts/check-release-contract.py --self-test`
accepts the previously false-red forms, rejects each new write spelling and
still accepts the real workflows; the main gate passes.

### D9 — LOW fail-open — staged-release validation accepts an unresolvable tag

**Corrects:** M011B staged-validation source binding;
`scripts/validate-staged-release.py:80-87`, `:230-241`;
`scripts/check-staged-validation-contract.py`.

**Defect.** `resolve_tag` returns `None` when `git rev-list` fails, and the
manifest check skips the comparison when `expected_revision` is falsy,
printing a note that claims the manifest binds the source revision to the tag.
Any `source_revision` passes when the tag cannot be resolved. The hosted
workflow's prior identity check masks this for scheduled runs, but standalone
and direct runs fail open.

**Why verification missed it.** The staged-validation contract self-test
checks only the workflow YAML; no check executes the validator's source
binding logic, and the happy-path release rehearsal always had a resolvable
tag.

**Fix.** Extract `source_revision_problem(tag, revision, expected_revision)`
in `validate-staged-release.py`: unresolved tag returns a failure, mismatch
returns a failure, matching prefix returns `None`; call it from `main` and
only emit the binding note on success. In
`scripts/check-staged-validation-contract.py --self-test`, load the validator
module and assert matching accepts, mismatch rejects, and `None` expected
revision rejects.

**Regression evidence.** The staged-validation contract self-test fails the
unresolved-tag case against the old branch (which would have returned no
problem) and passes after; the main validator and workflow check remain green.

### D10 — LOW documentation/message — ownership direction inversion and a false read-only claim

**Corrects:** C036 documentation-drift corrective (new D109 row);
`architecture/overview.md:701-704`, `:745-751`;
`architecture/04-policy-and-scope.md:745-747`;
`architecture/13-orchestration.md:598-601`, `:1309-1314`;
`AGENTS.md:332-334`; `src/cli.rs:609-619`, `:655-659`.

**Defect.** Six prose sites state that a wider discovery universe can only
reclassify `shared` bytes to `private`, and some describe that as the
promotion hazard. ADR 003/006/009 and the source say adding participants can
only reclassify `private` as `shared`; narrowing is the hazard that promotes
`shared` to `private`. Separately `reject_cleanup_flags_for` claims
`cargo cleanme {subcommand}` "is read-only" for `update` (replaces the
binary) and `config edit` (mutates the config), and the nearby comments call
all three subcommands read-only.

**Why verification missed it.** The direction statements were prose, not
gated by a test; C061 D6 re-derived citations and counts without checking this
semantic inversion. No test asserted the cleanup-flag rejection wording.

**Fix.** Correct all six prose sites to the ADR direction (wider adds
participants and can only turn `private` into `shared`; narrowing can promote
`shared` to `private`). Reword the rejection message and comments to say the
subcommand is not a cleanup command instead of read-only. Record both in C036
D109, update overview §10 rows and counts, and regenerate the citation
manifest after source edits.

**Regression evidence.** Source and ADR cross-check each corrected sentence;
`scripts/check-doc-citations.py --self-test` and main pass with the
regenerated manifest; `scripts/check-published-counts.py` accepts the updated
counts; the CLI contract tests still pass (none asserted the old phrase).

## Implementation notes

Implemented on 2026-12-27 against baseline `008223c`.

- **D1:** five `dtolnay/rust-toolchain` steps now pass `toolchain:` —
  `.github/workflows/ci.yml` lines 19, 75, 115, 165 and
  `.github/workflows/windows-update-qualification.yml:70`.
  `scripts/check-release-contract.py` structurally requires the input and
  self-tests both a missing-input failure and a passing shape.
- **D2:** `packaging/install.ps1:78` uses
  `[System.Environment]::OSVersion.Platform -ne [System.PlatformID]::Win32NT`
  so Windows PowerShell 5.1 does not throw under strict mode. The installer
  contract guard rejects Core-only variables and self-tests each.
- **D3:** `finite_output_directories` (`src/cleanup.rs:274-380`) now gives
  the legacy `.cargo/config` precedence via `symlink_metadata` per directory
  (a broken symlink still counts), falling back to `config.toml`, and failing
  closed on non-NotFound metadata/read/parse errors. Two assertions were added
  inside `output_claim_probe`.
- **D4:** relative `paths` values resolve against the parent of the containing
  directory, not against a guessed `.cargo` segment; an assertion in
  `output_claim_probe` covers a custom `$CARGO_HOME` layout.
- **D5:** `ResolvedCleanup.operator_roots` (`src/main.rs:346`) and
  `retry_candidates` (`src/main.rs:950-963`) carry Operator provenance into
  the guarded retry; unit test `automatic_retry_preserves_operator_provenance`.
- **D6:** `admit_automatic` (`src/main.rs:1393-1469`) accepts operator
  entries lazily as `FnOnce`; unit test
  `automatic_admission_evaluates_operator_entries_only_when_unreached`.
- **D7:** `scripts/check-installer-contract.py` uses language-aware
  PowerShell and POSIX comment strippers (`_strip_posix`, `_strip_powershell`,
  `without_comments`) with three self-test mutations for block comments,
  here-strings, and heredocs.
- **D8:** the release-contract permission parser is a structural YAML-subset
  reader scoped to `jobs:`, with self-tests for false-red and false-green
  shapes plus the toolchain-input guard.
- **D9:** `scripts/validate-staged-release.py:90` defines
  `source_revision_problem`; its self-test asserts matching, mismatched, and
  unresolved tag cases.
- **D10:** six ownership-reclassification prose sites now state the ADR 003 /
  006 / 009 direction; `reject_cleanup_flags_for` (`src/cli.rs:620-662`)
  says the subcommand "is not a cleanup command" instead of "read-only" and its
  comments match. Recorded in C036 D109.

Documentation and records updated: `architecture/overview.md` §10 (168
findings, rows 159–168), §11 (61 correctives, `C001–C062`), published counts
and citation anchors throughout `architecture/`, `AGENTS.md` (47,890 total
lines, 21,086 production, 676 inline tests, 168 findings), the four skills
touched by the ownership wording, `CHANGELOG.md` `[Unreleased]`, and
`plans/registry.md`. `architecture/citation-manifest.json` was regenerated
(2,494 cited blocks across 19 files) after re-deriving every shifted anchor and
semantically checking the rewritten cited blocks.

## Verification

All gates ran on the final tree on 2026-12-27, in ladder order, with no
failures:

- `cargo fmt --all -- --check` — clean.
- `cargo clippy --all-targets --all-features -- -D warnings` — clean (only
  the pre-existing `package.homepage` manifest warning).
- `cargo test --all-targets --all-features` — 769 passed: 657 lib, 16 bin,
  2 xtask, 89 `cli_contract`, 4 `end_to_end`, 1 `git_worktrees`; 0 failed.
- `python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py` — self-test passed; 41 fixtures clean.
- `python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py` — self-test passed; 17 documents clean.
- `python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py` — self-test passed; 9 profile-qualified, 2 package-qualified.
- `python3 scripts/check-source-comments.py --self-test && python3 scripts/check-source-comments.py` — passed.
- `python3 scripts/check-proof-reason-codes.py --self-test && python3 scripts/check-proof-reason-codes.py` — passed.
- `python3 scripts/check-published-counts.py --self-test && python3 scripts/check-published-counts.py` — passed; every published count matches the tree.
- `cargo run --quiet --features dev-tools --bin generate-docs -- --check` — 13 artifacts match the clap model.

Supplementary gates:

- `python3 scripts/check-release-contract.py --self-test && python3 scripts/check-release-contract.py` — passed; 5 contracted targets, 11 release assets, wrappers aligned.
- `python3 scripts/check-installer-contract.py --self-test && python3 scripts/check-installer-contract.py` — passed; 5 targets, 1 Cargo-only family, install names match.
- `python3 scripts/check-staged-validation-contract.py --self-test && python3 scripts/check-staged-validation-contract.py` — passed, including matching/mismatched/unresolvable tag binding.
- `python3 scripts/check-post-release-smoke-contract.py --self-test && python3 scripts/check-post-release-smoke-contract.py` — passed; 5 targets match release runners.
- `bash -n scripts/post-release-smoke.sh` — clean.
- `python3 packaging/tests/test_installers.py --self-test && python3 packaging/tests/test_installers.py` — 56 passed, 0 failed, 0 skipped; the PowerShell block self-skips because `install.ps1` only runs on Windows.
- `cargo test --lib --bins -- --list | grep -c ': test$'` — 673 (657 lib + 16 bin on this aarch64 Linux host).
- `cargo +1.89 check --locked --all-targets` — clean.
- `cargo +1.89 test --locked --all-targets` — 657 lib, 16 bin, 89 CLI-contract, 4 end-to-end, 1 git-worktrees; 0 failed.
- `git diff --check` — clean.

Not executed on this host: the Windows PowerShell 5.1 `install.ps1` path
(no `pwsh` or Windows), and the hosted Windows/macOS/Linux lanes. Per-platform
test counts remain derived rather than executed for Windows (618: 603 lib + 15
bin, 58 excluded) and macOS (670); the Linux x86_64 derived count (674) was not
executed on this aarch64 host, whose own list ran 673 (657 lib + 16 bin).
