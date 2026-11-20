#!/usr/bin/env bash
# Fails if web/compass-island/ is missing its LICENSE or NOTICE, or if Compass-licensed code shows up elsewhere.
set -euo pipefail
cd "$(dirname "$0")/.."

island=web/compass-island
for f in LICENSE NOTICE README.md; do
  [ -f "$island/$f" ] || { echo "missing $island/$f" >&2; exit 1; }
done
grep -q 'Server Side Public License' "$island/LICENSE" || { echo "$island/LICENSE is not the SSPL" >&2; exit 1; }

# Compass code or imports must stay inside the island (the lazy import in Compass.svelte is the one allowed reference).
bad=$(git grep -l -E '@mongodb-js/compass|SPDX-License-Identifier: SSPL' -- . \
  ':!web/compass-island' ':!THIRD_PARTY_LICENSES.md' ':!docs/adr' ':!README.md' ':!scripts/check-compass-isolation.sh' \
  ':!web/package-lock.json' ':!AGENTS.md' ':!CONTRIBUTING.md' || true)
if [ -n "$bad" ]; then
  echo "Compass (SSPL) references outside $island:" >&2
  echo "$bad" >&2
  exit 1
fi
echo "compass isolation ok"
