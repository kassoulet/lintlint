//! Baseline snapshots and inline suppressions.
//!
//! A baseline records the findings a team already knows about so that only
//! new violations fail a run. Inline annotations
//! (`# lintlint-ignore: <rule> -- <reason>`) hide a single violation and must
//! carry a reason when the profile requires one.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::checks::token_scanner::ConfigFiles;
use crate::config::Result;
use crate::report::{STALE_SUPPRESSION_PREFIX, Severity, Violation, WorkspaceReport};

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

impl BaselineEntry {
    /// Whether a current finding is the entry this baseline recorded. The
    /// message is compared after removing counts and samples, so one more
    /// occurrence of a known finding does not look like a new one.
    fn matches(&self, other: &Self) -> bool {
        self.project == other.project
            && self.check == other.check
            && self.file == other.file
            && normalize(&self.message) == normalize(&other.message)
    }
}

/// Strip the volatile parts of a message: occurrence counters and the sample
/// file named in a stray-file summary.
fn normalize(message: &str) -> String {
    let mut text = message.trim().to_string();
    if let Some(index) = text.rfind(" (+") {
        if text[index..].contains("more occurrence") {
            text.truncate(index);
        }
    }
    if text.to_ascii_lowercase().contains("stray temporary file") {
        return "stray temporary files found".to_string();
    }
    text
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
        let mut seen: BTreeSet<usize> = BTreeSet::new();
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
                match self.entries.iter().position(|known| known.matches(&entry)) {
                    Some(index) => {
                        seen.insert(index);
                        suppressed += 1;
                    }
                    None => kept.push(violation),
                }
            }
            project.violations = kept;
            project.refresh_status();
        }

        let resolved = self
            .entries
            .iter()
            .enumerate()
            .filter(|(index, _)| !seen.contains(index))
            .map(|(_, entry)| format!("{}: {} ({})", entry.project, entry.check, entry.message))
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
/// violations, the number suppressed and the annotations that are malformed
/// or match nothing.
///
/// `report_stale` is disabled when the caller filters checks: a rule can be
/// absent only because its category was skipped, so the annotation may still
/// be live in a full scan.
pub fn suppress(
    config_files: &ConfigFiles,
    violations: Vec<Violation>,
    require_reason: bool,
    report_stale: bool,
) -> (Vec<Violation>, usize, Vec<Violation>) {
    let (annotations, mut problems) = parse_annotations(config_files, require_reason);
    let mut used = vec![false; annotations.len()];

    let mut kept = Vec::new();
    let mut suppressed = 0usize;
    for violation in violations {
        let mut covered = false;
        for (index, annotation) in annotations.iter().enumerate() {
            if covers(annotation, &violation) {
                used[index] = true;
                covered = true;
            }
        }
        if covered {
            suppressed += 1;
        } else {
            kept.push(violation);
        }
    }

    if report_stale {
        for (annotation, used) in annotations.iter().zip(used) {
            if used {
                continue;
            }
            problems.push(
                Violation::new(
                    "suppression",
                    Severity::Warn,
                    format!(
                        "{STALE_SUPPRESSION_PREFIX}: no finding matches {} on this line or the line below",
                        annotation.rules.join(", ")
                    ),
                )
                .with_file_line(&annotation.file, annotation.line)
                .with_hint("remove the annotation or update its rule id"),
            );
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
            // Annotations may trail a configuration line (`entry: mypy  # ...`)
            // as well as occupy a comment line of their own.
            let Some(hash) = line.find('#') else {
                continue;
            };
            let comment = &line[hash..];
            let Some(position) = comment.find(MARKER) else {
                continue;
            };
            let rest = &comment[position + MARKER.len()..];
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

            if rules.is_empty() {
                problems.push(
                    Violation::new(
                        "suppression",
                        Severity::Warn,
                        "Invalid lintlint-ignore annotation: at least one rule id is required",
                    )
                    .with_file_line(file, index + 1),
                );
                continue;
            }
            if reason.is_empty() && require_reason {
                problems.push(
                    Violation::new(
                        "suppression",
                        Severity::Error,
                        "Invalid lintlint-ignore annotation: a non-empty reason is required after `--`",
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

fn covers(annotation: &Annotation, violation: &Violation) -> bool {
    let Some(file) = &violation.file else {
        return false;
    };
    annotation.file == *file
        && annotation
            .rules
            .iter()
            .any(|rule| rule == "*" || rule.eq_ignore_ascii_case(&violation.check))
        // An annotation suppresses a finding at a concrete line. Findings
        // without a line are file-level summaries, so an annotation anywhere
        // in the file would hide every one of them; keep those for the
        // baseline instead.
        && match violation.line {
            Some(line) => annotation.line == line || annotation.line + 1 == line,
            None => false,
        }
}

fn relative(root: &str, target: &Path) -> String {
    let path = Path::new(root);
    crate::report::display_path(path.strip_prefix(target).unwrap_or(path))
}

/// Directory baseline project keys are relative to. One scan target is its own
/// base; several targets use the deepest directory containing all of them, so
/// a key does not depend on which target a project was found through.
pub fn base(targets: &[PathBuf]) -> PathBuf {
    let mut targets: Vec<PathBuf> = targets
        .iter()
        .map(|target| {
            target
                .canonicalize()
                .unwrap_or_else(|_| target.to_path_buf())
        })
        .collect();
    let mut base = targets.pop().unwrap_or_else(|| PathBuf::from("."));
    while !targets.iter().all(|target| target.starts_with(&base)) {
        if !base.pop() {
            break;
        }
    }
    // Keys are written the way reports render paths: `/` separators and no
    // Windows verbatim prefix, which is also how project roots are stored.
    PathBuf::from(crate::report::display_path(&base))
}

#[cfg(test)]
mod tests {
    use super::relative;
    use std::path::{Path, PathBuf};

    #[test]
    fn several_targets_share_their_common_base() {
        assert_eq!(
            super::base(&[
                PathBuf::from("/work/projects/api"),
                PathBuf::from("/work/projects/web"),
            ]),
            PathBuf::from("/work/projects")
        );
        assert_eq!(
            super::base(&[PathBuf::from("/work/projects")]),
            PathBuf::from("/work/projects")
        );
    }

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
