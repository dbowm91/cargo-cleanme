# C053 — Default Output Surface Corrective

Status: **proposed**

Date: 2026-12-08.

Draft. Raised by the operator-directed review of 2026-12-08, which asked
whether "our print statements on this remain minimal unless explicitly ran
with `--verbose`". Not implementation-ready: D3 and D4 carry owner
decisions that are recorded below and deliberately not resolved here.

Repository baseline: `main` at `d482391` (0.2.15 published).
Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.
Governing precedent: M020
(`plans/implementation/artifact-discovery-cleanup/m020-quiet-human-output-surface.md`)
and ADR 003
(`plans/adr/003-canonical-maintenance-invocation-and-unattended-output.md`).
Corrects: nothing. The documentation half of D2 and the documentation half
of D4 are discharged **into C036**, which `plans/registry.md:50` names as
the home for a newly found documentation defect; this plan does not open a
second documentation corrective.
Related: C054 (worktree scope and reporting), C039 (the compact selection
surface), C048 (idle artifact cleanup), M021 (scan resolution and
measurement cost).

## Objective

Make the default human surface a **contract** rather than an accumulation.

The review's premise is already true of the code: the default surface is
quiet by design, and M020 made that a decision. What is not true is that the
contract is *stated*, *pinned by a test*, or *complete*. Three channels
write to the operator's terminal outside `--verbose`, and only one of the
three is documented:

| Channel | Flag | Documented in a user-facing guide |
|---|---|---|
| `--stats` counters and timings | `--stats` | yes — `docs/USAGE.md:51`, `docs/AUTOMATION.md:22` |
| the filesystem-diagnostics count line | none | **no** |
| `CARGO_CLEANME_PROFILE_*` traces | none (environment) | **no** |

The default surface is also unpinned: no test asserts that a default run
writes what it is supposed to write, and no test asserts that the
verbose-only detail stays verbose-only. A future change to any print site
can therefore move the default surface without any test failing.

## Non-goals

- **Not** the machine contract. `--format json` and `--format log` are
  unchanged, byte for byte, with and without `--verbose`. The JSON
  envelope is versioned (`plans/output-schema-v1.md`) and this plan does
  not touch it.
- **Not** a change to the report itself. The cleaned/skipped rows, the
  tally, and the relative-path rule are M020's and are untouched.
- **Not** the error and warning paths. A failed run says why it failed on
  stderr, and that is not a defect.
- **Not** `--stats`. It is documented, it is explicitly a separate stderr
  channel (M020's non-goals), and its content is the counters, not a
  disclosure.
- **Not** the C054 worktree reporting gaps. A unit that vanishes from every
  surface is a *scope* defect, not a print-volume defect, and it has its own
  corrective.
- **Not** C036. C036 is the home for documentation defects; the
  documentation halves of D2 and D4 extend it rather than compete with it.

## Readiness

**Proposed, not ready.** Two things are needed before this plan is
implementation-ready, and neither is a code change:

1. **The owner answers D3.** Is the diagnostics count line a census (and
   therefore behind `--verbose`) or a disclosure (and therefore on the
   default surface)? The recommendation is in D3; the answer is recorded
   here when it is made.
2. **The owner answers D4.** Are the `CARGO_CLEANME_PROFILE_*` variables a
   supported debugging surface or an internal one? The recommendation is
   in D4.

D1 and D2 need no decision: D1 is an evidence gap that the work packages
close, and D2 is discharged into C036.

**No dependency on another plan.** C053 is independent of C054, and neither
depends on an ADR. If D3 resolves as (b), M020 is amended by reference and
that amendment is the only cross-document effect.

## The measured baseline

Re-derived on 2026-12-08 against the prebuilt `target/debug/cargo-cleanme`,
on the operator's machine and on a bounded fixture. These are the numbers
the corrective is measured against, not a transcription.

**Production print sites: 60.** Enumerated mechanically — every `print!`,
`println!` and `eprintln!` above the `#[cfg(test)]` boundary of each
file in `src/`, with comment-only lines excluded:

| File | Sites |
|---|---|
| `src/main.rs` | 53 |
| `src/discovery.rs` | 4 |
| `src/config.rs` | 1 |
| `src/policy.rs` | 1 |
| `src/update.rs` | 1 |

`src/cleanup.rs` and `src/workspace.rs` have **zero** production print
sites; their matches are inside `#[cfg(test)]`. (A prior derivation of
this figure counted 61. The 61st is a comment at `src/main.rs:1766` that
*mentions* `eprintln!`; the figure is 60.)

**Observed default surface:**

| Invocation | stdout | stderr |
|---|---|---|
| `scan` (default) | 3 lines | 0 lines |
| `clean --dry-run` (default) | 1 line | 0 lines |
| `scan` over a malformed manifest | 0 lines | 1 line (3 with `--verbose`) |
| `--format log` | 1 line, 96 bytes (cap 384, `src/output.rs:319`) | 0 lines |
| Full cleanup, 1,632 manifests, 311 diagnostics | report rows | **0 lines** |
| `scan .` on the real machine (9 groups, 44.80 GiB) | report rows | 1 line |

The Full-cleanup row is the asymmetry that D3 is about: a run that produced
**311** diagnostics wrote **nothing** to stderr, because the count line is
on the scan path only.

## Defects

### D1 — The default surface is not pinned by any test

**Severity:** medium / evidence gap.

Nothing asserts that a default run writes the lines it is supposed to write,
and nothing asserts that the verbose-only detail stays verbose-only. The
surfaces that matter to an operator — the tally, the failure rows, the
scope-block message, the diagnostics count — are all unpinned.

The one nearby test that looks like coverage is not: `src/cleanup.rs:7478-7487`
and `src/cleanup.rs:9716-9726` assert that the *quiet* cleanup report does
not list passengers and that the *verbose* one does. That is the unit-row
surface, not the channel surface. No test counts stderr lines.

**Consequence.** A change to any of the 60 production print sites can move
the default surface with the whole ladder green. This is the
"a green test proves only that its own premises hold" failure in its
plainest form: the premises here are "the surface is quiet", and nothing
checks them.

### D2 — The filesystem-diagnostics count line is an undocumented disclosure

**Severity:** medium / documentation.

`src/main.rs:2015-2019` writes, on stderr, unconditionally and on every
scan:

```
{N} filesystem diagnostics; rerun with a bounded root if needed
```

It is the **only** stderr line a default `scan` writes in the common case
(the real machine's `scan .` wrote exactly this one line), and it appears
in **no** user-facing guide: `grep` over `docs/` and `README.md` for
"filesystem diagnostics" and "rerun with a bounded root" returns no match.

The code carries a deliberate comment at `src/main.rs:2019-2021`:

> The count itself stays on the default surface — one line, always.

So the placement was a considered decision. But it is a decision **no plan
records**, and the message it prints is invisible to anyone reading the
documentation.

### D3 — The count line fuses a census with a hint, and M020 moved censuses behind `--verbose`

**Severity:** medium / owner decision.

M020's "What the quiet surface may not hide" table
(`plans/implementation/artifact-discovery-cleanup/m020-quiet-human-output-surface.md:154-170`) lists five disclosures that
stay: the scope-block message, the unresolved-participant listing, the
out-of-scope unprovable count, failed units, and the scope-block hint text.
It then says of the scope census:

> The **scope census** (roots, manifest counts, workspace counts, unit
> counts) moves behind `--verbose`. It is a count of things, not a safety
> disclosure: it tells the reader how much was considered, and the quiet
> surface says how much was *acted on* in the tally.

The diagnostics count line is **both** things at once. "{N} filesystem
diagnostics" is a census: it says how much was considered, and it names no
path. "rerun with a bounded root if needed" is a hint: it tells the reader
what to do next, and M020's table keeps hint text on the default surface.

So the line as written does not sit cleanly on either side of the
principle. It is the one place where M020's rule and M020's implementation
pull apart.

**Owner decision required.** Two resolutions, both defensible:

- **(a) Split the line.** The default surface prints only the actionable
  part; the count joins the verbose detail. This makes the default surface
  consistent with M020's "a count of things is not a disclosure" rule and
  leaves the hint where M020 puts hints.
- **(b) Keep the line whole and amend M020.** A diagnostic census *is* a
  disclosure: it says the run could not read what it was asked to read, so
  "the scan completed" must not read as "the scan saw everything". ADR 007's
  "boundary clean must not read as system clean" obligation is the closest
  analogue, and it points the same way.

**Recommendation: (b).** A scan that skipped 53 unreadable directories and
said nothing has told the operator nothing; the count is doing the job
M020's table requires of the out-of-scope unprovable count. (b) also
changes no code. Under (a) the default surface would print a bare "rerun
with a bounded root if needed" with no indication of whether anything was
skipped at all, which is the *silent* failure the table exists to prevent.

Whichever is chosen, the amendment is recorded in the plan that implements
it, and M020 is amended by reference, not silently.

### D4 — `CARGO_CLEANME_PROFILE_*` is an undocumented print channel that bypasses `--verbose` entirely

**Severity:** medium / documentation and owner decision.

`src/discovery.rs:399` and `src/discovery.rs:536` read the environment
variable `CARGO_CLEANME_PROFILE_SUBTREES`; `src/discovery.rs:877`, `:941`,
`:955` and `:980` are the trace sites it enables. Neither the variable nor
the traces appear in `docs/` or `README.md`.

Two properties make this more than a missing doc line:

1. **It bypasses `--verbose`.** There is no flag to set; setting an
   environment variable is the only way to reach it, and the resulting
   output is indistinguishable in kind from the verbose surface. The
   product's contract is that detail is opt-in through `--verbose`. An
   environment variable is opt-in too, but it is invisible to a reader of
   the CLI help, and it is a *global* switch that outlives any single
   invocation — including the shell, a CI job, or a profile script.
2. **It fires only on the global-walk path.** The variable is read inside
   the global-walk knobs, so it affects a full machine scan. A bounded
   `scan .` with the variable set printed **zero** stderr lines on
   2026-12-08, while the same variable on the global path turns on four
   trace sites. An operator who sets it and then runs a bounded scan sees
   nothing and cannot tell whether the variable works.

**Owner decision required.** Either the variables are a supported
debugging surface — in which case they are documented in `docs/USAGE.md`
and `docs/TROUBLESHOOTING.md`, including the global-walk-only scope — or
they are an internal profiling affordance, in which case the trace sites
move behind `--verbose` (or behind a development-only feature) so that
"detail is behind `--verbose`" is one rule and not two.

**Recommendation:** document them, and make the scope explicit rather than
implied. The knobs are read by the *shared* global-walk function
(`src/discovery.rs:528-545`), so the platform walk and the verification
pass cannot drift apart; that is a deliberate design worth preserving. What
is not worth preserving is a global switch with no documented scope.

## Invariants

- **I1 — The machine contract is unchanged.** The JSON document and the log
  line are byte-identical with and without `--verbose`, before and after
  this plan.
- **I2 — No disclosure is removed.** Every row in M020's "may not hide"
  table is still on the default surface after this plan. A test asserts it.
- **I3 — The default surface stays quiet.** A default run of any spelling
  writes at most the lines this plan enumerates. The count is a test, not
  a claim.
- **I4 — No new spawn site, no new exit code, no new reason code.**
- **I5 — The report is untouched.** Row selection, the tally wording, and
  the relative-path rule are M020's and are not re-derived here.

## Compatibility

- **No CLI surface change.** No flag is added, removed, or renamed, so
  `man/` and `completions/` do not move and the generated-artifact drift
  gate stays green without a regeneration.
- **No JSON or log change.** The machine contract is byte-identical before
  and after (I1).
- **No exit-code change.** The three exit codes stay `0`, `1`, `2`.
- **No reason-code change.**
- **No configuration change.** `config.toml` is untouched; the
  `CARGO_CLEANME_PROFILE_*` variables are environment variables, not
  configuration keys, and D4's decision does not make them one.
- **Behavioural compatibility:** on the recommended path (D3 as (b)) the
  default surface is **unchanged**, and the only difference is that the
  contract is now written down and pinned by tests. Under D3 as (a) the
  default surface loses the `{N}` prefix on one line, which is a visible
  change for anything that greps for it — there is nothing in this tree
  that does, but the change is worth recording.

## Production changes

**None, unless the owner chooses (a) in D3.**

The recommended resolution (b) changes no code. Resolution (a) changes one
message and one print site, and only in D3's scope.

The substantive work of this plan is a **test**, not a change: the default
surface's channel contract is stated and pinned.

## Work packages

- **WP-A — State the channel contract.** A short section in
  `docs/USAGE.md` enumerating every channel that writes to the terminal
  outside `--verbose`: what it is, how it is enabled, and what it is not.
  The diagnostics count line is D2's subject and belongs here.
- **WP-B — Pin the default surface.** The tests in "Required tests" below.
- **WP-C — Resolve D3 and D4 with the owner**, record the answers here, and
  amend M020 by reference if (b) is chosen.
- **WP-D — Extend C036** with the documentation defects this plan found:
  the count line's absence from every guide, and the `CARGO_CLEANME_PROFILE_*`
  variables' absence from every guide. C036 owns the fix; this plan owns
  the finding.
- **WP-E — Artifacts.** Regenerate `man/` and `completions/` if any flag
  or help text changes. On the recommended path no flag changes and the
  generated artifacts do not move.

## Required tests

Each test names the input that makes it fail.

- **T1** — A default `scan` over a tree with one unreadable directory
  writes exactly one stderr line, and it names the count.
  *Fails if:* the count line is removed, duplicated, or gains a second
  line.
- **T2** — A default `scan` over a clean tree writes **zero** stderr lines.
  *Fails if:* any unconditional trace reaches the default surface.
- **T3** — A default cleanup writes zero stderr lines when nothing failed
  and nothing was skipped, and writes a line for each failure and each
  scope block.
  *Fails if:* a failure becomes silent, or a routine run gains noise.
- **T4** — The `--verbose` surface is a superset of the default surface:
  every line the default surface writes is also written by the verbose
  surface.
  *Fails if:* `--verbose` drops a disclosure the quiet surface carries.
- **T5** — M020's five "may not hide" disclosures are present on the
  default surface.
  *Fails if:* any of the five is moved behind `--verbose`.
- **T6** — The JSON and log documents are byte-identical with and without
  `--verbose` (I1).
  *Fails if:* a rendering option leaks into the projection.
- **T7** — Setting `CARGO_CLEANME_PROFILE_SUBTREES` does not change the
  output of a **bounded** scan, and does change the output of a global
  scan.
  *Fails if:* the variable's scope changes without this plan being
  amended, and the test pins the new scope so the next change is
  deliberate.
- **T8** — The `--stats` channel is stderr-only, is absent by default, and
  its content is counters and timings rather than a disclosure.
  *Fails if:* `--stats` output reaches stdout or grows a disclosure.

## Verification commands

The ladder in `AGENTS.md` §3, in order, plus:

```sh
cargo test --all-features --test cli_contract <each new case>
```

The fixture-portability gate matters here: T1, T2 and T7 depend on how a
fixture builds an unreadable directory, and that is exactly the case
`scripts/check-fixture-portability.py` exists to police.

`scripts/release-check.sh` is the pre-release gate and is **not** part of
routine verification.

## Documentation updates

- `docs/USAGE.md` — the channel contract (WP-A); the diagnostics count
  line; the `CARGO_CLEANME_PROFILE_*` variables and their scope.
- `docs/TROUBLESHOOTING.md` — the count line as a symptom ("my scan said
  53 filesystem diagnostics").
- `docs/AUTOMATION.md` — if D3 is resolved as (a), the stderr contract
  changes and the automation guide says so.
- `architecture/10-reporting.md`, `architecture/13-orchestration.md` — the print-site
  inventory and the channel contract, with citations re-derived from the
  new source rather than shifted arithmetically.
- `.skills/json-and-exit-contract/SKILL.md`, `.skills/cli-surface-and-argv/SKILL.md` —
  the channel contract. The skills are not machine-gated, so their claims
  are re-derived from the source, not copied forward.
- `CHANGELOG.md` — the `[Unreleased]` entry.
- `plans/registry.md` — this row.
- `plans/implementation/artifact-discovery-cleanup/m020-quiet-human-output-surface.md` —
  amended by reference if D3 resolves as (b). Not edited to imply the
  original decision was never made.

## Acceptance criteria

1. The channel contract is written down, and every channel that writes
   outside `--verbose` is in it.
2. T1 through T8 exist, are green, and each has been shown to fail against
   the pre-C053 behaviour.
3. Every row of M020's "may not hide" table is still on the default
   surface, asserted rather than asserted-in-prose.
4. The JSON and log documents are unchanged.
5. The ladder is green and the hosted lanes are green.
6. C036 carries the two documentation defects this plan found.

## Stop conditions

- If the owner resolves D3 as (a) and the hint line turns out to be the
  only stderr output of a default scan, stop: a default scan that prints a
  bare instruction with no facts is noise, and the resolution needs a
  different shape than (a) describes.
- If pinning the channel contract (WP-B) requires a change to the JSON
  envelope or the log line, stop. That is a contract change and needs its
  own plan and a version bump.
- If the `CARGO_CLEANME_PROFILE_*` variables are found to be set by
  another tool in the operator's environment, stop on D4 and widen the
  decision to the whole `CARGO_CLEANME_*` namespace before changing
  anything.

## Closure evidence requirements

- The implementation commit or PR.
- A requirement-to-evidence matrix over I1–I5 and T1–T8.
- The verification commands actually run, with their results.
- Hosted evidence: the CI run, with the per-platform test census
  re-derived and cross-checked.
- Known limitations and unresolved findings, classified by severity.
- Disposition: closed, conditionally closed, corrective required, or
  blocked.
- A statement that the corrective remains **open** until a published
  release carries it.

## Handoff notes

- Start with **WP-B**, not WP-A: the tests are the substance of this plan.
  Write T1 through T8 first and watch them fail against the current
  behaviour — a test that passes before the fix is testing nothing.
- **T2 and T7 are the discriminating ones.** T2 ("a default scan over a
  clean tree writes zero stderr lines") is the one that catches a new
  unconditional trace; T7 pins the environment variable's scope. Both
  depend on fixture behaviour, so run them under
  `scripts/check-fixture-portability.py` before believing them.
- The print-site inventory (60 sites) is a **derived** figure. Re-derive it
  from the tree when this plan is implemented; do not copy it forward.
- Do not add a second documentation corrective. D2's and D4's documentation
  halves go into **C036**.
- If D3 resolves as (a), the "rerun with a bounded root if needed" line
  needs a threshold or a shape: a bare instruction with no facts is noise,
  and the Stop conditions say so.
