# Contributing Guide

Thanks for improving lintlint. The checks are the product, so a change that
adds or changes a finding needs a fixture and a test that shows it.

## Setup

```bash
prek install --hook-type pre-commit --hook-type commit-msg   # or: pre-commit install ...
cargo test
```

`prek install` wires the repository's own hooks: `cargo fmt --check` and
`cargo clippy --all-targets -- -D warnings` at the `pre-commit` stage, and
`scripts/no-co-authors.sh` on the commit message. The hooks are the same ones
CI runs, so a clean local run is what a green build looks like.

## The repository audits itself

```bash
cargo run -- scan . --fail-on warn   # the repository audits itself
```

`.lintlint.toml` is lintlint's own configuration: the `rust` profile it
applies to itself, its five-star ladder, and the `tests/fixtures` exclusion.
Keep this scan passing. A new rule that trips on this repository is either
fixed here or added to a fixture instead, never suppressed with a baseline
entry.

## Fixtures

`tests/fixtures/` holds deliberately varied projects: they are inputs to the
scanner, not projects of this workspace, which is why the configuration
excludes the tree and `.prekignore` keeps prek from reading their hooks.
Add a fixture with the smallest files that reproduce a finding, then assert
on its `check`, `severity` and message in `tests/fixtures.rs`.

## Rules of the codebase

* A check is report-only unless a profile enables it, and `--fix` only
  performs the safe actions a profile's `[remediation]` allows.
* A tool or command mentioned in a comment is not configured: comment lines
  are skipped wherever commands and tools are matched.
* Findings carry a hint when the fix is not obvious, and every finding names
  the file and line it comes from when it has one.
* New configuration keys are documented in the README table next to the check
  that reads them, and need a validation error for out-of-range values.

## Commit messages

Write an imperative subject line and explain why the change was made. Do not
add `Co-authored-by:` trailers: the `commit-msg` hook and the CI guard reject
them, including the spaced and lowercase spellings.
