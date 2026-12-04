//! Baseline snapshots and inline suppressions.
//!
//! A baseline records the findings a team already knows about so that only
//! new violations fail a run. Inline annotations
//! (`# lintlint-ignore: <rule> -- <reason>`) hide a single violation and must
//! carry a reason when the profile requires one.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::checks::token_scanner::ConfigFiles;
use crate::config::Result;
use crate::report::{Severity, Violation, WorkspaceReport};

const MARKER: &str = "lintlint-ignore:";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BaselineEntry {
    /// Project root relative to the scan target.
    pub project: String,
    pub check: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Baseline {
    pub tool: String,
    pub version: String,
    pub entries: Vec<BaselineEntry>,
}

pub struct BaselineDiff {
    pub suppressed: usize,
    pub resolved: Vec<String>,
}

impl Baseline {
    pub fn from_report(report: &WorkspaceReport, target: &Path) -> Self {
        let mut entries = BTreeSet::new();
        for project in &report.projects {
            let key = relative(&project.root, target);
            for violation in &project.violations {
                entries.insert(BaselineEntry {
                    project: key.clone(),
                    check: violation.check.clone(),
                    file: violation.file.clone(),
                    message: violation.message.clone(),
                });
            }
        }
        Self {
            tool: "lintlint".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            entries: entries.into_iter().collect(),
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let contents =
            fs::read_to_string(path).map_err(|err| format!("cannot read baseline: {err}"))?;
        serde_json::from_str(&contents).map_err(|err| format!("invalid baseline: {err}").into())
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let encoded = serde_json::to_string_pretty(self)?;
        fs::write(path, format!("{encoded}\n"))
            .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
        Ok(())
    }

    /// Drop known violations from the report and return what was filtered.
    pub fn apply(&self, report: &mut WorkspaceReport, target: &Path) -> BaselineDiff {
        let known: BTreeSet<BaselineEntry> = self.entries.iter().cloned().collect();
        let mut seen: BTreeSet<BaselineEntry> = BTreeSet::new();
        let mut suppressed = 0usize;

        for project in &mut report.projects {
            let key = relative(&project.root, target);
            let mut kept = Vec::with_capacity(project.violations.len());
            for violation in std::mem::take(&mut project.violations) {
                let entry = BaselineEntry {
                    project: key.clone(),
                    check: violation.check.clone(),
                    file: violation.file.clone(),
                    message: violation.message.clone(),
                };
                if known.contains(&entry) {
                    seen.insert(entry);
                    suppressed += 1;
                } else {
                    kept.push(violation);
                }
            }
            project.violations = kept;
            project.refresh_status();
        }

        let resolved = self
            .entries
            .iter()
            .filter(|entry| !seen.contains(*entry))
            .map(|entry| format!("{}: {} ({})", entry.project, entry.check, entry.message))
            .collect();

        report.refresh_summary();
        BaselineDiff {
            suppressed,
            resolved,
        }
    }
}

struct Annotation {
    file: String,
    line: usize,
    rules: Vec<String>,
}

/// Remove violations covered by an inline annotation. Returns the remaining
/// violations, the number suppressed and the annotations that are malformed.
pub fn suppress(
    config_files: &ConfigFiles,
    violations: Vec<Violation>,
    require_reason: bool,
) -> (Vec<Violation>, usize, Vec<Violation>) {
    let (annotations, problems) = parse_annotations(config_files, require_reason);

    let mut kept = Vec::new();
    let mut suppressed = 0usize;
    for violation in violations {
        if covered(&annotations, &violation) {
            suppressed += 1;
        } else {
            kept.push(violation);
        }
    }
    (kept, suppressed, problems)
}

fn parse_annotations(
    config_files: &ConfigFiles,
    require_reason: bool,
) -> (Vec<Annotation>, Vec<Violation>) {
    let mut annotations = Vec::new();
    let mut problems = Vec::new();

    for (file, contents) in config_files.entries() {
        for (index, line) in contents.lines().enumerate() {
            let trimmed = line.trim_start();
            if !trimmed.starts_with('#') {
                continue;
            }
            let Some(position) = trimmed.find(MARKER) else {
                continue;
            };
            let rest = &trimmed[position + MARKER.len()..];
            let (rules_part, reason) = match rest.split_once("--") {
                Some((rules, reason)) => (rules.trim(), reason.trim()),
                None => (rest.trim(), ""),
            };
            let rules: Vec<String> = rules_part
                .split(',')
                .map(str::trim)
                .filter(|rule| !rule.is_empty())
                .map(|rule| rule.to_ascii_lowercase())
                .collect();

            if rules.is_empty() || reason.is_empty() {
                let severity = if require_reason {
                    Severity::Error
                } else {
                    Severity::Warn
                };
                let detail = if reason.is_empty() {
                    "a non-empty reason is required after `--`"
                } else {
                    "at least one rule id is required"
                };
                problems.push(
                    Violation::new(
                        "suppression",
                        severity,
                        format!("Invalid lintlint-ignore annotation: {detail}"),
                    )
                    .with_file_line(file, index + 1),
                );
                continue;
            }

            annotations.push(Annotation {
                file: file.to_string(),
                line: index + 1,
                rules,
            });
        }
    }

    (annotations, problems)
}

fn covered(annotations: &[Annotation], violation: &Violation) -> bool {
    let Some(file) = &violation.file else {
        return false;
    };
    annotations.iter().any(|annotation| {
        annotation.file == *file
            && annotation
                .rules
                .iter()
                .any(|rule| rule == "*" || rule.eq_ignore_ascii_case(&violation.check))
            && match violation.line {
                Some(line) => annotation.line == line || annotation.line + 1 == line,
                None => true,
            }
    })
}

fn relative(root: &str, target: &Path) -> String {
    let path = Path::new(root);
    path.strip_prefix(target)
        .unwrap_or(path)
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::relative;
    use std::path::Path;

    #[test]
    fn project_keys_are_relative_to_the_target() {
        assert_eq!(
            relative("/work/projects/app", Path::new("/work/projects")),
            "app"
        );
        assert_eq!(
            relative("/elsewhere/app", Path::new("/work")),
            "/elsewhere/app"
        );
    }
}
