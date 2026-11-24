#!/usr/bin/env bash
# Summarise the licences of the Rust and npm dependencies and flag anything that is not permissive (GPL, AGPL, LGPL, SSPL,
# BUSL, or no licence at all). Compass (SSPL-1.0) is listed by hand in THIRD_PARTY_LICENSES.md and is not a dependency of
# any manifest in this repository. Needs cargo and (for the npm half) network access.
#   scripts/third-party-licenses.sh            # print the summaries; exit 1 if something is flagged
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
status=0

echo "== Rust crates (cargo metadata) =="
cargo metadata --format-version 1 --locked | python3 -c '
import json, re, sys
from collections import Counter
m = json.load(sys.stdin)
members = set(m["workspace_members"])
count, flagged = Counter(), []
bad = re.compile(r"\b(A?GPL|LGPL|SSPL|BUSL|Elastic|CC-BY-NC)", re.I)
for p in m["packages"]:
    if p["id"] in members:
        continue
    lic = p.get("license") or ""
    count[lic or "(none)"] += 1
    # An "A OR B" expression is fine when at least one choice is permissive (r-efi offers MIT OR Apache-2.0 OR LGPL).
    choices = [c for c in re.split(r"\s+OR\s+|/", lic) if c]
    if not choices or all(bad.search(c) for c in choices):
        flagged.append((p["name"], p["version"], lic or "(none)"))
for lic, n in count.most_common(12):
    print(f"{n:5}  {lic}")
print(f"{sum(count.values())} crates in {len(count)} licence expressions")
for f in flagged:
    print("FLAGGED:", *f)
sys.exit(1 if flagged else 0)
' || status=1

echo
echo "== npm packages (production, web/) =="
(cd web && npx --yes license-checker --production --excludePrivatePackages --summary) || status=1
exit $status
