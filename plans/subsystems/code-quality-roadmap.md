# Code Quality and Repository Legibility Roadmap

Status: **active** from 2026-12-08. Owner-directed.

What is open is [`plans/registry.md`](../registry.md). This roadmap owns the
workstream that keeps the source, the decision record, and the agent-facing
documents honest about each other. It does not own product behavior.

## 1. Purpose and ownership boundary

This workstream owns:

- source readability: duplication, idiom, function shape, naming;
- inline comment discipline: minimal comments, no planning artifacts;
- the accuracy and leanness of agent-facing documents: `.skills/`,
  `AGENTS.md`, `architecture/`, and the hand-maintained counts inside them;
- the gates that keep the above from drifting again.

It does **not** own:

- cleanup semantics, discovery policy, CLI surface, the JSON contract, the
  exit-code contract, or any other product behavior. A change to those is
  another workstream's decision and must be justified there;
- the published release count, the crates.io state, or the release gate;
  those live in `distribution-release-update`;
- the prose drift in the six user-facing guides. That is
  [C036](../implementation/artifact-discovery-cleanup/c036-cli-surface-truthfulness-and-documentation-drift-corrective.md)'s
  home, and this workstream extends C036 rather than opening a second
  documentation-drift plan.

## 2. Invariants

- **No behavior change.** Every milestone in this workstream is a
  behavior-preserving refactor, a comment change, or a documentation
  correction. A milestone that would change behavior is out of scope and
  belongs to the subsystem that owns that behavior.
- **The safety invariant is untouched.** "A target directory is rebuildable.
  It is cleaned when every project that uses it is idle, and the path is an
  artifact directory rather than a source tree. That check must still hold at
  the moment of deletion." Deletion stays `cargo clean`, mediated by the
  `CargoRunner` and `CleanupRunner` traits.
- **The machine contract is untouched.** The three exit codes, the reason
  codes, the `EnvelopeV1` envelope, and the hidden CLI spellings are
  contract, not style.
- **A comment states an invariant, not a ticket.** A comment that names a
  plan id, a corrective id, an ADR number, or a closure record couples the
  source to a process the source should not know about, and rots when the
  process moves.
- **A count is re-derived, never copied.** A hand-maintained number without
  a gate over it drifts. This repository has recorded that drift three times.
- **A gate that stops guarding is worse than no gate.** Every new guard
  ships with a `--self-test` that feeds it a known-bad sample and requires a
  failure.

## 3. Current-state evidence

Measured on `main` at `9d324b86f4b004cbd1aa2a13bb04116a4783d95a`
(published v0.2.15), 2026-12-08.

| Measure | Value |
|---|---|
| Source files in `src/` | 18 |
| Total lines in `src/` (`wc -l src/*.rs`) | 46,593 |
| Declared inline `#[test]` attributes in `src/` | 627 |
| Tests that compile on macOS (`cargo test --lib --bins -- --list`) | 621 (609 lib + 12 bin) |
| Tests in the whole suite | 706 (609 lib + 12 bin + 2 generate-docs + 79 cli_contract + 4 end_to_end) |
| Planning-artifact references in `src/` comments | 394 lines across 14 files |
| Planning-artifact references in `src/` code | 4 lines (test environment variable names) |
| Comment lines as a share of `src/` | 18.1 percent (8,450 of 46,593) |
| `TODO` / `FIXME` / `XXX` / `HACK` markers in `src/` | 0 |

The published corpus disagrees with the tree. `architecture/overview.md`
states 46,596 lines in its shape paragraph and 46,269 in its section 3
table; `AGENTS.md` states 46,596; the measured value is 46,593. The
section 3 per-module table is exact for 12 of 18 modules and stale for six.
The per-platform test census in `AGENTS.md` and the skills states 625
declared and 619 on macOS; the measured values are 627 and 621.

## 4. Dependency graph

- C049 (comment de-planning) is **independent** of C050 (source duplication).
  Both are independent of the C036 extension.
- The C036 extension adds a gate over the published counts, which depends on
  the count re-derivation being settled first.
- The new gates in this workstream depend on nothing and block nothing.

## 5. Ordered milestones

| Item | Status | Plan | Scope |
|---|---|---|---|
| C049 | ready | `plans/implementation/code-quality/c049-source-comment-de-planning-and-noise-removal.md` | Remove planning artifacts from `src/` comments; delete noise; add a guard that keeps them out. |
| C050 | ready | `plans/implementation/code-quality/c050-duplicated-logic-collapse.md` | Collapse the twenty duplication families, from two copies of the Cargo spawn seam to seven spellings of canonicalize-with-fallback. |
| C051 | ready | `plans/implementation/code-quality/c051-decompose-oversized-functions.md` | Split the five functions that mix several concerns, the largest at 945 lines. |
| C052 | ready | `plans/implementation/code-quality/c052-proof-reason-code-out-of-prose.md` | Keep a proof failure's reason code out of the prose of its own message, and gate it. |
| C036 extension | ready | C036, amended and promoted on 2026-12-08 | Agent-facing document accuracy: skills, `AGENTS.md`, the architecture corpus, and a gate over the published counts. |

## 6. Verification direction

The ordinary ladder in `AGENTS.md` section 3 is the gate. Beyond it:

- a comment guard that fails when a numbered plan, corrective, or ADR
  identifier appears in a `src/` comment;
- a counts guard that re-derives the `src/` line count, the declared test
  count, and the script count from the tree and compares them with the
  published values;
- both guards ship with a `--self-test` that requires a failure on a
  known-bad sample.

## 7. Risks and deferred work

- **Rewriting a comment can silently change an invariant.** The rule is that
  a comment keeps its mechanism sentence and loses only its ticket label.
  Every safety-invariant comment listed in the audit's keep list is
  preserved word for word apart from label removal, and the diff is reviewed
  for meaning, not for line count.
- **Splitting an oversized function is the highest-risk item in C050.** It
  touches the most-tested code in the crate. Each split is mechanical, lands
  separately, and is gated by the existing unit tests for that function.
- **The prose-sniffing reason-code classifier in C050 is a machine
  contract.** Removing it changes no behavior only if every production caller
  already supplies an explicit code. That is verified before the fallback is
  removed.
- **Deferred:** the published-release count remains hand-maintained prose in
  three documents. The counts guard covers the `src/` counts only; a gate
  over the crates.io release count needs a network dependency and is
  deferred.
- **Deferred:** the per-platform test census for Linux and Windows is not
  re-derived here. Only the macOS figure was measured on this host, and the
  cross-compile check is a separate exercise.
