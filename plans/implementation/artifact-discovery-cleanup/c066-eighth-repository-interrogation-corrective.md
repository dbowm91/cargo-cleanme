# C066 — Eighth Repository Interrogation Corrective

Status: **closing** (implemented 2027-01-01; open until a published release carries it)

Date: 2027-01-01.

Repository baseline: `main` at `af71387` (C065 committed; 0.2.18 published).

Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.

Corrects: updater provenance classification (`src/update.rs`), cleanup report
escaping and the unresolved-ownership listing (`src/cleanup.rs`), the release
benchmark fixture and baseline (`scripts/release-benchmark.py`,
`release/baseline-benchmark.json`), the bootstrap installer transport and PATH
integration (`packaging/install.sh`, `packaging/install.ps1`), the admission
premise recheck (`src/policy.rs`), the release-identity and staged-release
guards (`scripts/check-release-identity.py`,
`scripts/validate-staged-release.py`,
`scripts/check-staged-validation-contract.py`,
`scripts/check-installer-contract.py`), config path handling
(`src/config.rs`), Windows broad-root classification
(`src/discovery_state.rs`), and the remediation command display
(`src/update.rs`). C059-C065 are not edited; this plan corrects forward.

Original closure records: none is edited. The documentation/premise defects are
recorded as new rows D116-D118 in C036 (its stated home for a newly found
documentation/message defect) and also listed here so this plan's defect set is
complete.

Related: `architecture/overview.md` §10 findings 1-211; ADR 001, ADR 007,
ADR 009, ADR 010; C036, C055-C065; `architecture/03-config-and-editor.md`,
`architecture/06-discovery-state.md`, `architecture/09-cleanup.md`,
`architecture/10-reporting.md`, `architecture/12-self-update.md`,
`architecture/14-testing-and-verification.md`,
`architecture/15-distribution-and-release.md`.

## Objective

Fix fourteen defects found by the eighth full-repository interrogation of the
tree after C065: five MEDIUM and nine LOW. The MEDIUM set: the updater reads a
dangling `.crates.toml` symlink as absence and can replace a Cargo-managed
binary; the default and blocked cleanup report surfaces print dynamic block
messages and quiet skip details unescaped; the unresolved-ownership listing
drops controls instead of escaping them; the release benchmark fixture is
always active-skipped and its checked-in baseline records zero measured groups,
bytes and reportable units; and `install.sh` puts `curl --disable` after other
options, so `~/.curlrc` still injects transfer options. The LOW set: the
admission-premise recheck misses a trailing-slash symlink; unset `HOME` aborts
`install.sh` after a successful placement; `check-release-identity.py`'s
self-test positive case is inverted; the staged-release glibc floor can pass
unverified; the updater's remediation command leaves `--root` unquoted; a
literal `scan.unignore` path containing a glob metacharacter is never
canonicalized; Windows `is_broad_root` matches platform names at any depth;
a dangling `config.toml` symlink fails with an opaque `File exists`; and
`install.ps1` does not validate the scheme after a redirect. The defects are
D1-D14; each corresponds one-to-one with B1-B14 in the working `bugs.md`
(deleted after this plan was written, per the interrogation procedure).

## Non-goals

- **Not** a change to the cleanup mechanism. Deletion stays `cargo clean`,
  never direct filesystem removal.
- **Not** a change to the JSON envelope schema (`schema_version` stays 1), the
  three-exit-code contract, or the canonical `cargo cleanme` invocation.
- **Not** a CLI flag, config key, JSON field, or reason code.
- **Not** a re-report of the 211 findings in `architecture/overview.md` §10 or
  the open registry items (C033, C034, C036, C041, C048, C053, C054, C057,
  C058); C036 gains new rows for newly verified documentation/message defects
  only.
- **Not** the C035 branch, any closed plan, or any closed closure record.
- **Not** a publication. The corrective stays closing/open until a published
  release carries it.
- **Not** a new `scripts/` file: the count stays at 20; guard work edits
  existing checkers and their self-tests, so the 14-with-self-test / 6-without
  inventory is unchanged.
- **Not** a new dependency: no new crate, no Cargo.lock change.

## Defects, why verification missed them, and regression evidence

### D1 — MEDIUM safety — dangling `.crates.toml` symlink is read as absence in the updater

**Corrects:** C018/ADR provenance invariant; `src/update.rs:647-670`,
`:532-554`, `:506-512`; `architecture/12-self-update.md:34`, `:225-227`.

**Defect (B1).** `read_cargo_record` checks existence with `std::fs::metadata`,
which follows symlinks. A dangling `ROOT/.crates.toml` symlink yields
`NotFound` → `CargoRecord::Absent`. The `cargo install --root DIR` ancestor
walk maps `Absent` to `continue`, falls through to `eggup_core::hash_file` →
`VerifiableSelfManaged`, and a mutating `update` replaces the binary Cargo
still records. The explicit `CARGO_HOME` branch already treats `Absent` as
`UnprovableOwnership`, so only the ancestor path fails open.

**Fix.** Inspect the entry with `fs::symlink_metadata`: `NotFound` →
`Absent`; any other error → `Uninterpretable`. If the entry is a symlink,
resolve it with `fs::metadata`; a regular target proceeds (preserving
symlink-to-regular behavior), while a dangling symlink or resolution failure
returns `Uninterpretable` with a detail naming the symlink. Keep the existing
`!is_file()` and size checks after resolution. Add a Unix regression test: an
ancestor `--root` enabling `bin/cargo-cleanme` with `.crates.toml` a dangling
symlink classifies as `UnprovableOwnership` (not `VerifiableSelfManaged`), and
the control symlink to a real record still classifies `CargoManaged`.

### D2 — MEDIUM reporting — `CleanReport::render` prints dynamic block messages and quiet skip details unescaped

**Corrects:** the human-surface escaping invariant; `src/cleanup.rs:1040-1046`,
`:1137-1147`, dynamic sources at `:2841-2847`, `:2968-2971`,
`:2994-3000`, `:3091-3094`, `:3103-3106`, `:3111-3121`;
`architecture/09-cleanup.md`, `architecture/10-reporting.md`.

**Defect (B2).** The verbose surface escapes `result.detail` after replacing
newlines (`:1348-1351`), but the blocked path prints `block.message` raw
(`:1044`) and the quiet surface prints `result.detail` raw (`:1142-1146`).
Both embed filesystem paths and failure details, so ESC and Unicode bidi/format
characters reach the terminal.

**Fix.** Replace newlines with spaces and pass `block.message` and quiet
`result.detail` through `report::escape_path_text`, matching the verbose
surface. Add a test with `\u{1b}` and `\u{202e}` in a block message and in
a quiet skipped row detail, asserting escaped tokens and no raw control
characters.

### D3 — MEDIUM reporting — unresolved-ownership listing drops controls and passes format controls raw

**Corrects:** `src/cleanup.rs:973-1010`, `:3460-3502`;
`src/main.rs:864-868`; `architecture/09-cleanup.md`.

**Defect (B3).** Both `append_unresolved_listing` and
`blocked_listing_detail` filter with `!ch.is_control()`: C0/C1 controls are
dropped and Unicode format characters pass raw. The two copies also duplicate
the bound logic.

**Fix.** Add one bounded escaped-field helper that escapes through
`report::escape_path_text` first and truncates on source-character boundaries
so an escape token is never split (the rule `main.rs:1501-1526` uses), keeping
the 200-character bound. Use it for the manifest and reason in both functions
(reason keeps `\n`→space) and escape the block-message prefix in
`blocked_listing_detail` so library callers get safe text. Add tests with
U+202E and ESC in manifest and reason on both surfaces, plus a boundary-length
case proving truncation never splits an escape token.

### D4 — MEDIUM guard — release benchmark fixture is always active-skipped and the baseline records zeros

**Corrects:** `scripts/release-benchmark.py:73-90`, `:125-155`, `:183-209`;
`release/baseline-benchmark.json:12-14`;
`architecture/15-distribution-and-release.md` §6.4.

**Defect (B4).** `build_fixture` writes fresh mtimes and `run_once` uses the
default `recency_seconds=300`, so the scan classifies both projects active and
measures nothing. The checked-in baseline pins `groups_measured=0`,
`reportable=0`, `bytes=0`, and `fixture.artifact_bytes` is hard-coded.
Empirically: default fixture → `active_skipped=2`; backdated 1h →
`groups_measured=2`, `bytes=53248`, `reportable=2`.

**Fix.** Backdate every fixture file and directory bottom-up past the default
recency window in `build_fixture`; derive the fixture summary
(`projects`, `artifacts`, `artifact_bytes`) from the written tree; assert
`groups_measured > 0`, `reportable > 0` and `bytes > 0` in `collect` so
a skipped fixture raises instead of recording zeros; regenerate
`release/baseline-benchmark.json` from a release build of this tree and assert
the regenerated counters are nonzero.

### D5 — MEDIUM installer security — `curl --disable` is not the first option

**Corrects:** `packaging/install.sh:307-316`, header `:13-16`.

**Defect (B5).** curl only honors `--disable` when it is the first option, so
placing it after `--proto` etc. leaves `~/.curlrc` active and allows option
injection into the release download, contradicting the header contract.

**Fix.** Move `--disable` to immediately after `curl` and state the ordering
requirement in the header. Add a POSIX installer fixture test with an isolated
`HOME/.curlrc` containing a dead proxy (`proxy = "http://127.0.0.1:1"`) and
empty `NO_PROXY`/`no_proxy`, asserting a successful installation; the test
fails with the old ordering (locally verified: exit 7 vs exit 0). Record the
contract mismatch as C036 D117.

### D6 — LOW safety — `recheck_admission_premise` misses a trailing-slash symlink

**Corrects:** `src/policy.rs:470-473`, admission rule `:232-234`,
`src/traverse.rs:69-85`; `architecture/04-policy-and-scope.md`.

**Defect (B6).** The admitted-root recheck accepts a non-symlink directory
according to `symlink_metadata(path)`, which follows a trailing separator or
`/.`; a symlink admitted with such a spelling is not flagged. The CLI's
canonicalized roots mask it; library callers are not protected.

**Fix.** Require `meta.is_dir() && !meta.file_type().is_symlink() && !path_is_symlink(path)`
in the admitted-root arm, matching `root_is_symlink`. Add a Unix test admitting
a real directory and a symlink under both plain and trailing-slash spellings,
asserting the symlink spellings are flagged.

### D7 — LOW installer — unset `HOME` aborts the installer after a successful placement

**Corrects:** `packaging/install.sh:767-775` (`:772`), `:393-432`;
`architecture/15-distribution-and-release.md`.

**Defect (B7).** Under `set -eu`, `[ -n "$HOME" ]` aborts with an unbound
variable after the binary is already placed, violating the script's rule that
PATH integration cannot turn a successful install into a failure; the default
destination already tolerates unset `HOME`.

**Fix.** Use `[ -n "${HOME:-}" ] || return 1` and `${HOME:-}` in
`shell_profile_target`. Add an installer test running without `HOME` with the
default destination and `--force`, asserting exit 0, the installed binary and
the PATH guidance, cleaning up a binary it created under `/tmp/.local/bin`.

### D8 — LOW guard — `check-release-identity.py` self-test positive case is inverted

**Corrects:** `scripts/check-release-identity.py:252-253`.

**Defect (B8).** `if check_identity(good_tag) and git(...)...` treats a
non-empty problem list as truthy, printing "accepted" exactly when the tag is
rejected (the real `v0.2.18` tag points at an older commit) and printing nothing
when accepted.

**Fix.** Resolve the tag revision, call `check_identity(good_tag, tag_revision)`
through `expect(..., False)` so a rejection fails the self-test, and print an
explicit skip when the tag is absent.

### D9 — LOW guard — staged-release glibc floor can pass unverified

**Corrects:** `scripts/validate-staged-release.py:150-176`, `:332-348`,
`:457-467`; `scripts/check-staged-validation-contract.py` self-test;
`architecture/15-distribution-and-release.md`.

**Defect (B9).** `glibc_floor` ignores `readelf`'s exit status and stderr;
check 5 only `note`s a `None` floor although its own comment says an
unmeasurable floor is a failed claim, so `report()` returns 0 for an
unmeasured Linux binary.

**Fix.** Raise `LookupError` from `glibc_floor` on a non-zero `readelf` exit
(with stderr in the message); extract the check-5 outcome into a small helper
that calls `fail` when the floor is `None` and `note` otherwise. Add
monkeypatched self-tests to `check-staged-validation-contract.py`: a good ELF
response picks the maximum GLIBC version, a readelf failure raises, and the
`None` outcome records an error. Record the comment/behavior mismatch as C036
D118.

### D10 — LOW updater reporting — remediation `--root` is unquoted

**Corrects:** `src/update.rs:174-190`, `:386-393`, tests `:2071-2078`;
`architecture/12-self-update.md:152`, `:369`.

**Defect (B10).** A `--root` path containing whitespace or shell metacharacters
is rendered unquoted in the "run this instead" command, which splits the argument
when copied.

**Fix.** Add a small display-quoting helper that leaves safe paths unchanged and
quotes otherwise (POSIX single-quote escaping on Unix, double quotes on Windows),
and apply it to the `--root` argument. Keep the existing no-space expectation
intact and add a test with a path containing a space.

### D11 — LOW config — literal `scan.unignore` path with a glob metacharacter is never canonicalized

**Corrects:** `src/config.rs:282-326`, `:166-176`; `src/discovery.rs:65`;
`architecture/03-config-and-editor.md:205-240`.

**Defect (B11).** `unignore` is literal, but `canonical_pattern_prefix` cuts at
the first `* ? [ {`; a real component such as `proj[1]` truncates the prefix,
canonicalization fails, and the raw spelling never matches canonical walked
paths.

**Fix.** For `PatternKind::Literal`, first try canonicalizing the whole path
(preserving trailing separators, absolute/drive-root rules) and use the
canonical spelling when it differs; otherwise fall back to the existing prefix
logic so an unresolvable path keeps its spelling. Add a Unix test with
`real/proj[1]` and symlink `link -> real` asserting `load` rewrites
`unignore` to the canonical path.

### D12 — LOW state (Windows) — `is_broad_root` matches platform names at any depth

**Corrects:** `src/discovery_state.rs:541-583`, call sites `:285`, `:290`,
`:475`, `:479`; `architecture/06-discovery-state.md:724-759`.

**Defect (B12).** The Windows arm matches only the final component, so any
ordinary directory named `users`, `windows`, `programdata`, etc. is withheld
from learned roots; the doc's `C:\Users\Alice` example contradicts the
"final component" rule.

**Fix.** Match the platform names only when the path is a direct child of a
drive/share root (`path.parent()` present and `path.parent().parent()` is
`None`), so `C:\Users` is broad while `C:\Users\Alice` and
`D:\dev\users` are not. Add a `#[cfg(windows)]` pure-path test for the three
cases (unexecuted on this Linux host; labelled unverified) and correct the
architecture/06 prose. Record the prose correction as C036 D116.

### D13 — LOW config — dangling `config.toml` symlink fails with an opaque `File exists`

**Corrects:** `src/config.rs:101-109`, `:328-350`, `:449-474`;
`architecture/03-config-and-editor.md:615-630`.

**Defect (B13).** `Path::exists()` follows symlinks, so a dangling
`config.toml` symlink reads as absent: `load` returns defaults, while
`load_or_create`/creation attempts to publish, fails `EEXIST`, and reports
`publishing the config failed: File exists` with no path or mention of the
symlink.

**Fix.** Add a shared dangling-symlink detector and return
`AppError::Config("config file <path> is a dangling symlink; fix or remove it")`
from `load`, `load_or_create` and `ensure_exists`; in `create_initial`'s
failure branch refuse any existing directory entry (including a dangling
symlink) as a non-file. Add a Unix regression test asserting the message names
the path and `dangling symlink`, no stray file is left, and absent-path
creation still works.

### D14 — LOW installer (Windows) — `install.ps1` does not validate the scheme after redirects

**Corrects:** `packaging/install.ps1:134-158`, header `:12-13`;
`scripts/check-installer-contract.py`.

**Defect (B14).** Only the initial URI is scheme-checked; `HttpClient` follows
redirects by default and the POSIX `--proto-redir` equivalent is absent, so a
redirect to `http://` is accepted under the "HTTPS only" posture.

**Fix.** Before reading the response body (headers-only response), inspect
`$response.RequestMessage.RequestUri`, require `https`, and allow `http`
only with `CARGO_CLEANME_INSTALL_ALLOW_INSECURE=1`; otherwise `Stop-Install`
naming the final URI. Update the header security bullet and add a static guard
in `scripts/check-installer-contract.py` requiring the final-scheme check in
PowerShell code, with a self-test mutation removing it (fixture updated). The
PowerShell runtime path remains unexecuted on this Linux host (no
`pwsh`/`dotnet`), labelled unverified.

## Implementation notes

Implemented on 2027-01-01 against `main` at `af71387`. All fourteen work
packages landed together with regression tests or guard self-tests; no new CLI
flag, config key, JSON field, reason code, dependency, or script file was added.

- **D1/D10** (`src/update.rs`): `read_cargo_record` distinguishes absence from
  an unresolvable entry with `symlink_metadata`/`metadata`, returning
  `UnprovableOwnership` for a dangling `.crates.toml` symlink while resolving
  a symlink to a regular file; `shell_quoted_path` quotes a `--root` path for
  the remediation command without altering safe paths.
- **D2/D3** (`src/cleanup.rs`): block messages, quiet skip details and the
  unresolved-ownership listing escape control and format characters;
  `bounded_escaped_field` shares the bounded-escape helper between the listing
  surfaces.
- **D4** (`scripts/release-benchmark.py`, `release/baseline-benchmark.json`):
  the fixture is backdated before the scan, the summary derives from the tree,
  and `collect()` guards zero counters; the checked-in baseline was regenerated
  from a release build (2 groups measured, 2 reportable, 53,248 bytes).
- **D5/D7** (`packaging/install.sh`, `packaging/tests/test_installers.py`):
  `--disable` is passed first; unset `HOME` no longer aborts after placement.
  New POSIX cases `case_curlrc_is_ignored` and
  `case_home_unset_does_not_abort` were each confirmed failing before the fix
  and passing after.
- **D6** (`src/policy.rs`): the admission-premise recheck rejects a symlink
  even with a trailing separator.
- **D8** (`scripts/check-release-identity.py`): the self-test's positive case
  now expects acceptance of the real tag's revision and skips explicitly when
  the tag is absent.
- **D9** (`scripts/validate-staged-release.py`,
  `scripts/check-staged-validation-contract.py`): `glibc_floor` raises
  `LookupError` and `check_glibc_evidence` fails closed on an absent or
  unmeasurable floor, with monkeypatched self-tests.
- **D11/D13** (`src/config.rs`): literal ignore paths canonicalize whole rather
  than through the pattern canonicalizer, and a dangling `config.toml` symlink
  produces a named `AppError::Config` from `load`, `load_or_create`,
  `ensure_exists` and `create_initial`.
- **D12** (`src/discovery_state.rs`): Windows `is_broad_root` requires a direct
  child of a drive or share root; the regression test is `#[cfg(windows)]` and
  unexecuted on this Linux host.
- **D14** (`packaging/install.ps1`, `scripts/check-installer-contract.py`):
  the final URI is checked after redirects, with a static guard and self-test
  mutation; the PowerShell runtime path is unexecuted on this Linux host.
- **Documentation** (C036 D116-D118): the Windows broad-root description in
  `architecture/06-discovery-state.md`, the `install.sh` curlrc header claim,
  and the staged-release glibc comment now match the code; the corpus counts,
  test tables and citations were re-derived in the same pass.

## Verification

Run on the Linux aarch64 host on 2027-01-01, in ladder order; every gate below
was executed and passed:

- `cargo fmt --all -- --check` — clean.
- `cargo clippy --all-targets --all-features -- -D warnings` — clean (the
  pre-existing `package.homepage` manifest warning is not denied).
- `cargo test --all-targets --all-features` — 680 library + 20 binary + 2 xtask
  + 93 `cli_contract` + 4 `end_to_end` + 1 `git_worktrees` passed, 0 failed.
- `check-fixture-portability.py` (self-test + main) — pass; 41 fixtures clean.
- `check-doc-citations.py` (self-test + main) — pass; manifest regenerated to
  2,589 cited blocks, 17 documents clean.
- `check-selector-qualification.py` (self-test + main) — pass; 9
  profile-qualified and 2 package-qualified releases agree.
- `check-source-comments.py` (self-test + main) — pass.
- `check-proof-reason-codes.py` (self-test + main) — pass.
- `check-published-counts.py` (self-test + main) — pass; the plan census was
  updated to 65 corrective plans and the unrecorded list now includes C066.
- `generate-docs --check` — 13 artifacts match the clap model.
- Supplementary gates: `check-release-contract.py`, `check-installer-contract.py`
  (self-test + main, including the new post-redirect PowerShell guard mutation),
  `check-staged-validation-contract.py` (self-test + main, including the glibc
  floor cases), `check-post-release-smoke-contract.py` (self-test + main),
  `bash -n scripts/post-release-smoke.sh`, `qualify-cargo-selectors.sh
  --self-test`, `packaging/tests/test_installers.py` (self-test + full suite:
  58 passed, 0 failed, 0 skipped), the test-table validator (0 mismatches),
  `git diff --check`, and `cargo +1.89 check --locked --all-targets` /
  `cargo +1.89 test --locked --all-targets` (680 + 20 + 93 + 4 + 1 passed).
- The new installer cases `case_curlrc_is_ignored` and
  `case_home_unset_does_not_abort` were each observed failing against the
  pre-fix `install.sh` and passing after the fix.

**Not verified on this host:** the `#[cfg(windows)]` D12 regression test (does
not compile on Unix), the PowerShell D14 runtime path (no `pwsh`/`dotnet`
installed; covered only by the static guard and its self-test), Windows
cross-compile, hosted CI lanes, and non-host platform test counts.
