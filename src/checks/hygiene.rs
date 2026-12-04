//! Repository hygiene: ignore entries and stray temporary files.

use std::fs;
use std::path::Path;

use ignore::WalkBuilder;

use crate::config::Settings;
use crate::report::{Severity, Violation};
use crate::scanner::ignore_set;

const STRAY_NAMES: &[&str] = &[".DS_Store", "Thumbs.db", ".directory"];
const STRAY_SUFFIXES: &[&str] = &[".pyc", ".pyo", ".orig", ".rej", ".swp", ".swo", ".tmp"];
const MAX_STRAYS: usize = 20;

pub fn check(root: &Path, settings: &Settings) -> Vec<Violation> {
    let mut violations = Vec::new();

    let mut expected: Vec<(&str, &str)> = Vec::new();
    if root.join("pyproject.toml").is_file() {
        expected.push((".venv", "python virtualenv"));
        expected.push(("__pycache__", "python bytecode cache"));
        expected.push(("*.pyc", "compiled python modules"));
    }
    if root.join("Cargo.toml").is_file() {
        expected.push(("target", "rust build output"));
    }
    if root.join("package.json").is_file() {
        expected.push(("node_modules", "node dependencies"));
    }

    match fs::read_to_string(root.join(".gitignore")) {
        Ok(contents) => {
            let entries: Vec<&str> = contents
                .lines()
                .map(|line| line.trim().trim_end_matches('/'))
                .filter(|line| !line.is_empty())
                .collect();
            for (entry, reason) in expected {
                if !entries.iter().any(|line| *line == entry) {
                    violations.push(Violation::new(
                        "hygiene",
                        Severity::Warn,
                        format!(".gitignore is missing entry \"{entry}\" ({reason})"),
                    ));
                }
            }
        }
        Err(_) => {
            violations.push(Violation::new(
                "hygiene",
                Severity::Warn,
                ".gitignore is missing (build artefacts and caches should be ignored)",
            ));
        }
    }

    let strays = find_strays(root, settings);
    if let Some(first) = strays.first() {
        violations.push(Violation::new(
            "hygiene",
            Severity::Info,
            format!(
                "{} stray temporary file(s) found (first: {first})",
                strays.len()
            ),
        ));
    }

    violations
}

fn find_strays(root: &Path, settings: &Settings) -> Vec<String> {
    let ignores = ignore_set(settings);
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .parents(false)
        .ignore(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .max_depth(Some(4));

    let walker = builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        match entry.file_name().to_str() {
            Some(name) => !ignores.contains(name),
            None => true,
        }
    });

    let mut strays = Vec::new();
    for entry in walker.build().flatten() {
        if entry.depth() == 0
            || !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
        {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let stray = STRAY_NAMES.contains(&name.as_str())
            || STRAY_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
            || name.ends_with('~');
        if !stray {
            continue;
        }
        let display = entry
            .path()
            .strip_prefix(root)
            .unwrap_or(entry.path())
            .display()
            .to_string();
        strays.push(display);
        if strays.len() >= MAX_STRAYS {
            break;
        }
    }
    strays
}
