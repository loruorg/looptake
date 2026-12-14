#!/usr/bin/env node
/**
 * Generates one showcase clip through OpenRouter and saves it with its receipt.
 *
 *   acct openrouter node scripts/gen-clip.mjs <job.json> <out-dir>
 *
 * job.json: { name, model, resolution, duration, aspect, prompt }. Writes <out-dir>/<name>.mp4 and
 * appends { name, model, resolution, duration, usd } to <out-dir>/ledger.jsonl.
 */
import { appendFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

const API = 'https://openrouter.ai/api/v1';
const key = process.env.OPENROUTER_LOOPTAKE_KEY;
const [jobPath, out] = process.argv.slice(2);
if (!key || !jobPath || !out) {
  process.stderr.write('usage: acct openrouter node scripts/gen-clip.mjs <job.json> <out-dir>\n');
  process.exit(2);
}
const job = JSON.parse(await readFile(jobPath, 'utf8'));
const headers = { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' };
const body = {
  model: job.model,
  prompt: job.prompt,
  resolution: job.resolution,
  duration: job.duration,
  aspect_ratio: job.aspect,
  generate_audio: true,
};
await mkdir(out, { recursive: true });
const started = await fetch(`${API}/videos`, { method: 'POST', headers, body: JSON.stringify(body) });
const first = await started.json();
if (!started.ok || !first.id) {
  process.stderr.write(`${job.name}: start failed ${started.status} ${JSON.stringify(first)}\n`);
  process.exit(1);
}
let state = first;
for (;;) {
  await new Promise((r) => setTimeout(r, 10_000));
  const res = await fetch(`${API}/videos/${first.id}`, { headers });
  state = await res.json();
  if (['completed', 'succeeded'].includes(state.status)) break;
  if (['failed', 'cancelled', 'canceled', 'expired'].includes(state.status)) {
    const usd = state.usage?.cost ?? 0;
    await appendFile(join(out, 'ledger.jsonl'), `${JSON.stringify({ name: job.name, id: first.id, status: state.status, usd })}\n`);
    process.stderr.write(`${job.name}: ${state.status} ${JSON.stringify(state.error ?? state)}\n`);
    process.exit(1);
  }
}
const video = await fetch(`${API}/videos/${first.id}/content?index=0`, { headers });
await writeFile(join(out, `${job.name}.mp4`), Buffer.from(await video.arrayBuffer()));
const usd = state.usage?.cost ?? null;
const line = { name: job.name, id: first.id, model: job.model, resolution: job.resolution, duration: job.duration, usd };
await appendFile(join(out, 'ledger.jsonl'), `${JSON.stringify(line)}\n`);
process.stdout.write(`${JSON.stringify(line)}\n`);
