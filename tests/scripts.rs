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
    // Every test records ratings in its own directory, never in `scripts/`.
    let record = cwd.join("recorded-stars.txt");
    Command::new(shell)
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("scripts")
                .join("corpus.sh"),
        )
        .args(args)
        .env("LINTLINT", env!("CARGO_BIN_EXE_lintlint"))
        .env("LINTLINT_CORPUS_STARS", record)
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
    let ratings = fs::read_to_string(dir.path().join("corpus-stars.txt")).unwrap();
    assert!(
        ratings.contains(" rust/demo (repo, rust)"),
        "ratings: {ratings}"
    );
}

#[test]
fn corpus_script_checks_the_ratings_against_the_record() {
    let Some(shell) = shell() else {
        eprintln!("no POSIX shell is available; skipping the corpus check");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("rust").join("demo");
    fs::create_dir_all(project.join(".git")).unwrap();
    fs::write(project.join(".git/config"), "").unwrap();
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let root = dir.path().to_str().unwrap();
    let record = dir.path().join("recorded-stars.txt");

    // Nothing is recorded yet, so there is nothing to check against.
    let output = corpus(shell, &["--scan-only", "--check", root], dir.path());
    assert_eq!(output.status.code(), Some(2));

    let output = corpus(shell, &["--scan-only", "--update", root], dir.path());
    assert!(output.status.success(), "{output:?}");
    let recorded = fs::read_to_string(&record).unwrap();
    assert!(
        recorded.contains(" rust/demo (repo, rust)"),
        "recorded: {recorded}"
    );

    let output = corpus(shell, &["--scan-only", "--check", root], dir.path());
    assert!(output.status.success(), "{output:?}");

    // A project the record rates differently is a drift.
    fs::write(&record, recorded.replacen(" rust/demo", " rust/other", 1)).unwrap();
    let output = corpus(shell, &["--scan-only", "--check", root], dir.path());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("+") && stdout.contains("rust/demo"),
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
    assert!(out.join("octo/legacy/README.md").is_file(), "{stdout}");
    assert!(!out.join("escape").exists(), "{stdout}");
    // Every rebuilt tree is a repository, because the audit treats `.git`
    // as the project marker.
    assert!(
        stdout.contains("stack: 2 of 2 rebuilt tree(s) contain a project marker"),
        "stdout: {stdout}"
    );
    assert!(out.join("lintlint-report.html").is_file(), "{stdout}");
}

/// Header of `scripts/corpus.toml`, which `corpus.sh` passes to `--config`.
const CORPUS_CONFIG_HEADER: &str = "\
# Generated from src/assets/default.toml for scripts/corpus.sh: do not edit.
# Refresh with `UPDATE_CORPUS_CONFIG=1 cargo test --test scripts corpus_config_is_current`.
#
# The corpus surveys the ecosystem as it is, so a Python project that
# configures no ruff is rated by `python-classic` rather than held to the
# modern toolchain the built-in configuration makes the default:
# `python-fast` and `python-rs` (and `python-meson`, which extends
# `python-fast`) gain `detect_tools = [\"ruff\"]`, and `python-classic` gains
# `detect_priority = 1`. Likewise a JavaScript project that configures
# none of biome, oxlint or Vite+ is rated by `node-classic`: `node` gains
# `detect_tools = [\"biome\", \"oxlint\", \"vite-plus\"]` and `node-classic` gains
# `detect_priority = 1`. Everything else is the built-in configuration.

";

/// The line range of `[profiles.<name>]`, up to the next table header that
/// is not one of its own subtables.
fn profile_table(lines: &[String], name: &str) -> std::ops::Range<usize> {
    let header = format!("[profiles.{name}]");
    let start = lines
        .iter()
        .position(|line| line.trim() == header)
        .unwrap_or_else(|| panic!("{header} is missing from the built-in configuration"));
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.starts_with('['))
        .map_or(lines.len(), |offset| start + 1 + offset);
    start..end
}

/// Insert `line` after the profile's `detect_all` entry.
fn add_after_detect_all(lines: &mut Vec<String>, name: &str, line: &str) {
    let table = profile_table(lines, name);
    let at = lines[table.clone()]
        .iter()
        .position(|entry| entry.starts_with("detect_all"))
        .unwrap_or_else(|| panic!("[profiles.{name}] has no detect_all"));
    lines.insert(table.start + at + 1, line.to_string());
}

/// Limit the `modern` default profile to projects that configure one of
/// `tools`, and make `classic` the default instead.
fn classic_by_default(lines: &mut Vec<String>, modern: &str, tools: &str, classic: &str) {
    let table = profile_table(lines, modern);
    let priority = lines[table.clone()]
        .iter()
        .position(|line| line.trim() == "detect_priority = 1")
        .unwrap_or_else(|| panic!("{modern} is the built-in default"));
    lines[table.start + priority] = format!("detect_tools = {tools}");
    add_after_detect_all(lines, classic, "detect_priority = 1");
}

/// `src/assets/default.toml` with the corpus survey's selection rules.
fn corpus_config(builtin: &str) -> String {
    let mut lines: Vec<String> = builtin.lines().map(str::to_string).collect();

    // The default moves from the modern toolchain to the classic one.
    classic_by_default(&mut lines, "python-fast", "[\"ruff\"]", "python-classic");
    add_after_detect_all(&mut lines, "python-rs", "detect_tools = [\"ruff\"]");
    classic_by_default(
        &mut lines,
        "node",
        "[\"biome\", \"oxlint\", \"vite-plus\"]",
        "node-classic",
    );

    let mut config = String::from(CORPUS_CONFIG_HEADER);
    config.push_str(&lines.join("\n"));
    config.push('\n');
    config
}

#[test]
fn corpus_config_is_current() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let builtin = fs::read_to_string(root.join("src/assets/default.toml"))
        .unwrap()
        .replace("\r\n", "\n");
    let expected = corpus_config(&builtin);
    let path = root.join("scripts/corpus.toml");
    if std::env::var_os("UPDATE_CORPUS_CONFIG").is_some() {
        fs::write(&path, &expected).unwrap();
    }
    let current = fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert_eq!(
        current, expected,
        "refresh scripts/corpus.toml with `UPDATE_CORPUS_CONFIG=1 cargo test --test scripts corpus_config_is_current`"
    );
}

#[test]
fn the_corpus_config_rates_projects_outside_the_ruff_toolchain_as_classic() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = root.join("scripts/corpus.toml");
    let dir = tempfile::tempdir().unwrap();
    let classic = dir.path().join("classic");
    fs::create_dir_all(&classic).unwrap();
    fs::write(
        classic.join("pyproject.toml"),
        "[project]\nname = \"classic\"\n",
    )
    .unwrap();
    let modern = dir.path().join("modern");
    fs::create_dir_all(&modern).unwrap();
    fs::write(
        modern.join("pyproject.toml"),
        "[project]\nname = \"modern\"\n\n[tool.ruff]\nline-length = 100\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_lintlint"))
        .args(["scan", ".", "--format", "json", "--config"])
        .arg(&config)
        .current_dir(dir.path())
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let profile_of = |suffix: &str| {
        report["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|project| project["root"].as_str().unwrap().ends_with(suffix))
            .and_then(|project| project["profile"].as_str())
            .map(str::to_string)
    };
    assert_eq!(
        profile_of("/classic").as_deref(),
        Some("python-classic"),
        "{report}"
    );
    assert_eq!(
        profile_of("/modern").as_deref(),
        Some("python-fast"),
        "{report}"
    );
}
