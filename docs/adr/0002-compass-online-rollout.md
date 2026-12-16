# ADR 0002: Turning MongoDB Compass Online on

Status: proposed. Read `0001-compass-licensing.md` first: Legal's go-ahead (2026-12-16) is recorded there; the other gates below still apply.

MongoDB Compass Online is a limited version, off by default everywhere. This is the order to switch it on, what each step
changes, what to check, and how to switch it off again.

## Before anything is enabled outside a laptop

- [x] The SSPL section 13 question in ADR 0001 is answered: Legal says section 13 does not apply, the isolation is fine and no
  further approval is needed (2026-12-16). Add the reference to Legal's reply in ADR 0001.
- [ ] A person has attacked the proxy by hand (`crates/compass`: `wire.rs`, `mux.rs`, `filter.rs`). The fuzz and property
  tests (`src/fuzz_tests.rs`, `tests/deep_nesting.rs`) are a floor, not a review.
- [ ] `scripts/test-with-atlas-local.sh`, `FEATURE_COMPASS=1 scripts/e2e.sh --project=desktop`, `scripts/e2e.sh --project=desktop`,
  `FEATURE_COMPASS=1 scripts/e2e.sh --project=mobile` and the expiry spec (see `docs/todo.md`) pass on the commit you ship.
- [ ] The image builds with `--build-arg BUILD_COMPASS=1` (Cloud Build substitution `_BUILD_COMPASS`), and `licence-check` passes.

## What the switches do

| Switch | Where | Effect |
|---|---|---|
| `feature_compass = true` | Terraform root variable | sets `FEATURE_COMPASS=1` on Cloud Run, and creates the proxy's own Atlas user `pg-compass`, its custom role and the secret `mongodb-compass-uri` (env `MONGODB_COMPASS_URI`) |
| `_BUILD_COMPASS=1` | Cloud Build substitution | builds the Compass bundle into the image; without it the page says the interface is not built in |
| `COMPASS_IDLE_SECS`, `COMPASS_MAX_SESSION_SECS`, `COMPASS_GRACE_SECS` | env, tests only | shorten the session clocks; do not set them in production (defaults 300, 1800, 120) |

The flag and the bundle are independent on purpose: the flag with no bundle gives the page and the proxy check but no Compass
code; the bundle with no flag ships files nobody can reach.

## Order

1. **Dev** (local or a throwaway project): `FEATURE_COMPASS=1`, bundle built, `scripts/dev.sh`. Already how it is used.
2. **Staging**, if there is one: set `feature_compass = true`, run `scripts/tf.sh plan` and read it. Expect: a custom role, a database
   user, a secret and its version, one new env var on the service. Nothing else. Apply, then deploy an image built with
   `_BUILD_COMPASS=1`.
   - Verify the custom role first (the `VERIFY` note in `infra/modules/atlas/main.tf`): in a session create a collection, add an
     index, insert, then press Reset; the database must be dropped. If Atlas rejects the empty database/collection names in the
     role, list databases explicitly or fall back to the runner's roles for staging only.
   - `curl -s $URL/api/v1/limits` shows `features.compass: true`; `/api/v1/compass/ws` answers 400 to a plain GET (not 404).
   - Run the browser tests against it, and the smoke test's credential check.
3. **Production**: same change. Watch the first sessions (below). Announce nothing until a day of normal numbers.

## What to watch

The usage events (README, "MongoDB Compass Online usage stats") are the dashboard:

- `compass_busy` (no free slot; the limit is 20 sessions): rising means raise `MAX_SESSIONS` or the instance count.
- `compass_session` by `errCode`: mostly `closed`/`idle`; a lot of `expired` means refreshes are failing to resume.
- `detail.limit`, `detail.forbidden`, `detail.search`: how often the limits and the search pointer are hit.
- Leftover `pgc_*` databases on the cluster. The sweep job drops them after an hour; more than a handful older than that
  means sessions are not ending cleanly.
- Cloud Run: memory and CPU per instance (a Compass session holds a WebSocket and a database).

## Switching it off

- **Fastest, no deploy:** set `feature_compass = false` and apply. The service stops serving `/compass` and the WebSocket (both
  404) on the next revision; the sidebar entry disappears. Running sessions end with the old revision.
- That also destroys the `pg-compass` user, role and secret. Anything still pointing at them fails closed.
- Stop shipping the bundle with `_BUILD_COMPASS=0` on the next build.
- If the filter is ever found to be bypassable: turn it off first, then fix. There is no partial mode.
