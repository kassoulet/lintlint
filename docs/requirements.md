# Requirements by profile

Every requirement the built-in profiles declare, grouped by profile.
Each row gives the star level the requirement belongs to, the
configuration key, and what it asks for. A `[profiles.<name>.checks]`
entry runs on every scan; a `[profiles.<name>.stars.<N>]` entry must
pass to reach level N. Profiles in your own configuration can add or
remove requirements.

<!-- Generated from src/assets/default.toml. Refresh with
`UPDATE_REQUIREMENTS=1 cargo test requirements_page_is_current`. -->

## cmake-cpp

C / C++ project built and tested with CMake and CTest

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |

## generic

Fallback for repositories without a specialised profile

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `require_git` | The project root is a git repository. |
| 1 | `required_files` | Each listed file exists, relative to the project root. |

## go

Go module or workspace using golangci-lint

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `check_toolchain_consistency` | The toolchain version agrees across configuration and CI. |
| 3 | `require_lockfile` | A lockfile is committed. |

## jvm

JVM project built with Gradle or Maven

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `check_toolchain_consistency` | The toolchain version agrees across configuration and CI. |

## kotlin

Kotlin project using ktlint

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `check_toolchain_consistency` | The toolchain version agrees across configuration and CI. |

## meson-cpp

Native C/C++ project using Meson and Ninja

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `required_files` | Each listed file exists, relative to the project root. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `require_lockfile` | A lockfile is committed. |

## meson-rs

Hybrid Meson and Rust workspace (e.g. GStreamer plugins, Cargo subprojects)

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `required_files` | Each listed file exists, relative to the project root. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `require_lockfile` | A lockfile is committed. |

## node

Node / TypeScript package

| Star | Name | What it asks for |
| --- | --- | --- |
| 3 | `check_toolchain_consistency` | The toolchain version agrees across configuration and CI. |

## python-fast

Python project using uv + ruff + ty (fast path)

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `forbid_wildcard_deps` | No dependency uses a wildcard version. |
| 3 | `require_lockfile` | A lockfile is committed. |

## python-legacy

Legacy Python project using setup.py; migrate to pyproject.toml

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `required_files` | Each listed file exists, relative to the project root. |

## python-meson

Python package with C/C++/Rust extensions built via meson-python

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `required_files` | Each listed file exists, relative to the project root. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `forbid_wildcard_deps` | No dependency uses a wildcard version. |
| 3 | `require_lockfile` | A lockfile is committed. |

## python-mypy

Python project using uv + mypy

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `forbid_wildcard_deps` | No dependency uses a wildcard version. |
| 3 | `require_lockfile` | A lockfile is committed. |

## python-rs

Modern Python & Rust hybrid project profile

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `check_workspace_deps` | Workspace dependencies resolve to local members at consistent versions. |
| 3 | `forbid_wildcard_deps` | No dependency uses a wildcard version. |
| 3 | `require_lockfile` | A lockfile is committed. |

## python-slow

Python project using uv + black + pylint (slower path)

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `forbid_wildcard_deps` | No dependency uses a wildcard version. |
| 3 | `require_lockfile` | A lockfile is committed. |

## repo

Git repository root: licence, README, .gitignore and CI

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `require_git` | The project root is a git repository. |
| 1 | `require_license` | A recognised licence file is present. |
| 1 | `required_files` | Each listed file exists, relative to the project root. |
| 2 | `require_ci` | At least one CI workflow or pipeline exists and parses. |

## repo-hygiene

OpenSSF Scorecard standards, documentation completeness, and license compliance

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `require_git` | The project root is a git repository. |
| 1 | `required_files` | Each listed file exists, relative to the project root. |

## ruby

Ruby project using Bundler and rubocop

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `check_toolchain_consistency` | The toolchain version agrees across configuration and CI. |
| 3 | `require_lockfile` | A lockfile is committed. |

## rust

Rust crate or workspace using cargo fmt + clippy

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `check_workspace_deps` | Workspace dependencies resolve to local members at consistent versions. |
| 3 | `forbid_wildcard_deps` | No dependency uses a wildcard version. |
| 3 | `require_lockfile` | A lockfile is committed. |

## sealed

Sealed baseline: supply chain safety + full repo governance, rated against the Sealed tier

| Star | Name | What it asks for |
| --- | --- | --- |
| — | `require_suppression_reason` | Every ignored advisory or suppression states a reason. |
| 1 | `forbidden_files` | None of the listed files exists. |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `require_git` | The project root is a git repository. |
| 1 | `require_license` | A recognised licence file is present. |
| 1 | `required_files` | Each listed file exists, relative to the project root. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 2 | `advisory_tools` | The listed advisory scanners run in CI or hooks. |
| 2 | `check_ci_hook_parity` | CI runs the tools and commands the hooks run. |
| 2 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 2 | `require_ci` | At least one CI workflow or pipeline exists and parses. |
| 2 | `require_installed_hooks` | The named git hooks are installed and executable. |
| 2 | `require_lockfile` | A lockfile is committed. |
| 2 | `require_pre_commit_config` | A pre-commit, prek or `[tool.prek]` configuration exists. |
| 2 | `require_prek` | The hook configuration is valid for prek, and nothing runs pre-commit against it. |
| 2 | `require_suppression_reason` | Every ignored advisory or suppression states a reason. |
| 2 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 3 | `check_ci_hook_parity` | CI runs the tools and commands the hooks run. |
| 3 | `forbid_pull_request_target` | No workflow reads the pull request head under `pull_request_target`. |
| 3 | `forbid_untrusted_expressions` | No workflow interpolates untrusted contexts into scripts. |
| 3 | `forbid_wildcard_deps` | No dependency uses a wildcard version. |
| 3 | `require_ci_permissions` | Workflows declare least-privilege `permissions`. |
| 3 | `require_sha_pins` | Actions are pinned to a full commit SHA. |
| 3 | `required_files` | Each listed file exists, relative to the project root. |
| 4 | `require_matrix_dimensions` | The CI matrix covers the listed dimensions, such as `os`. |
| 4 | `require_scorecard_ci` | OpenSSF Scorecard runs on pushes to the default branch. |
| 4 | `required_files` | Each listed file exists, relative to the project root. |
| 4 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 5 | `require_ci_caching` | CI caches dependencies or build output. |
| 5 | `require_clean_gitignore` | `.gitignore` covers build artefacts and caches. |
| 5 | `require_hermetic_builds` | Builds install from a frozen lockfile without resolving new code. |
| 5 | `require_secret_scanning` | A secret scanner runs in hooks and CI. |
| 5 | `require_slsa_provenance` | Build artifacts carry SLSA provenance. |

## security-base

Baseline repository security and secret prevention

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |

## shell

Shell scripts checked with shellcheck

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |

## star-ladder

Default star ladder for profiles that declare no tiers of their own

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `require_clean_gitignore` | `.gitignore` covers build artefacts and caches. |
| 1 | `require_git` | The project root is a git repository. |
| 1 | `require_license` | A recognised licence file is present. |
| 1 | `required_files` | Each listed file exists, relative to the project root. |
| 2 | `require_ci` | At least one CI workflow or pipeline exists and parses. |
| 2 | `require_concurrency_cancel` | Non-deploy workflows cancel superseded runs. |
| 2 | `require_job_timeouts` | Every CI job sets a timeout. |
| 2 | `require_pre_commit_config` | A pre-commit, prek or `[tool.prek]` configuration exists. |
| 3 | `require_ci_caching` | CI caches dependencies or build output. |
| 3 | `require_ci_permissions` | Workflows declare least-privilege `permissions`. |
| 3 | `require_sha_pins` | Actions are pinned to a full commit SHA. |
| 4 | `require_license_audit` | A dependency licence audit runs in CI. |
| 4 | `require_matrix_dimensions` | The CI matrix covers the listed dimensions, such as `os`. |
| 4 | `require_openssf_badge` | The README shows an OpenSSF badge, or `.openssf-bp.json` records the project id. |
| 4 | `require_osv_scanner` | `osv-scanner` covers the project in CI. |
| 4 | `require_vulnerability_scan` | A stack-native advisory scan runs in CI or hooks. |
| 4 | `required_files` | Each listed file exists, relative to the project root. |
| 5 | `require_hermetic_builds` | Builds install from a frozen lockfile without resolving new code. |
| 5 | `require_secret_scanning` | A secret scanner runs in hooks and CI. |
| 5 | `require_slsa_provenance` | Build artifacts carry SLSA provenance. |

## supply-chain

Strict supply chain security, vulnerability scanning, and SBOM generation

| Star | Name | What it asks for |
| --- | --- | --- |
| 1 | `forbidden_tools` | None of the listed tools is referenced in configuration. |
| 1 | `require_git` | The project root is a git repository. |
| 1 | `required_tools` | Each listed tool is referenced by a scanned configuration file. |
| 2 | `require_ci` | At least one CI workflow or pipeline exists and parses. |
| 3 | `require_sha_pins` | Actions are pinned to a full commit SHA. |
