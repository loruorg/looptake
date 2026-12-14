# @looptake/sdk

TypeScript client for the Looptake API. Every endpoint has a typed method. ESM, no dependencies,
Node 20+ and browsers.

## Quick start

```js
import Looptake from '@looptake/sdk';

const looptake = new Looptake({ apiKey: process.env.LOOPTAKE_API_KEY });

const { models } = await looptake.models.list({ kind: 'video' });
const model = models[0].id;

const quote = await looptake.models.quote({ model, seconds: 4 });
console.log(`${quote.usage.credits} credits`);

const run = await looptake.lab.runs.create({ kind: 'video', models: [model], prompt: 'A raccoon wipes a steam wand.' });
const done = await looptake.waitFor(run);
console.log(done.items.map((item) => item.outputs[0]?.url));
```

## Methods

Methods are grouped by resource: `lab.runs.create`, `lab.runs.get`, `models.list`,
`posts.create`, `workspaces.archive`. Path ids come first, then the parameters, then the request
options: `lab.items.finish(id, { tier }, { idempotencyKey })`.

A method returns the response's `data`. A paginated method returns `{ data, pagination }`.
`analytics.export` returns the CSV as text.

## Errors and retries

A non-2xx answer throws `LooptakeError`. `err.type` is the API's `error.type`, such as
`usage_limit_reached` or `not_found`.

- `429 rate_limited` waits for `Retry-After`, then retries. A wait longer than five minutes throws.
- `429 usage_limit_reached` throws at once.
- A 5xx or a network error is retried for reads, deletes and calls with an `Idempotency-Key`.
- Calls that use the plan or publish send a random `Idempotency-Key`, the same on each retry.
  Pass `{ idempotencyKey }` to keep it across process restarts.

`waitFor(run)` polls `lab.runs.get` until the run is `succeeded` or `failed`. After
`timeoutMs` (default 10 minutes) it throws `LooptakeTimeoutError`; the run keeps going.

## Development

The endpoint table and types are generated from the API registry in
`apps/web/src/data/api-spec.ts`. Response types are inferred from the reference examples.

```sh
node scripts/generate.mjs           # regenerate src/endpoints.gen.*
node scripts/generate.mjs --check   # exit 1 if stale
node --test                         # client tests against a stub fetch
npm run check                       # type check the declarations
```

Docs: https://looptake.com/developers/docs/sdk
