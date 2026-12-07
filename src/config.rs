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
use std::sync::OnceLock;

use serde::Deserialize;

/// Error type used across the crate: anything that can be reported to the user.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub const CONFIG_FILE_NAME: &str = ".lintlint.toml";

const BUILTIN_CONFIG: &str = include_str!("assets/default.toml");

/// Built-in profile whose star tiers rate profiles that declare none: the
/// open-source ladder every repository is scored against by default.
pub const STAR_LADDER_PROFILE: &str = "oss";

pub const DEFAULT_IGNORE_DIRECTORIES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".venv",
    "venv",
    ".build",
    "dist",
    "build",
    "builddir",
    "_build",
    ".meson-subprojects",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".tox",
    ".next",
    ".turbo",
    // Vendored dependencies and patch sources are third-party trees.
    "vendor",
    "patches",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Profile used when auto-detection finds nothing. `"auto"` disables the fallback.
    pub default_profile: String,
    /// Directory names that are never traversed by the scanner.
    pub ignore_directories: Vec<String>,
    /// Paths, relative to the scan target, that are never traversed. They are
    /// matched as gitignore patterns, so `tests/fixtures` prunes one tree
    /// without excluding every directory called `fixtures`.
    pub exclude: Vec<String>,
    /// Maximum traversal depth relative to the scan target. `0` scans only the
    /// target folder itself, without descending into nested projects.
    pub max_depth: usize,
    /// Repositories without a commit for this many days are reported as stale
    /// by `workspace-report`.
    pub stale_after_days: u64,
    /// Weights used by the deterministic health score.
    pub scoring: Scoring,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_profile: "auto".to_string(),
            ignore_directories: DEFAULT_IGNORE_DIRECTORIES
                .iter()
                .map(|name| (*name).to_string())
                .collect(),
            exclude: Vec::new(),
            max_depth: 8,
            stale_after_days: 180,
            scoring: Scoring::default(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub settings: Settings,
    pub profiles: BTreeMap<String, Profile>,
}

/// Built-in profile that rates every project against the top tier.
pub const SEALED_PROFILE: &str = "sealed";

/// The top-tier profile's former name, which still resolves to `sealed` so an
/// existing `--profile gold-oss` or `extends = ["gold-oss"]` keeps working.
pub const LEGACY_GOLD_OSS_PROFILE: &str = "gold-oss";

/// Former names of renamed built-in profiles and the name each now resolves
/// to, so an existing `--profile` or `extends` entry keeps working.
const RENAMED_PROFILES: &[(&str, &str)] = &[
    (LEGACY_GOLD_OSS_PROFILE, SEALED_PROFILE),
    ("star-ladder", STAR_LADDER_PROFILE),
    ("python-slow", "python-classic"),
];

/// Profile names use hyphens as their canonical separator, and lookups accept
/// either `-` or `_` through this normalization. A renamed built-in profile's
/// former name, such as `gold-oss` or `star-ladder`, normalizes to its new one.
pub fn normalize_profile_name(name: &str) -> String {
    let canonical = name.replace('_', "-");
    RENAMED_PROFILES
        .iter()
        .find(|(old, _)| *old == canonical)
        .map_or(canonical, |(_, new)| (*new).to_string())
}

impl Config {
    /// Find a profile by its canonical name or the `_` spelling.
    pub fn profile(&self, name: &str) -> Option<(&str, &Profile)> {
        if let Some((name, profile)) = self.profiles.get_key_value(name) {
            return Some((name.as_str(), profile));
        }
        let canonical = normalize_profile_name(name);
        self.profiles
            .get_key_value(&canonical)
            .map(|(name, profile)| (name.as_str(), profile))
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub description: Option<String>,
    /// Profiles whose rules are merged into this one, in order.
    pub extends: Vec<String>,
    /// How inherited lists are combined with this profile's own lists.
    pub inheritance: Inheritance,
    /// What `--fix` is allowed to change in this profile's projects.
    pub remediation: Remediation,
    /// Project root must contain *all* of these files.
    pub detect_all: Vec<String>,
    /// Project root must contain at least one of these files.
    pub detect_any: Vec<String>,
    /// Files whose content names the marker, e.g. the Kotlin plugin inside a
    /// `build.gradle` that a plain JVM project shares. The value lists the
    /// strings any of which marks the file, and a directory marks the project
    /// when any file directly inside it contains one.
    pub detect_content: BTreeMap<String, Vec<String>>,
    /// Project tree must contain a shell script: a file whose first line is a
    /// `#!` line naming a shell. A CI job that runs `shellcheck` alone does
    /// not make the project a shell one.
    pub detect_shell_scripts: bool,
    /// Tie-breaker between profiles with the same markers and the same number
    /// of configured tools: the higher priority wins before the name does, so
    /// a bare `pyproject.toml` selects the intended default Python profile.
    pub detect_priority: i32,
    /// The project must configure one of these tools, named outside comments
    /// in a scanned manifest, hook configuration or CI file, on top of the
    /// file markers: `python-fast` applies to a ruff toolchain only, so a
    /// Python project without ruff is rated by another Python profile.
    pub detect_tools: Vec<String>,
    pub checks: Checks,
    /// Star level each check's findings block, keyed by a check-name prefix:
    /// `"required tool" = 2` attaches a missing tool to the Wired level.
    /// `"required tool" = "none"` clears the built-in entry instead.
    /// Omitted checks do not lower the rating.
    #[serde(default)]
    pub check_levels: BTreeMap<String, CheckLevel>,
    /// Rule IDs this profile opts out of. A skipped rule does not run, so its
    /// findings neither fail the project nor lower the rating, and its ladder
    /// entry is cleared. IDs are the stable ones `lintlint explain` lists.
    pub skip_rules: Vec<String>,
    /// Required sections inside structured config files, e.g. `"pyproject.toml" = ["tool.ruff"]`.
    /// A section may list alternatives separated by `|`.
    pub toml_sections: BTreeMap<String, Vec<String>>,
    /// Required scalar values inside structured config files, e.g.
    /// `"pyproject.toml" = { "build-system.build-backend" = "mesonpy" }`.
    /// A value may list alternatives separated by `|`.
    pub toml_values: BTreeMap<String, BTreeMap<String, String>>,
    pub ci: Option<CiChecks>,
    pub dependencies: Dependencies,
    /// Shorthand for the maturity ladder: the built-in ladder's levels up to
    /// this one are added as a baseline and the level becomes the target.
    pub level: Option<u8>,
    /// Star tier the profile aims for; defaults to the highest defined tier.
    pub default_star_target: Option<u8>,
    /// Hard ceiling for the rating: checks attached to a higher star level are
    /// skipped, so they neither fail the scan nor appear in the checks table,
    /// and the ladder stops here. `default_star_target` only sets the aim.
    pub star_target: Option<u8>,
    /// Progressive star criteria keyed by level (`"1"` to `"5"`).
    pub stars: BTreeMap<String, StarTier>,
    /// The modern profile this one's projects are shown the way to: a scan
    /// rates them by this profile and lists what the other one would add.
    pub modernize: Option<Modernize>,
}

/// The way from a profile's toolchain to a modern one.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Modernize {
    /// Profile whose requirements the project is compared against.
    pub to: String,
    /// Replacement for each tool the project configures, e.g.
    /// `black = "ruff format"`; only the tools a project names are listed.
    pub replace: BTreeMap<String, String>,
}

/// A check's star level, or `none` to clear a built-in entry, so a check that
/// does not apply to a stack can leave the ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckLevel {
    Level(u8),
    None,
}

impl<'de> Deserialize<'de> for CheckLevel {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct LevelVisitor;

        impl serde::de::Visitor<'_> for LevelVisitor {
            type Value = CheckLevel;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a star level from 1 to 5, or `none`")
            }

            fn visit_u64<E: serde::de::Error>(
                self,
                value: u64,
            ) -> std::result::Result<Self::Value, E> {
                u8::try_from(value)
                    .map(CheckLevel::Level)
                    .map_err(|_| E::custom(format!("star level {value} is out of range")))
            }

            fn visit_i64<E: serde::de::Error>(
                self,
                value: i64,
            ) -> std::result::Result<Self::Value, E> {
                u8::try_from(value)
                    .map(CheckLevel::Level)
                    .map_err(|_| E::custom(format!("star level {value} is out of range")))
            }

            fn visit_str<E: serde::de::Error>(
                self,
                value: &str,
            ) -> std::result::Result<Self::Value, E> {
                if value.eq_ignore_ascii_case("none") {
                    return Ok(CheckLevel::None);
                }
                value.parse::<u8>().map(CheckLevel::Level).map_err(|_| {
                    E::custom(format!(
                        "expected a star level from 1 to 5 or `none`, got \"{value}\""
                    ))
                })
            }
        }

        deserializer.deserialize_any(LevelVisitor)
    }
}

/// Criteria that must all pass to unlock one star tier.
///
/// A tier uses the same spellings as a profile's `[checks]` and
/// `[dependencies]` blocks, plus the star-specific `require_ci_permissions`,
/// `require_matrix_dimensions` and `require_scorecard_ci` switches.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StarTier {
    pub require_git: bool,
    /// The project declares a license (a `LICENSE`-style file or a
    /// `LICENSES/` directory), so a project that says nothing about its
    /// license does not hold the level.
    pub require_license: bool,
    pub require_pre_commit_config: bool,
    pub require_installed_hooks: Vec<String>,
    pub require_ci: bool,
    pub required_tools: Vec<String>,
    pub forbidden_tools: Vec<String>,
    #[serde(alias = "required_oss_files")]
    pub required_files: Vec<String>,
    pub forbidden_files: Vec<String>,
    #[serde(alias = "require_lockfiles")]
    pub require_lockfile: bool,
    pub check_ci_hook_parity: bool,
    pub require_sha_pins: bool,
    #[serde(alias = "forbid_wildcard_dependencies")]
    pub forbid_wildcard_deps: bool,
    pub check_workspace_deps: bool,
    pub required_hook_stages: Vec<String>,
    pub require_suppression_reason: bool,
    pub require_prek: bool,
    pub check_toolchain_consistency: bool,
    pub forbid_pull_request_target: bool,
    pub forbid_untrusted_expressions: bool,
    /// Every CI workflow must declare a least-privilege `permissions` block.
    #[serde(alias = "require_token_permissions")]
    pub require_ci_permissions: bool,
    /// Matrix dimensions a single CI job must combine; `"os"` also requires
    /// Ubuntu, macOS and Windows values.
    pub require_matrix_dimensions: Vec<String>,
    /// The OpenSSF Scorecard action runs on main branch pushes.
    #[serde(alias = "require_openssf_scorecard")]
    pub require_scorecard_ci: bool,
    pub lockfiles: Vec<String>,
    /// Tools that audit dependency advisories.
    pub advisory_tools: Vec<String>,
    /// Continuous vulnerability scanning: when `advisory_tools` is empty, a
    /// stack-agnostic tool list is accepted instead.
    #[serde(alias = "require_cve_scan")]
    pub require_vulnerability_scan: bool,
    /// The `.gitignore` ignores build artefacts and dependency caches.
    pub require_clean_gitignore: bool,
    /// Every CI job sets `timeout-minutes`, at most `max_job_timeout_minutes`.
    #[serde(alias = "require_timeout_minutes")]
    pub require_job_timeouts: bool,
    /// Upper bound for a job's `timeout-minutes`.
    pub max_job_timeout_minutes: Option<u32>,
    /// CI `concurrency` cancels superseded runs; deployment workflows are
    /// exempt because cancelling an in-flight deploy is worse than queueing.
    pub require_concurrency_cancel: bool,
    /// A CI setup step caches dependencies and build output.
    pub require_ci_caching: bool,
    /// CI or hooks audit dependency licences.
    pub require_license_audit: bool,
    /// A secret scanner runs in CI or hooks.
    pub require_secret_scanning: bool,
    /// A release workflow attests build provenance (SLSA).
    pub require_slsa_provenance: bool,
    /// CI installs dependencies from a frozen lockfile.
    pub require_hermetic_builds: bool,
    /// `osv-scanner` runs in CI or hooks for multi-language advisory coverage.
    pub require_osv_scanner: bool,
    /// Advisory ignore entries carry a `reason` or an `expires` date.
    pub forbid_ignored_cves_without_reason: bool,
    /// README shows an OpenSSF Best Practices or Scorecard badge, or
    /// `.openssf-bp.json` records the project's Best Practices id.
    pub require_openssf_badge: bool,
    /// Actions are SHA-pinned and CI installs from a frozen lockfile.
    pub require_pinned_dependencies: bool,
    /// `SECURITY.md` explains how to report a vulnerability privately.
    pub require_security_policy: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Checks {
    pub require_git: bool,
    /// The project declares a license: a `LICENSE`-style file or a
    /// `LICENSES/` directory. Unlike `required_files`, this only runs the
    /// license checks, so a repository root can declare its license without
    /// also requiring the full repo-governance documents.
    pub require_license: bool,
    pub require_pre_commit_config: bool,
    /// Hook names that must be present and executable in the git hooks directory.
    pub require_installed_hooks: Vec<String>,
    pub require_ci: bool,
    /// Tool identifiers that must be referenced by some configuration file.
    pub required_tools: Vec<String>,
    /// Tool identifiers that must not appear in any configuration file.
    pub forbidden_tools: Vec<String>,
    /// Files that must exist relative to the project root.
    #[serde(alias = "required_oss_files")]
    pub required_files: Vec<String>,
    /// Files that must not exist relative to the project root.
    pub forbidden_files: Vec<String>,
    /// Lockfiles implied by the manifests must exist and must not be ignored.
    #[serde(alias = "require_lockfiles")]
    pub require_lockfile: bool,
    /// Compare the tools configured for hooks with the tools run in CI.
    pub check_ci_hook_parity: bool,
    /// Require GitHub Actions and reusable workflows to be pinned to a full
    /// commit SHA instead of accepting a version tag.
    pub require_sha_pins: bool,
    /// Reject wildcard, unbounded or missing dependency version constraints.
    #[serde(alias = "forbid_wildcard_dependencies")]
    pub forbid_wildcard_deps: bool,
    /// Cargo workspace members must inherit dependencies instead of pinning a
    /// conflicting version of their own.
    pub check_workspace_deps: bool,
    /// Hook stages (`pre-commit`, `pre-push`, ...) that must be registered.
    pub required_hook_stages: Vec<String>,
    /// Inline `lintlint-ignore` annotations must carry a non-empty reason.
    pub require_suppression_reason: bool,
    /// The hook manager must be prek: nothing may invoke `pre-commit` while a
    /// prek-only configuration is in use.
    pub require_prek: bool,
    /// Compare repository toolchain pins (`.python-version`, `rust-toolchain`,
    /// `rust-version`, `requires-python`, `engines.node`, `go.mod`/`go.work`,
    /// `.go-version`, `pom.xml`, Gradle toolchains, `.java-version`,
    /// `.sdkmanrc`, `.ruby-version` and `Gemfile`) with the versions CI
    /// installs.
    pub check_toolchain_consistency: bool,
    /// Reject `pull_request_target` workflows that read the pull request head;
    /// the profile-level spelling of the `[ci]` rule.
    pub forbid_pull_request_target: bool,
    /// Reject attacker-controlled `github.event` data interpolated into `run`
    /// scripts; the profile-level spelling of the `[ci]` rule.
    pub forbid_untrusted_expressions: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CiChecks {
    /// Workflow triggers (the `on:` keys) that must be declared somewhere.
    pub required_workflow_triggers: Vec<String>,
    /// Step command fragments that must appear in a workflow `run`, `name` or `uses`.
    pub required_steps: Vec<String>,
    /// Every workflow must declare a least-privilege `permissions` block.
    #[serde(alias = "require_ci_permissions", alias = "require_token_permissions")]
    pub require_permissions: bool,
    /// Reject `pull_request_target` workflows that read the pull request head.
    pub forbid_pull_request_target: bool,
    /// Every CI job must set `timeout-minutes`.
    #[serde(alias = "require_job_timeouts")]
    pub require_timeout_minutes: bool,
    /// Upper bound for a job's `timeout-minutes`, checked with the flag above.
    pub max_job_timeout_minutes: Option<u32>,
    /// Workflows triggered by pushes or pull requests cancel superseded runs;
    /// deployment workflows are exempt because they must finish.
    pub require_concurrency_cancel: bool,
    /// Reject `continue-on-error` on jobs and steps.
    pub forbid_continue_on_error: bool,
    /// Matrix dimensions that at least one job must combine, e.g. `["os"]`.
    pub require_matrix_dimensions: Vec<String>,
    /// Reject attacker-controlled `github.event` data interpolated into `run` scripts.
    pub forbid_untrusted_expressions: bool,
    /// Workflows triggered by pushes or pull requests must set `concurrency`.
    pub require_concurrency: bool,
    /// Additional action prefixes treated as deployments for the concurrency
    /// check, beyond the built-in list (Pages, releases, publishing actions).
    pub deploy_actions: Vec<String>,
    /// Additional commands treated as deployments for the concurrency check,
    /// matched as whole words in a `run:` step.
    pub deploy_commands: Vec<String>,
}

impl CiChecks {
    /// Whether any security or robustness check is enabled.
    pub fn security_enabled(&self) -> bool {
        self.require_permissions
            || self.forbid_pull_request_target
            || self.require_timeout_minutes
            || self.max_job_timeout_minutes.is_some()
            || self.require_concurrency_cancel
            || self.forbid_continue_on_error
            || self.forbid_untrusted_expressions
            || self.require_concurrency
            || !self.require_matrix_dimensions.is_empty()
    }

    /// Whether this section makes CI auditing run at all.
    pub fn configured(&self) -> bool {
        !self.required_workflow_triggers.is_empty()
            || !self.required_steps.is_empty()
            || self.security_enabled()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dependencies {
    /// Lockfiles that must exist and be committed, e.g. `["uv.lock", "Cargo.lock"]`.
    /// When empty, the lockfiles implied by the manifests are checked.
    pub lockfiles: Vec<String>,
    /// Dependency advisory commands (e.g. `cargo audit`) that some CI step or
    /// hook must run.
    pub advisory_tools: Vec<String>,
}

/// How a child profile combines an inherited list with its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MergeMode {
    /// A non-empty child list replaces the inherited one; an empty list keeps it.
    #[default]
    Replace,
    /// The child list is appended to the inherited one.
    Extend,
    /// The child list replaces the inherited one even when it is empty, which
    /// is how a profile drops an inherited entry list.
    Clear,
}

/// Per-field merge modes for `extends` composition.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Inheritance {
    pub required_tools_mode: MergeMode,
    pub forbidden_tools_mode: MergeMode,
    pub required_files_mode: MergeMode,
    pub forbidden_files_mode: MergeMode,
    pub advisory_tools_mode: MergeMode,
}

impl Inheritance {
    fn mode_for(&self, key: &str) -> MergeMode {
        match key {
            "required_tools" => self.required_tools_mode,
            "forbidden_tools" => self.forbidden_tools_mode,
            "required_files" => self.required_files_mode,
            "forbidden_files" => self.forbidden_files_mode,
            "advisory_tools" => self.advisory_tools_mode,
            _ => MergeMode::Replace,
        }
    }
}

/// Files `--fix` may create. Templates are opt-in per target and never
/// overwrite an existing file.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Remediation {
    /// Write the hook shim when the required hook is missing and a hook
    /// configuration exists.
    pub allow_hook_install: bool,
    /// Append missing entries to `.gitignore` (creating it when absent).
    pub allow_gitignore_append: bool,
    /// Entries to append. When empty, stack defaults are derived from the
    /// manifests present at the project root.
    pub gitignore_entries: Vec<String>,
    /// Create missing files from the `templates` table.
    pub allow_templates: bool,
    /// Target path relative to the project root -> file contents.
    pub templates: BTreeMap<String, String>,
}

/// Weights of the deterministic health score.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scoring {
    pub error: i64,
    pub warn: i64,
    pub info: i64,
}

impl Default for Scoring {
    fn default() -> Self {
        Self {
            error: 10,
            warn: 3,
            info: 1,
        }
    }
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

/// The built-in `star-ladder` profile, with its tiers and default target.
///
/// `stars::evaluate` rates a project against it when the project's profile
/// declares no tiers of its own, so every project carries a rating. The
/// profile comes from the configuration embedded in the binary and is parsed
/// once.
pub fn builtin_ladder() -> &'static Profile {
    static LADDER: OnceLock<Profile> = OnceLock::new();
    LADDER.get_or_init(|| {
        parse_str(BUILTIN_CONFIG, "builtin configuration")
            .ok()
            .and_then(|mut config| config.profiles.remove(STAR_LADDER_PROFILE))
            .unwrap_or_default()
    })
}

fn find_workspace_config(target: &Path) -> Option<PathBuf> {
    // `scan` with no argument passes `""` or `.`, which has no parent; resolve
    // it against the current directory so the ancestor walk can start.
    let target = if target.as_os_str().is_empty() {
        Path::new(".")
    } else {
        target
    };
    let start = if target.is_dir() {
        target.to_path_buf()
    } else {
        target.parent()?.to_path_buf()
    };
    let start = start
        .canonicalize()
        .or_else(|_| std::env::current_dir().map(|cwd| cwd.join(&start)))
        .ok()?;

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
    let mut value: toml::Value = toml::from_str(contents)
        .map_err(|err| format!("invalid configuration in {origin}: {err}"))?;
    resolve_profiles(&mut value, origin)?;
    let mut config: Config = value
        .try_into()
        .map_err(|err| format!("invalid configuration in {origin}: {err}"))?;
    config.settings.default_profile = normalize_profile_name(&config.settings.default_profile);
    if config.profiles.is_empty() {
        return Err(format!("configuration in {origin} defines no profiles").into());
    }
    let names: Vec<String> = config.profiles.keys().cloned().collect();
    for name in names {
        let Some(modernize) = config
            .profiles
            .get_mut(&name)
            .and_then(|profile| profile.modernize.as_mut())
        else {
            continue;
        };
        modernize.to = normalize_profile_name(&modernize.to);
        let target = modernize.to.clone();
        if target == name || config.profile(&target).is_none() {
            return Err(format!(
                "invalid configuration in {origin}: profile \"{name}\" modernizes to {}profile \"{target}\"",
                if target == name { "itself, " } else { "unknown " }
            )
            .into());
        }
    }
    Ok(config)
}

/// Resolve every `extends` chain in the `[profiles]` table before the strict
/// schema is applied, so children inherit parent rules instead of repeating
/// them. Cycles and unknown parents are configuration errors.
fn resolve_profiles(value: &mut toml::Value, origin: &str) -> Result<()> {
    let Some(toml::Value::Table(profiles)) = value.get("profiles") else {
        return Ok(());
    };
    let profiles = normalize_profile_keys(profiles, origin)?;
    let mut resolved: BTreeMap<String, toml::Value> = BTreeMap::new();
    let mut stack: Vec<String> = Vec::new();

    for name in profiles.keys() {
        resolve_profile(name, &profiles, &mut resolved, &mut stack, origin)?;
    }

    if let Some(toml::Value::Table(table)) = value.get_mut("profiles") {
        *table = resolved.into_iter().collect();
    }
    Ok(())
}

/// Canonicalize every profile key and `extends` reference before inheritance
/// resolution, so `python_mypy` and `python-mypy` cannot drift apart.
fn normalize_profile_keys(
    profiles: &toml::map::Map<String, toml::Value>,
    origin: &str,
) -> Result<toml::map::Map<String, toml::Value>> {
    let mut normalized = toml::map::Map::new();
    for (name, value) in profiles {
        let canonical = normalize_profile_name(name);
        if normalized.contains_key(&canonical) {
            return Err(format!(
                "invalid configuration in {origin}: profile \"{name}\" normalizes to \"{canonical}\", which is already defined"
            )
            .into());
        }
        let mut value = value.clone();
        if let Some(table) = value.as_table_mut() {
            if let Some(toml::Value::Array(parents)) = table.get_mut("extends") {
                for parent in parents.iter_mut() {
                    if let Some(parent_name) = parent.as_str() {
                        *parent = toml::Value::String(normalize_profile_name(parent_name));
                    }
                }
            }
        }
        normalized.insert(canonical, value);
    }
    Ok(normalized)
}

fn resolve_profile(
    name: &str,
    profiles: &toml::map::Map<String, toml::Value>,
    resolved: &mut BTreeMap<String, toml::Value>,
    stack: &mut Vec<String>,
    origin: &str,
) -> Result<toml::Value> {
    if let Some(done) = resolved.get(name) {
        return Ok(done.clone());
    }
    if let Some(index) = stack.iter().position(|entry| entry == name) {
        let mut chain = stack[index..].to_vec();
        chain.push(name.to_string());
        return Err(format!(
            "invalid configuration in {origin}: profile inheritance cycle: {}",
            chain.join(" -> ")
        )
        .into());
    }
    let Some(toml::Value::Table(profile)) = profiles.get(name) else {
        return Err(format!(
            "invalid configuration in {origin}: profile \"{name}\" must be a table"
        )
        .into());
    };

    let mut child = profile.clone();
    normalize_profile(&mut child);
    let modes = read_modes(&child, name, origin)?;
    stack.push(name.to_string());

    let mut merged = toml::map::Map::new();
    for parent in string_array(child.get("extends")) {
        if !profiles.contains_key(&parent) {
            return Err(format!(
                "invalid configuration in {origin}: profile \"{name}\" extends unknown profile \"{parent}\""
            )
            .into());
        }
        let parent_value = resolve_profile(&parent, profiles, resolved, stack, origin)?;
        if let Some(parent_table) = parent_value.as_table() {
            merge_into(&mut merged, parent_table, &modes);
        }
    }

    merge_into(&mut merged, &child, &modes);
    stack.pop();

    let value = toml::Value::Table(merged);
    resolved.insert(name.to_string(), value.clone());
    Ok(value)
}

/// Accept the array settings the specification places directly on a profile
/// (`required_tools = [...]` next to `extends`) as well as the nested form.
fn normalize_profile(profile: &mut toml::map::Map<String, toml::Value>) {
    let mut checks = match profile.remove("checks") {
        Some(toml::Value::Table(table)) => table,
        _ => toml::map::Map::new(),
    };
    for key in [
        "required_tools",
        "forbidden_tools",
        "required_files",
        "forbidden_files",
    ] {
        if let Some(value) = profile.remove(key) {
            match checks.get_mut(key) {
                // Both spellings may be present; keep every entry instead of
                // silently dropping the top-level list.
                Some(toml::Value::Array(existing)) => {
                    if let toml::Value::Array(items) = &value {
                        for item in items {
                            if !existing.contains(item) {
                                existing.push(item.clone());
                            }
                        }
                    }
                }
                Some(_) => {}
                None => {
                    checks.insert(key.to_string(), value);
                }
            }
        }
    }
    if !checks.is_empty() {
        profile.insert("checks".to_string(), toml::Value::Table(checks));
    }

    if let Some(value) = profile.remove("advisory_tools") {
        let mut dependencies = match profile.remove("dependencies") {
            Some(toml::Value::Table(table)) => table,
            _ => toml::map::Map::new(),
        };
        if !dependencies.contains_key("advisory_tools") {
            dependencies.insert("advisory_tools".to_string(), value);
        }
        profile.insert("dependencies".to_string(), toml::Value::Table(dependencies));
    }
}

fn read_modes(
    profile: &toml::map::Map<String, toml::Value>,
    name: &str,
    origin: &str,
) -> Result<Inheritance> {
    let mut modes = Inheritance::default();
    let Some(toml::Value::Table(table)) = profile.get("inheritance") else {
        return Ok(modes);
    };

    for (key, value) in table {
        let mode = match value.as_str() {
            Some("replace") => MergeMode::Replace,
            Some("extend") => MergeMode::Extend,
            Some("clear") => MergeMode::Clear,
            Some(other) => {
                return Err(format!(
                    "invalid configuration in {origin}: profile \"{name}\" inheritance.{key}: unknown mode \"{other}\" (expected \"replace\", \"extend\" or \"clear\")"
                )
                .into());
            }
            None => {
                return Err(format!(
                    "invalid configuration in {origin}: profile \"{name}\" inheritance.{key} must be a string"
                )
                .into());
            }
        };
        match key.as_str() {
            "required_tools_mode" => modes.required_tools_mode = mode,
            "forbidden_tools_mode" => modes.forbidden_tools_mode = mode,
            "required_files_mode" => modes.required_files_mode = mode,
            "forbidden_files_mode" => modes.forbidden_files_mode = mode,
            "advisory_tools_mode" => modes.advisory_tools_mode = mode,
            other => {
                return Err(format!(
                    "invalid configuration in {origin}: profile \"{name}\" inheritance.{other} is not a known merge mode"
                )
                .into());
            }
        }
    }

    Ok(modes)
}

fn merge_into(
    target: &mut toml::map::Map<String, toml::Value>,
    source: &toml::map::Map<String, toml::Value>,
    modes: &Inheritance,
) {
    for (key, value) in source {
        match (target.get(key), value) {
            (Some(toml::Value::Table(existing)), toml::Value::Table(incoming)) => {
                let mut merged = existing.clone();
                merge_into(&mut merged, incoming, modes);
                target.insert(key.clone(), toml::Value::Table(merged));
            }
            (Some(toml::Value::Array(existing)), toml::Value::Array(incoming)) => {
                let merged = merge_arrays(key, existing, incoming, modes);
                target.insert(key.clone(), toml::Value::Array(merged));
            }
            _ => {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

fn merge_arrays(
    key: &str,
    inherited: &[toml::Value],
    child: &[toml::Value],
    modes: &Inheritance,
) -> Vec<toml::Value> {
    match modes.mode_for(key) {
        MergeMode::Replace => {
            if child.is_empty() {
                inherited.to_vec()
            } else {
                child.to_vec()
            }
        }
        MergeMode::Extend => {
            let mut merged = inherited.to_vec();
            for value in child {
                if !merged.contains(value) {
                    merged.push(value.clone());
                }
            }
            merged
        }
        MergeMode::Clear => child.to_vec(),
    }
}

fn string_array(value: Option<&toml::Value>) -> Vec<String> {
    match value {
        Some(toml::Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladder_aliases_and_level_are_accepted() {
        let config = parse_str(
            r#"
[profiles.strict]
level = 5

[profiles.strict.stars.2]
require_timeout_minutes = true
require_lockfiles = true
forbid_wildcard_dependencies = true
required_oss_files = ["LICENSE"]
"#,
            "test",
        )
        .unwrap();
        let profile = &config.profiles["strict"];
        assert_eq!(profile.level, Some(5));
        let tier = &profile.stars["2"];
        assert!(tier.require_job_timeouts);
        assert!(tier.require_lockfile);
        assert!(tier.forbid_wildcard_deps);
        assert_eq!(tier.required_files, vec!["LICENSE"]);
    }

    #[test]
    fn profile_separators_are_normalized() {
        let config = parse_str(
            r#"
[settings]
default_profile = "my_profile"

[profiles.my-profile]

[profiles.child]
extends = ["my_profile"]
"#,
            "test",
        )
        .unwrap();

        assert_eq!(config.settings.default_profile, "my-profile");
        assert!(config.profile("my_profile").is_some());
        assert!(config.profile("my-profile").is_some());
        assert_eq!(config.profiles["child"].extends, vec!["my-profile"]);
    }

    #[test]
    fn checks_accept_the_legacy_spellings_of_their_keys() {
        let config = parse_str(
            r#"
[profiles.legacy.checks]
required_oss_files = ["LICENSE"]
require_lockfiles = true
forbid_wildcard_dependencies = true

[profiles.legacy.ci]
require_token_permissions = true
require_job_timeouts = true
"#,
            "test",
        )
        .expect("legacy spellings");
        let profile = &config.profiles["legacy"];
        assert_eq!(profile.checks.required_files, vec!["LICENSE"]);
        assert!(profile.checks.require_lockfile);
        assert!(profile.checks.forbid_wildcard_deps);
        let ci = profile.ci.as_ref().expect("ci section");
        assert!(ci.require_permissions);
        assert!(ci.require_timeout_minutes);
    }

    #[test]
    fn legacy_gold_oss_normalizes_to_sealed() {
        let config = parse_str(
            r#"
[profiles.gold-oss]

[profiles.child]
extends = ["gold-oss"]
"#,
            "test",
        )
        .unwrap();

        assert!(config.profiles.contains_key("sealed"), "{config:?}");
        assert!(config.profile("gold-oss").is_some());
        assert!(config.profile("gold_oss").is_some());
        assert_eq!(config.profile("gold-oss").unwrap().0, "sealed");
        assert_eq!(config.profiles["child"].extends, vec!["sealed"]);
    }

    #[test]
    fn builtin_top_tier_profile_is_sealed() {
        let config = parse_str(BUILTIN_CONFIG, "builtin").unwrap();
        let (name, profile) = config.profile(LEGACY_GOLD_OSS_PROFILE).expect("sealed");
        assert_eq!(name, SEALED_PROFILE);
        assert_eq!(profile.extends, vec!["supply-chain", "repo-hygiene"]);
    }

    #[test]
    fn renamed_builtin_profiles_resolve_from_their_former_names() {
        let config = parse_str(BUILTIN_CONFIG, "builtin").unwrap();
        assert_eq!(
            config.profile("star-ladder").unwrap().0,
            STAR_LADDER_PROFILE
        );
        assert_eq!(config.profile("star_ladder").unwrap().0, "oss");
        assert_eq!(config.profile("python-slow").unwrap().0, "python-classic");
        assert!(
            !builtin_ladder().stars.is_empty(),
            "the oss ladder is the default"
        );
    }

    #[test]
    fn colliding_normalized_profile_names_are_rejected() {
        let error = parse_str("[profiles.foo_bar]\n\n[profiles.foo-bar]\n", "test").unwrap_err();
        assert!(
            error.to_string().contains("normalizes to"),
            "error: {error}"
        );
    }
}
