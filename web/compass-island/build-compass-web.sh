#!/usr/bin/env bash
# SPDX-License-Identifier: SSPL-1.0
#
# Builds MongoDB Compass's browser bundle (packages/compass-web, SSPL-1.0) at the commit pinned in NOTICE, with the small
# patch in compass-web.patch (same-origin WebSocket, one fixed connection, no AI or Atlas features), and writes it, with
# the React 18 runtime it expects, to <output dir>. Needs git, Node >= 24.22 and network access to github.com and npm.
#
#   web/compass-island/build-compass-web.sh web/public/compass-web [work dir]
#
# Pass a work dir to reuse the checkout and node_modules between runs (the first run takes a few minutes).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
out_arg="${1:?usage: build-compass-web.sh <output dir> [work dir]}"
work="${2:-$(mktemp -d "${TMPDIR:-/tmp}/compass-build.XXXXXX")}"
pin="$(sed -n 's/^ *Tracked commit: \([0-9a-f]\{40\}\).*/\1/p' "$here/NOTICE")"
[ -n "$pin" ] || { echo "no 'Tracked commit:' line in $here/NOTICE" >&2; exit 1; }
mkdir -p "$out_arg" "$work"
out="$(cd "$out_arg" && pwd)"

src="$work/src"
mkdir -p "$src"
cd "$src"
if [ ! -d .git ]; then
  git init -q
  git remote add origin https://github.com/mongodb-js/compass.git
fi
if [ "$(git rev-parse -q --verify HEAD 2>/dev/null || true)" != "$pin" ]; then
  git fetch -q --depth 1 origin "$pin"
  git checkout -q -f FETCH_HEAD
fi
git reset -q --hard "$pin"
git apply "$here/compass-web.patch"

npm ci --ignore-scripts --no-audit --no-fund --loglevel=error

# Electron is a dev dependency of Compass's desktop app and its binary is downloaded by a postinstall script (skipped
# above). The webpack config only needs the path to exist, so point it at an empty file.
mkdir -p "$work/electron"
: > "$work/electron/electron"

cd packages/compass-web
rm -rf dist
ELECTRON_OVERRIDE_DIST_PATH="$work/electron" \
  COMPASS_WEB_EXPOSE_INTERNALS=true \
  NODE_OPTIONS="${NODE_OPTIONS:---max-old-space-size=8192}" \
  npm run webpack -- --mode production

rm -rf "$out"
mkdir -p "$out"
cp -R dist/. "$out/"
# The bundle takes React from the page (globalThis.__compassWebSharedRuntime), so ship the matching UMD builds.
cp ../../node_modules/react/umd/react.production.min.js "$out/react.production.min.js"
cp ../../node_modules/react-dom/umd/react-dom.production.min.js "$out/react-dom.production.min.js"
cp ../../LICENSE "$out/LICENSE.txt"
cp "$here/NOTICE" "$out/NOTICE"
echo "compass-web built at $pin -> $out ($(du -sh "$out" | cut -f1))"
