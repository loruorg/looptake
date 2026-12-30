/**
 * The dispatcher: resolves words to a command in `COMMANDS`, parses the rest with that command's
 * options, sends the request, optionally waits, and returns an exit code.
 */
import { readFile } from 'node:fs/promises';
import { coerceValues, parseTokens, readStdin, scanBooleanFlag, toFlag } from './args.mjs';
import { endpointById } from './api-spec.gen.mjs';
import { COMMANDS, commandGroups, commandIndex, commandName, optionsFor, positionalNames } from './commands.mjs';
import { CliError, EXIT, usageError } from './exit.mjs';
import { commandHelp, groupHelp, rootHelp } from './help.mjs';
import { DEFAULT_REQUEST_TIMEOUT_MS, DEFAULT_RETRIES, apiRequest } from './http.mjs';
import { createOutput } from './output.mjs';
import { deriveIdempotencyKey } from './idempotency.mjs';
import { redactKey, requireKey, resolveAuth } from './config.mjs';
import { WAITERS, pollUntilTerminal, refusalReason } from './wait.mjs';

export const VERSION = JSON.parse(await readFile(new URL('../package.json', import.meta.url), 'utf8')).version;

const DEFAULT_WAIT_TIMEOUT_S = 600;
const DEFAULT_POLL_INTERVAL_S = 2;

/**
 * Read the flags that change how a failure is reported (`--json`), before anything can fail.
 */
export function prescan(argv) {
  return {
    json: scanBooleanFlag(argv, 'json') ?? false,
    quiet: (scanBooleanFlag(argv, 'quiet', { short: 'q' }) ?? false) === true,
    verbose: scanBooleanFlag(argv, 'verbose') ?? false,
    color: scanBooleanFlag(argv, 'color'),
  };
}

export async function main(argv = process.argv.slice(2)) {
  const flags = prescan(argv);
  const output = createOutput({ json: flags.json, quiet: flags.quiet, color: flags.color });
  try {
    return await dispatch(argv, output, flags);
  } catch (err) {
    const error = err instanceof CliError ? err : new CliError(err?.message ?? String(err), { exitCode: EXIT.FAILURE });
    output.fail(error);
    return error.exitCode;
  }
}

async function dispatch(argv, output, flags) {
  if (argv.length === 0 || argv[0] === '--help' || argv[0] === '-h') {
    output.say(rootHelp({ version: VERSION }));
    return EXIT.OK;
  }
  if (argv[0] === '--version' || argv[0] === '-v' || argv[0] === '-V' || argv[0] === 'version') {
    if (output.json) output.result({ success: true, data: { version: VERSION, node: process.versions.node } });
    else output.say(VERSION);
    return EXIT.OK;
  }

  // `looptake help posts create` is `looptake posts create --help`, which is the spelling people
  // reach for first and the one that costs nothing to support.
  const words = argv[0] === 'help' ? argv.slice(1) : argv;
  const askedForHelp = argv[0] === 'help';

  if (words.length === 0) {
    output.say(rootHelp({ version: VERSION }));
    return EXIT.OK;
  }

  const match = resolveCommand(words);
  if (!match.command) {
    if (match.group) {
      // A bare group name is a question, not a mistake.
      if (match.unknownSub) {
        output.fail(usageError(`unknown subcommand: ${match.group} ${match.unknownSub}`, `Run \`looptake ${match.group} --help\` for the list.`));
        return EXIT.USAGE;
      }
      output.say(groupHelp(match.group));
      return EXIT.OK;
    }
    output.fail(usageError(`unknown command: ${words[0]}`, suggestCommand(words[0])));
    return EXIT.USAGE;
  }

  const { command, rest } = match;
  const tokens = askedForHelp ? [...rest, '--help'] : rest;

  // Everything after `--` belongs to whatever the command launches, not to the parser.
  const separator = tokens.indexOf('--');
  const own = separator === -1 ? tokens : tokens.slice(0, separator);
  const forwarded = separator === -1 ? [] : tokens.slice(separator + 1);

  if (own.includes('--help') || own.includes('-h')) {
    output.say(commandHelp(command));
    return EXIT.OK;
  }

  const options = optionsFor(command);
  const { raw, positionals } = parseTokens(own, options);
  const { values } = await coerceValues(raw, options, { stdin: readStdin });

  // The output was created from a prescan; rebuild it now that the real flags are known, so that
  // `--color` and `--quiet` given as `--color=true` style also take effect.
  const out = createOutput({
    json: Boolean(values.json ?? flags.json),
    quiet: Boolean(values.quiet ?? flags.quiet),
    color: values.color ?? flags.color,
  });

  const auth = await resolveAuth({ key: values.key, base: values.base });
  const verbose = Boolean(values.verbose ?? flags.verbose);

  const ctx = {
    command,
    values,
    positionals,
    forwarded,
    output: out,
    auth,
    version: VERSION,
    explicitBase: values.base,
    readStdin,
    request: makeRequester({ auth, values, output: out, verbose }),
  };

  if (command.handler) {
    // `--dry-run` is global; a handler command with no dry-run describer refuses it rather than
    // acting.
    if (values.dryRun) {
      if (!command.dryRun) {
        throw usageError(
          `${commandName(command)} does not support --dry-run`,
          'It is not a single API call, and nothing here can describe it without doing it.',
        );
      }
      const preview = await command.dryRun(ctx);
      out.result(preview.envelope, { human: preview.human });
      return EXIT.OK;
    }

    const result = await command.handler(ctx);
    if (!result?.silent) out.result(result.envelope, { human: result.human });
    return result?.exitCode ?? EXIT.OK;
  }

  return runApiCommand(command, ctx);
}

/** Longest match first: `posts create` before `posts`. */
export function resolveCommand(words) {
  const index = commandIndex();
  for (const length of [3, 2, 1]) {
    if (words.length < length) continue;
    const key = words.slice(0, length).join(' ');
    const command = index.get(key);
    if (command) return { command, rest: words.slice(length) };
  }
  const groups = commandGroups();
  if (groups.has(words[0])) {
    const second = words[1];
    return { group: words[0], unknownSub: second && !second.startsWith('-') ? second : null };
  }
  return {};
}

function suggestCommand(word) {
  const names = COMMANDS.flatMap((c) => [commandName(c), ...(c.aliases ?? []).map((a) => a.join(' '))]);
  const guess = names.find((n) => n.startsWith(word)) ?? names.find((n) => n.includes(word));
  return guess ? `Did you mean \`looptake ${guess}\`? Run \`looptake --help\` for everything.` : 'Run `looptake --help` for the list of commands.';
}

/** One requester per invocation, so every call in a `--wait` loop shares the same settings. */
function makeRequester({ auth, values, output, verbose }) {
  const requestTimeoutMs =
    values.requestTimeout !== undefined ? Math.round(values.requestTimeout * 1000) : DEFAULT_REQUEST_TIMEOUT_MS;
  const retries = values.retries ?? DEFAULT_RETRIES;

  const onEvent = (event) => {
    if (event.kind === 'retry') {
      output.note(`retrying after ${Math.round(event.delay)}ms (${event.reason})`);
      return;
    }
    if (!verbose) return;
    if (event.kind === 'request') output.note(`${event.method} ${event.url}${event.attempt > 1 ? ` (attempt ${event.attempt})` : ''}`);
    if (event.kind === 'response') {
      const rl = event.rateLimit;
      const budget = rl?.limit != null ? ` ratelimit ${rl.remaining}/${rl.limit}` : '';
      output.note(`← ${event.status}${budget}`);
    }
  };

  return (spec) =>
    apiRequest({
      ...spec,
      apiBase: spec.apiBase ?? auth.apiBase,
      apiKey: spec.apiKey ?? (spec.public ? auth.apiKey : requireKey(auth)),
      version: VERSION,
      timeoutMs: requestTimeoutMs,
      retries,
      onEvent,
    });
}

// ─────────────────────────── API commands ───────────────────────────

async function runApiCommand(command, ctx) {
  const endpoint = endpointById(command.endpoint);
  const { values, output } = ctx;

  const path = fillPath(command, endpoint, ctx);
  const { query, body } = collect(command, ctx);
  command.transform?.({ values, query, body, ctx });

  const hasBody = endpoint.method !== 'GET' && endpoint.method !== 'DELETE' && Object.keys(body).length > 0;
  const idempotencyKey = endpoint.idempotent
    ? values.idempotencyKey ??
      deriveIdempotencyKey({ command: commandName(command), method: endpoint.method, path, query, body: hasBody ? body : null })
    : undefined;

  const spec = {
    method: endpoint.method,
    path,
    query: Object.keys(query).length > 0 ? query : undefined,
    body: hasBody ? body : undefined,
    idempotencyKey,
    // The catalogs. `GET /me` takes any key, but it needs one.
    public: endpoint.scope === 'any' && endpoint.id !== 'get-me',
  };

  if (values.dryRun) return dryRun(spec, ctx);

  // The one endpoint that answers a file, not the envelope; no wait applies. `--json` is refused,
  // because stdout under `--json` must parse as JSON.
  if (endpoint.produces && endpoint.produces !== 'application/json') {
    if (values.json) {
      throw usageError(
        `\`${commandName(command)}\` answers ${endpoint.produces}, so --json has nothing to convert.`,
        'Redirect stdout to a file instead, or use `looptake analytics posts --json` for the same rows as JSON.',
      );
    }
    const { text } = await ctx.request(spec);
    output.file(text);
    return EXIT.OK;
  }

  const wants = Boolean(values.wait);
  const waiter = command.wait ? WAITERS[command.wait] : null;
  const startedAt = Date.now();
  const deadline = startedAt + Math.round((values.timeout ?? DEFAULT_WAIT_TIMEOUT_S) * 1000);
  const intervalMs = Math.round((values.pollInterval ?? DEFAULT_POLL_INTERVAL_S) * 1000);

  // `content download` answers 409 while the render it just started is running, so with --wait
  // the retry loop wraps the first call rather than following it.
  if (wants && command.retryOnConflict) {
    const envelope = await retryThroughConflict(ctx, spec, { deadline, intervalMs });
    output.result(envelope);
    return EXIT.OK;
  }

  const first = await ctx.request(spec);
  if (!wants || !waiter) {
    output.result(first.envelope);
    return EXIT.OK;
  }

  const data = first.envelope?.data ?? {};
  const context = { startedAt };

  if (waiter.terminal(data, context)) {
    output.result(first.envelope);
    return waiter.failed(data) ? failed(output, waiter, data) : EXIT.OK;
  }

  const refusal = refusalReason(waiter, data, { deadline, now: startedAt });
  if (refusal) {
    // Refusing is not a failure: the post was created exactly as asked. Blocking a terminal for a
    // month to watch it happen is what would be wrong.
    output.note(`not waiting: this ${waiter.noun} is ${refusal}`);
    output.result(first.envelope);
    return EXIT.OK;
  }

  output.note(`waiting for the ${waiter.noun} (${waiter.progress(data)})`);
  const final = await pollUntilTerminal({
    request: async (pollSpec) => (await ctx.request(pollSpec)).envelope,
    pollRequest: waiter.poll(data),
    terminal: waiter.terminal,
    deadline,
    intervalMs,
    context,
    onTick: ({ envelope, done }) => {
      if (!done) output.note(`still working: ${waiter.progress(envelope?.data ?? {})}`);
    },
  });

  const finalData = final?.data ?? {};
  output.result(final);
  return waiter.failed(finalData, context) ? failed(output, waiter, finalData) : EXIT.OK;
}

function failed(output, waiter, data) {
  output.warn(`the ${waiter.noun} finished in a failed state: ${waiter.progress(data)}`);
  return EXIT.FAILURE;
}

async function retryThroughConflict(ctx, spec, { deadline, intervalMs }) {
  let delay = intervalMs;
  for (;;) {
    try {
      const { envelope } = await ctx.request(spec);
      return envelope;
    } catch (err) {
      if (!(err instanceof CliError) || err.type !== 'conflict') throw err;
      const remaining = deadline - Date.now();
      if (remaining <= 0) {
        throw new CliError('gave up waiting for the render to finish', {
          type: 'internal_error',
          exitCode: EXIT.TIMEOUT,
          hint: 'The render is still running. Re-run the command to pick it up.',
        });
      }
      ctx.output.note('render in progress, asking again');
      await new Promise((r) => setTimeout(r, Math.min(delay, remaining)));
      delay = Math.min(Math.round(delay * 1.6), 15_000);
    }
  }
}

/** Path parameters come from positionals, or from the flag of the same name. */
function fillPath(command, endpoint, ctx) {
  const names = positionalNames(command);
  const extra = ctx.positionals.length - names.length;
  if (extra > 0) {
    throw usageError(
      `unexpected argument: ${ctx.positionals[names.length]}`,
      names.length === 0 ? 'This command takes no positional arguments.' : `Expected only <${names.join('> <')}>.`,
    );
  }

  const filled = {};
  names.forEach((name, i) => {
    const value = ctx.positionals[i] ?? ctx.values[toFlag(name)];
    if (value === undefined || value === '') {
      throw usageError(`missing <${name}>`, `Usage: looptake ${commandName(command)} <${names.join('> <')}>`);
    }
    const { values } = endpoint.pathParams?.find((param) => param.name === name) ?? {};
    if (values?.length && !values.includes(value)) throw usageError(`<${name}>: ${value} is not one of ${values.join(', ')}`);
    filled[name] = value;
  });

  return endpoint.path.replace(/\{(\w+)\}/g, (_, name) => encodeURIComponent(filled[name]));
}

function collect(command, ctx) {
  const query = {};
  const body = {};
  for (const option of optionsFor(command)) {
    // Read by `name` (e.g. `scheduledTime`), not `flag` (`--scheduled-time`). `wire` is set where
    // the field name clashes with a global option: `lab run` sends `--music-key` as `key`.
    const value = ctx.values[option.name];
    if (value === undefined) continue;
    if (option.in === 'query') query[option.wire ?? option.name] = value;
    else if (option.in === 'body') body[option.wire ?? option.name] = value;
  }
  return { query, body };
}

function dryRun(spec, ctx) {
  const url = new URL(`${ctx.auth.apiBase}${spec.path}`);
  for (const [name, value] of Object.entries(spec.query ?? {})) {
    for (const item of Array.isArray(value) ? value : [value]) url.searchParams.append(name, String(item));
  }
  const headers = {
    Authorization: ctx.auth.apiKey ? `Bearer ${redactKey(ctx.auth.apiKey)}` : '(no key resolved)',
    Accept: 'application/json',
  };
  if (spec.body) headers['Content-Type'] = 'application/json';
  if (spec.idempotencyKey) headers['Idempotency-Key'] = spec.idempotencyKey;

  ctx.output.result({
    success: true,
    data: { dryRun: true, method: spec.method, url: url.toString(), headers, body: spec.body ?? null, keySource: ctx.auth.keySource },
  });
  return EXIT.OK;
}
