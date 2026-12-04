#!/bin/sh
# Commit-msg hook: reject co-author trailers.
#
# Usage (pre-commit / prek):
#   entry: scripts/no-co-authors.sh
#   stages: [commit-msg]
#
# The first argument is the path to the commit message file.
message="$1"

if [ -z "$message" ] || [ ! -f "$message" ]; then
    echo "no-co-authors: expected a commit message file" >&2
    exit 1
fi

if grep -nEi '^[[:space:]]*co-authored-by[[:space:]]*:' "$message"; then
    echo "no-co-authors: co-author trailers are not allowed in this repository" >&2
    exit 1
fi
