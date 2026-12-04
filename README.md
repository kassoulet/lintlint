# lintlint

Fast, local-first workspace auditor for repository hygiene, git hooks, CI workflows
and toolchain choices. `lintlint` walks a directory containing one or many
repositories and validates project metadata against profiles: for example
"every Python project here must use `uv` + `ruff` + `ty`, must not mention
`black`/`mypy`, must have an installed `pre-commit` hook and a CI workflow that
really runs the linters".

`lintlint` never executes project code. It only inspects files (TOML, YAML, JSON,
`.git` metadata and shell scripts).

## Install

```bash
cargo install --path .
```

## Usage

```bash
# Audit the current directory
lintlint scan

# Audit a workspace of repositories with a specific profile
lintlint scan ~/projects --profile python_rs --format json

# Machine readable output for CI
lintlint scan . --format github --fail-on warn

# List the profiles available in the resolved configuration
lintlint profile list
lintlint profile list python_rs
```

| Flag | Description |
| --- | --- |
| `-p, --profile <NAME>` | Force a profile instead of auto-detecting it |
| `-c, --config <PATH>` | Configuration file to use |
| `-f, --format <FORMAT>` | `human` (default), `json`, `junit`, `github` |
| `--fail-on <SEVERITY>` | Exit 1 threshold: `error` (default), `warn`, `info` |
| `-j, --jobs <N>` | Worker threads for project analysis (default: logical CPUs) |
| `-v, --verbose` | Print the resolved config and profile assignments to stderr |

Exit codes: `0` success, `1` threshold exceeded, `2` usage or configuration error.

## Configuration

Resolution order, first match wins:

1. `--config <PATH>`;
2. `.lintlint.toml` in the scanned directory or up to five ancestors;
3. `$XDG_CONFIG_HOME/lintlint/config.toml` (or `~/.config/lintlint/config.toml`);
4. the built-in profiles (`python`, `python_rs`, `rust`, `node`, `generic`), see
   [`src/assets/default.toml`](src/assets/default.toml).

```toml
[settings]
default_profile = "auto"                # or a profile name used when nothing matches
ignore_directories = [".git", "node_modules", "target", ".venv"]
max_depth = 8

[profiles.python_rs]
description = "Modern Python & Rust hybrid project profile"
detect_all = ["pyproject.toml", "Cargo.toml"]   # all must be present
detect_any = []                                  # optional: at least one must be present

[profiles.python_rs.checks]
require_git = true
require_pre_commit_config = true
require_installed_hooks = ["pre-commit"]
require_ci = true
required_tools = ["uv", "ruff", "ty", "cargo clippy", "cargo fmt"]
forbidden_tools = ["black", "pylint", "flake8", "mypy", "autopep8"]
required_files = ["README.md", "LICENSE", ".gitignore"]

[profiles.python_rs.toml_sections]
"pyproject.toml" = ["tool.ruff", "tool.ty"]
"Cargo.toml" = ["workspace | package"]   # `|` separates acceptable alternatives

[profiles.python_rs.ci]
required_workflow_triggers = ["push", "pull_request"]
required_steps = ["ruff check", "cargo clippy"]
```

## What is checked

| Check | Severity | Behaviour |
| --- | --- | --- |
| `require_git` | error | `.git` exists (directory or worktree file) |
| `require_pre_commit_config` | error | `.pre-commit-config.yaml` / `.yml` exists |
| `require_installed_hooks` | error / warn | Hook exists in the git hooks directory (honours worktrees and `core.hooksPath`), is executable, has a shebang and is not the stock sample |
| `require_ci` | error | At least one `.github/workflows/*.yml` exists and parses |
| `required_tools` | error | Token appears in a scanned configuration file |
| `forbidden_tools` | error | Token does not appear in any scanned configuration file |
| `required_files` | warn | File exists relative to the project root |
| `hygiene` | warn / info | `.gitignore` covers `.venv`, `__pycache__`, `*.pyc`, `target`, `node_modules` for the detected stack; reports stray `.DS_Store`, `*.pyc`, `*.orig`, `*.swp` files |
| `toml_sections` | error / warn | Required TOML sections exist; missing config file is a warning |
| `ci.required_workflow_triggers` | warn | Trigger declared in some workflow |
| `ci.required_steps` | error | Step appears in a workflow `run`/`name`/`uses`; a step that only survives in comments is reported as such |
| branch filters | warn | `push`/`pull_request` branch filters match at least one local ref |

Tokens are matched case-insensitively on word boundaries, so `black` does not
match `blacken-docs` and `uv` does not match `uvx`. Scanned files include
`pyproject.toml`, `Cargo.toml`, `.pre-commit-config.yaml`, `ruff.toml`,
`tox.ini`, `Makefile`, every `.github/workflows/*.yml` and a few more.

Profiles are scored by specificity (`detect_all` counts double, `detect_any`
once); the highest scoring match wins and ties are resolved by name. A profile
without detection rules acts as a fallback.

## Output

`human` prints a colourised report (colours are disabled when stdout is not a
terminal or `NO_COLOR` is set):

```
lintlint v0.1.0 - Workspace Audit Report
Target: /home/user/projects (2 projects scanned)

--------------------------------------------------------------------------------
[FAIL] /home/user/projects/web-engine (Profile: python_rs)
  ✗ Forbidden tool detected: "black" (.pre-commit-config.yaml:14)
  ✗ Missing required tool: "ty" not referenced in configuration
  ✗ Git hook missing: .git/hooks/pre-commit is not installed (run `pre-commit install`)

[PASS] /home/user/projects/telemetry-pipeline (Profile: python_rs)
  ✓ All 12 checks passed (pre-commit active, uv/ruff/ty/cargo clippy/cargo fmt enforced)

--------------------------------------------------------------------------------
Summary: 1 Passed | 0 Warning | 1 Failed | 0 Skipped (Elapsed: 14.2ms)
Violations: 3 error(s), 0 warning(s), 0 info
Checks executed: 24
```

* `json` emits a stable document with `tool`, `version`, `config_source`,
  `target`, `elapsed_ms`, `summary` and one entry per project (with `status`,
  `profile`, `checks_run` and `violations` carrying `check`, `severity`,
  `message`, optional `file`/`line`).
* `junit` emits one `<testsuite>` per project; error-severity violations become
  `<failure>` elements, warnings and info become `<system-out>`.
* `github` emits `::error`/`::warning`/`::notice` workflow commands with
  `file`/`line` properties.

## Architecture

```
src/
├── main.rs               CLI dispatch, parallel analysis, exit code
├── cli.rs                clap definitions
├── config.rs             schema, resolution order, embedded defaults
├── scanner.rs            ignore-based traversal + project discovery
├── profile.rs            marker matching and scoring
├── report.rs             result model (serialisable)
├── reporter.rs           human / json / junit / github renderers
└── checks/
    ├── mod.rs            per-project orchestration
    ├── git_hook.rs       .git, hooks dir, worktrees, refs
    ├── token_scanner.rs  word-boundary token search
    ├── ci_auditor.rs     workflow triggers, steps, branch filters
    ├── toml_sections.rs  required sections
    └── hygiene.rs        ignore entries and stray files
```

Traversal uses `ignore` (respecting `.gitignore`, pruning heavy build
directories) and per-project analysis runs on a `rayon` thread pool sized by
`--jobs`.

## Not implemented

`--fix` from the specification is stage 2 and intentionally absent: the tool
reports problems rather than mutating repositories.
