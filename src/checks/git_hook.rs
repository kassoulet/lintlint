//! Git repository and hook inspection (no git binary is executed).

use std::fs;
use std::path::{Path, PathBuf};

use crate::report::{Severity, Violation};

/// Whether `root` itself is the top of a repository (a directory or a
/// worktree, whose `.git` is a file). Ancestors are not considered: a nested
/// project lives in the same repository but is not its root.
pub fn is_repository_root(root: &Path) -> bool {
    root.join(".git").exists()
}

pub fn check_git_present(root: &Path) -> Vec<Violation> {
    if git_common_dir(root).is_some() {
        Vec::new()
    } else {
        vec![Violation::new(
            "git",
            Severity::Error,
            "Not a git repository: .git is missing",
        )]
    }
}

pub fn pre_commit_config_present(root: &Path) -> bool {
    !crate::checks::prek::config_sources(root).is_empty()
}

pub fn check_pre_commit_config(root: &Path) -> Vec<Violation> {
    if pre_commit_config_present(root) {
        Vec::new()
    } else {
        vec![Violation::new(
            "pre_commit_config",
            Severity::Error,
            "Missing hook configuration: add prek.toml or .pre-commit-config.yaml",
        )]
    }
}

/// Verify that a hook is installed, executable and not the stock sample.
pub fn check_installed_hook(root: &Path, hook: &str) -> Vec<Violation> {
    let Some(hooks_dir) = hooks_dir(root) else {
        return vec![Violation::new(
            "git_hook",
            Severity::Error,
            "Cannot locate the git hooks directory: .git is missing or unreadable",
        )];
    };

    let path = hooks_dir.join(hook);
    let shown = relative(root, &path);

    if !path.is_file() {
        let mut violations = vec![
            Violation::new(
                "git_hook",
                Severity::Error,
                format!(
                    "Git hook missing: {shown} is not installed ({})",
                    install_hint(hook)
                ),
            )
            .with_hint(install_hint(hook)),
        ];
        let sample = hooks_dir.join(format!("{hook}.sample"));
        if sample.is_file() {
            violations.push(Violation::new(
                "git_hook",
                Severity::Info,
                format!("Only the sample hook exists: {}", relative(root, &sample)),
            ));
        }
        return violations;
    }

    let mut violations = Vec::new();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match fs::metadata(&path) {
            Ok(metadata) if metadata.permissions().mode() & 0o111 == 0 => violations.push(
                Violation::new(
                    "git_hook",
                    Severity::Warn,
                    format!("{shown} is not executable"),
                )
                .with_file(relative(root, &path)),
            ),
            _ => {}
        }
    }

    let contents = fs::read_to_string(&path).unwrap_or_default();
    if contents.trim().is_empty() {
        violations.push(
            Violation::new("git_hook", Severity::Warn, format!("{shown} is empty"))
                .with_file(relative(root, &path)),
        );
    } else if contents.contains("An example hook script") {
        violations.push(
            Violation::new(
                "git_hook",
                Severity::Error,
                format!("Git hook installed but still the default sample: {shown}"),
            )
            .with_file(relative(root, &path)),
        );
    } else if !contents.starts_with("#!") {
        violations.push(
            Violation::new(
                "git_hook",
                Severity::Warn,
                format!("{shown} does not start with a shebang (#!)"),
            )
            .with_file(relative(root, &path)),
        );
    }

    violations
}

fn install_hint(hook: &str) -> String {
    if hook == "pre-commit" {
        "run `prek install` or `pre-commit install`".to_string()
    } else {
        format!("run `prek install --hook-type {hook}` or `pre-commit install --hook-type {hook}`")
    }
}

/// Resolve the directory holding the hooks, honouring worktrees
/// (`.git` file + `commondir`) and `core.hooksPath`.
pub fn hooks_dir(root: &Path) -> Option<PathBuf> {
    let common = git_common_dir(root)?;
    let git_dir = find_git_dir(root)?;

    // A worktree's `config.worktree` overrides the shared repository config.
    let hooks_path = read_core_hooks_path(&git_dir.join("config.worktree"))
        .or_else(|| read_core_hooks_path(&common.join("config")));
    if let Some(hooks_path) = hooks_path {
        let path = PathBuf::from(hooks_path);
        return Some(if path.is_absolute() {
            path
        } else {
            root.join(path)
        });
    }

    Some(common.join("hooks"))
}

/// The git directory shared by all worktrees.
///
/// `.git` is looked up at `root` and then in its ancestors, so a crate inside a
/// Cargo workspace (or any sub-project of a monorepo) resolves the hooks of the
/// repository that contains it.
pub fn git_common_dir(root: &Path) -> Option<PathBuf> {
    let git_dir = find_git_dir(root)?;

    let common = if git_dir.join("commondir").is_file() {
        let contents = fs::read_to_string(git_dir.join("commondir")).ok()?;
        let path = PathBuf::from(contents.trim());
        if path.is_absolute() {
            path
        } else {
            git_dir.join(path)
        }
    } else {
        git_dir
    };

    Some(common.canonicalize().unwrap_or(common))
}

/// The `.git` directory of `root` or of the nearest ancestor holding one.
fn find_git_dir(root: &Path) -> Option<PathBuf> {
    for directory in root.ancestors().take(8) {
        let git_path = directory.join(".git");
        if git_path.is_dir() {
            return Some(git_path);
        }
        if !git_path.is_file() {
            continue;
        }
        let contents = fs::read_to_string(&git_path).ok()?;
        let target = contents.lines().find_map(|line| {
            line.trim()
                .strip_prefix("gitdir:")
                .map(|value| value.trim().to_string())
        })?;
        let path = PathBuf::from(target);
        return Some(if path.is_absolute() {
            path
        } else {
            directory.join(path)
        });
    }
    None
}

fn read_core_hooks_path(config: &Path) -> Option<String> {
    let contents = fs::read_to_string(config).ok()?;
    let mut in_core = false;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_core = line[1..line.len() - 1].trim().eq_ignore_ascii_case("core");
            continue;
        }
        if !in_core {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim().eq_ignore_ascii_case("hooksPath") {
                let value = strip_inline_comment(value).trim().trim_matches('"');
                let value = expand_home(value);
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
    }
    None
}

/// Git treats `;` and `#` as comment starters in config values unless they are
/// inside quotes.
fn strip_inline_comment(value: &str) -> &str {
    let mut quoted = false;
    for (index, character) in value.char_indices() {
        match character {
            '"' => quoted = !quoted,
            ';' | '#' if !quoted => return &value[..index],
            _ => {}
        }
    }
    value
}

/// Expand a leading `~/` because `core.hooksPath` may point into the home dir.
fn expand_home(value: &str) -> String {
    if let Some(rest) = value.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest).display().to_string();
        }
    }
    value.to_string()
}

/// Local branch names, used to validate workflow branch filters.
pub fn local_branches(root: &Path) -> Option<Vec<String>> {
    let common = git_common_dir(root)?;
    let mut branches = Vec::new();
    collect_refs(
        &common.join("refs").join("heads"),
        &mut Vec::new(),
        &mut branches,
    );

    if let Ok(contents) = fs::read_to_string(common.join("packed-refs")) {
        for line in contents.lines() {
            let line = line.trim();
            if line.starts_with('#') || line.starts_with('^') {
                continue;
            }
            if let Some((_, reference)) = line.split_once(' ') {
                if let Some(name) = reference.trim().strip_prefix("refs/heads/") {
                    branches.push(name.to_string());
                }
            }
        }
    }

    branches.sort();
    branches.dedup();
    if branches.is_empty() {
        None
    } else {
        Some(branches)
    }
}

fn collect_refs(dir: &Path, prefix: &mut Vec<String>, branches: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            prefix.push(name);
            collect_refs(&path, prefix, branches);
            prefix.pop();
        } else {
            let mut parts = prefix.clone();
            parts.push(name);
            branches.push(parts.join("/"));
        }
    }
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}
