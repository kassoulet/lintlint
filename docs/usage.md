# Usage

- [Commands](#commands)
- [Scanning](#scanning)
- [Scan options](#scan-options)
- [Star ratings](#star-ratings)
- [Fixes and badges](#fixes-and-badges)
- [Baselines and suppressions](#baselines-and-suppressions)
- [Change-scoped scans](#change-scoped-scans)
- [Output formats](#output-formats)
- [Workspace reports](#workspace-reports)

## Commands

| Command | Purpose |
| --- | --- |
| `lintlint scan [PATH]...` | Audit and rate one or more directories |
| `lintlint baseline [PATH]... --output <FILE>` | Record the current findings, so later scans fail only on new ones |
| `lintlint explain [RULE]` | Describe a rule, its star level, its fix and its suppression; without an argument, list every rule |
| `lintlint profile list [NAME]` | List the profiles of the resolved configuration, or show one |
| `lintlint profile validate` | Check a configuration for impossible rules and unreachable profiles |
| `lintlint profile why [PATH]` | Explain, profile by profile, why a project was or was not matched |
| `lintlint workspace-report [PATH]...` | Compare toolchains, CI and hook setups across projects |

Every command exits with `0` on success, `1` when the findings reach the
`--fail-on` threshold and `2` on a usage or configuration error.

## Scanning

```bash
lintlint scan                                   # the current directory
lintlint scan ~/src                             # every project below a folder
lintlint scan ~/src/api ~/src/web               # several folders, one report
lintlint scan packages/api --max-depth 0        # one monorepo package alone
lintlint scan ~/src --profile python-rs         # force a profile
```

A scan walks each target, discovers the projects below it and rates each
one. A folder holding `.git` is a repository root: it owns the
repository-level files (license, README, `.gitignore`, CI workflows) and is
checked against the `repo` profile. Packages inside it are separate projects,
checked against their stack profiles only, so a crate in a workspace is not
asked to repeat the root's CI. A folder without `.git` is still a project
when a profile's markers match it.

When a scan has several targets, a project reached through more than one of
them is reported once, the configuration is resolved from the first target,
and baseline keys are relative to the deepest directory containing every
target.

`--max-depth 0` audits the target folder alone, as a single project even
without a project marker, and skips the projects below it. A higher depth
stops after that many levels. `settings.max_depth` sets the default (8), and
`baseline` and `workspace-report` accept the same flag.

## Scan options

| Flag | Description |
| --- | --- |
| `-p, --profile <NAMES>` | Use these profiles (comma-separated) instead of detecting them |
| `-c, --config <PATH>` | Use this configuration file |
| `-f, --format <FORMAT>` | `human` (default), `json`, `junit`, `github`, `sarif` or `markdown` |
| `--fail-on <SEVERITY>` | Lowest severity that exits with `1`: `error` (default), `warn` or `info` |
| `--strict` | Treat warnings as errors |
| `-j, --jobs <N>` | Worker threads (default: logical CPUs) |
| `--max-depth <LEVEL>` | Traversal depth below each target; `0` scans only the target |
| `--only <CHECKS>`, `--skip <CHECKS>` | Run or skip check categories: `hooks`, `ci`, `tokens`, `hygiene`, `deps`, `parity` |
| `--ci` | Skip machine-local checks, such as installed git hooks, that cannot pass in a CI checkout |
| `--require-sha-pins` | Require actions pinned to a full commit SHA for this scan |
| `--enforce-stars <LEVEL>` | Fail unless each project reaches this star level |
| `--target-level <LEVEL>` | Skip the checks above this level and cap the rating there, for this scan |
| `--check-levels` | Print the resolved check-to-level map and exit |
| `--baseline <PATH>` | Suppress the findings recorded in a baseline and report the resolved ones |
| `--since <REF>` | Only audit projects changed since a git ref |
| `--dirty-only` | Only audit projects with uncommitted, staged or untracked changes |
| `--report-stale-suppressions` | Report unused inline suppressions even with `--only`/`--skip` |
| `--fix`, `--dry-run` | Apply, or preview, the fixes the profile allows |
| `--fix-only <ACTIONS>`, `--skip-fix <ACTIONS>` | Restrict the fix actions: `hooks`, `gitignore`, `templates`, `badges` |
| `--html <PATH>` | Also write a self-contained HTML report |
| `--badge` | Add or refresh a star badge in each project's README |
| `--json-schema` | Print the JSON report schema and exit |
| `-v, --verbose` | List every star blocker, and print the resolved configuration and profile assignments to stderr |

## Star ratings

Each project gets 0 to 5 stars. A level counts only when every level below
it passes, and any finding blocks the level its check belongs to, so the
first gap decides the rating. The human report lists the blockers of the next
level and counts the rest; `--verbose` lists them all.

The rating is reported, never enforced, unless you ask for it:

```bash
lintlint scan . --enforce-stars 3     # exit 1 below three stars
lintlint scan . --target-level 2      # only run what levels 1 and 2 need
```

`--target-level` skips the checks attached to higher levels: they neither
run, fail the scan nor appear in the report, which counts them under
`checks_skipped`.

A project rated by a classic profile, such as `python-classic`, also gets a
**Modernize** section: the tools to replace and what the modern profile would
add, with the rating it would give. It does not change the rating.

## Fixes and badges

`--fix` performs only the actions a profile opts into in its
`[remediation]` table, and `--dry-run` previews them as line diffs without
writing anything:

```bash
lintlint scan ~/src --fix --dry-run
lintlint scan ~/src --fix --fix-only hooks,gitignore
```

| Action | What it does |
| --- | --- |
| `hooks` | Writes a POSIX shim for a missing git hook that calls `prek` or `pre-commit` |
| `gitignore` | Appends the configured entries, or the stack defaults, to `.gitignore` |
| `templates` | Creates missing files from the profile's templates, never overwriting one |
| `badges` | Refreshes a README badge that advertises an outdated rating |

Each action carries a risk label (`safe`, `interactive`, `destructive`).
Forbidden tools and unpinned dependencies are reported as `destructive`
manual actions and never changed. After applying the fixes, lintlint audits
the tree again, so the exit code reflects what is left. Writes never follow a
symbolic link.

`--badge` adds a shields.io star badge to each project's README
(`README.md`, `.markdown`, `.rst`, `.adoc` or `.asciidoc`), after the
badges already at the top, or refreshes an existing one. With `--dry-run` it
prints the markup instead.

## Baselines and suppressions

A baseline freezes the findings a project already has, so a strict profile
can be adopted at once and only new findings fail:

```bash
lintlint baseline . --output .lintlint-baseline.json
lintlint scan . --baseline .lintlint-baseline.json --strict
```

The baseline is a JSON document with a `tool`/`version` header and one entry
per finding:

```json
{
  "project": "app",
  "check": "ci_steps",
  "file": ".github/workflows/ci.yml",
  "message": "Missing required CI step: \"ruff check\""
}
```

Entries match on the rule, the file and a normalised message, so a finding
that moves or occurs once more is still the known one. The scan reports the
new findings and the entries that no longer occur, and recomputes the
project statuses.

A single finding can be suppressed where it occurs, in any scanned
configuration file:

```yaml
# lintlint-ignore: forbidden_tools -- legacy plugin, tracked in issue 42
```

The annotation names one or more rule IDs, comma separated, or `*`, and
applies to its own line and the line below. The `-- <reason>` part is
required when the profile sets `require_suppression_reason`. Only findings
with a line can be suppressed this way; a missing file, tool or CI step
belongs in a baseline. An annotation that matches nothing is reported as a
stale `suppression` warning, except in `--only`/`--skip` scans, where the
rule may simply not have run; `--report-stale-suppressions` checks them
anyway.

## Change-scoped scans

```bash
lintlint scan . --dirty-only                 # uncommitted, staged or untracked work
lintlint scan . --since origin/main          # changes since a ref
```

Both filters read the `.git` directory directly, without running `git`.
`--dirty-only` compares the index with the working tree and with the `HEAD`
tree, so staged work counts. `--since` accepts branches, tags, remote refs,
`HEAD~N`, `HEAD^` and short or full SHAs, and exits with `2` when no scanned
repository knows the ref.

## Output formats

| Format | Use |
| --- | --- |
| `human` | Coloured terminal report; colours are off when stdout is not a terminal or `NO_COLOR` is set |
| `json` | Stable, versioned document for tools and agents; `--json-schema` prints its schema |
| `junit` | One test suite per project, for CI dashboards |
| `github` | `::error`/`::warning` workflow commands that annotate files in a pull request |
| `sarif` | SARIF 2.1.0 for GitHub code scanning, with fingerprints that survive line moves |
| `markdown` | A pull request comment: a project table, then each failing project's findings |

The human report shows a repeated finding once with its other line numbers;
the machine formats keep one entry per occurrence, so each can be baselined
or suppressed. JSON output carries no timing, so two runs over the same tree
are byte-identical.

![An expanded project in the HTML report](images/html-project.png)

`--html <PATH>` writes a self-contained page next to any format: per project,
a one-line synthesis, the rating, an expandable panel with every check and
its result, and the findings with the profile and star level that raised
them. A filter box hides projects by status or profile, and a theme button
switches between light and dark. Fonts are embedded, so the page looks the
same everywhere and fetches nothing.

## Workspace reports

```bash
lintlint workspace-report ~/src --format json
```

`workspace-report` compares the projects of a folder rather than rating
them: Python, Rust and Node version pins, lockfile formats, CI runtime pins,
hook configurations and pinned action versions. It reports the outliers,
repositories without a commit for `settings.stale_after_days`, missing git
remotes, and CI that does not run on the default branch. Each project gets a
deterministic health score, 100 minus the configured severity weights.
