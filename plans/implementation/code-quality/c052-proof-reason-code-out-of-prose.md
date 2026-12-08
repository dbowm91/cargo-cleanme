# C052 — Keep the proof-failure reason code out of the prose

Status: **closing** (implemented 2026-12-08; closure record at
`plans/closure/code-quality/c052-status.md`; not yet published)
Date: 2026-12-08
Repository baseline: `main` at `9d324b86f4b004cbd1aa2a13bb04116a4783d95a`
(published v0.2.15)
Source roadmap: `plans/subsystems/code-quality-roadmap.md`
Related: C050, C051, and `architecture/overview.md` §10.1.

## Objective

Make it impossible, by construction and by gate, for a proof failure's
reason code to be derived from the English text of its own message.

The hazard is behind two public `From` impls that nothing in the tree
calls. This plan does not remove them: the crate is published, and
removing a `pub` impl is a semver decision. It records them, and it
gates them.

## Why previous verification missed it

The hazard was introduced deliberately and then closed deliberately, and
the closing is real: a corrective that built the ownership universe
around 2026-10 taught every production site to construct
`ProofFailure::new` with an explicit code, and left the old prose
classifier in place only as a compatibility fallback.

That closed the live path. It did not close the path itself. The
fallback is a public `impl From<String> for ProofFailure`, it is
reachable, and it derives a machine-readable contract value by matching
English substrings.

Nothing in the repository measures this. The gate that would catch it is
the gate that does not exist.

## Current implementation evidence

Measured on the baseline commit, 2026-12-08.

The classifier:

```
src/cleanup.rs:3524  fn proof_skip_code(detail: &str) -> CleanupReasonCode
```

It matches, in order: `"became active"`, `"became recent"`,
`"marker"`, `"CACHEDIR"`, `"signature"`, `"uncertain"`,
`"cannot be established"`, `"changed before cleanup"`,
`"preflight changed"`, `"overlap"`, `"changed identity"`,
`"vanished"`, `"disappeared"`, `"re-proven"`, and otherwise
`SkippedSafety`.

Its callers, exhaustively:

| Site | Kind | Production? |
|---|---|---|
| `src/cleanup.rs:780` | doc comment | no |
| `src/cleanup.rs:807` | the body of `impl From<String> for ProofFailure` | the only reachable path |
| `src/cleanup.rs:4222` | doc comment | no |
| `src/cleanup.rs:12522`, `:12526`, `:12533`, `:12537` | tests | no |

There are **two** fallback impls, not one. `impl From<&str> for ProofFailure`
at `src/cleanup.rs:815-819` delegates to `impl From<String> for
ProofFailure`, so the prose path is reachable through either.

Every construction of a `ProofFailure` in the tree was enumerated:

| Form | Count |
|---|---:|
| `ProofFailure::new(code, detail)` with an explicit code | 54 |
| `ProofFailure::authorization_infrastructure(detail)` | 2 |
| direct struct literal | 5, of which one is the `From<String>` body itself |
| built from a string through `.into()`, `::from(`, or `From::from(` | **0** |

Reproduce the last row with a quoted search over the whole tree, not over
one file:

```sh
grep -rn 'ProofFailure' src/ --include=*.rs | grep -F -e '.into()' -e '::from(' -e 'From::from('
```

It returns nothing.

The four `.into()` sites at `src/cleanup.rs:2943`, `:2952`, `:2967`,
and `:2982` were checked and are **not** this path: they convert a
`&str` to the `String` message of a `ScopeBlock`, and the scope
reason beside them is an explicit `ScopeBlockReason` enum value.

**There is no in-tree caller of either fallback impl.** The classifier
is therefore latent, not live. The code's own comment at
`src/cleanup.rs:802-805` says exactly this, and it is correct.

The hazard that remains: a future contributor writes
`Err("ownership could not be re-proven: ...".into())`, the reason code
is derived from the English, and a later edit to the message silently
reclassifies the failure. The repository has been bitten by exactly this
class of defect before, in the published artifact of a hand-maintained
count.

## Invariants

- No reason code changes for any existing failure. The four tests that
  assert the classifier's behavior stay green and stay as they are.
- The public API is unchanged. `cleanup::ProofFailure` is published, and
  `impl From<String> for ProofFailure` and `impl From<&str> for ProofFailure`
  are semver-visible.
- The classifier itself is not deleted in this plan. Deleting it means
  deleting a public `impl`, which is a semver decision for the owner,
  and the repository already has a policy for dead public API:
  `architecture/overview.md` §10.1 keeps it and records it.

## In scope

- A gate that fails when a `ProofFailure` is constructed from prose in
  the tree.
- The §10.1 record of the dead public impl.
- The doc comment at `src/cleanup.rs:780` and `:4222`, so that the
  hazard and the guard are described where a contributor will meet them.

## Out of scope

- Removing `impl From<String> for ProofFailure`. That is a semver
  decision.
- Removing `proof_skip_code`. It is the impl's implementation, and it
  is exercised by four tests that document the historical classification.
- Changing any reason code, message, or classification.
- Any change to the proof flow.

## Work packages

### WP-A — The gate

Add `scripts/check-proof-reason-codes.py`.

It fails when the tree contains a `ProofFailure` built from a string
literal, a `String`, or a `&str` through `.into()`, `From`, or
`ProofFailure::from`. The only permitted shape is
`ProofFailure::new(CleanupReasonCode::..., detail)` with an explicit
code.

It ships with `--self-test`, which feeds it a known-bad sample and
requires a failure, and a known-good sample and requires a pass. The
known-bad sample must include the exact shape
`Err("...".into())`, because that is the form that would slip through.

The script is registered in `architecture/14-testing-and-verification.md`
§5, which is machine-gated against the contents of `scripts/`, and the
published script count is re-derived and corrected in the same pass.

### WP-B — Record the dead public impl

Add `cleanup::ProofFailure::from<String>` to the dead-public-API table
at `architecture/overview.md` §10.1, with the state: zero in-tree
callers, semver-visible, kept deliberately, and now guarded by
`scripts/check-proof-reason-codes.py`.

### WP-C — Sharpen the comments

The doc comment at `src/cleanup.rs:780` and the comment at
`src/cleanup.rs:4222` already explain the hazard. Bring them in line
with the new gate: name the script, so a contributor who reaches for the
fallback learns that the gate will fail.

The comments are part of C049's de-planning sweep, so the two plans
touch the same lines. C049 removes the planning identifiers; C052 adds
the gate reference. Sequence C052's comment edit after C049, or apply
both in one pass.

## Compatibility and configuration effects

None.

## Required tests

No new test is required. The four existing tests that assert the
classifier's behavior at `src/cleanup.rs:12522` through `:12537` remain
and remain green.

The new script's `--self-test` is the new evidence.

## Verification commands

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
python3 scripts/check-proof-reason-codes.py --self-test
python3 scripts/check-proof-reason-codes.py
python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py
python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py
python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py
cargo run --quiet --features dev-tools --bin generate-docs -- --check
```

## Documentation updates

- `architecture/overview.md` §10.1: the dead-public-API row.
- `architecture/overview.md` §10: a new finding recording this plan.
- `architecture/09-cleanup.md`: the deep dive's account of the proof
  failure taxonomy, if it describes the fallback as live.
- No change to `README.md`, `docs/`, or `.skills/`.

## Acceptance criteria

1. `scripts/check-proof-reason-codes.py` exits zero on the tree and
   non-zero on a tree with one prose-derived `ProofFailure`, and its
   `--self-test` passes.
2. `impl From<String> for ProofFailure` has a row in §10.1.
3. The reason codes for every existing proof failure are unchanged, and
   the four classifier tests are unchanged.
4. The full ladder is green.

## Stop conditions

Stop and escalate if:

- the gate turns out to reject a legitimate construction. Loosen the
  pattern; do not change the code to satisfy the gate.
- a production caller of the fallback is found. That is a live contract
  defect and needs its own corrective, not a gate.
- the owner decides to remove the public impl. That is a semver decision
  with a version bump, and it is not this plan.

## Closure evidence required

A closure record at `plans/closure/code-quality/c052-status.md` carrying
the implementation commit, the requirement-to-evidence matrix against the
four acceptance criteria, the verification commands actually run with
their results, the known limitations, and a disposition.
