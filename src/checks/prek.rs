//! Hook manager checks for prek, the Rust implementation of pre-commit.
//!
//! prek reads one configuration per project, in this order: `prek.toml`,
//! `.pre-commit-config.yaml`/`.yml`, the `[tool.prek]` table of
//! `pyproject.toml`, then `[package.metadata.prek]` or
//! `[workspace.metadata.prek]` in `Cargo.toml`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::checks::ci_auditor::ci_sources;
use crate::checks::git_hook;
use crate::checks::token_scanner::{is_comment_line, line_matches};
use crate::report::{Severity, Violation};

const YAML_SOURCES: &[&str] = &[".pre-commit-config.yaml", ".pre-commit-config.yml"];

/// Hook configuration files present in `root`, most specific first.
///
/// YAML files count when they exist; manifests only count when they define a
/// prek table, which is how prek decides whether to read them.
/// A hook configuration and the directory that holds it. pre-commit and prek
/// read the configuration of the repository root, so members of a monorepo
/// resolve it there unless they define their own.
#[derive(Debug, Clone)]
pub struct ConfigSource {
    pub dir: PathBuf,
    pub source: String,
}

impl ConfigSource {
    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.source)
    }
}

/// The hook configuration that applies to `root`: its own, or the nearest
/// repository root's when the project has none.
pub fn effective_source(root: &Path) -> Option<ConfigSource> {
    let (dir, sources) = effective_sources(root);
    sources.first().map(|source| ConfigSource {
        dir,
        source: source.clone(),
    })
}

fn effective_sources(root: &Path) -> (PathBuf, Vec<String>) {
    let local = config_sources(root);
    if !local.is_empty() {
        return (root.to_path_buf(), local);
    }
    let Some(repository) = crate::scanner::repository_root(root) else {
        return (root.to_path_buf(), Vec::new());
    };
    if repository == root {
        return (root.to_path_buf(), Vec::new());
    }
    (repository.clone(), config_sources(&repository))
}

pub fn config_sources(root: &Path) -> Vec<String> {
    let mut sources = Vec::new();
    if root.join("prek.toml").is_file() {
        sources.push("prek.toml".to_string());
    }
    for name in YAML_SOURCES {
        if root.join(name).is_file() {
            sources.push((*name).to_string());
        }
    }
    if prek_table(root, "pyproject.toml").is_some() {
        sources.push("pyproject.toml".to_string());
    }
    if prek_table(root, "Cargo.toml").is_some() {
        sources.push("Cargo.toml".to_string());
    }
    sources
}

/// The prek configuration table of a TOML manifest.
pub(crate) fn prek_table(root: &Path, source: &str) -> Option<toml::Value> {
    let contents = fs::read_to_string(root.join(source)).ok()?;
    let document: toml::Value = toml::from_str(&contents).ok()?;
    match source {
        "prek.toml" => Some(document),
        "pyproject.toml" => document
            .get("tool")
            .and_then(|tool| tool.get("prek"))
            .cloned(),
        "Cargo.toml" => document
            .get("package")
            .and_then(|package| package.get("metadata"))
            .and_then(|metadata| metadata.get("prek"))
            .or_else(|| {
                document
                    .get("workspace")
                    .and_then(|workspace| workspace.get("metadata"))
                    .and_then(|metadata| metadata.get("prek"))
            })
            .cloned(),
        _ => None,
    }
}

pub fn check(root: &Path, require_prek: bool) -> Vec<Violation> {
    let (config_dir, sources) = effective_sources(root);
    let mut violations = Vec::new();

    if sources.len() > 1 {
        violations.push(
            Violation::new(
                "prek_config",
                Severity::Warn,
                format!(
                    "Multiple hook configurations found ({}); prek only reads {}",
                    sources.join(", "),
                    sources[0]
                ),
            )
            .with_file(sources[1].clone()),
        );
    }

    let native = sources
        .first()
        .is_some_and(|source| !source.ends_with(".yaml") && !source.ends_with(".yml"));
    let hooks_run_prek = installed_hooks_mention(root, "prek");
    let hooks_run_pre_commit = installed_hooks_mention(root, "pre-commit");
    // The enclosing repository runs CI for its sub-projects.
    let ci_root = crate::scanner::repository_root(root).filter(|repo| repo != root);
    let ci_run_prek = ci_mentions(root, "prek")
        || ci_root
            .as_deref()
            .is_some_and(|repo| ci_mentions(repo, "prek"));
    let ci_run_pre_commit = ci_mentions(root, "pre-commit")
        || ci_root
            .as_deref()
            .is_some_and(|repo| ci_mentions(repo, "pre-commit"));

    if native && (hooks_run_pre_commit || ci_run_pre_commit) {
        let runner = if hooks_run_pre_commit {
            "the installed git hooks invoke `pre-commit`"
        } else {
            "CI invokes `pre-commit`"
        };
        violations.push(Violation::new(
            "prek_runner",
            Severity::Error,
            format!(
                "{} is the effective hook configuration but {runner}, which cannot read it; use `prek install` and `prek run`",
                sources[0]
            ),
        ));
    }

    if !native && hooks_run_prek && ci_run_pre_commit && !ci_run_prek {
        violations.push(Violation::new(
            "prek_runner",
            Severity::Warn,
            "The installed hooks run prek but CI runs pre-commit; run the same hook manager in both places",
        ));
    }

    if require_prek {
        if sources.is_empty() {
            violations.push(Violation::new(
                "prek_config",
                Severity::Error,
                "Missing prek configuration: add prek.toml and install the hooks with `prek install`",
            ));
        } else if !native && !hooks_run_prek && !ci_run_prek {
            violations.push(Violation::new(
                "prek_runner",
                Severity::Error,
                format!(
                    "{} exists but nothing invokes prek; install the hooks with `prek install` and run `prek run` in CI",
                    sources[0]
                ),
            ));
        }
    }

    if let Some(source) = sources.first() {
        violations.extend(validate_native(&config_dir, source));
    }

    violations
}

fn validate_native(root: &Path, source: &str) -> Vec<Violation> {
    if source.ends_with(".yaml") || source.ends_with(".yml") {
        return Vec::new();
    }
    let Some(table) = prek_table(root, source) else {
        return Vec::new();
    };
    validate_table(&table, source)
}

fn validate_table(prek: &toml::Value, source: &str) -> Vec<Violation> {
    let mut violations = Vec::new();
    let Some(repos) = prek.get("repos").and_then(toml::Value::as_array) else {
        violations.push(
            Violation::new(
                "prek_config",
                Severity::Error,
                format!("{source} defines a prek configuration without any hook repositories"),
            )
            .with_file(source.to_string()),
        );
        return violations;
    };

    for repo in repos {
        let Some(name) = repo.get("repo").and_then(toml::Value::as_str) else {
            violations.push(
                Violation::new(
                    "prek_config",
                    Severity::Error,
                    "Hook repository entry is missing `repo`",
                )
                .with_file(source.to_string()),
            );
            continue;
        };
        let local = name == "local";
        if !local
            && !matches!(name, "meta" | "builtin")
            && repo.get("rev").and_then(toml::Value::as_str).is_none()
        {
            violations.push(
                Violation::new(
                    "prek_config",
                    Severity::Warn,
                    format!("Hook repository \"{name}\" has no `rev` pin, so its hooks can change unreviewed"),
                )
                .with_file(source.to_string()),
            );
        }

        let hooks = repo.get("hooks").and_then(toml::Value::as_array);
        let Some(hooks) = hooks.filter(|hooks| !hooks.is_empty()) else {
            violations.push(
                Violation::new(
                    "prek_config",
                    Severity::Warn,
                    format!("Hook repository \"{name}\" defines no hooks"),
                )
                .with_file(source.to_string()),
            );
            continue;
        };

        for hook in hooks {
            let Some(id) = hook.get("id").and_then(toml::Value::as_str) else {
                violations.push(
                    Violation::new(
                        "prek_config",
                        Severity::Error,
                        format!("A hook in repository \"{name}\" is missing `id`"),
                    )
                    .with_file(source.to_string()),
                );
                continue;
            };
            if local && hook.get("entry").and_then(toml::Value::as_str).is_none() {
                violations.push(
                    Violation::new(
                        "prek_config",
                        Severity::Error,
                        format!("Local hook \"{id}\" is missing `entry`"),
                    )
                    .with_file(source.to_string()),
                );
            }
        }
    }

    violations
}

/// Whether an installed hook invokes `token`.
///
/// The stock `*.sample` hooks are skipped: git ships them with every fresh
/// repository and their text mentions `pre-commit` in prose. Remaining hooks
/// are searched for command invocations rather than bare mentions, so a
/// `--hook-type=pre-commit` argument or an `echo` does not count.
fn installed_hooks_mention(root: &Path, token: &str) -> bool {
    let Some(directory) = git_hook::hooks_dir(root) else {
        return false;
    };
    let Ok(entries) = fs::read_dir(directory) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path.extension().is_some_and(|ext| ext == "sample") {
            continue;
        }
        let Ok(contents) = fs::read_to_string(&path) else {
            continue;
        };
        if contents.lines().any(|line| runs_hook_manager(line, token)) {
            return true;
        }
    }
    false
}

/// Whether a shell line runs `token` as a command.
///
/// Only command positions count: the first word of a segment (after `exec`,
/// `command`, `sudo` or `nohup`) and the module of `python -m <module>`, which
/// is how pre-commit installs itself. Flags such as `--hook-stage pre-commit`
/// are arguments, not invocations.
fn runs_hook_manager(line: &str, token: &str) -> bool {
    if line.trim_start().starts_with('#') {
        return false;
    }
    let wanted = token.replace('_', "-");
    for segment in line.split([';', '&', '|', '(', ')']) {
        let words: Vec<&str> = segment.split_whitespace().collect();
        let mut index = 0;
        if words
            .first()
            .is_some_and(|word| matches!(*word, "exec" | "command" | "sudo" | "nohup"))
        {
            index = 1;
        }
        let Some(first) = words.get(index) else {
            continue;
        };
        if command_word_matches(first, &wanted) {
            return true;
        }
        if words.get(index + 1) == Some(&"-m") {
            if let Some(module) = words.get(index + 2) {
                if command_word_matches(module, &wanted) {
                    return true;
                }
            }
        }
    }
    false
}

fn command_word_matches(word: &str, wanted: &str) -> bool {
    let word = word
        .trim_matches(|character: char| matches!(character, '"' | '\''))
        .replace('_', "-");
    word == wanted || word.ends_with(&format!("/{wanted}"))
}

fn ci_mentions(root: &Path, token: &str) -> bool {
    ci_sources(root).iter().any(|source| {
        source.commands().iter().any(|step| {
            // A commented-out command does not run the hook manager.
            step.lines()
                .any(|line| !is_comment_line(line) && line_matches(line, token))
        })
    })
}
