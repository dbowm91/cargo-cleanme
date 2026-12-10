# C057 — The Windows `update --dry-run` step does not return: corrective

Status: **open** — found by the v0.2.16 post-release smoke on 2026-12-09. A
**remedy was published in v0.2.17** on 2026-12-09: the transport stack was
moved back to the configuration an earlier release had proved on that same
Windows runner, and the new pre-publication qualification returns in about a
second there — against the remedied tree, against the tag, and against the
published asset itself. The corrective is still **open**, because the
**mechanism was never identified**: the pin is a remedy and not a diagnosis,
and `AGENTS.md` §5 says a plan that finds a defect writes a corrective
rather than repairing it in place.

Repository baseline: `main` at `3dbe8b3` (v0.2.17, published).

Source roadmap: `plans/subsystems/distribution-release-update-roadmap.md`.

Related: `docs/RELEASING.md` "The post-release record";
`architecture/12-self-update.md`; the release records
`plans/closure/distribution-release-update/r035-status.md` §4 and
`plans/closure/distribution-release-update/r036-status.md` §4; the
[research record](research-c057-windows-update-hang.md), which derives the
upstream difference from the published crates and sets out the bisect and the
harness corrections; and the corrective for the sibling updater defect,
[C041](../artifact-discovery-cleanup/c041-update-candidate-spawn-etxtbsy-corrective.md),
which is also open and also has no proven mechanism.

This is a **new** finding. It is not a fix for any existing §10 row.

## The finding

The `x86_64-pc-windows-msvc` lane of the post-release smoke reaches the
step `self-managed: update --dry-run must report already-current` and does
not leave it before the job's 60-minute timeout. Both hosted runs of the
v0.2.16 smoke ended **cancelled**, for that reason and no other:

| Run | Event | Windows job | Entered the step | Cancelled | Elapsed in the step |
|---|---|---|---|---|---|
| `48252094707` | `release: published` | `148125056563` | 2026-12-09T07:27:58.699Z | 2026-12-09T08:27:55.505Z | 59 m 57 s |
| `48261143670` | `workflow_dispatch`, 0.2.15 → 0.2.16 | `148155166236` | 2026-12-09T08:28:49.288Z | 2026-12-09T09:28:45.534Z | 59 m 56 s |

In both runs the other four targets passed, and the step immediately before
it — `update` **without** `--dry-run` — completed in about 1.4 seconds and
printed `updated in place, digest equals the published v0.2.16 asset`.

## What is observed, and what is not

**Observed.** The step does not return on the Windows runner, twice, for the
same release, with the same script and the same transition pair. And the
defect is **not** in the dry-run path: the v0.2.17 post-release smoke (run
`48318136453`) shows the same 0.2.16 binary's *mutating* update not returning
either — 59 m 43 s in the step, with the mutating step the last thing the
log carries. The rehearsal starts from the previous release, so the binary it
ran was the 0.2.16 asset; it never reached 0.2.17. The defect is in that
binary's version-authority lookup, and the dry run is where it was first
noticed.

**Not observed.** Where it is stuck. The rehearsal captures the step's
standard output and standard error in a command substitution, which returns
only when the child process exits; nothing was printed before the
cancellation, so the site is not identified. In particular:

1. It is **not** established that the version-authority lookup is what
   blocks. `src/update.rs:1137` is the only network call on the dry-run
   path, and it is the obvious suspect, but the step produced no output to
   place it there.
2. It is **not** established that the process blocked rather than being
   merely slow. There is no thread dump, no stack, and no exit code.
3. It is **not** established that the updater's declared bounds were
   inapplicable. `TOTAL_TIMEOUT` is 120 seconds (`src/update.rs:109`) and
   `CONNECT_TIMEOUT` is 10 seconds (`src/update.rs:108`); both are handed
   to the transport (`src/update.rs:983`) and repeated in the per-fetch
   limits (`src/update.rs:993-998`). A step that outlives a 60-minute job
   timeout is not governed by those bounds *as this repository declares
   them*, but which layer dropped them is not known.

## What narrows it

**The same step, the same script, the same runner, a different binary.** In
run `43495428163` (2026-11-13), job `132127239329`, the v0.2.14 → v0.2.15
transition on the Windows lane reached the same step and left it in about
0.35 seconds — `already-current reported (exit 0, …)` at
19:47:28.467Z — and the whole lane passed. The transition shape, the script,
the runner and the step are identical; what differs is the binary under
test.

That difference is precise. The rehearsal replaces the binary in place with
the downloaded `TO` asset **before** it asks the dry-run question, so the
step always exercises the *new* release: the v0.2.15 binary in the first
case, the v0.2.16 binary in the second.

**The leading difference between those two binaries** is the transport
stack, not this repository's logic. Between `v0.2.15` and `v0.2.16`:

- `src/update.rs` differs only in comments — the C049 de-planning pass, 79
  changed lines, no behavioural change.
- `eggup-acquisition`, `eggup-core` and `eggup-eggfetch` moved from
  0.1.2 to 0.2.2 in commit `9b3b27f` ("chore: update Eggup and Eggpack"),
  and `eggfetch-core` resolved from 0.2.2 to 0.4.0. The three pins are
  declared at `Cargo.toml:98-100`; they read 0.1.2 again since v0.2.17, and
  `eggfetch-core` resolves to 0.2.2 — the subtree v0.2.15 shipped.

**That is a lead, not a cause.** It has not been established that the
transport upgrade is responsible, and this plan does not assert it. The
upstream crates are not this repository's code, and the same upgrade is
present on the four targets that pass.

**Why Windows and only Windows.** The v0.2.16 binary's dry-run passes on
the other four hosted targets in both runs, and passes locally on macOS
(41 seconds, whole rehearsal green). Whatever the condition is, it is not
reproduced on those platforms, and a Windows-only defect cannot be gated by
a fixture that does not run on Windows.

## The remedy, as published

The remedy is a **version pin**, not a diagnosis. The transport stack was moved
back to the configuration v0.2.15 had proved on that same Windows runner:
`eggup-acquisition`, `eggup-core` and `eggup-eggfetch` are pinned to **0.1.2**
again (`Cargo.toml:98-100`), and `eggfetch-core` resolves to 0.2.2 — the same
subtree v0.2.15 shipped. The reason is recorded beside the pins in
`Cargo.toml` and in the module header of `src/update.rs`, and both say plainly
that the mechanism was never identified.

Two runs on `windows-latest` bracket it. Same workflow, same runner, same
step, different tree:

| Run | Tree | Result |
|---|---|---|
| `48306240748` (job `148311268975`) | the unremedied tree (`780eedc`), whose `Cargo.lock` still carried eggup 0.2.2 | **failure** — "qualifying target/release/cargo-cleanme.exe with a 150s bound", then "the version-authority lookup did not return within 150s on Windows"; exit 1 |
| `48307252722` (job `148314798225`) | the remedied tree (`01893aa`) | **success** — "returned after 1s", "cargo-cleanme: already at the latest stable version (0.2.16; published is 0.2.16)", "outcome: already current" |
| `48328000810` | the **tag** `v0.2.17` (head `3dbe8b3`), built by the runner | **success** — "returned after 1s", "cargo-cleanme: already at the latest stable version (0.2.17; published is 0.2.17)", "outcome: already current" |
| `48332689950` | the **published asset** `cargo-cleanme-x86_64-pc-windows-msvc.exe`, downloaded from the release and proved against its sidecar | **success** — "returned after 1s", "outcome: already current" |

The first run is the negative case: it reproduces the defect on demand and
shows the new gate can fail. The second is the positive case: the same
lookup, on the same runner, against the pinned tree, answering in a second.

**The published artifact is now exercised, and the smoke lane could not.**
The v0.2.17 post-release smoke was cancelled on Windows again, but its
rehearsal starts from the previous release, so the binary it ran was the
0.2.16 asset — the defective one — and it never reached 0.2.17. The
published-asset mode is what speaks for the shipped bytes, and §4 of the
v0.2.17 receipt carries the evidence.

The gate is a new workflow, `.github/workflows/windows-update-qualification.yml`.
It is **dispatch-only** on purpose: it contacts a third party, and a lane that
depends on a third party uptime would make every commit CI depend on it. It
is dispatched before a release instead, which is where the failure it guards
against used to be found — after the artifact was already public.

The release that carries the pin is **v0.2.17** (tag `v0.2.17` at
`3dbe8b3d38c988608133df53219b5fa0aa573b2a`), published to GitHub at
2026-12-09T13:57:35Z and to crates.io at 2026-12-09T13:58:08Z.

## Why it matters, and how much

`update --dry-run` is the zero-mutation preview of the updater — the
question "is there a newer release?" that a script or a scheduled job asks
before it changes anything. On Windows the question does not come back, and
the caller has no bound it can rely on: the updater's own declared ceiling
is two minutes and the observed behaviour is an hour.

It is **not** a destructive defect. The step mutates nothing, no bytes are
deleted, and no ownership proof is weakened. It is a reliability defect with
no workaround other than "do not ask on Windows", and it is a release
defect in the sense that the artifact this repository published carries it.

**v0.2.17 answers the question on Windows again**, by removing the condition
rather than by naming it: the pinned stack returns in about a second there.
What the paragraph above describes is the v0.2.16 artifact, and the receipt
for v0.2.16 records it as it was.

## What is known, and what is not

| Question | Answer |
|---|---|
| Does it reproduce? | Yes — twice, on the same release and transition, and once more on purpose: the new qualification fails against the unremedied tree (run `48306240748`). |
| Is it Windows-only? | Yes among the five contracted targets and the two local hosts. |
| Is it in the dry-run path? | **No.** The v0.2.17 lane shows the 0.2.16 binary's *mutating* update not returning either. The defect is in that binary's version-authority lookup; the dry run is where it was first noticed. |
| Which binary carries it? | The v0.2.16 asset, on the evidence of the v0.2.15 lane's 0.35 s — and now on the evidence of the v0.2.17 lane, which was blocked by that same binary before it ever reached 0.2.17. |
| Where does it block? | **Unknown.** No process state was ever captured. The one hard observation is that the process did not return within a 150-second bound on the Windows runner. |
| Does the transport upgrade cause it? | **Unknown.** It is the leading difference, and it is the difference the remedy changed — but a remedy that removes a condition is not a diagnosis of it. |
| Are the declared timeouts applied on this path? | **Unknown.** |
| Does it affect the mutating path? | **Yes.** The 0.2.16 binary's mutating update did not return in the v0.2.17 lane. The 1.4 s mutating step in the v0.2.16 runs was the **0.2.15** binary's, not this one's. |
| Is it remedied? | **Yes, in v0.2.17** — by moving the transport stack back to the configuration v0.2.15 had proved on that same runner. The qualification returns in about a second against the remedied tree, against the tag, and against the published asset. |
| Is it diagnosed? | **No.** The mechanism was never identified, and that is why this corrective stays open. |

## The discriminating experiments

These are the measurements that would close the open questions, in the order
that separates the hypotheses fastest.

1. **Run the v0.2.15 asset's `update --dry-run` on the Windows runner with
   no prior in-place update.** If it returns, the defect is in the v0.2.16
   binary; if it hangs, the defect is in the dry-run path or in the runner's
   network, not in the release.
2. **Run the v0.2.16 asset's `update --dry-run` on the Windows runner with
   the process observed** — an attached debugger or a process dump taken
   while it hangs. This is the only way to tell "blocked" from "slow", and
   it is what names the site.
3. **Run the v0.2.16 asset's `update` without `--dry-run` against a newer
   published version on Windows.** The mutating path reaches the same
   `fetch_metadata` (`src/update.rs:1137`) and then goes further; if it
   behaves differently, the difference is inside the updater rather than in
   the transport.
4. **Rebuild v0.2.16's `src/update.rs` against `eggup-*` 0.1.2 and re-run
   the Windows lane.** If the hang disappears, the transport upgrade is the
   cause; if it persists, the cause is in this repository's own code.

Experiments 1 and 4 are the cheapest and between them separate "the
release" from "the upgrade". Experiment 2 is the one that produces the
answer.

### What the experiments established

| Experiment | Ran? | What it showed |
|---|---|---|
| 1 — the v0.2.15 asset dry run on Windows with no prior in-place update | no | — |
| 2 — the v0.2.16 asset dry run on Windows with the process observed | no | — the site is still unidentified, and that is why the corrective is open |
| 3 — the v0.2.16 asset `update` without `--dry-run` on Windows | partly | the mutating step completed in 1.4 s in both hosted runs; the dry-run path was never separately qualified |
| 4 — rebuild `src/update.rs` against `eggup-*` 0.1.2 and re-run the Windows lane | yes | the defect disappears: the unremedied tree fails the qualification (`48306240748`) and the pinned tree passes it (`48307252722`). Its *form* is now superseded by the bisect below, which splits this one step into three published configurations. |

Experiment 4 is the one that separates "the release" from "the upgrade": the
difference between the two trees is the transport stack alone, and the
difference between their outcomes is total. It does **not** name the site,
because nothing in it observes the process while it is stuck.

### The bisect, as five published stacks

Experiment 4 was specified as a *rebuild*, which needs a patched tree. The
research found a better form: **every intermediate configuration is published
on crates.io**, so the same question can be asked of five stacks that each
need three version pins and a lock refresh, and **no change to this crate's
source**.

| Row | `eggup-acquisition` | `eggup-core` | `eggup-eggfetch` | `eggfetch-core` resolves to | The variable it isolates |
|---|---|---|---|---|---|
| S1 | `=0.1.2` | `=0.1.2` | `=0.1.2` | 0.2.2 | the proven-good baseline (v0.2.15 and v0.2.17) |
| S2 | `=0.1.3` | `=0.1.3` | `=0.1.3` | 0.2.2 | what a routine `cargo update` does today |
| S3 | `=0.2.2` | `=0.1.3` | `=0.2.0` | 0.2.2 | the 0.2.x acquisition seam, with the old engine |
| S4 | `=0.2.2` | `=0.2.2` | `=0.2.1` | 0.3.0 | the engine's 0.3.0 restructure |
| S5 | `=0.2.2` | `=0.2.2` | `=0.2.2` | 0.4.0 | the hanging stack (v0.2.16) — the negative control, already measured |

S5 is already measured: it hangs, three times out of three on the hosted
Windows runner. S1 is already measured: it passes, three times out of three.
**S2, S3 and S4 have not been run**, and they are what this corrective still
owes.

The answer is read from the first row that hangs. S4 but not S3 puts the cause
in the engine's 0.3.0 restructure; S3 puts it in the adapter or the acquisition
seam; S2 puts it in the step a routine dependency update takes — which would
mean the shipped remedy is one `cargo update` away from the defect. The
[research record](research-c057-windows-update-hang.md) §4 carries the caveats,
and one of them is that a hosted dispatch lands on a fresh runner: every row
has to be repeated, with the controls re-run in the same window, or a
runner-side change would look like a stack effect.

Two things in the bisect are not this corrective's to do. The **capture** —
the process state that names the site — is
[C058](c058-release-qualification-surfaces-corrective.md)'s WP-C, and the
**exact pin** that follows the answer is that plan's WP-D.

## Invariants

- **I1** The updater's safety gates are unchanged. The mutating path still
  refuses forbidden provenance before it asks the registry anything
  (`src/update.rs:1133-1134`), and the dry run still mutates nothing
  (`src/update.rs:1181-1183`).
- **I2** The deletion mechanism is untouched. Nothing in this plan may reach
  `cleanup.rs`.
- **I3** No new spawn site. The HTTP transport is not a `cargo` spawn, and
  a remedy may not add one.
- **I4** A declared bound must be a bound that can be observed to fire. If
  the remedy is a timeout, it must be enforced at a layer this repository
  owns, not only inside the transport.

## Work packages

- **WP-A — Identify the site.** Experiment 2. A diagnosis, not a fix. The
  deliverable is the stack, the thread state, and the source site, recorded
  in this plan. **Not achieved.** No process state was ever captured; the
  qualification observes only that the process did not return within its
  bound. The site stays unknown, and the corrective stays open because of it.
- **WP-B — Reproduce deterministically.** Experiments 1 and 3, plus a
  re-run of the Windows lane with the defect observed. A defect that
  reproduces twice by cancellation is not yet a reproduction. **Partly
  achieved.** The unremedied tree now reproduces the defect on demand — the
  qualification fails against it (`48306240748`) — but a reproduction *with
  the process observed* is still missing, and the mutating path was never
  separated from the dry-run path.
- **WP-C — The remedy,** chosen by what WP-A and WP-B establish: a bound
  this repository owns, a version pin with its reason, or an upstream
  qualification record. **Achieved as a version pin, and published**: the
  transport stack was moved back to the configuration v0.2.15 had proved on
  that same runner, with the reason recorded in `Cargo.toml` and in
  `src/update.rs`.
- **WP-D — The gate.** A regression check that runs on Windows, because a
  fixture that cannot run where the defect lives cannot gate it. That is
  the lesson of `scripts/check-fixture-portability.py` and of C012, and it
  is why a green `cargo test` on the local host is not evidence here.
  **Achieved, and proved in both directions**: the new workflow
  `.github/workflows/windows-update-qualification.yml` fails against the
  unremedied tree and succeeds against the remedied one.

## Stop conditions

- If the site cannot be observed on a Windows host, stop and record the
  finding as **blocked**. Do not guess the site in the source, and do not
  add a timeout to the wrong layer to make the symptom go away.
- If the cause is upstream, do not vendor the transport. Pin the version
  and record why, or record the upstream issue.
- If the remedy would change the updater's exit codes, its JSON contract,
  or its provenance rules, stop: that is a contract decision for the owner.

## Closure evidence required

- The Windows job that demonstrates the defect, with the process state
  captured while it hangs. **Partly met.** The defect is demonstrated on
  Windows — run `48306240748`, job `148311268975` — but the process state
  was **not** captured. The observation is that the process did not return
  within the workflow 150-second bound.
- The Windows job that demonstrates the remedy, concluding **success** and
  not cancelled. **Met**, three times over: `48307252722` against the
  remedied tree, `48328000810` against the tag, and `48332689950` against
  the **published asset** — each "returned after 1s", "outcome: already
  current". The v0.2.17 post-release smoke lane was **cancelled** again, and
  §4.2 of `plans/closure/distribution-release-update/r036-status.md` shows why
  that is not evidence against the remedy: its rehearsal starts from the
  previous release, so the binary it ran was the defective 0.2.16 asset.
- The upstream issue or the version pin, with its reason recorded in
  `Cargo.toml`. **Met**, as a pin: `Cargo.toml:98-100` declares
  `eggup-acquisition`, `eggup-core` and `eggup-eggfetch` at 0.1.2 again,
  and the comment above them records why.
- The release that carries the fix, and the run identifier of the green
  Windows lane. **Met**: v0.2.17, tag `v0.2.17` at `3dbe8b3`, and the green
  lane is run `48307252722`.
- A statement that the corrective remains **open** until a published release
  carries it. **This is that statement.** v0.2.17 carries the remedy and is
  published; the corrective is still **open**, because the mechanism behind
  the hang was never identified. The remedy removes the condition without
  naming it, and a corrective whose question was "where does it block?" has
  not answered that question.

## Handoff notes

- **The cancelled runs stay in the record.** Run `48252094707` and run
  `48261143670` both concluded cancelled. A later green run is recovery
  evidence; it does not erase them, and the receipt must name both.
- **Do not rewrite the v0.2.16 receipt to say the Windows lane passed.** It
  did not.
- **The v0.2.15 lane is the control, and it is the reason the difference is
  narrow.** The same step passed on Windows in 0.35 s with the previous
  binary. Cite it rather than re-deriving it.
- **This is the second open defect in the updater.** C041's `ETXTBSY`
  window also has no proven mechanism. A future plan that touches
  `src/update.rs` should read both.
- **The remedy must not be read as a diagnosis.** v0.2.17 moves the stack
  back; it does not say why the 0.2.x stack did not return on Windows, and
  the next transport upgrade will look exactly like this one did. The
  qualification workflow is the thing that catches it next time, and it
  catches it only if somebody dispatches it.
- **The upstream crates are still unexamined.** The pin restores a
  configuration that was proved; it says nothing about whether the 0.2.x
  stack can be qualified properly. If that question is ever answered, it
  belongs to a plan of its own.
