# Changelog

All notable changes to cargo-cleanme are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) with a pre-1.0
stance: the `0.x` line may make breaking changes in any release, and the
command-line, JSON, and release-asset contracts are the stable surface.

## [Unreleased]

### Changed

- **Cleanup rechecks remaining output targets between Cargo calls, and Cargo discovery probes are bounded.** When one unit needs more than one `cargo clean` invocation, each pending target's path identity, package shape, recency, cache marker and admission premise are rechecked before its call; a refusal after an earlier call is reported as partial cleanup with the specific reason code rather than `cargo_failed`. `cargo metadata`, `cargo locate-project` and `cargo --version` probes now capture output through anonymous temporary files under a 60-second deadline, making `tempfile` a runtime dependency; a timeout is a discovery failure, not evidence of inactivity, and destructive Cargo calls are not bounded. `tests/git_worktrees.rs` covers linked Git worktrees with custom output paths, and the usage and automation guides describe the behaviour.

- **The scan's resolution time is reported.** The human timings line gains a
  `resolution=` field carrying the time the scan spent resolving manifests,
  which was measured and then discarded. The JSON envelope is unchanged.

- **Inline comments in the crate were reduced and the planning identifiers
  removed.** The comment blocks in all sixteen modules were condensed, the
  plan identifiers were removed from source comments, and the manifest, the
  examples and the doc generator were cleaned of them.
  `scripts/check-source-comments.py` was extended to cover those files and to
  catch the identifiers in a second spelling.

- **The architecture corpus's bare citations were re-pointed by reading the source.** The machine-decidable subset was re-pointed by content, and a stratified sample was re-pointed by hand: 152 citations renumbered and 11 re-formed by the first pass, 29 more by the second. The residual is recorded as an open finding in C036, and the coverage gap in the citation gate is unchanged — the bare form is still resolved by no gate.

- **The 399 bare citations the resolver called stale were hand-verified.** Every one was read in the source before it was moved: 356 edits over 253 lines in ten documents, 34 left as already correct, 5 left unresolved and 4 left as found. The resolver's stale count fell from 399 to 119, and the residual — with the two sentences that need a prose rewrite — is recorded in C036.
- **The residual 119 stale bare citations were resolved.** Every one was either re-formed to the explicit `module.rs:N` form (102) or rewritten with the sentence it supported (17): 108 lines replaced one for one across eleven architecture documents, so no source or corpus line moved. The resolver now names no stale bare citation; the 1,616 unattributable ones and the gate gap (C036 D105) remain open.
- **The four stale `04-policy-and-scope.md` reads-table rows recorded as open in C036 were corrected.** The four rows, and the two `eprintln!` sentences beside the table that repeated the same number, were re-pointed to the current `policy.rs` lines (6 lines replaced one for one); the citation manifest was regenerated and the citation gate reports 17 documents clean.
- **The stale `discovery.rs` diagnostic span recorded as open in C036 was corrected.** `architecture/04-policy-and-scope.md` re-pointed `discovery.rs:386-393` to `discovery.rs:394-400` in the prose and the table row, and corrected the quoted message that still named the hidden `scan --full` alias to `scan` (3 lines replaced one for one); the citation manifest was regenerated and the citation gate reports 17 documents clean.
- **The architecture corpus's citations were re-derived against the current
  tree.** All 5,969 citations were re-pointed by content rather than by
  arithmetic, and the citation manifest was regenerated. The bare `:N` form is
  resolved by no gate, and a measurement of it — with two verified instances —
  is recorded as C036 D105.

- **Three copies of one operation became one.** The path canonicalisation
  helpers, the discovery prune predicate and the test helper that sets a
  path's mtime each had more than one implementation; each now has one.

### Fixed

- **Eleven defects found by a ninth full-repository interrogation were fixed (C067).** Each has a row in `architecture/overview.md` §10 (items 226-236) and a work package in `plans/implementation/artifact-discovery-cleanup/c067-ninth-repository-interrogation-corrective.md`. **Cleanup safety:** the package-directory guard now treats a workspace root that holds a manifest as a package directory and exempts only an owned conventional `<package>/target` (classification and pre-spawn proof agree); `collapse_resolved_protecting` orders by identity and spelling before containment so an unresolved descendant can no longer survive beside its resolved ancestor; and the empty-report predicate includes `unproven_roots`. **Shared escaping:** three bounded-escape copies were folded into the new additive public `report::bounded_escaped_text`, which escapes before bounding so a truncated field never ends in a half escape token. **Config and updater:** a literal `scan.unignore` path ending in a backslash keeps its trailing separator, and Windows quoted remediation paths double a trailing backslash run before the closing quote. **Installers and guards:** `install.ps1` records a redirect downgrade and calls `Stop-Install` after its transport `try` so the refusal is not swallowed, and returns 0 distinctly on a transport failure; the unset-`HOME` installer case now asserts the PATH guidance it claims to check. **Documentation:** the corpus counts are re-derived (50,366 lines / 21,823 production / 715 tests; per-platform 710/709/706/649), the cleanup proof walkthrough and affected citations are re-derived, test tables and installer line anchors are refreshed, and C036 carries D119-D121. The Windows-only quoted-path branch, the PowerShell runtime path, and the non-host platform counts remain unexecuted/derived on the Linux host and are unverified.

- **Fourteen defects found by an eighth full-repository interrogation were fixed (C066).** Each has a row in `architecture/overview.md` §10 (items 212-225) and a work package in `plans/implementation/artifact-discovery-cleanup/c066-eighth-repository-interrogation-corrective.md`. **Cleanup safety:** the updater treats a dangling `.crates.toml` symlink as unprovable rather than absent; the admission-premise recheck rejects a symlink with a trailing separator; block messages, quiet skip details and the unresolved-ownership listing escape control and format characters; and the remediation command quotes the root path. **State and config:** a literal `scan.unignore` path with a glob metacharacter is canonicalized; a dangling `config.toml` symlink fails with a named diagnostic instead of an opaque `File exists`; and Windows broad-root classification matches only direct children of a drive/share root. **Tooling/installers:** the release benchmark fixture is backdated before scanning and its baseline records measured groups; `install.sh` passes `--disable` first and tolerates an unset `HOME`; `install.ps1` re-checks the scheme after redirects; `check-release-identity.py`'s self-test is un-inverted; and staged-release glibc evidence fails closed when unmeasurable. **Documentation:** the corpus counts and citations are re-derived (49,969 lines / 21,781 production / 706 tests), test tables are refreshed, and C036 carries D116-D118. The Windows-only broad-root test and the PowerShell runtime path are unexecuted on the Linux host and remain unverified.

- **Nineteen defects found by a seventh full-repository interrogation were fixed (C065).** Each has a row in `architecture/overview.md` §10 (items 193-211) and a work package in `plans/implementation/artifact-discovery-cleanup/c065-seventh-repository-interrogation-corrective.md`. **Cleanup safety:** `refresh_combined_universe` retains fresh blocking participants and reclassifies them before dispatch; the output-environment snapshot covers `CARGO_BUILD_TARGET_DIR`; isolation helpers strip all three output variables; and `scan.ignore`/`scan.unignore` reach automatic cleanup discovery through the filter-aware entry points. **CLI and state:** argv normalization keys on launch context, Windows drive-relative roots resolve or reject typed, bounded `reconcile_scoped` learns the project itself when its parent is outside scope, malformed non-string updater `executables` entries are uncertain, a retry `InvalidRoot` is wrapped as typed `IncompleteDiscovery`, interactive width handling preserves the filter and hint, and editor resolution checks effective-user execute permission. **Guards/scripts:** selector-qualification failure branches and phase rebuilds, staged-release required size/digest, smoke-script help/normalization/Cargo-premise checks, and the comment/fixture-portability scanners. **Documentation:** the corpus counts and citations are re-derived (49,552 lines / 21,656 production / 697 tests), test tables are refreshed by function, and C036 carries D113-D115.

- **Thirteen defects found by a sixth full-repository interrogation were fixed (C064).** Each has a row in `architecture/overview.md` §10 (items 180-192) and a work package in `plans/implementation/artifact-discovery-cleanup/c064-sixth-repository-interrogation-corrective.md`. **Cleanup safety:** the proof-boundary predicate admits ancestor manifests and excluded selections correctly; production Cargo probes and cleanup inherit `CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR` so the scan and cleanup agree with Cargo. **State and reporting:** `reconcile_full` canonicalizes the home and projects; updater provenance resolves relative and platform-default Cargo homes and compares canonical bin paths; `--full` and bounded scan disclose unusable discovery-state recovery; the guarded admission retry updates the resolved cleanup and emits newly omitted diagnostics; `config path` prints the complete escaped path. **Interactive and CLI:** the filter stays visible at narrow admitted widths before and after arming; duplicate boolean flags no longer claim a value conflict. **Tooling:** the doc-generator hint names `--features dev-tools`; the release-contract guard parses action toolchain inputs structurally and the installer guard keeps quoted substitutions and TLS markers visible. **Documentation:** the smoke-script isolation comment is corrected, the corpus counts and citations are re-derived (48,644 lines / 21,277 production / 685 tests), the architecture tables are re-derived cell by cell (165 table anchors across ten deep dives plus 114 plain-number test-table citations, with `architecture/09-cleanup.md` now listing all 23 reason-code variants), and C036 carries D111-D112 (including the corrected interactive wide-character gap note and the re-derived test-evidence census in the skills).

- **Eleven defects found by a fifth full-repository interrogation were fixed (C063).** Each has a row in `architecture/overview.md` §10 (items 169-179) and a work package in `plans/implementation/artifact-discovery-cleanup/c063-fifth-repository-interrogation-corrective.md`. **Cleanup safety:** broken `.cargo/config` symlinks fall through to `config.toml`; `CARGO_BUILD_TARGET_DIR` overrides config `build.target-dir`; top-level config `include` is treated as unbounded; relative `CARGO_HOME` and relative env output paths fail closed or resolve against the Cargo spawn cwd; config bases now fail closed with `file.parent()?.parent()?`. **Guards:** the release-contract YAML reader folds multi-line flow mappings, and the installer Core-only variable guard is case-insensitive and brace-aware. **Scripts/CLI:** staged-release tag resolution runs inside the checkout; the cleanup-flag hint for `config` names valid actions; the smoke script comment matches its stdout-only behavior. **Documentation:** the corpus counts and citations are re-derived (48,127 lines / 21,111 production / 676 tests), stale script anchors are corrected, and C036 carries D110.

- **Ten defects found by a fourth full-repository interrogation were fixed (C062).** Each has a row in `architecture/overview.md` §10 (items 159-168) and a work package in `plans/implementation/artifact-discovery-cleanup/c062-fourth-repository-interrogation-corrective.md`. **CI and installers:** five `dtolnay/rust-toolchain` steps regain the required `toolchain: stable` input, and `packaging/install.ps1` no longer evaluates the PowerShell 6-only `$IsWindows` under 5.1 StrictMode. **Cleanup safety:** output claims read legacy `.cargo/config` before `config.toml` and resolve relative `target-dir`/`build-dir` against the parent of the config directory, including custom `$CARGO_HOME`. **Orchestration:** the guarded admission retry preserves Operator provenance and the working-directory join is evaluated lazily. **Guards:** installer comment stripping handles PowerShell block comments, here-strings and POSIX heredocs; the release-contract YAML reader handles quoted/flow permissions and requires the toolchain input; staged-release validation rejects an unresolvable tag. **Documentation:** six inverted ownership-reclassification statements and the false read-only message are corrected; the corpus counts and citations are re-derived (47,890 lines / 21,086 production / 676 tests), and C036 carries D109.

- **Seven defects found by a third full-repository interrogation were fixed (C061).** Each has a row in `architecture/overview.md` §10 (items 152-158) and a work package in `plans/implementation/artifact-discovery-cleanup/c061-third-repository-interrogation-corrective.md`. **Cleanup safety:** the first shared `cargo clean` recheck now covers a distinct `proof.build` directory as well as the target. **Release guards:** the release-contract guard reads job-level write permissions, and the installer sidecar checks use comment-stripped POSIX and PowerShell code. **Human diagnostics:** both staging-cleanup warnings escape path and detail text, and bare maintenance loads learned state once and prints its warning once. **Documentation:** the architecture corpus's stale citations, live-run contradiction, interactive overclaim, test tables and corrective inventory were corrected, and the published total now includes `src/lib.rs` (47,669 lines / 21,050 production); C036 carries D108. **Workflow:** the dead clause in the staged-validation checkout ref was simplified.

- **Ten defects found by a second full-repository interrogation were fixed (C060).** Each has a row in `architecture/overview.md` §10 (items 142-151) and a work package in `plans/implementation/artifact-discovery-cleanup/c060-second-repository-interrogation-corrective.md`. **Cleanup safety:** the first shared `cargo clean` spawn rechecks activity and package contents before running, and conventional `<member>/target` co-owners join the overlap and activity-exclusion proof. **Installers and CI:** POSIX signal traps exit 129/130/143, `candidate_identity` propagates the `--version` status, placement and the final destination are validated, installer/smoke guard checkers strip comments quote-aware, and `ci.yml` pins actions to full SHAs with read-only permissions. **Human output and TUI:** remaining dynamic detail surfaces escape control and bidi characters (including the Routine-roots warning), a mid-session resize below the session height cancels before acting, and `escape_path_text` covers all Unicode Cf format ranges. **Documentation:** the architecture test tables, counts, spans and anchors were re-derived, and C036 carries D107.

- **Nineteen defects found by a full-repository interrogation were fixed (C059).** Each has a row in `architecture/overview.md` §10 (items 123-141) and a work package in `plans/implementation/artifact-discovery-cleanup/c059-repository-interrogation-defect-sweep-corrective.md`. **Output and exit contract:** production stdout/stderr no longer panic on a closed pipe — `BrokenPipe` is quiet success preserving the computed 0/1 exit code and other stdout errors exit 2; the fatal human line escapes control, Unicode format/bidi and newline-bearing text; log truncation backs off to a UTF-8 boundary. **Cleanup safety:** any exclusion of a shared target or distinct build directory fails the whole unit before a shared `cargo clean`, and `cargo package` staging detection requires exact case on the `.orig` sibling. **Self-update:** Windows `.exe` names match Cargo's bare `.crates.toml` record, and a staging-cleanup failure after rollback or recovery keeps the transaction receipt. **Discovery and platforms:** symlinked `CARGO_HOME` spellings are pruned; Windows editor resolution uses PATHEXT; interactive release events are ignored and a resize below the frame floor cancels cleanly; bounded Cargo probes preserve their original error and reap a refused child; `metadata_had_build_directory` is structural; unresolved relative roots resolve to absolute identities. **Installers and release gating:** both installers stage and replace atomically, validate product identity in every path, and their wrong-candidate tests assert identity rather than checksum; the post-release smoke's residue checks fail closed when `find` fails. **Automation contract:** the reachable `op=usage` log operation is documented and pinned.

- **The corpus published line counts that no longer matched the tree.** The
  counts in the architecture overview, the testing deep dive and `AGENTS.md`
  are re-derived from the tree rather than carried forward, and the gate that
  checks them covers all three.

## [0.2.18] - 2026-12-10

### Changed

- **Nothing in the product changed.** The published crate is identical to
  v0.2.17 apart from the version string and this changelog entry. This
  release exists to exercise the publication path end to end — the candidate
  build, the staged-release validation, the Windows qualification, the draft
  inspection, and the post-publication smoke — against a tree whose only
  changes are in the plan corpus.

- **The release-qualification surfaces are now specified as a corrective.**
  C058
  (`plans/implementation/distribution-release-update/c058-release-qualification-surfaces-corrective.md`)
  records four defects that let a transport regression reach a published
  artifact and then fail to diagnose it: the post-release smoke's updater
  invocation is unbounded, so a hang costs the whole job timeout; the
  rehearsal exercises the previous release's asset rather than the shipped
  one, so the automatic lane cannot speak about the release it fired for; the
  Windows qualification reports only the bound's expiry and captures nothing
  about the stuck process; and nothing asserts the resolved transport
  versions, so a routine `cargo update` can move the stack off the qualified
  configuration. The remedy is specified and **not** implemented — C058 is
  *proposed* — and the mechanism behind the hang itself remains C057's open
  question.

## [0.2.17] - 2026-12-09

### Fixed

- **The updater's dry run returns on Windows again.** `update --dry-run` asks
  crates.io whether a newer release is published, and on `x86_64-pc-windows-msvc`
  the v0.2.16 binary never answered: the post-release smoke sat in that step
  until its 60-minute timeout, twice, while the previous release answered the
  same question on the same runner in 0.35 seconds. The self-update transport
  is pinned back to the stack that release used, and the answer now comes back
  in about a second. The mechanism behind the hang was never identified, so
  the pin is a remedy rather than a diagnosis, and it is expected to hold
  until the mechanism is known.

### Changed

- **The updater is qualified on Windows before a release is published.** The
  post-release smoke runs after the artifact is out, so it found the Windows
  hang when the release was already public. A new dispatch-only workflow builds
  the tree on `windows-latest` and requires the version-authority lookup to
  return within a bound, so a transport that cannot answer is caught before
  publication rather than after it.

## [0.2.16] - 2026-12-09

### Fixed

- **A `cargo package` staging area no longer disqualifies a target directory.**
  Cargo stages the crate it is about to publish under
  `<target-dir>/package/<name>-<version>/` and removes that staging tree with
  the rest of the target directory. The tool used to treat any manifest under
  a measured target directory as checked-in sources, so a staging area made the
  whole directory ineligible and unsized. Cargo's staging area is now
  distinguished from a genuine package directory, and a target directory that
  holds only build output and a staging area is measured and cleaned. A
  genuinely nested source directory is still refused, and an unfamiliar or
  half-written staging shape still fails closed.
- **A nested workspace's own target directory is cleanable in the enclosing
  scope.** A crate that declares its own `[workspace]` table is an
  independent workspace, and the target directory it names is its own Cargo
  output. When that directory happens to sit inside the enclosing workspace's
  source tree, the enclosing scope used to refuse it while a scoped run
  cleaned it. The enclosing workspace's `cargo clean` cannot reach it, so the
  refusal withheld reclaimable bytes for nothing.
- **An unproven learned root is now in the JSON envelope.** A Full cleanup
  that skips a learned root it could not prove exits `1`, but the envelope
  reported `scope_blocked: false`, `skipped: 0`, and `failed: 0`, and only
  a stderr line disclosed the reason. The envelope now carries
  `result.unproven_roots` — each skipped root with its reason — and
  `result.summary.unproven_roots` counts them. The log format keeps its
  discipline: a count, never a path.

### Documentation

- **The release guidance publishes the tree's real counts.** `docs/RELEASING.md`
  said the pre-release gate ran 24 labelled steps, that eleven of seventeen
  scripts carried a `--self-test`, and that the gate invoked twelve self-tests.
  The tree has 27 steps, fourteen of twenty scripts with a `--self-test`, and
  fifteen invocations. The release skill published the same three stale counts.
- **The release procedure now runs in an order that can be executed.** The gate
  that proves the tag names the version in the tree needs the tag to exist, and
  the published-release count is compared with the repository's own tags, so the
  tag is cut before the gate runs, and pushed before the branch.
## [0.2.15] - 2026-11-13

### Changed

- **`cargo cleanme scan` walks the machine.** It no longer requires `--all`.
  `scan --all`, `scan --full`, and `scan --known` are rejected. `scan ROOT`
  remains a bounded walk and updates the global learned list for that
  directory only. A learned root whose directory is gone is removed from
  discovery state even when the platform walk is incomplete.
- **`cargo cleanme --full` cleans learned roots only.** It no longer walks
  the platform. Run `cargo cleanme scan` (or `scan ROOT`) to learn and
  refresh that list. With no learned roots, it prints a cold-start nudge
  toward `scan` instead of a silent empty cleanup. A missing learned root
  is skipped; `--verbose` names it.

### Fixed

- **A proven `target/` directory with no `CACHEDIR.TAG` is cleaned.** Cargo
  refuses `cargo clean --target-dir` when the marker is missing and accepts
  the same directory when `CARGO_TARGET_DIR` pins it and the flag is omitted.
  Nested package `target/` directories and ordinary workspace targets were
  deferred on the flag's check. A marker that is present but not Cargo's
  signature is still left untouched.

## [0.2.14] - 2026-11-10

### Added

- **Idle `shared` and `external-unproven` artifact directories are cleaned.**
  A target directory is rebuildable regardless of how many workspaces use it,
  so cleanup now authorizes an artifact directory when every project that uses
  it is idle. One active owner still protects the whole directory, and
  `uncertain` paths — source trees, symlinks, and paths whose identity cannot
  be established — are never cleaned (C048; ADR 001 amendment).
- **A Full cleanup attributes an unresolved manifest to its learned root.** On
  `cargo cleanme --full`, a blocking unknown or a discovery diagnostic now
  skips only the proven learned root that contains it, with the reason code
  `skipped_root_blocked`. The other proven roots still reach `cargo clean`, and
  the run exits `1` (C047).
- **A named output claim narrows an unresolved manifest's hold.** When Cargo
  cannot resolve a manifest but its output directories can be named (the
  `CARGO_TARGET_DIR` / `CARGO_BUILD_TARGET_DIR` / `build.target-dir` chain),
  only units whose physical output intersects those directories are skipped,
  with the reason code `skipped_output_claim`. An unnamed or unreadable claim
  still blocks its boundary (M022; ADR 010).

### Changed

- **Scan resolution is cheaper.** A discovered workspace root pays one
  `cargo locate-project`; members that successful `cargo metadata` already
  named are no longer located, and failed metadata still covers nothing. On
  Linux and macOS, inventory sizing and source activity reuse the directory
  walk (M021).
- The machine `units[].reason_code` field can now carry
  `skipped_root_blocked` and `skipped_output_claim`; the JSON envelope shape is
  unchanged, and a run that skips either exits `1`.
- CLI help now describes the idle shared cleanup rule, the `config`
  subcommands, `--config`, and `--older-than`; several config comments were
  corrected to match the cleanup rule.

## [0.2.13] - 2026-11-06

### Fixed

- **Self-update works again.** `0.2.12` was published to crates.io without its
  GitHub release: the draft was published prematurely and reverted, which
  burned the tag under the repository's immutable-release policy, so the
  staged binaries could never be published under `v0.2.12`. Every `update`
  from an older version therefore failed closed with `release integrity
  evidence is unusable` (the `.sha256` sidecar URL returned 404). This
  release ships the same product behaviour through the full release
  procedure — staged, validated, published, then published to crates.io —
  so the updater resolves a complete, attested release again. No action is
  needed on `0.2.12` installs: `update` resolves the newest stable release
  directly, so it moves straight to `0.2.13`.
- **Eggpack candidate builds run on `macos-latest` for
  `aarch64-apple-darwin`.** GitHub dropped the `macos-14` runner, so
  candidate builds failed before staging any release asset.

### Changed

- `rustls` 0.23.45 → 0.23.46 (patch, via Dependabot).

## [0.2.12] - 2026-11-06

> **Note:** the `0.2.12` crate was published to crates.io, but its GitHub
> release never was (see `0.2.13` above). There are no `v0.2.12` release
> assets, so self-update *into* `0.2.12` always fails closed. `0.2.12`
> installs are otherwise complete and correct; update them to `0.2.13`.

### Fixed

- **Conventional `target/` directories inside workspace members and refused
  passenger crates are discovered and cleaned** when they qualify, using an
  isolated `cargo clean` per distinct output root (so nested package targets do
  not fight the workspace target).
- **Default human cleanup reports list only what was cleaned or simulated** —
  skipped units, failed units, and non-blocking passenger-manifest disclosures
  are summarized in the tally unless `--verbose` is used (JSON and log surfaces
  unchanged).
- **Progress spinner teardown** disables the steady-tick thread before clearing
  `indicatif` output so stray spinner glyphs do not remain on the terminal.

### Changed

- Architecture deep dive [10-reporting](architecture/10-reporting.md) updated
  to document the quiet versus verbose cleanup disclosure contract.

## [0.2.11] - 2026-10-25

### Changed — BREAKING

The canonical spellings move to the root, and the Full cleanup's proof
boundary moves from the platform to the learned root. No published spelling is
removed: every one of them still parses and still means what it meant.

| 0.2.10 | 0.2.11 |
|---|---|
| `cargo cleanme --full` was accepted; `clean --full` was the advertised spelling | `cargo cleanme --full` is the canonical spelling; `clean --full` remains accepted, hidden |
| `cargo cleanme clean ~/projects` was the bounded-root spelling | `cargo cleanme ~/projects` is the canonical spelling; `cargo cleanme clean ~/projects` remains accepted, hidden |
| `cargo cleanme .` was a usage error (exit `2`) | `cargo cleanme .` is a bounded cleanup of `.` |
| a Full cleanup whose platform walk did not finish refused the whole run | each learned root is judged on its own traversal; the proven ones are cleaned, the rest are reported, and the run exits `1` |

- **`cargo cleanme --full` is now the canonical Full-cleanup spelling, and the
  ROOT positional lives at the root.** This is [ADR 008][adr008], accepted
  2026-10-21. `cargo cleanme --full` and `cargo cleanme ROOT` are the two
  spellings a human should type; `cargo cleanme clean --full` and
  `cargo cleanme clean ROOT` continue to parse, hidden from the help, and
  resolve to exactly the same intent. `--known` does not move to the root:
  `cargo cleanme --known` is a usage error (exit `2`), because the root has no
  `--known`; `cargo cleanme clean --known` still resolves to the bare
  invocation. `scan --full` remains a hidden alias of `scan --all`.

  The reason is that the two-level spelling had become a trap. A flag written
  at the root and the same flag written on `clean` are now *the same flag*, so
  the two spellings cannot disagree about what was asked for; the cross-level
  pairs are refused as usage errors instead of one of them silently winning.
- **The Full cleanup's proof boundary is the learned root, not the platform
  root.** This is [M018][m018], and it is the one place where the *rule*
  changes rather than the spelling.

  Until now, a Full reconciliation whose platform walk did not finish refused
  the whole cleanup: the run exited `2` and nothing was cleaned, because an
  incomplete walk was read as "every learned root is unproven". That inference
  is wrong. An incomplete walk is evidence that *the walk* did not finish, not
  that every root under it is unmeasured. The Full cleanup now re-walks each
  learned root **as its own walk root** and judges it on its own traversal: a
  root that proves is cleaned, a root that does not is reported as unproven,
  and the run exits `1` because the cleanup was partial.

  Two things did not change. A reconciliation that produced **no fresh
  generation at all** still refuses outright, with the same message, because
  there is nothing to prove against. And a *missing* per-root coverage verdict
  still fails closed — an unmeasured root is an unproven root.
- **`cargo cleanme .` is a bounded cleanup of `.`.** It was a usage error
  (exit `2`) because `.` was indistinguishable from the hidden `clean` alias.
  It is now the bounded-root spelling for the current directory, and it is
  spelled `cargo cleanme .` rather than `cargo cleanme clean .`.

### Fixed

**Fifty findings were added to the repository's own defect register**
(`architecture/overview.md` §10) while this release was prepared — it grew from
sixty-one entries at the 0.2.10 baseline (`8b96f86`) to **one hundred and
eleven**. Every fix among them is pinned by a regression test that fails before
the fix and passes after it. The ones a user could hit:

- **An output root inside another package's directory was cleaned.** This one
  broke the repository's first rule — *nothing is deleted on the strength of a
  timestamp; every candidate must first prove exclusive ownership of its
  physical bytes* — and it did so silently: the tool deleted a package's
  **checked-in files** and reported the space it had reclaimed. A covering
  root nested inside a package directory is now never a cleanup target, and
  the cleanup engine re-proves it at the spawn.
- **A direct `cargo cleanme` silently discarded the operator's ROOT.** The
  Cargo-injected token was stripped by *spelling*, and since the ROOT
  positional moved to the root the two are spelled identically:
  `cargo-cleanme cleanme` lost its own root and became a machine-wide Routine
  cleanup — the scope label changed from `explicit` to `routine` and the
  operator's project trees joined the selected roots. The token is now
  identified by launch *context*: Cargo exports `CARGO` to the external
  subcommand it runs, and a direct invocation does not.
- **A CLI `--exclude` spelled through a symlink protected nothing.** The
  configured patterns were canonicalised and the command line's were not, so
  the tree the operator asked to keep was deleted. One canonicaliser now
  serves both.
- **Two human surfaces wrote path text raw.** A directory name carrying a
  control byte could rewrite the line the operator was reading. The scan's
  non-Cargo diagnostics and the binary's own `config path` / `config edit` /
  combined-roots messages all route through the shared escaper now.
- **The cleanup engine's authorization verdict was a prose substring match**
  on a human-readable message, so a directory named `cleanup authorization
  root` flipped the run's exit code. The verdict is a typed `BlockReason`
  now; the message renders the verdict rather than being it.
- **The interactive preconditions were checked after the scope resolution**, so
  a refused `-i` still spawned `cargo metadata` across every resolved root —
  the very work the refusal exists to avoid. They are checked before the scope
  is resolved now.
- **The shared symlink predicate trimmed a trailing backslash on Unix**,
  where `\` is an ordinary filename character, so a real directory named
  `link\` was re-spelled as `link` and the predicate answered about a
  *different* path; and its spelling arithmetic went through
  `to_string_lossy`, so a name that is not valid UTF-8 became a path that does
  not exist. Every caller treats a true answer as "this is a symlink". The
  predicate had no test in the module that owns it; the full matrix now lives
  there.
- **A root `--profile` silently discarded a `clean --package`**, and the run
  exited `0` after doing a *different* destructive action. The pair is
  checked before either is merged, and the cross-level combination is a
  usage error.
- **`before_bytes` contradicted the row's own `detail`** on the fresh-size
  skip: the published size was not the size the decision used. The size the
  decision used is published now, and the wording says "current size".
- **A stale `VISUAL` hid a usable `$EDITOR`.** An explicit path must be
  *runnable*, not merely present.
- **`learned_root_retention_days` was truncated with `as u16`.** The window is
  carried as a `u32` end to end, so the truncation is inexpressible.
- The `--full` alias is no longer advertised in `scan --help`'s usage line or
  in the shell completions; a scope-conflict message names the two flags that
  actually collide; the staging directory is created owner-only, at creation;
  a staging-cleanup failure now claims "the executable was replaced" only
  when the receipt says it was; `UpdateError::Receipt` carries the retained
  backup's path and the rollback failure instead of dropping them; the
  log surface's `diagnostics` and `unresolved` fields agree with the JSON's;
  and the marker memo records both answers, so every source directory is no
  longer read twice.
- **Three cases asserted a path spelling only Linux produces.** The product
  reports a root by its *canonical* spelling — the deepest existing ancestor
  canonicalised and the rest re-appended — but three cases compared that
  against the caller's own spelling. Where the temporary directory does not
  resolve to itself the two differ: macOS's `/var` is a symlink to
  `/private/var`, and Windows canonicalises to a `\\?\` verbatim path. A fourth
  case wrote a literal `my-app/target` where the renderer joins with the
  platform's separator. The product's behaviour is correct and deliberate in
  all four cases; the expectations were Linux-shaped. Each now compares
  against the same resolution the product uses.
- **The hosted lanes never reached the integration suites.** The library's own
  failures abort `cargo test --all-targets`, so the failing cases meant the
  contract suite and the end-to-end suite never ran on macOS or Windows at
  all — and two further cases in the contract suite were waiting behind them
  with the same defect. The four cases are fixed and the whole suite is green
  under a symlinked `TMPDIR`, which is the condition that reproduces macOS.
  The lesson is recorded rather than fixed: a lane that fails early reports
  only the first failure, so a green lane is the only evidence that the later
  targets ran.
- **The generated-artifact gate compared bytes exactly, and the hosted Windows
  lane checks out with CRLF.** The renderer emits LF and git stores LF, but a
  checkout with `core.autocrlf=true` — which the Windows runner has — puts
  CRLF in the working tree, so the comparison reported **all thirteen**
  artifacts as stale, and only there. The comparison is made over the
  normalised text now, so it still fails when the clap model changed and the
  artifact was not regenerated — which is what it is for — and no longer
  fails because of the checkout's line endings. A `.gitattributes`
  (`* text=auto eol=lf`) fixes the root cause as well.

### Documentation

- **The architecture corpus's citations were re-derived against the source.**
  The explicit (`file.rs:N`) and bare (`:N`) citation forms had drifted
  across the sixteen deep dives: the published module sizes, the
  per-platform test census, and the `architecture/overview.md` §10 register's
  own references were all stale. Each is re-derived from the source rather
  than shifted arithmetically, and the counts are now **602 declared / 600
  Linux / 547 Windows / 596 macOS** — the Windows figure build-verified
  again, by cross-compiling the three test binaries for `x86_64-pc-windows-gnu`
  and confirming they carry exactly the 547 derived test names and none of
  the 55 excluded ones.
- **Findings 66-96 are restored to the §10 register.** They had been dropped
  by an earlier re-derivation pass. A record that silently loses half its
  entries is worse than a record that was never written.
- The register now holds **111 findings**, each with its disposition.
- The README, `docs/USAGE.md` and `docs/AUTOMATION.md` describe the scope as
  it is: the working directory *joins* the maintenance scope, and the scope
  only ever grows.
- `plans/output-schema-v1.md` no longer describes a path-escaping behaviour
  the code does not have.

[adr008]: plans/adr/008-accepted-canonical-full-cleanup-spelling-and-proof-scoped-full-gate.md
[m018]: plans/implementation/artifact-discovery-cleanup/m018-proof-scoped-full-cleanup-gate.md

## [0.2.10] - 2026-10-20

### Changed — BREAKING

The bare invocation's **effect** changes in this release: it now covers the
directory you are standing in. The spelling, the JSON contract, the log
line, and every ownership-proof gate are unchanged.

| 0.2.9 | Now |
|---|---|
| `cargo cleanme` in a directory the machine's known roots do not reach cleaned nothing | it cleans the workspace under it — see below |
| `cargo cleanme` inside a directory the known roots already reach | unchanged |
| `cargo cleanme -i` with nothing to select refused as a configuration error (exit `2`) | it says `Nothing to clean.` and exits `0` |

- **A bare `cargo cleanme` now cleans the directory you are standing in.**
  The working directory was a *filter* over a universe that did not contain
  it, so from a directory outside the machine's known roots the run proved
  nothing at all: on the machine that prompted this, `cargo cleanme` in
  `~/.codex` reported `0 would-clean` while `cargo cleanme clean ~/.codex`
  reported four workspaces and 107.15 GiB in the same directory at the same
  moment. The working directory now **joins the maintenance scope** as an
  additional root, so a bare run cleans what is under it — the workspace that
  encloses you and the directory itself. The scope only ever *grows*: the
  working directory is added to the known roots, never substituted for them,
  so a target shared with a project outside the scope still stays `shared`
  and stays inventory-only.

  The working directory joins only when the machine's known roots do not
  already reach it. Standing inside a known root, or in a directory that
  contains one — your home directory, for a scheduler — leaves the bounded
  machine-wide sweep bounded. Sweeping *everything* under your home would
  also sweep your Trash and your package caches, whose abandoned manifests
  cannot be resolved and would block the run: measured on that machine, it
  turned a nine-second sweep of the known roots into a sixty-five-second
  sweep of 264,183 directories that ended blocked on 1,357 unresolvable
  manifests. To sweep a whole directory on purpose, name it:
  `cargo cleanme clean ~`.

  The read-only `cargo cleanme scan --known` inventory covers the same
  universe, so it stays an inventory of what the cleanup would act on. The
  scope label in the JSON envelope is unchanged (`routine`), and
  `selected_roots` carries the actual roots.
- **The interactive selection surface is now a compact finder rather than a
  full-screen list.** `cargo cleanme -i` painted every resolved unit as a row
  in a frame that occupied the entire terminal, so a scope with hundreds of
  workspaces was a screenful to scroll rather than a list to read: there was no
  scroll-position indicator, no paging key, and the absolute path of every row
  took most of the width while the part that distinguishes one workspace from
  another sat at its far end. The frame is now a **bounded page** of at most
  fifteen rows that never outgrows the terminal, and a row is **named** by the
  shortest part of its path that identifies it among the candidates — siblings
  read `project-01`, `project-19`. The reclaimable size is right-aligned so the
  big ones line up, the ownership annotation is dropped entirely when it would
  say the same thing on every row, the gutter marks the cursor and the edges of
  the window, and a key-hint bar names the keys. `PgUp`, `PgDn`, `Home` and
  `End` move through the page. The surface is also the first in the crate to
  render colour; set `NO_COLOR` (or run with `TERM=dumb`) to turn it off. The
  interaction model is unchanged: the NOR/INS modes, the all-toggle row, the
  published key table, and the selection contract all stand.
- **A run that cleaned nothing now says so, in one line, and exits 0.** The
  interactive surface refused an empty candidate list as a *configuration
  error* (exit `2`) while the same scope cleaned without `-i` exited `0` — two
  spellings of one scope disagreed, and an unattended caller could not tell
  "there was nothing to do" from "the command was wrong". Both now print
  `Nothing to clean.` and exit `0`. The same verdict replaces the scope census
  and the summary of zeroes for a human cleanup report that has nothing in it.
  A run that found units and deliberately left them alone still reports every
  one of them: "nothing was selected" never reads as "nothing was eligible".
- **The learned-root omission summary is no longer printed for by-design
  omissions.** A learned root that sits at a known-transient origin — an agent
  worktree, a package cache, a temporary directory — is omitted *by design*:
  the tool would never have cleaned it, so omitting it narrows nothing. That
  summary fired on essentially every Routine invocation, in the tool's error
  shape, naming paths the operator never asked about. A durable learned root
  that has **vanished**, and a root that is no longer a directory, are still
  reported — those are news.

The JSON envelope, the log line, and every exit code other than the
interactive empty case are unchanged.

## [0.2.9] - 2026-10-19

### Changed

- **Scoped proof is the default; out-of-scope blocking was a product
  defect.** The ownership proof now covers the selected scope — the working
  directory anchor for bare/`--known` cleanup, the explicit roots for
  `clean ROOT`, the full system for `clean --full` (which keeps
  whole-system fail-closed blocking). Discovery and grouping still cover
  the whole scope, so cross-boundary output claims still force shared
  output. An unresolvable manifest outside the scope is reported in
  diagnostics and never blocks; an in-scope manifest Cargo itself refused
  is reported, never blocking. Only in-scope byte-capable unknowns block,
  and a scope that proves zero units against any unproven participant
  fails closed. Exits are boundary-scoped: 0 when the boundary is fully
  cleaned, 1 when it is blocked or a unit fails. The never-published
  `--partitioned` flag and the `result.islands` field are removed.

### Fixed (test and release evidence only)

- **A test with an unstated host premise was failing every CI lane.** The
  real-Cargo selector case asserted `Previewed` for a branch whose premise —
  "this host's Cargo is profile-qualified" — it never stated, so it was
  discovered at run time. Because the capability allowlist names exact
  releases, the first patch release of any qualified minor fell outside it
  and the case broke the moment the hosted `stable` moved from 1.99.0 to
  1.99.1. The tool was never wrong: it refuses an unqualified Cargo in the
  safe direction, without invoking a Cargo clean. The case now derives its
  expectation from the product's own capability check and asserts a specific
  outcome per premise, and a new host-independent case pins that a
  `--profile`/`--package` selector reaches Cargo's command line. No product
  behaviour changed and no Cargo version was added to the allowlist.

- **Two manifest-comparison test spellings were wrong on macOS and
  Windows.** The refused-manifest and refused-passenger cases compared
  discovery-canonicalized participant paths against uncanonicalized fixture
  paths with `==`, and one compared a JSON string with `ends_with` on a
  path that carries backslashes on Windows. Both now compare component-wise,
  which holds on every platform. The engine was correct on all lanes; only
  the expectations were wrong.

- **A 1.99 clippy lint.** A doc-comment note was not separated from the item
  it annotated by a blank line, which clippy rejects from 1.99 onward. The
  release builder is pinned to 1.99.0, so this would have failed the release
  build.

## [0.2.8] - 2026-10-15

### Added

- `-i` / `--interactive` presents one row per resolved cleanup unit with its
  reclaimable bytes and cleans only what the operator checks. It is a selection
  surface, not a second deletion path: the choice narrows the candidates and
  the engine re-proves ownership per spawn exactly as in a non-interactive run.
  It refuses to start without a terminal on stdin and stdout, and combines with
  `--dry-run` for a review that spawns no `cargo clean`.

### Changed

- **Bare `cargo cleanme` and `clean --known` now select the cleanup units
  anchored at the working directory.** Root resolution and the ownership proof
  are unchanged: the full Routine scope is still discovered and classified, so
  a target shared with a workspace outside the anchor stays `shared` and stays
  inventory-only. The anchor only narrows which proven units become candidates,
  matching in both directions (the unit's workspace root equals the anchor,
  contains it, or is contained by it). `clean ROOT` and `clean --full` keep
  every resolved unit, because their roots already bound the scope. Units the
  anchor excludes are reported as typed `skipped_outside_selection` rows rather
  than dropped, so "nothing was selected" never looks like "nothing was
  eligible".
- **`scan` requires an explicit selector.** Bare `scan` is now a usage error
  (exit `2`); Full machine reconciliation is `scan --all` (short `-a`), so the
  only operation that may expire learned roots is never one keystroke from the
  front door. `scan --full` remains accepted as a hidden alias of `--all`.
  `scan ROOT` and `scan --known` are unchanged.

## [0.2.7] - 2026-10-13

### Fixed

- A cleanup blocked on unresolved ownership now names the blocked manifests in
  human output (up to five, with stage and reason) instead of printing only a
  count, plus a remediation hint for nested crates that believe they are in a
  workspace. JSON (`unresolved_participants`) and `--format log` are unchanged.
- Failed Cargo workspace lookups now retain a bounded, sanitized excerpt of
  several stderr lines, so causes commonly printed after Cargo's generic first
  line are visible. The unresolved-manifest ledger and cleanup blocking behavior
  are unchanged.

## [0.2.6] - 2026-10-12

### Fixed

- Symlink checks no longer miss the trailing-slash spelling. `symlink_metadata`
  follows the final component when a path ends in `/`, so `clean` roots,
  scan roots, authorization roots, and declared output roots with a trailing
  slash are now judged as symlinks exactly like without one.
- An output directory that cannot be inspected (permission, I/O) is no longer
  folded into "does not exist". It reports as existing with no provable
  physical identity, so grouping marks the workspace uncertain instead of
  letting a sibling claim exclusive ownership over bytes it may share.
- The affected covering roots are re-proven immediately before every
  `cargo clean` spawn with the same gate the final proof uses; a symlink swap
  in that window now skips instead of spawning.
- Cleanup change detection no longer falls back to a lexical compare when an
  identity cannot be resolved. Unresolvable member, target, or build-dir
  identities fail closed as ownership-unproven, and roots that stop resolving
  between validation and collapse are an error rather than a silent narrowing.
  Two absent identities for the same logical output compare equal instead of
  unproven; only a present-but-unresolvable side, or an existence flip between
  validation and proof, fails closed.
- Proof skip codes are assigned at the proof site instead of parsed out of the
  prose, so message edits cannot silently change the machine contract. The
  unit gate and the proof now agree, and external-ownership failures report
  `skipped_ownership_unproven` instead of `skipped_unauthorized`.
- `config edit` maps an editor failure to exit `1` under the documented
  `0/1/2` contract; the editor's own status stays visible in the diagnostic
  prose instead of becoming our exit code.
- Post-rewrite glob validation names the list that actually failed:
  `scan.ignore` errors say `invalid scan ignore glob`, and only
  `cleanup.policy` include/exclude errors say `invalid cleanup policy glob`.
- `update --dry-run` reports an already-current binary and a newer local
  build with distinct messages instead of sharing one branch, so "newer than
  published" is never misread as "already at the latest stable version".
- A cleanup blocked mid-run keeps its completed unit rows in human output
  instead of printing only the block notice, and `--format log` counts
  reclaimed bytes from executed units only.
- Unresolved-manifest stages are recorded where the lookup fails instead of
  inferred from message substrings, so the cleanup ledger stage cannot drift
  when diagnostic prose changes.
- Selector runs keep `output_union_before_bytes` populated with the measured
  whole-output bytes in both JSON and the human "output-union before" line.
  Only `before_bytes` and `selector_estimate_bytes` read `null` under a
  selector, because selector-specific bytes are unknown; the union is whole-
  output context, never the selector's reclaimable estimate.
- Removed a stale duplicate `## [Unreleased]` section that repeated the
  already-released `0.1.3` notes, and added the missing per-version release
  links.
- Automatic Routine scope hygiene now also excludes macOS platform caches
  (`~/Library/Caches`, `~/Library/pnpm`), the `~/Downloads` drop zone,
  shared-temp aliases (`/tmp`, `/private/tmp`, `/var/tmp`), and system
  software locations (`/usr/local`, `/opt`). Full discovery inventory is
  unchanged; only Routine learning and admission narrow, which is fail-safe.
  Missing automatic roots at known-transient origins are reported as
  non-maintainable rather than merely unavailable; durable locations keep the
  unavailable label. Symlink and unreadable roots still block.
- Cargo workspace resolution now runs in bounded-parallel bulk phases (up to
  4 concurrent read-only `locate-project` / `metadata` spawns): every manifest
  is located once, one metadata runs per located workspace root, and
  per-manifest decisions replay sequentially over the results. Coverage sets,
  diagnostics, workspace order, and the unresolved ledger are unchanged; only
  `cargo_locate_calls` grows (one locate per manifest instead of skipping
  locates for already-listed members), since that skip serialized the whole
  phase. Measured on a 1,151-manifest Routine scope: 37.5 s → 15.7 s with
  identical resolved/unresolved counts.

## [0.2.5] - 2026-10-09

### Fixed — discovery and maintenance scope

- Full traversal errors without a child path are now reported as bounded,
  unknown-location coverage loss instead of being attributed to the selected
  root. A partial Full inventory keeps positive manifests but does not publish
  a complete learned-state generation and exits 1.
- Only Cargo-resolved workspaces in durable developer locations contribute new
  automatic Routine roots. Recognized Cargo/npm/Go caches, Trash, temporary
  trees, `node_modules`, and transient Codex worktrees remain visible to Full
  discovery but are omitted from Routine selection; explicit scans remain
  available.
- Cleanup now resolves discovered manifests before returning an incomplete
  discovery block, so reported workspace and cleanup-unit counts reflect work
  actually attempted. Discovery uncertainty still blocks the whole cleanup
  scope and produces no `cargo clean` spawn.

## [0.2.4] - 2026-10-08

### Fixed — discovery and cleanup scope

- **A deleted, automatically learned scan location no longer aborts otherwise
  safe Routine maintenance.** Bare `cargo cleanme` failed with
  `invalid scan root <path>: No such file or directory` when a previously
  learned directory — for example a removed worktree — no longer existed, and
  no other root was processed. Automatically seeded and learned roots are now
  admitted by provenance before any collapse: positively absent (`ENOENT`) and
  positively non-directory roots are omitted from the current invocation with
  a bounded diagnostic, while symlinks (never followed, including broken
  links) and unreadable/indeterminate roots block the run with a typed
  whole-scope report instead of a fatal error. Explicit roots (`scan.root`,
  `scan ROOT`, `clean ROOT`) keep strict fatal semantics, every destructive
  candidate is still proven against one fresh combined ownership universe with
  a late pre-spawn recheck, Routine omission never rewrites learned state,
  and a complete certain Full reconciliation now prunes definitively
  nonexistent learned directories independent of retention.

## [0.2.3] - 2026-10-07

### Fixed — distribution

- **The POSIX installer reported success while a new terminal could not find the
  binary.** `packaging/install.sh` installs a normal user account's copy into
  `$HOME/.local/bin`, which is *not* on `PATH` by default on a stock macOS
  account. The installer detected that, printed `export PATH=…` for you to run
  yourself, and exited 0 — so a first install left a working binary that a newly
  opened terminal could not resolve until the user performed the printed step by
  hand.

  The installer now appends one bounded, guarded block to a single startup file
  **after** the verified binary is in place, so a future shell works without
  manual work:

  ```sh
  # >>> cargo-cleanme installer PATH >>>
  case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *) export PATH="$HOME/.local/bin:$PATH" ;;
  esac
  # <<< cargo-cleanme installer PATH <<<
  ```

  It is idempotent, so re-running the installer adds nothing. The block is
  removed by deleting the markers and everything between them.

  The installer **cannot** change the `PATH` of the shell that invoked it — a
  piped child cannot mutate its already-running parent — so it still prints the
  export line for the current shell. Open a new terminal, or paste it yourself.

  Which file is used: `$ZDOTDIR/.zshrc` when `ZDOTDIR` is an absolute path and
  `$HOME/.zshrc` otherwise for zsh; `$HOME/.bashrc` for bash on Linux; and on
  macOS the first existing file among `$HOME/.bash_profile`, `$HOME/.bash_login`,
  `$HOME/.profile`, else a new `$HOME/.bash_profile`, because Terminal there
  starts a login shell.

  Nothing is written when it should not be: a `--dir` destination (your explicit
  choice), a root/system install, a shell that is not zsh or bash, an unset or
  invalid `ZDOTDIR`, or a target that is a symlink, a directory, a FIFO, or
  unwritable. The installer never sources, evaluates, or command-substitutes the
  file it writes, never creates a directory to drop a dotfile into, and never
  follows a symlink. A failed write prints the manual step and leaves the
  already-verified binary installed — it never rolls a working installation back
  because a dotfile could not be appended.

- **`--no-shell-profile` is new, and `--no-path` now suppresses more than it
  did.** `--no-shell-profile` installs the binary and prints the manual PATH
  guidance but writes no startup file. `--no-path` is the broad opt-out: no
  startup-file change *and* no PATH output. That is a deliberate strengthening
  for existing scripted callers — one that already opted out of PATH handling
  will not acquire a new startup-file mutation after upgrading.

  `install.ps1` and all Windows environment-variable handling are unchanged.

  Qualified by a fixture suite that asserts the state transition rather than the
  presence of guidance text (the earlier assertion passed on a printed
  instruction), each case shown to fail against a mutated wrapper, plus a hosted
  macOS lane that starts a fresh `zsh` with a fixture-owned `HOME` and asserts
  it resolves the exact installed binary — and asserts the same shell does *not*
  resolve it when the profile entry is removed.

## [0.2.2] - 2026-10-07

### Fixed — matching

- **A config `exclude` naming a directory with `[` or `]` in its canonical path
  did not exclude it on Windows.** The canonical rewrite that makes a
  symlink-spelled pattern work was gated on an escape it could not produce:
  `escape_glob_literal` rejected `\`, and every canonical Windows path contains
  one, so on Windows the rewrite never ran at all. A directory named
  `real[abc]` — legal on NTFS — was therefore spliced in unescaped and read as a
  character class, so the pattern stopped matching the tree the user named.

  **Read this if you use `exclude` on Windows:** an exclusion that silently
  fails is the direction that matters. A project you excluded could still be
  cleaned. Every other guard is unchanged — cleanup is still opt-in, still
  `cargo clean` through Cargo, still gated on an ownership proof — but your
  stated boundary was not being applied. This has been true since before 0.1.0.

  Three things were wrong together, and all three are fixed. The canonical
  spelling is now normalized to `/` before it is escaped, because that is how
  `globset` spells a candidate on every platform: `Candidate::new` normalizes
  candidate separators, and with `backslash_escape` off a `\` in a pattern is
  compiled to a `/` as well. A Win32 verbatim prefix (`\\?\C:\…`), which
  `fs::canonicalize` can return, is stripped — it is an API artefact rather than
  part of the path, and its `?` is a glob metacharacter. And a trailing `\` is
  treated as a dangling escape only where `\` actually escapes, so the ordinary
  `C:\dev\proj\*` is rewritten instead of refused.

  A `{` or `}` in a canonical name still has no escapable form and is left as
  written. `scan.unignore` is a literal path by design and is still spliced
  unescaped. Existing patterns that contain no backslash and no brace are
  byte-identical after the rewrite, so no configuration needs changing.

  Covered by a Windows-lane test that builds a real bracketed directory, a
  junction alias and a `config.toml`, plus an every-lane test that pins the
  Windows spelling and asserts — in the same test — that the unescaped reading
  misses the named tree and matches a sibling. `docs/USAGE.md` now states the
  rule and its platform scope.

## [0.2.1] - 2026-10-06

### Security

- **0.2.0 is yanked.** Two destructive defects shipped in 0.2.0 and were found
  by post-release interrogation, not by the tests. It could delete files it did
  not own, and it reported `status=ok` with exit `0` when it did. Yanking stops
  new `cargo install` resolution from selecting it; existing installations and
  lockfiles are unaffected. Every earlier release remains unyanked — their other
  behaviour was correct, and a yank would have misdescribed them. See
  [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md#known-defects-by-version)
  for what to check if you ran 0.2.0.

### Fixed — safety

- **`--dry-run` before the subcommand no longer deletes.** `cargo cleanme
  --dry-run clean ROOT` — the spelling Cargo itself passes, and the one users
  type — parsed cleanly, discarded the flag, and ran a real `cargo clean`,
  reporting `status=ok` and exit 0. The root-level flag is now honoured on the
  `Clean` and `Update` arms wherever it appears. `cargo cleanme --dry-run update`
  reached `run_update(false)` by the same route. The root flag is still not
  `global = true`, because that would collide with `update --dry-run`'s own
  argument id; `invocation()` reconciles the two instead. When a root
  `--dry-run` meets `clean --cargo-preview`, simulation wins: it is the mode
  that spawns no Cargo process at all.

- **A second workspace's source tree inside a covering root is no longer
  deleted.** The source-disjointness check consulted only the group's own
  owner's members. An outer workspace whose output directory was not literally
  named `target`, containing a real nested project, was classified `PrivateBounded`
  and cleaned — destroying the inner project's `Cargo.toml`, `Cargo.lock`,
  `src/`, and `.cargo/config.toml` with exit 0 and no diagnostic. The check now
  walks every resolved workspace's members, and the preflight proof independently
  refuses when another workspace's source tree lies inside the cleaned region.
  The diagnostic text is now "contains a workspace source tree" rather than "is
  the workspace source tree", because the tree need not be the owner's.

### Fixed — correctness and reporting

- **On macOS, the `/usr/local` root is actually walked again.** The platform
  policy lists `/usr/local` as an exception to the `/usr` prune, and both halves
  of that exception were missing: the canonical collapse folded `/usr/local`
  into `/`, and — had it survived — `entry_is_within` matched on `parent_path`,
  so the `/usr` prune covered every entry below the `/usr/local` root.
  Composition now protects a root that sits strictly inside a global-only prune,
  and the prune exempts a walk root strictly inside it. The certifying test
  asserted on a private pre-collapse helper and so passed while production
  walked nothing; it now calls the production composition.

- **Cargo's stderr is reported on the two failure paths.** A manifest that
  `cargo locate-project` or `cargo metadata` refused produced a bare label —
  `cargo locate-project failed` — with no way to learn why a project was missing
  from every report. Both now carry a bounded first line of Cargo's stderr, the
  same way the adjacent "could not start" and "cannot parse" paths already did.
  No safety impact: these projects were refused, never deleted.

- **`--format log` emits a line for `config` and `update`.** `op` is documented
  to admit both, but neither had a `Log` branch, so `--format log config path`
  printed a raw path on stdout and `--format log config show` printed the config
  file — exactly what the format promises never to retain. Both now report the
  action; the content is still available in human and JSON form.

- **Config glob metacharacters can no longer be injected by the canonical
  rewrite.** `load` validated each pattern and then spliced the canonical
  spelling of its prefix in unescaped, so a directory named `real[abc]` reached
  through a symlink turned `link/*` into a character class: the rule stopped
  excluding the tree the user named and began excluding two they never wrote
  down. The canonical spelling is now bracket-escaped, spellings with no portable
  escape are left untouched, and the rewritten patterns are re-validated.
  `scan.unignore` is a literal path by design and is still not escaped.

- **Duplicate learned roots are folded.** A workspace with N members
  contributed N observations resolving to one root, and the containment collapse
  started at the parent, so the identical path was published N times. Behaviour
  was inert (both consumers dedup first); the state file is what an operator
  reads to judge whether the tool "knows" their projects.

- **`active_skipped` counts what it claims to.** It counted *workspaces* while
  `stats_line` compares it against `groups_measured`, so a workspace owning two
  skipped groups reported `active_skipped=1`; every skip counter is now
  per-group, like the rest of that line. `has_artifact_entries` returning `None`
  for EACCES/ELOOP is still folded into `MissingOutput` rather than reported as
  unreadable — fail-safe (the group is skipped, never deleted), already recorded
  as a deliberate trade-off in `architecture/07-workspace.md`, and changing it
  needs a new reason code.

### Changed — internal

- Four `u128 → u64` truncating casts on user-visible timing counters now call
  `domain::elapsed_nanos`, the last inconsistent users of a rule the crate states
  in `domain.rs`.
- `update`'s `cleanup` returns its failure instead of discarding it. A staging
  directory that survives removal (up to 128 MiB) is now reported rather than
  papered over with `updated to <v>` and exit 0.
- `staging_dir` uses `fs::create_dir`, so "this never adopts an existing
  directory, it fails instead" is now what the code does rather than what the
  comment says; the test fixture no longer pre-cleans the hazard its subject
  should refuse.
- First-use config creation falls back to an exclusive `create_new` publish when
  the filesystem has no hard links (FAT32/exFAT, some CIFS mounts, WSL `/mnt/c`),
  which previously made every command fail at startup. The never-overwrite-a-
  concurrent-winner guarantee is kept; crash-atomicity of the contents is the
  thing traded away, and a truncated config is refused rather than read as
  defaults.
- The cleanup progress bar is cleared on the failure path too: `BarState::drop`
  finishes a bar rather than clearing it, so a `?` that returned first left a
  retained line above the error message.
- Traversal: the nested-repository probe is one shared, memoised definition
  instead of four duplicated `read_dir` closures; the physical-group index is
  built once per group set instead of once per workspace; and the
  owns-a-non-empty-group test is a single pass instead of a scan per workspace.
- Corrected stale documentation: `AGENTS.md`'s line count, release count, and
  test counts; its blanket "all 17 scripts take `--self-test`" claim, which was
  true of 11; the second provenance gate in `update.rs`, which is unreachable
  defence in depth rather than the gate that decides; a comment citing a test
  that does not exist; `HostUnsupported`'s doc comment; the
  `distribution.toml` test, which panicked on a published crate that does not
  ship that file; and the `TERM=dumb` progress test, which asserted on a
  function that returns false in CI regardless and so passed with the branch it
  claimed to cover deleted.

## [0.2.0] - 2026-10-06

### Changed — BREAKING

- **`cargo cleanme` is now the canonical maintenance command, and it cleans.**
  Bare invocation was a read-only Routine scan; it is now a Routine cleanup over
  the maintenance scope through the same combined-root safety engine
  `clean --known` already used. Every candidate must still prove exclusive
  ownership of its bytes, and that proof is repeated immediately before each
  `cargo clean`. Deletion is still always `cargo clean`; cargo-cleanme never
  removes a directory itself.

  | 0.1.x | Now | Same behaviour? |
  |---|---|---|
  | `cargo cleanme` | `cargo cleanme scan --known` | yes |
  | `cargo cleanme scan --full` | `cargo cleanme scan` | yes |
  | `cargo cleanme clean R --dry-run` | `cargo cleanme clean R --cargo-preview` | yes |
  | `cargo cleanme clean R --dryrun` | `cargo cleanme clean R --dry-run` | yes |
  | `cargo cleanme clean R --yes` | `cargo cleanme clean R` | yes |

  `--dry-run`, `--dryrun`, and `--yes` conflict pairwise on purpose.

- **`--dry-run` now means simulation, not Cargo preview.** `cargo cleanme
  clean --dry-run` used to invoke `cargo clean --dry-run --verbose`; it now runs
  the complete decision, proof, and reporting path and spawns **no**
  `cargo clean` process of any kind. Cargo's own preview is reachable as
  `cargo cleanme clean --cargo-preview`. Simulation is not a weaker mode: it
  passes the same completeness and final-proof gates as a real cleanup, so it
  remains the right mode for testing a change to those gates.

- **`clean` now defaults to Execute.** `--yes` is retained as a hidden alias
  that prints nothing.

- **Rootless `scan` is now Full and no longer needs `--full`.** A configured
  `scan.root` is *not* consulted by a rootless scan, so configuration cannot
  silently narrow the canonical reconciliation command. `scan --full` is
  retained as a hidden alias for the old spelling. `scan --known` is the
  read-only Routine inventory, and `scan ROOT` remains the explicit bounded
  scope. `ROOT` with `--known`/`--full`, and `--known` with `--full`, are usage
  errors.

- **`--dryrun` and `--yes` are hidden.** Both remain accepted on `clean` as
  aliases for the canonical `--dry-run` and default Execute modes. They create
  no fourth mode and print nothing, so an unattended run stays quiet.

### Added

- **`--format log`: one bounded ASCII summary line for unattended runs.** A
  scan or cleanup emits exactly one line on stdout — `op`, `status`, `scope`,
  `mode`, a typed `reason=` code when blocked, and counts — at most 384 bytes,
  with no paths, no Cargo stderr, and no progress output. Progress is disabled
  and per-diagnostic stderr fan-out is suppressed; `--stats` remains an opt-in
  stderr override. This is an operational summary, not a machine contract:
  `--format json` remains the complete versioned one.

  → [docs/AUTOMATION.md](docs/AUTOMATION.md) for the field list, a worked
  greggd configuration, scheduler-neutral alternatives, and exit-code triage.

- **A typed reason code for a scope block.** A blocked cleanup scope now carries
  `ownership_unproven` or `incomplete_discovery` alongside the prose a human
  reads, so an unattended log line can be grepped and alerted on without
  matching English text. JSON is unchanged and still reports the prose.

### Fixed

- **A configured `scan.root` made `clean --known` a silent no-op.** With
  `scan.root` set, the maintenance scope resolved to that root as an explicit
  override, and cleanup then discarded it and ran with no roots at all,
  reporting a successful zero-result cleanup of nothing. It now cleans exactly
  the root the scope resolved to. Bare maintenance, `clean --known`, and
  `scan --known` all share one scope resolution.

- **`clean --full` returned the scan's exit code silently.** An incomplete Full
  reconciliation now aborts cleanup with a typed configuration error instead of
  returning a bare non-zero code that looked like a cleanup failure.

- **`clean --full` could emit two JSON documents on stdout.** The scan run to
  refresh learned state wrote its report ahead of the cleanup report. It is
  suppressed again, so one invocation still emits exactly one document.

- **`scan.unignore` re-admitted every sibling under a literally ignored
  directory.** With

  ```toml
  [scan]
  ignore   = ["/home/you/projects/archived"]
  unignore = ["/home/you/projects/archived/keepme"]
  ```

  and both `archived/keepme` and `archived/other` present, discovery reported
  **2** manifests instead of 1. The walk decided each directory on its own text
  alone, so an `unignore` below an ignored directory forced the walk back in —
  and a sibling that did not itself match the ignore pattern came in with it.
  Append `/**` to the `ignore` pattern to work around it.

  The walk now carries the excluded state a directory inherits from an ignored
  ancestor: the ancestor is entered only as far as the exact `unignore` path
  requires, and every other branch beneath it is refused. `keepme` and any
  projects nested beneath it are discovered; `other` is not.

  **0.1.6 and earlier are affected** and keep the broader behaviour. The `/*`
  and `/**` forms work on every release and are unchanged. No configuration
  migration is required — configurations using a literal ignored ancestor with an
  exact `unignore` simply become narrower, which is what they asked for.

  Scope selection is the only thing that changed. Ownership resolution,
  authorization, activity, marker, and final cleanup proof are untouched, and an
  explicit scan root still bypasses `ignore`/`unignore` entirely.

- **`cargo cleanme update` could replace a binary that Cargo owns, because an
  unreadable Cargo record read as "no record".** The updater asked its Cargo-home
  bookkeeping for the installed version and got back `None`, which meant four
  different things at once: no record, unreadable record, malformed record, and a
  good record that simply does not mention this package. It could not tell "Cargo
  says nothing here" from "I could not read what Cargo would have said" — so a
  record that failed to parse fell through to hashing the binary, and the
  installation was classified **self-managed**, which is the classification that
  authorizes replacement. `cargo install --list` and uninstall bookkeeping were
  then left describing a version the file no longer had.

  A state that means *I could not find out* is never read as a state that means
  *there is nothing there*. Unreadable, malformed, unsupported, and
  non-UTF-8 evidence is now reported as **uncertain** and refuses the update,
  naming the reason. A mutating run on forbidden provenance now refuses **before**
  any registry request is made, so a refused update contacts crates.io zero times.
  Positive self-managed evidence — exact SHA-256 of the current bytes, revalidated
  under Eggup's mutation lock immediately before replacement — is unchanged.

  **0.1.6 and earlier are affected**; C017 is the same defect reached by a
  different route (a `.crates.toml` schema no current Cargo writes), disclosed
  there and in `docs/TROUBLESHOOTING.md`. If your binary was replaced
  unexpectedly, reinstall it with `cargo install cargo-cleanme --locked`.

- **Concurrent first use could fail on Windows with "Access is denied."** On the
  first run that creates `config.toml`, the file is staged under a temporary name
  and published with a single hard link, so exactly one racer should win. The
  retry logic tolerated exactly one spelling of "somebody already has that name":
  `AlreadyExists`. POSIX always reports that. **Windows reports `PermissionDenied`
  for a file another thread is still creating** — the name is reserved before its
  metadata is committed — so the losing threads never advanced to their next
  attempt and the first run returned a hard error. One racer failing is enough to
  fail the caller, so `scan` could exit non-zero because an editor, a shell
  prompt, and a CI step reached the config at the same instant.

  The staging name is now unique **within the process**, so the collision is
  removed rather than tolerated: production code no longer has to treat an
  ambiguous `PermissionDenied` as "try again". Every racer succeeds and the
  published bytes are one complete template.

### Fixed (test and release evidence only)

- **`cargo cleanme update --format json` had no contract evidence at all.**
  It is the one machine-readable surface that does not use the shared envelope,
  and nothing asserted its schema, its dry-run/changed semantics, its provenance
  code, or its stdout shape. The document is unchanged — this is the test and
  the seam, not a schema change — but it is now pinned, and the binary prints
  the same bytes the tests hold.

- **The installer-contract release guard could not prove it could fail.** Every
  other contract checker shipped a `--self-test` that requires it to reject a
  broken input; this one had no argument parsing at all, so its green was a
  statement about the current tree and never about itself. It now runs against
  isolated fixtures and must reject each defect class it claims to guard, for
  the intended reason. CI, the release-drift guard, and `release-check.sh` all
  run that self-test before the check. No installer or release contract changed.

## [0.1.6] - 2026-10-05

This release changes no product behavior. It exists so that the fix shipped in
0.1.5 can be exercised against two real published releases.

0.1.5 refuses to replace a binary that Cargo owns, but proving that a published
binary does so requires an installation that is *behind* the published version:
when a Cargo-managed binary is already current, the tool reports "already at the
latest stable version" and never reaches the ownership check, because there is
nothing to do. 0.1.6 supplies that missing condition, exactly as 0.1.4 supplied
it for the 0.1.3 updater fix.

If you are on 0.1.3 or later, you can reach this release with:

```sh
cargo cleanme update
```

## [0.1.5] - 2026-10-05

This release fixes the only defect in the 0.1.x line that could **change a file
it did not own**.

### Fixed

- **`cargo cleanme update` could replace a binary that Cargo owns.** A binary
  installed with `cargo install --root DIR` — the form every hermetic install
  script, CI job, and container image uses — was not recognised as
  Cargo-managed, because detection only ever looked at `$CARGO_HOME/bin`. The
  binary was therefore treated as a self-managed installation and **overwritten
  in place**, with no warning and exit status `0`. Afterwards `cargo install
  --list` reported the old version for a file that no longer had it, so
  `cargo upgrade` and `cargo uninstall` could no longer do their jobs.

  Reproduced against published v0.1.3:

  ```sh
  cargo install cargo-cleanme --version 0.1.3 --locked --root /tmp/root
  /tmp/root/bin/cargo-cleanme update --no-progress
  # cargo-cleanme: updated to 0.1.4      (exit 0; the file is now the release asset)
  # /tmp/root/.crates.toml still records 0.1.3
  ```

  `cargo cleanme update` on such an installation now refuses, leaves the bytes
  untouched, and prints the command that is actually correct:

  ```sh
  cargo install cargo-cleanme --locked --force
  ```

- **Cargo-managed installations were refused for the wrong reason.** The
  `.crates.toml` parser read a `[packages.<name>].vers` schema that no current
  cargo emits; cargo writes a flat `[v1]` table keyed by the full spec string. The
  parse therefore always failed, and a genuinely Cargo-managed binary was told to
  "reinstall with the published installer" — the exact provenance confusion this
  check exists to prevent.

  In this release a current Cargo-managed binary that is already up to date still
  reports "already at the latest stable version" instead of a refusal. Nothing is
  downloaded or written in that case, so it is safe; it is noted rather than
  changed.

### Known issue in earlier releases

v0.1.0 through v0.1.4 all carry both defects above. A Cargo-managed installation
on those versions can be silently replaced by `cargo cleanme update`. Upgrading
to 0.1.5 fixes it; `cargo install cargo-cleanme --locked` is the safe way to
move, since that route never overwrites a file it does not own.

## [0.1.4] - 2026-10-05

This release changes no product behavior. It exists so that the self-update
**commit** path can be exercised against two real published releases.

`0.1.3` fixed the updater, but proving a fix requires a released binary that
carries it *and* a newer published version to update to. Until 0.1.3 there was
no such pair, which is why the defect survived: the live commit path had never
succeeded in any published version, and no fixture could see it. 0.1.4 supplies
the missing half of that pair.

If you are on 0.1.3 or later, you can now reach this release with:

```sh
cargo cleanme update
```

## [0.1.3] - 2026-10-05

This release carries two defect fixes found after v0.1.2 was published. Both were
found by the post-release corrective line's own evidence work, not by a user
report: the relative-root defect by a release validator that had been green on
every CI lane, and the self-update defect by the live updater rehearsal.

### Fixed

- **`cargo cleanme update` could never complete a real commit.** The identity
  check ran the downloaded candidate with no arguments, so it compared the
  binary's default routine-scan report against a version string that can never
  match. The check therefore always failed — and, before failing, performed a
  filesystem scan of the whole machine. The transaction aborted safely every
  time: the live binary was left untouched and the error named the reason, so
  nothing was ever corrupted. But the feature had never worked in any published
  version, including `0.1.2`.

  Fixed by invoking the candidate with `--version`, which is bounded and
  produces exactly the identity the validator requires.

  The commit-path test fixture could not detect this: its candidate stub printed
  the identity for *any* invocation, so it could not tell a correct `--version`
  call from the argv-less one production actually made. The stub now answers only
  for `--version` and writes to stderr otherwise, exactly as the real binary
  does, so dropping the argument again turns the commit-path tests red. A fixture
  that accepts every input asserts nothing about the input.

- **A relative scan root resolved zero Cargo workspaces.** `cargo cleanme scan
  some/dir` reported no groups and exited 0, because the relative manifest path
  was passed to Cargo with the child's working directory set to that manifest's
  own parent, so the path did not resolve. The absolute spelling of the same
  directory was correct. The failure direction was fail-safe — a degraded scan
  reports *less* reclaimable space, so `clean` deleted less, never more — but it
  could read as a false all-clear.

  Relative and absolute roots now produce identical counters, groups, and bytes.
  The workaround noted in the `0.1.2` notes is no longer needed.

### Upgrading

Self-update works from this release onward. If you are on `0.1.1` or `0.1.2`,
`cargo cleanme update` cannot reach any version, so upgrade with Cargo:

```sh
cargo install cargo-cleanme --locked --force
```

or download the `0.1.3` asset for your platform from the release page.

## [0.1.2] - 2026-10-04

This is a deliberately small qualification release. It changes no product
behavior: every change is to test evidence, release reproducibility, and the
release record. It exists so the live self-update path can be rehearsed against
a real public release, which was impossible while `0.1.1` was both the newest
publication and the first version containing a working updater.

### Changed

- The release builder is pinned to one exact Rust release, `1.99.0`, on all five
  contracted targets. It was `stable`, so each rebuild of a tag could have used a
  different compiler. `1.99.0` is the version that built and qualified `v0.1.1`,
  so the pin records an already-proven input rather than changing one. This is
  **not** an MSRV change: the declared MSRV remains `1.89`.

- A release tag is now bound to the source identity in the tree. The tag's
  version, `Cargo.toml`, `Cargo.lock`, the revision the tag points at, and a
  changelog entry must all agree before a release is staged. A stale or mistyped
  tag previously resolved cleanly and would have staged a draft whose tag and
  asset names disagreed with the version the binary reports.

- `scripts/release-check.sh` accepts the release tag as an argument and runs the
  identity gate, so the pre-publication gate and the tag are checked together.

### Fixed (test and release evidence only)

- The release-candidate smoke validator accepted a scan that discovered zero
  manifests and ignored diagnostics, so it reported a healthy candidate while the
  product's own Cargo integration was failing. It now asserts the exact manifest
  count, rejects any Cargo diagnostic, and probes the real Cargo first so a
  broken lane is reported as a lane failure rather than a product failure.

- The installer fixture cases for a missing binary, a missing Cargo, and a Cargo
  run that produces nothing asserted only a non-zero exit. A dead fixture server
  or an unrelated failure satisfied them. They now assert the wrapper's own
  diagnostic, so they prove the branch under test is the branch that ran.

- The two `cargo cleanme` cases no longer assume that Cargo resolves the binary
  they staged on PATH. The staged binary is resolved and compared before the
  behaviour assertions, and the resolution probe reads the child's environment
  rather than the test process's.

- A case that could not run — an unwritable-directory case running as root — is
  now reported as a skip instead of `ok`, and a host on which no installer block
  can run exits non-zero rather than reporting a green run that qualified
  nothing.

- A release validator with no `readelf` available no longer lets the glibc floor
  pass as "no version info found", and a failed `cargo tree` no longer records a
  dependency count of zero.

### Known limitations

- A known defect is **not** fixed in this release: an explicitly relative scan
  root (`cargo-cleanme scan some/dir`) silently resolves zero Cargo workspaces
  and reports no groups, because the relative manifest path is passed to Cargo
  with the child's working directory set to that manifest's own parent. The
  absolute spelling of the same directory is correct. The failure direction is
  fail-safe — a degraded scan reports *less* reclaimable space, so `clean` deletes
  less, never more — but the result can read as a false all-clear. Tracked as
  C015; use an absolute path until it is fixed.

## [0.1.1] - 2026-10-04

### Fixed

- `cargo cleanme update` could not reach the version authority. The production
  transport was `eggup-curl`, whose `CurlConfig` in 0.1.2 exposes no
  User-Agent seam and whose adapter clears the child environment, so every
  request went out as `curl/x.y`. The crates.io registry answers **HTTP 403** to
  any non-descriptive User-Agent, so `update` always ended in a transport
  failure. It now reports already-current correctly against the live registry.

  This was found by the 0.1.0 release smoke, not by the test suite: the fixture
  suite never talks to the registry, so no unit or fixture test could have
  caught it. The 19 updater tests were all green while the feature was
  non-functional in production.

  The transport is now `eggup-eggfetch`, the already-published Eggup transport
  whose `EggfetchConfig` has the `user_agent` seam the requirement needs. The
  curl path is not kept as a fallback: a fallback that cannot reach the
  authority is a second way to fail for no benefit.

- `cargo cleanme update` could offer to **downgrade** a build that is newer than
  the published release. Once 0.1.1 was published, a 0.1.1 install would have
  compared 0.1.1 against 0.1.0, taken the "newer version available" branch, and
  replaced itself with the older binary. The registry is the version authority
  for releases, not for a build that was never published, so a build newer than
  the published stable version now stops with a refusal instead of an offer.

  This was also found by the release smoke, for the same reason as the 403: the
  fixture suite drives a transport that always answers, so it could not express
  a registry that reports an older version than the one running.

- The release consumer validator now runs on every CI lane. It previously ran
  only inside the release workflow, so a Windows-only defect in the validator
  stayed invisible until a release was attempted.

### Changed

- The self-update transport is now an embedded HTTP/TLS stack rather than the
  external `curl` executable. This is a real cost and is not hidden:

  | Measurement | 0.1.0 (curl) | 0.1.1 (eggfetch) |
  |---|---|---|
  | Release binary | 5,420,664 bytes | 12,125,624 bytes |
  | Normal dependencies | 82 | 177 |

  `curl` was originally chosen because it is much smaller, and that reasoning
  was correct about size and wrong about qualification: a transport that cannot
  perform the required transaction is not a cheaper transport, it is a broken
  one. The original footprint argument should not have been used to close the
  question before a live registry request had ever been made.

### Known limitations

- `update` requires no external HTTP client now, but the binary is roughly twice
  the size it was. On a size-constrained platform this is the wrong trade and
  the updater should be a separate optional binary instead; that is registered
  as a follow-up, not resolved here.
- The bounded upstream gap is recorded rather than worked around: `eggup-curl`
  0.1.2 cannot set a User-Agent, so curl cannot be a viable production
  transport for any registry-backed updater. That request is named in the M010C
  closure record.

## [0.1.0] - 2026-10-04

Initial distribution-ready release candidate. Nothing in this entry is
published yet.

### Added

- Eggpack producer contract under `release/eggpack/`: the static distribution
  contract, build/qualification bindings, per-target consumer validator, GitHub
  runner policy, draft template, install policy, installer presentation, and a
  *derived* reusable workflow shape. The shape is generated from the other
  inputs by `scripts/gen-release-workflow-shape.py`, so it cannot drift into a
  second copy of producer facts.
- Eggpack-generated `release-binaries.yml` release workflow covering
  `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`,
  `x86_64-apple-darwin`, `aarch64-apple-darwin`, and
  `x86_64-pc-windows-msvc`, with a draft-only staging job. The workflow stages
  a draft; it never publishes, clobbers, or requests `id-token`.
- `release-drift.yml` CI job that installs Eggpack at a pinned Git revision and
  fails on either a generated-workflow drift or a hand-edited workflow shape.
- `scripts/check-release-contract.py`, which keeps the product wrappers,
  packaging payload, README target matrix, and Cargo package metadata aligned
  with the Eggpack contract instead of duplicating them.
- `scripts/smoke-release-candidate.py`, a portable per-target release smoke
  (identity, command surface, `cargo cleanme --version` argv normalization, and
  a bounded read-only JSON scan proven not to mutate the scanned tree).
- Explicit Cargo package contract: repository/homepage/documentation metadata,
  keywords, crates.io categories, a deliberate `include` allowlist that
  retains the embedded `config.toml` template, and dual `LICENSE-MIT` /
  `LICENSE-APACHE` files.
- `scripts/release-check.sh`, the single local gate for formatting, lint,
  tests, MSRV, package, and publish dry-run.

### Documentation

- Documented the prebuilt release target matrix, the deliberate Cargo-only
  hosts, and the current installation options.
- Documented the Rust library API stance: the library is published for
  tooling and testability but is **not** a stable third-party API before 1.0.
- Documented SHA-256 as integrity evidence only, not authenticity.

### Added (M010B)

- `packaging/install.sh` and `packaging/install.ps1`: product-owned,
  binary-first, fail-closed public installers. Latest or exact `X.Y.Z`
  selection, mandatory SHA-256 sidecar verification, `--version` identity check
  before placement, re-verification of the placed bytes, user-local default
  destinations, and no internal privilege escalation.
- Cargo source fallback that runs *only* when the host has no published binary
  or the selected release genuinely lacks it. Verification, identity, and
  transport failures never fall back. The fallback builds into a private
  temporary Cargo root, validates the built binary, and cleans up only its own
  state.
- `packaging/tests/`: a local fixture release server and 17 deterministic
  installer cases covering the verified install, exact-version install,
  documented Cargo fallback, and the negative paths for missing checksum,
  malformed digest, tampered payload, wrong product, wrong version, transport
  failure, existing destination, `--force` replacement, unwritable destination,
  malformed version syntax, absent Cargo, an empty Cargo result, and temporary
  state cleanup.
- `scripts/check-installer-contract.py`, which extracts the host-to-target
  mapping each wrapper actually implements and proves it is a projection of the
  Eggpack contract rather than a second release schema. Wired into the release
  drift gate, the release check, and the installer suite.

### Added (M010C)

- `cargo cleanme update`: bounded self-update built on the published Eggup
  crates. The registry is the version authority, the release tag is
  constructed as `vX.Y.Z` rather than scraped, and the candidate is replaced
  only after its `.sha256` sidecar verifies, the sidecar is confirmed to be
  evidence for that asset, and the candidate prints exactly `cargo-cleanme
  X.Y.Z`.
- Install provenance policy: a Cargo-managed installation is refused with the
  exact `cargo install cargo-cleanme --locked --force` command, because Cargo
  owns that file and its bookkeeping. Any other installation must be proven
  owned by its exact prior SHA-256, re-verified under a mutation lock
  immediately before replacement. Unprovable ownership fails closed.
- `eggup-curl` is the single production transport, so the updater adds no
  embedded HTTP/TLS stack. Its cost is measured: the release binary grows from
  4,970,912 to 5,420,664 bytes (+449,752, +9.0%) with three new crates and
  `eggup-acquisition` contributing zero transitive dependencies. The
  `eggup-eggfetch` alternative would add `eggfetch-core` plus rustls and was
  rejected on that measurement.
- 19 fixture-driven updater tests covering the version authority, tag
  construction, already-current, registry outage, all three provenance
  states, a successful verified replacement, checksum mismatch, wrong candidate
  identity, a sidecar naming a different asset, an absent asset, and staging
  cleanup on both the success and failure paths.

### Fixed

- The candidate was staged with `PermissionsIntent::Preserve`, which carries a
  freshly downloaded non-executable artifact through as non-executable. Every
  real update would have failed identity validation with a permission error.
  The intent is now `Executable`, which Eggup applies at staging time.

### Not in this release

- No crates.io publication and no public GitHub release have occurred. Because
  `cargo-cleanme` is not published, `cargo cleanme update` currently reports
  that the registry has no stable version, which is the correct fail-closed
  behavior rather than a defect.
- Release-manifest projection via `eggup-eggpack` is deferred: every target is
  a single direct artifact, so the tag plus the asset plus its sidecar digest
  is the whole update input. A real release workflow run is still required to
  prove end-to-end agreement with what Eggpack stages.
- No runtime release-artifact qualification has run; the exact release bytes
  are qualified when the first release workflow is dispatched.

[0.2.10]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.10
[0.2.9]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.9
[0.2.8]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.8
[0.2.7]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.7
[0.2.6]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.6
[0.2.5]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.5
[0.2.4]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.4
[0.2.3]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.3
[0.2.2]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.2
[0.2.1]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.1
[0.2.0]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.2.0
[0.1.6]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.1.6
[0.1.5]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.1.5
[0.1.4]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.1.4
[0.1.3]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.1.3
[0.1.2]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.1.2
[0.1.1]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.1.1
[0.1.0]: https://github.com/dbowm91/cargo-cleanme/releases/tag/v0.1.0
