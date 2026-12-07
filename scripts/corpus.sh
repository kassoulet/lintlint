#!/bin/sh
# Clones a corpus of real repositories and audits them with lintlint.
#
# Usage:
#   scripts/corpus.sh [--scan-only] [--check | --update] [DEST_DIR]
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
# The ratings, one `stars project (profiles)` line per repository, go to
# `DEST_DIR/corpus-stars.txt`. `--check` compares them with the recorded
# ones in `scripts/corpus-stars.txt` and exits 1 when any moved, so a change
# to a check or a ladder shows which real projects it re-rates; `--update`
# records the new ratings instead. The corpus is cloned at each upstream's
# HEAD, so a drift can also come from a project that changed: re-run the
# survey on a fresh clone before reading a drift as a lintlint change.
# `LINTLINT_CORPUS_STARS` names another record file.
#
# The audit writes `DEST_DIR/lintlint-report.html` and tolerates findings:
# `lintlint` exits 1 once violations reach the threshold, which is the point
# of a corpus run, while 2 or more is a usage or configuration error and is
# passed on. Set `LINTLINT` to use a binary other than `lintlint` from `PATH`
# or, from a checkout, `cargo run`.
set -eu

scan_only=0
ratings=report
while [ $# -gt 0 ]; do
    case "$1" in
        --scan-only) scan_only=1 ;;
        --check) ratings=check ;;
        --update) ratings=update ;;
        -*)
            echo "corpus: unknown option $1" >&2
            exit 2
            ;;
        *) break ;;
    esac
    shift
done

DEST_DIR="${1:-${LINTLINT_CORPUS:-$HOME/lintlint-corpus}}"
SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
CONFIG="$SCRIPT_DIR/corpus.toml"
RECORD="${LINTLINT_CORPUS_STARS:-$SCRIPT_DIR/corpus-stars.txt}"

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

python|flask|https://github.com/pallets/flask.git
python|httpx|https://github.com/encode/httpx.git
python|pydantic|https://github.com/pydantic/pydantic.git
rust|tokio|https://github.com/tokio-rs/tokio.git
web|vite|https://github.com/vitejs/vite.git
web|hono|https://github.com/honojs/hono.git
go|cobra|https://github.com/spf13/cobra.git
go|fzf|https://github.com/junegunn/fzf.git
go|prometheus|https://github.com/prometheus/prometheus.git
jvm|okhttp|https://github.com/square/okhttp.git
jvm|spring-petclinic|https://github.com/spring-projects/spring-petclinic.git
jvm|guava|https://github.com/google/guava.git
meson|harfbuzz|https://github.com/harfbuzz/harfbuzz.git
meson|libvips|https://github.com/libvips/libvips.git
meson|meson-python|https://github.com/mesonbuild/meson-python.git
ruby|rubocop|https://github.com/rubocop/rubocop.git
ruby|sinatra|https://github.com/sinatra/sinatra.git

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

# The scan prints absolute paths, which the ratings list relative to here.
# On Windows the shell spells the root `/c/Users/...` while lintlint prints
# `C:/Users/...`, so `cygpath` gives the second spelling when it exists.
DEST_DIR=$(CDPATH='' cd -- "$DEST_DIR" && pwd -P)
NATIVE_DIR="$DEST_DIR"
if command -v cygpath >/dev/null 2>&1; then
    NATIVE_DIR=$(cygpath -m "$DEST_DIR")
fi
REPORT="$DEST_DIR/lintlint-report.html"
OUTPUT="$DEST_DIR/lintlint-report.txt"
STARS="$DEST_DIR/corpus-stars.txt"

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
lint scan "$DEST_DIR" --config "$CONFIG" --html "$REPORT" >"$OUTPUT" || status=$?
cat "$OUTPUT"

if [ "$status" -gt 1 ]; then
    echo "corpus: lintlint exited with $status" >&2
    exit "$status"
fi

echo "Findings exit code: $status (1 means the threshold was exceeded)"
echo "HTML report: $REPORT"

# A rated project's line reads `[FAIL] ★★☆☆☆ /path (Profile: a, b)`; the
# sub-projects of a repository carry no rating of their own.
awk -v root="$DEST_DIR/" -v native="$NATIVE_DIR/" '
    $1 ~ /^\[[A-Z]+\]$/ && $2 ~ /^(★|☆)+$/ {
        rest = substr($0, length($1) + length($2) + 3)
        at = index(rest, " (Profile: ")
        if (at == 0) next
        path = substr(rest, 1, at - 1)
        if (index(path, root) == 1) path = substr(path, length(root) + 1)
        else if (index(path, native) == 1) path = substr(path, length(native) + 1)
        profiles = substr(rest, at + 11)
        sub(/\)$/, "", profiles)
        print $2, path, "(" profiles ")"
    }' "$OUTPUT" | LC_ALL=C sort -k2,2 >"$STARS"

echo ""
echo "Ratings: $STARS"
cat "$STARS"

case "$ratings" in
    update)
        cp "$STARS" "$RECORD"
        echo "corpus: recorded the ratings in $RECORD"
        ;;
    check)
        if [ ! -f "$RECORD" ]; then
            echo "corpus: no recorded ratings in $RECORD, run with --update" >&2
            exit 2
        fi
        if ! diff -u "$RECORD" "$STARS"; then
            echo "corpus: the ratings moved from $RECORD; run with --update once the change is intended" >&2
            exit 1
        fi
        echo "corpus: the ratings match $RECORD"
        ;;
esac
