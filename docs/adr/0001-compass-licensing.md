# ADR 0001: Compass Online and licensing

Status: accepted for the flagged, work-in-progress feature; **open** for enabling it in production. Not legal advice.

## Context

We want a Compass Online page: MongoDB Compass in the browser, running against the playground's sandbox with every existing
limit enforced and the connection string never exposed. Compass (`@mongodb-js/compass-web`) is licensed under the SSPL v1.
This repository is Apache-2.0 and public.

SSPL section 13 says that if you offer the functionality of the Program to third parties as a service, you must release the
Service Source Code (the Program plus the software used to run the service) under the SSPL. MongoDB's FAQ does not say whether
embedding SSPL client code in a hosted application triggers it. Section 5 says an aggregate of separate programs does not
extend the licence to the other parts.

## Decision

1. The **whole Compass Online feature is SSPL-1.0**, and nothing else is: `crates/compass` (the server-side filtering proxy) and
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

Putting the feature's own code under the SSPL is the conservative reading of section 13 for that code. It does **not** settle
whether section 13 also reaches the rest of the service stack (the Apache-2.0 API and web app that run beside it). Until
that is known, the flag stays off in production (`feature_compass = false` is the Terraform default).

**Gate:** before `FEATURE_COMPASS` is turned on in production, get a go/no-go from MongoDB legal or open-source counsel, ideally an
explicit permission. If section 13 applies to the whole stack, the options are to publish the service stack under the SSPL
(relicense everything; a single author makes that possible), or to drop Compass and build a Compass-like Svelte UI on the existing
API.

## Not done yet

The Compass interface itself (`@mongodb-js/compass-web`) is not embedded. It is hard-wired to Atlas Cloud (an `orgId`/`projectId`
and Atlas's own multiplexed WebSocket), so embedding needs a spike to replace its connection storage and transport with this
proxy's WebSocket, modelled on `compass-web/sandbox`. Until then the page shows a connection check of the proxy.
