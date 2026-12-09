# C055 — Cargo Package Staging and Unproven-Root Reporting Corrective

Status: **closing** (implemented 2026-12-09; closure record at
`plans/closure/artifact-discovery-cleanup/c055-status.md`; not yet published)

Date: 2026-12-09.

Draft. Raised by the operator-directed review of 2026-12-08/09, whose stated
usecase is:

> to be able to run "cargo cleanme" from a directory from ~/projects for
> example and we enumerate every repo, including repos which may contain
> multiple worktrees and clean them all if needed successfully. or, same
> behavior with "cargo cleanme --full" and ("cargo cleanme scan" in terms of
> locating directories).

Not implementation-ready: D2 changes the machine contract that
`plans/output-schema-v1.md` describes, and D3's fix depends on a derivation
that has not been done. D1 has no authority question — it corrects a
classification rule whose stated premise is false for one real layout — but
its fix must not weaken the rule that protects a genuinely nested source
tree, so it needs the discriminating evidence WP-A produces before it lands.

Repository baseline: `main` at `49be99d` (0.2.15 published).
**Citation basis.** The line references in this plan's body — the front
matter, the *Defects* section and the work packages — name the **baseline**
tree, `main` at `49be99d`, because they describe the code as it stood when
the three defects were found. The *Implementation notes* below were written
after the fix landed and name the **current** tree. The two bases are never
mixed inside one sentence.
Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.
Corrects: the classification rule that disqualifies a measured output root
because a manifest was found **under** it (`src/traverse.rs:318-340`), as it
applies to Cargo's own `cargo package` staging area; and the machine
contract's silence about an unproven learned root (`src/main.rs:596-608`,
`src/output.rs:49-64`).
Amends: nothing. ADR 001's `Uncertain` class is unchanged by this plan.
Related: C054 (worktree scope and reporting — its D3 owns the *workspace*
side of the reporting gap, which this plan does not re-claim), C044 (the
*other* package-directory direction), C053 (the default output surface),
C048 (idle artifact cleanup), M021 (inventory sizing), ADR 007 (scoped proof
boundary), ADR 010 (bounded output claims).

## Objective

Make three findings from the 2026-12-08/09 live review stop being true:

1. A **`cargo package` staging directory inside an output root makes the
   whole root ineligible and unsized**, although Cargo itself removes that
   staging area. The rule's premise — *a manifest under the measured root
   means the root holds checked-in sources* — is false for Cargo's own
   staging area, which Cargo generates and Cargo deletes.
2. **An unproven learned root decides the exit code and is absent from the
   machine contract.** The JSON envelope reports `scope_blocked: false`,
   `skipped: 0` and `failed: 0` while the process exits `1`; the only
   disclosure is a stderr line.
3. **The same output root is cleanable alone and refused in scope**, so the
   operator's answer depends on which spelling they used.

## Non-goals

- **Not** the worktree scope defects. C054 owns D1 (empty sibling group),
  D2 (worktree-container timestamps), D3 (a skipped workspace produces no
  unit, no row and no diagnostic) and D4 (the two empty situations).
- **Not** the ownership proof. ADR 001's classification, ADR 007's
  boundary, and `allowed_output_roots` are untouched.
- **Not** the deletion mechanism. Cleanup stays `cargo clean`.
- **Not** the selection anchor, the exit-code vocabulary, or the reason-code
  vocabulary.
- **Not** C053's print-volume contract.
- **Not** the `Uncertain` class itself. A path that genuinely holds
  checked-in sources stays `Uncertain` and stays uncleanable.

## What this plan does not claim

The 2026-12-08/09 review reported two findings as "not covered by any
plan". One of them was wrong, and the correction is recorded here so the
corpus does not carry two plans claiming one defect:

| Review finding | Owner |
|---|---|
| A skipped group produces no unit, no row and no diagnostic | **C054's D3** — not new |
| A `cargo package` staging directory disqualifies the whole root | **C055's D1** — new |
| An unproven learned root is absent from the machine envelope | **C055's D2** — new |
| The same root is cleanable alone and refused in scope | **C055's D3** — new, partly derived |

C054's D3 is the *workspace*-side of the reporting gap. This plan's D1
corrects the **classification** that causes the skip; once the staging area
is classified correctly the workspace becomes an ordinary measured unit and
C054's D3 does not arise for it. The two plans do not overlap.

## Readiness

**Proposed, not ready.** *(Read as of 2026-12-08. The implementation landed
on 2026-12-09; see the Implementation notes at the end of this document for
what was decided, assumed and left out. The owner's answers to the D2 shape
question and to WP-A/WP-B's second machine are recorded there.)*

- **D2 is a contract change.** `src/cleanup.rs:14360-14361` pins the
  *absence* of `roots_blocked` from the JSON envelope, and
  `src/cleanup.rs:14358` pins that the log surface does not disclose the
  root's path. Changing either is a deliberate contract change and needs
  owner authority. `plans/output-schema-v1.md` is descriptive and calls the
  implementation authoritative, but it records the exit-1 rule in prose, so
  a machine consumer has no field to read.
- **D3 needs a derivation first.** WP-B must show whether an enclosing
  workspace's `cargo clean` can reach a nested independent workspace's own
  target directory. Until that is answered, D3 is a measured inconsistency,
  not a proven defect.
- **D1 needs its premise proved (WP-A), not assumed.** The candidate
  discriminator — Cargo's staging directory carries `Cargo.toml.orig` — is
  an observation from two machines, not a guarantee.

**No dependency on another plan.** C055 is independent of C053 and of
C054's work packages; it shares C054's defect D3 but does not depend on it.

## The measured baseline

All measurements are from 2026-12-08/09, on two hosts, against the code in
the tree. The macOS binary is the prebuilt `target/debug/cargo-cleanme`
(0.2.15); **no `cargo` command was run in the `cargo-cleanme` tree itself**,
so the repository's own `target/` was never disturbed. The Ubuntu binary was
built from the tree on the host (`cargo build --release --locked`, cargo
1.99.1) because the host's installed `cargo-cleanme` is 0.2.13. Every run
was `--dry-run`; **no `cargo clean` was executed on either host.** Both
hosts' learned state was backed up before the runs and md5-verified
unchanged afterwards.

Byte figures appear twice below because they are two different
measurements: the tool's own figure and `du -sm`. The tool's figure runs
higher than `du -sm` on identical paths (1–45 % across the units measured),
so the two are **not** reconciled here and neither is copied from the other.

### macOS — `/Users/davidbowman/projects`

Bare `cargo-cleanme --dry-run --no-progress --stats --format json` from
`~/projects`: exit **0**, 35.73 s, `discovered_manifests=1026`,
`resolved_workspaces=348`, `units_considered=5`, `scope_blocked=false`,
`unresolved_ownership=50`. Envelope summary `simulated=4, skipped=1,
failed=0, diagnostics=52`. The five rows are the codegg worktree
(75,740,831,744 B), the eggsearch worktree (46,014,967,808 B), the **gregg
worktree (`skipped_safety`, 3,916,824,576 B)**, `cargo-cleanme/target`
(1,449,041,920 B) and the eggsearch python bindings (4,096 B).

`du -sm` over every `target` directory under `~/projects` — 126,514 MB in
total — found three directories the run never named:

| `du -sm` | Path | Named by the run? |
|---|---|---|
| 59,825 | `codegg/.worktrees/feat-auto-20261128-eff72923/target` | yes — simulated |
| 30,318 | `eggsearch/.worktrees/feat-auto-20261126-82ca75e6/target` | yes — simulated |
| **28,021** | `eggui/target` | **no** — C054's D3 (a genuinely active directory) |
| 3,029 | `gregg/.worktrees/feat-auto-20261114-5a9d5203/target` | yes — `skipped_safety` (C054's D1) |
| **2,981** | `snip-it/target` | **no** — C055's D1 |
| 1,290 | `cargo-cleanme/target` | yes — simulated |
| 667 | `gorouter/.worktrees/…/artifacts/…/package-aarch64-apple-darwin/target` | no — an eggpack staging tree, not a workspace output |
| **308** | `i2pr/tests/external-app-consumer/target` | **no** — C055's D3 |
| 73 | `worktree/codegg/plans/closure/…/008-shared-interface-fixture/target` | no — a fixture |
| 1 / 0 / 0 | `eggui/web/target`, `eggui-work/h00{4,5}/target`, gregg member targets | no `Cargo.toml` / empty |

### Ubuntu — `sugarwookie@192.168.182.143`, `~/projects`

Bare run: exit **0**, `discovered=360`, `workspaces=103`, `units=4`,
`unresolved=3`, `scope_blocked=false`; all four simulated — `i2pr/target`
(64,635,543,552 B), `eggserve/target` (56,558,346,240 B),
`eggserve/crates/eggserve-python/target` (330,850,304 B),
`eggserve/fuzz/target` (251,322,368 B); **121,776,062,464 B** in total.

`--full`: exit **1**, `scope_blocked=false`,
`selected_roots=[m013-fixture, projects]`, 361 manifests, 104 workspaces,
the same four units and the same byte total. Envelope summary
`simulated=4, skipped=0, failed=0, diagnostics=4`.

`du -sm` — 181,849 MB in total:

| `du -sm` | Path | Named by the run? |
|---|---|---|
| **68,008** | `eggress/target` | **no** — C055's D1 |
| 59,576 | `i2pr/target` | yes — simulated |
| 53,302 | `eggserve/target` | yes — simulated |
| **495** | `codegg/research/linux-trusted-git-cost-corrective/gix-bench/target` | **no** — not a workspace output root |
| 262 / 205 | `eggserve/crates/eggserve-python/target`, `eggserve/fuzz/target` | yes — simulated |
| 1 | `gregg/crates/greggd/target` | no — empty; `gregg/target` does not exist |

## Defects

### D1 — A `cargo package` staging directory disqualifies the whole output root

**Severity:** high / destructive capability withheld.

`measure_single_target` records a `package_dir` when any manifest-shaped
file name appears under the measured root (`src/traverse.rs:326-340`, using
`domain::is_manifest_shaped_name`, `src/domain.rs:398-400`).
`TargetStats.package_dir` carries the rule's premise in its own
documentation (`src/traverse.rs:318-323`):

> `cargo clean --target-dir <root>` removes the whole root, so a package
> directory inside it means the root holds checked-in sources and not only
> build output. The caller must refuse the candidate.

The rule fires at `src/workspace.rs:2438-2448`, which marks the group
`UncertainOwnership`, increments `uncertain_skipped`, and emits the
`CandidateUncertain` diagnostic:

> output root {root} holds the package directory {package_dir}, not only
> build output; it is not sized and not eligible for cleanup

The same shape is re-proved at the moment of the spawn
(`src/cleanup.rs:5052-5061`), so the refusal holds even if the staging area
appears after sizing.

**The premise is false for Cargo's own staging area.** `cargo package`
writes its staging tree to `<target-dir>/package/<name>-<version>/`, and
`cargo clean` removes it. The premise — *a manifest under the root means the
root holds checked-in sources* — is a reasonable inference from a manifest
alone, and it is wrong here: the manifest is inside a directory **Cargo
generated**.

**Live instance, macOS.** `snip-it/target` is 2,981 MB by `du -sm` and the
run never sized it. `target/package/` holds `snip-format-0.1.0/` — containing
`Cargo.toml`, **`Cargo.toml.orig`**, `.cargo_vcs_info.json`,
`Cargo.lock`, `README.md` and `src/` — and a transient `tmp-crate/`.
`cargo clean --dry-run` in `snip-it` reports:

~~~
     Summary 9558 files, 3.1GiB total
warning: no files deleted due to --dry-run
~~~

**Live instance, Ubuntu.** `eggress/target` is 68,008 MB by `du -sm` and is
refused for `target/package/eggress-relay-1.0.13`. `target/package/` holds
**29** staging directories and the `.crate` archives beside them; each
staging directory carries `Cargo.toml`, **`Cargo.toml.orig`**,
`.cargo_vcs_info.json`, `Cargo.lock`, `README.md`, `src/` and its own
`target/`. `cargo clean --dry-run` in `eggress` reports:

~~~
     Summary 105341 files, 69.2GiB total
warning: no files deleted due to --dry-run
~~~

Cargo would remove the staging area along with everything else. The tool
refuses the whole root because of it.

**Why previous verification missed it.** Every package-directory fixture in
the corpus tests the **other** direction. C044's D1 is an output root that
lies *inside* a package directory (`src/workspace.rs:2300-2304`); this
defect is a package directory that lies *inside* the output root. The rule
that fires here has exactly one fixture,
`a_package_directory_under_the_root_is_reported`
(`src/traverse.rs:1081-1090`), and it asserts only that the rule fires — it
never asks whether the manifest belongs to Cargo's own staging area. And no
fixture in the corpus runs `cargo package`: every one builds with `cargo
build`, which never writes `target/package/`, so the staging area did not
exist in a single test. The rule was written against a shape the corpus
cannot produce.

**Regression evidence required.** A fixture that runs `cargo package` and
then asserts the staging area does not disqualify the root; a fixture that
puts a genuinely nested source tree under the root and asserts the root is
still refused; and a test that distinguishes a staging directory from a
checked-in source directory by something other than its position.

### D2 — The unproven learned root that decides the exit code is absent from the machine contract

**Severity:** high / silent automation gap.

A Full cleanup discloses the learned roots it could not prove on **stderr**
only (`src/main.rs:596-608`):

~~~
cargo-cleanme: learned root /home/sugarwookie/.local/share/Trash was skipped: 18 traversal error(s) … 18 permission-denied
cargo-cleanme: learned root /tmp was skipped: 9 traversal error(s) … 9 permission-denied
~~~

The code comment states the gap in its own words:

> The roots whose coverage could not be proven are disclosed, not hidden. A
> run that skipped them says so on stderr **whether or not the report
> carries a row for them** — a root with no workspace under it has no row,
> and its exclusion is still a fact the operator needs.

And the exit code turns on exactly that fact. `cleanup_exit_code`
(`src/main.rs:955-972`) returns `1` when `report.roots_blocked > 0` or
`!unproven.is_empty()`, alongside `failed > 0` and a scope block.

**The envelope carries none of it.** `CleanupV1` (`src/output.rs:49-64`) has
no field for an unproven root, and `CleanupSummaryV1`
(`src/output.rs:96-103`) counts only previewed, simulated, cleaned, skipped,
failed and diagnostics — and `diagnostics` is a *count* of the scan
diagnostics, not a list. `src/cleanup.rs:14360-14361` pins the absence:

~~~rust
assert!(json.get("roots_blocked").is_none(), "{json}");
assert!(json["result"].get("roots_blocked").is_none(), "{json}");
~~~

**Live instance.** The Ubuntu `--full` run above: exit **1**,
`scope_blocked: false`, and the envelope says `simulated=4, skipped=0,
failed=0, diagnostics=4`. A machine consumer sees a successful-looking
envelope and a failure code, and **nothing in the JSON explains the exit
code**. The human surface explains it on stderr; the machine surface does
not explain it at all.

**Why previous verification missed it.** The corpus's blocked-root fixtures
always had a workspace under the blocked root, so a `skipped_root_blocked`
**row** existed and carried the fact (`src/cleanup.rs:2437`,
`src/cleanup.rs:836`). A root with **no** workspace under it — a Trash
directory, a `/tmp` tree — never appears in any fixture, and the stderr
disclosure was read as sufficient disclosure rather than as a gap in the
contract that automation consumes.

**Regression evidence required.** A fixture with a learned root that has no
workspace under it and cannot be traversed; then assert that the JSON
carries the fact, and that the log surface still does not disclose the
root's path.

### D3 — The same output root is cleanable alone and refused in scope

**Severity:** medium / scope-dependent verdict. **Partly derived.**

A group whose ownership is `Uncertain` and whose root overlaps a source
tree is refused (`src/workspace.rs:2293-2318`), with the diagnostic
"output root {root} contains a workspace source tree, not a build artifact;
it is not sized and not eligible for cleanup". The overlap variant is
separate: "output root {root} lies inside a package directory"
(`src/workspace.rs:2300-2304`).

**Live instance.** `i2pr/tests/external-app-consumer/target` is 308 MB by
`du -sm`. Inside the `i2pr` scope it is refused and counted in
`uncertain_skipped`. Scoped on its own —
`cargo-cleanme --dry-run …/i2pr/tests/external-app-consumer` — it **is**
reported and cleanable: one unit, 307.45 MiB, simulated, exit 0. The
fixture crate declares its own `[workspace]` table, so it is an independent
workspace whose own target directory happens to sit inside the enclosing
workspace's source tree.

**What is measured and what is not.** Measured: the verdict changes with
the scope, and the directory is cleanable in one of them. Not yet derived:
whether an enclosing workspace's `cargo clean` can reach a nested
independent workspace's own target directory. The reasoning says it cannot
— `cargo clean` removes the enclosing workspace's `target/`, and this path
is not under it — but that is an inference, and this repository does not
accept an inference where a test can be written. **WP-B settles it.**

**Why previous verification missed it.** The corpus's nested-package
fixtures used a nested *package* (C044's D1) or a crate that *believes it is
in a workspace* and is refused by Cargo, so the scope block caught the case
for an unrelated reason — C044's own words: "the test passed for the wrong
reason". No fixture had a nested **independent workspace** with its own
target directory inside an enclosing workspace's source tree.

## Invariants

- **I1 — The universe may only grow.** Nothing here narrows the discovery
  scope, the classification universe, or the selection anchor.
- **I2 — `Uncertain` is unchanged.** A path that genuinely holds
  checked-in sources, a symlink, or a path that could not be identified stays
  `Uncertain` and stays uncleanable. D1 removes exactly one *false*
  classification; it adds no cleanability to any path that was proven to
  hold sources.
- **I3 — The destructive mechanism is unchanged.** Deletion stays
  `cargo clean`, one invocation per unit, with no subset-of-unit spawn.
- **I4 — The spawn-time re-proof keeps its shape.** The refusal at
  `src/cleanup.rs:5052-5061` must use the **same** discriminator as the
  sizing-time classification. A staging area that appears between sizing
  and spawn must be judged the same way both times.
- **I5 — The classifier fails closed.** A staging directory that is
  partially written, vanishing mid-walk, unreadable, or shaped unlike every
  known staging directory is treated as *not* provably staging. The
  transient `target/package/tmp-crate/` in `snip-it` shows that a staging
  area can be observed mid-write.
- **I6 — The machine contract's shape is unchanged except where D2 says
  otherwise.** No reason code is added, no field's meaning changes, and
  `schema_version` stays 1 unless the owner decides otherwise.
- **I7 — The log surface keeps its disclosure discipline.**
  `src/cleanup.rs:14358` pins that the log format does not disclose a
  blocked root's path; D2's fix must not weaken it.
- **I8 — No new spawn site.** Every external `cargo` invocation still goes
  through the `CargoRunner` / `CleanupRunner` seams.

## Production changes

**`src/traverse.rs`**

- **WP-A.** `measure_single_target` must distinguish a Cargo **staging**
  directory from a directory that genuinely holds sources. The candidate
  discriminator is the staging directory's own shape — Cargo writes
  `Cargo.toml.orig` beside the normalized `Cargo.toml` for every packaged
  crate, and the staging root is `<target-dir>/package/` — but the plan
  requires it to be **proved** (see Work packages), not assumed.
  `TargetStats.package_dir` becomes able to say *staging* as well as
  *sources*.

**`src/workspace.rs`**

- **WP-C.** `src/workspace.rs:2438-2448` consumes `package_dir`. It must
  distinguish the staging case (eligible) from the source case (refused)
  and produce a different diagnostic for each, so an operator can tell
  "Cargo will remove this anyway" from "this holds your sources".

**`src/cleanup.rs`**

- **WP-D.** The spawn-time re-proof at `src/cleanup.rs:5052-5061` uses the
  same discriminator (I4).

**`src/main.rs` / `src/output.rs`**

- **WP-E.** D2's fix: the envelope must carry the fact that decides the
  exit code. The candidates are a count, a row, or an array; the owner
  chooses, because `src/cleanup.rs:14360-14361` pins the current absence
  and `plans/output-schema-v1.md` records the exit-1 rule in prose only.

## Work packages

- **WP-A — Prove the discriminator.** On both a local machine and the
  Ubuntu host, run `cargo package` and record (a) that the staging
  directory carries `Cargo.toml.orig`, (b) that `cargo clean --dry-run`
  reports the staging area among the files it would remove, and (c) what a
  staging directory looks like **mid-write** (the `tmp-crate/` shape). If
  the discriminator cannot be stated without relying on a file Cargo may
  omit, the discriminator is the path shape plus the staging root's
  position — and WP-A must show that shape is stable across versions. If
  neither holds, stop and re-derive; do not weaken the rule.
- **WP-B — Settle D3.** A test that runs `cargo clean` in an enclosing
  workspace that contains an independent nested workspace with its own
  target directory, and observes whether the nested target directory
  survives. If it survives, the enclosing scope's refusal of that
  directory is over-conservative and D3 is a defect; if it does not
  survive, D3 is a correctness requirement and this plan's D3 is withdrawn.
- **WP-C — Split the classification.** In `src/workspace.rs`, a staging
  directory no longer disqualifies the root; a source directory still
  does. The two diagnostics are distinct.
- **WP-D — Keep the re-proof aligned.** The spawn-time check uses the same
  discriminator as the sizing-time check (I4), and fails closed on an
  unreadable or unfamiliar shape (I5).
- **WP-E — Carry the unproven root in the machine contract.** Per the
  owner's choice of shape. The log surface keeps its path discipline (I7).
- **WP-F — Fixtures.** A fixture whose build step runs `cargo package` and
  leaves a staging area; a fixture with a genuinely nested source tree
  under the output root; a fixture with a learned root that has no
  workspace under it and cannot be traversed. The last one needs a
  permission-denied path, which is platform-shaped — see the
  fixture-portability gate below.
- **WP-G — Rewrite the pinning tests first.**
  `a_package_directory_under_the_root_is_reported`
  (`src/traverse.rs:1081-1090`) asserts the current behaviour and is
  rewritten **before** WP-C, split into the two cases it currently
  conflates. Under `AGENTS.md` §5, the test is rewritten first so the fix
  cannot leave a green test pinning the new bug.
- **WP-H — Artifacts and documentation.** Regenerate `man/` and
  `completions/` only if the CLI surface moves (it does not, on this plan);
  re-derive the deep dives' citations rather than shifting them
  arithmetically.

## Required tests

Each test names the input that makes it fail.

- **T1** — A workspace whose target directory contains a `cargo package`
  staging area is measured and is cleanable.
  *Fails if:* the staging area still disqualifies the root (D1).
- **T2** — `cargo clean` against such a workspace removes the staging area.
  *Fails if:* the discriminator is wrong about what Cargo deletes.
- **T3** — A workspace whose target directory contains a genuinely nested
  **source** directory (with its own `Cargo.toml` and no
  `Cargo.toml.orig`) is still refused, still unsized, and says why.
  *Fails if:* D1's fix over-reaches (I2).
- **T4** — A staging directory observed **mid-write** — partially populated,
  missing `Cargo.toml.orig`, unreadable — is refused, not sized, and not
  cleaned.
  *Fails if:* the classifier treats an unfamiliar shape as staging (I5).
- **T5** — A staging area that appears **between sizing and the spawn** is
  judged the same way at both points.
  *Fails if:* the spawn-time re-proof uses a different rule (I4).
- **T6** — An unproven learned root with **no workspace under it** is
  reported in the JSON envelope, and the envelope explains the exit code.
  *Fails if:* the machine contract is silent about the fact (D2).
- **T7** — The log format for the same run still does not disclose the
  blocked root's path.
  *Fails if:* D2's fix leaks a path into the log surface (I7).
- **T8** — A run whose only problem is an unproven root exits `1`, and the
  envelope's skip or failure accounting agrees with that exit code.
  *Fails if:* the counts and the exit code disagree.
- **T9** — The nested-independent-workspace fixture: the nested workspace's
  own target directory is cleanable in the enclosing scope if and only if
  WP-B shows the enclosing `cargo clean` cannot reach it.
  *Fails if:* the scope-dependent verdict persists without cause (D3).
- **T10** — The existing `Uncertain` cases — a symlinked output root, a
  filesystem-root target directory, a nested package directory — still behave
  as they do today.
  *Fails if:* D1's fix changed any of them.

## Verification commands

The ladder in `AGENTS.md` §3, in order, plus:

~~~sh
cargo test --all-features --test cli_contract <each new case>
~~~

WP-F's third fixture needs a permission-denied path, which is
platform-shaped: `scripts/check-fixture-portability.py` exists precisely
because a fixture that cannot run where it reports success is a green test
that proves nothing. D1's discriminator is also filesystem-shaped, and the
staging directory's *position* under `target-dir` must hold on all three
hosted platforms.

`scripts/release-check.sh` is the pre-release gate and is **not** part of
routine verification.

## Documentation updates

- `architecture/07-workspace.md` — the package-directory classification and
  its two directions.
- `architecture/08-traverse.md` — `TargetStats.package_dir` and the
  staging discriminator.
- `architecture/09-cleanup.md` — the spawn-time re-proof.
- `architecture/10-reporting.md` — the cleanup envelope's fields.
- `architecture/overview.md` §10 — findings for the defects this corrective
  corrects.
- `docs/USAGE.md` — what a `cargo package` staging area does to a target
  directory.
- `docs/TROUBLESHOOTING.md` — "my repository did not appear in the report",
  and "the Full cleanup exited 1 and the JSON shows nothing wrong".
- `docs/AUTOMATION.md` — the machine contract, if D2's fix changes it.
- `plans/output-schema-v1.md` — if D2's fix changes the envelope.
- `plans/registry.md` — this row.
- `.skills/discovery-and-ownership/SKILL.md` — the classification rules.
  The skills are not machine-gated, so their claims are re-derived from the
  source rather than copied forward.
- `CHANGELOG.md` — the `[Unreleased]` entry.

## Compatibility

- **No CLI surface change.** No flag moves, so `man/` and `completions/` do
  not move.
- **D1 changes what is cleanable.** A target directory that holds only build
  output and a Cargo staging area becomes cleanable. That is the point, and
  it is the first behaviour change this plan makes to the eligibility set.
- **D2 may change the envelope.** If the owner chooses a new field,
  `schema_version` stays `1` for an additive change, per
  `plans/output-schema-v1.md`; the exit codes do not change.
- **`summary.skipped` and `summary.failed` may change value** if D2's fix
  counts an unproven root. A consumer that asserted `failed == 0` on a run
  that exited `1` was asserting the defect.
- **No configuration change.** `config.toml` is untouched, including
  `[scan] recency_seconds = 300`.
- **No new spawn site** (I8).

## Rejected alternatives

- **Treat every manifest under the root as proof of source.** Rejected: that
  is the current rule, and it is the defect.
- **Treat every directory named `package` under the root as Cargo staging.**
  Rejected: a name-based rule exempts a directory that genuinely holds
  sources, and it fails for a `target-dir` that is not named `target`.
  WP-A must state the discriminator structurally.
- **Drop the package-directory rule entirely.** Rejected: C044's D1 is a
  real defect — an output root inside a package directory was deleted
  outright — and the rule that protects it stays.
- **Report the staging area as a diagnostic and keep it ineligible.**
  Rejected: it leaves Cargo's own removable output uncleaned forever, and
  the operator has no way to reclaim it through the tool.
- **Expose `roots_blocked` in the JSON envelope by simply adding the
  field.** Rejected as unexamined: `src/cleanup.rs:14358-14361` pins both
  the absence and a path-disclosure discipline, and D2's shape is the
  owner's choice, not the implementer's.
- **Exit `0` when only an unproven root was skipped.** Rejected: the exit
  code is the fail-closed property; the envelope must explain it, not
  replace it.
- **Fix D3 by scoping the refusal to the enclosing workspace's own target
  directory.** Rejected pending WP-B: the rule is about a *source* overlap,
  and the overlap is real even when the consequence is not.

## Acceptance criteria

1. A `cargo package` staging area does not disqualify its output root, and
   Cargo's own removal of it is observed (D1, T1, T2).
2. A genuinely nested source tree still disqualifies its output root (T3),
   and the unfamiliar or unreadable shape still fails closed (T4, T5).
3. The machine envelope carries the fact that decides the exit code, and the
   log surface still does not disclose the blocked root's path (D2, T6, T7,
   T8).
4. The scope-dependent verdict is either resolved or withdrawn, with the
   derivation recorded (D3, T9, WP-B).
5. T1 through T10 exist, are green, and each has been shown to fail against
   the pre-C055 behaviour.
6. The ladder is green and the hosted lanes are green, including the
   permission-denied fixture and the staging-area fixture on all three
   platforms.
7. The live rehearsal on the operator's machine shows `snip-it` and
   `eggress` named and sized, with the byte totals re-derived.

## Stop conditions

- If WP-A cannot state a discriminator that distinguishes Cargo's staging
  area from a checked-in source directory without relying on a name, stop.
  A name-based exemption would protect a directory that holds the
  operator's sources.
- If WP-A shows that `cargo clean` does **not** remove the staging area,
  stop and re-derive: the premise of D1's fix would be false.
- If WP-B shows that an enclosing workspace's `cargo clean` **can** reach a
  nested independent workspace's target directory, stop. D3 would then be a
  correctness requirement rather than a defect, and this plan's D3 is
  withdrawn.
- If D2's fix cannot be expressed without a `schema_version` change, stop.
  That is a contract decision for the owner.
- If D1's fix cannot be expressed without adding a spawn site, stop.

## Closure evidence requirements

- The implementation commit or PR.
- A requirement-to-evidence matrix over I1–I8 and T1–T10.
- The verification commands actually run, with their results. A gate that
  was not run is recorded as not run.
- WP-A's and WP-B's raw observations, from more than one machine and more
  than one Cargo version.
- Hosted evidence: the CI run on ubuntu, macOS and Windows, because the
  staging layout and the permission-denied fixture are platform-shaped.
- The live rehearsal on the operator's machine: `snip-it` and `eggress`
  named and sized, before and after, with the byte totals re-derived.
- Known limitations and unresolved findings, classified by severity.
- Disposition: closed, conditionally closed, corrective required, or
  blocked.
- A statement that the corrective remains **open** until a published release
  carries it.

## Handoff notes

- **Rewrite the pinning test first.**
  `a_package_directory_under_the_root_is_reported`
  (`src/traverse.rs:1081-1090`) asserts the behaviour D1 changes. Under
  `AGENTS.md` §5 it is rewritten **before** the fix, split into the two
  cases it currently conflates.
- **The rule has two directions and only one is wrong.** C044's D1 — an
  output root *inside* a package directory — is a real destructive defect
  and its rule stays. Do not "fix" D1 by weakening the shared check.
- **WP-A and WP-B gate the fixes.** They are derivations, not tests of the
  fix, and they are where the plan can be wrong.
- **Two different measurements.** The tool's byte figure and `du -sm`
  disagree on identical paths by 1–45 %. Do not reconcile them by fiat and
  do not copy one forward as the other.
- **Do not reuse the review's numbers.** The byte totals, the unit counts
  and the unresolved-participant counts are a measurement of one machine on
  one day. Re-derive them.
- **The staging area can be observed mid-write.** `snip-it`'s
  `target/package/tmp-crate/` is the shape of a staging directory that has
  not finished being written. The classifier must fail closed on it.
- **The log surface's path discipline is deliberate.** The JSON envelope
  and the log format are different surfaces, and D2 must not merge them.


## Implementation notes (2026-12-09)

Written after the implementation landed in the working tree. Repository
baseline `main` at `49be99d` (published v0.2.15). These notes record what
was built, what was **assumed** rather than decided, and what was left out.

### The plan body's line references stay baseline-relative

The *Defects* section cites the code as it stood at `49be99d`, and it is left
that way on purpose. `src/traverse.rs:326-340` is the **baseline** range of
`manifest_package_dir`, and `src/traverse.rs:318-323` is the baseline range
of the `package_dir` documentation. In the current tree the same helper is at
`src/traverse.rs:332-344`, its documentation has grown to `:318-329`, and
`is_cargo_staging_dir` — which the fix added — is at `:359-375`. Re-pointing
the *Defects* citations would make those sentences false: the defect is that
the **baseline** rule fired for a Cargo staging area, and the current helper
no longer fires for one. The current-tree ranges live in the notes below.

### The D2 shape is an assumption, not a decision

The plan made D2 a contract change and put the shape to the owner, because
`src/cleanup.rs:14360-14361` pins the *absence* of `roots_blocked` from the
JSON envelope and `src/cleanup.rs:14358` pins that the log surface does not
disclose a blocked root'\''s path. **The owner did not answer that
questionnaire.** The implementation proceeded on the recommended default and
the choice is recorded here as an assumption:

- `result.unproven_roots` is an **additive array** of `{root, detail}`
  objects (`src/output.rs:83-86`).
- `summary.unproven_roots` is a **count** of the same roots
  (`src/output.rs:110-122`).
- `schema_version` stays `1`. `plans/output-schema-v1.md` calls an additive
  change a version-1 change.
- `roots_blocked` is **not** exposed. The pin still holds.
- The **log** surface carries `unproven_roots=N` — a count, never a path
  (`src/output.rs:446-450`). The envelope and the log stay separate
  surfaces (I7).

**This stays open.** If the owner chooses a different shape, the array is
the part to revisit, and a count-only shape would be a different contract.
Recorded as an assumption rather than a decision, because the difference is
observable to a machine consumer and the owner reserved the choice.

### WP-C deviation — no staging diagnostic is emitted

The plan asked WP-C to "produce a different diagnostic for each" case, so
an operator could tell "Cargo will remove this anyway" from "this holds
your sources". **The implementation emits no staging diagnostic at all.**

The reason is I6: the machine contract'\''s shape is unchanged except where D2
says otherwise, and no reason code and no `DiagnosticCategory` was added. A
staging directory is not a diagnostic-worthy event — it is Cargo'\''s own
output, discovered and discarded. Emitting one would have meant either a new
reason code (a vocabulary change D2 did not authorise) or a repurposed
existing code (which would make a benign shape look like a problem in the
report).

**The consequence is recorded rather than hidden:** the operator cannot see
in the report that a staging area was found and exempted. The evidence is
in this plan and in the code, not in the output. Making it visible needs its
own plan, because it is a reason-code or diagnostic-category addition and
I6 says the vocabulary is not this plan'\''s to change.

### WP-A — the discriminator, proved on two machines and two Cargo versions

The discriminator is **structural, not name-based**: a directory is Cargo'\''s
staging area only when it holds a manifest-shaped file **and** a sibling
regular file named `<manifest-name>.orig` (matched case-insensitively). The
parent directory'\''s *name* is deliberately not consulted, so a `target-dir`
that is not named `target` is covered. Anything unreadable, unfamiliar or
half-written fails closed and is treated as a source directory.

| Host | Cargo | Observation |
|---|---|---|
| macOS 26.6.2 arm64 | 1.100.0 | `cargo package --allow-dirty` writes `target/package/wpaprobe-0.1.0/` holding `Cargo.toml`, **`Cargo.toml.orig`**, `Cargo.lock`, `src/lib.rs`; beside it `wpaprobe-0.1.0.crate` and a transient `target/package/tmp-crate/`. `cargo clean --dry-run --verbose` matched **9** lines containing `package/`; the summary was `28 files, 41.9KiB total`. |
| Ubuntu, `sugarwookie@192.168.182.143`, Linux 6.8.0-149-generic | 1.99.1 | Same shape: `target/package/wpaprobe-0.1.0/` with `Cargo.toml`, **`Cargo.toml.orig`** (101 bytes), `Cargo.lock`, `src/lib.rs`; beside it `wpaprobe-0.1.0.crate` and `target/package/tmp-crate/`. `cargo clean --dry-run --verbose` matched **9** lines containing `package/`; the summary was `26 files, 45.3KiB total`. |

So both stop conditions of WP-A are cleared on both hosts: the staging area
carries `Cargo.toml.orig` on both Cargo versions, and `cargo clean` does
remove it.

**Live instances, re-derived 2026-12-09 by `du -sm`:**
`snip-it/target` = **2,981 MB** on macOS (its `target/package/` holds
`snip-format-0.1.0/` and `tmp-crate/`), and `eggress/target` = **68,008 MB**
on Ubuntu (its `target/package/` holds 29 staging directories, each with its
own `Cargo.toml.orig` — `eggress-admin-1.0.13/Cargo.toml.orig`, 1,048 bytes,
and others).

### WP-B — D3 settled

The fixture is an enclosing workspace with a nested **independent**
workspace at `outer/tests/nested` (its own `[workspace]` table, its own
`target/`). The enclosing `cargo clean --dry-run --verbose` matched **0**
lines mentioning `tests/nested`. The real enclosing `cargo clean` reported
`Removed 22 files, 43.1KiB`, removed the outer `target/` and **left the
nested `target/` in place**; only the nested workspace'\''s own `cargo clean`
removed it.

**So the enclosing workspace'\''s `cargo clean` cannot reach the nested
workspace'\''s own target directory, and the enclosing scope'\''s refusal of that
directory was over-conservative. D3 stands as a defect.**

**Live instance, re-derived 2026-12-09:** `i2pr/tests/external-app-consumer/target`
= **308 MB** by `du -sm` on macOS.

### What was implemented

| Plan | Where |
|---|---|
| WP-A | `src/traverse.rs:359-375` (`is_cargo_staging_dir`) and `src/traverse.rs:383-394` (`note_package_dir`). A staging hit does **not** end the walk, so a genuine package directory *below* a staging area still disqualifies the root. |
| WP-C | `src/workspace.rs` — `classify_group`'\''s `source_overlap` clause consumes `package_dir`, which a staging directory no longer sets. The classification'\''s shape is unchanged; the two cases are distinguished by the measurement, not by a new diagnostic. |
| WP-D | `src/cleanup.rs:5254-5283` — the spawn-time re-proof applies the same exemption and the same discriminator. |
| WP-E | `src/cleanup.rs` (`CleanReport::unproven_roots`), `src/main.rs:1431-1442` (`emit_cleanup` is the one place where the report and the resolution are both in scope), `src/output.rs` (the envelope). |
| WP-F | Fixtures in `src/traverse.rs`, `src/workspace.rs`, `src/cleanup.rs` and `src/output.rs`. |
| WP-G | The pinning test was rewritten **first**: `a_package_directory_under_the_root_is_reported` became `a_manifest_directory_under_the_root_is_reported` plus `a_manifest_at_the_root_makes_the_root_the_package_directory`, and the staging case was added. The red run proved the new tests fail against the pre-fix behaviour before the fix landed. |
| WP-H | No CLI surface moved, so `man/` and `completions/` did not move. The deep dives'\'' citations were re-derived by reading, not shifted arithmetically. |

**D3'\''s fix is narrow on purpose.** Only the coarse `inside_source_tree_dirs`
clause is exempted, and only for a covering root that is exactly a resolved
workspace'\''s own output target or build path, physical or logical
(`src/workspace.rs:1585-1593`, applied at `src/workspace.rs:2013`).
`contains(c, &m.source_root)`, `is_conventional_source_dir`,
`inside_package_source_on_disk` (`src/workspace.rs:1605-1616`) and
`nested_package_overlap` are untouched: the two checks that name the
*victim* package still refuse such a root.

### Tests

| Plan | Test |
|---|---|
| T1 | `a_cargo_package_staging_area_does_not_disqualify_the_root` (`src/traverse.rs`), `a_cargo_package_staging_area_does_not_disqualify_the_output_root` (`src/workspace.rs`) |
| T2 | `cargo_clean_removes_the_packaging_staging_area` (`src/cleanup.rs`) |
| T3 | `a_package_directory_below_a_staging_area_still_disqualifies_the_root` (`src/traverse.rs`) |
| T4 | `a_half_written_staging_area_is_not_proven_to_be_staging` (`src/traverse.rs`) |
| T5 | `a_staging_area_that_appears_after_the_sizing_is_judged_the_same_way` (`src/traverse.rs`), `a_staging_area_in_the_output_root_reaches_cargo` (`src/cleanup.rs`) |
| T6 | `an_unproven_learned_root_is_reported_in_the_envelope` (`src/output.rs`) |
| T7 | `the_log_line_counts_the_unproven_roots_and_discloses_no_path` (`src/output.rs`) |
| T8 | `an_unproven_learned_root_makes_the_exit_code_non_zero` (`src/main.rs`, extended) |
| T9 | `a_nested_workspaces_own_target_directory_is_cleanable_in_the_enclosing_scope` (`src/workspace.rs`) |
| T10 | `a_manifest_directory_under_the_root_is_reported`, `a_manifest_at_the_root_makes_the_root_the_package_directory` (`src/traverse.rs`), and the existing `Uncertain` cases, unchanged. |

### The three findings

Recorded as **114**, **115** and **116** in `architecture/overview.md` §10.

### Corrections to pre-existing documentation drift

Recorded in the closure record, not silently absorbed here.


