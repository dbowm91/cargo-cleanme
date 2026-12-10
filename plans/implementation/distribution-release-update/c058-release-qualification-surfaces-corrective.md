# C058 — The qualification surfaces cannot fail fast, cannot prove the shipped bytes, and nothing watches the qualified transport stack: corrective

Status: **proposed** — found by the C057 research on 2026-12-10. The defects
below are **observed in this tree**; the remedy is specified here, and
**WP-F is the one work package that has been implemented**: the v0.2.18
release exercise found the fifth defect below in the gate that runs it, and
repaired that gate in the same release pass. `AGENTS.md` §5 says a plan that
finds a defect writes a corrective rather than repairing it in place — that
rule is about the **product**, and what was repaired here is the CI harness
that qualifies it, which is a release-pass change of the kind this repository
has already made twice for this same workflow.

Repository baseline: `main` at `a8f5e6d` (v0.2.17, published).

Source roadmap: `plans/subsystems/distribution-release-update-roadmap.md`.

Related: [C057](c057-windows-update-dry-run-hang-corrective.md) — the open
corrective for the Windows updater hang, which this plan does not close and
does not compete with; the
[research record](research-c057-windows-update-hang.md), which derives the
four defects below from the tree and from the published upstream crates;
`docs/RELEASING.md` "Order of operations" and "Publication gate";
`.github/workflows/post-release-smoke.yml`;
`.github/workflows/windows-update-qualification.yml`; and
`scripts/post-release-smoke.sh`.

This is a **new** finding. It is not a fix for any existing §10 row.

## The finding

Four surfaces exist to catch a transport regression **before** publication.
None of them can do that job in the state this tree is in.

| | Defect | Where it lives |
|---|---|---|
| **D1** | The publication-gating smoke's updater invocation is **unbounded**. A hang therefore costs the whole 60-minute job timeout and produces one line of log. | `scripts/post-release-smoke.sh`, the mutating and dry-run steps |
| **D2** | The automatic lane **cannot speak about the release it fired for**: the rehearsal's binary under test is the *previous* release's asset. | `scripts/post-release-smoke.sh`, the premise block |
| **D3** | The qualification **captures nothing about the stuck process**: on the bound's expiry it stops the job and reports only the expiry. Whether the updater's own process is terminated with the job is not established, and nothing inspects it either way. | `.github/workflows/windows-update-qualification.yml` |
| **D4** | **Nothing watches the qualified transport versions.** The manifest's caret requirements admit a different, unqualified stack, and a routine `cargo update` moves to it. | `Cargo.toml:98-100`, and the absence of any gate |
| **D5** | The qualification **rejects the updater's third dry-run outcome**, so the pre-publication gate cannot be satisfied by any version-bumped release: before publication the built binary is newer than the published one by construction, and the only answer the updater can give is *this build is newer than the published release; refusing to downgrade it*. The gate accepted only *already current* and *a candidate is available*. | `.github/workflows/windows-update-qualification.yml` |

**D1 and D2 are why the v0.2.16 and v0.2.17 Windows lanes were uninformative
rather than diagnostic.** Each lane printed its banner and then sat until the
runner cancelled it, and what came back was a job status — not a finding.

**D3 is why the mechanism behind the hang is still unknown.** The
qualification's own 150-second bound proves that a hang is detectable. It
does not prove where it is, and the one thing that could have — the state of
the stuck process — is never inspected: the workflow stops the job, removes it,
and throws. The capture has to happen while the process is still there, because
a capture that runs after the teardown is a capture of nothing.

**D4 is why the remedy can be undone by an ordinary dependency update.** The
stack that v0.2.17 qualified is held in place by `Cargo.lock`, not by
`Cargo.toml`, and nothing in the tree fails when it moves.

## What is observed, and what is not

**Observed.** Every statement below was read out of this tree on 2026-12-10:

- the smoke runs the updater as a bare command substitution —
  `update_output=$("$SELF_BIN" update --config … --no-progress 2>&1)` —
  with no bound, and the job that hosts it declares `timeout-minutes: 60`
  (`.github/workflows/post-release-smoke.yml:154`);
- the rehearsal's premise is the *FROM* asset: it is downloaded, proved
  against its published sidecar, and copied into the installation, and that
  copy is the binary the mutating step then runs;
- the qualification runs the updater inside a `Start-Job`, waits with
  `Wait-Job -Timeout $bound`, and on expiry calls `Stop-Job` and
  `Remove-Job -Force` before it throws. The updater's output was inside the
  job and was never collected, and **nothing inspects the updater's
  process** — not its threads, not its sockets, not its children;
- `Cargo.toml:98-100` declares `eggup-acquisition = "0.1.2"`,
  `eggup-core = "0.1.2"`, `eggup-eggfetch = "0.1.2"` — caret requirements,
  which admit 0.1.3 — and `cargo update --dry-run` on this tree reports that
  it would move all three to **0.1.3** and add `self-replace v1.5.1`;
- `eggup-core` 0.1.3 is the release that first declares `self-replace`, a
  **Windows-only** dependency, and `eggup-eggfetch` 0.1.3 is the release that
  introduced the adapter's cached thread-local runtime;
- a full grep for `eggup` outside `Cargo.toml` finds exactly one line, a
  comment in the qualification workflow's own header. **No gate asserts the
  resolved transport versions.**
- the qualification accepts **two** of the **three** outcomes the updater
  documents for a dry run — *already at the latest stable version*
  (`src/update.rs:361`) and *… available for …* (`src/main.rs:218`) — and not
  the third, *this build (X) is newer than the published release (Y); refusing
  to downgrade it* (`src/update.rs:367`);

**Not observed.** Several things that would be easy to assume:

1. **None of these four defects is the cause of the hang.** They are the
   reason the hang was *uninformative*. The cause is still unknown, and
   [C057](c057-windows-update-dry-run-hang-corrective.md) owns that question.
2. **It is not established that a bound would have caught the hang sooner.**
   The qualification's 150-second bound did catch it. The smoke's absence of
   one is what turned a hang into an hour of silence.
3. **It is not established that the Windows SDK's debugger is present on the
   hosted image.** The capture procedure in WP-C therefore has to prove it
   before it uses it, and degrade when it is absent.
4. **It is not established that 0.1.3 is bad.** It is a different
   configuration from the one that was qualified, which is all that D4
   says. Whether it hangs is C057's bisect to answer.
5. **It is not established what stopping the job does to the updater's own
   process.** `Stop-Job` and `Remove-Job -Force` are the observable facts;
   what they do to a grandchild process is not, and the capture therefore
   has to run while the process is still there.

## Why it matters, and how much

v0.2.16 shipped a transport upgrade that no pre-publication check had
qualified. The defect the artifact carried was found **after** the artifact
was public, twice, on the 60-minute job timeout. The remedy shipped as a pin
in v0.2.17, and the mechanism was never identified — because the surfaces
that could have identified it were built to fail rather than to observe.

So the cost is not one release's defect. It is that the next one will have
the same shape: a transport change that no gate qualifies, a lane that hangs
for an hour, and a cancellation where a finding should be. This plan makes
that recurrence cheap: a bound that fails in minutes, a lane that speaks
about the shipped bytes, a capture that names the site, and a gate that
fails the build the moment the transport moves.

## What is known, and what is not

| Question | Answer |
|---|---|
| Does the smoke bound the updater? | **No.** The job timeout is the only bound. |
| Can the automatic lane assert anything about the release it fired for? | **No.** The binary under test is the previous release's asset. |
| Does the qualification report the stuck process's state? | **No.** It stops the job and reports the bound's expiry; what becomes of the process is not established. |
| Can a routine `cargo update` move the transport off the qualified configuration? | **Yes.** The manifest admits 0.1.3 and the dry run says it would move there. |
| Does any gate notice? | **No.** The only mention of the transport versions outside `Cargo.toml` is a comment. |
| Is any of this the cause of the Windows hang? | **Unknown, and not claimed.** |
| Is the shipped v0.2.17 stack still the qualified one? | **Yes**, in this tree: `Cargo.lock` holds 0.1.2 and the tree is clean. |
| Can the pre-publication qualification pass for a version-bumped release? | **Not before the v0.2.18 repair** — the gate rejected the only outcome that was reachable, and the release exercise proved it (run `48649999580`). **Yes** after it. |

## Trial evidence (2026-12-10)

Two of the five work packages were trialled before this plan was written, in
a scratch worktree, against the committed tree at `393e971`. Nothing was
landed: the trial is evidence about the remedy, not an implementation of it.

**WP-D, the exact pin.** With the three requirements changed from `"0.1.2"`
to `"=0.1.2"`, `cargo update --dry-run` reports **"Locking 0 packages"**. With
the caret requirement restored, the same command reports:

```
    Updating eggup-acquisition v0.1.2 -> v0.1.3 (available: v0.2.2)
    Updating eggup-core v0.1.2 -> v0.1.3 (available: v0.2.2)
    Updating eggup-eggfetch v0.1.2 -> v0.1.3 (available: v0.2.2)
      Adding self-replace v1.5.1
```

The pin holds the stack; the caret does not.

**WP-D, the version gate.** A prototype `scripts/check-transport-versions.py`
was written and exercised. It fails with a named reason when a requirement is
a caret, when the lock resolves a transport crate to another version, and
when `self-replace` appears in the lock; it passes on the qualified stack;
and its `--self-test` feeds it a known-bad sample and requires a failure. The
prototype is not in this tree — it is the shape WP-D should take.

**WP-A, the bound.** A prototype `scripts/run-bounded.py` was written and
exercised. It exits **124** with a message naming the bound when the command
outlives it, and returns the command's own exit code when the command fails,
so the two are not confused. On expiry it signals the child's whole process
**group**, and the self-test proves the group is reaped: with the group kill
removed, the self-test fails on exactly that assertion.

One finding the trial produced that this plan did not anticipate: the bound
**cannot** be GNU `timeout`. The rehearsal runs on macOS, Linux and Windows
runners, and `timeout` is a coreutils program that a stock macOS or Windows
runner does not have. The bound has to be either a Python helper or a
hand-rolled watchdog. A Python helper is what the prototype is.

**Not trialled.** WP-B needs a published release to exercise the shipped
asset, and WP-C needs the hosted Windows runner to capture a process that is
actually stuck. Neither is reachable from this tree. Nothing here has been
qualified on Windows, and no claim about the hang is made or implied.

**The release exercise found a fifth defect.** Dispatching this plan's own
qualification against `v0.2.18` — the step the release procedure requires —
failed on run `48649999580`, and not on a hang: the transport returned in
**one second** with the updater's third documented outcome, and the gate
threw "the dry run returned in 1s without reporting a version-authority
outcome". That outcome is D5, and the gate was repaired in the same release
pass; see WP-F.

## Work packages

- **WP-A — Bound the updater invocations, and say what the bound was.** Every
  invocation of the updater in `scripts/post-release-smoke.sh` and in the
  qualification workflow gets a bound, and the bound is one documented
  constant rather than a per-platform guess. On expiry the harness must
  **fail** — never skip — with a message that distinguishes *the updater did
  not return within the bound* from *the updater failed*, because those are
  different findings and a closure record must not confuse them. The bound
  has to be generous relative to the slowest legitimate update, which
  downloads a ten-megabyte asset.
- **WP-B — Prove the shipped bytes in the automatic lane.** The smoke already
  downloads the *TO* asset; a new leg runs **that** asset's `update --dry-run`
  and asserts the already-current report. It costs one lookup, it needs no
  new download, and it makes the automatic lane say something about the
  release it fired for. The *mutating* path of the TO asset cannot be
  exercised until a later release exists; the transition to it will.
- **WP-C — Capture the process state when the bound expires.** Replace the
  `Start-Job`/`Wait-Job` pair with `Start-Process -PassThru`, so the child's
  PID is known; on expiry, capture the process **while it is still running**, and only
  then stop the job: the socket state
  (`Get-NetTCPConnection`), the process tree, the CPU and thread count, and
  the thread stacks where a debugger is available. The debugger's presence
  has to be **proved** (`Test-Path`) and the capture has to **degrade** when
  it is absent, because a procedure that assumes a tool it has not proved
  fails at the moment it is most needed. The capture belongs in the run's
  summary and as an uploaded artifact, so that a later reader can re-read it.
- **WP-D — Make the qualified stack exact, and gate it.** `Cargo.toml` gets
  exact requirements — `=0.1.2`, or whichever version C057's bisect proves —
  so a `cargo update` cannot move the transport. And a new guard,
  `scripts/check-transport-versions.py`, asserts the resolved versions of the
  transport crates in `Cargo.lock`, so that a change to them **fails the
  build** instead of waiting to be found on a Windows runner after
  publication. It ships with a `--self-test`, as every guard in `scripts/`
  does.
- **WP-E — Name the new checks in the procedure.** `docs/RELEASING.md` and the
  release skill gain the bounded smoke and the version gate. The procedure
  text itself is [C036](../artifact-discovery-cleanup/c036-cli-surface-truthfulness-and-documentation-drift-corrective.md)'s
  home — its D-series — and not this plan's; this plan states the
  requirement, and C036 records the correction when it is made.
- **WP-F — Accept every outcome the updater can give, and prove the repair in
  both directions.** The qualification accepts all three of the updater's
  documented dry-run outcomes, because each of them is evidence that the
  lookup reached the authority — including the third, which is the only one
  reachable before a version-bumped release is published. The gate also takes
  a `source_ref` input, so a gate repaired after a tag was cut can qualify
  **that tag's tree**, and so the repair can be proved against a tree that
  still carries the hanging stack. **Implemented in the v0.2.18 release
  pass**: the passing direction against `v0.2.18`, the failing direction
  against the pre-pin tree.

## Invariants

- **I1** The product is untouched. Every change here is in `scripts/`,
  `.github/workflows/`, `Cargo.toml`'s version requirements, and the plan
  corpus. Nothing in `src/` changes, and nothing about what `cargo cleanme`
  does changes.
- **I2** The smoke never skips. A bound that expires is a failure. A harness
  that skips must never look like a harness that passed, in the lane or in
  the record.
- **I3** No third-party download in a gating lane. The qualification
  contacts crates.io by design; the capture must not add a *download* of a
  tool, because that makes the gate depend on another party's uptime. What
  the hosted image already has is used, and its absence is handled.
- **I4** No new production spawn site. The capture runs in CI, not in the
  product.
- **I5** No new flakiness in a publication-gating lane. The bound is set
  above the slowest legitimate update and is one documented number. A bound
  that turns a slow runner into a red release is a defect, not a trade.
- **I6** The qualification workflow stays **dispatch-only**. It contacts a
  third party, and a lane that did that on every commit would make ordinary
  CI depend on crates.io's uptime. This plan changes what the surfaces can
  do; it does not make the qualification automatic.
- **I7** The published crate's behaviour is not changed by any of this. The
  harness is not shipped, and the smoke's assertions are assertions about
  the published artifacts, never about the harness.

## Stop conditions

- If C057's bisect names a transport version, WP-D's exact pin follows that
  version rather than 0.1.2, and the gate is what holds it there.
- If the Windows SDK's debugger cannot be proved present on the hosted image,
  WP-C's symbol-bearing capture is dropped and the address-level capture
  stands. That is a reduction in the evidence, not a stop.
- If the bounded smoke turns out to be flaky at any bound that is generous
  enough for a legitimate update, the bound is raised — the smoke is never
  made to skip to protect the bound.

## Closure evidence required

- A deliberately hung updater that makes the bounded harness fail **in the
  bound**, not in the job timeout, with a message that names the bound and
  distinguishes it from a failure.
- The WP-A bound's own behaviour proved by a `--self-test` in the style every
  other guard in `scripts/` uses.
- The WP-B leg visible in an automatic lane's log, with its outcome, for a
  release whose TO asset is published.
- A capture produced by a run whose updater was made to hang: the socket
  state, the process tree, the CPU and thread count, and the thread stacks
  where the debugger was proved present — uploaded as an artifact.
- `scripts/check-transport-versions.py` failing on a lock that moves the
  transport, passing on this tree's lock, and its `--self-test` feeding it a
  known-bad sample and requiring a failure.
- `Cargo.toml` carrying the exact pin, and `cargo update --dry-run` reporting
  no movement of the transport crates.
- The procedure and the release skill naming the new checks.

## Handoff notes

- **This plan does not close C057 and does not identify the hang's site.** It
  makes the next occurrence diagnosable. The bisect that would answer C057's
  question is specified in the
  [research record](research-c057-windows-update-hang.md) §4 as five
  *published* stacks — each reachable with three version pins and no change
  to this crate's source — and WP-C is what gives that bisect somewhere to
  put its evidence.
- **WP-D is the cheapest work package and the one that stops the
  recurrence.** The other three make the next occurrence cheap to diagnose.
  If only one of them is done, it should be that one.
- **Nothing here changes the product.** The bound and the capture are in CI;
  the pin is in `Cargo.toml`; the gate is a new script. A reader looking for
  a user-visible change will not find one, and that is the point.
- **The publication gate grows a condition.** When the procedure names the
  bounded smoke and the version gate, the publication gate has one more
  condition than it had — the same shape as the change C036 D102 made when
  the Windows qualification was added. The count of conditions is a
  hand-written sentence, so it must be corrected in the same pass.
- **The stacked evidence is the point.** D1-D4 are four small defects that
  together cost one release an hour of silence and one correctable problem
  its mechanism. The next transport upgrade will look exactly like the last
  one did; what this plan changes is that the surfaces will notice, will
  fail quickly, and will say what they saw.