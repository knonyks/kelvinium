#!/bin/sh
# Shows what is new in the original Kelvin and which files would conflict; with "merge", starts the merge on a branch of its own.
set -eu
upstream=https://github.com/hridaya423/kelvin.git
ref=refs/upstream/main
branch=plan/upstream-sync
cd "$(dirname "$0")/.."
git fetch --quiet --no-tags "$upstream" "+main:$ref"
base=$(git merge-base HEAD "$ref")
echo "$(git rev-list --count "$base..$ref") new commits, $(git log -1 --format='last %cs %h' "$ref")"
git log --first-parent --format='  %cs %s' "$base..$ref" | head -40
echo "Files with conflicts:"
git merge-tree --write-tree --name-only --no-messages HEAD "$ref" | tail -n +2 | sed 's/^/  /' || true
echo "Usage reports, version and update address (check these by hand):"
git diff --stat "$base" "$ref" -- crates/engine/src/usage.rs crates/engine/src/update_check.rs crates/engine/src/update .github
[ "${1:-}" = merge ] || exit 0
[ -z "$(git status --porcelain)" ] || { echo "Commit or stash your changes first." >&2; exit 1; }
git config rerere.enabled true
git config merge.conflictStyle zdiff3
git switch -c "$branch"
git merge --no-ff "$ref"
