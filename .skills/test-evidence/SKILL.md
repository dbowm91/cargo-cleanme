---
name: test-evidence
description: Proving a cargo-cleanme change works — the false-green problem, fixture guards, self-tests, and how to write a test that can actually fail
version: 1.0.0
tags:
  - testing
  - evidence
  - fixtures
  - verification
---

# Test Evidence

This repository's single most expensive recurring lesson:

> **A green test proves only that its own premises hold.**

Seven milestones closed on a test that was passing for the wrong reason. Three
product defects (C015, C016, C017) were found by the project's own evidence
work, and **none** was repaired under the plan that found it. The plan that
found a defect does not fix it; it writes a corrective.

Reference: `architecture/14-testing-and-verification.md`, and
[`plans/registry.md`](../../plans/registry.md) § *The lesson this repository
keeps re-learning*.

## When to Load

- Writing or reviewing any test
- Choosing what a closure record may claim as evidence
- A reviewer's pass over a diff
- Before asserting in a plan or record that something is verified

## The three ways a test goes green without testing anything

1. **A fixture that cannot run where it reports success.** A POSIX-only fixture
   passing on no platform. Guarded by
   `scripts/check-fixture-portability.py`, which every gate runs.
2. **A stub that is not the tool the subject resolves.** If the subject invokes
   a real binary through `PATH` and the test substitutes a differently-named
   shim, the test is indistinguishable from no stub — and it is green only
   because the real tool failed for an unrelated reason. This is exactly how the
   Windows installer case was green while its subject failed. Guarded by
   `packaging/tests/test_installers.py --self-test`.
3. **A case whose pass condition is an unrelated failure.** Asserting "the
   command failed" when what the test needs is "this specific thing failed". The
   command failing for another reason satisfies the assertion. Prefer a
   discriminating assertion: the specific reason code, the specific diagnostic,
   the specific message.

Two more that recur:

4. **A tautological test.** Asserting that a sort produced sorted output, by
   checking the comparator. Assert that the code under test called the mock
   without checking anything about the result.
5. **A guard that stopped guarding.** A checker with no negative sample reports
   green forever. Every *new* guard must therefore take a `--self-test` that
   feeds it a known-bad sample and requires a failure. If you add a guard, the
   self-test is not optional.

   The inventory is not uniform, and the inventory is the point: of the 20
   scripts in `scripts/`, **14** implement `--self-test` and **6** do not —
   `gen-release-workflow-shape.py`, `post-release-smoke.sh`,
   `release-benchmark.py`, `smoke-release-candidate.py`,
   `validate-staged-release.py`, and `release-check.sh` itself, which
   *invokes* fifteen self-tests rather than providing one.
   `packaging/tests/test_installers.py` does have one. The six gaps are
   inventoried in
   [`architecture/14-testing-and-verification.md` §5](../../architecture/14-testing-and-verification.md).
   If you close one, close it with a self-test — a guard that stopped guarding
   is worse than no guard.

And one more, which is the sharpest of them:

6. **A test that pins the defect.** A test can be green *because* it asserts
   the wrong thing — including the thing you are about to fix.
   `the_driver_shows_the_hardware_cursor_only_in_insert_mode`
   (`src/interactive.rs:2409-2425` before C042) asserted that the terminal
   cursor's **last** recorded visibility was `Some(false)`. The interactive
   session never restored the cursor, so that test was green by asserting the
   bug. Fixing the cursor without fixing the test would have left a green test
   pinning the *new* bug. C042 rewrote it first, and the replacement asserts
   the whole *sequence* — hidden while the session runs, visible when it ends
   — rather than its last value.
   The general rule: **before you fix a defect, check whether a test is
   currently pinning it.**

## The worked example worth remembering

C013's own test **could only be failed, never passed**. It asserted a property
of the code that was true for every input, so a regression would have gone
unnoticed while the test stayed green. The test asserted "the port is in
range"; the test needed was "the process really was the one under test".

Generalised: before trusting a test, ask **"what input makes this fail?"** If
you cannot produce one, the test is decoration. `cleanup.rs` contains tests of
exactly that shape — `environment_change_blocks_remaining_units`
(`src/cleanup.rs:8739`) and
`violated_admission_premise_blocks_with_zero_cargo_spawns`
(`src/cleanup.rs:9603`) — whose comments are worth reading before writing
anything in that module.

## What only a subprocess can prove

The only modules with **zero** inline tests are `error.rs` and `lib.rs`.
`main.rs` carries 20 inline tests for the orchestrator's own decisions, but its
composition, argv, and exit-code paths are still only observable from outside
the process.

`output.rs` is not on the zero-test list — it has 28 inline tests — and neither
is `domain.rs`, which has 1. Do not add any of them back to the list: the list
is the set of modules whose test count is zero, and it is re-derived from
`src/`, not remembered.

So:

| Claim | Needs |
|---|---|
| a module's internal logic | an inline `#[test]` |
| argv normalization, exit code, stdout/stderr split, one-JSON-object | a `#[test]` in `tests/cli_contract.rs` or `tests/end_to_end.rs` |
| an installer, transport, or toolchain version | the fixture suite / external smoke |

Prefer a subprocess case for anything that spans the composition root end to
end; an inline `main.rs` test pins one orchestrator decision. The contract suite
pins **three** exit codes — `0`, `1`, and `2` — so a usage error that silently
became exit `1` or `0` fails the build. Widening that set is valuable.

## Coverage shape, honestly

**715** inline `#[test]` functions are **declared** in `src/`; **710** compile
and run on Linux x86_64. Five are excluded there: two `#[cfg(windows)]`
(`src/cli.rs:2887`, `src/cli.rs:2895`), one `#[cfg(windows)]`
(`src/config.rs:944`), one `#[cfg(windows)]` (`src/discovery_state.rs:1606`) and
one `#[cfg(any(target_os = "macos", windows))]`
(`src/discovery.rs:1748`). A further **61** carry `#[cfg(unix)]` and **5** are
Linux-only (`src/config.rs:1390`, `src/discovery.rs:1768`, `src/output.rs:302`,
`src/traverse.rs:1607` and `src/workspace.rs:7206`, whose fixtures write a
file name that is not valid UTF-8), so the three hosted lanes compile
**710 of 715 on Linux x86_64** (709 on the aarch64 Linux host, which also
excludes the x86_64-only `src/config.rs:1390`), **649 of 715 on Windows**, and
**706 of 715 on macOS** — `#[cfg(unix)]` is true *on* macOS, which is the half
people get wrong. On Windows, 66 of the 715 are excluded: the 61 unix-gated
tests and the five Linux-only ones. A green
local run is not a green run elsewhere — that is what the OS matrix in `ci.yml`
is for, and why `check-fixture-portability.py` exists to catch a *new* ungated
fixture before a lane disagrees about it.

> **Count the tests a gate excludes, not the gates.** A naive "the `#[cfg(unix)]`
> immediately above `#[test]`" grep finds 47 of the **61** tests a `#[cfg(unix)]`
> gate actually excludes, because Rust allows `#[test]` to come *before* the
> gate (`src/policy.rs:847-848` does exactly that, and thirteen more do).
> Derive these numbers with a brace-tracking parser that
> evaluates each test's *effective* gate set, and check them against
> `cargo test --lib --bins -- --list` on the host platform; anything else silently
> disagrees. The Windows figure can be checked further still: cross-compile the
> test binaries for `x86_64-pc-windows-gnu` and confirm they carry exactly the
> derived set.

State which number you mean. "715 tests" (declared) and "710 passing" (on
Linux x86_64) are both true, and a record that gives one while meaning the other is
ambiguous in the direction that matters.

Of the 715, **38.0% live in two modules** (`cleanup.rs` 170, `workspace.rs` 102).
That concentration is a direct consequence of the architecture: cleanup and
workspace resolution are where the invariants are. It is not a balanced suite,
and a flat count would hide that. A change to a small module can be genuinely
under-covered; count the module, not the crate.

The full per-file distribution lives in
[`architecture/overview.md` §3.1](../../architecture/overview.md), which is the
source of truth — verify it against `src/` rather than copying it.

The same discipline applies to documentation. `architecture/` cites source by
line, so a fix that adds or removes lines silently invalidates every citation
past that point while the prose keeps reading as true. This happened: a commit
added 38 lines to `main.rs` and 55 to `traverse.rs`, and the deep dives went on
citing the old numbers. `scripts/check-doc-citations.py` now gates the
mechanically decidable half — the cited file exists, the line is in range, the
range is ordered. It resolves **only** the `file.rs:N` form: the bare `:N` form
is the dominant convention inside the deep dives (2,742 of them) and is **not**
machine-gated. The semantic half — whether the line still says what the sentence
claims — is a reviewer's job and no tool can do it.

## The verification ladder

Run in this order; stop at the first failure and do not report the rest.

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py
python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py
python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py
cargo run --quiet --features dev-tools --bin generate-docs -- --check
```

The last one is the **generated-artifact drift gate**. It only matters if you
touched the CLI surface, but it is cheap, and a CLI change that leaves the
completions and man pages stale fails CI rather than you. Regenerate with
`cargo run --quiet --features dev-tools --bin generate-docs`.

For a full pre-release gate use `scripts/release-check.sh`, which adds the
completions/manpage drift check, the contract checkers, `cargo package
--locked`, and `cargo publish --locked --dry-run`.

**Report what actually ran.** If a command was skipped, or a suite is red for an
unrelated reason, say so. A closure record that claims a gate passed when it was
not run is worse than no record, because the next milestone trusts it.

## Before you claim verification

- You can name the input that makes each new test fail, and you have seen it.
- Every **new** guard has a `--self-test` that fails on a known-bad sample. (The
  six pre-existing scripts without one are a known gap, inventoried in
  `architecture/14-testing-and-verification.md` §5 — not a precedent.)
- No test is currently **pinning** the defect you fixed.
- If a test stubs a tool, it asserts **which** tool was invoked, not merely that
  the invocation succeeded.
- External-process fixtures prove their own premise — the port is free, the
  binary exists, the fixture is reachable — before asserting the behaviour under
  test. `check-fixture-portability.py` exists because this was skipped.
- You have run the self-tests of the guards you touched, not just the code.

## Related

- [`planning-and-closure`](../planning-and-closure/SKILL.md) — turning this
  evidence into a closure record
- [`json-and-exit-contract`](../json-and-exit-contract/SKILL.md)
