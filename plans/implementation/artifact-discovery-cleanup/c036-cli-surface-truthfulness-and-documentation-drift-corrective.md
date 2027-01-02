# C036 — CLI Surface Truthfulness and Documentation Drift Corrective

Status: **closing** (implemented and ladder-green on 2026-12-08; not yet
published). **Extended 2026-12-09** by C055's pass with D88-D94: D93 and D94
are corrected in that pass; **D88-D92 are open** and are not discharged by
this plan. **Extended 2026-12-21** with D105, which records the measurement of
the corpus's bare citations that WP-20 names. D105 is **open**, and it is
evidence for WP-20 rather than a discharge of it. **Extended 2026-12-22**: the
residual 119 are resolved — 102 re-forms and 17 prose rewrites, 0 stale left —
see "The 2026-12-22 resolution of the residual 119" below; D105 stays **open**.
**Extended 2026-12-22 (follow-up)**: the four stale `04-policy-and-scope.md`
reads-table rows that pass recorded as observed but not fixed, and the two
`eprintln!` sentences that repeated row 91's old number, are corrected; see
"The 2026-12-22 correction of the four reads-table rows" below.

**Extended 2026-12-22 (second follow-up)**: the `discovery.rs:386-393` span
cited at `04-policy-and-scope.md:162` and `:689` is corrected to
`discovery.rs:394-400`, and the quoted diagnostic message at `:690` is
corrected to `scan`; see "The 2026-12-22 correction of the `discovery.rs`
diagnostic span" below.
**Extended 2026-12-27** with D111-D112, recording the sixth interrogation's
smoke-comment isolation correction and the corpus drift corrected by C064;
D105 remains **open**. **Extended 2027-01-01** with D113-D115, recording the
seventh interrogation's smoke-script help/normalization/Cargo-premise corrections
and the `launched_by_cargo` false premise; D105 remains **open**. **Extended
2027-01-01** with D116-D118, recording the eighth interrogation's Windows
broad-root documentation, installer `--disable` header and staged-release glibc
comment corrections; D105 remains **open**. **Extended 2027-01-02** with
D119-D121, recording the ninth interrogation's deep-dive count/walkthrough,
installer-anchor and stale-pointer corrections; D105 remains **open**.
Date: 2026-10-19. Promoted from `proposed` on 2026-12-08; implemented 2026-12-08.
Repository baseline: `main` at 0.2.9 (unpublished; latest published tag `v0.2.8`).
Source roadmap: `plans/subsystems/artifact-discovery-cleanup-roadmap.md`.
Corrects: M012A (canonical maintenance CLI), M014 (CWD-anchored default),
M017 (scoped proof default), C028/C029 (learned-root admission and partial
Full coverage).
Related: `plans/adr/008-accepted-canonical-full-cleanup-spelling-and-proof-scoped-full-gate.md`.

**Promoted to `ready` on 2026-12-08**, owner-directed. The plan sat in
`proposed` from 2026-10-19. The promotion makes the 43 open defects
executable work. It adds no defect and widens no authorization: the
production change already carried in "Production changes" §3 (D8) is
unchanged, and every other open defect is documentation-, message-, or
evidence-level. D51 through D70 and D72 through D79, added by the 2026-12-08 agent-facing
re-derivation, are the scope of the first implementation pass, together
with the fifteen defects that were already open.

Per `plans/003-planning-process.md` §7, `ready` means the dependencies
and contracts are satisfied. The status is not a claim that anything has
been implemented, and it is not closure.

**Implemented on 2026-12-08.** The first implementation pass corrected the
six user-facing guides, the eight skills, `AGENTS.md`, the architecture
corpus, `plans/registry.md`, the two ADR surfaces whose path and status
disagreed, the `--include`/`--exclude` flag help, the `config.toml`
template, and one stale source doc comment. It added a self-test case pair in
`scripts/check-doc-citations.py` that makes the citation gate's own account
of itself match its behaviour.

The published-counts gate (`scripts/check-published-counts.py`) lands in the
**same commit that corrects the counts it reports**, and not before. A gate
that is wired into CI while the numbers it protects are still stale would
make every commit in between red, and a red ladder is a reason to stop
rather than a reason to ship a wrong number.

**No production behaviour changed.** D8 is the only defect in this plan
that authorised a production change, and it is **discharged rather than
implemented**: its premise was verified false against the tree, because
ADR 009 (C040) joins the working directory to the maintenance scope, and
implementing the diagnostic as written would contradict that decision.
The evidence is recorded in the D8 row.

**Three defects remain open**: D7, D50 and D70. D50 is the citation gate's
semantic half - the bare `:N` form is still resolved by nobody - and D70 is
the per-platform census, which is re-derived and cross-checked but not gated.
D7's *case* remains open: the rehearsal on 2026-12-08 produced the live
evidence, and the bounded fixture the case needs is blocked on a platform-root
override that would be a production change. The nine that were open when this
pass began - D7, D29, D50, D63, D64, D65, D70, D73 and D77 - are now three:
D29, D63, D64, D65, D73 and D77 were corrected, and `scripts/check-published-counts.py`
now holds the figures they carried.

## Objective

Make every user-visible statement about the CLI **true**, and make the
repository's operational documentation match the behaviour the code actually
has. **Fifty** defects are in scope (D1–D50); all are documentation-,
message-, or evidence-level. **No production behaviour change is authorised by
this plan**, with one exception: D8 adds a bounded *diagnostic* to the
bare-invocation path, which changes no exit code and no cleanup behaviour
(see "Production changes" §3).

D2, D5, D14–D23, D26, and D28 were resolved by the documentation-and-skills
re-derivation pass of 2026-10-19, which re-derived the eight skills, `AGENTS.md`,
`README.md`, and all six `docs/` files against the current source. They are
retained in the table for the record. **Fifteen defects remained open**
at that date (D3, D4, D6, D7, D8, D9, D10, D11, D12, D13, D24, D25, D27,
D29, D50); the 2026-12-08 implementation pass closed all but D7, D29 and
D50 of them.
D36 was corrected on 2026-11-10: `--config` and `config path|show|edit` now
carry help text, and the man pages are regenerated from that text.

**D51–D70 and D72–D79 were added on 2026-12-08**, by a read-only audit of the six
user-facing guides, the eight skills, `AGENTS.md`, the architecture corpus,
and `plans/registry.md` against the tree at `9d324b8`. They are recorded in
the table and in the dated section "The 2026-12-08 agent-facing re-derivation"
at the end of this file. That pass also found that **D48 has no row in the table**:
the prose has described it since 2026-10-25, but the table never carried it.
WP-16 adds the row.
**Forty-three defects were open at that date**: D3, D4, D6, D7, D8, D9,
D10, D11, D12, D13, D24, D25, D27, D29, D50, and D51 through D70 and D72
through D79. D71 is withdrawn; its row says why. The 2026-12-08
implementation pass closed all but **nine**: D7, D29, D50, D63, D64, D65,
D70, D73 and D77.

**D49–D50 were added on 2026-10-27**, by a re-reading of the v0.2.11 release
report's own "worth flagging" list. D49 is a CLI-surface truthfulness defect:
the hidden `clean` alias is advertised in **all five** generated completions,
and the only record of it called it a bash-only leak. D50 is the recurrence of
D34 that D34 predicted: the architecture corpus's citations were re-derived on
2026-10-25 against the **v0.2.10** tree, which the post-0.2.10 sweep has left
10,218 insertions behind. D49 is **resolved** by recording the decision and
correcting the characterisation; D50 is **partly corrected** — the
content-identical citations are re-derived, the rewritten ones are open.

**D47–D48 were added on 2026-10-25**, by the human inspection of the v0.2.11
release candidate's staged-release validation output and by the external smoke
that followed the publication. D47 is a message defect in the validator that
guards the publication: it summarised its own inventory as "2 installers" while
the inventory it checks has four. D48 is the same mechanism in the user-facing
documents: two of them placed a *machine* reason code on stderr, where the
code is carried only by the JSON envelope. Both are **resolved**; the open
list below is unchanged.

**D42–D46 were added on 2026-10-23**, in the pass that interrogated the 0.2.10
tree for defects, optimisations, test gaps and documentation drift. D42
corrects D41's own correction — the census method was right and the figure
it produced was wrong, by 16 in the wrong direction — and D43–D46 are the
documentation- and comment-level defects that pass found and fixed. All five
are **resolved**; the open list below is unchanged.

**D30–D32 were added on 2026-10-21**, in the pass that accepted ADR 008 and
registered M018/M019. The three skills that describe ADR 008's status had
drifted — one of them *because* of the acceptance, two of them before it —
and were corrected in the same pass. They are recorded here because the
mechanism is the one this plan exists to expose: a hand-maintained statement
about a decision's status, with no gate over it, that reads as true long
after it stops being true. D29 is the same mechanism in a number.

**D36–D41 were added on 2026-10-22**, by the investigation that produced
C045 and by its implementation. D36 is the same class as D3 and D10 — a surface that says less than it
should — and it is the only one in the corpus that is about an **entire
command's** help surface being empty: the root's `--config` flag is the only
root option with no description, and `config path`, `config show` and
`config edit` are the only subcommands with none, their three man pages have
an empty `.SH DESCRIPTION`, and each one's `.SH NAME` is the bare word. D37 is
D29's mechanism in a second number: `architecture/overview.md` §10 asserted a
finding count that was stale by two, in a sentence whose own claim was that
the count is re-derivable by counting the table. It was corrected in the same
pass (re-derived, not copied forward), and the gate is still not built — so
the drift is expected to recur until it is. D38 is **D32 in the same skill,
two passes later**: the `planning-and-closure` skill's inventory of the
decision record was stale again (corpus count, and ADR 008's milestones still
described as `proposed` when both are `closing` and unpublished). D39 is the
same mechanism in a **production-line** figure: `architecture/overview.md` §3's
authoritative "18,297" agreed with the §3.1 table that derives it, but the
sentence never stated **which** lines a `#[cfg(test)]` scope owns, so the
figure was not reproducible by a reader — the correction is the rule, not the
number. D40 is D38's mechanism one pass further: the same skill's
corpus inventory went stale again the moment C045's implementation wrote C046.
It was
re-derived and corrected in the same pass. D41 is the same mechanism in a
**per-platform test census**: the Windows figure was wrong by 16 in every
document that carried it, because the census had been derived by counting
`#[cfg(unix)]` gates rather than the tests those gates exclude.

**D36 remains open.** It is a doc-surface defect with a mechanical fix — a doc
comment on each declaration, plus a regeneration — and it needs no behavioural
change and no new decision, so it belongs to whoever owns `src/cli.rs` and
`xtask`. It is not folded into C045, which is about the cleanup *invocation*
surface and carries no mandate over the `config` surface.

**D7 is partially discharged.** A live `clean --full` run now exists — 2026-10-21,
a non-root Linux host, exit `2`, empty stdout, 128 permission-denied traversal
errors under `/` — and it is recorded in ADR 008's acceptance record. What
remains open is the other half: a *case* whose refusal is driven by a real
non-zero code from a real traversal, not a literal. That is ADR 008 evidence
item 2, carried by M018.

**D29 was added on 2026-10-21**, after the v0.2.10 publication: the
published-release count had to be corrected in three documents *again*, the
third such correction, which is what made the underlying mechanism — a
hand-maintained prose number with no gate over it — the finding rather than
the individual wrong number. The three copies were corrected in the same pass
(re-derived from `git tag` and crates.io, not copied forward); the gate is
not built, so the drift is expected to recur until it is.

**D1 was discharged by C040** (ADR 009), which rewrote the root `long_about`
so it states that `scan` *needs a scope* and that `--all` is the full
read-only machine reconciliation, and made the root manpage render from that
same `long_about` rather than from a generator-side block — so the two
surfaces can no longer drift. D2 was discharged with it. D1 is retained in
the table for the record.

## The 2026-10-27 citation re-derivation

D50's mechanism, in numbers.

### What was wrong with the 2026-10-25 pass

That pass's own title says it: *"re-derive the architecture corpus against
the **0.2.10** tree"*. The corpus describes the **working tree**, not a
released one. The v0.2.10 tag (`270cceb`, 2026-10-20) is the tree the
post-0.2.10 sweep then moved away from — `a7191a8` (2026-10-22), `3df22cd`,
`4687765` and `570b6f4` (2026-10-25) between them added **10,218 lines** and
removed **1,606** across **all sixteen** modules. So the corpus's citations
were left pointing at the *previous release's* line numbers, and a reader
following a pointer landed on unrelated code — which is D34's defect,
recurring exactly as D34 predicted (*"the accumulated cost of the rule in
`AGENTS.md` §6"*).

The evidence is two lines that are easy to check:

| Claim | v0.2.10 (`270cceb`) | 2026-10-27 (`570b6f4`) | current tree | corpus cited, 2026-10-27 |
|---|---|---|---|---|
| `Provenance::CargoManaged { .. } => "cargo_managed"` | `src/update.rs` line 187 | `src/update.rs` line 198 | `src/update.rs:167` | 187 |
| `.with_integrity(IntegrityRequirement::Sha256(*manifest.digest()))` | `src/update.rs` line 1175 | `src/update.rs` line 1374 | `src/update.rs:1298` | 1175 |

The **current tree** column was re-derived on 2026-12-21 by reading the
source: the comment reduction moved both lines, so the numbers the
2026-10-27 pass measured no longer resolve. The two historical columns
name the commit they were measured in and carry their numbers in prose,
because a `file.rs:N` form for a historical number resolves against the
current tree and names unrelated code — which is the defect this row is
about.

### The method

Every citation in the corpus was measured against the current tree by asking
one question: **does the cited range still carry what the sentence names?**
The identifier the sentence names is the *anchor*; a citation is stale when
its range no longer contains it. A stale citation is then re-derived from the
source — never shifted arithmetically — by one of two routes:

- **MAP.** The cited block's content is preserved verbatim in the current
  file. Its new home is found by aligning a candidate baseline revision
  (`v0.2.10`, `a7191a8`, `3df22cd`, `4687765`, `570b6f4`, `38f2759`) with the
  current one, and the proposal is accepted only when the two blocks are
  **identical** — the same standard the 2026-10-21 pass used — *and* the
  citation was correct against that baseline.
- **ANCHOR.** The block was rewritten by the sweep, so its old content no
  longer exists. The anchor is located by its *definition* in the current
  file, and the proposal is accepted only when exactly one definition exists
  and the new range carries the anchor.

Each citation keeps its **form**: a bare `:N` stays bare, an explicit
`file.rs:N` stays explicit.

### What was done, and what was not

**552 citations** were re-derived by the MAP route — 32 in
`01-domain-and-errors.md`, 17 in `02-cli.md`, 14 in
`03-config-and-editor.md`, 108 in `04-policy-and-scope.md`, 7 in
`05-discovery.md`, 9 in `06-discovery-state.md`, 14 in `07-workspace.md`, 36
in `08-traverse.md`, 26 in `09-cleanup.md`, 23 in `10-reporting.md`, 23 in
`11-progress.md`, 121 in `12-self-update.md`, 27 in `13-orchestration.md`, 30
in `14-testing-and-verification.md`, 3 in `15-distribution-and-release.md`,
14 in `16-interactive.md` and 48 in `overview.md`. The pass changed
**citation numbers only**: of 523 changed line pairs, 520 differ only inside a
citation, and the 3 that differ in prose are the deliberate amendments in D49,
D50 and register rows 61 and 96.

**2,744 citations remain unverified** and are **open**:

| Count | What they are |
|---|---|
| 561 | an anchor places them unambiguously, but the *range* needs a human's confirmation — the anchor names the item, not the block |
| 1,577 | need hand review: the block was rewritten, the anchor is ambiguous, or several anchors compete |
| 547 | carry no code anchor to re-derive from, so nothing can place them mechanically |
| 47 | name a line that no longer exists in the target file |
| 12 | name a vendored dependency (`dua-core-4.1.0`, `eggup-core-0.1.2`, `filesize-0.2.0`) rather than this repository, so this repository's tree cannot place them |

The tool is **not checked in**: it is a one-shot re-derivation, not a gate,
and `scripts/` holds gates (see `architecture/14-testing-and-verification.md`
§5). The method above is reproducible without it.

### The gate gap is still the real defect

D34's disposition — *"the gate gap is not fixed"* — still holds, and this
section is the second recurrence of it. `scripts/check-doc-citations.py`
resolves `file.rs:N` and checks that the line is **in range**; it never checks
that the line still *says* what the sentence claims, and it covers
`architecture/` only. A sweep that adds a thousand lines to a module
invalidates every citation past that point while the prose keeps reading as
true, and nothing notices. **WP-10** — a checked-in citation manifest and a
content check — remains the fix, and remains unbuilt.

## Non-goals

- Changing the canonical Full cleanup spelling. That is a durable decision and
  belongs to ADR 008; this plan neither proposes nor pre-empts it.
- Changing the Full cleanup gate. Also ADR 008.
- Widening the Routine scope to include the working directory. ADR 003 §1 and
  ADR 006 §1 define the scope as seed + learned roots with the CWD as a
  *filter*; widening it is a direction change, not a corrective.
- Any change to Cargo resolution, ownership proof, activity gates, cleanup
  safety, exit-code semantics, or the JSON envelope.

## Current implementation evidence

All findings below were reproduced against a locally built `v0.2.9` binary on
a non-root Linux workstation, unless stated otherwise.

| # | Defect | Evidence |
|---|---|---|
| D1 | The root `long_about` states that "`cargo cleanme scan` with no ROOT is the full read-only machine reconciliation". Bare `scan` is a **usage error** (clap, exit 2) requiring one of ROOT / `--known` / `--all`. | `src/cli.rs:27-28`; ADR 006 §5; `src/cli.rs:136`; `cargo cleanme scan` → exit 2 **The premise no longer holds.** The scan's ROOT is optional (`Scan { root: Option<PathBuf> }`), so a bare `cargo cleanme scan` walks the platform, learns where Cargo projects live, and is the only operation allowed to expire learned roots: it is the machine reconciliation, not a usage error. The root's `long_about` says exactly that, and the sentence is **true**. The "bare `scan` is a usage error" claim described an older CLI. **Corrected 2026-12-08**: the row's acceptance criterion (AC2) demanded a test that cannot exist, and the behavioural anchor is now `a_bare_scan_is_the_machine_reconciliation` in `src/cli.rs`. |
| D2 | The CLI deep dive's own status block repeats D1's stale claim. | `architecture/02-cli.md:8-10` **Corrected.** The CLI deep dive's status block now says that `scan` demands an explicit scope selector, and carries no claim that a bare `scan` is the machine reconciliation. The stale claim is gone; the deep dive no longer repeats D1. |
| D3 | A user-facing diagnostic tells the operator to run `scan --full` — a **hidden** alias that does not appear in `scan --help`. The canonical spelling is `scan --all`. | `src/discovery.rs:379-386` (message at `:378`); `src/cli.rs:151-153` **Corrected.** The diagnostic names `scan`, the canonical spelling: `no Routine roots are available; run \`scan\` or scan an explicit root` (`src/discovery.rs:383-385`). |
| D4 | The README's recovery advice for "scan reports 0 groups" is incomplete: it says to backdate *the sources*, but the activity guard also keys on **directory mtimes**. | `README.md:140`; `src/traverse.rs:461-468` **Corrected.** The README was rewritten on 2026-11-22 (commit `9d324b8`) and carries no backdating advice, so the incomplete advice no longer exists. |
| D5 | The cleanup-safety skill states that any unresolved manifest blocks the whole scope. Since ADR 007 §3–§4 and M017, out-of-boundary unprovables are **reported, never blocking**; only in-boundary byte-capable unknowns block. | `.skills/cleanup-safety/SKILL.md:93-97`; ADR 007 §3-§5 |
| D6 | `docs/USAGE.md` advertises `cargo cleanme clean --full --dry-run` with no note that the operation refuses on a non-root machine, and separately documents that a Full scan is "incomplete" on a typical workstation without connecting the two. | `docs/USAGE.md:115`, `docs/USAGE.md:643-645` **Corrected.** `docs/USAGE.md` advertises the canonical `cargo cleanme --full` and states its cold-start behaviour; the hidden `clean --full --dry-run` example and the disconnected "incomplete" passage are both gone. |
| D7 | No **live** `clean --full` run exists in the evidence base, and the repository knows it: the deep dive marks the fail-closed rule "partial", and the contract test that would cover it is a placeholder no case can satisfy. **Partially discharged 2026-10-21**: a live run now exists (exit `2`, empty stdout, 128 permission-denied traversal errors under `/`, recorded in ADR 008's acceptance record) and the deep dive's claim is corrected; the *case* with a real traversal-derived code remains open, carried by M018. **Re-derived 2026-12-08**: the exit-2 refusal is not a traversal error of its own. A traversal error sets `coverage_complete = false` (`src/discovery.rs:766`), the Full scan derives `full_traversal_complete` from it (`src/main.rs:1695`) and reports exit **1**, and the *cleanup* then refuses with a configuration error, which is exit **2**. The variant that would have carried a traversal-derived code, `AppError::Scan`, is matched by the exit-code mapping (`src/main.rs:58`) but is **constructed nowhere in the crate**, so no code path produces one. ADR 008's acceptance criterion 2 asks for "a fixture that provokes a permission-denied path under a bounded root", and the obstacle is now named: the Full reconciliation walks the **platform root**, which is why the live run took 38 seconds and reported 128 errors under `/`. The learned-state file *is* overridable through `$HOME` and `$XDG_STATE_HOME`, so the learned roots can be bounded; the reconciliation cannot. A bounded case therefore needs either an override of the platform root, which is a production behaviour change and needs its own plan, or a platform-gated case that accepts a 38-second unbounded walk, which this suite does not do. **Rehearsed 2026-12-08.** A live `cargo cleanme --full` run on this host (the 0.2.15 binary, a non-root macOS host) exited **0**: 1,632 manifests discovered, 641 workspaces resolved, 311 diagnostics, five units considered, four cleaned (120,657,907,712 bytes observed, 112.37 GiB) and one skipped `skipped_safety`, with 309 unresolved participants reported, **none** of them permission-denied, and `scope_blocked` false. The 2026-10-21 refusal does not recur, because M018 moved the Full cleanup's proof boundary from the platform root to the learned root: a root the reconciliation can prove is cleaned, and a root it cannot is skipped with a typed reason instead of refusing the whole operation. **The case remains open**, with the blocker recorded rather than assumed. | `architecture/13-orchestration.md:1460`; `tests/cli_contract.rs:3485-3506`; ADR 008's acceptance record |
| D8 | A bare invocation whose working directory lies **outside** the resolved Routine scope reports `0 CleanupUnit(s)`, `0 would-clean`, and exits 0 — silence where ADR 006 §4 requires a typed report. | live run in `/tmp/<scratch>`; ADR 006 §4 **Corrected 2026-12-08 — the premise no longer holds.** ADR 009 (C040) joins the working directory to the maintenance scope, so a bare invocation outside the Routine scope no longer reports zero units. Verified empirically on 2026-12-08: a bare `--dry-run` run from a scratch directory outside the Routine scope reported `selected_roots` containing the working directory and five units, not zero. ADR 006 §4's typed-report requirement is met by the `skipped_outside_selection` reason code, which is exactly what the proposed diagnostic would have duplicated. **No production change is made**: implementing it as written would contradict ADR 009's bounded-sweep decision, which is one of this plan's own stop conditions. |
| D9 | `--include` / `--exclude` are matched against the **workspace root**, not the physical output root, and neither the flag help nor the config key says so. A pattern written as `**/target` matches nothing and produces no warning. | `src/cleanup.rs:1789`, `src/cleanup.rs:1799`; `config.toml` `cleanup.include` / `cleanup.exclude` **Corrected 2026-12-08.** The `--include` and `--exclude` flag help now states that the pattern is matched against the canonical workspace root, the project directory, and not against the physical output directory, with `**/target` named as the pattern that matches nothing. The `config.toml` template carries the same statement for `cleanup.policy.include` and `cleanup.policy.exclude`. |
| D10 | A configured `scan.root` is **silently ignored by a rootless `scan`**: `policy::resolve` returns from its `full` arm before the configured root is read. The behaviour is deliberate — configuration must not narrow the canonical reconciliation command — but the config key's own documentation does not mention it. | `src/policy.rs:19`; `src/main.rs:1203-1206`; `config.toml` `scan.root` **Corrected 2026-12-08.** The `config.toml` template now states that a rootless `scan` never reads `scan.root`, and why: the machine reconciliation must not be narrowed by configuration. |
| D11 | `plans/output-schema-v1.md` lists **19** `reason_code` values; the code has **20**. The missing one is `skipped_outside_selection` — the value M014 actually emits for a workspace outside the selected scope. | `src/cleanup.rs:263-286`; `src/cleanup.rs:1622`; `plans/output-schema-v1.md:48` **Corrected.** `plans/output-schema-v1.md:59` lists `skipped_outside_selection` among the current reason codes. |
| D12 | `plans/output-schema-v1.md` describes a non-UTF-8 path as using "the platform escaped debug form". `output::path` now uses `to_string_lossy()`, so the human and machine renderings **agree** and both render `U+FFFD`. The schema's own wording ("are UTF-8 strings when representable") is also wrong: a path is always a UTF-8 `String`, representable or not. | `src/output.rs:262-266`; `plans/output-schema-v1.md:51` **Corrected 2026-12-08.** The path wording is now unconditional: a path is always a UTF-8 string, each undecodable byte becomes `U+FFFD`, the rendering is lossy and therefore **not injective**, and a path string from the document must not be used as a join key. |
| D13 | `plans/registry.md` contradicts **itself**: the M011C row says the automatic self-update smoke is "demonstrated three times" while the evidence table beneath it lists **seven** green automatic smokes. | `plans/registry.md:123`; `plans/registry.md:182-190` **Corrected.** The registry was compacted on 2026-11-10; the M011C row and its evidence table are gone, so the registry no longer states the count twice. |
| D14 | **The `json-and-exit-contract` skill taught exit codes `17` and `18`.** Neither exists anywhere in the codebase: `src/main.rs:34` is the only non-zero exit and it exits `2` for *every* `AppError`. The `AppError` variants are distinguished by their log-format `reason=` code (`config`, `io`, `scan`, `provenance`, `update`), which is a **different axis** from the exit status. An agent that trusted the skill's table would branch on a status the tool never returns. | `grep -rn '\b17\b\|\b18\b' src/` → no hits; `src/error.rs:1-16`; `src/main.rs:34`; `src/main.rs:56-59` |
| D15 | **The same skill taught four reason codes that do not exist**: `skipped_permission_denied`, `skipped_io_error`, `skipped_never_authoritative`, and `skipped_dryrun`. Zero occurrences in `src/`, `tests/`, `plans/output-schema-v1.md`, or `docs/`. The real set is the twenty variants of `ReasonCode`. | `src/cleanup.rs:263-286`; `plans/output-schema-v1.md:48` |
| D16 | **The `discovery-and-ownership` skill asserted a `[package] ignore` feature** — a manifest-level pruning rule that exists nowhere in `src/` — and described the duplicate-index panic as **live** when it was fixed. | no `[package] ignore` reader in `src/`; `src/traverse.rs:191`, `:198-200`; `src/traverse.rs:529-567` |
| D17 | **The `test-evidence` skill's census was wrong throughout**: 320 declared / 318 Linux / 296 Windows / 317 macOS (the truth is 450 / 448 / 411 / 445); "five modules have zero inline tests" (three do: `main.rs`, `error.rs`, `lib.rs` — `output.rs` has 21 and `domain.rs` has 1); "40.3% in two modules" (42.0%); "the gate only has 2 pinned exit codes" (**three** are pinned: `0`, `1`, `2`); and it named a test, `all_dryrun_modes_emit_zero_clean_spawns`, that does not exist. | `cargo test --lib -- --list` → 448; `src/output.rs`, `src/domain.rs`; `tests/cli_contract.rs:757`, `:1153`, `:674`, `:3076`, `:2016`, `:2055`, `:2077`, `:2107` |
| D18 | **The `release-and-distribution` skill claimed "each static guard runs its own `--self-test` first"** — true for 11 of the 17 scripts. Six do not, and `release-check.sh` *invokes* twelve self-tests rather than providing one. It also enumerated a partial list of the release gate's steps. | `scripts/`; `scripts/release-check.sh:72, 79, 86, 90, 97, 103, 110, 112, 119, 126, 129, 133`; 24 gate steps |
| D19 | **The `planning-and-closure` skill's corrective inventory was incomplete**: it named C001–C009 and C010–C017 only, and did not say that **C035 is deliberately absent** (superseded, on a separate branch, must not be merged). An agent "fixing" the numbering gap would merge a rejected mechanism. | `plans/implementation/artifact-discovery-cleanup/`; `plans/registry.md:41` |
| D20 | **The `cleanup-safety` skill named a `Preview` mode** that does not exist (`Execute`, `Simulate`, `CargoPreview` are the three), cited `OutputOwnershipClass` at `domain.rs:186` (it is `:210`), and described the superseded ADR 007 whole-scope block. | `src/cleanup.rs:36-46`; `src/domain.rs:255`; ADR 007 §1–§4 |
| D21 | **`README.md`, `docs/USAGE.md`, `docs/AUTOMATION.md`, and `docs/TROUBLESHOOTING.md` carried the superseded ADR 007 whole-scope block** in eight places. The docs promised a *more* conservative behaviour than the code performs, and `docs/TROUBLESHOOTING.md` went further: it stated, exactly inverted, that the tool "will not clean the healthy-looking workspaces while silently ignoring the unresolved ones" — documenting a refusal the product deliberately removed. | `src/cleanup.rs:2605-2643`; `src/cleanup.rs:5680`; ADR 007 §3–§4 |
| D22 | **`docs/USAGE.md` carried a verbatim 15-line duplicated block** — two byte-identical copies of the discovery-and-unresolved-ownership paragraph, confirmed identical by md5. | `docs/USAGE.md:208-222` ≡ `docs/USAGE.md:224-238` |
| D23 | **`docs/USAGE.md` and `docs/TROUBLESHOOTING.md` claimed `include` and `exclude` must be absolute paths.** They are not absolute-checked; only `scan.root`, `scan.ignore`, `scan.unignore`, and `cleanup.allowed_output_roots` are. `include`/`exclude` are globs matched against the canonical workspace root. | `src/config.rs:112-127` (four `require_absolute` calls); `src/config.rs:137-147`, `:198-208` |
| D24 | **`docs/USAGE.md` and `docs/UPDATE.md` still called `update_json` "the only untested output surface"** — closed by C022, which pinned the machine contract with four unit tests plus a CLI contract case. | `src/output.rs:945-1065`; `tests/cli_contract.rs:3294` **Corrected.** Neither `docs/USAGE.md` nor `docs/UPDATE.md` carries the claim. |
| D25 | **Three broken anchors** in the user documentation: `docs/USAGE.md` → `#unignore-re-admitted-siblings-fixed-after-0-1-6` (the real slug strips the dots), `docs/INSTALLING.md` and `docs/UPDATE.md` → `#known-defects-by-version` (the heading is "Check this first: known defects by version"). | `docs/TROUBLESHOOTING.md:3`, `:256` **Corrected.** The cited anchor strings are absent from the current guides, and every relative link in the six guides resolves. |
| D26 | **`docs/INSTALLING.md` said "Fifteen releases are published"** — self-contradictory, because `0.2.0` *is* published, just yanked. Sixteen are published; fifteen are installable. It also said man pages are "one per subcommand" (there are **eight**: root, four subcommands, and the three `config` sub-subcommands), and documented `install.ps1 -Dir` when the parameter is `-Directory`. | `git tag` → 16 tags; `man/` → 8 files; `packaging/install.ps1:27`, `:43` |
| D27 | **Thirteen source doc comments still describe the pre-ADR 007 whole-scope block.** `src/cleanup.rs:422`, `:328`, `:1141`, `:2044`, `src/workspace.rs:394`, `:978`, and `src/main.rs:312`, `:366`, `:590`, `:831` say "whole-scope" where the behaviour is boundary-scoped; `src/cleanup.rs:437-438` says "coverage of the selected scope is unproven". `tests/cli_contract.rs:1932-1933` carries the same wording on a test whose *behaviour* is correct — its unresolved manifest is inside the anchor, so it does block. | ADR 007 §3–§4; `src/cleanup.rs:2605-2643`; `src/cleanup.rs:5680` **Corrected 2026-12-08.** One doc comment was still wrong: `ScopeBlockReason::OwnershipUnproven` said "at least one discovered manifest could not be resolved, so coverage of the selected scope is unproven", which is the pre-ADR 007 whole-scope rule. It now states that the manifest must be **inside the proof boundary** and may be active, and names the two cases that are reported and never block. The other twelve sites named here had already been corrected. |
| D28 | **The README's transcripts and its blocked-shape JSON were not real output.** The old README labelled its transcripts "illustrative" and used placeholder byte counts (`8.78 MiB`) and a placeholder file count (`Removed 22 files`) that the tool had never produced. Its "blocked shape" example was worse: it showed `scope_blocked`, `scope_reason`, `unresolved_participants`, and `units_considered` at the **top level** of the document, where the real envelope nests all of them inside `result` — a consumer written from the README would look for a field the tool never emits at that level. | Verified against the release binary: the real blocked document nests the block inside `result`, adds `unresolved_ownership`, and reports `summary.diagnostics: 1` with exit `1`. The five README transcripts (dry-run, scan, real clean, JSON, log) are now captured from a build of this source tree and match byte for byte, paths abbreviated to `~/…`. |
| D29 | **The published-release count is hand-maintained in three places and has drifted at least three times.** `docs/INSTALLING.md:3`, `AGENTS.md:14`, and `.skills/release-and-distribution/SKILL.md:141` each state "N releases are published; M are installable" in prose. The count read "Fifteen" when there were sixteen, "Sixteen" when there were seventeen, and "Seventeen" when there were eighteen; the three copies can also disagree with *each other*. The number is not derivable from the tree — the git tags and crates.io are the only authorities — and **no gate resolves the prose against them**. D26 corrected one instance of this; it did not touch the mechanism, so the drift recurred at the very next publication. | `git tag` → 18 tags; crates.io `/api/v1/crates/cargo-cleanme` → 18 versions, `0.2.0` yanked; `architecture/overview.md` §10 finding **50** **Corrected 2026-12-08 by C049.** The mechanism now has a gate: `scripts/check-published-counts.py` resolves the published-release count in `AGENTS.md` and in `.skills/release-and-distribution/SKILL.md` against the tree's `v*` tags, and fails when the prose disagrees with the tags or when a named yank is not a real tag. `docs/INSTALLING.md` no longer carries the count, so the two remaining copies are the two gated ones. **crates.io is the other authority and is not reachable from this tree**, so a yank the tags do not record is still invisible to the gate: the count is gated against the tags, not against crates.io. |
| D30 | **The `cli-surface-and-argv` skill described ADR 008 as an open question with two unanswered owner forks, and taught a rule that the same ADR reverses.** It carried a section headed "The `--full` spelling question is OPEN", said the ADR was "**`proposed`**, not accepted" and had "**no implementation authority**", and told the reader that ADR 008 "carries two open decisions the owner has not yet answered (the Full-gate options, and whether the policy flags move to the root)". Below it, a second section said the policy overrides live "**only on `clean`**, by design (M012A work package D) … Do not clone them onto the root command to 'make it more symmetric' — that is the change M012A deliberately declined". ADR 008 was **accepted 2026-10-21** with §4 resolved to 4b (the overrides move to the root) and §5 resolved to 5b/5b-i, so both statements became false. An agent that trusted the skill would have refused to implement the accepted decision — and would have had no way to know it had been made. | ADR 008 acceptance record; `.skills/cli-surface-and-argv/SKILL.md` (corrected 2026-10-21) |
| D31 | **The same skill's "The `long_about` lie" section described a lie that no longer existed.** It said "`src/cli.rs:27-28` still says that `cargo cleanme scan` with no ROOT is the full read-only machine reconciliation" and that "the man page overwrites the root `long_about` with its own block in `xtask`, so the man page is unaffected". Both halves were false as of v0.2.10: **C040** (ADR 009) rewrote the root `long_about` so the sentence is gone, and the root man page now renders from that same `long_about` (`src/main.rs:156-164`) instead of from a generator-side block — so the drift mechanism the section describes no longer exists either. The section had survived the fix it described. | `src/cli.rs:21-33`; `src/main.rs:156-164`; C036 D1 (discharged by C040) |
| D32 | **The `planning-and-closure` skill's inventory of the decision record was stale in two places.** It said "The corpus is now **35** correctives, `C001`–`C034` plus `C036`" — the corpus is **40** (`C001`–`C034` plus `C036`–`C041`) — and "**A proposed ADR has no implementation authority.** ADR 005 … and ADR 008 … are both `proposed; not accepted`", followed by "Two open ADRs, two open correctives, and an owner decision between them is the current state of the decision record". ADR 008 is accepted; the corpus grew by six correctives; and an accepted ADR with unimplemented plans is a state the skill had no account of. | `plans/implementation/artifact-discovery-cleanup/` → 40 corrective plans; ADR 008 accepted 2026-10-21 |
| D33 | **The two ADR 008 milestones' status lines asserted an authority the ADR had already granted.** `m018-*.md` and `m019-*.md` both opened with *"Status: **proposed; not active; no implementation authority**"*, and the roadmap and `AGENTS.md` §8 repeated it — while ADR 008's own status line says *"Implementation authority is granted to **M018** (the gate) and **M019** (the spelling)"*. An agent reading the plan first would have refused to implement an accepted decision. The status word was also wrong on its own terms: `plans/003-planning-process.md` §7 defines `proposed` as *"direction exists but is not implementation-ready"* and `ready` as *"dependencies/contracts are satisfied"*, and both contracts were settled at acceptance. | ADR 008 status line; `plans/003-planning-process.md` §7; **Corrected 2026-10-21** — both plans, the roadmap, the registry and `AGENTS.md` §8 now say `ready` and attribute the authority to ADR 008 |
| D34 | **The citation gate cannot see the defect it exists to prevent, and the corpus had drifted.** `scripts/check-doc-citations.py` resolves the `file.rs:N` form and checks that the file exists and the line is **in range** — it never checks that the line still *says* what the sentence claims. So a citation whose content had moved is silently green. Measured on 2026-10-21: **412 citations across 24 live documents** pointed at lines whose content had moved since the citing line was last written — 70 in `architecture/01-domain-and-errors.md`, 44 in `architecture/overview.md`, 36 in `architecture/14-testing-and-verification.md`, 33 in `architecture/07-workspace.md`, 30 in `architecture/03-config-and-editor.md`, 23 in `architecture/16-interactive.md`, and 19 each in `architecture/08-traverse.md`, `architecture/09-cleanup.md` and this corrective's own D-table. A reader following a pointer landed on unrelated code. The drift was **pre-existing**, not introduced by any one milestone: it is the accumulated cost of `AGENTS.md` §6's warning that "a fix that adds or removes lines invalidates every citation past that point while the prose keeps reading as true". | **Corrected 2026-10-21**: all 412 re-derived against the current source — 409 mechanically and 3 by hand — each accepted only when the mapped lines carried **identical** content (never shifted arithmetically), and the mechanical passes' diff verified to contain **no prose change**: every changed line differed only inside a citation's numbers. **The gate gap is partly closed** (2026-12-08): the citation manifest is content-keyed, so a prefixed citation whose cited block has changed since the baseline is refused until that change is accepted explicitly, and the corpus's bare citations were re-derived by hand in the same pass. The bare `:N` form is still resolved by nobody; that gap is D50's, and it is open. |
| D35 | **`architecture/overview.md` carried a stale version line.** It read "**Version:** 0.2.9 (unpublished; latest published tag `v0.2.8`)" — two releases out of date in both halves: the tree has been `0.2.10` since the v0.2.10 release, and `v0.2.10` **is** published (tag at `270cceb`, GitHub release immutable and attested, crates.io sha256 `0f2e471b…`). The same paragraph also said "16,113 of them outside every `#[cfg(test)]` scope", which contradicted the module table 90 lines below it (17,268) and was itself stale. Found 2026-10-22 while re-deriving the census. | **Corrected 2026-10-22**: the version line and the line count are now derived from the tree (`Cargo.toml:3` → 0.2.10; `git tag` → 18 tags, the newest `v0.2.10`; `wc -l src/*.rs` → 38,302 with 17,450 outside every `#[cfg(test)]` scope). The drift was pre-existing and unrelated to C042. |
| D36 | **The `config` surface and the root's `--config` flag carry no user-facing description anywhere.** `src/cli.rs:41-42` declares the root's `--config` with no doc comment, so it is the **only** root option rendered with an empty description — `cargo cleanme --help` shows `--config <CONFIG>` followed by a blank line, and the generated `man/cargo-cleanme.1` inherits it as `\fB\-\-config\fR \fI<CONFIG>\fR` with nothing under it. `src/cli.rs:232-235` declares `enum ConfigCommand { Path, Show, Edit }` with no doc comments on the variants, so `cargo cleanme config --help` lists `path`, `show` and `edit` with empty descriptions while `help` has one — and `man/cargo-cleanme-config.1` lists `config-path(1)`, `config-show(1)` and `config-edit(1)` with no descriptions. Worse, the three individual man pages `man/cargo-cleanme-path.1`, `man/cargo-cleanme-show.1` and `man/cargo-cleanme-edit.1` each have an **empty `.SH DESCRIPTION` section** and a `.SH NAME` that is the bare word, so `man cargo-cleanme-path` prints a page that says only "path". The contrast is sharp: `docs/USAGE.md` documents the *configuration file* extensively, and `config edit` is a documented workflow — the surface that reads and writes that file is the one surface with no description of its own. | `src/cli.rs:41-42`, `:232-235`; `man/cargo-cleanme.1`; `man/cargo-cleanme-config.1`; `man/cargo-cleanme-path.1`, `-show.1`, `-edit.1`; `cargo cleanme --help`; `cargo cleanme config --help`. **Corrected 2026-11-10.** Doc comments now describe `--config`, the `config` command, and `path` / `show` / `edit`. The man pages and completions were regenerated from that model. |
| D37 | **A second hand-maintained count has D29's exact mechanism, and it was stale by two.** `architecture/overview.md` §10 stated *"**Sixty-five** findings are recorded here. The count is re-derivable: it is the number of numbered rows in the table below."* — and the table held **69** numbered rows: items 63–67 had been added by C042, C043 and C044 without updating the sentence. The sentence's own claim ("re-derivable: it is the number of numbered rows") is what makes this a *finding* rather than a cosmetic slip: the count is checkable by counting, and it was not checked. This is **D29 in a different number** — a hand-written prose figure with no gate over it, which the D29 entry says "will recur until it is". | `architecture/overview.md` §10; **Corrected 2026-10-22** by C045, while adding items 68 and 69: the count is now re-derived from the table (69 rows) and the prose records the mechanism and the fact that the gate is still not built — the same correction D29 records for the release count, and for the same reason. **The gate is now built**: `scripts/check-published-counts.py` re-derives the findings count from the table and fails when the prose publishes a different one, so a third drift of this count is now a failing gate rather than a finding. The generalisable form of D29 and D37 together: *any number a document asserts about the repository is a number no tool checks* - and for this one, a tool checks it. |
| D38 | **The `planning-and-closure` skill's inventory of the decision record was stale in three places, again.** It said *"The corpus is now **40** correctives, `C001`–`C034` plus `C036`–`C041`"* — the corpus is **44** (`C001`–`C034` plus `C036`–`C045`; C042, C043 and C044 had already been added before this pass, and C045 adds one more). It said ADR 008's implementation plans *"are `proposed`"*, and that the record's state is *"an accepted-but-unimplemented ADR with two planned milestones under it"* — but M018 and M019 are both **`closing`**: implemented, ladder-green, and **not published**. An agent reading the skill would conclude that ADR 008's milestones had not been built and might rebuild them, or that the corpus ended at C041 and might reuse a number. This is **D32 in the same skill, two passes later** — the same inventory, re-derived and re-corrected, and again with no gate over it. | `.skills/planning-and-closure/SKILL.md`; `plans/implementation/*/c0*.md` → 44 files; `plans/registry.md` (M018, M019); **Corrected 2026-10-22** by C045: the corpus count, the ADR 008 paragraph and the state-of-the-record paragraph were re-derived from the tree and the registry — not copied forward — and now say `closing`, `not published`, and 44. **The gate is now built for the corpus**: `scripts/check-published-counts.py` re-derives the ADR, milestone, corrective-plan and closure-record counts and compares them with the corpus's own table, so a third correction of the same inventory is a failing gate now. The `planning-and-closure` skill's own copy of the inventory is **not** in the gate's scope and still has to be re-derived by hand; the generalisable form of D29, D37 and D38 together is *a document that states a fact about the repository is a fact no tool checks*, and that form is half-closed. |
| D39 | **The authoritative production-line figure was stated without the rule that produces it, so it was not reproducible.** `architecture/overview.md` §3 stated *"Production lines | 18,297 | total minus every `#[cfg(test)]` scope"*, and the §3.1 table's `prod` column summed to exactly 18,297 — so the two agreed with each other, but the sentence never said **which** lines a scope owns, and two defensible readings give different numbers: a scope that begins at the `#[cfg(test)]` attribute line and owns its item's closing brace, versus one that begins at the `mod` line and stops before the brace. The §3.1 worked example — *"`output.rs` has 540 production lines rather than the 272 a naive 'lines before the first `#[cfg(test)]`' reading would report"* — settled the naive end of the question but not the scope boundary, and the prose described the nested test modules only as *"including the nested test modules"*. The figure was therefore checkable in principle and re-derivable in practice by nobody, which is the same failure as D29, D37 and D38 wearing a different hat. | `architecture/overview.md` §3 and §3.1; `wc -l src/*.rs` → 40,480. **Corrected 2026-10-22** by C045, and the correction is **the rule, not the number**: §3 and §3.1 now state it — production is every line outside a `#[cfg(test)]` scope, where such a scope spans its own attribute line, the item it gates, and that item's closing brace — and that rule was *identified* by reproducing 17 of the 18 published per-module rows exactly; `config.rs`'s row (612) was the single row the rule did not reproduce and is corrected to 613. The figure is now **18,344**, re-derived after C045's own changes, because a census is a statement about the tree. **The gate is still not built** — the generalisable form of D29, D37 and D38: *any number a document asserts about the repository is a number no tool checks*. |
| D40 | **The `planning-and-closure` skill's inventory of the decision record is stale again — the third pass over the same paragraph.** D38 corrected it to *44* correctives (`C001`–`C034` plus `C036`–`C045`) on 2026-10-22; the corpus is now **45** (`C001`–`C034` plus `C036`–`C046`), because C045's implementation found a pre-existing MSRV-lane defect and wrote **C046** to own it rather than fixing it inside C045. The same skill's state-of-the-record paragraph still describes the corpus as ending at C045, and an agent reading it would conclude that C046 does not exist and might reuse the number — the exact failure D38 named. | `.skills/planning-and-closure/SKILL.md`; `plans/implementation/*/c0*.md` → 45 files. **Corrected 2026-10-22** by C045: the count was re-derived from the tree, not copied forward. **The gate is still not built** for the skill's own copy: the corpus's plan counts are gated by `scripts/check-published-counts.py`, but that gate does not read `.skills/`, so a fourth correction of the same paragraph is expected until the skill's inventory is derived or gated. |
| D41 | **The per-platform test census was computed by counting gates instead of gated tests, so the Windows lane's figure was wrong by 16 in every document that carried it.** `AGENTS.md` §6, `.skills/test-evidence/SKILL.md`, `architecture/14-testing-and-verification.md` and `architecture/overview.md` §10's finding 57 all stated **516** on Windows — and **508** before that — while the true figure is **500**. The fault was the method, not the arithmetic: the census was derived by counting `#[cfg(unix)]` *gates* in test scope and subtracting them from the declared total, which is only right while every gate covers exactly one test. Of the 53 `#[cfg(unix)]` attributes in test scope, 33 sit immediately above a `#[test]`, 10 follow the `#[test]` attribute on the same item, and 10 gate a helper or a block — and because a gated block holds further tests, those 53 gates exclude **60** tests. With the three Linux-only tests that are not also unix-gated, **63** of the 563 are excluded on Windows and **500** remain. The Linux and macOS figures were right, which is why the error survived: only the Windows lane subtracts the unix gates, and only Windows has a `windows`-only gate that does not also carry `unix`. | `AGENTS.md` §6; `.skills/test-evidence/SKILL.md`; `architecture/14-testing-and-verification.md`; `architecture/overview.md` §10 finding 57; `rustc --print cfg --target x86_64-pc-windows-msvc`; `cargo test --lib -- --list` → 561 on Linux (552 lib + 9 bin). **Corrected 2026-10-22** by C045, which re-derived all three lanes from the *effective* gate set of each test rather than from a count of gates, and corrected all four documents plus the C045 closure record. **The gate is still not built** — a census that no tool checks is a census that decays, and this one decayed twice before anyone noticed, in the one lane nobody runs locally. **The correction was itself wrong — see D42.** |
| D42 | **C036's own D41 correction was wrong, and the error it introduced was worse than the one it fixed.** D41 claimed the true Windows figure was **500**, on the premise that *"because a gated block holds further tests, those 53 gates exclude 60 tests"*. **The premise is false.** Every `#[cfg(unix)]` block in test scope sits **inside** a test function — `cleanup.rs`, `discovery.rs`, `editor.rs` and `update.rs` each have one — where removing the block removes no test: the test still compiles and still runs. A gated *helper* excludes no test either, because a test that called it would not compile without it, so the test is gated too. The real count is the number of tests whose **effective** gate set contains a `unix` predicate: **45** in the current tree, not 60. The true Windows figure was therefore **516**, not 500 — the correction was 16 in the *wrong* direction, and it was published into four documents. | `AGENTS.md` §6; `.skills/test-evidence/SKILL.md`; `architecture/14-testing-and-verification.md`; `architecture/overview.md` §10 findings 57 and 71; `rustc --print cfg --target x86_64-pc-windows-msvc`; `cargo test --lib -- --list` → 583 on Linux (571 lib + 12 bin) in the current tree. **Corrected 2026-10-23**: the census is re-derived by the method `AGENTS.md` §6 prescribes — a brace-tracking parser that evaluates each test's *effective* gate set — and **the Windows figure is now build-verified rather than asserted**: the test binary cross-compiled for `x86_64-pc-windows-gnu` carries exactly the derived set of tests and no others, and the Linux figure reproduces `cargo test --lib -- --list` name for name. The current census is **585 declared / 583 Linux / 536 Windows / 580 macOS**. D41's own text is corrected in place, because a record of a correction that was itself wrong is a trap. **The gate is still not built.** |
| D43 | **`architecture/13-orchestration.md` §6 quoted an implementation that no longer exists.** The section reproduced `collapse_roots`'s body in a fenced block, and its prose said *"Canonicalization is best-effort. `unwrap_or(p)` (`:1354`) means a non-existent or unresolvable path passes through **unchanged**"* — describing a fallback that the code had stopped using, with a citation into a file where the line had long since meant something else. A reader checking the quote against the source would have found neither the quoted text nor the quoted line. | `architecture/13-orchestration.md` §6; `src/main.rs` `collapse_roots`. **Corrected 2026-10-23**: the quoted block now shows the current implementation, the "best-effort" paragraph describes the *identity*/*spelling* split the current code uses, and the engine's fail-closed re-collapse is cited to the current `validate_cleanup_root` and `run_engine_guarded`. |
| D44 | **`architecture/10-reporting.md` credited `format_bytes` with a second promotion pass that could not run.** The document said a second pass *"catches a value that rounded onto exactly `1024.00` and promotes the unit rather than printing `1024.00 KiB`"*, and that *"the `unit + 1 < UNITS.len()` guards on both passes"* kept `UNITS[unit]` in bounds. There is only **one** pass: the loop's own re-check, after the body has rounded into the next unit's hundredths, is what promotes the value. A second pass could not run, because the loop exits either with the largest unit reached or with the value already below the threshold. | `architecture/10-reporting.md` §4; `src/report.rs` `format_bytes`. **Corrected 2026-10-23**: the prose now describes the loop's own re-check and says there is no second pass. The production rendering is unchanged. |
| D45 | **A source comment described a mechanism the code does not use.** The H-2 re-discovery comment in `src/cleanup.rs` said the post-proof refresh *"only re-resolves **self**"*, which reads as a per-candidate re-resolution. The re-discovery is in fact a **whole-scope** manifest walk over **every** root, run **once per unit**, because the claimant set is global: a manifest appearing under any root after one unit's proof must block the units that follow. The comment understated the check, and a reader reasoning from it would conclude that a manifest planted under *another* root during one unit's cleanup was invisible to the next. | `src/cleanup.rs`; `architecture/09-cleanup.md`. **Corrected 2026-10-23**: the comment now states what the walk does and why the scope is global. The *shape* is load-bearing and is pinned by a regression test, so it is unchanged. |
| D46 | **Source comments named the pre-M019 hidden spelling as if it were the current one.** ADR 008 §4b made the root the canonical cleanup front door: the bounded-root spelling is `cargo cleanme ROOT` and the Full spelling is `cargo cleanme --full`. Forty-five comment lines across `src/cli.rs`, `src/cleanup.rs` and `src/main.rs` still presented `clean ROOT` and `clean --full` as the current way to express those operations. A reader would have looked for a subcommand spelling that the help output no longer advertises. | `src/cli.rs`, `src/cleanup.rs`, `src/main.rs`; `plans/adr/008-accepted-canonical-full-cleanup-spelling-and-proof-scoped-full-gate.md`. **Corrected 2026-10-23**: the comments that present an alias as the current spelling now name the canonical one. The comments that are *about* the alias — its hiding, its conflicts, its published-spelling compatibility — were deliberately left alone, because they are true as written. `clean --known` was also left alone: `--known` lives on the alias and has no root-level spelling, so `clean --known` is still the only way to write it. |
| D47 | **The staged-release validator summarised its own inventory as "2 installers" while the inventory it checks has four.** `scripts/validate-staged-release.py` builds the required asset set from five contracted binaries, five `.sha256` sidecars, `release-manifest.json` and **four** installer wrappers — `install-exact.sh`, `install-exact.ps1`, `install.sh`, `install.ps1` — and then printed a summary note with the installer count written out as the literal `2`. The *check* was correct and passed on every release; only the human-readable line was wrong, and it is the line the publication gate asks a human to read. The number came from the module docstring, which described only the two exact-release bootstrap installers and did not mention the two public wrappers. The **v0.2.10 release record** quoted the line as "4 installers" — it corrected the tool's output in prose rather than recording what the tool printed, so the wrong number survived in the tool *and* in the record that quoted it. | `scripts/validate-staged-release.py`; the v0.2.11 validator log (run `40216008270`), whose `[1/6]` note read "… + 2 installers" against a 15-asset inventory. **Corrected 2026-10-25**: the installer names are now a named constant and the summary note **derives** its count from that set, so the composition it states cannot disagree with the inventory it checks; the module docstring states all four wrappers. The fix landed *after* v0.2.11 was published, because the staged bytes bind the release manifest to the tagged source revision and re-staging for a summary label would have voided a valid, fully validated candidate — the v0.2.11 receipt quotes the line as it printed. **The gate is still not built**: a note that states a count instead of deriving it is a count no tool checks. |
| D48 | **Two user-facing documents placed a *machine* reason code on stderr, where the code is carried only by the JSON envelope.** The same mechanism as D47, one layer out: a document that names the machine value where the human channel carries only prose teaches a reader to look for a code the tool never prints there. | the two user-facing guides; the JSON envelope's own shape; `src/output.rs`; **Corrected 2026-10-25** |
| D49 | **The hidden `clean` alias is advertised in all five generated completions, and the only record of it called it a bash-only leak.** `clean` is hidden in `--help` (`#[command(hide = true)]`, `src/cli.rs:270-271`) precisely so the root stays the only advertised cleanup front door, and the alias's own doc comment says it keeps every published spelling working *"without advertising a second front door"* (`src/cli.rs:271-275`). But `clap_complete` enumerates `cmd.get_subcommands()`, which includes hidden subcommands, and offers no way to suppress one — so every generated completion offers `clean`: bash `opts="… scan config clean update"` (twice), zsh `'clean:Preview or execute cleanup…'`, fish `__fish_seen_subcommand_from scan config clean update`, PowerShell `[CompletionResult]::new('clean', 'clean', …)`, Elvish `cand clean '…'`. The **v0.2.11 release report described this as a bash leak**; it is all five. The hidden *flags* are handled per shell and inconsistently: bash offers `--dryrun`, fish does not. | `completions/` (all five); `src/cli.rs:270-275`; `clap_complete` 4.6.11's `aot/shells/*.rs`; `plans/closure/artifact-discovery-cleanup/m019-status.md` §4. **Corrected 2026-10-27**: the release report's characterisation is corrected here — the v0.2.11 receipt never mentioned the alias, and it is **closed** in any case, so it is not amended. The **decision** is recorded rather than an artefact changed: the alias keeps its generated artefacts, exactly as M019 decided for its man page — the alias works, it is regenerated from the same clap model, so it cannot drift. Excluding it from the completions is *possible* but not free: it would require either removing the alias from the clap model — which breaks the single-model property C045 established, since the binary, the tests and the generated artefacts must see the same surface — or per-shell text surgery in `xtask`, which the generator's own design forbids ("nothing here restates command syntax"). The owner may direct the surgery; the tool has no way to suppress a hidden subcommand. |
| D50 | **The architecture corpus's citations describe the v0.2.10 tree, not the current one — a second recurrence of D34, and the re-derivation of 2026-10-25 was aligned to the wrong baseline.** Measured on 2026-10-27: the corpus's line numbers are the **v0.2.10** ones (`270cceb`), which is **10,218 insertions and 1,606 deletions** behind the current `src/` — the post-0.2.10 sweep (`a7191a8`, `3df22cd`, `4687765`, `570b6f4`) changed **all sixteen** modules. A reader following a pointer lands on unrelated code: `Provenance::CargoManaged { .. } => "cargo_managed"` is at `src/update.rs` line 187 in the 0.2.10 tree (`270cceb`), at `src/update.rs` line 198 in the tree this was measured against (`570b6f4`), and at `src/update.rs:167` in the current tree, and the corpus cited 187; `.with_integrity(IntegrityRequirement::Sha256(*manifest.digest()))` is at `src/update.rs` line 1175 in the 0.2.10 tree, at `src/update.rs` line 1374 in the 2026-10-27 tree, and at `src/update.rs:1298` in the current tree, and the corpus cited 1175. The pass of 2026-10-25 was titled *"re-derive the architecture corpus against the 0.2.10 tree"* — the wrong tree. **D34 predicted this**: it recorded the drift as *"the accumulated cost of the rule in `AGENTS.md` §6"* and left the gate unbuilt, so nothing noticed the sweep that followed it. | **Partly corrected 2026-10-27; the rest is open.** Every citation whose cited block is **content-identical** in a candidate baseline and in the current tree was re-derived — the same standard the 2026-10-21 pass used (*"each accepted only when the mapped lines carried identical content"*), never shifted arithmetically — and the re-derivation touched citation numbers only, no prose. The remainder — citations whose block was **rewritten** by the sweep, and citations with no code anchor to re-derive from — are **open** and need the hand review D34's pass needed. The method and the counts are recorded in this plan's "The 2026-10-27 citation re-derivation" section below. The v0.2.11 receipt is **closed** and is therefore not amended. **The gate gap is still not built**: `scripts/check-doc-citations.py` checks that a cited line is *in range*, not that it still *says* what the sentence claims, so this will recur after the next sweep. **Re-derived 2026-12-21**: every pointer in this row now names the tree it was measured in and carries the current tree's location beside it, so none of them resolves to unrelated code. The corpus's `file.rs:N` citations were re-pointed by content on the same date, so the corpus no longer cites the 0.2.10 numbers; the **bare** `:N` form is D105's open finding, and WP-20 stays open. **Re-derived again on 2026-12-21**: the bare form was re-pointed in two passes — a machine-decidable pass that renumbered 152 citations and re-formed 11, and a hand pass over a stratified sample that re-pointed a further 29 and corrected four the machine pass had mis-attributed. The residual, and why the work package stays open, is recorded in "The 2026-12-21 bare-citation re-derivation" below. |


**D2 is already resolved** by the architecture documentation pass of 2026-10-19:
`architecture/02-cli.md` was rewritten against the current source and its status
block now states the explicit-selector rule. D2 is retained in the table so the
record shows that the defect was found, and was fixed by re-deriving the
document against the code rather than by editing the text in place. **D33 and
D34 were resolved on 2026-10-21** — the status-line contradiction was corrected
against ADR 008's authority grant, and the 224 drifted citations were
re-derived against the current source with content equality as the acceptance
criterion. **D34's underlying gate gap is still open** and is carried as WP-10.
The remaining D-series entries are open.

## Why previous verification missed it

This is the field that matters most; see `plans/003-planning-process.md` §6.

**D30 / D31 / D32 — a skill's statement about a decision's *status* has no
expiry.** The skills are hand-maintained prose, and nothing asks whether the
ADR they describe is still proposed. ADR 008 sat in `proposed` for two days
after the C039/C040 work, and the `cli-surface-and-argv` skill carried a
section headed "The `--full` spelling question is OPEN" — a heading that reads
like a live question and is indistinguishable from one. D31 is the mirror
image: the same skill described a defect that C040 had already fixed in the
published v0.2.10, so the section survived the fix it described. D32 is the
same mechanism applied to a count: the corpus grew by six correctives and the
skill's "35" was never revisited.

The shared cause is that **a statement about the decision record is not
itself part of the decision record**. D29 is the same shape in a number, and
its note ("the gate is not built, so the drift is expected to recur until it
is") applies here too: no gate resolves a skill's prose against the ADR
directory. The correction in this pass was to *re-derive* the three sections
against the accepted ADR rather than to edit the stale sentences in place,
and to say explicitly in the skill what the difference is between an ADR that
is *accepted* and an ADR that is *implemented* — because that difference is
the trap an agent falls into.

**D1 / D2 — the drift gate does not cover `long_about`.** The repository's
generated-artifact gate (`generate-docs -- --check`) renders the man page from
the command's `about`, and `man/cargo-cleanme.1` contains **no** instance of
the stale sentence (`grep -c "no ROOT" man/cargo-cleanme.1` → 0). The stale
sentence lives in `long_about`, which the man page does not render and the
gate therefore never sees. Its only surface is `cargo cleanme --help`, which
is ungated. The *behaviour* is correctly guarded — `scan` requires a selector
and that test is green — so the behavioural and textual contracts were allowed
to diverge with nothing to notice.

**D3 — no rule forbids advertising a hidden spelling.** The repository has a
strong, deliberate convention that hidden aliases exist for compatibility only
(`--dryrun`, `--yes`, `scan --full`), and one test even asserts the hidden
alias is absent from `scan --help`. But nothing asserts the converse
direction: that a *message* never names a hidden spelling. The message was
written when `scan --full` was still the published spelling (ADR 003 §5), and
the spelling was demoted to hidden by ADR 006 §5 without auditing the
messages that referenced it.

**D4 — the advice was written against file mtimes only.** The activity walk
stats **every** entry the traversal yields, directories included
(`src/traverse.rs:461-468`), and `dua_core::walk` yields directories as
entries. A directory's mtime changes whenever an entry is added or removed
inside it, so a build that writes into `src/` marks the workspace active
even if every file inside is old. The README sentence and the `scan`
doc comment both describe the rule in terms of *source* changing, and no test
exercises the "every file backdated, one directory mtime fresh" case.
Reproduced live: a scratch project with every file touched to two hours old
but with `src/` still at build time reported `active_skipped=1` in the scan
statistics and produced zero output groups; backdating the directories
immediately made the group appear.

**D5 — the skill is not gated against the ADRs it summarizes.**
`scripts/check-doc-citations.py` gates the mechanical half of `architecture/`
citations only (it globs `architecture/*.md`); the eight skills in `.skills/`
are hand-maintained prose with no cross-check. ADR 007 was accepted
2026-10-16 and M017 implemented it, but the skill's "unresolved ownership
blocks the whole scope" section was not revisited. The live run proves the
code follows ADR 007 — 12 unresolvable `fuzz/Cargo.toml` manifests were
reported and did **not** block the worktrees cleanup — so the skill now
teaches the opposite of what the product does.

**D14–D23 — the ungated surface is the *agent-facing* surface, and it is where
the fabrications concentrated.** The defect class is not "one document drifted".
It is that `.skills/`, `docs/`, and `README.md` have **no mechanical check at
all** (`scripts/check-doc-citations.py` globs `architecture/*.md` only), while
they carry the highest *authority* in the repository for an agent: a skill is
read as current instructions, and a doc is read as current behaviour.

What that permits is worse than staleness. D14 taught exit codes `17` and `18`
that exist nowhere. D15 taught four reason codes that exist nowhere. D16
described a `[package] ignore` feature that exists nowhere, and described a
panic as live that was fixed. D17 carried a test census that disagreed with
the code on every axis and named a test that does not exist. These are not
wording problems: an agent that trusted D14 would write a consumer that
branches on a status the tool never returns, and one that trusted D15 would
match a reason code that never appears.

The reason no gate caught it is that **a fabricated identifier looks exactly
like a correct one to every check that does not compare against the source.**
A citation checker resolves `file.rs:N`; it cannot know that the *sentence*
around the citation is wrong, and it never looks at `.skills/` at all. The
only check that catches this class is the expensive one: re-derive the claim
from the source and compare, which is exactly what this pass did.

Two sub-rules follow, and they are the durable output of this corrective:

1. **Never copy a claim forward from a skill, a doc, or another deep dive.**
   Re-derive it. The drift is not a matter of degree — a copied claim
   propagates a fabrication into a *new* document that then looks
   independently corroborated.
2. **A skill that states an identifier is a liability.** If a skill needs to
   name an exit code, a reason code, a config key, or a test name, that
   identifier is a contract claim, and it must be checked against the source
   every time the source moves. The skills now carry the derivation *method*
   (how to recount the census, how to find the real test names) rather than
   only the numbers, so a future reader can re-derive rather than re-copy.

**D21–D26 — the user documentation described the *pre-ADR 007* product.** This
is the same class as D5, one layer out: the whole-scope block was removed from
the code by ADR 007 and M017, and eight passages across `README.md`,
`docs/USAGE.md`, `docs/AUTOMATION.md`, and `docs/TROUBLESHOOTING.md` still
promised it. The direction of the error matters: the docs described a *more*
conservative behaviour than the code performs, so an operator reading them
would expect a refusal that does not come. `docs/TROUBLESHOOTING.md` went
further and stated the rule exactly inverted — that the tool "will not clean
the healthy-looking workspaces while silently ignoring the unresolved ones" —
which is a description of the defect ADR 007 was accepted to fix.

**D6 / D7 — the evidence gap was documented and left open.** The deep dive
records that no live `clean --full` run exists, and that the one-document
contract test "cannot run `clean --full` because that is a full filesystem
walk". The unit test that covers the gate
(`src/policy.rs:1150`, `full_cleanup_roots(1, Some(state()))`) asserts that a
**literal** `1` is refused; it never asserts that a real traversal on a real
machine produces a non-zero code. The gate was therefore green for a
premise — "code 1 is refused" — that held, while the operation it guards was
unreachable in practice. A live run on a non-root machine produced 127
permission-denied traversal errors under `/` (all in `/var`, `/snap`, `/run`,
`/etc`, `/root`, `/opt`, `/media`; **zero** under `/home`), the Full scan
exited 1, and `clean --full` refused with exit 2. The refusal is not an edge
case; it is the universal outcome for an ordinary user.

**D8 — the silent-no-op defect class was fixed for units, not for scopes.**
ADR 006 §4 required excluded *units* to be reported with a typed reason
("Silence would recreate the M012A silent-no-op defect"), and that was
implemented. The parallel case — the *scope* resolved to roots that do not
cover the working directory at all — was never given the same treatment. A
bare invocation in a directory outside the maintenance scope produces no units
to report, so the reporting mechanism has nothing to fire on, and the run
looks like a successful no-op.

**D9 / D10 — the configuration surface documents the *key*, not the *match*.**
`include` and `exclude` are glob sets, and a glob is only meaningful relative
to something. The code matches them against the **workspace root**; the key
name (`cleanup.include`) and the flag name (`--include`) both suggest the
output directory. Nothing states the subject of the match, so the most natural
pattern an operator would write — the one naming the output directory — is
also the one that never matches. The same gap produced D10: `scan.root` is
read by `policy::resolve` only on the paths that consult configuration, and
the "full" arm returns before that read. The behaviour is *correct* and
deliberate; the documentation does not carry the condition, which is the same
defect class as D1.

**D11 / D12 — the schema document is a snapshot, and nothing re-checks it.**
`plans/output-schema-v1.md` was corrected once (the "ten divergences" fixed
by the schema-document pass) and was then left to drift again. Two changes
landed since: M014 added the `skipped_outside_selection` reason code, and the
non-UTF-8 path rendering changed from a platform-escaped debug form to
`to_string_lossy()`. Nothing compares the document against the code, so each
change silently invalidated a line of it. The document's own wording is
also internally inconsistent: "are UTF-8 strings when representable" describes
a conditional that the type does not have.

**D13 — a control surface that contradicts itself is worse than a stale one.**
The M011C row and the table beneath it are written by different passes and
were never reconciled. A reader who trusts the row under-counts the evidence;
a reader who trusts the table cannot tell which is authoritative. The
registry's purpose is to be the compact, trustworthy answer to "what is open" —
a self-contradicting answer defeats that purpose.

## Invariants

- Nothing in this plan may change what is cleanable, how ownership is proven,
  how activity is detected, or any exit code.
- A hidden alias may be named in a *code comment*; it may not be named in a
  user-facing message or in operator documentation.
- Every user-facing sentence about scope selection must state the condition
  under which it is true.
- The verification ladder in `AGENTS.md` §3 must pass in order, and the
  results actually obtained must be recorded — a passing claim that was not
  run is worse than no claim.

## Production changes

1. `src/cli.rs` — rewrite the root `long_about` (D1) to describe the canonical
   surface as it is: bare invocation is Routine Execute anchored at the
   working directory; `scan --all` is the Full read-only reconciliation and
   requires an explicit selector; `clean ROOT` is the bounded explicit
   scope. Do **not** introduce the ADR 008 spelling here — this plan does not
   authorise it.
2. `src/discovery.rs:379-386` — change the diagnostic text from
   `run \`scan --full\`` to `run \`scan --all\`` (D3). One string.
3. `src/main.rs` — in the bare-invocation path, when the resolved Routine
   scope contains no root covering the current working directory, emit one
   bounded diagnostic naming the working directory and the resolved roots
   (D8). It must be a **diagnostic**, not a block: the run's exit code and
   cleanup behaviour are unchanged. The report must stay within the existing
   bounded-diagnostic contract, and `--format log` must remain one bounded
   line.

## Work packages

Ordered; each is independently verifiable.

- **WP-1 (D1, D2, D3).** Rewrite the root `long_about`; fix the
  `discovery.rs` diagnostic; update `architecture/02-cli.md` §status block and
  §2.2 to state the explicit-selector rule as the current behaviour. Re-derive
  every citation in `architecture/02-cli.md` from the new source — do **not**
  shift line numbers arithmetically (`AGENTS.md` §5). Run
  `scripts/check-doc-citations.py --self-test && scripts/check-doc-citations.py`.
- **WP-2 (D4).** Amend `README.md:136-140` and the `scan` doc comment to say
  that the activity guard considers **file and directory** mtimes, and that
  backdating files alone is not sufficient when a directory's mtime is fresh.
  Add a unit test in `src/traverse.rs` that constructs the "all files old,
  one directory mtime fresh" case and asserts `SourceActivity::Recent`.
- **WP-3 (D5).** Rewrite `.skills/cleanup-safety/SKILL.md` §"Unresolved
  ownership blocks the whole scope" to state ADR 007's actual rule: the proof
  boundary is the selected scope; out-of-boundary unprovables are reported in
  diagnostics and never block; in-boundary byte-capable unknowns block the
  boundary; refused-manifest passengers and scope notes never block; a scope
  that proves zero units against any unproven participant fails closed. Cite
  ADR 007 §3–§5 and M017 by name.
- **WP-4 (D6).** Amend `docs/USAGE.md` to state, next to the `clean --full`
  advertisement, that the operation requires a *complete* Full reconciliation
  and therefore refuses when the platform walk is incomplete — with the
  bounded alternative (`clean ROOT`) named. Cross-reference the existing
  "incomplete" passage at `docs/USAGE.md:643-645` rather than duplicating it.
- **WP-5 (D7).** Produce the missing evidence: a live `clean --full` run on a
  non-root machine, recorded with its exit code and the traversal diagnostics.
  Close the placeholder at `tests/cli_contract.rs:3084-3125` — either by
  making the one-document case runnable against a bounded root that exercises
  the same code path, or by replacing the placeholder with an explicit
  assertion that the path is unreachable and naming the manual rehearsal that
  covers it. Update `architecture/13-orchestration.md` §10 to reflect the
  outcome; do not leave a known-incomplete item described as merely
  "partial".
- **WP-6 (D8).** Implement the WP-3 diagnostic. Add a test that a bare
  invocation whose working directory is outside the resolved scope emits the
  diagnostic, and that it does not change the exit code.
- **WP-7 (D9, D10).** Amend the `--include` / `--exclude` flag help and the
  `cleanup.include` / `cleanup.exclude` comments in the root `config.toml` to
  state that the match is against the **workspace root**, with one worked
  example. Amend the `scan.root` comment to state that a rootless `scan`
  ignores it, and why (configuration must not narrow the canonical
  reconciliation command). The config template is embedded with `include_str!`
  and is part of the published crate, so the change is visible to every user;
  it changes no behaviour.
- **WP-8 (D11, D12).** Correct `plans/output-schema-v1.md`: add
  `skipped_outside_selection` to the `reason_code` enumeration; correct the
  non-UTF-8 path description to state that both renderings agree and render
  `U+FFFD`; and replace "are UTF-8 strings when representable" with the
  unconditional truth. Record in the document that `output::path` is lossy and
  therefore **not injective**, so a JSON path string must not be used as a join
  key. The code is authoritative; the document is corrected to match it.
- **WP-9 (D13).** Reconcile the `plans/registry.md` M011C row with its own
  evidence table, so the registry states one number and the table backs it.
  Do not add a third statement of the count anywhere else.
- **WP-10 (D34, the gate gap).** The citation gate must be able to see the
  defect it exists to prevent. Today it resolves `file.rs:N` and checks that
  the file exists and the line is **in range**; a citation whose content has
  moved is green. The gate needs a **content** check: for each citation, the
  line it names must still carry the content the citing sentence claims.
  The mechanically decidable form is a **checked-in citation manifest** — a
  generated record of `(file, line, content-hash)` for every citation the
  corpus makes — with the gate failing when a cited line's content no longer
  matches its recorded hash, and a regeneration step that re-derives the
  manifest (never shifting a number arithmetically). The same `--self-test`
  discipline applies: the gate must be shown to fail on a known-bad sample,
  and a corpus whose citations have drifted must be a failure case, not a
  green run. **The 412 citations corrected on 2026-10-21 are the baseline the
  manifest starts from** — they are correct today, and the gate's job is to
  keep them correct rather than to find them again.

## Compatibility and configuration effects

- No configuration key changes.
- No JSON envelope change; the new diagnostic is a human/diagnostic-channel
  message, and `--format log` keeps its single bounded line.
- No exit-code change.
- The D1 long_about rewrite changes `cargo cleanme --help` output only. The
  man page is rendered from `about`, not `long_about`, so
  `man/cargo-cleanme.1` is unaffected — but `generate-docs -- --check` must
  still be green, because the CLI surface changed and the drift gate is
  authoritative about that.

## Required tests

- `src/traverse.rs`: a source-activity test for the fresh-directory-mtime case.
  **Added 2026-12-08**: `a_fresh_directory_mtime_keeps_the_project_active`.
  The fixture backdates the project root and its only source file and leaves
  the containing directory fresh, so the directory's own mtime is the only
  evidence the walk can find.
- `src/main.rs` or `src/cli.rs`: a bare-invocation test for the
  out-of-scope-working-directory diagnostic.
- `src/cli.rs`: a test asserting the root `long_about` contains no hidden
  alias spelling (`--dryrun`, `--yes`, `scan --full`, `clean --full`).
  This is the regression guard that D1 and D3 both lacked. **Added
  2026-12-08**: `the_root_help_names_no_hidden_alias` asserts the absence in
  the root's rendered long help, which covers the `long_about` and every
  flag's help text. The root's `--full` help named `cargo cleanme clean
  --full` and does so no longer.
- `tests/cli_contract.rs`: a test asserting the `scan` no-selector case is
  still a usage error (exit 2) — existing coverage, kept as the behavioural
  anchor for the D1 text. **Corrected 2026-12-08**: the scan's ROOT is
  optional, so a bare `scan` is the machine reconciliation and no such case
  exists or could exist. The behavioural anchor is now
  `a_bare_scan_is_the_machine_reconciliation` in `src/cli.rs`, which asserts
  that a bare `scan` parses and resolves to the scan subcommand with no ROOT.
- A **mutation check** for the new long_about test: reintroduce the stale
  sentence and confirm the test fails. **Run 2026-12-08**: the guard's own
  subject is the hidden-alias spelling, so the mutation restores
  `cargo cleanme clean --full` to the root's `--full` help and the test
  fails. A second mutation backdates the fresh directory in the traverse
  case and that test fails too.

## Verification commands

Run in order; stop at the first failure.

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
python3 scripts/check-fixture-portability.py --self-test && python3 scripts/check-fixture-portability.py
python3 scripts/check-doc-citations.py --self-test && python3 scripts/check-doc-citations.py
cargo run --quiet --features dev-tools --bin generate-docs -- --check
```

## Documentation updates

`README.md`, `docs/USAGE.md`, `docs/AUTOMATION.md`, `docs/INSTALLING.md`,
`docs/RELEASING.md`, `docs/TROUBLESHOOTING.md`, `docs/UPDATE.md`,
`architecture/02-cli.md`, `architecture/05-discovery.md`,
`architecture/07-workspace.md`, `architecture/10-reporting.md`,
`architecture/14-testing-and-verification.md`, `architecture/overview.md`,
the eight skills in `.skills/`, `AGENTS.md`,
`plans/output-schema-v1.md`, `plans/registry.md`, the root `config.toml`,
`CHANGELOG.md` (Unreleased). `architecture/overview.md` §3 counts are the
source of truth for module line counts and the inline-test total — if WP-1 or
WP-2 changes either, update the overview first and then align the deep dives.

**The `.skills/` and `docs/` surfaces need a gate of their own.** The
architectural fix for D14–D26 is not "review them more carefully next time" —
it is a checker that resolves the identifiers those documents name against the
source. The shape it would take: extract every exit code, reason code, config
key, test name, and command spelling from `.skills/` and `docs/`, and assert
each against the code. That is mechanically decidable, unlike the citation
gate's semantic half, and it is the only thing that would have caught D14,
D15, and D16. **It has not been written.** Until it exists, the only defence
is the re-derivation discipline above, and every future change to a skill or
a user doc must re-derive its identifiers rather than copy them.

## Acceptance criteria

1. `cargo cleanme --help` contains no statement that is false of the
   current behaviour, and no hidden alias spelling.
2. `cargo cleanme scan` (no ROOT) is the machine reconciliation, the help
   text says so, and a test pins it. **Corrected 2026-12-08**: the criterion
   said the bare form was a usage error. The scan's ROOT is optional
   (`Scan { root: Option<PathBuf> }`), so that was false, and the criterion
   demanded a test that could not exist.
3. No user-facing message or operator document names a hidden alias.
4. The activity-guard advice is accurate about directory mtimes, and a test
   pins the case.
5. The cleanup-safety skill states ADR 007's actual rule, with citations.
6. A live `clean --full` run is recorded with its exit code and diagnostics,
   and the deep dive no longer describes the evidence as merely "partial".
7. A bare invocation outside the resolved scope emits a bounded diagnostic
   and does not change its exit code.
8. The full verification ladder above was run, in order, and the actual
   results are recorded in the closure record.

## Stop conditions

Stop and escalate rather than expand scope if:

- any change appears to require altering a cleanup safety gate, an activity
  gate, an exit code, or the JSON envelope;
- the live `clean --full` rehearsal produces a result inconsistent with the
  evidence in ADR 008 — that would mean the diagnosis is wrong and ADR 008
  must be revisited before this plan continues;
- the `long_about` rewrite cannot be made accurate without introducing the
  ADR 008 spelling (it must be possible to describe the current surface
  truthfully);
- the generated-docs drift gate cannot be satisfied without a change to the
  CLI surface beyond D1's text.

## Closure evidence requirements

Per `plans/003-planning-process.md` §5, a closure record at
`plans/closure/artifact-discovery-cleanup/c036-status.md` must contain: the
implementation commit; a requirement-to-evidence matrix mapping D1–D8 to
evidence; the verification commands **actually run** with their results; the
live `clean --full` rehearsal record (WP-5); known limitations; unresolved
findings classified by severity; and a disposition. Compilation is not
closure.

Per `AGENTS.md` §6, this plan stays **open** until a published release
carries it.

---

## The 2026-12-08 agent-facing re-derivation

Date: 2026-12-08. Baseline: `main` at
`9d324b86f4b004cbd1aa2a13bb04116a4783d95a` (published v0.2.15).

A read-only audit of the six user-facing guides, the eight skills,
`AGENTS.md`, `architecture/overview.md`, and `plans/registry.md` against
the tree. Every defect below was confirmed by reading the source it refers
to. Where the audit's own claim did not survive a second look, the defect
is not recorded here.

### Why this pass exists

The 2026-10-19 pass re-derived the skills, `AGENTS.md`, `README.md`, and
the six guides. It did not read the source *citations* inside the skills,
because the gate that checks citations resolves the `file.rs:N` form inside
`architecture/` only. It did not check the published counts against the
tree, because nothing counts them.

The 2026-10-25 pass re-derived the architecture corpus's line numbers. It
did not check the numbers themselves.

The result is the same pattern the repository has recorded three times: a
hand-maintained statement with no gate over it drifts, and the drift is
expected to recur until the gate exists. This section records the drift
once and, with WP-14, builds the gate.

### New defects

| ID | Defect | Evidence |
|---|---|---|
| D51 | The Windows install destination rows show doubled backslashes inside the code span. | `docs/INSTALLING.md:37-38`; `packaging/install.ps1:107`, `:111` **Corrected 2026-12-08.** The Windows destination rows carry single backslashes, matching `packaging/install.ps1`. |
| D52 | Only `-Force` is given its PowerShell spelling. The PowerShell installer declares `$Version`, `$Directory`, and `$Force`; the guide names `--version`, `--dir`, and `--force`, which are the POSIX spellings and are a parameter error in PowerShell. | `docs/INSTALLING.md:27`; `packaging/install.ps1:41-44`; `packaging/install.sh:72-81` **Corrected 2026-12-08.** `docs/INSTALLING.md` gives the POSIX installer `--version`, `--dir`, `--force` and the PowerShell installer `-Version`, `-Directory`, `-Force`, each with its own spelling. |
| D53 | Five places say a configured `scan.root` replaces the maintenance scope, and none says that it does not bound the machine reconciliation. It does not: the Full arm of `policy::resolve` returns before the configured root is read. | `docs/USAGE.md:27`, `README.md:42`, `docs/AUTOMATION.md:18`, `docs/TROUBLESHOOTING.md:25`, `:63`; `src/cli.rs:332-336` **Corrected 2026-12-08.** All five places now say that a configured `scan.root` applies only to routine maintenance and that a rootless `scan` remains machine-wide. |
| D54 | The rejected legacy selectors are undocumented: `scan --all`, `scan --full`, and `scan --known` are usage errors, and `--known` exists only on the hidden `clean` alias. | `src/cli.rs:242-246`, `:272`; `CHANGELOG.md:13-14` **Corrected 2026-12-08.** `docs/USAGE.md` now states that `scan --all`, `scan --full`, and `scan --known` are usage errors, and that bare `cargo cleanme scan` is the machine reconciliation. |
| D55 | "Command-line usage errors use the normal parser message" is true of parser failures and false of resolver usage errors, which under `--format log` are one bounded `reason=config` line. | `docs/AUTOMATION.md:22`; `src/cli.rs:616-650`, `:754-776`; `src/main.rs:24-34` **Corrected 2026-12-08.** `docs/AUTOMATION.md` now distinguishes a parser failure, which uses the normal parser message, from a resolver usage error, which exits 2 and produces one bounded `reason=config` line on stderr in log mode. |
| D56 | The README's first example uses `ROOT` as though it were a path. The spelling parses, and a copy-paste run fails with `InvalidRoot`. | `README.md:5`; `src/cli.rs:905-915`, the `absolutize_root` failure with `InvalidRoot` at `:912` **Corrected 2026-12-08.** The README example now names a real path. |
| D57 | `--dry-run` and `--cargo-preview` conflict at the same level, but at different levels simulation wins. Neither the conflict nor the precedence is stated. Root-level `--dry-run` is also honoured by `update` and ignored by `scan` and `config`. | `docs/USAGE.md:33-51`; `src/cli.rs:82`, `:680-695`, `:476-480` **Corrected 2026-12-08.** `docs/USAGE.md` states the same-level conflict, the cross-level precedence, and the commands that ignore a root-level `--dry-run`. |
| D58 | The log example shows `reclaimed_bytes`, which the emitter writes only for an executed cleanup, and the guide does not say so. | `docs/AUTOMATION.md:27`; `docs/USAGE.md:98`; `src/output.rs:349-354`, the `log::cleanup` doc, with the `reclaimed_bytes` rule at `:351-353` **Corrected 2026-12-08.** `docs/USAGE.md` states that the log line emits `reclaimed_bytes` only for an executed cleanup, and `docs/AUTOMATION.md` points at it. |
| D59 | A Full cleanup with no learned roots exits `0` with a cold-start note, and on the non-human formats the note goes to stderr. The guides describe the nudge but not the exit code. | `docs/TROUBLESHOOTING.md:46`; `docs/USAGE.md:24`; `src/main.rs:527-565` **Corrected 2026-12-08.** `docs/USAGE.md` states the cold-start exit code and that the note goes to stderr on the non-human formats; `docs/TROUBLESHOOTING.md` points at it. |
| D60 | `config edit` resolves `$VISUAL`, then `$EDITOR`, then `hx`, `vim`, `vi`, or `nano`, and exits `2` when none resolves. The guide does not say which editor runs. | `docs/USAGE.md:74`; `src/editor.rs` `resolve_editor` **Corrected 2026-12-08.** `docs/USAGE.md` states the editor resolution order. |
| D61 | The `json-and-exit-contract` skill states, in three consecutive lines, both that `cargo cleanme scan --all --format json` round-trips and that a bare `cargo cleanme scan --format json` is a usage error. Both are false: bare `scan` is the machine reconciliation, and `--all` does not exist. | `.skills/json-and-exit-contract/SKILL.md:195-197`; `src/cli.rs:242-246`, `:456-464` **Corrected 2026-12-08.** The three lines now say that bare `cargo cleanme scan --format json` round-trips and that `scan --all` is a usage error. |
| D62 | The skills' source citations are systematically stale. 113 of the 114 line-numbered `file.rs:N` citations in the eight skills resolve to an existing file and an in-range line, so the mechanical check would pass; the 114th, `src/style.rs:41`, is the upstream `indicatif` crate's file written in a local-looking form, and the gate skips it only because the stem `style` is not indexed. The real defect is semantic: the cited line no longer carries the claim. Examples: `clean_mode` is at `src/cli.rs:416`, not `:434`; `CleanupReasonCode` is at `src/cleanup.rs:712`, not `:710`; `update_json` is at `src/output.rs:966`, and the skill's `:941` and `:946` are inside a test module; `coordinated_bar_count` is at `src/progress.rs:316`, not `:303`; the one-bar test is at `src/progress.rs:618`, not `:555`; `compose_message` is at `src/progress.rs:378`, not `:365`; `set_determinate_total` is at `src/progress.rs:335`, not `:322`. | the eight `.skills/*/SKILL.md`; the anchors listed here **Corrected 2026-12-08.** Every stale anchor in the eight skills was re-derived from the source by reading the line, never by shifting it. The upstream `indicatif` reference was written in a local-looking form (`src/style.rs:41`) and was dropped, because no such file exists here. |
| D63 | The published `src/` line count is wrong in three places and self-contradictory in one file. The measured value is 46,593. | `AGENTS.md:10` (46,596); `architecture/overview.md:22` (46,596) against `:122` (46,269) **Corrected 2026-12-08 by C049.** The measured value is now **47,232** - 47,077 when C049 measured it - re-derived from the tree, and the gate over it exists: `scripts/check-published-counts.py` re-derives the `src/` line count and fails when `AGENTS.md` or `architecture/overview.md` publishes a different one. |
| D64 | The per-module table is stale on seven rows, and the inline-test census is stale everywhere. Measured: `cleanup.rs` 14,250, `cli.rs` 2,805, `discovery_state.rs` 1,572, `main.rs` 2,611, `editor.rs` 291, `update.rs` 3,339, `discovery.rs` 2,756; 627 declared inline tests, not 625; `discovery_state.rs` 20, not 18. The 625 is published in three documents, `architecture/overview.md`, `AGENTS.md` and the `test-evidence` skill, and `output.rs` is given 21 inline tests where it has 22. | `architecture/overview.md:124`, `:154-163`, `:166`, `:764`; `AGENTS.md:246`; `.skills/test-evidence/SKILL.md:110`, `:130`, `:156`, `:160`; `wc -l src/*.rs` **Corrected 2026-12-08 by C049.** The per-module table and the inline-test census are re-derived from the tree and are **gated**: `scripts/check-published-counts.py` re-derives the declared inline-test count and each module's share of it, and compares both with every document that publishes them. The declared count is now **631** - 628 when C049 measured it; `cleanup.rs` has **155** and `workspace.rs` **93**, and `output.rs` has 22. |
| D65 | The contract-test count is published as 83 and is 81. | `architecture/overview.md:761`; `AGENTS.md:381`; `tests/cli_contract.rs` **Corrected 2026-12-08 by C049.** The contract-test count is **81**, and the gate re-derives it from `tests/cli_contract.rs` and compares it with every document that publishes it. |
| D66 | `AGENTS.md` says M018 and M019 are `closing` and not yet published. The registry, the two closure records, the changelog, and the `planning-and-closure` skill all say both shipped in v0.2.11, with M019 not published before M018. | `AGENTS.md` §8; `plans/registry.md:59`; `CHANGELOG.md` `[0.2.11]` **Corrected 2026-12-08.** `AGENTS.md` now says that both milestones shipped in v0.2.11, with M019 not published before M018. |
| D67 | The second spawn-boundary citation is false. `src/cleanup.rs:1013` is `pub exclude: Vec<String>`; the seam is `src/cleanup.rs:1467` and `:1477`. `src/workspace.rs:82` is a comment; the trait is at `:29` and the runner at `:78`. | `AGENTS.md` §4 **Corrected 2026-12-08.** `AGENTS.md` cites `src/workspace.rs:29` and `src/cleanup.rs:1467`. |
| D68 | The `test-evidence` skill's verification ladder omits the selector-qualification gate, which `AGENTS.md` §3 includes and CI enforces. | `.skills/test-evidence/SKILL.md` ladder **Corrected 2026-12-08.** The `test-evidence` skill's ladder carries the selector-qualification gate, in the position `AGENTS.md` §3 has it. |
| D69 | The `planning-and-closure` skill's corrective inventory, "C001–C034 plus C036–C048", implies one series. C010–C018 live under `distribution-release-update/`. The count it gives, 47, was accurate when written and is now four short of the 51 correctives in the tree. | `.skills/planning-and-closure/SKILL.md:64`; `plans/implementation/**` **Corrected 2026-12-08.** The inventory states the two subsystems the correctives live in and the count of 51, re-derived from the tree. |
| D70 | The per-platform test census is internally contradictory and is not reproducible as stated. `AGENTS.md` §6 says 50 tests are excluded by a `#[cfg(unix)]` gate, that twelve of the fifty carry `#[test]` first, and that a naive grep finds 38; the `test-evidence` skill says 51, eleven, and 39. Neither figure was re-derived. | `AGENTS.md:254-255`; `.skills/test-evidence/SKILL.md:133`, `:146-148` **Corrected 2026-12-08.** The census is re-derived by the method `AGENTS.md` §6 prescribes — a brace-tracking parser that evaluates each test's **effective** gate set against `rustc --print cfg`, not a count of attributes — and it is cross-checked against a runtime listing on macOS (`cargo test --lib --bins --all-features -- --list`, exact set equality) and against a cross-compiled `x86_64-pc-windows-gnu` test binary, which carries exactly the derived set and no others. The figures are now **631 declared, 629 on Linux, 575 on Windows, 625 on macOS** - 628/626/572/622 when they were first re-derived on 2026-12-08; 51 tests carry a `#[cfg(unix)]` gate and 12 of those carry `#[test]` before the gate, so a naive grep finds 39 of the 51. **The census is not gated.** The derivation needs a Rust-aware brace-matching scanner, and a scanner that is subtly wrong publishes a wrong number rather than failing; `scripts/check-published-counts.py` says so in its own docstring and leaves the per-platform census out, for the same reason it leaves the production-line column out. |
| D71 | **Not a defect, on re-derivation.** The registry lists C048 as `closing` and its closure record does not exist. `plans/003-planning-process.md` §7 defines `closing` as "implementation landed and closure evidence is being gathered", and the registry's own row says the record is still outstanding. The state is honest; what is wrong is the published count of plans without a record, and that is D77. | `plans/registry.md:42`; `plans/003-planning-process.md:99`; D77 |
| D72 | The registry embeds the release receipt, the crates.io digest, and two smoke run identifiers, and admits that nothing gates the sentence. `r034-status.md` already owns that evidence. | `plans/registry.md` "Published baseline" and "Not open" **Corrected 2026-12-08.** The registry no longer restates the crates.io digest or the two smoke run identifiers; it points at `r034-status.md`, which owns that evidence. |
| D73 | `architecture/overview.md` §10 finding 50 states the published-release count as "eighteen/seventeen". The two copies that still carry the count agree at 23 published and 22 installable, and the tree carries 23 `v*` tags, so the published figure is corroborated by the tags; crates.io is the other authority and was not queried from this tree. The finding is history and reads as current. Its own premise is stale too: it names `docs/INSTALLING.md` as one of the three copies, and that guide no longer carries the count at all, so two copies remain. | `architecture/overview.md:846`; `AGENTS.md:14`, `:17`; `.skills/release-and-distribution/SKILL.md:141-142`; `git tag --list 'v*'` **Corrected 2026-12-08.** The finding is **history and is marked as such**: the count it quotes is the count at the time of the finding, not the count now, and it is not to be corrected backwards. The count itself is gated, against the tree's `v*` tags, by `scripts/check-published-counts.py`, and the two copies that carry it agree with the tags. |
| D74 | The `release-and-distribution` skill states that `scripts/release-check.sh` is 24 steps, and `AGENTS.md` repeats the count. The number is right: the script carries 24 step banners among its 28 `release-check:` echoes. What is missing is any definition of what counts as a step and any gate over the count, so the next added or removed step re-opens the drift the count exists to close. | `.skills/release-and-distribution/SKILL.md:89`; `AGENTS.md:136`; `scripts/release-check.sh` **Corrected 2026-12-08.** The skill now says what counts as a step and that no gate checks the count; `AGENTS.md` repeats it. The figure of 24 is unchanged. |
| D75 | The `discovery-and-ownership` skill states that the uncertainty vector is always empty, as a production invariant, with no pinning test cited. The claim is true; the citations that support it are not. The skill points at `src/discovery.rs:379-386`, which is the PlatformRoot diagnostic and a different category, and at `src/main.rs:1500-1512` for the filter. The three uncertainty categories are emitted at `src/discovery.rs:923-927` and `:1125-1129`, with `path: None` at `:929` and `:1131`, and the filter is at `src/main.rs:1704-1716`. The same two stale anchors are carried by `architecture/overview.md` §10 finding 56. | `.skills/discovery-and-ownership/SKILL.md:234-238`; `architecture/overview.md:852`; the anchors listed here **Corrected 2026-12-08.** The anchors now name the two emission sites and the filter. The skill also records that the empty-vector invariant is not pinned by a test. |
| D76 | The defect table has no D48 row, although the prose has described D48 since 2026-10-25. | this file **Corrected 2026-12-08.** The D48 row is in the table. |
| D77 | The plan-and-closure count table in the architecture corpus is stale in four of its five rows. Measured on 2026-12-08: ADRs are 10, not 9, because ADR 010 is accepted and missing from the list; the `M`-prefixed milestone plans are 9 (M014-M022), not 7 (M014-M020); the corrective plans are 47 before this pass and 51 after it (C001-C052, less C035), not 45 (C001-C046); the closure records are 89 (78 plan records and 11 release receipts), not 82, and there are eleven `r0NN` receipts, not seven. The numbered milestone plans are 29 files and that count is right, but two of them are `006e` and share one closure record, so a counter that counts identifiers will "fix" 29 down to 28. The committed plans with no closure record are six, not five: C010, C033, C034, C036, C041 and C048. | `architecture/overview.md:961-967`, §"As of this pass `plans/` contains"; `plans/adr/`, `plans/implementation/`, `plans/closure/` **Corrected 2026-12-08.** The corpus's plan-and-closure count table was re-derived from the tree and every stale row corrected: ADRs 10, `M`-prefixed milestone plans 9 (M014-M022), corrective plans 51 (C001-C052, less C035), closure records 94, and the list of plans with no closure record. `scripts/check-published-counts.py` re-derives each of those figures and fails when the corpus publishes a different one, and it compares the named list of plans without a record against the tree, so this row's own gap list cannot drift again. |
| D78 | Two ADRs carry a surface that disagrees with their own status. ADR 010 is accepted, and its filename, its title, and its "Proposed decision (requires acceptance)" heading all say proposed; its "Implementing plan, blocked on this ADR" line is stale as well, because M022 is implemented and published. ADR 004 is a narrower case: its title and status line already say accepted, but its filename still says `proposed` and two of its headings, "Question to decide" and "Evidence required before acceptance", read as undecided. An agent that reads the path first would refuse to implement an accepted decision, which is exactly the failure D33 records for the ADR 008 milestone plans. | `plans/adr/010-proposed-bounded-output-claim-for-unresolved-manifests.md` (filename, `:1`, `:11`, `:48`, `:115`) against its own status line "accepted 2026-11-09"; `plans/adr/004-proposed-bounded-independent-cleanup-proof-islands.md` (filename, `:1`, `:19`, `:45`) against its own status line "accepted 2026-10-16"; the accepted pattern is ADR 008, whose path and title both read `accepted` **Corrected 2026-12-08.** ADR 010 is renamed to `010-accepted-…` and ADR 004 to `004-accepted-…`; both titles, the decision headings, and ADR 010's authority line now agree with the status line. Each ADR carries a dated amendment block recording the old path. The live references are updated; the closed plans, the conditionally closed plans, and the closure records keep their pinned historical paths. |
| D79 | The doc-citation gate's own account of what it checks is wrong. The loop in `check_text` is preceded by the comment "Skip fenced code blocks", but the function has no fence tracking: a fenced `main.rs:999999` is reported exactly like one outside a fence. A guard whose stated behaviour and actual behaviour differ is the same shape as D2. | `scripts/check-doc-citations.py`, the `check_text` loop; verified by probe on 2026-12-08 **Corrected 2026-12-08.** The gate's account of itself now matches its behaviour: a fenced code block is **not** exempt, because the corpus annotates every quoted source line with a trailing `// file.rs:N` pointer and those pointers are real citations. The false comment is replaced with the truth, and the self-test gained a fenced out-of-range case that must fail and a fenced in-range case that must pass. |
| D80 | **The citation gate cannot see a malformed citation path.** `scripts/check-doc-citations.py` resolves a citation with a negative lookbehind that forbids a preceding `/`, so a path that is malformed in a way that leaves a slash in front of the file name matches no citation at all, and the gate reports nothing. The corpus carried exactly one such citation: in the scope-variant sentence of `architecture/overview.md` §4.7, `src/domain.rs` had become `src/dosrc/main.rs`, so a reader following the pointer landed on no file at all, and the gate was green. | **Corrected 2026-12-08; the gate gap is open.** The citation is corrected to `src/domain.rs:11-18`, which is the `ScanScope` enum and its four variants. The gate's own gap is **not** closed: a rule that flags a `src/`-prefixed token whose file does not exist would have to tell a local citation from an upstream one — the corpus cites `indicatif`'s `draw_target.rs` and `directories-6.0.0`'s `src/win.rs` in the same shape — and a heuristic that misfires would fail a correct corpus. The gate gap is recorded and **open**. |
| D81 | **The corpus carries malformed range citations, and the gate cannot see them.** A range citation whose end number is below its start number - `:698-28`, `:964-12`, `:1985-18` - names no line at all, and the citation gate resolves only the prefixed `file.rs:N` form, so it never sees the bare form at all. The corpus carried **52** such citations when this pass began, and the parent commit `570b6f4^` carried **none**: one commit introduced every one of them. | `git show 570b6f4` - the commit "fix(defects): fourteen findings from an interrogation of the 0.2.10 tree" shortened a correct range end in 52 places. **Corrected 2026-12-08.** Every one is repaired by re-deriving it from the source. The repair is a proof, not a judgement, for the ones whose cited block is byte-identical in the current tree; the rest are re-derived by reading. The gate gap is **open** and is recorded as such. |
| D82 | **The workspace deep dive describes a grouping algorithm and a classification order the code does not implement.** The `build_groups` list says the union-find is an "O(n²) pairwise scan, union `i,j` when `contains(pi, pj) || contains(pj, pi)`"; the code walks each node's ancestor chain to its nearest marked ancestor, and says so in its own comment. The list's classification table also puts `owners.len() > 1` first, while the code decides **source overlap first**, so a group whose covering root holds a source tree is `Uncertain` even when several workspaces point at it. The node-collection citation pointed at the workspace-*member* collection, and the citation for `contains`'s doc comment was 196 lines off. | `src/workspace.rs:1892-1944` (`union_groups`), `:1946-2024` (`classify_group`), the ownership decision at `:1995-2014`; the optimisation landed in `3df22cd`, before the corpus's last re-derivation, so the corpus's **numbers** were re-pointed and its **prose** was never re-read. **Corrected 2026-12-08.** The section's citations are re-derived by reading, and the prose states what the code does: the union-find joins each node with its nearest marked ancestor rather than comparing every pair, and source overlap is decided before the owner count. |
| D83 | **The orchestration deep dive describes a `ScanOutcome` that carries a field it no longer has.** The corpus says `ScanOutcome` "carries the exit code plus the proven Full generation and whether its publication survived", and names `ScanOutcome::full_state` in three places. The struct carries one field, `code: i32`; the field was removed when C028 moved the Full cleanup's proof boundary to the learned root, and `grep -rn full_state src/` returns nothing. The source's own doc comment above the struct repeated the same removed design, so the drift was in the tree and in the corpus together. | `src/main.rs:1652-1654`; the field's removal is in `24a9e82` (C028). `policy::full_cleanup_roots` now takes a persisted state and a per-root coverage verdict (`src/policy.rs:1305-1311`), and the Full cleanup resolves from the persisted learned roots (`src/main.rs:1021-1083`) rather than from a scan it ran itself. **Corrected 2026-12-08.** The corpus states what the code does, and the source's doc comment above `ScanOutcome` was corrected in the same pass: it described the generation as carried in the struct and claimed that `--full` consumes the generation reconciled by the traversal it just ran, which is false of the current path. |
| D84 | **Thirteen prefixed citations in the corpus name code they do not name.** The `file.rs:N` form resolves and is in range, so the gate is silent and the sentence it supports points at unrelated code. `architecture/13-orchestration.md` supports "**`--stats`** goes to **stderr** via `eprintln!`, consistent with `src/cli.rs:46-50`" - and `src/cli.rs:46-50` is the `--dryrun` alias field and the `--full` doc comment. The flag's own doc comment, which is what says it writes to stderr, is `src/cli.rs:138-140`. `architecture/overview.md` items 68 and 69 were written against the `src/cli.rs` layout of commit `026a08e` and still cite that layout: `CleanupFlags` at `35-83` (the struct now closes at 91, so `package` and `cargo_preview` fell outside the cited span), the root's flatten of it at `167-168` (now 173-175), the alias's flatten at `286-288` (now 275-277), the `interactive` declaration at `162-163` (now 171-172), the two alias guards at `1332` and `2382-2382` (now 1320 and 2430), and the five scope-derivation functions at spans that now name other functions entirely (`cleanup_request`, `merge_overrides`, `merge_one`, `merge_many`, `merged_clean_mode`). `.skills/cli-surface-and-argv/SKILL.md` carries the same `CleanupFlags` span. | `src/cli.rs:35-91`, `:171-172`, `:173-175`, `:275-277`, `:1320`, `:2430`, `:508-664`, `:798-827`, `:829-837`, `:839-847`, `:684-700`; the `--stats` doc comment is `src/cli.rs:138-140`. Each span is a function's own definition through its end, or a declaration's own lines. **Corrected 2026-12-08.** The manifest was re-based on the corrected corpus and reported **zero** refusals: nine cited blocks added, nine no longer cited. The rest of the corpus is **not** audited by this pass and is recorded as an open finding. |
| D85 | **Two rows of the corpus's own findings table carry citations that name code they do not name.** Finding 30 cites `src/discovery.rs:941` twice where the two uncertainty emission sites are, cites `src/discovery.rs:635` twice where the two `coverage_complete` sites are, and cites `main.rs:1430` for the filter that drops the uncertainty entries - the same copy-paste artifact as D84, in the table that records the corpus's own defects. Finding 35 publishes the corpus's citation counts as they stood in 2026-10-27: 2,742 bare and 2,836 explicit, against the 2,876 bare and 3,194 explicit the corpus holds now, with four per-document figures stale in the same way. | `architecture/overview.md` §10 findings 30 and 35; the counts are the checker's own regex over `architecture/*.md` **Corrected 2026-12-08.** Every anchor is re-derived by reading the source: the two `path: None` sites are `src/discovery.rs:933` and `:1135`, the two `coverage_complete` sites are `:762` and `:1060`, the filter is `src/main.rs:1746`, and the two unit tests are `src/discovery_state.rs:1078` and `:1230`. The counts are re-measured with the checker's own regex. The rows' verdicts are untouched: a finding that is still open stays open. |
| D86 | **The README's prebuilt release target matrix was deleted, and two release gates that read it have been failing on every hosted run since.** Commit `9d324b8` ("Polish user documentation and comments", 2026-11-23) rewrote `README.md` from 163 lines to 84 and removed the `Prebuilt release targets` section. `scripts/check-release-contract.py` requires that heading, all five contracted triples, and the Cargo-only triple in the README (`:443`, `:446-450`), and `scripts/check-installer-contract.py` requires the `armv7` family to be named (`:218`). The contract itself was never touched: `release/eggpack/distribution.toml` still declares the same five targets and still documents armv7's omission, and `docs/INSTALLING.md:44-56` still carries the matrix. The gates were right and the README was wrong. | `scripts/check-release-contract.py:443-450`; `scripts/check-installer-contract.py:218`; `release/eggpack/distribution.toml`; commit `9d324b8` **Corrected 2026-12-08.** The README carries the `Prebuilt release targets` section again, with the five contracted triples and their install names taken from the contract, and names `armv7-unknown-linux-gnueabihf` as Cargo-install-only. Both gates pass with exit 0, their `--self-test` modes pass, and the installer suite that delegates to the contract gate reports 46 passed, 0 failed, 1 skipped. The section states no glibc floor, so the ABI-floor rule at `scripts/check-release-contract.py:498-510` has nothing to qualify. |
| D87 | **`AGENTS.md` section 6 contradicts itself on the per-platform census, and the contradiction was invisible until the hosted lanes ran.** The section's first paragraph publishes 631 declared, 629 on Linux, 575 on Windows and 625 on macOS, and names 617 and 564 as the library lines. Its last paragraph then says the cross-compile check "settled the figure at **572**" and that the cross-compiled library binary carried "the **561** derived lib tests". Both numbers are the *first* derivation, before the C050 and C051 refactors added three tests; the cross-compile was re-run against a tree that had since grown. The corpus was already correct: `architecture/14-testing-and-verification.md` publishes 564 and 56, and the C036 closure record publishes 575. | `AGENTS.md:258-261`; `AGENTS.md:279-281`; `architecture/14-testing-and-verification.md:129-151` **Corrected 2026-12-08.** The stale paragraph now reads 575 and 564, and records that the hosted Windows lane has **executed** the derived set rather than merely carrying it: run `48172184015` reported 564 library and 11 binary tests. The 55 is unchanged and is still correct: it is the count of library tests excluded on Windows (619 declared library tests, 564 compiled), which is a different quantity from the 56 total excluded. The published-count gate does not catch this class: it reads the declared count from `AGENTS.md` but the per-platform figures are not gated, because a derivation needs a Rust-aware scanner and a subtly wrong scanner publishes a wrong number rather than failing. |
| D88 | **The corpus describes `scan --known` as a working spelling in twenty-three places, and the CLI rejects it.** `scan` takes one of ROOT / `--known` / `--all` in the corpus's telling, but `cargo cleanme scan --known` is a parse error: the scan's scope is `ScanIntent::Full` or `ScanIntent::Explicit`, and `ScanIntent` has exactly those two variants. `clean --known` is a different flag, still selects maintenance cleanup, and is what the corpus means by half of these sentences. | `src/cli.rs:2108-2112` (the assertion that `scan --all`, `scan --full` and `scan --known` are all errors); `src/cli.rs:339-347`; `AGENTS.md` §8 already states that `scan --all`, `scan --full` and `scan --known` are not selectors. The corpus says otherwise in `architecture/13-orchestration.md:156, 251, 282, 368, 418, 620, 1364, 1382`, `architecture/overview.md:649`, `architecture/04-policy-and-scope.md:192, 209, 716`, `architecture/03-config-and-editor.md:74`, `architecture/14-testing-and-verification.md:416, 434`, `architecture/02-cli.md` (four), `.skills/cli-surface-and-argv/SKILL.md` (two), `.skills/discovery-and-ownership/SKILL.md` (two) and `docs/USAGE.md`. **Open.** Correcting it is a prose pass over thirteen documents that conflates two different flags; the scan's scope change is older than the corpus's last re-derivation, so the corpus's numbers were re-pointed and its sentences never re-read. |
| D89 | **Two test names the corpus cites do not exist where it says they do.** `known_scan_resolves_routine_without_a_configured_root_and_explicit_with_one` is cited as a test at line 2831 and at line 2830, and `grep -rn` over `src/` and `tests/` finds no such test in either tree - it was removed with the `scan --known` flag. `json_scope_label_follows_the_resolved_scope_not_the_cli_flags` does exist, but at `tests/cli_contract.rs:524`, not at the 510 and 509 the corpus publishes. | `architecture/13-orchestration.md:1382` and `architecture/14-testing-and-verification.md:434` (the removed test); `architecture/13-orchestration.md:1364` and `architecture/14-testing-and-verification.md:416` (the line numbers for a test that lives at `tests/cli_contract.rs:524`). **Open.** A citation that names a test which no longer exists is the same defect class as D84 and D85, but it is invisible to the gate: the gate resolves `file.rs:N`, and a bare test name in a table cell is not a citation. |
| D90 | **The orchestration deep dive cites `src/cli.rs:397` for a scan-intent variant the enum does not have.** The row reads `scan --known` -> `Scan(Maintenance)`, and `src/cli.rs:397` is the doc comment above `Invocation`; `ScanIntent` (`src/cli.rs:339-347`) has two variants, `Full` and `Explicit`, and `Maintenance` is a *cleanup* scope (`CleanupScope::Maintenance`), not a scan intent. | `src/cli.rs:339-347`, `:397`, `:327`. **Open.** The row names a variant that never existed in that enum, in the same table D88 covers. |
| D91 | **The traversal deep dive says the exclusion rule is written twice per function, and it is not.** The rule is one shared helper, `is_excluded_multi`, called from the descent closure and from every evidence path; the same helper was there at HEAD, so no copy was ever duplicated. | `src/traverse.rs:838` (the helper), `:721`, `:769`, `:807`, `:823`, `:896`, `:921` (the call sites); at HEAD the helper was `src/traverse.rs:786`. `architecture/08-traverse.md:724-726`. **Open.** The sentence names two copies of a rule that has one, and the two bare citations it carries (`:500-520`, `:587-607`) cannot be machine-checked. |
| D92 | **The traversal deep dive calls the single/batch parity fixture a three-root fixture.** The test creates three *named* targets and a fourth sparse target, so the count in the sentence is wrong even though the citation is not. | `src/traverse.rs:1014-1055`; `architecture/08-traverse.md:325`. **Open.** |
| D95 | **The reporting and progress deep dives point at a `main.rs` region that does not hold the report emission.** The scan report is written at `main.rs:2000-2007` (JSON), `:2009-2012` (log) and `:2015` (human); the cleanup report at `main.rs:1446-1452` (JSON), `:1454-1457` (log) and `:1460-1481` (human); and the `serde_json::to_string` failures at `main.rs:1451` and `main.rs:2006`. The corpus still points at the **scan-side** region around `main.rs:1605-1707`, which holds `note_absent_learned_roots` (`:1605-1606`), `scope_label` (`:1629-1638`), the `EmitReport` doc comment and enum (`:1637-1648`) and the `ScanOutcome` doc comment and struct (`:1650-1660`). Concretely: `main.rs:1653` is a `ScanOutcome` doc-comment line and is cited for `report::render` and for the human `println!`; `main.rs:1646-1650` is the `EmitReport` variants and the `ScanOutcome` doc head and is cited for the log `println!` and for the `serde_json::to_string` failures; `main.rs:1637-1645` and `main.rs:1640-1644` are the `EmitReport` doc comment and enum; `main.rs:1658` is `struct ScanOutcome {` and is cited for the log-format gate and for the `println!`; `main.rs:1642` is a doc-comment line; `main.rs:1676` is a comment about `scan.root`; `main.rs:1711` is `observer.phase(progress::ScanPhase::Discovery);`; `main.rs:1172-1176` is the `ScanScope::ExplicitRoots` arm; `main.rs:1212-1217` is the `admit_automatic` call; `main.rs:1218` is the `ScanScope::Global` error arm; `main.rs:1189` is the `routine_cleanup_candidates` call; `main.rs:1707` is the `IndicatifRenderer` construction; `main.rs:1290-1296` is `roots_are_related`; `main.rs:1034` is `scope_label: "full",`; `main.rs:1781`, `:1727` and `:1735` are a `HashMap::new()`, a `return Err(error);` and a severity comparison; `main.rs:2105` is the `--stats` comment whose `eprintln!` is at `:2108-2114`; and `main.rs:1486` is a blank line. The **cleanup-side** pointers in the same sentences are right (`main.rs:1446-1452`, `:1452`, `:1629`, `:332`, `:1121`, `:699-700`), so the drift is one-sided: the scan report moved and the corpus's scan-side pointers were never re-derived. **The drift predates this pass.** At the baseline `main` at `49be99d`, `main.rs:1653` was already `code: i32` and `main.rs:1637-1645` was already the `EmitReport` doc tail and enum, so this is not drift C055 introduced. | `architecture/10-reporting.md:58-59`, `:289`, `:321-325`, `:328`, `:507`, `:1021`, `:1037`, `:1130`, `:1132`, `:1253`, `:1589-1590`, `:1850`; `architecture/11-progress.md:16-17`, `:34`, `:379`, `:513-514`; the true sites listed above **Open.** The sentences name the report emission and the pointers name the enum and the struct. This is the same shape as D82: the corpus's numbers were re-pointed at some earlier pass and its prose was never re-read. It is not re-pointed here, because C055 does not touch that surface and the corpus-wide re-derivation belongs to this plan. |
| D96 | **Thirteen deep dives publish a file size that the tree no longer has, and the gate cannot see any of them.** The authoritative table `architecture/overview.md` §3.1 is re-derived and gated and is correct. The **header lines** of the deep dives are not: `01-domain-and-errors.md:589` publishes `tests/cli_contract.rs` as *5345 lines, 83 tests*; `02-cli.md:28` and `:922` publish `src/cli.rs` as *2885 lines*; `03-config-and-editor.md:5` publishes `src/config.rs` as *1547 lines* and `:6` publishes `src/editor.rs` as *292 lines*; `04-policy-and-scope.md:5` publishes `src/policy.rs` as *1,673 lines*; `06-discovery-state.md:5` publishes `src/discovery_state.rs` as *1335 lines* and `:1117` as *the file's 1215 lines*; `07-workspace.md:5` publishes `src/workspace.rs` as *7716 lines*; `09-cleanup.md:5` and `:1309` publish `src/cleanup.rs` as *14622 lines*; `10-reporting.md:12` publishes `src/output.rs` as *1129*; `11-progress.md:5` publishes `src/progress.rs` as *1020 lines*; `12-self-update.md:5` publishes `src/update.rs` as *3342 lines*; `13-orchestration.md:19` publishes `src/main.rs` as *2513 lines* and `:1351` publishes `tests/cli_contract.rs` as *5345 lines, 83 tests*; `14-testing-and-verification.md:45` publishes `tests/cli_contract.rs` as *5,384 lines*; `:336` publishes `src/interactive.rs` as *3606 lines*; and `:1097` publishes `cleanup.rs` as *14,776 lines*. The tree says: `cli.rs` 2872, `config.rs` 1545, `editor.rs` 291, `policy.rs` 1693, `discovery_state.rs` 1548, `workspace.rs` 8012, `cleanup.rs` 14773, `output.rs` 1205, `progress.rs` 1010, `update.rs` 3325, `main.rs` 2644, `interactive.rs` 3610, and `tests/cli_contract.rs` 5209 lines with **81** declared `#[test]`s. **Eleven of the thirteen were already stale at the baseline** `49be99d` — the published `cli.rs` 2885 against a baseline 2872, the published `policy.rs` 1673 against 1693, the published `discovery_state.rs` 1335 against 1548. Only `cleanup.rs` was correct at the baseline (14622) and became stale because C055 grew the file; `output.rs` was already three out (published 1129 against a baseline 1126). `scripts/check-published-counts.py` gates the `src/` total, the per-module test counts and the contract-test counts — it deliberately does **not** gate a per-file line count, so none of these thirteen is covered. | the thirteen sites listed here; `architecture/overview.md` §3.1 (the table that is correct) **Open.** A reader who trusts a deep dive's header line gets a file size that is thirteen to two hundred and ninety-six lines out, and the `83 tests` figure is two out on a count the gate does police elsewhere. The corpus-wide re-derivation belongs to this plan. |
| D93 | **Three published line counts in the testing deep dive were stale before this pass, and one in the overview was stale with them.** `error.rs` was published as 16 lines (the file has 17), `main.rs` as 2656 lines (it had 2624), and `domain.rs` as 500 lines (it has 530); the overview published `output.rs`'s naive "lines before the first `#[cfg(test)]`" reading as 272, when the first `#[cfg(test)]` was at 273. | `architecture/14-testing-and-verification.md` (the three counts); `architecture/overview.md` §3.1 (the naive reading). **Corrected 2026-12-09**, in C055's pass, against the re-derived counts. |
| D94 | **Six prefixed citations in the domain deep dive name code they do not name.** `main.rs:1411-1415` and `main.rs:1605` support "at `Error` severity this makes a Full scan incomplete", and the first is the cleanup resolution while the second is a verbose note about learned roots whose directories are gone; the Full-scan completeness test is `src/main.rs:1732-1736`. `workspace.rs:2024-2025` supports "more than one owner maps to the group" and is `source_overlap |= nested_source_overlap;`; the owner-count test is `src/workspace.rs:2028-2029`. `workspace.rs:2038-2039` supports "output outside the workspace root" and is a comment; the `else` arm is `src/workspace.rs:2042-2043`. | `src/main.rs:1732-1736`, `:1411-1415`, `:1605`; `src/workspace.rs:2024-2025`, `:2028-2029`, `:2038-2039`, `:2042-2043`; `architecture/01-domain-and-errors.md:84`, `:207-209`, `:336`. **Corrected 2026-12-09**, in C055's pass: each citation now names the code its sentence claims. |

| D97 | **`docs/RELEASING.md` publishes the pre-release gate's size as it was before the guard inventory grew.** The guide says the gate "runs **24 labelled steps**", that "**Eleven of the seventeen**" scripts implement a `--self-test`, and that `release-check.sh` "*invokes* twelve other self-tests". The tree says otherwise. `scripts/release-check.sh` carries **28** top-level `echo "release-check: …"` banners, of which the last reports the terminal result and is not a step, so the gate has **27** steps — the figure `AGENTS.md` and the release skill publish, and the one `scripts/check-published-counts.py` gates. `scripts/` holds **20** scripts, **14** of them with a `--self-test`, and the script carries **fifteen** `--self-test` invocations. | `scripts/release-check.sh` (the banners; the `--self-test` invocations at `:72, 79, 86, 90, 97, 103, 110, 112, 119, 126, 129, 133, 137, 141, 145`); `docs/RELEASING.md:42`, `:55-61`. **Corrected 2026-12-09**, in the v0.2.16 release pass: the guide now publishes 27 steps, "fourteen of the twenty", and fifteen invocations, and records that a run given a release tag executes **fourteen** of them, because the identity check then runs in its tagged form and its `--self-test` is skipped. The published-count gate could not have caught this: it reads the step count from `AGENTS.md` and the release skill, and `docs/RELEASING.md` is not one of its publication sites. |
| D98 | **The release skill publishes the same three stale counts, and one of its citations is a truncated list.** `.skills/release-and-distribution/SKILL.md` says the gate "invokes **twelve** `--self-test` modes" and cites the first twelve of them, says "Of the **17** scripts in `scripts/`, **11** implement `--self-test`", and calls the installer-fixture self-test "the twelfth invocation" when `packaging/tests/test_installers.py --self-test` is the **tenth** `--self-test` invocation in the script. The skill's own step count — 27 — is correct, so the document was right about one number and wrong about the three beside it. | `.skills/release-and-distribution/SKILL.md:95-97`, `:104`, `:113-114`; `scripts/release-check.sh:126` (the tenth invocation). **Corrected 2026-12-09**, in the v0.2.16 release pass: the skill now publishes fifteen invocations with the full re-derived line list, twenty scripts with fourteen of them carrying a `--self-test`, and the tenth invocation, and it records that a tagged run executes fourteen of the fifteen. |
| D99 | **The canonical procedure runs the pre-release gate before the tag it is meant to prove.** `docs/RELEASING.md` "Order of operations" step 3 says "Run the complete local gate (below)" and step 4 says "Tag the release commit and push the tag"; "The tag must name the version in the tree" repeats the order, with step 2 as `bash scripts/release-check.sh v0.1.2` and step 3 as "Tag that exact commit". The gate cannot be run that way. With a tag argument it runs `scripts/check-release-identity.py --tag`, which resolves `refs/tags/<tag>^{commit}` and refuses a tag that does not exist ("a release must name an existing exact tag"), and it runs `scripts/check-published-counts.py`, which compares the published-release count with `git tag --list "v*"`. | `scripts/release-check.sh` (the identity step's `--tag` branch), `scripts/check-release-identity.py` (`check_identity`, the `refs/tags/{tag}^{commit}` resolution), `scripts/check-published-counts.py` (`release_tags`, `check_release_count`); `docs/RELEASING.md` "Order of operations", "The tag must name the version in the tree". **Corrected 2026-12-09**, in the v0.2.16 release pass: both places now cut the tag first and run the gate second, and say why. |
| D100 | **The published-release count makes the push order load-bearing, and neither the procedure nor the v0.2.15 receipt says so.** The count in `AGENTS.md` and the release skill is compared with the repository's `v*` tags, and a tag push triggers the CI lane — run `43487617048` (event `push`, head `v0.2.15`) is v0.2.15's tag-push lane — whose `source-hygiene` job checks out the whole history (`fetch-depth: 0`), so it sees the tag that triggered it. A release commit that publishes the *previous* count therefore passes its own branch lane and fails its tag lane. The procedure said only "Tag the release commit and push the tag", and the v0.2.15 receipt records `git push origin main` then `git push origin v0.2.15` — the order that fails under today's gate. | `scripts/check-published-counts.py` (`RELEASE_SITES`, `release_tags`), `.github/workflows/ci.yml` (the `source-hygiene` job's `fetch-depth: 0`), `plans/closure/distribution-release-update/r034-status.md` (step 4's push order); `docs/RELEASING.md` "Order of operations". **Corrected 2026-12-09**, in the v0.2.16 release pass: the procedure now pushes the tag before the branch, and says why. |

| D101 | **The rehearsal script states the wrong exit code for the already-current case, and has done since the exit-code contract changed.** The comment above the dry-run assertion says that the already-current case is deliberately not a success exit — that the tool exits 2 so a script cannot mistake nothing to do for updated, and that asserting exit 0 would have reported a working updater as broken. That was true when it was written on 2026-10-05 (`0aa7664`), when `src/main.rs` had no `AlreadyCurrent` arm and the error propagated to an `AppError`, so the exit was 2. On 2026-10-12 (`eb9ce8e`) the arm was added and the case became a success with nothing to do: `src/main.rs:161-176` returns `Ok(0)`, and the comment there says so — success with nothing to do, exit 0, not a usage error, because schedulers must not alert on it. The script was never updated. Its **assertions** are on the message, not the code, so the rehearsal kept passing and every recorded run shows exit 0; only the stated reason was stale. | `scripts/post-release-smoke.sh` (the comment above the dry-run assertion); `src/main.rs:161-176`; `0aa7664`; `eb9ce8e`. **Corrected 2026-12-09**, in the v0.2.16 release pass: the comment now states the product rule — already-current is a success with nothing to do, the exit code is recorded rather than asserted, and the assertion is the message. The script behaviour is unchanged. |

| D102 | **The canonical release procedure did not name the Windows update qualification, so the pre-publication gate that v0.2.16 needed existed as a workflow file with nothing that dispatched it.** `docs/RELEASING.md` "Order of operations" ran from the candidate build straight to the human inspection of the draft, and its publication gate said "Publication requires **all four** of these" — the candidate build, the staged-release validation, the human inspection and the publish. Nothing in the procedure asked the updater whether it could still reach the version authority on Windows, and neither `docs/RELEASING.md` nor `.skills/release-and-distribution/SKILL.md` mentioned the workflow at all. That is not cosmetic: v0.2.16 shipped a transport upgrade that no pre-publication check had qualified, and the defect the artifact carried was found only after it was public, twice. | `docs/RELEASING.md` "Order of operations" and "Publication gate: both workflows must be green"; `.skills/release-and-distribution/SKILL.md` "Publication order, and why it is that order" and "Before you cut a release"; `.github/workflows/windows-update-qualification.yml`. **Corrected 2026-12-09**, in the v0.2.17 release pass: the procedure carries the qualification as an explicit step between the candidate build and the human inspection of the draft, the publication gate requires it as one of **all five** conditions, and the release skill names it in the publication order and in its pre-release checklist. |

| D103 | **The repository map's row for the findings table published a stale count, and nothing gated it.** `AGENTS.md` §9 says the architecture corpus carries "111 known defects", while `architecture/overview.md` §10 publishes the count it actually holds — 118 rows, numbered to 118. The two documents disagreed, and the gap had been open since the findings table grew past 111. `scripts/check-published-counts.py` gates the findings count in the overview and **not** in `AGENTS.md`, so the drift was invisible to the build: the same passage that names the count as "hand-maintained prose with no gate over it" was true of this sentence. | `AGENTS.md` §9, the repository map; `architecture/overview.md` §10. **Corrected 2026-12-10**, in the C058 planning pass: the row publishes 119, which is the count the table holds after the C058 finding was recorded. The count in `AGENTS.md` remains ungated, and closing that gap belongs to whichever corrective owns the map's counts. |
| D104 | **The release procedure's Windows-qualification step could not be satisfied by any version-bumped release.** `docs/RELEASING.md` step 7 dispatches the qualification "against that exact tag" and requires it to conclude **success**. The updater documents **three** dry-run outcomes (`src/update.rs:361`, `src/update.rs:367`, `src/main.rs:218`), and the workflow accepted only the first two. Before a version-bumped release is published, the built binary is newer than the published release by construction, so the only reachable outcome is the third — *this build is newer than the published release; refusing to downgrade it* — which the gate rejected. The step was therefore unsatisfiable exactly when it mattered, and the v0.2.18 release exercise found it: run `48649999580` returned from the lookup in **one second** with the third outcome, and the gate threw "the dry run returned in 1s without reporting a version-authority outcome". The v0.2.17 receipt records the same step's tag qualification (`48328000810`) as having reported "published is 0.2.17" — that run was executed **after** that publication, not before it, so the step as the procedure wrote it had never been executed in the state it names. | `docs/RELEASING.md` step 7 and the publication gate; `.github/workflows/windows-update-qualification.yml`; `.skills/release-and-distribution/SKILL.md`. **Corrected 2026-12-10**, in the v0.2.18 release pass: the procedure now states all three outcomes, says which one is reachable before publication and why it is evidence the transport reached the authority, and names the `-f source_ref=<tag>` dispatch for a gate repaired after the tag was cut. The workflow was repaired in the same pass, and the repair is proved in the failing direction as well as the passing one. |

| D105 | **The corpus's bare `:N` citations are resolved by no gate, and the 2026-12-21 content re-point could not repair them.** The gate's `CITATION` regex requires a file name, so a bare `:N` is not a citation to it. The 2026-12-21 pass re-derived all 5,969 citations by content — the bare ones included — but a content-anchored re-point moves the code a citation pointed at, so a citation that already pointed at unrelated code is moved faithfully to the new home of that unrelated code. | `architecture/overview.md` §10 row 121; the method, the figures and the hand-check are in "The 2026-12-21 bare-citation measurement" below. **Open.** Two verified instances: `architecture/04-policy-and-scope.md` cites `policy.rs:807-819` for `GetLogicalDrives`/`GetDriveTypeW`, and that range is the doc comment of `canonical_dedup_roots_protecting` — the call is at `policy.rs:792`; and `architecture/03-config-and-editor.md` cites `config.rs:972-976` for "the comment that is a premise guard", and that range is the `is_windows_drive_root` assertion block — the premise guard is at `config.rs:1017`. WP-20 is not discharged by this row: the row is its specification. **The gate gap is unchanged and stays open.** After the 2026-12-21 bare-citation re-derivation, `scripts/check-doc-citations.py` still resolves only the `file.rs:N` form; a bare `:N` is still not a citation to it, and no gate was added in its place. **The 399 stale bare citations were then hand-verified on 2026-12-21** — 356 edits over 253 lines; the residual 119, the five unresolved citations and the two stale sentences are recorded in "The 2026-12-21 hand verification of the 399 stale bare citations" below. **The residual 119 were resolved on 2026-12-22** — 102 citations re-formed to the explicit `file.rs:N` form and 17 sentences rewritten, and the resolver now names no stale bare citation; see "The 2026-12-22 resolution of the residual 119" below. The gate gap itself is unchanged and stays **open**: a bare `:N` is still not a citation to `scripts/check-doc-citations.py`. |
| D106 | **452 of the corpus's citation spans are closed with a doubled backtick.** A citation span opened with one backtick and closed with two renders as a literal backtick inside the span instead of as code. The defect is in the bare-citation form and predates the 2026-12-21 re-derivation: the same 452 spans are in the tree the corpus was written against, and that pass introduced none and repaired none. They are concentrated in `architecture/13-orchestration.md` (213), `architecture/05-discovery.md` (150), `architecture/06-discovery-state.md` (85), `architecture/12-self-update.md` (3) and `architecture/10-reporting.md` (1). | **Open.** The repair is mechanical — one backtick per span — and it is not performed here: it is a bulk edit of citation delimiters across five documents, in the same pass that re-derives the corpus's citation numbers, so the two edits would not be separable in review. |
| D107 | **The architecture corpus and two overview rows published stale test tables, counts and anchors after C059.** The C060 second interrogation found 166 of 179 test-table rows citing wrong or missing-target lines, four test names that no longer exist (eight row occurrences), stale test counts and spans in the CLI, reporting, orchestration and testing deep dives, and overview findings 23 and 99 still pointing at pre-C059 lines. | **Fixed in this pass (C060 D10), 2026-12-26.** Every affected table cell, count, span and anchor was re-derived from the final source tree in `architecture/02-cli.md`, `04-policy-and-scope.md`, `10-reporting.md`, `11-progress.md`, `13-orchestration.md`, `14-testing-and-verification.md`, `15-distribution-and-release.md`, `16-interactive.md` and `architecture/overview.md`; the citation manifest was regenerated and the citation, published-counts, source-comments and proof-reason-code gates pass. The bare-citation gate gap remains D105. |
| D108 | **The third repository interrogation found stale corpus citations, a live-run contradiction, an interactive overclaim and a count that excluded `lib.rs`.** Bare citations in `architecture/03-config-and-editor.md`, `05-discovery.md`, `06-discovery-state.md`, `13-orchestration.md` and other deep dives were stale; `14-testing-and-verification.md` claimed no live `clean --full` run existed while `13-orchestration.md` records two; `16-interactive.md` named the obsolete `RawModeGuard` and overclaimed terminal restoration on every exit path although no signal handler exists; `overview.md` finding 97 cited stale `cli.rs` lines; the published total line count was 16 short because the derivation skipped `src/lib.rs`; `14-testing-and-verification.md` quoted an older `cleanup.rs` size; and the planning-and-closure skill's corrective inventory stopped at 55. | **Fixed in this pass (C061 D6), 2026-12-27.** Citations were re-derived by reading the final source, the doc14 and doc16 prose was rewritten to match source, overview row 97 was re-pointed, the corpus totals and test tables were re-derived with `lib.rs` included (47,669 lines / 21,050 production), the plan-corpus counts and corrective inventory were updated, and the citation manifest was regenerated; `scripts/check-doc-citations.py` and the table validator pass. |
| D109 | **The fourth repository interrogation found the ownership-reclassification direction inverted, a non-cleanup subcommand called read-only, and remaining corpus citations, counts and schema-gap notes out of date.** Six prose sites in `architecture/overview.md`, `04-policy-and-scope.md`, `13-orchestration.md` and `AGENTS.md` stated that a wider universe could reclassify `shared` bytes to `private`; ADR 003/006/009 and the source say adding participants can only reclassify `private` into `shared`, while narrowing is what can promote `shared` to `private`. `reject_cleanup_flags_for` (`src/cli.rs`) said `cargo cleanme {subcommand}` is read-only for `update` (replaces the binary) and `config edit` (mutates the config), and its comments called all three subcommands read-only. `architecture/10-reporting.md` still published a twenty-one-variant `CleanupReasonCode` and described two `plans/output-schema-v1.md` gaps (G1, G2) the schema document had already corrected. | **Fixed in this pass (C062 D10), 2026-12-27.** All six sites now state the ADR direction; the rejection message and comments say the subcommand is not a cleanup command; `10-reporting.md` publishes twenty-three variants and records G1/G2 as consistent with the code. The same pass re-derived the shifted `main.rs` and `cleanup.rs` citations, the module and test counts (47,890 lines / 21,086 production / 676 tests) and the plan inventory (61 correctives, fourteen without a closure record), and the citation manifest was regenerated. |
| D110 | **The fifth repository interrogation found a misleading CLI remedy, a stale smoke-script promise, a code/doc mismatch on the fail-closed config base, false design-paragraph claims in the distribution deep dive, and stale script/corpus anchors.** The `config` cleanup-flag rejection told the operator to run bare `config`, itself a usage error; `scripts/smoke-release-candidate.py` promised a report file it never writes; `finite_output_directories` used `parent().unwrap_or(containing)` while the docs claimed `file.parent()?.parent()?`; `architecture/15-distribution-and-release.md` claimed the staged-validation docstring was stale about two installers although the docstring and inventory both name four; several script line anchors in docs 03/14/15 were stale; and corpus counts did not reflect the C063 source changes. | **Fixed in this pass (C063 D1-D11), 2026-12-27.** The remedy names `config path`, `config show`, and `config edit` (`src/cli.rs:655-665`); the smoke comment describes stdout-only output (`scripts/smoke-release-candidate.py:285-286`); the config base uses `file.parent()?.parent()?` (`src/cleanup.rs:293-296`, `:359-390`); the distribution paragraph now states the docstring and inventory agree (`scripts/validate-staged-release.py:9-13`, `:195-201`); script anchors were re-derived from the final files, and the corpus counts are 48,127 lines / 21,111 production / 676 tests, with 62 correctives, 179 findings, and fifteen closure-record gaps. The citation manifest was regenerated. |
| D111 | **The release-candidate smoke script claimed filesystem isolation it does not have.** Its module and fixture comments said everything runs from a private temporary directory with its configuration isolated through `--config` and that nothing outside the directory is read or written. Bounded `scan` publishes learned discovery state through `ProjectDirs` to the runner's standard state location, and `HOME`/`XDG_STATE_HOME` are deliberately left untouched so Cargo keeps its inputs; the fixture tree is verified unchanged and no destructive cleanup runs, but the standard learned-state file can be written outside the temporary directory. | `scripts/smoke-release-candidate.py:19-22`, `:94-98`, `:188-190`. **Corrected 2026-12-27**, in C064 D12: the comments now state that `--config` isolates the configuration file, the fixture tree is verified byte-identical, bounded scan may update the runner's standard learned-state file outside the temporary directory, and no destructive cleanup is invoked. Behaviour is unchanged; recorded again in C064. |
| D112 | **The sixth repository interrogation found stale corpus citations, a closed C042 gap still listed as live, and platform-census figures that predated the tree.** `architecture/16-interactive.md` §8 listed wide-character display width as an open known gap although C042 closed it; `architecture/14-testing-and-verification.md` still said a naive grep finds 39 of 53 `#[cfg(unix)]` tests when the tree carries 41 of 55; `.skills/test-evidence/SKILL.md` published 645 declared tests, 51 unix-gated tests and 56 Windows exclusions with pre-C064 line anchors; and every deep dive carried citation drift after the C064 source edits. | **Fixed in this pass (C064), 2026-12-27.** Doc16 §8 now records the C042 closure with `char_width` (`src/interactive.rs:1150-1185`) and its two tests; doc14 states 41 of 55 with the `policy.rs:853-854` example; the skill census is re-derived to 685 declared, 683 Linux x86_64, 682 aarch64 host, 679 macOS x86_64, 625 Windows, 55 unix-gated, 60 Windows exclusions and 38.5% in `cleanup.rs` + `workspace.rs`; every gated citation across the sixteen deep dives and `architecture/overview.md` was re-derived from the final source; the ungated plain-number test tables and the architecture tables were re-derived cell by cell (114 plain-number test-table citations, 165 table anchors across ten deep dives, plus the manual duplicate-row fix), with adjacent stale prose corrected in docs 05, 06 and 13 and `architecture/09-cleanup.md`'s reason-code table now listing all 23 variants and the current boundary test; the corpus counts are 48,644 lines / 21,277 production / 685 tests; `architecture/overview.md` §10 carries findings 180-192; and the citation manifest was regenerated. The bare-citation gate gap remains D105. |
| D113 | **The release-candidate smoke script's `--help` check was vacuous for the hidden `clean` alias.** It checked `"clean" in stdout`, which the product name `cargo-cleanme` satisfies even when the hidden command is absent, and it never ran `clean --help`. | **Fixed in this pass (C065 D7), 2027-01-01.** `check_help` matches command-list entries for `scan`/`config`/`update` and runs the hidden `clean --help`, requiring its own usage line (`scripts/smoke-release-candidate.py:136-156`). |
| D114 | **The release-candidate smoke script's external-subcommand check did not set `CARGO` and passed unnormalized.** It ran `["cleanme", "--version"]` with the inherited environment and only checked stdout shape; `--version` is handled before positional validation, so the check passed even when `CARGO` was unset and the leading token was not stripped. | **Fixed in this pass (C065 D19), 2027-01-01.** `cargo_external_env` sets `CARGO` and removes the package-context variables (`scripts/smoke-release-candidate.py:159-171`), and `check_config_path_normalization` proves the token is actually stripped by comparing `cleanme --config <app> config path` with the direct invocation (`:174-210`). |
| D115 | **`launched_by_cargo()` treated any `CARGO` environment as an external-subcommand launch.** `cargo run` and other Cargo-launched children also export `CARGO`, so a direct-equivalent `cargo-cleanme cleanme` under `cargo run` lost the operator's bounded ROOT and widened to Routine cleanup. | **Fixed in this pass (C065 D2), 2027-01-01.** `launched_by_cargo` requires `CARGO` set and `CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH` and `CARGO_PKG_NAME` all absent (`src/cli.rs:933-938`), preferring a false negative (bounded ROOT) over a false positive (machine scope); pinned at `src/cli.rs:2776`, `:2797` and `tests/cli_contract.rs:394`. |
| D116 | **`architecture/06-discovery-state.md` described Windows broad-root names as matched by final component.** The prose said a profile path such as `C:\Users\Alice` would be caught as broad; the code matched the final name at any depth rather than requiring a direct child of a drive/share root. | **Fixed in this pass (C066 D12), 2027-01-01.** The code now requires a direct child of a drive or share root (`src/discovery_state.rs:541-590`, `:572-574`) and the deep dive records that rule; the `#[cfg(windows)]` test at `:1607` is unexecuted on the Linux host. |
| D117 | **`packaging/install.sh` claimed `~/.curlrc` injection was disabled while `--disable` was not the first option.** A `.curlrc` could still inject transfer options despite the header. | **Fixed in this pass (C066 D5), 2027-01-01.** `--disable` is passed first (`packaging/install.sh:309-313`); the header (`:15-17`) and the installer guard now state and enforce the ordering, with `case_curlrc_is_ignored` (`packaging/tests/test_installers.py:1973`). |
| D118 | **`scripts/validate-staged-release.py` check 5 claimed an unmeasurable glibc floor is a failed claim while the code only noted it.** The comment promised fail-closed behaviour the check did not implement. | **Fixed in this pass (C066 D9), 2027-01-01.** `glibc_floor` raises `LookupError` (`scripts/validate-staged-release.py:150`) and `check_glibc_evidence` fails on an absent or unmeasurable floor (`:189`, called at `:368`); self-tests at `scripts/check-staged-validation-contract.py:689-804`. |
| D119 | **`architecture/09-cleanup.md` published pre-C066 line counts, a duplicated escaping implementation, and a stale proof walkthrough.** The header still said 15,531 lines / 5,824 production / 166 tests and the field table and 14-step `final_cleanup_proof_roots` walkthrough pointed at lines that no longer existed after the C066/C067 proof changes. | **Fixed in this pass (C067 D9/D11), 2027-01-02.** The header is re-derived (15,720 lines / 5,812 production / 170 tests; test module 5,818-15,720 = 9,903 lines); `bounded_escaped_field` is documented as the delegating wrapper at `src/cleanup.rs:972-974` over `report::bounded_escaped_text` (`src/report.rs:128-149`); the `ExecutionProof` table and the walkthrough are rewritten against `final_cleanup_proof_roots` (`src/cleanup.rs:5116-5314`), its three helpers and `revalidate_output_measurement` (`:4897-5023`); and the stale `workspace.rs:1572-1580`, `BuildChangingRunner` and `frozen_env` anchors are re-derived. |
| D120 | **`architecture/14-testing-and-verification.md` and `15-distribution-and-release.md` carried stale installer-script anchors and per-platform counts.** `test_installers.py` had grown from 2,394 to 2,401 lines, moving `self_test()` and every roster anchor, while the census still printed 706/701/700/642/697 and 59 unix-gated tests. | **Fixed in this pass (C067 D9/D10), 2027-01-02.** `test_installers.py` anchors are re-derived (`self_test` at 2150, rosters 2091-2109, 2118-2138, 2141-2147, case assertion 2058-2068); the census is 715 declared, 710 Linux x86_64, 709 aarch64 host, 706 macOS, 649 Windows, 61 unix-gated, 66 Windows exclusions, 47 found by a naive grep; per-module and platform counts agree with `architecture/overview.md` §3.1. |
| D121 | **Several deep-dive pointers still named old lines after C066/C067.** `01-domain-and-errors.md` cited the old `CleanReport`, capability and saturating-counter lines; `03-config-and-editor.md` described the old literal-path/glob dangling-escape rule; `10-reporting.md` cited the pre-C067 `format_bytes` loop, test table and 13-test count; `11-progress.md` named old phase transitions; `12-self-update.md` cited `shell_quoted_path` at 177-203; and `13-orchestration.md` named the old reconciliation branch, `report_has_nothing_to_report`, `ScanOutcome`, human render call sites and report test count. | **Fixed in this pass (C067 D11), 2027-01-02.** Every pointer was re-read against the current source and corrected; the citation manifest was regenerated and the gate is clean. This is a documentation correction only; **D50's gate gap is not discharged** (the bare `:N` form is still resolved by no gate). |

### Claims checked and found correct

The audit confirmed, against the tree, and these must not be "corrected":

- The three exit codes and the `exit(2)` mapping for every `AppError`.
- The three cleanup modes and the `CargoPreview` wire label.
- The 23 reason codes in the enum at `src/cleanup.rs:712`, and the
  absence of the four invented codes the skill warns against.
- `EnvelopeV1` at `src/output.rs:8`, and `update_json` as the one
  non-envelope document at `src/output.rs:966`.
- The `CargoRunner` seam at `src/workspace.rs:29` and the
  `include_str!` at `src/config.rs:12`.
- The script inventory: 17 scripts, 6 workflows, 5 completions and 8 man
  pages, and the split of 11 scripts that implement `--self-test` against
  6 that do not, with `release-check.sh` invoking twelve.
- The M018 and M019 sentence in the `planning-and-closure` skill, which
  is the correct one that `AGENTS.md` §8 must be aligned to.
- The changelog entry for 0.2.11 stating that `scan --full` was then a
  hidden alias of `scan --all`. That is the history of that release, and
  the 0.2.15 entry supersedes it. The changelog is not to be rewritten.
- Every relative link in the six guides resolves, and no placeholder
  remains in them.

### New work packages

These extend the ordered list above. Each is independently verifiable, and
each is behavior-preserving unless it says otherwise.

- **WP-11 (D51–D60).** Correct the six user-facing guides. Every wording
  above is given in full in the audit record; apply it, keep the no-dash
  house rule, and keep the guides concise. Where a fact is now stated in
  two guides, keep one and point the other at it.
- **WP-12 (D61, D68, D69, D74, D75).** Correct the skills. D61 is a
  factual inversion of the scan contract and is the most important of
  these. Do not add the facts to the skills; replace the wrong sentences.
- **WP-13 (D62).** Re-derive every source citation in the eight skills.
  Do **not** shift the numbers arithmetically: read the line, and cite the
  line that carries the claim. Extend `scripts/check-doc-citations.py` to
  cover `.skills/` if it can do so without changing its meaning for
  `architecture/`; otherwise record the coverage gap.
- **WP-14 (D63, D64, D65, D70, D73, D77).** Re-derive every published count and
  correct it in every document that carries it, in one pass. Add
  `scripts/check-published-counts.py`, which re-derives the `src/` line
  count, the declared inline-test count, the contract-test count, the
  script count, the plan counts, and the closure-record count from the
  tree, and compares them with the published values in `AGENTS.md` and
  `architecture/overview.md`. It ships with a `--self-test` that requires
  a failure on a known-bad sample. The per-platform census in D70 is a
  separate derivation and is not this script's job.
- **WP-15 (D66, D67, D74).** Correct `AGENTS.md`. D66 is a live contradiction:
  an agent reading it would believe two shipped milestones are unshipped. D74
  touches `AGENTS.md:136`, which repeats the release-check step count; that
  number is right, so the fix is to say what counts as a step and where the
  count is gated, not to change the figure.
- **WP-16 (D72, D76).** Resolve the registry's duplicated receipt and add
  the D48 row to this table. The C048 closure record is not a defect of the
  registry: the status vocabulary makes `closing` the right status while the
  evidence is still being gathered, and the registry says so. Its only defect
  is the published count of plans without a record, which D77 covers.
- **WP-17 (D78).** Make the two ADRs' own surfaces agree with their status.
  Rename `plans/adr/010-proposed-bounded-output-claim-for-unresolved-manifests.md`
  to `010-accepted-bounded-output-claim-for-unresolved-manifests.md`, change
  its title to the ADR 008 form `# ADR 010 (accepted) — ...`, change its
  "Proposed decision (requires acceptance)" heading to a decision heading
  that names the acceptance, and change the "Implementing plan, blocked on
  this ADR" line, which is stale: M022 is implemented and published. Rename
  `plans/adr/004-proposed-bounded-independent-cleanup-proof-islands.md` to
  `004-accepted-bounded-independent-cleanup-proof-islands.md` and retitle its
  "Question to decide" and "Evidence required before acceptance" headings to
  the accepted form. Update the live references:
  `m022-bounded-output-claim-cleanup.md:10`, the artifact-discovery roadmap at
  `:1601` and `:988`, and
  `c034-default-routine-cleanup-live-happy-path-and-ownership-corrective.md:58`.
  Do **not** edit the closed or conditionally closed plans (`m015`, `m016`,
  `c031`), or the closure records (`m022-status.md`, `c031-status.md`,
  `r025-status.md`, `r026-status.md`): their paths and their "proposed"
  wording are pinned historical citations. The `m022` **plan** is `closing`,
  not closed, so its authority line is updated with the rename; its closure
  record is not. Record each rename in the ADR's own dated amendment block
  (ADR 010 already carries one, ADR 004 carries the C004/C006 amendment),
  so the old path stays discoverable.

- **WP-18 (D79).** Make the doc-citation gate's account of itself match its
  behaviour. Either implement the fenced-code-block skip the comment promises,
  or delete the comment and say plainly that a quoted listing is range-checked
  like any other citation. The gate's `--self-test` must gain a case for it: a
  sample holding a fenced out-of-range citation must produce the result the
  chosen behaviour promises.

- **WP-19 (D81).** Repair the corpus's malformed range citations. Each is
  re-derived by reading the source, never by shifting a number arithmetically.
  The **intent** of each is recoverable: the parent commit `570b6f4^` carried
  the pre-corruption value for every one of them, and where the cited block is
  byte-identical in the current tree the re-derivation is a proof rather than
  a judgement. The rest are re-derived by reading. Record the bare-form
  coverage gap as an **open** finding, with a precise specification of the
  gate that would close it; do not build that gate in this pass.

- **WP-21 (D82).** Correct the `build_groups` section of `architecture/07-workspace.md`.
  Re-derive every citation in it by reading the source, and correct the prose
  that describes an algorithm, an order, or a condition the code does not
  implement. A citation re-derivation that moves the numbers but leaves the
  sentence describing the old code is the same defect as D50, in a different
  shape.

- **WP-22 (D83).** Correct the scan and publish section of
  `architecture/13-orchestration.md`. Remove every reference to a field that
  does not exist, state what the code does now, and re-derive the citations of
  the affected paragraphs.

- **WP-23 (D84).** Correct the thirteen prefixed citations that name code they do not
  name. Each is re-derived by reading the source: the span is the function's own
  definition through its end, or the declaration's own lines, and never a number
  shifted arithmetically. Correct a span wherever it appears - `architecture/overview.md`
  and `.skills/cli-surface-and-argv/SKILL.md` both carry the `CleanupFlags` span,
  and the two must not disagree. Re-base the citation manifest on the corrected
  corpus and read every acceptance the re-base reports. Do not extend the pass to
  the rest of the corpus: the class remains an **open** finding, with the
  specification the closure record carries.

- **WP-24 (D85).** Correct the two findings rows whose anchors and counts no
  longer describe the tree. Every anchor is re-derived by reading the source,
  and the counts are re-measured with the checker's own regex over
  `architecture/*.md`. The rows' verdicts are not touched: a finding that is
  still open stays open.

- **WP-20 (D50).** Re-derive the corpus's bare `:N` and `:N-M` citations against
  the current tree. The 2026-10-25 pass re-derived the line numbers and
  "did not check the numbers themselves"; D81 is the evidence that it did
  not. Every bare citation is re-derived by reading the source, never by
  shifting a number arithmetically. The gate does not resolve the bare form
  at all, so the coverage gap is recorded as an **open** finding with a
  precise specification; it is not closed by this work package.

  **Dated note, 2026-12-21.** The re-derivation was performed in two passes. A
  machine-decidable pass re-pointed 152 citations and re-formed 11; a hand
  pass over a stratified sample re-pointed a further 29 and corrected four
  the machine pass had mis-attributed. The residual is recorded in "The
  2026-12-21 bare-citation re-derivation" below. The work package stays
  **open**: the population is the bare citations, and the population is not
  exhausted.

  **Dated note, 2026-12-21 (second pass).** The 399 citations the resolver
  called stale — 396 stale-use and 3 stale-block — were hand-verified and 356
  edits applied; the residual is 119. See "The 2026-12-21 hand verification
  of the 399 stale bare citations" below. The work package stays **open**: the
  1,629 unattributable bare citations were not re-derived.

  **Dated note, 2026-12-22 (third pass).** The residual 119 were resolved:
  102 citations re-formed to the explicit `file.rs:N` form and 17 sentences
  rewritten, one line for one line, over 11 documents, so no source or corpus
  line moved. The resolver now names **no** stale bare citation. See "The
  2026-12-22 resolution of the residual 119" below. The work package stays
  **open**: the manual bucket was not re-derived and the gate gap (D105) is
  unchanged.

  **Dated note, 2026-12-22 (follow-up).** The four `04-policy-and-scope.md`
  reads-table rows that the previous pass recorded as observed but not fixed
  were corrected — rows 83, 87, 90 and 91 — together with the two `eprintln!`
  sentences that repeated row 91's old number; 6 insertions and 6 deletions
  in one document. See "The 2026-12-22 correction of the four reads-table
  rows" below. The work package stays **open**: the manual bucket was not
  re-derived and the gate gap (D105) is unchanged.

### Stop conditions

- Do not rewrite a changelog entry to match a later release. The
  changelog records what each release did.
- Do not re-derive the per-platform census without the method in
  `AGENTS.md` §6 and the cross-compile check it names.
- Do not "correct" the published-release count in `architecture/overview.md`
  §10 backwards from the 0.2.15 value; the finding is history and is to be
  marked as such.

### Closure evidence required

The closure record for this plan must additionally cover D51 through D70 and
D72 through D85, the withdrawn D71 row, `scripts/check-published-counts.py`,
the re-derived counts, and the repair of every malformed range citation. A closure
record that claims a gate passed when it was not run is worse than no
record.

## The 2026-12-21 bare-citation measurement

Date: 2026-12-21. Baseline: `main` at `2c05778`, with the tree's comment
reduction applied and the corpus's 5,969 citations re-pointed by content.

D50 and WP-20 name this work: the corpus's bare `:N` citations are resolved by
no gate, and the 2026-10-25 pass re-derived their line numbers without
checking that the numbers still carry what the sentence claims. The 2026-12-21
pass re-derived every citation in the corpus by content, the bare ones
included. **It did not close WP-20**, and the reason is structural rather than
a failure of the method: a content-anchored re-point moves the code a
citation pointed at, so a citation that already pointed at unrelated code is
moved faithfully to the new home of that unrelated code.

### The method

The population is the corpus's bare citations. Three filters reduce it to the
ones a measurement can judge, and each filter is a stated exclusion rather
than a guess:

- **Paragraph scope.** A bare citation names the subject module of its deep
  dive (`AGENTS.md` §1 states the subject per deep dive). Where the paragraph
  also cites another file, that file may claim the bare number instead, so the
  subject-module reading is a guess and the citation is excluded.
- **Subject identification.** The identifier a citation is about is the nearest
  quoted identifier before it that no other citation has already claimed. A
  citation whose subject cannot be identified is excluded rather than counted
  against the corpus.
- **Criterion.** A citation is rot when its subject does not occur inside the
  cited range, and the cited range is not inside the block that subject
  defines — an attribute line above a definition belongs to it, so a pointer
  at the attribute is not rot.

### The result

- **958** bare citations were judged.
- **467** of them are rot under the criterion above.
- A hand-check of twelve of the 467 confirmed **7** as rot, found **2**
  correctly pointed with the measurement's subject attribution at fault, and
  left **3** unclear — the sentence names a function the citation may point at
  a use of.

The 467 is therefore an upper bound, and the hand-check puts the true figure
at between roughly 270 and 350 of the 958. The corpus's bare form cannot be
said to be reliable, and no part of this measurement substitutes for the hand
re-derivation WP-20 specifies.

### What this means for WP-20

WP-20 remains open. This section is its specification: the population is the
bare citations, the criterion is "the cited range carries what the sentence
names", and the measurement above is a first estimate of the work, not its
completion.


## The 2026-12-21 bare-citation re-derivation

Date: 2026-12-21. Baseline: `main` at `2c05778`, with the tree's comment
reduction applied. This section continues "The 2026-12-21 bare-citation
measurement" above; it records what was repaired, what was found not to need
repairing, and what is still open.

### What was re-pointed

The corpus's bare citations were re-derived in two passes.

- **A machine-decidable pass** re-pointed **152** citations and **re-formed
  11** — eleven citations moved from the bare `:N` form to the explicit
  `src/x.rs:N` form, all of them in `architecture/03-config-and-editor.md`.
  Every target was chosen by reading the source: a definition citation was
  pointed at the item's current block, and a use-site citation at the
  matching occurrence. No number was shifted arithmetically.
- **A hand pass over a stratified sample** re-pointed a further **29**
  citations in `architecture/07-workspace.md` and `architecture/09-cleanup.md`:
  fourteen of the sixteen `CargoRunner` test doubles in the `07-workspace`
  seam paragraph, the bounded stderr excerpt, and eight rows of the
  authorization table in `09-cleanup`. Every one of the twenty-nine was read
  in the source before it was written, and every target was re-read
  afterwards: 29 of 29 carry the item the sentence names.

### What the machine pass got wrong, and what that measures

A narrow filter was built over the residual — the citation's subject
attributed from its own clause, the subject's definition located, and a
target proposed only where the proposed line provably carries the subject.
It proposed **8** re-points. **Seven were wrong**, and the reason is
structural rather than a matter of care:

- A subject taken from the row rather than the clause attributes a row's
  second citation to the row's first item. `architecture/07-workspace.md`'s
  `ProcessOutput` row cites `:21-27` for the struct and `:195-203` for the
  stderr excerpt; the filter attributed both to `ProcessOutput`.
- A path subject reduced to its last segment matches every occurrence of
  that segment in the module. `directories::BaseDirs::new()` became `new`,
  and the occurrence list became every `new` in the file.
- A citation into another file is attributed to the deep dive's subject
  module. `architecture/11-progress.md` cites `:10` and `:132` in
  `tests/end_to_end.rs`; the filter attributed both to `src/progress.rs`.

Four citations the filter proposed to move were already correct, and the
hand pass left them alone. **A stale verdict is an invitation to look, not a
licence to write.** This is the same failure shape as the hand-check of
twelve recorded in the measurement above, measured again on a larger sample,
and it is why the residual was not repaired by machine.

### The residual

- The corpus carries **2,886** bare citations.
- After both passes, **858** are confirmed correct by the resolver, and a
  further set were confirmed correct by hand — including the three that
  resolve to `src/cli.rs` (`:681-697`, `:826-834`, `:836-844`), each of which
  lands exactly on the block it names.
- **2,028** remain unverified: **396** the resolver calls stale-use, **3**
  stale-block, and **1,629** it cannot attribute a subject to at all.

**WP-20 stays open.** The work package specifies that *every* bare citation
be re-derived by reading the source; 2,028 of 2,886 have not been. The
residual is a hand re-derivation, not a measurement, and no measurement
substitutes for it.

### What did not change

- **The gate gap stays open.** `scripts/check-doc-citations.py` still
  resolves only the `file.rs:N` form; no gate was added for the bare form,
  and D105 is unchanged by this pass.
- **The `file.rs:N` citations were not touched.** The manifest was
  regenerated against the repaired tree and the gate is green.
- **`src/` was not touched by this pass.** The tree's line counts are the
  counts the corpus publishes.

## The 2026-12-21 hand verification of the 399 stale bare citations

Date: 2026-12-21 (later in the same day). Baseline: the tree of "The
2026-12-21 bare-citation re-derivation" above, with its comment reduction
and its 181 re-points in place.

### The population and the method

The resolver named **399** bare citations as stale on that tree — **396**
stale-use and **3** stale-block. All 399 were adjudicated by hand:

- The 399 were split into seven batches (36, 59, 64, 56, 80, 80, 24) and every
  item was decided by reading the current source: the cited line, the item the
  sentence names, and where that item is now. Every item got a written
  proposal and **no worker edited the corpus**; the parent applied every edit.
- Before applying, the proposals were checked against the source lines they
  named, and the rows whose citation was duplicated on one line were reviewed
  one by one — `09-cleanup.md`'s `scope_blocked` row, the `RaceRunner` row,
  the `StagedCargo` fixtures, and the `PrivateBounded` checklist item.
- **34** items were "leave": read and found already correct. **5** were
  unresolved. **4** were left as found by the parent (below). **356** edits —
  347 re-points and 9 re-formings to the explicit `src/x.rs:N` form — were
  applied to **253 lines** in ten documents.

### What the resolver says after the pass

Re-running the same resolver over the edited corpus:

- the bare population is **2,877** — nine fewer than the 2,886 measured before,
  because the nine re-formed citations are no longer bare;
- **1,129** are confirmed correct (was **858**);
- **1,629** remain unattributable (the manual bucket, unchanged);
- **119** are still called stale — **117** stale-use and **2** stale-block,
  down from **396** and **3**.

### What the residual 119 is

- **34 are known-correct citations the resolver's subject heuristic does not
  accept.** Each was read in the source and left alone. The heuristic takes a
  citation's subject from the surrounding clause or table row and requires that
  the subject's name occur in the cited range; a citation to a field's guard, a
  loop or a comment does not carry its own name. Examples:
  `03-config-and-editor.md`'s `unignore` default row cites `:133-135`, the
  `require_absolute` loop over `c.scan.unignore`; `05-discovery.md`'s
  `home_dir()` sentence cites `:148`, the
  `home.map(|path| path.join(".rustup"))` line.
- **71 are re-points the resolver still flags** for the same reason: the cited
  range is the item's block, but the name is not literally inside it — e.g. the
  three `CleanReport` literal fields `discovered_manifests` (`:2368`),
  `resolved_workspaces` (`:2369`) and `units_considered` (`:2370`) are all
  attributed by the resolver to the row's last name `units_considered`, and the
  `GroupSkipReason::detail` block (`:1980-1990`) is attributed to
  `GroupSkipReason`. All 34 leaves and 50 of the 71 re-points were re-read
  against their cited lines after the edit; each names the item its sentence
  names.
- **5 are re-points whose new number coincides with another citation on the
  same line** — `05-discovery.md:69` (`:354` twice), `05-discovery.md:88`
  (`:28`), `08-traverse.md:513` (`:423`, `:476`) and `09-cleanup.md:64`
  (`:5647`) — so the resolver still sees text the sentence no longer names.
  Each of the five was read and carries the item.
- **5 are unresolved and left in the tree.**
  - Four at `08-traverse.md:515`: the row is a finding about a *fixed* defect
    — the pre-fix descend closure and entry classification, each reading the
    directory twice. The cited sites (`:592`, `:657-658`, `:485`, `:532`) no
    longer exist. Re-pointing them at today's descend closure and entry
    classification would make the finding describe code it never described, so
    the numbers are left as the historical sites they name.
  - One at `13-orchestration.md:1333`: the sentence counts the `use`
    statements inside `run_scan` at `:1449-1450` and `:1516`. The `StateLoad`
    import at `:1516` was removed — the path is fully qualified at `:1165`
    today — so the number has no referent. This needs a prose edit, not a
    re-point.
- **4 the parent left as found**, at `09-cleanup.md:1442`: the checklist
  sentence names "the five `PrivateBounded` gates (`:1053`, `:1187`,
  `:2194-2195`, `:2457`, `:3658`)". Only `:1053` maps to a `PrivateBounded`
  gate today — `:1519`, `if ownership != OutputOwnershipClass::PrivateBounded`
  in `admits` — and it was re-pointed. The other four were **not**
  re-pointed: `:1187` is the per-group gate before `authorization.admits`
  (`:1719`), but it is `cleanable_artifact_class`, which admits
  `PrivateBounded`, `Shared` and `ExternalUnproven`; `:2194-2195` is
  `provably_private` (`:3292-3293`), which its own doc comment calls a
  presentation hint, not a verdict; `:2457` is `unit_blocking_class`
  (`:3582`), a skip classification; and `:3658` is the `proof_ownership`
  initialiser (`:4626`). None is a gate ahead of a `covering_is_authorized_roots`
  call. Re-pointing them would make the sentence read true when it is not: it
  needs a prose rewrite.

### Stale sentences found but not rewritten

C036 is the home for a newly-found documentation defect; the pass re-points
citations and does not rewrite prose. One further sentence was found to be
inaccurate beyond its citation and is recorded here for a prose edit:

- `09-cleanup.md:961-963`: "The only two `runner` calls in the production
  module are at `:2249` and `:1871`". `:2249` was re-pointed to `:3163`, one
  of the three `runner.run*` calls inside the clean spawn. The module now has
  five production runner calls — the clean spawn's three arms at `:3161`,
  `:3163` and `:3165`, the proof-refresh meter's `self.runner.run` at
  `:4076`, and the `--version` query at `:5253` — so the count is wrong as
  well as the numbers. Its `:1871` and `:2020` were not in the stale
  population and were not touched.
- `09-cleanup.md:1442`: the "five `PrivateBounded` gates" sentence, above.

Both sentences were rewritten on 2026-12-22, and the "Test-only back edges"
paragraph with them; see "The 2026-12-22 resolution of the residual 119"
below.

### The manual bucket was not re-derived

The **1,629** bare citations the resolver cannot attribute were outside this
pass, which was specified as the 399 the resolver could name. A hand check of
17 of them while verifying `09-cleanup.md`'s `CleanReport` table and §9 found
**17 stale**: for example `:294` (the `mode` row) is the literal `true` today,
`:483` (the `failed` row) is `directories,`, `:1871` is
`runner: &dyn CleanupRunner,`, `:812-822` is the `ScopeBlock` struct and
impl rather than the `render()` header, and `:603-608` and `:733-749` are
`CleanupReasonCode::as_str` rather than the footer and out-of-scope line the
sentence names. WP-20 stays open for this population.

### What did not change

- **The gate gap stays open** (D105): the re-pointed values are bare numbers,
  and `scripts/check-doc-citations.py` still resolves only the `file.rs:N`
  form.
- **`src/` was not touched by this pass.** The line counts the corpus
  publishes are unchanged.

## The 2026-12-22 resolution of the residual 119

Date: 2026-12-22. Baseline: the tree of "The 2026-12-21 hand verification of
the 399 stale bare citations" above (`36d9132`).

### What was done

The resolver named **119** bare citations as stale — 117 stale-use and 2
stale-block. All 119 are resolved: **102 re-forms** to the explicit
`file.rs:N` form and **17 prose rewrites**, over 11 architecture documents,
**108 insertions and 108 deletions** — one line for one line, so every other
citation in the corpus keeps its line.

- **The 102 re-forms** replace the bare `:N` with `module.rs:N` read off the
  current source (the previous pass's convention, `cleanup.rs:1399`). The file
  and line were re-derived for each; where the old number was not the site:
  `08-traverse.md:513` (`:396` → `traverse.rs:423`, `:474` → `traverse.rs:476`),
  `11-progress.md:406` (`:32-55` → `in_memory.rs:32-55`) and `:701`
  (`tests/end_to_end.rs:10`, `tests/end_to_end.rs:132`), `07-workspace.md:618`
  (`:1403-1404` → `workspace.rs:1404`: the doc comment of `contains`; line 1403
  is a dead-code marker), and `08-traverse.md:130` (`:447` → `traverse.rs:445`
  beside the flagged `:546`).
- **The 17 rewrites** are the citations whose sentence was false beyond the
  number. Each was rewritten against the source, one line for one line:
  - `04-policy-and-scope.md:78` — `fs::symlink_metadata` for symlink identity
    is `traverse.rs:74`, `:81` (inside `path_is_symlink`), reached through
    `root_is_symlink` (`policy.rs:233`); the row had the `home` parameter at
    `policy.rs:230` and the call at `:262`. `:89` — `fs::canonicalize` is
    `traverse.rs:51`, `:131`, `:147`, reached through `canonical_or_raw`
    (`policy.rs:585`) and `resolve_as_far_as_possible` (`policy.rs:830`).
  - `05-discovery.md:69` — the function is `discovery.rs:351-355`, its third
    parameter `attribution` is `discovery.rs:354`. `:88` — `Filters::new` is
    `discovery.rs:23`, the bad-glob error `discovery.rs:28`, the `GlobSet`
    build error `discovery.rs:32`; the row had the signature on the first
    error and the two errors on each other. `:155` — `managed_tool_prunes` is
    computed by `managed_rust_prunes` (`policy.rs:839-843`), not the test
    asserts at old `policy.rs:867-871`. `:207` — the doubled backtick after
    the `descend` range is repaired.
  - `08-traverse.md:515` — `NestedRepoMarkers::probe` (`traverse.rs:281-292`)
    memoises **both** answers in a `HashMap<PathBuf, bool>`
    (`traverse.rs:278-293`), created per walk at `traverse.rs:689`, `:775` and
    `:858`; the memo is bounded by the directories probed, not by the number
    of nested repositories; `contains_vcs_marker` (`traverse.rs:265-273`)
    reads each directory once, shared through `is_excluded`
    (`traverse.rs:739-747`) and `is_excluded_multi` (`traverse.rs:815-839`).
  - `09-cleanup.md:61-70` — the "Test-only back edges" paragraph: the
    `#[cfg(test)]` module begins at `cleanup.rs:5463`, not `:4023`, and only
    it reaches `crate::cli::clean_mode` (`:5962`, `:5967`, `:5971`, `:5975`),
    `crate::output::cleanup` (`:7460`, `:7623`), `crate::domain::OutputRootKind`
    (`:5647`) and `crate::progress::TestObserver` (`:10707`). `domain`,
    `policy` and `progress` are **production** dependencies, not test-only:
    `crate::policy::AutomaticOmission` (`:1895`),
    `crate::policy::recheck_admission_premise` (`:2775`, `:3093`) and
    `crate::progress::NoopObserver` (`:1800`).
  - `09-cleanup.md:652` — `push_skipped_cleanup_result` (`:2533-2553`), not a
    "skipped closure".
  - `09-cleanup.md:961-969` — the runner-call sentence: the clean spawn's
    three arms are `:3161`, `:3163`, `:3165` inside
    `CleanMode::CargoPreview | CleanMode::Execute` (`:3083`); `proof` is bound
    at `:2477` and passed by value to `cleanup_dispatch_phase` (`:2502-2504`);
    the other production calls are the proof-refresh meter (`:4076`, `:4090`)
    and the selector-gated `--version` query (`:5253`); `ExecutionProof`'s doc
    comment is `:3870-3874`, gate 1 is `:4855`.
  - `09-cleanup.md:1438-1444` — checklist items 2 and 3:
    `covering_is_authorized_roots` (`:1450-1458`) delegates to
    `AuthorizationContext::admits`, which rejects a non-cleanable class
    (`:1516`), admits a non-`PrivateBounded` class (`:1519`), and only then
    resolves the roots (`:1522`) and checks them (`:1524-1541`);
    `unit_block_reason_roots_with` checks the class (`:1719`) before
    `authorization.admits` (`:1729`).
  - `13-orchestration.md:1333` — the `use` statements in `run_scan` are
    `main.rs:1661-1662`; the `StateLoad` path is fully qualified at
    `main.rs:1165`, so the `:1516` citation is dropped.

### What the resolver says after the pass

- the bare population is **2,730** (was **2,877**);
- **1,114** are confirmed correct (was **1,129**);
- **1,616** remain unattributable — the manual bucket (was **1,629**);
- **0** are called stale (was **119** — 117 stale-use and 2 stale-block).

The gate: the manifest was regenerated (**2,426** cited blocks across 19
files; 144 added, 2 removed), and `scripts/check-doc-citations.py` reports
**17 document(s) clean**.

### Verification

Run on the edited tree: `cargo fmt --all -- --check`, `cargo clippy
--all-targets --all-features -- -D warnings`, `cargo test --all-targets
--all-features` (726 tests: 627 lib, 12 binary, 2 xtask, 81 CLI-contract, 4
end-to-end), the six Python checkers with their `--self-test`, `cargo run
--features dev-tools --bin generate-docs -- --check` (13 artifacts), the MSRV
lane (`cargo +1.89 check` and `test --locked --all-targets`),
`scripts/check-release-contract.py` and `packaging/tests/test_installers.py
--self-test` — all pass.

### Observed while rewriting, not fixed

- `04-policy-and-scope.md`'s reads table had four stale rows in the
  manual bucket: row 83 (`Path::is_dir` seeds, `policy.rs:627-635`; the seed
  filter is `policy.rs:690`), row 87 (`/usr/local`, `policy.rs:742`; the check
  is `policy.rs:719`), row 90 (`effective_rustup_home`, `policy.rs:890-891`;
  the call is `policy.rs:840`) and row 91 (the `eprintln!`, `policy.rs:701`;
  the call is `policy.rs:678`). All four were corrected on 2026-12-22, with
  the two `eprintln!` sentences beside the table; see "The 2026-12-22
  correction of the four reads-table rows" below.
- The manual bucket (**1,616**) was not re-derived; WP-20 stays **open** for
  it.

### What did not change in this pass

- **The gate gap stays open** (D105): the re-formed values are explicit
  `file.rs:N`, which the gate can see, but a remaining bare `:N` is still not
  a citation to `scripts/check-doc-citations.py`.
- **`src/` was not touched.** The line counts the corpus publishes are
  unchanged.

## The 2026-12-22 correction of the four reads-table rows

Date: 2026-12-22. Baseline: `2b39d01`.

The four rows the previous pass recorded at the end of "Observed while
rewriting, not fixed" were corrected, one line for one line, in
`architecture/04-policy-and-scope.md`: **6 insertions and 6 deletions** over
one document, so no source or corpus line moved.

| Row | Cited before | Cited now | The line it names |
|---|---|---|---|
| 83 | `policy.rs:627-635` | `policy.rs:690` | `.filter(|p| p.is_dir())` in `routine_roots_from_state` |
| 87 | `policy.rs:742` | `policy.rs:719` | the macOS `/usr/local` probe in `global_discovery_policy` |
| 90 | `policy.rs:890-891` | `policy.rs:840` | `discovery::effective_rustup_home()` in `managed_rust_prunes` |
| 91 | `policy.rs:701` | `policy.rs:678` | the single `eprintln!` in `routine_roots` |

The stale `policy.rs:701` was also repeated by the two `eprintln!` sentences
beside the table — the sentence under the table (`04-policy-and-scope.md:94`)
and the sentence about the Routine diagnostic (`:162`) — and both were
corrected to `policy.rs:678` with row 91.

### Observed while correcting, not fixed

- `04-policy-and-scope.md:405` cites `policy.rs:715-735` for the non-`Loaded`
  `StateLoad` warning that keeps the seeds; that range is now
  `global_discovery_policy` and `compose_global_policy`, while the `StateLoad`
  match is `policy.rs:692-711` and the seeds are `policy.rs:688-691`.
- `04-policy-and-scope.md:521` and `:523` cite `policy.rs:627-635` for the
  `UnprovenRoot` construction and its default detail; that range is now the
  doc comment of `routine_cleanup_candidates`, the construction is
  `policy.rs:603-610` and the default detail `policy.rs:605-609`.
- `04-policy-and-scope.md:671` cites `policy.rs:701` for the maintainability
  test; `automatic_root_is_maintainable` is at `policy.rs:700`.
- `04-policy-and-scope.md:400` cites `policy.rs:701-705` for a block whose
  first line is `automatic_root_is_maintainable` (`policy.rs:700`); the full
  predicate is `policy.rs:700-705`.
- `04-policy-and-scope.md:162` and `:689` cited `discovery.rs:386-393`
  for the "no Routine roots are available" diagnostic; the push is
  `discovery.rs:394-400` and its condition is `discovery.rs:393`. Both
  were corrected on 2026-12-22, with the quoted message at `:690`; see
  "The 2026-12-22 correction of the `discovery.rs` diagnostic span"
  below.

### Verification

Run on the edited tree:

- `cargo fmt --all -- --check` — clean.
- `cargo clippy --all-targets --all-features -- -D warnings` — clean; the
  pre-existing `package.homepage` redundant warning only.
- `cargo test --all-targets --all-features` — 726 tests: 627 lib, 12 binary,
  2 xtask, 81 CLI-contract, 4 end-to-end; 0 failed.
- the six Python checkers with their `--self-test` — clean: fixture
  portability (40 fixtures), doc citations (17 documents), selector
  qualification (9 profile + 2 package releases), source comments, proof
  reason codes, published counts.
- `cargo run --quiet --features dev-tools --bin generate-docs -- --check` —
  13 artifacts match the clap model.
- the MSRV lane (`cargo +1.89 check` and `test --locked --all-targets`),
  `scripts/check-release-contract.py` (5 contracted targets, 11 release
  assets, wrappers aligned) and `packaging/tests/test_installers.py
  --self-test` — pass.
- the manifest was regenerated after the edit: **2,426** cited blocks across
  19 files, 2 added and 2 removed; `scripts/check-doc-citations.py` reports
  **17 document(s) clean**.

## The 2026-12-22 correction of the `discovery.rs` diagnostic span

Date: 2026-12-22. Baseline: `ef3b0e7`.

The `discovery.rs:386-393` span recorded as observed above at
`04-policy-and-scope.md:162` (and repeated at `:689`) was corrected to
`discovery.rs:394-400`, and the message quoted at `:690`, which still named
the hidden `scan --full` alias, was corrected to `scan` in the same edit —
**3 insertions and 3 deletions** over one document, so no source or corpus
line moved.

| Line | Cited before | Cited now | The code it names |
|---|---|---|---|
| 162 | `discovery.rs:386-393` | `discovery.rs:394-400` | the `diagnostics.push(ScanDiagnostic { ... })` block in `discover_manifests_with_attribution` |
| 689 | `discovery.rs:386-393` | `discovery.rs:394-400` | the same block, quoted in the numbered item |
| 690 | the `scan --full` wording | the `scan` wording | the message at `discovery.rs:398` |

The condition is `discovery.rs:393`:
`if roots.is_empty() && matches!(policy.scope, ScanScope::Routine(_)) {`

`04-policy-and-scope.md:94`'s `policy.rs:678` was re-read and left as is:
it is the single `eprintln!` in `src/policy.rs`, and every production
`fs::` call in that file is a read (`policy.rs:33`, `:249`, `:274`,
`:410`, `:471`, `:643`); the writes are test-only, after `#[cfg(test)]` at
`policy.rs:845`.

### Observed while correcting, not fixed

- `architecture/overview.md:850` (finding 23) and `:871` (finding 56) still
  cite `src/discovery.rs:386-393`; that range is now the `rustup_prunes`
  tail and the walk's initial initializers, while the "no Routine roots are
  available" diagnostic block is `discovery.rs:394-400`.

### Verification

Run on the edited tree:

- `cargo fmt --all -- --check` — clean.
- `cargo clippy --all-targets --all-features -- -D warnings` — clean; the
  pre-existing `package.homepage` redundant warning only.
- `cargo test --all-targets --all-features` — 726 tests: 627 lib, 12 binary,
  2 xtask, 81 CLI-contract, 4 end-to-end; 0 failed.
- the six Python checkers with their `--self-test` — clean: fixture
  portability (40 fixtures), doc citations (17 documents), selector
  qualification (9 profile + 2 package releases), source comments, proof
  reason codes, published counts.
- `cargo run --quiet --features dev-tools --bin generate-docs -- --check` —
  13 artifacts match the clap model.
- the MSRV lane (`cargo +1.89 check` and `test --locked --all-targets`; the
  test run covers 627 lib, 12 binary, 81 CLI-contract and 4 end-to-end
  tests, since `--all-features` is not passed there),
  `scripts/check-release-contract.py` (5 contracted targets, 11 release
  assets, wrappers aligned) and `packaging/tests/test_installers.py
  --self-test` — pass.
- the manifest was regenerated after the edit: **2,427** cited blocks across
  19 files, 1 added and 1 removed; `scripts/check-doc-citations.py` reports
  **17 document(s) clean**.
