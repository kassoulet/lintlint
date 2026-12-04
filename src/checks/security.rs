//! Bandit configuration and secret-scanning posture.
//!
//! `bandit_config` requires a usable Bandit configuration when the profile
//! requires Bandit. `secret_scanner` requires a secret scanner in both hooks
//! and CI when the profile requires one. `gitleaks_config` validates the
//! gitleaks configuration, and `secret_hygiene` flags sensitive files that
//! `.gitignore` does not cover. Hygiene walks nested directories and also
//! reports sensitive files staged in git, even when ignored.

use std::fs;
use std::path::Path;

use ignore::WalkBuilder;
use ignore::gitignore::GitignoreBuilder;
use toml::Value;

use crate::checks::ci_auditor::ci_sources;
use crate::checks::parity;
use crate::config::{Profile, Settings};
use crate::report::{Severity, Violation};
use crate::scanner::ignore_set;

/// Secret scanners a profile can require.
const SECRET_SCANNERS: &[&str] = &["gitleaks", "trufflehog"];

/// Files and patterns that must never be committed unignored.
const SENSITIVE_FILES: &[&str] = &[
    ".env",
    ".env.local",
    ".env.production",
    "credentials.json",
    "service-account.json",
    "id_rsa",
    "id_ed25519",
    ".gitleaks.toml-baseline",
    ".trufflehogignore",
];

const SENSITIVE_SUFFIXES: &[&str] = &[".pem", ".key"];

/// Config files that a project may use to configure Bandit.
const BANDIT_CONFIGS: &[&str] = &[".bandit", "bandit.yaml"];

pub fn check_bandit_config(root: &Path, profile: &Profile) -> Vec<Violation> {
    let required = profile
        .checks
        .required_tools
        .iter()
        .any(|tool| tool.eq_ignore_ascii_case("bandit"));

    if let Some(table) = pyproject_bandit(root) {
        if table.is_empty() || !has_bandit_threshold(&table) {
            return vec![
                Violation::new(
                    "bandit_config",
                    Severity::Warn,
                    "bandit configuration defines no baseline or severity threshold",
                )
                .with_file("pyproject.toml".to_string())
                .with_hint(
                    "set `baseline`, `skips`, `tests` or `exclude_dirs` under [tool.bandit]",
                ),
            ];
        }
        return Vec::new();
    }

    for name in BANDIT_CONFIGS {
        let path = root.join(name);
        if !path.is_file() {
            continue;
        }
        let contents = fs::read_to_string(&path).unwrap_or_default();
        let meaningful: Vec<&str> = contents
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        if meaningful.is_empty() || meaningful == ["{}"] {
            return vec![
                Violation::new(
                    "bandit_config",
                    Severity::Warn,
                    "bandit configuration defines no baseline or severity threshold",
                )
                .with_file((*name).to_string())
                .with_hint("define the Bandit exclusions or severity thresholds"),
            ];
        }
        return Vec::new();
    }

    if required {
        return vec![
            Violation::new(
                "bandit_config",
                Severity::Error,
                "Missing bandit configuration: no [tool.bandit], .bandit or bandit.yaml",
            )
            .with_file("pyproject.toml".to_string())
            .with_hint("add a [tool.bandit] table or a `.bandit` configuration file"),
        ];
    }
    Vec::new()
}

fn pyproject_bandit(root: &Path) -> Option<toml::map::Map<String, Value>> {
    let contents = fs::read_to_string(root.join("pyproject.toml")).ok()?;
    let document: Value = contents.parse().ok()?;
    let table = document.get("tool")?.get("bandit")?.as_table()?;
    Some(table.clone())
}

fn has_bandit_threshold(table: &toml::map::Map<String, Value>) -> bool {
    [
        "baseline",
        "skips",
        "tests",
        "exclude_dirs",
        "exclude",
        "severity",
        "confidence",
        "targets",
    ]
    .iter()
    .any(|key| table.contains_key(*key))
}

pub fn check_secret_scanner(root: &Path, profile: &Profile) -> Vec<Violation> {
    let required: Vec<&str> = SECRET_SCANNERS
        .iter()
        .copied()
        .filter(|scanner| {
            profile
                .checks
                .required_tools
                .iter()
                .any(|tool| tool.eq_ignore_ascii_case(scanner))
        })
        .collect();
    if required.is_empty() {
        return Vec::new();
    }

    let hooks = parity::hook_commands(root);
    let mut ci = Vec::new();
    for source in ci_sources(root) {
        ci.extend(source.commands());
    }

    let names = required.join(" or ");
    let mut violations = Vec::new();
    if !required.iter().any(|scanner| mentions(&hooks, scanner)) {
        violations.push(
            Violation::new(
                "secret_scanner",
                Severity::Error,
                format!("Secret scanning is not configured in hooks: add {names}"),
            )
            .with_hint("add a gitleaks or trufflehog hook to .pre-commit-config.yaml"),
        );
    }
    if !required.iter().any(|scanner| mentions(&ci, scanner)) {
        violations.push(
            Violation::new(
                "secret_scanner",
                Severity::Error,
                format!("Secret scanning is not run in CI: add {names}"),
            )
            .with_hint("add `gitleaks detect` or `trufflehog git file://.` to a CI job"),
        );
    }
    violations
}

fn mentions(commands: &[String], scanner: &str) -> bool {
    commands.iter().any(|command| {
        command
            .to_ascii_lowercase()
            .contains(&scanner.to_ascii_lowercase())
    })
}

pub fn check_gitleaks_config(root: &Path, profile: &Profile) -> Vec<Violation> {
    let enforced = profile
        .checks
        .required_tools
        .iter()
        .any(|tool| tool.eq_ignore_ascii_case("gitleaks"));

    let Some((file, contents)) = ["gitleaks.toml", ".gitleaks.toml"].iter().find_map(|name| {
        fs::read_to_string(root.join(name))
            .ok()
            .map(|contents| ((*name).to_string(), contents))
    }) else {
        if enforced {
            return vec![
                Violation::new(
                    "gitleaks_config",
                    Severity::Warn,
                    "Missing gitleaks configuration: add .gitleaks.toml",
                )
                .with_hint("commit a `.gitleaks.toml` so scans use the same rules everywhere"),
            ];
        }
        return Vec::new();
    };

    let document: Value = match contents.parse() {
        Ok(document) => document,
        Err(err) => {
            return vec![
                Violation::new(
                    "gitleaks_config",
                    Severity::Warn,
                    format!("Invalid gitleaks configuration: {err}"),
                )
                .with_file(file),
            ];
        }
    };

    if gitleaks_rules_disabled(&document) {
        return vec![
            Violation::new(
                "gitleaks_config",
                Severity::Warn,
                "gitleaks configuration disables rules globally",
            )
            .with_file(file)
            .with_hint("keep the default rules and narrow the allowlist instead"),
        ];
    }
    Vec::new()
}

fn gitleaks_rules_disabled(document: &Value) -> bool {
    let use_default = document
        .get("extend")
        .and_then(|extend| extend.get("useDefault"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let rules = document
        .get("rules")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    if !use_default && rules == 0 {
        return true;
    }

    let Some(allowlist) = document.get("allowlist") else {
        return false;
    };
    for key in ["paths", "regexes", "stopwords"] {
        if let Some(Value::Array(items)) = allowlist.get(key) {
            for item in items {
                if item
                    .as_str()
                    .is_some_and(|value| matches!(value.trim(), ".*" | "**" | ".+" | ".*/.*"))
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Sensitive files in nested directories that are not ignored, and any
/// sensitive file staged in git even when `.gitignore` covers it.
pub fn check_secret_hygiene(root: &Path, settings: &Settings) -> Vec<Violation> {
    let mut violations = Vec::new();
    let staged = crate::diff::staged_paths(root);
    let ignores = ignore_set(settings);
    let excluded = exclusion_matcher(root, settings);

    for path in &staged {
        if !is_sensitive(path) {
            continue;
        }
        violations.push(
            Violation::new(
                "secret_hygiene",
                Severity::Error,
                format!("Sensitive file is staged in git: {path}"),
            )
            .with_file(path.clone())
            .with_hint(format!(
                "unstage and remove {path}, then add it to .gitignore"
            )),
        );
    }

    let mut builder = WalkBuilder::new(root);
    builder.hidden(false);
    // The audit can run before `git init`; `.gitignore` still applies.
    builder.require_git(false);
    builder.max_depth(Some(settings.max_depth.max(1)));
    let walk_root = root.to_path_buf();
    let walker = builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        if let Some(matcher) = &excluded {
            if let Ok(relative) = entry.path().strip_prefix(&walk_root) {
                if matcher.matched(relative, true).is_ignore() {
                    return false;
                }
            }
        }
        let name = entry.file_name().to_string_lossy();
        !ignores.contains(name.as_ref())
    });
    let Ok(walk) = walker.build().collect::<Result<Vec<_>, _>>() else {
        return violations;
    };

    for entry in walk {
        if !entry
            .file_type()
            .is_some_and(|file_type| file_type.is_file())
        {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".env.example" || name == ".env.template" {
            continue;
        }
        if !is_sensitive(&name) {
            continue;
        }
        let path = entry
            .path()
            .strip_prefix(root)
            .unwrap_or(entry.path())
            .to_string_lossy()
            .replace('\\', "/");
        if staged.iter().any(|staged| staged == &path) {
            continue;
        }
        violations.push(
            Violation::new(
                "secret_hygiene",
                Severity::Error,
                format!("Sensitive file is not covered by .gitignore: {path}"),
            )
            .with_file(path.clone())
            .with_hint(format!("add `{path}` to .gitignore or remove the file")),
        );
    }
    violations
}

fn exclusion_matcher(root: &Path, settings: &Settings) -> Option<ignore::gitignore::Gitignore> {
    if settings.exclude.is_empty() {
        return None;
    }
    let mut builder = GitignoreBuilder::new(root);
    for pattern in &settings.exclude {
        let _ = builder.add_line(None, pattern);
    }
    builder.build().ok()
}

fn is_sensitive(name: &str) -> bool {
    let name = Path::new(name)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    SENSITIVE_FILES.contains(&name.as_str())
        || SENSITIVE_SUFFIXES
            .iter()
            .any(|suffix| name.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::{check_bandit_config, check_gitleaks_config, check_secret_hygiene};
    use crate::config::Profile;
    use std::fs;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lintlint-security-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn bandit_requires_a_configuration_and_a_threshold() {
        let dir = temp("bandit");
        fs::write(dir.join("pyproject.toml"), "[project]\nname = \"demo\"\n").unwrap();
        let mut profile = Profile::default();
        profile.checks.required_tools = vec!["bandit".to_string()];

        let violations = check_bandit_config(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0]
                .message
                .contains("Missing bandit configuration")
        );

        fs::write(
            dir.join("pyproject.toml"),
            "[tool.bandit]\nskips = [\"B101\"]\n",
        )
        .unwrap();
        assert!(check_bandit_config(&dir, &profile).is_empty());

        fs::write(dir.join("pyproject.toml"), "[tool.bandit]\n").unwrap();
        let violations = check_bandit_config(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("no baseline"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gitleaks_rules_cannot_be_disabled_globally() {
        let dir = temp("gitleaks");
        let mut profile = Profile::default();
        profile.checks.required_tools = vec!["gitleaks".to_string()];

        let violations = check_gitleaks_config(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("Missing gitleaks"));

        fs::write(dir.join(".gitleaks.toml"), "[extend]\nuseDefault = true\n").unwrap();
        assert!(check_gitleaks_config(&dir, &profile).is_empty());

        fs::write(
            dir.join(".gitleaks.toml"),
            "[extend]\nuseDefault = false\n\n[allowlist]\npaths = [\".*\"]\n",
        )
        .unwrap();
        let violations = check_gitleaks_config(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("disables rules"));

        let _ = fs::remove_dir_all(&dir);
    }

    fn index_file(entries: &[&str]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend(b"DIRC");
        data.extend(2u32.to_be_bytes());
        data.extend((entries.len() as u32).to_be_bytes());
        for path in entries {
            let start = data.len();
            data.resize(start + 62, 0);
            data.extend(path.as_bytes());
            data.push(0);
            while (data.len() - start) % 8 != 0 {
                data.push(0);
            }
        }
        data
    }

    #[test]
    fn secret_hygiene_scans_nested_directories_and_staged_files() {
        let dir = temp("nested");
        fs::create_dir_all(dir.join("config")).unwrap();
        fs::write(dir.join("config/.env"), "TOKEN=secret\n").unwrap();

        let settings = crate::config::Settings::default();
        let violations = check_secret_hygiene(&dir, &settings);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("config/.env"));

        fs::write(dir.join(".gitignore"), "config/.env\n").unwrap();
        assert!(check_secret_hygiene(&dir, &settings).is_empty());

        // A staged file is visible in the index even when `.gitignore` covers
        // its path: `git add -f` must not hide a credential.
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".git/index"), index_file(&["config/.env"])).unwrap();
        let violations = check_secret_hygiene(&dir, &settings);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("staged"));
        assert_eq!(violations[0].file.as_deref(), Some("config/.env"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sensitive_files_must_be_gitignored() {
        let dir = temp("hygiene");
        fs::write(dir.join(".env"), "TOKEN=secret\n").unwrap();
        fs::write(dir.join("deploy.pem"), "key\n").unwrap();
        fs::write(dir.join(".env.example"), "TOKEN=\n").unwrap();

        let settings = crate::config::Settings::default();
        let violations = check_secret_hygiene(&dir, &settings);
        assert_eq!(violations.len(), 2, "{violations:?}");

        fs::write(dir.join(".gitignore"), ".env\ndeploy.pem\n").unwrap();
        assert!(check_secret_hygiene(&dir, &settings).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
