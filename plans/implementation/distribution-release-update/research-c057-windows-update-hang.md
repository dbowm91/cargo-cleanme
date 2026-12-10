# C057 research — what it takes to correct the Windows updater path

Status: **research record**, 2026-12-10. It is not a corrective, it does not
close anything, and it does not change a published artifact. It is the
companion to [C057](c057-windows-update-dry-run-hang-corrective.md), which
stays **open**: the remedy shipped in v0.2.17, the mechanism behind the hang
was never identified, and this record does not identify it either.

Two questions are answered here. **What the upstream difference actually is**
— now derivable from the published crates rather than inferred from a lock
file — and **what it would take to correct the path** rather than pin it. The
question C057 asks and this record does **not** answer is *where the process
blocks*; that needs a Windows run with the process observed, which §5
specifies.

**How to read the upstream citations.** Paths of the form
`eggfetch-core-0.4.0/src/pool.rs` are the crates.io registry sources under
`~/.cargo/registry/src/index.crates.io-*/`, read at the exact versions named.
They are not in this repository, so this repository's `file.rs:N` convention
does not apply to them; the line numbers are given because the crates are
immutable once published and the line numbers are stable within them.

---

## 1. The findings, in the order they change the plan

1. **There is no forward fix.** `eggfetch-core 0.4.1` — the only release
   published after the one that hangs — has a **byte-identical `src/`** to
   0.4.0. `eggup-eggfetch`'s newest published version is 0.2.2, the one that
   hangs. No upgrade inside the published line can correct this. The only
   available directions are backwards pins, or an upstream change.
2. **The dependency graph is not the difference.** `eggfetch-core` 0.2.2 and
   0.4.0 declare an identical dependency set. The only dependency added
   anywhere in the eggup subtree is `self-replace`, a **Windows-only**
   dependency of `eggup-core`, and it entered at `eggup-core` **0.1.3** —
   not at 0.2.x. The difference is upstream *source*: the five crates grow by
   **6,371 lines** between the two stacks — `eggup-core` +2,708,
   `eggfetch-core` +3,405, `eggup-acquisition` +217, `eggup-eggfetch` +41,
   `eggfetch-http-connect` unchanged.
3. **The deadline is applied in both stacks.** Both adapter versions call
   `.timeout(effective)` on the request (`eggup-eggfetch-0.1.2/src/lib.rs:254`
   and `:337`; `eggup-eggfetch-0.2.2/src/lib.rs:296` and `:378`).
   cargo-cleanme's own contribution to the bound is two `Duration`s
   (`src/update.rs:108-109`). A 120-second wall-clock bound that does not
   fire inside a 60-minute job therefore points at a **blocking call inside
   the runtime** — a tokio deadline cannot fire while the executor thread is
   stuck — rather than at a missing deadline.
4. **The engine's structural change is in 0.3.0, not 0.4.0.**
   `pipeline/hop.rs`, `pipeline/custom_dialing.rs` and `transport/datagram.rs`
   arrive in 0.3.0 (about 2,900 lines); 0.4.0 adds `native_request.rs` (about
   540 lines). A bisect over the *published* stacks therefore separates "the
   engine changed" from "the engine changed again", at the cost of one
   dispatch per row.
5. **The shipped pin is a lockfile pin, not a manifest pin.** The manifest
   says `eggup-acquisition = "0.1.2"`, `eggup-core = "0.1.2"`,
   `eggup-eggfetch = "0.1.2"` (`Cargo.toml:98-100`) — caret requirements,
   which admit 0.1.3. `cargo update --dry-run` on this tree reports that it
   would move all three to **0.1.3** and add `self-replace v1.5.1**. Nothing in
   `scripts/` or `.github/workflows/` watches those versions. A routine
   dependency update silently re-qualifies nothing and moves the transport.
6. **The harness cannot produce the evidence that would close this.** The
   smoke's updater invocation is unbounded, so a hang costs a 60-minute job
   and yields no process state; and the rehearsal's binary under test is the
   *previous* release, so the lane that is meant to prove the new release can
   only ever exercise the old one.

---

## 2. What is established

### 2.1 The regression window is one upstream bump

cargo-cleanme v0.2.15 (published 2026-11-13) shipped:

| Crate | v0.2.15 | v0.2.16 | v0.2.17 |
|---|---|---|---|
| `eggup-acquisition` | 0.1.2 | 0.2.2 | 0.1.2 |
| `eggup-core` | 0.1.2 | 0.2.2 | 0.1.2 |
| `eggup-eggfetch` | 0.1.2 | 0.2.2 | 0.1.2 |
| `eggfetch-core` | 0.2.2 | 0.4.0 | 0.2.2 |
| `eggfetch-http-connect` | 0.2.2 | 0.4.0 | 0.2.2 |

v0.2.16 and v0.2.17 were both published on 2026-12-09; the upstream stack
v0.2.16 shipped (`eggup-eggfetch` 0.2.2, published 2026-11-22) had been
available for seventeen days and was never qualified on Windows.

### 2.2 The dependency graph is not the difference

`eggfetch-core` 0.2.2 and 0.4.0 declare the same twenty-three dependencies:
`base64`, `bytes`, `eggfetch-http-connect`, `futures-core`, `futures-util`,
`getrandom`, `http`, `http-body`, `http-body-util`, `httpdate`, `hyper`,
`hyper-rustls`, `hyper-util`, `pem-rfc7468`, `percent-encoding`,
`pin-project-lite`, `rustls`, `rustls-native-certs`, `thiserror`, `tokio`,
`tokio-rustls`, `tower-service`, `url`, `webpki-roots`. The `hyper`, `rustls`
and `tokio` versions are the same in both locks.

The one addition is `self-replace`, declared by `eggup-core` as
`[target."cfg(windows)".dependencies.self-replace] version = "1.5"`. It is
absent from `eggup-core` 0.1.2 and present in **both** 0.1.3 and 0.2.2.
`self-replace` is the crate that swaps a running executable — it is used by
the *replacement* transaction, not by the version-authority lookup. Its
arrival is therefore relevant to the mutating path on Windows, and it is not
the lookup's mechanism. It matters here for a different reason: it marks
0.1.3 as the first release that changes the Windows dependency surface at
all.

### 2.3 The direct seam: what actually changed in `eggup-eggfetch`

`eggup-eggfetch` is the crate cargo-cleanme calls. Between 0.1.2 and 0.2.2:

- **The runtime handling changed.** 0.1.2 built a fresh current-thread tokio
  runtime per call (`lib.rs:223`); 0.2.2 caches one per calling thread in a
  `thread_local!` and reuses it, and `block_on` returns a `Result` instead of
  panicking on a runtime-build failure. **The same change arrived at 0.1.3**
  (published 2026-10-06), which is the version a routine `cargo update`
  selects today.
- **The error mapping was retyped.** `map_fetch_error` takes `u64` instead of
  `Option<usize>`, and `eggup-acquisition` 0.2.0 retyped `AcquisitionError::Io`
  from a tuple variant to `Io { operation, source }`.
- **The request deadline is still applied** in both versions, at the same two
  call sites.

Nothing else in the adapter's source differs materially.

### 2.4 The engine: `eggfetch-core` 0.2.2 → 0.4.0

| File | 0.2.2 → 0.4.0 |
|---|---|
| `client/connectors.rs` | **identical** — same `GaiResolver`, same standard connector |
| `transport/connect_timeout.rs` | **identical** |
| `timeout.rs` | documentation, plus one nuance: the read budget now also covers the response-header wait on the Hyper and UDS routes |
| `pool.rs` | pool keys are derived from a shared `HttpOrigin` instead of a scheme/host/port tuple |
| `client/routes.rs` | an `advanced-routing`-gated direct-route builder is added — **not** compiled in this crate's feature set (`http1`, `tls-rustls`, `tls-native-roots`, `proxy`) |
| `pipeline/hop.rs` | **new in 0.3.0** — the shared first-hop builder, now used by `lean.rs`, `redirect.rs` |
| `pipeline/custom_dialing.rs` | **new in 0.3.0** — an incompatibility ladder that *rejects* combinations; it is not a dialer |
| `transport/datagram.rs` | **new in 0.3.0** |
| `native_request.rs` | **new in 0.4.0** — the URL-free native builder |

So the engine's structural change is concentrated in **0.3.0**, with 0.4.0
adding a parallel native request path.

### 2.5 There is no forward fix upstream

`eggfetch-core` 0.4.1 was published 2026-11-24. Its `src/` tree is
**byte-identical** to 0.4.0's — checked with `diff -rq` over the whole `src/`
directory — and the release differs only in the version number, a README
section about free-threaded Python, and two test files.
`eggfetch-http-connect` 0.4.1 is the same story: its `src/` is byte-identical
to 0.4.0's. `eggup-eggfetch`'s newest
published version is 0.2.2 — the one that hangs — and its changelog records
that 0.2.2's own change was the upgrade of the implementation dependency to
`eggfetch-core ^0.4.0`.

**Consequence.** A later patch release cannot fix this by taking a newer
upstream version, because no newer upstream version exists with a different
engine. Either the engine is pinned back, or the fix has to happen upstream.

### 2.6 Both paths make the same network call

`src/update.rs:1137` — `run()` fetches the registry metadata **before** it
decides anything, on both paths. The mutating path passes the provenance gate
at `src/update.rs:1133-1134` and then makes that same call; the dry-run path
returns at `src/update.rs:1181-1183` after that same call. The code says so
itself: "`--dry-run` deliberately still looks up the version authority"
(`src/update.rs:1117-1119`).

This is why a defect in the lookup hangs both paths, and it is consistent with
everything observed: the v0.2.17 Windows lane stopped at the *mutating* step,
not at the dry-run step.

### 2.7 The declared bounds did not fire

The updater declares `CONNECT_TIMEOUT` = 10 s (`src/update.rs:108`) and
`TOTAL_TIMEOUT` = 120 s (`src/update.rs:109`), hands both to the transport
(`src/update.rs:983`) and repeats them in the per-fetch limits
(`src/update.rs:993-998`). The adapter turns them into a request deadline and
applies it (`.timeout(effective)`). The observed behaviour is a process that
did not return within a 60-minute job timeout.

Two readings survive that, and both are upstream:

- **(i)** the hang is inside a **blocking** call made from the runtime's own
  thread, where a tokio deadline cannot fire because the executor is stuck;
- **(ii)** the path taken did not carry the deadline the adapter applied.

Reading (i) is the one that fits a Windows-only failure best, because a
blocking resolver or a blocking socket call is where a platform difference
would show up.

---

## 3. The hypothesis set

| # | Hypothesis | What would confirm it | What would kill it |
||---|---|---|---|
| **H1** | The engine: `eggfetch-core` ≥ 0.3.0 — the hop/pool/proxy restructure | the 0.2.1 adapter with the 0.3.0 engine hangs; the 0.2.0 adapter with the 0.2.2 engine does not | the 0.2.1/0.3.0 row passes and only 0.2.2/0.4.0 hangs |
| **H2** | The adapter's cached thread-local runtime (`eggup-eggfetch` ≥ 0.1.3) | the 0.1.3 row hangs with the 0.2.2 engine | the 0.1.3 row passes |
| **H3** | The acquisition seam's retyped error (`eggup-acquisition` 0.2.0) | the 0.2.0 adapter row hangs | that row passes — and the retype is a compile-time change with no plausible runtime mechanism, so this hypothesis is weak a priori |
| **H4** | A Windows-specific factor the newer engine happens to expose — native root loading through `schannel`, IPv6 connect behaviour, pooled idle reuse, proxy environment | the same tree passes on Linux/macOS and fails on Windows *with the stack held constant*; the capture in §5 shows the site | the capture shows the block is in ordinary upstream code with no platform-specific branch |
| **H5** | The environment, not the stack — a runner-side network or DNS condition | the same stack fails on some dispatches and passes on others | the 0.2.16 stack fails on **three of three** hosted Windows runs and the 0.1.2 stack passes on **three of three** |

**H5 is the weakest hypothesis and it is the one the evidence already pushes
hardest against**: the 0.2.16 stack cancelled in every hosted Windows run
(runs `48252094707`, `48261143670`, `48318136453`), and the 0.1.2 stack passed
every time it was exercised (`48307252722`, `48328000810`, `48332689950`).
The qualification's negative case (`48306240748`) is the 0.2.2 stack failing
on demand. Four Windows dispatches, one stack, one outcome each way — that is
a stack effect, not a coin.

---

## 4. The bisect: five published stacks

Every row below is a configuration that **exists on crates.io**, so each row
is reachable by changing three version requirements and refreshing the lock —
no patching, no vendoring, and **no change to cargo-cleanme's own source**.
That last point is verified, not assumed: `eggup-core` 0.1.2, 0.1.3 and 0.2.2
all publish `Error::Io { operation, source }`, and all three expose
`hash_file` and `parse_sha256_sidecar`, which is what `src/update.rs` uses.

| Row | `eggup-acquisition` | `eggup-core` | `eggup-eggfetch` | `eggfetch-core` resolves to | The variable it isolates |
||---|---|---|---|---|---|
| **S1** | `=0.1.2` | `=0.1.2` | `=0.1.2` | 0.2.2 | the proven-good baseline (v0.2.15 and v0.2.17) |
| **S2** | `=0.1.3` | `=0.1.3` | `=0.1.3` | 0.2.2 | **what a routine `cargo update` does today**: the cached runtime, and the first release with the Windows-only `self-replace` |
| **S3** | `=0.2.2` | `=0.1.3` | `=0.2.0` | 0.2.2 | the 0.2.x acquisition seam and the 0.2.0 adapter, with the **old** engine |
| **S4** | `=0.2.2` | `=0.2.2` | `=0.2.1` | 0.3.0 | the engine's **0.3.0** restructure |
| **S5** | `=0.2.2` | `=0.2.2` | `=0.2.2` | 0.4.0 | the hanging stack (v0.2.16) — the negative control, already measured |

The requirement strings come from each crate's own manifest: `eggup-eggfetch`
0.1.2 and 0.1.3 require `eggfetch-core "0.2.0"`; 0.2.0 requires
`"0.2.0"`; 0.2.1 requires `"0.3.0"`; 0.2.2 requires `"0.4.0"`. Cargo's caret
rule resolves each to the highest 0.x.y in that series, and the local registry
cache already holds every version named above.

**Reading the result.**

- S4 hangs, S3 passes → the cause is in the engine's 0.3.0 restructure.
- S4 and S3 pass, S5 hangs → the cause is in the engine's 0.4.0 delta.
- S3 hangs → the cause is in the adapter or the acquisition seam, not the engine.
- S2 hangs → the cause is in the step a routine `cargo update` takes, and the
  shipped remedy is one dependency update away from the defect.
- S2, S3, S4 all pass → the cause is in the 0.2.2/0.4.0 combination only, and
  the next bisect is inside the engine.

**Cost.** Three dispatches of the qualification workflow that already exists,
one per unknown row, each a Windows runner and a release build. The
qualification's own bound is 150 s by default, so a hanging row fails in
about three minutes and a passing row succeeds in about one.

**Caveat that the plan must carry.** Each hosted dispatch lands on a *fresh*
runner, so the bisect cannot by itself separate a stack effect from a runner
effect. Mitigations: (a) repeat every row at least twice; (b) run the negative
control (S5) again in the same window as the unknown rows, so a runner-side
change would show up as S5 flipping; (c) keep S1 as a positive control in
every window.

---

## 5. The missing evidence: observing the process on Windows

C057's closure evidence asks for "the Windows job that demonstrates the
defect, **with the process state captured while it hangs**", and that is
still unmet. The qualification workflow already has the right shape — it runs
the updater in a `Start-Job` and waits with `Wait-Job -Timeout $bound` — but
on expiry it calls `Stop-Job` and then throws. The workflow's own output
reports only the expiry: nothing in it says what becomes of the updater's
process, and no capture is taken, so the state is not available afterwards
either.

**What has to change in the workflow.** Replace the `Start-Job`/`Wait-Job`
pair with `Start-Process -PassThru`, which yields the child's PID, and on
the bound's expiry capture the state **while the process is still running**.
In order of value:

| Capture | Command | What it settles |
|---|---|---|
| Thread stacks | `cdb.exe` — `cdb -p <pid> -c "~*k"` — if the Windows SDK's debugger is present on the runner; see the second prerequisite below | **the site.** Which function the main thread is in. This is the capture C057 asks for and the only one that can name the source line. |
| Socket state | `Get-NetTCPConnection -OwningProcess <pid>` | whether the process is stuck in `SYN_SENT` (never connected), `ESTABLISHED` (connected, waiting to read), or `CLOSE_WAIT` (peer closed) |
| Process tree | `Get-CimInstance Win32_Process -Filter "ParentProcessId=$pid"` | whether the updater spawned anything — the `self-replace` path spawns, and a spawn that blocks is a different defect |
| CPU and thread count | `Get-Process -Id <pid> \| Select-Object CPU,Threads` | spinning versus blocked |
| Proxy environment | `Get-ChildItem Env: \| Where-Object Name -match 'PROXY'`, `netsh winhttp show proxy` | whether a proxy is in play on that runner (H4) |
| Resolver behaviour | a one-line `Resolve-DnsName crates.io` on the same runner | whether name resolution is slow there (H4) |

A full dump (`cdb -p <pid> -c ".dump /ma <file>"`) is a better artifact than
a transcript of `~*k`, because it can be re-read later; the transcript is the
fallback when the dump cannot be taken.

**Two prerequisites worth stating.** First, the stacks must be built with
symbols: an MSVC Rust build emits a PDB beside the executable by default, but
the *published* asset's PDB is not distributed — so the symbol-bearing capture
is available for a source build, and for the published asset only the
addresses and the socket state are. Second, the capture must not depend on
anything downloaded at run time: the qualification lane is a publication gate
and adding a third-party download to it would make the gate depend on that
party's uptime. The Windows SDK's debugger —
`C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe` — is the
candidate, and **its presence on the hosted image is not established here**.
The procedure must therefore begin with a `Test-Path` that proves it, and
must degrade rather than assume: if the debugger is absent, the address-level
captures (socket state, process tree, CPU, thread count) still stand, and the
symbol-bearing capture has to come from a source build instead. A procedure
that assumes a tool it has not proved is a procedure that fails at the moment
it is most needed.

---

## 6. The harness corrections

### 6.1 The structural defect: the rehearsal tests the previous release

`scripts/post-release-smoke.sh` copies the **FROM** asset into place, and that
copy is the binary under test. The mutating step is therefore the *previous*
release's own self-update. This is correct rehearsal semantics — the point of
a transition test is that a real installation upgrades — but it has a
consequence that bit us twice:

- the lane that is supposed to prove the **new** release can only ever
  exercise the **old** one;
- when the old one is the defective one, the lane is blocked by the defect it
  was meant to find, and it reports a cancellation rather than a finding.

The v0.2.17 Windows lane is exactly that case, and §4.2 of the
[v0.2.17 receipt](../../closure/distribution-release-update/r036-status.md)
explains it.

**Correction 1 — prove the shipped bytes inside the smoke.** Add a leg that
runs the **TO** asset's `update --dry-run` and asserts the already-current
report, the same assertion the qualification makes. It is cheap (the asset is
already downloaded), it needs no network beyond the lookup itself, and it
makes the smoke say something about the release it was fired for. The
*mutating* path of the TO asset still cannot be exercised until a 0.2.18
exists — that transition will be the first.

### 6.2 The unbounded command

`scripts/post-release-smoke.sh` runs the updater as
`update_output=$("$SELF_BIN" update … 2>&1) || fail …`. There is no bound.
The job's `timeout-minutes: 60` is the only limit, so a hang costs an hour of
runner time and yields one line of log. That is the whole reason the v0.2.16
and v0.2.17 lanes produced so little: the failure mode was *silent and slow*.

**Correction 2 — bound the updater invocations, and fail fast with a reason.**
The bound has to be generous enough not to invent a new flaky failure in a
publication-gating smoke: the mutating step downloads a ten-megabyte asset,
so a bound of the order of ten minutes is safe, while the observed hang is
unbounded. On expiry the script must report **which** step was bounded and
**that it was bounded**, not "update failed" — a timeout and a failure are
different findings and the record must not confuse them.

**Correction 3 — capture the state on the bound's expiry.** The same capture
as §5, in the script rather than in the workflow, so that the *smoke* also
produces evidence when it is the thing that hangs. The script is bash and runs
under Git Bash on the Windows lane, so the capture has to be reachable from
there; on Windows the natural tools are the same `cdb.exe` and PowerShell
cmdlets, which means the script needs a Windows branch rather than a single
portable implementation.

### 6.3 What is already right

The qualification workflow is the part of the harness that works: it bounds
the lookup at 150 s, it fails rather than skips, it can exercise the published
asset rather than a source build, and it is named in the release procedure as
a publication-gate condition (C036 D102). The corrections above extend it
rather than replace it.

### 6.4 The gate that watches the stack

Nothing in `scripts/` or `.github/workflows/` checks which versions of the
transport stack are in the lock — the only mention of `eggup` anywhere in
either tree is a comment in the qualification workflow. That is how the
manifest's caret requirements came to admit 0.1.3 unnoticed.

**Correction 4 — make the qualified stack explicit and checked.** Two parts:

- the manifest must say `=0.1.2` (or whichever version the bisect proves),
  so that a `cargo update` cannot move the transport;
- a gate should assert the resolved versions of the transport crates, so that
  a change to them fails the build instead of waiting to be found on a
  Windows runner after publication. This is the same lesson as
  `scripts/check-selector-qualification.py` and
  `scripts/check-published-counts.py`: a value that decides behaviour should
  be checked by a script, not by prose.

---

## 7. What this record does not establish

- **It does not name the site.** Every statement about *where* the process
  blocks is a hypothesis until a Windows run captures the stack (§5). Nothing
  in this record is evidence that any particular line is guilty.
- **It does not prove that the 0.1.2 stack is the right long-term pin.** S1 is
  the only configuration *proven* on the Windows runner, and it is proven by
  three passing runs — not by an understanding of why it passes.
- **It does not establish that the defect is gone.** The v0.2.17 artifact's
  *mutating* path has still never run on Windows; only its lookup has.
- **It does not exonerate the runner.** §4's caveat stands: hosted dispatches
  use fresh runners, so repetition and a control in every window are part of
  the method, not an optional extra.

## 8. The order the work should take

1. **Make the stack exact and add the gate** (§6.4). Small, independent of
   every hypothesis, and it stops the shipped remedy from drifting. Do this
   first: the other steps need the tree to stay where it is.
2. **Run the bisect** (§4), three dispatches, with the controls repeated. This
   is the cheapest step that produces a *fact* rather than a hypothesis.
3. **Capture the process** (§5) on whichever row hangs. This is the step that
   names the site, and it is what C057's closure evidence actually asks for.
4. **Correct the harness** (§6.1-6.3): the TO-asset leg, the bounded
   invocations, the capture in the script. Independent of the bisect's
   outcome, and it is what makes the next occurrence cheap to diagnose.
5. **Decide the correction** on the evidence from steps 2 and 3: a pinned
   engine, an upstream issue, or a bound this repository owns.

Step 5 is deliberately last. Steps 1 and 4 do not depend on the mechanism,
and doing them first means that whichever hypothesis wins, the next hang is
diagnosed in minutes instead of an hour, with a stack.
