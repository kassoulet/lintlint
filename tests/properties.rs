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

/// A small valid configuration used as the base for mutation testing.
const BASE_CONFIG: &str = "[profiles.base]\nrequired_tools = [\"uv\"]\nforbidden_tools = [\"black\"]\n\n[profiles.child]\nextends = [\"base\"]\nrequired_tools = [\"ruff\"]\n\n[profiles.child.inheritance]\nrequired_tools_mode = \"extend\"\n";

const MUTATION_ALPHABET: &[char] = &['[', ']', '=', '"', '\n', '#', '.', ',', ' ', 'é'];

/// Delete, duplicate, insert or drop the tail of the source at random.
fn mutate(rng: &mut Rng, source: &str) -> String {
    let mut chars: Vec<char> = source.chars().collect();
    for _ in 0..=rng.below(3) {
        if chars.is_empty() {
            break;
        }
        match rng.below(4) {
            0 => {
                chars.remove(rng.below(chars.len()));
            }
            1 => {
                let index = rng.below(chars.len());
                let ch = chars[index];
                chars.insert(index, ch);
            }
            2 => {
                let index = rng.below(chars.len() + 1);
                chars.insert(index, MUTATION_ALPHABET[rng.below(MUTATION_ALPHABET.len())]);
            }
            _ => {
                chars.truncate(rng.below(chars.len()));
            }
        }
    }
    chars.into_iter().collect()
}

fn graph_config(edges: &[Vec<usize>]) -> String {
    let mut config = String::new();
    for (name, targets) in edges.iter().enumerate() {
        config.push_str(&format!("[profiles.p{name}]\n"));
        if !targets.is_empty() {
            let list: Vec<String> = targets
                .iter()
                .map(|target| format!("\"p{target}\""))
                .collect();
            config.push_str(&format!("extends = [{}]\n", list.join(", ")));
        }
        config.push('\n');
    }
    config
}

fn has_cycle(edges: &[Vec<usize>]) -> bool {
    fn visit(node: usize, edges: &[Vec<usize>], state: &mut [u8]) -> bool {
        if state[node] == 1 {
            return true;
        }
        if state[node] == 2 {
            return false;
        }
        state[node] = 1;
        for &next in &edges[node] {
            if visit(next, edges, state) {
                return true;
            }
        }
        state[node] = 2;
        false
    }

    let mut state = vec![0u8; edges.len()];
    (0..edges.len()).any(|node| visit(node, edges, &mut state))
}

#[test]
fn inheritance_cycles_are_reported_exactly_when_the_graph_has_one() {
    for seed in 0..30u64 {
        let mut rng = Rng::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_5A5A_A5A5);
        let count = 1 + rng.below(4);
        let mut edges = Vec::with_capacity(count);
        for _ in 0..count {
            let mut targets = Vec::new();
            for target in 0..count {
                if rng.below(100) < 35 {
                    targets.push(target);
                }
            }
            edges.push(targets);
        }

        let dir = tempfile::tempdir().unwrap();
        let config = graph_config(&edges);
        fs::write(dir.path().join(".lintlint.toml"), &config).unwrap();

        let output = run(&["profile", "validate"], dir.path());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("panicked"), "seed {seed}: {stderr}");

        if has_cycle(&edges) {
            assert_eq!(
                output.status.code(),
                Some(2),
                "seed {seed}: a cyclic graph must be a configuration error: {stderr}\nconfig:\n{config}"
            );
            assert!(
                stderr.contains("inheritance cycle"),
                "seed {seed}: {stderr}\nconfig:\n{config}"
            );
        } else {
            assert_ne!(
                output.status.code(),
                Some(2),
                "seed {seed}: an acyclic graph must not be rejected: {stderr}\nconfig:\n{config}"
            );
            assert!(
                !stderr.contains("inheritance cycle"),
                "seed {seed}: {stderr}\nconfig:\n{config}"
            );
        }
    }
}

#[test]
fn mutated_configs_fail_cleanly_instead_of_panicking() {
    for seed in 0..40u64 {
        let dir = tempfile::tempdir().unwrap();
        let mut rng = Rng::new(seed.wrapping_mul(0xD134_2543_DE82_EF95) ^ 0x5A5A_A5A5_5A5A_A5A5);
        let config = mutate(&mut rng, BASE_CONFIG);
        fs::write(dir.path().join(".lintlint.toml"), &config).unwrap();

        let output = run(&["profile", "validate"], dir.path());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("panicked"),
            "seed {seed}: {stderr}\nconfig:\n{config}"
        );
        assert!(
            matches!(output.status.code(), Some(0) | Some(1) | Some(2)),
            "seed {seed}: unexpected exit {:?}, stderr: {stderr}\nconfig:\n{config}",
            output.status.code()
        );
        if output.status.code() == Some(2) {
            assert!(
                stderr.starts_with("lintlint: "),
                "seed {seed}: a configuration error must be reported cleanly: {stderr}\nconfig:\n{config}"
            );
        }
    }
}

#[test]
fn known_invalid_configs_are_rejected_with_a_diagnostic() {
    let cases: &[(&str, &str)] = &[
        ("empty file", ""),
        ("profiles not a table", "profiles = 5\n"),
        ("unclosed table", "[profiles.a\nextends = []\n"),
        ("extends not a list", "[profiles.a]\nextends = 3\n"),
        ("unknown field", "[profiles.a]\nbogus_key = 1\n"),
        (
            "unknown merge mode",
            "[profiles.a]\n[profiles.a.inheritance]\nrequired_tools_mode = \"merge\"\n",
        ),
        ("unknown parent", "[profiles.a]\nextends = [\"ghost\"]\n"),
        ("wrong setting type", "[settings]\nmax_depth = \"deep\"\n"),
    ];

    for (label, config) in cases {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".lintlint.toml"), config).unwrap();

        let output = run(&["profile", "validate"], dir.path());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{label}: expected a configuration error, stderr: {stderr}"
        );
        assert!(
            stderr.starts_with("lintlint: ") && stderr.contains("configuration"),
            "{label}: unhelpful diagnostic: {stderr}"
        );
    }
}
