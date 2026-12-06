//! JVM build reproducibility: Maven and Gradle wrapper distribution checksums,
//! and Gradle dependency locking.

use std::fs;
use std::path::Path;

use crate::checks::token_scanner::ConfigFiles;
use crate::report::{Severity, Violation};

/// A wrapper script, its distribution properties and the command CI runs.
struct Wrapper {
    script: &'static str,
    properties: &'static str,
}

const WRAPPERS: &[Wrapper] = &[
    Wrapper {
        script: "gradlew",
        properties: "gradle/wrapper/gradle-wrapper.properties",
    },
    Wrapper {
        script: "mvnw",
        properties: ".mvn/wrapper/maven-wrapper.properties",
    },
];

/// Whether `root` is a Maven or Gradle project.
pub fn applies(root: &Path) -> bool {
    root.join("pom.xml").is_file()
        || root.join("build.gradle").is_file()
        || root.join("build.gradle.kts").is_file()
}

/// A committed wrapper verifies the distribution it downloads.
pub fn check_wrapper(root: &Path) -> Vec<Violation> {
    let files = ConfigFiles::load(root);
    let mut violations = Vec::new();
    for wrapper in WRAPPERS {
        let committed = root.join(wrapper.script).is_file()
            || root.join(format!("{}.bat", wrapper.script)).is_file()
            || root.join(wrapper.properties).is_file();
        if !committed {
            // CI calling a wrapper that is not in the repository cannot work
            // on a fresh checkout.
            if files.find_code(wrapper.script).is_some() {
                violations.push(
                    Violation::new(
                        "jvm_wrapper",
                        Severity::Error,
                        format!(
                            "CI runs {} but the wrapper is not committed",
                            wrapper.script
                        ),
                    )
                    .with_hint("commit the wrapper so every build uses the pinned distribution"),
                );
            }
            continue;
        }

        let Ok(contents) = fs::read_to_string(root.join(wrapper.properties)) else {
            violations.push(
                Violation::new(
                    "jvm_wrapper",
                    Severity::Error,
                    format!(
                        "Missing {}: the {} wrapper has no distribution properties",
                        wrapper.properties, wrapper.script
                    ),
                )
                .with_hint("regenerate the wrapper with `gradle wrapper` or `mvn wrapper:wrapper`"),
            );
            continue;
        };

        match property(&contents, "distributionUrl") {
            None => violations.push(
                Violation::new(
                    "jvm_wrapper",
                    Severity::Error,
                    format!("{} does not set distributionUrl", wrapper.properties),
                )
                .with_file(wrapper.properties.to_string()),
            ),
            Some(url)
                if !url
                    .replace("\\:", ":")
                    .to_ascii_lowercase()
                    .starts_with("https://") =>
            {
                violations.push(
                    Violation::new(
                        "jvm_wrapper",
                        Severity::Error,
                        format!(
                            "{} downloads the distribution over an insecure URL",
                            wrapper.properties
                        ),
                    )
                    .with_file(wrapper.properties.to_string())
                    .with_hint("use an https:// distributionUrl"),
                );
            }
            Some(_) => {}
        }

        if property(&contents, "distributionSha256Sum").is_none() {
            violations.push(
                Violation::new(
                    "jvm_wrapper",
                    Severity::Warn,
                    format!(
                        "{} does not verify the distribution checksum",
                        wrapper.properties
                    ),
                )
                .with_file(wrapper.properties.to_string())
                .with_hint("set distributionSha256Sum to the published distribution checksum"),
            );
        }
    }
    violations
}

/// Gradle locking is enabled and committed together.
pub fn check_locking(root: &Path) -> Vec<Violation> {
    let mut build = String::new();
    for file in ["build.gradle", "build.gradle.kts"] {
        if let Ok(contents) = fs::read_to_string(root.join(file)) {
            build.push_str(&contents);
            build.push('\n');
        }
    }
    // Maven has no native dependency lockfile; only Gradle is compared.
    if build.is_empty() {
        return Vec::new();
    }

    let configured = build.contains("dependencyLocking");
    let lockfiles = lockfiles(root);
    let mut violations = Vec::new();
    if configured && lockfiles.is_empty() {
        violations.push(
            Violation::new(
                "jvm_locking",
                Severity::Warn,
                "Gradle dependency locking is configured but no lockfile is committed",
            )
            .with_hint("run `./gradlew dependencies --write-locks` and commit the lockfile"),
        );
    } else if !configured && !lockfiles.is_empty() {
        violations.push(
            Violation::new(
                "jvm_locking",
                Severity::Warn,
                format!(
                    "Gradle lockfile {} is committed but dependencyLocking is not configured",
                    lockfiles[0]
                ),
            )
            .with_file(lockfiles[0].clone())
            .with_hint("enable `dependencyLocking { lockAllConfigurations() }`"),
        );
    }
    violations
}

fn lockfiles(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    if root.join("gradle.lockfile").is_file() {
        found.push("gradle.lockfile".to_string());
    }
    if let Ok(entries) = fs::read_dir(root.join("gradle/dependency-locks")) {
        for entry in entries.flatten() {
            if entry.path().is_file() {
                found.push(format!(
                    "gradle/dependency-locks/{}",
                    entry.file_name().to_string_lossy()
                ));
            }
        }
    }
    found.sort();
    found
}

/// A `key=value` line of a wrapper properties file.
fn property<'a>(contents: &'a str, key: &str) -> Option<&'a str> {
    contents.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(key)?.trim_start();
        let value = rest.strip_prefix('=')?.trim();
        (!value.is_empty()).then_some(value)
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{check_locking, check_wrapper};

    fn messages(violations: Vec<crate::report::Violation>) -> Vec<String> {
        violations
            .into_iter()
            .map(|violation| violation.message)
            .collect()
    }

    #[test]
    fn wrapper_distribution_must_be_https_and_checksummed() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("gradle/wrapper")).unwrap();
        fs::write(dir.path().join("gradlew"), "#!/bin/sh\n").unwrap();
        fs::write(
            dir.path().join("gradle/wrapper/gradle-wrapper.properties"),
            "distributionUrl=http\\://services.gradle.org/distributions/gradle-8.10-bin.zip\n",
        )
        .unwrap();

        let found = messages(check_wrapper(dir.path()));
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found.iter().any(|message| message.contains("insecure URL")),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|message| message.contains("does not verify the distribution checksum")),
            "{found:?}"
        );

        fs::write(
            dir.path().join("gradle/wrapper/gradle-wrapper.properties"),
            "distributionUrl=https\\://services.gradle.org/distributions/gradle-8.10-bin.zip\ndistributionSha256Sum=abc\n",
        )
        .unwrap();
        assert!(check_wrapper(dir.path()).is_empty());
    }

    #[test]
    fn wrapper_properties_are_required() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("gradlew"), "#!/bin/sh\n").unwrap();
        let found = messages(check_wrapper(dir.path()));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("Missing gradle/wrapper/gradle-wrapper.properties"),
            "{found:?}"
        );
    }

    #[test]
    fn a_ci_wrapper_must_be_committed() {
        let dir = tempfile::tempdir().unwrap();
        let workflow = dir.path().join(".github/workflows/ci.yml");
        fs::create_dir_all(workflow.parent().unwrap()).unwrap();
        fs::write(
            &workflow,
            "on:\n  push:\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: ./gradlew build\n",
        )
        .unwrap();

        let found = messages(check_wrapper(dir.path()));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("not committed"), "{found:?}");
    }

    #[test]
    fn maven_wrapper_is_checked_too() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".mvn/wrapper")).unwrap();
        fs::write(dir.path().join("mvnw"), "#!/bin/sh\n").unwrap();
        fs::write(
            dir.path().join(".mvn/wrapper/maven-wrapper.properties"),
            "distributionUrl=https\\://repo.maven.apache.org/maven2/org/apache/maven/apache-maven/3.9.9/apache-maven-3.9.9-bin.zip\n",
        )
        .unwrap();

        let found = messages(check_wrapper(dir.path()));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("does not verify the distribution checksum"),
            "{found:?}"
        );
    }

    #[test]
    fn gradle_locking_and_lockfiles_must_agree() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "dependencyLocking {\n    lockAllConfigurations()\n}\n",
        )
        .unwrap();
        let found = messages(check_locking(dir.path()));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("no lockfile is committed"), "{found:?}");

        fs::write(dir.path().join("gradle.lockfile"), "empty=\n").unwrap();
        assert!(check_locking(dir.path()).is_empty());

        fs::write(dir.path().join("build.gradle.kts"), "plugins {}\n").unwrap();
        let found = messages(check_locking(dir.path()));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("is not configured"), "{found:?}");
    }

    #[test]
    fn dependency_lock_directories_count_as_lockfiles() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "dependencyLocking {}\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("gradle/dependency-locks")).unwrap();
        fs::write(
            dir.path()
                .join("gradle/dependency-locks/compileClasspath.lockfile"),
            "empty=\n",
        )
        .unwrap();
        assert!(check_locking(dir.path()).is_empty());
    }

    #[test]
    fn maven_builds_have_no_gradle_lockfile_to_compare() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("pom.xml"), "<project/>\n").unwrap();
        fs::write(dir.path().join("gradle.lockfile"), "empty=\n").unwrap();
        assert!(check_locking(dir.path()).is_empty());
    }
}
