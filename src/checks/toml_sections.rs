//! Required section checks inside TOML configuration files.

use std::fs;
use std::path::Path;

use toml::Value;

use crate::report::{Severity, Violation};

/// Verify that every entry of `sections` exists in `file` (relative to `root`).
/// A single entry may list alternatives separated by `|`, e.g. `"workspace | package"`.
pub fn check(root: &Path, file: &str, sections: &[String]) -> Vec<Violation> {
    let path = root.join(file);
    if !path.is_file() {
        return vec![
            Violation::new(
                "toml_sections",
                Severity::Warn,
                "Required config file missing",
            )
            .with_file(file.to_string()),
        ];
    }

    let contents = match fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(err) => {
            return vec![
                Violation::new(
                    "toml_sections",
                    Severity::Error,
                    format!("Cannot read TOML: {err}"),
                )
                .with_file(file.to_string()),
            ];
        }
    };

    let document: Value = match toml::from_str(&contents) {
        Ok(document) => document,
        Err(err) => {
            return vec![
                Violation::new(
                    "toml_sections",
                    Severity::Error,
                    format!("Invalid TOML: {err}"),
                )
                .with_file(file.to_string()),
            ];
        }
    };

    let mut violations = Vec::new();
    for section in sections {
        let alternatives: Vec<&str> = section
            .split('|')
            .map(str::trim)
            .filter(|candidate| !candidate.is_empty())
            .collect();

        let present = alternatives.iter().any(|candidate| {
            let parts: Vec<&str> = candidate
                .split('.')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect();
            !parts.is_empty() && has_path(&document, &parts)
        });

        if !present {
            violations.push(
                Violation::new(
                    "toml_sections",
                    Severity::Error,
                    format!("Missing required section [{section}]"),
                )
                .with_file(file.to_string()),
            );
        }
    }
    violations
}

fn has_path(value: &Value, parts: &[&str]) -> bool {
    let Some((head, rest)) = parts.split_first() else {
        return true;
    };
    match value {
        Value::Table(table) => table
            .get(*head)
            .map(|next| has_path(next, rest))
            .unwrap_or(false),
        // Arrays of tables (e.g. `[[tool.mypy.overrides]]`) keep the path open.
        Value::Array(items) => items.iter().any(|item| has_path(item, parts)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::has_path;

    fn document() -> toml::Value {
        toml::from_str::<toml::Value>(
            r#"
[workspace]
members = []

[tool.ruff]
line-length = 100

[[tool.mypy.overrides]]
module = "x"
"#,
        )
        .unwrap()
    }

    #[test]
    fn nested_tables_and_array_tables() {
        let doc = document();
        assert!(has_path(&doc, &["workspace"]));
        assert!(has_path(&doc, &["tool", "ruff"]));
        assert!(has_path(&doc, &["tool", "mypy", "overrides", "module"]));
        assert!(!has_path(&doc, &["tool", "ty"]));
    }
}
