# Orchestration — argument dispatch and the two pipelines

> Component deep dive · part of the [architecture overview](overview.md)
> **Status:** re-derived against `src/main.rs` at 3150 lines. The substantive
> changes since the previous revision of this file are: **ADR 007** made the
> proof boundary the *selected scope*, so an out-of-boundary unprovable is
> reported and never blocks; **M014** added the CWD-anchored default and the
> `-i` selection surface; **M017** removed the island machinery this document's
> predecessor still described; **ADR 003** made bare `cargo cleanme` a Routine
> *execute* cleanup and `--dry-run` the zero-spawn preview; **M020** added the
> global `--verbose` flag and reshaped the human output surface around it;
> **M018** made the Full cleanup's proof boundary the *learned root*; **M019**
> made the root the cleanup front door; **C059** routed stdout and stderr
> through the `output` helpers and exposed resolver-level usage errors as
> `op=usage` in log mode; **C060** escaped the unproven-root note details in
> this file; and **C064** discloses unusable discovery state on `--full`, reports
> a successful bounded-scan replacement, adopts reclassified roots after the
> guarded retry, and emits late omission diagnostics. Changed citations were
> re-read against the source.

`src/main.rs`, 3150 lines, 20 inline tests. The only module that reaches every
other one, and the only place the two pipelines are stitched together.

## 1. Responsibility

`main.rs` owns argv parsing and the exit-code contract (`:12-38`), collaborator
wiring, the reconciliation branch deciding whether persisted state is rewritten
(`:1953-2120`), and the choice of output surface. It owns **no domain logic**:
scope to `policy::resolve` (`:1773-1779`, `:1211-1217`, `:1263-1269`), classification to
`policy::classify_cleanup_roots` (`:922`, `:1247`, `:1277`, `:1460`, `:1468`), authorization
and mode semantics to `cleanup::clean_with_roots_policy_selector_guarded`
(`:899-910`), and traversal completeness to
`ManifestDiscovery::coverage_complete` (`:1811-1815`), whose one value feeds both the
state reconciliation (`:1884`) and the exit status (`:2048`, `:2227-2229`).

**It declares five types.** `RunOptions` (`:81-87`) is the process-wide quadruple
`no_progress` / `stats` / `format` / `verbose`, built once in `run` (`:88-121`) and
passed to both report-producing operations. `ResolvedCleanup` (`:339-370`) carries the
resolved roots, the machine scope label, the discovery-state generation, the
remembered omissions, a typed whole-scope block, the **unproven learned roots**
(M018, `:352-358`), the coverage-verification elapsed time, and the `automatic`
flag that decides whether a fatal `InvalidRoot` may be reclassified rather than
propagated. `SelectionOutcome` (`:785-793`) is the two-way result of the `-i`
step. `EmitReport` (`:1823-1826`) is the two-valued scan-report switch; `run` currently
passes `Yes` on the read-only scan path (`:106`), and Full cleanup does not
invoke an internal scan. `ScanOutcome` (`:1836-1838`) carries only the process
exit code. All exist to make
the "one resolved intent per invocation" property structural: because
`Cli::invocation` collapses every cleanup spelling into one `CleanupRequest`
(`src/cli.rs:449-504`), there is exactly one place where mode, scope, and
policy are bound, and one place that emits the report.

**It has twenty inline tests**, not none: `grep -cE '#\[cfg(test)\]|#\[test\]'
src/main.rs` → `21`, which is the twenty `#[test]` functions plus the one
`#[cfg(test)]` module attribute (see §10).

Its top `use` block is twelve lines (`:1-12`) and names `output`
(`stderr_line`, `stdout_line`, `write_stdout`), `cli` (with `CleanupRequest`,
`CleanupScope`, `Cli`, `ConfigCommand`, `Invocation`, `OutputFormat`,
`ScanIntent`), `config` (with `ConfigPathResolver`), `domain` (`ScanScope`),
`error` (`AppError`), `traverse::canonical_or_raw`, and
`std::collections::BTreeMap`. Two function-scoped imports live inside
`run_scan` — `use cargo_cleanme::{domain, progress};` (`:1847`) and
`use std::time::SystemTime;` (`:1848`) — and everything else is named at the
point of use (`cargo_cleanme::update::update` `:170`,
`cargo_cleanme::workspace::SystemCargoRunner` `:1938`,
`cargo_cleanme::progress::IndicatifRenderer` `:1285`). Consequence: renaming a
library function breaks this file at many scattered sites, and there is no
single list of what it depends on. Modules reached: `cli`, `config`, `error`,
`domain`, `discovery`, `workspace`, `discovery_state`, `cleanup`, `update`,
`editor`, `interactive`, `progress`, `report`, `output`, plus `serde_json`
(`:145`, `:152`, `:1622`, `:2193`, `:2578`) and `directories` (`:1362`,
`:2001`, `:2078`).

**Twenty-five free functions, three structs and two enums**, all private:

| Item | Lines | Role |
|---|---:|---|
| `main` | `:13-39` | parse, dispatch, fatal rendering, `process::exit` |
| `operation_name` | `:55-66` | `Invocation` → stable `op=` token for the log fatal line |
| `error_code` | `:70-78` | `AppError` → stable `reason=` code |
| `run` | `:88-121` | config path, `RunOptions`, five-arm dispatch |
| `run_update` | `:169-237` | plan, JSON / dry-run four-liner / one-line success |
| `run_config` | `:239-328` | `path`, `show`, `edit` + three post-edit checks |
| `run_cleanup` | `:459-569` | the cleanup pipeline (§5) |
| `resolve_candidate_selection` | `:814-873` | the `-i` step and the anchor resolution (§5) |
| `interactive_outcome` | `:880-893` | the `-i` session's three endings, folded into the exit code |
| `run_engine_guarded` | `:906-983` | admission→validation race defence (C028, §5) |
| `resolve_cleanup_roots` | `:1299-1401` | scope → admitted roots + label + generation (§5) |
| `working_directory_scope_paths` | `:1410-1417` | the two operator roots ADR 009 adds to the Routine scope |
| `working_directory_entries` | `:1425-1432` | the operator roots as discovery candidates |
| `working_directory_is_unreached` | `:1454-1461` | whether the Routine scope already reaches the operator's directory |
| `roots_are_related` | `:1464-1468` | canonical-or-raw containment test for the ADR 009 join |
| `admit_automatic` | `:1525-1601` | provenance admission before collapse (C028, §5) |
| `emit_cleanup` | `:1607-1661` | five-branch format dispatch for a cleanup report |
| `human_options` | `:1668-1677` | `RunOptions` + roots → the human render options (M020) |
| `human_cleanup_roots` | `:1683-1689` | the roots a cleanup report may spell paths relative to (M020) |
| `human_scan_roots` | `:1692-1707` | the roots a scan report may spell paths relative to (M020) |
| `absolutize_for_display` | `:1722-1725` | absolutises a root the scope kept as the operator spelled it (M020) |
| `report_has_nothing_to_report` | `:1735-1743` | whether a cleanup report has any row, disclosure, block, diagnostic, or failure to show (C067 adds `unproven_roots`) |
| `collapse_roots` | `:1745-1754` | canonicalize, sort, dedupe, nest-collapse (§6) |
| `scope_label` | `:1807-1813` | `ScanScope` → JSON `scope` string |
| `run_scan` | `:1840-2337` | the scan pipeline (§4, §7) |
| `RunOptions` | `:81-87` | process-wide output options |
| `ResolvedCleanup` | `:339-370` | admitted roots + label + generation + block |
| `SelectionOutcome` | `:785-793` | `-i` outcome: chosen, cancelled, or nothing to clean |
| `EmitReport` | `:1823-1826` | whether a scan writes its report to stdout |
| `ScanOutcome` | `:1836-1838` | process exit code only |

The two log helpers — `operation_name` and `error_code` — are new in M012B and
exist only to serve `main`'s fatal path. They are why `invocation` is captured
before the move into `run` (`:73`), and `format` after it (`:69`). Neither helper
is reachable from any other function.

## 2. Entry and exit

```rust
fn main() {                                                   // :12-38
    let cli = Cli::parse_normalized();                        // :16
    let invocation = cli.invocation();                        // :18  (captured pre-move)
    let format = cli.format;
    match run(cli) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            if format == OutputFormat::Log {
                eprintln!("{}", output::log::fatal(operation_name(&invocation),
                                                     error_code(&e)));   // :28-31
            } else {
                eprintln!("cargo-cleanme: {e}");                          // :33
            }
            std::process::exit(2)
        }
    }
}
```

**`main` now parses argv itself** (`:12`), and `run` receives an already-parsed
`Cli`. This is M012B's consequence, not a style choice: a fatal error can only be
rendered format-aware if the format is known before the operation runs, and a
`try_parse` buried inside `run` could not tell "clap rejected this" from "the
filesystem is broken". The price is two values captured purely for the failure
path — `invocation` at `:18`, before the move into `run`, and `format` at `:69`.

`Err(e)` prints one line on **stderr** and exits **2**; every `AppError` variant
(`src/error.rs:3-16`) exits 2. A command can also return `Ok(1)`. **Exit 1 means
"ran, and something failed"; exit 2 means "could not run."** The only `Ok(1)`
producers: `:273` (editor failed), `:1241` (automatic-scope block), `:609-613`
(cleanup partial failure or scope block), `:1922-1928` (scan Full incomplete).

| Code | Meaning | Produced by |
|---:|---|---|
| 0 | Success | `:1967-1971`; Update `:150`, `:181`, `:217`; Config `:293`; empty-roots cleanup `:467`; cleanup `:562-566` when `failed == 0 && scope_blocked.is_none()` |
| 1 | Ran, partially failed | editor failure `:273`; automatic-scope block `:1231-1233`; cleanup `:609-613`; scan `:1960-1966` |
| 2 | Could not run | any `AppError` via `main` `:12`; clap usage errors (clap's own path) |
| 0 (clap) | `--help` / `--version` | clap, not this file |

| Command | Codes | Decided at |
|---|---|---|
| bare `cargo-cleanme` / `clean` / `clean --known` | 0, 1, 2 | `:44-48` |
| `scan ROOT` / `scan` (bare) | 0, 1, 2 | `:2333-2335` |
| `clean ROOT …` | 0, 1, 2 | `:609-613` |
| `clean --full …` | 0, **2**, 1, 2 | `:1072-1086` then `:609-613` |
| `config path` / `show` | 0, 2 | `main.rs:259` |
| `config edit` | 0, 1, 2 | `:265-301` |
| `update [--dry-run]` | 0, 2 | `:102-228` |
| any (clap usage error) | 0 (help/version), 2 | clap |

**The `clean` row has no "no root source" case any more.** Before M012A, `clean`
with no `ROOT`, no `--known` and no `--full` was a usage error
(`AppError::Config("clean requires ROOT, --known, or --full")`). It is now the
maintenance scope — the same intent as bare invocation — so there is no user-facing
way to reach that 2.

**`clean --full` moved a failure from 1 to 2.** A Full scan that does not fully
complete now raises `AppError::Config` from
`policy::full_cleanup_roots` (`src/policy.rs:572-578`) → exit 2, instead of
returning the scan's own code silently. The old behaviour handed the caller a
bare code with no indication that *no cleanup ran*; the new one says so. The
trade-off is real: "incomplete cleanup scope" now splits across two codes
depending on whether the incompleteness was detected during scan (2) or during
unit execution (1). Both are fail-closed.

`update` can never return 1. A benign no-op — `UpdateError::AlreadyCurrent`
or `UpdateError::NewerThanPublished` — is reported in prose and exits **0**
(`:151`, `:182`), so schedulers do not alert on "already up to date", matching
`docs/TROUBLESHOOTING.md` calling that state success. Every other
`UpdateError` still converts via `From<UpdateError> for AppError`
(`src/update.rs:365`) to `AppError::Provenance` or `AppError::Update`,
both exit 2. Before M012B the benign variants shared that exit-2 path, which is
what the previous revision of this file recorded as a defect.

### Clap's errors bypass `AppError` entirely

`Cli::parse_normalized()` (`:16`) = `Self::parse_from(normalize_cargo_argv(args_os))`
(`src/cli.rs:364-368`), and unlike `try_parse_from` it **cannot return `Err`**:
on a parse error clap prints its message plus usage and calls its own
`process::exit`. So for a bad flag, unknown subcommand, violated
`conflicts_with`, or a missing `scan` scope selector, the `AppError` branch at
`:22-36` is never reached, no `cargo-cleanme: ` prefix is printed, and the exit
code is **2** (clap 4.5's `Error::exit`; `Cargo.toml:51` pins `clap = "4.5"`).
`--help`/`--version` exit **0**.

**Definitive:** `cargo cleanme clean /x --dry-run --cargo-preview` shows a clap
usage error and exit 2 — indistinguishable by status from a fatal `AppError`. A
script must match the message prefix to separate "you mistyped" from "the
filesystem is broken". This is now *harder* to write than before, because the log
fatal line is also one bare stderr line with no `cargo-cleanme:` prefix: a
log-mode consumer distinguishing the two must check for `status=error`.

## 3. Command dispatch

`run` matches on **`Invocation`**, not on `Option<Command>` (`:44-59`):

```rust
match cli.invocation() {
    Invocation::Update { dry_run } => run_update(dry_run, options.format),
    Invocation::Config(command)    => run_config(command, &path, options.format),
    Invocation::Scan(intent)       => run_scan(intent, &path, options, EmitReport::Yes,
                                              ReconciliationMode::IncompleteDiscard)
                                         .map(|outcome| outcome.code),
    Invocation::Cleanup(request)   => run_cleanup(request, &path, options),
    Invocation::UsageError(message) => Err(AppError::Config(message)),
}
```

**The dispatch table moved into `cli.rs`.** `Cli::invocation()`
(`src/cli.rs:375-462`) is now the single place that turns parsed argv into a
resolved intent, and `main` no longer inspects `command` at all — it does not even
read the field, apart from lifting the three globals at `:72-77`. This is M012A's
structural change and it is the right one: it makes "what did the user ask for" a
pure function of argv, testable without a subprocess, and it removes the
`None`-falls-through-to-scan fallthrough that used to live here.

**`Invocation` now has five variants** (`src/cli.rs:407-423`). The fifth,
`UsageError(String)`, exists because the compiler cannot see clap's invariants
and because cross-level conflicts clap accepts (for example `--full clean
--known`) are rejected by `Cli::cleanup_request`. Its alternatives were wrong:
defaulting to Full would silently run the machine-wide reconciliation the flag
exists to gate, and panicking would exit 101, outside the 0/1/2 contract.
`run` maps it to `AppError::Config` → exit 2, and `operation_name` maps it to
`op=usage`, which is therefore observable in log mode (with `reason=config`).

Ordering consequence: **the config path is still resolved for every command,
including `update`** (`:47` runs before the match), so if the platform config
directory is unavailable (`src/config.rs:84-86`) then even `update` and `config
path` fail with exit 2 before reaching their arms.

### What `invocation` resolves

| Input | `Invocation` | Source |
|---|---|---|
| no subcommand | `Cleanup(Maintenance, Execute)` | `src/cli.rs:469-487` |
| `cargo cleanme ROOT` | `Cleanup(Root(root), …)` | `src/cli.rs:472-473` |
| `cargo cleanme --full` | `Cleanup(Full, …)` | `src/cli.rs:470-471` |
| `scan ROOT` | `Scan(Explicit(root))` | `src/cli.rs:461-468` |
| `scan` (bare) | `Scan(Full)` | `src/cli.rs:461-468` |
| `scan --known` / `scan --all` / `scan --full` | clap usage error → exit 2 | `src/cli.rs:240-251` |
| `config path/show/edit` | `Config(*)` | `src/cli.rs:408-412` |
| `update [--dry-run]` | `Update { dry_run }` | `src/cli.rs:416-423` |
| `clean …` (hidden alias) | `Cleanup(<scope>, <mode>, <overrides>)` | `src/cli.rs:442-460` |

Five of those rows are worth calling out:

- **`None` is a cleanup.** A bare `cargo-cleanme` becomes
  `CleanupScope::Maintenance` with `CleanMode::Execute`, i.e. a Routine
  maintenance run that will actually delete eligible artifacts. It is *not* a
  read-only scan. The root `command` doc string says so in prose
  (`src/cli.rs:101-119`) and the enum comment names the intent
  (`src/cli.rs:233-256`).
- **The root is the cleanup front door (M019).** `cargo cleanme ROOT` is a
  bounded cleanup of `ROOT`, and `cargo cleanme --full` is the Full cleanup
  (`src/cli.rs:87-100`). The `clean` subcommand survives as a **hidden alias**
  (`src/cli.rs:160-204`) and both spellings reach the same `CleanupRequest`
  through `cleanup_request` (`src/cli.rs:517-607`). `cargo cleanme .` is
  now a bounded cleanup of `.`, not a usage error.
- **`clean` with no scope selector is the same thing.**
  `src/cli.rs:584-588` maps a selector-free invocation to `CleanupScope::Maintenance`,
  and `src/cli.rs:1676-1695` asserts that `["cargo-cleanme", "clean"]` and
  `["cargo-cleanme"]` produce identical `invocation()` values. This is why
  `main.rs` needs no "no root source" error branch (§2).
- **A cleanup flag handed to a non-cleanup subcommand is a usage error
  (M019).** `reject_cleanup_flags_for` (`src/cli.rs:620-666`) rejects `--full`,
  ROOT, and the seven policy overrides on `scan`, `config` and `update` before
  those arms run. A discarded flag would look exactly like a honoured one.
- **A bare `scan` is no longer a thing.** M014 made the scope selector
  mandatory: `scan` requires exactly one of ROOT / `--known` / `--all`,
  expressed as a required `ArgGroup` (`src/cli.rs:242-246`) so that the requiredness
  and the mutual exclusion cannot drift apart. The machine-wide Full
  reconciliation is now `scan --all`, one explicit flag away, rather than the
  zero-argument default it was. `scan --full` survives as a hidden alias
  (`src/cli.rs:153-154`).

Mode resolution is a free function rather than inline matching
(`src/cli.rs:430-442`): `dry_run || dryrun_legacy` → `Simulate`, else
`cargo_preview` → `CargoPreview`, else `Execute`. **Execute is the default.** The
hidden compatibility aliases (`--dryrun`, `--yes`) are folded into the same two
canonical modes; `--yes` is deliberately never bound (`src/cli.rs:424-427`),
since Execute is now reachable without it and binding it would print nothing
useful.

**`Update`** (`run_update`, `:169-237`) — `update::update(dry_run)?` then, per
format, the JSON stream (`:210-215`), the log line (`:215-224`), the human
dry-run four-liner (`:225-232`), or the one-line success (`:233-235`); `Ok(0)` at
`:236`. The two benign-error arms, `AlreadyCurrent` (`:178-192`) and
`NewerThanPublished` (`:193-207`), share the hand-built JSON document
(`update_nothing_to_do_json`, `src/main.rs:145-167`) and the log helper
(`update_nothing_to_do_log_line`, `src/main.rs:130-137`), and return `Ok(0)` at
`:191` and `:206`. `--format` **is** honoured on every arm, log mode included.

**`Config`** (`run_config`, `:239-328`), three arms. **`Path`** (`main.rs:259-265`)
prints the path and never loads, creates, or validates the file, so it works
when the file is absent or corrupt — it needs only the *path* to be derivable.
**`Show`** (`:266-273`) is `config::show(&config::load_or_create(path)?)?` and
therefore **creates** the file if missing (`src/config.rs:381-398`) — a write
side effect. **`Edit`** (`:274-325`) does `config::ensure_exists` (create-if-absent
*without* requiring current contents to parse, `src/config.rs:401-408`), resolves
`$VISUAL`/`$EDITOR` (`src/editor.rs:7-8`), spawns, then three checks.
`$VISUAL`/`$EDITOR` (`src/editor.rs:7-8`), spawns, then three checks.

**`--format json` is now rejected for every `Config` arm** (`:240-244`):
`config` has no JSON envelope, and emitting a raw path or TOML text on a
`--format json` stdout would break the one-JSON-document automation contract,
so the combination exits 2 with a message that names it. `--format log` **is**
honoured (`:236-239`): the three arms print `output::log::config("path" | "show" |
"edit")` (`:261`, `:269`, `:321`) and the path or TOML text is withheld, because
a path in a retained history pane is exactly what that format refuses.

**The three post-edit checks.** (1) *Non-zero editor exit* (`:285-305`) prints
`cargo-cleanme: editor exited with {status}; config was not reverted: {path}` to
stderr and returns **`Ok(1)`** — the editor's own status is reported in prose and
**never** propagated as our exit code, because the exit contract is 0/1/2 and an
arbitrary editor status is not one of them; pinned by
`tests/cli_contract.rs:1526`. (2) *File deleted* (`:308-315`): `load` treats an
absent file as "all defaults" (`src/config.rs:130-132`), so a deleted config would
silently reset every policy → `Err(AppError::Config(…))` → exit 2. (3) *File
modified into an invalid state* (`:314-319`): `config::load` re-wrapped as
`AppError::Config("edited config {path} is invalid: {e}")`; pinned by
`tests/cli_contract.rs:1526`, which also asserts the bad content is left in
place (the message says "was not reverted"). Checks 2 and 3 exit 2; check 1
exits 1. `Ok(0)` at `:327` is reached only for `Path`, `Show`, and a successful
`Edit`.

**Bare invocation is Execute, and that is a standing decision.** Nothing in
`main.rs` gates it: there is no confirmation prompt, and `--dry-run` is opt-in.
The safety property that makes this acceptable is not in this file at all — it is
that every candidate must independently prove exclusive ownership before deletion
and that deletion is always `cargo clean` (§5). But the *default* is worth naming
plainly: a user who types `cargo cleanme` in a project directory gets bytes
deleted, not a report. If that is ever contentious it is a one-line change at
`src/cli.rs:330-336`, and `main.rs` would not need to move.

**The `about` text is the user-facing statement of that default.** `src/cli.rs:109-127`
describes the bare invocation and the scan correctly: bare `scan` is the
read-only machine reconciliation, `scan ROOT` bounds that walk, and the root is
the cleanup front door (`src/cli.rs:123-126`). The root manpage renders from
that same `long_about`, so the help output and the manpage cannot drift apart.
The comment at `src/main.rs:1853-1855` states the same rule: the Full intent
ignores a configured `scan.root`.

## 4. The scan pipeline

`run_scan` — `src/main.rs:1840-2337`, **five** parameters: `intent: ScanIntent`,
`config_path`, `options: RunOptions`, `emit_report: EmitReport`, and — since M018 —
`reconciliation_mode: ReconciliationMode`. It returns `ScanOutcome`
(`:1836-1838`), containing only the process exit code; the reconciled
generation is not returned to the caller (§7). In order:

1. `scan_start` (`:1751`, the recency reference), `wall_start` (`:1752`, behind
   `--stats`), and `config::load_or_create(config_path)?` (`:1753`) — may create
   the file.
2. `intent` → `(root, full)` (`:1757-1770`). Rootless Full is `(None, true)` and
   *never* consults a configured `scan.root`; `scan ROOT` is `(Some(root), false)`
   with the root folded lexically through `cli::absolutize_root` (`:1767`).
3. `policy::resolve(domain::ScanRequest { cli_root: root, full }, &c.scan)?`
   (`:1773-1779`); `recency` bound at `:1780`.
4. `IndicatifRenderer::new(!show, options.verbose)` (`:1786`) where `show` =
   `format == Human` **and** `should_show_progress(no_progress)` (`:1784-1785`);
   `observer.phase(Discovery)` (`:1790`).
5. `discovery::discover_manifests_with_attribution(&policy, observer, stats)`
   (`:1798-1803`); a discovery error clears the bars before escaping
   (`:1804-1807`), otherwise the drop would finish them into retained lines.
   `full_traversal_complete` is derived at `:1811-1815`, and
   `counters.discovery_nanos += elapsed` saturating at `:1817-1819`.
6. `uncertainty` extracted by filtering `PermissionDenied | Metadata |
   Vanished` (`:1820-1832`); `manifests_found` set (`:1835`).
7. `observer.phase(Resolution)` (`:1837`) and
   `workspace::resolve_workspaces(…)` with `SystemCargoRunner` (`:1840-1846`),
   mutating `counters` and `diagnostics`; `counters.resolution_nanos` is
   accumulated at `:1847-1853` and reported in `--stats`.
8. State reconciliation (`:1854-2014`) — §7.
9. `build_groups(&workspaces)` (`:2021`), `phase(Analysis)` (`:2022`),
   `units_total(Analysis, groups.len())` (`:2023`).
10. `clock_cutoff` via `checked_sub(recency)` (`:2025-2030`); a clock-overflow
    error clears the bars before escaping (`:2030`), like the discovery error in
    step 5.
11. `analyze_groups(&workspaces, groups, scan_start, clock_cutoff, recency, …)`
     (`:2037-2046`), mutating `counters` and `diagnostics`.
12. `full_incomplete` (`:2048`); `domain::ScanReport` built (`main.rs:2156-2174`),
    carrying `visited_entries` through.
13. `phase(Reporting)` (`:2070`), `finish_and_clear()` (`:2071`), deferred state
    notices (`:2075-2081`), **output always
    emitted** (`:2083-2102`), then diagnostics to stderr (`:2106-2198`) and
    `--stats` to stderr (`:2202-2219`).

Cargo locate/metadata failures remain one diagnostic per manifest in the report
and JSON. Human stderr groups identical bounded Cargo causes, shows at most three
sanitized representative paths per cause and at most eight causes; the exact
unresolved participant ledger and counters are not compressed. Other human
diagnostics retain their own ten-item display cap. This is presentation only and
does not alter scan coverage or cleanup eligibility.

**That fan-out is now the verbose surface.** The one-line count
(`:2106-2110`) prints on every non-log run, but the detail behind it — the
grouped Cargo causes, the example paths, the non-Cargo lines — is gated on
`options.verbose` (`:2114`) and is debugging information, not a result. The
count line's wording did not change.

**Step 2 deserves the emphasis.** Before M012A a rootless `scan` resolved through
`policy::resolve` with `full: false`, which meant a configured `scan.root` could
silently narrow the canonical reconciliation command — and, because reconciliation
is the only thing that expires learned roots, could *forget* roots outside that
one root. Configuration must not be able to do that to the one operation whose
job is to decide what the whole machine looks like. A bounded `scan ROOT` is
where a configured root still wins as an Explicit override
(`src/policy.rs:30-42`), and the requirement is spelled out at
`src/main.rs:1853-1855`.

**Step 6, in detail.** `uncertainty` (`:1820-1832`) filters
`PermissionDenied | Metadata | Vanished`, then `.filter_map(|d| d.path.clone())`.
It reads `discovered.diagnostics`, the **pre-resolution** vector — *not* the
`diagnostics` vec `resolve_workspaces` goes on to mutate at `:1840-1846`, so a
permission/metadata diagnostic raised during `cargo metadata` resolution cannot
reach `uncertainty` and cannot protect a learned root. And `filter_map`
silently drops matching diagnostics carrying no path, so `uncertainty` is
path-addressed only.

**The filter is a `matches!` over three of the seven `DiagnosticCategory`
variants, with no `_` arm** (`main.rs:1922-1929`). That is a live hazard: adding a
fourth "something might be wrong here" category to
`src/domain.rs:68-81` compiles cleanly and is *silently* excluded from
`uncertainty`, so a newly-uncertain path would not protect a learned root and
the exclusion would read as deliberate. `OutOfScope` is correctly excluded — ADR
007 requires an out-of-boundary unprovable to be reported and never to block,
and `uncertainty` is exactly the "retain intersecting old roots" input.

**Step 10.** `checked_sub` returns `None` if the clock is earlier than
`1970-01-01 + recency_seconds`, killing the scan with exit 2 and a
*config-flavoured* message. `config::load` already range-checks
`recency_seconds` (`src/config.rs:133-140`), so only a mis-set clock causes this.
The same condition is handled non-fatally in `now_seconds()`
(`src/discovery_state.rs:592-597`, `unwrap_or_default()` → 0) — one root cause,
two policies. `tests/end_to_end.rs` uses the *unchecked* subtraction, so the
production guard is untested at the integration level.

### Report emission is an explicit parameter, not a side effect

`run_scan` takes `emit_report: EmitReport` (`src/main.rs:1840-2337`, passed at
`:106`). The `Invocation::Scan` dispatch passes `EmitReport::Yes` (`:102-109`).
Maintenance and Full cleanup dispatch to `run_cleanup` (`:110-115`), not
`run_scan`; Full cleanup loads learned roots in `resolve_full_from_learned`
(`:1129`) rather than running a Full scan.

`EmitReport::No` remains a possible parameter value and suppresses only report
rendering if `run_scan` is called with it. Diagnostics (`:2106-2198`) and
`--stats` (`:2202-2219`) still reach stderr, and reconciliation still runs
before report rendering. No current cleanup call site passes `EmitReport::No`,
so Full cleanup has no intervening scan report to suppress.

**The double-document failure was a historical cleanup path.** M012A removed the
old `emit_output: bool` and `clean --full` emitted an intervening scan report
before the cleanup report. The regression was caught during the M012B
documentation pass, not by a test, because **no test runs `clean --full` at any
format** (§10). The lesson remains useful, but the current dispatch no longer
runs `run_scan` from cleanup; `EmitReport::No` has no current cleanup call site.

**The type is asserted, but only at the source-text level.**
`tests/cli_contract.rs:3554` (`scan_emits_exactly_one_json_document`) proves the
one-document property for a scan and then reads `src/main.rs` as text and
asserts that the source still contains `"enum EmitReport"`
(`tests/cli_contract.rs:3584-3586`). The test's own doc comment
(`tests/cli_contract.rs:3531-3552`) records that a `clean --full` case is not
in the bounded suite. This is a *name* check, not a *behaviour* check: it does
not prove `clean --full` output, and no current cleanup path uses the enum. See
§10 and §11 item 18.

## 5. The cleanup pipeline

`run_cleanup` — `src/main.rs:459-569`. It no longer branches on a `Clean` command
variant; every cleanup spelling arrives as a `CleanupRequest` whose `scope`,
`mode`, `selection` and `interactive` flag were resolved by `Cli::invocation`
(`src/cli.rs:449-504`).

**Discovery filters are chosen once from the resolved scope** (`main.rs:473-484`):
automatic Routine/Full scopes pass `DiscoveryFilters::Active` carrying the
configured `scan.ignore`/`scan.unignore`, while explicit roots and a configured
`scan.root` pass `DiscoveryFilters::Bypassed`. The same value drives the
interactive listing and the engine through the `_with_filters` entry points, so
they see one universe (C065 D13).

**Mode** is taken straight from the request (`:336`). There is no mode-selection
logic left in this file — no `yes`/`dryrun` matching, no `let _ = dry_run;`
discard, and no defaulting. That entire hazard is gone because the parse-time
resolution is the only place that decides. `CleanMode` itself is
`Execute | Simulate | CargoPreview` with **no `Default` impl**
(`src/cleanup.rs:28-39`): the mode must be chosen, and every spelling that reaches
here chose one.

**The one surviving semantic hazard** is upstream, in the flag names. `--dry-run`
is now *simulation* (the project's own full ownership-proof pass, no `cargo clean`
spawned — `src/cleanup.rs:31-33`) and Cargo's own preview is `--cargo-preview`
(`src/cleanup.rs:34-37`). The flags are two hyphens apart in meaning and one word
apart in spelling. clap makes them pairwise exclusive
(`src/cli.rs:150-155`) and the source comments are explicit
(`src/cli.rs:148-155`), but a user typing the wrong one still gets a different
operation, not an error. `--dryrun` and `--yes` survive as hidden aliases
(`src/cli.rs:204`) that map onto `Simulate` and the (now default) `Execute`
respectively.

**Root selection** is `resolve_cleanup_roots` (`:1257-1359`), matching on
`CleanupScope` — three arms, and *no error arm*, because M012A deleted the
`"clean requires ROOT, --known, or --full"` case. Since C028 every arm
classifies before collapsing, and automatic arms remember omissions and
convert uncertainty into a block rather than a fatal error:

| Scope | Behaviour | Label |
|---|---|---|
| `Root(p)` (`src/main.rs:1307-1317`) | `cli::absolutize_root(p)` classified `Explicit`; any defect is fatal | `"explicit"` |
| `Full` (`src/main.rs:1318`) | resolve from the **persisted** learned roots (`resolve_full_from_learned`, `src/main.rs:1185-1262`), verify each root's coverage (`verify_learned_roots`, `main.rs:1265`), then ask `policy::full_cleanup_roots` for a verdict (`src/main.rs:1259-1260`) | `"full"` |
| `Maintenance` (`src/main.rs:1323-1399`) | configured `scan.root` takes the strict explicit path; otherwise raw Routine candidates (`policy::routine_cleanup_candidates`) classified `Automatic` after one state load | `"routine"` or `"explicit"` |

### The Full branch and the coverage boundary (M018)

The `Full` arm (`src/main.rs:1318`) is one line; the work it used to do inline is now
`resolve_full_from_learned` (`src/main.rs:1185-1262`), which does four things in order:

1. **Read the persisted learned state** (`src/main.rs:1189-1192`).
   `full_reconciliation_prior(&loaded)` returns the prior generation and
   whether the stored state had to be replaced; roots whose directory is gone
   are dropped (`src/main.rs:1220-1235`), so the in-memory state names only the roots
   that still exist.
2. **Verify each learned root's coverage** (`src/main.rs:1256`). The verification pass
   (`verify_learned_roots`, `src/main.rs:1265`) measures **every** learned root as its
   own walk root — there is no platform walk whose completion could prove a
   root by definition, and no "only when the platform walk was incomplete"
   condition any more.
3. **Ask the gate for a verdict** (`src/main.rs:1259-1260`):
   `policy::full_cleanup_roots(1, Some(state), Some(coverage.as_slice()))` —
   the coverage slice is the third argument M018 added.
4. **Turn the verdict into a scope** (`resolve_full_verdict`, `src/main.rs:1153-1171`).

`resolve_full_verdict` is where the ADR 006 constraint is honoured, and it is
worth reading closely. **Every** learned root — proven or not — is admitted as
a cleanup **root** (`src/main.rs:1140-1145`). Withholding an unproven root would narrow the
*discovery* universe: the other claimant of a shared output would never be
seen, and those bytes would be promoted from `Shared` to `PrivateBounded`. The
unproven root's workspaces are removed from the *candidate* set by the
selection (`cleanup.rs`'s `CleanupSelection::ExcludeRoots`), never from the
discovery set.

**The fail-closed condition is about the proof, not the admitted roots.** If
the gate proved *no* root at all while there were roots to judge, the
operation proves nothing, and exiting 0 with zero rows would be the M012A
silent no-op. `zero_proven_block` (`src/main.rs:1095-1113`) builds the standard unproven-ownership scope block, and `resolved.blocked` is set from it (`src/main.rs:1168`).

**The exit code says the boundary was incomplete** (`src/main.rs:1119-1136`):
`cleanup_exit_code` returns 1 when any root was unproven, even when every
root that *could* be proven was cleaned successfully. An unattended script
must not read a partial Full cleanup as a complete one.

**The unproven roots are disclosed, not hidden** (`src/main.rs:652-660`): one stderr line per root, naming the root and the reason, in every format except `log` — which carries only bounded `key=value` lines and no paths.

Two details in the `Maintenance` arm are worth more than their line count.
First, **a configured `scan.root` keeps the strict Explicit path** and the
no-configured-root path skips `policy::resolve`: with a configured root the
arm calls `policy::resolve` and matches the resulting `ScanScope::Explicit`
(`main.rs:1324-1354`), while any other variant — `Global`, unreachable here —
is refused with `AppError::Config("maintenance scope resolved to a global scan,
which is unreachable; refusing to treat it as an empty cleanup scope")`
(`main.rs:1335-1341`). Without a configured root the arm skips the discarded
resolution (`main.rs:1356-1371`), loads discovery state once, builds the raw
Routine candidates with `routine_cleanup_candidates` (`main.rs:1371-1380`),
prints its warning once (`main.rs:1381-1386`), and admits them through
`admit_automatic`. Discarding the configured root produced a bare maintenance
run that reported a successful Explicit no-op it never performed; treating
`Global` as "nothing to do" would fail open on a scope that covers the whole
machine. Both are the right call.

Second, **classification precedes collapse** (`admit_automatic`,
`main.rs:1525-1601`): admitted paths only are collapsed (`main.rs:1589`),
omissions are remembered for the late pre-spawn recheck, and
symlink/unreadable automatic roots become a whole-scope `ScopeBlock` carried
on `ResolvedCleanup.blocked` (`main.rs:1557-1587`). A stale learned path
therefore can no longer reach the engine's strict validation and abort the run
— the C028 defect.

**The working directory joins the Routine scope (ADR 009).** The
`Maintenance` arm contributes the operator's position to the scope
(`main.rs:1387-1398`): `working_directory_entries` (`main.rs:1425-1432`) turns
the two roots `workspace::working_directory_scope_roots` names — the enclosing
workspace and the directory itself — into candidates carrying
`RootProvenance::Operator`. `admit_automatic` classifies the Routine candidates
**first**, then asks `working_directory_is_unreached` (`main.rs:1454-1461`)
whether the Routine scope already reaches the operator's directory, and only
then classifies the operator's candidates and *extends* the admitted set
(`main.rs:1544-1553`).

Two rules make that safe, and they are the whole of ADR 009.

- **The universe may only ever grow.** The operator's roots are added, never
  substituted for the Routine roots. A wider universe can only reclassify
  `private` bytes as `shared`: adding participants reveals co-owners, never
  hides them. Narrowing the scope would do the reverse and promote shared
  bytes to private, the hazard in ADR 006. The
  mutation that replaced the routine roots with the operator's was caught by
  the test suite, which is why that mutation is one of the seven recorded in
  the C040 closure.
- **The working directory joins only when the Routine scope does not already
  reach it.** Two cases are excluded, for the same reason — the bounded
  machine-wide sweep must stay bounded. The working directory may not be
  *inside* a routine root (the routine scope already discovers it), and it may
  not *contain* one (that would widen a bounded sweep of the known roots into
  a sweep of everything under the operator's directory). The second case is
  not a taste: measured on the operator's machine, an unconditional join
  turned a bare run from the home directory into a 65-second sweep of 264,183
  directories that ended **blocked** on 1,357 unresolvable manifests in
  `~/.local/share/Trash`. `clean ROOT` is the spelling for that wider sweep,
  and it has always carried the same hazard.

The comparison is canonical-or-raw on both sides (`roots_are_related`,
`:1422-1431`), so a symlinked prefix (macOS `/var` vs `/private/var`) can neither
make two unrelated roots look related nor make related ones look unrelated.
The decision is made against the **admitted** routine roots, so a root the
maintainability rule refuses — an agent worktree, say — does not count as the
Routine scope reaching the operator's directory.

`clean ROOT` and `clean --full` are untouched: an explicit root keeps its own
scope, and the JSON `scope` label stays `"routine"`. The read-only `scan ROOT`
path walks only its explicit root and joins no operator root (`main.rs:1856-1879`).

**Admission→validation race** (`run_engine_guarded`, `:906-983`): a fatal
`InvalidRoot` over an *automatic* scope (`:935`) triggers one fresh
reclassification of the current roots (`:936`). Only when that yields no block
and the offender is now among the omitted paths (`:938-943`) does
`adopt_reclassified_roots` replace the admitted roots, prune operator provenance
that no longer remains, and refresh omitted and omission-diagnostic lists
(`:1051-1064`) before retrying from scratch over the adopted roots with a rebuilt
admission premise (`:944-962`). If no roots remain admitted, the empty report
uses the adopted diagnostic count (`:945-954`). Any other outcome becomes a
typed `IncompleteDiscovery` block (`:970-978`). Every other error — and every
error at all over an explicit scope — propagates unchanged (`:981`). C065 D12
makes the mapping total through `map_retry_result` (`:985-1042`): a retry
`InvalidRoot` is wrapped once as a typed `IncompleteDiscovery`, while config
errors, success and all other errors pass through; tests at `:2932` and `:2965`.

**Omission diagnostics** are printed to stderr for every format except log
(`:498-499`, helper `:664-668`): policy groups them by typed omission reason and
includes a count plus at most three sanitized example paths
(`src/policy.rs:168-211`); log mode carries only the count in its one line. Only
the reasons the operator can act on are reported: a root omitted because it sits
at a known-transient origin is omitted *by design* — the tool would never have
cleaned it — so it is not a diagnostic and does not reach the operator (C038). A
durable root that has vanished, and a root that is no longer a directory, are
reported. The full omission list remains available to the late pre-spawn premise
recheck, and summarization does not mutate learned state, so a stale hint may be
reconsidered on a later Routine invocation. If the guarded retry reclassifies
roots and adds omission diagnostics, those not in the initially emitted snapshot
are printed after the renderer is cleared (`:558-567`), outside log mode, so a
newly omitted root never disappears silently. A blocked automatic scope reports
without traversing anything (`:678-704`, `Ok(1)`); an empty admitted set is the
successful no-op (`:705-723`, `Ok(0)`).

**Policy** (`:346-356`): `min_reclaimable_bytes` and `min_inactive_seconds`
override cleanly (`Option`-on-scalar, so "unset" is distinguishable from "set
to 0"). `include`/`exclude` are different — `Vec<String>`, and clap cannot
distinguish "no `--include`" from "zero values", so **an empty CLI list falls
back to the configured list** (`:329-338`). Consequence: **`--include`/`--exclude`
cannot clear a configured list.** A user with `[cleanup.policy] exclude = ["**/target"]`
who wants a one-off unfiltered run has no flag for it. Defensible — the empty
list almost always means "I did not mention it", and treating it as "clear"
would be worse in the common case — but undocumented in `--help` and silently
surprising when it bites. A `clear-include` flag pair would fix it without
changing the default. Deliberate choice, not a defect.

**Selector** (`:340-349`): `profile.map(…).or_else(|| package.map(…))` looks
like silent-precedence, but **it is unreachable**. clap already enforces mutual
exclusion: `src/cli.rs:143` gives `profile` `conflicts_with = "package"` and
`src/cli.rs:145-151` gives `package` `conflicts_with = "profile"`; `src/cli.rs:1827-1838` asserts
the combined forms are `Err`. The `.or_else` is defensive dead code, and a user
supplying both gets a clap usage error and exit 2 — correct, by a different
mechanism than the expression suggests.

**Empty-roots short circuit** (`:677-705`). If the admitted set is empty and no
block was raised, the pipeline stops before any Cargo invocation. The `CleanReport` literal
(`:448-469`) names **every field explicitly** — M012A removed the
`..Default::default()` spread, so a new `CleanReport` field is now a compile error
here rather than a silent default. That is a real robustness gain and it is why
the aggregate is still readable: `results`, `diagnostics`, `failed`, `mode`,
`counters`, `scope_blocked`, `unresolved_ownership`, `out_of_scope_unresolved`,
`selected_roots`, `discovered_manifests`, `resolved_workspaces`,
`units_considered`, `effective_policy`, `selector`. Note `selected_roots:
Vec::new()` even though `resolved.roots` is empty by construction — consistent,
not contradictory.

`emit_cleanup` is called with a fixed `empty_note` and **`Ok(0)` at
`:24-27`** — "nothing to do" is success.

### The `-i` selection step

`resolve_candidate_selection` (`:785-843`) is new in M014 and is the only place
in `main.rs` that turns a *declared* selection into a *resolved* one.

Without `-i` it is trivial: `request.selection.resolved()?` (`:615`). The
`CleanupSelection` enum (`src/cleanup.rs:56-87`) has four variants — `All`,
`WorkingDirectory` (an **unresolved** anchor on the process working directory),
`Ancestry(PathBuf)`, and `Roots(Vec<PathBuf>)` — and `resolved()`
(`src/cleanup.rs:101`) turns `WorkingDirectory` into `Ancestry`, failing closed
if the working directory cannot be read. `All` selects everything;
`WorkingDirectory` selects nothing until resolved (`src/cleanup.rs:66-72`), so a
caller that forgets to resolve it cleans nothing rather than everything. This
split exists because `cli.rs` resolves argv but must not perform IO.

**Which spellings get the anchor.** `src/cli.rs:393` binds
`CleanupSelection::WorkingDirectory` to the two maintenance spellings (bare
invocation and `clean --known`), whose Routine scope spans the machine, and
`CleanupSelection::All` to `clean ROOT` and `clean --full`, which already bound
their own scope. `src/cli.rs:1458-1494` asserts exactly that split.

**With `-i`**, three refusals happen *before* anything is spawned, in this
order: the machine formats first (`:678-684` — `--format json` and `--format log`
are automation contracts and cannot carry a terminal session), then the terminal
precondition (`:687-696`), then the listing itself (`:660-667`). The ordering is
deliberate and stated in the source: the listing is a full read-only resolution
that spawns `cargo metadata` across every resolved root, and spending the
operator's time and a process spawn on a run that was never going to happen is
worse than an early refusal.

The listing goes through the *same*
`cleanup::list_cleanup_candidates` pipeline the engine uses
(`src/cleanup.rs:3519`), so the offered rows are the engine's own units. A
blocked listing is refused outright (`:696-705`) — offering rows from an
unproven universe would be the ADR 006 shape in a new costume. The session
result maps to `SelectionOutcome::Chosen(Roots(..))`, `Cancelled`, or
`NothingToClean` (`:850-864`). A cancellation is a deliberate operator
decision, not a failure: it prints a plain sentence to stderr and returns
`Ok(0)` (`:531-538`). A scope that proved no cleanup unit is a plain negative
result, not a refusal: it prints `Nothing to clean.` on stdout and returns
`Ok(0)` (`:539-547`).

**The selection is a post-classification filter.** `resolve_cleanup_roots` and
the engine's own `build_groups` still see the full Routine universe, so output
shared with a workspace outside the anchor stays `Shared`. Narrowing root
selection *before* classification would be the ADR 006 defect.

### Reporting

**Reporting** (`:566-608`): `show` requires `format == Human` **and** a capable
terminal (`:549-550`) — so progress is disabled for both JSON *and* log mode,
which is what log mode wants; `wall_start` at `:520`; the engine call is
`:518-530`; `renderer.finish_and_clear()` at `:531` clears transient UI
**before** the report, matching the scan ordering. It runs on the **failure**
path too: the result is bound to `cleanup` and `finish_and_clear()` is called
before the `?` (`:560-561`), because `BarState::drop` *finishes* a bar rather
than clearing it, and a `?` that returned first left a retained bar line above
the `cargo-cleanme: …` message.

**That ordering is an open coverage gap, and it is recorded as one.** C023
established it — `renderer.finish_and_clear()` runs before the fallible cleanup
call — but the ordering lives in `main.rs`, which has zero tests, and it is
unreachable from `src/progress.rs`: reverting it leaves every test green,
because the bar only draws on an attended terminal and the failing-cleanup
contract test passes `--no-progress`. Pinning it needs a pty harness and a new
dev-dependency. See
`plans/closure/distribution-release-update/c023-status.md` §11.4.

The state-generation `stdout_line` (`main.rs:744-753`) is gated on **both**
`format == Human` **and** `options.verbose` (`main.rs:744-746`), so it cannot
corrupt JSON *or* a log line — and since M020 it does not print on the default
human surface either. Which state generation the cleanup used is debugging
information, not a result; it belongs to the verbose surface.

`emit_cleanup` (`main.rs:1607-1661`) is the cleanup's format dispatch, and it has **two**
human shapes (`main.rs:1643-1658`): the verbose one prints the `combined roots …`
preamble (`main.rs:1647-1655`) and then the report, the quiet one prints the report
alone (`main.rs:1657`). The JSON and log branches are untouched by `--verbose`.

**Exit code** (`main.rs:1119-1136`): `1` if `report.failed > 0 || report.scope_blocked.is_some() || !unproven.is_empty() || held`.
`failed > 0` means at least one `CleanOutcome::Failed`, counted in
`CleanReport::render` — the verbose shape's `failed` counter
(`src/cleanup.rs:1300-1302`) and the quiet tally's (`src/cleanup.rs:1178`),
which renders it as a "N failed" note on the tally line
(`src/cleanup.rs:1194-1196`).
`scope_blocked.is_some()` means the scan boundary itself was refused and no work
was attempted; the block is a typed `ScopeBlock` (`src/cleanup.rs:837-842`) whose
`message` is what renders (`src/cleanup.rs:1040-1041`). Pinned by
`json_scope_block_is_emitted_with_nonzero_exit_status` (`tests/cli_contract.rs:1084`,
`Some(1)` at `:1155`, `scope_blocked == true` at `:1157`).

**`--stats`** (`main.rs:755-774`) goes to **stderr** via `stderr_line`, consistent with
`src/cli.rs:136-138`, and prints four counter strings plus mode and elapsed:
`stats_line()` (`main.rs:762`), `timings_line()` (`main.rs:763`), `proof_stats_line()` (`main.rs:764`),
`proof_timings_line()` (`main.rs:765`). The two `proof_*` lines are the point of the
comment at `main.rs:757-758` — "C003 §7.6: cleanup `--stats` must account for the
final ownership-universe proof work, not only the initial scan". The scan's
`--stats` (`main.rs:2308-2325`) has no proof counters, correctly: a scan performs no
proof. So the cleanup line is a superset and the C003 requirement is satisfied
at this call site rather than inside `cleanup.rs`.

**`--stats` is not disabled in log mode.** This is an explicit override, and it is
the only stderr output log mode does not suppress (progress and the diagnostic
fan-out both are). An unattended `--format log --stats` run therefore writes its
line to stdout and the detailed counters to stderr — which is correct, because
`--stats` is opt-in and its documented stream is stderr regardless of format.

### ADR 007 — the proof boundary is the selected scope

The two properties that changed the shape of this pipeline are worth stating
separately, because they are what a reader comparing this file with an older
copy will be looking for.

**The boundary is the selection, not the machine.** An unprovable participant
*inside* the selected scope blocks the run; one *outside* it is reported and
never blocks. The `CleanReport` carries the two apart in two distinct fields
(`src/cleanup.rs:686-699`): `scope_blocked` / `unresolved_ownership` for the
boundary-relevant case, and `out_of_scope_unresolved` for the count of
manifests that did not resolve outside it. The human report renders the latter
as one bounded line (`src/cleanup.rs:601-605`) so that "boundary clean" cannot
read as "system clean".

**`main.rs` participates in the reporting, not the blocking.** The four
synthesized `CleanReport` literals in this file — the blocked scope
(`:448-485`), the empty-roots no-op (`:444-459`), and the two
`run_engine_guarded` fallbacks (`:877-955`, `:877-955`) — all set
`out_of_scope_unresolved: 0` (`:426-428`, `:450-452`, `:766-784`, `:823`). In the first two
that is *true*: no traversal happened, so nothing was observed out of scope. In
the `run_engine_guarded` fallbacks it is an **unmeasured** zero: the engine ran
and returned `Err`, so its report — and any out-of-scope count it carried — was
discarded. The JSON envelope does not carry the field at all
(`src/output.rs:49-68`); a JSON consumer sees out-of-scope poison only as
`out_of_scope`-category diagnostics (`src/output.rs:147`). See §11 for what this
does and does not claim.

## 6. Root resolution and collapse

`collapse_roots` sits at **`src/main.rs:1745-1754`**, called from
`admit_automatic` — after provenance admission, never before it. Its position
is the C028 fix: classification must see the raw identities, because
canonicalizing first would resolve a symlinked root into its target and admit
a real directory where a block belongs
(`policy::routine_cleanup_candidates`, `src/policy.rs:635`).

```rust
// collapse_roots — src/main.rs:1745-1754
let mut roots: Vec<_> = roots
    .into_iter()
    .map(|p| std::fs::canonicalize(&p).unwrap_or(p)).collect();   // :1437-1439
roots.sort();                                                    // :1440
roots.dedup();                                                   // :1441
let mut collapsed: Vec<std::path::PathBuf> = Vec::new();          // :1442
for path in roots {
    if !collapsed.iter().any(|parent| path.starts_with(parent)) {  // :1443-1445
        collapsed.push(path);
    }
}
collapsed
```

**Canonicalization is best-effort.** `unwrap_or(p)` (`:1439`) means a
non-existent or unresolvable path passes through **unchanged** — but since
C028 such a path never reaches this function through the automatic scopes:
proven-absent roots were already omitted and uncertain ones already blocked,
so only admitted real directories (plus strict explicit roots) arrive here.
The absolute-root invariant the cleanup boundary depends on is established
*earlier*, by `absolutize_root` (`src/cli.rs:951-960`), and only for the
explicit-`ROOT` source. For the other two sources the roots were admitted as
real directories by classification (`src/policy.rs:268-270`), so in practice they
resolve; the engine's own strict validation (`src/cleanup.rs:4196`) plus
the admission→validation race defence (`run_engine_guarded`, `:877-955`)
cover the residual window.

**The engine re-collapses, fail-closed.** `cleanup.rs` has its *own*
`collapse_roots` (`src/cleanup.rs:4216-4227`), and it is the strict one: a
canonicalize failure is an `InvalidRoot`, not a passthrough. So the permissive
`unwrap_or` in `main.rs` is not the last word — the engine re-derives the
canonical set and refuses to continue if a root stopped resolving between
admission and the collapse.

**The sort is load-bearing, not cosmetic.** `PathBuf` ordering is component-wise
and a parent always sorts before its children (`/a/b` < `/a/b/c`). The
containment filter at `:17` only works because of that: a child is tested only
after its parent has been visited and accepted. Remove the `sort()` and the same
input in reverse order keeps *both* `/a` and `/a/b` — collapse silently stops
collapsing. `collapse_learned_roots` argues the same case about its own sort
(`src/discovery_state.rs:371-374`: "*A parent sorts before its children, so every
possible parent has been seen when its child is reached*"), so the codebase is
internally consistent.
`Path::starts_with` is component-wise, not string-prefix (`/a/bc` does not
`starts_with` `/a/b`), which makes this correct rather than merely plausible.

**Safety property:** after collapse, no accepted root contains another, so
overlapping roots cannot produce overlapping deletion candidates — a single
physical `target/` cannot be reachable through two surviving roots, so it cannot
be counted twice, cleaned twice, or have its ownership universe computed against
two boundaries.
**Do the three sources mix badly?** In practice no: `absolutize_root` yields a
lexically absolute path, admitted automatic roots were proven real directories
by classification before collapse, and the engine re-validates plus rechecks
the admission premise. The residual case in the old text — a learned root that
has since become a symlink — is now a whole-scope block at admission time, not
an uncollapsed overlap.

**Untested at orchestration level.** `collapse_roots` is private to a file with
no inline tests, and no integration test can call it directly. The
nest-collapse property is covered indirectly through the admitted-root
assertions in the C028 CLI contract tests
(`tests/cli_contract.rs:4065-4474`); the admission-before-collapse ordering
itself is pinned by
`cleanup_candidates_preserve_symlinked_seed_identity_for_admission`
(`src/policy.rs:1365`).

## 7. State reconciliation

`src/main.rs:1953-2120` — the only genuinely intricate block, and where a
reviewer should spend the most time.

```rust
let loaded_state = discovery_state::load_default();            // :1840
if full { … } else if let Some(root) = &scoped_learn_root { … }  // :1846, :1957
```

There is no `state_reconciled` flag. It was removed when the failed-publish
exit-code escalation was fixed; see "A failed publish no longer changes the
exit code" below. Publication and reconciliation notices do not affect the
exit status; traversal completeness still determines whether a Full scan
returns 1 (`:2212-2215`). The `Reconciliation::Publish(next)` value remains
local to this block (`:1892-1950`): `ScanOutcome` carries only `code`
(`:1721-1723`), and no generation is handed to the caller. Full cleanup
resolves from persisted learned roots and verifies their coverage separately
(`resolve_full_from_learned`, `:1119`).

**Prior selection.** `full_reconciliation_prior` returns
`Option<(DiscoveryState, bool)>` (`src/discovery_state.rs:54-61`): `Loaded(s)` →
`Some((s.clone(), false))`; `Missing` → `Some((default, false))`;
`RecoverableInvalid(_)` → `Some((default, true))` where the `bool` is
`replacing_invalid`; `UnsupportedNewer` and `Unavailable` → `None`. The `None`
case is the important safety choice: **state written by a newer binary, or
simply unreadable, is never overwritten.** In the Full-scan branch, the `else`
at `:2064-2068` queues a `{message}; Full state reconciliation was skipped`
notice (fanned out to stderr after the progress clear), where `message` is
`loaded_state.diagnostic()` with a generic fallback. A successful Full publish
after `RecoverableInvalid` queues "replaced unusable discovery state after
successful Full reconciliation" (`:2016-2019`). A bounded `scan ROOT` queues its
replacement notice only after `publish` succeeds (`:2102-2109`), and when the
prior is unusable for a reason that cannot be replaced it queues
`{message}; bounded scan could not update learned roots` (`:2115-2118`). The
`--full` cleanup path publishes nothing: when the prior is unusable it names the
diagnostic and says "Full cleanup has no learned roots to use" (`:1190-1198`,
`:1213-1218`), without claiming a replacement.

**The join** (`:1600-1609`) maps canonicalized member manifest → workspace root;
**observations** (`:1610-1612`) apply the same canonicalize-or-raw rule to each
discovered manifest, so the join succeeds whenever both sides are
canonicalizable. `cargo metadata` reports absolute real paths and discovery
manifests come from the walk, so both canonicalize to the same bytes in
practice. When they do not, the failure is a **safe degradation, not a wrong
answer**: the record falls back to `manifest.parent()`
(`src/discovery_state.rs:264`) and is marked
`ResolutionStatus::ManifestObservedUnresolved` — a *broader* root, not a
narrower one. Note that such a record does **not** seed a learned root: only a
Cargo-resolved workspace does (`src/discovery_state.rs:278-280`), so an
unresolved manifest is inventory, never a cleanup candidate.

**`complete`** (`:1870`) is true unless some diagnostic is `PlatformRoot` +
`Error`. Since M018 it does not gate everything by itself: it selects the
**reconciliation mode** (`:1876-1880`). A complete traversal is always
`ReconciliationMode::Complete`; an incomplete one takes the mode the *caller*
passed in — and the only caller of `run_scan` is the read-only `scan`
invocation (`src/main.rs:107`), which passes `IncompleteDiscard`.
`IncompleteDiscard` makes `reconcile_full` return `NoPublication("Full
traversal was incomplete")` before touching anything
(`src/discovery_state.rs:238-240`). `IncompleteRetain`
(`src/discovery_state.rs:224`) is the mode that **retains** every prior
learned root and expires nothing (`src/discovery_state.rs:244`, `:248`), but
nothing selects it from `main.rs` any more: the Full *cleanup* does not run a
scan of its own — it resolves from the persisted learned roots
(`resolve_full_from_learned`, `:1119-1185`) — so an incomplete reconciliation
never reaches the caller and the persisted state keeps describing the last
complete reconciliation. That is the counterpart of `full_incomplete`
at `:2034`, which recomputes the *same predicate* (`full_traversal_complete`)
for the exit code. Two identical expressions in one file; they could share a
helper.

**Publish** (`:1846-1955`): the match remains in `run_scan`, while the
`Reconciliation` type and `reconcile_full` are defined in `discovery_state.rs`
(`src/discovery_state.rs:102-105`, `:227-244`). On
`Reconciliation::Publish(next)` (`:103`), `next` stays local and roots proved
absent are pruned (`:1812-1813`). Only `Complete` mode calls
`discovery_state::publish(&next)` (`:1900-1914`; implementation at
`src/discovery_state.rs:660-665`); success may queue a replacement notice, and
a failed save queues `discovery state was not saved: {error}` without changing
the scan outcome. A non-Complete mode does not publish `next`; it retains the
prior generation while separately handling roots proved absent (`:1915-1925`).
`NoPublication(reason)` queues `discovery state was not reconciled: {reason}`
only when no learned roots are proved absent; otherwise it tries to persist only
still-existing prior roots and notes absences only when verbose (`:1938-1949`).
Queued notices are emitted after the progress clear (`main.rs:2181-2186`).

**There is no Routine-cleanup branch in `run_scan`.** Command dispatch calls
`run_scan` for read-only scans (`main.rs:102-109`) and sends cleanup to
`run_cleanup` (`main.rs:110-115`). The non-Full branch at `main.rs:2070-2119` is
for bounded `scan ROOT`: it
builds observations, calls `discovery_state::reconcile_scoped`, and publishes
the result. A failed save queues a warning but does not change the scan exit
code. Routine and Full cleanup resolve roots through
`resolve_cleanup_roots` (`main.rs:1299-1401`); Full cleanup loads persisted
learned roots and verifies them in `resolve_full_from_learned` (`main.rs:1185`).

### A failed publish no longer changes the exit code

`src/main.rs:2333-2336` is the whole exit decision:

```rust
if full_incomplete {
    return Ok(ScanOutcome { code: 1 });   // :2213
}
Ok(ScanOutcome { code: 0 })               // :2215
```

`ScanOutcome` (`:1721-1723`) carries only the exit code: the in-memory generation no longer travels with the outcome, and the Full cleanup reads the persisted state instead.

**This was a real defect, and it is fixed.** The block previously read
`if full_incomplete || (full && !state_reconciled) { return Ok(1); }`, so a
failed state publish returned `Ok(1)`: a good scan report on stdout, one stderr
line explaining the state was not saved, and a non-zero exit. That contradicted
the module's own position, stated at `src/discovery_state.rs:666`: *"State is an
optimization only: concurrent publishers use atomic last-writer-wins
replacement."* A read-only or full state
directory — plausible on a locked-down machine, in a container with a read-only
home, or under `chattr +i` — turned a **purely informational scan** into a
non-zero exit for a reason unrelated to what the scan found, and scripts gating
on status reported a scan failure that did not happen.

The `state_reconciled` flag is gone. A failed publish in the bounded-scan
branch (`:1989-1994`) or Full reconciliation branch (`:1910-1913`) queues
the same warning and leaves the exit code alone. A genuinely incomplete Full
scan still exits `1`, via `full_incomplete` (`:2034`). Full cleanup does not
consume a `run_scan` generation: it resolves from persisted learned roots
(`resolve_full_from_learned`, `:1119`) and proves coverage separately
(`verify_learned_roots`, `:1188`; `policy::full_cleanup_roots`,
`src/policy.rs:567-616`).

**M012A widened what `full` means, so this fix now protects more.** The Full
reconciliation is reached by the read-only `scan`; `clean --full` resolves from
the persisted learned roots and runs no reconciliation of its own, so it cannot
hit an unwritable state directory. The *only* way state can influence an exit
code is through that one deliberate call site.

### The bounded-scan branch (`:1957-2000`)

The bounded `scan ROOT` branch (`:1958-1999`) loads the persisted prior state
(`:1961-1962`), builds project observations (`:1966-1980`), and reconciles them
through `discovery_state::reconcile_scoped` (`:1981-1988`). There, project
records are updated (`src/discovery_state.rs:425-454`), learned roots are added
or their `last_project_seen_at` timestamps refreshed
(`src/discovery_state.rs:456-494`), and positively absent roots under the scope
are dropped only when coverage is complete (`src/discovery_state.rs:496-500`).
The reconciled state is published (`:1903-1908`); a publish failure queues
`discovery state was not saved: {error}` for stderr (`:1905-1907`) and changes
nothing else.

**The asymmetry.** It is not true that this branch only ever *touches*
`last_project_seen_at`: scoped reconciliation also updates `projects`, learns
new roots, and can forget roots that are positively absent inside a fully
covered scope (`src/discovery_state.rs:425-454`, `:479-517`). Learning and
forgetting therefore do not happen **only** in Full. The boundary is still
asymmetric: roots outside the scope are never expired and `last_full_at` is
unchanged (`src/discovery_state.rs:401-407`).

**Which scans reach it.** Only an explicit bounded `scan ROOT` reaches this
branch. A Full read-only scan takes the preceding reconciliation branch;
Routine and Full cleanup go through `run_cleanup` and
`resolve_cleanup_roots` instead (`main.rs:110-115`, `:1171-1273`).

**`starts_with` is un-canonicalized.** `project` comes from `cargo metadata`;
`root.path` is canonicalized from when it was learned
(`src/discovery_state.rs:296`). A learned root spelled canonically and a
workspace root reached through a symlink fail to match — a **missed touch**, so
`last_project_seen_at` goes stale and the root eventually ages out of the
Routine candidate set (`src/policy.rs:652-657`). Self-limiting: the root is
dropped from Routine scope, not deleted, and a later Full scan re-learns it.
`main.rs` canonicalizes deliberately in the Full branch (`:1528-1534`, `:1555-1563`) and
not here. Small, real, one-sided in severity.

**No duplicate-publication exposure.** `manifests` is sorted and deduped by
discovery before return (`src/discovery.rs:1016-1019`), so `observations` is 1:1
with distinct manifests and cannot duplicate `ProjectRecord`s; and
`collapse_learned_roots` separately collapses nested learned roots by nearest ancestor
(`src/discovery_state.rs:370-399`). `main.rs` needs no defence against either,
and has none.

## 8. Output selection

`OutputFormat` (`src/cli.rs:6-14`) has **three** variants — `Human` (default),
`Json`, and `Log` — and is a **global** flag (`src/cli.rs:51-56`), so it may appear
before or after the subcommand. `Log` is M012B's addition and is not a machine
contract; see [10-reporting §7](10-reporting.md).

| Path | Human | JSON | Log |
|---|---|---|---|
| scan | `report::render(&mut report, &human)` `main.rs:2207` | `to_string(output::scan(&report, scope))` `main.rs:2193-2198` | `output::log::scan(&report, scope, full_incomplete)` `main.rs:2200-2204` |
| cleanup | **two human shapes**: the verbose one prints the `combined roots …` preamble and then the report `main.rs:1647-1655`; the quiet one prints the report alone `main.rs:1657` | `to_string(output::cleanup(&report, scope, gen))` `main.rs:1622-1628` | `output::log::cleanup(&report, scope)` `main.rs:1630-1633` |
| cleanup, empty roots | the fixed note `main.rs:1635` | the all-fields-explicit report `main.rs:713-732` | same call, via `emit_cleanup` `main.rs:1635` |
| cleanup, nothing to report | `Nothing to clean.` `main.rs:1641` | same call, via `emit_cleanup` `main.rs:1636-1641` | same call, via `emit_cleanup` `main.rs:1629-1633` |
| update | three literal shapes `:225-235` | `update_json_stream(&plan, dry_run)` `:210-215` | `output::log::update(...)` `:215-224` |
| update, already current | `:147` | `serde_json::json!` document `:119-134` | `output::log::update(...)` `:134-142` |
| update, newer than published | `:188` | `serde_json::json!` document `:170-185` | `output::log::update(...)` `:175-183` |
| config | `println!` only `:244`, `:252`, `:289` | **rejected** → exit 2 `:229-233` | `output::log::config(action)` `:242`, `:250`, `:287` |
| fatal error | `cargo-cleanme: {e}` `:33` | none — stderr + exit 2 `:35` | `output::log::fatal(op, code)` `:28-31` |

### `--verbose` reshapes the human column only

**`--verbose` is a global flag** (`src/cli.rs:60-61`), like `--config`,
`--no-progress`, `--stats` and `--format`, so every report-producing
subcommand honours it and it may appear before or after the subcommand name. It
reaches this file as the fourth field of `RunOptions` (`:66-72`), set from
`cli.verbose` at `:79`, and it is consumed only where a surface is chosen: the
two human render call sites (`main.rs:1654`, `:1657`; scan `:2207`), the progress renderer (`:502-506`,
`:651`, `:1524-1527`), and the two stderr gates described below.

**It selects a rendering shape, not an operation.** The two human shapes are
produced by `report::HumanOptions` (`src/report.rs:9`), built by
`human_options` (`:1668-1678`): verbose → `HumanOptions::verbose()`,
otherwise → `HumanOptions::quiet(roots)` with the roots the report may spell
paths relative to. Those roots come from `human_cleanup_roots` (`:1683-1689`)
and `human_scan_roots` (`:1692-1707`); the cleanup helper keeps a **Full**
cleanup's paths absolute, because a Full cleanup has no single root to be
relative to, and the scan helper gives **no** roots for a `Global` scan,
because a relative path under `/` would be a lie. `absolutize_for_display`
(`:1722-1725`) is the other half: the scope keeps the root as the operator
spelled it (`scan .`), so the base has to be absolutised before a relative path
can be taken against it.

**The JSON and log projections do not move.** Neither `output::scan`,
`output::cleanup` nor `output::log::*` is reached through `HumanOptions`, so
the JSON document and the log line are byte-identical with and without
`--verbose` — and so is the exit code. That is the machine contract, and it is
pinned end to end by
`the_machine_contract_is_identical_with_and_without_verbose`
(`tests/cli_contract.rs:5123`), which drives both formats with and without the
flag and compares stdout and the status.

**Two stderr surfaces moved under the flag.** The cleanup's
`state generation last_full_at=…` line (`main.rs:744-753`) and the scan's
per-diagnostic fan-out (`main.rs:2220-2303`) are now verbose-only; the scan's
one-line diagnostic count (`main.rs:2212-2216`) still prints on every non-log run, and
its wording did not change. Both moved surfaces were debugging information
printed on the default surface, which is the shape M020 removed.

**The third column no longer has a hole.** The previous revision of this file
recorded two: `update --format log` silently produced human output, and `config`
ignored `format` entirely. Both are closed. `update` now has an explicit log
branch on all three of its shapes, and `config` has one too — and where log
mode cannot carry the content (`config path`, `config show`), the human content
is withheld in log mode rather than the log line being withheld, because a path
in a retained history pane is exactly what that format refuses.

What remains is the *opposite* of a hole: `config --format json` is a **hard
rejection** (exit 2) rather than a silent fallback to non-JSON on a
`--format json` stdout. The one-JSON-document automation contract is worth
more here than a `config` invocation that happens to work.

### The `scope` label is derived from the resolved policy, not the flags

`scope_label` (`main.rs:1807-1813`) matches on `ScanScope` — `Global` → `"full"`,
`Explicit`/`ExplicitRoots` → `"explicit"`, `Routine` → `"routine"` — and is called
with `policy.scope` (`main.rs:2195`, `main.rs:2202`), which `policy::resolve`
returned at `main.rs:1872-1878`.

This was a real contract bug and it is fixed. The previous code derived the label
from `full` and `root.is_some()`; mechanism is in
[10-reporting §9](10-reporting.md) ("Can `scope` be wrong?"). The residual note is
that `scan` and `cleanup` now share one label vocabulary — `full`, `explicit`,
`routine`.

### `state generation last_full_at=` goes to stdout

`src/main.rs:744-752` guards it to human format **and** to `--verbose`, then
writes it with `stdout_line` — **stdout**, not stderr — so it cannot corrupt JSON
*or* a log line, and since M020 it does not print by default. But
it is machine-adjacent metadata interleaved into a human report, on exactly the
stream that pipelines capture. The project's stated discipline is stdout =
deterministic report, stderr = transient/diagnostic. This line is neither. It
belongs on stderr beside `--stats`, or in the JSON envelope as a field —
`output::cleanup` already accepts a `state_generation` argument
(`src/output.rs:174-178`), and `log::cleanup` deliberately does not, so a log
consumer cannot recover it at all.

### Serialization failure

Two sites, inconsistent: `main.rs:1622-1627` and `main.rs:2192-2197` map to
`AppError::Config(format!("cannot serialize JSON report: {e}"))`, which is the
wrong *variant* — the user sees `cargo-cleanme: configuration error: cannot
serialize JSON report: …`, sending them to `config.toml` when the fault is in
report serialization (it does at least match the existing habit: `config::show`
does the same at `src/config.rs:544-546`).

In practice `serde_json::to_string` on these DTOs cannot fail — `EnvelopeV1` is
owned primitives, strings and `Option`s, with no map keys and no `f64`
NaN/Infinity — so this is a defensive branch that is effectively dead. The real
risk is that the *human* and *log* paths have no equivalent guard.

### `update_json` — the second, hand-rolled envelope

`update_json` and `update_json_stream` live in `output.rs`
(`src/output.rs:1116` and `src/output.rs:1147`), not in `main.rs`. `run_update`
calls the **stream** variant (`src/main.rs:210-215`) so that the exact bytes on
stdout come from the library seam the contract tests drive, through
`output::write_stdout`, rather than from a `println!` assembled in the binary.
The previous revision of this file located `update_json` in `main.rs` and
called it untested; both claims were stale. The machine contract is now pinned
by four unit tests in `output.rs` (`src/output.rs:1151-1272`) and by
`tests/cli_contract.rs:3775`, which reads `src/main.rs` as text and asserts that
`run_update` contains exactly one `write_stdout(` call and that it is the
`update_json_stream` call.

What remains true is the *shape* of the finding: `update_json` is a second,
hand-maintained envelope alongside `output.rs`'s `EnvelopeV1`, and the two
benign-error arms of `run_update` (`src/main.rs:178-207`) share a hand-built
`serde_json::json!` document (`update_nothing_to_do_json`, `src/main.rs:145-167`)
— a third copy of that shape, now
outside `output.rs` entirely. C022 pinned the machine contract; migrating
`update_json` to `EnvelopeV1` is still a contract change needing a plan and a
version bump.

### Ordering divergence between the two cleanup projections

**Confirmed.** `CleanReport::render` takes `&self` (`src/cleanup.rs:664`) and
therefore **cannot** reorder its own data. Since M020 it is also a **dispatcher**:
it picks `render_verbose` (`:877-881`) or `render_quiet` (`:738`) from
`options.verbose` (`:702-704`). Each shape builds its own local
`ordered: Vec<&CleanResult>` — the quiet one at `src/cleanup.rs:683`, the
verbose one at `:945` — sorts by `before_bytes` descending with a
`display_path` ascending tie-break (`cleanup.rs:1071-1076` and `cleanup.rs:1267-1272`), and iterates
*that* (`:760-771` and `:934-942`). `output::cleanup` takes `&CleanReport`
(`src/output.rs:174-175`) and iterates `report.results` in **original insertion
order** (`src/output.rs:180-202`) with no sort at all.

So JSON `units[]` and the human unit rows are in different orders whenever
insertion order is not already size-descending, and a consumer matching the two
positionally or diffing them sees spurious differences. The paths never
co-execute (`emit_cleanup` branches at `src/main.rs:1619`/`src/main.rs:1643`), so no test can observe
it, and `tests/cli_contract.rs` only ever indexes `units[0]` — order-independent
in its fixtures.

The **scan** side is the opposite and self-consistent: `report::render` takes
`&mut ScanReport` (`src/report.rs:168`) and sorts `report.groups` **in place**
(`src/report.rs:169-173`), which `run_scan` relies on by passing `&mut report`
(`:1788`). The asymmetry between the two `render` signatures — `&self` + local
copy for cleanup, `&mut self` + in-place sort for scan — is the root of the
finding. The M020 change widened it: the cleanup surface now has **two** shapes
and each carries its own copy of the ordering logic, so the divergence is
reproduced twice on the human side and still once on the JSON side.

## 9. Invariants and edge cases

**Is the exit code consistent? Mostly.** 1 = "ran, partially failed",
2 = "could not run". Two known outliers: `config edit` is the deliberate one,
collapsing an arbitrary editor status into 1 (`:304`, pinned by
`tests/cli_contract.rs:1526`); and `update` cannot express partial failure at
all. M012A added a third, also deliberate: `clean --full` on an incomplete scan is 2
(`:1072-1086`).

**Can a command return 0 while having printed to stderr? Yes, routinely.**

| stderr message | Line | Exit effect |
|---|---:|---|
| `N filesystem diagnostics; rerun with a bounded root if needed` | `:1845-1851` | **none** — a scan full of `PlatformRoot` errors still exits 0 |
| the diagnostic detail behind that count (grouped Cargo causes, example paths, non-Cargo lines) | `:1853-1930` — **`--verbose` only** since M020 | none |
| `scan stats: …` | `:1935-1942` | none (opt-in) |
| `cleanup stats: …` | `:531-544` | none (opt-in) |
| `discovery state was not saved: {error}` - **bounded scan** | `:2111-2113` | **none** |
| `{warning}; using seed/configured Routine roots` (from policy) | `src/policy.rs:680`, `src/main.rs:1235` | none |
| `replaced unusable discovery state after successful Full reconciliation` | `:2016-2019` | none (a *success* notice) |
| `replaced unusable discovery state after successful bounded scan reconciliation` | `:2104-2108` | none (a *success* notice, emitted only after publish succeeds) |
| `discovery state was not reconciled: {reason}` | `:2051-2061` | **none** (fixed; see §7) |
| `discovery state was not saved: {error}` - **Full** | `:2023-2026` | **none** (fixed; see §7) |
| `{message}; Full state reconciliation was skipped` | `:2064-2068` | **none** |
| `{message}; bounded scan could not update learned roots` | `:2115-2118` | **none** |
| `{message}; Full cleanup has no learned roots to use` | `:1193-1197`, `:1213-1217` | **none** (discloses unusable prior state; no replacement claim) |
| `editor exited with {status}; …` | `:267-270` | **→ 1** (not the editor's code) |
| `cannot launch editor {program}: {e}` | `:282-284` | → 2 |
| `interactive selection cancelled; no cleanup commands were run` | `:637-640` | none (`Ok(0)`) |
| `discovery state was not saved; cleaning the in-memory learned roots only` | `:1222-1224` | none (Full cleanup proceeds from the loaded learned roots; the failed save only prevents persisting the removal of absent roots) |

Failed-save warnings in the Full reconciliation branch (`:2023-2026`) and the
bounded-scan branch (`:2111-2113`) do not change the exit code. Their load-failure
notices differ: Full reconciliation queues `{message}; Full state reconciliation
was skipped` (`:2064-2068`), while bounded scan queues `{message}; bounded scan
could not update learned roots` (`:2115-2118`). Full cleanup is separate; if
persisting removal of absent learned roots fails, it warns and continues from the
loaded learned roots (`:1221-1224`).

**Can `run_scan` be reached twice in one process?** No. The `Invocation` arms are
mutually exclusive, and the Cleanup arm is the only caller of `run_scan` from
inside `run`, calling it once (`:73`). So the "re-scoped totals" comment at
`:1830-1832` describes the phase sequence *within* one call, not a second call.
There is no double-initialised renderer, no global state, no `static mut` in the
file — the renderer is a plain local (`:4` for cleanup, `:1481` for scan) whose
`finish_and_clear()` runs once (`:2057`, `:538`) before the report, failure path
included.

**Is `checked_sub` the only overflow guard? Yes, in this file.** `scan_start`
(`:1596-1608`) is used unguarded at `:1728` and guarded at `:1745-1752` (§4).

**Config directory read-only.** Only *creation* fails. `load_or_create`
(`:1573`, `:335`) calls `create_initial` (`:471`), which does
`fs::create_dir_all(parent)?` (`src/config.rs:441-445`) → `AppError::Io` via
`#[from]` (`src/error.rs:9`) → exit 2. If the file exists and is readable, `load`
performs no writes and everything works. Scope: `scan`, bare invocation,
`clean …`, `config show` and `config edit` all exit 2; `config path` works
(resolves without touching the FS, `:240-246`) and `update` works (never loads
config, `:102`). `--config /other/path.toml` is the documented escape hatch
(`src/cli.rs:39-40`).

**Can `process::exit` truncate buffered stdout? No.** `main` calls
`std::process::exit` at `:22` and `:36`, which does skip destructors. Every
output line goes through `output::stdout_line` or `output::write_stdout`
(`src/output.rs:324-371`), which write and flush explicitly before returning.
`write_stdout_stream` treats a closed pipe (`BrokenPipe`) as quiet success, so a
truncated consumer keeps the computed `0`/`1` exit code, while any other stdout
I/O error becomes `AppError::Io` (exit 2). `output::stderr_line` is best-effort
on the same boundary. The JSON update branch writes through `write_stdout`
(`src/main.rs:210-215`) — the library seam supplies the trailing newline — and
the closed-pipe contract is pinned by
`a_closed_stdout_pipe_keeps_the_success_exit_code` (`tests/cli_contract.rs:5420`),
`a_closed_stdout_pipe_keeps_the_exit_one_report_code` (`tests/cli_contract.rs:5448`)
and `a_closed_stderr_pipe_keeps_the_fatal_exit_code` (`tests/cli_contract.rs:5493`).
**Definitive: piped JSON output cannot be truncated by `process::exit`.** The
corollary is the actual risk: safety comes from the explicit write+flush helpers,
not from an implicit `LineWriter`, so a new non-newline-terminated path must use
those helpers rather than `print!`.

**Can the maintenance scope ever get *narrower* because of ADR 009? No.** The
working directory's roots are added to the admitted routine roots
(`main.rs:1550-1553`), never substituted for them, and they join only when the Routine
scope does not already reach the operator's directory (`main.rs:1544-1546`). A wider
universe can only reclassify `private` bytes as `shared`: adding participants
can only expose co-owners. The reverse — narrowing, which could promote a
shared output to private and let the engine delete bytes an unseen project
still uses — is unreachable by construction. The mutation that made
the operator's roots *replace* the routine roots was caught by the test
suite, and the mutation that made them join unconditionally was caught by the
bounded-sweep test.

**What the safety-critical code does *not* do.** This file cannot delete anything.
It resolves roots, merges policy, chooses a mode, calls the engine, and renders.
Every destructive decision — ownership proof, authorization, recency, and the
`cargo clean` invocation itself — happens inside `cleanup.rs` behind
`clean_with_roots_policy_selector_guarded` (`:889`). The most consequential
thing `main.rs` does is *choose what to pass*: a wrong root, a wrong mode, or a
wrong `selected_roots` label is a correctness defect here and a safety defect
only if `cleanup.rs` trusts it, which it does not (it re-proves every candidate).
That separation is the reason this file can be 2356 lines of thinly tested
composition.

## 10. Testing

**`src/main.rs` has twenty inline tests.** Verified:
`grep -cE '#\[cfg(test)\]|#\[test\]' src/main.rs` → `21`, which is the twenty
`#[test]` functions plus the one `#[cfg(test)]` module attribute. The
`#[cfg(test)] mod tests` block opens at `:2339-2340`; the twenty cases pin the
orchestrator's own decisions — the interactive surface's three endings, the
report verdict (`Nothing to clean.`), and, since M018, the coverage gate: a
completed platform walk needs no verification pass, a Full cleanup that proved
nothing blocks instead of exiting zero, an unproven root is admitted as a
*root* and excluded only as a *candidate*, a gate that proved nothing blocks
even though the roots are admitted, and an unproven learned root makes the
exit code non-zero. C065 adds the retry-mapping cases: a second `InvalidRoot`
is wrapped as a typed `IncompleteDiscovery` report (`:2932`), and config errors
and success pass through unchanged (`:2965`). The `use` statements at
`main.rs:1847-1848` are ordinary function-scoped production imports inside
`run_scan` — a common source of the opposite impression. The same grep on the
two output modules: `src/main.rs` **20**, `src/output.rs` **28** (2 in `path_tests`,
5 in `writer_tests` (`src/output.rs:373-412`), 19 inside `pub mod log`
(`src/output.rs:630-1108`), and 4 in `update_tests`
(`src/output.rs:1151-1272`)), and `src/report.rs` **14** — the `#[test]`
function counts are 14, 28 and 14 respectively, and the report module's inline
suite runs `src/report.rs:211-499`.
See [10-reporting §10](10-reporting.md) for the log tests and what they leave
uncovered.

**Consequently `update_json` is no longer uncovered** — but the gap moved. The
envelope implementations live in `output.rs` and are covered by four unit tests
(`src/output.rs:1151-1272`); what is *not* covered is the two `serde_json::json!`
documents the binary hand-builds for the benign `update` outcomes
(`src/main.rs:145-167`). Those are the same shape as the envelope
they imitate, written in the one file whose inline tests do not reach them.

### `tests/cli_contract.rs` — 5604 lines, 89 tests

Drives `env!("CARGO_BIN_EXE_cargo-cleanme")` as a subprocess and asserts on
status, stdout and stderr. The pre-M012A tests survived; M012A, M012B, M014 and
M017 added the rest, and they are the ones that cover the behaviour this file
changed. Verified line numbers:

| Test | Line | What it pins about `main.rs` |
|---|---:|---|
| `the_staged_binary_is_the_external_subcommand_cargo_will_run` | 91 | `cargo cleanme --version` (external) byte-identical to direct — i.e. the argv normalization in `parse_normalized` (`:17`) is correct; plus a premise guard that the staged binary is the one Cargo resolves |
| `cargo_external_subcommand_help_matches_direct_help` | 131 | `--help` exits 0, identical both forms |
| `cargo_external_config_edit_help_matches_direct` | 165 | `config edit --help` exits 0, identical both forms |
| `json_scan_is_one_versioned_document_and_stats_stay_on_stderr` | 519 | `schema_version == 1`, `operation == "scan"`, `scope == "explicit"`; **`plain.stdout == with_stats.stdout`** — `--stats` cannot perturb stdout; stderr contains `scan stats:`; **exactly one `\n`** |
| `json_scope_label_follows_the_resolved_scope_not_the_cli_flags` | 561 | a **configured** `scan.root` is not consulted by a bare `scan`, which parses as `ScanIntent::Full`; a CLI root reports `"explicit"` — the regression for the flag-derived label (§8) |
| `removed_scan_selectors_are_rejected_before_any_traversal` | 1012 | `scan --all` / `--full` / `--known` are clap-level rejections, asserted on the parse error rather than "the command failed" |
| `json_cleanup_emits_the_requested_mode_and_machine_summary` | 1045 | `schema_version == 1`, `operation == "clean"`, `mode == "simulate"` (`--dryrun` → `CleanMode::Simulate`), `summary.simulated == 0`, one `\n` |
| `json_scope_block_is_emitted_with_nonzero_exit_status` | 1084 | **`status.code() == Some(1)`** with `result.scope_blocked == true` — pins the `:684` exit rule |
| `json_unattended_yes_executes_through_cargo_and_emits_typed_result` | 1094 (`#[cfg(unix)]`) | six invocations against a `/bin/sh` cargo stub: `summary.cleaned == 1`, `units[0].reason_code == "cleaned"`, `selector_kind/value == "profile"/"dev"`; `before_bytes` and `selector_estimate_bytes` both `null` under a selector while `output_union_before_bytes >= 4096`; `units[0].outcome == "simulated"` under `--dryrun`; `reason_code == "selector_unsupported"` + `policy_disposition == "selector_estimate_unavailable"`; `selector_kind == "package"` with `fixture@0.1.0` |
| `config_edit_uses_fake_editor_process_and_keeps_invalid_edits` | 1526 | **`status.code() == Some(1)`** — the editor status is reported in prose and collapsed to 1 (`:302-304`); an invalid edit exits non-zero with `is invalid` in stderr and leaves the bad content in place |
| `working_directory_anchor_selects_without_narrowing_the_ownership_universe` | 1904 | the M014/ADR 006 anchor: selection narrows, the ownership universe does not |
| `interactive_without_a_terminal_is_a_usage_error_that_names_the_reason` | 1960 | the terminal precondition is checked before the listing (`:424-433`) |
| `interactive_refuses_the_machine_output_formats` | 1997 | `--format json`/`--format log` are refused for `-i` (`:412-417`) |
| `interactive_dry_run_still_requires_a_terminal` | 2049 | the refusal is a property of the *session*, not of the mode |
| `bare_invocation_executes_routine_cleanup_and_is_not_a_scan` | 2067 | **the M012A default.** `operation == "clean"`, `units` is an array where a scan would have `groups`, `mode == "execute"`, `scope == "explicit"`, and — the discriminating assertion — `clean_calls() == 1` with the artifact gone |
| `bare_dry_run_simulates_with_zero_cargo_clean_processes` | 2104 | `mode == "simulate"`, `simulated == 1 && cleaned == 0`, **`clean_calls() == 0`**, artifact still present, and Cargo *was* used for resolution — so this is a simulation, not a skip |
| `bare_cleanup_with_no_known_roots_is_a_successful_no_op` | 2333 | exit 0, `scope == "routine"`, `mode == "execute"`, `units == []` — the `:686-713` short circuit through the binary |
| `bare_cleanup_with_unresolved_ownership_blocks_and_runs_no_cargo_clean` | 2373 | blocked bare invocation, exit 1, no `cargo clean` |
| `blocked_human_cleanup_report_names_manifests_and_json_stays_one_object` | 2413 | the blocked-scope human surface and the one-document JSON surface coexist |
| `advanced_cleanup_defaults_to_execute_and_cargo_preview_is_explicit` | 2598 | `clean ROOT` with no mode flag executes; `--cargo-preview` gives `mode == "preview"` |
| `hidden_compatibility_aliases_map_exactly_to_the_canonical_modes` | 2656 | `--dryrun`/`--yes` map onto `Simulate`/default `Execute` |
| `every_accepted_simulation_spelling_reaches_simulate_and_spawns_no_cargo_clean` | 2709 | six accepted `--dry-run` spellings, none of which spawns `cargo clean` |
| `a_relative_root_names_the_same_directory_in_the_scan_and_the_cleanup_path` | 2907 | the two spellings of one relative root agree across the scan and cleanup paths |
| `json_scan_within_an_empty_root_is_a_successful_zero_result_report` | 2992 | the bounded-zero-result scan document |
| `log_mode_routine_execute_is_one_bounded_line_and_a_silent_stderr` | 3098 | first of the M012B log cases, via a shared `assert_bounded_log_line` (`tests/cli_contract.rs:3058`): one line, bounded, silent stderr; `simulate` vs `preview` distinguishable; blocked carries a typed reason and exit 1; failed cleanup is `status=failed`; zero-result maintenance is `status=ok`; scan reports the resolved scope; `--stats` stays opt-in on stderr and leaves the one line alone; the human diagnostic fan-out is suppressed; a fatal error is **one bounded stderr line and empty stdout**, exit 2, carrying a typed code and *not* the config path or parse error |
| `log_is_an_explicit_value_and_invalid_formats_still_fail_closed` | 3511 | JSON and human are unchanged by log mode's existence; an unknown format still fails closed |
| `scan_emits_exactly_one_json_document` | 3554 | the one-document-per-invocation invariant, and — at source-text level only — that the `EmitReport` guard still exists (§4) |
| `the_json_update_branch_prints_only_the_tested_seam` | 3775 | reads `src/main.rs` as text and asserts `run_update` has exactly one `write_stdout(` and that it calls `update_json_stream` (§8) |
| `stale_learned_root_is_omitted_and_bare_routine_execute_cleans_the_sibling` | 4067 | C028 premise-negative regression, direct and staged-plugin: exit 0, `scope == "routine"`, `cleaned == 1`, one Cargo clean, stale path absent from `selected_roots` |
| `stale_learned_root_simulate_agrees_with_execute_and_spawns_no_cargo_clean` | 4123 | C028 Simulate/Execute parity: `simulated == 1`, zero clean spawns, artifact kept |
| `missing_explicit_roots_stay_fatal_with_zero_cargo_clean_spawns` | 4196 | C028 negative control: missing configured `scan.root` and missing `clean ROOT` both exit 2 with zero spawns |
| `all_automatic_roots_missing_is_a_successful_empty_no_op` | 4236 | C028: all-missing automatic scope exits 0 with `units == []` and zero spawns of any kind |
| `automatic_file_root_is_omitted_and_symlink_root_blocks_without_traversal` | 4263 | C028 decision table at the CLI: file omitted (sibling cleaned), symlink-to-dir and broken link block with exit 1 and zero metadata calls |
| `out_of_anchor_poison_does_not_block_bare_routine_cleanup` | 4339 | **ADR 007.** A poisoned learned root *outside* the anchor does not block: exit 0, `cleaned == 1`, `scope_blocked == false`, one Cargo clean, and the poison is counted in the machine summary |
| `unreadable_automatic_root_blocks_instead_of_omitting` | 4378 | C028: `0o000` automatic root blocks with exit 1; premise-checked skip when the process can still read (e.g. root) |
| `incomplete_discovery_reports_actual_resolution_counts_and_spawns_no_clean` | 4411 | **ADR 007, in-boundary.** An unreadable in-boundary root blocks with exit 1 and *real* resolution counts (`discovered_manifests == 1`, `resolved_workspaces == 1`, `units_considered == 1`) — the block is not allowed to report zero |
| `stale_and_blocked_automatic_roots_keep_the_bounded_log_contract` | 4447 | C028 machine contract: one bounded ASCII log line, no paths, exit 0 on omission and `status=blocked` with exit 1 on the symlink block |
| `json_format_config_is_rejected_not_emitted_as_non_json` | 4482 | `--format json config path/show` exits 2, names the unsupported combination, and puts **no** JSON on stdout (§8) |

### `tests/end_to_end.rs` — 840 lines, 4 tests

`end_to_end_reports_only_inactive_artifact_projects` (`tests/end_to_end.rs:114`) does *not* invoke
the binary; it drives the library directly with a fake `CargoRunner` through
`policy::resolve` → `discovery` → `resolve_workspaces` → `build_groups` →
`analyze_groups` → `report::render`, reproducing `run_scan`'s sequence by hand.
`a_literal_ignored_ancestor_yields_one_workspace_while_an_explicit_root_yields_two`
(`:285`) drives the same helper over two scopes and asserts the
ignore/unignore literal-path behaviour end to end.

**The previous revision's claim that "every end-to-end case here is scan-side" is
no longer true.** Two cleanup-side cases landed with the destructive-safety
work: `a_neighbouring_projects_sources_inside_a_covering_output_root_are_never_cleaned`
(`:609`) — the 0.2.0 defect, reproduced against a covering output root — and
`an_unrelated_sibling_workspace_stays_eligible_alongside_a_dangerous_one`
(`:791`), which asserts the safe sibling is still cleaned next to it. These
drive `cleanup::clean_with_roots_policy_selector` directly, not through
`main.rs`.

### `tests/common/mod.rs` — 286 lines, not a test target

(Cargo compiles only top-level `tests/*.rs`; each suite pulls it in with
`mod common;`.) Five fixture helpers: `set_path_modified` (`tests/common/mod.rs:24`), `backdate_file`
(`tests/common/mod.rs:98`), `inactive_project` (`tests/common/mod.rs:111`), `write_fake_cargo` (`tests/common/mod.rs:173`), and `cargo_calls`
(`tests/common/mod.rs:280`). It asserts nothing about the binary.

### What is well pinned, and what is not

**Well pinned — the machine contract, the new defaults, and log mode.** Argument
parsing in both invocation forms; the JSON envelope's
`schema_version` / `operation` / `scope` / `mode` by name, value and type; the
per-unit `reason_code`, `policy_disposition`, `outcome`, `selector_kind`,
`selector_value`; the `before_bytes` vs `output_union_before_bytes` distinction
under a selector; the exit-1 rule for `scope_blocked`; the editor's collapse to
exit 1 and its three post-edit checks; one trailing newline; stdout/stderr
separation for `--stats`; the `-i` refusals; **and, new in M012A/M012B, the
behaviour rather than the label** — bare invocation really does invoke Cargo and
really does remove bytes, and bare `--dry-run` really does invoke nothing. That
last distinction is the one the earlier revision of this document called
untested; it is now the best-covered thing in the file.

The key structural observation survives, but needs one refinement: **`output.rs`'s
*update* envelope has direct unit tests, and its *scan* and *cleanup* envelopes do
not — they are pinned only from the outside.** The four `update_tests`
(`src/output.rs:1151-1272`) assert the real serialised bytes of
`update_json_stream` field by field, including that `changed` and `dry_run` are
the *only* two fields allowed to differ between the dry-run and mutating
documents (`src/output.rs:1206-1211`) — a discriminating assertion, not a
smoke test. `EnvelopeV1<ScanV1>` and `EnvelopeV1<CleanupV1>` have no such
direct coverage; their output is pinned by name, value and type only by
subprocess tests in `tests/cli_contract.rs`.

That is defensible — a subprocess test asserts the real bytes — but the coverage
is *incidental* to the assertions someone happened to write, not systematic. A
field nobody wrote an assertion for has no protection at all, which is exactly
how the `scope`-label bug survived a suite that *did* assert `scope` (§8).

**Only incidentally covered, or not at all:**

| Orchestration decision | Coverage |
|---|---|
| one JSON document on stdout for `clean --full` | **not directly tested for cleanup** — Full cleanup dispatches to `run_cleanup` and resolves persisted learned roots (`src/main.rs:110-115`, `main.rs:1185`); it does not call `run_scan` or use `EmitReport::No`. `tests/cli_contract.rs:3162` asserts one document for a scan and the *existence* of the `enum EmitReport` guard (`tests/cli_contract.rs:3191-3194`), not Full-cleanup output |
| `clean --full` fail-closed on an incomplete scan (`src/main.rs:1256-1261`) | **live-evidenced in both directions; the bounded automated case is still open** — `policy::full_cleanup_roots` (`src/policy.rs:567-616`) refuses a missing generation with exit 2 (`src/policy.rs:572-578`) and on a non-zero reconciliation code without coverage marks each root unproven (`src/policy.rs:584-609`), which `cleanup_exit_code` turns into exit 1 (`src/main.rs:1119-1136`), pinned by `full_cleanup_consumes_only_a_fresh_in_memory_generation` (`src/policy.rs:1324-1356`). **Two live runs exist.** The 2026-10-21 run (the 0.2.10 binary, a non-root Linux host) exercised the **refusal**: exit `2`, empty stdout, and 128 permission-denied traversal errors under `/` (ADR 008's acceptance record). The 2026-12-08 run (the 0.2.15 binary, a non-root macOS host) exercised the **success**: exit `0`, `scope_blocked` false, 1,632 manifests discovered, 641 workspaces resolved, 311 diagnostics, five units considered, four cleaned (120,657,907,712 bytes observed, 112.37 GiB) and one skipped `skipped_safety`, with 309 unresolved participants reported and **none** of them permission-denied. The two differ because the first was made before M018 implemented ADR 008 §5, which moved the Full cleanup's proof boundary from the platform root to the learned root. The refusal path is still uncovered by a case whose code comes from a real traversal rather than a literal; that is ADR 008 evidence item 2, carried by M018 |
| Exit code when a **Full** publish fails | **not directly tested; follows from the code path**: a failed save queues only a warning (`src/main.rs:2023-2026`); `ScanOutcome` contains only the code (`src/main.rs:1836-1838`) and the exit decision uses Full traversal completeness (`src/main.rs:2154`, `:2333-2335`) |
| bounded-scan-vs-Full failed-save divergence | **none**: both queue the same warning and leave the exit code alone; no paired test asserts this |
| `--stats` **content** | partial — the cleanup line's four counter strings (`src/main.rs:762-765`) are never asserted |
| `collapse_roots` | **indirect** — private to this file, so the nest-collapse property is asserted through admitted-root CLI envelopes (`tests/cli_contract.rs:4065-4474`) and the admission-before-collapse ordering through `cleanup_candidates_preserve_symlinked_seed_identity_for_admission` (`src/policy.rs:1365`) |
| Root-source precedence | only via clap's conflict declarations (`src/cli.rs:125-128`) and the `invocation()` unit tests — the parse-level guarantee plus a pure mapping, but not the runtime `resolve_cleanup_roots` selection |
| `state generation last_full_at=` on stdout | **none** — no test runs cleanup with a `Some` generation in verbose human format |
| Human vs JSON cleanup **ordering** | **none** — never co-executed; every assertion indexes `units[0]` |
| `out_of_scope_unresolved` | **none** — the field is not in the JSON envelope at all, and no contract test asserts the human "out-of-scope unprovable participant(s)" line. The ADR 007 *behaviour* is pinned (`tests/cli_contract.rs:4339`, `tests/cli_contract.rs:2512`), but the *reporting* of it is not |
| Read-only config directory | **none** |
| The two hand-built `update` JSON documents | **none** — `update_nothing_to_do_json` (`src/main.rs:145-167`) and its two callers (`src/main.rs:178-207`) |

**Honest assessment.** `main.rs` is the composition root — the only place the
two pipelines are wired — and composition is precisely what unit tests with fakes
do not cover. What M012A did well is push the *decisions* out to where they can be
tested: `Cli::invocation` is now a pure function with its own unit tests in
`src/cli.rs`, and the M012A behaviours are pinned through the binary by name.
What M014 and M017 did well is keep the *bounds* in the library:
`CleanupSelection` is `src/cleanup.rs`'s type, not `main.rs`'s, and the
anchor's fail-closed property is a unit test in `src/cli.rs:1496-1504`. What is still
un-testable in place is the *wiring*: which arm a given invocation reaches, and
what `run_scan` writes when called from inside `resolve_cleanup_roots`.
`end_to_end.rs` re-implements `run_scan`'s call sequence in the test body, which
is itself a structural risk: the sequence can drift from `main.rs` and the test
stays green. It has already drifted once, per its own doc comment (`:6-10`).
`main.rs` itself remains untested, and the decisions that belong to it rather than
to a module are the ones with no coverage.

## 11. Review checklist

1. **The `out_of_scope_unresolved` zeros in `main.rs` are unmeasured in two of
   four sites.** `src/main.rs:947-954` and `:948-962` build a `CleanReport` after the
   engine returned `Err`, so the engine's own out-of-scope count was discarded
   and the field is set to 0. The human report then says nothing about
   out-of-scope poison on a path that *did* traverse. The other two sites
   (`src/main.rs:694-702`, `src/main.rs:713-732`) are correct — no traversal happened. The JSON envelope has
   no such field either way (`src/output.rs:49-68`), which is the sibling
   finding tracked in [10-reporting §11](10-reporting.md) item 16 / G4; this
   item is the `main.rs`-side half of it, and the two are complementary rather
   than duplicate. Decide whether the two `run_engine_guarded` fallbacks should
   carry the engine's count, or whether "not measured" should render as "not
   measured" rather than as 0.
2. **The uncertainty filter has no `_` arm** (`src/main.rs:1919-1931`). It
   matches three of the seven `DiagnosticCategory` variants
   (`src/domain.rs:68-78`) by `matches!`, so a newly-added category is
   *silently* excluded from `uncertainty` and the exclusion reads as deliberate.
   `OutOfScope` is correctly excluded under ADR 007. Consider an explicit
   arm-per-variant form so the compiler sees the enumeration.
3. **The `update` JSON surface is a third copy of the envelope.** The two benign
   `update` outcomes hand-build `serde_json::json!` documents in the binary
   (`src/main.rs:145-167`) while the mutating path uses the tested
   `output::update_json_stream` seam (`src/main.rs:210-215`). C022 pinned the
   machine contract for the seam; the two hand-built documents are in the one
   file with no tests. Moving them into `output.rs` would close the gap without
   a version bump.
4. **`config --format json` is a hard rejection** (`:240-244`) and
   `config --format log` withholds the path and the TOML text (`:249-265`). Both
   are deliberate. Confirm that an operator who scripts
   `cargo cleanme --format json config path` understands the exit 2 to be a
   *usage* rejection rather than a broken tool, and consider whether
   `config path` — a pure path lookup with no content to leak — should be
   allowed in JSON mode.
5. **`config edit` collapses the editor's status to 1** (`:304`), and the
   editor's own code appears only in prose (`:297-300`). The 0/1/2 contract is
   now uniform, which is the right call; confirm no consumer was relying on the
   old passthrough (`tests/cli_contract.rs:1526` now pins `Some(1)`).
6. **Bare invocation deletes bytes.** `src/cli.rs:330-336` makes a no-subcommand
   invocation a Routine Execute cleanup with no prompt. The safety argument is
   that `cleanup.rs` re-proves every candidate and deletion is always
   `cargo clean`, not that the default is conservative. Confirm that reading, and
   that `src/cli.rs:101-114` (the `about`/`long_about` text) stays accurate — it
   is the only place a user is told. **It is now accurate:** C040 rewrote the
   root `long_about` (`src/cli.rs:102-114`) to say that `scan` *needs a scope*
   and that `--all` is the full read-only machine reconciliation
   (`src/cli.rs:115-118`), and the manpage is rendered from that same text, so
   the two cannot drift apart again. The comment at `src/main.rs:1853-1855`
   states the same rule: rootless `scan` is Full and never consults a configured
   `scan.root`.
7. **`process::exit` and buffered stdout.** `src/main.rs:22`/`:36` skip
   destructors; safety comes from the explicit write+flush helpers
   (`output::stdout_line` / `output::write_stdout`, `src/output.rs:324-371`),
   not from an implicit `LineWriter`. A closed pipe is quiet success on that
   boundary (preserving the computed 0/1 exit code), other stdout errors become
   `AppError::Io` and exit 2, and stderr is best-effort — pinned by the three
   closed-pipe tests at `tests/cli_contract.rs:5420`, `:5449`, `:5494`. The JSON
   update branch writes through `write_stdout` (`src/main.rs:210-215`), and the
   library seam supplies the trailing newline. A new buffered writer or a
   non-newline-terminated path must keep using those helpers — and the log
   mode's bounded-line contract (`src/output.rs:426`) is newline-sensitive too.
8. **`ScopeBlock.reason` is dropped by every report path except log.**
   `main.rs` passes `resolved.scope_label` to `output::cleanup`, which projects
   only `.message` (`src/output.rs:236`). The typed code survives only in the log
   line (`src/output.rs:490`). A schema-version decision, not a patch — see
   [10-reporting §11](10-reporting.md) item 12.
9. **stdout/stderr interleaving.** `src/main.rs:744-753` puts
   `state generation last_full_at=` on stdout, against the project's own rule
   (stdout = report, stderr = diagnostic). Human-only **and** `--verbose`-only
   today (`main.rs:744-746` gates on both), and log mode cannot see the generation at
   all; a landmine if `main.rs:744-746` is ever relaxed.
10. **Serialization errors use the wrong variant.** `src/main.rs:1622-1627` and `:2086-2091`
    produce `configuration error: cannot serialize JSON report: …`, sending the
    user to `config.toml` when the fault is in report serialization
    (`src/config.rs:544-546` does the same). The third site that omitted the
    prefix was removed with the old empty-roots branch (§8), so this is now the
    only inconsistency left.
11. **Redundant root echo.** `src/main.rs:1647-1655` and `src/cleanup.rs:1242-1252`
    print the same root list, in two formats, as the first two lines of a human
    `clean` report (`selected_roots` is `roots.clone()`,
    `src/cleanup.rs:2429`). **M020 moved both under `--verbose`**, so the default
    surface no longer echoes the roots at all — the redundancy survives only on
    the verbose surface.
12. **Human/JSON cleanup ordering divergence.** `src/cleanup.rs:1267-1272`
    (verbose) and `src/cleanup.rs:1071-1076` (quiet) sort local vectors that
    `output::cleanup` (`src/output.rs:180-208`) never sees, so
    JSON `units[]` is insertion-ordered while human rows are size-descending.
    The scan side is self-consistent (`src/report.rs:168-173` sorts in place).
    Confirm the projections are not expected to agree positionally.
13. **`--include`/`--exclude` cannot clear a configured list.**
    `src/main.rs:359-368` falls back to config on an empty CLI vec. Deliberate
    but undocumented; clearing needs a distinct flag, not a reinterpretation of
    the empty list.
14. **`collapse_roots` canonicalization is best-effort.**
    `src/main.rs:1745-1754` delegates to `traverse::collapse_outermost`, which
    keeps a root's own spelling when it does not resolve, so a missing or
    unresolvable root passes through unvalidated. The engine's own
    `collapse_roots` (`src/cleanup.rs:4216`) is the fail-closed one and is what
    actually guards the boundary. Confirm the permissive version in `main.rs` is
    understood to be a *pre*-pass, and that the `sort()` at `src/main.rs:1501` is
    understood to be *required* by the containment filter at `:1546`.
15. **Explicit `ROOT` skips `policy::resolve`.** `src/main.rs:1307-1317` never
    calls it (only `Maintenance` with a configured root does, `main.rs:1328-1334`), so the exists/is-a-directory/
    is-not-a-symlink checks at `src/policy.rs:32-41` never run for `clean ROOT` —
    a promise `src/cli.rs:739-741` makes while naming a different layer. The
    engine's own validation (`src/cleanup.rs:4196`) is what actually holds
    the line there.
16. **`main.rs` is almost untested.** Fourteen inline tests here; 28 in `output.rs`; 13 in
    `report.rs`. The machine contract *is* pinned by `tests/cli_contract.rs`
    (§10), so the gap is specifically the *orchestration* decisions — which arm a
    given invocation reaches, what report the `clean --full` cleanup writes, and
    the two hand-built `update` documents.
17. **The progress-clear ordering is untested and recorded as such.**
    `src/main.rs:538-541` clears the bar before the fallible cleanup call, and
    the ordering is unreachable from the suite: the bar only draws on an
    attended terminal, and the failing-cleanup contract test passes
    `--no-progress`. C023 §11.4 records it as an open coverage gap needing a pty
    harness. See
    `plans/closure/distribution-release-update/c023-status.md`.
18. **The `EmitReport` type is asserted by a source-text check, not a
    behavioural one.** `tests/cli_contract.rs:3191-3194` asserts that
    `src/main.rs` still contains the string `"enum EmitReport"`. That is the
    repository's own §4 lesson in miniature: the test proves the type is still
    spelled that way, not what any call site does. Renaming the enum breaks the
    test, but keeping it while every scan call passes `EmitReport::Yes` leaves
    it green. No cleanup call site passes `EmitReport::No`; `clean --full`
    dispatches directly to `run_cleanup` (`src/main.rs:110-115`). A behavioural
    assertion of Full-cleanup output is still absent; pinning the dispatch would
    only be a source-level composition check, not an output test.
