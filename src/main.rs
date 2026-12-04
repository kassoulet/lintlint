mod checks;
mod cli;
mod config;
mod profile;
mod report;
mod reporter;
mod scanner;

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::Parser;
use rayon::prelude::*;

use crate::cli::{Cli, Command, ProfileCommand, ScanArgs};
use crate::config::{Config, Profile, Result};
use crate::report::{ProjectReport, Severity, Violation, WorkspaceReport};
use crate::reporter::OutputFormat;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("lintlint: {err}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<u8> {
    match cli.command {
        Command::Scan(args) => run_scan(args),
        Command::Profile(args) => match args.command {
            ProfileCommand::List { name, config } => run_profile_list(name, config),
        },
    }
}

fn run_scan(args: ScanArgs) -> Result<u8> {
    if !args.path.exists() {
        return Err(format!("target path does not exist: {}", args.path.display()).into());
    }
    if !args.path.is_dir() {
        return Err(format!("target is not a directory: {}", args.path.display()).into());
    }

    let loaded = config::resolve(args.config.as_deref(), &args.path)?;
    let config_source = loaded.source_label();
    let config = loaded.config;
    if args.verbose {
        eprintln!("config: {config_source}");
    }

    if let Some(name) = &args.profile {
        if !config.profiles.contains_key(name.as_str()) {
            let available = config
                .profiles
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!("unknown profile \"{name}\" (available: {available})").into());
        }
    }

    let started = Instant::now();
    let markers = profile::detection_markers(&config.profiles);
    let projects = scanner::discover(&args.path, &config.settings, &markers)?;

    let mut pool = rayon::ThreadPoolBuilder::new();
    if let Some(jobs) = args.jobs {
        pool = pool.num_threads(jobs.max(1));
    }
    let pool = pool.build()?;

    let forced_profile = args.profile.as_ref();
    let fallback = if config.settings.default_profile != "auto" {
        config.profiles.get(&config.settings.default_profile)
    } else {
        None
    };
    let verbose = args.verbose;
    let config = &config;

    let mut reports: Vec<ProjectReport> = pool.install(|| {
        projects
            .par_iter()
            .map(|project| {
                let matched: Option<(String, &Profile)> = match forced_profile {
                    Some(name) => config
                        .profiles
                        .get(name.as_str())
                        .map(|profile| (name.clone(), profile)),
                    None => match profile::detect(&project.root, &config.profiles) {
                        Some((name, profile)) => Some((name.to_string(), profile)),
                        None => fallback
                            .map(|profile| (config.settings.default_profile.clone(), profile)),
                    },
                };

                match matched {
                    Some((name, profile)) => {
                        if verbose {
                            eprintln!("{} -> {name}", project.root.display());
                        }
                        checks::analyze(&project.root, &name, profile, &config.settings)
                    }
                    None => {
                        let mut skipped = ProjectReport::skipped(&project.root);
                        skipped.violations.push(Violation::new(
                            "profile",
                            Severity::Info,
                            "no profile matched (adjust the detect rules or pass --profile)",
                        ));
                        skipped
                    }
                }
            })
            .collect()
    });

    if reports.is_empty() {
        let mut skipped = ProjectReport::skipped(&args.path);
        skipped.violations.push(Violation::new(
            "discovery",
            Severity::Info,
            "no project markers found (looked for pyproject.toml, Cargo.toml, package.json, .git)",
        ));
        reports.push(skipped);
    }

    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let target = args
        .path
        .canonicalize()
        .unwrap_or_else(|_| args.path.clone())
        .display()
        .to_string();
    let report = WorkspaceReport::new(Some(config_source), target, elapsed_ms, reports);

    let colorize = args.format == OutputFormat::Human
        && std::io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none();
    colored::control::set_override(colorize);

    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    reporter::write(&report, args.format, &mut handle)?;
    handle.flush()?;
    drop(handle);

    let threshold = args.fail_on.severity();
    let exceeded = report
        .projects
        .iter()
        .flat_map(|project| project.violations.iter())
        .any(|violation| violation.severity >= threshold);

    Ok(if exceeded { 1 } else { 0 })
}

fn run_profile_list(name: Option<String>, config_path: Option<PathBuf>) -> Result<u8> {
    let loaded = config::resolve(config_path.as_deref(), Path::new("."))?;
    let source = loaded.source_label();
    let config: Config = loaded.config;
    let mut out = std::io::stdout().lock();

    if let Some(name) = name {
        let Some(profile) = config.profiles.get(&name) else {
            let available = config
                .profiles
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!("unknown profile \"{name}\" (available: {available})").into());
        };
        writeln!(out, "Profile: {name}")?;
        writeln!(
            out,
            "  description:  {}",
            profile.description.as_deref().unwrap_or("-")
        )?;
        writeln!(out, "  detect all:   {}", join_or(&profile.detect_all))?;
        writeln!(out, "  detect any:   {}", join_or(&profile.detect_any))?;
        writeln!(out, "  require git:  {}", profile.checks.require_git)?;
        writeln!(
            out,
            "  pre-commit:   {}",
            profile.checks.require_pre_commit_config
        )?;
        writeln!(
            out,
            "  hooks:        {}",
            join_or(&profile.checks.require_installed_hooks)
        )?;
        writeln!(out, "  require CI:   {}", profile.checks.require_ci)?;
        writeln!(
            out,
            "  required:     {}",
            join_or(&profile.checks.required_tools)
        )?;
        writeln!(
            out,
            "  forbidden:    {}",
            join_or(&profile.checks.forbidden_tools)
        )?;
        writeln!(
            out,
            "  files:        {}",
            join_or(&profile.checks.required_files)
        )?;
        if profile.toml_sections.is_empty() {
            writeln!(out, "  sections:     -")?;
        } else {
            for (file, sections) in &profile.toml_sections {
                writeln!(out, "  sections:     {file}: {}", sections.join(", "))?;
            }
        }
        if let Some(ci) = &profile.ci {
            writeln!(
                out,
                "  ci triggers:  {}",
                join_or(&ci.required_workflow_triggers)
            )?;
            writeln!(out, "  ci steps:     {}", join_or(&ci.required_steps))?;
        }
        return Ok(0);
    }

    writeln!(out, "lintlint v{} - Profiles", env!("CARGO_PKG_VERSION"))?;
    writeln!(out, "Config: {source}")?;
    writeln!(out, "Default profile: {}", config.settings.default_profile)?;
    writeln!(
        out,
        "Ignored directories: {}",
        config.settings.ignore_directories.join(", ")
    )?;
    writeln!(out)?;

    for (name, profile) in &config.profiles {
        writeln!(
            out,
            "{name}  {}",
            profile.description.as_deref().unwrap_or("")
        )?;
        writeln!(
            out,
            "  detect: all of [{}]{}",
            join_or(&profile.detect_all),
            if profile.detect_any.is_empty() {
                String::new()
            } else {
                format!(" or any of [{}]", join_or(&profile.detect_any))
            }
        )?;
        let enabled = check_summary(profile);
        if !enabled.is_empty() {
            writeln!(out, "  checks: {}", enabled.join(", "))?;
        }
        if !profile.checks.required_tools.is_empty() {
            writeln!(
                out,
                "  required tools: {}",
                join_or(&profile.checks.required_tools)
            )?;
        }
        if !profile.checks.forbidden_tools.is_empty() {
            writeln!(
                out,
                "  forbidden tools: {}",
                join_or(&profile.checks.forbidden_tools)
            )?;
        }
        writeln!(out)?;
    }
    Ok(0)
}

fn check_summary(profile: &Profile) -> Vec<&'static str> {
    let mut names = Vec::new();
    if profile.checks.require_git {
        names.push("git");
    }
    if profile.checks.require_pre_commit_config {
        names.push("pre-commit config");
    }
    if !profile.checks.require_installed_hooks.is_empty() {
        names.push("installed hooks");
    }
    if profile.checks.require_ci {
        names.push("ci");
    }
    if !profile.checks.required_tools.is_empty() {
        names.push("required tools");
    }
    if !profile.checks.forbidden_tools.is_empty() {
        names.push("forbidden tools");
    }
    if !profile.checks.required_files.is_empty() {
        names.push("required files");
    }
    if !profile.toml_sections.is_empty() {
        names.push("toml sections");
    }
    if profile.ci.as_ref().is_some_and(|ci| {
        !ci.required_workflow_triggers.is_empty() || !ci.required_steps.is_empty()
    }) {
        names.push("ci triggers/steps");
    }
    names.push("hygiene");
    names
}

fn join_or(items: &[String]) -> String {
    if items.is_empty() {
        "-".to_string()
    } else {
        items.join(", ")
    }
}
