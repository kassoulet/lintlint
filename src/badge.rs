//! `--badge`: put a shields.io star rating badge into each project README.
//!
//! The badge is a plain static shields.io URL, so a README gains no workflow,
//! service or generated image: the rating is encoded in the link. Markdown,
//! reStructuredText and AsciiDoc each get their own image syntax.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::Result;
use crate::report::{Severity, StarReport, Violation, WorkspaceReport};
use crate::stars::glyph;

/// shields.io's static-badge endpoint. The label, message, colour and logo
/// ride as query parameters, so the stars and spaces need no path escaping.
const ENDPOINT: &str = "https://img.shields.io/static/v1?label=lintlint";

/// A line that already holds a lintlint badge, so a rerun updates it instead
/// of adding a second one.
const MARKER: &str = "img.shields.io/static/v1?label=lintlint";

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The README files a badge can go into, most common first.
const README_FILES: [(&str, Format); 5] = [
    ("README.md", Format::Markdown),
    ("README.markdown", Format::Markdown),
    ("README.rst", Format::Rst),
    ("README.adoc", Format::AsciiDoc),
    ("README.asciidoc", Format::AsciiDoc),
];

/// The README syntax the badge is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Markdown,
    Rst,
    AsciiDoc,
}

/// A badge planned for one project README.
pub struct Planned {
    pub path: PathBuf,
    format: Format,
    lines: Vec<String>,
}

impl Planned {
    /// The badge block, one line per entry.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }
}

/// The badge message: the stars for the achieved level, e.g. `★★★★☆`.
pub(crate) fn message(stars: &StarReport) -> String {
    glyph(stars.achieved)
}

/// Percent-encode a query value, so the stars, slashes and spaces survive the
/// URL intact.
fn encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// The shields.io URL for a rating, in the fixed badge style: orange with the
/// GitHub Actions logo, so every project reads the same at a glance.
fn badge_url(stars: &StarReport) -> String {
    format!(
        "{ENDPOINT}&message={}&color=orange&logo=githubactions",
        encode(&message(stars))
    )
}

impl Format {
    /// The badge markup for this README syntax.
    fn badge(self, stars: &StarReport) -> Vec<String> {
        let url = badge_url(stars);
        match self {
            Self::Markdown => vec![format!("[![lintlint star rating]({url})]({REPOSITORY})")],
            Self::Rst => vec![
                format!(".. image:: {url}"),
                format!("   :target: {REPOSITORY}"),
                "   :alt: lintlint star rating".to_string(),
            ],
            Self::AsciiDoc => vec![format!(
                "image:{url}[lintlint star rating,link={REPOSITORY}]"
            )],
        }
    }

    /// How many lines an existing badge occupies starting at `index`.
    fn badge_len(self, lines: &[String], index: usize) -> usize {
        match self {
            // An reStructuredText image carries its target and alt text on
            // indented option lines, and replacing only the first would leave
            // the old ones behind.
            Self::Rst => {
                1 + lines[index + 1..]
                    .iter()
                    .take_while(|line| is_rst_option(line))
                    .count()
            }
            _ => 1,
        }
    }

    /// Whether a line starts a badge image.
    fn is_badge_line(self, line: &str) -> bool {
        let trimmed = line.trim_start();
        match self {
            Self::Markdown => trimmed.starts_with("[![") || trimmed.starts_with("!["),
            Self::Rst => trimmed.starts_with(".. image::"),
            Self::AsciiDoc => trimmed.starts_with("image:"),
        }
    }

    /// Where the badge block already at the top of the page, or under its
    /// title, starts. `None` when the page has no badges, so a first lintlint
    /// badge opens the document.
    fn badge_index(self, lines: &[String]) -> Option<usize> {
        let top = lines.iter().position(|line| !line.trim().is_empty());
        if let Some(index) = top {
            if self.is_badge_line(&lines[index]) {
                return Some(index);
            }
        }
        let below_title = lines
            .iter()
            .enumerate()
            .skip(self.title_end(lines))
            .find(|(_, line)| !line.trim().is_empty());
        if let Some((index, _)) = below_title {
            if self.is_badge_line(&lines[index]) {
                return Some(index);
            }
        }
        None
    }

    /// The index just past the badge block starting at `start`, so a badge
    /// added to the list follows the badges already there.
    fn badge_end(self, lines: &[String], start: usize) -> usize {
        let mut index = start;
        while index < lines.len() && self.is_badge_line(&lines[index]) {
            index += 1;
            if self == Self::Rst {
                while index < lines.len() && is_rst_option(&lines[index]) {
                    index += 1;
                }
            }
        }
        index
    }

    /// The index just past the document title, where a badge belongs.
    fn title_end(self, lines: &[String]) -> usize {
        match self {
            Self::Markdown => lines
                .iter()
                .position(|line| line.starts_with("# "))
                .map(|index| index + 1)
                .unwrap_or(0),
            Self::Rst => rst_title_end(lines),
            Self::AsciiDoc => asciidoc_title_end(lines),
        }
    }
}

fn is_rst_option(line: &str) -> bool {
    line.starts_with([' ', '\t']) && line.trim_start().starts_with(':')
}

/// A reStructuredText title is a line underlined with a punctuation run of at
/// least its own length; an overline repeats the run above it.
fn rst_title_end(lines: &[String]) -> usize {
    for (index, line) in lines.iter().enumerate().skip(1) {
        if is_rst_underline(line) && !lines[index - 1].trim().is_empty() {
            return index + 1;
        }
    }
    0
}

fn is_rst_underline(line: &str) -> bool {
    let trimmed = line.trim_end();
    let mut characters = trimmed.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    matches!(
        first,
        '=' | '-' | '~' | '^' | '"' | '\'' | '`' | '#' | '*' | '+'
    ) && trimmed.len() >= 3
        && characters.all(|character| character == first)
}

/// An AsciiDoc document title starts with `= `; its attribute entries belong
/// to the same header block and keep the badge below them.
fn asciidoc_title_end(lines: &[String]) -> usize {
    let Some(title) = lines.iter().position(|line| line.starts_with("= ")) else {
        return 0;
    };
    let attributes = lines[title + 1..]
        .iter()
        .take_while(|line| is_asciidoc_attribute(line))
        .count();
    title + 1 + attributes
}

fn is_asciidoc_attribute(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with(':') && trimmed.len() > 1 && trimmed[1..].contains(':')
}

/// Put the badge into `readme`: at the top of the page, after the badges
/// already there, or in its existing lintlint badge's place. A rerun refreshes
/// the rating instead of stacking badges.
fn insert(readme: &str, badge: &[String], format: Format) -> String {
    let newline = if readme.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let trailing = readme.ends_with('\n');
    let body = readme.trim_end_matches(['\r', '\n']);
    let mut lines: Vec<String> = if body.is_empty() {
        Vec::new()
    } else {
        body.split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
            .collect()
    };

    if let Some(index) = lines.iter().position(|line| line.contains(MARKER)) {
        let end = index + format.badge_len(&lines, index);
        lines.splice(index..end, badge.iter().cloned());
        return finish(lines, newline, trailing);
    }

    let mut out: Vec<String> = Vec::with_capacity(lines.len() + badge.len() + 2);
    match format.badge_index(&lines) {
        Some(start) => {
            let end = format.badge_end(&lines, start);
            out.extend(lines[..end].iter().cloned());
            out.extend(badge.iter().cloned());
            out.extend(lines[end..].iter().cloned());
        }
        None => {
            out.extend(badge.iter().cloned());
            if !lines.is_empty() {
                out.push(String::new());
            }
            out.extend(lines);
        }
    }
    finish(out, newline, trailing)
}

fn finish(lines: Vec<String>, newline: &str, trailing: bool) -> String {
    let mut out = lines.join(newline);
    if trailing {
        out.push_str(newline);
    }
    out
}

/// The README a badge belongs in: the first recognised flavour that exists.
fn readme(root: &Path) -> Option<(PathBuf, Format)> {
    README_FILES.iter().find_map(|(name, format)| {
        let path = root.join(name);
        path.is_file().then_some((path, *format))
    })
}

/// The badge to write into each rated project, choosing the first README that
/// exists. A project without a README, or without a rating, is left alone.
pub fn plan(report: &WorkspaceReport) -> Vec<Planned> {
    let mut planned = Vec::new();
    for project in &report.projects {
        let Some(stars) = &project.stars else {
            continue;
        };
        if let Some((path, format)) = readme(Path::new(&project.root)) {
            planned.push(Planned {
                path,
                format,
                lines: format.badge(stars),
            });
        }
    }
    planned
}

/// What an existing README badge advertises: its star row and its link.
struct Claim {
    stars: String,
    target: Option<String>,
}

/// The first lintlint badge in a README, read back from its markup.
fn claim(readme: &str, format: Format) -> Option<Claim> {
    let lines: Vec<&str> = readme.lines().collect();
    let index = lines.iter().position(|line| line.contains(MARKER))?;
    let line = lines[index];
    let start = line.find("message=")? + "message=".len();
    let stars = decode(
        line[start..]
            .split(['&', ')', ']'])
            .next()
            .unwrap_or_default(),
    );
    let target = match format {
        // `[![alt](image)](target)`; the outer link comes last.
        Format::Markdown => {
            let start = line.rfind("](")? + 2;
            Some(line[start..].split(')').next()?.to_string())
        }
        // The target is an indented option line under the image directive.
        Format::Rst => lines[index + 1..]
            .iter()
            .take_while(|line| is_rst_option(line))
            .find_map(|line| {
                line.trim_start()
                    .strip_prefix(":target:")
                    .map(|target| target.trim().to_string())
            }),
        // `image:url[alt,link=target]`.
        Format::AsciiDoc => {
            let start = line.find("link=")? + "link=".len();
            Some(line[start..].split(']').next()?.to_string())
        }
    };
    Some(Claim { stars, target })
}

/// Why an existing badge no longer matches the current rating and repository,
/// or `None` when it does.
fn stale_reason(contents: &str, format: Format, stars: &StarReport) -> Option<String> {
    let claim = claim(contents, format)?;
    let expected = message(stars);
    let mut reasons = Vec::new();
    if claim.stars != expected {
        reasons.push(format!(
            "shows {} but the project rates {expected}",
            claim.stars
        ));
    }
    if claim.target.as_deref() != Some(REPOSITORY) {
        reasons.push(match claim.target.as_deref() {
            Some(target) => format!("links to {target} instead of {REPOSITORY}"),
            None => format!("has no link to {REPOSITORY}"),
        });
    }
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

/// Percent-decode a query value, the inverse of `encode`.
fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                decoded.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The refreshed README for a stale badge, for `--fix` to write. `None`
/// when the README carries no lintlint badge, since adding one stays opt-in
/// through `--badge`.
pub(crate) fn refresh(root: &Path, stars: &StarReport) -> Option<(PathBuf, String)> {
    let (path, format) = readme(root)?;
    let contents = fs::read_to_string(&path).ok()?;
    if !contents.lines().any(|line| line.contains(MARKER)) {
        return None;
    }
    let updated = insert(&contents, &format.badge(stars), format);
    (updated != contents).then_some((path, updated))
}

/// Report a README badge that advertises a rating the project no longer
/// holds. A README without a lintlint badge is left to `--badge`, which is
/// opt-in.
pub(crate) fn stale(root: &Path, stars: &StarReport) -> Vec<Violation> {
    let Some((path, format)) = readme(root) else {
        return Vec::new();
    };
    let Ok(contents) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Some(reason) = stale_reason(&contents, format, stars) else {
        return Vec::new();
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    vec![
        Violation::new(
            "readme_badge",
            Severity::Warn,
            format!("{name} badge {reason}"),
        )
        .with_file(name)
        .with_hint("run `lintlint scan . --badge` to refresh the badge"),
    ]
}

/// Write the planned badges, returning how many files changed.
pub fn apply(planned: &[Planned]) -> Result<usize> {
    let mut written = 0;
    for target in planned {
        let readme = fs::read_to_string(&target.path)?;
        let updated = insert(&readme, &target.lines, target.format);
        if updated != readme {
            fs::write(&target.path, updated)?;
            written += 1;
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::{Format, badge_url, insert, stale_reason};
    use crate::report::StarReport;
    use crate::stars::tier_name;

    fn stars(achieved: u8) -> StarReport {
        StarReport {
            achieved,
            target: 5,
            name: tier_name(achieved).to_string(),
            target_name: "Sealed".to_string(),
            blockers: Vec::new(),
        }
    }

    fn markdown(stars: &StarReport) -> String {
        Format::Markdown.badge(stars).join("\n")
    }

    fn line(text: &str) -> Vec<String> {
        vec![text.to_string()]
    }

    #[test]
    fn badge_url_encodes_the_stars() {
        assert_eq!(
            badge_url(&stars(4)),
            "https://img.shields.io/static/v1?label=lintlint&message=%E2%98%85%E2%98%85%E2%98%85%E2%98%85%E2%98%86&color=orange&logo=githubactions"
        );
        assert_eq!(
            badge_url(&stars(0)),
            "https://img.shields.io/static/v1?label=lintlint&message=%E2%98%86%E2%98%86%E2%98%86%E2%98%86%E2%98%86&color=orange&logo=githubactions"
        );
    }

    #[test]
    fn badge_is_a_markdown_image_linking_to_the_project() {
        let badge = markdown(&stars(1));
        assert!(badge.starts_with("[![lintlint star rating](https://img.shields.io/"));
        assert!(badge.ends_with("](https://github.com/kassoulet/lintlint)"));
    }

    #[test]
    fn a_current_badge_has_no_stale_reason() {
        let readme = format!("# alpha\n\n{}\n", markdown(&stars(3)));
        assert_eq!(stale_reason(&readme, Format::Markdown, &stars(3)), None);
        assert_eq!(
            stale_reason("# alpha\n\nNo badge yet.\n", Format::Markdown, &stars(3)),
            None
        );
    }

    #[test]
    fn stale_reason_names_the_old_repository_link() {
        let readme = format!("# alpha\n\n{}\n", markdown(&stars(3))).replace(
            "https://github.com/kassoulet/lintlint",
            "https://github.com/lintlint/lintlint",
        );
        let reason = stale_reason(&readme, Format::Markdown, &stars(3)).unwrap();
        assert_eq!(
            reason,
            "links to https://github.com/lintlint/lintlint instead of https://github.com/kassoulet/lintlint"
        );
    }

    #[test]
    fn stale_reason_names_the_stars_and_the_link_together() {
        let readme = format!("# alpha\n\n{}\n", markdown(&stars(1)));
        let reason = stale_reason(&readme, Format::Markdown, &stars(3)).unwrap();
        assert!(
            reason.contains("shows ★☆☆☆☆ but the project rates ★★★☆☆"),
            "{reason}"
        );
    }

    #[test]
    fn insert_puts_the_first_badge_above_the_title() {
        assert_eq!(
            insert(
                "# alpha\n\nReaches the second star level.\n",
                &line("BADGE"),
                Format::Markdown
            ),
            "BADGE\n\n# alpha\n\nReaches the second star level.\n"
        );
        // A README with no title also gets the badge at the top.
        assert_eq!(
            insert("Just some text.\n", &line("BADGE"), Format::Markdown),
            "BADGE\n\nJust some text.\n"
        );
    }

    #[test]
    fn insert_appends_to_the_badges_already_on_the_page() {
        let badge = line("BADGE");
        let other = "[![Build](https://ci.example/badge.svg)](https://ci.example)";
        // Badges below the title keep their place and gain a follower.
        assert_eq!(
            insert(
                &format!("# alpha\n\n{other}\n\nBody\n"),
                &badge,
                Format::Markdown
            ),
            format!("# alpha\n\n{other}\nBADGE\n\nBody\n")
        );
        // A badge block above the title gains the lintlint badge last too.
        assert_eq!(
            insert(
                &format!("{other}\n\n# alpha\n\nBody\n"),
                &badge,
                Format::Markdown
            ),
            format!("{other}\nBADGE\n\n# alpha\n\nBody\n")
        );
        // An reStructuredText badge carries option lines that end with it.
        let rst = insert(
            "alpha\n=====\n\n.. image:: https://ci.example/badge.svg\n   :target: https://ci.example\n\nBody.\n",
            &Format::Rst.badge(&stars(2)),
            Format::Rst,
        );
        assert!(
            rst.contains(
                "   :target: https://ci.example\n.. image:: https://img.shields.io/static/v1?label=lintlint"
            ),
            "{rst}"
        );
    }

    #[test]
    fn insert_replaces_an_existing_badge_in_place() {
        let first = insert(
            "# alpha\n\nBody\n",
            &line(&markdown(&stars(1))),
            Format::Markdown,
        );
        let second = insert(&first, &line(&markdown(&stars(2))), Format::Markdown);
        assert_eq!(second.matches("lintlint star rating").count(), 1);
        assert!(
            second.contains("message=%E2%98%85%E2%98%85%E2%98%86%E2%98%86%E2%98%86&"),
            "{second}"
        );
        assert!(second.starts_with("[![lintlint star rating]"));
    }

    #[test]
    fn insert_keeps_windows_line_endings() {
        assert_eq!(
            insert("# alpha\r\n\r\nBody\r\n", &line("BADGE"), Format::Markdown),
            "BADGE\r\n\r\n# alpha\r\n\r\nBody\r\n"
        );
    }

    #[test]
    fn rst_badge_follows_the_title_and_replaces_its_whole_directive() {
        let first = insert(
            "alpha\n=====\n\nBody.\n",
            &Format::Rst.badge(&stars(2)),
            Format::Rst,
        );
        assert!(
            first.starts_with(".. image:: https://img.shields.io/static/v1?label=lintlint"),
            "{first}"
        );
        assert!(
            first.contains(
                "\n   :target: https://github.com/kassoulet/lintlint\n   :alt: lintlint star rating\n\nalpha\n=====\n"
            ),
            "{first}"
        );

        let second = insert(&first, &Format::Rst.badge(&stars(3)), Format::Rst);
        assert_eq!(second.matches(".. image::").count(), 1, "{second}");
        assert_eq!(second.matches(":target:").count(), 1, "{second}");
        assert!(
            second.contains("message=%E2%98%85%E2%98%85%E2%98%85%E2%98%86%E2%98%86&"),
            "{second}"
        );
    }

    #[test]
    fn rst_badge_goes_after_an_overlined_title() {
        let badge = Format::Rst.badge(&stars(1));
        let readme = insert("=====\nTitle\n=====\n\nBody.\n", &badge, Format::Rst);
        assert!(
            readme.starts_with(".. image:: https://img.shields.io/"),
            "{readme}"
        );
        assert!(readme.contains("\n\n=====\nTitle\n=====\n"), "{readme}");
    }

    #[test]
    fn asciidoc_badge_follows_the_title_and_its_attributes() {
        let first = insert(
            "= beta\n:toc:\n\nBody.\n",
            &Format::AsciiDoc.badge(&stars(1)),
            Format::AsciiDoc,
        );
        assert!(
            first.starts_with("image:https://img.shields.io/static/v1?label=lintlint"),
            "{first}"
        );
        assert!(
            first.contains("[lintlint star rating,link=https://github.com/kassoulet/lintlint]\n\n= beta\n:toc:\n"),
            "{first}"
        );

        let second = insert(&first, &Format::AsciiDoc.badge(&stars(2)), Format::AsciiDoc);
        assert_eq!(
            second.matches("image:https://img.shields.io").count(),
            1,
            "{second}"
        );
        assert!(
            second.contains("message=%E2%98%85%E2%98%85%E2%98%86%E2%98%86%E2%98%86&"),
            "{second}"
        );
    }
}
