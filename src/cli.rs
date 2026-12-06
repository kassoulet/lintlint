//! Command line interface definition.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::checks::Category;
use crate::fix::FixCategory;
use crate::reporter::OutputFormat;
use crate::workspace::WorkspaceFormat;

#[derive(Parser, Debug)]
#[command(
    name = "lintlint",
    version,
    about = "Fast, local-first workspace auditor for repository hygiene, git hooks, CI and toolchains",
    arg_required_else_help = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Audit one or more project roots in a workspace
    Scan(ScanArgs),
    /// Record the current findings as a baseline file
    Baseline(BaselineArgs),
    /// Explain a rule, or list every rule with its category and star level
    Explain(ExplainArgs),
    /// Inspect the configured profiles
    Profile(ProfileArgs),
    /// Compare toolchains, CI and hook setups across a workspace
    WorkspaceReport(WorkspaceArgs),
}

#[derive(Args, Debug)]
pub struct ScanArgs {
    /// Directories to scan: repositories or workspaces of repositories
    #[arg(value_name = "PATH", default_value = ".")]
    pub path: Vec<PathBuf>,

    /// Force one or more profiles (comma-separated) instead of auto-detecting
    #[arg(short = 'p', long)]
    pub profile: Option<String>,

    /// Path to a .lintlint.toml configuration file
    #[arg(short = 'c', long)]
    pub config: Option<PathBuf>,

    /// Output format
    #[arg(short = 'f', long, value_enum, default_value = "human")]
    pub format: OutputFormat,

    /// Lowest severity that makes the command exit with code 1
    #[arg(long, value_enum, default_value = "error")]
    pub fail_on: FailOn,

    /// Number of worker threads (default: logical CPU count)
    #[arg(short = 'j', long)]
    pub jobs: Option<usize>,

    /// Traversal depth below each target: `0` scans only the target folder
    /// (default: settings.max_depth)
    #[arg(long, value_name = "LEVEL")]
    pub max_depth: Option<usize>,

    /// Compare findings against a baseline and report new or resolved violations
    #[arg(long, value_name = "PATH")]
    pub baseline: Option<PathBuf>,

    /// Only audit projects with changes since this git ref (branch, tag, HEAD~N)
    #[arg(long, value_name = "GIT_REF")]
    pub since: Option<String>,

    /// Only audit projects with untracked or uncommitted changes
    #[arg(long, visible_alias = "changed-only")]
    pub dirty_only: bool,

    /// Run only these check categories
    #[arg(long, value_enum, value_delimiter = ',', value_name = "CHECKS")]
    pub only: Option<Vec<Category>>,

    /// Skip these check categories
    #[arg(long, value_enum, value_delimiter = ',', value_name = "CHECKS")]
    pub skip: Option<Vec<Category>>,

    /// Report stale inline suppressions even when --only/--skip is active
    #[arg(long)]
    pub report_stale_suppressions: bool,

    /// Skip machine-local checks that cannot pass in a CI checkout
    #[arg(long)]
    pub ci: bool,

    /// Require GitHub Actions to be pinned to a full commit SHA
    #[arg(long)]
    pub require_sha_pins: bool,

    /// Fail unless the project reaches this star level (1-5); otherwise stars
    /// are reported without gating the scan
    #[arg(long, value_name = "LEVEL", value_parser = clap::value_parser!(u8).range(1..=5))]
    pub enforce_stars: Option<u8>,

    /// Skip every check attached to a star level above this one and cap the
    /// rating here for this scan (1-5)
    #[arg(long, value_name = "LEVEL", value_parser = clap::value_parser!(u8).range(1..=5))]
    pub target_level: Option<u8>,

    /// Print the resolved check-to-star-level map and exit
    #[arg(long)]
    pub check_levels: bool,

    /// Treat warnings as errors
    #[arg(long)]
    pub strict: bool,

    /// Apply the safe automated fixes enabled for this profile
    #[arg(long)]
    pub fix: bool,

    /// Preview the planned fixes and badges without writing anything
    #[arg(long)]
    pub dry_run: bool,

    /// Only plan these fix actions
    #[arg(long, value_enum, value_delimiter = ',', value_name = "ACTIONS")]
    pub fix_only: Option<Vec<FixCategory>>,

    /// Never plan these fix actions
    #[arg(long, value_enum, value_delimiter = ',', value_name = "ACTIONS")]
    pub skip_fix: Option<Vec<FixCategory>>,

    /// Write a self-contained HTML report to this file
    #[arg(long, value_name = "PATH")]
    pub html: Option<PathBuf>,

    /// Add a shields.io star rating badge to each project's README (Markdown,
    /// reStructuredText or AsciiDoc); with --dry-run, print it instead
    #[arg(long)]
    pub badge: bool,

    /// Print the JSON report schema and exit
    #[arg(long)]
    pub json_schema: bool,

    /// Print the resolved configuration and profile assignments to stderr
    #[arg(short = 'v', long)]
    pub verbose: bool,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailOn {
    Error,
    Warn,
    Info,
}

impl FailOn {
    pub fn severity(self) -> crate::report::Severity {
        use crate::report::Severity;
        match self {
            FailOn::Error => Severity::Error,
            FailOn::Warn => Severity::Warn,
            FailOn::Info => Severity::Info,
        }
    }
}

#[derive(Args, Debug)]
pub struct ExplainArgs {
    /// Rule ID to describe; omit to list every rule
    #[arg(value_name = "RULE")]
    pub rule: Option<String>,
}

#[derive(Args, Debug)]
pub struct BaselineArgs {
    /// Directories to scan: repositories or workspaces of repositories
    #[arg(value_name = "PATH", default_value = ".")]
    pub path: Vec<PathBuf>,

    /// File the baseline is written to
    #[arg(short = 'o', long, default_value = ".lintlint-baseline.json")]
    pub output: PathBuf,

    /// Force one or more profiles (comma-separated) instead of auto-detecting
    #[arg(short = 'p', long)]
    pub profile: Option<String>,

    /// Path to a .lintlint.toml configuration file
    #[arg(short = 'c', long)]
    pub config: Option<PathBuf>,

    /// Number of worker threads (default: logical CPU count)
    #[arg(short = 'j', long)]
    pub jobs: Option<usize>,

    /// Traversal depth below each target: `0` scans only the target folder
    /// (default: settings.max_depth)
    #[arg(long, value_name = "LEVEL")]
    pub max_depth: Option<usize>,

    /// Print the resolved configuration and profile assignments to stderr
    #[arg(short = 'v', long)]
    pub verbose: bool,
}

impl BaselineArgs {
    /// Audit options for the baseline run: full scan, human report unused.
    pub fn as_scan(&self) -> ScanArgs {
        ScanArgs {
            path: self.path.clone(),
            profile: self.profile.clone(),
            config: self.config.clone(),
            format: OutputFormat::Human,
            fail_on: FailOn::Error,
            jobs: self.jobs,
            max_depth: self.max_depth,
            baseline: None,
            since: None,
            dirty_only: false,
            only: None,
            skip: None,
            report_stale_suppressions: false,
            ci: false,
            require_sha_pins: false,
            enforce_stars: None,
            target_level: None,
            check_levels: false,
            strict: false,
            fix: false,
            dry_run: false,
            fix_only: None,
            skip_fix: None,
            html: None,
            badge: false,
            json_schema: false,
            verbose: self.verbose,
        }
    }
}

#[derive(Args, Debug)]
pub struct WorkspaceArgs {
    /// Directories to scan: repositories or workspaces of repositories
    #[arg(value_name = "PATH", default_value = ".")]
    pub path: Vec<PathBuf>,

    /// Force one or more profiles (comma-separated) instead of auto-detecting
    #[arg(short = 'p', long)]
    pub profile: Option<String>,

    /// Path to a .lintlint.toml configuration file
    #[arg(short = 'c', long)]
    pub config: Option<PathBuf>,

    /// Output format
    #[arg(short = 'f', long, value_enum, default_value = "human")]
    pub format: WorkspaceFormat,

    /// Number of worker threads (default: logical CPU count)
    #[arg(short = 'j', long)]
    pub jobs: Option<usize>,

    /// Traversal depth below each target: `0` scans only the target folder
    /// (default: settings.max_depth)
    #[arg(long, value_name = "LEVEL")]
    pub max_depth: Option<usize>,

    /// Print the resolved configuration and profile assignments to stderr
    #[arg(short = 'v', long)]
    pub verbose: bool,
}

impl WorkspaceArgs {
    /// Audit options for the workspace report.
    pub fn as_scan(&self) -> ScanArgs {
        ScanArgs {
            path: self.path.clone(),
            profile: self.profile.clone(),
            config: self.config.clone(),
            format: OutputFormat::Human,
            fail_on: FailOn::Error,
            jobs: self.jobs,
            max_depth: self.max_depth,
            baseline: None,
            since: None,
            dirty_only: false,
            only: None,
            skip: None,
            report_stale_suppressions: false,
            ci: false,
            require_sha_pins: false,
            enforce_stars: None,
            target_level: None,
            check_levels: false,
            strict: false,
            fix: false,
            dry_run: false,
            fix_only: None,
            skip_fix: None,
            html: None,
            badge: false,
            json_schema: false,
            verbose: self.verbose,
        }
    }
}

#[derive(Args, Debug)]
pub struct ProfileArgs {
    #[command(subcommand)]
    pub command: ProfileCommand,
}

#[derive(Subcommand, Debug)]
pub enum ProfileCommand {
    /// List configured profiles, or describe one in detail
    List {
        /// Profile name to describe
        name: Option<String>,

        /// Path to a .lintlint.toml configuration file
        #[arg(short = 'c', long)]
        config: Option<PathBuf>,
    },
    /// Validate profile definitions and inheritance chains
    Validate {
        /// Path to a .lintlint.toml configuration file
        #[arg(short = 'c', long)]
        config: Option<PathBuf>,
    },
    /// Explain why each profile does or does not detect a project
    Why {
        /// Project root to test
        #[arg(value_name = "PATH", default_value = ".")]
        path: PathBuf,

        /// Path to a .lintlint.toml configuration file
        #[arg(short = 'c', long)]
        config: Option<PathBuf>,
    },
}
