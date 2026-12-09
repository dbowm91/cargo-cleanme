# cargo-cleanme v0.2.16 — release record

Release record for the **twenty-fourth** published crate version. It carries
C055: a `cargo package` staging area no longer disqualifies its output root, a
nested independent workspace's own target directory is cleanable in the
enclosing scope, and the unproven learned root that decides the exit code is
in the JSON envelope.

| | |
|---|---|
| Version | 0.2.16 |
| Tag | `v0.2.16` at `44c2bb06d6279502b73b59d84644372112a668e4` |
| GitHub release | published 2026-12-09T07:26:59Z, immutable, 15 assets, attested (`pkg:github/dbowm91/cargo-cleanme@v0.2.16`, 15 asset digests) |
| crates.io | published 2026-12-09T07:27:24Z, sha256 `e40471813061b9ff858c938926e3bbf1915c779b9c416da25b1ff77d8a454af9`, 483,735 bytes, not yanked |
| Eggpack candidate build | `48249179981` — success, `head_sha=44c2bb0` |
| Staged-release validation | `48251903060` — success, "PASSED: the staged draft matches the release contract" |
| CI on the release commit | `48248675483` (tag lane) and `48248679279` (main lane) — 10/10 jobs green each; drift guard `48248679374`, selector qualification `48248675287` |
| Local pre-release gate | `bash scripts/release-check.sh v0.2.16` → exit 0, 27 steps, "release-check: passed; no publication was performed" |
| Automatic smoke | `48252094707` — **cancelled**: the `x86_64-pc-windows-msvc` lane exceeded the 60-minute job timeout; the other four targets passed |
| Manual smoke re-run | `48261143670` — see §4 |
| Release commits | `478e63e` (documentation drift, C036 D97–D100), `44c2bb0` (version bump, changelog, regenerated man pages) |
| Record commits | `f331ca1` — this receipt, the C057 corrective, and the C036 D101 correction |

Prior record: `r034` (v0.2.15).

## 1. Order of operations, as performed

| # | Step | Evidence |
|---|---|---|
| 1 | The release content was already on `main` | `16c41bb` (C055 and its closure record) |
| 2 | The documentation drift was corrected, and the canonical procedure's own order was fixed | `478e63e` — C036 D97–D100 |
| 3 | The version was bumped to 0.2.16 with the changelog and every version reference | `44c2bb0` |
| 4 | The tag was cut, then **the complete local gate** was run | `git tag -a v0.2.16` → `bash scripts/release-check.sh v0.2.16` → exit 0, 27 steps |
| 5 | The tag was pushed **before** the branch | `git push origin v0.2.16` → `git ls-remote` confirms `d566ba6d` → `git push origin main` |
| 6 | CI was green on both lanes | `48248675483` (tag), `48248679279` (main) — 10/10 each |
| 7 | The Eggpack candidate build was dispatched against the exact tag | `gh workflow run release-binaries.yml -f release_tag=v0.2.16` → run `48249179981` |
| 8 | The hosted staged-release validation was awaited | run `48251903060` — green |
| 9 | The draft was inspected locally | 15 assets; `sha256sum -c` 5/5 OK; the manifest binds `v0.2.16` to `44c2bb0`; the arm64 darwin and x86_64 linux binaries both report `cargo-cleanme 0.2.16` |
| 10 | The draft was published, with curated notes | `gh release edit v0.2.16 --notes-file … --draft=false` → published 2026-12-09T07:26:59Z, immutable, 15 assets |
| 11 | The crate was published | `cargo publish --locked` from a detached worktree of the tag → crates.io carries 0.2.16 (sha256 `e4047181…`, not yanked) |
| 12 | The attestation was verified | `verify-release-attestation.py --tag v0.2.16` → immutable, valid, 15 asset digests |
| 13 | The external smoke ran, from outside the repository | §3 |
| 14 | The automatic post-release smoke fired on `release: published` | run `48252094707` — §4 |
| 15 | The manual post-release smoke re-run was dispatched with the same transition | run `48261143670` — the Windows lane cancelled again; §4 |

## 2. Asset inventory

| Asset | Bytes | SHA-256 |
|---|---:|---|
| `cargo-cleanme-aarch64-apple-darwin` | 11,028,064 | `5d4c6aae962a098513c56a0e5e9d96bb8cebf0bb8fd8b9db4c69d42319fd8b06` |
| `cargo-cleanme-aarch64-unknown-linux-gnu` | 8,520,816 | `a6e993a416d0c95e526e4f1fe5002024c3ff7a205e6a387c631810191dbe3ef9` |
| `cargo-cleanme-x86_64-apple-darwin` | 11,534,224 | `59905df14f2c8196c9dcead1526cc978aaf784fd32c6b799d83a5be424607c87` |
| `cargo-cleanme-x86_64-pc-windows-msvc.exe` | 10,259,456 | `716d26ad3df2a8a92798d7de8a4c1db44f7cde0a4e2694b15e2cab7b101f4e6c` |
| `cargo-cleanme-x86_64-unknown-linux-gnu` | 9,703,032 | `378dfacbf8b6145e2f285eeed49ee64e99738b1ca89c207280f89a0488245613` |
| `cargo-cleanme-aarch64-apple-darwin.sha256` | 101 | `b90e28bbbdf2f96ba04b0927fa905f823886d56515edff237e6828459d7f9c1e` |
| `cargo-cleanme-aarch64-unknown-linux-gnu.sha256` | 106 | `9668554c3aad2a569ddadfca08a580f489a48aa857c475cedba6f3ce46a6ac04` |
| `cargo-cleanme-x86_64-apple-darwin.sha256` | 100 | `4820aa54a4c374ba73a5c6b8cadf2bc60483889dd29cab6abd55514b38987e84` |
| `cargo-cleanme-x86_64-pc-windows-msvc.exe.sha256` | 107 | `40c4771ed83b76b1d22fc5207ee5c1e4755a17d8f493149331ae83dc7ce9216f` |
| `cargo-cleanme-x86_64-unknown-linux-gnu.sha256` | 105 | `ffc7ca90fc588f6ec7cd4380a2605ed213f71e7f89412c12f8c96ddbe240c199` |
| `install-exact.ps1` | 4,711 | `334f4fb50bf1fe4e6116196dff2468ced7e2f2c7eb21dbe0c53452b1f0711438` |
| `install-exact.sh` | 6,901 | `c20421eb95ae32599d5e3e8514c4e1ad7ce021decf7e9c759cecbf5fcfd4ff38` |
| `install.ps1` | 13,046 | `e8268523a32e2322cfba310fcca4a4c547dc6a9b8de7fb84cdd13030694cfc19` |
| `install.sh` | 24,808 | `cc59833b0a3c5c816c63ad85e359e81dafad802a62de2ea2deb4391100031eaa` |
| `release-manifest.json` | 1,341 | `991ff7ec0c7a9b641acc6634b72c298ff778d6478f5b75179f1609248a34a605` |

## 3. The external smoke, from outside the repository

Run from `/tmp/cc-smoke`, against the published artifacts only.

| Assertion | Result |
|---|---|
| `cargo install cargo-cleanme --locked` resolves registry dependencies and produces the binary | pass — `cargo install --list` reports `cargo-cleanme v0.2.16` |
| `--version` matches the published version under both spellings | pass — `cargo-cleanme 0.2.16` and `cargo cleanme 0.2.16` |
| Config bootstrap works in an isolated config home | pass — `--config /tmp/cc-smoke/config.toml config show` wrote and printed the template |
| `config show --format json` is refused, exit 2 | pass — `configuration error: config command does not support --format json; use human or log output` |
| A bounded read-only scan works, changes nothing, and emits exactly one JSON document on stdout | pass — 238 bytes on stdout, one document, stdout free of progress and diagnostics; the scan of the repository root measured `target/` at 5,680,365,568 bytes, ownership `private`, no diagnostics |
| `--full --dry-run` refuses before it cleans, or proceeds without spawning a `cargo clean` | pass — exit 0, "no `cargo clean` command was invoked", 5 directories / 62.36 GiB simulated, 1 skipped |
| `update --dry-run` reports already-current rather than offering a downgrade | pass — "already at the latest stable version (0.2.16; published is 0.2.16)" |
| A Cargo-managed binary is refused, not updated | pass — exit 2, "self-update refused: cargo-cleanme is cargo_managed"; `cargo install --list --root` still reports 0.2.16 and the bytes are unchanged |
| The public installer installs the real release | pass — `install.sh --version 0.2.16` placed the release asset in `$HOME/.local/bin`, reporting `cargo-cleanme 0.2.16` |

The release was exercised on two hosts: the arm64 darwin asset ran on this
macOS machine and the x86_64 linux asset ran on the Ubuntu host, both reporting
`cargo-cleanme 0.2.16`. Both hosts' learned state was restored byte for byte
afterwards.

## 4. The automatic post-release smoke

The automatic run `48252094707` fired on `release: published` at
2026-12-09T07:27:01Z. Four of the five targets passed within four minutes
each: `aarch64-apple-darwin`, `aarch64-unknown-linux-gnu`,
`x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`. The
`x86_64-pc-windows-msvc` lane ran until the job's 60-minute timeout and the
run concluded **cancelled**. That failure is part of this receipt.

A manual re-run was dispatched afterwards with the same transition
(`from_version=0.2.15`, `to_version=0.2.16`): run `48261143670`. The
other four targets passed again. The Windows lane **cancelled again**, at
the same step, after 59 m 56 s. A re-run proves infrastructure recovery; it
does not erase the cancelled original, and it did not recover this one.

### 4.1 What happened on the Windows lane

| Run | Windows job | Entered `update --dry-run` | Cancelled | Elapsed in the step |
|---|---|---|---|---|
| `48252094707` | `148125056563` | 2026-12-09T07:27:58.699Z | 2026-12-09T08:27:55.505Z | 59 m 57 s |
| `48261143670` | `148155166236` | 2026-12-09T08:28:49.288Z | 2026-12-09T09:28:45.534Z | 59 m 56 s |

The step immediately before it — `update` **without** `--dry-run` —
completed in about 1.4 seconds in both runs and reported `updated in place,
digest equals the published v0.2.16 asset`. The mutating path worked on
Windows; the dry-run step that followed it did not return.

**The site is not known.** The rehearsal captures the step's output in a
command substitution, which returns only when the process exits; nothing was
printed, so the log does not place the hang. The v0.2.16 binary's dry run
is the subject, but whether it blocked in the network, in the transport, or
elsewhere is not established, and this record does not claim it.

**What narrows it.** The same step, in the same script, on the same runner,
completed in about 0.35 seconds in run `43495428163` (job `132127239329`,
2026-11-13) for the v0.2.14 → v0.2.15 transition, where the binary under
test was v0.2.15. Between those two binaries the transport stack was
upgraded — `eggup-acquisition`, `eggup-core` and `eggup-eggfetch`
0.1.2 → 0.2.2, and `eggfetch-core` resolved 0.2.2 → 0.4.0 — while
`src/update.rs` changed only in comments. That is a lead, not a cause.

**The local rehearsal passed.** `bash scripts/post-release-smoke.sh --target
aarch64-apple-darwin --from 0.2.15 --to 0.2.16` on this macOS host passed
in 41 seconds: self-update in place, the digest equal to the published
v0.2.16 asset, no staging residue, already-current reported, and the
Cargo-managed copy refused with its bytes untouched. The hosted macOS and
Linux lanes agree.

**It is recorded as a defect, not fixed.**
[C057](../../implementation/distribution-release-update/c057-windows-update-dry-run-hang-corrective.md)
carries it: open, with the discriminating experiments that would identify the
site. Nothing in this release changed `src/update.rs` to address it.

## 5. The published-count gate and the push order

`scripts/check-published-counts.py` compares the published-release count in
`AGENTS.md` and the release skill with the repository's own `v*` tags, so the
release commit has to publish the count its own tag creates. A tag push also
triggers the CI lane, and that lane checks out the whole history, so the count
must be right **before** the tag is pushed. This release pushed the tag first
(`d566ba6d`) and the branch second, and both lanes were green.

Under the previous ordering — branch first — the branch lane would have seen
23 tags against a published count of twenty-four and failed. The v0.2.15
receipt records the branch-first order, which is why C036 D100 exists.

## 6. Open after publication

Publication is not closure for plans that still need post-release evidence
beyond this record.

C055 is published in this release, and its own closure record's requirements
— the implementation commit, the requirement-to-evidence matrix, the hosted
ubuntu, macOS and Windows lanes (run `48244126802`) and the live rehearsal
— are met. The post-release smoke is **not** among them: the Windows
cancellation recorded in §4 is not a C055 finding, and it does not reopen
C055.

What this release leaves open is
[C057](../../implementation/distribution-release-update/c057-windows-update-dry-run-hang-corrective.md):
the Windows `update --dry-run` step does not return, twice, and the cause
is not established. It needs a release that carries a fix.
