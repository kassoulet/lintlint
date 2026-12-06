//! Go module and workspace checks: the `go.work` module list and the
//! project's golangci-lint configuration.

use std::fs;
use std::path::Path;

use crate::config::Profile;
use crate::report::{Severity, Violation};

/// Configuration files golangci-lint reads, in its lookup order.
const GOLANGCI_CONFIGS: &[&str] = &[
    ".golangci.yml",
    ".golangci.yaml",
    ".golangci.toml",
    ".golangci.json",
];

/// Whether `root` is a Go module or workspace.
pub fn applies(root: &Path) -> bool {
    root.join("go.mod").is_file() || root.join("go.work").is_file()
}

/// Every `use` directory of `go.work` exists and holds a `go.mod`.
pub fn check_workspace(root: &Path) -> Vec<Violation> {
    let Ok(contents) = fs::read_to_string(root.join("go.work")) else {
        return Vec::new();
    };
    let mut violations = Vec::new();
    for (line, path) in use_directories(&contents) {
        let directory = root.join(&path);
        if !directory.is_dir() {
            violations.push(
                Violation::new(
                    "go_workspace",
                    Severity::Error,
                    format!("go.work uses {path} but the directory does not exist"),
                )
                .with_file_line("go.work", line)
                .with_hint("create the module directory or drop the `use` directive"),
            );
        } else if !directory.join("go.mod").is_file() {
            violations.push(
                Violation::new(
                    "go_workspace",
                    Severity::Error,
                    format!("go.work uses {path} but it has no go.mod"),
                )
                .with_file_line("go.work", line)
                .with_hint("add a go.mod to the directory or drop the `use` directive"),
            );
        }
    }
    violations
}

/// The directories of the `use` directives, with the line they start on.
pub(crate) fn use_directories(contents: &str) -> Vec<(usize, String)> {
    let mut paths = Vec::new();
    let mut block = false;
    for (index, line) in contents.lines().enumerate() {
        let line = line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if block {
            if line == ")" {
                block = false;
                continue;
            }
            for path in line.split_whitespace() {
                paths.push((index + 1, path.to_string()));
            }
            continue;
        }
        if line == "use (" {
            block = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("use ") {
            for path in rest.split_whitespace() {
                paths.push((index + 1, path.to_string()));
            }
        }
    }
    paths
}

/// A project that requires golangci-lint configures it.
pub fn check_config(root: &Path, profile: &Profile) -> Vec<Violation> {
    for name in GOLANGCI_CONFIGS {
        if !root.join(name).is_file() {
            continue;
        }
        return config_problem(root, name).into_iter().collect();
    }
    if !requires_golangci(profile) {
        return Vec::new();
    }
    vec![
        Violation::new(
            "golangci_config",
            Severity::Error,
            "Missing golangci-lint configuration: no .golangci.yml, .golangci.yaml, .golangci.toml or .golangci.json",
        )
        .with_hint("add a `.golangci.yml` listing the linters to run"),
    ]
}

fn requires_golangci(profile: &Profile) -> bool {
    profile
        .checks
        .required_tools
        .iter()
        .any(|tool| tool.eq_ignore_ascii_case("golangci-lint"))
}

fn config_problem(root: &Path, name: &str) -> Option<Violation> {
    let contents = fs::read_to_string(root.join(name)).ok()?;
    match empty_config(&contents, name) {
        Err(()) => Some(
            Violation::new(
                "golangci_config",
                Severity::Error,
                format!("Invalid golangci-lint configuration: {name} does not parse"),
            )
            .with_file(name.to_string()),
        ),
        Ok(true) => Some(
            Violation::new(
                "golangci_config",
                Severity::Warn,
                "golangci-lint configuration is empty",
            )
            .with_file(name.to_string())
            .with_hint("enable the linters to run"),
        ),
        Ok(false) => None,
    }
}

/// Whether a configuration file parses to an empty mapping; `Err` means it
/// does not parse at all.
fn empty_config(contents: &str, name: &str) -> Result<bool, ()> {
    if name.ends_with(".toml") {
        toml::from_str::<toml::Value>(contents)
            .map(|document| document.as_table().is_none_or(|table| table.is_empty()))
            .map_err(|_| ())
    } else if name.ends_with(".json") {
        serde_json::from_str::<serde_json::Value>(contents)
            .map(|value| value.as_object().is_none_or(|object| object.is_empty()))
            .map_err(|_| ())
    } else {
        serde_norway::from_str::<serde_norway::Value>(contents)
            .map(|value| value.as_mapping().is_none_or(|mapping| mapping.is_empty()))
            .map_err(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{check_config, check_workspace, use_directories};
    use crate::config::Profile;

    fn go_profile(required: bool) -> Profile {
        let mut profile = Profile::default();
        if required {
            profile.checks.required_tools = vec!["golangci-lint".to_string()];
        }
        profile
    }

    #[test]
    fn workspace_members_must_exist_and_hold_a_module() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("app")).unwrap();
        fs::write(dir.path().join("app/go.mod"), "module example.com/app\n").unwrap();
        fs::create_dir_all(dir.path().join("plain")).unwrap();
        fs::write(
            dir.path().join("go.work"),
            "go 1.23\n\nuse (\n    ./app\n    ./missing\n    ./plain\n)\n",
        )
        .unwrap();

        let messages: Vec<String> = check_workspace(dir.path())
            .into_iter()
            .map(|violation| violation.message)
            .collect();
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(
            messages
                .iter()
                .any(|message| message.contains("./missing") && message.contains("does not exist")),
            "{messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("./plain") && message.contains("no go.mod")),
            "{messages:?}"
        );
    }

    #[test]
    fn golangci_configuration_is_required_and_validated() {
        let dir = tempfile::tempdir().unwrap();
        let required = go_profile(true);
        let violations = check_config(dir.path(), &required);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0]
                .message
                .contains("Missing golangci-lint configuration")
        );

        fs::write(dir.path().join(".golangci.yml"), "version: \"2\"\n").unwrap();
        assert!(check_config(dir.path(), &required).is_empty());

        fs::write(dir.path().join(".golangci.yml"), "{}\n").unwrap();
        let violations = check_config(dir.path(), &required);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("empty"), "{violations:?}");

        fs::write(dir.path().join(".golangci.yml"), "linters: [\n").unwrap();
        let violations = check_config(dir.path(), &required);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0].message.contains("does not parse"),
            "{violations:?}"
        );

        // Without the tool requirement, a valid configuration is optional.
        fs::write(dir.path().join(".golangci.yml"), "version: \"2\"\n").unwrap();
        assert!(check_config(dir.path(), &go_profile(false)).is_empty());
    }

    #[test]
    fn use_directives_read_single_and_blocked_paths() {
        let contents = "\
go 1.23

use ./app

use (
    ./lib // local library
    ./tools
)
";
        assert_eq!(
            use_directories(contents),
            vec![
                (3, "./app".to_string()),
                (6, "./lib".to_string()),
                (7, "./tools".to_string()),
            ]
        );
    }
}
