# CLI — argument parsing, invocation intent, and the cargo subcommand shim

> Component deep dive · part of the [architecture overview](overview.md)
> **Status:** the dead public API noted in §4.1 (`absolutize_root_for_test`) was
> reviewed and **kept** — removing `pub` from a crates.io-published crate is a
> semver-visible change. See [overview §10.1](overview.md).
>
> **M019 / ADR 008 §4b.** The **root is the canonical cleanup front door**.
> `cargo cleanme` is the maintenance scope, `cargo cleanme ROOT` is a bounded
> root, and `cargo cleanme --full` is the Full cleanup. The `clean` subcommand
> survives as a **hidden alias** with the same intent. See §2.4 and §2.5.
>
> **M014 / ADR 006.** Bare invocation is anchored to the working directory,
> `scan` demands an explicit scope selector, and `-i` opens a selection
> session. **M017 / ADR 007.** Scoped proof is the default; M016's
> `--partitioned` flag was removed before publication and has no alias
> (`src/cli.rs:1707`).
>
> **The root `long_about` was rewritten by C040.** It used to say that
> *"`cargo cleanme scan` with no ROOT is the full read-only machine
> reconciliation"* — since M014 that shape is a **usage error**, `scan`
> requiring one of ROOT / `--known` / `--all` (`src/cli.rs:136-138`). The
> `long_about` at `src/cli.rs:102-119` now says that `scan` **needs a scope**,
> and that `--all` is the full read-only machine reconciliation
> (`src/cli.rs:32-35`). The manpage is generated from the same `long_about`,
> so the help output and the manpage can no longer disagree. See §2.1.

`src/cli.rs` is 2976 lines: 1039 production, 1937 inside an inline
`#[cfg(test)]` module beginning at `src/cli.rs:1040-1041`. It is the entire
user-facing contract of the binary — the clap command model, the
resolved-invocation model, the shim that makes `cargo cleanme …` parse at all,
and the lexical path helper that lets a relative `ROOT` reach the cleanup
safety boundary.

---

## 1. Responsibility

`cli.rs` owns four things: the **command model** (`Cli`, `Command`,
`ConfigCommand`, `OutputFormat`); the **resolved-invocation model**
(`CleanupScope`, `ScanIntent`, `CleanupOverrides`, `CleanupRequest`,
`Invocation`, `Cli::invocation`, `clean_mode`, `merged_clean_mode`); **argv
normalization** (`normalize_cargo_argv`, `src/cli.rs:901`, launch context
`launched_by_cargo` `src/cli.rs:933`), which undoes Cargo's
external-subcommand argv injection; and **scan-root absolutization**
(`absolutize_root` `src/cli.rs:951`, `absolutize_against` `src/cli.rs:968`,
`absolutize_root_for_test` `src/cli.rs:985`, shared worker `absolutize_relative`
`src/cli.rs:999`).

The resolved-invocation model exists so that "no subcommand" is an *explicit*
Routine cleanup intent rather than a fallthrough. Before M012A, `main.rs`
matched `None => run_scan(None, false, …)`, and that one line decided what the
front door meant. Now the decision is data: `Cli::invocation()` maps argv onto
exactly one of **five** `Invocation` values, and `main.rs:99-114` dispatches on
that value alone. A bare invocation and `clean` with no scope selector produce
the *same* `CleanupRequest` (`src/cli.rs:294-306` and `src/cli.rs:294-306`),
so they cannot drift apart in root selection, policy, proof, or reporting.

What it deliberately does **not** do:

- **No policy interpretation.** `clean` carries `known`/`full`/
  `min_reclaimable_bytes`/… as raw fields; the Routine-vs-Full decision lives in
  `policy::resolve`, called from `main.rs:1180-1184` (maintenance scope) and
  `main.rs:1580-1583` (scan scope).
- **No filesystem discovery.** The only filesystem call is
  `std::env::current_dir()` (`src/cli.rs:749-755`); there is no `exists`, `is_dir`,
  or `read_dir`. Root existence/directory/symlink checks are later layers' job
  — e.g. `src/discovery.rs:554` refuses a symlinked scan root.
- **No config loading.** `Cli` holds `config: Option<PathBuf>`
  (`src/cli.rs:40`) and resolves a *path reference*, not a policy:
  `main.rs:89` hands it to `config::ConfigPathResolver::new(cli.config.clone())
  .path()?` (`src/config.rs:71-88`), which returns the override verbatim or
  derives the platform config dir via `ProjectDirs` and appends `config.toml`.
  `cli.rs` never calls it.
- **No exit-code handling.** It never touches `std::process::exit`.

**It is no longer a leaf module.** `src/cli.rs:1-4` imports
`crate::cleanup::{CleanMode, CleanupSelection}`, `clap::{Parser, Subcommand}`,
`std::ffi::OsString`, and `std::path::{Component, Path, PathBuf}`. M012A
collapsed the three parallel mode taxonomies (two CLI booleans plus an enum)
into `cleanup::CleanMode`, which is the enum the cleanup engine already
executes on; M014 added `cleanup::CleanupSelection` for the same reason — the
working-directory anchor is a *cleanup* concept, so it is defined once, next
to the engine that has to honour it. That is a deliberate coupling and it is
worth being honest about what it costs: `cli.rs` can no longer be reviewed in
complete isolation from `cleanup.rs`. The gain is that a fourth mode, if one is
ever added, has exactly one definition site instead of three, and `cli.rs`
cannot name a mode the engine does not implement. `cleanup` does not depend on
`cli`, so the dependency is one-way.

---

## 2. The command surface

### 2.1 Global options on `Cli` (`src/cli.rs:38-138`)

`config`, `no_progress`, `stats`, `format`, `verbose`, and `interactive` are
`global = true`, so each is accepted before *or* after the subcommand name.
`--dry-run` and the hidden `--dryrun` at the root are **not** global: a blanket
`global = true` collides with `update --dry-run`'s own argument id, so the two
have to be reconciled deliberately rather than by making one of them
disappear.

That is why `invocation()` re-reads the root flag on the `Update` arm
(`src/cli.rs:416-423`) and *merges* it on the `Clean` arm
(`src/cli.rs:442-460`) rather than trusting clap to have done it. Being
non-global used to mean **silently discarded**: clap happily accepts
`cargo cleanme --dry-run clean ROOT` — the spelling Cargo itself passes — and
the `Clean` arm read only its *own* three flags, so the mode fell through to
`Execute` and a real `cargo clean` ran, reported `status=ok`, and exited 0. A
dry run that deletes and confirms everything was fine is the worst failure mode
this tool has.

Because clap cannot make a root flag mutually exclusive with a subcommand's
flags, `--dry-run` plus `clean --cargo-preview` reaches `invocation()` together.
It resolves to `Simulate` (`src/cli.rs:622-632`): simulation is the mode that
spawns no Cargo process at all, and a user who asked for it before the
subcommand must not be handed a Cargo invocation instead. It is resolved *before*
`clean_mode`, so that function's `debug_assert!` keeps its premise — clap really
does reject conflicting mode flags *on the subcommand*.

**The root's cleanup flags are not global.** M019 moved the cleanup surface to
the root: `--full` (`src/cli.rs:45-50`), the ROOT positional
(`src/cli.rs:51-58`), and the seven policy overrides
(`src/cli.rs:59-88`) are all declared on `Cli` **without** `global = true`.
They are therefore accepted only *before* a subcommand name, which is exactly
what "the root is the front door" means: `cargo cleanme --full` and
`cargo cleanme --include 'glob' ROOT` are root spellings, and the hidden
`clean` alias carries its own copies as hidden flags
(`src/cli.rs:272-283`).

| Flag | Short | Type | Default | Maps to |
|---|---|---|---|---|
| `--config <CONFIG>` | — | `Option<PathBuf>` | `None` | `ConfigPathResolver::new` → `main.rs:89` |
| `--no-progress` | — | `bool` | `false` | `progress::should_show_progress(..)` → `main.rs:1902`, `main.rs:535` |
| `--stats` | — | `bool` | `false` | `discover_manifests_with_attribution(.., options.stats)` `main.rs:1915-1919`; the `stderr_line` stats blocks at `main.rs:2328-2342`, `main.rs:759-774` |
| `--format <FORMAT>` | — | `OutputFormat` (value enum) | `human` | selects `output::scan` / `output::cleanup` / `report::render` → `main.rs:2211-2216`, `main.rs:1642-1648`, `main.rs:2223-2226`, and the log arm → `main.rs:2217-2222`, `main.rs:1649-1653` |
| `--verbose` | — | `bool` | `false` | the detailed human surface → `report::HumanOptions::verbose()` at `main.rs:1693`, chosen by `human_options` (`main.rs:1688-1697`); the JSON document and the log line are identical with and without it (`src/cli.rs:145-153`) |
| `--dry-run` | — | `bool` | `false` | `CleanMode::Simulate` for a bare invocation *and* for `clean` / `update`, whichever side of the subcommand it was given on |
| `--dryrun` (hidden) | — | `bool` | `false` | same, as a compatibility alias |
| `-i`, `--interactive` | `-i` | `bool` | `false` | `CleanupRequest::interactive` (`src/cli.rs:392`, set at `src/cli.rs:605`) → read at `main.rs:410`; the session itself is `interactive::run_interactive` (`main.rs:870`) |
| `--full` | — | `bool` | `false` | `CleanupScope::Full` (`src/cli.rs:567`); conflicts with the ROOT positional (`src/cli.rs:49`) |
| `ROOT` (positional) | — | `Option<PathBuf>` | `None` | `CleanupScope::Root(root)` (`src/cli.rs:583`); conflicts with `--full` (`src/cli.rs:57`) |
| `--min-reclaimable-bytes <N>` | — | `Option<u64>` | `None` | `CleanupOverrides::min_reclaimable_bytes` (`src/cli.rs:356`) |
| `--older-than <SECONDS>` | — | `Option<u64>` | `None` | `CleanupOverrides::older_than` (`src/cli.rs:543-546`) |
| `--include <GLOB>` | — | `Vec<String>` | empty | `CleanupOverrides::include` (`src/cli.rs:543-546`) — repeatable |
| `--exclude <GLOB>` | — | `Vec<String>` | empty | `CleanupOverrides::exclude` (`src/cli.rs:543-546`) — repeatable |
| `--profile <NAME>` | — | `Option<String>` | `None` | `CleanupOverrides::profile` (`src/cli.rs:543-546`) |
| `--package <SPEC>` | — | `Option<String>` | `None` | `CleanupOverrides::package` (`src/cli.rs:547`) |
| `--cargo-preview` | — | `bool` | `false` | `CleanMode::CargoPreview` (`src/cli.rs:1345-1346`); conflicts with the root's own `--dry-run` / `--dryrun` (`src/cli.rs:1345`) |
| `--help` / `-h` | `-h` | clap built-in | — | clap help path |
| `--version` / `-V` | `-V` | clap built-in (from `version`, `src/cli.rs:100`) | — | `cargo-cleanme 0.2.18` |

**`--verbose` is a rendering shape, not a mode.** It is `global = true`
(`src/cli.rs:60`), so every report-producing subcommand honours it, and it
collides with no existing argument id. Its doc comment (`src/cli.rs:53-59`) is
the contract: the detailed human surface — every workspace considered
(including the ones that were skipped), the scope census, the per-phase
counters, the diagnostic detail — against a default surface that names only
what the run acted on.

**It changes the *human* format only.** The flag is lifted into `RunOptions`
(`main.rs:94`) and consumed at the human render call sites
(`main.rs:1670`, `main.rs:2238`) and by the progress renderer
(`main.rs:536`, `main.rs:844`, `main.rs:1903`); it never reaches
`output::scan`, `output::cleanup`, or `output::log::*`. The JSON document and
the log line are byte-identical with and without it — pinned by
`the_machine_contract_is_identical_with_and_without_verbose`
(`tests/cli_contract.rs:5123`), which drives both formats with and without the
flag and compares stdout and the exit code.

**Two short forms exist, and only one of them is global.** `-i` is the global
`--interactive` (`src/cli.rs:85-86`); `-a` is the `scan`-only short for `--all`
(`src/cli.rs:145-151`). Clap's own `-h`/`-V` complete the set. The root command has
no other short form.

`--config` (`src/cli.rs:123-125`) says to use that file instead of the
platform default. The `--stats`
help text asserts the contract it must keep: *"Never changes deterministic
stdout"* (`src/cli.rs:130`).

`command: Option<Command>` (`src/cli.rs:154-168`) is **optional**, and that is
load-bearing: a bare invocation parses successfully and produces
`Invocation::Cleanup(CleanupRequest { scope: CleanupScope::Maintenance, mode:
Execute, .. })` (`src/cli.rs:449-460`), pinned by
`bare_invocation_is_routine_execute_maintenance_not_scan`
(`src/cli.rs:2041`). That test's doc comment names the exact production code it
guards: before M012A, `Cli::command` being `None` sent `main.rs` to
`run_scan(None, false, …)`.

> **The root `long_about` was rewritten (C040).** It used to advertise
> "`cargo cleanme scan` with no ROOT is the full read-only machine
> reconciliation". The `ArgGroup` at `src/cli.rs:242-246` makes that shape a usage
> error, and `scan --all` (`src/cli.rs:145-151`) is the canonical Full spelling.
> The text now says that `scan` **needs a scope** (`cli.rs:390-393`), so the
> help output, the manpage, and the parser agree. This discharges C036's D1;
> the behaviour, the group, and the test that pins it (`cli.rs:1351`) were
> always correct. M019 extended the same text to name the canonical cleanup
> spellings (`cli.rs:16-31`).

### 2.2 `scan` (`src/cli.rs:390-408`)

> **M014.** `scan` with no selector is **no longer Full**. It is a usage error.
> Full now requires an explicit `-a`/`--all`, because bare `cargo cleanme` is
> anchored to the working directory (ADR 006) and the machine-wide
> reconciliation — the only operation that may expire learned roots — must not
> sit one keystroke away from the front door.

| Token | Kind | Notes |
|---|---|---|
| `[ROOT]` | optional positional `Option<PathBuf>` | Doc-commented and rendered in the manpage. Passed **raw** (not absolutized) to `policy::resolve` as `ScanRequest.cli_root` → `main.rs:1580-1584` |
| `--known` | `bool` | Routine read-only inventory |
| `-a`, `--all` | `bool` | Full machine reconciliation. The canonical Full selector |
| `--full` (hidden) | `bool` | Historical spelling of `--all`; retained as a hidden alias |

**Exactly one selector is required**, expressed as a
`clap::ArgGroup::new("scan-scope").required(true).args(["root", "known", "all", "full"])`
on the variant (`src/cli.rs:136-138`). The rendered usage line reads
`cargo-cleanme scan [OPTIONS] <ROOT|--known|--all|--full>`.

The `ArgGroup` is not decoration. The obvious spelling —
`required_unless_present_all = ["root", "full"]` on `--all` — **does not work
for a positional**: `scan /tmp` still failed with `MissingRequiredArgument`,
because a positional ROOT does not register as "present" for that check in
clap 4. The group also makes the selectors mutually exclusive as a consequence
of the same declaration, so the conflict rules cannot drift from the requiredness
rules — `scan /tmp --known`, `scan --known --all` and `scan --all --full` are
all rejected by one declaration.

`cli.rs` cannot consult `scan.root`, so it cannot narrow the canonical
reconciliation command by accident — `policy::resolve` returns
`ScanScope::Global` before it ever looks at configuration
(`full_resolution_ignores_a_configured_root`, `src/policy.rs:955`). `Cli::invocation`
turns the three shapes into `ScanIntent::Full` / `Explicit(root)` /
`Maintenance` at `src/cli.rs:250-261`.

### 2.3 `config` (`src/cli.rs:123-126`) → `ConfigCommand` (`src/cli.rs:227-306`)

A container with no options of its own, only a required nested subcommand.

| Sub-subcommand | Handler | Notes |
|---|---|---|
| `config path` | `stdout_line(&escaped_path(path))` → `main.rs:263` | prints the *resolved*, escaped, **unbounded** path (`src/main.rs:1528`), so `config path` and `--config X config path` can differ and a long path is never cut to the report's 200-character limit; `sanitize_path_text` (`src/main.rs:1501`) keeps bounded reports from splitting an escape token. Pinned by `config_path_prints_a_long_path_without_truncation` (`tests/cli_contract.rs:5551`) and the unit test at `src/main.rs:3139` |
| `config show` | `config::show(&config::load_or_create(path)?)` → `main.rs:267` | creates the file if absent |
| `config edit` | `editor::resolve_editor()`, spawn, re-validate → `main.rs:274-325` | two fail-closed checks live here, not in `cli.rs` |

`ConfigCommand` is `Copy` (`src/cli.rs:298`), so `Cli::invocation` hands it over
by value (`src/cli.rs:449`) and `main.rs:101` matches on it directly.

There is no `config init`: the variant does not exist. Asserted twice —
`src/cli.rs:2561-2563` and `src/cli.rs:2826`.

### 2.4 `clean` — now a hidden alias (`src/cli.rs:271-283`)

> **M019 / ADR 008 §4b.** The `clean` subcommand is **hidden**
> (`#[command(hide = true)]` at `src/cli.rs:271`) and the **root is the
> canonical spelling**. `cargo cleanme` is the maintenance scope,
> `cargo cleanme ROOT` is a bounded root, `cargo cleanme --full` is the Full
> cleanup. `cargo cleanme clean …` remains accepted and produces the same
> intent.

The two orchestration selectors, the advanced policy flags, and the three clean
modes are disjoint sets by construction.

| Token | Kind | Default | Conflicts with | Maps to |
|---|---|---|---|---|
| `[ROOT]` | optional positional (hidden) | `None` | `--known`, `--full` | `CleanupScope::Root` → `cli::absolutize_root` → `main.rs:1311` |
| `--known` | `bool` (visible) | `false` | ROOT, `--full` | `CleanupScope::Maintenance` → `policy::resolve` → `main.rs:1180-1184` |
| `--full` | `bool` (hidden) | `false` | ROOT, `--known` | `CleanupScope::Full` → learned roots (`main.rs:1185-1262`), per-root coverage (`main.rs:1265-1291`), coverage verdict (`main.rs:1153-1171`) |
| *(no selector)* | — | — | — | `CleanupScope::Maintenance`, identical to bare invocation (`src/cli.rs:585-588`) |
| `--min-reclaimable-bytes <N>` | `Option<u64>` (hidden) | `None` → `config.cleanup.policy.min_reclaimable_bytes` | — | `CleanupOverrides.min_reclaimable_bytes` → `CleanupPolicy.min_reclaimable_bytes` via `.unwrap_or(configured…)` → `main.rs:361-363` |
| `--older-than <SECONDS>` | `Option<u64>` (hidden) | `None` → `config.cleanup.policy.min_inactive_seconds` | — | `CleanupPolicy.min_inactive_seconds` via `.or(configured…)` → `main.rs:364-365` |
| `--include <GLOB>` | `Vec<String>`, repeatable (hidden) | empty → `config.cleanup.policy.include` | — | `CleanupPolicy.include` → `main.rs:365-369` |
| `--exclude <GLOB>` | `Vec<String>`, repeatable (hidden) | empty → `config.cleanup.policy.exclude` | — | `CleanupPolicy.exclude` → `main.rs:392` |
| `--profile <NAME>` | `Option<String>`, `NonEmptyStringValueParser` (hidden) | `None` | `--package` | `CleanupSelector::Profile` → `main.rs:488-497` |
| `--package <SPEC>` | `Option<String>`, `NonEmptyStringValueParser` (hidden) | `None` | `--profile` | `CleanupSelector::Package` → `main.rs:488-497` |
| *(no mode flag)* | — | — | — | `CleanMode::Execute` |
| `--dry-run` | `bool` (visible) | `false` | `--cargo-preview`, `--yes`, `--dryrun` | `CleanMode::Simulate` |
| `--cargo-preview` | `bool` (hidden) | `false` | `--dry-run`, `--yes`, `--dryrun` | `CleanMode::CargoPreview` |
| `--yes` (hidden) | `bool` | `false` | `--dry-run`, `--cargo-preview`, `--dryrun` | nothing — Execute is already the default |
| `--dryrun` (hidden) | `bool` | `false` | `--dry-run`, `--cargo-preview`, `--yes` | `CleanMode::Simulate` |

- **The root carries the same policy flags, and they are not global.** The root
  declares `--min-reclaimable-bytes`, `--older-than`, `--include`, `--exclude`,
  `--profile`, `--package`, and `--cargo-preview` itself
  (`src/cli.rs:101-122`), so `cargo cleanme --include 'glob' ROOT` is a root
  spelling rather than a `clean` spelling. The advanced flags are *not*
  `global = true`, so they are accepted only before a subcommand name; a
  `scan`/`config`/`update` invocation that carries one is a **usage error**
  (`reject_cleanup_flags_for`, `src/cli.rs:620-622`), never a silently
  discarded flag.
- **`--include`/`--exclude` replace, they do not merge.** An empty CLI vector
  selects the config value wholesale; a non-empty one *replaces* it
  (`main.rs:586-595` are `if … is_empty() { configured.clone() } else { cli }`,
  not an append). Adding one `--include` silently drops every configured one.
- **The numeric/glob flags fall through to config, not to a hardcoded
  default.** `cli.rs` declares no `default_value` for them, so a change to a
  `CleanupPolicy` default belongs in `config.rs`, not here.
- **`--profile`/`--package` are not free-standing.**
  `NonEmptyStringValueParser` rejects an empty value at parse time, and their
  mutual exclusion is enforced by clap (`src/cli.rs:114-118`).

**The root and `clean` are one intent, merged.** `cleanup_request`
(`src/cli.rs:517-607`) folds the root's flags and the alias's flags into one
`CleanupRequest`:

- **A value given at the root wins**; a value given on `clean` is used when the
  root did not supply one (`merge_one`, `src/cli.rs:842-849`; `merge_many`,
  `src/cli.rs:852-860`).
- **The same override at both levels is a usage error**
  (`duplicate_override`, `src/cli.rs:710-716`). Silently preferring one of two
  values is the discarded-flag failure mode ADR 008 §3 exists to prevent.
- **The scope selectors are exclusive too**: `--full` at both levels, ROOT at
  both levels, and `--cargo-preview` at both levels are each a duplicate
  (`src/cli.rs:520-528`). Boolean duplicates are rejected by `duplicate_flag`
  (`src/cli.rs:720-726`), which says only that the flag was given at two
  levels; value-bearing duplicates keep `duplicate_override`'s "two values are
  ambiguous" wording (`src/cli.rs:710-716`) because only a value can be
  ambiguous. The unit test at `src/cli.rs:1955` keeps the distinction.
- **A simulation at either level wins over a Cargo preview at either level**
  (`merged_clean_mode`, `src/cli.rs:692-702`): `--dry-run` says "invoke no
  `cargo clean` at all"; a Cargo preview does invoke one.
- **`clean --known` and `--full` are mutually exclusive** (`src/cli.rs:506-516`,
  `src/cli.rs:518-520`) — a Full scope and `--known` select different scopes.

**A directory whose name collides with a subcommand name is read as that
subcommand.** The ROOT positional is declared on the root
(`src/cli.rs:93-100`) and clap resolves a bare token that names a subcommand to
that subcommand, so `cargo cleanme scan` is the `scan` subcommand, not a
directory called `scan`. The doc comment says so explicitly and points at the
escape: spell such a directory `./scan`.

> **`--full` is now a root-level flag.** `cargo cleanme --full` is the
> canonical Full cleanup spelling (ADR 008 §4b, accepted 2026-10-21), and
> `cargo cleanme clean --full` remains accepted as a hidden alias
> (`src/cli.rs:175-176`). The root's `--full` conflicts with the root's ROOT
> positional (`src/cli.rs:91`, `src/cli.rs:99`), so the pair is a clap usage
> error rather than a silent precedence.

### 2.5 The three modes, and the two functions that map them

```rust
pub fn clean_mode(dry_run: bool, cargo_preview: bool, dryrun_legacy: bool) -> CleanMode {
    debug_assert!(
        !((dry_run || dryrun_legacy) && cargo_preview),
        "clap rejects conflicting mode flags before this mapping runs"
    );                                                  // src/cli.rs:347-353
    if dry_run || dryrun_legacy {
        CleanMode::Simulate
    } else if cargo_preview {
        CleanMode::CargoPreview
    } else {
        CleanMode::Execute
    }
}
```

This is the **single-level** mapping: one level's three mode flags onto one
mode. It is used where clap has already rejected the conflicting pair, so the
`debug_assert!` premise holds.

M019 added a second mapping, `merged_clean_mode`
(`src/cli.rs:692-702`), because the root and the `clean` alias each carry
their own mode flags and a combination across the two levels is reachable:

```rust
fn merged_clean_mode(root: (bool, bool, bool), clean: (bool, bool, bool)) -> CleanMode {
    let (root_dry_run, root_cargo_preview, root_dryrun_legacy) = root;
    let (clean_dry_run, clean_cargo_preview, clean_dryrun_legacy) = clean;
    if root_dry_run || root_dryrun_legacy || clean_dry_run || clean_dryrun_legacy {
        CleanMode::Simulate
    } else if root_cargo_preview || clean_cargo_preview {
        CleanMode::CargoPreview
    } else {
        CleanMode::Execute
    }
}
```

**A simulation at either level wins over a Cargo preview at either level.**
`--dry-run` says "invoke no `cargo clean` at all"; a Cargo preview does invoke
one. The single-level `clean_mode` keeps its stricter contract, because there
clap has already rejected the combination.

`Cli::invocation` calls `merged_clean_mode` for the bare front door
(`src/cli.rs:592-603`) and for the `clean` alias (`src/cli.rs:592-603`).
`cleanup.rs`'s inline test asserts the mapping against the stable labels rather
than against a `Default` (`cli_modes_map_to_preview_simulate_execute`,
`src/cleanup.rs:6347`).

Three properties are load-bearing:

1. **Execute is the `else` branch, not a flag.** `--yes` is accepted and
   deliberately *not* bound in `Cli::invocation` (`src/cli.rs:424-427`): it used
   to be the only way to ask for Execute, so accepting it keeps scripts working
   while printing nothing. That is the whole reason the `try_parse_normalized_from`
   caller and the alias test exist.
2. **`--dry-run` and `--dryrun` are the same mode, `--cargo-preview` is a
   different one.** Simulation spawns nothing; Cargo preview runs the same
   complete proof and then hands the decision to Cargo. Collapsing them would
   have been the ergonomic fix and would have lost the one property an operator
   debugging a gate needs.
3. **The conflicting pairs are rejected by clap, not by precedence.** All six
   mode-flag pairs are `conflicts_with_all` declarations, asserted in
   `cleanup_modes_default_to_execute_and_expose_cargo_preview`
   (`src/cli.rs:2415`). The *cross-level* combinations are not a clap concern,
   which is why `merged_clean_mode` has no `debug_assert!`.

`CleanMode` has **no `Default`** (`src/cleanup.rs:28-39`), and `CleanReport` does
not derive one either (`src/cleanup.rs:456-460`). That is the structural guard
against a future call site inheriting the weaker mode by accident: every report
states its mode in full.

### 2.6 `update` (`src/cli.rs:417-429`)

Exactly one option: `--dry-run` (`bool`) → `update::update(dry_run)` at
`main.rs:170`, which also selects between the `update_json_stream` document
and the human lines at `main.rs:210-235`. Its long doc comment (`src/cli.rs:212-219`)
is the provenance/safety contract — registry is the version authority, the tag
is constructed not scraped, `.sha256` must verify, the binary must self-identify
as the target version, and a Cargo-managed install is refused. That comment is
reproduced verbatim in `man/cargo-cleanme-update.1`, so editing it changes
generated documentation.

`update --dry-run` is *unrelated* to cleanup `--dry-run` and is not routed
through `clean_mode`. It resolves and reports a plan without acquiring or
replacing bytes; `update_keeps_its_own_dry_run_meaning` pins that it still
parses and reaches `Invocation::Update`.

It is, however, **not** immune to the root-level flag: the arm ORs the two
(`src/cli.rs:416-423`), so `cargo cleanme --dry-run update` is also a plan-only
run. The same discarding bug reached this arm by the same route; whether a
replacement actually committed could not be exercised in the sandbox that found
it, so it is fixed by construction and by test rather than by observation.

**A cleanup flag handed to `update` is a usage error.**
`reject_cleanup_flags_for("update")` (`src/cli.rs:416-420`) rejects `--full`,
ROOT, and the seven policy overrides before the arm runs. `update` is
read-only; discarding the flag would look exactly like it was honoured.

### 2.7 `OutputFormat` (`src/cli.rs:6-14`)

`#[derive(clap::ValueEnum)]`, `#[default] Human`:

| Variant | Spelling | Downstream effect |
|---|---|---|
| `Human` (default) | `human` | `report::render` / `CleanReport::render` on stdout (`main.rs:2225`, `main.rs:1667-1678`); inline progress also permitted (`main.rs:534-536`, `main.rs:1901-1903`); the `state generation last_full_at=…` line prints **only** under `--verbose` (`main.rs:744-753`) |
| `Json` | `json` | exactly one line of `output::scan` / `output::cleanup`, or the `update_json_stream` document (`main.rs:210-214`) |
| `Log` | `log` | one bounded ASCII `key=value` line per report (`output::log::*`, `main.rs:2218-2222`, `main.rs:1650-1653`); **not** a machine contract — the doc comment says so at `src/cli.rs:1450-1452` |

`--format` is orthogonal to `--stats`: `--stats` always writes to stderr
(`main.rs:755-774`, `main.rs:2326-2343`) and never changes stdout. Pinned end to end by
`json_scan_is_one_versioned_document_and_stats_stay_on_stderr`
(`tests/cli_contract.rs:519`), which asserts `plain.stdout == with_stats.stdout`.

`--format` is orthogonal to `--verbose` in the same way: the flag changes the
*human* projection only. The `Json` and `Log` rows above are unaffected by it —
the JSON document and the log line are byte-identical with and without
`--verbose`. Within the human row the flag selects between two shapes, and
the difference is visible on the surface: the `combined roots …` preamble
(`main.rs:1667-1675`) and the `state generation last_full_at=…` line
(`main.rs:744-753`) belong to the verbose shape only, and the quiet shape
prints the report alone (`main.rs:1677`).

`log` is opt-in and never inferred: a non-TTY stdout does not select it
(`format_log_parses_globally`, `src/cli.rs:2536`). The `config` subcommand
**rejects** `--format json` outright rather than emitting non-JSON on stdout
(`main.rs:237-241`).

### 2.8 M012A: what moved, and what stayed

| 0.1.x spelling | Post-M012A spelling | Same behaviour |
|---|---|---|
| `cargo cleanme` (read-only Routine scan) | `cargo cleanme scan --known` | yes |
| `cargo cleanme scan --full` | `cargo cleanme scan --all` | yes (M014 made the selector explicit) |
| `cargo cleanme clean R --dry-run` (Cargo preview) | `cargo cleanme clean R --cargo-preview` | yes |
| `cargo cleanme clean R --dryrun` (simulation) | `cargo cleanme clean R --dry-run` | yes |
| `cargo cleanme clean R --yes` (execute) | `cargo cleanme clean R` | yes |
| `cargo cleanme clean --full` | `cargo cleanme --full` | yes (M019 made the root the canonical spelling; `clean --full` stays a hidden alias) |
| `cargo cleanme clean R` | `cargo cleanme R` | yes (M019 moved the ROOT positional to the root) |

What is **not** an alias: the `scan` front door. `scan` now requires an
explicit selector; `scan --known` is the Routine inventory and `scan --all` is
the Full reconciliation. `scan --full` survives as a hidden alias for `--all`,
and `hidden_full_alias_is_not_advertised_in_scan_help`
(`src/cli.rs:1528`) asserts the alias does not appear in `scan --help`, so a
reader of the help text is never offered two spellings for one operation.

Since M014 the bare front door also *changed meaning*: it is no longer "the
0.1.x read-only scan". It is a Routine **Execute** cleanup, anchored to the
working directory. `cargo cleanme scan --known` is the read-only counterpart.
Since ADR 009 the scope itself has grown to include the operator's position:
the working directory joins the maintenance scope when the Routine scope does
not already reach it, so a bare run cleans what is under it. The CLI's own
contribution is still only the `CleanupScope::Maintenance` variant — the scope
rule lives in `main.rs`, not here (`src/main.rs:1564-1569`).

---

## 3. Argv normalization

### 3.1 Why it is needed

Cargo executes an *external subcommand* by locating `cargo-cleanme` on `PATH`
and invoking it with the subcommand name injected as the **second** argv
element, so `cargo cleanme scan /x` reaches the process as:

```text
argv[0] = "cargo-cleanme"   (path Cargo resolved, may be anything)
argv[1] = "cleanme"         (injected by Cargo)
argv[2] = "scan"
argv[3] = "/x"
```

clap's first positional is the subcommand name, so it would try to match
`cleanme` against `scan`/`config`/`clean`/`update` and fail. Since M019 `cleanme`
is also a legal ROOT positional, so the doc comment at `src/cli.rs:882-932`
identifies the injected token by **launch context, not spelling**: Cargo
exports `CARGO` to an external subcommand, a direct invocation does not, and
`cargo run` also exports it — so `launched_by_cargo` (`src/cli.rs:933-938`)
requires `CARGO` set and `CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH` and
`CARGO_PKG_NAME` all absent. Failing to strip is the conservative direction: it
leaves `cleanme` as a bounded ROOT rather than silently widening it.

### 3.2 The algorithm, quoted

```rust
pub fn normalize_cargo_argv(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    normalize_cargo_argv_with(args, launched_by_cargo())
}

pub fn normalize_cargo_argv_with(
    args: impl IntoIterator<Item = OsString>,
    launched_by_cargo: bool,
) -> Vec<OsString> {
    let mut argv: Vec<OsString> = args.into_iter().collect();
    if launched_by_cargo && argv.len() >= 2 && argv[1] == CARGO_EXTERNAL_TOKEN {
        argv.remove(1);
    }
    argv
}                                    // src/cli.rs:900-921; launched_by_cargo :933-938
```

1. **Collect** the whole iterator into a `Vec<OsString>`. It must own the
   buffer because the next step mutates it; `args_os()` is only an iterator.
2. **Guard on length.** `argv.len() >= 2` means a bare invocation
   (`["cargo-cleanme"]`) returns unchanged; `args_os()` always yields at least
   argv[0], so a no-argument invocation can never be mistaken for an injected
   one.
3. **Strip exactly one token, at index 1, only when `launched_by_cargo` is true
   and the token equals the literal `cleanme`.** The comparison is `OsString ==
   &str`, a byte-exact match on a single name. `argv[0]` — the resolved
   executable `Path`, which Cargo sets to whatever it found and which on Windows
   carries an `.exe` suffix — is never inspected, compared, or removed. Index 1
   is the only position considered.

Everything after index 1 is left byte-for-byte alone, so `scan cleanme` keeps
its root and `clean ./cleanme --yes` keeps its path
(`later_literal_cleanme_values_are_preserved`, `src/cli.rs:2741`).

**The direct-invocation hazard is fixed (C065 D2; C036 D115).** Before
`launched_by_cargo`, the strip was unconditional on position, so a *direct*
`cargo-cleanme cleanme` lost the token and parsed as *no subcommand* — a
Routine Execute cleanup since M012A, where the user meant a bounded cleanup of
the directory named `cleanme`. The launch rule requires `CARGO` set and the
package-context variables absent; the conservative false-negative direction is
deliberate — failing to strip leaves `cleanme` as a bounded ROOT, while
stripping wrongly widens it to the machine Routine scope.
`a_direct_cleanme_root_is_never_stripped` (`src/cli.rs:2776`),
`a_direct_cleanme_root_resolves_to_an_explicit_scope` (`src/cli.rs:2797`), and
the CLI case at `tests/cli_contract.rs:394` model direct, cargo-external and
`cargo run` launches. Do not weaken the rule without accounting for the
delete.

### 3.3 The two entry points

```rust
pub fn parse_normalized() -> Self {                    // src/cli.rs:437-440
    Self::parse_from(normalize_cargo_argv(std::env::args_os()))
}

pub fn try_parse_normalized_from(                        // src/cli.rs:442-446
    args: impl IntoIterator<Item = OsString>,
) -> Result<Self, clap::Error> {
    Self::try_parse_from(normalize_cargo_argv(args))
}
```

`parse_normalized` is the **only** production parse entry point (`main.rs:17`).
It differs from `Cli::parse` in exactly one respect: `std::env::args_os()` is
piped through `normalize_cargo_argv` first. Everything else —
`#[command(name = "cargo-cleanme", version, about = …)]` at
`src/cli.rs:106-128` — is unchanged, which is why `cargo cleanme --help` and
`cargo-cleanme --help` print byte-identical text (`tests/cli_contract.rs:117`).

`try_parse_normalized_from` is the fallible, argv-injecting twin. It exists so a
caller can assert the *real* production path — normalize-then-parse — over a
synthetic argv, instead of reaching past the parser and calling
`try_parse_from` on a hand-normalized vector. It is `pub` and not
`#[cfg(test)]`, so it is public surface even though only inline tests and one
integration test consume it (`src/cli.rs:1842-1847`, `tests/cli_contract.rs:2490`).

---

## 4. Scan-root absolutization

### 4.1 The two public functions

```rust
pub fn absolutize_root(root: &Path) -> Result<PathBuf, crate::error::AppError> {
    if root.is_absolute() {
        return Ok(root.to_path_buf());
    }
    let base = std::env::current_dir().map_err(|e| crate::error::AppError::InvalidRoot {
        path: root.display().to_string(),
        reason: format!("cannot resolve current directory: {e}"),
    })?;
    absolutize_against(&base, root)
}                                                       // src/cli.rs:951-960
```

`absolutize_against` (`src/cli.rs:968-978`) wraps `absolutize_relative` and
requires an absolute result. A Windows drive-relative root such as `D:work` has
no base on the current drive when `base` sits on another drive, so it is
rejected as an `InvalidRoot` naming the ambiguity rather than returned still
relative (C065 D18; Windows tests at `src/cli.rs:2889` and `:2897`).

- An **absolute** input is returned **completely untouched** — not normalized,
  not `..`-folded, not validated.
- A **relative** input resolves against the process current directory. If
  `current_dir()` fails (deleted cwd, permission), the function now returns
  `AppError::InvalidRoot` — a usage error, exit 2. It **used to** degrade
  silently to `/`, which rewrote `clean ./p` into `clean /p`; the doc comment at
  `src/cli.rs:743-745` records that the fallback was the defect.
- The function is **purely lexical**. Beyond that `current_dir` lookup it makes
  no syscall, so it never fails on a non-existent target and can never follow a
  symlink.

`absolutize_root_for_test(base, root)` (`src/cli.rs:985-991`) is the same function
with the base injected. Its doc comment gives the reason: production uses the
current directory, tests use the helper *"to avoid mutating the process-global
current directory"* — correct, because `set_current_dir` is process-global and
races any parallel test. It is `#[doc(hidden)]` and, in the current tree, has
**no call sites**: the inline tests reach `absolutize_relative` directly for the
`..` cases and call `absolutize_root` for the cwd-based ones.

### 4.2 `absolutize_relative` — the lexical algorithm

```rust
pub(crate) fn absolutize_relative(base: &Path, relative: &Path) -> PathBuf {   // src/cli.rs:999-1038
    let mut out = if base.is_absolute() {
        base.to_path_buf()
    } else {
        PathBuf::from("/").join(base)
    };
    for component in relative.components() {
        match component {
            Component::Prefix(part) => {
                let same_drive = out.components().next().is_some_and(|first| match first {
                    Component::Prefix(existing) => {
                        existing.kind() == part.kind()
                            && prefix_names_equal(existing.as_os_str(), part.as_os_str())
                    }
                    _ => false,
                });
                if !same_drive {
                    out = PathBuf::from(part.as_os_str());
                }
            }
            Component::RootDir => {
                out.push(component.as_os_str());
            }
            Component::CurDir => {}
            Component::ParentDir => {
                // Lexical pop only: never follows symlinks. A `..` that would
                // rise above the filesystem root stays at the root; otherwise
                // it resolves against the actual caller-selected directory
                // stack without escaping it through surprising semantics.
                let _ = out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}
```

- A relative *base* is anchored at `/` first, so the output is absolute
  regardless of what it is handed. That is the invariant which makes it safe
  for the cleanup boundary.
- `CurDir` is a no-op — how `./project` becomes `<base>/project`, asserted by
  `relative_root_becomes_absolute` (`src/cli.rs:2841`).
- `ParentDir` is `PathBuf::pop` with its failure discarded via `let _ =`, so a
  `..` that would rise above the root **saturates at the root** rather than
  escaping: `absolutize_relative("/a", "../../x") == "/x"`. Intermediate `..`
  collapse lexically: `("c/../d")` against `/a/b` gives `/a/b/d`.
- `Prefix` and `RootDir` exist for Windows correctness. `Prefix` now replaces
  the accumulator only when it names a *different* drive from the accumulator
  (C065 D18): a same-drive `C:work` joins the base, while a different-drive
  `D:work` is left relative for `absolutize_against` to reject. `RootDir`
  pushes onto the accumulator. This is the only Windows-specific path code in
  the file.

### 4.3 Why absolutize at all

`clean` accepts a relative `ROOT` for ergonomics, but the cleanup layer's
authorization and ownership proof assume an absolute root. `main.rs:1307-1317` is
the whole bridge:

```rust
CleanupScope::Root(root) => {                                // main.rs:1307
    // Explicit roots stay authoritative: no omission, no fallback to
    // a smaller implicit set. The engine's strict validation reports
    // the defect as a fatal usage error.
    let absolute = cli::absolutize_root(root)?;              // main.rs:1311
    let classified = cargo_cleanme::policy::classify_cleanup_roots(vec![(
        absolute,
        cargo_cleanme::policy::RootProvenance::Explicit,
    )])?;
    Ok(ResolvedCleanup {
        roots: collapse_roots(classified.admitted),           // main.rs:1316
        …
    })
}
```

(The call site is `main.rs:1307`; the roots it produces are then classified and
collapsed, so the `roots:` field in the real code is
`collapse_roots(classified.admitted)` at `main.rs:1316`.)

The asymmetry is real: **`scan ROOT` is not absolutized.** `main.rs:1580-1584`
passes the parsed `PathBuf` straight into
`policy::resolve(ScanRequest { cli_root: root, full })`. Only the cleanup path
calls `absolutize_root`. That is defensible — scan is read-only and
`policy::resolve` is the scope authority — but "relative roots behave
identically for `scan` and `clean`" is not true, and a change to absolutization
must be reasoned about on the cleanup side only.

### 4.4 Absolutize vs canonicalize, and `collapse_roots`

`absolutize_root` is applied at `main.rs:1311`, and `collapse_roots` then
canonicalizes. The canonicalisation itself is no longer in `main.rs`: it is the
shared `traverse::resolve_root` (`traverse.rs:185-200`), and `main.rs`'s
`collapse_roots` (`main.rs:1763-1772`) keeps only the
spelling the shared collapse resolved.

| | `absolutize_root` (`src/cli.rs:951`) | `canonicalize` (`src/traverse.rs:185-200`) |
|---|---|---|
| Symlinks in the path | left intact | resolved to their targets |
| `..` | folded lexically | folded *after* symlink resolution, so it means something different |
| Non-existent path | succeeds (string work) | fails → the spelling is kept and the error is recorded on the resolved root |
| Failure mode | only `current_dir()` can fail, and it is an error | falls back to the spelling, but records the failure |

- **A symlinked relative root** is absolutized to a path still containing the
  symlink; `collapse_roots` then canonicalizes it to the target, and the two
  values genuinely differ. Downstream a symlinked *root* is refused outright by
  discovery (`src/discovery.rs:566-569`), so the divergence is caught — by a
  later layer, not by `cli.rs`.
- **A non-existent relative root** survives `absolutize_root`, then survives
  `collapse_roots` via `.unwrap_or(p)`, reaching cleanup as an absolute path
  that does not exist. Nothing in `cli.rs` rejects it.
- **A relative root containing `..` through a symlink** is the genuinely
  ambiguous case: lexical `..` and post-resolution `..` can name different
  directories. `cli.rs` picks lexical, `collapse_roots` picks resolved, and no
  test covers the disagreement.

**Where `collapse_roots` runs.** It is **not** a `run_cleanup` step any more.
`collapse_roots` is defined at `main.rs:1763-1772` and is called *inside*
`resolve_cleanup_roots`, on the admitted root set of each scope: the explicit
arm at `main.rs:1311-1316`, the configured-root arm at `main.rs:1346-1347`,
and the automatic (Routine/Full) arm at `main.rs:1609` inside
`admit_automatic`. `run_cleanup` consumes the already
collapsed `resolved.roots` (`main.rs:705` for the empty-scope check,
`main.rs:1667-1675` for the `combined roots …` preamble, which the verbose
surface prints and the quiet one does not).

That placement is deliberate and is stated in the code: C028 classifies the
**raw** candidates and collapses only the *admitted* paths, because collapsing
the canonicalized `policy.scope` set first would have resolved a symlinked root
into its target and hidden the invalid identity (`main.rs:1177-1178`).

---

## 5. Internals worth knowing

### 5.1 `parse_normalized` uses clap's own exit path

`Cli::parse_normalized` returns `Self`, not `Result<Self, clap::Error>`, because
it delegates to `Parser::parse_from` (`src/cli.rs:364-368`), which is
`try_parse_from(…).unwrap_or_else(|e| e.exit())`. On a usage error clap
**prints its own message and exits the process**; it never returns to `main()`.
There is no funnel from parse failure into `AppError`, which is visible in
`main.rs:13-39`:

```rust
fn main() {
    match run(cli) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            if format == OutputFormat::Log {
                stderr_line(&output::log::fatal(op, code));  // main.rs:29-32
            } else {
                stderr_line(&fatal_human_message(&e));       // main.rs:34
            }
            std::process::exit(2)                           // main.rs:36
        }
    }
}
```

(The real body reads `match run(cli)` at `main.rs:21` and branches on
`format == OutputFormat::Log` at `main.rs:24`; in log mode the human prose line
is replaced by one bounded `output::log::fatal` line at `main.rs:29-32`.)

The `Err` arm only ever sees an `AppError` raised *after* parsing succeeded.

**Exit-code implications.** The project contract is `0` success, `1` partial
failure or blocked scope, `2` fatal error. clap's usage-error code is also `2`
and its help/version path is `0`, so the numbers line up — by coincidence of two
independent defaults, not by design in this file. Two observable consequences:
a usage error is **not** prefixed with `cargo-cleanme: ` the way every
`AppError` message is (`main.rs:34`), so scripts parsing stderr face two
formats; and because clap exits directly, any future attempt to catch a parse
error and route it through `AppError` would be a behaviour change, not a
refactor. `try_parse_normalized_from` is the escape hatch for callers that want
a `Result` — which is why it exists alongside `parse_normalized` rather than
the latter returning a `Result` that `main()` would immediately re-bury.

### 5.2 Scope conflicts are all clap errors now

Before M012A, `cli.rs` modelled only the *pairwise* exclusions, and "ROOT or
`--known` or `--full`" was enforced at runtime as
`AppError::Config("clean requires ROOT, --known, or --full")` → exit **2**. So
`clean --known --full` was a clap usage error while bare `clean` was an
`AppError`: same exit code, different message provenance.

M012A removed that runtime rule. `clean` with no selector now resolves to
`CleanupScope::Maintenance` (`src/cli.rs:585-588`), identical to bare
invocation, so **every** scope conflict is a clap usage error and there is no
third style to remember. The price is a real behaviour change, recorded in
`CHANGELOG.md`: `cargo cleanme clean` used to exit 2 and now cleans.

`main.rs:89` still resolves the config path *before* the `match` at
`main.rs:99`, so the path is resolved for every subcommand — including
`config path`, `config edit`, and `update` — and nothing checks existence at
that point.

### 5.3 `Invocation::UsageError` is the resolver-level usage-error arm

`Invocation` has five variants (`src/cli.rs:407-425`): `Cleanup`, `Scan`,
`Config`, `Update`, and `UsageError(String)`. The last one is **reachable**:
clap parses root-level flags and subcommand flags separately, so a cross-level
conflict such as `--full clean --known` survives parsing and is rejected by
`Cli::cleanup_request`, which returns `UsageError`. (The `scan` `ArgGroup`
still guarantees one of ROOT / `--known` / `--all` at parse time.) Its doc
comment says why it exists: the compiler cannot see clap's invariants, and the
available fallbacks were wrong — defaulting to Full would silently run the
machine-wide reconciliation the flag exists to gate, and panicking would exit
101, outside the 0/1/2 contract. `main.rs` turns it into
`AppError::Config(message)` — exit 2, the same code clap uses for a usage
error — and log mode names the operation `op=usage` with `reason=config`.

---

## 6. Invariants and edge cases

1. **Parser and generated docs must agree.** Completions and manpages are
   generated from this clap model, and CI fails on drift: `generated-docs`
   (`.github/workflows/ci.yml:114-115`) runs
   `cargo run --quiet --features dev-tools --bin generate-docs -- --check`,
   comparing regenerated output against the checked-in `man/` and
   `completions/` trees. `xtask/src/main.rs:98` builds the model from
   `cargo_cleanme::cli::Cli::command()`, wrapped in a synthetic `cargo` parent
   (`xtask/src/main.rs:104-107`) so completions offer the typeable
   `cargo cleanme` spelling. **Any flag add, rename, or doc-comment edit fails
   this job until `man/*.1` and `completions/*` are regenerated.**
   *The root manpage **does** carry `src/cli.rs`'s `long_about`: the generator
   uses the model's own `long_about`, falling back to `about`, as the page
   base (`xtask/src/main.rs:151-167`). That is why the stale `long_about`
   sentence at `src/cli.rs:16-31` never reached a generated artifact and no
   drift gate ever saw it — and why C040's rewrite of the `long_about` had to
   regenerate the manpage with it.*
2. **Direct and external forms must parse identically.** Unit guard:
   `direct_and_external_forms_parse_equivalently` (`src/cli.rs:2787`), comparing
   `Invocation` equality on the parsed value. Process guard:
   `tests/cli_contract.rs:117` and `:1300`, diffing real stdout. A `PathBuf` or
   ordering-sensitive `Vec` value is where a normalization bug would hide. Since
   M012A the unit guard compares `invocation()`, not `Debug` output, so an
   `Override` value that parsed differently but rendered identically would now
   be caught.
3. **The `cleanme` strip is positional.** A new subcommand or positional that
   could legitimately be the literal string `cleanme` at index 1 would collide
   with the injection token. Only index ≥ 2 is currently reachable, which is
   why the `cleanme`-as-a-root tests pass.
4. **The `--` separator is clap's default, not a project decision.**
   `src/cli.rs` has no `trailing_var_arg` and no `allow_hyphen_values`. So the
   first `--` is consumed and all later tokens become positional values:
   `cleanme clean -- --yes` treats `--yes` as the `ROOT` path, not as a mode
   flag. (Derived from the absence of those attributes rather than an executed
   run; no test pins `--`.) The one `ArgGroup` in the file is the `scan-scope`
   group at `src/cli.rs:242-246`, and it constrains `scan`'s selectors only.
5. **Unknown flags fail closed.** Clap rejects them at parse time with exit 2
   before any filesystem or config access. No prefix-matching or
   suggestion-suppression is configured, so clap's did-you-mean output is
   available — a user-facing string that shifts with the flag set. M016's
   `--partitioned` is the worked example: it was removed before publication, so
   it is a plain unknown argument today
   (`partitioned_flag_is_gone_scoped_proof_is_the_only_behavior`,
   `src/cli.rs:2514`).
6. **Path-like values are unvalidated here.** `ROOT`, `--config`, the
   `--include`/`--exclude` globs and the `--package` spec are taken as typed. A
   value starting with `-` needs `--` or `=` (`--package=--weird`).
   `--profile`/`--package` additionally reject the empty string at parse time
   (`src/cli.rs:191`, `src/cli.rs:194`); nothing else does.
7. **Platform behaviour.** `absolutize_relative`'s `Prefix`/`RootDir` arms are
   the Windows path logic; `relative_root_becomes_absolute` (`src/cli.rs:2841`)
   mixes POSIX-only expectations (`/a/b`) with one `cfg!(windows)`-conditional
   assertion.
   Fifty-six `#[cfg(unix)]` attributes gate code in `tests/cli_contract.rs`,
   forty-four of them sitting directly on a `#[test]` function. They exist
   because those cases substitute a `#!/bin/sh` Cargo stub — a file that is not
   a Windows executable. Several of them additionally override `HOME`, which
   `directories` reads on Unix but which Windows resolves through a
   known-folder API that ignores the environment. Each `#[cfg(unix)]` carries
   the reason at the call site, so "deliberately scoped" cannot decay into
   "never executed".
8. **Threading a new flag** touches, in order: the parser field here → the
   destructuring pattern and branch in `Cli::invocation`
   (`src/cli.rs:428-460` enumerates every `Clean` field explicitly, so a new
   field is a compile error until handled) → `CleanupOverrides`
   (`src/cli.rs:278-286`) → `CleanupPolicy` / `CleanupSelector` construction at
   `main.rs:571-597`, which is also where the config fallback is decided →
   `output.rs` if it changes the machine contract, since
   `output::cleanup`/`output::scan` are the versioned `schema_version: 1`
   boundary and the overview's invariant 6 forbids letting an internal change
   reach the JSON shape implicitly.
9. **One mode, one definition site.** Adding a fourth cleanup mode must touch
   `cleanup::CleanMode` (`src/cleanup.rs:28-39`) and **both** mapping functions:
   `cli::clean_mode` (`src/cli.rs:421-433`) for the single-level case and
   `cli::merged_clean_mode` (`src/cli.rs:692-702`) for the root-plus-alias case.
   A new mode that is reachable from `clean` but not from the bare front door —
   or vice versa — is a safety bug, because those two functions are the only
   places the mapping exists.
10. **Bare invocation must never be weaker than `clean --known`.** They are the
    same `CleanupScope::Maintenance` value (`src/cli.rs:475-493`,
    `src/cli.rs:522-526`) reaching the same `run_cleanup`. A future change that
    special-cases `None` in `main.rs` would give the front door a weaker proof
    path than an explicit spelling, which is the one regression this milestone
    exists to make impossible.
11. **The working-directory anchor belongs to the maintenance spellings only.**
    Bare invocation and `clean --known` (and `clean` with no selector) resolve
    to `CleanupSelection::WorkingDirectory`; `clean ROOT` and `clean --full`
    resolve to `CleanupSelection::All` (`src/cli.rs:1493-1494`). The anchor is
    emitted **unresolved** — `cli.rs` must not do IO — and
    `CleanupSelection::admits` is fail-closed until `main.rs` resolves it
    (`src/cli.rs:1496-1504`).

---

## 7. Testing

### 7.1 Inline module: 66 `#[test]` functions

`src/cli.rs` has **66** `#[test]` functions (plus two helper constructors and one
`argv` helper). `#[cfg(test)]` is at `src/cli.rs:1040`, `mod tests {` opens at
`src/cli.rs:1041`, and the module runs to end of file (1937 of 2976 lines,
including helpers).

| Test | Line | What it pins |
|---|---|---|
| `the_root_full_flag_resolves_to_the_full_scope` | 1073 | M019: `cargo cleanme --full` → `CleanupScope::Full` — the canonical Full spelling |
| `the_clean_alias_still_resolves_and_is_hidden_from_the_help` | 1096 | M019: `clean` is hidden from the help and still parses to the same intent |
| `the_policy_overrides_work_at_the_root` | 1135 | M019: the seven policy overrides are accepted at the root and reach `CleanupOverrides` |
| `the_root_positional_resolves_to_the_bounded_root_scope` | 1182 | M019: `cargo cleanme ROOT` → `CleanupScope::Root(root)` |
| `a_subcommand_wins_over_a_positional_of_the_same_shape` | 1207 | M019: a directory named `scan` is read as the `scan` subcommand |
| `the_dot_positional_is_a_bounded_cleanup_and_not_a_usage_error` | 1228 | M019: `cargo cleanme .` is a bounded cleanup of `.` — it used to be a usage error |
| `the_known_alias_is_not_orphaned_by_the_hiding` | 1250 | M019: `clean --known` still reaches the maintenance scope after the hiding |
| `the_root_help_names_the_canonical_full_cleanup_spelling` | 1266 | M019: the root `long_about` names `cargo cleanme --full` as the canonical spelling |
| `the_root_and_the_alias_resolve_to_the_same_intent` | 1286 | M019: `cargo cleanme ROOT` and `cargo cleanme clean ROOT` are the same `CleanupRequest` |
| `a_cleanup_flag_on_a_read_only_subcommand_is_a_usage_error` | 1730 | M019: `--full` / ROOT / a policy override handed to `scan`, `config` or `update` is a usage error, never a discarded flag |
| `the_same_override_at_both_levels_is_a_usage_error` | 1756 | M019: the same override at the root and on `clean` is a usage error |
| `a_root_level_override_wins_over_the_alias` | 2029 | M019: a root-level override wins over the alias's, and the alias's is used when the root gave none |
| `bare_invocation_is_routine_execute_maintenance_not_scan` | 2041 | `cargo-cleanme` with no argv → `Cleanup(Maintenance, Execute)`. Its comment names the pre-M012A dispatch it replaces |
| `bare_dry_run_is_simulate_and_the_legacy_alias_maps_to_it` | 2055 | `--dry-run` and `--dryrun` both → Simulate; the two spellings cannot be combined |
| `a_dry_run_before_the_subcommand_is_still_a_dry_run` | 2074 | root `--dry-run`/`--dryrun` **before** `clean ROOT` → `Simulate`, not the `Execute` it silently fell through to; the post-subcommand and no-flag spellings are unchanged |
| `a_dry_run_before_update_is_still_a_dry_run` | 2124 | root `--dry-run`/`--dryrun` before `update` → `Update { dry_run: true }`; bare `update` stays `false` |
| `a_root_dry_run_wins_over_cargo_preview_because_it_spawns_nothing` | 2147 | root `--dry-run` + `clean --cargo-preview` → `Simulate`; `clean --cargo-preview` alone is still `CargoPreview` |
| `scan_with_no_root_is_the_full_reconciliation` | 2180 | bare `scan` → Full reconciliation, ignoring a configured `scan.root`; `scan ROOT` → Explicit; the removed `--all`/`--full`/`--known` selectors are rejected |
| `the_interactive_flag_is_declared_advertised_and_not_implied` | 2201 | `-i`/`--interactive` appears in the long help, parses, is not implied by an ordinary invocation, reaches the cleanup intent, and does **not** pre-empt the anchor |
| `interactive_without_a_terminal_still_means_human_format_only` | 2256 | the flag coexists with all three output formats; the machine-format refusal is a runtime guard in `main`, not a parse-time one |
| `maintenance_spellings_anchor_selection_to_the_working_directory` | 2273 | bare, `clean`, and `clean --known` anchor to the working directory; `clean ROOT` and `clean --full` stay `All` |
| `unresolved_working_directory_anchor_selects_nothing` | 2314 | an unresolved `WorkingDirectory` anchor admits **nothing** — fail-closed against a caller that forgets to resolve it |
| `scan_scope_conflicts_fail_at_invocation_time` | 2325 | all six bad `scan` pairs are parse errors, before any traversal |
| `scan_help_does_not_advertise_removed_selectors` | 2389 | `scan --help` shows none of the removed `--all`/`--full`/`--known` selectors; the root still advertises cleanup `--full` |
| `clean_scope_selectors_stay_mutually_exclusive` | 2408 | `ROOT`/`--known`/`--full` map to three `CleanupScope`s; bare `clean` equals bare invocation; all three bad pairs are errors |
| `the_full_cleanup_alias_still_resolves_after_the_root_moved` | 2452 | M019: `clean --full` still resolves to the Full scope after the canonical spelling moved to the root |
| `cleanup_modes_default_to_execute_and_expose_cargo_preview` | 2462 | no mode flag → Execute; `--dry-run`/cargo-preview/`--yes`/`--dryrun` map correctly; **all six** mode pairs are parse errors |
| `compatibility_aliases_are_hidden_but_accepted` | 2515 | `clean --help` shows `--dry-run` and `--cargo-preview` and hides `--yes`/`--dryrun` |
| `partitioned_flag_is_gone_scoped_proof_is_the_only_behavior` | 2560 | `--partitioned` is a usage error at the root and on `clean`; removal is total (ADR 007) |
| `update_keeps_its_own_dry_run_meaning` | 2573 | `update --dry-run` still parses into `Invocation::Update { dry_run: true }` |
| `format_log_parses_globally` | 2583 | `--format log` is accepted before and after a subcommand and through the external form; `log` is opt-in; `--format yaml` is an error |
| `config_command_parses` | 2606 | `config path`/`edit` ok; `config init` err; `config show` → `Invocation::Config(Show)` |
| `root_parses` | 2619 | `scan /tmp` → `ScanIntent::Explicit("/tmp")` |
| `cleanup_policy_options_are_repeatable_and_mode_independent` | 2628 | two `--include` values accumulate, `--exclude` lands, `--min-reclaimable-bytes`/`--older-than` land, and the whole set travels **inside** the `CleanupRequest`; `--profile`+`--package` is an error |
| `orchestration_roots_are_mutually_exclusive_and_external_forms_match` | 2688 | direct vs external `invocation()` equality for `--known`/`--full`; **the only caller of `try_parse_normalized_from`** in this file |
| `direct_argv_is_unchanged` | 2706 | no-arg and `scan /x` argv returned byte-identical |
| `cargo_external_argv_strips_exactly_one_documented_token` | 2718 | one token removed for `cleanme`, `cleanme scan`, `cleanme config show`, `cleanme clean /x --yes` |
| `later_literal_cleanme_values_are_preserved` | 2741 | `scan cleanme`, `cleanme scan cleanme`, `clean ./cleanme --yes` — the literal survives at every position ≥ 2 |
| `a_direct_cleanme_root_is_never_stripped` | 2776 | C065 D2 / C036 D115: with `launched_by_cargo=false`, a direct `cleanme` ROOT survives at every position (bare, `--dry-run`, `scan /x`) |
| `a_direct_cleanme_root_resolves_to_an_explicit_scope` | 2797 | C065 D2: the kept ROOT resolves to `CleanupScope::Root("cleanme")`, not Routine Execute |
| `help_and_version_forms_normalize` | 2760 | `--help`, `--version`, `clean --help` all normalize identically |
| `direct_and_external_forms_parse_equivalently` | 2834 | six direct/external pairs, compared on `invocation()` |
| `config_init_is_removed_and_edit_parses` | 2872 | re-asserts `config init` err, `config edit` ok |
| `absolute_root_is_stable` | 2878 | `absolutize_root` returns an absolute path unchanged (POSIX and Windows spellings) |
| `relative_root_becomes_absolute` | 2910 | `./project` → `cwd/project`; three `absolutize_relative` `..` cases: `c/../d` → `/a/b/d`, `../outside` → `/a/outside`, `../../x` from `/a` → `/x` (root saturation) |
| `no_progress_flag_parses_globally` | 2924 | global before the subcommand, default false, legal with **no** subcommand — where it now means a Routine cleanup |
| `stats_flag_parses_globally_in_direct_and_external_forms` | 2938 | global before the subcommand; combinable with `--no-progress`; accepted after `clean` in all three modes and in external form |

(Two helpers, `maintenance(..)` and `cleanup(..)`, construct a `CleanupRequest`
with default overrides, and `argv(..)` builds an `OsString` vector; they are not
tests.)

### 7.2 Integration: `tests/cli_contract.rs`

The file holds **93** `#[test]` functions. The table below lists the ones that
pin a **CLI-surface** contract — argv shape, flag mapping, scope selection,
mode selection, or exit status. The remainder cover output rendering, Cargo
failure grouping, and the interactive TTY.

| Test | Line | Contract asserted |
|---|---|---|
| `the_staged_binary_is_the_external_subcommand_cargo_will_run` | 91 | **The premise of the external-form cases, as its own test.** Copies the built binary into a temp dir, prepends it to `PATH`, isolates `CARGO_HOME`, asserts via `assert_staged_is_resolved` (`tests/cli_contract.rs:74`) that the staged file is the first `cargo-cleanme<EXE_SUFFIX>` Cargo would resolve, *then* asserts `cargo cleanme --version` stdout == direct `--version` stdout |
| `cargo_external_subcommand_help_matches_direct_help` | 131 | `direct_stdout == external_stdout` for `--help`, and the output contains `cargo-cleanme` |
| `cargo_external_config_edit_help_matches_direct` | 165 | same equality for `config edit --help`, plus the text contains `edit` |
| `json_scan_is_one_versioned_document_and_stats_stay_on_stderr` | 519 | drives `--config <path> --no-progress [--stats] --format json scan <root>`; asserts `schema_version == 1`, `operation == "scan"`, `scope == "explicit"`, `--stats` leaves stdout byte-identical, stderr contains `scan stats:`, and stdout is exactly **one** newline |
| `json_scope_label_follows_the_resolved_scope_not_the_cli_flags` | 561 | bare `scan` parses as `ScanIntent::Full` and ignores a configured `scan.root`; `scan ROOT` reports `scope == "explicit"` |
| `removed_scan_selectors_are_rejected_before_any_traversal` | 1012 | exit `2`, **empty stdout**, clap's `unexpected argument` on stderr, for four removed scan-selector spellings |
| `json_cleanup_emits_the_requested_mode_and_machine_summary` | 1045 | `clean <root> --dry-run --format json` → `json["mode"] == "simulate"` and `result.summary.simulated == 0` |
| `json_scope_block_is_emitted_with_nonzero_exit_status` | 1084 | an invalid `Cargo.toml` gives `status.code() == Some(1)` together with `result.scope_blocked == true` |
| `json_unattended_yes_executes_through_cargo_and_emits_typed_result` (`#[cfg(unix)]`) | 1131 | against a `#!/bin/sh` Cargo stub: `--yes --profile dev` → `reason_code == "cleaned"`, `selector_kind == "profile"`, exactly **one** `clean` logged; `--dryrun` → `outcome == "simulated"`, count still 1; `--min-reclaimable-bytes 1 --yes` with a profile → `selector_unsupported`; `--package missing-package` → `selector_invalid`; `--package fixture` with `CARGO_VERSION=1.97.0` → `selector_unsupported`; `--package fixture@0.1.0` → `cleaned`, count reaching 2 |
| `config_edit_uses_fake_editor_process_and_keeps_invalid_edits` | 1526 | exit `1` when the editor fails, with the editor's status `17` reported in prose; non-zero exit plus stderr containing `is invalid` on a malformed edit, and the bad file is *not* reverted; success plus `edited` on stdout when valid; a no-op edit leaves `recency_seconds == 42` |
| `working_directory_anchor_selects_without_narrowing_the_ownership_universe` (`#[cfg(unix)]`) | 1904 | the M014 anchor: from an unrelated cwd the unit is discovered, classified `private`, and reported as `skipped_outside_selection`; from inside it, the same unit is `simulated` — ownership is still proven across the complete universe |
| `interactive_without_a_terminal_is_a_usage_error_that_names_the_reason` (`#[cfg(unix)]`) | 1960 | `-i` with no terminal exits `2` **and names the reason** — a test that only checked "it failed" would pass against an unrelated crash |
| `interactive_refuses_the_machine_output_formats` (`#[cfg(unix)]`) | 1997 | `-i` with `--format json` or `--format log` is refused: a terminal session cannot be carried by an automation contract |
| `interactive_dry_run_still_requires_a_terminal` (`#[cfg(unix)]`) | 2049 | `--dry-run -i` still refuses a redirected terminal — the mode changes what a session *does*, not whether one exists |
| `bare_invocation_executes_routine_cleanup_and_is_not_a_scan` (`#[cfg(unix)]`) | 2067 | **the M012A premise-negative regression.** Bare argv with a configured `scan.root`: `operation == "clean"`, `result.units` is an array (not `groups`), `mode == "execute"`, `scope == "explicit"`, `summary.cleaned == 1`, **exactly one** `clean` call logged, and the artifact deleted |
| `bare_dry_run_simulates_with_zero_cargo_clean_processes` (`#[cfg(unix)]`) | 2104 | `--dry-run`: `mode == "simulate"`, `summary.simulated == 1`, `summary.cleaned == 0`, **zero** `clean` calls, artifact intact, and `metadata` called at least once |
| `routine_bare_dry_run_and_execute_use_real_cargo_on_default_seed` (`#[cfg(unix)]`) | 2143 | C034 positive control: the real Cargo executable builds and cleans a disposable crate under an isolated `HOME`, with a shell wrapper recording invocations and the staged plugin proving `cargo cleanme` resolves to the test binary |
| `bare_cleanup_with_no_known_roots_is_a_successful_no_op` (`#[cfg(unix)]`) | 2333 | empty `$HOME`: exit `0`, `operation == "clean"`, `scope == "routine"`, `summary.cleaned == 0`, `units == []` |
| `bare_cleanup_with_unresolved_ownership_blocks_and_runs_no_cargo_clean` (`#[cfg(unix)]`) | 2373 | an unparsable manifest through the bare front door: exit `1`, `scope_blocked == true`, reason contains `ownership could not be proven`, zero `clean` calls |
| `advanced_cleanup_defaults_to_execute_and_cargo_preview_is_explicit` (`#[cfg(unix)]`) | 2598 | `clean ROOT` → Execute + artifact removed; `--cargo-preview` → `mode == "preview"`, `summary.previewed == 1`, **artifact still present**, Cargo invoked a *second* time, and `--dry-run` appears in the stub's argv; `--dry-run` adds no third Cargo invocation |
| `hidden_compatibility_aliases_map_exactly_to_the_canonical_modes` (`#[cfg(unix)]`) | 2656 | `--yes` → Execute; `--dryrun` and `--dry-run` agree field-for-field; neither prints a `deprecat` string |
| `every_accepted_simulation_spelling_reaches_simulate_and_spawns_no_cargo_clean` (`#[cfg(unix)]`) | 2709 | every accepted simulation spelling reaches `simulate` **and** spawns no `cargo clean`; `--cargo-preview` is included because it is the one accepted combination that means two different things at once |
| `the_cargo_plugin_simulation_spelling_also_spawns_no_cargo_clean` (`#[cfg(unix)]`) | 2803 | the same guarantee through the Cargo plugin entry point, with the staged-binary premise asserted rather than assumed |
| `clean_rejects_simulate_and_cargo_preview_together_at_parse_time` (`#[cfg(unix)]`) | 2841 | `clean --dry-run --cargo-preview` exits `2` with clap's `cannot be used with`, spawns nothing, and leaves the artifact in place |
| `update_dry_run_reaches_the_same_non_mutating_path_from_either_spelling` | 2877 | both `--dry-run update` and `update --dry-run` resolve to a non-mutating updater request, through the production `try_parse_normalized_from` path |
| `a_direct_cleanme_root_stays_a_bounded_scope` (`#[cfg(unix)]`) | 394 | a direct `cargo-cleanme cleanme` keeps the operator's ROOT: the scope stays `explicit` instead of widening to `routine` when the Cargo token collides with a ROOT spelling |
| `json_scan_within_an_empty_root_is_a_successful_zero_result_report` | 2992 | platform-neutral zero-result scan: exit `0`, `groups == []`, `group_count == 0` |
| `json_and_human_output_are_unchanged_by_log_mode` (`#[cfg(unix)]`) | 3465 | M012B §8: adding `--format log` changes neither the JSON nor the human rendering |
| `log_is_an_explicit_value_and_invalid_formats_still_fail_closed` | 3511 | `--format jsonl` exits `2` with empty stdout — an invalid format is not a silently-accepted typo |
| `scan_emits_exactly_one_json_document` | 3554 | the one-document-per-invocation invariant a `clean --full` could break; asserted at the source-guard level, because the suite keeps every case bounded and cannot run a platform walk |
| `json_update_refusal_emits_no_document_and_exits_non_zero` | 3724 | a mutating update over forbidden provenance refuses **before** asking the registry anything: no document on stdout, non-zero exit, hermetic |
| `the_json_update_branch_prints_only_the_tested_seam` | 3775 | the JSON branch of `run_update` prints exactly the library stream and nothing else |
| `the_machine_contract_is_identical_with_and_without_verbose` (`#[cfg(unix)]`) | 5123 |
| `config_path_prints_a_long_path_without_truncation` | 5551 | `config path` prints the complete escaped path for a >200-character config path instead of the report's bounded prefix | M020: `--verbose` is global and changes the *human* surface only — the `json` and `log` documents are byte-identical with and without it, and so is the exit code |
| `a_bounded_cleanup_names_its_directories_relative_to_the_scope_root` (`#[cfg(unix)]`) | 5153 | M020: the human surface names cleaned directories relative to the scope root, so the absolute root does not leak into it |
| `the_quiet_human_surface_is_a_row_per_cleaned_directory_and_one_tally` (`#[cfg(unix)]`) | 5184 | M020: the default human surface is quiet — one row per cleaned directory plus the tally, and none of the verbose surface's census or per-unit detail |
| `a_duplicate_override_is_a_usage_error` | 5228 | M019: the same policy override at the root and on `clean` exits `2` with a diagnostic naming the flag — the discarded-flag failure mode ADR 008 §3 exists to prevent |
| `a_scope_selector_on_a_read_only_subcommand_is_a_usage_error` | 5314 | M019: `--full` or a ROOT positional handed to `scan`/`config`/`update` exits `2` and names the subcommand that cannot accept it |
| `a_policy_override_on_a_read_only_subcommand_is_a_usage_error` | 5366 | M019: a policy override handed to `scan`/`config`/`update` exits `2` and names the flag |

### 7.3 What is not covered

- **No test for the `--` separator**, in `cli.rs` or `cli_contract.rs`. The
  behaviour asserted in §6.4 rests on the absence of
  `trailing_var_arg`/`allow_hyphen_values`, not on a test.
- **No test for invalid numeric values**: a non-numeric, negative, or
  overflowing `--min-reclaimable-bytes` or `--older-than`. An invalid
  `--format` value *is* covered now, at both levels (`src/cli.rs:1756` for
  `yaml`, `tests/cli_contract.rs:3511-3529` for `jsonl`).
  `NonEmptyStringValueParser` is exercised for the `--profile`/`--package`
  *conflict*, not for an actually-empty value.
- **No test for the real `Routine` scope with learned roots.** The
  maintenance-scope tests pin the *variant*, not the root list: with a bare
  fixture and a `$HOME` with no seed directories, the Routine scope is empty and
  the root set is not asserted anywhere. A learned root surviving retention is
  covered by `discovery_state`'s own tests, not through the front door.
- **No hosted integration case runs a Full scan.** `scan --all` walks the whole
  platform; the suite keeps every case bounded on purpose. The invariant it
  would prove is instead asserted where it is decided:
  `full_resolution_ignores_a_configured_root` (`src/policy.rs:955`) plus
  `scan_scope_selection_is_full_explicit_or_maintenance` (`src/cli.rs:1351`).
  That pair is an argument, not an observation — a reader should weigh it as
  such. (`scan_emits_exactly_one_json_document`,
  `tests/cli_contract.rs:3554`, records the same limitation for the
  `clean --full` one-document invariant.)
- **No test for `absolutize_root` under symlinks or a non-existent relative
  root**, and none for the absolutize-vs-`collapse_roots` disagreement in §4.4.
  `absolutize_root_for_test` has no call sites at all.
- **No negative test for a path-shaped flag value**, e.g.
  `cleanme --config --stats scan`, where `--stats` would be consumed as the
  config path.
- **No test for `config show` output** — one of the three `ConfigCommand`
  arms is untested at the integration level; `config path` now has
  `config_path_prints_a_long_path_without_truncation` (`tests/cli_contract.rs:5551`).
  The `update` arm is covered for its *resolved request* and its refusal path,
  but no hosted case asserts the update plan's rendered output.

---

## 8. Review checklist

1. **Did you regenerate the generated docs?** Any flag add, rename, or
   doc-comment edit changes `man/*.1` and `completions/*`, and
   `.github/workflows/ci.yml:114-115` fails the build without it. The comparison
   model comes from `cargo_cleanme::cli::Cli::command()` at
   `xtask/src/main.rs:98`.
2. **Does the flag work in both invocation forms?** Add it to
   `direct_and_external_forms_parse_equivalently` (`src/cli.rs:2787`), or use
   the production `try_parse_normalized_from` path as `src/cli.rs:442` does. A
   `Vec` or `PathBuf` value is where an order-sensitive mismatch appears.
3. **Is `normalize_cargo_argv` still correct after your change?** Its whole
   safety argument is that no valid command can have `cleanme` at argv[1]
   (`src/cli.rs:2234-2244`). If a new subcommand or positional could produce that
   shape, the shim must change with it;
   `later_literal_cleanme_values_are_preserved` (`src/cli.rs:2741`) encodes the
   current position rule.
4. **Did you handle the field in `Cli::invocation`?** The `Clean` arm
   (`src/cli.rs:428-460`) destructures every field explicitly, so a new field is
   a compile error — verify you added the *semantics* at `main.rs:571-597`, not
   just the binding. Decide whether the new flag **replaces** or **merges**
   with the config value: `--include`/`--exclude` replace (`main.rs:586-595`)
   while `--min-reclaimable-bytes`/`--older-than` fall back
   (`main.rs:576-579`). A field added to `Command::Clean` must also appear in
   `CleanupOverrides` (`src/cli.rs:279-306`) or it will not reach the engine.
5. **Are you adding a mode or a spelling?** A *new spelling* belongs in
   `clean_mode` (`src/cli.rs:421-433`) and `merged_clean_mode`
   (`src/cli.rs:692-702`) with a hidden flag and a test proving it maps to an
   existing mode. A *new mode* is a different thing: it needs a
   `CleanMode` variant, a reason about what the cleanup engine may do, and a
   decision about whether the bare front door may reach it. Never let a new
   flag create a mode the front door cannot express — and never let it create a
   mode the front door *can* reach by accident.
6. **Does bare invocation still mean the same thing as `clean --known`?** They
   share the `CleanupScope::Maintenance` variant (`src/cli.rs:475-493`,
   `src/cli.rs:522-526`) **and** the same `CleanupSelection::WorkingDirectory`
   anchor (`src/cli.rs:605-607`). Any change that gives one of them a
   different root set, policy, or gate is a safety regression, not a
   convenience.
7. **Does the error path match your expectation?** Parse failures never reach
   `AppError`; clap prints and exits (`src/cli.rs:364-368` → `main.rs:17`).
   Anything that must read `cargo-cleanme: …` with exit 2 has to be raised from
   `main.rs`, not from a `value_parser` or a `conflicts_with`.
8. **Have you checked the root path arithmetic?** If you touch
   `absolutize_relative` (`src/cli.rs:999-1039`), re-assert the three
   properties: output is always absolute even for a relative `base`; `..`
   saturates at the root (`let _ = out.pop()`); symlinks are never followed.
   And remember `absolutize_root` leaves an already-absolute input entirely
   alone (`src/cli.rs:951-953`), `..` components included.
9. **Does your change alter the machine contract?** If it changes what
   `output::scan`/`output::cleanup`/`update_json` emit, it needs a
   `schema_version` decision in `output.rs`; the single-newline,
   one-document assertions at `tests/cli_contract.rs:733` and `:878` are the
   guard. A *value* correction inside v1 (like cleanup `scope == "routine"`
   replacing `"known"`) is a documentation change in
   `plans/output-schema-v1.md`, not a version bump — a *meaning* change is.
10. **Is there a test that asserts your new behaviour, or only one that
    exercises it?** A flag added without a case in `cli.rs` or
    `cli_contract.rs` is covered by nothing — §7.3 is the precedent for what
    silently rots. And when you add one, check what input makes it fail: a test
    that cannot fail for the right reason is decoration.
11. **Does the help text say anything the parser does not do?** The root
    `long_about` at `src/cli.rs:102-119` was the standing counter-example: it
    described a rootless `scan` that the `ArgGroup` at `src/cli.rs:386-391` rejects.
    C040 rewrote it *and* made the manpage render from `long_about`, so the
    two surfaces can no longer drift — but the question stands for the next
    sentence someone adds. A user-facing sentence about scope selection must
    state the condition under which it is true.
12. **Did you check the root/alias merge?** M019 gives the root and the hidden
    `clean` alias their own copies of every cleanup flag. A new cleanup flag
    needs a root declaration (`src/cli.rs:87-122`), a hidden alias copy
    (`src/cli.rs:168-204`), a slot in `CleanupOverrides`
    (`src/cli.rs:355-362`), a merge rule in `merge_overrides`
    (`src/cli.rs:815-840`), and — if it can be given at both levels — a
    `duplicate_override` rejection for a value-bearing flag or `duplicate_flag`
    for a boolean one (`src/cli.rs:720`). A flag that is declared at one level and
    silently dropped at the other is the discarded-flag failure mode ADR 008 §3
    exists to prevent; `the_same_override_at_both_levels_is_a_usage_error`
    (`src/cli.rs:1756`) and
    `a_cleanup_flag_on_a_read_only_subcommand_is_a_usage_error`
    (`src/cli.rs:1730`) pin the two rejections.
