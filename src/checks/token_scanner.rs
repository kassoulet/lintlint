//! Fast token search across project configuration files.

use std::fs;
use std::path::{Path, PathBuf};

use crate::checks::ci_auditor::workflow_files;

const CANDIDATES: &[&str] = &[
    "pyproject.toml",
    "meson.build",
    "meson_options.txt",
    "meson.options",
    "Cargo.toml",
    "go.mod",
    "go.work",
    ".golangci.yml",
    ".golangci.yaml",
    ".golangci.toml",
    ".golangci.json",
    "Gemfile",
    ".rubocop.yml",
    "prek.toml",
    "package.json",
    "rust-toolchain.toml",
    "rustfmt.toml",
    ".pre-commit-config.yaml",
    ".pre-commit-config.yml",
    ".bandit",
    "bandit.yaml",
    ".gitleaks.toml",
    "gitleaks.toml",
    ".trufflehog.yaml",
    "ruff.toml",
    ".ruff.toml",
    "ty.toml",
    "setup.cfg",
    "tox.ini",
    "noxfile.py",
    "Makefile",
    "justfile",
    ".gitlab-ci.yml",
    ".circleci/config.yml",
    ".circleci/config.yaml",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    // JavaScript linters and formatters keep their settings beside
    // `package.json`, which may not list them when they run through npx.
    "biome.json",
    "biome.jsonc",
    ".oxlintrc.json",
    "oxlint.config.ts",
    "eslint.config.js",
    "eslint.config.mjs",
    "eslint.config.cjs",
    "eslint.config.ts",
    ".eslintrc",
    ".eslintrc.js",
    ".eslintrc.cjs",
    ".eslintrc.json",
    ".eslintrc.yml",
    ".eslintrc.yaml",
    // Markdown linters, which a project may run only through a hook or an
    // editor, keep their settings in their own files.
    ".markdownlint.json",
    ".markdownlint.jsonc",
    ".markdownlint.yaml",
    ".markdownlint.yml",
    ".markdownlint-cli2.jsonc",
    ".markdownlint-cli2.yaml",
    ".markdownlint-cli2.cjs",
    ".markdownlint-cli2.mjs",
    ".rumdl.toml",
    "rumdl.toml",
    ".mdlrc",
    ".pymarkdown.json",
    ".pymarkdown.yaml",
    // Link checkers.
    "lychee.toml",
    ".lycheeignore",
    ".markdown-link-check.json",
    "linkinator.config.json",
];

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

pub struct Hit {
    pub path: String,
    pub line: usize,
}

pub struct ConfigFile {
    pub path: String,
    pub contents: String,
}

pub struct ConfigFiles {
    files: Vec<ConfigFile>,
}

impl ConfigFiles {
    pub fn load(root: &Path) -> Self {
        let mut paths: Vec<PathBuf> = CANDIDATES
            .iter()
            .map(|name| root.join(name))
            .filter(|path| path.is_file())
            .collect();
        paths.extend(workflow_files(root));

        let mut files = Vec::new();
        for path in paths {
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if metadata.len() > MAX_FILE_BYTES {
                continue;
            }
            let Ok(contents) = fs::read_to_string(&path) else {
                continue;
            };
            let display = crate::report::display_path(path.strip_prefix(root).unwrap_or(&path));
            let contents = if is_package_manifest(&display) {
                mask_package_metadata(&contents)
            } else if display.starts_with(".github/workflows/") {
                mask_workflow_names(&contents)
            } else {
                contents
            };
            files.push(ConfigFile {
                path: display,
                contents,
            });
        }
        Self { files }
    }

    /// First occurrence outside comment lines. Used for required tools: a tool
    /// that only appears in a comment is not actually configured. A token
    /// may list alternatives separated by `|`, any of which counts:
    /// `biome | oxlint` is met by either linter.
    pub fn find_code(&self, token: &str) -> Option<Hit> {
        if token.contains('|') {
            return token
                .split('|')
                .map(str::trim)
                .filter(|alternative| !alternative.is_empty())
                .find_map(|alternative| self.find_code(alternative));
        }
        // A settings file of the tool configures it whatever it holds: a
        // `.markdownlint.yaml` need not name markdownlint.
        let lower = token.trim().to_ascii_lowercase();
        if !lower.contains(' ') {
            if let Some(file) = self
                .files
                .iter()
                .find(|file| names_settings_file(&file.path, &lower))
            {
                return Some(Hit {
                    path: file.path.clone(),
                    line: 1,
                });
            }
        }
        for file in &self.files {
            for (index, line) in file.contents.lines().enumerate() {
                if is_comment_line(line) {
                    continue;
                }
                if token_matches(line, token) {
                    return Some(Hit {
                        path: file.path.clone(),
                        line: index + 1,
                    });
                }
            }
        }
        None
    }

    /// Whether the project holds settings of its own for `token`: a
    /// configuration file named after the tool (`ruff.toml`, `.eslintrc.json`,
    /// `biome.json`) or a `[tool.<token>]` table. That is stronger evidence
    /// than a mention, which may be a dependency pin or a CI step that runs
    /// the tool on something else. Alternatives (`a | b`) count when any does.
    pub fn configures(&self, token: &str) -> bool {
        token
            .split('|')
            .map(|alternative| alternative.trim().to_ascii_lowercase())
            .filter(|alternative| !alternative.is_empty() && !alternative.contains(' '))
            .any(|alternative| {
                self.files.iter().any(|file| {
                    names_settings_file(&file.path, &alternative)
                        || (file.path.ends_with(".toml")
                            && file
                                .contents
                                .lines()
                                .any(|line| opens_tool_table(line, &alternative)))
                })
            })
    }

    /// Every occurrence outside comment lines. Used for forbidden tools: a
    /// comment that names a tool ("generates code for eslint") runs nothing.
    pub fn hits(&self, token: &str) -> Vec<Hit> {
        let mut hits = Vec::new();
        for file in &self.files {
            for (index, line) in file.contents.lines().enumerate() {
                if !is_comment_line(line) && token_matches(line, token) {
                    hits.push(Hit {
                        path: file.path.clone(),
                        line: index + 1,
                    });
                }
            }
        }
        hits
    }

    /// Every loaded file as `(path relative to the project root, contents)`.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files
            .iter()
            .map(|file| (file.path.as_str(), file.contents.as_str()))
    }
}

/// Whether `path` is a settings file of `tool`: its name, without a leading
/// dot, is the tool's name followed by an extension or `rc` (`ruff.toml`,
/// `.ruff.toml`, `.eslintrc.json`, `eslint.config.js`).
fn names_settings_file(path: &str, tool: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.strip_prefix('.').unwrap_or(name).to_ascii_lowercase();
    name.strip_prefix(tool)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.') || rest.starts_with("rc"))
}

/// Whether a TOML line opens the `[tool.<tool>]` table or one of its
/// subtables.
fn opens_tool_table(line: &str, tool: &str) -> bool {
    line.trim_start()
        .strip_prefix("[tool.")
        .and_then(|rest| rest.strip_prefix(tool))
        .is_some_and(|rest| rest.starts_with(']') || rest.starts_with('.'))
}

/// Manifests whose package metadata describes the project in prose.
fn is_package_manifest(path: &str) -> bool {
    matches!(path, "pyproject.toml" | "Cargo.toml" | "package.json")
}

/// Blank the `name:` lines of a workflow, keeping the line numbers: a job or
/// step name is a label, so a step called "Run the ESLint migrate codegen"
/// configures no eslint.
pub fn mask_workflow_names(contents: &str) -> String {
    let mut masked: Vec<&str> = contents
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            let key = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim_start();
            if key.starts_with("name:") { "" } else { line }
        })
        .collect();
    if contents.ends_with('\n') {
        masked.push("");
    }
    masked.join("\n")
}

/// Metadata keys whose values describe or categorise the package rather than
/// configure a tool: ruff lists `flake8` and `pylint` among its keywords
/// without running either.
const METADATA_KEYS: &[&str] = &["keywords", "description", "classifiers", "categories"];

/// Blank the values of the package metadata keys, keeping every line so the
/// line numbers of the remaining hits do not move. A value that opens a list
/// or a multi-line string is blanked up to the line that closes it.
pub fn mask_package_metadata(contents: &str) -> String {
    let mut masked: Vec<&str> = Vec::new();
    let mut closing: Option<&str> = None;
    for line in contents.lines() {
        if let Some(close) = closing {
            if line.contains(close) {
                closing = None;
            }
            masked.push("");
            continue;
        }
        let Some(value) = metadata_value(line) else {
            masked.push(line);
            continue;
        };
        let value = value.trim();
        closing = ["\"\"\"", "'''"]
            .into_iter()
            .find(|quote| value.starts_with(quote) && !value[quote.len()..].contains(quote))
            .or_else(|| (value.starts_with('[') && !value.contains(']')).then_some("]"));
        masked.push("");
    }
    let mut result = masked.join("\n");
    if contents.ends_with('\n') {
        result.push('\n');
    }
    result
}

/// The value after `key =` (TOML) or `"key":` (JSON) when the line assigns
/// one of the metadata keys.
fn metadata_value(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    METADATA_KEYS.iter().find_map(|key| {
        let rest = trimmed
            .strip_prefix(&format!("\"{key}\""))
            .or_else(|| trimmed.strip_prefix(key))?;
        let rest = rest.trim_start();
        rest.strip_prefix('=').or_else(|| rest.strip_prefix(':'))
    })
}

/// Case-insensitive whole-word match. `-`, `_` and alphanumerics count as word
/// characters, so `black` does not match `blacken-docs` and `uv` does not match
/// `uvx`.
/// A canonical spelling for a known tool token, so `cargo-deny` and
/// `cargo deny` are interchangeable in `required_tools`.
fn canonical_tool(token: &str) -> Option<&'static str> {
    match token.trim().to_ascii_lowercase().as_str() {
        "cargo-audit" => Some("cargo audit"),
        "cargo-deny" => Some("cargo deny"),
        "cargo-sbom" | "cargo-sboms" | "cargo sboms" => Some("cargo sbom"),
        "spdx-tool" => Some("spdx"),
        "bundle-audit" | "bundler-audit" | "bundle audit" | "bundler audit" => {
            Some("bundler-audit")
        }
        _ => None,
    }
}

/// Whether a line references `token` or its canonical spelling.
pub fn token_matches(line: &str, token: &str) -> bool {
    line_matches(line, token)
        || canonical_tool(token).is_some_and(|canonical| line_matches(line, canonical))
        || runs_through_action(line, token)
}

/// Whether the line uses an action that runs `token`: a workflow step on
/// `anchore/sbom-action` runs syft without naming it.
fn runs_through_action(line: &str, token: &str) -> bool {
    let line = line.to_ascii_lowercase();
    let token = token.trim();
    ACTION_TOKENS.iter().any(|(action, tools)| {
        line.contains(action) && tools.iter().any(|tool| tool.eq_ignore_ascii_case(token))
    })
}

pub fn line_matches(line: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let haystack = line.to_ascii_lowercase();
    let needle = token.to_ascii_lowercase();
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(&needle) {
        let index = start + offset;
        let end = index + needle.len();
        let before_ok = haystack[..index]
            .chars()
            .next_back()
            .is_none_or(|character| !is_word_char(character));
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|character| !is_word_char(character));
        if before_ok && after_ok {
            return true;
        }
        // Both strings have the same byte length (`to_ascii_lowercase` only
        // touches ASCII), but `index + 1` can land inside a multi-byte
        // character and panic the next slice; step to the next char instead.
        start = index + haystack[index..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Word characters are Unicode alphanumerics plus `_` and `-`, so a forbidden
/// non-ASCII token is not matched inside a longer word either.
fn is_word_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_' || character == '-'
}

/// Actions that run a tool under a name that is not a whole-word token.
const ACTION_TOKENS: &[(&str, &[&str])] = &[
    ("aquasecurity/trivy-action", &["trivy"]),
    ("anchore/scan-action", &["grype"]),
    ("anchore/sbom-action", &["syft"]),
    ("ossf/scorecard-action", &["scorecard"]),
    ("fsfe/reuse-action", &["reuse"]),
    ("golangci/golangci-lint-action", &["golangci-lint"]),
];

/// Whether an action reference runs `step`. `aquasecurity/trivy-action` cannot
/// be found by whole-word matching because the tool name is followed by `-`.
pub fn action_matches(action: &str, step: &str) -> bool {
    let action = action.to_ascii_lowercase();
    ACTION_TOKENS.iter().any(|(name, tools)| {
        action.contains(name) && tools.iter().any(|tool| line_matches(step, tool))
    })
}

pub fn is_comment_line(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with('#')
        || line.starts_with("//")
        || line.starts_with("<!--")
        || line.starts_with("/*")
}

#[cfg(test)]
mod config_tests {
    use super::ConfigFiles;

    #[test]
    fn required_tools_ignore_comments() {
        let dir = std::env::temp_dir().join(format!("lintlint-tokens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("pyproject.toml"),
            "# uv is mentioned here only\n[tool.ruff]\nline-length = 100\n",
        )
        .unwrap();

        let files = ConfigFiles::load(&dir);
        // A tool named only in a comment is neither configured nor in use.
        assert!(files.hits("uv").is_empty());
        assert!(files.find_code("uv").is_none());
        assert!(files.find_code("ruff").is_some());
        // An action that runs a tool configures it.
        std::fs::write(
            dir.join("Makefile"),
            "sbom:\n\t# uses: anchore/sbom-action@v0 in CI\nci:\n\tuses: anchore/sbom-action@v0\n",
        )
        .unwrap();
        let files = ConfigFiles::load(&dir);
        assert!(files.find_code("syft").is_some());
        // Any alternative of a `|` list counts.
        assert!(files.find_code("black | ruff").is_some());
        assert!(files.find_code("black | uv").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod metadata_tests {
    use super::{mask_package_metadata, mask_workflow_names};

    #[test]
    fn workflow_names_are_not_a_tool_reference() {
        let workflow = "name: eslint\njobs:\n  lint:\n    steps:\n      - name: Run the ESLint migrate codegen\n        run: cargo codegen\n      - run: biome ci\n";
        let masked = mask_workflow_names(workflow);
        assert!(!masked.to_ascii_lowercase().contains("eslint"), "{masked}");
        assert!(masked.contains("biome ci"), "{masked}");
        assert_eq!(masked.lines().count(), workflow.lines().count());
    }

    #[test]
    fn package_metadata_is_not_a_tool_reference() {
        let pyproject = "[project]\nname = \"ruff\"\nkeywords = [\n    \"flake8\",\n    \"pylint\",\n]\ndescription = \"faster than black\"\nclassifiers = [\"Topic :: mypy\"]\n\n[tool.black]\n";
        let masked = mask_package_metadata(pyproject);
        assert_eq!(masked.lines().count(), pyproject.lines().count());
        for tool in ["flake8", "pylint", "mypy"] {
            assert!(!masked.contains(tool), "{tool} in {masked}");
        }
        // A tool section still names its tool, on its own line.
        assert_eq!(masked.lines().nth(9), Some("[tool.black]"));

        let package = "{\n  \"keywords\": [\"eslint\", \"prettier\"],\n  \"devDependencies\": {\"eslint\": \"9\"}\n}\n";
        let masked = mask_package_metadata(package);
        assert!(masked.contains("devDependencies"));
        assert_eq!(masked.matches("eslint").count(), 1, "{masked}");

        let doc = "description = \"\"\"\nUses pylint.\n\"\"\"\nname = \"x\"\n";
        let masked = mask_package_metadata(doc);
        assert!(
            !masked.contains("pylint") && masked.contains("name = \"x\""),
            "{masked}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{line_matches, token_matches};

    #[test]
    fn whole_word_matching() {
        assert!(line_matches(
            "  - repo: https://github.com/psf/black",
            "black"
        ));
        assert!(line_matches("black = \"24.1\"", "black"));
        assert!(!line_matches("blacken-docs", "black"));
        assert!(!line_matches("cargo uvx run", "uv"));
        assert!(line_matches("run: uv run ruff check .", "uv"));
        assert!(line_matches(
            "entry: cargo clippy --all-targets",
            "cargo clippy"
        ));
        assert!(token_matches("run: cargo deny check", "cargo-deny"));
        assert!(token_matches(
            "run: cargo audit --deny warnings",
            "cargo-audit"
        ));
        assert!(!token_matches("run: cargo deny check", "cargo audit"));
    }

    #[test]
    fn non_ascii_tokens_do_not_panic() {
        // A token whose first character is multi-byte used to make the search
        // resume inside that character, panicking on the next slice.
        assert!(line_matches("café noir", "café"));
        // The first match is not a whole word, so the search continues past
        // the multi-byte match to find the standalone one.
        assert!(line_matches("écran é", "é"));
        assert!(!line_matches("éclair", "é"));
        assert!(!line_matches("name = \"éé\"", "é"));
        assert!(line_matches("naïve", "naïve"));
    }
}
