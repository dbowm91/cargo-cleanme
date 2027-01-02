//! Regression for linked Git worktrees with nonstandard Cargo output paths.
use cargo_cleanme::{domain::ScanCounters, progress::NoopObserver, workspace};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

mod common;

fn git(cwd: &Path, args: &[&str]) {
    let result = Command::new("git")
        .current_dir(cwd)
        .args(["-c", "core.hooksPath=.", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("Git is required to exercise real linked worktrees");
    assert!(
        result.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn artifact(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )
    .unwrap();
    let marker = dir.join("keep.bin");
    fs::write(&marker, [1; 8192]).unwrap();
    marker
}

fn config(checkout: &Path, target: &Path) {
    let dir = checkout.join(".cargo");
    fs::create_dir_all(&dir).unwrap();
    let target = target.to_str().unwrap().replace('\\', "/");
    fs::write(
        dir.join("config.toml"),
        format!(
            "[build]\ntarget-dir = {}\n",
            serde_json::to_string(&target).unwrap()
        ),
    )
    .unwrap();
}

fn quiet(checkout: &Path, output: &Path) {
    let old = SystemTime::now() - Duration::from_secs(3600);
    for path in [
        checkout.join("Cargo.toml"),
        checkout.join("Cargo.lock"),
        checkout.join("src/lib.rs"),
        checkout.join("src"),
        checkout.join(".cargo/config.toml"),
        checkout.join(".cargo"),
        output.join("CACHEDIR.TAG"),
        output.join("keep.bin"),
        output.to_path_buf(),
        checkout.to_path_buf(),
    ] {
        common::backdate_file(&path, old);
    }
}

fn dry_run(root: &Path, settings: &Path) -> serde_json::Value {
    let output = common::cleanme_command()
        .arg(root)
        .args(["--dry-run", "--format", "json", "--config"])
        .arg(settings)
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!(
            "dry run returned {err}: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn group_ownership(paths: &[&Path]) -> Vec<String> {
    let manifests: Vec<_> = paths.iter().map(|p| p.join("Cargo.toml")).collect();
    let mut counters = ScanCounters::default();
    let mut diagnostics = Vec::new();
    let resolved = workspace::resolve_workspaces(
        &manifests,
        &common::IsolatedCargoRunner,
        &mut counters,
        &mut diagnostics,
        &NoopObserver,
    );
    assert_eq!(resolved.len(), paths.len(), "diagnostics: {diagnostics:?}");
    workspace::build_groups(&resolved)
        .iter()
        .map(|group| format!("{:?}", group.ownership))
        .collect()
}

#[test]
fn linked_worktrees_with_custom_outputs_are_proven_separately() {
    let base = tempfile::tempdir().unwrap();
    let projects = base.path().join("projects");
    let primary = projects.join("primary");
    let linked = projects.join("linked");
    fs::create_dir_all(primary.join("src")).unwrap();
    fs::write(
        primary.join("Cargo.toml"),
        "[package]\nname='worktree-fixture'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(primary.join("src/lib.rs"), "pub fn fixture() {}\n").unwrap();
    fs::write(
        primary.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"worktree-fixture\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    git(&primary, &["init", "--quiet"]);
    git(&primary, &["add", "Cargo.toml", "Cargo.lock", "src/lib.rs"]);
    git(
        &primary,
        &[
            "-c",
            "user.name=Worktree Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "fixture",
        ],
    );
    git(
        &primary,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            linked.to_str().unwrap(),
            "HEAD",
        ],
    );
    assert!(linked.join(".git").is_file());
    let settings = base.path().join("config.toml");
    fs::write(&settings, "").unwrap();
    // A custom output directory inside a root package is withheld as
    // nested in the package. Keep each worktree's independent output outside
    // its package tree so the test exercises the separate-worktree proof.
    let primary_output = projects.join("primary-build");
    let linked_output = projects.join("linked-build");
    config(&primary, &primary_output);
    config(&linked, &linked_output);
    let first = artifact(&primary_output);
    let second = artifact(&linked_output);
    quiet(&primary, first.parent().unwrap());
    quiet(&linked, second.parent().unwrap());
    let independent = dry_run(&projects, &settings);
    let units = independent["result"]["units"].as_array().unwrap();
    assert_eq!(units.len(), 2, "{independent}");
    assert!(
        units.iter().all(|unit| unit["outcome"] == "simulated"),
        "{independent}"
    );
    assert!(first.is_file() && second.is_file());

    let shared = base.path().join("shared-build");
    let shared_marker = artifact(&shared);
    config(&primary, &shared);
    config(&linked, &shared);
    assert_eq!(group_ownership(&[&primary, &linked]), ["Shared"]);
    assert_eq!(group_ownership(&[&linked]), ["ExternalUnproven"]);
    for (root, expected_workspaces) in [(&projects, 2), (&linked, 1)] {
        let report = dry_run(root, &settings);
        assert_eq!(report["result"]["resolved_workspaces"], expected_workspaces);
        assert_eq!(report["result"]["summary"]["simulated"], 0);
        let units = report["result"]["units"].as_array().unwrap();
        assert!(
            units.iter().all(|unit| unit["outcome"] != "simulated"),
            "{report}"
        );
    }
    assert!(shared_marker.is_file());
}
