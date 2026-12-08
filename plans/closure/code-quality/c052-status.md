# C052 — Keep the proof-failure reason code out of the prose: closure record

Status: **closing — implemented and verified in the working tree; not yet
published.** The milestone stays **open** until a published release carries
it (`AGENTS.md` §6). This record does not authorize a release.

Plan: `plans/implementation/code-quality/c052-proof-reason-code-out-of-prose.md`
Corrects: nothing. This is the third milestone of the code-quality workstream.
Repository baseline: `main` at `9d324b86f4b004cbd1aa2a13bb04116a4783d95a`
(published v0.2.15)
Date: 2026-12-08
Implementation commit: `1efd06d`

## The hazard this closes

`impl From<String> for ProofFailure` runs the failure's detail through
`proof_skip_code`, which matches English substrings such as "became active"
or "vanished" and returns a machine-readable `CleanupReasonCode`. A prose
edit can therefore change a contract value with no compiler error and no test
failure.

Every production site already constructs `ProofFailure::new` with an explicit
code, so the live path was closed by the corrective that built the ownership
universe. **The path itself was not closed.** The impl is public, it is
reachable, and it derives a contract value by matching English.

This milestone does not remove it. Removing a `pub` impl is a semver
decision, and the repository has a policy for dead public API:
`architecture/overview.md` §10.1 keeps it and records it. The milestone
records it and gates it.

## Requirement-to-evidence matrix

| Acceptance criterion | Evidence |
|---|---|
| 1. `scripts/check-proof-reason-codes.py` exits zero on the tree and non-zero on a tree with one prose-derived `ProofFailure`, and its `--self-test` passes. | The script exists, is registered in `architecture/14-testing-and-verification.md` §5, and is wired into `ci.yml`'s `source-hygiene` job and into `scripts/release-check.sh`. It exits zero on this tree. Its `--self-test` proves both directions: a tree with a second `proof_skip_code` caller, a tree with the call removed from the `impl From<String>` body, and the four `From`/`Into` conversion spellings that could reach the classifier are each rejected; a tree with the permitted caller is accepted. |
| 2. `impl From<String> for ProofFailure` has a row in §10.1. | `architecture/overview.md` §10.1, "Dead public API, recorded not removed": the row names both impls, says they are zero in-tree callers, says the reason code can be reclassified by an edit to the prose, says every production site constructs `ProofFailure::new` with an explicit code, says the impls are semver-visible so they are kept rather than removed, and names the gate that fails the build if a `ProofFailure` is ever constructed from a string. |
| 3. The reason codes for every existing proof failure are unchanged, and the four classifier tests are unchanged. | The `src/` diff in this milestone is comment text plus four environment-variable rename sites; no `CleanupReasonCode` value, no `ProofFailure::new` call and no `proof_skip_code` call was edited. The four classifier cases in `src/cleanup.rs` call `proof_skip_code` directly and assert their codes; they are byte-identical to the baseline. The whole suite passes: 609 lib + 12 bin. |
| 4. The full ladder is green. | See the verification table. Every step was run, in order, and every step exited zero. |

## The gate's rules

`scripts/check-proof-reason-codes.py` enforces:

- **R1.** `proof_skip_code` has exactly one production caller: the body of
  `impl From<String> for ProofFailure`. A call anywhere else, a second call
  inside that impl, or no call inside it at all is a failure.
- **R2.** `ProofFailure::from`, `<ProofFailure>::from`,
  `From::<ProofFailure>::from` and `Into::<ProofFailure>::into` are enumerated
  and bounded, so a new spelling that reaches the classifier cannot be
  introduced quietly.

The gate's `--self-test` feeds it a known-bad sample for each rule and
requires a rejection, and asserts each mutation **actually changed the
subject**. That control is not decoration: during this repository's own
history a self-test case reported "rejected" for a tree containing no defect
at all, because its mutation had silently become a no-op.

## WP-C — the comments name the gate

The doc comment on `ProofFailure::new` and the comment on the refreshed
universe's accessor now name `scripts/check-proof-reason-codes.py`, so a
contributor who reaches for the fallback learns that the build will fail.

## Verification commands

Run on this host (macOS 26.6.2 arm64). `cargo` on `PATH` is rustc 1.100.0.

| Step | Command | Result |
|---|---|---|
| 1 | `cargo fmt --all -- --check` | clean |
| 2 | `cargo clippy --all-targets --all-features -- -D warnings` | clean. The one warning emitted is the pre-existing manifest note that `package.homepage` is redundant with `package.repository`; it is not a lint failure and does not fail the run. |
| 3 | `cargo test --all-targets --all-features` | **609 lib + 12 bin + 2 generate-docs + 79 cli_contract + 4 end_to_end + 0 example = 706 passed, 0 failed** |
| 4 | `python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py` | self test passed; 40 fixture files clean |
| 5 | `python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py` | self test passed; 17 documents clean |
| 6 | `python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py` | self test passed; 9 profile-qualified and 2 package-qualified Cargo releases agree |
| 7 | `python3 scripts/check-source-comments.py --self-test && python3 scripts/check-source-comments.py` | self test passed; no comment in `src/` names a plan, corrective, ADR, or section identifier |
| 8 | `python3 scripts/check-proof-reason-codes.py --self-test && python3 scripts/check-proof-reason-codes.py` | self test passed, all rules verified in both directions; every `ProofFailure` carries an explicit reason code and the prose classifier has one caller |
| 9 | `python3 scripts/check-published-counts.py --self-test && python3 scripts/check-published-counts.py` | self test passed; every published count matches the tree it describes |
| 10 | `cargo run --quiet --features dev-tools --bin generate-docs -- --check` | 13 artifacts match the clap model |

**The MSRV lane ran.** Toolchain 1.89 is installed on this host, so the lane
was run rather than disclaimed: `cargo +1.89 check --locked --all-targets`
exited 0, and `cargo +1.89 test --locked --all-targets` exited 0 with
**609 lib + 12 bin + 79 cli_contract + 4 end_to_end = 704 passed, 0 failed**.
`dev-tools` is off there, so the two generate-docs tests are absent.

**The hosted Linux, macOS and Windows lanes did not run.** They are CI-only
and this host is macOS.

## Known limitations

- **The gate bounds the classifier's callers; it does not remove it.** The
  public impls are still reachable by an external caller. What the gate
  prevents is the *in-tree* path from reopening, and the reason code from
  being derived from prose anywhere but the one permitted place.
- **The gate is a syntactic bound.** It finds the call sites; it cannot
  prove that a call site's argument is a literal. A caller that passes a
  runtime-composed string is still a caller, and R1 catches it — that is the
  point.
- **The hosted OS lanes did not run.**
- **The production-line column of `architecture/overview.md` §3.1 is not
  gated.** `scripts/check-published-counts.py` deliberately does not check
  it; deriving it needs a brace-matching scanner that understands Rust's
  string and comment forms, and a subtly wrong scanner publishes a wrong
  number rather than failing. The column is re-derived by hand and recorded
  as not gated.

## Unresolved findings

| Severity | Finding | Where it is recorded |
|---|---|---|
| Low | The two public `From` impls remain in the published crate. Removing them is a semver decision reserved for the owner. | `architecture/overview.md` §10.1; the gate's R1 and R2 |
| Low | The deep dives' bare `:N` citations were not re-derived after the de-planning. | `architecture/overview.md` §10 finding 34; C036 work package WP-10 |

No defect was found that changes product behaviour.

## What deliberately did not change

- **No reason code changed.** Not one `CleanupReasonCode` value was edited.
- **No `pub` item was removed.**
- **No production call site changed.** Every production site still constructs
  `ProofFailure::new` with an explicit code.
- **The four classifier tests are unchanged.**
- **The proof at the moment of deletion is unchanged.** The order of the
  proof steps is unchanged.

## Disposition

**Conditionally closed.** The implementation landed and every acceptance
criterion is satisfied with evidence. The named qualifications are the hosted
OS lanes, which did not run, and publication: the plan stays open until a
published release carries it (`AGENTS.md` §6).
