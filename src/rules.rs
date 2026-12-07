//! The registry of rules a scan can report.
//!
//! One entry per stable rule ID: what the rule asks for, the check group that
//! runs it, the star level it blocks by default, and the fix category that can
//! repair it. `lintlint explain` prints this; the tests keep it in step with
//! the rule table in `docs/checks.md`.

use crate::checks::Category;
use crate::fix::FixCategory;

pub struct Rule {
    /// Stable ID used in `violations[].check` and `# lintlint-ignore:`.
    pub id: &'static str,
    /// Check group `--only` / `--skip` selects, or `None` for run metadata
    /// that is reported outside a check group.
    pub category: Option<Category>,
    /// Star level the rule blocks by default, or `None` when it is not part
    /// of the ladder (a star gate, a baseline diff, a suppressed finding).
    pub level: Option<u8>,
    pub summary: &'static str,
    /// Fix category that repairs the rule, when `--fix` can.
    pub fix: Option<FixCategory>,
}

pub const RULES: &[Rule] = &[
    // Repository and hooks.
    Rule {
        id: "git",
        category: Some(Category::Hooks),
        level: Some(1),
        summary: "The project root is a git repository (a `.git` directory or worktree file).",
        fix: None,
    },
    Rule {
        id: "pre_commit_config",
        category: Some(Category::Hooks),
        level: Some(2),
        summary: "A pre-commit, prek or `[tool.prek]` configuration is present.",
        fix: Some(FixCategory::Hooks),
    },
    Rule {
        id: "git_hook",
        category: Some(Category::Hooks),
        level: Some(2),
        summary: "The profile's required git hooks are installed in the hooks directory.",
        fix: Some(FixCategory::Hooks),
    },
    Rule {
        id: "prek_config",
        category: Some(Category::Hooks),
        level: Some(2),
        summary: "The hook configuration is valid for prek.",
        fix: None,
    },
    Rule {
        id: "prek_runner",
        category: Some(Category::Hooks),
        level: Some(2),
        summary: "prek is the runner named by the hook configuration.",
        fix: None,
    },
    Rule {
        id: "hook_stage",
        category: Some(Category::Hooks),
        level: Some(2),
        summary: "Every required hook stage (`pre-commit`, `pre-push`, ...) is configured.",
        fix: None,
    },
    // Tools and files.
    Rule {
        id: "required_tools",
        category: Some(Category::Tokens),
        level: Some(1),
        summary: "Every tool the profile requires is referenced by a configuration file.",
        fix: None,
    },
    Rule {
        id: "forbidden_tools",
        category: Some(Category::Tokens),
        level: Some(1),
        summary: "A tool the profile forbids does not appear in the scanned configuration.",
        fix: Some(FixCategory::Manual),
    },
    Rule {
        id: "required_files",
        category: Some(Category::Tokens),
        level: Some(1),
        summary: "Every file the profile requires exists at the project root.",
        fix: Some(FixCategory::Templates),
    },
    Rule {
        id: "forbidden_files",
        category: Some(Category::Tokens),
        level: Some(1),
        summary: "No file the profile forbids exists at the project root.",
        fix: None,
    },
    Rule {
        id: "toml_sections",
        category: Some(Category::Tokens),
        level: Some(2),
        summary: "A TOML file declares every required section (or one of its alternatives).",
        fix: None,
    },
    Rule {
        id: "toml_values",
        category: Some(Category::Tokens),
        level: Some(2),
        summary: "A TOML key holds the expected value.",
        fix: None,
    },
    Rule {
        id: "hygiene",
        category: Some(Category::Hygiene),
        level: Some(1),
        summary: "Build output and other untracked files are covered by `.gitignore`.",
        fix: Some(FixCategory::Gitignore),
    },
    // Security and SAST.
    Rule {
        id: "bandit_config",
        category: Some(Category::Tokens),
        level: Some(4),
        summary: "Bandit is configured with the exclusions and checks the profile requires.",
        fix: None,
    },
    Rule {
        id: "gitleaks_config",
        category: Some(Category::Tokens),
        level: Some(4),
        summary: "Gitleaks is configured to scan the repository.",
        fix: None,
    },
    Rule {
        id: "secret_scanner",
        category: Some(Category::Parity),
        level: Some(5),
        summary: "Secret scanning runs in CI and in the hooks.",
        fix: None,
    },
    Rule {
        id: "secret_hygiene",
        category: Some(Category::Hygiene),
        level: Some(4),
        summary: "No tracked file looks like it carries a secret or key.",
        fix: None,
    },
    // Supply chain.
    Rule {
        id: "vulnerability_scanner",
        category: Some(Category::Deps),
        level: Some(4),
        summary: "A vulnerability or OSV scanner is configured and runs in CI.",
        fix: None,
    },
    Rule {
        id: "sbom_generation",
        category: Some(Category::Deps),
        level: Some(4),
        summary: "SBOM generation is configured for the project.",
        fix: None,
    },
    Rule {
        id: "dependabot_config",
        category: Some(Category::Deps),
        level: Some(3),
        summary: "Dependabot (or an equivalent updater) is configured for the ecosystem.",
        fix: None,
    },
    Rule {
        id: "cargo_deny",
        category: Some(Category::Deps),
        level: Some(4),
        summary: "`cargo deny` is configured with a policy for the workspace.",
        fix: None,
    },
    // Governance and hygiene.
    Rule {
        id: "license_compliance",
        category: Some(Category::Hygiene),
        level: Some(1),
        summary: "The licence file and manifest licence metadata are consistent.",
        fix: None,
    },
    Rule {
        id: "readme_structure",
        category: Some(Category::Hygiene),
        level: Some(4),
        summary: "The README has the sections the profile requires.",
        fix: None,
    },
    Rule {
        id: "readme_badge",
        category: Some(Category::Hygiene),
        level: Some(4),
        summary: "The README star badge matches the rating and links this repository.",
        fix: Some(FixCategory::Badges),
    },
    Rule {
        id: "security_policy",
        category: Some(Category::Hygiene),
        level: Some(4),
        summary: "A security policy exists and says how to report a vulnerability.",
        fix: None,
    },
    Rule {
        id: "contributing_guide",
        category: Some(Category::Hygiene),
        level: Some(4),
        summary: "A contributing guide exists and covers the project's workflow.",
        fix: None,
    },
    Rule {
        id: "changelog_format",
        category: Some(Category::Hygiene),
        level: Some(4),
        summary: "The changelog follows Keep a Changelog.",
        fix: None,
    },
    Rule {
        id: "scorecard_ci",
        category: Some(Category::Ci),
        level: Some(4),
        summary: "OpenSSF Scorecard runs in CI on the main branch.",
        fix: None,
    },
    // Star gating and ladder criteria.
    Rule {
        id: "star_gate",
        category: None,
        level: None,
        summary: "`--enforce-stars` gate: the project reaches the required star level.",
        fix: None,
    },
    Rule {
        id: "devcontainer_config",
        category: None,
        level: Some(5),
        summary: "A devcontainer definition pins the project's development environment.",
        fix: None,
    },
    Rule {
        id: "ci_os_matrix",
        category: Some(Category::Ci),
        level: Some(4),
        summary: "CI runs the OS matrix the profile requires.",
        fix: None,
    },
    // Dependencies.
    Rule {
        id: "lockfile",
        category: Some(Category::Deps),
        level: Some(3),
        summary: "The project commits the lockfile its package manager uses.",
        fix: None,
    },
    Rule {
        id: "wildcard_deps",
        category: Some(Category::Deps),
        level: Some(3),
        summary: "Dependencies are pinned instead of declared with a wildcard.",
        fix: Some(FixCategory::Manual),
    },
    Rule {
        id: "advisory",
        category: Some(Category::Deps),
        level: Some(4),
        summary: "The dependency audit found no advisory the profile forbids.",
        fix: None,
    },
    Rule {
        id: "workspace_deps",
        category: Some(Category::Deps),
        level: Some(3),
        summary: "Workspace members resolve dependencies through the workspace.",
        fix: None,
    },
    Rule {
        id: "jvm_locking",
        category: Some(Category::Deps),
        level: Some(3),
        summary: "The JVM build locks its dependency versions.",
        fix: None,
    },
    // Meson and Ninja.
    Rule {
        id: "meson_build",
        category: Some(Category::Deps),
        level: Some(2),
        summary: "No build output from Meson is left in the tree.",
        fix: None,
    },
    Rule {
        id: "meson_wrap",
        category: Some(Category::Deps),
        level: Some(2),
        summary: "Meson wraps are pinned and wrapped dependencies are reproducible.",
        fix: None,
    },
    Rule {
        id: "ninja",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "CI installs and runs the Ninja build the project needs.",
        fix: None,
    },
    // Language builds.
    Rule {
        id: "golangci_config",
        category: Some(Category::Tokens),
        level: Some(2),
        summary: "golangci-lint is configured with a supported version and linters.",
        fix: None,
    },
    Rule {
        id: "go_workspace",
        category: Some(Category::Deps),
        level: Some(2),
        summary: "A `go.work` workspace is consistent with its modules.",
        fix: None,
    },
    Rule {
        id: "jvm_wrapper",
        category: Some(Category::Parity),
        level: Some(3),
        summary: "The Gradle or Maven wrapper is committed and used.",
        fix: None,
    },
    Rule {
        id: "python_build_backend",
        category: Some(Category::Tokens),
        level: Some(2),
        summary: "The build backend is the one the profile expects.",
        fix: None,
    },
    Rule {
        id: "python_install_step",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "CI installs the package the way the profile expects.",
        fix: None,
    },
    // CI.
    Rule {
        id: "ci",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "A CI workflow exists and is discovered by the audit.",
        fix: None,
    },
    Rule {
        id: "ci_workflow",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "The workflow has the structure the profile requires (jobs, steps, runners).",
        fix: None,
    },
    Rule {
        id: "ci_triggers",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "The workflow runs on the required triggers.",
        fix: None,
    },
    Rule {
        id: "ci_steps",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "The workflow runs the required steps or commands.",
        fix: None,
    },
    Rule {
        id: "ci_branches",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "The workflow filters branches as the profile requires.",
        fix: None,
    },
    Rule {
        id: "ci_matrix",
        category: Some(Category::Ci),
        level: Some(4),
        summary: "The workflow's OS matrix covers the profile's dimensions.",
        fix: None,
    },
    Rule {
        id: "ci_actions",
        category: Some(Category::Parity),
        level: Some(3),
        summary: "Every action is pinned to a full commit SHA when pinning is required.",
        fix: None,
    },
    Rule {
        id: "ci_permissions",
        category: Some(Category::Ci),
        level: Some(3),
        summary: "The workflow declares least-privilege `permissions`.",
        fix: None,
    },
    Rule {
        id: "ci_concurrency",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "The workflow cancels superseded runs, except deployments that queue.",
        fix: None,
    },
    Rule {
        id: "ci_timeout",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "Every CI job sets `timeout-minutes`.",
        fix: None,
    },
    Rule {
        id: "ci_continue_on_error",
        category: Some(Category::Ci),
        level: Some(2),
        summary: "No CI step lets a failure pass with `continue-on-error`.",
        fix: None,
    },
    Rule {
        id: "ci_injection",
        category: Some(Category::Ci),
        level: Some(3),
        summary: "No workflow step interpolates untrusted input into a shell command.",
        fix: None,
    },
    Rule {
        id: "ci_pull_request_target",
        category: Some(Category::Ci),
        level: Some(3),
        summary: "`pull_request_target` is not used where the profile forbids it.",
        fix: None,
    },
    // Cross-checks.
    Rule {
        id: "parity",
        category: Some(Category::Parity),
        level: Some(3),
        summary: "CI runs the same linters and hooks the developer runs locally.",
        fix: None,
    },
    Rule {
        id: "toolchain",
        category: Some(Category::Parity),
        level: Some(3),
        summary: "Tool versions agree across the configuration, CI and hooks.",
        fix: None,
    },
    // Run metadata: reported, but not a check of a group.
    Rule {
        id: "suppression",
        category: None,
        level: None,
        summary: "An inline `# lintlint-ignore` annotation matched a finding (or went stale).",
        fix: None,
    },
    Rule {
        id: "profile",
        category: None,
        level: None,
        summary: "A project has no matching profile (or its detection needs adjusting).",
        fix: None,
    },
    Rule {
        id: "diff",
        category: None,
        level: None,
        summary: "`--since` / `--dirty-only` selected no project to audit.",
        fix: None,
    },
    Rule {
        id: "discovery",
        category: None,
        level: None,
        summary: "The scan found no project markers under the target.",
        fix: None,
    },
];

/// The rule with this ID, if it is registered.
pub fn find(id: &str) -> Option<&'static Rule> {
    RULES.iter().find(|rule| rule.id == id)
}

/// The check group a rule runs in, for display.
pub fn category_label(category: Option<Category>) -> &'static str {
    match category {
        Some(Category::Hooks) => "hooks",
        Some(Category::Ci) => "ci",
        Some(Category::Tokens) => "tokens",
        Some(Category::Hygiene) => "hygiene",
        Some(Category::Deps) => "deps",
        Some(Category::Parity) => "parity",
        None => "run metadata",
    }
}

/// The fix action that repairs a rule, if any.
pub fn fix_label(fix: Option<FixCategory>) -> Option<&'static str> {
    match fix {
        Some(FixCategory::Hooks) => Some("hooks"),
        Some(FixCategory::Gitignore) => Some("gitignore"),
        Some(FixCategory::Templates) => Some("templates"),
        Some(FixCategory::Badges) => Some("badges"),
        Some(FixCategory::Manual) => Some("manual"),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{RULES, find};

    /// The stable IDs documented in the rule table of `docs/checks.md`.
    fn documented() -> BTreeSet<String> {
        let doc = include_str!("../docs/checks.md");
        let start = doc
            .find("## Rule IDs")
            .expect("rule table in docs/checks.md");
        let table = &doc[start + "## Rule IDs".len()..];
        let table = &table[..table.find("\n## ").unwrap_or(table.len())];
        let mut ids = BTreeSet::new();
        for word in table.split('`').skip(1).step_by(2) {
            let word = word.trim();
            if !word.is_empty()
                && word
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
            {
                ids.insert(word.to_string());
            }
        }
        ids
    }

    #[test]
    fn every_documented_rule_is_registered() {
        let registered: BTreeSet<&str> = RULES.iter().map(|rule| rule.id).collect();
        let documented = documented();
        let missing: Vec<&String> = documented
            .iter()
            .filter(|id| !registered.contains(id.as_str()))
            .collect();
        assert!(missing.is_empty(), "not registered: {missing:?}");
    }

    #[test]
    fn every_registered_rule_is_documented() {
        let documented = documented();
        let extra: Vec<&str> = RULES
            .iter()
            .map(|rule| rule.id)
            .filter(|id| !documented.contains(*id))
            .collect();
        assert!(
            extra.is_empty(),
            "not in the docs/checks.md table: {extra:?}"
        );
    }

    #[test]
    fn rule_ids_are_unique_and_well_formed() {
        let mut seen = BTreeSet::new();
        for rule in RULES {
            assert!(
                rule.id
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_'),
                "{}: not lowercase snake_case",
                rule.id
            );
            assert!(seen.insert(rule.id), "duplicate rule id {}", rule.id);
        }
    }

    #[test]
    fn levels_are_in_range() {
        for rule in RULES {
            if let Some(level) = rule.level {
                assert!((1..=5).contains(&level), "{}: level {level}", rule.id);
            }
        }
    }

    #[test]
    fn lookups_agree_with_the_table() {
        for rule in RULES {
            assert!(find(rule.id).is_some(), "{}", rule.id);
        }
        assert!(find("nope").is_none());
    }
}
