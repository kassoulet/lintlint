//! Self-contained HTML report: a short synthesis per project, with the
//! findings behind it available in expandable details.
//!
//! Everything is rendered from the in-memory [`WorkspaceReport`], so the file
//! describes the same run as the human and JSON output. There are no external
//! assets, and one inline script filters the project list, so the file opens
//! from disk and can be attached to a CI run.

use std::fs;
use std::io;
use std::path::Path;

use crate::report::{ProjectReport, Severity, StarBlocker, Status, Violation, WorkspaceReport};
use crate::stars::text_glyph;

/// A subset of Roboto (Apache License 2.0) with the report's own
/// characters, so the file looks the same on every machine instead of
/// depending on a font the reader happens to have installed.
const FONT_TEXT: &[u8] = include_bytes!("assets/inter-regular.woff2");
const FONT_TEXT_BOLD: &[u8] = include_bytes!("assets/inter-semibold.woff2");
/// Roboto Ultralight for the big vertical wordmark.
const FONT_ULTRALIGHT: &[u8] = include_bytes!("assets/roboto-ultralight.woff2");
/// The star, multiplication sign and theme glyphs, from DejaVu Sans (Bitstream
/// Vera licence), which Inter does not carry.
const FONT_SYMBOLS: &[u8] = include_bytes!("assets/symbols.woff2");

const CSS: &str = r#":root {
  color-scheme: light;
  --bg: #ffffff;
  --fg: #17191d;
  --muted: #5c6470;
  --line: #e2e5ea;
  --card: #f6f7f9;
  --pass: #1a7f37;
  --warn: #9a6700;
  --fail: #cf222e;
  --skip: #6e7781;
}
:root[data-theme="dark"] {
  color-scheme: dark;
  --bg: #0d1117;
  --fg: #e6edf3;
  --muted: #8b949e;
  --line: #21262d;
  --card: #161b22;
  --pass: #3fb950;
  --warn: #d29922;
  --fail: #f85149;
  --skip: #8b949e;
}
@media (prefers-color-scheme: dark) {
  :root:not([data-theme]) {
    color-scheme: dark;
    --bg: #0d1117;
    --fg: #e6edf3;
    --muted: #8b949e;
    --line: #21262d;
    --card: #161b22;
    --pass: #3fb950;
    --warn: #d29922;
    --fail: #f85149;
    --skip: #8b949e;
  }
}
* { box-sizing: border-box; }
body {
  margin: 0 auto;
  max-width: 76rem;
  padding: 1.3rem 1.25rem 4rem;
  background: var(--bg);
  color: var(--fg);
  font-family: "lintlint text", "lintlint symbols", "Inter var", Inter,
    "SF Pro Display", "SF Pro Text", "Segoe UI Variable Text", "Segoe UI",
    Roboto, "Helvetica Neue", ui-sans-serif, system-ui, -apple-system, sans-serif;
  font-size: 15px; line-height: 1.55;
  font-variant-numeric: tabular-nums; text-rendering: optimizeLegibility;
}
h1 { margin: 0; font-size: 1.5rem; font-weight: 600; letter-spacing: -0.02em; }
h2 { font-size: 1.1rem; margin: 0 0 0.9rem; font-weight: 600; }
h4 {
  margin: 1.2rem 0 0.4rem; font-size: 0.85rem; font-weight: 400;
  text-transform: uppercase; letter-spacing: 0.04em; color: var(--muted);
}
p { margin: 0.4rem 0; }
code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 0.9em; }
.version { color: var(--muted); font-weight: 400; }
.target { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; word-break: break-all; }
.rating { margin: 0.3rem 0 0; font-size: 0.95rem; }
.muted { color: var(--muted); }
header { border-bottom: 1px solid var(--line); padding-bottom: 1rem; margin-bottom: 1.5rem; }
.summary { margin-bottom: 1.5rem; }
.tiles { display: flex; flex-wrap: wrap; gap: 0.6rem; margin-bottom: 0.6rem; }
.tile {
  display: flex; flex-direction: column; gap: 0.1rem;
  min-width: 6.5rem; padding: 0.6rem 0.9rem;
  border: 1px solid var(--line); border-radius: 0.5rem; background: var(--card);
}
.tile .count { font-size: 1.5rem; font-weight: 650; line-height: 1.1; }
.tile .label { font-size: 0.8rem; color: var(--muted); }
.tile.pass .count { color: var(--pass); }
.tile.warn .count { color: var(--warn); }
.tile.fail .count { color: var(--fail); }
.tile.skip .count { color: var(--skip); }
.meta { color: var(--muted); font-size: 0.88rem; }
.filters {
  position: sticky; top: 0.5rem; z-index: 2;
  display: flex; flex-wrap: wrap; align-items: center; gap: 0.6rem;
  margin: 0 0 1rem; padding: 0.6rem 0.75rem;
  border: 1px solid var(--line); border-radius: 0.5rem; background: var(--card);
  box-shadow: 0 2px 8px rgb(0 0 0 / 0.08);
  font-size: 0.88rem;
}
.filters input[type="search"] {
  flex: 1 1 14rem; padding: 0.35rem 0.5rem;
  border: 1px solid var(--line); border-radius: 0.35rem;
  background: var(--bg); color: var(--fg); font: inherit;
}
.filters select {
  padding: 0.35rem 0.5rem; border: 1px solid var(--line); border-radius: 0.35rem;
  background: var(--bg); color: var(--fg); font: inherit;
}
.filters label {
  display: inline-flex; align-items: center; gap: 0.25rem;
  padding: 0.25rem 0.45rem; border: 1px solid transparent; border-radius: 0.35rem;
  color: var(--muted); white-space: nowrap;
}
.filters label:hover { border-color: var(--line); color: var(--fg); }
#filter-count {
  margin-left: auto; padding-left: 0.6rem; white-space: nowrap;
  border-left: 1px solid var(--line); color: var(--muted);
}
.logo {
  position: fixed; top: 0; padding-top: 0.2rem;
  left: max(0.9rem, calc((100vw - 76rem) / 2 - 6.1rem));
  writing-mode: vertical-rl; transform: rotate(180deg); z-index: 0;
  font-size: clamp(4rem, 8.4vw, 6.4rem); font-weight: 100; line-height: 1;
  letter-spacing: 0.18em; color: var(--line);
  user-select: none; pointer-events: none; opacity: 0.5;
}
/* The wordmark sits in the page's left margin, never inside the content
   column, so both margins stay the same width; below the width where that
   margin can hold it, it is hidden rather than shifting the content. */
@media (max-width: 1420px) { .logo { display: none; } }
#theme-toggle, #theme-reset {
  padding: 0.3rem 0.55rem; border: 1px solid var(--line); border-radius: 0.35rem;
  background: var(--bg); color: var(--muted); font: inherit; cursor: pointer;
}
#theme-toggle:hover, #theme-reset:hover { color: var(--fg); border-color: var(--muted); }

.tagline {
  margin: 0.15rem 0 0.4rem; color: var(--muted);
  font-size: 0.95rem; font-style: italic; letter-spacing: 0.01em;
}
.projects { display: flex; flex-direction: column; gap: 0.6rem; }
details.project {
  border: 1px solid var(--line); border-radius: 0.5rem; background: var(--card);
}
details.project > summary {
  display: flex; flex-wrap: wrap; align-items: baseline; gap: 0.6rem;
  padding: 0.7rem 0.9rem; cursor: pointer;
}
details.project > summary::marker { color: var(--muted); }
details.project[open] > summary { border-bottom: 1px solid var(--line); }
.pill {
  padding: 0.05rem 0.45rem; border-radius: 999px; border: 1px solid currentColor;
  font-size: 0.72rem; font-weight: 700; letter-spacing: 0.03em;
}
.pill.pass { color: var(--pass); }
.pill.warn { color: var(--warn); }
.pill.fail { color: var(--fail); }
.pill.skip { color: var(--skip); }
.path { font-weight: 600; word-break: break-all; }
.tag {
  padding: 0.05rem 0.4rem; border: 1px solid var(--line); border-radius: 0.3rem;
  font-size: 0.75rem; color: var(--muted); background: var(--bg);
}
.synthesis { flex: 1 1 20rem; color: var(--muted); font-size: 0.88rem; }
.stars { letter-spacing: 0.08em; font-size: 0.85rem; min-width: 6.4rem; }
.body { padding: 0.2rem 0.9rem 0.9rem; }
.sev { font-weight: 700; font-size: 0.8rem; text-transform: uppercase; }
.sev.fail { color: var(--fail); }
.sev.warn { color: var(--warn); }
.sev.info { color: var(--skip); }
table { width: 100%; border-collapse: collapse; font-size: 0.9rem; }
th {
  text-align: left; padding: 0.4rem 0.5rem; font-size: 0.76rem;
  text-transform: uppercase; letter-spacing: 0.04em;
  color: var(--muted); border-bottom: 1px solid var(--line);
}
td { padding: 0.45rem 0.5rem; border-bottom: 1px solid var(--line); vertical-align: top; }
tr:last-child td { border-bottom: none; }
.hint { color: var(--muted); font-size: 0.85rem; margin-top: 0.15rem; }
ul { margin: 0.2rem 0; padding-left: 1.2rem; }
li { margin: 0.15rem 0; }
details.checks {
  margin: 0.9rem 0; border: 1px solid var(--line); border-radius: 0.4rem;
  background: var(--bg);
}
details.checks > summary {
  padding: 0.45rem 0.6rem; cursor: pointer; color: var(--muted);
  font-size: 0.86rem;
}
details.checks[open] > summary { border-bottom: 1px solid var(--line); }
details.checks table { font-size: 0.86rem; }
footer { margin-top: 2rem; font-size: 0.82rem; }
"#;

/// One inline script: a project is hidden when its status, profile or path
/// stops matching the filters, so a large workspace stays readable without
/// paging through every project.
const SCRIPT: &str = r#"<script>
const projects = [...document.querySelectorAll("details.project")];
const text = document.getElementById("filter-text");
const profile = document.getElementById("filter-profile");
const count = document.getElementById("filter-count");
const statuses = [...document.querySelectorAll(".filter-status")];
const toggle = document.getElementById("theme-toggle");
const reset = document.getElementById("theme-reset");
const root = document.documentElement;
const stored = localStorage.getItem("lintlint-theme");
if (stored === "light" || stored === "dark") root.dataset.theme = stored;
toggle.addEventListener("click", () => {
  const current = root.dataset.theme
    || (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
  const next = current === "dark" ? "light" : "dark";
  root.dataset.theme = next;
  localStorage.setItem("lintlint-theme", next);
});
reset.addEventListener("click", () => {
  delete root.dataset.theme;
  localStorage.removeItem("lintlint-theme");
});
const names = [...new Set(projects.flatMap((project) => project.dataset.profile.split(", ").filter(Boolean)))].sort();
for (const name of names) {
  const option = document.createElement("option");
  option.value = name;
  option.textContent = name;
  profile.append(option);
}
function apply() {
  const needle = text.value.trim().toLowerCase();
  const wanted = profile.value;
  const allowed = new Set(statuses.filter((box) => box.checked).map((box) => box.value));
  let shown = 0;
  for (const project of projects) {
    const path = project.dataset.path.toLowerCase();
    const profiles = project.dataset.profile.toLowerCase();
    const match = (!needle || path.includes(needle) || profiles.includes(needle))
      && (!wanted || profiles.split(", ").includes(wanted))
      && allowed.has(project.dataset.status);
    project.hidden = !match;
    if (match) shown += 1;
  }
  count.textContent = `${shown} of ${projects.length} shown`;
}
for (const control of [text, profile, ...statuses]) control.addEventListener("input", apply);
apply();
</script>"#;

/// Padded base64, for the embedded font faces, so the report stays one file.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let second = *chunk.get(1).unwrap_or(&0);
        let third = *chunk.get(2).unwrap_or(&0);
        let value = (u32::from(chunk[0]) << 16) | (u32::from(second) << 8) | u32::from(third);
        out.push(char::from(ALPHABET[(value >> 18) as usize & 63]));
        out.push(char::from(ALPHABET[(value >> 12) as usize & 63]));
        out.push(if chunk.len() > 1 {
            char::from(ALPHABET[(value >> 6) as usize & 63])
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            char::from(ALPHABET[value as usize & 63])
        } else {
            '='
        });
    }
    out
}

/// The embedded faces: regular and semibold text, the symbols Roboto does not
/// carry (stars, `×` and the theme glyph), and the display cut for the title
/// and the wordmark.
fn font_faces() -> String {
    format!(
        "/* Roboto, Copyright 2011 Google Inc., Apache License 2.0.\n   \
         DejaVu Sans symbols, Copyright 2003 Bitstream Inc., Bitstream Vera license. */\n{}",
        font_data()
    )
}

fn font_data() -> String {
    format!(
        "@font-face {{ font-family: \"lintlint text\"; font-style: normal; font-weight: 400;\n  src: url(data:font/woff2;base64,{}) format(\"woff2\"); font-display: swap; }}\n\
         @font-face {{ font-family: \"lintlint text\"; font-style: normal; font-weight: 600;\n  src: url(data:font/woff2;base64,{}) format(\"woff2\"); font-display: swap; }}\n\
         @font-face {{ font-family: \"lintlint symbols\"; font-style: normal; font-weight: 400;\n  unicode-range: U+2605-2606, U+25D0, U+00D7;\n  src: url(data:font/woff2;base64,{}) format(\"woff2\"); font-display: swap; }}\n\
         @font-face {{ font-family: \"lintlint text\"; font-style: normal; font-weight: 100;\n  src: url(data:font/woff2;base64,{}) format(\"woff2\"); font-display: swap; }}",
        base64(FONT_TEXT),
        base64(FONT_TEXT_BOLD),
        base64(FONT_SYMBOLS),
        base64(FONT_ULTRALIGHT)
    )
}

/// Write a standalone HTML report to `path`, creating missing directories.
pub fn write(report: &WorkspaceReport, path: &Path) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, render(report))
}

/// Render the report as one self-contained HTML document.
pub fn render(report: &WorkspaceReport) -> String {
    let mut html = String::new();
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n");
    html.push_str("<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str(&format!(
        "<title>lintlint report - {}</title>\n<style>\n{}\n{CSS}</style>\n</head>\n<body>\n",
        escape(&report.target),
        font_faces()
    ));

    html.push_str("<div class=\"logo\" aria-hidden=\"true\">lintlint</div>\n<header>\n");
    html.push_str(&format!(
        "<h1>lintlint <span class=\"version\">v{}</span></h1>\n<p class=\"tagline\">Linting your linters.</p>\n<p class=\"target\">{}</p>\n",
        escape(&report.version),
        escape(&report.target)
    ));
    if let Some(source) = &report.config_source {
        html.push_str(&format!(
            "<p class=\"muted\">Config: {}</p>\n",
            escape(source)
        ));
    }
    if let Some(stars) = crate::reporter::rating_line(report) {
        html.push_str(&format!("<p class=\"rating\">{}</p>\n", escape(&stars)));
    }
    html.push_str("</header>\n<main>\n");

    html.push_str("<section class=\"summary\">\n");
    html.push_str(&format!(
        "<h2>{} project{}</h2>\n<div class=\"tiles\">\n",
        report.projects.len(),
        if report.projects.len() == 1 { "" } else { "s" }
    ));
    for (label, count, class) in [
        ("passed", report.summary.projects_passed, "pass"),
        ("failed", report.summary.projects_failed, "fail"),
        ("skipped", report.summary.projects_skipped, "skip"),
    ] {
        html.push_str(&format!(
            "<div class=\"tile {class}\"><span class=\"count\">{count}</span><span class=\"label\">{label}</span></div>\n"
        ));
    }
    if let Some(average) = stars_summary(report) {
        html.push_str(&format!(
            "<div class=\"tile rating\"><span class=\"count\">{average}</span><span class=\"label\">average stars</span></div>\n"
        ));
    }
    html.push_str("</div>\n");
    let skipped = if report.summary.checks_skipped > 0 {
        format!(
            "{} check(s) skipped above the star target · ",
            report.summary.checks_skipped
        )
    } else {
        String::new()
    };
    html.push_str(&format!(
        "<p class=\"meta\">{} error(s) · {} warning(s) · {} info · {skipped}{} check(s) executed · {}</p>\n",
        report.summary.violations_error,
        report.summary.violations_warn,
        report.summary.violations_info,
        report.summary.checks_run,
        elapsed(report.elapsed_ms)
    ));
    if let Some(baseline) = &report.baseline {
        html.push_str(&format!(
            "<p class=\"meta\">Baseline <code>{}</code>: {} known violation(s) suppressed, {} resolved</p>\n",
            escape(&baseline.path),
            baseline.suppressed,
            baseline.resolved.len()
        ));
    }
    if report.summary.fixes_planned > 0 {
        html.push_str(&format!(
            "<p class=\"meta\">Fixes: {} planned · {} applied</p>\n",
            report.summary.fixes_planned, report.summary.fixes_applied
        ));
    }
    html.push_str("</section>\n<section class=\"filters\">\n");
    html.push_str(
        "<input type=\"search\" id=\"filter-text\" placeholder=\"Filter by path or profile\">\n",
    );
    html.push_str(
        "<button id=\"theme-toggle\" type=\"button\" aria-label=\"Toggle light and dark colours\">◐ theme</button>\n",
    );
    html.push_str(
        "<button id=\"theme-reset\" type=\"button\" title=\"Follow the system theme\">auto</button>\n",
    );
    for (class, label) in [("pass", "passed"), ("fail", "failed"), ("skip", "skipped")] {
        html.push_str(&format!(
            "<label><input type=\"checkbox\" class=\"filter-status\" value=\"{class}\" checked> {label}</label>\n"
        ));
    }
    html.push_str(
        "<select id=\"filter-profile\"><option value=\"\">Every profile</option></select>\n",
    );
    html.push_str("<span id=\"filter-count\" class=\"muted\"></span>\n</section>\n<section class=\"projects\">\n");

    for project in &report.projects {
        render_project(project, &mut html);
    }

    html.push_str("</section>\n");
    html.push_str(SCRIPT);
    html.push_str("</main>\n");
    html.push_str(&format!(
        "<footer class=\"muted\">Generated by lintlint v{} on {}.</footer>\n</body>\n</html>\n",
        escape(&report.version),
        generated_on()
    ));
    html
}

/// Average achieved tier for the summary of a multi-project report. `None`
/// when a single project is rated: the report header carries its rating and
/// its own row repeats it, so a tile would only add a third copy.
fn stars_summary(report: &WorkspaceReport) -> Option<String> {
    if report.projects.len() < 2 {
        return None;
    }
    let achieved: Vec<u8> = report
        .projects
        .iter()
        .filter_map(|project| project.stars.as_ref().map(|stars| stars.achieved.min(5)))
        .collect();
    if achieved.is_empty() {
        return None;
    }
    let spread: usize = achieved.iter().map(|level| usize::from(*level)).sum();
    Some(format!("{:.1}", spread as f64 / achieved.len() as f64))
}

fn render_project(project: &ProjectReport, html: &mut String) {
    let class = status_class(project.status);
    html.push_str(&format!(
        "<details class=\"project\" data-status=\"{}\" data-profile=\"{}\" data-path=\"{}\">\n<summary>\n",
        class,
        escape(project.profile.as_deref().unwrap_or("")),
        escape(&project.root)
    ));
    // The rating leads the row, so every project's glyphs line up, including
    // a skipped project, which shows five empty stars.
    match &project.stars {
        Some(stars) => html.push_str(&format!(
            "<span class=\"stars\" title=\"{} of {} stars ({}); target {} ({})\">{}</span>\n",
            stars.achieved,
            stars.target,
            escape(&stars.name),
            stars.target,
            escape(&stars.target_name),
            text_glyph(stars.achieved)
        )),
        None => html.push_str("<span class=\"stars\" title=\"not rated\">☆☆☆☆☆</span>\n"),
    }
    html.push_str(&format!(
        "<span class=\"pill {class}\">{}</span>\n",
        status_label(project.status)
    ));
    html.push_str(&format!(
        "<span class=\"path\">{}</span>\n",
        escape(&project.root)
    ));
    if let Some(profile) = &project.profile {
        html.push_str(&format!("<span class=\"tag\">{}</span>\n", escape(profile)));
    }
    html.push_str(&format!(
        "<span class=\"synthesis\">{}</span>\n</summary>\n<div class=\"body\">\n",
        escape(&synthesis(project))
    ));

    let mut meta = Vec::new();
    if let Some(parent) = &project.parent {
        meta.push(format!("sub-project of <code>{}</code>", escape(parent)));
    }
    if let Some(mode) = project.sha_pin_mode {
        meta.push(format!("SHA pins: {}", mode.human()));
    }
    if let Some(detail) = &project.detail {
        meta.push(escape(detail));
    }
    if project.suppressed > 0 {
        meta.push(format!(
            "{} suppressed by inline annotations",
            project.suppressed
        ));
    }
    if !meta.is_empty() {
        html.push_str(&format!("<p class=\"meta\">{}</p>\n", meta.join(" · ")));
    }

    render_stars(project, html);
    render_checks(project, html);
    render_violations(project, html);
    render_fixes(project, html);
    render_modernization(project, html);

    html.push_str("</div>\n</details>\n");
}

fn render_stars(project: &ProjectReport, html: &mut String) {
    let Some(stars) = &project.stars else {
        return;
    };
    html.push_str(&format!(
        "<p><strong>{}</strong> of <strong>{}</strong> stars ({}; target {})</p>\n",
        stars.achieved,
        stars.target,
        escape(&stars.name),
        escape(&stars.target_name)
    ));
    for level in (stars.achieved + 1)..=stars.target {
        let blockers: Vec<&StarBlocker> = stars
            .blockers
            .iter()
            .filter(|blocker| blocker.star == level)
            .collect();
        if blockers.is_empty() {
            continue;
        }
        let glyph = "★".repeat(usize::from(level));
        html.push_str(&format!(
            "<div class=\"blockers\">\n<h4>Missing for {} tier {glyph}</h4>\n<ul>\n",
            crate::stars::tier_name(level)
        ));
        for blocker in blockers {
            html.push_str(&format!(
                "<li><span class=\"sev {}\">{}</span> {}</li>\n",
                severity_class(blocker.severity),
                severity_label(blocker.severity),
                escape(&blocker.render())
            ));
        }
        html.push_str("</ul>\n</div>\n");
    }
}

/// Every check that ran, expanded on demand, so the passes behind a green
/// project are as visible as the findings behind a red one.
fn render_checks(project: &ProjectReport, html: &mut String) {
    if project.checks.is_empty() {
        return;
    }
    let with_findings = project
        .checks
        .iter()
        .filter(|check| check.findings > 0)
        .count();
    html.push_str(&format!(
        "<details class=\"checks\">\n<summary>Checks: {} executed · {} with findings</summary>\n",
        project.checks.len(),
        with_findings
    ));
    html.push_str(
        "<table>\n<thead><tr><th>Check</th><th>Star</th><th>Result</th></tr></thead>\n<tbody>\n",
    );
    for check in &project.checks {
        // A check is either ok or a finding: the row says so outright
        // instead of grading the finding as an error or a warning.
        let (class, label) = match check.severity {
            None => ("pass", "ok".to_string()),
            Some(_) => ("fail", format!("{} finding(s)", check.findings)),
        };
        // A check keeps the profile that ran it; a single-profile project's
        // checks fall back to that profile, so every row names one.
        let profile = check
            .profile
            .as_deref()
            .or(project.profile.as_deref())
            .map(|profile| format!(" <span class=\"tag\">{}</span>", escape(profile)))
            .unwrap_or_default();
        let level = star_tag(check.level);
        html.push_str(&format!(
            "<tr><td>{}{profile}</td><td>{level}</td><td><span class=\"sev {class}\">{}</span>",
            escape(&check.check),
            escape(&label)
        ));
        if !check.details.is_empty() {
            html.push_str("<ul class=\"hint\">\n");
            for detail in &check.details {
                html.push_str(&format!("<li>{}</li>\n", escape(detail)));
            }
            html.push_str("</ul>\n");
        }
        html.push_str("</td></tr>\n");
    }
    html.push_str("</tbody>\n</table>\n</details>\n");
}

/// The `Star` cell: the level a check's findings block, or nothing when the
/// check sits outside the ladder.
fn star_tag(level: Option<u8>) -> String {
    level
        .map(|level| {
            format!(
                "<span class=\"tag\" title=\"blocks the {} level\">{}</span>",
                crate::stars::tier_name(level),
                level
            )
        })
        .unwrap_or_default()
}

fn render_violations(project: &ProjectReport, html: &mut String) {
    if project.violations.is_empty() {
        html.push_str("<p class=\"muted\">No violations.</p>\n");
        return;
    }

    html.push_str(
        "<table>\n<thead><tr><th>Severity</th><th>Star</th><th>Check</th><th>Finding</th></tr></thead>\n<tbody>\n",
    );
    for violation in &project.violations {
        let profile = violation
            .profile
            .as_deref()
            .map(|profile| format!(" <span class=\"tag\">{}</span>", escape(profile)))
            .unwrap_or_default();
        let level = star_tag(violation.level);
        html.push_str(&format!(
            "<tr><td><span class=\"sev {}\">{}</span></td><td>{level}</td><td><code>{}</code></td><td>{}{profile}{}</td></tr>\n",
            severity_class(violation.severity),
            severity_label(violation.severity),
            escape(&violation.check),
            escape(&violation.render()),
            hint(violation)
        ));
    }
    html.push_str("</tbody>\n</table>\n");
}

fn render_fixes(project: &ProjectReport, html: &mut String) {
    if project.fixes.is_empty() {
        return;
    }
    html.push_str("<h4>Remediation</h4>\n<ul>\n");
    for action in &project.fixes {
        html.push_str(&format!(
            "<li><span class=\"tag\">{}</span> {} <span class=\"muted\">({})</span></li>\n",
            escape(action.risk.label()),
            escape(&action.description),
            if action.applied { "applied" } else { "planned" }
        ));
    }
    html.push_str("</ul>\n");
}

/// The way to the modern profile, after the findings it does not count in.
fn render_modernization(project: &ProjectReport, html: &mut String) {
    let Some(modernize) = &project.modernize else {
        return;
    };
    let rating = modernize
        .stars
        .map(|stars| {
            format!(
                " <span class=\"muted\">(it rates the project {} today)</span>",
                crate::stars::glyph(stars)
            )
        })
        .unwrap_or_default();
    html.push_str(&format!(
        "<div class=\"blockers\">\n<h4>Modernize to {}{rating}</h4>\n<ul>\n",
        escape(&modernize.profile),
    ));
    for replacement in &modernize.replace {
        html.push_str(&format!(
            "<li><span class=\"tag\">replace</span> {} → {}</li>\n",
            escape(&replacement.tool),
            escape(&replacement.with)
        ));
    }
    let mut steps: Vec<&Violation> = modernize.steps.iter().collect();
    steps.sort_by_key(|step| step.level.unwrap_or(u8::MAX));
    for step in steps {
        html.push_str(&format!(
            "<li>{} {}</li>\n",
            star_tag(step.level),
            escape(&step.render())
        ));
    }
    html.push_str("</ul>\n</div>\n");
}

fn hint(violation: &Violation) -> String {
    match &violation.hint {
        Some(hint) => format!("<div class=\"hint\">→ {}</div>", escape(hint)),
        None => String::new(),
    }
}

/// One short sentence per project: what the run found, the star level and the
/// single most useful next step.
fn synthesis(project: &ProjectReport) -> String {
    if project.status == Status::Skipped {
        return project
            .violations
            .first()
            .map(|violation| violation.message.clone())
            .unwrap_or_else(|| "no profile matched".to_string());
    }

    let errors = count(project, Severity::Error);
    let warnings = count(project, Severity::Warn);
    let infos = count(project, Severity::Info);

    let mut parts = Vec::new();
    if errors + warnings == 0 {
        parts.push(format!("all {} checks passed", project.checks_run));
    } else {
        let mut findings = Vec::new();
        for (count, noun) in [(errors, "error"), (warnings, "warning"), (infos, "info")] {
            if count > 0 {
                findings.push(format!(
                    "{count} {noun}{}",
                    if count == 1 { "" } else { "s" }
                ));
            }
        }
        parts.push(findings.join(", "));
        let checks = failing_checks(project);
        if !checks.is_empty() {
            parts.push(format!("in {}", checks.join(", ")));
        }
    }
    if let Some(stars) = &project.stars {
        parts.push(format!("{} of {} stars", stars.achieved, stars.target));
    }
    if project.suppressed > 0 {
        parts.push(format!("{} suppressed", project.suppressed));
    }

    let mut text = parts.join(" · ");
    if project.status != Status::Pass {
        let next = project
            .stars
            .as_ref()
            .and_then(|stars| stars.blockers.iter().min_by_key(|blocker| blocker.star))
            .map(StarBlocker::render)
            .or_else(|| project.violations.first().map(Violation::render));
        if let Some(next) = next {
            text.push_str(&format!(" · next: {next}"));
        }
    }
    text
}

fn count(project: &ProjectReport, severity: Severity) -> usize {
    project
        .violations
        .iter()
        .filter(|violation| violation.severity == severity)
        .count()
}

/// Distinct checks with findings, keeping the synthesis to one short line.
fn failing_checks(project: &ProjectReport) -> Vec<String> {
    let mut checks: Vec<&str> = project
        .violations
        .iter()
        .map(|violation| violation.check.as_str())
        .collect();
    checks.sort_unstable();
    checks.dedup();
    let total = checks.len();
    checks.truncate(3);
    let mut checks: Vec<String> = checks.into_iter().map(str::to_string).collect();
    if total > checks.len() {
        checks.push(format!("+{} more", total - checks.len()));
    }
    checks
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Pass => "PASS",
        Status::Fail => "FAIL",
        Status::Skipped => "SKIP",
    }
}

fn status_class(status: Status) -> &'static str {
    match status {
        Status::Pass => "pass",
        Status::Fail => "fail",
        Status::Skipped => "skip",
    }
}

fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warn => "warn",
        Severity::Info => "info",
    }
}

fn severity_class(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "fail",
        Severity::Warn => "warn",
        Severity::Info => "info",
    }
}

/// UTC date of this run, formatted as `YYYY-MM-DD`.
fn generated_on() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Civil date of `days` since the Unix epoch, by Howard Hinnant's
/// `civil_from_days`, so the report needs no date dependency.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = (z - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_position = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_position + 2) / 5 + 1) as u32;
    let month = if month_position < 10 {
        month_position + 3
    } else {
        month_position - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn elapsed(milliseconds: f64) -> String {
    if milliseconds < 1000.0 {
        format!("{milliseconds:.1}ms")
    } else {
        format!("{:.2}s", milliseconds / 1000.0)
    }
}

fn escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{CheckOutcome, StarReport};

    #[test]
    fn every_checks_panel_row_carries_its_profile() {
        let mut clean = project(Status::Fail, "web");
        clean.checks = vec![
            CheckOutcome {
                check: "git repository".to_string(),
                findings: 0,
                severity: None,
                details: Vec::new(),
                profile: Some("repo, rust".to_string()),
                level: Some(1),
            },
            CheckOutcome {
                check: "license compliance".to_string(),
                findings: 1,
                severity: Some(Severity::Warn),
                details: Vec::new(),
                profile: None,
                level: Some(1),
            },
        ];
        let html = render(&WorkspaceReport::new(
            None,
            "/tmp/ws".to_string(),
            1.0,
            vec![clean],
        ));
        let rows = html
            .split("<thead><tr><th>Check</th><th>Star</th><th>Result</th></tr></thead>")
            .nth(1)
            .expect("checks table");
        let rows = rows.split("</tbody>").next().unwrap();
        assert_eq!(rows.matches("<tr><td>").count(), 2, "{rows}");
        assert_eq!(rows.matches("title=\"blocks the").count(), 2, "{rows}");
        assert!(
            rows.contains("<span class=\"tag\">repo, rust</span>"),
            "{rows}"
        );
        assert!(rows.contains("<span class=\"tag\">demo</span>"), "{rows}");
    }

    #[test]
    fn keeps_accented_paths_in_the_embedded_face() {
        let report = render(&WorkspaceReport::new(
            None,
            "café/naïve".to_string(),
            1.0,
            vec![project(Status::Pass, "café/naïve")],
        ));
        assert!(report.contains("café/naïve"), "{report}");
    }

    #[test]
    fn embeds_the_fonts_as_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        // WOFF2 files start with the magic `wOF2`, so the base64 starts
        // with `d09GMg`.
        assert_eq!(
            font_faces()
                .matches("data:font/woff2;base64,d09GMg")
                .count(),
            4
        );
    }

    fn project(status: Status, root: &str) -> ProjectReport {
        ProjectReport {
            root: root.to_string(),
            profile: Some("demo".to_string()),
            sha_pin_mode: None,
            description: None,
            parent: None,
            status,
            checks: Vec::new(),
            checks_run: 3,
            checks_skipped: 0,
            suppressed: 0,
            detail: None,
            stars: None,
            violations: Vec::new(),
            fixes: Vec::new(),
            modernize: None,
        }
    }

    #[test]
    fn filter_box_names_every_status_and_marks_its_projects() {
        let mut clean = project(Status::Pass, "web");
        clean.profile = Some("python-fast".to_string());
        let report = WorkspaceReport::new(
            None,
            "/tmp/ws".to_string(),
            1.0,
            vec![clean, project(Status::Fail, "api")],
        );
        let html = render(&report);
        assert!(html.contains("id=\"filter-text\""), "{html}");
        assert!(
            html.contains("class=\"filter-status\" value=\"fail\" checked"),
            "{html}"
        );
        assert!(
            html.contains("data-status=\"pass\" data-profile=\"python-fast\" data-path=\"web\""),
            "{html}"
        );
        assert!(html.contains("id=\"filter-profile\""), "{html}");
        assert!(html.contains("of \u{24}{projects.length} shown"), "{html}");
    }

    #[test]
    fn checks_panel_lists_every_check_and_its_result() {
        let mut clean = project(Status::Fail, "web");
        clean.checks = vec![
            CheckOutcome {
                check: "git repository".to_string(),
                findings: 0,
                severity: None,
                details: Vec::new(),
                profile: None,
                level: Some(1),
            },
            CheckOutcome {
                check: "license compliance".to_string(),
                findings: 1,
                severity: Some(Severity::Warn),
                details: vec!["License text in LICENSE is not recognised".to_string()],
                profile: None,
                level: Some(1),
            },
        ];
        let html = render(&WorkspaceReport::new(
            None,
            "/tmp/ws".to_string(),
            1.0,
            vec![clean],
        ));
        assert!(
            html.contains("<summary>Checks: 2 executed · 1 with findings</summary>"),
            "{html}"
        );
        assert!(
            html.contains("<th>Check</th><th>Star</th><th>Result</th>"),
            "{html}"
        );
        assert!(
            html.contains(
                "<td>git repository <span class=\"tag\">demo</span></td><td><span class=\"tag\" title=\"blocks the Base level\">1</span></td><td><span class=\"sev pass\">ok</span></td>"
            ),
            "{html}"
        );
        assert!(
            html.contains(
                "<td>license compliance <span class=\"tag\">demo</span></td><td><span class=\"tag\" title=\"blocks the Base level\">1</span></td><td><span class=\"sev fail\">1 finding(s)</span><ul class=\"hint\">"
            ),
            "{html}"
        );
    }

    #[test]
    fn synthesis_reports_a_clean_run() {
        assert_eq!(
            synthesis(&project(Status::Pass, "web")),
            "all 3 checks passed"
        );
    }

    #[test]
    fn synthesis_names_the_next_finding() {
        let mut failing = project(Status::Fail, "web");
        failing.violations.push(
            Violation::new("hooks", Severity::Error, "Git hook missing: pre-commit")
                .with_file(".git/hooks/pre-commit"),
        );
        assert_eq!(
            synthesis(&failing),
            "1 error · in hooks · next: Git hook missing: pre-commit (.git/hooks/pre-commit)"
        );
    }

    fn rated(status: Status, root: &str, achieved: u8) -> ProjectReport {
        let mut project = project(status, root);
        project.stars = Some(StarReport {
            achieved,
            target: achieved.max(1),
            name: crate::stars::tier_name(achieved).to_string(),
            target_name: crate::stars::tier_name(achieved.max(1)).to_string(),
            blockers: Vec::new(),
        });
        project
    }

    #[test]
    fn summary_shows_the_star_distribution() {
        let report = WorkspaceReport::new(
            None,
            "/tmp/ws".to_string(),
            4.0,
            vec![
                rated(Status::Pass, "gold", 5),
                rated(Status::Pass, "ok", 2),
                rated(Status::Fail, "bare", 0),
            ],
        );
        let html = render(&report);
        assert!(
            html.contains(
                "<span class=\"count\">2.3</span><span class=\"label\">average stars</span>"
            ),
            "{html}"
        );
        // The header carries the same closing line as the human report, with
        // the per-level distribution and each project's target.
        assert!(
            html.contains(
                "<p class=\"rating\">Stars: 2.3 average (★★★★★ ×1 · ★★☆☆☆ ×1 · ☆☆☆☆☆ ×1) | Targets: ★★★★★ ×1 · ★★☆☆☆ ×1 · ★☆☆☆☆ ×1</p>"
            ),
            "{html}"
        );
        // The old summary meta line is gone: the header holds the rating.
        assert!(!html.contains("<p class=\"meta\">Stars:"), "{html}");
    }

    #[test]
    fn the_rating_leads_the_project_row() {
        let report = WorkspaceReport::new(
            None,
            "/tmp/ws".to_string(),
            4.0,
            vec![rated(Status::Pass, "solo", 3)],
        );
        let html = render(&report);
        let stars = html.find("class=\"stars\"").expect("stars row");
        let pill = html.find("class=\"pill").expect("status pill");
        assert!(stars < pill, "{html}");
    }

    #[test]
    fn one_rated_project_shows_its_rating_in_the_header() {
        let report = WorkspaceReport::new(
            None,
            "/tmp/ws".to_string(),
            4.0,
            vec![rated(Status::Pass, "solo", 3)],
        );
        let html = render(&report);
        assert!(
            html.contains("<p class=\"rating\">Stars: ★★★☆☆ 3/5 (Hardened)</p>"),
            "{html}"
        );
        assert!(!html.contains("average stars"), "{html}");
    }

    #[test]
    fn dates_round_trip_from_unix_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(11_017), (2000, 3, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }

    #[test]
    fn render_prints_the_generation_date() {
        let report = WorkspaceReport::new(None, "/tmp/ws".to_string(), 4.0, Vec::new());
        let html = render(&report);
        let footer = format!("Generated by lintlint v{} on ", env!("CARGO_PKG_VERSION"));
        assert!(html.contains(&footer), "{html}");
        let date = html.split(&footer).nth(1).unwrap_or_default();
        assert!(date.len() >= 10, "{html}");
        let date = &date[..10];
        assert_eq!(date.as_bytes()[4], b'-', "{date}");
        assert_eq!(date.as_bytes()[7], b'-', "{date}");
    }

    #[test]
    fn render_escapes_findings_and_uses_details() {
        let mut failing = project(Status::Fail, "web<script>");
        failing
            .violations
            .push(Violation::new("hooks", Severity::Error, "Git hook missing"));
        let report = WorkspaceReport::new(None, "/tmp/ws".to_string(), 4.0, vec![failing]);
        let html = render(&report);
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<details class=\"project\" data-status=\"fail\""));
        assert!(html.contains("web&lt;script&gt;"));
        assert!(!html.contains("web<script>"));
        assert!(html.contains("Git hook missing"));
        assert!(html.contains("check(s) executed"));
    }
}
