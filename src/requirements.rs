//! The generated requirements page: every built-in profile and the
//! requirements it declares.
//!
//! The page is committed as `docs/requirements.md`; the test at the bottom
//! renders it from `assets/default.toml` and fails when the two drift, so the
//! documentation cannot describe a requirement the profiles no longer make.
//! Refresh it with `UPDATE_REQUIREMENTS=1 cargo test requirements_page_is_current`.

use std::fmt::Write as _;

/// Star level and one-line description for every requirement key a built-in
/// profile can declare. A stars-tier criterion uses the tier's own level
/// instead, so only `[profiles.<name>.checks]` entries read the level here.
const REQUIREMENTS: &[(&str, Option<u8>, &str)] = &[
    (
        "require_git",
        Some(1),
        "The project root is a git repository.",
    ),
    (
        "require_pre_commit_config",
        Some(2),
        "A pre-commit, prek or `[tool.prek]` configuration exists.",
    ),
    (
        "require_prek",
        Some(2),
        "The hook configuration is valid for prek, and nothing runs pre-commit against it.",
    ),
    (
        "require_installed_hooks",
        Some(2),
        "The named git hooks are installed and executable.",
    ),
    (
        "require_ci",
        Some(2),
        "At least one CI workflow or pipeline exists and parses.",
    ),
    (
        "required_tools",
        Some(1),
        "Each listed tool is referenced by a scanned configuration file.",
    ),
    (
        "forbidden_tools",
        Some(1),
        "None of the listed tools is referenced in configuration.",
    ),
    (
        "required_files",
        Some(1),
        "Each listed file exists, relative to the project root.",
    ),
    (
        "forbidden_files",
        Some(1),
        "None of the listed files exists.",
    ),
    (
        "require_license",
        Some(1),
        "A recognised licence file is present.",
    ),
    (
        "require_clean_gitignore",
        Some(1),
        "`.gitignore` covers build artefacts and caches.",
    ),
    (
        "check_ci_hook_parity",
        Some(3),
        "CI runs the tools and commands the hooks run.",
    ),
    (
        "check_toolchain_consistency",
        Some(3),
        "The toolchain version agrees across configuration and CI.",
    ),
    (
        "check_workspace_deps",
        Some(3),
        "Workspace dependencies resolve to local members at consistent versions.",
    ),
    (
        "forbid_wildcard_deps",
        Some(3),
        "No dependency uses a wildcard version.",
    ),
    (
        "advisory_tools",
        Some(4),
        "The listed advisory scanners run in CI or hooks.",
    ),
    ("require_lockfile", Some(3), "A lockfile is committed."),
    (
        "require_job_timeouts",
        Some(2),
        "Every CI job sets a timeout.",
    ),
    (
        "require_concurrency_cancel",
        Some(2),
        "Non-deploy workflows cancel superseded runs.",
    ),
    (
        "require_ci_permissions",
        Some(3),
        "Workflows declare least-privilege `permissions`.",
    ),
    (
        "forbid_pull_request_target",
        Some(3),
        "No workflow reads the pull request head under `pull_request_target`.",
    ),
    (
        "forbid_untrusted_expressions",
        Some(3),
        "No workflow interpolates untrusted contexts into scripts.",
    ),
    (
        "require_ci_caching",
        Some(3),
        "CI caches dependencies or build output.",
    ),
    (
        "require_sha_pins",
        Some(3),
        "Actions are pinned to a full commit SHA.",
    ),
    (
        "require_scorecard_ci",
        Some(4),
        "OpenSSF Scorecard runs on pushes to the default branch.",
    ),
    (
        "require_matrix_dimensions",
        Some(4),
        "The CI matrix covers the listed dimensions, such as `os`.",
    ),
    (
        "require_license_audit",
        Some(4),
        "A dependency licence audit runs in CI.",
    ),
    (
        "require_vulnerability_scan",
        Some(4),
        "A stack-native advisory scan runs in CI or hooks.",
    ),
    (
        "require_osv_scanner",
        Some(4),
        "`osv-scanner` covers the project in CI.",
    ),
    (
        "require_openssf_badge",
        Some(4),
        "The README shows an OpenSSF badge, or `.openssf-bp.json` records the project id.",
    ),
    (
        "require_slsa_provenance",
        Some(5),
        "Build artifacts carry SLSA provenance.",
    ),
    (
        "require_secret_scanning",
        Some(5),
        "A secret scanner runs in hooks and CI.",
    ),
    (
        "require_hermetic_builds",
        Some(5),
        "Builds install from a frozen lockfile without resolving new code.",
    ),
    (
        "require_suppression_reason",
        None,
        "Every ignored advisory or suppression states a reason.",
    ),
];

fn describe(key: &str) -> Option<(Option<u8>, &'static str)> {
    REQUIREMENTS
        .iter()
        .find(|(name, _, _)| *name == key)
        .map(|(_, level, summary)| (*level, *summary))
}

fn builtin_profiles() -> toml::Value {
    toml::from_str(include_str!("assets/default.toml")).expect("the built-in configuration parses")
}

/// Requirement keys a built-in profile declares, with the level it declares
/// them at: the mapped level for a `checks` entry, the tier for a `stars` one.
fn declared(profile: &toml::Value) -> Vec<(Option<u8>, String)> {
    let profile = profile.as_table().expect("profile table");
    let mut rows = Vec::new();
    if let Some(checks) = profile.get("checks").and_then(toml::Value::as_table) {
        for key in checks.keys() {
            let level = describe(key).map(|(level, _)| level).unwrap_or(None);
            rows.push((level, key.clone()));
        }
    }
    if let Some(stars) = profile.get("stars").and_then(toml::Value::as_table) {
        for (tier, criteria) in stars {
            let Ok(level) = tier.parse::<u8>() else {
                continue;
            };
            let Some(criteria) = criteria.as_table() else {
                continue;
            };
            for key in criteria.keys() {
                rows.push((Some(level), key.clone()));
            }
        }
    }
    rows
}

/// A profile's own requirements plus those it inherits through `extends`,
/// which is what a scan actually applies. A profile can override a parent's
/// value, but the requirement stays declared either way.
fn resolved(
    profiles: &toml::map::Map<String, toml::Value>,
    name: &str,
    seen: &mut std::collections::BTreeSet<String>,
) -> Vec<(Option<u8>, String)> {
    if !seen.insert(name.to_string()) {
        return Vec::new();
    }
    let Some(profile) = profiles.get(name) else {
        return Vec::new();
    };
    let mut rows = declared(profile);
    if let Some(parents) = profile.get("extends").and_then(toml::Value::as_array) {
        for parent in parents.iter().filter_map(toml::Value::as_str) {
            rows.extend(resolved(profiles, parent, seen));
        }
    }
    rows.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
    rows.dedup();
    rows
}

/// The Markdown page, one table per built-in profile.
pub fn markdown() -> String {
    let config = builtin_profiles();
    let profiles = config
        .get("profiles")
        .and_then(toml::Value::as_table)
        .expect("profiles table");
    let mut names: Vec<&str> = profiles.keys().map(String::as_str).collect();
    names.sort_unstable();

    let mut page = String::from(
        "# Requirements by profile\n\n\
         Every requirement the built-in profiles declare, grouped by profile.\n\
         Each row gives the star level the requirement belongs to, the\n\
         configuration key, and what it asks for. A `[profiles.<name>.checks]`\n\
         entry runs on every scan; a `[profiles.<name>.stars.<N>]` entry must\n\
         pass to reach level N. Profiles in your own configuration can add or\n\
         remove requirements.\n\n\
         <!-- Generated from src/assets/default.toml. Refresh with\n\
         `UPDATE_REQUIREMENTS=1 cargo test requirements_page_is_current`. -->\n",
    );

    for name in names {
        let profile = &profiles[name];
        let _ = writeln!(page, "\n## {name}\n");
        if let Some(description) = profile
            .as_table()
            .and_then(|profile| profile.get("description"))
            .and_then(toml::Value::as_str)
        {
            let _ = writeln!(page, "{description}\n");
        }
        page.push_str("| Star | Name | What it asks for |\n| --- | --- | --- |\n");
        for (level, key) in resolved(profiles, name, &mut std::collections::BTreeSet::new()) {
            let (_, summary) = describe(&key).unwrap_or((None, "No description yet."));
            let level = level.map_or_else(|| "—".to_string(), |level| level.to_string());
            let _ = writeln!(page, "| {level} | `{key}` | {summary} |");
        }
    }
    page
}

#[cfg(test)]
mod tests {
    use super::{builtin_profiles, describe, markdown};
    use std::fs;
    use std::path::Path;

    #[test]
    fn every_builtin_requirement_has_a_description() {
        let config = builtin_profiles();
        let profiles = config
            .get("profiles")
            .and_then(toml::Value::as_table)
            .expect("profiles table");
        for (name, profile) in profiles {
            let profile = profile.as_table().expect("profile table");
            let checks = profile.get("checks").and_then(toml::Value::as_table);
            if let Some(checks) = checks {
                for key in checks.keys() {
                    assert!(describe(key).is_some(), "{name} checks {key}");
                }
            }
            let stars = profile.get("stars").and_then(toml::Value::as_table);
            if let Some(stars) = stars {
                for (tier, criteria) in stars {
                    for key in criteria.as_table().expect("tier table").keys() {
                        assert!(describe(key).is_some(), "{name} stars.{tier} {key}");
                    }
                }
            }
        }
    }

    #[test]
    fn requirements_page_is_current() {
        let rendered = markdown();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/requirements.md");
        if std::env::var_os("UPDATE_REQUIREMENTS").is_some() {
            fs::create_dir_all(path.parent().expect("docs directory")).unwrap();
            fs::write(&path, &rendered).unwrap();
        }
        // A Windows checkout materialises the page with CRLF; the generated
        // text is LF.
        let committed = fs::read_to_string(&path)
            .expect("docs/requirements.md")
            .replace("\r\n", "\n");
        assert_eq!(
            committed, rendered,
            "refresh docs/requirements.md with `UPDATE_REQUIREMENTS=1 cargo test requirements_page_is_current`"
        );
    }
}
