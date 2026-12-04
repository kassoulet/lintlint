//! Fixture-driven CLI tests: every tree under `tests/fixtures/` is copied into
//! a temporary directory before it is scanned, so the repository itself is
//! never mutated.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lintlint"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to run lintlint")
}

fn fixture(name: &str) -> TempDir {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name);
    assert!(source.is_dir(), "missing fixture: {}", source.display());

    let dir = tempfile::tempdir().unwrap();
    copy_tree(&source, dir.path());
    dir
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

/// Install a git hook (and its directory). Fixtures cannot ship `.git` trees:
/// git refuses to track files below a nested `.git`, so they are built here.
fn write_hook(root: &Path, hook: &str, contents: &str) {
    let path = root.join(".git").join("hooks").join(hook);
    write(&path, contents);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn json(report: &Output) -> Value {
    serde_json::from_slice(&report.stdout).unwrap_or_else(|err| {
        panic!(
            "invalid JSON ({err}); stderr: {}",
            String::from_utf8_lossy(&report.stderr)
        )
    })
}

#[test]
fn compliant_fixture_passes() {
    let dir = fixture("compliant");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass");
    assert_eq!(report["projects"][0]["profile"], "demo");
}

#[test]
fn legacy_fixture_reports_forbidden_and_missing_tools() {
    let dir = fixture("legacy_drift");

    let output = run(&["scan", "."], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    assert!(
        stdout.contains("Forbidden tool detected: \"black\""),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Missing required tool: \"ty\""),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("FAIL"), "stdout: {stdout}");
}

#[test]
fn monorepo_fixture_records_the_enclosing_project() {
    let dir = fixture("monorepo_nested");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2, "projects: {report}");

    let inner = projects
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/inner"))
        .expect("nested project");
    let parent = inner["parent"].as_str().expect("parent recorded");
    assert!(parent.ends_with("/outer"), "parent: {parent}");
}

#[test]
fn deps_fixture_flags_lockfile_and_wildcard() {
    let dir = fixture("deps_hygiene");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report = json(&output);
    let checks: Vec<&str> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["check"].as_str())
        .collect();
    assert!(checks.contains(&"lockfile"), "checks: {checks:?}");
    assert!(checks.contains(&"wildcard_deps"), "checks: {checks:?}");
}

#[test]
fn invalid_cycle_fixture_fails_validation() {
    let dir = fixture("invalid_cycle");

    let output = run(&["profile", "validate"], dir.path());
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("inheritance cycle"), "stderr: {stderr}");
}

fn checks_of(report: &Value) -> Vec<String> {
    // A passing project omits the (empty) violations array.
    report["projects"][0]["violations"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|violation| violation["check"].as_str())
        .map(str::to_string)
        .collect()
}

#[test]
fn sample_hooks_do_not_make_a_prek_project_look_misconfigured() {
    // A fresh `git init` ships *.sample hooks whose prose mentions
    // "pre-commit"; they must not hide the real hook written by prek.
    let dir = fixture("prek_first");
    let app = dir.path().join("app");
    write_hook(
        &app,
        "pre-commit",
        "#!/bin/sh\nexec prek hook-impl --hook-type=pre-commit \"$@\"\n",
    );
    write(
        &app.join(".git/hooks/pre-commit.sample"),
        "#!/bin/sh\n#\n# An example hook script to verify what is about to be committed.\n# Rename this file to \"pre-commit\" to enable it.\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    let checks = checks_of(&report);
    assert!(
        !checks.iter().any(|check| check == "prek_runner"),
        "checks: {checks:?}"
    );
    // `cargo fmt` is only declared in prek.toml, which is scanned too.
    assert!(
        !checks.iter().any(|check| check == "required_tools"),
        "checks: {checks:?}"
    );
}

#[test]
fn a_pre_commit_hook_behind_prek_toml_is_still_reported() {
    let dir = fixture("prek_mismatch");
    write_hook(
        &dir.path().join("app"),
        "pre-commit",
        "#!/bin/sh\nexec pre-commit run --all-files\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let checks = checks_of(&json(&output));
    assert!(
        checks.iter().any(|check| check == "prek_runner"),
        "checks: {checks:?}"
    );
}

#[test]
fn workspace_member_inherits_the_repository_and_lockfile() {
    let dir = fixture("workspace_crate");
    write_hook(
        dir.path(),
        "pre-commit",
        "#!/bin/sh\nexec prek run --hook-type=pre-commit\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2, "projects: {report}");
    for project in projects {
        let violations = project["violations"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let checks: Vec<&str> = violations
            .iter()
            .filter_map(|violation| violation["check"].as_str())
            .collect();
        assert!(!checks.contains(&"git"), "{project}");
        assert!(!checks.contains(&"git_hook"), "{project}");
        assert!(!checks.contains(&"lockfile"), "{project}");
    }
}

#[test]
fn anchored_and_glob_gitignore_entries_satisfy_hygiene() {
    let dir = fixture("gitignore_hygiene");
    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let checks = checks_of(&json(&output));
    assert!(
        !checks.iter().any(|check| check == "hygiene"),
        "checks: {checks:?}"
    );
}

#[test]
fn ci_running_the_hook_manager_covers_every_hook() {
    let dir = fixture("ci_precommit");
    let output = run(
        &["scan", ".", "--only", "parity", "--format", "json"],
        dir.path(),
    );
    let checks = checks_of(&json(&output));
    assert!(
        !checks.iter().any(|check| check == "parity"),
        "checks: {checks:?}"
    );
}

#[allow(dead_code)]
fn _fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}
