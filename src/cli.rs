//! Command line interface definition.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::report::Severity;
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
    pub fn severity(self) -> Severity {
        match self {
            FailOn::Error => Severity::Error,
            FailOn::Warn => Severity::Warn,
            FailOn::Info => Severity::Info,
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
