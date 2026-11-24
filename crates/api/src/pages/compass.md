---
title: MongoDB Compass Online (limited) | MongoDB Playground
description: Limited version: MongoDB Compass in the browser, running against the playground sandbox.
---

# MongoDB Compass Online

**Limited version.** MongoDB Compass, running in the page against a throwaway sandbox database, through a filtering proxy
(`GET /api/v1/compass/ws`, a WebSocket that tunnels MongoDB wire-protocol connections). The interface is only present when
the deployment was built with it. It is shown only when the deployment turns the feature on
(`limits.features.compass`). Agents: there is no MCP tool for it; use `run_query` and the REST API. A **Reset sandbox**
button on the page deletes everything created in the sandbox and starts again.

For the full experience, with your own databases and every feature, download the free
[MongoDB Compass desktop app](https://www.mongodb.com/try/download/compass).

## What you can do

- Browse, filter, insert, edit and delete documents (Documents tab).
- Build and run aggregation pipelines (Aggregations tab).
- Create and drop indexes (Indexes tab), and use Explain Plan from the query bars.
- Create collections in the one database, `playground`.

## Limits

- {{maxCollections}} collections and {{maxDocs}} documents in each
- {{maxIndexes}} indexes per collection besides `_id`, {{maxTimeSeconds}} s per operation
- Replies up to 48 MB, 600 commands per minute
- A session lasts at most **30 minutes**, and ends after **5 minutes without a command** (Compass's background heartbeats do
  not count); the page shows a countdown, and a page refresh keeps the session and its clock. Its data is deleted when it ends
- Everything is public and ephemeral: do not put secrets or personal data in it

## Not available here

- **Saving and sharing.** A sandbox session cannot be saved or shared: there are no share links, and Compass's saved queries and
  saved aggregations are turned off. A page refresh keeps your sandbox (Compass reconnects and reopens where you were), but everything
  is deleted when the session ends, when you press Reset, or about two minutes after you close the tab, and it is not carried
  over to the MongoDB Playground. To keep or share work, use the MongoDB Playground directly
  ({{origin}}/): Share gives a link and Export gives a mongosh script.
- **Atlas Search and Vector Search** (search indexes, `$search`, `$vectorSearch`): not available in this online version.
  Try them in the MongoDB Playground directly ({{origin}}/), or with `POST /api/v1/run`.
- The Schema, Validation and Global Writes tabs, the embedded shell, import and export, and the AI features
- Other connections or databases: there is one fixed connection and one database
- `$where`, `$function`, `$out`, `$merge`, admin commands, cross-database references and transactions
- Views, capped and time-series collections, change streams, and storage statistics (shown as N/A)

## Usage counts

Anonymous counts are kept to see how this is used: how long a session lasted, how many commands it ran, why it ended and how
many were refused (by kind), plus page views, resets and clicks on the notes and the desktop app link. Never your documents,
queries or connection details.

## How the connection works

The browser talks to a filtering proxy on the server, never to MongoDB. The proxy checks every command against the limits
above and runs it on a throwaway database. The real MongoDB connection string stays on the server and is never sent to the
browser: the connection shown in Compass is a placeholder.

## Licence

The MongoDB Compass Online code (the page and its server-side proxy) is licensed under the SSPL v1; Compass is © MongoDB, Inc.
The rest of MongoDB Playground is Apache-2.0. See THIRD_PARTY_LICENSES.md in the
[repository](https://github.com/desteves/mongodb-playground).
