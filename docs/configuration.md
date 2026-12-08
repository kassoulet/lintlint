# Configuration

- [Where the configuration comes from](#where-the-configuration-comes-from)
- [Built-in profiles](#built-in-profiles)
- [Writing a profile](#writing-a-profile)
- [Checks reference](#checks-reference)
- [Star ladders](#star-ladders)
- [Profile detection](#profile-detection)
- [Modernization](#modernization)
- [Inheritance](#inheritance)
- [Remediation](#remediation)
- [Settings](#settings)

## Where the configuration comes from

lintlint uses the first configuration it finds:

1. the file passed with `--config <PATH>`;
2. `.lintlint.toml` in the scanned directory or one of its five nearest
   ancestors;
3. `$XDG_CONFIG_HOME/lintlint/config.toml` (by default
   `~/.config/lintlint/config.toml`);
4. the built-in profiles, defined in
   [`src/assets/default.toml`](../src/assets/default.toml).

A configuration file replaces the built-in profiles rather than adding to
them, so a project configuration usually starts from a copy of the profiles
it needs. A project discovered during a scan that holds its own
`.lintlint.toml` is checked with that file; `--config` and `--profile` turn
this off for the whole scan.

`lintlint profile list` shows the profiles in effect and
`lintlint profile validate` checks a configuration before you rely on it.

## Built-in profiles

| Profile | Summary |
| --- | --- |
| `repo` | A repository root: a license, a README, a `.gitignore`, a CI workflow and, through `markdown`, a Markdown linter and a link checker |
| `markdown` | A Markdown linter (markdownlint, rumdl, PyMarkdown or remark-lint) and a dead link checker (lychee, markdown-link-check, linkinator or mlc), required for Audited; applied through `repo` |
| `oss` | The default star ladder, rating every profile that declares none of its own |
| `sealed` | Supply chain and governance requirements with a stricter, stack-neutral ladder |
| `python-fast` | uv + ruff + ty; the default Python profile |
| `python-classic` | black + pylint, with any package manager's lockfile |
| `python-mypy` | mypy, with any formatter and package manager |
| `python-legacy` | `setup.py`-only projects, pointed at `pyproject.toml` |
| `python-meson` | Python packages whose extensions build with meson-python |
| `node` | JavaScript and TypeScript linted with biome, oxlint or Vite+; the default JavaScript profile |
| `node-classic` | JavaScript and TypeScript linted with eslint + prettier |
| `rust` | Rust crates and workspaces using `cargo fmt` and clippy |
| `go` | Go modules and workspaces using golangci-lint |
| `meson-cpp` | Native C and C++ projects built with Meson and Ninja |
| `meson-rs` | Meson and Cargo hybrid projects |
| `cmake-cpp` | C and C++ projects built and tested with CMake and CTest |
| `jvm` | JVM projects built with Gradle or Maven |
| `kotlin` | Kotlin projects using ktlint |
| `ruby` | Ruby projects using Bundler, rubocop and bundler-audit |
| `shell` | Trees whose stack is their shell scripts, checked with shellcheck |
| `security-base` | gitleaks, without detect-secrets; extended by the Python and Meson profiles |
| `supply-chain` | A lockfile, gitleaks, syft and SHA-pinned actions, for any stack |
| `repo-hygiene` | The license, governance and dependency-update files |
| `generic` | The fallback for repositories no other profile describes |

[Requirements by profile](requirements.md) lists every requirement of every
built-in profile with the star level it belongs to.

The Python and JavaScript profiles come in two flavours. The modern one is
the default, so a project is rated against the toolchain lintlint
recommends; a project that configures the classic tools (black and pylint,
mypy, eslint and prettier) is rated by the classic profile instead, and shown
the way to the modern one.

Profile names use hyphens, and `_` is accepted in their place. Renamed
profiles keep their old names as aliases: `gold-oss` for `sealed`,
`star-ladder` for `oss` and `python-slow` for `python-classic`.

## Writing a profile

A profile has detection rules, checks, and optional tables for CI,
dependencies, TOML content, star levels and fixes:

```toml
[profiles.maturin]
description = "Python extension built in Rust with maturin"
extends = ["security-base"]                      # inherit other profiles' rules
detect_all = ["pyproject.toml", "Cargo.toml"]    # every marker must exist
detect_any = []                                  # at least one must exist
# detect_content = { "build.gradle" = ["org.jetbrains.kotlin.jvm"] }
# detect_priority = 1                            # wins a tie with same-marker profiles
# detect_tools = ["ruff"]                        # only when one of these tools is configured

[profiles.maturin.checks]
require_git = true
require_ci = true
required_tools = ["uv", "ruff", "ty", "cargo clippy", "cargo fmt | rustfmt"]
forbidden_tools = ["black", "pylint", "mypy"]
required_files = ["README.md", "LICENSE", ".gitignore"]
forbidden_files = ["setup.py"]
require_lockfile = true
forbid_wildcard_deps = true
require_sha_pins = true
check_ci_hook_parity = true
check_toolchain_consistency = true

[profiles.maturin.dependencies]
lockfiles = ["uv.lock", "Cargo.lock"]
advisory_tools = ["cargo audit", "cargo deny"]   # each must run in CI or hooks

[profiles.maturin.toml_sections]
"pyproject.toml" = ["tool.ruff", "tool.ty"]
"Cargo.toml" = ["workspace | package"]           # `|` separates alternatives

[profiles.maturin.toml_values]
"pyproject.toml" = { "build-system.build-backend" = "maturin" }

[profiles.maturin.ci]
required_workflow_triggers = ["push", "pull_request"]
required_steps = ["ruff check", "cargo clippy"]
require_permissions = true               # least-privilege `permissions` block
require_timeout_minutes = true           # every job sets a timeout
require_concurrency = true               # superseded runs are cancelled
require_matrix_dimensions = ["os"]       # a job matrix combines these keys
forbid_pull_request_target = true        # never read the PR head there
forbid_untrusted_expressions = true      # event data goes through `env:`
forbid_continue_on_error = true          # failures cannot be ignored
deploy_actions = ["acme/deploy-widget"]  # treated as deployments
deploy_commands = ["just ship"]
```

A tool entry matches as a whole word, case-insensitively, outside comments,
in a scanned manifest, hook configuration or CI file, so `black` does not
match `blacken-docs`. An entry such as `"biome | oxlint"` is met by any of
its tools. `toml_values` is the stricter companion of `toml_sections`: the
key must exist and hold that string.

## Checks reference

Every field of `[profiles.<name>.checks]` is optional; booleans default to
`false` and lists to empty.

| Field | Type | What it enforces |
| --- | --- | --- |
| `require_git` | bool | The project root is a git repository or worktree |
| `require_ci` | bool | A GitHub Actions, GitLab CI or CircleCI configuration exists and parses; workspace members inherit the root's |
| `require_pre_commit_config` | bool | A hook configuration exists (`prek.toml`, `.pre-commit-config.yaml`, `[tool.prek]` or Cargo `metadata.prek`) |
| `require_installed_hooks` | list | Each hook is installed, executable, has a shebang and is not the stock sample |
| `required_hook_stages` | list | Each stage is declared in the hook configuration or installed |
| `require_prek` | bool | prek is the hook runner, and `pre-commit` never runs a prek-only configuration |
| `required_tools` | list | Each tool is configured; a workspace member also counts its root's tools |
| `forbidden_tools` | list | No tool is configured |
| `required_files` | list | Each file exists; `.gitignore` is only required at the repository root |
| `forbidden_files` | list | No file exists, such as `setup.py` |
| `require_lockfile` | bool | The lockfile the manifests imply exists and is not ignored |
| `forbid_wildcard_deps` | bool | Cargo and Python requirements are bounded, not `*`, `>=0.0.0`, lower-bound-only or bare |
| `check_workspace_deps` | bool | Cargo workspace members inherit `[workspace.dependencies]` |
| `check_ci_hook_parity` | bool | The lint, format and type tools run in hooks also run in CI |
| `check_toolchain_consistency` | bool | Language versions pinned in the repository match the ones CI installs |
| `require_sha_pins` | bool | Actions and reusable workflows are pinned to a full commit SHA |
| `require_suppression_reason` | bool | Every `lintlint-ignore` annotation gives a reason |

[Checks](checks.md) describes what each check reads and reports.

## Star ladders

A ladder is a set of `[profiles.<name>.stars.<N>]` tables, one per level. A
project earns N stars when every criterion of levels 1 to N passes. A
profile without a ladder of its own is rated against the built-in `oss`
ladder, so every project gets a rating.

```toml
[profiles.example.stars.1]
require_git = true
required_files = [".gitignore"]

[profiles.example.stars.2]
require_ci = true

[profiles.example.stars.3]
require_sha_pins = true

[profiles.example.stars.4]
required_files = ["SECURITY.md", "CHANGELOG.md"]

[profiles.example.stars.5]
require_openssf_scorecard = true
```

`level = N` on a profile is a shortcut: it adds the built-in ladder's levels
up to N and aims at N.

**Targets.** A ladder aims at its highest level, so the report shows the
distance to the top. `default_star_target = N` lowers the aim without
skipping anything. `star_target = N` sets a hard ceiling instead: the checks
attached to higher levels do not run and the rating stops at N. The
`--target-level` flag does the same for one scan.

**Check levels.** Beyond its ladder criteria, each check is attached to a
level in `[profiles.<name>.check_levels]`, keyed by a check-name prefix
(the longest prefix wins), so its findings block that level:

```toml
[profiles.example.check_levels]
"required tool" = 2
'required tool "gitleaks"' = 3
"ninja" = "none"               # detach a check that does not apply
```

The built-in map lives in the `oss` profile and a profile can override or
clear its entries. A check that no profile attaches to a level fails the
scan with a `check_levels` finding, since it would otherwise neither block a
level nor lower the rating. `lintlint scan --check-levels` prints the
resolved map.

**Skipping rules.** `skip_rules = ["readme_badge", "scorecard_ci"]` turns
rules off for a profile: they do not run, fail, rate or get fixed.
`lintlint explain` lists the rule IDs.

**Security criteria.** Besides the built-in ladder's own items, a ladder can
ask for these OpenSSF-inspired criteria. Their `LL-*` identifiers are for
reference; findings and baselines use the short rule IDs.

| Criterion | Reference | What it checks |
| --- | --- | --- |
| `require_cve_scan` | `LL-CVE-001` | A stack-native advisory scanner runs in CI or hooks: `cargo audit`, `cargo deny`, `pip-audit`, `npm audit`, `govulncheck`, `bundler-audit`... |
| `require_osv_scanner` | `LL-CVE-002` | `osv-scanner` runs in CI or hooks |
| `forbid_ignored_cves_without_reason` | `LL-CVE-003` | Every ignored advisory in `audit.toml`, `deny.toml` or `.pip-audit.toml` has a reason or an expiry |
| `require_openssf_scorecard` | `LL-SSF-001` | `ossf/scorecard-action` runs on pushes to the main branch |
| `require_token_permissions` | `LL-SSF-003` | Every workflow declares a least-privilege `permissions` block |
| `require_pinned_dependencies` | `LL-SSF-004` | Actions are SHA-pinned and CI installs from a frozen lockfile |
| `require_openssf_badge` | `LL-SSF-005` | The README shows an OpenSSF Best Practices or Scorecard badge |
| `require_security_policy` | `LL-SSF-006` | `SECURITY.md` explains how to report a vulnerability privately |

`require_vulnerability_scan`, `require_scorecard_ci` and
`require_ci_permissions` are accepted as older spellings. Branch protection
(`LL-SSF-002`) lives in the repository settings, out of reach of an offline
scan, so it is not checked.

## Profile detection

A project can hold several stacks, so every profile whose markers match is
applied and the report names them all (`Profile: python-fast, node`).
Findings shared by several profiles are listed once with the profiles that
raise them, and a level counts only when every matched profile passes it.

When profiles overlap, lintlint picks in a fixed order:

1. **Specificity.** Each `detect_all` marker weighs two, and each
   `detect_any` marker, `detect_content` rule and `detect_shell_scripts`
   flag weighs one. A profile whose `detect_all` markers are covered by a
   more specific match describes the same stack and is dropped, so
   `pyproject.toml` plus `meson.build` is one `python-meson` project, not
   also a `python-fast` one. Profiles with different markers all apply:
   `pyproject.toml` plus `Cargo.toml` is rated by a Python profile and by
   `rust`, and their ladders combine.
2. **Tool fit.** Between profiles with the same markers, each tool counts
   two when the project holds its settings (a `[tool.ruff]` table, a
   `ruff.toml` or `.eslintrc.json`) and one when it only names it (a
   dependency pin, a hook, a CI step). The profile with the highest score,
   its required tools minus its forbidden ones, wins; a tie goes to the one
   with fewer forbidden tools. A project on black + pylint therefore gets
   `python-classic`, one on ruff + mypy gets `python-mypy` rather than the
   profile that forbids mypy, and one that configures ruff, ty and uv keeps
   `python-fast` even if black formats a vendored tree. Package metadata
   (`keywords`, `description`, `classifiers`), comments and workflow step
   names never count. `lintlint profile why` prints each profile's score.
3. **Priority**, `detect_priority`, which makes `python-fast` and `node` the
   defaults for a project that configures no linter.
4. **Name**, so a scan is deterministic.

Other detection rules:

- `detect_content` matches a marker inside a file: a `build.gradle` naming
  the Kotlin plugin is a Kotlin marker, while the file name alone is a JVM
  one.
- `detect_shell_scripts` requires a script with a `#!` line naming a shell,
  so a CI job running shellcheck does not make a project a shell one. The
  `shell` profile is dropped when another stack profile matches.
- `detect_tools` limits a profile to projects that configure one of the
  tools, in their own files or their repository root's. The corpus
  configuration uses it to rate projects without ruff by `python-classic`.

A profile without detection rules is a fallback. When nothing matches, the
scan uses `settings.default_profile`; the default, `"auto"`, reports the
project as skipped instead. `lintlint profile why <path>` shows the verdict
of every rule for every profile.

## Modernization

A profile can point to a modern counterpart. A project rated by it then also
lists the tools to replace and the findings the modern profile would add,
with the rating it would give:

```toml
[profiles.python-classic.modernize]
to = "python-fast"

[profiles.python-classic.modernize.replace]
black = "ruff format"
pylint = "ruff check"
mypy = "ty"
poetry = "uv"
```

Only the tools the project actually configures are listed, and the section
never changes the rating. The JSON report carries it as `modernize`.

## Inheritance

`extends` merges the rules of other profiles into this one, in order.
Tables merge key by key; for lists, `[profiles.<name>.inheritance]` decides:

```toml
[profiles.maturin.inheritance]
required_tools_mode = "extend"      # append to the inherited list
forbidden_tools_mode = "extend"
required_files_mode = "replace"     # the default: a non-empty list replaces
forbidden_files_mode = "clear"      # drop the inherited entries
```

Inheritance is resolved when the configuration loads, so a cycle or an
unknown parent is an error rather than a silent gap. `lintlint profile
validate` also reports tools both required and forbidden, glob-looking or
redundant markers, unsafe paths and an undefined `default_profile`.

## Remediation

`--fix` only does what a profile allows:

```toml
[profiles.maturin.remediation]
allow_hook_install = true               # write a shim for a missing hook
allow_gitignore_append = true           # append missing ignore entries
gitignore_entries = [".venv/", "target/", "__pycache__/"]
allow_templates = true                  # create missing files

[profiles.maturin.remediation.templates]
"CONTRIBUTING.md" = "# Contributing\n"
```

## Settings

```toml
[settings]
default_profile = "auto"            # or the profile used when nothing matches
ignore_directories = [".git", "node_modules", "target", ".venv"]
exclude = ["tests/fixtures"]        # gitignore patterns pruned from traversal
max_depth = 8                       # 0 scans only the target folder
stale_after_days = 180              # workspace-report staleness threshold

[settings.scoring]                  # workspace-report health score weights
error = 10
warn = 3
info = 1
```
