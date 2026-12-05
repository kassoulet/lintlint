//! Meson and Ninja static checks.
//!
//! `meson.build` is validated structurally (strings and delimiters) rather
//! than executed, and the project declaration is required on line 1. Wrap
//! files are read as INI: a `[wrap-git]` section must pin its revision and
//! no source URL may use unencrypted HTTP.

use std::fs;
use std::path::Path;

use crate::checks::ci_auditor::{ci_sources, runs_command};
use crate::report::{Severity, Violation};

/// Validate the project's `meson.build` when it has one.
pub fn check_build(root: &Path) -> Vec<Violation> {
    let path = root.join("meson.build");
    if !path.is_file() {
        return Vec::new();
    }
    let contents = match fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(err) => {
            return vec![
                Violation::new(
                    "meson_build",
                    Severity::Error,
                    format!("Cannot read meson.build: {err}"),
                )
                .with_file("meson.build".to_string()),
            ];
        }
    };

    let mut violations = Vec::new();
    if let Some((line, message)) = syntax_error(&contents) {
        violations.push(
            Violation::new(
                "meson_build",
                Severity::Error,
                format!("meson.build is not valid Meson DSL: {message}"),
            )
            .with_file_line("meson.build", line),
        );
    }

    let declares_project = contents.lines().next().is_some_and(declares_project);
    if !declares_project {
        violations.push(
            Violation::new(
                "meson_build",
                Severity::Error,
                "meson.build must declare project() on line 1",
            )
            .with_file_line("meson.build", 1)
            .with_hint("start the build file with `project('<name>', '<language>')`"),
        );
    }

    violations
}

/// Validate every `subprojects/*.wrap` file.
pub fn check_wraps(root: &Path) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (file, contents) in wrap_files(root) {
        let sections = match parse_wrap(&contents) {
            Ok(sections) => sections,
            Err((line, message)) => {
                violations.push(
                    Violation::new(
                        "meson_wrap",
                        Severity::Warn,
                        format!("Invalid Meson wrap file {file}: {message}"),
                    )
                    .with_file_line(file.clone(), line),
                );
                continue;
            }
        };

        for section in &sections {
            let name = section.name.as_str();
            if !name.starts_with("wrap-git") && !name.starts_with("wrap-file") {
                violations.push(
                    Violation::new(
                        "meson_wrap",
                        Severity::Info,
                        format!("Meson wrap {file} has an unknown section [{name}]"),
                    )
                    .with_file_line(file.clone(), section.line),
                );
                continue;
            }

            if name.starts_with("wrap-git") && !section.has_pinned_revision() {
                violations.push(
                    Violation::new(
                        "meson_wrap",
                        Severity::Warn,
                        format!("Meson wrap {file} has no pinned revision in [{name}]"),
                    )
                    .with_file_line(file.clone(), section.line)
                    .with_hint("set `revision` to a tag or a commit SHA"),
                );
            }

            for entry in &section.entries {
                let key = entry.key.to_ascii_lowercase();
                if key.ends_with("url") && entry.value.trim().starts_with("http://") {
                    violations.push(
                        Violation::new(
                            "meson_wrap",
                            Severity::Warn,
                            format!(
                                "Meson wrap {file} uses an unencrypted HTTP URL: \"{}\"",
                                entry.value.trim()
                            ),
                        )
                        .with_file_line(file.clone(), entry.line)
                        .with_hint("serve the dependency over HTTPS"),
                    );
                }
            }
        }
    }
    violations
}

/// A Meson project must run Meson or Ninja from its CI.
pub fn check_ninja(root: &Path) -> Vec<Violation> {
    if !root.join("meson.build").is_file() {
        return Vec::new();
    }
    let sources = ci_sources(root);
    if sources.is_empty() {
        return Vec::new();
    }
    // `runs_command` matches whole words per line and ignores comments, so a
    // `# ninja` note in a `run` block does not count as a build step.
    let runs_build = sources.iter().any(|source| {
        source.commands().iter().any(|command| {
            ["meson", "ninja", "samu"]
                .iter()
                .any(|tool| runs_command(command, tool))
        })
    });
    if runs_build {
        return Vec::new();
    }

    let fallback = sources
        .first()
        .map(|source| source.rel.clone())
        .unwrap_or_default();
    vec![
        Violation::new(
            "ninja",
            Severity::Warn,
            "Meson project CI runs neither meson nor ninja",
        )
        .with_file(fallback)
        .with_hint("add `meson setup builddir` and `ninja -C builddir` to CI"),
    ]
}

/// The wrap files under `subprojects/`, sorted by name.
fn wrap_files(root: &Path) -> Vec<(String, String)> {
    let directory = root.join("subprojects");
    let Ok(entries) = fs::read_dir(&directory) else {
        return Vec::new();
    };
    let mut files: Vec<(String, String)> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "wrap")
        })
        .filter_map(|entry| {
            let contents = fs::read_to_string(entry.path()).ok()?;
            Some((
                format!("subprojects/{}", entry.file_name().to_string_lossy()),
                contents,
            ))
        })
        .collect();
    files.sort();
    files
}

/// First structural error in a Meson build file: an unterminated string or a
/// mismatched, unclosed or unexpected delimiter.
fn syntax_error(contents: &str) -> Option<(usize, String)> {
    let chars: Vec<char> = contents.chars().collect();
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut string: Option<(char, usize, bool)> = None;
    let mut escaped = false;
    let mut line = 1usize;
    let mut index = 0usize;

    while index < chars.len() {
        let character = chars[index];
        index += 1;
        if character == '\n' {
            line += 1;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if let Some((delimiter, _, triple)) = string {
            if character == '\\' && !triple {
                escaped = true;
            } else if character == delimiter
                && (!triple
                    || (chars.get(index) == Some(&delimiter)
                        && chars.get(index + 1) == Some(&delimiter)))
            {
                if triple {
                    index += 2;
                }
                string = None;
            }
            continue;
        }

        match character {
            '#' => {
                while index < chars.len() && chars[index] != '\n' {
                    index += 1;
                }
            }
            '\'' | '"' => {
                // A triple quote is three delimiters in a row; two quotes are
                // an empty string.
                let triple = chars.get(index) == Some(&character)
                    && chars.get(index + 1) == Some(&character);
                if triple {
                    index += 2;
                }
                string = Some((character, line, triple));
            }
            '(' | '[' | '{' => stack.push((character, line)),
            ')' | ']' | '}' => {
                let closing = match character {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                match stack.pop() {
                    Some((opening, _)) if opening == closing => {}
                    Some((opening, start)) => {
                        return Some((
                            line,
                            format!(
                                "unexpected {character:?} closes {opening:?} opened on line {start}"
                            ),
                        ));
                    }
                    None => {
                        return Some((line, format!("unexpected {character:?}")));
                    }
                }
            }
            _ => {}
        }
    }

    if let Some((delimiter, start, _)) = string {
        return Some((start, format!("unterminated {delimiter:?} string")));
    }
    if let Some((delimiter, start)) = stack.pop() {
        return Some((start, format!("unclosed {delimiter:?}")));
    }
    None
}

/// Whether a line starts with a `project(...)` call.
fn declares_project(line: &str) -> bool {
    let line = line.trim();
    let Some(rest) = line.strip_prefix("project") else {
        return false;
    };
    rest.trim_start().starts_with('(')
}

struct WrapSection {
    name: String,
    line: usize,
    entries: Vec<WrapEntry>,
}

impl WrapSection {
    fn has_pinned_revision(&self) -> bool {
        self.entries.iter().any(|entry| {
            entry.key.eq_ignore_ascii_case("revision") && !entry.value.trim().is_empty()
        })
    }
}

struct WrapEntry {
    key: String,
    value: String,
    line: usize,
}

fn parse_wrap(contents: &str) -> Result<Vec<WrapSection>, (usize, String)> {
    let mut sections: Vec<WrapSection> = Vec::new();

    for (index, raw) in contents.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(header) = trimmed.strip_prefix('[') {
            let Some(name) = header.strip_suffix(']') else {
                return Err((line, "section header is missing `]`".to_string()));
            };
            if name.trim().is_empty() {
                return Err((line, "section name is empty".to_string()));
            }
            sections.push(WrapSection {
                name: name.trim().to_string(),
                line,
                entries: Vec::new(),
            });
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            return Err((line, "expected `key = value` or a `[section]`".to_string()));
        };
        let Some(section) = sections.last_mut() else {
            return Err((line, "setting appears before any [section]".to_string()));
        };
        section.entries.push(WrapEntry {
            key: key.trim().to_string(),
            value: value.trim().to_string(),
            line,
        });
    }

    Ok(sections)
}

#[cfg(test)]
mod tests {
    use super::{declares_project, parse_wrap, syntax_error};

    #[test]
    fn valid_build_file_has_no_syntax_error() {
        let contents = "project('demo', 'cpp')\nexecutable('demo', 'main.cpp',\n  dependencies: [dependency('zlib')])\n";
        assert_eq!(syntax_error(contents), None);
        assert!(declares_project("project('demo', 'c')"));
        assert!(!declares_project("# generated by meson"));
        assert!(!declares_project("project_name = 'demo'"));
    }

    #[test]
    fn unbalanced_delimiters_and_strings_are_reported() {
        let (line, message) = syntax_error("project('demo', 'c')\nexecutable('demo', ").unwrap();
        assert_eq!(line, 2);
        assert!(message.contains("unclosed '('"), "{message}");

        let (line, message) = syntax_error("project('demo', 'c')\nfoo = 'bar\n").unwrap();
        assert_eq!(line, 2);
        assert!(message.contains("unterminated"), "{message}");

        let (line, message) = syntax_error("project('demo', 'c')\nfoo = (1]\n").unwrap();
        assert_eq!(line, 2);
        assert!(message.contains("unexpected ']'"), "{message}");

        // A comment hides unbalanced delimiters and quote characters.
        assert_eq!(
            syntax_error("project('demo', 'c') # executable('x',\n"),
            None
        );
    }

    #[test]
    fn wrap_files_are_parsed_as_ini() {
        let wrap = "[wrap-git]\nurl = https://example.com/dep.git\nrevision = 0123456789abcdef\n";
        let sections = parse_wrap(wrap).unwrap();
        assert_eq!(sections.len(), 1);
        assert!(sections[0].has_pinned_revision());

        let unpinned = parse_wrap("[wrap-git]\nurl = https://example.com/dep.git\n").unwrap();
        assert!(!unpinned[0].has_pinned_revision());

        assert!(parse_wrap("url = https://example.com\n").is_err());
        assert!(parse_wrap("[wrap-git\n").is_err());
    }
}
