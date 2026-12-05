//! Python packaging and CI install checks.
//!
//! `python_build_backend` verifies the PEP 517 build backend declared in
//! `pyproject.toml` and flags legacy `setup.py` packaging.
//! `python_install_step` flags CI that still runs `python setup.py install`
//! instead of an isolated build or install command.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use toml::Value;

use crate::checks::ci_auditor::ci_sources;
use crate::checks::token_scanner::is_comment_line;
use crate::report::{Severity, Violation};

/// PEP 517 backends that are considered modern.
const MODERN_BACKENDS: &[&str] = &[
    "mesonpy",
    "hatchling.build",
    "flit_core.buildapi",
    "maturin",
    "setuptools.build_meta",
];

/// Minimum setuptools version that implements PEP 517 properly.
const MINIMUM_SETUPTOOLS: (u64, u64) = (61, 0);

pub fn check_build_backend(root: &Path) -> Vec<Violation> {
    let pyproject = root.join("pyproject.toml");
    if !pyproject.is_file() {
        return Vec::new();
    }
    let Ok(contents) = fs::read_to_string(&pyproject) else {
        return Vec::new();
    };
    let Ok(document) = toml::from_str::<Value>(&contents) else {
        // Another check reports invalid TOML; do not duplicate it here.
        return Vec::new();
    };

    let mut violations = Vec::new();
    let setup_py = root.join("setup.py").is_file();
    let meson = root.join("meson.build").is_file();

    if setup_py {
        violations.push(
            Violation::new(
                "python_build_backend",
                Severity::Error,
                "Legacy setup.py packaging is used",
            )
            .with_file("setup.py".to_string())
            .with_hint("move packaging into pyproject.toml with a modern [build-system] backend"),
        );
    }

    let Some(Value::Table(build)) = document.get("build-system") else {
        if meson {
            violations.push(
                Violation::new(
                    "python_build_backend",
                    Severity::Error,
                    "pyproject.toml declares no [build-system] mesonpy backend",
                )
                .with_file("pyproject.toml".to_string())
                .with_hint("add `[build-system]` with `requires = [\"meson-python\"]` and `build-backend = \"mesonpy\"`"),
            );
        }
        return violations;
    };

    let Some(backend) = build.get("build-backend").and_then(Value::as_str) else {
        violations.push(
            Violation::new(
                "python_build_backend",
                Severity::Error,
                "[build-system] declares no build-backend",
            )
            .with_file("pyproject.toml".to_string())
            .with_hint(
                "declare a PEP 517 build backend such as \"mesonpy\" or \"hatchling.build\"",
            ),
        );
        return violations;
    };

    if backend == "setuptools.build_meta:__legacy__" {
        violations.push(
            Violation::new(
                "python_build_backend",
                Severity::Error,
                format!("Legacy setuptools build backend: \"{backend}\""),
            )
            .with_file("pyproject.toml".to_string())
            .with_hint("use \"setuptools.build_meta\" with `setuptools>=61.0`"),
        );
        return violations;
    }

    if !MODERN_BACKENDS.contains(&backend) {
        violations.push(
            Violation::new(
                "python_build_backend",
                Severity::Warn,
                format!("Unrecognized PEP 517 build backend: \"{backend}\""),
            )
            .with_file("pyproject.toml".to_string())
            .with_hint("use mesonpy, hatchling.build, flit_core.buildapi, maturin or setuptools.build_meta"),
        );
        return violations;
    }

    if backend == "setuptools.build_meta" {
        let requires: Vec<String> = build
            .get("requires")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if !supports_pep517(&requires) {
            violations.push(
                Violation::new(
                    "python_build_backend",
                    Severity::Warn,
                    "setuptools build backend does not require setuptools>=61.0, so the legacy backend runs",
                )
                .with_file("pyproject.toml".to_string())
                .with_hint("require `setuptools>=61.0` in [build-system].requires"),
            );
        }
    }

    violations
}

/// Flag CI that installs with `setup.py` instead of an isolated build.
pub fn check_install_step(root: &Path) -> Vec<Violation> {
    if !root.join("pyproject.toml").is_file() && !root.join("setup.py").is_file() {
        return Vec::new();
    }

    let sources = ci_sources(root);
    let mut violations = Vec::new();
    let mut reported: BTreeSet<(String, String)> = BTreeSet::new();

    for source in &sources {
        for command in source.commands() {
            // A commented-out command is not a step CI runs.
            let lowered: String = command
                .lines()
                .filter(|line| !is_comment_line(line))
                .collect::<Vec<_>>()
                .join("\n")
                .to_ascii_lowercase();
            let Some(pattern) = ["setup.py install", "setup.py develop"]
                .iter()
                .find(|pattern| lowered.contains(**pattern))
            else {
                continue;
            };
            if !reported.insert((source.rel.clone(), command.clone())) {
                continue;
            }
            let line = source
                .raw
                .lines()
                .position(|line| line.contains(command.trim()))
                .map(|index| index + 1);
            let violation = Violation::new(
                "python_install_step",
                Severity::Error,
                format!("CI runs legacy `{pattern}`: \"{}\"", command.trim()),
            )
            .with_hint("use \"uv pip install .\" or \"python -m build\" in CI");
            violations.push(match line {
                Some(line) => violation.with_file_line(source.rel.clone(), line),
                None => violation.with_file(source.rel.clone()),
            });
        }
    }

    violations
}

/// Whether `[build-system].requires` pins setuptools to PEP 517 support.
fn supports_pep517(requires: &[String]) -> bool {
    let Some(requirement) = requires
        .iter()
        .find(|requirement| requirement_name(requirement).eq_ignore_ascii_case("setuptools"))
    else {
        return false;
    };
    lower_bound(requirement).is_some_and(|version| version >= MINIMUM_SETUPTOOLS)
}

fn requirement_name(requirement: &str) -> &str {
    requirement
        .split(['<', '>', '=', '!', '~', '^', '[', ';', '('])
        .next()
        .unwrap_or(requirement)
        .trim()
}

/// Lowest version accepted by a `>=` or `==` specifier, major and minor only.
fn lower_bound(requirement: &str) -> Option<(u64, u64)> {
    let spec = requirement
        .split(['<', '>', '=', '!', '~', '^', '[', ';', '(', ' '])
        .collect::<Vec<&str>>();
    let version = spec
        .into_iter()
        .find(|part| !part.is_empty() && part.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().unwrap_or(0);
    Some((major, minor))
}

#[cfg(test)]
mod tests {
    use super::{check_install_step, lower_bound, requirement_name, supports_pep517};
    use std::fs;

    #[test]
    fn commented_install_steps_are_not_findings() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("pyproject.toml"), "").unwrap();
        let workflow = dir.path().join(".github/workflows/ci.yml");
        fs::create_dir_all(workflow.parent().unwrap()).unwrap();
        fs::write(
            &workflow,
            "on:\n  push:\n\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          # python setup.py install\n          uv pip install .\n",
        )
        .unwrap();

        let violations = check_install_step(dir.path());
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[test]
    fn setuptools_below_61_is_legacy() {
        assert!(supports_pep517(&["setuptools>=61.0".to_string()]));
        assert!(supports_pep517(&["setuptools >= 62.3".to_string()]));
        assert!(!supports_pep517(&["setuptools>=60".to_string()]));
        assert!(!supports_pep517(&["setuptools".to_string()]));
        assert!(!supports_pep517(&["wheel".to_string()]));
    }

    #[test]
    fn requirement_names_and_bounds_are_parsed() {
        assert_eq!(requirement_name("setuptools>=61.0"), "setuptools");
        assert_eq!(requirement_name("meson-python"), "meson-python");
        assert_eq!(lower_bound("setuptools>=61.0"), Some((61, 0)));
        assert_eq!(lower_bound("setuptools>=61"), Some((61, 0)));
        assert_eq!(lower_bound("setuptools"), None);
    }
}
