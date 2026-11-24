# compass-island

> **A limited version.** Behind the `FEATURE_COMPASS` flag. The Compass interface is built from upstream on demand, never committed.

This directory and `crates/compass` (the server half) hold **all** the code for MongoDB Compass Online, and it is **SSPL-1.0**. Everything
else in the repository is Apache-2.0.

What is here: `CompassPage.svelte` (the page), `compass.ts` (loads the Compass bundle into it and saves the one sandbox
connection), `proxy.ts` and `wire.ts` (a small client of the proxy's WebSocket, to check the path end to end), `index.ts` (the
`mount()` entry point), and `build-compass-web.sh` with `compass-web.patch` (builds MongoDB Compass's `compass-web` at the commit
pinned in `NOTICE`).

Build the bundle (Node >= 24.22, git, network; a few minutes the first time) into the git-ignored `web/public/compass-web/`, then
build the web app so it lands in `web/dist`:

```bash
web/compass-island/build-compass-web.sh web/public/compass-web "$TMPDIR/compass-work" && (cd web && npm run build)
```

The page has a **Reset sandbox** button (it reloads, which drops the session database) and a collapsible notes section on what is
available, the limits and what is not supported; keep it in step with `crates/api/src/pages/compass.md`.

Without the bundle the page says the Compass interface is not built into the deployment and still checks the proxy. The Docker
image only includes it when built with `--build-arg BUILD_COMPASS=1` (Cloud Build: substitution `_BUILD_COMPASS`, default `0`).
The patch makes Compass use this server's WebSocket, one fixed connection, no AI or Atlas features, and only the Documents,
Aggregations and Indexes tabs (Schema, Validation and Global Writes need commands the proxy refuses).

Rules:

1. Every source file starts with `SPDX-License-Identifier: SSPL-1.0`.
2. No Compass code is copied or pasted into files outside this directory and `crates/compass`.
3. The app talks to the island only through `mount(el, opts)` in `index.ts`, loaded with a dynamic `import()` by
   `src/pages/Compass.svelte` (the one file that may import it), so it is a lazy chunk and never in the main bundle.
4. Keep `LICENSE` and `NOTICE` here, and update the tracked upstream commit in `NOTICE` and `../../THIRD_PARTY_LICENSES.md` when it changes.
5. The MongoDB connection string never reaches this code. The browser gets the proxy's answers only.

Run `../../scripts/check-compass-isolation.sh` to check these rules. See `../../docs/adr/0001-compass-licensing.md` for why.
