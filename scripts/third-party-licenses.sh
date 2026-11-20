#!/usr/bin/env bash
# Print the licences of Rust and npm dependencies. Needs `cargo-about` (cargo install cargo-about) and network access
# for `npx license-checker`. Compass (SSPL-1.0) is listed by hand in THIRD_PARTY_LICENSES.md.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== Rust crates =="
if command -v cargo-about >/dev/null 2>&1; then
  cargo about generate --workspace --format json 2>/dev/null | head -c 2000000 || true
else
  echo "cargo-about not installed: cargo install cargo-about" >&2
fi

echo "== npm packages (production) =="
(cd web && npx --yes license-checker --production --summary)
