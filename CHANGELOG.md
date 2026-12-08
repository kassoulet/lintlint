# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

- A new `markdown` profile requires a Markdown linter (markdownlint, its
  Node CLIs, their GitHub action or the Ruby `mdl`, rumdl, PyMarkdown or
  remark-lint) and a dead link checker (lychee or its action,
  markdown-link-check, linkinator or mlc). `repo` extends it, so every
  repository root needs both for Audited (4★). It has no detection rule of its own, so a folder with a
  README does not become a project; force it with `--profile markdown`.
- The Markdown report leaves a blank line under each project heading, so
  it passes Markdown linters.
- lintlint holds itself to the new profile: rumdl lints the documentation
  in the pre-commit hook (and so in CI), and a `Links` workflow runs lychee
  on every push and pull request, and weekly.
- A tool's own settings file configures it whatever the file holds, so a
  `.markdownlint.yaml`, a `rumdl.toml` or a `lychee.toml` counts without
  naming the tool.
- The built-in `python-rs` profile is removed. A project with both
  `pyproject.toml` and `Cargo.toml` is now rated by a Python profile and by
  `rust`, whose ladders combine, so a PyO3 project on black + pylint or on
  mypy gets the classic profile and its path to the modern toolchain
  instead of being held to uv + ruff + ty. The CI steps `python-rs` required
  are no longer required by default. Force the old combination with
  `--profile python-fast,rust`, or define a hybrid profile in
  `.lintlint.toml` (docs/configuration.md has one).
- Profiles that share a marker are ranked by a weighted tool fit: a tool
  whose settings the project holds (`[tool.ruff]`, `ruff.toml`) counts two,
  a tool it only names counts one, and the best score of required minus
  forbidden tools wins. ruff and uv, which pin black for docs or vendored
  code and run mypy-primer in CI, keep `python-fast` instead of falling to
  `python-classic`, and pydantic, which configures uv and ruff and only
  tests its mypy plugin, moves from `python-mypy` to `python-fast`.
  `lintlint profile why` prints each matched profile's tool fit.
- CodeQL scans the Rust sources and the workflows on every push, pull
  request and week.

## [0.3.1] - 2026-12-07

- serde_json is updated to 1.0.157 for RUSTSEC-2026-0649 and
  RUSTSEC-2026-0650.
- `scripts/corpus.sh` lists the ratings relative to the corpus folder on
  Windows too, where the shell and lintlint spell that folder differently.
- The README shows sample reports: a screenshot of the HTML report and the
  Markdown, GitHub and JSON output of the same scan.
- A missing lockfile is its own `lockfile` check, attached to Wired like the
  ladder's lockfile criterion, so the finding is labelled `[2★ Wired]`
  instead of the Hardened level of the rest of the dependency policy.
- The human report and the Markdown pull request comment list findings by
  the star level they block, lowest first and errors first within a level,
  so they read in the order the levels are earned. The machine formats keep
  their order.
- The README is now an introduction: what lintlint does, a sample report,
  installation, the star levels, the profiles and CI use. The reference
  material moved to `docs/`: `usage.md`, `configuration.md`, `checks.md`
  (with the rule ID table), `limitations.md` and `development.md`. Outdated
  statements were corrected on the way: the release tag in the install
  example, the sample output, and a note that called `--fix` unimplemented.
- The corpus gains 17 projects: Flask, httpx, pydantic, tokio, Vite, Hono,
  cobra, fzf, Prometheus, OkHttp, Spring PetClinic, Guava, HarfBuzz,
  libvips, meson-python, RuboCop and Sinatra, so Go, the JVM, Meson and
  Ruby are calibrated on real projects too.
- The rust profiles accept `rustfmt` for `cargo fmt` (tokio runs
  `rustfmt --check`), `golangci/golangci-lint-action` counts as
  golangci-lint, `node` accepts Vite+ (`vite-plus`), which runs oxlint and
  oxfmt, and the MIT-Modern-Variant text (HarfBuzz) is recognised as MIT.
- A Meson project's `.gitignore` needs one build directory among `build`,
  `builddir`, `_build` and `.mesonpy`, not all of them, and
  `subprojects/packagecache` only when it has a `subprojects` directory. A
  meson-python package needs `dist`; the wrong `*.wheel` (wheels are
  `.whl`, written to `dist`) and the setuptools-only `*.egg-info` and
  `.meson-subprojects` entries are dropped.
- JavaScript gets the modern/classic split Python has. `node` asks for
  biome or oxlint and forbids eslint, prettier and tslint, and stays the
  default JavaScript match; the new `node-classic` asks for eslint +
  prettier, is selected for projects that configure them, and shows them the
  way to `node`. `biome.json`, the oxlint and the eslint configuration files
  are scanned for tools, and `scripts/corpus.toml` rates a project with
  neither biome nor oxlint by `node-classic`.
- A `required_tools` entry can list alternatives: `"biome | oxlint"` is met
  by either tool.
- A tool named only in a comment, or in a workflow's job or step `name:`,
  no longer counts as a forbidden tool or towards profile selection:
  biome's justfile comment and its "Run the ESLint migrate codegen" step
  made it an eslint project. A workflow that uses an action running a
  tool configures that tool, so `anchore/sbom-action` counts as syft for
  `required_tools`, as it already did for the SBOM check.
- Human output lists the blockers of the next star level only and counts
  those of the levels beyond it (`Missing for ★★★★ (Audited): 11 more
  criteria`), so a project sees the work to do now; `--verbose` lists them
  all. JSON and HTML reports are unchanged.
- A check two profiles share, such as `license compliance` for a project
  matching a stack profile and `repo`, kept neither its findings' details
  nor both profile names once merged, and a finding it raised no longer
  capped the rating. Its merged outcome now keeps both, so the rating
  reflects it.
- The curl license is recognised, as is the original ISC grant, and a
  `pyproject.toml` or `package.json` license field that names a license
  rather than an SPDX id (`Apache License 2.0`, `MIT License`, `GPLv3`) is
  read as that id, so it matches its license file.
- A finding is labelled with the star level of the check that raised it,
  the level the rating is capped at, before the level of its rule id: a
  missing gitleaks showed `[2★ Wired]` though it blocks Hardened, and a
  missing lockfile showed no level at all.
- A profile can point to a modern counterpart with
  `[profiles.<name>.modernize]` (`to`, plus a `replace` table from tool to
  replacement). A project rated by it also lists the tools to replace, the
  findings the modern profile adds and the rating it would get, in the
  human, JSON (`modernize`) and HTML reports, without changing its rating.
  `python-classic` and `python-mypy` point to `python-fast`, so a project on
  black, pylint, mypy or Poetry sees the way to uv + ruff + ty. A
  `modernize.to` naming no profile, or the profile itself, is a configuration
  error.
- `scripts/corpus-stars.txt` records the rating and profiles of each corpus
  project. `scripts/corpus.sh` writes the ratings of a survey to
  `corpus-stars.txt` next to its report; `--check` compares them with the
  record and exits 1 when a project was re-rated, and `--update` records
  them, so a calibration change shows which real projects it moves.

## [0.3.0] - 2026-12-07

- Each check declares the star level it is attached to in the profile
  config (`[profiles.<name>.check_levels]`, keyed by a check-name prefix);
  the built-in mapping moves from code into the `oss` profile, so a
  finding caps the rating at its declared level. The HTML findings table
  gains a `Star` column naming the level each finding blocks.
- `scripts/corpus.toml` is the configuration corpus surveys run with: the
  built-in one, generated from `src/assets/default.toml` and kept in step by
  a test, except that a Python project that configures no ruff is rated by
  `python-classic` instead of the modern default.
- Python profile selection reads tools from every manifest, hook
  configuration and CI file, not only `pyproject.toml`, so ruff configured
  in `.pre-commit-config.yaml` (as in requests) counts, and a workspace
  member inherits the tools its repository root configures, while only its
  own files can rule a profile out. `python-fast` stays the default Python
  profile, ruff configured or not: lintlint rates projects against the
  modern toolchain.
- A new `detect_tools` detection rule limits a profile to projects that
  configure one of the listed tools. No built-in profile uses it; a
  configuration can, for example to rate projects outside the ruff toolchain
  with `python-classic` in a corpus survey.
- `cargo clippy`, bandit and gitleaks attach to Hardened instead of Wired,
  as required tools, as required CI steps and through their configuration
  checks, so a project reaches Wired with its formatter and linter and
  Hardened once it adds the stricter linter and the scanners. The Python
  profiles no longer list `[tool.bandit]` among their required TOML
  sections: `bandit configuration` checks it, and accepts `.bandit` or
  `bandit.yaml` too. Required CI steps are reported one per step, like
  required tools, as `workflow step "<tool>"`.
- The ladders no longer ask for `timeout-minutes` on every job: on the
  corpus it was the one criterion holding cosign, scorecard and gh-cli at
  Wired, and OpenSSF Scorecard does not check it. `require_job_timeouts`
  stays available to a profile that wants it.
- The ladder is calibrated on a corpus of real projects (`scripts/corpus.sh`,
  now with requests, express, curl, cosign, scorecard and harden-runner): the
  average rating went from 0.3 to 1.4 stars, and no mature project is denied
  Base by a tooling preference any more.
- Required and forbidden tools are attached to Wired instead of Base, as the
  level intents say: Base is a real, licensed project, and Wired is CI
  running the declared toolchain.
- The `oss` ladder no longer requires a hook configuration; CI/hook parity
  still applies when one exists, and `sealed` requires one.
- The `shell` profile applies only when no language profile matches, so the
  release scripts of a Rust or Python project no longer require shellcheck.
- Python profile selection ranks forbidden tools first: a ruff + mypy
  project selects `python-mypy`, not the ruff profile that forbids mypy.
- Package metadata (`keywords`, `description`, `classifiers`, `categories`)
  is no longer read as a tool reference, so ruff's keywords do not make it
  "use" flake8 and pylint.
- A `.gitignore` no longer needs `*.pyc` next to `__pycache__`, nor `.venv`
  unless one exists without its own `.gitignore`.
- A short notice such as ripgrep's `COPYING`, next to recognised license
  texts, is not reported as an unrecognised license.
- Any README (`Readme.md`, `README.rst`, `README`) satisfies `README.md`.
- `pull_request_target` workflows may bind pull request data in `env:`, the
  documented safe pattern, and checking out `github.event.pull_request.head.sha`
  or `github.head_ref` is now reported.
- The SLSA generator's reusable workflows may stay pinned to their release
  tag, which their provenance verification requires, and a Go build counts as
  a frozen install, since `go.sum` verifies it.
- lintlint scores open-source projects, and the default ladder says so: the
  built-in `star-ladder` profile is now `oss`. `star-ladder` stays an alias,
  in `--profile`, `extends` and a user config's `[profiles.star-ladder]`.
- Each level has one intent, and the `oss` ladder, `sealed` and the
  `check_levels` map place every criterion by it: Base is a real, licensed
  project (now with `README.md`); Wired adds the lockfile; Hardened adds
  `forbid_pull_request_target`, `forbid_untrusted_expressions` and frozen
  installs (moved down from Sealed); Audited adds secret scanning (moved down
  from Sealed); Sealed is build provenance, the Scorecard workflow, a
  `SECURITY.md` with a private reporting channel and a reason for every
  ignored advisory. Dependency caching and cancelled superseded runs are
  cost optimisations and left the ladder; a profile can still require them.
- The ladders ask for a declared license with `require_license` instead of
  a bare `LICENSE` in `required_files`, so a multi-licensed project with
  `LICENSE-MIT` and `LICENSE-APACHE` is not reported as missing one.
- `sealed` is stack-neutral: its tiers no longer require uv, ruff and ty or
  forbid black and mypy (nor list `setup.py` as a tool), so any stack can be
  held to it next to its own profile, as in `--profile sealed,rust`.
  `supply-chain` likewise drops `cargo audit`, `cargo deny` and its fixed
  `Cargo.lock`/`uv.lock`/`package-lock.json` list for the lockfile the
  manifests imply.
- `python-slow` is now `python-classic` (black + pylint), with `python-slow`
  as an alias. It and `python-mypy` no longer require uv: any committed
  `uv.lock`, `poetry.lock`, `pdm.lock` or PEP 751 `pylock.toml` satisfies the
  lockfile requirement. Both extend `security-base` like `python-fast`.
  `python-classic` no longer forbids ruff or ty, and `python-mypy` is mypy
  with any formatter.
- Python profile selection weighs forbidden tools: a forbidden tool that
  `pyproject.toml` configures counts against a profile, so a uv + mypy project
  selects `python-mypy` rather than `python-fast`. A new `detect_priority`
  breaks the remaining ties before the name, and `python-fast` sets it, so a
  bare `pyproject.toml` still selects `python-fast`.
- `node` requires the lockfile its package manager writes and rejects
  wildcard versions. A `package.json` with dependencies also accepts
  `bun.lock` and `bun.lockb`.
- `meson-cpp` and `meson-rs` no longer forbid `make` as a tool, so a
  `make docs` step is not a finding; a `Makefile` is still forbidden.
- The advisory scan recognises `pip-audit`, `npm audit`, `govulncheck`,
  `bundler-audit` and `osv-scanner`, so a profile that requires one of them
  also has it run in CI or hooks. Dependabot's `uv`, `npm`, `bun`, `gomod`,
  `bundler`, `gradle` and `maven` ecosystems count as supported.
- A profile can fix its rating target with `star_target = N`: checks attached
  to a higher star level are skipped, so they neither fail the scan nor appear
  in the checks table, and the ladder stops at that level. Unlike
  `default_star_target`, which only sets the aim, this is a hard ceiling.
  `--target-level <LEVEL>` applies the same ceiling to a single scan.
- The report counts checks dropped by a fixed target: the human summary prints
  `Checks skipped: N above the star target`, and JSON and HTML carry
  `checks_skipped`.
- The built-in `python-rs` profile now requires CI to run `uv`, `ruff`, `ty`,
  `cargo clippy`, `cargo fmt` and `bandit`, not merely to configure them.
- `docs/requirements.md` documents every built-in profile's requirements, one
  table per profile, each opened by what the profile is for and the detection
  rules that select it, with the star level, key and what the check reads (the
  files, globs or fields it inspects) plus the profile's declared value; a test
  keeps the page in step with `src/assets/default.toml`.
- Every executed check must be attached to a star level: a check no profile
  maps would neither block a level nor lower the rating, so it now fails the
  scan with a `check_levels` finding. The built-in ladder maps every check it
  runs, including the CI workflow, hook installation and Meson ones.
- A profile's `[profiles.<name>.check_levels]` entry can be `"none"` to clear
  a built-in level, for a check that does not apply to its stack; the cleared
  check then fails the scan with a `check_levels` finding.
- `require_concurrency_cancel` no longer asks deployment workflows to cancel
  in-flight runs: a Pages or release workflow that keeps its `concurrency`
  group and sets `cancel-in-progress: false` queues the next run instead,
  because cancelling a deploy is worse than waiting for it. A deployment
  workflow that does set `cancel-in-progress: true` is warned about, and
  `deploy_actions`/`deploy_commands` in `[profiles.<name>.ci]` add
  stack-specific deploy steps to the exemption.
- The human report closes with the star rating: one project shows its achieved
  tier and target, and a workspace shows the average achieved tier plus each
  project's target in the distribution. The GitHub summary notice carries the
  same closing line.
- Human findings name the star level they block, like `[2★ Wired]`, the way the
  HTML findings table shows it.
- A check is either ok or a finding, and every finding blocks the star level
  it is attached to; a check outside the ladder (a missing `shellcheck`, for
  example) caps the rating as well, so five stars can no longer sit next to a
  failed project. Project statuses are pass, fail or skipped: the `warn` status
  and the per-project warning count are gone.
- Only the repository-level profiles (`repo`, `sealed`, `star-ladder`) rate a
  project. Language profiles check their own rules and no longer repeat the
  repository's files, so `SECURITY.md` is the `repo` profile's finding alone
  and not a `(repo, rust, shell)` one.

### Added

- SARIF results carry `partialFingerprints` (rule, project path, file and
  message, without the line number), so GitHub code-scanning alerts correlate
  across runs and survive a finding moving down a file.
- `--fix --dry-run` prints each planned action with a line diff of the file
  it would write, so remediation can be reviewed before it lands.
- `--format markdown` writes a report meant for a sticky pull-request comment:
  a project table with profile, stars, status and finding count, then each
  failing project's findings with their rule IDs and star levels.
- `skip_rules = ["readme_badge", ...]` lets a profile opt out of specific
  rules by their stable IDs: a skipped rule does not run, so its findings
  neither fail the project nor lower its rating, and it no longer trips the
  `check_levels` guard. `lintlint profile validate` rejects unknown IDs.
- `lintlint profile why <path>` explains profile detection: every profile with
  the verdict of each `detect_all`, `detect_any`, `detect_content` and
  `detect_shell_scripts` rule, and the profiles auto-detection selected.
- `--format sarif` emits SARIF 2.1.0 for GitHub code scanning: one result per
  finding with its rule ID, level and file/line location, plus the rule
  metadata from the registry.
- `lintlint explain <rule>` describes a rule: what it requires, the check
  group and default star level that run it, the `--fix` action that repairs it,
  and the `# lintlint-ignore: <rule> -- <reason>` annotation that suppresses it.
  Without a rule it lists every registered rule with its category and level.
- `--badge` writes a shields.io star rating badge into every rated project's
  README (`README.md`, `README.markdown`, `README.rst`, `README.adoc` or
  `README.asciidoc`): at the top of the page, after the badges already
  there, and in place when a lintlint badge exists. The badge shows the stars
  alone, in a fixed orange.
  `--badge --dry-run` prints the badge markup and writes nothing.
- A `readme_badge` warning reports a README badge whose rating no longer
  matches the project's, or that links a stale repository URL, and caps the
  rating at Audited like any other finding. `--badge` refreshes it, and
  `--fix` plans the same rewrite as a safe `badges` action
  (`--fix-only badges` selects just that).
- The JUnit report carries the closing star rating as a `star rating` test
  case, so CI dashboards show it beside the project suites.
- The HTML report header shows the closing star rating; the multi-project
  summary keeps the average as a tile without repeating the distribution.
- A project at zero stars is listed in the star distribution instead of being
  dropped from it, so the counts always add up to the rated project count.
- `--check-levels` prints the resolved check-to-star-level map, one line per
  check, and exits without scanning.
- The `repo` profile treats a folder with `.git` as the repository root and
  checks its license, `.gitignore`, CI workflow and `README.md`; crates and
  packages inside it keep their own stack profile without the repository-level
  requirements. The built-in star ladder only rates repository roots, and
  `repo` is listed with the other built-in profiles.
- `require_license` declares a license without the full repo-governance
  baseline: each `LICENSE-*` file is recognised, so a repository under
  several licenses (`LICENSE-MIT`, `LICENSE-APACHE`) passes, and SPDX headers
  or a REUSE dep5 file stay required only by `repo-hygiene`/`sealed`.
- The `go` profile detects `go.work` workspaces, compares the versions in
  `go.mod` and `go.work` with `actions/setup-go` and `.go-version`, requires
  a `golangci-lint` configuration, and checks that every `use` directory of
  `go.work` holds a `go.mod`.
- The `toolchain` check compares `actions/setup-go` and `actions/setup-java`
  pins with `go.mod`, `go.work`, `.go-version`, `pom.xml`, Gradle Java
  toolchains, `.java-version` and `.sdkmanrc`.
- A built-in `ruby` profile requires Bundler's `Gemfile.lock` and rubocop, and
  `bundler-audit` counts as a dependency advisory scanner. `.ruby-version` and
  a `Gemfile` `ruby` directive are compared with `ruby/setup-ruby`, and the
  profile enables toolchain consistency.
- The new `jvm_wrapper` check verifies committed Maven and Gradle wrappers:
  the distribution properties must use an https `distributionUrl` and set
  `distributionSha256Sum`, and CI must not run a wrapper that is absent.
  `jvm_locking` requires Gradle `dependencyLocking` and a committed lockfile
  to agree; Maven has no native dependency lockfile.
- Each check's findings are listed inline in the HTML **Checks** panel, so the
  table explains every non-pass row without scrolling to the findings table.
- The HTML **Checks** panel shows the star level each check blocks, in a
  `Star` column like the findings table.
- The HTML report has a filter box that hides projects by status or profile.
- The HTML report opens with a vertical logo at the top of the page, beside
  the app name and version, with the tagline *Linting your linters.*
  The header is a two-column grid, the logo sits in its own top-left cell,
  the type uses a modern system font stack and the tagline is italic.
- A theme button switches the HTML report between light and dark colours
  and remembers the choice, so it follows the OS until it is pressed; an
  `auto` reset button clears the choice and follows the OS again.
- The HTML report embeds subsets of Roboto (regular, semibold and
  ultralight), Apache License 2.0, and a few symbol glyphs from DejaVu Sans
  as base64 WOFF2 data URIs, so it looks the same everywhere without a
  network request.
- A project that matches several profiles lists each finding and star
  blocker once, labelled with every profile that requires it, instead of
  repeating the same requirement for `repo`, `rust` and `shell`. Each
  finding row names the profiles that raised it, and the HTML checks panel
  unions their detail lists.
- The embedded font subset covers Latin-1, Latin Extended-A/B and Latin
  Extended Additional, so accented paths and repository names keep the
  embedded face instead of falling back to an installed one.
- The human output, the JSON findings and the HTML Checks panel name the
  profile that raised a finding, with a shared finding listing every
  profile that asks for it.
- The report's wordmark returns to the left margin as a big vertical logo
  rotated 180 degrees, anchored to the top of the page and drawn at 50%
  opacity. It lives in the page margin rather than in body padding, so the
  left and right margins stay the same width (125px at 1440, 205px at
  1600, 685px at 2560), stays a few pixels clear of the viewport edge,
  and is hidden below 1420px where the margin cannot hold it.
- The wordmark uses Roboto Ultralight at double size, in lowercase, so it
  stays a quiet text rail instead of competing with the title.
- Star blockers name the tier they unlock ("Missing for Hardened tier ★★★")
  instead of a bare star tier.
- `scripts/corpus.sh` clones a corpus of real repositories by stack and
  audits them with `lintlint`, writing `lintlint-report.html` next to the
  clone; a repository already on disk is skipped and `--scan-only` audits
  the tree as it is.
- `scripts/stack.sh` streams one language of `bigcode/the-stack-smol`,
  rebuilds a repository tree per row and audits the trees; the dataset is
  gated, so it reads `HF_TOKEN` and `--from` accepts a JSONL file that was
  downloaded earlier. The rebuilt trees are repositories, so the `repo`
  profile audits their `.gitignore` and CI. The subset samples individual files, so most rebuilt
  trees hold one file and no project marker, and `scripts/corpus.sh` stays
  the project-level corpus.
- Built-in profiles for the stacks the corpus skipped: `go`
  (`golangci-lint` with a `go.sum` lockfile), `cmake-cpp` (CMake and
  CTest), `shell` (shellcheck) and `kotlin` (ktlint).
- `jvm` covers JVM projects built with Gradle or Maven, so a Kotlin
  project that uses the Groovy Gradle DSL is rated as a JVM project; the
  `kotlin` profile stays limited to the Kotlin DSL and Kotlin lint
  configuration, so a plain JVM project is never rated as Kotlin.
- `scripts/stack.sh` reports how many rebuilt trees hold a profile's
  detection marker before the audit, so a single-file sample is obvious
  instead of looking like a broken audit.
- `detect_content` marks a project by a file's content as well as its name:
  a `build.gradle` that names the Kotlin plugin is rated as `kotlin` rather
  than as the `jvm` project its file name suggests, while a plain JVM
  project still never matches.
- `detect_shell_scripts` requires a shell script in the tree, read from its
  `#!` line, so a repository that keeps shell scripts is audited for shell
  hygiene whatever its primary language, and a CI job that runs `shellcheck`
  alone does not make the repository a shell project.
- The HTML report has an expandable **Checks** panel per project listing
  every check that ran and its result, with the passes beside the findings,
  and the JSON report carries the same list under `checks`.

## [0.2.0] - 2026-12-05

### Added

- Multiple-licensed projects are supported: `license_compliance` accepts a
  license file per license (`LICENSE-MIT`, `LICENSE-APACHE`,
  `COPYING.LESSER`), so a project that offers a choice of licenses needs no
  bare `LICENSE`. A name that only starts with a license prefix
  (`LICENSING.md`) is still reported as a missing license.
- The first level requires a declared license (`require_license`), so a
  project that says nothing about its license no longer earns Base. A
  `LICENSE`-style file or a `LICENSES/` directory satisfies it, and a
  multi-licensed project passes with one file per license. The built-in
  ladder, `sealed` and this repository's own `rust` profile ask for it at
  level 1.
- Every license file must hold a recognised license text, so a `LICENSE`
  that only names its license or holds a placeholder is reported instead of
  passing on its file name alone. The known texts are MIT, Apache-2.0, GPL,
  LGPL, AGPL, MPL, EPL, BSD, ISC, Unlicense, CC0, CC-BY, BSL and Zlib; any
  other text is a warning, since a custom or proprietary license can only
  say so through its SPDX header.
- A license declared in `Cargo.toml` (`package.license`, also
  `workspace.package.license`), `pyproject.toml` (`project.license`,
  including a `{ file = "LICENSE" }` table whose id is the text of that
  file, and a PEP 639 `license-files` list whose globs declare every file
  they match) or `package.json` has to match the license files: every declared
  license needs a file, and every shipped file has to be one a manifest
  declares. SPDX expressions such as `MIT OR Apache-2.0` are split, and
  ids are compared by family, so `BSD-3-Clause` matches the BSD text. A
  `license = { file = ... }` that is missing, unreadable or unrecognised
  is reported instead of silently declaring nothing, and a PEP 639
  `license-files` pattern that matches no license file is reported too. A
  list whose patterns all miss is one finding naming the whole list, so a
  copied PEP 639 default list does not repeat itself four times. The `license_mismatch`
  fixture covers both directions of a mismatch end to end.
- `scan`, `baseline` and `workspace-report` accept `--max-depth <LEVEL>`, which
  overrides `settings.max_depth` for one run; `0` scans only the target folder
  instead of descending into nested projects.
- A project that holds several stacks is audited by every profile it
  matches: a Python package that also ships a Node package reports
  `Profile: python-fast, node`. A more specific profile still supersedes
  the one whose markers it covers, so `pyproject.toml` plus `Cargo.toml`
  stays a single `python-rs` project. Their ladders combine into one
  rating: a level counts only when every profile passes it, the blockers
  list each profile's missing criteria and name their profile, and
  `--enforce-stars` reports a single `star_gate`. A profile that passes a
  level another blocks adds a `star_ladder` warning naming both, so a
  stale ladder is easy to spot.
- Security and OpenSSF criteria: `require_cve_scan` (an alias of
  `require_vulnerability_scan`, with `safety check`, `govulncheck`,
  `bun audit` and `osv-scanner` accepted), `require_osv_scanner`,
  `forbid_ignored_cves_without_reason` (an ignore entry in `audit.toml`,
  `deny.toml` or `.pip-audit.toml` needs a `reason` or an `expires` date),
  `require_openssf_badge`, `require_pinned_dependencies` (SHA-pinned actions
  plus frozen installs) and `require_security_policy`. `require_openssf_scorecard`
  and `require_token_permissions` are accepted aliases for the existing
  `require_scorecard_ci` and `require_ci_permissions`. Branch protection is
  documented but not checked, since it is not readable offline.
- `--profile` accepts a comma-separated list, so `--profile python,node`
  forces several stacks instead of one.
- A profile with no `default_star_target` now aims at the highest defined
  level rather than the first, so the report states the distance to the best
  tier while only `--enforce-stars` fails on it.
- HTML ratings use the text star glyphs (`★`/`☆`), so filled and empty stars
  are the same size, and a skipped project shows six empty stars instead of
  no rating cell, keeping the column aligned.
- The maturity ladder has a sixth level, `Enterprise`, for build provenance
  (`require_slsa_provenance`), secret scanning (`require_secret_scanning`) and
  frozen installs (`require_hermetic_builds`).
- Star criteria also cover a clean `.gitignore` (`require_clean_gitignore`),
  a job timeout bound (`require_job_timeouts`, `max_job_timeout_minutes`),
  cancelled superseded runs (`require_concurrency_cancel`), dependency caching
  (`require_ci_caching`), licence audits (`require_license_audit`) and
  vulnerability scanning (`require_vulnerability_scan`).
- `level = N` on a profile adds the built-in ladder's levels up to N and aims
  at N, so one line opts a project into the whole baseline.
- A multi-project HTML report summarises the star ratings with an average tile
  and the count of projects per level, so one screen shows the distribution.

### Changed

- The built-in `repo-hygiene` profile documents the PEP 639
  `license-files` defaults (`LICEN[CS]E*`, `COPYING*`, `NOTICE*`,
  `AUTHORS*`), so a project that copies them knows which to drop.
- The README leads with the introduction and the level table, then install
  and usage, so the five levels are readable before the configuration
  reference. A built-in profile table gives each profile, `sealed`
  included, a one-line summary.
- Human ratings use text-presentation stars (`★★★★☆`), since an emoji
  filled star is wider than an empty one and the row no longer lines up.
- The built-in `oss-enterprise` profile is now `sealed`, so the profile
  name matches the Sealed tier it rates projects against. `gold-oss` stays
  an alias, so `--profile gold-oss` and `extends = ["gold-oss"]` still
  resolve to `sealed`.
- The star ladder has five levels instead of six: the old Hygiene level is
  merged into the second tier, and the rest move down one level.
  `--enforce-stars` accepts 1-5 and the reports show five glyphs.
- The tiers are named after what they ask for: Base, Wired, Hardened,
  Audited and Sealed, so the top level is Sealed.
- Star ratings only count error-severity blockers. A warning, such as a
  missing required file, is still listed for its tier but no longer lowers
  the level or counts toward a failed `--enforce-stars` gate.
- The built-in star ladder requires every CI job to declare a
  `timeout-minutes` value but no longer caps it at 30 minutes;
  `max_job_timeout_minutes` remains an opt-in tier field for projects that
  want a ceiling.
- The built-in star ladder requires an OSV scan and an OpenSSF badge at Sealed: `require_osv_scanner` and `require_openssf_badge` are enabled in the
  embedded `star-ladder`. A README that links either an OpenSSF Best
  Practices badge or the project's Scorecard badge satisfies the badge
  criterion, so a repository that already publishes Scorecard results can
  meet it without a second registration.
- The `advisories` CI job installs osv-scanner 2.7.1 and scans `Cargo.lock`,
  and the README shows the published OpenSSF Scorecard badge, so this
  repository meets both criteria it now asks of others.
- Star glyphs show six levels, so a project at Sealed renders
  `⭐⭐⭐⭐⭐☆`, and they lead each HTML row so every project's rating lines
  up with the status pill below it.
- The caching and frozen-install criteria read the local composite actions a
  workflow calls, not just its own steps.
- `require_job_timeouts`, `require_lockfiles`, `forbid_wildcard_dependencies`
  and `required_oss_files` are accepted as aliases of
  `require_timeout_minutes`, `require_lockfile`, `forbid_wildcard_deps` and
  `required_files`, in `[profiles.<name>.checks]` as well as in the star
  tiers and `[profiles.<name>.ci]`, which also accepts
  `require_ci_permissions` and `require_token_permissions` for
  `require_permissions`.
- The README documents each level with its `LL-*` rule IDs, which stay a
  documentation reference: findings, baselines and suppressions keep the short
  check names. Its star example declares the five-level ladder up to Sealed
  with `default_star_target = 5`.

## [0.1.4] - 2026-12-05

### Added

- The HTML report prints the date it was generated next to the tool version.

### Fixed

- Every project is rated: a profile that declares no star tiers is evaluated
  against the built-in `star-ladder` profile, so the star row, the JSON `stars`
  section and the tier blockers appear instead of being dropped.

### Changed

- `sealed` aims at the first star level by default like the built-in
  ladder, so its human report stays short; set `default_star_target = 5` in a
  project's own config or pass `--enforce-stars 5` to report the full gap to
  Sealed. A profile's default target is never reported below the level a
  project already holds.
- The README documents the five levels of the built-in star ladder and the
  items each level requires.

## [0.1.3] - 2026-12-05

### Fixed

- The release workflow creates the GitHub release from a checkout, so the
  job no longer fails with `fatal: not a git repository` and its archives
  are attached again.

## [0.1.2] - 2026-12-05

### Added

- `scan`, `baseline` and `workspace-report` accept several directories, so
  unrelated repositories can be audited in one report and share one exit
  code.
- The HTML report shows each project's star rating on its collapsed row, not
  only inside the expanded details.

### Changed

- Every TOML document is parsed with `toml::from_str`, which `toml` 1.x
  still accepts for a whole document; `str::parse` there only parses a
  single value, so the readers keep working with 0.8 and 1.x.

## [0.1.1] - 2026-12-05

### Added

- `cargo install lintlint` installs the published crate, and a `release`
  workflow checks that a `v*` tag matches the version in `Cargo.toml`,
  attaches `lintlint-<tag>-<target>.tar.gz` archives with their `.sha256`
  files for x86_64 and aarch64 Linux to the GitHub release, then publishes
  the crate to crates.io.
- The built-in `sealed` profile and the five-tier star ladder, which
  `scan .` evaluates for this repository's own `rust` profile as well.
- `--enforce-stars <LEVEL>` turns the report-only star target into a
  `star_gate` error; without it a dropped tier only lists what blocks it.
- OpenSSF Scorecard, changelog, contribution, code of conduct and
  devcontainer checks, and a `ci_os_matrix` check for one job covering
  Ubuntu, macOS and Windows.
- The `rust` ladder's Hardened tier requires a continuous `cargo audit`
  advisory scan and a `cargo deny` policy, and requires
  `.github/dependabot.yml` so a finding can actually be fixed; CI runs both
  pinned scanners in an `advisories` job.
- `deny.toml` allows only permissive licenses, plus the `MPL-2.0` of the
  unmodified `colored` crate, and rejects a crate resolved at two versions
  except the Windows-only `windows-sys`/`windows-link` split.
- `python-meson`, `meson-cpp` and `meson-rs` profiles for Meson projects,
  with Meson build, wrap and Ninja-in-CI checks.
- Python PEP 517 backend and legacy `setup.py install` checks, plus Bandit,
  gitleaks configuration and secret hygiene checks.
- `workspace-report` for toolchain pins, lockfiles, hook configurations and
  CI action references across a workspace, including stale repositories.
- `scan --html <PATH>` for a self-contained HTML report with a synthesis
  per project.
- `--require-sha-pins` per-scan override, `sha_pin_mode` in the JSON report,
  the `--only` / `--skip` categories and `profile validate` diagnostics.
- Baseline snapshots, inline `# lintlint-ignore` suppressions and
  `--dirty-only` / `--since <REF>` change selection.
- `scripts/bump-action.sh` rewrites an action pin and its release comment
  in one edit, so the SHA and the tag comment cannot drift apart.

### Changed

- Comment lines never satisfy a requirement: CI steps, hook/CI parity,
  Meson Ninja steps, `setup.py install` steps and untrusted-context scans
  ignore commented-out commands.
- The CI pipeline builds and tests on Ubuntu, macOS and Windows instead of
  only checking formatting on the platform matrix.

### Fixed

- The platform matrix installs Go before building gitleaks, so the allowlist
  test no longer skips the scanner on macOS.
- Reported paths drop the Windows `\\?\` verbatim prefix and always use `/`,
  so baseline keys, nested project parents and workflow locations match the
  same tree on every platform.
- The repository's gitleaks configuration uses the `[allowlist]` table the
  scanner reads, so the fixture credentials stay suppressed in CI.
- The `platform` job installs gitleaks, so the allowlist test runs on macOS
  and Windows instead of skipping outside Linux.
- The gitleaks version is pinned once in the workflow-level `env:` block:
  both install steps and `gitleaks/gitleaks-action` read it, so the
  allowlist test and the history scan cannot drift onto two releases.
- A unit test drives the Windows path normalization with Windows paths, so
  it runs on every platform instead of only on the Windows runner.
- A commented-out `# shellcheck disable=SC2086` line no longer counts as a
  configured hook tool during hook/CI parity.
- Repeated findings with the same rule, message and file keep one entry per
  line, so an inline suppression covers only the line it annotates.

[Unreleased]: https://github.com/kassoulet/lintlint/compare/v0.3.1...HEAD
[0.3.1]: https://github.com/kassoulet/lintlint/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/kassoulet/lintlint/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/kassoulet/lintlint/compare/v0.1.4...v0.2.0
[0.1.4]: https://github.com/kassoulet/lintlint/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/kassoulet/lintlint/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/kassoulet/lintlint/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/kassoulet/lintlint/releases/tag/v0.1.1
