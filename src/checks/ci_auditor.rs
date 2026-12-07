//! CI workflow auditing: presence, triggers, steps and branch filters.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use serde_norway::Value;

use crate::checks::git_hook;
use crate::checks::token_scanner::{action_matches, is_comment_line, line_matches};
use crate::config::CiChecks;
use crate::report::{Severity, Violation};

/// Contexts an attacker controls in `pull_request` and `pull_request_target` runs.
const UNTRUSTED_CONTEXTS: &[&str] = &[
    "github.event.pull_request.title",
    "github.event.pull_request.body",
    "github.event.pull_request.head.ref",
    "github.event.pull_request.head.label",
    "github.event.pull_request.head.repo",
    "github.event.issue.title",
    "github.event.issue.body",
    "github.event.comment.body",
    "github.event.review.body",
    "github.event.commits[",
    "github.event.commits.",
    "github.event.head_commit.message",
    "github.event.head_commit.author",
    "github.event.pull_request.user.login",
    "github.event.issue.user.login",
    "github.event.review_comment.body",
    "github.event.workflow_run.head_branch",
    "github.event.discussion.title",
    "github.event.discussion.body",
    "github.event[",
    "github.head_ref",
];

pub struct Workflow {
    pub rel: String,
    pub raw: String,
    pub doc: Option<Value>,
}

pub fn workflow_files(root: &Path) -> Vec<PathBuf> {
    let dir = root.join(".github").join("workflows");
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let extension = path.extension().and_then(|value| value.to_str());
            if matches!(extension, Some("yml") | Some("yaml")) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

pub fn load_workflows(root: &Path) -> Vec<Workflow> {
    workflow_files(root)
        .into_iter()
        .map(|path| load(root, path))
        .collect()
}

/// Local action definitions a workflow runs with `uses: ./.github/actions/...`.
pub fn action_files(root: &Path) -> Vec<PathBuf> {
    let dir = root.join(".github").join("actions");
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let action = entry.path();
        if !action.is_dir() {
            continue;
        }
        for name in ["action.yml", "action.yaml"] {
            let path = action.join(name);
            if path.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

pub fn load_actions(root: &Path) -> Vec<Workflow> {
    action_files(root)
        .into_iter()
        .map(|path| load(root, path))
        .collect()
}

fn load(root: &Path, path: PathBuf) -> Workflow {
    let raw = fs::read_to_string(&path).unwrap_or_default();
    let doc = serde_norway::from_str::<Value>(&raw).ok();
    let rel = crate::report::display_path(path.strip_prefix(root).unwrap_or(&path));
    Workflow { rel, raw, doc }
}

/// The CI systems whose pipelines lintlint reads statically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiKind {
    Github,
    Gitlab,
    CircleCi,
}

/// One CI pipeline definition and the commands it runs.
pub struct CiSource {
    pub rel: String,
    pub kind: CiKind,
    pub raw: String,
    pub doc: Option<Value>,
}

impl CiSource {
    /// Every command the pipeline executes, as far as it can be read statically.
    pub fn commands(&self) -> Vec<String> {
        let Some(document) = &self.doc else {
            return Vec::new();
        };
        match self.kind {
            CiKind::Github => job_steps(document),
            CiKind::Gitlab => gitlab_scripts(document),
            CiKind::CircleCi => circleci_commands(document),
        }
    }
}

/// Whether the project has any readable CI pipeline.
pub fn has_ci(root: &Path) -> bool {
    !ci_sources(root).is_empty()
}

/// Every CI pipeline in the project: GitHub Actions, GitLab CI and CircleCI.
pub fn ci_sources(root: &Path) -> Vec<CiSource> {
    let mut sources: Vec<CiSource> = load_workflows(root)
        .into_iter()
        .map(|workflow| CiSource {
            rel: workflow.rel,
            kind: CiKind::Github,
            raw: workflow.raw,
            doc: workflow.doc,
        })
        .collect();

    for name in [
        ".gitlab-ci.yml",
        ".circleci/config.yml",
        ".circleci/config.yaml",
    ] {
        let path = root.join(name);
        if !path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(&path).unwrap_or_default();
        let doc = serde_norway::from_str::<Value>(&raw).ok();
        let kind = if name.starts_with(".circleci") {
            CiKind::CircleCi
        } else {
            CiKind::Gitlab
        };
        sources.push(CiSource {
            rel: name.to_string(),
            kind,
            raw,
            doc,
        });
    }

    sources
}

/// Every `script`, `before_script` and `after_script` command in a GitLab pipeline.
fn gitlab_scripts(document: &Value) -> Vec<String> {
    let mut scripts = Vec::new();
    collect_scripts(document, &mut scripts);
    scripts
}

fn collect_scripts(value: &Value, scripts: &mut Vec<String>) {
    match value {
        Value::Mapping(mapping) => {
            for (key, value) in mapping {
                if matches!(
                    key.as_str(),
                    Some("script" | "before_script" | "after_script")
                ) {
                    push_command(value, scripts);
                    continue;
                }
                collect_scripts(value, scripts);
            }
        }
        Value::Sequence(items) => {
            for item in items {
                collect_scripts(item, scripts);
            }
        }
        _ => {}
    }
}

fn push_command(value: &Value, scripts: &mut Vec<String>) {
    match value {
        Value::String(text) => scripts.push(text.clone()),
        Value::Sequence(items) => {
            for item in items {
                if let Value::String(text) = item {
                    scripts.push(text.clone());
                }
            }
        }
        _ => {}
    }
}

/// Every `run` step in a CircleCI configuration.
fn circleci_commands(document: &Value) -> Vec<String> {
    let mut commands = Vec::new();
    collect_run_steps(document, &mut commands);
    commands
}

fn collect_run_steps(value: &Value, commands: &mut Vec<String>) {
    match value {
        Value::Mapping(mapping) => {
            for (key, value) in mapping {
                if key.as_str() == Some("run") {
                    push_run_step(value, commands);
                    continue;
                }
                collect_run_steps(value, commands);
            }
        }
        Value::Sequence(items) => {
            for item in items {
                collect_run_steps(item, commands);
            }
        }
        _ => {}
    }
}

fn push_run_step(value: &Value, commands: &mut Vec<String>) {
    match value {
        Value::String(text) => commands.push(text.clone()),
        Value::Mapping(_) => {
            if let Some(Value::String(command)) = get(value, "command") {
                commands.push(command.clone());
            }
        }
        _ => {}
    }
}

pub fn check_ci_present(root: &Path) -> Vec<Violation> {
    let sources = ci_sources(root);
    if sources.is_empty() {
        return vec![Violation::new(
            "ci",
            Severity::Error,
            "Missing CI configuration: no .github/workflows/*.yml, .gitlab-ci.yml or .circleci/config.yml",
        )];
    }

    sources
        .iter()
        .filter(|source| source.doc.is_none())
        .map(|source| {
            Violation::new(
                "ci",
                Severity::Error,
                format!("Invalid YAML in {}", source.rel),
            )
            .with_file(source.rel.clone())
        })
        .collect()
}

pub fn check_triggers(root: &Path, required: &[String]) -> Vec<Violation> {
    let workflows = load_workflows(root);
    if workflows.is_empty() {
        return Vec::new();
    }

    let mut declared: Vec<String> = Vec::new();
    for workflow in &workflows {
        if let Some(doc) = &workflow.doc {
            declared.extend(workflow_triggers(doc));
        }
    }
    let declared: Vec<String> = declared
        .iter()
        .map(|value| value.to_ascii_lowercase())
        .collect();

    let fallback = workflows
        .first()
        .map(|workflow| workflow.rel.clone())
        .unwrap_or_default();

    let mut violations = Vec::new();
    for trigger in required {
        if !declared.contains(&trigger.to_ascii_lowercase()) {
            violations.push(
                Violation::new(
                    "ci_triggers",
                    Severity::Warn,
                    format!("Missing CI workflow trigger: \"{trigger}\""),
                )
                .with_file(fallback.clone()),
            );
        }
    }
    violations
}

pub fn check_steps(root: &Path, required: &[String]) -> Vec<Violation> {
    let sources = ci_sources(root);
    if sources.is_empty() {
        return Vec::new();
    }

    let mut commands: Vec<String> = Vec::new();
    for source in &sources {
        commands.extend(source.commands());
    }
    // CI that runs the hook manager also runs every configured hook, so a
    // required step such as "cargo clippy" is satisfied by the hook entry.
    if crate::checks::parity::runs_hook_manager(&commands) {
        commands.extend(crate::checks::parity::hook_commands(root));
    }
    let fallback = sources
        .first()
        .map(|source| source.rel.clone())
        .unwrap_or_default();

    let mut violations = Vec::new();
    for step in required {
        if commands.iter().any(|command| runs_command(command, step)) {
            continue;
        }

        let mut commented: Option<(String, usize)> = None;
        for source in sources
            .iter()
            .filter(|source| source.kind == CiKind::Github)
        {
            for (index, line) in source.raw.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with('#') && line_matches(trimmed, step) {
                    commented = Some((source.rel.clone(), index + 1));
                    break;
                }
            }
            if commented.is_some() {
                break;
            }
        }

        violations.push(match commented {
            Some((file, line)) => Violation::new(
                "ci_steps",
                Severity::Error,
                format!("Required CI step \"{step}\" is commented out"),
            )
            .with_file_line(file, line),
            None => Violation::new(
                "ci_steps",
                Severity::Error,
                format!("Missing required CI step: \"{step}\""),
            )
            .with_file(fallback.clone())
            .with_hint(format!("add a CI step that runs: {step}")),
        });
    }
    violations
}

/// Whether a CI command actually runs `step`, matched as whole words per line.
/// A step merely *named* after the tool, or a similar command such as
/// `ruff-format`, does not satisfy the requirement. Known action identifiers
/// count as the tool they run (`aquasecurity/trivy-action` satisfies `trivy`).
pub(crate) fn runs_command(command: &str, step: &str) -> bool {
    command.lines().any(|line| {
        // A commented-out line never runs, so it satisfies no requirement.
        !is_comment_line(line) && (line_matches(line, step) || action_matches(line, step))
    })
}

/// Warn when a workflow filters on branches that no local ref contains.
pub fn check_branch_filters(root: &Path) -> Vec<Violation> {
    let workflows = load_workflows(root);
    if workflows.is_empty() {
        return Vec::new();
    }
    let Some(branches) = git_hook::local_branches(root) else {
        return Vec::new();
    };

    let mut violations = Vec::new();
    for workflow in &workflows {
        let Some(doc) = &workflow.doc else {
            continue;
        };
        for (trigger, patterns) in branch_filters(doc) {
            if patterns.is_empty() {
                continue;
            }
            let any_exists = patterns
                .iter()
                .any(|pattern| branches.iter().any(|branch| glob_match(pattern, branch)));
            if !any_exists {
                violations.push(
                    Violation::new(
                        "ci_branches",
                        Severity::Warn,
                        format!(
                            "CI workflow trigger \"{trigger}\" filters on branches that do not exist locally: {} (existing: {})",
                            patterns.join(", "),
                            branches.join(", ")
                        ),
                    )
                    .with_file(workflow.rel.clone()),
                );
            }
        }
    }
    violations
}

/// Structural validation of the things GitHub rejects: no trigger, no runner,
/// no steps.
pub fn check_workflow_structure(root: &Path) -> Vec<Violation> {
    let mut violations = Vec::new();

    for workflow in load_workflows(root) {
        let Some(document) = &workflow.doc else {
            continue;
        };
        let rel = workflow.rel.clone();

        if workflow_triggers(document).is_empty() {
            violations.push(
                Violation::new(
                    "ci_workflow",
                    Severity::Error,
                    "Workflow has no `on:` trigger and never runs",
                )
                .with_file(rel.clone()),
            );
        }

        let Some(Value::Mapping(jobs)) = get(document, "jobs") else {
            violations.push(
                Violation::new("ci_workflow", Severity::Error, "Workflow defines no jobs")
                    .with_file(rel.clone()),
            );
            continue;
        };

        for (name, job) in jobs {
            let name = name.as_str().unwrap_or("job");
            if get(job, "uses").is_some() {
                continue;
            }
            if get(job, "runs-on").is_none() {
                violations.push(
                    Violation::new(
                        "ci_workflow",
                        Severity::Error,
                        format!("CI job \"{name}\" does not set `runs-on`"),
                    )
                    .with_file(rel.clone()),
                );
            }
            match get(job, "steps") {
                Some(Value::Sequence(steps)) if !steps.is_empty() => {}
                _ => violations.push(
                    Violation::new(
                        "ci_workflow",
                        Severity::Error,
                        format!("CI job \"{name}\" defines no steps"),
                    )
                    .with_file(rel.clone()),
                ),
            }
        }
    }

    dedup(violations)
}

/// Security and robustness checks for GitHub Actions workflows.
pub fn check_security(root: &Path, ci: &CiChecks) -> Vec<Violation> {
    let mut violations = Vec::new();

    for workflow in load_workflows(root) {
        let Some(document) = &workflow.doc else {
            continue;
        };
        let rel = workflow.rel.clone();
        let triggers: Vec<String> = workflow_triggers(document)
            .iter()
            .map(|trigger| trigger.to_ascii_lowercase())
            .collect();

        if ci.require_permissions {
            match get(document, "permissions") {
                // Every job declaring its own block is stricter than a
                // workflow-level default, so it satisfies the check.
                None if jobs_declare_permissions(document) => {}
                None => violations.push(
                    Violation::new(
                        "ci_permissions",
                        Severity::Warn,
                        "Workflow does not declare `permissions`: add a least-privilege block such as `permissions: contents: read`",
                    )
                    .with_file(rel.clone()),
                ),
                Some(permissions) => {
                    if permissions_are_broad(permissions) {
                        let violation = Violation::new(
                            "ci_permissions",
                            Severity::Warn,
                            "Workflow grants broad permissions: prefer a least-privilege `permissions` block",
                        );
                        violations.push(match line_of(&workflow.raw, "permissions") {
                            Some(line) => violation.with_file_line(rel.clone(), line),
                            None => violation.with_file(rel.clone()),
                        });
                    }
                }
            }
        }

        if ci.forbid_pull_request_target
            && triggers
                .iter()
                .any(|trigger| trigger == "pull_request_target")
        {
            // Each untrusted context is its own finding, so annotating one
            // line does not hide the others.
            for line in pull_request_target_risks(&workflow.raw) {
                violations.push(
                    Violation::new(
                        "ci_pull_request_target",
                        Severity::Error,
                        "Workflow runs under `pull_request_target` and reads data from the pull request head: untrusted code would run with repository secrets",
                    )
                    .with_file_line(rel.clone(), line),
                );
            }
        }

        if ci.forbid_untrusted_expressions {
            let mut reported: BTreeSet<Option<usize>> = BTreeSet::new();
            // The same script can appear in several jobs; each occurrence maps
            // to its own line instead of all of them collapsing onto the first.
            let mut seen: HashMap<String, usize> = HashMap::new();
            for script in run_scripts(document) {
                for line in script.lines() {
                    // An interpolated context inside a comment is inert.
                    if is_comment_line(line)
                        || !UNTRUSTED_CONTEXTS
                            .iter()
                            .any(|context| line.contains(context))
                    {
                        continue;
                    }
                    let needle = line.trim().to_string();
                    let occurrence = seen.entry(needle.clone()).or_insert(0);
                    let number = nth_line_of(&workflow.raw, &needle, *occurrence);
                    *occurrence += 1;
                    if !reported.insert(number) {
                        continue;
                    }
                    let violation = Violation::new(
                        "ci_injection",
                        Severity::Error,
                        "Workflow `run` script interpolates attacker-controlled `github.event` data: pass it through an `env` variable instead",
                    );
                    violations.push(match number {
                        Some(line) => violation.with_file_line(rel.clone(), line),
                        None => violation.with_file(rel.clone()),
                    });
                }
            }
        }

        if ci.require_timeout_minutes || ci.max_job_timeout_minutes.is_some() {
            for (name, job) in jobs(document) {
                if get(job, "uses").is_some() {
                    continue;
                }
                let Some(timeout) = get(job, "timeout-minutes") else {
                    if ci.require_timeout_minutes {
                        violations.push(
                            Violation::new(
                                "ci_timeout",
                                Severity::Warn,
                                format!("CI job \"{name}\" does not set `timeout-minutes`"),
                            )
                            .with_file(rel.clone()),
                        );
                    }
                    continue;
                };
                if let (Some(max), Some(minutes)) = (ci.max_job_timeout_minutes, timeout.as_u64()) {
                    if minutes > u64::from(max) {
                        violations.push(
                            Violation::new(
                                "ci_timeout",
                                Severity::Warn,
                                format!(
                                    "CI job \"{name}\" sets `timeout-minutes: {minutes}`, above the {max} minute bound"
                                ),
                            )
                            .with_file(rel.clone()),
                        );
                    }
                }
            }
        }

        if ci.forbid_continue_on_error {
            for (job_name, job) in jobs(document) {
                if is_true(get(job, "continue-on-error")) {
                    violations.push(
                        Violation::new(
                            "ci_continue_on_error",
                            Severity::Warn,
                            format!(
                                "CI job \"{job_name}\" ignores failures with `continue-on-error`"
                            ),
                        )
                        .with_file(rel.clone()),
                    );
                }
                let Some(Value::Sequence(steps)) = get(job, "steps") else {
                    continue;
                };
                for (index, step) in steps.iter().enumerate() {
                    if !is_true(get(step, "continue-on-error")) {
                        continue;
                    }
                    violations.push(
                        Violation::new(
                            "ci_continue_on_error",
                            Severity::Warn,
                            format!(
                                "CI step \"{}\" in job \"{job_name}\" ignores failures with `continue-on-error`",
                                step_label(step, index)
                            ),
                        )
                        .with_file(rel.clone()),
                    );
                }
            }
        }

        if !ci.require_matrix_dimensions.is_empty() {
            let mut covered: BTreeSet<String> = BTreeSet::new();
            let mut combined = false;
            for (_, job) in jobs(document) {
                let keys = matrix_keys(job);
                for key in &keys {
                    covered.insert(key.clone());
                }
                if ci
                    .require_matrix_dimensions
                    .iter()
                    .all(|dimension| keys.contains(dimension))
                {
                    combined = true;
                }
            }
            if !combined {
                let missing: Vec<&str> = ci
                    .require_matrix_dimensions
                    .iter()
                    .filter(|dimension| !covered.contains(*dimension))
                    .map(String::as_str)
                    .collect();
                let message = if missing.is_empty() {
                    format!(
                        "No CI job defines a matrix combining all required dimensions: {}",
                        ci.require_matrix_dimensions.join(", ")
                    )
                } else {
                    format!(
                        "CI matrix does not cover required dimension(s): {}",
                        missing.join(", ")
                    )
                };
                violations.push(
                    Violation::new("ci_matrix", Severity::Warn, message).with_file(rel.clone()),
                );
            }
        }

        let push_or_pull_request = triggers.iter().any(|trigger| trigger == "push")
            || triggers.iter().any(|trigger| trigger == "pull_request");
        if ci.require_concurrency && push_or_pull_request && get(document, "concurrency").is_none()
        {
            violations.push(
                Violation::new(
                    "ci_concurrency",
                    Severity::Warn,
                    "Workflow has no `concurrency` group: superseded runs are not cancelled",
                )
                .with_file(rel.clone()),
            );
        }

        // A deployment must finish; cancelling it halfway is worse than
        // running the next one after it, so a deploy workflow is never asked
        // to cancel superseded runs.
        if ci.require_concurrency_cancel {
            if push_or_pull_request && !concurrency_cancels(document) && !deploys(document, ci) {
                violations.push(
                    Violation::new(
                        "ci_concurrency",
                        Severity::Warn,
                        "Workflow does not cancel superseded runs: add `concurrency` with `cancel-in-progress: true`",
                    )
                    .with_file(rel.clone()),
                );
            }
            if push_or_pull_request && concurrency_cancels(document) && deploys(document, ci) {
                violations.push(
                    Violation::new(
                        "ci_concurrency",
                        Severity::Warn,
                        "Deployment workflow cancels in-flight runs: set `cancel-in-progress: false` so a deploy finishes before the next one starts",
                    )
                    .with_file(rel.clone()),
                );
            }
        }
    }

    dedup(violations)
}

/// `concurrency.cancel-in-progress` is true.
fn concurrency_cancels(document: &Value) -> bool {
    get(document, "concurrency")
        .is_some_and(|concurrency| is_true(get(concurrency, "cancel-in-progress")))
}

/// Actions that deploy or publish, which must queue rather than cancel.
const DEPLOY_ACTIONS: &[&str] = &[
    "actions/deploy-pages",
    "peaceiris/actions-gh-pages",
    "pypa/gh-action-pypi-publish",
    "softprops/action-gh-release",
    "docker/build-push-action",
    "aws-actions/amazon-ecs-deploy-task-definition",
    "azure/webapps-deploy",
    "cloudflare/wrangler-action",
];

/// Commands that deploy or publish.
const DEPLOY_COMMANDS: &[&str] = &[
    "cargo publish",
    "docker push",
    "gh release create",
    "gradle publish",
    "mvn deploy",
    "npm publish",
    "twine upload",
];

/// Whether a workflow publishes or deploys. Cancelling an in-flight
/// deployment can leave a half-published release, so these workflows queue.
/// `[profiles.<name>.ci]` can extend both lists for stack-specific steps.
fn deploys(document: &Value, ci: &CiChecks) -> bool {
    let actions = || {
        DEPLOY_ACTIONS
            .iter()
            .copied()
            .chain(ci.deploy_actions.iter().map(String::as_str))
    };
    let commands = || {
        DEPLOY_COMMANDS
            .iter()
            .copied()
            .chain(ci.deploy_commands.iter().map(String::as_str))
    };
    match document {
        Value::Mapping(mapping) => mapping.iter().any(|(key, value)| {
            let key = key.as_str().unwrap_or_default();
            if key == "environment" && matches!(value, Value::String(_) | Value::Mapping(_)) {
                return true;
            }
            if key == "permissions"
                && get(value, "pages").is_some_and(|pages| pages.as_str() == Some("write"))
            {
                return true;
            }
            if key == "uses"
                && value.as_str().is_some_and(|uses| {
                    let uses = uses.trim();
                    actions().any(|action| uses.starts_with(action))
                })
            {
                return true;
            }
            if key == "run"
                && value
                    .as_str()
                    .is_some_and(|run| commands().any(|command| runs_command(run, command)))
            {
                return true;
            }
            deploys(value, ci)
        }),
        Value::Sequence(items) => items.iter().any(|item| deploys(item, ci)),
        _ => false,
    }
}

/// A cache step or a setup action's `cache:` input is configured, in a
/// workflow or in a local action the workflow runs.
pub fn check_caching(root: &Path) -> Vec<Violation> {
    const MARKERS: &[&str] = &["actions/cache", "rust-cache", "cache:"];
    for workflow in load_workflows(root).into_iter().chain(load_actions(root)) {
        for line in workflow.raw.lines() {
            if is_comment_line(line) {
                continue;
            }
            if MARKERS.iter().any(|marker| line.contains(marker)) {
                return Vec::new();
            }
        }
    }
    vec![
        Violation::new(
            "ci_caching",
            Severity::Warn,
            "CI does not cache dependencies or build output: add `cache: \"uv\"`, `Swatinem/rust-cache` or `actions/cache`",
        )
        .with_hint("cache the package manager and build directories"),
    ]
}

/// Release artefacts carry a build-provenance attestation (SLSA).
pub fn check_provenance(root: &Path) -> Vec<Violation> {
    const MARKERS: &[&str] = &[
        "attest-build-provenance",
        "slsa-github-generator",
        "actions/attest",
        "attestations:",
    ];
    for workflow in load_workflows(root) {
        for line in workflow.raw.lines() {
            if is_comment_line(line) {
                continue;
            }
            if MARKERS.iter().any(|marker| line.contains(marker)) {
                return Vec::new();
            }
        }
    }
    vec![
        Violation::new(
            "slsa_provenance",
            Severity::Warn,
            "No workflow attests build provenance: add `actions/attest-build-provenance` or the SLSA generator",
        )
        .with_hint("attest release artefacts from the release workflow"),
    ]
}

/// Every command the project runs in CI, including the steps of the local
/// composite actions its workflows call.
fn ci_commands(root: &Path) -> Vec<String> {
    let mut commands: Vec<String> = ci_sources(root)
        .into_iter()
        .flat_map(|source| source.commands())
        .collect();
    for action in load_actions(root) {
        if let Some(document) = &action.doc {
            commands.extend(action_commands(document));
        }
    }
    commands
}

/// The `run` scripts of a composite action's steps.
fn action_commands(document: &Value) -> Vec<String> {
    let mut commands = Vec::new();
    let Some(Value::Sequence(steps)) = get(document, "runs").and_then(|runs| get(runs, "steps"))
    else {
        return commands;
    };
    for step in steps {
        if let Some(Value::String(script)) = get(step, "run") {
            commands.push(script.clone());
        }
    }
    commands
}

/// CI installs dependencies from a frozen lockfile, directly or in a local
/// composite action.
pub fn check_hermetic_builds(root: &Path) -> Vec<Violation> {
    const FLAGS: &[&str] = &[
        "--frozen",
        "--locked",
        "--frozen-lockfile",
        "--no-update",
        "npm ci",
    ];
    // Go verifies every module against `go.sum` and, since Go 1.16, refuses
    // to update it during a build (`-mod=readonly`), so a Go build is frozen
    // without a flag.
    let go_module = root.join("go.sum").is_file();
    for command in ci_commands(root) {
        for line in command.lines() {
            if is_comment_line(line) {
                continue;
            }
            if FLAGS.iter().any(|flag| line.contains(flag)) || (go_module && runs_go_build(line)) {
                return Vec::new();
            }
        }
    }
    vec![
        Violation::new(
            "hermetic_build",
            Severity::Warn,
            "CI installs dependencies without freezing the lockfile: add `uv sync --frozen`, `cargo build --locked` or `pnpm install --frozen-lockfile`",
        )
        .with_hint("freeze installs so a build cannot resolve new dependencies"),
    ]
}

/// Whether a CI line builds or tests Go modules.
fn runs_go_build(line: &str) -> bool {
    ["go build", "go test", "go install", "go vet", "goreleaser"]
        .iter()
        .any(|command| line_matches(line, command))
}

/// A single CI job runs on Ubuntu, macOS and Windows.
pub fn check_os_matrix(root: &Path) -> Vec<Violation> {
    for workflow in load_workflows(root) {
        let Some(document) = &workflow.doc else {
            continue;
        };
        for (_, job) in jobs(document) {
            let values = matrix_os_values(job);
            if ["ubuntu", "macos", "windows"]
                .iter()
                .all(|os| values.iter().any(|value| value.contains(os)))
            {
                return Vec::new();
            }
        }
    }

    vec![Violation::new(
        "ci_os_matrix",
        Severity::Warn,
        "CI matrix does not include a full multi-OS dimension (ubuntu-latest, macos-latest, windows-latest)",
    )]
}

fn matrix_os_values(job: &Value) -> Vec<String> {
    let mut values = Vec::new();
    let Some(strategy) = get(job, "strategy") else {
        return values;
    };
    let Some(Value::Mapping(matrix)) = get(strategy, "matrix") else {
        return values;
    };
    for (key, value) in matrix {
        match key.as_str().unwrap_or_default() {
            "os" => collect_os_values(value, &mut values),
            "include" => {
                if let Value::Sequence(entries) = value {
                    for entry in entries {
                        if let Some(os) = get(entry, "os") {
                            collect_os_values(os, &mut values);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    values
        .into_iter()
        .map(|value| value.to_ascii_lowercase())
        .collect()
}

fn collect_os_values(value: &Value, values: &mut Vec<String>) {
    match value {
        Value::String(value) => values.push(value.clone()),
        Value::Sequence(items) => {
            for item in items {
                if let Some(item) = item.as_str() {
                    values.push(item.to_string());
                }
            }
        }
        _ => {}
    }
}

fn jobs(document: &Value) -> Vec<(&str, &Value)> {
    let mut list = Vec::new();
    let Some(Value::Mapping(mapping)) = get(document, "jobs") else {
        return list;
    };
    for (name, job) in mapping {
        list.push((name.as_str().unwrap_or("job"), job));
    }
    list
}

fn run_scripts(document: &Value) -> Vec<String> {
    let mut scripts = Vec::new();
    for (_, job) in jobs(document) {
        let Some(Value::Sequence(steps)) = get(job, "steps") else {
            continue;
        };
        for step in steps {
            if let Some(Value::String(script)) = get(step, "run") {
                scripts.push(script.clone());
            }
            // `actions/github-script` executes its `script:` input, where an
            // interpolated event context is just as dangerous as in `run:`.
            let uses = get(step, "uses")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if uses.starts_with("actions/github-script") {
                if let Some(Value::String(script)) =
                    get(step, "with").and_then(|with| get(with, "script"))
                {
                    scripts.push(script.clone());
                }
            }
        }
    }
    scripts
}

fn matrix_keys(job: &Value) -> Vec<String> {
    let mut keys = BTreeSet::new();
    let Some(strategy) = get(job, "strategy") else {
        return Vec::new();
    };
    let Some(Value::Mapping(matrix)) = get(strategy, "matrix") else {
        return Vec::new();
    };

    for (key, value) in matrix {
        let Some(name) = key.as_str() else {
            continue;
        };
        match name {
            "include" => {
                if let Value::Sequence(entries) = value {
                    for entry in entries {
                        if let Value::Mapping(fields) = entry {
                            for (field, _) in fields {
                                if let Some(field) = field.as_str() {
                                    keys.insert(field.to_string());
                                }
                            }
                        }
                    }
                }
            }
            "exclude" => {}
            name => {
                keys.insert(name.to_string());
            }
        }
    }

    keys.into_iter().collect()
}

fn step_label(step: &Value, index: usize) -> String {
    for key in ["name", "id", "uses"] {
        if let Some(Value::String(text)) = get(step, key) {
            return text.clone();
        }
    }
    format!("#{}", index + 1)
}

fn is_true(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn jobs_declare_permissions(document: &Value) -> bool {
    let Some(Value::Mapping(jobs)) = get(document, "jobs") else {
        return false;
    };
    !jobs.is_empty()
        && jobs
            .iter()
            .all(|(_, job)| get(job, "permissions").is_some())
}

fn permissions_are_broad(value: &Value) -> bool {
    match value {
        Value::String(text) => text.trim().eq_ignore_ascii_case("write-all"),
        Value::Mapping(mapping) => mapping.iter().any(|(key, value)| {
            key.as_str() == Some("*")
                && matches!(value, Value::String(text) if text.eq_ignore_ascii_case("write"))
        }),
        _ => false,
    }
}

/// Contexts that name the pull request head: checking it out or reading it
/// outside an `env:` mapping runs or interpolates untrusted code with the
/// base repository's secrets. A SHA is safe to echo, so it is only listed
/// here, not among the injection contexts.
const PULL_REQUEST_HEAD_CONTEXTS: &[&str] =
    &["github.event.pull_request.head.sha", "github.head_ref"];

/// Lines of a `pull_request_target` workflow that bring pull request data
/// into the job. A value bound in an `env:` mapping is the documented safe
/// pattern: the shell receives it as data, never as workflow syntax, so
/// scorecard's PR title check is not reported, while `ref: ${{
/// github.event.pull_request.head.sha }}` on a checkout is.
fn pull_request_target_risks(raw: &str) -> impl Iterator<Item = usize> + '_ {
    let mut env_indent: Option<usize> = None;
    raw.lines().enumerate().filter_map(move |(index, line)| {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if let Some(block) = env_indent {
            if trimmed.is_empty() || indent > block {
                return None;
            }
            env_indent = None;
        }
        let key = trimmed.trim_start_matches("- ");
        if key == "env:" || key.starts_with("env: #") {
            env_indent = Some(indent + (trimmed.len() - key.len()));
            return None;
        }
        (!is_comment_line(line)
            && UNTRUSTED_CONTEXTS
                .iter()
                .chain(PULL_REQUEST_HEAD_CONTEXTS)
                .any(|context| line.contains(context)))
        .then_some(index + 1)
    })
}

fn line_of(contents: &str, needle: &str) -> Option<usize> {
    contents
        .lines()
        .position(|line| line.contains(needle))
        .map(|index| index + 1)
}

/// Line of the `occurrence`-th line containing `needle`, counting from zero.
fn nth_line_of(contents: &str, needle: &str, occurrence: usize) -> Option<usize> {
    contents
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(needle))
        .nth(occurrence)
        .map(|(index, _)| index + 1)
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

pub fn workflow_triggers(doc: &Value) -> Vec<String> {
    let Value::Mapping(mapping) = doc else {
        return Vec::new();
    };
    let Some(on) = on_key(mapping) else {
        return Vec::new();
    };

    let mut triggers = Vec::new();
    match on {
        Value::String(name) => triggers.push(name.clone()),
        Value::Sequence(sequence) => {
            for item in sequence {
                if let Some(name) = item.as_str() {
                    triggers.push(name.to_string());
                }
            }
        }
        Value::Mapping(mapping) => {
            for key in mapping.keys() {
                if let Some(name) = key.as_str() {
                    triggers.push(name.to_string());
                }
            }
        }
        _ => {}
    }
    triggers
}

fn branch_filters(doc: &Value) -> Vec<(String, Vec<String>)> {
    let mut filters = Vec::new();
    let Value::Mapping(mapping) = doc else {
        return filters;
    };
    let Some(Value::Mapping(on)) = on_key(mapping) else {
        return filters;
    };

    for (key, value) in on.iter() {
        let Some(trigger) = key.as_str() else {
            continue;
        };
        if trigger != "push" && trigger != "pull_request" {
            continue;
        }
        let Value::Mapping(config) = value else {
            continue;
        };
        if let Some(Value::Sequence(patterns)) = config
            .iter()
            .find(|(key, _)| key.as_str() == Some("branches"))
            .map(|(_, value)| value)
        {
            let list: Vec<String> = patterns
                .iter()
                .filter_map(|pattern| pattern.as_str().map(|value| value.to_string()))
                .collect();
            filters.push((trigger.to_string(), list));
        }
    }
    filters
}

pub(crate) fn on_key(mapping: &serde_norway::Mapping) -> Option<&Value> {
    for (key, value) in mapping.iter() {
        let is_on = match key {
            Value::String(name) => name == "on",
            Value::Bool(flag) => *flag,
            _ => false,
        };
        if is_on {
            return Some(value);
        }
    }
    None
}

pub(crate) fn job_steps(doc: &Value) -> Vec<String> {
    let mut steps = Vec::new();
    let Some(Value::Mapping(jobs)) = get(doc, "jobs") else {
        return steps;
    };
    for (_, job) in jobs {
        let Some(Value::Sequence(list)) = get(job, "steps") else {
            continue;
        };
        for step in list {
            // Step `name` values are labels, not commands: a step named after
            // a tool does not run it.
            for key in ["run", "uses"] {
                if let Some(Value::String(text)) = get(step, key) {
                    steps.push(text.clone());
                }
            }
        }
    }
    steps
}

pub(crate) fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Mapping(mapping) => mapping
            .iter()
            .find(|(candidate, _)| candidate.as_str() == Some(key))
            .map(|(_, value)| value),
        _ => None,
    }
}

/// Minimal glob matcher for git branch and ignore patterns: `*`, `**` and `?`.
pub(crate) fn glob_match(pattern: &str, text: &str) -> bool {
    match_glob(pattern.as_bytes(), text.as_bytes())
}

fn match_glob(pattern: &[u8], text: &[u8]) -> bool {
    let Some(&head) = pattern.first() else {
        return text.is_empty();
    };
    match head {
        b'*' => {
            let rest = &pattern[1..];
            if rest.first() == Some(&b'*') {
                let rest = &rest[1..];
                (0..=text.len()).any(|index| match_glob(rest, &text[index..]))
            } else {
                for index in 0..=text.len() {
                    if match_glob(rest, &text[index..]) {
                        return true;
                    }
                    if text.get(index) == Some(&b'/') {
                        break;
                    }
                }
                false
            }
        }
        b'?' => !text.is_empty() && text[0] != b'/' && match_glob(&pattern[1..], &text[1..]),
        literal => !text.is_empty() && text[0] == literal && match_glob(&pattern[1..], &text[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        check_caching, check_hermetic_builds, check_os_matrix, check_provenance, check_security,
        glob_match, pull_request_target_risks, runs_command,
    };
    use crate::config::CiChecks;
    use std::fs;

    #[test]
    fn enterprise_gates_read_the_workflow() {
        let dir = std::env::temp_dir().join(format!("lintlint-enterprise-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let workflows = dir.join(".github").join("workflows");
        fs::create_dir_all(&workflows).unwrap();
        let workflow = workflows.join("release.yml");
        fs::write(
            &workflow,
            "on: push\npermissions:\n  contents: read\nconcurrency:\n  group: release\n  cancel-in-progress: true\njobs:\n  build:\n    runs-on: ubuntu-latest\n    timeout-minutes: 10\n    steps:\n      - uses: actions/setup-python@v5\n        with:\n          cache: uv\n      - run: uv sync --frozen\n      - uses: actions/attest-build-provenance@v2\n",
        )
        .unwrap();

        assert!(check_caching(&dir).is_empty());
        assert!(check_hermetic_builds(&dir).is_empty());
        assert!(check_provenance(&dir).is_empty());

        let ci = CiChecks {
            require_timeout_minutes: true,
            max_job_timeout_minutes: Some(5),
            require_concurrency_cancel: true,
            ..CiChecks::default()
        };
        let messages: Vec<String> = check_security(&dir, &ci)
            .into_iter()
            .map(|violation| violation.message)
            .collect();
        assert!(
            messages
                .iter()
                .any(|message| message.contains("above the 5 minute bound")),
            "{messages:?}"
        );

        fs::write(
            &workflow,
            "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo build\n",
        )
        .unwrap();
        assert_eq!(check_caching(&dir).len(), 1);
        assert_eq!(check_hermetic_builds(&dir).len(), 1);
        assert_eq!(check_provenance(&dir).len(), 1);
        assert!(
            check_security(&dir, &ci).iter().any(|violation| violation
                .message
                .contains("does not cancel superseded runs")),
            "the cancel check did not fire"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deployment_workflows_queue_instead_of_cancelling() {
        let dir = std::env::temp_dir().join(format!("lintlint-deploy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let workflows = dir.join(".github").join("workflows");
        fs::create_dir_all(&workflows).unwrap();
        fs::write(
            workflows.join("pages.yml"),
            "on:\n  push:\n    branches: [main]\npermissions:\n  contents: read\n  pages: write\n  id-token: write\nconcurrency:\n  group: pages\n  cancel-in-progress: false\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n    environment:\n      name: github-pages\n    steps:\n      - uses: actions/deploy-pages@v4\n",
        )
        .unwrap();
        fs::write(
            workflows.join("ci.yml"),
            "on:\n  push:\nconcurrency:\n  group: ci\n  cancel-in-progress: false\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo test\n",
        )
        .unwrap();
        fs::write(
            workflows.join("custom.yml"),
            "on:\n  push:\nconcurrency:\n  group: custom\n  cancel-in-progress: false\njobs:\n  ship:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: acme/deploy-widget@v1\n",
        )
        .unwrap();
        fs::write(
            workflows.join("ship.yml"),
            "on:\n  push:\nconcurrency:\n  group: ship\n  cancel-in-progress: false\njobs:\n  ship:\n    runs-on: ubuntu-latest\n    steps:\n      - run: just ship\n",
        )
        .unwrap();

        let ci = CiChecks {
            require_concurrency_cancel: true,
            deploy_actions: vec!["acme/deploy-widget".to_string()],
            deploy_commands: vec!["just ship".to_string()],
            ..CiChecks::default()
        };
        let cancels: Vec<String> = check_security(&dir, &ci)
            .into_iter()
            .filter(|violation| {
                violation
                    .message
                    .contains("does not cancel superseded runs")
            })
            .map(|violation| violation.file.unwrap_or_default())
            .collect();
        assert_eq!(
            cancels.len(),
            1,
            "only the test workflow should be asked to cancel: {cancels:?}"
        );
        assert!(cancels[0].ends_with("ci.yml"), "{cancels:?}");

        // The configured action is what exempts the custom workflow.
        let without = CiChecks {
            require_concurrency_cancel: true,
            ..CiChecks::default()
        };
        let custom: Vec<String> = check_security(&dir, &without)
            .into_iter()
            .filter(|violation| {
                violation
                    .message
                    .contains("does not cancel superseded runs")
            })
            .map(|violation| violation.file.unwrap_or_default())
            .collect();
        assert!(
            custom.iter().any(|file| file.ends_with("custom.yml")),
            "{custom:?}"
        );
        assert!(
            custom.iter().any(|file| file.ends_with("ship.yml")),
            "{custom:?}"
        );

        // A deploy that cancels in-flight runs is the opposite problem: the
        // release may be left half-published.
        fs::write(
            workflows.join("release.yml"),
            "on:\n  push:\nconcurrency:\n  group: release\n  cancel-in-progress: true\njobs:\n  publish:\n    runs-on: ubuntu-latest\n    environment: pypi\n    steps:\n      - run: cargo publish\n",
        )
        .unwrap();
        let deploying: Vec<String> = check_security(&dir, &ci)
            .into_iter()
            .filter(|violation| {
                violation
                    .message
                    .contains("Deployment workflow cancels in-flight runs")
            })
            .map(|violation| violation.file.unwrap_or_default())
            .collect();
        assert_eq!(deploying, vec![".github/workflows/release.yml".to_string()]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn comments_do_not_satisfy_a_required_step() {
        assert!(runs_command("uv run ruff check .", "ruff check"));
        assert!(!runs_command("          # ruff check --all", "ruff check"));
        assert!(!runs_command("# cargo audit", "cargo audit"));
    }

    #[test]
    fn commented_untrusted_contexts_are_inert() {
        let raw = "run: |\n  # echo ${{ github.event.pull_request.title }}\n  echo hi\n";
        assert_eq!(pull_request_target_risks(raw).count(), 0);
    }

    #[test]
    fn pull_request_target_reads_head_data_only_outside_env() {
        // Scorecard's PR verifier: base checkout, title bound in `env:`.
        let safe = "steps:\n  - uses: actions/checkout@abc\n    with:\n      ref: ${{ github.base_ref }}\n  - name: Verify\n    env:\n      PR_TITLE: ${{ github.event.pull_request.title }}\n    run: ./verify.sh \"$PR_TITLE\"\n";
        assert_eq!(pull_request_target_risks(safe).count(), 0);

        // Checking out the head runs the pull request's code with secrets.
        let checkout = "steps:\n  - uses: actions/checkout@abc\n    with:\n      ref: ${{ github.event.pull_request.head.sha }}\n";
        assert_eq!(
            pull_request_target_risks(checkout).collect::<Vec<_>>(),
            vec![4]
        );

        // Interpolated into a script, the title is still reported.
        let inline = "steps:\n  - env:\n      A: b\n    run: echo \"${{ github.event.pull_request.title }}\"\n";
        assert_eq!(
            pull_request_target_risks(inline).collect::<Vec<_>>(),
            vec![4]
        );
    }

    #[test]
    fn branch_globs() {
        assert!(glob_match("main", "main"));
        assert!(glob_match("release/*", "release/1.0"));
        assert!(!glob_match("release/*", "release/1.0/hotfix"));
        assert!(glob_match("release/**", "release/1.0/hotfix"));
        assert!(glob_match("v?", "v1"));
        assert!(!glob_match("main", "master"));
    }

    #[test]
    fn os_matrix_requires_three_platforms_in_one_job() {
        let dir = std::env::temp_dir().join(format!("lintlint-os-matrix-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let workflow = dir.join(".github/workflows/ci.yml");
        fs::create_dir_all(workflow.parent().unwrap()).unwrap();
        let wrapper = |matrix: &str| {
            format!(
                "on:\n  push:\n\njobs:\n  build:\n    runs-on: ${{{{ matrix.os }}}}\n    strategy:\n      matrix:\n{matrix}    steps:\n      - run: echo build\n"
            )
        };

        fs::write(
            &workflow,
            wrapper("        os: [ubuntu-latest, macos-latest]\n"),
        )
        .unwrap();
        let violations = check_os_matrix(&dir);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("multi-OS"));

        fs::write(
            &workflow,
            wrapper("        os: [ubuntu-latest, macos-latest, windows-latest]\n"),
        )
        .unwrap();
        assert!(check_os_matrix(&dir).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
