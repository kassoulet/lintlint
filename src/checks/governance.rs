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
    (
        "AGPL-3.0",
        &["gnu affero general public license", "version 3"],
    ),
    (
        "LGPL-2.1",
        &["gnu lesser general public license", "version 2.1"],
    ),
    (
        "LGPL-3.0",
        &["gnu lesser general public license", "version 3"],
    ),
    ("GPL-2.0", &["gnu general public license", "version 2"]),
    ("GPL-3.0", &["gnu general public license", "version 3"]),
    ("Apache-2.0", &["apache license", "version 2.0"]),
    ("MPL-2.0", &["mozilla public license", "version 2.0"]),
    ("EPL-2.0", &["eclipse public license"]),
    ("MIT", &["permission is hereby granted, free of charge"]),
    // MIT-Modern-Variant, HarfBuzz's license.
    (
        "MIT",
        &[
            "permission is hereby granted, without written agreement and without license or royalty fees",
        ],
    ),
    (
        "ISC",
        &["permission to use, copy, modify, and/or distribute this software"],
    ),
    // The curl license is the original ISC grant plus the MIT/X11 clause
    // about the copyright holders' names, so it is matched before that grant.
    (
        "curl",
        &[
            "permission to use, copy, modify, and distribute this software for any purpose with or without fee is hereby granted",
            "except as contained in this notice, the name of a copyright holder",
        ],
    ),
    (
        "ISC",
        &[
            "permission to use, copy, modify, and distribute this software for any purpose with or without fee is hereby granted",
        ],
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

    // A `pyproject.toml` `license = { file = ... }` names a license file
    // wherever it lives, so its text is checked with the others.
    if let Some(file) = pyproject_license_file(root) {
        let path = root.join(&file);
        if path.is_file() {
            files.push((file, path));
        }
    }
    files.sort();
    files.dedup();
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

/// The common license a text is, or `None` when no signature matches.
fn recognized_license(contents: &str) -> Option<&'static str> {
    let normalized = normalize_license_text(contents);
    LICENSE_TEXTS
        .iter()
        .find(|(_, phrases)| phrases.iter().all(|phrase| normalized.contains(phrase)))
        .map(|(name, _)| *name)
}

/// Whether the text is one of the common licenses.
fn has_recognized_license_text(contents: &str) -> bool {
    recognized_license(contents).is_some()
}

/// Common license names a manifest writes in place of an SPDX id, after
/// [`license_name_key`] folds them: `Apache License 2.0`, `Apache 2.0` and
/// `Apache License, Version 2.0` all name `Apache-2.0`.
const LICENSE_NAMES: &[(&str, &str)] = &[
    ("apache 2.0", "Apache-2.0"),
    ("apache 2", "Apache-2.0"),
    ("apache2", "Apache-2.0"),
    ("mit", "MIT"),
    ("expat", "MIT"),
    ("isc", "ISC"),
    ("bsd", "BSD-3-Clause"),
    ("bsd 3 clause", "BSD-3-Clause"),
    ("bsd 3-clause", "BSD-3-Clause"),
    ("new bsd", "BSD-3-Clause"),
    ("bsd 2 clause", "BSD-2-Clause"),
    ("bsd 2-clause", "BSD-2-Clause"),
    ("simplified bsd", "BSD-2-Clause"),
    ("mozilla public 2.0", "MPL-2.0"),
    ("mpl 2.0", "MPL-2.0"),
    ("gnu general public v3", "GPL-3.0"),
    ("gnu general public v3 or later", "GPL-3.0-or-later"),
    ("gpl v3", "GPL-3.0"),
    ("gplv3", "GPL-3.0"),
    ("gnu general public v2", "GPL-2.0"),
    ("gpl v2", "GPL-2.0"),
    ("gplv2", "GPL-2.0"),
    ("gnu lesser general public v3", "LGPL-3.0"),
    ("lgpl v3", "LGPL-3.0"),
    ("lgplv3", "LGPL-3.0"),
    ("gnu affero general public v3", "AGPL-3.0"),
    ("agpl v3", "AGPL-3.0"),
    ("agplv3", "AGPL-3.0"),
    ("boost software 1.0", "BSL-1.0"),
    ("the unlicense", "Unlicense"),
    ("unlicense", "Unlicense"),
];

/// A license name folded for [`LICENSE_NAMES`]: lowercase, the words
/// `license`, `licence` and `version` dropped, a `v` glued to its number and
/// punctuation other than `.` and `-` turned into spaces.
fn license_name_key(name: &str) -> String {
    let cleaned: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-') {
                character
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = cleaned
        .split_whitespace()
        .filter(|word| !matches!(*word, "license" | "licence" | "licensed" | "version"))
        .collect();
    let mut key: Vec<String> = Vec::new();
    for word in words {
        // The GNU licenses spell their version `v3`, `v3.0` or `version 3`,
        // which all fold to `v3`; other licenses keep their number as is.
        let gnu = key
            .last()
            .is_some_and(|last| matches!(last.as_str(), "public" | "gpl" | "lgpl" | "agpl"));
        let number = word.strip_prefix('v').unwrap_or(word);
        if number.starts_with(|digit: char| digit.is_ascii_digit())
            && (gnu || number.len() < word.len())
        {
            key.push(format!("v{}", number.trim_end_matches(".0")));
        } else {
            key.push(word.to_string());
        }
    }
    key.join(" ")
}

/// The license ids a manifest's license field declares: a known license name
/// such as `Apache License 2.0` is read as its SPDX id, and anything else as
/// an SPDX expression.
fn declared_ids(field: &str) -> Vec<String> {
    let key = license_name_key(field);
    match LICENSE_NAMES.iter().find(|(name, _)| *name == key) {
        Some((_, id)) => vec![(*id).to_string()],
        None => split_licenses(field),
    }
}

/// The license ids a manifest declares, split from an SPDX expression such as
/// `MIT OR Apache-2.0` or the older `MIT/Apache-2.0`. The exception after
/// `WITH` is not a license id, so it is dropped.
fn split_licenses(expression: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut exception = false;
    for token in expression.split(|character: char| {
        character.is_whitespace() || matches!(character, '(' | ')' | '/' | ',')
    }) {
        if token.is_empty() {
            continue;
        }
        if token.eq_ignore_ascii_case("or") || token.eq_ignore_ascii_case("and") {
            continue;
        }
        if token.eq_ignore_ascii_case("with") {
            exception = true;
            continue;
        }
        if exception {
            exception = false;
            continue;
        }
        ids.push(token.to_string());
    }
    ids
}

/// The license ids the project declares in its manifests.
///
/// `Cargo.toml` (`package.license` or `workspace.package.license`),
/// `pyproject.toml` (`project.license`, as a string, a `{ text = ... }`
/// table or a `{ file = ... }` table whose text names the id) and
/// `package.json` (`license`, as a string or a `{ type = ... }` object) are
/// read. A manifest that names no license contributes nothing,
/// so a project that declares none is not compared.
fn declared_licenses(root: &Path) -> Vec<String> {
    let mut declared = Vec::new();

    if let Ok(contents) = fs::read_to_string(root.join("Cargo.toml")) {
        if let Ok(document) = toml::from_str::<toml::Value>(&contents) {
            let package = document.get("package");
            let workspace = document
                .get("workspace")
                .and_then(|workspace| workspace.get("package"));
            for table in [package, workspace].into_iter().flatten() {
                if let Some(license) = table.get("license").and_then(|license| license.as_str()) {
                    declared.extend(split_licenses(license));
                }
            }
        }
    }

    if let Ok(contents) = fs::read_to_string(root.join("pyproject.toml")) {
        if let Ok(document) = toml::from_str::<toml::Value>(&contents) {
            let project = document.get("project");
            let license = project.and_then(|project| project.get("license"));
            if let Some(license) = license {
                let text = license
                    .as_str()
                    .or_else(|| license.get("text").and_then(|text| text.as_str()));
                if let Some(text) = text {
                    declared.extend(declared_ids(text));
                }
                // `license = { file = "LICENSE" }` names the id through the
                // text of the file it points at, so the file is read rather
                // than guessed from its name.
                if let Some(file) = license.get("file").and_then(|file| file.as_str()) {
                    if let Some(id) = fs::read_to_string(root.join(file))
                        .ok()
                        .and_then(|contents| recognized_license(&contents))
                    {
                        declared.push(id.to_string());
                    }
                }
            }
            // A PEP 639 `license-files` list declares every license file
            // its patterns match.
            let patterns: Vec<String> = project
                .and_then(|project| project.get("license-files"))
                .and_then(|files| files.as_array())
                .map(|files| {
                    files
                        .iter()
                        .filter_map(|file| file.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            declared.extend(declared_license_files(root, &patterns));
        }
    }

    if let Ok(contents) = fs::read_to_string(root.join("package.json")) {
        if let Ok(document) = serde_json::from_str::<serde_json::Value>(&contents) {
            let license = document.get("license");
            if let Some(license) = license {
                let id = license
                    .as_str()
                    .or_else(|| license.get("type").and_then(|kind| kind.as_str()));
                if let Some(id) = id {
                    declared.extend(declared_ids(id));
                }
            }
        }
    }

    declared.sort();
    declared.dedup();
    declared
}

/// The `pyproject.toml` `license = { file = ... }` path, when one is named.
fn pyproject_license_file(root: &Path) -> Option<String> {
    let contents = fs::read_to_string(root.join("pyproject.toml")).ok()?;
    let document = toml::from_str::<toml::Value>(&contents).ok()?;
    document
        .get("project")
        .and_then(|project| project.get("license"))
        .and_then(|license| license.get("file"))
        .and_then(|file| file.as_str())
        .map(str::to_string)
}

/// The PEP 639 `license-files` patterns `pyproject.toml` declares.
fn pyproject_license_files(root: &Path) -> Vec<String> {
    let Ok(contents) = fs::read_to_string(root.join("pyproject.toml")) else {
        return Vec::new();
    };
    let Ok(document) = toml::from_str::<toml::Value>(&contents) else {
        return Vec::new();
    };
    document
        .get("project")
        .and_then(|project| project.get("license-files"))
        .and_then(|files| files.as_array())
        .map(|files| {
            files
                .iter()
                .filter_map(|file| file.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The license ids a PEP 639 `license-files` list declares.
///
/// Each pattern is a glob matched against the project's license files, so
/// `["LICEN[CS]E*", "COPYING*"]` declares every file it names.
fn declared_license_files(root: &Path, patterns: &[String]) -> Vec<String> {
    if patterns.is_empty() {
        return Vec::new();
    }
    let mut builder = ignore::gitignore::GitignoreBuilder::new(root);
    for pattern in patterns {
        // An invalid pattern names no file; the configuration check reports
        // a malformed manifest instead.
        let _ = builder.add_line(None, pattern);
    }
    let Ok(matcher) = builder.build() else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for (_, path) in license_files(root) {
        if !matcher
            .matched_path_or_any_parents(&path, false)
            .is_ignore()
        {
            continue;
        }
        if let Some(id) = fs::read_to_string(&path)
            .ok()
            .and_then(|contents| recognized_license(&contents))
        {
            ids.push(id.to_string());
        }
    }
    ids
}

/// A PEP 639 `license-files` pattern that matches no license file is
/// reported: the list names a file the project does not ship.
fn license_files_pattern_problems(root: &Path) -> Vec<Violation> {
    let patterns = pyproject_license_files(root);
    if patterns.is_empty() {
        return Vec::new();
    }
    let files = license_files(root);
    let mut unmatched = Vec::new();
    let mut valid = 0;
    for pattern in patterns {
        let mut builder = ignore::gitignore::GitignoreBuilder::new(root);
        // An invalid pattern is reported by the configuration checks.
        if builder.add_line(None, &pattern).is_err() {
            continue;
        }
        let Ok(matcher) = builder.build() else {
            continue;
        };
        valid += 1;
        if files
            .iter()
            .any(|(_, path)| matcher.matched_path_or_any_parents(path, false).is_ignore())
        {
            continue;
        }
        unmatched.push(pattern);
    }

    // A list whose patterns all miss leaves the project without a license
    // file, so one finding names the whole list instead of repeating the
    // same diagnosis for every pattern.
    if unmatched.len() > 1 && unmatched.len() == valid {
        return vec![
            Violation::new(
                "license_compliance",
                Severity::Warn,
                format!(
                    "pyproject.toml license-files patterns match no license file: {}",
                    unmatched.join(", ")
                ),
            )
            .with_file("pyproject.toml")
            .with_hint("list the license files the project actually ships"),
        ];
    }

    unmatched
        .into_iter()
        .map(|pattern| {
            Violation::new(
                "license_compliance",
                Severity::Warn,
                format!("pyproject.toml license-files pattern {pattern} matches no license file"),
            )
            .with_file("pyproject.toml")
            .with_hint("drop the pattern or ship the license file it names")
        })
        .collect()
}

/// The license ids the license files declare, with the file name. A REUSE
/// file is named after its id, a root file is identified by its recognised
/// text, and a `pyproject.toml` `license = { file = ... }` names its own
/// file wherever it lives.
fn license_file_ids(root: &Path) -> Vec<(String, String)> {
    let mut ids = Vec::new();
    if let Some(file) = pyproject_license_file(root) {
        if let Some(id) = fs::read_to_string(root.join(&file))
            .ok()
            .and_then(|contents| recognized_license(&contents))
        {
            ids.push((id.to_string(), file));
        }
    }
    ids.extend(license_files(root).into_iter().filter_map(|(name, path)| {
        match name.strip_prefix("LICENSES/") {
            Some(file) => {
                let id = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
                Some((id.to_string(), name))
            }
            None => {
                let contents = fs::read_to_string(&path).ok()?;
                let id = recognized_license(&contents)?;
                Some((id.to_string(), name))
            }
        }
    }));
    ids.sort();
    ids.dedup();
    ids
}

/// A `pyproject.toml` `license = { file = ... }` that cannot be read, or
/// whose text no signature knows, is reported: an unreadable file must not
/// silently declare nothing. A file the license scan already reads is left
/// to its text warning.
fn pyproject_license_file_problems(root: &Path) -> Vec<Violation> {
    let Some(file) = pyproject_license_file(root) else {
        return Vec::new();
    };
    let path = root.join(&file);
    let inspected = license_files(root)
        .iter()
        .any(|(_, candidate)| *candidate == path);
    let contents = fs::read_to_string(&path);
    let message = match &contents {
        Err(_) => format!("pyproject.toml license file {file} is missing or unreadable"),
        Ok(contents) if inspected || has_recognized_license_text(contents) => return Vec::new(),
        Ok(_) => {
            format!("pyproject.toml license file {file} does not hold a recognised license text")
        }
    };
    vec![
        Violation::new("license_compliance", Severity::Warn, message)
            .with_file("pyproject.toml")
            .with_hint("point license.file at an existing license file whose text describes it"),
    ]
}

/// The family a license id belongs to, so `BSD-3-Clause` matches the BSD
/// text, `MIT-0` the MIT text and `GPL-2.0-only` matches `GPL-2.0`.
fn license_family(id: &str) -> String {
    let id = id.trim().to_ascii_lowercase();
    let id = id.strip_suffix("-only").unwrap_or(&id);
    let id = id.strip_suffix("-or-later").unwrap_or(id);
    let id = id.strip_suffix('+').unwrap_or(id);
    if id.starts_with("bsd") || id == "0bsd" {
        return "bsd".to_string();
    }
    if id.starts_with("mit") {
        return "mit".to_string();
    }
    id.to_string()
}

/// The manifests and the license files name the same licenses.
///
/// A project that declares its license in `Cargo.toml`, `pyproject.toml` or
/// `package.json` has to ship a license file for every declared license, and
/// every license file it ships has to be one a manifest declares. A project
/// that declares none is not compared.
pub fn check_license_declarations(root: &Path) -> Vec<Violation> {
    let declared = declared_licenses(root);
    if declared.is_empty() {
        return Vec::new();
    }
    let files = license_file_ids(root);
    let mut violations = Vec::new();

    for id in &declared {
        let family = license_family(id);
        if !files
            .iter()
            .any(|(file_id, _)| license_family(file_id) == family)
        {
            violations.push(
                Violation::new(
                    "license_compliance",
                    Severity::Warn,
                    format!("Declared license {id} has no license file"),
                )
                .with_hint(format!("add LICENSE-{id} or LICENSES/{id}.txt")),
            );
        }
    }
    for (file_id, name) in &files {
        let family = license_family(file_id);
        if !declared.iter().any(|id| license_family(id) == family) {
            violations.push(
                Violation::new(
                    "license_compliance",
                    Severity::Warn,
                    format!("{name} declares {file_id}, which the manifests do not list"),
                )
                .with_file(name)
                .with_hint("list this license in package.license or remove the file"),
            );
        }
    }
    violations
}

fn enforces_repo_hygiene(profile: &Profile) -> bool {
    profile.checks.required_files.iter().any(|file| {
        matches!(
            file.trim(),
            "CONTRIBUTING.md" | "SECURITY.md" | "CODE_OF_CONDUCT.md" | "CHANGELOG.md"
        )
    })
}

/// A profile that requires a license, either explicitly or through the full
/// repo-governance documents. The license checks alone run for it, so a
/// repository root declares its license without the other governance checks.
fn requires_license(profile: &Profile) -> bool {
    profile.checks.require_license || enforces_repo_hygiene(profile)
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
    if !requires_license(profile) {
        return Vec::new();
    }

    if !has_license(root) {
        // A manifest that points at a license file which is not there, and a
        // `license-files` list that names nothing, are reported by name
        // instead of a bare missing license.
        let mut missing = pyproject_license_file_problems(root);
        missing.extend(license_files_pattern_problems(root));
        return if missing.is_empty() {
            check_license_present(root)
        } else {
            missing
        };
    }

    // A file called `LICENSE` is not a license: each license file has to hold
    // a recognised license text. A custom or proprietary license is reported
    // as a warning, since only the SPDX header can identify it.
    let mut violations = Vec::new();
    let texts: Vec<(String, String)> = license_files(root)
        .into_iter()
        .filter_map(|(name, path)| Some((name, fs::read_to_string(path).ok()?)))
        .collect();
    // A short file next to recognised license texts is a notice that points
    // at them, such as ripgrep's `COPYING` ("dual-licensed under the
    // Unlicense and MIT licenses"), not a license of its own.
    let any_recognized = texts
        .iter()
        .any(|(_, contents)| has_recognized_license_text(contents));
    for (name, contents) in &texts {
        if has_recognized_license_text(contents) || (any_recognized && is_license_notice(contents))
        {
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

    violations.extend(pyproject_license_file_problems(root));
    violations.extend(license_files_pattern_problems(root));
    violations.extend(check_license_declarations(root));

    // SPDX headers and a REUSE dep5 file are required by the full
    // repo-governance baseline; a repository root only has to declare its
    // license, and the check reports every declared license file it found.
    if !enforces_repo_hygiene(profile)
        || root.join(".reuse/dep5").is_file()
        || has_spdx_header(root)
    {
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

/// Longest text, in non-blank lines, still read as a notice rather than as a
/// license: a full license text runs to dozens of lines.
const LICENSE_NOTICE_MAX_LINES: usize = 12;

/// Whether a license file is a short notice about the project's licenses.
fn is_license_notice(contents: &str) -> bool {
    let lines = contents
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();
    lines <= LICENSE_NOTICE_MAX_LINES && contents.to_ascii_lowercase().contains("licen")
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
    use super::{
        check_license_compliance, check_openssf_badge, check_scorecard_ci, declared_ids,
        recognized_license, split_licenses,
    };
    use crate::config::Profile;
    use crate::report::Severity;
    use std::fs;

    const ACTION: &str = "ossf/scorecard-action@a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
    const MIT_TEXT: &str = "MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy of this software.\n";
    const APACHE_TEXT: &str = "Apache License\nVersion 2.0, January 2004\n";
    const ISC_TEXT: &str = "ISC License\n\nPermission to use, copy, modify, and/or distribute this software for any purpose.\n";
    const BSD_TEXT: &str = "BSD 3-Clause License\n\nRedistribution and use in source and binary forms, with or without modification, are permitted.\n";

    fn license_profile() -> Profile {
        let mut profile = Profile::default();
        profile.checks.required_files = vec!["CONTRIBUTING.md".to_string()];
        profile
    }

    #[test]
    fn license_names_read_as_their_spdx_ids() {
        for (name, id) in [
            ("Apache License 2.0", "Apache-2.0"),
            ("Apache License, Version 2.0", "Apache-2.0"),
            ("Apache 2.0", "Apache-2.0"),
            ("MIT License", "MIT"),
            ("BSD 3-Clause", "BSD-3-Clause"),
            ("GNU General Public License v3.0", "GPL-3.0"),
            ("GNU General Public License version 3", "GPL-3.0"),
            ("GPLv3", "GPL-3.0"),
            ("The Unlicense", "Unlicense"),
        ] {
            assert_eq!(declared_ids(name), vec![id.to_string()], "{name}");
        }
        // An SPDX expression is still split into its ids.
        assert_eq!(declared_ids("MIT OR Apache-2.0"), vec!["MIT", "Apache-2.0"]);
        assert_eq!(declared_ids("GPL-3.0-only"), vec!["GPL-3.0-only"]);
    }

    #[test]
    fn the_curl_license_is_recognised() {
        let curl = "Permission to use, copy, modify, and distribute this software for any purpose\nwith or without fee is hereby granted, provided that the above copyright\nnotice and this permission notice appear in all copies.\n\nExcept as contained in this notice, the name of a copyright holder shall not\nbe used in advertising.";
        assert_eq!(recognized_license(curl), Some("curl"));
        // The original ISC grant, without the names clause, is ISC.
        let isc = "Permission to use, copy, modify, and distribute this software for any purpose\nwith or without fee is hereby granted.";
        assert_eq!(recognized_license(isc), Some("ISC"));
    }

    #[test]
    fn spdx_expressions_split_into_license_ids() {
        assert_eq!(
            split_licenses("MIT OR Apache-2.0"),
            vec!["MIT", "Apache-2.0"]
        );
        assert_eq!(split_licenses("MIT/Apache-2.0"), vec!["MIT", "Apache-2.0"]);
        assert_eq!(
            split_licenses("(MIT AND BSD-3-Clause)"),
            vec!["MIT", "BSD-3-Clause"]
        );
        assert_eq!(
            split_licenses("GPL-2.0-only WITH Classpath-exception-2.0"),
            vec!["GPL-2.0-only"]
        );
    }

    #[test]
    fn declared_licenses_must_match_the_license_files() {
        let dir = tempfile::tempdir().unwrap();
        let profile = license_profile();
        fs::create_dir_all(dir.path().join(".reuse")).unwrap();
        fs::write(
            dir.path().join(".reuse/dep5"),
            "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n",
        )
        .unwrap();

        // `Cargo.toml` declares two licenses and only one file is shipped.
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nlicense = \"MIT OR Apache-2.0\"\n",
        )
        .unwrap();
        fs::write(dir.path().join("LICENSE-MIT"), MIT_TEXT).unwrap();
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0]
                .message
                .contains("Declared license Apache-2.0 has no license file"),
            "{violations:?}"
        );

        // Both files are shipped, so the manifest and the files agree.
        fs::write(dir.path().join("LICENSE-APACHE"), APACHE_TEXT).unwrap();
        assert!(
            check_license_compliance(dir.path(), &profile).is_empty(),
            "{violations:?}"
        );

        // A file the manifest does not list is reported too.
        fs::write(dir.path().join("LICENSE-ISC"), ISC_TEXT).unwrap();
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0].message.contains("LICENSE-ISC"),
            "{violations:?}"
        );
    }

    #[test]
    fn license_files_patterns_declare_their_matches() {
        let dir = tempfile::tempdir().unwrap();
        let profile = license_profile();
        fs::create_dir_all(dir.path().join(".reuse")).unwrap();
        fs::write(dir.path().join(".reuse/dep5"), "Format: cfr\n").unwrap();
        fs::write(dir.path().join("LICENSE-MIT"), MIT_TEXT).unwrap();
        fs::write(dir.path().join("LICENSE-APACHE"), APACHE_TEXT).unwrap();

        // The pattern declares both files, so neither is unlisted.
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\nname = \"demo\"\nlicense-files = [\"LICEN[CS]E*\"]\n",
        )
        .unwrap();
        assert!(check_license_compliance(dir.path(), &profile).is_empty());

        // A narrower list leaves the file it does not name unlisted.
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\nname = \"demo\"\nlicense-files = [\"LICENSE-MIT\"]\n",
        )
        .unwrap();
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0].message.contains("LICENSE-APACHE"),
            "{violations:?}"
        );
    }

    #[test]
    fn license_files_patterns_must_match_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let profile = license_profile();
        fs::create_dir_all(dir.path().join(".reuse")).unwrap();
        fs::write(dir.path().join(".reuse/dep5"), "Format: cfr\n").unwrap();
        fs::write(dir.path().join("LICENSE-MIT"), MIT_TEXT).unwrap();
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\nname = \"demo\"\nlicense-files = [\"LICENSE-MIT\", \"NOTICE*\"]\n",
        )
        .unwrap();

        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0]
                .message
                .contains("NOTICE* matches no license file"),
            "{violations:?}"
        );

        // A list whose patterns all miss is one finding naming the list.
        fs::remove_file(dir.path().join("LICENSE-MIT")).unwrap();
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\nname = \"demo\"\nlicense-files = [\"NOTICE*\", \"AUTHORS*\"]\n",
        )
        .unwrap();
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0].message.contains("NOTICE*, AUTHORS*"),
            "{violations:?}"
        );
    }

    #[test]
    fn pyproject_license_file_must_exist_and_describe_the_license() {
        let dir = tempfile::tempdir().unwrap();
        let profile = license_profile();
        fs::create_dir_all(dir.path().join(".reuse")).unwrap();
        fs::write(dir.path().join(".reuse/dep5"), "Format: cfr\n").unwrap();
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\nname = \"demo\"\nlicense = { file = \"legal/MIT.txt\" }\n",
        )
        .unwrap();

        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0].message.contains("missing or unreadable"),
            "{violations:?}"
        );

        fs::create_dir_all(dir.path().join("legal")).unwrap();
        fs::write(dir.path().join("legal/MIT.txt"), "All rights reserved.\n").unwrap();
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0].message.contains("not recognised"),
            "{violations:?}"
        );

        // The full text resolves to the id the manifest declares, wherever
        // the pointed file lives.
        fs::write(dir.path().join("legal/MIT.txt"), MIT_TEXT).unwrap();
        assert!(
            check_license_compliance(dir.path(), &profile).is_empty(),
            "{:?}",
            check_license_compliance(dir.path(), &profile)
        );
    }

    #[test]
    fn manifest_licenses_are_read_in_every_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let profile = license_profile();
        fs::create_dir_all(dir.path().join(".reuse")).unwrap();
        fs::write(dir.path().join(".reuse/dep5"), "Format: cfr\n").unwrap();
        fs::write(dir.path().join("LICENSE"), BSD_TEXT).unwrap();

        // `pyproject.toml` names BSD-3-Clause in a `{ text = ... }` table.
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\nname = \"demo\"\nlicense = { text = \"BSD-3-Clause\" }\n",
        )
        .unwrap();
        assert!(check_license_compliance(dir.path(), &profile).is_empty());

        // `package.json` names the license as a string.
        fs::remove_file(dir.path().join("pyproject.toml")).unwrap();
        fs::write(
            dir.path().join("package.json"),
            "{\"name\": \"demo\", \"license\": \"ISC\"}\n",
        )
        .unwrap();
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 2, "{violations:?}");
        assert!(
            violations
                .iter()
                .any(|violation| violation.message.contains("Declared license ISC")),
            "{violations:?}"
        );
        assert!(
            violations
                .iter()
                .any(|violation| violation.message.contains("LICENSE declares BSD")),
            "{violations:?}"
        );

        // A REUSE file is named after its id, so the same check compares
        // names instead of texts.
        fs::write(
            dir.path().join("package.json"),
            "{\"name\": \"demo\", \"license\": \"BSD-3-Clause\"}\n",
        )
        .unwrap();
        assert!(check_license_compliance(dir.path(), &profile).is_empty());
        fs::remove_file(dir.path().join("LICENSE")).unwrap();
        fs::create_dir_all(dir.path().join("LICENSES")).unwrap();
        fs::write(dir.path().join("LICENSES/BSD-3-Clause.txt"), BSD_TEXT).unwrap();
        assert!(check_license_compliance(dir.path(), &profile).is_empty());

        // `license = { file = "COPYING" }` resolves to the id of that file's
        // text, so the manifest and the file agree without a bare `LICENSE`.
        fs::remove_file(dir.path().join("package.json")).unwrap();
        fs::remove_dir_all(dir.path().join("LICENSES")).unwrap();
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\nname = \"demo\"\nlicense = { file = \"COPYING\" }\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("COPYING"),
            "GNU GENERAL PUBLIC LICENSE\nVersion 3, 29 June 2007\n",
        )
        .unwrap();
        assert!(
            check_license_compliance(dir.path(), &profile).is_empty(),
            "{:?}",
            check_license_compliance(dir.path(), &profile)
        );
    }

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
    fn a_notice_next_to_recognized_licenses_is_not_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::default();
        profile.checks.required_files = vec!["CONTRIBUTING.md".to_string()];
        fs::create_dir_all(dir.path().join(".reuse")).unwrap();
        fs::write(dir.path().join(".reuse/dep5"), "Format: dep5\n").unwrap();
        fs::write(
            dir.path().join("COPYING"),
            "This project is dual-licensed under the Unlicense and MIT licenses.\n\nYou may use this code under the terms of either license.\n",
        )
        .unwrap();

        // Alone, the notice declares no license text.
        let violations = check_license_compliance(dir.path(), &profile);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].message.contains("not recognised"));

        // Next to the texts it points at, it is a notice, as in ripgrep.
        fs::write(
            dir.path().join("LICENSE-MIT"),
            "MIT License\n\nPermission is hereby granted, free of\ncharge, to any person obtaining a copy of this software.\n",
        )
        .unwrap();
        assert!(check_license_compliance(dir.path(), &profile).is_empty());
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
