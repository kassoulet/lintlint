//! Result model shared by the checks and the reporters.

use std::path::Path;

use serde::Serialize;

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
    Warn,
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
}

impl Violation {
    pub fn new(check: &str, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            check: check.to_string(),
            severity,
            message: message.into(),
            file: None,
            line: None,
        }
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

    /// Human readable message including the file location.
    pub fn render(&self) -> String {
        match (&self.file, self.line) {
            (Some(file), Some(line)) => format!("{} ({file}:{line})", self.message),
            (Some(file), None) => format!("{} ({file})", self.message),
            _ => self.message.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectReport {
    pub root: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub status: Status,
    pub checks_run: usize,
    /// Extra detail printed next to a passing project, e.g. `pre-commit active`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub violations: Vec<Violation>,
}

impl ProjectReport {
    pub fn skipped(root: &Path) -> Self {
        Self {
            root: display_path(root),
            profile: None,
            description: None,
            status: Status::Skipped,
            checks_run: 0,
            detail: None,
            violations: Vec::new(),
        }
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
    pub projects_warn: usize,
    pub projects_failed: usize,
    pub projects_skipped: usize,
    pub violations_error: usize,
    pub violations_warn: usize,
    pub violations_info: usize,
    pub checks_run: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceReport {
    pub tool: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_source: Option<String>,
    pub target: String,
    pub elapsed_ms: f64,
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
        let mut summary = Summary::default();
        for project in &projects {
            match project.status {
                Status::Pass => summary.projects_passed += 1,
                Status::Warn => summary.projects_warn += 1,
                Status::Fail => summary.projects_failed += 1,
                Status::Skipped => summary.projects_skipped += 1,
            }
            summary.checks_run += project.checks_run;
            for violation in &project.violations {
                match violation.severity {
                    Severity::Error => summary.violations_error += 1,
                    Severity::Warn => summary.violations_warn += 1,
                    Severity::Info => summary.violations_info += 1,
                }
            }
        }
        Self {
            tool: "lintlint".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            config_source,
            target,
            elapsed_ms,
            summary,
            projects,
        }
    }
}

pub fn display_path(path: &Path) -> String {
    path.display().to_string()
}
