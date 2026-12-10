# Releasing cargo-cleanme

Operator checklist for a release. Everything here is a precondition or an
explicit, manual action — with one exception: the post-publication smoke in
[After you publish](#after-you-publish-the-automatic-published-release-smoke)
runs by itself, unattended, on the `release: published` event. Every other step
below is yours to perform.

Read this before changing anything under `release/eggpack/`. Those files are
producer authority: the release workflow, the asset names, the installer
targets, and the updater's compiled-in target table are all projections of
them, and the drift gate fails the build if they disagree.

## Order of operations

The order matters. Publication is last because it is the only irreversible step.

1. Land the release content on `main` and get CI green.
2. Bump `version` in `Cargo.toml`, update `CHANGELOG.md`, and land that as its
   own commit. The version in the tree must equal the version you will publish.
3. Tag the release commit.
4. Run the complete local gate (below) with the tag as its argument. It must be
   green on a clean tree. **The tag comes before the gate, not after it** —
   `scripts/check-release-identity.py --tag` refuses a tag that does not exist,
   and `scripts/check-published-counts.py` compares the published-release count
   with the repository's `v*` tags, so the count the release publishes has to
   agree with the tag being cut.
5. Push the tag, then push the branch. **That order is load-bearing.** A tag
   push triggers the CI lane, and the published-count guard reads the whole
   history, so the lane a tag push triggers sees the tag it just pushed. The
   tagged commit therefore has to publish the count its own tag creates, and a
   branch push that lands before the tag sees one tag fewer and fails.
6. Dispatch `Eggpack candidate builds`
   (`.github/workflows/release-binaries.yml`) against that exact tag. The
   `Release drift guard` workflow (`.github/workflows/release-drift.yml`) is a
   different workflow: it runs on pushes and pull requests to `main` and checks
   that the generated release workflow has not drifted.
7. Dispatch `Windows update qualification`
   (`.github/workflows/windows-update-qualification.yml`) against that exact tag,
   and wait for it to conclude **success**:

   ```sh
   gh workflow run windows-update-qualification.yml --ref <tag>
   ```

   It asks whether the updater can still reach the version authority on
   Windows. It is **dispatch-only** on purpose: it contacts a third party, and
   a lane that did that on every commit would make ordinary CI depend on that
   party uptime. The step exists because v0.2.16 shipped a transport upgrade
   that no pre-publication check had qualified, and the defect was found only
   after the artifact was public — twice. No fixture can exercise the registry
   path, and the failure is Windows-only, so a green local test suite is not
   evidence here.

   **The qualification accepts all three of the updater's documented dry-run
   outcomes**, and the third one is the one this step exists to produce:

   | Outcome | When it is the answer |
   |---|---|
   | *already at the latest stable version* | the running build is the published one |
   | *… available for …* | a candidate newer than the running build exists |
   | *this build (X) is newer than the published release (Y); refusing to downgrade it* | **the running build is newer than the published one** |

   The third is the **only** reachable outcome before a version-bumped release
   is published: the built binary is newer than the published release by
   construction, and the updater can refuse to downgrade only after the lookup
   has reached crates.io and read the published version. It is therefore
   evidence that the transport works, not evidence against it. The gate used to
   accept only the first two, which made this step unsatisfiable for every
   release — v0.2.18's own qualification run (`48649999580`) proved it: the
   transport returned in one second with the third outcome and the gate called
   it a failure. The gate was repaired in the v0.2.18 release pass.

   If the gate is repaired after the tag was cut, dispatch it with
   `-f source_ref=<tag>`, so the **tree** under qualification is the tag's
   while the repaired workflow file is the one that runs:

   ```sh
   gh workflow run windows-update-qualification.yml --ref main -f source_ref=<tag>
   ```
8. Inspect the **draft** release Eggpack staged. Verify the inventory and every
   asset digest. This is a human review gate.
9. Publish the draft.
10. Publish the crate to crates.io.
11. Run the external smoke below, from outside the repository.

## The complete local gate

```sh
rustup toolchain install 1.89
cargo install --git https://github.com/eggstack/eggpack --rev <revision> --locked eggpack-cli
scripts/release-check.sh
```

`release-check.sh` runs **27 labelled steps**, in order — each one announced by a
`release-check: …` header as it starts. This document does not restate that
list: a partial enumeration of a gate looks authoritative and is not, and the
script is the list. Read `scripts/release-check.sh` for what it runs.

Where a guard has one, the gate runs its `--self-test` **first**, and then the
guard itself. That ordering is deliberate: a guard that has quietly stopped
detecting its defect shape is worse than no guard, so the gate proves each one
can still fail before trusting it to pass. This includes the installer-contract
check, whose `--self-test` was added in C022 — before it, this paragraph was a
claim the gate did not honour.

Not every script in `scripts/` has a `--self-test`, and the gate does not
pretend otherwise. **Fourteen of the twenty** implement one; the six that do
not are `release-check.sh` itself, `gen-release-workflow-shape.py`,
`release-benchmark.py`, `smoke-release-candidate.py`,
`validate-staged-release.py`, and `post-release-smoke.sh`.
`release-check.sh` is the interesting one: it *invokes* fifteen other
self-tests rather than providing one, because it is a composite gate rather
than a checker. A run given a release tag executes **fourteen** of them: the
identity check then runs in its tagged form, and its `--self-test` is skipped. `packaging/tests/test_installers.py` does have one, and the
gate runs it. **A new guard must ship with a `--self-test`** — a guard that
stopped guarding is worse than no guard.

The Eggpack revision is pinned in `release/eggpack/github-policy.json`. Install
that exact revision; a different one may render a different workflow.

If `git status` is dirty, `release-check.sh` refuses to run. A release must be
built from a committed tree.

## What Eggpack does and does not do

`release-binaries.yml` is generated, and it stages a **draft**. It never
publishes, never clobbers an existing release, and never requests an
`id-token`. It refuses to build from a tag whose commit does not match the
dispatched revision, and it re-verifies every asset's size and SHA-256 against
the resolved plan.

Publishing the draft is a separate, manual, human-reviewed action. That is
deliberate: a compromised CI token must not be enough to publish a release.

## Publication gate: both workflows must be green

Publication requires **all five** of these, in order:

1. **Eggpack candidate build/stage green.** `release-binaries.yml`, generated
   by Eggpack. Draft staged, nothing published.
2. **Staged-release validation green for the same tag and source SHA.**
   `validate-staged-release.yml` subscribes to the Eggpack run's completion,
   checks out the upstream `head_sha`, re-proves the tag/source binding with
   `check-release-identity.py`, and runs `validate-staged-release.py` against
   the actual staged bytes.
3. **Windows update qualification green for the same tag.**
   `windows-update-qualification.yml` is dispatched against the tag and must
   conclude **success**: the updater has to reach the version authority on
   Windows. It is the check v0.2.16 needed and did not have, and no other
   gate can stand in for it — the registry path is not fixture-able and the
   failure is Windows-only. The tree qualified is the tag's tree; a gate
   repaired after the tag was cut is dispatched with `-f source_ref=<tag>`,
   and the repair has to be proved in the failing direction too — against a
   tree carrying the hanging stack — before it is trusted.
4. **Human inspection** of the validator's summary: exact tag, source SHA,
   upstream run id, inventory count, measured glibc floors, installer result.
5. **Then publish the draft.**

**The validation workflow does not publish.** It declares `contents: write`
and no other capability, and contains no publication command — a rule
`check-staged-validation-contract.py` enforces, matching `gh release`
publish verbs, a mutating `gh api` or `curl` call against the releases
endpoint, `cargo publish`, and `git push --tags`.

It needs **write** scope for a reason that is worth stating rather than
rediscovering: GitHub serves draft releases only to identities with push
access, so a read-only token cannot fetch the draft the validator exists to
check. M013 found this by running it. The consequence is that the guarantee
is no longer "the job is incapable of publishing" but "the file contains
nothing that publishes" — a weaker but enforceable claim, and the one the
guard now checks. Equally, the workflow's failure must never be worked
around by a job that can publish.

**There is no bypass.** If the validation workflow runs late, or GitHub has an
outage, the release waits. Do not publish on the grounds that validation was
"probably fine" or "already passed earlier": a rerun after the draft bytes change
must re-download and re-validate everything, because cached prior success is not
evidence about bytes that may have moved.

Once a release is public and immutable, staged validation is no longer
pre-publication evidence. Use the attestation verification
(`scripts/verify-release-attestation.py`) and the published-release smoke
(`post-release-smoke.yml`) instead.

## Release authenticity: immutable releases and attestations

Immutable releases are **enabled** for `dbowm91/cargo-cleanme` (repository
policy, not owner-enforced; enabled 2026-10-05). From the first release
published after that point:

- The published release's assets and its tag cannot be replaced. That also means
  a broken release **cannot be repaired by replacing an asset** — the remedy is
  a new version. Decide before staging, not after.
- GitHub issues a signed attestation binding the release to its repository, tag,
  commit, and every asset digest.

**State the trust root exactly.** The root is still GitHub's release and
attestation infrastructure. This is **not** an independent maintainer-key
signature, and it is **not** SLSA build provenance. It upgrades
*authenticity* from "HTTPS to a host that also serves the checksum" to "a
signature from GitHub over the artifact digests", and it is deliberately
scoped no wider. A trust claim that overstates its own root is worse than none.

The `.sha256` sidecar is now a **corruption and mis-download** check rather than
the authenticity boundary, and the sidecar check is retained because
`src/update.rs` performs it as the product's fail-closed integrity requirement
and the updater is not yet attestation-aware. See C018 for that gap.

Verify before you install or recommend a download:

```sh
python3 scripts/verify-release-attestation.py --settings-only
python3 scripts/verify-release-attestation.py --tag v0.2.8
python3 scripts/verify-release-attestation.py --tag v0.2.8 --assets-dir ./downloads
```

Use a tag that was actually published: the sequence went v0.1.6 → v0.2.0, so
`v0.1.7` was never released and there is no such release to verify.

The helper fails closed on every non-pass state — policy off, release mutable,
attestation missing or unparseable, attestation for another repository or tag,
an asset the attestation does not name, local bytes that do not match the
attested digest, an inventory that is not the contracted set, and a missing or
too-old `gh` client. **Releases v0.1.0 through v0.1.6 predate the policy and
remain mutable. Do not recreate them, and do not describe them as attested.**

## The staged release inventory

| Item | Count | Source |
|---|---|---|
| release binary per contracted target | 5 | `release/eggpack/distribution.toml` |
| `.sha256` sidecar per binary | 5 | the contract's checksum template |
| `release-manifest.json` | 1 | Eggpack |
| `install-exact.sh` / `install-exact.ps1` | 2 | Eggpack bootstrap, from `packaging/` |
| release notes | 1 | maintainer |

The five targets are `x86_64-unknown-linux-gnu`,
`aarch64-unknown-linux-gnu`, `x86_64-apple-darwin`, `aarch64-apple-darwin`,
and `x86_64-pc-windows-msvc`.

Verify the inventory exactly. A missing target, an extra asset, or a digest
that does not match the plan means **do not publish**.

## After you publish: the automatic published-release smoke

Once the GitHub release **and** the crates.io version both exist,
`post-release-smoke.yml` runs automatically on the `release: published` event
across all five contracted targets. It performs a real self-managed update from
the previous stable release to the new one, verifies the final digest, re-runs
the dry run, and proves Cargo-managed refusal leaves bytes unchanged.

Two behaviours are deliberate and should not be "fixed":

- **It waits for crates.io.** Publication is ordered GitHub-release-first and
  `cargo publish`-second, so the event can fire before the version the updater
  resolves actually exists. The wait is bounded; **exhausting it is a failure,
  not a skip.** A closure record that shows a skipped smoke and one that shows a
  passing smoke must never be confusable.
- **It does not fail fast.** One platform's network or runner failure lets the
  other four produce evidence.

This path found C016 and C017 while every fixture suite was green. If it finds a
defect in immutable published bytes, follow the patch-release corrective process
in `docs/TROUBLESHOOTING.md`. **Never replace the published asset** — the
release is immutable, and the remedy is a new version.

Release closure records the smoke run id and all five target results. A manual
re-run may prove transient infrastructure recovery, but it does not erase the
failed original run: the closure record includes both.

The attestation verification from M011A runs post-publication too; its failure
stays separately visible and does not merge into the smoke's result.

## Before you publish the crate

### Breaking-invocation gate (0.2.0 and later)

**0.2.0 changes what a bare `cargo cleanme` does.** It was a read-only Routine
scan on the 0.1.x line; it is a Routine **cleanup**. Any release carrying
ADR 003 must satisfy all three, and a human must confirm them — they are not
checkable by a script in this repository:

1. **`Cargo.toml` `version` is `>= 0.2.0`.** The destructive default cannot ship
   as a `0.1.x` patch. If the tree still says `0.1.x` while the front door
   cleans, stop.
2. **`CHANGELOG.md` has a `Changed — BREAKING` section** naming the bare
   invocation change and the `--dry-run` semantics change, with a 0.1.x → new
   mapping table a user can act on.
3. **The migration table is visible outside the changelog.** A breaking default
   that only appears in a changelog is a breaking default users hit before they
   read it. `README.md` §"Upgrading from 0.1.x" is the **canonical table**;
   `docs/TROUBLESHOOTING.md` §"Upgrading from 0.1.x" and `docs/USAGE.md`
   §"Migration from 0.1.x" must each keep a section that points a reader at
   it, and the greps below check that they do. One source of truth, checked
   copies — not three tables to keep in step by hand.

Verify locally before publishing:

```sh
grep -n '^version' Cargo.toml | head -1
grep -c 'Changed — BREAKING' CHANGELOG.md
grep -c 'Upgrading from 0.1.x' docs/TROUBLESHOOTING.md
grep -c 'Upgrading from 0.1.x' README.md
grep -c 'Migration from 0.1.x' docs/USAGE.md
```

Each of the last four greps must report **at least one** match: `grep -c` on a
single file exits non-zero when the count is zero, so a file that quietly lost
its migration section fails the gate on its own. (The counts themselves are not
fixed — `docs/TROUBLESHOOTING.md` reports more than one today, because it
names the section twice.)

### The package check

`cargo package --locked` and `cargo publish --locked --dry-run` must both
succeed, and you must have looked at what is inside the package:

```sh
tar tzf target/package/cargo-cleanme-<version>.crate | sort
```

The published crate is an intentional subset, and the `include` allowlist in
`Cargo.toml` is its authority — read it there rather than from a list copied
into this document. Planning, tests, scripts, `release/`, `packaging/`, and
`xtask/` are excluded by that allowlist.

`config.toml` **must** be in that list. `src/config.rs` embeds it with
`include_str!("../config.toml")`, and first-use config creation is impossible
without it. `scripts/check-release-contract.py` fails the build if it is ever
dropped.

Then build and test the packaged source, not the checkout:

```sh
mkdir -p /tmp/pkgcheck && tar xzf target/package/cargo-cleanme-<version>.crate -C /tmp/pkgcheck
cd /tmp/pkgcheck/cargo-cleanme-<version>
cargo build --locked --release
python3 scripts/smoke-release-candidate.py ./target/release/cargo-cleanme
```

## Publishing to crates.io

The initial publication needs registry authentication. Prefer trusted
publishing (OIDC) from the release workflow once the crate exists; do not
retain a long-lived token for convenience when trusted publishing is available.
If a token *is* used, it belongs in your credential store, not in the
repository.

Record the resulting package checksum in the closure record. A successful
upload is not release closure.

## External smoke, from outside the repository

Run this from a directory that does not resolve local path or git overrides,
against the published artifacts only:

```sh
cargo install cargo-cleanme --locked
cargo-cleanme --version
cargo cleanme --version
cargo cleanme config show
cargo cleanme config show --format json          # must refuse, exit 2
cargo cleanme scan --format json --no-progress <some path>
cargo cleanme --full --dry-run
cargo cleanme update --dry-run
```

Check each of these:

- `cargo install` resolved only registry dependencies and produced the binary.
- `--version` matches the published version, under **both** spellings.
- Config bootstrap works in an isolated config home.
- A bounded read-only scan works and changes nothing.
- `--format json` emits exactly one document on stdout, with progress and
  diagnostics on stderr.
- `config show --format json` is **refused**, exit `2`, with
  `configuration error: config command does not support --format json; use human
  or log output`. It must never put the config text on a `--format json`
  stdout.
- `cargo cleanme --full --dry-run` exercises the one cleanup path that can
  **refuse before it cleans**. Either the Full reconciliation is fresh and the
  run proceeds without spawning a single `cargo clean` — `--dry-run` spawns
  nothing — or it refuses with exit `2` and
  `configuration error: full reconciliation produced no fresh generation; no
  cleanup commands were run against stale learned roots`. A refusal is a
  correct outcome; a *silent* cleanup against unproven learned roots is not.
  Note the exit code: an incomplete traversal no longer refuses the whole
  operation, but it does make the run exit `1` — a learned root whose coverage
  could not be proven is skipped with the reason code
  `skipped_incomplete_coverage` (a machine field: the JSON envelope's
  `units[].reason_code`; the human surface names the root and the cause
  instead), and the exit code says the boundary was not fully cleaned.
- `update --dry-run` reports already-current rather than offering a downgrade.

A binary installed by Cargo must be **refused**, not updated. `cargo cleanme
update` replaces the running executable in place when it believes the
installation is self-managed, so a misdetected Cargo root means overwriting a
file `cargo install --list` still believes Cargo owns. Check the `--root` form
specifically, not only the default `CARGO_HOME`:

```sh
cargo install cargo-cleanme --version <published> --locked --root /tmp/root
/tmp/root/bin/cargo-cleanme update          # must refuse, exit non-zero
cargo install --list --root /tmp/root       # must still report <published>
```

From 0.1.5 onward the refusal is correct and this check passes as written. It
failed on every release through v0.1.4, where the refusal named no version in
its remediation (`cargo install cargo-cleanme --locked --force` resolves to the
newest release by itself), so assert the *command*, not a version string.
`scripts/post-release-smoke.sh` covers this and fails the release if the
binary's bytes change.

Use an **absolute** path for the bounded scan. An explicitly relative root
resolved zero Cargo workspaces through 0.1.2 — tracked as C015, fixed in 0.1.3 —
so on an older version the scan reports no groups while looking healthy. The two
spellings are equivalent from 0.1.3 onward, but the absolute form costs nothing.

Then exercise the public installers on all three platforms against the real
release, and exercise `cargo cleanme update` from a draft release to the new
candidate as a rehearsal before you publish.

## What you must not do

- Do not rebuild release artifacts after qualification. If the bytes change,
  the qualification is void.
- Do not bypass Eggpack's source-binding or no-clobber rules to make a release
  go through.
- Do not publish if any required target lacks runtime evidence.
- Do not publish if `installer` or `updater` tests are failing.
- Do not publish if the crate version and the release tag disagree. This is now
  machine-checked; do not work around a failure from
  `scripts/check-release-identity.py`.
- Do not publish the crate from `main`. Publish it from a detached checkout or
  worktree of the exact tag.
- Do not self-update a manager-owned installation behind the manager's back.
  `update` already refuses this; do not work around it.

## The release builder is pinned

`release/eggpack/pack.toml` pins an exact Rust release, `1.99.0`, on all five
contracted targets. It used to be `stable`, which meant re-running a release for
the same tag could produce different bytes, so "do not rebuild after
qualification" had no reproducibility guarantee to fall back on. That is fixed.

Two facts must not be confused:

- `1.99.0` is the **release builder** — the compiler that qualified the shipped
  bytes. It is pinned in `release/eggpack/pack.toml` and rendered into the
  generated workflow.
- `1.89` is the **MSRV** — the oldest compiler cargo-cleanme claims to build
  with. It is `rust-version` in `Cargo.toml` and it is unchanged.

The pin only holds if it is regenerated. After editing `pack.toml`:

```sh
python3 scripts/gen-release-workflow-shape.py                       # rewrite the shape
eggpack ci generate \
  --github-policy release/eggpack/github-policy.json \
  --workflow-shape release/eggpack/workflow-shape.json \
  --contract release/eggpack/distribution.toml \
  --output .github/workflows/release-binaries.yml
python3 scripts/gen-release-workflow-shape.py --check               # prove no drift
```

`scripts/check-release-contract.py` refuses a `stable`/beta/nightly or bare
`major.minor` pin, a required target that disagrees with the others, and a
rendered workflow that still says `+stable`. Run it with `--self-test` to see
those refusals actually fire.

## The tag must name the version in the tree

`v0.1.1` shipped from a tag whose bytes were the reviewed ones, but the
`cargo publish` ran from a later commit on `main`. The tag and the publication
disagreed, and nothing machine-checkable noticed.

`scripts/check-release-identity.py` closes that. It binds the tag's form, the
tag's version, `Cargo.toml`, `Cargo.lock`, the revision the tag points at, and a
changelog entry, and it can also check a staged `release-manifest.json` against
the same revision:

```sh
python3 scripts/check-release-identity.py --tag v0.1.2
python3 scripts/check-release-identity.py --tag v0.1.2 \
  --manifest /path/to/staged/release-manifest.json
```

`bash scripts/release-check.sh v0.1.2` runs it as part of the gate.

The publishing order that makes the deviation impossible:

1. Commit the release content, including the version bump and changelog.
2. Tag that exact commit: `git tag v0.1.2`.
3. `bash scripts/release-check.sh v0.1.2` on a **clean** tree at the release
   commit. It refuses a dirty tree. The gate comes **after** the tag, not
   before it: the identity check refuses a tag that does not exist, and the
   published-count check compares the count the release publishes with the
   repository's tags.
4. Verify the tag: `python3 scripts/check-release-identity.py --tag v0.1.2`.
5. Dispatch Eggpack at `v0.1.2`, qualify, and stage the draft.
6. Publish the crate **from a detached checkout of the tag**, not from `main`:

   ```sh
   git worktree add /tmp/cargo-cleanme-publish v0.1.2
   cd /tmp/cargo-cleanme-publish
   python3 scripts/check-release-identity.py --tag v0.1.2
   cargo publish --locked
   ```

7. Only after the crate is published, return to `main` and continue planning or
   closure documentation there.

Publishing from `main` after tagging is the specific deviation to avoid. If the
tree on `main` has moved on, the crate and the release would describe different
commits while carrying the same version.

The 0.1.0 release also shipped a defect that no test could catch, because the
feature depended on a live third-party service and every test was a fixture.
Run the external smoke in `docs/RELEASING.md` against a *staged draft* before
publishing anything, not only after. The registry's User-Agent policy is not
something a fixture can model.

## Post-release

Record the exact source revision, the tag, the crates.io package checksum, the
workflow run id, the draft and public release ids, the full asset inventory with
every SHA-256, per-platform installer smoke results, the updater rehearsal
result, the completions/manpage drift result, the benchmark and binary-size
table, and every unresolved finding with its disposition.

Write it to `plans/closure/<subsystem>/<NNN>-status.md` and reference it from
`plans/registry.md`. A corrective that is fixed but not yet carried by a
published release stays **open**, not closed: `v0.1.2` was held open precisely
because publication alone is not evidence that the live updater works, and
closing it on publication would have hidden a real defect. Closure needs a
published release *and* a rehearsal of the previous release into it.
