---
name: looptake
description: Make AI videos with the Looptake API — whole productions from one idea (script, cast, storyboard, shots, edit, render), single clips and images on every top model, UGC ads and talking heads, then schedule and post to TikTok, Instagram Reels and YouTube Shorts through ViceVox, and read performance back. Use whenever the user mentions Looptake, an `lt_live_`/`lt_test_` key or `LOOPTAKE_API_KEY`, short-form video generation, TikTok/Reels/Shorts auto-posting or scheduling, AI UGC, AI influencers or avatars, a content calendar, or "make videos from my website".
---

# Looptake

Looptake is an open-source AI video studio. A production takes one idea through script, cast,
storyboard, shots, sound, edit and render, and stops where you want to approve. It can also read a
brand's website, write a month of short videos from it, post them through ViceVox to TikTok,
Instagram, YouTube and other networks, and feed the performance back into the next batch.

You drive that loop over a REST API. Base URL `https://looptake.com/api/v1`. Everything below is
relative to it.

```
website → brand context → generation (a few credits) → content (render) → post → analytics
   ↑                                                                                 │
   └─────────────────────────────── next batch is written from this ─────────────────┘
```

## Before anything else

```bash
curl "https://looptake.com/api/v1/me" -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

`GET /me` is the only endpoint that needs no scope, so it is the health check: a key that cannot
call it is not a key. It answers with the team, the **plan and the month's usage**, the **default
workspace** and the **scopes the key carries**.

Call it first, every session, and read the scopes before planning. Scopes cannot be added to an
existing key — if `posts:write` is missing, the user has to issue a new key, and it is better to
say so now than after you have generated thirty videos that cannot be published.

Auth is `Authorization: Bearer lt_live_…` or `X-API-Key: lt_live_…`. A key beginning `lt_test_`
is a test key: same surface, nothing reaches ViceVox. Prefer it while building.

Never print, log or echo the key. Read it from `LOOPTAKE_API_KEY` and let the shell interpolate.

## The seven things that are not in the endpoint list

**1. Writing is cheap, media uses the plan, posting is free.**
A plan gives credits every month. `POST /generations` takes a few, counted at the model's
receipt. Accepting, scheduling and publishing take none. A content studio render, an AI influencer
and each second of talking-head video take more. `POST /models/quote` answers the credits of a job
before it runs and "about N more like this"; `GET /usage` answers the month as credits used, total
and left. No plan has an unlimited queue. So: generate liberally, spend deliberately. Ask
for ten suggestions, read them, and spend on the one that earned it. `errors.md` lists every call
that uses the plan.

**2. Always send `Idempotency-Key` on a publish.** Every POST that uses the plan or publishes
honours it; the same key with the same body replays the stored response, and a different body is
a `409`. Without one, a request that times out and is retried double-posts to a real audience —
and you cannot unpublish.

```bash
-H "Idempotency-Key: $(uuidgen)"
```

Generate the key **before** the first attempt and reuse it for every retry of that same logical
call. A fresh uuid per retry is the same as no key at all.

**3. Hold posts until a human has approved a batch.** Send `schedule: "draft"` on `POST /posts`:
the post is saved and nothing publishes until `POST /posts/{id}/publish`. An automation publishes
nothing until `POST /automations/{id}/launch`, after you have read its queue. Switch to direct
publishing only after the user has seen output they liked and has said, in this conversation, to
publish for real.

**4. Poll, do not sleep and hope.** A `202` carries `statusUrl` and the terminal states are
enumerable. Poll it, respect the rate-limit bucket, and stop at a terminal state — never assume a
render finished because some seconds passed.

<!-- generated:polling -->

| Poll | Keep going while | Terminal |
| --- | --- | --- |
| `GET /posts/{id}` | `queued`, `scheduled`, `publishing` | `posted`, `partial`, `failed`, `cancelled`. stop on `draft` as well: that is a post saved unfinished, and nothing moves it until somebody calls `POST /posts/{id}/publish` — and a `renderStatus` of `failed` is terminal too, whatever `status` says |
| `GET /content/{id}` | `renderStatus` `pending`, `rendering` | `ready`, `failed` |
| `GET /videos/{id}` | `queued`, `processing` | `ready`, `failed` |
| `GET /automations/{id}` | `generating` | `review`, `cancelled` — and a run that lands back in `draft` generated nothing |
| `GET /workspaces/{id}` after `POST /brand/analyze` | `brandContext.refreshedAt` unchanged | it moves past the time of your call |

<!-- /generated:polling -->

**5. The `/generations` rate-limit bucket is tiny and reads share it.** 10 requests per 300
seconds covers `POST /generations`, `GET /generations`, `GET /generations/{id}`, the accept and
variants calls, and `GET /trends`. A batch of ten suggestions is **one** request, so ask for ten
rather than ten times for one — and never poll anything under `/generations`. Posts are 60/300s
(≈5s per request, which is your polling floor for `GET /posts/{id}`), the content studio is
30/300s, and everything else — including `GET /content/{id}` and `GET /videos/{id}` — is
600/300s, so a 2-second render poll is fine.

**6. `POST /posts` takes exactly one content source, resolved in a fixed order:**
`suggestionId` → `contentId` → `deck` + `format` → `videoUrl` or `images`. Sending two is not an
error; the first in that order silently wins. Send one. A post that has to produce its video first
answers **202** rather than 201, and both of the last two sources do: a `deck` is rendered, and a
`videoUrl` or `images` post is fetched into Looptake's own storage so the post does not depend on
your URL still answering at its scheduled time. Poll `statusUrl` in both cases.

**7. `403` is not `404`.** The scope is checked before the resource is looked up, so a key
missing a scope gets `forbidden_scope` whether or not the id exists. A real `404` means the id is
wrong or belongs to another team. Do not retry either.

## What you must not do with the output

These are the failure modes that damage the customer rather than the request.

- **Never present a generated presenter as a real named customer.** An AI influencer or a UGC
  avatar is a presenter, not a testimonial. Do not write "Sarah, verified buyer", do not attribute
  a quote to a person who does not exist, and do not script a first-person purchase story as if it
  happened. Scripts may say what the product does; they may not fabricate who bought it.
- **Never invent a claim the customer's website does not make.** The brand context in
  `GET /workspaces/{id}` carries the identity, value props and angles read from their own site,
  each attributable to a source URL. Write from that. Do not add a number, a percentage, a
  guarantee, an award, a customer count or a comparison the site does not support. If the user
  wants a claim that is not on the site, ask them for the source instead of writing it.
- **Never publish on your own initiative.** Generate freely; scheduling to a real account is the
  user's decision and needs their explicit go-ahead in this conversation. Default to
  `schedule: "draft"`, or to `schedule: "scheduled"` with a time they named.
- **Do not use a large share of the month without saying so first.** "This 40-second talking head
  takes about 30% of your month" is one sentence and it prevents the only irreversible mistake in
  the API. `POST /models/quote` gives the share.
- Respect the networks: no engagement bait presented as fact, no medical, financial or legal
  claims the site does not make, no impersonation of a real person's likeness or voice without the
  user confirming they hold the rights to the reference image.

## Formats: Turbo is free, Studio uses the plan

Two tiers. The **Turbo** formats (`walloftext`, `slideshow`, `greenscreen`) render from a deck with
no AI media spend, so they take no credits for the render. Every other format is **Studio**: it
generates media and uses the plan. `reference/api.md` enumerates every format id on the `format`
parameter of `POST /generations`, which is the list to read rather than a count to remember.

A deck is a deterministic JSON blueprint of a video — ratio, duration, background, slides, text
boxes with normalised `0..1` geometry, transitions, captions. `GET /generations/{id}` returns the
deck for a Turbo suggestion; you can edit it and send it straight to `POST /posts` as `deck` +
`format`, and what you sent is what renders.

When the user wants volume, wants it cheap, or is still deciding what works: Turbo. When they want
a face, a voice, a product in someone's hands, or a specific staged scene: Studio.

## The four workflows

Full request/response sequences are in `reference/workflows.md`. In outline:

1. **One post.** `GET /me` → `GET /accounts` → `POST /generations` → read them → `POST /posts`
   with `suggestionId`, an `Idempotency-Key`, `selectedAccounts: {"vicevox": [id]}` and
   `schedule: "draft"` → `POST /posts/{id}/publish` once the user agrees → poll `GET /posts/{id}`.
2. **A month of posts.** `POST /automations` (draft) → `POST /automations/{id}/generate` (202,
   poll to `review`) → `GET /automations/{id}/posts` and review the queue → `POST
   /automations/{id}/launch` with an `Idempotency-Key`. Draft, generate, review, launch is
   deliberately four calls: a month of content should not start while someone is reading about it.
3. **An AI influencer.** `POST /influencers` (one preview of the plan) → `POST /influencers/{id}/videos`
   (uses the plan per second, 202) → poll `GET /videos/{id}` → post the `videoUrl`.
4. **Read performance back.** `GET /analytics/overview` for the window, `GET /analytics/posts`
   sorted by views for the rows, then generate the next batch from the angles that worked —
   `POST /generations/{id}/variants` to A/B a hook that landed.

## Errors

Ten types, and the status is a function of the kind, never of the cause:
`invalid_input` 400, `unauthorized` 401, `usage_limit_reached` 402, `forbidden_scope` and
`email_unverified` 403, `not_found` 404, `conflict` 409, `rate_limited` / `quota_exceeded` 429,
`internal_error` 500. `email_unverified` means the team owner must verify their email before paid
work starts.

```json
{ "success": false, "error": { "type": "usage_limit_reached", "message": "…" } }
```

Branch on `error.type`, never on the message. Retry only `rate_limited` (after `Retry-After`
seconds) and `internal_error` (with backoff, and with the same `Idempotency-Key`). Everything else
needs a different request, not a repeated one.

Two flows are easy to get wrong and are written out in `reference/errors.md`: the **409-then-poll**
download (`GET /content/{id}/download` answers 409 because the call just started the render — wait
and retry the same URL) and the **202-then-poll** publish.

## Endpoint index

<!-- generated:endpoint-index -->

170 endpoints, 21 resources, 21 scopes, 10 error types. Full fields, examples and responses: `reference/api.md`.

| Resource | Scopes | Endpoints |
| --- | --- | --- |
| Identity | `any` | `GET /me` |
| Usage | `usage:read` | `GET /usage` `GET /billing/invoices` |
| Workspaces | `workspaces:read`, `workspaces:write` | `GET /workspaces` `POST /workspaces` `GET /workspaces/{id}` `PATCH /workspaces/{id}` `POST /workspaces/{id}/archive` `POST /workspaces/{id}/restore` `POST /workspaces/{id}/default` `GET /workspaces/{id}/brand-kit` `PATCH /workspaces/{id}/brand-kit` `DELETE /workspaces/{id}/brand-kit` |
| Social accounts | `accounts:read`, `accounts:write` | `GET /accounts` `GET /vicevox` `POST /vicevox/api-key` |
| Generations | `generations:write`, `generations:read` | `POST /generations` `POST /videos` `POST /remix` `POST /clips` `POST /videos/bulk` `POST /videos/{id}/edit` `GET /videos/bulk/{id}` `GET /generations` `GET /generations/{id}` `POST /generations/{id}/accept` `POST /generations/{id}/variants` |
| Posts and calendar | `posts:write`, `posts:read`, `posts:approve` | `POST /posts` `POST /posts/preview` `POST /posts/import` `GET /posts` `GET /posts/{id}` `PATCH /posts/{id}` `DELETE /posts/{id}` `POST /posts/{id}/approve` `POST /posts/{id}/reject` `POST /posts/{id}/reschedule` `POST /posts/{id}/publish` `GET /calendar` |
| Automations | `automations:write`, `automations:read` | `POST /automations` `GET /automations` `GET /automations/{id}` `PATCH /automations/{id}` `POST /automations/{id}/generate` `POST /automations/{id}/extend` `POST /automations/{id}/launch` `POST /automations/{id}/pause` `POST /automations/{id}/resume` `POST /automations/{id}/cancel` `GET /automations/{id}/posts` |
| Influencers | `influencers:read`, `influencers:write`, `generations:read` | `GET /influencers` `POST /influencers` `POST /influencers/consent-artefacts` `POST /influencers/{id}/consent` `GET /influencers/{id}` `DELETE /influencers/{id}` `POST /influencers/{id}/videos` `GET /influencers/{id}/videos` `GET /videos/{id}` |
| Assets | `assets:read`, `assets:write` | `GET /assets` `POST /uploads` `POST /uploads/{id}/complete` `POST /assets` `PATCH /assets/{id}` `DELETE /assets/{id}` `GET /assets/{id}/share` `POST /assets/{id}/share` `DELETE /assets/{id}/share` |
| Content | `content:write` | `GET /content/{id}` `GET /content/{id}/download` |
| Content studio | `content:write` | `POST /content/character-swap` `POST /content/green-screen-mobile` `POST /content/clone-video` `POST /content/talking-head` `POST /content/talking-head-green-screen` `POST /content/interview` `POST /content/product-spokesperson` `POST /content/grid-video` `POST /content/listicle` `POST /content/ask-me-anything` `POST /content/ranking` `POST /content/split-screen` `POST /content/fade-in-video` `POST /content/hook-demo` |
| Analytics | `analytics:read` | `GET /analytics/overview` `GET /analytics/posts` `GET /analytics/export` `POST /analytics/reports` `DELETE /analytics/reports/{id}` |
| Trends | `generations:read` | `GET /trends` |
| Webhooks | `webhooks:write` | `GET /webhooks` `POST /webhooks` `PATCH /webhooks/{id}` `DELETE /webhooks/{id}` |
| Brand context | `workspaces:write` | `POST /brand/analyze` `DELETE /brand` |
| Lab | `any`, `generations:read`, `generations:write` | `GET /models` `POST /models/quote` `POST /lab/runs` `GET /lab/runs` `GET /lab/runs/{id}` `POST /lab/items/{id}/finish` `PATCH /lab/items/{id}` `GET /lab/items/{id}/share` `POST /lab/items/{id}/share` `DELETE /lab/items/{id}/share` `POST /lab/advise` `POST /lab/compose` `POST /lab/brief` `POST /lab/chains` `GET /lab/chains/{id}` |
| Looks | `assets:read`, `assets:write` | `GET /looks` `POST /looks` `DELETE /looks/{id}` `POST /looks/from-image` |
| Elements | `assets:read`, `assets:write`, `generations:write` | `GET /elements` `POST /elements` `GET /elements/builder` `GET /elements/starters` `POST /elements/starters/{id}` `POST /elements/resolve` `GET /elements/{id}` `PATCH /elements/{id}` `DELETE /elements/{id}` `GET /elements/{id}/versions` `GET /elements/{id}/versions/{version}` `POST /elements/{id}/images` `POST /elements/{id}/consent` `POST /elements/from-prompt` `POST /elements/from-photos` `POST /elements/from-product` `POST /elements/from-script` `POST /elements/{id}/check` `POST /elements/from-builder` `POST /elements/{id}/sheet` `POST /elements/{id}/voice/preview` |
| Apps and presets | `any`, `generations:write` | `GET /camera-moves` `GET /apps` `GET /effects` `GET /apps/{id}` `POST /apps/{id}/runs` |
| Productions and series | `generations:read`, `generations:write`, `posts:write` | `GET /productions/templates` `GET /productions` `POST /productions` `GET /productions/{id}` `PATCH /productions/{id}` `DELETE /productions/{id}` `POST /productions/{id}/stages/{stage}/run` `POST /productions/{id}/stages/{stage}/approve` `POST /productions/{id}/cancel` `POST /productions/{id}/takes` `POST /productions/{id}/takes/{take}/pick` `GET /productions/{id}/timeline` `PATCH /productions/{id}/timeline` `GET /productions/{id}/export` `POST /productions/{id}/publish` `GET /series` `POST /series` `GET /series/{id}` `PATCH /series/{id}` |
| AI providers | `providers:read`, `providers:write` | `GET /providers` `POST /providers` `PATCH /providers/{id}` `DELETE /providers/{id}` `POST /providers/{id}/test` `GET /providers/routes` `POST /providers/routes` `POST /providers/defaults` `POST /providers/{id}/models` `DELETE /providers/models` |

<!-- /generated:endpoint-index -->

## Reference files

Read on demand, not up front:

- `reference/api.md` — every endpoint: scope, status, rate-limit group, plan use, whether it
  honours `Idempotency-Key`, all path/query/body fields with types and defaults, a runnable curl
  and the exact response envelope. Generated from the API registry; open it for the field you need
  rather than guessing a name.
- `reference/workflows.md` — the four workflows above, end to end, with real request bodies, what
  to check between calls, and where each one usually goes wrong.
- `reference/scripts.md` — how to write a hook and a spoken script that people watch to the end,
  and the lines that read as AI. Read it before you write a `script` or a `hook` by hand.
- `reference/errors.md` — every error type, what causes each, what to do about it, plus the
  409-then-poll download flow, the 202-then-poll publish flow, and the retry policy.
- `reference/webhooks.md` — the four events and their payloads, the `Looptake-Signature` scheme with
  a runnable verification in Python and JavaScript, which responses are retried and which are
  terminal, and how to read the delivery history when events stop arriving. Read it before writing
  a receiver: delivery is at-least-once, and a receiver that does not deduplicate on
  `Looptake-Delivery` will double-process an event.

## House rules for calling this API

- Read `GET /me` first; use `defaultWorkspace.id` unless the user named a workspace, and pass
  `workspaceId` explicitly once more than one exists.
- Check `GET /accounts` before scheduling. Every account is connected through ViceVox; its network
  is `vicevoxPlatform`. An account whose `status` is not `connected` does not fail the post — it
  fails one target at publish time, hours later, and the post lands as `partial`. The user
  reconnects it in the web app with a ViceVox API key.
- Pass `timezone` (IANA, e.g. `Europe/Lisbon`) with any `scheduledTime`. The default is UTC, which
  is nobody's posting time.
- Let the API validate captions: it checks the length limit before accepting, so a 400 naming a
  field is a fix, not a mystery.
- Prefer one batch of ten suggestions over ten batches of one — same cost, one tenth of the rate
  budget.
- Report the credits used and left when a run is done. `GET /usage` shows them; failed renders
  used none.
