---
title: MongoDB Compass Online (work in progress) | MongoDB Playground
description: Work in progress: MongoDB Compass in the browser, running against the playground sandbox.
---

# MongoDB Compass Online

**Work in progress.** MongoDB Compass, running in the page against a throwaway sandbox database, through a filtering proxy
(`GET /api/v1/compass/ws`, a WebSocket that tunnels MongoDB wire-protocol connections). The interface is only present when
the deployment was built with it; what it does may change. It is shown only when the deployment turns the feature on
(`limits.features.compass`). Agents: there is no MCP tool for it; use `run_query` and the REST API.

MongoDB Compass, the GUI for MongoDB, in your browser, running against the same throwaway sandbox as the playground.

## What will apply

Compass will run under every limit the playground has today, enforced on the server:

- {{maxCollections}} collections and {{maxDocs}} documents each
- {{maxTimeSeconds}} s per operation, {{maxIndexes}} indexes plus 1 Atlas Search and 1 Vector Search index per collection
- No server-side JavaScript (`$where`, `$function`), no `$out` or `$merge`, no admin commands, no other databases
- Your data lives in a throwaway database that is dropped when the session ends (after at most 8 minutes)
- The MongoDB connection string stays on the server and is never sent to your browser

## Licence

The MongoDB Compass Online code (the page and its server-side proxy) is licensed under the SSPL v1; Compass is © MongoDB, Inc.
The rest of MongoDB Playground is Apache-2.0. See THIRD_PARTY_LICENSES.md in the
[repository](https://github.com/desteves/mongodb-playground).
