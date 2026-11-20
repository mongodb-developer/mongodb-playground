# ADR 0001: Compass Online and licensing

Status: accepted for milestone 1 (placeholder); **open** for enabling Compass code in production. Not legal advice.

## Context

We want a Compass Online page: MongoDB Compass in the browser, running against the playground's sandbox with every existing
limit enforced and the connection string never exposed. Compass (`@mongodb-js/compass-web`) is licensed under the SSPL v1.
This repository is Apache-2.0 and public.

SSPL section 13 says that if you offer the functionality of the Program to third parties as a service, you must release the
Service Source Code (the Program plus the software used to run the service) under the SSPL. MongoDB's FAQ does not say whether
embedding SSPL client code in a hosted application triggers it. Section 5 says an aggregate of separate programs does not extend
the licence to the other parts.

## Decision

1. Keep the repository Apache-2.0.
2. Isolate all Compass code in `web/compass-island/`, with its own SSPL `LICENSE` and a `NOTICE` naming the upstream commit.
3. Load it only through a dynamic import so it is a separate chunk, and talk to it only through `mount()`.
4. Never copy Compass code into files outside that directory; `scripts/check-compass-isolation.sh` checks this in CI.
5. Say so on the page, in the README and in `THIRD_PARTY_LICENSES.md`.

## Consequences and the open question

Isolation keeps attribution and upstream updates clean and makes the SSPL boundary auditable. It does **not** by itself settle
whether section 13 reaches the hosted service. Milestone 1 contains no Compass code, so it is unaffected.

**Gate:** before any Compass code is enabled in production (merging it behind the flag is fine), get a go/no-go from MongoDB
legal or open-source counsel, ideally an explicit permission. If section 13 applies, the options are to publish the service stack
under the SSPL, or to drop the Compass code and build a Compass-like Svelte UI on the existing API.
