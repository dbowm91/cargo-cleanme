# cargo-cleanme v0.2.17 — release record

Release record for the **twenty-fifth** published crate version. It carries the
remedy for the Windows `update --dry-run` hang that the v0.2.16 post-release
smoke found: the transport stack was moved back to the configuration an
earlier release had proved on that same Windows runner, and a new
pre-publication qualification now gates that network path.

| | |
|---|---|
| Version | 0.2.17 |
| Tag | `v0.2.17` at `3dbe8b3d38c988608133df53219b5fa0aa573b2a` |
| GitHub release | published 2026-12-09T13:57:35Z, immutable, 15 assets, attested (`pkg:github/dbowm91/cargo-cleanme@v0.2.17`, 15 asset digests) |
| crates.io | published 2026-12-09T13:58:08Z, sha256 `97c6a1ba11b0f19dfab31064281089b48ee52eeeb47a0da884a1be3934e02834`, 484,389 bytes, not yanked |
| Eggpack candidate build | `48311540693` — success, `head_sha=3dbe8b3` |
| Staged-release validation | `48317175495` — success, "PASSED: the staged draft matches the release contract" |
| CI on the release commit | `48311445747` (tag lane) and `48311449335` (main lane) — green each; drift guard `48311449573`, selector qualification `48311445726` |
| Windows update qualification | `48307252722` — success, "returned after 1s"; the negative case `48306240748` — failure, as designed; `48328000810` against the tag and `48332689950` against the published asset — both success — §4.3 |
| Local pre-release gate | `bash scripts/release-check.sh v0.2.17` → exit 0, 27 steps, "release-check: passed; no publication was performed" |
| Automatic smoke | `48318136453` — **cancelled**: the `x86_64-pc-windows-msvc` lane exceeded the 60-minute job timeout; the other four targets passed — §4 |
| Release commits | `542f02c` (the Windows qualification workflow), `780eedc` (its path fix), `01893aa` (the transport pin), `4146819` (the citations the pin moved), `3dbe8b3` (version bump, changelog, regenerated man pages) |

Prior record: `r035` (v0.2.16).

## 1. Order of operations, as performed

| # | Step | Evidence |
|---|---|---|
| 1 | The defect was reproduced on purpose | the new Windows qualification failing against the unremedied tree — run `48306240748`, job `148311268975`: "the version-authority lookup did not return within 150s on Windows" |
| 2 | The remedy was applied | `01893aa` — the transport stack moved back to `eggup-*` 0.1.2, with the reason recorded in `Cargo.toml` and in the module header of `src/update.rs` |
| 3 | The corpus was re-derived | `4146819` — the pin moved 271 citations across six documents; each was re-derived by content and not by arithmetic, and the citation manifest was regenerated (2328 cited blocks across 19 files) |
| 4 | The version was bumped to 0.2.17 with the changelog and every version reference | `3dbe8b3` |
| 5 | The tag was cut, then **the complete local gate** was run | `git tag -a v0.2.17` → `bash scripts/release-check.sh v0.2.17` → exit 0, 27 steps |
| 6 | The tag was pushed **before** the branch | `git push origin v0.2.17` → `git push origin main` |
| 7 | CI was green on both lanes | `48311445747` (tag), `48311449335` (main), plus the drift guard and the selector qualification |
| 8 | The Eggpack candidate build was dispatched against the exact tag | run `48311540693` — success, `head_sha=3dbe8b3` |
| 9 | The hosted staged-release validation was awaited | run `48317175495` — green, "PASSED: the staged draft matches the release contract" |
| 10 | The draft was inspected locally | 15 assets; `shasum -a 256 -c` 5/5 OK; the manifest binds `v0.2.17` to `3dbe8b3d38c988608133df53219b5fa0aa573b2a`; both darwin binaries report `cargo-cleanme 0.2.17` |
| 11 | The draft was published, with curated notes | `gh release edit v0.2.17 --notes-file … --draft=false` → published 2026-12-09T13:57:35Z, immutable, 15 assets |
| 12 | The crate was published **from a detached worktree of the tag** | `git worktree add --detach /tmp/cargo-cleanme-publish v0.2.17` → `cargo publish --locked` → crates.io carries 0.2.17 (sha256 `97c6a1ba…02834`, not yanked) |
| 13 | The attestation was verified, and its digests re-derived | `verify-release-attestation.py --tag v0.2.17` → immutable, valid, 15 asset digests; the same 15 digests re-derived from a fresh post-publication download |
| 14 | The rehearsal ran against the published releases | `scripts/post-release-smoke.sh` — §3 |
| 15 | The automatic post-release smoke fired on `release: published` | run `48318136453` — §4 |
| 16 | The qualification was run against the tag, and then against the published asset | `48328000810` and `48332689950` — §4.3 |
| 17 | The procedure was corrected to name the qualification, and this record was written | `9267cad` and the record commit — §6 |

## 2. Asset inventory

| Asset | Bytes | SHA-256 |
|---|---:|---|
| `cargo-cleanme-aarch64-apple-darwin` | 10,935,152 | `888092719e744cd4d0cbdea074f805304562b37e3fe16ee98e5fcdab62809e97` |
| `cargo-cleanme-aarch64-unknown-linux-gnu` | 8,410,864 | `c6c81f0513b43b2916c36ae3d4a970a5c190d07b05091304e7d07f2256fcd899` |
| `cargo-cleanme-x86_64-apple-darwin` | 11,466,080 | `2200029ee5b0bc29cc176455f42164154aca8f4da6b0b61cc4c06b1e59dbc95f` |
| `cargo-cleanme-x86_64-pc-windows-msvc.exe` | 10,109,952 | `33d1c945c3dc245c4db0f6096ca01dc73676fb4686df11be8a1b35ce938ae7a5` |
| `cargo-cleanme-x86_64-unknown-linux-gnu` | 9,572,032 | `a4b901b9a284f70c94d82bc98731d7aa9608b6ea901f43c8dd419a2fabd74489` |
| `cargo-cleanme-aarch64-apple-darwin.sha256` | 101 | `7aa40da48407caf100a722f84c8aaffe385ad5a26c0f8d5180721115285b6ca5` |
| `cargo-cleanme-aarch64-unknown-linux-gnu.sha256` | 106 | `24a2061bccf7024389acf1dcb5912db3896b7f6ad859a67e40f859dd4d122916` |
| `cargo-cleanme-x86_64-apple-darwin.sha256` | 100 | `7db21a1f4d2c32848dd458979603027dc805292a6a7fd772c0bcc7b438e7f01c` |
| `cargo-cleanme-x86_64-pc-windows-msvc.exe.sha256` | 107 | `ae6c84109ab1446f37cf0deef89dedcc8f5712b1427742d992e18db2784a83b0` |
| `cargo-cleanme-x86_64-unknown-linux-gnu.sha256` | 105 | `b383f3dcfcf7082bbcc3dbea330257978f1de33ec4c5238d97a91f046ae65d02` |
| `install-exact.ps1` | 4,711 | `ec7d2248a7169bcd60a209a782bc21c4fd11951501e71f3f712f098fecce81f3` |
| `install-exact.sh` | 6,901 | `cea54c44178e885884b6fa0c51f8f3175c224c3be255ff7973b1e94b65533288` |
| `install.ps1` | 13,046 | `e8268523a32e2322cfba310fcca4a4c547dc6a9b8de7fb84cdd13030694cfc19` |
| `install.sh` | 24,808 | `cc59833b0a3c5c816c63ad85e359e81dafad802a62de2ea2deb4391100031eaa` |
| `release-manifest.json` | 1,341 | `13125e973ce90f7c7b394fda82468dfdffeefcaae17fd7a02df6aad35036715b` |

## 3. The rehearsal, against the published releases

The rehearsal exercises the **released** updater and not a fresh build: the
binary under test is the public 0.2.16 asset, verified against its published
sidecar, and it self-updates to the public 0.2.17 asset.

| Assertion | Result |
|---|---|
| The binary under test is the published 0.2.16 asset | pass — the premise is asserted from the downloaded bytes, before anything is asked of the binary |
| A self-managed copy updates in place | pass — "updated in place, digest equals the published v0.2.17 asset" |
| The post-update digest equals the published 0.2.17 asset digest | pass — equality with the published asset, and not merely a version bump |
| No staging residue remains | pass — nothing is left beside the installation but the installation and its config, and the staging directory the updater documents is gone |
| `update --dry-run` reports already-current | pass — "already-current reported (exit 0, which is the documented nothing-to-do status)" |
| A Cargo-managed copy is refused, not updated | pass — "refused as Cargo-managed, remediation is the manager command, bytes untouched" |

It ran on two hosts, against the published artifacts only:

| Host | Target | Result |
|---|---|---|
| macOS 26.6.2 arm64 | `aarch64-apple-darwin` | `post-release-smoke: PASSED (aarch64-apple-darwin v0.2.16 -> v0.2.17)` |
| Ubuntu, Linux 6.8.0 | `x86_64-unknown-linux-gnu` | `post-release-smoke: PASSED (x86_64-unknown-linux-gnu v0.2.16 -> v0.2.17)` |

The 0.2.16 asset digest that each host downloaded matches the digest published
in the v0.2.16 receipt — `5d4c6aae…` on macOS, `378dfacb…` on Linux — so both
rehearsals exercised the same 0.2.16 bytes the previous release published, and
the 0.2.17 assets they updated to carry the digests in §2.

**The published 0.2.16 crate carries the unremedied stack.** The Cargo-managed
leg of the rehearsal installs 0.2.16 from crates.io, and its build log names
`eggup-acquisition v0.2.2`, `eggup-core v0.2.2`, `eggup-eggfetch v0.2.2` and
`eggfetch-core v0.4.0`: the 0.2.x transport that v0.2.16 shipped without a
qualification. The published 0.2.17 crate pins `eggup-*` 0.1.2 and resolves
`eggfetch-core` 0.2.2 — the subtree v0.2.15 shipped. The difference between the
two published crates is the difference the remedy made.

Two more checks ran against the published artifacts, from outside the
repository:

- `shasum -a 256 -c` over the five binary sidecars: **5/5 OK**.
- `release-manifest.json` binds `release_id` `v0.2.17` to `source_revision`
  `3dbe8b3d38c988608133df53219b5fa0aa573b2a`.

The rehearsal mutates nothing outside its own temporary tree, and the learned
state of both hosts was verified byte for byte against its baseline
afterwards — `7373bad8…` on macOS, `c7ad37b8…` on Ubuntu.

## 4. The automatic post-release smoke

The automatic run `48318136453` fired on `release: published` at
2026-12-09T13:57:37Z. Four of the five targets passed within four minutes
each: `x86_64-unknown-linux-gnu` (13:59:59Z), `aarch64-unknown-linux-gnu`
(13:59:20Z), `aarch64-apple-darwin` (14:00:56Z) and `x86_64-apple-darwin`
(14:02:02Z). The `x86_64-pc-windows-msvc` lane concluded **cancelled** at
2026-12-09T14:58:42Z — the job timeout, sixty minutes after the job started
at 13:58:30Z.

### 4.1 What happened on the Windows lane

| Event | Time |
|---|---|
| the v0.2.16 asset downloaded and proved against its sidecar (`716d26ad…`) | 13:58:54.418Z |
| the v0.2.17 asset downloaded and proved against its sidecar (`33d1c945…`) | 13:58:54.958Z |
| `self-managed: update without --dry-run` printed | 13:58:55.366Z |
| `##[error]The operation was canceled.` | 14:58:38.737Z |

The mutating step printed its banner and nothing else. The line
`updated in place, digest equals the published v0.2.17 asset` never
appeared.

### 4.2 Why that cancellation is not evidence against v0.2.17

**The rehearsal runs the previous release, and the previous release is the
one carrying the defect.** `scripts/post-release-smoke.sh` copies the *FROM*
asset into place, and that copy is the binary under test: the mutating step
is the 0.2.16 binary's own self-update to 0.2.17. The 0.2.16 binary is the
defective one — its `update --dry-run` is the step that never returned in the
v0.2.16 smoke (runs `48252094707` and `48261143670`), and the new
qualification reproduces it against the unremedied tree (run `48306240748`:
"the version-authority lookup did not return within 150s on Windows").

The mutating path and the dry-run path make the **same** network call:
`run()` fetches the registry metadata at `src/update.rs:1137` before it
decides whether to mutate, so the 0.2.16 binary's mutating update asks the
question that hangs. That is why the v0.2.17 lane stopped *earlier* than the
v0.2.16 lane did: it never reached the 0.2.17 binary at all.

**So the lane says nothing new about v0.2.17, and it says nothing new about
the remedy.** The published v0.2.17 asset was never exercised on Windows in
that lane.

### 4.3 The evidence that does speak about v0.2.17

The qualification workflow does, and it was run twice more after the
publication:

| Run | What it exercised | Result |
|---|---|---|
| `48307252722` | the remedied tree (`01893aa`), built by the runner | **success** — "returned after 1s", "outcome: already current" |
| `48328000810` | the **tag** `v0.2.17` (head `3dbe8b3`), built by the runner | **success** — "returned after 1s", "cargo-cleanme: already at the latest stable version (0.2.17; published is 0.2.17)" |
| `48332689950` | the **published asset** `cargo-cleanme-x86_64-pc-windows-msvc.exe`, downloaded from the release and proved against its sidecar (`33d1c945…`) | **success** — "returned after 1s", "outcome: already current" |

The third run is the one that speaks about the bytes this release shipped:
it exercises the asset the release published, not a build of the source. That
mode was added to the workflow after the publication (`9267cad`), because the
smoke could not supply the evidence — a rehearsal starts from the previous
release, and the previous release is the defective one.

**What is still unproven.** The *mutating* path of the published v0.2.17
asset has not been exercised on Windows: every rehearsal starts from 0.2.16,
so the 0.2.17 binary has never performed a self-update on that platform. The
next transition (0.2.17 → 0.2.18) will exercise it, because that rehearsal
starts from 0.2.17.

## 5. The published-count gate and the push order

`scripts/check-published-counts.py` compares the published-release count in
`AGENTS.md` and the release skill with the `v*` tags in the repository, so the
release commit has to publish the count its own tag creates. A tag push also
triggers the CI lane, and that lane checks out the whole history, so the count
must be right **before** the tag is pushed.

The count changed with the tag: twenty-four published releases became
twenty-five, and the installable count moved with it, from twenty-three to
twenty-four, because v0.2.0 stays yanked. The two copies of the count —
`AGENTS.md` and `.skills/release-and-distribution/SKILL.md` — carry the new
sentence, and the gate reads both.

This release pushed the tag first and the branch second, and both lanes were
green.

## 6. Open after publication

Publication is not closure for plans that still need post-release evidence
beyond this record.

**C057 is not closed by this release**, and the reason is not that the remedy
was missing — the remedy is in this release. It is that the mechanism was
never identified: no process state was ever captured while the updater was
stuck, the site of the hang is still unknown, and the remedy removes a
condition without naming it. The corrective stays **open**, on the precedent
of C041, whose bounded retry shipped in v0.2.11 and whose root cause is also
still unknown.

What this release does carry is the gate that should have existed before
v0.2.16 shipped: a Windows qualification of the version-authority lookup,
proved in both directions — it fails against the unremedied tree
(`48306240748`) and passes against the remedied one (`48307252722`). It is
dispatch-only, so it has to be dispatched; that is a step in the release
procedure, and it is not a step in ordinary CI.

**The smoke lane was cancelled again**, and §4.2 is the explanation that
matters: the rehearsal starts from the previous release, so the lane that
cancelled was blocked by the 0.2.16 binary — the defective one — before it
ever reached 0.2.17. The cancellation is evidence about 0.2.16, which was
already known. It is not evidence against the remedy, and it is not evidence
for it either.

**The procedure now names the qualification** (C036 D102). Before this
release, `docs/RELEASING.md` went from the candidate build straight to the
human inspection of the draft, and its publication gate named four conditions
that had nothing to do with the updater network path. The qualification is
now step 7 of the procedure and one of the five conditions of the publication
gate, and the release skill names it in the publication order and in its
pre-release checklist. The mode that exercises the published asset was added
in `9267cad`, before the procedure was corrected.

The v0.2.16 cancellation stays in the record. §4 names the v0.2.17 Windows
lane and what it did; the v0.2.16 receipt still says that its lane did not
pass, and it is not edited to say otherwise.
