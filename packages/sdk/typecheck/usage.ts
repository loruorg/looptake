/**
 * Compiled by `npm run check`, never run: each `@ts-expect-error` asserts that a misuse does not
 * type-check, and the rest asserts that correct use does.
 */
import Looptake, { LooptakeError, type LabRun, type ModelsQuoteResponse } from '@looptake/sdk';

declare const client: Looptake;

async function usage(): Promise<void> {
  const run: LabRun = await client.lab.runs.create(
    { kind: 'video', models: ['bytedance/seedance-2.5'], prompt: 'A raccoon wipes a steam wand.', draft: true },
    { idempotencyKey: 'launch-teaser-1' },
  );
  const done = await client.waitFor(run, { timeoutMs: 300_000 });
  const urls: string[] = done.items.flatMap((item) => item.outputs.map((output) => output.url));
  void urls;

  const quote: ModelsQuoteResponse = await client.models.quote({ model: 'bytedance/seedance-2.5', seconds: 4 });
  const share: number | null = quote.usage.percentOfBudget;
  void share;

  const catalog = await client.models.list({ kind: 'video' });
  void catalog.models[0]?.price.rates['480p'];

  const page = await client.lab.runs.list({ limit: 10 });
  const pages: number = page.pagination.pages;
  void pages;

  const csv: string = await client.analytics.export();
  void csv;

  try {
    await client.lab.runs.get(run.id);
  } catch (err) {
    if (err instanceof LooptakeError && err.type === 'usage_limit_reached') void err.status;
  }

  // @ts-expect-error `kind` is required.
  await client.lab.runs.create({ models: ['bytedance/seedance-2.5'] });
  // @ts-expect-error `kind` is a closed set.
  await client.models.list({ kind: 'hologram' });
  // @ts-expect-error The path id comes first.
  await client.lab.runs.get();
  const failure = new Error() as unknown as LooptakeError;
  // @ts-expect-error Not an error type.
  if (failure.type === 'teapot') void 0;
}

void usage;
void new Looptake({ apiKey: 'lt_live_x', baseUrl: 'http://localhost:8080/api/v1' });
