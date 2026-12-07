//! Repository hygiene: ignore entries and stray temporary files.

use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::config::Settings;
use crate::report::{Severity, Violation};
use crate::scanner::ignore_set;

const STRAY_NAMES: &[&str] = &[".DS_Store", "Thumbs.db", ".directory"];
/// Files `cargo vendor` writes, which are not editor or merge leftovers.
const VENDOR_ARTEFACTS: &[&str] = &["Cargo.toml.orig"];
const STRAY_SUFFIXES: &[&str] = &[".pyc", ".pyo", ".orig", ".rej", ".swp", ".swo", ".tmp"];
const MAX_STRAYS: usize = 20;
/// The names a Meson build directory usually has; ignoring one is enough.
/// meson-python builds in `.mesonpy`.
const MESON_BUILD_DIRS: &[&str] = &["build", "builddir", "_build", ".mesonpy"];

/// `.gitignore` entries the detected stacks need, as warnings.
pub fn ignore_violations(
    root: &Path,
    gitignore_required: bool,
    workspace_root: Option<&Path>,
) -> Vec<Violation> {
    let mut violations = Vec::new();

    // A workspace member also obeys the workspace root's `.gitignore`, which
    // git applies to every path below it. Samples are resolved from the
    // workspace root so anchored patterns keep their meaning.
    let inherited = workspace_root.and_then(|workspace| {
        let relative = root.strip_prefix(workspace).ok()?.to_path_buf();
        let matcher = gitignore_matcher(workspace)?;
        Some((relative, matcher))
    });

    // Sample paths, not patterns: the entry counts when the sample is ignored,
    // so `/target`, `*.py[cod]` and `**/node_modules` all satisfy the check.
    let mut expected: Vec<(&str, &str, &str)> = Vec::new();
    if root.join("pyproject.toml").is_file() {
        // Python 3 writes bytecode only under `__pycache__`, so that entry
        // covers `*.pyc` too. A virtualenv only needs an entry when one exists
        // and does not ignore itself: uv, virtualenv and Python 3.13's `venv`
        // write a `.gitignore` holding `*` inside the environment.
        if venv_needs_entry(root) {
            expected.push((".venv/x", ".venv", "python virtualenv"));
        }
        expected.push(("__pycache__/x.pyc", "__pycache__", "python bytecode cache"));
    }
    if root.join("Cargo.toml").is_file() {
        expected.push(("target/debug/x", "target", "rust build output"));
    }
    if root.join("package.json").is_file() {
        expected.push((
            "node_modules/x/index.js",
            "node_modules",
            "node dependencies",
        ));
    }
    // Meson builds out of tree in a directory the developer names, so any of
    // the usual names will do; it is checked on its own below.
    let meson = root.join("meson.build").is_file();
    if meson && root.join("subprojects").is_dir() {
        expected.push((
            "subprojects/packagecache/x",
            "subprojects/packagecache",
            "meson subproject cache",
        ));
    }
    // A Meson project that is also a Python package writes its wheels and
    // sdists to `dist`.
    if meson && root.join("pyproject.toml").is_file() {
        expected.push(("dist/x", "dist", "python distribution output"));
    }

    match gitignore_matcher(root) {
        Some(matcher) => {
            if meson
                && !MESON_BUILD_DIRS.iter().any(|dir| {
                    let sample = format!("{dir}/x");
                    ignored_by(&matcher, &sample) || inherited_ignores(&inherited, &sample)
                })
            {
                violations.push(Violation::new(
                    "hygiene",
                    Severity::Warn,
                    ".gitignore is missing a meson build directory entry (build, builddir, _build or .mesonpy)",
                ));
            }
            for (sample, entry, reason) in expected {
                if ignored_by(&matcher, sample) || inherited_ignores(&inherited, sample) {
                    continue;
                }
                violations.push(Violation::new(
                    "hygiene",
                    Severity::Warn,
                    format!(".gitignore is missing entry \"{entry}\" ({reason})"),
                ));
            }
        }
        None => {
            // Only a git repository root needs a `.gitignore`: a folder
            // outside git has nothing to ignore, and a nested project or
            // workspace member is covered by the nearest root's file.
            if !gitignore_required && super::git_hook::is_repository_root(root) {
                violations.push(Violation::new(
                    "hygiene",
                    Severity::Warn,
                    ".gitignore is missing (build artefacts and caches should be ignored)",
                ));
            }
        }
    }

    violations
}

/// Whether the project's `.venv` exists without ignoring itself, so the
/// repository's `.gitignore` has to keep it out of commits.
fn venv_needs_entry(root: &Path) -> bool {
    let venv = root.join(".venv");
    venv.is_dir() && !venv.join(".gitignore").is_file()
}

/// Repository hygiene: missing ignore entries and stray temporary files.
pub fn check(
    root: &Path,
    settings: &Settings,
    nested_roots: &[PathBuf],
    gitignore_required: bool,
    workspace_root: Option<&Path>,
) -> Vec<Violation> {
    let mut violations = ignore_violations(root, gitignore_required, workspace_root);

    let strays = find_strays(root, settings, nested_roots);
    if let Some(first) = strays.first() {
        violations.push(Violation::new(
            "hygiene",
            Severity::Info,
            format!(
                "{} stray temporary file(s) found (first: {first})",
                strays.len()
            ),
        ));
    }

    violations
}

/// Matcher for the project's `.gitignore`, or `None` when there is none.
pub fn gitignore_matcher(root: &Path) -> Option<Gitignore> {
    let path = root.join(".gitignore");
    if !path.is_file() {
        return None;
    }
    let mut builder = GitignoreBuilder::new(root);
    // `add` reports the error as `Some`, so a successful add returns `None`.
    if builder.add(&path).is_some() {
        return None;
    }
    builder.build().ok()
}

/// Whether a repository-relative path is ignored by the project's `.gitignore`.
pub fn is_ignored(root: &Path, path: &str) -> bool {
    let Some(matcher) = gitignore_matcher(root) else {
        return false;
    };
    ignored_by(&matcher, path)
}

/// Whether the enclosing workspace root's `.gitignore` ignores a sample.
fn inherited_ignores(inherited: &Option<(PathBuf, Gitignore)>, sample: &str) -> bool {
    let Some((relative, matcher)) = inherited else {
        return false;
    };
    ignored_by(matcher, &relative.join(sample).to_string_lossy())
}

/// Whether `path` or any of its parent directories is ignored.
///
/// Parents are tested as directories, which is what makes directory-only
/// patterns such as `target/` and `node_modules/` match their contents.
fn ignored_by(matcher: &Gitignore, path: &str) -> bool {
    let candidate = Path::new(path);
    if matcher.matched(candidate, false).is_ignore() {
        return true;
    }
    candidate
        .ancestors()
        .skip(1)
        .take_while(|parent| !parent.as_os_str().is_empty())
        .any(|parent| matcher.matched(parent, true).is_ignore())
}

/// A path that an ignore entry is expected to match, used to test whether the
/// entry is already covered by `.gitignore` in some other form.
pub fn entry_sample(entry: &str) -> String {
    let trimmed = entry.trim().trim_start_matches('/');
    let directory = trimmed.ends_with('/');
    let base = trimmed.trim_end_matches('/').replace("**/", "");
    let expanded = base.replace('*', "x");
    if directory || !expanded.contains('.') {
        format!("{expanded}/x")
    } else {
        expanded
    }
}

fn find_strays(root: &Path, settings: &Settings, nested_roots: &[PathBuf]) -> Vec<String> {
    let ignores = ignore_set(settings);
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .parents(false)
        .ignore(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .max_depth(Some(crate::scanner::file_depth(settings, 4)));

    // `filter_entry` requires a `'static` closure, so the roots are cloned.
    let nested: Vec<PathBuf> = nested_roots.to_vec();
    let walker = builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        // A nested project reports its own strays; repeating them here would
        // report the same files once per enclosing project.
        if nested.iter().any(|root| entry.path() == root.as_path()) {
            return false;
        }
        match entry.file_name().to_str() {
            Some(name) => !ignores.contains(name),
            None => true,
        }
    });

    let mut strays = Vec::new();
    for entry in walker.build().flatten() {
        if entry.depth() == 0
            || !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
        {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if VENDOR_ARTEFACTS.contains(&name.as_str()) {
            continue;
        }
        let stray = STRAY_NAMES.contains(&name.as_str())
            || STRAY_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
            || name.ends_with('~');
        if !stray {
            continue;
        }
        let display =
            crate::report::display_path(entry.path().strip_prefix(root).unwrap_or(entry.path()));
        strays.push(display);
        if strays.len() >= MAX_STRAYS {
            break;
        }
    }
    // The walk order depends on the filesystem; sorting keeps reports and
    // baseline keys stable between runs.
    strays.sort();
    strays
}

#[cfg(test)]
mod tests {
    use super::{entry_sample, ignore_violations, is_ignored};

    #[test]
    fn ignore_entries_cover_the_detected_stack() {
        let dir =
            std::env::temp_dir().join(format!("lintlint-ignore-stack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
        std::fs::write(dir.join(".gitignore"), "target\n").unwrap();
        assert!(ignore_violations(&dir, false, None).is_empty());

        std::fs::write(dir.join(".gitignore"), "dist\n").unwrap();
        let messages: Vec<String> = ignore_violations(&dir, false, None)
            .into_iter()
            .map(|violation| violation.message)
            .collect();
        assert!(
            messages
                .iter()
                .any(|message| message.contains("\"target\"")),
            "{messages:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn anchored_directory_and_glob_entries_are_matched() {
        let dir = std::env::temp_dir().join(format!("lintlint-ignore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(".gitignore"),
            "/target\n*.py[cod]\n**/node_modules\n",
        )
        .unwrap();

        assert!(is_ignored(&dir, "target/debug/x"), "/target");
        assert!(is_ignored(&dir, "x.pyc"), "*.py[cod]");
        assert!(
            is_ignored(&dir, "node_modules/x/index.js"),
            "**/node_modules"
        );
        assert!(!is_ignored(&dir, "src/main.rs"));
        assert!(!is_ignored(&dir, "targets/x"), "/target is anchored");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn entry_samples_exercise_the_pattern() {
        assert_eq!(entry_sample("target/"), "target/x");
        assert_eq!(entry_sample("/target"), "target/x");
        assert_eq!(entry_sample(".venv/"), ".venv/x");
        assert_eq!(entry_sample("*.pyc"), "x.pyc");
        assert_eq!(entry_sample("**/node_modules"), "node_modules/x");
    }
}
