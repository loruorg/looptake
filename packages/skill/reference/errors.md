# Errors, retries and the two polling flows

Every failure has the same shape:

```json
{ "success": false, "error": { "type": "conflict", "message": "The post is already publishing." } }
```

`type` is stable, machine-readable and never localised. **Branch on `type`.** `message` is written
for a human and may be reworded in any release.

The status and the body are a function of the error **kind**, never of its cause. That is why every
authentication failure — missing key, malformed key, revoked key, expired key — collapses into a
single `unauthorized`: a client can act on the kind, and nobody can use the difference between two
messages to enumerate accounts. Do not try to infer which part was wrong from the wording.

## The ten types

<!-- generated:error-facts -->

| Status | Type | Means | Do |
| --- | --- | --- | --- |
| 400 | `invalid_input` | The request body or query failed validation. | Read `error.message`, fix the field it names, and send the request again. Retrying unchanged will fail identically. |
| 401 | `unauthorized` | No key, an unreadable key, or a key that is no longer valid. | Check the Authorization header. The message does not say which part was wrong. |
| 403 | `forbidden_scope` | The key is valid but does not carry the scope this endpoint requires. | Issue a key with the scope named in the message. Scopes cannot be added to an existing key. |
| 403 | `email_unverified` | No owner of the team has verified their email address, so no request that runs a model or a render can start: Lab runs, writers and advisers, generations, Elements made or checked by a model, apps, production stages and takes, influencers and videos. Only on Looptake Cloud; a self-hosted server without mail counts every address as verified. | The team owner opens the link in the verification email, or sends a new one with POST /api/session/verify-email/resend, then sends the request again. Nothing was reserved. |
| 404 | `not_found` | No resource with that id inside the team the key belongs to. | Check the id and the workspace. A resource in another team is a 404. |
| 409 | `conflict` | The resource is not in a state that allows this call, or an idempotency key was replayed with a different body. | Read the current state, then retry if the state allows it. |
| 402 | `usage_limit_reached` | This period's usage cannot cover the job, or, with billing off, a spend cap would be passed. Nothing is reserved and nothing is queued. | Use your own provider keys, upgrade the plan, or wait for the reset. GET /usage shows the period end. Retrying sooner returns the same error. |
| 429 | `quota_exceeded` | A team limit is reached: saved posts, automations or content pieces this month, connected accounts or workspaces. The limits are the same for every team. | Wait for the month to roll over, or free a workspace or account. Retrying sooner returns the same error. |
| 429 | `rate_limited` | Too many requests in the sliding window for this endpoint group. | Wait for the number of seconds in `Retry-After`, then retry. `X-RateLimit-Reset` carries the same moment as a timestamp. |
| 500 | `internal_error` | Something failed on our side. | Retry with backoff. If the call uses the plan, send the same `Idempotency-Key` so a partial success is not repeated. |

**Calls that can answer `402 usage_limit_reached`** — the only calls that use the plan:

- `POST /generations` — per language-model call
- `POST /videos` — per AI still
- `POST /remix` — per AI still
- `POST /clips` — per minute of source video
- `POST /videos/bulk` — per AI still
- `POST /videos/{id}/edit` — per AI still
- `POST /generations/{id}/variants` — per language-model call
- `POST /automations/{id}/generate` — per language-model call
- `POST /automations/{id}/extend` — per language-model call
- `POST /influencers` — per influencer
- `POST /influencers/{id}/videos` — per second of video
- `POST /content/character-swap` — per render
- `POST /content/green-screen-mobile` — per render
- `POST /content/clone-video` — per render
- `POST /content/talking-head` — per render
- `POST /content/talking-head-green-screen` — per render
- `POST /content/interview` — per render
- `POST /content/product-spokesperson` — per render
- `POST /content/grid-video` — per render
- `POST /content/listicle` — per render
- `POST /content/ask-me-anything` — per render
- `POST /content/ranking` — per render
- `POST /content/split-screen` — per render
- `POST /content/fade-in-video` — per render
- `POST /content/hook-demo` — per render
- `POST /brand/analyze` — per language-model call
- `POST /lab/runs` — per job, at the provider’s price
- `POST /lab/items/{id}/finish` — per job, at the provider’s price
- `POST /lab/advise` — per language-model call
- `POST /lab/compose` — per language-model call
- `POST /lab/brief` — per language-model call
- `POST /lab/chains` — per step, at the provider’s price
- `POST /apps/{id}/runs` — per step, at the provider’s price
- `POST /looks/from-image` — per language-model call
- `POST /elements/from-prompt` — per language-model call
- `POST /elements/from-photos` — per language-model call
- `POST /elements/from-product` — per language-model call
- `POST /elements/from-script` — per language-model call
- `POST /elements/{id}/check` — per language-model call
- `POST /elements/from-builder` — per job, at the provider’s price
- `POST /elements/{id}/sheet` — per job, at the provider’s price
- `POST /elements/{id}/voice/preview` — per job, at the provider’s price
- `POST /productions` — per language-model call
- `POST /productions/{id}/stages/{stage}/run` — per take or language-model call, at the provider’s price
- `POST /productions/{id}/stages/{stage}/approve` — per take or language-model call, at the provider’s price
- `POST /productions/{id}/takes` — per take, at the provider’s price

Every other endpoint is free. Publishing is free. When the month is used up, use your own provider keys, upgrade, or wait for the reset.

**Calls that honour `Idempotency-Key`.** Send one on every request in this list; a retry without one is a second charge or a second post:

`POST /videos`, `POST /remix`, `POST /clips`, `POST /videos/bulk`, `POST /videos/{id}/edit`, `POST /posts`, `POST /posts/import`, `POST /automations/{id}/launch`, `POST /influencers`, `POST /influencers/{id}/videos`, `POST /content/character-swap`, `POST /content/green-screen-mobile`, `POST /content/clone-video`, `POST /content/talking-head`, `POST /content/talking-head-green-screen`, `POST /content/interview`, `POST /content/product-spokesperson`, `POST /content/grid-video`, `POST /content/listicle`, `POST /content/ask-me-anything`, `POST /content/ranking`, `POST /content/split-screen`, `POST /content/fade-in-video`, `POST /content/hook-demo`, `POST /lab/runs`, `POST /lab/items/{id}/finish`, `POST /lab/chains`, `POST /apps/{id}/runs`, `POST /elements/from-builder`, `POST /elements/{id}/sheet`, `POST /elements/{id}/voice/preview`, `POST /productions`, `POST /productions/{id}/stages/{stage}/run`, `POST /productions/{id}/stages/{stage}/approve`, `POST /productions/{id}/takes`

**Calls that answer `202` and must be polled** — the response carries `statusUrl`:

`POST /videos`, `POST /remix`, `POST /clips`, `POST /videos/bulk`, `POST /videos/{id}/edit`, `POST /automations/{id}/generate`, `POST /automations/{id}/extend`, `POST /influencers/{id}/videos`, `POST /content/character-swap`, `POST /content/green-screen-mobile`, `POST /content/clone-video`, `POST /content/talking-head`, `POST /content/talking-head-green-screen`, `POST /content/interview`, `POST /content/product-spokesperson`, `POST /content/grid-video`, `POST /content/listicle`, `POST /content/ask-me-anything`, `POST /content/ranking`, `POST /content/split-screen`, `POST /content/fade-in-video`, `POST /content/hook-demo`, `POST /brand/analyze`, `POST /lab/runs`, `POST /lab/items/{id}/finish`, `POST /lab/chains`, `POST /apps/{id}/runs`, `POST /elements/from-product`, `POST /elements/from-builder`, `POST /elements/{id}/sheet`, `POST /elements/{id}/voice/preview`, `POST /productions/{id}/stages/{stage}/run`, `POST /productions/{id}/stages/{stage}/approve`, `POST /productions/{id}/takes`, `POST /productions/{id}/publish`

**Calls that document a `409 conflict` as normal behaviour** — a state check, not a bug:

- `POST /workspaces/{id}/archive` — Archiving the default workspace is `409` while another workspace is live. Set a new default first with POST /workspaces/{id}/default.
- `POST /workspaces/{id}/restore` — A workspace that is not archived is `409`.
- `POST /workspaces/{id}/default` — An archived workspace is `409`. Restore it first.
- `POST /videos/{id}/edit` — The video must be `ready`, else `409`. Clips cannot be edited.
- `POST /generations/{id}/accept` — A withheld suggestion is `409 conflict` and uses no quota. POST /posts with its `suggestionId` is refused the same way.
- `POST /posts` — Honours `Idempotency-Key`. Same key and body replays the response; same key with a different body is 409.
- `PATCH /posts/{id}` — Edits the caption, hashtags, `perPlatform` text or declarations and keeps the post id. Allowed while the post is `draft`, `queued` or `scheduled` and no target has started; otherwise 409.
- `DELETE /posts/{id}` — Allowed while the post is `draft`, `queued` or `scheduled` and no target has started; otherwise 409.
- `POST /posts/{id}/approve` — A post with `approval: null` is 409 `conflict`.
- `POST /posts/{id}/reschedule` — Changes the publish time and keeps the post id. Allowed while the post is `draft`, `queued` or `scheduled`; otherwise 409.
- `POST /posts/{id}/publish` — A post that is not a draft is 409 `conflict`, so a second call is safe.
- `PATCH /automations/{id}` — Allowed only in `draft`; otherwise 409. Fields replace their stored objects. An unknown field is a 400.
- `POST /automations/{id}/launch` — Only from `review`; otherwise 409 `conflict`.
- `POST /automations/{id}/pause` — Only from `launched`; otherwise 409.
- `POST /automations/{id}/resume` — Only from `paused`; otherwise 409. Two concurrent resumes shift once.
- `POST /influencers/{id}/consent` — Appends a consent decision. `attest` needs a statement and an artefact; `withdraw` and `refuse` need only a statement. After a withdrawal or refusal, new videos, studio renders with `influencerId`, posts as the influencer, and creating or launching its automations return 409. Consent can be attested again later.
- `POST /assets/{id}/share` — 409 for a font.
- `GET /content/{id}/download` — Returns a short-lived signed URL. If the media does not exist yet, starts the render and returns 409. Poll until 200.
- `POST /webhooks` — A second endpoint with the same URL is 409.
- `PATCH /webhooks/{id}` — Changing to a URL the team already uses is `409`.
- `POST /providers` — A label the owner already uses is 409.
- `POST /providers/{id}/models` — A slug another connection uses is 409.
- `POST /lab/items/{id}/finish` — 409 when the item has not succeeded, or already ran at the tier asked for.
- `PATCH /lab/items/{id}` — 409 when the item has not succeeded: a queued, running or failed take has no file to like or download.
- `POST /lab/items/{id}/share` — 409 when the item has not succeeded.
- `POST /apps/{id}/runs` — 409 when this instance serves no model for a step; GET /apps/{id} says which.
- `POST /elements` — 409 when the workspace has the handle already.
- `POST /elements/resolve` — 409 when a mentioned element is a real person’s likeness whose consent was withdrawn.
- `POST /elements/{id}/images` — 409 when the take has not succeeded.
- `POST /elements/{id}/consent` — 409 for an element that is not a real person’s likeness.
- `POST /elements/{id}/check` — 409 when the element has no pictures.
- `POST /elements/{id}/voice/preview` — 409 when the element has no voice.
- `PATCH /productions/{id}` — Send the `revision` you read; 409 when the production changed since. An edited script marks the cast and every later stage that ran stale; an edited storyboard marks the storyboard and later stages stale, and running the storyboard again makes new frames only for the shots whose prompts changed. The script and the storyboard cannot change while a stage runs.
- `DELETE /productions/{id}` — Its takes stay in the Lab history and its posts stay scheduled. 409 while a stage runs: cancel it first.
- `POST /productions/{id}/stages/{stage}/run` — 409 while another stage runs, or when an earlier stage is not done.

<!-- /generated:error-facts -->

## What actually causes each one

### `400 invalid_input`

The request never reached any business logic. In practice it is one of:

- A required field is missing — `name` on a workspace, `script` on a talking head, `days` on an
  extend, `from`/`to` on `GET /calendar` (both are required; an unbounded calendar is rejected).
- A value is outside its set — a `format` that is not one of the published ids, a `count` above 10 on
  `POST /generations`, a `sort` column that does not exist.
- `scheduledTime` is in the past, is not ISO 8601, or is missing while `schedule` is `scheduled`.
- `timezone` is not an IANA zone (`Europe/Lisbon`, not `WEST` and not `+01:00`).
- `selectedAccounts` is empty, its `vicevox` list is empty, or it has a key other than `vicevox`.
  Every account is connected through ViceVox; put its id under `vicevox`.
- A caption is longer than ViceVox allows. The API validates the limit **before** accepting the
  post, so this arrives as a 400 rather than as a failed target three hours later.
- `POST /assets` was given a URL that is not publicly reachable or does not resolve to a supported
  media type.
- `ownerType: "influencer"` without an `influencerId`.

**Do:** read `error.message`, fix the field it names, resend. Retrying unchanged fails identically.
Never retry a 400 in a loop.

### `401 unauthorized`

No key, an unreadable key, or a key that is no longer valid. Check that the header is present and
spelled `Authorization: Bearer lt_live_…` (or `X-API-Key`), that the value is not the empty
expansion of an unset environment variable, and that a `lt_test_` key is not being pointed at a
live expectation.

**Do:** stop. Ask the user for a key. Do not retry, and do not try a second key you were not given.

### `403 forbidden_scope`

The key is valid; it does not carry the scope this endpoint requires. The scope is checked *before*
the resource is looked up — deliberately, so a narrow key cannot use 404-vs-403 to discover which
ids exist in a workspace it may not read.

**Do:** tell the user which scope is missing (the message names it) and that scopes cannot be added
to an existing key — they have to issue a new one. Then stop attempting that branch of the work;
plan the rest around what `GET /me` said the key can do.

### `404 not_found`

No resource with that id **inside the team the key belongs to**. A resource in another team is a
404, not a 403.

**Do:** check the id and the workspace. If you are passing `workspaceId`, confirm it against
`GET /workspaces`. Ids are prefixed (`ws_`, `gen_`, `cnt_`, `post_`, `auto_`, `inf_`, `vid_`,
`acc_`, `ast_`, `wh_`), so a `cnt_` id sent where a `gen_` id belongs is a 404 you can catch
before the call.

### `409 conflict`

The resource is not in a state that allows this call, or an `Idempotency-Key` was replayed with a
different body. This is a normal, expected answer in five places:

- `DELETE /posts/{id}` on a post that is not `scheduled`. Once it is `publishing` the ViceVox call
  is already in flight; there is nothing left to cancel.
- `PATCH /automations/{id}` on an automation that is not `draft`. Cancel and create a new one.
- `POST /automations/{id}/launch` on an automation that is not in `review`.
- `GET /content/{id}/download` when the media does not exist yet — see below, this one is a
  *success* in disguise.
- Any idempotent POST replayed with a changed body under the same key.

**Do:** read the current state (`GET` the resource) and decide from there. Never retry a 409 with
the same body unless it is the download flow.

### `402 usage_limit_reached`

What is left of the team's month cannot cover this call, or a spend cap on a self-hosted server
would be passed. **Nothing runs and nothing is queued** — the call is refused before any work
starts, so there is no half-spent state to clean up.

**Do:** stop and tell the user. `GET /usage` gives the plan, the share of the month used and when
it resets (`period.end`). The alternatives are: use the team's own provider keys, upgrade the plan, wait for the reset, or use a Turbo
format — `walloftext`, `slideshow`, `greenscreen` — which uses nothing.

### `429 quota_exceeded`

A **monthly team limit** is used up, not a rate limit. Saved posts, automations per month, content
pieces per month, connected accounts, workspaces. `Retry-After` will not help: the period is a month.

**Do:** say which limit was hit and that the options are the next period or a higher plan. Do not
retry in-session. Distinguish it from `rate_limited` by `error.type`, never by the 429 alone —
both share the status.

### `429 rate_limited`

Too many requests in the sliding window **for this endpoint group**.

| Group | Limit | Average pace |
|---|---|---|
| `/generations*` and `GET /trends` | 10 / 300s | one request every 30s |
| `/posts*` | 60 / 300s | one every 5s |
| `POST /content/*` (studio) | 30 / 300s | one every 10s |
| everything else | 600 / 300s | two per second |

Every response carries `X-RateLimit-Limit`, `X-RateLimit-Remaining` and `X-RateLimit-Reset` (unix
seconds); a 429 adds `Retry-After` (seconds).

**Do:** sleep `Retry-After` seconds and retry the identical request. Better, do not get there: read
`X-RateLimit-Remaining` as you go, ask for one batch of ten suggestions instead of ten batches of
one, and never poll an endpoint in the generations group. Polling belongs on `GET /content/{id}` and
`GET /videos/{id}`, which sit in the 600/300s bucket.

### `500 internal_error`

Something failed on our side. Nothing is implied about whether the work started.

**Do:** retry with exponential backoff — 1s, 2s, 4s, 8s, then give up and tell the user. If the call
uses the plan or publishes, **retry with the same `Idempotency-Key` you used the first time**: that
is the difference between a retry and a second charge. If it does not honour idempotency, `GET` the
resource list first to find out whether the first attempt landed.

## Idempotency

Every POST that uses the plan or publishes honours `Idempotency-Key`. Send one on all of them.

```bash
KEY=$(uuidgen)          # once, before the first attempt
curl -X POST "https://looptake.com/api/v1/posts" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d '{ … }'
```

- Same key + same body → the stored response is replayed. Safe to repeat forever.
- Same key + different body → `409 conflict`. Change the key when you change the request.
- New key per retry → a second post, a second charge. This is the mistake; it looks like it worked.

A timeout is not a failure. It is an unknown, and an `Idempotency-Key` is what turns the unknown
back into the original answer.

## Flow: 409-then-poll (downloading finished media)

`GET /content/{id}/download` returns a short-lived signed URL when the media exists. When it does
not, the call **starts the render** and answers `409` instead of blocking, so a download is never a
request that hangs for two minutes. The 409 means "started, come back", not "you did something
wrong".

```
GET /content/{id}/download
  ├─ 200 → { url, expiresAt, bytes, contentType }   done, fetch it before expiresAt
  └─ 409 → the render has just been started by this call
             wait ~5s, GET the same URL again
             (optionally watch GET /content/{id} — renderStatus ready | failed)
```

Rules:

- Retry the same URL, unchanged, on a fixed 5-second interval. It is in the 600/300s bucket.
- Bound it. Ten to twelve attempts (about a minute) is a reasonable ceiling for a Turbo render;
  watch `GET /content/{id}` alongside it, because a `renderStatus` of `failed` is terminal and no
  amount of retrying the download will change it.
- A failed render releases what it held automatically and uses nothing. Do not open a ticket and
  do not count it in your summary.
- Media is retained indefinitely and nothing expires it on a timer. Archiving a workspace keeps every
  piece in it. The one operation that removes a piece is `DELETE /influencers/{id}`, which takes the
  videos rendered from that presenter with it; a content piece, a deck and a post render have no
  delete.

## Flow: 202-then-poll (publishing)

`POST /posts` answers `201` when the media already exists and `202` when it has to be rendered
first — a post built from a `deck`, or from a suggestion whose content has not rendered. Both
carry `statusUrl`.

```
POST /posts  (Idempotency-Key!)
  ├─ 201 → { id, status: "scheduled", targets: [ … ] }
  └─ 202 → { id, status, renderStatus, statusUrl }
              │
              └─ poll statusUrl (GET /posts/{id}) every 5s — the /posts bucket is 60/300s
                   keep going while: status is scheduled or publishing
                   stop when:        status is posted | partial | completed | failed
                                     or renderStatus is failed   ← also terminal
```

Reading the result:

- `posted` — every target published. `targets[].postUrl` is the public link per account.
- `partial` — **some targets published and some did not.** This is the state a single status field
  cannot express, and it is why `targets` is an array of rows. Read each row's `status` and `error`.
  The usual cause is a ViceVox key that no longer works on one account: the user reconnects it in
  the web app, then you create a **new post** for the failed target only. Do not resend the whole
  post — the successful targets would publish twice.
- `failed` — nothing published. Read `targets[].error`.
- `renderStatus: "failed"` — the video never existed. Terminal. It used nothing of the
  plan.
- A `scheduled` post with a future `scheduledTime` is not something to poll for hours. Stop, tell
  the user when it will go out, and either check back later or register a webhook
  (`post.published`, `post.failed`) so nothing has to poll a schedule that runs for a month.

Polling budget: `GET /posts/{id}` is metered in the `/posts` group at 60 per 300 seconds, shared
with `POST /posts` itself. Five seconds between polls, and do not poll two posts in parallel at
that rate while also creating posts.

## Exit codes, when you are driving the CLI rather than the API

An agent shelling out to `looptake` reads the exit code, not the JSON, to decide whether to
continue. The table is the same in the npm CLI and the Rust CLI, and it maps onto the error
types above so the two ways of calling Looptake stay one contract:

| Code | Name | Error type | What to do |
|---|---|---|---|
| 0 | OK | — | Continue. |
| 1 | FAILURE | `internal_error` | Retry once, then stop and report. |
| 2 | USAGE | `invalid_input` | You built the command wrong. Fix the arguments; do not retry. |
| 3 | AUTH | `unauthorized`, `forbidden_scope` | The key is missing, wrong, or lacks the scope. Stop and ask for a key with the scope named in the message. |
| 4 | NOT_FOUND | `not_found` | The id does not exist or belongs to another team. Do not retry. |
| 5 | CONFLICT | `conflict` | Already scheduled, already published, or the same idempotency key with a different body. Read the current state before acting again. |
| 6 | USAGE_LIMIT | `usage_limit_reached` | Stop. Retrying fixes nothing. Report the month's usage and the three ways on: own keys, upgrade, or wait for the reset. |
| 7 | QUOTA | `quota_exceeded` | A monthly team limit. Retrying will NOT clear it — report it and stop; looping burns the rate limit for nothing. |
| 8 | RATE_LIMITED | `rate_limited` | A burst limit whose `Retry-After` has already been respected once. A later run clears it. |
| 9 | TIMEOUT | — | `--wait` gave up while the job was still running. The job is NOT cancelled; poll `GET /posts/{id}` or `GET /content/{id}` to find out how it ended. |

7 and 8 are both HTTP 429 and they are two numbers rather than one because they call for opposite
actions: 7 never clears on a retry and 8 always does. An agent that treats them alike either loops
forever on a quota or gives up on a burst that would have cleared in seconds.

Code 9 is the one agents get wrong: a timeout means the CLI stopped watching, not that the work
stopped. Treating it as a failure and re-issuing the command publishes the post twice.
