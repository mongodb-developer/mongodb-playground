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

On 2026-12-16 the project owner reported that Legal gave the green light to move forward with the Compass feature and to keep it
under the SSPL-1.0, as decided above: the feature's code stays SSPL-1.0 in `crates/compass` and `web/compass-island`, and the rest of
the repository stays Apache-2.0. The response itself is not stored in this repository. Add its reference (ticket or email date) and
any conditions Legal attached here, and make the code and the page honour them, before enabling the feature in production:

- Reference: _to be added_
- Conditions: _to be added (none known)_

If Legal's answer ever changes, or the structure does (for example Compass code leaves its two directories), this decision is
reopened. The options then are those that were on the table: publish the whole service stack under the SSPL, or drop Compass and
build a Compass-like Svelte UI on the existing API.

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
