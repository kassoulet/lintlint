//! Toolchain consistency between repository pins, manifests and CI setup versions.
//!
//! Compares the versions a project declares (`.python-version`, `rust-toolchain`,
//! `Cargo.toml` `rust-version`, `pyproject.toml` `requires-python`,
//! `package.json` `engines.node`, `go.mod`/`go.work`, `.go-version`,
//! `pom.xml`, Gradle Java toolchains, `.java-version`, `.sdkmanrc`) with the
//! versions installed by its CI workflows. Only concrete versions are
//! compared: channels such as `stable`, `nightly` or expression values such
//! as `${{ matrix.toolchain }}` are skipped.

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
    violations.extend(check_go(root));
    violations.extend(check_java(root));
    violations.extend(check_ruby(root));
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

fn check_go(root: &Path) -> Vec<Violation> {
    let requirements = go_requirements(root);
    let local = version_file(root, ".go-version");
    let ci = ci_pins(
        root,
        &["actions/setup-go"],
        &["go-version"],
        &["go", "go-version"],
    );
    let mut violations = Vec::new();

    for pin in &ci {
        for requirement in &requirements {
            if pin.version < requirement.minimum {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Error,
                        format!(
                            "CI installs Go {} but {} requires Go {}",
                            pin.raw, requirement.file, requirement.raw
                        ),
                    ),
                    pin,
                ));
            }
        }
        if let Some(local) = &local {
            if !same_minor(pin.version, local.version) {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Warn,
                        format!(
                            "CI installs Go {} but .go-version pins {}",
                            pin.raw, local.raw
                        ),
                    ),
                    pin,
                ));
            }
        }
    }
    if let Some(local) = &local {
        for requirement in &requirements {
            if local.version < requirement.minimum {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Error,
                        format!(
                            ".go-version pins Go {} but {} requires Go {}",
                            local.raw, requirement.file, requirement.raw
                        ),
                    ),
                    local,
                ));
            }
        }
    }

    violations
}

fn check_java(root: &Path) -> Vec<Violation> {
    let requirements = java_requirements(root);
    let local = java_version_pin(root);
    let ci = ci_pins(
        root,
        &["actions/setup-java"],
        &["java-version"],
        &["java", "java-version"],
    );
    let mut violations = Vec::new();

    for pin in &ci {
        // `1.8` and `8` both mean Java 8.
        let version = java_version_of(&pin.raw).unwrap_or(pin.version);
        for requirement in &requirements {
            if version.0 < requirement.minimum.0 {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Error,
                        format!(
                            "CI installs Java {} but {} targets Java {}",
                            pin.raw, requirement.file, requirement.raw
                        ),
                    ),
                    pin,
                ));
            }
        }
        if let Some(local) = &local {
            let pinned = java_version_of(&local.raw).unwrap_or(local.version);
            if version.0 != pinned.0 {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Warn,
                        format!(
                            "CI installs Java {} but {} pins Java {}",
                            pin.raw, local.file, local.raw
                        ),
                    ),
                    pin,
                ));
            }
        }
    }
    if let Some(local) = &local {
        let pinned = java_version_of(&local.raw).unwrap_or(local.version);
        for requirement in &requirements {
            if pinned.0 < requirement.minimum.0 {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Error,
                        format!(
                            "{} pins Java {} but {} targets Java {}",
                            local.file, local.raw, requirement.file, requirement.raw
                        ),
                    ),
                    local,
                ));
            }
        }
    }

    violations
}

fn check_ruby(root: &Path) -> Vec<Violation> {
    let requirement = gemfile_ruby_requirement(root);
    let local = ruby_version_pin(root);
    let ci = ci_pins(
        root,
        &["ruby/setup-ruby"],
        &["ruby-version"],
        &["ruby", "ruby-version"],
    );
    let mut violations = Vec::new();

    for pin in &ci {
        if let Some(requirement) = &requirement {
            if pin.version < requirement.minimum {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Error,
                        format!(
                            "CI installs Ruby {} but Gemfile requires Ruby {}",
                            pin.raw, requirement.raw
                        ),
                    ),
                    pin,
                ));
            }
        }
        if let Some(local) = &local {
            if !same_minor(pin.version, local.version) {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Warn,
                        format!(
                            "CI installs Ruby {} but .ruby-version pins {}",
                            pin.raw, local.raw
                        ),
                    ),
                    pin,
                ));
            }
        }
    }
    if let Some(local) = &local {
        if let Some(requirement) = &requirement {
            if local.version < requirement.minimum {
                violations.push(at(
                    Violation::new(
                        "toolchain",
                        Severity::Error,
                        format!(
                            ".ruby-version pins Ruby {} but Gemfile requires Ruby {}",
                            local.raw, requirement.raw
                        ),
                    ),
                    local,
                ));
            }
        }
    }

    violations
}

fn go_requirements(root: &Path) -> Vec<Requirement> {
    let mut requirements = Vec::new();
    for file in ["go.mod", "go.work"] {
        let Ok(contents) = fs::read_to_string(root.join(file)) else {
            continue;
        };
        let Some(raw) = go_directive(&contents) else {
            continue;
        };
        let Some(minimum) = version_of(&raw) else {
            continue;
        };
        requirements.push(Requirement {
            file: file.to_string(),
            raw,
            minimum,
        });
    }
    requirements
}

/// The `go 1.23` directive of a module or workspace file.
fn go_directive(contents: &str) -> Option<String> {
    contents.lines().map(str::trim).find_map(|line| {
        let rest = line.strip_prefix("go ")?;
        let raw = rest.split_whitespace().next()?;
        if raw.starts_with("go") || raw.contains("${") {
            return None;
        }
        Some(raw.to_string())
    })
}

fn same_minor(left: Version, right: Version) -> bool {
    left.0 == right.0 && left.1 == right.1
}

fn java_requirements(root: &Path) -> Vec<Requirement> {
    let mut requirements = Vec::new();
    if let Some(requirement) = pom_java_requirement(root) {
        requirements.push(requirement);
    }
    if let Some(requirement) = gradle_java_requirement(root) {
        requirements.push(requirement);
    }
    requirements
}

/// Maven properties that declare the Java release the project compiles for.
const POM_JAVA_KEYS: &[&str] = &[
    "maven.compiler.release",
    "maven.compiler.target",
    "maven.compiler.source",
    "java.version",
];

fn pom_java_requirement(root: &Path) -> Option<Requirement> {
    let contents = fs::read_to_string(root.join("pom.xml")).ok()?;
    for key in POM_JAVA_KEYS {
        let open = format!("<{key}>");
        let close = format!("</{key}>");
        let Some(start) = contents.find(&open).map(|index| index + open.len()) else {
            continue;
        };
        let Some(end) = contents[start..].find(&close).map(|index| index + start) else {
            continue;
        };
        let raw = contents[start..end].trim().to_string();
        if raw.is_empty() || raw.contains("${") {
            continue;
        }
        if let Some(minimum) = java_version_of(&raw) {
            return Some(Requirement {
                file: "pom.xml".to_string(),
                raw,
                minimum,
            });
        }
    }
    None
}

fn gradle_java_requirement(root: &Path) -> Option<Requirement> {
    for file in ["build.gradle", "build.gradle.kts"] {
        let Ok(contents) = fs::read_to_string(root.join(file)) else {
            continue;
        };
        let Some(minimum) = gradle_java_version(&contents) else {
            continue;
        };
        return Some(Requirement {
            file: file.to_string(),
            raw: version_text(minimum),
            minimum,
        });
    }
    None
}

/// The highest Java version a Gradle build declares.
fn gradle_java_version(contents: &str) -> Option<Version> {
    let mut found: Option<Version> = None;
    for marker in [
        "JavaLanguageVersion.of(",
        "jvmToolchain(",
        "JavaVersion.VERSION_",
        "sourceCompatibility",
        "targetCompatibility",
    ] {
        let mut rest = contents;
        while let Some(index) = rest.find(marker) {
            rest = &rest[index + marker.len()..];
            let raw: String = rest
                .chars()
                .skip_while(|character| !character.is_ascii_digit())
                .take_while(|character| {
                    character.is_ascii_digit() || *character == '.' || *character == '_'
                })
                .collect();
            if let Some(version) = java_version_of(&raw) {
                found = Some(found.map_or(version, |current| current.max(version)));
            }
        }
    }
    found
}

fn java_version_pin(root: &Path) -> Option<Pin> {
    if let Ok(contents) = fs::read_to_string(root.join(".java-version")) {
        let (index, line) = contents
            .lines()
            .enumerate()
            .find(|(_, line)| !line.trim().is_empty() && !line.trim_start().starts_with('#'))?;
        let raw = line.trim().to_string();
        return Some(Pin {
            file: ".java-version".to_string(),
            line: Some(index + 1),
            version: leading_java_version(&raw)?,
            raw,
        });
    }

    let contents = fs::read_to_string(root.join(".sdkmanrc")).ok()?;
    for (index, line) in contents.lines().enumerate() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some(value) = line.strip_prefix("java=") else {
            continue;
        };
        let raw = value.trim().to_string();
        return Some(Pin {
            file: ".sdkmanrc".to_string(),
            line: Some(index + 1),
            version: leading_java_version(&raw)?,
            raw,
        });
    }
    None
}

fn leading_java_version(text: &str) -> Option<Version> {
    let start = text.find(|character: char| character.is_ascii_digit())?;
    java_version_of(&text[start..])
}

/// Java 8 and older are spelled `1.8`, so the leading `1` is not a major.
fn java_version_of(text: &str) -> Option<Version> {
    let normalized = text.replace('_', ".");
    let (major, minor, patch) = version_of(&normalized)?;
    if major == 1 && (1..=8).contains(&minor) {
        Some((minor, patch, 0))
    } else {
        Some((major, minor, patch))
    }
}

fn version_text(version: Version) -> String {
    if version.2 > 0 {
        format!("{}.{}.{}", version.0, version.1, version.2)
    } else if version.1 > 0 {
        format!("{}.{}", version.0, version.1)
    } else {
        version.0.to_string()
    }
}

fn gemfile_ruby_requirement(root: &Path) -> Option<Requirement> {
    let contents = fs::read_to_string(root.join("Gemfile")).ok()?;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix("ruby") else {
            continue;
        };
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let rest = rest.trim_start();
        let quote = match rest.chars().next() {
            Some(quote @ ('\'' | '"')) => quote,
            _ => continue,
        };
        let spec = &rest[quote.len_utf8()..];
        let Some(end) = spec.find(quote) else {
            continue;
        };
        let raw = spec[..end].trim().to_string();
        if raw.is_empty() || raw.contains("${") {
            continue;
        }
        let Some(minimum) = lower_bound(&raw) else {
            continue;
        };
        return Some(Requirement {
            file: "Gemfile".to_string(),
            raw,
            minimum,
        });
    }
    None
}

fn ruby_version_pin(root: &Path) -> Option<Pin> {
    let contents = fs::read_to_string(root.join(".ruby-version")).ok()?;
    let (index, line) = contents
        .lines()
        .enumerate()
        .find(|(_, line)| !line.trim().is_empty() && !line.trim_start().starts_with('#'))?;
    let raw = line.trim().to_string();
    Some(Pin {
        file: ".ruby-version".to_string(),
        line: Some(index + 1),
        version: leading_version(&raw)?,
        raw,
    })
}

fn leading_version(text: &str) -> Option<Version> {
    let start = text.find(|character: char| character.is_ascii_digit())?;
    version_of(&text[start..])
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
    use std::fs;

    use super::{
        gemfile_ruby_requirement, go_directive, gradle_java_version, java_version_of, lower_bound,
        pom_java_requirement, version_of,
    };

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
        assert_eq!(lower_bound("~> 3.2"), Some((3, 2, 0)));
        assert_eq!(lower_bound("*"), None);
    }

    #[test]
    fn go_and_java_versions_are_normalized() {
        assert_eq!(java_version_of("1.8"), Some((8, 0, 0)));
        assert_eq!(java_version_of("1_8"), Some((8, 0, 0)));
        assert_eq!(java_version_of("1.8.0_292"), Some((8, 0, 0)));
        assert_eq!(java_version_of("21"), Some((21, 0, 0)));

        assert_eq!(
            go_directive("module example.com/app\n\ngo 1.23\n"),
            Some("1.23".to_string())
        );
        assert_eq!(
            go_directive("module example.com/app\n\ntoolchain go1.24.1\n"),
            None
        );
    }

    #[test]
    fn gradle_declarations_find_the_highest_java_version() {
        assert_eq!(
            gradle_java_version(
                "java { toolchain { languageVersion = JavaLanguageVersion.of(21) } }"
            ),
            Some((21, 0, 0))
        );
        assert_eq!(
            gradle_java_version("sourceCompatibility = JavaVersion.VERSION_1_8"),
            Some((8, 0, 0))
        );
        assert_eq!(
            gradle_java_version("sourceCompatibility = JavaVersion.VERSION_17\njvmToolchain(21)"),
            Some((21, 0, 0))
        );
        assert_eq!(gradle_java_version("plugins { kotlin(\"jvm\") }"), None);
    }

    #[test]
    fn gemfile_ruby_directives_are_requirements() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("Gemfile"),
            "source \"https://rubygems.org\"\n# ruby \"9.9\"\nruby \"~> 3.2\"\n",
        )
        .unwrap();
        let requirement = gemfile_ruby_requirement(dir.path()).expect("a requirement");
        assert_eq!(requirement.raw, "~> 3.2");
        assert_eq!(requirement.minimum, (3, 2, 0));

        fs::write(dir.path().join("Gemfile"), "ruby file: \".ruby-version\"\n").unwrap();
        assert!(gemfile_ruby_requirement(dir.path()).is_none());
    }

    #[test]
    fn pom_java_properties_are_read() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("pom.xml"),
            "<project><properties><maven.compiler.release>21</maven.compiler.release></properties></project>\n",
        )
        .unwrap();
        assert_eq!(
            pom_java_requirement(dir.path()).map(|requirement| requirement.minimum),
            Some((21, 0, 0))
        );

        // A property reference falls through to the next declared version.
        fs::write(
            dir.path().join("pom.xml"),
            "<project><properties><maven.compiler.release>${java.release}</maven.compiler.release><java.version>17</java.version></properties></project>\n",
        )
        .unwrap();
        assert_eq!(
            pom_java_requirement(dir.path()).map(|requirement| requirement.minimum),
            Some((17, 0, 0))
        );
    }
}
