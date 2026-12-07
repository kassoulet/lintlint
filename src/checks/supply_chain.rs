//! Supply-chain posture: advisory scanning, SBOM generation, dependency
//! updates and `cargo deny` policy.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_norway::Value;
use toml::Value as TomlValue;

use crate::checks::ci_auditor::{ci_sources, get, runs_command};
use crate::checks::parity;
use crate::config::Profile;
use crate::report::{Severity, Violation};

const ADVISORY_SCANNERS: &[&str] = &[
    "cargo audit",
    "cargo deny",
    "uv audit",
    "pip-audit",
    "npm audit",
    "govulncheck",
    "bundler-audit",
    "osv-scanner",
    "trivy",
    "grype",
];

const SBOM_TOOLS: &[&str] = &["syft", "cargo sbom", "spdx"];

/// Dependabot `package-ecosystem` values for the stacks lintlint rates.
const DEPENDABOT_ECOSYSTEMS: &[&str] = &[
    "cargo",
    "pip",
    "uv",
    "npm",
    "bun",
    "gomod",
    "bundler",
    "gradle",
    "maven",
    "github-actions",
];

fn normalize_tool(tool: &str) -> String {
    match tool.trim().to_ascii_lowercase().as_str() {
        "cargo-audit" => "cargo audit".to_string(),
        "cargo-deny" | "cargo deny check" => "cargo deny".to_string(),
        "cargo-sbom" | "cargo-sboms" | "cargo sboms" => "cargo sbom".to_string(),
        "spdx-tool" => "spdx".to_string(),
        other => other.to_string(),
    }
}

fn configured_tools<'a>(profile: &'a Profile) -> impl Iterator<Item = &'a str> + 'a {
    profile
        .checks
        .required_tools
        .iter()
        .chain(profile.dependencies.advisory_tools.iter())
        .map(String::as_str)
}

fn advisory_scanners(profile: &Profile) -> Vec<String> {
    let mut scanners = BTreeSet::new();
    for tool in configured_tools(profile) {
        let tool = normalize_tool(tool);
        if ADVISORY_SCANNERS.contains(&tool.as_str()) {
            scanners.insert(tool);
        }
    }
    scanners.into_iter().collect()
}

fn sbom_tools(profile: &Profile) -> Vec<String> {
    let mut tools = BTreeSet::new();
    for tool in configured_tools(profile) {
        let tool = normalize_tool(tool);
        if SBOM_TOOLS.contains(&tool.as_str()) {
            tools.insert(tool);
        }
    }
    tools.into_iter().collect()
}

fn commands(root: &Path) -> Vec<String> {
    let mut commands = Vec::new();
    for source in ci_sources(root) {
        commands.extend(source.commands());
    }
    commands.extend(parity::hook_commands(root));
    commands
}

/// A continuous dependency advisory scan runs in CI or in hooks.
pub fn check_vulnerability_scanner(root: &Path, profile: &Profile) -> Vec<Violation> {
    let scanners = advisory_scanners(profile);
    if scanners.is_empty() {
        return Vec::new();
    }

    let commands = commands(root);
    if scanners.iter().any(|scanner| {
        commands
            .iter()
            .any(|command| runs_command(command, scanner))
    }) {
        return Vec::new();
    }

    vec![
        Violation::new(
            "vulnerability_scanner",
            Severity::Error,
            format!(
                "No dependency advisory scan runs in CI or hooks: add {}",
                scanners.join(" or ")
            ),
        )
        .with_hint("run the stack's advisory scanner (cargo audit, pip-audit, npm audit, govulncheck, osv-scanner...) in CI or a hook"),
    ]
}

/// An SBOM generator runs in a CI build or release workflow.
pub fn check_sbom_generation(root: &Path, profile: &Profile) -> Vec<Violation> {
    let tools = sbom_tools(profile);
    if tools.is_empty() {
        return Vec::new();
    }

    let mut ci = Vec::new();
    for source in ci_sources(root) {
        ci.extend(source.commands());
    }
    if tools
        .iter()
        .any(|tool| ci.iter().any(|command| runs_command(command, tool)))
    {
        return Vec::new();
    }

    vec![
        Violation::new(
            "sbom_generation",
            Severity::Warn,
            "No SBOM generator runs in CI: add syft, cargo sbom or anchore/sbom-action",
        )
        .with_hint("generate an SBOM in the build or release workflow"),
    ]
}

fn dependabot_configured(root: &Path) -> bool {
    let renovate = [
        "renovate.json",
        "renovate.json5",
        ".renovaterc",
        ".renovaterc.json",
        ".github/renovate.json",
    ];
    if renovate.iter().any(|name| root.join(name).is_file()) {
        return true;
    }

    let Some(path) = [".github/dependabot.yml", ".github/dependabot.yaml"]
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
    else {
        return false;
    };
    let Ok(contents) = fs::read_to_string(&path) else {
        return false;
    };
    let Ok(document) = serde_norway::from_str::<Value>(&contents) else {
        return false;
    };
    let Some(Value::Sequence(updates)) = get(&document, "updates") else {
        return false;
    };
    updates.iter().any(|update| {
        get(update, "package-ecosystem")
            .and_then(Value::as_str)
            .is_some_and(|ecosystem| {
                DEPENDABOT_ECOSYSTEMS.contains(&ecosystem.to_ascii_lowercase().as_str())
            })
    })
}

/// Automated dependency updates cover the repository's ecosystems.
pub fn check_dependabot_config(root: &Path, profile: &Profile) -> Vec<Violation> {
    let enforced = !profile.dependencies.advisory_tools.is_empty()
        || profile.checks.required_files.iter().any(|file| {
            matches!(
                file.trim(),
                ".github/dependabot.yml" | "renovate.json" | ".github/dependabot.yaml"
            )
        });
    if !enforced || dependabot_configured(root) {
        return Vec::new();
    }

    vec![
        Violation::new(
            "dependabot_config",
            Severity::Warn,
            "Missing dependency update configuration: add .github/dependabot.yml or renovate.json",
        )
        .with_hint("enable updates for the package ecosystem in use and github-actions"),
    ]
}

fn cargo_deny_enforced(profile: &Profile) -> bool {
    configured_tools(profile).any(|tool| normalize_tool(tool) == "cargo deny")
}

/// `deny.toml` enforces licenses, duplicate crates and security advisories.
pub fn check_cargo_deny(root: &Path, profile: &Profile) -> Vec<Violation> {
    if !root.join("Cargo.toml").is_file() || !cargo_deny_enforced(profile) {
        return Vec::new();
    }

    let path = ["deny.toml", ".cargo/deny.toml"]
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file());
    let Some(path) = path else {
        return vec![
            Violation::new(
                "cargo_deny",
                Severity::Error,
                "Missing deny.toml: cargo deny is required but no policy is committed",
            )
            .with_hint("commit a deny.toml with [licenses], [bans] and [advisories] policy"),
        ];
    };
    let display = crate::report::display_path(path.strip_prefix(root).unwrap_or(&path));
    let document: TomlValue = match fs::read_to_string(&path)
        .ok()
        .and_then(|contents| toml::from_str(&contents).ok())
    {
        Some(document) => document,
        None => {
            return vec![
                Violation::new(
                    "cargo_deny",
                    Severity::Error,
                    "Invalid deny.toml: cargo deny cannot read its policy",
                )
                .with_file(display),
            ];
        }
    };

    let mut missing = Vec::new();
    let licenses_ok = document
        .get("licenses")
        .and_then(|licenses| licenses.get("allow"))
        .and_then(TomlValue::as_array)
        .is_some_and(|allow| !allow.is_empty());
    if !licenses_ok {
        missing.push("unapproved licenses");
    }
    let bans_ok = document.get("bans").is_some_and(|bans| {
        bans.get("multiple-versions")
            .and_then(TomlValue::as_str)
            .is_some_and(|mode| mode == "deny")
            || bans
                .get("deny")
                .and_then(TomlValue::as_array)
                .is_some_and(|deny| !deny.is_empty())
    });
    if !bans_ok {
        missing.push("duplicate crates");
    }
    if document.get("advisories").is_none() {
        missing.push("security advisories");
    }

    if missing.is_empty() {
        return Vec::new();
    }
    vec![
        Violation::new(
            "cargo_deny",
            Severity::Warn,
            format!("deny.toml does not enforce: {}", missing.join(", ")),
        )
        .with_file(display)
        .with_hint("add the missing policy sections so cargo deny rejects unsafe dependencies"),
    ]
}

#[cfg(test)]
mod tests {
    use super::{
        check_cargo_deny, check_dependabot_config, check_sbom_generation,
        check_vulnerability_scanner,
    };
    use crate::config::Profile;
    use std::fs;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lintlint-supply-chain-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &std::path::Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    const WORKFLOW: &str =
        "on:\n  push:\n\njobs:\n  audit:\n    runs-on: ubuntu-latest\n    steps:\n";

    #[test]
    fn advisory_scan_must_run_in_ci_or_hooks() {
        let dir = temp("advisory");
        let mut profile = Profile::default();
        profile.dependencies.advisory_tools = vec!["cargo audit".to_string()];

        let violations = check_vulnerability_scanner(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0]
                .message
                .contains("No dependency advisory scan")
        );

        write(
            &dir.join(".github/workflows/ci.yml"),
            &format!("{WORKFLOW}      - run: cargo audit --deny warnings\n"),
        );
        assert!(check_vulnerability_scanner(&dir, &profile).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn advisory_actions_count_as_their_tool() {
        let dir = temp("advisory-action");
        let mut profile = Profile::default();
        profile.dependencies.advisory_tools = vec!["trivy".to_string()];
        write(
            &dir.join(".github/workflows/ci.yml"),
            &format!(
                "{WORKFLOW}      - uses: aquasecurity/trivy-action@3b1e2a3f4d5c6b7a8f90123456789abc\n"
            ),
        );

        assert!(check_vulnerability_scanner(&dir, &profile).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sbom_generation_requires_a_generator_in_ci() {
        let dir = temp("sbom");
        let mut profile = Profile::default();
        profile.checks.required_tools = vec!["syft".to_string()];

        let violations = check_sbom_generation(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("No SBOM generator"));

        write(
            &dir.join(".github/workflows/ci.yml"),
            &format!("{WORKFLOW}      - run: syft dir:. --output spdx-json\n"),
        );
        assert!(check_sbom_generation(&dir, &profile).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dependabot_must_cover_an_ecosystem() {
        let dir = temp("dependabot");
        let mut profile = Profile::default();
        profile.dependencies.advisory_tools = vec!["cargo audit".to_string()];

        let violations = check_dependabot_config(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("Missing dependency update"));

        write(
            &dir.join(".github/dependabot.yml"),
            "version: 2\nupdates:\n  - package-ecosystem: pip\n    directory: /\n",
        );
        assert!(check_dependabot_config(&dir, &profile).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cargo_deny_policy_must_cover_licenses_bans_and_advisories() {
        let dir = temp("cargo-deny");
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        let mut profile = Profile::default();
        profile.checks.required_tools = vec!["cargo deny".to_string()];

        let violations = check_cargo_deny(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("Missing deny.toml"));

        fs::write(dir.join("deny.toml"), "[licenses]\nallow = [\"MIT\"]\n").unwrap();
        let violations = check_cargo_deny(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("does not enforce"));

        fs::write(
            dir.join("deny.toml"),
            "[advisories]\nyanked = \"deny\"\n\n[licenses]\nallow = [\"MIT\"]\n\n[bans]\nmultiple-versions = \"deny\"\n",
        )
        .unwrap();
        assert!(check_cargo_deny(&dir, &profile).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
