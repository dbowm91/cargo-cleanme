# cargo-cleanme Active Planning Registry

This file answers one question: what is open right now. It is the compact
control surface from `plans/003-planning-process.md` §11. Requirements stay
in the source plans. History stays in `plans/subsystems/` and
`plans/closure/`. Closed plans are not restated here.

Line citations into an older copy of this file are historical. The file was
compacted on 2026-11-10 because the copy had become a second, contradictory
roadmap. The smoke counts and release digests it used to repeat live in
`CHANGELOG.md` and `plans/closure/distribution-release-update/`.

| Read this | For |
|---|---|
| `plans/000-long-term-specification.md` | canonical product direction |
| `plans/001-terminology-and-domain-model.md` | the shared vocabulary |
| `plans/002-long-term-roadmap.md` | roadmap ordering |
| `plans/003-planning-process.md` | the planning rules this registry obeys |
| `plans/adr/` | accepted decisions that constrain implementation |
| `plans/subsystems/*-roadmap.md` | per-milestone history, including the code-quality roadmap opened on 2026-12-08 |
| `plans/closure/<subsystem>/<NNN>-status.md` | the requirement-to-evidence record |
| `architecture/overview.md` | how the code actually fits together |

## Published baseline

`Cargo.toml` and `CHANGELOG.md` say **0.2.18** is the published version.
crates.io carries v0.1.0 through v0.1.6 and v0.2.0 through v0.2.18 — the
published count is the tag count, and 0.2.18 joins the series with its tag.
**v0.2.0 is yanked.** v0.2.12 is on crates.io
and has no GitHub release, so self-update into it fails closed; 0.2.13 is its
replacement. 0.2.15 carries the scan / `--full` split and markerless
proven-target cleanup; its receipt is
`plans/closure/distribution-release-update/r034-status.md`. 0.2.16 carries the
C055 staging, nested-workspace and unproven-root fixes; its receipt is
`plans/closure/distribution-release-update/r035-status.md`. 0.2.17 carries
the transport pin that returns the Windows `update --dry-run` step; its receipt
is `plans/closure/distribution-release-update/r036-status.md`. 0.2.18 changes
no product code — it exercises the publication path, and its release receipt
is `plans/closure/distribution-release-update/r037-status.md`. This file does
not re-query crates.io. The next release that changes the count must change
this paragraph in the same pass; nothing gates the sentence.

Publication is not closure. A plan below stays open until a published
release carries it.

## Open work

| Item | Status | Plan | Why it is still here |
|---|---|---|---|
| C048 | closing | `plans/implementation/artifact-discovery-cleanup/c048-idle-artifact-cleanup.md` | Idle `Shared` and `ExternalUnproven` artifact directories are cleanable. `Uncertain` paths are not. One active owner protects the directory. Published in v0.2.14; the closure record still needs the post-release evidence. |
| C047 | closing | `plans/implementation/artifact-discovery-cleanup/c047-full-cleanup-per-learned-root-block.md` | On `--full`, a blocking unknown is attributed to the proven learned roots that contain it. Other proven roots still run `cargo clean`. Published in v0.2.14; the closure record still needs the post-release evidence. |
| M022 | closing | `plans/implementation/artifact-discovery-cleanup/m022-bounded-output-claim-cleanup.md` | A metadata failure whose output directories can be named holds only units that intersect that claim. An unnamed claim still blocks the boundary. Published in v0.2.14; the closure record still needs the post-release evidence. |
| M021 | closing | `plans/implementation/artifact-discovery-cleanup/m021-scan-resolution-and-measurement-cost.md` | Fewer locates, and Unix inventory sizing trusts walker metadata. The proof path is unchanged. `RESOLUTION_CONCURRENCY_CAP` stays 4. Published in v0.2.14; the closure record still needs the post-release evidence. |
| M020 | closing | `plans/implementation/artifact-discovery-cleanup/m020-quiet-human-output-surface.md` | The default human surface is one progress line, one row per cleaned directory, and one tally. `--verbose` restores the detail. Implemented; published in v0.2.16. |
| C033 | active | `plans/implementation/artifact-discovery-cleanup/c033-learned-root-reconciliation-and-unavailable-noise-corrective.md` | Omission summaries are grouped. Durable retirement of vanished learned roots is gated on proposed ADR 005, which has no implementation authority. |
| C034 | active | `plans/implementation/artifact-discovery-cleanup/c034-default-routine-cleanup-live-happy-path-and-ownership-corrective.md` | A Unix real-Cargo happy path is proven. The remaining qualification named in the plan is outstanding. The plan's `--partitioned` sentence is historical; ADR 007 superseded that mechanism. |
| C041 | open | `plans/implementation/artifact-discovery-cleanup/c041-update-candidate-spawn-etxtbsy-corrective.md` | `update` can fail with `ETXTBSY` before the commit. A bounded retry shipped in v0.2.11. The root cause, a deterministic reproduction, and a green gate under load are unmet. |
| C036 | closing | `plans/implementation/artifact-discovery-cleanup/c036-cli-surface-truthfulness-and-documentation-drift-corrective.md` | Implemented on 2026-12-08: the six user-facing guides, the eight skills, `AGENTS.md`, the architecture corpus, this file, the two ADR surfaces whose path disagreed with their status, the `--include`/`--exclude` flag help and the `config.toml` template were corrected, and `scripts/check-published-counts.py` was added. The corpus's citations were then re-derived against the current tree by reading the source: the malformed ranges repaired, the bare `:N` form swept, the thirteen prefixed citations that named code they did not name corrected, and the two rows of the corpus's own findings table corrected with them; the live `clean --full` rehearsal was recorded. D86, the README's deleted prebuilt release target matrix, was added and corrected on 2026-12-08: two release gates that read it had been failing on every hosted run since 2026-11-23. D87, `AGENTS.md` section 6 contradicting itself on the per-platform census, was added and corrected on 2026-12-08, when run `48172184015` against commit `7964305` reported all eleven hosted jobs green and the Windows lane *executed* the 575 the census claims. The hosted-lane gap this record listed is discharged. Three defects remain open: D7, D50 and D70. D97-D101, the release-gate counts, the release procedure's own order and the rehearsal script's exit-code comment, were added and corrected on 2026-12-09 in the v0.2.16 release pass. D102, the release procedure's missing Windows update qualification, was added and corrected on 2026-12-09 in the v0.2.17 release pass: the procedure now carries that step, and the publication gate requires it. Published in v0.2.16. It is still the home for a newly found documentation defect: extend it rather than opening a second one. |
| C053 | proposed | `plans/implementation/artifact-discovery-cleanup/c053-default-output-surface-corrective.md` | The default human surface is quiet by design (M020), but three channels write outside `--verbose` and only `--stats` is documented: the filesystem-diagnostics count line and the `CARGO_CLEANME_PROFILE_*` traces are in no user-facing guide, and no test pins the channel contract. D3 and D4 carry owner decisions. |
| C054 | proposed | `plans/implementation/artifact-discovery-cleanup/c054-worktree-scope-and-reporting-corrective.md` | An empty sibling output group withholds the whole unit, a worktree container's timestamp protects the parent repository's target, and a skipped workspace produces no unit, no row and no diagnostic. D1 and D3 amend deliberate safety rules and need owner authority. |
| C055 | closing | `plans/implementation/artifact-discovery-cleanup/c055-cargo-package-staging-and-unproven-root-reporting-corrective.md` | Implemented on 2026-12-09: a `cargo package` staging area no longer disqualifies its output root — the discriminator is structural (a manifest beside a sibling `<manifest-name>.orig`), proved on two machines and two Cargo versions — and a nested independent workspace's own target directory is cleanable in the enclosing scope. The unproven learned root that decides the exit code is now in the envelope (`result.unproven_roots`, `summary.unproven_roots`), additively, with `schema_version` still 1. The envelope's shape is an assumption rather than an owner decision, and no staging diagnostic is emitted. Closure record: `plans/closure/artifact-discovery-cleanup/c055-status.md`. Published in v0.2.16. |
| C059 | closing | `plans/implementation/artifact-discovery-cleanup/c059-repository-interrogation-defect-sweep-corrective.md` | Implemented on 2026-12-26: nineteen defects found by a full-repository interrogation are fixed with regression tests (broken-pipe exit contract, shared-target proof exclusion, staging exact case, installer atomic placement and product identity, Windows `.exe` provenance, transaction receipt retention, fatal-line sanitization, Unicode format escaping, symlink prune, Windows editor PATHEXT, interactive release events and resize floor, UTF-8 log truncation, probe error preservation, structural `build_directory`, relative root identity, `op=usage` contract, smoke residue fail-closed). The architecture corpus counts and citations and the citation manifest were re-derived in the same pass. Not published; the plan stays open until a published release carries it. |
| C060 | closing | `plans/implementation/artifact-discovery-cleanup/c060-second-repository-interrogation-corrective.md` | Implemented on 2026-12-26: ten defects found by the second full-repository interrogation are fixed with regression tests and gates (first-spawn recheck before the shared `cargo clean`, conventional `<member>/target` co-owner activity proof, POSIX signal traps that exit 129/130/143, quote-aware comment stripping in the installer and smoke guards, candidate version status and final-destination validation, full-SHA action pinning and read-only `ci.yml` permissions, remaining human detail escaping including the Routine-roots warning, interactive height-floor cancellation, remaining Unicode Cf ranges, and the architecture test-table/count/citation drift recorded as C036 D107). The count and citation corpus and manifest were re-derived in the same pass. Not published; the plan stays open until a published release carries it. |
| C061 | closing | `plans/implementation/artifact-discovery-cleanup/c061-third-repository-interrogation-corrective.md` | Implemented on 2026-12-27: seven defects found by the third full-repository interrogation are fixed with regression tests and guard corrections (index-0 recheck of a distinct build directory, job-level write-permission guard, comment-stripped sidecar checks, escaped staging-cleanup diagnostics, single discovery-state warning on bare maintenance, architecture corpus citation/count/contradiction corrections recorded as C036 D108, and the dead staged-validation ref clause simplified). The count and citation corpus and manifest were re-derived in the same pass. Not published; the plan stays open until a published release carries it. |
| C062 | closing | `plans/implementation/artifact-discovery-cleanup/c062-fourth-repository-interrogation-corrective.md` | Implemented on 2026-12-27: ten defects found by the fourth full-repository interrogation are fixed with regression tests and guard corrections (the missing `toolchain` input on five `dtolnay/rust-toolchain` steps, the Windows PowerShell 5.1 `$IsWindows` failure, legacy `.cargo/config` precedence and custom-`$CARGO_HOME` relative output paths, Operator provenance on the guarded retry, the lazy working-directory join, installer comment stripping, release permission parsing, staged-release tag resolution fail-open, and architecture corpus direction/message corrections recorded as C036 D109). The count and citation corpus and manifest were re-derived in the same pass. Not published; the plan stays open until a published release carries it. |
| C063 | closing | `plans/implementation/artifact-discovery-cleanup/c063-fifth-repository-interrogation-corrective.md` | Implemented on 2026-12-27: eleven defects found by the fifth full-repository interrogation are fixed with regression tests and guard corrections (broken `.cargo/config` symlinks falling through to `config.toml`, `CARGO_BUILD_TARGET_DIR` precedence, top-level config `include`, relative `CARGO_HOME`, relative env output paths against the spawn cwd, fail-closed config parent resolution, multi-line flow YAML mappings, the invalid bare-`config` hint, case/brace-insensitive installer Core-only variable checks, staged-release tag resolution cwd, and the stale smoke-script comment; documentation/corpus corrections recorded as C036 D110). Counts and citations were re-derived in the same pass (48,127 lines / 21,111 production / 676 tests). Not published; the plan stays open until a published release carries it. |
| C064 | closing | `plans/implementation/artifact-discovery-cleanup/c064-sixth-repository-interrogation-corrective.md` | Implemented on 2026-12-27: thirteen defects found by the sixth full-repository interrogation are fixed with regression tests and guard corrections (cleanup boundary ancestor-manifest and `ExcludeRoots` admission, canonical `reconcile_full` home, updater Cargo-home provenance, compact interactive status layout, unbounded `config path` display, invalid-state recovery disclosure, mutable guarded-retry cleanup resolution, boolean duplicate-flag wording, doc-generator feature hint, structured release-contract toolchain parsing, language-aware installer code filtering, smoke-script isolation commentary, and inherited Cargo output environment in production probes and cleanup; documentation/corpus corrections recorded as C036 D111-D112). Counts and citations were re-derived in the same pass (48,644 lines / 21,277 production / 685 tests). Not published; the plan stays open until a published release carries it. |
| C065 | closing | `plans/implementation/artifact-discovery-cleanup/c065-seventh-repository-interrogation-corrective.md` | Implemented on 2027-01-01: nineteen defects found by a seventh full-repository interrogation are fixed with regression tests and guard corrections (fresh blocking-participant reclassification, launch-context argv normalization, bounded scoped reconcile promotion, selector-qualification and staged-release guards, smoke help/normalization/Cargo-premise checks, comment and fixture-portability scanners, output-env snapshot and isolation helpers, retry `InvalidRoot` mapping, cleanup discovery filters, interactive status/width fixes, updater malformed executable arrays, and editor effective-permission checks; documentation/corpus corrections recorded as C036 D113-D115). Counts and citations were re-derived in the same pass (49,552 lines / 21,656 production / 697 tests). Not published; the plan stays open until a published release carries it. |
| C010 | proposed | `plans/implementation/distribution-release-update/c010-eggup-curl-user-agent-seam.md` | Upstream. It cannot be closed from this repository, and nothing here waits on it. |
| C049 | closing | `plans/implementation/code-quality/c049-source-comment-de-planning-and-noise-removal.md` | Implemented on 2026-12-08: the 394 broad and 388 numbered identifier-bearing comment lines across 14 source files now state the rule they protect instead of the ticket that introduced it, the 33 `L-`/`H-`/`M-`/`F<n>` labels from lettering schemes no document defines are gone, two test environment variables are renamed, and `scripts/check-source-comments.py` keeps them out. Published in v0.2.16. |
| C050 | closing | `plans/implementation/code-quality/c050-duplicated-logic-collapse.md` | Implemented on 2026-12-08: the twenty duplication families now have one site each, across sixteen work packages in twelve source files. The published public API is unchanged (0 declarations added, 0 removed, 0 signatures changed). One test was added, as WP-O required. Published in v0.2.16. |
| C051 | closing | `plans/implementation/code-quality/c051-decompose-oversized-functions.md` | Implemented on 2026-12-08: the five oversized functions were decomposed into named helpers, every one of the five is now 250 lines or fewer, and the extraction was proved mechanically faithful against the baseline. Published in v0.2.16. |
| C052 | closing | `plans/implementation/code-quality/c052-proof-reason-code-out-of-prose.md` | Implemented on 2026-12-08: the public `impl From<String> for ProofFailure` is recorded in `architecture/overview.md` §10.1 rather than removed, `scripts/check-proof-reason-codes.py` fails the build if a reason code is ever derived from prose again, and the comments that explain the hazard name the gate. Published in v0.2.16. |
| C056 | proposed | `plans/implementation/code-quality/c056-test-suite-live-state-pollution-corrective.md` | Twelve `scan` spawn sites in `tests/cli_contract.rs` run the real binary without redirecting the state directory, so `cargo test` publishes the suite's own fixtures into the developer's live learned state. Measured on 2026-12-09: a single `cargo test --all-targets --all-features` run adds **about a thousand** entries and removes none, every one a `/var/folders/…/T/.tmpXXXXXX/` fixture — the total is not a constant, and three runs of that command against that tree measured **1,002**, **1,013** and **1,014** —; the pre-session backup already held 36,432 such entries, so the debris predates this work by months. The suite changes the machine it measures, and any "the learned state was unchanged" evidence is void if the suite ran in the same window. The defect is in the tests, not the product. Not implemented; the remedy is a redirected state directory per spawn site plus a guard that fails the build when one is missing. |
| C058 | proposed | `plans/implementation/distribution-release-update/c058-release-qualification-surfaces-corrective.md` | The four surfaces that exist to catch a transport regression before publication cannot do that job: the post-release smoke's updater invocation is unbounded, so a hang costs the 60-minute job timeout and one line of log; the rehearsal's binary under test is the *previous* release's asset, so the automatic lane cannot speak about the release it fired for; the Windows qualification stops the job on its bound's expiry and reports only the expiry, so the state of the stuck process is never captured; and nothing asserts the resolved transport versions, so the manifest's caret requirements admit an unqualified stack and `cargo update` would move to it. Found by the C057 research on 2026-12-10; the remedy is specified. WP-A's bound and WP-D's exact pin and version gate were trialled on 2026-12-10 and behave as specified; the trial is recorded in the plan, and neither is landed. The v0.2.18 release exercise found a fifth defect — **D5**: the qualification rejects the updater's third dry-run outcome, so the pre-publication gate could not be satisfied by any version-bumped release — and **WP-F is implemented**: the gate was repaired, the procedure and the release skill were corrected (C036 D104), and the repair is proved in the failing direction as well as the passing one. |
| C057 | open | `plans/implementation/distribution-release-update/c057-windows-update-dry-run-hang-corrective.md` | The `x86_64-pc-windows-msvc` lane of the v0.2.16 post-release smoke does not return from the `update --dry-run` step: both hosted runs (`48252094707` and the manual re-run `48261143670`) concluded cancelled at the 60-minute job timeout, while the other four targets passed and the local macOS rehearsal passed in 41 s. The step output is captured in a command substitution, so the site of the hang is not identified. The same step passed on Windows in 0.35 s with the v0.2.15 binary, and the leading difference between the two binaries is the transport upgrade (eggup 0.1.2 to 0.2.2, eggfetch-core 0.2.2 to 0.4.0). **Remedied in v0.2.17**, which moved the transport stack back to the configuration v0.2.15 had proved on that same runner, and proved it with a new pre-publication Windows qualification that fails against the unremedied tree (`48306240748`) and passes against the remedied one (`48307252722`), against the tag (`48328000810`) and against the published asset itself (`48332689950`). The v0.2.17 post-release smoke lane was cancelled again, but its rehearsal starts from the previous release, so it was blocked by the defective 0.2.16 asset before it ever reached 0.2.17 — and the same binary's mutating update does not return either, so the defect is in its version-authority lookup and not in the dry-run path. Still **open**: the mechanism was never identified, so the root cause and a deterministic reproduction with the process observed are unmet, on the precedent of C041. The [research record](implementation/distribution-release-update/research-c057-windows-update-hang.md) derives the upstream difference from the published crates, establishes that no newer upstream release carries a fix, and sets out a five-stack bisect, a process-capture procedure, and the harness corrections. The bisect is now specified in the corrective itself as five **published** stacks (S1–S5), of which S2, S3 and S4 are unrun; the capture that names the site and the exact pin that follows the answer are [C058](implementation/distribution-release-update/c058-release-qualification-surfaces-corrective.md)'s WP-C and WP-D. |

## Not open

M018 and M019 shipped in v0.2.11, and M019 was not published before M018.
C042, C043, C044, C045, and C046 shipped in that same release. M014 through
M017 and C037 through C040 shipped by v0.2.10. C035 is the rejected
mechanism: do not merge that branch. No Phase 14 milestone exists. Shared
cache collection, and stronger provenance than the shipped attestation, each
need their own plan. An idle roadmap is not permission to start one.

The distribution line has no open milestone. v0.2.13 replaced the
unreleasable v0.2.12, and v0.2.15 carries the scan / `--full` split. Its
GitHub release is immutable with a valid attestation. The receipt is
`plans/closure/distribution-release-update/r034-status.md`; it owns the
crates.io digest, the attestation, and the two smoke run identifiers, and this
file does not restate them, so a copy here cannot drift from the record it
claims to summarise.

## Current cleanup rule

ADR 001, amended 2026-11-10, is the rule. The older "only `PrivateBounded`
is cleanable" sentences in the long-term spec, the terminology, ADR 003 §6,
and M005 are historical and are marked that way.

- Deletion is `cargo clean`. This crate does not remove a directory itself.
- An idle `PrivateBounded`, `Shared`, or `ExternalUnproven` artifact
  directory is cleanable. `Uncertain` — a source tree, a symlink, or a path
  that could not be identified — is never cleaned.
- One active owner protects the whole physical directory.
- The discovery universe may only grow. Narrowing it can hide a co-owner.
- A stale unresolved manifest does not block. A recent or unstattable one
  does. A named output claim holds only intersecting units (ADR 010).
- `allowed_output_roots` authorizes. It cannot make an `Uncertain` path
  cleanable, and it does not manufacture ownership proof.
- Learned state is advisory. A persistence failure does not change the exit
  code.
- There are three exit codes: `0`, `1`, and `2`.

## The lesson this repository keeps re-learning

A green test proves only that its own premises hold. A plan that finds a
defect writes a corrective. It does not fix the defect under the plan that
found it, and it does not edit a closed plan or a closed closure record.
