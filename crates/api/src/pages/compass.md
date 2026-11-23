---
title: Compass Online (work in progress) | MongoDB Playground
description: Work in progress: MongoDB Compass in the browser, running against the playground sandbox. Not available yet.
---

# Compass Online

**Work in progress.** This page is a placeholder. It does not connect to any database yet, and there is no API, MCP
tool or endpoint for it. What it will do may change. It is shown only when the deployment turns the feature on
(`limits.features.compass`).

MongoDB Compass, the GUI for MongoDB, in your browser, running against the same throwaway sandbox as the playground.

## What will apply

Compass will run under every limit the playground has today, enforced on the server:

- {{maxCollections}} collections and {{maxDocs}} documents each
- {{maxTimeSeconds}} s per operation, {{maxIndexes}} indexes plus 1 Atlas Search and 1 Vector Search index per collection
- No server-side JavaScript (`$where`, `$function`), no `$out` or `$merge`, no admin commands, no other databases
- Your data lives in a throwaway database that is dropped when the session ends
- The MongoDB connection string stays on the server and is never sent to your browser

## Licence

Compass is © MongoDB, Inc. and licensed under the SSPL v1. The rest of MongoDB Playground is Apache-2.0. See
THIRD_PARTY_LICENSES.md in the [repository](https://github.com/desteves/mongodb-playground).
