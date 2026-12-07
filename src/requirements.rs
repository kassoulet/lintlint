//! The generated requirements page: every built-in profile and the
//! requirements it declares.
//!
//! The page is committed as `docs/requirements.md`; the test at the bottom
//! renders it from `assets/default.toml` and fails when the two drift, so the
//! documentation cannot describe a requirement the profiles no longer make.
//! Refresh it with `UPDATE_REQUIREMENTS=1 cargo test requirements_page_is_current`.

use std::fmt::Write as _;

/// How a requirement's declared value is shown after its description.
#[derive(Clone, Copy)]
enum Detail {
    /// A switch: there is no declared value to show.
    None,
    /// The declared list names the files, tools or dimensions the check reads.
    List,
    /// The profile's `dependencies.lockfiles`, or the names a scan discovers.
    Lockfiles,
}

/// One declared requirement: its star level, configuration key, and the value
/// the profile gives it.
type Declared = (Option<u8>, String, Option<toml::Value>);

/// Star level, what the check reads and how its value is shown, for every
/// requirement key a built-in profile can declare. A stars-tier criterion uses
/// the tier's own level instead, so only `[profiles.<name>.checks]` entries
/// read the level here.
///
/// The third field names the files, globs or fields the check inspects, so the
/// page says what is actually verified rather than restating the key. A
/// description that ends with `:` is followed by the value the profile
/// declares, such as the files `required_files` asks for.
const REQUIREMENTS: &[(&str, Option<u8>, &str, Detail)] = &[
    (
        "require_git",
        Some(1),
        "The project root, or an ancestor, holds a `.git` directory or a linked worktree file.",
        Detail::None,
    ),
    (
        "require_pre_commit_config",
        Some(2),
        "One of `prek.toml`, `.pre-commit-config.yaml`, `.pre-commit-config.yml`, `[tool.prek]` in `pyproject.toml`, or `[package.metadata.prek]`/`[workspace.metadata.prek]` in `Cargo.toml` exists; the nearest repository root's configuration counts for a member.",
        Detail::None,
    ),
    (
        "require_prek",
        Some(2),
        "The effective hook configuration parses, pins every `rev`, defines at least one hook, and no `pre-commit` runner is invoked against a prek configuration.",
        Detail::None,
    ),
    (
        "require_installed_hooks",
        Some(2),
        "These hook scripts exist in the git hooks directory (honouring `core.hooksPath`), are executable and are not the stock sample:",
        Detail::List,
    ),
    (
        "require_ci",
        Some(2),
        "A pipeline exists and parses: `.github/workflows/*.yml`/`*.yaml`, `.gitlab-ci.yml` or `.circleci/config.yml`/`config.yaml`.",
        Detail::None,
    ),
    (
        "required_tools",
        Some(1),
        "Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools:",
        Detail::List,
    ),
    (
        "forbidden_tools",
        Some(1),
        "None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file:",
        Detail::List,
    ),
    (
        "required_files",
        Some(1),
        "These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image):",
        Detail::List,
    ),
    (
        "forbidden_files",
        Some(1),
        "None of these paths exists under the project root:",
        Detail::List,
    ),
    (
        "require_license",
        Some(1),
        "A root `LICENSE*`, `LICENCE*`, `COPYING*` or `UNLICENSE*` file, or a `LICENSES/` directory, holds a recognised licence text (MIT, Apache-2.0, GPL, BSD, ...); the `license` and `license-files` values of `Cargo.toml`, `pyproject.toml` and `package.json` must agree with it, and the governance profiles also require `.reuse/dep5` or `SPDX-License-Identifier` headers.",
        Detail::None,
    ),
    (
        "require_clean_gitignore",
        Some(1),
        "`.gitignore` (or the workspace root's) ignores the detected stack's build output: `.venv/`, `__pycache__/`, `*.pyc`, `target/`, `node_modules/`, `builddir/`, `_build/`, `subprojects/packagecache/`.",
        Detail::None,
    ),
    (
        "check_ci_hook_parity",
        Some(3),
        "Every tool the hook configuration runs also runs in CI, and the reverse; hooks are compared with the commands in `.github/workflows/*.yml`, `.gitlab-ci.yml` and `.circleci/config.*`.",
        Detail::None,
    ),
    (
        "check_toolchain_consistency",
        Some(3),
        "The versions pinned in `.python-version`, `rust-toolchain.toml`, `Cargo.toml` `rust-version`, `pyproject.toml` `requires-python`, `package.json` `engines.node`, `go.mod`/`go.work`, `.go-version`, `.ruby-version`, `pom.xml` and Gradle toolchains agree with what CI installs.",
        Detail::None,
    ),
    (
        "check_workspace_deps",
        Some(3),
        "Every member's `Cargo.toml` uses the version from `[workspace.dependencies]`, or inherits it with `workspace = true`.",
        Detail::None,
    ),
    (
        "forbid_wildcard_deps",
        Some(3),
        "`Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version.",
        Detail::None,
    ),
    (
        "advisory_tools",
        Some(4),
        "Each advisory scanner runs as a command in `.github/workflows/*.yml`, `.gitlab-ci.yml`, `.circleci/config.*` or the hook configuration:",
        Detail::List,
    ),
    (
        "require_lockfile",
        Some(3),
        "A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named:",
        Detail::Lockfiles,
    ),
    (
        "require_job_timeouts",
        Some(2),
        "Every GitHub job that is not a reusable-workflow call sets `timeout-minutes` in `.github/workflows/*.yml`.",
        Detail::None,
    ),
    (
        "require_concurrency_cancel",
        Some(2),
        "Every `push` or `pull_request` workflow sets `concurrency.cancel-in-progress: true`, except deploy workflows, which must not cancel (`.github/workflows/*.yml`).",
        Detail::None,
    ),
    (
        "require_ci_permissions",
        Some(3),
        "Every workflow declares `permissions`, workflow-wide or per job, without broad write scopes (`.github/workflows/*.yml`).",
        Detail::None,
    ),
    (
        "forbid_pull_request_target",
        Some(3),
        "No `pull_request_target` workflow reads the pull request head (`github.event.pull_request.head.*`, `github.event.issue.*`) (`.github/workflows/*.yml`).",
        Detail::None,
    ),
    (
        "forbid_untrusted_expressions",
        Some(3),
        "No `run:` script in `.github/workflows/*.yml` interpolates `${{ github.event.pull_request.* }}` or `${{ github.event.issue.* }}`; pass them through `env`.",
        Detail::None,
    ),
    (
        "require_ci_caching",
        Some(3),
        "A workflow or local action configures `actions/cache`, a `rust-cache` action or a `cache:` input.",
        Detail::None,
    ),
    (
        "require_sha_pins",
        Some(3),
        "Every `uses:` action and reusable workflow in `.github/workflows/*.yml` points at a full 40-character commit SHA; local `./` actions are exempt.",
        Detail::None,
    ),
    (
        "require_scorecard_ci",
        Some(5),
        "`ossf/scorecard-action` runs in a `.github/workflows/*.yml` triggered by a push to `main` or `master`.",
        Detail::None,
    ),
    (
        "require_matrix_dimensions",
        Some(4),
        "One job's `strategy.matrix` defines every listed dimension, such as `os` covering ubuntu, macOS and Windows:",
        Detail::List,
    ),
    (
        "require_license_audit",
        Some(4),
        "A licence audit command (`cargo deny`, `cargo-about`, `pip-licenses`, `license-checker`, `liccheck` or `scancode`) appears in CI or hooks.",
        Detail::None,
    ),
    (
        "require_vulnerability_scan",
        Some(4),
        "One of `cargo audit`, `uv audit`, `pip-audit`, `safety check`, `npm audit`, `govulncheck`, `bundler-audit`, `osv-scanner` or `dependency-review` is named in a scanned CI or hook file.",
        Detail::None,
    ),
    (
        "require_osv_scanner",
        Some(4),
        "`osv-scanner` is named in a scanned CI or hook file.",
        Detail::None,
    ),
    (
        "require_security_policy",
        Some(5),
        "`SECURITY.md` has a security heading, says how to report a vulnerability and names a private channel (private reporting, an email address or a disclosure process).",
        Detail::None,
    ),
    (
        "forbid_ignored_cves_without_reason",
        Some(5),
        "Every advisory ignored in `audit.toml`, `deny.toml` or `.pip-audit.toml` is a table entry with a `reason` or an expiry date, not a bare id.",
        Detail::None,
    ),
    (
        "require_openssf_badge",
        Some(4),
        "`README.md` links a `bestpractices.coreinfrastructure.org/projects/` or `securityscorecards.dev/projects/` badge, or `.openssf-bp.json` exists.",
        Detail::None,
    ),
    (
        "require_slsa_provenance",
        Some(5),
        "A `.github/workflows/*.yml` names `actions/attest-build-provenance`, `actions/attest`, `slsa-github-generator` or `attestations:`.",
        Detail::None,
    ),
    (
        "require_secret_scanning",
        Some(5),
        "The profile's secret scanner (`gitleaks` or `trufflehog`) runs in the hook configuration and in a CI command.",
        Detail::None,
    ),
    (
        "require_hermetic_builds",
        Some(5),
        "A CI command installs from the lockfile with `--frozen`, `--locked`, `--frozen-lockfile`, `--no-update` or `npm ci`, in a workflow or a local action.",
        Detail::None,
    ),
    (
        "require_suppression_reason",
        None,
        "Every `# lintlint-ignore: <rule> -- <reason>` annotation in a scanned file carries a non-empty reason after `--`.",
        Detail::None,
    ),
];

fn describe(key: &str) -> Option<(Option<u8>, &'static str, Detail)> {
    REQUIREMENTS
        .iter()
        .find(|(name, _, _, _)| *name == key)
        .map(|(_, level, ask, detail)| (*level, *ask, *detail))
}

fn builtin_profiles() -> toml::Value {
    toml::from_str(include_str!("assets/default.toml")).expect("the built-in configuration parses")
}

/// Requirement keys a built-in profile declares, with the level it declares
/// them at: the mapped level for a `checks` entry, the tier for a `stars` one.
fn declared(profile: &toml::Value) -> Vec<Declared> {
    let profile = profile.as_table().expect("profile table");
    let mut rows = Vec::new();
    if let Some(checks) = profile.get("checks").and_then(toml::Value::as_table) {
        for (key, value) in checks {
            let level = describe(key).map(|(level, _, _)| level).unwrap_or(None);
            rows.push((level, key.clone(), Some(value.clone())));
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
            for (key, value) in criteria {
                rows.push((Some(level), key.clone(), Some(value.clone())));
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
) -> Vec<Declared> {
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
    // The profile's own rows come first, so an override keeps the value it
    // declares while the inherited declaration is dropped.
    rows.dedup_by(|left, right| left.0 == right.0 && left.1 == right.1);
    rows
}

/// The strings a declared value holds, or nothing when it is a switch.
fn strings(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The lockfile names the profile accepts, or the ones a scan discovers from
/// the manifests when the profile names none.
fn lockfiles(profile: &toml::Value) -> Vec<String> {
    let declared = strings(
        profile
            .get("dependencies")
            .and_then(|dependencies| dependencies.get("lockfiles")),
    );
    if declared.is_empty() {
        [
            "Cargo.lock",
            "uv.lock",
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
        ]
        .map(str::to_string)
        .to_vec()
    } else {
        declared
    }
}

/// The description with the profile's declared value appended, so a row names
/// the files or tools its check actually reads.
fn render(ask: &str, detail: Detail, value: Option<&toml::Value>, profile: &toml::Value) -> String {
    let declared = match detail {
        Detail::None => return ask.to_string(),
        Detail::List => strings(value),
        Detail::Lockfiles => lockfiles(profile),
    };
    if declared.is_empty() {
        // An explicit empty list declares nothing, which is still worth
        // saying: the check cannot report anything.
        return match ask.strip_suffix(':') {
            Some(stem) => format!("{stem}: none declared."),
            None => ask.to_string(),
        };
    }
    let list: Vec<String> = declared.iter().map(|item| format!("`{item}`")).collect();
    format!("{ask} {}", list.join(", "))
}

/// The names a detection rule lists, each as inline code.
fn codes(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|item| format!("`{item}`")).collect();
    items.join(", ")
}

/// The names as one conjunction: every marker of a `detect_all` rule must be
/// present.
fn and_codes(items: &[String]) -> String {
    let codes: Vec<String> = items.iter().map(|item| format!("`{item}`")).collect();
    match codes.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// When a scan selects the profile, from its own detection rules. A profile
/// without any is never picked automatically: it is a base another profile
/// extends, the ladder that rates a profile without tiers, or one a scan
/// names.
fn selection(name: &str, profile: &toml::Value) -> String {
    let table = profile.as_table().expect("profile table");
    let listed = |key: &str| -> Vec<String> {
        table
            .get(key)
            .and_then(toml::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let all = listed("detect_all");
    let any = listed("detect_any");
    let exists = |items: &[String]| if items.len() > 1 { "exist" } else { "exists" };
    let one_of = |items: &[String]| {
        if items.len() > 1 {
            format!("one of {} exists", codes(items))
        } else {
            format!("{} exists", codes(items))
        }
    };

    let mut rules = Vec::new();
    match (all.is_empty(), any.is_empty()) {
        (true, true) => {}
        (false, true) => rules.push(format!("{} {}", and_codes(&all), exists(&all))),
        (true, false) => rules.push(one_of(&any)),
        (false, false) => rules.push(format!(
            "{} {} and {}",
            and_codes(&all),
            exists(&all),
            one_of(&any)
        )),
    }
    if let Some(content) = table.get("detect_content").and_then(toml::Value::as_table) {
        for (path, needles) in content {
            let needles: Vec<String> = needles
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(toml::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let names = if needles.len() > 1 {
                format!("names one of {}", codes(&needles))
            } else {
                format!("names {}", codes(&needles))
            };
            rules.push(format!("`{path}` {names}"));
        }
    }
    if table
        .get("detect_shell_scripts")
        .and_then(toml::Value::as_bool)
        .unwrap_or(false)
    {
        rules.push(
            "the tree holds a shell script (a `#!` line naming a shell) and no language profile matches"
                .to_string(),
        );
    }

    if rules.is_empty() {
        if name == crate::config::STAR_LADDER_PROFILE {
            return "Not auto-selected: every profile that declares no tiers of \
                    its own is rated against this ladder."
                .to_string();
        }
        return "Not auto-selected: it is used through another profile's `extends` \
                list or when a scan names it with `--profile`."
            .to_string();
    }
    let tools = listed("detect_tools");
    let condition = match tools.len() {
        0 => String::new(),
        1 => format!(
            ", provided a manifest, hook configuration or CI file names {}",
            codes(&tools)
        ),
        _ => format!(
            ", provided a manifest, hook configuration or CI file names one of {}",
            codes(&tools)
        ),
    };
    format!("Auto-selected when {}{condition}.", rules.join(", or "))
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
         Each profile says what it is for and when a scan selects it. Each row\n\
         gives the star level the requirement belongs to, the configuration\n\
         key, and what the check reads: the files, globs or fields it\n\
         inspects, followed by the value this profile declares. A\n\
         `[profiles.<name>.checks]` entry runs on every scan; a\n\
         `[profiles.<name>.stars.<N>]` entry must pass to reach level N.\n\
         Profiles in your own configuration can add or remove requirements.\n\n\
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
        let _ = writeln!(page, "{}\n", selection(name, profile));
        page.push_str("| Star | Name | What it checks |\n| --- | --- | --- |\n");
        for (level, key, value) in resolved(profiles, name, &mut std::collections::BTreeSet::new())
        {
            let (_, ask, detail) =
                describe(&key).unwrap_or((None, "No description yet.", Detail::None));
            let description = render(ask, detail, value.as_ref(), profile);
            let level = level.map_or_else(|| "—".to_string(), |level| level.to_string());
            let _ = writeln!(page, "| {level} | `{key}` | {description} |");
        }
    }
    page
}

#[cfg(test)]
mod tests {
    use super::{Detail, builtin_profiles, describe, markdown, render, selection};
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
    fn a_row_names_the_value_the_profile_declares() {
        let profile: toml::Value = toml::from_str(
            "[checks]\nrequired_tools = [\"uv\", \"ruff\"]\n[dependencies]\nlockfiles = [\"uv.lock\"]\n",
        )
        .unwrap();
        let tools = profile
            .get("checks")
            .and_then(|checks| checks.get("required_tools"));

        assert_eq!(
            render("Named:", Detail::List, tools, &profile),
            "Named: `uv`, `ruff`"
        );
        assert_eq!(
            render("Locked:", Detail::Lockfiles, None, &profile),
            "Locked: `uv.lock`"
        );
        // A switch has no value to show.
        assert_eq!(render("Enabled.", Detail::None, None, &profile), "Enabled.");
        assert_eq!(
            render("Named:", Detail::List, None, &profile),
            "Named: none declared."
        );
    }

    #[test]
    fn a_section_says_when_the_profile_is_selected() {
        let meson: toml::Value =
            toml::from_str("detect_all = [\"meson.build\"]\ndetect_any = [\"subprojects\"]\n")
                .unwrap();
        assert_eq!(
            selection("meson-cpp", &meson),
            "Auto-selected when `meson.build` exists and `subprojects` exists."
        );

        let hybrid: toml::Value =
            toml::from_str("detect_all = [\"pyproject.toml\", \"Cargo.toml\"]\n").unwrap();
        assert_eq!(
            selection("python-rs", &hybrid),
            "Auto-selected when `pyproject.toml` and `Cargo.toml` exist."
        );

        let kotlin: toml::Value = toml::from_str(
            "detect_any = [\"build.gradle.kts\", \"detekt.yml\"]\n\
             detect_content = { \"build.gradle\" = [\"kotlin-dsl\"] }\n",
        )
        .unwrap();
        assert_eq!(
            selection("kotlin", &kotlin),
            "Auto-selected when one of `build.gradle.kts`, `detekt.yml` exists, or \
             `build.gradle` names `kotlin-dsl`."
        );

        let shell: toml::Value = toml::from_str("detect_shell_scripts = true\n").unwrap();
        assert!(
            selection("shell", &shell)
                .starts_with("Auto-selected when the tree holds a shell script")
        );

        let base: toml::Value = toml::from_str("description = \"Base rules\"\n").unwrap();
        assert!(selection("repo-hygiene", &base).starts_with("Not auto-selected"));
        assert!(selection("oss", &base).contains("rated against this ladder"));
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
