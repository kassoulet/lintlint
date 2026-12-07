[![lintlint star rating](https://img.shields.io/static/v1?label=lintlint&message=%E2%98%85%E2%98%85%E2%98%85%E2%98%85%E2%98%85&color=orange)](https://github.com/kassoulet/lintlint)
[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/kassoulet/lintlint/badge)](https://scorecard.dev/viewer/?uri=github.com/kassoulet/lintlint)

# lintlint

Fast, local-first workspace auditor for repository hygiene, git hooks, CI workflows
and toolchain choices. `lintlint` walks a directory containing one or many
repositories and validates project metadata against profiles: for example
"every Python project here must use `uv` + `ruff` + `ty`, must not mention
`black`/`mypy`, must have an installed `pre-commit` hook and a CI workflow that
really runs the linters".

`lintlint` never executes project code. It only inspects files (TOML, YAML, JSON,
`.git` metadata and shell scripts).

A folder that holds `.git` is a repository root: it owns the repository-level
files (a license, `README.md`, `.gitignore`, the CI workflows) and is checked
against the `repo` profile. Crates and packages inside it are separate projects checked
against their stack profile, so a Rust crate below a repository is audited as
`rust` without duplicating the root's CI requirements. A folder without `.git`
is still a project when a stack marker matches it.

## Levels

lintlint scores open-source projects. Every project earns 0 to 5 stars, and
each level requires everything below it, so a missing 4-star item caps an
otherwise complete project at three stars. The built-in `oss` profile is the
default ladder: it rates every repository root against these levels,
while `sealed` and this repository's own `rust` profile declare stricter tiers that
replace the ladder in the projects they match. A check is either ok or a finding:
any finding blocks the level it is attached to, so a missing required file caps
the rating instead of being tolerated, and the project status is either pass or
fail. The repository profile answers for the shared files (`SECURITY.md`, licence,
`.gitignore`, CI); a language profile only checks its language rules, so it does
not repeat the repository's requirements. Aiming higher is only reporting, and
`--enforce-stars <LEVEL>` is what turns the aim into a failure.

| Level | Tier | Items the level adds |
| --- | --- | --- |
| Level | Tier | Intent | Items the `oss` ladder asks for |
| --- | --- | --- | --- |
| 1 | Base | a real, licensed project | a git repository, a declared license, a `README.md` and a `.gitignore` covering the detected stacks |
| 2 | Wired | CI runs the declared toolchain, installs are locked | a CI workflow, the lockfile the manifests imply, and the formatter and linters the matched profiles require (and none they forbid) |
| 3 | Hardened | CI cannot be hijacked or resolve unpinned code | `cargo clippy`, bandit and gitleaks where a profile requires them, SHA-pinned actions, least-privilege CI `permissions`, no pull request head read under `pull_request_target`, no untrusted expressions in `run:` and frozen installs |
| 4 | Audited | dependencies, secrets and licences are watched, and it shows | the governance documents, a licence audit, vulnerability and OSV scanning, secret scanning, an OpenSSF badge and an OS matrix |
| 5 | Sealed | releases are attested and the posture is reviewed | build-provenance attestation, an OpenSSF Scorecard workflow, a `SECURITY.md` with a private reporting channel and a reason for every ignored advisory |

`sealed` keeps the same intent per level with stricter items, and the
`check_levels` map attaches each profile check to the level of the same
intent, so a level means the same thing whichever ladder rates a project.
Cost optimisations such as dependency caching and cancelled superseded runs
are not part of the ladder, nor is a `timeout-minutes` bound on every job,
which almost no project sets and OpenSSF Scorecard does not ask for; a
profile can still require each of them. A
hook configuration is not required either, since many well-run projects rely
on CI alone: when one exists, CI/hook parity holds it to what CI runs, and
`sealed` requires one at Wired.

The ladder is calibrated on real projects with `scripts/corpus.sh`, which
clones mainstream, template and supply-chain reference repositories and
rates them with `scripts/corpus.toml`: the built-in configuration, generated
from `src/assets/default.toml`, except that a Python project that configures
no ruff is rated by `python-classic`, and a JavaScript project with neither
biome nor oxlint by `node-classic`, since the survey measures the ecosystem
as it is. Refresh it with
`UPDATE_CORPUS_CONFIG=1 cargo test --test scripts corpus_config_is_current`.
`scripts/corpus-stars.txt` records the rating and profiles of each corpus
project: `scripts/corpus.sh --check` fails when a change re-rates one, and
`--update` records the new ratings once the change is intended.

## Install

```bash
# From crates.io
cargo install lintlint

# A prebuilt Linux binary, with the checksum next to it
TAG=v0.1.1 TARGET=x86_64-unknown-linux-gnu
gh release download "$TAG" --pattern "lintlint-$TAG-$TARGET.tar.gz*"
sha256sum -c "lintlint-$TAG-$TARGET.tar.gz.sha256"
tar -xzf "lintlint-$TAG-$TARGET.tar.gz"

# From a checkout, including unreleased changes
cargo install --path .
```

Releases are tagged `v<version>`, and a `v*` tag attaches
`lintlint-<tag>-<target>.tar.gz` archives for `x86_64-unknown-linux-gnu`
and `aarch64-unknown-linux-gnu` to the GitHub release and publishes the
crate to [crates.io](https://crates.io/crates/lintlint).

## Usage

```bash
# Audit the current directory
lintlint scan

# Audit a workspace of repositories with a specific profile
lintlint scan ~/projects --profile python-rs --format json

# Audit several unrelated directories in one report
lintlint scan ~/projects/api ~/projects/web
lintlint baseline ~/projects/api ~/projects/web --output baseline.json
lintlint workspace-report ~/projects/api ~/projects/web --format json

# Machine readable output for CI
lintlint scan . --format github --fail-on warn
lintlint scan . --format sarif > lintlint.sarif   # GitHub code scanning
lintlint scan . --format markdown                # sticky PR comment

# Record current findings so only new violations fail future runs
lintlint baseline . --output .lintlint-baseline.json
lintlint scan . --baseline .lintlint-baseline.json

# Only audit projects that changed
lintlint scan . --dirty-only
lintlint scan . --since HEAD~5 --format json

# Focus on one class of checks
lintlint scan . --only deps,parity
lintlint scan . --skip hygiene --strict

# Explain a rule before suppressing or baselining it
lintlint explain readme_badge
lintlint explain

# Validate profile inheritance and detection rules
lintlint profile validate --config .lintlint.toml

# See why a profile did or did not detect a project
lintlint profile why .

# Preview fixes, then apply only hook and gitignore actions
lintlint scan ~/projects --fix --dry-run
lintlint scan ~/projects --fix --fix-only hooks,gitignore

# Compare toolchains and hook setups across a workspace
lintlint workspace-report ~/projects --format json

# Write a self-contained HTML report with a synthesis per project
lintlint scan . --html report.html

# Add a shields.io star rating badge to each project README
lintlint scan . --badge

# Print the badge markup without touching the READMEs
lintlint scan . --badge --dry-run

# List the profiles available in the resolved configuration
lintlint profile list
lintlint profile list python-rs
```

`scan`, `baseline` and `workspace-report` accept one or more directories.
Several targets are audited in one report: a project found through more than
one of them (a workspace and one of its repositories, say) is reported once,
the configuration is resolved from the first target, and baseline keys stay
relative to the deepest directory containing every target.

To audit one repository inside a monorepo without its neighbours, point at
that repository and pass `--max-depth 0`; `baseline` and `workspace-report`
accept the same flag:

```bash
lintlint scan packages/api --max-depth 0
lintlint baseline packages/api --max-depth 0 --output baseline.json
lintlint workspace-report packages/api --max-depth 0 --format json
```

The target folder is audited as one project even when its root has no project
marker, and the run does not discover the other projects below it. A higher
depth stops after that many levels, so `1` also discovers the target's
immediate child projects. `settings.max_depth = 0` in `.lintlint.toml` has
the same effect; the flag overrides it.

The HTML report shows the date it was generated next to the tool version, and
each project's star rating leading its collapsed row so the ratings line up; the
tooltip names the achieved tier and the target. The header carries the same
closing rating line as the human report, and a report with several projects
adds the average rating as a summary tile. Each project has an
expandable **Checks** panel listing every check that ran, the ones that
passed marked `pass` and the others with their finding count and highest
severity, with each non-pass check's findings listed inline under its row,
so the table explains every row without scrolling to the findings. A filter
box above the projects hides them by status or profile. The header is a
big vertical logo in the left margin at 50% opacity, rotated 180 degrees
and anchored to the top of the page, with the app name, version and the
tagline *Linting your linters.* in italics beside it, the wordmark set in
Roboto Ultralight at double size. Subsets of Roboto (regular, semibold and
ultralight), Apache License 2.0, are embedded as base64 data URIs with a
few symbol glyphs, so the typography is the same on every machine without
fetching anything. The subset carries Latin-1, Latin Extended-A/B
and Latin Extended Additional, so accented paths and repository names keep
the same face. A findings table row also names the profile that raised it
and lists a shared finding once, like the star blockers. A theme button switches light and dark colours
and remembers the choice; `auto` clears it so the report follows
`prefers-color-scheme` again.

| Flag | Description |
| --- | --- |
| `-p, --profile <NAME>` | Force one or more profiles (comma-separated) instead of auto-detecting them |
| `-c, --config <PATH>` | Configuration file to use |
| `-f, --format <FORMAT>` | `human` (default), `json`, `junit`, `github`, `sarif`, `markdown` |
| `--fail-on <SEVERITY>` | Exit 1 threshold: `error` (default), `warn`, `info` |
| `-j, --jobs <N>` | Worker threads for project analysis (default: logical CPUs) |
| `--max-depth <LEVEL>` | Traversal depth below each target for `scan`, `baseline` and `workspace-report`; `0` scans only the target folder (default: `settings.max_depth`, 8) |
| `--baseline <PATH>` | Compare findings with a baseline: known violations are suppressed and resolved ones reported |
| `--since <GIT_REF>` | Only audit projects with changes since a git ref (branch, tag, remote ref, `HEAD~N`/`HEAD^`, short or full SHA); an unresolvable ref exits 2 |
| `--dirty-only` | Only audit projects with uncommitted, staged or untracked changes (`--changed-only` is an alias) |
| `--only <CHECKS>` | Run only these categories: `hooks`, `ci`, `tokens`, `hygiene`, `deps`, `parity` |
| `--skip <CHECKS>` | Skip these categories |
| `--report-stale-suppressions` | Report annotations that match nothing even during `--only`/`--skip` scans |
| `--ci` | Skip machine-local checks, currently installed git hooks, that cannot pass in a CI checkout |
| `--require-sha-pins` | Require actions to use a full commit SHA for this scan, overriding `require_sha_pins = false` in the profile |
| `--enforce-stars <LEVEL>` | Fail unless the project reaches this star level (1-5); without it, stars are reported but do not fail the scan |
| `--target-level <LEVEL>` | Skip every check attached to a star level above this one for this scan and cap the rating there (1-5); the report counts them under `checks_skipped` |
| `--check-levels` | Print the resolved check-to-star-level map and exit |
| `--strict` | Treat warnings as errors |
| `--fix` | Apply the remediation actions the profile opts into (`hooks`, `gitignore`, `templates`) and refresh a stale README badge |
| `--dry-run` | Preview the planned fixes with a line diff of every file they would write (and the `--badge` markup), without writing anything |
| `--fix-only <ACTIONS>` | Only plan these fix actions |
| `--skip-fix <ACTIONS>` | Never plan these fix actions |
| `--html <PATH>` | Write a self-contained HTML report: its generation date, a short synthesis and the star rating per project, with every check and its result, and the findings, in expandable details |
| `--badge` | Add a shields.io star rating badge to each project's README (`README.md`, `README.markdown`, `README.rst`, `README.adoc` or `README.asciidoc`): at the top of the page, after the badges already there; an existing lintlint badge is refreshed in place, and `--dry-run` prints the badge instead of writing it |
| `--json-schema` | Print the versioned JSON report schema and exit |
| `-v, --verbose` | Print the resolved config, profile assignments and change-filter notes to stderr |

`lintlint baseline [PATH] -o, --output <PATH>` writes `.lintlint-baseline.json`
(default) with every current finding.

Exit codes: `0` success, `1` threshold exceeded, `2` usage or configuration error.

## Configuration

Resolution order, first match wins:

1. `--config <PATH>`;
2. `.lintlint.toml` in the scanned directory or up to five ancestors;
3. `$XDG_CONFIG_HOME/lintlint/config.toml` (or `~/.config/lintlint/config.toml`);
4. the built-in profiles (`security-base`, `supply-chain`, `repo-hygiene`,
   `sealed`, `oss`, `repo`, `python-fast`, `python-classic`, `python-mypy`,
   `python-legacy`, `python-rs`, `python-meson`, `meson-cpp`, `meson-rs`,
   `rust`, `node`, `node-classic`, `ruby`, `generic`), see
   [`src/assets/default.toml`](src/assets/default.toml). The Python profiles
   require a `pyproject.toml` and forbid `setup.py`; `python-fast` is the uv +
   ruff + ty variant and the default Python match, ruff configured or not,
   since lintlint rates projects against the modern toolchain;
   `python-classic` is black + pylint and `python-mypy` is mypy with any
   formatter, for projects that configure those tools. Only `python-fast`
   asks for uv: `python-classic` and `python-mypy` accept any package
   manager's lockfile (`uv.lock`, `poetry.lock`, `pdm.lock` or PEP 751
   `pylock.toml`), so a project keeps its tools. `python-legacy` finds `setup.py`-only
   projects and points them at `pyproject.toml`. `python-meson` extends
   `python-fast` for packages whose extensions are built with meson-python.
   `meson-cpp` detects native Meson projects (a `meson.build` plus
   `meson_options.txt`, `meson.options` or a `subprojects` directory), and
   `meson-rs` extends it for Meson + Cargo hybrid projects. `security-base`
   requires `gitleaks` and forbids `detect-secrets`; every Python profile but
   `python-legacy` extends it; `python-fast` and `python-rs` and also require `bandit`, `bandit` configuration and
   a gitleaks configuration; `python-rs` additionally requires CI to run
   `uv`, `ruff`, `ty`, `cargo clippy`, `cargo fmt` and `bandit`, so a tool the
   profile enforces in configuration cannot be missing from the pipeline. The Meson profiles require `gitleaks`, so a
   project cannot silently skip security and secrets scanning. `supply-chain`
   requires a lockfile, gitleaks, syft and full SHA pins for any stack;
   `repo-hygiene` requires the license, README, security policy, contribution,
   changelog and dependency-update files; `sealed` extends both for the
   strictest baseline and declares progressive star tiers that aim at the
   Sealed tier. Neither names a language's tools, so they combine with a
   stack profile: `--profile sealed,rust`. Multi-word profile names use hyphens; `_` is accepted as an
   alias, so `python-mypy` and
   `python_mypy` resolve to the same profile and reports use the hyphenated
   spelling. Renamed profiles keep their former names as aliases:
   `gold-oss` resolves to `sealed`, `star-ladder` to `oss` and `python-slow`
   to `python-classic`, in `--profile` and in `extends`. JavaScript follows
   the same split: `node` asks for biome or oxlint and forbids eslint and
   prettier, and is the default JavaScript match; `node-classic` asks for
   eslint + prettier and is selected for projects that configure them.

### Built-in profiles

| Profile | Summary |
| --- | --- |
| `security-base` | gitleaks only, and forbids `detect-secrets` |
| `supply-chain` | a lockfile, gitleaks, syft and full SHA pins, for any stack |
| `repo-hygiene` | license, README, security policy, contribution, changelog and dependabot files, for a repository root |
| `repo` | a folder with `.git` and its repository-level files: a license, `.gitignore`, a CI workflow and `README.md` |
| `oss` | the default open-source ladder, which rates every profile that declares no tiers of its own; `star-ladder` is an alias |
| `sealed` | supply chain plus repo governance and a stricter, stack-neutral ladder, for the Sealed level; `gold-oss` is an alias |
| `python-fast` | uv + ruff + ty, the default Python match |
| `python-classic` | black + pylint, with any package manager; `python-slow` is an alias |
| `python-mypy` | mypy with any formatter and package manager |
| `python-legacy` | `setup.py`-only projects, pointed at `pyproject.toml` |
| `python-rs` | Python and Rust hybrid projects |
| `python-meson` | Python packages whose extensions are built with meson-python |
| `meson-cpp` | native C/C++ projects using Meson and Ninja |
| `meson-rs` | Meson and Rust workspaces |
| `rust` | Rust crates using `cargo fmt` + `clippy`, with this repository's own tiers |
| `node` | JavaScript and TypeScript packages linted with biome or oxlint, the default JavaScript match, with an npm, pnpm, Yarn or Bun lockfile |
| `node-classic` | JavaScript and TypeScript packages linted with eslint + prettier, shown the way to `node` |
| `ruby` | Ruby projects using Bundler and rubocop, with `bundler-audit` as the advisory scanner |
| `jvm` | JVM projects built with Gradle or Maven |
| `go` | Go modules and workspaces (`go.work`) using `golangci-lint`, with a `go.sum` lockfile |
| `cmake-cpp` | C / C++ projects built and tested with CMake and CTest |
| `shell` | shell scripts checked with `shellcheck`, for a tree whose stack is its shell scripts: helper scripts in a project another profile matches do not select it |
| `kotlin` | Kotlin projects using `ktlint`, detected from the Kotlin DSL, a Kotlin lint config or the Kotlin plugin in `build.gradle` |
| `generic` | fallback for repositories without a specialised profile |

The `go` profile detects `go.mod` or `go.work`, compares the module versions
in both with `actions/setup-go` and `.go-version`, checks the `use`
directories of `go.work`, and requires the project's `golangci-lint`
configuration. The `ruby` profile requires Bundler's `Gemfile.lock` and the
`rubocop` and `bundler-audit` tools, and compares `.ruby-version` and a
`Gemfile` `ruby` directive with `ruby/setup-ruby`.

Profiles can also declare `[profiles.<name>.stars.<N>]` blocks. A project earns
N stars only when every criterion in levels 1 through N passes.
A profile that sets no `default_star_target` aims at the highest level it
defines, so the report states the distance to the best tier. `default_star_target`
overrides that aim, and a default target never sits below the level a project
already holds, so a target of the first level reports `2 of 2` stars for a
project that passes two levels. Aiming high is only reporting: the blockers
stay report-only, and `--enforce-stars <LEVEL>` is what turns the target into a
`star_gate` error. The JSON report carries `stars` with the
achieved level and every blocker, and human output groups the missing items by
the tiers they unlock: it lists the next tier's items, the work to do now, and
counts the items of the tiers beyond it, which `--verbose` lists too. Every finding blocks its level, so a missing required
file stops the ladder there rather than leaving the rating untouched, and
the project status follows: any finding fails it.

A profile can fix the target instead of merely aiming at it with
`star_target = N`. Checks attached to a higher star level are then skipped:
they do not run, fail the project, appear in the checks table or plan a fix,
and the ladder stops at that level. Use it when only the first N tiers are in
scope; `default_star_target` keeps every check running and only changes the
reported aim.

```toml
[profiles.legacy]
star_target = 2                     # skip every check attached to level 3 and up
```

`--target-level <LEVEL>` applies the same ceiling to one scan without editing
the profile. The skipped checks are counted separately: the human summary
prints `Checks skipped: N above the star target`, and JSON and the HTML report
carry `checks_skipped`.

A profile attaches each check to its star level in a
`[profiles.<name>.check_levels]` block, keyed by a check-name prefix:
`"required tool" = 2` attaches a missing tool to Wired, so its finding caps
the rating at that level. A profile can clear a built-in entry with
`"required tool" = "none"`, for a check that does not apply to its stack.
The built-in mapping lives in the `oss` profile, and a stack profile
can add, override or clear its own checks. Every executed check needs a
level: one that no profile maps would neither block a level nor lower the
rating, so the scan fails with a `check_levels` finding instead, including
a check a profile cleared. `--check-levels` prints the resolved map and
exits. The HTML findings and checks tables show the level in a `Star` column,
and human findings name it in brackets, like `[2★ Wired]`.

A profile can opt out of a rule entirely with `skip_rules`, keyed by the
stable rule IDs `lintlint explain` lists:

```toml
[profiles.legacy]
skip_rules = ["readme_badge", "scorecard_ci"]
```

A skipped rule does not run: its findings neither fail the project nor lower
the rating, and its ladder entry is cleared so the scan does not fail with a
`check_levels` finding. `lintlint profile validate` rejects an ID that names
no rule, and `--fix` never plans a skipped rule.

A profile that declares no tiers is rated against the built-in `oss`
profile, so every project carries a rating; a profile that declares its own
`[profiles.<name>.stars.<N>]` blocks replaces that ladder. The ladder aims at
its highest level, so the report shows the gap to Sealed, and a project
that already passes more levels reports the level it holds as its target. What
each level adds is listed under [Levels](#levels).

Caching and frozen installs are read wherever the project runs them: workflow
files, the local composite actions their `uses` reference, and every pipeline
lintlint can read (GitHub, GitLab, CircleCI). A remote action's internals are
out of reach.

Go builds count as frozen: Go verifies every module against `go.sum` and
refuses to update it during a build, so `go build` or `go test` in CI needs
no flag.

The security checks map onto levels 3–5. The built-in `oss` ladder asks for
least-privilege token permissions at Hardened, the stack-native scanner, the
OSV scan and an OpenSSF badge at Audited, and the Scorecard workflow, the
security policy and justified advisory ignores at Sealed; the remaining
criteria are opt-in tier fields. This repository turns them on in its own
`[profiles.rust.stars.4]` and `.stars.5` blocks:

| Criterion | Rule | What it checks |
| --- | --- | --- |
| `require_cve_scan` | `LL-CVE-001` | a stack-native scanner runs in CI or hooks: `cargo audit`, `cargo deny`, `pip-audit`, `safety check`, `npm/pnpm/bun audit`, `govulncheck`, `bundler-audit` |
| `require_osv_scanner` | `LL-CVE-002` | `osv-scanner` covers several ecosystems from the OSV database |
| `forbid_ignored_cves_without_reason` | `LL-CVE-003` | every `ignore` entry in `audit.toml`, `deny.toml` or `.pip-audit.toml` has a `reason` or an `expires` date |
| `require_openssf_scorecard` | `LL-SSF-001` | the `ossf/scorecard-action` workflow runs on main branch pushes |
| `require_token_permissions` | `LL-SSF-003` | every workflow declares a least-privilege `permissions` block instead of inheriting a write token |
| `require_pinned_dependencies` | `LL-SSF-004` | actions are SHA-pinned and CI installs from a frozen lockfile |
| `require_openssf_badge` | `LL-SSF-005` | the README links an OpenSSF Best Practices or Scorecard badge, or `.openssf-bp.json` records the project id |
| `require_security_policy` | `LL-SSF-006` | `SECURITY.md` explains the private reporting channel, with or without being a required file |

`require_cve_scan`, `require_openssf_scorecard` and `require_token_permissions`
are aliases of the older `require_vulnerability_scan`, `require_scorecard_ci` and
`require_ci_permissions` keys, so either spelling is accepted. Branch protection
(`LL-SSF-002`) is not implemented: it lives in GitHub's repository settings,
which an offline scan cannot read, so the report would have to guess.

The `LL-*` identifiers are a documentation reference: findings, baselines and
`lintlint-ignore` annotations keep the short check names, so an existing
baseline still matches. `level = 5` on a profile opts it into the ladder's
levels up to that one, with the level as the target:

```toml
[profiles.strict]
level = 5
extends = ["sealed"]
```

The ladder reports at its first level, so a report states what the next star
needs instead of every gap to the top. Raise the ambition in your own profile
to see the full ladder, which is what this example declares:

```toml
[profiles.example]
default_star_target = 5

[profiles.example.stars.1]
require_git = true
required_files = [".gitignore"]

[profiles.example.stars.2]
require_ci = true

[profiles.example.stars.3]
require_pre_commit_config = true

[profiles.example.stars.4]
required_files = ["LICENSE", "SECURITY.md"]
require_sha_pins = true

[profiles.example.stars.5]
required_files = ["CONTRIBUTING.md", "CODE_OF_CONDUCT.md"]
```

A project can hold several stacks, so auto-detection applies every profile
whose detection markers it meets: a Python package that also ships a Node
package is audited by `python-fast` and `node`, and the report names both
(`Profile: python-fast, node`). A profile whose markers are already covered
by a more specific match describes the same stack, so `pyproject.toml` plus
`Cargo.toml` stays one `python-rs` project rather than `python-rs` and
`rust`. Findings are merged and deduped, the largest check count is kept, and
the ladders are combined: a level counts only when every matched profile
passes it, so the blockers list each profile's missing criteria. Each blocker
names the profile it comes from (`(python-fast) Missing required file:
LICENSE`), and a profile that passes a level another blocks adds a
`star_ladder` finding naming both, so the level is not awarded and a ladder
that drifted out of step is easy to spot. `--profile python,node` forces a
list of profiles instead. Only the repository (and the `sealed` and
`oss` profiles) rate a project; `rust`, `shell` and the other stack
profiles check their own language rules without repeating the repository's
files.

Overlapping matches are resolved in a fixed order. A profile's specificity is
the weight of its rules — each `detect_all` marker counts two, and every
`detect_any` marker, `detect_content` rule and `detect_shell_scripts` flag
counts one — and the highest score is considered first. A candidate whose
`detect_all` markers are all required by a profile already selected is dropped
as the same stack, while a profile that declares only `detect_any` markers
names a different stack and is never dropped that way, which is how `repo`
and `shell` can both apply to the same tree. Two profiles claiming identical
markers are separated first by tool coverage: the one whose `required_tools`
the `pyproject.toml` actually configures wins, so a pyproject running `black`
and `pylint` selects the profile that checks them rather than whichever name
sorts first. The name is the last tie-breaker, so a scan is deterministic.
`lintlint profile why .` prints the verdict and reasons behind every profile.
When no profile matches at all, the scan falls back to
`settings.default_profile`; the default `"auto"` disables that fallback, and
an unmatched project is reported as skipped.

Detection can read a file's content as well as its name: `detect_content`
maps a file to the strings any of which marks it, so a `build.gradle` that
names the Kotlin plugin is a Kotlin marker while the same file name alone is
a JVM one. A directory key such as `.github/workflows` matches when any
file directly inside it contains one of the strings, and a mention in a
comment is not a marker. `detect_shell_scripts` also requires a shell
script in the tree (a `#!` line naming `sh`, `bash`, `dash`, `ksh` or
`zsh`), so a CI job that runs `shellcheck` alone does not make a project
a shell one.

Nested configurations apply per project: a discovered project root that
contains its own `.lintlint.toml` uses that file's profiles, `default_profile`
and settings. The configuration resolved for the scan still drives traversal
(including `settings.exclude`), and an explicit `--config` or `--profile`
disables nested resolution for every project.

```toml
[settings]
default_profile = "auto"                # or a profile name used when nothing matches
ignore_directories = [".git", "node_modules", "target", ".venv"]
exclude = ["tests/fixtures"]           # paths pruned from traversal (gitignore patterns)
max_depth = 8                           # 0 scans only the target folder
stale_after_days = 180                   # workspace-report staleness threshold

[settings.scoring]
error = 10
warn = 3
info = 1

[profiles.base]
required_tools = ["uv"]
forbidden_tools = ["autopep8"]
required_files = ["README.md", ".gitignore"]
forbidden_files = ["setup.py"]

[profiles.security-base]
required_tools = ["gitleaks"]
forbidden_tools = ["detect-secrets"]

[profiles.security-base.remediation]
allow_gitignore_append = true
gitignore_entries = [".gitleaks.toml-baseline", ".trufflehogignore"]

[profiles.supply-chain]
required_tools = ["gitleaks", "syft"]
require_sha_pins = true
require_lockfile = true                   # the lockfile the manifests imply

[profiles.supply-chain.dependencies]
advisory_tools = ["cargo audit"]          # every entry must run in CI or hooks

[profiles.repo-hygiene]
require_license = true                    # LICENSE, one file per license, or LICENSES/
required_files = ["README.md", "CONTRIBUTING.md", "SECURITY.md", "CHANGELOG.md", ".github/dependabot.yml"]

[profiles.gold]
extends = ["supply-chain", "repo-hygiene"]
default_star_target = 1                   # optional: lower the aim below the top

[profiles.gold.stars.4]
required_files = ["LICENSE", "SECURITY.md"]
require_sha_pins = true

[profiles.python-rs]
extends = ["base"]                       # inherit rules from one or more profiles
description = "Modern Python & Rust hybrid project profile"
detect_all = ["pyproject.toml", "Cargo.toml"]   # all must be present
detect_any = []                                  # optional: at least one must be present
# detect_content = { "build.gradle" = ["org.jetbrains.kotlin.jvm"] }  # optional: a marker inside a file
# detect_priority = 1                            # optional: wins a tie with same-marker profiles
# detect_tools = ["ruff"]                        # optional: only when one of these tools is configured

[profiles.python-rs.checks]
require_git = true
require_pre_commit_config = true
require_installed_hooks = ["pre-commit"]
require_ci = true
required_tools = ["uv", "ruff", "ty", "cargo clippy", "cargo fmt"]
forbidden_tools = ["black", "pylint", "flake8", "mypy", "autopep8"]
required_files = ["README.md", "LICENSE", ".gitignore"]
forbidden_files = ["setup.py"]
require_lockfile = true              # lockfiles implied by the manifests must exist
forbid_wildcard_deps = true          # reject `*`, `>=0.0.0` and bare requirements
check_workspace_deps = true          # cargo members must inherit workspace deps
check_ci_hook_parity = true          # hooks and CI must run the same tools
require_sha_pins = true              # actions must use a full 40-char commit SHA
required_hook_stages = ["pre-commit", "pre-push"]
require_suppression_reason = true    # lintlint-ignore annotations need a reason
require_prek = true                  # prek must be the hook runner, not pre-commit
check_toolchain_consistency = true   # pins in the repo must match the versions CI installs

[profiles.python-rs.dependencies]
lockfiles = ["uv.lock", "Cargo.lock"]
advisory_tools = ["cargo audit", "cargo deny"]

[profiles.python-rs.inheritance]
required_tools_mode = "extend"          # append to inherited tools (default: replace)
forbidden_tools_mode = "extend"         # replace keeps a non-empty child list instead
forbidden_files_mode = "extend"         # same merge rules for forbidden_files

[profiles.python-rs.remediation]
allow_hook_install = true               # --fix may write a hook shim
allow_gitignore_append = true           # --fix may append ignore entries
gitignore_entries = [".venv/", "target/", "__pycache__/"]
allow_templates = false                 # opt in before --fix creates files

[profiles.python-rs.remediation.templates]
"README.md" = "# project\n"

[profiles.python-rs.toml_sections]
"pyproject.toml" = ["tool.ruff", "tool.ty"]
"Cargo.toml" = ["workspace | package"]   # `|` separates acceptable alternatives

[profiles.python-rs.toml_values]
"pyproject.toml" = { "build-system.build-backend" = "mesonpy" }  # scalar value, not just presence

[profiles.python-rs.ci]
required_workflow_triggers = ["push", "pull_request"]
required_steps = ["ruff check", "cargo clippy"]
require_permissions = true               # least-privilege `permissions` block
require_timeout_minutes = true           # every job sets a timeout
require_concurrency = true               # superseded runs are cancelled
require_matrix_dimensions = ["os"]       # at least one job combines these matrix keys
deploy_actions = ["acme/deploy-widget"]  # extra actions treated as deployments
deploy_commands = ["just ship"]          # extra commands treated as deployments
forbid_pull_request_target = true        # never read the PR head under pull_request_target
forbid_untrusted_expressions = true      # github.event data must go through env
forbid_continue_on_error = true          # failures cannot be ignored
```

### `checks` reference

Every field under `[profiles.<name>.checks]` is optional; booleans default to
`false` and lists default to empty. `--only`/`--skip` still choose which check
categories run.

| Field | Type | Default | What it enforces |
| --- | --- | --- | --- |
| `require_git` | bool | `false` | The project root has `.git` as a directory or worktree file |
| `require_pre_commit_config` | bool | `false` | A hook configuration exists (`prek.toml`, `.pre-commit-config.yaml`/`.yml`, `[tool.prek]` or Cargo `metadata.prek`) |
| `require_installed_hooks` | list | `[]` | Each named hook is installed in the git hooks directory, executable, has a shebang and is not the stock sample |
| `require_ci` | bool | `false` | A parseable GitHub Actions, GitLab CI or CircleCI configuration exists; workspace members may inherit the workspace or repository root's CI |
| `required_tools` | list | `[]` | Each tool token appears in a scanned configuration file; a member also counts tools referenced at the workspace root |
| `forbidden_tools` | list | `[]` | No tool token appears in any scanned configuration file |
| `required_files` | list | `[]` | Each file exists relative to the project root; `.gitignore` is checked only at the repository root |
| `forbidden_files` | list | `[]` | No listed file exists relative to the project root, such as `setup.py` in the Python profiles |
| `require_lockfile` | bool | `false` | The lockfile implied by the manifests exists and is not gitignored; workspace members use the workspace root's lockfile |
| `check_ci_hook_parity` | bool | `false` | Lint, format and type tools configured in hooks also run in CI |
| `require_sha_pins` | bool | `false` | Actions and reusable workflows use a full 40-character commit SHA rather than a version tag; `--require-sha-pins` turns it on for one scan |
| `forbid_wildcard_deps` | bool | `false` | `Cargo.toml` and `pyproject.toml` requirements are pinned instead of `*`, `>=0.0.0`, lower-bound-only or bare requirements |
| `check_workspace_deps` | bool | `false` | Cargo workspace members inherit `[workspace.dependencies]` instead of pinning conflicting versions |
| `required_hook_stages` | list | `[]` | Each stage is declared in the hook configuration or installed; `pre-commit` counts as declared when `default_install_hook_types` is absent |
| `require_suppression_reason` | bool | `false` | Every `# lintlint-ignore` annotation carries a non-empty `-- <reason>` |
| `require_prek` | bool | `false` | A hook configuration exists and `pre-commit` never runs against a prek-only configuration |
| `check_toolchain_consistency` | bool | `false` | `.python-version`, `rust-toolchain`, `rust-version`, `requires-python`, `engines.node`, `go.mod`/`go.work`, `.go-version`, `pom.xml`, Gradle toolchains, `.java-version`, `.sdkmanrc`, `.ruby-version` and a `Gemfile` `ruby` directive agree with the versions CI installs |

`[profiles.<name>.toml_values]` is the stricter companion of `toml_sections`:
every dotted key must exist **and** hold the expected string, so
`"build-system.build-backend" = "mesonpy"` rejects a legacy setuptools
backend. A value may list alternatives separated by `|`. The `toml_values`
check reports a missing key, a non-string value or a different string.

## What is checked

[docs/requirements.md](docs/requirements.md) lists every requirement of every
built-in profile, one table per profile. Each profile opens with what it is for
and the detection rules that select it, followed by a table of its star level,
configuration key and what the check reads: the files, globs or fields it
inspects, plus the value that profile declares. A test keeps that page in step
with the built-in configuration.

| Check | Severity | Behaviour |
| --- | --- | --- |
| `require_git` | error | `.git` exists (directory or worktree file) |
| `require_pre_commit_config` | error | A hook configuration exists: `prek.toml`, `.pre-commit-config.yaml`/`.yml`, `[tool.prek]` or Cargo `metadata.prek`; a member without its own configuration uses the enclosing repository root's, and a member `prek.toml` overrides it |
| `require_prek` | error | Hook configuration exists and nothing runs `pre-commit` against a prek-only config |
| `require_installed_hooks` | error / warn | Hook exists in the git hooks directory (honours worktrees and `core.hooksPath`), is executable, has a shebang and is not the stock sample |
| `require_ci` | error | At least one GitHub Actions workflow, `.gitlab-ci.yml` or `.circleci/config.yml` exists and parses; workspace members are covered by the workspace or repository root's CI, without checking that a workflow job actually targets the member |
| `required_tools` | error | Token appears in a scanned configuration file; a workspace member also counts tools referenced at the workspace root |
| `forbidden_tools` | error | Token does not appear in any scanned configuration file |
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
| `license_compliance` | error / warn | A `LICENSE`-style file or a `LICENSES/` directory exists, and `.reuse/dep5` or an `SPDX-License-Identifier` header declares REUSE compliance; a multi-licensed project declares one file per license (`LICENSE-MIT`, `LICENSE-APACHE`, `COPYING.LESSER`) instead of a bare `LICENSE`, and every license file holds a recognised license text (MIT, Apache-2.0, GPL, LGPL, AGPL, MPL, EPL, BSD, ISC, Unlicense, CC0, CC-BY, BSL, Zlib), and a license declared in `Cargo.toml`, `pyproject.toml` (including `license = { file = ... }`, whose id is the text of that file, and a PEP 639 `license-files` list whose globs declare every file they match) or `package.json` has a file for each declared license while every shipped file is one the manifest lists; a text the check does not know, a `license = { file = ... }` that is missing, unreadable or unrecognised, a `license-files` pattern that matches no file (a list whose patterns all miss is one finding naming the whole list), or a manifest and files that disagree, is reported as a warning |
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

Tokens are matched case-insensitively on word boundaries, so `black` does not
match `blacken-docs` and `uv` does not match `uvx`. Scanned files include
`pyproject.toml`, `meson.build`, `meson_options.txt`, `meson.options`,
`subprojects/*.wrap`, `.bandit`, `bandit.yaml`, `.gitleaks.toml`,
`gitleaks.toml`, `.trufflehog.yaml`, `Cargo.toml`, `go.mod`, `go.work`,
`.golangci.yml`, `Gemfile`, `.rubocop.yml`, `prek.toml`, `package.json`,
`.pre-commit-config.yaml`, `ruff.toml`, `tox.ini`, `Makefile`, every
`.github/workflows/*.yml` and a few more. Bandit, gitleaks, trufflehog
and detect-secrets are recognized tool tokens; gitleaks hook ids such as
`gitleaks-docker` count whether they run in hooks and CI. `cargo audit`,
`cargo-audit`, `cargo deny`, `cargo-deny`, `uv audit`, `bundler-audit`,
`bundle audit`, `trivy`, `grype`, `syft`, `reuse` and `scorecard` are
recognized supply-chain tokens.
Supply-chain checks also read `deny.toml`/`.cargo/deny.toml`,
`.github/dependabot.yml`, `renovate.json`, `LICENSE`/`LICENSES/`, `README.md`,
`SECURITY.md`, `CONTRIBUTING.md` and `CHANGELOG.md` directly, and star tiers read
`.devcontainer/devcontainer.json` or `.devcontainer.json`. Meson CI steps match `meson setup`,
`meson compile`, `meson test`, `meson install`, `ninja -C` and `samu -C`;
Python install steps match `uv build`, `uv pip install .`, `pip install .`,
`python -m build` and `pipx install .` as whole-word commands. Actions such as
`aquasecurity/trivy-action`, `anchore/scan-action`, `anchore/sbom-action`,
`ossf/scorecard-action` and `fsfe/reuse-action` count as the tool they run.

A project that matches several profiles is audited once: findings and star
blockers from each profile are deduplicated, and a shared requirement shows
the profiles that ask for it (`(repo, rust, shell)`), not one copy each.

Profiles are scored by specificity (`detect_all` counts double, `detect_any`
once); the highest scoring match wins. A profile with `detect_tools` only
matches a project that configures one of those tools, outside comments, in a
manifest, hook configuration or CI file of its own or of its repository root.
No built-in profile uses it, since the modern toolchain is the default, but a
configuration can: `detect_tools = ["ruff"]` on a copy of `python-fast` and
`detect_priority = 1` on `python-classic` rate every project outside the
ruff toolchain with the classic profile, as `scripts/corpus.toml` does.

When marker scores tie, the profile whose tools fit the project best wins:
first the fewest of its `forbidden_tools` the project's own files name, then
the most of its `required_tools` the project or its repository root names,
so a project configuring black + pylint selects `python-classic` and one
configuring ruff + mypy selects `python-mypy` rather than the ruff profile
that forbids mypy. The package metadata (`keywords`, `description`,
`classifiers`) is prose and never counts, here or in the tool checks. Next
the higher `detect_priority` wins (`python-fast` sets 1, so a bare
`pyproject.toml` selects it), and remaining ties are resolved by name. A profile without detection rules acts as
a fallback.

A profile can point to a modern counterpart with `[profiles.<name>.modernize]`.
A project rated by it then also lists the way there: each tool it configures
next to its replacement, and the findings the modern profile raises on top of
the current ones, with the rating it would get. The list does not change the
rating. `python-classic` and `python-mypy` point to `python-fast`:

```toml
[profiles.python-classic.modernize]
to = "python-fast"

[profiles.python-classic.modernize.replace]
black = "ruff format"
pylint = "ruff check"
mypy = "ty"
poetry = "uv"
```

```text
  Modernize to python-fast (it rates the project ★☆☆☆☆ today):
  ↻ black → ruff format
  ↻ pylint → ruff check
  → [2★ Wired] Missing required tool: "ruff" not referenced in configuration
  → Missing lockfile: none of uv.lock exists (listed in the profile); ...
```

The JSON report carries it as `modernize`, and the HTML report under the
findings.

## Baselines, suppressions and change scoping

A baseline freezes the findings a project already has, so a strict profile can
be enabled immediately:

```bash
lintlint baseline . --output .lintlint-baseline.json
lintlint scan . --baseline .lintlint-baseline.json --strict
```

The baseline is a JSON document with a `tool`/`version` header and one entry
per finding (`project` relative to the scan target, `check`, optional `file`,
`message`). Scanning with `--baseline` suppresses matching findings, reports
only the new ones and lists the entries that no longer occur; project statuses
and the summary are recomputed afterwards. Entries match on the rule, file and
a normalized message, so every occurrence of a known finding, or a different
sample file in a stray-file summary, is still the same entry.

Single findings can be suppressed inline, in any scanned configuration file:

```yaml
# lintlint-ignore: forbidden_tools -- legacy plugin, tracked in issue 42
```

Rules are check ids (`forbidden_tools`, `hygiene`, ...) or `*`, comma separated.
A `-- ` reason is required when the profile sets `require_suppression_reason`
and optional otherwise. The annotation applies to the same line or the line
below it. Suppressions only work on findings that
carry a specific line; file-level or file-less summaries (a missing hook,
tool or CI step) belong in a baseline. An annotation that matches no current
finding is reported as a stale `suppression` warning so it can be removed;
this cleanup is skipped for `--only`/`--skip` scans, where a rule may simply
not have run; pass `--report-stale-suppressions` to check them anyway.

For example, a missing required CI step has no line to annotate, so record it
in a baseline instead (the command captures every current finding):

```bash
lintlint baseline . --output .lintlint-baseline.json
lintlint scan . --baseline .lintlint-baseline.json
```

```json
{
  "project": "app",
  "check": "ci_steps",
  "file": ".github/workflows/ci.yml",
  "message": "Missing required CI step: \"ruff check\""
}
```

`--dirty-only` and `--since <REF>` filter projects before analysis. Both read
`.git` metadata directly: the index stat data for the working tree and, for
`--since`, commit/tree/blob objects (loose or packed, including deltas). Staged
work counts, because the index blobs are compared with the `HEAD` tree.
`--since` resolves branches, tags, remote refs such as `origin/main`, `HEAD~N`,
`HEAD^` and short or full commit SHAs (a short prefix must be unique), and exits
2 when no scanned repository knows the ref.

## Rule IDs

`violations[].check` — and the id in `# lintlint-ignore: <id> -- <reason>` — is
a stable rule ID: lowercase snake_case, never renamed, so baselines and inline
suppressions keep working across releases. `lintlint explain <id>` prints what a
rule requires, the check group and star level that run it, the `--fix` action
that repairs it and the annotation that suppresses it; without an ID it lists
every rule.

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

## Profile inheritance, remediation and workspace reports

Profiles compose: `extends = ["base"]` merges the parent's rules, and
`[profiles.x.inheritance]` decides whether inherited lists are replaced or
appended. The default is `replace`: a non-empty child list wins, an empty one
keeps the inherited list. Use `clear` to drop the inherited entries even when
the child list is empty. Inheritance is resolved once at load time, so cycles
and unknown parents are configuration errors instead of silent gaps.

```toml
[profiles.base]
required_tools = ["uv"]
forbidden_tools = ["autopep8"]
required_files = ["README.md"]

[profiles.python-rs]
extends = ["base"]
required_tools = ["ruff", "ty"]

[profiles.python-rs.inheritance]
required_tools_mode = "extend"
forbidden_tools_mode = "extend"
```

`lintlint profile validate` reports conflicting required/forbidden tools,
glob-looking, duplicated or redundant detection markers, unsafe required files,
remediation targets that escape the project root, and a `default_profile` that
names a profile which does not exist.

`lintlint profile why <path>` prints, for every configured profile, whether it
matched and the verdict of each rule (`detect_all`, `detect_any`,
`detect_content`, `detect_shell_scripts`), plus which profiles auto-detection
selected — the quickest way to fix a project that falls back to
`default_profile`.

### Controlled fixes

`--fix` only does what a profile explicitly opts into through
`[profiles.x.remediation]`. Every action carries a risk label (`safe`,
`interactive`, `destructive`) and is printed before it runs; `--dry-run` prints
each action with a line diff of the file it would write, writes nothing, and
`--fix-only` / `--skip-fix` restrict the action set.

- `hooks`: writes a small POSIX shim for a missing hook that calls the
  `hook-impl` entry point of `prek` or `pre-commit`, so a `commit-msg` or
  `pre-push` hook receives its own arguments. lintlint itself never executes a
  project tool.
- `gitignore`: appends the configured entries (or stack defaults derived from
  the manifests) to `.gitignore`, creating it when absent.
- `templates`: creates files from `[profiles.x.remediation.templates]`; existing
  files are never overwritten.
- `manual`: forbidden tools and unpinned dependencies are reported with the
  `destructive` label and never modified, because no migration rule is defined.

After applying the actions, lintlint audits the tree again, so a finding the
fix repaired no longer fails the same run. The applied actions stay in the
report and in `summary.fixes_applied`, and any finding the fix did not address
still decides the exit code.

### Workspace reports

```bash
lintlint workspace-report ~/projects --format json
```

Compares Python/Rust/Node pins, lockfile format versions, CI runtime pins
(setup actions, local reusable workflows, local GitLab includes and container
images), hook configuration files and pinned action references across projects,
reports the outliers, flags stale
repositories (no commit for `stale_after_days`), missing git remotes or
upstream references, and CI that does not run on the default branch. Each
project gets a deterministic score (100 minus the configured severity weights)
and grade; the workspace gets the average.

## Output

`human` prints a colourised report (colours are disabled when stdout is not a
terminal or `NO_COLOR` is set):

```
lintlint v0.1.0 - Workspace Audit Report
Target: /home/user/projects (2 projects scanned)

--------------------------------------------------------------------------------
[FAIL] /home/user/projects/web-engine (Profile: python-rs)
  SHA pins: version tag or commit SHA
  ✗ Forbidden tool detected: "black" (.pre-commit-config.yaml:14)
  ✗ Missing required tool: "ty" not referenced in configuration
  ✗ Git hook missing: .git/hooks/pre-commit is not installed (run `pre-commit install`)

[PASS] /home/user/projects/telemetry-pipeline (Profile: python-rs)
  SHA pins: version tag or commit SHA
  ✓ All 12 checks passed (hooks active, uv/ruff/ty/cargo clippy/cargo fmt enforced)

--------------------------------------------------------------------------------
Summary: 1 Passed | 1 Failed | 0 Skipped (Elapsed: 14.2ms)
Violations: 3 error(s), 0 warning(s), 0 info
Checks executed: 24
```

Repeated findings with the same rule, message, file and severity, such as
forbidden tools, CI action references or untrusted contexts, are shown once in
the human report, with the remaining line numbers appended; JSON still carries
one finding per line so each can be suppressed or baselined separately.

* `json` emits a stable document with `schema_version`, `tool`, `version`,
  `config_source`, `target`, `summary` and one entry per project (with `status`,
  `profile`, `sha_pin_mode` (`tag-or-sha` or `full-sha`), `checks_run`,
  `checks_skipped` (when a star target dropped checks),
  `violations` carrying `check`, `severity`, `message`,
  optional `file`/`line`/`hint`, and `fixes` when a fix pass ran). Wall-clock
  timing is only printed by the human reporter, so repeated JSON runs over an
  unchanged tree are byte-identical. `--json-schema` prints the schema for
  agent tooling.
* `junit` emits one `<testsuite>` per project; error-severity violations become
  `<failure>` elements, warnings and info become `<system-out>`. A closing
  `star rating` suite carries the same rating line as a passing test case, so
  CI dashboards show it beside the project suites.
* `github` emits `::error`/`::warning`/`::notice` workflow commands with
  `file`/`line` properties; its closing summary notice ends with the star
  rating, like the human report.
* `sarif` emits SARIF 2.1.0 for GitHub code scanning and other SARIF viewers:
  one result per finding with its rule ID and level (`error`, `warning`,
  `note`), a file/line location when it has one, and rule metadata (summary,
  category, star level) from the rule registry. Each result carries
  `partialFingerprints` derived from the rule, its project path, file and
  message (not the line number), so code-scanning alerts persist across runs
  and line moves.
* `markdown` emits a pull-request comment: a project table with profile,
  stars, status and finding count, then each failing project's findings as a
  list carrying the rule ID and the blocked star level, and a closing
  summary line.

## Repository hooks and CI

This repository guards its own commit messages and runs the same checks in CI.

### Install the commit-msg hook

```bash
prek install --hook-type pre-commit --hook-type commit-msg   # or: pre-commit install --hook-type pre-commit --hook-type commit-msg
```

The `language: system` hooks run the tools already on `PATH`. Besides
`cargo`, that means `actionlint` and `shellcheck`:

```bash
go install github.com/rhysd/actionlint/cmd/actionlint@v1.7.12
sudo apt-get install shellcheck   # or: brew install shellcheck
```

`.pre-commit-config.yaml` declares six local hooks. `cargo-fmt` runs
`cargo fmt --check` and `cargo-clippy` runs
`cargo clippy --all-targets -- -D warnings` on Rust files at the `pre-commit`
stage, and `no-co-authors` runs `scripts/no-co-authors.sh` on the message file
at the `commit-msg` stage. The clippy hook compiles the crate, so a commit that
touches Rust code waits for an incremental build. `actionlint` checks every
workflow and `shellcheck` checks shell files, both at the `pre-commit` stage;
`actionlint` finds the workflow directory itself, and `shellcheck` gets the
shell files as filenames. `gitleaks` runs
`gitleaks detect --no-git --redact` at the `manual` stage, because the
`gitleaks` binary is not part of the Rust toolchain; it mirrors the
`supply-chain` CI job locally and runs with
`prek run --hook-stage manual gitleaks`.
Any `Co-authored-by:` trailer is rejected, including the spaced `co-authored-by :`
form and indented or lowercase variants, and the hook prints the offending line
number. `Signed-off-by:` and ordinary prose are unaffected. The script is plain
POSIX shell and can be called directly, which is what CI does:

```bash
printf 'subject\n\nCo-Authored-By: A <a@example.com>\n' > /tmp/message
scripts/no-co-authors.sh /tmp/message   # exits 1 and names the line
```

### Bump an action pin

`scripts/bump-action.sh` rewrites a pinned `uses:` line and the release
comment that documents it in one edit, so the SHA and the tag cannot drift
apart:

```bash
scripts/bump-action.sh actions/checkout <full-sha> v7.0.1
```

Without workflow arguments it rewrites every `.github/workflows/*.yml`; passing
workflow paths limits it to those files. A short SHA or a release tag in the
SHA's place is rejected before any file changes, and a workflow that does not
pin the action is reported with exit code 1.

### Keep prek out of the fixtures

prek discovers nested `.pre-commit-config.yaml` files in workspace mode, and
`tests/fixtures/` holds deliberately varied hook configurations (compliant,
legacy, broken) whose hooks must never run here. `.prekignore` excludes that
tree from project discovery. Discovery is cached: after editing `.prekignore`,
run `prek list --refresh` before committing again, or prek keeps scanning the
fixtures.

### CI

`.github/workflows/hooks.yml` runs five jobs on `main` pushes and on pull
requests:

* `prek` runs `prek run --all-files --show-diff-on-failure` through
  `j178/prek-action`, so machine-side hooks cannot be bypassed with
  `--no-verify`, an uninstalled hook or an edit made in the web UI. It installs
  `actionlint` first, because the runner image ships `shellcheck` but not
  `actionlint`, and then runs the `cargo-fmt`, `cargo-clippy`, `actionlint`
  and `shellcheck` hooks over every tracked file.
* That job also applies `scripts/no-co-authors.sh` to the commit messages
  introduced by the run: `origin/<base_ref>..HEAD` for pull requests,
  `before..sha` for pushes, and the whole history when a force push leaves the
  previous tip unavailable. GitHub never runs a `commit-msg` hook for pushed
  commits, so this step is what enforces the rule on the server.
* `cargo` installs `gitleaks`, because the allowlist test runs the real
  scanner rather than skipping it, then runs `cargo test` and
  `cargo run -- scan . --fail-on warn`: the repository audits itself with its
  own `.lintlint.toml`, which excludes the fixture trees. Formatting and lints
  are not repeated here: the `prek` job already runs them from the
  repository's own hook definitions. `GITLEAKS_VERSION` lives once in the
  workflow-level `env:` block, and both install steps read it, so the
  allowlist test never builds a release the history scan does not use.
* `advisories` installs `cargo-audit` and `cargo-deny` at pinned releases,
  then runs `cargo audit` and `cargo deny check licenses bans`: the
  continuous advisory scan and the dependency policy the star ladder's
  Hardened tier requires. `deny.toml` allows only permissive licenses, plus
  `MPL-2.0` for the unmodified `colored` crate, and rejects a crate
  resolved at two versions except the Windows-only `windows-sys` and
  `windows-link` split that `clap` and `ignore` pin at different majors.
  `.github/dependabot.yml` is the other half: it moves the crate and action
  dependencies off a vulnerable release, which the scan alone cannot do.
  The job also builds `osv-scanner` 2.7.1 from source and scans `Cargo.lock`,
  so the Sealed level's OSV criterion is covered by the same run. Only the
  shipped lockfile is scanned: the lockfiles under `tests/fixtures` are
  deliberately varied inputs for the fixture tests, so a vulnerable pin there
  would describe test data rather than a dependency this repository releases.
* `.lintlint.toml` also declares its own star ladder for its `rust`
  profile, so the self-scan rates the repository itself (`★★★★★`,
  `Sealed`). Stars never decide the exit code: a dropped tier lists the
  criteria that block it and the scan still passes unless `--enforce-stars`
  asks for that tier explicitly.   The ladder requires `SECURITY.md`,
  `CHANGELOG.md`, `CONTRIBUTING.md` and `CODE_OF_CONDUCT.md`, a
  `.devcontainer/devcontainer.json`, a multi-OS CI matrix, a `cargo audit`
  advisory scan, an `osv-scanner` step, a `cargo deny` license and duplicate
  policy, a `.github/dependabot.yml`, `gitleaks` and `syft` references, the
  Scorecard workflow and the badge the README shows; the repository ships all
  of them.
* `platform` builds and tests on Ubuntu, macOS and Windows with `cargo test`,
  which is the multi-OS dimension the star ladder reads. `fail-fast: false`
  keeps one platform's failure from hiding the others, and the job restores
  the same cargo cache as the Linux build. Compiling and testing natively
  catches code that only builds on Unix, where file permissions, path
  separators and git hook discovery differ. It installs `gitleaks` as well,
  so the allowlist test runs on every runner instead of skipping outside
  Linux; `GITLEAKS` names the installed binary. The Linux `cargo` job still
  owns the self-scan.
* `supply-chain` scans the pushed history for secrets with
  `gitleaks/gitleaks-action` and writes an SPDX SBOM with
  `anchore/sbom-action`, which runs `syft`. Both actions are pinned to a full
  commit SHA, and the secret scan downloads the pinned `GITLEAKS_VERSION`
  instead of the release the action bundles.

`.github/workflows/scorecard.yml` runs `ossf/scorecard-action` on `main`
pushes and weekly, then uploads the SARIF results; it is the workflow the
star ladder's `scorecard_ci` criterion reads.

`.github/workflows/release.yml` runs on a `v*` tag only. It checks that
the tag names the version in `Cargo.toml`, builds `lintlint` for
`x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` on native
runners, and attaches each archive with its `.sha256` file to the GitHub
release. The same run then publishes the crate with `cargo publish
--locked` and the repository's `CARGO_REGISTRY_TOKEN` secret, so a tag is
what puts a version on crates.io and `cargo install lintlint` picks it up.

Local equivalent of the CI checks:

```bash
prek run --all-files                  # fmt, clippy, actionlint, shellcheck
prek run --hook-stage manual gitleaks # the secret scan the CI job runs
cargo test                            # Ubuntu, macOS and Windows in CI
cargo run -- scan . --fail-on warn    # the repository audits itself
```

## Security

`.gitleaks.toml` keeps the default gitleaks rules, adds two rules for the
artifacts this project produces (a committed gitleaks baseline and a
hardcoded token assignment) and allowlists `tests/fixtures/`, whose `.env`,
private key and baseline are deliberately fake. gitleaks reads that file
automatically, so the local hook and CI scan with the same rules.
`tests/fixtures/gitleaks_allowlist/` holds the same fake credential twice,
once at its root and once under `tests/fixtures/`; with gitleaks installed,
`cargo test` proves the allowlist suppresses the second copy while the root
copy is still reported. The `cargo` and `platform` jobs install gitleaks, so
that proof runs on every CI platform instead of being skipped.

The `supply-chain` job runs `gitleaks/gitleaks-action` over the pushed
history and writes an SPDX SBOM with `anchore/sbom-action` (`syft`).
`GITLEAKS_VERSION` is declared once in `.github/workflows/hooks.yml` and
read by both install steps and the action, so `cargo test`, the platform
matrix and the history scan all scan with the same release.
`GITLEAKS_LICENSE` is only needed for organization-owned repositories; a
repository owned by a user runs the action without one.
`prek run --hook-stage manual gitleaks` runs the same secret scan locally:
it is a manual hook because the `gitleaks` binary is not part of the Rust
toolchain, so a commit does not depend on it.

`.github/workflows/scorecard.yml` runs OpenSSF Scorecard on `main` pushes and
weekly, publishes the results and uploads the SARIF file to code scanning.
`publish_results: true` needs `id-token: write`, which the job grants, and
the repository setting that allows published results. The README shows the
published Scorecard badge, which is the OpenSSF badge the Sealed level asks
for; a Best Practices badge installed at
`bestpractices.coreinfrastructure.org` also satisfies it.

The `advisories` job installs `osv-scanner` 2.7.1 and scans `Cargo.lock`, so
the OSV database covers the crate graph alongside `cargo audit` and
`cargo deny`.

## Architecture

```
src/
├── main.rs               CLI dispatch, parallel analysis, exit code
├── cli.rs                clap definitions
├── config.rs             schema, resolution order, embedded defaults
├── scanner.rs            ignore-based traversal, nested roots, project discovery
├── profile.rs            marker matching and scoring
├── baseline.rs           baseline snapshots and inline suppressions
├── diff.rs               --dirty-only / --since change selection (.git reading)
├── report.rs             result model (serialisable)
├── badge.rs              shields.io star badge writer (--badge)
├── rules.rs              rule registry behind `lintlint explain`
├── reporter.rs           human / json / junit / github / sarif / markdown renderers
├── fix.rs                remediation planner and applier (--fix / --dry-run)
├── workspace.rs          drift, staleness signals and health scores
└── checks/
    ├── mod.rs            per-project orchestration and check filters
    ├── git_hook.rs       .git, hooks dir, worktrees, refs
    ├── token_scanner.rs  word-boundary token search
    ├── ci_auditor.rs     GitHub/GitLab/CircleCI sources, steps, policy, triggers
    ├── deps.rs           lockfiles, version constraints, workspace inheritance
    ├── parity.rs         hook/CI drift, action pinning, hook stages
    ├── prek.rs           prek/pre-commit configuration and runner checks
    ├── toml_sections.rs  required sections
    ├── toml_values.rs    required scalar values
    ├── meson.rs          meson.build validation, wraps, Ninja in CI
    ├── python_build.rs   PEP 517 backend and legacy setup.py installs
    ├── security.rs       Bandit, gitleaks and secret hygiene
    ├── supply_chain.rs   advisory scans, SBOMs, updates and cargo deny
    ├── governance.rs     licensing, docs and OpenSSF Scorecard
    ├── toolchain.rs      toolchain pins versus CI setup versions
    ├── stars.rs          progressive star tiers and devcontainers
    └── hygiene.rs        ignore entries and stray files
```

Traversal uses `ignore` (respecting `.gitignore`, pruning heavy build
directories) and never stops at a repository root: sub-projects inside a
monorepo are discovered too, and their report records the enclosing project
(`parent`). Per-project analysis runs on a `rayon` thread pool sized by
`--jobs`.

## Limitations

* Meson support is static: `meson.build` is checked for balanced strings and
  delimiters and for `project()` on line 1, not parsed as the full Meson DSL.
  Wrap validation reads local `subprojects/*.wrap` files only; remote
  `project`/`remote` wraps are not fetched, and `revision` pinning checks for a
  non-empty value rather than proving it is an immutable commit SHA.
* `python_build_backend` audits only a `pyproject.toml` that declares
  `[build-system]`, that sits next to a legacy `setup.py`, or that belongs to
  a Meson project; a plain pyproject-only repository without packaging is not
  asked for a build backend. The built-in Python and Meson profiles require
  `bandit` and `gitleaks` in hooks and CI, but lintlint only checks that the
  configuration references them; it never runs either scanner.
* `secret_hygiene` walks nested directories, honouring each `.gitignore`.
  A staged sensitive file is read from the git index even when ignored, but a
  v4 index (path compression) or an unreadable index cannot be inspected,
  so stage detection is best-effort for those repositories.
* `gitleaks_config` recognises globally disabled rules (`extend.useDefault = false`
  with no `[[rules]]`, or a wildcard allowlist path) and validates that each
  custom rule has a unique id, a description and a regex or path. It does not
  compile those regexes or run gitleaks. `secret_scanner` only matches hook
  and CI text for `gitleaks` or `trufflehog`; it never executes a scan.
* `bandit_config` accepts a `[tool.bandit]` table with any recognised
  threshold key, or a non-empty `.bandit`/`bandit.yaml` file, without
  validating the YAML body or every Bandit option.
* `vulnerability_scanner`, `sbom_generation` and `scorecard_ci` inspect CI
  and hook text statically: they do not run the scanners, verify the action
  version, or restrict SBOM generation to release workflows. `scorecard_ci`
  checks that the action appears on a push-to-main workflow, not that the job
  succeeds.
* `license_compliance` checks that a license is declared (a `LICENSE`-style
  file, one per license for a multi-licensed project, or a `LICENSES/`
  directory), that each file holds a recognised license text, that the
  manifests declare the same licenses as the files, and that REUSE or an SPDX
  header is declared somewhere; it does not inspect every source file. A text
  it does not know, such as a custom or proprietary license, is reported as a
  warning, since only the SPDX header can identify those. Manifest
  declarations are compared by license family, so `BSD-3-Clause` matches the
  BSD text and `GPL-2.0-only` matches `GPL-2.0`. A `pyproject.toml`
  `license = { file = ... }` is resolved from that file's text, and a
  missing, unreadable or unrecognised target is reported. A PEP 639
  `license-files` list is matched with the same gitignore-style globs as
  `settings.exclude`, and only the license files the scan already knows are
  considered, so a pattern naming `legal/NOTICE` declares nothing and is
  reported as matching no file; when every pattern misses, the report names
  the list once instead of repeating the finding per pattern. The PEP 639
  defaults (`LICEN[CS]E*`, `COPYING*`, `NOTICE*`, `AUTHORS*`) therefore
  need dropping to the files a project actually ships.
  `readme_structure` checks headings only, not their content.
*   `cargo_deny` checks that the license, duplicate-crate and advisory policy
  sections exist; it does not evaluate cargo-deny's full configuration model.
  `dependabot_config` requires one supported Dependabot ecosystem, not every
  manifest, and accepts a Renovate configuration by presence.
* Star tiers are evaluated even when `--only`/`--skip` filters the ordinary
  checks, because a rating is a property of the whole project. Star blockers
  are reported in the `stars` section rather than as baselined violations; only
  an explicitly enforced `star_gate` finding can be suppressed, and
  `--enforce-stars` is clamped to the highest tier in use, so a profile without
  tiers of its own is clamped to the built-in ladder's five levels.
* `devcontainer_config` accepts JSONC line comments, not block comments.
  `ci_os_matrix` requires one job whose matrix lists Ubuntu, macOS and Windows
  values; separate single-OS jobs do not count as a multi-OS matrix.

* `--fix` from the specification is stage 2 and intentionally absent: the tool
  reports problems rather than mutating repositories.
* `--dirty-only` compares the index stat data (modification time and size) and
  the index blobs with the `HEAD` tree, so staged work counts; a content change
  that keeps both identical is not detected.
* `--since` decodes loose and packed git objects itself, without running `git`
  and without executing project code. Repositories with a v4 index, partial
  clones or object alternates cannot be filtered: those projects are kept and a
  note is printed with `--verbose`. A ref that no repository can resolve at all
  is a usage error (exit 2), and a ref that resolves but cannot be walked back
  that far (`HEAD~5` in a two-commit repository) keeps the project. Files
  rewritten by a CRLF or LFS filter, and symbolic links (git stores the target
  path, not the file), always compare as changed: such a project is kept, never
  dropped.
* A sub-project of a monorepo inherits the enclosing repository root and its
  workspace lockfile (`Cargo.lock`, `uv.lock`), so a member crate is not asked
  to run `git init` or to commit a second lockfile. CI and hook configuration
  are read from the sub-project when present and otherwise from the enclosing
  repository root; a member `prek.toml` overrides the root configuration. A
  member also accepts the workspace root's `.gitignore`, and only a repository
  root is asked to have one.
* Inherited CI satisfies `require_ci` even when no job in the root workflow
  targets that member (`defaults.run.working-directory`, `paths:` filters,
  `cd`, `-p`/`--package`). A passing member says `CI inherited from <root>` so
  the credit is visible, but you should still verify that the workflow covers
  it; the alternative was a false "missing CI" on every monorepo sub-project.
* `require_installed_hooks` is machine-local and cannot pass in a CI checkout,
  where hooks are not installed. Pass `--ci` to skip that check, use a profile
  without it, or install the hooks before scanning.
* `--since` seeks to individual objects inside pack files instead of loading
  the packs whole, and its decoded-object cache is bounded to 16 MiB. Pack
  indexes are still read for lookups, so metadata memory grows with the number
  of objects; a large monorepo pays the pack-reading cost once per repository,
  not once per sub-project.
* The CI commit-message guard only inspects the commits introduced by each run;
  messages already merged are not rewritten, and purging them from history is a
  manual `filter-branch`/`filter-repo` step.
* Inline suppressions apply to findings that carry a file and line. File-level
  or file-less findings (a missing hook, tool or CI step) are handled with a
  baseline; annotations that match no finding are reported as stale.
* Comment lines never count as commands: required steps, hook/CI parity,
  advisory scans, Meson build steps and legacy `setup.py` install steps skip
  lines starting with `#`, `//`, `<!--` or `/*`. A `# shellcheck disable=SC2086`
  note inside a `run` block is therefore not a shellcheck step, and a
  commented-out `python setup.py install` is not a finding.
* Hook/CI parity compares a fixed list of common lint, format and type tools,
  not arbitrary commands.
* Toolchain consistency compares concrete versions only: `stable`, `nightly`
  and `${{ ... }}` expressions are skipped, and Node requirements use the
  lowest version of an `engines.node` range.
* CI security checks are static and workflow-level: `permissions` is read at
  workflow level, and `pull_request_target` is reported when a step or script
  reads `github.event.pull_request.head`.
* CI support covers GitHub Actions workflows, GitLab job
  `script`/`before_script`/`after_script` commands and CircleCI `run` steps for
  CI presence, required steps, hook/CI parity and prek runner detection.
  Triggers, actions, runner labels and the security checks are GitHub-only, and
  CircleCI orbs are not resolved.
* Maven and Gradle plugins (`spotless`, `checkstyle`, `detekt`, ...) count as
  CI tooling only when a CI command actually invokes `mvn`/`./mvnw` or
  `gradle`/`./gradlew`; `pom.xml` and the Gradle build files are otherwise read
  as configuration for token and advisory checks.
* prek configuration validation covers the TOML formats (`prek.toml`,
  `[tool.prek]`, Cargo `metadata.prek`); `.pre-commit-config.yaml` is read for
  parity and stages but not schema-validated.
* `--fix` never deletes or rewrites findings: forbidden tools and unpinned
  dependencies are reported as `destructive` manual actions. Hook shims delegate
  to `prek`, or to `pre-commit` only for a YAML configuration, since pre-commit
  cannot read `prek.toml`; the manager must be on PATH at commit time. A failed
  write is reported and exits 1, and `--fix` refuses to write through a symlink
  at the target or in any parent directory under the project root.
* `workspace-report` takes the default branch from `refs/remotes/origin/HEAD`,
  then `init.defaultBranch`, then `main`/`master` when they exist, and only then
  the checked-out branch.
* `dtolnay/rust-toolchain@stable` and its channel/version refs are deliberately
  accepted as pins: the ref selects the toolchain, not the action code. That
  action can still change under the workflow, so treat it as a documented
  exception; enabling `require_sha_pins` removes it.
* Workspace drift compares Python/Rust/Node pins, lockfile format versions
  (`package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `uv.lock`, `poetry.lock`,
  `Cargo.lock`), CI runtime pins (setup actions, local reusable workflows, local
  GitLab includes and GitLab/CircleCI container images), hook configuration
  files and `uses:` action refs; remote includes and workflows in other
  repositories are not fetched, and other tool versions are not compared.
  Health scores start at 100 and subtract the configured severity weights, so
  they are stable for identical trees.
