/**
 * `looptake remix <url>`, `looptake clip <url|asset-id>`, `looptake bulk <file.csv>` and
 * `looptake edit <video-id>`: one positional argument becomes the request, then the usual --wait.
 */
import { existsSync, readFileSync } from 'node:fs';
import { deriveIdempotencyKey } from './idempotency.mjs';
import { failure, usageError } from './exit.mjs';
import { WAITERS, pollUntilTerminal } from './wait.mjs';

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function single(positionals, usage) {
  if (positionals.length > 1) throw usageError(`unexpected argument: ${positionals[1]}`, usage);
  return (positionals[0] ?? '').trim();
}

function withFields(body, values, fields) {
  for (const name of fields) if (values[name] !== undefined) body[name] = values[name];
  return body;
}

/** POST /remix. */
export function remixSpec({ positionals, values }) {
  const usage = 'Usage: looptake remix <url> [--topic "your topic"] [--wait]';
  const url = single(positionals, usage) || (values.url ?? '').trim();
  if (!url) throw usageError('missing <url>', usage);
  const body = withFields({ url }, values, ['topic', 'length', 'format', 'language', 'voice', 'count', 'workspaceId']);
  return spec('remix', '/remix', body, values);
}

/** POST /clips. A UUID is an asset id; a URL is the media. */
export function clipSpec({ positionals, values }) {
  const usage = 'Usage: looptake clip <url|asset-id> [--count 5] [--wait]';
  const source = single(positionals, usage);
  const body = {};
  if (source) {
    if (UUID.test(source)) body.assetId = source;
    else if (/^https?:\/\//i.test(source)) body.mediaUrl = source;
    else if (existsSync(source)) {
      throw usageError(
        `${source} is a local file`,
        'Host it at a public URL, or add it with `looptake assets create --url <url> --kind video`, then pass the URL or asset id.',
      );
    } else throw usageError(`not a URL or asset id: ${source}`, usage);
  }
  withFields(body, values, ['assetId', 'mediaUrl', 'count', 'length', 'language', 'workspaceId']);
  if (!body.assetId && !body.mediaUrl) throw usageError('missing <url|asset-id>', usage);
  return spec('clip', '/clips', body, values);
}

/** POST /videos/bulk with a CSV file. */
export function bulkSpec({ positionals, values }) {
  const usage = 'Usage: looptake bulk <file.csv> [--timezone Europe/Lisbon] [--validate-only] [--wait]';
  const file = single(positionals, usage);
  const body = {};
  if (file) {
    try {
      body.csv = readFileSync(file, 'utf8');
    } catch (err) {
      throw usageError(`cannot read ${file}: ${err.message}`, usage);
    }
  }
  withFields(body, values, ['csv', 'rows', 'timezone', 'validateOnly', 'workspaceId']);
  if (body.csv === undefined && body.rows === undefined) throw usageError('missing <file.csv>', usage);
  return spec('bulk', '/videos/bulk', body, values);
}

/** `--scene`, repeatable; commas stay in the text. */
export const EDIT_OPTIONS = Object.freeze([
  { flag: 'scene', name: 'scene', in: 'local', type: 'array', items: 'string', split: false, description: 'One scene, hook first. Repeat for each scene, up to 12.' },
]);

/** POST /videos/{id}/edit. */
export function editSpec({ positionals, values }) {
  const usage = 'Usage: looptake edit <video-id> --scene "hook" --scene "next scene" [--wait]';
  const id = single(positionals, usage) || (values.id ?? '').trim();
  if (!id) throw usageError('missing <video-id>', usage);
  if (!UUID.test(id)) throw usageError(`not a video id: ${id}`, usage);
  const body = {};
  if (values.scene?.length) body.scenes = values.scene.map((text) => ({ text }));
  withFields(body, values, ['scenes', 'outputIndex', 'voice', 'music']);
  if (!body.scenes) throw usageError('missing --scene', usage);
  return spec('edit', `/videos/${id}/edit`, body, values);
}

function spec(command, path, body, values) {
  return {
    method: 'POST',
    path,
    body,
    idempotencyKey: values.idempotencyKey ?? deriveIdempotencyKey({ command, method: 'POST', path, body }),
  };
}

function dryRunFor(build) {
  return async (ctx) => {
    const request = build(ctx);
    const data = { dryRun: true, method: request.method, url: `${ctx.auth.apiBase}${request.path}`, body: request.body };
    return { envelope: { success: true, data }, human: `POST ${request.path} ${JSON.stringify(request.body).slice(0, 200)}` };
  };
}

function handlerFor(build, waiterId, failHint) {
  return async (ctx) => {
    const { values, output } = ctx;
    const first = (await ctx.request(build(ctx))).envelope;
    if (!values.wait || values.validateOnly) return { envelope: first };
    const waiter = WAITERS[waiterId];
    let data = first?.data ?? {};
    if (!waiter.terminal(data)) {
      output.note(`working (${waiter.progress(data)})`);
      const final = await pollUntilTerminal({
        request: async (pollSpec) => (await ctx.request(pollSpec)).envelope,
        pollRequest: waiter.poll(data),
        terminal: waiter.terminal,
        deadline: Date.now() + Math.round((values.timeout ?? 1800) * 1000),
        intervalMs: Math.round((values.pollInterval ?? 3) * 1000),
        onTick: ({ envelope, done }) => {
          if (!done) output.note(`still working: ${waiter.progress(envelope?.data ?? {})}`);
        },
      });
      data = final?.data ?? {};
    }
    if (waiter.failed(data)) throw failure(`it failed: ${data.error ?? 'unknown error'}`, failHint);
    return { envelope: { success: true, data } };
  };
}

export const remixCommand = handlerFor(remixSpec, 'creation', 'Unused usage is released. Try another link or topic.');
export const remixDryRun = dryRunFor(remixSpec);
export const clipCommand = handlerFor(clipSpec, 'creation', 'Usage not used is released.');
export const clipDryRun = dryRunFor(clipSpec);
export const bulkCommand = handlerFor(bulkSpec, 'bulk', 'Rows that failed are refunded. Check `looptake bulk-status <id>`.');
export const bulkDryRun = dryRunFor(bulkSpec);
export const editCommand = handlerFor(editSpec, 'creation', 'Unused usage is released.');
export const editDryRun = dryRunFor(editSpec);
