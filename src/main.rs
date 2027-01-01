use cargo_cleanme::output::{stderr_line, stdout_line, write_stdout};
use cargo_cleanme::{
    cli::{
        self, CleanupRequest, CleanupScope, Cli, ConfigCommand, Invocation, OutputFormat,
        ScanIntent,
    },
    config::{self, ConfigPathResolver},
    domain::ScanScope,
    error::AppError,
    traverse::canonical_or_raw,
};
use std::collections::BTreeMap;
fn main() {
    // clap prints its own message and exits on a usage error, so parsing here
    // rather than inside `run` is what lets a fatal error know the output
    // format: log mode has to report it as one bounded line, not as prose.
    let cli = Cli::parse_normalized();
    // Captured before the move so a fatal error can still name the operation.
    let invocation = cli.invocation();
    let format = cli.format;
    match run(cli) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            if format == OutputFormat::Log {
                // No report exists yet, so there is no summary line to write;
                // this is the single bounded stderr diagnostic instead. It
                // carries a typed code and no text: a retained history pane has
                // no use for a path or a Cargo error.
                stderr_line(&cargo_cleanme::output::log::fatal(
                    operation_name(&invocation),
                    error_code(&e),
                ));
            } else {
                stderr_line(&fatal_human_message(&e));
            }
            std::process::exit(2)
        }
    }
}

/// One-line human rendering of a fatal error.
///
/// Error text can embed paths, borrowed config excerpts, or multiline parser
/// diagnostics. Escaping control characters keeps the fatal line single-line
/// and prevents a hostile path from rewriting the operator's terminal.
fn fatal_human_message(error: &AppError) -> String {
    format!(
        "cargo-cleanme: {}",
        cargo_cleanme::report::escape_path_text(&error.to_string())
    )
}

/// Stable `op=` value for an invocation, for the one line log mode writes when
/// an operation fails before producing a report.
fn operation_name(invocation: &Invocation) -> &'static str {
    match invocation {
        Invocation::Cleanup(_) => "clean",
        Invocation::Scan(_) => "scan",
        Invocation::Config(_) => "config",
        Invocation::Update { .. } => "update",
        // Reachable through a resolver-level conflict clap cannot see at
        // parse time (a root flag and a `clean` flag that disagree, such as
        // `--full clean --known`). Log mode keeps the bounded `usage` token.
        Invocation::UsageError(_) => "usage",
    }
}

/// Stable `reason=` code for a fatal error. The prose stays in the human path;
/// this exists so an unattended log can be grepped and alerted on.
fn error_code(error: &AppError) -> &'static str {
    match error {
        AppError::Config(_) | AppError::InvalidRoot { .. } => "config",
        AppError::Io(_) => "io",
        AppError::Scan(_) => "scan",
        AppError::Provenance(_) => "provenance",
        AppError::Update(_) => "update",
    }
}
/// Process-wide output options that apply to every report-producing operation.
#[derive(Clone, Copy, Debug)]
struct RunOptions {
    no_progress: bool,
    stats: bool,
    format: OutputFormat,
    /// The detailed human surface. Never affects the JSON or log projections.
    verbose: bool,
}
fn run(cli: Cli) -> Result<i32, AppError> {
    let path = ConfigPathResolver::new(cli.config.clone()).path()?;
    let options = RunOptions {
        no_progress: cli.no_progress,
        stats: cli.stats,
        format: cli.format,
        verbose: cli.verbose,
    };
    // One resolved intent per invocation. Bare maintenance, a bounded `ROOT`,
    // `--full`, and the alias's `clean --known` all arrive as a CleanupRequest,
    // so they cannot reach different proof, policy, or reporting paths.
    match cli.invocation() {
        Invocation::Update { dry_run } => run_update(dry_run, options.format),
        Invocation::Config(command) => run_config(command, &path, options.format),
        Invocation::Scan(intent) => run_scan(
            intent,
            &path,
            options,
            EmitReport::Yes,
            cargo_cleanme::discovery_state::ReconciliationMode::IncompleteDiscard,
        )
        .map(|outcome| outcome.code),
        Invocation::Cleanup(request) => run_cleanup(
            request,
            &path,
            options,
            &cargo_cleanme::cleanup::SystemCleanupRunner,
        ),
        // Resolver-level usage errors (for example a root `--full` combined
        // with `clean --known`) arrive here. Reported as a config-coded usage
        // error (exit 2) rather than guessing an operation.
        Invocation::UsageError(message) => Err(AppError::Config(message)),
    }
}

/// The log line for an update that had nothing to do.
///
/// The `mode` field is the invocation's own dry-run flag: a run that was asked
/// to simulate says `simulate`, and a run that was asked to execute says
/// `execute`. Hardcoding `simulate` here made the log line describe a
/// different run than the JSON document printed beside it — one machine
/// surface saying "simulation", the other saying `dry_run: false`.
fn update_nothing_to_do_log_line(current: &str, published: &str, dry_run: bool) -> String {
    cargo_cleanme::output::log::update(
        current,
        published,
        cargo_cleanme::update::host_target().unwrap_or("unknown"),
        dry_run,
    )
}

/// The JSON document for an update that had nothing to do.
///
/// Two outcomes reach this: "already current" and "newer than
/// published". They are different facts, but the machine contract for
/// both is `changed: false`, and a field added to one and not the other
/// forks that contract silently.
fn update_nothing_to_do_json(current: &str, published: &str, dry_run: bool) -> serde_json::Value {
    let target = cargo_cleanme::update::host_target().unwrap_or("unknown");
    let asset = cargo_cleanme::update::asset_for_target(target).unwrap_or("");
    let provenance = std::env::current_exe()
        .ok()
        .map(|exe| cargo_cleanme::update::classify_provenance(&exe).code())
        .unwrap_or("unprovable_ownership");
    serde_json::json!({
        "schema_version": 1,
        "cargo_cleanme_version": env!("CARGO_PKG_VERSION"),
        "operation": "update",
        "dry_run": dry_run,
        "result": {
            "from_version": current,
            "to_version": published,
            "target": target,
            "asset": asset,
            "tag": format!("v{published}"),
            "provenance": provenance,
            "changed": false,
        }
    })
}

fn run_update(dry_run: bool, format: OutputFormat) -> Result<i32, AppError> {
    let plan = match cargo_cleanme::update::update(dry_run) {
        Ok(plan) => plan,
        // "Already at latest" is success with nothing to do (exit 0), not a
        // usage error (exit 2): schedulers must not alert on it. The JSON
        // branch still emits exactly one document with `changed:false`.
        // The two variants are matched separately (not by string equality on
        // the versions) so `01.02.03`-style spellings still report the exact
        // variant the version comparison produced.
        Err(cargo_cleanme::update::UpdateError::AlreadyCurrent { current, published }) => {
            if format == OutputFormat::Json {
                let document = update_nothing_to_do_json(&current, &published, dry_run);
                stdout_line(&document.to_string())?;
            } else if format == OutputFormat::Log {
                stdout_line(&update_nothing_to_do_log_line(
                    &current, &published, dry_run,
                ))?;
            } else {
                stdout_line(&format!(
                    "cargo-cleanme: already at the latest stable version ({current}; published is {published})"
                ))?;
            }
            return Ok(0);
        }
        Err(cargo_cleanme::update::UpdateError::NewerThanPublished { current, published }) => {
            if format == OutputFormat::Json {
                let document = update_nothing_to_do_json(&current, &published, dry_run);
                stdout_line(&document.to_string())?;
            } else if format == OutputFormat::Log {
                stdout_line(&update_nothing_to_do_log_line(
                    &current, &published, dry_run,
                ))?;
            } else {
                stdout_line(&format!(
                    "cargo-cleanme: this build ({current}) is newer than the published release ({published}); refusing to downgrade it"
                ))?;
            }
            return Ok(0);
        }
        Err(other) => return Err(other.into()),
    };
    if format == OutputFormat::Json {
        // The stream, trailing newline included, comes from the library seam the
        // contract tests drive, so "one JSON document on stdout" is a property
        // this function holds rather than a convention it happens to follow.
        write_stdout(&cargo_cleanme::output::update_json_stream(&plan, dry_run))?;
    } else if format == OutputFormat::Log {
        // One bounded line, never the human paragraphs below: a scheduler
        // tailing this stream gets `key=value` for every `op` the log format
        // documents, not prose.
        stdout_line(&cargo_cleanme::output::log::update(
            &plan.from_version,
            &plan.to_version,
            &plan.target,
            dry_run,
        ))?;
    } else if dry_run {
        stdout_line(&format!(
            "cargo-cleanme: {} -> {} available for {}",
            plan.from_version, plan.to_version, plan.target
        ))?;
        stdout_line(&format!("  release: {}", plan.tag))?;
        stdout_line(&format!("  asset:   {}", plan.asset))?;
        stdout_line("  install: not changed (--dry-run)")?;
    } else {
        stdout_line(&format!("cargo-cleanme: updated to {}", plan.to_version))?;
    }
    Ok(0)
}

fn run_config(
    command: ConfigCommand,
    path: &std::path::Path,
    format: OutputFormat,
) -> Result<i32, AppError> {
    // `config` has no JSON envelope: `path`/`show` are a raw path and TOML
    // text. Emitting those on a `--format json` stdout would break the
    // one-JSON-document automation contract, so reject loudly (exit 2) rather
    // than emitting non-JSON.
    if format == OutputFormat::Json {
        return Err(AppError::Config(
            "config command does not support --format json; use human or log output".into(),
        ));
    }
    // `--format log` promises exactly one ASCII key=value line and no paths or
    // config text. `config path` and `config show` are nothing *but* a path and
    // config text, so in that format they report the action and leave their
    // content to the human output.
    let log = format == OutputFormat::Log;
    match command {
        ConfigCommand::Path => {
            if log {
                stdout_line(&cargo_cleanme::output::log::config("path"))?;
            } else {
                stdout_line(&escaped_path(path))?;
            }
        }
        ConfigCommand::Show => {
            let shown = config::show(&config::load_or_create(path)?)?;
            if log {
                stdout_line(&cargo_cleanme::output::log::config("show"))?;
            } else {
                stdout_line(&shown)?;
            }
        }
        ConfigCommand::Edit => {
            config::ensure_exists(path)?;
            let (program, args) =
                cargo_cleanme::editor::resolve_editor().map_err(AppError::Config)?;
            let status = std::process::Command::new(&program)
                .args(args)
                .arg(path)
                .status()
                .map_err(|e| {
                    AppError::Config(format!("cannot launch editor {}: {e}", program.display()))
                })?;
            if !status.success() {
                if log {
                    // The log format promises exactly one ASCII key=value line
                    // and no paths or config text. The editor's own exit status
                    // and the config's path are both things this format
                    // refuses: a path in a retained history pane is a small
                    // disclosure, and prose where a monitor expects
                    // `key=value` is not machine-readable. The failure is
                    // reported the way every other failure is — a typed code
                    // and nothing else.
                    stderr_line(&cargo_cleanme::output::log::fatal("config", "config"));
                } else {
                    stderr_line(&format!(
                        "cargo-cleanme: editor exited with {status}; config was not reverted: {}",
                        sanitize_path(path)
                    ));
                }
                // The exit contract is 0/1/2: an editor's arbitrary status
                // is reported in prose above, never propagated as our code.
                return Ok(1);
            }
            if !path.exists() {
                // `load` treats an absent file as "all defaults", so a
                // deleted config would silently reset every policy.
                return Err(AppError::Config(format!(
                    "editor removed the config file {}; refusing to treat that as an edit to defaults",
                    sanitize_path(path)
                )));
            }
            config::load(path).map_err(|e| {
                AppError::Config(format!(
                    "edited config {} is invalid: {e}",
                    sanitize_path(path)
                ))
            })?;
            if log {
                stdout_line(&cargo_cleanme::output::log::config("edit"))?;
            } else {
                stdout_line(&format!("edited {}", escaped_path(path)))?;
            }
        }
    }
    Ok(0)
}

/// The roots a resolved cleanup intent operates on, plus the machine scope
/// label describing what was actually resolved.
///
/// Admission is provenance-aware: `roots` holds only admitted
/// automatic roots plus strict explicit roots, collapsed after admission so an
/// invalid identity can never be hidden by canonicalization. `omitted_paths`
/// remembers safely omitted automatic roots for the late pre-spawn recheck;
/// `blocked` carries a whole-scope safety block when an automatic root is a
/// symlink or indeterminately unreadable, in which case no cleanup runs.
struct ResolvedCleanup {
    roots: Vec<std::path::PathBuf>,
    /// The subset of `roots` that came from the operator's position.
    ///
    /// Provenance has to survive the guarded retry: reclassifying an
    /// operator-admitted root as automatic would reapply the maintainability
    /// rule and could silently omit a root the operator chose.
    operator_roots: Vec<std::path::PathBuf>,
    scope_label: &'static str,
    state_generation: Option<u64>,
    omitted_diagnostics: Vec<String>,
    omitted: Vec<cargo_cleanme::policy::AutomaticOmission>,
    blocked: Option<cargo_cleanme::cleanup::ScopeBlock>,
    /// The learned roots whose coverage could not be proven.
    ///
    /// Their workspaces stay in the discovery universe — discovered, resolved,
    /// sized and classified — but they are removed from the *candidate* set,
    /// so a shared output between a proven root and an unproven one stays
    /// `Shared`. Empty for every scope but the Full cleanup.
    unproven_roots: Vec<cargo_cleanme::domain::UnprovenRoot>,
    /// How long the Full cleanup's per-learned-root coverage pass took.
    ///
    /// `None` means the pass did not run (every scope but Full, or a Full
    /// cold start with no learned roots to measure).
    verification_elapsed: Option<std::time::Duration>,
    /// True for Routine/Full scopes whose roots are automatic hints; false
    /// for explicit scopes where every defect stays a fatal usage error.
    automatic: bool,
    /// True when `--full` found no learned roots: nudge the operator toward
    /// `cargo cleanme scan` instead of looking like a silent no-op.
    needs_scan_nudge: bool,
}

/// An explicit scope: the roots the operator named, and nothing else.
///
/// The three explicit arms differ only in the roots they admit and in the
/// state generation they carry. Every other field is the same: an
/// explicit scope never omits an automatic root, never blocks on one, and
/// never nags about a scan.
fn resolved_explicit(roots: Vec<std::path::PathBuf>, generation: Option<u64>) -> ResolvedCleanup {
    ResolvedCleanup {
        roots,
        operator_roots: Vec::new(),
        scope_label: "explicit",
        state_generation: generation,
        omitted_diagnostics: Vec::new(),
        omitted: Vec::new(),
        blocked: None,
        unproven_roots: Vec::new(),
        verification_elapsed: None,
        automatic: false,
        needs_scan_nudge: false,
    }
}

/// The **static** preconditions of an interactive run.
///
/// Every check here is a property of the *invocation* — the requested output
/// format, whether the standard streams are a terminal, and the terminal's
/// geometry — and none of them needs the scope to be resolved first.
///
/// They run before the scope resolution because resolving a scope spawns Cargo
/// (`cargo locate-project` for the working-directory join, and `cargo
/// metadata` for every resolved root): a run that is going to be refused must
/// not spawn a single process. Under `--full` the scope resolution is a whole
/// platform reconciliation, so the refusal would otherwise arrive thousands
/// of Cargo spawns later.
fn check_interactive_preconditions(
    request: &CleanupRequest,
    options: &RunOptions,
) -> Result<(), AppError> {
    if !request.interactive {
        return Ok(());
    }
    // The machine formats are refused first because that conflict is a static
    // property of the invocation: it is knowable without touching a single
    // stream, and clap makes the same kind of call by rejecting conflicting
    // argv before anything runs. The terminal precondition is reported next,
    // for the same reason in the opposite direction — both are checked before
    // the listing, which is the first thing that would spawn `cargo metadata`.
    if options.format != OutputFormat::Human {
        return Err(AppError::Config(
            "interactive selection requires human output; --format json and --format log are \
             automation contracts and cannot carry a terminal session"
                .into(),
        ));
    }
    // The terminal precondition is checked *before* the listing, not after.
    // The listing is a full read-only resolution that spawns `cargo metadata`
    // across every resolved root; doing that only to then refuse for lack of a
    // terminal would spend the operator's time and spawn processes for a run
    // that was never going to happen.
    if let Err(reason) = cargo_cleanme::interactive::ensure_interactive_terminal(
        std::io::IsTerminal::is_terminal(&std::io::stdin()),
        std::io::IsTerminal::is_terminal(&std::io::stdout()),
    ) {
        return Err(AppError::Config(format!(
            "interactive selection requires a terminal ({reason}); \
             drop -i to clean without choosing interactively, or \
             use `cargo cleanme scan` to inspect the same units read-only"
        )));
    }
    // The geometry is checked here too, for the same reason: the frame is
    // painted into the terminal, and a terminal too small to hold the list
    // cannot be made larger by resolving the scope first.
    let too_small = cargo_cleanme::interactive::terminal_geometry()
        .ok()
        .and_then(|(width, height)| {
            cargo_cleanme::interactive::ensure_interactive_geometry(width, height).err()
        });
    if let Some(reason) = too_small {
        return Err(AppError::Config(format!(
            "interactive selection requires a usable terminal ({reason}); \
             drop -i to clean without choosing interactively, or \
             use `cargo cleanme scan` to inspect the same units read-only"
        )));
    }
    Ok(())
}

fn run_cleanup(
    request: CleanupRequest,
    config_path: &std::path::Path,
    options: RunOptions,
    runner: &dyn cargo_cleanme::workspace::CargoRunner,
) -> Result<i32, AppError> {
    // The static preconditions come first, before the scope resolution: the
    // scope resolution spawns Cargo, and a refused run must not spawn a
    // single process to reach the refusal.
    check_interactive_preconditions(&request, &options)?;
    let config = config::load_or_create(config_path)?;
    let mode = request.mode;
    let mut resolved =
        resolve_cleanup_roots(&request.scope, config_path, &config, options, runner)?;
    // Discovery filters apply to automatic maintenance scopes (Routine without
    // a configured `scan.root`, and Full). Explicit scopes — a CLI ROOT and a
    // configured `scan.root` — bypass them. One value drives both the
    // interactive listing and the engine so they see one universe.
    let discovery_filters = if resolved.automatic {
        cargo_cleanme::domain::DiscoveryFilters::Active {
            ignore: config.scan.ignore.clone(),
            unignore: config.scan.unignore.clone(),
        }
    } else {
        cargo_cleanme::domain::DiscoveryFilters::Bypassed
    };
    let configured = &config.cleanup.policy;
    let overrides = &request.overrides;
    let policy = build_policy(configured, overrides);
    let selector = overrides
        .profile
        .clone()
        .map(cargo_cleanme::cleanup::CleanupSelector::Profile)
        .or_else(|| {
            overrides
                .package
                .clone()
                .map(cargo_cleanme::cleanup::CleanupSelector::Package)
        });
    let initially_emitted_omissions = resolved.omitted_diagnostics.clone();
    emit_omitted_and_unproven_notes(&resolved, options);
    let (policy, selector) =
        match emit_blocked_or_empty(&resolved, mode, policy, selector, options)? {
            BlockedOrEmptyDecision::Exit(code) => return Ok(code),
            BlockedOrEmptyDecision::Continue { policy, selector } => (policy, selector),
        };
    // Which resolved units are candidates. Resolved *here*, after the root set
    // is known, because `-i` needs those roots to list anything at all.
    let selection = match resolve_candidate_selection(
        &request,
        &resolved,
        &config,
        mode,
        options,
        &discovery_filters,
    )? {
        SelectionOutcome::Chosen(selection) => selection,
        SelectionOutcome::Cancelled => {
            // A deliberate operator decision, not a failure and not a silent
            // no-op: say plainly that nothing ran.
            stderr_line(
                "cargo-cleanme: interactive selection cancelled; no cleanup commands were run",
            );
            return Ok(0);
        }
        SelectionOutcome::NothingToClean => {
            // The scope resolved and proved no cleanup unit. That is a plain
            // negative result, not a failure: the same scope cleaned without
            // `-i` completes normally and exits 0, so the two spellings of
            // one scope must agree. The verdict is one line, on stdout,
            // because it is the run's result rather than a diagnostic.
            stdout_line("Nothing to clean.")?;
            return Ok(0);
        }
    };
    let show = options.format == OutputFormat::Human
        && cargo_cleanme::progress::should_show_progress(options.no_progress);
    let renderer = cargo_cleanme::progress::IndicatifRenderer::new(!show, options.verbose);
    let wall_start = std::time::Instant::now();
    // The bar must come down on the failure path too. `?` returned to the
    // top-level error reporter with the bar still live, and `BarState::drop`
    // *finishes* the bar rather than clearing it, so the retained line stayed
    // on screen above the `cargo-cleanme: …` message.
    let premise = cargo_cleanme::cleanup::AdmissionPremise {
        omitted: resolved.omitted.clone(),
    };
    let cleanup = run_engine_guarded(
        &mut resolved,
        &config,
        mode,
        &renderer,
        &policy,
        selector.clone(),
        Some(premise),
        &selection,
        &discovery_filters,
    );
    renderer.finish_and_clear();
    let mut report = cleanup?;
    if options.format != OutputFormat::Log {
        for diagnostic in &resolved.omitted_diagnostics {
            if !initially_emitted_omissions.contains(diagnostic) {
                stderr_line(&format!(
                    "cargo-cleanme: {}",
                    cargo_cleanme::report::escape_path_text(diagnostic)
                ));
            }
        }
    }
    emit_cleanup_result(&mut report, &resolved, options, mode, wall_start)
}

fn build_policy(
    configured: &cargo_cleanme::config::CleanupPolicyConfig,
    overrides: &cargo_cleanme::cli::CleanupOverrides,
) -> cargo_cleanme::cleanup::CleanupPolicy {
    cargo_cleanme::cleanup::CleanupPolicy {
        min_reclaimable_bytes: overrides
            .min_reclaimable_bytes
            .unwrap_or(configured.min_reclaimable_bytes),
        min_inactive_seconds: overrides.older_than.or(configured.min_inactive_seconds),
        // The patterns are matched against canonicalized workspace roots, so a
        // pattern spelled the way the operator's own shell shows it (through a
        // symlink) would match nothing. The configured patterns are rewritten
        // when the config is loaded; the command-line ones need the same
        // rewrite, or an `--exclude` spelled through a symlink would protect
        // nothing and the tree it named would be cleaned anyway.
        include: if overrides.include.is_empty() {
            configured.include.to_vec()
        } else {
            config::canonical_policy_patterns(&overrides.include)
        },
        exclude: if overrides.exclude.is_empty() {
            configured.exclude.to_vec()
        } else {
            config::canonical_policy_patterns(&overrides.exclude)
        },
    }
}

/// A report that says nothing was cleaned.
///
/// Every report this binary builds outside the engine is a report with no
/// results: the scope was blocked, there was nothing to clean, or the
/// roots turned out to be empty. The fields that differ between those are
/// the scope, the diagnostics, the policy, the selector and the mode; the
/// rest are the same in all of them, and spelling them out at every site
/// is how one of them drifts.
fn empty_clean_report(
    mode: cargo_cleanme::cleanup::CleanMode,
    diagnostics: usize,
    scope_blocked: Option<cargo_cleanme::cleanup::ScopeBlock>,
    selected_roots: Vec<std::path::PathBuf>,
    effective_policy: Option<cargo_cleanme::cleanup::CleanupPolicy>,
    selector: Option<cargo_cleanme::cleanup::CleanupSelector>,
) -> cargo_cleanme::cleanup::CleanReport {
    cargo_cleanme::cleanup::CleanReport {
        results: Vec::new(),
        diagnostics,
        failed: 0,
        mode,
        counters: Default::default(),
        scope_blocked,
        unresolved_ownership: Vec::new(),
        out_of_scope_unresolved: 0,
        selected_roots,
        discovered_manifests: 0,
        resolved_workspaces: 0,
        units_considered: 0,
        effective_policy,
        selector,
        roots_blocked: 0,
        unproven_roots: Vec::new(),
    }
}

fn omitted_and_unproven_note_lines(resolved: &ResolvedCleanup, options: RunOptions) -> Vec<String> {
    let mut lines = Vec::new();
    // Bounded, deterministic stderr notes for safely omitted automatic roots.
    // Human mode may name paths; log mode carries only the count in its one
    // line, so paths never reach a retained history pane.
    if !resolved.omitted_diagnostics.is_empty() && options.format != OutputFormat::Log {
        for diagnostic in &resolved.omitted_diagnostics {
            lines.push(format!(
                "cargo-cleanme: {}",
                cargo_cleanme::report::escape_path_text(diagnostic)
            ));
        }
    }
    // The roots whose coverage could not be proven are disclosed, not
    // hidden. A run that skipped them says so on stderr whether or not the
    // report carries a row for them — a root with no workspace under it has
    // no row, and its exclusion is still a fact the operator needs.
    if !resolved.unproven_roots.is_empty() && options.format != OutputFormat::Log {
        for unproven in &resolved.unproven_roots {
            lines.push(format!(
                "cargo-cleanme: learned root {} was skipped: {}",
                sanitize_path(&unproven.root),
                cargo_cleanme::report::escape_path_text(&unproven.detail)
            ));
        }
    }
    lines
}

fn emit_omitted_and_unproven_notes(resolved: &ResolvedCleanup, options: RunOptions) {
    for line in omitted_and_unproven_note_lines(resolved, options) {
        stderr_line(&line);
    }
}

enum BlockedOrEmptyDecision {
    Exit(i32),
    Continue {
        policy: cargo_cleanme::cleanup::CleanupPolicy,
        selector: Option<cargo_cleanme::cleanup::CleanupSelector>,
    },
}

fn emit_blocked_or_empty(
    resolved: &ResolvedCleanup,
    mode: cargo_cleanme::cleanup::CleanMode,
    policy: cargo_cleanme::cleanup::CleanupPolicy,
    selector: Option<cargo_cleanme::cleanup::CleanupSelector>,
    options: RunOptions,
) -> Result<BlockedOrEmptyDecision, AppError> {
    if let Some(block) = resolved.blocked.clone() {
        // An automatic root is a symlink or indeterminately unreadable:
        // omission could conceal an expected scan tree, so nothing is
        // traversed and no Cargo process runs in any mode. This is a typed
        // whole-scope block (exit 1), never a fatal usage error.
        // `diagnostics` counts *filesystem diagnostic notices* on every
        // path. Here nothing was traversed, so the only notices are the
        // omission ones — counted the way the stderr counts them, one per
        // (reason, noun) group, so the JSON agrees with the stderr lines.
        let mut report = empty_clean_report(
            mode,
            resolved.omitted_diagnostics.len(),
            Some(block),
            resolved.roots.clone(),
            Some(policy),
            selector,
        );
        emit_cleanup(&mut report, resolved, &resolved.roots, options, "")?;
        return Ok(BlockedOrEmptyDecision::Exit(1));
    }
    if resolved.roots.is_empty() {
        // A successful no-op, not an error: there was simply nothing bounded
        // to clean. The report still states the resolved operation, scope, and
        // mode, so a machine consumer reads the same shape either way.
        // `diagnostics` counts filesystem diagnostic notices, consistent with
        // the blocked scope above and with the engine path: the omission
        // notices, counted the way the stderr counts them (one per group), so
        // the JSON agrees with the stderr lines.
        let mut empty = empty_clean_report(
            mode,
            resolved.omitted_diagnostics.len(),
            None,
            Vec::new(),
            Some(policy),
            selector,
        );
        let empty_note = if resolved.needs_scan_nudge {
            FULL_COLD_START_NOTE
        } else {
            "no bounded cleanup roots are known; no cleanup commands were run"
        };
        if resolved.needs_scan_nudge && options.format != OutputFormat::Human {
            // JSON/log keep a machine document on stdout; the nudge is human
            // guidance and belongs on stderr.
            stderr_line(&format!("cargo-cleanme: {FULL_COLD_START_NOTE}"));
        }
        emit_cleanup(&mut empty, resolved, &[], options, empty_note)?;
        return Ok(BlockedOrEmptyDecision::Exit(0));
    }
    Ok(BlockedOrEmptyDecision::Continue { policy, selector })
}

fn emit_cleanup_result(
    report: &mut cargo_cleanme::cleanup::CleanReport,
    resolved: &ResolvedCleanup,
    options: RunOptions,
    mode: cargo_cleanme::cleanup::CleanMode,
    wall_start: std::time::Instant,
) -> Result<i32, AppError> {
    if options.format == OutputFormat::Human
        && options.verbose
        && let Some(generation) = resolved.state_generation
    {
        // Which state generation the cleanup used is debugging information, not
        // a result. It belongs to the verbose surface.
        stdout_line(&format!(
            "state generation last_full_at={generation} (Unix seconds)"
        ))?;
    }
    emit_cleanup(report, resolved, &resolved.roots, options, "")?;
    if options.stats {
        let elapsed = wall_start.elapsed();
        // Cleanup --stats must account for the final
        // ownership-universe proof work, not only the initial scan.
        stderr_line(&format!(
            "cleanup stats: mode={:?} {} {} {} {} verification={} elapsed={:.2}s",
            mode,
            report.counters.stats_line(),
            report.counters.timings_line(),
            report.counters.proof_stats_line(),
            report.counters.proof_timings_line(),
            // The gate's cost, measured. `skipped` means the platform
            // walk completed and every learned root was proven by definition,
            // so the verification pass did not run at all.
            match resolved.verification_elapsed {
                Some(duration) => format!("{:.2}s", duration.as_secs_f64()),
                None => "skipped".to_string(),
            },
            elapsed.as_secs_f64(),
        ));
    }
    // An unproven learned root means the requested boundary was not
    // fully cleaned, even when every root that *could* be proven was cleaned
    // successfully. The exit code says so, so an unattended script does not
    // read a partial Full cleanup as a complete one.
    Ok(cleanup_exit_code(report, &resolved.unproven_roots))
}

/// What the selection step decided.
#[derive(Debug)]
enum SelectionOutcome {
    /// Run the engine with this selection.
    Chosen(cargo_cleanme::cleanup::CleanupSelection),
    /// The operator quit the interactive list. Nothing runs.
    Cancelled,
    /// The scope proved no cleanup unit at all. Nothing runs, and the
    /// operator is told so in one plain line.
    NothingToClean,
}

/// Resolve which resolved cleanup units are candidates for this run.
///
/// Without `-i` this is the CLI's declared selection, with `WorkingDirectory`
/// turned into concrete roots. `WorkingDirectory` is the only unresolved form
/// and `resolved()` fails closed rather than falling back to "everything".
///
/// This is a *post-classification* filter: `resolve_cleanup_roots` and
/// `workspace::build_groups` inside the engine still see the full Routine
/// universe, so output shared with a workspace outside the anchor stays
/// `Shared`. Narrowing root selection here instead would promote shared bytes
/// to private.
///
/// With `-i` the operator's choice narrows it further: the interactive path
/// uses the *same* [`cargo_cleanme::cleanup::list_cleanup_candidates`]
/// pipeline the engine uses, so the result is a strictly narrower `Roots`
/// selection — never a way to add, reclassify, or unblock one. The listing is
/// already anchored to the working directory, so `-i` is bounded by where it
/// runs; a bounded `ROOT` and `--full` stay unfiltered because their roots
/// already bound them.
fn resolve_candidate_selection(
    request: &CleanupRequest,
    resolved: &ResolvedCleanup,
    config: &config::Config,
    mode: cargo_cleanme::cleanup::CleanMode,
    options: RunOptions,
    discovery_filters: &cargo_cleanme::domain::DiscoveryFilters,
) -> Result<SelectionOutcome, AppError> {
    if request.interactive {
        // The static preconditions are re-checked here, for the same reason the
        // listing itself is: this function must stay safe on its own. `run_cleanup`
        // already ran them *before* the scope resolution, so the refusal costs no
        // Cargo spawn.
        check_interactive_preconditions(request, &options)?;
    }
    // The declared selection, narrowed by the coverage exclusion. The exclusion
    // is a filter *on top of* the declared selection, so it can only ever
    // remove candidates. The discovery universe stays whole: a shared output
    // between a proven root and an unproven one stays `Shared`. Both arms of
    // this function computed the same value; it is one value, and the
    // interactive precondition still runs before it.
    let anchor = request
        .selection
        .resolved()?
        .excluding(resolved.unproven_roots.clone());
    if !request.interactive {
        return Ok(SelectionOutcome::Chosen(anchor));
    }
    // Progress bars would fight the repainting list, so the listing runs
    // silent. It is a read-only resolution: `cargo metadata` only.
    let silent = cargo_cleanme::progress::IndicatifRenderer::new(true, options.verbose);
    // The working directory anchors selection, not discovery. The declared
    // selection was resolved above, so `-i` on a maintenance scope offers
    // only anchor-matching units. The proof universe stays wide —
    // `resolved.roots` still carry the full Routine set — so shared output
    // stays `Shared`. A bounded `ROOT`/`--full` resolve to `All` and stay
    // unfiltered because their roots already bound them.
    let listing = cargo_cleanme::cleanup::list_cleanup_candidates_with_filters(
        &resolved.roots,
        config.scan.recency_seconds,
        mode,
        &cargo_cleanme::cleanup::SystemCleanupRunner,
        &silent,
        &anchor,
        discovery_filters,
    )?;
    if let Some(block) = listing.scope_blocked {
        // Offering rows from an unproven universe would be a familiar shape in
        // a new costume: the operator would be picking from a list whose
        // classification is exactly what failed.
        let detail =
            cargo_cleanme::cleanup::blocked_listing_detail(&block, &listing.unresolved_ownership);
        return Err(AppError::Config(format!(
            "cannot present an interactive selection: {detail}"
        )));
    }
    interactive_outcome(cargo_cleanme::interactive::run_interactive(
        listing.candidates,
    ))
}

/// Map the interactive surface's result onto the orchestrator's outcomes.
///
/// The three endings are three different facts and must not be collapsed: the
/// operator chose roots, the operator quit, or the scope proved no cleanup
/// unit at all. Only the third is a plain negative result.
fn interactive_outcome(
    result: Result<cargo_cleanme::interactive::SessionResult, String>,
) -> Result<SelectionOutcome, AppError> {
    match result {
        Ok(cargo_cleanme::interactive::SessionResult::Selected(roots)) => Ok(
            SelectionOutcome::Chosen(cargo_cleanme::cleanup::CleanupSelection::Roots(roots)),
        ),
        Ok(cargo_cleanme::interactive::SessionResult::Cancelled) => Ok(SelectionOutcome::Cancelled),
        Ok(cargo_cleanme::interactive::SessionResult::NothingToClean) => {
            Ok(SelectionOutcome::NothingToClean)
        }
        Err(reason) => Err(AppError::Config(reason)),
    }
}

/// Run the combined cleanup engine against admitted roots, defending the
/// narrow race in which an admitted automatic root disappears between
/// admission and the engine's own strict validation.
///
/// On a fatal `InvalidRoot` over an automatic scope, the whole automatic set
/// is reclassified once with fresh metadata and — only when the offender now
/// proves safely omittable — the engine is re-run over the rebuilt universe
/// from scratch. Any other outcome becomes a typed whole-scope block, never a
/// silent sibling cleanup against a stale proof. Explicit scopes propagate
/// the fatal error unchanged.
#[allow(clippy::too_many_arguments)]
fn run_engine_guarded(
    resolved: &mut ResolvedCleanup,
    config: &config::Config,
    mode: cargo_cleanme::cleanup::CleanMode,
    renderer: &cargo_cleanme::progress::IndicatifRenderer,
    policy: &cargo_cleanme::cleanup::CleanupPolicy,
    selector: Option<cargo_cleanme::cleanup::CleanupSelector>,
    premise: Option<cargo_cleanme::cleanup::AdmissionPremise>,
    selection: &cargo_cleanme::cleanup::CleanupSelection,
    discovery_filters: &cargo_cleanme::domain::DiscoveryFilters,
) -> Result<cargo_cleanme::cleanup::CleanReport, AppError> {
    let attempt = |roots: &[std::path::PathBuf],
                   premise: Option<cargo_cleanme::cleanup::AdmissionPremise>| {
        cargo_cleanme::cleanup::clean_with_roots_policy_selector_guarded_with_filters(
            roots,
            config.scan.recency_seconds,
            &config.cleanup.allowed_output_roots,
            mode,
            &cargo_cleanme::cleanup::SystemCleanupRunner,
            renderer,
            policy,
            selector.clone(),
            premise,
            selection,
            discovery_filters,
        )
    };
    match attempt(&resolved.roots, premise.clone()) {
        Ok(report) => Ok(report),
        Err(AppError::InvalidRoot { path, reason }) if resolved.automatic => {
            match cargo_cleanme::policy::classify_cleanup_roots(retry_candidates(resolved)) {
                Ok(reclassified)
                    if reclassified.blocked.is_empty()
                        && reclassified
                            .omitted_paths()
                            .iter()
                            .any(|p| p == std::path::Path::new(&path)) =>
                {
                    adopt_reclassified_roots(resolved, reclassified);
                    if resolved.roots.is_empty() {
                        let diagnostics = resolved.omitted_diagnostics.len();
                        return Ok(empty_clean_report(
                            mode,
                            diagnostics,
                            None,
                            Vec::new(),
                            Some(policy.clone()),
                            selector.clone(),
                        ));
                    }
                    let rebuilt = cargo_cleanme::cleanup::AdmissionPremise {
                        omitted: resolved.omitted.clone(),
                    };
                    let admitted = resolved.roots.clone();
                    let diagnostics = resolved.omitted_diagnostics.len();
                    map_retry_result(
                        attempt(&admitted, Some(rebuilt)),
                        mode,
                        diagnostics,
                        admitted,
                        policy,
                        selector.clone(),
                    )
                }
                _ => Ok(incomplete_discovery_report(
                    mode,
                    resolved.omitted_diagnostics.len(),
                    resolved.roots.clone(),
                    policy,
                    selector.clone(),
                    &path,
                    &reason,
                )),
            }
        }
        Err(e) => Err(e),
    }
}

/// The report for a root that became invalid during admission or retry.
///
/// One shape for both the reclassification-failure branch and a retry that
/// fails with a second `InvalidRoot`: the run executed no cleanup command and
/// reports a typed `IncompleteDiscovery` whole-scope block naming the root.
#[allow(clippy::too_many_arguments)]
fn incomplete_discovery_report(
    mode: cargo_cleanme::cleanup::CleanMode,
    diagnostics: usize,
    roots: Vec<std::path::PathBuf>,
    policy: &cargo_cleanme::cleanup::CleanupPolicy,
    selector: Option<cargo_cleanme::cleanup::CleanupSelector>,
    path: &str,
    reason: &str,
) -> cargo_cleanme::cleanup::CleanReport {
    empty_clean_report(
        mode,
        diagnostics,
        Some(cargo_cleanme::cleanup::ScopeBlock::new(
            cargo_cleanme::cleanup::ScopeBlockReason::IncompleteDiscovery,
            format!(
                "cleanup root {path} became invalid during admission ({reason}); no cleanup commands were run"
            ),
        )),
        roots,
        Some(policy.clone()),
        selector,
    )
}

/// Map the guarded retry's outcome into the engine's typed outcome.
///
/// A second fatal `InvalidRoot` during the retry means the admission race
/// repeated; it becomes the same typed `IncompleteDiscovery` block as a failed
/// reclassification instead of escaping as a fatal configuration error. Any
/// other error propagates unchanged.
fn map_retry_result(
    result: Result<cargo_cleanme::cleanup::CleanReport, AppError>,
    mode: cargo_cleanme::cleanup::CleanMode,
    diagnostics: usize,
    roots: Vec<std::path::PathBuf>,
    policy: &cargo_cleanme::cleanup::CleanupPolicy,
    selector: Option<cargo_cleanme::cleanup::CleanupSelector>,
) -> Result<cargo_cleanme::cleanup::CleanReport, AppError> {
    match result {
        Ok(report) => Ok(report),
        Err(AppError::InvalidRoot { path, reason }) => Ok(incomplete_discovery_report(
            mode,
            diagnostics,
            roots,
            policy,
            selector,
            &path,
            &reason,
        )),
        Err(other) => Err(other),
    }
}

/// Adopt a successful reclassification into the resolved scope.
///
/// The retry changes the admitted root set and can add omission diagnostics.
/// Everything downstream (the empty-retry count, verbose combined roots, quiet
/// relative rendering, and the late note emission) must see the adopted set,
/// not the stale pre-retry one. Operator provenance is pruned to paths that
/// remain admitted.
fn adopt_reclassified_roots(
    resolved: &mut ResolvedCleanup,
    classified: cargo_cleanme::policy::ClassifiedRoots,
) {
    let omitted_diagnostics = classified.omission_diagnostics();
    let omitted = classified.omitted;
    let admitted = collapse_roots(classified.admitted);
    resolved
        .operator_roots
        .retain(|root| admitted.iter().any(|admitted| admitted == root));
    resolved.roots = admitted;
    resolved.omitted = omitted;
    resolved.omitted_diagnostics = omitted_diagnostics;
}

/// The candidate set for the guarded retry, preserving operator provenance.
///
/// The initial admission classified every root by provenance before
/// collapse. Rebuilding the retry set as all-automatic would reapply the
/// maintainability rule to an operator root and could silently omit it.
fn retry_candidates(resolved: &ResolvedCleanup) -> cargo_cleanme::policy::CleanupCandidates {
    resolved
        .roots
        .iter()
        .map(|root| {
            let provenance = if resolved.operator_roots.contains(root) {
                cargo_cleanme::policy::RootProvenance::Operator
            } else {
                cargo_cleanme::policy::RootProvenance::Automatic
            };
            (root.clone(), provenance)
        })
        .collect()
}

/// The fail-closed rule for a Full cleanup that proved nothing.
///
/// If no learned root could be proven, the operation proves nothing: it
/// blocks with the standard unproven-ownership reason instead of exiting 0
/// with zero rows. The silent no-op is exactly that shape — an
/// operator script reading "success" for a cleanup that never ran.
///
/// `None` when there was nothing to prove *and* nothing that failed: an
/// empty scope is an honest no-op, not a failure.
fn zero_proven_block(
    unproven: &[cargo_cleanme::domain::UnprovenRoot],
) -> Option<cargo_cleanme::cleanup::ScopeBlock> {
    if unproven.is_empty() {
        return None;
    }
    let mut paths: Vec<String> = unproven.iter().map(|u| sanitize_path(&u.root)).collect();
    paths.sort();
    Some(cargo_cleanme::cleanup::ScopeBlock::new(
        cargo_cleanme::cleanup::ScopeBlockReason::OwnershipUnproven,
        format!(
            "no learned root could be proven: {} root(s) had incomplete coverage ({}); \
             no cleanup commands were run — run `cargo cleanme scan` for the read-only \
             inventory, or `cargo cleanme ROOT` for a bounded scope",
            paths.len(),
            paths.join(", ")
        ),
    ))
}

/// An unproven learned root means the requested boundary was not fully
/// cleaned, even when every root that *could* be proven was cleaned
/// successfully. The exit code says so, so an unattended script does not read
/// a partial Full cleanup as a complete one.
fn cleanup_exit_code(
    report: &cargo_cleanme::cleanup::CleanReport,
    unproven: &[cargo_cleanme::domain::UnprovenRoot],
) -> i32 {
    let held = report.roots_blocked > 0
        || report.results.iter().any(|row| {
            matches!(
                row.reason_code,
                cargo_cleanme::cleanup::CleanupReasonCode::SkippedRootBlocked
                    | cargo_cleanme::cleanup::CleanupReasonCode::SkippedOutputClaim
            )
        });
    if report.failed > 0 || report.scope_blocked.is_some() || !unproven.is_empty() || held {
        1
    } else {
        0
    }
}

/// Turn the Full gate's verdict into a resolved cleanup scope.
///
/// Every learned root — proven or not — is admitted as a cleanup **root**.
/// Withholding an unproven root would narrow the *discovery* universe: the
/// other claimant of a shared output would never be seen, and those bytes
/// would be promoted from `Shared` to `PrivateBounded` — the forbidden
/// shortcut. The unproven root's workspaces are removed from the *candidate*
/// set by the selection, never from the discovery set.
///
/// The fail-closed condition is about the **proof**, not about the admitted
/// roots: an unproven root is admitted as a root precisely so that its
/// workspaces are still *seen*; it is never a candidate. If the gate proved no
/// root at all while there were roots to judge, the operation proves nothing,
/// and exiting 0 with zero rows would be the silent no-op — an operator
/// script reading "success" for a cleanup that never ran.
fn resolve_full_verdict(
    verdict: cargo_cleanme::policy::FullCleanupVerdict,
    verification_elapsed: Option<std::time::Duration>,
) -> Result<ResolvedCleanup, AppError> {
    let unproven = verdict.unproven.clone();
    let proven_count = verdict.proven.len();
    let mut resolved = admit_automatic(
        verdict.admitted_roots(),
        cargo_cleanme::policy::CleanupCandidates::new,
        "full",
        verdict.generation,
    )?;
    resolved.unproven_roots = unproven.clone();
    resolved.verification_elapsed = verification_elapsed;
    if proven_count == 0 && !unproven.is_empty() {
        resolved.blocked = zero_proven_block(&resolved.unproven_roots);
    }
    Ok(resolved)
}

/// Human guidance when `--full` has no learned roots to clean.
const FULL_COLD_START_NOTE: &str = "Nothing to clean.\n\n\
No learned project roots are known yet. Run `cargo cleanme scan` to walk the \
machine and learn where Cargo projects live — that can take several minutes. \
Then `cargo cleanme --full` cleans those learned roots. \
`cargo cleanme scan ROOT` learns only under one directory.";

/// Resolve `--full` from persisted learned roots — no platform walk.
///
/// `cargo cleanme scan` (or `scan ROOT`) is what learns and updates that list.
/// This path loads it, measures each root's coverage, and cleans the ones it
/// can prove.
fn resolve_full_from_learned(
    config: &config::Config,
    options: RunOptions,
) -> Result<ResolvedCleanup, AppError> {
    let loaded = cargo_cleanme::discovery_state::load_default();
    let Some((prior, replacing_invalid)) =
        cargo_cleanme::discovery_state::full_reconciliation_prior(&loaded)
    else {
        if let Some(message) = loaded.diagnostic() {
            stderr_line(&format!(
                "cargo-cleanme: {}; Full cleanup has no learned roots to use",
                cargo_cleanme::report::escape_path_text(&message)
            ));
        }
        return Ok(ResolvedCleanup {
            roots: Vec::new(),
            operator_roots: Vec::new(),
            scope_label: "full",
            state_generation: None,
            omitted_diagnostics: Vec::new(),
            omitted: Vec::new(),
            blocked: None,
            unproven_roots: Vec::new(),
            verification_elapsed: None,
            automatic: true,
            needs_scan_nudge: true,
        });
    };
    if replacing_invalid && let Some(message) = loaded.diagnostic() {
        stderr_line(&format!(
            "cargo-cleanme: {}; Full cleanup has no learned roots to use",
            cargo_cleanme::report::escape_path_text(&message)
        ));
    }
    let mut notices = Vec::new();
    let gone = cargo_cleanme::discovery_state::absent_learned_roots(&prior);
    if !remember_only_existing_learned_roots(&prior, &mut notices) {
        stderr_line(
            "cargo-cleanme: discovery state was not saved; cleaning the in-memory learned roots only",
        );
    }
    if options.verbose {
        note_absent_learned_roots(&gone, &mut notices);
    }
    for notice in &notices {
        stderr_line(&format!(
            "cargo-cleanme: {}",
            cargo_cleanme::report::escape_path_text(notice)
        ));
    }
    let state = cargo_cleanme::discovery_state::without_learned_roots(&prior, &gone);
    if state.learned_roots.is_empty() {
        return Ok(ResolvedCleanup {
            roots: Vec::new(),
            operator_roots: Vec::new(),
            scope_label: "full",
            state_generation: state.last_full_at,
            omitted_diagnostics: Vec::new(),
            omitted: Vec::new(),
            blocked: None,
            unproven_roots: Vec::new(),
            verification_elapsed: None,
            automatic: true,
            needs_scan_nudge: true,
        });
    }
    let roots: Vec<_> = state
        .learned_roots
        .iter()
        .map(|root| root.path.clone())
        .collect();
    let (coverage, verification_elapsed) = verify_learned_roots(&roots, config, options)?;
    // Always judge from the per-root coverage pass: there is no platform walk
    // whose completion could prove every root by definition.
    let verdict =
        cargo_cleanme::policy::full_cleanup_roots(1, Some(state), Some(coverage.as_slice()))?;
    resolve_full_verdict(verdict, Some(verification_elapsed))
}

/// Measure coverage for each learned root as its own walk root.
fn verify_learned_roots(
    roots: &[std::path::PathBuf],
    config: &config::Config,
    options: RunOptions,
) -> Result<
    (
        Vec<cargo_cleanme::domain::RootCoverage>,
        std::time::Duration,
    ),
    AppError,
> {
    let policy = cargo_cleanme::policy::resolve(
        cargo_cleanme::domain::ScanRequest {
            cli_root: None,
            full: true,
        },
        &config.scan,
    )?;
    let show = options.format == OutputFormat::Human
        && cargo_cleanme::progress::should_show_progress(options.no_progress);
    let renderer = cargo_cleanme::progress::IndicatifRenderer::new(!show, options.verbose);
    let observer: &dyn cargo_cleanme::progress::ProgressObserver = &renderer;
    observer.phase(cargo_cleanme::progress::ScanPhase::Discovery);
    let started = std::time::Instant::now();
    let coverage = cargo_cleanme::discovery::verify_root_coverage(roots, &policy, observer);
    renderer.finish_and_clear();
    let (coverage, _diagnostics) = coverage?;
    Ok((coverage, started.elapsed()))
}

/// Resolve a cleanup scope into concrete bounded roots and its machine label.
///
/// The label always describes the scope that was actually resolved, never the
/// flags that were passed, because it is a machine contract.
fn resolve_cleanup_roots(
    scope: &CleanupScope,
    _config_path: &std::path::Path,
    config: &config::Config,
    options: RunOptions,
    runner: &dyn cargo_cleanme::workspace::CargoRunner,
) -> Result<ResolvedCleanup, AppError> {
    match scope {
        CleanupScope::Root(root) => {
            // Explicit roots stay authoritative: no omission, no fallback to
            // a smaller implicit set. The engine's strict validation reports
            // the defect as a fatal usage error.
            let absolute = cli::absolutize_root(root)?;
            let classified = cargo_cleanme::policy::classify_cleanup_roots(vec![(
                absolute,
                cargo_cleanme::policy::RootProvenance::Explicit,
            )])?;
            Ok(resolved_explicit(collapse_roots(classified.admitted), None))
        }
        CleanupScope::Full => resolve_full_from_learned(config, options),
        // Bare maintenance and `clean` with no scope selector land here and use
        // exactly the same maintenance policy: a configured legacy
        // `scan.root` is an exclusive Explicit override, otherwise bounded
        // seed roots plus active learned roots form the Routine scope.
        CleanupScope::Maintenance => {
            if config.scan.root.is_some() {
                // The configured-root override is the scope that gets cleaned.
                // Discarding it produced a bare maintenance run that reported a
                // successful Explicit no-op it never performed.
                let policy = cargo_cleanme::policy::resolve(
                    cargo_cleanme::domain::ScanRequest {
                        cli_root: None,
                        full: false,
                    },
                    &config.scan,
                )?;
                let ScanScope::Explicit(root) = policy.scope else {
                    return Err(AppError::Config(
                        "maintenance scope resolved to a global scan, which is unreachable; \
                         refusing to treat it as an empty cleanup scope"
                            .into(),
                    ));
                };
                let classified = cargo_cleanme::policy::classify_cleanup_roots(vec![(
                    root,
                    cargo_cleanme::policy::RootProvenance::Explicit,
                )])?;
                return Ok(resolved_explicit(
                    collapse_roots(classified.admitted),
                    match cargo_cleanme::discovery_state::load_default() {
                        cargo_cleanme::discovery_state::StateLoad::Loaded(state) => {
                            state.last_full_at
                        }
                        _ => None,
                    },
                ));
            }
            // Cleanup admission classifies the raw candidates — never the
            // canonicalized `policy.scope` set, whose collapse would already
            // have resolved a symlinked root into its target and hidden the
            // invalid identity. With no configured root the discarded
            // `policy::resolve` call would only load state a second time and
            // print its diagnostic twice, so load state once here.
            let home = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf());
            let Some(home) = home else {
                return admit_automatic(
                    Vec::new(),
                    cargo_cleanme::policy::CleanupCandidates::new,
                    "routine",
                    None,
                );
            };
            let load = cargo_cleanme::discovery_state::load_default();
            let generation = match &load {
                cargo_cleanme::discovery_state::StateLoad::Loaded(state) => state.last_full_at,
                _ => None,
            };
            let (entries, warning) = cargo_cleanme::policy::routine_cleanup_candidates(
                &home,
                config.scan.learned_root_retention_days,
                load,
            );
            if let Some(warning) = warning {
                stderr_line(&format!(
                    "cargo-cleanme: {}; using seed/configured Routine roots",
                    cargo_cleanme::report::escape_path_text(&warning)
                ));
            }
            // The working directory joins the maintenance
            // scope. The universe may only ever grow, so the
            // operator's roots are *added* to the routine candidates
            // — never substituted for them. A narrower scope would
            // promote `shared` bytes to `private`, the only class that
            // authorizes deletion.
            admit_automatic(
                entries,
                || working_directory_entries(runner),
                "routine",
                generation,
            )
        }
    }
}

/// The working directory's scope roots.
///
/// The working directory is read with the same spelling the anchor uses
/// (`std::env::current_dir`, unresolved), so the scope root and the anchor
/// agree on one path. An unreadable working directory contributes no root at
/// all; the anchor's own resolution is what turns that into a usage error, so
/// the two cannot disagree about whether the operator has a position.
fn working_directory_scope_paths(
    runner: &dyn cargo_cleanme::workspace::CargoRunner,
) -> Vec<std::path::PathBuf> {
    let Ok(cwd) = std::env::current_dir() else {
        return Vec::new();
    };
    cargo_cleanme::workspace::working_directory_scope_roots(&cwd, runner)
}

/// The working directory's scope roots as operator-provenance candidates.
///
/// The operator chose these roots by standing where they stand, so they carry
/// operator provenance: the maintainability rule does not apply to them, and
/// every other defect keeps the automatic root's handling — a symlinked root
/// blocks the scope rather than being followed.
fn working_directory_entries(
    runner: &dyn cargo_cleanme::workspace::CargoRunner,
) -> cargo_cleanme::policy::CleanupCandidates {
    working_directory_scope_paths(runner)
        .into_iter()
        .map(|path| (path, cargo_cleanme::policy::RootProvenance::Operator))
        .collect()
}

/// Whether the working directory lies outside the scope the routine roots
/// already reach.
///
/// The working directory joins the maintenance scope only when the Routine
/// scope does not already reach it. Two cases are excluded, and both for the
/// same reason — the bounded machine-wide sweep must stay bounded:
///
/// - it is *inside* a routine root: the routine scope already discovers it,
///   so adding it is redundant;
/// - it *contains* a routine root: adding it widens a bounded sweep of the
///   known roots into a sweep of everything under the operator's directory.
///   That is a different operation; it drags in the origins the
///   maintainability rule excludes, and those unresolvable manifests sit
///   inside the proof boundary and block the run.
///
/// A bounded `ROOT` is the spelling for that wider sweep.
///
/// The comparison is canonical-or-raw on both sides, so a symlinked prefix
/// (macOS `/var` vs `/private/var`) cannot make two unrelated roots look
/// related, nor make related ones look unrelated.
fn working_directory_is_unreached(routine_roots: &[std::path::PathBuf]) -> bool {
    let Ok(cwd) = std::env::current_dir() else {
        return false;
    };
    !routine_roots
        .iter()
        .any(|root| roots_are_related(root, &cwd))
}

/// Whether two roots are in an ancestor relationship, one containing the other.
fn roots_are_related(a: &std::path::Path, b: &std::path::Path) -> bool {
    let canonical = |path: &std::path::Path| canonical_or_raw(path);
    let (a, b) = (canonical(a), canonical(b));
    a.starts_with(&b) || b.starts_with(&a)
}

/// Canonicalize a path, remembering the answer.
///
/// The Full reconciliation asks for the same manifest twice — once through the
/// resolved workspace member and once through the discovered manifest — and
/// every canonicalization walks the path component by component. The answer
/// depends only on the path, so it is asked for once.
fn canonicalize_cached(
    cache: &mut std::collections::HashMap<std::path::PathBuf, std::path::PathBuf>,
    path: &std::path::Path,
) -> std::path::PathBuf {
    if let Some(cached) = cache.get(path) {
        return cached.clone();
    }
    let canonical = canonical_or_raw(path);
    cache.insert(path.to_path_buf(), canonical.clone());
    canonical
}

/// The number of characters a sanitized path is bounded to.
///
/// The bound is applied to the *escaped* text, so a path of control
/// characters cannot push the visible text past the bound by rendering
/// shorter than it is.
const SANITIZED_PATH_CHARS: usize = 200;

/// A path rendered for a human-readable report.
///
/// Control characters are escaped and the text is bounded, so a path the
/// operator did not choose cannot rewrite the report's own layout. The
/// escaping is the shared one — the same routine the library's report and
/// selection surfaces use.
fn sanitize_path_text(path: &str) -> String {
    let escaped = cargo_cleanme::report::escape_path_text(path);
    if escaped.chars().count() <= SANITIZED_PATH_CHARS {
        return escaped.into_owned();
    }
    // Cut between source characters, never inside an escaped control token:
    // taking 200 escaped characters can split a token and leave the report
    // with a dangling half-sequence. The escaped form of one character is at
    // most eight characters, and the bound is fixed, so this loop is short.
    let mut out = String::new();
    let mut used = 0usize;
    for c in path.chars() {
        let source = c.to_string();
        let piece = cargo_cleanme::report::escape_path_text(&source);
        let width = piece.chars().count();
        if used + width > SANITIZED_PATH_CHARS {
            break;
        }
        out.push_str(&piece);
        used += width;
    }
    out
}

/// Escape a path without the report bound, for commands whose output is the
/// path itself (`config path`, `config edit` success). Truncating the answer
/// to "which file?" is worse than a long line.
fn escaped_path(path: &std::path::Path) -> String {
    cargo_cleanme::report::escape_path_text(&path.display().to_string()).into_owned()
}

/// A path rendered for a human-readable report.
///
/// The one place a path becomes report text: the escaping and the bound
/// are applied once, and every call site says `sanitize_path(path)`
/// instead of spelling the conversion out.
fn sanitize_path(path: &std::path::Path) -> String {
    sanitize_path_text(&path.display().to_string())
}

/// Admit one automatic (Routine/Full) candidate set: classify by provenance
/// before collapse, collapse admitted paths only, remember omissions for the
/// late pre-spawn recheck, and convert symlink/uncertain roots into a typed
/// whole-scope block instead of a fatal error or a silent scope reduction.
fn admit_automatic<F>(
    entries: cargo_cleanme::policy::CleanupCandidates,
    operator_entries: F,
    scope_label: &'static str,
    state_generation: Option<u64>,
) -> Result<ResolvedCleanup, AppError>
where
    F: FnOnce() -> cargo_cleanme::policy::CleanupCandidates,
{
    // Automatic entries never produce a fatal classification error (only
    // Explicit does), but a panic would exit 101 outside the 0/1/2 contract.
    // Propagate as a usage error instead.
    let classified = cargo_cleanme::policy::classify_cleanup_roots(entries)
        .map_err(|e| AppError::Config(format!("automatic cleanup classification failed: {e}")))?;
    // The working directory joins only when the Routine scope does
    // not already reach it. The decision is made against the *admitted*
    // routine roots, so a root the maintainability rule refuses — an agent
    // worktree, say — does not count as the routine scope reaching the
    // operator's directory.
    let operator_classified = if working_directory_is_unreached(&classified.admitted) {
        cargo_cleanme::policy::classify_cleanup_roots(operator_entries())
            .map_err(|e| AppError::Config(format!("operator root classification failed: {e}")))?
    } else {
        cargo_cleanme::policy::ClassifiedRoots::default()
    };
    let operator_roots = collapse_roots(operator_classified.admitted.clone());
    let mut classified = classified;
    classified.admitted.extend(operator_classified.admitted);
    classified.omitted.extend(operator_classified.omitted);
    classified.blocked.extend(operator_classified.blocked);
    let omitted = classified.omitted.clone();
    let omitted_diagnostics = classified.omission_diagnostics();
    let blocked = if classified.blocked.is_empty() {
        None
    } else {
        // The block names the roots that caused it and why. A count alone
        // tells the operator that something is wrong but not what, and these
        // roots are the only thing they can act on: the sample is bounded so
        // a machine with many of them still gets a readable report.
        let mut entries: Vec<(String, String)> = classified
            .blocked
            .iter()
            .map(|b| (sanitize_path(&b.path), b.reason.clone()))
            .collect();
        entries.sort();
        let examples: Vec<String> = entries
            .iter()
            .take(3)
            .map(|(path, reason)| format!("{path} ({reason})"))
            .collect();
        let sample = if examples.is_empty() {
            String::new()
        } else {
            format!("; examples: {}", examples.join(", "))
        };
        Some(cargo_cleanme::cleanup::ScopeBlock::new(
            cargo_cleanme::cleanup::ScopeBlockReason::IncompleteDiscovery,
            format!(
                "automatic cleanup scope is uncertain for {} root(s); no cleanup commands were run{sample}",
                entries.len(),
            ),
        ))
    };
    Ok(ResolvedCleanup {
        roots: collapse_roots(classified.admitted),
        operator_roots,
        scope_label,
        state_generation,
        omitted_diagnostics,
        omitted,
        blocked,
        unproven_roots: Vec::new(),
        verification_elapsed: None,
        automatic: true,
        needs_scan_nudge: false,
    })
}

/// Emit the resolved cleanup report in the selected format.
///
/// The scope label comes from the resolved scope, so a JSON consumer never has
/// to infer operation/scope/mode from argv spelling.
fn emit_cleanup(
    report: &mut cargo_cleanme::cleanup::CleanReport,
    resolved: &ResolvedCleanup,
    roots: &[std::path::PathBuf],
    options: RunOptions,
    empty_note: &str,
) -> Result<(), AppError> {
    // The learned roots whose coverage could not be proven decide the exit
    // code, so the report carries them into the machine contract. The
    // resolution knows them and the engine does not, so this is the one
    // place both are in scope.
    report.unproven_roots = resolved.unproven_roots.clone();
    if options.format == OutputFormat::Json {
        // Like scan: serialization failure is a usage error (exit 2), never a
        // panic (exit 101).
        let document = serde_json::to_string(&cargo_cleanme::output::cleanup(
            report,
            resolved.scope_label,
            resolved.state_generation,
        ))
        .map_err(|e| AppError::Config(format!("cannot serialize JSON report: {e}")))?;
        stdout_line(&document)?;
    } else if options.format == OutputFormat::Log {
        stdout_line(&cargo_cleanme::output::log::cleanup(
            report,
            resolved.scope_label,
        ))?;
    } else if !empty_note.is_empty() {
        stdout_line(empty_note)?;
    } else if report_has_nothing_to_report(report) {
        // A run that cleaned nothing, skipped nothing, proved no
        // unresolvable ownership and was not blocked has said everything
        // there is to say. The operator gets one plain line instead of a
        // scope census and a summary of zeroes.
        stdout_line("Nothing to clean.")?;
    } else {
        let human = human_options(options, human_cleanup_roots(resolved));
        if options.verbose {
            // The verbose surface is the debugging surface: it keeps the
            // preamble that names the roots the run walked.
            stdout_line(&format!(
                "combined roots {}\n{}",
                roots
                    .iter()
                    .map(|r| sanitize_path(r))
                    .collect::<Vec<_>>()
                    .join(", "),
                report.render(&human)
            ))?;
        } else {
            stdout_line(&report.render(&human))?;
        }
    }
    Ok(())
}

/// The human surface's rendering options for a run.
///
/// The verbose surface spells every path absolutely — it is the debugging
/// surface. The quiet surface spells a bounded scope's paths relative to the
/// scope root.
fn human_options(
    options: RunOptions,
    roots: Vec<std::path::PathBuf>,
) -> cargo_cleanme::report::HumanOptions {
    if options.verbose {
        cargo_cleanme::report::HumanOptions::verbose()
    } else {
        cargo_cleanme::report::HumanOptions::quiet(roots)
    }
}

/// The scope roots a cleanup report's paths are shown relative to.
///
/// A Full cleanup has no single root — it is the platform — so its paths stay
/// absolute. Every other scope is bounded.
fn human_cleanup_roots(resolved: &ResolvedCleanup) -> Vec<std::path::PathBuf> {
    if resolved.scope_label == "full" {
        Vec::new()
    } else {
        resolved.roots.clone()
    }
}

/// The scope roots a scan report's paths are shown relative to.
fn human_scan_roots(scope: &cargo_cleanme::domain::ScanScope) -> Vec<std::path::PathBuf> {
    match scope {
        cargo_cleanme::domain::ScanScope::Explicit(root) => {
            vec![absolutize_for_display(root)]
        }
        cargo_cleanme::domain::ScanScope::ExplicitRoots(roots) => {
            roots.iter().map(|r| absolutize_for_display(r)).collect()
        }
        cargo_cleanme::domain::ScanScope::Routine(roots) => {
            roots.iter().map(|r| absolutize_for_display(r)).collect()
        }
        // The Full scope is the platform root: a relative path under `/` would
        // name a fragment, not a place.
        cargo_cleanme::domain::ScanScope::Global(_) => Vec::new(),
    }
}

/// The absolute spelling of a scope root, for the relative-path base.
///
/// The scope keeps the root as the operator spelled it (`scan .`), while the
/// report's paths are absolute. The base has to be absolute too, or the two
/// never match and every path stays absolute.
///
/// It has to be **canonical** as well. The report's paths are canonical
/// (`workspace::canonical_or_absolute`), and the relative-path rule is a
/// component-wise `strip_prefix`: a lexical base and a canonical path never
/// match, so under a symlinked root every path stayed absolute — while the
/// cleanup surface, whose roots go through `collapse_roots` (which
/// canonicalizes), rendered the *same* root relatively. The two surfaces of
/// one tool disagreed about one root.
fn absolutize_for_display(root: &std::path::Path) -> std::path::PathBuf {
    let absolute = cargo_cleanme::cli::absolutize_root(root).unwrap_or_else(|_| root.to_path_buf());
    canonical_or_raw(&absolute)
}

/// Whether a cleanup report carries nothing beyond the empty case.
///
/// Every term is a thing the operator would otherwise need to read: rows
/// (cleaned, previewed, simulated, skipped, failed), ownership the run could
/// not prove, participants it reported out of scope, a scope block, a
/// discovery diagnostic, and a failure. A report with none of them describes
/// a run that found nothing and did nothing, which has one true sentence.
fn report_has_nothing_to_report(report: &cargo_cleanme::cleanup::CleanReport) -> bool {
    report.results.is_empty()
        && report.unresolved_ownership.is_empty()
        && report.out_of_scope_unresolved == 0
        && report.scope_blocked.is_none()
        && report.failed == 0
        && report.diagnostics == 0
}

fn collapse_roots(roots: Vec<std::path::PathBuf>) -> Vec<std::path::PathBuf> {
    // The collapse itself is the shared one (`traverse::collapse_outermost`):
    // canonicalise, dedup, drop nested roots. The scan and display surfaces
    // keep a root's own spelling when it does not resolve, where the cleanup
    // surface fails closed.
    cargo_cleanme::traverse::collapse_outermost(roots)
        .into_iter()
        .map(|root| root.spelling)
        .collect()
}

/// The JSON `scope` label must describe the scope that was actually resolved,
/// not the flags that were passed.
///
/// Deriving it from `full` / `root.is_some()` was wrong for a configured
/// Write `prior` back with learned roots that no longer exist removed.
///
/// The generation timestamp is unchanged. Roots the walk merely failed to see
/// stay. Returns whether the write succeeded; an empty removal is success and
/// writes nothing.
fn remember_only_existing_learned_roots(
    prior: &cargo_cleanme::discovery_state::DiscoveryState,
    notices: &mut Vec<String>,
) -> bool {
    let gone = cargo_cleanme::discovery_state::absent_learned_roots(prior);
    if gone.is_empty() {
        return true;
    }
    let pruned = cargo_cleanme::discovery_state::without_learned_roots(prior, &gone);
    match cargo_cleanme::discovery_state::publish(&pruned) {
        Ok(()) => true,
        Err(error) => {
            notices.push(format!("discovery state was not saved: {error}"));
            false
        }
    }
}

/// Verbose-only note naming learned roots whose directories are gone.
fn note_absent_learned_roots(gone: &[std::path::PathBuf], notices: &mut Vec<String>) {
    if gone.is_empty() {
        return;
    }
    let mut paths: Vec<String> = gone.iter().map(|path| sanitize_path(path)).collect();
    paths.sort();
    let extra = paths.len().saturating_sub(3);
    let shown = paths.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    let sample = if extra == 0 {
        shown
    } else {
        format!("{shown}, and {extra} more")
    };
    notices.push(format!(
        "pruned {} learned root(s) that no longer exist: {sample}",
        paths.len()
    ));
}

/// `scan.root`: `policy::resolve` turns that into `ScanScope::Explicit`, so a
/// scan pinned to one root reported `"routine"`. The label is a machine
/// contract (`plans/output-schema-v1.md`), so it is derived from the resolved
/// policy — the single source of truth for what was scanned.
fn scope_label(scope: &ScanScope) -> &'static str {
    match scope {
        ScanScope::Global(_) => "full",
        ScanScope::Explicit(_) | ScanScope::ExplicitRoots(_) => "explicit",
        ScanScope::Routine(_) => "routine",
    }
}

/// Whether a scan writes its report to stdout.
///
/// Not a formatting choice: an *internal* scan — the Full reconciliation
/// `--full` runs to refresh learned state — must not write anything to
/// stdout, because the caller is about to write the report the user asked for.
/// Emitting both would put an unrelated document ahead of the cleanup report
/// and, in JSON mode, would emit two JSON documents in one invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EmitReport {
    Yes,
    No,
}

/// The outcome of one scan: the process exit code.
///
/// The generation a Full scan reconciled is not carried here. A Full scan
/// publishes it into the learned-root state; the Full *cleanup* is a
/// separate operation that resolves from that persisted state and verifies
/// each root's coverage before a root can become a candidate. A failed
/// publication stays a stderr warning, and a Full cleanup with no persisted
/// generation is refused rather than run against a stale one.
struct ScanOutcome {
    code: i32,
}

fn run_scan(
    intent: ScanIntent,
    config_path: &std::path::Path,
    options: RunOptions,
    emit_report: EmitReport,
    reconciliation_mode: cargo_cleanme::discovery_state::ReconciliationMode,
) -> Result<ScanOutcome, AppError> {
    use cargo_cleanme::{domain, progress};
    use std::time::SystemTime;

    let scan_start = SystemTime::now();
    let wall_start = std::time::Instant::now();
    let c = config::load_or_create(config_path)?;
    // Rootless `scan` is Full and never consults a configured `scan.root`:
    // configuration must not be able to silently narrow the canonical
    // reconciliation command. `scan ROOT` is the explicit CLI override.
    let (root, full) = match intent {
        ScanIntent::Full => (None, true),
        // The scan root is folded against the invocation directory *lexically*,
        // exactly as the cleanup path folds it (`cli::absolutize_root`).
        //
        // The two spellings of one relative root have to agree. The OS
        // resolves `..` physically — through symlinks — while Cargo resolves
        // a manifest path lexically, so a root that crossed a symlink made the
        // scan discover a manifest it could then not resolve, and report an
        // empty inventory with exit 0.
        ScanIntent::Explicit(root) => (Some(cli::absolutize_root(&root)?), false),
    };
    // Kept for the Explicit post-resolution learn step: `policy::resolve`
    // consumes `root`, and a bounded scan still has to know which directory
    // may update the global learned list.
    let scoped_learn_root = root.clone();
    let policy = cargo_cleanme::policy::resolve(
        domain::ScanRequest {
            cli_root: root,
            full,
        },
        &c.scan,
    )?;
    let recency = policy.recency;

    // Inline progress is transient stderr state; final report remains stdout.
    // Non-TTY or `--no-progress` forces the no-op path without control noise.
    let show = options.format == OutputFormat::Human
        && progress::should_show_progress(options.no_progress);
    let renderer = progress::IndicatifRenderer::new(!show, options.verbose);
    // Progress-render failure must degrade to hidden rather than fail a scan.
    // Construction is infallible; refresh throttling bounds overhead.
    let observer: &dyn progress::ProgressObserver = &renderer;
    observer.phase(progress::ScanPhase::Discovery);

    // Manifest-first discovery (no sibling target required). A discovery
    // failure returns through `?`, which would drop the renderer with live
    // bars — and `BarState::drop` *finishes* a live bar into a retained line
    // instead of clearing it — so the bars come down first. (Hidden renderer:
    // no-op.)
    let discovery_start = std::time::Instant::now();
    let discovered = match cargo_cleanme::discovery::discover_manifests_with_attribution(
        &policy,
        observer,
        options.stats,
    ) {
        Ok(discovered) => discovered,
        Err(error) => {
            renderer.finish_and_clear();
            return Err(error);
        }
    };
    observer.discovery_issues(discovered.diagnostics.len() as u64);
    let discovery_elapsed = discovery_start.elapsed();
    let full_traversal_complete = discovered.coverage_complete
        && !discovered.diagnostics.iter().any(|d| {
            d.category == domain::DiagnosticCategory::PlatformRoot
                && d.severity == domain::DiagnosticSeverity::Error
        });
    let mut counters = discovered.counters.clone();
    counters.discovery_nanos = counters
        .discovery_nanos
        .saturating_add(cargo_cleanme::domain::elapsed_nanos(discovery_elapsed));
    let uncertainty: Vec<std::path::PathBuf> = discovered
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d.category,
                domain::DiagnosticCategory::PermissionDenied
                    | domain::DiagnosticCategory::Metadata
                    | domain::DiagnosticCategory::Vanished
            )
        })
        .filter_map(|d| d.path.clone())
        .collect();
    let mut diagnostics: Vec<domain::ScanDiagnostic> = discovered.diagnostics;
    let manifests = discovered.manifests;
    counters.manifests_found = manifests.len() as u64;

    observer.phase(progress::ScanPhase::Resolution);
    let resolution_start = std::time::Instant::now();
    let runner = cargo_cleanme::workspace::SystemCargoRunner;
    let workspaces = cargo_cleanme::workspace::resolve_workspaces(
        &manifests,
        &runner,
        &mut counters,
        &mut diagnostics,
        observer,
    );
    counters.resolution_nanos =
        counters
            .resolution_nanos
            .saturating_add(cargo_cleanme::domain::elapsed_nanos(
                resolution_start.elapsed(),
            ));

    let loaded_state = cargo_cleanme::discovery_state::load_default();
    // State notices are collected here and fanned out to stderr only after
    // `finish_and_clear`: a raw `eprintln!` while the bars are live bypasses
    // the coordinated draw target and corrupts the frame, orphaning bar lines
    // that survive the clear as stray terminal rows.
    let mut pending_notices: Vec<String> = Vec::new();
    if full {
        let selected = cargo_cleanme::discovery_state::full_reconciliation_prior(&loaded_state);
        if let Some((prior, replacing_invalid)) = selected {
            let now = cargo_cleanme::discovery_state::now_seconds();
            let mut resolved_by_manifest = std::collections::HashMap::new();
            let mut canonical_cache = std::collections::HashMap::new();
            for ws in &workspaces {
                for member in &ws.members {
                    resolved_by_manifest.insert(
                        canonicalize_cached(&mut canonical_cache, &member.manifest_path),
                        ws.root.clone(),
                    );
                }
            }
            let observations: Vec<_> = manifests
                .iter()
                .map(|manifest| {
                    let key = canonicalize_cached(&mut canonical_cache, manifest);
                    cargo_cleanme::discovery_state::ProjectObservation {
                        manifest: key.clone(),
                        workspace: resolved_by_manifest.get(&key).cloned(),
                    }
                })
                .collect();
            let complete = full_traversal_complete;
            // The mode decides what an incomplete traversal may do to
            // the learned state. The read-only Full scan discards; the Full
            // cleanup retains every prior root in memory, because its proof
            // boundary is the learned root and it needs a generation to judge
            // coverage against.
            let mode = if complete {
                cargo_cleanme::discovery_state::ReconciliationMode::Complete
            } else {
                reconciliation_mode
            };
            match cargo_cleanme::discovery_state::reconcile_full(
                &prior,
                &observations,
                &uncertainty,
                mode,
                now,
                c.scan.learned_root_retention_days,
                directories::BaseDirs::new()
                    .map(|b| b.home_dir().to_path_buf())
                    .as_deref(),
            ) {
                cargo_cleanme::discovery_state::Reconciliation::Publish(next) => {
                    // A learned root whose directory is gone is not a failure.
                    // Drop it so a later `--full` does not report it as
                    // unproven. A complete reconciliation already drops it; an
                    // incomplete one retains every prior root, including ones
                    // `symlink_metadata` can prove are gone.
                    let gone = cargo_cleanme::discovery_state::absent_learned_roots(&next);
                    let next = cargo_cleanme::discovery_state::without_learned_roots(&next, &gone);
                    if mode == cargo_cleanme::discovery_state::ReconciliationMode::Complete {
                        match cargo_cleanme::discovery_state::publish(&next) {
                            Ok(()) => {
                                if replacing_invalid {
                                    pending_notices.push(
                                        "replaced unusable discovery state after successful Full reconciliation"
                                            .into(),
                                    );
                                }
                            }
                            Err(error) => {
                                pending_notices
                                    .push(format!("discovery state was not saved: {error}"));
                            }
                        }
                    } else {
                        // An incomplete pass must not advance the generation a
                        // later run trusts. It may still forget roots that are
                        // positively gone: that edit does not expire anything
                        // the walk failed to see.
                        let _ = remember_only_existing_learned_roots(&prior, &mut pending_notices);
                        pending_notices.push(
                            "discovery state kept its previous generation: the Full traversal was \
                             incomplete; learned roots that still exist were retained"
                                .into(),
                        );
                    }
                    if options.verbose {
                        let noted = if mode
                            == cargo_cleanme::discovery_state::ReconciliationMode::Complete
                        {
                            cargo_cleanme::discovery_state::absent_learned_roots(&prior)
                        } else {
                            gone
                        };
                        note_absent_learned_roots(&noted, &mut pending_notices);
                    }
                }
                cargo_cleanme::discovery_state::Reconciliation::NoPublication(reason) => {
                    let gone = cargo_cleanme::discovery_state::absent_learned_roots(&prior);
                    if gone.is_empty() {
                        pending_notices
                            .push(format!("discovery state was not reconciled: {reason}"));
                    } else {
                        let _ = remember_only_existing_learned_roots(&prior, &mut pending_notices);
                        if options.verbose {
                            note_absent_learned_roots(&gone, &mut pending_notices);
                        }
                    }
                }
            }
        } else {
            let message = loaded_state
                .diagnostic()
                .unwrap_or_else(|| "discovery state cannot be safely read".into());
            pending_notices.push(format!("{message}; Full state reconciliation was skipped"));
        }
    } else if let Some(root) = &scoped_learn_root {
        // A bounded `scan ROOT` updates the global learned list for what it
        // saw under that directory. Roots outside the walk are untouched;
        // only a bare `scan` may expire them by age.
        if let Some((prior, replacing_invalid)) =
            cargo_cleanme::discovery_state::full_reconciliation_prior(&loaded_state)
        {
            let now = cargo_cleanme::discovery_state::now_seconds();
            let home = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf());
            let observations: Vec<_> = manifests
                .iter()
                .map(|manifest| {
                    let workspace = workspaces.iter().find_map(|ws| {
                        ws.members
                            .iter()
                            .any(|member| &member.manifest_path == manifest)
                            .then(|| ws.root.clone())
                    });
                    cargo_cleanme::discovery_state::ProjectObservation {
                        manifest: manifest.clone(),
                        workspace,
                    }
                })
                .collect();
            let next = cargo_cleanme::discovery_state::reconcile_scoped(
                &prior,
                &observations,
                root,
                full_traversal_complete,
                now,
                home.as_deref(),
            );
            match cargo_cleanme::discovery_state::publish(&next) {
                Ok(()) => {
                    if replacing_invalid {
                        pending_notices.push(
                            "replaced unusable discovery state after successful bounded scan reconciliation"
                                .into(),
                        );
                    }
                }
                Err(error) => {
                    pending_notices.push(format!("discovery state was not saved: {error}"));
                }
            }
        } else if let Some(message) = loaded_state.diagnostic() {
            pending_notices.push(format!(
                "{message}; bounded scan could not update learned roots"
            ));
        }
    }

    // Physical grouping before sizing; equal/nested output counted once.
    // Determinate analysis total is announced through the observer trait;
    // `analyze_groups` also announces it and advances via
    // `unit_completed`, so scan progress is genuinely determinate.
    // Phase first (re-scopes totals), then total (starts fresh scope).
    let groups = cargo_cleanme::workspace::build_groups(&workspaces);
    observer.phase(progress::ScanPhase::Analysis);
    observer.units_total(progress::ScanPhase::Analysis, groups.len() as u64);

    let clock_cutoff = match scan_start.checked_sub(recency) {
        Some(cutoff) => cutoff,
        // Same drop-finishes-bar hazard as the discovery error above: the
        // bars come down before the error escapes.
        None => {
            renderer.finish_and_clear();
            return Err(AppError::Config(
                "recency window exceeds system time range".into(),
            ));
        }
    };

    let physical = cargo_cleanme::workspace::analyze_groups(
        &workspaces,
        groups,
        scan_start,
        clock_cutoff,
        recency,
        &mut counters,
        &mut diagnostics,
        observer,
    );

    let full_incomplete = full && !full_traversal_complete;
    // Deterministic final report: every group, deduplicated total, stable order.
    let mut report = domain::ScanReport {
        groups: physical
            .into_iter()
            .map(|g| domain::EligibleOutputGroup {
                display_path: g.display_path,
                workspace_roots: g.owners.iter().map(|w| w.0.clone()).collect(),
                physical_paths: g.physical_paths,
                bytes: g.bytes,
                metric: g.metric,
                newest_mtime: g.newest_mtime,
                artifact_entries: g.artifact_entries,
                ownership: g.ownership,
            })
            .collect(),
        diagnostics,
        discovered: manifests.len() as u64,
        visited_entries: discovered.visited_entries,
        counters,
    };

    observer.phase(progress::ScanPhase::Reporting);
    renderer.finish_and_clear();

    // Deferred state notices: same stderr lines as before, but emitted only
    // once the coordinated frame is down, so they cannot orphan bar rows.
    for notice in &pending_notices {
        stderr_line(&format!(
            "cargo-cleanme: {}",
            cargo_cleanme::report::escape_path_text(notice)
        ));
    }

    // Total is an inventory estimate, never recovered bytes.
    if emit_report == EmitReport::No {
        // Suppressed: the report still existed and still drove every decision
        // below; only its rendering is withheld.
    } else if options.format == OutputFormat::Json {
        let document = serde_json::to_string(&cargo_cleanme::output::scan(
            &report,
            scope_label(&policy.scope),
        ))
        .map_err(|e| AppError::Config(format!("cannot serialize JSON report: {e}")))?;
        stdout_line(&document)?;
    } else if options.format == OutputFormat::Log {
        stdout_line(&cargo_cleanme::output::log::scan(
            &report,
            scope_label(&policy.scope),
            full_incomplete,
        ))?;
    } else {
        let human = human_options(options, human_scan_roots(&policy.scope));
        stdout_line(&cargo_cleanme::report::render(&mut report, &human))?;
    }
    // Normal diagnostic fan-out is human-readable detail on stderr. Log mode
    // carries `diagnostics=N` in its one line instead, so a retained history
    // tail is not ten paragraphs long.
    if !report.diagnostics.is_empty() && options.format != OutputFormat::Log {
        stderr_line(&format!(
            "{} filesystem diagnostics; rerun with a bounded root if needed",
            report.diagnostics.len()
        ));
        // The detail behind the count is debugging information: it belongs to
        // the verbose surface, not to every run. The count itself
        // stays on the default surface — one line, always.
        if options.verbose {
            // Cargo failures can repeat for hundreds of manifests. Keep their
            // complete per-manifest diagnostics in the report/JSON, but group the
            // human presentation by the bounded cause excerpt.
            let mut cargo_groups: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
            let mut other_diagnostics = Vec::new();
            for diagnostic in &report.diagnostics {
                let (stage, reason) = if let Some(reason) = diagnostic
                    .message
                    .strip_prefix("cargo locate-project failed:")
                {
                    ("locate", reason)
                } else if let Some(reason) =
                    diagnostic.message.strip_prefix("cargo metadata failed:")
                {
                    ("metadata", reason)
                } else {
                    other_diagnostics.push(diagnostic);
                    continue;
                };
                let cause = reason.split(" | ").skip(1).collect::<Vec<_>>().join(" | ");
                let reason_key = if cause.is_empty() {
                    reason.trim()
                } else {
                    &cause
                };
                let group = cargo_groups
                    .entry(format!("{stage}: {reason_key}"))
                    .or_insert_with(|| (0, Vec::new()));
                group.0 += 1;
                if group.1.len() < 3
                    && let Some(path) = &diagnostic.path
                {
                    group.1.push(sanitize_path(path));
                }
            }
            for (cause, (count, paths)) in cargo_groups.iter().take(8) {
                if let Some((stage, reason)) = cause.split_once(": ") {
                    stderr_line(&format!(
                        "  {count} Cargo {stage} failure(s): {}",
                        cargo_cleanme::report::escape_path_text(reason)
                    ));
                } else {
                    stderr_line(&format!(
                        "  {count} Cargo resolution failure(s): {}",
                        cargo_cleanme::report::escape_path_text(cause)
                    ));
                }
                if !paths.is_empty() {
                    stderr_line(&format!("    examples: {}", paths.join(", ")));
                }
            }
            let hidden_cargo_groups = cargo_groups.len().saturating_sub(8);
            if hidden_cargo_groups > 0 {
                stderr_line(&format!(
                    "  … {hidden_cargo_groups} additional Cargo failure cause(s)"
                ));
            }
            // Preserve other diagnostic detail, capped independently of Cargo's
            // repetition so the normal stderr path remains bounded.
            for diagnostic in other_diagnostics.iter().take(10) {
                // The message carries the path it is about, so it is escaped
                // too: a directory name must never carry a raw newline or
                // escape byte into the operator's terminal. The message keeps
                // its full length — truncating prose mid-sentence would hide
                // the reason — while the path field stays bounded.
                stderr_line(&format!(
                    "  {}: {}{}",
                    diagnostic.severity.as_str(),
                    cargo_cleanme::report::escape_path_text(&diagnostic.message),
                    diagnostic
                        .path
                        .as_ref()
                        .map(|p| format!(" ({})", sanitize_path(p)))
                        .unwrap_or_default()
                ));
            }
            if other_diagnostics.len() > 10 {
                stderr_line(&format!(
                    "  … {} more non-Cargo diagnostic(s)",
                    other_diagnostics.len() - 10
                ));
            }
        }
    }
    // Detailed counters/timings are opt-in via `--stats` on
    // stderr (never stdout). Default scan emits no debug counter line.
    // `--no-progress --stats` is the canonical benchmark/debug combination.
    if options.stats {
        let elapsed = wall_start.elapsed();
        stderr_line(&format!(
            "scan stats: {} {} elapsed={:.2}s",
            report.counters.stats_line(),
            report.counters.timings_line(),
            elapsed.as_secs_f64(),
        ));
        if !discovered.top_level_entries.is_empty() {
            let attribution = discovered
                .top_level_entries
                .iter()
                .map(|(path, count)| format!("{:?}={count}", path))
                .collect::<Vec<_>>()
                .join(" ");
            stderr_line(&format!("scan top-level entries: {attribution}"));
        }
    }
    // Exit 1 means "the requested scan did not fully complete": either a Full
    // scan hit an unreadable platform root, or the caller asked for cleanup
    // and cleanup was blocked. It deliberately does NOT cover a failed
    // discovery-state save: `discovery_state` states that state is an
    // optimization only, the warning is already on stderr, and the Routine
    // branch has always ignored the identical failure. Failing the exit code
    // here made the two branches disagree about the same event.
    if full_incomplete {
        return Ok(ScanOutcome { code: 1 });
    }
    Ok(ScanOutcome { code: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cargo_cleanme::cleanup::{
        CleanMode, CleanOutcome, CleanReport, CleanResult, CleanupReasonCode, ScopeBlock,
        ScopeBlockReason,
    };
    use cargo_cleanme::domain::OutputOwnershipClass;

    /// A report that says nothing at all.
    fn empty_report() -> CleanReport {
        empty_clean_report(CleanMode::Execute, 0, None, Vec::new(), None, None)
    }

    /// `--full` always measures each learned root: there is no platform walk
    /// whose completion could prove every root by definition.
    #[test]
    fn full_cleanup_measures_each_learned_root() {
        let options = RunOptions {
            no_progress: true,
            stats: false,
            format: OutputFormat::Human,
            verbose: false,
        };
        let root = tempfile::tempdir().unwrap();
        let (coverage, _elapsed) = verify_learned_roots(
            &[root.path().to_path_buf()],
            &config::Config::default(),
            options,
        )
        .expect("the pass does not fail");
        assert_eq!(coverage.len(), 1);
        assert!(
            coverage[0].complete,
            "an empty readable learned root is proven: {:?}",
            coverage[0]
        );
    }

    /// A Full cleanup that proved nothing blocks with the standard
    /// unproven-ownership reason instead of exiting 0 with zero rows.
    ///
    /// The silent no-op is exactly that shape: an operator script
    /// reading "success" for a cleanup that never ran. A test that only
    /// asserted "it did not clean anything" would pass against it.
    #[test]
    fn a_full_cleanup_that_proved_nothing_blocks_instead_of_exiting_zero() {
        let unproven = vec![cargo_cleanme::domain::UnprovenRoot {
            root: std::path::PathBuf::from("/work/unproven"),
            detail: "2 permission-denied region(s) under it".into(),
        }];
        let block = zero_proven_block(&unproven).expect("an unproven root blocks");
        assert_eq!(block.reason, ScopeBlockReason::OwnershipUnproven);
        assert!(
            block.message.contains("/work/unproven"),
            "the block names the root: {}",
            block.message
        );
        assert!(
            block.message.contains("no cleanup commands were run"),
            "the block says nothing ran: {}",
            block.message
        );
        // A scope with nothing to prove and nothing that failed is an honest
        // no-op, not a failure.
        assert!(
            zero_proven_block(&[]).is_none(),
            "an empty scope is not a block"
        );
    }

    /// The gate admits an unproven root as a **root**, so the ownership
    /// universe is not narrowed.
    ///
    /// If the unproven root is withheld from the cleanup roots, the discovery
    /// universe shrinks to the proven roots; the other claimant of a shared
    /// output is never seen, and those bytes are promoted from `Shared` to
    /// `PrivateBounded` — the one class that authorizes deletion. The
    /// unproven root's workspaces must still be *discovered*; they are removed
    /// from the candidate set by the selection, never from the universe.
    ///
    /// *Fails if:* the Full branch passes `verdict.proven` where it must pass
    /// `verdict.admitted_roots()`.
    #[test]
    fn an_unproven_root_is_admitted_as_a_root_and_excluded_only_as_a_candidate() {
        let dir = maintainable_fixture("cleanme-gate-");
        let proven_root = dir.path().join("proven");
        let unproven_root = dir.path().join("unproven");
        std::fs::create_dir_all(&proven_root).expect("the proven root");
        std::fs::create_dir_all(&unproven_root).expect("the unproven root");
        let verdict = cargo_cleanme::policy::FullCleanupVerdict {
            proven: vec![(
                proven_root.clone(),
                cargo_cleanme::policy::RootProvenance::Automatic,
            )],
            unproven: vec![cargo_cleanme::domain::UnprovenRoot {
                root: unproven_root.clone(),
                detail: "1 permission-denied region(s) under it".into(),
            }],
            generation: Some(7),
        };
        let resolved =
            resolve_full_verdict(verdict, None).expect("the verdict resolves into a scope");
        let canonical = |p: &std::path::Path| canonical_or_raw(p);
        assert!(
            resolved.roots.contains(&canonical(&unproven_root)),
            "the unproven root is a root: the discovery universe must not be narrowed; \
             roots: {:?}, omitted: {:?}, blocked: {:?}",
            resolved.roots,
            resolved.omitted,
            resolved.blocked
        );
        assert!(
            resolved.roots.contains(&canonical(&proven_root)),
            "the proven root is a root too: {:?}",
            resolved.roots
        );
        assert_eq!(
            resolved.unproven_roots.len(),
            1,
            "the unproven root is disclosed: {:?}",
            resolved.unproven_roots
        );
        assert!(
            resolved.blocked.is_none(),
            "one proven root is enough to run the scope: {:?}",
            resolved.blocked
        );
        // The root being admitted does not make its workspaces candidates.
        let selection = cargo_cleanme::cleanup::CleanupSelection::All
            .excluding(resolved.unproven_roots.clone());
        assert!(
            !selection.admits(&canonical(&unproven_root)),
            "the unproven root's units are not candidates"
        );
        assert!(
            selection.admits(&canonical(&proven_root)),
            "the proven root's units stay candidates"
        );
    }

    /// A gate that proved nothing blocks the scope, even though the
    /// unproven roots are admitted as roots.
    ///
    /// The admitted roots exist so the universe is whole; they are not a
    /// licence to clean. With no proven root there is nothing to authorize a
    /// deletion, so the run must block rather than exit 0 with zero rows.
    ///
    /// *Fails if:* the fail-closed condition is tested against the admitted
    /// roots instead of the proof.
    #[test]
    fn a_gate_that_proved_nothing_blocks_even_though_the_roots_are_admitted() {
        let dir = maintainable_fixture("cleanme-gate-empty-");
        let unproven_root = dir.path().join("unproven");
        std::fs::create_dir_all(&unproven_root).expect("the unproven root");
        let verdict = cargo_cleanme::policy::FullCleanupVerdict {
            proven: Vec::new(),
            unproven: vec![cargo_cleanme::domain::UnprovenRoot {
                root: unproven_root,
                detail: "1 permission-denied region(s) under it".into(),
            }],
            generation: Some(7),
        };
        let resolved =
            resolve_full_verdict(verdict, None).expect("the verdict resolves into a scope");
        let block = resolved
            .blocked
            .expect("a gate that proved nothing blocks the scope");
        assert_eq!(block.reason, ScopeBlockReason::OwnershipUnproven);
        assert!(
            block.message.contains("no cleanup commands were run"),
            "the block says nothing ran: {}",
            block.message
        );
    }

    /// A fixture directory the maintainability rule admits.
    ///
    /// The rule withholds the platform temp root whenever the home is a real
    /// one — a temp fixture would be *omitted* rather than admitted, and the
    /// test would measure the omission rule instead of the gate. The crate's
    /// own build directory is a real directory that is disposable by
    /// construction, so it is the right home for a fixture that has to survive
    /// the maintainability check.
    fn maintainable_fixture(prefix: &str) -> tempfile::TempDir {
        // Always anchor under the workspace `target/`. Some runners set
        // `CARGO_TARGET_DIR` to a shared cache under the system temp tree;
        // `automatic_root_is_maintainable` then classifies fixtures there as
        // non-maintainable when `$HOME` is a real directory, and the gate test
        // measures the wrong rule.
        let base = std::env::current_dir()
            .expect("the crate root")
            .join("target");
        std::fs::create_dir_all(&base).expect("the build directory");
        tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(&base)
            .expect("the fixture directory")
    }

    /// An unproven learned root makes the exit code non-zero even when
    /// every root that could be proven was cleaned successfully. An unattended
    /// script must not read a partial Full cleanup as a complete one.
    #[test]
    fn an_unproven_learned_root_makes_the_exit_code_non_zero() {
        let unproven = vec![cargo_cleanme::domain::UnprovenRoot {
            root: std::path::PathBuf::from("/work/unproven"),
            detail: "1 permission-denied region(s) under it".into(),
        }];
        assert_eq!(
            cleanup_exit_code(&empty_report(), &unproven),
            1,
            "a skipped root means the boundary was not fully cleaned"
        );
        assert_eq!(
            cleanup_exit_code(&empty_report(), &[]),
            0,
            "a clean run stays zero"
        );
        let mut failed = empty_report();
        failed.failed = 1;
        assert_eq!(cleanup_exit_code(&failed, &[]), 1, "a failure is one");
        let mut blocked = empty_report();
        blocked.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::OwnershipUnproven,
            "blocked".into(),
        ));
        assert_eq!(cleanup_exit_code(&blocked, &[]), 1, "a block is one");
        let mut roots_blocked = empty_report();
        roots_blocked.roots_blocked = 1;
        assert_eq!(
            cleanup_exit_code(&roots_blocked, &[]),
            1,
            "a blocked learned root is exit 1 even when other units were cleaned"
        );
        // The envelope has to explain the exit code it sits beside. Without
        // the unproven roots it would report a clean run and no failure.
        let mut report = empty_report();
        report.unproven_roots = unproven.clone();
        let json = serde_json::to_value(cargo_cleanme::output::cleanup(&report, "full", None))
            .expect("the envelope serializes");
        assert_eq!(
            json["result"]["summary"]["unproven_roots"], 1,
            "the summary counts the roots that decided the exit code: {json}"
        );
        assert_eq!(
            json["result"]["unproven_roots"][0]["root"], "/work/unproven",
            "the root is named: {json}"
        );
        for code in [
            CleanupReasonCode::SkippedRootBlocked,
            CleanupReasonCode::SkippedOutputClaim,
        ] {
            let mut held = empty_report();
            held.results.push(CleanResult {
                display_path: std::path::PathBuf::from("/work/held"),
                workspace_roots: vec![std::path::PathBuf::from("/work/held")],
                output_roots: vec![std::path::PathBuf::from("/work/held/target")],
                ownership: OutputOwnershipClass::PrivateBounded,
                outcome: CleanOutcome::Skipped,
                policy_disposition: None,
                reason_code: code,
                before_bytes: None,
                after_bytes: None,
                observed_decrease: None,
                detail: "held".into(),
            });
            assert_eq!(cleanup_exit_code(&held, &[]), 1, "{code:?} is exit 1");
        }
    }

    /// The interactive surface has three endings, and the orchestrator keeps
    /// them apart: a run to make, a deliberate quit, and a scope that proved
    /// no cleanup unit at all. Collapsing the third into a usage error is the
    /// defect this contract exists to prevent: the same scope cleaned without
    /// `-i` completes normally and exits 0.
    #[test]
    fn the_three_interactive_endings_map_to_three_distinct_outcomes() {
        let chosen = interactive_outcome(Ok(cargo_cleanme::interactive::SessionResult::Selected(
            vec![std::path::PathBuf::from("/tmp/project")],
        )));
        assert!(
            matches!(chosen, Ok(SelectionOutcome::Chosen(_))),
            "a chosen selection is a run to make: {chosen:?}"
        );

        let cancelled =
            interactive_outcome(Ok(cargo_cleanme::interactive::SessionResult::Cancelled));
        assert!(
            matches!(cancelled, Ok(SelectionOutcome::Cancelled)),
            "a deliberate quit is not a failure: {cancelled:?}"
        );

        let nothing = interactive_outcome(Ok(
            cargo_cleanme::interactive::SessionResult::NothingToClean,
        ));
        assert!(
            matches!(nothing, Ok(SelectionOutcome::NothingToClean)),
            "an empty surface is a plain negative result, not a usage error: {nothing:?}"
        );
    }

    /// A surface that could not be presented at all is still a usage error:
    /// the operator asked for something the run cannot deliver.
    #[test]
    fn a_surface_that_cannot_be_presented_is_still_a_usage_error() {
        let refused = interactive_outcome(Err("interactive selection requires a terminal".into()));
        assert!(
            matches!(refused, Err(AppError::Config(_))),
            "a refusal to present the surface is a usage error: {refused:?}"
        );
    }

    /// A runner that records every call, so a test can prove that a refusal
    /// reached the operator **without** spawning Cargo.
    struct CountingRunner {
        calls: std::sync::Mutex<Vec<Vec<std::ffi::OsString>>>,
    }

    impl CountingRunner {
        fn new() -> Self {
            Self {
                calls: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn count(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    impl cargo_cleanme::workspace::CargoRunner for CountingRunner {
        fn run(
            &self,
            _cwd: &std::path::Path,
            args: &[std::ffi::OsString],
        ) -> std::io::Result<cargo_cleanme::workspace::ProcessOutput> {
            self.calls.lock().unwrap().push(args.to_vec());
            Err(std::io::Error::other("the runner must not be reached"))
        }
    }

    /// The log line for an update that had nothing to do says the mode the
    /// run was actually asked for.
    ///
    /// The two "nothing to do" branches used to hardcode `simulate`, so
    /// `cargo cleanme update --format log` claimed a simulation while the
    /// JSON document printed beside it said `dry_run: false`. The two machine
    /// surfaces described one run differently.
    #[test]
    fn the_update_log_line_says_the_mode_the_run_was_asked_for() {
        let execute = update_nothing_to_do_log_line("0.2.10", "0.2.10", false);
        assert!(
            execute.contains("mode=execute"),
            "an execute-mode run must say so: {execute}"
        );
        let simulate = update_nothing_to_do_log_line("0.2.10", "0.2.10", true);
        assert!(
            simulate.contains("mode=simulate"),
            "a dry run must say so: {simulate}"
        );
    }

    /// A usage error that is knowable from the invocation alone is refused
    /// **before** the scope is resolved, and the scope resolution is what
    /// spawns Cargo.
    ///
    /// The refusal used to arrive after the resolution had already spawned
    /// `cargo locate-project` — and under `--full`, after a whole platform
    /// reconciliation had spawned thousands of `cargo metadata` processes.
    #[test]
    fn a_static_usage_error_is_refused_before_the_scope_spawns_cargo() {
        let d = tempfile::tempdir().unwrap();
        let request = CleanupRequest {
            scope: CleanupScope::Full,
            mode: CleanMode::Execute,
            overrides: cargo_cleanme::cli::CleanupOverrides::default(),
            selection: cargo_cleanme::cleanup::CleanupSelection::All,
            interactive: true,
        };
        let options = RunOptions {
            no_progress: true,
            stats: false,
            format: OutputFormat::Json,
            verbose: false,
        };
        let runner = CountingRunner::new();
        let refused = run_cleanup(request, &d.path().join("config.toml"), options, &runner);
        assert!(
            matches!(refused, Err(AppError::Config(_))),
            "a machine format with -i is a usage error: {refused:?}"
        );
        assert_eq!(
            runner.count(),
            0,
            "a refused run must not spawn Cargo at all"
        );
    }

    /// The scan surface spells its paths relative to the scope root, under a
    /// symlinked root exactly as it does under a plain one.
    ///
    /// The report's paths are canonical; the relative-path rule is a
    /// component-wise `strip_prefix`. A lexical base and a canonical path never
    /// match, so under a symlinked root the scan printed absolute paths while
    /// the cleanup surface — whose roots are canonicalized — printed relative
    /// ones, for the *same* root. On macOS this is the default for any root
    /// under `/tmp` (`/tmp` → `/private/tmp`).
    #[cfg(unix)]
    #[test]
    fn the_scan_surface_names_its_paths_relative_under_a_symlinked_root() {
        use std::os::unix::fs::symlink;

        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real/app");
        std::fs::create_dir_all(real.join("target")).unwrap();
        let link = d.path().join("lnk/app");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&real, &link).unwrap();

        let base = absolutize_for_display(&link);
        assert_eq!(
            base,
            std::fs::canonicalize(&real).unwrap(),
            "the relative-path base must be canonical, like the cleanup surface's"
        );

        // The group's own path is canonical (`workspace::canonical_or_absolute`),
        // and the base must match it component-wise.
        let display = std::fs::canonicalize(real.join("target")).unwrap();
        let options = cargo_cleanme::report::HumanOptions::quiet(vec![base]);
        assert_eq!(
            options.relativized(&display),
            std::path::PathBuf::from("app/target"),
            "the scan surface must name the path relative to the scope root"
        );
    }

    /// A report with nothing in it is the empty case: one true sentence.
    #[test]
    fn a_report_with_nothing_in_it_is_the_empty_case() {
        assert!(
            report_has_nothing_to_report(&empty_report()),
            "a run that cleaned nothing and has nothing to report has one true sentence"
        );
    }

    /// Every term of the verdict is something the operator would otherwise have
    /// to read. A report carrying any of them is not the empty case — in
    /// particular a unit that was found and deliberately left alone, which must
    /// never look like a machine with nothing to clean.
    #[test]
    fn a_report_that_says_anything_is_not_the_empty_case() {
        let mut with_row = empty_report();
        with_row.results.push(CleanResult {
            display_path: std::path::PathBuf::from("/tmp/project"),
            workspace_roots: Vec::new(),
            output_roots: Vec::new(),
            ownership: OutputOwnershipClass::PrivateBounded,
            outcome: CleanOutcome::Skipped,
            policy_disposition: None,
            reason_code: CleanupReasonCode::SkippedOutsideSelection,
            before_bytes: None,
            after_bytes: None,
            observed_decrease: None,
            detail: String::new(),
        });
        assert!(
            !report_has_nothing_to_report(&with_row),
            "a skipped unit the operator must see is not the empty case"
        );

        let mut with_diagnostic = empty_report();
        with_diagnostic.diagnostics = 1;
        assert!(
            !report_has_nothing_to_report(&with_diagnostic),
            "a discovery diagnostic the operator must see is not the empty case"
        );

        let mut with_out_of_scope = empty_report();
        with_out_of_scope.out_of_scope_unresolved = 1;
        assert!(
            !report_has_nothing_to_report(&with_out_of_scope),
            "an out-of-scope unprovable is not the empty case"
        );

        let mut with_failure = empty_report();
        with_failure.failed = 1;
        assert!(
            !report_has_nothing_to_report(&with_failure),
            "a failure is not the empty case"
        );

        let mut blocked = empty_report();
        blocked.scope_blocked = Some(ScopeBlock::new(
            ScopeBlockReason::IncompleteDiscovery,
            "the scope is uncertain".to_string(),
        ));
        assert!(
            !report_has_nothing_to_report(&blocked),
            "a blocked scope is not the empty case"
        );
    }

    #[test]
    fn fatal_human_message_keeps_multiline_and_hostile_text_on_one_line() {
        let error = AppError::Config("bad\n[scan]\nroot = \"/tmp/\u{202e}evil\"".to_string());
        let message = fatal_human_message(&error);
        assert!(message.starts_with("cargo-cleanme: "));
        assert!(
            !message.contains('\n'),
            "the fatal line must stay one line: {message:?}"
        );
        assert!(
            message.contains("\\u{a}"),
            "newlines are escaped, not dropped: {message:?}"
        );
        assert!(
            !message.contains('\u{202e}'),
            "bidi controls are escaped: {message:?}"
        );
        assert_eq!(
            message.lines().count(),
            1,
            "the fatal line is single-line: {message:?}"
        );
    }

    /// D7: every dynamic fragment on the omitted/unproven stderr note path is
    /// escaped for humans; log mode emits no note lines at all.
    #[test]
    fn omitted_and_unproven_note_lines_escape_dynamic_details() {
        let resolved = ResolvedCleanup {
            roots: Vec::new(),
            operator_roots: Vec::new(),
            scope_label: "full",
            state_generation: None,
            omitted_diagnostics: vec!["omitted \u{1b}[31mdir\u{202e}".into()],
            omitted: Vec::new(),
            blocked: None,
            unproven_roots: vec![cargo_cleanme::domain::UnprovenRoot {
                root: std::path::PathBuf::from("/work/root"),
                detail: "detail \u{1b}[2J\u{202e}end".into(),
            }],
            verification_elapsed: None,
            automatic: true,
            needs_scan_nudge: false,
        };
        let human = RunOptions {
            no_progress: true,
            stats: false,
            format: OutputFormat::Human,
            verbose: false,
        };
        let lines = omitted_and_unproven_note_lines(&resolved, human);
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].contains("\\u{1b}") && lines[0].contains("\\u{202e}"),
            "omitted diagnostic escaped: {lines:?}"
        );
        assert!(
            lines[1].contains("\\u{1b}") && lines[1].contains("\\u{202e}"),
            "unproven detail escaped: {lines:?}"
        );
        for line in &lines {
            assert!(
                !line.contains('\u{1b}') && !line.contains('\u{202e}'),
                "raw control or bidi character reached the human note: {line:?}"
            );
        }
        let log = RunOptions {
            format: OutputFormat::Log,
            ..human
        };
        assert!(
            omitted_and_unproven_note_lines(&resolved, log).is_empty(),
            "log mode carries only its typed line"
        );
    }

    #[test]
    fn retry_result_mapper_wraps_invalid_root_as_incomplete_discovery() {
        let report = map_retry_result(
            Err(AppError::InvalidRoot {
                path: "/gone".into(),
                reason: "expected a real directory".into(),
            }),
            cargo_cleanme::cleanup::CleanMode::Execute,
            2,
            vec![std::path::PathBuf::from("/kept")],
            &cargo_cleanme::cleanup::CleanupPolicy::default(),
            None,
        )
        .expect("a second InvalidRoot is reported, not propagated");
        assert!(report.results.is_empty());
        let block = report.scope_blocked.expect("typed block retained");
        assert_eq!(
            block.reason,
            cargo_cleanme::cleanup::ScopeBlockReason::IncompleteDiscovery
        );
        assert!(block.message.contains("/gone"), "{}", block.message);
        assert!(
            block.message.contains("expected a real directory"),
            "{}",
            block.message
        );
        assert_eq!(report.diagnostics, 2);
        assert_eq!(
            report.selected_roots,
            vec![std::path::PathBuf::from("/kept")]
        );
    }

    #[test]
    fn retry_result_mapper_propagates_config_errors_and_success() {
        let config_error = map_retry_result(
            Err(AppError::Config("bad config".into())),
            cargo_cleanme::cleanup::CleanMode::Execute,
            0,
            Vec::new(),
            &cargo_cleanme::cleanup::CleanupPolicy::default(),
            None,
        );
        assert!(matches!(config_error, Err(AppError::Config(message)) if message == "bad config"));
        let success = map_retry_result(
            Ok(empty_clean_report(
                cargo_cleanme::cleanup::CleanMode::Simulate,
                3,
                None,
                vec![std::path::PathBuf::from("/ok")],
                None,
                None,
            )),
            cargo_cleanme::cleanup::CleanMode::Execute,
            0,
            Vec::new(),
            &cargo_cleanme::cleanup::CleanupPolicy::default(),
            None,
        )
        .expect("success is passed through");
        assert_eq!(success.mode, cargo_cleanme::cleanup::CleanMode::Simulate);
        assert_eq!(success.diagnostics, 3);
        assert!(success.scope_blocked.is_none());
    }

    /// D5: the guarded retry reclassifies an operator root as operator, not
    /// automatic, so the maintainability rule cannot silently omit it.
    #[test]
    fn automatic_retry_preserves_operator_provenance() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().to_path_buf();
        let resolved = admit_automatic(
            Vec::new(),
            || {
                vec![(
                    path.clone(),
                    cargo_cleanme::policy::RootProvenance::Operator,
                )]
            },
            "routine",
            None,
        )
        .expect("operator admission succeeds");
        assert_eq!(resolved.roots.len(), 1, "the operator root is admitted");
        let candidates = retry_candidates(&resolved);
        assert_eq!(
            candidates[0].1,
            cargo_cleanme::policy::RootProvenance::Operator,
            "retry preserves operator provenance: {candidates:?}"
        );
        let reclassified = cargo_cleanme::policy::classify_cleanup_roots(candidates)
            .expect("reclassification succeeds");
        assert!(
            reclassified.blocked.is_empty(),
            "operator root is not blocked: {:?}",
            reclassified.blocked
        );
        assert!(
            reclassified.omitted.is_empty(),
            "operator root is not omitted: {:?}",
            reclassified.omitted
        );
        assert_eq!(
            collapse_roots(reclassified.admitted),
            resolved.roots,
            "retry keeps exactly the admitted root set"
        );
        let automatic = cargo_cleanme::policy::classify_cleanup_roots(vec![(
            path,
            cargo_cleanme::policy::RootProvenance::Automatic,
        )])
        .expect("automatic classification succeeds");
        assert!(
            automatic.omitted_paths().len() == 1,
            "the same temp root would be omitted as automatic: {:?}",
            automatic.omitted
        );
    }

    /// Adopting a successful retry updates roots, operator
    /// provenance, omissions, and omission diagnostics together.
    #[test]
    fn adopt_reclassified_roots_updates_operator_provenance_and_diagnostics() {
        let gone = tempfile::tempdir().unwrap();
        let alive = tempfile::tempdir().unwrap();
        let gone_path = gone.path().to_path_buf();
        let alive_path = alive.path().to_path_buf();
        let mut resolved = admit_automatic(
            Vec::new(),
            || {
                vec![
                    (
                        gone_path.clone(),
                        cargo_cleanme::policy::RootProvenance::Operator,
                    ),
                    (
                        alive_path.clone(),
                        cargo_cleanme::policy::RootProvenance::Operator,
                    ),
                ]
            },
            "routine",
            None,
        )
        .expect("operator admission succeeds");
        assert_eq!(resolved.roots.len(), 2);
        std::fs::remove_dir(gone.path()).unwrap();
        let reclassified =
            cargo_cleanme::policy::classify_cleanup_roots(retry_candidates(&resolved))
                .expect("reclassification succeeds");
        assert!(reclassified.blocked.is_empty());
        assert_eq!(reclassified.omitted_paths(), vec![gone_path.clone()]);
        adopt_reclassified_roots(&mut resolved, reclassified);
        assert_eq!(resolved.roots, vec![alive_path.clone()]);
        assert_eq!(resolved.operator_roots, vec![alive_path]);
        assert_eq!(resolved.omitted.len(), 1);
        assert!(
            resolved
                .omitted_diagnostics
                .iter()
                .any(|line| line.contains("operator") && line.contains("unavailable")),
            "the newly omitted operator root must be disclosed: {:?}",
            resolved.omitted_diagnostics
        );
    }

    /// D6: operator entries are only evaluated when the working directory is
    /// not already reached by the admitted routine roots.
    #[test]
    fn automatic_admission_evaluates_operator_entries_only_when_unreached() {
        let cwd = std::env::current_dir().unwrap();
        let filesystem_root = cwd
            .ancestors()
            .last()
            .expect("a filesystem root exists")
            .to_path_buf();
        let called = std::cell::Cell::new(false);
        let resolved = admit_automatic(
            vec![(
                filesystem_root,
                cargo_cleanme::policy::RootProvenance::Automatic,
            )],
            || {
                called.set(true);
                Vec::new()
            },
            "routine",
            None,
        )
        .expect("automatic admission succeeds");
        assert!(
            !resolved.roots.is_empty(),
            "the filesystem root is admitted as reaching the working directory"
        );
        assert!(
            !called.get(),
            "operator entries are not evaluated when the routine scope reaches the working directory"
        );
        assert!(resolved.operator_roots.is_empty());
    }

    #[test]
    fn sanitize_path_text_never_splits_an_escape_token() {
        let long = "a".repeat(SANITIZED_PATH_CHARS + 37);
        assert_eq!(
            sanitize_path_text(&long).chars().count(),
            SANITIZED_PATH_CHARS
        );
        let boundary = format!("{}\u{7f}", "a".repeat(SANITIZED_PATH_CHARS - 2));
        let sanitized = sanitize_path_text(&boundary);
        assert_eq!(sanitized, "a".repeat(SANITIZED_PATH_CHARS - 2));
        assert!(!sanitized.contains("\\u{7"));
        // A DEL escapes to the six-character token \\u{7f}; place it so it
        // fits exactly at the bound.
        let escaped =
            sanitize_path_text(&format!("{}\u{7f}", "a".repeat(SANITIZED_PATH_CHARS - 6)));
        assert!(escaped.ends_with("\\u{7f}"), "{escaped}");
        assert_eq!(escaped.chars().count(), SANITIZED_PATH_CHARS);
    }
}
