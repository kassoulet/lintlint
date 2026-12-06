//! Controlled auto-remediation: plan fixes per project, then apply the safe
//! ones. Nothing is ever executed: hooks are installed by writing a shim that
//! delegates to `prek`/`pre-commit` at commit time.
//!
//! Every action carries a risk label. `Manual` actions (forbidden tools,
//! unpinned dependencies) are only ever reported: lintlint never deletes or
//! rewrites configuration on the user's behalf.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use serde::Serialize;

use crate::checks::git_hook;
use crate::config::Profile;
use crate::report::Violation;

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FixCategory {
    Hooks,
    Gitignore,
    Templates,
    /// Refresh a README badge that advertises an outdated star rating.
    Badges,
    /// Findings that are only ever reported, never rewritten.
    #[value(hide = true)]
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    Safe,
    Interactive,
    Destructive,
}

impl Risk {
    pub fn label(self) -> &'static str {
        match self {
            Risk::Safe => "safe",
            Risk::Interactive => "interactive",
            Risk::Destructive => "destructive",
        }
    }
}

#[derive(Debug, Clone, Default)]
enum Change {
    Append {
        path: PathBuf,
        lines: Vec<String>,
    },
    Create {
        path: PathBuf,
        contents: String,
    },
    Rewrite {
        path: PathBuf,
        contents: String,
    },
    Shim {
        path: PathBuf,
        contents: String,
    },
    #[default]
    Manual,
}

#[derive(Debug, Clone, Serialize)]
pub struct FixAction {
    pub project: String,
    pub action: FixCategory,
    pub risk: Risk,
    /// Path relative to the project root, or `-` for manual actions.
    pub target: String,
    pub description: String,
    pub applied: bool,
    #[serde(skip)]
    root: PathBuf,
    #[serde(skip)]
    change: Change,
}

impl FixAction {
    /// The file this action writes and a line diff of the contents it would
    /// leave, for `--fix --dry-run`. `None` for a manual action.
    pub fn preview(&self) -> Option<(String, String)> {
        let (path, contents) = match &self.change {
            Change::Append { path, lines } => {
                let mut contents = fs::read_to_string(path).unwrap_or_default();
                if !contents.is_empty() && !contents.ends_with('\n') {
                    contents.push('\n');
                }
                let existing: BTreeSet<String> = contents
                    .lines()
                    .map(|line| line.trim().to_string())
                    .collect();
                for line in lines {
                    if existing.contains(line) {
                        continue;
                    }
                    contents.push_str(line);
                    contents.push('\n');
                }
                (path, contents)
            }
            Change::Create { path, contents } | Change::Rewrite { path, contents } => {
                (path, contents.clone())
            }
            Change::Shim { path, contents } => (path, contents.clone()),
            Change::Manual => return None,
        };
        let before = fs::read_to_string(path).unwrap_or_default();
        Some((relative(&self.root, path), line_diff(&before, &contents)))
    }

    /// Rewrite a README badge that advertises a rating the project no longer
    /// holds. `contents` is the whole refreshed README.
    pub fn badge(root: &Path, path: &Path, contents: String) -> Self {
        Self {
            project: root.display().to_string(),
            action: FixCategory::Badges,
            risk: Risk::Safe,
            target: relative(root, path),
            root: root.to_path_buf(),
            description: "refresh the README star badge".to_string(),
            applied: false,
            change: Change::Rewrite {
                path: path.to_path_buf(),
                contents,
            },
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FixFilter {
    only: Vec<FixCategory>,
    skip: Vec<FixCategory>,
}

impl FixFilter {
    pub fn new(only: Vec<FixCategory>, skip: Vec<FixCategory>) -> Self {
        Self { only, skip }
    }

    pub fn allows(&self, category: FixCategory) -> bool {
        if category == FixCategory::Manual {
            return true;
        }
        !self.skip.contains(&category) && (self.only.is_empty() || self.only.contains(&category))
    }
}

/// Build the remediation plan for one project. `violations` are the findings
/// before suppressions, so a baselined problem still suggests its migration.
pub fn plan(root: &Path, profile: &Profile, violations: &[Violation]) -> Vec<FixAction> {
    let mut actions = Vec::new();
    let remediation = &profile.remediation;
    let hooks_dir = git_hook::hooks_dir(root);

    if remediation.allow_hook_install && git_hook::pre_commit_config_present(root) {
        let config = crate::checks::prek::effective_source(root)
            .map(|source| source.source)
            .unwrap_or_else(|| ".pre-commit-config.yaml".to_string());
        if let Some(directory) = &hooks_dir {
            for hook in &profile.checks.require_installed_hooks {
                let path = directory.join(hook);
                if installed(&path) {
                    continue;
                }
                actions.push(FixAction {
                    project: root.display().to_string(),
                    action: FixCategory::Hooks,
                    risk: Risk::Interactive,
                    target: relative(root, &path),
                    root: root.to_path_buf(),
                    description: format!(
                        "write a hook shim for {hook} that delegates to prek (or pre-commit)"
                    ),
                    applied: false,
                    change: Change::Shim {
                        path,
                        contents: shim(hook, &config),
                    },
                });
            }
        }
    }

    if remediation.allow_gitignore_append {
        let entries = if remediation.gitignore_entries.is_empty() {
            default_gitignore_entries(root)
        } else {
            remediation.gitignore_entries.clone()
        };
        let entries: Vec<String> = entries
            .into_iter()
            .filter(|entry| !entry.trim().is_empty())
            .collect();
        let missing = missing_entries(root, &entries);
        if !missing.is_empty() {
            actions.push(FixAction {
                project: root.display().to_string(),
                action: FixCategory::Gitignore,
                risk: Risk::Safe,
                target: ".gitignore".to_string(),
                root: root.to_path_buf(),
                description: format!("append ignore entries: {}", missing.join(", ")),
                applied: false,
                change: Change::Append {
                    path: root.join(".gitignore"),
                    lines: missing,
                },
            });
        }
    }

    if remediation.allow_templates {
        for (target, contents) in &remediation.templates {
            if !safe_target(target) {
                continue;
            }
            if root.join(target).exists() {
                continue;
            }
            actions.push(FixAction {
                project: root.display().to_string(),
                action: FixCategory::Templates,
                risk: Risk::Safe,
                target: target.clone(),
                root: root.to_path_buf(),
                description: format!("create {target} from the configured template"),
                applied: false,
                change: Change::Create {
                    path: root.join(target),
                    contents: contents.clone(),
                },
            });
        }
    }

    for violation in violations {
        let (target, description) = match violation.check.as_str() {
            "forbidden_tools" => (
                violation.file.clone().unwrap_or_else(|| "-".to_string()),
                format!("remove the forbidden tool manually: {}", violation.message),
            ),
            "wildcard_deps" => (
                violation.file.clone().unwrap_or_else(|| "-".to_string()),
                format!(
                    "pin this dependency manually (no migration rule configured): {}",
                    violation.message
                ),
            ),
            _ => continue,
        };
        actions.push(FixAction {
            project: root.display().to_string(),
            action: FixCategory::Manual,
            risk: Risk::Destructive,
            target,
            description,
            applied: false,
            root: root.to_path_buf(),
            change: Change::Manual,
        });
    }

    actions
}

/// Apply every non-manual action; returns human readable failures.
pub fn apply_all(actions: &mut [FixAction]) -> Vec<String> {
    let mut errors = Vec::new();
    for action in actions {
        if let Err(err) = apply(action) {
            errors.push(format!("{}: {err}", action.target));
        }
    }
    errors
}

fn apply(action: &mut FixAction) -> std::io::Result<()> {
    match std::mem::take(&mut action.change) {
        Change::Append { path, lines } => {
            let mut contents = fs::read_to_string(&path).unwrap_or_default();
            if !contents.is_empty() && !contents.ends_with('\n') {
                contents.push('\n');
            }
            let existing: BTreeSet<String> = contents
                .lines()
                .map(|line| line.trim().to_string())
                .collect();
            let mut changed = false;
            for line in lines {
                if existing.contains(&line) {
                    continue;
                }
                contents.push_str(&line);
                contents.push('\n');
                changed = true;
            }
            if changed {
                write_file(&action.root, &path, &contents)?;
                action.applied = true;
            }
        }
        Change::Create { path, contents } | Change::Rewrite { path, contents } => {
            write_file(&action.root, &path, &contents)?;
            action.applied = true;
        }
        Change::Shim { path, contents } => {
            write_file(&action.root, &path, &contents)?;
            set_executable(&path)?;
            action.applied = true;
        }
        Change::Manual => {}
    }
    Ok(())
}

/// A compact line diff: the unchanged head and tail are trimmed, so only the
/// lines an action changes are shown.
fn line_diff(before: &str, after: &str) -> String {
    let old: Vec<&str> = before.lines().collect();
    let new: Vec<&str> = after.lines().collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(old.len() - prefix)
        .min(new.len() - prefix);
    let mut diff = String::new();
    for line in &old[prefix..old.len() - suffix] {
        diff.push('-');
        diff.push_str(line);
        diff.push('\n');
    }
    for line in &new[prefix..new.len() - suffix] {
        diff.push('+');
        diff.push_str(line);
        diff.push('\n');
    }
    diff
}

fn installed(path: &Path) -> bool {
    let Ok(contents) = fs::read_to_string(path) else {
        return false;
    };
    !contents.trim().is_empty() && !contents.contains("An example hook script")
}

/// A hook shim that hands the hook-specific arguments to the manager.
///
/// `run` cannot be used here: git passes the message file to `commit-msg` and
/// the remote name and URL to `pre-push`, which `run` would read as file names.
/// `hook-impl` is the entry point prek and pre-commit install themselves.
fn shim(hook: &str, config: &str) -> String {
    // pre-commit cannot read prek.toml or a `[tool.prek]` table, so only a YAML
    // configuration may fall back to it.
    let yaml = config.ends_with(".yaml") || config.ends_with(".yml");
    let fallback = if yaml {
        format!(
            "if command -v pre-commit >/dev/null 2>&1; then\n    exec pre-commit hook-impl --config={config} --hook-type={hook} --hook-dir \"$hook_dir\" \"$@\"\nfi\n"
        )
    } else {
        String::new()
    };
    let hint = if yaml {
        "install prek or pre-commit to run this hook"
    } else {
        "install prek to run this hook"
    };
    format!(
        "#!/bin/sh\n# Installed by lintlint: delegates to the configured hook manager.\nhook_dir=$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\nif command -v prek >/dev/null 2>&1; then\n    exec prek hook-impl --config={config} --hook-type={hook} --hook-dir \"$hook_dir\" \"$@\"\nfi\n{fallback}echo \"lintlint: {hint}\" >&2\nexit 1\n"
    )
}

fn missing_entries(root: &Path, entries: &[String]) -> Vec<String> {
    // Test each entry as a path, so an existing `/target`, `*.rs.bk` or
    // `**/build` covers an equivalent entry instead of being appended twice.
    let mut missing: Vec<String> = Vec::new();
    for entry in entries {
        let sample = crate::checks::hygiene::entry_sample(entry);
        if crate::checks::hygiene::is_ignored(root, &sample) || missing.contains(entry) {
            continue;
        }
        missing.push(entry.clone());
    }
    missing
}

fn default_gitignore_entries(root: &Path) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    if root.join("Cargo.toml").is_file() {
        entries.extend(["target/", "*.rs.bk"].map(str::to_string));
    }
    if root.join("pyproject.toml").is_file() {
        entries.extend([".venv/", "__pycache__/", "*.pyc", ".ruff_cache/"].map(str::to_string));
    }
    if root.join("package.json").is_file() {
        entries.extend(["node_modules/", "dist/"].map(str::to_string));
    }
    if root.join("pom.xml").is_file()
        || root.join("build.gradle").is_file()
        || root.join("build.gradle.kts").is_file()
    {
        entries.extend(["build/", ".gradle/"].map(str::to_string));
    }
    entries
}

fn safe_target(target: &str) -> bool {
    !target.is_empty() && !target.starts_with('/') && !target.contains("..")
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn write_file(root: &Path, path: &Path, contents: &str) -> std::io::Result<()> {
    // A repository can commit a symlink at `.gitignore` or a template target,
    // or a symlinked directory that a template target lives under; writing
    // through either would edit a file outside the project.
    let canonical_root = root.canonicalize().map_err(|err| {
        std::io::Error::new(
            err.kind(),
            format!("cannot resolve project root {}: {err}", root.display()),
        )
    })?;
    let relative = path.strip_prefix(root).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} is outside {}", path.display(), root.display()),
        )
    })?;
    let mut component = canonical_root.clone();
    for part in relative.components() {
        component.push(part);
        match fs::symlink_metadata(&component) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!(
                        "{} is a symlink; refusing to write through it",
                        component.display()
                    ),
                ));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(err),
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        // `create_dir_all` follows symlinks; confirm the parent that was
        // actually created still resolves under the project root.
        let canonical_parent = parent.canonicalize()?;
        if !canonical_parent.starts_with(&canonical_root) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "{} resolves outside {}; refusing to write",
                    parent.display(),
                    root.display()
                ),
            ));
        }
    }
    fs::write(path, contents)
}

#[cfg(unix)]
fn set_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{default_gitignore_entries, missing_entries, shim};
    use std::fs;

    #[test]
    fn gitignore_defaults_follow_the_manifests() {
        let dir = std::env::temp_dir().join(format!("lintlint-fix-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        assert!(default_gitignore_entries(&dir).contains(&"target/".to_string()));
        assert!(!default_gitignore_entries(&dir).contains(&"node_modules/".to_string()));

        fs::write(dir.join(".gitignore"), "target/\n").unwrap();
        let missing = missing_entries(&dir, &["target/".to_string(), "*.rs.bk".to_string()]);
        assert_eq!(missing, vec!["*.rs.bk".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shim_delegates_to_a_hook_manager() {
        let contents = shim("pre-push", ".pre-commit-config.yaml");
        assert!(contents.starts_with("#!/bin/sh"));
        assert!(contents.contains("prek hook-impl"));
        assert!(contents.contains("--hook-type=pre-push"));
        assert!(contents.contains("--config=.pre-commit-config.yaml"));
        assert!(contents.contains("pre-commit hook-impl"));
        assert!(!contents.contains("run --hook-stage"), "{contents}");
    }

    #[test]
    fn shim_does_not_send_a_prek_config_to_pre_commit() {
        let contents = shim("pre-commit", "prek.toml");
        assert!(contents.contains("prek hook-impl"));
        assert!(!contents.contains("pre-commit hook-impl"), "{contents}");
        assert!(contents.contains("install prek to run"), "{contents}");
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_parent_directories_are_refused() {
        use super::write_file;
        let dir = std::env::temp_dir().join(format!("lintlint-symlink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("repo");
        let outside = dir.join("outside");
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("conf")).unwrap();

        let result = write_file(&root, &root.join("conf/SECURITY.md"), "content");
        assert!(result.is_err(), "{result:?}");
        assert!(!outside.join("SECURITY.md").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
