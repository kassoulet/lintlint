//! Compliance engine: runs every configured check for a single project.

pub mod ci_auditor;
pub mod git_hook;
pub mod hygiene;
pub mod token_scanner;
pub mod toml_sections;

use std::path::Path;

use crate::config::{Profile, Settings};
use crate::report::{ProjectReport, Severity, Status, Violation};

pub fn analyze(
    root: &Path,
    profile_name: &str,
    profile: &Profile,
    settings: &Settings,
) -> ProjectReport {
    let checks = &profile.checks;
    let files = token_scanner::ConfigFiles::load(root);
    let mut violations: Vec<Violation> = Vec::new();
    let mut checks_run: usize = 0;

    if checks.require_git {
        checks_run += 1;
        violations.extend(git_hook::check_git_present(root));
    }

    if checks.require_pre_commit_config {
        checks_run += 1;
        violations.extend(git_hook::check_pre_commit_config(root));
    }

    for hook in &checks.require_installed_hooks {
        checks_run += 1;
        violations.extend(git_hook::check_installed_hook(root, hook));
    }

    let ci_configured = profile
        .ci
        .as_ref()
        .map(|ci| !ci.required_workflow_triggers.is_empty() || !ci.required_steps.is_empty())
        .unwrap_or(false);
    let ci_required = checks.require_ci || ci_configured;
    if ci_required {
        checks_run += 1;
        violations.extend(ci_auditor::check_ci_present(root));
    }

    for tool in &checks.required_tools {
        checks_run += 1;
        if files.find_code(tool).is_none() {
            violations.push(Violation::new(
                "required_tools",
                Severity::Error,
                format!("Missing required tool: \"{tool}\" not referenced in configuration"),
            ));
        }
    }

    for tool in &checks.forbidden_tools {
        checks_run += 1;
        if let Some(hit) = files.find(tool) {
            let mut message = format!("Forbidden tool detected: \"{tool}\"");
            let extra = files.count_hits(tool).saturating_sub(1);
            if extra > 0 {
                message.push_str(&format!(" (+{extra} more occurrence(s))"));
            }
            violations.push(
                Violation::new("forbidden_tools", Severity::Error, message)
                    .with_file_line(hit.path, hit.line),
            );
        }
    }

    for file in &checks.required_files {
        checks_run += 1;
        if !root.join(file).exists() {
            violations.push(Violation::new(
                "required_files",
                Severity::Warn,
                format!("File missing: {file}"),
            ));
        }
    }

    for (file, sections) in &profile.toml_sections {
        checks_run += 1;
        violations.extend(toml_sections::check(root, file, sections));
    }

    if let Some(ci) = &profile.ci {
        if !ci.required_workflow_triggers.is_empty() {
            checks_run += 1;
            violations.extend(ci_auditor::check_triggers(
                root,
                &ci.required_workflow_triggers,
            ));
        }
        if !ci.required_steps.is_empty() {
            checks_run += 1;
            violations.extend(ci_auditor::check_steps(root, &ci.required_steps));
        }
        checks_run += 1;
        violations.extend(ci_auditor::check_branch_filters(root));
    }

    checks_run += 1;
    violations.extend(hygiene::check(root, settings));

    violations.sort_by(|left, right| {
        right
            .severity
            .cmp(&left.severity)
            .then(left.check.cmp(&right.check))
            .then(left.message.cmp(&right.message))
    });

    let status = if violations
        .iter()
        .any(|violation| violation.severity == Severity::Error)
    {
        Status::Fail
    } else if violations
        .iter()
        .any(|violation| violation.severity == Severity::Warn)
    {
        Status::Warn
    } else {
        Status::Pass
    };

    let detail = if status == Status::Pass {
        let mut notes: Vec<String> = Vec::new();
        if checks.require_pre_commit_config && git_hook::pre_commit_config_present(root) {
            notes.push("pre-commit active".to_string());
        }
        if !checks.required_tools.is_empty() {
            notes.push(format!("{} enforced", checks.required_tools.join("/")));
        }
        if notes.is_empty() {
            None
        } else {
            Some(notes.join(", "))
        }
    } else {
        None
    };

    ProjectReport {
        root: crate::report::display_path(root),
        profile: Some(profile_name.to_string()),
        description: profile.description.clone(),
        status,
        checks_run,
        detail,
        violations,
    }
}
