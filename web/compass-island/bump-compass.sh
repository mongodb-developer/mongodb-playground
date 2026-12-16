#!/usr/bin/env bash
# SPDX-License-Identifier: SSPL-1.0
#
# Moves the pinned MongoDB Compass commit (NOTICE, THIRD_PARTY_LICENSES.md) to a newer one, after checking that
# compass-web.patch still applies and showing what upstream changed in the files the patch touches. Needs git and network
# access to github.com. It does not build anything: after it succeeds run
#
#   web/compass-island/build-compass-web.sh web/public/compass-web "$TMPDIR/compass-work"
#
# and the Compass browser tests (docs/todo.md).
#
#   web/compass-island/bump-compass.sh [ref]          # ref: a branch, tag or commit (default: main)
#   web/compass-island/bump-compass.sh --check [ref]  # only check; change nothing
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
check_only=0
if [ "${1:-}" = "--check" ]; then check_only=1; shift; fi
ref="${1:-main}"
repo=https://github.com/mongodb-js/compass.git

old="$(sed -n 's/^ *Tracked commit: \([0-9a-f]\{40\}\).*/\1/p' "$here/NOTICE")"
[ -n "$old" ] || { echo "no 'Tracked commit:' line in $here/NOTICE" >&2; exit 1; }

if [[ "$ref" =~ ^[0-9a-f]{40}$ ]]; then
  new="$ref"
else
  new="$(git ls-remote "$repo" "$ref" "refs/heads/$ref" "refs/tags/$ref" | awk 'NR==1{print $1}')"
fi
[ -n "$new" ] || { echo "could not resolve '$ref' in $repo" >&2; exit 1; }
echo "pinned: $old"
echo "target: $new ($ref)"
[ "$old" != "$new" ] || { echo "already on that commit"; exit 0; }

work="$(mktemp -d "${TMPDIR:-/tmp}/compass-bump.XXXXXX")"
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q
git remote add origin "$repo"
git fetch -q --depth 1 origin "$old"
git fetch -q --depth 1 origin "$new"

# the files compass-web.patch changes
files="$(sed -n 's#^diff --git a/\(.*\) b/.*#\1#p' "$here/compass-web.patch")"

echo
echo "== what upstream changed in the files the patch touches =="
git diff --stat "$old" "$new" -- $files || true

git checkout -q -f "$new"
echo
if git apply --check "$here/compass-web.patch" 2>"$work/err"; then
  echo "compass-web.patch applies cleanly to the target."
else
  echo "compass-web.patch does NOT apply to the target:" >&2
  cat "$work/err" >&2
  echo >&2
  echo "Update the patch against the target first (see build-compass-web.sh for how it is applied), then run this again." >&2
  exit 2
fi

[ "$check_only" -eq 0 ] || { echo "(--check: nothing changed)"; exit 0; }

today="$(date +%Y-%m-%d)"
sed -i.bak "s#\(Tracked commit: \)$old.*#\1$new ($ref, $today)#" "$here/NOTICE" && rm -f "$here/NOTICE.bak"
sed -i.bak "s#$old#$new#g" "$root/THIRD_PARTY_LICENSES.md" && rm -f "$root/THIRD_PARTY_LICENSES.md.bak"
echo
echo "pinned commit updated in NOTICE and THIRD_PARTY_LICENSES.md. Now rebuild and run the Compass browser tests."
