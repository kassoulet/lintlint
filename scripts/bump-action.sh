#!/bin/sh
# Bumps an action pin and its release comment together.
#
# Usage:
#   scripts/bump-action.sh <owner/repo[/subpath]> <sha> <release> [workflow...]
#
# `sha` is the full 40-character commit the pin must name, and `release` is the
# tag comment that documents it, so a workflow line always carries both. With no
# workflow arguments every `.github/workflows/*.yml` is rewritten. A workflow
# that does not pin the action is reported and the script exits 1, which keeps a
# typo in the action name from passing silently.
#
# Example:
#   scripts/bump-action.sh actions/checkout 3d3c42e5aac5ba805825da76410c181273ba90b1 v7.0.1
set -eu

usage() {
    echo "usage: scripts/bump-action.sh <owner/repo[/subpath]> <sha> <release> [workflow...]" >&2
    exit 2
}

[ "$#" -ge 3 ] || usage
action="$1"
sha="$2"
release="$3"
shift 3

case "$action" in
    */*) ;;
    *) echo "bump-action: '$action' is not an owner/repo action" >&2; exit 2 ;;
esac

[ "${#sha}" -eq 40 ] || {
    echo "bump-action: '$sha' is not a full 40-character commit SHA" >&2
    exit 2
}
case "$sha" in
    *[!0-9a-f]*) echo "bump-action: '$sha' is not a lowercase commit SHA" >&2; exit 2 ;;
esac

case "$release" in
    v[0-9]*.[0-9]*.[0-9]*) ;;
    *) echo "bump-action: '$release' does not name a release like v1.2.3" >&2; exit 2 ;;
esac
case "$release" in
    *[!0-9A-Za-z.+-]*) echo "bump-action: '$release' is not a release tag" >&2; exit 2 ;;
esac

if [ "$#" -eq 0 ]; then
    set -- .github/workflows/*.yml
fi

# An `owner/repo/subpath` only carries `.` and `+` as regex metacharacters,
# and both are escaped here for the sed program below.
pattern=$(printf '%s' "$action" | sed -E 's/\./\\./g; s/\+/\\+/g')
# The replacement normalizes the line to `uses: action@sha # release`, so a
# missing comment is added and an outdated one is replaced.
program="s|^([[:space:]]*-?[[:space:]]*uses:[[:space:]]*)${pattern}@[^[:space:]#]+([[:space:]]*#[[:space:]]*[^[:space:]]+)?[[:space:]]*\$|\1${pattern}@${sha} # ${release}|"

missing=0
for workflow in "$@"; do
    if [ ! -f "$workflow" ]; then
        echo "bump-action: missing workflow '$workflow'" >&2
        missing=1
        continue
    fi
    updated="$workflow.bump-action"
    sed -E "$program" "$workflow" > "$updated"
    if cmp -s "$workflow" "$updated"; then
        rm -f "$updated"
        echo "bump-action: '$workflow' does not pin $action" >&2
        missing=1
        continue
    fi
    # Rewriting in place keeps the file's mode, and every matching line in it
    # moves to the same commit and release.
    cat "$updated" > "$workflow"
    rm -f "$updated"
    echo "bump-action: $action -> $sha ($release) in $workflow"
done

[ "$missing" -eq 0 ]
