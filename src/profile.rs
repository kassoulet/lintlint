//! Detection of project roots and profile matching.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

use crate::config::{Config, Profile};
use crate::report::Severity;

/// Files that always identify a project root.
pub const MARKERS: &[&str] = &["pyproject.toml", "Cargo.toml", "package.json", ".git"];

/// Marker files the scanner looks for: the built-in markers plus every file
/// referenced by a configured `detect_all` / `detect_any` rule.
pub fn detection_markers(profiles: &BTreeMap<String, Profile>) -> Vec<String> {
    let mut markers: BTreeSet<String> = MARKERS.iter().map(|name| (*name).to_string()).collect();
    for profile in profiles.values() {
        markers.extend(profile.detect_all.iter().cloned());
        markers.extend(profile.detect_any.iter().cloned());
    }
    markers
        .into_iter()
        .filter(|name| !name.is_empty() && !name.contains('/') && !name.contains('\\'))
        .collect()
}

pub fn marker_present(root: &Path, marker: &str) -> bool {
    root.join(marker).exists()
}

/// A profile matches when every `detect_all` entry exists and, if `detect_any`
/// is given, at least one of its entries exists, or when a `detect_content`
/// entry names a marker inside its file. `detect_shell_scripts` is a
/// condition on top: the tree must hold a shell script. A profile without
/// any detection rule acts as a catch-all fallback.
pub fn matches(root: &Path, profile: &Profile) -> bool {
    let has_markers = !profile.detect_all.is_empty()
        || !profile.detect_any.is_empty()
        || !profile.detect_content.is_empty();
    let catch_all = !has_markers && !profile.detect_shell_scripts;
    if catch_all {
        return true;
    }
    let by_marker = !has_markers || {
        let by_file = (!profile.detect_all.is_empty() || !profile.detect_any.is_empty())
            && profile
                .detect_all
                .iter()
                .all(|marker| marker_present(root, marker))
            && (profile.detect_any.is_empty()
                || profile
                    .detect_any
                    .iter()
                    .any(|marker| marker_present(root, marker)));
        by_file
            || profile
                .detect_content
                .iter()
                .any(|(path, needles)| content_matches(root, path, needles))
    };
    by_marker
        && (!profile.detect_shell_scripts || contains_shell_script(root))
        && configures_a_detect_tool(root, profile)
}

/// Whether the project configures one of the profile's `detect_tools`, or
/// the profile names none.
fn configures_a_detect_tool(root: &Path, profile: &Profile) -> bool {
    if profile.detect_tools.is_empty() {
        return true;
    }
    let configuration = ToolConfiguration::load(root);
    profile
        .detect_tools
        .iter()
        .any(|tool| configuration.names(tool))
}

/// The tools among `tools` that the project, or its repository root,
/// configures outside comments.
pub fn configured<'a>(root: &Path, tools: impl IntoIterator<Item = &'a String>) -> Vec<&'a String> {
    let configuration = ToolConfiguration::load(root);
    tools
        .into_iter()
        .filter(|tool| configuration.names(tool))
        .collect()
}

/// The configuration a project's tools are read from: its own manifests,
/// hooks and CI, and those of the enclosing repository root, which a
/// workspace member shares (uv configures ruff once, at its root, for the
/// Python package in `crates/uv`).
struct ToolConfiguration {
    own: crate::checks::token_scanner::ConfigFiles,
    repository: Option<crate::checks::token_scanner::ConfigFiles>,
}

impl ToolConfiguration {
    fn load(root: &Path) -> Self {
        let repository = crate::scanner::repository_root(root)
            .filter(|repository| repository != root)
            .map(|repository| crate::checks::token_scanner::ConfigFiles::load(&repository));
        Self {
            own: crate::checks::token_scanner::ConfigFiles::load(root),
            repository,
        }
    }

    /// Whether the project's own files name `tool` outside comments. A
    /// member inherits its repository's toolchain, but a tool the repository
    /// names elsewhere (uv's root pins black for typeshed formatting) does
    /// not rule a profile out for the member.
    fn names_own(&self, tool: &str) -> bool {
        self.own.find_code(tool).is_some()
    }

    /// Whether the project's or its repository's files name `tool` outside
    /// comments.
    fn names(&self, tool: &str) -> bool {
        self.names_own(tool)
            || self
                .repository
                .as_ref()
                .is_some_and(|files| files.find_code(tool).is_some())
    }
    /// How strongly the project's own files show `tool` in use: 2 when they
    /// hold its settings (`[tool.ruff]`, `ruff.toml`), 1 when they only name
    /// it, 0 when they do not.
    fn weight_own(&self, tool: &str) -> usize {
        if self.own.configures(tool) {
            2
        } else {
            usize::from(self.names_own(tool))
        }
    }

    /// [`Self::weight_own`], counting the repository's files too.
    fn weight(&self, tool: &str) -> usize {
        let repository = self.repository.as_ref().map_or(0, |files| {
            if files.configures(tool) {
                2
            } else {
                usize::from(files.find_code(tool).is_some())
            }
        });
        self.weight_own(tool).max(repository)
    }
}

/// The file `path` names one of `needles` on a line that is not a comment.
fn content_matches(root: &Path, path: &str, needles: &[String]) -> bool {
    let target = root.join(path);
    if target.is_dir() {
        let Ok(entries) = std::fs::read_dir(&target) else {
            return false;
        };
        return entries.flatten().any(|entry| {
            entry.path().is_file()
                && std::fs::read_to_string(entry.path())
                    .is_ok_and(|text| names_needle(&text, needles))
        });
    }
    std::fs::read_to_string(&target).is_ok_and(|text| names_needle(&text, needles))
}

fn names_needle(text: &str, needles: &[String]) -> bool {
    text.lines().any(|line| {
        !crate::checks::token_scanner::is_comment_line(line)
            && needles.iter().any(|needle| line.contains(needle.as_str()))
    })
}

/// Interpreter names that make a `#!` line a shell script.
const SHELL_INTERPRETERS: &[&str] = &["sh", "bash", "dash", "ksh", "zsh", "ash", "mksh"];

/// Directories a shell script is never looked for in.
const SCRIPT_IGNORED_DIRECTORIES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".venv",
    "venv",
    ".build",
    "dist",
    "builddir",
    "_build",
    "__pycache__",
    "vendor",
];

/// The tree holds a shell script, read from its `#!` line rather than from
/// its name, so the extension-less scripts a repository keeps are found too.
fn contains_shell_script(root: &Path) -> bool {
    let mut pending = vec![root.to_path_buf()];
    let mut visited = 0;
    while let Some(directory) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > 4000 {
                return false;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !SCRIPT_IGNORED_DIRECTORIES.contains(&name.as_str()) {
                    pending.push(entry.path());
                }
                continue;
            }
            if file_type.is_file() && is_shell_script(&entry.path()) {
                return true;
            }
        }
    }
    false
}

fn is_shell_script(path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buffer = [0u8; 120];
    let Ok(read) = file.read(&mut buffer) else {
        return false;
    };
    let text = String::from_utf8_lossy(&buffer[..read]);
    let Some(line) = text.lines().next() else {
        return false;
    };
    let Some(rest) = line.strip_prefix("#!") else {
        return false;
    };
    let mut words = rest.split_whitespace();
    let Some(program) = words.next() else {
        return false;
    };
    // `#!/usr/bin/env bash` names `bash` in the next word; `#!/bin/bash`
    // names it in the path.
    let interpreter = if program.ends_with("env") {
        words.next().unwrap_or("")
    } else {
        program.rsplit('/').next().unwrap_or("")
    };
    SHELL_INTERPRETERS.contains(&interpreter)
}

/// Specificity of a profile: more detection rules means a stronger claim.
pub fn score(profile: &Profile) -> usize {
    profile.detect_all.len() * 2
        + profile.detect_any.len()
        + profile.detect_content.len()
        + usize::from(profile.detect_shell_scripts)
}

/// How well a project's tools fit a profile, as `(net, forbidden)`: `net`
/// weighs the required tools the project shows against the forbidden ones
/// (more is better), `forbidden` breaks a tie (fewer is better). A tool
/// whose settings the project holds (`[tool.ruff]`, `ruff.toml`) weighs 2, a
/// tool it only names weighs 1: a dependency pin or a CI step that runs a
/// tool on something else is weaker evidence than its configuration. Every
/// scanned manifest, hook configuration and CI file counts, outside comments,
/// so ruff configured only in `.pre-commit-config.yaml` (as in requests)
/// still counts; package metadata (`keywords`, `description`,
/// `classifiers`) is prose and does not. Required tools also count when the
/// enclosing repository shows them; forbidden tools only from the project's
/// own files.
///
/// Several Python profiles share the same marker, so tool fit is a better
/// tie-breaker than the profile name: a project that configures black and
/// pylint selects `python-classic`, one that configures ruff and mypy selects
/// `python-mypy`, and ruff itself, which formats a vendored tree with black
/// and runs mypy-primer in CI, still selects `python-fast` for its
/// `[tool.ruff]`, `[tool.ty]` and `[tool.uv]`.
fn tool_fit(configuration: &ToolConfiguration, profile: &Profile) -> (isize, usize) {
    let forbidden: usize = profile
        .checks
        .forbidden_tools
        .iter()
        .map(|tool| configuration.weight_own(tool))
        .sum();
    let required: usize = profile
        .checks
        .required_tools
        .iter()
        .map(|tool| configuration.weight(tool))
        .sum();
    (required as isize - forbidden as isize, forbidden)
}

/// Every profile that applies to `root`, most specific first.
///
/// A project can hold several stacks, so profiles that look at different
/// markers all apply. A profile whose `detect_all` markers are already
/// covered by a more specific match describes the same stack, so only that
/// one applies: `pyproject.toml` + `meson.build` is audited once by
/// `python-meson`, not again by `python-fast`, while `pyproject.toml` +
/// `Cargo.toml` is audited by a Python profile and by `rust`.
///
/// Equal marker sets prefer the profile whose tools are configured, then the
/// higher `detect_priority`, then the name, for deterministic output.
pub fn detect_matches<'a>(
    root: &Path,
    profiles: &'a BTreeMap<String, Profile>,
) -> Vec<(&'a str, &'a Profile)> {
    let configuration = ToolConfiguration::load(root);
    let mut candidates: Vec<(usize, (isize, usize), &str, &Profile)> = profiles
        .iter()
        .filter(|(_, profile)| {
            !profile.detect_all.is_empty()
                || !profile.detect_any.is_empty()
                || !profile.detect_content.is_empty()
                || profile.detect_shell_scripts
        })
        .filter(|(_, profile)| matches(root, profile))
        .map(|(name, profile)| {
            (
                score(profile),
                tool_fit(&configuration, profile),
                name.as_str(),
                profile,
            )
        })
        .collect();
    candidates.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then(right.1.0.cmp(&left.1.0))
            .then(left.1.1.cmp(&right.1.1))
            .then(right.3.detect_priority.cmp(&left.3.detect_priority))
            .then(left.2.cmp(right.2))
    });

    let mut selected: Vec<(&str, &Profile)> = Vec::new();
    for (_, _, name, profile) in candidates {
        if selected.iter().any(|(_, chosen)| covers(chosen, profile)) {
            continue;
        }
        selected.push((name, profile));
    }
    // Shell scripts are the project's stack only when nothing else is: the
    // release and packaging scripts of a Rust or Python project do not make
    // it a shell project. The repository profile, which detects `.git`
    // alone, names no stack and does not count.
    if selected
        .iter()
        .any(|(_, profile)| names_a_stack(profile) && !profile.detect_shell_scripts)
    {
        selected.retain(|(_, profile)| !profile.detect_shell_scripts);
    }
    selected
}

/// Whether a profile is detected by a language or build marker rather than
/// by the repository itself (`.git`) or by its shell scripts.
fn names_a_stack(profile: &Profile) -> bool {
    !profile.detect_any.is_empty()
        || !profile.detect_content.is_empty()
        || profile.detect_all.iter().any(|marker| marker != ".git")
}

/// One profile's detection verdict and the reasons behind it.
pub struct Detection {
    pub name: String,
    pub matched: bool,
    pub reasons: Vec<String>,
}

/// Why every configured profile does or does not match `root`.
pub fn explain(root: &Path, profiles: &BTreeMap<String, Profile>) -> Vec<Detection> {
    profiles
        .iter()
        .map(|(name, profile)| Detection {
            name: name.clone(),
            matched: matches(root, profile),
            reasons: reasons(root, profile),
        })
        .collect()
}

/// The detection rules of one profile, each with what it found.
fn reasons(root: &Path, profile: &Profile) -> Vec<String> {
    let has_markers = !profile.detect_all.is_empty()
        || !profile.detect_any.is_empty()
        || !profile.detect_content.is_empty();
    if !has_markers && !profile.detect_shell_scripts {
        return vec!["no detection rule: matches as the fallback".to_string()];
    }

    let mut reasons = Vec::new();
    for marker in &profile.detect_all {
        reasons.push(if marker_present(root, marker) {
            format!("detect_all: {marker} present")
        } else {
            format!("detect_all: {marker} missing")
        });
    }
    if !profile.detect_any.is_empty() {
        let present: Vec<&str> = profile
            .detect_any
            .iter()
            .filter(|marker| marker_present(root, marker))
            .map(String::as_str)
            .collect();
        reasons.push(if present.is_empty() {
            format!(
                "detect_any: none of [{}] present",
                profile.detect_any.join(", ")
            )
        } else {
            format!("detect_any: [{}] present", present.join(", "))
        });
    }
    for (path, needles) in &profile.detect_content {
        reasons.push(if !root.join(path).exists() {
            format!("detect_content: {path} not found")
        } else if content_matches(root, path, needles) {
            format!(
                "detect_content: {path} names one of [{}]",
                needles.join(", ")
            )
        } else {
            format!(
                "detect_content: {path} names none of [{}]",
                needles.join(", ")
            )
        });
    }
    if profile.detect_shell_scripts {
        reasons.push(
            if contains_shell_script(root) {
                "detect_shell_scripts: a shell script is present"
            } else {
                "detect_shell_scripts: no shell script found"
            }
            .to_string(),
        );
    }
    if !profile.detect_tools.is_empty() {
        let list = profile.detect_tools.join(", ");
        reasons.push(if configures_a_detect_tool(root, profile) {
            format!("detect_tools [{list}]: configured")
        } else {
            format!("detect_tools [{list}]: none configured")
        });
    }
    let has_tools =
        !profile.checks.required_tools.is_empty() || !profile.checks.forbidden_tools.is_empty();
    if has_tools && matches(root, profile) {
        reasons.push(fit_reason(&ToolConfiguration::load(root), profile));
    }
    reasons
}

/// The tool fit that ranks profiles sharing a marker, with the weight of
/// every tool that counted: `tool fit: +3 (uv 2, ruff 2; forbidden black 1)`.
fn fit_reason(configuration: &ToolConfiguration, profile: &Profile) -> String {
    let weighed = |tools: &[String], weight: &dyn Fn(&str) -> usize| -> Vec<String> {
        tools
            .iter()
            .filter_map(|tool| {
                let weight = weight(tool);
                (weight > 0).then(|| format!("{tool} {weight}"))
            })
            .collect()
    };
    let required = weighed(&profile.checks.required_tools, &|tool| {
        configuration.weight(tool)
    });
    let forbidden = weighed(&profile.checks.forbidden_tools, &|tool| {
        configuration.weight_own(tool)
    });
    let (net, _) = tool_fit(configuration, profile);
    let mut detail = if required.is_empty() {
        "no required tool".to_string()
    } else {
        required.join(", ")
    };
    if !forbidden.is_empty() {
        detail.push_str(&format!("; forbidden {}", forbidden.join(", ")));
    }
    format!("tool fit: {net:+} ({detail})")
}

/// `outer` requires every marker `inner` requires, so both describe the same
/// stack.
fn covers(outer: &Profile, inner: &Profile) -> bool {
    // A profile that declares only `detect_any` names a different stack, so
    // it is never folded into another profile's match: `repo` owns `.git`
    // and does not describe the shell scripts `shell` detects.
    if inner.detect_all.is_empty() {
        return false;
    }
    let markers: BTreeSet<&str> = outer.detect_all.iter().map(String::as_str).collect();
    inner
        .detect_all
        .iter()
        .all(|marker| markers.contains(marker.as_str()))
}

/// Profile name used for issues that belong to `[settings]` rather than to a
/// profile definition.
pub const DEFAULT_PROFILE_OWNER: &str = "<settings>";

/// A problem found while validating the configured profiles.
pub struct ValidationIssue {
    pub profile: String,
    pub severity: Severity,
    pub message: String,
}

/// Validate the resolved profile graph: impossible rules, redundant or
/// unreachable detection markers, and unsafe remediation targets.
pub fn validate(config: &Config) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    let default_profile = &config.settings.default_profile;
    if default_profile != "auto" && config.profile(default_profile).is_none() {
        issues.push(ValidationIssue {
            profile: DEFAULT_PROFILE_OWNER.to_string(),
            severity: Severity::Error,
            message: format!("default_profile \"{default_profile}\" is not defined"),
        });
    }

    for (name, profile) in &config.profiles {
        let mut push = |severity: Severity, message: String| {
            issues.push(ValidationIssue {
                profile: name.clone(),
                severity,
                message,
            });
        };

        for rule in &profile.skip_rules {
            if crate::rules::find(rule).is_none() {
                push(
                    Severity::Error,
                    format!("skip_rules names unknown rule \"{rule}\""),
                );
            }
        }

        let required: BTreeSet<String> = profile
            .checks
            .required_tools
            .iter()
            .map(|tool| tool.to_ascii_lowercase())
            .collect();
        for tool in &profile.checks.forbidden_tools {
            if required.contains(&tool.to_ascii_lowercase()) {
                push(
                    Severity::Error,
                    format!("tool \"{tool}\" is both required and forbidden"),
                );
            }
        }

        for (rule, markers) in [
            ("detect_all", &profile.detect_all),
            ("detect_any", &profile.detect_any),
        ] {
            let mut seen = BTreeSet::new();
            for marker in markers {
                if !seen.insert(marker.clone()) {
                    push(
                        Severity::Warn,
                        format!("{rule} lists \"{marker}\" more than once"),
                    );
                }
                if marker.contains(['*', '?', '[', ']']) {
                    push(
                        Severity::Warn,
                        format!(
                            "{rule} entry \"{marker}\" looks like a glob; markers are exact file names"
                        ),
                    );
                }
                if marker.contains('/') || marker.contains('\\') {
                    push(
                        Severity::Warn,
                        format!(
                            "{rule} entry \"{marker}\" contains a path separator; markers are file names relative to the project root"
                        ),
                    );
                }
            }
        }

        for (path, needles) in &profile.detect_content {
            if path.starts_with('/') || path.contains("..") {
                push(
                    Severity::Error,
                    format!("detect content path \"{path}\" escapes the project root"),
                );
            }
            if needles.is_empty() {
                push(
                    Severity::Warn,
                    format!("detect content path \"{path}\" lists no marker"),
                );
            }
        }

        if !profile.detect_any.is_empty()
            && !profile.detect_all.is_empty()
            && profile
                .detect_any
                .iter()
                .all(|marker| profile.detect_all.contains(marker))
        {
            push(
                Severity::Warn,
                "detect_any is redundant: every entry is already required by detect_all"
                    .to_string(),
            );
        }

        for file in &profile.checks.required_files {
            if file.starts_with('/') || file.contains("..") {
                push(
                    Severity::Error,
                    format!("required file \"{file}\" escapes the project root"),
                );
            }
        }

        for file in &profile.checks.forbidden_files {
            if file.starts_with('/') || file.contains("..") {
                push(
                    Severity::Error,
                    format!("forbidden file \"{file}\" escapes the project root"),
                );
            }
        }

        if let Some(level) = profile.level {
            if !(1..=5).contains(&level) {
                push(
                    Severity::Error,
                    format!("level {level} must be between 1 and 5"),
                );
            }
        }

        if let Some(max) = profile
            .ci
            .as_ref()
            .and_then(|ci| ci.max_job_timeout_minutes)
        {
            if max == 0 {
                push(
                    Severity::Error,
                    "max_job_timeout_minutes must be at least 1".to_string(),
                );
            }
        }

        if let Some(target) = profile.default_star_target {
            if !(1..=5).contains(&target) {
                push(
                    Severity::Error,
                    format!("default_star_target {target} must be between 1 and 5"),
                );
            }
            if profile.stars.is_empty() && profile.level.is_none() {
                push(
                    Severity::Warn,
                    "default_star_target is set but no stars tiers are defined".to_string(),
                );
            }
        }

        if let Some(target) = profile.star_target {
            if !(1..=5).contains(&target) {
                push(
                    Severity::Error,
                    format!("star_target {target} must be between 1 and 5"),
                );
            }
            if profile.stars.is_empty() && profile.level.is_none() {
                push(
                    Severity::Warn,
                    "star_target is set but no stars tiers are defined".to_string(),
                );
            }
        }

        let mut defined_levels = BTreeSet::new();
        for (key, tier) in &profile.stars {
            let level = key.parse::<u8>().ok();
            if !level.is_some_and(|level| (1..=5).contains(&level)) {
                push(
                    Severity::Error,
                    format!("star tier \"{key}\" must be a level from 1 to 5"),
                );
                continue;
            }
            if tier.max_job_timeout_minutes == Some(0) {
                push(
                    Severity::Error,
                    format!("star tier {key}: max_job_timeout_minutes must be at least 1"),
                );
            }
            defined_levels.insert(level.unwrap());

            let required: BTreeSet<String> = tier
                .required_tools
                .iter()
                .map(|tool| tool.to_ascii_lowercase())
                .collect();
            for tool in &tier.forbidden_tools {
                if required.contains(&tool.to_ascii_lowercase()) {
                    push(
                        Severity::Error,
                        format!("star tier {key}: tool \"{tool}\" is both required and forbidden"),
                    );
                }
            }
            for file in tier
                .required_files
                .iter()
                .chain(tier.forbidden_files.iter())
            {
                if file.starts_with('/') || file.contains("..") {
                    push(
                        Severity::Error,
                        format!("star tier {key}: file \"{file}\" escapes the project root"),
                    );
                }
            }
        }
        if let Some(target) = profile.default_star_target {
            if let Some(highest) = defined_levels.iter().next_back() {
                if target > *highest {
                    push(
                        Severity::Warn,
                        format!(
                            "default_star_target {target} exceeds the highest defined star tier {highest}"
                        ),
                    );
                }
            }
        }

        let remediation = &profile.remediation;
        for entry in &remediation.gitignore_entries {
            if entry.trim().is_empty() {
                push(
                    Severity::Warn,
                    "gitignore_entries contains an empty entry".to_string(),
                );
            } else if entry.starts_with('/') {
                push(
                    Severity::Warn,
                    format!("gitignore entry \"{entry}\" is absolute; use a relative pattern"),
                );
            }
        }
        if remediation.allow_templates && remediation.templates.is_empty() {
            push(
                Severity::Warn,
                "allow_templates is enabled but the templates table is empty".to_string(),
            );
        }
        for target in remediation.templates.keys() {
            if target.starts_with('/') || target.contains("..") {
                push(
                    Severity::Error,
                    format!("template target \"{target}\" escapes the project root"),
                );
            }
        }
    }

    issues
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(detect_all: &[&str], detect_any: &[&str]) -> Profile {
        Profile {
            detect_all: detect_all
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            detect_any: detect_any
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            ..Profile::default()
        }
    }

    #[test]
    fn catch_all_profile_matches_everything() {
        let empty = tempfile::tempdir().unwrap();
        assert!(matches(empty.path(), &profile(&[], &[])));
    }

    #[test]
    fn detect_all_requires_every_marker() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pyproject.toml"), "").unwrap();
        assert!(matches(dir.path(), &profile(&["pyproject.toml"], &[])));
        assert!(!matches(
            dir.path(),
            &profile(&["pyproject.toml", "Cargo.toml"], &[])
        ));
    }

    #[test]
    fn detect_any_requires_one_marker() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        assert!(matches(
            dir.path(),
            &profile(&[], &["rust-toolchain.toml", "Cargo.toml"])
        ));
        assert!(!matches(
            dir.path(),
            &profile(&[], &["rust-toolchain.toml"])
        ));
    }

    #[test]
    fn different_stacks_are_all_matched() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pyproject.toml"), "").unwrap();
        std::fs::write(dir.path().join("package.json"), "{}").unwrap();
        let mut profiles = BTreeMap::new();
        profiles.insert("python".to_string(), profile(&["pyproject.toml"], &[]));
        profiles.insert("node".to_string(), profile(&["package.json"], &[]));

        let names: Vec<&str> = detect_matches(dir.path(), &profiles)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, vec!["node", "python"]);
    }

    #[test]
    fn a_covered_stack_is_matched_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pyproject.toml"), "").unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        let mut profiles = BTreeMap::new();
        profiles.insert("rust".to_string(), profile(&["Cargo.toml"], &[]));
        profiles.insert(
            "python-rs".to_string(),
            profile(&["pyproject.toml", "Cargo.toml"], &[]),
        );

        let names: Vec<&str> = detect_matches(dir.path(), &profiles)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, vec!["python-rs"]);
    }

    #[test]
    fn higher_score_wins() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pyproject.toml"), "").unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        let mut profiles = BTreeMap::new();
        profiles.insert("python".to_string(), profile(&["pyproject.toml"], &[]));
        profiles.insert(
            "python-rs".to_string(),
            profile(&["pyproject.toml", "Cargo.toml"], &[]),
        );
        assert_eq!(
            detect_matches(dir.path(), &profiles)
                .first()
                .map(|(name, _)| *name),
            Some("python-rs")
        );
    }
}
