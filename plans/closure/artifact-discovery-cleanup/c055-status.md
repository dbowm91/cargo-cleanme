# C055 — Cargo package staging and unproven-root reporting: closure record

Status: **closing — implemented and verified; the hosted lanes are green;
not yet published.** The milestone stays **open** until a published release
carries it (`AGENTS.md` §6). This record does not authorize a release.

Plan: `plans/implementation/artifact-discovery-cleanup/c055-cargo-package-staging-and-unproven-root-reporting-corrective.md`
Repository baseline: `main` at `49be99d` (published v0.2.15)
Date: 2026-12-09
Implementation commit: **`6b70e4b`** — `fix(src): C055 - the staging area, the unproven root, and the scope-dependent verdict`.

## What this closes

Three findings from the operator-directed live review of 2026-12-08/09 of
cargo-cleanme 0.2.15.

1. **D1.** A `cargo package` staging directory inside an output root made the
   whole root ineligible and unsized, although Cargo itself removes that
   staging area. The rule's premise — *a manifest under the measured root
   means the root holds checked-in sources* — is false for a directory Cargo
   generated.
2. **D2.** An unproven learned root decided the exit code (`1`) and was
   absent from the JSON machine contract: the envelope reported
   `scope_blocked: false`, `skipped: 0` and `failed: 0`, and only a stderr
   line disclosed it.
3. **D3.** The same output root was cleanable alone and refused in scope, so
   the operator's answer depended on the spelling they used.

## The three dispositions

### D1 — fixed by a structural discriminator

Cargo's staging area is recognised by its **shape**, not by its name: a
directory is Cargo's staging area only when it holds a manifest-shaped file
**and** a sibling regular file named `<manifest-name>.orig` — the manifest
Cargo wrote beside the one it normalized (`src/traverse.rs:359-375`). The
parent directory's name is deliberately not consulted, so a `target-dir`
that is not named `target` is covered and a directory that genuinely holds
the operator's sources is not exempted by accident.

The classifier **fails closed** (`src/traverse.rs:359-375`): a directory that
cannot be read, a staging area that has not finished being written, and an
ordinary package directory all leave the root refused and unsized. A staging
hit does **not** end the walk (`src/traverse.rs:383-394`), so a genuine
package directory *below* a staging area still disqualifies the root.

The spawn-time re-proof uses the **same measurement** (`src/cleanup.rs:5049-5070`),
so a staging area that appears between the sizing and the spawn is judged the
same way at both points (I4).

### D2 — fixed additively, and the shape is an assumption

`result.unproven_roots` carries `{root, detail}` for each unproven learned
root (`src/output.rs:83-86`) and `summary.unproven_roots` carries the count
(`src/output.rs:110-122`). `schema_version` stays `1`; no reason code and no
`DiagnosticCategory` was added; `roots_blocked` is still absent, and the
pin on its absence still holds.

**The owner did not answer the questionnaire that put the shape to them.**
The implementation proceeded on the recommended default, and the choice is
recorded in the plan's Implementation notes as an assumption, not a decision:
the shape is observable to a machine consumer, and the owner reserved it.

The **log** surface keeps its own discipline: `unproven_roots=N`, a count and
never a path (`src/output.rs:446-450`). The two surfaces stay separate (I7).

### D3 — fixed narrowly

WP-B settled the derivation: an enclosing workspace's `cargo clean` removes
only its own `target/`, and a nested independent workspace's own target
directory **survived** the enclosing clean. The enclosing scope's refusal of
that directory was therefore over-conservative, and D3 is a defect rather
than a correctness requirement.

The fix exempts **one** clause: a covering root that is exactly a resolved
workspace's own output target or build path, physical or logical
(`src/workspace.rs:1585-1593`, applied at `src/workspace.rs:2013`). The
checks that name the *victim* package — `contains(c, &m.source_root)`,
`is_conventional_source_dir`, `inside_package_source_on_disk`
(`src/workspace.rs:1604-1615`) and `nested_package_overlap` — are untouched,
and the spawn-time re-proof carries the same exemption
(`src/cleanup.rs:5254-5283`).

## Requirement-to-evidence matrix

| Invariant | Evidence |
||---|
| **I1** The universe may only grow. | No discovery, classification-universe or anchor code changed. The diff under `src/` touches `traverse.rs`, `workspace.rs`, `cleanup.rs`, `output.rs` and `main.rs` only. |
| **I2** `Uncertain` is unchanged. | `a_manifest_directory_under_the_root_is_reported` and `a_manifest_at_the_root_makes_the_root_the_package_directory` (`src/traverse.rs`) keep the source-directory refusal, and `a_package_directory_below_a_staging_area_still_disqualifies_the_root` adds the case the fix could have over-reached on. |
| **I3** The destructive mechanism is unchanged. | Deletion is still `cargo clean`, one invocation per unit. `cargo_clean_removes_the_packaging_staging_area` (`src/cleanup.rs`) asserts the staging area is removed by Cargo, not by the tool. |
| **I4** The spawn-time re-proof keeps its shape. | `a_staging_area_that_appears_after_the_sizing_is_judged_the_same_way` (`src/traverse.rs`) and `a_staging_area_in_the_output_root_reaches_cargo` (`src/cleanup.rs`). The re-proof calls `traverse::measure_single_target` (`src/cleanup.rs:5049`), so the discriminator is not duplicated. |
| **I5** The classifier fails closed. | `a_half_written_staging_area_is_not_proven_to_be_staging` (`src/traverse.rs`). |
| **I6** The contract's shape is unchanged except where D2 says otherwise. | No reason code and no `DiagnosticCategory` was added. `schema_version` stays `1`. |
| **I7** The log surface keeps its disclosure discipline. | `the_log_line_counts_the_unproven_roots_and_discloses_no_path` (`src/output.rs`). |
| **I8** No new spawn site. | The `src/` diff adds no `Command::new("cargo")`. Every external `cargo` invocation still goes through the `CargoRunner` / `CleanupRunner` seams. |

| Test | Discriminating input |
||---|
| **T1** | A staging area under the measured root — the root is measured and cleanable. |
| **T2** | `cargo clean` against such a workspace — the staging area is removed by Cargo. |
| **T3** | A genuine package directory below the staging area — the root is still refused. |
| **T4** | A half-written staging area — refused, not sized, not cleaned. |
| **T5** | A staging area appearing between the sizing and the spawn — judged the same way at both points. |
| **T6** | An unproven learned root with no workspace under it — present in the JSON envelope. |
| **T7** | The same run in the log format — the path is not disclosed. |
| **T8** | A run whose only problem is an unproven root — exit `1`, and the envelope explains it. |
| **T9** | The nested independent workspace's own target directory — cleanable in the enclosing scope. |
| **T10** | The existing `Uncertain` cases — unchanged. |

The pinning test was rewritten **first** (WP-G):
`a_package_directory_under_the_root_is_reported` asserted the behaviour D1
changes. It was split into `a_manifest_directory_under_the_root_is_reported`
and `a_manifest_at_the_root_makes_the_root_the_package_directory`, the
staging case was added, and a **red run proved the new tests fail against the
pre-C055 behaviour** before the fix was restored.

## WP-A — the discriminator, proved on two machines and two Cargo versions

| Host | Cargo | Observation |
|---|---|---|
| macOS 26.6.2 arm64 | 1.100.0 | `cargo package --allow-dirty` writes `target/package/wpaprobe-0.1.0/` holding `Cargo.toml`, **`Cargo.toml.orig`**, `Cargo.lock`, `src/lib.rs`; beside it `wpaprobe-0.1.0.crate` and a transient `target/package/tmp-crate/`. `cargo clean --dry-run --verbose` matched **9** lines containing `package/`; the summary was `28 files, 41.9KiB total`. |
| Ubuntu, `sugarwookie@192.168.182.143`, Linux 6.8.0-149-generic | 1.99.1 | Same shape: `target/package/wpaprobe-0.1.0/` with `Cargo.toml`, **`Cargo.toml.orig`** (101 bytes), `Cargo.lock`, `src/lib.rs`; beside it `wpaprobe-0.1.0.crate` and `target/package/tmp-crate/`. `cargo clean --dry-run --verbose` matched **9** lines containing `package/`; the summary was `26 files, 45.3KiB total`. |

Both WP-A stop conditions are cleared on both hosts: the staging area carries
`Cargo.toml.orig` on both Cargo versions, and `cargo clean` does remove it.

## WP-B — D3 settled

Fixture: an enclosing workspace with a nested **independent** workspace at
`outer/tests/nested` (its own `[workspace]` table, its own `target/`).

- The enclosing `cargo clean --dry-run --verbose` matched **0** lines
  mentioning `tests/nested`.
- The real enclosing `cargo clean` reported `Removed 22 files, 43.1KiB`,
  removed the outer `target/` and **left the nested `target/` in place**.
- Only the nested workspace's own `cargo clean` removed it.

**The enclosing workspace's `cargo clean` cannot reach the nested workspace's
own target directory, so the enclosing scope's refusal was over-conservative
and D3 stands as a defect.**

## The live rehearsal

Both rehearsals were `--dry-run` runs from the machine's `~/projects`. **No
`cargo clean` was executed on either host**, and neither host's learned state
changed: each file's md5 was taken before and after and compared.

### macOS — `~/projects`, 2026-12-09

Binary: this tree's `target/debug/cargo-cleanme`. Exit **0**, 40.41 s.
`discovered_manifests=1026`, `resolved_workspaces=348`, `units_considered=5`,
`scope_blocked=false`, `unresolved_ownership=50`, `selected_roots=[
`/Users/davidbowman/projects`]`. Envelope summary `simulated=4, skipped=1,
failed=0, diagnostics=50, unproven_roots=0`.

| Unit | Outcome | Bytes (the tool's figure) |
||---|---|---|
| `codegg/.worktrees/feat-auto-20261128-eff72923` | simulated | 101,216,915,456 |
| `gregg/.worktrees/feat-auto-20261114-5a9d5203` | skipped_safety | 3,916,824,576 |
| **`snip-it`** | **simulated** | **3,368,005,632** |
| **`i2pr/tests/external-app-consumer`** | **simulated** | **322,387,968** |
| `eggsearch/.worktrees/feat-auto-20261126-82ca75e6/bindings/python` | simulated | 8,192 |

**`snip-it` is named and sized, and `i2pr/tests/external-app-consumer` is
cleanable in the enclosing scope.** Neither was, before this corrective.
`du -sm` over the same two paths gives 2,981 MB and 308 MB; the tool's own
figures are not reconciled with `du -sm` and neither is copied from the other.

The learned state was **unchanged across the rehearsal**:
`~/Library/Application Support/cargo-cleanme/discovery-state.json`, md5
`7373bad8c1aa928b75ae7494a182bff0` before and after. (This host has no
`~/.local/state/cargo-cleanme/discovery-state.json`; that path is the Ubuntu
host's.)

**The scope of that claim is the rehearsal, not the session.** The file's
md5 afterwards differs, because the repository's own test suite publishes
into the live state: a single `cargo test --all-targets --all-features` run
adds **about a thousand** entries and removes none, every one a
`/var/folders/…/T/.tmpXXXXXX/` fixture. Measured against the restored
baseline on this tree, the file went from **38,394** entries (md5
`7373bad8c1aa928b75ae7494a182bff0`) to **39,408** (md5
`53f6a08c461d2e0b8e904117c923c396`), with `learned_roots` unchanged at 18
and `last_full_at` unchanged. The total is not a constant: three runs of
that command against that tree measured **1,002**, **1,013** and **1,014**.
The pre-session backup already held **36,432** such entries, so the debris
predates this work by months. The defect is
carried by
[C056](../../implementation/code-quality/c056-test-suite-live-state-pollution-corrective.md)
and is **not fixed** here — it is in the tests, not the product. The live file
was restored after the final ladder run, so the md5 is again
`7373bad8c1aa928b75ae7494a182bff0` — the file is **byte-identical** to the
pre-session backup, which is what the md5 match proves, because the entries
the final run added were removed and the file re-serialized to the same
bytes. The **pre-existing** 36,432 fixture entries were deliberately left in
place, because removing them is an operator decision on the user's own state
and not a code change.

### Ubuntu — `~/projects`, 2026-12-09

Binary: this tree's source, built on the host (`cargo build`, cargo 1.99.1).
Exit **0**, 14.31 s. `discovered_manifests=360`, `resolved_workspaces=103`,
`units_considered=5`, `scope_blocked=false`, `unresolved_ownership=3`,
`selected_roots=[/home/sugarwookie/projects]`. Envelope summary
`simulated=5, skipped=0, failed=0, diagnostics=3, unproven_roots=0`.

| Unit | Outcome | Bytes (the tool's figure) |
||---|---|---|
| **`eggress`** | **simulated** | **74,588,946,432** |
| `i2pr` | simulated | 64,623,427,584 |
| `eggserve` | simulated | 56,558,346,240 |
| `eggserve/crates/eggserve-python` | simulated | 558,968,832 |
| `eggserve/fuzz` | simulated | 251,322,368 |

**`eggress` is named and sized.** Before this corrective it was refused for
its `target/package/` staging area and never sized. `du -sm eggress/target`
gives 68,008 MB; the tool's figure is not reconciled with it.

The learned state was **unchanged**:
`~/.local/state/cargo-cleanme/discovery-state.json`, md5
`c7ad37b8b04d277dc55a65961a086871` before and after.

## Verification commands

Run in the order `AGENTS.md` §3 sets, **after** the documentation corrections below were applied. Every step was executed on this tree and every step passed; the results are quoted, not summarised.

| # | Command | Result |
|---|---|---|
| 1 | `cargo fmt --all -- --check` | exit `0`, no output |
| 2 | `cargo clippy --all-targets --all-features -- -D warnings` | exit `0`; the only warning is the pre-existing `package.homepage` redundancy in `Cargo.toml` |
| 3 | `cargo test --all-targets --all-features` | exit `0` — **624** lib, **12** bin, **2** xtask, **79** `cli_contract`, **4** `end_to_end`, **0** in the traversal example; **0 failed** |
| 4 | `python3 scripts/check-fixture-portability.py --self-test` then the gate | "self test passed; all four rules verified in both directions" / "40 fixture file(s) clean" |
| 5 | `python3 scripts/check-doc-citations.py --self-test` then the gate | "self test passed; all rules verified in both directions" / "17 document(s) clean" |
| 6 | `python3 scripts/check-selector-qualification.py --self-test` then the gate | "self test passed" / "9 profile-qualified and 2 package-qualified Cargo release(s) agree across the runtime allowlist, the policy, the hosted matrix, and the script" |
| 7 | `python3 scripts/check-source-comments.py --self-test` then the gate | "self-test passed" / "no comment in src/ names a plan, corrective, ADR, or section identifier" |
| 8 | `python3 scripts/check-proof-reason-codes.py --self-test` then the gate | "self test passed; all rules verified in both directions" / "clean; every ProofFailure carries an explicit reason code and the prose classifier has one caller" |
| 9 | `python3 scripts/check-published-counts.py --self-test` then the gate | "self test passed; every rule verified in both directions and every publication site located" / "every published count matches the tree it describes" |
| 10 | `cargo run --quiet --features dev-tools --bin generate-docs -- --check` | "generate-docs: 13 artifacts match the clap model", exit `0` |
| 11 | `cargo +1.89 check --locked --all-targets` then `cargo +1.89 test --locked --all-targets` | exit `0` for both — **624** lib, **12** bin, **79** `cli_contract`, **4** `end_to_end`, **0** in the traversal example; **0 failed** |

One gate outside the ladder was also run: `python3 scripts/check-release-contract.py` — "5 contracted targets, 11 release assets, wrappers aligned", exit `0`.

**Not run**, and therefore not claimed: `scripts/release-check.sh` (the 27-step pre-release gate). It is a **pre-release** gate and this is not a release — `AGENTS.md` §3 says the ladder above is the ordinary gate and that the full one is not routine verification — so it was deliberately not run, and nothing here depends on it.

**The hosted lanes ran and were green.** Run **`48244126802`** on the commit `6b70e4b`, push event, every job reporting its own result: `checks (ubuntu-latest)`, `checks (macos-latest)` and `checks (windows-latest)` — success; `msrv` — success; `generated-docs` — success; `source-hygiene` — success; `installers (ubuntu-latest)`, `installers (macos-latest)` and `installers (windows-latest)` — success; `benchmark` — success. The two other workflows on the same commit were green as well: the *Release drift guard* (run `48244127676`) and the *Cargo selector qualification* (run `48244126838`).

That is the evidence the plan's closure requirement 6 asks for: the staging-area fixture and the permission-denied fixture ran on all three platforms, and the library's real-`cargo package` case passed on Windows and macOS as well as on ubuntu. The local gate (`scripts/check-fixture-portability.py`) stays the proxy that proves a fixture can run where it reports success; the hosted lanes are the proof that it does.

**The MSRV lane was run locally**, on toolchain 1.89, with the same two commands the hosted `msrv` job runs and the same `--locked` flag, against this tree. It is the only lane this change has executed on a second compiler, and the real-`cargo package` case passes on 1.89 as well as on 1.100. What the hosted job adds over the local run is the hosted host, and nothing else about the commands.

That run **did** add fixture entries to the live learned state, which is the pre-existing defect C056 records and this change deliberately does not fix. The state was restored afterwards: the entries the two MSRV runs added were removed and the file was re-serialized to the pre-session baseline, md5 `7373bad8c1aa928b75ae7494a182bff0`, **38,394** entries, **18** learned roots, `last_full_at` `1791351921` — byte-identical to the pre-session backup.

## Corrections to pre-existing documentation drift

This pass found and corrected drift that **predates** C055, and recorded the drift it found but did not correct. Every correction was made by reading the source, not by arithmetic.

### The published counts

The published module sizes and the per-file test distribution were stale: `error.rs` was published as 16 lines (the file has 17), `main.rs` as 2,656 (it had 2,624 at the baseline), `domain.rs` as 500 (it has 530), and the overview's naive "lines before the first `#[cfg(test)]`" reading of `output.rs` as 272 when the first `#[cfg(test)]` is at 273. Every figure was re-derived from `src/` and corrected, and the rows for the files this corrective changed were re-derived again against the tree it produced — `main.rs` is 2,644 lines and `output.rs` 1,205. The `src/` total the corpus publishes, **47,828**, was re-derived and is correct. Recorded as C036 D93.

### The citation corpus

Every explicit `file.rs:N` citation in `architecture/` was classified against the citation manifest: **2,569** citations, of which **2,482** were carried unchanged, **87** were flagged as naming content the manifest did not record, and **2** were rewritten in place. All **87** were read against the current source before the manifest was touched. Four were genuinely wrong and were corrected in `architecture/10-reporting.md`:

| Was | Now | What it names |
|---|---|---|
| `output.rs:215-229` | `output.rs:196-209` | the `before_bytes` three-key projection (twice) |
| `main.rs:508-521` | `main.rs:695-705` | the cleanup `--stats` stderr block (twice) |
| `main.rs:1750-1767` | `main.rs:2108-2114` | the scan `--stats` block |

The manifest was then regenerated: **2,313** cited blocks across **19** files, **87** added, **81** retired, and exactly **one** in-place rewrite accepted (`architecture/13-orchestration.md` to `src/main.rs:443-522`, the whole `run_cleanup` function, whose body changed by one word — `report` became `&mut report`). A second regeneration followed, after finding 117 was added below, and added the **two** blocks that row cites: **2,315** cited blocks across **19** files, **89** added in total, **81** retired.

The **bare** `:N` form inside the deep dives is not machine-gated (`AGENTS.md` §6) and was **not** re-derived corpus-wide. The corrections above are the ones this pass read and made.

A **re-pointer script** was run against the corpus during this pass, and a
replay of its exact edit application proved that it wrote **zero** bytes: it
sliced within-line match offsets against the whole document, so every
replacement matched nothing and each file was rewritten byte for byte. The
corpus was therefore never moved and **no rollback was needed**. The script's
own output claimed 1,074 re-pointed citations, which is why the fact is
recorded here rather than left behind in a scratch tree that has been deleted.

### The drift this pass found and recorded rather than fixed

Two clusters were found and recorded in C036 as **Open**, because they are not this plan's to fix and the corpus-wide re-derivation belongs to C036:

- **D95** (new) — the reporting and progress deep dives point at a `main.rs` region that no longer holds the report emission. The scan report is written at `main.rs:2000-2007`, `:2009-2012` and `:2015`; the corpus still cites `main.rs:1653`, `:1646-1650`, `:1637-1645` and `:1658`, which hold the `EmitReport` enum and the `ScanOutcome` struct. **The drift predates this pass** — at the baseline, `main.rs:1653` was already `code: i32`.
- **D96** (new) — thirteen deep dives publish a file size the tree no longer has (`src/cli.rs` as 2,885 against 2,872; `src/policy.rs` as 1,673 against 1,693; `src/workspace.rs` as 7,716 against 8,012; and ten more, including `tests/cli_contract.rs` as *5345 lines, 83 tests* against *5209 lines, 81 tests*). Eleven were already stale at the baseline. The authoritative table, `architecture/overview.md` §3.1, is re-derived and gated and is correct.

Two **Open** rows were given fresh evidence, because the rows describe the live tree: **D91**'s helper and call-site citations and **D92**'s fixture range were re-pointed at the current source. The drift the rows describe — the deep dives' own prose — stays open.

## Known limitations and unresolved findings

- **The D2 envelope shape is an assumption, not an owner decision.** The
  questionnaire that put the shape to the owner was not answered. If the
  owner prefers a count only, or wants `roots_blocked` exposed, that is a
  contract change with its own plan.
- **No staging diagnostic is emitted.** WP-C asked for a distinct diagnostic
  for the staging case and the source case; the implementation emits none,
  because I6 puts the reason-code and diagnostic-category vocabulary outside
  this plan's scope. The operator cannot see in the report that a staging area
  was found and exempted. Making it visible needs its own plan.
- **The hosted lanes ran, and the evidence is one commit wide.** The
  staging layout and the permission-denied shape are platform-shaped, and
  the corpus's own gate (`scripts/check-fixture-portability.py`) is the
  local proxy. The ubuntu, macOS and Windows CI lanes for this change have
  now executed on the commit `6b70e4b` (run `48244126802`) and every job
  reported success. What that evidence does **not** cover is a later
  change to the same shapes: it is a green lane for this commit, not a
  standing guarantee.
- **The corpus's bare `:N` citations are not machine-gated and were not
  re-derived corpus-wide.** `AGENTS.md` §6 says so, and the corpus-wide
  re-derivation belongs to C036 (the documentation-drift corrective). The
  citations C055 wrote were re-derived by reading.
- **The test suite publishes into the developer's live learned state.**
  Twelve `scan` spawn sites in `tests/cli_contract.rs` run the real binary
  without redirecting the state directory, so `cargo test` records the
  suite's own fixtures in the machine's `discovery-state.json` — about a
  thousand entries in a single `cargo test` run here (1,002 to 1,014
  across three measured runs), and 36,432 already present before this work
  began. It was found by measuring the file's md5 around the ladder,
  which nothing in this repository had done before. It is **not fixed**: the
  defect is in the tests, and `AGENTS.md` §5 says a plan which finds a
  defect writes a corrective rather than fixing it in place. It is carried
  by
  [C056](../../implementation/code-quality/c056-test-suite-live-state-pollution-corrective.md),
  which is **proposed** and carries no owner decision yet. Recorded as
  overview finding 117.

## Disposition

**Conditionally closed.** The three defects are fixed and committed at
`6b70e4b`, the local ladder is green, and the hosted ubuntu, macOS and
Windows lanes are green on that commit. The milestone stays **open** until
a published release carries it. The D2 shape and the missing staging
diagnostic are recorded above as the two things this corrective
deliberately did not decide.
