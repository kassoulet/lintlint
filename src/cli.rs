//! Command line interface definition.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::checks::Category;
use crate::reporter::OutputFormat;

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
    /// Inspect the configured profiles
    Profile(ProfileArgs),
}

#[derive(Args, Debug)]
pub struct ScanArgs {
    /// Directory to scan: a single repository or a workspace of repositories
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Force a profile instead of auto-detecting it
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

    /// Treat warnings as errors
    #[arg(long)]
    pub strict: bool,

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
pub struct BaselineArgs {
    /// Directory to scan: a single repository or a workspace of repositories
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// File the baseline is written to
    #[arg(short = 'o', long, default_value = ".lintlint-baseline.json")]
    pub output: PathBuf,

    /// Force a profile instead of auto-detecting it
    #[arg(short = 'p', long)]
    pub profile: Option<String>,

    /// Path to a .lintlint.toml configuration file
    #[arg(short = 'c', long)]
    pub config: Option<PathBuf>,

    /// Number of worker threads (default: logical CPU count)
    #[arg(short = 'j', long)]
    pub jobs: Option<usize>,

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
            baseline: None,
            since: None,
            dirty_only: false,
            only: None,
            skip: None,
            strict: false,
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
}
