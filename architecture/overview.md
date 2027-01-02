# cargo-cleanme — Architecture Overview

A birds-eye view of how the crate is put together, and an index into the
per-component deep dives that follow.

This file has two jobs, deliberately kept separate:

1. **Orientation.** §1–§9 explain what the tool does, what each module owns,
   how the pieces fit, and which invariant each piece is responsible for. Read
   this to form a correct mental model.
2. **Index.** §12 links every discrete component to the deep dive that covers
   it in detail, and §13 gives a reading order.

Deep dives are where the line-level citations live. This file cites only the
anchors a reader needs to navigate. **Every citation here was re-derived from
the source**, not shifted arithmetically — see `AGENTS.md` §5 for why that
distinction matters.

- **What it is:** a Cargo subcommand (`cargo cleanme`) that finds inactive Cargo
  build artifacts on a machine and either reports or safely reclaims them.
- **Shape:** one binary (`src/main.rs`) over one library (`src/lib.rs`) of 16
  modules, 18 source files, 50,366 lines in `src/` (21,823 of them outside
  every `#[cfg(test)]` scope), no async runtime of its own, and exactly one
  binary dependency that matters for safety (`cargo metadata`).
- **Version:** 0.2.18 (release candidate; latest tag `v0.2.18`) ·
  **Edition:** 2024 · **MSRV:** 1.89
- **Deep dives:** 16 documents, one per component, linked from §4 and §12.

---

## 1. The one-paragraph model

`cargo-cleanme` answers a deceptively hard question: *which build artifacts on
this machine are nobody using any more?* The naive answer — "anything whose
mtime is old" — is wrong, because a single `target/` directory is routinely
shared between several workspaces. Deleting it can destroy output another
project still depends on. So the architecture is built around one idea:

> **A target directory is rebuildable. It is cleaned when every project that
> uses it is idle, and the path is an artifact directory rather than a source
> tree. That check is repeated at the moment of deletion.**

Everything else — the discovery state file, the two scan modes, the ownership
proof pass, the simulation mode, the fail-closed diagnostics — exists to
service that invariant.

---

## 2. What the tool can do

The tool exposes six operations: four that touch build output, plus
configuration and self-update. Every one of them resolves to exactly one
internal intent, so there is no path that behaves differently from its
documented twin.

| Operation | Spellings | What it does | Mutates bytes? |
|---|---|---|---|
| **Maintenance cleanup** | `cargo cleanme` (bare) | Routine scope: bounded seed roots plus active learned roots, **plus the working directory** when the Routine scope does not already reach it — or a configured `scan.root`, which is an exclusive override. Proves ownership per candidate and cleans eligible units. | Yes — via `cargo clean` |
| **Bounded cleanup** | `cargo cleanme ROOT` | One bounded root. Bypasses discovery filters. `cargo cleanme .` is a bounded cleanup of `.`. | Yes — via `cargo clean` |
| **Full cleanup** | `cargo cleanme --full` | Cleans the learned roots from the last `scan` that it can **prove**. No platform walk; cold start nudges toward `scan`. | Yes — via `cargo clean` |
| **Read-only scan** | `cargo cleanme scan`<br>`cargo cleanme scan ROOT` | Bare `scan` is the machine reconciliation that learns project roots; `scan ROOT` is a bounded walk that updates the learned list for that directory. `scan --all` / `--full` / `--known` are rejected. | No |
| **Config** | `cargo cleanme config path\|show\|edit` | Resolve, print, or open the configuration file. `config --format json` is a **hard rejection** (exit 2); `--format log` is honoured. | No (except `edit`, which edits the file) |
| **Self-update** | `cargo cleanme update` | Resolve and apply the latest published release. | Yes — replaces the binary |

**The root is the single cleanup front door.** `cargo cleanme` (bare),
`cargo cleanme ROOT` and `cargo cleanme --full` are the three cleanup scopes;
`cargo cleanme clean …` is a **hidden** compatibility alias for the same
intents, kept working because it has been published since 0.2.4. The alias
carries its own hidden copies of the same flag names, and the two levels
*merge*: a value given at the root wins, a value given on `clean` is used when
the root did not supply one, and the **same** override at both levels is a
usage error (exit 2) rather than a silently discarded flag.

Root-level flags: `--config PATH`, `--no-progress`, `--stats`, `--verbose`,
`-i`/`--interactive`, and `--format human|json|log` are **global**;
`--dry-run` (hidden alias `--dryrun`) is root-level but **not** global, so
`clean` and `update` each declare their own `--dry-run`.

Root-level cleanup overrides, all **non**-global: `--full`, the ROOT
positional, `--min-reclaimable-bytes N`, `--older-than SECONDS` (the config key
is `cleanup.policy.min_inactive_seconds`), `--include GLOB` (repeatable),
`--exclude GLOB` (repeatable), `--profile NAME`, `--package NAME`,
`--cargo-preview` (hidden alias `--yes`).

A cleanup flag handed to a non-cleanup subcommand — `scan`, `config`,
`update` — is a **usage error** (exit 2), never a silently discarded flag.

`--include` and `--exclude` are matched against the **workspace root**, not
the physical output root — a pattern like `**/target` matches nothing.

Exactly one short form exists in the product CLI: `-i` (global), plus clap's
own `-h` and `-V`. (`-a` / `--all` on `scan` was removed when bare `scan`
became the machine walk.)

Three spellings are deliberately **hidden** compatibility aliases rather than
removals: `--dryrun` (for `--dry-run`), `--yes` (for the now-default
Execute mode), and the `clean` subcommand itself. `scan --all`, `scan --full`,
and `scan --known` are rejected. `man/cargo-cleanme-clean.1` still ships and
still documents a working spelling; it is generated from the same clap model,
so it cannot drift. The
**five generated completions advertise the alias too** — `clap_complete`
enumerates every subcommand, hidden ones included, and offers no way to
suppress one — so `cargo cleanme <TAB>` offers `clean` beside `scan`,
`config` and `update`. That is a recorded decision (C036 D49), not an
oversight: the alias works, and excluding it from the completions would mean
either removing it from the clap model — which breaks the single-model
property C045 established — or editing the generated text per shell.

> **One collision to know.** A directory whose name equals a subcommand name is
> read as that **subcommand**: `cargo cleanme scan` is the scan, not a cleanup
> of `./scan`. Spell such a directory `./scan` to name it.

---

## 3. The crate at a glance

| Property | Value | Where it comes from |
|---|---|---|
| Source files | 18 | `src/` |
| Library modules | 16 | `src/lib.rs` |
| Total lines in `src/` | 50,366 | `wc -l src/*.rs` |
| Production lines | 21,823 | total minus every `#[cfg(test)]` scope |
| Inline `#[test]` functions | 715 | `#[test]` attributes in `src/` |
| Integration test files | 3 | `tests/cli_contract.rs`, `tests/end_to_end.rs`, `tests/git_worktrees.rs` |
| Contract-checker scripts | 20 | `scripts/` — the set is machine-gated, see §9 |
| GitHub workflows | 7 | `.github/workflows/` |
| Async runtime | none | the crate never awaits |

Runtime dependencies: `clap` 4.5, `crossterm` 0.28, `directories` 6,
`dua-core` 4.1, `filesize` 0.2, `globset` 0.4, `indicatif` 0.18.6, `serde` 1,
`serde_json` 1, `tempfile` 3, `thiserror` 2, `toml` 0.8, and the `eggup-*`
0.1.x family for self-update. `clap_complete` and `clap_mangen` are optional behind the
`dev-tools` feature and exist only so the `generate-docs` binary can emit
`completions/` and `man/`.

`dua-core` and `eggup-*` are the only substantial third-party code in the
crate. `dua-core` supplies the parallel directory walk; `eggup-*` supplies
acquisition, transport, integrity, staging, and rollback for the updater. The
project's own statement is that generic acquisition machinery is *not*
reimplemented here.

### 3.1 Module sizes

`total` is the whole file; `prod` is everything outside every `#[cfg(test)]`
scope — including the *nested* test modules, which is why `output.rs` has 604
production lines rather than the 294 a naive "lines before the first
`#[cfg(test)]`" reading would report. `tests` counts `#[test]` attributes in
the file itself; the integration suites in `tests/` are counted separately in
§9.

| Module | total | prod | tests | Module | total | prod | tests |
|---|---:|---:|---:|---|---:|---:|---:|
| `cleanup.rs` | 15720 | 5812 | 170 | `output.rs` | 1272 | 604 | 28 |
| `workspace.rs` | 8069 | 2856 | 102 | `progress.rs` | 1007 | 547 | 16 |
| `update.rs` | 3594 | 1593 | 64 | `report.rs` | 499 | 209 | 14 |
| `discovery.rs` | 2914 | 1215 | 47 | `traverse.rs` | 1628 | 999 | 21 |
| `interactive.rs` | 3622 | 1697 | 82 | `domain.rs` | 507 | 478 | 1 |
| `config.rs` | 1565 | 547 | 25 | `editor.rs` | 456 | 249 | 8 |
| `main.rs` | 3150 | 2338 | 20 | `error.rs` | 17 | 17 | 0 |
| `cli.rs` | 2976 | 1039 | 66 | `lib.rs` | 16 | 16 | 0 |
| `policy.rs` | 1735 | 845 | 28 | | | | |
| `discovery_state.rs` | 1619 | 762 | 23 | | | | |

Two observations a reader should carry forward. **Coverage is concentrated**:
`cleanup.rs` and `workspace.rs` alone hold 272 of the 715 inline tests, and
`main.rs` — where the two pipelines are stitched together — is where the
orchestration decisions live. And **the biggest files are the biggest risk**:
`cleanup.rs` is where bytes get deleted.

`main.rs` holding only twenty tests is not a neutral fact. They cover the
orchestrator's own decisions — the interactive surface's three endings, the
report verdict, the M018 coverage gate's three endings, the bounded path
sanitizer's escape boundary, reclassified-root adoption, and the guarded-retry
result mapping — and nothing else; the progress-bar ordering below is still unpinned. C023 established that the
cleanup progress bar is cleared *before* the fallible cleanup call in
`main.rs`, and that ordering is unreachable from `src/progress.rs`: reverting
it leaves every test green, because the bar only draws on an attended terminal
and the failing-cleanup contract test passes `--no-progress`. Pinning it needs
a pty harness. It is recorded as an open coverage gap in
[`c023-status.md`](../plans/closure/distribution-release-update/c023-status.md),
not as a claim that the ordering is verified.

---

## 4. Module index — the discrete overview

Every module below is a discrete component with one job, one set of
invariants, and one deep dive. The **Owns** line says what the module is
responsible for; the **Breaks** line says what a defect there would cost.

### 4.1 `domain.rs` — the shared vocabulary

- **Owns:** the types every other module speaks. `ScanScope` (`src/domain.rs:12`),
  `EffectiveScanPolicy` (`src/domain.rs:28`), `ScanReport` (`src/domain.rs:87`),
  and the ownership classification `OutputOwnershipClass`
  (`src/domain.rs:250-257`) that invariant 1 is literally written in. It also owns
  the seven diagnostic categories (`src/domain.rs:68-78`) and the four-field
  `UnresolvedOwnershipParticipant` (`src/domain.rs:198-203`), whose
  `capability` field is what decides whether an unresolvable manifest blocks
  the run or is merely reported.
- **Depends on:** nothing in this crate. It is a true leaf.
- **Breaks:** if the vocabulary is wrong, every other module is wrong in the
  same way and nothing can be checked against it. A missing enum variant is a
  silent contract change in the JSON output.
- **Deep dive:** [01 — Domain & errors](01-domain-and-errors.md)

### 4.2 `error.rs` — the fatal-error type

- **Owns:** `AppError` (`src/error.rs:3-4`) and its six variants — `Config`,
  `InvalidRoot`, `Io`, `Scan`, `Provenance`, `Update`. Every one of them maps
  to exit code 2.
- **Depends on:** nothing in this crate.
- **Breaks:** a new variant is a new exit-code mapping, and the log-mode
  `reason=` code table in `main.rs` has to learn it too.
- **Deep dive:** [01 — Domain & errors](01-domain-and-errors.md)

### 4.3 `lib.rs` — the module manifest

- **Owns:** the 16 `pub mod` declarations that define the public crate surface.
- **Depends on:** nothing. A published crate's public API is semver-visible,
  so this file is load-bearing.
- **Deep dive:** [01 — Domain & errors](01-domain-and-errors.md)

### 4.4 `cli.rs` — the argv surface

- **Owns:** the clap definition, the `cargo cleanme` → `cargo-cleanme` argv
  normalization, and the reduction of *every* accepted spelling to one
  `Invocation` (`src/cli.rs:316-324`) carrying a `CleanupRequest`
  (`src/cli.rs:294`), a `ScanIntent` (`src/cli.rs:257-270`), a `ConfigCommand`
  (`src/cli.rs:227-228`), or an update intent. The `scan-scope` `ArgGroup`
  (`src/cli.rs:242-246`) expresses "exactly one scope selector" once, so
  requiredness and mutual exclusion cannot drift apart.
- **Also owns:** the mode mapping `clean_mode` (`src/cli.rs:421`) that turns
  the `--dry-run` / `--cargo-preview` flag triple into one `CleanMode`, and
  the hidden-alias declarations.
- **Since M019:** the root **is** the cleanup front door.
  `root_cleanup_request` (`src/cli.rs:469-472`) resolves the bare, `ROOT`, and
  `--full` spellings; `merged_cleanup_request` (`src/cli.rs:497-502`) merges
  the hidden `clean` alias with the root's own flags.
  `reject_cleanup_flags_for` (`src/cli.rs:620`) turns a cleanup flag
  handed to `scan`, `config` or `update` into a usage error, and the same
  override at both levels is a usage error too (`src/cli.rs:520-542`).
  `Invocation::UsageError` is therefore **reachable**, not dead code.
- **Depends on:** `cleanup` (for `CleanMode` and `CleanupSelection`),
  `error`, `policy`.
- **Breaks:** a spelling that resolves to a different intent than its twin is
  the "worst failure mode this tool has" — a silently discarded root flag.
- **Deep dive:** [02 — CLI](02-cli.md)

### 4.5 `config.rs` — configuration

- **Owns:** loading, first-use creation, and validation of `config.toml`; the
  embedded template (the root `config.toml`, included with `include_str!`);
  the path resolver for `--config` and the platform default location; and the
  schema of every key the rest of the crate reads.
- **Depends on:** `error` only.
- **Breaks:** a default that changes silently alters every run on every
  machine. The template is a hard requirement of the published crate —
  `scripts/check-release-contract.py` fails the build if it is dropped from
  the `Cargo.toml` `include` allowlist.
- **Deep dive:** [03 — Config & editor](03-config-and-editor.md)

### 4.6 `editor.rs` — the `config edit` launcher

- **Owns:** resolving `$EDITOR` / `$VISUAL` for `config edit`, with the
  fallbacks and the refusal when neither is set.
- **Depends on:** nothing in this crate.
- **Deep dive:** [03 — Config & editor](03-config-and-editor.md)

### 4.7 `policy.rs` — the scope decision

- **Owns:** the Routine/Full decision. `resolve` (`src/policy.rs:20`) turns a
  `ScanRequest` plus config into an `EffectiveScanPolicy`: which roots, which
  filters, which recency window, which scope label. `ScanScope` has four
  variants (`src/domain.rs:11-18`) — `Explicit`, `ExplicitRoots`, `Global`,
  `Routine` — of which `resolve` produces three; `ExplicitRoots` is
  constructed only by the cleanup engine. The module also owns C028
  provenance admission for automatic roots, C030 maintenance-root hygiene, and
  the bounded C033 omission summaries, and the `full_cleanup_roots` gate that
  judges the Full cleanup's learned roots **per root**
  (`src/policy.rs:567-616`): it returns a `FullCleanupVerdict` carrying the
  proven roots, the unproven roots with their reasons, and the fresh
  generation. A missing fresh generation is still fatal (C028); a non-zero
  reconciliation code no longer refuses wholesale.
- **Depends on:** `config`, `domain`, `error`, `discovery`, `discovery_state`.
- **Breaks:** this module decides *what is in scope*. A wrong scope either
  misses eligible work or pulls unrelated work into a cleanup. It is the
  boundary between "the tool found something" and "the tool may act".
- **Deep dive:** [04 — Policy & scope](04-policy-and-scope.md)

### 4.8 `discovery.rs` — finding manifests

- **Owns:** the bounded walk that finds `Cargo.toml` files.
  `discover_manifests_with_attribution` (`src/discovery.rs:394`) returns the
  manifests *and* the reason anything was skipped, so coverage loss is
  recorded rather than silently swallowed. It also owns the platform
  prune lists — `effective_rustup_home` (`src/discovery.rs:133`),
  `effective_cargo_home` (`src/discovery.rs:152`), `cargo_home_prunes`
  (`src/discovery.rs:161`).
- **Since M018:** it also owns `verify_root_coverage`
  (`src/discovery.rs:602-609`), the pass that re-walks each learned root as
  its own walk root, under the same prune and filter sets as the platform
  walk, so the Full cleanup's proof boundary can be decided per root.
- **Depends on:** `domain`, `error`, `policy`, `progress`, and the leaf `traverse`.
- **Breaks:** an unrecorded walk error is an incomplete scan reported as
  complete — which would let an incomplete Full reconciliation authorize
  cleanup. The attribution is what makes coverage decidable.
- **Deep dive:** [05 — Discovery](05-discovery.md)

### 4.9 `discovery_state.rs` — learned roots

- **Owns:** the persisted state file: which roots have been learned, how they
  are reconciled, and when they may be retired. `reconcile_full`
  (`src/discovery_state.rs:227`) folds a Full scan's observations into the
  learned set; `publish` (`src/discovery_state.rs:660-678`) writes it atomically.
  It also owns `automatic_root_is_maintainable`
  (`src/discovery_state.rs:114`) — the C030 hygiene rule — and the
  uncertainty-intersection test.
- **Since M018:** `reconcile_full` takes a `ReconciliationMode`
  (`src/discovery_state.rs:227`) instead of a `complete` flag.
  `IncompleteDiscard` (the read-only `scan --all`) publishes nothing;
  `IncompleteRetain` (the Full cleanup) keeps every prior learned root in
  memory, because an incomplete traversal proves no absence — nothing expires
  and no root narrows. The retained generation is consumed in memory and
  never published.
- **Depends on:** `discovery`.
- **Breaks:** learned state is **advisory, never authority**. A persistence
  failure must never change an exit code, and a Full scan that could not
  observe a root must never be allowed to retire it.
- **Deep dive:** [06 — Discovery state](06-discovery-state.md)

### 4.10 `workspace.rs` — resolution and grouping

- **Owns:** everything Cargo-shaped. `resolve_workspaces`
  (`src/workspace.rs:590-595`) shells out to `cargo metadata` once per unique
  canonical workspace root, through the `CargoRunner` trait
  (`src/workspace.rs:29`) so tests can substitute a fake. It owns capability
  probing (which `cargo clean` features this Cargo supports),
  `attribute_unknown` (`src/workspace.rs:562`) for classifying a resolution
  failure, physical grouping — `build_groups` (`src/workspace.rs:2068`)
  collapses nested and duplicate output roots so bytes are counted once — and
  `analyze_groups` (`src/workspace.rs:2613`), which measures and classifies.
- **Depends on:** `domain`, `progress`, and the leaf `traverse` (plus `cleanup`
  test-only).
- **Breaks:** a group that double-counts or fails to collapse makes the
  reported reclaimable bytes wrong; a resolution failure that is not
  classified becomes an unattributable error instead of a typed reason.
- **Deep dive:** [07 — Workspace](07-workspace.md)

### 4.11 `traverse.rs` — measurement and activity

- **Owns:** how big an output directory is and whether it is still in use.
  `measure_many_targets` (`src/traverse.rs:583`) measures in parallel;
  `source_activity` (`src/traverse.rs:622`) and `workspace_member_activity`
  (`src/traverse.rs:721`) classify a target as active or idle.
- **Depends on:** nothing in this crate. It is a true leaf.
- **Breaks:** the activity check is the *only* thing standing between a
  workspace being built right now and its output being deleted. It checks the
  mtime of every entry it walks, **including directories** — backdating a
  workspace's files is not enough to make it look idle.
- **Deep dive:** [08 — Traverse](08-traverse.md)

### 4.12 `cleanup.rs` — authorization, proof, and execution

- **Owns:** the safety story. `CleanMode` (`src/cleanup.rs:28`) selects
  Execute, Simulate, or CargoPreview. `CleanupSelection`
  (`src/cleanup.rs:58`) says which units are candidates. `is_authorized`
  (`src/cleanup.rs:1441`) and `covering_is_authorized_roots`
  (`src/cleanup.rs:1472`) implement the rule that *authorization never
  manufactures proof* — a non-`PrivateBounded` class returns `Ok(false)`
  before the path is even inspected. `CleanupReasonCode`
  (`src/cleanup.rs:269`), `PolicyDisposition` (`src/cleanup.rs:429`), and
  `CleanReport` (`src/cleanup.rs:894`) are the report vocabulary, and
  `clean_with_roots_policy_selector_guarded`
  (`src/cleanup.rs:2340`) is the engine entry point.
- **Also owns:** the `CleanupRunner` trait (`src/cleanup.rs:1431`) — the spawn
  seam — and the admission-premise late recheck, so the premise that admitted
  a root is re-verified immediately before each spawn.
- **Since M018:** it also owns `CleanupSelection::ExcludeRoots`
  (`src/cleanup.rs:74-86`) — a narrowing filter meaning "every unit the
  inner selection admits, except those under an unproven learned root" — and
  its `excluding` (`src/cleanup.rs:157`) and `exclusion_reason`
  (`src/cleanup.rs:203`) methods. The exclusion is applied **after**
  ownership classification, so a shared output between a proven root and an
  unproven one stays `Shared`; it removes candidates only and can never add
  one or reclassify one. It is also the one filter shape that may move the
  **proof boundary** — it states a *proof* fact (that root's traversal did
  not complete), and ADR 008 §5 makes the Full cleanup's boundary the
  *proven* learned root, so an unreadable region inside an unproven root
  blocks that root and not the scope. Every other unreadable root still
  blocks the scope that contains it. Its typed reason is
  `skipped_incomplete_coverage`.
- **Depends on:** `discovery`, `domain`, `error`, `policy`, `progress`, `report`,
  `traverse`, `workspace` (plus `cli` and `output` test-only).
- **Breaks:** everything. A proof that passes when it should fail is the one
  defect this crate cannot survive.
- **Deep dive:** [09 — Cleanup](09-cleanup.md)

### 4.13 `report.rs` — human rendering

- **Owns:** the human-readable rendering of a `ScanReport` — `render`
  (`src/report.rs:168`) — and `format_bytes` (`src/report.rs:150`).
- **Depends on:** `domain` only.
- **Deep dive:** [10 — Reporting](10-reporting.md)

### 4.14 `output.rs` — the machine contract

- **Owns:** the versioned JSON contract. `EnvelopeV1<T>`
  (`src/output.rs:8`) wraps every machine document, and `scan`
  (`src/output.rs:118`) and `cleanup` (`src/output.rs:174`) map domain
  structs to DTOs **by hand**, so an internal refactor cannot silently change
  the CLI's machine contract. It also owns the bounded `--format log` line
  renderer (`src/output.rs:419-420`), whose lines are capped at
  `MAX_BYTES = 384` (`src/output.rs:426`), and the one non-envelope output,
  `update_json` (`src/output.rs:1116`).
- **Depends on:** `cleanup`, `domain`, `update`.
- **Breaks:** the JSON envelope is a published contract. A field that changes
  type or disappears breaks every consumer that trusted it.
- **Deep dive:** [10 — Reporting](10-reporting.md)

### 4.15 `progress.rs` — the transient renderer

- **Owns:** the `ProgressObserver` trait (`src/progress.rs:39`) — the seam
  every long-running phase reports through — the `indicatif` renderer, and
  the terminal capability decision `should_show_progress`
  (`src/progress.rs:163`).
- **Depends on:** `error`. (`report` is **test-only**: until M020 the renderer
  wrote its candidate rows through `report::format_bytes`; the single-line
  renderer composes its own text, so the production edge is gone.)
- **Breaks:** progress writes to a terminal. If it writes when it should not,
  it corrupts a machine-readable stream; if it draws when the terminal is
  absent, it corrupts a log.
- **Deep dive:** [11 — Progress](11-progress.md)

### 4.16 `update.rs` — self-update

- **Owns:** everything about replacing the running binary. Provenance
  classification — `classify_provenance` (`src/update.rs:452`) answers *may
  this file be replaced at all* — version authority
  (`published_stable_version`, `src/update.rs:863`), the `UpdateEnvironment`
  trait (`src/update.rs:928`) that makes the transaction testable, and
  `update` (`src/update.rs:1589`), the top-level entry.
- **Depends on:** `error` only.
- **Breaks:** a self-update that replaces a file it does not own destroys a
  Cargo-managed installation. This module is **fail-closed** since C018: it
  refuses rather than guesses.
- **Deep dive:** [12 — Self-update](12-self-update.md)

### 4.17 `interactive.rs` — the selection TUI

- **Owns:** the operator-facing selection surface behind `-i`. `Session`
  (`src/interactive.rs:237`) is a pure state machine — mode, cursor, filter,
  selection, geometry — that renders itself to a `Vec<String>` and performs no
  IO. The `Terminal` trait (`src/interactive.rs:102`) is the only thing that
  touches a real terminal; `drive` (`src/interactive.rs:1463-1465`) is the loop, and
  `run_interactive` (`src/interactive.rs:1655-1664`) is the entry point.
- **Depends on:** `cleanup`, `report` (plus `domain` test-only).
- **Breaks:** a tool that can leave a terminal in raw mode is not shippable.
  The `RawModeGuard` restores on every exit path, including a panic.
- **Shape since C039:** the frame is a **bounded page** of at most fifteen
  candidate rows (`src/interactive.rs:316-318`), never more than the terminal
  has room for; a row is **named** by the shortest path suffix that identifies
  it (`src/interactive.rs:889-903`); the reclaimable size is right-aligned; the
  ownership column is dropped when it would say the same thing on every row;
  and the surface is the only one in the crate that renders colour
  (`src/interactive.rs:1051`). The NOR/INS model and the published key
  table are unchanged.
- **Deep dive:** [16 — Interactive](16-interactive.md)

### 4.18 `main.rs` — the orchestration spine

- **Owns:** composition. `main` (`src/main.rs:13`) parses, resolves one
  intent, and dispatches. `run` (`src/main.rs:88`) is the switch over the
  four intents. `run_cleanup` (`src/main.rs:459`) is the cleanup pipeline,
  `run_scan` (`src/main.rs:1840`) is the read-only pipeline,
  `resolve_cleanup_roots` (`src/main.rs:1299`) decides the root set,
  `collapse_roots` (`src/main.rs:1745`) canonicalizes and de-duplicates it,
  `run_engine_guarded` (`src/main.rs:906-983`) wraps the engine with the
  admission premise, and `emit_cleanup` (`src/main.rs:1607`) projects the
  result.
- **Since M018:** the Full cleanup branch of `resolve_cleanup_roots`
  (`src/main.rs:1299`) runs the verification pass when the platform walk
  was incomplete (`src/main.rs:1256-1261`), applies the coverage exclusion to
  the declared selection, discloses each unproven root on stderr
  (`src/main.rs:416-428`), and exits 1 when any root was unproven
  (`src/main.rs:889-893`). When **no** root could be proven it blocks with
  the standard unproven-ownership scope block (`src/main.rs:852-883`) — it
  never exits 0 with zero rows.
- **Depends on:** the whole library. It is the only module with no tests.
- **Breaks:** it is the only place the two pipelines are stitched together, so
  a wiring error here is invisible in every module-level test.
- **Deep dive:** [13 — Orchestration](13-orchestration.md)

---

## 5. The layer map

Dependencies flow downward. The edges below are the **production** edges,
derived from the source — a reference inside a `#[cfg(test)]` module is not
listed here, and is called out separately in §5.2.

```text
                     ┌──────────────────────────────────────────┐
  binary entry       │  main.rs        orchestration spine      │
                     └────────────────┬─────────────────────────┘
                                      │
     ┌──────────┬──────────┬──────────┬┴────────┬───────────┬──────────────┐
     ▼          ▼          ▼          ▼         ▼           ▼              ▼
 ┌────────┐ ┌────────┐ ┌────────┐ ┌────────┐ ┌────────┐ ┌──────────┐  ┌──────────┐
 │  cli   │ │ config │ │ update │ │ output │ │progress│ │interactive│  │  policy  │
 │ (args) │ │(policy) │ │(selfupd│ │(JSON   │ │(render)│ │   (TUI)   │  │  (scope) │
 └───┬────┘ └───┬────┘ └───┬────┘ └───┬────┘ └───┬────┘ └────┬─────┘  └────┬─────┘
     │          │          │          │          │            │             │
     │          │          │          │          │            │             │
     ▼          ▼          ▼          ▼          │            │             │
 ┌────────┐ ┌──────┐  ┌──────┐  ┌───────┐      │            │             │
 │cleanup │ │disco-│  │error │  │report │      │            │             │
 │(auth,  │ │very  │  └──────┘  └───┬───┘      │            │             │
 │ proof, │ │state │               │          │            │             │
 │execute)│ └──┬───┘               │          │            │             │
 └───┬────┘    │                   │          │            │             │
     │         │                   │          │            │             │
     │         ▼                   ▼          ▼            │             │
     │   ┌──────────┐        ┌──────────┐ ┌───────────┐    │             │
     │   │ discovery│        │ progress │ │  domain   │◀───┘             │
     │   │(manifests│◀───────┼──────────┘ │  (vocab)  │                  │
     │   │ + prune) │        └──────────┘ └───────────┘                  │
     │   └────┬─────┘                                                ▲     │
     │        │                                                        │     │
     │        │  ┌──────────┐  ┌──────────┐  ┌──────────┐             │     │
     │        └─▶│  policy  │─▶│ workspace│─▶│ traverse │─────────────┘     │
     │           └──────────┘  └──────────┘  └──────────┘                   │
     │                ▲                                                   ▲     │
     │                └──── discovery → policy → discovery_state → discovery ─┘    │
     └──────────────────────────────┐                                        │
                                    ▼                                        │
                             ┌──────────┐                                    │
                             │  error   │◀───────────────────────────────────┘
                             └──────────┘
```

The two features worth noticing in that picture: `discovery ⇄ policy` is the
core production cycle — and it is joined by a second one through
`discovery_state` — while `cleanup` sits **above** the resolution layer rather
than below it, because the engine calls into discovery and workspace rather
than the other way round.

### 5.1 The leaves

Three library modules import nothing from the crate: `domain.rs`,
`editor.rs`, and `error.rs`; `traverse.rs` imports only `domain`.
(`lib.rs` and `main.rs` are outside the internal graph.) That is the
load-bearing structural fact of this codebase: **the safety vocabulary has no
dependencies on the machinery that could be tempted to misuse it.**

Two modules that a casual reading would expect to be leaves are not:
`discovery_state.rs` imports `discovery` (`src/discovery_state.rs:143`), and
`cli.rs` imports `cleanup` (`src/cli.rs:1`) for `CleanMode` and
`CleanupSelection`.

`config.rs`, `discovery.rs`, and `discovery_state.rs` also import
`traverse`, for the path-spelling helpers (`canonical_or_raw`,
`absolute_or_raw`, `canonical_or_joined`, `lossy_path_text`). Those moved
from `workspace.rs` to `traverse.rs` so that one definition of each sits in
a module the machinery cannot be tempted to misuse; the move added three
downward edges and removed none.

### 5.2 The two production cycles, and the test-only back edges

The production graph has exactly **two** elementary cycles, and they share an
edge:

```text
discovery → policy → discovery
discovery → policy → discovery_state → discovery
```

The edges that close them are:

| Edge | Line | Code |
|---|---|---|
| `policy → discovery` | `src/policy.rs:841` | `crate::discovery::effective_rustup_home()` |
| `discovery → policy` | `src/discovery.rs:398` | `crate::policy::global_discovery_policy()` |
| `policy → discovery_state` | `src/policy.rs:269` | the learned-root classification helpers |
| `discovery_state → discovery` | `src/discovery_state.rs:143` | `crate::discovery::effective_cargo_home()` |

Each side asks the other one question and neither recurses, so the cycles are
small and deliberate. But they are real: **any claim that the production graph
is a strict DAG is false**, and a reviewer who assumes it is a DAG will
mis-predict what a change to `policy.rs` can affect.

The **test-only** back edges are numerous and are not production dependencies:

| Module | Test-only references |
|---|---|
| `cleanup` | `cli`, `domain`, `output`, `policy`, `progress` |
| `output` | `cleanup`, `domain`, `update` |
| `policy` | `config`, `discovery_state`, `error` |
| `workspace` | `cleanup`, `progress` |
| `progress` | `error`, `report` |
| `discovery` | `progress` |
| `interactive` | `domain` |

Two of these close a production edge in the other direction and so form a
cycle once tests are included: `cli → cleanup` is production while
`cleanup → cli` is test-only, and `output → cleanup` is production while
`cleanup → output` is test-only. That is the standard Rust arrangement — a
test module may reach back into the layer below it — and it is why "no module
imports a module that imports it back" has to be stated as a claim about
*production* edges specifically.

`output.rs` is the only file with a nested test module inside production code
(`src/output.rs:295`), which is why its edges have to be checked by hand
rather than by boundary arithmetic. Its apparent `output → output`
self-reference (`src/output.rs:769`) is inside that nested test module, not a
production edge.

---

## 6. The scan pipeline

`run_scan` in `src/main.rs:1840` is the read-only pipeline. Nine steps, in order:

1. **Resolve config** — `config::load_or_create`.
2. **Resolve scope** — `policy::resolve` turns `{cli_root, full}` into concrete
   roots plus a recency window.
3. **Discover manifests** — `discovery::discover_manifests_with_attribution`
   walks the scope for `Cargo.toml`, recording *why* anything was skipped.
4. **Partition uncertainty** — permission-denied / metadata / vanished
   diagnostics are pulled out as `uncertainty`. This vector later decides
   whether learned state may be trusted.
5. **Resolve workspaces** — `workspace::resolve_workspaces` shells out to
   `cargo metadata` once per unique canonical workspace root.
6. **Reconcile state** — for a Full scan, `discovery_state::reconcile_full`
   folds observations into the learned-root set and publishes atomically. The
   reconciliation *mode* decides what an incomplete traversal may do: the
   read-only `scan --all` discards the generation; the Full cleanup retains
   every prior learned root in memory, because an incomplete traversal proves
   no absence (M018).
7. **Build physical groups** — `workspace::build_groups`; nested/duplicate
   output roots collapse to one group so bytes are counted once.
8. **Analyze** — `workspace::analyze_groups` measures each group in parallel
   via `traverse` and classifies activity.
9. **Render** — human (`report::render`) or JSON (`output::scan`).

Steps 3–5 and 7–8 are the expensive parts; step 6 is the part that makes the
next run cheap.

Step 4 is where the ADR 007 boundary is drawn. The filter at
`src/main.rs:1919-1931` pulls out exactly three of the seven
`DiagnosticCategory` variants — `PermissionDenied`, `Metadata`, and
`Vanished` — and leaves `OutOfScope` out on purpose, because an out-of-scope
unprovable is informational, not a coverage loss.

**The read-only maintenance inventory covers the same universe the cleanup
would act on (ADR 009).** `scan --known` is the inventory of the maintenance
scope, so it applies the same rule the cleanup path does: the working
directory joins the Routine scope when the Routine scope does not already
reach it (`src/main.rs:1607-1611`). An inventory that described a smaller
universe than the cleanup would not be an inventory of it.

## 7. The cleanup pipeline

A cleanup is not a scan plus a `rm`. It is a separate, guarded transaction. The
modes are `CleanMode` in `src/cleanup.rs:28`, mapped from flags by
`cli::clean_mode` (`src/cli.rs:421`):

| Mode | Flag | What it does |
|---|---|---|
| `Execute` | default | Proof, then actually removes through Cargo. |
| `Simulate` | `--dry-run` (hidden alias `--dryrun`) | Full ownership proof + selection, with no `cargo clean` process of any kind spawned. |
| `CargoPreview` | `--cargo-preview` | The same final proof, then Cargo's own `clean --dry-run --verbose`. Cargo *is* spawned here; simulation is the mode that spawns nothing. |

Note the deliberate spelling split. Since ADR 003, canonical `--dry-run` means
**simulation** and Cargo's own preview moved to `--cargo-preview`; `--dryrun`
is a hidden compatibility alias selecting the same simulation mode.

Deletion itself is always performed by `cargo clean`, never by direct
filesystem removal, so Cargo's own bookkeeping cannot be bypassed.

Cleanup roots come from three sources, resolved by `resolve_cleanup_roots`
(`src/main.rs:1299`): an explicit `ROOT` argument, `--full` (runs a Full scan,
then uses learned roots), or `--known` (uses only the Routine scope). They are
canonicalized and de-duplicated by `collapse_roots` (`src/main.rs:1745`) so
nested roots cannot produce overlapping deletions.

**The Full cleanup's proof boundary is the learned root (M018).** When the
platform walk could not complete, each learned root is re-walked as its own
walk root and the per-root verdict decides whether that root's subtree was
fully read. A proven root is a cleanup candidate; an unproven root is
disclosed on stderr and its workspaces are removed from the *candidate* set,
each still appearing in the report as `skipped_incomplete_coverage`. If no
root could be proven, the operation blocks with the standard
unproven-ownership scope block; if some root was unproven, the exit code is
`1`. The old gate — refuse the whole Full cleanup because the reconciliation's
exit code was non-zero — is gone.

**The working directory joins the Routine scope (ADR 009).** A bare
`cargo cleanme` run also contributes the operator's position: the workspace
that encloses it, when there is one, and the directory itself
(`src/workspace.rs:736-739`). The two rules that make this safe are that the
universe may only ever **grow** — a wider universe can only reclassify
`private` bytes as `shared`, never the reverse — and that the working
directory joins **only** when the Routine scope does not already reach it
(`src/main.rs:1434-1460`). The second rule is a measurement, not a taste: without
it, a bare run from the home directory turned into a 65-second sweep of
264,183 directories that ended *blocked* on 1,357 unresolvable manifests in
`~/.local/share/Trash`. `cargo cleanme ROOT` is the spelling for that wider
sweep.

The order matters and is not incidental: the root set is resolved *before* the
candidate selection, because `-i` needs resolved roots to list anything at
all, and the proof universe stays wide even when the candidate set is narrow.

---

## 8. Cross-cutting invariants

These are the properties the architecture is shaped around. They are the
things a reviewer should check first in any change.

1. **Activity, not exclusive ownership.** A candidate is actionable when it is
   an artifact directory and every project that uses it is idle.
   `PrivateBounded`, `Shared`, and `ExternalUnproven` are artifact classes.
   `Uncertain` — a source tree, a symlink, or a path that could not be
   identified — is never cleaned. One active owner protects a shared directory.
2. **An allow-list entry never admits an uncertain path.** `allowed_output_roots`
   authorizes a private path that sits outside the cleanup root. It cannot turn
   `Uncertain` into an artifact class. See [Cleanup §5](09-cleanup.md).
3. **Re-validate at the last moment.** Proof work is repeated immediately
   before each spawn, because a workspace can change between scan and delete.
4. **Fail closed on uncertainty.** Every uncertainty becomes a diagnostic, and
   uncertainty propagates *into* state reconciliation — an incomplete Full scan
   is never allowed to delete learned roots it could not observe.
5. **One spawn boundary.** All external `cargo` invocations go through the
   `CargoRunner` / `CleanupRunner` traits, so tests can substitute fakes. This
   is the project's main testability seam — and the source of most of its risk.
6. **Human and JSON are separate projections.** `output.rs` maps domain structs
   to versioned DTOs by hand, so internal refactors cannot silently change the
   CLI's machine contract.
7. **Exit codes are a contract.** `0` success, `1` partial failure or blocked
   scope, `2` fatal error — with the caveats in §9 below.
8. **Learned state is advisory, never authority.** A persistence failure never
   changes an exit code.
9. **The discovery universe may only ever grow.** A wider scope can only
   reclassify `private` bytes as `shared`, never the reverse: adding a
   participant can only reveal a co-owner, never hide one. Narrowing the
   universe is the hazard — it can promote `shared` bytes to `private` by
   hiding co-owners, so a directory an active project still uses would be
   cleaned as if it belonged to one workspace. ADR 009's working-directory
   scope is therefore *added* to the Routine roots and never substituted for
   them (`src/main.rs:1425-1432`, `src/main.rs:1525-1601`). Anything that narrows the universe re-opens
   ADR 006's shared-output hazard.
10. **An unproven root is excluded from the *candidate* set, never from the
    *discovery* set.** M018's Full gate decides coverage per learned root. A
    root whose subtree could not be fully read has its workspaces removed
    from the candidate set — but they are still discovered, resolved, sized
    and classified, so a shared output between a proven root and an unproven
    one stays `Shared`. An idle shared artifact directory is still cleanable.
    Narrowing the *candidates*
    cannot reclassify anything; narrowing the *universe* can, which is
    invariant 9's hazard in a new costume.

---

## 9. Tooling and verification surfaces

| Surface | What it is | Deep dive |
|---|---|---|
| `tests/cli_contract.rs` | 93 contract tests over the CLI surface, exit codes, and reason codes. | [14 — Testing](14-testing-and-verification.md) |
| `tests/end_to_end.rs` | 4 end-to-end tests over a real fixture. | [14 — Testing](14-testing-and-verification.md) |
| `tests/git_worktrees.rs` | 1 regression test over real linked Git worktrees and nonstandard Cargo output paths. | [14 — Testing](14-testing-and-verification.md) |
| `tests/common/` | The shared fixture harness. | [14 — Testing](14-testing-and-verification.md) |
| `src/**/*.rs` inline tests | 715 `#[test]` functions, concentrated in `cleanup.rs` (170) and `workspace.rs` (102). | [14 — Testing](14-testing-and-verification.md) |
| `scripts/` (20) | The contract-checker set: release contract, release identity, staged-release validation, installer contract, doc citations, fixture portability, selector qualification, post-release smoke contract, and the release/benchmark tooling. The exact set is machine-gated — a new checker cannot ship undocumented. | [14 — Testing](14-testing-and-verification.md) §5 |
| `.github/workflows/` (7) | `ci.yml`, `post-release-smoke.yml`, `qualify-cargo-selectors.yml`, `release-binaries.yml`, `release-drift.yml`, `validate-staged-release.yml`, `windows-update-qualification.yml`. | [15 — Distribution](15-distribution-and-release.md) |
| `packaging/` | `install.sh` and `install.ps1` plus their qualification harness. | [15 — Distribution](15-distribution-and-release.md) |
| `release/eggpack/` | `distribution.toml` is the authority for the release target matrix. | [15 — Distribution](15-distribution-and-release.md) |
| `completions/`, `man/` | **Generated** — do not hand-edit. Regenerate with `cargo run --quiet --features dev-tools --bin generate-docs`. | [15 — Distribution](15-distribution-and-release.md) |
| `xtask/` | The `generate-docs` source (feature `dev-tools`); excluded from the published crate. | [15 — Distribution](15-distribution-and-release.md) |
| `docs/` | `USAGE.md`, `AUTOMATION.md`, `INSTALLING.md`, `RELEASING.md`, `TROUBLESHOOTING.md`, `UPDATE.md`. | referenced from the relevant deep dives |
| `examples/` | `traversal-qualification.rs` — the qualification harness. | referenced from the relevant deep dives |
| `plans/` | The decision record: canonical spec, terminology, roadmap, the planning process, ADRs, subsystem roadmaps, milestone plans, closure records. | [Registry](../plans/registry.md) |

Note that `architecture/` is itself outside the `Cargo.toml` `include`
allowlist, so none of this documentation ships in the published crate.

---

## 10. Findings from the deep dives, and their disposition

The deep dives surfaced the items below. Each was then **verified against the
source before any change was made** — three did not survive that check, and one
was materially misdescribed. Status is current as of the commit that fixed
items 1, 7, 8, 10, 11 and 22, as of the v0.2.10 release close-out, which
corrected item 50 and added item 61, and as of the ADR 008 acceptance of
2026-10-21, which added item 62. Items 17, 22, 24, 25, 38, 43, 44, 46, 47,
56, 58 and 62 were re-verified against the M018/M019 code, and item 65 was
added by the same pass. **Re-derived 2026-10-24** (the 0.2.10 interrogation
passes): items 66-96 had been silently dropped from this table by a
re-derivation pass and were restored, items 97-108 were added, and the
corpus's citations, counts and per-platform census were re-derived from the
source in the same passes. **Added 2026-10-25** (the 0.2.11 release candidate):
items 109, 110 and 111 record what the hosted macOS and Windows lanes found —
three cases that asserted a path spelling only Linux produces, the fact that a
lane failing early never reaches the later test targets at all, and a
generated-artifact gate that compared line endings as if they were content.

**Added 2026-12-09** (the C055 corrective): items 114, 115 and 116 record what
the operator-directed live review of 2026-12-08/09 found — a `cargo package`
staging area that disqualified the whole output root, an unproven learned root
that decided the exit code while the machine envelope stayed silent, and the
same output root cleanable alone and refused in scope.

**Added 2026-12-09** (C055's close-out): item 117 records a defect the C055
verification ladder exposed rather than one it caused — the test suite
publishes into the developer's live learned state. It is carried by C056 and is
**recorded, not fixed**; `AGENTS.md` §5 is explicit that a plan which finds a
defect writes a corrective rather than fixing it in place.

**Added 2026-12-26** (the C059 repository interrogation): items 123-141 record
the nineteen defects found by the full-repository interrogation of the 0.2.18
tree and fixed under [C059](../plans/implementation/artifact-discovery-cleanup/c059-repository-interrogation-defect-sweep-corrective.md).

**Added 2026-12-26** (the C060 second repository interrogation): items 142-151
record the ten defects found by the follow-up interrogation of the post-C059
tree and fixed under [C060](../plans/implementation/artifact-discovery-cleanup/c060-second-repository-interrogation-corrective.md).

**Added 2026-12-27** (the C061 third repository interrogation): items 152-158
record the seven defects found by the follow-up interrogation of the post-C060
tree and fixed under [C061](../plans/implementation/artifact-discovery-cleanup/c061-third-repository-interrogation-corrective.md).

**Added 2026-12-27** (the C062 fourth repository interrogation): items 159-168
record the ten defects found by the follow-up interrogation of the post-C061
tree and fixed under [C062](../plans/implementation/artifact-discovery-cleanup/c062-fourth-repository-interrogation-corrective.md).

**Added 2026-12-27** (the C063 fifth repository interrogation): items 169-179
record the eleven defects found by the follow-up interrogation of the post-C062
tree and fixed under [C063](../plans/implementation/artifact-discovery-cleanup/c063-fifth-repository-interrogation-corrective.md).

**Added 2026-12-27** (the C064 sixth repository interrogation): items 180-192
record the thirteen defects found by the follow-up interrogation of the post-C063
tree and fixed under [C064](../plans/implementation/artifact-discovery-cleanup/c064-sixth-repository-interrogation-corrective.md).

**Added 2027-01-01** (the C065 seventh repository interrogation): items 193-211
record the nineteen defects found by the follow-up interrogation of the post-C064
tree and fixed under [C065](../plans/implementation/artifact-discovery-cleanup/c065-seventh-repository-interrogation-corrective.md).

**Added 2027-01-01** (the C066 eighth repository interrogation): items 212-225
record the fourteen defects found by the follow-up interrogation of the post-C065
tree and fixed under [C066](../plans/implementation/artifact-discovery-cleanup/c066-eighth-repository-interrogation-corrective.md).

**Added 2027-01-02** (the C067 ninth repository interrogation): items 226-236
record the eleven defects found by the follow-up interrogation of the post-C066
tree and fixed under [C067](../plans/implementation/artifact-discovery-cleanup/c067-ninth-repository-interrogation-corrective.md).

Items 3-6 are re-verified as of the Phase-11 and Phase-12 closures (all of
C018/C019/C021-C025 are now closed). Their findings were real when recorded and
each is now closed by shipped code; the deep dives that carry them were updated in
the same pass, so these rows point at completed work rather than at a plan.

**Two hundred and thirty-six** findings are recorded here. The count is re-derivable:
it is the number of numbered rows in the table below.

| # | Finding | Status |
|---|---|---|
| 1 | **JSON `scope` label was derived from CLI flags, not the resolved policy.** A scan configured with `scan.root` resolves to `ScanScope::Explicit` but reported `"routine"`. | **Fixed.** Now derived from `policy.scope` via `main::scope_label`, with a regression test that fails against the old code. |
| 2 | **A failed ownership proof at cleanup time is recorded as a per-candidate skip, so the process can exit `0`.** | **Kept deliberately.** Per-candidate ineligibility is a legitimate skip with a typed reason code; the scan-time path still blocks. See the correction below. |
| 3 | **Self-update provenance classification fails *open* in four paths.** | **Closed (C018).** Fail-closed typed provenance shipped: manager-evidence ambiguity is gone and real self-managed installs are preserved. Every published release from 0.1.6 onward refuses without remote acquisition or mutation when local provenance forbids replacement. |
| 4 | **Release integrity rests on HTTPS plus a self-published checksum — no signature verification anywhere.** | **Closed for the planned scope (M011A).** Immutable-release attestation and verification shipped, enabled, and verified live. Independent signing/SLSA was deliberately deferred and remains an open Eggpack trust-model decision; see [Distribution §7.5](15-distribution-and-release.md). |
| 5 | **The live self-update rehearsal is manual** (`workflow_dispatch`-only), and it is the only thing that has ever caught a self-update defect.** | **Closed (M011C).** Automatic on `release: published`, with deterministic predecessor selection and a bounded crates.io-authority wait. Demonstrated four times; run `37561575727` (v0.2.2) was the first green automatic five-lane run and `37652257315` (v0.2.3) is the fourth. `workflow_dispatch` remains the manual recovery path. |
| 6 | **Two `scripts/` files are wired into nothing** — `validate-staged-release.py` (the sole "published bytes == qualified bytes" proof) and `qualify-cargo-selectors.sh`.** | **Closed (M011B, M011D).** Both are now wired: `validate-staged-release.py` runs automatically on a real Eggpack staged draft before human publication, and `qualify-cargo-selectors.sh` runs on a recurring hosted real-Cargo matrix. |
| 7 | **Ten divergences between `plans/output-schema-v1.md` and the code, in both directions.** | **Fixed.** The code is authoritative; the schema document was corrected — `selector_estimate_bytes` nullity, the 19th `reason_code`, the 6th policy disposition, `effective_policy`'s four fields, `units[].detail` always-present, the `outcome` value set, `mode` always emitted, and the scan exit-code case. |
| 8 | **Exit codes responded to only some stderr warnings**, and a failed discovery-state save contradicted the module's own "state is an optimization only" invariant. | **Fixed** for the state-save case: it no longer changes the exit code, which also makes the Full and Routine branches agree. The remaining warning/exit-code asymmetry is documented, not changed. |
| 9 | **Dead public API** in a published crate. | **Kept, documented** in §10.1 below. |
| 10 | **A reachable panic in `traverse::measure_many_targets`**: duplicate indices are forwarded into `dua_core::walk_roots`, whose `assert_eq!` is not a debug assert. | **Fixed.** A repeated index is now measured once and every occurrence of that index reports the same measurement, with a unit test. |
| 11 | **`config.toml` said the ignore/unignore filters apply "only to global discovery"; the code applies them to Routine too.** | **Fixed.** The template comment now states the real rule: filters apply to global and Routine, and an explicit root bypasses them. |
| 12 | **ADR 001 describes symlinked output roots as producing an "inventory diagnostic"; the code makes them inert — no group and no diagnostic.** | **Open.** Adding a diagnostic is not a free change: the scan-time path blocks on *any* non-empty discovery diagnostic, so a new one here widens the block condition. |
| 13 | **The uncertainty contract is enforced at two different thresholds** — `main.rs` extracts three diagnostic categories, `cleanup.rs` blocks on any diagnostic. | **Open, and arguably intentional:** the cleanup path being stricter is fail-closed. Recorded because the asymmetry is invisible from either module alone. |
| 14 | **`discovery_state`'s `covered` skip can drop a root that also intersects uncertainty, before the uncertainty veto is reached.** | **Not a bug — checked and dismissed.** The collapse always replaces an ancestor with a *descendant*, so the remembered set only ever narrows. Narrowing means less cleanup on the next run, which is fail-safe. |
| 15 | **The JSON contract drops the `capability` of an unresolvable manifest.** `UnresolvedOwnershipParticipant` carries `capability: UnknownCapability` (`src/domain.rs:202`), and `workspace.rs` uses it to decide whether the participant *blocks* the run or is merely reported — but `UnresolvedParticipantV1` (`src/output.rs:72-76`) has only `manifest` / `stage` / `reason`. A JSON consumer cannot tell a Cargo-refused manifest from one that merges everything. | **Open — not yet planned.** This is a contract decision, not a documentation fix: the fix is to add the field, which is a schema change. |
| 16 | **`CleanReport.out_of_scope_unresolved` (`src/cleanup.rs:522`) is rendered in the human report (`src/cleanup.rs:643-648`) but has no field in the JSON cleanup DTO.** ADR 007's "the system is not clean, the boundary is" signal exists only in prose. | **Open — not yet planned.** Same shape as item 15: a missing JSON projection. |
| 17 | **`main.rs`'s uncertainty filter is a silent `matches!` over three of the seven diagnostic categories** (`src/main.rs:1922-1929`) — no `_` arm, so it is not compile-checked. `OutOfScope` is correctly excluded, but a future eighth category would silently reclassify an incomplete scan as complete. | **Open — not yet planned.** The right shape is an exhaustive match or an explicit allow-list with a test that fails on a new variant. |
| 18 | **`OutputRootKind`'s human label builder has a `_` arm** (`src/workspace.rs:2106-2112`), so it is *not* compile-checked the way the sort key at `src/workspace.rs:2101-2104` is. A new kind renders as `"output"` rather than failing to build. | **Open — not yet planned.** |
| 19 | **`AutomaticOmission::NotMaintainable` conflated two different causes** — "the path does not exist at a transient origin" and "the path exists but is a non-maintainable location" — and the consequence was that `omission_diagnostics` printed "omitting N *non-maintainable* learned root(s)" for roots that are simply absent. | **Fixed in C038.** The by-design bucket is no longer reported at all: a root omitted because it sits at a known-transient origin is omitted *by design* — the tool would never have cleaned it — so it is not a diagnostic and never reaches the operator. A durable root that has vanished, and a root that is no longer a directory, are still reported. |
| 20 | **`--include` / `--exclude` match the workspace root, not the physical output root** (`src/cleanup.rs:1730`, `src/cleanup.rs:1737`), and neither the flag help nor the config key name says so. A user writing `include = ["**/target"]` gets no match and no warning. | **Open — not yet planned.** |
| 21 | **A configured `scan.root` is silently ignored by a rootless `scan`** — `policy::resolve` returns from its `full` arm before the configured root is read. The behaviour is deliberate (`src/main.rs:1853-1855` says configuration must not narrow the canonical reconciliation command), but the config key's own documentation does not mention it. | **Open — not yet planned.** Documentation, not behaviour. |
| 22 | **The root `long_about` claimed a bare `cargo cleanme scan` is the full machine reconciliation** — the `long_about` at `src/cli.rs:102` has since been rewritten. It was a usage error (exit 2) — the `scan-scope` ArgGroup requires one of ROOT / `--known` / `--all`. Only `cargo cleanme --help` showed the lie; the manpage was unaffected because `xtask` overwrote the root `long_about` with its own block. | **Fixed by C040** (ADR 009). The root `long_about` now states that `scan` **needs a scope** and that `--all` is the full read-only machine reconciliation (`src/cli.rs:32-35`), and the root manpage is generated from that same `long_about` rather than from a generator-side block, so the two surfaces can no longer drift. Discharges [C036](../plans/implementation/artifact-discovery-cleanup/c036-cli-surface-truthfulness-and-documentation-drift-corrective.md) D1. |
| 23 | **A user-facing diagnostic pointed the operator at `scan --full`** — a *hidden* alias that does not appear in `scan --help`. | **Fixed (C036 D3; confirmed by C060 D10).** The diagnostic now reads: no Routine roots are available; run `scan` or scan an explicit root (`src/discovery.rs:441`), and both `scan --full` and `scan --all` are usage errors on the current CLI. |
| 24 | **`cli::absolutize_root` and `main::collapse_roots` disagree about `..`.** The CLI folds `..` lexically; `src/main.rs:1745` canonicalizes, which resolves symlinks first. A relative root whose `..` crosses a symlink names different directories under the two. No test covers the disagreement. | **Open — not yet planned.** |
| 25 | **A root-level `--dry-run` is accepted alongside `scan` and then silently ignored** — the root flag is not global, clap accepts it, and the `Invocation::Scan` arm never reads it. Harmless today because a scan is read-only, but it is the same shape as the discarded-flag defect the `Clean` and `Update` arms were fixed for. | **Open for `--dry-run`; closed for the cleanup flags.** M019 closed the half that mattered: `--full`, ROOT, the policy overrides and `--cargo-preview` handed to `scan`, `config` or `update` are now a usage error (exit 2) rather than a silently discarded flag. `--dry-run` and `--dryrun` are still ignored by `scan` and `config`, which is deliberate — those operations are read-only or local-only, so the flag changes no behaviour. |
| 26 | **One lib test fails on any host whose Cargo version is outside an exact allowlist.** `cleanup::tests::real_temp_project_preview_and_execute_with_redirected_target` expected `Previewed` and got `Skipped`, because `clean_capabilities_from_version` (`src/workspace.rs:286-305`) enables `profile_selector` only for nine exact versions — `1.89.0`, `1.90.0`, `1.91.1`, `1.92.0`, `1.93.1`, `1.94.1`, `1.95.0`, `1.98.1`, `1.99.0` — and the host here is `1.99.1`. The tool skips in the **safe** direction; the *test* was what failed. The defect was the test's **unstated host premise**, and the exact-version allowlist made it structural: the first patch release of any qualified minor is outside the set, so the case had a known expiry date with no alarm before it. | **Corrected by C037** (`plans/implementation/artifact-discovery-cleanup/c037-host-cargo-dependent-selector-premise-corrective.md`); the hosted release is outstanding. The case now derives its expectation from the product's own premise function and asserts a *specific* outcome per premise — a qualified host must preview, an unqualified one must refuse with `SelectorUnsupported` — rather than a disjunction. Proven by mutation in both directions, and the selector-to-Cargo composition is now covered by a host-independent case. No production behaviour changed: `src/workspace.rs` and `release/selector-qualification.json` are byte-identical. |
| 27 | **`traverse::tests::source_scan_short_circuits_recent_files` does not discriminate what it claims.** It writes one fresh file into a *freshly created* temp dir and walks that dir as the root. The root's own mtime is fresh, the root is not excluded from the walk, and `Order::ParentFirst` yields the root first — so `Recent` is returned on the **directory's** mtime before the file is ever examined. The test would still pass if the file were deleted, if the guard ignored files entirely, or if directories were excluded from the evidence. | **Open — not yet planned.** This is the AGENTS.md §4 "green test" shape exactly: a passing test that cannot fail for the reason it claims. It needs a discriminating fixture pair. |
| 28 | **The C028 narrow-absence rule has *zero* discriminating coverage.** Verified by mutation on a scratch copy: deleting the probe (`src/discovery_state.rs:348-355`) leaves **all 17** `discovery_state` unit tests green and **all 62** `cli_contract` integration tests green. The nominal test `complete_certain_full_prunes_only_positively_absent_learned_roots` (`src/discovery_state.rs:1220`) stages roots under `tempfile::tempdir()` with `home: None`, so the **C030** rule at `src/discovery_state.rs:345-347` drops them first — the temp root is forbidden when `home` is `None` (`src/discovery_state.rs:163-175`). The symmetric mutation (deleting C030 instead) fails two tests, confirming C030 is the rule actually under test. | **Open — not yet planned.** The rule is live in production and untested; only the rule that shadows it is tested. |
| 29 | **`discovery_state::tests::zero_retention_disables_expiration_and_nested_roots_collapse` no longer demonstrates its name.** Same fixture problem: the assertion is now `learned_roots.is_empty()`, so the zero-retention path and the nested-root containment collapse are both unexercised. Only the exact-duplicate fold (`src/discovery_state.rs:1118`) is covered. | **Open — not yet planned.** |
| 30 | **Production `uncertainty` is always empty.** All three uncertainty categories now emit `path: None` (`src/discovery.rs:999`, `src/discovery.rs:1202`); `main.rs:1930` drops them, and the same events clear `coverage_complete` (`src/discovery.rs:811`, `src/discovery.rs:1127`), so the scan is incomplete and never publishes. The fail-open `filter_map` edge is therefore the only path — and it is covered by the completeness gate, not by the uncertainty veto. The unit tests at `src/discovery_state.rs:1070` and `src/discovery_state.rs:1221` assert a behaviour the pipeline cannot produce. | **Open — not yet planned.** |
| 31 | **`discovery_state::sweep_own_stale_temps` (`src/discovery_state.rs:688`) has no test at all.** Its own-pid and one-hour scoping is a safety property: it must never delete another publisher's in-flight temp file. | **Open — not yet planned.** |
| 32 | **An unreadable output root is reported as *missing*, not as a diagnostic.** `workspace::has_artifact_entries` returns `Option<bool>`, which cannot distinguish "empty" from "unreadable", so the `None` case folds into `missing_all` (`src/workspace.rs:1722`). An unreadable covering root is therefore reported as absent rather than as a coverage loss — weaker than `output_root`'s own careful "unreadable is not absent" handling (`src/workspace.rs:418-430`). The window is narrow (read permission on the directory only), but it is a fail-closed-reporting hole. | **Open — not yet planned.** |
| 33 | **No test covers a conflicting member→root mapping.** `member_to_root.entry(..).or_insert(..)` (`src/workspace.rs:1044-1050`) is first-writer-wins; a conflict is neither detected nor diagnosed, and the fast path (`src/workspace.rs:909-915`) means a mis-mapped manifest is never re-located in that pass. `TwoWsRunner` (`src/workspace.rs:4173`) covers only the legitimate two-workspace case. | **Open — not yet planned.** |
| 34 | **`workspace::GroupAnalysisInput` (`src/workspace.rs:1808-1816`) is dead** — declared, never constructed, never referenced in `src/` or `tests/`. It is `pub`, so it is semver-visible. | **Open — not yet planned.** It joins the §10.1 dead-API list if the owner decides to record it there. |
| 35 | **The doc-citation gate checks only the `file.rs:N` form, not the bare `:N` form** — and the bare form is the *dominant* convention inside the deep dives: **2,876** bare `:N` citations across the set, against **3,194** explicit `file.rs:N` citations (the checker's own regex). `architecture/09-cleanup.md` alone has 687, `architecture/07-workspace.md` 442, `architecture/13-orchestration.md` 407, `architecture/05-discovery.md` 358. So most in-file citations are **not** machine-gated; only their file existence and range are. | **Open — not yet planned.** The reviewers compensated by resolving the bare citations against their anchored file in a separate pass and converting script citations to an explicit "script lines N" form. The gate itself was not changed. |
| 48 | **The `-i` selection surface is covered only by its usage-error refusals.** The `Terminal` trait (`src/interactive.rs:102`) is an injectable seam and its `restore` is asserted on unwind (`src/interactive.rs:2786-2789`), but the integration suite runs without a terminal, so the selection session itself has no integration coverage — only the refusals do. | **Open — not yet planned.** A pty-backed integration case would close it; the repo already knows a pty harness is the missing piece (C023 §11.4). |
| 49 | **`scripts/validate-staged-release.py` discards the evidence it collects.** `report()` is `for message in notes: pass` (`scripts/validate-staged-release.py:479-480`). The gate still fails closed and the exit code is right, but the measured glibc floor per Linux target, the manifest-agreement summary, and the "installed bytes match the release asset digest exactly" confirmation never reach the operator or the CI log. | **Open — not yet planned.** The verdict is trustworthy; the supporting numbers are invisible. |
| 50 | **The published-release count is hand-maintained in three places, and drifts.** `docs/INSTALLING.md`, `AGENTS.md`, and `.skills/release-and-distribution/SKILL.md` each state "N releases are published; M are installable" in prose, with no gate over any of them. The count has now drifted at least three times: it read "Fifteen" when there were sixteen, it read "Sixteen" when there were seventeen, and it read "Seventeen" when there were eighteen. The three copies can also disagree with *each other*, and the number is not derivable from the tree — the tags and crates.io are the only authorities, and nothing resolves the prose against them. | **History — tracked as C036 D29.** The count this finding quotes is the count at the time of the finding; it is history and is not to be corrected backwards. What the finding identified is now gated: `scripts/check-published-counts.py` resolves the published-release count against the tree's `v*` tags and fails when the prose disagrees with them, so the next release cannot drift the same way. Two copies carry the count today — `docs/INSTALLING.md` no longer does — and both are the two the gate reads. |
| 51 | **`scripts/check-post-release-smoke-contract.py` has a stale docstring.** It still says the smoke workflow "is manually dispatched only, so it cannot run on a push" (`scripts/check-post-release-smoke-contract.py:15`), but M011C made the automatic `release: published` trigger the primary path. The *code* (`scripts/check-post-release-smoke-contract.py:174-208`) was correctly updated and requires exactly `workflow_dispatch` **and** `release: types: [published]` — so the guard is right and only its prose is wrong. | **Open — not yet planned.** The same shape as D2: a guard that is correct while its explanation is not. |
| 52 | **Nothing enforces that the installer destination is never inside a Cargo root** — the property the self-update path depends on. It holds by convention and by reading the source, not by a check. | **Open — not yet planned.** |
| 53 | **The six agent skills in `.skills/` carried fabricated facts, and no gate could have caught them.** `json-and-exit-contract/SKILL.md` asserted exit codes `17` and `18` — neither exists anywhere in `src/`; every `AppError` exits `2` (`src/main.rs:36`). The same file listed four reason codes (`skipped_permission_denied`, `skipped_io_error`, `skipped_never_authoritative`, `skipped_dryrun`) with **zero** occurrences in `src/`, `tests/`, `plans/output-schema-v1.md`, or `docs/`. `cleanup-safety/SKILL.md` named a `Preview` mode (there are three — `Execute`, `Simulate`, `CargoPreview`, `src/cleanup.rs:28-38`) and described the superseded ADR 007 whole-scope block. `discovery-and-ownership/SKILL.md` asserted a `[package] ignore` feature that does not exist and described the duplicate-index panic as live (it was fixed at `src/traverse.rs:206-208`). | **Fixed in this pass.** All six skills were re-derived from source and corrected; two new skills (`cli-surface-and-argv`, `terminal-and-interactive`) cover the trap classes that had none. Root cause is item 54. |
| 54 | **The doc-citation gate covers `architecture/*.md` and nothing else.** `scripts/check-doc-citations.py` resolves the `file.rs:N` form inside `architecture/` only. `.skills/`, `docs/`, and `README.md` are **ungated**, so a skill or a user-facing document can drift indefinitely with no mechanical signal — and it did, in both places. | **Open — not yet planned.** A citation gate over `.skills/` and `docs/` is the mechanical fix; it is not one, because those files are prose-heavy and their citation forms are inconsistent. Until it exists, re-derive skill and doc claims from source rather than copying them forward. |
| 55 | **`architecture/07-workspace.md` carried the superseded ADR 007 whole-scope block** in two places — naming a `Preview` mode that does not exist and saying an unresolved manifest "blocks the whole scope", while `architecture/09-cleanup.md` correctly documented the scoped boundary in the same repository. | **Fixed in this pass.** Corrected to the ADR 007 three-way split, with the boundary rule and the regression test named. |
| 56 | **`architecture/05-discovery.md` asserted that the uncertainty vector "still carries known, path-specific uncertainty into `reconcile_full`"** — while `architecture/06-discovery-state.md` correctly documented that it is always empty. All three uncertainty categories are emitted with `path: None` (`src/discovery.rs:429-436`, `:1127-1149`), so `filter_map(|d| d.path.clone())` (`src/main.rs:1919-1931`) drops every one of them. | **Fixed in this pass.** |
| 57 | **The per-platform inline-test census disagreed across three documents and with itself.** `test-evidence/SKILL.md` claimed 320 declared / 318 Linux / 296 Windows / 317 macOS; `architecture/14-testing-and-verification.md` claimed 450 / 448 / 420 Windows; and a figure of 443/415 was in circulation. The truth is **450 declared, 448 Linux, 411 Windows, 445 macOS** — 35 `#[cfg(unix)]` and 4 Linux-only gates. A naive grep for `#[cfg(unix)]` immediately above `#[test]` finds 26, because nine of the 35 have the gate *after* the `#[test]`. | **Fixed in this pass.** All three documents now state the current census — **531 declared / 529 Linux / 487 Windows / 526 macOS** after M018, M019, and C042 — and the derivation method (a brace-tracking evaluation against `rustc --print cfg --target <triple>`, cross-checked against `cargo test --lib -- --list`) is recorded so the next reader can re-derive rather than copy. The naive grep finds 30 of the 40 `#[cfg(unix)]` gates, because ten have the gate *after* the `#[test]`. **Re-derived 2026-10-24**: the census is **602 declared / 600 Linux / 547 Windows / 596 macOS** — 50 `#[cfg(unix)]` and 5 Linux-only gates — and the naive grep finds **38** of the 50 `#[cfg(unix)]` gates, because twelve have the gate *after* the `#[test]`. The Windows figure is build-verified again: the three test binaries cross-compiled for `x86_64-pc-windows-gnu` carry exactly the 547 derived test names and none of the 55 excluded ones. |
| 58 | **Eight source comments still describe the pre-ADR 007 whole-scope block.** `src/cleanup.rs:802-809`, `src/cleanup.rs:835`, `src/cleanup.rs:1912-1914`, `src/cleanup.rs:2863-2868`, `src/main.rs:330-338`, `src/main.rs:686-693`, `src/main.rs:895-904`, `src/main.rs:1521-1524` say "whole-scope" where the behaviour is boundary-scoped. The matching test comments that say the old rule was pre-change are historical, so they are not counted as stale source comments. | **Open — not yet planned.** Deliberately **not** fixed in this pass: the diff is documentation-only by design, and editing `src/` shifts line numbers that 2,742 bare citations depend on — which `AGENTS.md` §5 forbids doing casually. The correction needs a corrective that re-derives the affected citations in the same change. Recorded as C036 D27. |
| 59 | **Several inline tests assert on wall-clock and thread-scheduling observations, so the suite is load-sensitive.** `cleanup::tests::proof_refresh_parallelism_is_bounded_and_results_stay_deterministic` asserts the observed peak proof-refresh concurrency equals the reported counter, and `cleanup::tests::real_temp_project_preview_and_execute_with_redirected_target` asserts a recency-window reason code. Under CPU contention the observations move and the assertions fail. Measured: on the C038 tree, 8 consecutive `cargo test --all-targets --all-features` runs with an idle host all passed, and the same tree run concurrently with a build failed; on the **unmodified baseline** (`426cb72`) under the same contention, three tests failed — the same two plus `workspace::tests::real_conventional_workspace_is_private_bounded`. | **Open — not yet planned.** Pre-existing, and not a C038 regression: the baseline fails under the same load. The lesson is the repository's own — *a green test proves only that its own premises hold*, and here one of the premises is an unloaded host. A fix belongs with the real-Cargo fixtures, not with a corrective that changed no fixture. |
| 60 | **The `-i` selection surface was a *list*, not a *finder*, and it was built that way on purpose.** The frame was exactly the terminal height (`list_rows()` returned `height - CHROME_LINES`), so the list filled the screen instead of being a window; there was no scroll-position indicator, no paging key (`Key` had no PageUp/PageDown/Home/End), and the absolute path of every row occupied most of the width while the part that distinguishes one workspace from another sat at its far end. Every row repeated the word `private`, whether or not that was news. The surface was **functionally correct** — every defect here is a presentation defect — but the module's own tests asserted the *shape* rather than the *usability*, and one of them (`the_frame_is_exactly_the_terminal_height_and_never_overflows_the_width`) **pinned the defect as the contract**. | **Fixed in C039.** The frame is now a bounded page of at most fifteen rows that never outgrows the terminal; a row is named by the shortest path suffix that identifies it uniquely among the candidates; the reclaimable size is right-aligned; the ownership column is omitted when it would say the same thing on every row; the gutter marks the window edges and the cursor; and the surface renders colour, opt-out via `NO_COLOR`. The NOR/INS model and the published key table are unchanged. The test that pinned the old shape was rewritten to pin the new property, and the evidence is a pty capture of the real binary, not a string comparison — the repository has no pty harness (finding **48**), so the rendered surface had never been observed by a test. |
| 61 | **The update path's candidate spawn can fail with `ETXTBSY` under load, and the failure is a *spawn* failure rather than a *proof* failure.** `run_bounded` (`eggup-core-0.1.2/src/candidate.rs:141`) executes the staged candidate to prove its identity before the commit; when the staged file is still open for writing at that instant, `execve` refuses it with `Text file busy (os error 26)`. The transaction aborts before the commit and the error is reported, so **nothing is deleted and the ownership proof is untouched** — but the same path runs in production during a real `cargo cleanme update`, so a user can be handed a failure they cannot act on. Found by the v0.2.10 release gate: it failed on the first run and passed on the second with an identical tree. `src/update.rs` is untouched by C039 and C040, so the defect is **pre-existing** and not a regression. | **Open — tracked as C041.** The mechanism is narrowed but **not proven**: the next step is instrumentation, not more reading, and the plan requires a reproduction that fails against the current code. Upstream `eggup-core` 0.1.3 was diffed against 0.1.2 and does **not** carry the fix (`run_bounded` is byte-identical), so "pin upstream until it lands" is not available. Re-measured: the test alone passed 40 of 40 consecutive runs, and an 8-way parallel full-suite burst passed 8 of 8. **Amended 2026-10-27**: the disposition above was true when it was written and is **no longer** true of the product's window. A bounded `ETXTBSY` retry of the candidate execution landed on 2026-10-22 (`a7191a8`) and shipped in **v0.2.11** — `src/update.rs`: `is_text_file_busy` at `:1223`, `retry_while_busy` at `:1237-1258`, wrapped around the identity check at `update.rs:1526-1531` — so the failure this finding describes is mitigated on exactly the path that failed, and the retry is absent from v0.2.10, the tree the release gate failed on. The finding stays **open**: a mitigation does not name the mechanism, and C041's acceptance criteria — a deterministic reproduction, the offending descriptor, and a green gate over 50 whole-suite runs taken **under load** (see finding **96**) — are still unmet. C041's plan is amended on 2026-10-27 to record the same facts. |
| 36 | **`cargo cleanme -i` leaves the terminal cursor hidden when the session ends in NOR mode.** `session_loop` hides the cursor at `src/interactive.rs:1488` and the per-frame call at `src/interactive.rs:1088` sets it to `mode == Insert`. The commit and quit arms (`src/interactive.rs:1092-1095`) rewind and clear **without restoring it**, and `set_cursor_visible(true)` is never called anywhere in the crate. `RawModeGuard` restores the terminal *mode* (`disable_raw_mode`) but cursor visibility is a separate escape sequence; `main.rs` has no cursor handling at all. The existing test `the_driver_shows_the_hardware_cursor_only_in_insert_mode` (`src/interactive.rs:1838-1850`) asserts the *last* recorded value is `Some(false)` — it **pins** the behaviour rather than catching it. | **Closed in C042; fixed and shipped in v0.2.11.** Driven over a raw pty: the tool emitted `ESC[?25l` (Hide) twice and `ESC[?25h` (Show) **zero** times, then exited 0 with `cargo-cleanme: interactive selection cancelled; no cleanup commands were run`. The operator's shell is left with no visible caret. The module's own argument — "a tool that can leave a terminal in raw mode is not shippable" — applies verbatim to the cursor. |
| 37 | **`-i` and non-`-i` disagreed on the exit code for a scope that has roots but no cleanup units.** `run_interactive` refused an empty candidate list (`src/interactive.rs:1665-1667`), and the orchestrator mapped that to `AppError::Config` (`src/main.rs:783-793` at the time) → **exit 2**. The same scope without `-i` reported zero units and exited 0. | **Fixed in C038.** The empty surface is now a plain negative result: `SessionResult::NothingToClean` → one line, `Nothing to clean.`, on stdout, exit 0. The two spellings of one scope now agree. |
| 38 | **`plans/output-schema-v1.md` is missing a reason code the code actually emits.** The schema listed 19 `reason_code` values while the code emitted **20**; the missing one was `skipped_outside_selection` — the value M014 actually emits for a workspace outside the selected scope (`src/cleanup.rs:1686`). M018 added a twenty-first, `skipped_incomplete_coverage`. | **Closed.** The schema document carries every `CleanupReasonCode::as_str` value (`src/cleanup.rs:757-783`). C047 and M022 added `skipped_root_blocked` and `skipped_output_claim`; the list is twenty-three values, and the envelope gained no field. |
| 39 | **`plans/output-schema-v1.md` describes a non-UTF-8 path as using "the platform escaped debug form".** `output::path` (`src/output.rs:284-288`) now uses `to_string_lossy()`, so both the human and the machine output render `U+FFFD` and **agree** — the schema's description of a divergence that no longer exists is stale. The schema's own wording ("are UTF-8 strings when representable") is also wrong: a path is always a UTF-8 `String`, representable or not. | **Open — not yet planned.** Note the consequence: `output::path` is lossy and therefore **not injective**, so a JSON path string must not be used as a join key. |
| 40 | **`plans/registry.md` contradicts itself about the self-update smoke.** The M011C row says the automatic smoke is "demonstrated three times" while the evidence table below it lists **seven** green automatic smokes. | **Discharged 2026-11-10.** The registry is again the open-work list. The duplicated smoke essay is gone; the counts stay in the closure records and `CHANGELOG.md`. Line citations into the old registry text are historical. |
| 41 | **`progress::set_determinate_total` (`src/progress.rs:323`) is dead *and* internally inconsistent.** It sets the bar's total without zeroing `determinate_done`, unlike `apply_total` (`src/progress.rs:336`). It is the one path that can leave the displayed total and done-count mismatched. It has zero callers. | **Recorded in §10.1** — M020 confirmed zero call sites and removed its `set_length` call, so the inconsistency is now state only. The public item is kept deliberately (see §10.1's semver note). |
| 42 | **The progress bar's message template hardcoded `"analyzing {done}/{total} …"` whenever a total existed**, so a `CleanupExecute` bar read *"analyzing 3/12 …"*. The root cause was the duplicated counter set, not the label. | **Closed by M020.** The renderer now composes the whole line from the phase label (`src/progress.rs:336`) and the fraction (`src/progress.rs:353`), so every phase names itself: *"scanning…"*, *"resolving workspaces…"*, *"analyzing output 3/12…"*, *"cleaning…"*. The phase also moved out of the bar's *prefix* into its message, because indicatif's default spinner template (`{spinner} {msg}`) never renders the prefix — so the transitions had never been visible at all. |
| 43 | **`--format json` on an attended terminal gets no progress at all.** The format gate at `src/main.rs:1621-1622` suppresses the renderer on anything other than `OutputFormat::Human`, regardless of whether stdout is a pipe. Progress is on **stderr**, so a `jq` consumer is unaffected by it — and the log mode's suppression is independently justified, but the JSON mode's is not. A minutes-long `--format json` scan gives the operator nothing. | **Open — not yet planned.** |
| 44 | **The contract tests do not cover the whole contract.** `cleanup_reason_codes_have_stable_contract_names` (`src/cleanup.rs:6467`) covers part of the reason-code vocabulary and omits `skipped_ownership_unproven`, `skipped_outside_selection`, `skipped_incomplete_coverage`, `selector_unsupported`, and `selector_invalid`. `policy_dispositions_have_stable_json_names` covers **5 of 6** dispositions — it omits `selector_estimate_unavailable`. | **Open — not yet planned.** The stable-name tests are the only guard on the published string vocabulary, so those five codes and one disposition stay unguarded. C047 and M022 added `skipped_root_blocked` and `skipped_output_claim` to the stable-name test; that does not cover the five already omitted. |
| 45 | **The positive `allowed_output_roots` path is untested end-to-end.** `config.toml` calls the field "operationally redundant" and the code advertises the remediation at `src/cleanup.rs:1228-1235`, but no test shows a `PrivateBounded` group outside every clean root becoming `Cleaned` through an allowed root. | **Open — not yet planned.** This is the one path where *authorization* — not proof — is what makes a group cleanable, so it is the path most worth an end-to-end case. |
| 46 | **Two error paths in `main.rs` report an unmeasured zero.** `src/main.rs:947` and `src/main.rs:970` build a `CleanReport` after the engine returned `Err`, so the out-of-scope count it had computed was discarded and `out_of_scope_unresolved` is set to `0` — an unmeasured zero on a path that *did* traverse. The other two report sites (`src/main.rs:694`, `src/main.rs:713`) are correct. | **Open — not yet planned.** A machine consumer reading `out_of_scope_unresolved: 0` cannot tell "nothing was out of scope" from "we never got to count". |
| 47 | **The one-JSON-document guard is asserted by a string check, not behaviourally.** `tests/cli_contract.rs:3554-3604` asserts that `src/main.rs` contains the text `"enum EmitReport"`. Renaming the enum breaks the test — good — but keeping the enum while every call site passes `EmitReport::Yes` leaves it green, and the two-JSON-documents bug returns. A source check on the *call site* (`src/main.rs:102-109`) would be a stronger, equally cheap assertion. | **Open — not yet planned.** AGENTS.md §4's own lesson in miniature. |
| 62 | **The Full cleanup operation is unreachable for an ordinary user.** `cargo cleanme clean --full` runs a Full reconciliation first (`src/main.rs:1546`), and a platform-root walk by a non-root user is **never** complete, so `policy::full_cleanup_roots` (`src/policy.rs:567-616`) refuses the non-zero reconciliation code (`src/policy.rs:567-616`) and the operation exits **2** before it cleans anything. The refusal is unconditional in practice, not merely common: it happens because regions that are irrelevant to the cleanup — `/var`, `/snap`, `/run` — are unreadable, not because anything about the learned roots is unproven. **Verified live** on 2026-10-21 (uid 1000): exit `2`, stdout empty, 128 permission-denied traversal errors under `/`. The gate is unit-tested, but only with a literal `1` (`src/policy.rs:1392-1394`), so the test proved its own premise and never that a real machine produces that code. | **Closed by M018.** The Full cleanup's proof boundary is now the **learned root**: a root whose traversal completed is proven and cleaned, one whose traversal did not complete is skipped with a typed reason (`skipped_incomplete_coverage`), and the operation proceeds with the roots it can prove. The gate returns a `FullCleanupVerdict` (`src/policy.rs:514-521`) instead of refusing wholesale; the C028 property (no fresh in-memory generation, no cleanup) is unchanged. A run that could not prove every root exits `1`, and a run that proved none blocks rather than exiting 0 with zero rows. M019 then made `cargo cleanme --full` the canonical spelling. The disclosed residual — an unknown participant in an unreadable region outside every learned root cannot be disproven — is the same shape as ADR 007's out-of-boundary residual, and it is disclosed rather than fixed. |
| 63 | **The cleanup's human surface wrote control characters in a path raw.** `cleanup::escaped_path` returned a valid-UTF-8 path unchanged, so a directory whose name contained a newline or an escape sequence wrote that sequence straight into the terminal — the exact hazard `report::path_text` was written to prevent. The machine surface already escaped, so the two surfaces disagreed about the same path. | **Closed by M020.** Both human surfaces now render paths through `HumanOptions::path` (`src/report.rs:36`), which escapes control characters and degrades non-UTF-8 to U+FFFD; `escaped_path` is gone. |
| 64 | **The citation gate cannot detect the defect it exists to prevent, and the corpus had drifted.** `scripts/check-doc-citations.py` resolves the `file.rs:N` form and checks that the file exists and the line is **in range** — it never checks that the line still *says* what the sentence claims. So a citation whose content has moved is silently green. Measured on 2026-10-21: **412 citations across 24 live documents** pointed at lines whose content had moved since the citing line was last written — 70 in `architecture/01-domain-and-errors.md`, 44 in `architecture/overview.md`, 36 in `architecture/14-testing-and-verification.md`, 33 in `architecture/07-workspace.md`, 30 in `architecture/03-config-and-editor.md`, 23 in `architecture/16-interactive.md`, and 19 each in `architecture/08-traverse.md`, `architecture/09-cleanup.md` and C036's own D-table. A reader following a pointer landed on unrelated code. The drift was **pre-existing**: it is the accumulated cost of the rule in `AGENTS.md` §6 that a line-shifting fix invalidates every citation past that point while the prose keeps reading as true. | **The drift is corrected; the gate gap is not.** All 412 were re-derived against the current source — 409 mechanically and 3 by hand — each accepted only when the mapped lines carried **identical** content — never shifted arithmetically — and the mechanical passes' diff was verified to contain **no prose change**: every changed line differed only inside a citation's numbers. The gate gap is tracked as **C036 D34 / WP-10**, which proposes a checked-in citation manifest and a content check; the 224 corrected citations are its baseline. Historical records are exempt by design: closed and superseded plans keep their own baseline citations, and ADR 004 pins its citations explicitly ("as of the M015 landing"). **Amended 2026-10-27**: the drift **recurred**, and the re-derivation of 2026-10-25 was aligned to the **wrong baseline** — the *v0.2.10* tree (`270cceb`), which the post-0.2.10 sweep (`a7191a8`, `3df22cd`, `4687765`, `570b6f4`) left **10,218 insertions and 1,606 deletions** behind; it changed **all sixteen** modules. Measured on 2026-10-27: `Provenance::CargoManaged { .. } => "cargo_managed"` is at `src/update.rs` line 187 in the 0.2.10 tree (`270cceb`), at `src/update.rs` line 198 in the tree the measurement was made against (`570b6f4`), and at `src/update.rs:183` in the current tree, and the corpus cited 187; `.with_integrity(IntegrityRequirement::Sha256(*manifest.digest()))` is at `src/update.rs` line 1175 in the 0.2.10 tree, at `src/update.rs` line 1374 in the 2026-10-27 tree, and at `src/update.rs:1492` in the current tree, and the corpus cited 1175. **Re-derived 2026-12-21**: the 0.2.10 location was corrected from `158-159`, which named `release_asset_url`, and every later number now names the tree it was measured in and carries the current tree's location beside it. **552** citations whose cited block is content-identical in a candidate baseline and in the current tree were re-derived on 2026-10-27 — the same standard the 2026-10-21 pass used (*"each accepted only when the mapped lines carried identical content"*), never shifted arithmetically — and the pass changed **citation numbers only**: of 523 changed line pairs, **520** differ only inside a citation and **3** are the deliberate prose amendments recorded in C036 D49/D50. The remainder is **open**: 2,744 citations could not be verified or re-derived mechanically — 561 that an anchor places unambiguously but whose range needs a human's confirmation, 1,577 that need hand review, 547 with no code anchor to re-derive from, 47 whose target no longer exists, and 12 that name a vendored dependency rather than this repository. Tracked as **C036 D50**. **The gate gap is still not built**: `scripts/check-doc-citations.py` checks that a cited line is *in range*, not that it still *says* what the sentence claims, so this will recur after the next sweep. |
| 65 | **The `CleanupOverrides` doc comment still denies the shipped surface.** `src/cli.rs:353-357` says the policy overrides "live only on the `clean` subcommand by design (M012A work package D): bare maintenance intentionally uses the configured/default policy rather than cloning the whole advanced option surface onto the root command." M019 put them on the root — that is the whole point of ADR 008 §4b — and the type's own fields are now read from the root's flags. The comment is not a doc nit: it states the *reason* a reviewer would use to reject the change that was made. Forty-two sibling source comments still spell the pre-M019 invocations (`clean ROOT`, `clean --full`, `clean --known`) where the canonical spelling is now the bare root; those are stale but not false, because the alias still works. | **Open — not yet planned.** The same shape as item 58: the code changed and the prose that describes it did not. It is a one-line source comment fix, but it belongs to whoever owns `src/`, not to a documentation pass. |
| 67 | **The interactive frame did not fit the terminal it was painted on, in either axis, and the test that should have caught it asserted a *clamped* geometry.** The frame's width was `max(40, terminal_width)` — clamped **up** — so in a terminal narrower than forty columns every frame line wrapped: the frame occupied twice the rows it claimed, and the erase — which moves up by the frame's *line count*, not by the rows it occupies — left the mangled frame standing above the operator's prompt. The surface was **not cleaned up**. The frame's height was bounded in *lines* against the terminal's height, but the frame *occupies* one row more than its line count, because every line ends with a newline and the last one moves the cursor onto the row below; a frame whose lines equalled the terminal's height therefore **scrolled** the terminal, pushing its own title line — the arithmetic `N selected of M, X reclaimable` — off the top in any terminal shorter than ten rows, and pushing the operator's scrollback up with it. The test `the_frame_is_bounded_and_never_overflows_the_width` asserted that the frame fitted `max(w, MIN_WIDTH)`: it was green *because* it blessed the clamp. | **Fixed in C043.** The frame adopts the terminal's geometry exactly, and the layout degrades so that it fits: the reclaimable column goes first, then the ownership column's wording, and the name keeps what is left. The frame's *rows* are bounded by the terminal's height, and the chrome gives way — the key-hint bar, then the column header, then the all-toggle row — so the title, the status line and a candidate row survive in a six-row terminal. A terminal too small for the surface to be useful is refused with an actionable message, before the listing spawns anything. The two tests that pinned the defect were rewritten **first**, and all eight mutations of the fix are caught. |
| 66 | **The interactive surface was painted with a bare newline, which in raw mode is a linefeed *without* a carriage return.** `crossterm 0.28`'s `enable_raw_mode` calls `cfmakeraw`, which clears `OPOST`, so every frame line started at the column the previous one ended in. The frame occupied **twice** the rows it claimed, every line lost its first character to the row above, and the rewind — which moved up by the frame's *line count* rather than by the rows it actually occupied — erased most of the frame it was meant to keep. On a 30-row terminal with four candidates, the operator saw one candidate, a broken key-hint bar, and the hint bar's leading bracket gone. The defect was invisible to the suite because the `Terminal` seam records *lines*, not bytes: a fake cannot see a byte-level defect, and a frame is bytes. | **Fixed in C042.** The byte stream is now a pure function (`frame_bytes`, `rewind_bytes`, `clear_bytes`), every line begins with an explicit carriage return, and the rewind moves to column zero before it moves up. The tests replay the stream through an in-test terminal emulator that models xterm's pending-wrap rule, so the rendered geometry is asserted for the first time. Verified live over a raw pty: the frame now lands on the nine rows it claims, each at column zero, with every character intact. |
| 68 | **The `clean` alias's compatibility guarantee is guarded in one direction only.** The only guard on the alias's surface, `compatibility_aliases_are_hidden_but_accepted` (`src/cli.rs:2515`), enumerates the alias's own ids — twelve hidden and two visible — and asserts that the alias *carries* them. It asserts nothing about the **converse**: that the alias accepts every cleanup flag the root declares. The converse does not even hold structurally today: `interactive` is declared only on the root (`src/cli.rs:169-170`) and reaches the alias solely because the flag is `global = true`, so the guard's list is already a hand-maintained approximation rather than a derivation. M019's design makes the root the canonical home for every future policy override; an override added to the root and not mirrored onto the alias yields `cargo cleanme clean --new-override` → *"unexpected argument"* → exit `2`, and a spelling published since v0.2.0 stops working with the whole suite green. M019's acceptance criterion *"No published spelling is removed; `clean` still accepts everything it accepts today"* is satisfied today but discharged by reading a diff — nothing enumerates "everything it accepts today", so the guarantee can only be broken quietly. |  **Fixed in C045.** The converse guard now exists: `the_alias_accepts_every_cleanup_flag_the_root_declares` (`src/cli.rs:1381`) reads the clap model, asserts that every cleanup flag the root declares is carried by the alias, and *parses* each of them through the alias — so a flag that exists on one level and not the other fails the suite. It is discriminating, not vacuous: adding a root-only cleanup flag was verified to fail it, with the flag's name in the message. The hand-maintained id list is gone; the guard derives the list from the model. |
| 69 | **The cleanup surface is declared twice, and the scope rule is implemented twice.** The root declared twelve cleanup flags and the alias declared the same surface again. The scope rule was derived twice as well: `root_cleanup_request` and `merged_cleanup_request` each matched on three arms from a different view, joined by a bespoke merge layer (`merge_overrides`, `merge_one`, `merge_many`, `merged_clean_mode`). One new flag therefore costs **four** edits — the root declaration, the alias declaration, the merge layer, and the guard's hand-list — and **item 68** is the consequence. The duplication is invisible at runtime: both spellings resolve to the same `Invocation`, so no behavioural test can observe it. |  **Fixed in C045.** The cleanup surface is declared once — `CleanupFlags` (`src/cli.rs:33-89`), flattened into both the root (`src/cli.rs:171-173`) and the alias (`src/cli.rs:273-275`) — and the scope rule is implemented once: `cleanup_request` (`src/cli.rs:517-607`) folds the two levels into one `CleanupRequest`, and the bare invocation is that same derivation with an empty alias. One new flag now costs one edit. The merge layer (`merge_overrides` `src/cli.rs:815-840`, `merge_one` `src/cli.rs:842-849`, `merge_many` `src/cli.rs:852-860`, `merged_clean_mode` `src/cli.rs:692-702`) still exists — it merges *two levels*, and no longer declares a second copy of the surface. |
| 70 | **The MSRV lane is red at `main`: a test asserts a rendering the qualified-host case never produces.** `cleanup::tests::real_temp_project_preview_and_execute_with_redirected_target` asserts that a profile-scoped preview's report contains `output-union before`. That string is the **row** renderer's label (`src/cleanup.rs:957`); the **summary** renderer takes a different branch when a selector is present in a non-Execute mode (`src/cleanup.rs:843-846`) and prints *"the selector's reclaimable size is not measured (output union …)"* instead. The test's premise is derived from the host's own Cargo (`runtime_clean_capabilities`, `src/cleanup.rs:5637`), and the qualification policy qualifies Cargo 1.89 — so on the MSRV lane the selector **is** qualified, the preview runs, and the summary branch is the one that renders. The assertion therefore expects a string the qualified case does not produce. Reproduced at `main` with C045's changes stashed, so the corrective did not cause it: `cargo +1.89 test --locked --lib cleanup::tests::real_temp_project_preview_and_execute_with_redirected_target` fails, the same command on the current stable toolchain passes, and running the 1.89 compiler with a **stable** `cargo` on `PATH` passes — which is the decisive isolation of the host Cargo's version as the variable. The CI MSRV lane (`cargo +1.89 test --locked --all-targets`) therefore fails at `main`, independently of this corrective. | **Fixed by C046** (`plans/implementation/artifact-discovery-cleanup/c046-msrv-lane-test-assertion-corrective.md`). The assertion is derived from the premise that *is* consulted; it is the rendering it expects that was wrong. The test now asserts the **quiet** surface's summary wording — *"the selector's reclaimable size is not measured (output union …"* — and a second test pins the **verbose** row label `output-union before`, so both renderings are pinned and neither is asserted by accident. The production rendering is unchanged. `cargo +1.89 test --locked --all-targets` now exits 0. |
| 71 | **The published per-platform test census was wrong on Windows by 16, and the correction that fixed it was never re-derived.** Item 57 corrected the census to **563 declared / 561 Linux / 500 Windows / 558 macOS** and recorded the method. The Windows figure was still wrong: the derivation counted `#[cfg(unix)]` *gates* rather than the *tests* those gates exclude, and the premise it rested on — "a gated block holds further tests" — is false, because every gated block in test scope sits **inside** a test function, where removing it removes no test. The true figure was **516**. The error then survived M018, M019, C042, C043 and C045 unchanged, and was published in four documents. | **Fixed.** The census is re-derived from the source by the method `AGENTS.md` §6 prescribes, and the Windows figure is now **build-verified** rather than asserted: the test binary cross-compiled for `x86_64-pc-windows-gnu` carries exactly the derived set of tests and no others, and the Linux figure reproduces `cargo test --lib -- --list` name for name. The current census is **585 declared / 583 Linux / 536 Windows / 580 macOS** (the Windows number is 536 after this pass's own new tests). **Re-derived 2026-10-23** (the 2026-10-23 defect sweep): **594 declared / 592 Linux / 542 Windows / 588 macOS** — the Windows figure was re-verified by cross-compiling the test binary for `x86_64-pc-windows-gnu` and confirming that all 542 derived test names are in the binary and none of the 52 excluded ones are. All four documents state it, and the derivation — including the cross-compile check — is recorded so the next reader can re-derive rather than copy. **Re-derived 2026-10-24**: **602 declared / 600 Linux / 547 Windows / 596 macOS** — 50 `#[cfg(unix)]` and 5 Linux-only gates. The Windows figure was re-verified by cross-compiling the three test binaries for `x86_64-pc-windows-gnu` and confirming that all 547 derived test names are in the binaries and none of the 55 excluded ones are; the Linux figure reproduces `cargo test --lib -- --list` name for name. |
| 72 | **The cleanup engine's authorization verdict was a prose substring match.** The engine decided whether a unit was blocked by searching a human-readable message for the word "authorization". A directory whose *name* contained that word — `cleanup authorization root` — turned the match on, and the run refused with exit `1` instead of completing with exit `0`. The decision that governs deletion was taken against English text, and the text was written for humans. | **Fixed.** The verdict is a typed `BlockReason` (`src/cleanup.rs`), and `ProofFailure` carries an `authorization_infrastructure` flag rather than being inferred from its detail string. The message is now a *rendering* of the verdict, not its source. |
| 73 | **The interactive preconditions were checked after the scope was resolved, so a refused `-i` still spawned Cargo.** A `-i` run in `--format json`, or with no terminal, was refused — but only after the scope resolution had already run `cargo metadata` across every resolved root. The refusal existed to avoid that work. | **Fixed.** `check_interactive_preconditions` (`src/main.rs:404-455`) is called at the top of `run_cleanup`, **before** the scope is resolved, and `run_cleanup` now takes a `&dyn CargoRunner` so a `CountingRunner` can prove the refusal path spawns nothing. |
| 74 | **The H-2 re-discovery comment described a mechanism the code does not use.** The comment claimed the post-proof refresh "only re-resolves *self*", implying a per-candidate re-resolution. The re-discovery is in fact a **whole-scope** manifest walk over **every** root, run **once per unit**, because the claimant set is global: a manifest appearing under any root after one unit's proof must block the units that follow. | **Comment fixed; the shape is unchanged.** The comment now states what the walk does and why the scope is global. The *shape* is load-bearing and is pinned by a regression test — a manifest planted during one unit's cleanup must block the next — so it is **not** changed. A cheaper form would either trust a timestamp (the direction this crate forbids) or narrow the check (a change of safety semantics). The finding's own measurement of "24 `cargo locate-project` spawns" for the re-discovery is **wrong**: the bounded discovery path spawns no Cargo at all. |
| 75 | **The locate phase costs one `cargo locate-project` per manifest, not per workspace.** A fifty-member workspace costs fifty locate spawns plus one metadata call. | **Changed by M021.** Wave 1 locates a manifest only when no other discovered manifest's directory is a strict ancestor of its directory. A successful `cargo metadata` names the members, and those members are not located. Ancestry schedules the spawn and does not decide membership: a nested manifest metadata does not name is still located, and a failed metadata result covers nothing. Sibling members whose root manifest was not discovered are still both located. `cargo_locate_calls` counts the spawns that ran; it is stderr `--stats`, not a machine-contract field. `RESOLUTION_CONCURRENCY_CAP` stays 4. |
| 76 | **The progress surface lists at most five groups.** | **Not a defect — a documented decision.** `architecture/11-progress.md` records the top-5 list as an observation-only mechanism: it is a *progress* surface, not a report, and a progress line that grew with the candidate count would itself be a defect. The finding itself calls it "a candidate for a cost/benefit call rather than a defect". |
| 77 | **Four root-collapse helpers duplicated the mechanism and disagreed about failure.** `main.rs`, `cleanup.rs`, `policy.rs` and `workspace.rs` each canonicalised, deduplicated and dropped nested roots, with three different answers to "what if this root cannot be resolved": one swallowed the failure, one failed the whole run, one compared the unresolved root *lexically* against canonicalised siblings (unsound across a symlinked prefix), and one did not canonicalise at all. | **Fixed.** The mechanism is one implementation — `traverse::collapse_outermost` — and each root resolves into an *identity* (its physical location, resolved as far as the filesystem allows) and a *spelling* (canonical when it resolves, the caller's own spelling when it does not). The comparison is by identity, so a symlinked prefix can no longer make one physical root look like two. The **policy** stays where it belongs: the cleanup surface still fails closed, and the scan and display surfaces still keep the spelling. |
| 78 | **Two clauses in the resolution path could never change the verdict.** The recency test carried a `|| t > clock_start` disjunct that the `t >= clock_cutoff` arm already subsumes, because the cutoff is `clock_start - recency` with an *unsigned* recency; and the coverage bookkeeping re-inserted into a set whose contents were already implied by the map it read. | **Fixed.** The subsumed disjunct is gone, with a comment stating the relation that made it redundant. The redundant insert is gone, and a new test — `a_repeated_manifest_stays_covered_by_the_workspace_that_claimed_it` — pins the invariant that makes it redundant; it was **verified to fail** when the invariant is broken, so it is a guard and not decoration. **Amended 2026-10-24**: the same disjunct survived in **three** other places — the two `is_recent` closures at `src/traverse.rs:634` and `src/traverse.rs:734`, and the proof-time recency test at `src/cleanup.rs:4268` — where the `t > start` arm could never change the verdict for the same reason. All three are gone; the two closures now read `time >= cutoff` outright, and the `cleanup.rs` site carries the comment that states the relation. |
| 79 | **The shared symlink predicate trimmed a trailing backslash on Unix, where a backslash is an ordinary filename character.** `path_is_symlink` (`src/traverse.rs`) stripped `\` with `/` as separators, so a real directory named `link\` was re-spelled as `link` and the predicate answered about a *different* path. Every caller treats a true answer as "this is a symlink", so a real directory was refused as one — in the safety path. | **Fixed.** The trimming is done with `Path`'s own component handling, which knows the platform's separators, so a Unix path that legitimately ends in `\` is left alone. A regression test (`a_unix_directory_named_with_a_trailing_backslash_is_not_a_symlink`) pins it. |
| 80 | **The same predicate's spelling arithmetic went through a lossy `String`, so a name that is not valid UTF-8 became a path that does not exist.** `to_string_lossy` replaced the invalid bytes with U+FFFD; the trimmed probe then stat'ed a path that was not there and reported "not a symlink" — about exactly the spelling the guard exists to catch. | **Fixed.** The trimming never decodes the bytes: `Path::file_name`/`parent` carry the `OsStr` through unchanged. A regression test (`a_non_utf8_link_spelled_with_a_trailing_separator_is_still_a_symlink`) pins it. |
| 81 | **`workspace.rs` carried a second copy of the symlink predicate**, byte-identical to the shared one and with the same two defects. | **Fixed.** The copy is deleted; `workspace.rs` calls `traverse::path_is_symlink`. One definition, one set of defects to fix. |
| 82 | **`policy.rs` re-implemented the root collapse while its doc comment claimed it called the shared one.** `canonical_dedup_roots_protecting` carried its own sort/dedup/nest loop — the mechanism that `traverse::collapse_outermost` exists to hold in one place — and the doc named the shared function it did not call. | **Fixed.** The collapse is now `traverse::collapse_outermost_protecting`: the shared mechanism, with the protection — the only part specific to this surface — as a parameter. The doc comment names the function it actually calls. |
| 83 | **`ResolvedRoot::error` was written and never read.** The field carries the reason a root did not resolve; the cleanup surface made its own `fs::canonicalize` call to learn the same thing, and nobody ever read the field the resolver had already filled in. | **Fixed.** The cleanup surface reads `ResolvedRoot::error` and phrases the refusal from it, so the field has one reader and the filesystem is asked once (see **92**). |
| 84 | **`merge_walk_counters` merged two of the seven counters.** `directories_visited` and `directories_pruned` were merged; the five prune *reasons* (`platform_system_prunes`, `cargo_home_prunes`, `rustup_home_prunes`, `target_vcs_prunes`, `user_ignore_prunes`) were dropped, so the report said how much was skipped but not why. | **Fixed.** All seven counters merge. `manifests_found` is still deliberately not merged: it counts the manifests the run knows about, and a re-walk rediscovers the same ones. |
| 85 | **The source-tree-set optimisation landed in one call site only.** `workspace.rs` computed the conventional source directories once per scan; `cleanup.rs` rebuilt the set for every covering root of every unit, in the final ownership proof. | **Fixed.** The set is computed once per unit from the fresh universe and passed in, the way the scan path already did it. `inside_source_tree` — the form that rebuilt the set on every call — is gone; the two functions it wrapped are now the API. |
| 86 | **The environment lock covered the writers and not the readers.** `progress::test_env::EnvRestore` serialised the *writers*; every `std::env::var` reader — `CARGO_HOME`, `VISUAL`, `EDITOR`, `TERM` — was outside the lock, and `setenv`/`getenv` are not safe against each other. `std::env::set_var` is `unsafe` for exactly this reason. | **Fixed.** The three environment-mutating tests now mutate in a **child process** — the repository's own `CLEANME_ENV_PROBE_ARMED` pattern — so the parent's environment is never rewritten and no reader can race. The guard's lock is gone with it. |
| 87 | **`escape_path_text`'s doc claimed every human surface routes path text through it, and two did not.** The binary's stderr surfaces and `policy.rs`'s example rendering each had their own filter, and the binary's was a *different* filter: it dropped control characters rather than escaping them, so the two surfaces rendered the same path differently. | **Fixed.** The escaper is public, and every human surface — the report, the selection TUI, the binary's stderr, and the policy diagnostics — routes through it. The bound is applied to the *escaped* text, so a path of control characters cannot push the visible text past it by rendering shorter than it is. |
| 88 | **`is_filesystem_root("")` was true.** The predicate asked only whether the path had a parent, and the empty path has none, so an empty path was refused as a filesystem root. | **Fixed.** The empty path is not a root. The refusal still names a real filesystem root. |
| 89 | **`duplicate_dry_run` said "the two values are ambiguous" about a boolean flag.** `--dry-run` carries no value: both levels mean the same thing, and the refusal is about the invocation, not the value. The message pointed the operator at a conflict that does not exist. | **Fixed.** The message names the conflict that does exist: the flag was given at two levels, and belongs at one. The value-carrying `duplicate_override` keeps its wording, because there the ambiguity is real. |
| 90 | **The two version predicates disagreed about `+1.0.0`.** `is_release_version` refused it; `compare_release_versions` parsed it, because `"+1"` parses as the number one — so a build-metadata version ordered *above* `0.9.0` and the updater could believe a local build was newer. | **Fixed.** `compare_release_versions` uses `is_release_version`, so the two cannot disagree. A test asserts the agreement over a table of versions, and the build-suffix case is in the existing bad-version list. |
| 91 | **`scripts/check-selector-qualification.py` was in neither the verification ladder nor §3.1's "gates the ladder does not cover".** The gate decides whether `--profile` and `--package` are usable at all, and it is enforced in CI and in `scripts/release-check.sh` — but a change to the policy file, the CI allowlist, or `clean_capabilities_from_version` passed the documented ladder and failed CI. | **Fixed.** The gate is a step of the ladder in `AGENTS.md` §3, with a note saying what it keeps in agreement. |
| 92 | **`collapse_roots` canonicalised every root and then the shared collapse canonicalised it again.** The cleanup surface resolved each root to check that it still resolved, then handed the *paths* to a collapse that resolved them again — two `fs::canonicalize` calls per root, and a window in which the two answers could differ. | **Fixed.** The roots are resolved once, the refusal is phrased from that resolution, and the collapse takes the already-resolved roots. |
| 93 | **The shared symlink predicate had no unit test in the module that owns it.** The only assertion in the repository was in `policy.rs`, and it covered one of the three spellings the predicate exists to handle. Both defects (**79**, **80**) were in the untested branch. | **Fixed.** `src/traverse.rs` carries the full matrix: `link`, `link/`, `link/.`, a Unix `link\`, a plain directory, a non-UTF-8 link spelled `link/`, and a path that does not exist. |
| 94 | **Nothing pinned `policy.rs`'s collapse to the shared one**, so **82** and **85** were invisible to the suite: the two implementations were in different modules and would have agreed until one changed. | **Fixed.** A test asserts that the policy collapse *is* the shared collapse, and the protection is covered by its own case. |
| 95 | **The CLI-contract harness's own `ETXTBSY` mitigation had the opposite of the claimed effect.** `stage_runnable_binary` reopened the staged binary for **writing** immediately before executing it, to flush it. `execve` consults the inode's write count, and `close()` does not synchronously clear it — an `O_WRONLY` open-and-close placed just before an `execve` is the canonical way to hit the failure. Measured: **479 failures in 960** staging-and-exec cycles under load, against 47 for a plain write and 41 for `fs::copy`. The full `--all-targets` command failed **twice in 8** invocations, each time failing two CLI-contract cases with a message that pointed at the product. | **Fixed.** The flush is a read-only reopen on Unix — `fsync()` on an `O_RDONLY` descriptor is accepted by Linux, macOS and the BSDs — and **0 in 960** failures, same machine, same load. The write-mode reopen stays on Windows, where `FlushFileBuffers` requires write access and there is no `ETXTBSY` to cause. |
| 96 | **The recorded `ETXTBSY` re-measurement was contradicted, and the tracked scope named only the product's update path.** Finding **61** recorded "the test alone passed 40 of 40 consecutive runs, and an 8-way parallel full-suite burst passed 8 of 8" — both taken on an *unloaded* host, while the defect is contention-dependent by construction. Under contention the same tree failed a full suite in 1 of 6 runs. And C041's scope was the product's update path, so the repository's own, larger window (**95**) was untracked. | **Fixed.** Finding **61** is amended: the figure is a *rate under load*, not a count of consecutive passes, and the "8 of 8" was a miss. C041 is amended in the same pass — the measurement method, and the widening of the scope to the repository's own staging helpers. C041 remains **open**; the product's window is unfixed. **Amended 2026-10-27**: the last clause was wrong on the day this row was written. The audit of 2026-10-23 missed the bounded `ETXTBSY` retry that had landed the **day before** (`a7191a8`, shipped in v0.2.11) — the product's window is **mitigated**, not unfixed. The finding's open disposition is unchanged, because the *root cause* is still unproven and C041's acceptance criteria are still unmet; but "unfixed" was a claim about a mitigation that existed in the tree and went unrecorded. |
| 97 | **`cargo cleanme ROOT` lost the operator's root.** `normalize_cargo_argv` removed the Cargo-injected token by *spelling* — the literal `cleanme` at argv[1]. The ROOT positional is spelled exactly like that token, so a direct `cargo-cleanme cleanme` had its own root removed and became a machine-wide Routine cleanup: the scope label changed from `explicit` to `routine`, and the operator's project trees joined the selected roots. The two spellings are indistinguishable from the argv alone. | **Fixed.** The token is identified by launch *context* instead: Cargo exports `CARGO` to the external subcommand it runs, and a direct invocation does not (`src/cli.rs:924-926`), and the removal is gated on it (`src/cli.rs:916`). The context is a parameter (`normalize_cargo_argv_with`, `src/cli.rs:911-914`) so the unit test is deterministic without mutating the process environment. Three cases pin it: `a_direct_cleanme_root_is_never_stripped` and `a_direct_cleanme_root_resolves_to_an_explicit_scope` (`src/cli.rs`), and `a_direct_cleanme_root_stays_a_bounded_scope` (`tests/cli_contract.rs:376-391`) — the last one `#[cfg(unix)]`, because the Cargo stub it drives is a POSIX `/bin/sh` script and a lane that could not run it would prove nothing. |
| 98 | **The command line's `--include` and `--exclude` were never canonicalised.** `config::load` canonicalises the policy patterns it reads from `config.toml`, but the CLI's own patterns went straight into the policy, so a pattern spelled through a symlink matched nothing — the operator asked to exclude a tree and the tree was not excluded. | **Fixed.** `config::canonical_policy_patterns` (`src/config.rs:299-304`) is now the single canonicaliser, and the CLI overrides route through it (`src/main.rs:491`). Two cases pin it: `a_command_line_policy_pattern_is_canonicalized_like_a_configured_one` (`src/config.rs`) and `a_command_line_exclude_spelled_through_a_symlink_still_excludes` (`tests/cli_contract.rs`). |
| 99 | **Two human surfaces wrote path text raw.** The scan's non-Cargo diagnostics and the binary's own `config path`, `config edit` and combined-roots messages put a path on the terminal without escaping it, so a directory name carrying a control byte could rewrite the line the operator was reading. The escaper existed; these surfaces did not use it. | **Fixed.** Every one of them now routes through the shared escaper (`src/main.rs:1501-1503`, which delegates to `report::bounded_escaped_text` at `src/report.rs:128-149`): the scan's diagnostic paths (`src/main.rs:2286-2295`), the blocked-unit paths (`src/main.rs:1564-1587`), the unproven-root paths (`src/main.rs:652-660`), the combined roots (`src/main.rs:1644-1655`), and the `config path` / `config edit` messages (`src/main.rs:259-265`, `src/main.rs:285-324`). Two cases pin it, both `#[cfg(target_os = "linux")]`: `a_control_character_in_a_directory_name_never_reaches_the_scan_diagnostics_raw` and `a_control_character_in_a_directory_name_never_reaches_the_cleanup_preamble_raw` (`tests/cli_contract.rs`). |
| 100 | **`before_bytes` contradicted the row's own `detail`.** The fresh-size skip published a byte count that the row's `detail` sentence did not quote, so the machine field and the human field described two different sizes for the same unit. | **Fixed.** The size the decision used is published (`proof.pre_bytes`, `src/cleanup.rs:2084-2098`), and the detail wording now says "current size" rather than "fresh size" (`src/cleanup.rs:3012`). One case pins it: `a_size_skip_publishes_the_size_its_own_detail_quotes` (`src/cleanup.rs`). |
| 101 | **A stale `VISUAL` hid a usable `$EDITOR`.** `resolve_program` accepted any *existing* path, so a `VISUAL` pointing at a file that is not executable shadowed a perfectly good `$EDITOR` and the operator was told the editor could not be found. | **Fixed.** An explicit path must be *runnable*, not merely present (`src/editor.rs:39-61`, with the predicate at `src/editor.rs:93`). One case pins it: `an_unexecutable_visual_falls_through_to_the_next_candidate` (`src/editor.rs`). |
| 102 | **The learned-root retention window was truncated by an `as u16` cast.** A retention above 65 535 days became a small number, so a learned root was forgotten long before the operator's retention window said it should be. | **Fixed.** The window is carried as a `u32` end to end (`src/discovery_state.rs:233`, `src/policy.rs`), so the truncation is inexpressible rather than merely guarded. One case pins it: `a_retention_window_larger_than_a_u16_is_not_truncated` (`src/policy.rs`). |
| 103 | **A case failed on a single-CPU host.** The cleanup engine's worker pool is sized by `available_parallelism`, so on a one-CPU machine the pool has one worker and the case's premise — that the fan-out is observable — does not hold. The suite was green on the development host and red on a constrained runner. | **Fixed.** The case now guards its own premise with `available_parallelism() > 1` (`src/cleanup.rs:13637`), so a single-CPU host skips it rather than failing it. Verified on a pinned single-CPU host: the library suite passes at 588/588 with `taskset -c 0`. |
| 104 | **`SelectorInvalid` was unreachable by any test.** The branch that reports an unknown package specifier as invalid rather than unsupported existed, but every case that reached it asserted the *unsupported* code, so the branch was never distinguished from its neighbour. | **Fixed.** The branch is now exercised: `an_unknown_package_spec_on_a_qualified_cargo_is_selector_invalid` (`src/cleanup.rs:13945`) names the Cargo premise the branch depends on — a version the selector qualification recognises — and the older case was tightened to assert `SelectorUnsupported` exactly, so the two codes can no longer be confused. |
| 105 | **The corpus's citations had drifted.** Deep dives cited line numbers that no longer said what the sentence claimed, and a re-derivation pass that mapped citations by *content* could not see the drift: a citation that had drifted onto a generic line matched a generic line again and reported itself clean. | **Fixed.** Every function-named citation is now anchored to the function it names — the `fn` line, or the `#[test]` attribute where the table's convention says so — and each table's convention is voted from that table's own still-correct rows. The content-based mapping is kept only where a citation names no function and the span is shifted, and then only when the cited content is byte-identical at the shifted range. The mechanical half is gated by `scripts/check-doc-citations.py`; the semantic half remains a reviewer's job, as `AGENTS.md` §6 already says. |
| 106 | **Fifteen citations in this register pointed at the wrong lines.** The entries named a file and a line, but the line did not carry the claim — including two that pointed at the *same* line twice for two different error paths, and one that cited a function's own definition as the place its behaviour lives. | **Fixed.** Each is re-derived against the source and each was checked to land on the content the sentence claims. The register's own rows are not exempt from the rule they state: the citations in items 62, 63 and 64 now resolve to the code they describe. |
| 107 | **The published module sizes and test census were stale.** `architecture/overview.md` §3 and §3.1 publish the module sizes, and `architecture/14-testing-and-verification.md` publishes the per-file distribution and the per-platform census. The figures in them described a much earlier tree: `cleanup.rs` was published as 11,163 lines with 126 tests when it carried 12,174 with 138, and the census was published as 531 declared when it was 602. | **Fixed. Amended 2026-10-27**: the figures drifted again after the 2026-10-25 test fix (`38f2759`), which added 28 lines across `cleanup.rs`, `discovery.rs`, `policy.rs` and `report.rs` — all **inside** their test scopes, so the production counts did not move. The four totals are re-derived from `src/` and corrected: `cleanup.rs` 12,174 → **12,180**, `discovery.rs` 2,646 → **2,653**, `policy.rs` 1,666 → **1,673**, `report.rs` 387 → **395**; the crate total 43,057 → **43,085**, with the production total unchanged at **19,168** and the census unchanged at **602** declared. The method is the one §3.1 names — `prod` is everything outside every `#[cfg(test)]` scope — counted by a brace-tracking parser that ignores braces inside string literals, which reproduces **14 of the 19** published rows exactly and the other five after their totals are corrected. The prose had drifted further than the table: `09-cleanup.md` §10 and `14-testing-and-verification.md` named line 4595 as the test module's boundary, and it is **4542** — 4418 is a test-only helper's `#[cfg(test)]` attribute — so both are corrected in the same pass. | The figures are recomputed from `src/` and the three measures the corpus uses are now named apart: `overview.md` §3.1's `prod` is everything outside *every* `#[cfg(test)]` scope, while the per-file table's `mod tests opens at` is the `mod … {` line the attribute gates. The census is **602 declared / 600 Linux / 547 Windows / 596 macOS**, and the Windows figure is build-verified rather than asserted: the three test binaries cross-compiled for `x86_64-pc-windows-gnu` carry exactly the 547 derived test names and none of the 55 excluded ones. |
| 108 | **`plans/output-schema-v1.md` described the path escaping wrongly.** It said that an undecodable byte was dropped from the path, so a reader would expect the machine document to carry a shorter spelling than the filesystem has. | **Fixed.** The schema now states what actually happens: each undecodable byte becomes the Unicode replacement character `U+FFFD`, so the spelling is lossless in length and a reader can tell it apart from a path that was genuinely shorter. |
| 109 | **Three cases asserted a path spelling that only holds on Linux.** The product reports a root by its *canonical* spelling — the deepest existing ancestor canonicalised and the rest re-appended — but three cases compared that against the caller's own spelling. Where the temporary directory does not resolve to itself, the two differ and the case fails for a reason it does not name: macOS's `/var` is a symlink to `/private/var`, and Windows canonicalises to a `\\?\` verbatim path. A fourth case wrote a literal `my-app/target` where the renderer joins with the platform's separator. | **Fixed.** Each compares against the same resolution the product uses, or builds the expected spelling the way the renderer builds it. The defect was found by the hosted macOS and Windows lanes of the 0.2.11 release candidate, and it is reproduced on Linux by pointing `TMPDIR` at a symlink: the four cases fail without the fix and pass with it, and the whole suite is green under that `TMPDIR`. |
| 110 | **The hosted lanes never reached the integration suites.** The library's own failures abort `cargo test --all-targets`, so the two failing cases in the library meant the contract suite and the end-to-end suite never ran on macOS or Windows at all — and two further cases in the contract suite were waiting behind them with the same defect. | **Fixed.** The four cases are fixed and the whole suite is green under a symlinked `TMPDIR`, which is the condition that reproduces macOS. The lesson is recorded rather than fixed: a lane that fails early reports only the first failure, so a green lane is the only evidence that the later targets ran. |
| 111 | **The generated-artifact gate compared bytes exactly, and the hosted Windows lane checks out with CRLF.** The renderer emits LF and git stores LF, but a checkout with `core.autocrlf=true` — which the Windows runner has — puts CRLF in the working tree, so the comparison reported **all thirteen** artifacts as stale, and only there. The `generated-docs` CI job runs on Ubuntu, and the xtask test that mirrors the check runs on every lane, so the gate was green where it was run and red where it was not. | **Fixed.** The comparison is made over the normalised text, so it still fails when the clap model changed and the artifact was not regenerated — which is what it is for — and no longer fails because of the checkout's line endings. The write path deliberately does not normalise, so a CRLF artifact is rewritten as LF rather than kept. A `.gitattributes` (`* text=auto eol=lf`) fixes the root cause as well. The defect is reproduced on Linux by cloning with `core.autocrlf=true`: the check fails against the old comparison and passes against the new one. |
| 113 | **The citation gate could not see a malformed citation path.** `scripts/check-doc-citations.py` resolves a citation with a negative lookbehind that forbids a preceding `/`, so a path that is malformed in a way that leaves a slash in front of the file name matches no citation at all, and the gate reports nothing. The corpus carried exactly one such citation: in the scope-variant sentence of §4.7, `src/domain.rs` had become `src/dosrc/main.rs`, so a reader following the pointer landed on no file at all, and the gate was green. | **Fixed, and the gate gap is recorded as open.** The citation is corrected to `src/domain.rs:11-18`, which is the `ScanScope` enum and its four variants. The gate's own gap is **not** closed: a rule that flags a `src/`-prefixed token whose file does not exist would have to tell a local citation from an upstream one — the corpus cites `indicatif`'s `draw_target.rs` and `directories-6.0.0`'s `src/win.rs` in the same shape — and a heuristic that misfires would fail a correct corpus. The gap is tracked as C036 D80 and is **open**. |
| 112 | **A proof failure's machine reason code could be derived from the English of its own message.** `cleanup::ProofFailure` carries a `CleanupReasonCode` that a consumer branches on, and a `detail` that is prose. The crate has a public `impl From<String> for ProofFailure` that runs the detail through `proof_skip_code`, which matches substrings such as "became active", "marker" or "vanished" and returns a reason code. Every production site constructs `ProofFailure::new` with an explicit code, so the fallback has **no in-tree caller** and the hazard is latent rather than live. The path itself, however, is reachable: a contributor who writes `Err("ownership could not be re-proven".into())` inside a proof gate gets a reason code derived from the message, and a later edit to that message silently reclassifies the failure. | **Recorded and gated by [C052](../plans/implementation/code-quality/c052-proof-reason-code-out-of-prose.md).** The public impls are kept, because removing a published `impl` is a semver decision, and they are recorded in [§10.1](#101-dead-public-api-recorded-not-removed) rather than removed. `scripts/check-proof-reason-codes.py` fails the build when a `ProofFailure` is built from prose: the prose classifier must have exactly one production caller (the `impl From<String> for ProofFailure`), the fallback must never be called explicitly, and no conversion may appear inside a function whose signature names `ProofFailure`. The four tests that assert the classifier's historical behaviour are unchanged, and no reason code changes. |
| 114 | **A `cargo package` staging directory disqualified the whole output root.** The rule behind the refusal — *a manifest-shaped file under the measured root means the root holds checked-in sources* — is false for Cargo's own packaging staging area: `cargo package` writes `<target-dir>/package/<name>-<version>/` with the manifest it normalized beside the manifest it read (`Cargo.toml` next to `Cargo.toml.orig`), and `cargo clean` removes that area with the rest of the target directory. Two live roots were refused and never sized: `snip-it/target` on macOS and `eggress/target` on the Ubuntu host. | **Fixed.** The discriminator is structural, not name-based: a directory is Cargo's staging area only when it holds a manifest-shaped file **and** a sibling `<manifest-name>.orig` (`src/traverse.rs:359-375`). A staging hit does not end the walk, so a genuine package directory below one still disqualifies the root (`src/traverse.rs:383-394`), and the spawn-time re-proof applies the same rule (`src/cleanup.rs:5171-5200`). An unfamiliar, half-written or unreadable shape fails closed. |
| 115 | **An unproven learned root decided the exit code and was absent from the machine contract.** The JSON envelope reported `scope_blocked: false`, `skipped: 0` and `failed: 0` while the process exited `1`; only a stderr line disclosed the root. A learned root with no workspace under it — a Trash directory, a `/tmp` tree — produced no unit row, so the envelope had nothing that could carry the fact. | **Fixed, additively.** `result.unproven_roots` carries `{root, detail}` for each unproven learned root (`src/output.rs:80-83`) and `summary.unproven_roots` carries the count (`src/output.rs:106-116`); `schema_version` stays `1` and `roots_blocked` remains absent. The log surface keeps its own discipline: it carries the count and never a path. |
| 116 | **The same output root was cleanable alone and refused in scope.** A nested independent workspace's own target directory, sitting inside an enclosing workspace's source tree, was refused in the enclosing scope and reported as cleanable when scoped on its own, so the operator's answer depended on the spelling they used. | **Fixed, narrowly.** The derivation showed an enclosing workspace's `cargo clean` removes only its own `target/`: the nested workspace's target directory survived the enclosing clean, so the refusal was over-conservative. A covering root that is exactly a resolved workspace's own output target or build path is now exempt from the coarse source-tree clause (`src/workspace.rs:1607-1615`); the two checks that name the *victim* package still refuse such a root, and the spawn-time re-proof applies the same exemption (`src/cleanup.rs:5171-5200`). |
| 117 | **The test suite publishes into the developer's live learned state.** Twelve `scan` spawn sites in `tests/cli_contract.rs` run the real binary without redirecting the state directory, so `cargo test` records the suite's own fixtures in the machine's `discovery-state.json`. Measured on 2026-12-09: a single `cargo test --all-targets --all-features` run adds **about a thousand** entries and removes none, every one a `/var/folders/…/T/.tmpXXXXXX/` fixture — the total is not a constant, and three runs of that command against that tree measured **1,002**, **1,013** and **1,014** —; the pre-session backup already held **36,432** such entries, so the debris predates this work by months. The suite changes the machine it measures, and any "the learned state was unchanged" evidence is void if the suite ran in the same window. | **Recorded, not fixed.** The defect is in the **tests**, not the product: the product publishes on a scoped reconciliation (`src/main.rs:2102`) and that is correct, and `state_path()` resolves the platform's own per-user directory with no override (`src/discovery_state.rs:598-605`). It is carried by [C056](../plans/implementation/code-quality/c056-test-suite-live-state-pollution-corrective.md), which proposes a redirected state directory per spawn site plus a guard that fails the build when one is missing. `AGENTS.md` §5 is explicit that a plan which finds a defect writes a corrective rather than fixing it in place, so it was not fixed under C055. |
| 118 | **The Windows `update --dry-run` step does not return.** The `x86_64-pc-windows-msvc` lane of the v0.2.16 post-release smoke hangs at `self-managed: update --dry-run must report already-current`: both hosted runs — the automatic `48252094707` and the manual re-run `48261143670` — concluded cancelled at the 60-minute job timeout, while the other four targets passed and the local macOS rehearsal passed in 41 s. The step output is captured in a command substitution, so the site of the hang is not identified. The same step passed on the same runner in 0.35 s with the v0.2.15 binary, and the leading difference between the two binaries is the transport upgrade (eggup 0.1.2 to 0.2.2, eggfetch-core 0.2.2 to 0.4.0) — a lead, not a cause. | **The remedy is published, and the published bytes are proven on Windows — but not by the lane that was meant to prove them.** v0.2.17 moved the transport stack back to the configuration v0.2.15 had proved on that same runner. The v0.2.17 post-release smoke's Windows lane was cancelled again, and it stopped at the *mutating* step this time: the rehearsal starts from the previous release, so the binary it ran was the 0.2.16 asset — the defective one, whose own registry lookup is what hangs — and the 0.2.17 binary was never reached. The qualification speaks for it instead: dispatched against the tag and against the published asset, the same workflow returns from the version-authority lookup in about a second. The mechanism behind the hang was still never identified, and the defect is not in the dry-run path at all — the 0.2.16 binary's mutating update does not return either. It is carried by [C057](../plans/implementation/distribution-release-update/c057-windows-update-dry-run-hang-corrective.md), which is still **open**. |
| 119 | **The qualification surfaces cannot fail fast, cannot prove the shipped bytes, and nothing watches the qualified transport stack.** The post-release smoke's updater invocation is unbounded, so a hang costs the whole 60-minute job timeout and one line of log — which is what the v0.2.16 and v0.2.17 Windows lanes produced; the rehearsal's binary under test is the *previous* release's asset, so the automatic lane cannot assert anything about the release it fired for; the Windows qualification calls `Stop-Job` on its bound's expiry and reports only the expiry, so the state of the stuck process is never captured; and `Cargo.toml`'s caret requirements admit `eggup-*` 0.1.3 — which `cargo update --dry-run` says it would move to, adding a Windows-only dependency — with no gate asserting the resolved versions anywhere in `scripts/` or `.github/`. | **Recorded, not fixed.** The surfaces that would have caught the v0.2.16 transport regression before publication are the ones that made it uninformative afterwards. It is carried by [C058](../plans/implementation/distribution-release-update/c058-release-qualification-surfaces-corrective.md), which is **proposed**: the defects are observed in this tree and the remedy is specified. Nothing of the remedy is landed, except the one work package the v0.2.18 release exercise turned up — the qualification's outcome set (finding 120, WP-F). The mechanism behind the hang itself remains [C057](../plans/implementation/distribution-release-update/c057-windows-update-dry-run-hang-corrective.md)'s question. |
| 120 | **The Windows qualification rejects the updater's third dry-run outcome, so the pre-publication gate cannot be satisfied by any version-bumped release.** The updater documents **three** outcomes for `update --dry-run` — already current (`src/update.rs:365`), a candidate is available (`src/main.rs:227`), and *this build is newer than the published release; refusing to downgrade it* (`src/update.rs:371`) — and the workflow accepted only the first two. In the pre-publication state of a version-bumped release the third is the **only** reachable one: the built binary is newer than the published release by construction, and the updater can refuse to downgrade only after the lookup has reached crates.io and read the published version. The v0.2.18 qualification run `48649999580` proved it — the transport returned in **one second** with the third outcome, and the gate threw "the dry run returned in 1s without reporting a version-authority outcome". | **Fixed in this pass.** The workflow accepts all three outcomes, and takes a `source_ref` input so a gate repaired after a tag was cut can qualify that tag's tree, and so the repair can be proved in the failing direction as well as the passing one. The procedure and the release skill name the third outcome and the dispatch form. The surfaces C058 surveys are unchanged otherwise, and the mechanism behind the hang itself is still [C057](../plans/implementation/distribution-release-update/c057-windows-update-dry-run-hang-corrective.md)'s question. |

| 121 | **The corpus's bare `:N` citations are resolved by no gate, and the 2026-12-21 content re-point could not repair them.** The corpus cites source in two forms: the explicit form, which names the file and is resolved by `scripts/check-doc-citations.py`, and the bare form, which names only a line number and is resolved by nothing. The 2026-12-21 pass re-derived **all 5,969** citations by content, the bare ones included — but a content-anchored re-point moves the code a citation pointed at, so a citation that already pointed at unrelated code is moved faithfully to the new home of that unrelated code. Measured on the same tree, over the bare citations whose paragraph names no other file and whose sentence names an identifier (**958** of them), **467** point at a range that carries neither that identifier nor the block it defines. A hand-check of twelve of the 467 confirmed **7** as rot, found **2** to be correctly pointed with the measurement's subject attribution at fault, and left **3** unclear. | **Open — not yet planned.** Two verified instances: `architecture/04-policy-and-scope.md` cites `policy.rs:808-820` for `GetLogicalDrives`/`GetDriveTypeW`, and that range is the doc comment of `canonical_dedup_roots_protecting` — the call is at `policy.rs:793`; and `architecture/03-config-and-editor.md` cites `config.rs:1039-1043` for "the comment that is a premise guard", and that range is the `is_windows_drive_root` assertion block — the premise guard is at `config.rs:1084`. The repair is the work C036 D50/WP-20 already specifies, and D105 records the measurement that specifies it. |
| 122 | **452 of the corpus's citation spans are closed with a doubled backtick, so the rendered citation swallows its own closing delimiter.** A span whose opening delimiter is a single backtick and whose closing delimiter is a doubled backtick renders as a literal backtick inside the span rather than as code. The defect is in the bare-citation form and is **not** a consequence of the 2026-12-21 re-derivation: the same 452 spans are in the tree the corpus was written against, and that pass introduced none and repaired none. They are concentrated in `architecture/13-orchestration.md` (213), `architecture/05-discovery.md` (150), `architecture/06-discovery-state.md` (85), `architecture/12-self-update.md` (3) and `architecture/10-reporting.md` (1). | **Open.** The repair is mechanical — one backtick per span — and it is not performed here: it is a bulk edit of citation delimiters across five documents, in the same pass that re-derives the corpus's citation numbers, so the two edits would not be separable in review. |
| 123 | **Production stdout and stderr writes panicked on a closed pipe, exiting 101 instead of the contracted 0/1/2.** Rust's `println!`/`print!`/`eprintln!` macros panic on `EPIPE`, so piping a JSON scan into `head -c 0` aborted with 101 and a closed stderr pipe did the same on the fatal path. | **Fixed in this pass (C059 D1).** All production output goes through `output::write_stdout` and `output::stdout_line` (`src/output.rs:324-371`): `BrokenPipe` is quiet success preserving the computed 0/1 exit code, any other stdout I/O error becomes `AppError::Io` (exit 2), and stderr is best-effort. Pinned by three closed-pipe CLI cases (`tests/cli_contract.rs:5420`, `:5449`, `:5494`) and `output::writer_tests`. |
| 124 | **Interactive key handling treated release events as presses.** `normalize` ignored `KeyEventKind`, so a terminal emitting both Press and Release (crossterm on Windows) toggled selection twice, moved two rows, and doubled typed input. | **Fixed in this pass (C059 D2).** `normalize` returns `Key::Ignored` for `KeyEventKind::Release` and keeps Press and Repeat (`src/interactive.rs:1625-1653`); pinned by `release_events_are_ignored_and_presses_are_unchanged`. |
| 125 | **A per-root exclusion did not stop the shared `cargo clean` from deleting the excluded directory.** When the proof excluded an active or marker-invalid shared target or distinct build root from `cleanable`, the single invocation still removed both directories. | **Fixed in this pass (C059 D3).** Any exclusion of a shared target or distinct build directory fails the whole unit with the specific reason (active preferred); `revalidate_output_measurement` and `final_cleanup_proof` derive target/build before measurement. Pinned by `race_active_build_or_target_fails_the_whole_shared_invocation`. |
| 126 | **Cargo staging detection accepted a case-varied `.orig` sibling.** A directory holding a checked-in `Cargo.toml` and a `CARGO.TOML.ORIG` file was exempted as a `cargo package` staging area, so the package-directory refusal did not disqualify the root. | **Fixed in this pass (C059 D4).** `is_cargo_staging_dir` requires exact-case `name == original` while manifest discovery stays case-insensitive (`src/traverse.rs:359-375`); pinned by `a_staging_area_requires_the_exact_original_manifest_case`. |
| 127 | **Installer placement was not atomic and could destroy a working binary.** POSIX moved a temporary file from `/tmp` across filesystems over the destination and PowerShell truncated the destination in place with `Copy-Item -Force`; an interrupted `--force` install lost the previous binary. | **Fixed in this pass (C059 D5).** Both installers stage in the destination directory, verify there, and replace atomically (same-filesystem rename in POSIX; staged replace in PowerShell), cleaning the temporary file on failure and leaving an existing destination byte-identical when verification fails. Covered by `packaging/tests/test_installers.py` and `scripts/check-installer-contract.py`. |
| 128 | **A Windows `.exe` executable never matched Cargo's bare record name.** `binary_name` yielded `cargo-cleanme.exe` while Cargo's `.crates.toml` records `cargo-cleanme`, so the exact match returned `DoesNotClaim` and a Cargo-managed install could be replaced as self-managed. | **Fixed in this pass (C059 D6).** `cargo_record_name_matches` (`src/update.rs:978-994`) matches exact names or a case-insensitive trailing `.exe` on either side; pinned by `a_windows_exe_binary_name_matches_cargos_bare_record_name`. |
| 129 | **A staging-cleanup failure after rollback discarded the transaction receipt.** `UpdateError::Transaction` replaced `UpdateError::Receipt`, dropping the disposition, recovery path and rollback failure. | **Fixed in this pass (C059 D7).** Committed plus cleanup failure stays `Transaction` as documented; `finish_update_outcome` (`src/update.rs:1004-1047`) retains `UpdateError::Receipt` with the receipt and appended cleanup detail for `RolledBack` and `RecoveryRequired`. Pinned by the staging-cleanup unit tests at `src/update.rs:2832`, `:3108`, `:3132` and `:3175`. |
| 130 | **Installers did not validate the candidate product, and the wrong-candidate test passed on a checksum mismatch.** Neither installer checked the product in every path, and the fixture server left the original sidecar digest beside a rewritten payload, so rejection happened before identity. | **Fixed in this pass (C059 D8).** POSIX and PowerShell validate product and version in both download and Cargo-fallback paths; the fixture server emits a matching sidecar for an override payload; the wrong-candidate case asserts the identity rejection and the cargo-fallback wrong-product case is covered. |
| 131 | **The fatal human-error line wrote raw paths and multiline error text.** `eprintln!` printed error text without `escape_path_text`, so a newline in a config path or multiline TOML error split the line an operator reads. | **Fixed in this pass (C059 D9).** `fatal_human_message` in `src/main.rs` routes the text through `report::escape_path_text` and writes through the best-effort stderr helper; log mode stays code-only. Pinned by `fatal_human_message_keeps_multiline_and_hostile_text_on_one_line` (`src/main.rs:2856`) and the CLI cases at `tests/cli_contract.rs:5524`, `:5553`. |
| 132 | **`escape_path_text` let Unicode format and bidi controls through.** Only `char::is_control()` was escaped, so Cf/bidi characters could reorder or hide path text in a human report. | **Fixed in this pass (C059 D10).** The predicate covers the listed Unicode format ranges as well as C0/C1 controls (`src/report.rs`); pinned by `escape_path_text_escapes_format_and_bidi_controls`. |
| 133 | **Prune prefixes were never canonicalized, so a symlinked `CARGO_HOME` or ancestor disabled pruning.** Raw `starts_with` compared against the walk-root spelling and walked registry/git trees under the alias. | **Fixed in this pass (C059 D11).** `prune_prefixes_for_root` expands raw and canonical spellings per walk root in both explicit and global walks (`src/discovery.rs`); pinned by `prune_prefixes_match_both_symlink_spellings`, `manifest_discovery_prunes_registry_under_symlinked_cargo_home` and `symlinked_cargo_home_prune_probe`. |
| 134 | **Windows editor resolution accepted any existing file and probed extensionless names before PATHEXT.** An extensionless file could shadow an `.exe`, and explicit extensionless paths were never completed with PATHEXT. | **Fixed in this pass (C059 D12).** Windows helpers resolve candidates from PATHEXT only when the name has no extension, filter on PATHEXT extensions, and append PATHEXT for explicit extensionless paths (`src/editor.rs:134-190`); pinned by the editor unit tests with the `ed.exe` fixture. |
| 135 | **A mid-session resize below `MIN_FRAME_WIDTH` painted a frame wider than the terminal.** `set_size` clamped the width but `paint_frames` still drew a wider frame, wrapping rows and erasing the wrong lines. | **Fixed in this pass (C059 D13; height floor completed by C060 D8).** `paint_frames` returns `SessionResult::Cancelled` before painting when width is below `MIN_FRAME_WIDTH` or height is below `MIN_SESSION_HEIGHT` (`src/interactive.rs:1504-1510`); pinned by `a_mid_session_resize_below_the_frame_floor_stops_without_painting` and `a_mid_session_resize_below_the_session_height_cancels_before_a_commit_key`. |
| 136 | **A multibyte log value could panic when the bounded line truncated at a raw byte boundary.** `String::truncate` was called without backoff to a char boundary, and the `debug_assert!` is off in release. | **Fixed in this pass (C059 D14).** Truncation backs off to a UTF-8 char boundary; pinned by `multibyte_structural_head_truncates_on_a_char_boundary`. |
| 137 | **The bounded Cargo probe error path masked the cause and could leave a live child.** `wait()?` after kill replaced the original timeout or invalid-data error, a kill refusal returned after one `try_wait`, and an exceeded capture limit was labeled as a start failure. | **Fixed in this pass (C059 D15).** The original error is preserved, kill failure reaps in a bounded retry loop, and the probe-error label distinguishes capture-limit, timeout and spawn failures (`src/workspace.rs`); covered by the workspace probe tests. |
| 138 | **`metadata_had_build_directory` used a raw substring scan.** A raw string scan for the `build_directory` key could match inside an unrelated string value, contrary to the structural-detection comment. | **Fixed in this pass (C059 D16).** The function parses `serde_json::Value` and checks object-key presence, including an explicit null, before deserializing (`src/workspace.rs`); covered by the workspace metadata tests. |
| 139 | **Relative unresolved paths defeated protected-root identity comparison.** Lexical resolution returned a relative path unchanged, so identity comparison against absolute canonical siblings missed. | **Fixed in this pass (C059 D17).** Resolution begins with `absolute_or_raw` before lexical fallback (`src/traverse.rs`); pinned by `an_unresolved_relative_path_resolves_to_an_absolute_identity`. |
| 140 | **`op=usage` was documented as unreachable although the resolver can emit it, and it was absent from the automation contract.** A cross-level conflict reaches `Invocation::UsageError` and logs `op=usage status=error reason=config` with exit 2. | **Fixed in this pass (C059 D18).** The comments and `docs/AUTOMATION.md` document the reachable fallback op, and `a_resolver_usage_error_in_log_mode_reports_the_usage_operation` (`tests/cli_contract.rs:5275`) pins the exact line and exit 2. |
| 141 | **The post-release smoke's residue checks failed open.** A failing `find` was swallowed, producing empty output that satisfied the residue assertion. | **Fixed in this pass (C059 D19).** Both residue checks capture a `find` failure explicitly and fail with a message; `scripts/check-post-release-smoke-contract.py` plus its self-test cover the form (`check_rehearsal`). |
| 142 | **The first/shared `cargo clean` spawn used a proof invalidated by post-proof rediscovery.** Dispatch rechecked activity and package contents only for later isolated targets (`index != 0`), so a build writing during rediscovery was cleaned while active. | **Fixed in this pass (C060 D1; extended by C061 D1).** Before the index-0 spawn, C061 D1 replaced the target-only recheck with `recheck_shared_output` (`src/cleanup.rs:5400-5415`), which runs the pending-output gate over the primary invocation path and a distinct `proof.build` when each exists (including a frozen-env build root absent from `covering`), and records a skipped row (not a failure) if it refuses before any command ran (`src/cleanup.rs:3241-3242`); pinned by `first_spawn_rechecks_output_and_skips_when_it_became_active` (`src/cleanup.rs:15501`) and `first_spawn_rechecks_a_distinct_build_directory_and_skips_when_it_became_active` (`src/cleanup.rs:15556`). |
| 143 | **The co-owner proof was blind to conventional `<member>/target` co-owners.** Overlap and activity exclusion paths were built only from metadata `target`/`build`, so a workspace sharing only through a conventional package target was never activity-checked. | **Fixed in this pass (C060 D2).** `conventional_co_owner_outputs` (`src/cleanup.rs:5007`) includes existing non-symlink package targets from `owned_package_roots` in both the overlap comparison and activity exclusion; pinned by `a_conventional_target_co_owner_is_activity_checked`. |
| 144 | **The POSIX installer's signal trap resumed after INT/HUP/TERM.** `trap cleanup EXIT HUP INT TERM` ran cleanup but did not exit, so a signal during download or Cargo install deleted the temp tree and continued. | **Fixed in this pass (C060 D3).** EXIT cleanup is kept and HUP/INT/TERM handlers exit 129/130/143 (`packaging/install.sh:61`); pinned by `case_posix_signal_exits_promptly`. |
| 145 | **Installer and smoke contract guards passed for the wrong reason.** The smoke checker matched only one spacing form of the shell fallback and read failure markers in comments; the installer checker tested raw text including comment lines. | **Fixed in this pass (C060 D4).** Both strip comments quote-aware and require markers in code-only text; the self-tests feed a spaceless fallback, a comment-only marker and a commented-out `mktemp`. |
| 146 | **The POSIX installer ignored the candidate exit status and accepted a failed final destination.** `candidate_identity` piped `--version` to `head` without checking status and final identity was read with a fallback that hid failure. | **Fixed in this pass (C060 D5).** `candidate_identity` propagates the `--version` exit status, placement failure returns 1, and the final destination must execute and report the product version (`packaging/install.sh:332`, `:744-753`); pinned by `case_candidate_version_exit_status` and `case_final_destination_unexecutable`. |
| 147 | **`ci.yml` floated action tags and lacked token permissions.** It used floating tags while other workflows pinned full SHAs, and declared no `permissions:` block. | **Fixed in this pass (C060 D6).** Actions are pinned to full SHAs with version comments and `ci.yml` declares read-only top-level permissions; guarded by `scripts/check-release-contract.py`. |
| 148 | **Remaining human detail surfaces interpolated raw paths and Cargo text.** Omitted diagnostics, unproven-root details, state-load diagnostics, notices, Cargo failure causes, cleanup row details and the Routine-roots warning could carry raw controls or bidi characters. | **Fixed in this pass (C060 D7).** Dynamic fragments route through `report::escape_path_text` at the human sites in `src/main.rs:635-668`, `src/cleanup.rs:1346-1349` and `src/policy.rs:675-680`; log mode stays code-only; pinned by unit tests in `main.rs`, `cleanup.rs` and `tests/cli_contract.rs`. |
| 149 | **An interactive resize to height 1-5 hid the list but kept acting.** Resize checks covered width and height zero only, so keys still committed a selection with an empty list. | **Fixed in this pass (C060 D8).** `paint_frames` cancels when height is below `MIN_SESSION_HEIGHT` (`src/interactive.rs:1504-1510`); pinned by `a_mid_session_resize_below_the_session_height_cancels_before_a_commit_key`. |
| 150 | **`escape_path_text` missed 41 Unicode Cf format codepoints.** Ten Unicode format-control ranges (Arabic signs, Kaithi, Egyptian hieroglyph controls, shorthand/musical controls and others) passed through unescaped. | **Fixed in this pass (C060 D9).** `is_unsafe_human_char` covers the remaining ranges (`src/report.rs:76-103`); pinned by the exhaustive `escape_path_text_covers_every_format_control_range` test. |
| 151 | **The architecture corpus published stale test tables, counts and citations.** 166 of 179 test-table rows cited wrong or missing-target lines, and four test names were gone (eight row occurrences), and several count and anchor claims were stale after C059. | **Fixed in this pass (C060 D10; C036 D107).** The tables, counts, checklist and anchors were re-derived from the final tree, the citation manifest was regenerated, and the gates pass; the citation-gate gap for bare `:N` remains C036 D105. |
| 152 | **The first/shared `cargo clean` recheck missed a distinct build directory.** The index-0 post-proof recheck re-measured only `target_dir`, although the invocation pins `CARGO_BUILD_BUILD_DIR` and removes a distinct `proof.build` alongside the target; a build directory that became active during rediscovery was cleaned while active. | **Fixed in this pass (C061 D1).** `recheck_shared_output` (`src/cleanup.rs:5400-5415`) re-runs the pending-output gate over the primary path and a distinct `proof.build` (including a frozen-env root absent from `covering`), called at `src/cleanup.rs:3241-3242`; pinned by `first_spawn_rechecks_a_distinct_build_directory_and_skips_when_it_became_active` (`src/cleanup.rs:15556`). |
| 153 | **The release-contract guard ignored job-level write permissions.** `check_workflow_action_pinning` inspected only the top-level `permissions:` block, so a read-only workflow could grant a job write scope and still pass. | **Fixed in this pass (C061 D2).** Job-level permission blocks are parsed and rejected unless `allow_job_write` is passed for the generated workflow, whose contract is enforced by `check_workflow_cannot_publish` (`scripts/check-release-contract.py`); self-test cases cover a job-level write with and without the allowance. |
| 154 | **The installer contract guard accepted comment-only sidecar markers.** The POSIX `SIDECAR=` / `"$asset.sha256"` and PowerShell `algorithm sha256` checks read raw text, so a commented-out sidecar line satisfied them. | **Fixed in this pass (C061 D3).** Comment-stripped `posix_code` and `powershell_code` are computed once and used for both sidecar and placement checks; the POSIX assignment check requires a non-empty sidecar path (`scripts/check-installer-contract.py`), and self-test mutations comment out the real POSIX and PowerShell sidecar lines. |
| 155 | **Two staging-cleanup warnings interpolated raw paths and failure details.** The config and updater stderr warnings bypassed `report::escape_path_text`, so control, newline or bidi characters could split or reorder the single-line diagnostic. | **Fixed in this pass (C061 D4).** `staging_cleanup_warning` formats and escapes the path and detail in `src/config.rs:429-435` and `src/update.rs:1385-1391`, used at `src/config.rs:513` and `src/update.rs:1561`; pinned by unit tests `staging_cleanup_warning_escapes_path_and_error` (`src/config.rs:1448`) and `staging_cleanup_warning_escapes_path_and_detail` (`src/update.rs:3578`). |
| 156 | **Bare maintenance printed a corrupt-state warning twice.** The Maintenance arm called `policy::resolve`, which on the Routine path loaded state and warned, then discarded that scope and loaded state again through `routine_cleanup_candidates`, then a third time for `last_full_at`. | **Fixed in this pass (C061 D5).** The configured `scan.root` override still uses `policy::resolve`; the Routine path loads state once, derives `generation`, calls `routine_cleanup_candidates`, and prints the returned warning once (`src/main.rs:1356-1398`); the CLI warning test now asserts exactly one occurrence (`tests/cli_contract.rs:5699`). |
| 157 | **The architecture corpus carried stale citations, a live-run contradiction, an interactive overclaim and a total missing `lib.rs`.** Bare citations in docs 03/05/06/13 were stale; doc14 claimed no live `clean --full` run existed while doc13 recorded two; doc16 named the obsolete `RawModeGuard` and claimed signal-path restoration; overview finding 97 cited stale `cli.rs` lines; the published total excluded `src/lib.rs` (16 lines); doc14 quoted an older `cleanup.rs` size; and the planning-and-closure corrective inventory stopped at 55. | **Fixed in this pass (C061 D6; C036 D108).** Every affected citation was re-derived from the final source, the doc14 contradiction and doc16 overclaim were rewritten to state actual return/error/panic coverage and the absence of signal handling, overview row 97 was re-pointed, the total was corrected to 47,669 lines (21,050 production) in `architecture/overview.md`, `architecture/14-testing-and-verification.md` and `AGENTS.md`, the test tables, plan-corpus counts and corrective inventory were re-derived, and the citation manifest was regenerated. |
| 158 | **The staged-validation checkout ref carried a dead clause.** The ref expression short-circuits at its first `workflow_run.head_sha` term, so the middle `inputs.source_run_id` conjunction could never be selected and misleadingly suggested it chose a source SHA. | **Fixed in this pass (C061 D7).** The ref is simplified to the `workflow_run.head_sha` fallback with `github.sha` (`.github/workflows/validate-staged-release.yml:94`), preserving workflow_run binding and manual-dispatch fallback; the staged-validation contract self-test and main check pass. |
| 159 | **Five workflow steps omitted `dtolnay/rust-toolchain`'s required `toolchain` input.** After the action was pinned to a full SHA its `toolchain` input has no default and the action exits 1 when it is empty, so the four `ci.yml` steps and the Windows qualification step failed before running any project command. | **Fixed in this pass (C062 D1).** `with: toolchain: stable` is added to all five steps (`.github/workflows/ci.yml:19`, `:75`, `:115`, `:165`, `.github/workflows/windows-update-qualification.yml:70`), and `scripts/check-release-contract.py` parses the step mapping structurally and requires a non-empty `with.toolchain` on every `dtolnay/rust-toolchain` step, with self-tests for missing, empty, block and flow forms. |
| 160 | **The Windows installer failed under Windows PowerShell 5.1 on `$IsWindows`.** `Set-StrictMode -Version Latest` is active when the script evaluates `$IsWindows`, which exists only in PowerShell 6+, so the install aborted before any work. | **Fixed in this pass (C062 D2).** `packaging/install.ps1:79` checks `[System.Environment]::OSVersion.Platform -ne [System.PlatformID]::Win32NT`, which works on 5.1 and 6+; `scripts/check-installer-contract.py` rejects the Core-only variables outside comments with a self-test mutation. Execution on Windows PowerShell 5.1 remains unverified on this host. |
| 161 | **The output-claim config precedence was reversed for Cargo's legacy `.cargo/config`.** `finite_output_directories` read `config.toml` first, while Cargo prefers legacy `config` in the same directory and ignores `config.toml` even when `config` has no `[build]` section, so the ADR 010 claim could hold the wrong output directory. | **Fixed in this pass (C062 D3).** Per directory `config` wins; a read or parse failure fails closed. Both precedence cases are asserted inside `output_claim_probe`. **Corrected 2026-12-27 (C063 D1):** `symlink_metadata` treated a broken `config` symlink as present although Cargo treats it as absent; selection now uses `metadata` and falls through to `config.toml` (`src/cleanup.rs:315-333`), pinned by the broken-symlink assertion in `output_claim_probe` (`src/cleanup.rs:15083-15101`). |
| 162 | **Relative output paths under a custom `$CARGO_HOME` resolved against the wrong base.** The resolver stripped one directory only for a `.cargo` directory and otherwise used `parent()`, so a relative `target-dir` or `build-dir` in `$CARGO_HOME/config.toml` resolved against `$CARGO_HOME` instead of its parent. | **Fixed in this pass (C062 D4).** Env base directories stay themselves; config-file bases resolve against the parent of the containing directory (`file.parent()?.parent()?`) with no `.cargo` special case and fail closed when absent. The `output_claim_probe` child asserts the custom-`$CARGO_HOME` case through the real claim selector. **Corrected 2026-12-27 (C063 D10):** the fail-closed predicate is now implemented as `file.parent()?.parent()?`; the C062 code had used `parent().unwrap_or(containing)`. |
| 163 | **The guarded admission retry dropped Operator provenance.** When `run_engine_guarded` retried an `InvalidRoot` it rebuilt the candidate list tagging every root `Automatic`, so a non-maintainable operator root could be omitted or mislabelled and the retried universe was narrower than the admitted one. | **Fixed in this pass (C062 D5).** `ResolvedCleanup` carries `operator_roots` (`src/main.rs:346`), populated from the collapsed operator admits; `retry_candidates` (`src/main.rs:1071-1084`) maps those roots to `Operator`. A unit test admits a non-maintainable tempdir operator root and asserts the retry keeps it admitted. |
| 164 | **Routine maintenance eagerly spawned `cargo locate-project` for a discardable join.** `resolve_cleanup_roots` called `working_directory_entries` before `admit_automatic`, and the operator entries were used only when the working directory was unreached; when the Routine roots already reached it the spawn was discarded. | **Fixed in this pass (C062 D6).** `admit_automatic` takes a lazy `FnOnce` operator-entries closure (`src/main.rs:1525-1601`) evaluated only inside the unreached branch; a unit test passes a panicking closure with a routine root that reaches the filesystem root and proves it is not called. |
| 165 | **The installer contract guard's comment stripping was bypassed by block comments, here-strings and heredocs.** `without_comments` stripped only `#` line comments, so a PowerShell `<# ... #>` block, a `@"..."@` here-string or a POSIX heredoc could satisfy or hide sidecar markers, and `code_only` shared the blind spot. | **Fixed in this pass (C062 D7).** Language-aware stateful strippers blank those forms outside quoted strings and `code_only` reuses them; self-test mutations hide the sidecar markers in each form and require the matching diagnostic. |
| 166 | **The release contract permission parser missed valid YAML forms and accepted variant spellings.** Quoted keys/values, flow maps, `read-all`/`write-all`/`{}` and trailing whitespace were mishandled, and job extraction was not scoped to `jobs:`, so write permissions could hide or read-only workflows could false-red. | **Fixed in this pass (C062 D8).** A shared indentation-aware YAML subset reader scopes jobs to the top-level `jobs:` map and handles quoted keys, flow mappings and policy forms for both permissions and the toolchain-input check; self-tests cover the previously false-red and false-green shapes. |
| 167 | **Staged-release validation failed open when the tag could not be resolved.** `resolve_tag` returns `None` on a failed `git rev-list`, and the manifest check skipped the comparison when the expected revision was falsy while still printing that the manifest bound the source to the tag. | **Fixed in this pass (C062 D9).** `source_revision_problem` (`scripts/validate-staged-release.py:94`) rejects an unresolved tag and a mismatch and emits the binding note only on success; the staged-validation contract self-test loads the validator and asserts matching, mismatching and unresolved-tag cases. |
| 168 | **The corpus inverted the ownership-reclassification direction and the CLI called non-cleanup subcommands read-only.** Six prose sites stated that a wider universe can reclassify `shared` to `private` (ADR 003/006/009 say adding participants can only turn `private` into `shared`, and narrowing is the promotion hazard), and the cleanup-flag rejection claimed `update` and `config edit` were read-only though both mutate state. | **Fixed in this pass (C062 D10; C036 D109).** All six prose sites and the `reject_cleanup_flags_for` message/comments are corrected; the same pass re-derived the corpus citations and counts (47,890 lines / 21,086 production / 676 tests, `main.rs` 16 tests) and corrected the stale reason-code count to twenty-three. |
| 169 | **A broken `.cargo/config` symlink was treated as a present legacy config.** `symlink_metadata` reported the broken link as present although Cargo skips it and reads `config.toml`, so a human-trustable claim could pin the wrong output directory. | **Fixed in this pass (C063 D1).** Config selection follows metadata and falls through to `config.toml` (`src/cleanup.rs:315-333`); read or parse failures of the selected file stay unbounded (`src/cleanup.rs:278-283`), pinned by the broken-symlink assertion in `output_claim_probe` (`src/cleanup.rs:15083-15101`). |
| 170 | **`CARGO_BUILD_TARGET_DIR` was ignored when config set `build.target-dir`.** The claim selector stopped at the config value, while Cargo prefers the environment override, so an active build could write outside the bounded claim. | **Fixed in this pass (C063 D2).** The precedence is `CARGO_TARGET_DIR` > `CARGO_BUILD_TARGET_DIR` > config > `<workspace>/target` (`src/cleanup.rs:359-374`), with assertions for the override and its precedence in `output_claim_probe` (`src/cleanup.rs:15114-15180`). |
| 171 | **A top-level config `include` section was unaccounted.** Cargo 1.100 honors `include` from config while 1.89 ignores it, so the bounded claim could miss files the active Cargo treats as config inputs. | **Fixed in this pass (C063 D3).** A top-level `include` makes the claim unbounded (`src/cleanup.rs:284-289`), pinned by the include assertion in `output_claim_probe` (`src/cleanup.rs:15192-15219`). |
| 172 | **A relative `CARGO_HOME` was silently skipped.** Cargo resolves a relative `CARGO_HOME` against the process cwd, but the claim selector only handled absolute locations, so its config could move the output root without the claim noticing. | **Fixed in this pass (C063 D4).** An explicitly non-absolute `CARGO_HOME` makes the claim unbounded (`src/cleanup.rs:341-358`), pinned by the relative-`CARGO_HOME` assertion in `output_claim_probe` (`src/cleanup.rs:15225-15248`). |
| 173 | **Relative environment output paths resolved against the process cwd instead of Cargo's spawn cwd.** The claim selector joined `CARGO_TARGET_DIR` and sibling paths to the process working directory, while the cleanup invocation runs from the workspace root. | **Fixed in this pass (C063 D5).** Relative environment paths resolve against `workspace_root`, the spawn cwd (`src/cleanup.rs:359-369`), pinned by the relative-cwd assertion in `output_claim_probe` (`src/cleanup.rs:15254-15278`). |
| 174 | **The release-contract YAML reader mishandled multi-line flow mappings.** A permission or toolchain mapping split across lines was not folded, so valid YAML could false-red or hide a write scope. | **Fixed in this pass (C063 D6).** `_flow_state` and `_entry_starts_flow` fold multi-line flow collections while preserving the first line number and per-line comment stripping (`scripts/check-release-contract.py:406-473`); self-tests cover all previously mis-parsed forms. |
| 175 | **The cleanup-flag rejection hint suggested a command that is itself a usage error.** On a read-only subcommand the remedy named bare `config`, which clap rejects; the valid spellings are `config path`, `config show` and `config edit`. | **Fixed in this pass (C063 D7).** The remedy names the valid action spellings (`src/cli.rs:655-665`), pinned by wording assertions in `tests/cli_contract.rs:5346-5355`. |
| 176 | **The installer guard's Core-only variable check was case-sensitive and brace-blind.** PowerShell variable references may differ in case or use `${...}`, so a forbidden Core-only variable could pass the guard in another spelling. | **Fixed in this pass (C063 D8).** The regex matches case-insensitively and accepts braced forms (`scripts/check-installer-contract.py:418-421`), with self-tests for both spellings (`scripts/check-installer-contract.py:842-868`). Execution under Windows PowerShell 5.1 remains unverified on this host. |
| 177 | **`validate-staged-release.py::resolve_tag` ran `git rev-list` outside the repository root.** When invoked from another working directory the tag could fail to resolve, so the manifest binding comparison could be skipped. | **Fixed in this pass (C063 D9).** `resolve_tag` passes `cwd=ROOT` (`scripts/validate-staged-release.py:80-88`), pinned by a monkeypatched self-test in `scripts/check-staged-validation-contract.py:659-687`. |
| 178 | **The config-base fail-closed predicate documented in C062 was not the one implemented.** The prose said a relative config path fails closed when it has no parent, while the code used `parent().unwrap_or(containing)`, silently falling back to the containing directory. | **Fixed in this pass (C063 D10).** The base now uses `file.parent()?.parent()?` (`src/cleanup.rs:293-296`, `:359-390`), matching the documented fail-closed behavior. |
| 179 | **The smoke-release-candidate comment promised a report file that is never written.** The module comment described a report artifact while the program only prints to stdout and writes nothing outside its temporary directory. | **Fixed in this pass (C063 D11).** The comment now describes the actual stdout-only behavior (`scripts/smoke-release-candidate.py:25-28`). |
| 180 | **The cleanup proof-boundary predicate failed open for ancestor manifests and `ExcludeRoots`.** `boundary_admits` compared a manifest file path with a directory root using workspace-root containment, so an ancestor manifest above an anchor or selected root was outside the boundary; the `ExcludeRoots` arm used `admits` semantics, dropping every manifest under `Roots` or `WorkingDirectory`. | **Fixed in this pass (C064 D1).** `boundary_admits` (`src/cleanup.rs:3779`) stays the path-diagnostic predicate; `manifest_boundary_admits` (`src/cleanup.rs:3812`) admits a manifest inside the root or the root inside the manifest's parent and recurses through `ExcludeRoots`; `split_unresolved_for_boundary` (`src/cleanup.rs:3844`) uses it. Unit tests at `src/cleanup.rs:8108` and `:8142` pin ancestor manifests, excluded selections and sibling diagnostics. |
| 181 | **`reconcile_full` compared canonical projects with a non-canonical home.** A symlinked home made `project.parent() != home` promote a direct child project to home and let the broad-root filter miss the home. | **Fixed in this pass (C064 D2).** `reconcile_full` canonicalizes the home and each resolved project before promotion and learning (`src/discovery_state.rs:249-279`), mirroring `reconcile_scoped`; the Unix regression test at `src/discovery_state.rs:1570` pins the symlinked-home case. |
| 182 | **Updater provenance failed open for symlinked, relative, or platform-default Cargo homes.** `default_cargo_home` read only `CARGO_HOME` and `$HOME/.cargo`, and the direct bin check compared lexical paths, so a symlinked Cargo home, relative `CARGO_HOME`, or platform base home could miss `CargoManaged`/`UnprovableOwnership`. | **Fixed in this pass (C064 D3).** `cargo_home_with` (`src/update.rs:463`) resolves relative `CARGO_HOME` against cwd and falls back to the platform base directory; `default_cargo_home` (`src/update.rs:476`) supplies both; `classify_provenance_in` compares canonical executable parent and bin root (`src/update.rs:530-531`). Tests at `src/update.rs:2266` and `:2301` pin the helper and symlinked-home outcomes. |
| 183 | **The interactive status line hid the filter at admitted widths.** The compact armed hint reserved 11 cells and the full head 13 without guaranteeing room for the filter, so at width 20 and other narrow widths the filter field disappeared. | **Fixed in this pass (C064 D4).** The compact hint is `Esc again`, the hint slot is reserved before arming, and the full head/hint are chosen only when the budget keeps `MIN_FILTER_WIDTH` (`src/interactive.rs:183`, `:187`, `:655-747`). The regression test at `src/interactive.rs:3095` asserts filter visibility at every admitted width before and after arming. |
| 184 | **`config path` truncated escaped paths at 200 characters and could split an escape token.** The command answered which file to edit with a bounded report prefix, and truncation could cut a `\u{...}` sequence. | **Fixed in this pass (C064 D5).** `config path` and successful `config edit` use the unbounded escaped helper (`src/main.rs:263`, `:323`, `:1508`); `sanitize_path_text` (`src/main.rs:1501`) cuts between source characters so bounded reports never split an escape. Unit test at `src/main.rs:3133`; CLI case at `tests/cli_contract.rs:5551`. |
| 185 | **Invalid discovery-state recovery was silently discarded.** `resolve_full_from_learned` ignored `replacing_invalid` and a successful bounded scan that replaced corrupt state emitted no notice. | **Fixed in this pass (C064 D6).** `--full` discloses the loaded-state diagnostic when `replacing_invalid` (`src/main.rs:1213`); bounded scan announces replacement only after a successful publish (`src/main.rs:2104-2108`). The CLI case at `tests/cli_contract.rs:5792` covers both. |
| 186 | **The guarded admission retry left `ResolvedCleanup` stale.** The retry rebuilt the root set but consumed `&ResolvedCleanup`, so downstream emission used stale roots and dropped newly omitted diagnostics. | **Fixed in this pass (C064 D7).** `run_cleanup` holds `ResolvedCleanup` mutably, `run_engine_guarded` (`src/main.rs:906`) adopts the reclassification through `adopt_reclassified_roots` (`src/main.rs:1051`), and late emission prints new or changed omission diagnostics outside log mode (`src/main.rs:559-565`). Unit test at `src/main.rs:3053`. |
| 187 | **Duplicate boolean flags used value-conflict wording.** `--full` and `--cargo-preview` at both levels called `duplicate_override`, whose message claimed two ambiguous values. | **Fixed in this pass (C064 D8).** `duplicate_flag` (`src/cli.rs:720`) names the duplicated flag without claiming a value conflict; value-bearing overrides keep the old wording. Unit test at `src/cli.rs:1955`. |
| 188 | **The doc-generator hint omitted the required `dev-tools` feature.** Both error strings told the reader to run `cargo run --quiet --bin generate-docs`, which fails without the feature. | **Fixed in this pass (C064 D9).** Both hints and the assertion use `cargo run --quiet --features dev-tools --bin generate-docs` (`xtask/src/main.rs:3`, `:72`, `:279`). |
| 189 | **The release-contract toolchain check could be satisfied by unrelated YAML.** `_action_toolchain_input` let a later more-indented entry count as part of an empty `with:` mapping, and the check used raw substrings that comments or env values could satisfy. | **Fixed in this pass (C064 D10).** `_action_toolchain_input` (`scripts/check-release-contract.py:743`) bounds the contiguous `with` block, and `check_release_toolchains` (`scripts/check-release-contract.py:64`) parses action steps and comment-stripped `run` commands. Self-tests cover sibling `env`, comments, mismatched/floating actions, and a floating run. |
| 190 | **The installer-contract code filter hid quoted substitutions and TLS markers.** Replacing every double-quoted span with a space hid `"$(sudo ...)"`, PowerShell `"$(Start-Process -Verb RunAs ...)"`, and quoted TLS flags. | **Fixed in this pass (C064 D11).** Language-aware `_code_only_posix` and `_code_only_powershell` (`scripts/check-installer-contract.py:337`, `:432`) blank literal text while preserving substitutions; TLS markers are checked on comment-stripped code. Self-tests cover quoted privilege and TLS cases. |
| 191 | **The release-candidate smoke script claimed false filesystem isolation.** Its comments said nothing outside the temporary directory is read or written and `--config` keeps program state there, while bounded scan may write the runner's standard learned-state file. | **Fixed in this pass (C064 D12; C036 D111).** The module and fixture comments (`scripts/smoke-release-candidate.py:25-28`, `:100-104`, `:264-266`) now state that `--config` isolates configuration, the fixture tree is verified unchanged, and bounded scan may update standard learned state outside the temporary directory. No behavior changed. |
| 192 | **Production Cargo probes stripped output environment overrides the cleanup claim reads.** `cargo_command_without_global_output_env` removed `CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR` from probes and cleanup, so `scan` reported the default target while Cargo honored a custom target. | **Fixed in this pass (C064 D13).** `cargo_command` (`src/workspace.rs:70`) inherits all three variables; production probes and cleanup use it (`src/workspace.rs:97`, `src/cleanup.rs:1396`, `:1408`), while explicit env pairs still override; tests isolate through `cleanme_command`/`IsolatedCargoRunner`/`IsolatedSystemCleanupRunner` (`tests/common/mod.rs:19`, `:35`, `src/cleanup.rs:5828`). The CLI case at `tests/cli_contract.rs:5869` scans and cleans a real custom target. |
| 193 | **A stale unresolved finite claimant could become active mid-run without a per-dispatch recheck.** `cleanup_proof_phase` reclassified the boundary assessment's `blocking_participants` before every spawn, but `refresh_combined_universe` discarded its fresh finite claims, so a participant stale at boundary assessment that became active during the run was never compared against the initial claim fingerprint. | **Fixed in this pass (C065 D1).** `RefreshedUniverse` retains the refresh's `blocking_participants` (`src/cleanup.rs:4355-4358`); `refresh_combined_universe` returns them (`src/cleanup.rs:4416-4552`), and `cleanup_proof_phase` reclassifies the fresh participants before dispatch (`src/cleanup.rs:3079-3108`). The `broken-late-activity` case in `output_claim_probe` (`src/cleanup.rs:15055`) with `TouchOnSecondMetadataRunner` (`src/cleanup.rs:15337`) asserts an `OwnershipUnproven` scope block and zero clean calls. |
| 194 | **`launched_by_cargo()` treated any `CARGO` environment as an external-subcommand launch.** `cargo run` and other Cargo-launched children also carry `CARGO`, so `cargo-cleanme cleanme --dry-run` under `cargo run` lost the `cleanme` positional and widened an explicit bounded root into the Routine scope. | **Fixed in this pass (C065 D2; C036 D115).** `launched_by_cargo` (`src/cli.rs:933`) requires `CARGO` set and `CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH` and `CARGO_PKG_NAME` all absent; the doc comment states the rule and the conservative false-negative direction (`src/cli.rs:882-932`). The CLI case at `tests/cli_contract.rs:394` models direct, cargo-external and `cargo run` launches. |
| 195 | **A bounded `scan ROOT` learned nothing when ROOT was itself a project directory.** `reconcile_scoped` promoted the project to its parent whenever the parent was maintainable, then dropped the promoted candidate because it lay outside the scan scope. | **Fixed in this pass (C065 D3).** Promotion to the parent happens only when the parent stays under the scan scope and is not a broad root; otherwise the canonical project itself is the candidate (`src/discovery_state.rs:468-478`). The unit test at `src/discovery_state.rs:1541` scans a project directory itself and asserts the project is learned. |
| 196 | **Selector qualification A3 had no failure branch.** `custom_profile_isolation` recorded a pass only inside an `if` and the clean invocation ended `|| true`; a failed clean or crossed profile boundary recorded no row, and other rows satisfied `require_claims_produced`. | **Fixed in this pass (C065 D4).** `record_custom_profile_isolation` (`scripts/qualify-cargo-selectors.sh:452`) records a `fail_assertion` for a non-zero exit and for an unmet preservation condition; self-tests at `scripts/qualify-cargo-selectors.sh:176-193` cover pass, command failure and profile crossing. |
| 197 | **Selector qualification swallowed phase rebuild failures.** `ensure_built ... || return 0` exited the phase with no verdict, so a failed package-phase rebuild skipped every K assertion while earlier profile rows satisfied `require_claims_produced`, and a profile-phase failure was misreported as a claims regression. | **Fixed in this pass (C065 D5).** `require_phase_built` (`scripts/qualify-cargo-selectors.sh:437-445`) records a `fail_premise` naming the phase and stops the phase; both phases use it (`:489`, `:585`), and the self-test at `:195-215` pins the premise row and phase stop. |
| 198 | **Staged-release manifest agreement accepted missing size or SHA-256 fields.** Missing or null `size` and missing or empty `sha256` skipped the comparison, so a manifest with neither passed and printed that it agreed. | **Fixed in this pass (C065 D6).** `scripts/validate-staged-release.py:310-334` requires a present integer-convertible size and a present non-empty string digest for every listed asset, failing with a clear message otherwise. Verified against synthetic manifest fixtures. |
| 199 | **The release-candidate smoke `--help` check was vacuous for `clean`.** `require("clean" in stdout)` always matched the product name `cargo-cleanme`, and the hidden `clean` alias is not in the top-level command list. | **Fixed in this pass (C065 D7; C036 D113).** `check_help` (`scripts/smoke-release-candidate.py:136-156`) matches anchored command-list entries for `scan`, `config` and `update`, then runs `clean --help` and requires the `Usage: cargo-cleanme clean` line. |
| 200 | **`check-source-comments.py` block-comment scanner never closed.** On `/*` it appended the remainder of the file as a comment line and consumed every later line as comment text without searching for `*/` or tracking nesting. | **Fixed in this pass (C065 D8).** `comment_lines` (`scripts/check-source-comments.py:92-163`) scans character-wise with a block depth count, captures only comment text per line, and resumes normal code scanning after `*/`; self-tests at `:333-368` cover a multi-line block, a nested block and code after a block. |
| 201 | **`check-fixture-portability.py` skipped multi-line function signatures.** Any `fn` line not ending in `{` produced no block, so a rustfmt-wrapped signature escaped the raw-byte-name rule. | **Fixed in this pass (C065 D9).** `_body_opening_line` and `function_blocks` (`scripts/check-fixture-portability.py:246-314`) find the opening brace on a later signature line, skip bodyless declarations, then brace-match the body; self-tests at `:473-518` cover wrapped flagged, wrapped clean and bodyless cases. |
| 202 | **The output-environment snapshot omitted `CARGO_BUILD_TARGET_DIR`.** `finite_output_directories` read it, but the snapshot and comparison covered only `CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR`, so a mid-run move of this variable missed the promised scope block. | **Fixed in this pass (C065 D10).** `OutputProvenanceSnapshot` (`src/cleanup.rs:857-861`), `snapshot_output_env` (`:866`) and `output_env_matches` (`:878`) cover all three variables; the snapshot unit test (`:7672-7720`) and `environment_change_blocks_remaining_units` / `environment_change_probe` (`:8806`, `:8837`) exercise the wired block for both target variables. |
| 203 | **Isolation helpers omitted `CARGO_BUILD_TARGET_DIR`.** Five helper sites removed only `CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR`, so a host exporting `CARGO_BUILD_TARGET_DIR` could redirect a fixture's target. | **Fixed in this pass (C065 D11).** All five sites remove all three variables and name them (`tests/common/mod.rs:15-47`, `src/workspace.rs:115-127`, `src/cleanup.rs:5827-5849`, `tests/cli_contract.rs:36-47`). |
| 204 | **A second `InvalidRoot` during the guarded admission retry escaped as exit 2.** The retry result was returned directly, so a repeated `InvalidRoot` reached `run_cleanup`'s `cleanup?` as a fatal configuration error instead of the typed `IncompleteDiscovery` scope block promised by the doc comment. | **Fixed in this pass (C065 D12).** `incomplete_discovery_report` and `map_retry_result` (`src/main.rs:985-1042`) wrap a second `InvalidRoot` in the same typed report while propagating other errors; unit tests at `src/main.rs:2932` and `:2965` distinguish the wrapped case from a propagated `Config` error and a success. |
| 205 | **`scan.ignore`/`scan.unignore` never reached cleanup discovery.** Cleanup hardcoded `DiscoveryFilters::Bypassed` for every per-root walk and passed no filter state to the engine or interactive listing, so the documented filters did nothing on cleanup. | **Fixed in this pass (C065 D13).** `ScanScope::ExplicitRoots` honors supplied `DiscoveryFilters` while `Explicit` keeps its unconditional bypass (`src/discovery.rs:471-487`); `main.rs` computes `Active` for automatic Routine/Full scopes and `Bypassed` for explicit roots or configured `scan.root` (`src/main.rs:473-484`), threaded through the new `*_with_filters` entry points (`src/cleanup.rs:2373`, `:3540`) to listing and engine. Tests at `src/discovery.rs:2739`, `src/cleanup.rs:6653` and `tests/cli_contract.rs:4719`. |
| 206 | **The interactive status line's position indicator crowded the filter out at large list sizes.** At width 20 with a 1000-item list the full indicator consumed the remaining cells and the filter vanished. | **Fixed in this pass (C065 D14).** `status_line` (`src/interactive.rs:655-747`) now degrades the indicator through full, compact (`position_indicator_compact`, `:765`) and truncated forms while preserving the compact slot and filter minimum; the narrow-width fallback below `MIN_SESSION_WIDTH` remains. Regression test `a_long_list_keeps_the_filter_visible_at_the_narrowest_admitted_width` (`src/interactive.rs:3134`). |
| 207 | **The updater failed open on a malformed non-string `executables` array.** A matching package entry whose array contained non-string elements was treated as not claiming the binary, so an ancestor-root search hashed it as self-managed instead of `UnprovableOwnership`. | **Fixed in this pass (C065 D15).** `read_cargo_record` (`src/update.rs:789-849`) marks a matching package malformed when any executable element is not a string; a valid string match still returns `Recorded`, otherwise the record is `Uninterpretable`. Tests at `src/update.rs:2390` and `:2412` cover `[1]` under an ancestor root and a mixed `[1, "cargo-cleanme"]` array. |
| 208 | **`char_width` omitted wide emoji and supplementary ranges.** The wide table missed `U+1FA70-U+1FAFF`, `U+1F000-U+1F2FF`, `U+1B000-U+1B2FF`, `U+16FE0-U+16FE4`, `U+17000-U+18DFF` and standalone East Asian Wide symbols, so those characters counted as one cell. | **Fixed in this pass (C065 D16).** `char_width` (`src/interactive.rs:1204-1277`) adds the omitted ranges and symbols without a new dependency; test `wide_symbols_and_supplementary_planes_are_two_cells_wide` (`src/interactive.rs:3227`). |
| 209 | **Unix editor resolution accepted owner-execute-less files.** `runnable_file` tested `mode & 0o111 != 0`, accepting a file whose only execute bit belonged to other when the effective user owned it; launch then failed with EACCES instead of falling through. | **Fixed in this pass (C065 D17).** `runnable_file` (`src/editor.rs:93-118`) compares the file's uid/gid with `geteuid`/`getegid` (`src/editor.rs:88-91`, `unsafe extern "C"`) and requires the matching class execute bit; the permission test is at `src/editor.rs:437` and the child probe at `:357-433` gains a `0o001` VISUAL. |
| 210 | **A Windows drive-relative ROOT was absolutized then rejected.** `absolutize_relative` reset the output to the bare drive prefix at `Component::Prefix`, so `D:work` stayed drive-relative and later failed as a generic absolute-root error. | **Fixed in this pass (C065 D18).** `absolutize_relative` (`src/cli.rs:999-1039`) keeps the base when its leading prefix matches, and `absolutize_against` (`src/cli.rs:968-978`) rejects a still-relative result with a typed `InvalidRoot` explaining the ambiguity. `#[cfg(windows)]` tests at `src/cli.rs:2889` and `:2897` cover same-drive resolution and different-drive rejection; not executable on this Linux host, unverified. |
| 211 | **The release smoke's external-subcommand check set no `CARGO` and passed unnormalized argv.** It ran `["cleanme", "--version"]` with the inherited environment; `--version` is handled by clap before positional validation, so the check passed even with `CARGO` unset and the token never stripped. | **Fixed in this pass (C065 D19; C036 D114).** `cargo_external_env` (`scripts/smoke-release-candidate.py:159-171`) sets `CARGO` and removes package-context variables, and `check_config_path_normalization` (`:174-210`) proves normalization by comparing `cleanme --config <file> config path` with the direct invocation; the direct `--version` identity check remains, and the smoke passed end-to-end against `target/debug/cargo-cleanme`. |
| 212 | **The updater read a dangling `.crates.toml` symlink as absence.** `read_cargo_record` treated an unresolvable record symlink in an ancestor Cargo root as no record, so the root could be classified self-managed and its Cargo-managed binary replaced. | **Fixed in this pass (C066 D1).** `read_cargo_record` (`src/update.rs:694-853`) now distinguishes absence from an unresolvable entry with `symlink_metadata`/`metadata` (`:701-712`, `:713-731`), returning `UnprovableOwnership` for a dangling record symlink while still resolving a symlink to a regular `.crates.toml`; regression test `an_ancestor_cargo_root_with_a_dangling_record_symlink_is_unprovable` (`:2465`). |
| 213 | **The cleanup report's block message and the quiet skip detail printed dynamic text unescaped.** Control and Unicode format characters in a directory name could reach the terminal through the default and quiet surfaces. | **Fixed in this pass (C066 D2).** The block message and quiet skip detail escape their dynamic fields (`src/cleanup.rs:1040-1041`, `:1139-1143`); regression test at `:15689`. |
| 214 | **The unresolved-ownership listing dropped control and format characters instead of escaping them.** Unlike the other human surfaces, the bounded listing stripped them, silently altering the reported path. | **Fixed in this pass (C066 D3; corrected C067 D4).** `bounded_escaped_field` (`src/cleanup.rs:972-974`) delegates to the shared `report::bounded_escaped_text` (`src/report.rs:128-149`), which escapes then bounds without splitting an escape token, used by `append_unresolved_listing` (`:981-1006`) and `blocked_listing_detail` (`:3458-3489`); regression tests at `:5960` and `:5993`. |
| 215 | **The release benchmark fixture was always active-skipped and its checked-in baseline recorded zero measurements.** The fixture was not backdated before the scan and the summary was not derived from the measured tree, so `groups_measured`, `bytes` and reportable units could stay zero while the run passed. | **Fixed in this pass (C066 D4).** Backdating happens before the scan (`scripts/release-benchmark.py:74-101`), the summary derives from the tree (`:103-110`) and nonzero counters are guarded in `collect()` (`:209-238`); `release/baseline-benchmark.json` is regenerated from a release build (2 groups measured, 2 reportable, 53,248 bytes, binary 12,190,064 bytes, 197 dependencies). |
| 216 | **`install.sh` could still be affected by `~/.curlrc` despite its header claim.** `--disable` was placed after other curl options, so a `.curlrc` deadline or proxy could still inject transfer options. | **Fixed in this pass (C066 D5; C036 D117).** `--disable` is the first curl option (`packaging/install.sh:309-313`) and the header states the guarantee (`:15-17`); POSIX installer case `case_curlrc_is_ignored` (`packaging/tests/test_installers.py:1973`) verified failing before and passing after. |
| 217 | **The admission-premise recheck accepted a symlink with a trailing separator.** `meta.is_dir()` follows a trailing-slash symlink, so a substituted directory at the checked path could pass the recheck. | **Fixed in this pass (C066 D6).** The admitted-root arm now also requires `!path_is_symlink(path)` (`src/policy.rs:470`); regression test `admission_premise_recheck_rejects_a_symlink_with_a_trailing_separator` (`:1189`). |
| 218 | **An unset `HOME` aborted `install.sh` after a successful placement.** Unconditional `$HOME` expansions under `set -u` failed before PATH persistence could finish. | **Fixed in this pass (C066 D7).** Install target and profile paths use `${HOME:-}` fallbacks (`packaging/install.sh:198`, `:413`, `:423`, `:429`, `:432`), and `profile_persistence_permitted` (`:772-782`) probes `HOME` at `:779`; POSIX installer case `case_home_unset_does_not_abort` (`packaging/tests/test_installers.py:2015`) verified failing before and passing after. |
| 219 | **`check-release-identity.py`'s self-test positive case was inverted.** It expected the compliant real-tag case to fail, so the self-test could only pass against a tree whose tag was absent or mismatched. | **Fixed in this pass (C066 D8).** The self-test passes the real tag's own revision with `expect(..., False)` (`scripts/check-release-identity.py:209`), explicitly skipping when the tag is absent. |
| 220 | **The staged-release glibc floor could pass unverified.** Check 5's comment said an unmeasurable floor is a failed claim, but the code only noted it and continued. | **Fixed in this pass (C066 D9; C036 D118).** `glibc_floor` raises `LookupError` (`scripts/validate-staged-release.py:150`) and `check_glibc_evidence` fails on an absent or unmeasurable floor (`:189`, called at `:368`); self-tests at `scripts/check-staged-validation-contract.py:689-804`. |
| 221 | **The updater's remediation command left `--root` unquoted.** A root path containing whitespace produced a shell command that could not be pasted back. | **Fixed in this pass (C066 D10).** `shell_quoted_path` (`src/update.rs:193-219`) quotes Unix and Windows paths containing whitespace, cmd metacharacters or quotes without disturbing safe paths, and `remediation` (`:222-247`) uses it; regression test `remediation_quotes_a_root_path_containing_whitespace` (`:2155`). Windows trailing backslashes are doubled by `windows_quoted_path` (`:169-177`, C067 D6 row below). |
| 222 | **A literal `scan.unignore` path containing a glob metacharacter was never canonicalized.** The literal path went through the pattern canonicalizer, so a metacharacter in an existing path could prevent the match. | **Fixed in this pass (C066 D11).** `canonical_literal_path` (`src/config.rs:312-328`) canonicalizes the whole path before `canonical_pattern_prefix` (`:330-379`) runs, preserving trailing separators and falling back to the prefix cut when unresolved; Unix regression test at `:1466`. The C067 D5 trailing-backslash correction is row 230. |
| 223 | **Windows `is_broad_root` matched platform names at any depth.** Any path ending in a platform profile directory such as `C:\Users\Alice` could be classified as a broad root rather than a project. | **Fixed in this pass (C066 D12; C036 D116).** `is_broad_root` (`src/discovery_state.rs:541-590`) now requires a direct child of a drive or share root (`:572-574`); `#[cfg(windows)]` regression test at `:1607` compiles only on Windows and is unexecuted on the Linux host. |
| 224 | **A dangling `config.toml` symlink failed with an opaque `File exists`.** `load`, `load_or_create`, `ensure_exists` and `create_initial` did not distinguish a dangling symlink from an existing file. | **Fixed in this pass (C066 D13).** `is_dangling_symlink` (`src/config.rs:107-112`) and `dangling_symlink_error` (`:114-119`) report `AppError::Config` naming the path from `load` (`:122-124`), `load_or_create` (`:382-384`) and `ensure_exists` (`:402-404`), and `create_initial` refuses any visible directory entry it cannot read as a file (`:525-534`); Unix regression test at `:1535`. |
| 225 | **`install.ps1` did not validate the scheme after a redirect.** The initial URI was checked, but `HttpClient` follows redirects, so an `http://` redirect was accepted under the HTTPS-only posture. | **Fixed in this pass (C066 D14).** Before reading the body the script inspects `$response.RequestMessage.RequestUri` (`packaging/install.ps1:157-167`) and refuses a non-HTTPS final URI unless `CARGO_CLEANME_INSTALL_ALLOW_INSECURE=1`; a static guard in `scripts/check-installer-contract.py:666-674` enforces it with a self-test mutation at `:1151-1159`. The PowerShell runtime path remains unexecuted on this Linux host (no `pwsh`/`dotnet`) and is unverified. |

| 226 | **A custom output root inside a workspace's own root package was classified `PrivateBounded`.** The package-directory guard only considered *other* workspaces' package roots, so a root like `root/root-pkg/out` inside the owning package's tree could be cleaned and delete checked-in files. | **Fixed in this pass (C067 D1).** `nested_package_overlap` (`src/workspace.rs:1681-1714`) treats any resolved workspace root holding a manifest as a package directory and exempts only an owned conventional `<package>/target` (`src/workspace.rs:1665-1674`, `:1722-1736`); classification consults it (`:2035-2036`) and the spawn-time guard mirrors it (`src/cleanup.rs:5151-5170`). Tests at `src/workspace.rs:5722`, `:5759`, `:5807` and `an_output_root_inside_its_own_root_package_is_never_cleaned` (`src/cleanup.rs:13065`). |
| 227 | **`collapse_resolved_protecting` could keep an unresolved descendant beside its resolved ancestor.** Containment was decided before the identity/spelling ordering, so a missing path whose lexical form sat inside a resolved root survived as a separate cleanup unit. | **Fixed in this pass (C067 D2).** Dedup by spelling, sort by `(identity, spelling)` before containment, and restore spelling-sorted output (`src/traverse.rs:240-268`); regression test `collapse_drops_an_unresolved_descendant_below_its_resolved_ancestor` (`:1092`). |
| 228 | **A cleanup that reported unproven roots could take the empty-report path.** `report_has_nothing_to_report` did not inspect `unproven_roots`, so the binary printed its single "nothing to clean" sentence while withholding roots. | **Fixed in this pass (C067 D3).** The predicate now includes `!report.unproven_roots.is_empty()` (`src/main.rs:1735-1743`), with an assertion at `src/main.rs:2825-2835` and the end-to-end diagnostic assertion accepting the unproven-root surface. |
| 229 | **Three surfaces duplicated the escape-then-bound loop, and one bounded before escaping.** `main.rs`'s sanitizer, `policy`'s omission examples and `cleanup.rs`'s unresolved listing each reimplemented truncation; a bound applied to an escaped string could split an escape token. | **Fixed in this pass (C067 D4).** New additive public `report::bounded_escaped_text` (`src/report.rs:128-149`) escapes first and then appends whole source characters while they fit; `cleanup::bounded_escaped_field` (`src/cleanup.rs:972-974`), `main::sanitize_path_text` (`src/main.rs:1501-1503`) and `policy` delegate. Tests `bounded_escaped_text_never_splits_an_escape_token` (`src/report.rs:309`) and `omission_examples_never_split_an_escape_token` (`src/policy.rs:1474`). |
| 230 | **A literal `scan.unignore` path ending in a backslash lost its trailing separator.** The literal path canonicalizer used the dangling-escape rule intended for glob prefixes, so a Unix directory whose name ends in `\\` could stop matching. | **Fixed in this pass (C067 D5).** `canonical_literal_path` (`src/config.rs:312-328`) trims only platform separators, while the dangling-escape rule stays in `canonical_pattern_prefix` (`:330-379`); Unix regression test `a_literal_unignore_ending_in_backslash_is_canonicalized` (`:1500`). |
| 231 | **`windows_quoted_path` did not double a trailing backslash run before the closing quote.** A Windows `--root` path ending in `\\` produced a remediation command whose closing quote was escaped by argv parsing. | **Fixed in this pass (C067 D6).** `windows_quoted_path` (`src/update.rs:169-177`) doubles trailing backslashes and `shell_quoted_path` (`:193-219`) routes through it; regression test `windows_quoted_path_doubles_trailing_backslashes` (`:2195`). The `#[cfg(windows)]` path is unexecuted on this Linux host. |
| 232 | **`install.ps1` swallowed its own redirect refusal and could turn a transport failure into 0.** `Stop-Install` was called inside the transport `try`, where its terminating error was caught and reported as a transport failure. | **Fixed in this pass (C067 D7).** `Get-RemoteFile` records `$redirectedTo` (`packaging/install.ps1:157-167`), calls `Stop-Install` after catch/finally (`:188-190`), and sets `$transportFailed` so a connection/TLS failure returns 0 distinctly (`:180-187`); TLS restore at `:185-186`. PowerShell runtime path unexecuted on this Linux host. |
| 233 | **The unset-`HOME` installer case never asserted the PATH guidance it claimed to check.** A successful install that omitted guidance could still pass the case. | **Fixed in this pass (C067 D8).** `case_home_unset_does_not_abort` (`packaging/tests/test_installers.py:2015`) now requires the `is not on your PATH` line and the guarded `export PATH="` line (`:2058-2068`). |
| 234 | **Documentation line and test counts drifted after C066.** `overview.md`, `AGENTS.md` and `14-testing-and-verification.md` carried stale totals and per-platform figures. | **Fixed in this pass (C067 D9; C036 D119).** Counts re-derived from `src/`: 50,366 lines, 21,823 production, 715 inline tests; per-platform 710/709/706/649; `cleanup.rs` 15,720/5,812/170. |
| 235 | **Installer citations drifted after C066 grew `install.ps1` and `test_installers.py`.** | **Fixed in this pass (C067 D10; C036 D120).** `test_installers.py` is 2,401 lines; `self_test` at 2150, rosters 2091-2109/2118-2138/2141-2147; `install.ps1` citations re-derived (function 132-192, TLS 157-167, staging 330-360). |
| 236 | **Deep-dive citations and prose still pointed at pre-C067 lines or described replaced behavior.** `09-cleanup.md`'s proof walkthrough and helper prose, `10-reporting.md`'s `format_bytes`/test table, `11-progress.md`'s phase table, `12-self-update.md`'s quoting paragraph and `13-orchestration.md`'s anchors were stale. | **Fixed in this pass (C067 D11; C036 D121).** Citations re-derived from current source; the proof walkthrough, shared-helper description, Windows quoting rule and phase table rewritten; `check-doc-citations.py --regenerate-manifest` regenerated the manifest. |

### 10.1 Dead public API, recorded not removed

`cargo_cleanme` is published on crates.io, so dropping `pub` is a semver-visible
change. These items have no production callers and are kept deliberately:

| Item | State |
|---|---|
| `cleanup::execute_pre_spawn_decision` (~200 lines) | Zero callers, including tests. The real pre-spawn authority is the private `cleanup::final_cleanup_proof_roots`, which refreshes more strictly. |
| `cleanup::final_cleanup_proof` | Reached only by the dead function above and one test. Correct in its own right — it builds its own universe. |
| `cli::absolutize_root_for_test` | Zero call sites anywhere, despite the name promising otherwise. |
| `cli::Cli::scan_root` | Test-only; `main.rs` destructures `Command::Scan` directly. |
| `traverse::source_activity` | Test-only; production uses `workspace_member_activity`. |
| `progress::set_determinate_total` | Zero call sites anywhere. It stores the total without zeroing `determinate_done`, unlike the private `apply_total` — the one path that can leave the displayed total and the done-count mismatched. M020 removed its `set_length` call, so the inconsistency is now state only. |
| `cleanup::ProofFailure::from<String>` (and the `From<&str>` impl that delegates to it) | Zero in-tree callers. The impls derive a machine reason code by matching English substrings of the message, so a reason code can be reclassified by an edit to the prose. Every production site constructs `ProofFailure::new` with an explicit code. The impls are semver-visible, so they are kept rather than removed, and `scripts/check-proof-reason-codes.py` fails the build if a `ProofFailure` is ever constructed from a string. |

### 10.2 Corrections verification made to the original findings

Recorded because the original wording was wrong and would mislead a future
reviewer:

- **Item 1 was misdescribed.** The claim that `tests/end_to_end.rs:202` "encodes
  the bug as expected" is false: that test calls `output::scan(&report, "routine")`
  with a hand-supplied label to exercise the DTO projection. It never touches
  `main.rs`'s derivation, so the label logic was simply **untested** — which is
  why it was wrong, and why the fix adds a test rather than correcting one.
- **Item 2's mechanism was unreachable.** The reported cause — a shared hoisted
  universe failing via `hoisted.get()?` — cannot occur: the universe is
  initialised immediately before the call that consumes it. The real path is
  the per-candidate skip, where a `ProofFailure` becomes a `skipped` row and
  the unit is abandoned.
- **Item 3 is a documented decision, not an oversight**, and the doc comment
  states the reasoning explicitly.

---

## 11. How the code got this way

The shape above is not accidental. `plans/` holds the decision record — the
canonical spec, the terminology, the roadmap, the planning process, the
accepted ADRs, the implementation plans, and a matching closure record for
each. As of this pass `plans/` contains:

| Artifact | Count | Notes |
|---|---:|---|
| ADRs | 10 | 001, 002, 003, 004 (with an amendment), 006, 007, 008, 009 and 010 are accepted; **005 is proposed, not accepted** |
| Numbered milestone plans | 29 | `001`…`013` across the two subsystems |
| `M`-prefixed milestone plans | 9 | M014–M022 |
| Corrective plans | 66 | C001–C067, less **C035 — which is absent on purpose**: it is superseded and must not be merged; it stays as the record of the rejected mechanism. |
| Closure records | 98 | one `*-status.md` per plan in `plans/closure/`, plus the fourteen `r0NN` release receipts; nineteen plans have no record yet (C010, C033, C034, C041, C048, C053, C054, C056, C057, C058, C059, C060, C061, C062, C063, C064, C065, C066, C067) |

The load-bearing decisions are:

- **ADR 001 — workspace output ownership and cleanup authorization.** Defines the
  ownership classification that invariant 1 is built on.
- **ADR 002 — adaptive Routine/Full discovery.** Defines the two scan modes, the
  learned-root state file, and the uncertainty rule in invariant 4.
- **ADR 003 — canonical maintenance invocation and unattended output.** Defines the
  current front door: bare `cargo cleanme` is Routine *Execute*, `--dry-run`
  is the zero-spawn simulation preview, and the updater's JSON output is the
  unattended surface. Read it before changing anything in §7's mode table, or you
  will be reasoning from the pre-0.2.0 CLI.
- **ADR 004 — per-island activation**, accepted with an amendment.
- **ADR 006 — working-directory-anchored selection.** Defines the CWD-anchored
  default and the `-i` selection surface.
- **ADR 007 — scoped proof is the default.** The proof boundary is the selected
  scope (anchor / explicit roots / `--full`); out-of-boundary unprovables are
  reported, never blocking. It deliberately *reserves* whole-system fail-closed
  for `clean --full` — a reservation **ADR 008 later withdrew**.
- **ADR 008 — the canonical Full spelling and a proof-scoped Full gate.** The
  Full cleanup is `cargo cleanme --full` at the root, and `clean --full` is a
  hidden alias; the ROOT positional lives at the root, and `cargo cleanme .` is
  a bounded cleanup. The Full cleanup's proof boundary is the **learned root**,
  not the platform root.
- **ADR 009 — the working directory joins the maintenance scope.** The
  working directory is *added* to the routine scope, never substituted for it,
  so a bare run cleans what is under where you are standing.

The project's own summary of its recurring lesson (from `plans/registry.md`) is
worth carrying into any review: *a green test proves only that its own premises
hold.* Several milestones were closed by a test that was passing for the wrong
reason — a POSIX-only fixture passing on no platform, a transport that could not
reach its version authority, a Windows case that had never executed, and a
smoke validator that was green on all three hosted lanes while its subject was
failing. `scripts/` now contains explicit *premise guards* to catch that class
of false green, and [Testing & verification](14-testing-and-verification.md)
assesses which classes are now guarded and which remain open.

---

## 12. Index of deep dives

| # | Component | Covers |
|---|---|---|
| 01 | [Domain & errors](01-domain-and-errors.md) | `domain.rs`, `error.rs`, `lib.rs` — the shared vocabulary |
| 02 | [CLI](02-cli.md) | `cli.rs` — parsing, argv normalization, root absolutization |
| 03 | [Config & editor](03-config-and-editor.md) | `config.rs`, `config.toml`, `editor.rs` |
| 04 | [Policy & scope](04-policy-and-scope.md) | `policy.rs` — the Routine/Full decision |
| 05 | [Discovery](05-discovery.md) | `discovery.rs` — manifest walk, pruning, attribution |
| 06 | [Discovery state](06-discovery-state.md) | `discovery_state.rs` — learned roots, uncertainty, publish |
| 07 | [Workspace](07-workspace.md) | `workspace.rs` — metadata, capabilities, grouping, units |
| 08 | [Traverse](08-traverse.md) | `traverse.rs` — parallel measurement, activity |
| 09 | [Cleanup](09-cleanup.md) | `cleanup.rs` — authorization, proof, modes |
| 10 | [Reporting](10-reporting.md) | `report.rs`, `output.rs` — human and machine output |
| 11 | [Progress](11-progress.md) | `progress.rs` — observer trait, renderer, gating |
| 12 | [Self-update](12-self-update.md) | `update.rs` — provenance, version authority, replace |
| 13 | [Orchestration](13-orchestration.md) | `main.rs` — dispatch, both pipelines, exit codes |
| 14 | [Testing & verification](14-testing-and-verification.md) | `tests/`, `scripts/`, CI, the false-green problem |
| 15 | [Distribution & release](15-distribution-and-release.md) | installers, generated docs, packaging, release gates |
| 16 | [Interactive](16-interactive.md) | `interactive.rs` — NOR/INS selection state machine, terminal seam, raw-mode lifecycle |

---

## 13. Reading order

For a first pass over the system:

1. This file.
2. [Domain & errors](01-domain-and-errors.md) — the vocabulary everything else speaks.
3. [Orchestration](13-orchestration.md) — the two pipelines end to end.
4. [Cleanup](09-cleanup.md) — where the safety invariants actually live.
5. [Workspace](07-workspace.md) and [Discovery](05-discovery.md) — how candidates are found and grouped.
6. §10 above, then the deep dive for whichever area you are changing.
7. Everything else as needed.

For a review that is specifically about *the CLI surface*, read
[CLI](02-cli.md) → [Policy & scope](04-policy-and-scope.md) →
[Orchestration](13-orchestration.md) → [Reporting](10-reporting.md) in that
order; the spelling decisions, the scope decision, the dispatch, and the
machine contract are the four places a CLI change can break a promise.
