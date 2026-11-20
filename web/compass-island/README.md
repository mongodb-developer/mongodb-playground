# compass-island

> **Work in progress.** Nothing here connects to MongoDB yet. Behind the `FEATURE_COMPASS` flag.

This directory is the **only place** MongoDB Compass (SSPL-1.0) code may live in this repository. Everything else is Apache-2.0.

Rules:

1. No Compass code is copied or pasted into files outside this directory.
2. The app talks to the island only through `mount(el, opts)` in `index.ts`, and the island talks to the server only through
   documented HTTP/WebSocket endpoints.
3. The island is loaded with a dynamic `import()` by `src/pages/Compass.svelte`, so it is a lazy chunk and never in the main bundle.
4. Keep `LICENSE` and `NOTICE` here, and update the tracked upstream commit in `NOTICE` and `../../THIRD_PARTY_LICENSES.md` when it changes.
5. The MongoDB connection string never reaches this code. The browser gets an opaque session token only.

See `docs/adr/0001-compass-licensing.md` for why, and for the open licensing question that must be answered before this is
enabled in production.
