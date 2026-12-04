//! Dependency and lockfile hygiene.
//!
//! The checks are purely static: manifests are parsed with `toml`/`serde_json`
//! and lockfiles are only checked for existence and git tracking.

use std::fs;
use std::path::{Path, PathBuf};

use toml::Value;

use crate::checks::ci_auditor::glob_match;
use crate::checks::token_scanner::ConfigFiles;
use crate::config::Profile;
use crate::report::{Severity, Violation};

const CARGO_DEP_TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

pub fn is_configured(profile: &Profile) -> bool {
    profile.checks.require_lockfile
        || profile.checks.forbid_wildcard_deps
        || profile.checks.check_workspace_deps
        || !profile.dependencies.lockfiles.is_empty()
        || !profile.dependencies.advisory_tools.is_empty()
}

pub fn check(root: &Path, profile: &Profile) -> Vec<Violation> {
    let mut violations = Vec::new();

    if profile.checks.require_lockfile || !profile.dependencies.lockfiles.is_empty() {
        violations.extend(check_lockfiles(root, profile));
    }
    if profile.checks.forbid_wildcard_deps {
        violations.extend(check_wildcards(root));
    }
    if profile.checks.check_workspace_deps {
        violations.extend(check_workspace(root));
    }
    if !profile.dependencies.advisory_tools.is_empty() {
        violations.extend(check_advisory(root, &profile.dependencies.advisory_tools));
    }

    violations
}

// ---------------------------------------------------------------------------
// Lockfiles
// ---------------------------------------------------------------------------

struct LockRequirement {
    /// Accepted file names: the first one that exists satisfies the check.
    candidates: Vec<String>,
    reason: String,
}

impl LockRequirement {
    fn new(candidates: &[&str], reason: &str) -> Self {
        Self {
            candidates: candidates.iter().map(|name| (*name).to_string()).collect(),
            reason: reason.to_string(),
        }
    }
}

fn check_lockfiles(root: &Path, profile: &Profile) -> Vec<Violation> {
    let requirements = if profile.dependencies.lockfiles.is_empty() {
        discovered_requirements(root)
    } else {
        profile
            .dependencies
            .lockfiles
            .iter()
            .map(|name| LockRequirement::new(&[name.as_str()], "listed in the profile"))
            .collect()
    };

    let mut violations = Vec::new();
    for requirement in requirements {
        let existing = requirement
            .candidates
            .iter()
            .find_map(|name| find_lockfile(root, name).map(|path| (name, path)));

        match existing {
            None => violations.push(
                Violation::new(
                    "lockfile",
                    Severity::Error,
                    format!(
                        "Missing lockfile: none of {} exists ({}); commit a lockfile so installs are reproducible",
                        requirement.candidates.join(", "),
                        requirement.reason
                    ),
                )
                .with_hint(
                    "generate a lockfile with the package manager in use and commit it",
                ),
            ),
            Some((name, path)) => {
                let holder = path.parent().unwrap_or(root);
                if crate::checks::hygiene::is_ignored(holder, name) {
                    violations.push(
                        Violation::new(
                            "lockfile",
                            Severity::Warn,
                            format!("Lockfile is ignored by .gitignore: {name}"),
                        )
                        .with_hint("remove the lockfile from .gitignore and commit it"),
                    );
                }
            }
        }
    }
    violations
}

/// The lockfile for `root`: its own file, or the one at the enclosing workspace
/// root. Cargo and uv keep a single lockfile for every workspace member.
fn find_lockfile(root: &Path, name: &str) -> Option<PathBuf> {
    let local = root.join(name);
    if local.is_file() {
        return Some(local);
    }
    for ancestor in root.ancestors().skip(1).take(7) {
        let candidate = ancestor.join(name);
        if candidate.is_file() && is_workspace_root(ancestor, name) {
            return Some(candidate);
        }
    }
    None
}

fn is_workspace_root(directory: &Path, lockfile: &str) -> bool {
    match lockfile {
        "Cargo.lock" => read_toml(&directory.join("Cargo.toml"))
            .is_some_and(|document| document.get("workspace").is_some()),
        "uv.lock" => read_toml(&directory.join("pyproject.toml")).is_some_and(|document| {
            document
                .get("tool")
                .and_then(|tool| tool.get("uv"))
                .and_then(|uv| uv.get("workspace"))
                .is_some()
        }),
        "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" => {
            read_json(&directory.join("package.json"))
                .is_some_and(|document| document.get("workspaces").is_some())
        }
        _ => false,
    }
}

/// Lockfiles implied by the manifests present at `root`.
fn discovered_requirements(root: &Path) -> Vec<LockRequirement> {
    let mut requirements = Vec::new();
    if cargo_declares_dependencies(root) {
        requirements.push(LockRequirement::new(
            &["Cargo.lock"],
            "Cargo.toml declares dependencies",
        ));
    }
    if python_declares_dependencies(root) {
        requirements.push(LockRequirement::new(
            &["uv.lock"],
            "pyproject.toml declares dependencies",
        ));
    }
    if node_declares_dependencies(root) {
        requirements.push(LockRequirement::new(
            &["package-lock.json", "pnpm-lock.yaml", "yarn.lock"],
            "package.json declares dependencies",
        ));
    }
    requirements
}

fn cargo_declares_dependencies(root: &Path) -> bool {
    let Some(document) = read_toml(&root.join("Cargo.toml")) else {
        return false;
    };
    if cargo_dep_tables(&document)
        .iter()
        .any(|table| !table.is_empty())
    {
        return true;
    }
    let Some(Value::Table(workspace)) = document.get("workspace") else {
        return false;
    };
    workspace_members(root, workspace)
        .iter()
        .any(|(_, member)| {
            cargo_dep_tables(member)
                .iter()
                .any(|table| !table.is_empty())
        })
}

fn python_declares_dependencies(root: &Path) -> bool {
    let Some(document) = read_toml(&root.join("pyproject.toml")) else {
        return false;
    };
    !python_requirements(&document).is_empty()
}

fn node_declares_dependencies(root: &Path) -> bool {
    let Some(document) = read_json(&root.join("package.json")) else {
        return false;
    };
    ["dependencies", "devDependencies", "peerDependencies"]
        .iter()
        .any(|key| {
            document
                .get(key)
                .and_then(|value| value.as_object())
                .map(|dependencies| !dependencies.is_empty())
                .unwrap_or(false)
        })
}

// ---------------------------------------------------------------------------
// Version constraints
// ---------------------------------------------------------------------------

fn check_wildcards(root: &Path) -> Vec<Violation> {
    let mut violations = Vec::new();

    if let Ok(contents) = fs::read_to_string(root.join("Cargo.toml")) {
        if let Ok(document) = contents.parse::<Value>() {
            for table in cargo_dep_tables(&document) {
                for (name, value) in table {
                    let Some(spec) = dep_version(value) else {
                        continue;
                    };
                    if !cargo_spec_is_loose(&spec) {
                        continue;
                    }
                    let violation = Violation::new(
                        "wildcard_deps",
                        Severity::Warn,
                        format!(
                            "Dependency \"{name}\" uses an unbounded version specifier: \"{spec}\""
                        ),
                    )
                    .with_hint("pin a version or a bounded range, e.g. \"1.2\" or \">=1.2,<2\"");
                    violations.push(located("Cargo.toml", &contents, name, violation));
                }
            }
        }
    }

    if let Ok(contents) = fs::read_to_string(root.join("pyproject.toml")) {
        if let Ok(document) = contents.parse::<Value>() {
            for requirement in python_requirements(&document) {
                if !python_requirement_is_loose(&requirement) {
                    continue;
                }
                let name = requirement_name(&requirement);
                let violation = Violation::new(
                    "wildcard_deps",
                    Severity::Warn,
                    format!("Dependency \"{name}\" is not pinned: \"{requirement}\""),
                )
                .with_hint("pin the requirement to a bounded specifier");
                violations.push(located("pyproject.toml", &contents, &name, violation));
            }
        }
    }

    violations
}

fn cargo_spec_is_loose(spec: &str) -> bool {
    let spec = spec.trim();
    spec == "*"
        || spec == ">=0.0.0"
        || (spec.starts_with(">=") && !spec.contains('<') && !spec.contains('*'))
}

fn python_requirement_is_loose(requirement: &str) -> bool {
    let requirement = requirement.split(';').next().unwrap_or(requirement).trim();
    if requirement.is_empty() || requirement.contains(" @ ") || requirement.contains("git+") {
        return false;
    }
    // `==4.2.*` is a bounded range, unlike a bare `4.2.*`.
    if requirement.contains("==") && requirement.contains(".*") {
        return false;
    }
    if requirement.contains('*') {
        return true;
    }
    // A lower bound alone leaves the upper end open, in Python as in Cargo.
    if requirement.contains(">=") && !requirement.contains('<') {
        return true;
    }
    // Poetry writes `^1.2` / `~1.2` for a bounded range.
    !requirement.contains(['>', '<', '=', '~', '!', '^'])
}

fn requirement_name(requirement: &str) -> String {
    let name: String = requirement
        .trim()
        .chars()
        .take_while(|character| {
            !matches!(
                character,
                '[' | ']' | '<' | '>' | '=' | '!' | '~' | '^' | ';' | '(' | ')' | '@' | '*' | ' '
            )
        })
        .collect();
    if name.is_empty() {
        requirement.trim().to_string()
    } else {
        name
    }
}

// ---------------------------------------------------------------------------
// Cargo workspace consistency
// ---------------------------------------------------------------------------

fn check_workspace(root: &Path) -> Vec<Violation> {
    let Some(document) = read_toml(&root.join("Cargo.toml")) else {
        return Vec::new();
    };
    let Some(Value::Table(workspace)) = document.get("workspace") else {
        return Vec::new();
    };
    let Some(Value::Table(workspace_dependencies)) = workspace.get("dependencies") else {
        return Vec::new();
    };

    let mut violations = Vec::new();
    for (directory, member) in workspace_members(root, workspace) {
        let relative = directory
            .strip_prefix(root)
            .unwrap_or(&directory)
            .display()
            .to_string();
        let manifest = format!("{relative}/Cargo.toml");

        for table in cargo_dep_tables(&member) {
            for (name, value) in table {
                let Some(workspace_value) = workspace_dependencies.get(name) else {
                    continue;
                };
                let Some(workspace_version) = dep_version(workspace_value) else {
                    continue;
                };
                let Some(version) = dep_version(value) else {
                    continue;
                };
                if version == workspace_version {
                    continue;
                }
                violations.push(
                    Violation::new(
                        "workspace_deps",
                        Severity::Warn,
                        format!(
                            "Workspace member pins \"{name}\" to \"{version}\" instead of inheriting \"{workspace_version}\" from [workspace.dependencies] (use {{ workspace = true }})"
                        ),
                    )
                    .with_file(manifest.clone()),
                );
            }
        }
    }
    violations
}

/// Version declared by a dependency value, unless it is inherited, path-based
/// or git-based (those are pinned by their source instead).
fn dep_version(value: &Value) -> Option<String> {
    match value {
        Value::String(version) => {
            let version = version.trim();
            if version.is_empty() {
                None
            } else {
                Some(version.to_string())
            }
        }
        Value::Table(table) => {
            if table.contains_key("workspace")
                || table.contains_key("git")
                || table.contains_key("path")
            {
                return None;
            }
            match table.get("version") {
                Some(Value::String(version)) => Some(version.trim().to_string()),
                _ => None,
            }
        }
        _ => None,
    }
}

fn cargo_dep_tables(document: &Value) -> Vec<&toml::map::Map<String, Value>> {
    let mut tables = Vec::new();
    for name in CARGO_DEP_TABLES {
        if let Some(Value::Table(table)) = document.get(*name) {
            tables.push(table);
        }
    }
    if let Some(Value::Table(workspace)) = document.get("workspace") {
        if let Some(Value::Table(table)) = workspace.get("dependencies") {
            tables.push(table);
        }
    }
    if let Some(Value::Table(targets)) = document.get("target") {
        for target in targets.values() {
            let Value::Table(target) = target else {
                continue;
            };
            for name in CARGO_DEP_TABLES {
                if let Some(Value::Table(table)) = target.get(*name) {
                    tables.push(table);
                }
            }
        }
    }
    tables
}

fn workspace_members(
    root: &Path,
    workspace: &toml::map::Map<String, Value>,
) -> Vec<(PathBuf, Value)> {
    let excludes: Vec<String> = match workspace.get("exclude") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    };
    let mut directories = Vec::new();
    if let Some(Value::Array(members)) = workspace.get("members") {
        for member in members {
            let Some(pattern) = member.as_str() else {
                continue;
            };
            directories.extend(expand_member(root, pattern));
        }
    }
    directories.retain(|directory| match directory.strip_prefix(root) {
        Ok(relative) => !is_excluded(relative, &excludes),
        Err(_) => true,
    });

    let mut documents = Vec::new();
    for directory in directories {
        if let Some(document) = read_toml(&directory.join("Cargo.toml")) {
            documents.push((directory, document));
        }
    }
    documents
}

fn expand_member(root: &Path, pattern: &str) -> Vec<PathBuf> {
    expand_pattern(root, pattern)
        .into_iter()
        .filter(|directory| directory.join("Cargo.toml").is_file())
        .collect()
}

/// Expand a Cargo member pattern one path component at a time, so several
/// wildcards (`crates/*/tools`) and recursive `**` both work.
fn expand_pattern(root: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut matches = vec![root.to_path_buf()];
    for component in pattern
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
    {
        let mut next = Vec::new();
        for base in matches {
            if component == "**" {
                collect_directories(&base, 4, &mut next);
            } else if component.contains(['*', '?', '[']) {
                let Ok(entries) = fs::read_dir(&base) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if glob_match(component, &name) && entry.path().is_dir() {
                        next.push(entry.path());
                    }
                }
            } else {
                let path = base.join(component);
                if path.is_dir() {
                    next.push(path);
                }
            }
        }
        matches = next;
        if matches.is_empty() {
            break;
        }
    }
    matches
}

fn collect_directories(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        if entry.file_name().to_string_lossy() == ".git" {
            continue;
        }
        out.push(entry.path());
        collect_directories(&entry.path(), depth - 1, out);
    }
}

/// Whether a member path is covered by `workspace.exclude`. Excluding a
/// directory also excludes everything below it.
fn is_excluded(relative: &Path, excludes: &[String]) -> bool {
    let ancestors: Vec<String> = relative
        .ancestors()
        .filter(|path| !path.as_os_str().is_empty())
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect();
    excludes.iter().any(|pattern| {
        let pattern = pattern.trim().trim_end_matches('/');
        !pattern.is_empty() && ancestors.iter().any(|path| glob_match(pattern, path))
    })
}

// ---------------------------------------------------------------------------
// Advisory gates
// ---------------------------------------------------------------------------

fn check_advisory(root: &Path, tools: &[String]) -> Vec<Violation> {
    let files = ConfigFiles::load(root);
    let mut violations = Vec::new();
    for tool in tools {
        if files.find_code(tool).is_some() {
            continue;
        }
        violations.push(Violation::new(
            "advisory",
            Severity::Error,
            format!(
                "Missing dependency advisory gate: \"{tool}\" is not configured in CI or hooks"
            ),
        ));
    }
    violations
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn python_requirements(document: &Value) -> Vec<String> {
    let mut requirements = Vec::new();

    if let Some(project) = document.get("project") {
        collect_string_array(project.get("dependencies"), &mut requirements);
        if let Some(Value::Table(optional)) = project.get("optional-dependencies") {
            for value in optional.values() {
                collect_string_array(Some(value), &mut requirements);
            }
        }
    }

    if let Some(Value::Table(groups)) = document.get("dependency-groups") {
        for value in groups.values() {
            collect_string_array(Some(value), &mut requirements);
        }
    }

    if let Some(Value::Table(tool)) = document.get("tool") {
        if let Some(Value::Table(poetry)) = tool.get("poetry") {
            if let Some(Value::Table(dependencies)) = poetry.get("dependencies") {
                for (name, value) in dependencies {
                    if name == "python" {
                        continue;
                    }
                    match value {
                        Value::String(spec) => requirements.push(format!("{name}{spec}")),
                        Value::Table(table) => {
                            if let Some(Value::String(version)) = table.get("version") {
                                requirements.push(format!("{name}{version}"));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    requirements
}

fn collect_string_array(value: Option<&Value>, out: &mut Vec<String>) {
    let Some(Value::Array(items)) = value else {
        return;
    };
    for item in items {
        if let Value::String(text) = item {
            out.push(text.clone());
        }
    }
}

fn located(file: &str, contents: &str, needle: &str, violation: Violation) -> Violation {
    match line_of(contents, needle) {
        Some(line) => violation.with_file_line(file, line),
        None => violation.with_file(file),
    }
}

fn line_of(contents: &str, needle: &str) -> Option<usize> {
    contents
        .lines()
        .position(|line| line.contains(needle))
        .map(|index| index + 1)
}

fn read_toml(path: &Path) -> Option<Value> {
    let contents = fs::read_to_string(path).ok()?;
    contents.parse().ok()
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    let contents = fs::read_to_string(path).ok()?;
    serde_json::from_str(&contents).ok()
}

#[cfg(test)]
mod tests {
    use super::{cargo_spec_is_loose, dep_version, python_requirement_is_loose, requirement_name};

    #[test]
    fn member_globs_span_segments_and_honor_excludes() {
        let dir = tempfile::tempdir().unwrap();
        for path in ["crates/tools/a", "crates/tools/b", "crates/skip/c"] {
            std::fs::create_dir_all(dir.path().join(path)).unwrap();
            std::fs::write(
                dir.path().join(path).join("Cargo.toml"),
                "[package]\nname = \"member\"\n",
            )
            .unwrap();
        }
        let workspace: toml::Value =
            "[workspace]\nmembers = [\"crates/*/*\"]\nexclude = [\"crates/skip\"]\n"
                .parse()
                .unwrap();
        let table = workspace.get("workspace").unwrap().as_table().unwrap();
        let mut members: Vec<String> = super::workspace_members(dir.path(), table)
            .into_iter()
            .map(|(path, _)| {
                path.strip_prefix(dir.path())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        members.sort();
        assert_eq!(members, vec!["crates/tools/a", "crates/tools/b"]);
    }

    #[test]
    fn loose_cargo_specs() {
        assert!(cargo_spec_is_loose("*"));
        assert!(cargo_spec_is_loose(">=0.0.0"));
        assert!(cargo_spec_is_loose(">=1.2"));
        assert!(!cargo_spec_is_loose("1.2"));
        assert!(!cargo_spec_is_loose(">=1.2, <2"));
    }

    #[test]
    fn loose_python_requirements() {
        assert!(python_requirement_is_loose("requests"));
        assert!(python_requirement_is_loose("requests*"));
        assert!(python_requirement_is_loose("requests>=2"));
        assert!(!python_requirement_is_loose("requests>=2,<3"));
        assert!(!python_requirement_is_loose("django==4.2.*"));
        assert!(!python_requirement_is_loose("requests^2.31"));
        assert!(!python_requirement_is_loose("requests~=2.31"));
        assert!(!python_requirement_is_loose(
            "requests @ https://example.com/a.whl"
        ));
    }

    #[test]
    fn requirement_names() {
        assert_eq!(requirement_name("ruff>=0.5"), "ruff");
        assert_eq!(requirement_name("uvicorn[standard]==0.30"), "uvicorn");
        assert_eq!(requirement_name("requests^2.31"), "requests");
    }

    #[test]
    fn inherited_dependencies_have_no_version() {
        let inherited: toml::Value = toml::from_str("workspace = true").unwrap();
        assert_eq!(dep_version(&inherited), None);
        let pinned: toml::Value = toml::from_str("version = \"1\"").unwrap();
        assert_eq!(dep_version(&pinned).as_deref(), Some("1"));
    }
}
