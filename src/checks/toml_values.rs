//! Required scalar values inside TOML configuration files.

use std::fs;
use std::path::Path;

use toml::Value;

use crate::report::{Severity, Violation};

/// Verify that every dotted `key` in `values` exists in `file` and holds the
/// expected string. A value may list alternatives separated by `|`.
pub fn check(
    root: &Path,
    file: &str,
    values: &std::collections::BTreeMap<String, String>,
) -> Vec<Violation> {
    let path = root.join(file);
    if !path.is_file() {
        return vec![
            Violation::new(
                "toml_values",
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
                    "toml_values",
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
                    "toml_values",
                    Severity::Error,
                    format!("Invalid TOML: {err}"),
                )
                .with_file(file.to_string()),
            ];
        }
    };

    let mut violations = Vec::new();
    for (key, expected) in values {
        let parts: Vec<&str> = key
            .split('.')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        if parts.is_empty() {
            continue;
        }

        let actual = lookup(&document, &parts);
        let line = contents
            .lines()
            .position(|line| line.contains(parts.last().copied().unwrap_or_default()))
            .map(|index| index + 1);
        let violation = match actual {
            None => Violation::new(
                "toml_values",
                Severity::Error,
                format!("Missing required value [{key}]"),
            )
            .with_hint(format!("set {key} = \"{expected}\"")),
            Some(Value::String(actual)) => {
                let accepted = expected
                    .split('|')
                    .map(str::trim)
                    .any(|value| value == actual);
                if accepted {
                    continue;
                }
                Violation::new(
                    "toml_values",
                    Severity::Error,
                    format!("Expected {key} = \"{expected}\", found \"{actual}\""),
                )
                .with_hint(format!("set {key} = \"{expected}\""))
            }
            Some(other) => Violation::new(
                "toml_values",
                Severity::Error,
                format!("Expected {key} to be a string, found {}", kind(other)),
            ),
        };
        violations.push(match line {
            Some(line) => violation.with_file_line(file.to_string(), line),
            None => violation.with_file(file.to_string()),
        });
    }

    violations
}

fn lookup<'a>(value: &'a Value, parts: &[&str]) -> Option<&'a Value> {
    let Some((head, rest)) = parts.split_first() else {
        return Some(value);
    };
    match value {
        Value::Table(table) => table.get(*head).and_then(|next| lookup(next, rest)),
        // Arrays of tables keep the dotted path open, e.g.
        // `[[tool.mypy.overrides]]` under `tool.mypy`.
        Value::Array(items) => items.iter().find_map(|item| lookup(item, parts)),
        _ => None,
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::String(_) => "a string",
        Value::Integer(_) => "an integer",
        Value::Float(_) => "a float",
        Value::Boolean(_) => "a boolean",
        Value::Datetime(_) => "a datetime",
        Value::Array(_) => "an array",
        Value::Table(_) => "a table",
    }
}

#[cfg(test)]
mod tests {
    use super::{check, lookup};
    use std::collections::BTreeMap;
    use std::fs;
    use toml::Value;

    #[test]
    fn dotted_paths_reach_nested_tables() {
        let document: Value = toml::from_str(
            r#"
[build-system]
requires = ["meson-python"]
build-backend = "mesonpy"
"#,
        )
        .unwrap();

        assert_eq!(
            lookup(&document, &["build-system", "build-backend"]).and_then(Value::as_str),
            Some("mesonpy")
        );
        assert_eq!(lookup(&document, &["build-system", "missing"]), None);
    }

    #[test]
    fn mismatched_and_missing_values_are_reported() {
        let dir = std::env::temp_dir().join(format!("lintlint-values-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("pyproject.toml"),
            "[build-system]\nbuild-backend = \"setuptools.build_meta\"\n",
        )
        .unwrap();

        let values = BTreeMap::from([
            (
                "build-system.build-backend".to_string(),
                "mesonpy".to_string(),
            ),
            (
                "build-system.requires".to_string(),
                "meson-python".to_string(),
            ),
        ]);
        let violations = check(&dir, "pyproject.toml", &values);
        assert_eq!(violations.len(), 2, "{violations:?}");
        assert!(
            violations.iter().any(|violation| violation
                .message
                .contains("Expected build-system.build-backend")),
            "{violations:?}"
        );
        assert!(
            violations
                .iter()
                .any(|violation| violation.message.contains("Missing required value")),
            "{violations:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
