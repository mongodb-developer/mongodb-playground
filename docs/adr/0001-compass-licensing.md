# ADR 0001: MongoDB Compass Online and licensing

Status: accepted. Legal gave the go-ahead on 2026-12-16 to move forward with the feature kept under the SSPL-1.0 (see "Legal outcome"). Enabling it in production still depends on the other gates in `0002-compass-online-rollout.md`. Not legal advice.

## Context

We want a MongoDB Compass Online page: MongoDB Compass in the browser, running against the playground's sandbox with every existing
limit enforced and the connection string never exposed. Compass (`@mongodb-js/compass-web`) is licensed under the SSPL v1.
This repository is Apache-2.0 and public.

SSPL section 13 says that if you offer the functionality of the Program to third parties as a service, you must release the
Service Source Code (the Program plus the software used to run the service) under the SSPL. MongoDB's FAQ does not say whether
embedding SSPL client code in a hosted application triggers it. Section 5 says an aggregate of separate programs does not
extend the licence to the other parts.

## Decision

1. The **whole MongoDB Compass Online feature is SSPL-1.0**, and nothing else is: `crates/compass` (the server-side filtering proxy) and
   `web/compass-island` (the page). The repository stays Apache-2.0 otherwise. This puts the code that offers Compass as a service
   under the licence that governs it, instead of arguing that the service falls outside section 13.
2. Each of the two directories has its own SSPL `LICENSE`, a `NOTICE` naming the upstream commit, and an SPDX header on every
   source file.
3. The dependency runs one way: `crates/compass` uses the Apache-2.0 `playground-core`; `crates/api` mounts the route (only
   while `FEATURE_COMPASS` is on); `web/src/pages/Compass.svelte` loads the island lazily. Nothing else may reference either.
4. `scripts/check-compass-isolation.sh` enforces 1-3. Cloud Build runs it as the first step and blocks the image build when it
   fails; the pre-commit hook runs it when Compass files change.
5. Say so on the page, in the README and in `THIRD_PARTY_LICENSES.md`.

## Consequences and the open question

Putting the feature's own code under the SSPL is the conservative reading of section 13 for that code. It does not by itself settle
whether section 13 also reaches the rest of the service stack, so the flag stayed off in production (`feature_compass = false` is the
Terraform default) until Legal had answered.

## Legal outcome

Legal answered the four questions in the request on 2026-12-16 (relayed by the project owner; the original message is not stored in
this repository):

1. *Does SSPL section 13 apply when a public service serves the unmodified `compass-web` bundle and runs the filtering proxy and
   sandbox database behind it, and would that put the service stack under the SSPL?* "MongoDB is not bound by its own SSPL terms so
   section 13 doesn't apply."
2. *If it applied, could we get written permission or an exception?* "As above, section 13 doesn't apply."
3. *Is the isolation (the feature's code in `crates/compass` and `web/compass-island`, SSPL-1.0; the rest Apache-2.0) enough, or is a
   different structure, such as a separate repository, needed?* "Yes, the current structure is fine and you don't need a separate
   repository."
4. *Is any extra approval needed beyond this review?* "No further approval from Legal is needed on this point."

So the decision above stands: Compass Online stays SSPL-1.0 in its two directories, the rest of the repository stays Apache-2.0,
and no separate repository, relicensing or exception is needed. No conditions were attached.

Two notes for whoever reads this later. The answer to question 1 rests on the service being run by MongoDB, which is the licensor and so
is not bound by section 13; if this service were ever run by someone else, ask again. And the written reply itself should be kept with
the project's records: add its reference (ticket or email date) here.

- Reference: _to be added_

## Embedding Compass

`@mongodb-js/compass-web` is built from upstream, not vendored: `web/compass-island/build-compass-web.sh` fetches the commit pinned
in `NOTICE`, applies `compass-web.patch` and builds the bundle. Compass tunnels its driver connections over one WebSocket in a
simple framing (`packages/compass-web/src/multiplex-link.ts`), which `crates/compass` speaks, so the proxy needed no change to Compass's
transport. The patch changes the WebSocket address to this server's, fixes one saved connection, turns off AI and Atlas features
and drops the one utility worker (the AI assistant), so the Content Security Policy stays as it is. The bundle is git-ignored and
only built into an image with `--build-arg BUILD_COMPASS=1`, so a default build ships no Compass code.

The patch also removes the collection tabs that need commands the proxy refuses: Schema, Validation (`collMod`) and Global Writes. What
remains is Documents, Aggregations and Indexes (with Explain Plan from the query bars); the embedded shell and Atlas search indexes
are off by preference. Compass's Data Modeling sidebar entry is still there and is untested.

Still open: the production gates in `0002-compass-online-rollout.md`.
