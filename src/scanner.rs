//! Workspace traversal: find project roots in a directory tree.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::config::{Result, Settings};

pub struct Project {
    pub root: PathBuf,
    /// Outer project root when this project lives inside another one (monorepo).
    pub parent: Option<PathBuf>,
}

/// Directory names that are never traversed. `.git` is always pruned: its
/// presence and its hooks are inspected directly instead of walking it.
pub fn ignore_set(settings: &Settings) -> HashSet<String> {
    let mut set: HashSet<String> = settings.ignore_directories.iter().cloned().collect();
    set.insert(".git".to_string());
    set
}

/// Whether `root` declares a workspace that projects below it join: a Cargo
/// `[workspace]`, a uv workspace or npm `workspaces`.
pub fn is_workspace_root(root: &Path) -> bool {
    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).ok();
    if cargo
        .as_deref()
        .and_then(|contents| toml::from_str::<toml::Value>(contents).ok())
        .is_some_and(|document| document.get("workspace").is_some())
    {
        return true;
    }

    let python = std::fs::read_to_string(root.join("pyproject.toml")).ok();
    if python
        .as_deref()
        .and_then(|contents| toml::from_str::<toml::Value>(contents).ok())
        .is_some_and(|document| {
            document
                .get("tool")
                .and_then(|tool| tool.get("uv"))
                .and_then(|uv| uv.get("workspace"))
                .is_some()
        })
    {
        return true;
    }

    let node = std::fs::read_to_string(root.join("package.json")).ok();
    node.as_deref()
        .and_then(|contents| serde_json::from_str::<serde_json::Value>(contents).ok())
        .is_some_and(|document| document.get("workspaces").is_some())
}

/// The repository root enclosing `root`: the nearest ancestor (including
/// `root`) with a `.git` entry. A project in a repository that declares no
/// workspace still inherits the root's CI and tool configuration.
pub fn repository_root(root: &Path) -> Option<PathBuf> {
    root.ancestors()
        .find(|candidate| candidate.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Matcher for `settings.exclude`, anchored at the scan target.
fn exclusion_matcher(root: &Path, settings: &Settings) -> Option<Gitignore> {
    if settings.exclude.is_empty() {
        return None;
    }
    let mut builder = GitignoreBuilder::new(root);
    for pattern in &settings.exclude {
        let _ = builder.add_line(None, pattern);
    }
    builder.build().ok()
}

/// Depth for checks that inspect a project's own files. A discovery depth of
/// `0` means "the target folder only", so the project it selects is still
/// walked normally up to `cap` levels.
pub fn file_depth(settings: &Settings, cap: usize) -> usize {
    match settings.max_depth {
        0 => cap,
        depth => depth.clamp(1, cap),
    }
}

/// Walk `target` and return every directory that looks like a project root,
/// sorted by path. `.gitignore` rules are respected and heavy build
/// directories are pruned.
///
/// The walk never stops at a repository root: sub-projects inside a monorepo
/// are discovered too, and their enclosing project root is recorded. A
/// `max_depth` of `0` skips the walk and returns the target itself, so only
/// that folder is audited.
pub fn discover(target: &Path, settings: &Settings, markers: &[String]) -> Result<Vec<Project>> {
    let root = target
        .canonicalize()
        .map_err(|err| format!("cannot access {}: {err}", target.display()))?;
    if !root.is_dir() {
        return Err(format!("{} is not a directory", root.display()).into());
    }
    if settings.max_depth == 0 {
        return Ok(vec![Project { root, parent: None }]);
    }

    let ignores = ignore_set(settings);
    let excluded = exclusion_matcher(&root, settings);
    let mut builder = WalkBuilder::new(&root);
    builder
        .hidden(false)
        .parents(false)
        .ignore(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .follow_links(false)
        .threads(1)
        .max_depth(Some(settings.max_depth.max(1)));

    let walker = builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        if let Some(matcher) = &excluded {
            if let Ok(relative) = entry.path().strip_prefix(&root) {
                if matcher.matched(relative, true).is_ignore() {
                    return false;
                }
            }
        }
        match entry.file_name().to_str() {
            Some(name) => !ignores.contains(name),
            None => true,
        }
    });

    let mut roots: Vec<PathBuf> = Vec::new();
    for entry in walker.build() {
        let entry = match entry {
            Ok(entry) => entry,
            // A directory that cannot be read is reported rather than silently
            // skipped; the rest of the tree is still scanned.
            Err(err) => {
                eprintln!("warning: {err}");
                continue;
            }
        };
        if !entry
            .file_type()
            .map(|file_type| file_type.is_dir())
            .unwrap_or(false)
        {
            continue;
        }
        let dir = entry.path();
        if markers
            .iter()
            .any(|marker| dir.join(marker.as_str()).exists())
        {
            roots.push(dir.to_path_buf());
        }
    }

    Ok(projects_from_roots(roots))
}

/// Discover projects under several targets in one pass over each target.
///
/// A project that more than one target contains (a workspace and one of its
/// repositories, say) is reported once, and its enclosing project root is
/// resolved across the merged set rather than inside each walk on its own.
pub fn discover_all(
    targets: &[PathBuf],
    settings: &Settings,
    markers: &[String],
) -> Result<Vec<Project>> {
    let mut roots = Vec::new();
    for target in targets {
        roots.extend(
            discover(target, settings, markers)?
                .into_iter()
                .map(|project| project.root),
        );
    }
    Ok(projects_from_roots(roots))
}

fn projects_from_roots(mut roots: Vec<PathBuf>) -> Vec<Project> {
    roots.sort();
    roots.dedup();

    // Boundary precedence: a project inside another project root records it so
    // reports distinguish the workspace root from a specific sub-project.
    let parents: Vec<Option<PathBuf>> = (0..roots.len())
        .map(|index| {
            roots
                .iter()
                .filter(|candidate| {
                    **candidate != roots[index] && roots[index].starts_with(candidate)
                })
                .max_by_key(|candidate| candidate.components().count())
                .cloned()
        })
        .collect();

    roots
        .into_iter()
        .zip(parents)
        .map(|(root, parent)| Project { root, parent })
        .collect()
}
