//! Output rendering: human, JSON, JUnit XML, GitHub annotations, SARIF and
//! Markdown.

use std::io::{self, Write};
use std::path::Path;

use clap::ValueEnum;
use colored::Colorize;

use crate::report::{
    Modernization, ProjectReport, Severity, StarReport, Status, Violation, WorkspaceReport,
};
use crate::stars::{glyph, tier_name};

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Human,
    Json,
    Junit,
    Github,
    Sarif,
    Markdown,
}

/// Write the report. `verbose` lists, in the human format, the blockers of
/// every level above the next one instead of counting them.
pub fn write(
    report: &WorkspaceReport,
    format: OutputFormat,
    verbose: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    match format {
        OutputFormat::Human => human(report, verbose, out),
        OutputFormat::Json => json(report, out),
        OutputFormat::Junit => junit(report, out),
        OutputFormat::Github => github(report, out),
        OutputFormat::Sarif => sarif(report, out),
        OutputFormat::Markdown => markdown(report, out),
    }
}

fn human(report: &WorkspaceReport, verbose: bool, out: &mut impl Write) -> io::Result<()> {
    writeln!(
        out,
        "{}",
        format!("lintlint v{} - Workspace Audit Report", report.version).bold()
    )?;
    writeln!(
        out,
        "Target: {} ({} project{} scanned)",
        report.target,
        report.projects.len(),
        if report.projects.len() == 1 { "" } else { "s" }
    )?;
    if let Some(source) = &report.config_source {
        writeln!(out, "Config: {source}")?;
    }
    writeln!(out)?;

    let rule = "-".repeat(80);
    for project in &report.projects {
        let label = match project.status {
            Status::Pass => "PASS".green().bold().to_string(),
            Status::Fail => "FAIL".red().bold().to_string(),
            Status::Skipped => "SKIP".dimmed().bold().to_string(),
        };
        let stars = project
            .stars
            .as_ref()
            .map(|report| format!("{} ", glyph(report.achieved)))
            .unwrap_or_default();
        writeln!(
            out,
            "[{label}] {stars}{} (Profile: {}{})",
            project.root,
            project.profile.as_deref().unwrap_or("none"),
            match &project.parent {
                Some(parent) => format!(", sub-project of {parent}"),
                None => String::new(),
            }
        )?;
        if let Some(mode) = project.sha_pin_mode {
            writeln!(out, "  SHA pins: {}", mode.human())?;
        }
        if let Some(stars) = &project.stars {
            writeln!(
                out,
                "  Achieved: {} Star(s) ({}) | Target: {} Star(s) ({})",
                stars.achieved, stars.name, stars.target, stars.target_name
            )?;
            let mut printed = false;
            // The lowest level with a blocker, which the project reaches next.
            let next_level = stars
                .blockers
                .iter()
                .map(|blocker| blocker.star)
                .filter(|star| *star > stars.achieved)
                .min()
                .unwrap_or(stars.target);
            for level in (stars.achieved + 1)..=stars.target {
                let level_blockers: Vec<_> = stars
                    .blockers
                    .iter()
                    .filter(|blocker| blocker.star == level)
                    .collect();
                if level_blockers.is_empty() {
                    continue;
                }
                printed = true;
                // The next level is the one to work on: the levels beyond it
                // are counted, so a 1★ project does not get every criterion
                // up to Sealed at once.
                if !verbose && level > next_level {
                    let count = level_blockers.len();
                    writeln!(
                        out,
                        "  {}",
                        format!(
                            "Missing for {} ({}): {count} more {} (--verbose lists them)",
                            "★".repeat(usize::from(level)),
                            tier_name(level),
                            if count == 1 { "criterion" } else { "criteria" }
                        )
                        .dimmed()
                    )?;
                    continue;
                }
                writeln!(
                    out,
                    "  Missing for {} ({}):",
                    "★".repeat(usize::from(level)),
                    tier_name(level)
                )?;
                for blocker in level_blockers {
                    let (icon, message) = match blocker.severity {
                        Severity::Error => {
                            ("✗".red().to_string(), blocker.render().red().to_string())
                        }
                        Severity::Warn => (
                            "⚠".yellow().to_string(),
                            blocker.render().yellow().to_string(),
                        ),
                        Severity::Info => (
                            "ℹ".dimmed().to_string(),
                            blocker.render().dimmed().to_string(),
                        ),
                    };
                    writeln!(out, "  {icon} [{level}-Star Check] {message}")?;
                }
            }
            if printed {
                writeln!(out)?;
            }
        }

        for (violation, lines) in grouped_violations(project) {
            let mut rendered = violation.render();
            let more: Vec<String> = lines.iter().skip(1).map(usize::to_string).collect();
            if !more.is_empty() {
                let noun = if more.len() == 1 { "line" } else { "lines" };
                rendered.push_str(&format!(
                    " (+{} more on {noun} {})",
                    more.len(),
                    more.join(", ")
                ));
            }
            let (icon, message) = match violation.severity {
                Severity::Error => ("✗".red().to_string(), rendered.red().to_string()),
                Severity::Warn => ("⚠".yellow().to_string(), rendered.yellow().to_string()),
                Severity::Info => ("ℹ".dimmed().to_string(), rendered.dimmed().to_string()),
            };
            // A finding shared by several profiles names them all, like the
            // star blockers, so it is not printed once per profile.
            let profile = match violation.profile.as_deref() {
                Some(profile) => format!("{} ", format!("({profile})").dimmed()),
                None => String::new(),
            };
            // The finding names the star level it blocks, like the HTML table,
            // so the human report says how far a failure reaches.
            let level = match violation.level {
                Some(level) => format!("{} ", format!("[{level}★ {}]", tier_name(level)).dimmed()),
                None => String::new(),
            };
            writeln!(out, "  {icon} {level}{profile}{message}")?;
        }

        for action in &project.fixes {
            let state = if action.applied {
                "applied".green().to_string()
            } else {
                "planned".dimmed().to_string()
            };
            writeln!(
                out,
                "  {} [{}] {} ({state})",
                "fix".bold(),
                action.risk.label(),
                action.description
            )?;
        }

        if project.status == Status::Pass {
            writeln!(out, "  {} {}", "✓".green(), project.passed_line())?;
        }
        if let Some(modernize) = &project.modernize {
            modernization(modernize, out)?;
        }
        writeln!(out)?;
    }

    writeln!(out, "{rule}")?;
    writeln!(
        out,
        "Summary: {} Passed | {} Failed | {} Skipped (Elapsed: {})",
        report.summary.projects_passed.to_string().green(),
        report.summary.projects_failed.to_string().red(),
        report.summary.projects_skipped,
        format_elapsed(report.elapsed_ms)
    )?;

    let total_violations = report.summary.violations_error
        + report.summary.violations_warn
        + report.summary.violations_info;
    if total_violations > 0 {
        writeln!(
            out,
            "Violations: {} error(s), {} warning(s), {} info",
            report.summary.violations_error,
            report.summary.violations_warn,
            report.summary.violations_info
        )?;
    }
    if let Some(baseline) = &report.baseline {
        writeln!(
            out,
            "Baseline: {} ({} known violation(s) suppressed, {} resolved)",
            baseline.path,
            baseline.suppressed,
            baseline.resolved.len()
        )?;
        for resolved in &baseline.resolved {
            writeln!(out, "  {} Resolved: {resolved}", "✓".green())?;
        }
    }
    if report.summary.violations_suppressed > 0 {
        writeln!(
            out,
            "Suppressed: {} inline lintlint-ignore annotation(s)",
            report.summary.violations_suppressed
        )?;
    }
    let stale_suppressions = report
        .projects
        .iter()
        .flat_map(|project| &project.violations)
        .filter(|violation| violation.is_stale_suppression())
        .count();
    if stale_suppressions > 0 {
        writeln!(
            out,
            "Stale suppressions: {stale_suppressions} lintlint-ignore annotation(s) match no finding"
        )?;
    }
    if report.summary.fixes_planned > 0 {
        writeln!(
            out,
            "Fixes: {} planned, {} applied",
            report.summary.fixes_planned, report.summary.fixes_applied
        )?;
    }
    if report.summary.checks_skipped > 0 {
        writeln!(
            out,
            "Checks skipped: {} above the star target",
            report.summary.checks_skipped
        )?;
    }
    writeln!(out, "Checks executed: {}", report.summary.checks_run)?;
    if let Some(stars) = rating_line(report) {
        writeln!(out, "{stars}")?;
    }
    Ok(())
}

/// The closing rating line, shared by the human report, the GitHub summary
/// and the other formats that show a single rating sentence.
/// The way to the modern profile: the tools to replace, then what the
/// modern profile asks for on top of the current findings. It does not count
/// towards the rating.
fn modernization(modernize: &Modernization, out: &mut impl Write) -> io::Result<()> {
    let rating = modernize
        .stars
        .map(|stars| format!(" (it rates the project {} today)", glyph(stars)))
        .unwrap_or_default();
    writeln!(
        out,
        "  {} {}{rating}:",
        "Modernize to".bold(),
        modernize.profile.bold(),
    )?;
    for replacement in &modernize.replace {
        writeln!(
            out,
            "  {} {} → {}",
            "↻".cyan(),
            replacement.tool,
            replacement.with
        )?;
    }
    for (step, lines) in grouped_steps(&modernize.steps) {
        let mut rendered = step.render();
        if lines.len() > 1 {
            let more: Vec<String> = lines.iter().skip(1).map(usize::to_string).collect();
            let noun = if more.len() == 1 { "line" } else { "lines" };
            rendered.push_str(&format!(
                " (+{} more on {noun} {})",
                more.len(),
                more.join(", ")
            ));
        }
        let level = match step.level {
            Some(level) => format!("{} ", format!("[{level}★ {}]", tier_name(level)).dimmed()),
            None => String::new(),
        };
        writeln!(out, "  {} {level}{}", "→".cyan(), rendered.dimmed())?;
    }
    Ok(())
}

/// The modernization steps by star level, one entry per finding and file
/// with every line it was found on, like the findings themselves.
fn grouped_steps(steps: &[Violation]) -> Vec<(&Violation, Vec<usize>)> {
    let mut sorted: Vec<&Violation> = steps.iter().collect();
    sorted.sort_by(|left, right| {
        (
            left.level.unwrap_or(u8::MAX),
            &left.message,
            &left.file,
            left.line,
        )
            .cmp(&(
                right.level.unwrap_or(u8::MAX),
                &right.message,
                &right.file,
                right.line,
            ))
    });
    let mut grouped: Vec<(&Violation, Vec<usize>)> = Vec::new();
    for step in sorted {
        if let Some((first, lines)) = grouped.last_mut() {
            if first.message == step.message && first.file == step.file && step.line.is_some() {
                lines.extend(step.line);
                continue;
            }
        }
        grouped.push((step, step.line.into_iter().collect()));
    }
    grouped
}

pub(crate) fn rating_line(report: &WorkspaceReport) -> Option<String> {
    stars_line(&rated_projects(report))
}

fn rated_projects(report: &WorkspaceReport) -> Vec<&StarReport> {
    report
        .projects
        .iter()
        .filter_map(|project| project.stars.as_ref())
        .collect()
}

/// The closing rating: a single project's achieved and target tier, or the
/// average achieved tier plus each project's target across a workspace.
fn stars_line(projects: &[&StarReport]) -> Option<String> {
    if let Some(stars) = projects.first().filter(|_| projects.len() == 1) {
        let mut line = format!(
            "Stars: {} {}/5 ({})",
            glyph(stars.achieved),
            stars.achieved,
            stars.name
        );
        if stars.target > stars.achieved {
            line.push_str(&format!(
                " | Target: {} {}/5 ({})",
                glyph(stars.target),
                stars.target,
                stars.target_name
            ));
        }
        return Some(line);
    }
    if projects.is_empty() {
        return None;
    }

    let total: usize = projects
        .iter()
        .map(|stars| usize::from(stars.achieved.min(5)))
        .sum();
    let average = total as f64 / projects.len() as f64;
    let achieved = distribution(projects.iter().map(|stars| stars.achieved));
    let targets = distribution(projects.iter().map(|stars| stars.target));
    Some(format!(
        "Stars: {average:.1} average ({achieved}) | Targets: {targets}"
    ))
}

/// Count star levels highest first, e.g. `★★★★★ ×1 · ★★★☆☆ ×2`.
///
/// Level 0 is the base of a ladder a project has not reached, so it is
/// listed too rather than leaving that project out of the distribution.
fn distribution(levels: impl Iterator<Item = u8>) -> String {
    let mut counts = [0usize; 6];
    for level in levels {
        counts[usize::from(level.min(5))] += 1;
    }
    (0..=5)
        .rev()
        .filter(|level| counts[usize::from(*level)] > 0)
        .map(|level| format!("{} ×{}", glyph(level), counts[usize::from(level)]))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Human output only: repeated findings with the same check, severity, message,
/// file and a concrete line collapse into one line listing the remaining line
/// numbers. The report model keeps a violation per line, so JSON, annotations
/// and per-line suppressions stay exact.
fn grouped_violations(project: &ProjectReport) -> Vec<(&Violation, Vec<usize>)> {
    let mut groups: Vec<(&Violation, Vec<usize>)> = Vec::new();
    for violation in &project.violations {
        if let Some(line) = violation.line {
            if let Some((_, lines)) = groups.iter_mut().find(|(first, _)| {
                first.line.is_some()
                    && first.check == violation.check
                    && first.severity == violation.severity
                    && first.message == violation.message
                    && first.file == violation.file
            }) {
                if !lines.contains(&line) {
                    lines.push(line);
                }
                continue;
            }
            groups.push((violation, vec![line]));
        } else {
            groups.push((violation, Vec::new()));
        }
    }
    // By the star level each finding blocks, lowest first, so the report reads
    // in the order the levels are earned; the stable sort keeps the severity
    // order within a level, and findings without a level come last.
    groups.sort_by_key(|(violation, _)| violation.level.unwrap_or(u8::MAX));
    groups
}

fn json(report: &WorkspaceReport, out: &mut impl Write) -> io::Result<()> {
    let encoded = serde_json::to_string_pretty(report).map_err(io::Error::other)?;
    writeln!(out, "{encoded}")
}

fn junit(report: &WorkspaceReport, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#)?;

    let mut suites = String::new();
    let mut total_tests = 0usize;
    let mut total_failures = 0usize;
    let mut total_skipped = 0usize;

    for project in &report.projects {
        let (tests, failures, skipped, body) = suite(project);
        total_tests += tests;
        total_failures += failures;
        total_skipped += skipped;
        suites.push_str(&format!(
            "  <testsuite name=\"{}\" tests=\"{tests}\" failures=\"{failures}\" errors=\"0\" skipped=\"{skipped}\" time=\"0.000\">\n{body}  </testsuite>\n",
            escape(project.profile.as_deref().unwrap_or("none"))
        ));
    }

    // A dashboard shows the rating as a test case, so it sits beside the
    // project suites instead of hiding in an attribute a reader never sees.
    if let Some(rating) = rating_line(report) {
        total_tests += 1;
        suites.push_str(&format!(
            "  <testsuite name=\"star rating\" tests=\"1\" failures=\"0\" errors=\"0\" skipped=\"0\" time=\"0.000\">\n    <testcase classname=\"lintlint\" name=\"{}\"/>\n  </testsuite>\n",
            escape(&rating)
        ));
    }

    writeln!(
        out,
        "<testsuites name=\"lintlint\" tests=\"{total_tests}\" failures=\"{total_failures}\" errors=\"0\" skipped=\"{total_skipped}\" time=\"{:.3}\">",
        report.elapsed_ms / 1000.0
    )?;
    write!(out, "{suites}")?;
    writeln!(out, "</testsuites>")
}

fn suite(project: &ProjectReport) -> (usize, usize, usize, String) {
    let classname = escape(&project.root);

    if project.status == Status::Skipped {
        let body = format!(
            "    <testcase classname=\"{classname}\" name=\"profile detection\"><skipped message=\"no profile matched\"/></testcase>\n"
        );
        return (1, 0, 1, body);
    }

    if project.violations.is_empty() {
        let body = format!(
            "    <testcase classname=\"{classname}\" name=\"compliance\" time=\"0.000\"/>\n"
        );
        return (1, 0, 0, body);
    }

    let mut tests = 0;
    let mut failures = 0;
    let mut body = String::new();
    for violation in &project.violations {
        tests += 1;
        let name = escape(&format!("{}: {}", violation.check, violation.render()));
        match violation.severity {
            Severity::Error => {
                failures += 1;
                body.push_str(&format!(
                    "    <testcase classname=\"{classname}\" name=\"{name}\"><failure type=\"error\" message=\"{}\"/></testcase>\n",
                    escape(&violation.render())
                ));
            }
            Severity::Warn | Severity::Info => {
                body.push_str(&format!(
                    "    <testcase classname=\"{classname}\" name=\"{name}\"><system-out>{}</system-out></testcase>\n",
                    escape(&violation.render())
                ));
            }
        }
    }
    (tests, failures, 0, body)
}

fn github(report: &WorkspaceReport, out: &mut impl Write) -> io::Result<()> {
    for project in &report.projects {
        for violation in &project.violations {
            let level = match violation.severity {
                Severity::Error => "error",
                Severity::Warn => "warning",
                Severity::Info => "notice",
            };
            let mut properties = Vec::new();
            if let Some(file) = &violation.file {
                properties.push(format!(
                    "file={}",
                    escape_property(&format!("{}/{}", project.root, file))
                ));
            }
            if let Some(line) = violation.line {
                properties.push(format!("line={line}"));
            }
            properties.push(format!(
                "title={}",
                escape_property(&format!(
                    "lintlint [{}]",
                    project.profile.as_deref().unwrap_or("no profile")
                ))
            ));
            writeln!(
                out,
                "::{level} {}::{}",
                properties.join(","),
                escape_data(&format!("{}: {}", project.root, violation.render()))
            )?;
        }
    }

    write!(
        out,
        "::notice title=lintlint::{} passed, {} failed, {} skipped ({} error(s), {} warning(s))",
        report.summary.projects_passed,
        report.summary.projects_failed,
        report.summary.projects_skipped,
        report.summary.violations_error,
        report.summary.violations_warn
    )?;
    if let Some(stars) = rating_line(report) {
        write!(out, " | {stars}")?;
    }
    writeln!(out)
}

/// Markdown for a sticky pull-request comment: a project table, then the
/// findings of each failing project under its own heading.
fn markdown(report: &WorkspaceReport, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "## lintlint v{}", report.version)?;
    writeln!(out)?;
    writeln!(
        out,
        "**Target:** `{}` — {} project(s) scanned",
        markdown_text(&report.target),
        report.projects.len()
    )?;
    if let Some(source) = &report.config_source {
        writeln!(out, "**Config:** `{}`", markdown_text(source))?;
    }
    writeln!(out)?;
    writeln!(out, "| Project | Profile | Stars | Status | Findings |")?;
    writeln!(out, "| --- | --- | --- | --- | --- |")?;
    for project in &report.projects {
        let stars = project
            .stars
            .as_ref()
            .map(|stars| glyph(stars.achieved))
            .unwrap_or_else(|| "-".to_string());
        let status = match project.status {
            Status::Pass => "pass",
            Status::Fail => "fail",
            Status::Skipped => "skipped",
        };
        writeln!(
            out,
            "| `{}` | {} | {stars} | {status} | {} |",
            markdown_text(&project.root),
            markdown_text(project.profile.as_deref().unwrap_or("none")),
            project.violations.len()
        )?;
    }

    for project in &report.projects {
        if project.violations.is_empty() {
            continue;
        }
        writeln!(out)?;
        writeln!(out, "### `{}`", markdown_text(&project.root))?;
        writeln!(out)?;
        // By star level, like the human report.
        let mut violations: Vec<&Violation> = project.violations.iter().collect();
        violations.sort_by_key(|violation| violation.level.unwrap_or(u8::MAX));
        for violation in violations {
            let level = violation
                .level
                .map(|level| format!("`[{level}★ {}]` ", tier_name(level)))
                .unwrap_or_default();
            writeln!(
                out,
                "- {level}{} — {}",
                markdown_text(&violation.check),
                markdown_text(&violation.render())
            )?;
        }
    }

    let summary = &report.summary;
    writeln!(out)?;
    writeln!(
        out,
        "**Summary:** {} passed · {} failed · {} skipped · {} error(s), {} warning(s)",
        summary.projects_passed,
        summary.projects_failed,
        summary.projects_skipped,
        summary.violations_error,
        summary.violations_warn
    )?;
    if let Some(rating) = rating_line(report) {
        writeln!(out, "**Rating:** {rating}")?;
    }
    Ok(())
}

/// A stable fingerprint for one finding: its rule, the project's path inside
/// the scan target, its file and its message.
///
/// The line number is left out, so moving a finding down a file keeps the same
/// code-scanning alert; changing the message starts a new one, because it is a
/// different finding. Project paths are relative to the target, so a checkout
/// in another directory produces the same fingerprints.
fn fingerprint(root: &str, violation: &Violation, target: &str) -> String {
    use sha1::{Digest, Sha1};

    let scope = Path::new(root)
        .strip_prefix(target)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| root.to_string());
    let material = format!(
        "{}\0{}\0{}\0{}",
        violation.check,
        scope.replace('\\', "/"),
        violation.file.as_deref().unwrap_or("").replace('\\', "/"),
        violation.message
    );
    let mut hasher = Sha1::new();
    hasher.update(material.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Escape the characters that would break a Markdown table cell or line.
fn markdown_text(value: &str) -> String {
    value.replace('|', "\\|").replace('\n', " ")
}

/// SARIF 2.1.0, for GitHub code scanning and other SARIF consumers.
///
/// Each finding becomes a result with its rule metadata, taken from the rule
/// registry, and a location when it points at a file. Results without a file
/// (missing files, missing CI) still carry the message and rule.
fn sarif(report: &WorkspaceReport, out: &mut impl Write) -> io::Result<()> {
    use serde_json::{Value, json};

    let mut results: Vec<Value> = Vec::new();
    let mut used: Vec<&str> = Vec::new();
    for project in &report.projects {
        for violation in &project.violations {
            if !used.contains(&violation.check.as_str()) {
                used.push(&violation.check);
            }
            let fingerprint = fingerprint(&project.root, violation, &report.target);
            let mut result = json!({
                "ruleId": violation.check,
                "level": match violation.severity {
                    Severity::Error => "error",
                    Severity::Warn => "warning",
                    Severity::Info => "note",
                },
                "message": { "text": violation.render() },
                "partialFingerprints": {
                    "lintlint/v1": fingerprint,
                    "primaryLocationLineHash": match violation.line {
                        Some(line) => format!("{fingerprint}:{line}"),
                        None => fingerprint.clone(),
                    },
                },
                "properties": {
                    "project": project.root,
                    "profile": project.profile,
                    "star": violation.level,
                    "hint": violation.hint,
                },
            });
            if let Some(file) = &violation.file {
                let mut physical = json!({
                    "artifactLocation": {
                        "uri": format!("{}/{}", project.root.trim_end_matches('/'), file),
                    },
                });
                if let Some(line) = violation.line {
                    physical["region"] = json!({ "startLine": line });
                }
                result["locations"] = json!([{ "physicalLocation": physical }]);
            }
            results.push(result);
        }
    }

    let rules: Vec<Value> = used
        .iter()
        .map(|id| match crate::rules::find(id) {
            Some(rule) => json!({
                "id": rule.id,
                "shortDescription": { "text": rule.summary },
                "help": { "text": rule.summary },
                "properties": {
                    "category": crate::rules::category_label(rule.category),
                    "star": rule.level,
                },
            }),
            None => json!({ "id": id }),
        })
        .collect();

    let document = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "lintlint",
                    "version": report.version,
                    "informationUri": env!("CARGO_PKG_REPOSITORY"),
                    "rules": rules,
                },
            },
            "results": results,
        }],
    });
    let encoded = serde_json::to_string_pretty(&document).map_err(io::Error::other)?;
    writeln!(out, "{encoded}")
}

const SCHEMA: &str = include_str!("assets/report.schema.json");

/// Print the versioned JSON report schema.
pub fn write_schema(out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "{SCHEMA}")
}

fn format_elapsed(milliseconds: f64) -> String {
    if milliseconds < 1000.0 {
        format!("{milliseconds:.1}ms")
    } else {
        format!("{:.2}s", milliseconds / 1000.0)
    }
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn escape_data(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn escape_property(value: &str) -> String {
    escape_data(value).replace(':', "%3A").replace(',', "%2C")
}

#[cfg(test)]
mod tests {
    use super::{fingerprint, grouped_violations, junit, stars_line};
    use crate::report::{ProjectReport, Severity, StarReport, Status, Violation, WorkspaceReport};
    use crate::stars::tier_name;

    #[test]
    fn fingerprint_ignores_the_line_and_follows_the_message() {
        let mut violation = Violation::new("git", Severity::Error, "not a repository")
            .with_file_line("README.md", 3);
        let first = fingerprint("/work", &violation, "/work");
        assert_eq!(first.len(), 40);

        violation.line = Some(90);
        assert_eq!(first, fingerprint("/work", &violation, "/work"));

        violation.message = "not a git repository".to_string();
        assert_ne!(first, fingerprint("/work", &violation, "/work"));
    }

    #[test]
    fn fingerprint_is_relative_to_the_scan_target() {
        let violation = Violation::new("git", Severity::Error, "not a repository");
        assert_eq!(
            fingerprint("/work/api", &violation, "/work"),
            fingerprint("/other/checkout/api", &violation, "/other/checkout")
        );
    }

    fn star_report(achieved: u8, target: u8, name: &str, target_name: &str) -> StarReport {
        StarReport {
            achieved,
            target,
            name: name.to_string(),
            target_name: target_name.to_string(),
            blockers: Vec::new(),
        }
    }

    #[test]
    fn closing_rating_reports_single_and_workspace_ratings() {
        let base = star_report(1, 5, "Base", "Sealed");
        assert_eq!(
            stars_line(&[&base]).as_deref(),
            Some("Stars: ★☆☆☆☆ 1/5 (Base) | Target: ★★★★★ 5/5 (Sealed)")
        );

        let sealed = star_report(5, 5, "Sealed", "Sealed");
        assert_eq!(
            stars_line(&[&sealed]).as_deref(),
            Some("Stars: ★★★★★ 5/5 (Sealed)")
        );

        let hardened = star_report(3, 4, "Hardened", "Audited");
        assert_eq!(
            stars_line(&[&base, &hardened]).as_deref(),
            Some("Stars: 2.0 average (★★★☆☆ ×1 · ★☆☆☆☆ ×1) | Targets: ★★★★★ ×1 · ★★★★☆ ×1")
        );

        // A workspace aiming at one tier says so once instead of repeating it.
        let other = star_report(2, 5, "Wired", "Sealed");
        assert_eq!(
            stars_line(&[&base, &other]).as_deref(),
            Some("Stars: 1.5 average (★★☆☆☆ ×1 · ★☆☆☆☆ ×1) | Targets: ★★★★★ ×2")
        );

        // A project at the base of the ladder is part of the distribution,
        // not silently left out of the average's spread.
        let unrated = star_report(0, 5, "Base", "Sealed");
        assert_eq!(
            stars_line(&[&base, &unrated]).as_deref(),
            Some("Stars: 0.5 average (★☆☆☆☆ ×1 · ☆☆☆☆☆ ×1) | Targets: ★★★★★ ×2")
        );

        assert_eq!(stars_line(&[]), None);
    }

    fn rated_project(achieved: u8, target: u8) -> ProjectReport {
        ProjectReport {
            root: "/tmp/ws".to_string(),
            profile: Some("demo".to_string()),
            sha_pin_mode: None,
            description: None,
            parent: None,
            status: Status::Pass,
            checks: Vec::new(),
            checks_run: 1,
            checks_skipped: 0,
            suppressed: 0,
            detail: None,
            stars: Some(star_report(
                achieved,
                target,
                tier_name(achieved),
                tier_name(target),
            )),
            violations: Vec::new(),
            fixes: Vec::new(),
            modernize: None,
        }
    }

    #[test]
    fn human_findings_are_ordered_by_star_level() {
        let mut project = rated_project(1, 5);
        for (level, severity, message) in [
            (Some(4), Severity::Error, "four"),
            (None, Severity::Error, "none"),
            (Some(3), Severity::Warn, "three warn"),
            (Some(3), Severity::Error, "three error"),
            (Some(2), Severity::Warn, "two"),
        ] {
            let mut violation = Violation::new("demo", severity, message);
            violation.level = level;
            project.violations.push(violation);
        }
        let order: Vec<&str> = grouped_violations(&project)
            .iter()
            .map(|(violation, _)| violation.message.as_str())
            .collect();
        assert_eq!(order, ["two", "three warn", "three error", "four", "none"]);
    }

    #[test]
    fn junit_report_carries_the_star_rating() {
        let report =
            WorkspaceReport::new(None, "/tmp/ws".to_string(), 1.0, vec![rated_project(3, 4)]);
        let mut xml = Vec::new();
        junit(&report, &mut xml).unwrap();
        let xml = String::from_utf8(xml).unwrap();
        assert!(
            xml.contains("<testsuite name=\"star rating\" tests=\"1\""),
            "{xml}"
        );
        assert!(
            xml.contains(
                "<testcase classname=\"lintlint\" name=\"Stars: ★★★☆☆ 3/5 (Hardened) | Target: ★★★★☆ 4/5 (Audited)\"/>"
            ),
            "{xml}"
        );
        // The rating suite counts toward the report totals as one more test.
        assert!(
            xml.contains("<testsuites name=\"lintlint\" tests=\"2\""),
            "{xml}"
        );
    }
}
