# Limitations

lintlint reads files and never runs a project's code, its tools or the
network. That keeps a scan fast, safe and reproducible, and it also bounds
what a scan can know. This page lists those bounds, so a rating is read for
what it is.

## It checks configuration, not behaviour

- A required tool or CI step is satisfied when it is configured; lintlint
  never runs bandit, gitleaks, the advisory scanners or the SBOM generator,
  and does not check that a CI job succeeds.
- `scorecard_ci` checks that the Scorecard action runs on pushes to the main
  branch, not its score. `sbom_generation` is not limited to release
  workflows.
- Inherited CI satisfies `require_ci` for a workspace member even when no
  job targets that member (`working-directory`, `paths:` filters, `-p`).
  The report says `CI inherited from <root>`, so the credit is visible, but
  you should still check the workflow covers it.
- Hook/CI parity compares a fixed list of common lint, format and type
  tools, not arbitrary commands.
- Maven and Gradle plugins (spotless, checkstyle, detekt) count as CI tooling
  only when CI invokes `mvn` or `gradle`.

## CI support

- GitHub Actions, GitLab CI job scripts and CircleCI `run` steps are read for
  CI presence, required steps, hook parity and the hook runner. Triggers,
  actions, runners and the security checks are GitHub-only, and CircleCI orbs
  are not resolved.
- The security checks are static: `permissions` is read at workflow and job
  level, and `pull_request_target` is reported when a step reads the pull
  request head.
- A remote action's internals, remote includes and workflows in other
  repositories are out of reach.
- `dtolnay/rust-toolchain@stable` and its channel refs are accepted as pins,
  because the ref selects a toolchain; `require_sha_pins` removes that
  exception.
- `ci_os_matrix` needs one job whose matrix lists Ubuntu, macOS and Windows;
  separate single-OS jobs do not count.

## Files it cannot fully parse

- `meson.build` is checked for balanced strings and delimiters and a
  `project()` call on its first line, not parsed as the Meson language.
  Wraps are read locally, and a `revision` is checked for presence, not
  proven to be a commit SHA.
- `.pre-commit-config.yaml` is read for parity and stages, but only the prek
  TOML formats are schema-validated.
- `gitleaks_config` validates rule ids, descriptions and the presence of a
  regex or path, without compiling the regexes. `bandit_config` and
  `cargo_deny` check for the expected sections, not every option.
- `devcontainer.json` may hold line comments, but not block comments.
- `readme_structure` checks headings, not what they say.
- Toolchain consistency compares concrete versions only: `stable`,
  `nightly` and `${{ ... }}` expressions are skipped, and a Node `engines`
  range is read as its lowest version.

## Licenses

`license_compliance` recognises the common license texts. A custom or
proprietary text, and any license it does not know, is reported as a
warning, since only an SPDX header could identify it. A PEP 639
`license-files` list is matched against the license files the scan knows, so
its defaults (`LICEN[CS]E*`, `COPYING*`, `NOTICE*`, `AUTHORS*`) need trimming
to the files a project ships. Source file headers are not inspected.

## Git

- `--dirty-only` compares the index stat data and blobs with the working
  tree and `HEAD`; a content change that keeps the size and modification
  time is missed.
- `--since` decodes git objects itself. Repositories with a v4 index,
  partial clones or object alternates cannot be filtered and are kept, with a
  note under `--verbose`. Files rewritten by a CRLF or LFS filter, and
  symbolic links, always compare as changed.
- `secret_hygiene` reads the staged files from the index; a v4 index cannot
  be inspected.
- `workspace-report` takes the default branch from `origin/HEAD`, then
  `init.defaultBranch`, then `main` or `master`, and only then the checked
  out branch.

## Ratings and findings

- Star levels are evaluated even when `--only` or `--skip` filters the other
  checks, since a rating describes the whole project. Star blockers are
  reported with the rating, not as findings, so only an enforced `star_gate`
  finding can be baselined.
- Inline suppressions apply to findings that have a line. A missing file,
  tool or CI step belongs in a baseline.
- `require_installed_hooks` is machine-local and cannot pass in a CI
  checkout; pass `--ci` there.
- `--fix` never rewrites a forbidden tool or an unpinned dependency, and its
  hook shims need `prek` or `pre-commit` on `PATH` at commit time.
