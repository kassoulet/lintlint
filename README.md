[![lintlint star rating](https://img.shields.io/static/v1?label=lintlint&message=%E2%98%85%E2%98%85%E2%98%85%E2%98%85%E2%98%85&color=orange)](https://github.com/kassoulet/lintlint)
[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/kassoulet/lintlint/badge)](https://scorecard.dev/viewer/?uri=github.com/kassoulet/lintlint)
[![crates.io](https://img.shields.io/crates/v/lintlint.svg)](https://crates.io/crates/lintlint)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

# lintlint

*Linting your linters.*

lintlint rates open-source projects from 0 to 5 stars on how well they are
built: is the code linted with a modern toolchain, does CI really run it, are
installs locked and actions pinned, are dependencies, secrets and licenses
watched, are releases attested? It reads a repository, or a whole folder of
them, and tells each project which star it holds and exactly what the next
one takes.

- **Fast and offline.** A single Rust binary that only reads files: no
  network, no project code executed, and a typical repository is rated in
  well under a second.
- **Opinionated, and on purpose.** The default profiles hold projects to the
  modern toolchains (uv + ruff + ty for Python, biome or oxlint for
  JavaScript) and show projects on older tools the way there.
- **Actionable.** Every finding names its file, line and star level, and the
  report focuses on the next level instead of every gap to the top.
- **Built for CI.** Human, JSON, JUnit, GitHub annotations, SARIF, Markdown
  and a self-contained HTML report; baselines and inline suppressions let a
  strict profile land on an existing codebase.

```console
$ lintlint scan demo
[FAIL] ★★☆☆☆ demo (Profile: python-classic, repo)
  Achieved: 2 Star(s) (Wired) | Target: 5 Star(s) (Sealed)
  Missing for ★★★ (Hardened):
  ⚠ [3-Star Check] Third-party action is not pinned to a commit SHA: "actions/checkout@v4" (.github/workflows/ci.yml:8)
  ⚠ [3-Star Check] CI installs dependencies without freezing the lockfile: add `uv sync --frozen`, ...
  ✗ [3-Star Check] (python-classic) Missing required tool: "bandit" not referenced in configuration
  ✗ [3-Star Check] (python-classic) Missing required tool: "gitleaks" not referenced in configuration
  Missing for ★★★★ (Audited): 11 more criteria (--verbose lists them)
  Missing for ★★★★★ (Sealed): 3 more criteria (--verbose lists them)

  Modernize to python-fast (it rates the project ★☆☆☆☆ today):
  ↻ black → ruff format
  ↻ pylint → ruff check
  → [2★ Wired] Missing required tool: "ruff" not referenced in configuration
  → [3★ Hardened] Missing lockfile: none of uv.lock exists (listed in the profile); ...

Stars: ★★☆☆☆ 2/5 (Wired) | Target: ★★★★★ 5/5 (Sealed)
```

## Installation

```bash
cargo install lintlint
```

Prebuilt Linux binaries (x86_64 and aarch64) are attached to every
[GitHub release](https://github.com/kassoulet/lintlint/releases), each with a
SHA-256 checksum:

```bash
TAG=v0.3.1 TARGET=x86_64-unknown-linux-gnu
gh release download "$TAG" --repo kassoulet/lintlint --pattern "lintlint-$TAG-$TARGET.tar.gz*"
sha256sum -c "lintlint-$TAG-$TARGET.tar.gz.sha256"
tar -xzf "lintlint-$TAG-$TARGET.tar.gz"
```

To build the latest development version, run `cargo install --path .` from a
checkout.

## Usage

```bash
lintlint scan                          # rate the current repository
lintlint scan ~/src                    # rate every project below a folder
lintlint scan . --html report.html     # write a self-contained HTML report
lintlint scan . --verbose              # list every blocker up to five stars
lintlint scan . --enforce-stars 3      # fail unless the project reaches ★★★
lintlint explain ci_permissions        # what a rule checks and how to fix it
lintlint profile why .                 # why a profile was (not) selected
```

A scan exits with `0` when the findings stay below the `--fail-on`
threshold, `1` when they reach it and `2` on a usage or configuration error.
The star rating is reported, not enforced, until you pass `--enforce-stars`.

See the [usage guide](docs/usage.md) for every command and flag, baselines,
inline suppressions, change-scoped scans and the output formats.

## Reports

`--html report.html` writes a self-contained page, one row per project with
its rating, status and next step, each expanding into its blockers, checks
and findings:

![HTML report of a workspace with three projects](docs/images/html-report.png)

The same scan in the other formats:

<details>
<summary><code>--format markdown</code>: a pull request comment</summary>

> ## lintlint v0.3.1
>
> **Target:** `~/src` — 3 project(s) scanned
> **Config:** `<builtin defaults>`
>
> | Project | Profile | Stars | Status | Findings |
> | --- | --- | --- | --- | --- |
> | `~/src/api` | python-classic, repo | ★★☆☆☆ | fail | 7 |
> | `~/src/cli` | rust, repo | ★★★☆☆ | pass | 0 |
> | `~/src/web` | node, repo | ★☆☆☆☆ | fail | 1 |
>
> ### `~/src/api`
>
> - `[3★ Hardened]` bandit_config — Missing bandit configuration: no [tool.bandit], .bandit or bandit.yaml (pyproject.toml)
> - `[3★ Hardened]` required_tools — Missing required tool: "bandit" not referenced in configuration
> - `[3★ Hardened]` required_tools — Missing required tool: "gitleaks" not referenced in configuration
> - `[3★ Hardened]` gitleaks_config — Missing gitleaks configuration: add .gitleaks.toml
> - `[3★ Hardened]` wildcard_deps — Dependency "httpx" is not pinned: "httpx>=0.27" (pyproject.toml:4)
> - `[4★ Audited]` secret_scanner — Secret scanning is not configured in hooks: add gitleaks
> - `[4★ Audited]` secret_scanner — Secret scanning is not run in CI: add gitleaks
>
> ### `~/src/web`
>
> - `[2★ Wired]` lockfile — Missing lockfile: none of package-lock.json, pnpm-lock.yaml, yarn.lock, bun.lock, bun.lockb exists (package.json declares dependencies); commit a lockfile so installs are reproducible
>
> **Summary:** 1 passed · 2 failed · 0 skipped · 6 error(s), 2 warning(s)
> **Rating:** Stars: 2.0 average (★★★☆☆ ×1 · ★★☆☆☆ ×1 · ★☆☆☆☆ ×1) | Targets: ★★★★★ ×3

</details>

<details>
<summary><code>--format github</code>: annotations on the pull request diff</summary>

```text
::error file=api/pyproject.toml,title=lintlint [python-classic%2C repo]::api: Missing bandit configuration: no [tool.bandit], .bandit or bandit.yaml (pyproject.toml)
::error title=lintlint [python-classic%2C repo]::api: Missing required tool: "bandit" not referenced in configuration
::error title=lintlint [python-classic%2C repo]::api: Missing required tool: "gitleaks" not referenced in configuration
...
::notice title=lintlint::1 passed, 2 failed, 0 skipped (6 error(s), 2 warning(s)) | Stars: 2.0 average (★★★☆☆ ×1 · ★★☆☆☆ ×1 · ★☆☆☆☆ ×1) | Targets: ★★★★★ ×3
```

</details>

<details>
<summary><code>--format json</code>: for scripts and agents (excerpt)</summary>

```json
{
  "root": "~/src/web",
  "profile": "node, repo",
  "status": "fail",
  "stars": {
    "achieved": 1,
    "target": 5,
    "name": "Base",
    "target_name": "Sealed"
  },
  "violations": [
    {
      "check": "lockfile",
      "severity": "error",
      "message": "Missing lockfile: none of package-lock.json, pnpm-lock.yaml, yarn.lock, bun.lock, bun.lockb exists (package.json declares dependencies); commit a lockfile so installs are reproducible",
      "hint": "generate a lockfile with the package manager in use and commit it",
      "profile": "node",
      "level": 2
    }
  ]
}
```

</details>

JUnit and SARIF (for GitHub code scanning) are available too; see
[output formats](docs/usage.md#output-formats).

## Star levels

Every level requires all the levels below it, and any finding blocks the
level it belongs to, so a project is rated by the first gap it has.

| Stars | Tier | Intent | What the default `oss` ladder asks for |
| --- | --- | --- | --- |
| ★ | Base | a real, licensed project | a git repository, a recognised license, a README and a `.gitignore` covering the detected stacks |
| ★★ | Wired | CI runs the declared toolchain, installs are locked | a CI workflow, the lockfile the manifests imply, and the formatter and linter the profile requires (and none it forbids) |
| ★★★ | Hardened | CI cannot be hijacked or resolve unpinned code | the stricter linter and the scanners (`cargo clippy`, bandit, gitleaks), SHA-pinned actions, least-privilege `permissions`, safe `pull_request_target` and expressions, frozen installs |
| ★★★★ | Audited | dependencies, secrets and licenses are watched | the governance documents with a Markdown linter and a link checker, a license audit, vulnerability and OSV scans, secret scanning, an OpenSSF badge and an OS matrix |
| ★★★★★ | Sealed | releases are attested and the posture is reviewed | build provenance, an OpenSSF Scorecard workflow, a security policy with a private reporting channel and a reason for every ignored advisory |

The ladder is calibrated on a corpus of nearly forty real projects, from
templates to Flask, tokio, Prometheus and curl, and every change to a check
is measured against it (see [development](docs/development.md#calibration-corpus)).

## Profiles

A profile describes a stack's toolchain. lintlint detects the profiles that
apply to each project from its files, and a repository root is also checked
against `repo`, which owns the repository-level files.

| Stack | Modern profile (default) | Classic profile |
| --- | --- | --- |
| Python | `python-fast`: uv + ruff + ty | `python-classic`: black + pylint, `python-mypy`: mypy, any package manager |
| JavaScript / TypeScript | `node`: biome, oxlint or Vite+ | `node-classic`: eslint + prettier |
| Rust | `rust`: `cargo fmt` + clippy (a Python + Rust project gets both stacks' profiles) | |
| Go | `go`: golangci-lint | |
| Meson | `meson-cpp`, `meson-rs`, `python-meson` | |
| Others | `cmake-cpp`, `jvm`, `kotlin`, `ruby`, `shell` | |

A project on a classic profile is rated by its own toolchain, and the report
also lists what the modern one would ask for. Profiles are plain TOML: drop a
`.lintlint.toml` in a repository to extend, tighten or replace them.

```toml
[profiles.python-fast.checks]
required_tools = ["uv", "ruff", "ty", "pytest"]
require_sha_pins = true
```

The [configuration guide](docs/configuration.md) covers profile detection,
inheritance, star ladders and every setting, and
[the requirements page](docs/requirements.md) lists what each built-in
profile checks.

## Use in CI

```yaml
- name: lintlint
  run: |
    cargo install lintlint --locked
    lintlint scan . --format github --enforce-stars 3
```

`--format sarif` feeds GitHub code scanning and `--format markdown` produces
a pull request comment. To adopt a strict profile on an existing codebase,
record the current findings with `lintlint baseline` and fail only on new
ones.

## Documentation

- [Usage](docs/usage.md): commands, flags, baselines, suppressions and output formats
- [Configuration](docs/configuration.md): profiles, detection, star ladders and settings
- [Checks](docs/checks.md): what every check reads, and the stable rule IDs
- [Requirements by profile](docs/requirements.md): generated from the built-in configuration
- [Limitations](docs/limitations.md): what a static scan cannot see
- [Development](docs/development.md): architecture, the calibration corpus and this repository's own CI

## Contributing

Contributions are welcome. Read the [contributing guide](CONTRIBUTING.md) for
the local setup and the conventions, and report vulnerabilities privately as
described in the [security policy](SECURITY.md).

## License

lintlint is released under the [MIT License](LICENSE).
