#!/bin/sh
# Rebuilds repository trees from one language of bigcode/the-stack-smol and
# audits them with lintlint.
#
# Usage:
#   scripts/stack.sh [--from FILE] [--limit ROWS] <language> [DEST_DIR]
#
# The dataset is gated: accept its terms at
# https://huggingface.co/datasets/bigcode/the-stack-smol and export
# `HF_TOKEN` first. Rows are streamed, so nothing beyond `--limit` rows
# (default 20000) is downloaded; `--from FILE` reads a JSONL file that was
# downloaded earlier instead and needs no token.
#
# Each row is one file: its `repository_name` (older exports call it
# `repo_name`) and `path` rebuild the tree under `DEST_DIR`, which defaults to `$HOME/lintlint-stack-<language>`, outside
# this checkout on purpose, like `scripts/corpus.sh`. A `.git` directory is
# created for every rebuilt tree, because the audit treats it as the project
# marker. A path that escapes the tree, a file over the size cap
# (`LINTLINT_STACK_MAX_FILE`, default 1 MiB) or a row without content is
# skipped. The audit is handed to `scripts/corpus.sh --scan-only`, so it
# writes `DEST_DIR/lintlint-report.html` and tolerates findings. Before the
# audit the script reports how many rebuilt trees contain a profile marker,
# so a sample of single files is visible before the scan.
#
# The subset samples individual files rather than repositories: about four
# rows in five come from a repository that appears once, so a rebuilt tree
# usually holds one file and no project marker, and the audit skips it. Use
# `scripts/corpus.sh` to audit real repositories; this script audits the
# files of The Stack only when a sample happens to include a project root.
set -eu

usage() {
    echo "usage: scripts/stack.sh [--from FILE] [--limit ROWS] <language> [DEST_DIR]" >&2
    exit 2
}

from=""
limit=20000
language=""
dest=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --from) from="${2:-}"; [ -n "$from" ] || usage; shift 2 ;;
        --from=*) from="${1#--from=}"; shift ;;
        --limit) limit="${2:-}"; [ -n "$limit" ] || usage; shift 2 ;;
        --limit=*) limit="${1#--limit=}"; shift ;;
        -h | --help) usage ;;
        -*) echo "stack: unknown option $1" >&2; usage ;;
        *)
            if [ -z "$language" ]; then
                language="$1"
            elif [ -z "$dest" ]; then
                dest="$1"
            else
                usage
            fi
            shift
            ;;
    esac
done
[ -n "$language" ] || usage

DEST_DIR="${dest:-${LINTLINT_STACK:-$HOME/lintlint-stack-$language}}"
mkdir -p "$DEST_DIR"

SCRIPT_DIR="$(cd "$(dirname "$0")/.." && pwd)"

lint() {
    if command -v "${LINTLINT:-lintlint}" >/dev/null 2>&1; then
        "${LINTLINT:-lintlint}" "$@"
    elif command -v cargo >/dev/null 2>&1 && [ -f "$SCRIPT_DIR/Cargo.toml" ]; then
        cargo run --quiet --manifest-path "$SCRIPT_DIR/Cargo.toml" -- "$@"
    else
        return 127
    fi
}

# A project marker is a file a built-in profile detects. They are read from
# the binary so this does not repeat the profile table, and the listing runs
# in `DEST_DIR` so it reads the built-in profiles rather than this
# repository's own `.lintlint.toml`.
markers() {
    ( cd "$DEST_DIR" && lint profile list ) 2>/dev/null | awk '
        /^  detect: / {
            line = $0
            sub(/, ci steps.*/, "", line)
            while (match(line, /\[[^]]*\]/)) {
                print substr(line, RSTART + 1, RLENGTH - 2)
                line = substr(line, RSTART + RLENGTH + 1)
            }
        }' | tr ',' '\n' | tr ' ' '\n' | sed '/^$/d; /^-$/d' | sort -u
}

marker_list=""
if lint profile list >/dev/null 2>&1; then
    marker_list="$(markers)"
else
    echo "stack: lintlint not found, skipping the marker report (set LINTLINT)" >&2
fi

source="$from"
if [ -z "$source" ]; then
    if [ -z "${HF_TOKEN:-}" ]; then
        echo "stack: HF_TOKEN is required to download the dataset" >&2
        echo "stack: accept the terms at https://huggingface.co/datasets/bigcode/the-stack-smol first" >&2
        exit 2
    fi
    source="$(mktemp)"
    cleanup() { rm -f "$source"; }
    trap cleanup EXIT
    echo "stack: downloading data/$language/data.json (limit: $limit rows)"
    if ! curl -fsSL --retry 2 \
        -H "Authorization: Bearer $HF_TOKEN" \
        -o "$source" \
        "https://huggingface.co/datasets/bigcode/the-stack-smol/resolve/main/data/$language/data.json"; then
        echo "stack: failed to download data/$language/data.json" >&2
        exit 1
    fi
else
    if [ ! -f "$source" ]; then
        echo "stack: no such file: $source" >&2
        exit 2
    fi
    echo "stack: rebuilding $language from $source (limit: $limit rows)"
fi

LINTLINT_MARKERS="$marker_list" python3 - "$DEST_DIR" "$limit" "$source" <<'PY'
"""Rebuilds a repository tree per `bigcode/the-stack-smol` row.

Each row holds one file: `repository_name`, `path` and `content`, and older
exports call the repository `repo_name`. Rows arrive as
JSON Lines in a file, so a streamed download is complete before the rebuild
starts. Paths that escape the tree, content that is not text and files over
the size cap are skipped.
"""

import json
import os
import sys

dest, limit, source = sys.argv[1], int(sys.argv[2]), sys.argv[3]
max_file = int(os.environ.get("LINTLINT_STACK_MAX_FILE", 1 << 20))
written = skipped = rows = 0
repos = set()

with open(source, "rb") as handle:
    for line in handle:
        rows += 1
        if rows > limit:
            break
        try:
            row = json.loads(line)
        except ValueError:
            skipped += 1
            continue

        content = row.get("content")
        repo = (row.get("repo_name") or row.get("repository_name") or "").split("/")
        parts = (row.get("path") or "").split("/")
        if (
            not isinstance(content, str)
            or not repo
            or not parts
            or any(part in ("", ".", "..") for part in repo + parts)
        ):
            skipped += 1
            continue
        if len(content.encode("utf-8", "replace")) > max_file:
            skipped += 1
            continue

        target = os.path.join(dest, *repo, *parts)
        os.makedirs(os.path.dirname(target), exist_ok=True)
        with open(target, "w", encoding="utf-8", errors="replace") as out:
            out.write(content)
        written += 1

        tree = os.path.join(dest, *repo)
        if not os.path.isdir(os.path.join(tree, ".git")):
            os.makedirs(os.path.join(tree, ".git"), exist_ok=True)
            open(os.path.join(tree, ".git", "config"), "w").close()
            repos.add(tree)

print(
    f"stack: rebuilt {len(repos)} repo(s), {written} file(s) "
    f"from {min(rows, limit)} row(s), skipped {skipped}"
)

markers = [m for m in os.environ.get("LINTLINT_MARKERS", "").splitlines() if m]
trees = []
for root, dirs, _files in os.walk(dest):
    if ".git" in dirs:
        trees.append(root)
        dirs[:] = []
if markers:
    covered = sum(
        1
        for tree in trees
        if any(os.path.exists(os.path.join(tree, marker)) for marker in markers)
    )
    print(f"stack: {covered} of {len(trees)} rebuilt tree(s) contain a project marker")
    if trees and not covered:
        print(
            "stack: no rebuilt tree is a project: the rows are single files, "
            "so the audit will skip them; use scripts/corpus.sh for "
            "repository-level audits",
            file=sys.stderr,
        )
PY

"$(dirname "$0")/corpus.sh" --scan-only "$DEST_DIR"
