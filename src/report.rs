//! Result model shared by the checks and the reporters.

use std::path::Path;

use serde::Serialize;

use crate::fix::FixAction;

/// Start of the warning emitted for an annotation that matches no finding.
pub const STALE_SUPPRESSION_PREFIX: &str = "Stale lintlint-ignore annotation";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Fail,
    Skipped,
}

#[derive(Debug, Clone, Serialize)]
pub struct Violation {
    pub check: String,
    pub severity: Severity,
    pub message: String,
    /// Path relative to the project root, when the violation points at a file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// Suggested remediation, for coding agents and the JSON consumers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The profile that raised the finding; a finding required by several
    /// profiles carries them together, like a star blocker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Star level this finding blocks, from the profile's `check_levels`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
}

impl Violation {
    pub fn new(check: &str, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            check: check.to_string(),
            severity,
            message: message.into(),
            file: None,
            line: None,
            hint: None,
            profile: None,
            level: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    pub fn with_file_line(mut self, file: impl Into<String>, line: usize) -> Self {
        self.file = Some(file.into());
        self.line = Some(line);
        self
    }

    /// Whether this is a stale inline-suppression warning.
    pub fn is_stale_suppression(&self) -> bool {
        self.check == "suppression" && self.message.starts_with(STALE_SUPPRESSION_PREFIX)
    }

    /// Human readable message including the file location.
    pub fn render(&self) -> String {
        match (&self.file, self.line) {
            (Some(file), Some(line)) => format!("{} ({file}:{line})", self.message),
            (Some(file), None) => format!("{} ({file})", self.message),
            _ => self.message.clone(),
        }
    }
}

/// Effective action pinning mode for a project report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShaPinMode {
    TagOrSha,
    FullSha,
}

impl ShaPinMode {
    pub fn human(self) -> &'static str {
        match self {
            Self::TagOrSha => "version tag or commit SHA",
            Self::FullSha => "full commit SHA only",
        }
    }
}

/// One missing criterion that blocks a star tier.
#[derive(Debug, Clone, Serialize)]
pub struct StarBlocker {
    /// Star level this criterion unlocks.
    pub star: u8,
    pub check: String,
    pub severity: Severity,
    pub message: String,
    /// Profile whose criterion this is, when several profiles are merged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

impl StarBlocker {
    pub fn render(&self) -> String {
        let rendered = match (&self.file, self.line) {
            (Some(file), Some(line)) => format!("{} ({file}:{line})", self.message),
            (Some(file), None) => format!("{} ({file})", self.message),
            _ => self.message.clone(),
        };
        match &self.profile {
            Some(profile) => format!("({profile}) {rendered}"),
            None => rendered,
        }
    }
}

/// Achieved and target star tiers, plus every criterion that blocks a higher tier.
#[derive(Debug, Clone, Serialize)]
pub struct StarReport {
    pub achieved: u8,
    pub target: u8,
    pub name: String,
    pub target_name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<StarBlocker>,
}

/// One check that ran for a project, and what it found.
#[derive(Debug, Clone, Serialize)]
pub struct CheckOutcome {
    pub check: String,
    /// Findings the check reported, before suppression.
    pub findings: usize,
    /// Highest severity among its findings, absent when it passed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
    /// What it found, so the panel explains a non-pass row in place.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
    /// The profile that ran the check; a check shared by several profiles
    /// carries them together, like a finding.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Star level this check's findings block, from the profile config.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectReport {
    pub root: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Whether actions accept version tags or require a full commit SHA.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha_pin_mode: Option<ShaPinMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Outer project root this report is nested in, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub status: Status,
    /// Every check that ran, with its result, so the HTML report can list
    /// the passes as well as the findings.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CheckOutcome>,
    pub checks_run: usize,
    /// Checks dropped because they sit above the fixed star target.
    #[serde(skip_serializing_if = "is_zero")]
    pub checks_skipped: usize,
    /// Violations dropped by inline `lintlint-ignore` annotations.
    #[serde(skip_serializing_if = "is_zero")]
    pub suppressed: usize,
    /// Extra detail printed next to a passing project, e.g. `pre-commit active`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Star tier achieved by the profile's progressive criteria.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stars: Option<StarReport>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub violations: Vec<Violation>,
    /// Remediation actions produced by `--fix` / `--dry-run`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<FixAction>,
    /// What moving to the profile's modern counterpart would take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modernize: Option<Modernization>,
}

/// The gap between a project's toolchain and the modern profile its profile
/// points to.
#[derive(Debug, Clone, Serialize)]
pub struct Modernization {
    /// The modern profile.
    pub profile: String,
    /// The rating the modern profile gives the project today; a sub-project
    /// is rated with its repository, so it has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stars: Option<u8>,
    /// Each configured tool with its modern replacement.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replace: Vec<Replacement>,
    /// Findings the modern profile raises on top of the current ones.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Violation>,
}

/// A configured tool and the modern tool that replaces it.
#[derive(Debug, Clone, Serialize)]
pub struct Replacement {
    pub tool: String,
    pub with: String,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

impl ProjectReport {
    pub fn skipped(root: &Path) -> Self {
        Self {
            root: display_path(root),
            profile: None,
            sha_pin_mode: None,
            description: None,
            parent: None,
            status: Status::Skipped,
            checks: Vec::new(),
            checks_run: 0,
            checks_skipped: 0,
            suppressed: 0,
            detail: None,
            stars: None,
            violations: Vec::new(),
            fixes: Vec::new(),
            modernize: None,
        }
    }

    /// Recompute the status from the remaining violations, e.g. after a
    /// baseline filtered out known findings.
    pub fn refresh_status(&mut self) {
        if self.status == Status::Skipped {
            return;
        }
        // A check is either ok or a finding, and a finding blocks the level
        // it belongs to, so any finding fails the project; there is no
        // middle warn status.
        self.status = if self.violations.is_empty() {
            Status::Pass
        } else {
            Status::Fail
        };
    }

    pub fn passed_line(&self) -> String {
        let mut line = format!("All {} checks passed", self.checks_run);
        if let Some(detail) = &self.detail {
            line.push_str(&format!(" ({detail})"));
        }
        line
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub projects_passed: usize,
    pub projects_failed: usize,
    pub projects_skipped: usize,
    pub violations_error: usize,
    pub violations_warn: usize,
    pub violations_info: usize,
    /// Violations hidden by inline suppressions.
    pub violations_suppressed: usize,
    /// Violations matched by the baseline file.
    pub baseline_suppressed: usize,
    /// Baseline entries that no longer occur.
    pub baseline_resolved: usize,
    pub checks_run: usize,
    /// Checks dropped because they sit above the fixed star target.
    #[serde(skip_serializing_if = "is_zero")]
    pub checks_skipped: usize,
    /// Remediation actions planned by `--fix` / `--dry-run`.
    pub fixes_planned: usize,
    /// Remediation actions written to disk.
    pub fixes_applied: usize,
}

/// Comparison of the current findings with a baseline file.
#[derive(Debug, Clone, Serialize)]
pub struct BaselineReport {
    pub path: String,
    pub suppressed: usize,
    pub resolved: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceReport {
    /// Version of the machine-readable output schema.
    pub schema_version: u32,
    pub tool: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_source: Option<String>,
    pub target: String,
    /// Wall-clock duration. Kept out of JSON so repeated runs over an
    /// unchanged tree are byte-identical; the human reporter still prints it.
    #[serde(skip_serializing)]
    pub elapsed_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<BaselineReport>,
    pub summary: Summary,
    pub projects: Vec<ProjectReport>,
}

impl WorkspaceReport {
    pub fn new(
        config_source: Option<String>,
        target: String,
        elapsed_ms: f64,
        projects: Vec<ProjectReport>,
    ) -> Self {
        let summary = summarize(&projects, None);
        Self {
            schema_version: 1,
            tool: "lintlint".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            config_source,
            target,
            elapsed_ms,
            baseline: None,
            summary,
            projects,
        }
    }

    /// Recompute the summary after violations were filtered out.
    pub fn refresh_summary(&mut self) {
        self.summary = summarize(&self.projects, self.baseline.as_ref());
    }
}

fn summarize(projects: &[ProjectReport], baseline: Option<&BaselineReport>) -> Summary {
    let mut summary = Summary::default();
    for project in projects {
        match project.status {
            Status::Pass => summary.projects_passed += 1,
            Status::Fail => summary.projects_failed += 1,
            Status::Skipped => summary.projects_skipped += 1,
        }
        summary.checks_run += project.checks_run;
        summary.checks_skipped += project.checks_skipped;
        summary.violations_suppressed += project.suppressed;
        summary.fixes_planned += project.fixes.len();
        summary.fixes_applied += project.fixes.iter().filter(|action| action.applied).count();
        for violation in &project.violations {
            match violation.severity {
                Severity::Error => summary.violations_error += 1,
                Severity::Warn => summary.violations_warn += 1,
                Severity::Info => summary.violations_info += 1,
            }
        }
    }
    if let Some(baseline) = baseline {
        summary.baseline_suppressed = baseline.suppressed;
        summary.baseline_resolved = baseline.resolved.len();
    }
    summary
}

/// Drop the verbatim marker `canonicalize` adds on Windows (`\\?\C:\...`
/// or `\\?\UNC\server\share`), so a path the scanner resolved and a path
/// a user typed name the same tree instead of comparing as different paths.
fn strip_verbatim(display: &str) -> String {
    if let Some(rest) = display.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else {
        match display.strip_prefix(r"\\?\") {
            Some(rest) => rest.to_string(),
            None => display.to_string(),
        }
    }
}

/// Report path for one platform. `windows` says whether `\` separates
/// directories there, so a Unix checkout keeps a backslash that is part of a
/// filename instead of turning it into a directory.
fn portable(display: &str, windows: bool) -> String {
    if windows {
        display.replace('\\', "/")
    } else {
        display.to_string()
    }
}

pub fn display_path(path: &Path) -> String {
    // Reports, baselines and inline annotations use `/` on every platform so
    // one written on Windows still matches the same tree on a Unix checkout.
    portable(&strip_verbatim(&path.display().to_string()), cfg!(windows))
}

#[cfg(test)]
mod tests {
    use super::{portable, strip_verbatim};

    #[test]
    fn windows_verbatim_prefixes_are_dropped() {
        assert_eq!(strip_verbatim(r"\\?\C:\work\app"), r"C:\work\app");
        assert_eq!(
            strip_verbatim(r"\\?\UNC\server\share\app"),
            r"\\server\share\app"
        );
        assert_eq!(strip_verbatim("/work/app"), "/work/app");
    }

    /// The Windows runner resolves paths with `\`, and its `canonicalize`
    /// adds a verbatim prefix. Both are handled by the platform argument, so
    /// this test drives the Windows branch on any OS instead of needing a
    /// Windows runner for it.
    #[test]
    fn windows_report_paths_are_portable_on_any_platform() {
        for (path, expected) in [
            (r"\\?\C:\work\app", "C:/work/app"),
            (r"\\?\UNC\server\share\app", "//server/share/app"),
            (r"C:\work\app", "C:/work/app"),
            (r".\sub\dir", "./sub/dir"),
        ] {
            assert_eq!(portable(&strip_verbatim(path), true), expected, "{path}");
        }
        // A Unix filename may hold a real backslash, and the same function
        // has to leave it alone there.
        assert_eq!(portable(r"/work/back\slash", false), r"/work/back\slash");
        assert_eq!(portable("/work/app", false), "/work/app");
    }
}
