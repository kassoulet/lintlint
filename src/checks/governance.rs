//! Repository governance: licensing, documentation and OpenSSF Scorecard.

use std::fs;
use std::path::{Path, PathBuf};

use serde_norway::Value;

use crate::checks::ci_auditor::{get, load_workflows, workflow_triggers};
use crate::checks::token_scanner::ConfigFiles;
use crate::config::Profile;
use crate::report::{Severity, Violation};

/// Prefixes of the root entries that declare a license.
///
/// A project offered under several licenses ships one file per license
/// (`LICENSE-MIT`, `LICENSE-APACHE`, `COPYING.LESSER`), so a suffixed name
/// counts as well as the bare `LICENSE`.
const LICENSE_PREFIXES: &[&str] = &["LICENSE", "LICENCE", "COPYING", "UNLICENSE"];

/// Phrases that identify the common license texts.
///
/// A file that only names its license, or holds a placeholder, is reported:
/// the text is what tells a license apart from a file called `LICENSE`.
const LICENSE_TEXTS: &[(&str, &[&str])] = &[
    ("AGPL-3.0", &["gnu affero general public license"]),
    ("LGPL", &["gnu lesser general public license"]),
    ("GPL-2.0", &["gnu general public license", "version 2"]),
    ("GPL-3.0", &["gnu general public license", "version 3"]),
    ("Apache-2.0", &["apache license", "version 2.0"]),
    ("MPL-2.0", &["mozilla public license", "version 2.0"]),
    ("EPL-2.0", &["eclipse public license"]),
    ("MIT", &["permission is hereby granted, free of charge"]),
    (
        "ISC",
        &["permission to use, copy, modify, and/or distribute this software"],
    ),
    (
        "BSD",
        &["redistribution and use in source and binary forms"],
    ),
    (
        "Unlicense",
        &["this is free and unencumbered software released into the public domain"],
    ),
    ("CC0-1.0", &["cc0 1.0 universal"]),
    ("CC-BY-4.0", &["creative commons attribution 4.0"]),
    ("BSL-1.0", &["boost software license"]),
    (
        "Zlib",
        &[
            "permission is granted to anyone to use this software for any purpose",
            "including commercial applications",
        ],
    ),
];

/// Whether a root entry name declares a license, so `LICENSE-MIT` and
/// `COPYING.LESSER` count while a lookalike such as `LICENSING.md` does not.
fn is_license_file(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    LICENSE_PREFIXES.iter().any(|prefix| {
        name.strip_prefix(prefix).is_some_and(|rest| {
            rest.is_empty()
                || !rest.starts_with(|character: char| character.is_ascii_alphanumeric())
        })
    })
}

/// The project's license files, named relative to the root: the root entries
/// and every file in a REUSE `LICENSES/` directory.
fn license_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(root) {
        let mut declared: Vec<(String, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| is_license_file(name))
            .map(|name| {
                let path = root.join(&name);
                (name, path)
            })
            .collect();
        declared.sort();
        files.extend(declared);
    }

    let licenses = root.join("LICENSES");
    if let Ok(entries) = fs::read_dir(&licenses) {
        let mut declared: Vec<(String, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            // A `.license` sidecar carries SPDX tags, not a license text.
            .filter(|name| !name.starts_with('.') && !name.ends_with(".license"))
            .map(|name| {
                let path = licenses.join(&name);
                (format!("LICENSES/{name}"), path)
            })
            .collect();
        declared.sort();
        files.extend(declared);
    }
    files
}

/// The root declares a license: a license file or a REUSE `LICENSES/`
/// directory. A multi-licensed project declares each license in its own file,
/// so any `LICENSE-*`- or `COPYING.*`-style entry counts.
fn has_license(root: &Path) -> bool {
    root.join("LICENSES").is_dir() || !license_files(root).is_empty()
}

/// Lowercase the text and collapse its whitespace, so a license wrapped at
/// any column still matches its signature.
fn normalize_license_text(contents: &str) -> String {
    let mut normalized = String::with_capacity(contents.len());
    for word in contents.split_whitespace() {
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.push_str(&word.to_lowercase());
    }
    normalized
}

/// Whether the text is one of the common licenses.
fn has_recognized_license_text(contents: &str) -> bool {
    let normalized = normalize_license_text(contents);
    LICENSE_TEXTS
        .iter()
        .any(|(_, phrases)| phrases.iter().all(|phrase| normalized.contains(phrase)))
}

fn enforces_repo_hygiene(profile: &Profile) -> bool {
    profile.checks.required_files.iter().any(|file| {
        matches!(
            file.trim(),
            "CONTRIBUTING.md" | "SECURITY.md" | "CODE_OF_CONDUCT.md" | "CHANGELOG.md"
        )
    })
}

fn has_spdx_header(root: &Path) -> bool {
    let files = ConfigFiles::load(root);
    if files
        .entries()
        .any(|(_, contents)| contents.contains("SPDX-License-Identifier"))
    {
        return true;
    }
    license_files(root).iter().any(|(_, path)| {
        fs::read_to_string(path).is_ok_and(|contents| contents.contains("SPDX-License-Identifier"))
    })
}

/// The project declares a license: a `LICENSE`-style file or a REUSE
/// `LICENSES/` directory. The first level requires it, so a project that
/// says nothing about its license holds no star.
pub fn check_license_present(root: &Path) -> Vec<Violation> {
    if has_license(root) {
        return Vec::new();
    }
    vec![
        Violation::new(
            "license_compliance",
            Severity::Error,
            "Missing license: add LICENSE or a LICENSES/ directory",
        )
        .with_hint("declare the project's license so downstream use is unambiguous"),
    ]
}

/// A license is present and the tree follows REUSE or declares SPDX headers.
///
/// A project licensed under several licenses at once is supported: each
/// license gets its own file (`LICENSE-MIT`, `LICENSE-APACHE`), so no bare
/// `LICENSE` is needed.
pub fn check_license_compliance(root: &Path, profile: &Profile) -> Vec<Violation> {
    if !enforces_repo_hygiene(profile) {
        return Vec::new();
    }

    if !has_license(root) {
        return check_license_present(root);
    }

    // A file called `LICENSE` is not a license: each license file has to hold
    // a recognised license text. A custom or proprietary license is reported
    // as a warning, since only the SPDX header can identify it.
    let mut violations = Vec::new();
    for (name, path) in license_files(root) {
        let Ok(contents) = fs::read_to_string(&path) else {
            continue;
        };
        if has_recognized_license_text(&contents) {
            continue;
        }
        violations.push(
            Violation::new(
                "license_compliance",
                Severity::Warn,
                format!("License text in {name} is not recognised as a common license"),
            )
            .with_file(name)
            .with_hint("replace it with the license's full text, so downstream use is unambiguous"),
        );
    }

    if root.join(".reuse/dep5").is_file() || has_spdx_header(root) {
        return violations;
    }

    violations.push(
        Violation::new(
            "license_compliance",
            Severity::Error,
            "License is not REUSE compliant: add .reuse/dep5 or SPDX-License-Identifier headers",
        )
        .with_hint("add SPDX headers to source files or a REUSE dep5 file"),
    );
    violations
}

/// README contains installation, usage and licensing or contribution sections.
pub fn check_readme_structure(root: &Path, profile: &Profile) -> Vec<Violation> {
    if !enforces_repo_hygiene(profile) {
        return Vec::new();
    }
    let Ok(contents) = fs::read_to_string(root.join("README.md")) else {
        return Vec::new();
    };

    let headings: Vec<String> = contents
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim_start();
            if !trimmed.starts_with('#') {
                return None;
            }
            Some(trimmed.trim_start_matches('#').trim().to_ascii_lowercase())
        })
        .collect();

    let mut missing = Vec::new();
    if !headings
        .iter()
        .any(|heading| heading.contains("installation") || heading == "install")
    {
        missing.push("Installation");
    }
    if !headings.iter().any(|heading| heading.contains("usage")) {
        missing.push("Usage");
    }
    if !headings
        .iter()
        .any(|heading| heading.contains("license") || heading.contains("contributing"))
    {
        missing.push("License or Contributing");
    }

    if missing.is_empty() {
        return Vec::new();
    }
    vec![
        Violation::new(
            "readme_structure",
            Severity::Warn,
            format!(
                "README is missing standard sections: {}",
                missing.join(", ")
            ),
        )
        .with_file("README.md")
        .with_hint("add Installation, Usage and License or Contributing headings"),
    ]
}

/// `SECURITY.md` explains how to report a vulnerability privately.
pub fn check_security_policy(root: &Path, profile: &Profile) -> Vec<Violation> {
    if !enforces_repo_hygiene(profile) {
        return Vec::new();
    }
    check_security_policy_contents(root)
}

/// `SECURITY.md` explains how to report a vulnerability privately, whether or
/// not the profile lists it among its required files.
pub fn check_security_policy_contents(root: &Path) -> Vec<Violation> {
    let Ok(contents) = fs::read_to_string(root.join("SECURITY.md")) else {
        return vec![
            Violation::new(
                "security_policy",
                Severity::Error,
                "Missing SECURITY.md: add vulnerability reporting and disclosure guidance",
            )
            .with_hint("create SECURITY.md with a private reporting channel"),
        ];
    };
    let lower = contents.to_ascii_lowercase();
    let has_heading = contents.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with('#') && line.to_ascii_lowercase().contains("security")
    });
    let has_reporting = lower.contains("report")
        && (lower.contains("vulnerab") || lower.contains("security issue"));
    let has_channel =
        lower.contains("private") || lower.contains("email") || lower.contains("disclosure");

    if has_heading && has_reporting && has_channel {
        return Vec::new();
    }
    vec![
        Violation::new(
            "security_policy",
            Severity::Error,
            "Security policy does not explain how to report vulnerabilities privately",
        )
        .with_file("SECURITY.md")
        .with_hint("describe the private disclosure channel and warn against public issues"),
    ]
}

/// The README shows an OpenSSF Best Practices or Scorecard badge, or the
/// Best Practices metadata file records the project's id.
pub fn check_openssf_badge(root: &Path) -> Vec<Violation> {
    if root.join(".openssf-bp.json").is_file() {
        return Vec::new();
    }
    if let Ok(readme) = fs::read_to_string(root.join("README.md")) {
        let readme = readme.to_ascii_lowercase();
        if readme.contains("bestpractices.coreinfrastructure.org/projects/")
            || readme.contains("api.securityscorecards.dev/projects/")
        {
            return Vec::new();
        }
    }
    vec![
        Violation::new(
            "openssf_badge",
            Severity::Warn,
            "Missing OpenSSF badge: no Best Practices or Scorecard badge in README and no .openssf-bp.json",
        )
        .with_hint(
            "register at bestpractices.coreinfrastructure.org or publish Scorecard results, then link the badge",
        ),
    ]
}

/// `CONTRIBUTING.md` describes local setup and pull request expectations.
pub fn check_contributing_guide(root: &Path, profile: &Profile) -> Vec<Violation> {
    if !enforces_repo_hygiene(profile) {
        return Vec::new();
    }

    let Ok(contents) = fs::read_to_string(root.join("CONTRIBUTING.md")) else {
        return vec![
            Violation::new(
                "contributing_guide",
                Severity::Warn,
                "Missing CONTRIBUTING.md: add local setup and pull request guidelines",
            )
            .with_hint("create CONTRIBUTING.md so contributors know how to build and submit"),
        ];
    };
    let lower = contents.to_ascii_lowercase();
    let has_setup = lower.contains("setup")
        || lower.contains("set up")
        || lower.contains("install")
        || lower.contains("develop");
    let has_pull_request =
        lower.contains("pull request") || lower.contains("merge request") || lower.contains(" pr ");

    if has_setup && has_pull_request {
        return Vec::new();
    }
    vec![
        Violation::new(
            "contributing_guide",
            Severity::Warn,
            "CONTRIBUTING.md does not document local setup and pull request guidelines",
        )
        .with_file("CONTRIBUTING.md")
        .with_hint("add development setup steps and pull request expectations"),
    ]
}

/// `CHANGELOG.md` follows Keep a Changelog or Conventional Commits.
pub fn check_changelog_format(root: &Path, profile: &Profile) -> Vec<Violation> {
    if !enforces_repo_hygiene(profile) {
        return Vec::new();
    }

    let Ok(contents) = fs::read_to_string(root.join("CHANGELOG.md")) else {
        return vec![
            Violation::new(
                "changelog_format",
                Severity::Warn,
                "Missing CHANGELOG.md: add a Keep a Changelog or Conventional Commits history",
            )
            .with_hint("record user-visible changes under version headings"),
        ];
    };
    let lower = contents.to_ascii_lowercase();
    let conventional = lower.contains("keep a changelog")
        || lower.contains("conventional commits")
        || ["### added", "### changed", "### fixed", "### removed"]
            .iter()
            .any(|heading| lower.contains(heading))
        || (lower.contains("## [unreleased]") && lower.contains("## ["));

    if conventional {
        return Vec::new();
    }
    vec![
        Violation::new(
            "changelog_format",
            Severity::Warn,
            "CHANGELOG.md does not follow Keep a Changelog or Conventional Commits",
        )
        .with_file("CHANGELOG.md")
        .with_hint("use Added/Changed/Fixed sections or version headings"),
    ]
}

fn scorecard_enforced(profile: &Profile) -> bool {
    enforces_repo_hygiene(profile)
        || profile
            .checks
            .required_tools
            .iter()
            .any(|tool| tool.eq_ignore_ascii_case("scorecard"))
}

/// The Scorecard action runs on pushes to the main branch.
pub fn check_scorecard_ci(root: &Path, profile: &Profile) -> Vec<Violation> {
    if !scorecard_enforced(profile) {
        return Vec::new();
    }

    let mut found = false;
    let mut on_main = false;
    for workflow in load_workflows(root) {
        if !workflow
            .raw
            .to_ascii_lowercase()
            .contains("ossf/scorecard-action")
        {
            continue;
        }
        found = true;
        let Some(document) = &workflow.doc else {
            continue;
        };
        if !workflow_triggers(document)
            .iter()
            .any(|trigger| trigger.eq_ignore_ascii_case("push"))
        {
            continue;
        }
        let raw = workflow.raw.to_ascii_lowercase();
        let branches = get(document, "on")
            .and_then(|on| get(on, "push"))
            .and_then(|push| get(push, "branches"));
        let main_branch = match branches {
            None => true,
            Some(Value::String(branch)) => {
                branch.eq_ignore_ascii_case("main") || branch.eq_ignore_ascii_case("master")
            }
            Some(Value::Sequence(branches)) => branches.iter().any(|branch| {
                branch.as_str().is_some_and(|branch| {
                    branch.eq_ignore_ascii_case("main") || branch.eq_ignore_ascii_case("master")
                })
            }),
            Some(_) => false,
        };
        if main_branch || (!raw.contains("branches:") && !raw.contains("branches :")) {
            on_main = true;
            break;
        }
    }

    if !found {
        return vec![
            Violation::new(
                "scorecard_ci",
                Severity::Warn,
                "OpenSSF Scorecard workflow is not configured: add ossf/scorecard-action",
            )
            .with_hint("run the Scorecard action on pushes to main"),
        ];
    }
    if !on_main {
        return vec![
            Violation::new(
                "scorecard_ci",
                Severity::Warn,
                "Scorecard does not run on main branch pushes",
            )
            .with_hint("trigger the Scorecard workflow on push to main or master"),
        ];
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::{check_license_compliance, check_openssf_badge, check_scorecard_ci};
    use crate::config::Profile;
    use crate::report::Severity;
    use std::fs;

    const ACTION: &str = "ossf/scorecard-action@a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

    #[test]
    fn openssf_badge_accepts_best_practices_or_scorecard() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(check_openssf_badge(dir.path()).len(), 1);

        fs::write(
            dir.path().join("README.md"),
            "[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/example/demo/badge)](https://scorecard.dev/viewer/?uri=github.com/example/demo)\n",
        )
        .unwrap();
        assert!(check_openssf_badge(dir.path()).is_empty());

        fs::write(
            dir.path().join("README.md"),
            "[![OpenSSF Best Practices](https://www.bestpractices.coreinfrastructure.org/projects/1)](https://www.bestpractices.coreinfrastructure.org/projects/1)\n",
        )
        .unwrap();
        assert!(check_openssf_badge(dir.path()).is_empty());
    }

    #[test]
    fn multiple_licensed_projects_are_supported() {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::default();
        profile.checks.required_files = vec!["CONTRIBUTING.md".to_string()];

        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("Missing license"));

        // A project offered under two licenses ships one file per license and
        // no bare `LICENSE`; it still counts as licensed once REUSE is
        // declared.
        fs::write(
            dir.path().join("LICENSE-MIT"),
            "MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\nof this software.\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("LICENSE-APACHE"),
            "Apache License\nVersion 2.0, January 2004\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join(".reuse")).unwrap();
        fs::write(
            dir.path().join(".reuse/dep5"),
            "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n",
        )
        .unwrap();
        assert!(
            check_license_compliance(dir.path(), &profile).is_empty(),
            "{violations:?}"
        );

        // A name that only starts with a license prefix is not a license.
        fs::remove_file(dir.path().join("LICENSE-MIT")).unwrap();
        fs::remove_file(dir.path().join("LICENSE-APACHE")).unwrap();
        fs::write(dir.path().join("LICENSING.md"), "How we license\n").unwrap();
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("Missing license"));
    }

    #[test]
    fn license_files_need_a_recognized_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::default();
        profile.checks.required_files = vec!["CONTRIBUTING.md".to_string()];
        fs::create_dir_all(dir.path().join(".reuse")).unwrap();
        fs::write(
            dir.path().join(".reuse/dep5"),
            "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n",
        )
        .unwrap();

        // A file that only names its license is a placeholder.
        fs::write(dir.path().join("LICENSE"), "MIT\n").unwrap();
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert_eq!(violations[0].severity, Severity::Warn);
        assert!(
            violations[0].message.contains("not recognised"),
            "{violations:?}"
        );

        // The full text is recognised wherever it wraps.
        fs::write(
            dir.path().join("LICENSE"),
            "MIT License\n\nPermission is hereby granted, free of\ncharge, to any person obtaining a copy of this software.\n",
        )
        .unwrap();
        assert!(check_license_compliance(dir.path(), &profile).is_empty());

        // REUSE names each license file after its id and holds its text too.
        fs::remove_file(dir.path().join("LICENSE")).unwrap();
        fs::create_dir_all(dir.path().join("LICENSES")).unwrap();
        fs::write(
            dir.path().join("LICENSES/Apache-2.0.txt"),
            "Apache License\nVersion 2.0, January 2004\n",
        )
        .unwrap();
        assert!(check_license_compliance(dir.path(), &profile).is_empty());

        // A text no signature knows is reported, not passed.
        fs::write(
            dir.path().join("LICENSES/Proprietary.txt"),
            "All rights reserved.\n",
        )
        .unwrap();
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0].message.contains("LICENSES/Proprietary.txt"),
            "{violations:?}"
        );
    }

    #[test]
    fn scorecard_must_run_on_a_main_push() {
        let dir = std::env::temp_dir().join(format!(
            "lintlint-governance-scorecard-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let workflow = dir.join(".github/workflows/scorecard.yml");
        fs::create_dir_all(workflow.parent().unwrap()).unwrap();
        let mut profile = Profile::default();
        profile.checks.required_tools = vec!["scorecard".to_string()];

        let violations = check_scorecard_ci(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("not configured"));

        fs::write(
            &workflow,
            format!(
                "on:\n  push:\n    branches: [develop]\n\njobs:\n  analysis:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: {ACTION}\n"
            ),
        )
        .unwrap();
        let violations = check_scorecard_ci(&dir, &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("main branch pushes"));

        fs::write(
            &workflow,
            format!(
                "on:\n  push:\n    branches: [main]\n\njobs:\n  analysis:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: {ACTION}\n"
            ),
        )
        .unwrap();
        assert!(check_scorecard_ci(&dir, &profile).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
