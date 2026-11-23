#!/usr/bin/env bash
# Keeps the SSPL-1.0 code for Compass Online (crates/compass and web/compass-island) separate from the Apache-2.0
# rest of the repository. Run by Cloud Build (the licence-check step), by the pre-commit hook when those paths change,
# and by hand. Needs only bash, grep and find (no git, so it also works in a plain source checkout).
set -euo pipefail
cd "$(dirname "$0")/.."

SSPL_DIRS=(crates/compass web/compass-island)
fail=0
bad() { echo "licence-check: $*" >&2; fail=1; }

# For find (excluded) and for grep (gx).
excluded=(-not -path '*/node_modules/*' -not -path '*/target/*' -not -path '*/dist/*' -not -path './.git/*')
gx=(--exclude-dir=node_modules --exclude-dir=target --exclude-dir=dist --exclude-dir=.git)
src_names=(-name '*.rs' -o -name '*.ts' -o -name '*.js' -o -name '*.mjs' -o -name '*.svelte')

# 1. Each SSPL directory ships the licence text and a notice.
for d in "${SSPL_DIRS[@]}"; do
  [ -f "$d/LICENSE" ] || bad "missing $d/LICENSE"
  [ -f "$d/LICENSE" ] && ! grep -q 'Server Side Public License' "$d/LICENSE" && bad "$d/LICENSE is not the SSPL"
  [ -f "$d/NOTICE" ] || bad "missing $d/NOTICE"
done

# 2. Their manifests declare it, and nothing else does.
grep -q '^license = "SSPL-1.0"' crates/compass/Cargo.toml || bad 'crates/compass/Cargo.toml must say license = "SSPL-1.0"'
grep -q '"license": "SSPL-1.0"' web/compass-island/package.json || bad 'web/compass-island/package.json must say "license": "SSPL-1.0"'
other=$(grep -rlE 'license *= *"SSPL|"license": *"SSPL' --include=Cargo.toml --include=package.json . \
  "${gx[@]}" 2>/dev/null | grep -vE '^\./(crates/compass|web/compass-island)/' || true)
[ -z "$other" ] || bad "SSPL declared outside the Compass directories: $other"

# 3. Every source file inside carries the SPDX header (first three lines).
for d in "${SSPL_DIRS[@]}"; do
  while IFS= read -r f; do
    head -n 3 "$f" | grep -q 'SPDX-License-Identifier: SSPL-1.0' || bad "$f has no 'SPDX-License-Identifier: SSPL-1.0' header"
  done < <(find "$d" \( "${src_names[@]}" \) "${excluded[@]}" -type f)
done

# 4. No source file outside carries it (that would be SSPL code in an Apache-2.0 area).
while IFS= read -r f; do
  case "$f" in ./crates/compass/*|./web/compass-island/*|./scripts/check-compass-isolation.sh) continue ;; esac
  bad "$f has an SSPL header but is outside the Compass directories"
done < <(grep -rlE 'SPDX-License-Identifier: *SSPL' . --include='*.rs' --include='*.ts' --include='*.js' --include='*.mjs' --include='*.svelte' "${gx[@]}" 2>/dev/null || true)

# 5. Who may depend on the SSPL crate: only the API (to mount the route behind the flag). Never core or the desktop app.
users=$(grep -rlE 'playground[-_]compass' . --include='*.rs' --include='Cargo.toml' "${gx[@]}" 2>/dev/null \
  | grep -vE '^\./(crates/compass/|Cargo\.toml$|crates/api/Cargo\.toml$|crates/api/src/(main|guard)\.rs$)' || true)
[ -z "$users" ] || bad "only crates/api may use playground-compass, but: $users"

# 6. The web app reaches the island from one file only, and never imports Compass packages itself.
imports=$(grep -rlE "compass-island" web/src 2>/dev/null | grep -v '^web/src/pages/Compass.svelte$' || true)
[ -z "$imports" ] || bad "only web/src/pages/Compass.svelte may import the island, but: $imports"
pkgs=$(grep -rlE "@mongodb-js/compass" web/src crates/core crates/api src-tauri 2>/dev/null || true)
[ -z "$pkgs" ] || bad "Compass packages are imported outside the island: $pkgs"

if [ "$fail" -ne 0 ]; then exit 1; fi
echo "compass isolation ok"
