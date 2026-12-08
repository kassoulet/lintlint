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

#[test]
fn dry_run_shows_the_planned_fix_contents() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join(".lintlint.toml"),
        r#"
[profiles.demo]
detect_all = ["pyproject.toml"]

[profiles.demo.remediation]
allow_gitignore_append = true
gitignore_entries = [".venv", "__pycache__"]
"#,
    );
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    );

    let output = run(&["scan", ".", "--fix", "--dry-run"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(".gitignore (append ignore entries"),
        "{stderr}"
    );
    assert!(stderr.contains("+.venv"), "{stderr}");
    assert!(stderr.contains("+__pycache__"), "{stderr}");
    assert!(
        stderr.contains("dry run: 1 fix action(s) planned, no files were changed"),
        "{stderr}"
    );
    assert!(!dir.path().join(".gitignore").exists());
}

#[test]
fn markdown_report_has_a_table_and_the_findings() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join(".lintlint.toml"), CONFIG);
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\nblack = 1\n",
    );

    let output = run(
        &["scan", ".", "--format", "markdown", "--profile", "demo"],
        dir.path(),
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.starts_with("## lintlint v"), "{stdout}");
    assert!(
        stdout.contains("| Project | Profile | Stars | Status | Findings |"),
        "{stdout}"
    );
    assert!(stdout.contains("| `"));
    assert!(stdout.contains("### `"), "{stdout}");
    assert!(
        stdout.contains("`required_tools` — Missing required tool")
            || stdout.contains("Missing required tool"),
        "{stdout}"
    );
    assert!(stdout.contains("**Summary:**"), "{stdout}");
}

#[test]
fn skip_rules_drops_findings_and_keeps_the_rating() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    );
    write(&dir.path().join("LICENSE"), "MIT\n");
    write(&dir.path().join("README.md"), "# demo\n");
    write(
        &dir.path().join(".gitignore"),
        ".venv\n__pycache__\n*.pyc\n",
    );

    let config = |extra: &str| {
        format!(
            r#"
[profiles.demo]
level = 1
detect_all = ["pyproject.toml"]
{extra}
[profiles.demo.checks]
require_git = true
required_tools = ["absent-tool"]

# The ladder attaches tools to Wired; this profile holds them to Base so a
# skipped rule visibly raises the rating it caps.
[profiles.demo.check_levels]
"required tool" = 1
"#
        )
    };

    write(&dir.path().join(".lintlint.toml"), &config(""));
    let output = run(
        &["scan", ".", "--format", "json", "--profile", "demo"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    assert!(
        project["violations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|violation| violation["check"] == "required_tools"),
        "{report}"
    );
    let without = project["stars"]["achieved"].as_u64().unwrap();

    write(
        &dir.path().join(".lintlint.toml"),
        &config("skip_rules = [\"required_tools\"]"),
    );
    let output = run(
        &["scan", ".", "--format", "json", "--profile", "demo"],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    let violations = project["violations"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        !violations
            .iter()
            .any(|violation| violation["check"] == "required_tools"),
        "{report}"
    );
    assert!(
        !violations
            .iter()
            .any(|violation| violation["check"] == "check_levels"),
        "{report}"
    );
    let with = project["stars"]["achieved"].as_u64().unwrap();
    assert!(with > without, "{report}");
}

#[test]
fn skip_rules_clears_a_ladder_only_criterion() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    );
    write(
        &dir.path().join(".gitignore"),
        ".venv\n__pycache__\n*.pyc\n",
    );

    let config = |extra: &str| {
        format!(
            r#"
[profiles.demo]
detect_all = ["pyproject.toml"]
{extra}
[profiles.demo.stars.1]
require_git = true
required_files = [".devcontainer/devcontainer.json"]
"#
        )
    };

    // The devcontainer criterion lives only in the ladder, so it reaches the
    // report as a blocker rather than as a violation from a check group.
    write(&dir.path().join(".lintlint.toml"), &config(""));
    let output = run(
        &["scan", ".", "--format", "json", "--profile", "demo"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    assert_eq!(project["stars"]["achieved"], 0, "{report}");
    assert!(
        project["stars"]["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|blocker| blocker["check"] == "devcontainer_config"),
        "{report}"
    );

    write(
        &dir.path().join(".lintlint.toml"),
        &config("skip_rules = [\"devcontainer_config\"]"),
    );
    let output = run(
        &["scan", ".", "--format", "json", "--profile", "demo"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    assert_eq!(project["stars"]["achieved"], 1, "{report}");
    let blockers = project["stars"]["blockers"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        !blockers
            .iter()
            .any(|blocker| blocker["check"] == "devcontainer_config"),
        "{report}"
    );
}

#[test]
fn star_target_skips_checks_above_it() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    );
    write(
        &dir.path().join(".gitignore"),
        ".venv\n__pycache__\n*.pyc\n",
    );
    write(
        &dir.path().join(".github/workflows/ci.yml"),
        "name: ci\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n",
    );

    let config = |extra: &str| {
        format!(
            r#"
[profiles.demo]
detect_all = ["pyproject.toml"]
{extra}
[profiles.demo.checks]
require_git = true
require_sha_pins = true

[profiles.demo.stars.1]
require_git = true

[profiles.demo.stars.2]
require_ci = true

[profiles.demo.stars.3]
require_sha_pins = true
"#
        )
    };

    // Without a fixed target the tag-pinned action is a finding and the scan
    // fails, even though the ladder stops below it.
    write(&dir.path().join(".lintlint.toml"), &config(""));
    let output = run(
        &["scan", ".", "--format", "json", "--profile", "demo"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    assert_ne!(project["status"], "pass", "{report}");
    assert!(
        project["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| check["check"] == "action pins" && check["findings"].as_u64() == Some(1)),
        "{report}"
    );

    // A fixed target of two skips the level-3 check outright: no finding, no
    // check entry, and the ladder reports two of two.
    write(
        &dir.path().join(".lintlint.toml"),
        &config("star_target = 2"),
    );
    let output = run(
        &["scan", ".", "--format", "json", "--profile", "demo"],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    assert_eq!(project["status"], "pass", "{report}");
    assert_eq!(project["stars"]["achieved"], 2, "{report}");
    assert_eq!(project["stars"]["target"], 2, "{report}");
    let checks = project["checks"].as_array().unwrap();
    assert!(
        !checks.iter().any(|check| check["check"] == "action pins"),
        "{report}"
    );
    let violations = project["violations"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        !violations
            .iter()
            .any(|violation| violation["check"] == "ci_actions"),
        "{report}"
    );
    let skipped = project["checks_skipped"].as_u64().unwrap_or_default();
    assert!(skipped > 0, "{report}");
    assert_eq!(
        report["summary"]["checks_skipped"].as_u64(),
        Some(skipped),
        "{report}"
    );

    // The flag applies the same ceiling to a single scan, without editing the
    // profile's configuration.
    write(&dir.path().join(".lintlint.toml"), &config(""));
    let output = run(
        &[
            "scan",
            ".",
            "--format",
            "json",
            "--profile",
            "demo",
            "--target-level",
            "2",
        ],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    assert_eq!(project["status"], "pass", "{report}");
    assert_eq!(project["stars"]["target"], 2, "{report}");
    assert!(
        !project["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| check["check"] == "action pins"),
        "{report}"
    );
    assert!(
        project["checks_skipped"].as_u64().unwrap_or_default() > 0,
        "{report}"
    );
}

#[test]
fn profile_validate_rejects_an_out_of_range_star_target() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join(".lintlint.toml"),
        r#"
[profiles.demo]
star_target = 6
"#,
    );
    let output = run(&["profile", "validate"], dir.path());
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("star_target 6 must be between 1 and 5"),
        "stdout: {stdout}"
    );
}

#[test]
fn profile_validate_rejects_an_unknown_skipped_rule() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join(".lintlint.toml"),
        r#"
[profiles.demo]
skip_rules = ["no_such_rule"]
"#,
    );
    let output = run(&["profile", "validate"], dir.path());
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("skip_rules names unknown rule \"no_such_rule\""),
        "stdout: {stdout}"
    );
}

#[test]
fn profile_why_explains_each_detection_rule() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join(".lintlint.toml"),
        r#"
[profiles.cargo]
detect_all = ["Cargo.toml"]

[profiles.python]
detect_all = ["pyproject.toml"]
detect_any = ["setup.py", "setup.cfg"]

[profiles.fallback]
description = "catch-all"
"#,
    );
    write(
        &dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );

    let output = run(&["profile", "why", "."], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Selected: cargo"), "stdout: {stdout}");
    assert!(stdout.contains("cargo  selected"), "stdout: {stdout}");
    assert!(
        stdout.contains("detect_all: Cargo.toml present"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("python  no match"), "stdout: {stdout}");
    assert!(
        stdout.contains("detect_all: pyproject.toml missing"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("detect_any: none of [setup.py, setup.cfg] present"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("fallback  matched, not selected"),
        "stdout: {stdout}"
    );
}

#[test]
fn sarif_output_carries_rules_and_locations() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join(".lintlint.toml"), CONFIG);
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\nblack = 1\n",
    );

    let output = run(
        &["scan", ".", "--format", "sarif", "--profile", "demo"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["version"], "2.1.0");
    assert_eq!(report["runs"][0]["tool"]["driver"]["name"], "lintlint");

    let results = report["runs"][0]["results"].as_array().unwrap();
    assert!(!results.is_empty());
    for result in results {
        assert!(result["ruleId"].is_string());
        assert!(
            matches!(result["level"].as_str(), Some("error" | "warning" | "note")),
            "{result}"
        );
    }

    let rules = report["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    assert!(rules.iter().any(|rule| rule["id"] == "forbidden_tools"));

    let hit = results
        .iter()
        .find(|result| result["ruleId"] == "forbidden_tools")
        .expect("forbidden tool finding");
    let location = &hit["locations"][0]["physicalLocation"];
    assert!(
        location["artifactLocation"]["uri"]
            .as_str()
            .is_some_and(|uri| uri.ends_with("pyproject.toml")),
        "{location}"
    );
    assert!(location["region"]["startLine"].is_number(), "{location}");

    // Fingerprints are stable across runs, so alerts correlate instead of
    // reopening on every scan.
    let fingerprints: Vec<&Value> = results
        .iter()
        .map(|result| &result["partialFingerprints"]["lintlint/v1"])
        .collect();
    for fingerprint in &fingerprints {
        assert_eq!(fingerprint.as_str().unwrap().len(), 40, "{fingerprint}");
    }
    let output = run(
        &["scan", ".", "--format", "sarif", "--profile", "demo"],
        dir.path(),
    );
    let again: Value = serde_json::from_slice(&output.stdout).unwrap();
    let repeated: Vec<&Value> = again["runs"][0]["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| &result["partialFingerprints"]["lintlint/v1"])
        .collect();
    assert_eq!(fingerprints, repeated);
}

#[test]
fn explain_lists_rules_and_describes_one() {
    let dir = tempfile::tempdir().unwrap();

    let output = run(&["explain"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("RULE"), "stdout: {stdout}");
    assert!(stdout.contains("readme_badge"), "stdout: {stdout}");

    let output = run(&["explain", "readme_badge"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("star level: 4 (Audited)"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("--fix (badges)"), "stdout: {stdout}");
    assert!(
        stdout.contains("# lintlint-ignore: readme_badge -- <reason>"),
        "stdout: {stdout}"
    );

    let output = run(&["explain", "no_such_rule"], dir.path());
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown rule"), "stderr: {stderr}");
}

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

/// Validate the subset of JSON Schema used by the report schema. Keeping this
/// local avoids a validator dependency while still exercising required,
/// optional, typed and enum fields against real scan output.
fn validate_schema(value: &Value, schema: &Value, path: &str) {
    if let Some(constant) = schema.get("const") {
        assert_eq!(value, constant, "{path}: expected const {constant}");
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array) {
        assert!(
            options.contains(value),
            "{path}: {value} is not one of {options:?}"
        );
    }
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        let object = value
            .as_object()
            .unwrap_or_else(|| panic!("{path}: required fields need an object"));
        for key in required {
            let key = key.as_str().unwrap();
            assert!(
                object.contains_key(key),
                "{path}: missing required field {key}"
            );
        }
    }
    if let Some(kind) = schema.get("type").and_then(Value::as_str) {
        let matches = match kind {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "integer" => value.as_i64().is_some(),
            "boolean" => value.is_boolean(),
            other => panic!("{path}: unsupported schema type {other}"),
        };
        assert!(matches, "{path}: expected {kind}, got {value}");
    }
    if let Some(minimum) = schema.get("minimum").and_then(Value::as_i64) {
        assert!(
            value.as_i64().is_some_and(|number| number >= minimum),
            "{path}: {value} is below minimum {minimum}"
        );
    }
    if let (Some(object), Some(properties)) = (
        value.as_object(),
        schema.get("properties").and_then(Value::as_object),
    ) {
        for (key, child) in object {
            if let Some(child_schema) = properties.get(key) {
                validate_schema(child, child_schema, &format!("{path}.{key}"));
            }
        }
    }
    if let (Some(items), Some(item_schema)) = (value.as_array(), schema.get("items")) {
        for (index, item) in items.iter().enumerate() {
            validate_schema(item, item_schema, &format!("{path}[{index}]"));
        }
    }
}

fn set_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    // Windows has no executable bit, so the helper has nothing to do there.
    #[cfg(not(unix))]
    let _ = path;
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
    workspace_with(CONFIG)
}

fn workspace_with(config: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join(".lintlint.toml"), config);
    dir
}

/// The null device git can read as an empty configuration file. Git for
/// Windows treats `/dev/null` as a repository-relative path, so the test
/// helper names the Windows device instead.
#[cfg(windows)]
const NULL_DEVICE: &str = "NUL";
#[cfg(not(windows))]
const NULL_DEVICE: &str = "/dev/null";

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn git(args: &[&str], cwd: &Path) {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "lintlint")
        .env("GIT_AUTHOR_EMAIL", "lintlint@example.com")
        .env("GIT_COMMITTER_NAME", "lintlint")
        .env("GIT_COMMITTER_EMAIL", "lintlint@example.com")
        .env("GIT_CONFIG_GLOBAL", NULL_DEVICE)
        .env("GIT_CONFIG_SYSTEM", NULL_DEVICE)
        .output()
        .expect("failed to run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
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
fn workspace_report_max_depth_zero_covers_only_the_target() {
    let dir = workspace();
    compliant_project(&dir.path().join("alpha"));

    let output = run(
        &[
            "workspace-report",
            ".",
            "--max-depth",
            "0",
            "--profile",
            "demo",
            "--format",
            "json",
        ],
        dir.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let digest: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(digest["summary"]["projects"].as_u64(), Some(1), "{digest}");
    assert_eq!(digest["projects"][0]["root"], digest["target"], "{digest}");
}

#[test]
fn baseline_max_depth_zero_covers_only_the_target() {
    let dir = workspace();
    compliant_project(&dir.path().join("alpha"));

    let created = run(
        &[
            "baseline",
            ".",
            "--max-depth",
            "0",
            "--profile",
            "demo",
            "--output",
            "baseline.json",
        ],
        dir.path(),
    );
    assert_eq!(
        created.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&created.stderr)
    );
    let stored: Value =
        serde_json::from_str(&fs::read_to_string(dir.path().join("baseline.json")).unwrap())
            .unwrap();
    let projects: Vec<&str> = stored["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["project"].as_str().unwrap())
        .collect();
    assert!(!projects.is_empty(), "entries: {stored}");
    assert!(
        projects.iter().all(|project| project.is_empty()),
        "entries: {stored}"
    );
}

#[test]
fn max_depth_zero_scans_only_the_target_folder() {
    let dir = workspace();
    compliant_project(&dir.path().join("alpha"));

    let output = run(
        &[
            "scan",
            ".",
            "--max-depth",
            "0",
            "--profile",
            "demo",
            "--only",
            "hygiene",
            "--format",
            "json",
        ],
        dir.path(),
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 1, "report: {report}");
    assert_eq!(projects[0]["root"], report["target"], "report: {report}");

    // Without the override the walk descends into alpha's own project root.
    let output = run(
        &["scan", ".", "--profile", "demo", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 1, "report: {report}");
    assert!(
        projects[0]["root"].as_str().unwrap().ends_with("alpha"),
        "report: {report}"
    );
}

#[test]
fn several_targets_are_scanned_together() {
    let dir = workspace();
    compliant_project(&dir.path().join("alpha"));
    compliant_project(&dir.path().join("beta"));

    let output = run(&["scan", "alpha", "beta", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let roots: Vec<&str> = report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|project| project["root"].as_str().unwrap())
        .collect();
    assert_eq!(roots.len(), 2, "report: {report}");
    assert!(roots.iter().any(|root| root.ends_with("/alpha")));
    assert!(roots.iter().any(|root| root.ends_with("/beta")));
    assert!(report["target"].as_str().unwrap().contains(", "));
}

#[test]
fn overlapping_targets_report_each_project_once() {
    let dir = workspace();
    compliant_project(&dir.path().join("alpha"));

    let output = run(&["scan", ".", "alpha", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["projects"].as_array().unwrap().len(),
        1,
        "report: {report}"
    );
}

#[test]
fn baseline_covers_several_targets() {
    let dir = workspace();
    for name in ["alpha", "beta"] {
        let repo = dir.path().join(name);
        compliant_project(&repo);
        fs::remove_file(repo.join("LICENSE")).unwrap();
    }

    let created = run(
        &["baseline", "alpha", "beta", "--output", "baseline.json"],
        dir.path(),
    );
    assert_eq!(
        created.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&created.stderr)
    );

    let stored: Value =
        serde_json::from_str(&fs::read_to_string(dir.path().join("baseline.json")).unwrap())
            .unwrap();
    let projects: Vec<&str> = stored["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["project"].as_str().unwrap())
        .collect();
    assert!(projects.contains(&"alpha"), "entries: {stored}");
    assert!(projects.contains(&"beta"), "entries: {stored}");

    let scan = run(
        &[
            "scan",
            "alpha",
            "beta",
            "--baseline",
            "baseline.json",
            "--fail-on",
            "warn",
        ],
        dir.path(),
    );
    let stdout = String::from_utf8_lossy(&scan.stdout);
    assert_eq!(scan.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("(2 known violation(s) suppressed, 0 resolved)"),
        "stdout: {stdout}"
    );
}

#[test]
fn workspace_report_covers_several_targets() {
    let dir = workspace();
    compliant_project(&dir.path().join("alpha"));
    compliant_project(&dir.path().join("beta"));

    let output = run(
        &["workspace-report", "alpha", "beta", "--format", "json"],
        dir.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let digest: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(digest["summary"]["projects"].as_u64(), Some(2), "{digest}");
    assert!(
        digest["target"].as_str().unwrap().contains(", "),
        "{digest}"
    );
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
    assert!(stdout.contains("[FAIL]"), "stdout: {stdout}");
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

const DEPS_CONFIG: &str = r#"
[profiles.deps]
detect_all = ["Cargo.toml"]

[profiles.deps.checks]
require_lockfile = true
forbid_wildcard_deps = true
"#;

const PARITY_CONFIG: &str = r#"
[profiles.parity]
detect_all = ["pyproject.toml"]

[profiles.parity.checks]
check_ci_hook_parity = true
required_hook_stages = ["pre-push"]
"#;

const WORKSPACE_CONFIG: &str = r#"
[profiles.crate]
detect_all = ["Cargo.toml"]

[profiles.crate.checks]
check_workspace_deps = true
"#;

fn root_names(report: &Value) -> Vec<String> {
    report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|project| project["root"].as_str())
        .map(|root| {
            Path::new(root)
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn dependency_audit_flags_wildcards_and_lockfiles() {
    let dir = workspace_with(DEPS_CONFIG);
    let repo = dir.path().join("crate");
    write(
        &repo.join("Cargo.toml"),
        "[package]\nname = \"crate\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"*\"\n",
    );

    let output = run(&["scan", ".", "--only", "deps"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    assert!(
        stdout.contains("Dependency \"serde\" uses an unbounded version specifier: \"*\""),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("Missing lockfile"), "stdout: {stdout}");

    write(&repo.join("Cargo.lock"), "version = 3\n");
    write(&repo.join(".gitignore"), "Cargo.lock\n");

    let output = run(&["scan", ".", "--only", "deps"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("Lockfile is ignored by .gitignore: Cargo.lock"),
        "stdout: {stdout}"
    );
}

#[test]
fn workspace_members_must_inherit_workspace_dependencies() {
    let dir = workspace_with(WORKSPACE_CONFIG);
    let repo = dir.path().join("workspace");
    write(
        &repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.dependencies]\nserde = \"1.0\"\n",
    );
    write(
        &repo.join("crates/api/Cargo.toml"),
        "[package]\nname = \"api\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"0.9\"\n",
    );

    let output = run(&["scan", ".", "--only", "deps"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Workspace member pins \"serde\" to \"0.9\""),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("workspace = true"), "stdout: {stdout}");
}

#[test]
fn hook_ci_parity_and_action_hygiene() {
    let dir = workspace_with(PARITY_CONFIG);
    let repo = dir.path().join("web");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"web\"\n");
    write(
        &repo.join(".pre-commit-config.yaml"),
        "repos:\n  - repo: local\n    hooks:\n      - id: black\n        entry: black\n        language: system\n",
    );
    write(
        &repo.join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  lint:\n    runs-on: ubuntu-18.04\n    steps:\n      - uses: actions/checkout@main\n      - run: ruff check .\n",
    );

    let output = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("Hook/CI parity: \"black\" is configured in .pre-commit-config.yaml"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Hook/CI parity: \"ruff\" runs in CI"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Third-party action is not pinned: \"actions/checkout@main\""),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Deprecated runner label: \"ubuntu-18.04\""),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Hook stage \"pre-push\" is not registered"),
        "stdout: {stdout}"
    );
}

#[test]
fn sha_only_pins_reject_version_tags() {
    const CONFIG: &str = r#"
[profiles.secure]
detect_all = ["pyproject.toml"]

[profiles.secure.checks]
require_sha_pins = true
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("secure");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"secure\"\n",
    );
    write(
        &repo.join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683\n",
    );

    let output = run(
        &["scan", ".", "--only", "parity", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["sha_pin_mode"], "full-sha");
    let actions: Vec<&Value> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|violation| violation["check"] == "ci_actions")
        .collect();
    assert_eq!(actions.len(), 1, "report: {report}");
    assert!(
        actions[0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("not pinned to a commit SHA")
                && message.contains("actions/checkout@v4")),
        "report: {report}"
    );
}

#[test]
fn cli_sha_pin_override_applies_without_profile_setting() {
    const CONFIG: &str = r#"
[profiles.plain]
detect_all = ["pyproject.toml"]

[profiles.plain.checks]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("plain");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"plain\"\n",
    );
    write(
        &repo.join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683\n",
    );

    let output = run(
        &[
            "scan",
            ".",
            "--only",
            "parity",
            "--verbose",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("SHA pin mode: version tag or commit SHA (default)"),
        "stderr: {stderr}"
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["sha_pin_mode"], "tag-or-sha");
    assert!(
        report["projects"][0]["violations"]
            .as_array()
            .is_none_or(|violations| violations
                .iter()
                .all(|violation| violation["check"] != "ci_actions")),
        "report: {report}"
    );

    let output = run(
        &[
            "scan",
            ".",
            "--only",
            "parity",
            "--require-sha-pins",
            "--verbose",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("SHA pin mode: full commit SHA only (--require-sha-pins)"),
        "stderr: {stderr}"
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["sha_pin_mode"], "full-sha");
    let actions: Vec<&Value> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|violation| violation["check"] == "ci_actions")
        .collect();
    assert_eq!(actions.len(), 1, "report: {report}");
    assert!(
        actions[0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("not pinned to a commit SHA")
                && message.contains("actions/checkout@v4")),
        "report: {report}"
    );

    let output = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("SHA pins: version tag or commit SHA"),
        "stdout: {stdout}"
    );
    let output = run(
        &["scan", ".", "--only", "parity", "--require-sha-pins"],
        dir.path(),
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("SHA pins: full commit SHA only"),
        "stdout: {stdout}"
    );
}

#[test]
fn profile_name_separators_are_interchangeable() {
    const CONFIG: &str = r#"
[profiles.my-profile]
detect_all = ["pyproject.toml"]

[profiles.my-profile.checks]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"app\"\n");

    let output = run(
        &["scan", ".", "--profile", "my_profile", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["profile"], "my-profile");

    let output = run(&["profile", "list", "my_profile"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Profile: my-profile"), "stdout: {stdout}");
}

#[test]
fn ci_mode_skips_installed_hook_checks() {
    const CONFIG: &str = r#"
[profiles.ci]
detect_all = ["pyproject.toml"]

[profiles.ci.checks]
require_git = true
require_ci = true
require_installed_hooks = ["pre-commit"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("service");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"service\"\n",
    );
    fs::create_dir_all(repo.join(".git/hooks")).unwrap();

    let output = run(
        &["scan", ".", "--only", "hooks,ci", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let checks: Vec<&str> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["check"].as_str())
        .collect();
    assert!(checks.contains(&"git_hook"), "report: {report}");
    assert!(checks.contains(&"ci"), "report: {report}");

    let output = run(
        &[
            "scan", ".", "--only", "hooks,ci", "--ci", "--format", "json",
        ],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let checks: Vec<&str> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["check"].as_str())
        .collect();
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");
    assert!(checks.contains(&"ci"), "report: {report}");
    assert!(!checks.contains(&"git_hook"), "report: {report}");
}

#[test]
fn nested_projects_record_their_parent() {
    const CONFIG: &str = r#"
[profiles.workspace]
detect_all = [".git"]

[profiles.workspace.checks]

[profiles.crate]
detect_all = ["Cargo.toml"]

[profiles.crate.checks]
"#;
    let dir = workspace_with(CONFIG);
    let outer = dir.path().join("outer");
    write(&outer.join(".git/config"), "");
    write(
        &outer.join("inner/Cargo.toml"),
        "[package]\nname = \"inner\"\nversion = \"0.1.0\"\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2);

    let inner = projects
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/inner"))
        .expect("nested project missing");
    assert_eq!(inner["profile"], "crate");
    let parent = inner["parent"].as_str().expect("parent missing");
    assert!(parent.ends_with("/outer"), "parent: {parent}");
}

#[test]
fn inline_suppressions_accept_a_reasonless_annotation_unless_required() {
    let dir = workspace();
    let repo = dir.path().join("web-engine");
    compliant_project(&repo);
    write(
        &repo.join("ruff.toml"),
        "# lintlint-ignore: forbidden_tools -- tracked in issue 42\nblack = true\n",
    );

    let output = run(
        &["scan", ".", "--only", "tokens", "--format", "json"],
        dir.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["status"], "pass");
    assert_eq!(report["projects"][0]["suppressed"], 1);

    // A trailing annotation on the offending line suppresses it too.
    write(
        &repo.join("ruff.toml"),
        "black = true  # lintlint-ignore: forbidden_tools -- tracked in issue 42\n",
    );
    let output = run(
        &["scan", ".", "--only", "tokens", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["status"], "pass");
    assert_eq!(report["projects"][0]["suppressed"], 1);

    // Without a reason the annotation still suppresses: the profile does not
    // ask for one, so `require_suppression_reason` only adds a rule when set.
    write(
        &repo.join("ruff.toml"),
        "# lintlint-ignore: forbidden_tools\nblack = true\n",
    );
    let output = run(
        &["scan", ".", "--only", "tokens", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["status"], "pass");
    assert_eq!(report["projects"][0]["suppressed"], 1);

    // A profile that requires a reason rejects it.
    let strict = workspace_with(
        r#"
[profiles.demo]
detect_all = ["pyproject.toml"]

[profiles.demo.checks]
required_tools = ["uv", "ruff"]
forbidden_tools = ["black"]
require_suppression_reason = true
"#,
    );
    compliant_project(&strict.path().join("web-engine"));
    write(
        &strict.path().join("web-engine/ruff.toml"),
        "# lintlint-ignore: forbidden_tools\nblack = true\n",
    );
    let output = run(&["scan", ".", "--only", "tokens"], strict.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Invalid lintlint-ignore annotation"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("non-empty reason"), "stdout: {stdout}");
    assert!(
        stdout.contains("Forbidden tool detected: \"black\""),
        "stdout: {stdout}"
    );
}

#[test]
fn stale_annotations_are_reported() {
    const CONFIG: &str = r#"
[profiles.demo]
detect_all = ["pyproject.toml"]

[profiles.demo.checks]
forbidden_tools = ["black"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n# lintlint-ignore: forbidden_tools -- removed the dependency\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let stale = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|violation| violation["check"] == "suppression")
        .expect("missing stale annotation warning");
    assert!(
        stale["message"]
            .as_str()
            .unwrap()
            .contains("Stale lintlint-ignore annotation"),
        "report: {report}"
    );
    assert_eq!(stale["line"], 3, "report: {report}");

    let output = run(&["scan", "."], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Stale suppressions: 1 lintlint-ignore annotation(s) match no finding"),
        "stdout: {stdout}"
    );

    // A filtered scan cannot tell whether the missing rule ran, so it stays
    // quiet about annotations for checks outside the filter by default.
    let output = run(
        &["scan", ".", "--only", "deps", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        report["projects"][0]["violations"]
            .as_array()
            .is_none_or(|violations| violations
                .iter()
                .all(|violation| violation["check"] != "suppression")),
        "report: {report}"
    );

    // The explicit flag opts back in.
    let output = run(
        &[
            "scan",
            ".",
            "--only",
            "deps",
            "--report-stale-suppressions",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        report["projects"][0]["violations"]
            .as_array()
            .is_some_and(|violations| violations
                .iter()
                .any(|violation| violation["check"] == "suppression")),
        "report: {report}"
    );
}

#[test]
fn file_level_findings_are_not_suppressed_inline() {
    const CONFIG: &str = r#"
[profiles.demo]
detect_all = ["pyproject.toml"]

[profiles.demo.toml_sections]
"pyproject.toml" = ["tool.ruff"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n# lintlint-ignore: toml_sections -- tracked\n",
    );

    let output = run(
        &["scan", ".", "--only", "tokens", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        report["projects"][0]["suppressed"].is_null(),
        "report: {report}"
    );
    let violations = report["projects"][0]["violations"].as_array().unwrap();
    assert_eq!(violations.len(), 1, "report: {report}");
    assert_eq!(violations[0]["check"], "toml_sections", "report: {report}");
}

#[test]
fn a_missing_gitignore_is_not_reported_outside_a_repository() {
    const CONFIG: &str = r#"
[profiles.required]
detect_all = ["pyproject.toml"]

[profiles.required.checks]
required_files = [".gitignore"]

[profiles.hygiene]
detect_all = ["pyproject.toml"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"demo\"\n");

    // Both the required-files check and the hygiene fallback stay quiet when
    // the folder is not a git repository root.
    for profile in ["required", "hygiene"] {
        let output = run(
            &["scan", ".", "--profile", profile, "--format", "json"],
            dir.path(),
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        if let Some(violations) = report["projects"][0]["violations"].as_array() {
            assert!(
                violations.iter().all(|violation| {
                    !violation["message"]
                        .as_str()
                        .is_some_and(|message| message.contains(".gitignore"))
                }),
                "report: {report}"
            );
        }
    }
}

#[test]
fn baseline_command_records_and_suppresses_findings() {
    let dir = workspace();
    let repo = dir.path().join("web-engine");
    compliant_project(&repo);
    fs::remove_file(repo.join("LICENSE")).unwrap();

    let created = run(&["baseline", ".", "--output", "baseline.json"], dir.path());
    assert_eq!(
        created.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&created.stderr)
    );

    let stored: Value =
        serde_json::from_str(&fs::read_to_string(dir.path().join("baseline.json")).unwrap())
            .unwrap();
    let entries = stored["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "entries: {stored}");
    assert_eq!(entries[0]["project"], "web-engine");
    assert_eq!(entries[0]["check"], "required_files");

    let scan = run(
        &[
            "scan",
            ".",
            "--baseline",
            "baseline.json",
            "--fail-on",
            "warn",
        ],
        dir.path(),
    );
    let stdout = String::from_utf8_lossy(&scan.stdout);
    assert_eq!(scan.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("Baseline: baseline.json (1 known violation(s) suppressed, 0 resolved)"),
        "stdout: {stdout}"
    );

    write(&repo.join("LICENSE"), "MIT\n");
    let scan = run(&["scan", ".", "--baseline", "baseline.json"], dir.path());
    let stdout = String::from_utf8_lossy(&scan.stdout);
    assert!(stdout.contains("1 resolved"), "stdout: {stdout}");
}

#[test]
fn dirty_and_since_select_changed_projects() {
    if !git_available() {
        eprintln!("git is not available, skipping change selection test");
        return;
    }

    const CONFIG: &str = r#"
[profiles.crate]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    for name in ["clean", "stale", "dirty"] {
        let repo = dir.path().join(name);
        write(
            &repo.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        );
        write(&repo.join("src/lib.rs"), "pub fn version() -> u8 { 1 }\n");
        git(&["init", "-q"], &repo);
        git(&["add", "."], &repo);
        git(&["commit", "-qm", "one"], &repo);
    }

    // `.git/info/exclude` is repository metadata, not a tracked file: a
    // matching file must not count as an untracked change.
    let excluded = dir.path().join("excluded");
    write(
        &excluded.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    write(
        &excluded.join("src/lib.rs"),
        "pub fn version() -> u8 { 1 }\n",
    );
    git(&["init", "-q"], &excluded);
    git(&["add", "."], &excluded);
    git(&["commit", "-qm", "one"], &excluded);
    git(&["commit", "--allow-empty", "-qm", "two"], &excluded);
    write(&excluded.join(".git/info/exclude"), "*.log\n");
    write(&excluded.join("debug.log"), "noise\n");

    let clean = dir.path().join("clean");
    write(&clean.join("src/lib.rs"), "pub fn version() -> u8 { 22 }\n");
    git(&["add", "."], &clean);
    git(&["commit", "-qm", "two"], &clean);

    let stale = dir.path().join("stale");
    git(&["commit", "--allow-empty", "-qm", "two"], &stale);

    let dirty = dir.path().join("dirty");
    git(&["commit", "--allow-empty", "-qm", "two"], &dirty);
    write(
        &dirty.join("src/lib.rs"),
        "pub fn version() -> u8 { 333 }\n",
    );

    let output = run(
        &["scan", ".", "--dirty-only", "--format", "json"],
        dir.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(root_names(&report), vec!["dirty"]);

    let output = run(
        &["scan", ".", "--since", "HEAD~1", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(root_names(&report), vec!["clean", "dirty"]);

    let output = run(
        &["scan", ".", "--since", "HEAD~5", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(root_names(&report).len(), 4);
}

#[test]
fn github_script_inputs_are_checked_for_untrusted_interpolation() {
    let dir = workspace_with(CI_SECURITY_CONFIG);
    let repo = dir.path().join("scripted");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"scripted\"\n",
    );
    write(
        &repo.join(".github/workflows/comment.yml"),
        r#"on:
  pull_request_target:

permissions:
  contents: read

concurrency:
  group: ci
  cancel-in-progress: true

jobs:
  comment:
    runs-on: ubuntu-latest
    timeout-minutes: 5
    steps:
      - uses: actions/github-script@v7
        with:
          script: console.log("${{ github.event.pull_request.title }}")
"#,
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let checks: Vec<&str> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["check"].as_str())
        .collect();
    assert!(checks.contains(&"ci_injection"), "checks: {checks:?}");
}

const CI_SECURITY_CONFIG: &str = r#"
[profiles.secure]
detect_all = ["pyproject.toml"]

[profiles.secure.ci]
require_permissions = true
require_timeout_minutes = true
require_concurrency = true
forbid_pull_request_target = true
forbid_untrusted_expressions = true
forbid_continue_on_error = true
require_matrix_dimensions = ["os"]
"#;

#[test]
fn pull_request_target_reports_each_untrusted_context_line() {
    let dir = workspace_with(CI_SECURITY_CONFIG);
    let repo = dir.path().join("unsafe");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"unsafe\"\n",
    );
    write(
        &repo.join(".github/workflows/release.yml"),
        "on:\n  pull_request_target:\n\npermissions:\n  contents: read\n\nconcurrency:\n  group: ci\n  cancel-in-progress: true\n\njobs:\n  build:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n    steps:\n      - run: echo \"${{ github.event.pull_request.title }}\"  # lintlint-ignore: ci_pull_request_target -- reviewed\n\n      - run: echo \"${{ github.event.issue.title }}\"\n",
    );

    let output = run(
        &["scan", ".", "--only", "ci", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["suppressed"], 1, "report: {report}");
    let findings: Vec<&Value> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|violation| violation["check"] == "ci_pull_request_target")
        .collect();
    assert_eq!(findings.len(), 1, "report: {report}");
    assert_eq!(findings[0]["line"], 18, "report: {report}");

    let output = run(&["scan", ".", "--only", "ci"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout
            .matches("Workflow runs under `pull_request_target`")
            .count(),
        1,
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("(.github/workflows/release.yml:16) (+1 more on line 18)"),
        "stdout: {stdout}"
    );
}

#[test]
fn github_actions_security_checks() {
    let dir = workspace_with(CI_SECURITY_CONFIG);
    let repo = dir.path().join("unsafe");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"unsafe\"\n",
    );
    let workflow = repo.join(".github/workflows/release.yml");
    write(
        &workflow,
        r#"on:
  pull_request_target:

jobs:
  build:
    runs-on: ubuntu-latest
    continue-on-error: true
    steps:
      - uses: actions/checkout@v4
        with:
          ref: ${{ github.event.pull_request.head.sha }}
      - run: echo "${{ github.event.pull_request.title }}"
"#,
    );

    let output = run(&["scan", ".", "--only", "ci"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    for needle in [
        "does not declare `permissions`",
        "`pull_request_target`",
        "does not set `timeout-minutes`",
        "`continue-on-error`",
        "required dimension(s): os",
        "attacker-controlled",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in: {stdout}");
    }

    write(
        &workflow,
        r#"on:
  push:
    branches: [main]

permissions:
  contents: read

concurrency:
  group: ci-${{ github.ref }}
  cancel-in-progress: true

jobs:
  build:
    runs-on: ubuntu-latest
    timeout-minutes: 10
    strategy:
      matrix:
        os: [ubuntu-latest, windows-latest]
    steps:
      - uses: actions/checkout@v4
"#,
    );
    let output = run(&["scan", ".", "--only", "ci"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "stdout: {stdout}");
}

#[test]
fn workflow_structure_and_action_versions() {
    const CONFIG: &str = r#"
[profiles.ci]
detect_all = ["pyproject.toml"]

[profiles.ci.checks]
require_ci = true
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("ci");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"ci\"\n");
    write(
        &repo.join(".github/workflows/broken.yml"),
        "jobs:\n  lint:\n    steps: []\n",
    );
    write(
        &repo.join(".github/workflows/outdated.yml"),
        "on:\n  push:\n\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v2\n",
    );

    let output = run(&["scan", ".", "--only", "ci,parity"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    for needle in [
        "Workflow has no `on:` trigger",
        "does not set `runs-on`",
        "defines no steps",
        "Outdated action version: \"actions/checkout@v2\"",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in: {stdout}");
    }
}

const TOOLCHAIN_CONFIG: &str = r#"
[profiles.crate]
detect_all = ["Cargo.toml"]

[profiles.crate.checks]
check_toolchain_consistency = true

[profiles.py]
detect_all = ["pyproject.toml"]

[profiles.py.checks]
check_toolchain_consistency = true
"#;

#[test]
fn toolchain_pins_must_match_ci_versions() {
    let dir = workspace_with(TOOLCHAIN_CONFIG);

    let rust = dir.path().join("rusty");
    write(
        &rust.join("Cargo.toml"),
        "[package]\nname = \"rusty\"\nversion = \"0.1.0\"\nrust-version = \"1.85\"\n",
    );
    write(
        &rust.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.88.0\"\n",
    );
    write(
        &rust.join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  test:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        toolchain: [\"1.80\", \"1.90\"]\n    steps:\n      - uses: dtolnay/rust-toolchain@stable\n        with:\n          toolchain: ${{ matrix.toolchain }}\n",
    );

    let python = dir.path().join("py");
    write(
        &python.join("pyproject.toml"),
        "[project]\nname = \"py\"\nrequires-python = \">=3.11\"\n",
    );
    write(&python.join(".python-version"), "3.9\n");
    write(
        &python.join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/setup-python@v5\n        with:\n          python-version: \"3.10\"\n",
    );

    let output = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    for needle in [
        "CI installs Rust 1.80 but Cargo.toml requires rust-version 1.85",
        "CI installs Rust 1.90 but rust-toolchain pins 1.88.0",
        "CI installs Python 3.10 but pyproject.toml requires Python >=3.11",
        ".python-version pins Python 3.9 but pyproject.toml requires Python >=3.11",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in: {stdout}");
    }
}

const GO_JAVA_TOOLCHAIN_CONFIG: &str = r#"
[profiles.gopher]
detect_all = ["go.mod"]

[profiles.gopher.checks]
check_toolchain_consistency = true

[profiles.maven]
detect_all = ["pom.xml"]

[profiles.maven.checks]
check_toolchain_consistency = true
"#;

#[test]
fn go_and_java_toolchain_pins_must_match_ci_versions() {
    let dir = workspace_with(GO_JAVA_TOOLCHAIN_CONFIG);

    let go = dir.path().join("gopher");
    write(&go.join("go.mod"), "module example.com/app\n\ngo 1.23\n");
    write(&go.join(".go-version"), "1.22\n");
    write(
        &go.join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: actions/setup-go@v5\n        with:\n          go-version: \"1.22\"\n",
    );

    let java = dir.path().join("maven");
    write(
        &java.join("pom.xml"),
        "<project>\n  <properties>\n    <maven.compiler.release>21</maven.compiler.release>\n  </properties>\n</project>\n",
    );
    write(&java.join(".java-version"), "17\n");
    write(
        &java.join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: actions/setup-java@v4\n        with:\n          distribution: temurin\n          java-version: \"17\"\n",
    );

    let output = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    for needle in [
        "CI installs Go 1.22 but go.mod requires Go 1.23",
        ".go-version pins Go 1.22 but go.mod requires Go 1.23",
        "CI installs Java 17 but pom.xml targets Java 21",
        ".java-version pins Java 17 but pom.xml targets Java 21",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in: {stdout}");
    }
}

const GO_WORKSPACE_CONFIG: &str = r#"
[profiles.goworks]
detect_all = ["go.work"]

[profiles.goworks.checks]
required_tools = ["golangci-lint"]

[profiles.gopher]
detect_all = ["go.mod"]

[profiles.gopher.checks]
required_tools = ["golangci-lint"]
"#;

#[test]
fn go_work_directives_and_golangci_configuration_are_checked() {
    let dir = workspace_with(GO_WORKSPACE_CONFIG);

    let workspace = dir.path().join("workspace");
    write(
        &workspace.join("go.work"),
        "go 1.23\n\nuse (\n    ./app\n    ./missing\n    ./plain\n)\n",
    );
    write(
        &workspace.join("app/go.mod"),
        "module example.com/app\n\ngo 1.23\n",
    );
    fs::create_dir_all(workspace.join("plain")).unwrap();
    write(&workspace.join("Makefile"), "lint:\n\tgolangci-lint run\n");
    write(&workspace.join(".golangci.yml"), "version: \"2\"\n");

    let unconfigured = dir.path().join("unconfigured");
    write(
        &unconfigured.join("go.mod"),
        "module example.com/unconfigured\n\ngo 1.23\n",
    );
    write(
        &unconfigured.join("Makefile"),
        "lint:\n\tgolangci-lint run\n",
    );

    let output = run(&["scan", ".", "--only", "deps,tokens"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    for needle in [
        "go.work uses ./missing but the directory does not exist",
        "go.work uses ./plain but it has no go.mod",
        "Missing golangci-lint configuration: no .golangci.yml",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in: {stdout}");
    }
}

#[test]
fn builtin_ruby_profile_requires_the_bundler_lockfile_and_tools() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("Gemfile"),
        "source \"https://rubygems.org\"\n\ngem \"rubocop\"\ngem \"bundler-audit\"\n",
    );
    write(
        &dir.path().join("Gemfile.lock"),
        "GEM\n  remote: https://rubygems.org/\n  specs:\n    rubocop (1.66.0)\n",
    );
    write(
        &dir.path().join(".rubocop.yml"),
        "AllCops:\n  NewCops: enable\n",
    );
    // bundler-audit is the stack's advisory scanner, so it has to run, not
    // only appear in the Gemfile.
    write(
        &dir.path().join(".github/workflows/ci.yml"),
        "on: [push]\njobs:\n  audit:\n    runs-on: ubuntu-latest\n    steps:\n      - run: bundle exec bundler-audit check --update\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["profile"], "ruby", "{report}");
    assert_eq!(report["projects"][0]["status"], "pass", "{report}");

    let missing = tempfile::tempdir().unwrap();
    write(
        &missing.path().join("Gemfile"),
        "source \"https://rubygems.org\"\n\ngem \"rubocop\"\ngem \"bundler-audit\"\n",
    );
    let output = run(&["scan", ".", "--format", "json"], missing.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["status"], "fail", "{report}");
    let messages: Vec<&str> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["message"].as_str())
        .collect();
    assert!(
        messages.iter().any(
            |message| message.contains("Missing lockfile:") && message.contains("Gemfile.lock")
        ),
        "{messages:?}"
    );
}

const RUBY_TOOLCHAIN_CONFIG: &str = r#"
[profiles.gem]
detect_all = ["Gemfile"]

[profiles.gem.checks]
check_toolchain_consistency = true
"#;

#[test]
fn ruby_toolchain_pins_must_match_ci_versions() {
    let dir = workspace_with(RUBY_TOOLCHAIN_CONFIG);
    let repo = dir.path().join("gem");
    write(
        &repo.join("Gemfile"),
        "source \"https://rubygems.org\"\n\nruby \"3.3.1\"\n",
    );
    write(&repo.join(".ruby-version"), "3.2.2\n");
    write(
        &repo.join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ruby/setup-ruby@v1\n        with:\n          ruby-version: \"3.2.2\"\n",
    );

    let output = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    for needle in [
        "CI installs Ruby 3.2.2 but Gemfile requires Ruby 3.3.1",
        ".ruby-version pins Ruby 3.2.2 but Gemfile requires Ruby 3.3.1",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in: {stdout}");
    }
}

const JVM_WRAPPER_CONFIG: &str = r#"
[profiles.jvm]
detect_all = ["build.gradle.kts"]
"#;

#[test]
fn jvm_wrappers_must_pin_and_verify_their_distributions() {
    let dir = workspace_with(JVM_WRAPPER_CONFIG);

    let wrapper = dir.path().join("wrapper");
    write(
        &wrapper.join("build.gradle.kts"),
        "plugins { kotlin(\"jvm\") }\n",
    );
    write(&wrapper.join("gradlew"), "#!/bin/sh\n");
    write(
        &wrapper.join("gradle/wrapper/gradle-wrapper.properties"),
        "distributionUrl=http\\://services.gradle.org/distributions/gradle-8.10-bin.zip\n",
    );

    let locked = dir.path().join("locked");
    write(
        &locked.join("build.gradle.kts"),
        "dependencyLocking {\n    lockAllConfigurations()\n}\n",
    );

    let output = run(&["scan", ".", "--only", "parity,deps"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    for needle in [
        "downloads the distribution over an insecure URL",
        "does not verify the distribution checksum",
        "Gradle dependency locking is configured but no lockfile is committed",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in: {stdout}");
    }
}

const PREK_CONFIG: &str = r#"
[profiles.prek]
detect_all = ["pyproject.toml"]

[profiles.prek.checks]
require_prek = true
require_pre_commit_config = true
"#;

#[test]
fn prek_configuration_and_runner_are_checked() {
    let dir = workspace_with(PREK_CONFIG);
    let repo = dir.path().join("hooked");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"hooked\"\n",
    );
    write(
        &repo.join("prek.toml"),
        "[[repos]]\nrepo = \"https://github.com/astral-sh/ruff-pre-commit\"\nhooks = [{ id = \"ruff\" }]\n",
    );
    write(
        &repo.join(".pre-commit-config.yaml"),
        "repos:\n  - repo: local\n    hooks:\n      - id: ruff\n        entry: ruff check\n",
    );
    let hook = repo.join(".git/hooks/pre-commit");
    write(&hook, "#!/bin/sh\npre-commit run --all-files\n");
    set_executable(&hook);

    let output = run(&["scan", ".", "--only", "hooks"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    for needle in [
        "Multiple hook configurations found",
        "cannot read it",
        "has no `rev` pin",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in: {stdout}");
    }

    fs::remove_file(repo.join(".pre-commit-config.yaml")).unwrap();
    write(
        &repo.join("prek.toml"),
        "[[repos]]\nrepo = \"https://github.com/astral-sh/ruff-pre-commit\"\nrev = \"v0.8.4\"\nhooks = [{ id = \"ruff\" }]\n",
    );
    write(&hook, "#!/bin/sh\nprek run --all-files\n");
    let output = run(&["scan", ".", "--only", "hooks"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "stdout: {stdout}");
}

const GITLAB_CONFIG: &str = r#"
[profiles.gitlab]
detect_all = ["pyproject.toml"]

[profiles.gitlab.checks]
require_ci = true
check_ci_hook_parity = true

[profiles.gitlab.ci]
required_steps = ["pytest"]
"#;

#[test]
fn gitlab_ci_feeds_presence_steps_and_parity() {
    let dir = workspace_with(GITLAB_CONFIG);
    let repo = dir.path().join("service");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"service\"\n",
    );
    write(
        &repo.join(".pre-commit-config.yaml"),
        "repos:\n  - repo: local\n    hooks:\n      - id: ruff\n        entry: ruff check\n",
    );
    write(
        &repo.join(".gitlab-ci.yml"),
        "stages: [lint]\n\nlint:\n  stage: lint\n  before_script:\n    - uv sync\n  script:\n    - ruff check .\n    - pytest\n",
    );

    let ci = run(&["scan", ".", "--only", "ci"], dir.path());
    let stdout = String::from_utf8_lossy(&ci.stdout);
    assert_eq!(ci.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        !stdout.contains("Missing CI configuration"),
        "stdout: {stdout}"
    );
    assert!(
        !stdout.contains("Missing required CI step"),
        "stdout: {stdout}"
    );

    let parity = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&parity.stdout);
    assert_eq!(parity.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains(
            "Hook/CI parity: \"pytest\" runs in CI but is not configured in .pre-commit-config.yaml"
        ),
        "stdout: {stdout}"
    );
    assert!(
        !stdout.contains("Hook/CI parity: \"ruff\""),
        "stdout: {stdout}"
    );
}

const CIRCLECI_CONFIG: &str = r#"
[profiles.circle]
detect_all = ["pyproject.toml"]

[profiles.circle.checks]
require_ci = true
check_ci_hook_parity = true

[profiles.circle.ci]
required_steps = ["pytest"]
"#;

#[test]
fn circleci_pipelines_are_a_ci_source() {
    let dir = workspace_with(CIRCLECI_CONFIG);
    let repo = dir.path().join("service");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"service\"\n",
    );
    write(
        &repo.join(".pre-commit-config.yaml"),
        "repos:\n  - repo: local\n    hooks:\n      - id: ruff\n        entry: ruff check\n",
    );
    write(
        &repo.join(".circleci/config.yml"),
        "version: 2.1\n\njobs:\n  lint:\n    docker:\n      - image: cimg/python:3.12\n    steps:\n      - checkout\n      - run:\n          name: lint\n          command: ruff check .\n      - run: pytest\n\nworkflows:\n  main:\n    jobs: [lint]\n",
    );

    let ci = run(&["scan", ".", "--only", "ci"], dir.path());
    let stdout = String::from_utf8_lossy(&ci.stdout);
    assert_eq!(ci.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        !stdout.contains("Missing CI configuration"),
        "stdout: {stdout}"
    );
    assert!(
        !stdout.contains("Missing required CI step"),
        "stdout: {stdout}"
    );

    let parity = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&parity.stdout);
    assert_eq!(parity.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("Hook/CI parity: \"pytest\""),
        "stdout: {stdout}"
    );
    assert!(
        !stdout.contains("Hook/CI parity: \"ruff\""),
        "stdout: {stdout}"
    );
}

const BUILD_PARITY_CONFIG: &str = r#"
[profiles.jvm]
detect_all = ["pom.xml"]

[profiles.jvm.checks]
check_ci_hook_parity = true
"#;

#[test]
fn maven_build_files_feed_ci_parity() {
    let dir = workspace_with(BUILD_PARITY_CONFIG);
    let repo = dir.path().join("jvm");
    write(
        &repo.join("pom.xml"),
        "<project>\n  <build>\n    <plugins>\n      <plugin>\n        <artifactId>spotless-maven-plugin</artifactId>\n      </plugin>\n    </plugins>\n  </build>\n</project>\n",
    );
    write(
        &repo.join(".pre-commit-config.yaml"),
        "repos:\n  - repo: local\n    hooks:\n      - id: spotless\n        entry: mvn spotless:apply\n",
    );
    let workflow = repo.join(".github/workflows/ci.yml");
    write(
        &workflow,
        "on:\n  push:\n\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - run: mvn verify\n",
    );

    let output = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("Hook/CI parity: \"spotless\""),
        "stdout: {stdout}"
    );

    write(
        &workflow,
        "on:\n  push:\n\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - run: prettier --check .\n",
    );
    let output = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "Hook/CI parity: \"spotless\" is configured in .pre-commit-config.yaml but no CI configuration runs it"
        ),
        "stdout: {stdout}"
    );
}

const DETECT_TOOLS_CONFIG: &str = r#"
[profiles.modern]
detect_all = ["pyproject.toml"]
detect_tools = ["ruff"]

[profiles.modern.checks]
required_tools = ["ruff"]

[profiles.classic]
detect_all = ["pyproject.toml"]
detect_priority = 1

[profiles.classic.checks]
required_tools = ["black"]
"#;

#[test]
fn detect_tools_limits_a_profile_to_projects_that_configure_a_tool() {
    // The configuration a corpus run can use to rate projects outside the
    // ruff toolchain with the classic profile.
    let dir = workspace_with(DETECT_TOOLS_CONFIG);
    write(&dir.path().join(".git/config"), "");
    write(
        &dir.path().join("bare/pyproject.toml"),
        "[project]\nname = \"bare\"\n",
    );
    // requests configures ruff only in its hook configuration.
    write(
        &dir.path().join("hooked/pyproject.toml"),
        "[project]\nname = \"hooked\"\n",
    );
    write(
        &dir.path().join("hooked/.pre-commit-config.yaml"),
        "repos:\n  - repo: https://github.com/astral-sh/ruff-pre-commit\n    rev: v0.6.0\n    hooks:\n      - id: ruff\n",
    );
    // A comment naming ruff is not a ruff toolchain.
    write(
        &dir.path().join("commented/pyproject.toml"),
        "[project]\nname = \"commented\"\n# TODO: ruff\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let profile_of = |suffix: &str| {
        report["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|project| project["root"].as_str().unwrap().ends_with(suffix))
            .and_then(|project| project["profile"].as_str())
            .map(str::to_string)
    };
    assert_eq!(profile_of("/bare").as_deref(), Some("classic"), "{report}");
    assert_eq!(profile_of("/hooked").as_deref(), Some("modern"), "{report}");
    assert_eq!(
        profile_of("/commented").as_deref(),
        Some("classic"),
        "{report}"
    );

    // A member inherits the tools its repository root configures.
    write(
        &dir.path().join(".pre-commit-config.yaml"),
        "repos:\n  - repo: https://github.com/astral-sh/ruff-pre-commit\n    rev: v0.6.0\n    hooks:\n      - id: ruff\n",
    );
    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let bare = report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/bare"))
        .expect("bare project");
    assert_eq!(bare["profile"], "modern", "{report}");
}

#[test]
fn helper_scripts_do_not_make_a_language_project_a_shell_project() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = dir.path().join("tool");
    write(
        &crate_dir.join("Cargo.toml"),
        "[package]\nname = \"tool\"\nversion = \"0.1.0\"\n",
    );
    write(
        &crate_dir.join("scripts/release.sh"),
        "#!/bin/sh\necho release\n",
    );
    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let profile_of = |suffix: &str| {
        report["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|project| project["root"].as_str().unwrap().ends_with(suffix))
            .and_then(|project| project["profile"].as_str())
            .map(str::to_string)
    };
    assert_eq!(profile_of("/tool").as_deref(), Some("rust"), "{report}");

    // A tree of scripts and nothing else is still a shell project.
    let scripts = tempfile::tempdir().unwrap();
    write(
        &scripts.path().join("deploy.sh"),
        "#!/bin/bash\necho deploy\n",
    );
    let output = run(
        &["scan", ".", "--max-depth", "0", "--format", "json"],
        scripts.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["profile"], "shell", "{report}");
}

#[test]
fn builtin_python_profiles_require_their_tools_and_ban_setup_py() {
    for (profile, tool) in [("python-classic", "black"), ("python-mypy", "mypy")] {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir.path().join("pyproject.toml"),
            &format!(
                "[project]\nname = \"demo\"\ndependencies = [\"uv\", \"{tool}\"]\n\n[tool.uv]\n\n[tool.{tool}]\n"
            ),
        );
        write(
            &dir.path().join("setup.py"),
            "from setuptools import setup\n\nsetup()\n",
        );

        let output = run(
            &[
                "scan",
                ".",
                "--profile",
                profile,
                "--only",
                "tokens",
                "--format",
                "json",
            ],
            dir.path(),
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report["projects"][0]["profile"], profile,
            "report: {report}"
        );
        let forbidden = report["projects"][0]["violations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|violation| violation["check"] == "forbidden_files")
            .unwrap_or_else(|| panic!("missing setup.py finding for {profile}: {report}"));
        assert_eq!(
            forbidden["message"], "Forbidden file exists: setup.py",
            "report: {report}"
        );
    }
}

#[test]
fn builtin_python_profile_is_selected_from_pyproject_tools() {
    for (expected, tools) in [
        ("python-fast", vec!["ruff", "ty"]),
        ("python-classic", vec!["black", "pylint"]),
        ("python-mypy", vec!["mypy"]),
        // python-fast names more of these tools but forbids mypy.
        ("python-mypy", vec!["ruff", "mypy"]),
        // The modern toolchain is the default, ruff configured or not.
        ("python-fast", vec![]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let dependencies: Vec<String> = ["uv"]
            .iter()
            .chain(tools.iter())
            .map(|tool| format!("\"{tool}\""))
            .collect();
        let sections: String = tools
            .iter()
            .map(|tool| format!("\n[tool.{tool}]\n"))
            .collect();
        write(
            &dir.path().join("pyproject.toml"),
            &format!(
                "[project]\nname = \"demo\"\ndependencies = [{}]\n\n[tool.uv]\n{sections}",
                dependencies.join(", ")
            ),
        );

        let output = run(
            &["scan", ".", "--only", "tokens", "--format", "json"],
            dir.path(),
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report["projects"][0]["profile"], expected,
            "report: {report}"
        );
    }
}

#[test]
fn a_classic_python_project_is_shown_the_way_to_the_modern_toolchain() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\ndependencies = [\"black\", \"pylint\"]\n\n[tool.black]\n\n[tool.pylint]\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    assert_eq!(project["profile"], "python-classic", "{report}");
    let modernize = &project["modernize"];
    assert_eq!(modernize["profile"], "python-fast", "{report}");
    let replace: Vec<(String, String)> = modernize["replace"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["tool"].as_str().unwrap().to_string(),
                entry["with"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        replace,
        [
            ("black".to_string(), "ruff format".to_string()),
            ("pylint".to_string(), "ruff check".to_string()),
        ],
        "{report}"
    );
    let steps: Vec<&str> = modernize["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["message"].as_str().unwrap())
        .collect();
    assert!(
        steps.contains(&"Missing required tool: \"ruff\" not referenced in configuration"),
        "{steps:?}"
    );
    assert!(
        steps.contains(&"Forbidden tool detected: \"black\""),
        "{steps:?}"
    );
    // A finding the classic profile raises too is no step of the way.
    let current: Vec<&str> = project["violations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|violation| violation["message"].as_str().unwrap())
        .collect();
    assert!(
        steps.iter().all(|step| !current.contains(step)),
        "{steps:?} {current:?}"
    );

    let output = run(&["scan", "."], dir.path());
    let human = String::from_utf8_lossy(&output.stdout);
    assert!(human.contains("Modernize to python-fast"), "{human}");
    assert!(human.contains("black → ruff format"), "{human}");

    // A project already on the modern toolchain has nowhere to move to.
    let modern = tempfile::tempdir().unwrap();
    write(
        &modern.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[tool.ruff]\n",
    );
    let output = run(&["scan", ".", "--format", "json"], modern.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["profile"], "python-fast", "{report}");
    assert!(report["projects"][0]["modernize"].is_null(), "{report}");
}

#[test]
fn a_profile_must_modernize_to_a_defined_profile() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join(".lintlint.toml"),
        "[profiles.demo]\ndetect_all = [\"pyproject.toml\"]\n\n[profiles.demo.modernize]\nto = \"missing\"\n",
    );
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    );
    let output = run(&["scan", "."], dir.path());
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("profile \"demo\" modernizes to unknown profile \"missing\""),
        "{stderr}"
    );
}

#[test]
fn legacy_setup_py_only_projects_are_discovered_and_flagged() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("setup.py"),
        "from setuptools import setup\n\nsetup()\n",
    );

    let output = run(
        &["scan", ".", "--only", "tokens", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    assert_eq!(project["profile"], "python-legacy", "report: {report}");
    let messages: Vec<&str> = project["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["message"].as_str())
        .collect();
    assert!(
        messages.contains(&"Forbidden file exists: setup.py"),
        "report: {report}"
    );
    assert!(
        messages.contains(&"File missing: pyproject.toml"),
        "report: {report}"
    );
}

const INHERIT_CONFIG: &str = r#"
[profiles.base]
required_tools = ["uv", "base-only"]
forbidden_tools = ["autopep8"]
required_files = [".gitignore"]

[profiles.ext]
extends = ["base"]
detect_all = ["pyproject.toml"]
required_tools = ["ruff"]

[profiles.ext.inheritance]
required_tools_mode = "extend"

[profiles.rep]
extends = ["base"]
required_tools = ["ruff"]

[profiles.broken]
detect_all = ["*.toml"]
required_tools = ["ruff"]
forbidden_tools = ["ruff"]
"#;

#[test]
fn profile_inheritance_and_validation() {
    let dir = workspace_with(INHERIT_CONFIG);

    let extended = run(&["profile", "list", "ext"], dir.path());
    let stdout = String::from_utf8_lossy(&extended.stdout);
    assert_eq!(extended.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("uv, base-only, ruff"),
        "extend mode must append the child list: {stdout}"
    );
    assert!(stdout.contains("autopep8"), "stdout: {stdout}");

    let replaced = run(&["profile", "list", "rep"], dir.path());
    let stdout = String::from_utf8_lossy(&replaced.stdout);
    assert!(
        stdout.contains("required:     ruff"),
        "replace mode must drop the inherited tools: {stdout}"
    );
    assert!(!stdout.contains("base-only"), "stdout: {stdout}");

    let validated = run(&["profile", "validate"], dir.path());
    let stdout = String::from_utf8_lossy(&validated.stdout);
    assert_eq!(validated.status.code(), Some(1), "stdout: {stdout}");
    assert!(
        stdout.contains("is both required and forbidden"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("looks like a glob"), "stdout: {stdout}");
}

#[test]
fn inheritance_cycles_are_rejected() {
    const CONFIG: &str = r#"
[profiles.a]
extends = ["b"]

[profiles.b]
extends = ["a"]
"#;
    let dir = workspace_with(CONFIG);
    let output = run(&["profile", "validate"], dir.path());
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("inheritance cycle"), "stderr: {stderr}");
}

const FIX_CONFIG: &str = r##"
[profiles.fixable]
detect_all = ["pyproject.toml"]

[profiles.fixable.checks]
require_pre_commit_config = true
require_installed_hooks = ["pre-commit"]
required_files = ["README.md"]

[profiles.fixable.remediation]
allow_hook_install = true
allow_gitignore_append = true
gitignore_entries = [".venv/", "*.pyc"]
allow_templates = true

[profiles.fixable.remediation.templates]
"README.md" = "# demo\n"
"##;

#[test]
fn fix_plans_and_applies_only_enabled_actions() {
    let dir = workspace_with(FIX_CONFIG);
    let repo = dir.path().join("demo");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"demo\"\n");
    write(&repo.join(".pre-commit-config.yaml"), "repos: []\n");
    fs::create_dir_all(repo.join(".git/hooks")).unwrap();

    let output = run(
        &["scan", ".", "--fix", "--dry-run", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let actions: Vec<&str> = report["projects"][0]["fixes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|action| action["action"].as_str())
        .collect();
    for expected in ["hooks", "gitignore", "templates"] {
        assert!(actions.contains(&expected), "actions: {actions:?}");
    }
    assert_eq!(report["summary"]["fixes_applied"], 0);
    assert!(!repo.join(".gitignore").exists());
    assert!(!repo.join("README.md").exists());
    assert!(!repo.join(".git/hooks/pre-commit").exists());

    let hints: Vec<&str> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["hint"].as_str())
        .collect();
    assert!(
        hints.iter().any(|hint| hint.contains("prek install")),
        "hints: {hints:?}"
    );

    let output = run(
        &["scan", ".", "--fix", "--fix-only", "gitignore"],
        dir.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(repo.join(".gitignore").is_file());
    assert!(!repo.join("README.md").exists());
    assert!(!repo.join(".git/hooks/pre-commit").exists());
    let ignore = fs::read_to_string(repo.join(".gitignore")).unwrap();
    assert!(ignore.contains(".venv/"), "gitignore: {ignore}");

    // The hook and template are repaired; `.gitignore` was written by the
    // previous run, so the re-audited project passes.
    let output = run(
        &["scan", ".", "--fix", "--skip-fix", "gitignore"],
        dir.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(repo.join("README.md").is_file());
    assert_eq!(
        fs::read_to_string(repo.join("README.md")).unwrap(),
        "# demo\n"
    );
    let hook = repo.join(".git/hooks/pre-commit");
    assert!(hook.is_file());
    let shim = fs::read_to_string(&hook).unwrap();
    assert!(
        shim.contains("prek hook-impl")
            && shim.contains("--hook-type=pre-commit")
            && shim.contains("--config=.pre-commit-config.yaml"),
        "shim: {shim}"
    );
    // `run` would read the commit-msg file argument as a file to check.
    assert!(!shim.contains("run --hook-stage"), "shim: {shim}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&hook).unwrap().permissions().mode();
        assert!(mode & 0o111 != 0, "hook must be executable, mode {mode:o}");
    }
}

#[test]
fn workspace_report_scores_and_spots_drift() {
    const CONFIG: &str = r#"
[profiles.crate]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    for (name, channel) in [("alpha", "1.85.0"), ("beta", "1.85.0"), ("gamma", "1.70.0")] {
        let repo = dir.path().join(name);
        write(
            &repo.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        );
        write(
            &repo.join("rust-toolchain.toml"),
            &format!("[toolchain]\nchannel = \"{channel}\"\n"),
        );
    }

    let output = run(&["workspace-report", ".", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let digest: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(digest["schema_version"].as_u64(), Some(1));
    assert_eq!(digest["summary"]["projects"].as_u64(), Some(3));
    let drift = digest["drift"].as_array().unwrap();
    assert_eq!(drift.len(), 1, "digest: {digest}");
    assert_eq!(drift[0]["dimension"], "rust");

    let gamma = digest["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/gamma"))
        .unwrap();
    assert_eq!(gamma["drift"][0], "rust=1.70.0");
    assert!(digest["summary"]["average_score"].as_i64().unwrap() >= 0);
}

#[test]
fn workspace_report_detects_lockfile_and_ci_runtime_drift() {
    const CONFIG: &str = r#"
[profiles.node]
detect_all = ["package.json"]
"#;
    let dir = workspace_with(CONFIG);
    for (name, lockfile, node) in [
        ("alpha", "9.0", "20"),
        ("beta", "9.0", "20"),
        ("gamma", "6.0", "18"),
    ] {
        let repo = dir.path().join(name);
        write(&repo.join("package.json"), "{\"name\": \"demo\"}\n");
        write(
            &repo.join("pnpm-lock.yaml"),
            &format!("lockfileVersion: '{lockfile}'\n"),
        );
        write(
            &repo.join(".github/workflows/ci.yml"),
            &format!(
                "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/setup-node@v4\n        with:\n          node-version: {node}\n"
            ),
        );
    }

    let output = run(&["workspace-report", ".", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let digest: Value = serde_json::from_slice(&output.stdout).unwrap();
    let dimensions: Vec<&str> = digest["drift"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|dimension| dimension["dimension"].as_str())
        .collect();
    assert!(
        dimensions.contains(&"lockfile pnpm"),
        "drift: {dimensions:?}"
    );
    assert!(dimensions.contains(&"ci node"), "drift: {dimensions:?}");

    let gamma = digest["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/gamma"))
        .unwrap();
    let drift: Vec<&str> = gamma["drift"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(drift.contains(&"lockfile pnpm=6.0"), "drift: {drift:?}");
    assert!(drift.contains(&"ci node=18"), "drift: {drift:?}");
}

#[test]
fn workspace_report_follows_local_gitlab_includes() {
    const CONFIG: &str = r#"
[profiles.node]
detect_all = ["package.json"]
"#;
    let dir = workspace_with(CONFIG);
    for (name, node) in [("alpha", "20"), ("beta", "20"), ("gamma", "18")] {
        let repo = dir.path().join(name);
        write(&repo.join("package.json"), "{\"name\": \"demo\"}\n");
        write(
            &repo.join(".gitlab-ci.yml"),
            "include:\n  - local: .gitlab/ci/runtime.yml\n",
        );
        write(
            &repo.join(".gitlab/ci/runtime.yml"),
            "include:\n  - local: /gitlab/node.yml\n",
        );
        write(
            &repo.join("gitlab/node.yml"),
            &format!("image: node:{node}\n"),
        );
    }

    let output = run(&["workspace-report", ".", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let digest: Value = serde_json::from_slice(&output.stdout).unwrap();
    let dimensions: Vec<&str> = digest["drift"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|dimension| dimension["dimension"].as_str())
        .collect();
    assert!(dimensions.contains(&"ci node"), "drift: {dimensions:?}");

    let gamma = digest["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/gamma"))
        .unwrap();
    let drift: Vec<&str> = gamma["drift"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(drift.contains(&"ci node=18"), "drift: {drift:?}");
}

#[test]
fn workspace_report_follows_local_reusable_workflows() {
    const CONFIG: &str = r#"
[profiles.node]
detect_all = ["package.json"]
"#;
    let dir = workspace_with(CONFIG);
    for (name, python) in [("alpha", "3.12"), ("beta", "3.12"), ("gamma", "3.10")] {
        let repo = dir.path().join(name);
        write(&repo.join("package.json"), "{\"name\": \"demo\"}\n");
        write(
            &repo.join(".github/workflows/ci.yml"),
            "on: push\njobs:\n  lint:\n    uses: ./.github/workflows/reusable.yml\n",
        );
        write(
            &repo.join(".github/workflows/reusable.yml"),
            &format!(
                "on: workflow_call\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/setup-python@v5\n        with:\n          python-version: \"{python}\"\n"
            ),
        );
    }

    let output = run(&["workspace-report", ".", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let digest: Value = serde_json::from_slice(&output.stdout).unwrap();
    let dimensions: Vec<&str> = digest["drift"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|dimension| dimension["dimension"].as_str())
        .collect();
    assert!(dimensions.contains(&"ci python"), "drift: {dimensions:?}");

    let gamma = digest["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/gamma"))
        .unwrap();
    let drift: Vec<&str> = gamma["drift"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(drift.contains(&"ci python=3.10"), "drift: {drift:?}");
}

#[test]
fn builtin_profiles_split_hybrid_and_single_stack_projects() {
    let dir = tempfile::tempdir().unwrap();
    let hybrid = dir.path().join("hybrid");
    write(
        &hybrid.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[tool.ruff]\nline-length = 100\n",
    );
    write(
        &hybrid.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    write(
        &dir.path().join("py/pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    );
    write(
        &dir.path().join("rust/Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let profile_of = |suffix: &str| {
        report["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|project| project["root"].as_str().unwrap().ends_with(suffix))
            .and_then(|project| project["profile"].as_str())
            .map(str::to_string)
    };
    // A Python and Rust hybrid is audited by both stacks' profiles.
    let hybrid = profile_of("/hybrid").unwrap();
    let mut stacks: Vec<&str> = hybrid.split(", ").collect();
    stacks.sort_unstable();
    assert_eq!(stacks, ["python-fast", "rust"], "{report}");
    // The modern toolchain is the default Python profile.
    assert_eq!(profile_of("/py").as_deref(), Some("python-fast"));
    assert_eq!(profile_of("/rust").as_deref(), Some("rust"));
    assert!(
        report["projects"][0]["checks_run"].as_u64().unwrap() > 0,
        "a matched profile must run checks"
    );
}

#[cfg(unix)]
#[test]
fn non_executable_hook_is_flagged() {
    use std::os::unix::fs::PermissionsExt;

    let dir = workspace();
    let repo = dir.path().join("web-engine");
    compliant_project(&repo);
    let hook = repo.join(".git/hooks/pre-commit");
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o644)).unwrap();

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("not executable"), "stdout: {stdout}");
    assert!(stdout.contains("\"git_hook\""), "stdout: {stdout}");
}

#[test]
fn json_output_is_byte_identical_across_runs() {
    let dir = workspace();
    for name in ["alpha", "beta"] {
        let repo = dir.path().join(name);
        compliant_project(&repo);
        fs::remove_file(repo.join("LICENSE")).unwrap();
        write(
            &repo.join(".pre-commit-config.yaml"),
            "repos:\n  - repo: https://github.com/psf/black\n    hooks:\n      - id: black\n",
        );
    }

    let first = run(&["scan", ".", "--format", "json"], dir.path());
    let second = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(first.status.code(), second.status.code());
    assert_eq!(
        first.stdout, second.stdout,
        "JSON output must be byte-identical"
    );
}

#[test]
fn malformed_inputs_do_not_panic() {
    let dir = workspace();
    write(
        &dir.path().join("bad.toml"),
        "[profiles.demo\nrequired = [\n",
    );
    let output = run(&["scan", ".", "--config", "bad.toml"], dir.path());
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("lintlint:"), "stderr: {stderr}");
    assert!(!stderr.contains("panicked"), "stderr: {stderr}");

    let repo = dir.path().join("broken");
    write(&repo.join("pyproject.toml"), "project = [\n");
    write(&repo.join("Cargo.toml"), "[package\n");
    write(&repo.join("package.json"), "{not json");
    write(&repo.join(".pre-commit-config.yaml"), "repos: [oops\n");
    write(&repo.join(".github/workflows/ci.yml"), "jobs: [\n");

    let output = run(
        &["scan", ".", "--profile", "demo", "--format", "json"],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("panicked"), "stderr: {stderr}");
    assert!(output.status.code().is_some());
    assert!(serde_json::from_slice::<Value>(&output.stdout).is_ok());
}

#[cfg(unix)]
#[test]
fn broken_symlinks_do_not_panic() {
    use std::os::unix::fs::symlink;

    let dir = workspace();
    let repo = dir.path().join("web-engine");
    compliant_project(&repo);
    symlink(repo.join("missing"), repo.join("dangling")).unwrap();
    symlink(&repo, repo.join("loop")).unwrap();

    let output = run(&["scan", "."], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("panicked"), "stderr: {stderr}");
    assert!(output.status.code().is_some());
}

#[test]
fn json_schema_is_available() {
    let dir = workspace();
    let output = run(&["scan", ".", "--json-schema"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let schema: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        schema["properties"]["schema_version"]["const"].as_u64(),
        Some(1)
    );
}

#[test]
fn schema_accepts_reports_with_optional_fields_omitted() {
    const CONFIG: &str = r#"
[profiles.minimal]
detect_all = ["pyproject.toml"]

[profiles.minimal.checks]
"#;
    let dir = workspace_with(CONFIG);
    write(
        &dir.path().join("app/pyproject.toml"),
        "[project]\nname = \"app\"\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    for optional in [
        "description",
        "parent",
        "suppressed",
        "detail",
        "violations",
        "fixes",
    ] {
        assert!(
            project.get(optional).is_none(),
            "{optional} should be omitted: {report}"
        );
    }

    let output = run(&["scan", ".", "--json-schema"], dir.path());
    let schema: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project_schema = &schema["properties"]["projects"]["items"];
    let required = project_schema["required"].as_array().unwrap();
    assert!(
        !required.iter().any(|field| field == "sha_pin_mode"),
        "sha_pin_mode must stay optional: {required:?}"
    );
    validate_schema(&report, &schema, "$");

    // A consumer that does not know the newer optional field must still accept
    // the older document shape.
    let mut older = report.clone();
    older["projects"][0]
        .as_object_mut()
        .unwrap()
        .remove("sha_pin_mode");
    validate_schema(&older, &schema, "$");
}

#[test]
fn relative_scan_uses_the_config_from_an_ancestor() {
    const CONFIG: &str = r#"
[profiles.nested]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    let app = dir.path().join("app");
    write(
        &app.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    );

    // `scan` with no argument from a sub-directory: the ancestor config must
    // still be found instead of falling back to the built-in profiles.
    let output = run(&["scan", "--format", "json"], &app);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["profile"], "nested");
}

#[test]
fn dirty_only_counts_staged_changes() {
    if !git_available() {
        eprintln!("git is not available, skipping staged change test");
        return;
    }

    const CONFIG: &str = r#"
[profiles.crate]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("staged");
    write(
        &repo.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    write(&repo.join("src/lib.rs"), "pub fn version() -> u8 { 1 }\n");
    git(&["init", "-q"], &repo);
    git(&["add", "."], &repo);
    git(&["commit", "-qm", "one"], &repo);

    // Staged but not committed: the working tree matches the index stat data,
    // so only the index/HEAD tree comparison can see it.
    write(&repo.join("src/lib.rs"), "pub fn version() -> u8 { 2 }\n");
    git(&["add", "."], &repo);

    let output = run(
        &["scan", ".", "--dirty-only", "--format", "json"],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(root_names(&report), vec!["staged"]);
}

#[test]
fn since_reads_packed_remote_refs_and_rejects_unknown_refs() {
    if !git_available() {
        eprintln!("git is not available, skipping --since ref test");
        return;
    }

    const CONFIG: &str = r#"
[profiles.crate]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("repo");
    write(
        &repo.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    write(&repo.join("src/lib.rs"), "pub fn version() -> u8 { 1 }\n");
    git(&["init", "-q"], &repo);
    git(&["add", "."], &repo);
    git(&["commit", "-qm", "one"], &repo);
    write(&repo.join("src/lib.rs"), "pub fn version() -> u8 { 2 }\n");
    git(&["commit", "-qam", "two"], &repo);

    // A clone keeps origin/main only in packed-refs.
    git(&["update-ref", "refs/remotes/origin/main", "HEAD~1"], &repo);
    git(&["pack-refs", "--all", "--prune"], &repo);
    // Move the reachable objects into a pack as well, so this exercises the
    // seek-based pack reader rather than only loose objects.
    git(&["gc", "--aggressive", "--prune=now"], &repo);
    assert!(
        fs::read_dir(repo.join(".git/objects/pack"))
            .unwrap()
            .flatten()
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "pack")),
        "git gc did not create a pack file"
    );

    let output = run(
        &["scan", ".", "--since", "origin/main", "--format", "json"],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(root_names(&report), vec!["repo"]);

    // An abbreviated commit SHA resolves through loose objects.
    let packed = fs::read_to_string(repo.join(".git/packed-refs")).unwrap();
    let full = packed
        .lines()
        .find_map(|line| {
            let (sha, name) = line.split_once(' ')?;
            (name.trim() == "refs/remotes/origin/main").then(|| sha.to_string())
        })
        .unwrap();
    let short = &full[..7];
    let output = run(
        &["scan", ".", "--since", short, "--format", "json"],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(root_names(&report), vec!["repo"]);

    let output = run(
        &["scan", ".", "--since", "does-not-exist", "--format", "json"],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot resolve git ref"),
        "stderr: {stderr}"
    );
}

#[test]
fn baseline_keeps_matching_when_an_occurrence_count_changes() {
    const CONFIG: &str = r#"
[profiles.demo]
detect_all = ["pyproject.toml"]

[profiles.demo.checks]
forbidden_tools = ["black"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[tool.black]\n",
    );
    write(&repo.join(".gitignore"), ".venv/\n__pycache__/\n*.pyc\n");
    let created = run(&["baseline", ".", "--output", "baseline.json"], dir.path());
    assert_eq!(
        created.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&created.stderr)
    );

    // The additional occurrence matches the same baseline entry.
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[tool.black]\nline-length = 100\n\n[tool.black.extra]\n",
    );
    let output = run(&["scan", ".", "--baseline", "baseline.json"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("2 known violation(s) suppressed, 0 resolved"),
        "stdout: {stdout}"
    );
}

#[test]
fn each_forbidden_occurrence_is_suppressed_on_its_own_line() {
    const CONFIG: &str = r#"
[profiles.demo]
detect_all = ["pyproject.toml"]

[profiles.demo.checks]
forbidden_tools = ["black"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"demo\"\nblack = true\nblack = true  # lintlint-ignore: forbidden_tools -- tracked\n",
    );

    let output = run(
        &["scan", ".", "--only", "tokens", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["projects"][0]["suppressed"], 1, "report: {report}");
    let violations = report["projects"][0]["violations"].as_array().unwrap();
    assert_eq!(violations.len(), 1, "report: {report}");
    assert_eq!(violations[0]["line"], 3, "report: {report}");
}

#[test]
fn repeated_forbidden_tool_lines_are_grouped_in_the_human_report() {
    const CONFIG: &str = r#"
[profiles.demo]
detect_all = ["pyproject.toml"]

[profiles.demo.checks]
forbidden_tools = ["black"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(
        &repo.join("pyproject.toml"),
        "[project]\nname = \"demo\"\nblack = true\nblack = true  # lintlint-ignore: forbidden_tools -- tracked\n\nblack = true\n",
    );

    let output = run(&["scan", ".", "--only", "tokens"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    assert_eq!(stdout.matches("Forbidden tool detected").count(), 1);
    assert!(
        stdout
            .contains("Forbidden tool detected: \"black\" (pyproject.toml:3) (+1 more on line 6)"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("Suppressed: 1"), "stdout: {stdout}");

    // The machine-readable report keeps one finding per surviving line.
    let output = run(
        &["scan", ".", "--only", "tokens", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let violations = report["projects"][0]["violations"].as_array().unwrap();
    assert_eq!(violations.len(), 2, "report: {report}");
    assert_eq!(violations[0]["line"], 3, "report: {report}");
    assert_eq!(violations[1]["line"], 6, "report: {report}");
}

#[test]
fn job_level_permissions_satisfy_the_permission_check() {
    const CONFIG: &str = r#"
[profiles.ci]
detect_all = ["pyproject.toml"]

[profiles.ci.ci]
require_permissions = true
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"app\"\n");
    write(
        &repo.join(".github/workflows/ci.yml"),
        "on: push\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    permissions:\n      contents: read\n    steps:\n      - run: echo hi\n",
    );

    let output = run(
        &["scan", ".", "--only", "ci", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let violations = report["projects"][0]["violations"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let checks: Vec<&str> = violations
        .iter()
        .filter_map(|violation| violation["check"].as_str())
        .collect();
    assert!(!checks.contains(&"ci_permissions"), "checks: {checks:?}");
}

#[test]
fn hook_entries_satisfy_required_ci_steps_when_ci_runs_the_hook_manager() {
    const CONFIG: &str = r#"
[profiles.ci]
detect_all = ["pyproject.toml"]

[profiles.ci.ci]
required_steps = ["cargo clippy"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"app\"\n");
    write(
        &repo.join(".pre-commit-config.yaml"),
        "repos:\n  - repo: local\n    hooks:\n      - id: cargo-clippy\n        entry: cargo clippy --all-targets\n        language: system\n",
    );
    write(
        &repo.join(".github/workflows/ci.yml"),
        "on: push\njobs:\n  hooks:\n    runs-on: ubuntu-latest\n    steps:\n      - run: prek run --all-files\n",
    );

    let output = run(&["scan", ".", "--only", "ci"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("Missing required CI step"),
        "stdout: {stdout}"
    );
}

#[test]
fn settings_exclude_prunes_a_path_without_matching_directory_names() {
    const CONFIG: &str = r#"
[settings]
exclude = ["tests/fixtures"]

[profiles.crate]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    write(
        &dir.path().join("Cargo.toml"),
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\n",
    );
    write(
        &dir.path().join("tests/fixtures/demo/Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let roots = root_names(&report);
    assert_eq!(roots.len(), 1, "roots: {roots:?}");
    assert!(!roots.iter().any(|root| root == "fixtures"), "{roots:?}");
}

#[test]
fn default_profile_must_be_defined() {
    const CONFIG: &str = r#"
[settings]
default_profile = "missing"

[profiles.crate]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    write(
        &dir.path().join("app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    );

    let output = run(&["scan", "."], dir.path());
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("default_profile"), "stderr: {stderr}");

    let output = run(&["profile", "validate"], dir.path());
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("default_profile"), "stdout: {stdout}");
}

#[test]
fn strict_keeps_the_stricter_threshold() {
    const CONFIG: &str = r#"
[profiles.crate]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(
        &repo.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    );
    write(&repo.join(".gitignore"), "/target\n");
    // A stray file is an info-level finding; `--fail-on info` must fail even
    // though `--strict` used to raise the threshold to warnings.
    write(&repo.join(".DS_Store"), "junk\n");

    let output = run(&["scan", ".", "--strict", "--fail-on", "info"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
}

#[cfg(unix)]
#[test]
fn fix_does_not_write_through_a_symlink() {
    const CONFIG: &str = r#"
[profiles.fix]
detect_all = ["pyproject.toml"]

[profiles.fix.remediation]
allow_gitignore_append = true
gitignore_entries = [".venv/"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"app\"\n");
    let outside = dir.path().join("outside.txt");
    write(&outside, "keep\n");
    std::os::unix::fs::symlink(&outside, repo.join(".gitignore")).unwrap();

    let output = run(&["scan", ".", "--fix"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("symlink"), "stderr: {stderr}");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep\n");
    // A failed write is a failed run.
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn workspace_report_uses_the_default_branch_not_the_checked_out_one() {
    if !git_available() {
        eprintln!("git is not available, skipping default branch test");
        return;
    }
    const CONFIG: &str = r#"
[profiles.crate]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("repo");
    write(
        &repo.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    write(&repo.join("src/lib.rs"), "pub fn version() -> u8 { 1 }\n");
    git(&["init", "-q"], &repo);
    git(&["add", "."], &repo);
    git(&["commit", "-qm", "one"], &repo);
    git(&["branch", "-M", "main"], &repo);
    git(&["checkout", "-q", "-b", "feature/x"], &repo);
    write(
        &repo.join(".github/workflows/ci.yml"),
        "on:\n  push:\n    branches: [main]\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n",
    );
    write(
        &repo.join(".git/refs/remotes/origin/HEAD"),
        "ref: refs/remotes/origin/main\n",
    );

    let output = run(&["workspace-report", "."], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("no CI trigger for default branch"),
        "stdout: {stdout}"
    );
}

#[test]
fn fixed_findings_no_longer_fail_the_same_run() {
    const CONFIG: &str = r#"
[profiles.fix]
detect_all = ["pyproject.toml"]

[profiles.fix.checks]
required_files = [".gitignore"]

[profiles.fix.remediation]
allow_gitignore_append = true
gitignore_entries = [".venv/", "__pycache__/", "*.pyc"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"app\"\n");
    // `.gitignore` is only required at the repository root.
    fs::create_dir_all(repo.join(".git")).unwrap();

    // Before the fix the missing `.gitignore` is a warning-level finding, so
    // `--fail-on warn` fails; after the fix the run must re-audit and pass.
    let output = run(&["scan", ".", "--fix", "--fail-on", "warn"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("PASS"), "stdout: {stdout}");
    assert!(
        fs::read_to_string(repo.join(".gitignore"))
            .unwrap()
            .contains("__pycache__/"),
        "the fix was not written"
    );
    // The action stays in the report so it is clear what changed.
    assert!(
        stdout.contains("applied") || stdout.contains(".gitignore"),
        "stdout: {stdout}"
    );
}

#[test]
fn a_nested_config_applies_to_its_own_project() {
    const ROOT: &str = r#"
[profiles.outer]
detect_all = ["outer.txt"]
"#;
    const NESTED: &str = r#"
[profiles.inner]
detect_all = ["Cargo.toml"]

[profiles.inner.checks]
required_files = ["INNER.md"]
"#;
    let dir = workspace_with(ROOT);
    // The workspace profile only recognizes `outer.txt`; without per-project
    // resolution `inner` would be skipped instead of using its own profile.
    write(&dir.path().join("outer.txt"), "");
    write(&dir.path().join(".gitignore"), "target/\n");
    write(
        &dir.path().join("inner/Cargo.toml"),
        "[package]\nname = \"inner\"\n",
    );
    write(&dir.path().join("inner/INNER.md"), "# inner\n");
    write(&dir.path().join("inner/.gitignore"), "target/\n");
    write(&dir.path().join("inner/.lintlint.toml"), NESTED);

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let projects = report["projects"].as_array().unwrap();
    let inner = projects
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/inner"))
        .expect("inner project");
    assert_eq!(inner["profile"], "inner", "report: {report}");
    assert_eq!(inner["status"], "pass", "report: {report}");
}

#[test]
fn clear_inheritance_drops_the_parent_list() {
    const CONFIG: &str = r#"
[profiles.base]
required_tools = ["uv", "ruff"]

[profiles.empty]
extends = ["base"]
required_tools = []

[profiles.empty.inheritance]
required_tools_mode = "clear"
"#;
    let dir = workspace_with(CONFIG);
    let output = run(&["profile", "list", "empty"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("required:     -"), "stdout: {stdout}");
}

#[test]
fn a_missing_gitignore_is_reported_once() {
    const CONFIG: &str = r#"
[profiles.plain]
detect_all = ["pyproject.toml"]

[profiles.plain.checks]
required_files = [".gitignore"]
"#;
    let dir = workspace_with(CONFIG);
    write(
        &dir.path().join("app/pyproject.toml"),
        "[project]\nname = \"app\"\n",
    );
    // `.gitignore` is only required at the repository root.
    fs::create_dir_all(dir.path().join("app/.git")).unwrap();

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let violations = report["projects"][0]["violations"].as_array().unwrap();
    let gitignore: Vec<&Value> = violations
        .iter()
        .filter(|violation| {
            violation["message"]
                .as_str()
                .is_some_and(|message| message.contains(".gitignore"))
        })
        .collect();
    assert_eq!(gitignore.len(), 1, "report: {report}");
    assert_eq!(gitignore[0]["check"], "required_files", "report: {report}");
}

#[test]
fn a_missing_gitignore_is_only_reported_at_the_repository_root() {
    const CONFIG: &str = r#"
[profiles.packages]
detect_all = ["package.json"]

[profiles.packages.checks]
required_files = [".gitignore"]
"#;
    let dir = workspace_with(CONFIG);
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write(
        &dir.path().join("package.json"),
        "{\"name\": \"root\", \"private\": true}\n",
    );
    write(
        &dir.path().join("packages/shared/package.json"),
        "{\"name\": \"shared\"}\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let projects = report["projects"].as_array().unwrap();
    let missing_gitignore = |project: &Value| -> usize {
        project["violations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|violation| violation["message"] == "File missing: .gitignore")
            .count()
    };
    let root = projects
        .iter()
        .find(|project| project["parent"].is_null())
        .unwrap_or_else(|| panic!("missing root project: {report}"));
    let shared = projects
        .iter()
        .find(|project| {
            project["root"]
                .as_str()
                .is_some_and(|root| root.ends_with("/packages/shared"))
        })
        .unwrap_or_else(|| panic!("missing shared project: {report}"));

    assert_eq!(missing_gitignore(root), 1, "report: {report}");
    assert_eq!(missing_gitignore(shared), 0, "report: {report}");
}

#[test]
fn workspace_members_share_the_root_gitignore_entries() {
    const CONFIG: &str = r#"
[profiles.packages]
detect_any = ["package.json"]
"#;
    let dir = workspace_with(CONFIG);
    write(
        &dir.path().join("package.json"),
        "{\"name\": \"root\", \"private\": true, \"workspaces\": [\"packages/*\"]}\n",
    );
    write(&dir.path().join(".gitignore"), "node_modules/\n");
    write(
        &dir.path().join("packages/shared/package.json"),
        "{\"name\": \"shared\"}\n",
    );
    // A member's own `.gitignore` adds to the root's rules rather than
    // replacing them.
    write(
        &dir.path().join("packages/other/package.json"),
        "{\"name\": \"other\"}\n",
    );
    write(&dir.path().join("packages/other/.gitignore"), "dist/\n");

    let output = run(
        &["scan", ".", "--only", "hygiene", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 3, "report: {report}");
    for project in projects {
        assert_eq!(project["status"], "pass", "{}: {project}", project["root"]);
    }
}

#[test]
fn a_nested_project_reports_its_own_stray_files() {
    const CONFIG: &str = r#"
[profiles.any]
detect_any = ["Cargo.toml", "pyproject.toml"]
"#;
    let dir = workspace_with(CONFIG);
    write(
        &dir.path().join("outer/Cargo.toml"),
        "[package]\nname = \"outer\"\nversion = \"0.1.0\"\n",
    );
    write(&dir.path().join("outer/.gitignore"), "/target\n");
    write(
        &dir.path().join("outer/child/pyproject.toml"),
        "[project]\nname = \"child\"\n",
    );
    write(
        &dir.path().join("outer/child/.gitignore"),
        ".venv/\n__pycache__/\n*.pyc\n",
    );
    write(&dir.path().join("outer/child/.DS_Store"), "junk\n");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let projects = report["projects"].as_array().unwrap();
    let strays = |root: &str| -> usize {
        let project = projects
            .iter()
            .find(|project| project["root"].as_str().unwrap().ends_with(root))
            .unwrap_or_else(|| panic!("missing project {root}: {report}"));
        let violations = project["violations"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        violations
            .iter()
            .filter(|violation| {
                violation["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("stray"))
            })
            .count()
    };
    assert_eq!(strays("/outer/child"), 1, "report: {report}");
    assert_eq!(strays("/outer"), 0, "report: {report}");
}

#[test]
fn required_steps_match_commands_not_step_names() {
    const CONFIG: &str = r#"
[profiles.ci]
detect_all = ["pyproject.toml"]

[profiles.ci.ci]
required_steps = ["cargo clippy"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"app\"\n");
    let workflow = |command: &str| {
        format!(
            "on: push\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - name: cargo clippy\n        run: {command}\n"
        )
    };

    // A step *named* after the tool does not run it.
    write(
        &repo.join(".github/workflows/ci.yml"),
        &workflow("echo skip"),
    );
    let named_only = run(&["scan", ".", "--only", "ci"], dir.path());
    let stdout = String::from_utf8_lossy(&named_only.stdout);
    assert_eq!(named_only.status.code(), Some(1), "stdout: {stdout}");
    assert!(
        stdout.contains("Missing required CI step: \"cargo clippy\""),
        "stdout: {stdout}"
    );

    // The command itself does.
    write(
        &repo.join(".github/workflows/ci.yml"),
        &workflow("cargo clippy --all-targets"),
    );
    let runs = run(&["scan", ".", "--only", "ci"], dir.path());
    let stdout = String::from_utf8_lossy(&runs.stdout);
    assert_eq!(runs.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        !stdout.contains("Missing required CI step"),
        "stdout: {stdout}"
    );
}

#[test]
fn reusable_workflows_must_be_pinned() {
    const CONFIG: &str = r#"
[profiles.ci]
detect_all = ["pyproject.toml"]
"#;
    let dir = workspace_with(CONFIG);
    let repo = dir.path().join("app");
    write(&repo.join("pyproject.toml"), "[project]\nname = \"app\"\n");
    let workflow = |reference: &str| {
        format!(
            "on: push\njobs:\n  shared:\n    uses: org/repo/.github/workflows/lint.yml@{reference}\n"
        )
    };

    write(&repo.join(".github/workflows/ci.yml"), &workflow("main"));
    let floating = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&floating.stdout);
    assert_eq!(floating.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains(
            "Reusable workflow is not pinned: \"org/repo/.github/workflows/lint.yml@main\""
        ),
        "stdout: {stdout}"
    );

    // A tag is not a commit SHA, so the tier also reports it: pin the SHA.
    write(
        &repo.join(".github/workflows/ci.yml"),
        &workflow("11bd71901bbe5b1630ceea73d27597364c9af683"),
    );
    let pinned = run(&["scan", ".", "--only", "parity"], dir.path());
    let stdout = String::from_utf8_lossy(&pinned.stdout);
    assert_eq!(pinned.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        !stdout.contains("Reusable workflow is not pinned"),
        "stdout: {stdout}"
    );

    // The same reference in two jobs must report each line once, not the
    // first line twice.
    write(
        &repo.join(".github/workflows/ci.yml"),
        "on: push\njobs:\n  first:\n    uses: org/repo/.github/workflows/lint.yml@main\n  second:\n    uses: org/repo/.github/workflows/lint.yml@main\n",
    );
    let repeated = run(
        &["scan", ".", "--only", "parity", "--format", "json"],
        dir.path(),
    );
    let report: Value = serde_json::from_slice(&repeated.stdout).unwrap();
    let lines: Vec<u64> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|violation| {
            violation["message"]
                .as_str()
                .is_some_and(|message| message.starts_with("Reusable workflow is not pinned"))
        })
        .filter_map(|violation| violation["line"].as_u64())
        .collect();
    assert_eq!(lines.len(), 2, "report: {report}");
    assert_ne!(lines[0], lines[1], "report: {report}");
}

#[test]
fn an_explicit_config_overrides_nested_configs() {
    const ROOT: &str = r#"
[profiles.outer]
detect_all = ["outer.txt"]
"#;
    const NESTED: &str = r#"
[profiles.inner]
detect_all = ["Cargo.toml"]

[profiles.inner.checks]
required_files = ["INNER.md"]
"#;
    const EXPLICIT: &str = r#"
[profiles.explicit]
detect_any = ["outer.txt", "Cargo.toml"]

[profiles.explicit.checks]
required_files = ["EXPLICIT.md"]
"#;
    let dir = workspace_with(ROOT);
    write(&dir.path().join("explicit.toml"), EXPLICIT);
    write(&dir.path().join("outer.txt"), "");
    write(
        &dir.path().join("inner/Cargo.toml"),
        "[package]\nname = \"inner\"\nversion = \"0.1.0\"\n",
    );
    write(&dir.path().join("inner/INNER.md"), "# inner\n");
    write(&dir.path().join("inner/.lintlint.toml"), NESTED);

    let output = run(
        &["scan", ".", "--config", "explicit.toml", "--format", "json"],
        dir.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let projects = report["projects"].as_array().unwrap();
    let inner = projects
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/inner"))
        .expect("inner project");
    assert_eq!(inner["profile"], "explicit", "report: {report}");
    let messages: Vec<&str> = inner["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["message"].as_str())
        .collect();
    assert!(
        messages
            .iter()
            .any(|message| message.contains("EXPLICIT.md")),
        "report: {report}"
    );
    assert!(
        !messages.iter().any(|message| message.contains("INNER.md")),
        "report: {report}"
    );
}

#[test]
fn workspace_members_use_the_workspace_ci_tools_and_lockfile() {
    const CONFIG: &str = r#"
[profiles.crate]
detect_any = ["Cargo.toml"]

[profiles.crate.checks]
require_ci = true
require_lockfile = true
required_tools = ["cargo clippy"]
"#;
    let dir = workspace_with(CONFIG);
    write(
        &dir.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/app\"]\n",
    );
    write(&dir.path().join(".gitignore"), "/target\n");
    write(&dir.path().join("Cargo.lock"), "# lockfile\n");
    write(
        &dir.path().join(".github/workflows/ci.yml"),
        "on: push\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo clippy --all-targets\n",
    );
    write(
        &dir.path().join(".pre-commit-config.yaml"),
        "repos:\n  - repo: local\n    hooks:\n      - id: clippy\n        entry: cargo clippy\n        language: system\n",
    );
    write(
        &dir.path().join("crates/app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1\"\n",
    );
    write(&dir.path().join("crates/app/.gitignore"), "/target\n");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2, "report: {report}");
    for project in projects {
        assert_eq!(project["status"], "pass", "report: {report}");
    }
    let member = projects
        .iter()
        .find(|project| {
            project["root"]
                .as_str()
                .is_some_and(|root| root.ends_with("/crates/app"))
        })
        .expect("member project");
    assert!(
        member["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("CI inherited from")),
        "report: {report}"
    );
}

#[test]
fn sub_projects_inherit_ci_and_tools_from_a_plain_repository_root() {
    const CONFIG: &str = r#"
[profiles.crate]
detect_any = ["Cargo.toml"]

[profiles.crate.checks]
require_ci = true
required_tools = ["cargo fmt", "cargo clippy"]
"#;
    let dir = workspace_with(CONFIG);
    // The repository root has no manifest of its own, so discovery finds only
    // the sub-project; its CI and tool configuration still cover that project.
    fs::create_dir_all(dir.path().join(".git/hooks")).unwrap();
    write(&dir.path().join(".gitignore"), "/target\n");
    write(
        &dir.path().join(".github/workflows/ci.yml"),
        "on: push\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo fmt --check && cargo clippy --all-targets\n",
    );
    write(
        &dir.path().join("pipeline/Cargo.toml"),
        "[package]\nname = \"pipeline\"\nversion = \"0.1.0\"\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let pipeline = report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/pipeline"))
        .expect("pipeline project");
    assert_eq!(pipeline["status"], "pass", "report: {report}");
}

#[test]
fn monorepo_members_use_the_root_hook_configuration() {
    const CONFIG: &str = r#"
[profiles.py]
detect_any = ["pyproject.toml"]

[profiles.py.checks]
require_pre_commit_config = true
require_installed_hooks = ["pre-commit"]
require_ci = true
check_ci_hook_parity = true
required_hook_stages = ["pre-commit"]

[profiles.py.ci]
required_steps = ["ruff check"]
"#;
    let dir = workspace_with(CONFIG);
    // A root remote hook whose id is the only thing the hook configuration
    // names; its command lives in the hook repository.
    write(
        &dir.path().join(".pre-commit-config.yaml"),
        "repos:\n  - repo: https://github.com/astral-sh/ruff-pre-commit\n    rev: v0.6.9\n    hooks:\n      - id: ruff-check\n",
    );
    write(
        &dir.path().join(".github/workflows/ci.yml"),
        "on: push\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - run: pre-commit run --all-files\n",
    );
    let hook = dir.path().join(".git/hooks/pre-commit");
    write(&hook, "#!/bin/sh\npre-commit run --all-files\n");
    set_executable(&hook);
    for member in ["svc-a", "svc-b"] {
        write(
            &dir.path().join(member).join("pyproject.toml"),
            &format!("[project]\nname = \"{member}\"\nversion = \"0.1.0\"\n"),
        );
    }

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    for member in ["svc-a", "svc-b"] {
        let project = report["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|project| project["root"].as_str().unwrap().ends_with(member))
            .unwrap_or_else(|| panic!("{member} project missing: {report}"));
        assert_eq!(project["status"], "pass", "report: {report}");
    }
}

#[test]
fn npm_workspace_members_use_the_root_lockfile() {
    const CONFIG: &str = r#"
[profiles.node]
detect_any = ["package.json"]

[profiles.node.checks]
require_lockfile = true
"#;
    let dir = workspace_with(CONFIG);
    write(
        &dir.path().join("package.json"),
        "{\n  \"name\": \"root\",\n  \"private\": true,\n  \"workspaces\": [\"packages/*\"],\n  \"dependencies\": { \"typescript\": \"5.0.0\" }\n}\n",
    );
    write(&dir.path().join("package-lock.json"), "{}\n");
    write(
        &dir.path().join("packages/ui/package.json"),
        "{\n  \"name\": \"ui\",\n  \"dependencies\": { \"react\": \"18.0.0\" }\n}\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let ui = report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["root"].as_str().unwrap().ends_with("/packages/ui"))
        .expect("ui project");
    let messages: Vec<String> = ui["violations"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|violation| violation["message"].as_str().map(str::to_string))
        .collect();
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("Missing lockfile")),
        "report: {report}"
    );
}

#[test]
fn vendor_and_patch_directories_are_not_scanned() {
    const CONFIG: &str = r#"
[profiles.crate]
detect_all = ["Cargo.toml"]
"#;
    let dir = workspace_with(CONFIG);
    write(
        &dir.path().join("Cargo.toml"),
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\n",
    );
    write(&dir.path().join(".gitignore"), "/target\n");
    // `cargo vendor` writes this next to each vendored manifest.
    write(
        &dir.path().join("Cargo.toml.orig"),
        "[package]\nname = \"root\"\n",
    );
    write(
        &dir.path().join("vendor/dep/Cargo.toml"),
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n",
    );
    write(
        &dir.path().join("patches/fix/Cargo.toml"),
        "[package]\nname = \"fix\"\nversion = \"0.1.0\"\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["projects"].as_array().unwrap().len(),
        1,
        "report: {report}"
    );
    assert!(
        !report.to_string().contains("stray"),
        "Cargo.toml.orig is not a stray file: {report}"
    );
}

#[test]
fn a_project_matching_several_profiles_lists_each_finding_once() {
    // No config of its own, so the built-in `repo`, `rust` and `shell`
    // profiles are the ones that match this folder.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("everything");
    write(&root.join("Cargo.toml"), "[package]\nname = \"demo\"\n");
    write(&root.join("script.sh"), "#!/bin/sh\necho hi\n");
    std::fs::create_dir_all(root.join(".git")).unwrap();

    let output = run(&["scan", "."], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let star_blockers = stdout
        .lines()
        .filter(|line| line.contains("[1-Star Check]") && line.contains("Missing license"))
        .count();
    assert_eq!(star_blockers, 1, "{stdout}");
    assert!(stdout.contains("(repo)"), "{stdout}");
    // The human finding names the level it blocks, like the HTML table.
    assert!(stdout.contains("[1★ Base]"), "{stdout}");

    run(&["scan", ".", "--html", "report.html"], dir.path());
    let page = std::fs::read_to_string(dir.path().join("report.html")).unwrap();
    assert_eq!(
        page.matches("<td><code>license_compliance</code></td>")
            .count(),
        1,
        "one finding row for the merged project"
    );
    let row = page
        .split("<td><code>license_compliance</code></td>")
        .nth(1)
        .expect("license finding row");
    let row = row.split("</tr>").next().unwrap();
    assert!(row.contains("<span class=\"tag\">repo"), "{row}");
}

#[test]
fn check_levels_lists_every_check_with_its_level() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["scan", ".", "--check-levels"], dir.path());
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let levels: Vec<&str> = stdout.lines().skip(1).collect();
    for (level, tier, check) in [
        (1, "Base", "git repository"),
        (2, "Wired", "pre-commit"),
        (3, "Hardened", "toolchain"),
        (3, "Hardened", "hermetic"),
        (2, "Wired", "required tool"),
        (3, "Hardened", "required tool \"cargo clippy\""),
        (3, "Hardened", "required tool \"bandit\""),
        (3, "Hardened", "required tool \"gitleaks\""),
        (3, "Hardened", "workflow step \"bandit\""),
        (3, "Hardened", "gitleaks"),
        (4, "Audited", "secret scanner"),
        (5, "Sealed", "security policy"),
    ] {
        assert!(
            levels.iter().any(|line| {
                line.starts_with(&format!("{level}  {tier}")) && line.ends_with(check)
            }),
            "missing {level} {tier} {check} in {stdout}"
        );
    }
}

#[test]
fn html_report_has_a_synthesis_and_expandable_details() {
    let dir = workspace();
    let repo = dir.path().join("web-engine");
    compliant_project(&repo);
    fs::remove_file(repo.join("LICENSE")).unwrap();

    let output = run(&["scan", ".", "--html", "out/report.html"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("[FAIL]"), "stdout: {stdout}");

    let html = fs::read_to_string(dir.path().join("out/report.html")).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
    assert!(
        html.contains("<details class=\"project\" data-status="),
        "{html}"
    );
    assert!(html.contains("<div class=\"logo\""), "{html}");
    assert!(html.contains("Linting your linters."), "{html}");
    assert!(html.contains("id=\"theme-toggle\""), "{html}");
    assert!(html.contains("id=\"theme-reset\""), "{html}");
    assert!(html.contains("@font-face"), "{html}");
    assert_eq!(html.matches("data:font/woff2;base64,").count(), 4, "{html}");
    assert!(html.len() < 400_000, "report is {} bytes", html.len());
    assert!(html.contains("<summary>"), "{html}");
    assert!(html.contains("web-engine"), "{html}");
    assert!(html.contains("1 warning"), "{html}");
    assert!(html.contains("File missing: LICENSE"), "{html}");
}

#[test]
fn html_report_shows_the_star_rating() {
    const CONFIG: &str = r#"
[profiles.starred]
detect_all = ["pyproject.toml"]
default_star_target = 2

[profiles.starred.stars.1]
required_files = ["README.md"]

[profiles.starred.stars.2]
required_files = ["LICENSE"]
"#;
    let dir = workspace_with(CONFIG);
    compliant_project(&dir.path().join("web-engine"));

    let output = run(&["scan", ".", "--html", "report.html"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let html = fs::read_to_string(dir.path().join("report.html")).unwrap();
    assert!(html.contains("class=\"stars\""), "{html}");
    assert!(html.contains("2 of 2 stars (Wired)"), "{html}");
    assert!(html.contains("★★☆☆☆"), "{html}");
}

#[test]
fn a_check_shared_by_two_profiles_keeps_its_findings_once_merged() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write(&dir.path().join(".git/config"), "");
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[tool.ruff]\n",
    );
    write(&dir.path().join("LICENSE"), "All rights reserved.\n");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let project = &report["projects"][0];
    assert_eq!(project["profile"], "python-fast, repo", "{report}");
    let license = project["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["check"] == "license compliance")
        .unwrap_or_else(|| panic!("no license check: {report}"));
    // Both profiles run the check: the merged outcome keeps the finding and
    // names both, so it still caps the rating at Base.
    assert_eq!(license["profile"], "python-fast, repo", "{license}");
    assert_eq!(license["findings"], 1, "{license}");
    assert!(
        license["details"][0]
            .as_str()
            .is_some_and(|detail| detail.contains("not recognised")),
        "{license}"
    );
    assert_eq!(project["stars"]["achieved"], 0, "{report}");
}

#[test]
fn builtin_javascript_profile_is_selected_from_its_tools() {
    for (expected, dev_dependencies, extra) in [
        ("node", "\"@biomejs/biome\": \"2.0.0\"", None),
        ("node", "\"oxlint\": \"1.0.0\"", None),
        (
            "node-classic",
            "\"eslint\": \"9.0.0\", \"prettier\": \"3.0.0\"",
            None,
        ),
        // A linter configured in its own file counts like a dependency.
        (
            "node-classic",
            "",
            Some((
                "eslint.config.js",
                "export default [];\n// eslint\nimport js from \"@eslint/js\";\n",
            )),
        ),
        // The modern toolchain is the default, a linter configured or not.
        ("node", "", None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir.path().join("package.json"),
            &format!(
                "{{\n  \"name\": \"demo\",\n  \"devDependencies\": {{ {dev_dependencies} }}\n}}\n"
            ),
        );
        if let Some((name, contents)) = extra {
            write(&dir.path().join(name), contents);
        }
        let output = run(&["scan", ".", "--format", "json"], dir.path());
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let project = &report["projects"][0];
        assert_eq!(project["profile"], expected, "{dev_dependencies}: {report}");
        if expected == "node-classic" {
            assert_eq!(project["modernize"]["profile"], "node", "{report}");
        } else {
            assert!(project["modernize"].is_null(), "{report}");
        }
    }
}

#[test]
fn builtin_python_profile_weighs_configured_tools_over_mentions() {
    // ruff's own repository: the modern tools are configured, black formats
    // a vendored tree and mypy runs in CI against other projects.
    let modern_with_strays = "[project]\nname = \"demo\"\n\n[dependency-groups]\nformat = [\"black>=24\"]\n\n[tool.uv]\n\n[tool.ruff]\nline-length = 88\n\n[tool.ty.src]\n\n[tool.black]\nforce-exclude = \"vendor\"\n";
    let ci = "jobs:\n  primer:\n    steps:\n      - run: uvx mypy-primer --type-checker mypy\n";
    // The classic toolchain, with ruff only pinned as a dependency.
    let classic = "[project]\nname = \"demo\"\n\n[dependency-groups]\ndev = [\"black\", \"pylint\", \"ruff\"]\n\n[tool.black]\n\n[tool.pylint]\n";
    // ruff formats and lints, mypy type-checks.
    let ruff_and_mypy =
        "[project]\nname = \"demo\"\n\n[tool.uv]\n\n[tool.ruff]\n\n[tool.mypy]\nstrict = true\n";
    for (expected, pyproject, workflow) in [
        ("python-fast", modern_with_strays, Some(ci)),
        ("python-classic", classic, None),
        ("python-mypy", ruff_and_mypy, None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("pyproject.toml"), pyproject);
        if let Some(workflow) = workflow {
            write(&dir.path().join(".github/workflows/ci.yml"), workflow);
        }
        let output = run(&["scan", ".", "--format", "json"], dir.path());
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report["projects"][0]["profile"], expected,
            "{pyproject}: {report}"
        );
    }
}

#[test]
fn a_repository_needs_a_markdown_linter_and_a_link_checker_for_audited() {
    let finding = |report: &Value, tool: &str| {
        report["projects"][0]["violations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|violation| {
                violation["message"]
                    .as_str()
                    .is_some_and(|message| message.contains(&format!("\"{tool} |")))
            })
            .cloned()
    };
    let scan = |file: Option<(&str, &str)>| {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        write(&dir.path().join("README.md"), "# Demo\n");
        if let Some((name, contents)) = file {
            write(&dir.path().join(name), contents);
        }
        let output = run(&["scan", ".", "--format", "json"], dir.path());
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };

    let report = scan(None);
    for tool in ["markdownlint", "lychee"] {
        let missing =
            finding(&report, tool).unwrap_or_else(|| panic!("no {tool} finding: {report}"));
        assert_eq!(missing["level"], 4, "{missing}");
    }

    // A settings file, a hook, a CI step or a manifest entry each configure
    // one.
    for (tool, file, contents) in [
        (
            "markdownlint",
            ".markdownlint-cli2.yaml",
            "config:\n  MD013: false\n",
        ),
        ("markdownlint", ".rumdl.toml", "[global]\n"),
        (
            "markdownlint",
            ".pre-commit-config.yaml",
            "repos:\n  - repo: https://github.com/igorshubovych/markdownlint-cli\n    rev: v0.45.0\n    hooks:\n      - id: markdownlint\n",
        ),
        (
            "markdownlint",
            "package.json",
            "{\n  \"devDependencies\": { \"markdownlint-cli2\": \"0.18.0\" }\n}\n",
        ),
        ("lychee", "lychee.toml", "max_retries = 3\n"),
        (
            "lychee",
            ".github/workflows/links.yml",
            "on: push\njobs:\n  links:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: lycheeverse/lychee-action@885c65f3dc543b57c898c8099f4e08c8afd178a2 # v2.6.1\n",
        ),
        (
            "lychee",
            "package.json",
            "{\n  \"devDependencies\": { \"markdown-link-check\": \"3.13.0\" }\n}\n",
        ),
    ] {
        let report = scan(Some((file, contents)));
        assert!(finding(&report, tool).is_none(), "{file}: {report}");
    }
}
