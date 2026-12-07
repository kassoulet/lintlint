//! Hook/CI parity, action pinning and hook stage coverage.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use serde_norway::Value;

use crate::checks::ci_auditor::{ci_sources, get, load_workflows};
use crate::checks::git_hook;
use crate::checks::token_scanner::{is_comment_line, line_matches};
use crate::report::{Severity, Violation};

/// Tools whose presence is compared between hook configuration and CI.
const WATCHED_TOOLS: &[&str] = &[
    "ruff",
    "black",
    "isort",
    "mypy",
    "pyright",
    "ty",
    "pylint",
    "flake8",
    "pydocstyle",
    "bandit",
    "pytest",
    "cargo clippy",
    "cargo fmt",
    "rustfmt",
    "eslint",
    "prettier",
    "tsc",
    "biome",
    "shellcheck",
    "hadolint",
    "markdownlint",
    "taplo",
    "actionlint",
    "golangci-lint",
    "gofmt",
    "meson",
    "ninja",
    "samu",
    "mesonpy",
    "meson-python",
    "gitleaks",
    "trufflehog",
    "detect-secrets",
    "spotless",
    "checkstyle",
    "spotbugs",
    "pmd",
    "detekt",
    "errorprone",
    "google-java-format",
    "scalafmt",
    "rubocop",
    "phpstan",
    "ktlint",
    "swiftlint",
    "dprint",
];

/// Action majors that are no longer maintained upstream.
const DEPRECATED_ACTION_MAJORS: &[(&str, u64)] = &[
    ("actions/checkout", 2),
    ("actions/setup-python", 3),
    ("actions/setup-node", 3),
    ("actions/cache", 3),
    ("actions/upload-artifact", 3),
    ("actions/download-artifact", 3),
    ("actions/github-script", 6),
];

const DEPRECATED_RUNNERS: &[&str] = &[
    "ubuntu-18.04",
    "ubuntu-20.04",
    "macos-10.15",
    "macos-11",
    "macos-12",
    "macos-13",
    "windows-2016",
    "windows-2019",
];

struct HookConfig {
    path: String,
    tools: BTreeSet<&'static str>,
    stages: BTreeSet<String>,
    /// Whether the configuration sets `default_install_hook_types`. Without it,
    /// `pre-commit` is the stage that both managers install by default.
    install_types_declared: bool,
    /// Hook ids and entries, so other checks can see what the hooks run.
    commands: Vec<String>,
}

/// Flag tools configured for hooks but absent from CI, and the reverse.
pub fn check_parity(root: &Path) -> Vec<Violation> {
    let Some(hooks) = hook_config(root) else {
        return Vec::new();
    };
    let sources = ci_sources(root);
    if sources.is_empty() {
        return Vec::new();
    }

    let mut commands = Vec::new();
    for source in &sources {
        commands.extend(source.commands());
    }

    // A CI run that invokes Maven or Gradle also runs the plugins declared in
    // the build file, so those declarations count as part of the CI toolchain.
    let mut ci_tools = detect(&commands.join("\n"));
    // CI that runs the hook manager already runs every configured hook.
    if runs_hook_manager(&commands) {
        ci_tools.extend(hooks.tools.iter().copied());
    }
    if let Some(configuration) = build_configuration(root) {
        if commands.iter().any(|command| invokes_build_tool(command)) {
            ci_tools.extend(detect_loose(&configuration));
        }
    }
    if hooks.tools.is_empty() || ci_tools.is_empty() {
        return Vec::new();
    }

    let fallback = sources
        .first()
        .map(|source| source.rel.clone())
        .unwrap_or_default();

    let mut violations = Vec::new();
    for tool in hooks.tools.union(&ci_tools) {
        let in_hooks = hooks.tools.contains(tool);
        let in_ci = ci_tools.contains(tool);
        if in_hooks && !in_ci {
            violations.push(
                Violation::new(
                    "parity",
                    Severity::Warn,
                    format!(
                        "Hook/CI parity: \"{tool}\" is configured in {} but no CI configuration runs it",
                        hooks.path
                    ),
                )
                .with_file(hooks.path.clone())
                .with_hint(format!(
                    "run \"{tool}\" in CI or remove it from {}",
                    hooks.path
                )),
            );
        } else if in_ci && !in_hooks {
            violations.push(
                Violation::new(
                    "parity",
                    Severity::Warn,
                    format!(
                        "Hook/CI parity: \"{tool}\" runs in CI but is not configured in {}",
                        hooks.path
                    ),
                )
                .with_file(fallback.clone())
                .with_hint(format!("add \"{tool}\" to {}", hooks.path)),
            );
        }
    }
    violations
}

/// Verify that the required git stages are registered for hooks.
pub fn check_stages(root: &Path, required: &[String]) -> Vec<Violation> {
    let hooks = hook_config(root);
    let hooks_dir = git_hook::hooks_dir(root);
    let mut violations = Vec::new();

    for stage in required {
        let installed = hooks_dir
            .as_ref()
            .map(|directory| directory.join(stage).is_file())
            .unwrap_or(false);
        let declared = hooks
            .as_ref()
            .map(|config| {
                config.stages.contains(stage)
                    || (stage == "pre-commit" && !config.install_types_declared)
            })
            .unwrap_or(false);
        if installed || declared {
            continue;
        }

        let mut message = format!("Hook stage \"{stage}\" is not registered");
        match &hooks {
            Some(config) => message.push_str(&format!(
                " (add it to default_install_hook_types or a hook stages entry in {})",
                config.path
            )),
            None => message.push_str(" (install the hook or add a pre-commit configuration)"),
        }
        violations.push(
            Violation::new("hook_stage", Severity::Warn, message)
                .with_hint("add the stage to default_install_hook_types, then reinstall the hooks"),
        );
    }
    violations
}

/// Flag workflow actions that are pinned to a moving ref and deprecated runners.
pub fn check_actions(root: &Path, require_sha_pins: bool) -> Vec<Violation> {
    let mut violations = Vec::new();

    for workflow in load_workflows(root) {
        let Some(document) = &workflow.doc else {
            continue;
        };

        // Repeated references (`uses: actions/checkout@v4` in two jobs) must
        // each point at their own line instead of all collapsing onto the
        // first one, which reported the same finding twice.
        let mut occurrences = Occurrences::default();

        for uses in action_refs(document) {
            let line = occurrences.line(&workflow.raw, &uses);
            if let Some((action, major)) = action_major(&uses) {
                if let Some((_, deprecated)) = DEPRECATED_ACTION_MAJORS
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(action))
                {
                    if major <= *deprecated {
                        let mut violation = Violation::new(
                            "ci_actions",
                            Severity::Warn,
                            format!(
                                "Outdated action version: \"{uses}\" (major {major} is no longer supported upstream)"
                            ),
                        )
                        .with_file(workflow.rel.clone());
                        if let Some(line) = line {
                            violation = violation.with_file_line(workflow.rel.clone(), line);
                        }
                        violations.push(violation);
                    }
                }
            }

            if action_is_unpinned(&uses, require_sha_pins) {
                violations.push(unpinned_violation(
                    &workflow.rel,
                    &uses,
                    "Third-party action",
                    line,
                    require_sha_pins,
                ));
            }
        }

        // Reusable workflows (`jobs.<id>.uses`) are pinned the same way.
        for uses in reusable_workflow_refs(document) {
            let line = occurrences.line(&workflow.raw, &uses);
            if action_is_unpinned(&uses, require_sha_pins) && !is_slsa_generator_release(&uses) {
                violations.push(unpinned_violation(
                    &workflow.rel,
                    &uses,
                    "Reusable workflow",
                    line,
                    require_sha_pins,
                ));
            }
        }

        for label in runner_labels(document) {
            let line = occurrences.line(&workflow.raw, &label);
            if !DEPRECATED_RUNNERS.contains(&label.as_str()) {
                continue;
            }
            let mut violation = Violation::new(
                "ci_actions",
                Severity::Warn,
                format!("Deprecated runner label: \"{label}\" (migrate to a supported runner)"),
            )
            .with_file(workflow.rel.clone());
            if let Some(line) = line {
                violation = violation.with_file_line(workflow.rel.clone(), line);
            }
            violations.push(violation);
        }
    }

    violations
}

fn hook_config(root: &Path) -> Option<HookConfig> {
    let source = crate::checks::prek::effective_source(root)?;
    let raw = fs::read_to_string(source.path()).ok()?;
    let path = source.source.clone();

    if path.ends_with(".yaml") || path.ends_with(".yml") {
        let document: Value = serde_norway::from_str(&raw).ok()?;
        return Some(parse_hook_yaml(&path, &document));
    }

    let document = crate::checks::prek::prek_table(&source.dir, &path)?;
    let mut commands = Vec::new();
    let mut stages = BTreeSet::new();
    let mut install_types_declared = false;
    walk_toml(
        &document,
        &mut commands,
        &mut stages,
        &mut install_types_declared,
    );
    Some(HookConfig {
        path,
        tools: detect_hook_tools(&commands),
        stages,
        install_types_declared,
        commands,
    })
}

fn parse_hook_yaml(path: &str, document: &Value) -> HookConfig {
    let mut commands = Vec::new();
    let mut stages = BTreeSet::new();
    let install_types_declared = get(document, "default_install_hook_types").is_some();

    for key in ["default_install_hook_types", "default_stages"] {
        if let Some(Value::Sequence(types)) = get(document, key) {
            collect_strings(types, &mut stages);
        }
    }

    if let Some(Value::Sequence(repos)) = get(document, "repos") {
        for repo in repos {
            let Some(Value::Sequence(hooks)) = get(repo, "hooks") else {
                continue;
            };
            for hook in hooks {
                for key in ["id", "entry"] {
                    if let Some(Value::String(text)) = get(hook, key) {
                        commands.push(text.clone());
                    }
                }
                if let Some(Value::Sequence(list)) = get(hook, "stages") {
                    collect_strings(list, &mut stages);
                }
            }
        }
    }

    HookConfig {
        path: path.to_string(),
        tools: detect_hook_tools(&commands),
        stages,
        install_types_declared,
        commands,
    }
}

/// Hook ids and entries of the project's hook configuration, plus the command
/// a remote hook id stands for. A remote hook only contributes its id, because
/// its `entry` lives in the hook repository.
pub(crate) fn hook_commands(root: &Path) -> Vec<String> {
    let Some(config) = hook_config(root) else {
        return Vec::new();
    };
    let mut commands = config.commands.clone();
    for command in &config.commands {
        if let Some(run) = command_for_hook_id(command.trim()) {
            commands.push(run.to_string());
        }
    }
    commands
}

/// Tools configured by the hooks, including ids whose name differs from the
/// command they run (`ruff-format` runs ruff, `cargo-fmt` runs cargo fmt).
fn detect_hook_tools(commands: &[String]) -> BTreeSet<&'static str> {
    let mut tools = detect(&commands.join("\n"));
    for command in commands {
        if let Some(tool) = tool_for_hook_id(command.trim()) {
            tools.insert(tool);
        }
    }
    tools
}

const HOOK_ID_ALIASES: &[(&str, &str)] = &[
    ("gitleaks-docker", "gitleaks"),
    ("ruff-format", "ruff"),
    ("ruff-check", "ruff"),
    ("rustfmt", "cargo fmt"),
    ("cargo-fmt", "cargo fmt"),
    ("cargo-clippy", "cargo clippy"),
    ("fmt", "cargo fmt"),
    ("clippy", "cargo clippy"),
];

/// The command a standard hook id runs, used when CI only shows the id.
const HOOK_ID_COMMANDS: &[(&str, &str)] = &[
    ("ruff", "ruff check"),
    ("ruff-check", "ruff check"),
    ("ruff-format", "ruff format"),
    ("rustfmt", "cargo fmt"),
    ("cargo-fmt", "cargo fmt"),
    ("cargo-clippy", "cargo clippy"),
    ("fmt", "cargo fmt"),
    ("clippy", "cargo clippy"),
];

fn tool_for_hook_id(id: &str) -> Option<&'static str> {
    HOOK_ID_ALIASES
        .iter()
        .find(|(hook, _)| hook.eq_ignore_ascii_case(id))
        .map(|(_, tool)| *tool)
}

fn command_for_hook_id(id: &str) -> Option<&'static str> {
    HOOK_ID_COMMANDS
        .iter()
        .find(|(hook, _)| hook.eq_ignore_ascii_case(id))
        .map(|(_, command)| *command)
}

/// Whether CI runs the hook manager itself, which covers every hook.
pub(crate) fn runs_hook_manager(commands: &[String]) -> bool {
    commands.iter().any(|command| {
        command.lines().any(|line| {
            // A commented-out command never runs the hook manager.
            !is_comment_line(line)
                && [
                    "prek run",
                    "pre-commit run",
                    "prek-action",
                    "pre-commit/action",
                    "pre-commit-ci",
                ]
                .iter()
                .any(|needle| line.to_ascii_lowercase().contains(needle))
        })
    })
}

fn walk_toml(
    value: &toml::Value,
    commands: &mut Vec<String>,
    stages: &mut BTreeSet<String>,
    install_types_declared: &mut bool,
) {
    match value {
        toml::Value::Table(table) => {
            for (key, value) in table {
                match (key.as_str(), value) {
                    ("id" | "entry", toml::Value::String(text)) => commands.push(text.clone()),
                    (
                        "stages" | "default_stages" | "default_install_hook_types",
                        toml::Value::Array(items),
                    ) => {
                        if key == "default_install_hook_types" {
                            *install_types_declared = true;
                        }
                        for item in items {
                            if let toml::Value::String(text) = item {
                                insert_stage(stages, text);
                            }
                        }
                    }
                    ("default_install_hook_types", _) => *install_types_declared = true,
                    _ => {}
                }
                walk_toml(value, commands, stages, install_types_declared);
            }
        }
        toml::Value::Array(items) => {
            for item in items {
                walk_toml(item, commands, stages, install_types_declared);
            }
        }
        _ => {}
    }
}

fn collect_strings(items: &[Value], out: &mut BTreeSet<String>) {
    for item in items {
        if let Some(text) = item.as_str() {
            insert_stage(out, text);
        }
    }
}

/// Record a stage, plus the legacy git name it is an alias for.
fn insert_stage(stages: &mut BTreeSet<String>, stage: &str) {
    stages.insert(stage.to_string());
    let alias = match stage {
        "commit" => Some("pre-commit"),
        "merge-commit" => Some("pre-merge-commit"),
        "push" => Some("pre-push"),
        "message" => Some("commit-msg"),
        _ => None,
    };
    if let Some(alias) = alias {
        stages.insert(alias.to_string());
    }
}

fn detect(text: &str) -> BTreeSet<&'static str> {
    let mut found = BTreeSet::new();
    for line in text.lines() {
        // A shell or YAML comment inside a CI `run` block never executes, so
        // `# shellcheck disable=SC2086` is not a shellcheck step.
        if is_comment_line(line) {
            continue;
        }
        for tool in WATCHED_TOOLS {
            if line_matches(line, tool) {
                found.insert(*tool);
            }
        }
    }
    found
}

/// Detect tools in build configuration, where names are usually glued to a
/// suffix (`spotless-maven-plugin`, `detekt.gradle.kts`).
fn detect_loose(text: &str) -> BTreeSet<&'static str> {
    let mut found = BTreeSet::new();
    for line in text.lines() {
        // A plugin named only in a build-file comment is not configured.
        if is_comment_line(line) {
            continue;
        }
        let lowered = line.to_ascii_lowercase();
        for tool in WATCHED_TOOLS {
            let glued = tool.len() >= 4 && lowered.contains(&tool.to_ascii_lowercase());
            if glued || line_matches(line, tool) {
                found.insert(*tool);
            }
        }
    }
    found
}

/// The Maven or Gradle build file, when the project has one.
fn build_configuration(root: &Path) -> Option<String> {
    for name in ["pom.xml", "build.gradle", "build.gradle.kts"] {
        if let Ok(contents) = fs::read_to_string(root.join(name)) {
            return Some(contents);
        }
    }
    None
}

fn invokes_build_tool(command: &str) -> bool {
    ["mvn", "mvnw", "maven", "gradle", "gradlew"]
        .iter()
        .any(|tool| line_matches(command, tool))
}

fn action_refs(document: &Value) -> Vec<String> {
    let mut refs = Vec::new();
    let Some(Value::Mapping(jobs)) = get(document, "jobs") else {
        return refs;
    };
    for (_, job) in jobs {
        let Some(Value::Sequence(steps)) = get(job, "steps") else {
            continue;
        };
        for step in steps {
            if let Some(Value::String(text)) = get(step, "uses") {
                refs.push(text.clone());
            }
        }
    }
    refs
}

/// A finding for a `uses:` reference that is not pinned to an immutable ref.
fn unpinned_violation(
    rel: &str,
    uses: &str,
    label: &str,
    line: Option<usize>,
    require_sha: bool,
) -> Violation {
    let message = if require_sha {
        format!("{label} is not pinned to a commit SHA: \"{uses}\"")
    } else {
        format!("{label} is not pinned: \"{uses}\" (use a version tag or a commit SHA)")
    };
    let violation =
        Violation::new("ci_actions", Severity::Warn, message).with_file(rel.to_string());
    match line {
        Some(line) => violation.with_file_line(rel.to_string(), line),
        None => violation,
    }
}

/// Hands out successive line numbers for repeated references.
#[derive(Default)]
struct Occurrences(HashMap<String, usize>);

impl Occurrences {
    fn line(&mut self, raw: &str, needle: &str) -> Option<usize> {
        let seen = self.0.entry(needle.to_string()).or_default();
        let line = raw
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(needle))
            .map(|(index, _)| index + 1)
            .nth(*seen);
        *seen += 1;
        line
    }
}

/// Reusable workflow references, which are `uses:` on the job itself.
fn reusable_workflow_refs(document: &Value) -> Vec<String> {
    let mut refs = Vec::new();
    let Some(Value::Mapping(jobs)) = get(document, "jobs") else {
        return refs;
    };
    for (_, job) in jobs {
        if let Some(Value::String(text)) = get(job, "uses") {
            refs.push(text.clone());
        }
    }
    refs
}

/// The action name and major version of a pinned `uses:` reference.
fn action_major(uses: &str) -> Option<(&str, u64)> {
    let (action, reference) = uses.trim().rsplit_once('@')?;
    let digits: String = reference
        .trim()
        .strip_prefix('v')?
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        return None;
    }
    Some((action, digits.parse().ok()?))
}

/// The SLSA generator's reusable workflows must be called by their release
/// tag: the provenance they sign names the builder by tag, and verification
/// rejects a SHA reference. OpenSSF Scorecard exempts them for that reason.
fn is_slsa_generator_release(uses: &str) -> bool {
    let Some((path, reference)) = uses.trim().split_once('@') else {
        return false;
    };
    path.starts_with("slsa-framework/slsa-github-generator/")
        && reference
            .strip_prefix('v')
            .is_some_and(|version| version.split('.').all(|part| part.parse::<u32>().is_ok()))
}

fn action_is_unpinned(uses: &str, require_sha: bool) -> bool {
    let uses = uses.trim();
    if uses.starts_with("./") || uses.starts_with("docker://") {
        return false;
    }
    let Some((action, reference)) = uses.rsplit_once('@') else {
        return true;
    };
    let reference = reference.trim();
    if require_sha {
        return !(reference.len() == 40
            && reference
                .chars()
                .all(|character| character.is_ascii_hexdigit()));
    }
    // `dtolnay/rust-toolchain` takes the toolchain itself as its ref, so
    // `@stable` (its documented usage) is a pin rather than a moving branch.
    if action.trim().eq_ignore_ascii_case("dtolnay/rust-toolchain")
        && is_toolchain_channel(reference)
    {
        return false;
    }
    if reference.len() >= 7
        && reference
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return false;
    }
    // Both `v1.2.3` and the plain `1.2.3` form are version tags.
    let version_tag = {
        let rest = reference.strip_prefix('v').unwrap_or(reference);
        rest.chars().next().is_some_and(|c| c.is_ascii_digit())
            && rest
                .chars()
                .all(|character| character.is_ascii_digit() || character == '.')
    };
    !version_tag
}

/// A rustup channel or a numeric toolchain version (`stable`, `1.80.0`).
fn is_toolchain_channel(reference: &str) -> bool {
    matches!(reference, "stable" | "beta" | "nightly")
        || (reference.chars().next().is_some_and(|c| c.is_ascii_digit())
            && reference
                .chars()
                .all(|character| character.is_ascii_digit() || character == '.'))
}

fn runner_labels(document: &Value) -> Vec<String> {
    let mut labels = Vec::new();
    let Some(Value::Mapping(jobs)) = get(document, "jobs") else {
        return labels;
    };
    for (_, job) in jobs {
        match get(job, "runs-on") {
            Some(Value::String(label)) => labels.push(label.clone()),
            Some(Value::Sequence(list)) => {
                for item in list {
                    if let Some(label) = item.as_str() {
                        labels.push(label.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    labels
}

#[cfg(test)]
mod slsa_tests {
    use super::is_slsa_generator_release;

    #[test]
    fn the_slsa_generator_is_pinned_by_its_release_tag() {
        assert!(is_slsa_generator_release(
            "slsa-framework/slsa-github-generator/.github/workflows/generator_generic_slsa3.yml@v2.1.0"
        ));
        assert!(!is_slsa_generator_release(
            "slsa-framework/slsa-github-generator/.github/workflows/generator_generic_slsa3.yml@main"
        ));
        assert!(!is_slsa_generator_release(
            "someone/slsa-github-generator/.github/workflows/x.yml@v2.1.0"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{action_is_unpinned, action_major, detect};

    #[test]
    fn comments_do_not_count_as_configured_tools() {
        let text =
            "          # shellcheck disable=SC2086 -- the fallback range adds git arguments.";
        assert!(detect(text).is_empty(), "{:?}", detect(text));
        assert!(detect("ruff check").contains("ruff"));
    }

    #[test]
    fn pinned_actions() {
        assert!(!action_is_unpinned("actions/checkout@v4", false));
        assert!(!action_is_unpinned("actions/checkout@4.1.7", false));
        assert!(!action_is_unpinned("actions/checkout@v4.1.7", false));
        assert!(!action_is_unpinned(
            "actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683",
            false
        ));
        assert!(!action_is_unpinned("./local-action", false));
        assert!(!action_is_unpinned("docker://alpine:3", false));
        assert!(action_is_unpinned("actions/checkout@main", false));
        assert!(action_is_unpinned("some/action", false));
        // The rust-toolchain action names the toolchain in its ref.
        assert!(!action_is_unpinned("dtolnay/rust-toolchain@stable", false));
        assert!(!action_is_unpinned("dtolnay/rust-toolchain@nightly", false));
        assert!(!action_is_unpinned("dtolnay/rust-toolchain@1.80.0", false));
        assert!(action_is_unpinned("dtolnay/rust-toolchain@master", false));
        // Other actions still need a version tag or a commit SHA.
        assert!(action_is_unpinned("some/action@stable", false));
    }

    #[test]
    fn sha_only_pins() {
        assert!(!action_is_unpinned(
            "actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683",
            true
        ));
        assert!(!action_is_unpinned("./local-action", true));
        assert!(!action_is_unpinned("docker://alpine:3", true));
        assert!(action_is_unpinned("actions/checkout@v4", true));
        assert!(action_is_unpinned("actions/checkout@11bd719", true));
        assert!(action_is_unpinned("dtolnay/rust-toolchain@stable", true));
    }

    #[test]
    fn action_majors() {
        assert_eq!(
            action_major("actions/checkout@v2"),
            Some(("actions/checkout", 2))
        );
        assert_eq!(
            action_major("actions/checkout@v4.1.7"),
            Some(("actions/checkout", 4))
        );
        assert_eq!(action_major("actions/checkout@main"), None);
        assert_eq!(action_major("./local-action"), None);
    }
}
