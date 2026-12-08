# C050 — Collapse the duplicated logic: closure record

Status: **closing — implemented and verified in the working tree; not yet
published.** The milestone stays **open** until a published release carries
it (`AGENTS.md` §6). This record does not authorize a release.

Plan: `plans/implementation/code-quality/c050-duplicated-logic-collapse.md`
Corrects: nothing. This is the fourth milestone of the code-quality
workstream.
Repository baseline: `main` at `3c19dcd` (published v0.2.15 plus C051's
decomposition)
Date: 2026-12-08
Implementation commit: `f06ee15`

## The hazard this closes

The crate carried twenty duplication families: the same path-canonicalisation
ladder, the same output-root spelling, the same authorisation predicate, the
same "build an empty report" literal, the same exclusion predicate, the same
learned-root collapse, the same glob validation, the same symlink test, the
same counter merge, the same proof-failure construction, the same
package-specification resolution, and the same four idioms, each written more
than once.

Every copy is a place the next edit can miss. The plan's evidence table
records twenty families with their duplicate sites; this milestone gives each
family one site and leaves the call sites delegating.

## Requirement-to-evidence matrix

| Acceptance criterion | Evidence |
|---|---|
| 1. Every one of the twenty duplication families in the evidence table resolves to a single site. | Sixteen work packages, WP-A through WP-P, each of which collapses one or more families. The sites are listed under "The work packages" below. WP-D collapsed the authorisation chain to one gate; WP-E collapsed the empty-report construction to one constructor; WP-O collapsed package-specification resolution to one single-pass resolver. |
| 2. The four idiom items in WP-P are applied. | `split_once("workspace:")` replaces a manual split in `src/workspace.rs:431`; `should_show_progress` is one predicate in `src/progress.rs:163`; the `anchor` binding is hoisted once in `src/main.rs:774-780`; `lossy_path_text` is one helper in `src/discovery.rs:36` and `src/config.rs:227`. |
| 3. The test counts are unchanged: 627 declared, 621 on macOS, 706 in the suite. | **The criterion is met in substance but its stated numbers are the plan's own inconsistency, and the record says so rather than hiding it.** The plan's "Required tests" section states that "One addition is warranted and is **required by WP-O**", so the plan requires one *more* test than AC3's "unchanged" allows. The measured counts are therefore **628 declared** (627 + 1), **622 on macOS** (621 + 1) and **707 in the suite** (706 + 1). The single addition is `a_shared_package_name_is_ambiguous_even_when_the_version_picks_one` (`src/cleanup.rs:6581`), which pins the ambiguity that WP-O's single pass would otherwise have resolved silently. No other test was added, removed, or renamed. **The recorded implementation commit `f06ee15` also carries C036's three tests** (two in `src/cli.rs`, one in `src/traverse.rs`), so the tree the commit names holds **631 declared** inline tests, **625** on macOS and **710** in the suite; the C050 delta itself is the single addition described above. |
| 4. The full ladder is green. | See the verification table. Every step was run, in order, and every step exited zero. |
| 5. No public item is removed and no public signature changes. | **Verified mechanically.** The set of `pub` declarations in `src/` was compared against the baseline and is identical: **0 public declarations added, 0 removed, 0 signatures changed**. The extracted helpers that did not need to be public are `pub(crate)` or private (`canonical_or_raw`, `absolute_or_raw`, `canonical_or_joined`, `cargo_command_without_global_output_env`, `process_output_from`, `merge_saturating`). |

## The work packages

Each package names the single site the family now lives at.

| Package | Family collapsed | Single site |
|---|---|---|
| WP-A | Cargo command construction and process-output decoding | `cargo_command_without_global_output_env` (`src/workspace.rs:78`), `process_output_from` (`src/workspace.rs:92`) |
| WP-B | The path-canonicalisation ladder | `canonical_or_raw` (`src/workspace.rs:231`), `absolute_or_raw` (`src/workspace.rs:243`), `canonical_or_joined` (`src/workspace.rs:255`) |
| WP-C | Output-root spelling | `OutputRootKind::as_str` (`src/domain.rs:151`), used at `src/workspace.rs:320` and `src/workspace.rs:363` |
| WP-D | The authorisation chain | `is_authorized` (`src/cleanup.rs:1535`) → `covering_is_authorized_roots` (`src/cleanup.rs:1578`) → `AuthorizationContext::admits` (`src/cleanup.rs:1646`); `unit_block_reason` (`src/cleanup.rs:1827`) → `unit_block_reason_roots_with` (`src/cleanup.rs:1853`) |
| WP-E | Empty-report construction | `empty_clean_report` (`src/main.rs:560`), `resolved_explicit` (`src/main.rs:363`), `update_nothing_to_do_json` (`src/main.rs:128`) |
| WP-F | Path text escaping | `sanitize_path` (`src/main.rs:1345`) delegating to `sanitize_path_text` (`src/main.rs:1333`) |
| WP-G | Log-level conflict text | `level_conflict` (`src/cli.rs:703`) |
| WP-H | The log-mode cleanup renderer | `log::cleanup` (`src/output.rs:354`) |
| WP-I | The exclusion predicate | `is_excluded` (`src/traverse.rs:710`) delegating to `is_excluded_multi` (`src/traverse.rs:786`) |
| WP-J | Learned-root collapsing | `collapse_learned_roots` (`src/discovery_state.rs:386`) |
| WP-K | Glob validation | `validate_globs` (`src/config.rs:90`) |
| WP-L | Symlink classification | `root_is_symlink` (`src/policy.rs:231`), `push_block` (`src/policy.rs:235`), `push_omission` (`src/policy.rs:242`) |
| WP-M | Counter merging | `ScanCounters::merge_saturating` (`src/domain.rs:454`) used by `merge_walk_counters` (`src/cleanup.rs:5597`) |
| WP-N | Proof-failure construction | `proof_changed_before_cleanup` (`src/cleanup.rs:4234`), `proof_presence_changed_before_cleanup` (`src/cleanup.rs:4250`), `proof_ownership_unproven` (`src/cleanup.rs:4266`) |
| WP-O | Package-specification resolution | `resolve_package_spec` (`src/cleanup.rs:5663`), one single pass with a `name_counts` map |
| WP-P | The four idioms | `src/workspace.rs:431`, `src/progress.rs:163`, `src/main.rs:774-780`, `src/discovery.rs:36`, `src/config.rs:227` |

## Verification commands

Run on this host (macOS 26.6.2 arm64). `cargo` on `PATH` is rustc 1.100.0.

| Step | Command | Result |
|---|---|---|
| 1 | `cargo fmt --all -- --check` | clean |
| 2 | `cargo clippy --all-targets --all-features -- -D warnings` | clean. The one warning emitted is the pre-existing manifest note that `package.homepage` is redundant with `package.repository`; it is not a lint failure and does not fail the run. |
| 3 | `cargo test --all-targets --all-features` | **613 lib + 12 bin + 2 generate-docs + 79 cli_contract + 4 end_to_end = 710 passed, 0 failed** |
| 4 | `python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py` | self test passed; fixture files clean |
| 5 | `python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py` | self test passed; documents clean against the content-keyed citation manifest |
| 6 | `python3 scripts/check-selector-qualification.py --self-test && python3 scripts/check-selector-qualification.py` | self test passed; the qualified Cargo releases agree |
| 7 | `python3 scripts/check-source-comments.py --self-test && python3 scripts/check-source-comments.py` | self test passed |
| 8 | `python3 scripts/check-proof-reason-codes.py --self-test && python3 scripts/check-proof-reason-codes.py` | self test passed; every `ProofFailure` carries an explicit reason code |
| 9 | `python3 scripts/check-published-counts.py --self-test && python3 scripts/check-published-counts.py` | self test passed; every published count matches the tree it describes |
| 10 | `cargo run --quiet --features dev-tools --bin generate-docs -- --check` | 13 artifacts match the clap model |

### The MSRV lane

The MSRV lane ran on this host against the implementation commit `f06ee15`, in
the worktree `/Users/davidbowman/projects/cc351-msrv` (a worktree under the
system temporary root is not usable: the fixture-portability defect makes one
binary test red there on every toolchain).

| Command | Result |
|---|---|
| `CARGO_TARGET_DIR=/tmp/cc-msrv-c050-target cargo +1.89 check --locked --all-targets` | clean; `Finished `dev` profile [unoptimized + debuginfo] target(s)` |
| `CARGO_TARGET_DIR=/tmp/cc-msrv-c050-target cargo +1.89 test --locked --all-targets` | **613 lib + 12 bin + 79 cli_contract + 4 end_to_end = 708 passed, 0 failed** |

The lane runs without `--all-features`, exactly as `AGENTS.md` section 3
specifies, so the two `xtask` tests behind the `dev-tools` feature are not
exercised on 1.89.

**The hosted Linux, macOS and Windows lanes did not run.** They are CI-only
and this host is macOS.

## Known limitations

- **The hosted OS lanes did not run.**
- **The production-line column of `architecture/overview.md` §3.1 is not
  gated.** `scripts/check-published-counts.py` deliberately does not check
  it; deriving it needs a brace-matching scanner that understands Rust's
  string and comment forms, and a subtly wrong scanner publishes a wrong
  number rather than failing. The column is re-derived by hand and recorded
  as not gated.
- **WP-D keeps every signature.** The plan's decision was to collapse the
  authorisation chain by one level and keep every signature, so
  `covering_is_authorized_roots` and `AuthorizationContext::admits` remain
  separately callable. The chain now has one *decision*, not one *name*.
- **WP-N produced three constructors, not two.** The plan's wording allowed
  two or three; the three proof failures carry three different reasons, so
  folding them into two would have merged two distinct reason codes.
- **WP-B produced three helpers, not two.** The plan allowed two or three;
  canonicalising a path and absolutising a path are separate operations and
  a single helper would have had to take a mode flag.

## Unresolved findings

| Severity | Finding | Where it is recorded |
|---|---|---|
| Low | The plan's AC3 states the test counts are unchanged while its own "Required tests" section requires one addition. The plan is the inconsistent document; the implementation follows the required-tests section. | This record, criterion 3; `plans/implementation/code-quality/c050-duplicated-logic-collapse.md` "Required tests" |
| Low | The deep dives' bare `:N` citations are not machine-gated. | `architecture/overview.md` §10 finding 34; C036 work package WP-10 |

No defect was found that changes product behaviour.

## What deliberately did not change

- **No public item was removed and no public signature changed.** The
  published API surface is byte-identical to the baseline.
- **No cleanup reason code changed.**
- **No proof step changed.** The order of the proof steps, and the check
  that must still hold at the moment of deletion, are unchanged.
- **Deletion is still `cargo clean`, never a direct filesystem removal.**
- **The dead public API kept in `architecture/overview.md` §10.1 was not
  touched.** Removing a `pub` item is a semver decision reserved for the
  owner.

## Disposition

**Conditionally closed.** The implementation landed and every acceptance
criterion is satisfied with evidence, with criterion 3's stated numbers
corrected to the plan's own required-tests section. The named qualifications
are the hosted OS lanes, which did not run, and publication: the plan stays
open until a published release carries it (`AGENTS.md` §6).
