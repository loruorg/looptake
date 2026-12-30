/**
 * `looptake create "<prompt>"`: POST /videos, optionally wait, optionally post the result.
 *
 * A handler rather than a plain API command because `--post` is a second call that needs the
 * finished content id and an account id.
 */
import { deriveIdempotencyKey } from './idempotency.mjs';
import { failure, usageError } from './exit.mjs';
import { WAITERS, pollUntilTerminal } from './wait.mjs';

const BODY_FIELDS = ['length', 'format', 'language', 'voice', 'count', 'workspaceId'];

export const CREATE_OPTIONS = Object.freeze([
  { flag: 'post', name: 'post', in: 'local', type: 'string', description: 'Post the finished video to the first connected ViceVox account on this network, for example tiktok.' },
  { flag: 'at', name: 'at', in: 'local', type: 'string', description: 'With --post: schedule for this ISO 8601 time instead of posting now.' },
]);

/** The POST /videos request this invocation makes. */
export function createSpec(ctx) {
  const { positionals, values } = ctx;
  if (positionals.length > 1) {
    throw usageError(`unexpected argument: ${positionals[1]}`, 'Quote the prompt: looptake create "your video in one sentence".');
  }
  const prompt = (positionals[0] ?? values.prompt ?? '').trim();
  if (!prompt) throw usageError('missing <prompt>', 'Usage: looptake create "<prompt>" [--length 30s] [--wait]');
  if (values.at !== undefined && values.post === undefined) {
    throw usageError('--at needs --post', 'Say where to post: --post tiktok --at 2026-09-01T15:00:00Z');
  }
  const body = { prompt };
  for (const name of BODY_FIELDS) if (values[name] !== undefined) body[name] = values[name];
  const path = '/videos';
  return {
    method: 'POST',
    path,
    body,
    idempotencyKey: values.idempotencyKey ?? deriveIdempotencyKey({ command: 'create', method: 'POST', path, body }),
  };
}

export async function createDryRun(ctx) {
  const spec = createSpec(ctx);
  const data = { dryRun: true, method: spec.method, url: `${ctx.auth.apiBase}${spec.path}`, body: spec.body, then: ctx.values.post ? `post to ${ctx.values.post}${ctx.values.at ? ` at ${ctx.values.at}` : ''}` : null };
  return { envelope: { success: true, data }, human: `POST ${spec.path} ${JSON.stringify(spec.body)}` };
}

export async function createCommand(ctx) {
  const { values, output } = ctx;
  const spec = createSpec(ctx);
  const first = (await ctx.request(spec)).envelope;
  let video = first?.data ?? {};

  if (!values.wait && !values.post) return { envelope: first };

  const waiter = WAITERS.creation;
  const startedAt = Date.now();
  if (!waiter.terminal(video)) {
    output.note(`making the video (${waiter.progress(video)})`);
    const final = await pollUntilTerminal({
      request: async (pollSpec) => (await ctx.request(pollSpec)).envelope,
      pollRequest: waiter.poll(video),
      terminal: waiter.terminal,
      deadline: startedAt + Math.round((values.timeout ?? 900) * 1000),
      intervalMs: Math.round((values.pollInterval ?? 3) * 1000),
      onTick: ({ envelope, done }) => {
        if (!done) output.note(`still working: ${waiter.progress(envelope?.data ?? {})}`);
      },
    });
    video = final?.data ?? {};
  }
  if (waiter.failed(video)) {
    throw failure(`the video failed: ${video.error ?? 'unknown error'}`, 'Its usage was released. Try again or change the prompt.');
  }
  if (!values.post) return { envelope: { success: true, data: video } };

  const contentId = video.outputs?.[0]?.contentId;
  if (!contentId) throw failure('the video has no content to post');
  const accounts = ((await ctx.request({ method: 'GET', path: '/accounts' })).envelope?.data ?? []).filter(
    (a) => a.vicevoxPlatform === values.post,
  );
  const account = accounts.find((a) => a.status === 'connected') ?? accounts[0];
  if (!account) throw usageError(`no ${values.post} account is connected`, 'Connect one through ViceVox in the app, then run `looptake accounts list`.');

  const postBody = {
    contentId,
    selectedAccounts: { vicevox: [account.id] },
    schedule: values.at ? 'scheduled' : 'asap',
    ...(values.at ? { scheduledTime: values.at } : {}),
    ...(video.outputs[0].postCaption ? { caption: video.outputs[0].postCaption } : {}),
  };
  const post = (
    await ctx.request({
      method: 'POST',
      path: '/posts',
      body: postBody,
      idempotencyKey: deriveIdempotencyKey({ command: 'create --post', method: 'POST', path: '/posts', body: postBody }),
    })
  ).envelope?.data;
  return { envelope: { success: true, data: { video, post } } };
}
