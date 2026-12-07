//! Progressive star tiers: a project earns level N when every criterion in
//! levels 1..N passes.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::baseline;
use crate::checks::ci_auditor;
use crate::checks::deps;
use crate::checks::git_hook;
use crate::checks::governance;
use crate::checks::hygiene;
use crate::checks::parity;
use crate::checks::prek;
use crate::checks::security;
use crate::checks::token_scanner::ConfigFiles;
use crate::checks::toolchain;
use crate::config::{
    CheckLevel, Checks, CiChecks, Dependencies, Profile, StarTier, builtin_ladder,
};
use crate::report::{Severity, StarBlocker, StarReport, Violation};

pub const TIER_NAMES: [&str; 5] = ["Base", "Wired", "Hardened", "Audited", "Sealed"];

/// Whether the profile owns the star rating: a profile with its own tiers, or
/// one of the repository-level profiles the built-in ladder is written for. A
/// language profile only checks its language rules, so it never repeats the
/// repository's files (a missing `SECURITY.md` is the `repo` profile's job).
pub fn rates(name: &str, profile: &Profile) -> bool {
    !profile.stars.is_empty() || matches!(name, "repo" | "repo-hygiene" | "sealed" | "oss")
}

/// The star levels every matched profile declares for its checks, with the
/// built-in ladder's mapping as the fallback and a profile's own entry
/// overriding it.
pub fn check_levels(profiles: &[(&str, &Profile)]) -> BTreeMap<String, u8> {
    // The built-in entries are plain levels; `none` only appears in a
    // profile that opts out of one.
    let mut levels: BTreeMap<String, u8> = builtin_ladder()
        .check_levels
        .iter()
        .filter_map(|(check, level)| match level {
            CheckLevel::Level(level) => Some((check.clone(), *level)),
            CheckLevel::None => None,
        })
        .collect();
    for (_, profile) in profiles {
        for (check, level) in &profile.check_levels {
            match level {
                CheckLevel::Level(level) => {
                    levels.insert(check.clone(), *level);
                }
                CheckLevel::None => clear(&mut levels, check),
            }
        }
        // A rule the profile opts out of leaves the ladder as well, so no
        // missing level is reported for a check that does not run.
        for rule in &profile.skip_rules {
            clear(&mut levels, rule);
        }
    }
    levels
}

/// Drop the built-in entries a profile opts out of. A key names a prefix, so
/// `"required tool" = "none"` clears the tools and their more specific
/// entries with it.
fn clear(levels: &mut BTreeMap<String, u8>, check: &str) {
    let cleared = normalized(check);
    levels.retain(|key, _| !normalized(key).starts_with(&cleared));
}

/// The level a check is attached to: the longest matching prefix wins, so
/// `"required tool"` covers `required tool "shellcheck"`.
///
/// An outcome spells a check `required tool "shellcheck"` while its findings
/// use the `required_tools` id, so underscores and spaces are interchangeable.
pub fn level_for(levels: &BTreeMap<String, u8>, check: &str) -> Option<u8> {
    let check = normalized(check);
    levels
        .iter()
        .filter(|(prefix, _)| check.starts_with(&normalized(prefix)))
        .max_by_key(|(prefix, _)| prefix.len())
        .map(|(_, level)| *level)
}

fn normalized(check: &str) -> String {
    check.to_ascii_lowercase().replace('_', " ")
}

/// The executed checks that no resolved map attaches to a star level.
///
/// A check without a level would neither block a tier nor lower the rating,
/// so the caller reports it instead of silently ignoring it.
pub fn unmapped<'a>(
    levels: &BTreeMap<String, u8>,
    checks: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    checks
        .into_iter()
        .filter(|check| level_for(levels, check).is_none())
        .collect()
}

pub fn tier_name(level: u8) -> &'static str {
    TIER_NAMES
        .get(usize::from(level).saturating_sub(1))
        .copied()
        .unwrap_or("Unknown")
}

/// `★★★☆☆` style glyphs for the achieved level. The stars use their text
/// presentation so a filled and an empty star keep the same width, both in a
/// terminal and in HTML, where the emoji star falls back to a wider font.
pub fn glyph(achieved: u8) -> String {
    let achieved = achieved.min(5);
    let mut stars = "★".repeat(usize::from(achieved));
    stars.push_str(&"☆".repeat(usize::from(5 - achieved)));
    stars
}

/// The same text-presentation glyphs, kept for the HTML report's call sites.
pub fn text_glyph(achieved: u8) -> String {
    glyph(achieved)
}

fn levels(stars: &BTreeMap<String, StarTier>) -> BTreeMap<u8, StarTier> {
    stars
        .iter()
        .filter_map(|(key, tier)| key.parse::<u8>().ok().map(|level| (level, tier.clone())))
        .filter(|(level, _)| (1..=5).contains(level))
        .collect()
}

/// The profile's own tiers, or the built-in ladder when it declares none, so
/// every project is rated instead of silently dropping the section.
fn parsed_tiers(profile: &Profile) -> (BTreeMap<u8, StarTier>, Option<&'static Profile>) {
    let mut tiers = levels(&profile.stars);
    let ladder = builtin_ladder();
    if ladder.stars.is_empty() {
        return (tiers, None);
    }
    // `level = N` opts a profile into the ladder's levels up to N, keeping
    // the profile's own tiers for those levels.
    if let Some(level) = profile.level {
        for (number, tier) in levels(&ladder.stars) {
            if number <= level {
                tiers.entry(number).or_insert(tier);
            }
        }
    }
    if tiers.is_empty() {
        tiers = levels(&ladder.stars);
    }
    (tiers, Some(ladder))
}

/// Evaluate the profile's star tiers and return `None` when neither the
/// profile nor the built-in ladder defines any.
///
/// `enforced_target` only changes the reported target and the caller's gate;
/// evaluation itself stays report-only so merely declaring a target never fails
/// a scan.
pub fn evaluate(
    root: &Path,
    profile: &Profile,
    enforced_target: Option<u8>,
    forced_ceiling: Option<u8>,
) -> Option<StarReport> {
    evaluate_named(root, &[(None, profile)], enforced_target, forced_ceiling)
}

/// Evaluate the ladders of every profile a project matches as one rating.
///
/// A level counts only when every profile passes it, so a project that holds
/// two stacks is only as mature as the strictest one, and the blockers are
/// the union of each profile's.
pub fn evaluate_profiles(
    root: &Path,
    profiles: &[(&str, &Profile)],
    enforced_target: Option<u8>,
    forced_ceiling: Option<u8>,
) -> Option<StarReport> {
    // A language profile is not rated next to the repository profile: the
    // repository already answers for its shared files. When no profile owns a
    // rating (a lone custom profile, for instance), every profile is rated
    // against the built-in ladder as before.
    let mut named: Vec<(Option<&str>, &Profile)> = profiles
        .iter()
        .filter(|(name, profile)| rates(name, profile))
        .map(|(name, profile)| (Some(*name), *profile))
        .collect();
    if named.is_empty() {
        named = profiles
            .iter()
            .map(|(name, profile)| (Some(*name), *profile))
            .collect();
    }
    evaluate_named(root, &named, enforced_target, forced_ceiling)
}

fn evaluate_named(
    root: &Path,
    profiles: &[(Option<&str>, &Profile)],
    enforced_target: Option<u8>,
    forced_ceiling: Option<u8>,
) -> Option<StarReport> {
    // The built-in ladder rates a repository, so a crate folder inside a
    // repository is not rated against criteria only its root can meet.
    if !root.join(".git").exists() && profiles.iter().all(|(_, profile)| profile.stars.is_empty()) {
        return None;
    }
    let merged = profiles.len() > 1;
    let mut ladders: Vec<BTreeMap<u8, StarTier>> = Vec::new();
    let mut highest = 0;
    let mut default_target = 0;
    let mut ceiling: Option<u8> = None;
    for (_, profile) in profiles {
        let (tiers, ladder) = parsed_tiers(profile);
        let Some(top) = tiers.keys().next_back().copied() else {
            continue;
        };
        // A fixed target caps the merged ladder too: the strictest ceiling
        // wins, so a level counts only when every rating profile reaches it.
        if let Some(target) = profile.star_target {
            ceiling = Some(ceiling.map_or(target, |ceiling| ceiling.min(target)));
        }
        // `level` states the ambition outright; otherwise a profile without
        // tiers takes it from the built-in ladder.
        let target = profile
            .level
            .or(profile.default_star_target)
            .or_else(|| ladder.and_then(|ladder| ladder.default_star_target))
            .unwrap_or(top)
            .clamp(1, top);
        highest = highest.max(top);
        default_target = default_target.max(target);
        ladders.push(tiers);
    }
    if ladders.is_empty() {
        return None;
    }
    // Levels above the ceiling are not part of the ladder at all, so their
    // criteria are never evaluated and no blocker is reported for them. The
    // CLI ceiling narrows every profile's own fixed target.
    if let Some(forced) = forced_ceiling {
        ceiling = Some(ceiling.map_or(forced, |ceiling| ceiling.min(forced)));
    }
    if let Some(ceiling) = ceiling {
        highest = highest.min(ceiling);
    }

    let mut blockers_by_level: BTreeMap<u8, Vec<StarBlocker>> = BTreeMap::new();
    for level in 1..=highest {
        let mut blockers = Vec::new();
        let mut passing = Vec::new();
        let mut failing = Vec::new();
        for (index, tiers) in ladders.iter().enumerate() {
            let Some(tier) = tiers.get(&level) else {
                continue;
            };
            let mut level_blockers = tier_blockers(root, level, tier, profiles[index].1);
            // A check is either ok or a finding, so any finding blocks the
            // level it is attached to.
            if !level_blockers.is_empty() {
                failing.push(profiles[index].0.unwrap_or("profile"));
            } else {
                passing.push(profiles[index].0.unwrap_or("profile"));
            }
            if merged {
                if let Some(name) = profiles[index].0 {
                    for blocker in &mut level_blockers {
                        blocker.profile = Some(name.to_string());
                    }
                }
            }
            blockers.extend(level_blockers);
        }
        // One profile passes a level the other blocks: the merged ladder
        // would hide one side, so the disagreement is reported as well.
        if !passing.is_empty() && !failing.is_empty() {
            blockers.push(StarBlocker {
                star: level,
                check: "star_ladder".to_string(),
                severity: Severity::Warn,
                message: format!(
                    "Profiles disagree at level {level} ({}): {} passes it, {} blocks it",
                    tier_name(level),
                    passing.join(", "),
                    failing.join(", ")
                ),
                profile: None,
                file: None,
                line: None,
            });
        }
        // The same criterion can be required by two profiles; it blocks the
        // level once, with every profile that requires it in one label, so a
        // repository matching `repo`, `rust` and `shell` lists each finding
        // once instead of three times.
        blockers.sort_by(|left, right| {
            left.star
                .cmp(&right.star)
                .then(left.check.cmp(&right.check))
                .then(left.message.cmp(&right.message))
                .then(left.file.cmp(&right.file))
                .then(left.line.cmp(&right.line))
                .then(left.profile.cmp(&right.profile))
        });
        let mut deduped: Vec<StarBlocker> = Vec::with_capacity(blockers.len());
        for blocker in blockers {
            if let Some(last) = deduped.last_mut() {
                if last.star == blocker.star
                    && last.check == blocker.check
                    && last.message == blocker.message
                    && last.file == blocker.file
                    && last.line == blocker.line
                {
                    if let Some(name) = blocker.profile.as_deref() {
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
            deduped.push(blocker);
        }
        blockers_by_level.insert(level, deduped);
    }

    let mut achieved = 0;
    for level in 1..=highest {
        // A check is either ok or a finding, so any finding blocks the level
        // it is attached to and the ladder stops here.
        let blocked = blockers_by_level
            .get(&level)
            .is_some_and(|blockers| !blockers.is_empty());
        if blocked {
            break;
        }
        achieved = level;
    }

    // A default target never sits below the level a project already holds, so
    // a default of the first level reports `2 of 2` stars instead of a target
    // below the rating. `--enforce-stars` keeps the level asked for, so the
    // gate still compares against it.
    // With no configured aim, the target is the whole ladder: stars report
    // the distance to the best tier, and only `--enforce-stars` fails on it.
    let default_target = if default_target == 0 {
        highest
    } else {
        default_target
    };
    let default_target = default_target.clamp(1, highest);
    let target = enforced_target
        .unwrap_or_else(|| default_target.max(achieved))
        .clamp(1, highest);

    let mut blockers = Vec::new();
    for level in 1..=target {
        if let Some(level_blockers) = blockers_by_level.get(&level) {
            blockers.extend(level_blockers.iter().cloned());
        }
    }

    Some(StarReport {
        achieved,
        target,
        name: tier_name(achieved).to_string(),
        target_name: tier_name(target).to_string(),
        blockers,
    })
}

/// Hold the rating back by the findings whose check sits outside the ladder.
///
/// Every check is either ok or a finding, so a failing `required tool` or a
/// per-language rule caps the rating at the level it belongs to, even when the
/// ladder itself is happy; the blockers explain the cap in the report.
pub fn cap(report: &mut StarReport, outcomes: &[crate::report::CheckOutcome]) {
    for outcome in outcomes {
        if outcome.check == "star ladder" || outcome.severity.is_none() {
            continue;
        }
        let Some(level) = outcome.level else {
            continue;
        };
        if level > report.target {
            continue;
        }
        report.achieved = report.achieved.min(level - 1);
        report.name = tier_name(report.achieved).to_string();
        let message = outcome.details.first().cloned().unwrap_or_else(|| {
            format!(
                "{} finding(s) attached to the {} level",
                outcome.findings,
                tier_name(level)
            )
        });
        if !report
            .blockers
            .iter()
            .any(|blocker| blocker.message == message)
        {
            report.blockers.push(StarBlocker {
                star: level,
                check: outcome.check.clone(),
                severity: outcome.severity.unwrap_or(Severity::Warn),
                message,
                profile: outcome.profile.clone(),
                file: None,
                line: None,
            });
        }
    }
    report.blockers.sort_by_key(|blocker| blocker.star);
}

/// The `star_gate` finding when the target tier is not reached.
pub fn gate_violation(report: &StarReport) -> Violation {
    let unresolved = report
        .blockers
        .iter()
        .filter(|blocker| blocker.star > report.achieved)
        .count();
    let mut violation = Violation::new(
        "star_gate",
        Severity::Error,
        format!(
            "Star target not met: achieved {} of {} stars ({}), {} criterion(s) block the target",
            report.achieved, report.target, report.name, unresolved
        ),
    )
    .with_hint(format!(
        "fix the {} blocker(s) for {} ({})",
        unresolved, report.target_name, report.target
    ));
    violation.level = Some(report.target);
    violation
}

fn tier_blockers(root: &Path, level: u8, tier: &StarTier, profile: &Profile) -> Vec<StarBlocker> {
    let files = ConfigFiles::load(root);
    let mut blockers = Vec::new();

    if tier.require_git {
        blockers.extend(convert(level, git_hook::check_git_present(root)));
    }
    if tier.require_license {
        blockers.extend(convert(level, governance::check_license_present(root)));
    }
    if tier.require_pre_commit_config {
        blockers.extend(convert(level, git_hook::check_pre_commit_config(root)));
    }
    for hook in &tier.require_installed_hooks {
        blockers.extend(convert(level, git_hook::check_installed_hook(root, hook)));
    }
    if tier.require_prek {
        blockers.extend(convert(level, prek::check(root, true)));
    }
    if tier.require_ci {
        blockers.extend(convert(level, ci_auditor::check_ci_present(root)));
    }
    if tier.require_clean_gitignore {
        blockers.extend(convert(
            level,
            hygiene::ignore_violations(root, false, None),
        ));
    }

    for tool in &tier.required_tools {
        if files.find_code(tool).is_some() {
            continue;
        }
        blockers.push(blocker(
            level,
            Violation::new(
                "required_tools",
                Severity::Error,
                format!("Missing required tool: \"{tool}\" not referenced in configuration"),
            )
            .with_hint(format!("add \"{tool}\" to a scanned configuration file")),
        ));
    }
    for tool in &tier.forbidden_tools {
        for hit in files.hits(tool) {
            blockers.push(blocker(
                level,
                Violation::new(
                    "forbidden_tools",
                    Severity::Error,
                    format!("Forbidden tool detected: \"{tool}\""),
                )
                .with_file_line(hit.path, hit.line),
            ));
        }
    }

    for file in &tier.required_files {
        if file.trim() == ".gitignore" && !git_hook::is_repository_root(root) {
            continue;
        }
        if is_devcontainer(file) {
            blockers.extend(convert(level, check_devcontainer(root, file)));
        } else if !crate::checks::required_file_exists(root, file) {
            blockers.push(blocker(
                level,
                Violation::new(
                    "required_files",
                    Severity::Warn,
                    format!("Missing required file: {file}"),
                )
                .with_hint(format!("create {file}")),
            ));
        }
    }
    for file in &tier.forbidden_files {
        if root.join(file).exists() {
            blockers.push(blocker(
                level,
                Violation::new(
                    "forbidden_files",
                    Severity::Error,
                    format!("Forbidden file exists: {file}"),
                )
                .with_hint(format!("remove {file}")),
            ));
        }
    }

    if tier.require_lockfile
        || !tier.lockfiles.is_empty()
        || tier.forbid_wildcard_deps
        || tier.check_workspace_deps
        || !tier.advisory_tools.is_empty()
    {
        let profile = Profile {
            checks: Checks {
                require_lockfile: tier.require_lockfile,
                forbid_wildcard_deps: tier.forbid_wildcard_deps,
                check_workspace_deps: tier.check_workspace_deps,
                ..Checks::default()
            },
            dependencies: Dependencies {
                lockfiles: tier.lockfiles.clone(),
                advisory_tools: tier.advisory_tools.clone(),
            },
            ..Profile::default()
        };
        blockers.extend(convert(level, deps::check(root, &profile)));
    }

    if tier.check_ci_hook_parity {
        blockers.extend(convert(level, parity::check_parity(root)));
    }
    if !tier.required_hook_stages.is_empty() {
        blockers.extend(convert(
            level,
            parity::check_stages(root, &tier.required_hook_stages),
        ));
    }
    if tier.require_sha_pins {
        blockers.extend(convert(level, parity::check_actions(root, true)));
    }
    if tier.check_toolchain_consistency {
        blockers.extend(convert(level, toolchain::check(root)));
    }

    let ci = CiChecks {
        require_permissions: tier.require_ci_permissions,
        forbid_pull_request_target: tier.forbid_pull_request_target,
        forbid_untrusted_expressions: tier.forbid_untrusted_expressions,
        require_timeout_minutes: tier.require_job_timeouts,
        max_job_timeout_minutes: tier.max_job_timeout_minutes,
        require_concurrency_cancel: tier.require_concurrency_cancel,
        require_matrix_dimensions: tier
            .require_matrix_dimensions
            .iter()
            .filter(|dimension| dimension.as_str() != "os")
            .cloned()
            .collect(),
        deploy_actions: profile
            .ci
            .as_ref()
            .map(|ci| ci.deploy_actions.clone())
            .unwrap_or_default(),
        deploy_commands: profile
            .ci
            .as_ref()
            .map(|ci| ci.deploy_commands.clone())
            .unwrap_or_default(),
        ..CiChecks::default()
    };
    if ci.security_enabled() {
        blockers.extend(convert(level, ci_auditor::check_security(root, &ci)));
    }
    if tier
        .require_matrix_dimensions
        .iter()
        .any(|dimension| dimension == "os")
    {
        blockers.extend(convert(level, ci_auditor::check_os_matrix(root)));
    }

    if tier.require_ci_caching {
        blockers.extend(convert(level, ci_auditor::check_caching(root)));
    }
    if tier.require_slsa_provenance {
        blockers.extend(convert(level, ci_auditor::check_provenance(root)));
    }
    if tier.require_hermetic_builds {
        blockers.extend(convert(level, ci_auditor::check_hermetic_builds(root)));
    }
    if tier.require_license_audit {
        blockers.extend(convert(level, deps::check_license_audit(root)));
    }
    if tier.require_secret_scanning {
        blockers.extend(convert(level, security::check_secret_scanning(root)));
    }
    if tier.require_vulnerability_scan {
        blockers.extend(convert(level, deps::check_vulnerability_scan(root)));
    }
    if tier.require_osv_scanner {
        blockers.extend(convert(level, deps::check_osv_scanner(root)));
    }
    if tier.forbid_ignored_cves_without_reason {
        blockers.extend(convert(level, deps::check_ignored_advisories(root)));
    }
    if tier.require_openssf_badge {
        blockers.extend(convert(level, governance::check_openssf_badge(root)));
    }
    if tier.require_security_policy {
        blockers.extend(convert(
            level,
            governance::check_security_policy_contents(root),
        ));
    }
    if tier.require_pinned_dependencies {
        blockers.extend(convert(level, parity::check_actions(root, true)));
        blockers.extend(convert(level, ci_auditor::check_hermetic_builds(root)));
    }

    if tier.require_suppression_reason {
        let (_, _, problems) = baseline::suppress(&files, Vec::new(), true, false);
        blockers.extend(convert(level, problems));
    }
    if tier.require_scorecard_ci {
        let profile = Profile {
            checks: Checks {
                required_tools: vec!["scorecard".to_string()],
                ..Checks::default()
            },
            ..Profile::default()
        };
        blockers.extend(convert(
            level,
            governance::check_scorecard_ci(root, &profile),
        ));
    }

    // A rule the profile opts out of does not block its tier.
    blockers.retain(|blocker| !profile.skip_rules.iter().any(|rule| rule == &blocker.check));
    blockers
}

fn is_devcontainer(file: &str) -> bool {
    matches!(
        file.trim(),
        ".devcontainer/devcontainer.json" | ".devcontainer.json"
    )
}

/// `.devcontainer/devcontainer.json` exists and parses as JSONC.
pub fn check_devcontainer(root: &Path, file: &str) -> Vec<Violation> {
    let path = root.join(file);
    let Ok(contents) = fs::read_to_string(&path) else {
        return vec![
            Violation::new(
                "devcontainer_config",
                Severity::Error,
                format!("Missing devcontainer config: {file}"),
            )
            .with_hint("add .devcontainer/devcontainer.json or .devcontainer.json"),
        ];
    };
    let contents = strip_jsonc_comments(&contents);
    match serde_json::from_str::<serde_json::Value>(&contents) {
        Ok(_) => Vec::new(),
        Err(err) => vec![
            Violation::new(
                "devcontainer_config",
                Severity::Error,
                format!("Invalid devcontainer config: {file}: {err}"),
            )
            .with_file(file.to_string()),
        ],
    }
}

fn strip_jsonc_comments(contents: &str) -> String {
    let mut out = String::new();
    for line in contents.lines() {
        let mut in_string = false;
        let mut escaped = false;
        let mut end = line.len();
        let bytes = line.as_bytes();
        for (index, character) in line.char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '"' {
                    in_string = false;
                }
                continue;
            }
            if character == '"' {
                in_string = true;
            } else if character == '/' && bytes.get(index + 1) == Some(&b'/') {
                end = index;
                break;
            }
        }
        out.push_str(&line[..end]);
        out.push('\n');
    }
    out
}

fn convert(star: u8, violations: Vec<Violation>) -> Vec<StarBlocker> {
    violations
        .into_iter()
        .map(|violation| blocker_for(star, violation))
        .collect()
}

fn blocker(star: u8, violation: Violation) -> StarBlocker {
    blocker_for(star, violation)
}

fn blocker_for(star: u8, violation: Violation) -> StarBlocker {
    StarBlocker {
        star,
        check: violation.check,
        severity: violation.severity,
        message: violation.message,
        profile: None,
        file: violation.file,
        line: violation.line,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        check_devcontainer, check_levels, evaluate, glyph, level_for, text_glyph, unmapped,
    };
    use crate::config::{CheckLevel, Profile, StarTier};
    use crate::report::Severity;
    use std::fs;

    #[test]
    fn glyphs_span_five_levels() {
        assert_eq!(glyph(0), "☆☆☆☆☆");
        assert_eq!(glyph(4), "★★★★☆");
        assert_eq!(glyph(5), "★★★★★");
        assert_eq!(text_glyph(4), glyph(4));
    }

    #[test]
    fn a_profile_can_clear_a_builtin_level() {
        let mut profile = Profile::default();
        profile
            .check_levels
            .insert("git repository".to_string(), CheckLevel::None);

        let levels = check_levels(&[("repo", &profile)]);
        assert_eq!(level_for(&levels, "git repository"), None);
        // Clearing one entry leaves the rest of the built-in ladder in place.
        assert_eq!(level_for(&levels, "ci workflow"), Some(2));
    }

    #[test]
    fn a_check_without_a_level_is_reported() {
        use std::collections::BTreeMap;

        let levels = BTreeMap::from([("required tool".to_string(), 1)]);
        // A prefix covers the checks it starts with, and anything else has no
        // level and is reported back for the scan to fail on. A finding's
        // snake_case id matches the same prefix as the outcome's name.
        assert_eq!(
            unmapped(
                &levels,
                [
                    "required tool \"shellcheck\"",
                    "required_tools",
                    "unmapped check"
                ]
            ),
            vec!["unmapped check"]
        );
    }

    #[test]
    fn the_first_level_requires_a_license() {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::default();
        profile.stars.insert(
            "1".to_string(),
            StarTier {
                require_license: true,
                ..StarTier::default()
            },
        );

        let report = evaluate(dir.path(), &profile, None, None).expect("rating");
        assert_eq!(report.achieved, 0, "{report:?}");
        assert!(
            report.blockers.iter().any(|blocker| {
                blocker.check == "license_compliance" && blocker.severity == Severity::Error
            }),
            "{report:?}"
        );

        // One file per license satisfies the level for a multi-licensed
        // project, so no bare `LICENSE` is needed.
        fs::write(
            dir.path().join("LICENSE-MIT"),
            "MIT License\n\nPermission is hereby granted, free of charge.\n",
        )
        .unwrap();
        let report = evaluate(dir.path(), &profile, None, None).expect("rating");
        assert_eq!(report.achieved, 1, "{report:?}");
    }

    #[test]
    fn every_finding_blocks_its_level() {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::default();
        profile.stars.insert(
            "1".to_string(),
            StarTier {
                required_files: vec!["LICENSE".to_string()],
                ..StarTier::default()
            },
        );
        // A check is either ok or a finding: the missing file is attached to
        // the first level, so it holds the rating at zero.
        let report = evaluate(dir.path(), &profile, None, None).expect("rating");
        assert_eq!(report.achieved, 0, "{report:?}");
        assert!(
            report
                .blockers
                .iter()
                .any(|blocker| blocker.check == "required_files"
                    && blocker.severity == Severity::Warn),
            "{report:?}"
        );

        fs::write(dir.path().join("LICENSE"), "MIT License\n").unwrap();
        profile.stars.insert(
            "2".to_string(),
            StarTier {
                required_tools: vec!["definitely-absent-tool".to_string()],
                ..StarTier::default()
            },
        );
        let report = evaluate(dir.path(), &profile, None, None).expect("rating");
        assert_eq!(report.achieved, 1, "{report:?}");
        assert!(
            report
                .blockers
                .iter()
                .any(|blocker| blocker.check == "required_tools"
                    && blocker.severity == Severity::Error),
            "{report:?}"
        );
    }

    #[test]
    fn a_fixed_star_target_stops_the_ladder() {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile {
            star_target: Some(2),
            ..Profile::default()
        };
        profile.stars.insert("1".to_string(), StarTier::default());
        profile.stars.insert("2".to_string(), StarTier::default());
        profile.stars.insert(
            "3".to_string(),
            StarTier {
                required_files: vec!["MISSING".to_string()],
                ..StarTier::default()
            },
        );

        let report = evaluate(dir.path(), &profile, None, None).expect("rating");
        assert_eq!(report.target, 2, "{report:?}");
        assert_eq!(report.achieved, 2, "{report:?}");
        // The level above the target is not evaluated at all.
        assert!(
            report.blockers.iter().all(|blocker| blocker.star <= 2),
            "{report:?}"
        );

        // An enforced target cannot raise the aim above the fixed one.
        let report = evaluate(dir.path(), &profile, Some(5), None).expect("rating");
        assert_eq!(report.target, 2, "{report:?}");
    }

    #[test]
    fn devcontainer_config_must_exist_and_parse() {
        let dir =
            std::env::temp_dir().join(format!("lintlint-devcontainer-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = ".devcontainer/devcontainer.json";
        let path = dir.join(file);

        let violations = check_devcontainer(&dir, file);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("Missing devcontainer"));

        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ not json").unwrap();
        let violations = check_devcontainer(&dir, file);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("Invalid devcontainer"));

        fs::write(
            &path,
            "{\n  // JSONC comment\n  \"image\": \"mcr.microsoft.com/devcontainers/rust:1\"\n}\n",
        )
        .unwrap();
        assert!(check_devcontainer(&dir, file).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
