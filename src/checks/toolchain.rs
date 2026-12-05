//! Toolchain consistency between repository pins, manifests and CI setup versions.
//!
//! Compares the versions a project declares (`.python-version`, `rust-toolchain`,
//! `Cargo.toml` `rust-version`, `pyproject.toml` `requires-python`,
//! `package.json` `engines.node`) with the versions installed by its CI
//! workflows. Only concrete versions are compared: channels such as `stable`,
//! `nightly` or expression values such as `${{ matrix.toolchain }}` are skipped.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_norway::Value;

use crate::checks::ci_auditor::{get, load_workflows};
use crate::report::{Severity, Violation};

type Version = (u64, u64, u64);

/// A concrete version declared somewhere in the project.
struct Pin {
    file: String,
    line: Option<usize>,
    raw: String,
    version: Version,
}

/// A version floor declared by a manifest.
struct Requirement {
    file: String,
    raw: String,
    minimum: Version,
}

pub fn check(root: &Path) -> Vec<Violation> {
    let mut violations = Vec::new();
    violations.extend(check_rust(root));
    violations.extend(check_python(root));
    violations.extend(check_node(root));
    dedup(violations)
}

fn check_rust(root: &Path) -> Vec<Violation> {
    let msrv = cargo_rust_version(root);
    let local = rust_toolchain_pin(root);
    let ci = ci_pins(
        root,
        &["dtolnay/rust-toolchain", "actions-rs/toolchain"],
        &["toolchain"],
        &["toolchain", "rust"],
    );
    let mut violations = Vec::new();

    for pin in &ci {
        if let Some(msrv) = &msrv {
            if pin.version < msrv.version {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Error,
                        format!(
                            "CI installs Rust {} but Cargo.toml requires rust-version {}",
                            pin.raw, msrv.raw
                        ),
                    ),
                    pin,
                ));
                continue;
            }
        }
        if let Some(local) = &local {
            if pin.version != local.version {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Warn,
                        format!(
                            "CI installs Rust {} but rust-toolchain pins {}",
                            pin.raw, local.raw
                        ),
                    ),
                    pin,
                ));
            }
        }
    }

    if let (Some(msrv), Some(local)) = (&msrv, &local) {
        if local.version < msrv.version {
            violations.push(at(
                Violation::new(
                    "toolchain",
                    Severity::Error,
                    format!(
                        "rust-toolchain pins Rust {} but Cargo.toml requires rust-version {}",
                        local.raw, msrv.raw
                    ),
                ),
                local,
            ));
        }
    }

    violations
}

fn check_python(root: &Path) -> Vec<Violation> {
    let Some(requirement) = python_requirement(root) else {
        return Vec::new();
    };
    let local = version_file(root, ".python-version");
    let ci = ci_pins(
        root,
        &["actions/setup-python"],
        &["python-version"],
        &["python-version"],
    );
    let mut violations = Vec::new();

    for pin in &ci {
        if pin.version < requirement.minimum {
            violations.push(at(
                Violation::new(
                    "toolchain",
                    Severity::Error,
                    format!(
                        "CI installs Python {} but {} requires Python {}",
                        pin.raw, requirement.file, requirement.raw
                    ),
                ),
                pin,
            ));
        }
    }
    if let Some(local) = &local {
        if local.version < requirement.minimum {
            violations.push(at(
                Violation::new(
                    "toolchain",
                    Severity::Error,
                    format!(
                        ".python-version pins Python {} but {} requires Python {}",
                        local.raw, requirement.file, requirement.raw
                    ),
                ),
                local,
            ));
        }
    }

    violations
}

fn check_node(root: &Path) -> Vec<Violation> {
    let Some(requirement) = node_requirement(root) else {
        return Vec::new();
    };
    let ci = ci_pins(
        root,
        &["actions/setup-node"],
        &["node-version"],
        &["node-version"],
    );
    let mut violations = Vec::new();

    for pin in &ci {
        if pin.version < requirement.minimum {
            violations.push(at(
                Violation::new(
                    "toolchain",
                    Severity::Error,
                    format!(
                        "CI installs Node {} but {} requires Node {}",
                        pin.raw, requirement.file, requirement.raw
                    ),
                ),
                pin,
            ));
        }
    }

    violations
}

fn cargo_rust_version(root: &Path) -> Option<Pin> {
    let contents = fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let document: toml::Value = toml::from_str(&contents).ok()?;
    let raw = document.get("package")?.get("rust-version")?.as_str()?;
    Some(Pin {
        file: "Cargo.toml".to_string(),
        line: line_of(&contents, "rust-version"),
        raw: raw.to_string(),
        version: version_of(raw)?,
    })
}

fn rust_toolchain_pin(root: &Path) -> Option<Pin> {
    for file in ["rust-toolchain.toml", "rust-toolchain"] {
        let Ok(contents) = fs::read_to_string(root.join(file)) else {
            continue;
        };
        let Some(channel) = toolchain_channel(&contents) else {
            continue;
        };
        let Some(version) = version_of(&channel) else {
            continue;
        };
        return Some(Pin {
            file: file.to_string(),
            line: line_of(&contents, &channel).or(Some(1)),
            raw: channel,
            version,
        });
    }
    None
}

fn toolchain_channel(contents: &str) -> Option<String> {
    if let Ok(document) = toml::from_str::<toml::Value>(contents) {
        if let Some(channel) = document
            .get("toolchain")
            .and_then(|toolchain| toolchain.get("channel"))
            .and_then(|channel| channel.as_str())
        {
            return Some(channel.to_string());
        }
    }
    contents
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with('['))
        .map(|line| line.to_string())
}

fn python_requirement(root: &Path) -> Option<Requirement> {
    let contents = fs::read_to_string(root.join("pyproject.toml")).ok()?;
    let document: toml::Value = toml::from_str(&contents).ok()?;
    let spec = document
        .get("project")
        .and_then(|project| project.get("requires-python"))
        .or_else(|| {
            document
                .get("tool")
                .and_then(|tool| tool.get("poetry"))
                .and_then(|poetry| poetry.get("dependencies"))
                .and_then(|dependencies| dependencies.get("python"))
        })
        .and_then(toml::Value::as_str)?;
    Some(Requirement {
        file: "pyproject.toml".to_string(),
        raw: spec.to_string(),
        minimum: lower_bound(spec)?,
    })
}

fn node_requirement(root: &Path) -> Option<Requirement> {
    let contents = fs::read_to_string(root.join("package.json")).ok()?;
    let document: serde_json::Value = serde_json::from_str(&contents).ok()?;
    let spec = document.get("engines")?.get("node")?.as_str()?;
    Some(Requirement {
        file: "package.json".to_string(),
        raw: spec.to_string(),
        minimum: lower_bound(spec)?,
    })
}

fn version_file(root: &Path, name: &str) -> Option<Pin> {
    let contents = fs::read_to_string(root.join(name)).ok()?;
    let (index, line) = contents
        .lines()
        .enumerate()
        .find(|(_, line)| !line.trim().is_empty() && !line.trim_start().starts_with('#'))?;
    let raw = line.trim().to_string();
    Some(Pin {
        file: name.to_string(),
        line: Some(index + 1),
        version: version_of(&raw)?,
        raw,
    })
}

/// Collect the versions a CI workflow installs for a toolchain.
fn ci_pins(root: &Path, actions: &[&str], inputs: &[&str], matrix_keys: &[&str]) -> Vec<Pin> {
    let mut pins = Vec::new();

    for workflow in load_workflows(root) {
        let Some(document) = &workflow.doc else {
            continue;
        };
        let Some(Value::Mapping(jobs)) = get(document, "jobs") else {
            continue;
        };

        for (_, job) in jobs {
            if let Some(strategy) = get(job, "strategy") {
                if let Some(Value::Mapping(matrix)) = get(strategy, "matrix") {
                    for (key, value) in matrix {
                        let Some(name) = key.as_str() else {
                            continue;
                        };
                        if name == "include" {
                            if let Value::Sequence(entries) = value {
                                for entry in entries {
                                    for matrix_key in matrix_keys {
                                        if let Some(value) = get(entry, matrix_key) {
                                            for text in scalars(value) {
                                                push_pin(
                                                    &mut pins,
                                                    &workflow.rel,
                                                    &workflow.raw,
                                                    text,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        if !matrix_keys.contains(&name) {
                            continue;
                        }
                        for text in scalars(value) {
                            push_pin(&mut pins, &workflow.rel, &workflow.raw, text);
                        }
                    }
                }
            }

            let Some(Value::Sequence(steps)) = get(job, "steps") else {
                continue;
            };
            for step in steps {
                let Some(Value::String(uses)) = get(step, "uses") else {
                    continue;
                };
                if !actions.iter().any(|action| uses.trim().starts_with(action)) {
                    continue;
                }
                let Some(with) = get(step, "with") else {
                    continue;
                };
                for input in inputs {
                    if let Some(value) = get(with, input) {
                        for text in scalars(value) {
                            push_pin(&mut pins, &workflow.rel, &workflow.raw, text);
                        }
                    }
                }
            }
        }
    }

    pins
}

fn push_pin(pins: &mut Vec<Pin>, file: &str, contents: &str, raw: String) {
    let Some(version) = version_of(&raw) else {
        return;
    };
    pins.push(Pin {
        file: file.to_string(),
        line: line_of(contents, &raw),
        raw,
        version,
    });
}

fn scalars(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Number(number) => vec![number.to_string()],
        Value::Sequence(items) => items.iter().flat_map(scalars).collect(),
        _ => Vec::new(),
    }
}

fn at(violation: Violation, pin: &Pin) -> Violation {
    match pin.line {
        Some(line) => violation.with_file_line(pin.file.clone(), line),
        None => violation.with_file(pin.file.clone()),
    }
}

/// Parse a concrete version such as `1.88`, `v3.12.1` or `20.11.0`.
fn version_of(text: &str) -> Option<Version> {
    let trimmed = text.trim().trim_start_matches(['v', 'V', '=']).trim();
    let mut numbers = [0u64; 3];
    let mut found = false;
    for (index, part) in trimmed.split('.').take(3).enumerate() {
        let digits: String = part
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        if digits.is_empty() {
            break;
        }
        numbers[index] = digits.parse().ok()?;
        found = true;
    }
    if found {
        Some((numbers[0], numbers[1], numbers[2]))
    } else {
        None
    }
}

/// Extract the lowest version a range such as `>=3.10,<4` or `^18.0.0` allows.
fn lower_bound(spec: &str) -> Option<Version> {
    for operator in [">=", "~=", "^", "~", ">"] {
        if let Some(rest) = spec.split(operator).nth(1) {
            let rest = rest.trim_start_matches(|character: char| {
                !character.is_ascii_digit() && character != 'v'
            });
            if let Some(version) = version_of(rest) {
                return Some(version);
            }
        }
    }
    version_of(spec.trim_matches([' ', '=', '<', '>', '~', '^']))
}

fn line_of(contents: &str, needle: &str) -> Option<usize> {
    contents
        .lines()
        .position(|line| line.contains(needle))
        .map(|index| index + 1)
}

fn dedup(violations: Vec<Violation>) -> Vec<Violation> {
    let mut seen = BTreeSet::new();
    violations
        .into_iter()
        .filter(|violation| {
            seen.insert((
                violation.file.clone(),
                violation.line,
                violation.message.clone(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{lower_bound, version_of};

    #[test]
    fn versions_and_ranges() {
        assert_eq!(version_of("1.88"), Some((1, 88, 0)));
        assert_eq!(version_of("v3.12.1"), Some((3, 12, 1)));
        assert_eq!(version_of("stable"), None);
        assert_eq!(version_of("${{ matrix.toolchain }}"), None);

        assert_eq!(lower_bound(">=3.10"), Some((3, 10, 0)));
        assert_eq!(lower_bound(">=3.9,<4"), Some((3, 9, 0)));
        assert_eq!(lower_bound("^18.0.0"), Some((18, 0, 0)));
        assert_eq!(lower_bound("~=3.11"), Some((3, 11, 0)));
        assert_eq!(lower_bound("*"), None);
    }
}
