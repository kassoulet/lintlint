//! Detection of project roots and profile matching.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::config::Profile;

/// Files that always identify a project root.
pub const MARKERS: &[&str] = &["pyproject.toml", "Cargo.toml", "package.json", ".git"];

/// Marker files the scanner looks for: the built-in markers plus every file
/// referenced by a configured `detect_all` / `detect_any` rule.
pub fn detection_markers(profiles: &BTreeMap<String, Profile>) -> Vec<String> {
    let mut markers: BTreeSet<String> = MARKERS.iter().map(|name| (*name).to_string()).collect();
    for profile in profiles.values() {
        markers.extend(profile.detect_all.iter().cloned());
        markers.extend(profile.detect_any.iter().cloned());
    }
    markers
        .into_iter()
        .filter(|name| !name.is_empty() && !name.contains('/') && !name.contains('\\'))
        .collect()
}

pub fn marker_present(root: &Path, marker: &str) -> bool {
    root.join(marker).exists()
}

/// A profile matches when every `detect_all` entry exists and, if `detect_any`
/// is given, at least one of its entries exists. A profile without any
/// detection rule acts as a catch-all fallback.
pub fn matches(root: &Path, profile: &Profile) -> bool {
    let catch_all = profile.detect_all.is_empty() && profile.detect_any.is_empty();
    if catch_all {
        return true;
    }
    if !profile
        .detect_all
        .iter()
        .all(|marker| marker_present(root, marker))
    {
        return false;
    }
    profile.detect_any.is_empty()
        || profile
            .detect_any
            .iter()
            .any(|marker| marker_present(root, marker))
}

/// Specificity of a profile: more detection rules means a stronger claim.
pub fn score(profile: &Profile) -> usize {
    profile.detect_all.len() * 2 + profile.detect_any.len()
}

/// Pick the highest scoring matching profile; ties are broken by name for
/// deterministic output.
pub fn detect<'a>(
    root: &Path,
    profiles: &'a BTreeMap<String, Profile>,
) -> Option<(&'a str, &'a Profile)> {
    let mut best: Option<(&str, &Profile, usize)> = None;
    for (name, profile) in profiles {
        if !matches(root, profile) {
            continue;
        }
        let candidate = score(profile);
        let replace = match best {
            None => true,
            Some((best_name, _, best_score)) => {
                candidate > best_score || (candidate == best_score && name.as_str() < best_name)
            }
        };
        if replace {
            best = Some((name.as_str(), profile, candidate));
        }
    }
    best.map(|(name, profile, _)| (name, profile))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(detect_all: &[&str], detect_any: &[&str]) -> Profile {
        Profile {
            detect_all: detect_all
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            detect_any: detect_any
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            ..Profile::default()
        }
    }

    #[test]
    fn catch_all_profile_matches_everything() {
        let empty = tempfile_stub("catch_all");
        assert!(matches(&empty, &profile(&[], &[])));
    }

    #[test]
    fn detect_all_requires_every_marker() {
        let dir = tempfile_stub("detect_all");
        std::fs::write(dir.join("pyproject.toml"), "").unwrap();
        assert!(matches(&dir, &profile(&["pyproject.toml"], &[])));
        assert!(!matches(
            &dir,
            &profile(&["pyproject.toml", "Cargo.toml"], &[])
        ));
    }

    #[test]
    fn detect_any_requires_one_marker() {
        let dir = tempfile_stub("detect_any");
        std::fs::write(dir.join("Cargo.toml"), "").unwrap();
        assert!(matches(
            &dir,
            &profile(&[], &["rust-toolchain.toml", "Cargo.toml"])
        ));
        assert!(!matches(&dir, &profile(&[], &["rust-toolchain.toml"])));
    }

    #[test]
    fn higher_score_wins() {
        let dir = tempfile_stub("score");
        std::fs::write(dir.join("pyproject.toml"), "").unwrap();
        std::fs::write(dir.join("Cargo.toml"), "").unwrap();
        let mut profiles = BTreeMap::new();
        profiles.insert("python".to_string(), profile(&["pyproject.toml"], &[]));
        profiles.insert(
            "python_rs".to_string(),
            profile(&["pyproject.toml", "Cargo.toml"], &[]),
        );
        assert_eq!(
            detect(&dir, &profiles).map(|(name, _)| name),
            Some("python_rs")
        );
    }

    fn tempfile_stub(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lintlint-test-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
