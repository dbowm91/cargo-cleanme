# cargo-cleanme v0.2.18 — release record

Release record for the **twenty-sixth** published crate version, and the
first one whose purpose was to exercise the publication path itself. The
product did not change: the published crate differs from v0.2.17 in exactly
three files — `Cargo.toml`, `Cargo.lock` (both the version string) and
`CHANGELOG.md` (the new section). `src/**`, `config.toml`, `README.md`
and both licences are byte-identical to v0.2.17's.

The release earned its tag by finding a defect in the gate that decides
whether a release may be published at all: the Windows update qualification
rejected the updater's third documented dry-run outcome, so the step the
publication procedure requires was **unsatisfiable for every release**. The
gate was repaired before publication, in its own commit on `main`, and proved
in both directions.

| | |
|---|---|
| Version | 0.2.18 |
| Tag | `v0.2.18` at `f53dd2246d1f9ddf2066e237f9a5980d6c10fcd8` |
| GitHub release | published 2026-12-10T22:09:26Z, immutable, 15 assets, attested (`pkg:github/dbowm91/cargo-cleanme@v0.2.18`, 15 asset digests) |
| crates.io | published 2026-12-10T22:09:56Z, sha256 `97d1bf7d46215f440f54773640c611cacdc9a0cba0ca2b9a3a4318ce5b063e48`, 484,795 bytes, not yanked |
| Eggpack candidate build | `48649992958` — success, `head_sha=f53dd22` (after one re-run — §4.1) |
| Staged-release validation | `48659063267` — success, "PASSED: the staged draft matches the release contract" |
| CI on the release commit | `48649967377` (tag lane) and `48649971830` (main lane) — green each; drift guard `48649971729`, selector qualification `48649967340` |
| Windows update qualification | `48654087947` — success, "returned after 1s"; the negative case `48654808277` — failure on the 150s bound, as designed — §3 |
| Local pre-release gate | `bash scripts/release-check.sh v0.2.18` → exit 0, 27 steps, "release-check: passed; no publication was performed" |
| Automatic smoke | `48659312882` — **success**, all five targets — §5 |
| Release commits | `393e971` (C058 and its research note), `093818f` (the C058 trial evidence), `f53dd22` (version bump, changelog, regenerated man pages, count prose), `eb9879d` (the qualification gate repair) |

Prior record: `r036` (v0.2.17).

## 1. Order of operations, as performed

| # | Step | Evidence |
|---|---|---|
| 1 | The release content was landed and CI was green | the C058 plan, its research note and the trial evidence — `393e971`, `093818f`; CI `48624506174` |
| 2 | The version was bumped to 0.2.18 with the changelog and every version reference | `f53dd22` |
| 3 | The tag was cut, then **the complete local gate** was run | `git tag -a v0.2.18` → `bash scripts/release-check.sh v0.2.18` → exit 0, 27 steps |
| 4 | The tag was pushed **before** the branch | `git push origin refs/tags/v0.2.18` → `git push origin main` — §7 |
| 5 | CI was green on both lanes | `48649967377` (tag), `48649971830` (main), plus the drift guard and the selector qualification |
| 6 | The Windows qualification was dispatched at the tag, and **failed on its own outcome** | `48649999580` — "the dry run returned in 1s without reporting a version-authority outcome" — §3.1 |
| 7 | The gate was repaired, and the repair was proved in both directions | `eb9879d`; `48654087947` (success) and `48654808277` (failure on the bound) — §3 |
| 8 | The Eggpack candidate build was dispatched against the exact tag | run `48649992958` — success, `head_sha=f53dd22` |
| 9 | The hosted staged-release validation was awaited | run `48659063267` — green, "PASSED: the staged draft matches the release contract" |
| 10 | The draft was inspected locally | 15 assets; `shasum -a 256 -c` 5/5 OK; the manifest binds `v0.2.18` to `f53dd2246d1f9ddf2066e237f9a5980d6c10fcd8`; both darwin binaries report `cargo-cleanme 0.2.18` |
| 11 | The validator's own summary was inspected | the `staged-release-validation-v0.2.18.zip` artifact — 15 assets, 5 sidecar digests, the manifest binding, and a real installer on the runner reporting 0.2.18 |
| 12 | The draft was published, with notes taken from the changelog | `gh release edit v0.2.18 --notes-file … --draft=false` → published 2026-12-10T22:09:26Z, immutable, 15 assets |
| 13 | The crate was published **from a detached worktree of the tag** | `git worktree add --detach /tmp/cargo-cleanme-publish v0.2.18` → `cargo publish --locked` → crates.io carries 0.2.18 (sha256 `97d1bf7d…3e48`, 484,795 bytes, not yanked) |
| 14 | The attestation was verified | `verify-release-attestation.py --tag v0.2.18` → immutable, valid, 15 asset digests |
| 15 | The rehearsal ran against the published releases | `scripts/post-release-smoke.sh` on two hosts — §6 |
| 16 | The automatic post-release smoke fired on `release: published` | run `48659312882` — success, all five targets — §5 |

## 2. Asset inventory

| Asset | Bytes | SHA-256 |
|---|---:|---|
| `cargo-cleanme-aarch64-apple-darwin` | 10,933,296 | `d42eb97c394bcead2a9bec78e9b3e5b0a3cee3930f714dcab46d4ab7c32f8cdc` |
| `cargo-cleanme-aarch64-unknown-linux-gnu` | 8,410,864 | `b2fbf15d1a1a84b56fce59ccaf246a691e0eb956b12f1d49ecb6a170276379e3` |
| `cargo-cleanme-x86_64-apple-darwin` | 11,466,152 | `7018d4902c5b3a12b7e170d7997e759537de05385089081d5ff685971dd9b60f` |
| `cargo-cleanme-x86_64-pc-windows-msvc.exe` | 10,109,952 | `66d64fa18f4c4e40a583ae750b4e280182e1f06bbf1b86e6dd4840ac3488cf14` |
| `cargo-cleanme-x86_64-unknown-linux-gnu` | 9,572,032 | `25cafda5ba8652c723a37417eab9ac19ab89715ca1b03c3c32424b55d15f147c` |
| `cargo-cleanme-aarch64-apple-darwin.sha256` | 101 | `ed7f8381db01064a35252c9f8cf2c5aa45d0a67ed34a12407952536b01ef1324` |
| `cargo-cleanme-aarch64-unknown-linux-gnu.sha256` | 106 | `cb6dc4fae52e925e2b9ce3e9978ade3ae0e12ab57c210ac8a29ecbeb92c4e26b` |
| `cargo-cleanme-x86_64-apple-darwin.sha256` | 100 | `3eb6f1f08b9ddf75ba9407878ccf7afad81d3bfe6a0fd99c3e242b72a37dbc2a` |
| `cargo-cleanme-x86_64-pc-windows-msvc.exe.sha256` | 107 | `cd5e4a52c559ef07f533bebb2396aca6ec5dfe55c7b6f2e36a5037ebb701f09e` |
| `cargo-cleanme-x86_64-unknown-linux-gnu.sha256` | 105 | `4aff376fadd20870a238860214d35900c2eec03cb8160ab7c4d64a7132ce2814` |
| `install-exact.ps1` | 4,711 | `b152156d67e466e3c04a4e22a9b2f2425d2ebf53d9c32d4afd9831c8b1dca0aa` |
| `install-exact.sh` | 6,901 | `d8fe1b88087afd0dde8bfa7359509e99e31673d7bfddcb2146c1372240489453` |
| `install.ps1` | 13,046 | `e8268523a32e2322cfba310fcca4a4c547dc6a9b8de7fb84cdd13030694cfc19` |
| `install.sh` | 24,808 | `cc59833b0a3c5c816c63ad85e359e81dafad802a62de2ea2deb4391100031eaa` |
| `release-manifest.json` | 1,341 | `8658cf046cbd80c091864101f5d5598ee4e0fecbcf38c951f269aaf925663583` |

The five binary digests are the ones the release manifest carries, and the
staged validation re-derived all five from the staged bytes independently of
the sidecars.

## 3. The finding: the publication gate rejected a working transport

This is the substantive result of the release. The Windows update
qualification is a **condition of the publication gate** — one of the five in
`docs/RELEASING.md` — and it was unsatisfiable.

### 3.1 What the gate rejected

Run `48649999580`, dispatched at the tag against the unrepaired workflow:

```
qualifying target/release/cargo-cleanme.exe with a 150s bound
returned after 1s
the dry run returned in 1s without reporting a version-authority outcome:
cargo-cleanme: this build (0.2.18) is newer than the published release (0.2.17)
```

The transport returned in **one second**. The gate called that a failure
because its outcome set held only two of the updater's three documented
answers. The third — *this build is newer than the published release, so the
updater refuses to downgrade it* — is the **only** outcome reachable before
a version-bumped release is published: the built binary is newer than the
published one by construction, and the updater can say so only after the
lookup has reached crates.io and read the published version.

So the gate was rejecting **evidence that the transport worked**, on every
release, and the publication step could not be satisfied without a defect.

### 3.2 The repair

`eb9879d` — `.github/workflows/windows-update-qualification.yml` accepts
the third outcome, and takes a new `source_ref` input, used as
`ref: ${{ inputs.source_ref || github.ref }}` on the checkout. That input
is what makes the repair *provable* rather than merely asserted: the repaired
workflow file can be run against any tree, so the same gate can be pointed at
a tree that hangs.

`docs/RELEASING.md` was updated in the release commit (`f53dd22`) to carry
the three-outcome table and the `-f source_ref=<tag>` repair path, so the
procedure now describes what was actually done.

### 3.3 The positive direction

Run `48654087947`, dispatched with `--ref main -f source_ref=v0.2.18` — the
repaired workflow file, the tag's tree:

```
qualifying target/release/cargo-cleanme.exe with a 150s bound
returned after 1s
outcome: this build is newer than the published release, and the lookup returned
```

**success**.

### 3.4 The negative direction

A repaired gate that accepts everything is not a gate. Run `48654808277`
was dispatched with the same repaired workflow and
`-f source_ref=780eedc01bd9aa03fc481eaf18ef61ed40030432` — the tree that
carried the unremedied transport:

```
qualifying target/release/cargo-cleanme.exe with a 150s bound
the version-authority lookup did not return within 150s on Windows; the updater hangs
```

**failure**, on the bound. The gate still detects a transport that cannot
answer, and the `source_ref` input genuinely selects the tree under test.

**One deviation from the procedure, and it is deliberate.** Step 7 says to
dispatch the qualification `--ref <tag>`. The tag was cut before the gate
was repaired, and re-cutting it would have moved a published tag. The
procedure's own repair path — `--ref main -f source_ref=<tag>` — was used
instead: the **tree** under qualification is the tag's
(`f53dd22`), and the **workflow file** that runs is the repaired one from
`main` (`eb9879d`). Both are named above so the evidence can be re-derived.

## 4. Two environment facts that are not defects

### 4.1 The candidate build's first attempt was cancelled, not failed

The first run of `48649992958` concluded **failure**. Exactly one job was
affected: `validate_build_aarch64_apple_darwin`, whose conclusion was
`cancelled`, with the annotation:

> The job was not acquired by Runner of type hosted even after multiple
> attempts — Due to capacity constraints, jobs targeting macOS arm64 runners
> may experience longer queue times.

That attempt ran twenty jobs. **Sixteen** concluded **success** — the
preflight, the resolve, the five builds, the five qualifications and four of
the five validations. **One** concluded **cancelled** (the job above). **Three**
concluded **skipped**: `required_gate`, `aggregate` and `stage`, each of which
depends on the validation that never ran. Nothing failed on the merits, and
no job reached the point of judging the release.

The cancelled job was re-run (`gh run rerun 48649992958 --failed`); it
acquired a runner after about ten minutes of queueing and concluded
**success**, and the run then concluded **success** in full — the three
skipped jobs ran this time — staging the draft.

This is macOS arm64 runner capacity, not a defect in the release or in the
workflow. It is recorded because a reader of the run list will see a failed
candidate build for v0.2.18 and should not have to guess why.

### 4.2 The Ubuntu rehearsal needs cargo on the PATH

The rehearsal on the Ubuntu host first failed, and it failed **correctly**:

```
post-release-smoke: FAILED: cargo is required for the cargo-managed scenario
```

The self-managed scenario had already passed. The cause was the invocation,
not the script: `cargo` is installed at `~/.cargo/bin/cargo` on that host,
and a non-interactive SSH session's PATH does not include `~/.cargo/bin`. The
re-run with `PATH="$HOME/.cargo/bin:$PATH"` passed in full.

The script's behaviour here is the behaviour the design asks for: it refused
to skip the scenario, said why, and failed. Nothing in the rehearsal runs
under `|| true`.

## 5. The automatic post-release smoke — including the Windows lane

Run `48659312882` fired on `release: published` at 2026-12-10T22:09:32Z and
concluded **success**. All five targets passed:

| Target | Started | Concluded | Result |
|---|---|---|---|
| `x86_64-unknown-linux-gnu` | 22:10:17Z | 22:11:35Z | PASSED (0.2.17 → 0.2.18) |
| `aarch64-unknown-linux-gnu` | 22:10:18Z | 22:11:26Z | PASSED (0.2.17 → 0.2.18) |
| `x86_64-pc-windows-msvc` | 22:10:17Z | 22:13:36Z | PASSED (0.2.17 → 0.2.18) |
| `x86_64-apple-darwin` | 22:10:18Z | 22:17:40Z | PASSED (0.2.17 → 0.2.18) |
| `aarch64-apple-darwin` | 22:20:17Z | 22:21:12Z | PASSED (0.2.17 → 0.2.18) |

Every lane reports the same three assertions: "updated in place, digest
equals the published v0.2.18 asset", "already-current reported (exit 0,
which is the documented 'nothing to do' status)", and "refused as
Cargo-managed, remediation is the manager command, bytes untouched".

**The Windows lane is the evidence v0.2.17's record said was missing.**
That record (§4.3 of `r036`) ended with:

> The *mutating* path of the published v0.2.17 asset has not been exercised on
> Windows: every rehearsal starts from 0.2.16, so the 0.2.17 binary has never
> performed a self-update on that platform. The next transition (0.2.17 →
> 0.2.18) will exercise it, because that rehearsal starts from 0.2.17.

This release is that transition. The Windows lane started at 22:10:17Z,
printed "updated in place, digest equals the published v0.2.18 asset" at
22:10:33Z — sixteen seconds in — and concluded at 22:13:36Z. The lane that
timed out after sixty minutes for v0.2.16 and v0.2.17 took three minutes
and nineteen seconds here.

The reason is the same one `r036` gave for the earlier cancellations, and
this time it works in the release's favour: the rehearsal starts from the
**previous** release, so for the first time the binary under test on Windows
is the **remedied** one. The v0.2.16 lane was blocked by a binary whose
transport hung; the v0.2.17 lane was blocked by the same binary; this lane
started from 0.2.17, whose transport is pinned back to the qualified stack.

**What is still unproven.** By the same symmetry, the *mutating* path of the
published **0.2.18** asset has not been exercised on Windows: this
rehearsal started from 0.2.17, so the 0.2.18 binary has never performed a
self-update on that platform. The next transition will exercise it.

## 6. The rehearsal, against the published releases

The rehearsal exercises the **released** updater and not a fresh build: the
binary under test is the public 0.2.17 asset, verified against its published
sidecar, and it self-updates to the public 0.2.18 asset.

| Assertion | Result |
|---|---|
| The binary under test is the published 0.2.17 asset | pass — the premise is asserted from the downloaded bytes, before anything is asked of the binary |
| A self-managed copy updates in place | pass — "updated in place, digest equals the published v0.2.18 asset" |
| The post-update digest equals the published 0.2.18 asset digest | pass — equality with the published asset, and not merely a version bump |
| No staging residue remains | pass — nothing unexpected is left beside the installation, and the updater's own staging directory is gone |
| `update --dry-run` reports already-current | pass — "already-current reported (exit 0, which is the documented nothing-to-do status)" |
| A Cargo-managed copy is refused, not updated | pass — "refused as Cargo-managed, remediation is the manager command, bytes untouched" |

**How these rows are evidence.** Each one is an assertion the rehearsal
script itself makes, not an observation this record adds. The script fails
closed on every one of them — it has no `|| true` on a path where a failure
would be hidden — so the run's `PASSED` line is the conjunction of all six.
Three of them print a line, and those lines are in the run output quoted
above and in §5. The staging row does not print one: it is two separate
checks, "unexpected residue beside the installation" and "the updater left
staging behind", and their passing is reported by the absence of a failure
rather than by a line of its own.

It ran on two hosts, against the published artifacts only:

| Host | Target | Result |
|---|---|---|
| macOS 26.6.2 arm64 | `aarch64-apple-darwin` | `post-release-smoke: PASSED (aarch64-apple-darwin v0.2.17 -> v0.2.18)` |
| Ubuntu, Linux 6.8.0 | `x86_64-unknown-linux-gnu` | `post-release-smoke: PASSED (x86_64-unknown-linux-gnu v0.2.17 -> v0.2.18)` |

The 0.2.17 asset digest that each host downloaded matches the digest the
v0.2.17 receipt publishes (`a4b901b9…` on Linux), and the 0.2.18 assets
they updated to carry the digests in §2.

Two more checks ran against the published artifacts, from outside the
repository:

- `shasum -a 256 -c` over the five binary sidecars: **5/5 OK**.
- `release-manifest.json` binds `release_id` `v0.2.18` to
  `source_revision` `f53dd2246d1f9ddf2066e237f9a5980d6c10fcd8`.

The rehearsal mutates nothing outside its own temporary tree, and the learned
state of both hosts was verified byte for byte against its baseline
afterwards — `7373bad8…` on macOS, `c7ad37b8…` on Ubuntu.

## 7. The published-count gate and the push order

`scripts/check-published-counts.py` compares the published-release count in
`AGENTS.md` and the release skill with the `v*` tags in the repository, so
the release commit has to publish the count its own tag creates. A tag push
also triggers the CI lane, and that lane checks out the whole history, so the
count must be right **before** the tag is pushed.

The count changed with the tag: twenty-five published releases became
twenty-six, and the installable count moved with it, from twenty-four to
twenty-five, because v0.2.0 stays yanked. The two copies of the count —
`AGENTS.md` and `.skills/release-and-distribution/SKILL.md` — carry the new
sentence, and the gate reads both.

This release pushed the tag first and the branch second, and both lanes were
green.

## 8. Open after publication

Publication is not closure for plans that still need post-release evidence
beyond this record.

**C057 is not closed by this release.** The mechanism behind the Windows
`update --dry-run` hang is still unknown. The negative run (`48654808277`)
reproduces the hang against the unremedied tree and says nothing about
*where* the process is stuck; the corrective stays **open**, on the precedent
of C041.

**C058 is not closed by this release either.** It remains *proposed*, with one
of its work packages implemented (the gate repair, §3). The three that
matter for the next release are unimplemented: the rehearsal still exercises
the **previous** release's asset rather than the shipped one, so the
automatic lane speaks about the transition rather than about the artifact it
fired for; the post-release smoke's updater invocation is still **unbounded**,
so a hang there costs the whole job timeout rather than a bounded assertion;
and nothing asserts the resolved transport versions, so a routine `cargo
update` can still move the stack off the qualified configuration.

**One thing this release did prove that the previous one could not.** The
v0.2.17 record left the mutating path of the published asset unexercised on
Windows. §5 closes that gap for v0.2.17 and states the same gap for
v0.2.18, which the next transition will close.

**The procedure's step 7 no longer points at an unsatisfiable gate**, and
the repair path it documents — `-f source_ref=<tag>` — is what made the
repair provable in both directions (§3.3, §3.4). The finding is recorded as
finding 120 in `architecture/overview.md` §10, and C036 carries the
procedure drift as D104.

**The macOS arm64 runner capacity is a standing operational cost**, not a
repository defect (§4.1). It cost one re-run of one job in one candidate
build; the same lane has cancelled CI jobs before (§6 of `AGENTS.md`). It is
recorded here so that a future reader counts the cancelled job as a
cancellation and not as a failure.
