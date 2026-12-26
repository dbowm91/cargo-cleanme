# C059 — Repository Interrogation Defect Sweep Corrective

Status: **closing** (audit complete 2026-12-21; implemented 2026-12-26; open until a published release carries it)

Date: 2026-12-21.

Repository baseline: `main` at `ac6555b` (0.2.18 published).

Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.

Corrects: the behaviours and contracts established by M007/M014/M017/M021/M022,
C016/C017/C018 (self-update provenance and transaction receipts), C042/C043
(interactive rendering and key handling), C044 (post-0.2.10 defect sweep — the
prior interrogation corrective), C048 (idle artifact cleanup), C053/C055
(output/reporting and staging classification), C057/C058 (release qualification
surfaces), and the installer contracts from 010a/010b/C012/C027.

Original closure records:
`plans/closure/artifact-discovery-cleanup/c042-status.md`,
`c043-status.md`, `c044-status.md`, `c055-status.md`;
`plans/closure/distribution-release-update/r035-status.md`.
None of those records is edited; this plan corrects forward.

Related: overview findings 63, 87, 99 (human output sanitization — the fatal
boundary was left out), findings 114-116 (staging and output-root reporting),
ADR 001 (build output is rebuildable; ownership proof), ADR 007 (scoped proof
boundary), `architecture/12-self-update.md` (Cargo-managed provenance and
transaction receipts), `architecture/16-interactive.md` (key handling and frame
geometry).

## Objective

Repair nineteen defects found by a full-repository interrogation of the 0.2.18
tree, spanning cleanup safety, output/exit contract, Windows interactive and
editor behavior, self-update provenance and receipts, installers, discovery
pruning, reporting sanitization, and release-smoke gating. The defects are
listed as D1–D19; each corresponds one-to-one with B1–B19 in the working
`bugs.md` (deleted after this plan was written, per the interrogation
procedure).

The two safety defects lead: **D3** (a shared `cargo clean` spawn deletes a
build directory that the per-root proof explicitly excluded) and **D4** (a
case-insensitive staging-name match can exempt a real source directory from the
package-directory refusal). **D1** breaks the repository's three-exit-code
contract on every broken pipe.

## Non-goals

- **Not** a change to the cleanup mechanism. Deletion stays `cargo clean`, never
  direct filesystem removal.
- **Not** a new flag, configuration key, or reason code. The log `op=usage`
  value already exists in the binary; this plan only documents it and pins it.
- **Not** a change to the JSON envelope schema (`schema_version` stays 1).
- **Not** the C035 branch, or any closed plan/closure record.
- **Not** a re-report of the 122 findings in `architecture/overview.md` §10 or
  the open registry items (C033, C034, C036, C041, C053, C054, C056, C057, C058).
- **Not** a publication. The corrective is implemented and ladder-green, and
  stays **closing** (open) until a published release carries it.

## Defects, why verification missed them, and regression evidence

### D1 — HIGH — Broken pipe panics with exit 101, violating the 0/1/2 contract

**Corrects:** the output/exit contract in `src/error.rs:2`, `AGENTS.md` §8,
`docs/AUTOMATION.md:70-75`, `.skills/json-and-exit-contract/SKILL.md`;
the C053/M020 output surfaces.

**Defect.** Production `println!/print!/eprintln!` calls panic on EPIPE.
Reproduced: `cargo-cleanme --format json scan ROOT | head -c 0` panics with exit
101; the fatal stderr path behaves the same with a closed stderr pipe. Sites:
all production stdout in `src/main.rs` (~27 sites before `:2136`), stderr in
`src/main.rs:28,33`, `src/config.rs:445`, `src/discovery.rs:870,934,948,973,1601`,
`src/policy.rs:678`, `src/update.rs:1367`.

**Why verification missed it.** No test closes the child's stdout/stderr pipe
early; the contract suite reads output through `Command::output()` (which
drains), and the exit-code tests never simulate a broken pipe. Rust's standard
`print!` macros make the panic invisible until a consumer actually stops
reading. The C053 channel-contract work counted channels, not write errors.

**Fix.** Add resilient writers in `src/output.rs`: a stdout writer/flush that
treats `ErrorKind::BrokenPipe` as quiet success (preserving the computed exit
code 0/1) and any other I/O error as fatal exit 2; a stderr diagnostic helper
that is best-effort and never panics. Replace all production print sites in
`src/main.rs` and library modules with these helpers.

**Regression evidence.** Unix integration test (in `tests/`) spawning the binary
with stdout closed early (and separately stderr closed) across a success path, a
partial-cleanup/exit-1 path if constructible, and a fatal error path; assert the
exit status is one of 0/1/2 and stderr contains no "Broken pipe" panic. The test
must fail against the old binary (exit 101) and pass after the change.

### D2 — HIGH (Windows `-i`) — `normalize()` ignores `KeyEventKind`; Release events processed as key presses

**Corrects:** C042/C043 interactive input handling; `src/interactive.rs:1498-1536`.

**Defect.** `normalize` never checks `KeyEvent::kind`. crossterm 0.28.1 on
Windows natively emits Press and Release events. Space toggles twice (rows
unselectable), arrows move two rows, typed characters and Backspace double,
and Esc Press arms exit while Esc Release quits immediately.

**Why verification missed it.** Tests construct `KeyEvent` with default
`KeyEventKind::Press` only; no test feeds a `Release` event. The Windows lane
runs the library tests but none model the Windows parser's release emission,
and the interactive unit tests are key-mapping tests, not event-stream tests.

**Fix.** In `normalize`, return `Key::Ignored` for `KeyEventKind::Release`
(keep Press and Repeat).

**Regression evidence.** Unit tests calling `normalize` with
`KeyEvent::new_with_kind(code, modifiers, KeyEventKind::Release)` for Space,
arrows, characters, Backspace and Esc assert `Ignored`; existing Press
assertions stay unchanged.

### D3 — HIGH safety — Per-root proof exclusion is defeated by the shared `cargo clean` invocation

**Corrects:** C048 idle-artifact cleanup and the revalidated-cleanup execution
contract (M017, `architecture/09-cleanup.md`); `src/cleanup.rs:4707-4786`,
`:5026-5065`, `:5170-5247`.

**Defect.** `revalidate_output_measurement` excludes a target or build root that
became active (SkippedActive) or has an invalid cache marker from `cleanable`,
but the proof unconditionally builds `proof.build` from the fresh OutputSet and
`clean_invocation_dirs` pushes `proof.target` whenever any target/build root
survives. One `cargo clean` invocation then removes both directories, including
the excluded one (confirmed empirically with real Cargo for both the flag and
env-only forms).

**Why verification missed it.** The cleanup fixtures model a target-only root or
a target/build pair where both stay cleanable; the race tests mutate target
activity, not build-directory activity, and assert on the target failure without
checking whether the build directory is still removed. `clean_invocation_dirs`
was reviewed as "pushes both dirs when both exist" without considering one of
them having been excluded.

**Fix.** When target and build are distinct, any exclusion of either shared root
must fail the whole unit with the specific failure (SkippedActive / marker
reason, preferring active). Compute target/build before the measurement call and
thread shared-root failures through `revalidate_output_measurement`. Member and
nested targets keep per-root isolation.

**Regression evidence.** Extend the race harness (`RaceRunner`) with an
always-present build directory; on the second metadata call mutate a build file's
mtime into the future. Simulate must skip with `SkippedActive`, Execute must make
zero clean calls. The test must fail on the unfixed tree (currently Simulated /
Cleaned) and pass after.

### D4 — MEDIUM/HIGH safety — `cargo package` staging exemption matches case-insensitively

**Corrects:** C055 D1/finding 114; `src/traverse.rs:345-361`.

**Defect.** `is_cargo_staging_dir` accepts a `.orig` sibling whose name differs
only by ASCII case (`CARGO.TOML.ORIG` beside `Cargo.toml`). On a case-sensitive
filesystem that exempts a real package directory holding checked-in sources from
the package-dir refusal; the spawn-time seed shares the rule.

**Why verification missed it.** C055's tests use the exact names Cargo writes
(`Cargo.toml` + `Cargo.toml.orig`); no negative case varies the case of the
`.orig` sibling.

**Fix.** Require exact-case equality `name == original` for the `.orig` sibling;
keep manifest detection case-insensitive.

**Regression evidence.** Unit test in `traverse.rs` where a root has `Cargo.toml`
and `CARGO.TOML.ORIG`: the root must not be exempted (package-dir refusal
holds). Existing exact-case staging tests stay green; the new test fails before
the fix.

### D5 — MEDIUM — Installer placement is non-atomic

**Corrects:** 010b installer contracts and C012/C027 installer fixes;
`packaging/install.sh:575-576,637-638`, `packaging/install.ps1:299-307`.

**Defect.** POSIX copies into `$TMP_DIR` (`/tmp`, often a different filesystem)
and `mv -f` across devices (copy+unlink). PowerShell `Copy-Item -Force` truncates
the destination in place. An interrupted `--force`/`-Force` install destroys the
working binary.

**Why verification missed it.** The installer tests install into an empty
destination or with `--force` success paths; none interrupts placement or
checks that the previous destination is untouched when verification/placement
fails, and none asserts the same-filesystem rename.

**Fix.** Stage the temporary file inside the destination directory (same
filesystem), copy, chmod and verify digest there, then atomically rename/replace
over the destination only after verification; clean the temp on failure.

**Regression evidence.** Extend `packaging/tests/test_installers.py` (and/or
the static contract checker) to assert no temp file remains after success or
failure and that a failed verification leaves an existing destination intact and
byte-identical. Static checks that placement uses a rename from a same-directory
temp, not cross-device `mv` or in-place `Copy-Item -Force`.

### D6 — MEDIUM — Windows `.exe` binary name never matches Cargo's bare `.crates.toml` name

**Corrects:** C016/C017/C018 self-update provenance; `src/update.rs:463,510,560-562,727`.

**Defect.** On Windows, `binary_name(current_exe)` returns `cargo-cleanme.exe`,
while Cargo's `.crates.toml` records bare executable names. Exact comparison
returns `DoesNotClaim`, so a Cargo-managed install falls through to
self-managed provenance and can be replaced — violating
`architecture/12-self-update.md`'s prohibition.

**Why verification missed it.** The fake `.crates.toml` fixtures use bare names on
all platforms, and the Windows lane never exercised a provenance fixture with a
`.exe` current executable; the test helper `binary_name` was tested only as a
string helper.

**Fix.** Normalize both sides for the match: exact equality, or stripping a
trailing `.exe` case-insensitively from either name; a match still yields
`Recorded`/`CargoManaged`. Fail-safe toward CargoManaged.

**Regression evidence.** Unit test: record `["cargo-cleanme"]` with binary
`cargo-cleanme.exe` → `CargoManaged`; exact-case bare names still match; an
unrelated name still `DoesNotClaim`.

### D7 — MEDIUM — Staging cleanup failure after RolledBack/RecoveryRequired discards the receipt

**Corrects:** C018 transaction receipt contract; `src/update.rs:1356-1407`;
`architecture/12-self-update.md:570-590`.

**Defect.** A staging cleanup failure returns `UpdateError::Transaction` for all
dispositions, dropping `receipt.failure()`, `recovery_path` and
`rollback_failure` that `UpdateError::Receipt` carries. Committed + cleanup
failure is documented as Transaction (and pinned), but RolledBack /
RecoveryRequired must retain the receipt.

**Why verification missed it.** The pinning test
`a_staging_cleanup_failure_is_reported_not_swallowed` covers only the committed
disposition; no test combines cleanup failure with rollback/recovery.

**Fix.** Keep committed behavior unchanged. For RolledBack/RecoveryRequired with
cleanup failure, emit `UpdateError::Receipt` with disposition, failure,
recovery_path, rollback_failure and appended cleanup detail/staging path. Factor
a helper over synthetic disposition/failure/recovery input.

**Regression evidence.** Unit tests over the helper: committed + cleanup failure
→ Transaction (unchanged); rolled-back + cleanup failure and recovery-required +
cleanup failure → Receipt carrying recovery_path/rollback_failure/failure and the
cleanup detail; the existing test stays green.

### D8 — LOW/MEDIUM — Installer product-name validation missing; wrong-candidate test passes for the wrong reason

**Corrects:** 010b/C012/C027 installer identity checks; `packaging/install.sh`,
`packaging/install.ps1`, `packaging/tests/test_installers.py`,
`packaging/tests/fixture_server.py`.

**Defect.** POSIX never validates the candidate product in either the download or
cargo path. PowerShell omits it in the cargo fallback. The fixture server
rewrites the payload but leaves the original sidecar digest, so both wrappers
fail on checksum before identity (test green for the wrong reason); the
wrong-version candidate is not pinned to a version and the Windows fake payload
is not executable.

**Why verification missed it.** The test asserted only rejection and a non-zero
exit; checksum failure satisfied that. No test asserted the rejection message
named identity, and no cargo-fallback wrong-product case existed.

**Fix.** POSIX `candidate_identity` returning product+version with product checked
in both paths; PowerShell product check in cargo fallback. Fixture server
supports an override payload with a matching sidecar digest; `make_candidate_stub`
accepts product/version (cache key extended) and the wrong-version case pins
`--version`. `case_wrong_candidate` asserts the identity rejection (not checksum
mismatch) and that nothing was installed. Add a cargo-fallback wrong-product case
where feasible.

**Regression evidence.** The updated test fails with the old installer
(accepts wrong product / wrong reason), passes with the fix; self-test of the
installer contract checker still passes.

### D9 — MEDIUM — Human fatal-error path writes raw newlines/multiline TOML/unsanitized paths

**Corrects:** findings 63/87/99 (human report sanitization) at the fatal boundary;
`src/main.rs:33`.

**Defect.** `eprintln!("cargo-cleanme: {e}")` writes raw path text and multiline
TOML errors; a newline in a config path splits the line.

**Why verification missed it.** Sanitization tests exercise the report surfaces
(rows, diagnostics), not the fatal-error formatter; no fixture passes a
newline-bearing path or malformed TOML to the binary.

**Fix.** Centralize the fatal human message helper in `main.rs` that applies
`escape_path_text` (extended by D10) to the error text so the line stays
single-line; log format remains code-only.

**Regression evidence.** Helper/unit tests plus a CLI contract test with a
newline-bearing config path and malformed TOML asserting one line, escaped
newline, and exit 2.

### D10 — MEDIUM — `escape_path_text` misses Unicode format/bidi controls

**Corrects:** findings 63/87/99 and C053 report sanitization; `src/report.rs:73-88`.

**Defect.** Predicate is only `char::is_control()`; Cf/bidi controls (U+00AD,
U+061C, U+180E, U+200B–U+200F, U+202A–U+202E, U+2060–U+206F, U+FEFF,
U+FFF9–U+FFFB, U+E0001, U+E0020–U+E007F) pass raw. (DEL is already escaped by
`is_control`.)

**Why verification missed it.** Tests covered C0/C1/DEL only; the doc's
"printable" claim was not tested against Unicode format characters.

**Fix.** Extend the predicate to the listed format/bidi ranges; update the doc.

**Regression evidence.** Unit tests for U+202E, U+2066, U+200F, U+00AD, U+FEFF,
U+E0001, plus existing C0/C1/DEL cases; rendered output contains escapes only.

### D11 — MEDIUM — Cargo/rustup prune paths are never canonicalized (symlinked spellings disable pruning)

**Corrects:** M015/M017 discovery pruning and C040 anchor consistency;
`src/discovery.rs:140-173,231-247,603-720,992-1080`, `src/policy.rs:820-843`.

**Defect.** Raw `starts_with` compares against the walk root spelling; a registry
or git tree under a symlinked `CARGO_HOME` or symlinked ancestor is walked.
Existing prune test uses a canonical temp path.

**Why verification missed it.** Only canonical temp paths were tested; no symlink
alias case existed for prune prefixes.

**Fix.** Helper `prune_prefixes_for_root(root, prunes)` expands raw + canonical
spellings per walk root; use it in both explicit and global walks (per-root
index vectors), preserving the logical root spelling for reporting/ignore and
avoiding per-entry `canonicalize`.

**Regression evidence.** Unix symlink unit test: canonical prune inside a real
dir must match an alias root path through the helper and the walk; explicit and
global walks skip manifests under the symlinked Cargo home.

### D12 — MEDIUM (Windows editor) — Editor resolution accepts any existing file and probes extensionless names before PATHEXT

**Corrects:** C042/C043 adjacent editor resolution; `src/editor.rs:39-96`.

**Defect.** Windows `runnable_file` is `is_file()`; `find_on_path` probes `""`
before PATHEXT, so extensionless files shadow `.exe` and stop fallthrough.

**Why verification missed it.** The editor tests create an extensionless `ed` test
file with a comment claiming Windows files are all spawnable; no test covered
PATHEXT ordering or extension filtering.

**Fix.** Pure Windows helpers: when the name has no extension, try PATHEXT
suffixes only (default `.COM;.EXE;.BAT;.CMD`); when it has an extension, try
exact; `runnable_file` requires a PATHEXT extension on Windows; explicit paths
append PATHEXT when extensionless. Update the Windows test fixture to `ed.exe`
and the comment; add cross-platform helper tests.

**Regression evidence.** Unit tests for candidate-name/extension helpers on all
platforms; Windows fixture resolves `ed.exe`; an extensionless file is not
runnable and does not shadow a PATHEXT candidate.

### D13 — LOW — Mid-session terminal resize below `MIN_FRAME_WIDTH` breaks frame geometry

**Corrects:** C043 interactive frame geometry; `src/interactive.rs:295-303,1321-1324,1381-1413`.

**Defect.** `set_size` clamps width to 6, but `paint_frames` draws a frame wider
than a terminal resized to 1–5 columns; rows wrap and erase misses rows.

**Why verification missed it.** Fake-terminal geometry tests cover entry-time
sizes and normal resizes, not a mid-session resize below the floor.

**Fix.** Before drawing, when measured width < `MIN_FRAME_WIDTH` or height < 1,
stop the session cleanly (prefer `Cancelled`) without painting.

**Regression evidence.** Fake-terminal test resizing below the floor mid-session
asserts the session returns Cancelled/cleanly, paints nothing wider than the
terminal, and restores the terminal.

### D14 — LOW latent — `output::log::line` truncates at a raw byte boundary (multibyte UTF-8 panic)

**Corrects:** M020/C053 log line bounding; `src/output.rs:486-529`.

**Defect.** `String::truncate` panics off a char boundary; `debug_assert!` is off in
release; docs promise bounded/truncated.

**Why verification missed it.** Existing tests use ASCII; no multibyte structural
value >384 bytes.

**Fix.** Char-boundary backoff before truncate; update doc if needed.

**Regression evidence.** Unit test with a multibyte UTF-8 structural value >384
bytes: no panic, valid UTF-8, len ≤384, truncated marker intact.

### D15 — LOW — Bounded Cargo probe error path masks cause and can orphan a live child

**Corrects:** M005/C037/C040 workspace probe handling; `src/workspace.rs:92-186`.

**Defect.** `wait()?` after kill replaces the original `TimedOut`/`InvalidData`;
kill refusal returns after one `try_wait`, possibly leaving a live child. Exceeded
capture limit is labeled "could not start".

**Why verification missed it.** Probe-timeout tests assert the error exists, not
its exact cause after a reaping failure; kill-failure is not injectable with the
current seam.

**Fix.** Preserve the original error (`let _ = child.wait()`); on kill failure do
bounded reaping/retry without blocking; keep the deadline/cause; fix the label.

**Regression evidence.** Unit/helper test proving the original error survives a
synthetic reap/kill failure and that the error label distinguishes capture-limit
from start failure; existing timeout test stays green.

### D16 — LOW — `metadata_had_build_directory` uses raw substring scan

**Corrects:** M018 build-directory capability detection; `src/workspace.rs:1357-1360`.

**Defect.** `contains("\"build_directory\": ")` matches inside unrelated string
values; comment claims structural detection.

**Why verification missed it.** Fixtures never embed the token in a description.

**Fix.** Parse `serde_json::Value`, check object key presence (including null),
then deserialize.

**Regression evidence.** Tests: token inside a description → `false`;
`"build_directory": null` → `true`; normal value → `true`.

### D17 — LOW — Relative unresolved paths defeat protected-root identity comparison

**Corrects:** M017/C040 protected-root identity and lexical resolution;
`src/traverse.rs:106-109,139-160,181-197`, `src/policy.rs:827-833`.

**Defect.** `lexical_identity`/fallback resolution returns relative unresolved
paths unchanged, so identity comparisons against absolute canonical siblings miss.

**Why verification missed it.** Tests always pass absolute roots; the doc
acknowledged the relative behavior without testing its consequence.

**Fix.** Join relative paths to the current directory before lexical resolution
(`std::path::absolute`; MSRV 1.89).

**Regression evidence.** Unit test: `resolve_as_far_as_possible` on a missing
relative path returns an absolute path whose parent matches the cwd; existing
absolute tests unchanged.

### D18 — LOW doc/contract — `op=usage` reachable despite "unreachable" comments; undocumented

**Corrects:** C036 documentation drift (new defect, extend? No — carried here),
C044's interactive usage-error path; `src/main.rs:42-51,101-103`,
`docs/AUTOMATION.md:22`, `architecture/13-orchestration.md:234-236`,
`architecture/10-reporting.md:988-1014`.

**Defect.** `Invocation::UsageError(_) => "usage"` is commented "Unreachable
through clap", architecture/13 repeats it, yet
`cargo-cleanme --format log --full clean --known` emits
`cargo-cleanme op=usage status=error reason=config` and exits 2. The op is
undocumented in AUTOMATION.md.

**Why verification missed it.** Tests assert exit 2 and the reason line, not the
`op=` token; reviewers trusted the "unreachable" comment.

**Fix.** Correct the comments and docs; document `usage` as the reachable
fatal-fallback op; pin with a contract test.

**Regression evidence.** CLI contract test for the cross-level conflict asserting
the exact log line `cargo-cleanme op=usage status=error reason=config` and exit 2;
doc citation/comment gates green.

### D19 — LOW — Smoke script residue checks fail open under `|| true`

**Corrects:** C058 D1-style smoke gating; `scripts/post-release-smoke.sh:203,209`.

**Defect.** `find ... 2>/dev/null || true` turns find failure into empty output
which passes `require`, contradicting the script header.

**Why verification missed it.** The contract checker asserts the presence of the
checks but not that a find failure fails; no test faults `find`.

**Fix.** Capture find failure explicitly for both residue checks with a failure
message.

**Regression evidence.** `bash -n` passes; `check-post-release-smoke-contract.py`
and its `--self-test` pass (extend self-test if the checker has a find pattern);
a static assertion / shell snippet test that a failing find fails the check.

## Work packages

- **WP-A (D1, D9, D10, D14)** — output writers, fatal sanitization, escape
  predicate, log truncation. Files: `src/output.rs`, `src/main.rs`,
  `src/config.rs`, `src/discovery.rs`, `src/policy.rs`, `src/update.rs`,
  `src/report.rs`, plus tests in `tests/` and unit tests.
- **WP-B (D3, D4)** — cleanup shared-root proof and staging exact-case. Files:
  `src/cleanup.rs`, `src/traverse.rs`, tests.
- **WP-C (D2, D13)** — interactive key kind and resize floor. Files:
  `src/interactive.rs`, tests.
- **WP-D (D6, D7)** — update provenance and receipt retention. Files:
  `src/update.rs`, tests.
- **WP-E (D11, D12, D17)** — discovery symlink prune, editor Windows PATHEXT,
  relative lexical resolution. Files: `src/discovery.rs`, `src/editor.rs`,
  `src/traverse.rs`, tests.
- **WP-F (D5, D8, D19)** — installers placement/identity and smoke residue.
  Files: `packaging/install.sh`, `packaging/install.ps1`,
  `packaging/tests/test_installers.py`, `packaging/tests/fixture_server.py`,
  `scripts/check-installer-contract.py`, `scripts/check-post-release-smoke-contract.py`,
  `scripts/post-release-smoke.sh`.
- **WP-G (D15, D16, D18, docs/counts)** — workspace probe/metadata, `op=usage`
  docs/test, CHANGELOG, overview §10 rows 123-141, registry row, architecture
  deep-dive/citation updates, citation manifest regeneration.

## Verification ladder

Run in order, stop at first failure:

1. `cargo fmt --all -- --check`
2. `cargo clippy --all-targets --all-features -- -D warnings`
3. `cargo test --all-targets --all-features`
4. `python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py`
5. `python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py`
6. `python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py`
7. `python3 scripts/check-source-comments.py --self-test && python3 scripts/check-source-comments.py`
8. `python3 scripts/check-proof-reason-codes.py --self-test && python3 scripts/check-proof-reason-codes.py`
9. `python3 scripts/check-published-counts.py --self-test && python3 scripts/check-published-counts.py`
10. `cargo run --quiet --features dev-tools --bin generate-docs -- --check`

Plus: `cargo +1.89 check --locked --all-targets`, `cargo +1.89 test --locked --all-targets`,
`python3 scripts/check-release-contract.py`,
`python3 packaging/tests/test_installers.py --self-test`, and the installer
contract checker.

## Implementation notes

All seven work packages (WP-A through WP-G) are implemented. The source,
installer, script, documentation and test changes for D1-D19 are in this tree;
the plan remains **closing** (open) until a published release carries it, per
the registry rule that publication is not closure. No closed plan or closure
record was edited.

**Decisions and deviations recorded during implementation.**

- **D1/D9/D10/D14 (WP-A).** `output::write_stdout` and `stdout_line` are the single
  stdout seam: `BrokenPipe` is quiet success preserving the computed 0/1 exit code,
  any other stdout error becomes `AppError::Io` (exit 2), and stderr is best-effort.
  `fatal_human_message` escapes through `report::escape_path_text`; log mode keeps
  its single bounded code-only line. Log truncation backs off to a UTF-8 char
  boundary. The JSON update seam test now counts `write_stdout(` rather than
  `print!(`.
- **D3/D4 (WP-B).** Any exclusion of either side of a shared target/distinct build
  pair fails the whole unit (preferring the active exclusion); member and nested
  targets keep per-root isolation. A Cargo package staging `.orig` sibling requires
  exact-case equality `name == original`; manifest detection stays case-insensitive.
- **D2/D13 (WP-C).** `normalize` ignores `KeyEventKind::Release`; a mid-session
  resize below `MIN_FRAME_WIDTH`, or height 0, returns `SessionResult::Cancelled`
  without painting.
- **D6/D7 (WP-D).** `cargo_record_name_matches` accepts Cargo's bare record name for
  a Windows `.exe` binary. `finish_update_outcome` keeps the transaction or receipt
  error when cleanup also fails: committed cleanup failure remains
  `UpdateError::Transaction`; RolledBack/RecoveryRequired cleanup failure keeps
  `UpdateError::Receipt`.
- **D11/D12/D17 (WP-E).** Each walk root prunes both raw and canonical Cargo/rustup
  spellings; Windows editor resolution tries PATHEXT suffix candidates and requires
  a PATHEXT extension (explicit paths append PATHEXT when extensionless); unresolved
  relative paths join the current directory before lexical resolution.
- **D5/D8/D19 (WP-F).** POSIX placement uses a same-directory `mktemp` staging file,
  copy/chmod/hash verification, and atomic `mv -f` with a cleanup trap; PowerShell
  stages `.<binary>.<guid>.tmp` beside the destination, verifies its hash, and uses
  `File.Replace`/`File.Move` with `finally` cleanup. Both installers require the
  candidate's `--version` to report product `cargo-cleanme` and a release version in
  both the prebuilt and Cargo-built paths; fixture tests assert the identity
  diagnostic and use a matching sidecar so the checksum cannot explain the
  rejection. Smoke residue probes capture `find` failure explicitly and fail with a
  message; the smoke contract guard self-tests that rule.
- **D15/D16/D18 (WP-G).** The bounded Cargo probe keeps the original error, bounds
  its reaping retry, and distinguishes spawn, capture-limit and timeout labels;
  `metadata_had_build_directory` parses `serde_json::Value` and checks key presence
  including `null`; resolver-level usage errors in log mode are documented and
  pinned as `cargo-cleanme op=usage status=error reason=config` (exit 2).
- **Documentation and record.** `architecture/overview.md` section 10 now records
  141 items (rows 123-141 map D1-D19 to their regression evidence); the module
  counts in section 3/3.1, the deep-dive headers and `AGENTS.md` are re-derived
  against `src/`; the 17-document citation manifest was regenerated on 2026-12-26
  after reading the two content-change accepts (`src/config.rs:369-476` and
  `src/main.rs:259-265`) and re-deriving the anchors for `is_release_version`, the
  combined-roots block and the C028 CLI contract tests; doc 15's installer and
  smoke rows were aligned to the changed code; `plans/registry.md` carries the
  C059 closing row; `CHANGELOG.md` has the `[Unreleased]` summary.

**Assumptions and what is left out.** The Windows-only interactive, editor and
PowerShell paths are covered by cross-platform unit tests and static installer
contract checks, not executed on a Windows host in this pass; the hosted
Windows/macOS lanes remain the execution proof for those platform-gated tests
(this host is aarch64 Linux and executed 662 of 665). The installer fixture suite
ran its POSIX block here (50 passed, 0 failed, 0 skipped); the PowerShell block
needs a Windows host. No new configuration key, CLI flag, reason code, or JSON
schema field was introduced, and no publication was performed. Pre-existing
documentation drift outside the touched surfaces remains with C036.

**Verification actually run on the final tree (2026-12-26).**

- `cargo fmt --all -- --check` - passed.
- `cargo clippy --all-targets --all-features -- -D warnings` - passed (only the
  pre-existing cargo manifest `redundant_homepage` warning).
- `cargo test --all-targets --all-features` - passed: 649 library + 13 binary
  tests (662 host tests), 87 `cli_contract`, 4 `end_to_end`, 1 `git_worktrees`,
  2 generator tests, 0 example tests; 756 executed in total.
- `python3 scripts/check-fixture-portability.py --self-test` and main - passed
  (41 fixture files clean).
- `python3 scripts/check-doc-citations.py --self-test` and main - passed
  (17 documents clean; manifest regenerated with 253 added, 226 removed, and the
  two read content-change accepts).
- `python3 scripts/check-selector-qualification.py --self-test` and main - passed
  (9 profile-qualified and 2 package-qualified Cargo releases agree).
- `python3 scripts/check-source-comments.py --self-test` and main - passed.
- `python3 scripts/check-proof-reason-codes.py --self-test` and main - passed.
- `python3 scripts/check-published-counts.py --self-test` and main - passed.
- `cargo run --quiet --features dev-tools --bin generate-docs -- --check` - passed
  (13 artifacts match the clap model).
- `cargo +1.89 check --locked --all-targets` - passed.
- `cargo +1.89 test --locked --all-targets` - passed (649 library, 13 binary, 87
  contract, 4 end-to-end, 1 worktree, 0 example).
- `python3 scripts/check-release-contract.py` - passed (5 contracted targets, 11
  release assets, wrappers aligned).
- `python3 packaging/tests/test_installers.py --self-test` - passed;
  `python3 packaging/tests/test_installers.py` - passed (50 passed, 0 failed,
  0 skipped).
- `python3 scripts/check-installer-contract.py --self-test` and main - passed.
- `bash -n scripts/post-release-smoke.sh` - passed;
  `python3 scripts/check-post-release-smoke-contract.py --self-test` and main -
  passed.
- `cargo test --lib --bins -- --list` - 662 names (649 library + 13 binary),
  matching the host census in `architecture/14-testing-and-verification.md`.
