//! Configuration and profile schema for `.lintlint.toml`.
//!
//! Resolution order (first match wins):
//! 1. the path given with `--config`;
//! 2. `.lintlint.toml` in the scanned directory or one of its ancestors;
//! 3. `$XDG_CONFIG_HOME/lintlint/config.toml` (or `~/.config/lintlint/config.toml`);
//! 4. the built-in default configuration embedded in the binary.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Error type used across the crate: anything that can be reported to the user.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub const CONFIG_FILE_NAME: &str = ".lintlint.toml";

const BUILTIN_CONFIG: &str = include_str!("assets/default.toml");

pub const DEFAULT_IGNORE_DIRECTORIES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".venv",
    "venv",
    ".build",
    "dist",
    "build",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".tox",
    ".next",
    ".turbo",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Profile used when auto-detection finds nothing. `"auto"` disables the fallback.
    pub default_profile: String,
    /// Directory names that are never traversed by the scanner.
    pub ignore_directories: Vec<String>,
    /// Maximum traversal depth relative to the scan target.
    pub max_depth: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_profile: "auto".to_string(),
            ignore_directories: DEFAULT_IGNORE_DIRECTORIES
                .iter()
                .map(|name| (*name).to_string())
                .collect(),
            max_depth: 8,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub settings: Settings,
    pub profiles: BTreeMap<String, Profile>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub description: Option<String>,
    /// Project root must contain *all* of these files.
    pub detect_all: Vec<String>,
    /// Project root must contain at least one of these files.
    pub detect_any: Vec<String>,
    pub checks: Checks,
    /// Required sections inside structured config files, e.g. `"pyproject.toml" = ["tool.ruff"]`.
    /// A section may list alternatives separated by `|`.
    pub toml_sections: BTreeMap<String, Vec<String>>,
    pub ci: Option<CiChecks>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Checks {
    pub require_git: bool,
    pub require_pre_commit_config: bool,
    /// Hook names that must be present and executable in the git hooks directory.
    pub require_installed_hooks: Vec<String>,
    pub require_ci: bool,
    /// Tool identifiers that must be referenced by some configuration file.
    pub required_tools: Vec<String>,
    /// Tool identifiers that must not appear in any configuration file.
    pub forbidden_tools: Vec<String>,
    /// Files that must exist relative to the project root.
    pub required_files: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CiChecks {
    /// Workflow triggers (the `on:` keys) that must be declared somewhere.
    pub required_workflow_triggers: Vec<String>,
    /// Step command fragments that must appear in a workflow `run`, `name` or `uses`.
    pub required_steps: Vec<String>,
}

pub struct LoadedConfig {
    pub config: Config,
    pub source: Option<PathBuf>,
}

impl LoadedConfig {
    pub fn source_label(&self) -> String {
        match &self.source {
            Some(path) => path.display().to_string(),
            None => "<builtin defaults>".to_string(),
        }
    }
}

/// Resolve and parse the configuration that applies to `target`.
pub fn resolve(explicit: Option<&Path>, target: &Path) -> Result<LoadedConfig> {
    if let Some(path) = explicit {
        if !path.is_file() {
            return Err(format!("config file not found: {}", path.display()).into());
        }
        return Ok(LoadedConfig {
            config: load_file(path)?,
            source: Some(path.to_path_buf()),
        });
    }

    if let Some(path) = find_workspace_config(target) {
        return Ok(LoadedConfig {
            config: load_file(&path)?,
            source: Some(path),
        });
    }

    if let Some(path) = user_config_path() {
        if path.is_file() {
            return Ok(LoadedConfig {
                config: load_file(&path)?,
                source: Some(path),
            });
        }
    }

    Ok(LoadedConfig {
        config: parse_str(BUILTIN_CONFIG, "builtin configuration")?,
        source: None,
    })
}

fn find_workspace_config(target: &Path) -> Option<PathBuf> {
    let start = if target.is_dir() {
        target.to_path_buf()
    } else {
        target.parent()?.to_path_buf()
    };

    let mut current = Some(start.as_path());
    let mut remaining = 5;
    while let Some(dir) = current {
        let candidate = dir.join(CONFIG_FILE_NAME);
        if candidate.is_file() {
            return Some(candidate);
        }
        if remaining == 0 {
            return None;
        }
        remaining -= 1;
        current = dir.parent();
    }
    None
}

fn user_config_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("lintlint").join("config.toml"));
        }
    }
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("lintlint")
            .join("config.toml"),
    )
}

fn load_file(path: &Path) -> Result<Config> {
    let contents =
        fs::read_to_string(path).map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    parse_str(&contents, &path.display().to_string())
}

fn parse_str(contents: &str, origin: &str) -> Result<Config> {
    let config: Config = toml::from_str(contents)
        .map_err(|err| format!("invalid configuration in {origin}: {err}"))?;
    if config.profiles.is_empty() {
        return Err(format!("configuration in {origin} defines no profiles").into());
    }
    Ok(config)
}
