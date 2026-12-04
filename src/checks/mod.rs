//! Compliance engine: runs every configured check for a single project.

pub mod ci_auditor;
pub mod deps;
pub mod git_hook;
pub mod hygiene;
pub mod parity;
pub mod prek;
pub mod token_scanner;
pub mod toml_sections;
pub mod toolchain;

use std::path::{Path, PathBuf};

use clap::ValueEnum;

use crate::baseline;
use crate::config::{Profile, Settings};
use crate::report::{ProjectReport, Severity, ShaPinMode, Status, Violation};

/// Check groups selectable with `--only` / `--skip`.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Hooks,
    Ci,
    Tokens,
    Hygiene,
    Deps,
    Parity,
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    only: Vec<Category>,
    skip: Vec<Category>,
    report_stale_suppressions: bool,
    ci: bool,
    require_sha_pins: bool,
}

impl Filter {
    pub fn new(
        only: Vec<Category>,
        skip: Vec<Category>,
        report_stale_suppressions: bool,
        ci: bool,
        require_sha_pins: bool,
    ) -> Self {
        Self {
            only,
            skip,
            report_stale_suppressions,
            ci,
            require_sha_pins,
        }
    }

    pub fn allows(&self, category: Category) -> bool {
        !self.skip.contains(&category) && (self.only.is_empty() || self.only.contains(&category))
    }

    /// Whether every category runs, so an absent finding means a suppression
    /// is genuinely stale.
    pub fn is_unrestricted(&self) -> bool {
        self.only.is_empty() && self.skip.is_empty()
    }

    /// Stale suppressions are checked on full scans, or when explicitly asked
    /// for even though filtered scans make absence ambiguous.
    pub fn reports_stale_suppressions(&self) -> bool {
        self.is_unrestricted() || self.report_stale_suppressions
    }

    /// CI checkouts never have local git hooks installed.
    pub fn skips_installed_hooks(&self) -> bool {
        self.ci
    }

    /// The CLI override turns on SHA-only pinning for this scan.
    pub fn requires_sha_pins(&self) -> bool {
        self.require_sha_pins
    }
}

/// Where a project sits in the scanned tree.
pub struct Layout {
    /// Outer project root, if this project is nested in another one.
    pub parent: Option<String>,
    /// Project roots nested inside this one, which report their own findings.
    pub nested: Vec<PathBuf>,
    /// Enclosing workspace root whose CI, tool configuration and lockfile
    /// apply to this project as a member.
    pub workspace: Option<PathBuf>,
}

pub fn analyze(
    root: &Path,
    layout: &Layout,
    profile_name: &str,
    profile: &Profile,
    settings: &Settings,
    filter: &Filter,
    plan_fixes: bool,
) -> ProjectReport {
    let checks = &profile.checks;
    let files = token_scanner::ConfigFiles::load(root);
    // A workspace member inherits the workspace root's tool configuration and
    // CI; the root project reports findings in those files itself.
    let workspace_files = layout
        .workspace
        .as_deref()
        .map(token_scanner::ConfigFiles::load);
    let mut violations: Vec<Violation> = Vec::new();
    let mut checks_run: usize = 0;

    if filter.allows(Category::Hooks) {
        if checks.require_git {
            checks_run += 1;
            violations.extend(git_hook::check_git_present(root));
        }
        if checks.require_pre_commit_config {
            checks_run += 1;
            violations.extend(git_hook::check_pre_commit_config(root));
        }
        if !filter.skips_installed_hooks() {
            for hook in &checks.require_installed_hooks {
                checks_run += 1;
                violations.extend(git_hook::check_installed_hook(root, hook));
            }
        }
        checks_run += 1;
        violations.extend(prek::check(root, checks.require_prek));
    }

    if filter.allows(Category::Ci) {
        let ci_configured = profile.ci.as_ref().is_some_and(|ci| ci.configured());
        if checks.require_ci || ci_configured {
            // The workspace root's CI covers its members.
            let covered = layout.workspace.as_deref().is_some_and(ci_auditor::has_ci);
            if !covered {
                checks_run += 1;
                violations.extend(ci_auditor::check_ci_present(root));
            }
        }
        checks_run += 1;
        violations.extend(ci_auditor::check_workflow_structure(root));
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
            if ci.security_enabled() {
                checks_run += 1;
                violations.extend(ci_auditor::check_security(root, ci));
            }
        }
    }

    if filter.allows(Category::Tokens) {
        for tool in &checks.required_tools {
            checks_run += 1;
            let found = files.find_code(tool).is_some()
                || workspace_files
                    .as_ref()
                    .is_some_and(|files| files.find_code(tool).is_some());
            if !found {
                violations.push(
                    Violation::new(
                        "required_tools",
                        Severity::Error,
                        format!(
                            "Missing required tool: \"{tool}\" not referenced in configuration"
                        ),
                    )
                    .with_hint(format!("add \"{tool}\" to a scanned configuration file (pyproject.toml, Cargo.toml, .pre-commit-config.yaml)")),
                );
            }
        }

        // Hits in the workspace root belong to the root project's report, so
        // members only search their own files. Each occurrence is its own
        // finding, so an annotation suppresses only the line it sits on.
        for tool in &checks.forbidden_tools {
            checks_run += 1;
            for hit in files.hits(tool) {
                violations.push(
                    Violation::new(
                        "forbidden_tools",
                        Severity::Error,
                        format!("Forbidden tool detected: \"{tool}\""),
                    )
                    .with_file_line(hit.path, hit.line)
                    .with_hint(format!(
                        "replace \"{tool}\" or suppress it with `# lintlint-ignore: forbidden_tools -- <reason>`"
                    )),
                );
            }
        }

        for file in &checks.forbidden_files {
            checks_run += 1;
            if root.join(file).exists() {
                violations.push(
                    Violation::new(
                        "forbidden_files",
                        Severity::Error,
                        format!("Forbidden file exists: {file}"),
                    )
                    .with_hint(format!("remove {file}")),
                );
            }
        }

        for file in &checks.required_files {
            checks_run += 1;
            // A `.gitignore` belongs to a git repository root. Do not ask
            // exported trees or workspace members for one: the former is not
            // under git, and the latter are covered by the nearest root's
            // file.
            if file.trim() == ".gitignore" && !git_hook::is_repository_root(root) {
                continue;
            }
            if !root.join(file).exists() {
                violations.push(
                    Violation::new(
                        "required_files",
                        Severity::Warn,
                        format!("File missing: {file}"),
                    )
                    .with_hint(format!("create {file}")),
                );
            }
        }

        for (file, sections) in &profile.toml_sections {
            checks_run += 1;
            violations.extend(toml_sections::check(root, file, sections));
        }
    }

    if filter.allows(Category::Deps) && deps::is_configured(profile) {
        checks_run += 1;
        violations.extend(deps::check(root, profile));
    }

    if filter.allows(Category::Parity) {
        if checks.check_ci_hook_parity {
            checks_run += 1;
            violations.extend(parity::check_parity(root));
        }
        if !checks.required_hook_stages.is_empty() {
            checks_run += 1;
            violations.extend(parity::check_stages(root, &checks.required_hook_stages));
        }
        if checks.check_toolchain_consistency {
            checks_run += 1;
            violations.extend(toolchain::check(root));
        }
        checks_run += 1;
        violations.extend(parity::check_actions(
            root,
            checks.require_sha_pins || filter.requires_sha_pins(),
        ));
    }

    if filter.allows(Category::Hygiene) {
        // `required_files` already reports a missing `.gitignore` with a
        // clearer message, so hygiene does not repeat it in that case.
        let gitignore_required = checks
            .required_files
            .iter()
            .any(|file| file.trim() == ".gitignore");
        checks_run += 1;
        violations.extend(hygiene::check(
            root,
            settings,
            &layout.nested,
            gitignore_required,
            layout.workspace.as_deref(),
        ));
    }

    sort(&mut violations);
    let fixes = if plan_fixes {
        crate::fix::plan(root, profile, &violations)
    } else {
        Vec::new()
    };

    let (mut violations, suppressed, annotation_problems) = baseline::suppress(
        &files,
        violations,
        checks.require_suppression_reason,
        filter.reports_stale_suppressions(),
    );
    violations.extend(annotation_problems);
    sort(&mut violations);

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
            notes.push("hooks active".to_string());
        }
        if !checks.required_tools.is_empty() {
            notes.push(format!("{} enforced", checks.required_tools.join("/")));
        }
        if suppressed > 0 {
            notes.push(format!("{suppressed} suppressed"));
        }
        if let Some(workspace) = layout.workspace.as_deref() {
            if ci_auditor::has_ci(workspace) {
                notes.push(format!("CI inherited from {}", workspace.display()));
            }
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
        sha_pin_mode: Some(if checks.require_sha_pins || filter.requires_sha_pins() {
            ShaPinMode::FullSha
        } else {
            ShaPinMode::TagOrSha
        }),
        description: profile.description.clone(),
        parent: layout.parent.clone(),
        status,
        checks_run,
        suppressed,
        detail,
        violations,
        fixes,
    }
}

fn sort(violations: &mut [Violation]) {
    violations.sort_by(|left, right| {
        right
            .severity
            .cmp(&left.severity)
            .then(left.check.cmp(&right.check))
            .then(left.message.cmp(&right.message))
    });
}
