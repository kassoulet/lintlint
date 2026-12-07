# Requirements by profile

Every requirement the built-in profiles declare, grouped by profile.
Each profile says what it is for and when a scan selects it. Each row
gives the star level the requirement belongs to, the configuration
key, and what the check reads: the files, globs or fields it
inspects, followed by the value this profile declares. A
`[profiles.<name>.checks]` entry runs on every scan; a
`[profiles.<name>.stars.<N>]` entry must pass to reach level N.
Profiles in your own configuration can add or remove requirements.

<!-- Generated from src/assets/default.toml. Refresh with
`UPDATE_REQUIREMENTS=1 cargo test requirements_page_is_current`. -->

## cmake-cpp

C / C++ project built and tested with CMake and CTest

Auto-selected when `CMakeLists.txt` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `cmake`, `ctest` |

## generic

Fallback for repositories without a specialised profile

Not auto-selected: it is used through another profile's `extends` list or when a scan names it with `--profile`.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `require_git` | The project root, or an ancestor, holds a `.git` directory or a linked worktree file. |
| 1 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `.gitignore` |

## go

Go module or workspace using golangci-lint

Auto-selected when one of `go.mod`, `go.work` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `golangci-lint` |
| 3 | `check_toolchain_consistency` | The versions pinned in `.python-version`, `rust-toolchain.toml`, `Cargo.toml` `rust-version`, `pyproject.toml` `requires-python`, `package.json` `engines.node`, `go.mod`/`go.work`, `.go-version`, `.ruby-version`, `pom.xml` and Gradle toolchains agree with what CI installs. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `go.sum` |

## jvm

JVM project built with Gradle or Maven

Auto-selected when one of `build.gradle`, `settings.gradle`, `pom.xml` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `gradle` |
| 3 | `check_toolchain_consistency` | The versions pinned in `.python-version`, `rust-toolchain.toml`, `Cargo.toml` `rust-version`, `pyproject.toml` `requires-python`, `package.json` `engines.node`, `go.mod`/`go.work`, `.go-version`, `.ruby-version`, `pom.xml` and Gradle toolchains agree with what CI installs. |

## kotlin

Kotlin project using ktlint

Auto-selected when one of `build.gradle.kts`, `settings.gradle.kts`, `.ktlint`, `detekt.yml` exists, or `build.gradle` names one of `org.jetbrains.kotlin.jvm`, `kotlin-dsl`, `apply plugin: 'kotlin'`, `kotlin("jvm")`.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `ktlint` |
| 3 | `check_toolchain_consistency` | The versions pinned in `.python-version`, `rust-toolchain.toml`, `Cargo.toml` `rust-version`, `pyproject.toml` `requires-python`, `package.json` `engines.node`, `go.mod`/`go.work`, `.go-version`, `.ruby-version`, `pom.xml` and Gradle toolchains agree with what CI installs. |

## meson-cpp

Native C/C++ project using Meson and Ninja

Auto-selected when `meson.build` exists and one of `meson_options.txt`, `meson.options`, `subprojects` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_files` | None of these paths exists under the project root: `CMakeLists.txt`, `Makefile`, `configure.ac`, `Makefile.am` |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `cmake`, `autotools` |
| 1 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `meson.build` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `meson`, `ninja`, `gitleaks` |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |

## meson-rs

Hybrid Meson and Rust workspace (e.g. GStreamer plugins, Cargo subprojects)

Auto-selected when `meson.build` and `Cargo.toml` exist.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_files` | None of these paths exists under the project root: `CMakeLists.txt`, `Makefile`, `configure.ac`, `Makefile.am` |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `cmake` |
| 1 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `meson.build` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `meson`, `ninja`, `cargo`, `cargo clippy`, `cargo fmt | rustfmt`, `gitleaks` |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |

## node

JavaScript / TypeScript package linted with biome or oxlint

Auto-selected when `package.json` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `eslint`, `prettier`, `tslint` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `biome | oxlint | vite-plus` |
| 3 | `check_toolchain_consistency` | The versions pinned in `.python-version`, `rust-toolchain.toml`, `Cargo.toml` `rust-version`, `pyproject.toml` `requires-python`, `package.json` `engines.node`, `go.mod`/`go.work`, `.go-version`, `.ruby-version`, `pom.xml` and Gradle toolchains agree with what CI installs. |
| 3 | `forbid_wildcard_deps` | `Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |

## node-classic

JavaScript / TypeScript package linted with eslint + prettier

Auto-selected when `package.json` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `tslint` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `eslint`, `prettier` |
| 3 | `check_toolchain_consistency` | The versions pinned in `.python-version`, `rust-toolchain.toml`, `Cargo.toml` `rust-version`, `pyproject.toml` `requires-python`, `package.json` `engines.node`, `go.mod`/`go.work`, `.go-version`, `.ruby-version`, `pom.xml` and Gradle toolchains agree with what CI installs. |
| 3 | `forbid_wildcard_deps` | `Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |

## oss

Open-source project ladder: the default rating for every repository

Not auto-selected: every profile that declares no tiers of its own is rated against this ladder.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `require_clean_gitignore` | `.gitignore` (or the workspace root's) ignores the detected stack's build output: `.venv/`, `__pycache__/`, `*.pyc`, `target/`, `node_modules/`, `builddir/`, `_build/`, `subprojects/packagecache/`. |
| 1 | `require_git` | The project root, or an ancestor, holds a `.git` directory or a linked worktree file. |
| 1 | `require_license` | A root `LICENSE*`, `LICENCE*`, `COPYING*` or `UNLICENSE*` file, or a `LICENSES/` directory, holds a recognised licence text (MIT, Apache-2.0, GPL, BSD, ...); the `license` and `license-files` values of `Cargo.toml`, `pyproject.toml` and `package.json` must agree with it, and the governance profiles also require `.reuse/dep5` or `SPDX-License-Identifier` headers. |
| 1 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `README.md`, `.gitignore` |
| 2 | `require_ci` | A pipeline exists and parses: `.github/workflows/*.yml`/`*.yaml`, `.gitlab-ci.yml` or `.circleci/config.yml`/`config.yaml`. |
| 2 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |
| 3 | `forbid_pull_request_target` | No `pull_request_target` workflow reads the pull request head (`github.event.pull_request.head.*`, `github.event.issue.*`) (`.github/workflows/*.yml`). |
| 3 | `forbid_untrusted_expressions` | No `run:` script in `.github/workflows/*.yml` interpolates `${{ github.event.pull_request.* }}` or `${{ github.event.issue.* }}`; pass them through `env`. |
| 3 | `require_ci_permissions` | Every workflow declares `permissions`, workflow-wide or per job, without broad write scopes (`.github/workflows/*.yml`). |
| 3 | `require_hermetic_builds` | A CI command installs from the lockfile with `--frozen`, `--locked`, `--frozen-lockfile`, `--no-update` or `npm ci`, in a workflow or a local action. |
| 3 | `require_sha_pins` | Every `uses:` action and reusable workflow in `.github/workflows/*.yml` points at a full 40-character commit SHA; local `./` actions are exempt. |
| 4 | `require_license_audit` | A licence audit command (`cargo deny`, `cargo-about`, `pip-licenses`, `license-checker`, `liccheck` or `scancode`) appears in CI or hooks. |
| 4 | `require_matrix_dimensions` | One job's `strategy.matrix` defines every listed dimension, such as `os` covering ubuntu, macOS and Windows: `os` |
| 4 | `require_openssf_badge` | `README.md` links a `bestpractices.coreinfrastructure.org/projects/` or `securityscorecards.dev/projects/` badge, or `.openssf-bp.json` exists. |
| 4 | `require_osv_scanner` | `osv-scanner` is named in a scanned CI or hook file. |
| 4 | `require_secret_scanning` | The profile's secret scanner (`gitleaks` or `trufflehog`) runs in the hook configuration and in a CI command. |
| 4 | `require_vulnerability_scan` | One of `cargo audit`, `uv audit`, `pip-audit`, `safety check`, `npm audit`, `govulncheck`, `bundler-audit`, `osv-scanner` or `dependency-review` is named in a scanned CI or hook file. |
| 4 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `CODE_OF_CONDUCT.md` |
| 5 | `forbid_ignored_cves_without_reason` | Every advisory ignored in `audit.toml`, `deny.toml` or `.pip-audit.toml` is a table entry with a `reason` or an expiry date, not a bare id. |
| 5 | `require_scorecard_ci` | `ossf/scorecard-action` runs in a `.github/workflows/*.yml` triggered by a push to `main` or `master`. |
| 5 | `require_security_policy` | `SECURITY.md` has a security heading, says how to report a vulnerability and names a private channel (private reporting, an email address or a disclosure process). |
| 5 | `require_slsa_provenance` | A `.github/workflows/*.yml` names `actions/attest-build-provenance`, `actions/attest`, `slsa-github-generator` or `attestations:`. |

## python-classic

Python project using black + pylint, with any package manager

Auto-selected when `pyproject.toml` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_files` | None of these paths exists under the project root: `setup.py` |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `autopep8`, `yapf` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `black`, `pylint`, `bandit` |
| 3 | `forbid_wildcard_deps` | `Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |

## python-fast

Python project using the Astral stack: uv + ruff + ty

Auto-selected when `pyproject.toml` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_files` | None of these paths exists under the project root: `setup.py` |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `black`, `mypy` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `uv`, `ruff`, `ty`, `bandit` |
| 3 | `forbid_wildcard_deps` | `Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `uv.lock` |

## python-legacy

Legacy Python project using setup.py; migrate to pyproject.toml

Auto-selected when `setup.py` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_files` | None of these paths exists under the project root: `setup.py` |
| 1 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `pyproject.toml` |

## python-meson

Python package with C/C++/Rust extensions built via meson-python

Auto-selected when `pyproject.toml` and `meson.build` exist.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_files` | None of these paths exists under the project root: `setup.py` |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `setuptools`, `distutils`, `autopep8` |
| 1 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `pyproject.toml`, `meson.build` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `uv`, `ruff`, `ty`, `meson`, `ninja`, `bandit`, `gitleaks` |
| 3 | `forbid_wildcard_deps` | `Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |

## python-mypy

Python project type-checked with mypy, with any formatter and package manager

Auto-selected when `pyproject.toml` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_files` | None of these paths exists under the project root: `setup.py` |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `autopep8` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `mypy`, `bandit` |
| 3 | `forbid_wildcard_deps` | `Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |

## python-rs

Modern Python & Rust hybrid project profile

Auto-selected when `pyproject.toml` and `Cargo.toml` exist.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_files` | None of these paths exists under the project root: `setup.py` |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `black`, `pylint`, `flake8`, `mypy`, `autopep8` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `uv`, `ruff`, `ty`, `cargo clippy`, `cargo fmt | rustfmt`, `bandit` |
| 3 | `check_workspace_deps` | Every member's `Cargo.toml` uses the version from `[workspace.dependencies]`, or inherits it with `workspace = true`. |
| 3 | `forbid_wildcard_deps` | `Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `uv.lock`, `Cargo.lock` |

## repo

Git repository root: licence, README, .gitignore and CI

Auto-selected when `.git` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `require_git` | The project root, or an ancestor, holds a `.git` directory or a linked worktree file. |
| 1 | `require_license` | A root `LICENSE*`, `LICENCE*`, `COPYING*` or `UNLICENSE*` file, or a `LICENSES/` directory, holds a recognised licence text (MIT, Apache-2.0, GPL, BSD, ...); the `license` and `license-files` values of `Cargo.toml`, `pyproject.toml` and `package.json` must agree with it, and the governance profiles also require `.reuse/dep5` or `SPDX-License-Identifier` headers. |
| 1 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `.gitignore` |
| 2 | `require_ci` | A pipeline exists and parses: `.github/workflows/*.yml`/`*.yaml`, `.gitlab-ci.yml` or `.circleci/config.yml`/`config.yaml`. |

## repo-hygiene

OpenSSF Scorecard standards, documentation completeness, and license compliance

Not auto-selected: it is used through another profile's `extends` list or when a scan names it with `--profile`.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_files` | None of these paths exists under the project root: none declared. |
| 1 | `require_git` | The project root, or an ancestor, holds a `.git` directory or a linked worktree file. |
| 1 | `require_license` | A root `LICENSE*`, `LICENCE*`, `COPYING*` or `UNLICENSE*` file, or a `LICENSES/` directory, holds a recognised licence text (MIT, Apache-2.0, GPL, BSD, ...); the `license` and `license-files` values of `Cargo.toml`, `pyproject.toml` and `package.json` must agree with it, and the governance profiles also require `.reuse/dep5` or `SPDX-License-Identifier` headers. |
| 1 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `README.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `CHANGELOG.md`, `.github/dependabot.yml` |

## ruby

Ruby project using Bundler and rubocop

Auto-selected when one of `Gemfile`, `.rubocop.yml`, `.ruby-version` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `rubocop`, `bundler-audit` |
| 3 | `check_toolchain_consistency` | The versions pinned in `.python-version`, `rust-toolchain.toml`, `Cargo.toml` `rust-version`, `pyproject.toml` `requires-python`, `package.json` `engines.node`, `go.mod`/`go.work`, `.go-version`, `.ruby-version`, `pom.xml` and Gradle toolchains agree with what CI installs. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Gemfile.lock` |

## rust

Rust crate or workspace using cargo fmt + clippy

Auto-selected when `Cargo.toml` exists.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `cargo fmt | rustfmt`, `cargo clippy` |
| 3 | `check_workspace_deps` | Every member's `Cargo.toml` uses the version from `[workspace.dependencies]`, or inherits it with `workspace = true`. |
| 3 | `forbid_wildcard_deps` | `Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock` |

## sealed

Sealed baseline: supply chain safety + full repo governance, rated against the Sealed tier

Not auto-selected: it is used through another profile's `extends` list or when a scan names it with `--profile`.

| Star | Name | What it checks |
| --- | --- | --- |
| — | `require_suppression_reason` | Every `# lintlint-ignore: <rule> -- <reason>` annotation in a scanned file carries a non-empty reason after `--`. |
| 1 | `forbidden_files` | None of these paths exists under the project root: none declared. |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: none declared. |
| 1 | `require_clean_gitignore` | `.gitignore` (or the workspace root's) ignores the detected stack's build output: `.venv/`, `__pycache__/`, `*.pyc`, `target/`, `node_modules/`, `builddir/`, `_build/`, `subprojects/packagecache/`. |
| 1 | `require_git` | The project root, or an ancestor, holds a `.git` directory or a linked worktree file. |
| 1 | `require_license` | A root `LICENSE*`, `LICENCE*`, `COPYING*` or `UNLICENSE*` file, or a `LICENSES/` directory, holds a recognised licence text (MIT, Apache-2.0, GPL, BSD, ...); the `license` and `license-files` values of `Cargo.toml`, `pyproject.toml` and `package.json` must agree with it, and the governance profiles also require `.reuse/dep5` or `SPDX-License-Identifier` headers. |
| 1 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `README.md`, `.gitignore` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `gitleaks`, `syft` |
| 2 | `check_ci_hook_parity` | Every tool the hook configuration runs also runs in CI, and the reverse; hooks are compared with the commands in `.github/workflows/*.yml`, `.gitlab-ci.yml` and `.circleci/config.*`. |
| 2 | `require_ci` | A pipeline exists and parses: `.github/workflows/*.yml`/`*.yaml`, `.gitlab-ci.yml` or `.circleci/config.yml`/`config.yaml`. |
| 2 | `require_installed_hooks` | These hook scripts exist in the git hooks directory (honouring `core.hooksPath`), are executable and are not the stock sample: `pre-commit` |
| 2 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |
| 2 | `require_pre_commit_config` | One of `prek.toml`, `.pre-commit-config.yaml`, `.pre-commit-config.yml`, `[tool.prek]` in `pyproject.toml`, or `[package.metadata.prek]`/`[workspace.metadata.prek]` in `Cargo.toml` exists; the nearest repository root's configuration counts for a member. |
| 2 | `require_prek` | The effective hook configuration parses, pins every `rev`, defines at least one hook, and no `pre-commit` runner is invoked against a prek configuration. |
| 2 | `require_suppression_reason` | Every `# lintlint-ignore: <rule> -- <reason>` annotation in a scanned file carries a non-empty reason after `--`. |
| 3 | `check_ci_hook_parity` | Every tool the hook configuration runs also runs in CI, and the reverse; hooks are compared with the commands in `.github/workflows/*.yml`, `.gitlab-ci.yml` and `.circleci/config.*`. |
| 3 | `forbid_pull_request_target` | No `pull_request_target` workflow reads the pull request head (`github.event.pull_request.head.*`, `github.event.issue.*`) (`.github/workflows/*.yml`). |
| 3 | `forbid_untrusted_expressions` | No `run:` script in `.github/workflows/*.yml` interpolates `${{ github.event.pull_request.* }}` or `${{ github.event.issue.* }}`; pass them through `env`. |
| 3 | `forbid_wildcard_deps` | `Cargo.toml` dependency tables (`dependencies`, `dev-dependencies`, `build-dependencies`, `target.*`, `workspace.dependencies`) and `pyproject.toml` requirements (`project.dependencies`, optional groups, dependency groups, `tool.poetry.dependencies`) use a bounded version. |
| 3 | `require_ci_permissions` | Every workflow declares `permissions`, workflow-wide or per job, without broad write scopes (`.github/workflows/*.yml`). |
| 3 | `require_hermetic_builds` | A CI command installs from the lockfile with `--frozen`, `--locked`, `--frozen-lockfile`, `--no-update` or `npm ci`, in a workflow or a local action. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |
| 3 | `require_sha_pins` | Every `uses:` action and reusable workflow in `.github/workflows/*.yml` points at a full 40-character commit SHA; local `./` actions are exempt. |
| 4 | `require_license_audit` | A licence audit command (`cargo deny`, `cargo-about`, `pip-licenses`, `license-checker`, `liccheck` or `scancode`) appears in CI or hooks. |
| 4 | `require_matrix_dimensions` | One job's `strategy.matrix` defines every listed dimension, such as `os` covering ubuntu, macOS and Windows: `os` |
| 4 | `require_openssf_badge` | `README.md` links a `bestpractices.coreinfrastructure.org/projects/` or `securityscorecards.dev/projects/` badge, or `.openssf-bp.json` exists. |
| 4 | `require_osv_scanner` | `osv-scanner` is named in a scanned CI or hook file. |
| 4 | `require_secret_scanning` | The profile's secret scanner (`gitleaks` or `trufflehog`) runs in the hook configuration and in a CI command. |
| 4 | `require_vulnerability_scan` | One of `cargo audit`, `uv audit`, `pip-audit`, `safety check`, `npm audit`, `govulncheck`, `bundler-audit`, `osv-scanner` or `dependency-review` is named in a scanned CI or hook file. |
| 4 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `CODE_OF_CONDUCT.md`, `.github/dependabot.yml` |
| 4 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `syft` |
| 5 | `forbid_ignored_cves_without_reason` | Every advisory ignored in `audit.toml`, `deny.toml` or `.pip-audit.toml` is a table entry with a `reason` or an expiry date, not a bare id. |
| 5 | `require_scorecard_ci` | `ossf/scorecard-action` runs in a `.github/workflows/*.yml` triggered by a push to `main` or `master`. |
| 5 | `require_security_policy` | `SECURITY.md` has a security heading, says how to report a vulnerability and names a private channel (private reporting, an email address or a disclosure process). |
| 5 | `require_slsa_provenance` | A `.github/workflows/*.yml` names `actions/attest-build-provenance`, `actions/attest`, `slsa-github-generator` or `attestations:`. |
| 5 | `required_files` | These paths exist under the project root (a `.devcontainer/devcontainer.json` must also parse and pin its image): `.devcontainer/devcontainer.json` |

## security-base

Baseline repository security and secret prevention

Not auto-selected: it is used through another profile's `extends` list or when a scan names it with `--profile`.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: `detect-secrets` |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `gitleaks` |

## shell

Shell scripts checked with shellcheck

Auto-selected when the tree holds a shell script (a `#!` line naming a shell) and no language profile matches.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `shellcheck` |

## supply-chain

Strict supply chain security, vulnerability scanning, and SBOM generation

Not auto-selected: it is used through another profile's `extends` list or when a scan names it with `--profile`.

| Star | Name | What it checks |
| --- | --- | --- |
| 1 | `forbidden_tools` | None of these tools is named, outside comments, in a scanned manifest, hook configuration or CI file: none declared. |
| 1 | `require_git` | The project root, or an ancestor, holds a `.git` directory or a linked worktree file. |
| 1 | `required_tools` | Each tool is named as a whole word, outside comments, in a scanned manifest, hook configuration or CI file (`pyproject.toml`, `Cargo.toml`, `package.json`, `.pre-commit-config.yaml`, `.github/workflows/*.yml`, ...); an entry such as `biome | oxlint` is met by any of its tools: `gitleaks`, `syft` |
| 2 | `require_ci` | A pipeline exists and parses: `.github/workflows/*.yml`/`*.yaml`, `.gitlab-ci.yml` or `.circleci/config.yml`/`config.yaml`. |
| 3 | `require_lockfile` | A committed lockfile exists at the root or the enclosing workspace root, is not in `.gitignore`, and is named: `Cargo.lock`, `uv.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |
| 3 | `require_sha_pins` | Every `uses:` action and reusable workflow in `.github/workflows/*.yml` points at a full 40-character commit SHA; local `./` actions are exempt. |
