#!/bin/sh
# Clones a corpus of real repositories and audits them with lintlint.
#
# Usage:
#   scripts/corpus.sh [--scan-only] [DEST_DIR]
#
# `DEST_DIR` defaults to `$HOME/lintlint-corpus`, outside this checkout on
# purpose: a scan walks up for a `.lintlint.toml`, and this repository's own
# file defines only its `rust` profile, so a corpus cloned inside the checkout
# would be rated against the wrong profiles. A repository that already exists
# is skipped, so a re-run only clones what is missing, and `--scan-only` skips
# the cloning altogether.
#
# The audit uses `scripts/corpus.toml`, the built-in configuration with one
# survey rule: a Python project that configures no ruff is rated by
# `python-classic` instead of being held to the modern toolchain.
#
# The audit writes `DEST_DIR/lintlint-report.html` and tolerates findings:
# `lintlint` exits 1 once violations reach the threshold, which is the point
# of a corpus run, while 2 or more is a usage or configuration error and is
# passed on. Set `LINTLINT` to use a binary other than `lintlint` from `PATH`
# or, from a checkout, `cargo run`.
set -eu

scan_only=0
if [ "${1:-}" = "--scan-only" ]; then
    scan_only=1
    shift
fi

DEST_DIR="${1:-${LINTLINT_CORPUS:-$HOME/lintlint-corpus}}"
SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
CONFIG="$SCRIPT_DIR/corpus.toml"
REPORT="$DEST_DIR/lintlint-report.html"

if [ "$scan_only" -eq 0 ]; then
    mkdir -p "$DEST_DIR"
    cloned=0
    skipped=0
    failed=0

    while IFS='|' read -r stack name url; do
        # Blank lines and the stack comments only group the list.
        case "$stack" in
            '' | '#'*) continue ;;
        esac
        target="$DEST_DIR/$stack/$name"

        if [ -d "$target/.git" ]; then
            echo "[skip] $stack/$name (already exists)"
            skipped=$((skipped + 1))
            continue
        fi

        mkdir -p "$DEST_DIR/$stack"
        echo "[clone] $stack/$name -> $target"
        if git clone --depth 1 --filter=blob:none --quiet "$url" "$target"; then
            cloned=$((cloned + 1))
        else
            echo "[warn] failed to clone $url" >&2
            failed=$((failed + 1))
        fi
    done <<'REPOS'
# Python
python|uv|https://github.com/astral-sh/uv.git
python|ruff|https://github.com/astral-sh/ruff.git
python|python-blueprint|https://github.com/johnthagen/python-blueprint.git

# Rust
rust|ripgrep|https://github.com/BurntSushi/ripgrep.git
rust|fd|https://github.com/sharkdp/fd.git
rust|rust-clippy|https://github.com/rust-lang/rust-clippy.git

# TypeScript / JavaScript
web|biome|https://github.com/biomejs/biome.git
web|ultracite|https://github.com/haydenbleasel/ultracite.git

# Go
go|gh-cli|https://github.com/cli/cli.git

# Shell
shell|shellcheck|https://github.com/koalaman/shellcheck.git

# C / C++
cpp|modern-cpp-template|https://github.com/filipdutescu/modern-cpp-template.git
cpp|modern-cmake-template|https://github.com/hey-sebi/modern-cmake-template.git
cpp|CProjectTemplate|https://github.com/franneck94/CProjectTemplate.git

# Kotlin / JVM
kotlin|spotless-kotlin|https://github.com/iikirilov/spotless-kotlin.git

# Mainstream projects, so the ladder is calibrated on more than templates
python|requests|https://github.com/psf/requests.git
web|express|https://github.com/expressjs/express.git
c|curl|https://github.com/curl/curl.git

# Supply-chain references, so the top levels are shown to be reachable
security|cosign|https://github.com/sigstore/cosign.git
security|scorecard|https://github.com/ossf/scorecard.git
security|harden-runner|https://github.com/step-security/harden-runner.git
REPOS

    echo ""
    echo "Cloned: $cloned | Skipped: $skipped | Failed: $failed | Root: $DEST_DIR"
fi

if ! find "$DEST_DIR" -mindepth 1 -maxdepth 3 -name .git -print -quit | grep -q .; then
    echo "corpus: no repository to audit under $DEST_DIR" >&2
    exit 0
fi

LINTLINT="${LINTLINT:-lintlint}"
if command -v "$LINTLINT" >/dev/null 2>&1; then
    lint() { "$LINTLINT" "$@"; }
elif command -v cargo >/dev/null 2>&1 && [ -f Cargo.toml ]; then
    lint() { cargo run --quiet -- "$@"; }
else
    echo "corpus: lintlint not found, set LINTLINT to the binary to run" >&2
    exit 2
fi

echo ""
echo "corpus: auditing $DEST_DIR"
status=0
lint scan "$DEST_DIR" --config "$CONFIG" --html "$REPORT" || status=$?

if [ "$status" -gt 1 ]; then
    echo "corpus: lintlint exited with $status" >&2
    exit "$status"
fi

echo "Findings exit code: $status (1 means the threshold was exceeded)"
echo "HTML report: $REPORT"
