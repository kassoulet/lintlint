//! Maintenance scripts under `scripts/`. They edit files in place, so every
//! test works on a copy of a workflow in a temporary directory.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const WORKFLOW: &str = "\
name: CI

on:
  push:

jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@1111111111111111111111111111111111111111 # v6.0.0
      - name: Node
        uses: actions/setup-node@2222222222222222222222222222222222222222 # v4.0.0
      - uses: actions/checkout@3333333333333333333333333333333333333333 # v6.0.1
        with:
          clean: true
";

fn workspace() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".github").join("workflows").join("ci.yml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, WORKFLOW).unwrap();
    dir
}

/// A POSIX shell for the scripts. Windows runners ship Git Bash, but a plain
/// Windows developer may not have a `sh`, so those tests skip instead of
/// failing there.
fn shell() -> Option<&'static str> {
    ["sh", "bash"].into_iter().find(|candidate| {
        Command::new(candidate)
            .arg("-c")
            .arg(":")
            .output()
            .is_ok_and(|output| output.status.success())
    })
}

fn corpus(shell: &str, args: &[&str], cwd: &Path) -> Output {
    Command::new(shell)
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("scripts")
                .join("corpus.sh"),
        )
        .args(args)
        .env("LINTLINT", env!("CARGO_BIN_EXE_lintlint"))
        .current_dir(cwd)
        .output()
        .expect("failed to run corpus.sh")
}

fn bump(shell: &str, args: &[&str], cwd: &Path) -> Output {
    Command::new(shell)
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("scripts")
                .join("bump-action.sh"),
        )
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to run bump-action.sh")
}

#[test]
fn corpus_script_audits_an_existing_tree_without_cloning() {
    let Some(shell) = shell() else {
        eprintln!("no POSIX shell is available; skipping the corpus check");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("rust").join("demo");
    fs::create_dir_all(project.join(".git")).unwrap();
    fs::write(project.join(".git/config"), "").unwrap();
    fs::write(project.join(".gitignore"), "/target/\n").unwrap();
    fs::write(
        project.join("LICENSE"),
        "MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy.\n",
    )
    .unwrap();
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    let output = corpus(
        shell,
        &["--scan-only", dir.path().to_str().unwrap()],
        dir.path(),
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {stdout}",
        String::from_utf8_lossy(&output.stderr)
    );
    // `--scan-only` audits the tree as it is, so nothing is cloned.
    assert!(!stdout.contains("[clone]"), "stdout: {stdout}");
    assert!(stdout.contains("corpus: auditing"), "stdout: {stdout}");
    assert!(stdout.contains("Findings exit code:"), "stdout: {stdout}");
    assert!(
        dir.path().join("lintlint-report.html").is_file(),
        "stdout: {stdout}"
    );
}

#[test]
fn bump_script_rewrites_a_pin_and_its_release_comment_together() {
    let Some(shell) = shell() else {
        eprintln!("no POSIX shell is available; skipping the bump-action check");
        return;
    };
    let dir = workspace();
    let workflow = dir.path().join(".github").join("workflows").join("ci.yml");

    let output = bump(
        shell,
        &[
            "actions/checkout",
            "4444444444444444444444444444444444444444",
            "v7.0.1",
        ],
        dir.path(),
    );
    assert!(
        output.status.success(),
        "bump-action failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let contents = fs::read_to_string(&workflow).unwrap();
    // Both checkout steps move, in the `- uses:` form and in the indented
    // form, and each one carries the release comment of the new pin.
    assert_eq!(
        contents
            .matches("actions/checkout@4444444444444444444444444444444444444444 # v7.0.1")
            .count(),
        2,
        "{contents}"
    );
    // An unrelated action keeps its pin, and the rest of the step survives:
    // only the `uses:` line changes.
    assert!(
        contents.contains("actions/setup-node@2222222222222222222222222222222222222222 # v4.0.0"),
        "{contents}"
    );
    assert!(
        contents.contains("        with:\n          clean: true\n"),
        "{contents}"
    );
}

#[test]
fn bump_script_rejects_a_release_tag_in_place_of_a_sha() {
    let Some(shell) = shell() else {
        eprintln!("no POSIX shell is available; skipping the bump-action check");
        return;
    };
    let dir = workspace();
    let workflow = dir.path().join(".github").join("workflows").join("ci.yml");

    let output = bump(shell, &["actions/checkout", "v7.0.1", "v7.0.1"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(&workflow).unwrap(), WORKFLOW);
}

#[test]
fn bump_script_reports_an_action_a_workflow_does_not_pin() {
    let Some(shell) = shell() else {
        eprintln!("no POSIX shell is available; skipping the bump-action check");
        return;
    };
    let dir = workspace();
    let workflow = dir.path().join(".github").join("workflows").join("ci.yml");

    let output = bump(
        shell,
        &[
            "actions/cache",
            "5555555555555555555555555555555555555555",
            "v5.0.0",
        ],
        dir.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(&workflow).unwrap(), WORKFLOW);
}

fn stack(shell: &str, args: &[&str], cwd: &Path) -> Output {
    Command::new(shell)
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("scripts")
                .join("stack.sh"),
        )
        .args(args)
        // A developer with a token would otherwise reach the network.
        .env_remove("HF_TOKEN")
        .env("LINTLINT", env!("CARGO_BIN_EXE_lintlint"))
        .current_dir(cwd)
        .output()
        .expect("failed to run stack.sh")
}

// `repository_name` is what the dataset ships with; `repo_name` is what
// older exports call the same column.
const ROWS: &str = r##"{"repository_name": "octo/demo", "path": "Cargo.toml", "content": "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n"}
{"repository_name": "octo/demo", "path": "src/main.rs", "content": "fn main() {}\n"}
{"repository_name": "octo/../../escape", "path": "lib.rs", "content": "fn escape() {}\n"}
{"repo_name": "octo/legacy", "path": "README.md", "content": "# demo\n"}
"##;

#[test]
fn stack_script_rebuilds_repository_trees_from_rows() {
    let Some(shell) = shell() else {
        eprintln!("no POSIX shell is available; skipping the stack check");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("rust.jsonl");
    fs::write(&from, ROWS).unwrap();
    let out = dir.path().join("out");

    // Without `--from` the dataset is gated, so a missing token is an error.
    let missing = stack(shell, &["rust", out.to_str().unwrap()], dir.path());
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("HF_TOKEN"),
        "stderr: {}",
        String::from_utf8_lossy(&missing.stderr)
    );

    let output = stack(
        shell,
        &[
            "--from",
            from.to_str().unwrap(),
            "rust",
            out.to_str().unwrap(),
        ],
        dir.path(),
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {stdout}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Two trees are rebuilt, the row whose path escapes a tree is skipped,
    // and the audit is handed to corpus.sh, which writes the HTML report.
    assert!(
        stdout.contains("stack: rebuilt 2 repo(s), 3 file(s) from 4 row(s), skipped 1"),
        "stdout: {stdout}"
    );
    assert!(out.join("octo/demo/Cargo.toml").is_file(), "{stdout}");
    assert!(out.join("octo/demo/src/main.rs").is_file(), "{stdout}");
    assert!(out.join("octo/demo/.git/config").is_file(), "{stdout}");
    assert!(out.join("octo/legacy/README.md").is_file(), "{stdout}");
    assert!(out.join("octo/legacy/.git/config").is_file(), "{stdout}");
    assert!(!out.join("escape").exists(), "{stdout}");
    // One rebuilt tree holds a project marker and the other is a single file.
    assert!(
        stdout.contains("stack: 1 of 2 rebuilt tree(s) contain a project marker"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("corpus: auditing"), "stdout: {stdout}");
    assert!(out.join("lintlint-report.html").is_file(), "{stdout}");
}
