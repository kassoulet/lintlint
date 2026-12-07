mod badge;
mod baseline;
mod checks;
mod cli;
mod config;
mod diff;
mod fix;
mod html;
mod profile;
mod report;
mod reporter;
#[cfg(test)]
mod requirements;
mod rules;
mod scanner;
mod stars;
mod workspace;

use std::collections::HashSet;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::Parser;
use rayon::prelude::*;

use crate::cli::{
    BaselineArgs, Cli, Command, ExplainArgs, ProfileCommand, ScanArgs, WorkspaceArgs,
};
use crate::config::{Config, Profile, Result};
use crate::report::{
    BaselineReport, CheckOutcome, ProjectReport, Severity, ShaPinMode, Violation, WorkspaceReport,
};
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
        Command::Explain(args) => run_explain(args),
        Command::Baseline(args) => run_baseline(args),
        Command::Profile(args) => match args.command {
            ProfileCommand::List { name, config } => run_profile_list(name, config),
            ProfileCommand::Validate { config } => run_profile_validate(config),
            ProfileCommand::Why { path, config } => run_profile_why(path, config),
        },
        Command::WorkspaceReport(args) => run_workspace_report(args),
    }
}

fn run_scan(args: ScanArgs) -> Result<u8> {
    if args.json_schema {
        let mut handle = std::io::stdout().lock();
        reporter::write_schema(&mut handle)?;
        handle.flush()?;
        return Ok(0);
    }

    if args.check_levels {
        print_check_levels(&args)?;
        return Ok(0);
    }

    let mut report = audit(&args)?;
    apply_baseline(&mut report, args.baseline.as_deref(), &args.path)?;
    let mut fix_failed = false;
    let mut repaired = false;

    if args.fix || args.dry_run {
        let fix_filter = fix::FixFilter::new(
            args.fix_only.clone().unwrap_or_default(),
            args.skip_fix.clone().unwrap_or_default(),
        );
        let applying = args.fix && !args.dry_run;
        let mut errors = Vec::new();
        for project in &mut report.projects {
            project
                .fixes
                .retain(|action| fix_filter.allows(action.action));
            if applying {
                errors.extend(fix::apply_all(&mut project.fixes));
            }
        }
        fix_failed = !errors.is_empty();
        for error in errors {
            eprintln!("lintlint: fix failed: {error}");
        }
        repaired = applying
            && report
                .projects
                .iter()
                .any(|project| project.fixes.iter().any(|action| action.applied));
        if !applying {
            let mut planned = 0;
            for project in &report.projects {
                for action in &project.fixes {
                    planned += 1;
                    match action.preview() {
                        Some((target, diff)) => {
                            eprintln!(
                                "# {}/{} ({}, {})",
                                project.root,
                                target,
                                action.description,
                                action.risk.label()
                            );
                            for line in diff.lines() {
                                eprintln!("{line}");
                            }
                            eprintln!();
                        }
                        None => eprintln!(
                            "# {}/{}: {}",
                            project.root, action.target, action.description
                        ),
                    }
                }
            }
            if planned > 0 {
                eprintln!("dry run: {planned} fix action(s) planned, no files were changed");
            }
        }
        report.refresh_summary();
    }

    // Findings that `--fix` just repaired must not fail the same run: audit the
    // tree again now that the files are on disk. The applied actions replace
    // the fresh plan so the report still shows what was written.
    if repaired {
        let previous = report;
        let mut fresh = audit(&args)?;
        for project in &mut fresh.projects {
            if let Some(old) = previous
                .projects
                .iter()
                .find(|old| old.root == project.root)
            {
                project.fixes = old.fixes.clone();
            }
        }
        fresh.elapsed_ms += previous.elapsed_ms;
        fresh.refresh_summary();
        apply_baseline(&mut fresh, args.baseline.as_deref(), &args.path)?;
        report = fresh;
    }

    if let Some(path) = &args.html {
        html::write(&report, path)
            .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    }

    if args.badge {
        let planned = badge::plan(&report);
        if args.dry_run {
            // Keep stdout the report and show the snippets a dry run would
            // write, together with the file they belong in.
            for target in &planned {
                eprintln!("# {}", target.path.display());
                for line in target.lines() {
                    eprintln!("{line}");
                }
                eprintln!();
            }
            if !planned.is_empty() {
                eprintln!(
                    "dry run: {} badge(s) planned, no files were changed",
                    planned.len()
                );
            }
        } else {
            let written = badge::apply(&planned)?;
            if args.verbose {
                eprintln!("badge: {written} README file(s) updated");
            }
        }
    }

    let colorize = args.format == OutputFormat::Human
        && std::io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none();
    colored::control::set_override(colorize);

    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    reporter::write(&report, args.format, args.verbose, &mut handle)?;
    handle.flush()?;
    drop(handle);

    // `--strict` means "warnings fail"; it must not loosen an explicit
    // `--fail-on info` to the warn threshold.
    let threshold = if args.strict {
        args.fail_on.severity().min(Severity::Warn)
    } else {
        args.fail_on.severity()
    };
    let exceeded = report
        .projects
        .iter()
        .flat_map(|project| project.violations.iter())
        .any(|violation| violation.severity >= threshold);

    Ok(if exceeded || fix_failed { 1 } else { 0 })
}

/// Print the configured check-to-star-level map, one line per check, and exit.
///
/// The listing merges the built-in ladder with every configured profile, so it
/// shows what the scan resolves before any project is inspected.
fn print_check_levels(args: &ScanArgs) -> Result<()> {
    let loaded = config::resolve(
        args.config.as_deref(),
        args.path
            .first()
            .map(PathBuf::as_path)
            .unwrap_or(Path::new(".")),
    )?;
    let profiles: Vec<(&str, &Profile)> = loaded
        .config
        .profiles
        .iter()
        .map(|(name, profile)| (name.as_str(), profile))
        .collect();
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    writeln!(handle, "Check levels from {}", loaded.source_label())?;
    for (check, level) in stars::check_levels(&profiles) {
        writeln!(handle, "{level}  {:<10}  {check}", stars::tier_name(level))?;
    }
    handle.flush()?;
    Ok(())
}

/// Apply the baseline file to `report`, recording the comparison for output.
fn apply_baseline(
    report: &mut WorkspaceReport,
    path: Option<&Path>,
    targets: &[PathBuf],
) -> Result<()> {
    let Some(path) = path else {
        return Ok(());
    };
    let loaded =
        baseline::Baseline::load(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let target = baseline::base(targets);
    let diff = loaded.apply(report, &target);
    report.baseline = Some(BaselineReport {
        path: path.display().to_string(),
        suppressed: diff.suppressed,
        resolved: diff.resolved,
    });
    report.refresh_summary();
    Ok(())
}

/// Describe one rule, or list every registered rule with its level.
fn run_explain(args: ExplainArgs) -> Result<u8> {
    use std::io::Write;

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    match &args.rule {
        Some(id) => {
            let Some(rule) = rules::find(id) else {
                return Err(
                    format!("unknown rule \"{id}\" (run `lintlint explain` to list them)").into(),
                );
            };
            writeln!(out, "{}", rule.id)?;
            writeln!(out, "  summary:    {}", rule.summary)?;
            writeln!(
                out,
                "  category:   {}",
                rules::category_label(rule.category)
            )?;
            writeln!(
                out,
                "  star level: {}",
                match rule.level {
                    Some(level) => format!("{level} ({})", stars::tier_name(level)),
                    None => "not part of the star ladder".to_string(),
                }
            )?;
            writeln!(
                out,
                "  fix:        {}",
                match rules::fix_label(rule.fix) {
                    Some(action) => format!("--fix ({action})"),
                    None => "none (reported only)".to_string(),
                }
            )?;
            writeln!(
                out,
                "  suppress:   # lintlint-ignore: {} -- <reason>",
                rule.id
            )?;
        }
        None => {
            writeln!(
                out,
                "{:<26} {:<4} {:<12} SUMMARY",
                "RULE", "LVL", "CATEGORY"
            )?;
            for rule in rules::RULES {
                writeln!(
                    out,
                    "{:<26} {:<4} {:<12} {}",
                    rule.id,
                    rule.level
                        .map(|level| level.to_string())
                        .unwrap_or_else(|| "-".to_string()),
                    rules::category_label(rule.category),
                    rule.summary
                )?;
            }
        }
    }
    out.flush()?;
    Ok(0)
}

fn run_baseline(args: BaselineArgs) -> Result<u8> {
    let scan = args.as_scan();
    let report = audit(&scan)?;
    let snapshot = baseline::Baseline::from_report(&report, &baseline::base(&scan.path));
    snapshot.save(&args.output)?;
    let count = snapshot.entries.len();
    println!(
        "Wrote {count} baseline entr{} to {}",
        if count == 1 { "y" } else { "ies" },
        args.output.display()
    );
    Ok(0)
}

/// Run the audit described by `args` and build the workspace report.
fn audit(args: &ScanArgs) -> Result<WorkspaceReport> {
    audit_with(args, None)
}

/// Audit with an already resolved configuration, so callers that need the
/// settings themselves do not parse it twice.
fn audit_with(args: &ScanArgs, loaded: Option<config::LoadedConfig>) -> Result<WorkspaceReport> {
    for path in &args.path {
        if !path.exists() {
            return Err(format!("target path does not exist: {}", path.display()).into());
        }
        if !path.is_dir() {
            return Err(format!("target is not a directory: {}", path.display()).into());
        }
    }

    let mut loaded = match loaded {
        Some(loaded) => loaded,
        // Configuration comes from the first target: it drives the workspace
        // settings, while projects may still carry their own nested config.
        None => config::resolve(
            args.config.as_deref(),
            args.path
                .first()
                .map(PathBuf::as_path)
                .unwrap_or(Path::new(".")),
        )?,
    };
    if let Some(depth) = args.max_depth {
        loaded.config.settings.max_depth = depth;
    }

    let config_source = loaded.source_label();
    let config = loaded.config;
    if args.verbose {
        eprintln!("config: {config_source}");
    }

    if config.settings.default_profile != "auto"
        && config.profile(&config.settings.default_profile).is_none()
    {
        return Err(format!(
            "default_profile \"{}\" is not defined in {config_source}",
            config.settings.default_profile
        )
        .into());
    }

    if let Some(names) = &args.profile {
        for name in names
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            if config.profile(name).is_none() {
                let available = config
                    .profiles
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(format!("unknown profile \"{name}\" (available: {available})").into());
            }
        }
    }

    let started = Instant::now();
    let markers = profile::detection_markers(&config.profiles);
    let mut projects = scanner::discover_all(&args.path, &config.settings, &markers)?;

    let filtering = args.since.is_some() || args.dirty_only;
    if filtering {
        let selection = diff::filter(
            projects,
            args.since.as_deref(),
            args.dirty_only,
            &config.settings,
        )?;
        if args.verbose {
            for note in &selection.notes {
                eprintln!("{note}");
            }
        }
        projects = selection.projects;
    }

    let mut pool = rayon::ThreadPoolBuilder::new();
    if let Some(jobs) = args.jobs {
        pool = pool.num_threads(jobs.max(1));
    }
    let pool = pool.build()?;

    // A nested `.lintlint.toml` applies to the project that contains it. An
    // explicit `--config` or `--profile` is a global override and wins.
    let mut nested_configs: Vec<Option<Config>> = if args.config.is_some() || args.profile.is_some()
    {
        vec![None; projects.len()]
    } else {
        projects
            .iter()
            .map(|project| load_nested_config(&project.root))
            .collect::<Result<_>>()?
    };
    if let Some(depth) = args.max_depth {
        for nested in nested_configs.iter_mut().flatten() {
            nested.settings.max_depth = depth;
        }
    }

    let layouts: Vec<checks::Layout> = projects
        .iter()
        .map(|project| checks::Layout {
            parent: project
                .parent
                .as_ref()
                .map(|root| report::display_path(root)),
            // Nested project roots report their own findings.
            nested: projects
                .iter()
                .filter(|candidate| {
                    candidate.root != project.root && candidate.root.starts_with(&project.root)
                })
                .map(|candidate| candidate.root.clone())
                .collect(),
            // The nearest enclosing workspace root provides CI, tool
            // configuration and the lockfile for its members. A repository
            // that declares no workspace still covers its sub-projects through
            // its root configuration, so fall back to the repository root.
            workspace: projects
                .iter()
                .filter(|candidate| {
                    candidate.root != project.root
                        && project.root.starts_with(&candidate.root)
                        && scanner::is_workspace_root(&candidate.root)
                })
                .max_by_key(|candidate| candidate.root.components().count())
                .map(|candidate| candidate.root.clone())
                .or_else(|| {
                    let root = scanner::repository_root(&project.root)?;
                    (root != project.root).then_some(root)
                }),
        })
        .collect();

    let forced_profile = args.profile.as_ref();
    let verbose = args.verbose;
    let plan_fixes = args.fix || args.dry_run;
    let filter = checks::Filter::new(
        args.only.clone().unwrap_or_default(),
        args.skip.clone().unwrap_or_default(),
        args.report_stale_suppressions,
        args.ci,
        args.require_sha_pins,
        args.enforce_stars,
        args.target_level,
    );
    let config = &config;

    let mut reports: Vec<ProjectReport> = pool.install(|| {
        projects
            .par_iter()
            .zip(nested_configs.par_iter())
            .zip(layouts.par_iter())
            .map(|((project, nested), layout)| {
                // A project with its own configuration uses its profiles,
                // default profile and settings (path exclusions still come
                // from the workspace config, which drove traversal).
                let config = nested.as_ref().unwrap_or(config);

                let matched: Vec<(String, &Profile)> = match forced_profile {
                    Some(names) => forced_profiles(config, names),
                    None => {
                        // A project can hold several stacks, so every profile
                        // that looks at a different one applies.
                        let matches: Vec<(String, &Profile)> =
                            profile::detect_matches(&project.root, &config.profiles)
                                .into_iter()
                                .map(|(name, profile)| (name.to_string(), profile))
                                .collect();
                        if !matches.is_empty() {
                            matches
                        } else {
                            config
                                .profile(&config.settings.default_profile)
                                .map(|(canonical, profile)| vec![(canonical.to_string(), profile)])
                                .unwrap_or_default()
                        }
                    }
                };

                if matched.is_empty() {
                    let mut skipped = ProjectReport::skipped(&project.root);
                    skipped.parent = layout.parent.clone();
                    skipped.violations.push(Violation::new(
                        "profile",
                        Severity::Info,
                        "no profile matched (adjust the detect rules or pass --profile)",
                    ));
                    return skipped;
                }

                let names: Vec<String> = matched.iter().map(|(name, _)| name.clone()).collect();
                let reports: Vec<ProjectReport> = matched
                    .iter()
                    .map(|(name, profile)| {
                        if verbose {
                            eprintln!("{} -> {name}", project.root.display());
                            let profile_sha = profile.checks.require_sha_pins;
                            let cli_sha = filter.requires_sha_pins();
                            let (mode, source) = match (profile_sha, cli_sha) {
                                (true, true) => {
                                    ("full commit SHA only", "profile and --require-sha-pins")
                                }
                                (true, false) => ("full commit SHA only", "profile"),
                                (false, true) => ("full commit SHA only", "--require-sha-pins"),
                                (false, false) => ("version tag or commit SHA", "default"),
                            };
                            eprintln!("  SHA pin mode: {mode} ({source})");
                        }
                        checks::analyze(
                            &project.root,
                            layout,
                            name,
                            profile,
                            &config.settings,
                            &filter,
                            plan_fixes,
                        )
                    })
                    .collect();
                let mut report = merge_reports(reports, &names);
                // One rating for every stack: a level counts only when each
                // profile passes it, so the merged ladder replaces the
                // weakest single profile.
                let profiles: Vec<(&str, &Profile)> = matched
                    .iter()
                    .map(|(name, profile)| (name.as_str(), *profile))
                    .collect();
                report.stars = stars::evaluate_profiles(
                    &project.root,
                    &profiles,
                    filter.enforced_stars(),
                    filter.star_target(),
                );
                if let Some(merged) = report.stars.as_mut() {
                    stars::cap(merged, &report.checks);
                }
                // A README badge advertises the rating the project had when it
                // was written, so it is compared once the merged rating has
                // settled. Its own finding then caps its level like any other
                // check; the comparison uses the rating from before that cap,
                // so a stale badge cannot lower the number it is judged
                // against and keep finding itself stale.
                let badge_skipped = matched.iter().any(|(_, profile)| {
                    profile.skip_rules.iter().any(|rule| rule == "readme_badge")
                });
                // A fixed target skips the badge check when its level sits
                // above the ceiling, like any other check.
                let star_target = matched
                    .iter()
                    .filter_map(|(_, profile)| profile.star_target)
                    .chain(filter.star_target())
                    .min();
                let badge_within_target = star_target.is_none_or(|target| {
                    stars::level_for(&stars::check_levels(&profiles), "README badge")
                        .is_none_or(|level| level <= target)
                });
                if filter.allows(checks::Category::Hygiene)
                    && !badge_skipped
                    && !badge_within_target
                {
                    report.checks_skipped += 1;
                }
                if filter.allows(checks::Category::Hygiene) && !badge_skipped && badge_within_target
                {
                    if let Some(stars) = report.stars.clone() {
                        let levels = stars::check_levels(&profiles);
                        let level = stars::level_for(&levels, "README badge");
                        let mut findings = badge::stale(&project.root, &stars);
                        for violation in &mut findings {
                            violation.level = level;
                        }
                        report.checks_run += 1;
                        report.checks.push(CheckOutcome {
                            check: "README badge".to_string(),
                            findings: findings.len(),
                            severity: findings.iter().map(|violation| violation.severity).max(),
                            details: findings.iter().map(Violation::render).collect(),
                            profile: report.profile.clone(),
                            level,
                        });
                        if !findings.is_empty() {
                            report.violations.extend(findings);
                            if let Some(merged) = report.stars.as_mut() {
                                stars::cap(merged, &report.checks);
                            }
                            report.refresh_status();
                            if plan_fixes {
                                if let Some((path, contents)) =
                                    badge::refresh(&project.root, &stars)
                                {
                                    report.fixes.push(fix::FixAction::badge(
                                        &project.root,
                                        &path,
                                        contents,
                                    ));
                                }
                            }
                        }
                    }
                }
                // The per-profile star gates are recomputed from the merged
                // rating below.
                report
                    .violations
                    .retain(|violation| violation.check != "star_gate");
                if let (Some(stars), Some(target)) = (&report.stars, filter.enforced_stars()) {
                    if stars.achieved < target {
                        report.violations.push(stars::gate_violation(stars));
                        report.refresh_status();
                    }
                }
                report.modernize = modernization(
                    &project.root,
                    layout,
                    &matched,
                    config,
                    &filter,
                    &report.violations,
                );
                report
            })
            .collect()
    });

    if reports.is_empty() {
        let mut skipped = ProjectReport::skipped(
            args.path
                .first()
                .map(PathBuf::as_path)
                .unwrap_or(Path::new(".")),
        );
        let (check, message) = if filtering {
            (
                "diff",
                "no project has changes matching --since/--dirty-only",
            )
        } else {
            (
                "discovery",
                "no project markers found (looked for pyproject.toml, Cargo.toml, package.json, .git)",
            )
        };
        skipped
            .violations
            .push(Violation::new(check, Severity::Info, message));
        reports.push(skipped);
    }

    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let target = args
        .path
        .iter()
        .map(|path| report::display_path(&path.canonicalize().unwrap_or_else(|_| path.clone())))
        .collect::<Vec<_>>()
        .join(", ");
    Ok(WorkspaceReport::new(
        Some(config_source),
        target,
        elapsed_ms,
        reports,
    ))
}

/// Load `<root>/.lintlint.toml` when the project carries its own rules.
fn load_nested_config(root: &Path) -> Result<Option<Config>> {
    let path = root.join(config::CONFIG_FILE_NAME);
    if !path.is_file() {
        return Ok(None);
    }
    let loaded = config::resolve(Some(&path), root)?;
    let config = loaded.config;
    if config.settings.default_profile != "auto"
        && config.profile(&config.settings.default_profile).is_none()
    {
        return Err(format!(
            "default_profile \"{}\" is not defined in {}",
            config.settings.default_profile,
            path.display()
        )
        .into());
    }
    Ok(Some(config))
}

fn run_profile_list(name: Option<String>, config_path: Option<PathBuf>) -> Result<u8> {
    let loaded = config::resolve(config_path.as_deref(), Path::new("."))?;
    let source = loaded.source_label();
    let config: Config = loaded.config;
    let mut out = std::io::stdout().lock();

    if let Some(name) = name {
        let Some((canonical, profile)) = config.profile(&name) else {
            let available = config
                .profiles
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!("unknown profile \"{name}\" (available: {available})").into());
        };
        writeln!(out, "Profile: {canonical}")?;
        writeln!(
            out,
            "  description:  {}",
            profile.description.as_deref().unwrap_or("-")
        )?;
        writeln!(out, "  detect all:   {}", join_or(&profile.detect_all))?;
        writeln!(out, "  detect any:   {}", join_or(&profile.detect_any))?;
        for (path, needles) in &profile.detect_content {
            writeln!(out, "  detect in:    {path}: {}", join_or(needles))?;
        }
        if profile.detect_shell_scripts {
            writeln!(out, "  detect shell: true")?;
        }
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
        writeln!(
            out,
            "  hook stages:  {}",
            join_or(&profile.checks.required_hook_stages)
        )?;
        writeln!(out, "  require CI:   {}", profile.checks.require_ci)?;
        writeln!(
            out,
            "  parity:       {}",
            profile.checks.check_ci_hook_parity
        )?;
        writeln!(out, "  lockfile:     {}", profile.checks.require_lockfile)?;
        writeln!(
            out,
            "  wildcards:    {}",
            profile.checks.forbid_wildcard_deps
        )?;
        writeln!(
            out,
            "  workspaces:   {}",
            profile.checks.check_workspace_deps
        )?;
        writeln!(
            out,
            "  suppress:     {}",
            profile.checks.require_suppression_reason
        )?;
        writeln!(out, "  prek:         {}", profile.checks.require_prek)?;
        writeln!(
            out,
            "  toolchain:    {}",
            profile.checks.check_toolchain_consistency
        )?;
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
        writeln!(
            out,
            "  forbidden files: {}",
            join_or(&profile.checks.forbidden_files)
        )?;
        writeln!(
            out,
            "  lockfiles:    {}",
            join_or(&profile.dependencies.lockfiles)
        )?;
        writeln!(
            out,
            "  advisories:   {}",
            join_or(&profile.dependencies.advisory_tools)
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
            "  detect: all of [{}]{}{}",
            join_or(&profile.detect_all),
            if profile.detect_any.is_empty() {
                String::new()
            } else {
                format!(" or any of [{}]", join_or(&profile.detect_any))
            },
            match &profile.ci {
                Some(ci) if !ci.required_steps.is_empty() => {
                    format!(", ci steps [{}]", join_or(&ci.required_steps))
                }
                _ => String::new(),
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

fn run_workspace_report(args: WorkspaceArgs) -> Result<u8> {
    let scan = args.as_scan();
    let loaded = config::resolve(
        scan.config.as_deref(),
        scan.path
            .first()
            .map(PathBuf::as_path)
            .unwrap_or(Path::new(".")),
    )?;
    let settings = loaded.config.settings.clone();
    let report = audit_with(&scan, Some(loaded))?;
    let digest = workspace::build(&report, &settings, &report.target);

    let mut handle = std::io::stdout().lock();
    workspace::write(&digest, args.format, &mut handle)?;
    handle.flush()?;
    Ok(0)
}

/// Merge the reports of every profile a project matches.
///
/// Findings are deduped because the global checks run for each profile, and
/// the largest check count is kept rather than doubled. The caller replaces
/// the stars with the merged ladder of every profile.
/// The profiles named by `--profile a,b`, resolved against this config.
fn forced_profiles<'a>(config: &'a Config, names: &str) -> Vec<(String, &'a Profile)> {
    names
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .filter_map(|name| config.profile(name))
        .map(|(canonical, profile)| (canonical.to_string(), profile))
        .collect()
}

/// What a matched profile's modern counterpart would ask of the project on
/// top of its current findings, when a matched profile names one and the
/// project is not already rated by it.
fn modernization(
    root: &Path,
    layout: &checks::Layout,
    matched: &[(String, &Profile)],
    config: &Config,
    filter: &checks::Filter,
    current: &[Violation],
) -> Option<report::Modernization> {
    let modernize = matched
        .iter()
        .find_map(|(_, profile)| profile.modernize.as_ref())?;
    let (name, modern) = config.profile(&modernize.to)?;
    if matched.iter().any(|(matched, _)| matched == name) {
        return None;
    }
    let rated = checks::analyze(root, layout, name, modern, &config.settings, filter, false);
    // A finding is new when the current profiles do not already raise it,
    // whichever profile they name it under.
    let key = |violation: &Violation| {
        (
            violation.check.clone(),
            violation.message.clone(),
            violation.file.clone(),
            violation.line,
        )
    };
    let known: HashSet<_> = current.iter().map(key).collect();
    let steps = rated
        .violations
        .into_iter()
        .filter(|violation| violation.check != "star_gate" && !known.contains(&key(violation)))
        .map(|mut violation| {
            violation.profile = None;
            violation
        })
        .collect();
    let replace = profile::configured(root, modernize.replace.keys())
        .into_iter()
        .map(|tool| report::Replacement {
            tool: tool.clone(),
            with: modernize.replace[tool].clone(),
        })
        .collect();
    Some(report::Modernization {
        profile: name.to_string(),
        stars: rated.stars.map(|stars| stars.achieved),
        replace,
        steps,
    })
}

fn merge_reports(mut reports: Vec<ProjectReport>, profiles: &[String]) -> ProjectReport {
    // Every profile says which requirement it raised, so the merged report
    // can list a shared finding once with the profiles that ask for it.
    for (index, report) in reports.iter_mut().enumerate() {
        let Some(name) = profiles.get(index) else {
            continue;
        };
        for violation in &mut report.violations {
            if violation.profile.is_none() {
                violation.profile = Some(name.clone());
            }
        }
        for check in &mut report.checks {
            if check.profile.is_none() {
                check.profile = Some(name.clone());
            }
        }
    }
    let mut merged = reports.remove(0);
    merged.profile = Some(profiles.join(", "));
    for report in reports {
        merged.checks_run = merged.checks_run.max(report.checks_run);
        merged.checks_skipped = merged.checks_skipped.max(report.checks_skipped);
        merged.suppressed = merged.suppressed.max(report.suppressed);
        if report.sha_pin_mode == Some(ShaPinMode::FullSha) {
            merged.sha_pin_mode = Some(ShaPinMode::FullSha);
        }
        merged.checks.extend(report.checks);
        merged.violations.extend(report.violations);
        merged.fixes.extend(report.fixes);
    }

    // A check shared by two profiles ran once per profile, so its findings
    // are listed once, with the larger count.
    merged
        .checks
        .sort_by(|left, right| left.check.cmp(&right.check));
    // `dedup_by` hands the element it drops first and the one it keeps
    // second, so everything is merged into the kept one.
    merged.checks.dedup_by(|dropped, kept| {
        if dropped.check != kept.check {
            return false;
        }
        kept.findings = kept.findings.max(dropped.findings);
        kept.severity = kept.severity.max(dropped.severity);
        // The same ladder blocker is listed by every profile, so its detail
        // list is the union of the profiles, deduped like the blockers.
        for detail in std::mem::take(&mut dropped.details) {
            if !kept.details.contains(&detail) {
                kept.details.push(detail);
            }
        }
        if let Some(name) = dropped.profile.as_deref() {
            let mut names: std::collections::BTreeSet<&str> = kept
                .profile
                .as_deref()
                .map(|names| names.split(", ").collect())
                .unwrap_or_default();
            names.insert(name);
            kept.profile = Some(names.into_iter().collect::<Vec<_>>().join(", "));
        }
        kept.level = kept.level.or(dropped.level);
        true
    });

    merged.violations.sort_by(|left, right| {
        right
            .severity
            .cmp(&left.severity)
            .then(left.check.cmp(&right.check))
            .then(left.message.cmp(&right.message))
            .then(left.file.cmp(&right.file))
            .then(left.line.cmp(&right.line))
    });
    let mut deduped: Vec<crate::report::Violation> = Vec::with_capacity(merged.violations.len());
    for violation in merged.violations.drain(..) {
        if let Some(last) = deduped.last_mut() {
            if last.check == violation.check
                && last.severity == violation.severity
                && last.message == violation.message
                && last.file == violation.file
                && last.line == violation.line
            {
                if let Some(name) = violation.profile.as_deref() {
                    let mut names: std::collections::BTreeSet<&str> = last
                        .profile
                        .as_deref()
                        .map(|names| names.split(", ").collect())
                        .unwrap_or_default();
                    names.insert(name);
                    last.profile = Some(names.into_iter().collect::<Vec<_>>().join(", "));
                }
                continue;
            }
        }
        deduped.push(violation);
    }
    merged.violations = deduped;
    merged
        .fixes
        .sort_by(|left, right| left.description.cmp(&right.description));
    merged.fixes.dedup_by(|left, right| {
        left.description == right.description && left.applied == right.applied
    });
    merged.refresh_status();
    merged
}

/// Print, for every profile, whether it detects `path` and why.
fn run_profile_why(path: PathBuf, config_path: Option<PathBuf>) -> Result<u8> {
    let loaded = config::resolve(config_path.as_deref(), &path)?;
    let source = loaded.source_label();
    let detections = profile::explain(&path, &loaded.config.profiles);
    let selected: Vec<String> = profile::detect_matches(&path, &loaded.config.profiles)
        .into_iter()
        .map(|(name, _)| name.to_string())
        .collect();

    let mut out = std::io::stdout().lock();
    writeln!(out, "Profile detection for {}", path.display())?;
    writeln!(out, "Config: {source}")?;
    if selected.is_empty() {
        writeln!(out, "Selected: none (the default profile applies)")?;
    } else {
        writeln!(out, "Selected: {}", selected.join(", "))?;
    }
    writeln!(out)?;
    for detection in detections {
        let verdict = if selected.contains(&detection.name) {
            "selected"
        } else if detection.matched {
            "matched, not selected"
        } else {
            "no match"
        };
        writeln!(out, "{}  {verdict}", detection.name)?;
        for reason in detection.reasons {
            writeln!(out, "  {reason}")?;
        }
        writeln!(out)?;
    }
    out.flush()?;
    Ok(0)
}

fn run_profile_validate(config_path: Option<PathBuf>) -> Result<u8> {
    let loaded = config::resolve(config_path.as_deref(), Path::new("."))?;
    let source = loaded.source_label();
    let issues = profile::validate(&loaded.config);
    let errors = issues
        .iter()
        .filter(|issue| issue.severity == Severity::Error)
        .count();
    let warnings = issues
        .iter()
        .filter(|issue| issue.severity == Severity::Warn)
        .count();

    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "lintlint v{} - Profile Validation",
        env!("CARGO_PKG_VERSION")
    )?;
    writeln!(out, "Config: {source}")?;
    writeln!(out, "Profiles: {}", loaded.config.profiles.len())?;
    writeln!(out)?;

    for (name, profile) in &loaded.config.profiles {
        let extends = if profile.extends.is_empty() {
            "-".to_string()
        } else {
            profile.extends.join(", ")
        };
        writeln!(out, "profile {name}: extends {extends}")?;
        for issue in issues.iter().filter(|issue| &issue.profile == name) {
            let label = match issue.severity {
                Severity::Error => "error",
                Severity::Warn => "warning",
                Severity::Info => "info",
            };
            writeln!(out, "  {label}: {}", issue.message)?;
        }
    }

    for issue in issues
        .iter()
        .filter(|issue| !loaded.config.profiles.contains_key(&issue.profile))
    {
        let label = match issue.severity {
            Severity::Error => "error",
            Severity::Warn => "warning",
            Severity::Info => "info",
        };
        writeln!(out, "{}: {label}: {}", issue.profile, issue.message)?;
    }

    writeln!(out)?;
    writeln!(out, "{errors} error(s), {warnings} warning(s)")?;
    Ok(u8::from(errors > 0))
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
    if let Some(ci) = &profile.ci {
        if !ci.required_workflow_triggers.is_empty() || !ci.required_steps.is_empty() {
            names.push("ci triggers/steps");
        }
        if ci.security_enabled() {
            names.push("ci security");
        }
    }
    if profile.checks.require_prek {
        names.push("prek");
    }
    if profile.checks.check_toolchain_consistency {
        names.push("toolchain");
    }
    if checks::deps::is_configured(profile) {
        names.push("deps");
    }
    if profile.checks.check_ci_hook_parity || !profile.checks.required_hook_stages.is_empty() {
        names.push("parity");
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
