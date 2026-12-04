//! Property tests over generated project trees.
//!
//! The generator is a small deterministic xorshift PRNG so failures reproduce
//! from the seed alone. The invariants are the ones a scan must never break:
//! no panic, valid JSON, sorted unique project roots, pruned directories never
//! reported, and malformed manifests surfacing as findings instead of crashes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const CONFIG: &str = r#"
[profiles.demo]
detect_all = ["Cargo.toml"]

[profiles.demo.checks]
require_lockfile = true
forbid_wildcard_deps = true
check_toolchain_consistency = true
check_ci_hook_parity = true
required_tools = ["uv"]
required_files = ["README.md"]

[profiles.demo.ci]
required_steps = ["ruff check"]

[profiles.demo.toml_sections]
"pyproject.toml" = ["tool.ruff"]
"#;

const SNIPPETS: &[&str] = &[
    "",
    "[",
    "[[package",
    "{",
    "null:",
    "repos: [oops",
    "name =",
    "\u{1}\u{2}",
    "[package]\nname = 1",
    "jobs:\n  - :\n",
    "%YAML 1.2\n---\n",
    "{\"name\": 1",
];

const MANIFESTS: &[&str] = &[
    "pyproject.toml",
    "Cargo.toml",
    "package.json",
    ".pre-commit-config.yaml",
    ".github/workflows/ci.yml",
    ".gitlab-ci.yml",
];

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        value
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() as usize) % limit
    }
}

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lintlint"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to run lintlint")
}

fn json(report: &Output, seed: u64) -> Value {
    serde_json::from_slice(&report.stdout).unwrap_or_else(|err| {
        panic!(
            "seed {seed}: invalid JSON ({err}); stderr: {}",
            String::from_utf8_lossy(&report.stderr)
        )
    })
}

#[test]
fn traversal_is_sorted_unique_and_never_enters_pruned_directories() {
    for seed in 0..40u64 {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".lintlint.toml"), CONFIG).unwrap();
        let mut rng = Rng::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let expected = build_tree(&mut rng, dir.path(), seed);

        let output = run(&["scan", ".", "--format", "json"], dir.path());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("panicked"), "seed {seed}: {stderr}");

        let report = json(&output, seed);
        let roots: Vec<&str> = report["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|project| project["root"].as_str().unwrap())
            .collect();

        assert!(
            roots.windows(2).all(|pair| pair[0] < pair[1]),
            "seed {seed}: roots must be sorted and unique: {roots:?}"
        );
        for root in &roots {
            assert!(
                !root
                    .split('/')
                    .any(|part| part == "target" || part == "node_modules" || part == ".git"),
                "seed {seed}: pruned directory reported: {root}"
            );
        }

        let mut names: Vec<String> = roots
            .iter()
            .map(|root| root.rsplit('/').next().unwrap_or_default().to_string())
            .collect();
        names.sort();
        let mut expected = expected;
        expected.sort();
        assert_eq!(names, expected, "seed {seed}: roots: {roots:?}");
    }
}

fn build_tree(rng: &mut Rng, root: &Path, seed: u64) -> Vec<String> {
    let mut dirs: Vec<PathBuf> = vec![root.to_path_buf()];
    for index in 0..rng.below(5) {
        let parent = dirs[rng.below(dirs.len())].clone();
        let dir = parent.join(format!("d{seed}_{index}"));
        fs::create_dir_all(&dir).unwrap();
        dirs.push(dir);
    }

    // The root always becomes a project because `.git` is a detection marker.
    let mut expected = vec![root.file_name().unwrap().to_string_lossy().to_string()];
    for dir in &dirs {
        if rng.below(100) < 55 {
            fs::write(
                dir.join("Cargo.toml"),
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
            )
            .unwrap();
            if dir != root {
                expected.push(dir.file_name().unwrap().to_string_lossy().to_string());
            }
        }
        if rng.below(100) < 20 {
            let name = if rng.below(2) == 0 {
                "target"
            } else {
                "node_modules"
            };
            let ignored = dir.join(name);
            fs::create_dir_all(ignored.join("deep")).unwrap();
            fs::write(
                ignored.join("Cargo.toml"),
                "[package]\nname = \"ignored\"\nversion = \"0.1.0\"\n",
            )
            .unwrap();
            fs::write(
                ignored.join("deep/Cargo.toml"),
                "[package]\nname = \"ignored\"\nversion = \"0.1.0\"\n",
            )
            .unwrap();
        }
    }

    fs::create_dir_all(root.join(".git/hooks")).unwrap();
    if rng.below(2) == 0 {
        fs::write(
            root.join(".git/Cargo.toml"),
            "[package]\nname = \"hidden\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        if rng.below(2) == 0 {
            let _ = symlink(root, root.join("__loop"));
        }
        if rng.below(2) == 0 {
            let _ = symlink(root.join("missing-target"), dirs[0].join("__dangling"));
        }
    }

    expected
}

#[test]
fn malformed_manifests_never_panic_and_keep_json_valid() {
    for seed in 0..40u64 {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".lintlint.toml"), CONFIG).unwrap();

        let repo = dir.path().join("broken");
        fs::create_dir_all(repo.join(".github/workflows")).unwrap();
        let mut rng = Rng::new(seed.wrapping_mul(0x2545_F491_4F6C_DD1D));

        for manifest in MANIFESTS {
            if rng.below(3) == 0 {
                continue;
            }
            let mut contents = String::new();
            for _ in 0..=rng.below(3) {
                contents.push_str(SNIPPETS[rng.below(SNIPPETS.len())]);
                if rng.below(2) == 0 {
                    contents.push('\n');
                }
            }
            fs::write(repo.join(manifest), contents).unwrap();
        }

        let output = run(
            &["scan", ".", "--profile", "demo", "--format", "json"],
            dir.path(),
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("panicked"), "seed {seed}: {stderr}");
        assert!(
            matches!(output.status.code(), Some(0) | Some(1)),
            "seed {seed}: unexpected exit {:?}, stderr: {stderr}",
            output.status.code()
        );
        json(&output, seed);
    }
}
