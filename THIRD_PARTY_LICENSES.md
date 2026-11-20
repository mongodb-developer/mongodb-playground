# Third-party licences

MongoDB Playground is licensed under Apache-2.0 (see `LICENSE`), except where noted below.

## MongoDB Compass (SSPL-1.0)

- Location: `web/compass-island/` only. Licence text: `web/compass-island/LICENSE`. Attribution: `web/compass-island/NOTICE`.
- Upstream: <https://github.com/mongodb-js/compass>, package `packages/compass-web`, commit `f39797b8a7173585cb637e9bdea9c1bce0ee1299`.
- Copyright (c) MongoDB, Inc. Licensed under the Server Side Public License, version 1.
- Status: **no Compass code is included yet**; the directory holds a stub, the licence and the notice.

## Dependencies

The full lists are generated from the lockfiles (not committed by hand):

- Rust crates: `cargo about generate` (needs `cargo-about`)
- npm packages: `npx license-checker --production --summary` in `web/`

`scripts/third-party-licenses.sh` runs both and prints the results.
