# C057 — The Windows `update --dry-run` step does not return: corrective

Status: **open** — found by the v0.2.16 post-release smoke on 2026-12-09.
It is **not fixed**, and it is not fixed under this plan: `AGENTS.md` §5 says
a plan that finds a defect writes a corrective rather than repairing it in
place.

Repository baseline: `main` at `44c2bb0` (v0.2.16, published).

Source roadmap: `plans/subsystems/distribution-release-update-roadmap.md`.

Related: `docs/RELEASING.md` "The post-release record";
`architecture/12-self-update.md`; the release record
`plans/closure/distribution-release-update/r035-status.md` §4; and the
corrective for the sibling updater defect,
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
same release, with the same script and the same transition pair.

**Not observed.** Where it is stuck. The rehearsal captures the step's
standard output and standard error in a command substitution, which returns
only when the child process exits; nothing was printed before the
cancellation, so the site is not identified. In particular:

1. It is **not** established that the version-authority lookup is what
   blocks. `src/update.rs:1131` is the only network call on the dry-run
   path, and it is the obvious suspect, but the step produced no output to
   place it there.
2. It is **not** established that the process blocked rather than being
   merely slow. There is no thread dump, no stack, and no exit code.
3. It is **not** established that the updater's declared bounds were
   inapplicable. `TOTAL_TIMEOUT` is 120 seconds (`src/update.rs:103`) and
   `CONNECT_TIMEOUT` is 10 seconds (`src/update.rs:102`); both are handed
   to the transport (`src/update.rs:977`) and repeated in the per-fetch
   limits (`src/update.rs:986-993`). A step that outlives a 60-minute job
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
  0.1.2 to 0.2.2 (`Cargo.toml:90-92`) in commit `9b3b27f` ("chore: update
  Eggup and Eggpack"), and `eggfetch-core` resolved from 0.2.2 to 0.4.0.

**That is a lead, not a cause.** It has not been established that the
transport upgrade is responsible, and this plan does not assert it. The
upstream crates are not this repository's code, and the same upgrade is
present on the four targets that pass.

**Why Windows and only Windows.** The v0.2.16 binary's dry-run passes on
the other four hosted targets in both runs, and passes locally on macOS
(41 seconds, whole rehearsal green). Whatever the condition is, it is not
reproduced on those platforms, and a Windows-only defect cannot be gated by
a fixture that does not run on Windows.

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

## What is known, and what is not

| Question | Answer |
|---|---|
| Does it reproduce? | Yes — twice, on the same release and transition. |
| Is it Windows-only? | Yes among the five contracted targets and the two local hosts. |
| Is it in the dry-run path? | The *step* is the dry run; whether the dry-run path differs from the mutating path inside the updater is not established. |
| Which binary carries it? | The v0.2.16 asset, on the evidence of the v0.2.15 lane's 0.35 s. |
| Where does it block? | **Unknown.** |
| Does the transport upgrade cause it? | **Unknown.** It is the leading difference. |
| Are the declared timeouts applied on this path? | **Unknown.** |
| Does it affect the mutating path? | **Not established.** The mutating step completed in 1.4 s in both runs. |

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
   `fetch_metadata` (`src/update.rs:1131`) and then goes further; if it
   behaves differently, the difference is inside the updater rather than in
   the transport.
4. **Rebuild v0.2.16's `src/update.rs` against `eggup-*` 0.1.2 and re-run
   the Windows lane.** If the hang disappears, the transport upgrade is the
   cause; if it persists, the cause is in this repository's own code.

Experiments 1 and 4 are the cheapest and between them separate "the
release" from "the upgrade". Experiment 2 is the one that produces the
answer.

## Invariants

- **I1** The updater's safety gates are unchanged. The mutating path still
  refuses forbidden provenance before it asks the registry anything
  (`src/update.rs:1127`), and the dry run still mutates nothing
  (`src/update.rs:1175`).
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
  in this plan.
- **WP-B — Reproduce deterministically.** Experiments 1 and 3, plus a
  re-run of the Windows lane with the defect observed. A defect that
  reproduces twice by cancellation is not yet a reproduction.
- **WP-C — The remedy,** chosen by what WP-A and WP-B establish: a bound
  this repository owns, a version pin with its reason, or an upstream
  qualification record.
- **WP-D — The gate.** A regression check that runs on Windows, because a
  fixture that cannot run where the defect lives cannot gate it. That is
  the lesson of `scripts/check-fixture-portability.py` and of C012, and it
  is why a green `cargo test` on the local host is not evidence here.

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
  captured while it hangs.
- The Windows job that demonstrates the remedy, concluding **success** and
  not cancelled.
- The upstream issue or the version pin, with its reason recorded in
  `Cargo.toml`.
- The release that carries the fix, and the run identifier of the green
  Windows lane.
- A statement that the corrective remains **open** until a published release
  carries it.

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
