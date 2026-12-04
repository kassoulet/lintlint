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

#[allow(dead_code)]
fn _fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}
