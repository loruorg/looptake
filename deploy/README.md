# Deploy Looptake Cloud

This is how looptake.com runs. To run Looptake on your own server, use `docker-compose.yml` at the
repository root, as the [Quick start](../README.md#quick-start) says.

Each push to `main` deploys everything:

1. Dokploy builds the image and starts the migrations, the API and the worker. It does not wait for
   the tests.
2. When all jobs in [ci.yml](../.github/workflows/ci.yml) pass, its `deploy` job deploys the three
   Cloudflare Workers. A new site can call API routes that only the new API has, so it goes after
   the API. `apps/web/scripts/sitemap-dates.mjs` first dates the pages whose text changed since the
   last deploy.

## API, worker and migrations

One image, built from the [Dockerfile](../Dockerfile), runs three services from
[docker-compose.cloud.yml](docker-compose.cloud.yml) on Dokploy:

| Service | Command | Does |
|---|---|---|
| `migrate` | `looptake-server migrate` | Applies the migrations, then stops. |
| `api` | `looptake-server api` | Serves the web app and the API on port 8080. Starts after `migrate`. |
| `worker` | `looptake-server worker` | Runs the queued jobs: model calls, renders and posts. Starts after `migrate`. Add workers to render more at the same time. |

The variables come from the Dokploy environment. [.env.example](../.env.example) lists each one
with a note. `api` and `worker` must have the same `LOOPTAKE_APP_KEY_V1`. The Cloud also sets:

- `LOOPTAKE_STRIPE_SECRET_KEY` and `LOOPTAKE_STRIPE_WEBHOOK_SECRET`, which turn billing on.
- `LOOPTAKE_TURMITE_URL`, `LOOPTAKE_TURMITE_API_KEY` and `LOOPTAKE_TURMITE_IPN_SECRET`, for crypto
  payments (`api` only).
- `LOOPTAKE_CLOUDFLARE_ACCOUNT_ID` and `LOOPTAKE_CLOUDFLARE_EMAIL_TOKEN`, for mail from
  hello@looptake.com. The token has the permission Email Sending Write only.
- `LOOPTAKE_MCPD_PROJECT` and `LOOPTAKE_MCPD_API_KEY`, for traces of the language-model calls.
- `LOOPTAKE_CDN_BASE`, for public media through `workers/cdn`.

## Cloudflare Workers

The `deploy` job uses the secrets `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_API_TOKEN` of the GitHub
environment `production`. To deploy by hand, run `npx wrangler deploy` in the folder of the worker.

| Worker | Address | Before you deploy |
|---|---|---|
| `workers/web` | looptake.com | Build the site: `cd apps/web && npm ci && npm run build`. The worker serves `apps/web/dist` and sends `/api`, `/go`, `/mcp` and the OAuth paths to the API. |
| `workers/cdn` | cdn.looptake.com | Set the secrets `S3_KEY_ID` and `S3_SECRET`: a key that can read the media bucket. |
| `workers/status` | status.looptake.com | Nothing. It checks the services every 5 minutes. |

Set a secret with `npx wrangler secret put NAME` in the worker's folder.

## npm packages

After each deploy, the `npm` job of [ci.yml](../.github/workflows/ci.yml) runs
`scripts/publish-packages.mjs`. It publishes `looptake`, `@looptake/sdk` and `@looptake/mcp` when their
content is not what npm has, as the next patch version. For a minor or a major release, raise the
version in the `package.json` of the package. npm trusts the workflow file and the GitHub environment
`npm`, which only `main` can use, so there is no token.

`node scripts/publish-packages.mjs --dry-run` says what it would publish.

## Stripe

`scripts/stripe-plans.mjs` creates or updates the plan products, the prices and the Customer Portal
configuration from the plan table in `crates/core/src/plan.rs`. Each price has the lookup key
`looptake_<plan>_<monthly|yearly>`, for the plans starter, plus, ultra, team and scale. The script
is idempotent. A changed amount makes a new price and moves the lookup key to it.

Set `STRIPE_LOOPTAKE_API_KEY` to the Looptake Stripe secret key, then:

```sh
node scripts/stripe-plans.mjs --dry-run   # prints the changes, writes nothing
node scripts/stripe-plans.mjs --live      # writes the live prices
```

With a live-mode key, the script writes only with `--live`.

In the Stripe dashboard, send the webhook to `https://looptake.com/api/billing/webhook` with these
events:

- `checkout.session.completed`
- `customer.subscription.created`
- `customer.subscription.updated`
- `customer.subscription.deleted`
- `invoice.paid`
- `invoice.payment_failed`

Put its signing secret in `LOOPTAKE_STRIPE_WEBHOOK_SECRET`.

Without `LOOPTAKE_STRIPE_SECRET_KEY`, billing is off: the server has no plans and no limits. It
records the provider cost of each job, and owners can set spend caps. This is the self-hosted
default.

## Crypto payments

The API sells the same plans for crypto through a [Turmite](https://turmite.com) server. One payment
buys 1 month at the monthly price or 12 months at the yearly price. It does not renew.

1. In Turmite, make a project with a wallet for each coin. Then make its API key and read its IPN
   secret:

   ```sh
   turmite project create Looptake
   turmite project api-key ID
   turmite project ipn-secret ID
   ```

2. Set the three `LOOPTAKE_TURMITE_*` variables on `api`. The server names its webhook,
   `/api/billing/crypto-webhook`, in each invoice, so there is no webhook to set up.

To try it with no money, run `turmite serve --demo` and point `LOOPTAKE_TURMITE_URL` at it. Then open
an invoice in Settings, Plan and billing, and call `POST /v1/demo/deposit` on the demo server.
