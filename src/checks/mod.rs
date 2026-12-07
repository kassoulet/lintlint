//! Compliance engine: runs every configured check for a single project.

pub mod ci_auditor;
pub mod deps;
pub mod git_hook;
pub mod golang;
pub mod governance;
pub mod hygiene;
pub mod jvm;
pub mod meson;
pub mod parity;
pub mod prek;
pub mod python_build;
pub mod security;
pub mod supply_chain;
pub mod token_scanner;
pub mod toml_sections;
pub mod toml_values;
pub mod toolchain;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use clap::ValueEnum;

use crate::baseline;
use crate::config::{Profile, Settings};
use crate::report::{CheckOutcome, ProjectReport, Severity, ShaPinMode, Status, Violation};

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
    enforce_stars: Option<u8>,
    star_target: Option<u8>,
}

impl Filter {
    pub fn new(
        only: Vec<Category>,
        skip: Vec<Category>,
        report_stale_suppressions: bool,
        ci: bool,
        require_sha_pins: bool,
        enforce_stars: Option<u8>,
        star_target: Option<u8>,
    ) -> Self {
        Self {
            only,
            skip,
            report_stale_suppressions,
            ci,
            require_sha_pins,
            enforce_stars,
            star_target,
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

    /// A star level only fails the scan when explicitly enforced.
    pub fn enforced_stars(&self) -> Option<u8> {
        self.enforce_stars
    }

    /// The CLI ceiling on the rating, for this scan only.
    pub fn star_target(&self) -> Option<u8> {
        self.star_target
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

/// Run every configured check for one project profile and assemble its report.
///
/// Each group runs only when [`Filter`] allows its category; the rating is
/// settled from the recorded outcomes at the end.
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
    let workspace_files = layout
        .workspace
        .as_deref()
        .map(token_scanner::ConfigFiles::load);
    let skipped: BTreeSet<String> = profile.skip_rules.iter().cloned().collect();
    // The profile declares the star level each check is attached to, so a
    // finding lowers the rating there instead of only being listed.
    let levels = crate::stars::check_levels(&[(profile_name, profile)]);
    // The CLI ceiling narrows the profile's own fixed target for this scan.
    let ceiling = match (profile.star_target, filter.star_target()) {
        (Some(profile), Some(cli)) => Some(profile.min(cli)),
        (profile, cli) => profile.or(cli),
    };
    let mut rec = Recorder {
        skipped: &skipped,
        levels: &levels,
        ceiling,
        skipped_by_target: 0,
        outcomes: Vec::new(),
        violations: Vec::new(),
    };

    if filter.allows(Category::Hooks) {
        run_hooks(root, profile, filter, &mut rec);
    }

    if filter.allows(Category::Ci) {
        run_ci(root, layout, profile, &mut rec);
    }

    if filter.allows(Category::Tokens) {
        run_tokens(root, profile, &files, &workspace_files, &mut rec);
    }

    if filter.allows(Category::Deps) {
        run_deps(root, profile, &mut rec);
    }

    if filter.allows(Category::Parity) {
        run_parity(root, profile, filter, &mut rec);
    }

    if filter.allows(Category::Hygiene) {
        run_hygiene(root, layout, profile, settings, &mut rec);
    }

    let Recorder {
        mut outcomes,
        mut violations,
        skipped_by_target,
        ..
    } = rec;

    for outcome in &mut outcomes {
        outcome.level = crate::stars::level_for(&levels, &outcome.check);
    }
    for violation in &mut violations {
        if violation.level.is_none() {
            violation.level = crate::stars::level_for(&levels, &violation.check);
        }
    }
    // A check that no profile attaches to a star level would neither block a
    // tier nor lower the rating, so it fails the scan instead of silently
    // being ignored.
    let names: Vec<&str> = outcomes
        .iter()
        .map(|outcome| outcome.check.as_str())
        .collect();
    for check in crate::stars::unmapped(&levels, names) {
        violations.push(
            Violation::new(
                "check_levels",
                Severity::Error,
                format!("No star level declared for check \"{check}\""),
            )
            .with_hint(format!(
                "add \"{check}\" to `[profiles.<name>.check_levels]`"
            )),
        );
    }
    let mut stars =
        crate::stars::evaluate(root, profile, filter.enforced_stars(), filter.star_target());
    if let Some(report) = &mut stars {
        crate::stars::cap(report, &outcomes);
    }
    if let Some(report) = &stars {
        // The ladder's own criteria are reported with the rating, not as
        // violations, so its outcome carries the blockers it lists.
        outcomes.push(CheckOutcome {
            check: "star ladder".to_string(),
            findings: report.blockers.len(),
            severity: report.blockers.iter().map(|blocker| blocker.severity).max(),
            details: report
                .blockers
                .iter()
                .map(crate::report::StarBlocker::render)
                .collect(),
            profile: None,
            level: None,
        });
    }
    if let (Some(report), Some(_)) = (&stars, filter.enforced_stars()) {
        if report.achieved < report.target {
            violations.push(crate::stars::gate_violation(report));
        }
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

    // A check is either ok or not, so any finding fails the project; the
    // rating carries the nuance of how far it got.
    let status = if violations.is_empty() {
        Status::Pass
    } else {
        Status::Fail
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
        checks_run: outcomes.len(),
        checks_skipped: skipped_by_target,
        checks: outcomes,
        suppressed,
        detail,
        stars,
        violations,
        fixes,
        modernize: None,
    }
}

/// Git presence, the pre-commit configuration, the installed hooks the profile
/// asks for, and prek.
fn run_hooks(root: &Path, profile: &Profile, filter: &Filter, rec: &mut Recorder<'_>) {
    let checks = &profile.checks;
    if checks.require_git {
        rec.check("git repository", git_hook::check_git_present(root));
    }
    if checks.require_pre_commit_config {
        rec.check(
            "pre-commit configuration",
            git_hook::check_pre_commit_config(root),
        );
    }
    if !filter.skips_installed_hooks() {
        for hook in &checks.require_installed_hooks {
            rec.check(
                format!("installed hook \"{hook}\""),
                git_hook::check_installed_hook(root, hook),
            );
        }
    }
    rec.check("prek", prek::check(root, checks.require_prek));
}
/// The CI workflow itself: presence and structure, the triggers, steps and
/// security settings it must carry, the build steps it must run, and the
/// Scorecard wiring that rides along with it.
fn run_ci(root: &Path, layout: &Layout, profile: &Profile, rec: &mut Recorder<'_>) {
    let checks = &profile.checks;
    let ci_configured = profile.ci.as_ref().is_some_and(|ci| ci.configured());
    if checks.require_ci || ci_configured {
        // The workspace root's CI covers its members.
        let covered = layout.workspace.as_deref().is_some_and(ci_auditor::has_ci);
        if !covered {
            rec.check("CI workflow", ci_auditor::check_ci_present(root));
        }
    }
    rec.check(
        "workflow structure",
        ci_auditor::check_workflow_structure(root),
    );
    rec.check("ninja", meson::check_ninja(root));
    rec.check("install step", python_build::check_install_step(root));
    let mut ci = profile.ci.clone().unwrap_or_default();
    ci.forbid_pull_request_target |= checks.forbid_pull_request_target;
    ci.forbid_untrusted_expressions |= checks.forbid_untrusted_expressions;
    if !ci.required_workflow_triggers.is_empty() {
        rec.check(
            "workflow triggers",
            ci_auditor::check_triggers(root, &ci.required_workflow_triggers),
        );
    }
    // One outcome per step, like required tools, so a step can sit at the
    // level of the tool it runs: a linter at Wired, a security scanner at
    // Hardened.
    for step in &ci.required_steps {
        rec.check(
            format!("workflow step \"{step}\""),
            ci_auditor::check_steps(root, std::slice::from_ref(step)),
        );
    }
    rec.check("branch filters", ci_auditor::check_branch_filters(root));
    if ci.security_enabled() {
        rec.check("workflow security", ci_auditor::check_security(root, &ci));
    }
    rec.check("scorecard", governance::check_scorecard_ci(root, profile));
}
/// Token and file checks over the project's configuration: required and
/// forbidden tools and files, TOML sections and values, and the per-tool
/// configuration files.
fn run_tokens(
    root: &Path,
    profile: &Profile,
    files: &token_scanner::ConfigFiles,
    workspace_files: &Option<token_scanner::ConfigFiles>,
    rec: &mut Recorder<'_>,
) {
    let checks = &profile.checks;
    for tool in &checks.required_tools {
        let found = files.find_code(tool).is_some()
            || workspace_files
                .as_ref()
                .is_some_and(|files| files.find_code(tool).is_some());
        let findings = if found {
            Vec::new()
        } else {
            vec![
                Violation::new(
                    "required_tools",
                    Severity::Error,
                    format!(
                        "Missing required tool: \"{tool}\" not referenced in configuration"
                    ),
                )
                .with_hint(format!("add \"{tool}\" to a scanned configuration file (pyproject.toml, Cargo.toml, .pre-commit-config.yaml)")),
            ]
        };
        rec.check(format!("required tool \"{tool}\""), findings);
    }

    // Hits in the workspace root belong to the root project's report, so
    // members only search their own files. Each occurrence is its own
    // finding, so an annotation suppresses only the line it sits on.
    for tool in &checks.forbidden_tools {
        let findings: Vec<Violation> = files
            .hits(tool)
            .into_iter()
            .map(|hit| {
                Violation::new(
                    "forbidden_tools",
                    Severity::Error,
                    format!("Forbidden tool detected: \"{tool}\""),
                )
                .with_file_line(hit.path, hit.line)
                .with_hint(format!(
                    "replace \"{tool}\" or suppress it with `# lintlint-ignore: forbidden_tools -- <reason>`"
                ))
            })
            .collect();
        rec.check(format!("forbidden tool \"{tool}\""), findings);
    }

    for file in &checks.forbidden_files {
        let findings = if root.join(file).exists() {
            vec![
                Violation::new(
                    "forbidden_files",
                    Severity::Error,
                    format!("Forbidden file exists: {file}"),
                )
                .with_hint(format!("remove {file}")),
            ]
        } else {
            Vec::new()
        };
        rec.check(format!("forbidden file \"{file}\""), findings);
    }

    for file in &checks.required_files {
        // A `.gitignore` belongs to a git repository root. Do not ask
        // exported trees or workspace members for one: the former is not
        // under git, and the latter are covered by the nearest root's
        // file.
        if file.trim() == ".gitignore" && !git_hook::is_repository_root(root) {
            continue;
        }
        let findings = if required_file_exists(root, file) {
            Vec::new()
        } else {
            vec![
                Violation::new(
                    "required_files",
                    Severity::Warn,
                    format!("File missing: {file}"),
                )
                .with_hint(format!("create {file}")),
            ]
        };
        rec.check(format!("required file \"{file}\""), findings);
    }

    for (file, sections) in &profile.toml_sections {
        rec.check(
            format!("TOML sections \"{file}\""),
            toml_sections::check(root, file, sections),
        );
    }

    for (file, values) in &profile.toml_values {
        rec.check(
            format!("TOML values \"{file}\""),
            toml_values::check(root, file, values),
        );
    }

    rec.check("build backend", python_build::check_build_backend(root));
    rec.check(
        "bandit configuration",
        security::check_bandit_config(root, profile),
    );
    rec.check(
        "gitleaks configuration",
        security::check_gitleaks_config(root, profile),
    );
    if golang::applies(root) {
        rec.check(
            "golangci configuration",
            golang::check_config(root, profile),
        );
    }
}
/// Dependency hygiene: Meson wraps, Go workspaces, JVM locking, the dependency
/// audit, and the supply-chain scanners and manifests.
fn run_deps(root: &Path, profile: &Profile, rec: &mut Recorder<'_>) {
    rec.check("Meson wraps", meson::check_wraps(root));
    if root.join("go.work").is_file() {
        rec.check("go workspace", golang::check_workspace(root));
    }
    if jvm::applies(root) {
        rec.check("jvm locking", jvm::check_locking(root));
    }
    if deps::is_configured(profile) {
        // A missing lockfile blocks Wired, where installs become locked, while
        // the rest of the dependency policy belongs to Hardened, so the two
        // are recorded as separate checks with their own levels.
        let (lockfile, policy): (Vec<Violation>, Vec<Violation>) = deps::check(root, profile)
            .into_iter()
            .partition(|violation| violation.check == "lockfile");
        rec.check("lockfile", lockfile);
        rec.check("dependency hygiene", policy);
    }
    rec.check(
        "vulnerability scanner",
        supply_chain::check_vulnerability_scanner(root, profile),
    );
    rec.check(
        "SBOM generation",
        supply_chain::check_sbom_generation(root, profile),
    );
    rec.check(
        "dependabot",
        supply_chain::check_dependabot_config(root, profile),
    );
    rec.check("cargo deny", supply_chain::check_cargo_deny(root, profile));
}
/// CI/hook parity, the required hook stages, toolchain consistency, the JVM
/// wrapper, action pinning and the secret scanner.
fn run_parity(root: &Path, profile: &Profile, filter: &Filter, rec: &mut Recorder<'_>) {
    let checks = &profile.checks;
    if checks.check_ci_hook_parity {
        rec.check("CI/hook parity", parity::check_parity(root));
    }
    if !checks.required_hook_stages.is_empty() {
        rec.check(
            "hook stages",
            parity::check_stages(root, &checks.required_hook_stages),
        );
    }
    if checks.check_toolchain_consistency {
        rec.check("toolchain consistency", toolchain::check(root));
    }
    if jvm::applies(root) {
        rec.check("jvm wrapper", jvm::check_wrapper(root));
    }
    rec.check(
        "action pins",
        parity::check_actions(root, checks.require_sha_pins || filter.requires_sha_pins()),
    );
    rec.check(
        "secret scanner",
        security::check_secret_scanner(root, profile),
    );
}
/// Repository hygiene: build output left behind, secrets, the governance
/// documents (licence, README, security policy, contributing guide, changelog)
/// and `.gitignore`.
fn run_hygiene(
    root: &Path,
    layout: &Layout,
    profile: &Profile,
    settings: &Settings,
    rec: &mut Recorder<'_>,
) {
    let checks = &profile.checks;
    rec.check("Meson build output", meson::check_build(root));
    rec.check(
        "secret hygiene",
        security::check_secret_hygiene(root, settings),
    );
    rec.check(
        "license compliance",
        governance::check_license_compliance(root, profile),
    );
    rec.check(
        "README structure",
        governance::check_readme_structure(root, profile),
    );
    rec.check(
        "security policy",
        governance::check_security_policy(root, profile),
    );
    rec.check(
        "contributing guide",
        governance::check_contributing_guide(root, profile),
    );
    rec.check(
        "changelog format",
        governance::check_changelog_format(root, profile),
    );

    // `required_files` already reports a missing `.gitignore` with a
    // clearer message, so hygiene does not repeat it in that case.
    let gitignore_required = checks
        .required_files
        .iter()
        .any(|file| file.trim() == ".gitignore");
    rec.check(
        "gitignore hygiene",
        hygiene::check(
            root,
            settings,
            &layout.nested,
            gitignore_required,
            layout.workspace.as_deref(),
        ),
    );
}

/// Collects the outcomes and findings of one project, dropping the rules its
/// profile opts out of.
///
/// A check whose findings all belong to skipped rules is not recorded at all,
/// so it neither fails the project nor lowers the rating.
struct Recorder<'a> {
    skipped: &'a BTreeSet<String>,
    levels: &'a BTreeMap<String, u8>,
    ceiling: Option<u8>,
    /// Checks dropped because they sit above the fixed target.
    skipped_by_target: usize,
    outcomes: Vec<CheckOutcome>,
    violations: Vec<Violation>,
}

impl Recorder<'_> {
    /// Record one check's findings, so the HTML report lists every check that
    /// ran rather than only the checks that failed.
    fn check(&mut self, check: impl Into<String>, findings: Vec<Violation>) {
        let check = check.into();
        // A fixed target skips the checks above it instead of running them,
        // so they neither fail the project nor appear in the report.
        if self.ceiling.is_some_and(|ceiling| {
            crate::stars::level_for(self.levels, &check).is_some_and(|level| level > ceiling)
        }) {
            self.skipped_by_target += 1;
            return;
        }
        let total = findings.len();
        // A finding blocks the level of the check that raised it, which is
        // the level the rating is capped at, so it is labelled with that one
        // before its own rule id: a missing gitleaks is a `required_tools`
        // finding, but `required tool "gitleaks"` sits at Hardened.
        let level = crate::stars::level_for(self.levels, &check);
        let findings: Vec<Violation> = findings
            .into_iter()
            .filter(|violation| !self.skipped.contains(&violation.check))
            .map(|mut violation| {
                violation.level =
                    level.or_else(|| crate::stars::level_for(self.levels, &violation.check));
                violation
            })
            .collect();
        if total > 0 && findings.is_empty() {
            return;
        }
        self.outcomes.push(CheckOutcome {
            check,
            findings: findings.len(),
            severity: findings.iter().map(|violation| violation.severity).max(),
            details: findings.iter().map(Violation::render).collect(),
            profile: None,
            level: None,
        });
        self.violations.extend(findings);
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use super::{Filter, Layout, analyze};
    use crate::config::{Checks, CiChecks, Profile, Settings};

    #[test]
    fn every_check_the_scan_records_has_a_builtin_level() {
        // Every optional check is enabled, so the scan records every check
        // name the analysis can produce: a missing built-in entry fails here
        // instead of silently leaving the check out of the rating.
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join("go.mod"), "module test\n\ngo 1.23\n").unwrap();
        fs::write(dir.path().join("go.work"), "go 1.23\n\nuse .\n").unwrap();
        fs::write(dir.path().join(".golangci.yml"), "version: \"2\"\n").unwrap();
        fs::write(dir.path().join("build.gradle.kts"), "plugins {}\n").unwrap();
        let profile = Profile {
            checks: Checks {
                require_git: true,
                require_pre_commit_config: true,
                require_installed_hooks: vec!["pre-commit".to_string()],
                require_ci: true,
                required_tools: vec!["absent-tool".to_string()],
                forbidden_tools: vec!["forbidden-tool".to_string()],
                required_files: vec!["REQUIRED_FILE".to_string()],
                forbidden_files: vec!["FORBIDDEN_FILE".to_string()],
                require_lockfile: true,
                check_ci_hook_parity: true,
                require_sha_pins: true,
                forbid_wildcard_deps: true,
                check_workspace_deps: true,
                required_hook_stages: vec!["pre-push".to_string()],
                require_suppression_reason: true,
                require_prek: true,
                check_toolchain_consistency: true,
                forbid_pull_request_target: true,
                forbid_untrusted_expressions: true,
                ..Checks::default()
            },
            toml_sections: BTreeMap::from([(
                "pyproject.toml".to_string(),
                vec!["tool.ruff".to_string()],
            )]),
            toml_values: BTreeMap::from([(
                "pyproject.toml".to_string(),
                BTreeMap::from([(
                    "build-system.build-backend".to_string(),
                    "mesonpy".to_string(),
                )]),
            )]),
            ci: Some(CiChecks {
                required_workflow_triggers: vec!["push".to_string()],
                required_steps: vec!["actions/checkout".to_string()],
                require_permissions: true,
                ..CiChecks::default()
            }),
            ..Profile::default()
        };

        let report = analyze(
            dir.path(),
            &Layout {
                parent: None,
                nested: Vec::new(),
                workspace: None,
            },
            "test",
            &profile,
            &Settings::default(),
            &Filter::default(),
            false,
        );

        // The rating appends its own summary row after the checks are
        // attached to their levels, so it is not a check of the scan.
        let names: Vec<&str> = report
            .checks
            .iter()
            .map(|outcome| outcome.check.as_str())
            .filter(|check| *check != "star ladder")
            .collect();
        let levels = crate::stars::check_levels(&[]);
        let unmapped = crate::stars::unmapped(&levels, names);
        assert!(unmapped.is_empty(), "no built-in level for {unmapped:?}");
    }
}

/// Whether a required file exists. A README is a README whatever its case or
/// markup: `Readme.md` (express), `README.rst` and a bare `README` all
/// satisfy `README.md`.
pub fn required_file_exists(root: &Path, file: &str) -> bool {
    if root.join(file).exists() {
        return true;
    }
    if !file.trim().eq_ignore_ascii_case("README.md") {
        return false;
    }
    std::fs::read_dir(root).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            (name == "readme" || name.starts_with("readme.")) && entry.path().is_file()
        })
    })
}

#[cfg(test)]
mod readme_tests {
    use super::required_file_exists;

    #[test]
    fn any_readme_satisfies_readme_md() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!required_file_exists(dir.path(), "README.md"));
        std::fs::write(dir.path().join("Readme.md"), "# x\n").unwrap();
        assert!(required_file_exists(dir.path(), "README.md"));

        let rst = tempfile::tempdir().unwrap();
        std::fs::write(rst.path().join("README.rst"), "x\n").unwrap();
        assert!(required_file_exists(rst.path(), "README.md"));
    }
}
