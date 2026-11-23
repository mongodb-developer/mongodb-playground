# compass-island

> **Work in progress.** Behind the `FEATURE_COMPASS` flag. The Compass interface is not here yet.

This directory and `crates/compass` (the server half) hold **all** the code for Compass Online, and it is **SSPL-1.0**. Everything
else in the repository is Apache-2.0.

What is here: `CompassPage.svelte` (the page), `proxy.ts` and `wire.ts` (a small client of the proxy's WebSocket, to check the
path end to end), and `index.ts` (the `mount()` entry point).

Rules:

1. Every source file starts with `SPDX-License-Identifier: SSPL-1.0`.
2. No Compass code is copied or pasted into files outside this directory and `crates/compass`.
3. The app talks to the island only through `mount(el, opts)` in `index.ts`, loaded with a dynamic `import()` by
   `src/pages/Compass.svelte` (the one file that may import it), so it is a lazy chunk and never in the main bundle.
4. Keep `LICENSE` and `NOTICE` here, and update the tracked upstream commit in `NOTICE` and `../../THIRD_PARTY_LICENSES.md` when it changes.
5. The MongoDB connection string never reaches this code. The browser gets the proxy's answers only.

Run `../../scripts/check-compass-isolation.sh` to check these rules. See `../../docs/adr/0001-compass-licensing.md` for why.
