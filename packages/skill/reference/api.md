# Looptake REST API v1 — endpoint reference

<!-- GENERATED FILE. Do not edit by hand.
     Source:      apps/web/src/data/api-spec.ts
     Regenerate:  node packages/skill/scripts/build-reference.mjs
-->

Generated from `apps/web/src/data/api-spec.ts`, which is the same registry the public reference, the OpenAPI document and `llms.txt` are generated from. Regenerate with `node packages/skill/scripts/build-reference.mjs`. Do not hand-edit this file: the next regeneration discards the edit and the API will not have changed anyway.

170 endpoints across 21 resources. Read the resource you need; nobody has to read all of it.

## Conventions

- Base URL: `https://looptake.com/api/v1`. Every path below is relative to it.
- Auth: `Authorization: Bearer lt_live_…` or `X-API-Key: lt_live_…`. Test keys are `lt_test_`.
- Success: `{"success": true, "data": …}`, plus `"pagination": {total, page, limit, pages}` where an endpoint is marked paginated.
- Failure: `{"success": false, "error": {"type", "message"}}`. See `errors.md`.
- `Idempotency-Key`: honoured on every POST that uses the plan or publishes, marked per endpoint below. Same key + same body replays the stored response; same key + different body is `409 conflict`.
- `202` means the work was accepted, not done. The body carries a `statusUrl`. Poll it.

## Scopes

21 scopes. A key carries a set of them and they cannot be added afterwards — issue a new key. The scope is checked before the resource is looked up, so a key without the scope gets `403 forbidden_scope` whether or not the id exists.

| Scope | Grants |
| --- | --- |
| `generations:read` | Read suggestions, videos, Lab runs, productions, series, elements and looks, quote a job, and read the trend library. |
| `generations:write` | Make videos, Lab runs, productions, series, elements and looks, and write suggestions with their A/B hook variants. Most of these use the plan. |
| `posts:read` | List posts, read one with its per-account results, and read the calendar. |
| `posts:write` | Create posts, schedule them, and cancel one that has not published yet. |
| `usage:read` | Read the plan, this period's usage and the invoices. |
| `posts:approve` | Approve or reject a post waiting for review. Not implied by posts:write. Only a signed-in reviewer holds it; an API key cannot. |
| `automations:read` | List automations, read one, and list the posts an automation produced. |
| `automations:write` | Create, edit, generate, extend, launch, pause, resume and cancel automations. |
| `influencers:read` | List AI influencers, read one, and read their rendered videos. |
| `influencers:write` | Create AI influencers and render talking-head videos for them. Both use the plan. |
| `assets:read` | List the workspace asset library: clips, images, audio and fonts. |
| `assets:write` | Add an asset to the library by URL. |
| `content:write` | Start a content studio render, read its status, and download the finished media. |
| `accounts:read` | List the accounts connected through ViceVox and read the team’s ViceVox connection. |
| `accounts:write` | Connect the team to ViceVox with a ViceVox API key. This replaces the team’s connection. |
| `workspaces:read` | List workspaces and read one with its brand context. |
| `workspaces:write` | Create a workspace and re-derive its brand context from a URL. |
| `analytics:read` | Read the performance overview and per-post analytics. |
| `webhooks:write` | List, create, edit and delete webhook endpoints. There is no separate read scope. |
| `providers:read` | Read the AI providers, the order models run on them, and the default models. |
| `providers:write` | Add, change, test and remove AI provider keys, routes and added models. Owners and admins only. |

## Rate limits

Per key, sliding window. Every endpoint below names its group.

| Group | Limit | Applies to |
| --- | --- | --- |
| `generations` | 10 / 300s | Everything under /generations, each POST that makes or edits a video (/videos, /remix, /clips), GET /trends, and the calls that a language model answers in /lab, /looks and /elements. |
| `posts` | 60 / 300s | Everything under /posts, GET /calendar and POST /productions/{id}/publish. |
| `studio` | 30 / 300s | Each POST that starts a paid render: /content, /lab/runs, /lab/chains, /apps, the stages and takes of a production, and the sheets and voices of an element. |
| `default` | 600 / 300s | Every other endpoint. The API reference names the limit of each one. |

| Header | Meaning |
| --- | --- |
| `X-RateLimit-Limit` | Requests allowed in the window for this endpoint group. |
| `X-RateLimit-Remaining` | Requests left in the current window. |
| `X-RateLimit-Reset` | Unix seconds at which the window rolls over. |
| `Retry-After` | Seconds to wait. Sent on a 429 only. |

A read is metered in the group of the resource it reads, so the limit is also your polling floor — one request every 30.0s in `generations`, 5.0s in `posts`, 10.0s in `studio`, 0.5s in `default`. Poll renders (`default`), never generations.

## Errors

| Status | Type | Meaning |
| --- | --- | --- |
| 400 | `invalid_input` | The request body or query failed validation. |
| 401 | `unauthorized` | No key, an unreadable key, or a key that is no longer valid. |
| 403 | `forbidden_scope` | The key is valid but does not carry the scope this endpoint requires. |
| 403 | `email_unverified` | No owner of the team has verified their email address, so no request that runs a model or a render can start: Lab runs, writers and advisers, generations, Elements made or checked by a model, apps, production stages and takes, influencers and videos. Only on Looptake Cloud; a self-hosted server without mail counts every address as verified. |
| 404 | `not_found` | No resource with that id inside the team the key belongs to. |
| 409 | `conflict` | The resource is not in a state that allows this call, or an idempotency key was replayed with a different body. |
| 402 | `usage_limit_reached` | This period's usage cannot cover the job, or, with billing off, a spend cap would be passed. Nothing is reserved and nothing is queued. |
| 429 | `quota_exceeded` | A team limit is reached: saved posts, automations or content pieces this month, connected accounts or workspaces. The limits are the same for every team. |
| 429 | `rate_limited` | Too many requests in the sliding window for this endpoint group. |
| 500 | `internal_error` | Something failed on our side. |

Causes, recovery and the two polling flows are in `errors.md`.

## Resources

| Resource | Endpoints |
| --- | --- |
| [Identity](#identity) | `GET /me` |
| [Usage](#usage) | `GET /usage`<br>`GET /billing/invoices` |
| [Workspaces](#workspaces) | `GET /workspaces`<br>`POST /workspaces`<br>`GET /workspaces/{id}`<br>`PATCH /workspaces/{id}`<br>`POST /workspaces/{id}/archive`<br>`POST /workspaces/{id}/restore`<br>`POST /workspaces/{id}/default`<br>`GET /workspaces/{id}/brand-kit`<br>`PATCH /workspaces/{id}/brand-kit`<br>`DELETE /workspaces/{id}/brand-kit` |
| [Social accounts](#social-accounts) | `GET /accounts`<br>`GET /vicevox`<br>`POST /vicevox/api-key` |
| [Generations](#generations) | `POST /generations`<br>`POST /videos`<br>`POST /remix`<br>`POST /clips`<br>`POST /videos/bulk`<br>`POST /videos/{id}/edit`<br>`GET /videos/bulk/{id}`<br>`GET /generations`<br>`GET /generations/{id}`<br>`POST /generations/{id}/accept`<br>`POST /generations/{id}/variants` |
| [Posts and calendar](#posts-and-calendar) | `POST /posts`<br>`POST /posts/preview`<br>`POST /posts/import`<br>`GET /posts`<br>`GET /posts/{id}`<br>`PATCH /posts/{id}`<br>`DELETE /posts/{id}`<br>`POST /posts/{id}/approve`<br>`POST /posts/{id}/reject`<br>`POST /posts/{id}/reschedule`<br>`POST /posts/{id}/publish`<br>`GET /calendar` |
| [Automations](#automations) | `POST /automations`<br>`GET /automations`<br>`GET /automations/{id}`<br>`PATCH /automations/{id}`<br>`POST /automations/{id}/generate`<br>`POST /automations/{id}/extend`<br>`POST /automations/{id}/launch`<br>`POST /automations/{id}/pause`<br>`POST /automations/{id}/resume`<br>`POST /automations/{id}/cancel`<br>`GET /automations/{id}/posts` |
| [Influencers](#influencers) | `GET /influencers`<br>`POST /influencers`<br>`POST /influencers/consent-artefacts`<br>`POST /influencers/{id}/consent`<br>`GET /influencers/{id}`<br>`DELETE /influencers/{id}`<br>`POST /influencers/{id}/videos`<br>`GET /influencers/{id}/videos`<br>`GET /videos/{id}` |
| [Assets](#assets) | `GET /assets`<br>`POST /uploads`<br>`POST /uploads/{id}/complete`<br>`POST /assets`<br>`PATCH /assets/{id}`<br>`DELETE /assets/{id}`<br>`GET /assets/{id}/share`<br>`POST /assets/{id}/share`<br>`DELETE /assets/{id}/share` |
| [Content](#content) | `GET /content/{id}`<br>`GET /content/{id}/download` |
| [Content studio](#content-studio) | `POST /content/character-swap`<br>`POST /content/green-screen-mobile`<br>`POST /content/clone-video`<br>`POST /content/talking-head`<br>`POST /content/talking-head-green-screen`<br>`POST /content/interview`<br>`POST /content/product-spokesperson`<br>`POST /content/grid-video`<br>`POST /content/listicle`<br>`POST /content/ask-me-anything`<br>`POST /content/ranking`<br>`POST /content/split-screen`<br>`POST /content/fade-in-video`<br>`POST /content/hook-demo` |
| [Analytics](#analytics) | `GET /analytics/overview`<br>`GET /analytics/posts`<br>`GET /analytics/export`<br>`POST /analytics/reports`<br>`DELETE /analytics/reports/{id}` |
| [Trends](#trends) | `GET /trends` |
| [Webhooks](#webhooks) | `GET /webhooks`<br>`POST /webhooks`<br>`PATCH /webhooks/{id}`<br>`DELETE /webhooks/{id}` |
| [Brand context](#brand-context) | `POST /brand/analyze`<br>`DELETE /brand` |
| [Lab](#lab) | `GET /models`<br>`POST /models/quote`<br>`POST /lab/runs`<br>`GET /lab/runs`<br>`GET /lab/runs/{id}`<br>`POST /lab/items/{id}/finish`<br>`PATCH /lab/items/{id}`<br>`GET /lab/items/{id}/share`<br>`POST /lab/items/{id}/share`<br>`DELETE /lab/items/{id}/share`<br>`POST /lab/advise`<br>`POST /lab/compose`<br>`POST /lab/brief`<br>`POST /lab/chains`<br>`GET /lab/chains/{id}` |
| [Looks](#looks) | `GET /looks`<br>`POST /looks`<br>`DELETE /looks/{id}`<br>`POST /looks/from-image` |
| [Elements](#elements) | `GET /elements`<br>`POST /elements`<br>`GET /elements/builder`<br>`GET /elements/starters`<br>`POST /elements/starters/{id}`<br>`POST /elements/resolve`<br>`GET /elements/{id}`<br>`PATCH /elements/{id}`<br>`DELETE /elements/{id}`<br>`GET /elements/{id}/versions`<br>`GET /elements/{id}/versions/{version}`<br>`POST /elements/{id}/images`<br>`POST /elements/{id}/consent`<br>`POST /elements/from-prompt`<br>`POST /elements/from-photos`<br>`POST /elements/from-product`<br>`POST /elements/from-script`<br>`POST /elements/{id}/check`<br>`POST /elements/from-builder`<br>`POST /elements/{id}/sheet`<br>`POST /elements/{id}/voice/preview` |
| [Apps and presets](#apps-and-presets) | `GET /camera-moves`<br>`GET /apps`<br>`GET /effects`<br>`GET /apps/{id}`<br>`POST /apps/{id}/runs` |
| [Productions and series](#productions-and-series) | `GET /productions/templates`<br>`GET /productions`<br>`POST /productions`<br>`GET /productions/{id}`<br>`PATCH /productions/{id}`<br>`DELETE /productions/{id}`<br>`POST /productions/{id}/stages/{stage}/run`<br>`POST /productions/{id}/stages/{stage}/approve`<br>`POST /productions/{id}/cancel`<br>`POST /productions/{id}/takes`<br>`POST /productions/{id}/takes/{take}/pick`<br>`GET /productions/{id}/timeline`<br>`PATCH /productions/{id}/timeline`<br>`GET /productions/{id}/export`<br>`POST /productions/{id}/publish`<br>`GET /series`<br>`POST /series`<br>`GET /series/{id}`<br>`PATCH /series/{id}` |
| [AI providers](#ai-providers) | `GET /providers`<br>`POST /providers`<br>`PATCH /providers/{id}`<br>`DELETE /providers/{id}`<br>`POST /providers/{id}/test`<br>`GET /providers/routes`<br>`POST /providers/routes`<br>`POST /providers/defaults`<br>`POST /providers/{id}/models`<br>`DELETE /providers/models` |

## Identity

What this key can do, which team it belongs to, and how much of its plan that team has used.

### GET /me

Introspect the key. `operationId: get-me`

scope `any` · → 200 · limit 600/300s · free

Returns the key’s team, its plan and this period’s usage, the monthly quotas, default workspace and scopes. Needs no scope, so use it as a health check.

- The key secret is never returned.
- team.emailVerified is false until an owner opens the link in the confirmation email. Each call that starts paid work answers 403 email_unverified until then. It is always true on a self-hosted server without billing.
- usage is the same summary as GET /usage, without the estimates. With billing off (a self-hosted instance) plan is null and costUsd is what the team's keys spent this month.
- quotas.metrics has one row per monthly quota. The quotas are the same for every team. limit and remaining are null when the line is unlimited. These counters decide 429 quota_exceeded.

```bash
curl "https://looptake.com/api/v1/me" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "team": {
      "id": "e7293116-fd57-4456-8da0-032f4976145f",
      "name": "Northwind Labs",
      "emailVerified": true
    },
    "usage": {
      "billing": "plans",
      "plan": {
        "id": "plus",
        "name": "Plus",
        "interval": "monthly",
        "seats": 1,
        "status": "active"
      },
      "period": {
        "start": "2026-08-04T10:00:00Z",
        "end": "2026-09-04T10:00:00Z"
      },
      "balance": {
        "used": 820,
        "total": 1800,
        "left": 980
      },
      "costUsd": null,
      "parallelJobs": 4,
      "seats": 1
    },
    "quotas": {
      "periodStart": "2026-08-01",
      "metrics": [
        {
          "metric": "turbo_posts",
          "used": 291,
          "limit": 10000,
          "remaining": 9709
        },
        {
          "metric": "content_pieces",
          "used": 12,
          "limit": 10000,
          "remaining": 9988
        },
        {
          "metric": "automations",
          "used": 1,
          "limit": 500,
          "remaining": 499
        },
        {
          "metric": "generations",
          "used": 140,
          "limit": 10000,
          "remaining": 9860
        }
      ]
    },
    "defaultWorkspace": {
      "id": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "name": "Northwind",
      "websiteUrl": "https://northwind.example"
    },
    "key": {
      "id": "d81ed241-9404-4a1a-8864-242ecc540416",
      "name": "CI publisher",
      "scopes": [
        "generations:read",
        "generations:write",
        "posts:read",
        "posts:write"
      ],
      "createdAt": "2026-07-02T09:14:00Z",
      "lastUsedAt": "2026-08-12T11:02:41Z"
    }
  }
}
```

## Usage

The plan, this period's usage, about how many more of a job fit, and the invoices.

### GET /usage

Read the plan and this period’s credits. `operationId: get-usage`

scope `usage:read` · → 200 · limit 600/300s · free

Returns the team’s plan, the current period, the credits balance (used, total, left), the parallel-job limit, and the credits of a few jobs with about how many more fit in what is left. With billing off (a self-hosted instance without Stripe) there is no plan and no limit: costUsd is what the team’s own provider keys spent this month.

- status is active, canceling (ends at the period end), past_due (the plan stays for 7 days from the first failed payment) or free.
- A yearly plan resets its credits each month on the day it started.
- prepaidUntil is the end of a plan paid in crypto, which does not renew. It is null on every other plan.
- Every job takes credits from one table: its provider price plus a 5.5% payment fee, one credit to the cent, rounded up once per job.
- Jobs on the team’s own provider keys use no credits.

```bash
curl "https://looptake.com/api/v1/usage" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "billing": "plans",
    "plan": {
      "id": "plus",
      "name": "Plus",
      "interval": "monthly",
      "seats": 1,
      "status": "active",
      "graceEndsAt": null,
      "managedByStripe": true,
      "prepaidUntil": null,
      "features": {
        "watermark": false,
        "api": true,
        "ownKeys": true,
        "priorityQueue": false,
        "firstMonthRollover": false
      }
    },
    "period": {
      "start": "2026-08-04T10:00:00Z",
      "end": "2026-09-04T10:00:00Z"
    },
    "balance": {
      "used": 820,
      "total": 1800,
      "left": 980
    },
    "costUsd": null,
    "parallelJobs": 4,
    "seats": 1,
    "estimates": [
      {
        "label": "10 s video, 720p, with sound",
        "model": "vendor/video-model",
        "credits": 55,
        "moreLikeThis": 17,
        "costUsd": null
      },
      {
        "label": "Image, 1K",
        "model": "vendor/image-model",
        "credits": 2,
        "moreLikeThis": 490,
        "costUsd": null
      }
    ]
  }
}
```

### GET /billing/invoices

List the invoices. `operationId: get-billing-invoices`

scope `usage:read` · → 200 · limit 600/300s · free

Lists the team’s Stripe invoices, newest first, with links to each invoice page and PDF, and the receipts of single payments: crypto payments, and top-ups from before plans. Empty with billing off.

```bash
curl "https://looptake.com/api/v1/billing/invoices" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "invoices": [
      {
        "id": "in_1Q2w3E",
        "number": "LT-0042",
        "status": "paid",
        "amountPaidCents": 3500,
        "amountDueCents": 3500,
        "currency": "usd",
        "createdAt": "2026-08-04T10:00:00Z",
        "hostedUrl": "https://invoice.stripe.com/i/acct_1/in_1Q2w3E",
        "pdfUrl": "https://pay.stripe.com/invoice/acct_1/in_1Q2w3E/pdf"
      }
    ],
    "receipts": [
      {
        "id": "f4451e86-4d4f-409f-aefb-02e1ca406365",
        "amountCents": 2000,
        "currency": "usd",
        "method": "card",
        "receiptUrl": "https://pay.stripe.com/receipts/example",
        "createdAt": "2026-06-11T14:20:00Z"
      }
    ]
  }
}
```

## Workspaces

A workspace is a brand. Everything with content in it is workspace-scoped.

### GET /workspaces

List the team’s workspaces. `operationId: get-workspaces`

scope `workspaces:read` · → 200 · limit 600/300s · free

Lists every workspace, archived ones included. `archivedAt` is null on a live workspace. `brandRefreshedAt` is null until the site has been analysed.

- Order: live first, then the default, then oldest first. A key pinned to one workspace sees only that one.

```bash
curl "https://looptake.com/api/v1/workspaces" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "name": "Northwind",
      "websiteUrl": "https://northwind.example",
      "logoUrl": "https://cdn.looptake.com/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/logo.png",
      "isDefault": true,
      "archivedAt": null,
      "approvalRequired": false,
      "brandRefreshedAt": "2026-08-09T06:00:12Z",
      "createdAt": "2026-07-01T13:55:00Z"
    },
    {
      "id": "d0e2f3a4-5b6c-4d7e-8f90-1a2b3c4d5e6f",
      "name": "Northwind Trade",
      "websiteUrl": null,
      "logoUrl": null,
      "isDefault": false,
      "archivedAt": "2026-08-10T09:12:44Z",
      "approvalRequired": false,
      "brandRefreshedAt": null,
      "createdAt": "2026-07-14T08:30:00Z"
    }
  ]
}
```

### POST /workspaces

Create a workspace. `operationId: post-workspaces`

scope `workspaces:write` · → 201 · limit 600/300s · free

A `websiteUrl` queues a crawl that builds the brand context. The brand analysis is recorded at the model’s receipt; with the period used up it is skipped. Over the team’s workspace limit is `429 quota_exceeded`.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `name` | `string` | yes | Brand name. |
| `websiteUrl` | `string` | — | Site to read the brand context from. Queues a crawl. Format `uri`. |
| `logoUrl` | `string` | — | Overrides the logo found on the site. Format `uri`. |

- Only live workspaces count toward the cap.

```bash
curl -X POST "https://looptake.com/api/v1/workspaces" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "name": "Northwind",
  "websiteUrl": "https://northwind.example"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "name": "Northwind",
    "websiteUrl": "https://northwind.example",
    "logoUrl": null,
    "isDefault": false,
    "archivedAt": null,
    "approvalRequired": false,
    "brandRefreshedAt": null,
    "createdAt": "2026-08-12T11:04:20Z"
  }
}
```

### GET /workspaces/{id}

Read a workspace and its brand context. `operationId: get-workspace`

scope `workspaces:read` · → 200 · limit 600/300s · free

Returns the workspace and its brand context: identity, audience, tone, value propositions, content angles, keywords, competitors and palette, with source URLs. An archived workspace returns 200 with `archivedAt` set.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The workspace id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "name": "Northwind",
    "websiteUrl": "https://northwind.example",
    "isDefault": true,
    "archivedAt": null,
    "brandContext": {
      "identity": "Inventory forecasting for independent retailers.",
      "audience": "Owner-operators running one to five shops.",
      "tone": "Direct, numerate, no jargon.",
      "valueProps": [
        "Stops dead stock",
        "Reorders before the shelf empties"
      ],
      "contentAngles": [
        "The cost of one stockout",
        "What a good reorder point looks like"
      ],
      "keywords": [
        "inventory forecasting",
        "reorder point",
        "dead stock"
      ],
      "competitors": [
        "Inventory Planner"
      ],
      "palette": [
        "#0b3d2e",
        "#f4f1ea"
      ],
      "sourceUrl": "https://northwind.example",
      "refreshedAt": "2026-08-09T06:00:12Z"
    }
  }
}
```

### PATCH /workspaces/{id}

Correct a workspace’s name, handle, site, logo or timezone. `operationId: patch-workspace`

scope `workspaces:write` · → 200 · limit 600/300s · free

Omitted fields are unchanged. Send `websiteUrl: null` or `logoUrl: null` to clear them; `name`, `slug` and `timezone` cannot be cleared. Changing `websiteUrl` does not re-read the site; call `POST /brand/analyze`. `timezone` defaults to `UTC` and sets how automation posting times are read. An empty body is `400 invalid_input`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The workspace id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `name` | `string` | — | The brand’s display name. |
| `slug` | `string` | — | URL handle, unique in the team. Slugified on save; a taken handle is `400 invalid_input`. |
| `websiteUrl` | `string` | — | Brand site. `null` clears it. Format `uri`. |
| `logoUrl` | `string` | — | Logo URL. `null` clears it. Format `uri`. |
| `timezone` | `string` | — | IANA time zone, for example `Europe/Lisbon`. Schedules in this workspace use it. |

- Changing `websiteUrl` does not update the brand context. Call POST /brand/analyze.

```bash
curl -X PATCH "https://looptake.com/api/v1/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "name": "Northwind Supply",
  "timezone": "Europe/Lisbon"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "name": "Northwind Supply",
    "websiteUrl": "https://northwind.example",
    "logoUrl": null,
    "isDefault": true,
    "archivedAt": null,
    "approvalRequired": false,
    "brandRefreshedAt": "2026-08-12T09:00:00Z",
    "createdAt": "2026-07-01T09:00:00Z"
  }
}
```

### POST /workspaces/{id}/archive

Archive a workspace. `operationId: post-workspace-archive`

scope `workspaces:write` · → 200 · limit 600/300s · free

Pauses a workspace. Nothing is cancelled, but scheduled posts are withheld at their slot and launched automations stop scheduling runs. A post already publishing is not interrupted. Returns the withheld counts. `POST /workspaces/{id}/restore` resumes the work.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The workspace id. Format `id`. |

- Archiving the default workspace is `409` while another workspace is live. Set a new default first with POST /workspaces/{id}/default.
- Archiving the last live workspace is allowed. Calls that omit `workspaceId` then return `400 invalid_input`.
- An already archived workspace is `409`. Archiving frees a workspace slot.
- While archived, these return `409 conflict`: POST /posts, POST /content/{format}, POST /influencers, POST /influencers/{id}/videos, POST /automations and POST /automations/{id}/launch. Reads, cancellations, deletes and suggestion generation still work.

```bash
curl -X POST "https://looptake.com/api/v1/workspaces/d0e2f3a4-5b6c-4d7e-8f90-1a2b3c4d5e6f/archive" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "d0e2f3a4-5b6c-4d7e-8f90-1a2b3c4d5e6f",
    "name": "Northwind Trade",
    "isDefault": false,
    "archivedAt": "2026-08-10T09:12:44Z",
    "withheldPosts": 12,
    "withheldAutomations": 1
  }
}
```

### POST /workspaces/{id}/restore

Restore an archived workspace. `operationId: post-workspace-restore`

scope `workspaces:write` · → 200 · limit 600/300s · free

Un-archives a workspace. Withheld posts whose slot passed are queued to publish now; later posts keep their slot. The workspace does not become the default again.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The workspace id. Format `id`. |

- A workspace that is not archived is `409`.
- Restoring needs a free workspace slot, else `429 quota_exceeded`.
- To resume an automation whose launch was refused while archived, call POST /automations/{id}/launch again.

```bash
curl -X POST "https://looptake.com/api/v1/workspaces/d0e2f3a4-5b6c-4d7e-8f90-1a2b3c4d5e6f/restore" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "d0e2f3a4-5b6c-4d7e-8f90-1a2b3c4d5e6f",
    "name": "Northwind Trade",
    "isDefault": false,
    "archivedAt": null,
    "withheldPosts": 0,
    "withheldAutomations": 0
  }
}
```

### POST /workspaces/{id}/default

Set the team’s default workspace. `operationId: post-workspace-default`

scope `workspaces:write` · → 200 · limit 600/300s · free

Requests that omit `workspaceId` use this workspace. One default per team. An archived workspace cannot be the default.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The workspace id. Format `id`. |

- A key pinned to one workspace gets `403 forbidden_scope`.
- An archived workspace is `409`. Restore it first.

```bash
curl -X POST "https://looptake.com/api/v1/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/default" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "name": "Northwind",
    "isDefault": true,
    "archivedAt": null,
    "withheldPosts": 0,
    "withheldAutomations": 0
  }
}
```

### GET /workspaces/{id}/brand-kit

Read a workspace’s brand kit. `operationId: get-workspace-brand-kit`

scope `workspaces:read` · → 200 · limit 600/300s · free

Returns the render style for this workspace: caption colours, font and position, logo, outro card, watermark and voice. With no kit, returns defaults with `null` colours and `updatedAt: null`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The workspace id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/brand-kit" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "logoAssetId": "a3c1e2d4-5f60-4718-8a9b-0c1d2e3f4a5b",
    "primaryColor": "#ff0066",
    "secondaryColor": "#1a1a1a",
    "textColor": "#ffffff",
    "font": "body",
    "captions": {
      "preset": "karaoke",
      "fill": "#ffffff",
      "stroke": "#000000",
      "highlight": "#ff0066",
      "position": "bottom"
    },
    "voiceId": "narrator-1",
    "outro": {
      "text": "Follow @northwind",
      "logo": true
    },
    "watermark": true,
    "updatedAt": "2026-08-12T09:00:00Z"
  }
}
```

### PATCH /workspaces/{id}/brand-kit

Change a workspace’s brand kit. `operationId: patch-workspace-brand-kit`

scope `workspaces:write` · → 200 · limit 600/300s · free

Omitted fields are unchanged; `null` clears a field. Applies to renders that start after the change. `logoAssetId` must be a PNG image asset in this workspace. Colours are `#rrggbb`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The workspace id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `logoAssetId` | `string` | — | An image asset in this workspace. Used by the outro and the watermark. Format `id`. |
| `primaryColor` | `string` | — | Brand colour, `#rrggbb`. Fills the outro card. |
| `secondaryColor` | `string` | — | Second brand colour, `#rrggbb`. |
| `textColor` | `string` | — | Outro text colour, `#rrggbb`. |
| `font` | `string` | — | `display`, `body` or `mono`. |
| `captions` | `object` | — | `preset` (`karaoke` or `block`), `fill`, `stroke`, `highlight` (colours) and `position` (`top`, `middle`, `bottom`). |
| `voiceId` | `string` | — | The voice used when a request names none. |
| `outro` | `object` | — | `{ text, logo }`: a 2 second end card. `null` removes it. |
| `watermark` | `boolean` | — | Draws the logo, or the workspace name, in the corner. |

- A colour that is not `#rrggbb`, an unknown font or a logo from another workspace is `400 invalid_input`.

```bash
curl -X PATCH "https://looptake.com/api/v1/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/brand-kit" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "primaryColor": "#ff0066",
  "captions": {
    "highlight": "#ff0066"
  },
  "watermark": true
}'
```

```json
{
  "success": true,
  "data": {
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "logoAssetId": "a3c1e2d4-5f60-4718-8a9b-0c1d2e3f4a5b",
    "primaryColor": "#ff0066",
    "secondaryColor": "#1a1a1a",
    "textColor": "#ffffff",
    "font": "body",
    "captions": {
      "preset": "karaoke",
      "fill": "#ffffff",
      "stroke": "#000000",
      "highlight": "#ff0066",
      "position": "bottom"
    },
    "voiceId": "narrator-1",
    "outro": {
      "text": "Follow @northwind",
      "logo": true
    },
    "watermark": true,
    "updatedAt": "2026-08-12T09:00:00Z"
  }
}
```

### DELETE /workspaces/{id}/brand-kit

Reset a workspace’s brand kit. `operationId: delete-workspace-brand-kit`

scope `workspaces:write` · → 200 · limit 600/300s · free

Removes the kit, so later renders use the house look.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The workspace id. Format `id`. |

```bash
curl -X DELETE "https://looptake.com/api/v1/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/brand-kit" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "removed": true
  }
}
```

## Social accounts

The team’s ViceVox connection, the accounts connected through it, and whether each can still publish.

### GET /accounts

List connected social accounts. `operationId: get-accounts`

scope `accounts:read` · → 200 · limit 600/300s · free

Returns the accounts connected through ViceVox. Each has `platform: "vicevox"` and the network in `vicevoxPlatform`. Put their ids under `selectedAccounts.vicevox`. Every account posts with the team’s ViceVox connection (GET /vicevox). Add and disconnect accounts in the web app. Connecting an account again keeps its id.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `ownerType` | `enum` | — | Brand accounts or accounts that belong to an AI influencer. One of: `brand`, `influencer`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

- `status` is `connected`, `expired` (Looptake stopped posting to it) or `revoked` (disconnected). Only a `connected` account publishes, and only while the team’s ViceVox connection works.
- `lastError` is why Looptake marked the account `expired`. It is `null` while the account is connected.

```bash
curl "https://looptake.com/api/v1/accounts" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "ff9d429b-07c5-4320-a98c-ac6e1791b828",
      "platform": "vicevox",
      "handle": "@northwind",
      "vicevoxPlatform": "tiktok",
      "displayName": "Northwind",
      "avatarUrl": null,
      "ownerType": "brand",
      "influencerId": null,
      "status": "connected",
      "lastError": null
    },
    {
      "id": "1c74c860-000b-4136-88a7-a17f31019346",
      "platform": "vicevox",
      "handle": "Northwind",
      "vicevoxPlatform": "youtube",
      "displayName": "Northwind",
      "avatarUrl": null,
      "ownerType": "brand",
      "influencerId": null,
      "status": "revoked",
      "lastError": null
    }
  ]
}
```

### GET /vicevox

Read the team’s ViceVox connection. `operationId: get-vicevox`

scope `accounts:read` · → 200 · limit 600/300s · free

Every post goes out through ViceVox, with one connection per team. The team connects in the web app, where a person approves Looptake in ViceVox, or with a ViceVox API key (POST /vicevox/api-key). `connection` is `null` until then. No token is returned.

- `method` is `oauth` (approved in ViceVox) or `key` (a pasted ViceVox API key). `status` is `connected` or `needsReconnect`; `message` then says why, for example when the grant was revoked in ViceVox. Nothing posts until the team connects again.
- `missingScopes` lists the ViceVox permissions Looptake needs and did not get: `content_read`, `content_write` and `content_publish`.
- `oauth.available` is `false` when ViceVox cannot send a person back to this instance (a self-hosted instance on plain http). Use an API key there.

```bash
curl "https://looptake.com/api/v1/vicevox" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "connection": {
      "method": "oauth",
      "status": "connected",
      "organization": "Northwind",
      "scopes": [
        "content_read",
        "content_write",
        "content_publish"
      ],
      "missingScopes": [],
      "message": null,
      "connectedAt": "2026-12-01T09:00:00Z"
    },
    "oauth": {
      "available": true,
      "reason": null
    }
  }
}
```

### POST /vicevox/api-key

Connect ViceVox with an API key. `operationId: post-vicevox-api-key`

scope `accounts:write` · → 200 · limit 600/300s · free

Checks the key with ViceVox, then makes it the team’s ViceVox connection and revokes the OAuth grant it replaces. The key needs `content_read`, `content_write` and `content_publish`. Looptake stores the key encrypted. Returns the same shape as GET /vicevox.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `vicevoxKey` | `string` | yes | A ViceVox API key. It starts with `btk1_`. |

- A key ViceVox refuses, or one without the permissions to post, is a 400 that says what to fix. The team’s connection stays as it was.

```bash
curl -X POST "https://looptake.com/api/v1/vicevox/api-key" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "vicevoxKey": "btk1_xxxxxxxxxxx_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
}'
```

```json
{
  "success": true,
  "data": {
    "connection": {
      "method": "key",
      "status": "connected",
      "organization": "Northwind",
      "scopes": [
        "content_read",
        "content_write",
        "content_publish"
      ],
      "missingScopes": [],
      "message": null,
      "connectedAt": "2026-12-01T09:00:00Z"
    },
    "oauth": {
      "available": true,
      "reason": null
    }
  }
}
```

## Generations

Suggestions: a caption, a post body, hashtags, a rationale and a deck. Accepting one turns it into content.

### POST /generations

Generate suggestions. `operationId: post-generations`

scope `generations:write` · → 201 · limit 10/300s · uses the plan per language-model call

Synchronous. Returns finished suggestions, each with caption, platform body, hashtags, hook score, angle and, for a Turbo format, a deck. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up. Rate limited to 10 requests per 300 seconds.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `count` | `integer 1-10` | — | How many suggestions to return. Default `3`. |
| `format` | `enum` | — | Format for every suggestion. Default: a mix chosen from the brand context. One of: `walloftext`, `slideshow`, `greenscreen`, `talkinghead`, `ugc`, `characterswap`, `listicle`, `ranking`, `askmeanything`, `splitscreen`, `grid2x2`, `fadein`, `hookdemo`, `interview`, `productspokesperson`, `greenscreenmobile`, `clonevideo`, `statvideo`. |
| `prompt` | `string` | — | Brief for this batch. Required in practice when the workspace has no brand profile. |
| `influencerId` | `string` | — | Writes in this AI influencer’s voice. Format `id`. |
| `workspaceId` | `string` | — | Workspace to write for. Defaults to the key’s default workspace. Format `id`. |

- The deck is returned only by GET /generations/{id}.
- A batch of any size counts as one request.
- Each suggestion has a brand-safety `review`: `pass`, `flagged` or `withheld`. A withheld suggestion cannot be accepted. The batch always has `count` suggestions.

```bash
curl -X POST "https://looptake.com/api/v1/generations" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "count": 2,
  "format": "walloftext"
}'
```

```json
{
  "success": true,
  "data": [
    {
      "id": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "format": "walloftext",
      "caption": "One stockout costs more than a year of forecasting",
      "postCaption": "The maths nobody runs before they run out.",
      "hashtags": [
        "#retail",
        "#inventory",
        "#smallbusiness"
      ],
      "why": "The pricing objection, answered with the cost of the alternative.",
      "angle": "The cost of one stockout",
      "score": 78,
      "status": "pending",
      "review": {
        "verdict": "pass",
        "findings": []
      },
      "createdAt": "2026-08-12T11:05:02Z"
    },
    {
      "id": "be40861b-3bd3-4b0a-b35f-1aa8835e78eb",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "format": "walloftext",
      "caption": "Your reorder point is a guess. Here is the number.",
      "postCaption": "Three inputs, one number, no spreadsheet.",
      "hashtags": [
        "#inventory",
        "#retailtips"
      ],
      "why": "Teaches the concept the product automates.",
      "angle": "What a good reorder point looks like",
      "score": 71,
      "status": "pending",
      "review": {
        "verdict": "withheld",
        "findings": [
          {
            "rule": "unsupported_claim",
            "severity": "withhold",
            "origin": "rule",
            "quote": "Your reorder point is a guess. Here is the number.",
            "detail": "`guaranteed` asserts something about the product that nothing in the brand context says"
          }
        ]
      },
      "createdAt": "2026-08-12T11:05:02Z"
    }
  ]
}
```

### POST /videos

Make a video from one sentence. `operationId: post-videos`

scope `generations:write` · → 202 · limit 10/300s · uses the plan per AI still · honours `Idempotency-Key` · **poll `statusUrl`**

Makes a 9:16 video from a prompt; no brand profile needed. Returns at once; poll GET /videos/{id}. The writing model is billed from its receipt. An explicit `walloftext` format without voice reserves nothing more. Other formats reserve usage for an AI still and a music track; voice adds usage per started 15 seconds; `broll` adds usage per cutaway. Unused usage is released when done, and all of it on failure.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | yes | The video idea. Up to 600 characters. |
| `length` | `enum` | — | Target length. One of: `15s`, `30s`, `60s`. Default `30s`. |
| `format` | `enum` | — | Default `auto`: the agent picks. One of: `auto`, `walloftext`, `slideshow`, `greenscreen`, `listicle`, `ranking`, `splitscreen`, `askmeanything`, `statvideo`, `fadein`. |
| `language` | `string` | — | Language of the script, voice and captions. Default `en`. |
| `voice` | `string` | — | A voice id such as `nova`. Left out, no voice-over. |
| `count` | `integer 1-4` | — | How many videos to make from the best hooks. Default `1`. |
| `broll` | `integer 0-2` | — | AI B-roll cutaways per video: 2 to 4 seconds of generated footage behind the text, each under a spoken sentence that describes something filmable. Needs `voice`. Each cutaway uses the plan; one that is not made or not used is released. A script with nothing filmable gets none. Default `0`. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

- Studio formats such as talking heads use POST /content/{kind}.
- With no voice, if the team cannot cover the still and music, the video is made without them and costs only the writing model.
- Each output lists its cutaways in `broll`: the time span, the sentence (`text`), the prompt, and `dropped` with the reason when one was not used.

```bash
curl -X POST "https://looptake.com/api/v1/videos" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "prompt": "Three mistakes new runners make, and the fix for each",
  "length": "30s"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "3f2b8f4e-6a51-4c55-9d0b-5c0f1b7e2a10",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "prompt": "Three mistakes new runners make, and the fix for each",
    "length": "30s",
    "format": null,
    "status": "queued",
    "stage": "hook",
    "stages": [
      "hook",
      "script",
      "visuals",
      "voice",
      "captions",
      "music",
      "render"
    ],
    "progress": 0,
    "viralScore": null,
    "hooks": [],
    "outputs": [],
    "statusUrl": "https://looptake.com/api/v1/videos/3f2b8f4e-6a51-4c55-9d0b-5c0f1b7e2a10"
  }
}
```

### POST /remix

Remix a viral video onto your topic. `operationId: post-remix`

scope `generations:write` · → 202 · limit 10/300s · uses the plan per AI still · honours `Idempotency-Key` · **poll `statusUrl`**

Reads the public title, caption and author of a TikTok, YouTube or Instagram link, extracts its structure (hook, beats, pacing, format, on-screen text) and makes a new video on your topic with that structure. The source video is not downloaded. Default topic: the workspace brand. Poll GET /videos/{id}; `source.structure` shows what was copied. Uses the plan as POST /videos does: the writing model at its receipt, the still, the music, the voice per started 15 seconds and each B-roll cutaway.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `url` | `string` | yes | Source video: a TikTok, YouTube or Instagram link, or any page with og tags. Format `uri`. |
| `topic` | `string` | — | Topic of your video. Default: the workspace brand; required if the workspace has no brand. |
| `length` | `enum` | — | Target length. One of: `15s`, `30s`, `60s`. Default `30s`. |
| `format` | `enum` | — | Default `auto`: taken from the source structure. One of: `auto`, `walloftext`, `slideshow`, `greenscreen`, `listicle`, `ranking`, `splitscreen`, `askmeanything`, `statvideo`, `fadein`. |
| `language` | `string` | — | Language of the script, voice and captions. Default `en`. |
| `voice` | `string` | — | A voice id such as `nova`. Left out, no voice-over. |
| `count` | `integer 1-4` | — | How many videos to make. Default `1`. |
| `broll` | `integer 0-2` | — | AI B-roll cutaways per video, as for POST /videos. Needs `voice`. Each cutaway uses the plan; one that is not made or not used is released. Default `0`. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/remix" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "url": "https://www.tiktok.com/@runcoach/video/7412345678901234567",
  "topic": "Meal prep for night-shift nurses"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "5c1d7a0e-1f2b-4c3d-8e9f-0a1b2c3d4e5f",
    "kind": "remix",
    "prompt": "Meal prep for night-shift nurses",
    "source": {
      "url": "https://www.tiktok.com/@runcoach/video/7412345678901234567",
      "platform": "tiktok",
      "topic": "Meal prep for night-shift nurses"
    },
    "status": "queued",
    "stage": "hook",
    "progress": 0,
    "statusUrl": "https://looptake.com/api/v1/videos/5c1d7a0e-1f2b-4c3d-8e9f-0a1b2c3d4e5f"
  }
}
```

### POST /clips

Cut a long video into shorts. `operationId: post-clips`

scope `generations:write` · → 202 · limit 10/300s · uses the plan per minute of source video · honours `Idempotency-Key` · **poll `statusUrl`**

Cuts a video asset or public media URL into 15 to 60 second 9:16 clips with word-timed captions in your brand kit style. Each clip is a content item with a viral score. Uses the plan per started minute of source, plus the model that picks the moments, at its receipt. The known length is reserved, or up to 60 minutes if unknown; the rest is released. Poll GET /videos/{id}.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `assetId` | `string` | — | A video in the asset library. Send this or `mediaUrl`. Format `id`. |
| `mediaUrl` | `string` | — | A public URL of the video file, up to 200 MB. Send this or `assetId`. Format `uri`. |
| `count` | `integer 1-10` | — | How many clips to cut. Default `3`. |
| `length` | `enum` | — | Maximum clip length. Minimum is 15 seconds. One of: `15s`, `30s`, `60s`. Default `60s`. |
| `language` | `string` | — | Language of the speech, titles and hooks. Default `en`. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

- Each output carries `startMs`, `endMs`, `title`, `hook`, `viralScore`, `contentId` and `previewUrl`.
- A source longer than the reservation fails and the whole reservation is released.

```bash
curl -X POST "https://looptake.com/api/v1/clips" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "mediaUrl": "https://cdn.example.com/podcast-ep-12.mp4",
  "count": 5
}'
```

```json
{
  "success": true,
  "data": {
    "id": "9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d",
    "kind": "clip",
    "prompt": "Clips from podcast-ep-12.mp4",
    "count": 5,
    "status": "queued",
    "stage": "ingest",
    "stages": [
      "ingest",
      "transcribe",
      "select",
      "cut"
    ],
    "progress": 0,
    "statusUrl": "https://looptake.com/api/v1/videos/9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d"
  }
}
```

### POST /videos/bulk

Make up to 100 videos from a CSV. `operationId: post-videos-bulk`

scope `generations:write` · → 202 · limit 10/300s · uses the plan per AI still · honours `Idempotency-Key` · **poll `statusUrl`**

Send JSON `{ csv }` or `{ rows }`, a `text/csv` body, or a multipart form with a `file` field. Columns: `prompt` (required), `length`, `format`, `schedule_at`, `accounts`, `voice`, `language`, `made_for_kids`, `broll`. All rows are validated first; one bad row creates nothing and the 400 lists every bad row. A row with `schedule_at` and `accounts` posts when its video is ready. `accounts` takes account ids, network names such as `tiktok`, or `vicevox` for every connected account. `made_for_kids` is sent as `declarations.madeForKids`. Poll GET /videos/bulk/{id}. Each row uses the plan as POST /videos does and reserves its own usage, `broll` included; each video releases what it did not use.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `csv` | `string` | — | The CSV text, with a header row. Send this or `rows`. |
| `rows` | `object[]` | — | Rows as objects with the same keys as the CSV columns. Send this or `csv`. |
| `timezone` | `string` | — | IANA zone for a `schedule_at` with no offset. Default `UTC`. Format `timezone`. |
| `validateOnly` | `boolean` | — | Validates the rows and creates nothing. Default `false`. |
| `broll` | `integer 0-2` | — | AI B-roll cutaways, as for POST /videos, for each row with a `voice` and no `broll` of its own. A row without a voice gets none. Each cutaway uses the plan. Default `0`. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

- A row’s `broll` (0 to 2) wins over the batch’s and needs the row’s `voice`; the errors are those of POST /videos.

```bash
curl -X POST "https://looptake.com/api/v1/videos/bulk" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "csv": "prompt,length,schedule_at,accounts\n\"Three tips for new runners\",30s,2026-11-02T09:00:00Z,tiktok\n"
}'
```

```json
{
  "success": true,
  "data": {
    "batchId": "2b4c6d8e-0f1a-4b3c-9d5e-7f8a9b0c1d2e",
    "total": 1,
    "queued": 1,
    "running": 0,
    "ready": 0,
    "failed": 0,
    "progress": 0,
    "done": false,
    "statusUrl": "https://looptake.com/api/v1/videos/bulk/2b4c6d8e-0f1a-4b3c-9d5e-7f8a9b0c1d2e",
    "videos": [
      {
        "id": "6e5d4c3b-2a19-4807-b6f5-e4d3c2b1a090",
        "prompt": "Three tips for new runners",
        "status": "queued",
        "stage": "hook",
        "progress": 0,
        "scheduleAt": "2026-11-02T09:00:00Z"
      }
    ]
  }
}
```

### POST /videos/{id}/edit

Re-render a video from edited scenes. `operationId: post-video-edit`

scope `generations:write` · → 202 · limit 10/300s · uses the plan per AI still · honours `Idempotency-Key` · **poll `statusUrl`**

Makes a new video from your scenes, in the format of a ready video. Scene 1 is the hook. No AI rewrite. Poll GET /videos/{id} with the new id. Costs as POST /videos; unused usage is released. B-roll cutaways the original already has are reused, not paid for again, where the edit still says their sentence.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The video to edit, from POST /videos or POST /remix. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `scenes` | `object[]` | yes | Objects `{ text }`, 1 to 200 characters each, hook first. |
| `outputIndex` | `integer 0-3` | — | Which output of the video to edit. Default `0`. |
| `voice` | `string` | — | A voice id. Left out, the original voice; `null`, no voice-over. |
| `music` | `boolean` | — | Adds a music track. Default `true`. |
| `broll` | `integer 0-2` | — | AI B-roll cutaways, 0 to 2. Needs a voice. Left out, as many as the original asked for, or none when the edit has no voice; `0` removes them. |

- The video must be `ready`, else `409`. Clips cannot be edited.
- When the format cannot show every scene, each scene gets its own frame.
- B-roll is reserved per cutaway. A cutaway of the original whose sentence the new voice-over still says, with the same words, is placed again from the same clip and re-timed to the new voice; it is marked `reused: true` in the output’s `broll`, and its hold goes back. A cutaway whose sentence changed or went, or whose clip the provider no longer keeps, is made again and charged. An edit that keeps the narration pays nothing for B-roll.

```bash
curl -X POST "https://looptake.com/api/v1/videos/3f2b8f4e-6a51-4c55-9d0b-5c0f1b7e2a10/edit" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "scenes": [
    {
      "text": "New runners make these three mistakes"
    },
    {
      "text": "Too fast, too soon"
    },
    {
      "text": "No rest days"
    }
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "id": "7d1e2f3a-4b5c-4d6e-8f70-81a2b3c4d5e6",
    "kind": "edit",
    "source": {
      "creationId": "3f2b8f4e-6a51-4c55-9d0b-5c0f1b7e2a10",
      "outputIndex": 0,
      "scenes": [
        "New runners make these three mistakes",
        "Too fast, too soon",
        "No rest days"
      ],
      "music": true
    },
    "status": "queued",
    "stage": "visuals",
    "stages": [
      "visuals",
      "voice",
      "captions",
      "music",
      "render"
    ],
    "progress": 0,
    "statusUrl": "https://looptake.com/api/v1/videos/7d1e2f3a-4b5c-4d6e-8f70-81a2b3c4d5e6"
  }
}
```

### GET /videos/bulk/{id}

Read a bulk batch’s progress. `operationId: get-videos-bulk`

scope `generations:read` · → 200 · limit 600/300s · free

Returns counts by status, average `progress`, `done` (true when every row is `ready` or `failed`), and each row’s status and outputs.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The batch id from POST /videos/bulk. Format `id`. |

```bash
curl "https://looptake.com/api/v1/videos/bulk/2b4c6d8e-0f1a-4b3c-9d5e-7f8a9b0c1d2e" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "batchId": "2b4c6d8e-0f1a-4b3c-9d5e-7f8a9b0c1d2e",
    "total": 2,
    "queued": 0,
    "running": 1,
    "ready": 1,
    "failed": 0,
    "progress": 70,
    "done": false,
    "videos": []
  }
}
```

### GET /generations

List suggestions. `operationId: get-generations`

scope `generations:read` · → 200 · limit 10/300s · free · paginated

Excludes suggestions owned by an automation; read those with GET /automations/{id}/posts.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `status` | `enum` | — | Filters by lifecycle status. One of: `pending`, `accepted`, `scheduled`, `discarded`. |
| `page` | `integer` | — | One-based page number. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Items per page. Default `20`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl "https://looptake.com/api/v1/generations?status=pending&limit=1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
      "format": "walloftext",
      "caption": "One stockout costs more than a year of forecasting",
      "hashtags": [
        "#retail",
        "#inventory"
      ],
      "score": 78,
      "status": "pending",
      "reviewVerdict": "pass",
      "automationId": null,
      "createdAt": "2026-08-12T11:05:02Z"
    }
  ],
  "pagination": {
    "total": 34,
    "page": 1,
    "limit": 1,
    "pages": 34
  }
}
```

### GET /generations/{id}

Read one suggestion in full. `operationId: get-generation`

scope `generations:read` · → 200 · limit 10/300s · free

Adds the rationale, the deck and the full brand-safety review. The deck is the editable render blueprint; an edited deck sent to POST /posts renders as sent. The review has one finding per problem, with the quoted phrase.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The suggestion id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/generations/6522d1ec-2c11-4d3a-b078-6f6cfe9f217b" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
    "format": "walloftext",
    "caption": "One stockout costs more than a year of forecasting",
    "postCaption": "The maths nobody runs before they run out.",
    "hashtags": [
      "#retail",
      "#inventory",
      "#smallbusiness"
    ],
    "why": "The pricing objection, answered with the cost of the alternative.",
    "angle": "The cost of one stockout",
    "score": 78,
    "status": "pending",
    "review": {
      "verdict": "pass",
      "findings": []
    },
    "deck": {
      "version": 1,
      "ratio": "9:16",
      "durationMs": 8000,
      "fps": 30,
      "background": {
        "kind": "clip",
        "src": "a7273471-d932-4f9a-958e-79abdd1f3fd7"
      },
      "slides": [
        {
          "startMs": 0,
          "endMs": 8000,
          "boxes": [
            {
              "id": "hook",
              "text": "One stockout costs more than a year of forecasting",
              "rect": {
                "x": 0.08,
                "y": 0.18,
                "w": 0.84,
                "h": 0.34
              }
            }
          ]
        }
      ],
      "captions": {
        "enabled": true,
        "style": "karaoke",
        "position": 0.78
      }
    }
  }
}
```

### POST /generations/{id}/accept

Accept a suggestion into content. `operationId: post-generation-accept`

scope `generations:write` · → 201 · limit 10/300s · free

Turns a suggestion into a content piece and returns its `contentId` for POST /posts. Counts against the team’s monthly content limit. A Studio format starts rendering.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The suggestion id. Format `id`. |

- Accepting twice returns the same content id.
- A withheld suggestion is `409 conflict` and uses no quota. POST /posts with its `suggestionId` is refused the same way.

```bash
curl -X POST "https://looptake.com/api/v1/generations/6522d1ec-2c11-4d3a-b078-6f6cfe9f217b/accept" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "contentId": "c02119cb-ed7a-40ed-87fe-c18edc1fa1a2",
    "generationId": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
    "format": "walloftext",
    "renderStatus": "pending"
  }
}
```

### POST /generations/{id}/variants

Create A/B hook variants. `operationId: post-generation-variants`

scope `generations:write` · → 201 · limit 10/300s · uses the plan per language-model call

Rewrites only the hook. Angle, deck, format and hashtags are kept. Each variant is a new suggestion with its own id and hook score. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The suggestion to vary. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `count` | `integer 2-5` | — | How many variants to write. Default `3`. |

```bash
curl -X POST "https://looptake.com/api/v1/generations/6522d1ec-2c11-4d3a-b078-6f6cfe9f217b/variants" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "count": 2
}'
```

```json
{
  "success": true,
  "data": [
    {
      "id": "ba2bfff0-0078-45f8-8352-0967f185cba5",
      "remixSource": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
      "caption": "The stockout you did not budget for",
      "score": 74,
      "status": "pending",
      "reviewVerdict": "pass"
    },
    {
      "id": "e70157dd-5ee2-4667-a594-61f9c20ebaf7",
      "remixSource": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
      "caption": "Empty shelf, full warehouse. Both cost the same.",
      "score": 81,
      "status": "pending"
    }
  ]
}
```

## Posts and calendar

Scheduling and publishing through ViceVox, with one result row per account and the analytics that came back.

### POST /posts

Create and schedule a post. `operationId: post-posts`

scope `posts:write` · → 201 · limit 60/300s · free · honours `Idempotency-Key`

Needs one content source. If more than one is sent, the first in this order wins: `suggestionId`, `contentId`, `deck` with `format`, `videoUrl` or `images`. A `deck`, `videoUrl` or `images` post returns 202 with a `statusUrl` while the media is rendered or fetched.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `suggestionId` | `string` | — | Source 1. Accepts the suggestion and posts it. Format `id`. |
| `contentId` | `string` | — | Source 2. An accepted content piece. Format `id`. |
| `deck` | `object` | — | Source 3. A render blueprint. Needs `format`. Returns 202. |
| `format` | `enum` | — | Required with `deck`, ignored otherwise. One of: `walloftext`, `slideshow`, `greenscreen`, `talkinghead`, `ugc`, `characterswap`, `listicle`, `ranking`, `askmeanything`, `splitscreen`, `grid2x2`, `fadein`, `hookdemo`, `interview`, `productspokesperson`, `greenscreenmobile`, `clonevideo`, `statvideo`. |
| `videoUrl` | `string` | — | Source 4. A media URL, copied to our storage before publishing. Returns 202. Format `uri`. |
| `images` | `string[]` | — | Source 4. Image URLs. Only the first image is published, as a single still; the rest are stored but not sent. Returns 202. |
| `thumbnailUrl` | `string` | — | A cover image, stored and shown in the app. No network receives it. Used only with `videoUrl`. Format `uri`. |
| `selectedAccounts` | `object` | yes | Account ids from GET /accounts under the `vicevox` key, for example `{"vicevox":["…"]}`. At least one id. Any other key is a 400: connect the account through ViceVox. |
| `schedule` | `enum` | — | `asap` publishes when the render finishes (status `queued`). `scheduled` publishes at `scheduledTime`. `draft` saves it and publishes nothing until POST /posts/{id}/publish; a draft with a `scheduledTime` then goes out at that time. One of: `asap`, `scheduled`, `draft`. Default `asap`. |
| `scheduledTime` | `string` | — | ISO 8601, in the future. Required for `scheduled`, optional for `draft`. Format `date-time`. |
| `timezone` | `string` | — | IANA zone for the schedule, for example Europe/Lisbon. Default `UTC`. Format `timezone`. |
| `caption` | `string` | — | The post text. Caption and hashtags together are at most 5,000 UTF-16 units, 2,200 for TikTok and Instagram accounts. |
| `hashtags` | `string[]` | — | Appended to the caption, each with one leading #. At most 30, 15 for YouTube accounts. |
| `perPlatform` | `object` | — | `caption`, `hashtags`, `title`, `visibility` and `destination` for every account of the post, under the `vicevox` key, for example `{"vicevox":{"title":"…","visibility":"private"}}`. Omitted fields inherit the post’s. Any other key is a 400. `title` goes to YouTube, Pinterest and Reddit. It is at most 300 units, 100 for YouTube and Pinterest accounts, and is never cut; without one, the first caption line is used, cut to 100 units for YouTube and Pinterest. Each value must suit each account’s `vicevoxPlatform`: `visibility` is `public`, `unlisted` or `private` on YouTube, `public`, `followers` or `private` on TikTok, and `public` on Instagram. `destination` is a page, board, channel or community, required on Reddit and Discord. |
| `ownerType` | `enum` | — | Whose accounts publish the post. One of: `brand`, `influencer`. Default `brand`. |
| `influencerId` | `string` | — | Required when `ownerType` is `influencer`. Format `id`. |
| `tiktokOptions` | `object` | — | Options for TikTok accounts: `disableComment`, `disableDuet`, `disableStitch`, or `allowComments`, `allowDuet`, `allowStitch`. Omitted options use the account default. |
| `declarations` | `object` | — | What the account holder states about the video. ViceVox sends each to the networks that take it: `madeForKids` to YouTube, `aiGenerated` to TikTok and Instagram, `containsSyntheticMedia` to YouTube, `brandedContent` (paid partnership) and `brandOrganic` (own business) to TikTok. None is required. Omitted values are not sent. An unknown key is a 400. |
| `workspaceId` | `string` | — | Workspace for the post. Format `id`. |

- `approvalStatus`: `pending` means a person must release the post; it does not publish at its time. `null` means no approval is needed.
- A `deck`, `videoUrl` or `images` post returns 202. Poll `statusUrl` until the status is terminal.
- Media URLs are fetched once, at creation. A URL that redirects to a private address, is not a video or image, or is over 200 MB fails the render with the reason on the post.
- Each account’s network sets the limits. TikTok takes 3 seconds to 10 minutes in 9:16, 1:1 or 16:9. Instagram takes 3 seconds to 15 minutes in 9:16. YouTube takes up to 3 minutes in 9:16. Other networks take up to 15 minutes in any of the three. A known length or frame outside them is a 400 that names the network; one measured later fails the post before publishing.
- An unknown field is a 400.
- Honours `Idempotency-Key`. Same key and body replays the response; same key with a different body is 409.
- Sixty requests per 300 seconds per key.

```bash
curl -X POST "https://looptake.com/api/v1/posts" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "suggestionId": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
  "selectedAccounts": {
    "vicevox": [
      "ff9d429b-07c5-4320-a98c-ac6e1791b828",
      "1c74c860-000b-4136-88a7-a17f31019346"
    ]
  },
  "schedule": "scheduled",
  "scheduledTime": "2026-09-01T15:00:00Z",
  "timezone": "Europe/Lisbon",
  "declarations": {
    "madeForKids": false,
    "brandedContent": true,
    "aiGenerated": true,
    "containsSyntheticMedia": true
  }
}'
```

```json
{
  "success": true,
  "data": {
    "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
    "status": "scheduled",
    "renderStatus": "pending",
    "scheduledTime": "2026-09-01T15:00:00Z",
    "timezone": "Europe/Lisbon",
    "approvalStatus": "pending",
    "statusUrl": "https://looptake.com/api/v1/posts/973821cf-5cc7-44f7-8795-e68da31c59ef",
    "targets": [
      {
        "accountId": "ff9d429b-07c5-4320-a98c-ac6e1791b828",
        "platform": "vicevox",
        "vicevoxPlatform": "tiktok",
        "status": "scheduled"
      },
      {
        "accountId": "1c74c860-000b-4136-88a7-a17f31019346",
        "platform": "vicevox",
        "vicevoxPlatform": "youtube",
        "status": "scheduled"
      }
    ]
  }
}
```

### POST /posts/preview

See what each account would receive, before the post exists. `operationId: post-posts-preview`

scope `posts:write` · → 200 · limit 60/300s · free

Takes a `POST /posts` body and returns the publish request ViceVox would get for each selected account: text, title, visibility, destination, TikTok options and declarations. A field ViceVox does not send to the account’s network is `null`. Writes, queues and charges nothing. A caption too long or a video the account’s network would refuse is a `refusal` on that target with a 200 overall. Other errors match `POST /posts`.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `selectedAccounts` | `object` | yes | Account ids under `vicevox`, as on `POST /posts`. One target is returned per account. |
| `contentId` | `string` | — | A rendered content piece. Its length and aspect ratio are checked; see `measured`. Format `id`. |
| `caption` | `string` | — | Caption body, trimmed. Empty if not sent. |
| `hashtags` | `string[]` | — | Appended to `bodyText`, each with one leading #. |
| `perPlatform` | `object` | — | As on `POST /posts`. Each target returns its own `bodyText` and `title`. |
| `tiktokOptions` | `object` | — | As on `POST /posts`. Returns the values the publisher would send. |
| `declarations` | `object` | — | As on `POST /posts`. Each target lists the ones its network takes, with null where none was stated. |
| `workspaceId` | `string` | — | Workspace of the accounts. Format `id`. |

- `bodyText` is the caption and hashtags as sent.
- `title` is `perPlatform.vicevox.title`, or else the first caption line. It is `null` except on YouTube, Pinterest and Reddit accounts.
- `privacy` is `perPlatform.vicevox.visibility`, or `public`.
- `interaction` is the TikTok options. It is `null` except on TikTok accounts.
- `coverMs` is the frame TikTok and Instagram accounts get as the cover: the poster of a video Looptake rendered. It is `null` for an uploaded video and on other networks.
- `declarations` lists the declarations the account’s network takes; see `POST /posts`.
- `notSent` lists accepted fields that no network receives: `thumbnailUrl`, and `images[1:]` (only the first image is published).
- `measured` is false unless `contentId` names a finished render. Length and shape checks then run at ingest and at publish.
- `refusal` is the reason a target will not publish. Other targets still publish.
- An unknown field is a 400.
- Sixty requests per 300 seconds per key, shared with the rest of `/posts`.

```bash
curl -X POST "https://looptake.com/api/v1/posts/preview" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "selectedAccounts": {
    "vicevox": [
      "ff9d429b-07c5-4320-a98c-ac6e1791b828",
      "1c74c860-000b-4136-88a7-a17f31019346"
    ]
  },
  "caption": "One stockout costs more than a year of forecasting",
  "hashtags": [
    "retail",
    "ops"
  ],
  "perPlatform": {
    "vicevox": {
      "title": "Your stockroom is lying to you"
    }
  },
  "declarations": {
    "brandedContent": true,
    "aiGenerated": true
  }
}'
```

```json
{
  "success": true,
  "data": {
    "measured": false,
    "durationSeconds": null,
    "ratio": null,
    "notSent": [
      "thumbnailUrl",
      "images[1:]"
    ],
    "targets": [
      {
        "accountId": "ff9d429b-07c5-4320-a98c-ac6e1791b828",
        "platform": "vicevox",
        "vicevoxPlatform": "tiktok",
        "bodyText": "One stockout costs more than a year of forecasting #retail #ops",
        "title": null,
        "privacy": "public",
        "destination": null,
        "interaction": {
          "disableComment": false,
          "disableDuet": false,
          "disableStitch": false
        },
        "declarations": [
          {
            "field": "declarations.brandedContent",
            "stated": true
          },
          {
            "field": "declarations.brandOrganic",
            "stated": null
          },
          {
            "field": "declarations.aiGenerated",
            "stated": true
          }
        ],
        "coverMs": null,
        "refusal": null
      },
      {
        "accountId": "1c74c860-000b-4136-88a7-a17f31019346",
        "platform": "vicevox",
        "vicevoxPlatform": "youtube",
        "bodyText": "One stockout costs more than a year of forecasting #retail #ops",
        "title": "Your stockroom is lying to you",
        "privacy": "public",
        "destination": null,
        "interaction": null,
        "declarations": [
          {
            "field": "declarations.madeForKids",
            "stated": null
          },
          {
            "field": "declarations.containsSyntheticMedia",
            "stated": null
          }
        ],
        "coverMs": null,
        "refusal": null
      }
    ]
  }
}
```

### POST /posts/import

Turn a spreadsheet into a calendar, all of it or none of it. `operationId: post-posts-import`

scope `posts:write` · → 200 · limit 60/300s · free · honours `Idempotency-Key`

One CSV, up to 100 rows, in one transaction. Columns: `caption` and `videoUrl` (required in every row), and optional `scheduledTime` and `hashtags`, in any order. An unknown column is a 400. All rows are validated first; one bad row imports nothing and the 400 lists every bad row. Posts are saved as drafts unless `schedule` is `scheduled`.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `csv` | `string` | yes | CSV text with a header row. The ceiling is 512 KB maximum; a larger body is a 400. |
| `selectedAccounts` | `object` | yes | Account ids under `vicevox`, as on `POST /posts`. Applies to every row. |
| `schedule` | `enum` | — | `draft` (default) saves every post as a draft; publish each with POST /posts/{id}/publish. `scheduled` publishes each row at its `scheduledTime`, which every row then needs. No `asap`. One of: `draft`, `scheduled`. Default `draft`. |
| `timezone` | `string` | — | IANA zone for the file’s times and the stored posts. Required when the file has a `scheduledTime` column. A full ISO 8601 time with an offset uses its own offset. With no `scheduledTime` column, the workspace zone is used. Format `timezone`. |
| `declarations` | `object` | — | As on `POST /posts`, one value for the whole file. |
| `validateOnly` | `boolean` | — | Validates the file and writes nothing. Each entry has its line and resolved UTC `scheduledTime`; `imported` is 0 and no entry has an `id`. Use it to check the time zone. Default `false`. |
| `workspaceId` | `string` | — | Workspace for the posts. Defaults to the key’s default workspace. Format `id`. |

- The whole file is written in one transaction, or nothing is.
- A rejected file returns `400 invalid_input`. `message` has a header line, then one `line {n}: {reason}` line per bad row in file order. `{n}` counts physical lines from 1. File content is never echoed.
- A duplicated column heading is a 400. `hashtags` may be separated by spaces or commas.
- Each video URL is fetched after commit with the same checks and 200 MB limit as `POST /posts`. A bad URL fails only that post’s render.
- At most 100 rows; more is a 400.
- A file with no data rows, or an empty `csv`, is a 400.
- Honours `Idempotency-Key`. Use it: this is the slowest call, so a retry after a timeout is likely.
- Sixty requests per 300 seconds per key, shared with the rest of `/posts`.

```bash
curl -X POST "https://looptake.com/api/v1/posts/import" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "csv": "caption,videoUrl,scheduledTime,hashtags\nOne stockout costs more than a year of forecasting,https://cdn.example/stockout.mp4,2026-09-01 15:00,retail ops\nYour stockroom is lying to you,https://cdn.example/stockroom.mp4,2026-09-02 15:00,retail\n",
  "selectedAccounts": {
    "vicevox": [
      "ff9d429b-07c5-4320-a98c-ac6e1791b828"
    ]
  },
  "schedule": "draft",
  "timezone": "Europe/Lisbon",
  "declarations": {
    "aiGenerated": true
  }
}'
```

```json
{
  "success": true,
  "data": {
    "validateOnly": false,
    "rows": 2,
    "imported": 2,
    "schedule": "draft",
    "timezone": "Europe/Lisbon",
    "posts": [
      {
        "line": 2,
        "scheduledTime": "2026-09-01T14:00:00Z",
        "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
        "status": "draft",
        "statusUrl": "https://looptake.com/api/v1/posts/973821cf-5cc7-44f7-8795-e68da31c59ef"
      },
      {
        "line": 3,
        "scheduledTime": "2026-09-02T14:00:00Z",
        "id": "0f8c4b6f-4d0b-4a09-9a51-b6d0f2a6a2f3",
        "status": "draft",
        "statusUrl": "https://looptake.com/api/v1/posts/0f8c4b6f-4d0b-4a09-9a51-b6d0f2a6a2f3"
      }
    ]
  }
}
```

### GET /posts

List posts. `operationId: get-posts`

scope `posts:read` · → 200 · limit 60/300s · free · paginated

Newest scheduled time first. `from` and `to` filter on the scheduled time. Each row has `influencerId`, or null for the brand.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `status` | `enum` | — | Filters by status. `draft` is saved and never auto-published; `queued` publishes when its render finishes. One of: `draft`, `queued`, `scheduled`, `publishing`, `posted`, `partial`, `failed`, `cancelled`. |
| `approval` | `enum` | — | Filters by approval state: `pending` (waiting for review), `rejected` (can be re-opened) or `none` (no approval needed). Independent of `status`. One of: `pending`, `rejected`, `none`. |
| `automationId` | `string` | — | Only posts produced by one automation. Format `id`. |
| `influencerId` | `string` | — | Only posts published as this AI influencer. Deleting the influencer clears this link on its posts, so list them first. Format `id`. |
| `from` | `string` | — | Inclusive lower bound on the scheduled time. Format `date-time`. |
| `to` | `string` | — | Exclusive upper bound on the scheduled time. Format `date-time`. |
| `page` | `integer` | — | One-based page number. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Items per page. Default `20`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

- `approvalStatus` is the verdict only; `GET /posts/{id}` has the full record. `null` means no approval is needed.
- An unknown `approval` value is `400 invalid_input`.

```bash
curl "https://looptake.com/api/v1/posts?approval=pending&limit=1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
      "contentId": "c02119cb-ed7a-40ed-87fe-c18edc1fa1a2",
      "caption": "The maths nobody runs before they run out.",
      "thumbnailUrl": "https://cdn.looptake.com/c02119cb-ed7a-40ed-87fe-c18edc1fa1a2/thumb.jpg",
      "status": "scheduled",
      "renderStatus": "ready",
      "schedule": "scheduled",
      "scheduledTime": "2026-09-01T15:00:00Z",
      "timezone": "Europe/Lisbon",
      "ownerType": "brand",
      "influencerId": null,
      "automationId": null,
      "approvalStatus": "pending",
      "targets": [
        {
          "accountId": "ff9d429b-07c5-4320-a98c-ac6e1791b828",
          "platform": "vicevox",
          "vicevoxPlatform": "tiktok",
          "status": "scheduled"
        }
      ]
    }
  ],
  "pagination": {
    "total": 18,
    "page": 1,
    "limit": 1,
    "pages": 18
  }
}
```

### GET /posts/{id}

Read a post with its per-account results. `operationId: get-post`

scope `posts:read` · → 200 · limit 60/300s · free

Returns one target per account, each with its network, handle, status, post id, URL, error and analytics. `partial` means some targets published and some did not.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The post id. Format `id`. |

- One short link is made per network, so clicks are counted per network. Links redirect with 302.
- Terminal statuses: `posted`, `partial`, `failed` and `cancelled`, and `renderStatus` `failed`.
- Analytics refresh on a schedule; see `fetchedAt`.

```bash
curl "https://looptake.com/api/v1/posts/973821cf-5cc7-44f7-8795-e68da31c59ef" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
    "status": "partial",
    "renderStatus": "ready",
    "caption": "The maths nobody runs before they run out.",
    "hashtags": [
      "#retail",
      "#inventory"
    ],
    "scheduledTime": "2026-09-01T15:00:00Z",
    "declarations": {
      "madeForKids": false,
      "brandedContent": true,
      "brandOrganic": null,
      "aiGenerated": true,
      "containsSyntheticMedia": true
    },
    "targets": [
      {
        "accountId": "ff9d429b-07c5-4320-a98c-ac6e1791b828",
        "platform": "vicevox",
        "vicevoxPlatform": "tiktok",
        "accountHandle": "@northwind",
        "status": "posted",
        "platformPostId": "7412998812",
        "postUrl": "https://www.tiktok.com/@northwind/video/7412998812",
        "error": null,
        "analytics": {
          "views": 4820,
          "likes": 311,
          "comments": 24,
          "shares": 61,
          "saves": 88,
          "fetchedAt": "2026-09-02T09:00:00Z"
        }
      },
      {
        "accountId": "1c74c860-000b-4136-88a7-a17f31019346",
        "platform": "vicevox",
        "vicevoxPlatform": "youtube",
        "accountHandle": "Northwind",
        "status": "failed",
        "platformPostId": null,
        "postUrl": null,
        "error": "this account was disconnected before the post’s scheduled time arrived, so nothing was sent to ViceVox. Reconnect the account and post it again.",
        "analytics": null
      }
    ],
    "attributionLinks": [
      {
        "id": "5e1e2ad1-9b56-4a0d-92b6-04f8dc3d19b6",
        "slug": "k3Bq7Zra",
        "url": "https://looptake.com/go/k3Bq7Zra",
        "targetUrl": "https://northwind.example",
        "utmSource": "tiktok",
        "utmMedium": "social",
        "utmCampaign": "looptake",
        "clicks": 138,
        "lastClickAt": "2026-09-02T08:41:03Z",
        "createdAt": "2026-09-01T14:59:58Z"
      }
    ]
  }
}
```

### PATCH /posts/{id}

Edit a post’s text or declarations before it publishes. `operationId: patch-post`

scope `posts:write` · → 200 · limit 60/300s · free

Edits the caption, hashtags, `perPlatform` text or declarations and keeps the post id. Allowed while the post is `draft`, `queued` or `scheduled` and no target has started; otherwise 409.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The post id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `caption` | `string` | — | New caption. Omit to keep; `""` clears it. Checked, with the hashtags, against the limits of each account’s network, as on `POST /posts`. |
| `hashtags` | `string[]` | — | Replaces the hashtag list. Omit to keep; `[]` clears it. Counts toward the caption limit. |
| `perPlatform` | `object` | — | As on `POST /posts`. Replaces the whole `vicevox` object: omitted fields revert to the post’s, and `{}` clears it. Omit the field to keep it. Send back fields you want to keep, including `visibility` and `destination`. A change re-opens an approved post. |
| `declarations` | `object` | — | As on `POST /posts`. Replaces the whole object: an omitted key becomes not stated. Omit the field to keep it. A change re-opens an approved post. |

- A body with none of the four fields is 400 `invalid_input`. All four replace; none merge.
- Editing an `approved` post sets it back to `pending` until approved again. Sending the same values changes nothing.
- A `pending` or `rejected` post keeps its state.
- An edit during upload is refused; the published text is always the stored text.
- Does not change the time (use POST /posts/{id}/reschedule), the accounts or the video.
- To fix declarations from a launched automation, edit each post here.
- A post that is `publishing`, `posted`, `partial`, `failed` or `cancelled` is 409 `conflict`.
- An unknown field is a 400.

```bash
curl -X PATCH "https://looptake.com/api/v1/posts/973821cf-5cc7-44f7-8795-e68da31c59ef" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "caption": "The maths nobody runs before they run out of stock."
}'
```

```json
{
  "success": true,
  "data": {
    "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
    "status": "scheduled",
    "caption": "The maths nobody runs before they run out of stock.",
    "hashtags": [
      "#retail",
      "#inventory"
    ],
    "perPlatform": {
      "vicevox": {
        "caption": "Your stockroom is lying to you",
        "hashtags": null,
        "title": null
      }
    },
    "declarations": {
      "madeForKids": null,
      "brandedContent": null,
      "brandOrganic": null,
      "aiGenerated": true,
      "containsSyntheticMedia": null
    },
    "approval": null,
    "updatedAt": "2026-08-18T14:22:09Z"
  }
}
```

### DELETE /posts/{id}

Cancel a scheduled post. `operationId: delete-post`

scope `posts:write` · → 200 · limit 60/300s · free

Allowed while the post is `draft`, `queued` or `scheduled` and no target has started; otherwise 409.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The post id. Format `id`. |

- The content piece is kept and can be scheduled again.

```bash
curl -X DELETE "https://looptake.com/api/v1/posts/973821cf-5cc7-44f7-8795-e68da31c59ef" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
    "status": "cancelled",
    "cancelledAt": "2026-08-12T11:20:44Z"
  }
}
```

### POST /posts/{id}/approve

Approve a post that is waiting for review. `operationId: post-post-approve`

scope `posts:approve` · → 200 · limit 60/300s · free

Approves a `pending` post and queues it at once, so a post approved after its slot still publishes. Needs `posts:approve`. To stop an approved post, use `DELETE /posts/{id}`. `POST /posts/{id}/reschedule` and text edits with `PATCH /posts/{id}` set it back to `pending`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The post id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `reason` | `string` | — | Note on the decision, shown to the scheduler. Up to 500 characters. Not carried over from an earlier decision. `""` clears it. |

- API keys get 403 `forbidden_scope`. Only a signed-in member with `posts:approve`, or an external reviewer link, can decide.
- A post with `approval: null` is 409 `conflict`.
- A post already publishing or published is 409. A `rejected` post is 409; re-open it with `POST /posts/{id}/reject` first.

```bash
curl -X POST "https://looptake.com/api/v1/posts/973821cf-5cc7-44f7-8795-e68da31c59ef/approve" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "reason": "Checked the claim in line two against the pricing page."
}'
```

```json
{
  "success": true,
  "data": {
    "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
    "status": "scheduled",
    "approval": {
      "status": "approved",
      "decidedAt": "2026-08-13T09:12:44Z",
      "decidedBy": "b4a0d51c-6f7e-42a8-9c31-8d5f0a7be213",
      "note": "Checked the claim in line two against the pricing page.",
      "reviewLinkId": null
    }
  }
}
```

### POST /posts/{id}/reject

Reject a pending post, or re-open a rejected one. `operationId: post-post-reject`

scope `posts:approve` · → 200 · limit 60/300s · free

Rejects a `pending` post; it keeps its slot but never publishes. On a `rejected` post, it re-opens it to `pending`. A rejected post cannot be approved directly.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The post id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `reason` | `string` | — | Reason shown to the author. Up to 500 characters. On a re-open, omitting it keeps the old reason. `""` clears it. |

- API keys get 403 `forbidden_scope`.
- A second call on a rejected post returns `"status": "pending"`.
- A rejected post keeps its calendar slot and is skipped at publish time.

```bash
curl -X POST "https://looptake.com/api/v1/posts/973821cf-5cc7-44f7-8795-e68da31c59ef/reject" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "reason": "The claim in line two is not one we can make."
}'
```

```json
{
  "success": true,
  "data": {
    "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
    "status": "scheduled",
    "approval": {
      "status": "rejected",
      "decidedAt": "2026-08-13T09:14:02Z",
      "decidedBy": "b4a0d51c-6f7e-42a8-9c31-8d5f0a7be213",
      "note": "The claim in line two is not one we can make.",
      "reviewLinkId": null
    }
  }
}
```

### POST /posts/{id}/reschedule

Move a scheduled post to a different time. `operationId: post-post-reschedule`

scope `posts:write` · → 200 · limit 60/300s · free

Changes the publish time and keeps the post id. Allowed while the post is `draft`, `queued` or `scheduled`; otherwise 409.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The post id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `scheduledTime` | `string` | yes | New time, ISO 8601. Must be in the future. Format `date-time`. |
| `timezone` | `string` | — | IANA zone, for example `Europe/Lisbon`. Default: the post’s current zone. |

- Moving an `approved` post sets it back to `pending` until approved again. `note` records the move.
- A `pending` or `rejected` post keeps its state.
- A `queued` (`asap`) post becomes `scheduled`.
- A `draft` stays a draft. `POST /posts/{id}/publish` releases it at the new time.
- A post that is `publishing`, `posted`, `partial`, `failed` or `cancelled` is 409 `conflict`.

```bash
curl -X POST "https://looptake.com/api/v1/posts/973821cf-5cc7-44f7-8795-e68da31c59ef/reschedule" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "scheduledTime": "2026-09-04T09:00:00Z",
  "timezone": "Europe/Lisbon"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
    "status": "scheduled",
    "scheduledTime": "2026-09-04T09:00:00Z",
    "timezone": "Europe/Lisbon",
    "approval": null,
    "updatedAt": "2026-08-18T10:41:07Z"
  }
}
```

### POST /posts/{id}/publish

Release a draft. `operationId: post-post-publish`

scope `posts:write` · → 200 · limit 60/300s · free

Releases a draft. Takes no body. A draft with a `scheduledTime` becomes `scheduled`; one without becomes `queued` and publishes when its render finishes. Drafts are released only by this call.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The post id. Format `id`. |

- Needs `posts:write`. In a workspace that requires approval the post becomes `pending`; check `approval` in the response.
- A post that is not a draft is 409 `conflict`, so a second call is safe.
- A draft still rendering publishes when its render finishes.

```bash
curl -X POST "https://looptake.com/api/v1/posts/973821cf-5cc7-44f7-8795-e68da31c59ef/publish" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{}'
```

```json
{
  "success": true,
  "data": {
    "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
    "status": "queued",
    "scheduledTime": null,
    "timezone": "Europe/Lisbon",
    "approval": null,
    "updatedAt": "2026-08-19T10:41:07Z"
  }
}
```

### GET /calendar

Read the schedule as days. `operationId: get-calendar`

scope `posts:read` · → 200 · limit 60/300s · free

Returns posts grouped by local day in the workspace time zone.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `from` | `string` | yes | First day, inclusive. ISO date. Format `date`. |
| `to` | `string` | yes | Last day, inclusive. ISO date. Format `date`. |
| `status` | `enum` | — | Filters the posts inside each day. One of: `draft`, `queued`, `scheduled`, `publishing`, `posted`, `partial`, `failed`, `cancelled`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

- `from` and `to` are required.
- Each entry has `id`, `caption`, `thumbnailUrl`, `scheduledTime`, `status`, `approvalStatus` (`null` if no approval is needed) and `targets`, as on `GET /posts`. Use `GET /posts/{id}` for details.

```bash
curl "https://looptake.com/api/v1/calendar?from=2026-09-01&to=2026-09-02" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "timezone": "Europe/Lisbon",
    "days": [
      {
        "date": "2026-09-01",
        "posts": [
          {
            "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
            "caption": "The maths nobody runs before they run out.",
            "thumbnailUrl": "https://cdn.looptake.com/c02119cb-ed7a-40ed-87fe-c18edc1fa1a2/thumb.jpg",
            "scheduledTime": "2026-09-01T15:00:00Z",
            "status": "scheduled",
            "approvalStatus": "pending",
            "targets": [
              {
                "accountId": "ff9d429b-07c5-4320-a98c-ac6e1791b828",
                "platform": "vicevox",
                "vicevoxPlatform": "tiktok",
                "status": "scheduled"
              }
            ]
          }
        ]
      },
      {
        "date": "2026-09-02",
        "posts": []
      }
    ]
  }
}
```

## Automations

A cadence that fills a calendar. Draft, generate, review, launch, and the posts it produced.

### POST /automations

Create an automation. `operationId: post-automations`

scope `automations:write` · → 201 · limit 600/300s · free

Creates an automation (a cadence and target accounts) in `draft`. Nothing is generated until generate, and nothing publishes until launch. An unknown field is a 400.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `name` | `string` | yes | Name shown in the app and the ledger. |
| `cadence` | `object` | — | postsPerDay, days, startDate, times[] and timezone. Default: one post a day for seven days from tomorrow. |
| `selectedAccounts` | `object` | — | Account ids under `vicevox`, as on POST /posts. Any other key is a 400. |
| `settings` | `object` | — | Format mix, prompt and caption settings for every post. |
| `ownerType` | `enum` | — | Whose accounts publish the posts. One of: `brand`, `influencer`. Default `brand`. |
| `influencerId` | `string` | — | Required when `ownerType` is `influencer`. Format `id`. |
| `tiktokOptions` | `object` | — | TikTok options for every post, as on POST /posts. |
| `declarations` | `object` | — | Declarations for every post in the run, as on `POST /posts`. Editable only while the run is a draft; later, edit each post with `PATCH /posts/{id}`. |
| `workspaceId` | `string` | — | Workspace for the run. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/automations" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "name": "September daily",
  "cadence": {
    "postsPerDay": 1,
    "days": 30,
    "startDate": "2026-09-01",
    "times": [
      "15:00"
    ],
    "timezone": "Europe/Lisbon"
  },
  "selectedAccounts": {
    "vicevox": [
      "ff9d429b-07c5-4320-a98c-ac6e1791b828"
    ]
  }
}'
```

```json
{
  "success": true,
  "data": {
    "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
    "name": "September daily",
    "status": "draft",
    "cadence": {
      "postsPerDay": 1,
      "days": 30,
      "startDate": "2026-09-01",
      "times": [
        "15:00"
      ],
      "timezone": "Europe/Lisbon"
    },
    "ownerType": "brand",
    "createdAt": "2026-08-12T11:25:00Z"
  }
}
```

### GET /automations

List automations. `operationId: get-automations`

scope `automations:read` · → 200 · limit 600/300s · free · paginated

Lists automations with status and cadence. Next allowed calls: `draft` generate; `review` launch; `launched` extend, pause or cancel; `paused` resume or cancel.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `page` | `integer` | — | One-based page number. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Items per page. Default `20`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl "https://looptake.com/api/v1/automations?limit=1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
      "name": "September daily",
      "status": "launched",
      "cadence": {
        "postsPerDay": 1,
        "days": 30,
        "startDate": "2026-09-01",
        "times": [
          "15:00"
        ],
        "timezone": "Europe/Lisbon"
      },
      "postCount": 30,
      "createdAt": "2026-08-12T11:25:00Z"
    }
  ],
  "pagination": {
    "total": 3,
    "page": 1,
    "limit": 1,
    "pages": 3
  }
}
```

### GET /automations/{id}

Read one automation. `operationId: get-automation`

scope `automations:read` · → 200 · limit 600/300s · free

Adds settings, accounts, post counts and all five `declarations`. Unstated declarations are `null`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The automation id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
    "name": "September daily",
    "status": "launched",
    "cadence": {
      "postsPerDay": 1,
      "days": 30,
      "startDate": "2026-09-01",
      "times": [
        "15:00"
      ],
      "timezone": "Europe/Lisbon"
    },
    "selectedAccounts": {
      "vicevox": [
        "ff9d429b-07c5-4320-a98c-ac6e1791b828"
      ]
    },
    "settings": {
      "formats": [
        "walloftext",
        "slideshow"
      ],
      "mentionBusiness": true
    },
    "ownerType": "brand",
    "influencerId": null,
    "declarations": {
      "madeForKids": null,
      "brandedContent": true,
      "brandOrganic": null,
      "aiGenerated": true,
      "containsSyntheticMedia": null
    },
    "counts": {
      "generated": 30,
      "scheduled": 28,
      "posted": 2,
      "failed": 0
    }
  }
}
```

### PATCH /automations/{id}

Edit a draft automation. `operationId: patch-automation`

scope `automations:write` · → 200 · limit 600/300s · free

Allowed only in `draft`; otherwise 409. Fields replace their stored objects. An unknown field is a 400.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The automation id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `name` | `string` | — | Rename the run. |
| `cadence` | `object` | — | Replaces the cadence object. |
| `selectedAccounts` | `object` | — | Replaces the target set. Account ids under `vicevox`. |
| `settings` | `object` | — | Replaces the settings object. |
| `tiktokOptions` | `object` | — | Replaces the TikTok options object. |
| `declarations` | `object` | — | Replaces the declarations object. Omit to keep. |
| `ownerType` | `enum` | — | Replaces the owner, with `influencerId`. Omit to keep. One of: `brand`, `influencer`. |
| `influencerId` | `string` | — | Required when `ownerType` is `influencer`. Needs `ownerType`. Format `id`. |

- Any status other than `draft` returns 409 `conflict`.

```bash
curl -X PATCH "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "cadence": {
    "postsPerDay": 2,
    "days": 30,
    "startDate": "2026-09-01",
    "times": [
      "09:00",
      "18:00"
    ],
    "timezone": "Europe/Lisbon"
  }
}'
```

```json
{
  "success": true,
  "data": {
    "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
    "status": "draft",
    "cadence": {
      "postsPerDay": 2,
      "days": 30,
      "startDate": "2026-09-01",
      "times": [
        "09:00",
        "18:00"
      ],
      "timezone": "Europe/Lisbon"
    }
  }
}
```

### POST /automations/{id}/generate

Fill the automation with posts. `operationId: post-automation-generate`

scope `automations:write` · → 202 · limit 600/300s · uses the plan per language-model call · **poll `statusUrl`**

Writes one suggestion per cadence slot and moves the automation from `generating` to `review`. Publishes nothing. Poll GET /automations/{id}.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The automation id. Format `id`. |

- Terminal statuses: `review`, or `cancelled`.

```bash
curl -X POST "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/generate" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
    "status": "generating",
    "slots": 30,
    "statusUrl": "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f"
  }
}
```

### POST /automations/{id}/extend

Add days to a running automation. `operationId: post-automation-extend`

scope `automations:write` · → 202 · limit 600/300s · uses the plan per language-model call · **poll `statusUrl`**

Adds days after the last day and generates the new slots at the same cadence.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The automation id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `days` | `integer` | yes | How many days to add after the current last day. Min 1. |

```bash
curl -X POST "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/extend" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "days": 14
}'
```

```json
{
  "success": true,
  "data": {
    "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
    "status": "generating",
    "days": 44,
    "addedSlots": 14
  }
}
```

### POST /automations/{id}/launch

Launch a reviewed automation. `operationId: post-automation-launch`

scope `automations:write` · → 200 · limit 600/300s · free · honours `Idempotency-Key`

Schedules every generated post and moves the run to `launched`. Honours `Idempotency-Key`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The automation id. Format `id`. |

- Only from `review`; otherwise 409 `conflict`.

```bash
curl -X POST "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/launch" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
    "status": "launched",
    "scheduled": 30,
    "firstPostAt": "2026-09-01T15:00:00Z"
  }
}
```

### POST /automations/{id}/pause

Hold a launched automation. `operationId: post-automation-pause`

scope `automations:write` · → 200 · limit 600/300s · free

Pauses a launched run. Posts keep their slots and are withheld at publish time. Resume shifts the remaining posts by the pause length.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The automation id. Format `id`. |

- Only from `launched`; otherwise 409.
- Allowed in an archived workspace.

```bash
curl -X POST "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/pause" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
    "status": "paused",
    "heldPosts": 22,
    "pausedAt": "2026-09-08T11:04:00Z"
  }
}
```

### POST /automations/{id}/resume

Give a held automation back. `operationId: post-automation-resume`

scope `automations:write` · → 200 · limit 600/300s · free

Shifts every waiting post later by the pause length, keeping the spacing, and sets the run to `launched`. `heldForSeconds` is the shift.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The automation id. Format `id`. |

- Only from `paused`; otherwise 409. Two concurrent resumes shift once.
- 409 while the workspace is archived.
- 409 if the run’s influencer has withdrawn consent.

```bash
curl -X POST "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/resume" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
    "status": "launched",
    "resumedPosts": 22,
    "heldForSeconds": 604800,
    "firstPostAt": "2026-09-16T15:00:00Z"
  }
}
```

### POST /automations/{id}/cancel

Cancel an automation. `operationId: post-automation-cancel`

scope `automations:write` · → 200 · limit 600/300s · free

Cancels the run and its unpublished posts. Published posts are not removed.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The automation id. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/cancel" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
    "status": "cancelled",
    "cancelledPosts": 28,
    "keptPosts": 2
  }
}
```

### GET /automations/{id}/posts

List the posts an automation produced. `operationId: get-automation-posts`

scope `automations:read` · → 200 · limit 600/300s · free · paginated

Lists the run’s posts: the review queue in `review`, the history after launch. These posts are not in GET /generations.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The automation id. Format `id`. |

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `status` | `enum` | — | Filters by status. `draft` is saved and never auto-published; `queued` publishes when its render finishes. One of: `draft`, `queued`, `scheduled`, `publishing`, `posted`, `partial`, `failed`, `cancelled`. |
| `page` | `integer` | — | One-based page number. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Items per page. Default `20`. |

```bash
curl "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/posts?limit=1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "98653bae-8565-4cac-a3b8-7fb296ca356d",
      "status": "scheduled",
      "format": "slideshow",
      "scheduledTime": "2026-09-03T15:00:00Z",
      "caption": "Three numbers that decide your reorder point."
    }
  ],
  "pagination": {
    "total": 30,
    "page": 1,
    "limit": 1,
    "pages": 30
  }
}
```

## Influencers

AI presenters you create once and reuse, and the talking-head videos rendered from them.

### GET /influencers

List AI influencers. `operationId: get-influencers`

scope `influencers:read` · → 200 · limit 600/300s · free · paginated

Lists the workspace’s influencers with their attributes and voice. A team may hold up to 200.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `search` | `string` | — | Matches name, description and tags. |
| `niche` | `string` | — | Filters to one niche. |
| `page` | `integer` | — | One-based page number. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Items per page. Default `20`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl "https://looptake.com/api/v1/influencers?niche=retail&limit=1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
      "name": "Mara",
      "imageUrl": "https://cdn.looptake.com/d076f17e-4529-48a3-b5fe-860bc329c5b4/portrait.jpg",
      "description": "Shop owner turned operations nerd.",
      "niche": "retail",
      "gender": "female",
      "age": 34,
      "ethnicity": "mixed",
      "tags": [
        "retail",
        "operations"
      ],
      "voiceId": "voice_warm_en_3",
      "status": "ready",
      "consentStatus": "attested",
      "consentPermitsRender": true
    }
  ],
  "pagination": {
    "total": 4,
    "page": 1,
    "limit": 1,
    "pages": 4
  }
}
```

### POST /influencers

Create an AI influencer. `operationId: post-influencers`

scope `influencers:write` · → 201 · limit 600/300s · uses the plan per influencer · honours `Idempotency-Key`

Creates a reusable influencer from a reference image and renders a preview. Uses the plan. Omitted `subject` means `real_person`, which needs a `consent` block (lodge the release with POST /influencers/consent-artefacts first), else 400 with no charge. Send `subject: "synthetic"` for an invented character.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `name` | `string` | yes | Character name. |
| `imageUrl` | `string` | yes | Reference portrait used for every render. Format `uri`. |
| `subject` | `enum` | — | `synthetic` for an invented character, `real_person` for a real human. Default `real_person`, which needs `consent`. Any other value is 400. One of: `synthetic`, `real_person`. |
| `consent` | `object` | — | Required for `real_person`; not allowed for `synthetic`. `{ statement, subjectName?, artefact: { id, filename, kind } }` with the artefact from POST /influencers/consent-artefacts. |
| `description` | `string` | — | Who they are. Used in their scripts. |
| `niche` | `string` | — | Topic they speak about. |
| `gender` | `string` | — | Presented gender. Used to pick the voice. |
| `age` | `integer` | — | Apparent age in years. |
| `ethnicity` | `string` | — | Apparent ethnicity. Keeps renders consistent. |
| `tags` | `string[]` | — | Your labels. Matched by `search`. |
| `workspaceId` | `string` | — | Workspace for the influencer. Defaults to the key’s default workspace. Format `id`. |

- Uses the plan; released if the preview fails.
- No `subject` and no `consent` is 400 `invalid_input`, with no charge.
- `consent.artefact` must be an uploaded object; its SHA-256 is recorded. A missing upload is refused.
- `consentStatus` is `attested` (real person), `not_required` (synthetic) or `null` (older rows). An attestation is not verified with the subject.

```bash
curl -X POST "https://looptake.com/api/v1/influencers" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "name": "Mara",
  "imageUrl": "https://cdn.example.com/mara.jpg",
  "subject": "real_person",
  "consent": {
    "subjectName": "Mara Okonkwo",
    "statement": "Signed likeness release, worldwide, 12 months, on file.",
    "artefact": {
      "id": "3f8a6c21-0d94-4f7a-9c62-51a0b7e4d8f3",
      "filename": "release.pdf",
      "kind": "written_release"
    }
  },
  "description": "Shop owner turned operations nerd.",
  "niche": "retail",
  "tags": [
    "retail",
    "operations"
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "id": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
    "name": "Mara",
    "status": "ready",
    "voiceId": "voice_warm_en_3",
    "subject": "real_person",
    "consentStatus": "attested",
    "createdAt": "2026-08-12T11:31:12Z"
  }
}
```

### POST /influencers/consent-artefacts

Get an upload URL for a release or a recorded statement. `operationId: post-influencer-consent-artefact`

scope `influencers:write` · → 201 · limit 600/300s · free

Returns a presigned `PUT` URL for a consent document. Upload it, then pass `artefactId` in the `consent` block of POST /influencers or POST /influencers/{id}/consent. Free. The upload must be exactly `bytes` long.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `kind` | `enum` | yes | `written_release`: pdf, png, jpg, jpeg or webp. `recorded_statement`: mp4, webm, mov, m4a, mp3 or wav. One of: `written_release`, `recorded_statement`. |
| `filename` | `string` | yes | File name with extension: letters, digits, `.`, `_` and `-` only. The extension must match `kind`. |
| `bytes` | `integer 1-33554432` | yes | Exact file size in bytes, up to 33,554,432 (32 MiB). |
| `workspaceId` | `string` | — | Workspace of the influencer. Defaults to the key’s default workspace. Format `id`. |

- The URL expires after 30 minutes.
- Up to 32 MiB (33,554,432 bytes).
- The document is kept permanently, cannot be deleted and has no public URL.

```bash
curl -X POST "https://looptake.com/api/v1/influencers/consent-artefacts" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "kind": "written_release",
  "filename": "release.pdf",
  "bytes": 184320
}'
```

```json
{
  "success": true,
  "data": {
    "artefactId": "3f8a6c21-0d94-4f7a-9c62-51a0b7e4d8f3",
    "filename": "release.pdf",
    "kind": "written_release",
    "bytes": 184320,
    "uploadUrl": "https://uploads.looptake.com/invoice/e7293116-fd57-4456-8da0-032f4976145f/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/consent/3f8a6c21-0d94-4f7a-9c62-51a0b7e4d8f3/release.pdf?sig=…",
    "contentType": "application/pdf",
    "expiresAt": "2026-08-12T12:01:12Z"
  }
}
```

### POST /influencers/{id}/consent

Attest, withdraw or refuse consent for a likeness. `operationId: post-influencer-consent`

scope `influencers:write` · → 200 · limit 600/300s · free

Appends a consent decision. `attest` needs a statement and an artefact; `withdraw` and `refuse` need only a statement. After a withdrawal or refusal, new videos, studio renders with `influencerId`, posts as the influencer, and creating or launching its automations return 409. Consent can be attested again later.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The influencer id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `action` | `enum` | yes | `attest`: a release is held. `withdraw`: consent is taken back. `refuse`: the subject said no. One of: `attest`, `withdraw`, `refuse`. |
| `statement` | `string` | yes | What was agreed, withdrawn or refused, for example licence period and territory. Up to 2,000 characters. |
| `subjectName` | `string` | — | Who the subject is. Up to 120 characters. |
| `artefact` | `object` | — | `{ id, filename, kind }` from POST /influencers/consent-artefacts, after upload. Required for `attest`, optional otherwise. An unverifiable artefact is 400 and nothing is recorded. |

- An artefact sent with `withdraw` or `refuse` is verified and stored like an attestation’s.
- If the artefact cannot be verified, resend without `artefact` to record the withdrawal at once.
- `runningAutomations` lists launched runs that keep publishing. Cancel each with POST /automations/{id}/cancel.
- Published media stays live and keeps the influencer link.
- The history is in GET /influencers/{id} `consentRecords` and the audit log.

```bash
curl -X POST "https://looptake.com/api/v1/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4/consent" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "action": "withdraw",
  "subjectName": "Mara Okonkwo",
  "statement": "The subject withdrew their consent by email on 12 August."
}'
```

```json
{
  "success": true,
  "data": {
    "influencerId": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
    "consentStatus": "withdrawn",
    "consentPermitsRender": false,
    "record": {
      "id": "7c1d3a90-2f5b-4e08-badc-9a6f24e17c55",
      "action": "withdraw",
      "subject": "real_person",
      "subjectName": "Mara Okonkwo",
      "statement": "The subject withdrew their consent by email on 12 August.",
      "artefact": null,
      "attestedBy": {
        "type": "api_key",
        "id": "d81ed241-9404-4a1a-8864-242ecc540416",
        "label": "CI publisher"
      },
      "recordedAt": "2026-08-13T10:02:19Z"
    },
    "runningAutomations": [
      {
        "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
        "name": "September daily",
        "status": "launched"
      }
    ]
  }
}
```

### GET /influencers/{id}

Read one influencer. `operationId: get-influencer`

scope `influencers:read` · → 200 · limit 600/300s · free

Returns the influencer with its voice, accounts and full consent history.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The influencer id. Format `id`. |

- `consentPermitsRender` is false only after a `withdrawn` or `refused` record. `consentStatus` `null` (older rows) still renders.
- `consentRecords` is append-only, newest first; `consentRecords[0]` is in force. Artefacts show key, size and SHA-256, never a URL.
- The list does not include `consentRecords`. An attestation is not verified with the subject.

```bash
curl "https://looptake.com/api/v1/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
    "name": "Mara",
    "imageUrl": "https://cdn.looptake.com/d076f17e-4529-48a3-b5fe-860bc329c5b4/portrait.jpg",
    "description": "Shop owner turned operations nerd.",
    "niche": "retail",
    "gender": "female",
    "age": 34,
    "ethnicity": "mixed",
    "tags": [
      "retail",
      "operations"
    ],
    "voiceId": "voice_warm_en_3",
    "status": "ready",
    "consentStatus": "attested",
    "consentPermitsRender": true,
    "previewVideoUrl": "https://cdn.looptake.com/d076f17e-4529-48a3-b5fe-860bc329c5b4/preview.mp4",
    "error": null,
    "createdAt": "2026-08-12T11:31:12Z",
    "consentRecords": [
      {
        "id": "7c1d3a90-2f5b-4e08-badc-9a6f24e17c55",
        "action": "attest",
        "subject": "real_person",
        "subjectName": "Mara Okonkwo",
        "statement": "Signed likeness release, worldwide, 12 months, on file.",
        "artefact": {
          "key": "invoice/e7293116-fd57-4456-8da0-032f4976145f/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/consent/3f8a6c21-0d94-4f7a-9c62-51a0b7e4d8f3/release.pdf",
          "kind": "written_release",
          "bytes": 184320,
          "sha256": "9f2c4d7b1a83e60c5518d9f4a7b2e0c36d81f5a94e73b02c6f1d8a45b93e7c20"
        },
        "attestedBy": {
          "type": "api_key",
          "id": "d81ed241-9404-4a1a-8864-242ecc540416",
          "label": "CI publisher"
        },
        "recordedAt": "2026-08-12T11:31:12Z"
      }
    ],
    "accounts": [
      {
        "id": "1c561cb8-4ea0-4fed-84af-bf13a6efe8e9",
        "platform": "vicevox",
        "vicevoxPlatform": "tiktok",
        "handle": "@mara.stock"
      }
    ]
  }
}
```

### DELETE /influencers/{id}

Delete an influencer and free its slot. `operationId: delete-influencer`

scope `influencers:write` · → 200 · limit 600/300s · free

Deletes the influencer and its videos and frees its slot. Published posts stay but lose the influencer link, so `GET /posts?influencerId=` returns nothing after. List first.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The influencer id. Format `id`. |

- Nothing is released, except renders still running, which fail and release their usage.
- `videosDeleted` and `consentRecordsDeleted` are exact counts.
- `postsUnlinked` counts posts that lost the link; they are not deleted.
- Consent history is deleted too. An audit entry without the subject name remains, and the release document stays in storage.
- Allowed in an archived workspace.

```bash
curl -X DELETE "https://looptake.com/api/v1/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
    "deleted": true,
    "videosDeleted": 4,
    "consentRecordsDeleted": 2,
    "postsUnlinked": 12
  }
}
```

### POST /influencers/{id}/videos

Render a talking-head video. `operationId: post-influencer-videos`

scope `influencers:write` · → 202 · limit 600/300s · uses the plan per second of video · honours `Idempotency-Key` · **poll `statusUrl`**

Queues a lip-synced video of the influencer reading your script. Uses the plan per second of video. Poll GET /videos/{id}.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The influencer id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `script` | `string` | yes | Exact words to say. Paced to `duration`. |
| `imageUrl` | `string` | — | Portrait for this render only. Format `uri`. |
| `language` | `enum` | — | BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input. One of: `ar`, `bg`, `bn`, `cs`, `da`, `de`, `el`, `en`, `en-GB`, `es-419`, `es-ES`, `et`, `fi`, `fil`, `fr-CA`, `fr-FR`, `he`, `hi`, `hr`, `hu`, `id`, `it`, `ja`, `ko`, `lt`, `lv`, `ms`, `nl`, `no`, `pl`, `pt-BR`, `pt-PT`, `ro`, `ru`, `sk`, `sl`, `sv`, `ta`, `th`, `tr`, `uk`, `ur`, `vi`, `zh-Hans`. Default `en`. |
| `duration` | `integer` | — | Target length in seconds. Uses the plan per second of video. |
| `mode` | `string` | — | Render mode. Default: the influencer’s usual mode. |

- Terminal statuses: `ready` and `failed`. A failure releases the usage.
- Honours `Idempotency-Key`.

```bash
curl -X POST "https://looptake.com/api/v1/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4/videos" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "script": "A stockout does not cost you one sale. It costs you the customer who came for it.",
  "language": "en",
  "duration": 12
}'
```

```json
{
  "success": true,
  "data": {
    "id": "08363fcd-f524-4126-b68d-fd64f2f9c09e",
    "influencerId": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
    "status": "queued",
    "durationS": 12,
    "statusUrl": "https://looptake.com/api/v1/videos/08363fcd-f524-4126-b68d-fd64f2f9c09e"
  }
}
```

### GET /influencers/{id}/videos

List an influencer’s videos. `operationId: get-influencer-videos`

scope `influencers:read` · → 200 · limit 600/300s · free · paginated

Newest first, with status and cost.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The influencer id. Format `id`. |

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `page` | `integer` | — | One-based page number. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Items per page. Default `20`. |

```bash
curl "https://looptake.com/api/v1/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4/videos?limit=1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "08363fcd-f524-4126-b68d-fd64f2f9c09e",
      "status": "ready",
      "language": "en",
      "durationS": 12,
      "videoUrl": "https://cdn.looptake.com/08363fcd-f524-4126-b68d-fd64f2f9c09e/video.mp4",
      "thumbnailUrl": "https://cdn.looptake.com/08363fcd-f524-4126-b68d-fd64f2f9c09e/thumb.jpg",
      "createdAt": "2026-08-12T11:33:40Z"
    }
  ],
  "pagination": {
    "total": 9,
    "page": 1,
    "limit": 1,
    "pages": 9
  }
}
```

### GET /videos/{id}

Read one video. `operationId: get-video`

scope `generations:read` · → 200 · limit 600/300s · free

Poll after POST /videos, POST /videos/{id}/edit, POST /remix, POST /clips or POST /influencers/{id}/videos. Prompt videos (scope `generations:read`) report `status` (`queued`, `running`, `ready`, `failed`), `stage`, `progress`, `viralScore` (0-100), `hooks` and `outputs`. Influencer videos (scope `influencers:read`) report `queued`, `processing`, `ready` or `failed`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The video id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/videos/08363fcd-f524-4126-b68d-fd64f2f9c09e" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "08363fcd-f524-4126-b68d-fd64f2f9c09e",
    "influencerId": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
    "script": "A stockout does not cost you one sale. It costs you the customer who came for it.",
    "language": "en",
    "durationS": 12,
    "mode": "studio",
    "status": "ready",
    "videoUrl": "https://cdn.looptake.com/08363fcd-f524-4126-b68d-fd64f2f9c09e/video.mp4",
    "thumbnailUrl": "https://cdn.looptake.com/08363fcd-f524-4126-b68d-fd64f2f9c09e/thumb.jpg"
  }
}
```

## Assets

The workspace library: clips, images, audio and fonts a deck can draw on.

### GET /assets

List the asset library. `operationId: get-assets`

scope `assets:read` · → 200 · limit 600/300s · free · paginated

Newest first. `source` says where a file came from: `upload` (uploaded here), `lab` (made in the Lab) or `import` (added by URL). Lab outputs join the library when their item succeeds. `url` is a CDN link, a signed link re-signed when expired, or the original URL if the file could not be stored.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `kind` | `enum` | — | Filters by media kind. One of: `image`, `video`, `audio`, `font`. |
| `source` | `enum` | — | Filters by where the file came from. One of: `upload`, `lab`, `import`. |
| `liked` | `boolean` | — | Only liked assets, or only the others. |
| `search` | `string` | — | Matches the name and the category, ignoring case. Up to 100 characters. |
| `from` | `string` | — | Inclusive lower bound on the time the asset was added. Format `date-time`. |
| `to` | `string` | — | Exclusive upper bound on the time the asset was added. Format `date-time`. |
| `category` | `string` | — | Your own grouping, for example `b-roll` or `product`. |
| `turboEnabled` | `boolean` | — | Only assets offered to Turbo formats. |
| `page` | `integer` | — | One-based page number. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Items per page. Default `20`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl "https://looptake.com/api/v1/assets?kind=video&source=upload&liked=true&limit=1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "a7273471-d932-4f9a-958e-79abdd1f3fd7",
      "kind": "video",
      "source": "upload",
      "category": "b-roll",
      "name": "Warehouse aisle, slow pan",
      "url": "https://cdn.looptake.com/media/e7293116-fd57-4456-8da0-032f4976145f/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/asset/a7273471-d932-4f9a-958e-79abdd1f3fd7/aisle.mp4",
      "bytes": 4812004,
      "width": 1080,
      "height": 1920,
      "durationMs": 9200,
      "liked": true,
      "turboEnabled": true,
      "labItemId": null,
      "createdAt": "2026-08-12T11:31:12Z"
    }
  ],
  "pagination": {
    "total": 62,
    "page": 1,
    "limit": 1,
    "pages": 62
  }
}
```

### POST /uploads

Get an upload URL for a file. `operationId: post-uploads`

scope `assets:write` · → 201 · limit 600/300s · free

Returns a presigned `PUT` URL into the library. Send the file to `uploadUrl` with exactly the `headers` returned, then call POST /uploads/{id}/complete. Free. The upload must be exactly `bytes` long and the URL expires after 30 minutes.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `filename` | `string` | yes | The file’s name. Shown in the library; the stored name keeps letters, digits, `-` and `_`. |
| `contentType` | `enum` | yes | The file’s type. The kind (image, video or audio) follows from it. One of: `image/png`, `image/jpeg`, `image/webp`, `video/mp4`, `video/quicktime`, `video/webm`, `audio/mpeg`, `audio/wav`, `audio/mp4`. |
| `bytes` | `integer 1-524288000` | yes | Exact file size in bytes. Images up to 20 MiB, audio up to 50 MiB, video up to 500 MiB. |
| `workspaceId` | `string` | — | The library to add the file to. Defaults to the key’s default workspace. Format `id`. |

- Images: PNG, JPEG and WebP, up to 20 MiB. Video: MP4, MOV and WebM, up to 500 MiB. Audio: MP3, WAV and M4A, up to 50 MiB.
- A browser upload needs the bucket to allow `PUT` from your origin with these three headers.
- `url` is null when the deployment has no CDN; the completed asset then carries a signed link.

```bash
curl -X POST "https://looptake.com/api/v1/uploads" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "filename": "aisle.mp4",
  "contentType": "video/mp4",
  "bytes": 4812004
}'
```

```json
{
  "success": true,
  "data": {
    "assetId": "a7273471-d932-4f9a-958e-79abdd1f3fd7",
    "kind": "video",
    "bytes": 4812004,
    "uploadUrl": "https://s3.eu-central-003.backblazeb2.com/looptake-media/media/e7293116-fd57-4456-8da0-032f4976145f/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/asset/a7273471-d932-4f9a-958e-79abdd1f3fd7/aisle.mp4?X-Amz-Signature=…",
    "method": "PUT",
    "headers": {
      "Content-Type": "video/mp4",
      "Cache-Control": "public, max-age=86400",
      "Content-Disposition": "inline"
    },
    "url": "https://cdn.looptake.com/media/e7293116-fd57-4456-8da0-032f4976145f/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/asset/a7273471-d932-4f9a-958e-79abdd1f3fd7/aisle.mp4",
    "expiresAt": "2026-08-12T12:01:12Z"
  }
}
```

### POST /uploads/{id}/complete

Add an uploaded file to the library. `operationId: post-upload-complete`

scope `assets:write` · → 201 · limit 600/300s · free

Checks that the file is in storage, records it as an asset with `source: upload`, and measures it shortly after (`width`, `height` and `durationMs` are null until then). Completing the same upload again returns the same asset with 200.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The `assetId` from POST /uploads. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `name` | `string` | — | Label in the library. Defaults to the stored filename. Up to 120 characters. |
| `category` | `string` | — | Your own grouping. |
| `workspaceId` | `string` | — | The workspace the upload URL was made for. Defaults to the key’s default workspace. Format `id`. |

- Nothing in storage for this id is 400 `invalid_input`. A file over its size limit is deleted and refused.

```bash
curl -X POST "https://looptake.com/api/v1/uploads/a7273471-d932-4f9a-958e-79abdd1f3fd7/complete" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "name": "Warehouse aisle, slow pan",
  "category": "b-roll"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "a7273471-d932-4f9a-958e-79abdd1f3fd7",
    "kind": "video",
    "source": "upload",
    "category": "b-roll",
    "name": "Warehouse aisle, slow pan",
    "url": "https://cdn.looptake.com/media/e7293116-fd57-4456-8da0-032f4976145f/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/asset/a7273471-d932-4f9a-958e-79abdd1f3fd7/aisle.mp4",
    "bytes": 4812004,
    "width": null,
    "height": null,
    "durationMs": null,
    "liked": false,
    "turboEnabled": false,
    "labItemId": null,
    "createdAt": "2026-08-12T11:31:40Z"
  }
}
```

### POST /assets

Add an asset by URL. `operationId: post-assets`

scope `assets:write` · → 201 · limit 600/300s · free

Fetches and stores the file, then measures it. The 201 has the URL you gave and null measurements; `url`, `width`, `height`, `durationMs` and `bytes` update shortly after (poll `GET /assets`). Images and video (MP4, MOV, WebM, PNG, JPEG, GIF, WebP) are stored. Audio, fonts and unreachable URLs keep your URL and are not measured. `null` means unknown.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `url` | `string` | yes | Public URL of the file. Format `uri`. |
| `kind` | `enum` | — | Kind. Detected if omitted. One of: `image`, `video`, `audio`, `font`. |
| `name` | `string` | — | Label in the library. Defaults to the filename. |
| `category` | `string` | — | Your own grouping. |
| `turboEnabled` | `boolean` | — | Offers the file to Turbo formats. Default off. |
| `workspaceId` | `string` | — | The library to add the file to. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/assets" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "url": "https://cdn.example.com/aisle.mp4",
  "kind": "video",
  "name": "Warehouse aisle, slow pan",
  "category": "b-roll",
  "turboEnabled": true
}'
```

```json
{
  "success": true,
  "data": {
    "id": "a7273471-d932-4f9a-958e-79abdd1f3fd7",
    "kind": "video",
    "source": "import",
    "name": "Warehouse aisle, slow pan",
    "category": "b-roll",
    "url": "https://cdn.example.com/aisle.mp4",
    "bytes": null,
    "width": null,
    "height": null,
    "durationMs": null,
    "liked": false,
    "turboEnabled": true,
    "labItemId": null,
    "createdAt": "2026-08-12T11:31:12Z"
  }
}
```

### PATCH /assets/{id}

Rename an asset, refile it, like it, or change what Turbo may use. `operationId: patch-asset`

scope `assets:write` · → 200 · limit 600/300s · free

Omitted fields are unchanged. `category: null` clears the category; `name` cannot be cleared. An empty body is `400 invalid_input`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The asset id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `name` | `string` | — | The label shown in the library. |
| `category` | `string` | — | Your own grouping. Send `null` to clear it. |
| `turboEnabled` | `boolean` | — | Offers the file to Turbo formats. |
| `liked` | `boolean` | — | Marks the asset as liked, for the `liked` filter. |

```bash
curl -X PATCH "https://looptake.com/api/v1/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "name": "Warehouse aisle, slow pan",
  "liked": true
}'
```

```json
{
  "success": true,
  "data": {
    "id": "a7273471-d932-4f9a-958e-79abdd1f3fd7",
    "kind": "video",
    "source": "upload",
    "category": "b-roll",
    "name": "Warehouse aisle, slow pan",
    "url": "https://cdn.looptake.com/a7273471-d932-4f9a-958e-79abdd1f3fd7/clip.mp4",
    "bytes": 4812004,
    "width": 1080,
    "height": 1920,
    "durationMs": 9200,
    "liked": true,
    "turboEnabled": true,
    "labItemId": null,
    "createdAt": "2026-08-12T11:31:12Z"
  }
}
```

### DELETE /assets/{id}

Delete an asset and the file behind it. `operationId: delete-asset`

scope `assets:write` · → 200 · limit 600/300s · free

Deletes the asset and its stored file. `objectsRemoved` is `1` for a stored file, `0` for a URL-only asset (audio, font or unreachable URL). Decks that use the asset are not changed and render without it. A second delete is 404.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The asset id. Format `id`. |

- This is the only call that deletes stored files.

```bash
curl -X DELETE "https://looptake.com/api/v1/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "a7273471-d932-4f9a-958e-79abdd1f3fd7",
    "deleted": true,
    "objectsRemoved": 1
  }
}
```

### GET /assets/{id}/share

Read an asset’s public link. `operationId: get-asset-share`

scope `assets:read` · → 200 · limit 600/300s · free

The asset’s share link, or `null` when it is not shared. The page shows the file and the title, and for a Lab output its model and, when `showPrompt` is true, its prompt. `embedUrl` is a player for an iframe.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The asset id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7/share" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "6f1d2e3c-4b5a-4c6d-8e7f-9a0b1c2d3e4f",
    "url": "https://looptake.com/s/Xq3t9LkA0bPz7wRm2YcV1g",
    "embedUrl": "https://looptake.com/embed/Xq3t9LkA0bPz7wRm2YcV1g",
    "title": "Fox in the snow",
    "showPrompt": true,
    "createdAt": "2026-10-30T09:12:00Z"
  }
}
```

### POST /assets/{id}/share

Share an asset by link, or change its link. `operationId: post-asset-share`

scope `assets:write` · → 200 · limit 600/300s · free

Makes a public link to one image, video or audio asset, or changes the title and prompt setting of the link it has. The link stays the same. A new link is titled with the asset’s name, or for a Lab output with its model’s name, and hides the prompt.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The asset id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `title` | `string` | — | The title the page shows, 1 to 120 characters. Default: the asset’s name, or the title the link has. |
| `showPrompt` | `boolean` | — | Whether the page shows a Lab output’s prompt. Default: false, or the setting the link has. |

- 409 for a font.
- Revoke and share again for a new address.

```bash
curl -X POST "https://looptake.com/api/v1/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7/share" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "title": "Fox in the snow",
  "showPrompt": true
}'
```

```json
{
  "success": true,
  "data": {
    "id": "6f1d2e3c-4b5a-4c6d-8e7f-9a0b1c2d3e4f",
    "url": "https://looptake.com/s/Xq3t9LkA0bPz7wRm2YcV1g",
    "embedUrl": "https://looptake.com/embed/Xq3t9LkA0bPz7wRm2YcV1g",
    "title": "Fox in the snow",
    "showPrompt": true,
    "createdAt": "2026-10-30T09:12:00Z"
  }
}
```

### DELETE /assets/{id}/share

Revoke an asset’s public link. `operationId: delete-asset-share`

scope `assets:write` · → 200 · limit 600/300s · free

Deletes the link. The page and the player answer 404 at once, and the address never works again. `revoked` is false when the asset had no link.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The asset id. Format `id`. |

```bash
curl -X DELETE "https://looptake.com/api/v1/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7/share" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "revoked": true
  }
}
```

## Content

Render status and the finished media for an accepted suggestion or a studio job.

### GET /content/{id}

Read render status. `operationId: get-content`

scope `content:write` · → 200 · limit 600/300s · free

Poll this for studio jobs. `pending` and `rendering` are in progress; `ready` and `failed` are terminal. A failed render releases its usage.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The content id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/content/c02119cb-ed7a-40ed-87fe-c18edc1fa1a2" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "c02119cb-ed7a-40ed-87fe-c18edc1fa1a2",
    "generationId": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
    "format": "walloftext",
    "renderStatus": "ready",
    "media": [
      {
        "kind": "video",
        "url": "https://cdn.looptake.com/c02119cb-ed7a-40ed-87fe-c18edc1fa1a2/video.mp4",
        "width": 1080,
        "height": 1920,
        "durationMs": 8000
      }
    ]
  }
}
```

### GET /content/{id}/download

Get a download URL for the finished media. `operationId: get-content-download`

scope `content:write` · → 200 · limit 600/300s · free

Returns a short-lived signed URL. If the media does not exist yet, starts the render and returns 409. Poll until 200.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The content id. Format `id`. |

- On 409, retry after a few seconds. A 409 for a failed render is final; its usage was released.
- Media is kept indefinitely, also in archived workspaces. Only DELETE /influencers/{id} removes media (that influencer’s videos).

```bash
curl "https://looptake.com/api/v1/content/c02119cb-ed7a-40ed-87fe-c18edc1fa1a2/download" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "url": "https://cdn.looptake.com/c02119cb-ed7a-40ed-87fe-c18edc1fa1a2/video.mp4?sig=…",
    "expiresAt": "2026-08-12T12:35:00Z",
    "bytes": 3120044,
    "contentType": "video/mp4"
  }
}
```

## Content studio

The content studio renders, one endpoint per named render. All accept a job and return 202; none blocks.

All fourteen answer `202` with the same envelope — only the id differs — and all use the plan per render, held at acceptance and released automatically if the render fails:

```json
{
  "success": true,
  "data": {
    "contentId": "a358a75e-6678-42fe-b595-5415fcea62d0",
    "renderStatus": "pending",
    "statusUrl": "https://looptake.com/api/v1/content/a358a75e-6678-42fe-b595-5415fcea62d0"
  }
}
```

Poll `statusUrl` (`GET /content/{id}`) until `renderStatus` is `ready` or `failed`.

### POST /content/character-swap

Replace the person in a video. `operationId: post-content-character-swap`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

Replaces the presenter in a video and keeps its timing and framing.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `videoUrl` | `string` | yes | Source video. Its motion and timing are kept. Format `uri`. |
| `characterImageUrl` | `string` | yes | Image of the new face. Format `uri`. |
| `scene` | `string` | — | Setting for the new character. |
| `keepSourceAudio` | `boolean` | — | Keeps the original audio instead of a new voice. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/character-swap" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "videoUrl": "https://cdn.example.com/hook.mp4",
  "characterImageUrl": "https://cdn.example.com/mara.jpg",
  "keepSourceAudio": true
}'
```

### POST /content/green-screen-mobile

Present in front of an app screen. `operationId: post-content-green-screen-mobile`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

A presenter in front of your app screenshot, reading your script.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `appScreenshot` | `string` | yes | App screenshot shown behind the presenter. Format `uri`. |
| `presenterImage` | `string` | yes | Presenter image. Format `uri`. |
| `script` | `string` | yes | Presenter script. |
| `duration` | `integer` | — | Target length in seconds. |
| `language` | `enum` | — | BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input. One of: `ar`, `bg`, `bn`, `cs`, `da`, `de`, `el`, `en`, `en-GB`, `es-419`, `es-ES`, `et`, `fi`, `fil`, `fr-CA`, `fr-FR`, `he`, `hi`, `hr`, `hu`, `id`, `it`, `ja`, `ko`, `lt`, `lv`, `ms`, `nl`, `no`, `pl`, `pt-BR`, `pt-PT`, `ro`, `ru`, `sk`, `sl`, `sv`, `ta`, `th`, `tr`, `uk`, `ur`, `vi`, `zh-Hans`. Default `en`. |
| `captionOverlay` | `boolean` | — | Burns word-level captions into the video. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/green-screen-mobile" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "appScreenshot": "https://cdn.example.com/screen.png",
  "presenterImage": "https://cdn.example.com/mara.jpg",
  "script": "This is the reorder screen. Three inputs, and it tells you the day to order.",
  "duration": 18
}'
```

### POST /content/clone-video

Put your character inside a video that worked. `operationId: post-content-clone-video`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

Renders your character performing the motion of a source video, with the same timing.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `imageUrl` | `string` | yes | The character to render. Format `uri`. |
| `videoUrl` | `string` | yes | Source video whose motion is copied. Format `uri`. |
| `videoDuration` | `integer` | — | Uses only the first N seconds. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/clone-video" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "imageUrl": "https://cdn.example.com/mara.jpg",
  "videoUrl": "https://cdn.example.com/trend.mp4",
  "videoDuration": 9
}'
```

### POST /content/talking-head

One presenter, one script, to camera. `operationId: post-content-talking-head`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

A lip-synced presenter reading your script. Omit the appearance fields to pick one from the brand context; set them to reuse one character.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `script` | `string` | yes | What they say, word for word. |
| `avatarImageUrl` | `string` | — | Face image. Default: built from the appearance fields or the brand context. Format `uri`. |
| `duration` | `integer` | — | Target length in seconds. |
| `language` | `enum` | — | BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input. One of: `ar`, `bg`, `bn`, `cs`, `da`, `de`, `el`, `en`, `en-GB`, `es-419`, `es-ES`, `et`, `fi`, `fil`, `fr-CA`, `fr-FR`, `he`, `hi`, `hr`, `hu`, `id`, `it`, `ja`, `ko`, `lt`, `lv`, `ms`, `nl`, `no`, `pl`, `pt-BR`, `pt-PT`, `ro`, `ru`, `sk`, `sl`, `sv`, `ta`, `th`, `tr`, `uk`, `ur`, `vi`, `zh-Hans`. Default `en`. |
| `mode` | `string` | — | Render mode to produce the video in. |
| `gender` | `string` | — | Presented gender of the character. |
| `age` | `integer` | — | Apparent age of the character. |
| `ethnicity` | `string` | — | Apparent ethnicity of the character. |
| `appearance` | `string` | — | Free text: clothing, setting, framing. |
| `referenceImages` | `string[]` | — | Extra reference images for a consistent character. |
| `captionOverlay` | `boolean` | — | Burns word-level captions into the video. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/talking-head" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "script": "Your reorder point is a guess until you know three numbers. Here they are.",
  "duration": 20,
  "language": "en",
  "captionOverlay": true
}'
```

### POST /content/talking-head-green-screen

Presenter over your demo footage. `operationId: post-content-talking-head-green-screen`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

The presenter in a corner of the frame, with your demo video behind.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `script` | `string` | yes | Presenter script. |
| `avatarImageUrl` | `string` | yes | The presenter’s face. Format `uri`. |
| `demoVideoUrl` | `string` | yes | The footage behind them. Format `uri`. |
| `demoThumb` | `string` | — | Cover frame for the demo layer. Format `uri`. |
| `avatarPosition` | `string` | — | Presenter position, for example `bottom-left`. |
| `duration` | `integer` | — | Target length in seconds. |
| `language` | `enum` | — | BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input. One of: `ar`, `bg`, `bn`, `cs`, `da`, `de`, `el`, `en`, `en-GB`, `es-419`, `es-ES`, `et`, `fi`, `fil`, `fr-CA`, `fr-FR`, `he`, `hi`, `hr`, `hu`, `id`, `it`, `ja`, `ko`, `lt`, `lv`, `ms`, `nl`, `no`, `pl`, `pt-BR`, `pt-PT`, `ro`, `ru`, `sk`, `sl`, `sv`, `ta`, `th`, `tr`, `uk`, `ur`, `vi`, `zh-Hans`. Default `en`. |
| `captionOverlay` | `boolean` | — | Burns word-level captions into the video. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/talking-head-green-screen" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "script": "Watch what happens when stock drops below the reorder point.",
  "avatarImageUrl": "https://cdn.example.com/mara.jpg",
  "demoVideoUrl": "https://cdn.example.com/demo.mp4",
  "avatarPosition": "bottom-left"
}'
```

### POST /content/interview

A two-shot podcast cut. `operationId: post-content-interview`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

A two-person podcast-style interview.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `script` | `string` | yes | The dialogue to speak. |
| `avatarImageUrl` | `string` | — | The interviewee’s face. Format `uri`. |
| `duration` | `integer` | — | Target length in seconds. |
| `language` | `enum` | — | BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input. One of: `ar`, `bg`, `bn`, `cs`, `da`, `de`, `el`, `en`, `en-GB`, `es-419`, `es-ES`, `et`, `fi`, `fil`, `fr-CA`, `fr-FR`, `he`, `hi`, `hr`, `hu`, `id`, `it`, `ja`, `ko`, `lt`, `lv`, `ms`, `nl`, `no`, `pl`, `pt-BR`, `pt-PT`, `ro`, `ru`, `sk`, `sl`, `sv`, `ta`, `th`, `tr`, `uk`, `ur`, `vi`, `zh-Hans`. Default `en`. |
| `gender` | `string` | — | Presented gender of the character. |
| `age` | `integer` | — | Apparent age of the character. |
| `ethnicity` | `string` | — | Apparent ethnicity of the character. |
| `appearance` | `string` | — | Free text: clothing, setting, framing. |
| `captionOverlay` | `boolean` | — | Burns word-level captions into the video. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/interview" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "script": "So what actually goes wrong? You order on a Monday because you always have.",
  "duration": 22
}'
```

### POST /content/product-spokesperson

A presenter holding your product. `operationId: post-content-product-spokesperson`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

A presenter holding your product, generated from a product photo. `instruction` says what they do with it.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `script` | `string` | yes | What the spokesperson says. |
| `spokespersonImage` | `string` | — | The presenter’s face. Format `uri`. |
| `avatarImage` | `string` | — | An alternative character reference. Format `uri`. |
| `productImage` | `string` | — | Product photo, best on a plain background. Format `uri`. |
| `instruction` | `string` | — | Action with the product, for example hold it or open it. |
| `duration` | `integer` | — | Target length in seconds. |
| `language` | `enum` | — | BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input. One of: `ar`, `bg`, `bn`, `cs`, `da`, `de`, `el`, `en`, `en-GB`, `es-419`, `es-ES`, `et`, `fi`, `fil`, `fr-CA`, `fr-FR`, `he`, `hi`, `hr`, `hu`, `id`, `it`, `ja`, `ko`, `lt`, `lv`, `ms`, `nl`, `no`, `pl`, `pt-BR`, `pt-PT`, `ro`, `ru`, `sk`, `sl`, `sv`, `ta`, `th`, `tr`, `uk`, `ur`, `vi`, `zh-Hans`. Default `en`. |
| `captionOverlay` | `boolean` | — | Burns word-level captions into the video. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/product-spokesperson" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "script": "It fits in a shirt pocket and it holds a week of stock counts.",
  "productImage": "https://cdn.example.com/scanner.jpg",
  "instruction": "Hold it up, then turn it to show the screen."
}'
```

### POST /content/grid-video

Four variations at once. `operationId: post-content-grid-video`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

Four variations in one 2x2 grid video.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | — | Steers the script. Default: the brand context picks the topic. |
| `mentionBusiness` | `boolean` | — | Names the brand in the script. Default `true`. |
| `portrait` | `boolean` | — | 9:16 when true; square when false. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/grid-video" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "prompt": "Four ways a shelf goes empty",
  "portrait": true
}'
```

### POST /content/listicle

Numbered points, one at a time. `operationId: post-content-listicle`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

A numbered list shown one point at a time.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | — | Steers the script. Default: the brand context picks the topic. |
| `mentionBusiness` | `boolean` | — | Names the brand in the script. Default `true`. |
| `layout` | `string` | — | List layout, for example `stacked` or `card`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/listicle" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "prompt": "Five signs you are about to run out of your best seller",
  "layout": "stacked"
}'
```

### POST /content/ask-me-anything

A question card, answered to camera. `operationId: post-content-ask-me-anything`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

A question card answered to camera.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | — | Steers the script. Default: the brand context picks the topic. |
| `mentionBusiness` | `boolean` | — | Names the brand in the script. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/ask-me-anything" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "prompt": "Why not just use a spreadsheet?"
}'
```

### POST /content/ranking

A tier list from your category. `operationId: post-content-ranking`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

A ranked tier list on a topic.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | — | Steers the script. Default: the brand context picks the topic. |
| `mentionBusiness` | `boolean` | — | Names the brand in the script. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/ranking" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "prompt": "Stock-control methods, worst to best"
}'
```

### POST /content/split-screen

Demo above, retention clip below. `operationId: post-content-split-screen`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

Demo video on top, an attention clip below.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | — | Steers the script. Default: the brand context picks the topic. |
| `caption` | `string` | — | On-screen text over the demo. |
| `mentionBusiness` | `boolean` | — | Names the brand in the script. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/split-screen" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "prompt": "Reorder point, explained in nine seconds",
  "caption": "The number you are guessing"
}'
```

### POST /content/fade-in-video

One image, one line, one slow push. `operationId: post-content-fade-in-video`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

One image with one line of text and a slow zoom.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | — | Steers the script. Default: the brand context picks the topic. |
| `imageUrl` | `string` | — | The image. Generated from the brand context if omitted. Format `uri`. |
| `mentionBusiness` | `boolean` | — | Names the brand in the script. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/fade-in-video" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "prompt": "The shelf that never empties",
  "imageUrl": "https://cdn.example.com/shelf.jpg"
}'
```

### POST /content/hook-demo

A three-second hook stitched onto real footage. `operationId: post-content-hook-demo`

scope `content:write` · → 202 · limit 30/300s · uses the plan per render · honours `Idempotency-Key` · **poll `statusUrl`**

A short hook clip joined to your product footage.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `hookVideoUrl` | `string` | yes | Opening hook clip, usually about 3 seconds. Format `uri`. |
| `demoVideoUrl` | `string` | yes | Product footage played after the hook. Format `uri`. |
| `caption` | `string` | — | On-screen text over the hook. |
| `prompt` | `string` | — | Steers the script. Default: the brand context picks the topic. |
| `hookThumb` | `string` | — | Cover frame for the hook layer. Format `uri`. |
| `mentionBusiness` | `boolean` | — | Names the brand in the script. Default `true`. |
| `influencerId` | `string` | — | Attributes the render to an AI influencer, so it can be published from that influencer’s accounts. Format `id`. |
| `name` | `string` | — | Label for the piece in your library. Defaults to the format name and the creation time. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/content/hook-demo" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "hookVideoUrl": "https://cdn.example.com/hook.mp4",
  "demoVideoUrl": "https://cdn.example.com/demo.mp4",
  "caption": "I found out the expensive way"
}'
```

## Analytics

Performance by window, by network and by post, read from ViceVox.

### GET /analytics/overview

Read performance for a period. `operationId: get-analytics-overview`

scope `analytics:read` · → 200 · limit 600/300s · free

Views, likes, followers and clicks for a period, with the previous period of equal length. Set either `window` or `from`/`to`, for example `?from=2026-01-01&to=2026-03-31`.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `window` | `enum` | — | Period length. Not with `from`/`to`. One of: `7d`, `28d`, `90d`. Default `28d`. |
| `from` | `string` | — | First day, inclusive. Needs `to`; not with `window`. Format `date`. |
| `to` | `string` | — | Last day, inclusive. Not after today. Format `date`. |
| `platform` | `enum` | — | Only posts to accounts on this network. One of: `tiktok`, `instagram`, `youtube`, `facebook`, `linkedin`, `pinterest`, `reddit`, `x`, `threads`, `bluesky`, `mastodon`, `discord`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

- Sending `window` and `from`/`to` together is `400 invalid_input`.
- A range needs both `from` and `to`.
- A range is at most 366 days, both ends included; longer is `400`.
- `to` may not be after today.
- `range` is the resolved period: inclusive `from` and `to` instants at microsecond precision, and `days`.
- `coverage.since` is the workspace creation time. `coverage.complete` is false if the period starts earlier; that part reads as zero.
- `window` is `null` when a range was given.
- `byPlatform` has one row per network an account published to in the period, in name order.

```bash
curl "https://looptake.com/api/v1/analytics/overview?from=2026-01-01&to=2026-03-31" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "window": null,
    "range": {
      "from": "2026-01-01T00:00:00.000000Z",
      "to": "2026-03-31T23:59:59.999999Z",
      "days": 90
    },
    "coverage": {
      "since": "2025-11-04T10:12:00Z",
      "complete": true
    },
    "totals": {
      "views": 184220,
      "likes": 9104,
      "comments": 612,
      "shares": 1488,
      "saves": 2210,
      "followers": 1342,
      "clicks": 806
    },
    "previous": {
      "views": 141980,
      "likes": 7220,
      "comments": 501,
      "shares": 1102,
      "saves": 1740,
      "followers": 1109,
      "clicks": 615
    },
    "byPlatform": [
      {
        "platform": "tiktok",
        "views": 131870,
        "followers": 0
      },
      {
        "platform": "youtube",
        "views": 52350,
        "followers": 0
      }
    ]
  }
}
```

### GET /analytics/posts

Read per-post performance. `operationId: get-analytics-posts`

scope `analytics:read` · → 200 · limit 600/300s · free · paginated

One row per post per account, sortable. `platform` is the account’s network. ViceVox reads the numbers from each post. `clicks` is set for posts with an attribution link. `signups` is always `null` (not measured).

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `sort` | `enum` | — | Column to order by. One of: `views`, `likes`, `comments`, `shares`, `saves`, `clicks`, `publishedAt`. Default `views`. |
| `order` | `enum` | — | Sort direction. One of: `asc`, `desc`. Default `desc`. |
| `from` | `string` | — | Inclusive lower bound on the publish date. Format `date`. |
| `to` | `string` | — | Inclusive upper bound on the publish date. Format `date`. |
| `platform` | `enum` | — | Only posts to accounts on this network. One of: `tiktok`, `instagram`, `youtube`, `facebook`, `linkedin`, `pinterest`, `reddit`, `x`, `threads`, `bluesky`, `mastodon`, `discord`. |
| `page` | `integer` | — | One-based page number. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Items per page. Default `20`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl "https://looptake.com/api/v1/analytics/posts?sort=views&order=desc&limit=1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "postId": "973821cf-5cc7-44f7-8795-e68da31c59ef",
      "caption": "The maths nobody runs before they run out.",
      "platform": "tiktok",
      "format": "walloftext",
      "angle": "The cost of one stockout",
      "publishedAt": "2026-09-01T15:00:11Z",
      "views": 48210,
      "likes": 3110,
      "comments": 240,
      "shares": 610,
      "saves": 880,
      "clicks": 214,
      "signups": null
    }
  ],
  "pagination": {
    "total": 120,
    "page": 1,
    "limit": 1,
    "pages": 120
  }
}
```

### GET /analytics/export

Export per-post performance as CSV. `operationId: get-analytics-export`

scope `analytics:read` · → 200 · limit 600/300s · free

Returns the `GET /analytics/posts` rows for the same filters as a `text/csv` attachment, one row per post per account. Fields are quoted per RFC 4180; values that start like a formula get a leading apostrophe.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `sort` | `enum` | — | Column to order by. One of: `views`, `likes`, `comments`, `shares`, `saves`, `clicks`, `publishedAt`. Default `views`. |
| `order` | `enum` | — | Sort direction. One of: `asc`, `desc`. Default `desc`. |
| `from` | `string` | — | Inclusive lower bound on the publish date. Format `date`. |
| `to` | `string` | — | Inclusive upper bound on the publish date. Format `date`. |
| `platform` | `enum` | — | Only posts to accounts on this network. One of: `tiktok`, `instagram`, `youtube`, `facebook`, `linkedin`, `pinterest`, `reddit`, `x`, `threads`, `bluesky`, `mastodon`, `discord`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

- The file starts with a UTF-8 byte-order mark.
- Records end with CRLF; newlines inside captions are LF.
- Includes `caption`, which `GET /analytics/posts` does not.
- Omits `signups`.
- Too many matching rows is `400 invalid_input`; narrow the filter.

```bash
curl "https://looptake.com/api/v1/analytics/export?from=2026-08-01&to=2026-08-31" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```csv
"postId","platform","publishedAt","format","angle","caption","views","likes","comments","shares","saves","clicks"
"973821cf-5cc7-44f7-8795-e68da31c59ef","tiktok","2026-08-01T15:00:11Z","walloftext","The cost of one stockout","The maths nobody runs, before they run out.","48210","3110","240","610","880","214"

```

### POST /analytics/reports

Share a performance report by link. `operationId: post-analytics-reports`

scope `analytics:read` · → 201 · limit 600/300s · free

Creates a signed URL that shows one workspace’s numbers for one period to anyone. The period is fixed at creation. Set `window` or `from`/`to` as on `GET /analytics/overview`. The URL is returned only once.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `recipientLabel` | `string` | yes | Who the link is for. Stored as the record of the recipient. |
| `window` | `enum` | — | Period length. Not with `from`/`to`. One of: `7d`, `28d`, `90d`. Default `28d`. |
| `from` | `string` | — | First day, inclusive. Needs `to`; not with `window`. Format `date`. |
| `to` | `string` | — | Last day, inclusive. Not after today. Format `date`. |
| `expiresInDays` | `integer 1-30` | — | Link lifetime in days. Default `7`. |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

- The report shows totals and the ten most-watched posts. It has no ids and no draft captions.
- The report omits `angle`; the CSV export has it.
- Needs only `analytics:read`.
- Period rules and errors match `GET /analytics/overview`.
- `window` echoes the period: `28d` for a window, `2026-04-01..2026-06-30` for a range.
- `periodStart` and `periodEnd` are inclusive, at microsecond precision, as `range` on GET /analytics/overview. For a range they start at the `from` date.

```bash
curl -X POST "https://looptake.com/api/v1/analytics/reports" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "recipientLabel": "Dana at Acme",
  "window": "28d",
  "expiresInDays": 14
}'
```

```json
{
  "success": true,
  "data": {
    "id": "b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412",
    "recipientLabel": "Dana at Acme",
    "window": "28d",
    "periodStart": "2026-08-05T09:00:00.000001Z",
    "periodEnd": "2026-09-02T09:00:00.000000Z",
    "expiresAt": "2026-09-16T09:00:00Z",
    "url": "https://looptake.com/report/b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412.1789347600.4f1c9a0e2b7d8351c6a4f0e9b2d7315a8c0e4f61a9d3b7250c8e1f4a6d039b2c"
  }
}
```

### DELETE /analytics/reports/{id}

Revoke a shared report link. `operationId: delete-analytics-report`

scope `analytics:read` · → 200 · limit 600/300s · free

Revokes the link at once, including copies already shared. A second revoke keeps the first `revokedAt`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The report id from the create call. Format `id`. |

- An unknown id, or one belonging to another team, is `404 not_found`.

```bash
curl -X DELETE "https://looptake.com/api/v1/analytics/reports/b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412",
    "revokedAt": "2026-09-03T11:20:04Z"
  }
}
```

## Trends

The daily trend library: sounds, formats, topics and hashtags on TikTok, Instagram and YouTube.

### GET /trends

Read the daily trend library. `operationId: get-trends`

scope `generations:read` · → 200 · limit 10/300s · free · paginated

Sounds, formats, topics and hashtags per platform, refreshed daily. `observedAt` is when the entry was recorded.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `platform` | `enum` | — | Restricts to one network. One of: `tiktok`, `instagram`, `youtube`. |
| `kind` | `enum` | — | Only this kind. One of: `sound`, `format`, `topic`, `hashtag`. |
| `page` | `integer` | — | One-based page number. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Items per page. Default `20`. |

```bash
curl "https://looptake.com/api/v1/trends?platform=tiktok&kind=sound&limit=1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "282e5c8b-5e73-4646-b03c-75bc8e0b034c",
      "platform": "tiktok",
      "kind": "sound",
      "title": "Slowed piano loop, 92 bpm",
      "metric": "Used on 41,000 videos in the last 24 hours",
      "observedAt": "2026-08-12T05:00:00Z"
    }
  ],
  "pagination": {
    "total": 80,
    "page": 1,
    "limit": 1,
    "pages": 80
  }
}
```

## Webhooks

Five events sent to a URL you own.

### GET /webhooks

List webhook endpoints and their recent deliveries. `operationId: get-webhooks`

scope `webhooks:write` · → 200 · limit 600/300s · free

Each endpoint has its last five deliveries with every attempt: response status, latency and transport error. `status` is `active`, `paused` (by you) or `disabled` (by us after repeated failures; see `disabledReason`). The signing secret is not returned.

- Delivery is at-least-once. Deduplicate on the `Looptake-Delivery` header (the delivery `id`, the same on every attempt).

```bash
curl "https://looptake.com/api/v1/webhooks" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "ae7ede5e-9f5a-42a3-8901-40b74b2130af",
      "url": "https://northwind.example/hooks/looptake",
      "events": [
        "post.published",
        "post.failed"
      ],
      "workspaceId": null,
      "secretLast4": null,
      "status": "active",
      "failureCount": 0,
      "disabledAt": null,
      "disabledReason": null,
      "lastDeliveryAt": "2026-08-13T09:00:12Z",
      "createdAt": "2026-07-20T08:00:00Z",
      "deliveries": [
        {
          "id": "5b0d6f0a-6e0a-4a3e-8f2f-0d7a2d0e9b11",
          "event": "post.published",
          "status": "delivered",
          "attempts": 2,
          "responseStatus": 200,
          "error": null,
          "nextAttemptAt": null,
          "deliveredAt": "2026-08-13T09:00:12Z",
          "createdAt": "2026-08-13T09:00:00Z",
          "attemptLog": [
            {
              "at": "2026-08-13T09:00:00Z",
              "status": 503,
              "latencyMs": 87,
              "error": "the endpoint answered 503"
            },
            {
              "at": "2026-08-13T09:00:12Z",
              "status": 200,
              "latencyMs": 41,
              "error": null
            }
          ]
        }
      ]
    }
  ]
}
```

### POST /webhooks

Create a webhook endpoint. `operationId: post-webhooks`

scope `webhooks:write` · → 201 · limit 600/300s · free

Events: `post.published`, `post.failed`, `content.ready`, `usage.threshold` and `lab.item.finished`. The response has the signing secret, once. Each delivery has `Looptake-Signature: t=<unix>,v1=<hex>`, an HMAC-SHA-256 over `<t>.<raw body>`. See /developers/docs/webhooks.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `url` | `string` | yes | Where deliveries are posted. Must be HTTPS. Format `uri`. |
| `events` | `enum` | yes | Events to receive. At least one. One of: `post.published`, `post.failed`, `content.ready`, `usage.threshold`, `lab.item.finished`. |
| `workspaceId` | `string` | — | Only events from this workspace. Format `id`. |

- `secret` is returned only here.
- A second endpoint with the same URL is 409.

```bash
curl -X POST "https://looptake.com/api/v1/webhooks" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "url": "https://northwind.example/hooks/looptake",
  "events": [
    "post.published",
    "post.failed"
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "id": "ae7ede5e-9f5a-42a3-8901-40b74b2130af",
    "url": "https://northwind.example/hooks/looptake",
    "events": [
      "post.published",
      "post.failed"
    ],
    "secret": "whsec_9f13c0a8b24e7d5162af38cc90b1e774",
    "status": "active"
  }
}
```

### PATCH /webhooks/{id}

Correct an endpoint, or switch it back on. `operationId: patch-webhook`

scope `webhooks:write` · → 200 · limit 600/300s · free

Omitted fields are unchanged. `events` replaces the list; an empty array is `400 invalid_input`. `active: false` pauses deliveries. `active: true` resumes, also from `disabled`, and clears `disabledAt`, `disabledReason` and `failureCount`. `workspaceId` cannot be changed.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The webhook id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `url` | `string` | — | Where deliveries are posted. Must be HTTPS. Format `uri`. |
| `events` | `enum` | — | New event list, replacing the old one. At least one. One of: `post.published`, `post.failed`, `content.ready`, `usage.threshold`, `lab.item.finished`. |
| `active` | `boolean` | — | Turns delivery on or off. `true` also clears a disablement. |

- The signing secret does not change.
- An empty body is `400 invalid_input`.
- Changing to a URL the team already uses is `409`.

```bash
curl -X PATCH "https://looptake.com/api/v1/webhooks/ae7ede5e-9f5a-42a3-8901-40b74b2130af" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "events": [
    "post.published"
  ],
  "active": true
}'
```

```json
{
  "success": true,
  "data": {
    "id": "ae7ede5e-9f5a-42a3-8901-40b74b2130af",
    "url": "https://northwind.example/hooks/looptake",
    "events": [
      "post.published"
    ],
    "workspaceId": null,
    "secretLast4": null,
    "status": "active",
    "failureCount": 0,
    "disabledAt": null,
    "disabledReason": null,
    "lastDeliveryAt": "2026-08-13T09:00:12Z",
    "createdAt": "2026-07-20T08:00:00Z",
    "deliveries": []
  }
}
```

### DELETE /webhooks/{id}

Delete a webhook endpoint. `operationId: delete-webhook`

scope `webhooks:write` · → 200 · limit 600/300s · free

Stops deliveries at once. In-flight deliveries are not recalled. Delivery history and the secret are deleted; to pause instead, `PATCH` with `active: false`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The webhook id. Format `id`. |

```bash
curl -X DELETE "https://looptake.com/api/v1/webhooks/ae7ede5e-9f5a-42a3-8901-40b74b2130af" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "ae7ede5e-9f5a-42a3-8901-40b74b2130af",
    "deleted": true
  }
}
```

## Brand context

Re-read the website and rebuild the brand context every generation is written from.

### POST /brand/analyze

Re-derive the brand context. `operationId: post-brand-analyze`

scope `workspaces:write` · → 202 · limit 600/300s · uses the plan per language-model call · **poll `statusUrl`**

Crawls the site again and rebuilds the brand context (identity, audience, tone, value propositions, angles, keywords, competitors, palette). Later generations use it. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `url` | `string` | — | Site to read. Defaults to the workspace’s `websiteUrl`. Format `uri`. |
| `workspaceId` | `string` | — | Workspace to rebuild. Defaults to the key’s default workspace. Format `id`. |

- Poll GET /workspaces/{id} until `brandContext.refreshedAt` is later than this call.

```bash
curl -X POST "https://looptake.com/api/v1/brand/analyze" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "url": "https://northwind.example"
}'
```

```json
{
  "success": true,
  "data": {
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "status": "analyzing",
    "statusUrl": "https://looptake.com/api/v1/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c"
  }
}
```

### DELETE /brand

Delete the brand context. `operationId: delete-brand`

scope `workspaces:write` · → 200 · limit 600/300s · free

Deletes the workspace’s brand context, for example after a crawl read the wrong site. A failed crawl does not replace a wrong context, so use this. A second delete is 404.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `workspaceId` | `string` | — | Workspace to clear. Defaults to the key’s default workspace. Format `id`. |

- Only the brand context is deleted.

```bash
curl -X DELETE "https://looptake.com/api/v1/brand?workspaceId=91e14cbf-2c80-4b3b-a6bf-776bbde6b54c" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "deleted": true
  }
}
```

## Lab

Every image, video and audio model: the catalog, quotes, runs across up to six models, Language swap, Lipsync, Captions, Remix, Face swap, Draft and Finish, the Model Advisor and the Director.

### GET /models

List every image, video and audio model with its price. `operationId: get-models`

scope `any` · → 200 · limit 600/300s · free

The catalog the Lab runs: every model with its kind, inputs, resolutions, durations, sound, reference limit, request `params`, tags and the provider’s USD list price by tier. `price.unit` is `second` (of video), `image`, `megapixel_second` (upscale), `thousand_characters` (1,000 characters of speech), `minute` (of audio to transcribe) or `track` (music). `price.estimate` is true where the provider bills by token or by second of speech, converted at 15 characters per second, and for music; the receipt decides. `price.imageInputUsd`, where present, is the price of each picture sent with a job (a reference, a frame or a picture to edit); a per-token price is converted at a high token count per picture. Speech models also list `voices` (stock voice ids, the first is the default) and `formats` (`mp3`, `pcm`). `voiceCloning: true` marks a speech model that clones a voice from a recording; `multiSpeaker: true` one that voices a dialogue in one request. Needs no key. POST /models/quote gives the price of a job.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `kind` | `enum` | — | Only models of this kind. `speech` is text to speech; `transcription` is speech to text. One of: `video`, `image`, `edit`, `upscale`, `avatar`, `speech`, `transcription`, `music`. |
| `tag` | `string` | — | Only models with this tag, such as `realism`, `audio`, `cloning` or `lipsync`. |
| `available` | `boolean` | — | Only the models a provider this instance has set up serves now. Each model says `available` either way. |

- Rates are the provider’s list prices. A run is quoted from the rate. It settles at the quote, or at the provider’s bill when that is higher, and never above what it held.

```bash
curl "https://looptake.com/api/v1/models?kind=video&tag=dialogue" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "source": "openrouter",
    "syncedAt": "2026-10-28",
    "models": [
      {
        "id": "vendor/video-e",
        "name": "Video E",
        "lab": "Vendor",
        "kind": "video",
        "inputs": [
          "text",
          "first_frame",
          "last_frame",
          "reference"
        ],
        "resolutions": [
          "480p",
          "720p"
        ],
        "aspectRatios": [
          "16:9",
          "4:3",
          "1:1",
          "3:4",
          "9:16",
          "21:9"
        ],
        "durations": [
          4,
          5,
          6,
          7,
          8,
          9,
          10,
          11,
          12,
          13,
          14,
          15
        ],
        "audio": true,
        "maxReferences": 4,
        "price": {
          "unit": "second",
          "rates": {
            "480p": 0.1028,
            "720p": 0.23112
          },
          "estimate": false
        },
        "draft": "480p",
        "tags": [
          "realism",
          "dialogue",
          "multi-shot",
          "audio",
          "long",
          "image-to-video"
        ],
        "available": true
      }
    ]
  }
}
```

### POST /models/quote

Price one job on one model. `operationId: post-models-quote`

scope `generations:read` · → 200 · limit 600/300s · free

What one job would take, in credits, before it runs: `usage.lane` is `metered` or `own_keys` (the team’s own provider key, which uses no credits); `usage.credits` is what the job takes and `usage.moreLikeThis` how many more fit in what is left. With billing off, `usage.costUsd` is the provider’s list price instead. A job is seconds of video, images, `characters` of text to speak, seconds of audio to transcribe, or music tracks, by the model’s `price.unit`. A run reserves 1.5 times the quote while it works, because token billing and minimum billing on short clips can put the receipt above the list price. `estimate: true` marks a price the receipt decides: token billing, speech billed by the second, and music. Send `images` to count the pictures the job sends.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `model` | `string` | yes | A model id from GET /models. |
| `tier` | `string` | — | A resolution or quality the model offers. Default: its first listed tier. |
| `seconds` | `integer` | — | Seconds of output, for video. Default: the model’s first listed duration. For transcription, seconds of input audio. Default 60. Min 1. |
| `audio` | `boolean` | — | Whether sound is generated. Default: on where the model makes sound. |
| `count` | `integer 1-10` | — | Images, for image models, or tracks, for music. Default 1. |
| `characters` | `integer 1-100000` | — | Characters of text to speak, for speech models. Default 1,000. |
| `images` | `integer` | — | Pictures sent with the job: references, frames and a picture to edit. Each adds the model’s `price.imageInputUsd`, once per job. Default 0. Min 0. |

```bash
curl -X POST "https://looptake.com/api/v1/models/quote" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "model": "vendor/video-e",
  "tier": "480p",
  "seconds": 4
}'
```

```json
{
  "success": true,
  "data": {
    "model": "vendor/video-e",
    "tier": "480p",
    "priceIsEstimate": false,
    "usage": {
      "lane": "metered",
      "credits": 42,
      "moreLikeThis": 32,
      "costUsd": null
    }
  }
}
```

### POST /lab/runs

Run one prompt on one to six models, or a clip or image tool. `operationId: post-lab-runs`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per job, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

Starts one item per model, all of one kind; a dub starts one item per target language, a caption run one item on its transcriber, and a clip tool one item that runs no model. Each item is quoted from the catalog and held at 1.5 times its quote before the work. When an item finishes its usage settles at its quote, or at the provider’s receipt when that is higher, and the rest of the hold goes back at once; a failed item releases everything. `draft: true` runs each model at its cheapest tier. One `tier` applies to every model that offers it; the others use their default. Poll GET /lab/runs/{id}.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `kind` | `enum` | yes | What the run makes. Every model must be of this kind, except that `voice` and `dub` take `speech` models, `caption` takes a `transcription` model tagged `timestamps`, `lipsync`, `remix` and `faceswap` take models with that tag, `resync` takes a model tagged `lipsync`, and `cutout`, `relight` and `expand` take `image` models that take a reference. The clip tools `trim`, `reframe`, `sound`, `speed`, `grade` and `join` take no model. One of: `video`, `image`, `edit`, `upscale`, `avatar`, `speech`, `voice`, `music`, `dub`, `lipsync`, `caption`, `remix`, `faceswap`, `trim`, `reframe`, `sound`, `speed`, `grade`, `join`, `cutout`, `relight`, `expand`, `resync`. |
| `prompt` | `string` | — | The final prompt text, with any Director fields, look and camera moves already in it. For an avatar, the script; for speech, the text to speak. Required for image, video, edit, upscale, avatar, music, speech without `turns`, and a remix swap, where it says what to put in. Voice, dub, lipsync and resync fill a short default; for lipsync and resync it directs the motion. For a motion remix or a face swap it is extra direction, up to 7,500 characters, added to the instruction the model is sent. For relight, the light in your words, with or without `preset`; for expand, what fills the new area. Not used by caption, cutout or the clip tools. In an image or video prompt, `@handle` calls an element: see `POST /elements/resolve`. |
| `models` | `string[]` | — | One to six model ids from GET /models. Required except for caption, cutout, relight, expand and resync, which run on a default model when it is left out. Music takes one or two; a dub takes exactly one. Caption takes one transcriber tagged `timestamps`, such as `vendor/transcribe-a`. Cutout defaults to the cheapest image model that makes a transparent background; relight and expand to `vendor/image-c`; resync takes one model tagged `lipsync` and defaults to `vendor/avatar-a`. Not used by the clip tools. |
| `draft` | `boolean` | — | Run each model at its cheapest tier. Default `false`. |
| `tier` | `string` | — | A resolution or quality, used by every model that offers it. Remix, faceswap, lipsync and resync take one too, such as `480p` or `720p`, and so do the image tools. |
| `seconds` | `integer` | — | Seconds of video. Required for edit and upscale: the length of the source clip. Required for voice and dub: the source length, 1 to 300. Required for lipsync with `audioUrl`: the recording’s length, 1 to 120; with `script` it may be left out. Required for resync: the clip’s length, 1 to 120. Required for caption: the clip’s length, 1 to 300. Required for remix and faceswap: the clip’s length, 1 to 30, and no longer than every model makes. Required for the clip tools: the clip’s length, 1 to 300; for join, the clips’ length together. For music, the track length, which must be one the model lists when it lists any. Not used by speech, which is quoted per character. Min 1. |
| `aspectRatio` | `string` | — | Such as `9:16`. Every model must offer it. Required for reframe: `9:16`, `1:1`, `4:5` or `16:9`. Required for expand: the new frame. |
| `audio` | `boolean` | — | Set false to turn sound off on models that make it. |
| `count` | `integer 1-10` | — | Images per model, for image runs. |
| `seed` | `integer 0-2147483647` | — | The seed, 0 to 2147483647. Default: a random one in that range, kept on the run and on each item whose model takes a seed, so a finish can repeat it. A model that takes no seed refuses one you set and runs without the random one. |
| `references` | `string[]` | — | Reference image URLs, labelled in the prompt as A, B, C. An avatar takes the portrait and the voice recording here. A motion remix takes one picture, the character; a swap takes at most one, the thing to put in; a face swap takes one, the face. |
| `firstFrame` | `string` | — | An image the clip starts on. Required for lipsync: the portrait, one face looking at the camera. Format `uri`. |
| `lastFrame` | `string` | — | An image the clip ends on. Format `uri`. |
| `sourceVideoUrl` | `string` | — | The clip an edit, an upscale, a voice change, a dub, a caption run, a remix, a face swap, a resync or a clip tool other than join works on. A remix or face swap model fetches it, so it must be a public URL. Format `uri`. |
| `sourceImageUrl` | `string` | — | Required for cutout, relight and expand: the picture to work on. The model fetches it, so it must be a public URL. Format `uri`. |
| `sourceAudioUrl` | `string` | — | The recording a voice change or a dub works on. Voice and dub take exactly one of `sourceAudioUrl` and `sourceVideoUrl`. Format `uri`. |
| `sourceLanguage` | `enum` | — | The language spoken in the source, for voice, dub and caption. Default: detected. One of: `ar`, `bg`, `bn`, `cs`, `da`, `de`, `el`, `en`, `en-GB`, `es-419`, `es-ES`, `et`, `fi`, `fil`, `fr-CA`, `fr-FR`, `he`, `hi`, `hr`, `hu`, `id`, `it`, `ja`, `ko`, `lt`, `lv`, `ms`, `nl`, `no`, `pl`, `pt-BR`, `pt-PT`, `ro`, `ru`, `sk`, `sl`, `sv`, `ta`, `th`, `tr`, `uk`, `ur`, `vi`, `zh-Hans`. |
| `voice` | `string` | — | A stock voice id, for speech, voice and dub. Each model that lists it speaks in it; the others use their default, the first they list. 400 when no model in `models` lists it. For lipsync and resync with `script`: a voice `speechModel` lists, default its first. |
| `voices` | `object` | — | A voice per model, for speech and voice, such as `{"vendor/speech-a": "sarah"}`. Each key must be in `models`, and each value a voice that model lists. |
| `instructions` | `string` | — | Delivery, for speech and voice: tone, pace, emotion. Sent to the models whose `params` has `instructions`; the others ignore it. |
| `voiceUrl` | `string` | — | A recording of one speaker, 10 to 30 seconds, to clone, for speech and voice. Every model must have `voiceCloning`. Not with `voice` or `voices`. Format `uri`. |
| `turns` | `object[]` | — | A dialogue, for speech: 2 to 40 turns `{speaker, text, voice?, instructions?}`, with `speaker` up to 40 characters and `text` up to 2,000. Every model must have `multiSpeaker`. Each speaker gets its turn’s `voice` when the model lists it, else the model’s voices in order. A model that lists no voices needs a `voice` on every turn, as its provider names them. Without `prompt`, the prompt is the turns as `Speaker: text` lines. |
| `languages` | `enum` | — | Target languages, for dub: 1 to 6 different tags. One item per language, in this order. One of: `ar`, `bg`, `bn`, `cs`, `da`, `de`, `el`, `en`, `en-GB`, `es-419`, `es-ES`, `et`, `fi`, `fil`, `fr-CA`, `fr-FR`, `he`, `hi`, `hr`, `hu`, `id`, `it`, `ja`, `ko`, `lt`, `lv`, `ms`, `nl`, `no`, `pl`, `pt-BR`, `pt-PT`, `ro`, `ru`, `sk`, `sl`, `sv`, `ta`, `th`, `tr`, `uk`, `ur`, `vi`, `zh-Hans`. |
| `cloneVoice` | `boolean` | — | For dub: speak in the original speaker’s voice, cloned from a clean slice of the source. Default: true when the model has `voiceCloning` and no `voice` is set. 400 when true and the model cannot clone. |
| `subtitles` | `boolean` | — | For dub: burn subtitles in the target language into the clip. Needs `sourceVideoUrl`. Default `false`. |
| `style` | `string` | — | For music: genre and instruments, such as `lo-fi hip hop, warm Rhodes, vinyl crackle`. |
| `bpm` | `integer 40-240` | — | For music: the tempo in beats per minute. |
| `key` | `string` | — | For music: the musical key, such as `A minor`. |
| `audioUrl` | `string` | — | For lipsync and resync: the recording the face speaks, 1 to 120 seconds. Send it or `script`, not both. The model fetches it, so it must be a public URL. For join: a music or voice track mixed under the clips, faded out at their end. Format `uri`. |
| `audioSeconds` | `integer 1-120` | — | Required for resync with `audioUrl`: the recording’s length, which the item is priced on. |
| `script` | `string` | — | For lipsync and resync, in place of `audioUrl`: words `speechModel` speaks first, about two minutes at most. The item is priced on the time it takes to say, one second per 15 characters, plus the speech. |
| `speechModel` | `string` | — | For lipsync and resync with `script`: the speech model that says it. Default: the instance’s default speech model. GET /models?kind=speech lists them. |
| `frameSeconds` | `number` | — | For resync: the time of the frame to animate, in seconds from the start, below `seconds`. Default: the frame Looptake picks. Min 0. |
| `resyncLips` | `boolean` | — | For dub: re-animate the speaker to each language with the default lip-sync model, from one frame of the clip. Needs `sourceVideoUrl`, one person talking, and `seconds` up to 120. Default `false`. |
| `captions` | `object` | — | For caption: how the captions look, `{style, position, size, color, accent}`, each optional. `style` is `highlight` (default), `pop`, `bounce`, `typewriter`, `outline`, `box`, `glass`, `gradient`, `neon` or `minimal`; `position` is `bottom` (default), `middle` or `top`; `size` is `s`, `m` (default) or `l`; `color` (the text) and `accent` (the spoken word, the box, the glow or the gradient’s end) are `#rrggbb` and default to the style’s own colours. |
| `lines` | `object[]` | — | For caption: edited lines to burn, `{start, end, text, words?}` with times in seconds and `words` as `{text, start, end}`. Lines are in order and do not overlap; `text` is at most 200 characters. With `lines` the clip is not transcribed and the item is quoted and charged 0. Start from an item’s `transcript.lines`. |
| `mode` | `enum` | — | Required for remix and sound. Remix: `motion`, the character in `references` performs the clip’s moves, on video models only; `swap`, the thing `prompt` names is replaced, after the picture in `references` when there is one (video models only), else on any remix model. Sound: `extract` gives the sound as an MP3; `remove` gives the clip with no sound. One of: `motion`, `swap`, `extract`, `remove`. |
| `consent` | `boolean` | — | Required for faceswap, and must be true: "I have the right to use this face. I will not use it to impersonate or mislead anyone." Stored on the run as `params.consent`, `{text, acceptedAt}`. |
| `start` | `number` | — | Required for trim: where the cut starts, in seconds from the start of the clip. Min 0. |
| `end` | `number` | — | Required for trim: where the cut ends, in seconds, after `start` and within `seconds`. A cut is at least 0.5 seconds. Min 0. |
| `fit` | `enum` | — | For reframe. `crop` cuts the new frame out of the clip; `pad` shows the whole clip over a blurred copy of itself. One of: `crop`, `pad`. Default `crop`. |
| `position` | `number` | — | For reframe with `fit: crop`: where across the clip the frame sits, from 0 (the left edge) to 1 (the right). Default `0.5`. |
| `speed` | `number` | — | Required for speed: how many times as fast the clip plays, 0.5 to 2, to two decimals. The sound keeps its pitch. |
| `preset` | `enum` | — | Required for grade: a colour preset, `warm`, `cool`, `mono`, `noir`, `faded`, `contrast`, `vivid`, `vhs` or `film` (grain, softness and lifted blacks that take the clean AI sheen off). For relight: a light, `golden-hour`, `softbox`, `neon`, `overcast` or `candle`; a relight needs `preset`, `prompt` or both. One of: `warm`, `cool`, `mono`, `noir`, `faded`, `contrast`, `vivid`, `vhs`, `film`, `golden-hour`, `softbox`, `neon`, `overcast`, `candle`. |
| `clips` | `string[]` | — | Required for join: 2 to 10 clip URLs, in the order they play. `seconds` is their length together, at most 300. |
| `onBeat` | `boolean` | — | For join with `audioUrl`: end each clip on the last beat of the track it reaches, so every cut lands on the music. A clip that reaches no beat plays whole, and a track with no steady beat is joined as it is. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

- 402 `usage_limit_reached` when the period cannot hold every item; nothing is reserved.
- Items past the plan’s parallel-job limit wait as `queued` and start in the order they were created as running items finish. Free runs 1 at once, Starter 2, Plus 4, Ultra 8, Team 3 a seat and Scale 4 a seat. With billing off there is no limit.
- 429 with `Retry-After` only when the team already has 100 items queued or running.
- Webhook `lab.item.finished` fires once per item that succeeds.
- Speech: one to six speech models speak `prompt`, or the dialogue in `turns`. Quoted per character of the text and the instructions. Each item gives one MP3.
- Voice change: the source is transcribed with the default transcription model, then each speech model speaks each segment again, fitted to its time slot. Quoted as the transcription plus 15 characters of speech per second of source.
- Music: one or two music models; `style`, `bpm`, `key` and `seed` steer the track. Quoted from the list price per track. Each item gives one MP3.
- Dub: one speech model and one item per language. The source is transcribed, the chat model translates each segment to fit its time slot, and the speech model speaks it, fitted with tempo between 0.85x and 1.25x and mixed over the original track, which plays at about -18 dB. Quoted from the transcription, $0.005 per started minute of translation, and 15 characters of speech per second of source.
- Voice change and dub of a recording give one MP3. Of a clip, they give the clip with its voice track replaced, with burned subtitles when a dub sets `subtitles`, plus the new track as an MP3.
- Lipsync: a model tagged `lipsync` animates the portrait in `firstFrame` to the recording in `audioUrl`, or to `script` spoken first by `speechModel`. Quoted per second of speech at the tier, as an avatar, plus the script’s speech per character. Each item gives one video, as long as the speech, plus the spoken script as an MP3.
- Resync: one frame of the clip is re-animated to new speech by a model tagged `lipsync`. The head and face move with the speech and the hands can move too; the clothes and background come from that frame, and the clip’s own motion is not kept. The frame is the one at `frameSeconds`, else the sharpest of those with the most face-coloured area near the centre, picked with ffmpeg at no charge. Quoted as a lipsync of the speech. Each item gives one video at the model’s ratio closest to the clip, plus the spoken script as an MP3; its `params` gain `frameSeconds` and `frameUrl`, the frame that was animated.
- Dub with `resyncLips`: after each language is dubbed, a frame of the clip is re-animated to the new voice as in a resync, and the dubbed track and any subtitles go back on. The quote adds the lip-sync model per second of the clip to each language. With two or more people talking, the one face in the frame speaks every line.
- Voice, dub and music quotes are estimates. Each item is billed from the sum of its receipts (transcription, chat model and every speech call), up to the hold.
- Caption: the transcriber hears the clip with each word’s time, the words are cut into short lines, and the lines are burned into the clip in the `captions` look. The item gives the captioned clip and keeps what it heard as `transcript`. Quoted per minute of the clip from the transcriber’s rate. Send the edited `transcript.lines` back as `lines` to burn them again for nothing.
- Remix: a video model gets the clip and the picture as references and makes a clip as long as the source, at the ratio closest to it; the source’s sound goes back on. An edit model (swap without a picture) works on the clip itself and keeps its sound. Quoted from the tier’s rate for the seconds made plus the seconds read; an edit model for the seconds read.
- Face swap: a model tagged `faceswap` puts the face in `references` on the person in the clip. Quoted and returned like a remix.
- Some models refuse a picture or clip that may show a real person, or a known character or brand. The item fails with that reason and its credits are released in full.
- Clip tools: `trim`, `reframe`, `sound`, `speed`, `grade` and `join` run only ffmpeg on Looptake’s workers. They call no model, so the item is quoted and reserve nothing, even when the period is used up. Each gives one clip as H.264 and AAC in an MP4, or one MP3 for a sound extract. A team may start 20 clip tool runs in 5 minutes, on top of the studio window; the 21st is a 429 with `Retry-After`. A source longer than `seconds` fails the item.
- Trim cuts `start` to `end`. Reframe makes 1080x1920, 1080x1080, 1080x1350 or 1920x1080. Speed keeps the pitch of the sound. Grade puts one colour preset on the picture. Join fits every clip to the first one’s shape (at most 1920 by 1080) at 30 fps, plays them in order and mixes `audioUrl` under their sound at half volume, or at full volume when no clip has sound. With `onBeat`, the worker finds the track’s beats and ends each clip on one.
- Image tools: `cutout`, `relight` and `expand` send `sourceImageUrl` to each image model with a fixed instruction and give one picture each. They are quoted as one image at the model’s tier and settle at the receipt. Cutout gives a PNG with a transparent background: a model whose `params` has `background` is asked for one; any other model puts the subject on flat green, which is keyed out. A cutout with no clear pixels fails and its usage is released. Relight and cutout ask for the ratio closest to the picture’s; expand asks for `aspectRatio`.
- A field the kind does not use is a 400, such as "`bpm` is not used by this run’s `kind`." `voiceUrl` with `voice` or `voices` is a 400.

```bash
curl -X POST "https://looptake.com/api/v1/lab/runs" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "kind": "video",
  "prompt": "Phone footage at night: a raccoon behind a café counter wipes the steam wand and sighs at the camera.",
  "models": [
    "vendor/video-e",
    "vendor/video-c"
  ],
  "draft": true,
  "seconds": 4,
  "aspectRatio": "9:16"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "5d8f2c1a-7b3e-4c9d-8e1f-2a3b4c5d6e7f",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "kind": "video",
    "prompt": "Phone footage at night: a raccoon behind a café counter wipes the steam wand and sighs at the camera.",
    "draft": true,
    "purpose": "run",
    "sourceItemId": null,
    "status": "queued",
    "aspectRatio": "9:16",
    "seconds": 4,
    "params": {
      "tier": null,
      "seconds": 4,
      "aspectRatio": "9:16",
      "audio": null,
      "count": null,
      "seed": 2817,
      "references": [],
      "firstFrame": null,
      "lastFrame": null,
      "sourceVideoUrl": null
    },
    "items": [
      {
        "id": "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d",
        "model": "vendor/video-e",
        "tier": "480p",
        "status": "queued",
        "lane": "metered",
        "providerUsd": null,
        "seed": 2817,
        "params": {},
        "outputs": [],
        "transcript": null,
        "liked": false,
        "downloadedAt": null,
        "error": null,
        "createdAt": "2026-10-29T09:00:00Z",
        "startedAt": null,
        "finishedAt": null
      },
      {
        "id": "1b2c3d4e-5f6a-4b7c-9d8e-0f1a2b3c4d5e",
        "model": "vendor/video-c",
        "tier": "480p",
        "status": "queued",
        "lane": "metered",
        "providerUsd": null,
        "seed": 2817,
        "params": {},
        "outputs": [],
        "transcript": null,
        "liked": false,
        "downloadedAt": null,
        "error": null,
        "createdAt": "2026-10-29T09:00:00Z",
        "startedAt": null,
        "finishedAt": null
      }
    ],
    "createdAt": "2026-10-29T09:00:00Z"
  }
}
```

### GET /lab/runs

List a workspace’s runs, newest first, filtered. `operationId: get-lab-runs`

scope `generations:read` · → 200 · limit 600/300s · free · paginated

Each run with its items, their status, quote, bill, `params`, outputs and marks (`liked`, `downloadedAt`). An output is an `image`, a `video` or an `audio` file. Outputs are in Looptake’s own storage. The filters combine. `pagination.total` counts the runs that pass them, and `pagination.nextCursor` starts the next page (`null` on the last). Send it back as `cursor` to page without repeats while new runs start.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `cursor` | `string` | — | The `nextCursor` of the page before. With it, `page` is ignored. |
| `page` | `integer` | — | Page number, from 1, when there is no cursor. Default `1`. Min 1. |
| `limit` | `integer 1-100` | — | Runs per page. Default `25`. |
| `kind` | `string` | — | Run kinds, separated by commas: `lipsync,avatar`. |
| `model` | `string` | — | A catalog id. Runs with an item on that model. |
| `from` | `string` | — | Started at or after this instant. Format `date-time`. |
| `to` | `string` | — | Started before this instant. Must be after `from`. Format `date-time`. |
| `failed` | `boolean` | — | `false` hides runs whose every item failed; `true` lists only those. |
| `liked` | `boolean` | — | Runs with a liked item, or with none. |
| `downloaded` | `boolean` | — | Runs with a downloaded item, or with none. |
| `search` | `string` | — | Words in the prompt, any case, taken literally. At most 100 characters. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl "https://looptake.com/api/v1/lab/runs?limit=1&liked=true" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "5d8f2c1a-7b3e-4c9d-8e1f-2a3b4c5d6e7f",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "kind": "image",
      "prompt": "A raccoon in a tiny green apron behind a café counter, 35mm, sodium light.",
      "draft": false,
      "purpose": "run",
      "sourceItemId": null,
      "status": "succeeded",
      "aspectRatio": "1:1",
      "seconds": null,
      "params": {
        "tier": "medium",
        "seconds": null,
        "aspectRatio": "1:1",
        "audio": null,
        "count": 1,
        "seed": 2817,
        "references": [],
        "firstFrame": null,
        "lastFrame": null,
        "sourceVideoUrl": null
      },
      "items": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d",
          "model": "vendor/image-d",
          "tier": "medium",
          "status": "succeeded",
          "lane": "metered",
          "providerUsd": 0.0126,
          "seed": null,
          "params": {},
          "outputs": [
            {
              "url": "https://cdn.looptake.com/media/0a1b2c3d.png",
              "kind": "image",
              "width": 1024,
              "height": 1024
            }
          ],
          "transcript": null,
          "liked": true,
          "downloadedAt": "2026-10-29T09:02:10Z",
          "error": null,
          "createdAt": "2026-10-29T09:00:00Z",
          "startedAt": "2026-10-29T09:00:02Z",
          "finishedAt": "2026-10-29T09:00:21Z"
        }
      ],
      "createdAt": "2026-10-29T09:00:00Z"
    }
  ],
  "pagination": {
    "page": 1,
    "limit": 1,
    "total": 12,
    "pages": 12,
    "nextCursor": "1761728400000000.5d8f2c1a7b3e4c9d8e1f2a3b4c5d6e7f"
  }
}
```

### GET /lab/runs/{id}

Read one run and its items. `operationId: get-lab-run`

scope `generations:read` · → 200 · limit 600/300s · free

Items move `queued`, `running`, then `succeeded` or `failed`. A succeeded item carries `outputs` and its `lane`; its usage settles at its quote, or at the provider’s receipt when that is higher. A failed one carries `error` and its usage is released in full. The run’s `params` also carries the speech, dub, music, lip-sync, caption, remix and face swap fields that were sent.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The run id from POST /lab/runs. Format `id`. |

- Each item’s `params` holds what is particular to it: `{"voice": "george"}` or `{"clone": true}` for speech and voice, `{"language": "es-ES"}` with `voice` or `clone` for a dub, and `{}` for the other kinds.
- An audio output is `{url, kind: "audio", seconds}`, an MP3. A voice change or dub of a clip has two outputs: the video, then its new track as audio.
- A succeeded caption item carries `transcript`: `{language?, lines: [{start, end, text, words?}]}`, times in seconds. It is `null` on every other item.

```bash
curl "https://looptake.com/api/v1/lab/runs/5d8f2c1a-7b3e-4c9d-8e1f-2a3b4c5d6e7f" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "5d8f2c1a-7b3e-4c9d-8e1f-2a3b4c5d6e7f",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "kind": "video",
    "prompt": "Phone footage at night: a raccoon behind a café counter wipes the steam wand and sighs at the camera.",
    "draft": true,
    "purpose": "run",
    "sourceItemId": null,
    "status": "succeeded",
    "aspectRatio": "9:16",
    "seconds": 4,
    "params": {
      "tier": null,
      "seconds": 4,
      "aspectRatio": "9:16",
      "audio": null,
      "count": null,
      "seed": 2817,
      "references": [],
      "firstFrame": null,
      "lastFrame": null,
      "sourceVideoUrl": null
    },
    "items": [
      {
        "id": "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d",
        "model": "vendor/video-e",
        "tier": "480p",
        "status": "succeeded",
        "lane": "metered",
        "providerUsd": 0.4112,
        "seed": 2817,
        "params": {},
        "outputs": [
          {
            "url": "https://cdn.looptake.com/media/0a1b2c3d.mp4",
            "kind": "video",
            "width": 480,
            "height": 864,
            "seconds": 4
          }
        ],
        "transcript": null,
        "liked": false,
        "downloadedAt": null,
        "error": null,
        "createdAt": "2026-10-29T09:00:00Z",
        "startedAt": "2026-10-29T09:00:02Z",
        "finishedAt": "2026-10-29T09:01:40Z"
      }
    ],
    "createdAt": "2026-10-29T09:00:00Z"
  }
}
```

### POST /lab/items/{id}/finish

Finish a draft at the final tier, or upscale it. `operationId: post-lab-item-finish`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per job, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

Starts a new run with one item: the same model, prompt, seed and references at the model’s highest tier (or `tier`), or, with `upscale: true`, the item’s clip sent to the upscale model. The finish is held and billed like any run; the draft is not charged again.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | A succeeded item id from a run. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `tier` | `string` | — | The tier to finish at. Default: the model’s highest. |
| `upscale` | `boolean` | — | Send the clip to the upscale model instead. Default `false`. |

- 409 when the item has not succeeded, or already ran at the tier asked for.
- 409 for speech, voice, music, dub, lipsync and resync items: only image and video takes can be finished.

```bash
curl -X POST "https://looptake.com/api/v1/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d/finish" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{}'
```

```json
{
  "success": true,
  "data": {
    "id": "6e9a3d2b-8c4f-4d0e-9f2a-3b4c5d6e7f80",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "kind": "video",
    "prompt": "Phone footage at night: a raccoon behind a café counter wipes the steam wand and sighs at the camera.",
    "draft": false,
    "purpose": "finish",
    "sourceItemId": "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d",
    "status": "queued",
    "aspectRatio": "9:16",
    "seconds": 4,
    "params": {
      "tier": "720p",
      "seconds": 4,
      "aspectRatio": "9:16",
      "audio": null,
      "count": null,
      "seed": 2817,
      "references": [],
      "firstFrame": null,
      "lastFrame": null,
      "sourceVideoUrl": null
    },
    "items": [
      {
        "id": "2c3d4e5f-6a7b-4c8d-8e9f-1a2b3c4d5e6f",
        "model": "vendor/video-e",
        "tier": "720p",
        "status": "queued",
        "lane": "metered",
        "providerUsd": null,
        "seed": 2817,
        "params": {},
        "outputs": [],
        "transcript": null,
        "liked": false,
        "downloadedAt": null,
        "error": null,
        "createdAt": "2026-10-29T09:05:00Z",
        "startedAt": null,
        "finishedAt": null
      }
    ],
    "createdAt": "2026-10-29T09:05:00Z"
  }
}
```

### PATCH /lab/items/{id}

Like a take, take the like back, or record a download. `operationId: patch-lab-item`

scope `generations:write` · → 200 · limit 600/300s · free

Marks one succeeded item. `liked` sets or clears the mark, and the item’s copies in the asset library take the same mark. `downloaded: true` stamps `downloadedAt` with the time of the request. `GET /lab/runs` filters on both. The answer is the item, with its `runId`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | A succeeded item id from a run. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `liked` | `boolean` | — | Like the take, or take the like back. |
| `downloaded` | `boolean` | — | Only `true`: records a download now. |

- Send `liked`, `downloaded` or both. An empty body, or `downloaded: false`, is `400 invalid_input`.
- 409 when the item has not succeeded: a queued, running or failed take has no file to like or download.

```bash
curl -X PATCH "https://looptake.com/api/v1/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "liked": true
}'
```

```json
{
  "success": true,
  "data": {
    "id": "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d",
    "runId": "5d8f2c1a-7b3e-4c9d-8e1f-2a3b4c5d6e7f",
    "model": "vendor/video-e",
    "tier": "480p",
    "status": "succeeded",
    "lane": "metered",
    "providerUsd": 0.4112,
    "seed": 2817,
    "params": {},
    "outputs": [
      {
        "url": "https://cdn.looptake.com/media/0a1b2c3d.mp4",
        "kind": "video",
        "width": 480,
        "height": 864,
        "seconds": 4
      }
    ],
    "transcript": null,
    "liked": true,
    "downloadedAt": null,
    "error": null,
    "createdAt": "2026-10-29T09:00:00Z",
    "startedAt": "2026-10-29T09:00:02Z",
    "finishedAt": "2026-10-29T09:01:40Z"
  }
}
```

### GET /lab/items/{id}/share

Read a take’s public link. `operationId: get-lab-item-share`

scope `generations:read` · → 200 · limit 600/300s · free

The take’s share link, or `null` when it is not shared. `url` opens a page with the media, the title, the model and, when `showPrompt` is true, the prompt. `embedUrl` is a player for an iframe. Both carry Open Graph and oEmbed tags, so a post that holds the link shows a player.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | An item id from a run. Format `id`. |

```bash
curl "https://looptake.com/api/v1/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d/share" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "6f1d2e3c-4b5a-4c6d-8e7f-9a0b1c2d3e4f",
    "url": "https://looptake.com/s/Xq3t9LkA0bPz7wRm2YcV1g",
    "embedUrl": "https://looptake.com/embed/Xq3t9LkA0bPz7wRm2YcV1g",
    "title": "Fox in the snow",
    "showPrompt": true,
    "createdAt": "2026-10-30T09:12:00Z"
  }
}
```

### POST /lab/items/{id}/share

Share a take by link, or change its link. `operationId: post-lab-item-share`

scope `generations:write` · → 200 · limit 600/300s · free

Makes a public link to one succeeded take, or changes the title and prompt setting of the link it has. The link stays the same. A new link is titled with the model’s name and hides the prompt. Anyone with the address sees the take’s outputs, its title and its model, and nothing else of the account.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | A succeeded item id from a run. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `title` | `string` | — | The title the page shows, 1 to 120 characters. Default: the model’s name, or the title the link has. |
| `showPrompt` | `boolean` | — | Whether the page shows the prompt. Default: false, or the setting the link has. |

- 409 when the item has not succeeded.
- Revoke and share again for a new address.

```bash
curl -X POST "https://looptake.com/api/v1/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d/share" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "title": "Fox in the snow",
  "showPrompt": true
}'
```

```json
{
  "success": true,
  "data": {
    "id": "6f1d2e3c-4b5a-4c6d-8e7f-9a0b1c2d3e4f",
    "url": "https://looptake.com/s/Xq3t9LkA0bPz7wRm2YcV1g",
    "embedUrl": "https://looptake.com/embed/Xq3t9LkA0bPz7wRm2YcV1g",
    "title": "Fox in the snow",
    "showPrompt": true,
    "createdAt": "2026-10-30T09:12:00Z"
  }
}
```

### DELETE /lab/items/{id}/share

Revoke a take’s public link. `operationId: delete-lab-item-share`

scope `generations:write` · → 200 · limit 600/300s · free

Deletes the link. The page and the player answer 404 at once, and the address never works again. `revoked` is false when the take had no link.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | An item id from a run. Format `id`. |

```bash
curl -X DELETE "https://looptake.com/api/v1/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d/share" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "revoked": true
  }
}
```

### POST /lab/advise

Rank the models that can make a shot. `operationId: post-lab-advise`

scope `generations:write` · → 200 · limit 10/300s · uses the plan per language-model call

The Model Advisor. Models that cannot meet the length, tier, reference count or sound are excluded first, each with the reason. The rest are ranked with a fit score from 0 to 100, a reason and the price; `budgetPick` is the cheapest that fits `budgetUsd`. When the ranking model does not answer, the ranking falls back to tags and price (`rankedBy: "tags"`) and bills nothing. Prices are quotes, as POST /models/quote gives them. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | yes | The shot, in your words. |
| `kind` | `enum` | — | What the shot needs. One of: `video`, `image`, `edit`, `upscale`, `avatar`. Default `video`. |
| `seconds` | `integer` | — | Length in seconds. Models that cannot make it are excluded. Min 1. |
| `tier` | `string` | — | A resolution or quality the shot needs. |
| `references` | `integer` | — | How many references the shot attaches. Min 0. |
| `audio` | `boolean` | — | Set true when the shot needs sound. |
| `budgetUsd` | `number` | — | The most one job should cost, in USD. Min 0. |

```bash
curl -X POST "https://looptake.com/api/v1/lab/advise" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "prompt": "Phone footage of a raccoon at a café counter, talking to camera.",
  "kind": "video",
  "seconds": 8,
  "references": 1,
  "audio": true,
  "budgetUsd": 1
}'
```

```json
{
  "success": true,
  "data": {
    "picks": [
      {
        "model": "vendor/video-e",
        "fit": 92,
        "reason": "The most natural faces and lip sync for a talking shot.",
        "usd": 2.218752
      },
      {
        "model": "vendor/video-f",
        "fit": 85,
        "reason": "Native dialogue and sound at a lower price.",
        "usd": 0.96
      }
    ],
    "budgetPick": {
      "model": "vendor/video-g",
      "fit": 70,
      "reason": "The lowest price for this job: $0.48.",
      "usd": 0.48
    },
    "excluded": [
      {
        "model": "vendor/video-a",
        "reason": "Makes 5 or 10 s, not 8 s."
      }
    ],
    "rankedBy": "model"
  }
}
```

### POST /lab/compose

Write the Director fields for an idea. `operationId: post-lab-compose`

scope `generations:write` · → 200 · limit 10/300s · uses the plan per language-model call

"Write it for me", and Revise. Expands a one-line idea into the Director fields (video: goal, cast, set, timecoded beats, look, camera, sound, continuity; image: shot, subject, place, light, surface, mood), renders them into the prompt with the look and camera moves after, and scores the idea on the Twist meter: 0 Expected, 1 Out of place, 2 Out of place, with attitude, 3 Out of place, with feeling. To revise a take, send the `prompt` it was made with and `notes` on what to change: the fields come back with every change made and the rest kept. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `idea` | `string` | — | The idea, in one line. Required unless `prompt` and `notes` revise a take. |
| `kind` | `enum` | — | Which Director form to write. One of: `video`, `image`. Default `video`. |
| `look` | `string` | — | The chosen look’s prompt text. Added after the fields. |
| `moves` | `string[]` | — | The chosen camera moves’ prompt texts. Added after the camera field. |
| `director` | `object` | — | Camera moves and Director controls by id, from GET /camera-moves: `{moves, genre, era, body, lens, aperture, light, grade, ramp, pacing}`. Their text goes after `look` and `moves`. At most three moves. |
| `cast` | `object[]` | — | Attached references, `{label, description}`, kept by label. |
| `seconds` | `integer` | — | The clip length the beats fit. Min 1. |
| `prompt` | `string` | — | With `notes`: the prompt of the take to do again, as `GET /lab/runs/{id}` gives it. |
| `notes` | `string` | — | With `prompt`: what to change in the take, in plain words, such as "Open on his face. The line sounds stiff." |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

- 503 when the writing model does not answer. Nothing is charged.

```bash
curl -X POST "https://looptake.com/api/v1/lab/compose" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "idea": "A raccoon runs the late shift at a café",
  "kind": "video",
  "seconds": 8
}'
```

```json
{
  "success": true,
  "data": {
    "fields": {
      "goal": "Make the viewer laugh, then feel for him.",
      "cast": [
        {
          "label": "",
          "role": "barista",
          "description": "A raccoon in a tiny green apron.",
          "voice": "Dry, tired."
        }
      ],
      "set": "A closing café at 1am, chairs on tables.",
      "beats": [
        {
          "at": "0-2s",
          "action": "He wipes the counter."
        },
        {
          "at": "2-8s",
          "action": "He looks at the camera and sighs."
        }
      ],
      "look": "",
      "camera": "Eye level, 28mm.",
      "sound": {
        "dialogue": "\"Last one, I promise.\" (quiet)",
        "sfx": "Cloth on steel.",
        "music": ""
      },
      "continuity": "He stays left of the till."
    },
    "prompt": "Goal: Make the viewer laugh, then feel for him.\nCast:\n- A, barista: A raccoon in a tiny green apron. Voice: Dry, tired.\nSet: A closing café at 1am, chairs on tables.\nBeats:\n- 0-2s: He wipes the counter.\n- 2-8s: He looks at the camera and sighs.\nCamera: Eye level, 28mm.\nSound:\n- Dialogue: \"Last one, I promise.\" (quiet).\n- SFX: Cloth on steel.\nContinuity: He stays left of the till.",
    "twist": {
      "level": 3,
      "label": "Out of place, with feeling",
      "why": "A raccoon at work, and a feeling the viewer did not expect.",
      "raise": "Make it his last shift before the café closes."
    }
  }
}
```

### POST /lab/brief

Plan a plain brief into Lab runs. `operationId: post-lab-brief`

scope `generations:write` · → 200 · limit 10/300s · uses the plan per language-model call

The Brief. Send the conversation; a planner reads the catalog, prices, recipes, Looks, the team’s references, its usage, recent runs, trends, the workspace’s posts with the most views, its connected accounts and its plans’ results, and answers with a short `reply` and proposed `actions`. It starts and posts nothing: run a `run` card with POST /lab/runs, load a `recipe` card in the Lab, send a `finish` card to POST /lab/items/{id}/finish, or run a `plan` card with POST /lab/chains. A `plan` card chains up to 8 steps, each priced, and may end with a post step; its `sources` cite the trends and posts it builds on. Each card carries `estimateUsd`, the price of running it. A card model that is not in the catalog, or cannot take the card’s settings, is dropped and the reply says so. `budgetUsd` is the budget the planner read in the conversation, and `totalUsd` the sum of the cards. The planner is counted at the model’s receipt; `402 usage_limit_reached` when the period is used up.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `messages` | `object[]` | yes | The conversation, oldest first: `{role, content}` with `role` `user` or `assistant`, each up to 4,000 characters. The last is the customer’s. Only the last 30 are read. |
| `workspaceId` | `string` | — | Which workspace’s looks, references and runs to read. Defaults to the key’s default workspace. Format `id`. |

- 400 when `messages` is empty, a turn is not `user` or `assistant`, a turn is blank or longer than 4,000 characters, or the last turn is not the customer’s.
- The planner calls at most 8 read-only tools per answer, and the JSON answer comes within about 50 seconds: when time runs short, the planner answers with what it has.
- Ask how a post or plan did and the planner reads the post’s views, likes, comments, shares and saves, compares them with the workspace’s median, and proposes the next variant as a new `plan` card.
- A story of several shots (a trailer, a cutscene, a montage) comes back as one `plan` card: a music step, a video step per shot, a join with `onBeat` and a film grade. Each concept is written with the team’s character, set and prop references, and a `run` card or a video step that names it carries their pictures in `references`, so the people and places stay the same from shot to shot.
- With `Accept: application/x-ndjson` the answer streams: 200 at once, then one JSON object per line: `{"type":"step","label":"Checking the price on Video E"}` as each tool call starts, `{"type":"ping"}` at least every 8 seconds, and last `{"type":"done", ...the answer...}` or `{"type":"error","message":"..."}`. A streamed plan may take up to 3 minutes.
- 503 when the planning model does not answer. Nothing is charged.

```bash
curl -X POST "https://looptake.com/api/v1/lab/brief" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "messages": [
    {
      "role": "user",
      "content": "3 TikTok ads for my orange water bottle, realistic, under $5 total"
    }
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "reply": "One concept on two models and a creator testimonial on three, $2.47 of your $5, all drafts. Run the ones you like, then finish the best at full quality.",
    "actions": [
      {
        "type": "run",
        "title": "The bottle at a desert bus stop",
        "kind": "video",
        "prompt": "Goal: Make the viewer want a cold drink.\nSet: A desert bus stop at noon, heat haze over the road.\nBeats:\n- 0-2s: An orange bottle sweats on a hot bench.\n- 2-5s: A hand lifts it and condensation drips on the dust.\nLook: Phone footage, harsh sun, real skin.",
        "models": [
          "vendor/video-c",
          "vendor/video-i"
        ],
        "draft": true,
        "seconds": 5,
        "aspectRatio": "9:16",
        "audio": true,
        "tier": null,
        "twist": 2,
        "references": [],
        "estimateUsd": 0.984
      },
      {
        "type": "recipe",
        "title": "Creator testimonial",
        "id": "creator-testimonial",
        "name": "Creator testimonial",
        "kind": "video",
        "slots": {
          "product": "an orange insulated water bottle"
        },
        "models": [
          "vendor/video-f",
          "vendor/video-e",
          "vendor/video-h"
        ],
        "draft": true,
        "estimateUsd": 1.488
      }
    ],
    "budgetUsd": 5,
    "totalUsd": 2.472,
    "toolCalls": [
      "list_recipes",
      "advise",
      "compose",
      "quote"
    ]
  }
}
```

### POST /lab/chains

Run a plan: up to 8 steps, each on the last one’s output. `operationId: post-lab-chains`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per step, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

Runs a `plan` card from POST /lab/brief, or steps you write. Each step is a `tool` (a Lab kind such as `video`, `caption` or `reframe`, or `post`), the earlier steps it takes its inputs from by number in `from`, and `settings`: the POST /lab/runs fields for that kind, with one model, and without the inputs `from` fills. Every step is checked and priced again before anything starts. The steps that take no input start now; each other step starts on our servers when its inputs succeed, holds 1.5 times its quote then, and is billed from the receipt. A failed step stops the plan: its hold comes back and the steps after it never start. A `post` step makes a scheduled post of its input video, or one that waits for approval when the workspace asks for approval. Poll GET /lab/chains/{id}.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `title` | `string` | yes | What the plan makes, in a few words. |
| `steps` | `object[]` | yes | In order: `{tool, from, settings}`. `from` names earlier steps by number; the first step is 1. A post step’s settings are `accounts` (connected account ids), `at` (an ISO 8601 instant in the future), `timezone`, `caption`, `hashtags` and `madeForKids`. |
| `sources` | `object[]` | — | What the plan builds on, as the Brief cited it: `{kind, id, label}` with `kind` `trend` or `post`. |
| `workspaceId` | `string` | — | Defaults to the key’s default workspace. Format `id`. |

- 400 names the step that is wrong: `Step 2: A join takes 2 to 10 earlier videos and at most one earlier track.` Edit, remix, face swap, voice change and avatar runs cannot be steps.
- 402 when the period cannot hold every step at once. 403 when a plan with a post step runs on a key without `posts:write`.
- A plan has at most one post step, and nothing can take a post as its input. A video that is ready after the post’s time posts when it is ready.
- Clip tools (trim, reframe, sound, speed, grade, join) cost nothing and count against the clip tools window.

```bash
curl -X POST "https://looptake.com/api/v1/lab/chains" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "title": "Bottle ad, captioned and posted",
  "steps": [
    {
      "tool": "video",
      "from": [],
      "settings": {
        "prompt": "An orange bottle sweats on a hot bench at a desert bus stop.",
        "models": [
          "vendor/video-e"
        ],
        "seconds": 5,
        "aspectRatio": "16:9",
        "draft": true
      }
    },
    {
      "tool": "caption",
      "from": [
        1
      ],
      "settings": {}
    },
    {
      "tool": "reframe",
      "from": [
        2
      ],
      "settings": {
        "aspectRatio": "9:16",
        "fit": "crop"
      }
    },
    {
      "tool": "post",
      "from": [
        3
      ],
      "settings": {
        "accounts": [
          "5b0e4f0a-2c1d-4e3f-9a8b-7c6d5e4f3a2b"
        ],
        "at": "2026-11-01T18:00:00Z",
        "caption": "Cold water at a hot bus stop.",
        "hashtags": [
          "#water",
          "#summer"
        ]
      }
    }
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "id": "3c9d2e1f-8a7b-4c6d-9e0f-1a2b3c4d5e6f",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "title": "Bottle ad, captioned and posted",
    "status": "running",
    "failedStep": null,
    "error": null,
    "estimateUsd": 0.4979,
    "sources": [],
    "steps": [
      {
        "number": 1,
        "tool": "video",
        "title": "Video on Video E, 5 s, 16:9",
        "from": [],
        "output": "video",
        "model": "vendor/video-e",
        "seconds": 5,
        "estimateUsd": 0.4934,
        "post": null,
        "status": "waiting",
        "runId": null,
        "itemId": null,
        "postId": null,
        "result": null,
        "error": null
      },
      {
        "number": 2,
        "tool": "caption",
        "title": "Captions",
        "from": [
          1
        ],
        "output": "video",
        "model": "vendor/transcribe-a",
        "seconds": 5,
        "estimateUsd": 0.0045,
        "post": null,
        "status": "waiting",
        "runId": null,
        "itemId": null,
        "postId": null,
        "result": null,
        "error": null
      },
      {
        "number": 3,
        "tool": "reframe",
        "title": "Reframe to 9:16, cropped",
        "from": [
          2
        ],
        "output": "video",
        "model": null,
        "seconds": 5,
        "estimateUsd": 0,
        "post": null,
        "status": "waiting",
        "runId": null,
        "itemId": null,
        "postId": null,
        "result": null,
        "error": null
      },
      {
        "number": 4,
        "tool": "post",
        "title": "Post to @bottles on TikTok",
        "from": [
          3
        ],
        "output": "post",
        "model": null,
        "seconds": null,
        "estimateUsd": 0,
        "post": {
          "accounts": [
            {
              "id": "5b0e4f0a-2c1d-4e3f-9a8b-7c6d5e4f3a2b",
              "platform": "vicevox",
              "handle": "@bottles"
            }
          ],
          "at": "2026-11-01T18:00:00Z",
          "timezone": "UTC",
          "caption": "Cold water at a hot bus stop.",
          "hashtags": [
            "#water",
            "#summer"
          ],
          "approval": false
        },
        "status": "waiting",
        "runId": null,
        "itemId": null,
        "postId": null,
        "result": null,
        "error": null
      }
    ],
    "postId": null,
    "maxSteps": 8,
    "createdAt": "2026-10-30T09:00:00Z",
    "updatedAt": "2026-10-30T09:00:00Z",
    "finishedAt": null
  }
}
```

### GET /lab/chains/{id}

Read one plan and where each step is. `operationId: get-lab-chain`

scope `generations:read` · → 200 · limit 600/300s · free

Steps move `waiting`, `running`, then `succeeded`, `failed` or `skipped`. A running step names its `runId` and `itemId`, so GET /lab/runs/{id} shows its take; a succeeded one carries `result`, the output the next step took. A failed plan names `failedStep` and why in `error`; the steps after it are `skipped`. A succeeded post step names its `postId`, also on the plan.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The plan id from POST /lab/chains. Format `id`. |

- A plan still running after a day stops: the step still going fails it.

```bash
curl "https://looptake.com/api/v1/lab/chains/3c9d2e1f-8a7b-4c6d-9e0f-1a2b3c4d5e6f" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "3c9d2e1f-8a7b-4c6d-9e0f-1a2b3c4d5e6f",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "title": "Bottle ad, captioned",
    "status": "failed",
    "failedStep": 2,
    "error": "Step 2 failed: the transcriber did not answer.",
    "estimateUsd": 0.4979,
    "sources": [
      {
        "kind": "trend",
        "id": "7e1f0a2b-3c4d-4e5f-8a9b-0c1d2e3f4a5b",
        "label": "Trend on TikTok: Slowed piano loop, 92 bpm"
      }
    ],
    "steps": [
      {
        "number": 1,
        "tool": "video",
        "title": "Video on Video E, 5 s, 16:9",
        "from": [],
        "output": "video",
        "model": "vendor/video-e",
        "seconds": 5,
        "estimateUsd": 0.4934,
        "post": null,
        "status": "succeeded",
        "runId": "5d8f2c1a-7b3e-4c9d-8e1f-2a3b4c5d6e7f",
        "itemId": "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d",
        "postId": null,
        "result": {
          "url": "https://cdn.looptake.com/media/0a1b2c3d.mp4",
          "kind": "video",
          "seconds": 5
        },
        "error": null
      },
      {
        "number": 2,
        "tool": "caption",
        "title": "Captions",
        "from": [
          1
        ],
        "output": "video",
        "model": "vendor/transcribe-a",
        "seconds": 5,
        "estimateUsd": 0.0045,
        "post": null,
        "status": "failed",
        "runId": "6e9a3d2b-8c4f-4d0e-9f2a-3b4c5d6e7f8a",
        "itemId": "1b2c3d4e-5f6a-4b7c-9d8e-0f1a2b3c4d5e",
        "postId": null,
        "result": null,
        "error": "the transcriber did not answer."
      },
      {
        "number": 3,
        "tool": "reframe",
        "title": "Reframe to 9:16, cropped",
        "from": [
          2
        ],
        "output": "video",
        "model": null,
        "seconds": 5,
        "estimateUsd": 0,
        "post": null,
        "status": "skipped",
        "runId": null,
        "itemId": null,
        "postId": null,
        "result": null,
        "error": null
      }
    ],
    "postId": null,
    "maxSteps": 8,
    "createdAt": "2026-10-30T09:00:00Z",
    "updatedAt": "2026-10-30T09:02:10Z",
    "finishedAt": "2026-10-30T09:02:10Z"
  }
}
```

## Looks

Saved styles added to every prompt.

### GET /looks

List the workspace’s saved looks. `operationId: get-looks`

scope `assets:read` · → 200 · limit 600/300s · free

Looks saved in this workspace, newest first, in the shape of the built-in ones: name, summary, prompt and palette.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl "https://looptake.com/api/v1/looks" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "7f0b4e3c-9d5a-4e1f-8a3b-4c5d6e7f8091",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "name": "Sodium night",
      "summary": "Orange street light on wet asphalt.",
      "prompt": "Shot on an old phone at night. Heavy noise in the shadows. Orange cast from sodium lamps.",
      "palette": [
        "#ff8a00",
        "#1a1a2e",
        "#333333"
      ],
      "createdAt": "2026-10-29T09:00:00Z"
    }
  ]
}
```

### POST /looks

Save a look. `operationId: post-looks`

scope `assets:write` · → 201 · limit 600/300s · free

A look is prompt text the Lab adds to every prompt it is used with, plus a palette to show it by.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `name` | `string` | yes | What the look is called. |
| `summary` | `string` | — | One line to recognise it by. |
| `prompt` | `string` | yes | The text added to each prompt. |
| `palette` | `string[]` | — | Hex colours such as `#1a1a2e`. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/looks" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "name": "Sodium night",
  "summary": "Orange street light on wet asphalt.",
  "prompt": "Shot on an old phone at night. Heavy noise in the shadows. Orange cast from sodium lamps.",
  "palette": [
    "#ff8a00",
    "#1a1a2e",
    "#333333"
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "id": "7f0b4e3c-9d5a-4e1f-8a3b-4c5d6e7f8091",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "name": "Sodium night",
    "summary": "Orange street light on wet asphalt.",
    "prompt": "Shot on an old phone at night. Heavy noise in the shadows. Orange cast from sodium lamps.",
    "palette": [
      "#ff8a00",
      "#1a1a2e",
      "#333333"
    ],
    "createdAt": "2026-10-29T09:00:00Z"
  }
}
```

### DELETE /looks/{id}

Delete a saved look. `operationId: delete-look`

scope `assets:write` · → 200 · limit 600/300s · free

Runs already made with the look keep their prompt text.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The look id. Format `id`. |

```bash
curl -X DELETE "https://looptake.com/api/v1/looks/7f0b4e3c-9d5a-4e1f-8a3b-4c5d6e7f8091" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "7f0b4e3c-9d5a-4e1f-8a3b-4c5d6e7f8091",
    "deleted": true
  }
}
```

### POST /looks/from-image

Make a look from a reference image. `operationId: post-looks-from-image`

scope `assets:write` · → 201 · limit 10/300s · uses the plan per language-model call

A vision model reads the image and writes its style: camera, lens, film stock, grade, light and a hex palette. The look is saved and returned. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `imageUrl` | `string` | yes | A public image URL. Format `uri`. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

- 503 when the reading model does not answer. Nothing is saved.

```bash
curl -X POST "https://looptake.com/api/v1/looks/from-image" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "imageUrl": "https://cdn.example.com/night.jpg"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "8a1c5f4d-0e6b-4f2a-9b4c-5d6e7f809102",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "name": "Sodium night",
    "summary": "Orange street light on wet asphalt.",
    "prompt": "Shot on an old phone. Wide. Noisy shadows. Orange cast. Sodium lamps.",
    "palette": [
      "#ff8a00",
      "#1a1a2e",
      "#333333"
    ],
    "createdAt": "2026-10-29T09:00:00Z"
  }
}
```

## Elements

Characters, locations, props, products, outfits, voices and styles that any prompt calls with @handle: versions, model sheets, voices, the cast builder and the starter cast.

### GET /elements

List the workspace’s elements. `operationId: get-elements`

scope `assets:read` · → 200 · limit 600/300s · free

Characters, locations, props, products, outfits, voices and styles, newest first, each at its current version. A prompt calls one with `@handle`.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |
| `kind` | `enum` | — | Only this kind. One of: `character`, `location`, `prop`, `product`, `outfit`, `voice`, `style`. |
| `q` | `string` | — | Matches handle, name, description and tags. |

```bash
curl "https://looptake.com/api/v1/elements?kind=character" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "kind": "character",
      "handle": "mina",
      "mention": "@mina",
      "version": 2,
      "currentVersion": 2,
      "origin": "builder",
      "subject": "synthetic",
      "consentStatus": "not_required",
      "consentPermitsRender": true,
      "name": "Mina",
      "description": "A woman in her thirties in a yellow raincoat, short black bob, silver hoop earrings. Style: photoreal studio photography.",
      "persona": "Dry, quick and kind. Talks to camera like a friend.",
      "tags": [
        "photoreal",
        "presenter"
      ],
      "images": [
        {
          "url": "https://cdn.looptake.com/media/mina-sheet.png",
          "view": "sheet"
        }
      ],
      "voice": {
        "source": "stock",
        "model": "vendor/speech-b",
        "voice": "Sulafat"
      },
      "palette": [],
      "cover": "https://cdn.looptake.com/media/mina-sheet.png",
      "note": "Added a sheet image.",
      "createdAt": "2026-12-13T09:00:00Z",
      "updatedAt": "2026-12-13T09:05:00Z"
    }
  ]
}
```

### POST /elements

Save an element. `operationId: post-elements`

scope `assets:write` · → 201 · limit 600/300s · free

Version 1 of a new element. A character or a voice can be a real person’s likeness: send `subject: "synthetic"` for an invented one, or attest with `consent` as for an influencer. The handle defaults to one made from the name.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `kind` | `enum` | yes | What it is. One of: `character`, `location`, `prop`, `product`, `outfit`, `voice`, `style`. |
| `name` | `string` | yes | The name a prompt writes in place of the mention. |
| `handle` | `string` | — | How a prompt calls it, without the `@`: a letter, then letters, digits or `_`. Unique in the workspace. |
| `description` | `string` | — | The text a prompt receives where the element is mentioned. |
| `persona` | `string` | — | How a character talks and behaves, and its running jokes. Script writers read it. |
| `tags` | `string[]` | — | Words to find it by. |
| `images` | `object[]` | — | `{url, view, label?}`. `view` is sheet, front, three_quarter, side, back, face, expression, wide, detail, photo or mood. |
| `voice` | `object` | — | `{model, voice}` for a stock voice of a speech model, or `{sampleUrl, model?}` for a recording a cloning model speaks in. |
| `palette` | `string[]` | — | Hex colours, for a style. |
| `subject` | `enum` | — | For a character or a voice. Unstated is `real_person`. One of: `synthetic`, `real_person`. |
| `consent` | `object` | — | For a real person: `{subjectName, statement, artefact}`, as `POST /influencers` takes it. |
| `note` | `string` | — | What this version is. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

- 409 when the workspace has the handle already.

```bash
curl -X POST "https://looptake.com/api/v1/elements" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "kind": "location",
  "name": "The kitchen",
  "handle": "kitchen",
  "description": "A small tiled kitchen at night, one warm pendant lamp, a red kettle on the stove."
}'
```

```json
{
  "success": true,
  "data": {
    "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f602",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "kind": "location",
    "handle": "kitchen",
    "mention": "@kitchen",
    "version": 1,
    "currentVersion": 1,
    "origin": "manual",
    "subject": "synthetic",
    "consentStatus": "not_required",
    "consentPermitsRender": true,
    "name": "The kitchen",
    "description": "A small tiled kitchen at night, one warm pendant lamp, a red kettle on the stove.",
    "persona": "",
    "tags": [],
    "images": [],
    "voice": null,
    "palette": [],
    "cover": null,
    "note": "",
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:00Z"
  }
}
```

### GET /elements/builder

List the cast builder’s menus. `operationId: get-elements-builder`

scope `assets:read` · → 200 · limit 600/300s · free

Species, look, archetype, age, era, style, wardrobe and distinctive features, each with its choices. `POST /elements/from-builder` takes their ids.

```bash
curl "https://looptake.com/api/v1/elements/builder" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "menus": [
      {
        "id": "style",
        "label": "Style",
        "most": 1,
        "choices": [
          {
            "id": "photoreal",
            "label": "Photoreal"
          },
          {
            "id": "anime",
            "label": "Anime"
          },
          {
            "id": "chibi",
            "label": "Chibi"
          }
        ]
      }
    ]
  }
}
```

### GET /elements/starters

List the starter cast. `operationId: get-elements-starters`

scope `assets:read` · → 200 · limit 600/300s · free

Looptake’s own original characters, with model sheets, views, personas and voices. Copy one into a workspace to use it.

```bash
curl "https://looptake.com/api/v1/elements/starters" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "handle": "loopy",
      "kind": "character",
      "style": "cartoon",
      "name": "Loopy",
      "description": "Loopy, a 30 cm tall glossy black jelly blob…",
      "persona": "Looptake’s mascot and a tiny film director…",
      "tags": [
        "mascot",
        "cartoon",
        "starter"
      ],
      "images": [
        {
          "url": "https://cdn.looptake.com/media/showcase/v3/cast/loopy-sheet.jpg",
          "view": "sheet"
        }
      ],
      "voice": {
        "source": "stock",
        "model": "vendor/speech-b",
        "voice": "Puck"
      },
      "palette": [],
      "cover": "https://cdn.looptake.com/media/showcase/v3/cast/loopy-front.jpg"
    }
  ]
}
```

### POST /elements/starters/{id}

Copy a starter into the workspace. `operationId: post-elements-starter`

scope `assets:write` · → 201 · limit 600/300s · free

A new element with the starter’s content. Its handle is the starter’s, numbered if the workspace has it.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The starter’s handle. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `handle` | `string` | — | A handle of your own. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/elements/starters/loopy" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{}'
```

```json
{
  "success": true,
  "data": {
    "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f603",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "kind": "character",
    "handle": "loopy",
    "mention": "@loopy",
    "version": 1,
    "currentVersion": 1,
    "origin": "starter",
    "subject": "synthetic",
    "consentStatus": "not_required",
    "consentPermitsRender": true,
    "name": "Loopy",
    "description": "Loopy, a 30 cm tall glossy black jelly blob…",
    "persona": "Looptake’s mascot and a tiny film director…",
    "tags": [
      "mascot",
      "cartoon",
      "starter"
    ],
    "images": [
      {
        "url": "https://cdn.looptake.com/media/showcase/v3/cast/loopy-sheet.jpg",
        "view": "sheet"
      }
    ],
    "voice": {
      "source": "stock",
      "model": "vendor/speech-b",
      "voice": "Puck"
    },
    "palette": [],
    "cover": "https://cdn.looptake.com/media/showcase/v3/cast/loopy-sheet.jpg",
    "note": "Copied from the starter cast.",
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:00Z"
  }
}
```

### POST /elements/resolve

Resolve a prompt’s mentions without running it. `operationId: post-elements-resolve`

scope `assets:read` · → 200 · limit 600/300s · free

What `POST /lab/runs` does to a prompt: each `@handle` becomes the element’s name, a block describes each element, and the most useful views are attached as references, as many as every model takes (front and three-quarter first for video, the sheet first for images). `\@` writes a literal `@`. Image and video runs resolve mentions; other runs use their text as written.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | yes | The prompt, with mentions. |
| `models` | `string[]` | — | The run’s models: the smallest reference limit applies. |
| `kind` | `enum` | — | Without `models`: the default model of this kind. One of: `image`, `video`. Default `video`. |
| `references` | `string[]` | — | Pictures you attach already. They come first and count against the limit. |
| `pins` | `object` | — | Handle to version, such as `{"mina": 2}`: use that version, not the current one. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

- A handle with no element stays as written and is listed in `unknown`.
- 409 when a mentioned element is a real person’s likeness whose consent was withdrawn.

```bash
curl -X POST "https://looptake.com/api/v1/elements/resolve" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "prompt": "@mina in @kitchen holding a mug",
  "models": [
    "vendor/video-e"
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "prompt": "Mina in The kitchen holding a mug\n\nElements:\n- Mina (character, reference image 1): A woman in her thirties in a yellow raincoat…\n- The kitchen (location): A small tiled kitchen at night…",
    "references": [
      "https://cdn.looptake.com/media/mina-sheet.png"
    ],
    "elements": [
      {
        "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
        "handle": "mina",
        "name": "Mina",
        "kind": "character",
        "version": 2,
        "references": [
          {
            "index": 1,
            "view": "sheet",
            "url": "https://cdn.looptake.com/media/mina-sheet.png"
          }
        ],
        "leftOut": 0
      },
      {
        "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f602",
        "handle": "kitchen",
        "name": "The kitchen",
        "kind": "location",
        "version": 1,
        "references": [],
        "leftOut": 0
      }
    ],
    "unknown": [],
    "maxReferences": 4
  }
}
```

### GET /elements/{id}

Read one element. `operationId: get-element`

scope `assets:read` · → 200 · limit 600/300s · free

The element at its current version. A real person’s likeness also carries `consentRecords`, newest first.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "kind": "character",
    "handle": "mina",
    "mention": "@mina",
    "version": 2,
    "currentVersion": 2,
    "origin": "builder",
    "subject": "synthetic",
    "consentStatus": "not_required",
    "consentPermitsRender": true,
    "name": "Mina",
    "description": "A woman in her thirties in a yellow raincoat, short black bob, silver hoop earrings. Style: photoreal studio photography.",
    "persona": "Dry, quick and kind. Talks to camera like a friend.",
    "tags": [
      "photoreal",
      "presenter"
    ],
    "images": [
      {
        "url": "https://cdn.looptake.com/media/mina-sheet.png",
        "view": "sheet"
      }
    ],
    "voice": {
      "source": "stock",
      "model": "vendor/speech-b",
      "voice": "Sulafat"
    },
    "palette": [],
    "cover": "https://cdn.looptake.com/media/mina-sheet.png",
    "note": "Added a sheet image.",
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:05:00Z"
  }
}
```

### PATCH /elements/{id}

Edit an element. `operationId: patch-element`

scope `assets:write` · → 200 · limit 600/300s · free

A change of content writes the next version; earlier versions stay, and a production that pinned one keeps it. Send only the fields that change. `restoreVersion` makes an old version’s content the newest. A handle change renames without a version.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `handle` | `string` | — | A new handle. |
| `name` | `string` | — | The name. |
| `description` | `string` | — | The text a prompt receives. |
| `persona` | `string` | — | How it talks and behaves. |
| `tags` | `string[]` | — | All tags. |
| `images` | `object[]` | — | All images, as `POST /elements` takes them. |
| `voice` | `object` | — | The voice; `null` removes it. |
| `palette` | `string[]` | — | Hex colours, for a style. |
| `restoreVersion` | `integer` | — | Copy this version’s content into a new version. Not with content fields. Min 1. |
| `note` | `string` | — | What changed. |
| `basedOn` | `integer` | — | The version you edited. A newer current version is a 409. Min 1. |

```bash
curl -X PATCH "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "persona": "Dry, quick and kind. Talks to camera like a friend.",
  "basedOn": 1
}'
```

```json
{
  "success": true,
  "data": {
    "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "kind": "character",
    "handle": "mina",
    "mention": "@mina",
    "version": 2,
    "currentVersion": 2,
    "origin": "builder",
    "subject": "synthetic",
    "consentStatus": "not_required",
    "consentPermitsRender": true,
    "name": "Mina",
    "description": "A woman in her thirties in a yellow raincoat, short black bob, silver hoop earrings. Style: photoreal studio photography.",
    "persona": "Dry, quick and kind. Talks to camera like a friend.",
    "tags": [
      "photoreal",
      "presenter"
    ],
    "images": [
      {
        "url": "https://cdn.looptake.com/media/mina-sheet.png",
        "view": "sheet"
      }
    ],
    "voice": {
      "source": "stock",
      "model": "vendor/speech-b",
      "voice": "Sulafat"
    },
    "palette": [],
    "cover": "https://cdn.looptake.com/media/mina-sheet.png",
    "note": "Added a sheet image.",
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:05:00Z"
  }
}
```

### DELETE /elements/{id}

Delete an element. `operationId: delete-element`

scope `assets:write` · → 200 · limit 600/300s · free

The element and every version. Takes already made keep their outputs; prompts that mention it leave the handle as written.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |

```bash
curl -X DELETE "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
    "deleted": true
  }
}
```

### GET /elements/{id}/versions

List an element’s versions. `operationId: get-element-versions`

scope `assets:read` · → 200 · limit 600/300s · free

Every version, newest first. Versions are never changed.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/versions" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "version": 1,
      "name": "Mina",
      "description": "A woman in her thirties in a yellow raincoat…",
      "persona": "",
      "tags": [
        "photoreal"
      ],
      "images": [],
      "voice": null,
      "palette": [],
      "cover": null,
      "note": "",
      "createdAt": "2026-12-13T09:00:00Z"
    }
  ]
}
```

### GET /elements/{id}/versions/{version}

Read one version of an element. `operationId: get-element-version`

scope `assets:read` · → 200 · limit 600/300s · free

What a production pinned to this version renders with.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |
| `version` | `integer` | yes | The version number. Min 1. |

```bash
curl "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/versions/1" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "version": 1,
    "name": "Mina",
    "description": "A woman in her thirties in a yellow raincoat…",
    "persona": "",
    "tags": [
      "photoreal"
    ],
    "images": [],
    "voice": null,
    "palette": [],
    "cover": null,
    "note": "",
    "createdAt": "2026-12-13T09:00:00Z"
  }
}
```

### POST /elements/{id}/images

Add a picture to an element. `operationId: post-element-images`

scope `assets:write` · → 200 · limit 600/300s · free

A URL, or a succeeded Lab take by `itemId` (a sheet you just rendered), added first as the next version.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `url` | `string` | — | A picture URL. Or `itemId`. Format `uri`. |
| `itemId` | `string` | — | A succeeded Lab item: its first picture. Format `id`. |
| `view` | `enum` | — | What it shows. One of: `sheet`, `front`, `three_quarter`, `side`, `back`, `face`, `expression`, `wide`, `detail`, `photo`, `mood`. Default `sheet`. |
| `label` | `string` | — | What it shows when the view does not say. |
| `replace` | `boolean` | — | Remove the other images of this view. Default `false`. |

- 409 when the take has not succeeded.

```bash
curl -X POST "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/images" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "itemId": "ce5a9d8b-4c0f-4d6e-9f80-910213243546",
  "view": "sheet",
  "replace": true
}'
```

```json
{
  "success": true,
  "data": {
    "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "kind": "character",
    "handle": "mina",
    "mention": "@mina",
    "version": 2,
    "currentVersion": 2,
    "origin": "builder",
    "subject": "synthetic",
    "consentStatus": "not_required",
    "consentPermitsRender": true,
    "name": "Mina",
    "description": "A woman in her thirties in a yellow raincoat, short black bob, silver hoop earrings. Style: photoreal studio photography.",
    "persona": "Dry, quick and kind. Talks to camera like a friend.",
    "tags": [
      "photoreal",
      "presenter"
    ],
    "images": [
      {
        "url": "https://cdn.looptake.com/media/mina-sheet.png",
        "view": "sheet"
      }
    ],
    "voice": {
      "source": "stock",
      "model": "vendor/speech-b",
      "voice": "Sulafat"
    },
    "palette": [],
    "cover": "https://cdn.looptake.com/media/mina-sheet.png",
    "note": "Added a sheet image.",
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:05:00Z"
  }
}
```

### POST /elements/{id}/consent

Record a consent decision for a real person’s element. `operationId: post-element-consent`

scope `assets:write` · → 200 · limit 600/300s · free

Attest, withdraw or refuse, as for an influencer. A withdrawal stops every new run that mentions the element; takes already made are kept.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `action` | `enum` | yes | The decision. One of: `attest`, `withdraw`, `refuse`. |
| `statement` | `string` | yes | What is attested, withdrawn or refused. |
| `subjectName` | `string` | — | The person. |
| `artefact` | `object` | — | Required to attest: an upload from `POST /influencers/consent-artefacts`. |

- 409 for an element that is not a real person’s likeness.

```bash
curl -X POST "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/consent" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "action": "withdraw",
  "statement": "The subject asked us to stop."
}'
```

```json
{
  "success": true,
  "data": {
    "elementId": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
    "consentStatus": "withdrawn",
    "consentPermitsRender": false,
    "record": {
      "id": "f1e2d3c4-b5a6-4978-8a9b-0c1d2e3f4a5b",
      "action": "withdraw",
      "subject": "real_person",
      "subjectName": null,
      "statement": "The subject asked us to stop.",
      "artefact": null,
      "attestedBy": {
        "type": "api_key",
        "id": null,
        "label": "lt_live_abc"
      },
      "recordedAt": "2026-12-13T09:00:00Z"
    }
  }
}
```

### POST /elements/from-prompt

Design an element from a sentence. `operationId: post-elements-from-prompt`

scope `generations:write` · → 201 · limit 10/300s · uses the plan per language-model call

A model writes an original element (name, description, persona, tags) and it is saved. Render its sheet next with `POST /elements/{id}/sheet`. Billed from the model’s receipt.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `prompt` | `string` | yes | The idea. |
| `kind` | `enum` | — | The kind. Default: the model picks. One of: `character`, `location`, `prop`, `product`, `outfit`, `style`. |
| `handle` | `string` | — | A handle of your own. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/elements/from-prompt" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "prompt": "a grumpy lighthouse keeper cat",
  "kind": "character"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f604",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "kind": "character",
    "handle": "captain_whiskers",
    "mention": "@captain_whiskers",
    "version": 1,
    "currentVersion": 1,
    "origin": "prompt",
    "subject": "synthetic",
    "consentStatus": "not_required",
    "consentPermitsRender": true,
    "name": "Captain Whiskers",
    "description": "A stout grey tabby in a navy wool sweater and a yellow sou’wester…",
    "persona": "Grumbles about every ship, then lights the lamp early.",
    "tags": [
      "cat",
      "sea"
    ],
    "images": [],
    "voice": null,
    "palette": [],
    "cover": null,
    "note": "",
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:00Z"
  }
}
```

### POST /elements/from-photos

Make an identity pack from photos. `operationId: post-elements-from-photos`

scope `generations:write` · → 201 · limit 10/300s · uses the plan per language-model call

A vision model ranks 1 to 20 photos of one subject for sharpness, angle and what hides it. The best photo of each view (front, three-quarter, face, side, back) and the best of the rest become the element’s images, and its description is written from them. Photos of a real person need `consent`. Billed from the model’s receipt.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `photos` | `string[]` | yes | Public picture URLs. |
| `name` | `string` | yes | The name. |
| `kind` | `enum` | — | What the photos show. A product from photos is `product`. One of: `character`, `location`, `prop`, `product`, `outfit`. Default `character`. |
| `handle` | `string` | — | A handle of your own. |
| `subject` | `enum` | — | For a character. Unstated is `real_person`. One of: `synthetic`, `real_person`. |
| `consent` | `object` | — | For a real person, as `POST /elements` takes it. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/elements/from-photos" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "name": "Thermos",
  "kind": "product",
  "photos": [
    "https://cdn.example.com/t1.jpg",
    "https://cdn.example.com/t2.jpg"
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "element": {
      "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f605",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "kind": "product",
      "handle": "thermos",
      "mention": "@thermos",
      "version": 1,
      "currentVersion": 1,
      "origin": "photos",
      "subject": "synthetic",
      "consentStatus": "not_required",
      "consentPermitsRender": true,
      "name": "Thermos",
      "description": "A matte black steel thermos with a cork lid and a white printed logo band.",
      "persona": "",
      "tags": [],
      "images": [
        {
          "url": "https://cdn.example.com/t2.jpg",
          "view": "front"
        },
        {
          "url": "https://cdn.example.com/t1.jpg",
          "view": "three_quarter"
        }
      ],
      "voice": null,
      "palette": [],
      "cover": "https://cdn.example.com/t2.jpg",
      "note": "",
      "createdAt": "2026-12-13T09:00:00Z",
      "updatedAt": "2026-12-13T09:00:00Z"
    },
    "ranking": [
      {
        "index": 1,
        "view": "three_quarter",
        "sharpness": 8,
        "occlusion": 1,
        "oneSubject": true,
        "note": ""
      },
      {
        "index": 2,
        "view": "front",
        "sharpness": 9,
        "occlusion": 0,
        "oneSubject": true,
        "note": ""
      }
    ]
  }
}
```

### POST /elements/from-product

Make a product element from its page. `operationId: post-elements-from-product`

scope `generations:write` · → 202 · limit 10/300s · uses the plan per language-model call · **poll `statusUrl`**

The element exists at once, named by the page’s address. A job reads the page: its title names the product, its pictures are ranked like photos and the best become its views, and a description is written from them (from the page’s words when it has no pictures). The result is version 2: poll `GET /elements/{id}`. Billed from the model’s receipt.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `url` | `string` | yes | The product page. Format `uri`. |
| `name` | `string` | — | The name. Default: the page’s title. |
| `handle` | `string` | — | A handle of your own. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/elements/from-product" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "url": "https://shop.example/thermo"
}'
```

```json
{
  "success": true,
  "data": {
    "element": {
      "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f606",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "kind": "product",
      "handle": "shop_example",
      "mention": "@shop_example",
      "version": 1,
      "currentVersion": 1,
      "origin": "product",
      "subject": "synthetic",
      "consentStatus": "not_required",
      "consentPermitsRender": true,
      "name": "shop.example",
      "description": "",
      "persona": "",
      "tags": [
        "product"
      ],
      "images": [],
      "voice": null,
      "palette": [],
      "cover": null,
      "note": "Reading https://shop.example/thermo.",
      "createdAt": "2026-12-13T09:00:00Z",
      "updatedAt": "2026-12-13T09:00:00Z"
    },
    "status": "reading",
    "statusUrl": "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f606"
  }
}
```

### POST /elements/from-script

Propose the elements a script needs. `operationId: post-elements-from-script`

scope `generations:write` · → 200 · limit 10/300s · uses the plan per language-model call

A model reads the script and lists its characters, locations and key props, each as a `POST /elements` body with a free handle. Nothing is saved. A proposal the workspace has already carries `existingId`. Billed from the model’s receipt.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `script` | `string` | yes | The script, in any format. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/elements/from-script" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "script": "INT. KITCHEN - NIGHT\nMINA pours tea into the RED MUG."
}'
```

```json
{
  "success": true,
  "data": {
    "proposals": [
      {
        "kind": "character",
        "handle": "mina",
        "name": "Mina",
        "description": "A woman in her thirties…",
        "persona": "Calm, says little.",
        "tags": [],
        "existingId": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601"
      },
      {
        "kind": "location",
        "handle": "kitchen",
        "name": "Kitchen",
        "description": "A small kitchen at night…",
        "persona": "",
        "tags": [],
        "existingId": null
      },
      {
        "kind": "prop",
        "handle": "red_mug",
        "name": "Red mug",
        "description": "A glossy red ceramic mug.",
        "persona": "",
        "tags": [],
        "existingId": null
      }
    ]
  }
}
```

### POST /elements/{id}/check

Check a take against an element’s identity. `operationId: post-element-check`

scope `generations:write` · → 200 · limit 10/300s · uses the plan per language-model call

A vision model compares the picture with the element’s own views and scores the likeness from 0 to 100. `consistent` is true from 70. Billed from the model’s receipt.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `imageUrl` | `string` | yes | The take, or a frame of it. Format `uri`. |

- 409 when the element has no pictures.

```bash
curl -X POST "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/check" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "imageUrl": "https://cdn.example.com/take.png"
}'
```

```json
{
  "success": true,
  "data": {
    "elementId": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
    "version": 2,
    "score": 82,
    "consistent": true,
    "differences": [
      "Earrings are gold, not silver"
    ],
    "identity": [
      "https://cdn.looptake.com/media/mina-sheet.png"
    ]
  }
}
```

### POST /elements/from-builder

Cast an invented character from menus. `operationId: post-elements-from-builder`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per job, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

The cast builder: choices from `GET /elements/builder` become a description, the character is saved, and a run renders its model sheet (front, three-quarter, side and back, four expressions and the name). When the run succeeds, add its take with `POST /elements/{id}/images`. Held and billed like any run.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `name` | `string` | yes | The character’s name, printed on the sheet. |
| `brief` | `object` | — | `{species, look, archetype, age, era, style, wardrobe, features[], notes}`, each a choice id. Default: a photoreal person. |
| `handle` | `string` | — | A handle of your own. |
| `model` | `string` | — | An image model id. Default: google/gemini-3-pro-image. |
| `tier` | `string` | — | The model’s tier. Default: 2K where it has one. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/elements/from-builder" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "name": "Mina",
  "brief": {
    "look": "feminine",
    "age": "30s",
    "archetype": "presenter",
    "style": "photoreal",
    "wardrobe": "casual",
    "notes": "Yellow raincoat, short black bob"
  }
}'
```

```json
{
  "success": true,
  "data": {
    "element": {
      "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "kind": "character",
      "handle": "mina",
      "mention": "@mina",
      "version": 2,
      "currentVersion": 2,
      "origin": "builder",
      "subject": "synthetic",
      "consentStatus": "not_required",
      "consentPermitsRender": true,
      "name": "Mina",
      "description": "A woman in her thirties in a yellow raincoat, short black bob, silver hoop earrings. Style: photoreal studio photography.",
      "persona": "Dry, quick and kind. Talks to camera like a friend.",
      "tags": [
        "photoreal",
        "presenter"
      ],
      "images": [
        {
          "url": "https://cdn.looptake.com/media/mina-sheet.png",
          "view": "sheet"
        }
      ],
      "voice": {
        "source": "stock",
        "model": "vendor/speech-b",
        "voice": "Sulafat"
      },
      "palette": [],
      "cover": "https://cdn.looptake.com/media/mina-sheet.png",
      "note": "Added a sheet image.",
      "createdAt": "2026-12-13T09:00:00Z",
      "updatedAt": "2026-12-13T09:05:00Z"
    },
    "run": {
      "id": "bd4f8c7a-3b9e-4c5d-8e7f-809102132435",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "kind": "image",
      "prompt": "A professional character model sheet…",
      "draft": false,
      "purpose": "sheet",
      "sourceItemId": null,
      "status": "queued",
      "aspectRatio": "16:9",
      "seconds": null,
      "params": {
        "tier": "2K",
        "aspectRatio": "16:9",
        "references": []
      },
      "items": [
        {
          "id": "ce5a9d8b-4c0f-4d6e-9f80-910213243546",
          "model": "vendor/image-b",
          "tier": "2K",
          "status": "queued",
          "lane": "metered",
          "providerUsd": null,
          "seed": null,
          "params": {},
          "outputs": [],
          "transcript": null,
          "liked": false,
          "downloadedAt": null,
          "error": null,
          "createdAt": "2026-12-13T09:00:00Z",
          "startedAt": null,
          "finishedAt": null
        }
      ],
      "createdAt": "2026-12-13T09:00:00Z"
    }
  }
}
```

### POST /elements/{id}/sheet

Render an element’s model sheet. `operationId: post-element-sheet`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per job, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

A run on an image model with the studio template of the element’s kind: a character’s front, three-quarter, side and back views with four expressions; a location’s establishing shot and angles; a product’s views and details. The element’s own pictures are attached so the design holds. Add the take with `POST /elements/{id}/images`. Held and billed like any run.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `model` | `string` | — | An image model id. Default: google/gemini-3-pro-image. |
| `tier` | `string` | — | The model’s tier. Default: 2K where it has one. |
| `style` | `string` | — | A style id from `GET /elements/builder`. Default: the element’s style tag. |

- 400 for a voice, which has no sheet.

```bash
curl -X POST "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/sheet" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{}'
```

```json
{
  "success": true,
  "data": {
    "elementId": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
    "run": {
      "id": "bd4f8c7a-3b9e-4c5d-8e7f-809102132435",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "kind": "image",
      "prompt": "A professional character model sheet…",
      "draft": false,
      "purpose": "sheet",
      "sourceItemId": null,
      "status": "queued",
      "aspectRatio": "16:9",
      "seconds": null,
      "params": {
        "tier": "2K",
        "aspectRatio": "16:9",
        "references": []
      },
      "items": [
        {
          "id": "ce5a9d8b-4c0f-4d6e-9f80-910213243546",
          "model": "vendor/image-b",
          "tier": "2K",
          "status": "queued",
          "lane": "metered",
          "providerUsd": null,
          "seed": null,
          "params": {},
          "outputs": [],
          "transcript": null,
          "liked": false,
          "downloadedAt": null,
          "error": null,
          "createdAt": "2026-12-13T09:00:00Z",
          "startedAt": null,
          "finishedAt": null
        }
      ],
      "createdAt": "2026-12-13T09:00:00Z"
    }
  }
}
```

### POST /elements/{id}/voice/preview

Hear an element’s voice. `operationId: post-element-voice-preview`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per job, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

A speech run of one line in the element’s voice: its stock voice, or its recording cloned by a speech model that clones (`GET /models?kind=speech` lists `voiceCloning`). Held and billed like any run.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The element id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `text` | `string` | — | What to say. Default: the element says its name. |
| `model` | `string` | — | For a recording: the cloning model. |

- 409 when the element has no voice.

```bash
curl -X POST "https://looptake.com/api/v1/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/voice/preview" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "text": "Hi. Let me show you something."
}'
```

```json
{
  "success": true,
  "data": {
    "elementId": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
    "run": {
      "id": "af5e9c8b-4d1f-4e6a-9b70-a1b2c3d4e5f6",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "kind": "speech",
      "prompt": "Hi. Let me show you something.",
      "draft": false,
      "purpose": "run",
      "sourceItemId": null,
      "status": "queued",
      "aspectRatio": null,
      "seconds": null,
      "params": {
        "voice": "Sulafat"
      },
      "items": [],
      "createdAt": "2026-12-13T09:00:00Z"
    }
  }
}
```

## Apps and presets

One-click apps and effects that run as a Lab plan, and the camera moves and Director controls any prompt can use.

### GET /camera-moves

List the camera moves and the Director controls. `operationId: get-camera-moves`

scope `any` · → 200 · limit 600/300s · free

Every camera move (id, name, summary, the prompt text it adds, group, the models that do it well, a good length and a preview clip) and every Director control: genre, era, camera body, lens, aperture, light, grade, speed ramp and pacing, each with its options. Send the ids as `director` to POST /lab/compose, or put them in a step of an app. Needs no key.

```bash
curl "https://looptake.com/api/v1/camera-moves" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "maxMoves": 3,
    "moves": [
      {
        "id": "dolly-zoom",
        "name": "Dolly zoom",
        "summary": "The subject holds its size while the background stretches away",
        "prompt": "a dolly zoom: the camera tracks backward while the lens zooms in, so the subject keeps the same size in frame while the background stretches and warps behind them",
        "group": "zoom",
        "models": [
          "vendor/video-e",
          "vendor/video-h"
        ],
        "seconds": 5,
        "trending": true,
        "slug": "dolly-zoom",
        "preview": null
      }
    ],
    "controls": [
      {
        "key": "lens",
        "label": "Lens",
        "section": "look",
        "options": [
          {
            "id": "anamorphic",
            "name": "Anamorphic",
            "summary": "Oval bokeh, blue streak flares",
            "prompt": "Anamorphic lens, oval bokeh, horizontal blue streak flares and a slight stretch at the edges of the frame."
          }
        ]
      }
    ]
  }
}
```

### GET /apps

List the one-click apps this instance can run. `operationId: get-apps`

scope `any` · → 200 · limit 600/300s · free

Each app: what it asks for (`inputs`: image, video, audio, character, product, location, text, url or choice), its steps with the model this instance runs each on, and `estimateUsd`, the price of a run at its defaults (a clip input priced at 5 seconds). An app whose step no model here can run is left out; `all=true` lists it too, with `available: false` and `needs`, why. Needs no key.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `all` | `boolean` | — | Also list the apps this instance cannot run yet. Default `false`. |

```bash
curl "https://looptake.com/api/v1/apps" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "headshot",
      "kind": "app",
      "name": "Headshot",
      "summary": "A studio headshot from any selfie",
      "category": "photo",
      "output": "image",
      "inputs": [
        {
          "key": "photo",
          "kind": "image",
          "label": "Selfie",
          "hint": "Your face, front on, in good light.",
          "optional": false
        },
        {
          "key": "backdrop",
          "kind": "choice",
          "label": "Backdrop",
          "optional": false,
          "options": [
            {
              "value": "a plain mid-grey studio backdrop",
              "label": "Grey studio"
            },
            {
              "value": "a warm beige backdrop",
              "label": "Warm beige"
            }
          ]
        }
      ],
      "trending": true,
      "tags": [
        "linkedin",
        "profile photo"
      ],
      "slug": "ai-headshot-generator",
      "preview": null,
      "available": true,
      "needs": null,
      "steps": [
        {
          "number": 1,
          "tool": "image",
          "title": "Picture on Image B, 4:5",
          "from": [],
          "model": "vendor/image-b"
        }
      ],
      "estimateUsd": 0.1814
    }
  ]
}
```

### GET /effects

List the effects this instance can run. `operationId: get-effects`

scope `any` · → 200 · limit 600/300s · free

Effects are one-step presets: a photo, a clip or an Element in, one clip or picture out (melt, disintegrate, tiny me, security cam). The same shape as GET /apps, with `kind: effect`. Run one with POST /apps/{id}/runs. Needs no key.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `all` | `boolean` | — | Also list the effects this instance cannot run yet. Default `false`. |

```bash
curl "https://looptake.com/api/v1/effects" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "melt",
      "kind": "effect",
      "name": "Melt",
      "summary": "The subject melts into a glossy puddle",
      "category": "vfx",
      "output": "video",
      "inputs": [
        {
          "key": "photo",
          "kind": "image",
          "label": "Photo",
          "optional": false
        },
        {
          "key": "subject",
          "kind": "text",
          "label": "Who or what is in it",
          "optional": true,
          "placeholder": "the person"
        }
      ],
      "trending": true,
      "tags": [
        "melting"
      ],
      "slug": "melt",
      "preview": {
        "preview": "https://cdn.looptake.com/media/showcase/v3/presets/preset-melt-360.mp4",
        "poster": "https://cdn.looptake.com/media/showcase/v3/presets/preset-melt.jpg",
        "video": "https://cdn.looptake.com/media/showcase/v3/presets/preset-melt.mp4",
        "model": "vendor/video-d"
      },
      "available": true,
      "needs": null,
      "steps": [
        {
          "number": 1,
          "tool": "video",
          "title": "Video on Video D, 5 s, 9:16",
          "from": [],
          "model": "vendor/video-d"
        }
      ],
      "estimateUsd": 0.2186
    }
  ]
}
```

### GET /apps/{id}

Read one app or effect, and why it is hidden when it is. `operationId: get-app`

scope `any` · → 200 · limit 600/300s · free

The shape GET /apps lists, for one app or effect, also when this instance cannot run it (`available: false`, `needs`). Needs no key.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | An app or effect id from GET /apps or GET /effects, such as `headshot` or `melt`. |

- 404 for an id that is neither an app nor an effect.

```bash
curl "https://looptake.com/api/v1/apps/headshot" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "headshot",
    "kind": "app",
    "name": "Headshot",
    "summary": "A studio headshot from any selfie",
    "category": "photo",
    "output": "image",
    "inputs": [
      {
        "key": "photo",
        "kind": "image",
        "label": "Selfie",
        "hint": "Your face, front on, in good light.",
        "optional": false
      },
      {
        "key": "backdrop",
        "kind": "choice",
        "label": "Backdrop",
        "optional": false,
        "options": [
          {
            "value": "a plain mid-grey studio backdrop",
            "label": "Grey studio"
          },
          {
            "value": "a warm beige backdrop",
            "label": "Warm beige"
          }
        ]
      }
    ],
    "trending": true,
    "tags": [
      "linkedin",
      "profile photo"
    ],
    "slug": "ai-headshot-generator",
    "preview": null,
    "available": true,
    "needs": null,
    "steps": [
      {
        "number": 1,
        "tool": "image",
        "title": "Picture on Image B, 4:5",
        "from": [],
        "model": "vendor/image-b"
      }
    ],
    "estimateUsd": 0.1814
  }
}
```

### POST /apps/{id}/runs

Run an app or an effect as one Lab plan. `operationId: post-app-run`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per step, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

Fills the app’s steps from `inputs`, picks each step’s model from this instance’s catalog, and runs the steps as a plan, exactly as POST /lab/chains does: each step holds 1.5 times its quote of the month when it starts and settles at the quote or the higher receipt, and a failed step stops the plan and releases its hold. Media inputs are https URLs (an Element input takes its picture). Answers with the plan; poll GET /lab/chains/{id}.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | An app or effect id from GET /apps or GET /effects, such as `headshot` or `melt`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `inputs` | `object` | yes | One string per input `key`. An empty optional text takes its placeholder, an empty choice its first option. |
| `seconds` | `integer` | — | The length of the clip input, in seconds. Required when the app takes a clip. Min 1. |
| `consent` | `boolean` | — | Required as `true` for an app with a face swap: I have the right to use this face. I will not use it to impersonate or mislead anyone. |
| `draft` | `boolean` | — | Run the picture and video steps at their models’ cheapest tier. Default `false`. |
| `workspaceId` | `string` | — | Defaults to the key’s default workspace. Format `id`. |

- 400 names the input: `inputs.photo` is required.
- 409 when this instance serves no model for a step; GET /apps/{id} says which.
- Click to ad reads the product page in `url` first: its title, summary and main picture fill the steps.

```bash
curl -X POST "https://looptake.com/api/v1/apps/melt/runs" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "inputs": {
    "photo": "https://cdn.example.com/me.jpg",
    "subject": "the man in the white suit"
  }
}'
```

```json
{
  "success": true,
  "data": {
    "id": "4d0e3f2a-9b8c-4d7e-8f1a-2b3c4d5e6f7a",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "title": "Melt",
    "status": "running",
    "failedStep": null,
    "error": null,
    "estimateUsd": 0.2186,
    "sources": [
      {
        "kind": "effect",
        "id": "melt",
        "label": "Melt"
      }
    ],
    "steps": [
      {
        "number": 1,
        "tool": "video",
        "title": "Video on Video D, 5 s, 9:16",
        "from": [],
        "output": "video",
        "model": "vendor/video-d",
        "seconds": 5,
        "estimateUsd": 0.2186,
        "post": null,
        "status": "waiting",
        "runId": null,
        "itemId": null,
        "postId": null,
        "result": null,
        "error": null
      }
    ],
    "postId": null,
    "maxSteps": 8,
    "createdAt": "2026-12-14T09:00:00Z",
    "updatedAt": "2026-12-14T09:00:00Z",
    "finishedAt": null
  }
}
```

## Productions and series

A multi-scene video from an idea to a posted render: script, cast, storyboard, shots, sound, edit, render and review, each stage run by the Director and gated by you. A series shares a bible between its episodes.

### GET /productions/templates

List the production templates and their defaults. `operationId: get-production-templates`

scope `generations:read` · → 200 · limit 600/300s · free

Each template sets a production’s defaults: frame, length, which stages wait for approval, shot lengths, the image, video, speech and music models, captions, music level, transitions, a title card, voice-over or dialogue, and what the Director is told about the form.

```bash
curl "https://looptake.com/api/v1/productions/templates" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "micro-drama",
      "name": "Micro-drama episode",
      "summary": "A 60 to 90 second vertical drama that ends on a cliffhanger.",
      "aspect": "9:16",
      "seconds": {
        "min": 60,
        "max": 90,
        "default": 75
      },
      "gates": {
        "script": "approve",
        "storyboard": "approve"
      },
      "shotSeconds": {
        "min": 2,
        "max": 6,
        "default": 0
      },
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      },
      "captions": {
        "enabled": true,
        "style": "block"
      },
      "music": {
        "enabled": true,
        "gainDb": -18,
        "duckDb": 12
      },
      "transitions": {
        "shot": "cut",
        "scene": "fade"
      },
      "titleCard": false,
      "voiceOver": false,
      "beatCut": false,
      "direction": "Open on conflict in the first two seconds. Every scene turns the story. End on a cliffhanger."
    }
  ]
}
```

### GET /productions

List a workspace’s productions, newest change first. `operationId: get-productions`

scope `generations:read` · → 200 · limit 600/300s · free

Each row has the status of every stage, the poster of the last render or the first frame, and what the paid stages still to run will cost.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |
| `seriesId` | `string` | — | Only the episodes of this series. Format `id`. |
| `status` | `enum` | — | Only productions in this status. One of: `idle`, `running`, `approval`, `failed`, `done`, `published`. |
| `limit` | `integer 1-100` | — | How many to return. Default `50`. |

```bash
curl "https://looptake.com/api/v1/productions?status=approval" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "title": "The note in the dryer",
      "template": "micro-drama",
      "status": "approval",
      "seriesId": null,
      "episode": null,
      "aspect": "9:16",
      "stages": [
        {
          "stage": "brief",
          "status": "done"
        },
        {
          "stage": "script",
          "status": "approval"
        }
      ],
      "posterUrl": null,
      "videoUrl": null,
      "estimateUsd": 4.8121,
      "revision": 3,
      "createdAt": "2026-12-13T09:00:00Z",
      "updatedAt": "2026-12-13T09:00:41Z"
    }
  ]
}
```

### POST /productions

Start a production from an idea, a script or a video to remake. `operationId: post-productions`

scope `generations:write` · → 201 · limit 600/300s · uses the plan per language-model call · honours `Idempotency-Key`

Makes the production and, unless `start` is false, queues its script stage at once. The Director writes the script from the idea (or keeps the words of `script`), the cast and, for an episode, the series bible. Then each stage runs when the one before it is done: the stages with gate `approve` stop and wait for POST /productions/{id}/stages/{stage}/approve, the others go on. The cast, storyboard, shots and sound stages start Lab takes, each held as a run and billed from its receipt; a failed take is not billed. Poll GET /productions/{id}.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `title` | `string` | yes | What it is called. |
| `template` | `enum` | yes | A template id. GET /productions/templates has the length, the stages that wait and the models of each. One of: `series-episode`, `micro-drama`, `character-skit`, `ugc-ad`, `product-film`, `music-video`, `explainer`, `trailer`, `faceless-story`, `documentary-montage`. |
| `idea` | `string` | — | The idea in your own words. Send it, `script`, or both. |
| `script` | `string` | — | A script to shoot as it is: the Director only splits it into scenes and lines. |
| `referenceUrl` | `string` | — | A video to remake: its shape, not its words. Format `uri`. |
| `aspect` | `enum` | — | The frame. Defaults to the template’s. One of: `9:16`, `16:9`, `1:1`, `4:5`. |
| `seconds` | `integer 5-600` | — | The length to aim for. Every template takes 5 to 600. Defaults to the template’s own. |
| `language` | `string` | — | The language of the lines, as a BCP 47 tag. Default `en`. |
| `look` | `string` | — | Look text added to every picture and video prompt. |
| `camera` | `string` | — | The camera move a shot uses when the Director picks none, by preset id such as `handheld-drift`. |
| `draft` | `boolean` | — | Make every take at its model’s cheapest tier. Default `false`. |
| `cast` | `string[]` | — | Element ids from GET /elements. The Director adds who the story needs and the cast stage draws their sheets. |
| `seriesId` | `string` | — | Make it the next episode of this series. Format `id`. |
| `gates` | `object` | — | Stage to `auto` or `approve`, where it differs from the template: `{"storyboard": "auto"}`. |
| `start` | `boolean` | — | Queue the script stage now. Default `true`. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

- 400 names what is wrong: an unknown template, an Element this workspace does not have, a length out of bounds.
- The Director’s calls to the language model take credits at their bill: the script, the read of `referenceUrl`, the storyboard plan and the look at the frames in the review. With `start` false nothing is spent yet.
- `stages[].estimateUsd` is what the takes of each paid stage will cost to run now.

```bash
curl -X POST "https://looptake.com/api/v1/productions" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "title": "The note in the dryer",
  "template": "micro-drama",
  "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else.",
  "seconds": 75,
  "cast": [
    "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The note in the dryer",
    "template": "micro-drama",
    "status": "approval",
    "revision": 3,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": null,
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### GET /productions/{id}

Read one production: its stages, script, storyboard, sound, edit, render, review and takes. `operationId: get-production`

scope `generations:read` · → 200 · limit 600/300s · free

A stage moves `waiting`, `queued`, `running`, then `approval` (its gate waits for you), `done` or `failed`. When a stage runs again, every later stage that ran is `stale`. A take moves `waiting`, `running`, then `succeeded` or `failed`; a succeeded take carries its `url`. Poll every few seconds while `status` is `running`.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The note in the dryer",
    "template": "micro-drama",
    "status": "approval",
    "revision": 3,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": null,
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### PATCH /productions/{id}

Edit a production’s settings, script or storyboard. `operationId: patch-production`

scope `generations:write` · → 200 · limit 600/300s · free

Send the `revision` you read; 409 when the production changed since. An edited script marks the cast and every later stage that ran stale; an edited storyboard marks the storyboard and later stages stale, and running the storyboard again makes new frames only for the shots whose prompts changed. The script and the storyboard cannot change while a stage runs.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `revision` | `integer` | yes | The revision you read. |
| `title` | `string` | — | A new title. |
| `gates` | `object` | — | Stage to `auto` or `approve`. |
| `captions` | `boolean` | — | Burn in captions from the voice. |
| `music` | `boolean` | — | Make a music bed. |
| `draft` | `boolean` | — | Make takes at the cheapest tier. |
| `look` | `string` | — | Look text; empty clears it. |
| `camera` | `string` | — | The default camera move; empty clears it. |
| `script` | `object` | — | The whole script: `{logline, scenes: [{id, heading, summary, beats, lines: [{id, speaker, text, direction}]}]}`. `speaker` is a cast Element id, or null for voice-over. |
| `storyboard` | `object` | — | The whole storyboard: `{shots: [{id, scene, description, camera, seconds, cast, lines, framePrompt, videoPrompt, imageModel, videoModel}]}`, in the order they play. |

```bash
curl -X PATCH "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "revision": 3,
  "title": "The second note",
  "captions": false
}'
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The second note",
    "template": "micro-drama",
    "status": "approval",
    "revision": 4,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": null,
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### DELETE /productions/{id}

Delete a production. `operationId: delete-production`

scope `generations:write` · → 200 · limit 600/300s · free

Its takes stay in the Lab history and its posts stay scheduled. 409 while a stage runs: cancel it first.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |

```bash
curl -X DELETE "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "deleted": true
  }
}
```

### POST /productions/{id}/stages/{stage}/run

Run a stage, or run it again with notes. `operationId: post-production-stage-run`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per take or language-model call, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

Queues the stage; the Director and the worker do the rest. A stage runs only when every stage before it is done, and one stage runs at a time. With `notes`, the Director changes its last output to follow them: the script is rewritten, the storyboard is planned again. A paid stage starts takes only for the shots, lines or music that have no current take, so running it again after an edit makes only what changed. Every later stage that ran goes stale.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |
| `stage` | `enum` | yes | The stage to run. One of: `script`, `cast`, `storyboard`, `shots`, `sound`, `edit`, `render`, `review`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `notes` | `string` | — | What to change. |

- 409 while another stage runs, or when an earlier stage is not done.

```bash
curl -X POST "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/stages/script/run" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "notes": "Make the owner kinder, and end on the note’s last line."
}'
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The note in the dryer",
    "template": "micro-drama",
    "status": "approval",
    "revision": 3,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": null,
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### POST /productions/{id}/stages/{stage}/approve

Approve a stage that waits; the next stage starts. `operationId: post-production-stage-approve`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per take or language-model call, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

Only a stage in `approval` can be approved. The next stage is queued at once; publish never starts on its own.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |
| `stage` | `enum` | yes | The stage to approve. One of: `script`, `cast`, `storyboard`, `shots`, `sound`, `edit`, `render`, `review`. |

```bash
curl -X POST "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/stages/script/approve" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The note in the dryer",
    "template": "micro-drama",
    "status": "approval",
    "revision": 3,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": null,
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### POST /productions/{id}/cancel

Cancel the stage that is queued or running. `operationId: post-production-cancel`

scope `generations:write` · → 200 · limit 600/300s · free

The stage fails with `Cancelled.` and the takes that have not started never start. Takes already running finish; a failed take is not billed. Run the stage again to go on.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/cancel" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The note in the dryer",
    "template": "micro-drama",
    "status": "failed",
    "revision": 3,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": null,
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### POST /productions/{id}/takes

Make one more take of a shot, a line, the music or a cast sheet. `operationId: post-production-takes`

scope `generations:write` · → 202 · limit 30/300s · uses the plan per take, at the provider’s price · honours `Idempotency-Key` · **poll `statusUrl`**

Starts one Lab take for its owner, with a new prompt when given (the shot’s frame or video prompt, or the music prompt). It does not replace the chosen take: pick it with POST /productions/{id}/takes/{take}/pick when it succeeds.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `owner` | `string` | yes | The shot, line or cast member id, or the production id for the music. Format `id`. |
| `purpose` | `enum` | yes | What to make again. One of: `sheet`, `frame`, `video`, `voice`, `music`. |
| `prompt` | `string` | — | A new prompt for a frame, video, sheet or the music. |

```bash
curl -X POST "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/takes" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: $(uuidgen)" \
  -d '{
  "owner": "6a7b8c9d-0e1f-4a2b-8c3d-4e5f6a7b8c9d",
  "purpose": "video",
  "prompt": "She pulls the note out slowly and reads it, frowning."
}'
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The note in the dryer",
    "template": "micro-drama",
    "status": "approval",
    "revision": 3,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": null,
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### POST /productions/{id}/takes/{take}/pick

Choose a take that succeeded. `operationId: post-production-take-pick`

scope `generations:write` · → 200 · limit 600/300s · free

The shot, line or music uses this take from now on. The stages that used the old one go stale: a new frame stales the shots, a new video, voice or track stales the edit.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |
| `take` | `string` | yes | The take id. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/takes/9c0d1e2f-3a4b-4c5d-9e6f-7a8b9c0d1e2f/pick" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The note in the dryer",
    "template": "micro-drama",
    "status": "approval",
    "revision": 3,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": null,
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### GET /productions/{id}/timeline

Read the edit: the tracks, the length and the captions’ words. `operationId: get-production-timeline`

scope `generations:read` · → 200 · limit 600/300s · free

The video track is the shots in order, each trimmed (`inMs`, `outMs`), held on its last frame (`holdMs`) and joined to the next by a cut, fade, whip or match. The other tracks: captions, overlays (title cards, lower thirds), voice, music (ducked under the voice) and sound effects. Times are whole milliseconds.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/timeline" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "revision": 9,
    "timeline": {
      "aspect": "9:16",
      "clips": [
        {
          "shot": "6a7b8c9d-0e1f-4a2b-8c3d-4e5f6a7b8c9d",
          "src": "https://cdn.looptake.com/lab/a1.mp4",
          "inMs": 0,
          "outMs": 4000,
          "speed": 100,
          "holdMs": 0,
          "transition": {
            "kind": "fade",
            "ms": 300
          },
          "still": false
        },
        {
          "shot": "7b8c9d0e-1f2a-4b3c-9d4e-5f6a7b8c9d0e",
          "src": "https://cdn.looptake.com/lab/a2.mp4",
          "inMs": 200,
          "outMs": 3600,
          "speed": 100,
          "holdMs": 0,
          "transition": {
            "kind": "cut",
            "ms": 0
          },
          "still": false
        }
      ],
      "captions": {
        "enabled": true,
        "style": "block"
      },
      "overlays": [],
      "voice": [
        {
          "line": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
          "src": "https://cdn.looptake.com/lab/v1.mp3",
          "atMs": 200,
          "ms": 1200,
          "text": "Whose is this?",
          "gainDb": 0
        }
      ],
      "music": {
        "src": "https://cdn.looptake.com/lab/m1.mp3",
        "gainDb": -18,
        "duckDb": 12
      },
      "sfx": []
    },
    "durationMs": 7400,
    "words": [
      {
        "text": "Whose",
        "startMs": 200,
        "endMs": 640
      },
      {
        "text": "is",
        "startMs": 640,
        "endMs": 840
      },
      {
        "text": "this?",
        "startMs": 840,
        "endMs": 1400
      }
    ]
  }
}
```

### PATCH /productions/{id}/timeline

Replace the edit. `operationId: patch-production-timeline`

scope `generations:write` · → 200 · limit 600/300s · free

Send the whole timeline and the `revision` you read. It is checked: every clip trimmed inside itself, speed 25 to 400%, a transition at most half of either clip next to it, the last clip ending on a cut, at most 10 minutes. The render and review go stale; run the render stage to draw it.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `revision` | `integer` | yes | The revision you read. |
| `timeline` | `object` | yes | The timeline, as GET /productions/{id}/timeline returns it. |

- A speed other than 100% and a 4:5 frame are checked but not drawn yet: the render stage fails with the reason.

```bash
curl -X PATCH "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/timeline" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "revision": 9,
  "timeline": {
    "aspect": "9:16",
    "clips": [
      {
        "shot": "6a7b8c9d-0e1f-4a2b-8c3d-4e5f6a7b8c9d",
        "src": "https://cdn.looptake.com/lab/a1.mp4",
        "inMs": 0,
        "outMs": 4000,
        "speed": 100,
        "holdMs": 0,
        "transition": {
          "kind": "fade",
          "ms": 300
        },
        "still": false
      },
      {
        "shot": "7b8c9d0e-1f2a-4b3c-9d4e-5f6a7b8c9d0e",
        "src": "https://cdn.looptake.com/lab/a2.mp4",
        "inMs": 200,
        "outMs": 3600,
        "speed": 100,
        "holdMs": 0,
        "transition": {
          "kind": "cut",
          "ms": 0
        },
        "still": false
      }
    ],
    "captions": {
      "enabled": true,
      "style": "block"
    },
    "overlays": [],
    "voice": [
      {
        "line": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
        "src": "https://cdn.looptake.com/lab/v1.mp3",
        "atMs": 200,
        "ms": 1200,
        "text": "Whose is this?",
        "gainDb": 0
      }
    ],
    "music": {
      "src": "https://cdn.looptake.com/lab/m1.mp3",
      "gainDb": -18,
      "duckDb": 12
    },
    "sfx": []
  }
}'
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The note in the dryer",
    "template": "micro-drama",
    "status": "approval",
    "revision": 3,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": null,
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### GET /productions/{id}/export

Download the render, its captions and the production as JSON. `operationId: get-production-export`

scope `generations:read` · → 200 · limit 600/300s · free

The MP4 and poster of the last render, the captions as SRT and WebVTT when there is a voice, the audio stems when they were written, and `project`: the whole production, timeline included.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/export" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "videoUrl": "https://cdn.looptake.com/r/5f0c.mp4",
    "posterUrl": "https://cdn.looptake.com/t/5f0c.png",
    "srtUrl": "https://cdn.looptake.com/r/5f0c.srt",
    "vttUrl": "https://cdn.looptake.com/r/5f0c.vtt",
    "stems": [],
    "durationMs": 74200,
    "contentHash": "5f0c9a1b",
    "project": {
      "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "seriesId": null,
      "episode": null,
      "title": "The note in the dryer",
      "template": "micro-drama",
      "status": "approval",
      "revision": 3,
      "brief": {
        "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
      },
      "settings": {
        "aspect": "9:16",
        "seconds": 75,
        "language": "en",
        "captions": true,
        "music": true,
        "draft": false,
        "models": {
          "image": "vendor/image-c",
          "video": "vendor/video-i",
          "speech": "vendor/speech-a",
          "music": "vendor/music-a"
        }
      },
      "stages": [
        {
          "stage": "brief",
          "status": "done",
          "gate": "auto",
          "runs": 0,
          "estimateUsd": 0
        },
        {
          "stage": "script",
          "status": "approval",
          "gate": "approve",
          "runs": 1,
          "estimateUsd": 0
        },
        {
          "stage": "cast",
          "status": "waiting",
          "gate": "auto",
          "runs": 0,
          "estimateUsd": 0.0403
        },
        {
          "stage": "storyboard",
          "status": "waiting",
          "gate": "approve",
          "runs": 0,
          "estimateUsd": 0.6048
        },
        {
          "stage": "shots",
          "status": "waiting",
          "gate": "auto",
          "runs": 0,
          "estimateUsd": 3.6288
        },
        {
          "stage": "sound",
          "status": "waiting",
          "gate": "auto",
          "runs": 0,
          "estimateUsd": 0.5382
        },
        {
          "stage": "edit",
          "status": "waiting",
          "gate": "auto",
          "runs": 0,
          "estimateUsd": 0
        },
        {
          "stage": "render",
          "status": "waiting",
          "gate": "auto",
          "runs": 0,
          "estimateUsd": 0
        },
        {
          "stage": "review",
          "status": "waiting",
          "gate": "auto",
          "runs": 0,
          "estimateUsd": 0
        },
        {
          "stage": "publish",
          "status": "waiting",
          "gate": "auto",
          "runs": 0,
          "estimateUsd": 0
        }
      ],
      "castIds": [
        "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
      ],
      "cast": [
        {
          "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
          "kind": "character",
          "name": "Mira",
          "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
          "imageUrl": "https://cdn.looptake.com/ref/mira.png"
        }
      ],
      "script": {
        "logline": "A nurse finds a note meant for someone else.",
        "scenes": [
          {
            "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
            "heading": "Night. A 24-hour laundromat.",
            "summary": "Mira finds a note in a dryer.",
            "beats": [
              "The dryer stops.",
              "She reads the note."
            ],
            "lines": [
              {
                "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
                "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
                "text": "Whose is this?",
                "direction": "whispers"
              }
            ]
          }
        ]
      },
      "storyboard": null,
      "sound": null,
      "timeline": null,
      "output": null,
      "review": null,
      "postId": null,
      "takes": [],
      "estimateUsd": 4.8121,
      "createdAt": "2026-12-13T09:00:00Z",
      "updatedAt": "2026-12-13T09:00:41Z"
    }
  }
}
```

### POST /productions/{id}/publish

Post the render through ViceVox. `operationId: post-production-publish`

scope `posts:write` · → 202 · limit 60/300s · free · **poll `statusUrl`**

Makes a post of the last render, as POST /posts does for a `videoUrl`: at `at`, or as soon as it is ready. In a workspace that asks for approval the post waits for a reviewer. Needs a reviewed render.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The production id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `accounts` | `string[]` | yes | Connected account ids from GET /accounts. |
| `caption` | `string` | yes | The post’s caption. |
| `hashtags` | `string[]` | — | Hashtags, with or without `#`. |
| `at` | `string` | — | When to publish. Omit to publish when ready. Format `date-time`. |
| `timezone` | `string` | — | The timezone `at` is shown in. Format `timezone`. |
| `madeForKids` | `boolean` | — | The made-for-kids declaration. |

```bash
curl -X POST "https://looptake.com/api/v1/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/publish" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "accounts": [
    "5b0e4f0a-2c1d-4e3f-9a8b-7c6d5e4f3a2b"
  ],
  "caption": "Episode 1. Whose note is it?",
  "hashtags": [
    "#microdrama"
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "seriesId": null,
    "episode": null,
    "title": "The note in the dryer",
    "template": "micro-drama",
    "status": "published",
    "revision": 3,
    "brief": {
      "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
    },
    "settings": {
      "aspect": "9:16",
      "seconds": 75,
      "language": "en",
      "captions": true,
      "music": true,
      "draft": false,
      "models": {
        "image": "vendor/image-c",
        "video": "vendor/video-i",
        "speech": "vendor/speech-a",
        "music": "vendor/music-a"
      }
    },
    "stages": [
      {
        "stage": "brief",
        "status": "done",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "script",
        "status": "approval",
        "gate": "approve",
        "runs": 1,
        "estimateUsd": 0
      },
      {
        "stage": "cast",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.0403
      },
      {
        "stage": "storyboard",
        "status": "waiting",
        "gate": "approve",
        "runs": 0,
        "estimateUsd": 0.6048
      },
      {
        "stage": "shots",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 3.6288
      },
      {
        "stage": "sound",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0.5382
      },
      {
        "stage": "edit",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "render",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "review",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      },
      {
        "stage": "publish",
        "status": "waiting",
        "gate": "auto",
        "runs": 0,
        "estimateUsd": 0
      }
    ],
    "castIds": [
      "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
    ],
    "cast": [
      {
        "element": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
        "kind": "character",
        "name": "Mira",
        "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
        "imageUrl": "https://cdn.looptake.com/ref/mira.png"
      }
    ],
    "script": {
      "logline": "A nurse finds a note meant for someone else.",
      "scenes": [
        {
          "id": "0a1b2c3d-4e5f-4a6b-8c7d-8e9f0a1b2c3d",
          "heading": "Night. A 24-hour laundromat.",
          "summary": "Mira finds a note in a dryer.",
          "beats": [
            "The dryer stops.",
            "She reads the note."
          ],
          "lines": [
            {
              "id": "2b3c4d5e-6f70-4819-a2b3-c4d5e6f7a8b9",
              "speaker": "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5",
              "text": "Whose is this?",
              "direction": "whispers"
            }
          ]
        }
      ]
    },
    "storyboard": null,
    "sound": null,
    "timeline": null,
    "output": null,
    "review": null,
    "postId": "8f2a1b3c-4d5e-4f60-8a7b-9c0d1e2f3a4b",
    "takes": [],
    "estimateUsd": 4.8121,
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:41Z"
  }
}
```

### GET /series

List a workspace’s series. `operationId: get-series-list`

scope `generations:read` · → 200 · limit 600/300s · free

Each series with its bible.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `workspaceId` | `string` | — | Scopes the request to one workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl "https://looptake.com/api/v1/series" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": [
    {
      "id": "1f2e3d4c-5b6a-4978-8a9b-0c1d2e3f4a5b",
      "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "title": "Dryer Wars",
      "bible": {
        "premise": "Two rival laundromats on one street.",
        "tone": "Deadpan, fast.",
        "cast": [],
        "runningJokes": [
          "The sock that is never found."
        ],
        "rules": [
          "Mira never takes off her scarf."
        ],
        "episodes": []
      },
      "createdAt": "2026-12-13T09:00:00Z",
      "updatedAt": "2026-12-13T09:00:00Z"
    }
  ]
}
```

### POST /series

Start a series with its bible. `operationId: post-series`

scope `generations:write` · → 201 · limit 600/300s · free

The bible is what every episode is written from: the premise, the tone, the recurring cast, the running jokes and the rules the story keeps. Make an episode with POST /productions and `seriesId`; when an episode is reviewed, a note of what happened in it is added to the bible.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `title` | `string` | yes | The series’ name. |
| `bible` | `object` | yes | `{premise, tone, cast: [elementId], runningJokes: [], rules: []}`. `premise` is required. |
| `workspaceId` | `string` | — | Which workspace. Defaults to the key’s default workspace. Format `id`. |

```bash
curl -X POST "https://looptake.com/api/v1/series" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "title": "Dryer Wars",
  "bible": {
    "premise": "Two rival laundromats on one street.",
    "tone": "Deadpan, fast.",
    "runningJokes": [
      "The sock that is never found."
    ],
    "rules": [
      "Mira never takes off her scarf."
    ]
  }
}'
```

```json
{
  "success": true,
  "data": {
    "id": "1f2e3d4c-5b6a-4978-8a9b-0c1d2e3f4a5b",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "title": "Dryer Wars",
    "bible": {
      "premise": "Two rival laundromats on one street.",
      "tone": "Deadpan, fast.",
      "cast": [],
      "runningJokes": [
        "The sock that is never found."
      ],
      "rules": [
        "Mira never takes off her scarf."
      ],
      "episodes": []
    },
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:00Z",
    "productions": []
  }
}
```

### GET /series/{id}

Read a series, its bible and its episodes. `operationId: get-series`

scope `generations:read` · → 200 · limit 600/300s · free

The bible carries a note of what happened in each reviewed episode, which the next episode’s Director reads.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The series id. Format `id`. |

```bash
curl "https://looptake.com/api/v1/series/1f2e3d4c-5b6a-4978-8a9b-0c1d2e3f4a5b" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "1f2e3d4c-5b6a-4978-8a9b-0c1d2e3f4a5b",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "title": "Dryer Wars",
    "bible": {
      "premise": "Two rival laundromats on one street.",
      "tone": "Deadpan, fast.",
      "cast": [],
      "runningJokes": [
        "The sock that is never found."
      ],
      "rules": [
        "Mira never takes off her scarf."
      ],
      "episodes": []
    },
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:00Z",
    "productions": []
  }
}
```

### PATCH /series/{id}

Change a series’ title or bible. `operationId: patch-series`

scope `generations:write` · → 200 · limit 600/300s · free

A new bible replaces the old one; the episode notes stay.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The series id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `title` | `string` | — | A new name. |
| `bible` | `object` | — | The whole bible. |

```bash
curl -X PATCH "https://looptake.com/api/v1/series/1f2e3d4c-5b6a-4978-8a9b-0c1d2e3f4a5b" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "title": "Dryer Wars: Spin Cycle"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "1f2e3d4c-5b6a-4978-8a9b-0c1d2e3f4a5b",
    "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
    "title": "Dryer Wars: Spin Cycle",
    "bible": {
      "premise": "Two rival laundromats on one street.",
      "tone": "Deadpan, fast.",
      "cast": [],
      "runningJokes": [
        "The sock that is never found."
      ],
      "rules": [
        "Mira never takes off her scarf."
      ],
      "episodes": []
    },
    "createdAt": "2026-12-13T09:00:00Z",
    "updatedAt": "2026-12-13T09:00:00Z"
  }
}
```

## AI providers

The providers models run on: your team’s own keys, or the instance’s for a platform admin. Route order, fallback, default models and added models.

### GET /providers

List the provider kinds, the connections and the default models. `operationId: get-providers`

scope `providers:read` · → 200 · limit 600/300s · free

A connection is one provider account. Your team’s connections run your team’s jobs first, and the provider bills your team, so those jobs do not count against a plan. `kinds` lists what can be added. `defaults` gives the model each role runs on now. Keys are never returned: `keyHint` is the last four characters.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `scope` | `enum` | — | Whose connections: your team’s, or the instance’s (a platform admin only). One of: `team`, `instance`. Default `team`. |

```bash
curl "https://looptake.com/api/v1/providers" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "scope": "team",
    "kinds": [
      {
        "kind": "fal",
        "label": "fal",
        "defaultBaseUrl": "https://queue.fal.run",
        "keyRequired": true,
        "runsLocally": false,
        "keyUrl": "https://fal.ai/dashboard/keys",
        "capabilities": [
          "image",
          "video",
          "speech",
          "transcription",
          "music"
        ]
      }
    ],
    "connections": [
      {
        "id": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
        "scope": "team",
        "kind": "fal",
        "label": "fal",
        "baseUrl": null,
        "keyHint": "a1b2",
        "settings": {},
        "enabled": true,
        "position": 0,
        "source": "settings",
        "checkedAt": "2026-12-13T09:00:00Z",
        "checkError": null,
        "problem": null,
        "models": 41
      }
    ],
    "defaults": [
      {
        "role": "video",
        "model": "vendor/video-d"
      }
    ]
  }
}
```

### POST /providers

Add a provider connection and test it. `operationId: post-providers`

scope `providers:write` · → 201 · limit 600/300s · free

The key is sealed at rest and never returned. The connection is tested at once; `checkError` says why a test failed. A team adds hosted providers only; an instance admin also adds a local server (ComfyUI, a chat-completions-compatible server) with its `baseUrl`. Every process picks up the change within seconds.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `scope` | `enum` | — | Whose connections: your team’s, or the instance’s (a platform admin only). One of: `team`, `instance`. Default `team`. |
| `kind` | `enum` | yes | The provider. See `kinds` in GET /providers. One of: `openrouter`, `fal`, `replicate`, `comfyui`, `elevenlabs`, `modelark`, `gemini`, `anthropic`, `openai_compatible`, `looptake_cloud`. |
| `label` | `string` | — | A name for the connection, unique for its owner. Defaults to the provider’s name. |
| `key` | `string` | — | The provider’s API key. Required except for a local server. |
| `baseUrl` | `string` | — | The server’s address. Instance connections only; required for ComfyUI and a chat-completions-compatible server. Format `uri`. |
| `settings` | `object` | — | For a chat-completions-compatible server: `chatModels`, `vendor`, `speechModels`, `transcriptionModels`. Other kinds take none. |

- A label the owner already uses is 409.

```bash
curl -X POST "https://looptake.com/api/v1/providers" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "kind": "fal",
  "key": "fal-key-…a1b2"
}'
```

```json
{
  "success": true,
  "data": {
    "id": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
    "scope": "team",
    "kind": "fal",
    "label": "fal",
    "baseUrl": null,
    "keyHint": "a1b2",
    "settings": {},
    "enabled": true,
    "position": 0,
    "source": "settings",
    "checkedAt": "2026-12-13T09:00:00Z",
    "checkError": null,
    "problem": null,
    "models": 41
  }
}
```

### PATCH /providers/{id}

Change a connection: label, key, address, settings, on or off, position. `operationId: patch-provider`

scope `providers:write` · → 200 · limit 600/300s · free

Omitted fields are unchanged. A new key or address clears the last test. `enabled: false` stops new jobs on the connection; jobs it accepted still finish there. `position` orders connections: lower runs first. A connection from the environment changes only in the environment.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The connection id. Format `id`. |

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `scope` | `enum` | — | Whose connections: your team’s, or the instance’s (a platform admin only). One of: `team`, `instance`. Default `team`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `label` | `string` | — | A new name. |
| `key` | `string` | — | A new key. |
| `baseUrl` | `string` | — | A new address. Empty returns to the provider’s default. Format `uri`. |
| `settings` | `object` | — | New settings, replacing the old. |
| `enabled` | `boolean` | — | Run new jobs here or not. |
| `position` | `integer 0-10000` | — | The place in the default route order. |

```bash
curl -X PATCH "https://looptake.com/api/v1/providers/4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "enabled": false
}'
```

```json
{
  "success": true,
  "data": {
    "id": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
    "scope": "team",
    "kind": "fal",
    "label": "fal",
    "baseUrl": null,
    "keyHint": "a1b2",
    "settings": {},
    "enabled": false,
    "position": 0,
    "source": "settings",
    "checkedAt": "2026-12-13T09:00:00Z",
    "checkError": null,
    "problem": null,
    "models": 41
  }
}
```

### DELETE /providers/{id}

Remove a connection, its routes and the models added on it. `operationId: delete-provider`

scope `providers:write` · → 200 · limit 600/300s · free

Jobs it accepted and has not finished can no longer be read and fail. Turn it off with PATCH first to let them finish.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The connection id. Format `id`. |

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `scope` | `enum` | — | Whose connections: your team’s, or the instance’s (a platform admin only). One of: `team`, `instance`. Default `team`. |

```bash
curl -X DELETE "https://looptake.com/api/v1/providers/4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
    "deleted": true
  }
}
```

### POST /providers/{id}/test

Test a connection with one cheap call. `operationId: post-provider-test`

scope `providers:write` · → 200 · limit 600/300s · free

Calls the provider once with the stored key (a model or key listing, never a generation) and records the result.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The connection id. Format `id`. |

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `scope` | `enum` | — | Whose connections: your team’s, or the instance’s (a platform admin only). One of: `team`, `instance`. Default `team`. |

```bash
curl -X POST "https://looptake.com/api/v1/providers/4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c/test" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
    "ok": true,
    "error": null,
    "checkedAt": "2026-12-13T09:00:00Z"
  }
}
```

### GET /providers/routes

Show the connections a model runs on, in the order they are tried. `operationId: get-provider-routes`

scope `providers:read` · → 200 · limit 600/300s · free

A job runs on the first route that is on. It moves to the next only when the provider is down, throttles, refuses our key, is out of balance or does not serve the model; never when it refuses the input or may already have started the job. `listed: false` means the provider no longer lists the model, so the route is skipped.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `model` | `string` | yes | A model id from GET /models. |
| `scope` | `enum` | — | Whose connections: your team’s, or the instance’s (a platform admin only). One of: `team`, `instance`. Default `team`. |

```bash
curl "https://looptake.com/api/v1/providers/routes?model=bytedance%2Fseedance-2.0" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "model": "vendor/video-b",
    "available": true,
    "routes": [
      {
        "connectionId": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
        "label": "fal",
        "kind": "fal",
        "scope": "team",
        "upstream": "vendor/video-b",
        "enabled": true,
        "listed": true
      }
    ]
  }
}
```

### POST /providers/routes

Set the order a model runs on your connections. `operationId: post-provider-routes`

scope `providers:write` · → 200 · limit 600/300s · free

Replaces the model’s routes on the connections you own, in the order given. `enabled: false` keeps a connection off this model. `upstream` is the provider’s own id for the model, for one the bundled table does not know. Your team’s routes always run before the instance’s.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `scope` | `enum` | — | Whose connections: your team’s, or the instance’s (a platform admin only). One of: `team`, `instance`. Default `team`. |
| `model` | `string` | yes | A model id from GET /models. |
| `routes` | `object[]` | yes | Each `{connectionId, enabled?, upstream?}`, first tried first. |

```bash
curl -X POST "https://looptake.com/api/v1/providers/routes" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "model": "vendor/video-b",
  "routes": [
    {
      "connectionId": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
      "enabled": true
    }
  ]
}'
```

```json
{
  "success": true,
  "data": {
    "model": "vendor/video-b",
    "available": true,
    "routes": [
      {
        "connectionId": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
        "label": "fal",
        "kind": "fal",
        "scope": "team",
        "upstream": "vendor/video-b",
        "enabled": true,
        "listed": true
      }
    ]
  }
}
```

### POST /providers/defaults

Choose the instance’s model for a role. `operationId: post-provider-defaults`

scope `providers:write` · → 200 · limit 600/300s · free

Roles: `chat_quality`, `chat`, `chat_fast`, `image`, `video`, `broll`, `avatar`, `motion_clone`, `speech`, `transcription`, `music`. `model: null` returns the role to the automatic choice: the first preferred model a connection serves. A platform admin only.

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `role` | `enum` | yes | What the model is for. One of: `chat_quality`, `chat`, `chat_fast`, `image`, `video`, `broll`, `avatar`, `motion_clone`, `speech`, `transcription`, `music`. |
| `model` | `string` | — | A model id of the kind the role needs, or a chat model id. Null for the automatic choice. |

```bash
curl -X POST "https://looptake.com/api/v1/providers/defaults" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "role": "speech",
  "model": "vendor/speech-c"
}'
```

```json
{
  "success": true,
  "data": {
    "role": "speech",
    "chosen": "vendor/speech-c",
    "model": "vendor/speech-c"
  }
}
```

### POST /providers/{id}/models

Add a provider’s own model to the catalog. `operationId: post-provider-models`

scope `providers:write` · → 201 · limit 600/300s · free

Runs a model the catalog does not list: a local chat or speech model, or a ComfyUI workflow as an image or video model. Its id is `custom/<slug>`. A ComfyUI model needs `template`: the workflow in API format, where each input goes (`bind`), and the output nodes. `priceUsd` is per unit (image, second, 1,000 characters, minute or track); 0 for a free local model.

**Path**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `id` | `string` | yes | The connection id. Format `id`. |

**Body**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `scope` | `enum` | — | Whose connections: your team’s, or the instance’s (a platform admin only). One of: `team`, `instance`. Default `team`. |
| `slug` | `string` | yes | Lowercase letters, digits, dots, dashes or underscores; the model id is `custom/<slug>`. |
| `name` | `string` | — | The name shown in the app. |
| `kind` | `enum` | yes | What the model makes. One of: `video`, `image`, `edit`, `upscale`, `avatar`, `speech`, `transcription`, `music`. |
| `upstream` | `string` | yes | The provider’s id for the model. |
| `template` | `object` | — | A ComfyUI workflow template: `workflow`, `bind`, `outputs`, `fps`, `framesPlusOne`. |
| `inputs` | `string[]` | — | What it takes: `text`, `first_frame`, `reference`. |
| `aspectRatios` | `string[]` | — | Frame shapes it makes. |
| `durations` | `integer[]` | — | Seconds it makes, for video. |
| `voices` | `string[]` | — | Voice ids, for speech. The first is the default. |
| `priceUsd` | `number` | — | USD per unit. Default 0. |

- A slug another connection uses is 409.

```bash
curl -X POST "https://looptake.com/api/v1/providers/4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c/models" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
  "slug": "flux-local",
  "kind": "image",
  "upstream": "flux-schnell",
  "template": {
    "workflow": {
      "6": {
        "inputs": {
          "text": ""
        }
      },
      "9": {
        "inputs": {}
      }
    },
    "bind": {
      "prompt": [
        "6",
        "inputs",
        "text"
      ]
    },
    "outputs": [
      "9"
    ]
  }
}'
```

```json
{
  "success": true,
  "data": {
    "id": "custom/flux-local",
    "connectionId": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
    "upstream": "flux-schnell"
  }
}
```

### DELETE /providers/models

Remove a model added on one of your connections. `operationId: delete-provider-model`

scope `providers:write` · → 200 · limit 600/300s · free

Runs of it that are queued fail and refund.

**Query**

| Field | Type | Required | Description |
| --- | --- | --- | --- |
| `model` | `string` | yes | The model id, `custom/<slug>`. |
| `scope` | `enum` | — | Whose connections: your team’s, or the instance’s (a platform admin only). One of: `team`, `instance`. Default `team`. |

```bash
curl -X DELETE "https://looptake.com/api/v1/providers/models?model=custom%2Fflux-local" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "id": "custom/flux-local",
    "deleted": true
  }
}
```
