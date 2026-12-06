//! Output rendering: human, JSON, JUnit XML and GitHub annotations.

use std::io::{self, Write};

use clap::ValueEnum;
use colored::Colorize;

use crate::report::{ProjectReport, Severity, Status, Violation, WorkspaceReport};
use crate::stars::{glyph, tier_name};

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Human,
    Json,
    Junit,
    Github,
}

pub fn write(
    report: &WorkspaceReport,
    format: OutputFormat,
    out: &mut impl Write,
) -> io::Result<()> {
    match format {
        OutputFormat::Human => human(report, out),
        OutputFormat::Json => json(report, out),
        OutputFormat::Junit => junit(report, out),
        OutputFormat::Github => github(report, out),
    }
}

fn human(report: &WorkspaceReport, out: &mut impl Write) -> io::Result<()> {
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
    writeln!(out, "Checks executed: {}", report.summary.checks_run)?;
    Ok(())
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

    writeln!(
        out,
        "::notice title=lintlint::{} passed, {} failed, {} skipped ({} error(s), {} warning(s))",
        report.summary.projects_passed,
        report.summary.projects_failed,
        report.summary.projects_skipped,
        report.summary.violations_error,
        report.summary.violations_warn
    )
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
