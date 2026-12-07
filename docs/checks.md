# Checks

- [What each check does](#what-each-check-does)
- [What the checks read](#what-the-checks-read)
- [Rule IDs](#rule-ids)

[Requirements by profile](requirements.md) shows which of these checks each
built-in profile enables, and at which star level.

## What each check does

Every check is either satisfied or reports findings, and any finding blocks
the star level the check belongs to. The severity only decides the exit code,
through `--fail-on`.

| Check | Severity | Behaviour |
| --- | --- | --- |
| `require_git` | error | `.git` exists (directory or worktree file) |
| `require_pre_commit_config` | error | A hook configuration exists: `prek.toml`, `.pre-commit-config.yaml`/`.yml`, `[tool.prek]` or Cargo `metadata.prek`; a member without its own configuration uses the enclosing repository root's, and a member `prek.toml` overrides it |
| `require_prek` | error | Hook configuration exists and nothing runs `pre-commit` against a prek-only config |
| `require_installed_hooks` | error / warn | Hook exists in the git hooks directory (honours worktrees and `core.hooksPath`), is executable, has a shebang and is not the stock sample |
| `require_ci` | error | At least one GitHub Actions workflow, `.gitlab-ci.yml` or `.circleci/config.yml` exists and parses; workspace members are covered by the workspace or repository root's CI, without checking that a workflow job actually targets the member |
| `required_tools` | error | The tool is named outside comments in a scanned configuration file, or a workflow uses an action that runs it; an entry such as `biome \| oxlint` is met by any of its tools, and a workspace member also counts the tools its root configures |
| `forbidden_tools` | error | The tool is not named outside comments in any scanned configuration file; workflow job and step names do not count |
| `required_files` | warn | File exists relative to the project root; `.gitignore` is only required at the repository root, since nested projects and workspace members share the root's file, and any README (`Readme.md`, `README.rst`, `README`) satisfies `README.md` |
| `forbidden_files` | error | File does not exist relative to the project root; the Python profiles use this to ban `setup.py` in favour of `pyproject.toml` |
| `hygiene` | warn / info | `.gitignore` covers `__pycache__` (which holds Python 3's bytecode), a `.venv` that exists without ignoring itself (uv, virtualenv and Python 3.13 `venv` write their own `.gitignore`), `target`, `node_modules` for the detected stack, and Meson build output (one build directory among `build`, `builddir`, `_build` and `.mesonpy`, `subprojects/packagecache` when a `subprojects` directory exists, and `dist` for a Meson Python package); entries are matched with gitignore semantics, so `/target`, `*.py[cod]` and `**/node_modules` all count, and a workspace member also accepts entries from the workspace root's `.gitignore`; reports stray `.DS_Store`, `*.pyc`, `*.orig`, `*.swp` files, but not the `Cargo.toml.orig` files `cargo vendor` writes |
| `toml_sections` | error / warn | Required TOML sections exist; missing config file is a warning |
| `toml_values` | error / warn | Required dotted TOML keys exist and hold the expected string; a missing file is a warning |
| `meson_build` | error | `meson.build` has balanced strings and delimiters and declares `project(...)` on line 1 |
| `meson_wrap` | warn / info | `subprojects/*.wrap` files parse as INI, every `[wrap-git]` pins a `revision`, and no source URL uses unencrypted HTTP; unknown sections are informational |
| `ninja` | warn | A Meson project's CI invokes `meson`, `ninja` or `samu` |
| `python_build_backend` | error / warn | `pyproject.toml` declares a modern PEP 517 backend (`mesonpy`, `hatchling.build`, `flit_core.buildapi`, `maturin`, `setuptools.build_meta` with `setuptools>=61.0`) and legacy `setup.py` packaging is flagged |
| `python_install_step` | error | CI uses an isolated build/install (`uv pip install .`, `python -m build`, `meson setup && ninja`) instead of `python setup.py install`/`develop` |
| `bandit_config` | error / warn | When Bandit is required, a configuration exists in `[tool.bandit]`, `.bandit` or `bandit.yaml` and defines a baseline/exclusion or severity threshold |
| `secret_scanner` | error | A required secret scanner (`gitleaks` or `trufflehog`) is configured in hooks **and** runs in CI |
| `gitleaks_config` | warn | `.gitleaks.toml` or `gitleaks.toml` exists when gitleaks is enforced; default rules are not disabled globally (`useDefault = false` with no rules, or a wildcard allowlist); and each `[[rules]]` entry has a unique non-empty `id`, a description, and a non-empty `regex` or `path` |
| `golangci_config` | error / warn | When `golangci-lint` is required, a non-empty `.golangci.yml`/`.golangci.yaml`/`.golangci.toml`/`.golangci.json` exists and parses |
| `go_workspace` | error | Every `use` directory in `go.work` exists and holds a `go.mod` |
| `jvm_wrapper` | error / warn | A committed Maven or Gradle wrapper sets an https `distributionUrl` and a `distributionSha256Sum`; CI does not run a wrapper that is not committed |
| `jvm_locking` | warn | Gradle `dependencyLocking` and a committed `gradle.lockfile` or `gradle/dependency-locks/` agree |
| `secret_hygiene` | error | Sensitive files (`.env`, `.env.local`, `.env.production`, `*.pem`, `*.key`, `id_rsa`, `id_ed25519`, `credentials.json`, `service-account.json`, secret baseline files) are covered by `.gitignore` in nested directories too, and a sensitive file staged in git is reported even when ignored; `.env.example` and `.env.template` are exempt |
| `vulnerability_scanner` | error | A required advisory scanner (`cargo audit`, `cargo deny`, `uv audit`, `bundler-audit`, `trivy`, `grype`) runs in CI or hooks; `aquasecurity/trivy-action` and `anchore/scan-action` count as their tool |
| `sbom_generation` | warn | A CI build or release step runs `syft`, `cargo sbom` or `spdx`, or uses `anchore/sbom-action` |
| `dependabot_config` | warn | `.github/dependabot.yml` or a Renovate config exists and Dependabot covers `cargo`, `pip` or `github-actions` |
| `cargo_deny` | error / warn | When `cargo deny` is required and `Cargo.toml` exists, `deny.toml` or `.cargo/deny.toml` enforces license allowlists, duplicate crates and security advisories |
| `license_compliance` | error / warn | A `LICENSE`-style file or a `LICENSES/` directory exists, and `.reuse/dep5` or an `SPDX-License-Identifier` header declares REUSE compliance; a multi-licensed project declares one file per license (`LICENSE-MIT`, `LICENSE-APACHE`, `COPYING.LESSER`) instead of a bare `LICENSE`, and every license file holds a recognised license text (MIT and MIT-Modern-Variant, Apache-2.0, GPL, LGPL, AGPL, MPL, EPL, BSD, ISC, curl, Unlicense, CC0, CC-BY, BSL, Zlib), and a license declared in `Cargo.toml`, `pyproject.toml` (including `license = { file = ... }`, whose id is the text of that file, and a PEP 639 `license-files` list whose globs declare every file they match) or `package.json` (an SPDX expression, or a license name such as `Apache License 2.0`) has a file for each declared license while every shipped file is one the manifest lists; a text the check does not know, a `license = { file = ... }` that is missing, unreadable or unrecognised, a `license-files` pattern that matches no file (a list whose patterns all miss is one finding naming the whole list), or a manifest and files that disagree, is reported as a warning |
| `readme_structure` | warn | `README.md` has Installation, Usage and License or Contributing headings |
| `readme_badge` | warn | A lintlint badge in the README advertises the rating the scan settled on and links this repository, and caps the rating at Audited until refreshed with `--badge` or `--fix` |
| `security_policy` | error | `SECURITY.md` explains private vulnerability reporting and its disclosure channel |
| `contributing_guide` | warn | `CONTRIBUTING.md` documents local setup and pull request guidance |
| `changelog_format` | warn | `CHANGELOG.md` follows Keep a Changelog or Conventional Commits |
| `scorecard_ci` | warn | `ossf/scorecard-action` runs on pushes to `main`/`master` |
| `ci.required_workflow_triggers` | warn | Trigger declared in some workflow |
| `ci.required_steps` | error | Step appears as a whole-word command in a GitHub `run`/`uses`, a GitLab job script or a CircleCI `run` step, so a step merely *named* after the tool does not count; a step that only survives in GitHub comments is reported as such, and when CI runs the hook manager (`pre-commit run`, `prek run`, a prek action) the tools configured in the hooks count too, including the commands behind standard remote hook ids (`ruff-check` → `ruff check`, `clippy` → `cargo clippy`) |
| branch filters | warn | `push`/`pull_request` branch filters match at least one local ref |
| `require_lockfile` | error / warn | Lockfiles implied by the manifests (`Cargo.lock`; `uv.lock`/`poetry.lock`/`pdm.lock`/`pylock.toml`; `package-lock.json`/`pnpm-lock.yaml`/`yarn.lock`/`bun.lock`/`bun.lockb`) exist; Cargo, uv and npm workspace members use the workspace root's lockfile, and an ignored lockfile is a warning |
| `dependencies.lockfiles` | error / warn | Explicit lockfile list that must exist |
| `forbid_wildcard_deps` | warn | `Cargo.toml` and `pyproject.toml` requirements are pinned: flags `*`, `>=0.0.0`, lower-bound-only specs and bare Python requirements |
| `check_workspace_deps` | warn | Cargo workspace members inherit `[workspace.dependencies]` instead of pinning a conflicting version |
| `dependencies.advisory_tools` | error | Commands such as `cargo audit` appear in CI or a hook configuration |
| `check_ci_hook_parity` | warn | The same lint/format/type tools run in hooks and in CI (GitHub Actions, GitLab CI or CircleCI; Maven/Gradle plugins count when CI runs the build tool); a tool named only on a comment line (for example `# shellcheck disable=SC2086`) is not configured |
| `required_hook_stages` | warn | Each stage is declared in the hook configuration or installed in the hooks directory; `pre-commit` counts as declared when `default_install_hook_types` is absent, because that is the stage both managers install by default |
| action & runner hygiene | warn | GitHub Actions and reusable workflow `jobs.<id>.uses` references are pinned to a version tag or commit SHA; deprecated runners and no-longer-maintained action majors are flagged. `dtolnay/rust-toolchain` is exempt for its documented channel refs (`@stable`, `@beta`, `@nightly`, numeric versions), which select a toolchain rather than an action revision. With `require_sha_pins`, only a full 40-character commit SHA is accepted, so even that documented channel exception is rejected; the SLSA generator's reusable workflows (`slsa-framework/slsa-github-generator`) stay exempt at a `vX.Y.Z` release tag, which their provenance verification requires |
| `ci_workflow` | error | GitHub Actions workflows have an `on:` trigger and every job defines `runs-on` and steps |
| `ci_permissions` | warn | Workflows declare a least-privilege `permissions` block at workflow or job level (`require_permissions`) |
| `ci_pull_request_target` | error | `pull_request_target` workflows never read the pull request head (`forbid_pull_request_target`): checking out `github.event.pull_request.head.sha` or `github.head_ref`, or interpolating pull request text outside an `env:` mapping, is reported; binding it in `env:` is the safe pattern and passes |
| `ci_injection` | error | `run:` scripts do not interpolate attacker-controlled `github.event` data (`forbid_untrusted_expressions`) |
| `ci_timeout` | warn | Jobs set `timeout-minutes` (`require_timeout_minutes`) |
| `ci_matrix` | warn | At least one job matrix combines the configured dimensions (`require_matrix_dimensions`) |
| `ci_concurrency` | warn | Push and pull request workflows have a `concurrency` group (`require_concurrency`) and cancel superseded runs (`require_concurrency_cancel`); deployment workflows are exempt from cancelling because an in-flight deploy must finish, and a deployment that sets `cancel-in-progress: true` is warned about instead; `deploy_actions` and `deploy_commands` in `[profiles.<name>.ci]` extend the built-in deployment detection |
| `ci_continue_on_error` | warn | Jobs and steps do not ignore failures (`forbid_continue_on_error`) |
| `prek_config` | error / warn | prek configuration is unique, complete and pins remote hook repositories |
| `prek_runner` | error / warn | prek and pre-commit are not mixed; a prek-only configuration is never run with `pre-commit` |
| `toolchain` | error / warn | `.python-version`, `rust-toolchain`, `rust-version`, `requires-python`, `engines.node`, `go.mod`/`go.work`, `.go-version`, `pom.xml`, Gradle toolchains, `.java-version`, `.sdkmanrc`, `.ruby-version` and a `Gemfile` `ruby` directive agree with the versions CI installs |
| `star_gate` | error | With `--enforce-stars <LEVEL>`, a profile with star tiers reaches that level; human output groups blockers by the tier they unlock |
| `check_levels` | error | Every executed check is attached to a star level by a profile; a check no profile maps fails the scan instead of being ignored |
| `devcontainer_config` | error | `.devcontainer/devcontainer.json` or `.devcontainer.json` exists and parses as JSONC |
| `ci_os_matrix` | warn | A single CI matrix covers Ubuntu, macOS and Windows `os` values |
| inline suppressions | warn / error | `# lintlint-ignore: <rule> -- <reason>` hides a violation on the same line (including as a trailing comment) or the line below it; a missing reason is reported (error when `require_suppression_reason` is set) |

## What the checks read

lintlint never runs project code or tools: it reads files.

- **Tools** are matched case-insensitively as whole words, where `-` and `_`
  are part of a word, so `black` does not match `blacken-docs` and `uv` does
  not match `uvx`. Comment lines (`#`, `//`, `<!--`, `/*`), package metadata
  (`keywords`, `description`, `classifiers`) and workflow job and step names
  never count. The scanned files are the manifests (`pyproject.toml`,
  `Cargo.toml`, `package.json`, `go.mod`, `Gemfile`, `pom.xml`, the Gradle
  and Meson build files), the hook configurations (`prek.toml`,
  `.pre-commit-config.yaml`), the linter configurations (`ruff.toml`,
  `biome.json`, the eslint and oxlint files, `.golangci.yml`,
  `.rubocop.yml`, `.gitleaks.toml`, `.bandit`), `Makefile`, `justfile`,
  `tox.ini`, `noxfile.py`, and every CI file (`.github/workflows/*.yml`,
  `.gitlab-ci.yml`, `.circleci/config.yml`).
- **Actions** count as the tool they run: `aquasecurity/trivy-action`
  (trivy), `anchore/scan-action` (grype), `anchore/sbom-action` (syft),
  `ossf/scorecard-action`, `fsfe/reuse-action` and
  `golangci/golangci-lint-action`. Known spellings are equivalent, such as
  `cargo-deny` and `cargo deny`.
- **CI steps** are matched as whole commands in GitHub `run` and `uses`,
  GitLab job scripts and CircleCI `run` steps. When CI runs the hook manager
  (`prek run`, `pre-commit run`), the tools of the configured hooks count
  too.
- **Governance files** are read directly: `LICENSE` and `LICENSES/`,
  `README.md`, `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`,
  `deny.toml`, `.github/dependabot.yml`, `renovate.json` and the
  devcontainer configuration.

## Rule IDs

Every finding carries a stable rule ID, the one a suppression annotation
names: lower snake case and never renamed, so baselines and suppressions
keep working across releases. `lintlint explain <id>` prints what a rule requires, the star level
it blocks, the `--fix` action that repairs it and how to suppress it.

| Area | Rule IDs |
| --- | --- |
| Repository and hooks | `git`, `pre_commit_config`, `git_hook`, `prek_config`, `prek_runner`, `hook_stage` |
| Tools and files | `required_tools`, `forbidden_tools`, `required_files`, `forbidden_files`, `toml_sections`, `toml_values`, `hygiene` |
| Security & SAST | `bandit_config`, `secret_scanner`, `gitleaks_config`, `secret_hygiene` |
| Supply Chain | `vulnerability_scanner`, `sbom_generation`, `dependabot_config`, `cargo_deny` |
| Governance & Hygiene | `license_compliance`, `readme_structure`, `readme_badge`, `security_policy`, `contributing_guide`, `changelog_format`, `scorecard_ci` |
| Star Gating | `star_gate` |
| Devcontainer | `devcontainer_config` |
| OS Matrix | `ci_os_matrix` |
| Dependencies | `lockfile`, `wildcard_deps`, `advisory`, `workspace_deps`, `jvm_locking` |
| Meson & Ninja | `meson_build`, `meson_wrap`, `ninja` |
| Go | `golangci_config`, `go_workspace` |
| JVM | `jvm_wrapper`, `jvm_locking` |
| Python build & install | `python_build_backend`, `python_install_step` |
| CI | `ci`, `ci_workflow`, `ci_triggers`, `ci_steps`, `ci_branches`, `ci_matrix`, `ci_actions`, `ci_permissions`, `ci_concurrency`, `ci_timeout`, `ci_continue_on_error`, `ci_injection`, `ci_pull_request_target` |
| Cross-checks | `parity`, `toolchain`, `jvm_wrapper` |
| Run metadata | `suppression`, `profile`, `diff`, `discovery` |
