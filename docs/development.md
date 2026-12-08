# Development

- [Architecture](#architecture)
- [Calibration corpus](#calibration-corpus)
- [Generated files](#generated-files)
- [Hooks](#hooks)
- [Continuous integration](#continuous-integration)
- [Security tooling](#security-tooling)
- [Releasing](#releasing)

The [contributing guide](../CONTRIBUTING.md) covers the setup and the
conventions; this page explains how the repository is built and checked.

## Architecture

```text
src/
├── main.rs            command dispatch, parallel analysis, report merging, exit code
├── cli.rs             command line definition (clap)
├── config.rs          configuration schema, resolution and profile inheritance
├── scanner.rs         traversal and project discovery
├── profile.rs         profile detection and selection
├── stars.rs           star ladders, check levels and ratings
├── rules.rs           rule registry behind `lintlint explain`
├── report.rs          result model
├── reporter.rs        human, JSON, JUnit, GitHub, SARIF and Markdown output
├── html.rs            self-contained HTML report
├── baseline.rs        baselines and inline suppressions
├── diff.rs            --dirty-only and --since, reading .git directly
├── fix.rs             remediation planning and application
├── badge.rs           README star badges
├── workspace.rs       workspace-report drift and health scores
├── requirements.rs    the generated docs/requirements.md
├── assets/            built-in profiles, JSON schema and embedded fonts
└── checks/
    ├── mod.rs         per-project orchestration
    ├── token_scanner.rs  tool search across configuration files
    ├── ci_auditor.rs  GitHub, GitLab and CircleCI workflows
    ├── git_hook.rs    repository and hook inspection
    ├── prek.rs        prek and pre-commit configuration
    ├── parity.rs      hook/CI parity, action pins, hook stages
    ├── deps.rs        lockfiles and version constraints
    ├── supply_chain.rs  advisory scans, SBOMs, dependency updates, cargo deny
    ├── security.rs    bandit, gitleaks and secret hygiene
    ├── governance.rs  licenses, documentation and OpenSSF criteria
    ├── hygiene.rs     .gitignore entries and stray files
    ├── toolchain.rs   version pins against CI setup versions
    ├── toml_sections.rs, toml_values.rs  required TOML content
    ├── python_build.rs  Python packaging and installs
    ├── meson.rs, golang.rs, jvm.rs  stack-specific checks
```

Traversal uses the `ignore` crate, so `.gitignore` is respected and heavy
build directories are pruned, and it continues below repository roots, so
monorepo packages are found and record the project that encloses them. Each
project is analysed on a `rayon` thread pool sized by `--jobs`.

## Calibration corpus

A rating is only useful if it ranks real projects sensibly, so the ladder is
calibrated on a corpus of nearly forty open-source projects: templates,
mainstream projects in each stack (Flask, tokio, Vite, Prometheus, Guava,
HarfBuzz, curl...) and supply-chain references such as Scorecard and cosign.

```bash
scripts/corpus.sh                  # clone what is missing, then rate the corpus
scripts/corpus.sh --scan-only      # rate the clones already there
scripts/corpus.sh --check          # fail when a change re-rates a project
scripts/corpus.sh --update         # record the new ratings once intended
```

The corpus is cloned into `~/lintlint-corpus`, outside the checkout, and
rated with `scripts/corpus.toml`: the built-in configuration, except that a
Python project without ruff is rated by `python-classic` and a JavaScript
project without biome, oxlint or Vite+ by `node-classic`, since the survey
measures the ecosystem as it is rather than against the modern default.

`scripts/corpus-stars.txt` records each project's rating and profiles.
Run `--check` after changing a check or a ladder: a moved rating is either
the intended effect or a false positive to fix. The clones follow each
project's latest commit, so re-clone before blaming lintlint for a drift.

`scripts/stack.sh` audits a larger, rougher sample: trees rebuilt from one
language of the [the-stack-smol](https://huggingface.co/datasets/bigcode/the-stack-smol)
dataset.

## Generated files

Two files are generated from `src/assets/default.toml`, and a test fails
when either is out of date:

```bash
UPDATE_REQUIREMENTS=1 cargo test requirements_page_is_current       # docs/requirements.md
UPDATE_CORPUS_CONFIG=1 cargo test --test scripts corpus_config_is_current  # scripts/corpus.toml
```

The rule table in [checks](checks.md#rule-ids) must list exactly the rules
the registry defines, which a test also checks.

## Hooks

```bash
prek install --hook-type pre-commit --hook-type commit-msg
```

`.pre-commit-config.yaml` declares local hooks that run the tools on `PATH`,
except rumdl, whose pinned wheel prek installs itself:

| Hook | Stage | Runs |
| --- | --- | --- |
| `cargo-fmt` | pre-commit | `cargo fmt --check` |
| `cargo-clippy` | pre-commit | `cargo clippy --all-targets -- -D warnings` |
| `actionlint` | pre-commit | checks every workflow |
| `shellcheck` | pre-commit | checks the shell scripts |
| `rumdl` | pre-commit | lints the Markdown documentation, with the settings in `.rumdl.toml` |
| `no-co-authors` | commit-msg | `scripts/no-co-authors.sh`, which rejects `Co-authored-by:` trailers in any spelling |
| `gitleaks` | manual | `gitleaks detect --no-git --redact` |

Install actionlint and shellcheck once:

```bash
go install github.com/rhysd/actionlint/cmd/actionlint@v1.7.12
sudo apt-get install shellcheck      # or: brew install shellcheck
```

gitleaks runs at the manual stage, `prek run --hook-stage manual gitleaks`,
because it is not part of the Rust toolchain. `.prekignore` keeps prek out of
`tests/fixtures/`, whose deliberately broken hook configurations must never
run; after editing it, run `prek list --refresh`.

`scripts/bump-action.sh <action> <sha> <tag>` updates a pinned action and
its release comment in every workflow at once, so the two cannot drift.

## Continuous integration

`.github/workflows/hooks.yml` runs on pushes to `main` and on pull requests:

| Job | What it does |
| --- | --- |
| `prek` | Runs every hook over all files, so a skipped local hook cannot land, and applies the co-author check to the pushed commit messages |
| `cargo` | Runs `cargo test` and the self-scan, `cargo run -- scan . --fail-on warn` |
| `platform` | Builds and tests on Ubuntu, macOS and Windows |
| `advisories` | Runs `cargo audit`, `cargo deny check licenses bans` and `osv-scanner` on `Cargo.lock` |
| `supply-chain` | Scans the history with gitleaks and writes an SPDX SBOM with syft |

`.github/workflows/scorecard.yml` runs OpenSSF Scorecard on pushes to `main`
and weekly, and publishes the results shown by the README badge.
`.github/workflows/codeql.yml` runs CodeQL on the Rust sources and the
workflows, and `.github/workflows/links.yml` checks the documentation's
links with lychee (settings in `lychee.toml`); both run on pushes, pull
requests and weekly.

The repository audits itself with its own `.lintlint.toml`, which applies the
`rust` profile with a five-star ladder and excludes the fixtures. Keep the
self-scan at five stars: a new check that trips on this repository is fixed
here, not baselined.

To reproduce CI locally:

```bash
prek run --all-files                     # fmt, clippy, actionlint, shellcheck, rumdl
prek run --hook-stage manual gitleaks    # the secret scan
cargo test
cargo run -- scan . --fail-on warn       # the self-scan
```

## Security tooling

`.gitleaks.toml` keeps the default gitleaks rules, adds rules for a committed
gitleaks baseline and a hardcoded token, and allowlists `tests/fixtures/`,
whose keys and `.env` files are deliberately fake.
`tests/fixtures/gitleaks_allowlist/` holds the same fake credential inside
and outside that tree, so `cargo test` proves the allowlist hides one copy
and still reports the other. `GITLEAKS_VERSION` is set once in `hooks.yml`,
so the tests and the history scan use the same release.

`deny.toml` allows permissive licenses, plus `MPL-2.0` for the `colored`
crate, and rejects duplicate crate versions except the Windows-only
`windows-sys` split. Dependabot keeps the crates and the actions up to date.

## Releasing

1. Move the `Unreleased` entries of `CHANGELOG.md` under the new version and
   date, and bump the version in `Cargo.toml`.
2. Commit, tag `v<version>` and push the tag.

`.github/workflows/release.yml` runs on the tag only. It checks that the tag
matches `Cargo.toml`, creates the GitHub release, attaches Linux x86_64 and
aarch64 archives with their SHA-256 checksums, and publishes the crate to
crates.io.
