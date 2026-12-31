/**
 * GENERATED FILE — DO NOT EDIT.
 *
 * Source:      apps/web/src/data/api-spec.ts (sha256 9a5bcc7ec3ecd9ad…)
 * Regenerate:  node scripts/generate-registry.mjs
 * Verify:      node scripts/generate-registry.mjs --check
 *
 * A plain-ESM projection of the REST v1 registry, since this package has no dependencies, build
 * step or TypeScript toolchain. If it disagrees with the source, regenerate it.
 */

/** The sha256 of the registry this file was generated from, so `--check` can be exact. */
export const SOURCE_SHA256 = "9a5bcc7ec3ecd9ad9c9f8fe21d6b3a30db6ebf3e6b2f9a25c22ad9cbf6e8bd87";

/** Base URL of the public REST API. Overridable at runtime by LOOPTAKE_API_BASE. */
export const API_BASE = "https://looptake.com/api/v1";

/** The live key prefix. Test keys carry `lt_test_` and reach no platform. */
export const API_KEY_PREFIX = "lt_live_";

/** The `platform` of every account and target, and the one `selectedAccounts` key. */
export const PLATFORM_IDS = [
  "vicevox"
];

/** Every format id the API accepts. */
export const FORMAT_IDS = [
  "walloftext",
  "slideshow",
  "greenscreen",
  "talkinghead",
  "ugc",
  "characterswap",
  "listicle",
  "ranking",
  "askmeanything",
  "splitscreen",
  "grid2x2",
  "fadein",
  "hookdemo",
  "interview",
  "productspokesperson",
  "greenscreenmobile",
  "clonevideo",
  "statvideo"
];

/** The scopes a key can carry, and what each one grants. */
export const SCOPES = [
  {
    "name": "generations:read",
    "grants": "Read suggestions, videos, Lab runs, productions, series, elements and looks, quote a job, and read the trend library."
  },
  {
    "name": "generations:write",
    "grants": "Make videos, Lab runs, productions, series, elements and looks, and write suggestions with their A/B hook variants. Most of these use the plan."
  },
  {
    "name": "posts:read",
    "grants": "List posts, read one with its per-account results, and read the calendar."
  },
  {
    "name": "posts:write",
    "grants": "Create posts, schedule them, and cancel one that has not published yet."
  },
  {
    "name": "usage:read",
    "grants": "Read the plan, this period's usage and the invoices."
  },
  {
    "name": "posts:approve",
    "grants": "Approve or reject a post waiting for review. Not implied by posts:write. Only a signed-in reviewer holds it; an API key cannot.",
    "sessionOnly": true
  },
  {
    "name": "automations:read",
    "grants": "List automations, read one, and list the posts an automation produced."
  },
  {
    "name": "automations:write",
    "grants": "Create, edit, generate, extend, launch, pause, resume and cancel automations."
  },
  {
    "name": "influencers:read",
    "grants": "List AI influencers, read one, and read their rendered videos."
  },
  {
    "name": "influencers:write",
    "grants": "Create AI influencers and render talking-head videos for them. Both use the plan."
  },
  {
    "name": "assets:read",
    "grants": "List the workspace asset library: clips, images, audio and fonts."
  },
  {
    "name": "assets:write",
    "grants": "Add an asset to the library by URL."
  },
  {
    "name": "content:write",
    "grants": "Start a content studio render, read its status, and download the finished media."
  },
  {
    "name": "accounts:read",
    "grants": "List the accounts connected through ViceVox and read the team’s ViceVox connection."
  },
  {
    "name": "accounts:write",
    "grants": "Connect the team to ViceVox with a ViceVox API key. This replaces the team’s connection."
  },
  {
    "name": "workspaces:read",
    "grants": "List workspaces and read one with its brand context."
  },
  {
    "name": "workspaces:write",
    "grants": "Create a workspace and re-derive its brand context from a URL."
  },
  {
    "name": "analytics:read",
    "grants": "Read the performance overview and per-post analytics."
  },
  {
    "name": "webhooks:write",
    "grants": "List, create, edit and delete webhook endpoints. There is no separate read scope."
  },
  {
    "name": "providers:read",
    "grants": "Read the AI providers, the order models run on them, and the default models."
  },
  {
    "name": "providers:write",
    "grants": "Add, change, test and remove AI provider keys, routes and added models. Owners and admins only."
  }
];

/**
 * The ten error types, their statuses, and what a client should do about each.
 *
 * The MCP server preserves `type` verbatim in every tool error, so an agent branches on the
 * same string the HTTP client would.
 */
export const ERROR_TYPES = [
  {
    "type": "invalid_input",
    "status": 400,
    "meaning": "The request body or query failed validation.",
    "recover": "Read `error.message`, fix the field it names, and send the request again. Retrying unchanged will fail identically."
  },
  {
    "type": "unauthorized",
    "status": 401,
    "meaning": "No key, an unreadable key, or a key that is no longer valid.",
    "recover": "Check the Authorization header. The message does not say which part was wrong."
  },
  {
    "type": "forbidden_scope",
    "status": 403,
    "meaning": "The key is valid but does not carry the scope this endpoint requires.",
    "recover": "Issue a key with the scope named in the message. Scopes cannot be added to an existing key."
  },
  {
    "type": "email_unverified",
    "status": 403,
    "meaning": "No owner of the team has verified their email address, so no request that runs a model or a render can start: Lab runs, writers and advisers, generations, Elements made or checked by a model, apps, production stages and takes, influencers and videos. Only on Looptake Cloud; a self-hosted server without mail counts every address as verified.",
    "recover": "The team owner opens the link in the verification email, or sends a new one with POST /api/session/verify-email/resend, then sends the request again. Nothing was reserved."
  },
  {
    "type": "not_found",
    "status": 404,
    "meaning": "No resource with that id inside the team the key belongs to.",
    "recover": "Check the id and the workspace. A resource in another team is a 404."
  },
  {
    "type": "conflict",
    "status": 409,
    "meaning": "The resource is not in a state that allows this call, or an idempotency key was replayed with a different body.",
    "recover": "Read the current state, then retry if the state allows it."
  },
  {
    "type": "usage_limit_reached",
    "status": 402,
    "meaning": "This period's usage cannot cover the job, or, with billing off, a spend cap would be passed. Nothing is reserved and nothing is queued.",
    "recover": "Use your own provider keys, upgrade the plan, or wait for the reset. GET /usage shows the period end. Retrying sooner returns the same error."
  },
  {
    "type": "quota_exceeded",
    "status": 429,
    "meaning": "A team limit is reached: saved posts, automations or content pieces this month, connected accounts or workspaces. The limits are the same for every team.",
    "recover": "Wait for the month to roll over, or free a workspace or account. Retrying sooner returns the same error."
  },
  {
    "type": "rate_limited",
    "status": 429,
    "meaning": "Too many requests in the sliding window for this endpoint group.",
    "recover": "Wait for the number of seconds in `Retry-After`, then retry. `X-RateLimit-Reset` carries the same moment as a timestamp."
  },
  {
    "type": "internal_error",
    "status": 500,
    "meaning": "Something failed on our side.",
    "recover": "Retry with backoff. If the call uses the plan, send the same `Idempotency-Key` so a partial success is not repeated."
  }
];

/** Four sliding-window groups, counted per key. Every window is 300 seconds. */
export const RATE_LIMIT_GROUPS = {
  "generations": {
    "id": "generations",
    "label": "Generations",
    "limit": 10,
    "windowSeconds": 300,
    "applies": "Everything under /generations, each POST that makes or edits a video (/videos, /remix, /clips), GET /trends, and the calls that a language model answers in /lab, /looks and /elements."
  },
  "posts": {
    "id": "posts",
    "label": "Posts",
    "limit": 60,
    "windowSeconds": 300,
    "applies": "Everything under /posts, GET /calendar and POST /productions/{id}/publish."
  },
  "studio": {
    "id": "studio",
    "label": "Content studio",
    "limit": 30,
    "windowSeconds": 300,
    "applies": "Each POST that starts a paid render: /content, /lab/runs, /lab/chains, /apps, the stages and takes of a production, and the sheets and voices of an element."
  },
  "default": {
    "id": "default",
    "label": "Everything else",
    "limit": 600,
    "windowSeconds": 300,
    "applies": "Every other endpoint. The API reference names the limit of each one."
  }
};

/** The three headers every response carries, and the fourth only a 429 carries. */
export const RATE_LIMIT_HEADERS = [
  {
    "name": "X-RateLimit-Limit",
    "meaning": "Requests allowed in the window for this endpoint group."
  },
  {
    "name": "X-RateLimit-Remaining",
    "meaning": "Requests left in the current window."
  },
  {
    "name": "X-RateLimit-Reset",
    "meaning": "Unix seconds at which the window rolls over."
  },
  {
    "name": "Retry-After",
    "meaning": "Seconds to wait. Sent on a 429 only."
  }
];

/** The reading order of the reference: identity first, then the loop, then the extras. */
export const RESOURCES = [
  {
    "id": "me",
    "name": "Identity",
    "blurb": "What this key can do, which team it belongs to, and how much of its plan that team has used."
  },
  {
    "id": "usage",
    "name": "Usage",
    "blurb": "The plan, this period's usage, about how many more of a job fit, and the invoices."
  },
  {
    "id": "workspaces",
    "name": "Workspaces",
    "blurb": "A workspace is a brand. Everything with content in it is workspace-scoped."
  },
  {
    "id": "accounts",
    "name": "Social accounts",
    "blurb": "The team’s ViceVox connection, the accounts connected through it, and whether each can still publish."
  },
  {
    "id": "generations",
    "name": "Generations",
    "blurb": "Suggestions: a caption, a post body, hashtags, a rationale and a deck. Accepting one turns it into content."
  },
  {
    "id": "posts",
    "name": "Posts and calendar",
    "blurb": "Scheduling and publishing through ViceVox, with one result row per account and the analytics that came back."
  },
  {
    "id": "automations",
    "name": "Automations",
    "blurb": "A cadence that fills a calendar. Draft, generate, review, launch, and the posts it produced."
  },
  {
    "id": "influencers",
    "name": "Influencers",
    "blurb": "AI presenters you create once and reuse, and the talking-head videos rendered from them."
  },
  {
    "id": "assets",
    "name": "Assets",
    "blurb": "The workspace library: clips, images, audio and fonts a deck can draw on."
  },
  {
    "id": "content",
    "name": "Content",
    "blurb": "Render status and the finished media for an accepted suggestion or a studio job."
  },
  {
    "id": "studio",
    "name": "Content studio",
    "blurb": "The content studio renders, one endpoint per named render. All accept a job and return 202; none blocks."
  },
  {
    "id": "analytics",
    "name": "Analytics",
    "blurb": "Performance by window, by network and by post, read from ViceVox."
  },
  {
    "id": "trends",
    "name": "Trends",
    "blurb": "The daily trend library: sounds, formats, topics and hashtags on TikTok, Instagram and YouTube."
  },
  {
    "id": "webhooks",
    "name": "Webhooks",
    "blurb": "Five events sent to a URL you own."
  },
  {
    "id": "brand",
    "name": "Brand context",
    "blurb": "Re-read the website and rebuild the brand context every generation is written from."
  },
  {
    "id": "lab",
    "name": "Lab",
    "blurb": "Every image, video and audio model: the catalog, quotes, runs across up to six models, Language swap, Lipsync, Captions, Remix, Face swap, Draft and Finish, the Model Advisor and the Director."
  },
  {
    "id": "looks",
    "name": "Looks",
    "blurb": "Saved styles added to every prompt."
  },
  {
    "id": "elements",
    "name": "Elements",
    "blurb": "Characters, locations, props, products, outfits, voices and styles that any prompt calls with @handle: versions, model sheets, voices, the cast builder and the starter cast."
  },
  {
    "id": "presets",
    "name": "Apps and presets",
    "blurb": "One-click apps and effects that run as a Lab plan, and the camera moves and Director controls any prompt can use."
  },
  {
    "id": "productions",
    "name": "Productions and series",
    "blurb": "A multi-scene video from an idea to a posted render: script, cast, storyboard, shots, sound, edit, render and review, each stage run by the Director and gated by you. A series shares a bible between its episodes."
  },
  {
    "id": "providers",
    "name": "AI providers",
    "blurb": "The providers models run on: your team’s own keys, or the instance’s for a platform admin. Route order, fallback, default models and added models."
  }
];

/**
 * Every endpoint of REST v1, with typed parameters and one example each.
 *
 * `pathParams`, `query` and `body` are arrays of fields: { name, type, required, description,
 * items?, values?, format?, default?, min?, max? }. The JSON Schema for every tool is built from
 * exactly these, which is why an enum added upstream reaches an agent the moment this file is
 * regenerated.
 */
export const ENDPOINTS = [
  {
    "id": "get-me",
    "resource": "me",
    "method": "GET",
    "path": "/me",
    "summary": "Introspect the key.",
    "description": "Returns the key’s team, its plan and this period’s usage, the monthly quotas, default workspace and scopes. Needs no scope, so use it as a health check.",
    "scope": "any",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/me",
      "response": {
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
    },
    "notes": [
      "The key secret is never returned.",
      "team.emailVerified is false until an owner opens the link in the confirmation email. Each call that starts paid work answers 403 email_unverified until then. It is always true on a self-hosted server without billing.",
      "usage is the same summary as GET /usage, without the estimates. With billing off (a self-hosted instance) plan is null and costUsd is what the team's keys spent this month.",
      "quotas.metrics has one row per monthly quota. The quotas are the same for every team. limit and remaining are null when the line is unlimited. These counters decide 429 quota_exceeded."
    ]
  },
  {
    "id": "get-usage",
    "resource": "usage",
    "method": "GET",
    "path": "/usage",
    "summary": "Read the plan and this period’s credits.",
    "description": "Returns the team’s plan, the current period, the credits balance (used, total, left), the parallel-job limit, and the credits of a few jobs with about how many more fit in what is left. With billing off (a self-hosted instance without Stripe) there is no plan and no limit: costUsd is what the team’s own provider keys spent this month.",
    "scope": "usage:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/usage",
      "response": {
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
    },
    "notes": [
      "status is active, canceling (ends at the period end), past_due (the plan stays for 7 days from the first failed payment) or free.",
      "A yearly plan resets its credits each month on the day it started.",
      "prepaidUntil is the end of a plan paid in crypto, which does not renew. It is null on every other plan.",
      "Every job takes credits from one table: its provider price plus a 5.5% payment fee, one credit to the cent, rounded up once per job.",
      "Jobs on the team’s own provider keys use no credits."
    ]
  },
  {
    "id": "get-billing-invoices",
    "resource": "usage",
    "method": "GET",
    "path": "/billing/invoices",
    "summary": "List the invoices.",
    "description": "Lists the team’s Stripe invoices, newest first, with links to each invoice page and PDF, and the receipts of single payments: crypto payments, and top-ups from before plans. Empty with billing off.",
    "scope": "usage:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/billing/invoices",
      "response": {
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
    }
  },
  {
    "id": "get-workspaces",
    "resource": "workspaces",
    "method": "GET",
    "path": "/workspaces",
    "summary": "List the team’s workspaces.",
    "description": "Lists every workspace, archived ones included. `archivedAt` is null on a live workspace. `brandRefreshedAt` is null until the site has been analysed.",
    "scope": "workspaces:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/workspaces",
      "response": {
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
    },
    "notes": [
      "Order: live first, then the default, then oldest first. A key pinned to one workspace sees only that one."
    ]
  },
  {
    "id": "post-workspaces",
    "resource": "workspaces",
    "method": "POST",
    "path": "/workspaces",
    "summary": "Create a workspace.",
    "description": "A `websiteUrl` queues a crawl that builds the brand context. The brand analysis is recorded at the model’s receipt; with the period used up it is skipped. Over the team’s workspace limit is `429 quota_exceeded`.",
    "scope": "workspaces:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "name",
        "type": "string",
        "required": true,
        "description": "Brand name."
      },
      {
        "name": "websiteUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Site to read the brand context from. Queues a crawl."
      },
      {
        "name": "logoUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Overrides the logo found on the site."
      }
    ],
    "example": {
      "path": "/workspaces",
      "body": {
        "name": "Northwind",
        "websiteUrl": "https://northwind.example"
      },
      "response": {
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
    },
    "notes": [
      "Only live workspaces count toward the cap."
    ]
  },
  {
    "id": "get-workspace",
    "resource": "workspaces",
    "method": "GET",
    "path": "/workspaces/{id}",
    "summary": "Read a workspace and its brand context.",
    "description": "Returns the workspace and its brand context: identity, audience, tone, value propositions, content angles, keywords, competitors and palette, with source URLs. An archived workspace returns 200 with `archivedAt` set.",
    "scope": "workspaces:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The workspace id."
      }
    ],
    "example": {
      "path": "/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "response": {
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
    }
  },
  {
    "id": "patch-workspace",
    "resource": "workspaces",
    "method": "PATCH",
    "path": "/workspaces/{id}",
    "summary": "Correct a workspace’s name, handle, site, logo or timezone.",
    "description": "Omitted fields are unchanged. Send `websiteUrl: null` or `logoUrl: null` to clear them; `name`, `slug` and `timezone` cannot be cleared. Changing `websiteUrl` does not re-read the site; call `POST /brand/analyze`. `timezone` defaults to `UTC` and sets how automation posting times are read. An empty body is `400 invalid_input`.",
    "scope": "workspaces:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The workspace id."
      }
    ],
    "body": [
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "The brand’s display name."
      },
      {
        "name": "slug",
        "type": "string",
        "required": false,
        "description": "URL handle, unique in the team. Slugified on save; a taken handle is `400 invalid_input`."
      },
      {
        "name": "websiteUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Brand site. `null` clears it."
      },
      {
        "name": "logoUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Logo URL. `null` clears it."
      },
      {
        "name": "timezone",
        "type": "string",
        "required": false,
        "description": "IANA time zone, for example `Europe/Lisbon`. Schedules in this workspace use it."
      }
    ],
    "example": {
      "path": "/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "body": {
        "name": "Northwind Supply",
        "timezone": "Europe/Lisbon"
      },
      "response": {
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
    },
    "notes": [
      "Changing `websiteUrl` does not update the brand context. Call POST /brand/analyze."
    ]
  },
  {
    "id": "post-workspace-archive",
    "resource": "workspaces",
    "method": "POST",
    "path": "/workspaces/{id}/archive",
    "summary": "Archive a workspace.",
    "description": "Pauses a workspace. Nothing is cancelled, but scheduled posts are withheld at their slot and launched automations stop scheduling runs. A post already publishing is not interrupted. Returns the withheld counts. `POST /workspaces/{id}/restore` resumes the work.",
    "scope": "workspaces:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The workspace id."
      }
    ],
    "example": {
      "path": "/workspaces/d0e2f3a4-5b6c-4d7e-8f90-1a2b3c4d5e6f/archive",
      "response": {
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
    },
    "notes": [
      "Archiving the default workspace is `409` while another workspace is live. Set a new default first with POST /workspaces/{id}/default.",
      "Archiving the last live workspace is allowed. Calls that omit `workspaceId` then return `400 invalid_input`.",
      "An already archived workspace is `409`. Archiving frees a workspace slot.",
      "While archived, these return `409 conflict`: POST /posts, POST /content/{format}, POST /influencers, POST /influencers/{id}/videos, POST /automations and POST /automations/{id}/launch. Reads, cancellations, deletes and suggestion generation still work."
    ]
  },
  {
    "id": "post-workspace-restore",
    "resource": "workspaces",
    "method": "POST",
    "path": "/workspaces/{id}/restore",
    "summary": "Restore an archived workspace.",
    "description": "Un-archives a workspace. Withheld posts whose slot passed are queued to publish now; later posts keep their slot. The workspace does not become the default again.",
    "scope": "workspaces:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The workspace id."
      }
    ],
    "example": {
      "path": "/workspaces/d0e2f3a4-5b6c-4d7e-8f90-1a2b3c4d5e6f/restore",
      "response": {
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
    },
    "notes": [
      "A workspace that is not archived is `409`.",
      "Restoring needs a free workspace slot, else `429 quota_exceeded`.",
      "To resume an automation whose launch was refused while archived, call POST /automations/{id}/launch again."
    ]
  },
  {
    "id": "post-workspace-default",
    "resource": "workspaces",
    "method": "POST",
    "path": "/workspaces/{id}/default",
    "summary": "Set the team’s default workspace.",
    "description": "Requests that omit `workspaceId` use this workspace. One default per team. An archived workspace cannot be the default.",
    "scope": "workspaces:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The workspace id."
      }
    ],
    "example": {
      "path": "/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/default",
      "response": {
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
    },
    "notes": [
      "A key pinned to one workspace gets `403 forbidden_scope`.",
      "An archived workspace is `409`. Restore it first."
    ]
  },
  {
    "id": "get-workspace-brand-kit",
    "resource": "workspaces",
    "method": "GET",
    "path": "/workspaces/{id}/brand-kit",
    "summary": "Read a workspace’s brand kit.",
    "description": "Returns the render style for this workspace: caption colours, font and position, logo, outro card, watermark and voice. With no kit, returns defaults with `null` colours and `updatedAt: null`.",
    "scope": "workspaces:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The workspace id."
      }
    ],
    "example": {
      "path": "/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/brand-kit",
      "response": {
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
    }
  },
  {
    "id": "patch-workspace-brand-kit",
    "resource": "workspaces",
    "method": "PATCH",
    "path": "/workspaces/{id}/brand-kit",
    "summary": "Change a workspace’s brand kit.",
    "description": "Omitted fields are unchanged; `null` clears a field. Applies to renders that start after the change. `logoAssetId` must be a PNG image asset in this workspace. Colours are `#rrggbb`.",
    "scope": "workspaces:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The workspace id."
      }
    ],
    "body": [
      {
        "name": "logoAssetId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "An image asset in this workspace. Used by the outro and the watermark."
      },
      {
        "name": "primaryColor",
        "type": "string",
        "required": false,
        "description": "Brand colour, `#rrggbb`. Fills the outro card."
      },
      {
        "name": "secondaryColor",
        "type": "string",
        "required": false,
        "description": "Second brand colour, `#rrggbb`."
      },
      {
        "name": "textColor",
        "type": "string",
        "required": false,
        "description": "Outro text colour, `#rrggbb`."
      },
      {
        "name": "font",
        "type": "string",
        "required": false,
        "description": "`display`, `body` or `mono`."
      },
      {
        "name": "captions",
        "type": "object",
        "required": false,
        "description": "`preset` (`karaoke` or `block`), `fill`, `stroke`, `highlight` (colours) and `position` (`top`, `middle`, `bottom`)."
      },
      {
        "name": "voiceId",
        "type": "string",
        "required": false,
        "description": "The voice used when a request names none."
      },
      {
        "name": "outro",
        "type": "object",
        "required": false,
        "description": "`{ text, logo }`: a 2 second end card. `null` removes it."
      },
      {
        "name": "watermark",
        "type": "boolean",
        "required": false,
        "description": "Draws the logo, or the workspace name, in the corner."
      }
    ],
    "example": {
      "path": "/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/brand-kit",
      "body": {
        "primaryColor": "#ff0066",
        "captions": {
          "highlight": "#ff0066"
        },
        "watermark": true
      },
      "response": {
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
    },
    "notes": [
      "A colour that is not `#rrggbb`, an unknown font or a logo from another workspace is `400 invalid_input`."
    ]
  },
  {
    "id": "delete-workspace-brand-kit",
    "resource": "workspaces",
    "method": "DELETE",
    "path": "/workspaces/{id}/brand-kit",
    "summary": "Reset a workspace’s brand kit.",
    "description": "Removes the kit, so later renders use the house look.",
    "scope": "workspaces:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The workspace id."
      }
    ],
    "example": {
      "path": "/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c/brand-kit",
      "response": {
        "success": true,
        "data": {
          "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
          "removed": true
        }
      }
    }
  },
  {
    "id": "get-accounts",
    "resource": "accounts",
    "method": "GET",
    "path": "/accounts",
    "summary": "List connected social accounts.",
    "description": "Returns the accounts connected through ViceVox. Each has `platform: \"vicevox\"` and the network in `vicevoxPlatform`. Put their ids under `selectedAccounts.vicevox`. Every account posts with the team’s ViceVox connection (GET /vicevox). Add and disconnect accounts in the web app. Connecting an account again keeps its id.",
    "scope": "accounts:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "ownerType",
        "type": "string",
        "required": false,
        "values": [
          "brand",
          "influencer"
        ],
        "description": "Brand accounts or accounts that belong to an AI influencer."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/accounts",
      "response": {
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
    },
    "notes": [
      "`status` is `connected`, `expired` (Looptake stopped posting to it) or `revoked` (disconnected). Only a `connected` account publishes, and only while the team’s ViceVox connection works.",
      "`lastError` is why Looptake marked the account `expired`. It is `null` while the account is connected."
    ]
  },
  {
    "id": "get-vicevox",
    "resource": "accounts",
    "method": "GET",
    "path": "/vicevox",
    "summary": "Read the team’s ViceVox connection.",
    "description": "Every post goes out through ViceVox, with one connection per team. The team connects in the web app, where a person approves Looptake in ViceVox, or with a ViceVox API key (POST /vicevox/api-key). `connection` is `null` until then. No token is returned.",
    "scope": "accounts:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/vicevox",
      "response": {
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
    },
    "notes": [
      "`method` is `oauth` (approved in ViceVox) or `key` (a pasted ViceVox API key). `status` is `connected` or `needsReconnect`; `message` then says why, for example when the grant was revoked in ViceVox. Nothing posts until the team connects again.",
      "`missingScopes` lists the ViceVox permissions Looptake needs and did not get: `content_read`, `content_write` and `content_publish`.",
      "`oauth.available` is `false` when ViceVox cannot send a person back to this instance (a self-hosted instance on plain http). Use an API key there."
    ]
  },
  {
    "id": "post-vicevox-api-key",
    "resource": "accounts",
    "method": "POST",
    "path": "/vicevox/api-key",
    "summary": "Connect ViceVox with an API key.",
    "description": "Checks the key with ViceVox, then makes it the team’s ViceVox connection and revokes the OAuth grant it replaces. The key needs `content_read`, `content_write` and `content_publish`. Looptake stores the key encrypted. Returns the same shape as GET /vicevox.",
    "scope": "accounts:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "vicevoxKey",
        "type": "string",
        "required": true,
        "description": "A ViceVox API key. It starts with `btk1_`."
      }
    ],
    "example": {
      "path": "/vicevox/api-key",
      "body": {
        "vicevoxKey": "btk1_xxxxxxxxxxx_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
      },
      "response": {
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
    },
    "notes": [
      "A key ViceVox refuses, or one without the permissions to post, is a 400 that says what to fix. The team’s connection stays as it was."
    ]
  },
  {
    "id": "post-generations",
    "resource": "generations",
    "method": "POST",
    "path": "/generations",
    "summary": "Generate suggestions.",
    "description": "Synchronous. Returns finished suggestions, each with caption, platform body, hashtags, hook score, angle and, for a Turbo format, a deck. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up. Rate limited to 10 requests per 300 seconds.",
    "scope": "generations:write",
    "status": 201,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "count",
        "type": "integer",
        "required": false,
        "default": 3,
        "min": 1,
        "max": 10,
        "description": "How many suggestions to return."
      },
      {
        "name": "format",
        "type": "string",
        "required": false,
        "values": [
          "walloftext",
          "slideshow",
          "greenscreen",
          "talkinghead",
          "ugc",
          "characterswap",
          "listicle",
          "ranking",
          "askmeanything",
          "splitscreen",
          "grid2x2",
          "fadein",
          "hookdemo",
          "interview",
          "productspokesperson",
          "greenscreenmobile",
          "clonevideo",
          "statvideo"
        ],
        "description": "Format for every suggestion. Default: a mix chosen from the brand context."
      },
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "description": "Brief for this batch. Required in practice when the workspace has no brand profile."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Writes in this AI influencer’s voice."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Workspace to write for. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/generations",
      "body": {
        "count": 2,
        "format": "walloftext"
      },
      "response": {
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
    },
    "notes": [
      "The deck is returned only by GET /generations/{id}.",
      "A batch of any size counts as one request.",
      "Each suggestion has a brand-safety `review`: `pass`, `flagged` or `withheld`. A withheld suggestion cannot be accepted. The batch always has `count` suggestions."
    ]
  },
  {
    "id": "post-videos",
    "resource": "generations",
    "method": "POST",
    "path": "/videos",
    "summary": "Make a video from one sentence.",
    "description": "Makes a 9:16 video from a prompt; no brand profile needed. Returns at once; poll GET /videos/{id}. The writing model is billed from its receipt. An explicit `walloftext` format without voice reserves nothing more. Other formats reserve usage for an AI still and a music track; voice adds usage per started 15 seconds; `broll` adds usage per cutaway. Unused usage is released when done, and all of it on failure.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "generations",
    "usage": {
      "per": "AI still"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": true,
        "max": 600,
        "description": "The video idea. Up to 600 characters."
      },
      {
        "name": "length",
        "type": "string",
        "required": false,
        "default": "30s",
        "values": [
          "15s",
          "30s",
          "60s"
        ],
        "description": "Target length."
      },
      {
        "name": "format",
        "type": "string",
        "required": false,
        "values": [
          "auto",
          "walloftext",
          "slideshow",
          "greenscreen",
          "listicle",
          "ranking",
          "splitscreen",
          "askmeanything",
          "statvideo",
          "fadein"
        ],
        "description": "Default `auto`: the agent picks."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "description": "Language of the script, voice and captions."
      },
      {
        "name": "voice",
        "type": "string",
        "required": false,
        "description": "A voice id such as `nova`. Left out, no voice-over."
      },
      {
        "name": "count",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "max": 4,
        "description": "How many videos to make from the best hooks."
      },
      {
        "name": "broll",
        "type": "integer",
        "required": false,
        "default": 0,
        "min": 0,
        "max": 2,
        "description": "AI B-roll cutaways per video: 2 to 4 seconds of generated footage behind the text, each under a spoken sentence that describes something filmable. Needs `voice`. Each cutaway uses the plan; one that is not made or not used is released. A script with nothing filmable gets none."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/videos",
      "body": {
        "prompt": "Three mistakes new runners make, and the fix for each",
        "length": "30s"
      },
      "response": {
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
    },
    "notes": [
      "Studio formats such as talking heads use POST /content/{kind}.",
      "With no voice, if the team cannot cover the still and music, the video is made without them and costs only the writing model.",
      "Each output lists its cutaways in `broll`: the time span, the sentence (`text`), the prompt, and `dropped` with the reason when one was not used."
    ]
  },
  {
    "id": "post-remix",
    "resource": "generations",
    "method": "POST",
    "path": "/remix",
    "summary": "Remix a viral video onto your topic.",
    "description": "Reads the public title, caption and author of a TikTok, YouTube or Instagram link, extracts its structure (hook, beats, pacing, format, on-screen text) and makes a new video on your topic with that structure. The source video is not downloaded. Default topic: the workspace brand. Poll GET /videos/{id}; `source.structure` shows what was copied. Uses the plan as POST /videos does: the writing model at its receipt, the still, the music, the voice per started 15 seconds and each B-roll cutaway.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "generations",
    "usage": {
      "per": "AI still"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "url",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Source video: a TikTok, YouTube or Instagram link, or any page with og tags."
      },
      {
        "name": "topic",
        "type": "string",
        "required": false,
        "max": 600,
        "description": "Topic of your video. Default: the workspace brand; required if the workspace has no brand."
      },
      {
        "name": "length",
        "type": "string",
        "required": false,
        "default": "30s",
        "values": [
          "15s",
          "30s",
          "60s"
        ],
        "description": "Target length."
      },
      {
        "name": "format",
        "type": "string",
        "required": false,
        "values": [
          "auto",
          "walloftext",
          "slideshow",
          "greenscreen",
          "listicle",
          "ranking",
          "splitscreen",
          "askmeanything",
          "statvideo",
          "fadein"
        ],
        "description": "Default `auto`: taken from the source structure."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "description": "Language of the script, voice and captions."
      },
      {
        "name": "voice",
        "type": "string",
        "required": false,
        "description": "A voice id such as `nova`. Left out, no voice-over."
      },
      {
        "name": "count",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "max": 4,
        "description": "How many videos to make."
      },
      {
        "name": "broll",
        "type": "integer",
        "required": false,
        "default": 0,
        "min": 0,
        "max": 2,
        "description": "AI B-roll cutaways per video, as for POST /videos. Needs `voice`. Each cutaway uses the plan; one that is not made or not used is released."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/remix",
      "body": {
        "url": "https://www.tiktok.com/@runcoach/video/7412345678901234567",
        "topic": "Meal prep for night-shift nurses"
      },
      "response": {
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
    }
  },
  {
    "id": "post-clips",
    "resource": "generations",
    "method": "POST",
    "path": "/clips",
    "summary": "Cut a long video into shorts.",
    "description": "Cuts a video asset or public media URL into 15 to 60 second 9:16 clips with word-timed captions in your brand kit style. Each clip is a content item with a viral score. Uses the plan per started minute of source, plus the model that picks the moments, at its receipt. The known length is reserved, or up to 60 minutes if unknown; the rest is released. Poll GET /videos/{id}.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "generations",
    "usage": {
      "per": "minute of source video"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "assetId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "A video in the asset library. Send this or `mediaUrl`."
      },
      {
        "name": "mediaUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "A public URL of the video file, up to 200 MB. Send this or `assetId`."
      },
      {
        "name": "count",
        "type": "integer",
        "required": false,
        "default": 3,
        "min": 1,
        "max": 10,
        "description": "How many clips to cut."
      },
      {
        "name": "length",
        "type": "string",
        "required": false,
        "default": "60s",
        "values": [
          "15s",
          "30s",
          "60s"
        ],
        "description": "Maximum clip length. Minimum is 15 seconds."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "description": "Language of the speech, titles and hooks."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/clips",
      "body": {
        "mediaUrl": "https://cdn.example.com/podcast-ep-12.mp4",
        "count": 5
      },
      "response": {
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
    },
    "notes": [
      "Each output carries `startMs`, `endMs`, `title`, `hook`, `viralScore`, `contentId` and `previewUrl`.",
      "A source longer than the reservation fails and the whole reservation is released."
    ]
  },
  {
    "id": "post-videos-bulk",
    "resource": "generations",
    "method": "POST",
    "path": "/videos/bulk",
    "summary": "Make up to 100 videos from a CSV.",
    "description": "Send JSON `{ csv }` or `{ rows }`, a `text/csv` body, or a multipart form with a `file` field. Columns: `prompt` (required), `length`, `format`, `schedule_at`, `accounts`, `voice`, `language`, `made_for_kids`, `broll`. All rows are validated first; one bad row creates nothing and the 400 lists every bad row. A row with `schedule_at` and `accounts` posts when its video is ready. `accounts` takes account ids, network names such as `tiktok`, or `vicevox` for every connected account. `made_for_kids` is sent as `declarations.madeForKids`. Poll GET /videos/bulk/{id}. Each row uses the plan as POST /videos does and reserves its own usage, `broll` included; each video releases what it did not use.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "generations",
    "usage": {
      "per": "AI still"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "csv",
        "type": "string",
        "required": false,
        "description": "The CSV text, with a header row. Send this or `rows`."
      },
      {
        "name": "rows",
        "type": "array",
        "items": "object",
        "required": false,
        "description": "Rows as objects with the same keys as the CSV columns. Send this or `csv`."
      },
      {
        "name": "timezone",
        "type": "string",
        "required": false,
        "format": "timezone",
        "default": "UTC",
        "description": "IANA zone for a `schedule_at` with no offset."
      },
      {
        "name": "validateOnly",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "Validates the rows and creates nothing."
      },
      {
        "name": "broll",
        "type": "integer",
        "required": false,
        "default": 0,
        "min": 0,
        "max": 2,
        "description": "AI B-roll cutaways, as for POST /videos, for each row with a `voice` and no `broll` of its own. A row without a voice gets none. Each cutaway uses the plan."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/videos/bulk",
      "body": {
        "csv": "prompt,length,schedule_at,accounts\n\"Three tips for new runners\",30s,2026-11-02T09:00:00Z,tiktok\n"
      },
      "response": {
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
    },
    "notes": [
      "A row’s `broll` (0 to 2) wins over the batch’s and needs the row’s `voice`; the errors are those of POST /videos."
    ]
  },
  {
    "id": "post-video-edit",
    "resource": "generations",
    "method": "POST",
    "path": "/videos/{id}/edit",
    "summary": "Re-render a video from edited scenes.",
    "description": "Makes a new video from your scenes, in the format of a ready video. Scene 1 is the hook. No AI rewrite. Poll GET /videos/{id} with the new id. Costs as POST /videos; unused usage is released. B-roll cutaways the original already has are reused, not paid for again, where the edit still says their sentence.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "generations",
    "usage": {
      "per": "AI still"
    },
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The video to edit, from POST /videos or POST /remix."
      }
    ],
    "body": [
      {
        "name": "scenes",
        "type": "array",
        "items": "object",
        "required": true,
        "min": 1,
        "max": 12,
        "description": "Objects `{ text }`, 1 to 200 characters each, hook first."
      },
      {
        "name": "outputIndex",
        "type": "integer",
        "required": false,
        "default": 0,
        "min": 0,
        "max": 3,
        "description": "Which output of the video to edit."
      },
      {
        "name": "voice",
        "type": "string",
        "required": false,
        "description": "A voice id. Left out, the original voice; `null`, no voice-over."
      },
      {
        "name": "music",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Adds a music track."
      },
      {
        "name": "broll",
        "type": "integer",
        "required": false,
        "min": 0,
        "max": 2,
        "description": "AI B-roll cutaways, 0 to 2. Needs a voice. Left out, as many as the original asked for, or none when the edit has no voice; `0` removes them."
      }
    ],
    "example": {
      "path": "/videos/3f2b8f4e-6a51-4c55-9d0b-5c0f1b7e2a10/edit",
      "body": {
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
      },
      "response": {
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
    },
    "notes": [
      "The video must be `ready`, else `409`. Clips cannot be edited.",
      "When the format cannot show every scene, each scene gets its own frame.",
      "B-roll is reserved per cutaway. A cutaway of the original whose sentence the new voice-over still says, with the same words, is placed again from the same clip and re-timed to the new voice; it is marked `reused: true` in the output’s `broll`, and its hold goes back. A cutaway whose sentence changed or went, or whose clip the provider no longer keeps, is made again and charged. An edit that keeps the narration pays nothing for B-roll."
    ]
  },
  {
    "id": "get-videos-bulk",
    "resource": "generations",
    "method": "GET",
    "path": "/videos/bulk/{id}",
    "summary": "Read a bulk batch’s progress.",
    "description": "Returns counts by status, average `progress`, `done` (true when every row is `ready` or `failed`), and each row’s status and outputs.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The batch id from POST /videos/bulk."
      }
    ],
    "example": {
      "path": "/videos/bulk/2b4c6d8e-0f1a-4b3c-9d5e-7f8a9b0c1d2e",
      "response": {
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
    }
  },
  {
    "id": "get-generations",
    "resource": "generations",
    "method": "GET",
    "path": "/generations",
    "summary": "List suggestions.",
    "description": "Excludes suggestions owned by an automation; read those with GET /automations/{id}/posts.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "generations",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "query": [
      {
        "name": "status",
        "type": "string",
        "required": false,
        "values": [
          "pending",
          "accepted",
          "scheduled",
          "discarded"
        ],
        "description": "Filters by lifecycle status."
      },
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "One-based page number."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 20,
        "min": 1,
        "max": 100,
        "description": "Items per page."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/generations?status=pending&limit=1",
      "response": {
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
    }
  },
  {
    "id": "get-generation",
    "resource": "generations",
    "method": "GET",
    "path": "/generations/{id}",
    "summary": "Read one suggestion in full.",
    "description": "Adds the rationale, the deck and the full brand-safety review. The deck is the editable render blueprint; an edited deck sent to POST /posts renders as sent. The review has one finding per problem, with the quoted phrase.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "generations",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The suggestion id."
      }
    ],
    "example": {
      "path": "/generations/6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
      "response": {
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
    }
  },
  {
    "id": "post-generation-accept",
    "resource": "generations",
    "method": "POST",
    "path": "/generations/{id}/accept",
    "summary": "Accept a suggestion into content.",
    "description": "Turns a suggestion into a content piece and returns its `contentId` for POST /posts. Counts against the team’s monthly content limit. A Studio format starts rendering.",
    "scope": "generations:write",
    "status": 201,
    "rateLimit": "generations",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The suggestion id."
      }
    ],
    "example": {
      "path": "/generations/6522d1ec-2c11-4d3a-b078-6f6cfe9f217b/accept",
      "response": {
        "success": true,
        "data": {
          "contentId": "c02119cb-ed7a-40ed-87fe-c18edc1fa1a2",
          "generationId": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
          "format": "walloftext",
          "renderStatus": "pending"
        }
      }
    },
    "notes": [
      "Accepting twice returns the same content id.",
      "A withheld suggestion is `409 conflict` and uses no quota. POST /posts with its `suggestionId` is refused the same way."
    ]
  },
  {
    "id": "post-generation-variants",
    "resource": "generations",
    "method": "POST",
    "path": "/generations/{id}/variants",
    "summary": "Create A/B hook variants.",
    "description": "Rewrites only the hook. Angle, deck, format and hashtags are kept. Each variant is a new suggestion with its own id and hook score. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.",
    "scope": "generations:write",
    "status": 201,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The suggestion to vary."
      }
    ],
    "body": [
      {
        "name": "count",
        "type": "integer",
        "required": false,
        "default": 3,
        "min": 2,
        "max": 5,
        "description": "How many variants to write."
      }
    ],
    "example": {
      "path": "/generations/6522d1ec-2c11-4d3a-b078-6f6cfe9f217b/variants",
      "body": {
        "count": 2
      },
      "response": {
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
    }
  },
  {
    "id": "post-posts",
    "resource": "posts",
    "method": "POST",
    "path": "/posts",
    "summary": "Create and schedule a post.",
    "description": "Needs one content source. If more than one is sent, the first in this order wins: `suggestionId`, `contentId`, `deck` with `format`, `videoUrl` or `images`. A `deck`, `videoUrl` or `images` post returns 202 with a `statusUrl` while the media is rendered or fetched.",
    "scope": "posts:write",
    "status": 201,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "suggestionId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Source 1. Accepts the suggestion and posts it."
      },
      {
        "name": "contentId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Source 2. An accepted content piece."
      },
      {
        "name": "deck",
        "type": "object",
        "required": false,
        "description": "Source 3. A render blueprint. Needs `format`. Returns 202."
      },
      {
        "name": "format",
        "type": "string",
        "required": false,
        "values": [
          "walloftext",
          "slideshow",
          "greenscreen",
          "talkinghead",
          "ugc",
          "characterswap",
          "listicle",
          "ranking",
          "askmeanything",
          "splitscreen",
          "grid2x2",
          "fadein",
          "hookdemo",
          "interview",
          "productspokesperson",
          "greenscreenmobile",
          "clonevideo",
          "statvideo"
        ],
        "description": "Required with `deck`, ignored otherwise."
      },
      {
        "name": "videoUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Source 4. A media URL, copied to our storage before publishing. Returns 202."
      },
      {
        "name": "images",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Source 4. Image URLs. Only the first image is published, as a single still; the rest are stored but not sent. Returns 202."
      },
      {
        "name": "thumbnailUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "A cover image, stored and shown in the app. No network receives it. Used only with `videoUrl`."
      },
      {
        "name": "selectedAccounts",
        "type": "object",
        "required": true,
        "description": "Account ids from GET /accounts under the `vicevox` key, for example `{\"vicevox\":[\"…\"]}`. At least one id. Any other key is a 400: connect the account through ViceVox."
      },
      {
        "name": "schedule",
        "type": "string",
        "required": false,
        "values": [
          "asap",
          "scheduled",
          "draft"
        ],
        "default": "asap",
        "description": "`asap` publishes when the render finishes (status `queued`). `scheduled` publishes at `scheduledTime`. `draft` saves it and publishes nothing until POST /posts/{id}/publish; a draft with a `scheduledTime` then goes out at that time."
      },
      {
        "name": "scheduledTime",
        "type": "string",
        "required": false,
        "format": "date-time",
        "description": "ISO 8601, in the future. Required for `scheduled`, optional for `draft`."
      },
      {
        "name": "timezone",
        "type": "string",
        "required": false,
        "format": "timezone",
        "default": "UTC",
        "description": "IANA zone for the schedule, for example Europe/Lisbon."
      },
      {
        "name": "caption",
        "type": "string",
        "required": false,
        "description": "The post text. Caption and hashtags together are at most 5,000 UTF-16 units, 2,200 for TikTok and Instagram accounts."
      },
      {
        "name": "hashtags",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Appended to the caption, each with one leading #. At most 30, 15 for YouTube accounts."
      },
      {
        "name": "perPlatform",
        "type": "object",
        "required": false,
        "description": "`caption`, `hashtags`, `title`, `visibility` and `destination` for every account of the post, under the `vicevox` key, for example `{\"vicevox\":{\"title\":\"…\",\"visibility\":\"private\"}}`. Omitted fields inherit the post’s. Any other key is a 400. `title` goes to YouTube, Pinterest and Reddit. It is at most 300 units, 100 for YouTube and Pinterest accounts, and is never cut; without one, the first caption line is used, cut to 100 units for YouTube and Pinterest. Each value must suit each account’s `vicevoxPlatform`: `visibility` is `public`, `unlisted` or `private` on YouTube, `public`, `followers` or `private` on TikTok, and `public` on Instagram. `destination` is a page, board, channel or community, required on Reddit and Discord."
      },
      {
        "name": "ownerType",
        "type": "string",
        "required": false,
        "values": [
          "brand",
          "influencer"
        ],
        "default": "brand",
        "description": "Whose accounts publish the post."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Required when `ownerType` is `influencer`."
      },
      {
        "name": "tiktokOptions",
        "type": "object",
        "required": false,
        "description": "Options for TikTok accounts: `disableComment`, `disableDuet`, `disableStitch`, or `allowComments`, `allowDuet`, `allowStitch`. Omitted options use the account default."
      },
      {
        "name": "declarations",
        "type": "object",
        "required": false,
        "description": "What the account holder states about the video. ViceVox sends each to the networks that take it: `madeForKids` to YouTube, `aiGenerated` to TikTok and Instagram, `containsSyntheticMedia` to YouTube, `brandedContent` (paid partnership) and `brandOrganic` (own business) to TikTok. None is required. Omitted values are not sent. An unknown key is a 400."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Workspace for the post."
      }
    ],
    "example": {
      "path": "/posts",
      "body": {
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
      },
      "response": {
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
    },
    "notes": [
      "`approvalStatus`: `pending` means a person must release the post; it does not publish at its time. `null` means no approval is needed.",
      "A `deck`, `videoUrl` or `images` post returns 202. Poll `statusUrl` until the status is terminal.",
      "Media URLs are fetched once, at creation. A URL that redirects to a private address, is not a video or image, or is over 200 MB fails the render with the reason on the post.",
      "Each account’s network sets the limits. TikTok takes 3 seconds to 10 minutes in 9:16, 1:1 or 16:9. Instagram takes 3 seconds to 15 minutes in 9:16. YouTube takes up to 3 minutes in 9:16. Other networks take up to 15 minutes in any of the three. A known length or frame outside them is a 400 that names the network; one measured later fails the post before publishing.",
      "An unknown field is a 400.",
      "Honours `Idempotency-Key`. Same key and body replays the response; same key with a different body is 409.",
      "Sixty requests per 300 seconds per key."
    ]
  },
  {
    "id": "post-posts-preview",
    "resource": "posts",
    "method": "POST",
    "path": "/posts/preview",
    "summary": "See what each account would receive, before the post exists.",
    "description": "Takes a `POST /posts` body and returns the publish request ViceVox would get for each selected account: text, title, visibility, destination, TikTok options and declarations. A field ViceVox does not send to the account’s network is `null`. Writes, queues and charges nothing. A caption too long or a video the account’s network would refuse is a `refusal` on that target with a 200 overall. Other errors match `POST /posts`.",
    "scope": "posts:write",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "selectedAccounts",
        "type": "object",
        "required": true,
        "description": "Account ids under `vicevox`, as on `POST /posts`. One target is returned per account."
      },
      {
        "name": "contentId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "A rendered content piece. Its length and aspect ratio are checked; see `measured`."
      },
      {
        "name": "caption",
        "type": "string",
        "required": false,
        "description": "Caption body, trimmed. Empty if not sent."
      },
      {
        "name": "hashtags",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Appended to `bodyText`, each with one leading #."
      },
      {
        "name": "perPlatform",
        "type": "object",
        "required": false,
        "description": "As on `POST /posts`. Each target returns its own `bodyText` and `title`."
      },
      {
        "name": "tiktokOptions",
        "type": "object",
        "required": false,
        "description": "As on `POST /posts`. Returns the values the publisher would send."
      },
      {
        "name": "declarations",
        "type": "object",
        "required": false,
        "description": "As on `POST /posts`. Each target lists the ones its network takes, with null where none was stated."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Workspace of the accounts."
      }
    ],
    "example": {
      "path": "/posts/preview",
      "body": {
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
      },
      "response": {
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
    },
    "notes": [
      "`bodyText` is the caption and hashtags as sent.",
      "`title` is `perPlatform.vicevox.title`, or else the first caption line. It is `null` except on YouTube, Pinterest and Reddit accounts.",
      "`privacy` is `perPlatform.vicevox.visibility`, or `public`.",
      "`interaction` is the TikTok options. It is `null` except on TikTok accounts.",
      "`coverMs` is the frame TikTok and Instagram accounts get as the cover: the poster of a video Looptake rendered. It is `null` for an uploaded video and on other networks.",
      "`declarations` lists the declarations the account’s network takes; see `POST /posts`.",
      "`notSent` lists accepted fields that no network receives: `thumbnailUrl`, and `images[1:]` (only the first image is published).",
      "`measured` is false unless `contentId` names a finished render. Length and shape checks then run at ingest and at publish.",
      "`refusal` is the reason a target will not publish. Other targets still publish.",
      "An unknown field is a 400.",
      "Sixty requests per 300 seconds per key, shared with the rest of `/posts`."
    ]
  },
  {
    "id": "post-posts-import",
    "resource": "posts",
    "method": "POST",
    "path": "/posts/import",
    "summary": "Turn a spreadsheet into a calendar, all of it or none of it.",
    "description": "One CSV, up to 100 rows, in one transaction. Columns: `caption` and `videoUrl` (required in every row), and optional `scheduledTime` and `hashtags`, in any order. An unknown column is a 400. All rows are validated first; one bad row imports nothing and the 400 lists every bad row. Posts are saved as drafts unless `schedule` is `scheduled`.",
    "scope": "posts:write",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "csv",
        "type": "string",
        "required": true,
        "description": "CSV text with a header row. The ceiling is 512 KB maximum; a larger body is a 400."
      },
      {
        "name": "selectedAccounts",
        "type": "object",
        "required": true,
        "description": "Account ids under `vicevox`, as on `POST /posts`. Applies to every row."
      },
      {
        "name": "schedule",
        "type": "string",
        "required": false,
        "values": [
          "draft",
          "scheduled"
        ],
        "default": "draft",
        "description": "`draft` (default) saves every post as a draft; publish each with POST /posts/{id}/publish. `scheduled` publishes each row at its `scheduledTime`, which every row then needs. No `asap`."
      },
      {
        "name": "timezone",
        "type": "string",
        "required": false,
        "format": "timezone",
        "description": "IANA zone for the file’s times and the stored posts. Required when the file has a `scheduledTime` column. A full ISO 8601 time with an offset uses its own offset. With no `scheduledTime` column, the workspace zone is used."
      },
      {
        "name": "declarations",
        "type": "object",
        "required": false,
        "description": "As on `POST /posts`, one value for the whole file."
      },
      {
        "name": "validateOnly",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "Validates the file and writes nothing. Each entry has its line and resolved UTC `scheduledTime`; `imported` is 0 and no entry has an `id`. Use it to check the time zone."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Workspace for the posts. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/posts/import",
      "body": {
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
      },
      "response": {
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
    },
    "notes": [
      "The whole file is written in one transaction, or nothing is.",
      "A rejected file returns `400 invalid_input`. `message` has a header line, then one `line {n}: {reason}` line per bad row in file order. `{n}` counts physical lines from 1. File content is never echoed.",
      "A duplicated column heading is a 400. `hashtags` may be separated by spaces or commas.",
      "Each video URL is fetched after commit with the same checks and 200 MB limit as `POST /posts`. A bad URL fails only that post’s render.",
      "At most 100 rows; more is a 400.",
      "A file with no data rows, or an empty `csv`, is a 400.",
      "Honours `Idempotency-Key`. Use it: this is the slowest call, so a retry after a timeout is likely.",
      "Sixty requests per 300 seconds per key, shared with the rest of `/posts`."
    ]
  },
  {
    "id": "get-posts",
    "resource": "posts",
    "method": "GET",
    "path": "/posts",
    "summary": "List posts.",
    "description": "Newest scheduled time first. `from` and `to` filter on the scheduled time. Each row has `influencerId`, or null for the brand.",
    "scope": "posts:read",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "query": [
      {
        "name": "status",
        "type": "string",
        "required": false,
        "values": [
          "draft",
          "queued",
          "scheduled",
          "publishing",
          "posted",
          "partial",
          "failed",
          "cancelled"
        ],
        "description": "Filters by status. `draft` is saved and never auto-published; `queued` publishes when its render finishes."
      },
      {
        "name": "approval",
        "type": "string",
        "required": false,
        "values": [
          "pending",
          "rejected",
          "none"
        ],
        "description": "Filters by approval state: `pending` (waiting for review), `rejected` (can be re-opened) or `none` (no approval needed). Independent of `status`."
      },
      {
        "name": "automationId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Only posts produced by one automation."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Only posts published as this AI influencer. Deleting the influencer clears this link on its posts, so list them first."
      },
      {
        "name": "from",
        "type": "string",
        "required": false,
        "format": "date-time",
        "description": "Inclusive lower bound on the scheduled time."
      },
      {
        "name": "to",
        "type": "string",
        "required": false,
        "format": "date-time",
        "description": "Exclusive upper bound on the scheduled time."
      },
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "One-based page number."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 20,
        "min": 1,
        "max": 100,
        "description": "Items per page."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/posts?approval=pending&limit=1",
      "response": {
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
    },
    "notes": [
      "`approvalStatus` is the verdict only; `GET /posts/{id}` has the full record. `null` means no approval is needed.",
      "An unknown `approval` value is `400 invalid_input`."
    ]
  },
  {
    "id": "get-post",
    "resource": "posts",
    "method": "GET",
    "path": "/posts/{id}",
    "summary": "Read a post with its per-account results.",
    "description": "Returns one target per account, each with its network, handle, status, post id, URL, error and analytics. `partial` means some targets published and some did not.",
    "scope": "posts:read",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The post id."
      }
    ],
    "example": {
      "path": "/posts/973821cf-5cc7-44f7-8795-e68da31c59ef",
      "response": {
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
    },
    "notes": [
      "One short link is made per network, so clicks are counted per network. Links redirect with 302.",
      "Terminal statuses: `posted`, `partial`, `failed` and `cancelled`, and `renderStatus` `failed`.",
      "Analytics refresh on a schedule; see `fetchedAt`."
    ]
  },
  {
    "id": "patch-post",
    "resource": "posts",
    "method": "PATCH",
    "path": "/posts/{id}",
    "summary": "Edit a post’s text or declarations before it publishes.",
    "description": "Edits the caption, hashtags, `perPlatform` text or declarations and keeps the post id. Allowed while the post is `draft`, `queued` or `scheduled` and no target has started; otherwise 409.",
    "scope": "posts:write",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The post id."
      }
    ],
    "body": [
      {
        "name": "caption",
        "type": "string",
        "required": false,
        "description": "New caption. Omit to keep; `\"\"` clears it. Checked, with the hashtags, against the limits of each account’s network, as on `POST /posts`."
      },
      {
        "name": "hashtags",
        "type": "array",
        "required": false,
        "description": "Replaces the hashtag list. Omit to keep; `[]` clears it. Counts toward the caption limit."
      },
      {
        "name": "perPlatform",
        "type": "object",
        "required": false,
        "description": "As on `POST /posts`. Replaces the whole `vicevox` object: omitted fields revert to the post’s, and `{}` clears it. Omit the field to keep it. Send back fields you want to keep, including `visibility` and `destination`. A change re-opens an approved post."
      },
      {
        "name": "declarations",
        "type": "object",
        "required": false,
        "description": "As on `POST /posts`. Replaces the whole object: an omitted key becomes not stated. Omit the field to keep it. A change re-opens an approved post."
      }
    ],
    "example": {
      "path": "/posts/973821cf-5cc7-44f7-8795-e68da31c59ef",
      "body": {
        "caption": "The maths nobody runs before they run out of stock."
      },
      "response": {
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
    },
    "notes": [
      "A body with none of the four fields is 400 `invalid_input`. All four replace; none merge.",
      "Editing an `approved` post sets it back to `pending` until approved again. Sending the same values changes nothing.",
      "A `pending` or `rejected` post keeps its state.",
      "An edit during upload is refused; the published text is always the stored text.",
      "Does not change the time (use POST /posts/{id}/reschedule), the accounts or the video.",
      "To fix declarations from a launched automation, edit each post here.",
      "A post that is `publishing`, `posted`, `partial`, `failed` or `cancelled` is 409 `conflict`.",
      "An unknown field is a 400."
    ]
  },
  {
    "id": "delete-post",
    "resource": "posts",
    "method": "DELETE",
    "path": "/posts/{id}",
    "summary": "Cancel a scheduled post.",
    "description": "Allowed while the post is `draft`, `queued` or `scheduled` and no target has started; otherwise 409.",
    "scope": "posts:write",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The post id."
      }
    ],
    "example": {
      "path": "/posts/973821cf-5cc7-44f7-8795-e68da31c59ef",
      "response": {
        "success": true,
        "data": {
          "id": "973821cf-5cc7-44f7-8795-e68da31c59ef",
          "status": "cancelled",
          "cancelledAt": "2026-08-12T11:20:44Z"
        }
      }
    },
    "notes": [
      "The content piece is kept and can be scheduled again."
    ]
  },
  {
    "id": "post-post-approve",
    "resource": "posts",
    "method": "POST",
    "path": "/posts/{id}/approve",
    "summary": "Approve a post that is waiting for review.",
    "description": "Approves a `pending` post and queues it at once, so a post approved after its slot still publishes. Needs `posts:approve`. To stop an approved post, use `DELETE /posts/{id}`. `POST /posts/{id}/reschedule` and text edits with `PATCH /posts/{id}` set it back to `pending`.",
    "scope": "posts:approve",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The post id."
      }
    ],
    "body": [
      {
        "name": "reason",
        "type": "string",
        "required": false,
        "description": "Note on the decision, shown to the scheduler. Up to 500 characters. Not carried over from an earlier decision. `\"\"` clears it."
      }
    ],
    "example": {
      "path": "/posts/973821cf-5cc7-44f7-8795-e68da31c59ef/approve",
      "body": {
        "reason": "Checked the claim in line two against the pricing page."
      },
      "response": {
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
    },
    "notes": [
      "API keys get 403 `forbidden_scope`. Only a signed-in member with `posts:approve`, or an external reviewer link, can decide.",
      "A post with `approval: null` is 409 `conflict`.",
      "A post already publishing or published is 409. A `rejected` post is 409; re-open it with `POST /posts/{id}/reject` first."
    ]
  },
  {
    "id": "post-post-reject",
    "resource": "posts",
    "method": "POST",
    "path": "/posts/{id}/reject",
    "summary": "Reject a pending post, or re-open a rejected one.",
    "description": "Rejects a `pending` post; it keeps its slot but never publishes. On a `rejected` post, it re-opens it to `pending`. A rejected post cannot be approved directly.",
    "scope": "posts:approve",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The post id."
      }
    ],
    "body": [
      {
        "name": "reason",
        "type": "string",
        "required": false,
        "description": "Reason shown to the author. Up to 500 characters. On a re-open, omitting it keeps the old reason. `\"\"` clears it."
      }
    ],
    "example": {
      "path": "/posts/973821cf-5cc7-44f7-8795-e68da31c59ef/reject",
      "body": {
        "reason": "The claim in line two is not one we can make."
      },
      "response": {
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
    },
    "notes": [
      "API keys get 403 `forbidden_scope`.",
      "A second call on a rejected post returns `\"status\": \"pending\"`.",
      "A rejected post keeps its calendar slot and is skipped at publish time."
    ]
  },
  {
    "id": "post-post-reschedule",
    "resource": "posts",
    "method": "POST",
    "path": "/posts/{id}/reschedule",
    "summary": "Move a scheduled post to a different time.",
    "description": "Changes the publish time and keeps the post id. Allowed while the post is `draft`, `queued` or `scheduled`; otherwise 409.",
    "scope": "posts:write",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The post id."
      }
    ],
    "body": [
      {
        "name": "scheduledTime",
        "type": "string",
        "required": true,
        "format": "date-time",
        "description": "New time, ISO 8601. Must be in the future."
      },
      {
        "name": "timezone",
        "type": "string",
        "required": false,
        "description": "IANA zone, for example `Europe/Lisbon`. Default: the post’s current zone."
      }
    ],
    "example": {
      "path": "/posts/973821cf-5cc7-44f7-8795-e68da31c59ef/reschedule",
      "body": {
        "scheduledTime": "2026-09-04T09:00:00Z",
        "timezone": "Europe/Lisbon"
      },
      "response": {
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
    },
    "notes": [
      "Moving an `approved` post sets it back to `pending` until approved again. `note` records the move.",
      "A `pending` or `rejected` post keeps its state.",
      "A `queued` (`asap`) post becomes `scheduled`.",
      "A `draft` stays a draft. `POST /posts/{id}/publish` releases it at the new time.",
      "A post that is `publishing`, `posted`, `partial`, `failed` or `cancelled` is 409 `conflict`."
    ]
  },
  {
    "id": "post-post-publish",
    "resource": "posts",
    "method": "POST",
    "path": "/posts/{id}/publish",
    "summary": "Release a draft.",
    "description": "Releases a draft. Takes no body. A draft with a `scheduledTime` becomes `scheduled`; one without becomes `queued` and publishes when its render finishes. Drafts are released only by this call.",
    "scope": "posts:write",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The post id."
      }
    ],
    "example": {
      "path": "/posts/973821cf-5cc7-44f7-8795-e68da31c59ef/publish",
      "body": {},
      "response": {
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
    },
    "notes": [
      "Needs `posts:write`. In a workspace that requires approval the post becomes `pending`; check `approval` in the response.",
      "A post that is not a draft is 409 `conflict`, so a second call is safe.",
      "A draft still rendering publishes when its render finishes."
    ]
  },
  {
    "id": "get-calendar",
    "resource": "posts",
    "method": "GET",
    "path": "/calendar",
    "summary": "Read the schedule as days.",
    "description": "Returns posts grouped by local day in the workspace time zone.",
    "scope": "posts:read",
    "status": 200,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "from",
        "type": "string",
        "required": true,
        "format": "date",
        "description": "First day, inclusive. ISO date."
      },
      {
        "name": "to",
        "type": "string",
        "required": true,
        "format": "date",
        "description": "Last day, inclusive. ISO date."
      },
      {
        "name": "status",
        "type": "string",
        "required": false,
        "values": [
          "draft",
          "queued",
          "scheduled",
          "publishing",
          "posted",
          "partial",
          "failed",
          "cancelled"
        ],
        "description": "Filters the posts inside each day."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/calendar?from=2026-09-01&to=2026-09-02",
      "response": {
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
    },
    "notes": [
      "`from` and `to` are required.",
      "Each entry has `id`, `caption`, `thumbnailUrl`, `scheduledTime`, `status`, `approvalStatus` (`null` if no approval is needed) and `targets`, as on `GET /posts`. Use `GET /posts/{id}` for details."
    ]
  },
  {
    "id": "post-automations",
    "resource": "automations",
    "method": "POST",
    "path": "/automations",
    "summary": "Create an automation.",
    "description": "Creates an automation (a cadence and target accounts) in `draft`. Nothing is generated until generate, and nothing publishes until launch. An unknown field is a 400.",
    "scope": "automations:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "name",
        "type": "string",
        "required": true,
        "description": "Name shown in the app and the ledger."
      },
      {
        "name": "cadence",
        "type": "object",
        "required": false,
        "description": "postsPerDay, days, startDate, times[] and timezone. Default: one post a day for seven days from tomorrow."
      },
      {
        "name": "selectedAccounts",
        "type": "object",
        "required": false,
        "description": "Account ids under `vicevox`, as on POST /posts. Any other key is a 400."
      },
      {
        "name": "settings",
        "type": "object",
        "required": false,
        "description": "Format mix, prompt and caption settings for every post."
      },
      {
        "name": "ownerType",
        "type": "string",
        "required": false,
        "values": [
          "brand",
          "influencer"
        ],
        "default": "brand",
        "description": "Whose accounts publish the posts."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Required when `ownerType` is `influencer`."
      },
      {
        "name": "tiktokOptions",
        "type": "object",
        "required": false,
        "description": "TikTok options for every post, as on POST /posts."
      },
      {
        "name": "declarations",
        "type": "object",
        "required": false,
        "description": "Declarations for every post in the run, as on `POST /posts`. Editable only while the run is a draft; later, edit each post with `PATCH /posts/{id}`."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Workspace for the run. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/automations",
      "body": {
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
      },
      "response": {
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
    }
  },
  {
    "id": "get-automations",
    "resource": "automations",
    "method": "GET",
    "path": "/automations",
    "summary": "List automations.",
    "description": "Lists automations with status and cadence. Next allowed calls: `draft` generate; `review` launch; `launched` extend, pause or cancel; `paused` resume or cancel.",
    "scope": "automations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "query": [
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "One-based page number."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 20,
        "min": 1,
        "max": 100,
        "description": "Items per page."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/automations?limit=1",
      "response": {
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
    }
  },
  {
    "id": "get-automation",
    "resource": "automations",
    "method": "GET",
    "path": "/automations/{id}",
    "summary": "Read one automation.",
    "description": "Adds settings, accounts, post counts and all five `declarations`. Unstated declarations are `null`.",
    "scope": "automations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The automation id."
      }
    ],
    "example": {
      "path": "/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f",
      "response": {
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
    }
  },
  {
    "id": "patch-automation",
    "resource": "automations",
    "method": "PATCH",
    "path": "/automations/{id}",
    "summary": "Edit a draft automation.",
    "description": "Allowed only in `draft`; otherwise 409. Fields replace their stored objects. An unknown field is a 400.",
    "scope": "automations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The automation id."
      }
    ],
    "body": [
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Rename the run."
      },
      {
        "name": "cadence",
        "type": "object",
        "required": false,
        "description": "Replaces the cadence object."
      },
      {
        "name": "selectedAccounts",
        "type": "object",
        "required": false,
        "description": "Replaces the target set. Account ids under `vicevox`."
      },
      {
        "name": "settings",
        "type": "object",
        "required": false,
        "description": "Replaces the settings object."
      },
      {
        "name": "tiktokOptions",
        "type": "object",
        "required": false,
        "description": "Replaces the TikTok options object."
      },
      {
        "name": "declarations",
        "type": "object",
        "required": false,
        "description": "Replaces the declarations object. Omit to keep."
      },
      {
        "name": "ownerType",
        "type": "string",
        "required": false,
        "values": [
          "brand",
          "influencer"
        ],
        "description": "Replaces the owner, with `influencerId`. Omit to keep."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Required when `ownerType` is `influencer`. Needs `ownerType`."
      }
    ],
    "example": {
      "path": "/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f",
      "body": {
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
      },
      "response": {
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
    },
    "notes": [
      "Any status other than `draft` returns 409 `conflict`."
    ]
  },
  {
    "id": "post-automation-generate",
    "resource": "automations",
    "method": "POST",
    "path": "/automations/{id}/generate",
    "summary": "Fill the automation with posts.",
    "description": "Writes one suggestion per cadence slot and moves the automation from `generating` to `review`. Publishes nothing. Poll GET /automations/{id}.",
    "scope": "automations:write",
    "status": 202,
    "rateLimit": "default",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The automation id."
      }
    ],
    "example": {
      "path": "/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/generate",
      "response": {
        "success": true,
        "data": {
          "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
          "status": "generating",
          "slots": 30,
          "statusUrl": "https://looptake.com/api/v1/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f"
        }
      }
    },
    "notes": [
      "Terminal statuses: `review`, or `cancelled`."
    ]
  },
  {
    "id": "post-automation-extend",
    "resource": "automations",
    "method": "POST",
    "path": "/automations/{id}/extend",
    "summary": "Add days to a running automation.",
    "description": "Adds days after the last day and generates the new slots at the same cadence.",
    "scope": "automations:write",
    "status": 202,
    "rateLimit": "default",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The automation id."
      }
    ],
    "body": [
      {
        "name": "days",
        "type": "integer",
        "required": true,
        "min": 1,
        "description": "How many days to add after the current last day."
      }
    ],
    "example": {
      "path": "/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/extend",
      "body": {
        "days": 14
      },
      "response": {
        "success": true,
        "data": {
          "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
          "status": "generating",
          "days": 44,
          "addedSlots": 14
        }
      }
    }
  },
  {
    "id": "post-automation-launch",
    "resource": "automations",
    "method": "POST",
    "path": "/automations/{id}/launch",
    "summary": "Launch a reviewed automation.",
    "description": "Schedules every generated post and moves the run to `launched`. Honours `Idempotency-Key`.",
    "scope": "automations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The automation id."
      }
    ],
    "example": {
      "path": "/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/launch",
      "response": {
        "success": true,
        "data": {
          "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
          "status": "launched",
          "scheduled": 30,
          "firstPostAt": "2026-09-01T15:00:00Z"
        }
      }
    },
    "notes": [
      "Only from `review`; otherwise 409 `conflict`."
    ]
  },
  {
    "id": "post-automation-pause",
    "resource": "automations",
    "method": "POST",
    "path": "/automations/{id}/pause",
    "summary": "Hold a launched automation.",
    "description": "Pauses a launched run. Posts keep their slots and are withheld at publish time. Resume shifts the remaining posts by the pause length.",
    "scope": "automations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The automation id."
      }
    ],
    "example": {
      "path": "/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/pause",
      "response": {
        "success": true,
        "data": {
          "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
          "status": "paused",
          "heldPosts": 22,
          "pausedAt": "2026-09-08T11:04:00Z"
        }
      }
    },
    "notes": [
      "Only from `launched`; otherwise 409.",
      "Allowed in an archived workspace."
    ]
  },
  {
    "id": "post-automation-resume",
    "resource": "automations",
    "method": "POST",
    "path": "/automations/{id}/resume",
    "summary": "Give a held automation back.",
    "description": "Shifts every waiting post later by the pause length, keeping the spacing, and sets the run to `launched`. `heldForSeconds` is the shift.",
    "scope": "automations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The automation id."
      }
    ],
    "example": {
      "path": "/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/resume",
      "response": {
        "success": true,
        "data": {
          "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
          "status": "launched",
          "resumedPosts": 22,
          "heldForSeconds": 604800,
          "firstPostAt": "2026-09-16T15:00:00Z"
        }
      }
    },
    "notes": [
      "Only from `paused`; otherwise 409. Two concurrent resumes shift once.",
      "409 while the workspace is archived.",
      "409 if the run’s influencer has withdrawn consent."
    ]
  },
  {
    "id": "post-automation-cancel",
    "resource": "automations",
    "method": "POST",
    "path": "/automations/{id}/cancel",
    "summary": "Cancel an automation.",
    "description": "Cancels the run and its unpublished posts. Published posts are not removed.",
    "scope": "automations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The automation id."
      }
    ],
    "example": {
      "path": "/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/cancel",
      "response": {
        "success": true,
        "data": {
          "id": "4ecde50a-7af3-43b9-b66e-a36422c7e51f",
          "status": "cancelled",
          "cancelledPosts": 28,
          "keptPosts": 2
        }
      }
    }
  },
  {
    "id": "get-automation-posts",
    "resource": "automations",
    "method": "GET",
    "path": "/automations/{id}/posts",
    "summary": "List the posts an automation produced.",
    "description": "Lists the run’s posts: the review queue in `review`, the history after launch. These posts are not in GET /generations.",
    "scope": "automations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The automation id."
      }
    ],
    "query": [
      {
        "name": "status",
        "type": "string",
        "required": false,
        "values": [
          "draft",
          "queued",
          "scheduled",
          "publishing",
          "posted",
          "partial",
          "failed",
          "cancelled"
        ],
        "description": "Filters by status. `draft` is saved and never auto-published; `queued` publishes when its render finishes."
      },
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "One-based page number."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 20,
        "min": 1,
        "max": 100,
        "description": "Items per page."
      }
    ],
    "example": {
      "path": "/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/posts?limit=1",
      "response": {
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
    }
  },
  {
    "id": "get-influencers",
    "resource": "influencers",
    "method": "GET",
    "path": "/influencers",
    "summary": "List AI influencers.",
    "description": "Lists the workspace’s influencers with their attributes and voice. A team may hold up to 200.",
    "scope": "influencers:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "query": [
      {
        "name": "search",
        "type": "string",
        "required": false,
        "description": "Matches name, description and tags."
      },
      {
        "name": "niche",
        "type": "string",
        "required": false,
        "description": "Filters to one niche."
      },
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "One-based page number."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 20,
        "min": 1,
        "max": 100,
        "description": "Items per page."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/influencers?niche=retail&limit=1",
      "response": {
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
    }
  },
  {
    "id": "post-influencers",
    "resource": "influencers",
    "method": "POST",
    "path": "/influencers",
    "summary": "Create an AI influencer.",
    "description": "Creates a reusable influencer from a reference image and renders a preview. Uses the plan. Omitted `subject` means `real_person`, which needs a `consent` block (lodge the release with POST /influencers/consent-artefacts first), else 400 with no charge. Send `subject: \"synthetic\"` for an invented character.",
    "scope": "influencers:write",
    "status": 201,
    "rateLimit": "default",
    "usage": {
      "per": "influencer"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "name",
        "type": "string",
        "required": true,
        "description": "Character name."
      },
      {
        "name": "imageUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Reference portrait used for every render."
      },
      {
        "name": "subject",
        "type": "string",
        "required": false,
        "values": [
          "synthetic",
          "real_person"
        ],
        "description": "`synthetic` for an invented character, `real_person` for a real human. Default `real_person`, which needs `consent`. Any other value is 400."
      },
      {
        "name": "consent",
        "type": "object",
        "required": false,
        "description": "Required for `real_person`; not allowed for `synthetic`. `{ statement, subjectName?, artefact: { id, filename, kind } }` with the artefact from POST /influencers/consent-artefacts."
      },
      {
        "name": "description",
        "type": "string",
        "required": false,
        "description": "Who they are. Used in their scripts."
      },
      {
        "name": "niche",
        "type": "string",
        "required": false,
        "description": "Topic they speak about."
      },
      {
        "name": "gender",
        "type": "string",
        "required": false,
        "description": "Presented gender. Used to pick the voice."
      },
      {
        "name": "age",
        "type": "integer",
        "required": false,
        "description": "Apparent age in years."
      },
      {
        "name": "ethnicity",
        "type": "string",
        "required": false,
        "description": "Apparent ethnicity. Keeps renders consistent."
      },
      {
        "name": "tags",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Your labels. Matched by `search`."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Workspace for the influencer. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/influencers",
      "body": {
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
      },
      "response": {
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
    },
    "notes": [
      "Uses the plan; released if the preview fails.",
      "No `subject` and no `consent` is 400 `invalid_input`, with no charge.",
      "`consent.artefact` must be an uploaded object; its SHA-256 is recorded. A missing upload is refused.",
      "`consentStatus` is `attested` (real person), `not_required` (synthetic) or `null` (older rows). An attestation is not verified with the subject."
    ]
  },
  {
    "id": "post-influencer-consent-artefact",
    "resource": "influencers",
    "method": "POST",
    "path": "/influencers/consent-artefacts",
    "summary": "Get an upload URL for a release or a recorded statement.",
    "description": "Returns a presigned `PUT` URL for a consent document. Upload it, then pass `artefactId` in the `consent` block of POST /influencers or POST /influencers/{id}/consent. Free. The upload must be exactly `bytes` long.",
    "scope": "influencers:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "kind",
        "type": "string",
        "required": true,
        "values": [
          "written_release",
          "recorded_statement"
        ],
        "description": "`written_release`: pdf, png, jpg, jpeg or webp. `recorded_statement`: mp4, webm, mov, m4a, mp3 or wav."
      },
      {
        "name": "filename",
        "type": "string",
        "required": true,
        "description": "File name with extension: letters, digits, `.`, `_` and `-` only. The extension must match `kind`."
      },
      {
        "name": "bytes",
        "type": "integer",
        "required": true,
        "min": 1,
        "max": 33554432,
        "description": "Exact file size in bytes, up to 33,554,432 (32 MiB)."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Workspace of the influencer. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/influencers/consent-artefacts",
      "body": {
        "kind": "written_release",
        "filename": "release.pdf",
        "bytes": 184320
      },
      "response": {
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
    },
    "notes": [
      "The URL expires after 30 minutes.",
      "Up to 32 MiB (33,554,432 bytes).",
      "The document is kept permanently, cannot be deleted and has no public URL."
    ]
  },
  {
    "id": "post-influencer-consent",
    "resource": "influencers",
    "method": "POST",
    "path": "/influencers/{id}/consent",
    "summary": "Attest, withdraw or refuse consent for a likeness.",
    "description": "Appends a consent decision. `attest` needs a statement and an artefact; `withdraw` and `refuse` need only a statement. After a withdrawal or refusal, new videos, studio renders with `influencerId`, posts as the influencer, and creating or launching its automations return 409. Consent can be attested again later.",
    "scope": "influencers:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The influencer id."
      }
    ],
    "body": [
      {
        "name": "action",
        "type": "string",
        "required": true,
        "values": [
          "attest",
          "withdraw",
          "refuse"
        ],
        "description": "`attest`: a release is held. `withdraw`: consent is taken back. `refuse`: the subject said no."
      },
      {
        "name": "statement",
        "type": "string",
        "required": true,
        "description": "What was agreed, withdrawn or refused, for example licence period and territory. Up to 2,000 characters."
      },
      {
        "name": "subjectName",
        "type": "string",
        "required": false,
        "description": "Who the subject is. Up to 120 characters."
      },
      {
        "name": "artefact",
        "type": "object",
        "required": false,
        "description": "`{ id, filename, kind }` from POST /influencers/consent-artefacts, after upload. Required for `attest`, optional otherwise. An unverifiable artefact is 400 and nothing is recorded."
      }
    ],
    "example": {
      "path": "/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4/consent",
      "body": {
        "action": "withdraw",
        "subjectName": "Mara Okonkwo",
        "statement": "The subject withdrew their consent by email on 12 August."
      },
      "response": {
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
    },
    "notes": [
      "An artefact sent with `withdraw` or `refuse` is verified and stored like an attestation’s.",
      "If the artefact cannot be verified, resend without `artefact` to record the withdrawal at once.",
      "`runningAutomations` lists launched runs that keep publishing. Cancel each with POST /automations/{id}/cancel.",
      "Published media stays live and keeps the influencer link.",
      "The history is in GET /influencers/{id} `consentRecords` and the audit log."
    ]
  },
  {
    "id": "get-influencer",
    "resource": "influencers",
    "method": "GET",
    "path": "/influencers/{id}",
    "summary": "Read one influencer.",
    "description": "Returns the influencer with its voice, accounts and full consent history.",
    "scope": "influencers:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The influencer id."
      }
    ],
    "example": {
      "path": "/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4",
      "response": {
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
    },
    "notes": [
      "`consentPermitsRender` is false only after a `withdrawn` or `refused` record. `consentStatus` `null` (older rows) still renders.",
      "`consentRecords` is append-only, newest first; `consentRecords[0]` is in force. Artefacts show key, size and SHA-256, never a URL.",
      "The list does not include `consentRecords`. An attestation is not verified with the subject."
    ]
  },
  {
    "id": "delete-influencer",
    "resource": "influencers",
    "method": "DELETE",
    "path": "/influencers/{id}",
    "summary": "Delete an influencer and free its slot.",
    "description": "Deletes the influencer and its videos and frees its slot. Published posts stay but lose the influencer link, so `GET /posts?influencerId=` returns nothing after. List first.",
    "scope": "influencers:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The influencer id."
      }
    ],
    "example": {
      "path": "/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4",
      "response": {
        "success": true,
        "data": {
          "id": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
          "deleted": true,
          "videosDeleted": 4,
          "consentRecordsDeleted": 2,
          "postsUnlinked": 12
        }
      }
    },
    "notes": [
      "Nothing is released, except renders still running, which fail and release their usage.",
      "`videosDeleted` and `consentRecordsDeleted` are exact counts.",
      "`postsUnlinked` counts posts that lost the link; they are not deleted.",
      "Consent history is deleted too. An audit entry without the subject name remains, and the release document stays in storage.",
      "Allowed in an archived workspace."
    ]
  },
  {
    "id": "post-influencer-videos",
    "resource": "influencers",
    "method": "POST",
    "path": "/influencers/{id}/videos",
    "summary": "Render a talking-head video.",
    "description": "Queues a lip-synced video of the influencer reading your script. Uses the plan per second of video. Poll GET /videos/{id}.",
    "scope": "influencers:write",
    "status": 202,
    "rateLimit": "default",
    "usage": {
      "per": "second of video"
    },
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The influencer id."
      }
    ],
    "body": [
      {
        "name": "script",
        "type": "string",
        "required": true,
        "description": "Exact words to say. Paced to `duration`."
      },
      {
        "name": "imageUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Portrait for this render only."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "values": [
          "ar",
          "bg",
          "bn",
          "cs",
          "da",
          "de",
          "el",
          "en",
          "en-GB",
          "es-419",
          "es-ES",
          "et",
          "fi",
          "fil",
          "fr-CA",
          "fr-FR",
          "he",
          "hi",
          "hr",
          "hu",
          "id",
          "it",
          "ja",
          "ko",
          "lt",
          "lv",
          "ms",
          "nl",
          "no",
          "pl",
          "pt-BR",
          "pt-PT",
          "ro",
          "ru",
          "sk",
          "sl",
          "sv",
          "ta",
          "th",
          "tr",
          "uk",
          "ur",
          "vi",
          "zh-Hans"
        ],
        "description": "BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input."
      },
      {
        "name": "duration",
        "type": "integer",
        "required": false,
        "description": "Target length in seconds. Uses the plan per second of video."
      },
      {
        "name": "mode",
        "type": "string",
        "required": false,
        "description": "Render mode. Default: the influencer’s usual mode."
      }
    ],
    "example": {
      "path": "/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4/videos",
      "body": {
        "script": "A stockout does not cost you one sale. It costs you the customer who came for it.",
        "language": "en",
        "duration": 12
      },
      "response": {
        "success": true,
        "data": {
          "id": "08363fcd-f524-4126-b68d-fd64f2f9c09e",
          "influencerId": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
          "status": "queued",
          "durationS": 12,
          "statusUrl": "https://looptake.com/api/v1/videos/08363fcd-f524-4126-b68d-fd64f2f9c09e"
        }
      }
    },
    "notes": [
      "Terminal statuses: `ready` and `failed`. A failure releases the usage.",
      "Honours `Idempotency-Key`."
    ]
  },
  {
    "id": "get-influencer-videos",
    "resource": "influencers",
    "method": "GET",
    "path": "/influencers/{id}/videos",
    "summary": "List an influencer’s videos.",
    "description": "Newest first, with status and cost.",
    "scope": "influencers:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The influencer id."
      }
    ],
    "query": [
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "One-based page number."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 20,
        "min": 1,
        "max": 100,
        "description": "Items per page."
      }
    ],
    "example": {
      "path": "/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4/videos?limit=1",
      "response": {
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
    }
  },
  {
    "id": "get-video",
    "resource": "influencers",
    "method": "GET",
    "path": "/videos/{id}",
    "summary": "Read one video.",
    "description": "Poll after POST /videos, POST /videos/{id}/edit, POST /remix, POST /clips or POST /influencers/{id}/videos. Prompt videos (scope `generations:read`) report `status` (`queued`, `running`, `ready`, `failed`), `stage`, `progress`, `viralScore` (0-100), `hooks` and `outputs`. Influencer videos (scope `influencers:read`) report `queued`, `processing`, `ready` or `failed`.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The video id."
      }
    ],
    "example": {
      "path": "/videos/08363fcd-f524-4126-b68d-fd64f2f9c09e",
      "response": {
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
    }
  },
  {
    "id": "get-assets",
    "resource": "assets",
    "method": "GET",
    "path": "/assets",
    "summary": "List the asset library.",
    "description": "Newest first. `source` says where a file came from: `upload` (uploaded here), `lab` (made in the Lab) or `import` (added by URL). Lab outputs join the library when their item succeeds. `url` is a CDN link, a signed link re-signed when expired, or the original URL if the file could not be stored.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "query": [
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "values": [
          "image",
          "video",
          "audio",
          "font"
        ],
        "description": "Filters by media kind."
      },
      {
        "name": "source",
        "type": "string",
        "required": false,
        "values": [
          "upload",
          "lab",
          "import"
        ],
        "description": "Filters by where the file came from."
      },
      {
        "name": "liked",
        "type": "boolean",
        "required": false,
        "description": "Only liked assets, or only the others."
      },
      {
        "name": "search",
        "type": "string",
        "required": false,
        "description": "Matches the name and the category, ignoring case. Up to 100 characters."
      },
      {
        "name": "from",
        "type": "string",
        "required": false,
        "format": "date-time",
        "description": "Inclusive lower bound on the time the asset was added."
      },
      {
        "name": "to",
        "type": "string",
        "required": false,
        "format": "date-time",
        "description": "Exclusive upper bound on the time the asset was added."
      },
      {
        "name": "category",
        "type": "string",
        "required": false,
        "description": "Your own grouping, for example `b-roll` or `product`."
      },
      {
        "name": "turboEnabled",
        "type": "boolean",
        "required": false,
        "description": "Only assets offered to Turbo formats."
      },
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "One-based page number."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 20,
        "min": 1,
        "max": 100,
        "description": "Items per page."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/assets?kind=video&source=upload&liked=true&limit=1",
      "response": {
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
    }
  },
  {
    "id": "post-uploads",
    "resource": "assets",
    "method": "POST",
    "path": "/uploads",
    "summary": "Get an upload URL for a file.",
    "description": "Returns a presigned `PUT` URL into the library. Send the file to `uploadUrl` with exactly the `headers` returned, then call POST /uploads/{id}/complete. Free. The upload must be exactly `bytes` long and the URL expires after 30 minutes.",
    "scope": "assets:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "filename",
        "type": "string",
        "required": true,
        "description": "The file’s name. Shown in the library; the stored name keeps letters, digits, `-` and `_`."
      },
      {
        "name": "contentType",
        "type": "string",
        "required": true,
        "values": [
          "image/png",
          "image/jpeg",
          "image/webp",
          "video/mp4",
          "video/quicktime",
          "video/webm",
          "audio/mpeg",
          "audio/wav",
          "audio/mp4"
        ],
        "description": "The file’s type. The kind (image, video or audio) follows from it."
      },
      {
        "name": "bytes",
        "type": "integer",
        "required": true,
        "min": 1,
        "max": 524288000,
        "description": "Exact file size in bytes. Images up to 20 MiB, audio up to 50 MiB, video up to 500 MiB."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "The library to add the file to. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/uploads",
      "body": {
        "filename": "aisle.mp4",
        "contentType": "video/mp4",
        "bytes": 4812004
      },
      "response": {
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
    },
    "notes": [
      "Images: PNG, JPEG and WebP, up to 20 MiB. Video: MP4, MOV and WebM, up to 500 MiB. Audio: MP3, WAV and M4A, up to 50 MiB.",
      "A browser upload needs the bucket to allow `PUT` from your origin with these three headers.",
      "`url` is null when the deployment has no CDN; the completed asset then carries a signed link."
    ]
  },
  {
    "id": "post-upload-complete",
    "resource": "assets",
    "method": "POST",
    "path": "/uploads/{id}/complete",
    "summary": "Add an uploaded file to the library.",
    "description": "Checks that the file is in storage, records it as an asset with `source: upload`, and measures it shortly after (`width`, `height` and `durationMs` are null until then). Completing the same upload again returns the same asset with 200.",
    "scope": "assets:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The `assetId` from POST /uploads."
      }
    ],
    "body": [
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label in the library. Defaults to the stored filename. Up to 120 characters."
      },
      {
        "name": "category",
        "type": "string",
        "required": false,
        "description": "Your own grouping."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "The workspace the upload URL was made for. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/uploads/a7273471-d932-4f9a-958e-79abdd1f3fd7/complete",
      "body": {
        "name": "Warehouse aisle, slow pan",
        "category": "b-roll"
      },
      "response": {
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
    },
    "notes": [
      "Nothing in storage for this id is 400 `invalid_input`. A file over its size limit is deleted and refused."
    ]
  },
  {
    "id": "post-assets",
    "resource": "assets",
    "method": "POST",
    "path": "/assets",
    "summary": "Add an asset by URL.",
    "description": "Fetches and stores the file, then measures it. The 201 has the URL you gave and null measurements; `url`, `width`, `height`, `durationMs` and `bytes` update shortly after (poll `GET /assets`). Images and video (MP4, MOV, WebM, PNG, JPEG, GIF, WebP) are stored. Audio, fonts and unreachable URLs keep your URL and are not measured. `null` means unknown.",
    "scope": "assets:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "url",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Public URL of the file."
      },
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "values": [
          "image",
          "video",
          "audio",
          "font"
        ],
        "description": "Kind. Detected if omitted."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label in the library. Defaults to the filename."
      },
      {
        "name": "category",
        "type": "string",
        "required": false,
        "description": "Your own grouping."
      },
      {
        "name": "turboEnabled",
        "type": "boolean",
        "required": false,
        "description": "Offers the file to Turbo formats. Default off."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "The library to add the file to. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/assets",
      "body": {
        "url": "https://cdn.example.com/aisle.mp4",
        "kind": "video",
        "name": "Warehouse aisle, slow pan",
        "category": "b-roll",
        "turboEnabled": true
      },
      "response": {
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
    }
  },
  {
    "id": "patch-asset",
    "resource": "assets",
    "method": "PATCH",
    "path": "/assets/{id}",
    "summary": "Rename an asset, refile it, like it, or change what Turbo may use.",
    "description": "Omitted fields are unchanged. `category: null` clears the category; `name` cannot be cleared. An empty body is `400 invalid_input`.",
    "scope": "assets:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The asset id."
      }
    ],
    "body": [
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "The label shown in the library."
      },
      {
        "name": "category",
        "type": "string",
        "required": false,
        "description": "Your own grouping. Send `null` to clear it."
      },
      {
        "name": "turboEnabled",
        "type": "boolean",
        "required": false,
        "description": "Offers the file to Turbo formats."
      },
      {
        "name": "liked",
        "type": "boolean",
        "required": false,
        "description": "Marks the asset as liked, for the `liked` filter."
      }
    ],
    "example": {
      "path": "/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7",
      "body": {
        "name": "Warehouse aisle, slow pan",
        "liked": true
      },
      "response": {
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
    }
  },
  {
    "id": "delete-asset",
    "resource": "assets",
    "method": "DELETE",
    "path": "/assets/{id}",
    "summary": "Delete an asset and the file behind it.",
    "description": "Deletes the asset and its stored file. `objectsRemoved` is `1` for a stored file, `0` for a URL-only asset (audio, font or unreachable URL). Decks that use the asset are not changed and render without it. A second delete is 404.",
    "scope": "assets:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The asset id."
      }
    ],
    "example": {
      "path": "/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7",
      "response": {
        "success": true,
        "data": {
          "id": "a7273471-d932-4f9a-958e-79abdd1f3fd7",
          "deleted": true,
          "objectsRemoved": 1
        }
      }
    },
    "notes": [
      "This is the only call that deletes stored files."
    ]
  },
  {
    "id": "get-asset-share",
    "resource": "assets",
    "method": "GET",
    "path": "/assets/{id}/share",
    "summary": "Read an asset’s public link.",
    "description": "The asset’s share link, or `null` when it is not shared. The page shows the file and the title, and for a Lab output its model and, when `showPrompt` is true, its prompt. `embedUrl` is a player for an iframe.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The asset id."
      }
    ],
    "example": {
      "path": "/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7/share",
      "response": {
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
    }
  },
  {
    "id": "post-asset-share",
    "resource": "assets",
    "method": "POST",
    "path": "/assets/{id}/share",
    "summary": "Share an asset by link, or change its link.",
    "description": "Makes a public link to one image, video or audio asset, or changes the title and prompt setting of the link it has. The link stays the same. A new link is titled with the asset’s name, or for a Lab output with its model’s name, and hides the prompt.",
    "scope": "assets:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The asset id."
      }
    ],
    "body": [
      {
        "name": "title",
        "type": "string",
        "required": false,
        "description": "The title the page shows, 1 to 120 characters. Default: the asset’s name, or the title the link has."
      },
      {
        "name": "showPrompt",
        "type": "boolean",
        "required": false,
        "description": "Whether the page shows a Lab output’s prompt. Default: false, or the setting the link has."
      }
    ],
    "example": {
      "path": "/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7/share",
      "body": {
        "title": "Fox in the snow",
        "showPrompt": true
      },
      "response": {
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
    },
    "notes": [
      "409 for a font.",
      "Revoke and share again for a new address."
    ]
  },
  {
    "id": "delete-asset-share",
    "resource": "assets",
    "method": "DELETE",
    "path": "/assets/{id}/share",
    "summary": "Revoke an asset’s public link.",
    "description": "Deletes the link. The page and the player answer 404 at once, and the address never works again. `revoked` is false when the asset had no link.",
    "scope": "assets:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The asset id."
      }
    ],
    "example": {
      "path": "/assets/a7273471-d932-4f9a-958e-79abdd1f3fd7/share",
      "response": {
        "success": true,
        "data": {
          "revoked": true
        }
      }
    }
  },
  {
    "id": "get-content",
    "resource": "content",
    "method": "GET",
    "path": "/content/{id}",
    "summary": "Read render status.",
    "description": "Poll this for studio jobs. `pending` and `rendering` are in progress; `ready` and `failed` are terminal. A failed render releases its usage.",
    "scope": "content:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The content id."
      }
    ],
    "example": {
      "path": "/content/c02119cb-ed7a-40ed-87fe-c18edc1fa1a2",
      "response": {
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
    }
  },
  {
    "id": "get-content-download",
    "resource": "content",
    "method": "GET",
    "path": "/content/{id}/download",
    "summary": "Get a download URL for the finished media.",
    "description": "Returns a short-lived signed URL. If the media does not exist yet, starts the render and returns 409. Poll until 200.",
    "scope": "content:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The content id."
      }
    ],
    "example": {
      "path": "/content/c02119cb-ed7a-40ed-87fe-c18edc1fa1a2/download",
      "response": {
        "success": true,
        "data": {
          "url": "https://cdn.looptake.com/c02119cb-ed7a-40ed-87fe-c18edc1fa1a2/video.mp4?sig=…",
          "expiresAt": "2026-08-12T12:35:00Z",
          "bytes": 3120044,
          "contentType": "video/mp4"
        }
      }
    },
    "notes": [
      "On 409, retry after a few seconds. A 409 for a failed render is final; its usage was released.",
      "Media is kept indefinitely, also in archived workspaces. Only DELETE /influencers/{id} removes media (that influencer’s videos)."
    ]
  },
  {
    "id": "post-content-character-swap",
    "resource": "studio",
    "method": "POST",
    "path": "/content/character-swap",
    "summary": "Replace the person in a video.",
    "description": "Replaces the presenter in a video and keeps its timing and framing.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "videoUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Source video. Its motion and timing are kept."
      },
      {
        "name": "characterImageUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Image of the new face."
      },
      {
        "name": "scene",
        "type": "string",
        "required": false,
        "description": "Setting for the new character."
      },
      {
        "name": "keepSourceAudio",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Keeps the original audio instead of a new voice."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/character-swap",
      "body": {
        "videoUrl": "https://cdn.example.com/hook.mp4",
        "characterImageUrl": "https://cdn.example.com/mara.jpg",
        "keepSourceAudio": true
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "a358a75e-6678-42fe-b595-5415fcea62d0",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/a358a75e-6678-42fe-b595-5415fcea62d0"
        }
      }
    }
  },
  {
    "id": "post-content-green-screen-mobile",
    "resource": "studio",
    "method": "POST",
    "path": "/content/green-screen-mobile",
    "summary": "Present in front of an app screen.",
    "description": "A presenter in front of your app screenshot, reading your script.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "appScreenshot",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "App screenshot shown behind the presenter."
      },
      {
        "name": "presenterImage",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Presenter image."
      },
      {
        "name": "script",
        "type": "string",
        "required": true,
        "description": "Presenter script."
      },
      {
        "name": "duration",
        "type": "integer",
        "required": false,
        "description": "Target length in seconds."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "values": [
          "ar",
          "bg",
          "bn",
          "cs",
          "da",
          "de",
          "el",
          "en",
          "en-GB",
          "es-419",
          "es-ES",
          "et",
          "fi",
          "fil",
          "fr-CA",
          "fr-FR",
          "he",
          "hi",
          "hr",
          "hu",
          "id",
          "it",
          "ja",
          "ko",
          "lt",
          "lv",
          "ms",
          "nl",
          "no",
          "pl",
          "pt-BR",
          "pt-PT",
          "ro",
          "ru",
          "sk",
          "sl",
          "sv",
          "ta",
          "th",
          "tr",
          "uk",
          "ur",
          "vi",
          "zh-Hans"
        ],
        "description": "BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input."
      },
      {
        "name": "captionOverlay",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Burns word-level captions into the video."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/green-screen-mobile",
      "body": {
        "appScreenshot": "https://cdn.example.com/screen.png",
        "presenterImage": "https://cdn.example.com/mara.jpg",
        "script": "This is the reorder screen. Three inputs, and it tells you the day to order.",
        "duration": 18
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "b1c33352-9456-4902-9c50-20e1f363d387",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/b1c33352-9456-4902-9c50-20e1f363d387"
        }
      }
    }
  },
  {
    "id": "post-content-clone-video",
    "resource": "studio",
    "method": "POST",
    "path": "/content/clone-video",
    "summary": "Put your character inside a video that worked.",
    "description": "Renders your character performing the motion of a source video, with the same timing.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "imageUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "The character to render."
      },
      {
        "name": "videoUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Source video whose motion is copied."
      },
      {
        "name": "videoDuration",
        "type": "integer",
        "required": false,
        "description": "Uses only the first N seconds."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/clone-video",
      "body": {
        "imageUrl": "https://cdn.example.com/mara.jpg",
        "videoUrl": "https://cdn.example.com/trend.mp4",
        "videoDuration": 9
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "27afc4b5-41d2-488f-85cf-9f7e9d7a1094",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/27afc4b5-41d2-488f-85cf-9f7e9d7a1094"
        }
      }
    }
  },
  {
    "id": "post-content-talking-head",
    "resource": "studio",
    "method": "POST",
    "path": "/content/talking-head",
    "summary": "One presenter, one script, to camera.",
    "description": "A lip-synced presenter reading your script. Omit the appearance fields to pick one from the brand context; set them to reuse one character.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "script",
        "type": "string",
        "required": true,
        "description": "What they say, word for word."
      },
      {
        "name": "avatarImageUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Face image. Default: built from the appearance fields or the brand context."
      },
      {
        "name": "duration",
        "type": "integer",
        "required": false,
        "description": "Target length in seconds."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "values": [
          "ar",
          "bg",
          "bn",
          "cs",
          "da",
          "de",
          "el",
          "en",
          "en-GB",
          "es-419",
          "es-ES",
          "et",
          "fi",
          "fil",
          "fr-CA",
          "fr-FR",
          "he",
          "hi",
          "hr",
          "hu",
          "id",
          "it",
          "ja",
          "ko",
          "lt",
          "lv",
          "ms",
          "nl",
          "no",
          "pl",
          "pt-BR",
          "pt-PT",
          "ro",
          "ru",
          "sk",
          "sl",
          "sv",
          "ta",
          "th",
          "tr",
          "uk",
          "ur",
          "vi",
          "zh-Hans"
        ],
        "description": "BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input."
      },
      {
        "name": "mode",
        "type": "string",
        "required": false,
        "description": "Render mode to produce the video in."
      },
      {
        "name": "gender",
        "type": "string",
        "required": false,
        "description": "Presented gender of the character."
      },
      {
        "name": "age",
        "type": "integer",
        "required": false,
        "description": "Apparent age of the character."
      },
      {
        "name": "ethnicity",
        "type": "string",
        "required": false,
        "description": "Apparent ethnicity of the character."
      },
      {
        "name": "appearance",
        "type": "string",
        "required": false,
        "description": "Free text: clothing, setting, framing."
      },
      {
        "name": "referenceImages",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Extra reference images for a consistent character."
      },
      {
        "name": "captionOverlay",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Burns word-level captions into the video."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/talking-head",
      "body": {
        "script": "Your reorder point is a guess until you know three numbers. Here they are.",
        "duration": 20,
        "language": "en",
        "captionOverlay": true
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "218dc08b-83e1-4f26-a5e9-b84ce8a0bed0",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/218dc08b-83e1-4f26-a5e9-b84ce8a0bed0"
        }
      }
    }
  },
  {
    "id": "post-content-talking-head-green-screen",
    "resource": "studio",
    "method": "POST",
    "path": "/content/talking-head-green-screen",
    "summary": "Presenter over your demo footage.",
    "description": "The presenter in a corner of the frame, with your demo video behind.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "script",
        "type": "string",
        "required": true,
        "description": "Presenter script."
      },
      {
        "name": "avatarImageUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "The presenter’s face."
      },
      {
        "name": "demoVideoUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "The footage behind them."
      },
      {
        "name": "demoThumb",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Cover frame for the demo layer."
      },
      {
        "name": "avatarPosition",
        "type": "string",
        "required": false,
        "description": "Presenter position, for example `bottom-left`."
      },
      {
        "name": "duration",
        "type": "integer",
        "required": false,
        "description": "Target length in seconds."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "values": [
          "ar",
          "bg",
          "bn",
          "cs",
          "da",
          "de",
          "el",
          "en",
          "en-GB",
          "es-419",
          "es-ES",
          "et",
          "fi",
          "fil",
          "fr-CA",
          "fr-FR",
          "he",
          "hi",
          "hr",
          "hu",
          "id",
          "it",
          "ja",
          "ko",
          "lt",
          "lv",
          "ms",
          "nl",
          "no",
          "pl",
          "pt-BR",
          "pt-PT",
          "ro",
          "ru",
          "sk",
          "sl",
          "sv",
          "ta",
          "th",
          "tr",
          "uk",
          "ur",
          "vi",
          "zh-Hans"
        ],
        "description": "BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input."
      },
      {
        "name": "captionOverlay",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Burns word-level captions into the video."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/talking-head-green-screen",
      "body": {
        "script": "Watch what happens when stock drops below the reorder point.",
        "avatarImageUrl": "https://cdn.example.com/mara.jpg",
        "demoVideoUrl": "https://cdn.example.com/demo.mp4",
        "avatarPosition": "bottom-left"
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "7f0be271-ff4a-4c16-8810-a8910590c564",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/7f0be271-ff4a-4c16-8810-a8910590c564"
        }
      }
    }
  },
  {
    "id": "post-content-interview",
    "resource": "studio",
    "method": "POST",
    "path": "/content/interview",
    "summary": "A two-shot podcast cut.",
    "description": "A two-person podcast-style interview.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "script",
        "type": "string",
        "required": true,
        "description": "The dialogue to speak."
      },
      {
        "name": "avatarImageUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "The interviewee’s face."
      },
      {
        "name": "duration",
        "type": "integer",
        "required": false,
        "description": "Target length in seconds."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "values": [
          "ar",
          "bg",
          "bn",
          "cs",
          "da",
          "de",
          "el",
          "en",
          "en-GB",
          "es-419",
          "es-ES",
          "et",
          "fi",
          "fil",
          "fr-CA",
          "fr-FR",
          "he",
          "hi",
          "hr",
          "hu",
          "id",
          "it",
          "ja",
          "ko",
          "lt",
          "lv",
          "ms",
          "nl",
          "no",
          "pl",
          "pt-BR",
          "pt-PT",
          "ro",
          "ru",
          "sk",
          "sl",
          "sv",
          "ta",
          "th",
          "tr",
          "uk",
          "ur",
          "vi",
          "zh-Hans"
        ],
        "description": "BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input."
      },
      {
        "name": "gender",
        "type": "string",
        "required": false,
        "description": "Presented gender of the character."
      },
      {
        "name": "age",
        "type": "integer",
        "required": false,
        "description": "Apparent age of the character."
      },
      {
        "name": "ethnicity",
        "type": "string",
        "required": false,
        "description": "Apparent ethnicity of the character."
      },
      {
        "name": "appearance",
        "type": "string",
        "required": false,
        "description": "Free text: clothing, setting, framing."
      },
      {
        "name": "captionOverlay",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Burns word-level captions into the video."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/interview",
      "body": {
        "script": "So what actually goes wrong? You order on a Monday because you always have.",
        "duration": 22
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "20979bf3-5cb8-49c3-a9d9-da3e185bf0bd",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/20979bf3-5cb8-49c3-a9d9-da3e185bf0bd"
        }
      }
    }
  },
  {
    "id": "post-content-product-spokesperson",
    "resource": "studio",
    "method": "POST",
    "path": "/content/product-spokesperson",
    "summary": "A presenter holding your product.",
    "description": "A presenter holding your product, generated from a product photo. `instruction` says what they do with it.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "script",
        "type": "string",
        "required": true,
        "description": "What the spokesperson says."
      },
      {
        "name": "spokespersonImage",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "The presenter’s face."
      },
      {
        "name": "avatarImage",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "An alternative character reference."
      },
      {
        "name": "productImage",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Product photo, best on a plain background."
      },
      {
        "name": "instruction",
        "type": "string",
        "required": false,
        "description": "Action with the product, for example hold it or open it."
      },
      {
        "name": "duration",
        "type": "integer",
        "required": false,
        "description": "Target length in seconds."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "values": [
          "ar",
          "bg",
          "bn",
          "cs",
          "da",
          "de",
          "el",
          "en",
          "en-GB",
          "es-419",
          "es-ES",
          "et",
          "fi",
          "fil",
          "fr-CA",
          "fr-FR",
          "he",
          "hi",
          "hr",
          "hu",
          "id",
          "it",
          "ja",
          "ko",
          "lt",
          "lv",
          "ms",
          "nl",
          "no",
          "pl",
          "pt-BR",
          "pt-PT",
          "ro",
          "ru",
          "sk",
          "sl",
          "sv",
          "ta",
          "th",
          "tr",
          "uk",
          "ur",
          "vi",
          "zh-Hans"
        ],
        "description": "BCP 47 language tag for the voice and captions. One of the 44 supported languages; any other tag is 400 invalid_input."
      },
      {
        "name": "captionOverlay",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Burns word-level captions into the video."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/product-spokesperson",
      "body": {
        "script": "It fits in a shirt pocket and it holds a week of stock counts.",
        "productImage": "https://cdn.example.com/scanner.jpg",
        "instruction": "Hold it up, then turn it to show the screen."
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "a3aa7e95-02af-4bd1-89d4-1fe1e7f0c2a2",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/a3aa7e95-02af-4bd1-89d4-1fe1e7f0c2a2"
        }
      }
    }
  },
  {
    "id": "post-content-grid-video",
    "resource": "studio",
    "method": "POST",
    "path": "/content/grid-video",
    "summary": "Four variations at once.",
    "description": "Four variations in one 2x2 grid video.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "description": "Steers the script. Default: the brand context picks the topic."
      },
      {
        "name": "mentionBusiness",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Names the brand in the script."
      },
      {
        "name": "portrait",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "9:16 when true; square when false."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/grid-video",
      "body": {
        "prompt": "Four ways a shelf goes empty",
        "portrait": true
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "2a3524c5-42fb-493a-bcd9-fabae9e37944",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/2a3524c5-42fb-493a-bcd9-fabae9e37944"
        }
      }
    }
  },
  {
    "id": "post-content-listicle",
    "resource": "studio",
    "method": "POST",
    "path": "/content/listicle",
    "summary": "Numbered points, one at a time.",
    "description": "A numbered list shown one point at a time.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "description": "Steers the script. Default: the brand context picks the topic."
      },
      {
        "name": "mentionBusiness",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Names the brand in the script."
      },
      {
        "name": "layout",
        "type": "string",
        "required": false,
        "description": "List layout, for example `stacked` or `card`."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/listicle",
      "body": {
        "prompt": "Five signs you are about to run out of your best seller",
        "layout": "stacked"
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "2a862e75-3794-4283-b142-01d05c2722d2",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/2a862e75-3794-4283-b142-01d05c2722d2"
        }
      }
    }
  },
  {
    "id": "post-content-ask-me-anything",
    "resource": "studio",
    "method": "POST",
    "path": "/content/ask-me-anything",
    "summary": "A question card, answered to camera.",
    "description": "A question card answered to camera.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "description": "Steers the script. Default: the brand context picks the topic."
      },
      {
        "name": "mentionBusiness",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Names the brand in the script."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/ask-me-anything",
      "body": {
        "prompt": "Why not just use a spreadsheet?"
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "1f30e99a-fa58-44c3-babe-7d109e9f21df",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/1f30e99a-fa58-44c3-babe-7d109e9f21df"
        }
      }
    }
  },
  {
    "id": "post-content-ranking",
    "resource": "studio",
    "method": "POST",
    "path": "/content/ranking",
    "summary": "A tier list from your category.",
    "description": "A ranked tier list on a topic.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "description": "Steers the script. Default: the brand context picks the topic."
      },
      {
        "name": "mentionBusiness",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Names the brand in the script."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/ranking",
      "body": {
        "prompt": "Stock-control methods, worst to best"
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "5b4c7516-18a4-445e-b3e0-be00fc03de0c",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/5b4c7516-18a4-445e-b3e0-be00fc03de0c"
        }
      }
    }
  },
  {
    "id": "post-content-split-screen",
    "resource": "studio",
    "method": "POST",
    "path": "/content/split-screen",
    "summary": "Demo above, retention clip below.",
    "description": "Demo video on top, an attention clip below.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "description": "Steers the script. Default: the brand context picks the topic."
      },
      {
        "name": "caption",
        "type": "string",
        "required": false,
        "description": "On-screen text over the demo."
      },
      {
        "name": "mentionBusiness",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Names the brand in the script."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/split-screen",
      "body": {
        "prompt": "Reorder point, explained in nine seconds",
        "caption": "The number you are guessing"
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "7853b5b4-c9ce-46ad-b46b-c4a28f3e3a69",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/7853b5b4-c9ce-46ad-b46b-c4a28f3e3a69"
        }
      }
    }
  },
  {
    "id": "post-content-fade-in-video",
    "resource": "studio",
    "method": "POST",
    "path": "/content/fade-in-video",
    "summary": "One image, one line, one slow push.",
    "description": "One image with one line of text and a slow zoom.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "description": "Steers the script. Default: the brand context picks the topic."
      },
      {
        "name": "imageUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "The image. Generated from the brand context if omitted."
      },
      {
        "name": "mentionBusiness",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Names the brand in the script."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/fade-in-video",
      "body": {
        "prompt": "The shelf that never empties",
        "imageUrl": "https://cdn.example.com/shelf.jpg"
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "b10ab1bb-64b7-40c4-9173-609bf09fd7a8",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/b10ab1bb-64b7-40c4-9173-609bf09fd7a8"
        }
      }
    }
  },
  {
    "id": "post-content-hook-demo",
    "resource": "studio",
    "method": "POST",
    "path": "/content/hook-demo",
    "summary": "A three-second hook stitched onto real footage.",
    "description": "A short hook clip joined to your product footage.",
    "scope": "content:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "render"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "hookVideoUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Opening hook clip, usually about 3 seconds."
      },
      {
        "name": "demoVideoUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Product footage played after the hook."
      },
      {
        "name": "caption",
        "type": "string",
        "required": false,
        "description": "On-screen text over the hook."
      },
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "description": "Steers the script. Default: the brand context picks the topic."
      },
      {
        "name": "hookThumb",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Cover frame for the hook layer."
      },
      {
        "name": "mentionBusiness",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Names the brand in the script."
      },
      {
        "name": "influencerId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Attributes the render to an AI influencer, so it can be published from that influencer’s accounts."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "Label for the piece in your library. Defaults to the format name and the creation time."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/content/hook-demo",
      "body": {
        "hookVideoUrl": "https://cdn.example.com/hook.mp4",
        "demoVideoUrl": "https://cdn.example.com/demo.mp4",
        "caption": "I found out the expensive way"
      },
      "response": {
        "success": true,
        "data": {
          "contentId": "6e519ee1-e4a1-4d87-b91b-4a8adc32473f",
          "renderStatus": "pending",
          "statusUrl": "https://looptake.com/api/v1/content/6e519ee1-e4a1-4d87-b91b-4a8adc32473f"
        }
      }
    }
  },
  {
    "id": "get-analytics-overview",
    "resource": "analytics",
    "method": "GET",
    "path": "/analytics/overview",
    "summary": "Read performance for a period.",
    "description": "Views, likes, followers and clicks for a period, with the previous period of equal length. Set either `window` or `from`/`to`, for example `?from=2026-01-01&to=2026-03-31`.",
    "scope": "analytics:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "window",
        "type": "string",
        "required": false,
        "values": [
          "7d",
          "28d",
          "90d"
        ],
        "default": "28d",
        "description": "Period length. Not with `from`/`to`."
      },
      {
        "name": "from",
        "type": "string",
        "required": false,
        "format": "date",
        "description": "First day, inclusive. Needs `to`; not with `window`."
      },
      {
        "name": "to",
        "type": "string",
        "required": false,
        "format": "date",
        "description": "Last day, inclusive. Not after today."
      },
      {
        "name": "platform",
        "type": "string",
        "required": false,
        "values": [
          "tiktok",
          "instagram",
          "youtube",
          "facebook",
          "linkedin",
          "pinterest",
          "reddit",
          "x",
          "threads",
          "bluesky",
          "mastodon",
          "discord"
        ],
        "description": "Only posts to accounts on this network."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/analytics/overview?from=2026-01-01&to=2026-03-31",
      "response": {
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
    },
    "notes": [
      "Sending `window` and `from`/`to` together is `400 invalid_input`.",
      "A range needs both `from` and `to`.",
      "A range is at most 366 days, both ends included; longer is `400`.",
      "`to` may not be after today.",
      "`range` is the resolved period: inclusive `from` and `to` instants at microsecond precision, and `days`.",
      "`coverage.since` is the workspace creation time. `coverage.complete` is false if the period starts earlier; that part reads as zero.",
      "`window` is `null` when a range was given.",
      "`byPlatform` has one row per network an account published to in the period, in name order."
    ]
  },
  {
    "id": "get-analytics-posts",
    "resource": "analytics",
    "method": "GET",
    "path": "/analytics/posts",
    "summary": "Read per-post performance.",
    "description": "One row per post per account, sortable. `platform` is the account’s network. ViceVox reads the numbers from each post. `clicks` is set for posts with an attribution link. `signups` is always `null` (not measured).",
    "scope": "analytics:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "query": [
      {
        "name": "sort",
        "type": "string",
        "required": false,
        "values": [
          "views",
          "likes",
          "comments",
          "shares",
          "saves",
          "clicks",
          "publishedAt"
        ],
        "default": "views",
        "description": "Column to order by."
      },
      {
        "name": "order",
        "type": "string",
        "required": false,
        "values": [
          "asc",
          "desc"
        ],
        "default": "desc",
        "description": "Sort direction."
      },
      {
        "name": "from",
        "type": "string",
        "required": false,
        "format": "date",
        "description": "Inclusive lower bound on the publish date."
      },
      {
        "name": "to",
        "type": "string",
        "required": false,
        "format": "date",
        "description": "Inclusive upper bound on the publish date."
      },
      {
        "name": "platform",
        "type": "string",
        "required": false,
        "values": [
          "tiktok",
          "instagram",
          "youtube",
          "facebook",
          "linkedin",
          "pinterest",
          "reddit",
          "x",
          "threads",
          "bluesky",
          "mastodon",
          "discord"
        ],
        "description": "Only posts to accounts on this network."
      },
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "One-based page number."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 20,
        "min": 1,
        "max": 100,
        "description": "Items per page."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/analytics/posts?sort=views&order=desc&limit=1",
      "response": {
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
    }
  },
  {
    "id": "get-analytics-export",
    "resource": "analytics",
    "method": "GET",
    "path": "/analytics/export",
    "summary": "Export per-post performance as CSV.",
    "description": "Returns the `GET /analytics/posts` rows for the same filters as a `text/csv` attachment, one row per post per account. Fields are quoted per RFC 4180; values that start like a formula get a leading apostrophe.",
    "scope": "analytics:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "produces": "text/csv",
    "query": [
      {
        "name": "sort",
        "type": "string",
        "required": false,
        "values": [
          "views",
          "likes",
          "comments",
          "shares",
          "saves",
          "clicks",
          "publishedAt"
        ],
        "default": "views",
        "description": "Column to order by."
      },
      {
        "name": "order",
        "type": "string",
        "required": false,
        "values": [
          "asc",
          "desc"
        ],
        "default": "desc",
        "description": "Sort direction."
      },
      {
        "name": "from",
        "type": "string",
        "required": false,
        "format": "date",
        "description": "Inclusive lower bound on the publish date."
      },
      {
        "name": "to",
        "type": "string",
        "required": false,
        "format": "date",
        "description": "Inclusive upper bound on the publish date."
      },
      {
        "name": "platform",
        "type": "string",
        "required": false,
        "values": [
          "tiktok",
          "instagram",
          "youtube",
          "facebook",
          "linkedin",
          "pinterest",
          "reddit",
          "x",
          "threads",
          "bluesky",
          "mastodon",
          "discord"
        ],
        "description": "Only posts to accounts on this network."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/analytics/export?from=2026-08-01&to=2026-08-31",
      "responseText": "\"postId\",\"platform\",\"publishedAt\",\"format\",\"angle\",\"caption\",\"views\",\"likes\",\"comments\",\"shares\",\"saves\",\"clicks\"\r\n\"973821cf-5cc7-44f7-8795-e68da31c59ef\",\"tiktok\",\"2026-08-01T15:00:11Z\",\"walloftext\",\"The cost of one stockout\",\"The maths nobody runs, before they run out.\",\"48210\",\"3110\",\"240\",\"610\",\"880\",\"214\"\r\n"
    },
    "notes": [
      "The file starts with a UTF-8 byte-order mark.",
      "Records end with CRLF; newlines inside captions are LF.",
      "Includes `caption`, which `GET /analytics/posts` does not.",
      "Omits `signups`.",
      "Too many matching rows is `400 invalid_input`; narrow the filter."
    ]
  },
  {
    "id": "post-analytics-reports",
    "resource": "analytics",
    "method": "POST",
    "path": "/analytics/reports",
    "summary": "Share a performance report by link.",
    "description": "Creates a signed URL that shows one workspace’s numbers for one period to anyone. The period is fixed at creation. Set `window` or `from`/`to` as on `GET /analytics/overview`. The URL is returned only once.",
    "scope": "analytics:read",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "recipientLabel",
        "type": "string",
        "required": true,
        "description": "Who the link is for. Stored as the record of the recipient."
      },
      {
        "name": "window",
        "type": "string",
        "required": false,
        "values": [
          "7d",
          "28d",
          "90d"
        ],
        "default": "28d",
        "description": "Period length. Not with `from`/`to`."
      },
      {
        "name": "from",
        "type": "string",
        "required": false,
        "format": "date",
        "description": "First day, inclusive. Needs `to`; not with `window`."
      },
      {
        "name": "to",
        "type": "string",
        "required": false,
        "format": "date",
        "description": "Last day, inclusive. Not after today."
      },
      {
        "name": "expiresInDays",
        "type": "integer",
        "required": false,
        "default": 7,
        "min": 1,
        "max": 30,
        "description": "Link lifetime in days."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/analytics/reports",
      "body": {
        "recipientLabel": "Dana at Acme",
        "window": "28d",
        "expiresInDays": 14
      },
      "response": {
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
    },
    "notes": [
      "The report shows totals and the ten most-watched posts. It has no ids and no draft captions.",
      "The report omits `angle`; the CSV export has it.",
      "Needs only `analytics:read`.",
      "Period rules and errors match `GET /analytics/overview`.",
      "`window` echoes the period: `28d` for a window, `2026-04-01..2026-06-30` for a range.",
      "`periodStart` and `periodEnd` are inclusive, at microsecond precision, as `range` on GET /analytics/overview. For a range they start at the `from` date."
    ]
  },
  {
    "id": "delete-analytics-report",
    "resource": "analytics",
    "method": "DELETE",
    "path": "/analytics/reports/{id}",
    "summary": "Revoke a shared report link.",
    "description": "Revokes the link at once, including copies already shared. A second revoke keeps the first `revokedAt`.",
    "scope": "analytics:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The report id from the create call."
      }
    ],
    "example": {
      "path": "/analytics/reports/b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412",
      "response": {
        "success": true,
        "data": {
          "id": "b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412",
          "revokedAt": "2026-09-03T11:20:04Z"
        }
      }
    },
    "notes": [
      "An unknown id, or one belonging to another team, is `404 not_found`."
    ]
  },
  {
    "id": "get-trends",
    "resource": "trends",
    "method": "GET",
    "path": "/trends",
    "summary": "Read the daily trend library.",
    "description": "Sounds, formats, topics and hashtags per platform, refreshed daily. `observedAt` is when the entry was recorded.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "generations",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "query": [
      {
        "name": "platform",
        "type": "string",
        "required": false,
        "values": [
          "tiktok",
          "instagram",
          "youtube"
        ],
        "description": "Restricts to one network."
      },
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "values": [
          "sound",
          "format",
          "topic",
          "hashtag"
        ],
        "description": "Only this kind."
      },
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "One-based page number."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 20,
        "min": 1,
        "max": 100,
        "description": "Items per page."
      }
    ],
    "example": {
      "path": "/trends?platform=tiktok&kind=sound&limit=1",
      "response": {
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
    }
  },
  {
    "id": "get-webhooks",
    "resource": "webhooks",
    "method": "GET",
    "path": "/webhooks",
    "summary": "List webhook endpoints and their recent deliveries.",
    "description": "Each endpoint has its last five deliveries with every attempt: response status, latency and transport error. `status` is `active`, `paused` (by you) or `disabled` (by us after repeated failures; see `disabledReason`). The signing secret is not returned.",
    "scope": "webhooks:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/webhooks",
      "response": {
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
    },
    "notes": [
      "Delivery is at-least-once. Deduplicate on the `Looptake-Delivery` header (the delivery `id`, the same on every attempt)."
    ]
  },
  {
    "id": "post-webhooks",
    "resource": "webhooks",
    "method": "POST",
    "path": "/webhooks",
    "summary": "Create a webhook endpoint.",
    "description": "Events: `post.published`, `post.failed`, `content.ready`, `usage.threshold` and `lab.item.finished`. The response has the signing secret, once. Each delivery has `Looptake-Signature: t=<unix>,v1=<hex>`, an HMAC-SHA-256 over `<t>.<raw body>`. See /developers/docs/webhooks.",
    "scope": "webhooks:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "url",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "Where deliveries are posted. Must be HTTPS."
      },
      {
        "name": "events",
        "type": "array",
        "items": "string",
        "required": true,
        "values": [
          "post.published",
          "post.failed",
          "content.ready",
          "usage.threshold",
          "lab.item.finished"
        ],
        "description": "Events to receive. At least one."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Only events from this workspace."
      }
    ],
    "example": {
      "path": "/webhooks",
      "body": {
        "url": "https://northwind.example/hooks/looptake",
        "events": [
          "post.published",
          "post.failed"
        ]
      },
      "response": {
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
    },
    "notes": [
      "`secret` is returned only here.",
      "A second endpoint with the same URL is 409."
    ]
  },
  {
    "id": "patch-webhook",
    "resource": "webhooks",
    "method": "PATCH",
    "path": "/webhooks/{id}",
    "summary": "Correct an endpoint, or switch it back on.",
    "description": "Omitted fields are unchanged. `events` replaces the list; an empty array is `400 invalid_input`. `active: false` pauses deliveries. `active: true` resumes, also from `disabled`, and clears `disabledAt`, `disabledReason` and `failureCount`. `workspaceId` cannot be changed.",
    "scope": "webhooks:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The webhook id."
      }
    ],
    "body": [
      {
        "name": "url",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Where deliveries are posted. Must be HTTPS."
      },
      {
        "name": "events",
        "type": "array",
        "items": "string",
        "required": false,
        "values": [
          "post.published",
          "post.failed",
          "content.ready",
          "usage.threshold",
          "lab.item.finished"
        ],
        "description": "New event list, replacing the old one. At least one."
      },
      {
        "name": "active",
        "type": "boolean",
        "required": false,
        "description": "Turns delivery on or off. `true` also clears a disablement."
      }
    ],
    "example": {
      "path": "/webhooks/ae7ede5e-9f5a-42a3-8901-40b74b2130af",
      "body": {
        "events": [
          "post.published"
        ],
        "active": true
      },
      "response": {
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
    },
    "notes": [
      "The signing secret does not change.",
      "An empty body is `400 invalid_input`.",
      "Changing to a URL the team already uses is `409`."
    ]
  },
  {
    "id": "delete-webhook",
    "resource": "webhooks",
    "method": "DELETE",
    "path": "/webhooks/{id}",
    "summary": "Delete a webhook endpoint.",
    "description": "Stops deliveries at once. In-flight deliveries are not recalled. Delivery history and the secret are deleted; to pause instead, `PATCH` with `active: false`.",
    "scope": "webhooks:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The webhook id."
      }
    ],
    "example": {
      "path": "/webhooks/ae7ede5e-9f5a-42a3-8901-40b74b2130af",
      "response": {
        "success": true,
        "data": {
          "id": "ae7ede5e-9f5a-42a3-8901-40b74b2130af",
          "deleted": true
        }
      }
    }
  },
  {
    "id": "get-providers",
    "resource": "providers",
    "method": "GET",
    "path": "/providers",
    "summary": "List the provider kinds, the connections and the default models.",
    "description": "A connection is one provider account. Your team’s connections run your team’s jobs first, and the provider bills your team, so those jobs do not count against a plan. `kinds` lists what can be added. `defaults` gives the model each role runs on now. Keys are never returned: `keyHint` is the last four characters.",
    "scope": "providers:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "scope",
        "type": "string",
        "required": false,
        "values": [
          "team",
          "instance"
        ],
        "default": "team",
        "description": "Whose connections: your team’s, or the instance’s (a platform admin only)."
      }
    ],
    "example": {
      "path": "/providers",
      "response": {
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
    }
  },
  {
    "id": "post-providers",
    "resource": "providers",
    "method": "POST",
    "path": "/providers",
    "summary": "Add a provider connection and test it.",
    "description": "The key is sealed at rest and never returned. The connection is tested at once; `checkError` says why a test failed. A team adds hosted providers only; an instance admin also adds a local server (ComfyUI, a chat-completions-compatible server) with its `baseUrl`. Every process picks up the change within seconds.",
    "scope": "providers:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "scope",
        "type": "string",
        "required": false,
        "values": [
          "team",
          "instance"
        ],
        "default": "team",
        "description": "Whose connections: your team’s, or the instance’s (a platform admin only)."
      },
      {
        "name": "kind",
        "type": "string",
        "required": true,
        "values": [
          "openrouter",
          "fal",
          "replicate",
          "comfyui",
          "elevenlabs",
          "modelark",
          "gemini",
          "anthropic",
          "openai_compatible",
          "looptake_cloud"
        ],
        "description": "The provider. See `kinds` in GET /providers."
      },
      {
        "name": "label",
        "type": "string",
        "required": false,
        "description": "A name for the connection, unique for its owner. Defaults to the provider’s name."
      },
      {
        "name": "key",
        "type": "string",
        "required": false,
        "description": "The provider’s API key. Required except for a local server."
      },
      {
        "name": "baseUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "The server’s address. Instance connections only; required for ComfyUI and a chat-completions-compatible server."
      },
      {
        "name": "settings",
        "type": "object",
        "required": false,
        "description": "For a chat-completions-compatible server: `chatModels`, `vendor`, `speechModels`, `transcriptionModels`. Other kinds take none."
      }
    ],
    "example": {
      "path": "/providers",
      "body": {
        "kind": "fal",
        "key": "fal-key-…a1b2"
      },
      "response": {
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
    },
    "notes": [
      "A label the owner already uses is 409."
    ]
  },
  {
    "id": "patch-provider",
    "resource": "providers",
    "method": "PATCH",
    "path": "/providers/{id}",
    "summary": "Change a connection: label, key, address, settings, on or off, position.",
    "description": "Omitted fields are unchanged. A new key or address clears the last test. `enabled: false` stops new jobs on the connection; jobs it accepted still finish there. `position` orders connections: lower runs first. A connection from the environment changes only in the environment.",
    "scope": "providers:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The connection id."
      }
    ],
    "query": [
      {
        "name": "scope",
        "type": "string",
        "required": false,
        "values": [
          "team",
          "instance"
        ],
        "default": "team",
        "description": "Whose connections: your team’s, or the instance’s (a platform admin only)."
      }
    ],
    "body": [
      {
        "name": "label",
        "type": "string",
        "required": false,
        "description": "A new name."
      },
      {
        "name": "key",
        "type": "string",
        "required": false,
        "description": "A new key."
      },
      {
        "name": "baseUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "A new address. Empty returns to the provider’s default."
      },
      {
        "name": "settings",
        "type": "object",
        "required": false,
        "description": "New settings, replacing the old."
      },
      {
        "name": "enabled",
        "type": "boolean",
        "required": false,
        "description": "Run new jobs here or not."
      },
      {
        "name": "position",
        "type": "integer",
        "required": false,
        "min": 0,
        "max": 10000,
        "description": "The place in the default route order."
      }
    ],
    "example": {
      "path": "/providers/4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
      "body": {
        "enabled": false
      },
      "response": {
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
    }
  },
  {
    "id": "delete-provider",
    "resource": "providers",
    "method": "DELETE",
    "path": "/providers/{id}",
    "summary": "Remove a connection, its routes and the models added on it.",
    "description": "Jobs it accepted and has not finished can no longer be read and fail. Turn it off with PATCH first to let them finish.",
    "scope": "providers:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The connection id."
      }
    ],
    "query": [
      {
        "name": "scope",
        "type": "string",
        "required": false,
        "values": [
          "team",
          "instance"
        ],
        "default": "team",
        "description": "Whose connections: your team’s, or the instance’s (a platform admin only)."
      }
    ],
    "example": {
      "path": "/providers/4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
      "response": {
        "success": true,
        "data": {
          "id": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
          "deleted": true
        }
      }
    }
  },
  {
    "id": "post-provider-test",
    "resource": "providers",
    "method": "POST",
    "path": "/providers/{id}/test",
    "summary": "Test a connection with one cheap call.",
    "description": "Calls the provider once with the stored key (a model or key listing, never a generation) and records the result.",
    "scope": "providers:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The connection id."
      }
    ],
    "query": [
      {
        "name": "scope",
        "type": "string",
        "required": false,
        "values": [
          "team",
          "instance"
        ],
        "default": "team",
        "description": "Whose connections: your team’s, or the instance’s (a platform admin only)."
      }
    ],
    "example": {
      "path": "/providers/4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c/test",
      "response": {
        "success": true,
        "data": {
          "id": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
          "ok": true,
          "error": null,
          "checkedAt": "2026-12-13T09:00:00Z"
        }
      }
    }
  },
  {
    "id": "get-provider-routes",
    "resource": "providers",
    "method": "GET",
    "path": "/providers/routes",
    "summary": "Show the connections a model runs on, in the order they are tried.",
    "description": "A job runs on the first route that is on. It moves to the next only when the provider is down, throttles, refuses our key, is out of balance or does not serve the model; never when it refuses the input or may already have started the job. `listed: false` means the provider no longer lists the model, so the route is skipped.",
    "scope": "providers:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "model",
        "type": "string",
        "required": true,
        "description": "A model id from GET /models."
      },
      {
        "name": "scope",
        "type": "string",
        "required": false,
        "values": [
          "team",
          "instance"
        ],
        "default": "team",
        "description": "Whose connections: your team’s, or the instance’s (a platform admin only)."
      }
    ],
    "example": {
      "path": "/providers/routes?model=bytedance%2Fseedance-2.0",
      "response": {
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
    }
  },
  {
    "id": "post-provider-routes",
    "resource": "providers",
    "method": "POST",
    "path": "/providers/routes",
    "summary": "Set the order a model runs on your connections.",
    "description": "Replaces the model’s routes on the connections you own, in the order given. `enabled: false` keeps a connection off this model. `upstream` is the provider’s own id for the model, for one the bundled table does not know. Your team’s routes always run before the instance’s.",
    "scope": "providers:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "scope",
        "type": "string",
        "required": false,
        "values": [
          "team",
          "instance"
        ],
        "default": "team",
        "description": "Whose connections: your team’s, or the instance’s (a platform admin only)."
      },
      {
        "name": "model",
        "type": "string",
        "required": true,
        "description": "A model id from GET /models."
      },
      {
        "name": "routes",
        "type": "array",
        "items": "object",
        "required": true,
        "description": "Each `{connectionId, enabled?, upstream?}`, first tried first."
      }
    ],
    "example": {
      "path": "/providers/routes",
      "body": {
        "model": "vendor/video-b",
        "routes": [
          {
            "connectionId": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
            "enabled": true
          }
        ]
      },
      "response": {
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
    }
  },
  {
    "id": "post-provider-defaults",
    "resource": "providers",
    "method": "POST",
    "path": "/providers/defaults",
    "summary": "Choose the instance’s model for a role.",
    "description": "Roles: `chat_quality`, `chat`, `chat_fast`, `image`, `video`, `broll`, `avatar`, `motion_clone`, `speech`, `transcription`, `music`. `model: null` returns the role to the automatic choice: the first preferred model a connection serves. A platform admin only.",
    "scope": "providers:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "role",
        "type": "string",
        "required": true,
        "values": [
          "chat_quality",
          "chat",
          "chat_fast",
          "image",
          "video",
          "broll",
          "avatar",
          "motion_clone",
          "speech",
          "transcription",
          "music"
        ],
        "description": "What the model is for."
      },
      {
        "name": "model",
        "type": "string",
        "required": false,
        "description": "A model id of the kind the role needs, or a chat model id. Null for the automatic choice."
      }
    ],
    "example": {
      "path": "/providers/defaults",
      "body": {
        "role": "speech",
        "model": "vendor/speech-c"
      },
      "response": {
        "success": true,
        "data": {
          "role": "speech",
          "chosen": "vendor/speech-c",
          "model": "vendor/speech-c"
        }
      }
    }
  },
  {
    "id": "post-provider-models",
    "resource": "providers",
    "method": "POST",
    "path": "/providers/{id}/models",
    "summary": "Add a provider’s own model to the catalog.",
    "description": "Runs a model the catalog does not list: a local chat or speech model, or a ComfyUI workflow as an image or video model. Its id is `custom/<slug>`. A ComfyUI model needs `template`: the workflow in API format, where each input goes (`bind`), and the output nodes. `priceUsd` is per unit (image, second, 1,000 characters, minute or track); 0 for a free local model.",
    "scope": "providers:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The connection id."
      }
    ],
    "body": [
      {
        "name": "scope",
        "type": "string",
        "required": false,
        "values": [
          "team",
          "instance"
        ],
        "default": "team",
        "description": "Whose connections: your team’s, or the instance’s (a platform admin only)."
      },
      {
        "name": "slug",
        "type": "string",
        "required": true,
        "description": "Lowercase letters, digits, dots, dashes or underscores; the model id is `custom/<slug>`."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "description": "The name shown in the app."
      },
      {
        "name": "kind",
        "type": "string",
        "required": true,
        "values": [
          "video",
          "image",
          "edit",
          "upscale",
          "avatar",
          "speech",
          "transcription",
          "music"
        ],
        "description": "What the model makes."
      },
      {
        "name": "upstream",
        "type": "string",
        "required": true,
        "description": "The provider’s id for the model."
      },
      {
        "name": "template",
        "type": "object",
        "required": false,
        "description": "A ComfyUI workflow template: `workflow`, `bind`, `outputs`, `fps`, `framesPlusOne`."
      },
      {
        "name": "inputs",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "What it takes: `text`, `first_frame`, `reference`."
      },
      {
        "name": "aspectRatios",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Frame shapes it makes."
      },
      {
        "name": "durations",
        "type": "array",
        "items": "integer",
        "required": false,
        "description": "Seconds it makes, for video."
      },
      {
        "name": "voices",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Voice ids, for speech. The first is the default."
      },
      {
        "name": "priceUsd",
        "type": "number",
        "required": false,
        "min": 0,
        "max": 100,
        "description": "USD per unit. Default 0."
      }
    ],
    "example": {
      "path": "/providers/4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c/models",
      "body": {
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
      },
      "response": {
        "success": true,
        "data": {
          "id": "custom/flux-local",
          "connectionId": "4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c",
          "upstream": "flux-schnell"
        }
      }
    },
    "notes": [
      "A slug another connection uses is 409."
    ]
  },
  {
    "id": "delete-provider-model",
    "resource": "providers",
    "method": "DELETE",
    "path": "/providers/models",
    "summary": "Remove a model added on one of your connections.",
    "description": "Runs of it that are queued fail and refund.",
    "scope": "providers:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "model",
        "type": "string",
        "required": true,
        "description": "The model id, `custom/<slug>`."
      },
      {
        "name": "scope",
        "type": "string",
        "required": false,
        "values": [
          "team",
          "instance"
        ],
        "default": "team",
        "description": "Whose connections: your team’s, or the instance’s (a platform admin only)."
      }
    ],
    "example": {
      "path": "/providers/models?model=custom%2Fflux-local",
      "response": {
        "success": true,
        "data": {
          "id": "custom/flux-local",
          "deleted": true
        }
      }
    }
  },
  {
    "id": "post-brand-analyze",
    "resource": "brand",
    "method": "POST",
    "path": "/brand/analyze",
    "summary": "Re-derive the brand context.",
    "description": "Crawls the site again and rebuilds the brand context (identity, audience, tone, value propositions, angles, keywords, competitors, palette). Later generations use it. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.",
    "scope": "workspaces:write",
    "status": 202,
    "rateLimit": "default",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "url",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Site to read. Defaults to the workspace’s `websiteUrl`."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Workspace to rebuild. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/brand/analyze",
      "body": {
        "url": "https://northwind.example"
      },
      "response": {
        "success": true,
        "data": {
          "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
          "status": "analyzing",
          "statusUrl": "https://looptake.com/api/v1/workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c"
        }
      }
    },
    "notes": [
      "Poll GET /workspaces/{id} until `brandContext.refreshedAt` is later than this call."
    ]
  },
  {
    "id": "delete-brand",
    "resource": "brand",
    "method": "DELETE",
    "path": "/brand",
    "summary": "Delete the brand context.",
    "description": "Deletes the workspace’s brand context, for example after a crawl read the wrong site. A failed crawl does not replace a wrong context, so use this. A second delete is 404.",
    "scope": "workspaces:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Workspace to clear. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/brand?workspaceId=91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
      "response": {
        "success": true,
        "data": {
          "workspaceId": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c",
          "deleted": true
        }
      }
    },
    "notes": [
      "Only the brand context is deleted."
    ]
  },
  {
    "id": "get-models",
    "resource": "lab",
    "method": "GET",
    "path": "/models",
    "summary": "List every image, video and audio model with its price.",
    "description": "The catalog the Lab runs: every model with its kind, inputs, resolutions, durations, sound, reference limit, request `params`, tags and the provider’s USD list price by tier. `price.unit` is `second` (of video), `image`, `megapixel_second` (upscale), `thousand_characters` (1,000 characters of speech), `minute` (of audio to transcribe) or `track` (music). `price.estimate` is true where the provider bills by token or by second of speech, converted at 15 characters per second, and for music; the receipt decides. `price.imageInputUsd`, where present, is the price of each picture sent with a job (a reference, a frame or a picture to edit); a per-token price is converted at a high token count per picture. Speech models also list `voices` (stock voice ids, the first is the default) and `formats` (`mp3`, `pcm`). `voiceCloning: true` marks a speech model that clones a voice from a recording; `multiSpeaker: true` one that voices a dialogue in one request. Needs no key. POST /models/quote gives the price of a job.",
    "scope": "any",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "values": [
          "video",
          "image",
          "edit",
          "upscale",
          "avatar",
          "speech",
          "transcription",
          "music"
        ],
        "description": "Only models of this kind. `speech` is text to speech; `transcription` is speech to text."
      },
      {
        "name": "tag",
        "type": "string",
        "required": false,
        "description": "Only models with this tag, such as `realism`, `audio`, `cloning` or `lipsync`."
      },
      {
        "name": "available",
        "type": "boolean",
        "required": false,
        "description": "Only the models a provider this instance has set up serves now. Each model says `available` either way."
      }
    ],
    "example": {
      "path": "/models?kind=video&tag=dialogue",
      "response": {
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
    },
    "notes": [
      "Rates are the provider’s list prices. A run is quoted from the rate. It settles at the quote, or at the provider’s bill when that is higher, and never above what it held."
    ]
  },
  {
    "id": "post-models-quote",
    "resource": "lab",
    "method": "POST",
    "path": "/models/quote",
    "summary": "Price one job on one model.",
    "description": "What one job would take, in credits, before it runs: `usage.lane` is `metered` or `own_keys` (the team’s own provider key, which uses no credits); `usage.credits` is what the job takes and `usage.moreLikeThis` how many more fit in what is left. With billing off, `usage.costUsd` is the provider’s list price instead. A job is seconds of video, images, `characters` of text to speak, seconds of audio to transcribe, or music tracks, by the model’s `price.unit`. A run reserves 1.5 times the quote while it works, because token billing and minimum billing on short clips can put the receipt above the list price. `estimate: true` marks a price the receipt decides: token billing, speech billed by the second, and music. Send `images` to count the pictures the job sends.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "model",
        "type": "string",
        "required": true,
        "description": "A model id from GET /models."
      },
      {
        "name": "tier",
        "type": "string",
        "required": false,
        "description": "A resolution or quality the model offers. Default: its first listed tier."
      },
      {
        "name": "seconds",
        "type": "integer",
        "required": false,
        "min": 1,
        "description": "Seconds of output, for video. Default: the model’s first listed duration. For transcription, seconds of input audio. Default 60."
      },
      {
        "name": "audio",
        "type": "boolean",
        "required": false,
        "description": "Whether sound is generated. Default: on where the model makes sound."
      },
      {
        "name": "count",
        "type": "integer",
        "required": false,
        "min": 1,
        "max": 10,
        "description": "Images, for image models, or tracks, for music. Default 1."
      },
      {
        "name": "characters",
        "type": "integer",
        "required": false,
        "min": 1,
        "max": 100000,
        "description": "Characters of text to speak, for speech models. Default 1,000."
      },
      {
        "name": "images",
        "type": "integer",
        "required": false,
        "min": 0,
        "description": "Pictures sent with the job: references, frames and a picture to edit. Each adds the model’s `price.imageInputUsd`, once per job. Default 0."
      }
    ],
    "example": {
      "path": "/models/quote",
      "body": {
        "model": "vendor/video-e",
        "tier": "480p",
        "seconds": 4
      },
      "response": {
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
    }
  },
  {
    "id": "post-lab-runs",
    "resource": "lab",
    "method": "POST",
    "path": "/lab/runs",
    "summary": "Run one prompt on one to six models, or a clip or image tool.",
    "description": "Starts one item per model, all of one kind; a dub starts one item per target language, a caption run one item on its transcriber, and a clip tool one item that runs no model. Each item is quoted from the catalog and held at 1.5 times its quote before the work. When an item finishes its usage settles at its quote, or at the provider’s receipt when that is higher, and the rest of the hold goes back at once; a failed item releases everything. `draft: true` runs each model at its cheapest tier. One `tier` applies to every model that offers it; the others use their default. Poll GET /lab/runs/{id}.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "job, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "kind",
        "type": "string",
        "required": true,
        "values": [
          "video",
          "image",
          "edit",
          "upscale",
          "avatar",
          "speech",
          "voice",
          "music",
          "dub",
          "lipsync",
          "caption",
          "remix",
          "faceswap",
          "trim",
          "reframe",
          "sound",
          "speed",
          "grade",
          "join",
          "cutout",
          "relight",
          "expand",
          "resync"
        ],
        "description": "What the run makes. Every model must be of this kind, except that `voice` and `dub` take `speech` models, `caption` takes a `transcription` model tagged `timestamps`, `lipsync`, `remix` and `faceswap` take models with that tag, `resync` takes a model tagged `lipsync`, and `cutout`, `relight` and `expand` take `image` models that take a reference. The clip tools `trim`, `reframe`, `sound`, `speed`, `grade` and `join` take no model."
      },
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "max": 8000,
        "description": "The final prompt text, with any Director fields, look and camera moves already in it. For an avatar, the script; for speech, the text to speak. Required for image, video, edit, upscale, avatar, music, speech without `turns`, and a remix swap, where it says what to put in. Voice, dub, lipsync and resync fill a short default; for lipsync and resync it directs the motion. For a motion remix or a face swap it is extra direction, up to 7,500 characters, added to the instruction the model is sent. For relight, the light in your words, with or without `preset`; for expand, what fills the new area. Not used by caption, cutout or the clip tools. In an image or video prompt, `@handle` calls an element: see `POST /elements/resolve`."
      },
      {
        "name": "models",
        "type": "array",
        "items": "string",
        "required": false,
        "min": 1,
        "max": 6,
        "description": "One to six model ids from GET /models. Required except for caption, cutout, relight, expand and resync, which run on a default model when it is left out. Music takes one or two; a dub takes exactly one. Caption takes one transcriber tagged `timestamps`, such as `vendor/transcribe-a`. Cutout defaults to the cheapest image model that makes a transparent background; relight and expand to `vendor/image-c`; resync takes one model tagged `lipsync` and defaults to `vendor/avatar-a`. Not used by the clip tools."
      },
      {
        "name": "draft",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "Run each model at its cheapest tier."
      },
      {
        "name": "tier",
        "type": "string",
        "required": false,
        "description": "A resolution or quality, used by every model that offers it. Remix, faceswap, lipsync and resync take one too, such as `480p` or `720p`, and so do the image tools."
      },
      {
        "name": "seconds",
        "type": "integer",
        "required": false,
        "min": 1,
        "description": "Seconds of video. Required for edit and upscale: the length of the source clip. Required for voice and dub: the source length, 1 to 300. Required for lipsync with `audioUrl`: the recording’s length, 1 to 120; with `script` it may be left out. Required for resync: the clip’s length, 1 to 120. Required for caption: the clip’s length, 1 to 300. Required for remix and faceswap: the clip’s length, 1 to 30, and no longer than every model makes. Required for the clip tools: the clip’s length, 1 to 300; for join, the clips’ length together. For music, the track length, which must be one the model lists when it lists any. Not used by speech, which is quoted per character."
      },
      {
        "name": "aspectRatio",
        "type": "string",
        "required": false,
        "description": "Such as `9:16`. Every model must offer it. Required for reframe: `9:16`, `1:1`, `4:5` or `16:9`. Required for expand: the new frame."
      },
      {
        "name": "audio",
        "type": "boolean",
        "required": false,
        "description": "Set false to turn sound off on models that make it."
      },
      {
        "name": "count",
        "type": "integer",
        "required": false,
        "min": 1,
        "max": 10,
        "description": "Images per model, for image runs."
      },
      {
        "name": "seed",
        "type": "integer",
        "required": false,
        "min": 0,
        "max": 2147483647,
        "description": "The seed, 0 to 2147483647. Default: a random one in that range, kept on the run and on each item whose model takes a seed, so a finish can repeat it. A model that takes no seed refuses one you set and runs without the random one."
      },
      {
        "name": "references",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Reference image URLs, labelled in the prompt as A, B, C. An avatar takes the portrait and the voice recording here. A motion remix takes one picture, the character; a swap takes at most one, the thing to put in; a face swap takes one, the face."
      },
      {
        "name": "firstFrame",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "An image the clip starts on. Required for lipsync: the portrait, one face looking at the camera."
      },
      {
        "name": "lastFrame",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "An image the clip ends on."
      },
      {
        "name": "sourceVideoUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "The clip an edit, an upscale, a voice change, a dub, a caption run, a remix, a face swap, a resync or a clip tool other than join works on. A remix or face swap model fetches it, so it must be a public URL."
      },
      {
        "name": "sourceImageUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "Required for cutout, relight and expand: the picture to work on. The model fetches it, so it must be a public URL."
      },
      {
        "name": "sourceAudioUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "The recording a voice change or a dub works on. Voice and dub take exactly one of `sourceAudioUrl` and `sourceVideoUrl`."
      },
      {
        "name": "sourceLanguage",
        "type": "string",
        "required": false,
        "values": [
          "ar",
          "bg",
          "bn",
          "cs",
          "da",
          "de",
          "el",
          "en",
          "en-GB",
          "es-419",
          "es-ES",
          "et",
          "fi",
          "fil",
          "fr-CA",
          "fr-FR",
          "he",
          "hi",
          "hr",
          "hu",
          "id",
          "it",
          "ja",
          "ko",
          "lt",
          "lv",
          "ms",
          "nl",
          "no",
          "pl",
          "pt-BR",
          "pt-PT",
          "ro",
          "ru",
          "sk",
          "sl",
          "sv",
          "ta",
          "th",
          "tr",
          "uk",
          "ur",
          "vi",
          "zh-Hans"
        ],
        "description": "The language spoken in the source, for voice, dub and caption. Default: detected."
      },
      {
        "name": "voice",
        "type": "string",
        "required": false,
        "description": "A stock voice id, for speech, voice and dub. Each model that lists it speaks in it; the others use their default, the first they list. 400 when no model in `models` lists it. For lipsync and resync with `script`: a voice `speechModel` lists, default its first."
      },
      {
        "name": "voices",
        "type": "object",
        "required": false,
        "description": "A voice per model, for speech and voice, such as `{\"vendor/speech-a\": \"sarah\"}`. Each key must be in `models`, and each value a voice that model lists."
      },
      {
        "name": "instructions",
        "type": "string",
        "required": false,
        "max": 500,
        "description": "Delivery, for speech and voice: tone, pace, emotion. Sent to the models whose `params` has `instructions`; the others ignore it."
      },
      {
        "name": "voiceUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "A recording of one speaker, 10 to 30 seconds, to clone, for speech and voice. Every model must have `voiceCloning`. Not with `voice` or `voices`."
      },
      {
        "name": "turns",
        "type": "array",
        "items": "object",
        "required": false,
        "min": 2,
        "max": 40,
        "description": "A dialogue, for speech: 2 to 40 turns `{speaker, text, voice?, instructions?}`, with `speaker` up to 40 characters and `text` up to 2,000. Every model must have `multiSpeaker`. Each speaker gets its turn’s `voice` when the model lists it, else the model’s voices in order. A model that lists no voices needs a `voice` on every turn, as its provider names them. Without `prompt`, the prompt is the turns as `Speaker: text` lines."
      },
      {
        "name": "languages",
        "type": "array",
        "items": "string",
        "required": false,
        "min": 1,
        "max": 6,
        "values": [
          "ar",
          "bg",
          "bn",
          "cs",
          "da",
          "de",
          "el",
          "en",
          "en-GB",
          "es-419",
          "es-ES",
          "et",
          "fi",
          "fil",
          "fr-CA",
          "fr-FR",
          "he",
          "hi",
          "hr",
          "hu",
          "id",
          "it",
          "ja",
          "ko",
          "lt",
          "lv",
          "ms",
          "nl",
          "no",
          "pl",
          "pt-BR",
          "pt-PT",
          "ro",
          "ru",
          "sk",
          "sl",
          "sv",
          "ta",
          "th",
          "tr",
          "uk",
          "ur",
          "vi",
          "zh-Hans"
        ],
        "description": "Target languages, for dub: 1 to 6 different tags. One item per language, in this order."
      },
      {
        "name": "cloneVoice",
        "type": "boolean",
        "required": false,
        "description": "For dub: speak in the original speaker’s voice, cloned from a clean slice of the source. Default: true when the model has `voiceCloning` and no `voice` is set. 400 when true and the model cannot clone."
      },
      {
        "name": "subtitles",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "For dub: burn subtitles in the target language into the clip. Needs `sourceVideoUrl`."
      },
      {
        "name": "style",
        "type": "string",
        "required": false,
        "max": 200,
        "description": "For music: genre and instruments, such as `lo-fi hip hop, warm Rhodes, vinyl crackle`."
      },
      {
        "name": "bpm",
        "type": "integer",
        "required": false,
        "min": 40,
        "max": 240,
        "description": "For music: the tempo in beats per minute."
      },
      {
        "name": "key",
        "type": "string",
        "required": false,
        "max": 20,
        "description": "For music: the musical key, such as `A minor`."
      },
      {
        "name": "audioUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "For lipsync and resync: the recording the face speaks, 1 to 120 seconds. Send it or `script`, not both. The model fetches it, so it must be a public URL. For join: a music or voice track mixed under the clips, faded out at their end."
      },
      {
        "name": "audioSeconds",
        "type": "integer",
        "required": false,
        "min": 1,
        "max": 120,
        "description": "Required for resync with `audioUrl`: the recording’s length, which the item is priced on."
      },
      {
        "name": "script",
        "type": "string",
        "required": false,
        "max": 1800,
        "description": "For lipsync and resync, in place of `audioUrl`: words `speechModel` speaks first, about two minutes at most. The item is priced on the time it takes to say, one second per 15 characters, plus the speech."
      },
      {
        "name": "speechModel",
        "type": "string",
        "required": false,
        "description": "For lipsync and resync with `script`: the speech model that says it. Default: the instance’s default speech model. GET /models?kind=speech lists them."
      },
      {
        "name": "frameSeconds",
        "type": "number",
        "required": false,
        "min": 0,
        "description": "For resync: the time of the frame to animate, in seconds from the start, below `seconds`. Default: the frame Looptake picks."
      },
      {
        "name": "resyncLips",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "For dub: re-animate the speaker to each language with the default lip-sync model, from one frame of the clip. Needs `sourceVideoUrl`, one person talking, and `seconds` up to 120."
      },
      {
        "name": "captions",
        "type": "object",
        "required": false,
        "description": "For caption: how the captions look, `{style, position, size, color, accent}`, each optional. `style` is `highlight` (default), `pop`, `bounce`, `typewriter`, `outline`, `box`, `glass`, `gradient`, `neon` or `minimal`; `position` is `bottom` (default), `middle` or `top`; `size` is `s`, `m` (default) or `l`; `color` (the text) and `accent` (the spoken word, the box, the glow or the gradient’s end) are `#rrggbb` and default to the style’s own colours."
      },
      {
        "name": "lines",
        "type": "array",
        "items": "object",
        "required": false,
        "min": 1,
        "max": 600,
        "description": "For caption: edited lines to burn, `{start, end, text, words?}` with times in seconds and `words` as `{text, start, end}`. Lines are in order and do not overlap; `text` is at most 200 characters. With `lines` the clip is not transcribed and the item is quoted and charged 0. Start from an item’s `transcript.lines`."
      },
      {
        "name": "mode",
        "type": "string",
        "required": false,
        "values": [
          "motion",
          "swap",
          "extract",
          "remove"
        ],
        "description": "Required for remix and sound. Remix: `motion`, the character in `references` performs the clip’s moves, on video models only; `swap`, the thing `prompt` names is replaced, after the picture in `references` when there is one (video models only), else on any remix model. Sound: `extract` gives the sound as an MP3; `remove` gives the clip with no sound."
      },
      {
        "name": "consent",
        "type": "boolean",
        "required": false,
        "description": "Required for faceswap, and must be true: \"I have the right to use this face. I will not use it to impersonate or mislead anyone.\" Stored on the run as `params.consent`, `{text, acceptedAt}`."
      },
      {
        "name": "start",
        "type": "number",
        "required": false,
        "min": 0,
        "description": "Required for trim: where the cut starts, in seconds from the start of the clip."
      },
      {
        "name": "end",
        "type": "number",
        "required": false,
        "min": 0,
        "description": "Required for trim: where the cut ends, in seconds, after `start` and within `seconds`. A cut is at least 0.5 seconds."
      },
      {
        "name": "fit",
        "type": "string",
        "required": false,
        "values": [
          "crop",
          "pad"
        ],
        "default": "crop",
        "description": "For reframe. `crop` cuts the new frame out of the clip; `pad` shows the whole clip over a blurred copy of itself."
      },
      {
        "name": "position",
        "type": "number",
        "required": false,
        "min": 0,
        "max": 1,
        "default": 0.5,
        "description": "For reframe with `fit: crop`: where across the clip the frame sits, from 0 (the left edge) to 1 (the right)."
      },
      {
        "name": "speed",
        "type": "number",
        "required": false,
        "min": 0.5,
        "max": 2,
        "description": "Required for speed: how many times as fast the clip plays, 0.5 to 2, to two decimals. The sound keeps its pitch."
      },
      {
        "name": "preset",
        "type": "string",
        "required": false,
        "values": [
          "warm",
          "cool",
          "mono",
          "noir",
          "faded",
          "contrast",
          "vivid",
          "vhs",
          "film",
          "golden-hour",
          "softbox",
          "neon",
          "overcast",
          "candle"
        ],
        "description": "Required for grade: a colour preset, `warm`, `cool`, `mono`, `noir`, `faded`, `contrast`, `vivid`, `vhs` or `film` (grain, softness and lifted blacks that take the clean AI sheen off). For relight: a light, `golden-hour`, `softbox`, `neon`, `overcast` or `candle`; a relight needs `preset`, `prompt` or both."
      },
      {
        "name": "clips",
        "type": "array",
        "items": "string",
        "required": false,
        "min": 2,
        "max": 10,
        "description": "Required for join: 2 to 10 clip URLs, in the order they play. `seconds` is their length together, at most 300."
      },
      {
        "name": "onBeat",
        "type": "boolean",
        "required": false,
        "description": "For join with `audioUrl`: end each clip on the last beat of the track it reaches, so every cut lands on the music. A clip that reaches no beat plays whole, and a track with no steady beat is joined as it is."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/lab/runs",
      "body": {
        "kind": "video",
        "prompt": "Phone footage at night: a raccoon behind a café counter wipes the steam wand and sighs at the camera.",
        "models": [
          "vendor/video-e",
          "vendor/video-c"
        ],
        "draft": true,
        "seconds": 4,
        "aspectRatio": "9:16"
      },
      "response": {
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
    },
    "notes": [
      "402 `usage_limit_reached` when the period cannot hold every item; nothing is reserved.",
      "Items past the plan’s parallel-job limit wait as `queued` and start in the order they were created as running items finish. Free runs 1 at once, Starter 2, Plus 4, Ultra 8, Team 3 a seat and Scale 4 a seat. With billing off there is no limit.",
      "429 with `Retry-After` only when the team already has 100 items queued or running.",
      "Webhook `lab.item.finished` fires once per item that succeeds.",
      "Speech: one to six speech models speak `prompt`, or the dialogue in `turns`. Quoted per character of the text and the instructions. Each item gives one MP3.",
      "Voice change: the source is transcribed with the default transcription model, then each speech model speaks each segment again, fitted to its time slot. Quoted as the transcription plus 15 characters of speech per second of source.",
      "Music: one or two music models; `style`, `bpm`, `key` and `seed` steer the track. Quoted from the list price per track. Each item gives one MP3.",
      "Dub: one speech model and one item per language. The source is transcribed, the chat model translates each segment to fit its time slot, and the speech model speaks it, fitted with tempo between 0.85x and 1.25x and mixed over the original track, which plays at about -18 dB. Quoted from the transcription, $0.005 per started minute of translation, and 15 characters of speech per second of source.",
      "Voice change and dub of a recording give one MP3. Of a clip, they give the clip with its voice track replaced, with burned subtitles when a dub sets `subtitles`, plus the new track as an MP3.",
      "Lipsync: a model tagged `lipsync` animates the portrait in `firstFrame` to the recording in `audioUrl`, or to `script` spoken first by `speechModel`. Quoted per second of speech at the tier, as an avatar, plus the script’s speech per character. Each item gives one video, as long as the speech, plus the spoken script as an MP3.",
      "Resync: one frame of the clip is re-animated to new speech by a model tagged `lipsync`. The head and face move with the speech and the hands can move too; the clothes and background come from that frame, and the clip’s own motion is not kept. The frame is the one at `frameSeconds`, else the sharpest of those with the most face-coloured area near the centre, picked with ffmpeg at no charge. Quoted as a lipsync of the speech. Each item gives one video at the model’s ratio closest to the clip, plus the spoken script as an MP3; its `params` gain `frameSeconds` and `frameUrl`, the frame that was animated.",
      "Dub with `resyncLips`: after each language is dubbed, a frame of the clip is re-animated to the new voice as in a resync, and the dubbed track and any subtitles go back on. The quote adds the lip-sync model per second of the clip to each language. With two or more people talking, the one face in the frame speaks every line.",
      "Voice, dub and music quotes are estimates. Each item is billed from the sum of its receipts (transcription, chat model and every speech call), up to the hold.",
      "Caption: the transcriber hears the clip with each word’s time, the words are cut into short lines, and the lines are burned into the clip in the `captions` look. The item gives the captioned clip and keeps what it heard as `transcript`. Quoted per minute of the clip from the transcriber’s rate. Send the edited `transcript.lines` back as `lines` to burn them again for nothing.",
      "Remix: a video model gets the clip and the picture as references and makes a clip as long as the source, at the ratio closest to it; the source’s sound goes back on. An edit model (swap without a picture) works on the clip itself and keeps its sound. Quoted from the tier’s rate for the seconds made plus the seconds read; an edit model for the seconds read.",
      "Face swap: a model tagged `faceswap` puts the face in `references` on the person in the clip. Quoted and returned like a remix.",
      "Some models refuse a picture or clip that may show a real person, or a known character or brand. The item fails with that reason and its credits are released in full.",
      "Clip tools: `trim`, `reframe`, `sound`, `speed`, `grade` and `join` run only ffmpeg on Looptake’s workers. They call no model, so the item is quoted and reserve nothing, even when the period is used up. Each gives one clip as H.264 and AAC in an MP4, or one MP3 for a sound extract. A team may start 20 clip tool runs in 5 minutes, on top of the studio window; the 21st is a 429 with `Retry-After`. A source longer than `seconds` fails the item.",
      "Trim cuts `start` to `end`. Reframe makes 1080x1920, 1080x1080, 1080x1350 or 1920x1080. Speed keeps the pitch of the sound. Grade puts one colour preset on the picture. Join fits every clip to the first one’s shape (at most 1920 by 1080) at 30 fps, plays them in order and mixes `audioUrl` under their sound at half volume, or at full volume when no clip has sound. With `onBeat`, the worker finds the track’s beats and ends each clip on one.",
      "Image tools: `cutout`, `relight` and `expand` send `sourceImageUrl` to each image model with a fixed instruction and give one picture each. They are quoted as one image at the model’s tier and settle at the receipt. Cutout gives a PNG with a transparent background: a model whose `params` has `background` is asked for one; any other model puts the subject on flat green, which is keyed out. A cutout with no clear pixels fails and its usage is released. Relight and cutout ask for the ratio closest to the picture’s; expand asks for `aspectRatio`.",
      "A field the kind does not use is a 400, such as \"`bpm` is not used by this run’s `kind`.\" `voiceUrl` with `voice` or `voices` is a 400."
    ]
  },
  {
    "id": "get-lab-runs",
    "resource": "lab",
    "method": "GET",
    "path": "/lab/runs",
    "summary": "List a workspace’s runs, newest first, filtered.",
    "description": "Each run with its items, their status, quote, bill, `params`, outputs and marks (`liked`, `downloadedAt`). An output is an `image`, a `video` or an `audio` file. Outputs are in Looptake’s own storage. The filters combine. `pagination.total` counts the runs that pass them, and `pagination.nextCursor` starts the next page (`null` on the last). Send it back as `cursor` to page without repeats while new runs start.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": true,
    "query": [
      {
        "name": "cursor",
        "type": "string",
        "required": false,
        "description": "The `nextCursor` of the page before. With it, `page` is ignored."
      },
      {
        "name": "page",
        "type": "integer",
        "required": false,
        "default": 1,
        "min": 1,
        "description": "Page number, from 1, when there is no cursor."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "default": 25,
        "min": 1,
        "max": 100,
        "description": "Runs per page."
      },
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "description": "Run kinds, separated by commas: `lipsync,avatar`."
      },
      {
        "name": "model",
        "type": "string",
        "required": false,
        "description": "A catalog id. Runs with an item on that model."
      },
      {
        "name": "from",
        "type": "string",
        "required": false,
        "format": "date-time",
        "description": "Started at or after this instant."
      },
      {
        "name": "to",
        "type": "string",
        "required": false,
        "format": "date-time",
        "description": "Started before this instant. Must be after `from`."
      },
      {
        "name": "failed",
        "type": "boolean",
        "required": false,
        "description": "`false` hides runs whose every item failed; `true` lists only those."
      },
      {
        "name": "liked",
        "type": "boolean",
        "required": false,
        "description": "Runs with a liked item, or with none."
      },
      {
        "name": "downloaded",
        "type": "boolean",
        "required": false,
        "description": "Runs with a downloaded item, or with none."
      },
      {
        "name": "search",
        "type": "string",
        "required": false,
        "description": "Words in the prompt, any case, taken literally. At most 100 characters."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/lab/runs?limit=1&liked=true",
      "response": {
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
    }
  },
  {
    "id": "get-lab-run",
    "resource": "lab",
    "method": "GET",
    "path": "/lab/runs/{id}",
    "summary": "Read one run and its items.",
    "description": "Items move `queued`, `running`, then `succeeded` or `failed`. A succeeded item carries `outputs` and its `lane`; its usage settles at its quote, or at the provider’s receipt when that is higher. A failed one carries `error` and its usage is released in full. The run’s `params` also carries the speech, dub, music, lip-sync, caption, remix and face swap fields that were sent.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The run id from POST /lab/runs."
      }
    ],
    "example": {
      "path": "/lab/runs/5d8f2c1a-7b3e-4c9d-8e1f-2a3b4c5d6e7f",
      "response": {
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
    },
    "notes": [
      "Each item’s `params` holds what is particular to it: `{\"voice\": \"george\"}` or `{\"clone\": true}` for speech and voice, `{\"language\": \"es-ES\"}` with `voice` or `clone` for a dub, and `{}` for the other kinds.",
      "An audio output is `{url, kind: \"audio\", seconds}`, an MP3. A voice change or dub of a clip has two outputs: the video, then its new track as audio.",
      "A succeeded caption item carries `transcript`: `{language?, lines: [{start, end, text, words?}]}`, times in seconds. It is `null` on every other item."
    ]
  },
  {
    "id": "post-lab-item-finish",
    "resource": "lab",
    "method": "POST",
    "path": "/lab/items/{id}/finish",
    "summary": "Finish a draft at the final tier, or upscale it.",
    "description": "Starts a new run with one item: the same model, prompt, seed and references at the model’s highest tier (or `tier`), or, with `upscale: true`, the item’s clip sent to the upscale model. The finish is held and billed like any run; the draft is not charged again.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "job, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "A succeeded item id from a run."
      }
    ],
    "body": [
      {
        "name": "tier",
        "type": "string",
        "required": false,
        "description": "The tier to finish at. Default: the model’s highest."
      },
      {
        "name": "upscale",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "Send the clip to the upscale model instead."
      }
    ],
    "example": {
      "path": "/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d/finish",
      "body": {},
      "response": {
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
    },
    "notes": [
      "409 when the item has not succeeded, or already ran at the tier asked for.",
      "409 for speech, voice, music, dub, lipsync and resync items: only image and video takes can be finished."
    ]
  },
  {
    "id": "patch-lab-item",
    "resource": "lab",
    "method": "PATCH",
    "path": "/lab/items/{id}",
    "summary": "Like a take, take the like back, or record a download.",
    "description": "Marks one succeeded item. `liked` sets or clears the mark, and the item’s copies in the asset library take the same mark. `downloaded: true` stamps `downloadedAt` with the time of the request. `GET /lab/runs` filters on both. The answer is the item, with its `runId`.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "A succeeded item id from a run."
      }
    ],
    "body": [
      {
        "name": "liked",
        "type": "boolean",
        "required": false,
        "description": "Like the take, or take the like back."
      },
      {
        "name": "downloaded",
        "type": "boolean",
        "required": false,
        "description": "Only `true`: records a download now."
      }
    ],
    "example": {
      "path": "/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d",
      "body": {
        "liked": true
      },
      "response": {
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
    },
    "notes": [
      "Send `liked`, `downloaded` or both. An empty body, or `downloaded: false`, is `400 invalid_input`.",
      "409 when the item has not succeeded: a queued, running or failed take has no file to like or download."
    ]
  },
  {
    "id": "get-lab-item-share",
    "resource": "lab",
    "method": "GET",
    "path": "/lab/items/{id}/share",
    "summary": "Read a take’s public link.",
    "description": "The take’s share link, or `null` when it is not shared. `url` opens a page with the media, the title, the model and, when `showPrompt` is true, the prompt. `embedUrl` is a player for an iframe. Both carry Open Graph and oEmbed tags, so a post that holds the link shows a player.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "An item id from a run."
      }
    ],
    "example": {
      "path": "/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d/share",
      "response": {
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
    }
  },
  {
    "id": "post-lab-item-share",
    "resource": "lab",
    "method": "POST",
    "path": "/lab/items/{id}/share",
    "summary": "Share a take by link, or change its link.",
    "description": "Makes a public link to one succeeded take, or changes the title and prompt setting of the link it has. The link stays the same. A new link is titled with the model’s name and hides the prompt. Anyone with the address sees the take’s outputs, its title and its model, and nothing else of the account.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "A succeeded item id from a run."
      }
    ],
    "body": [
      {
        "name": "title",
        "type": "string",
        "required": false,
        "description": "The title the page shows, 1 to 120 characters. Default: the model’s name, or the title the link has."
      },
      {
        "name": "showPrompt",
        "type": "boolean",
        "required": false,
        "description": "Whether the page shows the prompt. Default: false, or the setting the link has."
      }
    ],
    "example": {
      "path": "/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d/share",
      "body": {
        "title": "Fox in the snow",
        "showPrompt": true
      },
      "response": {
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
    },
    "notes": [
      "409 when the item has not succeeded.",
      "Revoke and share again for a new address."
    ]
  },
  {
    "id": "delete-lab-item-share",
    "resource": "lab",
    "method": "DELETE",
    "path": "/lab/items/{id}/share",
    "summary": "Revoke a take’s public link.",
    "description": "Deletes the link. The page and the player answer 404 at once, and the address never works again. `revoked` is false when the take had no link.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "An item id from a run."
      }
    ],
    "example": {
      "path": "/lab/items/0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d/share",
      "response": {
        "success": true,
        "data": {
          "revoked": true
        }
      }
    }
  },
  {
    "id": "post-lab-advise",
    "resource": "lab",
    "method": "POST",
    "path": "/lab/advise",
    "summary": "Rank the models that can make a shot.",
    "description": "The Model Advisor. Models that cannot meet the length, tier, reference count or sound are excluded first, each with the reason. The rest are ranked with a fit score from 0 to 100, a reason and the price; `budgetPick` is the cheapest that fits `budgetUsd`. When the ranking model does not answer, the ranking falls back to tags and price (`rankedBy: \"tags\"`) and bills nothing. Prices are quotes, as POST /models/quote gives them. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": true,
        "max": 2000,
        "description": "The shot, in your words."
      },
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "default": "video",
        "values": [
          "video",
          "image",
          "edit",
          "upscale",
          "avatar"
        ],
        "description": "What the shot needs."
      },
      {
        "name": "seconds",
        "type": "integer",
        "required": false,
        "min": 1,
        "description": "Length in seconds. Models that cannot make it are excluded."
      },
      {
        "name": "tier",
        "type": "string",
        "required": false,
        "description": "A resolution or quality the shot needs."
      },
      {
        "name": "references",
        "type": "integer",
        "required": false,
        "min": 0,
        "description": "How many references the shot attaches."
      },
      {
        "name": "audio",
        "type": "boolean",
        "required": false,
        "description": "Set true when the shot needs sound."
      },
      {
        "name": "budgetUsd",
        "type": "number",
        "required": false,
        "min": 0,
        "description": "The most one job should cost, in USD."
      }
    ],
    "example": {
      "path": "/lab/advise",
      "body": {
        "prompt": "Phone footage of a raccoon at a café counter, talking to camera.",
        "kind": "video",
        "seconds": 8,
        "references": 1,
        "audio": true,
        "budgetUsd": 1
      },
      "response": {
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
    }
  },
  {
    "id": "post-lab-compose",
    "resource": "lab",
    "method": "POST",
    "path": "/lab/compose",
    "summary": "Write the Director fields for an idea.",
    "description": "\"Write it for me\", and Revise. Expands a one-line idea into the Director fields (video: goal, cast, set, timecoded beats, look, camera, sound, continuity; image: shot, subject, place, light, surface, mood), renders them into the prompt with the look and camera moves after, and scores the idea on the Twist meter: 0 Expected, 1 Out of place, 2 Out of place, with attitude, 3 Out of place, with feeling. To revise a take, send the `prompt` it was made with and `notes` on what to change: the fields come back with every change made and the rest kept. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "idea",
        "type": "string",
        "required": false,
        "max": 2000,
        "description": "The idea, in one line. Required unless `prompt` and `notes` revise a take."
      },
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "default": "video",
        "values": [
          "video",
          "image"
        ],
        "description": "Which Director form to write."
      },
      {
        "name": "look",
        "type": "string",
        "required": false,
        "description": "The chosen look’s prompt text. Added after the fields."
      },
      {
        "name": "moves",
        "type": "array",
        "items": "string",
        "required": false,
        "max": 10,
        "description": "The chosen camera moves’ prompt texts. Added after the camera field."
      },
      {
        "name": "director",
        "type": "object",
        "required": false,
        "description": "Camera moves and Director controls by id, from GET /camera-moves: `{moves, genre, era, body, lens, aperture, light, grade, ramp, pacing}`. Their text goes after `look` and `moves`. At most three moves."
      },
      {
        "name": "cast",
        "type": "array",
        "items": "object",
        "required": false,
        "max": 6,
        "description": "Attached references, `{label, description}`, kept by label."
      },
      {
        "name": "seconds",
        "type": "integer",
        "required": false,
        "min": 1,
        "description": "The clip length the beats fit."
      },
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "max": 8000,
        "description": "With `notes`: the prompt of the take to do again, as `GET /lab/runs/{id}` gives it."
      },
      {
        "name": "notes",
        "type": "string",
        "required": false,
        "max": 1000,
        "description": "With `prompt`: what to change in the take, in plain words, such as \"Open on his face. The line sounds stiff.\""
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/lab/compose",
      "body": {
        "idea": "A raccoon runs the late shift at a café",
        "kind": "video",
        "seconds": 8
      },
      "response": {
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
    },
    "notes": [
      "503 when the writing model does not answer. Nothing is charged."
    ]
  },
  {
    "id": "post-lab-brief",
    "resource": "lab",
    "method": "POST",
    "path": "/lab/brief",
    "summary": "Plan a plain brief into Lab runs.",
    "description": "The Brief. Send the conversation; a planner reads the catalog, prices, recipes, Looks, the team’s references, its usage, recent runs, trends, the workspace’s posts with the most views, its connected accounts and its plans’ results, and answers with a short `reply` and proposed `actions`. It starts and posts nothing: run a `run` card with POST /lab/runs, load a `recipe` card in the Lab, send a `finish` card to POST /lab/items/{id}/finish, or run a `plan` card with POST /lab/chains. A `plan` card chains up to 8 steps, each priced, and may end with a post step; its `sources` cite the trends and posts it builds on. Each card carries `estimateUsd`, the price of running it. A card model that is not in the catalog, or cannot take the card’s settings, is dropped and the reply says so. `budgetUsd` is the budget the planner read in the conversation, and `totalUsd` the sum of the cards. The planner is counted at the model’s receipt; `402 usage_limit_reached` when the period is used up.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "messages",
        "type": "array",
        "items": "object",
        "required": true,
        "max": 30,
        "description": "The conversation, oldest first: `{role, content}` with `role` `user` or `assistant`, each up to 4,000 characters. The last is the customer’s. Only the last 30 are read."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace’s looks, references and runs to read. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/lab/brief",
      "body": {
        "messages": [
          {
            "role": "user",
            "content": "3 TikTok ads for my orange water bottle, realistic, under $5 total"
          }
        ]
      },
      "response": {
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
    },
    "notes": [
      "400 when `messages` is empty, a turn is not `user` or `assistant`, a turn is blank or longer than 4,000 characters, or the last turn is not the customer’s.",
      "The planner calls at most 8 read-only tools per answer, and the JSON answer comes within about 50 seconds: when time runs short, the planner answers with what it has.",
      "Ask how a post or plan did and the planner reads the post’s views, likes, comments, shares and saves, compares them with the workspace’s median, and proposes the next variant as a new `plan` card.",
      "A story of several shots (a trailer, a cutscene, a montage) comes back as one `plan` card: a music step, a video step per shot, a join with `onBeat` and a film grade. Each concept is written with the team’s character, set and prop references, and a `run` card or a video step that names it carries their pictures in `references`, so the people and places stay the same from shot to shot.",
      "With `Accept: application/x-ndjson` the answer streams: 200 at once, then one JSON object per line: `{\"type\":\"step\",\"label\":\"Checking the price on Video E\"}` as each tool call starts, `{\"type\":\"ping\"}` at least every 8 seconds, and last `{\"type\":\"done\", ...the answer...}` or `{\"type\":\"error\",\"message\":\"...\"}`. A streamed plan may take up to 3 minutes.",
      "503 when the planning model does not answer. Nothing is charged."
    ]
  },
  {
    "id": "post-lab-chains",
    "resource": "lab",
    "method": "POST",
    "path": "/lab/chains",
    "summary": "Run a plan: up to 8 steps, each on the last one’s output.",
    "description": "Runs a `plan` card from POST /lab/brief, or steps you write. Each step is a `tool` (a Lab kind such as `video`, `caption` or `reframe`, or `post`), the earlier steps it takes its inputs from by number in `from`, and `settings`: the POST /lab/runs fields for that kind, with one model, and without the inputs `from` fills. Every step is checked and priced again before anything starts. The steps that take no input start now; each other step starts on our servers when its inputs succeed, holds 1.5 times its quote then, and is billed from the receipt. A failed step stops the plan: its hold comes back and the steps after it never start. A `post` step makes a scheduled post of its input video, or one that waits for approval when the workspace asks for approval. Poll GET /lab/chains/{id}.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "step, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "title",
        "type": "string",
        "required": true,
        "max": 120,
        "description": "What the plan makes, in a few words."
      },
      {
        "name": "steps",
        "type": "array",
        "items": "object",
        "required": true,
        "max": 8,
        "description": "In order: `{tool, from, settings}`. `from` names earlier steps by number; the first step is 1. A post step’s settings are `accounts` (connected account ids), `at` (an ISO 8601 instant in the future), `timezone`, `caption`, `hashtags` and `madeForKids`."
      },
      {
        "name": "sources",
        "type": "array",
        "items": "object",
        "required": false,
        "max": 6,
        "description": "What the plan builds on, as the Brief cited it: `{kind, id, label}` with `kind` `trend` or `post`."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/lab/chains",
      "body": {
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
      },
      "response": {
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
    },
    "notes": [
      "400 names the step that is wrong: `Step 2: A join takes 2 to 10 earlier videos and at most one earlier track.` Edit, remix, face swap, voice change and avatar runs cannot be steps.",
      "402 when the period cannot hold every step at once. 403 when a plan with a post step runs on a key without `posts:write`.",
      "A plan has at most one post step, and nothing can take a post as its input. A video that is ready after the post’s time posts when it is ready.",
      "Clip tools (trim, reframe, sound, speed, grade, join) cost nothing and count against the clip tools window."
    ]
  },
  {
    "id": "get-lab-chain",
    "resource": "lab",
    "method": "GET",
    "path": "/lab/chains/{id}",
    "summary": "Read one plan and where each step is.",
    "description": "Steps move `waiting`, `running`, then `succeeded`, `failed` or `skipped`. A running step names its `runId` and `itemId`, so GET /lab/runs/{id} shows its take; a succeeded one carries `result`, the output the next step took. A failed plan names `failedStep` and why in `error`; the steps after it are `skipped`. A succeeded post step names its `postId`, also on the plan.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The plan id from POST /lab/chains."
      }
    ],
    "example": {
      "path": "/lab/chains/3c9d2e1f-8a7b-4c6d-9e0f-1a2b3c4d5e6f",
      "response": {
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
    },
    "notes": [
      "A plan still running after a day stops: the step still going fails it."
    ]
  },
  {
    "id": "get-camera-moves",
    "resource": "presets",
    "method": "GET",
    "path": "/camera-moves",
    "summary": "List the camera moves and the Director controls.",
    "description": "Every camera move (id, name, summary, the prompt text it adds, group, the models that do it well, a good length and a preview clip) and every Director control: genre, era, camera body, lens, aperture, light, grade, speed ramp and pacing, each with its options. Send the ids as `director` to POST /lab/compose, or put them in a step of an app. Needs no key.",
    "scope": "any",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/camera-moves",
      "response": {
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
    }
  },
  {
    "id": "get-apps",
    "resource": "presets",
    "method": "GET",
    "path": "/apps",
    "summary": "List the one-click apps this instance can run.",
    "description": "Each app: what it asks for (`inputs`: image, video, audio, character, product, location, text, url or choice), its steps with the model this instance runs each on, and `estimateUsd`, the price of a run at its defaults (a clip input priced at 5 seconds). An app whose step no model here can run is left out; `all=true` lists it too, with `available: false` and `needs`, why. Needs no key.",
    "scope": "any",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "all",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "Also list the apps this instance cannot run yet."
      }
    ],
    "example": {
      "path": "/apps",
      "response": {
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
    }
  },
  {
    "id": "get-effects",
    "resource": "presets",
    "method": "GET",
    "path": "/effects",
    "summary": "List the effects this instance can run.",
    "description": "Effects are one-step presets: a photo, a clip or an Element in, one clip or picture out (melt, disintegrate, tiny me, security cam). The same shape as GET /apps, with `kind: effect`. Run one with POST /apps/{id}/runs. Needs no key.",
    "scope": "any",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "all",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "Also list the effects this instance cannot run yet."
      }
    ],
    "example": {
      "path": "/effects",
      "response": {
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
    }
  },
  {
    "id": "get-app",
    "resource": "presets",
    "method": "GET",
    "path": "/apps/{id}",
    "summary": "Read one app or effect, and why it is hidden when it is.",
    "description": "The shape GET /apps lists, for one app or effect, also when this instance cannot run it (`available: false`, `needs`). Needs no key.",
    "scope": "any",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "description": "An app or effect id from GET /apps or GET /effects, such as `headshot` or `melt`."
      }
    ],
    "example": {
      "path": "/apps/headshot",
      "response": {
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
    },
    "notes": [
      "404 for an id that is neither an app nor an effect."
    ]
  },
  {
    "id": "post-app-run",
    "resource": "presets",
    "method": "POST",
    "path": "/apps/{id}/runs",
    "summary": "Run an app or an effect as one Lab plan.",
    "description": "Fills the app’s steps from `inputs`, picks each step’s model from this instance’s catalog, and runs the steps as a plan, exactly as POST /lab/chains does: each step holds 1.5 times its quote of the month when it starts and settles at the quote or the higher receipt, and a failed step stops the plan and releases its hold. Media inputs are https URLs (an Element input takes its picture). Answers with the plan; poll GET /lab/chains/{id}.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "step, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "description": "An app or effect id from GET /apps or GET /effects, such as `headshot` or `melt`."
      }
    ],
    "body": [
      {
        "name": "inputs",
        "type": "object",
        "required": true,
        "description": "One string per input `key`. An empty optional text takes its placeholder, an empty choice its first option."
      },
      {
        "name": "seconds",
        "type": "integer",
        "required": false,
        "min": 1,
        "description": "The length of the clip input, in seconds. Required when the app takes a clip."
      },
      {
        "name": "consent",
        "type": "boolean",
        "required": false,
        "description": "Required as `true` for an app with a face swap: I have the right to use this face. I will not use it to impersonate or mislead anyone."
      },
      {
        "name": "draft",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "Run the picture and video steps at their models’ cheapest tier."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/apps/melt/runs",
      "body": {
        "inputs": {
          "photo": "https://cdn.example.com/me.jpg",
          "subject": "the man in the white suit"
        }
      },
      "response": {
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
    },
    "notes": [
      "400 names the input: `inputs.photo` is required.",
      "409 when this instance serves no model for a step; GET /apps/{id} says which.",
      "Click to ad reads the product page in `url` first: its title, summary and main picture fill the steps."
    ]
  },
  {
    "id": "get-looks",
    "resource": "looks",
    "method": "GET",
    "path": "/looks",
    "summary": "List the workspace’s saved looks.",
    "description": "Looks saved in this workspace, newest first, in the shape of the built-in ones: name, summary, prompt and palette.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/looks",
      "response": {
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
    }
  },
  {
    "id": "post-looks",
    "resource": "looks",
    "method": "POST",
    "path": "/looks",
    "summary": "Save a look.",
    "description": "A look is prompt text the Lab adds to every prompt it is used with, plus a palette to show it by.",
    "scope": "assets:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "name",
        "type": "string",
        "required": true,
        "max": 80,
        "description": "What the look is called."
      },
      {
        "name": "summary",
        "type": "string",
        "required": false,
        "max": 280,
        "description": "One line to recognise it by."
      },
      {
        "name": "prompt",
        "type": "string",
        "required": true,
        "max": 2000,
        "description": "The text added to each prompt."
      },
      {
        "name": "palette",
        "type": "array",
        "items": "string",
        "required": false,
        "max": 8,
        "description": "Hex colours such as `#1a1a2e`."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/looks",
      "body": {
        "name": "Sodium night",
        "summary": "Orange street light on wet asphalt.",
        "prompt": "Shot on an old phone at night. Heavy noise in the shadows. Orange cast from sodium lamps.",
        "palette": [
          "#ff8a00",
          "#1a1a2e",
          "#333333"
        ]
      },
      "response": {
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
    }
  },
  {
    "id": "delete-look",
    "resource": "looks",
    "method": "DELETE",
    "path": "/looks/{id}",
    "summary": "Delete a saved look.",
    "description": "Runs already made with the look keep their prompt text.",
    "scope": "assets:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The look id."
      }
    ],
    "example": {
      "path": "/looks/7f0b4e3c-9d5a-4e1f-8a3b-4c5d6e7f8091",
      "response": {
        "success": true,
        "data": {
          "id": "7f0b4e3c-9d5a-4e1f-8a3b-4c5d6e7f8091",
          "deleted": true
        }
      }
    }
  },
  {
    "id": "post-looks-from-image",
    "resource": "looks",
    "method": "POST",
    "path": "/looks/from-image",
    "summary": "Make a look from a reference image.",
    "description": "A vision model reads the image and writes its style: camera, lens, film stock, grade, light and a hex palette. The look is saved and returned. Recorded at the model’s receipt; `402 usage_limit_reached` when the period is used up.",
    "scope": "assets:write",
    "status": 201,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "imageUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "A public image URL."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/looks/from-image",
      "body": {
        "imageUrl": "https://cdn.example.com/night.jpg"
      },
      "response": {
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
    },
    "notes": [
      "503 when the reading model does not answer. Nothing is saved."
    ]
  },
  {
    "id": "get-elements",
    "resource": "elements",
    "method": "GET",
    "path": "/elements",
    "summary": "List the workspace’s elements.",
    "description": "Characters, locations, props, products, outfits, voices and styles, newest first, each at its current version. A prompt calls one with `@handle`.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      },
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "values": [
          "character",
          "location",
          "prop",
          "product",
          "outfit",
          "voice",
          "style"
        ],
        "description": "Only this kind."
      },
      {
        "name": "q",
        "type": "string",
        "required": false,
        "max": 80,
        "description": "Matches handle, name, description and tags."
      }
    ],
    "example": {
      "path": "/elements?kind=character",
      "response": {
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
    }
  },
  {
    "id": "post-elements",
    "resource": "elements",
    "method": "POST",
    "path": "/elements",
    "summary": "Save an element.",
    "description": "Version 1 of a new element. A character or a voice can be a real person’s likeness: send `subject: \"synthetic\"` for an invented one, or attest with `consent` as for an influencer. The handle defaults to one made from the name.",
    "scope": "assets:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "kind",
        "type": "string",
        "required": true,
        "values": [
          "character",
          "location",
          "prop",
          "product",
          "outfit",
          "voice",
          "style"
        ],
        "description": "What it is."
      },
      {
        "name": "name",
        "type": "string",
        "required": true,
        "max": 80,
        "description": "The name a prompt writes in place of the mention."
      },
      {
        "name": "handle",
        "type": "string",
        "required": false,
        "max": 32,
        "description": "How a prompt calls it, without the `@`: a letter, then letters, digits or `_`. Unique in the workspace."
      },
      {
        "name": "description",
        "type": "string",
        "required": false,
        "max": 2000,
        "description": "The text a prompt receives where the element is mentioned."
      },
      {
        "name": "persona",
        "type": "string",
        "required": false,
        "max": 2000,
        "description": "How a character talks and behaves, and its running jokes. Script writers read it."
      },
      {
        "name": "tags",
        "type": "array",
        "items": "string",
        "required": false,
        "max": 12,
        "description": "Words to find it by."
      },
      {
        "name": "images",
        "type": "array",
        "items": "object",
        "required": false,
        "max": 24,
        "description": "`{url, view, label?}`. `view` is sheet, front, three_quarter, side, back, face, expression, wide, detail, photo or mood."
      },
      {
        "name": "voice",
        "type": "object",
        "required": false,
        "description": "`{model, voice}` for a stock voice of a speech model, or `{sampleUrl, model?}` for a recording a cloning model speaks in."
      },
      {
        "name": "palette",
        "type": "array",
        "items": "string",
        "required": false,
        "max": 8,
        "description": "Hex colours, for a style."
      },
      {
        "name": "subject",
        "type": "string",
        "required": false,
        "values": [
          "synthetic",
          "real_person"
        ],
        "description": "For a character or a voice. Unstated is `real_person`."
      },
      {
        "name": "consent",
        "type": "object",
        "required": false,
        "description": "For a real person: `{subjectName, statement, artefact}`, as `POST /influencers` takes it."
      },
      {
        "name": "note",
        "type": "string",
        "required": false,
        "max": 280,
        "description": "What this version is."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/elements",
      "body": {
        "kind": "location",
        "name": "The kitchen",
        "handle": "kitchen",
        "description": "A small tiled kitchen at night, one warm pendant lamp, a red kettle on the stove."
      },
      "response": {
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
    },
    "notes": [
      "409 when the workspace has the handle already."
    ]
  },
  {
    "id": "get-elements-builder",
    "resource": "elements",
    "method": "GET",
    "path": "/elements/builder",
    "summary": "List the cast builder’s menus.",
    "description": "Species, look, archetype, age, era, style, wardrobe and distinctive features, each with its choices. `POST /elements/from-builder` takes their ids.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/elements/builder",
      "response": {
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
    }
  },
  {
    "id": "get-elements-starters",
    "resource": "elements",
    "method": "GET",
    "path": "/elements/starters",
    "summary": "List the starter cast.",
    "description": "Looptake’s own original characters, with model sheets, views, personas and voices. Copy one into a workspace to use it.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/elements/starters",
      "response": {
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
    }
  },
  {
    "id": "post-elements-starter",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/starters/{id}",
    "summary": "Copy a starter into the workspace.",
    "description": "A new element with the starter’s content. Its handle is the starter’s, numbered if the workspace has it.",
    "scope": "assets:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "description": "The starter’s handle."
      }
    ],
    "body": [
      {
        "name": "handle",
        "type": "string",
        "required": false,
        "max": 32,
        "description": "A handle of your own."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/elements/starters/loopy",
      "body": {},
      "response": {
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
    }
  },
  {
    "id": "post-elements-resolve",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/resolve",
    "summary": "Resolve a prompt’s mentions without running it.",
    "description": "What `POST /lab/runs` does to a prompt: each `@handle` becomes the element’s name, a block describes each element, and the most useful views are attached as references, as many as every model takes (front and three-quarter first for video, the sheet first for images). `\\@` writes a literal `@`. Image and video runs resolve mentions; other runs use their text as written.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": true,
        "max": 8000,
        "description": "The prompt, with mentions."
      },
      {
        "name": "models",
        "type": "array",
        "items": "string",
        "required": false,
        "max": 6,
        "description": "The run’s models: the smallest reference limit applies."
      },
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "values": [
          "image",
          "video"
        ],
        "default": "video",
        "description": "Without `models`: the default model of this kind."
      },
      {
        "name": "references",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Pictures you attach already. They come first and count against the limit."
      },
      {
        "name": "pins",
        "type": "object",
        "required": false,
        "description": "Handle to version, such as `{\"mina\": 2}`: use that version, not the current one."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/elements/resolve",
      "body": {
        "prompt": "@mina in @kitchen holding a mug",
        "models": [
          "vendor/video-e"
        ]
      },
      "response": {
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
    },
    "notes": [
      "A handle with no element stays as written and is listed in `unknown`.",
      "409 when a mentioned element is a real person’s likeness whose consent was withdrawn."
    ]
  },
  {
    "id": "get-element",
    "resource": "elements",
    "method": "GET",
    "path": "/elements/{id}",
    "summary": "Read one element.",
    "description": "The element at its current version. A real person’s likeness also carries `consentRecords`, newest first.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
      "response": {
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
    }
  },
  {
    "id": "patch-element",
    "resource": "elements",
    "method": "PATCH",
    "path": "/elements/{id}",
    "summary": "Edit an element.",
    "description": "A change of content writes the next version; earlier versions stay, and a production that pinned one keeps it. Send only the fields that change. `restoreVersion` makes an old version’s content the newest. A handle change renames without a version.",
    "scope": "assets:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      }
    ],
    "body": [
      {
        "name": "handle",
        "type": "string",
        "required": false,
        "max": 32,
        "description": "A new handle."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "max": 80,
        "description": "The name."
      },
      {
        "name": "description",
        "type": "string",
        "required": false,
        "max": 2000,
        "description": "The text a prompt receives."
      },
      {
        "name": "persona",
        "type": "string",
        "required": false,
        "max": 2000,
        "description": "How it talks and behaves."
      },
      {
        "name": "tags",
        "type": "array",
        "items": "string",
        "required": false,
        "max": 12,
        "description": "All tags."
      },
      {
        "name": "images",
        "type": "array",
        "items": "object",
        "required": false,
        "max": 24,
        "description": "All images, as `POST /elements` takes them."
      },
      {
        "name": "voice",
        "type": "object",
        "required": false,
        "description": "The voice; `null` removes it."
      },
      {
        "name": "palette",
        "type": "array",
        "items": "string",
        "required": false,
        "max": 8,
        "description": "Hex colours, for a style."
      },
      {
        "name": "restoreVersion",
        "type": "integer",
        "required": false,
        "min": 1,
        "description": "Copy this version’s content into a new version. Not with content fields."
      },
      {
        "name": "note",
        "type": "string",
        "required": false,
        "max": 280,
        "description": "What changed."
      },
      {
        "name": "basedOn",
        "type": "integer",
        "required": false,
        "min": 1,
        "description": "The version you edited. A newer current version is a 409."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
      "body": {
        "persona": "Dry, quick and kind. Talks to camera like a friend.",
        "basedOn": 1
      },
      "response": {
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
    }
  },
  {
    "id": "delete-element",
    "resource": "elements",
    "method": "DELETE",
    "path": "/elements/{id}",
    "summary": "Delete an element.",
    "description": "The element and every version. Takes already made keep their outputs; prompts that mention it leave the handle as written.",
    "scope": "assets:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
      "response": {
        "success": true,
        "data": {
          "id": "ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601",
          "deleted": true
        }
      }
    }
  },
  {
    "id": "get-element-versions",
    "resource": "elements",
    "method": "GET",
    "path": "/elements/{id}/versions",
    "summary": "List an element’s versions.",
    "description": "Every version, newest first. Versions are never changed.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/versions",
      "response": {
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
    }
  },
  {
    "id": "get-element-version",
    "resource": "elements",
    "method": "GET",
    "path": "/elements/{id}/versions/{version}",
    "summary": "Read one version of an element.",
    "description": "What a production pinned to this version renders with.",
    "scope": "assets:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      },
      {
        "name": "version",
        "type": "integer",
        "required": true,
        "min": 1,
        "description": "The version number."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/versions/1",
      "response": {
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
    }
  },
  {
    "id": "post-element-images",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/{id}/images",
    "summary": "Add a picture to an element.",
    "description": "A URL, or a succeeded Lab take by `itemId` (a sheet you just rendered), added first as the next version.",
    "scope": "assets:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      }
    ],
    "body": [
      {
        "name": "url",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "A picture URL. Or `itemId`."
      },
      {
        "name": "itemId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "A succeeded Lab item: its first picture."
      },
      {
        "name": "view",
        "type": "string",
        "required": false,
        "default": "sheet",
        "values": [
          "sheet",
          "front",
          "three_quarter",
          "side",
          "back",
          "face",
          "expression",
          "wide",
          "detail",
          "photo",
          "mood"
        ],
        "description": "What it shows."
      },
      {
        "name": "label",
        "type": "string",
        "required": false,
        "max": 40,
        "description": "What it shows when the view does not say."
      },
      {
        "name": "replace",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "Remove the other images of this view."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/images",
      "body": {
        "itemId": "ce5a9d8b-4c0f-4d6e-9f80-910213243546",
        "view": "sheet",
        "replace": true
      },
      "response": {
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
    },
    "notes": [
      "409 when the take has not succeeded."
    ]
  },
  {
    "id": "post-element-consent",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/{id}/consent",
    "summary": "Record a consent decision for a real person’s element.",
    "description": "Attest, withdraw or refuse, as for an influencer. A withdrawal stops every new run that mentions the element; takes already made are kept.",
    "scope": "assets:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      }
    ],
    "body": [
      {
        "name": "action",
        "type": "string",
        "required": true,
        "values": [
          "attest",
          "withdraw",
          "refuse"
        ],
        "description": "The decision."
      },
      {
        "name": "statement",
        "type": "string",
        "required": true,
        "max": 2000,
        "description": "What is attested, withdrawn or refused."
      },
      {
        "name": "subjectName",
        "type": "string",
        "required": false,
        "max": 120,
        "description": "The person."
      },
      {
        "name": "artefact",
        "type": "object",
        "required": false,
        "description": "Required to attest: an upload from `POST /influencers/consent-artefacts`."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/consent",
      "body": {
        "action": "withdraw",
        "statement": "The subject asked us to stop."
      },
      "response": {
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
    },
    "notes": [
      "409 for an element that is not a real person’s likeness."
    ]
  },
  {
    "id": "post-elements-from-prompt",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/from-prompt",
    "summary": "Design an element from a sentence.",
    "description": "A model writes an original element (name, description, persona, tags) and it is saved. Render its sheet next with `POST /elements/{id}/sheet`. Billed from the model’s receipt.",
    "scope": "generations:write",
    "status": 201,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "prompt",
        "type": "string",
        "required": true,
        "max": 2000,
        "description": "The idea."
      },
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "values": [
          "character",
          "location",
          "prop",
          "product",
          "outfit",
          "style"
        ],
        "description": "The kind. Default: the model picks."
      },
      {
        "name": "handle",
        "type": "string",
        "required": false,
        "max": 32,
        "description": "A handle of your own."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/elements/from-prompt",
      "body": {
        "prompt": "a grumpy lighthouse keeper cat",
        "kind": "character"
      },
      "response": {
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
    }
  },
  {
    "id": "post-elements-from-photos",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/from-photos",
    "summary": "Make an identity pack from photos.",
    "description": "A vision model ranks 1 to 20 photos of one subject for sharpness, angle and what hides it. The best photo of each view (front, three-quarter, face, side, back) and the best of the rest become the element’s images, and its description is written from them. Photos of a real person need `consent`. Billed from the model’s receipt.",
    "scope": "generations:write",
    "status": 201,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "photos",
        "type": "array",
        "items": "string",
        "required": true,
        "min": 1,
        "max": 20,
        "description": "Public picture URLs."
      },
      {
        "name": "name",
        "type": "string",
        "required": true,
        "max": 80,
        "description": "The name."
      },
      {
        "name": "kind",
        "type": "string",
        "required": false,
        "default": "character",
        "values": [
          "character",
          "location",
          "prop",
          "product",
          "outfit"
        ],
        "description": "What the photos show. A product from photos is `product`."
      },
      {
        "name": "handle",
        "type": "string",
        "required": false,
        "max": 32,
        "description": "A handle of your own."
      },
      {
        "name": "subject",
        "type": "string",
        "required": false,
        "values": [
          "synthetic",
          "real_person"
        ],
        "description": "For a character. Unstated is `real_person`."
      },
      {
        "name": "consent",
        "type": "object",
        "required": false,
        "description": "For a real person, as `POST /elements` takes it."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/elements/from-photos",
      "body": {
        "name": "Thermos",
        "kind": "product",
        "photos": [
          "https://cdn.example.com/t1.jpg",
          "https://cdn.example.com/t2.jpg"
        ]
      },
      "response": {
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
    }
  },
  {
    "id": "post-elements-from-product",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/from-product",
    "summary": "Make a product element from its page.",
    "description": "The element exists at once, named by the page’s address. A job reads the page: its title names the product, its pictures are ranked like photos and the best become its views, and a description is written from them (from the page’s words when it has no pictures). The result is version 2: poll `GET /elements/{id}`. Billed from the model’s receipt.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "url",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "The product page."
      },
      {
        "name": "name",
        "type": "string",
        "required": false,
        "max": 80,
        "description": "The name. Default: the page’s title."
      },
      {
        "name": "handle",
        "type": "string",
        "required": false,
        "max": 32,
        "description": "A handle of your own."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/elements/from-product",
      "body": {
        "url": "https://shop.example/thermo"
      },
      "response": {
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
    }
  },
  {
    "id": "post-elements-from-script",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/from-script",
    "summary": "Propose the elements a script needs.",
    "description": "A model reads the script and lists its characters, locations and key props, each as a `POST /elements` body with a free handle. Nothing is saved. A proposal the workspace has already carries `existingId`. Billed from the model’s receipt.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "script",
        "type": "string",
        "required": true,
        "max": 20000,
        "description": "The script, in any format."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/elements/from-script",
      "body": {
        "script": "INT. KITCHEN - NIGHT\nMINA pours tea into the RED MUG."
      },
      "response": {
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
    }
  },
  {
    "id": "post-element-check",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/{id}/check",
    "summary": "Check a take against an element’s identity.",
    "description": "A vision model compares the picture with the element’s own views and scores the likeness from 0 to 100. `consistent` is true from 70. Billed from the model’s receipt.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "generations",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      }
    ],
    "body": [
      {
        "name": "imageUrl",
        "type": "string",
        "required": true,
        "format": "uri",
        "description": "The take, or a frame of it."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/check",
      "body": {
        "imageUrl": "https://cdn.example.com/take.png"
      },
      "response": {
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
    },
    "notes": [
      "409 when the element has no pictures."
    ]
  },
  {
    "id": "post-elements-from-builder",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/from-builder",
    "summary": "Cast an invented character from menus.",
    "description": "The cast builder: choices from `GET /elements/builder` become a description, the character is saved, and a run renders its model sheet (front, three-quarter, side and back, four expressions and the name). When the run succeeds, add its take with `POST /elements/{id}/images`. Held and billed like any run.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "job, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "name",
        "type": "string",
        "required": true,
        "max": 80,
        "description": "The character’s name, printed on the sheet."
      },
      {
        "name": "brief",
        "type": "object",
        "required": false,
        "description": "`{species, look, archetype, age, era, style, wardrobe, features[], notes}`, each a choice id. Default: a photoreal person."
      },
      {
        "name": "handle",
        "type": "string",
        "required": false,
        "max": 32,
        "description": "A handle of your own."
      },
      {
        "name": "model",
        "type": "string",
        "required": false,
        "description": "An image model id. Default: google/gemini-3-pro-image."
      },
      {
        "name": "tier",
        "type": "string",
        "required": false,
        "description": "The model’s tier. Default: 2K where it has one."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/elements/from-builder",
      "body": {
        "name": "Mina",
        "brief": {
          "look": "feminine",
          "age": "30s",
          "archetype": "presenter",
          "style": "photoreal",
          "wardrobe": "casual",
          "notes": "Yellow raincoat, short black bob"
        }
      },
      "response": {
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
    }
  },
  {
    "id": "post-element-sheet",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/{id}/sheet",
    "summary": "Render an element’s model sheet.",
    "description": "A run on an image model with the studio template of the element’s kind: a character’s front, three-quarter, side and back views with four expressions; a location’s establishing shot and angles; a product’s views and details. The element’s own pictures are attached so the design holds. Add the take with `POST /elements/{id}/images`. Held and billed like any run.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "job, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      }
    ],
    "body": [
      {
        "name": "model",
        "type": "string",
        "required": false,
        "description": "An image model id. Default: google/gemini-3-pro-image."
      },
      {
        "name": "tier",
        "type": "string",
        "required": false,
        "description": "The model’s tier. Default: 2K where it has one."
      },
      {
        "name": "style",
        "type": "string",
        "required": false,
        "description": "A style id from `GET /elements/builder`. Default: the element’s style tag."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/sheet",
      "body": {},
      "response": {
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
    },
    "notes": [
      "400 for a voice, which has no sheet."
    ]
  },
  {
    "id": "post-element-voice-preview",
    "resource": "elements",
    "method": "POST",
    "path": "/elements/{id}/voice/preview",
    "summary": "Hear an element’s voice.",
    "description": "A speech run of one line in the element’s voice: its stock voice, or its recording cloned by a speech model that clones (`GET /models?kind=speech` lists `voiceCloning`). Held and billed like any run.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "job, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The element id."
      }
    ],
    "body": [
      {
        "name": "text",
        "type": "string",
        "required": false,
        "max": 300,
        "description": "What to say. Default: the element says its name."
      },
      {
        "name": "model",
        "type": "string",
        "required": false,
        "description": "For a recording: the cloning model."
      }
    ],
    "example": {
      "path": "/elements/ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601/voice/preview",
      "body": {
        "text": "Hi. Let me show you something."
      },
      "response": {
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
    },
    "notes": [
      "409 when the element has no voice."
    ]
  },
  {
    "id": "get-production-templates",
    "resource": "productions",
    "method": "GET",
    "path": "/productions/templates",
    "summary": "List the production templates and their defaults.",
    "description": "Each template sets a production’s defaults: frame, length, which stages wait for approval, shot lengths, the image, video, speech and music models, captions, music level, transitions, a title card, voice-over or dialogue, and what the Director is told about the form.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "example": {
      "path": "/productions/templates",
      "response": {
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
    }
  },
  {
    "id": "get-productions",
    "resource": "productions",
    "method": "GET",
    "path": "/productions",
    "summary": "List a workspace’s productions, newest change first.",
    "description": "Each row has the status of every stage, the poster of the last render or the first frame, and what the paid stages still to run will cost.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      },
      {
        "name": "seriesId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Only the episodes of this series."
      },
      {
        "name": "status",
        "type": "string",
        "required": false,
        "values": [
          "idle",
          "running",
          "approval",
          "failed",
          "done",
          "published"
        ],
        "description": "Only productions in this status."
      },
      {
        "name": "limit",
        "type": "integer",
        "required": false,
        "min": 1,
        "max": 100,
        "default": 50,
        "description": "How many to return."
      }
    ],
    "example": {
      "path": "/productions?status=approval",
      "response": {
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
    }
  },
  {
    "id": "post-productions",
    "resource": "productions",
    "method": "POST",
    "path": "/productions",
    "summary": "Start a production from an idea, a script or a video to remake.",
    "description": "Makes the production and, unless `start` is false, queues its script stage at once. The Director writes the script from the idea (or keeps the words of `script`), the cast and, for an episode, the series bible. Then each stage runs when the one before it is done: the stages with gate `approve` stop and wait for POST /productions/{id}/stages/{stage}/approve, the others go on. The cast, storyboard, shots and sound stages start Lab takes, each held as a run and billed from its receipt; a failed take is not billed. Poll GET /productions/{id}.",
    "scope": "generations:write",
    "status": 201,
    "rateLimit": "default",
    "usage": {
      "per": "language-model call"
    },
    "idempotent": true,
    "paginated": false,
    "body": [
      {
        "name": "title",
        "type": "string",
        "required": true,
        "max": 120,
        "description": "What it is called."
      },
      {
        "name": "template",
        "type": "string",
        "required": true,
        "values": [
          "series-episode",
          "micro-drama",
          "character-skit",
          "ugc-ad",
          "product-film",
          "music-video",
          "explainer",
          "trailer",
          "faceless-story",
          "documentary-montage"
        ],
        "description": "A template id. GET /productions/templates has the length, the stages that wait and the models of each."
      },
      {
        "name": "idea",
        "type": "string",
        "required": false,
        "max": 4000,
        "description": "The idea in your own words. Send it, `script`, or both."
      },
      {
        "name": "script",
        "type": "string",
        "required": false,
        "max": 40000,
        "description": "A script to shoot as it is: the Director only splits it into scenes and lines."
      },
      {
        "name": "referenceUrl",
        "type": "string",
        "required": false,
        "format": "uri",
        "description": "A video to remake: its shape, not its words."
      },
      {
        "name": "aspect",
        "type": "string",
        "required": false,
        "values": [
          "9:16",
          "16:9",
          "1:1",
          "4:5"
        ],
        "description": "The frame. Defaults to the template’s."
      },
      {
        "name": "seconds",
        "type": "integer",
        "required": false,
        "min": 5,
        "max": 600,
        "description": "The length to aim for. Every template takes 5 to 600. Defaults to the template’s own."
      },
      {
        "name": "language",
        "type": "string",
        "required": false,
        "default": "en",
        "description": "The language of the lines, as a BCP 47 tag."
      },
      {
        "name": "look",
        "type": "string",
        "required": false,
        "max": 1000,
        "description": "Look text added to every picture and video prompt."
      },
      {
        "name": "camera",
        "type": "string",
        "required": false,
        "description": "The camera move a shot uses when the Director picks none, by preset id such as `handheld-drift`."
      },
      {
        "name": "draft",
        "type": "boolean",
        "required": false,
        "default": false,
        "description": "Make every take at its model’s cheapest tier."
      },
      {
        "name": "cast",
        "type": "array",
        "items": "string",
        "required": false,
        "max": 12,
        "description": "Element ids from GET /elements. The Director adds who the story needs and the cast stage draws their sheets."
      },
      {
        "name": "seriesId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Make it the next episode of this series."
      },
      {
        "name": "gates",
        "type": "object",
        "required": false,
        "description": "Stage to `auto` or `approve`, where it differs from the template: `{\"storyboard\": \"auto\"}`."
      },
      {
        "name": "start",
        "type": "boolean",
        "required": false,
        "default": true,
        "description": "Queue the script stage now."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/productions",
      "body": {
        "title": "The note in the dryer",
        "template": "micro-drama",
        "idea": "A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else.",
        "seconds": 75,
        "cast": [
          "5c1d2e3f-4a5b-4c6d-8e7f-8091a2b3c4d5"
        ]
      },
      "response": {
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
    },
    "notes": [
      "400 names what is wrong: an unknown template, an Element this workspace does not have, a length out of bounds.",
      "The Director’s calls to the language model take credits at their bill: the script, the read of `referenceUrl`, the storyboard plan and the look at the frames in the review. With `start` false nothing is spent yet.",
      "`stages[].estimateUsd` is what the takes of each paid stage will cost to run now."
    ]
  },
  {
    "id": "get-production",
    "resource": "productions",
    "method": "GET",
    "path": "/productions/{id}",
    "summary": "Read one production: its stages, script, storyboard, sound, edit, render, review and takes.",
    "description": "A stage moves `waiting`, `queued`, `running`, then `approval` (its gate waits for you), `done` or `failed`. When a stage runs again, every later stage that ran is `stale`. A take moves `waiting`, `running`, then `succeeded` or `failed`; a succeeded take carries its `url`. Poll every few seconds while `status` is `running`.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
      "response": {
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
    }
  },
  {
    "id": "patch-production",
    "resource": "productions",
    "method": "PATCH",
    "path": "/productions/{id}",
    "summary": "Edit a production’s settings, script or storyboard.",
    "description": "Send the `revision` you read; 409 when the production changed since. An edited script marks the cast and every later stage that ran stale; an edited storyboard marks the storyboard and later stages stale, and running the storyboard again makes new frames only for the shots whose prompts changed. The script and the storyboard cannot change while a stage runs.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      }
    ],
    "body": [
      {
        "name": "revision",
        "type": "integer",
        "required": true,
        "description": "The revision you read."
      },
      {
        "name": "title",
        "type": "string",
        "required": false,
        "max": 120,
        "description": "A new title."
      },
      {
        "name": "gates",
        "type": "object",
        "required": false,
        "description": "Stage to `auto` or `approve`."
      },
      {
        "name": "captions",
        "type": "boolean",
        "required": false,
        "description": "Burn in captions from the voice."
      },
      {
        "name": "music",
        "type": "boolean",
        "required": false,
        "description": "Make a music bed."
      },
      {
        "name": "draft",
        "type": "boolean",
        "required": false,
        "description": "Make takes at the cheapest tier."
      },
      {
        "name": "look",
        "type": "string",
        "required": false,
        "max": 1000,
        "description": "Look text; empty clears it."
      },
      {
        "name": "camera",
        "type": "string",
        "required": false,
        "description": "The default camera move; empty clears it."
      },
      {
        "name": "script",
        "type": "object",
        "required": false,
        "description": "The whole script: `{logline, scenes: [{id, heading, summary, beats, lines: [{id, speaker, text, direction}]}]}`. `speaker` is a cast Element id, or null for voice-over."
      },
      {
        "name": "storyboard",
        "type": "object",
        "required": false,
        "description": "The whole storyboard: `{shots: [{id, scene, description, camera, seconds, cast, lines, framePrompt, videoPrompt, imageModel, videoModel}]}`, in the order they play."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
      "body": {
        "revision": 3,
        "title": "The second note",
        "captions": false
      },
      "response": {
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
    }
  },
  {
    "id": "delete-production",
    "resource": "productions",
    "method": "DELETE",
    "path": "/productions/{id}",
    "summary": "Delete a production.",
    "description": "Its takes stay in the Lab history and its posts stay scheduled. 409 while a stage runs: cancel it first.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
      "response": {
        "success": true,
        "data": {
          "id": "3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8",
          "deleted": true
        }
      }
    }
  },
  {
    "id": "post-production-stage-run",
    "resource": "productions",
    "method": "POST",
    "path": "/productions/{id}/stages/{stage}/run",
    "summary": "Run a stage, or run it again with notes.",
    "description": "Queues the stage; the Director and the worker do the rest. A stage runs only when every stage before it is done, and one stage runs at a time. With `notes`, the Director changes its last output to follow them: the script is rewritten, the storyboard is planned again. A paid stage starts takes only for the shots, lines or music that have no current take, so running it again after an edit makes only what changed. Every later stage that ran goes stale.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "take or language-model call, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      },
      {
        "name": "stage",
        "type": "string",
        "required": true,
        "values": [
          "script",
          "cast",
          "storyboard",
          "shots",
          "sound",
          "edit",
          "render",
          "review"
        ],
        "description": "The stage to run."
      }
    ],
    "body": [
      {
        "name": "notes",
        "type": "string",
        "required": false,
        "max": 2000,
        "description": "What to change."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/stages/script/run",
      "body": {
        "notes": "Make the owner kinder, and end on the note’s last line."
      },
      "response": {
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
    },
    "notes": [
      "409 while another stage runs, or when an earlier stage is not done."
    ]
  },
  {
    "id": "post-production-stage-approve",
    "resource": "productions",
    "method": "POST",
    "path": "/productions/{id}/stages/{stage}/approve",
    "summary": "Approve a stage that waits; the next stage starts.",
    "description": "Only a stage in `approval` can be approved. The next stage is queued at once; publish never starts on its own.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "take or language-model call, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      },
      {
        "name": "stage",
        "type": "string",
        "required": true,
        "values": [
          "script",
          "cast",
          "storyboard",
          "shots",
          "sound",
          "edit",
          "render",
          "review"
        ],
        "description": "The stage to approve."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/stages/script/approve",
      "response": {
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
    }
  },
  {
    "id": "post-production-cancel",
    "resource": "productions",
    "method": "POST",
    "path": "/productions/{id}/cancel",
    "summary": "Cancel the stage that is queued or running.",
    "description": "The stage fails with `Cancelled.` and the takes that have not started never start. Takes already running finish; a failed take is not billed. Run the stage again to go on.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/cancel",
      "response": {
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
    }
  },
  {
    "id": "post-production-takes",
    "resource": "productions",
    "method": "POST",
    "path": "/productions/{id}/takes",
    "summary": "Make one more take of a shot, a line, the music or a cast sheet.",
    "description": "Starts one Lab take for its owner, with a new prompt when given (the shot’s frame or video prompt, or the music prompt). It does not replace the chosen take: pick it with POST /productions/{id}/takes/{take}/pick when it succeeds.",
    "scope": "generations:write",
    "status": 202,
    "rateLimit": "studio",
    "usage": {
      "per": "take, at the provider’s price"
    },
    "idempotent": true,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      }
    ],
    "body": [
      {
        "name": "owner",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The shot, line or cast member id, or the production id for the music."
      },
      {
        "name": "purpose",
        "type": "string",
        "required": true,
        "values": [
          "sheet",
          "frame",
          "video",
          "voice",
          "music"
        ],
        "description": "What to make again."
      },
      {
        "name": "prompt",
        "type": "string",
        "required": false,
        "max": 2000,
        "description": "A new prompt for a frame, video, sheet or the music."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/takes",
      "body": {
        "owner": "6a7b8c9d-0e1f-4a2b-8c3d-4e5f6a7b8c9d",
        "purpose": "video",
        "prompt": "She pulls the note out slowly and reads it, frowning."
      },
      "response": {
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
    }
  },
  {
    "id": "post-production-take-pick",
    "resource": "productions",
    "method": "POST",
    "path": "/productions/{id}/takes/{take}/pick",
    "summary": "Choose a take that succeeded.",
    "description": "The shot, line or music uses this take from now on. The stages that used the old one go stale: a new frame stales the shots, a new video, voice or track stales the edit.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      },
      {
        "name": "take",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The take id."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/takes/9c0d1e2f-3a4b-4c5d-9e6f-7a8b9c0d1e2f/pick",
      "response": {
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
    }
  },
  {
    "id": "get-production-timeline",
    "resource": "productions",
    "method": "GET",
    "path": "/productions/{id}/timeline",
    "summary": "Read the edit: the tracks, the length and the captions’ words.",
    "description": "The video track is the shots in order, each trimmed (`inMs`, `outMs`), held on its last frame (`holdMs`) and joined to the next by a cut, fade, whip or match. The other tracks: captions, overlays (title cards, lower thirds), voice, music (ducked under the voice) and sound effects. Times are whole milliseconds.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/timeline",
      "response": {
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
    }
  },
  {
    "id": "patch-production-timeline",
    "resource": "productions",
    "method": "PATCH",
    "path": "/productions/{id}/timeline",
    "summary": "Replace the edit.",
    "description": "Send the whole timeline and the `revision` you read. It is checked: every clip trimmed inside itself, speed 25 to 400%, a transition at most half of either clip next to it, the last clip ending on a cut, at most 10 minutes. The render and review go stale; run the render stage to draw it.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      }
    ],
    "body": [
      {
        "name": "revision",
        "type": "integer",
        "required": true,
        "description": "The revision you read."
      },
      {
        "name": "timeline",
        "type": "object",
        "required": true,
        "description": "The timeline, as GET /productions/{id}/timeline returns it."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/timeline",
      "body": {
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
      },
      "response": {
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
    },
    "notes": [
      "A speed other than 100% and a 4:5 frame are checked but not drawn yet: the render stage fails with the reason."
    ]
  },
  {
    "id": "get-production-export",
    "resource": "productions",
    "method": "GET",
    "path": "/productions/{id}/export",
    "summary": "Download the render, its captions and the production as JSON.",
    "description": "The MP4 and poster of the last render, the captions as SRT and WebVTT when there is a voice, the audio stems when they were written, and `project`: the whole production, timeline included.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/export",
      "response": {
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
    }
  },
  {
    "id": "post-production-publish",
    "resource": "productions",
    "method": "POST",
    "path": "/productions/{id}/publish",
    "summary": "Post the render through ViceVox.",
    "description": "Makes a post of the last render, as POST /posts does for a `videoUrl`: at `at`, or as soon as it is ready. In a workspace that asks for approval the post waits for a reviewer. Needs a reviewed render.",
    "scope": "posts:write",
    "status": 202,
    "rateLimit": "posts",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The production id."
      }
    ],
    "body": [
      {
        "name": "accounts",
        "type": "array",
        "items": "string",
        "required": true,
        "description": "Connected account ids from GET /accounts."
      },
      {
        "name": "caption",
        "type": "string",
        "required": true,
        "description": "The post’s caption."
      },
      {
        "name": "hashtags",
        "type": "array",
        "items": "string",
        "required": false,
        "description": "Hashtags, with or without `#`."
      },
      {
        "name": "at",
        "type": "string",
        "required": false,
        "format": "date-time",
        "description": "When to publish. Omit to publish when ready."
      },
      {
        "name": "timezone",
        "type": "string",
        "required": false,
        "format": "timezone",
        "description": "The timezone `at` is shown in."
      },
      {
        "name": "madeForKids",
        "type": "boolean",
        "required": false,
        "description": "The made-for-kids declaration."
      }
    ],
    "example": {
      "path": "/productions/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/publish",
      "body": {
        "accounts": [
          "5b0e4f0a-2c1d-4e3f-9a8b-7c6d5e4f3a2b"
        ],
        "caption": "Episode 1. Whose note is it?",
        "hashtags": [
          "#microdrama"
        ]
      },
      "response": {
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
    }
  },
  {
    "id": "get-series-list",
    "resource": "productions",
    "method": "GET",
    "path": "/series",
    "summary": "List a workspace’s series.",
    "description": "Each series with its bible.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "query": [
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Scopes the request to one workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/series",
      "response": {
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
    }
  },
  {
    "id": "post-series",
    "resource": "productions",
    "method": "POST",
    "path": "/series",
    "summary": "Start a series with its bible.",
    "description": "The bible is what every episode is written from: the premise, the tone, the recurring cast, the running jokes and the rules the story keeps. Make an episode with POST /productions and `seriesId`; when an episode is reviewed, a note of what happened in it is added to the bible.",
    "scope": "generations:write",
    "status": 201,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "body": [
      {
        "name": "title",
        "type": "string",
        "required": true,
        "max": 120,
        "description": "The series’ name."
      },
      {
        "name": "bible",
        "type": "object",
        "required": true,
        "description": "`{premise, tone, cast: [elementId], runningJokes: [], rules: []}`. `premise` is required."
      },
      {
        "name": "workspaceId",
        "type": "string",
        "required": false,
        "format": "id",
        "description": "Which workspace. Defaults to the key’s default workspace."
      }
    ],
    "example": {
      "path": "/series",
      "body": {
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
      },
      "response": {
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
    }
  },
  {
    "id": "get-series",
    "resource": "productions",
    "method": "GET",
    "path": "/series/{id}",
    "summary": "Read a series, its bible and its episodes.",
    "description": "The bible carries a note of what happened in each reviewed episode, which the next episode’s Director reads.",
    "scope": "generations:read",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The series id."
      }
    ],
    "example": {
      "path": "/series/1f2e3d4c-5b6a-4978-8a9b-0c1d2e3f4a5b",
      "response": {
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
    }
  },
  {
    "id": "patch-series",
    "resource": "productions",
    "method": "PATCH",
    "path": "/series/{id}",
    "summary": "Change a series’ title or bible.",
    "description": "A new bible replaces the old one; the episode notes stay.",
    "scope": "generations:write",
    "status": 200,
    "rateLimit": "default",
    "usage": null,
    "idempotent": false,
    "paginated": false,
    "pathParams": [
      {
        "name": "id",
        "type": "string",
        "required": true,
        "format": "id",
        "description": "The series id."
      }
    ],
    "body": [
      {
        "name": "title",
        "type": "string",
        "required": false,
        "max": 120,
        "description": "A new name."
      },
      {
        "name": "bible",
        "type": "object",
        "required": false,
        "description": "The whole bible."
      }
    ],
    "example": {
      "path": "/series/1f2e3d4c-5b6a-4978-8a9b-0c1d2e3f4a5b",
      "body": {
        "title": "Dryer Wars: Spin Cycle"
      },
      "response": {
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
    }
  }
];

/**
 * The tool table: the name an agent sees, the endpoints behind it, and the guard it carries.
 *
 * Kept in the registry so the docs, the skill and the server name the same tools and agree on
 * `confirm`. A tool here without an entry in `src/tools.mjs`, or the reverse, fails the build.
 */
export const MCP_TOOLS = [
  {
    "name": "looptake_get_me",
    "endpoints": [
      "get-me"
    ],
    "scope": "any",
    "does": "Team, plan usage and the scopes this key carries."
  },
  {
    "name": "looptake_get_usage",
    "endpoints": [
      "get-usage"
    ],
    "scope": "usage:read",
    "does": "The plan, this period’s usage and about how many more of a job fit."
  },
  {
    "name": "looptake_list_invoices",
    "endpoints": [
      "get-billing-invoices"
    ],
    "scope": "usage:read",
    "does": "The team’s invoices, and receipts from before plans."
  },
  {
    "name": "looptake_list_workspaces",
    "endpoints": [
      "get-workspaces"
    ],
    "scope": "workspaces:read",
    "does": "Workspaces this key can reach, with last analysis time."
  },
  {
    "name": "looptake_create_workspace",
    "endpoints": [
      "post-workspaces"
    ],
    "scope": "workspaces:write",
    "does": "Add a brand and queue the first crawl of its website."
  },
  {
    "name": "looptake_get_workspace",
    "endpoints": [
      "get-workspace"
    ],
    "scope": "workspaces:read",
    "does": "One workspace with the brand context every generation is written from."
  },
  {
    "name": "looptake_archive_workspace",
    "endpoints": [
      "post-workspace-archive"
    ],
    "scope": "workspaces:write",
    "does": "Archive a workspace. Scheduled posts are withheld, not cancelled; restore resumes them.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_restore_workspace",
    "endpoints": [
      "post-workspace-restore"
    ],
    "scope": "workspaces:write",
    "does": "Restore an archived workspace and its withheld work."
  },
  {
    "name": "looptake_set_default_workspace",
    "endpoints": [
      "post-workspace-default"
    ],
    "scope": "workspaces:write",
    "does": "Set the team default workspace, used when workspaceId is omitted.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_get_brand_kit",
    "endpoints": [
      "get-workspace-brand-kit"
    ],
    "scope": "workspaces:read",
    "does": "The look every render in a workspace gets: captions, font, logo, outro, watermark and voice."
  },
  {
    "name": "looptake_update_brand_kit",
    "endpoints": [
      "patch-workspace-brand-kit"
    ],
    "scope": "workspaces:write",
    "does": "Change a workspace brand kit. Omitted fields keep their value; null clears."
  },
  {
    "name": "looptake_reset_brand_kit",
    "endpoints": [
      "delete-workspace-brand-kit"
    ],
    "scope": "workspaces:write",
    "does": "Remove a workspace brand kit so renders use the house look.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_list_accounts",
    "endpoints": [
      "get-accounts"
    ],
    "scope": "accounts:read",
    "does": "Accounts connected through ViceVox, with the ids every publish call needs and each account’s network."
  },
  {
    "name": "looptake_vicevox_status",
    "endpoints": [
      "get-vicevox"
    ],
    "scope": "accounts:read",
    "does": "The team’s ViceVox connection: connected or needs a reconnect, the organization and the permissions it lacks. Nothing posts without it."
  },
  {
    "name": "looptake_connect_vicevox_key",
    "endpoints": [
      "post-vicevox-api-key"
    ],
    "scope": "accounts:write",
    "does": "Connect the team to ViceVox with a ViceVox API key. Replaces the team’s connection.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_create_video",
    "endpoints": [
      "post-videos"
    ],
    "scope": "generations:write",
    "does": "Make a finished video from one sentence. No brand profile needed. Poll looptake_get_video.",
    "confirm": "spend"
  },
  {
    "name": "looptake_remix_video",
    "endpoints": [
      "post-remix"
    ],
    "scope": "generations:write",
    "does": "Remix a viral video link onto your topic: same structure, new video. Poll looptake_get_video.",
    "confirm": "spend"
  },
  {
    "name": "looptake_edit_video",
    "endpoints": [
      "post-video-edit"
    ],
    "scope": "generations:write",
    "does": "Re-render a ready video from your own scenes, hook first. No AI rewrite. Poll looptake_get_video.",
    "confirm": "spend"
  },
  {
    "name": "looptake_clip_video",
    "endpoints": [
      "post-clips"
    ],
    "scope": "generations:write",
    "does": "Cut a long video into scored 9:16 clips. Uses the plan per minute of source. Poll looptake_get_video.",
    "confirm": "spend"
  },
  {
    "name": "looptake_bulk_videos",
    "endpoints": [
      "post-videos-bulk"
    ],
    "scope": "generations:write",
    "does": "Make up to 100 videos from CSV or rows, optionally scheduled. Poll looptake_get_bulk.",
    "confirm": "spend"
  },
  {
    "name": "looptake_get_bulk",
    "endpoints": [
      "get-videos-bulk"
    ],
    "scope": "generations:read",
    "does": "Progress of a bulk batch."
  },
  {
    "name": "looptake_generate_suggestions",
    "endpoints": [
      "post-generations"
    ],
    "scope": "generations:write",
    "does": "Generate suggestions from the brand context, or from a prompt. Billed from the writing model’s receipt."
  },
  {
    "name": "looptake_list_generations",
    "endpoints": [
      "get-generations"
    ],
    "scope": "generations:read",
    "does": "Read the pending suggestion queue."
  },
  {
    "name": "looptake_get_generation",
    "endpoints": [
      "get-generation"
    ],
    "scope": "generations:read",
    "does": "One suggestion in full, including its deck."
  },
  {
    "name": "looptake_accept_generation",
    "endpoints": [
      "post-generation-accept"
    ],
    "scope": "generations:write",
    "does": "Turn a suggestion into a content piece."
  },
  {
    "name": "looptake_create_variants",
    "endpoints": [
      "post-generation-variants"
    ],
    "scope": "generations:write",
    "does": "Write A/B hook variants of a suggestion."
  },
  {
    "name": "looptake_create_post",
    "endpoints": [
      "post-posts"
    ],
    "scope": "posts:write",
    "does": "Schedule or publish a post through ViceVox. Put account ids from looptake_list_accounts under `selectedAccounts.vicevox`.",
    "reachesAudience": true,
    "confirm": "publish"
  },
  {
    "name": "looptake_preview_post",
    "endpoints": [
      "post-posts-preview"
    ],
    "scope": "posts:write",
    "does": "Show what each account would receive (text, title, declarations, refusals). Creates nothing."
  },
  {
    "name": "looptake_import_posts",
    "endpoints": [
      "post-posts-import"
    ],
    "scope": "posts:write",
    "does": "Import a CSV of captions, video URLs and times as posts, all or none. Drafts unless schedule is \"scheduled\". Use validateOnly first to check resolved UTC times.",
    "reachesAudience": true,
    "confirm": "publish"
  },
  {
    "name": "looptake_list_posts",
    "endpoints": [
      "get-posts"
    ],
    "scope": "posts:read",
    "does": "Posts by status, automation or date range."
  },
  {
    "name": "looptake_get_post",
    "endpoints": [
      "get-post"
    ],
    "scope": "posts:read",
    "does": "One post with a URL, error and available metrics per account."
  },
  {
    "name": "looptake_edit_post",
    "endpoints": [
      "patch-post"
    ],
    "scope": "posts:write",
    "does": "Edit the caption, hashtags, `perPlatform` text and settings or declarations of an unpublished post. `declarations` replaces the whole object. Re-opens an approved post for review.",
    "confirm": "publish"
  },
  {
    "name": "looptake_cancel_post",
    "endpoints": [
      "delete-post"
    ],
    "scope": "posts:write",
    "does": "Cancel a post that has not published yet.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_reschedule_post",
    "endpoints": [
      "post-post-reschedule"
    ],
    "scope": "posts:write",
    "does": "Move an unpublished post to a new time. Re-opens an approved post for review.",
    "confirm": "publish"
  },
  {
    "name": "looptake_publish_post",
    "endpoints": [
      "post-post-publish"
    ],
    "scope": "posts:write",
    "does": "Release a draft. It publishes at its stored time, or at once if it has none.",
    "reachesAudience": true,
    "confirm": "publish"
  },
  {
    "name": "looptake_get_calendar",
    "endpoints": [
      "get-calendar"
    ],
    "scope": "posts:read",
    "does": "The schedule grouped by local day."
  },
  {
    "name": "looptake_create_automation",
    "endpoints": [
      "post-automations"
    ],
    "scope": "automations:write",
    "does": "Create a draft run with a cadence and a target set."
  },
  {
    "name": "looptake_list_automations",
    "endpoints": [
      "get-automations"
    ],
    "scope": "automations:read",
    "does": "Every run, with its status."
  },
  {
    "name": "looptake_get_automation",
    "endpoints": [
      "get-automation"
    ],
    "scope": "automations:read",
    "does": "One run with its settings, targets and counts."
  },
  {
    "name": "looptake_update_automation",
    "endpoints": [
      "patch-automation"
    ],
    "scope": "automations:write",
    "does": "Edit a run while it is still a draft."
  },
  {
    "name": "looptake_generate_automation",
    "endpoints": [
      "post-automation-generate"
    ],
    "scope": "automations:write",
    "does": "Fill every slot in a run. Publishes nothing."
  },
  {
    "name": "looptake_extend_automation",
    "endpoints": [
      "post-automation-extend"
    ],
    "scope": "automations:write",
    "does": "Add days to a running automation.",
    "confirm": "publish"
  },
  {
    "name": "looptake_launch_automation",
    "endpoints": [
      "post-automation-launch"
    ],
    "scope": "automations:write",
    "does": "Schedule every post of a reviewed run.",
    "reachesAudience": true,
    "confirm": "publish"
  },
  {
    "name": "looptake_cancel_automation",
    "endpoints": [
      "post-automation-cancel"
    ],
    "scope": "automations:write",
    "does": "Cancel a run and every post it has not published yet.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_list_automation_posts",
    "endpoints": [
      "get-automation-posts"
    ],
    "scope": "automations:read",
    "does": "The review queue of a run, and its history after launch."
  },
  {
    "name": "looptake_list_influencers",
    "endpoints": [
      "get-influencers"
    ],
    "scope": "influencers:read",
    "does": "The AI presenters this workspace has created."
  },
  {
    "name": "looptake_create_influencer",
    "endpoints": [
      "post-influencers"
    ],
    "scope": "influencers:write",
    "does": "Create a reusable AI presenter. Uses the plan.",
    "confirm": "spend"
  },
  {
    "name": "looptake_get_influencer",
    "endpoints": [
      "get-influencer"
    ],
    "scope": "influencers:read",
    "does": "One presenter, with the voice and accounts it publishes from."
  },
  {
    "name": "looptake_delete_influencer",
    "endpoints": [
      "delete-influencer"
    ],
    "scope": "influencers:write",
    "does": "Delete a presenter, its videos and its consent history, and free its slot. Releases nothing.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_create_influencer_video",
    "endpoints": [
      "post-influencer-videos"
    ],
    "scope": "influencers:write",
    "does": "Render a talking head. Uses the plan per second.",
    "confirm": "spend"
  },
  {
    "name": "looptake_list_influencer_videos",
    "endpoints": [
      "get-influencer-videos"
    ],
    "scope": "influencers:read",
    "does": "Every video rendered for one presenter."
  },
  {
    "name": "looptake_get_video",
    "endpoints": [
      "get-video"
    ],
    "scope": "generations:read",
    "does": "Poll one video, prompt-first or influencer, until it is ready or failed."
  },
  {
    "name": "looptake_list_assets",
    "endpoints": [
      "get-assets"
    ],
    "scope": "assets:read",
    "does": "The workspace library of clips, images, audio and fonts."
  },
  {
    "name": "looptake_create_asset",
    "endpoints": [
      "post-assets"
    ],
    "scope": "assets:write",
    "does": "Add an asset to the library by URL."
  },
  {
    "name": "looptake_get_content",
    "endpoints": [
      "get-content"
    ],
    "scope": "content:write",
    "does": "Poll a render and read the finished media."
  },
  {
    "name": "looptake_download_content",
    "endpoints": [
      "get-content-download"
    ],
    "scope": "content:write",
    "does": "A short-lived signed URL for finished media."
  },
  {
    "name": "looptake_create_studio_render",
    "endpoints": [
      "post-content-character-swap",
      "post-content-green-screen-mobile",
      "post-content-clone-video",
      "post-content-talking-head",
      "post-content-talking-head-green-screen",
      "post-content-interview",
      "post-content-product-spokesperson",
      "post-content-grid-video",
      "post-content-listicle",
      "post-content-ask-me-anything",
      "post-content-ranking",
      "post-content-split-screen",
      "post-content-fade-in-video",
      "post-content-hook-demo"
    ],
    "scope": "content:write",
    "does": "Start any studio render. Uses the plan.",
    "confirm": "spend"
  },
  {
    "name": "looptake_get_analytics",
    "endpoints": [
      "get-analytics-overview"
    ],
    "scope": "analytics:read",
    "does": "Performance for a window, in total and against the previous one."
  },
  {
    "name": "looptake_list_analytics_posts",
    "endpoints": [
      "get-analytics-posts"
    ],
    "scope": "analytics:read",
    "does": "Per-post performance, sortable, with attribution-link clicks."
  },
  {
    "name": "looptake_get_trends",
    "endpoints": [
      "get-trends"
    ],
    "scope": "generations:read",
    "does": "The daily trend library."
  },
  {
    "name": "looptake_list_webhooks",
    "endpoints": [
      "get-webhooks"
    ],
    "scope": "webhooks:write",
    "does": "The endpoints events are delivered to."
  },
  {
    "name": "looptake_create_webhook",
    "endpoints": [
      "post-webhooks"
    ],
    "scope": "webhooks:write",
    "does": "Subscribe a URL to post, content, Lab and usage events."
  },
  {
    "name": "looptake_delete_webhook",
    "endpoints": [
      "delete-webhook"
    ],
    "scope": "webhooks:write",
    "does": "Stop deliveries to an endpoint.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_analyze_brand",
    "endpoints": [
      "post-brand-analyze"
    ],
    "scope": "workspaces:write",
    "does": "Re-read the website and rebuild the brand context."
  },
  {
    "name": "looptake_clear_brand",
    "endpoints": [
      "delete-brand"
    ],
    "scope": "workspaces:write",
    "does": "Throw away a workspace’s derived brand context.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_update_workspace",
    "endpoints": [
      "patch-workspace"
    ],
    "scope": "workspaces:write",
    "does": "Correct a workspace’s name, handle, site, logo or timezone."
  },
  {
    "name": "looptake_list_models",
    "endpoints": [
      "get-models"
    ],
    "scope": "any",
    "does": "Every image and video model: kind, lengths, tiers, tags and the provider’s list price per second or per image. Use its ids in every Lab call."
  },
  {
    "name": "looptake_quote_model",
    "endpoints": [
      "post-models-quote"
    ],
    "scope": "generations:read",
    "does": "The credits one job on one model takes, in which lane, and how many more fit. A run holds 1.5 times it."
  },
  {
    "name": "looptake_plan_brief",
    "endpoints": [
      "post-lab-brief"
    ],
    "scope": "generations:write",
    "does": "Plan a plain brief, such as \"3 TikTok ads under $5\", into priced run, recipe, finish and plan cards. Reads trends, the workspace’s best posts and a post’s results. Starts nothing: start a run card with looptake_start_lab_run and a plan card with looptake_run_plan. The planner is billed from its receipt."
  },
  {
    "name": "looptake_run_plan",
    "endpoints": [
      "post-lab-chains"
    ],
    "scope": "generations:write",
    "does": "Run a plan of up to 8 steps, each on the last one’s output, such as video, captions, reframe to 9:16, then a scheduled post. Each step holds 1.5 times its quote when it starts and is billed from its receipt. A failed step stops the plan. Poll looptake_get_plan.",
    "confirm": "spend"
  },
  {
    "name": "looptake_get_plan",
    "endpoints": [
      "get-lab-chain"
    ],
    "scope": "generations:read",
    "does": "Poll a plan until it succeeds or fails: each step’s status, run, item and output, the failed step and why, and the post it made."
  },
  {
    "name": "looptake_list_camera_moves",
    "endpoints": [
      "get-camera-moves"
    ],
    "scope": "any",
    "does": "Camera moves and Director controls (genre, era, camera, lens, aperture, light, grade, speed ramp, pacing) by id, with the prompt text each adds."
  },
  {
    "name": "looptake_list_apps",
    "endpoints": [
      "get-apps"
    ],
    "scope": "any",
    "does": "One-click apps this instance can run: inputs, steps, models and the price at the defaults."
  },
  {
    "name": "looptake_list_effects",
    "endpoints": [
      "get-effects"
    ],
    "scope": "any",
    "does": "Effects this instance can run: a photo or clip in, one clip or picture out."
  },
  {
    "name": "looptake_get_app",
    "endpoints": [
      "get-app"
    ],
    "scope": "any",
    "does": "One app or effect: its inputs and steps, or why this instance cannot run it."
  },
  {
    "name": "looptake_run_app",
    "endpoints": [
      "post-app-run"
    ],
    "scope": "generations:write",
    "does": "Run an app or an effect with its inputs as one plan. Poll looptake_get_plan.",
    "confirm": "spend"
  },
  {
    "name": "looptake_start_lab_run",
    "endpoints": [
      "post-lab-runs"
    ],
    "scope": "generations:write",
    "does": "Run one prompt on one to six models of one kind. Holds 1.5 times each quote, settles at the quote or the higher provider receipt, and releases the rest. Items past the parallel limit wait as queued. Poll looptake_get_lab_run.",
    "confirm": "spend"
  },
  {
    "name": "looptake_list_lab_runs",
    "endpoints": [
      "get-lab-runs"
    ],
    "scope": "generations:read",
    "does": "A workspace’s Lab runs, newest first, with each item’s id, model, tier, status and marks. Filters by kind, model, dates, failed, liked, downloaded and prompt words; pages by cursor."
  },
  {
    "name": "looptake_get_lab_run",
    "endpoints": [
      "get-lab-run"
    ],
    "scope": "generations:read",
    "does": "Poll a Lab run until every item has succeeded or failed. A succeeded item carries its outputs and charge."
  },
  {
    "name": "looptake_mark_lab_item",
    "endpoints": [
      "patch-lab-item"
    ],
    "scope": "generations:write",
    "does": "Like a succeeded take, take the like back, or record a download. Its library copies take the same like."
  },
  {
    "name": "looptake_finish_lab_item",
    "endpoints": [
      "post-lab-item-finish"
    ],
    "scope": "generations:write",
    "does": "Re-run a succeeded draft at its final tier with the same prompt and seed, or upscale its clip. A new run, held and billed like any.",
    "confirm": "spend"
  },
  {
    "name": "looptake_advise_models",
    "endpoints": [
      "post-lab-advise"
    ],
    "scope": "generations:write",
    "does": "Rank the models that can make a shot, with fit, reason and price, and the cheapest inside a budget. Billed from the model’s receipt."
  },
  {
    "name": "looptake_compose_prompt",
    "endpoints": [
      "post-lab-compose"
    ],
    "scope": "generations:write",
    "does": "Write the Director fields and prompt for an idea, with its Twist level and one way to raise it. Billed from the model’s receipt."
  },
  {
    "name": "looptake_list_looks",
    "endpoints": [
      "get-looks"
    ],
    "scope": "assets:read",
    "does": "The workspace’s saved looks."
  },
  {
    "name": "looptake_create_look",
    "endpoints": [
      "post-looks"
    ],
    "scope": "assets:write",
    "does": "Save a look: prompt text added to every prompt it is used with."
  },
  {
    "name": "looptake_delete_look",
    "endpoints": [
      "delete-look"
    ],
    "scope": "assets:write",
    "does": "Delete a saved look.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_look_from_image",
    "endpoints": [
      "post-looks-from-image"
    ],
    "scope": "assets:write",
    "does": "Write and save a look from a reference image."
  },
  {
    "name": "looptake_list_elements",
    "endpoints": [
      "get-elements"
    ],
    "scope": "assets:read",
    "does": "The workspace’s characters, locations, props, products, outfits, voices and styles, called in prompts with @handle."
  },
  {
    "name": "looptake_get_element",
    "endpoints": [
      "get-element"
    ],
    "scope": "assets:read",
    "does": "One element at its current version."
  },
  {
    "name": "looptake_create_element",
    "endpoints": [
      "post-elements"
    ],
    "scope": "assets:write",
    "does": "Save an element. A real person’s likeness needs consent."
  },
  {
    "name": "looptake_edit_element",
    "endpoints": [
      "patch-element"
    ],
    "scope": "assets:write",
    "does": "Edit an element: a content change writes the next version."
  },
  {
    "name": "looptake_delete_element",
    "endpoints": [
      "delete-element"
    ],
    "scope": "assets:write",
    "does": "Delete an element and every version.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_list_element_versions",
    "endpoints": [
      "get-element-versions"
    ],
    "scope": "assets:read",
    "does": "An element’s versions, newest first."
  },
  {
    "name": "looptake_add_element_image",
    "endpoints": [
      "post-element-images"
    ],
    "scope": "assets:write",
    "does": "Add a picture or a succeeded Lab take (a sheet) to an element."
  },
  {
    "name": "looptake_resolve_mentions",
    "endpoints": [
      "post-elements-resolve"
    ],
    "scope": "assets:read",
    "does": "What a prompt’s @mentions become: the text and the references chosen, without running anything."
  },
  {
    "name": "looptake_cast_builder",
    "endpoints": [
      "get-elements-builder"
    ],
    "scope": "assets:read",
    "does": "The cast builder’s menus."
  },
  {
    "name": "looptake_list_starter_cast",
    "endpoints": [
      "get-elements-starters"
    ],
    "scope": "assets:read",
    "does": "Looptake’s original starter characters."
  },
  {
    "name": "looptake_copy_starter",
    "endpoints": [
      "post-elements-starter"
    ],
    "scope": "assets:write",
    "does": "Copy a starter character into the workspace."
  },
  {
    "name": "looptake_element_from_prompt",
    "endpoints": [
      "post-elements-from-prompt"
    ],
    "scope": "generations:write",
    "does": "Design an original element from a sentence. Billed from the model’s receipt."
  },
  {
    "name": "looptake_element_from_photos",
    "endpoints": [
      "post-elements-from-photos"
    ],
    "scope": "generations:write",
    "does": "Build an identity pack from 1 to 20 photos. Billed from the model’s receipt."
  },
  {
    "name": "looptake_element_from_product",
    "endpoints": [
      "post-elements-from-product"
    ],
    "scope": "generations:write",
    "does": "Make a product element from its page: name, pictures and description. Billed from the model’s receipt."
  },
  {
    "name": "looptake_elements_from_script",
    "endpoints": [
      "post-elements-from-script"
    ],
    "scope": "generations:write",
    "does": "Propose the characters, locations and props a script needs. Billed from the model’s receipt."
  },
  {
    "name": "looptake_check_element",
    "endpoints": [
      "post-element-check"
    ],
    "scope": "generations:write",
    "does": "Score how close a take is to an element’s identity. Billed from the model’s receipt."
  },
  {
    "name": "looptake_cast_character",
    "endpoints": [
      "post-elements-from-builder"
    ],
    "scope": "generations:write",
    "does": "Cast an invented character from builder menus and render its model sheet.",
    "confirm": "spend"
  },
  {
    "name": "looptake_render_element_sheet",
    "endpoints": [
      "post-element-sheet"
    ],
    "scope": "generations:write",
    "does": "Render an element’s model sheet on an image model.",
    "confirm": "spend"
  },
  {
    "name": "looptake_preview_element_voice",
    "endpoints": [
      "post-element-voice-preview"
    ],
    "scope": "generations:write",
    "does": "Speak a line in an element’s voice.",
    "confirm": "spend"
  },
  {
    "name": "looptake_list_production_templates",
    "endpoints": [
      "get-production-templates"
    ],
    "scope": "generations:read",
    "does": "The production templates (series episode, micro-drama, character skit, UGC ad, product film, music video, explainer, trailer, faceless story, documentary montage) with their default gates, lengths and models."
  },
  {
    "name": "looptake_create_production",
    "endpoints": [
      "post-productions"
    ],
    "scope": "generations:write",
    "does": "Start a multi-scene production from an idea, a script or a video to remake. The script stage starts at once; stages with an approve gate wait for looptake_approve_stage. Poll looptake_get_production."
  },
  {
    "name": "looptake_list_productions",
    "endpoints": [
      "get-productions"
    ],
    "scope": "generations:read",
    "does": "A workspace’s productions with each stage’s status, newest change first."
  },
  {
    "name": "looptake_get_production",
    "endpoints": [
      "get-production"
    ],
    "scope": "generations:read",
    "does": "Poll a production: its stages (waiting, queued, running, approval, done, failed, stale), script, storyboard, takes, edit, render and review, and what the paid stages still cost."
  },
  {
    "name": "looptake_update_production",
    "endpoints": [
      "patch-production"
    ],
    "scope": "generations:write",
    "does": "Edit a production’s settings, script or storyboard with the revision you read. Later stages go stale."
  },
  {
    "name": "looptake_delete_production",
    "endpoints": [
      "delete-production"
    ],
    "scope": "generations:write",
    "does": "Delete a production. Its takes stay in the Lab history.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_run_stage",
    "endpoints": [
      "post-production-stage-run"
    ],
    "scope": "generations:write",
    "does": "Run a production stage, or run it again with notes. Paid stages (cast, storyboard, shots, sound) start Lab takes, each held as a run and billed from its receipt.",
    "confirm": "spend"
  },
  {
    "name": "looptake_approve_stage",
    "endpoints": [
      "post-production-stage-approve"
    ],
    "scope": "generations:write",
    "does": "Approve a stage that waits for approval. The next stage starts, and may start paid takes.",
    "confirm": "spend"
  },
  {
    "name": "looptake_cancel_production",
    "endpoints": [
      "post-production-cancel"
    ],
    "scope": "generations:write",
    "does": "Cancel the stage that is queued or running. Takes not yet started never start.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_retake",
    "endpoints": [
      "post-production-takes"
    ],
    "scope": "generations:write",
    "does": "Make one more take of a shot’s frame or video, a line, the music or a cast sheet, with a new prompt if given.",
    "confirm": "spend"
  },
  {
    "name": "looptake_pick_take",
    "endpoints": [
      "post-production-take-pick"
    ],
    "scope": "generations:write",
    "does": "Choose a take that succeeded for its shot, line or music. Later stages go stale."
  },
  {
    "name": "looptake_get_timeline",
    "endpoints": [
      "get-production-timeline"
    ],
    "scope": "generations:read",
    "does": "The edit: clips with trims and transitions, captions, overlays, voice, music and sound effects."
  },
  {
    "name": "looptake_update_timeline",
    "endpoints": [
      "patch-production-timeline"
    ],
    "scope": "generations:write",
    "does": "Replace the edit with the revision you read. Run the render stage to draw it."
  },
  {
    "name": "looptake_export_production",
    "endpoints": [
      "get-production-export"
    ],
    "scope": "generations:read",
    "does": "The render’s MP4, poster, SRT and WebVTT, and the whole production as JSON."
  },
  {
    "name": "looptake_publish_production",
    "endpoints": [
      "post-production-publish"
    ],
    "scope": "posts:write",
    "does": "Post a reviewed render through ViceVox, now or at a time.",
    "reachesAudience": true,
    "confirm": "publish"
  },
  {
    "name": "looptake_list_series",
    "endpoints": [
      "get-series-list"
    ],
    "scope": "generations:read",
    "does": "A workspace’s series and their bibles."
  },
  {
    "name": "looptake_create_series",
    "endpoints": [
      "post-series"
    ],
    "scope": "generations:write",
    "does": "Start a series with its bible: premise, tone, recurring cast, running jokes and rules."
  },
  {
    "name": "looptake_get_series",
    "endpoints": [
      "get-series"
    ],
    "scope": "generations:read",
    "does": "A series, its bible with each episode’s note, and its episodes."
  },
  {
    "name": "looptake_update_series",
    "endpoints": [
      "patch-series"
    ],
    "scope": "generations:write",
    "does": "Change a series’ title or bible. Episode notes stay."
  },
  {
    "name": "looptake_list_providers",
    "endpoints": [
      "get-providers"
    ],
    "scope": "providers:read",
    "does": "The provider kinds, the connections with their last test, and the model each role runs on."
  },
  {
    "name": "looptake_add_provider",
    "endpoints": [
      "post-providers"
    ],
    "scope": "providers:write",
    "does": "Add a provider connection with its key, then test it. The key is never returned."
  },
  {
    "name": "looptake_update_provider",
    "endpoints": [
      "patch-provider"
    ],
    "scope": "providers:write",
    "does": "Change a connection: label, key, address, settings, on or off, position."
  },
  {
    "name": "looptake_remove_provider",
    "endpoints": [
      "delete-provider"
    ],
    "scope": "providers:write",
    "does": "Remove a connection with its routes and added models.",
    "confirm": "destructive"
  },
  {
    "name": "looptake_test_provider",
    "endpoints": [
      "post-provider-test"
    ],
    "scope": "providers:write",
    "does": "Test a connection with one cheap call and record the result."
  },
  {
    "name": "looptake_get_routes",
    "endpoints": [
      "get-provider-routes"
    ],
    "scope": "providers:read",
    "does": "The connections a model runs on, in the order they are tried."
  },
  {
    "name": "looptake_set_routes",
    "endpoints": [
      "post-provider-routes"
    ],
    "scope": "providers:write",
    "does": "Set the order a model runs on your connections, and which are on."
  },
  {
    "name": "looptake_set_default_model",
    "endpoints": [
      "post-provider-defaults"
    ],
    "scope": "providers:write",
    "does": "Choose the instance model for a role, or null for the automatic choice. Platform admins only."
  },
  {
    "name": "looptake_add_model",
    "endpoints": [
      "post-provider-models"
    ],
    "scope": "providers:write",
    "does": "Run a provider model the catalog does not list, such as a ComfyUI workflow or a local speech model."
  },
  {
    "name": "looptake_remove_model",
    "endpoints": [
      "delete-provider-model"
    ],
    "scope": "providers:write",
    "does": "Remove a model added on one of your connections.",
    "confirm": "destructive"
  }
];

/**
 * Every published operation with no tool, and why. `test/mcp.test.mjs` checks it against the
 * endpoints no tool names, exactly and in both directions.
 */
export const MCP_UNTOOLED = [
  {
    "endpoint": "post-post-approve",
    "why": "API keys cannot hold `posts:approve`, so no key could use this tool."
  },
  {
    "endpoint": "post-post-reject",
    "why": "Same as approve: API keys cannot hold `posts:approve`."
  },
  {
    "endpoint": "get-analytics-export",
    "why": "Returns CSV, which the MCP client cannot parse. `looptake_list_analytics_posts` returns the same rows as JSON."
  },
  {
    "endpoint": "post-influencer-consent",
    "why": "Withheld: consent must be recorded by a person, not a model."
  },
  {
    "endpoint": "post-influencer-consent-artefact",
    "why": "Withheld: only serves the consent operation."
  },
  {
    "endpoint": "post-element-consent",
    "why": "Withheld: consent must be recorded by a person, not a model."
  },
  {
    "endpoint": "get-element-version",
    "why": "`looptake_list_element_versions` returns every version in full."
  },
  {
    "endpoint": "post-analytics-reports",
    "why": "Withheld: a report link discloses numbers to an outside recipient."
  },
  {
    "endpoint": "delete-analytics-report",
    "why": "Needs a report id from the create call, which has no tool."
  },
  {
    "endpoint": "post-automation-pause",
    "why": "Not written yet. Pausing is reversible and publishes nothing."
  },
  {
    "endpoint": "post-automation-resume",
    "why": "Not written yet. Resuming publishes held posts."
  },
  {
    "endpoint": "post-uploads",
    "why": "The file goes from the caller’s disk to the upload URL, which a model cannot send."
  },
  {
    "endpoint": "post-upload-complete",
    "why": "Only serves the upload, which has no tool."
  },
  {
    "endpoint": "patch-asset",
    "why": "Not written yet. Changing `turboEnabled` changes what Turbo posts use."
  },
  {
    "endpoint": "delete-asset",
    "why": "Not written yet. It deletes stored files, so it needs confirmation."
  },
  {
    "endpoint": "patch-webhook",
    "why": "Not written yet. Webhooks are set up by a person."
  },
  {
    "endpoint": "post-lab-item-share",
    "why": "Withheld: a share link shows a take to anyone with the address, so a person makes it."
  },
  {
    "endpoint": "get-lab-item-share",
    "why": "Only serves the share link, which has no tool."
  },
  {
    "endpoint": "delete-lab-item-share",
    "why": "Only serves the share link, which has no tool."
  },
  {
    "endpoint": "post-asset-share",
    "why": "Withheld: a share link shows an asset to anyone with the address, so a person makes it."
  },
  {
    "endpoint": "get-asset-share",
    "why": "Only serves the share link, which has no tool."
  },
  {
    "endpoint": "delete-asset-share",
    "why": "Only serves the share link, which has no tool."
  }
];
