//! `--badge`: put a shields.io star rating badge into each project README.
//!
//! The badge is a plain static shields.io URL, so a README gains no workflow,
//! service or generated image: the rating is encoded in the link.

use std::fs;
use std::path::Path;

use crate::config::Result;
use crate::report::{StarReport, WorkspaceReport};
use crate::stars::{glyph, tier_name};

/// shields.io's static-badge endpoint. The label, message and colour ride as
/// query parameters, so the stars and spaces need no path escaping.
const ENDPOINT: &str = "https://img.shields.io/static/v1?label=lintlint";

/// A line that already holds a lintlint badge, so a rerun updates it instead
/// of adding a second one.
const MARKER: &str = "img.shields.io/static/v1?label=lintlint";

/// The shields colour that matches the achieved tier.
fn color(achieved: u8) -> &'static str {
    match achieved {
        5 => "brightgreen",
        4 => "green",
        3 => "yellow",
        2 => "orange",
        _ => "red",
    }
}

/// The badge message, e.g. `★★★★☆ 4/5 Audited`.
fn message(stars: &StarReport) -> String {
    let achieved = stars.achieved.min(5);
    if achieved == 0 {
        format!("{} 0/5", glyph(0))
    } else {
        format!("{} {achieved}/5 {}", glyph(achieved), tier_name(achieved))
    }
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

/// The shields.io URL for a rating.
pub fn badge_url(stars: &StarReport) -> String {
    format!(
        "{ENDPOINT}&message={}&color={}",
        encode(&message(stars)),
        color(stars.achieved.min(5))
    )
}

/// The badge as a Markdown image linking to the project, ready for a README.
pub fn markdown(stars: &StarReport) -> String {
    format!(
        "[![lintlint star rating]({})]({})",
        badge_url(stars),
        env!("CARGO_PKG_REPOSITORY")
    )
}

/// Put `badge` into `readme`, after its first H1 when it has one and at the
/// top otherwise. An existing lintlint badge is replaced in place, so a rerun
/// refreshes the rating instead of stacking badges.
pub fn insert(readme: &str, badge: &str) -> String {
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

    if let Some(line) = lines.iter_mut().find(|line| line.contains(MARKER)) {
        *line = badge.to_string();
        return finish(lines, newline, trailing);
    }

    // The first level-one heading is the title a badge belongs under; a
    // README without one gets the badge first.
    let content = lines
        .iter()
        .position(|line| line.starts_with("# "))
        .map(|index| index + 1)
        .unwrap_or(0);
    let rest: Vec<String> = lines
        .drain(content..)
        .skip_while(|line| line.is_empty())
        .collect();
    let mut out: Vec<String> = lines;
    if !out.is_empty() {
        out.push(String::new());
    }
    out.push(badge.to_string());
    if !rest.is_empty() {
        out.push(String::new());
        out.extend(rest);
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

/// Write a badge into every rated project's `README.md`, returning how many
/// files changed.
pub fn write(report: &WorkspaceReport) -> Result<usize> {
    let mut written = 0;
    for project in &report.projects {
        let Some(stars) = &project.stars else {
            continue;
        };
        let path = Path::new(&project.root).join("README.md");
        if !path.is_file() {
            continue;
        }
        let readme = fs::read_to_string(&path)?;
        let updated = insert(&readme, &markdown(stars));
        if updated != readme {
            fs::write(&path, updated)?;
            written += 1;
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::{badge_url, insert, markdown};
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

    #[test]
    fn badge_url_encodes_the_stars_and_tier() {
        assert_eq!(
            badge_url(&stars(4)),
            "https://img.shields.io/static/v1?label=lintlint&message=%E2%98%85%E2%98%85%E2%98%85%E2%98%85%E2%98%86%204%2F5%20Audited&color=green"
        );
        assert_eq!(
            badge_url(&stars(0)),
            "https://img.shields.io/static/v1?label=lintlint&message=%E2%98%86%E2%98%86%E2%98%86%E2%98%86%E2%98%86%200%2F5&color=red"
        );
    }

    #[test]
    fn badge_is_a_markdown_image_linking_to_the_project() {
        let badge = markdown(&stars(1));
        assert!(badge.starts_with("[![lintlint star rating](https://img.shields.io/"));
        assert!(badge.ends_with("](https://github.com/lintlint/lintlint)"));
    }

    #[test]
    fn insert_puts_the_badge_after_the_first_heading() {
        assert_eq!(
            insert("# alpha\n\nReaches the second star level.\n", "BADGE"),
            "# alpha\n\nBADGE\n\nReaches the second star level.\n"
        );
        // A README with no title still gets the badge, at the top.
        assert_eq!(
            insert("Just some text.\n", "BADGE"),
            "BADGE\n\nJust some text.\n"
        );
    }

    #[test]
    fn insert_replaces_an_existing_badge_in_place() {
        let first = insert("# alpha\n\nBody\n", &markdown(&stars(1)));
        let second = insert(&first, &markdown(&stars(2)));
        assert_eq!(second.matches("lintlint star rating").count(), 1);
        assert!(second.contains("2%2F5%20Wired"), "{second}");
        assert!(second.starts_with("# alpha\n\n[![lintlint star rating]"));
    }

    #[test]
    fn insert_keeps_windows_line_endings() {
        assert_eq!(
            insert("# alpha\r\n\r\nBody\r\n", "BADGE"),
            "# alpha\r\n\r\nBADGE\r\n\r\nBody\r\n"
        );
    }
}
