# C056 — Test-Suite Live-State Pollution Corrective

Status: **proposed** (raised 2026-12-09; not implemented, not published)

Date: 2026-12-09.

Raised by the C055 close-out, which found that the repository's own test
suite publishes into the developer's live learned state. The defect predates
C055 by a long margin; C055's verification ladder is only what noticed it.

Repository baseline: `main` at `49be99d` (0.2.15 published).

Corrects: nothing. This plan records a defect and proposes its remedy; it
changes no production behaviour and no test behaviour yet.

Related: C055 (the corrective whose close-out found this),
`architecture/14-testing-and-verification.md` (the integration suite's
contract), C028 (the corrective that introduced the isolated-state fixture
these cases should have used).

## Objective

Make `cargo test` stop writing into the developer's live learned state, so
that running the suite cannot change the machine the suite is testing on.

## Non-goals

- Not a change to what the learned state *is*. The format, the schema
  version, the retention rules and the publish path are unchanged.
- Not a change to the tool's behaviour on a developer's machine. The defect
  is in the **tests**, not in the product: the product publishes when a scan
  reconciles, and that is correct.
- Not a fix of the pre-existing pollution already present in the file. This
  plan records that pollution as evidence; removing it is an operator
  decision, not a code change, and the cleanup is not scripted here.
- Not a change to the `scan` contract. The suite must keep exercising the
  real `scan` subcommand.

## The measured baseline

Measured on this machine, 2026-12-09, after the C055 ladder's
`cargo test --all-targets --all-features` step.

`~/Library/Application Support/cargo-cleanme/discovery-state.json`:

| | `projects` entries | `learned_roots` | `last_full_at` |
|---|---|---|---|
| Before the ladder run | 38,394 | 18 | 1791351921 |
| After the ladder run | 42,427 | 18 | 1791351921 |

**4,033** entries were added, and **none** was removed. Every one of the
4,033 is a test fixture: each `manifest` path lies under a
`/var/folders/…/T/.tmpXXXXXX/` temporary directory, and the set contains
**zero** non-fixture entries. The additions carry the observed timestamps of
the test runs themselves — 02:13:32–02:13:39, 05:44:34–05:44:43,
05:45:09–05:45:20 and 05:47:45–05:47:56 — and the file's own mtime is
05:48:03, twenty-three seconds after the build that preceded the run.

That 4,033 is the total across **four** ladder runs, not one. Measured
against a known baseline on the final tree, a single
`cargo test --all-targets --all-features` adds **about a thousand**
entries and removes none: the file went from **38,394** entries (md5
`7373bad8c1aa928b75ae7494a182bff0`) to **39,408** (md5
`53f6a08c461d2e0b8e904117c923c396`), with `learned_roots` unchanged at 18
and `last_full_at` unchanged. Every one of them is a fixture, with **zero**
non-fixture entries.

**The per-run total is not a constant, and it was re-measured rather than
copied forward.** Three runs of that same command against that same tree on
2026-12-09 measured **1,002**, **1,013** and **1,014** entries. The last of
the three was decomposed by path: **1,001** in one batch — the 1,000
`orphan-{index}` fixtures and the one `healthy` sibling — and **one** more,
a single `project/Cargo.toml`. The runs differ in whether the 10-entry
batch lands with them. **1,014 is therefore one measurement inside an
observed range of 1,002 to 1,014, not a constant** — and the claim the
corrective rests on is the stable one: a run adds about a thousand fixture
entries, removes none, and adds no non-fixture entry.

The defect is not a property of one toolchain. Two later
`cargo +1.89 test --locked --all-targets` runs — the command the hosted
`msrv` job runs — added **2,206** entries between them and removed none,
which is the same per-run shape. The two commands differ in that the MSRV
one does not enable `dev-tools`, so the `xtask` tests do not run, but every
unisolated `scan` spawn site runs on both. The 2,206 is recorded as
evidence that the pollution reproduces on a second compiler, not as a
replacement figure.

The additions are not evenly spread, and the shape was **re-derived from the
whole 38,394-entry baseline** rather than carried forward. It is three
shapes, not two:

- **1,001-entry batches**, 36 of them in the baseline. These are the 1,000
  `orphan-{index}` fixtures plus one `healthy` sibling created by
  `repeated_real_cargo_failures_are_grouped_without_losing_json_diagnostics`
  (`tests/cli_contract.rs:569-597`).
- **10-entry batches**, 31 of them. Two of the ten are the `alpha`, `beta`
  and `cause-2`…`cause-9` fixtures created by
  `cargo_failures_with_shared_generic_line_keep_distinct_cause_groups`
  (`tests/cli_contract.rs:858-876`); the other eight are unclassified.
- **single-entry batches**, 34 of them a `project/Cargo.toml` and 87 others.

One batch in the baseline is none of these: **1,939 entries** at a single
timestamp, which is the legitimate full-machine reconciliation of 2026-10-07
— its timestamp is the file's own `last_full_at`. The baseline is therefore
**36,432** fixture entries and **1,962** others, and the 1,939 are most of
the latter. That is why the debris is "the suite wrote junk on top of a
legitimate record" and not "the tool wrote junk".

Both fixtures exist to make Cargo *fail* in a controlled way. A failing
Cargo resolve leaves the manifest unresolved, and the scan records what it
saw — into the live state file, because nothing redirects it.

The file's `learned_roots` list is unchanged in content: the same 18
roots, in a different order. `last_full_at` is unchanged, so the
publication was a **scoped** reconciliation (`src/main.rs:1919`), not a Full
one.

### The pollution predates this work

The pre-session backup of the same file, taken 2026-12-08 23:36, already
contained **36,432** fixture entries out of 38,394 — that is, 95 % of the
file was already test debris, with `observed_at` values reaching back to
2026-11-15. Every `cargo test` run on this machine has been adding to it.
C055's ladder is not the cause; it is the first time the file was
*measured* after a run.

### The mechanism

`state_path()` resolves the state file from the platform's own
per-user data directory (`src/discovery_state.rs:601-610`), with no
override. The contract suite spawns the real binary, and the `scan`
subcommand publishes its reconciliation (`src/main.rs:1919`). So any test
that spawns `scan` writes to the live file unless it redirects the state
directory first.

Twelve spawn sites do not redirect it:

`tests/cli_contract.rs:487`, `:539`, `:600`, `:819`, `:901`,
`:942`, `:2950`, `:3222`, `:3314`, `:3340`, `:3469`, `:3512`.

By contrast, the ten spawn sites that already isolate do so by overriding
`$HOME` and `$XDG_STATE_HOME` — the pattern the `StaleLearnedFixture`
helper establishes (`tests/cli_contract.rs:3766-3769`, `:3890-3891`).
Two of the twelve sit inside
`cargo_failures_with_shared_generic_line_keep_distinct_cause_groups`
(`:901`, `:942`), which is why the 10-entry batch appears twice.

## Defects

### D1 — The contract suite publishes into the developer's live learned state

Twelve `scan` spawn sites in `tests/cli_contract.rs` run the real binary
without redirecting the state directory, so the suite's fixtures are
recorded in the developer's own machine state.

The harm is not the bytes. It is that **the suite changes the machine it
is measuring**, which breaks the premise that a test observes rather than
mutates. Two consequences follow directly:

1. The learned state accumulates a permanent tail of dead fixture paths —
   95 % of the file's entries on this machine already are such — which
   slows every later `scan` and makes the file's growth a function of how
   often the suite has been run rather than of the machine's real projects.
2. Any evidence of the form "the learned state was unchanged across this
   operation" is void if the test suite ran in the same window. The C055
   rehearsal's own md5 check was taken *before* the ladder, and the file it
   describes has since changed.

**Why previous verification missed it.** The suite's contract was written
around the *output* of the binary, and every case asserts on stdout, stderr
or an exit code. Nothing asserted on the state file's *aftermath*, because
no case looked. The isolation that exists was added per case, for cases
that needed a prepared state, not as a property of the harness — so the
twelve sites that did not need a prepared state inherited the default,
which is the developer's real file. The pre-existing debris was invisible
for the same reason: the state is *advisory* (it never authorises
cleanup), so a polluted file still produces correct behaviour, and no gate
reads it. The defect was found only because C055's close-out measured the
file's md5 before and after a run that included the ladder — a check this
corrective, and this repository, had never made.

### D2 — No guard prevents a new spawn site from inheriting the default

The twelve sites are a **count**, not a rule. Nothing in the repository
stops the next `scan` spawn site from adding a thirteenth. The
`StaleLearnedFixture` helper exists and does the right thing, but it is
opt-in, and a case that does not need a prepared state has no reason to
reach for it.

## Invariants

- **I1** The contract suite writes nothing outside its own temporary
  directories. The developer's learned state, configuration and Cargo home
  are untouched by `cargo test`.
- **I2** The suite still exercises the real `scan` subcommand against the
  real binary. The remedy is a redirected state directory, not a mocked
  publisher.
- **I3** Every spawn site that can publish sets the state directory
  explicitly — including the ones that publish nothing today, because the
  argument list is the thing that changes.
- **I4** A new spawn site that forgets the redirect fails the build. The
  property is enforced, not remembered.
- **I5** No production behaviour changes. The product's publish path, the
  state format and the schema version are untouched.
- **I6** No new production spawn site is added (AGENTS.md, "One spawn
  boundary").
- **I7** The remedy does not depend on a developer's machine layout, and
  the redirect works on the Windows lane as well as the Unix lanes.

## Production changes

**None.** This is a test-hygiene defect. The product's behaviour — publish
on a scoped reconciliation — is correct and stays.

## Work packages

### WP-A — Redirect every publishing spawn site

Give every spawn site in `tests/cli_contract.rs` an explicit state
directory. The mechanism the suite already uses is
`$HOME`/`$XDG_STATE_HOME`, chosen so the Windows lane's known-folder
APIs are covered by the `$HOME` override (the reason
`StaleLearnedFixture` documents at `tests/cli_contract.rs:3766-3769`).
A small helper that returns the overrides, applied at every spawn site,
is preferable to twelve hand-written overrides.

### WP-B — Make the harness enforce the property

Add a guard that fails when a spawn site in the contract or end-to-end
suites can publish without a state-directory redirect, and a self-test that
feeds it a known-bad sample and requires a failure — the shape
`AGENTS.md` §5 requires of every new guard. It belongs beside
`scripts/check-fixture-portability.py`, which already guards fixtures
that would not run where they report success.

### WP-C — Decide the fate of the existing debris

The file already holds 36,432 dead fixture entries. Two questions the
owner should answer, which this plan does not:

1. Should the tool learn to expire unresolved project observations, so
   that a fixture path that no longer exists is eventually dropped? This is
   a production change with its own authority question.
2. Should a one-off cleanup of the accumulated debris be performed on
   affected machines? That is an operator action on their own state, not a
   code change.

## Required tests

- **T1** The contract suite, run against a live state file with a known
  md5, leaves that file byte-identical. This is the discriminating case:
  it fails against the current tree and passes after WP-A.
- **T2** The guard's self-test fails on a sample containing an unredirected
  publishing spawn site, and passes on the corrected tree.
- **T3** A `scan` case still observes its own fixture's diagnostics — the
  redirect must not silence the behaviour the suite exists to check.
- **T4** The `$HOME`/`$XDG_STATE_HOME` redirect is verified to be
  effective on the Windows lane, where the known-folder APIs ignore
  `$XDG_STATE_HOME`.

## Verification commands

The ladder in `AGENTS.md` §3, in order, plus:

```sh
# T1: the live state must be byte-identical across the suite
md5 -q "$HOME/Library/Application Support/cargo-cleanme/discovery-state.json"
cargo test --all-targets --all-features
md5 -q "$HOME/Library/Application Support/cargo-cleanme/discovery-state.json"
```

Both md5 values must be equal. A difference is the defect reproducing.

## Documentation updates

- `architecture/14-testing-and-verification.md` — the integration suite's
  contract gains the isolation property.
- `architecture/06-discovery-state.md` — the state path's resolution, and
  the fact that the suite redirects it.
- `.skills/test-evidence/SKILL.md` — the rule that a test observes rather
  than mutates.
- `plans/registry.md` and `architecture/overview.md` §10 — the finding
  and this plan's row.

## Compatibility

None. No product behaviour, no output, no exit code and no state format
changes. The suite's assertions are unchanged; only the state directory the
child process sees changes.

## Rejected alternatives

- **Mock the publisher in tests.** Rejected: it would stop exercising the
  real publish path, which is what I2 forbids. The defect is in the
  environment, not in the code under test.
- **Have the suite clean up after itself.** Rejected: a cleanup that
  restores the file would have to read and rewrite the developer's real
  state, which is a larger write than the one being avoided.
- **Add a production environment override for the state path.** Rejected as
  out of scope: a new production surface needs its own authority, and the
  override the tests need is already available through the platform's own
  per-user directory resolution.
- **Fix it inside C055.** Rejected: C055's scope is the three defects it
  names (D1, D2, D3). This defect is pre-existing, unrelated to them, and
  `AGENTS.md` §5 is explicit that a plan which finds a defect writes a
  corrective rather than fixing it in place.

## Acceptance criteria

1. `cargo test --all-targets --all-features` leaves the live learned state
   byte-identical, on every lane.
2. No spawn site in `tests/` can publish without a state-directory
   redirect, and the guard fails the build when one does.
3. The guard ships with a self-test that feeds it a known-bad sample and
   requires a failure.
4. Every case the suite already runs still passes, with unchanged
   assertions.
5. `architecture/14-testing-and-verification.md`,
   `architecture/06-discovery-state.md` and
   `.skills/test-evidence/SKILL.md` describe the property.
6. The verification commands above were run, and their results are
   recorded in a closure record.

## Stop conditions

- If the redirect cannot be made effective on the Windows lane without a
  production change, stop and re-derive: I7 would be unachievable as
  stated.
- If WP-B's guard cannot distinguish a publishing spawn site from a
  non-publishing one without a heuristic that misfires, stop. A guard that
  fails on a correct tree is worse than no guard.
- If fixing the suite turns out to require changing the product's publish
  path, stop: that is a different plan with a different authority question.

## Closure evidence requirements

- The implementation commit or PR.
- A requirement-to-evidence matrix over I1–I7 and T1–T4.
- The md5 of the live state file before and after a full suite run, on each
  lane.
- The guard's self-test output.
- Hosted evidence: the ubuntu, macOS and Windows CI lanes, because the
  redirect's platform behaviour differs.
- Known limitations and unresolved findings, and a disposition.
- A statement that the corrective remains **open** until a published release
  carries it.

## Handoff notes

- **The defect is in the tests.** The product publishes on a scoped
  reconciliation and that is correct. Do not "fix" it by changing the
  publish path.
- **Measure the file, do not reason about it.** The single-run delta, the
  batch shapes and the timestamps are measurements, not an estimate — and
  the single-run delta is a **range** (1,002 to 1,014), not a constant, so
  two runs that disagree are not evidence that either one is wrong.
- **The redirect must cover Windows.** `$XDG_STATE_HOME` alone does not;
  `$HOME` does, because the known-folder APIs read it.
- **Do not confuse this with the pre-existing debris.** WP-C is a question
  for the owner, not a task.
