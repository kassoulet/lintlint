//! Fixture-driven CLI tests: every tree under `tests/fixtures/` is copied into
//! a temporary directory before it is scanned, so the repository itself is
//! never mutated.

use std::env;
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

/// Read a fixture file with line endings normalised, so the assertions read
/// the same on a Windows checkout, where git materialises the fixtures with
/// CRLF.
fn readme(path: &Path) -> String {
    fs::read_to_string(path).unwrap().replace("\r\n", "\n")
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

fn messages_of(report: &Value) -> Vec<&str> {
    report["projects"][0]["violations"]
        .as_array()
        .map(|violations| {
            violations
                .iter()
                .filter_map(|violation| violation["message"].as_str())
                .collect()
        })
        .unwrap_or_default()
}

fn project_named<'a>(report: &'a Value, suffix: &str) -> &'a Value {
    report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| {
            project["root"]
                .as_str()
                .is_some_and(|root| root.ends_with(suffix))
        })
        .unwrap_or_else(|| panic!("missing project {suffix}: {report}"))
}

#[test]
fn npm_workspace_members_inherit_the_root_lockfile_ci_and_tools() {
    // The member declares dependencies but has no package-lock.json, workflow
    // or eslint configuration of its own: everything comes from the root.
    let dir = fixture("node_workspace");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2, "projects: {report}");
    for project in projects {
        assert_eq!(project["profile"], "node-workspace", "{project}");
        assert_eq!(project["status"], "pass", "{project}");
    }

    let member = project_named(&report, "/packages/ui");
    let root = projects
        .iter()
        .find(|project| project["root"] != member["root"])
        .expect("workspace root");
    assert_eq!(member["parent"], root["root"], "member: {member}");
}

#[test]
fn node_fixture_reports_lockfile_toolchain_parity_and_ignores() {
    let dir = fixture("pnpm_drift");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");

    let messages = messages_of(&report);
    for needle in [
        "Missing lockfile: none of package-lock.json, pnpm-lock.yaml, yarn.lock, bun.lock, bun.lockb exists",
        "CI installs Node 20 but package.json requires Node >=22.0.0",
        "Hook/CI parity: \"prettier\" is configured in .pre-commit-config.yaml but no CI configuration runs it",
        "Hook/CI parity: \"eslint\" runs in CI but is not configured in .pre-commit-config.yaml",
        ".gitignore is missing entry \"node_modules\" (node dependencies)",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(needle)),
            "missing {needle:?} in: {messages:?}"
        );
    }
}

#[test]
fn go_fixture_reports_hook_stage_and_hook_ci_parity() {
    let dir = fixture("go_service");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");
    let messages = messages_of(&report);
    for needle in [
        "Hook/CI parity: \"gofmt\" is configured in .pre-commit-config.yaml but no CI configuration runs it",
        "Hook stage \"pre-push\" is not registered",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(needle)),
            "missing {needle:?} in: {messages:?}"
        );
    }
    // golangci-lint runs in both places, so only gofmt is a drift finding.
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("\"golangci-lint\"")),
        "messages: {messages:?}"
    );
}

#[test]
fn pages_fixture_queues_deployments_instead_of_cancelling() {
    let dir = fixture("pages_site");

    let output = run(
        &["scan", ".", "--only", "ci", "--format", "json"],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["profile"], "site", "{report}");
    assert_eq!(report["projects"][0]["status"], "pass", "{report}");
}

#[test]
fn ruby_fixture_requires_ci_steps_and_reports_the_missing_stage() {
    let dir = fixture("ruby_service");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");
    let messages = messages_of(&report);
    assert_eq!(messages.len(), 1, "messages: {messages:?}");
    assert!(
        messages[0].starts_with("Hook stage \"pre-push\" is not registered"),
        "messages: {messages:?}"
    );
}

#[test]
fn gradle_fixture_counts_build_plugins_when_ci_invokes_the_wrapper() {
    let dir = fixture("gradle_jvm");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert_eq!(report["projects"][0]["profile"], "jvm");
    assert_eq!(messages_of(&report), Vec::<&str>::new());
}

#[test]
fn rust_toolchain_fixture_compares_local_pin_msrv_and_ci() {
    let dir = fixture("rust_toolchain");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");

    let messages = messages_of(&report);
    for needle in [
        "CI installs Rust 1.80 but Cargo.toml requires rust-version 1.85",
        "CI installs Rust 1.86 but rust-toolchain pins 1.82.0",
        "rust-toolchain pins Rust 1.82.0 but Cargo.toml requires rust-version 1.85",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(needle)),
            "missing {needle:?} in: {messages:?}"
        );
    }
    assert!(
        report["projects"][0]["violations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|violation| violation["check"] == "toolchain"),
        "report: {report}"
    );
}

#[test]
fn uv_workspace_members_inherit_the_root_lockfile_ci_and_tools() {
    let dir = fixture("uv_workspace");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2, "projects: {report}");
    for project in projects {
        assert_eq!(project["profile"], "uv-workspace", "{project}");
        assert_eq!(project["status"], "pass", "{project}");
    }
    let member = project_named(&report, "/packages/core");
    let root = projects
        .iter()
        .find(|project| project["root"] != member["root"])
        .expect("workspace root");
    assert_eq!(member["parent"], root["root"], "member: {member}");
}

#[test]
fn baseline_fixture_captures_suppresses_and_resolves() {
    let dir = fixture("baseline_snapshot");
    let app = dir.path().join("app");

    // The fixture starts with one error (a forbidden tool) and one warning
    // (a missing required file).
    let scan = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(
        scan.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&scan.stderr)
    );
    let report = json(&scan);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");
    assert_eq!(report["summary"]["violations_error"], 1, "report: {report}");
    assert_eq!(report["summary"]["violations_warn"], 1, "report: {report}");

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
    assert_eq!(entries.len(), 2, "baseline: {stored}");
    let line_entry = entries
        .iter()
        .find(|entry| entry["check"] == "forbidden_tools")
        .expect("line finding captured");
    assert_eq!(line_entry["file"], "pyproject.toml", "baseline: {stored}");
    let file_entry = entries
        .iter()
        .find(|entry| entry["check"] == "required_files")
        .expect("file-less finding captured");
    assert!(file_entry.get("file").is_none(), "baseline: {stored}");

    // Every captured finding is suppressed, so a strict threshold passes.
    let scan = run(
        &[
            "scan",
            ".",
            "--baseline",
            "baseline.json",
            "--fail-on",
            "warn",
            "--format",
            "json",
        ],
        dir.path(),
    );
    assert_eq!(
        scan.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&scan.stderr)
    );
    let report = json(&scan);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert_eq!(report["summary"]["baseline_suppressed"], 2);
    assert_eq!(report["summary"]["baseline_resolved"], 0);

    // Fixing the missing file resolves its entry while the rest stays known.
    write(&app.join("LICENSE"), "MIT\n");
    let scan = run(
        &[
            "scan",
            ".",
            "--baseline",
            "baseline.json",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report = json(&scan);
    assert_eq!(
        report["summary"]["baseline_suppressed"], 1,
        "report: {report}"
    );
    assert_eq!(
        report["summary"]["baseline_resolved"], 1,
        "report: {report}"
    );
    let resolved = report["baseline"]["resolved"].as_array().unwrap();
    assert!(
        resolved[0].as_str().unwrap().contains("required_files"),
        "report: {report}"
    );

    // A newly introduced finding is not in the baseline and still fails.
    write(
        &app.join("pyproject.toml"),
        "[project]\nname = \"snapshot\"\n\n[tool.black]\nline-length = 88\n\n[tool.pylint]\n",
    );
    let scan = run(
        &[
            "scan",
            ".",
            "--baseline",
            "baseline.json",
            "--format",
            "json",
        ],
        dir.path(),
    );
    assert_eq!(scan.status.code(), Some(1));
    let report = json(&scan);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");
    assert!(
        messages_of(&report)
            .iter()
            .any(|message| message.contains("Forbidden tool detected: \"pylint\"")),
        "report: {report}"
    );
    assert_eq!(report["summary"]["baseline_suppressed"], 1);
    assert_eq!(report["summary"]["baseline_resolved"], 1);
}

#[test]
fn swift_fixture_requires_swiftlint_in_hooks_and_ci() {
    let dir = fixture("swift_service");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert_eq!(report["projects"][0]["profile"], "swift");
    assert!(messages_of(&report).is_empty(), "report: {report}");
}

#[test]
fn gitlab_ci_only_fixture_follows_nested_includes_for_image_pins() {
    let dir = fixture("gitlab_ci_only");

    let scan = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(
        scan.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&scan.stderr)
    );
    let report = json(&scan);
    let projects = report["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2, "report: {report}");
    for project in projects {
        assert_eq!(project["profile"], "gitlab-ci", "{project}");
        assert_eq!(project["status"], "pass", "{project}");
    }

    let output = run(&["workspace-report", ".", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let digest = json(&output);

    // service-a reaches python:3.12 through a nested local include, while
    // service-b pins python:3.9 directly and in its own local include.
    let python = digest["drift"]
        .as_array()
        .unwrap()
        .iter()
        .find(|dimension| dimension["dimension"] == "ci python")
        .unwrap_or_else(|| panic!("missing ci python drift: {digest}"));
    let values = python["values"].as_array().unwrap();
    assert_eq!(values.len(), 2, "python: {python}");
    assert_eq!(values[0]["value"], "3.12", "python: {python}");
    assert_eq!(values[1]["value"], "3.9", "python: {python}");

    let service_b = project_named(&digest, "/service-b");
    assert!(
        service_b["drift"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry == "ci python=3.9"),
        "service-b: {service_b}"
    );
    // The remote `project:` and `template:` includes are not fetched and
    // contribute no runtime pin.
    assert!(
        !digest["drift"]
            .as_array()
            .unwrap()
            .iter()
            .any(|dimension| dimension["dimension"]
                .as_str()
                .is_some_and(|name| name != "ci python")),
        "digest: {digest}"
    );
}

#[test]
fn meson_cpp_fixture_passes_with_the_builtin_profile() {
    let dir = fixture("meson_cpp");
    let app = dir.path().join("app");
    write(&app.join(".git/config"), "");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert!(
        report["projects"][0]["profile"]
            .as_str()
            .is_some_and(|profile| profile.split(", ").any(|part| part == "meson-cpp")),
        "report: {report}"
    );
    assert!(messages_of(&report).is_empty(), "report: {report}");
}

#[test]
fn meson_drift_fixture_reports_build_wrap_and_ninja_findings() {
    let dir = fixture("meson_drift");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");

    let messages = messages_of(&report);
    for needle in [
        "meson.build must declare project() on line 1",
        "meson.build is not valid Meson DSL: unclosed '('",
        "has no pinned revision",
        "uses an unencrypted HTTP URL",
        "Meson project CI runs neither meson nor ninja",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(needle)),
            "missing {needle:?} in: {messages:?}"
        );
    }
    let checks: Vec<&str> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["check"].as_str())
        .collect();
    for check in ["meson_build", "meson_wrap", "ninja"] {
        assert!(checks.contains(&check), "missing {check}: {checks:?}");
    }
}

#[test]
fn python_meson_fixture_passes_with_the_builtin_profile() {
    let dir = fixture("python_meson");
    let app = dir.path().join("app");
    write(&app.join(".git/config"), "");
    write_hook(
        &app,
        "pre-commit",
        "#!/bin/sh\nexec prek hook-impl --hook-type=pre-commit \"$@\"\n",
    );

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert!(
        report["projects"][0]["profile"]
            .as_str()
            .is_some_and(|profile| profile.split(", ").any(|part| part == "python-meson")),
        "report: {report}"
    );
    assert!(messages_of(&report).is_empty(), "report: {report}");
}

#[test]
fn python_build_drift_fixture_reports_legacy_backend_and_install() {
    let dir = fixture("python_build_drift");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");

    let messages = messages_of(&report);
    for needle in [
        "Legacy setup.py packaging is used",
        "Legacy setuptools build backend: \"setuptools.build_meta:__legacy__\"",
        "CI runs legacy `setup.py install`",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(needle)),
            "missing {needle:?} in: {messages:?}"
        );
    }
    let checks: Vec<&str> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["check"].as_str())
        .collect();
    assert!(checks.contains(&"python_build_backend"), "{checks:?}");
    assert!(checks.contains(&"python_install_step"), "{checks:?}");
}

/// Violations of the project whose root ends with `name`. A passing project
/// omits `violations`, so an absent list is an empty one.
fn project_violations(report: &Value, name: &str) -> Vec<Value> {
    report["projects"]
        .as_array()
        .unwrap_or_else(|| panic!("report: {report}"))
        .iter()
        .find(|project| {
            project["root"]
                .as_str()
                .is_some_and(|root| root.ends_with(&format!("/{name}")))
        })
        .unwrap_or_else(|| panic!("missing project {name} in {report}"))["violations"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn checks_of_project(report: &Value, name: &str) -> Vec<String> {
    project_violations(report, name)
        .iter()
        .filter_map(|violation| violation["check"].as_str().map(str::to_string))
        .collect()
}

/// The scanner the allowlist test runs. `GITLEAKS` names an installed binary
/// when it is not on `PATH`, which is how the platform matrix finds the copy
/// it installs with `go install`.
fn gitleaks() -> Command {
    Command::new(env::var("GITLEAKS").unwrap_or_else(|_| "gitleaks".to_string()))
}

#[test]
fn gitleaks_allowlist_suppresses_fixture_credentials() {
    // The test runs the real scanner so the repository's own allowlist is
    // exercised, not a copy of it. A developer without gitleaks still gets a
    // green suite; the `cargo` and `platform` jobs install gitleaks before
    // `cargo test`.
    let available = gitleaks()
        .arg("version")
        .output()
        .is_ok_and(|output| output.status.success());
    if !available {
        eprintln!("gitleaks is not installed; skipping the allowlist check");
        return;
    }

    let dir = fixture("gitleaks_allowlist");
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join(".gitleaks.toml");
    let output = gitleaks()
        .args(["detect", "--no-git", "--source", ".", "--config"])
        .arg(&config)
        .args([
            "--report-format",
            "json",
            "--report-path",
            "gitleaks-report.json",
            "--exit-code",
            "0",
            "--redact",
        ])
        .current_dir(dir.path())
        .output()
        .expect("failed to run gitleaks");
    assert!(
        output.status.success(),
        "gitleaks failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report: Value =
        serde_json::from_slice(&fs::read(dir.path().join("gitleaks-report.json")).unwrap())
            .unwrap();
    let findings = report
        .as_array()
        .unwrap_or_else(|| panic!("report: {report}"));

    // The fixture holds the same fake credential twice: once at the root and
    // once under `tests/fixtures/`, which the allowlist covers. Only the
    // root copy may be reported, by the project's own rule. Built-in rules
    // and their validators differ between gitleaks releases, so the count is
    // not pinned: the test asserts that the allowlisted copy stays silent and
    // that the custom rule fires.
    assert!(
        !findings.is_empty(),
        "the root copy should be reported: {report}"
    );
    for finding in findings {
        assert_eq!(finding["File"], "leak.txt", "report: {report}");
    }
    assert!(
        findings
            .iter()
            .any(|finding| finding["RuleID"] == "lintlint-hardcoded-token"),
        "report: {report}"
    );
}

/// `(uses, release comment)` for every step reference in a workflow.
fn uses_pins(path: &Path) -> Vec<(String, Option<String>)> {
    let contents = fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
    let mut pins = Vec::new();
    for line in contents.lines() {
        let trimmed = line.trim();
        // A step can be `- uses: ...` on one line, or `- name: ...` with
        // `uses:` on the next one.
        let step = trimmed.strip_prefix("- ").unwrap_or(trimmed);
        let Some(step) = step.strip_prefix("uses:") else {
            continue;
        };
        let (uses, comment) = match step.split_once('#') {
            Some((uses, comment)) => (uses, Some(comment.trim().to_string())),
            None => (step, None),
        };
        pins.push((uses.trim().to_string(), comment));
    }
    pins
}

fn is_sha_pinned(uses: &str) -> bool {
    uses.rsplit_once('@').is_some_and(|(_, pin)| {
        pin.len() == 40 && pin.chars().all(|character| character.is_ascii_hexdigit())
    })
}

fn is_release_comment(comment: &str) -> bool {
    let Some(version) = comment.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3 && parts.iter().all(|part| part.parse::<u32>().is_ok())
}

#[test]
fn scorecard_and_supply_chain_actions_stay_sha_pinned() {
    let workflows = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".github")
        .join("workflows");
    let expected = [
        "ossf/scorecard-action",
        "github/codeql-action/upload-sarif",
        "gitleaks/gitleaks-action",
        "anchore/sbom-action",
    ];

    let mut pins = Vec::new();
    for workflow in ["hooks.yml", "release.yml", "scorecard.yml"] {
        for (uses, comment) in uses_pins(&workflows.join(workflow)) {
            assert!(
                is_sha_pinned(&uses),
                "{workflow}: {uses} is not pinned to a full commit SHA"
            );
            let comment =
                comment.unwrap_or_else(|| panic!("{workflow}: {uses} has no release comment"));
            assert!(
                is_release_comment(&comment),
                "{workflow}: {uses} comment {comment:?} does not name a release"
            );
            pins.push(uses);
        }
    }

    for action in expected {
        assert!(
            pins.iter()
                .any(|uses| uses.starts_with(&format!("{action}@"))),
            "missing {action} in {pins:?}"
        );
    }
}

#[test]
fn every_gitleaks_scan_pins_the_same_version() {
    let workflow = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".github")
        .join("workflows")
        .join("hooks.yml");
    let contents = fs::read_to_string(&workflow)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", workflow.display()));

    // The version is written out once, in the workflow-level `env:` block,
    // and every install step and the action read that variable, so the
    // allowlist test and the history scan cannot drift onto two releases.
    // A workflow-level mapping value sits at one indent level; a step's own
    // `env:` is nested deeper inside its job.
    let mut pinned = Vec::new();
    let mut overrides = Vec::new();
    for line in contents.lines() {
        let rest = line.trim_start();
        let Some(value) = rest.strip_prefix("GITLEAKS_VERSION:") else {
            continue;
        };
        if line.len() - rest.len() == 2 {
            pinned.push(value.trim());
        } else {
            overrides.push(value.trim());
        }
    }
    assert_eq!(
        pinned.len(),
        1,
        "gitleaks version must be pinned once at the top level: {pinned:?}"
    );
    let version = pinned[0];
    assert!(
        is_release_comment(&format!("v{version}")),
        "{version:?} does not name a release"
    );
    for value in overrides {
        assert_eq!(
            value, "${{ env.GITLEAKS_VERSION }}",
            "a step overrides the pinned gitleaks version"
        );
    }

    assert_eq!(
        contents.matches("gitleaks/v8@v${GITLEAKS_VERSION}").count(),
        2,
        "every gitleaks install must build the pinned version"
    );
    assert!(
        contents.contains("GITLEAKS_VERSION: ${{ env.GITLEAKS_VERSION }}"),
        "gitleaks-action must download the pinned version instead of its own"
    );
}

#[test]
fn commented_ci_steps_do_not_satisfy_a_required_step() {
    let dir = fixture("commented_ci_steps");

    let output = run(
        &["scan", ".", "--only", "ci", "--format", "json"],
        dir.path(),
    );
    let report = json(&output);

    let commented = project_violations(&report, "commented");
    assert!(
        commented.iter().any(|violation| {
            violation["check"] == "ci_steps"
                && violation["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("is commented out"))
        }),
        "{commented:?}"
    );

    for name in ["clean", "real"] {
        let checks = checks_of_project(&report, name);
        assert!(
            !checks.iter().any(|check| check == "ci_steps"),
            "{name}: {checks:?}"
        );
    }
}

#[test]
fn commented_ninja_steps_do_not_satisfy_a_meson_build() {
    let dir = fixture("commented_meson_build");

    let output = run(
        &["scan", ".", "--only", "ci", "--format", "json"],
        dir.path(),
    );
    let report = json(&output);

    let commented = checks_of_project(&report, "commented");
    assert!(
        commented.iter().any(|check| check == "ninja"),
        "{commented:?}"
    );

    let clean = checks_of_project(&report, "clean");
    assert!(!clean.iter().any(|check| check == "ninja"), "{clean:?}");
}

#[test]
fn commented_setup_py_install_is_not_a_ci_step() {
    let dir = fixture("commented_install_step");

    let output = run(
        &["scan", ".", "--only", "ci", "--format", "json"],
        dir.path(),
    );
    let report = json(&output);

    let commented = checks_of_project(&report, "commented");
    assert!(
        !commented.iter().any(|check| check == "python_install_step"),
        "{commented:?}"
    );

    let real = checks_of_project(&report, "real");
    assert!(
        real.iter().any(|check| check == "python_install_step"),
        "{real:?}"
    );
}

#[test]
fn builtin_python_profiles_require_bandit_and_secrets_scanning() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\ndependencies = [\"numpy==2.1.3\"]\n\n[tool.uv]\n\n[tool.ruff]\n\n[tool.ty]\n",
    );
    write(
        &dir.path().join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - run: uv run ruff check .\n",
    );

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "python-fast",
            "--only",
            "tokens,ci",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report = json(&output);
    let messages = messages_of(&report);
    for needle in [
        "Missing required tool: \"bandit\"",
        "Missing required tool: \"gitleaks\"",
        "Missing bandit configuration",
        "Missing gitleaks configuration",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(needle)),
            "missing {needle:?} in: {messages:?}"
        );
    }
}

#[test]
fn builtin_security_base_profile_requires_gitleaks() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    );

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "security-base",
            "--only",
            "tokens",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report = json(&output);
    let messages = messages_of(&report);
    assert!(
        messages
            .iter()
            .any(|message| message.contains("Missing required tool: \"gitleaks\"")),
        "{messages:?}"
    );
}

#[test]
fn supply_chain_fixture_passes_with_the_builtin_profile() {
    let dir = fixture("supply_chain");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &["scan", ".", "--profile", "supply-chain", "--format", "json"],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert_eq!(report["projects"][0]["profile"], "supply-chain");
    assert!(messages_of(&report).is_empty(), "report: {report}");
}

#[test]
fn repo_hygiene_fixture_passes_with_the_builtin_profile() {
    let dir = fixture("repo_hygiene");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &["scan", ".", "--profile", "repo-hygiene", "--format", "json"],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert_eq!(report["projects"][0]["profile"], "repo-hygiene");
    assert!(messages_of(&report).is_empty(), "report: {report}");
}

#[test]
fn repo_hygiene_fix_recreates_required_templates() {
    let dir = fixture("repo_hygiene");
    write(&dir.path().join(".git/config"), "");
    fs::remove_file(dir.path().join("SECURITY.md")).unwrap();
    fs::remove_file(dir.path().join("CONTRIBUTING.md")).unwrap();

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "repo-hygiene",
            "--fix",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert_eq!(report["summary"]["fixes_applied"], 2, "report: {report}");
    let actions: Vec<&str> = report["projects"][0]["fixes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|fix| fix["action"].as_str())
        .collect();
    assert_eq!(actions, ["templates", "templates"], "fixes: {actions:?}");

    let security = fs::read_to_string(dir.path().join("SECURITY.md")).unwrap();
    assert!(security.starts_with("# Security Policy"), "{security}");
    let contributing = fs::read_to_string(dir.path().join("CONTRIBUTING.md")).unwrap();
    assert!(
        contributing.starts_with("# Contributing Guide"),
        "{contributing}"
    );

    let output = run(
        &["scan", ".", "--profile", "repo-hygiene", "--format", "json"],
        dir.path(),
    );
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
}

#[test]
fn builtin_sealed_profile_extends_supply_and_governance() {
    let dir = fixture("repo_hygiene");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "sealed",
            "--only",
            "hygiene",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report = json(&output);
    assert_eq!(report["projects"][0]["profile"], "sealed");
    assert_eq!(report["projects"][0]["sha_pin_mode"], "full-sha");
    assert_eq!(
        report["projects"][0]["stars"]["achieved"], 1,
        "report: {report}"
    );
    // No explicit target means the whole ladder is the aim.
    assert_eq!(report["projects"][0]["stars"]["target"], 5);
    assert_eq!(report["projects"][0]["stars"]["name"], "Base");
    assert_eq!(report["projects"][0]["stars"]["target_name"], "Sealed");
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert!(
        messages_of(&report)
            .iter()
            .all(|message| !message.contains("Star target not met")),
        "report: {report}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.is_empty(), "stderr: {stderr}");
}

#[test]
fn gold_oss_is_an_alias_of_the_sealed_profile() {
    let dir = fixture("repo_hygiene");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "gold-oss",
            "--only",
            "hygiene",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report = json(&output);
    assert_eq!(
        report["projects"][0]["profile"], "sealed",
        "report: {report}"
    );
}

#[test]
fn sealed_stars_gate_only_when_enforced() {
    let dir = fixture("repo_hygiene");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "sealed",
            "--only",
            "hygiene",
            "--enforce-stars",
            "5",
            "--format",
            "json",
        ],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");
    assert_eq!(report["projects"][0]["stars"]["target"], 5);
    assert!(
        messages_of(&report)
            .iter()
            .any(|message| message.contains("Star target not met")),
        "report: {report}"
    );

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "sealed",
            "--only",
            "hygiene",
            "--enforce-stars",
            "1",
            "--format",
            "json",
        ],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(0));
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert_eq!(report["projects"][0]["stars"]["target"], 1);
    assert_eq!(report["projects"][0]["stars"]["target_name"], "Base");
}

#[test]
fn one_star_fixture_meets_its_target() {
    let dir = fixture("stars");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &["scan", ".", "--profile", "one-star", "--format", "json"],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "pass", "report: {report}");
    assert_eq!(report["projects"][0]["stars"]["achieved"], 1);
    assert_eq!(report["projects"][0]["stars"]["target"], 1);
    assert_eq!(report["projects"][0]["stars"]["name"], "Base");
    assert!(report["projects"][0]["stars"].get("blockers").is_none());
    assert!(messages_of(&report).is_empty(), "report: {report}");
}

/// The `check` name of every star blocker in a single-project report.
fn blocker_checks(report: &serde_json::Value) -> Vec<String> {
    report["projects"][0]["stars"]["blockers"]
        .as_array()
        .map(|blockers| {
            blockers
                .iter()
                .filter_map(|blocker| blocker["check"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_project_with_two_stacks_runs_both_profiles() {
    let dir = fixture("multi_stack");
    write(&dir.path().join(".git/config"), "");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report = json(&output);
    let project = &report["projects"][0];
    let profile = project["profile"].as_str().unwrap_or_default();
    assert!(profile.contains("python-fast"), "{profile}");
    assert!(profile.contains("node"), "{profile}");

    // The Python stack's tool requirements apply alongside the Node rules.
    let checks = checks_of(&report);
    assert!(
        checks.iter().any(|check| check == "required_tools"),
        "{checks:?}"
    );
    assert!(checks.iter().any(|check| check == "ci"), "{checks:?}");
}

#[test]
fn star_ladders_are_merged_across_profiles() {
    let dir = fixture("merged_ladder");
    write(&dir.path().join(".git/config"), "");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report = json(&output);
    let project = &report["projects"][0];
    assert_eq!(project["profile"], "alpha, beta", "{project}");

    let stars = &project["stars"];
    // A missing .gitignore is a finding at the first level, so it blocks the
    // merged level instead of being tolerated.
    assert_eq!(stars["achieved"], 0, "{stars}");
    assert_eq!(stars["target"], 2);
    let blockers = stars["blockers"].as_array().unwrap();
    let messages: Vec<&str> = blockers
        .iter()
        .map(|blocker| blocker["message"].as_str().unwrap())
        .collect();
    // Each profile's second level blocks the merged level.
    assert!(
        messages
            .iter()
            .any(|message| message.contains("alpha-tool")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|message| message.contains("beta-tool")),
        "{messages:?}"
    );

    // Every blocker names the profile it comes from.
    let alpha = blockers
        .iter()
        .find(|blocker| {
            blocker["message"]
                == "Missing required tool: \"alpha-tool\" not referenced in configuration"
        })
        .expect("alpha blocker");
    assert_eq!(alpha["profile"], "alpha", "{alpha}");
    let beta = blockers
        .iter()
        .find(|blocker| {
            blocker["message"]
                == "Missing required tool: \"beta-tool\" not referenced in configuration"
        })
        .expect("beta blocker");
    assert_eq!(beta["profile"], "beta", "{beta}");

    // The blocker sits beyond the next level, which only --verbose lists.
    let human = run(&["scan", ".", "--verbose"], dir.path());
    let stdout = String::from_utf8_lossy(&human.stdout);
    assert!(
        stdout.contains("(alpha) Missing required tool: \"alpha-tool\" not referenced"),
        "{stdout}"
    );

    // One gate finding for the merged rating, not one per profile.
    let output = run(
        &["scan", ".", "--enforce-stars", "2", "--format", "json"],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    let gates = messages_of(&report)
        .into_iter()
        .filter(|message| message.contains("Star target not met"))
        .count();
    assert_eq!(gates, 1, "{report}");
}

#[test]
fn security_criteria_check_ci_scans_ignores_and_badges() {
    let dir = fixture("security_matrix");

    let report = json(&run(&["scan", ".", "--format", "json"], dir.path()));
    let stars = &report["projects"][0]["stars"];
    assert_eq!(stars["achieved"], 0, "{stars}");
    let messages: Vec<&str> = stars["blockers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|blocker| blocker["message"].as_str().unwrap())
        .collect();
    for expected in [
        "Missing dependency vulnerability scan",
        "Missing OSV scan",
        "Advisory ignore without a reason or expiry: \"RUSTSEC-0000-0000\"",
        "Missing OpenSSF badge",
        "Missing SECURITY.md",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(expected)),
            "{expected}: {messages:?}"
        );
    }
    // The reasoned ignore is accepted on its own.
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("GHSA-1111-1111")),
        "{messages:?}"
    );

    write(
        &dir.path().join("README.md"),
        "# Security matrix fixture\n\n[![OpenSSF Best Practices](https://www.bestpractices.coreinfrastructure.org/projects/1)](https://www.bestpractices.coreinfrastructure.org/projects/1)\n",
    );
    write(
        &dir.path().join("SECURITY.md"),
        "# Security Policy\n\n## Reporting a vulnerability\n\nReport vulnerabilities privately through the Security tab; please do not open a public issue for a vulnerability.\n",
    );
    write(
        &dir.path().join("audit.toml"),
        "[advisories]\nignore = [{ id = \"RUSTSEC-0000-0000\", expires = \"2027-01-01\" }]\n",
    );
    write(
        &dir.path().join(".github/workflows/ci.yml"),
        "permissions:\n  contents: read\njobs:\n  scan:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683 # v4.2.2\n      - run: cargo audit\n      - run: osv-scanner scan source -r .\n      - run: cargo build --locked\n",
    );

    let report = json(&run(&["scan", ".", "--format", "json"], dir.path()));
    let stars = &report["projects"][0]["stars"];
    assert_eq!(stars["achieved"], 1, "{stars}");
    // An empty blocker list is omitted from the JSON.
    let blockers = stars["blockers"].as_array().map(Vec::len).unwrap_or(0);
    assert_eq!(blockers, 0, "{stars}");
}

#[test]
fn profile_flag_forces_a_comma_separated_list() {
    let dir = fixture("merged_ladder");
    write(&dir.path().join(".git/config"), "");

    let report = json(&run(
        &["scan", ".", "--profile", "beta,alpha", "--format", "json"],
        dir.path(),
    ));
    // Forced profiles keep the order the flag names them in.
    assert_eq!(report["projects"][0]["profile"], "beta, alpha");

    let output = run(&["scan", ".", "--profile", "alpha,nope"], dir.path());
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unknown profile \"nope\""),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn profiles_that_disagree_on_a_level_are_flagged() {
    let dir = fixture("disagreeing_ladder");
    write(&dir.path().join(".git/config"), "");

    let report = json(&run(&["scan", ".", "--format", "json"], dir.path()));
    let project = &report["projects"][0];
    assert_eq!(project["profile"], "alpha, beta", "{project}");
    assert_eq!(project["stars"]["achieved"], 0, "{project}");

    let blockers = project["stars"]["blockers"].as_array().unwrap();
    let conflict = blockers
        .iter()
        .find(|blocker| blocker["check"] == "star_ladder")
        .expect("ladder conflict warning");
    assert_eq!(conflict["severity"], "warn", "{conflict}");
    let message = conflict["message"].as_str().unwrap();
    assert!(message.contains("alpha"), "{message}");
    assert!(message.contains("beta"), "{message}");
    assert!(message.contains("level 1"), "{message}");

    let failing = blockers
        .iter()
        .find(|blocker| {
            blocker["message"]
                == "Missing required tool: \"alpha-tool\" not referenced in configuration"
        })
        .expect("alpha blocker");
    assert_eq!(failing["profile"], "alpha", "{failing}");

    let human = run(&["scan", "."], dir.path());
    let stdout = String::from_utf8_lossy(&human.stdout);
    assert!(stdout.contains("Profiles disagree at level 1"), "{stdout}");
}

#[test]
fn a_project_with_one_combined_stack_uses_one_profile() {
    // `python-meson` covers `python-fast` and `meson-cpp`, so the project is
    // audited once instead of by three profiles.
    let dir = fixture("python_meson");
    let report = json(&run(&["scan", ".", "--format", "json"], dir.path()));
    let profile = report["projects"][0]["profile"]
        .as_str()
        .unwrap_or_default();
    assert_eq!(profile, "python-meson", "{report}");
}

#[test]
fn enterprise_fixture_reaches_the_fifth_level() {
    let dir = fixture("enterprise");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &["scan", ".", "--profile", "ladder", "--format", "json"],
        dir.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    let report = json(&output);
    let stars = &report["projects"][0]["stars"];
    assert_eq!(stars["achieved"], 5, "report: {report}");
    assert_eq!(stars["target"], 5);
    assert_eq!(stars["name"], "Sealed");
    assert_eq!(stars["target_name"], "Sealed");
    assert!(stars.get("blockers").is_none(), "report: {report}");

    let output = run(&["scan", ".", "--profile", "ladder"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Achieved: 5 Star(s) (Sealed)"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("★★★★★"), "stdout: {stdout}");
    assert!(
        stdout.contains("Stars: ★★★★★ 5/5 (Sealed)"),
        "stdout: {stdout}"
    );
}

#[test]
fn enterprise_gap_reports_each_new_criterion() {
    let dir = fixture("enterprise_gap");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "ladder",
            "--enforce-stars",
            "5",
            "--format",
            "json",
        ],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    let stars = &report["projects"][0]["stars"];
    // The ladder asks for no hook configuration, so the fixture holds Wired
    // and the gap starts at Hardened.
    assert_eq!(stars["achieved"], 2, "report: {report}");
    assert_eq!(stars["target"], 5);

    let checks = blocker_checks(&report);
    for check in [
        "license_audit",
        "advisory",
        "osv_scanner",
        "openssf_badge",
        "slsa_provenance",
        "hermetic_build",
        "secret_scanning",
        "scorecard_ci",
    ] {
        assert!(checks.iter().any(|found| found == check), "{checks:?}");
    }

    // The ladder asks for a timeout, not for a ceiling: this fixture's
    // 45-minute job is accepted.
    assert!(
        !checks.iter().any(|check| check == "ci_timeout"),
        "{checks:?}"
    );
}

#[test]
fn composite_actions_supply_the_cache_and_frozen_install() {
    let dir = fixture("enterprise_action");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "ladder",
            "--enforce-stars",
            "5",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report = json(&output);
    let checks = blocker_checks(&report);
    assert!(
        !checks.iter().any(|check| check == "ci_caching"),
        "{checks:?}"
    );
    assert!(
        !checks.iter().any(|check| check == "hermetic_build"),
        "{checks:?}"
    );
    assert!(
        checks.iter().any(|check| check == "slsa_provenance"),
        "{checks:?}"
    );
}

#[test]
fn sealed_human_output_shows_the_star_gap() {
    let dir = fixture("repo_hygiene");
    write(&dir.path().join(".git/config"), "");

    // With no explicit target the report aims at the whole ladder and stays
    // report-only: blockers show, but the scan passes.
    let output = run(
        &["scan", ".", "--profile", "sealed", "--only", "hygiene"],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Achieved: 1 Star(s) (Base) | Target: 5 Star(s) (Sealed)"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Stars: ★☆☆☆☆ 1/5 (Base) | Target: ★★★★★ 5/5 (Sealed)"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Missing for ★★ (Wired):"),
        "stdout: {stdout}"
    );

    // Raising the target reports the gap, and then fails the scan.
    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "sealed",
            "--only",
            "hygiene",
            "--enforce-stars",
            "3",
        ],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Achieved: 1 Star(s) (Base) | Target: 3 Star(s) (Hardened)"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Missing for ★★ (Wired):"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("[2-Star Check]"), "stdout: {stdout}");
    assert!(stdout.contains("Star target not met"), "stdout: {stdout}");
}

#[test]
fn mismatched_licenses_are_reported_with_their_files() {
    let dir = fixture("license_mismatch");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "repo-hygiene",
            "--only",
            "hygiene",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report = json(&output);
    let violations = report["projects"][0]["violations"]
        .as_array()
        .unwrap_or_else(|| panic!("report: {report}"));
    let warnings: Vec<&serde_json::Value> = violations
        .iter()
        .filter(|violation| {
            violation["check"] == "license_compliance" && violation["severity"] == "warn"
        })
        .collect();
    assert_eq!(warnings.len(), 2, "report: {report}");

    // The manifest declares Apache-2.0 and only LICENSE-MIT is shipped.
    let declared = warnings
        .iter()
        .find(|warning| {
            warning["message"]
                .as_str()
                .unwrap_or_default()
                .contains("Declared license Apache-2.0 has no license file")
        })
        .unwrap_or_else(|| panic!("report: {report}"));
    assert!(
        declared["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("LICENSE-Apache-2.0"),
        "{declared}"
    );

    // LICENSE-ISC is shipped but the manifest does not declare it.
    let unlisted = warnings
        .iter()
        .find(|warning| warning["file"] == "LICENSE-ISC")
        .unwrap_or_else(|| panic!("report: {report}"));
    assert!(
        unlisted["message"]
            .as_str()
            .unwrap_or_default()
            .contains("LICENSE-ISC declares ISC"),
        "{unlisted}"
    );

    // The human report names both sides of the mismatch too.
    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "repo-hygiene",
            "--only",
            "hygiene",
        ],
        dir.path(),
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "Declared license Apache-2.0 has no license file",
        "LICENSE-ISC declares ISC",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?}\n{stdout}");
    }
}

#[test]
fn sealed_profile_applies_ci_security_flags() {
    let dir = fixture("repo_hygiene");
    write(&dir.path().join(".git/config"), "");
    write(
        &dir.path().join(".github/workflows/unsafe.yml"),
        "on:\n  pull_request_target:\n\njobs:\n  unsafe:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo \"${{ github.event.pull_request.title }}\"\n",
    );

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "sealed",
            "--only",
            "ci",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report = json(&output);
    let checks = checks_of(&report);
    for check in ["ci_pull_request_target", "ci_injection"] {
        assert!(
            checks.iter().any(|candidate| candidate == check),
            "{checks:?}"
        );
    }
}

#[test]
fn governance_drift_fixture_reports_missing_policies() {
    let dir = fixture("governance_drift");
    write(&dir.path().join(".git/config"), "");

    let output = run(
        &[
            "scan",
            ".",
            "--profile",
            "repo-hygiene",
            "--only",
            "hygiene,ci",
            "--format",
            "json",
        ],
        dir.path(),
    );
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");

    let messages = messages_of(&report);
    for needle in [
        "Missing license",
        "README is missing standard sections",
        "Missing SECURITY.md",
        "Missing CONTRIBUTING.md",
        "Missing CHANGELOG.md",
        "OpenSSF Scorecard workflow is not configured",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(needle)),
            "missing {needle:?} in: {messages:?}"
        );
    }
    let checks = checks_of(&report);
    for check in [
        "license_compliance",
        "readme_structure",
        "security_policy",
        "contributing_guide",
        "changelog_format",
        "scorecard_ci",
    ] {
        assert!(
            checks.iter().any(|candidate| candidate == check),
            "{checks:?}"
        );
    }
}

#[test]
fn trufflehog_satisfies_secret_scanner_without_gitleaks() {
    let dir = fixture("trufflehog_scanner");

    let output = run(
        &["scan", ".", "--format", "json", "--only", "parity"],
        dir.path(),
    );
    let report = json(&output);
    let projects = report["projects"]
        .as_array()
        .unwrap_or_else(|| panic!("report: {report}"));
    assert_eq!(projects.len(), 1, "report: {report}");

    let checks: Vec<&str> = projects[0]
        .get("violations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|violation| violation["check"].as_str())
        .collect();
    assert!(
        !checks.contains(&"secret_scanner"),
        "trufflehog should satisfy secret_scanner: {checks:?}"
    );
}

#[test]
fn security_drift_fixture_reports_sast_and_secret_findings() {
    let dir = fixture("security_drift");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail", "report: {report}");

    let messages = messages_of(&report);
    for needle in [
        "Missing bandit configuration",
        "Secret scanning is not run in CI",
        "Missing gitleaks configuration",
        "Sensitive file is not covered by .gitignore: .env",
        "Sensitive file is not covered by .gitignore: deploy.pem",
        "Sensitive file is not covered by .gitignore: .gitleaks.toml-baseline",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(needle)),
            "missing {needle:?} in: {messages:?}"
        );
    }
    let checks: Vec<&str> = report["projects"][0]["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|violation| violation["check"].as_str())
        .collect();
    for check in [
        "bandit_config",
        "secret_scanner",
        "gitleaks_config",
        "secret_hygiene",
    ] {
        assert!(checks.contains(&check), "missing {check}: {checks:?}");
    }
}

#[allow(dead_code)]
fn _fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[test]
fn html_report_shows_a_passing_and_a_failing_project() {
    let dir = fixture("html_report");

    let output = run(&["scan", ".", "--html", "report.html"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "stderr: {stderr}");

    let html = fs::read_to_string(dir.path().join("report.html")).unwrap();
    assert_eq!(
        html.matches("<details class=\"project\"").count(),
        2,
        "{html}"
    );

    let sections: Vec<&str> = html.split("<details class=\"project\"").collect();
    let passing = sections
        .iter()
        .find(|section| section.contains("/passing</span>"))
        .expect("passing project section");
    assert!(
        passing.contains("<span class=\"pill pass\">PASS</span>"),
        "{passing}"
    );
    assert!(passing.contains(" checks passed"), "{passing}");
    assert!(passing.contains("2 of 3 stars"), "{passing}");
    assert!(
        passing.contains("Missing for Hardened tier ★★★"),
        "{passing}"
    );
    assert!(
        passing.contains("Missing required file: SECURITY.md"),
        "{passing}"
    );
    assert!(
        passing.contains("Missing required tool: &quot;syft&quot;"),
        "{passing}"
    );

    let failing = sections
        .iter()
        .find(|section| section.contains("/failing</span>"))
        .expect("failing project section");
    assert!(
        failing.contains("<span class=\"pill fail\">FAIL</span>"),
        "{failing}"
    );
    assert!(
        failing.contains("Forbidden tool detected: &quot;black&quot;"),
        "{failing}"
    );
    assert!(failing.contains("File missing: LICENSE"), "{failing}");
    assert!(failing.contains("class=\"hint\""), "{failing}");
}

#[test]
fn failing_project_fixture_reports_errors_with_hints() {
    let dir = fixture("failing_project");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    assert_eq!(report["projects"][0]["status"], "fail");
    assert_eq!(report["summary"]["projects_failed"], 1);
    assert!(
        report["summary"]["violations_error"].as_u64().unwrap() >= 3,
        "{report}"
    );

    let violations = report["projects"][0]["violations"].as_array().unwrap();
    let license = violations
        .iter()
        .find(|violation| violation["check"] == "license_compliance")
        .expect("license violation");
    assert_eq!(license["severity"], "error");
    assert!(license["hint"].as_str().unwrap().contains("license"));
    assert!(
        violations
            .iter()
            .any(|violation| violation["check"] == "required_files"
                && violation["message"].as_str().unwrap().contains("LICENSE")
                && violation["hint"].is_string()),
        "{report}"
    );
}

fn project_status(report: &Value, name: &str) -> String {
    report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| {
            project["root"]
                .as_str()
                .unwrap()
                .ends_with(&format!("/{name}"))
        })
        .unwrap_or_else(|| panic!("missing project {name} in {report}"))["status"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn mixed_workspace_separates_pass_warn_and_fail() {
    let dir = fixture("mixed_workspace");

    let output = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);

    assert_eq!(project_status(&report, "clean-service"), "pass");
    assert_eq!(project_status(&report, "warned-service"), "fail");
    assert_eq!(project_status(&report, "broken-service"), "fail");
    assert_eq!(report["summary"]["projects_passed"], 1);
    assert_eq!(report["summary"]["projects_failed"], 2);

    let warned = report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| {
            project["root"]
                .as_str()
                .unwrap()
                .ends_with("/warned-service")
        })
        .unwrap();
    let violations = warned["violations"].as_array().unwrap();
    assert_eq!(violations.len(), 1, "{warned}");
    assert_eq!(violations[0]["severity"], "warn");
    assert_eq!(violations[0]["check"], "ci_triggers");

    let broken = report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| {
            project["root"]
                .as_str()
                .unwrap()
                .ends_with("/broken-service")
        })
        .unwrap();
    assert!(
        broken["violations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|violation| violation["severity"] == "error"),
        "{broken}"
    );
}

#[test]
fn closing_star_line_rates_a_whole_workspace() {
    let dir = fixture("rated_workspace");

    let output = run(&["scan", "."], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("Stars: 1.5 average (★★☆☆☆ ×1 · ★☆☆☆☆ ×1) | Targets: ★★☆☆☆ ×2"),
        "stdout: {stdout}"
    );

    // The GitHub format carries the same closing rating in its summary notice.
    let output = run(&["scan", ".", "--format", "github"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("::notice title=lintlint::2 passed, 0 failed, 0 skipped (0 error(s), 0 warning(s)) | Stars: 1.5 average (★★☆☆☆ ×1 · ★☆☆☆☆ ×1) | Targets: ★★☆☆☆ ×2"),
        "stdout: {stdout}"
    );
}

#[test]
fn badge_flag_writes_the_star_rating_into_each_readme() {
    let dir = fixture("rated_workspace");

    let output = run(&["scan", ".", "--badge"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");

    // alpha reaches Wired, beta stays at Base, and each badge sits under the
    // README title.
    let alpha = readme(&dir.path().join("alpha").join("README.md"));
    assert!(
        alpha.starts_with(
            "[![lintlint star rating](https://img.shields.io/static/v1?label=lintlint&message=%E2%98%85%E2%98%85%E2%98%86%E2%98%86%E2%98%86&color=orange)]"
        ),
        "{alpha}"
    );
    assert!(alpha.contains("\n\n# alpha\n"), "{alpha}");
    let beta = readme(&dir.path().join("beta").join("README.md"));
    assert!(
        beta.contains("message=%E2%98%85%E2%98%86%E2%98%86%E2%98%86%E2%98%86&"),
        "{beta}"
    );
    assert!(beta.contains("&color=orange"), "{beta}");

    // A second run refreshes the badge in place instead of adding another.
    let output = run(&["scan", ".", "--badge"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let alpha = readme(&dir.path().join("alpha").join("README.md"));
    assert_eq!(alpha.matches("lintlint star rating").count(), 1, "{alpha}");
}

#[test]
fn badge_flag_writes_the_readme_flavour_it_finds() {
    let dir = fixture("badge_formats");
    let rst_path = dir.path().join("docs-rst").join("README.rst");
    let adoc_path = dir.path().join("docs-adoc").join("README.adoc");
    let markdown_path = dir.path().join("docs-markdown").join("README.markdown");
    let asciidoc_path = dir.path().join("docs-asciidoc").join("README.asciidoc");

    // A dry run prints every snippet and leaves the READMEs untouched.
    let output = run(&["scan", ".", "--badge", "--dry-run"], dir.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    assert!(
        stderr.contains(".. image:: https://img.shields.io/"),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains("image:https://img.shields.io/"),
        "stderr: {stderr}"
    );
    // Windows prints backslash-separated paths in the dry-run listing.
    assert!(stderr.contains("README.markdown"), "stderr: {stderr}");
    assert!(stderr.contains("README.asciidoc"), "stderr: {stderr}");
    assert!(
        stderr.contains("dry run: 4 badge(s) planned, no files were changed"),
        "stderr: {stderr}"
    );
    for path in [&rst_path, &adoc_path, &markdown_path, &asciidoc_path] {
        assert!(
            !fs::read_to_string(path).unwrap().contains("img.shields.io"),
            "{}",
            path.display()
        );
    }

    let output = run(&["scan", ".", "--badge"], dir.path());
    assert_eq!(output.status.code(), Some(0));

    let rst = readme(&rst_path);
    assert!(
        rst.starts_with(".. image:: https://img.shields.io/static/v1?label=lintlint"),
        "{rst}"
    );
    assert!(rst.contains("\n\nalpha\n=====\n"), "{rst}");
    assert!(
        rst.contains(
            "\n   :target: https://github.com/kassoulet/lintlint\n   :alt: lintlint star rating\n"
        ),
        "{rst}"
    );

    let adoc = readme(&adoc_path);
    assert!(
        adoc.starts_with("image:https://img.shields.io/static/v1?label=lintlint"),
        "{adoc}"
    );
    assert!(adoc.contains("\n\n= beta\n:toc:\n"), "{adoc}");
    assert!(
        adoc.contains("[lintlint star rating,link=https://github.com/kassoulet/lintlint]"),
        "{adoc}"
    );

    let markdown = readme(&markdown_path);
    assert!(
        markdown.starts_with(
            "[![lintlint star rating](https://img.shields.io/static/v1?label=lintlint"
        ),
        "{markdown}"
    );
    assert!(markdown.contains("\n\n# gamma\n"), "{markdown}");
    let asciidoc = readme(&asciidoc_path);
    assert!(
        asciidoc.starts_with("image:https://img.shields.io/static/v1?label=lintlint"),
        "{asciidoc}"
    );
    assert!(asciidoc.contains("\n\n= delta\n:toc:\n"), "{asciidoc}");

    // A second run refreshes each directive instead of stacking another.
    run(&["scan", ".", "--badge"], dir.path());
    let rst = readme(&rst_path);
    assert_eq!(rst.matches(".. image::").count(), 1, "{rst}");
    assert_eq!(rst.matches(":target:").count(), 1, "{rst}");
    let adoc = fs::read_to_string(&adoc_path).unwrap();
    assert_eq!(
        adoc.matches("image:https://img.shields.io").count(),
        1,
        "{adoc}"
    );
    let markdown = fs::read_to_string(&markdown_path).unwrap();
    assert_eq!(
        markdown.matches("[![lintlint star rating]").count(),
        1,
        "{markdown}"
    );
    let asciidoc = fs::read_to_string(&asciidoc_path).unwrap();
    assert_eq!(
        asciidoc.matches("image:https://img.shields.io").count(),
        1,
        "{asciidoc}"
    );
}

#[test]
fn stale_readme_badge_is_reported() {
    let dir = fixture("stale_badge");

    // `current` advertises the rating it earns, while `stale` still shows the
    // top tier it held before the ladder changed.
    let output = run(
        &["scan", ".", "--format", "json", "--fail-on", "warn"],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    let project = |name: &str| {
        report["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|project| project["root"].as_str().unwrap_or_default().ends_with(name))
            .unwrap_or_else(|| panic!("no {name} project: {report}"))
    };

    let current = project("current");
    assert_eq!(current["status"], "pass", "{current}");

    let stale = project("stale");
    assert_eq!(stale["status"], "fail", "{stale}");
    let violation = stale["violations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|violation| violation["check"] == "readme_badge")
        .unwrap_or_else(|| panic!("no readme_badge finding: {stale}"));
    let message = violation["message"].as_str().unwrap_or_default();
    assert!(message.contains("★★★★★"), "{violation}");
    assert!(message.contains("★★☆☆☆"), "{violation}");

    // A badge written by an older lintlint can carry the right stars and an
    // outdated repository link; the check reports that too.
    let wrong = project("wrong-link");
    let violation = wrong["violations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|violation| violation["check"] == "readme_badge")
        .unwrap_or_else(|| panic!("no readme_badge finding: {wrong}"));
    assert!(
        violation["message"]
            .as_str()
            .unwrap_or_default()
            .contains(
                "links to https://github.com/lintlint/lintlint instead of https://github.com/kassoulet/lintlint"
            ),
        "{violation}"
    );

    // `--fix` rewrites both the stale stars and the old link.
    let output = run(&["scan", ".", "--fix", "--format", "json"], dir.path());
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let readme = fs::read_to_string(dir.path().join("wrong-link").join("README.md")).unwrap();
    assert!(
        readme.contains("(https://github.com/kassoulet/lintlint)"),
        "{readme}"
    );
    assert!(!readme.contains("github.com/lintlint/lintlint"), "{readme}");
}

#[test]
fn a_stale_badge_caps_the_rating_and_fix_refreshes_it() {
    const CONFIG: &str = r#"
[profiles.repo]
detect_all = [".git"]

[profiles.repo.stars.1]
require_git = true

[profiles.repo.stars.2]
require_license = true

[profiles.repo.stars.3]
required_files = [".gitignore"]

[profiles.repo.stars.4]
required_files = ["SECURITY.md"]

[profiles.repo.stars.5]
required_files = ["CONTRIBUTING.md"]
"#;
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join(".lintlint.toml"), CONFIG);
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write(&dir.path().join(".gitignore"), "");
    write(&dir.path().join("LICENSE"), "MIT\n");
    write(&dir.path().join("SECURITY.md"), "");
    write(&dir.path().join("CONTRIBUTING.md"), "");
    let readme_path = dir.path().join("README.md");
    write(
        &readme_path,
        "# demo\n\n[![lintlint star rating](https://img.shields.io/static/v1?label=lintlint&message=%E2%98%85%E2%98%86%E2%98%86%E2%98%86%E2%98%86&color=red)](https://github.com/kassoulet/lintlint)\n",
    );

    // The project earns all five tiers, but the one-star badge blocks the
    // Audited level it is attached to.
    let output = run(
        &["scan", ".", "--format", "json", "--fail-on", "warn"],
        dir.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    let project = &report["projects"][0];
    assert_eq!(project["stars"]["achieved"], 3, "{report}");
    assert!(
        project["stars"]["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|blocker| blocker["check"] == "README badge" && blocker["star"] == 4),
        "{report}"
    );

    // `--fix` rewrites the badge to the rating the project really holds, so
    // the re-audited report passes at five stars.
    let output = run(&["scan", ".", "--fix", "--format", "json"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let report = json(&output);
    let project = &report["projects"][0];
    let fix = project["fixes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|fix| fix["action"] == "badges")
        .unwrap_or_else(|| panic!("no badges fix: {report}"));
    assert_eq!(fix["applied"], true, "{fix}");
    assert_eq!(project["stars"]["achieved"], 5, "{report}");
    let readme = fs::read_to_string(&readme_path).unwrap();
    assert!(
        readme.contains("message=%E2%98%85%E2%98%85%E2%98%85%E2%98%85%E2%98%85&"),
        "{readme}"
    );
    assert_eq!(
        readme.matches("lintlint star rating").count(),
        1,
        "{readme}"
    );
}

#[test]
fn category_workspace_skips_ci_findings() {
    let dir = fixture("category_workspace");

    let failing = run(&["scan", ".", "--format", "json"], dir.path());
    assert_eq!(failing.status.code(), Some(1));
    let report = json(&failing);
    assert_eq!(project_status(&report, "clean-service"), "pass");
    assert_eq!(project_status(&report, "broken-ci-service"), "fail");
    assert_eq!(report["summary"]["violations_error"], 1);

    let skipped = run(
        &["scan", ".", "--skip", "ci", "--format", "json"],
        dir.path(),
    );
    assert_eq!(
        skipped.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&skipped.stderr)
    );
    let report = json(&skipped);
    assert_eq!(project_status(&report, "clean-service"), "pass");
    assert_eq!(project_status(&report, "broken-ci-service"), "pass");
    assert_eq!(report["summary"]["violations_error"], 0);
    assert_eq!(report["summary"]["violations_warn"], 0);
}

/// Profile detection for the stacks the corpus skipped: each fixture holds the
/// marker its stack ships with, and the scan names that profile instead of
/// skipping the project.
#[test]
fn builtin_profiles_cover_the_corpus_stacks() {
    for (fixture_name, profile) in [
        ("go_project", "go"),
        ("jvm_project", "jvm"),
        ("cmake_project", "cmake-cpp"),
        ("shell_project", "shell"),
        ("shell_ci_project", "shell"),
        ("kotlin_project", "kotlin"),
        ("kotlin_gradle_project", "kotlin"),
    ] {
        let dir = fixture(fixture_name);
        // Fixtures cannot ship `.git` trees, and the stack detection needs
        // a project marker: a scan of a fixture without one has no project.
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        // A fixture that misses a check exits 1; a usage or configuration
        // error exits 2 and is a real failure.
        let output = run(&["scan", ".", "--format", "json"], dir.path());
        assert!(
            matches!(output.status.code(), Some(0 | 1)),
            "{fixture_name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let names: Vec<&str> = report["projects"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|project| project["profile"].as_str())
            .collect();
        assert!(
            names
                .iter()
                .any(|name| name.split(", ").any(|part| part == profile)),
            "{fixture_name}: {names:?}"
        );
    }

    // A CI job that runs `shellcheck` is not a shell project on its own.
    let dir = fixture("shell_no_script_project");
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    let output = run(&["scan", ".", "--format", "json"], dir.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let names: Vec<&str> = report["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|project| project["profile"].as_str())
        .collect();
    assert!(
        !names.iter().any(|name| name.contains("shell")),
        "shell_no_script_project: {names:?}"
    );
}

#[test]
fn a_language_tool_caps_the_rating_while_the_repo_ladder_passes() {
    // The repository profile rates the shared files and reaches Wired; the
    // shell profile only attaches its missing tool to the Wired level, so the
    // language finding caps the rating without blocking the repo ladder.
    const CONFIG: &str = r#"
[profiles.repo]
detect_all = [".git"]

[profiles.repo.checks]
require_git = true
require_ci = true

[profiles.repo.stars.1]
require_git = true

[profiles.repo.stars.2]
require_ci = true

[profiles.repo.check_levels]
"git repository" = 1
"ci " = 2

[profiles.shell]
detect_shell_scripts = true

[profiles.shell.checks]
required_tools = ["shellcheck"]

[profiles.shell.check_levels]
"required tool" = 2
"#;
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join(".lintlint.toml"), CONFIG);
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write(&dir.path().join(".gitignore"), "*~\n");
    write(&dir.path().join("script.sh"), "#!/bin/sh\necho hi\n");
    write(
        &dir.path().join(".github/workflows/ci.yml"),
        "on:\n  push:\n\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n",
    );

    let report = json(&run(&["scan", ".", "--format", "json"], dir.path()));
    let project = &report["projects"][0];
    assert_eq!(project["status"], "fail", "{report}");
    let stars = &project["stars"];
    assert_eq!(stars["achieved"], 1, "{report}");
    assert_eq!(stars["target"], 2);
    // The repository ladder's criteria all pass, so the missing tool is the
    // only blocker and it is attached to the Wired level.
    let blockers = stars["blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 1, "{blockers:?}");
    assert!(
        blockers[0]["message"]
            .as_str()
            .unwrap_or("")
            .contains("shellcheck"),
        "{blockers:?}"
    );
    assert_eq!(blockers[0]["star"], 2, "{blockers:?}");
}

#[test]
fn a_profile_can_clear_a_builtin_check_level() {
    // `none` removes the built-in entry, so the check is no longer attached
    // to a level and the scan fails instead of silently ignoring it.
    const CONFIG: &str = r#"
[profiles.repo]
detect_all = [".git"]

[profiles.repo.checks]
require_git = true

[profiles.repo.check_levels]
"git repository" = "none"
"#;
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join(".lintlint.toml"), CONFIG);
    fs::create_dir_all(dir.path().join(".git")).unwrap();

    let report = json(&run(&["scan", ".", "--format", "json"], dir.path()));
    let project = &report["projects"][0];
    assert_eq!(project["status"], "fail", "{report}");
    let violation = project["violations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|violation| violation["check"] == "check_levels")
        .unwrap_or_else(|| panic!("no check_levels finding: {report}"));
    assert!(
        violation["message"]
            .as_str()
            .unwrap_or("")
            .contains("git repository"),
        "{violation}"
    );
}
