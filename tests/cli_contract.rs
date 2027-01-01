//! Public CLI contract: direct and Cargo external-subcommand invocation.
//!
//! The installed binary is `cargo-cleanme`, invocable directly or as
//! `cargo cleanme`. This integration test proves the documented external form
//! works without mutating user Cargo state: it places the built binary in a
//! temporary directory, prepends that directory to `PATH`, and runs
//! `cargo cleanme --help` through Cargo.

use std::{fs, path::PathBuf, process::Command};

mod common;

fn staged_cargo_cleanme() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("temporary PATH directory");
    let current = PathBuf::from(env!("CARGO_BIN_EXE_cargo-cleanme"));
    let file_name = current
        .file_name()
        .expect("binary has a file name")
        .to_owned();
    let staged = dir.path().join(file_name);
    // Flushed staging, not a bare copy: see `stage_runnable_binary` for the
    // ETXTBSY window this closes.
    stage_runnable_binary(&staged);
    (dir, staged)
}

fn path_with(prefix: &std::path::Path) -> std::ffi::OsString {
    let mut paths = vec![prefix.to_path_buf()];
    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(paths).expect("join PATH")
}

/// Invoke the real `cargo` binary without inheriting workspace-wide output
/// redirects (`CARGO_TARGET_DIR`, `CARGO_BUILD_TARGET_DIR`,
/// `CARGO_BUILD_BUILD_DIR`). CI sandboxes and agent environments often set
/// those globally; a fixture `cargo build` would then land outside
/// `project/target/` and the contract test's size assertion would fail even
/// though Cargo succeeded.
fn real_cargo_command() -> Command {
    let mut cmd = Command::new(
        std::env::var_os("CARGO").unwrap_or_else(|| std::ffi::OsString::from("cargo")),
    );
    cmd.env_remove("CARGO_TARGET_DIR");
    cmd.env_remove("CARGO_BUILD_TARGET_DIR");
    cmd.env_remove("CARGO_BUILD_BUILD_DIR");
    cmd
}

/// The first `cargo-cleanme[.exe]` on `path_value`, resolved the way Cargo
/// resolves an external subcommand.
///
/// This exists so the external-subcommand cases can assert their own premise.
/// A staged binary that is never the one Cargo picks produces a test that
/// passes or fails for reasons that have nothing to do with the product: the
/// Windows installer case in C012 was green for an entire release cycle that
/// way. `EXE_SUFFIX` is what makes the probe correct on Windows, where an
/// extensionless staged file is invisible to the lookup.
///
/// The path is passed in rather than read from this process's environment on
/// purpose. The child is the thing whose lookup matters, and reading the
/// parent's `PATH` would assert against a different environment than the one
/// Cargo actually searches -- which is how a real installed `cargo-cleanme`
/// can be sitting on `PATH` while the staged fixture is what really runs.
fn resolve_external_subcommand(path_value: &std::ffi::OsStr) -> Option<PathBuf> {
    let file_name = format!("cargo-cleanme{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(path_value)
        .map(|dir| dir.join(&file_name))
        .find(|candidate| candidate.is_file())
}

/// Fail unless the staged binary is provably the one Cargo will execute.
fn assert_staged_is_resolved(path_value: &std::ffi::OsStr, staged: &std::path::Path) {
    let resolved = resolve_external_subcommand(path_value).unwrap_or_else(|| {
        panic!(
            "no cargo-cleanme{} on the staged PATH; the external-subcommand \
             cases would be exercising something else",
            std::env::consts::EXE_SUFFIX
        )
    });
    assert_eq!(
        resolved, staged,
        "Cargo would resolve {resolved:?}, not the staged {staged:?}; \
         the external-subcommand assertions below would prove nothing about \
         this build"
    );
}

#[test]
fn the_staged_binary_is_the_external_subcommand_cargo_will_run() {
    // The premise of the two cases below, asserted as its own case: a
    // successful `cargo cleanme --version` proves the staged bytes ran, and
    // resolving the file name proves they are the ones Cargo selects. Without
    // both, an unrelated `cargo-cleanme` on PATH would satisfy every equality
    // assertion while the product under test was never invoked.
    let (dir, staged) = staged_cargo_cleanme();
    let env_path = path_with(dir.path());
    let search_order = std::env::split_paths(&env_path).collect::<Vec<_>>();
    assert_eq!(
        search_order.first().map(|p| p.as_path()),
        Some(dir.path()),
        "the staged directory must come first on PATH"
    );
    assert_staged_is_resolved(&env_path, &staged);

    let direct = common::cleanme_command()
        .arg("--version")
        .output()
        .expect("run direct --version");
    assert!(direct.status.success());
    let external = Command::new("cargo")
        .args(["cleanme", "--version"])
        .env("PATH", &env_path)
        .env("CARGO_HOME", dir.path().join("cargo-home"))
        .output()
        .expect("run cargo cleanme --version");
    assert!(
        external.status.success(),
        "cargo cleanme --version failed: {}",
        String::from_utf8_lossy(&external.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&external.stdout),
        String::from_utf8_lossy(&direct.stdout),
        "cargo ran something other than the staged binary"
    );
}

#[test]
fn cargo_external_subcommand_help_matches_direct_help() {
    let (dir, staged) = staged_cargo_cleanme();
    // Premise first: the staged binary must be the one Cargo resolves, or the
    // stdout comparison below proves nothing about this build.
    let env_path = path_with(dir.path());
    assert_staged_is_resolved(&env_path, &staged);
    // Direct invocation of the built binary.
    let direct = common::cleanme_command()
        .arg("--help")
        .output()
        .expect("run direct --help");
    assert!(direct.status.success());
    let direct_stdout = String::from_utf8_lossy(&direct.stdout).into_owned();

    // Cargo external-subcommand form: `cargo cleanme --help`.
    let external = Command::new("cargo")
        .args(["cleanme", "--help"])
        .env("PATH", &env_path)
        // Isolate Cargo home so no user state is touched; the help path
        // performs no filesystem mutation anyway.
        .env("CARGO_HOME", dir.path().join("cargo-home"))
        .output()
        .expect("run cargo cleanme --help");
    assert!(
        external.status.success(),
        "cargo cleanme --help failed: {}",
        String::from_utf8_lossy(&external.stderr)
    );
    let external_stdout = String::from_utf8_lossy(&external.stdout).into_owned();
    assert_eq!(direct_stdout, external_stdout);
    assert!(external_stdout.contains("cargo-cleanme"));
}

#[test]
fn cargo_external_config_edit_help_matches_direct() {
    let (dir, staged) = staged_cargo_cleanme();
    let env_path = path_with(dir.path());
    assert_staged_is_resolved(&env_path, &staged);
    let direct = common::cleanme_command()
        .args(["config", "edit", "--help"])
        .output()
        .expect("run direct config edit --help");
    assert!(direct.status.success());
    let direct_stdout = String::from_utf8_lossy(&direct.stdout).into_owned();
    assert!(direct_stdout.contains("edit"));

    let external = Command::new("cargo")
        .args(["cleanme", "config", "edit", "--help"])
        .env("PATH", &env_path)
        .env("CARGO_HOME", dir.path().join("cargo-home"))
        .output()
        .expect("run cargo cleanme config edit --help");
    assert!(external.status.success());
    assert_eq!(direct_stdout, String::from_utf8_lossy(&external.stdout));
}

/// A command-line `--exclude` must protect the tree it names, however it is
/// spelled.
///
/// The policy patterns are matched against canonicalized workspace roots, so a
/// pattern spelled through a symlink matched nothing: the exclusion failed
/// *open*, and the tree the operator had excluded was cleaned anyway. The
/// config file's own patterns are canonicalized when the config is loaded; the
/// command-line ones needed the same rewrite.
///
/// Platform scope: the Cargo stub is a POSIX `/bin/sh` script, and a symlink
/// is a Unix-shaped fixture.
#[cfg(unix)]
#[test]
fn a_command_line_exclude_spelled_through_a_symlink_still_excludes() {
    use std::os::unix::fs::symlink;
    let fixture = MaintenanceFixture::new(true);
    // The same directory under a second name. The workspace root is
    // canonical, so the pattern has to be canonicalized to reach it.
    let alias = tempfile::tempdir().unwrap();
    let link = alias.path().join("link");
    symlink(fixture.temp.path(), &link).unwrap();
    let pattern = format!("{}/*", link.display());

    let output = fixture.run(&["--dry-run", "--exclude", &pattern]);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["result"]["units"][0]["policy_disposition"], "excluded",
        "the excluded tree must not be a candidate: {json}"
    );
    assert_eq!(
        json["result"]["units"][0]["reason_code"], "excluded",
        "the exclusion must carry its typed code: {json}"
    );
    assert_eq!(
        json["result"]["summary"]["simulated"], 0,
        "nothing may be simulated for an excluded tree: {json}"
    );
    assert_eq!(fixture.clean_calls(), 0, "simulation spawns nothing");
    assert!(
        fixture.artifact().exists(),
        "the excluded tree's bytes must be untouched"
    );

    // The mirror: an `--include` spelled through a symlink must select the
    // tree, not exclude everything.
    let included = fixture.run(&["--dry-run", "--include", &pattern]);
    let included_json: serde_json::Value = serde_json::from_slice(&included.stdout).unwrap();
    assert_eq!(
        included_json["result"]["units"][0]["policy_disposition"], "selected",
        "the included tree must be a candidate: {included_json}"
    );
}

/// A control character in a directory name must never reach the terminal raw.
///
/// The human surfaces escape path text — the invariant `report.rs` states — and
/// the machine surfaces escape it a second time. A newline in a directory name
/// used to reach stderr raw, so one diagnostic occupied three physical
/// terminal rows; an ANSI escape sequence could repaint the operator's screen
/// from a cloned repository's directory name.
///
/// Platform scope: Windows rejects a file name that contains a control
/// character, so the fixture can only be built on the filesystem family that
/// can hold it. Linux is the honest gate.
#[cfg(target_os = "linux")]
mod control_character_names {
    use super::*;

    /// One Cargo project whose directory name carries a control character.
    ///
    /// The name is the only thing under test: every assertion below is about
    /// how the tool *spells* that name, not about what it discovered.
    fn project(parent: &std::path::Path, control: char) -> PathBuf {
        // The control character lives in a *parent* directory's name: the
        // package name has to stay a legal Cargo identifier, and the path is
        // what the surfaces spell.
        let holder = parent.join(format!("we{control}ird"));
        fs::create_dir_all(&holder).unwrap();
        common::inactive_project(&holder, "workspace")
    }

    /// Run cargo-cleanme with the Cargo stub on `PATH`.
    fn run(
        temp: &std::path::Path,
        bin: &std::path::Path,
        root: &std::path::Path,
        target: &std::path::Path,
        format: &str,
        args: &[&str],
    ) -> std::process::Output {
        let config = temp.join("config.toml");
        fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            format,
        ]);
        command.args(args);
        command
            .env("PATH", path_with(bin))
            .env("FIXTURE_ROOT", root)
            .env("FIXTURE_TARGET", target)
            .env("CARGO_LOG", temp.join("cargo.log"))
            .env("CARGO_ARGS_LOG", temp.join("cargo-args.log"))
            .current_dir(temp)
            .output()
            .unwrap()
    }

    /// The scan's non-Cargo diagnostics name the path they are about.
    ///
    /// DEL rather than a newline: the Cargo stub answers with the path inside
    /// a JSON document, and a raw newline inside a JSON string is not valid
    /// JSON — so a newline would measure the stub's infidelity rather than
    /// the product's spelling. DEL is a control character too, and a JSON
    /// string may carry it.
    #[test]
    fn a_control_character_in_a_directory_name_never_reaches_the_scan_diagnostics_raw() {
        let temp = tempfile::tempdir().unwrap();
        let bin = temp.path().join("bin");
        common::write_fake_cargo(&bin, temp.path());
        let root = project(temp.path(), '\u{7f}');
        // The declared target directory cannot be inspected at all: its parent
        // is a file, so the diagnostic has to name it.
        let blocked = root.join("blocked");
        fs::write(&blocked, "not a directory").unwrap();
        let target = blocked.join("target");

        let output = run(
            temp.path(),
            &bin,
            &root,
            &target,
            "json",
            &["scan", root.to_str().unwrap(), "--verbose"],
        );
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            stderr.contains("we\\u{7f}ird"),
            "the escaped spelling must be what the terminal sees: {stderr:?} stdout={stdout:?}"
        );
        assert!(
            !stderr.contains('\u{7f}'),
            "a raw control byte must never reach the terminal: {stderr:?}"
        );
    }

    /// The cleanup's verbose preamble names the roots the run walked.
    #[test]
    fn a_control_character_in_a_directory_name_never_reaches_the_cleanup_preamble_raw() {
        let temp = tempfile::tempdir().unwrap();
        let bin = temp.path().join("bin");
        common::write_fake_cargo(&bin, temp.path());
        let root = project(temp.path(), '\u{7f}');

        let output = run(
            temp.path(),
            &bin,
            &root,
            &root.join("target"),
            "human",
            &["--dry-run", "--verbose", root.to_str().unwrap()],
        );
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            stdout.contains("combined roots"),
            "premise: the verbose preamble must be printed: {stdout:?}"
        );
        assert!(
            stdout.contains("we\\u{7f}ird"),
            "the escaped spelling must be what the terminal sees: {stdout:?}"
        );
        assert!(
            !stdout.contains('\u{7f}'),
            "a raw control byte must never reach the terminal: {stdout:?}"
        );
    }
}

/// A direct `cargo-cleanme cleanme` must keep the operator's ROOT.
///
/// Since M019 the ROOT positional lives on the root, so `cleanme` is a legal
/// ROOT spelling — and it is spelled exactly like the token Cargo injects at
/// argv[1]. Stripping that token because of *what it is spelled* made a
/// bounded cleanup a machine-wide one: the scope label changed from
/// `explicit` to `routine` and the operator's real project trees joined the
/// selected roots.
///
/// The launch context separates the forms: Cargo exports `CARGO` to the
/// external subcommand it runs, a direct invocation does not have it, and a
/// `cargo run` child carries both `CARGO` and package-context variables.
///
/// Platform scope: the Cargo stub this uses is a POSIX `/bin/sh` script, so
/// the case is Unix-only — a lane that could not run the stub would prove
/// nothing here rather than reporting green.
#[cfg(unix)]
#[test]
fn a_direct_cleanme_root_stays_a_bounded_scope() {
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("bin");
    common::write_fake_cargo(&bin, temp.path());
    // The named root, and a sibling that must not become a candidate.
    let named = common::inactive_project(temp.path(), "cleanme");
    let sibling = common::inactive_project(temp.path(), "other");
    let config = temp.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();

    let run = |launch: &str| {
        let mut command = common::cleanme_command();
        // The ROOT comes first on purpose: the token Cargo injects is argv[1],
        // so a ROOT anywhere else would never be the token in question.
        command.args([
            "cleanme",
            "--dry-run",
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
        ]);
        command
            .env("PATH", path_with(&bin))
            .env("FIXTURE_ROOT", &named)
            .env("FIXTURE_TARGET", named.join("target"))
            .env("CARGO_LOG", temp.path().join("cargo.log"))
            .env("CARGO_ARGS_LOG", temp.path().join("cargo-args.log"))
            // Do not inherit the host's Cargo context: the test models each
            // launch form explicitly.
            .env_remove("CARGO_MANIFEST_DIR")
            .env_remove("CARGO_MANIFEST_PATH")
            .env_remove("CARGO_PKG_NAME")
            .current_dir(temp.path());
        match launch {
            "direct" => {
                command.env_remove("CARGO");
            }
            "cargo-external" => {
                command.env("CARGO", "cargo");
            }
            "cargo-run" => {
                command.env("CARGO", "cargo");
                command.env("CARGO_MANIFEST_DIR", temp.path());
            }
            other => panic!("unknown launch context {other}"),
        }
        command.output().unwrap()
    };

    // The direct form: the token is the operator's ROOT, not Cargo's.
    let direct = run("direct");
    assert!(
        direct.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&direct.stdout),
        String::from_utf8_lossy(&direct.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&direct.stdout).unwrap();
    assert_eq!(
        json["scope"], "explicit",
        "a direct `cleanme` must stay a bounded scope: {json}"
    );
    // A resolved root is reported by its canonical spelling, which is not the
    // caller's spelling wherever the temp root is a symlink (macOS's `/var`
    // is, and its canonical form is `/private/var`). Compare against the same
    // spelling, or the case fails on that host for a reason it does not name.
    let named_canonical = named.canonicalize().unwrap();
    assert_eq!(
        json["result"]["selected_roots"],
        serde_json::json!([named_canonical.to_str().unwrap()]),
        "the operator named one directory: {json}"
    );
    let units = json["result"]["units"].as_array().unwrap();
    assert_eq!(units.len(), 1, "only the named root is a candidate: {json}");
    assert_eq!(
        units[0]["workspace_root"],
        named_canonical.to_str().unwrap(),
        "the sibling must not be selected: {json}"
    );
    assert!(
        sibling.join("target").join("artifact.bin").exists(),
        "the sibling's bytes must be untouched: {json}"
    );

    // A `cargo run -- cleanme` child also carries `CARGO`, but its Cargo
    // package context means the token was not injected by an external
    // subcommand; the conservative direction keeps the operator's bounded root.
    let cargo_run = run("cargo-run");
    assert!(
        cargo_run.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&cargo_run.stdout),
        String::from_utf8_lossy(&cargo_run.stderr)
    );
    let cargo_run_json: serde_json::Value = serde_json::from_slice(&cargo_run.stdout).unwrap();
    assert_eq!(
        cargo_run_json["scope"], "explicit",
        "a `cargo run` child must keep the token as a bounded ROOT: {cargo_run_json}"
    );
    assert_eq!(
        cargo_run_json["result"]["selected_roots"],
        serde_json::json!([named_canonical.to_str().unwrap()]),
        "only the named root is a candidate: {cargo_run_json}"
    );

    // The Cargo external-subcommand form, by contrast, loses the injected token
    // and stays Routine. Only the scope label is asserted: the Routine scope
    // spans the machine, so its root list is not a machine-independent fact.
    let external = run("cargo-external");
    assert!(
        external.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&external.stdout),
        String::from_utf8_lossy(&external.stderr)
    );
    let external_json: serde_json::Value = serde_json::from_slice(&external.stdout).unwrap();
    assert_eq!(
        external_json["scope"], "routine",
        "the Cargo-injected token is not a scope selector: {external_json}"
    );
}

#[test]
fn json_scan_is_one_versioned_document_and_stats_stay_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let run = |stats: bool| {
        let mut command = common::cleanme_command();
        command.args(["--config", config.to_str().unwrap(), "--no-progress"]);
        if stats {
            command.arg("--stats");
        }
        command.args(["--format", "json", "scan", dir.path().to_str().unwrap()]);
        command.output().unwrap()
    };
    let plain = run(false);
    assert!(
        plain.status.success(),
        "{}",
        String::from_utf8_lossy(&plain.stderr)
    );
    let with_stats = run(true);
    assert!(with_stats.status.success());
    assert_eq!(plain.stdout, with_stats.stdout);
    let output: serde_json::Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert_eq!(output["schema_version"], 1);
    assert_eq!(output["operation"], "scan");
    assert_eq!(output["scope"], "explicit");
    assert!(String::from_utf8_lossy(&with_stats.stderr).contains("scan stats:"));
    assert_eq!(plain.stdout.iter().filter(|b| **b == b'\n').count(), 1);
}

/// The JSON `scope` label must describe the scope that was resolved, not the
/// flags that were passed.
///
/// A configured `scan.root` with no CLI root resolves to `ScanScope::Explicit`,
/// so the label has to be derived from the resolved policy. Deriving it from
/// `root.is_some()` reported `"routine"` for a scan that was in fact pinned to
/// one explicit root — the label a consumer uses to tell what was scanned.
///
/// A CLI root reports `"explicit"`. Bare `scan` is the full reconciliation
/// and does not consult `scan.root`; that parse is covered without walking
/// the machine.
#[test]
fn json_scope_label_follows_the_resolved_scope_not_the_cli_flags() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    // `root` pins the scan to this directory with no CLI argument, which is the
    // case that previously mislabelled itself as a Routine scan.
    fs::write(
        &config,
        format!(
            "[scan]\nrecency_seconds = 300\nroot = {}\n",
            toml::Value::String(dir.path().to_str().unwrap().replace('\\', "\\\\"))
        ),
    )
    .unwrap();

    let run = |args: &[&str]| {
        let mut command = common::cleanme_command();
        command.args(["--config", config.to_str().unwrap(), "--no-progress"]);
        command.args(["--format", "json", "scan"]);
        command.args(args);
        command.output().unwrap()
    };

    let parsed = cargo_cleanme::cli::Cli::try_parse_normalized_from([
        "cargo-cleanme".into(),
        "--config".into(),
        config.to_str().unwrap().into(),
        "scan".into(),
    ])
    .unwrap();
    assert!(
        matches!(
            parsed.invocation(),
            cargo_cleanme::cli::Invocation::Scan(cargo_cleanme::cli::ScanIntent::Full)
        ),
        "bare scan is the full reconciliation and does not consult scan.root"
    );

    // The CLI root still reports "explicit" — the existing contract, unchanged.
    let from_cli = run(&[dir.path().to_str().unwrap()]);
    assert!(from_cli.status.success());
    let json: serde_json::Value = serde_json::from_slice(&from_cli.stdout).unwrap();
    assert_eq!(json["scope"], "explicit");
}

#[test]
fn repeated_real_cargo_failures_are_grouped_without_losing_json_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    fs::create_dir_all(&root).unwrap();
    let shared_missing_workspace = root.join("missing-workspace");
    for index in 0..1_000 {
        let package = root.join(format!("orphan-{index}"));
        fs::create_dir_all(package.join("src")).unwrap();
        fs::write(package.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(
            package.join("Cargo.toml"),
            format!(
                "[package]\nname = \"orphan-{index}\"\nversion = \"0.1.0\"\nworkspace = \"../missing-workspace\"\n"
            ),
        )
        .unwrap();
    }
    assert!(
        !shared_missing_workspace.exists(),
        "fixture requires every orphan to refer to the same absent workspace"
    );
    let healthy = root.join("healthy");
    fs::create_dir_all(healthy.join("src")).unwrap();
    fs::write(
        healthy.join("Cargo.toml"),
        "[package]\nname='healthy-sibling'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(healthy.join("src/main.rs"), "fn main() {}\n").unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--verbose",
            "--stats",
            "--format",
            "json",
            "scan",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "read-only scan should retain its partial result: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.stderr.len() <= 4_096,
        "1,000 failures must keep human stderr bounded: {} bytes",
        output.stderr.len()
    );
    assert!(
        stderr.contains("1000 Cargo locate failure(s): Caused by:"),
        "identical Cargo causes should be summarized with their count: {stderr}"
    );
    assert!(
        stderr.lines().count() <= 8,
        "repeated failures should not produce one stderr line per manifest: {stderr}"
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["result"]["diagnostics"].as_array().unwrap().len(),
        1_000
    );
    assert_eq!(json["result"]["summary"]["diagnostic_count"], 1_000);
    assert!(
        output.stdout.len() < 500_000,
        "the structured report stays within a predictable size: {} bytes",
        output.stdout.len()
    );
    assert!(
        stderr.contains("locate=1001"),
        "observed locate count: {stderr}"
    );
    assert!(
        stderr.contains("metadata=1"),
        "observed metadata count: {stderr}"
    );
    assert!(
        stderr.contains("failures=1000"),
        "observed failure count: {stderr}"
    );
    assert!(
        stderr.contains("workspaces=1"),
        "healthy sibling resolution: {stderr}"
    );
    assert!(stderr.contains("elapsed="), "elapsed measurement: {stderr}");
    assert_eq!(json["result"]["discovered_manifests"], 1_001);
}

/// Sample Cargo's real locate/metadata behavior across common valid and broken
/// manifest shapes. Assertions pin stage outcomes and invocation context, not
/// Cargo's localized or toolchain-specific prose.
#[test]
fn real_cargo_workspace_failure_matrix_records_stage_and_context() {
    let temp = tempfile::tempdir().unwrap();
    let version = real_cargo_command().arg("--version").output().unwrap();
    assert!(version.status.success());
    let cargo_version = String::from_utf8_lossy(&version.stdout).trim().to_owned();
    assert!(cargo_version.starts_with("cargo "), "{cargo_version}");

    let package = |dir: &std::path::Path, manifest_text: &str| {
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(dir.join("Cargo.toml"), manifest_text).unwrap();
        fs::write(dir.join("Cargo.lock"), "version = 4\n").unwrap();
        dir.join("Cargo.toml")
    };
    let standalone = package(
        &temp.path().join("standalone"),
        "[package]\nname='standalone'\nversion='0.1.0'\nedition='2021'\n",
    );
    let workspace = temp.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    fs::write(
        workspace.join("Cargo.toml"),
        "[workspace]\nmembers=['member']\nresolver='2'\n[workspace.package]\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(workspace.join("Cargo.lock"), "version = 4\n").unwrap();
    let inherited = package(
        &workspace.join("member"),
        "[package]\nname='inherited-member'\nversion.workspace=true\nedition.workspace=true\n",
    );
    let unlisted_member = package(
        &workspace.join("unlisted"),
        "[package]\nname='unlisted-member'\nversion='0.1.0'\nedition='2021'\nworkspace='../'\n",
    );
    let orphan = package(
        &temp.path().join("orphan"),
        "[package]\nname='orphan'\nversion='0.1.0'\nedition='2021'\nworkspace='../missing-root'\n",
    );
    let invalid = package(&temp.path().join("invalid"), "this is invalid toml [\n");
    let parent = temp.path().join("parent");
    fs::create_dir_all(&parent).unwrap();
    fs::write(
        parent.join("Cargo.toml"),
        "[workspace]\nmembers=[]\nexclude=['nested']\nresolver='2'\n",
    )
    .unwrap();
    let nested = package(
        &parent.join("nested"),
        "[package]\nname='nested'\nversion='0.1.0'\nedition='2021'\n",
    );
    let vendor = package(
        &temp.path().join("vendor/vendor-snapshot"),
        "[package]\nname='vendor-snapshot'\nversion='0.1.0'\nedition='2021'\n",
    );

    let probe = |manifest: &std::path::Path| {
        let cwd = manifest.parent().unwrap();
        let locate = real_cargo_command()
            .args(["locate-project", "--workspace", "--manifest-path"])
            .arg(manifest)
            .current_dir(cwd)
            .output()
            .unwrap();
        let metadata = if locate.status.success() {
            Some(
                real_cargo_command()
                    .args([
                        "metadata",
                        "--offline",
                        "--locked",
                        "--no-deps",
                        "--format-version",
                        "1",
                        "--manifest-path",
                    ])
                    .arg(manifest)
                    .current_dir(cwd)
                    .output()
                    .unwrap(),
            )
        } else {
            None
        };
        (locate, metadata)
    };

    let cases = [
        ("standalone", standalone, true, true),
        ("workspace inheritance", inherited, true, true),
        (
            "member absent from workspace.members",
            unlisted_member,
            false,
            false,
        ),
        ("orphaned workspace member", orphan, false, false),
        ("invalid TOML", invalid, false, false),
        ("detached nested project", nested, true, true),
        ("vendor snapshot", vendor, true, true),
    ];
    let mut summary = Vec::new();
    for (name, manifest, locate_ok, metadata_ok) in cases {
        let cwd = manifest.parent().unwrap();
        let (locate, metadata) = probe(&manifest);
        assert_eq!(
            locate.status.success(),
            locate_ok,
            "{name}: {cargo_version}; cwd={}; argv=locate-project --workspace --manifest-path {}; stderr={}",
            cwd.display(),
            manifest.display(),
            String::from_utf8_lossy(&locate.stderr)
        );
        assert_eq!(metadata.is_some(), locate_ok, "{name}: locate stage");
        if let Some(metadata) = metadata {
            assert_eq!(
                metadata.status.success(),
                metadata_ok,
                "{name}: {cargo_version}; cwd={}; stderr={}",
                cwd.display(),
                String::from_utf8_lossy(&metadata.stderr)
            );
        }
        summary.push(format!(
            "{name}: locate={} metadata={}",
            locate.status,
            if metadata_ok { "success" } else { "not-run" }
        ));
    }
    assert_eq!(summary.len(), 7, "{cargo_version}: {summary:?}");
}

/// The real process boundary reports an unavailable Cargo executable as an
/// unresolved locate failure and keeps a read-only scan partial-result tolerant.
#[cfg(unix)]
#[test]
fn unavailable_cargo_executable_is_reported_as_a_locate_spawn_failure() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='spawn-failure-fixture'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    let empty_path = temp.path().join("empty-path");
    fs::create_dir(&empty_path).unwrap();
    let config = temp.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();

    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--verbose",
            "--stats",
            "--format",
            "json",
            "scan",
            root.to_str().unwrap(),
        ])
        .env("PATH", empty_path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "read-only scan retains partial results: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cargo locate-project could not start:"),
        "{stderr}"
    );
    assert!(stderr.contains("locate=1"), "{stderr}");
    assert!(stderr.contains("metadata=0"), "{stderr}");
    assert!(stderr.contains("failures=1"), "{stderr}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(json["result"]["summary"]["diagnostic_count"], 1);
}

/// Distinct causes behind Cargo's identical generic first line must remain in
/// separate human groups, with the group cap preserving only bounded output.
/// This POSIX-only Cargo fixture makes the commands
/// fail for controlled, different second-line causes; its callers are gated
/// with `cfg(unix)` because `/bin/sh` is the executable under test.
#[cfg(unix)]
#[test]
fn cargo_failures_with_shared_generic_line_keep_distinct_cause_groups() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let names = [
        "alpha", "beta", "cause-2", "cause-3", "cause-4", "cause-5", "cause-6", "cause-7",
        "cause-8", "cause-9",
    ];
    for name in names {
        fs::create_dir_all(root.join(name).join("src")).unwrap();
        fs::write(
            root.join(name).join("Cargo.toml"),
            format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n"),
        )
        .unwrap();
        fs::write(root.join(name).join("src/main.rs"), "fn main() {}\n").unwrap();
    }
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let fake_cargo = bin.join("cargo");
    // Deliberate POSIX-only executable fixture. Product code still crosses its
    // normal CargoRunner process boundary; only Cargo's stderr is controlled.
    let mut fake_cargo_script = String::from("#!/bin/sh\ncase \"$*\" in\n");
    for name in names {
        fake_cargo_script.push_str(&format!(
            "  *{name}/Cargo.toml*) cause='Caused by: workspace root {name} is absent' ;;\n"
        ));
    }
    fake_cargo_script.push_str(
        "  *) cause='Caused by: unexpected manifest' ;;\nesac\nprintf '%s\\n%s\\n' 'error: failed searching for potential workspace' \"$cause\" >&2\nexit 101\n",
    );
    fs::write(&fake_cargo, fake_cargo_script).unwrap();
    let mut permissions = fs::metadata(&fake_cargo).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&fake_cargo, permissions).unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--verbose",
            "--format",
            "json",
            "scan",
            root.to_str().unwrap(),
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "read-only scan retains partial results: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("1 Cargo locate failure(s): Caused by: workspace root alpha is absent"),
        "{stderr}"
    );
    assert!(
        stderr.contains("1 Cargo locate failure(s): Caused by: workspace root beta is absent"),
        "{stderr}"
    );
    assert_eq!(
        stderr.matches(" Cargo locate failure(s):").count(),
        8,
        "human presentation shows at most eight distinct causes: {stderr}"
    );
    assert!(
        stderr.contains("2 additional Cargo failure cause(s)"),
        "{stderr}"
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["diagnostics"].as_array().unwrap().len(), 10);
    assert_eq!(json["result"]["summary"]["diagnostic_count"], 10);

    let log = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "log",
            "scan",
            root.to_str().unwrap(),
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(log.status.success());
    assert!(
        log.stderr.is_empty(),
        "Cargo stderr must not enter log mode"
    );
    let log_line = String::from_utf8(log.stdout).unwrap();
    assert!(log_line.is_ascii());
    assert!(log_line.len() <= cargo_cleanme::output::log::MAX_BYTES);
    assert_eq!(log_line.matches('\n').count(), 1);
    assert!(!log_line.contains("workspace root alpha"));
    assert!(!log_line.contains("workspace root beta"));
}

/// Removed scan selectors are rejected by the parser, so they cannot reach
/// traversal at all.
///
/// The pass condition is the specific failure — an unexpected argument, exit
/// 2, nothing on stdout — rather than "the command failed", which a Full scan
/// or a config error could also produce.
#[test]
fn removed_scan_selectors_are_rejected_before_any_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    for args in [
        vec!["scan", "--all"],
        vec!["scan", "--known"],
        vec!["scan", "--full"],
        vec!["scan", dir.path().to_str().unwrap(), "--known"],
    ] {
        let mut command = common::cleanme_command();
        command.args(["--config", config.to_str().unwrap(), "--no-progress"]);
        command.args(&args);
        let output = command.output().unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?} must be a usage error, not a run: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            output.stdout.is_empty(),
            "{args:?} wrote a report before being rejected"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("unexpected argument"),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn json_cleanup_emits_the_requested_mode_and_machine_summary() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"json-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/lib.rs"), "pub fn fixture() {}\n").unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "clean",
            dir.path().to_str().unwrap(),
            "--dryrun",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["operation"], "clean");
    assert_eq!(json["mode"], "simulate");
    assert_eq!(json["result"]["summary"]["simulated"], 0);
    assert_eq!(output.stdout.iter().filter(|b| **b == b'\n').count(), 1);
}

#[test]
fn json_scope_block_is_emitted_with_nonzero_exit_status() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "this is not valid cargo manifest [\n",
    )
    .unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "clean",
            dir.path().to_str().unwrap(),
            "--dryrun",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["scope_blocked"], true);
    assert!(
        json["result"]["scope_reason"]
            .as_str()
            .unwrap()
            .contains("could not be proven"),
        "the block must carry its typed prose reason: {json}"
    );
}

// Platform scope: this case substitutes a POSIX `/bin/sh` Cargo stub, which is
// deliberately Unix-only.
//
// A `#!/bin/sh` file named `cargo` is not a Windows executable: PowerShell and
// `CreateProcess` resolve through PATHEXT and will not run it, so a Windows
// counterpart would have to be a compiled stub rather than the same fixture
// with a different extension. Rather than claim Windows coverage that does not
// exist, the case is scoped to the platform whose executable semantics it
// actually matches. The Unix-only assertions inside it are load-bearing, not
// incidental: the stub is what makes the `clean` invocation observable, and the
// cases assert the stub's own log and argument file.
#[cfg(unix)]
#[test]
fn json_unattended_yes_executes_through_cargo_and_emits_typed_result() {
    use std::{
        os::unix::fs::PermissionsExt,
        time::{Duration, SystemTime},
    };
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("workspace");
    let target = root.join("target");
    let bin = temp.path().join("bin");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(target.join("debug")).unwrap();
    fs::create_dir_all(&bin).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='fixture'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(root.join("Cargo.lock"), "version = 4\n").unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(
        target.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )
    .unwrap();
    let artifact = target.join("artifact.bin");
    fs::write(&artifact, vec![7u8; 4096]).unwrap();
    let old = SystemTime::now() - Duration::from_secs(3600);
    for file in [
        root.join("src/main.rs"),
        root.join("Cargo.toml"),
        root.join("Cargo.lock"),
        target.join("CACHEDIR.TAG"),
        artifact.clone(),
    ] {
        common::backdate_file(&file, old);
    }
    for directory in [target.clone(), target.join("debug")] {
        common::backdate_file(&directory, old);
    }
    // The workspace directory's own mtime is source activity too, so it has to
    // be backdated for the fixture to look inactive under a real recency window.
    // Directory mtimes need a platform-correct handle on Windows (C009).
    for directory in [root.clone(), root.join("src")] {
        common::backdate_file(&directory, old);
    }
    let log = temp.path().join("cargo.log");
    let args_log = temp.path().join("cargo-args.log");
    let fake = bin.join("cargo");
    fs::write(&fake, r##"#!/bin/sh
if [ "$1" = "--version" ]; then printf 'cargo %s (fixture)\n' "${CARGO_VERSION:-1.99.0}"; exit 0; fi
printf '%s\n' "$1" >> "$CARGO_LOG"
case "$1" in
  locate-project) printf '{"root":"%s/Cargo.toml"}\n' "$FIXTURE_ROOT" ;;
  metadata) printf '{"packages":[{"id":"fixture 0.1.0","name":"fixture","version":"0.1.0","manifest_path":"%s/Cargo.toml"}],"workspace_members":["fixture 0.1.0"],"workspace_root":"%s","target_directory":"%s"}\n' "$FIXTURE_ROOT" "$FIXTURE_ROOT" "$FIXTURE_TARGET" ;;
  clean) printf '%s\n' "$@" >> "$CARGO_ARGS_LOG"; rm -f "$FIXTURE_TARGET/artifact.bin" ;;
  *) exit 2 ;;
esac
"##).unwrap();
    let mut permissions = fs::metadata(&fake).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&fake, permissions).unwrap();
    let config = temp.path().join("config.toml");
    // The fixture is backdated by an hour, so the default recency window keeps
    // it eligible; `recency_seconds = 0` is no longer accepted (it would
    // disable the inactivity guard).
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "clean",
            root.to_str().unwrap(),
            "--yes",
            "--profile",
            "dev",
            "--format",
            "json",
        ])
        .env("PATH", path_with(&bin))
        .env("FIXTURE_ROOT", &root)
        .env("FIXTURE_TARGET", &target)
        .env("CARGO_LOG", &log)
        .env("CARGO_ARGS_LOG", &args_log)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["summary"]["cleaned"], 1, "{json}");
    assert_eq!(json["result"]["units"][0]["reason_code"], "cleaned");
    assert_eq!(json["result"]["selector_kind"], "profile");
    assert_eq!(json["result"]["selector_value"], "dev");
    assert_eq!(
        json["result"]["units"][0]["before_bytes"],
        serde_json::Value::Null
    );
    assert_eq!(
        json["result"]["units"][0]["selector_estimate_bytes"],
        serde_json::Value::Null
    );
    // A selector run cannot attribute bytes to the selector, so the estimate
    // stays unknown. The output-union measurement is known in both modes,
    // matching the human "output-union before" line.
    assert!(
        json["result"]["units"][0]["output_union_before_bytes"].is_number(),
        "{json}"
    );
    assert!(!artifact.exists());
    let calls = fs::read_to_string(&log).unwrap();
    assert_eq!(calls.lines().filter(|line| *line == "clean").count(), 1);
    assert!(
        fs::read_to_string(&args_log)
            .unwrap()
            .lines()
            .any(|line| line == "--profile")
    );

    let simulate_output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "clean",
            root.to_str().unwrap(),
            "--profile",
            "dev",
            "--dryrun",
            "--format",
            "json",
        ])
        .env("PATH", path_with(&bin))
        .env("FIXTURE_ROOT", &root)
        .env("FIXTURE_TARGET", &target)
        .env("CARGO_LOG", &log)
        .output()
        .unwrap();
    let simulate_json: serde_json::Value = serde_json::from_slice(&simulate_output.stdout).unwrap();
    assert!(
        simulate_output.status.success(),
        "a simulate report is still a successful run: {}",
        String::from_utf8_lossy(&simulate_output.stderr)
    );
    assert_eq!(simulate_json["result"]["units"][0]["outcome"], "simulated");
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter(|line| *line == "clean")
            .count(),
        1
    );

    let policy_output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "clean",
            root.to_str().unwrap(),
            "--profile",
            "dev",
            "--min-reclaimable-bytes",
            "1",
            "--yes",
            "--format",
            "json",
        ])
        .env("PATH", path_with(&bin))
        .env("FIXTURE_ROOT", &root)
        .env("FIXTURE_TARGET", &target)
        .env("CARGO_LOG", &log)
        .output()
        .unwrap();
    let policy_json: serde_json::Value = serde_json::from_slice(&policy_output.stdout).unwrap();
    assert!(
        policy_output.status.success(),
        "a policy-skipped report is still a successful run: {}",
        String::from_utf8_lossy(&policy_output.stderr)
    );
    assert_eq!(
        policy_json["result"]["units"][0]["reason_code"],
        "selector_unsupported"
    );
    assert_eq!(
        policy_json["result"]["units"][0]["policy_disposition"],
        "selector_estimate_unavailable"
    );
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter(|line| *line == "clean")
            .count(),
        1
    );

    let invalid_package = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "clean",
            root.to_str().unwrap(),
            "--package",
            "missing-package",
            "--yes",
            "--format",
            "json",
        ])
        .env("PATH", path_with(&bin))
        .env("FIXTURE_ROOT", &root)
        .env("FIXTURE_TARGET", &target)
        .env("CARGO_LOG", &log)
        .env("CARGO_ARGS_LOG", &args_log)
        .output()
        .unwrap();
    let invalid_json: serde_json::Value = serde_json::from_slice(&invalid_package.stdout).unwrap();
    assert!(
        invalid_package.status.success(),
        "an invalid-selector report is still a successful run: {}",
        String::from_utf8_lossy(&invalid_package.stderr)
    );
    assert_eq!(
        invalid_json["result"]["units"][0]["reason_code"],
        "selector_invalid"
    );
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter(|line| *line == "clean")
            .count(),
        1
    );

    let unsupported_package = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "clean",
            root.to_str().unwrap(),
            "--package",
            "fixture",
            "--yes",
            "--format",
            "json",
        ])
        .env("PATH", path_with(&bin))
        .env("CARGO_VERSION", "1.97.0")
        .env("FIXTURE_ROOT", &root)
        .env("FIXTURE_TARGET", &target)
        .env("CARGO_LOG", &log)
        .output()
        .unwrap();
    let unsupported_json: serde_json::Value =
        serde_json::from_slice(&unsupported_package.stdout).unwrap();
    assert!(
        unsupported_package.status.success(),
        "an unsupported-selector report is still a successful run: {}",
        String::from_utf8_lossy(&unsupported_package.stderr)
    );
    assert_eq!(
        unsupported_json["result"]["units"][0]["reason_code"],
        "selector_unsupported"
    );
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter(|line| *line == "clean")
            .count(),
        1
    );

    let package_output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "clean",
            root.to_str().unwrap(),
            "--package",
            "fixture@0.1.0",
            "--yes",
            "--format",
            "json",
        ])
        .env("PATH", path_with(&bin))
        .env("FIXTURE_ROOT", &root)
        .env("FIXTURE_TARGET", &target)
        .env("CARGO_LOG", &log)
        .env("CARGO_ARGS_LOG", &args_log)
        .output()
        .unwrap();
    let package_json: serde_json::Value = serde_json::from_slice(&package_output.stdout).unwrap();
    assert!(
        package_output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&package_output.stdout),
        String::from_utf8_lossy(&package_output.stderr)
    );
    assert_eq!(package_json["result"]["units"][0]["reason_code"], "cleaned");
    assert_eq!(package_json["result"]["selector_kind"], "package");
    assert_eq!(package_json["result"]["selector_value"], "fixture@0.1.0");
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter(|line| *line == "clean")
            .count(),
        2
    );
    let cargo_args = fs::read_to_string(args_log).unwrap();
    assert!(cargo_args.lines().any(|line| line == "--package"));
    assert!(cargo_args.lines().any(|line| line == "fixture@0.1.0"));
}

/// The log format keeps its promise on the `config edit` failure path.
///
/// `--format log` promises exactly one ASCII key=value line and no paths or
/// config text. The editor-failure path printed prose **and the config's
/// path**, byte-identical to the human output — so a consumer scraping
/// `key=value` lines received a filesystem path in the one place the format
/// exists to keep it out of.
///
/// The exit code is unchanged (1): the editor's arbitrary status is still
/// never propagated as the tool's.
#[cfg(unix)]
#[test]
fn the_log_format_reports_a_failed_config_edit_without_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let editor = dir.path().join("failing editor.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(&editor, "#!/bin/sh\nexit 17\n").unwrap();
        let mut mode = fs::metadata(&editor).unwrap().permissions();
        mode.set_mode(0o755);
        fs::set_permissions(&editor, mode).unwrap();
    }
    let visual = format!("\"{}\" --wait", editor.display());
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--format",
            "log",
            "config",
            "edit",
        ])
        .env("VISUAL", &visual)
        .env("EDITOR", "editor-that-must-not-win")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains(config.to_str().unwrap()),
        "the log format must not carry the config path: {stderr}"
    );
    assert!(
        stderr.contains("op=config") && stderr.contains("status=error"),
        "the failure must be reported as one typed line: {stderr}"
    );
    assert!(
        stderr.is_ascii(),
        "the log format is ASCII by contract: {stderr}"
    );
    assert!(
        stderr.lines().count() <= 1,
        "the log format is one line: {stderr}"
    );
    // The human surface keeps the prose and the path: it is the surface that
    // is allowed to carry them.
    let human = common::cleanme_command()
        .args(["--config", config.to_str().unwrap(), "config", "edit"])
        .env("VISUAL", &visual)
        .env("EDITOR", "editor-that-must-not-win")
        .output()
        .unwrap();
    assert_eq!(human.status.code(), Some(1));
    let human_stderr = String::from_utf8_lossy(&human.stderr);
    assert!(
        human_stderr.contains(config.to_str().unwrap()),
        "the human surface still names the config: {human_stderr}"
    );
}

#[test]
fn config_edit_uses_fake_editor_process_and_keeps_invalid_edits() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config path with spaces.toml");
    let editor = dir.path().join(if cfg!(windows) {
        "fake editor.ps1"
    } else {
        "fake editor.sh"
    });
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(&editor, "#!/bin/sh\nfor last do :; done\ncase \"$CLEANME_EDITOR_MODE\" in invalid) printf 'invalid = [' > \"$last\";; valid) printf '[scan]\\nrecency_seconds = 42\\n' > \"$last\";; fail) exit 17;; esac\nexit 0\n").unwrap();
        let mut mode = fs::metadata(&editor).unwrap().permissions();
        mode.set_mode(0o755);
        fs::set_permissions(&editor, mode).unwrap();
    }
    #[cfg(windows)]
    fs::write(
        &editor,
        r#"param([string]$ConfigPath)
$utf8 = [System.Text.UTF8Encoding]::new($false)
switch ($env:CLEANME_EDITOR_MODE) {
  'invalid' { [System.IO.File]::WriteAllText($ConfigPath, 'invalid = [', $utf8) }
  'valid' { [System.IO.File]::WriteAllText($ConfigPath, "[scan]`nrecency_seconds = 42`n", $utf8) }
  'fail' { exit 17 }
}
exit 0
"#,
    )
    .unwrap();
    let visual = if cfg!(windows) {
        format!(
            "powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"{}\"",
            editor.display()
        )
    } else {
        format!("\"{}\" --wait", editor.display())
    };
    let run = |mode: &str| {
        common::cleanme_command()
            .args(["--config", config.to_str().unwrap(), "config", "edit"])
            .env("VISUAL", &visual)
            .env("EDITOR", "editor-that-must-not-win")
            .env("CLEANME_EDITOR_MODE", mode)
            .output()
            .unwrap()
    };
    let failed = run("fail");
    // The exit contract is 0/1/2: the editor's arbitrary status is reported
    // in prose, never propagated as our exit code.
    assert_eq!(failed.status.code(), Some(1));
    // `ExitStatus`'s Display is platform-specific: "exit status: 17" on
    // Unix, "exit code: 17" on Windows. Either spelling proves the editor's
    // own status stayed visible in prose instead of becoming our exit code.
    let prose = String::from_utf8_lossy(&failed.stderr);
    assert!(
        prose.contains("exit status: 17") || prose.contains("exit code: 17"),
        "the editor's status must stay visible in prose: {prose}"
    );
    let invalid = run("invalid");
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("is invalid"));
    assert_eq!(fs::read_to_string(&config).unwrap(), "invalid = [");
    let valid = run("valid");
    assert!(
        valid.status.success(),
        "{}",
        String::from_utf8_lossy(&valid.stderr)
    );
    assert!(String::from_utf8_lossy(&valid.stdout).contains("edited"));
    assert_eq!(
        cargo_cleanme::config::load(&config)
            .unwrap()
            .scan
            .recency_seconds,
        42
    );
    let noop = run("noop");
    assert!(noop.status.success());
    assert_eq!(
        cargo_cleanme::config::load(&config)
            .unwrap()
            .scan
            .recency_seconds,
        42
    );
}

// ---------------------------------------------------------------------------
// M012A — canonical maintenance invocation and cleanup mode semantics.
//
// Platform scope for every `#[cfg(unix)]` case below: these substitute a POSIX
// `/bin/sh` Cargo stub (see `common::write_fake_cargo`), which is deliberately
// Unix-only. The load-bearing assertions are the stub's own call log and the
// filesystem, so a lane that could not run the stub proves nothing here rather
// than reporting green.
// ---------------------------------------------------------------------------

/// One inactive Cargo project, a config pinning the maintenance scope to it, and
/// a Cargo stub whose call log proves what was (and was not) spawned.
#[cfg(unix)]
struct MaintenanceFixture {
    temp: tempfile::TempDir,
    root: PathBuf,
    target: PathBuf,
    config: PathBuf,
    log: PathBuf,
    args_log: PathBuf,
    bin: PathBuf,
}

#[cfg(unix)]
impl MaintenanceFixture {
    fn new(with_configured_root: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = common::inactive_project(temp.path(), "workspace");
        let target = root.join("target");
        let bin = temp.path().join("bin");
        common::write_fake_cargo(&bin, temp.path());
        let config = temp.path().join("config.toml");
        let body = if with_configured_root {
            format!(
                "[scan]\nrecency_seconds = 300\nroot = {}\n",
                toml::Value::String(root.to_str().unwrap().replace('\\', "\\\\"))
            )
        } else {
            "[scan]\nrecency_seconds = 300\n".to_string()
        };
        fs::write(&config, body).unwrap();
        Self {
            log: temp.path().join("cargo.log"),
            args_log: temp.path().join("cargo-args.log"),
            temp,
            root,
            target,
            config,
            bin,
        }
    }

    /// Run cargo-cleanme from an arbitrary working directory.
    ///
    /// M014 makes the working directory part of the contract, so a test that
    /// wants "the same run, somewhere else" needs to be able to say so.
    fn run_from(&self, cwd: &std::path::Path, args: &[&str]) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
        ]);
        command.args(args);
        command
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.root)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            .current_dir(cwd)
            .output()
            .unwrap()
    }

    /// Run with an explicit output format.
    ///
    /// The interactive-refusal tests need to name the format themselves: `-i`
    /// is refused *because of* the format in one case, so inheriting the
    /// default `json` would make the two tests indistinguishable.
    fn run_with_format(&self, args: &[&str], format: &str) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            format,
        ]);
        command.args(args);
        command
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.root)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            .current_dir(&self.root)
            .output()
            .unwrap()
    }

    /// Run with human output, the only format a terminal session can carry.
    fn run_human(&self, args: &[&str]) -> std::process::Output {
        self.run_with_format(args, "human")
    }

    /// Human format with locate failure: the blocked human report path.
    fn run_human_with_locate_failure(&self, args: &[&str]) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "human",
        ]);
        command.args(args);
        command
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.root)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            .env("CARGO_FAIL_LOCATE", "1")
            .current_dir(&self.root)
            .output()
            .unwrap()
    }

    /// Run cargo-cleanme with the stub on PATH and return its output.
    fn run(&self, args: &[&str]) -> std::process::Output {
        self.run_with_locate_failure(args, false)
    }

    fn run_with_locate_failure(&self, args: &[&str], fail_locate: bool) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
        ]);
        command.args(args);
        command
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.root)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            .env("CARGO_FAIL_LOCATE", if fail_locate { "1" } else { "" })
            // M014: bare invocation anchors its *selection* to the working
            // directory. The fixture root is this scenario's working
            // directory, so run there. Load-bearing, not cosmetic: without it
            // every candidate is correctly reported as
            // `skipped_outside_selection` and nothing is ever cleaned.
            .current_dir(&self.root)
            .output()
            .unwrap()
    }

    fn clean_calls(&self) -> usize {
        common::cargo_calls(&self.log, "clean")
    }

    /// M017 scoped-proof scenario: the clean root is the fixture temp dir,
    /// holding the resolving workspace plus a refused orphan. Returns the
    /// orphan manifest path for assertions.
    fn refused_orphan(&self) -> PathBuf {
        let orphan = self.temp.path().join("refused-orphan/Cargo.toml");
        fs::create_dir_all(orphan.parent().unwrap()).unwrap();
        fs::write(&orphan, "[package]\nname='orphan'\nversion='0.1.0'\n").unwrap();
        orphan
    }

    /// M017: run cleanup over the scoped-proof scenario with an explicit
    /// format. `believes` selects the parent-naming refusal (passenger)
    /// over the generic one (scope note). Unix-gated like the POSIX stub
    /// knobs it sets.
    #[cfg(unix)]
    fn run_island_scenario(
        &self,
        args: &[&str],
        format: &str,
        believes: bool,
    ) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            format,
        ]);
        command.args(args);
        command
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.root)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            .env("CARGO_FAIL_LOCATE_FOR", "refused-orphan");
        if believes {
            command.env("CARGO_FAIL_LOCATE_BELIEVES", "1");
        }
        command.current_dir(&self.root).output().unwrap()
    }

    /// Run the same argv through Cargo's external-subcommand entry point.
    ///
    /// The binary under test is staged *inside* `self.bin` — the same directory
    /// that holds the Cargo stub — so `cargo cleanme` resolves it while the
    /// stub still intercepts every Cargo call cargo-cleanme makes in turn.
    /// `assert_staged_is_resolved` below is the premise: without it this case
    /// would report on whichever `cargo-cleanme` happened to be installed, which
    /// is the C012 failure.
    #[cfg(unix)]
    fn run_as_plugin(&self, args: &[&str]) -> std::process::Output {
        let staged = self
            .bin
            .join(format!("cargo-cleanme{}", std::env::consts::EXE_SUFFIX));
        stage_runnable_binary(&staged);
        let path = path_with(&self.bin);
        assert_staged_is_resolved(&path, &staged);

        let real_cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let mut command = Command::new("cargo");
        command.args(["cleanme", "--config"]);
        command.arg(&self.config);
        command.args(["--no-progress", "--format", "json"]);
        command.args(args);
        command
            .env("PATH", &path)
            .env("CARGO_REAL", real_cargo)
            // A plain-shell `cargo cleanme` has no package context; Cargo
            // passes inherited package variables through to an external
            // subcommand, so the `cargo test` ones must not leak in.
            .env_remove("CARGO_MANIFEST_DIR")
            .env_remove("CARGO_MANIFEST_PATH")
            .env_remove("CARGO_PKG_NAME")
            .env("FIXTURE_ROOT", &self.root)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            // M014: bare invocation anchors its *selection* to the working
            // directory. The fixture root is this scenario's working
            // directory, so run there. This is load-bearing, not cosmetic:
            // without it every candidate is legitimately reported as
            // `skipped_outside_selection` and nothing is ever cleaned.
            .current_dir(&self.root)
            .output()
            .unwrap()
    }

    fn artifact(&self) -> PathBuf {
        self.target.join("artifact.bin")
    }

    /// Recreate the deleted artifact and put its timestamps back where the
    /// recency guard can see an inactive project again. A real Execute removed
    /// it, which also refreshed the enclosing directory's mtime.
    fn restore_artifact(&self) {
        let artifact = self.artifact();
        fs::write(&artifact, vec![7u8; 4096]).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        common::backdate_file(&artifact, old);
        common::backdate_file(&self.target, old);
    }
}

/// ADR 003 §1: bare `cargo cleanme` is Routine Execute through the ordinary
/// combined-root safety engine, not a read-only scan.
///
/// This is the premise-negative regression for the milestone. Under the
/// pre-M012A dispatch, `Cli::command` was `None` and `main` fell through to
/// `run_scan(None, false, ...)`, so this run produced `operation = "scan"`,
/// never invoked Cargo clean, and left the artifact in place.
/// M014 / ADR 006: the working directory anchors *which proven units are
/// cleaned*, and never which units are *proven*.
///
/// These two runs are identical except for the working directory. Both discover
/// and prove the same private workspace over the same bytes; only the anchor
/// differs. Asserting both directions is what distinguishes "the selection
/// filter works" from "the scan got narrower" — the second would quietly
/// promote shared output to `private` (ADR 006), and the first case below is
/// the observable difference between them.
#[cfg(unix)]
#[test]
fn working_directory_anchor_selects_without_narrowing_the_ownership_universe() {
    let fixture = MaintenanceFixture::new(true);
    assert!(fixture.artifact().exists(), "premise: the artifact exists");

    // Standing somewhere unrelated: it is proven, then left untouched. This
    // must be a *disjoint* directory, not the fixture's parent — the anchor
    // matches ancestors too, so the parent would legitimately still select the
    // workspace (that direction is asserted separately in `cli.rs`).
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = fixture.run_from(elsewhere.path(), &["--dry-run"]);
    let outside_json: serde_json::Value = serde_json::from_slice(&outside.stdout).unwrap();
    assert_eq!(
        outside_json["result"]["summary"]["cleaned"], 0,
        "nothing outside the anchor may be cleaned: {outside_json}"
    );
    assert_eq!(
        outside_json["result"]["units"][0]["reason_code"], "skipped_outside_selection",
        "an excluded unit must carry a typed code, never vanish: {outside_json}"
    );
    // The premise that makes this a *selection* test rather than a discovery
    // test: the unit was fully discovered, resolved and measured.
    assert_eq!(
        outside_json["result"]["discovered_manifests"], 1,
        "the universe must still be discovered: {outside_json}"
    );
    assert_eq!(
        outside_json["result"]["resolved_workspaces"], 1,
        "the workspace must still resolve and be classified: {outside_json}"
    );
    assert_eq!(
        outside_json["result"]["units"][0]["ownership"], "private",
        "ownership is classified over the full universe, not the anchor: {outside_json}"
    );
    assert_eq!(fixture.clean_calls(), 0, "simulation spawns nothing");

    // Standing inside it: the same proven unit is now a candidate.
    let inside = fixture.run(&["--dry-run"]);
    let inside_json: serde_json::Value = serde_json::from_slice(&inside.stdout).unwrap();
    assert_eq!(
        inside_json["result"]["summary"]["simulated"], 1,
        "the anchored workspace must be simulated: {inside_json}"
    );
    assert_eq!(
        inside_json["result"]["units"][0]["reason_code"], "simulated",
        "{inside_json}"
    );
}

/// `-i` needs a terminal on both stdin and stdout.
///
/// The test process has neither, so this is the precondition exercised for
/// real rather than through a mock. The discriminating assertion is the exit
/// code *and* the reason: a test that only checked "it failed" would pass just
/// as well against an unrelated crash.
#[cfg(unix)]
#[test]
fn interactive_without_a_terminal_is_a_usage_error_that_names_the_reason() {
    let fixture = MaintenanceFixture::new(true);
    let output = fixture.run_human(&["-i"]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a missing terminal is a usage error, not a crash and not a silent no-op\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("requires a terminal"),
        "the reason must be legible: {stderr}"
    );
    assert!(
        stderr.contains("input is not a terminal"),
        "the specific failing stream must be named: {stderr}"
    );
    assert_eq!(
        fixture.clean_calls(),
        0,
        "a refused session must not spawn anything"
    );
    assert!(
        fixture.artifact().exists(),
        "a refused session must not touch bytes"
    );
}

/// The machine formats cannot carry a terminal session.
///
/// This guards a contract decision rather than an implementation detail: JSON
/// and log mode are automation contracts, and inventing a "the operator
/// stopped here" document for them would be a new schema nobody asked for.
#[cfg(unix)]
#[test]
fn interactive_refuses_the_machine_output_formats() {
    // JSON and log are the automation contracts. Carrying a terminal session
    // in either would mean inventing a document shape for "the operator stopped
    // here", which is a new schema nobody asked for. The refusal is the
    // honest answer.
    //
    // Each format is asserted against *its own* contract: human/JSON prose
    // explains itself, while log mode is specified to carry a bounded code and
    // no text at all. A single shared assertion would pass for the wrong reason
    // in one of the two.
    let json_fixture = MaintenanceFixture::new(true);
    let json = json_fixture.run_with_format(&["-i"], "json");
    assert_eq!(
        json.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&json.stderr)
    );
    let json_stderr = String::from_utf8_lossy(&json.stderr);
    assert!(
        json_stderr.contains("requires human output"),
        "JSON mode has no prose channel, so the human path must still explain: {json_stderr}"
    );
    assert_eq!(json_fixture.clean_calls(), 0, "no spawn for --format json");

    let log_fixture = MaintenanceFixture::new(true);
    let log = log_fixture.run_with_format(&["-i"], "log");
    assert_eq!(
        log.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&log.stderr)
    );
    let log_stderr = String::from_utf8_lossy(&log.stderr);
    assert!(
        log_stderr.contains("op=clean") && log_stderr.contains("status=error"),
        "log mode's refusal must still be a greppable bounded line: {log_stderr}"
    );
    assert!(
        !log_stderr.contains("requires human output"),
        "log mode must not carry prose — that is its contract: {log_stderr}"
    );
    assert_eq!(log_fixture.clean_calls(), 0, "no spawn for --format log");
}

/// `-i` with `--dry-run` still refuses a redirected terminal.
///
/// The mode changes what a session *does* after the operator presses Enter; it
/// cannot conjure a terminal. A test that let `--dry-run -i` through here would
/// be letting the safest spelling skip the check.
#[cfg(unix)]
#[test]
fn interactive_dry_run_still_requires_a_terminal() {
    let fixture = MaintenanceFixture::new(true);
    let output = fixture.run_human(&["-i", "--dry-run"]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("requires a terminal"),
        "the precondition is not a mode-dependent behaviour"
    );
    assert_eq!(fixture.clean_calls(), 0);
}

#[cfg(unix)]
#[test]
fn bare_invocation_executes_routine_cleanup_and_is_not_a_scan() {
    let fixture = MaintenanceFixture::new(true);
    assert!(fixture.artifact().exists(), "premise: the artifact exists");

    let output = fixture.run(&[]);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    assert_eq!(
        json["operation"], "clean",
        "bare invocation must reach cleanup, not scan: {json}"
    );
    assert!(
        json["result"]["units"].is_array(),
        "a cleanup envelope has units; a scan envelope has groups: {json}"
    );
    assert_eq!(json["mode"], "execute");
    // A configured legacy `scan.root` is the exclusive Explicit override, so
    // the resolved scope — not the argv spelling — is what the label names.
    assert_eq!(json["scope"], "explicit", "{json}");
    assert_eq!(json["result"]["summary"]["cleaned"], 1, "{json}");

    // The behaviour, not just the label: Cargo was invoked and the artifact is
    // gone. A scan would have left both untouched.
    assert_eq!(fixture.clean_calls(), 1, "{json}");
    assert!(!fixture.artifact().exists(), "execute must clean");
}

/// ADR 003 §2: bare `--dry-run` is application simulation and spawns no
/// `cargo clean` process at all — not even Cargo's own dry run.
#[cfg(unix)]
#[test]
fn bare_dry_run_simulates_with_zero_cargo_clean_processes() {
    let fixture = MaintenanceFixture::new(true);
    let output = fixture.run(&["--dry-run"]);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["operation"], "clean");
    assert_eq!(json["mode"], "simulate", "{json}");
    assert_eq!(json["scope"], "explicit", "{json}");
    assert_eq!(json["result"]["summary"]["simulated"], 1, "{json}");
    assert_eq!(json["result"]["summary"]["cleaned"], 0, "{json}");

    // The discriminating assertion: simulation resolved and proved everything,
    // and still spawned nothing.
    assert_eq!(
        fixture.clean_calls(),
        0,
        "--dry-run must invoke no cargo clean of any kind"
    );
    assert!(
        fixture.artifact().exists(),
        "simulation must not remove anything"
    );
    // Cargo *was* used for workspace resolution, which is what makes this a
    // simulation rather than a skip.
    assert!(common::cargo_calls(&fixture.log, "metadata") >= 1);
}

/// C034 positive control: resolve the default Routine seed under an isolated
/// HOME, then let the real Cargo executable build and clean a disposable crate.
/// The shell wrapper records Cargo invocations while forwarding every command
/// to the real toolchain; the staged plugin proves `cargo cleanme` resolves to
/// this test binary. This is Unix-scoped because the wrapper is a POSIX script.
#[cfg(unix)]
#[test]
fn routine_bare_dry_run_and_execute_use_real_cargo_on_default_seed() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let projects = home.join("projects");
    let project = projects.join("routine-real-cargo");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname='routine-real-cargo'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(
        project.join("src/main.rs"),
        "fn main() { println!(\"fixture\"); }\n",
    )
    .unwrap();

    let cargo_home = home.join(".cargo");
    fs::create_dir_all(&cargo_home).unwrap();
    let build = real_cargo_command()
        .args(["build", "--offline", "--manifest-path"])
        .arg(project.join("Cargo.toml"))
        .env("HOME", &home)
        .env("CARGO_HOME", &cargo_home)
        .output()
        .expect("run real Cargo build");
    assert!(
        build.status.success(),
        "real Cargo fixture build failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let target = project.join("target");
    let before = directory_bytes(&target);
    assert!(before > 0, "real Cargo must create non-empty target output");

    // Make the source workspace inactive after the actual build.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    backdate_tree(&project, old);

    let bin = temp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let staged = bin.join(format!("cargo-cleanme{}", std::env::consts::EXE_SUFFIX));
    stage_runnable_binary(&staged);

    let real_path = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(&real_path)))
            .unwrap();
    assert_staged_is_resolved(&path, &staged);
    let wrapper = bin.join("cargo");
    let calls = temp.path().join("cargo-calls.log");
    let real_cargo = std::env::var_os("CARGO")
        .unwrap_or_else(|| std::ffi::OsString::from("cargo"))
        .to_string_lossy()
        .to_string();
    // Deliberate POSIX wrapper: log exact argv, then delegate all behavior to
    // the real Cargo binary. The checker sees this only in a cfg(unix) test.
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            calls.display(),
            real_cargo.replace('\'', "'\\''")
        ),
    )
    .unwrap();
    let mut permissions = fs::metadata(&wrapper).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&wrapper, permissions).unwrap();

    let config = temp.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let run = |extra: &[&str]| {
        Command::new(&wrapper)
            .args(["cleanme", "--config"])
            .arg(&config)
            .args(["--no-progress", "--format", "json"])
            .args(extra)
            .env("HOME", &home)
            .env("CARGO_HOME", &cargo_home)
            .env("PATH", &path)
            // Model a plain-shell external subcommand: no package context.
            .env_remove("CARGO_MANIFEST_DIR")
            .env_remove("CARGO_MANIFEST_PATH")
            .env_remove("CARGO_PKG_NAME")
            // M014: anchor the bare invocation's selection to this scenario's
            // working directory.
            .current_dir(&home)
            .output()
            .expect("run staged cargo cleanme")
    };

    let simulation = run(&["--dry-run"]);
    assert!(
        simulation.status.success(),
        "simulation stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&simulation.stdout),
        String::from_utf8_lossy(&simulation.stderr)
    );
    let simulated: serde_json::Value = serde_json::from_slice(&simulation.stdout).unwrap();
    assert_eq!(simulated["operation"], "clean");
    assert_eq!(simulated["scope"], "routine", "{simulated}");
    assert_eq!(simulated["mode"], "simulate");
    assert_eq!(
        simulated["result"]["summary"]["simulated"], 1,
        "{simulated}"
    );
    assert_eq!(
        directory_bytes(&target),
        before,
        "simulation mutated target"
    );
    assert!(
        !fs::read_to_string(&calls)
            .unwrap_or_default()
            .lines()
            .any(|line| line.split_whitespace().next() == Some("clean")),
        "simulation must not spawn cargo clean"
    );

    let execution = run(&[]);
    assert!(
        execution.status.success(),
        "execute stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&execution.stdout),
        String::from_utf8_lossy(&execution.stderr)
    );
    let executed: serde_json::Value = serde_json::from_slice(&execution.stdout).unwrap();
    assert_eq!(executed["operation"], "clean");
    assert_eq!(executed["scope"], "routine", "{executed}");
    assert_eq!(executed["mode"], "execute");
    assert_eq!(executed["result"]["summary"]["cleaned"], 1, "{executed}");
    let logged = fs::read_to_string(&calls).unwrap();
    assert_eq!(
        logged
            .lines()
            .filter(|line| line.split_whitespace().next() == Some("clean"))
            .count(),
        1,
        "{logged}"
    );
    assert!(
        directory_bytes(&target) < before,
        "real cargo clean reclaimed no bytes"
    );
}

#[cfg(unix)]
fn directory_bytes(path: &std::path::Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    let mut total = 0;
    for entry in fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        let metadata = entry.metadata().unwrap();
        if metadata.is_dir() {
            total += directory_bytes(&entry.path());
        } else {
            total += metadata.len();
        }
    }
    total
}

fn backdate_tree(path: &std::path::Path, old: std::time::SystemTime) {
    for entry in fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        let child = entry.path();
        if entry.file_type().unwrap().is_dir() {
            backdate_tree(&child, old);
        } else {
            common::backdate_file(&child, old);
        }
    }
    common::backdate_file(path, old);
}

/// A bare maintenance run with no known roots is a successful no-op report,
/// not an error: exit 0 with a complete envelope stating the resolved scope.
///
/// Platform scope: `directories` resolves `$HOME` on Unix, so overriding it
/// gives a home with none of the Routine seed directories and no learned state.
/// Windows resolves the profile through a known-folder API that ignores the
/// environment, so this fixture cannot bound the scope there; the Windows lane
/// covers the equivalent zero-result path through `json_scan_within_an_empty_root`.
#[cfg(unix)]
#[test]
fn bare_cleanup_with_no_known_roots_is_a_successful_no_op() {
    let fixture = MaintenanceFixture::new(false);
    let home = tempfile::tempdir().unwrap();
    let mut command = common::cleanme_command();
    command.args([
        "--config",
        fixture.config.to_str().unwrap(),
        "--no-progress",
        "--format",
        "json",
    ]);
    let output = command
        .env("HOME", home.path())
        .env("PATH", path_with(&fixture.bin))
        // ADR 009: the working directory joins the maintenance scope, so the
        // scenario's "no known roots" has to include "no workspace under the
        // working directory". The empty home is that directory; without this
        // pin the test would silently scope to whatever directory the test
        // runner happened to start in.
        .current_dir(home.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "an empty maintenance scope is not an error:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["operation"], "clean", "{json}");
    assert_eq!(json["scope"], "routine", "{json}");
    assert_eq!(json["mode"], "execute", "{json}");
    assert_eq!(json["result"]["summary"]["cleaned"], 0, "{json}");
    assert_eq!(json["result"]["units"], serde_json::json!([]), "{json}");
}

/// Unresolved ownership blocks the whole selected scope in every mode, and the
/// block is visible through the bare front door.
#[cfg(unix)]
#[test]
fn bare_cleanup_with_unresolved_ownership_blocks_and_runs_no_cargo_clean() {
    for mode in ["execute", "simulate", "preview"] {
        let fixture = MaintenanceFixture::new(true);
        // Inject a Cargo locate failure while keeping the real project
        // manifest valid. This exercises unresolved Cargo coverage rather
        // than a filesystem discovery or TOML parse failure.
        let root = fixture.root.to_str().unwrap().to_owned();
        let args = match mode {
            "execute" => vec![],
            "simulate" => vec!["--dry-run"],
            "preview" => vec!["clean", root.as_str(), "--cargo-preview"],
            _ => unreachable!(),
        };
        let output = fixture.run_with_locate_failure(&args, true);
        assert_eq!(output.status.code(), Some(1), "mode={mode}: {output:?}");
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["operation"], "clean", "{json}");
        assert_eq!(json["mode"], mode, "{json}");
        assert_eq!(json["result"]["scope_blocked"], true, "{json}");
        assert!(
            json["result"]["scope_reason"]
                .as_str()
                .unwrap()
                .contains("ownership could not be proven"),
            "{json}"
        );
        assert_eq!(
            fixture.clean_calls(),
            0,
            "blocked {mode} must spawn no Cargo clean"
        );
    }
}

/// The blocked human report names the blocking manifests while the JSON
/// surface stays exactly one object: two renderings of one result.
/// Unix-gated like the locate-failure case it extends: the fixture
/// substitutes a POSIX shell stub for Cargo.
#[cfg(unix)]
#[test]
fn blocked_human_cleanup_report_names_manifests_and_json_stays_one_object() {
    let fixture = MaintenanceFixture::new(true);
    let human = fixture.run_human_with_locate_failure(&[]);
    assert_eq!(human.status.code(), Some(1), "{human:?}");
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(
        text.contains("cleanup ownership could not be proven"),
        "block message retained: {text}"
    );
    // Nothing resolved (the only manifest was refused), so no unit exists
    // and the zero-unit edge blocks — while the refused manifest is still
    // named as a scope note, not a partition.
    assert!(
        text.contains("unresolved [locate]"),
        "the refused manifest is listed with stage: {text}"
    );
    assert!(
        !text.contains("proof-island partition"),
        "no partition section anymore: {text}"
    );
    assert_eq!(
        fixture.clean_calls(),
        0,
        "a refused-only scope spawns nothing"
    );
    let json_out = fixture.run_with_locate_failure(&[], true);
    let json: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(json["result"]["scope_blocked"], true, "{json}");
}

/// M017: the repo-owned G1 shape — one provable workspace plus one refused
/// manifest under the same clean root. Scoped proof cleans the unit and
/// reports the note without blocking: exit 0. Unix-gated: POSIX shell stub
/// with selective refusal.
#[cfg(unix)]
#[test]
fn scoped_execute_cleans_provable_unit_and_reports_refused_orphan() {
    let fixture = MaintenanceFixture::new(false);
    let _orphan = fixture.refused_orphan();
    let root = fixture.temp.path().to_str().unwrap().to_string();
    let json_out = fixture.run_island_scenario(&["clean", &root], "json", false);
    assert_eq!(
        json_out.status.code(),
        Some(0),
        "a scope note never blocks: {}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    // Exactly one JSON object: parsing consumes all of stdout.
    let json: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(json["result"]["scope_blocked"], false, "{json}");
    let units = json["result"]["units"].as_array().unwrap();
    assert_eq!(units.len(), 1, "{json}");
    assert_eq!(units[0]["outcome"], "cleaned", "{json}");
    assert!(
        json["result"]["unresolved_participants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["manifest"]
                .as_str()
                .unwrap()
                .ends_with("refused-orphan/Cargo.toml")),
        "the refused orphan is named: {json}"
    );
    assert_eq!(fixture.clean_calls(), 1, "exactly one Cargo clean ran");
    assert!(
        !fixture.artifact().exists(),
        "the proven unit was really cleaned"
    );
}

/// M017: the Simulate twin predicts the unit spawn with zero spawns and no
/// block.
#[cfg(unix)]
#[test]
fn scoped_simulate_predicts_unit_spawn_with_zero_spawns() {
    let fixture = MaintenanceFixture::new(false);
    let _orphan = fixture.refused_orphan();
    let root = fixture.temp.path().to_str().unwrap().to_string();
    let json_out = fixture.run_island_scenario(&["clean", &root, "--dry-run"], "json", false);
    assert_eq!(
        json_out.status.code(),
        Some(0),
        "a scope note never blocks: {json_out:?}"
    );
    let json: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(json["result"]["scope_blocked"], false, "{json}");
    let units = json["result"]["units"].as_array().unwrap();
    assert_eq!(units.len(), 1, "{json}");
    assert_eq!(units[0]["outcome"], "simulated", "{json}");
    assert_eq!(fixture.clean_calls(), 0, "simulation spawns nothing");
    assert!(fixture.artifact().exists(), "simulation touches nothing");
}

/// M017 G1c shape: a refusal naming the resolved workspace rides along as
/// a passenger. The unit proceeds with the passenger named in the
/// unresolved participants — and exit 0.
#[cfg(unix)]
#[test]
fn scoped_execute_carries_parent_naming_refusal_as_passenger() {
    let fixture = MaintenanceFixture::new(false);
    let _orphan = fixture.refused_orphan();
    let root = fixture.temp.path().to_str().unwrap().to_string();
    let json_out = fixture.run_island_scenario(&["clean", &root], "json", true);
    assert_eq!(json_out.status.code(), Some(0), "{json_out:?}");
    let json: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(json["result"]["scope_blocked"], false, "{json}");
    let passengers = json["result"]["unresolved_participants"]
        .as_array()
        .unwrap();
    assert_eq!(passengers.len(), 1, "{json}");
    assert!(
        passengers[0]["manifest"]
            .as_str()
            .unwrap()
            .ends_with("refused-orphan/Cargo.toml"),
        "the refused orphan is named: {json}"
    );
    let units = json["result"]["units"].as_array().unwrap();
    assert_eq!(units.len(), 1, "{json}");
    assert_eq!(units[0]["outcome"], "cleaned", "{json}");
    assert_eq!(fixture.clean_calls(), 1);
}

/// M017: the human render carries completed rows and the reported note
/// together — two renderings of one result, with no block and no island
/// outcomes.
#[cfg(unix)]
#[test]
fn scoped_human_report_carries_rows_and_reported_note_without_block() {
    let fixture = MaintenanceFixture::new(false);
    let _orphan = fixture.refused_orphan();
    let root = fixture.temp.path().to_str().unwrap().to_string();
    let human = fixture.run_island_scenario(&["clean", &root], "human", false);
    assert_eq!(human.status.code(), Some(0), "{human:?}");
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(
        !text.contains("cleanup ownership could not be proven"),
        "no block: {text}"
    );
    assert!(
        !text.contains("reported unprovable participant(s), not blocking"),
        "the quiet surface does not list passengers: {text}"
    );
    let verbose =
        fixture.run_island_scenario(&["clean", "--verbose", "--dry-run", &root], "human", false);
    assert_eq!(verbose.status.code(), Some(0), "{verbose:?}");
    let verbose_text = String::from_utf8_lossy(&verbose.stdout);
    assert!(
        verbose_text.contains("reported unprovable participant(s), not blocking"),
        "the note is named on the verbose report: {verbose_text}"
    );
    assert!(text.contains("Cleaned"), "the completed row: {text}");
    assert!(!text.contains("island outcomes"), "{text}");
    assert_eq!(fixture.clean_calls(), 1);
}

/// -i refuses without a terminal before any listing — the terminal
/// precondition precedes the candidate listing, so nothing is ever offered
/// without a session to choose in. The positive offer path (proceed rows)
/// is covered at the listing level, where a TTY is not required.
#[cfg(unix)]
#[test]
fn interactive_clean_root_without_a_terminal_is_a_usage_error() {
    let fixture = MaintenanceFixture::new(true);
    let root = fixture.temp.path().to_str().unwrap().to_string();
    let output = fixture.run_human(&["clean", &root, "-i"]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a missing terminal is a usage error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("requires a terminal"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fixture.clean_calls(), 0);
}

/// Advanced cleanup defaults to Execute, and Cargo's own preview is reachable
/// only under its explicit name.
#[cfg(unix)]
#[test]
fn advanced_cleanup_defaults_to_execute_and_cargo_preview_is_explicit() {
    let fixture = MaintenanceFixture::new(true);
    let root = fixture.root.to_str().unwrap().to_string();

    let execute = fixture.run(&["clean", &root]);
    assert!(
        execute.status.success(),
        "{}",
        String::from_utf8_lossy(&execute.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&execute.stdout).unwrap();
    assert_eq!(json["operation"], "clean");
    assert_eq!(json["scope"], "explicit", "{json}");
    assert_eq!(
        json["mode"], "execute",
        "absent a mode flag, clean executes: {json}"
    );
    assert_eq!(json["result"]["summary"]["cleaned"], 1, "{json}");
    assert_eq!(fixture.clean_calls(), 1);
    assert!(!fixture.artifact().exists());

    // Recreate the artifact so the preview has something to prove it did not do.
    fixture.restore_artifact();
    let preview = fixture.run(&["clean", &root, "--cargo-preview"]);
    assert!(preview.status.success());
    let json: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(json["mode"], "preview", "{json}");
    assert_eq!(json["result"]["summary"]["previewed"], 1, "{json}");
    assert_eq!(
        fixture.clean_calls(),
        2,
        "Cargo preview does spawn Cargo, with --dry-run"
    );
    assert!(
        fixture.artifact().exists(),
        "Cargo preview must never remove anything"
    );
    assert!(
        fs::read_to_string(&fixture.args_log)
            .unwrap()
            .lines()
            .any(|line| line == "--dry-run"),
        "Cargo preview is Cargo's own --dry-run, distinguishable from simulation"
    );

    // Simulation adds nothing: still two Cargo clean invocations in total.
    let simulate = fixture.run(&["clean", &root, "--dry-run"]);
    assert!(simulate.status.success());
    let json: serde_json::Value = serde_json::from_slice(&simulate.stdout).unwrap();
    assert_eq!(json["mode"], "simulate", "{json}");
    assert_eq!(fixture.clean_calls(), 2);
    assert!(fixture.artifact().exists());
}

/// The retained compatibility aliases select exactly the canonical modes and
/// nothing else. They print nothing, so an unattended run stays quiet.
#[cfg(unix)]
#[test]
fn hidden_compatibility_aliases_map_exactly_to_the_canonical_modes() {
    let fixture = MaintenanceFixture::new(true);
    let root = fixture.root.to_str().unwrap().to_string();

    let legacy_yes = fixture.run(&["clean", &root, "--yes"]);
    let legacy_dryrun = fixture.run(&["clean", &root, "--dryrun"]);
    let canonical_dry_run = fixture.run(&["clean", &root, "--dry-run"]);
    for output in [&legacy_yes, &legacy_dryrun, &canonical_dry_run] {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let yes: serde_json::Value = serde_json::from_slice(&legacy_yes.stdout).unwrap();
    let legacy: serde_json::Value = serde_json::from_slice(&legacy_dryrun.stdout).unwrap();
    let canonical: serde_json::Value = serde_json::from_slice(&canonical_dry_run.stdout).unwrap();

    assert_eq!(yes["mode"], "execute", "{yes}");
    assert_eq!(legacy["mode"], canonical["mode"], "{legacy} vs {canonical}");
    assert_eq!(legacy["mode"], "simulate", "{legacy}");
    for output in [&legacy_yes, &legacy_dryrun, &canonical_dry_run] {
        assert!(
            !String::from_utf8_lossy(&output.stderr).contains("deprecat"),
            "a hidden alias must not add chatter to an unattended run: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// C023 §6/§10: **every accepted simulation spelling reaches `Simulate` and
/// spawns zero `cargo clean` processes.**
///
/// The 0.2.0 defect was not "clap rejects the flag" — it accepted
/// `--dry-run clean ROOT`, the spelling Cargo itself passes, and the `Clean` arm
/// read only its own three flags. Dispatch fell through to `Execute`, a real
/// `cargo clean` ran, the run reported success, and it exited 0. The published
/// binary was proved to do exactly that: 65 KB of artifacts destroyed by a
/// command whose name said `--dry-run`.
///
/// So the missing premise in M012A was never "does clap accept this?" — it was
/// "does *every* accepted spelling reach the same execution mode?". Each case
/// below therefore asserts the mode label, the machine summary, **and** the
/// absence of a Cargo clean subprocess, on a fixture that would otherwise be
/// fully eligible to be cleaned. A mode-label assertion alone would pass if
/// dispatch were right and execution were not.
///
/// `--cargo-preview` is included because it is the one accepted combination
/// that means two different things at once. Simulation wins: it is the mode that
/// spawns no Cargo clean at all, and `--cargo-preview` is a request for
/// *Cargo's* dry run, which does spawn Cargo.
#[cfg(unix)]
#[test]
fn every_accepted_simulation_spelling_reaches_simulate_and_spawns_no_cargo_clean() {
    // (label, argv template). `{root}` is the fixture project root.
    let spellings: &[(&str, &[&str])] = &[
        ("bare --dry-run", &["--dry-run"]),
        (
            "root --dry-run before clean",
            &["--dry-run", "clean", "{root}"],
        ),
        (
            "root --dry-run after clean",
            &["clean", "--dry-run", "{root}"],
        ),
        (
            "legacy --dryrun before clean",
            &["--dryrun", "clean", "{root}"],
        ),
        (
            "legacy --dryrun after clean",
            &["clean", "--dryrun", "{root}"],
        ),
        (
            "root --dry-run combined with clean --cargo-preview",
            &["--dry-run", "clean", "--cargo-preview", "{root}"],
        ),
    ];

    for (label, template) in spellings {
        let fixture = MaintenanceFixture::new(true);
        let root = fixture.root.to_str().unwrap().to_string();
        let args: Vec<&str> = template
            .iter()
            .map(|arg| {
                if *arg == "{root}" {
                    root.as_str()
                } else {
                    *arg
                }
            })
            .collect();

        assert!(
            fixture.artifact().exists(),
            "premise for {label}: the artifact exists and the project is otherwise eligible"
        );
        let output = fixture.run(&args);
        assert!(
            output.status.success(),
            "{label} must be accepted: stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|e| panic!("{label} produced no machine envelope: {e}"));

        assert_eq!(json["operation"], "clean", "{label}: {json}");
        assert_eq!(
            json["mode"], "simulate",
            "{label} silently fell through to another execution mode: {json}"
        );
        assert_eq!(
            json["result"]["summary"]["simulated"], 1,
            "{label} simulated nothing: {json}"
        );
        assert_eq!(
            json["result"]["summary"]["cleaned"], 0,
            "{label} reports recovered bytes, which only a real clean produces: {json}"
        );
        // The discriminating assertions. The label can be right while the
        // execution is wrong; these cannot.
        assert_eq!(
            fixture.clean_calls(),
            0,
            "{label} spawned a real cargo clean"
        );
        assert!(
            fixture.artifact().exists(),
            "{label} removed a build artifact"
        );
        // Simulation still resolves: it is not a skip dressed up as one.
        assert!(
            common::cargo_calls(&fixture.log, "metadata") >= 1,
            "{label} never resolved the workspace, so it proved nothing"
        );
    }
}

/// The Cargo plugin entry point normalizes to the same argv, so the same
/// guarantee has to hold there — that is the spelling a user actually types.
///
/// This case is separate because it is the one whose premise can silently rot:
/// it is only meaningful if the staged binary is the external subcommand Cargo
/// resolves, which is asserted before the run rather than assumed.
#[cfg(unix)]
#[test]
fn the_cargo_plugin_simulation_spelling_also_spawns_no_cargo_clean() {
    let fixture = MaintenanceFixture::new(true);
    let root = fixture.root.to_str().unwrap().to_string();
    assert!(fixture.artifact().exists(), "premise: the artifact exists");

    let output = fixture.run_as_plugin(&["--dry-run", "clean", &root]);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["mode"], "simulate", "{json}");
    assert_eq!(fixture.clean_calls(), 0, "{json}");
    assert!(
        fixture.artifact().exists(),
        "simulation removed an artifact"
    );
}

/// The one combination that has no coherent public meaning is refused at parse
/// time rather than silently resolved.
///
/// `clean --dry-run --cargo-preview` asks for two mutually exclusive modes from
/// the same subcommand, and clap declares them conflicting. That refusal is the
/// contract: silently picking one would mean a user who asked for both gets
/// whichever the dispatch happened to prefer, with nothing on stdout to say so.
///
/// The asymmetry matters and is not accidental. The *same* two flags spelled
/// across the subcommand boundary (`--dry-run clean --cargo-preview ROOT`) are
/// accepted, because clap cannot make a root flag conflict with a subcommand's;
/// that case is resolved to simulation by `every_accepted_simulation_spelling…`
/// above. This test pins the half that must fail, so making `--dry-run` a
/// `global = true` flag — which would collide with `update --dry-run`'s own
/// argument id — cannot quietly widen what is accepted.
#[cfg(unix)]
#[test]
fn clean_rejects_simulate_and_cargo_preview_together_at_parse_time() {
    let fixture = MaintenanceFixture::new(true);
    let root = fixture.root.to_str().unwrap().to_string();

    let output = fixture.run(&["clean", "--dry-run", "--cargo-preview", &root]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a clap usage conflict exits 2: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        !output.status.success(),
        "two exclusive modes must not resolve to a successful run: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        fixture.clean_calls() == 0 && fixture.artifact().exists(),
        "a refused parse must not have spawned anything"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot be used with"),
        "the refusal must name the conflict instead of silently choosing a mode: {stderr}"
    );
}

/// C023 §6: the updater's own dry-run is a *different* flag with a *different*
/// argument id, which is why the root-level `--dry-run` was reconciled in one
/// explicit place rather than made `global = true`. Both spellings must reach
/// the same non-mutating updater path.
///
/// `update` is not asserted against the network here; this asserts the resolved
/// request, which is the part that silently regressed. A live updater rehearsal
/// is `plans/closure/distribution-release-update/m011c-status.md`'s subject.
#[test]
fn update_dry_run_reaches_the_same_non_mutating_path_from_either_spelling() {
    for args in [vec!["--dry-run", "update"], vec!["update", "--dry-run"]] {
        let argv: Vec<std::ffi::OsString> = std::iter::once("cargo-cleanme".to_string())
            .chain(args.iter().map(|a| a.to_string()))
            .map(std::ffi::OsString::from)
            .collect();
        let cli = cargo_cleanme::cli::Cli::try_parse_normalized_from(argv)
            .unwrap_or_else(|e| panic!("{args:?} must be accepted: {e}"));
        match cli.invocation() {
            cargo_cleanme::cli::Invocation::Update { dry_run } => assert!(
                dry_run,
                "{args:?} must resolve to a non-mutating updater request"
            ),
            other => panic!("{args:?} resolved to {other:?}, not an update"),
        }
    }
}

/// A relative root is folded against the invocation directory *lexically*.
///
/// The OS resolves `..` physically — through symlinks — while Cargo resolves a
/// manifest path lexically. The scan used the raw spelling, so a root that
/// crossed a symlink made the scan discover a manifest it could then not
/// resolve and report an empty inventory with exit 0, while the cleanup path
/// named a different directory entirely.
///
/// *Fails if:* two spellings of one operation disagree about the target
/// directory.
#[cfg(unix)]
#[test]
fn a_relative_root_names_the_same_directory_in_the_scan_and_the_cleanup_path() {
    let fixture = MaintenanceFixture::new(false);
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    // `base/x` is a real package, and `real/link` points at `base/place`, so
    // the *physical* resolution of `real/link/../x` is `base/x` — which
    // exists — while the lexical one is `real/x`, which does not. That is
    // the shape the two spellings disagreed about.
    let project = base.join("x");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("Cargo.toml"),
        b"[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(project.join("src/main.rs"), b"fn main() {}\n").unwrap();
    let place = base.join("place");
    fs::create_dir_all(&place).unwrap();
    let real = base.join("real");
    fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&place, real.join("link")).unwrap();

    let run = |args: &[&str]| {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            fixture.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
        ]);
        command.args(args);
        command
            .env("HOME", base)
            .env("PATH", path_with(&fixture.bin))
            .env("FIXTURE_ROOT", &project)
            .env("FIXTURE_TARGET", project.join("target"))
            .env("CARGO_LOG", &fixture.log)
            .env("CARGO_ARGS_LOG", &fixture.args_log)
            .current_dir(&real)
            .output()
            .unwrap()
    };

    // The lexical spelling of `link/../x` is `<real>/x`, which does not exist:
    // the OS would have resolved it physically to `<place>/x`.
    let scan = run(&["scan", "link/../x"]);
    let cleanup = run(&["--dry-run", "link/../x"]);
    assert_eq!(
        scan.status.code(),
        Some(2),
        "the scan path must refuse the root the cleanup path refuses: {scan:?}"
    );
    assert_eq!(
        cleanup.status.code(),
        Some(2),
        "the cleanup path must refuse the same root: {cleanup:?}"
    );
    // The tool names the root resolved as far as the filesystem allows: the
    // deepest existing ancestor is canonicalised and the rest is re-appended.
    // A temp root that is a symlink (macOS's `/var`) otherwise makes the two
    // spellings differ, and the case fails for that reason rather than for
    // the one it names.
    let lexical = base
        .canonicalize()
        .unwrap()
        .join("real")
        .join("x")
        .display()
        .to_string();
    let scan_err = String::from_utf8_lossy(&scan.stderr);
    let cleanup_err = String::from_utf8_lossy(&cleanup.stderr);
    assert!(
        scan_err.contains(&lexical),
        "the scan must name the lexical root: {scan_err}"
    );
    assert!(
        cleanup_err.contains(&lexical),
        "the cleanup path must name the same root: {cleanup_err}"
    );
}

/// A zero-result scan inside a bounded root: the platform-neutral counterpart
/// of `bare_cleanup_with_no_known_roots_is_a_successful_no_op`.
#[test]
fn json_scan_within_an_empty_root_is_a_successful_zero_result_report() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
            "scan",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["operation"], "scan");
    assert_eq!(json["scope"], "explicit");
    assert_eq!(json["result"]["groups"], serde_json::json!([]));
    assert_eq!(json["result"]["summary"]["group_count"], 0);
}

// ---------------------------------------------------------------------------
// M012B — bounded unattended log output.
//
// Platform scope: these substitute the POSIX Cargo stub from
// `common::write_fake_cargo`, for the same reason as the cases above.
// ---------------------------------------------------------------------------

/// Run the fixture with `--format log` instead of `json`.
#[cfg(unix)]
impl MaintenanceFixture {
    fn run_log(&self, args: &[&str]) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "log",
        ]);
        command.args(args);
        command
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.root)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            // M014: the bare invocation anchors its selection to the
            // working directory; this fixture root is the scenario's.
            .current_dir(&self.root)
            .output()
            .unwrap()
    }
}

/// Every rule the log contract states, asserted once so each case below only
/// has to state what is specific to it.
#[cfg(unix)]
fn assert_bounded_log_line(stdout: &[u8]) -> String {
    let text = String::from_utf8(stdout.to_vec()).expect("log output is ASCII");
    assert!(text.is_ascii(), "log output is ASCII by contract: {text:?}");
    assert!(
        text.len() <= cargo_cleanme::output::log::MAX_BYTES,
        "{} bytes exceeds the bound: {text:?}",
        text.len()
    );
    assert_eq!(
        text.matches('\n').count(),
        1,
        "exactly one terminating newline: {text:?}"
    );
    assert!(text.ends_with('\n'), "{text:?}");
    assert!(
        text.starts_with("cargo-cleanme op="),
        "the prefix identifies the tool: {text:?}"
    );
    assert!(
        !text.contains('\r') && !text.contains('\u{1b}'),
        "no progress or terminal control sequences: {text:?}"
    );
    for token in text.trim_end().split(' ') {
        assert!(
            !token.contains('"') && !token.contains('\t'),
            "no value needs quoting: {token:?}"
        );
        if let Some((key, _)) = token.split_once('=') {
            assert!(
                !key.is_empty() && key.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "keys are lowercase ascii identifiers: {token:?}"
            );
        }
    }
    text
}

/// M012B §4: exactly one bounded ASCII line on stdout, and nothing on stderr.
#[cfg(unix)]
#[test]
fn log_mode_routine_execute_is_one_bounded_line_and_a_silent_stderr() {
    let fixture = MaintenanceFixture::new(true);
    let output = fixture.run_log(&[]);
    assert!(
        output.status.success(),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let line = assert_bounded_log_line(&output.stdout);
    assert!(line.contains(" op=clean "), "{line}");
    assert!(line.contains(" status=ok "), "{line}");
    assert!(line.contains(" scope=explicit "), "{line}");
    assert!(line.contains(" mode=execute "), "{line}");
    assert!(line.contains(" cleaned=1 "), "{line}");
    assert!(
        line.contains(" reclaimed_bytes="),
        "an executed cleanup measured a decrease: {line}"
    );
    assert_eq!(
        fixture.clean_calls(),
        1,
        "log mode executes; the line is not a dry run in disguise"
    );
    assert!(
        output.stderr.is_empty(),
        "a successful run writes nothing to stderr in log mode: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// M012B §5: Simulate reports its mode and spawns no Cargo clean. Cargo preview
/// reports `preview` and claims no reclaimed bytes.
#[cfg(unix)]
#[test]
fn log_mode_distinguishes_simulate_from_cargo_preview() {
    let fixture = MaintenanceFixture::new(true);
    let simulate = fixture.run_log(&["--dry-run"]);
    assert!(simulate.status.success());
    let line = assert_bounded_log_line(&simulate.stdout);
    assert!(line.contains(" mode=simulate "), "{line}");
    assert!(
        !line.contains("reclaimed_bytes"),
        "a simulation recovers nothing and must not print a figure for it: {line}"
    );
    assert_eq!(fixture.clean_calls(), 0, "simulation spawns no Cargo clean");
    assert!(
        simulate.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&simulate.stderr)
    );

    let preview = fixture.run_log(&["clean", fixture.root.to_str().unwrap(), "--cargo-preview"]);
    assert!(preview.status.success());
    let line = assert_bounded_log_line(&preview.stdout);
    assert!(line.contains(" mode=preview "), "{line}");
    assert!(line.contains(" scope=explicit "), "{line}");
    assert!(
        !line.contains("reclaimed_bytes"),
        "Cargo preview removes nothing and must not print a figure for it: {line}"
    );
    assert_eq!(fixture.clean_calls(), 1, "Cargo preview does spawn Cargo");
    assert!(fixture.artifact().exists(), "and removes nothing");
}

/// M012B §5: a scope block is one line on stdout, a typed reason, exit 1.
#[cfg(unix)]
#[test]
fn log_mode_scope_block_is_one_line_with_a_typed_reason_and_exit_one() {
    let fixture = MaintenanceFixture::new(true);
    fs::write(fixture.root.join("Cargo.toml"), "not a manifest [\n").unwrap();
    let output = fixture.run_log(&[]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let line = assert_bounded_log_line(&output.stdout);
    assert!(line.contains(" status=blocked "), "{line}");
    assert!(line.contains(" reason=ownership_unproven "), "{line}");
    assert!(
        !line.contains("ownership could not be"),
        "prose must never reach a retained history line: {line}"
    );
    assert_eq!(fixture.clean_calls(), 0);
    assert!(
        output.stderr.is_empty(),
        "a blocked report is still a report, so stdout carries it and stderr stays quiet: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// M012B §5: one or more failed units are `status=failed` with exit 1.
#[cfg(unix)]
#[test]
fn log_mode_failed_cleanup_is_one_line_with_status_failed_and_exit_one() {
    let fixture = MaintenanceFixture::new(true);
    let mut command = common::cleanme_command();
    command.args([
        "--config",
        fixture.config.to_str().unwrap(),
        "--no-progress",
        "--format",
        "log",
    ]);
    let output = command
        .env("PATH", path_with(&fixture.bin))
        .env("FIXTURE_ROOT", &fixture.root)
        .env("FIXTURE_TARGET", &fixture.target)
        .env("CARGO_LOG", &fixture.log)
        .env("CARGO_ARGS_LOG", &fixture.args_log)
        .env("CARGO_FAIL_CLEAN", "1")
        // M014: anchor the bare invocation's selection to this scenario's
        // working directory.
        .current_dir(&fixture.root)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let line = assert_bounded_log_line(&output.stdout);
    assert!(line.contains(" status=failed "), "{line}");
    assert!(line.contains(" failed=1 "), "{line}");
    // Cargo's own stderr is captured, not forwarded: an unattended tail must not
    // inherit whatever a Cargo release decides to print.
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("failed to remove"),
        "Cargo stderr escaped onto stdout: {line}"
    );
}

/// M012B §5: a successful zero-result maintenance run is still `status=ok`.
#[cfg(unix)]
#[test]
fn log_mode_zero_result_maintenance_is_status_ok() {
    let fixture = MaintenanceFixture::new(false);
    let home = tempfile::tempdir().unwrap();
    let mut command = common::cleanme_command();
    command.args([
        "--config",
        fixture.config.to_str().unwrap(),
        "--no-progress",
        "--format",
        "log",
    ]);
    let output = command
        .env("HOME", home.path())
        .env("PATH", path_with(&fixture.bin))
        // ADR 009: the working directory joins the maintenance scope; the
        // empty home is the scenario's zero-result directory.
        .current_dir(home.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    let line = assert_bounded_log_line(&output.stdout);
    assert!(line.contains(" status=ok "), "{line}");
    assert!(line.contains(" scope=routine "), "{line}");
    assert!(line.contains(" cleaned=0 "), "{line}");
}

/// M012B §4/§5: a bounded scan summary carries the resolved scope.
#[cfg(unix)]
#[test]
fn log_mode_scan_reports_the_resolved_scope() {
    let fixture = MaintenanceFixture::new(false);
    let home = tempfile::tempdir().unwrap();
    let seeded = common::inactive_project(&home.path().join("projects"), "seeded");
    let cli_root = common::cleanme_command()
        .args([
            "--config",
            fixture.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "log",
            "scan",
            seeded.to_str().unwrap(),
        ])
        .env("PATH", path_with(&fixture.bin))
        .env("FIXTURE_ROOT", &seeded)
        .env("FIXTURE_TARGET", seeded.join("target"))
        .env("CARGO_LOG", &fixture.log)
        .env("CARGO_ARGS_LOG", &fixture.args_log)
        .output()
        .unwrap();
    let explicit = assert_bounded_log_line(&cli_root.stdout);
    assert!(explicit.contains(" op=scan "), "{explicit}");
    assert!(explicit.contains(" status=ok "), "{explicit}");
    assert!(explicit.contains(" scope=explicit "), "{explicit}");
    assert!(
        explicit.contains(" manifests=1 "),
        "the seeded project must actually be found, or the line proves nothing: {explicit}"
    );
}

/// M012B §6: `--stats` stays an explicit stderr override and does not touch the
/// one stdout line.
#[cfg(unix)]
#[test]
fn log_mode_stats_is_opt_in_stderr_and_leaves_the_single_line_alone() {
    let fixture = MaintenanceFixture::new(true);
    // Run --stats first, then put the artifact back, so the two runs see the
    // same project and their lines are comparable. Comparing a pre-clean run
    // against a post-clean one would prove nothing about --stats.
    let stats = common::cleanme_command()
        .args([
            "--config",
            fixture.config.to_str().unwrap(),
            "--no-progress",
            "--stats",
            "--format",
            "log",
        ])
        .env("PATH", path_with(&fixture.bin))
        .env("FIXTURE_ROOT", &fixture.root)
        .env("FIXTURE_TARGET", &fixture.target)
        .env("CARGO_LOG", &fixture.log)
        .env("CARGO_ARGS_LOG", &fixture.args_log)
        // M014: this inline run must anchor its selection the same way
        // `fixture.run_log` below does, or the two lines would differ for a
        // reason that has nothing to do with `--stats`.
        .current_dir(&fixture.root)
        .output()
        .unwrap();
    let stats_line = assert_bounded_log_line(&stats.stdout);
    fixture.restore_artifact();
    let plain = fixture.run_log(&[]);
    let line = assert_bounded_log_line(&plain.stdout);
    assert_eq!(
        stats_line.trim_end(),
        line.trim_end(),
        "the one stdout line is byte-identical with and without --stats"
    );
    assert!(
        String::from_utf8_lossy(&stats.stderr).contains("cleanup stats:"),
        "--stats remains an opt-in stderr override: {}",
        String::from_utf8_lossy(&stats.stderr)
    );
    assert!(
        plain.stderr.is_empty(),
        "and without it, stderr stays empty: {}",
        String::from_utf8_lossy(&plain.stderr)
    );
}

/// M012B §6: normal diagnostic fan-out is suppressed in log mode; the line's
/// `diagnostics=` count carries it instead.
///
/// The case is discriminating in two directions: the scan really does produce
/// diagnostics (the human path narrates them on stderr), and log mode still
/// writes nothing there.
#[cfg(unix)]
#[test]
fn log_mode_suppresses_normal_diagnostic_fan_out() {
    let fixture = MaintenanceFixture::new(true);
    // A manifest the stub refuses to parse becomes a scan diagnostic. Scans are
    // deliberately partial-result tolerant, so this is a diagnostic and not a
    // blocked scope — which is exactly the state the human path narrates.
    fs::write(fixture.root.join("Cargo.toml"), "not a manifest [\n").unwrap();

    let human = common::cleanme_command()
        .args([
            "--config",
            fixture.config.to_str().unwrap(),
            "--no-progress",
            "scan",
            fixture.root.to_str().unwrap(),
        ])
        .env("PATH", path_with(&fixture.bin))
        .env("FIXTURE_ROOT", &fixture.root)
        .env("FIXTURE_TARGET", &fixture.target)
        .env("CARGO_LOG", &fixture.log)
        .env("CARGO_ARGS_LOG", &fixture.args_log)
        .output()
        .unwrap();
    assert!(
        human.status.success(),
        "a scan with an unresolvable manifest is a partial result, not a failure: {}",
        String::from_utf8_lossy(&human.stderr)
    );
    let human_stderr = String::from_utf8_lossy(&human.stderr);
    assert!(
        human_stderr.contains("filesystem diagnostics"),
        "premise: the human path does fan diagnostics out to stderr, got {human_stderr:?}"
    );

    let log = common::cleanme_command()
        .args([
            "--config",
            fixture.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "log",
            "scan",
            fixture.root.to_str().unwrap(),
        ])
        .env("PATH", path_with(&fixture.bin))
        .env("FIXTURE_ROOT", &fixture.root)
        .env("FIXTURE_TARGET", &fixture.target)
        .env("CARGO_LOG", &fixture.log)
        .env("CARGO_ARGS_LOG", &fixture.args_log)
        .output()
        .unwrap();
    assert!(log.status.success());
    let line = assert_bounded_log_line(&log.stdout);
    assert!(
        line.trim_end()
            .split(' ')
            .any(|token| token == "diagnostics=1"),
        "the count replaces the fan-out: {line}"
    );
    assert!(
        log.stderr.is_empty(),
        "log mode must not fan diagnostics out to stderr: {}",
        String::from_utf8_lossy(&log.stderr)
    );
}

/// M012B §6: a pre-report fatal error is exactly one bounded stderr line and no
/// stdout at all.
#[cfg(unix)]
#[test]
fn log_mode_fatal_error_is_one_bounded_stderr_line_and_no_stdout() {
    let fixture = MaintenanceFixture::new(true);
    let bad = fixture.temp.path().join("broken.toml");
    fs::write(&bad, "this is = not [ valid toml\n").unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            bad.to_str().unwrap(),
            "--no-progress",
            "--format",
            "log",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output.stdout.is_empty(),
        "no report exists, so no summary line: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let text = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        text.trim_end().lines().count(),
        1,
        "exactly one stderr line: {text:?}"
    );
    assert!(
        text.len() <= cargo_cleanme::output::log::MAX_BYTES,
        "{text:?}"
    );
    assert!(
        text.contains("op=clean") && text.contains("status=error") && text.contains("reason="),
        "{text:?}"
    );
    assert!(
        !text.contains("toml") && !text.contains(bad.to_str().unwrap()),
        "the bounded line carries a typed code, not the config path or its parse error: {text:?}"
    );
}

/// M012B §8: JSON and human are unchanged by the existence of log mode.
#[cfg(unix)]
#[test]
fn json_and_human_output_are_unchanged_by_log_mode() {
    let json_fixture = MaintenanceFixture::new(true);
    let json = json_fixture.run(&[]);
    let parsed: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(parsed["operation"], "clean");
    assert_eq!(parsed["mode"], "execute");
    assert_eq!(parsed["scope"], "explicit");
    assert!(parsed["result"]["units"].is_array());

    let log = json_fixture.run_log(&[]);
    let line = assert_bounded_log_line(&log.stdout);
    // Same operation, scope, and mode from the same run — the two renderers
    // project one report, they do not each decide what happened.
    assert!(line.contains(" op=clean "), "{line}");
    assert!(line.contains(" scope=explicit "), "{line}");
    assert!(line.contains(" mode=execute "), "{line}");

    let human = common::cleanme_command()
        .args([
            "--config",
            json_fixture.config.to_str().unwrap(),
            "--no-progress",
            "--verbose",
        ])
        .env("PATH", path_with(&json_fixture.bin))
        .env("FIXTURE_ROOT", &json_fixture.root)
        .env("FIXTURE_TARGET", &json_fixture.target)
        .env("CARGO_LOG", &json_fixture.log)
        .env("CARGO_ARGS_LOG", &json_fixture.args_log)
        .output()
        .unwrap();
    assert!(
        human.status.success(),
        "{}",
        String::from_utf8_lossy(&human.stderr)
    );
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(
        text.contains("combined roots ") && text.contains("cleanup:"),
        "human output keeps its own shape: {text:?}"
    );
}

/// M012B §4: an invalid format value is still a usage error, so log is not a
/// silently-accepted typo.
#[test]
fn log_is_an_explicit_value_and_invalid_formats_still_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "jsonl",
            "scan",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

/// The one-document-per-invocation invariant, which `clean --full` can break.
///
/// This regression was introduced by M012A, which deleted the scan report's
/// `emit_output` guard and therefore let the internal Full reconciliation write
/// its report ahead of the cleanup report — two JSON documents on one stream.
/// It was found by reading `architecture/13-orchestration.md`, not by a test,
/// because no case ran `clean --full`.
///
/// The test below cannot run `clean --full` either: that is a full filesystem
/// walk, and this suite keeps every case bounded. What it *does* prove is the
/// property that made the bug possible — that a scan's report is emitted exactly
/// once — and it asserts the guard exists in the source, which is the only
/// mechanism available from outside the process. That is weaker than an
/// end-to-end case and is recorded as such.
///
/// The manual rehearsal that covers the path this case cannot is a live
/// `clean --full` run on a non-root host, recorded with its exit code and its
/// traversal diagnostics. The 2026-10-21 run is in ADR 008's acceptance
/// record: exit `2`, empty stdout, and 128 permission-denied traversal errors
/// under `/`. The blocker on turning that into a bounded case is named in the
/// C036 corrective's D7 row: the Full reconciliation walks the platform root,
/// and there is no override of it.
#[test]
fn scan_emits_exactly_one_json_document() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
            "scan",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        output.stdout.iter().filter(|b| **b == b'\n').count(),
        1,
        "one newline-terminated document"
    );
    serde_json::from_slice::<serde_json::Value>(&output.stdout)
        .expect("stdout parses as exactly one JSON document, not a concatenation");

    // The guard that keeps `clean --full` from emitting two documents in a row.
    // If this fails, a case can run `clean --full` cheaply again.
    let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"))
        .expect("main.rs is readable from the integration test's working directory");
    assert!(
        source.contains("enum EmitReport"),
        "the internal-scan report guard was removed; see architecture/13-orchestration.md §4"
    );

    // `--full` cleans persisted learned roots and must not run a platform
    // reconciliation as a side effect (that would emit a second document, or
    // hide a walk behind EmitReport::No). The Full branch loads learned state
    // instead.
    let branch = source
        .find("CleanupScope::Full =>")
        .expect("the Full cleanup branch exists");
    let window = &source[branch..branch + source[branch..].len().min(200)];
    assert!(
        window.contains("resolve_full_from_learned"),
        "the Full cleanup must load learned roots rather than re-scan the machine: {window}"
    );
    assert!(
        !window.contains("run_scan("),
        "the Full cleanup must not call run_scan: {window}"
    );
}

// ---------------------------------------------------------------- update JSON

/// The executable file name Cargo itself would record for this package.
///
/// `.crates.toml` records real executable file names, so the Windows entry
/// carries `.exe` and the POSIX entries do not. Spelling it for the wrong
/// platform does not produce a refusal -- it produces "Cargo does not claim
/// this file", which is the opposite conclusion, so a test that hard-coded one
/// spelling would silently stop testing anything on the other two lanes.
fn cargo_recorded_binary_name() -> &'static str {
    if cfg!(windows) {
        "cargo-cleanme.exe"
    } else {
        "cargo-cleanme"
    }
}

/// Write the built binary to `destination` so that it can be executed
/// immediately, on every host.
///
/// `fs::copy` is deliberately not used. On Linux it goes through
/// `copy_file_range`, and executing the destination straight afterwards can
/// fail with `ETXTBSY` ("Text file busy") because the inode is still open for
/// writing. That is not hypothetical: the `msrv` job of CI run 37408907268 hit
/// it here, on a runner whose `/tmp` is overlayfs, while the same test was green
/// on all three OS lanes and on twelve consecutive local runs. A plain
/// read-then-write has no such window, and `sync_all` makes "these bytes are on
/// disk" an enforced premise rather than an assumption.
///
/// The exec bit is set explicitly instead of inherited, so the staged file is
/// runnable whether or not the source mode survived the copy.
fn stage_runnable_binary(destination: &std::path::Path) {
    let bytes =
        fs::read(env!("CARGO_BIN_EXE_cargo-cleanme")).expect("the built binary is readable");
    fs::write(destination, &bytes).expect("stage the built binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(destination).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(destination, permissions).unwrap();
    }
    // The flush is the point of the reopen, and the *mode* of the reopen is
    // what decides whether it closes the window or widens it.
    //
    // `execve` consults the inode's write count, and `close()` does not
    // synchronously clear it: the `struct file` is released through
    // `fput` -> `__fput` -> `file_release` -> `atomic_dec(&inode->i_writecount)`,
    // which can run *after* the `close()` syscall returns. An `O_WRONLY`
    // open-and-close placed immediately before an `execve` of the same file is
    // therefore the canonical way to hit `ETXTBSY`, and the window widens
    // under CPU contention because the release work is not scheduled promptly.
    // Measured on this host, 8 threads x 120 staging-and-exec cycles under 12
    // competing CPU-bound processes: the `O_WRONLY` reopen failed 479 times
    // out of 960, the read-only reopen failed 0 times out of 960.
    //
    // `fsync()` on an `O_RDONLY` descriptor is accepted by Linux, macOS and
    // the BSDs. POSIX permits an implementation to refuse it, and none of
    // these do.
    #[cfg(unix)]
    {
        std::fs::File::open(destination)
            .expect("the staged binary reopens for flush")
            .sync_all()
            .expect("the staged binary is flushed before it is executed");
    }
    #[cfg(windows)]
    {
        // `FlushFileBuffers` has no read-only equivalent: it requires write
        // access, and fails with `PermissionDenied` on a read-only handle. The
        // window this leaves is not the same one — `CreateProcess` on a file
        // with an open write handle fails with a sharing violation, and
        // Windows has no `ETXTBSY` — but the write-mode reopen is the only
        // way to flush there.
        std::fs::OpenOptions::new()
            .write(true)
            .open(destination)
            .expect("the staged binary reopens for flush")
            .sync_all()
            .expect("the staged binary is flushed before it is executed");
    }
}

/// A staged copy of the built binary inside a directory shaped like
/// `cargo install --root DIR`, with Cargo's own record file beside it.
///
/// The copy matters: provenance is classified from the *running executable's*
/// location, so the refusal can only be produced by a binary that genuinely
/// sits under a Cargo root. The record is the verbatim `v1` schema cargo
/// 1.99.0 writes, and the version is deliberately **older** than the crate
/// version so that the refusal is about ownership and not about being current.
fn cargo_managed_installation(dir: &std::path::Path) -> std::path::PathBuf {
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let staged = bin.join(cargo_recorded_binary_name());
    stage_runnable_binary(&staged);
    fs::write(
        dir.join(".crates.toml"),
        format!(
            "[v1]\n\"cargo-cleanme 0.1.6 \
             (registry+https://github.com/rust-lang/crates.io-index)\" = [\"{}\"]\n",
            cargo_recorded_binary_name()
        ),
    )
    .unwrap();
    staged
}

/// A JSON update failure must not look like a successful update.
///
/// This drives the real binary, not the library seam, and it is deliberately
/// hermetic: a mutating update over forbidden provenance refuses *before* it
/// asks the registry anything (C018's ordering fix), so this exercises the
/// refusal path with no network and no published-release state. That is what
/// makes the "no document" assertion meaningful -- a run that reached the
/// registry could fail for an unrelated reason and prove nothing about the
/// failure shape.
#[test]
fn json_update_refusal_emits_no_document_and_exits_non_zero() {
    let dir = tempfile::tempdir().unwrap();
    let staged = cargo_managed_installation(dir.path());

    let output = Command::new(&staged)
        .args(["--format", "json", "update"])
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(2),
        "a forbidden-provenance update is a usage-shaped refusal; stdout was {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        !output.status.success(),
        "a forbidden-provenance update must fail; stdout was {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        output.stdout.is_empty(),
        "a failed update printed {} bytes on stdout: {:?}",
        output.stdout.len(),
        String::from_utf8_lossy(&output.stdout)
    );
    // Belt and braces: even if a future change emitted something, it must not
    // be parseable as the success document this plan pins.
    assert!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).is_err(),
        "a failure must never emit a success-shaped JSON document"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cargo install"),
        "the refusal must name the manager command; stderr was {stderr:?}"
    );
}

/// The success stream must reach stdout through the seam the contract tests
/// drive.
///
/// A hermetic *successful* update is not representable: every success path
/// resolves the version authority from crates.io and then replaces bytes, so a
/// test would either depend on published release state or need a
/// production-only network hook. Rather than invent one, this pins the link
/// that is otherwise unproven -- that the JSON branch of `run_update` prints
/// exactly the library stream and nothing else -- which is what turns the
/// library's one-document/one-newline guarantee into a statement about this
/// process's stdout.
#[test]
fn the_json_update_branch_prints_only_the_tested_seam() {
    let raw = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"))
        .expect("main.rs is readable from the integration test's working directory");
    // Normalize before slicing. A Windows checkout has CRLF, so a `\n}\n`
    // search finds nothing there and this case fails with "run_update is a
    // top-level function" on a function that is top-level on every platform.
    // That is the C012 shape: the lane that reports the failure is not the
    // lane whose environment the subject was written for. This exact
    // assumption was the first thing the Windows lane caught in C022's own
    // work, one release after it caught the C021 analogue.
    let source = raw.replace("\r\n", "\n");
    let start = source.find("fn run_update(").expect("run_update exists");
    let body = &source[start..];
    let end = body
        .find("\n}\n")
        .expect("run_update is a top-level function");
    let body = &body[..end];

    assert_eq!(
        body.matches("write_stdout(").count(),
        1,
        "the JSON branch must have exactly one write_stdout call; a second \
         one is a second fragment on a stream a JSON consumer parses. \
         (`write_stdout(` cannot match the `stdout_line(` calls used here.)"
    );
    assert!(
        body.contains("update_json_stream"),
        "the JSON branch must print output::update_json_stream, the seam the update \
         JSON contract tests exercise; see plans/implementation/\
         distribution-release-update/c022-pre-release-machine-contract-hardening.md §5"
    );
}

// ---------------------------------------------------------------------------
// C028 — stale learned-root availability and cleanup-scope corrective.
//
// Platform scope: every case substitutes the POSIX Cargo stub from
// `common::write_fake_cargo` and overrides `$HOME`/`$XDG_STATE_HOME`, which the
// Windows profile/known-folder APIs ignore; the Windows lane covers the
// equivalent strict-explicit-root path through the existing invalid-root
// cases. Symlink and permission cases are Unix-gated at the call site for the
// same reason `write_fake_cargo` documents.
// ---------------------------------------------------------------------------

/// A Routine-scope fixture with isolated learned state: `$HOME` holds a seed
/// sibling project and `$XDG_STATE_HOME` (Linux) or the macOS application
/// data directory holds a caller-written `discovery-state.json`.
///
/// The state path is computed, not hardcoded, and every case below asserts the
/// omission/blocked evidence that only appears when the binary read that
/// exact file — so a wrong path fails the test instead of passing silently.
#[cfg(unix)]
struct StaleLearnedFixture {
    _temp: tempfile::TempDir,
    home: PathBuf,
    sibling: PathBuf,
    target: PathBuf,
    config: PathBuf,
    log: PathBuf,
    args_log: PathBuf,
    bin: PathBuf,
    state_home: PathBuf,
}

#[cfg(unix)]
impl StaleLearnedFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        // "Developer" is a seed name with no case-variant among the seed
        // names, so exactly one seed candidate exists even on
        // case-insensitive macOS runners (a "Projects" dir would also match
        // the "projects" seed there and admit a duplicate root).
        let projects = home.join("Developer");
        std::fs::create_dir_all(&projects).unwrap();
        let sibling = common::inactive_project(&projects, "sibling");
        let target = sibling.join("target");
        let bin = temp.path().join("bin");
        common::write_fake_cargo(&bin, temp.path());
        let config = temp.path().join("config.toml");
        fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
        Self {
            log: temp.path().join("cargo.log"),
            args_log: temp.path().join("cargo-args.log"),
            state_home: temp.path().join("state-home"),
            _temp: temp,
            home,
            sibling,
            target,
            config,
            bin,
        }
    }

    fn state_file(&self) -> PathBuf {
        // Mirrors `discovery_state::state_path` for the overridden
        // environment: XDG state home on Linux, the application data
        // directory under the overridden `$HOME` on macOS.
        #[cfg(target_os = "macos")]
        {
            self.home
                .join("Library/Application Support/cargo-cleanme/discovery-state.json")
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.state_home.join("cargo-cleanme/discovery-state.json")
        }
    }

    fn write_state(&self, learned: &[PathBuf]) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let roots: Vec<serde_json::Value> = learned
            .iter()
            .map(|p| serde_json::json!({"path": p, "last_project_seen_at": now}))
            .collect();
        let state = serde_json::json!({"schema_version": 2, "last_full_at": now, "projects": [], "learned_roots": roots});
        let path = self.state_file();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string(&state).unwrap()).unwrap();
    }

    /// A learned root that was present when learned and deleted before the
    /// run: the reported Codex-worktree lifecycle in miniature.
    fn write_deleted_learned_root(&self) -> PathBuf {
        let stale = self._temp.path().join("deleted-worktree");
        std::fs::create_dir(&stale).unwrap();
        self.write_state(std::slice::from_ref(&stale));
        std::fs::remove_dir(&stale).unwrap();
        assert!(!stale.exists());
        stale
    }

    fn write_deleted_learned_roots(&self, count: usize) -> Vec<PathBuf> {
        let stale: Vec<PathBuf> = (0..count)
            .map(|index| self._temp.path().join(format!("deleted-worktree-{index}")))
            .collect();
        for path in &stale {
            std::fs::create_dir(path).unwrap();
        }
        self.write_state(&stale);
        for path in &stale {
            std::fs::remove_dir(path).unwrap();
            assert!(!path.exists());
        }
        stale
    }

    fn run(&self, args: &[&str]) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
        ]);
        command.args(args);
        command
            .env("HOME", &self.home)
            .env("XDG_STATE_HOME", &self.state_home)
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.sibling)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            // M014: the bare invocation anchors its selection to the
            // working directory; this fixture root is the scenario's.
            .current_dir(&self.home)
            .output()
            .unwrap()
    }

    fn run_log(&self, args: &[&str]) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "log",
        ]);
        command.args(args);
        command
            .env("HOME", &self.home)
            .env("XDG_STATE_HOME", &self.state_home)
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.sibling)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            // M014: the bare invocation anchors its selection to the
            // working directory; this fixture root is the scenario's.
            .current_dir(&self.home)
            .output()
            .unwrap()
    }

    /// The same argv with one manifest substring refused by the stub's
    /// selective-refusal knob. Used for poison that must genuinely fail
    /// resolution (the stub otherwise answers every query from
    /// `FIXTURE_ROOT`, which would absorb the poison instead of refusing
    /// it — the stub-is-not-the-tool defect in a new costume).
    fn run_with_refused(&self, args: &[&str], needle: &str) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
        ]);
        command.args(args);
        command
            .env("HOME", &self.home)
            .env("XDG_STATE_HOME", &self.state_home)
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.sibling)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            .env("CARGO_FAIL_LOCATE_FOR", needle)
            // M014: the bare invocation anchors its selection to the
            // working directory; this fixture root is the scenario's.
            .current_dir(&self.home)
            .output()
            .unwrap()
    }

    /// The same argv through Cargo's external-subcommand entry point, with the
    /// premise asserted the C012 way: the staged binary must provably be the
    /// one Cargo resolves.
    fn run_as_plugin(&self, args: &[&str]) -> std::process::Output {
        let staged = self
            .bin
            .join(format!("cargo-cleanme{}", std::env::consts::EXE_SUFFIX));
        stage_runnable_binary(&staged);
        let path = path_with(&self.bin);
        assert_staged_is_resolved(&path, &staged);

        let real_cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let mut command = Command::new("cargo");
        command.args(["cleanme", "--config"]);
        command.arg(&self.config);
        command.args(["--no-progress", "--format", "json"]);
        command.args(args);
        command
            .env("PATH", &path)
            .env("HOME", &self.home)
            .env("XDG_STATE_HOME", &self.state_home)
            .env("CARGO_REAL", real_cargo)
            .env_remove("CARGO_MANIFEST_DIR")
            .env_remove("CARGO_MANIFEST_PATH")
            .env_remove("CARGO_PKG_NAME")
            .env("FIXTURE_ROOT", &self.sibling)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            // M014: the bare invocation anchors its selection to the
            // working directory; this fixture root is the scenario's.
            .current_dir(&self.home)
            .output()
            .unwrap()
    }

    fn clean_calls(&self) -> usize {
        common::cargo_calls(&self.log, "clean")
    }

    fn cargo_calls(&self, subcommand: &str) -> usize {
        common::cargo_calls(&self.log, subcommand)
    }

    fn artifact(&self) -> PathBuf {
        self.target.join("artifact.bin")
    }
}

/// C028 premise-negative control and primary regression: a directory that was
/// legitimately learned while present and removed before the next bare
/// Execute/Simulate must not abort the run, and the surviving sibling still
/// receives the same decision simulation and execution agree on.
///
/// Against the unfixed baseline this exact run exits 2 with
/// `invalid scan root <stale>: No such file or directory (os error 2)` and
/// cleans nothing; the assertions below (exit 0, `cleaned == 1`, one Cargo
/// clean, artifact gone) distinguish the absence-path defect from any other
/// error.
#[cfg(unix)]
#[test]
fn stale_learned_root_is_omitted_and_bare_routine_execute_cleans_the_sibling() {
    for via_plugin in [false, true] {
        let fixture = StaleLearnedFixture::new();
        let stale = fixture.write_deleted_learned_root();
        assert!(fixture.artifact().exists(), "premise: artifact exists");

        let output = if via_plugin {
            fixture.run_as_plugin(&[])
        } else {
            fixture.run(&[])
        };
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "via_plugin={via_plugin}: a stale learned root must not abort Routine cleanup:\nstdout: {}\nstderr: {stderr}",
            String::from_utf8_lossy(&output.stdout),
        );
        assert!(
            !stderr.contains("invalid scan root"),
            "via_plugin={via_plugin}: the baseline fatal must be gone: {stderr}"
        );
        assert!(
            stderr.contains("omitting 1 unavailable learned root(s)"),
            "via_plugin={via_plugin}: the omission must be reported truthfully: {stderr}"
        );
        // Exactly one JSON envelope on stdout.
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["operation"], "clean");
        assert_eq!(json["scope"], "routine", "{json}");
        assert_eq!(json["mode"], "execute", "{json}");
        assert_eq!(json["result"]["summary"]["cleaned"], 1, "{json}");
        // The effective universe is the surviving seed tree, not the stale
        // path and not an empty set.
        let selected = json["result"]["selected_roots"].as_array().unwrap();
        assert!(
            !selected.is_empty(),
            "the surviving root must be traversed: {json}"
        );
        assert!(
            !selected
                .iter()
                .any(|r| r.as_str().unwrap() == stale.to_str().unwrap()),
            "the stale root must not be traversed: {json}"
        );
        assert_eq!(fixture.clean_calls(), 1, "via_plugin={via_plugin}: {json}");
        assert!(
            !fixture.artifact().exists(),
            "via_plugin={via_plugin}: execute must clean the sibling"
        );
    }
}

/// The Simulate/Execute parity half: the same stale-root run under `--dry-run`
/// reaches the same universe with zero Cargo clean spawns of any kind.
#[cfg(unix)]
#[test]
fn stale_learned_root_simulate_agrees_with_execute_and_spawns_no_cargo_clean() {
    let fixture = StaleLearnedFixture::new();
    fixture.write_deleted_learned_root();

    let output = fixture.run(&["--dry-run"]);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["operation"], "clean");
    assert_eq!(json["scope"], "routine", "{json}");
    assert_eq!(json["mode"], "simulate", "{json}");
    assert_eq!(json["result"]["summary"]["simulated"], 1, "{json}");
    assert_eq!(json["result"]["summary"]["cleaned"], 0, "{json}");
    assert_eq!(
        fixture.clean_calls(),
        0,
        "simulation must invoke no cargo clean of any kind"
    );
    assert!(
        fixture.artifact().exists(),
        "simulation must not remove anything"
    );
    assert!(fixture.cargo_calls("metadata") >= 1, "{json}");
}

#[cfg(unix)]
#[test]
fn repeated_routine_runs_bound_stale_root_noise_without_mutating_state() {
    let fixture = StaleLearnedFixture::new();
    let stale = fixture.write_deleted_learned_roots(100);
    let state_path = fixture.state_file();
    let state_before = fs::read(&state_path).unwrap();

    for run_number in 1..=2 {
        let output = fixture.run(&["--dry-run"]);
        assert!(
            output.status.success(),
            "run {run_number}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("omitting 100 unavailable learned root(s)"),
            "run {run_number}: expected a bounded summary for all stale hints: {stderr}"
        );
        assert!(
            stderr.lines().count() <= 2,
            "run {run_number}: stale paths must not fan out into one line each: {stderr}"
        );
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["result"]["summary"]["simulated"], 1, "{json}");
        assert!(
            stale.iter().all(|path| !json["result"]["selected_roots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|root| root.as_str() == path.to_str())),
            "omitted hints must remain outside the selected universe: {json}"
        );
        assert_eq!(fixture.clean_calls(), 0, "simulation must spawn no clean");
        assert_eq!(fs::read(&state_path).unwrap(), state_before);
    }
}

/// Explicit roots stay authoritative: a missing configured `scan.root` and a
/// missing explicit `clean ROOT` are fatal usage errors with zero Cargo clean
/// spawns, even alongside available seed/learned paths.
#[cfg(unix)]
#[test]
fn missing_explicit_roots_stay_fatal_with_zero_cargo_clean_spawns() {
    // Configured scan.root, missing.
    let fixture = StaleLearnedFixture::new();
    let missing = fixture._temp.path().join("missing-explicit-root");
    let body = format!(
        "[scan]\nrecency_seconds = 300\nroot = {}\n",
        toml::Value::String(missing.to_str().unwrap().replace('\\', "\\\\"))
    );
    fs::write(&fixture.config, body).unwrap();
    let output = fixture.run(&[]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a missing configured root is a usage error: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fixture.clean_calls(), 0);
    assert!(fixture.artifact().exists());

    // Explicit CLI root, missing.
    let fixture = StaleLearnedFixture::new();
    let missing = fixture._temp.path().join("missing-cli-root");
    let output = fixture.run(&["clean", missing.to_str().unwrap()]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a missing explicit CLI root is a usage error: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fixture.clean_calls(), 0);
    assert!(fixture.artifact().exists());
}

/// All automatic roots safely missing is a successful, truthfully empty no-op:
/// exit 0 with zero Cargo clean/preview spawns — never a fatal error and
/// never a claim that zero roots were traversed silently.
#[cfg(unix)]
#[test]
fn all_automatic_roots_missing_is_a_successful_empty_no_op() {
    let fixture = StaleLearnedFixture::new();
    // Remove the seed tree so nothing automatic remains but the stale root.
    std::fs::remove_dir_all(fixture.home.join("Developer")).unwrap();
    fixture.write_deleted_learned_root();

    let output = fixture.run(&["--dry-run"]);
    assert!(
        output.status.success(),
        "an empty automatic scope is not an error:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["operation"], "clean", "{json}");
    assert_eq!(json["scope"], "routine", "{json}");
    assert_eq!(json["result"]["units"], serde_json::json!([]), "{json}");
    assert_eq!(fixture.clean_calls(), 0);
    assert_eq!(fixture.cargo_calls("metadata"), 0);
}

/// A regular file where an automatic root was is positive non-directory
/// evidence: omit it like absence. A symlink (even to a directory) is never
/// followed and never treated as positive absence: block with exit 1 and zero
/// spawns of any kind.
#[cfg(unix)]
#[test]
fn automatic_file_root_is_omitted_and_symlink_root_blocks_without_traversal() {
    // Regular file: omitted, sibling still cleaned.
    let fixture = StaleLearnedFixture::new();
    let file = fixture._temp.path().join("file-instead-of-dir");
    fs::write(&file, b"not a directory").unwrap();
    fixture.write_state(&[file]);
    let output = fixture.run(&[]);
    assert!(
        output.status.success(),
        "a file-typed automatic root must be omitted:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["summary"]["cleaned"], 1, "{json}");
    assert_eq!(fixture.clean_calls(), 1);

    // Symlink to a directory: blocked, nothing traversed, nothing spawned —
    // not even workspace resolution. This is the `is_dir`-follows-symlinks
    // trap: `Path::is_dir` says true, the walker would never descend.
    let fixture = StaleLearnedFixture::new();
    let target = fixture._temp.path().join("link-target");
    std::fs::create_dir(&target).unwrap();
    let link = fixture._temp.path().join("symlinked-root");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(link.is_dir(), "premise: is_dir follows the symlink");
    fixture.write_state(std::slice::from_ref(&link));
    let output = fixture.run(&["--dry-run"]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "a symlinked automatic root must block, not omit:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["scope_blocked"], true, "{json}");
    // The block names the root that caused it and why: a count alone tells
    // the operator that something is wrong but not what, and these roots are
    // the only thing they can act on.
    let reason = json["result"]["scope_reason"].as_str().unwrap_or_default();
    assert!(
        reason.contains(&link.display().to_string()),
        "the block must name the offending root: {reason}"
    );
    assert!(
        reason.contains("symlink"),
        "the block must name the reason: {reason}"
    );
    assert_eq!(fixture.clean_calls(), 0);
    assert_eq!(
        fixture.cargo_calls("metadata"),
        0,
        "a blocked scope resolves nothing"
    );

    // Broken symlink: the same block, never positive absence.
    let fixture = StaleLearnedFixture::new();
    let broken = fixture._temp.path().join("broken-root");
    std::os::unix::fs::symlink(fixture._temp.path().join("nowhere"), &broken).unwrap();
    fixture.write_state(&[broken]);
    let output = fixture.run(&["--dry-run"]);
    assert_eq!(output.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["scope_blocked"], true, "{json}");
    assert_eq!(fixture.clean_calls(), 0);
}

/// M017 flagship at the CLI surface: poison in an admitted learned root
/// outside the working-directory anchor must not block cleaning the
/// anchored scope. The anchor is the fixture home (the run's cwd); the
/// poisoned root is a separate existing directory, so it is admitted to
/// the scope but outside the selection. Fails pre-change as a whole-scope
/// block (exit 1, zero cleaned) — the codified defect.
#[cfg(unix)]
#[test]
fn out_of_anchor_poison_does_not_block_bare_routine_cleanup() {
    let fixture = StaleLearnedFixture::new();
    assert!(fixture.artifact().exists(), "premise: artifact exists");
    let poison = fixture._temp.path().join("poisoned-elsewhere");
    std::fs::create_dir(&poison).unwrap();
    std::fs::write(
        poison.join("Cargo.toml"),
        "this is not valid cargo manifest [\n",
    )
    .unwrap();
    fixture.write_state(std::slice::from_ref(&poison));
    let output = fixture.run_with_refused(&[], "poisoned-elsewhere");
    assert!(
        output.status.success(),
        "out-of-anchor poison must not block: stdout: {} stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["summary"]["cleaned"], 1, "{json}");
    assert_eq!(json["result"]["scope_blocked"], false, "{json}");
    assert_eq!(fixture.clean_calls(), 1, "{json}");
    assert!(
        !fixture.artifact().exists(),
        "the anchored scope was cleaned: {json}"
    );
    let diagnostics = json["result"]["summary"]["diagnostics"].as_u64().unwrap();
    assert!(
        diagnostics >= 1,
        "the poison is counted in the machine summary (paths are visible via `scan`, whose diagnostics array carries them): {json}"
    );
}

/// An unreadable automatic root is indeterminate coverage, not absence: block
/// with exit 1 and zero spawns. Skipped with the premise stated when the
/// process can still read through the mode bits (e.g. running as root), where
/// the fixture could not produce the indeterminate state it claims.
#[cfg(unix)]
#[test]
fn unreadable_automatic_root_blocks_instead_of_omitting() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = StaleLearnedFixture::new();
    let locked = fixture._temp.path().join("locked-root");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(
        locked.read_dir().is_err(),
        "premise: effective test identity must not read mode-000 root"
    );
    fixture.write_state(&[locked]);
    let output = fixture.run(&["--dry-run"]);
    std::fs::set_permissions(
        fixture._temp.path().join("locked-root"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "an unreadable automatic root must block:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["scope_blocked"], true, "{json}");
    assert_eq!(fixture.clean_calls(), 0);
}

/// A traversal diagnostic still blocks cleanup, but read-only Cargo metadata
/// resolution must be reflected in the report rather than represented as zero.
#[cfg(unix)]
#[test]
fn incomplete_discovery_reports_actual_resolution_counts_and_spawns_no_clean() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = StaleLearnedFixture::new();
    let inaccessible = fixture.home.join("Developer/inaccessible");
    fs::create_dir(&inaccessible).unwrap();
    fs::set_permissions(&inaccessible, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(
        fs::read_dir(&inaccessible).is_err(),
        "premise: child is unreadable"
    );

    let output = fixture.run(&["--dry-run"]);
    fs::set_permissions(&inaccessible, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(output.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["result"]["scope_blocked"], true, "{json}");
    assert_eq!(json["result"]["discovered_manifests"], 1, "{json}");
    assert_eq!(json["result"]["resolved_workspaces"], 1, "{json}");
    assert_eq!(json["result"]["units_considered"], 1, "{json}");
    assert!(
        fixture.cargo_calls("metadata") > 0,
        "Cargo metadata was attempted"
    );
    assert_eq!(
        fixture.clean_calls(),
        0,
        "incomplete discovery blocks every clean"
    );
}

/// Log mode tells the truth without leaking paths: the stale-root omission
/// stays one bounded ASCII line with exit 0, and the symlink block reports
/// `status=blocked` with exit 1.
#[cfg(unix)]
#[test]
fn stale_and_blocked_automatic_roots_keep_the_bounded_log_contract() {
    let fixture = StaleLearnedFixture::new();
    let stale = fixture.write_deleted_learned_root();
    let output = fixture.run_log(&["--dry-run"]);
    assert!(output.status.success());
    let line = assert_bounded_log_line(&output.stdout);
    assert!(line.contains(" op=clean "), "{line}");
    assert!(line.contains(" scope=routine "), "{line}");
    assert!(
        !line.contains(stale.to_str().unwrap()),
        "no paths in log: {line}"
    );

    let fixture = StaleLearnedFixture::new();
    let target = fixture._temp.path().join("log-link-target");
    std::fs::create_dir(&target).unwrap();
    let link = fixture._temp.path().join("log-link-root");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    fixture.write_state(std::slice::from_ref(&link));
    let output = fixture.run_log(&["--dry-run"]);
    assert_eq!(output.status.code(), Some(1));
    let line = assert_bounded_log_line(&output.stdout);
    assert!(line.contains(" status=blocked "), "{line}");
    assert!(
        !line.contains(link.to_str().unwrap()),
        "no paths in log: {line}"
    );
}

/// M-9: `--format json config …` must not emit non-JSON on stdout.
///
/// `config path`/`show` are a raw path and TOML text with no `EnvelopeV1`, so
/// emitting them under `--format json` breaks the one-JSON-document automation
/// contract. The command rejects the combination loudly (exit 2) instead.
#[test]
fn json_format_config_is_rejected_not_emitted_as_non_json() {
    for subcommand in ["path", "show"] {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        let output = common::cleanme_command()
            .args(["--config", config.to_str().unwrap(), "--no-progress"])
            .args(["--format", "json", "config", subcommand])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "--format json config {subcommand} must exit 2: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("does not support --format json"),
            "the rejection must name the unsupported combination: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            serde_json::from_slice::<serde_json::Value>(&output.stdout).is_err(),
            "no JSON document on stdout for a rejected combination: {:?}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

/// A run that found nothing and did nothing has one true sentence, and it is
/// not a failure.
///
/// Before this, the same scope produced a scope census and a summary of
/// zeroes: "combined roots … / combined scope: … 0 CleanupUnit(s) … / cleanup:
/// 0 cleaned, 0 skipped, 0 failed; pre-clean estimate 0.00 B …". The operator
/// had to read four lines to learn one fact.
///
/// The machine contract is deliberately unchanged: the same run in JSON form is
/// still exactly one envelope, still naming the scope it considered, and still
/// saying what it did. Only the human surface is shortened.
#[test]
fn a_cleanup_with_nothing_to_report_says_nothing_to_clean_and_exits_zero() {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let output = common::cleanme_command()
        .args(["clean", dir.path().to_str().unwrap()])
        .env("HOME", home.path())
        .env("XDG_STATE_HOME", home.path().join("state"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "an empty scope is a completed run, not a failure:\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(
        stdout.trim(),
        "Nothing to clean.",
        "the operator gets one plain line, not a scope census: {stdout}"
    );
    assert!(
        stderr.is_empty(),
        "a plain negative result is not a diagnostic: {stderr}"
    );

    // The machine contract is untouched by the shorter human surface.
    let json_output = common::cleanme_command()
        .args(["clean", "--format", "json", dir.path().to_str().unwrap()])
        .env("HOME", home.path())
        .env("XDG_STATE_HOME", home.path().join("state"))
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&json_output.stdout).unwrap();
    assert_eq!(json["operation"], "clean", "{json}");
    assert_eq!(json["scope"], "explicit", "{json}");
    assert_eq!(json["result"]["summary"]["cleaned"], 0, "{json}");
    assert_eq!(
        json["result"]["units"].as_array().unwrap().len(),
        0,
        "{json}"
    );
    assert_eq!(
        json["result"]["selected_roots"].as_array().unwrap().len(),
        1,
        "the machine contract still names the scope it considered: {json}"
    );
}

// ---------------------------------------------------------------------------
// C040 — ADR 009: the working directory joins the maintenance scope.
//
// Platform scope: every case below substitutes the POSIX Cargo stub from
// `common::write_fake_cargo`, which is deliberately Unix-only, and every case
// isolates `$HOME` so the Routine seed scope is empty unless a case says
// otherwise. The Windows lane covers the equivalent strict explicit-root path
// through the existing invalid-root cases.
// ---------------------------------------------------------------------------

/// A maintenance scope whose only route to a project is the working directory.
///
/// `$HOME` holds none of the Routine seed names and the learned state is
/// empty, so the project under the sandbox is reachable *only* through the
/// working directory. That is the shape the previous implementation could not
/// see at all: the working directory was a filter over a universe that did
/// not contain it, so the run proved nothing and reported a zero result.
#[cfg(unix)]
struct WorkingDirectoryScopeFixture {
    home: PathBuf,
    state_home: PathBuf,
    sandbox: PathBuf,
    project: PathBuf,
    target: PathBuf,
    config: PathBuf,
    log: PathBuf,
    args_log: PathBuf,
    bin: PathBuf,
    /// The temporary directory's owner. Never read — it is held so the
    /// directory outlives the fixture and is removed with it.
    _temp: tempfile::TempDir,
    /// The canonical spelling of the temporary directory.
    ///
    /// Workspace resolution canonicalizes every path it reports, and the
    /// temporary directory sits under a symlinked prefix on macOS (`/var` →
    /// `/private/var`). A fixture built on the raw spelling therefore asserts
    /// against a path production never produces. This is the same correction
    /// `tests/end_to_end.rs` makes, for the same reason.
    case: PathBuf,
}

#[cfg(unix)]
impl WorkingDirectoryScopeFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let place = temp.path().to_path_buf();
        Self::build(temp, place)
    }

    /// Build the fixture with its directory at `place`, spelled *as given*.
    ///
    /// The fixture canonicalizes `place`, because production canonicalizes
    /// every path it reports and a fixture built on a symlinked spelling
    /// would assert against a path production never produces. This is the
    /// macOS `/var` → `/private/var` trap, and it is the correction
    /// `tests/end_to_end.rs` makes for the same reason.
    fn build(temp: tempfile::TempDir, place: PathBuf) -> Self {
        std::fs::create_dir_all(&place).unwrap();
        let case = std::fs::canonicalize(&place).unwrap();
        let home = case.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let state_home = case.join("state-home");
        // The sandbox is neither a seed name nor a learned root.
        let sandbox = case.join("sandbox");
        std::fs::create_dir_all(&sandbox).unwrap();
        let project = common::inactive_project(&sandbox, "project");
        let target = project.join("target");
        let bin = case.join("bin");
        common::write_fake_cargo(&bin, &case);
        let config = case.join("config.toml");
        fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
        Self {
            log: case.join("cargo.log"),
            args_log: case.join("cargo-args.log"),
            _temp: temp,
            home,
            state_home,
            sandbox,
            project,
            target,
            config,
            bin,
            case,
        }
    }

    /// The learned-state file, computed rather than hardcoded, for the
    /// platform's own convention.
    fn state_file(&self) -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            self.home
                .join("Library/Application Support/cargo-cleanme/discovery-state.json")
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.state_home.join("cargo-cleanme/discovery-state.json")
        }
    }

    /// Write a learned root, so the Routine scope has one to keep.
    fn write_learned_root(&self, path: &std::path::Path) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let state = serde_json::json!({
            "schema_version": 2,
            "last_full_at": now,
            "projects": [],
            "learned_roots": [{"path": path, "last_project_seen_at": now}],
        });
        let file = self.state_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, serde_json::to_string(&state).unwrap()).unwrap();
    }

    /// A maintenance run from `cwd`, against the fixture's one project.
    fn run_from(&self, cwd: &std::path::Path, args: &[&str]) -> std::process::Output {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            self.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
            "--dry-run",
        ]);
        command.args(args);
        command
            .env("HOME", &self.home)
            .env("XDG_STATE_HOME", &self.state_home)
            .env("PATH", path_with(&self.bin))
            .env("FIXTURE_ROOT", &self.project)
            .env("FIXTURE_TARGET", &self.target)
            .env("CARGO_LOG", &self.log)
            .env("CARGO_ARGS_LOG", &self.args_log)
            .current_dir(cwd)
            .output()
            .unwrap()
    }
}

/// D13: `scan.ignore` reaches automatic cleanup discovery (the candidate
/// listing and the engine), while an explicit `ROOT` and a configured
/// `scan.root` keep their documented bypass.
#[cfg(unix)]
#[test]
fn cleanup_applies_scan_ignore_to_routine_but_bypasses_it_for_explicit_scopes() {
    let fixture = WorkingDirectoryScopeFixture::new();
    let write_config = |name: &str, extra: &str| {
        let config = fixture.case.join(name);
        fs::write(&config, format!("[scan]\nrecency_seconds = 300\n{extra}")).unwrap();
        config
    };
    let quoted = |path: &std::path::Path| {
        toml::Value::String(path.to_str().unwrap().to_string()).to_string()
    };
    let ignore = format!("ignore = [{}]\n", quoted(&fixture.project));
    let ignored_config = write_config("config-ignore.toml", &ignore);
    let rooted_config = write_config(
        "config-root-ignore.toml",
        &format!("root = {}\n{ignore}", quoted(&fixture.sandbox)),
    );
    let run = |config: &std::path::Path, cwd: &std::path::Path, args: &[&str]| {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
            "--dry-run",
        ]);
        command.args(args);
        command
            .env("HOME", &fixture.home)
            .env("XDG_STATE_HOME", &fixture.state_home)
            .env("PATH", path_with(&fixture.bin))
            .env("FIXTURE_ROOT", &fixture.project)
            .env("FIXTURE_TARGET", &fixture.target)
            .env("CARGO_LOG", &fixture.log)
            .env("CARGO_ARGS_LOG", &fixture.args_log)
            .current_dir(cwd)
            .output()
            .unwrap()
    };
    let simulated = |output: &std::process::Output| -> serde_json::Value {
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };

    // Premise: without `scan.ignore` the bare routine run finds the project.
    let control = simulated(&run(&fixture.config, &fixture.sandbox, &[]));
    assert_eq!(control["scope"], "routine", "{control}");
    assert_eq!(
        control["result"]["summary"]["simulated"], 1,
        "premise: the routine scope otherwise sees the project: {control}"
    );

    // Active filters: the ignored project is pruned from routine discovery.
    let routine = simulated(&run(&ignored_config, &fixture.sandbox, &[]));
    assert_eq!(routine["scope"], "routine", "{routine}");
    assert_eq!(
        routine["result"]["summary"]["simulated"], 0,
        "scan.ignore must reach the bare routine cleanup: {routine}"
    );
    assert!(
        routine["result"]["units"].as_array().unwrap().is_empty(),
        "no unit for the ignored project: {routine}"
    );

    // Explicit ROOT bypasses the filters.
    let explicit = simulated(&run(
        &ignored_config,
        &fixture.sandbox,
        &[fixture.sandbox.to_str().unwrap()],
    ));
    assert_eq!(explicit["scope"], "explicit", "{explicit}");
    assert_eq!(
        explicit["result"]["summary"]["simulated"], 1,
        "an explicit ROOT bypasses scan.ignore: {explicit}"
    );

    // Configured scan.root bypasses the filters too.
    let configured = simulated(&run(&rooted_config, &fixture.sandbox, &[]));
    assert_eq!(configured["scope"], "explicit", "{configured}");
    assert_eq!(
        configured["result"]["summary"]["simulated"], 1,
        "a configured scan.root bypasses scan.ignore: {configured}"
    );
}

/// ADR 009: a maintenance run from a directory outside the Routine scope
/// cleans the project underneath it.
///
/// The premise is asserted first — the project is under no seed name and the
/// learned state is empty — so a green run cannot be explained by the scope
/// having found it another way. Before ADR 009 this run proved nothing: the
/// working directory was a filter over a universe that did not contain it.
#[cfg(unix)]
#[test]
fn a_maintenance_run_from_a_directory_outside_the_known_roots_cleans_the_project_underneath_it() {
    let fixture = WorkingDirectoryScopeFixture::new();
    assert!(
        !fixture.project.starts_with(&fixture.home),
        "the project must be outside the home, or the seed scope could have found it: {:?}",
        fixture.project
    );
    assert!(
        !fixture.state_file().exists(),
        "the learned state must be empty, or a learned root could have found it"
    );

    let output = fixture.run_from(&fixture.sandbox, &[]);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["operation"], "clean", "{json}");
    assert_eq!(
        json["scope"], "routine",
        "the machine contract's scope label is unchanged: {json}"
    );
    assert_eq!(
        json["result"]["summary"]["simulated"], 1,
        "the project under the working directory must be simulated: {json}"
    );
    assert_eq!(
        json["result"]["units"][0]["workspace_root"],
        fixture.project.to_str().unwrap(),
        "{json}"
    );
    assert_eq!(
        json["result"]["units"][0]["outcome"], "simulated",
        "a dry run simulates and never cleans: {json}"
    );
}

/// ADR 009: the maintenance scope *adds* the working directory to the routine
/// roots. It never replaces them.
///
/// This is the invariant the whole change rests on. A scope that narrowed to
/// the working directory would hide the out-of-scope claimants of a shared
/// target and promote `shared` bytes to `private` — the only class that
/// authorizes deletion (ADR 006). The assertion is a superset, so a
/// substitution fails it.
#[cfg(unix)]
#[test]
fn the_maintenance_scope_adds_the_working_directory_to_the_routine_roots() {
    let fixture = WorkingDirectoryScopeFixture::new();
    // A seed root: "Developer" is a seed name with no case-variant among the
    // seed names, so exactly one seed candidate exists even on
    // case-insensitive macOS runners.
    let developer = fixture.home.join("Developer");
    std::fs::create_dir_all(&developer).unwrap();
    let _seeded = common::inactive_project(&developer, "seeded");
    // A learned root.
    let learned = fixture.home.join("learned");
    std::fs::create_dir_all(&learned).unwrap();
    common::inactive_project(&learned, "learned-project");
    fixture.write_learned_root(&learned);

    let output = fixture.run_from(&fixture.sandbox, &[]);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let roots: Vec<String> = json["result"]["selected_roots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap().to_string())
        .collect();

    assert!(
        roots.contains(&developer.to_str().unwrap().to_string()),
        "the seed root must survive: {roots:?}"
    );
    assert!(
        roots.contains(&learned.to_str().unwrap().to_string()),
        "the learned root must survive: {roots:?}"
    );
    assert!(
        roots.contains(&fixture.sandbox.to_str().unwrap().to_string()),
        "the working directory must be added: {roots:?}"
    );
}

/// ADR 009: standing in a member directory still cleans the enclosing
/// workspace.
///
/// A member directory's manifest sits *above* the member, so a root at the
/// member cannot discover it. The enclosing workspace is what makes this
/// work, and it is the reason the scope asks Cargo which workspace owns the
/// operator's directory.
#[cfg(unix)]
#[test]
fn standing_in_a_member_directory_still_cleans_the_enclosing_workspace() {
    let fixture = WorkingDirectoryScopeFixture::new();
    let member = fixture.project.join("src");
    assert!(
        member.is_dir(),
        "the fixture must have a member directory: {member:?}"
    );

    let output = fixture.run_from(&member, &[]);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["result"]["summary"]["simulated"], 1,
        "the enclosing workspace must be found from inside a member: {json}"
    );
    assert_eq!(
        json["result"]["units"][0]["workspace_root"],
        fixture.project.to_str().unwrap(),
        "{json}"
    );
}

/// ADR 009: the working directory is exempt from the maintainability rule.
///
/// `~/.codex/worktrees` is a known-transient origin the tool refuses to
/// choose as an automatic root. An operator standing in it has chosen it, and
/// `clean ROOT` already permits the same subtree. The same path as an
/// *automatic* root is still refused — the exemption is the provenance, not
/// the path.
#[cfg(unix)]
#[test]
fn the_working_directory_is_exempt_from_the_maintainability_rule() {
    let fixture = WorkingDirectoryScopeFixture::new();
    // The forbidden origin, under the fixture's own home, and a learned root
    // that names it: the tool's own choice, which the rule refuses.
    let agent = fixture.home.join(".codex/worktrees/agent");
    std::fs::create_dir_all(&agent).unwrap();
    let project = common::inactive_project(&agent, "project");
    let target = project.join("target");
    fixture.write_learned_root(&agent);

    // A directory that is not an ancestor of the forbidden origin, so the
    // working directory cannot reach it.
    let elsewhere = fixture.case.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();

    let run = |cwd: &std::path::Path| {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            fixture.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
            "--dry-run",
        ]);
        let output = command
            .env("HOME", &fixture.home)
            .env("XDG_STATE_HOME", &fixture.state_home)
            .env("PATH", path_with(&fixture.bin))
            .env("FIXTURE_ROOT", &project)
            .env("FIXTURE_TARGET", &target)
            .env("CARGO_LOG", &fixture.log)
            .env("CARGO_ARGS_LOG", &fixture.args_log)
            .current_dir(cwd)
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };

    // The tool's own choice: the learned root at a transient origin is
    // refused. This is what makes the case discriminating rather than a
    // tautology.
    let automatic = run(&elsewhere);
    assert_eq!(
        automatic["result"]["summary"]["simulated"], 0,
        "the automatic scope must still refuse the forbidden origin: {automatic}"
    );

    // Standing in it is the operator's choice, so it is in scope.
    let operator = run(&agent);
    assert_eq!(
        operator["result"]["summary"]["simulated"], 1,
        "the operator's own directory must be in scope: {operator}"
    );
}

/// ADR 009: `clean ROOT` keeps its own scope and does not gain the working
/// directory.
///
/// An explicit root is already bounded by its own selection. ADR 009 changes
/// the maintenance spelling and nothing else.
#[cfg(unix)]
#[test]
fn an_explicit_root_keeps_its_own_scope() {
    let fixture = WorkingDirectoryScopeFixture::new();
    let output = fixture.run_from(
        &fixture.sandbox,
        &["clean", fixture.project.to_str().unwrap()],
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["scope"], "explicit",
        "an explicit root keeps its own label: {json}"
    );
    let roots: Vec<String> = json["result"]["selected_roots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        roots,
        vec![fixture.project.to_str().unwrap().to_string()],
        "an explicit root is the whole scope: {roots:?}"
    );
}

/// ADR 009: the reported path is the canonical one, even when the fixture
/// lives behind a symlinked prefix.
///
/// macOS puts the temporary directory under a symlinked prefix (`/var` →
/// `/private/var`) and production canonicalizes every path it reports. A
/// fixture built on the raw spelling asserts against a path production never
/// produces, and the test fails on macOS only — which is exactly where it
/// would be least welcome, and least likely to be investigated.
///
/// This reproduces the condition on every platform by building the fixture
/// under a symlinked prefix of its own, so the defect cannot return
/// unnoticed on the lane that cannot be checked locally.
#[cfg(unix)]
#[test]
fn the_reported_path_is_canonical_even_behind_a_symlinked_prefix() {
    let temp = tempfile::tempdir().unwrap();
    let real = temp.path().join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = temp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let symlinked_case = link.join("case");
    let fixture = WorkingDirectoryScopeFixture::build(temp, symlinked_case.clone());

    // The premise: the fixture really is canonicalising through a symlink.
    // Without this, the assertion below would pass for the wrong reason.
    assert_ne!(
        fixture.case.to_str().unwrap(),
        symlinked_case.to_str().unwrap(),
        "the fixture must have canonicalized through the symlinked prefix: {:?} vs {:?}",
        fixture.case,
        symlinked_case
    );

    let output = fixture.run_from(&fixture.sandbox, &[]);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["result"]["units"][0]["workspace_root"],
        fixture.project.to_str().unwrap(),
        "the reported path is the canonical one: {json}"
    );
}

/// ADR 009: the working directory does not widen a Routine scope that
/// already reaches it.
///
/// The bounded machine-wide sweep must stay bounded. Adding the home
/// directory to a scope whose seed roots are under it would widen the sweep
/// from "the known roots" to "everything under the operator's directory" —
/// which drags in the origins the maintainability rule excludes, and whose
/// unresolvable manifests sit inside the ADR 007 proof boundary and block
/// the run. Measured on the operator's machine, that widening turned a
/// six-second bounded sweep into a sixty-five-second sweep of 264,183
/// directories that ended blocked on 1,357 unresolvable manifests.
#[cfg(unix)]
#[test]
fn a_working_directory_that_already_contains_a_routine_root_does_not_widen_the_scope() {
    let fixture = WorkingDirectoryScopeFixture::new();
    // A seed root under the home: "Developer" is a seed name with no
    // case-variant among the seed names, so exactly one seed candidate
    // exists even on case-insensitive macOS runners.
    let developer = fixture.home.join("Developer");
    std::fs::create_dir_all(&developer).unwrap();
    common::inactive_project(&developer, "seeded");
    // A second project under the home, outside every seed name.
    let elsewhere = fixture.home.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    common::inactive_project(&elsewhere, "other");

    // The working directory contains the seed root.
    let output = fixture.run_from(&fixture.home, &[]);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let roots: Vec<String> = json["result"]["selected_roots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap().to_string())
        .collect();
    assert!(
        !roots.contains(&fixture.home.to_str().unwrap().to_string()),
        "the working directory must not widen a scope the routine roots already reach: {roots:?}"
    );
    assert!(
        roots.contains(&developer.to_str().unwrap().to_string()),
        "the seed root must survive: {roots:?}"
    );
    assert_eq!(
        json["result"]["discovered_manifests"], 1,
        "only the seed root's project may be discovered: {json}"
    );
}

/// M020: `--verbose` changes the *human* surface and nothing else.
///
/// The JSON document and the log line are the versioned machine contract;
/// a rendering flag must not move a byte in either. *Fails if:* a rendering
/// option leaks into the projection, or the flag is not parsed at all.
#[cfg(unix)]
#[test]
fn the_machine_contract_is_identical_with_and_without_verbose() {
    let fixture = MaintenanceFixture::new(false);
    let root = fixture.root.to_str().unwrap();

    for format in ["json", "log"] {
        // `--dry-run` keeps the two runs on the *same* filesystem state: an
        // executing run would clean the artifact, and the second run would
        // then measure different bytes — a difference caused by the fixture,
        // not by the flag.
        let quiet = fixture.run_with_format(&["--dry-run", "clean", root], format);
        let verbose = fixture.run_with_format(&["--verbose", "--dry-run", "clean", root], format);
        assert_eq!(
            quiet.status.code(),
            verbose.status.code(),
            "{format}: the exit code must not depend on --verbose"
        );
        assert_eq!(
            String::from_utf8_lossy(&quiet.stdout),
            String::from_utf8_lossy(&verbose.stdout),
            "{format}: the machine contract must not depend on --verbose"
        );
    }
}

/// M020: a bounded cleanup names its directories relative to the scope root.
///
/// *Fails if:* the relative spelling never happens, or the absolute path
/// leaks into the human surface.
#[cfg(unix)]
#[test]
fn a_bounded_cleanup_names_its_directories_relative_to_the_scope_root() {
    let fixture = MaintenanceFixture::new(false);
    let output = fixture.run_human(&["clean", fixture.root.to_str().unwrap()]);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("target"),
        "the cleaned directory is named relative to the scope root: {text}"
    );
    assert!(
        !text.contains(fixture.root.to_str().unwrap()),
        "the absolute scope root leaked into the human surface: {text}"
    );
    assert!(
        text.contains("reclaimed"),
        "the tally states the space saved: {text}"
    );
}

/// M020: the quiet surface is quiet — one line per cleaned directory, one
/// tally, and no per-unit detail for the workspaces that were skipped.
///
/// *Fails if:* the quiet surface re-admits the detail rows, or the tally is
/// missing.
#[cfg(unix)]
#[test]
fn the_quiet_human_surface_is_a_row_per_cleaned_directory_and_one_tally() {
    let fixture = MaintenanceFixture::new(false);
    let output = fixture.run_human(&["clean", fixture.root.to_str().unwrap()]);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    // One row for the cleaned directory, plus the tally.
    assert!(
        lines.len() <= 2,
        "the quiet surface is a row per cleaned directory and a tally: {text}"
    );
    assert!(
        !text.contains("combined scope:"),
        "the scope census is the verbose surface's: {text}"
    );
    assert!(
        !text.contains("observed decrease"),
        "the per-unit detail is the verbose surface's: {text}"
    );
}

// ---------------------------------------------------------------------------
// M019 — the root is the cleanup front door.
//
// The spelling moved; the intent did not. These cases pin the *refusals* the
// move introduced: a cleanup flag handed to a read-only or local-only
// subcommand is a usage error, never a silently discarded flag.
//
// Platform scope: none of these cases reaches the filesystem. The refusal
// happens while argv is resolved, before any traversal, any Cargo spawn, or
// any configuration file is created, so the cases are platform-neutral.
// ---------------------------------------------------------------------------

/// M019 test 4: the same override given at both levels is a usage error, and
/// nothing is cleaned.
///
/// *Fails if:* one of the two values is silently preferred — the discarded-flag
/// failure mode ADR 008 §3 exists to prevent.
#[test]
fn a_duplicate_override_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    for args in [
        vec!["--older-than", "3600", "clean", "--older-than", "60"],
        vec![
            "--min-reclaimable-bytes",
            "10",
            "clean",
            "--min-reclaimable-bytes",
            "20",
        ],
        vec!["--include", "/a/*", "clean", "--include", "/b/*"],
        vec!["--full", "clean", "--full"],
        vec!["--cargo-preview", "clean", "--cargo-preview"],
    ] {
        let output = common::cleanme_command()
            .args([
                "--config",
                config.to_str().unwrap(),
                "--no-progress",
                "--format",
                "json",
            ])
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?} must be a usage error:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stdout.is_empty(),
            "{args:?} must not emit a document: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

/// A cross-level resolver conflict is reachable even though clap accepts
/// each flag level separately. Log mode must keep its one bounded line and
/// name the reachable `usage` operation with the config reason code.
#[test]
fn a_resolver_usage_error_in_log_mode_reports_the_usage_operation() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "log",
            "--full",
            "clean",
            "--known",
        ])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(2),
        "a resolver usage error exits 2:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty(), "no document is emitted");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "cargo-cleanme op=usage status=error reason=config\n",
        "log mode must emit the bounded usage line"
    );
}

/// M019 test 5: a scope selector handed to a read-only or local-only
/// subcommand is a usage error.
///
/// *Fails if:* the flag is accepted and discarded — the C034 "worst failure
/// mode" shape, where the operator believes a machine-wide reconciliation was
/// gated and it was not.
#[test]
fn a_scope_selector_on_a_read_only_subcommand_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    for args in [
        vec!["--full", "scan"],
        vec!["--full", "config", "path"],
        vec!["--full", "update"],
    ] {
        let output = common::cleanme_command()
            .args([
                "--config",
                config.to_str().unwrap(),
                "--no-progress",
                "--format",
                "json",
            ])
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?} must be a usage error:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stdout.is_empty(),
            "{args:?} must not emit a document: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        if args.contains(&"config") {
            assert!(
                stderr.contains("`config path`, `config show`, or `config edit`"),
                "{args:?}: the config remedy must name an action: {stderr}"
            );
            assert!(
                !stderr.contains("run `config` on its own"),
                "{args:?}: bare `config` is itself a usage error: {stderr}"
            );
        }
    }
}

/// M019 test 6: a policy override handed to a non-cleanup subcommand is a
/// usage error.
///
/// *Fails if:* the override is ignored, as `--dry-run` is on `scan` — a
/// `--profile` selects a Cargo target and means nothing to `scan` or `update`.
#[test]
fn a_policy_override_on_a_read_only_subcommand_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    for args in [
        vec!["--profile", "release", "scan"],
        vec!["--older-than", "60", "scan"],
        vec!["--package", "fixture", "update"],
        vec!["--exclude", "/a/*", "config", "show"],
    ] {
        let output = common::cleanme_command()
            .args([
                "--config",
                config.to_str().unwrap(),
                "--no-progress",
                "--format",
                "json",
            ])
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?} must be a usage error:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stdout.is_empty(),
            "{args:?} must not emit a document: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

// ---------------------------------------------------------------------------
// C059 D1/D9 — broken-pipe resilience and fatal-line sanitization.
// ---------------------------------------------------------------------------

#[cfg(unix)]
fn closed_peer_stdio() -> std::process::Stdio {
    use std::os::fd::OwnedFd;
    let (ours, peer) = std::os::unix::net::UnixStream::pair().unwrap();
    // Close the read side before the child starts, so every write to this end
    // deterministically reports BrokenPipe (the Rust runtime ignores SIGPIPE).
    drop(peer);
    std::process::Stdio::from(OwnedFd::from(ours))
}

/// D1: a pipe consumer that stops reading closes stdout's read side. A success
/// path must still exit with its computed code instead of panicking (exit 101).
#[cfg(unix)]
#[test]
fn a_closed_stdout_pipe_keeps_the_success_exit_code() {
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let output = common::cleanme_command()
        .args(["--config", config.to_str().unwrap(), "config", "path"])
        .stdout(closed_peer_stdio())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "a closed stdout pipe must not turn success into a panic:\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("panicked") && !stderr.contains("Broken pipe"),
        "no panic may reach stderr: {stderr}"
    );
}

/// D1: an exit-1 report written to a closed pipe still exits 1 without a
/// panic. The blocked-scope report is a real stdout-producing exit-1 path.
#[cfg(unix)]
#[test]
fn a_closed_stdout_pipe_keeps_the_exit_one_report_code() {
    use std::process::Stdio;
    let fixture = StaleLearnedFixture::new();
    let target = fixture._temp.path().join("closed-pipe-target");
    fs::create_dir(&target).unwrap();
    let link = fixture._temp.path().join("closed-pipe-link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    fixture.write_state(std::slice::from_ref(&link));
    let output = common::cleanme_command()
        .args([
            "--config",
            fixture.config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
            "--dry-run",
        ])
        .env("HOME", &fixture.home)
        .env("XDG_STATE_HOME", &fixture.state_home)
        .env("PATH", path_with(&fixture.bin))
        .env("FIXTURE_ROOT", &fixture.sibling)
        .env("FIXTURE_TARGET", &fixture.target)
        .env("CARGO_LOG", &fixture.log)
        .env("CARGO_ARGS_LOG", &fixture.args_log)
        .current_dir(&fixture.home)
        .stdout(closed_peer_stdio())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "the blocked report's exit code must survive a closed stdout pipe:\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("panicked") && !stderr.contains("Broken pipe"),
        "no panic may reach stderr: {stderr}"
    );
}

/// D1: a fatal error with stderr's consumer gone exits 2 silently, not 101.
#[cfg(unix)]
#[test]
fn a_closed_stderr_pipe_keeps_the_fatal_exit_code() {
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = [not a number\n").unwrap();
    for format in ["human", "log"] {
        let output = common::cleanme_command()
            .args([
                "--config",
                config.to_str().unwrap(),
                "--format",
                format,
                "config",
                "show",
            ])
            .stdout(Stdio::piped())
            .stderr(closed_peer_stdio())
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "format={format}: a fatal error must exit 2 even with stderr closed:\nstdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

/// D9: the fatal human line escapes parser newlines, so multiline TOML
/// diagnostics stay one line and exit 2.
#[test]
fn fatal_human_error_keeps_multiline_toml_on_one_line() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = [not a number\n").unwrap();
    let output = common::cleanme_command()
        .args(["--config", config.to_str().unwrap(), "config", "show"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("cargo-cleanme: configuration error:"),
        "unexpected fatal text: {stderr:?}"
    );
    assert_eq!(
        stderr.matches('\n').count(),
        1,
        "the fatal line must be exactly one line: {stderr:?}"
    );
    assert!(
        stderr.contains("\\u{a}"),
        "parser newlines must be visibly escaped: {stderr:?}"
    );
}

/// C064 D5: `config path` prints the complete escaped path, not a 200-char prefix.
#[test]
fn config_path_prints_a_long_path_without_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let mut long = dir.path().to_path_buf();
    // Four 44-character segments exceed the 200-character display bound while
    // the actual path stays below Windows' 260-character legacy limit.
    for i in 0..4 {
        long = long.join(format!("{}-{i}", "segment".repeat(6)));
    }
    fs::create_dir_all(&long).unwrap();
    let config = long.join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let expected = config.to_str().unwrap();
    assert!(expected.chars().count() > 200, "premise: {expected}");
    let output = common::cleanme_command()
        .args(["--config", expected, "config", "path"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        expected,
        "config path must name the complete file"
    );
}

/// D9: a newline-bearing config path is escaped, including bidi controls.
#[cfg(unix)]
#[test]
fn fatal_human_error_escapes_newlines_in_the_config_path() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("bad\nconfig-\u{202e}.toml");
    fs::write(&config, "[scan]\nrecency_seconds = [not a number\n").unwrap();
    let output = common::cleanme_command()
        .args(["--config", config.to_str().unwrap(), "config", "show"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.matches('\n').count(),
        1,
        "the fatal line must be exactly one line: {stderr:?}"
    );
    assert!(
        stderr.contains("\\u{a}"),
        "the path's newline must be escaped: {stderr:?}"
    );
    assert!(
        !stderr.contains('\u{202e}') && stderr.contains("\\u{202e}"),
        "the path's bidi control must be escaped: {stderr:?}"
    );
}

/// D7: Cargo failure cause excerpts are dynamic text; human stderr escapes
/// control/bidi characters in both grouped-cause branches, and log mode stays
/// code-only.
#[cfg(unix)]
#[test]
fn cargo_failure_causes_escape_control_characters() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    for name in ["alpha", "beta"] {
        fs::create_dir_all(root.join(name).join("src")).unwrap();
        fs::write(
            root.join(name).join("Cargo.toml"),
            format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n"),
        )
        .unwrap();
        fs::write(root.join(name).join("src/main.rs"), "fn main() {}\n").unwrap();
    }
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let fake_cargo = bin.join("cargo");
    let script = "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then printf 'cargo 1.99.0\\n'; exit 0; fi\ncase \"$*\" in\n  *alpha/Cargo.toml*) printf 'error: failed searching for potential workspace\\nCaused by: \\033[31mred\\342\\200\\256alpha\\n' >&2 ;;\n  *beta/Cargo.toml*) printf 'error: failed searching for potential workspace\\nCaused \\033[31mblue\\342\\200\\256beta\\n' >&2 ;;\n  *) printf 'error: failed searching for potential workspace\\nCaused by: unknown\\n' >&2 ;;\nesac\nexit 101\n";
    fs::write(&fake_cargo, script).unwrap();
    let mut permissions = fs::metadata(&fake_cargo).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&fake_cargo, permissions).unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();

    let output = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--verbose",
            "--format",
            "human",
            "scan",
            root.to_str().unwrap(),
        ])
        .env("PATH", path_with(&bin))
        .env("CARGO_LOG", dir.path().join("cargo.log"))
        .env("CARGO_ARGS_LOG", dir.path().join("cargo-args.log"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        stderr.contains("1 Cargo locate failure(s): Caused by: "),
        "premise: the first cause reaches the grouped human line: {stderr:?}"
    );
    assert!(
        stderr.contains("1 Cargo locate failure(s): Caused "),
        "premise: the second cause reaches the grouped human line: {stderr:?}"
    );
    assert!(
        stderr.contains("Caused by: [31mred\\u{202e}alpha"),
        "the grouped cause must escape its format character: {stderr:?}"
    );
    assert!(
        stderr.contains("Caused [31mblue\\u{202e}beta"),
        "the second grouped cause must escape its format character: {stderr:?}"
    );
    assert!(
        !stderr.contains('\u{202e}'),
        "a raw bidi character leaked to human stderr: {stderr:?}"
    );

    let log = common::cleanme_command()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "log",
            "scan",
            root.to_str().unwrap(),
        ])
        .env("PATH", path_with(&bin))
        .env("CARGO_LOG", dir.path().join("cargo.log"))
        .env("CARGO_ARGS_LOG", dir.path().join("cargo-args.log"))
        .output()
        .unwrap();
    assert!(
        log.stderr.is_empty(),
        "log mode keeps Cargo excerpts out of stderr: {:?}",
        String::from_utf8_lossy(&log.stderr)
    );
}

/// D7: discovery-state diagnostics, routine warnings, and bounded-scan state
/// notices name the state path; every human surface escapes control bytes in
/// it, and the log line stays ASCII.
#[cfg(target_os = "linux")]
#[test]
fn discovery_state_surfaces_escape_control_characters_in_the_state_path() {
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("bin");
    common::write_fake_cargo(&bin, temp.path());
    let root = common::inactive_project(temp.path(), "workspace");
    let home = temp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let config = temp.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let state_home = temp.path().join("we\u{7f}ird-state");
    let state_dir = state_home.join("cargo-cleanme");
    fs::create_dir_all(&state_dir).unwrap();
    fs::write(
        state_dir.join("discovery-state.json"),
        r#"{"schema_version": 999, "last_full_at": null, "projects": [], "learned_roots": []}"#,
    )
    .unwrap();
    let run = |args: &[&str]| {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "human",
        ]);
        command.args(args);
        command
            .env("PATH", path_with(&bin))
            .env("HOME", &home)
            .env("XDG_STATE_HOME", &state_home)
            .env("FIXTURE_ROOT", &root)
            .env("FIXTURE_TARGET", root.join("target"))
            .env("CARGO_LOG", temp.path().join("cargo.log"))
            .env("CARGO_ARGS_LOG", temp.path().join("cargo-args.log"))
            .current_dir(&root)
            .output()
            .unwrap()
    };

    let full = run(&["--dry-run", "--full"]);
    let stderr = String::from_utf8_lossy(&full.stderr).into_owned();
    assert!(
        stderr.contains("we\\u{7f}ird-state"),
        "full diagnostic must escape the state path: {stderr:?}"
    );
    assert_eq!(
        stderr.matches("we\\u{7f}ird-state").count(),
        1,
        "full must name the state path once: {stderr:?}"
    );
    assert!(
        !stderr.contains('\u{7f}'),
        "raw DEL leaked to full stderr: {stderr:?}"
    );

    let bounded = run(&["--dry-run", "--verbose", "scan", root.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&bounded.stderr).into_owned();
    assert!(
        stderr.contains("we\\u{7f}ird-state"),
        "bounded-scan state notice must escape the state path: {stderr:?}"
    );
    assert_eq!(
        stderr.matches("we\\u{7f}ird-state").count(),
        1,
        "bounded scan must name the state path once: {stderr:?}"
    );
    assert!(
        !stderr.contains('\u{7f}'),
        "raw DEL leaked to scan stderr: {stderr:?}"
    );

    let routine = run(&["--dry-run"]);
    let stderr = String::from_utf8_lossy(&routine.stderr).into_owned();
    assert!(
        stderr.contains("we\\u{7f}ird-state"),
        "routine warning must escape the state path: {stderr:?}"
    );
    assert_eq!(
        stderr.matches("we\\u{7f}ird-state").count(),
        1,
        "routine maintenance must name the state path exactly once: {stderr:?}"
    );
    assert!(
        !stderr.contains('\u{7f}'),
        "raw DEL leaked to routine stderr: {stderr:?}"
    );
}

/// C064 D6: unusable discovery state is disclosed on `--full`, and a successful
/// bounded scan announces that it replaced the unusable state.
#[cfg(target_os = "linux")]
#[test]
fn invalid_discovery_state_is_disclosed_and_reported_when_bounded_scan_replaces_it() {
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("bin");
    common::write_fake_cargo(&bin, temp.path());
    let projects = temp.path().join("projects");
    fs::create_dir_all(&projects).unwrap();
    let root = common::inactive_project(&projects, "workspace");
    let home = temp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let config = temp.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let state_home = temp.path().join("state-home");
    let state_file = state_home.join("cargo-cleanme/discovery-state.json");
    fs::create_dir_all(state_file.parent().unwrap()).unwrap();
    fs::write(&state_file, "{\"schema_version\": 0}").unwrap();
    let run = |args: &[&str]| {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "human",
        ]);
        command.args(args);
        command
            .env("PATH", path_with(&bin))
            .env("HOME", &home)
            .env("XDG_STATE_HOME", &state_home)
            .env("FIXTURE_ROOT", &root)
            .env("FIXTURE_TARGET", root.join("target"))
            .env("CARGO_LOG", temp.path().join("cargo.log"))
            .env("CARGO_ARGS_LOG", temp.path().join("cargo-args.log"))
            .current_dir(&root)
            .output()
            .unwrap()
    };

    let full = run(&["--dry-run", "--full"]);
    assert_eq!(full.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&full.stderr).into_owned();
    assert!(
        stderr.contains("ignoring unusable discovery state")
            && stderr.contains("Full cleanup has no learned roots to use"),
        "full cleanup must disclose the unusable prior state: {stderr:?}"
    );
    assert!(
        !stderr.contains("replaced unusable discovery state"),
        "full cleanup does not publish a replacement: {stderr:?}"
    );

    // Scan the parent directory so the project's parent is inside the
    // bounded scope and becomes a learned root.
    let scan = run(&["--verbose", "scan", projects.to_str().unwrap()]);
    assert_eq!(scan.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&scan.stderr).into_owned();
    assert!(
        stderr.contains(
            "replaced unusable discovery state after successful bounded scan reconciliation"
        ),
        "a successful bounded scan must report the replacement: {stderr:?}"
    );
    let replaced = fs::read_to_string(&state_file).unwrap();
    let state: serde_json::Value = serde_json::from_str(&replaced).unwrap();
    assert_eq!(state["schema_version"], 2, "{state}");
    assert!(
        state["learned_roots"]
            .as_array()
            .is_some_and(|roots| !roots.is_empty()),
        "the replacement must publish learned roots: {state}"
    );
}

/// C064 D13: production Cargo probes inherit `CARGO_TARGET_DIR`, so a scan
/// reports the environment-selected target and cleanup removes that target
/// rather than the workspace default.
#[test]
fn cargo_output_env_overrides_are_honored_by_probe_and_cleanup() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("workspace");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname='probe-env-fixture'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(project.join("src/main.rs"), "fn main() {}\n").unwrap();
    let custom = temp.path().join("custom-target");
    let home = temp.path().join("home");
    let cargo_home = home.join(".cargo");
    fs::create_dir_all(&cargo_home).unwrap();

    let build = real_cargo_command()
        .args(["build", "--offline", "--manifest-path"])
        .arg(project.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", &custom)
        .env("CARGO_HOME", &cargo_home)
        .env("HOME", &home)
        .output()
        .expect("run real Cargo build");
    assert!(
        build.status.success(),
        "real Cargo fixture build failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    fs::write(
        custom.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )
    .unwrap();
    fs::write(custom.join("artifact.bin"), vec![9u8; 4096]).unwrap();

    // No conventional `workspace/target` exists, so the custom directory is
    // the only output group and the fixture discriminates on the probe alone.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    backdate_tree(&project, old);
    backdate_tree(&custom, old);

    let config = temp.path().join("config.toml");
    fs::write(&config, "[scan]\nrecency_seconds = 300\n").unwrap();
    let state_home = temp.path().join("state-home");
    let run = |args: &[&str]| {
        let mut command = common::cleanme_command();
        command.args([
            "--config",
            config.to_str().unwrap(),
            "--no-progress",
            "--format",
            "json",
        ]);
        command.args(args);
        command
            .env("CARGO_TARGET_DIR", &custom)
            .env("CARGO_HOME", &cargo_home)
            .env("HOME", &home)
            .env("XDG_STATE_HOME", &state_home)
            .current_dir(&project)
            .output()
            .unwrap()
    };

    let scan = run(&["scan", project.to_str().unwrap()]);
    assert_eq!(
        scan.status.code(),
        Some(0),
        "scan stderr: {}",
        String::from_utf8_lossy(&scan.stderr)
    );
    let scanned: serde_json::Value = serde_json::from_slice(&scan.stdout).unwrap();
    assert_eq!(scanned["operation"], "scan");
    let groups = scanned["result"]["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{scanned}");
    let canonical_custom = fs::canonicalize(&custom).unwrap();
    let display = std::path::PathBuf::from(groups[0]["display_path"].as_str().unwrap());
    let physical: Vec<std::path::PathBuf> = groups[0]["physical_paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| std::path::PathBuf::from(value.as_str().unwrap()))
        .collect();
    assert_eq!(
        display, canonical_custom,
        "scan must report the environment-selected target directory: {scanned}"
    );
    assert!(
        physical.iter().any(|path| path == &canonical_custom),
        "scan physical paths must name the custom target: {scanned}"
    );

    let clean = run(&["clean", project.to_str().unwrap()]);
    assert_eq!(
        clean.status.code(),
        Some(0),
        "clean stderr: {}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let cleaned: serde_json::Value = serde_json::from_slice(&clean.stdout).unwrap();
    assert_eq!(cleaned["operation"], "clean");
    assert_eq!(cleaned["mode"], "execute");
    assert_eq!(cleaned["result"]["summary"]["cleaned"], 1, "{cleaned}");
    let output_roots = cleaned["result"]["units"][0]["output_roots"]
        .as_array()
        .unwrap();
    assert!(
        output_roots
            .iter()
            .any(|root| std::path::Path::new(root.as_str().unwrap()) == canonical_custom.as_path()),
        "cleanup must report the environment-selected target root: {cleaned}"
    );
    assert!(
        !custom.join("artifact.bin").exists(),
        "cleanup must remove the environment-selected target: {cleaned}"
    );
}
