//! Workspace intelligence: cross-repository drift, staleness signals and a
//! deterministic health score per project and for the whole workspace.
//!
//! Everything is read statically: manifests, workflow files and `.git`
//! metadata. The score depends only on the findings and the configured weights,
//! so two runs over the same tree produce the same number.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::ValueEnum;
use serde::Serialize;
use serde_norway::Value;

use crate::checks::ci_auditor::{CiKind, ci_sources, get, glob_match, load_workflows, on_key};
use crate::checks::git_hook;
use crate::checks::prek;
use crate::config::Settings;
use crate::diff;
use crate::report::{ProjectReport, Severity, Status, WorkspaceReport};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceFormat {
    Human,
    Json,
}

#[derive(Debug, Clone, Serialize)]
pub struct DriftValue {
    pub value: String,
    pub projects: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DriftDimension {
    pub dimension: String,
    pub values: Vec<DriftValue>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectHealth {
    pub root: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub status: Status,
    pub score: i64,
    pub grade: String,
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_commit_days: Option<u64>,
    pub stale: bool,
    /// Whether a CI pipeline runs on the default branch; `None` when there is
    /// no CI configuration or no git branch to compare against.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ci_default_branch: Option<bool>,
    /// `dimension=value` entries where this project differs from the workspace.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub drift: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DigestSummary {
    pub projects: usize,
    pub average_score: i64,
    pub grade: String,
    pub failing: usize,
    pub warning: usize,
    pub stale: usize,
    pub drift_dimensions: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Digest {
    pub schema_version: u32,
    pub tool: String,
    pub version: String,
    pub target: String,
    pub summary: DigestSummary,
    pub drift: Vec<DriftDimension>,
    pub projects: Vec<ProjectHealth>,
}

pub fn build(report: &WorkspaceReport, settings: &Settings, target: &str) -> Digest {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs() as i64)
        .unwrap_or(0);

    let facts: Vec<Facts> = report
        .projects
        .iter()
        .filter(|project| project.status != Status::Skipped)
        .map(Facts::collect)
        .collect();
    let (drift, outliers) = drift_dimensions(&facts);

    let mut projects = Vec::new();
    let mut scored = 0i64;
    let mut counted = 0i64;
    let mut summary = DigestSummary {
        projects: report.projects.len(),
        drift_dimensions: drift.len(),
        ..DigestSummary::default()
    };

    for project in &report.projects {
        let health = health_of(project, settings, now);
        match project.status {
            Status::Fail => summary.failing += 1,
            Status::Warn => summary.warning += 1,
            Status::Skipped | Status::Pass => {}
        }
        if health.stale {
            summary.stale += 1;
        }
        if project.status != Status::Skipped {
            scored += health.score;
            counted += 1;
        }

        projects.push(ProjectHealth {
            root: project.root.clone(),
            profile: project.profile.clone(),
            status: project.status,
            score: health.score,
            grade: health.grade,
            errors: health.errors,
            warnings: health.warnings,
            infos: health.infos,
            last_commit_days: health.last_commit_days,
            stale: health.stale,
            ci_default_branch: health.ci_default_branch,
            drift: outliers.get(&project.root).cloned().unwrap_or_default(),
            flags: health.flags,
        });
    }

    summary.average_score = if counted == 0 { 0 } else { scored / counted };
    summary.grade = grade_for(summary.average_score);

    Digest {
        schema_version: SCHEMA_VERSION,
        tool: "lintlint".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        target: target.to_string(),
        summary,
        drift,
        projects,
    }
}

pub fn write(digest: &Digest, format: WorkspaceFormat, out: &mut impl Write) -> io::Result<()> {
    match format {
        WorkspaceFormat::Human => human(digest, out),
        WorkspaceFormat::Json => {
            let encoded = serde_json::to_string_pretty(digest).map_err(io::Error::other)?;
            writeln!(out, "{encoded}")
        }
    }
}

fn human(digest: &Digest, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "lintlint v{} - Workspace Report", digest.version)?;
    writeln!(out, "Target: {}", digest.target)?;
    writeln!(
        out,
        "Projects: {} | Average score: {} ({})",
        digest.summary.projects, digest.summary.average_score, digest.summary.grade
    )?;
    writeln!(out)?;

    for project in &digest.projects {
        let status = match project.status {
            Status::Pass => "PASS",
            Status::Warn => "WARN",
            Status::Fail => "FAIL",
            Status::Skipped => "SKIP",
        };
        writeln!(
            out,
            "[{status}] {} (Profile: {}) score {} ({})",
            project.root,
            project.profile.as_deref().unwrap_or("none"),
            project.score,
            project.grade
        )?;
        if let Some(days) = project.last_commit_days {
            writeln!(out, "  last commit: {days} day(s) ago")?;
        }
        for flag in &project.flags {
            writeln!(out, "  ! {flag}")?;
        }
        for item in &project.drift {
            writeln!(out, "  ~ drift {item}")?;
        }
    }

    if !digest.drift.is_empty() {
        writeln!(out)?;
        writeln!(out, "Cross-repository drift:")?;
        for dimension in &digest.drift {
            let values: Vec<String> = dimension
                .values
                .iter()
                .map(|value| format!("{} ({})", value.value, value.projects.join(", ")))
                .collect();
            writeln!(out, "  {}: {}", dimension.dimension, values.join(" | "))?;
        }
    }

    writeln!(out)?;
    writeln!(
        out,
        "Summary: {} failing, {} warning, {} stale, {} drifted dimension(s)",
        digest.summary.failing,
        digest.summary.warning,
        digest.summary.stale,
        digest.summary.drift_dimensions
    )
}

struct Health {
    score: i64,
    grade: String,
    errors: usize,
    warnings: usize,
    infos: usize,
    last_commit_days: Option<u64>,
    stale: bool,
    ci_default_branch: Option<bool>,
    flags: Vec<String>,
}

fn health_of(project: &ProjectReport, settings: &Settings, now: i64) -> Health {
    let mut errors: usize = 0;
    let mut warnings: usize = 0;
    let mut infos: usize = 0;
    for violation in &project.violations {
        match violation.severity {
            Severity::Error => errors += 1,
            Severity::Warn => warnings += 1,
            Severity::Info => infos += 1,
        }
    }

    if project.status == Status::Skipped {
        return Health {
            score: 0,
            grade: "-".to_string(),
            errors,
            warnings,
            infos,
            last_commit_days: None,
            stale: false,
            ci_default_branch: None,
            flags: Vec::new(),
        };
    }

    let penalty = errors as i64 * settings.scoring.error
        + warnings as i64 * settings.scoring.warn
        + infos as i64 * settings.scoring.info;
    let score = (100 - penalty).clamp(0, 100);

    let root = Path::new(&project.root);
    let mut flags = Vec::new();

    let last_commit_days = diff::head_commit_time(root).map(|timestamp| age_days(now, timestamp));
    let stale = last_commit_days
        .map(|days| days > settings.stale_after_days)
        .unwrap_or(false);
    if stale {
        flags.push(format!(
            "last commit {} day(s) ago",
            last_commit_days.unwrap_or_default()
        ));
    }

    let (ci_default_branch, ci_flag) = match ci_coverage(root) {
        CiCoverage::NoCi => (None, Some("no CI configuration".to_string())),
        CiCoverage::Covered => (Some(true), None),
        CiCoverage::NotCovered(branch) => (
            Some(false),
            Some(format!("no CI trigger for default branch {branch}")),
        ),
    };
    if let Some(flag) = ci_flag {
        flags.push(flag);
    }

    if let Some(common) = git_hook::git_common_dir(root) {
        if let Ok(contents) = fs::read_to_string(common.join("config")) {
            let (remotes, branches) = parse_git_config(&contents);
            if remotes.is_empty() {
                flags.push("no git remote configured".to_string());
            }
            if let Some(branch) = head_branch(root) {
                if let Some(branch_config) = branches.get(&branch) {
                    if let Some(remote) = branch_config.get("remote") {
                        if !remotes.contains(remote) {
                            flags.push(format!(
                                "branch {branch} tracks \"{remote}\", which is not a configured remote"
                            ));
                        }
                    }
                }
            }
        }
    } else {
        flags.push("no git repository".to_string());
    }

    Health {
        score,
        grade: grade_for(score),
        errors,
        warnings,
        infos,
        last_commit_days,
        stale,
        ci_default_branch,
        flags,
    }
}

fn age_days(now: i64, timestamp: i64) -> u64 {
    if now <= timestamp {
        0
    } else {
        ((now - timestamp) / 86_400) as u64
    }
}

fn grade_for(score: i64) -> String {
    let grade = if score >= 90 {
        "A"
    } else if score >= 80 {
        "B"
    } else if score >= 70 {
        "C"
    } else if score >= 60 {
        "D"
    } else {
        "F"
    };
    grade.to_string()
}

enum CiCoverage {
    NoCi,
    Covered,
    NotCovered(String),
}

fn ci_coverage(root: &Path) -> CiCoverage {
    let sources = ci_sources(root);
    if sources.is_empty() {
        return CiCoverage::NoCi;
    }
    let Some(branch) = head_branch(root) else {
        return CiCoverage::Covered;
    };

    for source in &sources {
        if source.kind != CiKind::Github {
            return CiCoverage::Covered;
        }
        let Some(document) = &source.doc else {
            continue;
        };
        if pushes_branch(document, &branch) {
            return CiCoverage::Covered;
        }
    }
    CiCoverage::NotCovered(branch)
}

fn pushes_branch(document: &Value, branch: &str) -> bool {
    let Some(on) = on_key_of(document) else {
        return false;
    };
    let push = match on {
        Value::String(name) => return name == "push",
        Value::Sequence(items) => return items.iter().any(|item| item.as_str() == Some("push")),
        Value::Mapping(mapping) => mapping
            .iter()
            .find(|(key, _)| key.as_str() == Some("push"))
            .map(|(_, value)| value),
        _ => None,
    };
    let Some(push) = push else {
        return false;
    };
    match get(push, "branches") {
        None => true,
        Some(Value::Sequence(patterns)) => patterns
            .iter()
            .filter_map(Value::as_str)
            .any(|pattern| glob_match(pattern, branch)),
        _ => true,
    }
}

fn on_key_of(document: &Value) -> Option<&Value> {
    match document {
        Value::Mapping(mapping) => on_key(mapping),
        _ => None,
    }
}

/// The default branch of the repository, not necessarily the checked-out one.
fn head_branch(root: &Path) -> Option<String> {
    let common = git_hook::git_common_dir(root)?;
    if let Some(branch) = remote_default_branch(&common) {
        return Some(branch);
    }
    if let Some(branch) = configured_default_branch(&common) {
        return Some(branch);
    }
    for candidate in ["main", "master"] {
        let present = git_hook::local_branches(root)
            .is_some_and(|branches| branches.iter().any(|branch| branch == candidate));
        if present {
            return Some(candidate.to_string());
        }
    }
    current_branch(&common)
}

/// `refs/remotes/origin/HEAD` names the default branch of a clone.
fn remote_default_branch(common: &Path) -> Option<String> {
    let head = fs::read_to_string(common.join("refs/remotes/origin/HEAD")).ok()?;
    let reference = head.trim().strip_prefix("ref:")?.trim();
    reference
        .strip_prefix("refs/remotes/origin/")
        .map(str::to_string)
}

/// `init.defaultBranch` from the repository config.
fn configured_default_branch(common: &Path) -> Option<String> {
    let contents = fs::read_to_string(common.join("config")).ok()?;
    let mut in_init = false;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_init = line[1..line.len() - 1].trim().eq_ignore_ascii_case("init");
            continue;
        }
        if !in_init {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim().eq_ignore_ascii_case("defaultBranch") {
                let value = value.trim().trim_matches('"');
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn current_branch(common: &Path) -> Option<String> {
    let head = fs::read_to_string(common.join("HEAD")).ok()?;
    let reference = head.trim().strip_prefix("ref:")?.trim();
    Some(
        reference
            .strip_prefix("refs/heads/")
            .unwrap_or(reference)
            .to_string(),
    )
}

fn parse_git_config(
    contents: &str,
) -> (BTreeSet<String>, BTreeMap<String, BTreeMap<String, String>>) {
    let mut remotes = BTreeSet::new();
    let mut branches: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut section = String::new();
    let mut subsection = String::new();

    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let inner = &line[1..line.len() - 1];
            match inner.split_once('"') {
                Some((name, rest)) => {
                    section = name.trim().to_ascii_lowercase();
                    subsection = rest.trim_end_matches('"').to_string();
                }
                None => {
                    section = inner.trim().to_ascii_lowercase();
                    subsection.clear();
                }
            }
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().trim_matches('"').to_string();
        match section.as_str() {
            "remote" => {
                if key == "url" && !subsection.is_empty() {
                    remotes.insert(subsection.clone());
                }
            }
            "branch" => {
                branches
                    .entry(subsection.clone())
                    .or_default()
                    .insert(key, value);
            }
            _ => {}
        }
    }

    (remotes, branches)
}

struct Facts {
    root: String,
    values: BTreeMap<String, String>,
}

impl Facts {
    fn collect(project: &ProjectReport) -> Self {
        let root = Path::new(&project.root);
        let mut values = BTreeMap::new();
        if let Some(value) = python_pin(root) {
            values.insert("python".to_string(), value);
        }
        if let Some(value) = rust_pin(root) {
            values.insert("rust".to_string(), value);
        }
        if let Some(value) = node_pin(root) {
            values.insert("node".to_string(), value);
        }
        for (dimension, version) in lockfile_versions(root) {
            values.insert(dimension, version);
        }
        for (dimension, version) in ci_runtime_pins(root) {
            values.insert(dimension, version);
        }
        if let Some(value) = prek::config_sources(root).into_iter().next() {
            values.insert("hooks".to_string(), value);
        }
        for (action, reference) in action_pins(root) {
            values.insert(format!("action {action}"), reference);
        }
        Self {
            root: project.root.clone(),
            values,
        }
    }
}

fn python_pin(root: &Path) -> Option<String> {
    if let Ok(contents) = fs::read_to_string(root.join(".python-version")) {
        if let Some(line) = contents
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with('#'))
        {
            return Some(line.to_string());
        }
    }
    let contents = fs::read_to_string(root.join("pyproject.toml")).ok()?;
    let document: toml::Value = toml::from_str(&contents).ok()?;
    document
        .get("project")?
        .get("requires-python")?
        .as_str()
        .map(str::to_string)
}

fn rust_pin(root: &Path) -> Option<String> {
    for name in ["rust-toolchain.toml", "rust-toolchain"] {
        let Ok(contents) = fs::read_to_string(root.join(name)) else {
            continue;
        };
        if let Ok(document) = toml::from_str::<toml::Value>(&contents) {
            if let Some(channel) = document
                .get("toolchain")
                .and_then(|toolchain| toolchain.get("channel"))
                .and_then(|channel| channel.as_str())
            {
                return Some(channel.to_string());
            }
        }
        if let Some(line) = contents
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with('['))
        {
            return Some(line.to_string());
        }
    }

    let contents = fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let document: toml::Value = toml::from_str(&contents).ok()?;
    document
        .get("package")?
        .get("rust-version")?
        .as_str()
        .map(str::to_string)
}

fn node_pin(root: &Path) -> Option<String> {
    let contents = fs::read_to_string(root.join("package.json")).ok()?;
    let document: serde_json::Value = serde_json::from_str(&contents).ok()?;
    document
        .get("engines")?
        .get("node")?
        .as_str()
        .map(str::to_string)
}

/// Lockfile format versions, which track the package-manager generation in
/// use. Each ecosystem is its own dimension so a npm/pnpm mix does not read as
/// drift.
fn lockfile_versions(root: &Path) -> BTreeMap<String, String> {
    let mut versions = BTreeMap::new();

    if let Ok(contents) = fs::read_to_string(root.join("package-lock.json")) {
        if let Ok(document) = serde_json::from_str::<serde_json::Value>(&contents) {
            if let Some(version) = json_scalar(&document["lockfileVersion"]) {
                versions.insert("lockfile npm".to_string(), version);
            }
        }
    }
    if let Ok(contents) = fs::read_to_string(root.join("yarn.lock")) {
        if let Some(version) = yarn_lock_version(&contents) {
            versions.insert("lockfile yarn".to_string(), version);
        }
    }
    if let Ok(contents) = fs::read_to_string(root.join("pnpm-lock.yaml")) {
        if let Ok(document) = serde_norway::from_str::<Value>(&contents) {
            if let Some(version) = get(&document, "lockfileVersion").and_then(scalar_string) {
                versions.insert("lockfile pnpm".to_string(), version);
            }
        }
    }

    for (file, key, dimension) in [
        ("uv.lock", "version", "lockfile uv"),
        ("poetry.lock", "lock-version", "lockfile poetry"),
        ("Cargo.lock", "version", "lockfile cargo"),
    ] {
        let Ok(contents) = fs::read_to_string(root.join(file)) else {
            continue;
        };
        let Ok(document) = toml::from_str::<toml::Value>(&contents) else {
            continue;
        };
        if let Some(version) = document.get(key).and_then(toml_scalar) {
            versions.insert(dimension.to_string(), version);
        }
    }

    versions
}

fn yarn_lock_version(contents: &str) -> Option<String> {
    let mut in_metadata = false;
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed == "__metadata:" {
            in_metadata = true;
            continue;
        }
        if in_metadata {
            if !line.starts_with(' ') && !line.starts_with('\t') {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("version:") {
                let version = rest.trim().trim_matches('"');
                if !version.is_empty() {
                    return Some(version.to_string());
                }
            }
        }
    }

    contents
        .lines()
        .find_map(|line| line.trim().strip_prefix("# yarn lockfile v"))
        .map(|version| version.trim().to_string())
        .filter(|version| !version.is_empty())
}

fn json_scalar(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => {
            Some(text.trim().to_string()).filter(|text| !text.is_empty())
        }
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn scalar_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.trim().to_string()).filter(|text| !text.is_empty()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn toml_scalar(value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::String(text) => Some(text.trim().to_string()).filter(|text| !text.is_empty()),
        toml::Value::Integer(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Maximum depth followed through local GitLab includes and reusable
/// workflows. Only local files are read: `project`/`remote` includes and
/// workflows in other repositories cannot be fetched without network access,
/// so they are skipped instead of guessed.
const INCLUDE_DEPTH: usize = 6;

/// Runtime versions pinned by CI: setup actions, local reusable workflows,
/// local GitLab includes and container images, so a repository still building
/// on an old runtime shows up as drift.
fn ci_runtime_pins(root: &Path) -> BTreeMap<String, String> {
    let mut pins: BTreeMap<String, String> = BTreeMap::new();

    let mut visited = BTreeSet::new();
    for workflow in load_workflows(root) {
        let Some(document) = &workflow.doc else {
            continue;
        };
        github_runtimes(root, document, &mut pins, &mut visited, 0);
    }

    let mut visited = BTreeSet::new();
    for source in ci_sources(root) {
        let Some(document) = &source.doc else {
            continue;
        };
        match source.kind {
            CiKind::Github => {}
            CiKind::Gitlab => gitlab_runtimes(root, document, &mut pins, &mut visited, 0),
            CiKind::CircleCi => {
                let mut images = Vec::new();
                container_images(document, &mut images);
                image_pins(&images, &mut pins);
            }
        }
    }

    pins
}

fn image_pins(images: &[String], pins: &mut BTreeMap<String, String>) {
    for image in images {
        if let Some((runtime, version)) = image_runtime(image) {
            pins.entry(format!("ci {runtime}")).or_insert(version);
        }
    }
}

fn github_runtimes(
    root: &Path,
    document: &Value,
    pins: &mut BTreeMap<String, String>,
    visited: &mut BTreeSet<String>,
    depth: usize,
) {
    if depth > INCLUDE_DEPTH {
        return;
    }
    let Some(Value::Mapping(jobs)) = get(document, "jobs") else {
        return;
    };
    for (_, job) in jobs {
        // Reusable workflow call: `jobs.<id>.uses: ./.github/workflows/x.yml`.
        if let Some(Value::String(uses)) = get(job, "uses") {
            follow_local_workflow(root, uses.trim(), pins, visited, depth);
        }
        let Some(Value::Sequence(steps)) = get(job, "steps") else {
            continue;
        };
        for step in steps {
            let Some(Value::String(uses)) = get(step, "uses") else {
                continue;
            };
            let uses = uses.trim();
            if follow_local_workflow(root, uses, pins, visited, depth) {
                continue;
            }
            if let Some((runtime, version)) = setup_runtime(uses, step) {
                pins.entry(format!("ci {runtime}")).or_insert(version);
            }
        }
    }
}

/// Follow `uses: ./path/to/workflow.yml`, returning whether it was a local
/// reusable workflow. Cross-repository calls are left alone.
fn follow_local_workflow(
    root: &Path,
    uses: &str,
    pins: &mut BTreeMap<String, String>,
    visited: &mut BTreeSet<String>,
    depth: usize,
) -> bool {
    let Some(relative) = local_workflow(uses) else {
        return false;
    };
    if visited.insert(relative.clone()) {
        if let Ok(contents) = fs::read_to_string(root.join(&relative)) {
            if let Ok(included) = serde_norway::from_str::<Value>(&contents) {
                github_runtimes(root, &included, pins, visited, depth + 1);
            }
        }
    }
    true
}

/// `.github/workflows/reusable.yml` called as `uses: ./...` (no `@ref`).
fn local_workflow(uses: &str) -> Option<String> {
    let path = uses.strip_prefix("./")?;
    let path = path.split('@').next()?.trim();
    if !(path.ends_with(".yml") || path.ends_with(".yaml")) {
        return None;
    }
    if path.split('/').any(|part| part == "..") {
        return None;
    }
    Some(path.to_string())
}

fn gitlab_runtimes(
    root: &Path,
    document: &Value,
    pins: &mut BTreeMap<String, String>,
    visited: &mut BTreeSet<String>,
    depth: usize,
) {
    if depth > INCLUDE_DEPTH {
        return;
    }
    let mut images = Vec::new();
    container_images(document, &mut images);
    image_pins(&images, pins);

    for relative in gitlab_local_includes(document) {
        if !visited.insert(relative.clone()) {
            continue;
        }
        let Ok(contents) = fs::read_to_string(root.join(&relative)) else {
            continue;
        };
        let Ok(included) = serde_norway::from_str::<Value>(&contents) else {
            continue;
        };
        gitlab_runtimes(root, &included, pins, visited, depth + 1);
    }
}

/// Local `include:` targets in a GitLab pipeline. `project`, `remote` and
/// `template` includes are not readable statically and are skipped.
fn gitlab_local_includes(document: &Value) -> Vec<String> {
    let Some(include) = get(document, "include") else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    match include {
        Value::String(path) => push_include(&mut paths, path),
        Value::Mapping(mapping) => collect_include(mapping, &mut paths),
        Value::Sequence(items) => {
            for item in items {
                match item {
                    Value::String(path) => push_include(&mut paths, path),
                    Value::Mapping(mapping) => collect_include(mapping, &mut paths),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    paths
}

fn collect_include(mapping: &serde_norway::Mapping, paths: &mut Vec<String>) {
    for (key, value) in mapping {
        if key.as_str() != Some("local") {
            continue;
        }
        match value {
            Value::String(path) => push_include(paths, path),
            Value::Sequence(items) => {
                for item in items {
                    if let Value::String(path) = item {
                        push_include(paths, path);
                    }
                }
            }
            _ => {}
        }
    }
}

fn push_include(paths: &mut Vec<String>, path: &str) {
    let path = path.trim().trim_start_matches("./").trim_start_matches('/');
    if path.is_empty() || path.contains("://") || path.split('/').any(|part| part == "..") {
        return;
    }
    paths.push(path.to_string());
}

fn setup_runtime(uses: &str, step: &Value) -> Option<(&'static str, String)> {
    let (action, reference) = uses.rsplit_once('@')?;
    let action = action.trim().to_ascii_lowercase();
    let (runtime, value) = match action.as_str() {
        "actions/setup-node" => ("node", runtime_input(step, "node-version")),
        "actions/setup-python" => ("python", runtime_input(step, "python-version")),
        "actions/setup-go" => ("go", runtime_input(step, "go-version")),
        "actions/setup-java" => ("java", runtime_input(step, "java-version")),
        "ruby/setup-ruby" => ("ruby", runtime_input(step, "ruby-version")),
        "oven-sh/setup-bun" => ("bun", runtime_input(step, "bun-version")),
        "pnpm/action-setup" => ("pnpm", runtime_input(step, "version")),
        "astral-sh/setup-uv" => ("uv", runtime_input(step, "version")),
        "actions-rust-lang/setup-rust-toolchain" => ("rust", runtime_input(step, "toolchain")),
        "dtolnay/rust-toolchain" => ("rust", runtime_channel(reference)),
        _ => return None,
    };
    Some((runtime, value?))
}

fn runtime_input(step: &Value, key: &str) -> Option<String> {
    let value = get(step, "with").and_then(|with| get(with, key))?;
    let text = match value {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    if text.is_empty() || text.contains("${{") {
        return None;
    }
    Some(text)
}

fn runtime_channel(reference: &str) -> Option<String> {
    let reference = reference.trim();
    if reference.is_empty() || reference.contains("${{") || reference.eq_ignore_ascii_case("master")
    {
        return None;
    }
    Some(reference.to_string())
}

fn container_images(value: &Value, images: &mut Vec<String>) {
    match value {
        Value::Mapping(mapping) => {
            for (key, value) in mapping {
                if key.as_str() == Some("image") {
                    match value {
                        Value::String(image) => images.push(image.clone()),
                        Value::Mapping(_) => {
                            if let Some(Value::String(name)) = get(value, "name") {
                                images.push(name.clone());
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                container_images(value, images);
            }
        }
        Value::Sequence(items) => {
            for item in items {
                container_images(item, images);
            }
        }
        _ => {}
    }
}

/// `python:3.12`, `cimg/node:20.11`, `rust:1.85` and similar CI images carry a
/// runtime tag. The digest is dropped and untagged images are ignored.
fn image_runtime(image: &str) -> Option<(&'static str, String)> {
    let image = image.trim();
    if image.is_empty() || image.contains("${{") {
        return None;
    }
    let reference = image.split('@').next()?.trim();
    let (repository, tag) = reference.rsplit_once(':')?;
    if tag.is_empty() {
        return None;
    }
    let runtime = match repository.rsplit('/').next()? {
        "python" => "python",
        "node" => "node",
        "rust" => "rust",
        "golang" => "go",
        "ruby" => "ruby",
        "openjdk" | "eclipse-temurin" | "maven" | "gradle" => "java",
        _ => return None,
    };
    Some((runtime, tag.to_string()))
}

fn action_pins(root: &Path) -> BTreeMap<String, String> {
    let mut pins: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for workflow in load_workflows(root) {
        let Some(document) = &workflow.doc else {
            continue;
        };
        let Some(Value::Mapping(jobs)) = get(document, "jobs") else {
            continue;
        };
        for (_, job) in jobs {
            let Some(Value::Sequence(steps)) = get(job, "steps") else {
                continue;
            };
            for step in steps {
                let Some(Value::String(uses)) = get(step, "uses") else {
                    continue;
                };
                let uses = uses.trim();
                if uses.starts_with("./") || uses.starts_with("docker://") {
                    continue;
                }
                if let Some((action, reference)) = uses.rsplit_once('@') {
                    pins.entry(action.to_string())
                        .or_default()
                        .insert(reference.trim().to_string());
                }
            }
        }
    }

    pins.into_iter()
        .map(|(action, references)| {
            (
                action,
                references.into_iter().collect::<Vec<_>>().join(", "),
            )
        })
        .collect()
}

fn drift_dimensions(facts: &[Facts]) -> (Vec<DriftDimension>, BTreeMap<String, Vec<String>>) {
    let mut grouped: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for fact in facts {
        for (dimension, value) in &fact.values {
            grouped
                .entry(dimension.clone())
                .or_default()
                .entry(value.clone())
                .or_default()
                .push(fact.root.clone());
        }
    }

    let mut drift = Vec::new();
    let mut outliers: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for (dimension, values) in grouped {
        if values.len() < 2 {
            continue;
        }

        // Most common value wins; ties break on the lexicographically smallest
        // value, which is deterministic because `values` is ordered.
        let mut modal = String::new();
        let mut best = 0;
        for (value, projects) in &values {
            if projects.len() > best {
                best = projects.len();
                modal = value.clone();
            }
        }

        for (value, projects) in &values {
            if *value == modal {
                continue;
            }
            for root in projects {
                outliers
                    .entry(root.clone())
                    .or_default()
                    .push(format!("{dimension}={value}"));
            }
        }

        let mut values: Vec<DriftValue> = values
            .into_iter()
            .map(|(value, mut projects)| {
                projects.sort();
                DriftValue { value, projects }
            })
            .collect();
        values.sort_by(|left, right| {
            right
                .projects
                .len()
                .cmp(&left.projects.len())
                .then(left.value.cmp(&right.value))
        });

        drift.push(DriftDimension { dimension, values });
    }

    (drift, outliers)
}

#[cfg(test)]
mod tests {
    use super::{
        Facts, drift_dimensions, gitlab_local_includes, grade_for, image_runtime, local_workflow,
        parse_git_config, yarn_lock_version,
    };
    use serde_norway::Value;
    use std::collections::BTreeMap;

    fn facts(root: &str, python: &str) -> Facts {
        let mut values = BTreeMap::new();
        values.insert("python".to_string(), python.to_string());
        Facts {
            root: root.to_string(),
            values,
        }
    }

    #[test]
    fn outliers_are_reported_against_the_mode() {
        let (drift, outliers) =
            drift_dimensions(&[facts("/a", "3.12"), facts("/b", "3.12"), facts("/c", "3.9")]);
        assert_eq!(drift.len(), 1);
        assert_eq!(drift[0].dimension, "python");
        assert_eq!(outliers.get("/c"), Some(&vec!["python=3.9".to_string()]));
        assert!(!outliers.contains_key("/a"));
    }

    #[test]
    fn consistent_values_do_not_drift() {
        let (drift, outliers) = drift_dimensions(&[facts("/a", "3.12"), facts("/b", "3.12")]);
        assert!(drift.is_empty());
        assert!(outliers.is_empty());
    }

    #[test]
    fn grades_are_deterministic() {
        assert_eq!(grade_for(100), "A");
        assert_eq!(grade_for(85), "B");
        assert_eq!(grade_for(70), "C");
        assert_eq!(grade_for(60), "D");
        assert_eq!(grade_for(0), "F");
    }

    #[test]
    fn lockfile_and_image_versions_are_normalized() {
        assert_eq!(
            yarn_lock_version("__metadata:\n  version: 8\n  cacheKey: 10c0\n"),
            Some("8".to_string())
        );
        assert_eq!(
            yarn_lock_version("# yarn lockfile v1\n\nfoo@^1.0.0:\n"),
            Some("1".to_string())
        );
        assert_eq!(
            image_runtime("cimg/python:3.12"),
            Some(("python", "3.12".to_string()))
        );
        assert_eq!(
            image_runtime("node:20@sha256:abc"),
            Some(("node", "20".to_string()))
        );
        assert_eq!(image_runtime("ubuntu:24.04"), None);
        assert_eq!(image_runtime("node"), None);
    }

    #[test]
    fn local_ci_includes_are_followed_and_sanitized() {
        assert_eq!(
            local_workflow("./.github/workflows/reusable.yml"),
            Some(".github/workflows/reusable.yml".to_string())
        );
        assert_eq!(local_workflow("actions/setup-node@v4"), None);
        assert_eq!(local_workflow("./.github/workflows/../escape.yml"), None);

        let document: Value = serde_norway::from_str(
            "include:\n  - local: /ci/a.yml\n  - local: ../escape.yml\n  - remote: https://example.com/b.yml\n  - template: Python.gitlab-ci.yml\n",
        )
        .unwrap();
        assert_eq!(
            gitlab_local_includes(&document),
            vec!["ci/a.yml".to_string()]
        );
    }

    #[test]
    fn git_config_remotes_and_upstreams() {
        let (remotes, branches) = parse_git_config(
            "[remote \"origin\"]\n\turl = git@example.com:a/b.git\n[branch \"main\"]\n\tremote = origin\n",
        );
        assert!(remotes.contains("origin"));
        assert_eq!(
            branches.get("main").and_then(|config| config.get("remote")),
            Some(&"origin".to_string())
        );
    }
}
