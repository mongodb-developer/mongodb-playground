# Third-party licences

MongoDB Playground is licensed under Apache-2.0 (see `LICENSE`), except the MongoDB Compass Online feature below.

## MongoDB Compass Online (SSPL-1.0)

- Location: `crates/compass` (server: filtering WebSocket proxy) and `web/compass-island` (browser page) only. Each has its
  own `LICENSE` (SSPL v1) and `NOTICE`, and every source file there starts with `SPDX-License-Identifier: SSPL-1.0`.
- Why: it is built to embed MongoDB Compass, which is licensed under the SSPL, and the SSPL covers the service that offers it.
  See `docs/adr/0001-compass-licensing.md`.
- Upstream: MongoDB Compass, <https://github.com/mongodb-js/compass>, package `packages/compass-web`, commit
  `f39797b8a7173585cb637e9bdea9c1bce0ee1299`. Copyright (c) MongoDB, Inc.
- Status: no Compass code is committed. `web/compass-island/build-compass-web.sh` builds the `compass-web` bundle from upstream at the
  pinned commit with `web/compass-island/compass-web.patch`; the bundle (git-ignored) is only in an image built with `BUILD_COMPASS=1`.
  The directories hold the proxy, the page, the loader and that script. They depend on
  the Apache-2.0 crates and packages of this repository, never the other way round (`crates/api` mounts the route; `web/src/pages/Compass.svelte`
  loads the page).

## Dependencies

The full lists are generated from the lockfiles (not committed by hand):

- Rust crates: `cargo about generate` (needs `cargo-about`)
- npm packages: `npx license-checker --production --summary` in `web/`

`scripts/third-party-licenses.sh` runs both and prints the results.
