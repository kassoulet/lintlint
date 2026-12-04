use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

const CONFIG: &str = r#"
[profiles.demo]
description = "demo profile"
detect_all = ["pyproject.toml"]

[profiles.demo.checks]
require_git = true
require_pre_commit_config = true
require_installed_hooks = ["pre-commit"]
require_ci = true
required_tools = ["uv", "ruff"]
forbidden_tools = ["black", "mypy"]
required_files = ["README.md", "LICENSE", ".gitignore"]

[profiles.demo.toml_sections]
"pyproject.toml" = ["tool.ruff", "tool.ty | tool.ty.environment"]

[profiles.demo.ci]
required_workflow_triggers = ["push", "pull_request"]
required_steps = ["ruff check"]
"#;

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lintlint"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to run lintlint")
}

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

fn set_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn compliant_project(root: &Path) {
    write(&root.join("README.md"), "# demo\n");
    write(&root.join("LICENSE"), "MIT\n");
    write(&root.join(".gitignore"), ".venv/\n__pycache__/\n*.pyc\n");
    write(
        &root.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[tool.uv]\n\n[tool.ruff]\nline-length = 100\n\n[tool.ty]\n",
    );
    write(
        &root.join(".pre-commit-config.yaml"),
        "repos:\n  - repo: local\n    hooks:\n      - id: ruff\n        entry: uv run ruff check\n        language: system\n",
    );
    write(
        &root.join(".github/workflows/ci.yml"),
        "on:\n  push:\n    branches: [main]\n  pull_request:\n\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - run: uv run ruff check .\n",
    );
    write(
        &root.join(".git/refs/heads/main"),
        "0123456789abcdef0123456789abcdef01234567\n",
    );
    let hook = root.join(".git/hooks/pre-commit");
    write(&hook, "#!/bin/sh\nuv run pre-commit run --all-files\n");
    set_executable(&hook);
}

fn workspace() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join(".lintlint.toml"), CONFIG);
    dir
}

#[test]
fn compliant_project_passes() {
    let dir = workspace();
    compliant_project(&dir.path().join("web-engine"));

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"].as_array().unwrap().len(), 1);
    assert_eq!(report["projects"][0]["status"], "pass");
    assert_eq!(report["projects"][0]["profile"], "demo");
    assert_eq!(report["summary"]["projects_passed"], 1);
    assert!(report["projects"][0]["checks_run"].as_u64().unwrap() > 0);
}

#[test]
fn violations_fail_the_run() {
    let dir = workspace();
    let repo = dir.path().join("legacy");
    compliant_project(&repo);

    write(
        &repo.join(".pre-commit-config.yaml"),
        "repos:\n  - repo: https://github.com/psf/black\n    hooks:\n      - id: black\n",
    );
    write(&repo.join("pyproject.toml"), "[project]\nname = \"demo\"\n");
    write(
        &repo.join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n",
    );
    fs::remove_file(repo.join(".git/hooks/pre-commit")).unwrap();

    let output = run(&["scan", "."], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    assert!(stdout.contains("FAIL"), "stdout: {stdout}");
    assert!(
        stdout.contains("Forbidden tool detected: \"black\""),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("Git hook missing"), "stdout: {stdout}");
    assert!(
        stdout.contains("Missing required tool: \"uv\""),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Missing required CI step: \"ruff check\""),
        "stdout: {stdout}"
    );
}

#[test]
fn fail_on_threshold_controls_exit_code() {
    let dir = workspace();
    let repo = dir.path().join("core-rs");
    compliant_project(&repo);
    fs::remove_file(repo.join("LICENSE")).unwrap();

    let default_run = run(&["scan", "."], dir.path());
    let stdout = String::from_utf8_lossy(&default_run.stdout);
    assert_eq!(default_run.status.code(), Some(0), "stdout: {stdout}");
    assert!(stdout.contains("WARN"), "stdout: {stdout}");
    assert!(stdout.contains("File missing: LICENSE"), "stdout: {stdout}");

    let strict = run(&["scan", ".", "--fail-on", "warn"], dir.path());
    assert_eq!(strict.status.code(), Some(1));
}

#[test]
fn skipped_project_without_profile() {
    let dir = workspace();
    let repo = dir.path().join("unknown");
    fs::create_dir_all(repo.join(".github")).unwrap();
    write(&repo.join("notes.txt"), "nothing to see\n");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["status"], "skipped");
}

#[test]
fn machine_formats_render() {
    let dir = workspace();
    compliant_project(&dir.path().join("web-engine"));

    let junit = run(&["scan", ".", "--format", "junit"], dir.path());
    let stdout = String::from_utf8_lossy(&junit.stdout);
    assert!(stdout.starts_with("<?xml"), "stdout: {stdout}");
    assert!(stdout.contains("<testsuites"), "stdout: {stdout}");

    let github = run(&["scan", ".", "--format", "github"], dir.path());
    let stdout = String::from_utf8_lossy(&github.stdout);
    assert!(
        stdout.contains("::notice title=lintlint::"),
        "stdout: {stdout}"
    );
}

#[test]
fn profile_listing_and_unknown_profile() {
    let dir = workspace();

    let listed = run(&["profile", "list"], dir.path());
    let stdout = String::from_utf8_lossy(&listed.stdout);
    assert_eq!(listed.status.code(), Some(0));
    assert!(stdout.contains("demo"), "stdout: {stdout}");

    let detailed = run(&["profile", "list", "demo"], dir.path());
    let stdout = String::from_utf8_lossy(&detailed.stdout);
    assert!(stdout.contains("Profile: demo"), "stdout: {stdout}");
    assert!(stdout.contains("forbidden"), "stdout: {stdout}");

    let unknown = run(&["scan", ".", "--profile", "nope"], dir.path());
    assert_eq!(unknown.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("unknown profile"), "stderr: {stderr}");
}

#[test]
fn forbidden_token_ignores_partial_words() {
    let dir = workspace();
    let repo = dir.path().join("web-engine");
    compliant_project(&repo);
    write(
        &repo.join(".pre-commit-config.yaml"),
        "repos:\n  - repo: local\n    hooks:\n      - id: blacken\n        entry: blacken-docs\n        language: python\n",
    );

    let output = run(&["scan", "."], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("Forbidden tool detected"),
        "blacken-docs must not trigger the black rule: {stdout}"
    );
}
