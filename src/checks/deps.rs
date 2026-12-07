//! Dependency and lockfile hygiene.
//!
//! The checks are purely static: manifests are parsed with `toml`/`serde_json`
//! and lockfiles are only checked for existence and git tracking.

use std::collections::{BTreeSet, HashMap};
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
        // A `go.work` root holds no lockfile of its own: each used module
        // keeps its own `go.sum` and is scanned as its own project.
        if requirement.candidates.iter().all(|name| *name == "go.sum")
            && root.join("go.work").is_file()
            && !root.join("go.mod").is_file()
            && !root.join("go.sum").is_file()
        {
            continue;
        }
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
            // Any Python package manager's lockfile pins the graph: uv,
            // Poetry, PDM or a PEP 751 `pylock.toml`.
            &["uv.lock", "poetry.lock", "pdm.lock", "pylock.toml"],
            "pyproject.toml declares dependencies",
        ));
    }
    if node_declares_dependencies(root) {
        requirements.push(LockRequirement::new(
            &[
                "package-lock.json",
                "pnpm-lock.yaml",
                "yarn.lock",
                "bun.lock",
                "bun.lockb",
            ],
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
        .any(|(_, table)| !table.is_empty())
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
                .any(|(_, table)| !table.is_empty())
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
        if let Ok(document) = toml::from_str::<Value>(&contents) {
            // One dependency declared in several sections (for example
            // `[dependencies]` and `[dev-dependencies]`) is one requirement.
            let mut reported = BTreeSet::new();
            for (section, table) in cargo_dep_tables(&document) {
                for (name, value) in table {
                    let Some(spec) = dep_version(value) else {
                        continue;
                    };
                    if !cargo_spec_is_loose(&spec) {
                        continue;
                    }
                    if !reported.insert((name.clone(), spec.clone())) {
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
                    violations.push(
                        match declaration_line(&contents, &section, name)
                            .or_else(|| line_of(&contents, name))
                        {
                            Some(line) => violation.with_file_line("Cargo.toml", line),
                            None => violation.with_file("Cargo.toml"),
                        },
                    );
                }
            }
        }
    }

    if let Ok(contents) = fs::read_to_string(root.join("pyproject.toml")) {
        if let Ok(document) = toml::from_str::<Value>(&contents) {
            let mut reported = BTreeSet::new();
            let mut next_line: HashMap<String, usize> = HashMap::new();
            for requirement in python_requirements(&document) {
                let name = requirement_name(&requirement);
                // Requirements of one name are matched to their declarations
                // in file order, so a second specifier points at its own line.
                let occurrence = next_line.entry(name.clone()).or_insert(0);
                let index = *occurrence;
                *occurrence += 1;

                if !python_requirement_is_loose(&requirement) {
                    continue;
                }
                // The same requirement in several groups (for example `dev`
                // and `test`) is one finding, not one per group.
                if !reported.insert(requirement.clone()) {
                    continue;
                }
                let violation = Violation::new(
                    "wildcard_deps",
                    Severity::Warn,
                    format!("Dependency \"{name}\" is not pinned: \"{requirement}\""),
                )
                .with_hint("pin the requirement to a bounded specifier");
                violations.push(match nth_line_of(&contents, &name, index) {
                    Some(line) => violation.with_file_line("pyproject.toml", line),
                    None => violation.with_file("pyproject.toml"),
                });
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
        let relative =
            crate::report::display_path(directory.strip_prefix(root).unwrap_or(&directory));
        let manifest = format!("{relative}/Cargo.toml");
        // The member's manifest text locates each declaration, so a crate
        // listed in several dependency tables points at the right line.
        let contents = fs::read_to_string(directory.join("Cargo.toml")).ok();

        for (section, table) in cargo_dep_tables(&member) {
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
                let violation = Violation::new(
                    "workspace_deps",
                    Severity::Warn,
                    format!(
                        "Workspace member pins \"{name}\" to \"{version}\" instead of inheriting \"{workspace_version}\" from [workspace.dependencies] (use {{ workspace = true }})"
                    ),
                );
                let line = contents
                    .as_deref()
                    .and_then(|contents| declaration_line(contents, &section, name));
                violations.push(match line {
                    Some(line) => violation.with_file_line(manifest.clone(), line),
                    None => violation.with_file(manifest.clone()),
                });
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

/// Dependency tables with the section path that holds them, so a finding can
/// be pointed at its own declaration.
fn cargo_dep_tables(document: &Value) -> Vec<(String, &toml::map::Map<String, Value>)> {
    let mut tables = Vec::new();
    for name in CARGO_DEP_TABLES {
        if let Some(Value::Table(table)) = document.get(*name) {
            tables.push(((*name).to_string(), table));
        }
    }
    if let Some(Value::Table(workspace)) = document.get("workspace") {
        if let Some(Value::Table(table)) = workspace.get("dependencies") {
            tables.push(("workspace.dependencies".to_string(), table));
        }
    }
    if let Some(Value::Table(targets)) = document.get("target") {
        for (target_name, target) in targets {
            let Value::Table(target) = target else {
                continue;
            };
            for name in CARGO_DEP_TABLES {
                if let Some(Value::Table(table)) = target.get(*name) {
                    tables.push((format!("target.{target_name}.{name}"), table));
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

pub fn check_advisory(root: &Path, tools: &[String]) -> Vec<Violation> {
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

/// Tools that audit dependency licences.
const LICENSE_AUDIT_TOOLS: &[&str] = &[
    "cargo deny",
    "cargo-about",
    "pip-licenses",
    "license-checker",
    "liccheck",
    "scancode",
];

/// Vulnerability scanners any of which satisfies `require_vulnerability_scan`.
const VULNERABILITY_SCANNERS: &[&str] = &[
    "cargo audit",
    "uv audit",
    "pip-audit",
    "safety check",
    "npm audit",
    "bun audit",
    "cargo deny",
    "pnpm audit",
    "govulncheck",
    "bundler-audit",
    "bundle audit",
    "osv-scanner",
    "dependency-review",
];

/// A dependency vulnerability scanner runs in CI or hooks.
///
/// The tier only asks for continuous scanning, so any known scanner counts
/// instead of one violation per missing tool.
pub fn check_vulnerability_scan(root: &Path) -> Vec<Violation> {
    let files = ConfigFiles::load(root);
    if VULNERABILITY_SCANNERS
        .iter()
        .any(|tool| files.find_code(tool).is_some())
    {
        return Vec::new();
    }
    vec![
        Violation::new(
            "advisory",
            Severity::Error,
            "Missing dependency vulnerability scan: no cargo audit, uv audit, pip-audit, npm audit, bundler-audit or dependency-review step in CI or hooks",
        )
        .with_hint("add `cargo audit` or `uv audit` to CI or hooks"),
    ]
}

/// `osv-scanner` covers several ecosystems from one database.
pub fn check_osv_scanner(root: &Path) -> Vec<Violation> {
    let files = ConfigFiles::load(root);
    if files.find_code("osv-scanner").is_some() {
        return Vec::new();
    }
    vec![
        Violation::new(
            "osv_scanner",
            Severity::Error,
            "Missing OSV scan: no `osv-scanner` step in CI or hooks",
        )
        .with_hint("add `osv-scanner scan source -r .` to CI or hooks"),
    ]
}

/// Advisory ignores must say why they exist, so a suppression is revisited.
///
/// `audit.toml`, `deny.toml` and `.pip-audit.toml` all accept an ignore list;
/// a table entry with a `reason` or an expiry stays, a bare id does not.
pub fn check_ignored_advisories(root: &Path) -> Vec<Violation> {
    let mut violations = Vec::new();
    for name in ["audit.toml", "deny.toml", ".pip-audit.toml"] {
        let Ok(contents) = std::fs::read_to_string(root.join(name)) else {
            continue;
        };
        let Ok(document) = toml::from_str::<toml::Value>(&contents) else {
            continue;
        };
        for (id, justified) in ignored_advisories(&document) {
            if justified {
                continue;
            }
            violations.push(
                Violation::new(
                    "advisory_ignore",
                    Severity::Warn,
                    format!("Advisory ignore without a reason or expiry: \"{id}\""),
                )
                .with_file(name)
                .with_hint("add `reason = \"...\"` or `expires = \"YYYY-MM-DD\"` to the entry"),
            );
        }
    }
    violations
}

fn ignored_advisories(value: &toml::Value) -> Vec<(String, bool)> {
    let mut ignores = Vec::new();
    match value {
        toml::Value::Table(table) => {
            for (key, value) in table {
                if key == "ignore" || key == "ignored" {
                    let toml::Value::Array(entries) = value else {
                        continue;
                    };
                    for entry in entries {
                        match entry {
                            toml::Value::String(id) => ignores.push((id.clone(), false)),
                            toml::Value::Table(entry) => {
                                let id = entry
                                    .get("id")
                                    .and_then(toml::Value::as_str)
                                    .unwrap_or("unknown advisory")
                                    .to_string();
                                let justified =
                                    ["reason", "expires", "until", "date"].iter().any(|key| {
                                        entry
                                            .get(*key)
                                            .and_then(toml::Value::as_str)
                                            .is_some_and(|value| !value.trim().is_empty())
                                    });
                                ignores.push((id, justified));
                            }
                            _ => {}
                        }
                    }
                } else {
                    ignores.extend(ignored_advisories(value));
                }
            }
        }
        toml::Value::Array(values) => {
            for value in values {
                ignores.extend(ignored_advisories(value));
            }
        }
        _ => {}
    }
    ignores
}

/// A dependency licence audit runs in CI or hooks.
pub fn check_license_audit(root: &Path) -> Vec<Violation> {
    let files = ConfigFiles::load(root);
    if LICENSE_AUDIT_TOOLS
        .iter()
        .any(|tool| files.find_code(tool).is_some())
    {
        return Vec::new();
    }
    vec![
        Violation::new(
            "license_audit",
            Severity::Error,
            "Missing dependency licence audit: no cargo deny, pip-licenses, license-checker or cargo-about step in CI or hooks",
        )
        .with_hint("add a licence check such as `cargo deny check licenses` to CI or hooks"),
    ]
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
                        Value::String(spec) => requirements.push(poetry_requirement(name, spec)),
                        Value::Table(table) => {
                            if let Some(Value::String(version)) = table.get("version") {
                                requirements.push(poetry_requirement(name, version));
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

/// Poetry's inline `name = "spec"` form. A bare `*` needs a separator so the
/// finding reads `"rich *"` instead of `"rich*"`; other operators bind tightly.
fn poetry_requirement(name: &str, spec: &str) -> String {
    let spec = spec.trim();
    if spec.starts_with('*') {
        format!("{name} {spec}")
    } else {
        format!("{name}{spec}")
    }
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

/// Line of `name` declared in the table at `section` (a TOML table path such
/// as `dev-dependencies` or `workspace.dependencies`).
fn declaration_line(contents: &str, section: &str, name: &str) -> Option<usize> {
    let mut in_section = false;
    for (index, line) in contents.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            let header = trimmed
                .trim_start_matches('[')
                .trim_end_matches(']')
                .replace(['"', '\''], "");
            in_section = header.trim() == section;
            continue;
        }
        if !in_section {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix(name) else {
            continue;
        };
        if rest.trim_start().starts_with('=') {
            return Some(index + 1);
        }
    }
    None
}

fn line_of(contents: &str, needle: &str) -> Option<usize> {
    contents
        .lines()
        .position(|line| line.contains(needle))
        .map(|index| index + 1)
}

/// Line of the `occurrence`-th line containing `needle`, counting from zero.
fn nth_line_of(contents: &str, needle: &str, occurrence: usize) -> Option<usize> {
    contents
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(needle))
        .nth(occurrence)
        .map(|(index, _)| index + 1)
}

fn read_toml(path: &Path) -> Option<Value> {
    let contents = fs::read_to_string(path).ok()?;
    toml::from_str(&contents).ok()
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    let contents = fs::read_to_string(path).ok()?;
    serde_json::from_str(&contents).ok()
}

#[cfg(test)]
mod tests {
    use super::{
        cargo_spec_is_loose, check_ignored_advisories, check_license_audit, dep_version,
        python_requirement_is_loose, requirement_name,
    };

    #[test]
    fn advisory_ignores_need_a_reason_or_an_expiry() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_ignored_advisories(dir.path()).is_empty());

        std::fs::write(
            dir.path().join("audit.toml"),
            "[advisories]\nignore = [\n  \"RUSTSEC-0000-0000\",\n  { id = \"GHSA-1111-1111\", reason = \"no fix yet\" },\n]\n",
        )
        .unwrap();
        let violations = check_ignored_advisories(dir.path());
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("RUSTSEC-0000-0000"));

        std::fs::write(
            dir.path().join("audit.toml"),
            "[advisories]\nignore = [{ id = \"RUSTSEC-0000-0000\", expires = \"2027-01-01\" }]\n",
        )
        .unwrap();
        assert!(check_ignored_advisories(dir.path()).is_empty());
    }

    #[test]
    fn licence_audit_needs_a_configured_tool() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(check_license_audit(dir.path()).len(), 1);

        std::fs::write(
            dir.path().join(".pre-commit-config.yaml"),
            "repos:\n  - repo: local\n    hooks:\n      - id: licences\n        entry: cargo deny check licenses\n",
        )
        .unwrap();
        assert!(check_license_audit(dir.path()).is_empty());
    }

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
        let workspace: toml::Value = toml::from_str(
            "[workspace]\nmembers = [\"crates/*/*\"]\nexclude = [\"crates/skip\"]\n",
        )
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
    fn wildcard_findings_point_at_each_declaration() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\n\
             name = \"demo\"\n\
             version = \"0.1.0\"\n\
             \n\
             [dependencies]\n\
             serde = \"*\"\n\
             anyhow = \"*\"\n\
             \n\
             [dev-dependencies]\n\
             serde = \">=0.1\"\n\
             anyhow = \"*\"\n",
        )
        .unwrap();

        let violations = super::check_wildcards(dir.path());
        let mut found: Vec<(String, Option<usize>)> = violations
            .iter()
            .map(|violation| (violation.message.clone(), violation.line))
            .collect();
        found.sort();
        assert_eq!(
            found,
            vec![
                (
                    "Dependency \"anyhow\" uses an unbounded version specifier: \"*\"".to_string(),
                    Some(7)
                ),
                (
                    "Dependency \"serde\" uses an unbounded version specifier: \"*\"".to_string(),
                    Some(6)
                ),
                (
                    "Dependency \"serde\" uses an unbounded version specifier: \">=0.1\""
                        .to_string(),
                    Some(10)
                ),
            ]
        );
    }

    #[test]
    fn wildcard_findings_locate_target_specific_tables() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\n\
             name = \"demo\"\n\
             version = \"0.1.0\"\n\
             \n\
             [target.'cfg(unix)'.dependencies]\n\
             mio = \"*\"\n\
             \n\
             [target.\"cfg(windows)\".dependencies]\n\
             windows-sys = \">=0.1\"\n",
        )
        .unwrap();

        let violations = super::check_wildcards(dir.path());
        let lines: Vec<Option<usize>> = violations.iter().map(|violation| violation.line).collect();
        let mut lines = lines;
        lines.sort();
        assert_eq!(lines, vec![Some(6), Some(9)], "{violations:?}");
    }

    #[test]
    fn workspace_dependency_findings_point_at_the_member_declaration() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[workspace]\n\
             members = [\"app\"]\n\
             \n\
             [workspace.dependencies]\n\
             serde = \"1.0\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("app")).unwrap();
        std::fs::write(
            dir.path().join("app/Cargo.toml"),
            "[package]\n\
             name = \"app\"\n\
             version = \"0.1.0\"\n\
             \n\
             [dependencies]\n\
             serde = \"1.2\"\n",
        )
        .unwrap();

        let violations = super::check_workspace(dir.path());
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert_eq!(violations[0].file.as_deref(), Some("app/Cargo.toml"));
        assert_eq!(violations[0].line, Some(6));
    }

    #[test]
    fn poetry_bare_wildcard_keeps_the_name_separate() {
        assert_eq!(super::poetry_requirement("rich", "*"), "rich *");
        assert_eq!(super::poetry_requirement("requests", ">=2"), "requests>=2");
    }

    #[test]
    fn repeated_python_requirement_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\n\
             name = \"demo\"\n\
             dependencies = [\"requests>=2\"]\n\
             \n\
             [dependency-groups]\n\
             dev = [\"pytest>=8\"]\n\
             test = [\"pytest>=8\"]\n",
        )
        .unwrap();

        let violations = super::check_wildcards(dir.path());
        assert_eq!(violations.len(), 2, "{violations:?}");
        let pytest = violations
            .iter()
            .find(|violation| violation.message.contains("pytest"))
            .unwrap();
        assert_eq!(pytest.line, Some(6));
    }

    #[test]
    fn inherited_dependencies_have_no_version() {
        let inherited: toml::Value = toml::from_str("workspace = true").unwrap();
        assert_eq!(dep_version(&inherited), None);
        let pinned: toml::Value = toml::from_str("version = \"1\"").unwrap();
        assert_eq!(dep_version(&pinned).as_deref(), Some("1"));
    }
}
