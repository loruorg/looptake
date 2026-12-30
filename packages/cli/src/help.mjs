/**
 * `--help`, generated from `COMMANDS` and `ENDPOINTS`, so help matches dispatch and flag
 * descriptions match the API reference.
 */
import { RATE_LIMIT_GROUPS, typeLabel } from './api-spec.gen.mjs';
import { COMMANDS, GROUP_BLURBS, commandGroups, commandName, descriptionFor, endpointFor, optionsFor, positionalNames, summaryFor } from './commands.mjs';
import { EXIT, EXIT_CODES } from './exit.mjs';
import { configPath } from './config.mjs';

const MIN_WIDTH = 60;
const MAX_WIDTH = 96;

export function terminalWidth(stream = process.stderr) {
  const columns = stream?.columns ?? 80;
  return Math.max(MIN_WIDTH, Math.min(columns, MAX_WIDTH));
}

export function wrap(text, width, indent = '') {
  const words = String(text).split(/\s+/).filter(Boolean);
  const lines = [];
  let line = '';
  for (const word of words) {
    if (line === '') line = word;
    else if (`${line} ${word}`.length + indent.length <= width) line += ` ${word}`;
    else {
      lines.push(indent + line);
      line = word;
    }
  }
  if (line !== '') lines.push(indent + line);
  return lines.join('\n');
}

const ENV_HELP = [
  ['LOOPTAKE_API_KEY', 'The key to use. Beats the stored login, so CI needs no `looptake login`.'],
  ['LOOPTAKE_API_BASE', 'Override the API base URL. Defaults to https://looptake.com/api/v1.'],
  ['LOOPTAKE_MCP_ENTRY', 'Path to the MCP server entry point, for `looptake mcp`.'],
  ['NO_COLOR', 'Any value turns colour off.'],
];

// ─────────────────────────────── root ───────────────────────────────

export function rootHelp({ version, width = terminalWidth() } = {}) {
  const groups = commandGroups();
  const singles = COMMANDS.filter((c) => c.words.length === 1);
  const out = [];

  out.push(`looptake ${version} — make the whole video.`);
  out.push('');
  out.push(wrap('The open-source AI studio for videos with more than one shot. Script, cast, generate, edit and post through ViceVox from the command line. Every command is one call to the public REST API v1.', width));
  out.push('');
  out.push(heading('USAGE'));
  out.push('  looptake <command> [subcommand] [options]');
  out.push('');

  out.push(heading('COMMANDS'));
  const rows = [
    ...singles.map((command) => [`  ${commandName(command)}`, summaryFor(command)]),
    ...[...groups.entries()].map(([group, commands]) => [
      `  ${group} <subcommand>`,
      `${GROUP_BLURBS[group] ?? ''} (${commands.map((c) => c.words.slice(1).join(' ')).join(', ')})`,
    ]),
  ];
  out.push(twoColumn(rows, width));
  out.push('');

  out.push(heading('GLOBAL OPTIONS'));
  out.push(optionBlock(optionsFor({ words: ['whoami'], endpoint: 'get-me' }).filter((o) => o.in === 'local'), width));
  out.push('');

  out.push(heading('EXIT CODES'));
  out.push(twoColumn(EXIT_CODES.map((e) => [`  ${e.code}  ${e.name}`, e.meaning]), width));
  out.push('');

  out.push(heading('FOR AGENTS'));
  out.push(
    wrap('Run `looptake instructions` first. It is a short guide for coding agents: setup, one example for each job, the MCP server and what only a person can do. `looptake check` says what the setup still needs.', width, '  '),
  );
  out.push('');
  out.push(
    wrap('--json prints only the API envelope on stdout: {"success":true,"data":…} on success, {"success":false,"error":{"type","message"}} on failure. Progress, warnings and errors are written to stderr, so stdout is always parseable. The exit code above tells you what happened without reading either.', width, '  '),
  );
  out.push('');

  out.push(heading('ENVIRONMENT'));
  out.push(twoColumn(ENV_HELP.map(([name, meaning]) => [`  ${name}`, meaning]), width));
  out.push('');
  out.push(`Key file: ${configPath()} (mode 0600)`);
  out.push('Docs: https://looptake.com/developers/docs/cli');
  out.push('');
  out.push('Run `looptake <command> --help` for the flags of one command.');
  return out.join('\n');
}

// ─────────────────────────────── group ───────────────────────────────

export function groupHelp(group, { width = terminalWidth() } = {}) {
  const commands = commandGroups().get(group) ?? [];
  const out = [];
  out.push(`looptake ${group} — ${GROUP_BLURBS[group] ?? ''}`.trim());
  out.push('');
  out.push(heading('SUBCOMMANDS'));
  out.push(
    twoColumn(
      commands.map((command) => {
        const endpoint = endpointFor(command);
        const args = positionalNames(command).map((n) => ` <${n}>`).join('');
        return [`  looptake ${commandName(command)}${args}`, `${summaryFor(command)}${endpoint ? ` [${endpoint.method} ${endpoint.path}]` : ''}`];
      }),
      width,
    ),
  );
  out.push('');
  out.push(`Run \`looptake ${group} <subcommand> --help\` for the flags of one subcommand.`);
  return out.join('\n');
}

// ────────────────────────────── command ──────────────────────────────

export function commandHelp(command, { width = terminalWidth() } = {}) {
  const endpoint = endpointFor(command);
  const options = optionsFor(command);
  const positionals = positionalNames(command);
  const out = [];

  out.push(`looptake ${commandName(command)} — ${summaryFor(command)}`);
  if (endpoint) {
    const group = RATE_LIMIT_GROUPS[endpoint.rateLimit];
    const facts = [
      `${endpoint.method} ${endpoint.path}`,
      `scope ${endpoint.scope}`,
      `${group.limit} requests / ${group.windowSeconds}s`,
    ];
    if (endpoint.usage) facts.push(`uses the plan per ${endpoint.usage.per}`);
    if (endpoint.idempotent) facts.push('Idempotency-Key sent automatically');
    if (endpoint.status === 202) facts.push('202, poll for the result');
    out.push(`  ${facts.join('  ·  ')}`);
  }
  out.push('');
  out.push(wrap(descriptionFor(command), width));
  out.push('');

  out.push(heading('USAGE'));
  const args = positionals.map((n) => ` <${n}>`).join('');
  out.push(`  looptake ${commandName(command)}${args} [options]`);
  for (const alias of command.aliases ?? []) out.push(`  looptake ${alias.join(' ')}${args} [options]   (alias)`);
  out.push('');

  const sections = [
    ['ARGUMENTS', options.filter((o) => o.in === 'path')],
    [endpoint?.method === 'GET' || endpoint?.method === 'DELETE' ? 'QUERY OPTIONS' : 'BODY OPTIONS', options.filter((o) => o.in === 'query' || o.in === 'body')],
    ['COMMAND OPTIONS', options.filter((o) => o.in === 'local' && !isGlobal(o) && !isWait(o))],
    ['WAITING', options.filter(isWait)],
    ['GLOBAL OPTIONS', options.filter(isGlobal)],
  ];
  for (const [title, list] of sections) {
    if (list.length === 0) continue;
    out.push(heading(title));
    out.push(optionBlock(list, width));
    out.push('');
  }

  if (command.wait) {
    out.push(heading('WAIT BEHAVIOUR'));
    out.push(wrap(waitSentence(command), width, '  '));
    out.push('');
  }

  if (endpoint?.notes?.length) {
    out.push(heading('NOTES'));
    for (const note of endpoint.notes) out.push(wrap(`- ${note.replace(/`/g, '')}`, width, '  '));
    out.push('');
  }

  if (command.examples?.length) {
    out.push(heading('EXAMPLES'));
    for (const example of command.examples) out.push(`  ${example}`);
    out.push('');
  }

  out.push(heading('EXIT CODES'));
  out.push(twoColumn(EXIT_CODES.map((e) => [`  ${e.code}  ${e.name}`, e.meaning]), width));
  return out.join('\n');
}

const WAIT_SENTENCES = {
  post: 'Polls GET /posts/{id} until the status is posted, partial, failed or cancelled, or until renderStatus is failed. A post scheduled further into the future than the --timeout budget is not polled at all: the create response is printed and the exit code stays 0.',
  content: 'Polls GET /content/{id} until renderStatus is ready or failed.',
  video: 'Polls GET /videos/{id} until the status is ready or failed.',
  creation: 'Polls GET /videos/{id} until the status is ready or failed.',
  bulk: 'Polls GET /videos/bulk/{id} until every video of the batch is ready or failed.',
  labRun: 'Polls GET /lab/runs/{id} until the run is no longer queued or running.',
  production: 'Polls GET /productions/{id} until the status is no longer running. It also ends at approval: a person has to look at the stage, and the exit code is 0.',
  automation: 'Polls GET /automations/{id} until the status leaves generating. A cancelled run exits 1.',
  automationGenerate:
    'Polls GET /automations/{id} until the status leaves generating. Reaching review or launched exits 0; anything else — cancelled, or a run that fell back to draft — means the generation produced nothing and exits 1.',
  brand: 'Polls GET /workspaces/{id} until brandContext.refreshedAt moves past the moment the analysis was requested.',
  self: 'Repeats this request while it answers 409, which is how the endpoint reports that it has just started the render.',
};

// Both numbers are read from `exit.mjs`, which is the file the table above this sentence is also
// built from. They were typed by hand and said 8, while the code and that same table said 9 — so
// `--help` told a script one number twice and the other number once, in one screen of output.
const waitSentence = (command) =>
  `${WAIT_SENTENCES[command.wait] ?? ''} Polling backs off from --poll-interval to 15s. Reaching a failed terminal state exits ${EXIT.FAILURE}; running out of --timeout exits ${EXIT.TIMEOUT}.`;

const isGlobal = (option) => GLOBAL_FLAGS.has(option.flag);
const isWait = (option) => WAIT_FLAGS.has(option.flag);
const GLOBAL_FLAGS = new Set(['json', 'key', 'base', 'request-timeout', 'retries', 'dry-run', 'quiet', 'verbose', 'color', 'help']);
const WAIT_FLAGS = new Set(['wait', 'timeout', 'poll-interval']);

// ─────────────────────────────── layout ───────────────────────────────

const heading = (text) => text;

/** `--count <integer 1-10>`; enums show their values when they fit. */
export function optionSignature(option) {
  const names = [`--${option.flag}`, ...(option.aliases ?? []).map((a) => `--${a}`)];
  if (option.short) names.unshift(`-${option.short}`);
  const label = names.join(', ');
  if (option.type === 'boolean') return label;
  const values = option.values?.join('|');
  const placeholder = values && values.length <= 44 ? values : typeLabel(option);
  return `${label} <${placeholder}>`;
}

export function optionBlock(options, width) {
  const rows = options.map((option) => {
    const signature = optionSignature(option);
    const extras = [];
    if (option.required) extras.push('required');
    if (option.apiDefault !== undefined) extras.push(`default ${option.apiDefault}`);
    // An enum too wide for the signature still has to say what it accepts somewhere, or the only
    // way to find out is a 400.
    if (option.values?.length && !signature.includes(option.values[0])) extras.push(`one of: ${option.values.join(', ')}`);
    const suffix = extras.length ? ` (${extras.join('; ')})` : '';
    return [`  ${signature}`, `${option.description}${suffix}`];
  });
  return twoColumn(rows, width);
}

/**
 * Two columns that fall back to two lines when the left one is wide, so one long flag does not
 * push every description off a narrow terminal.
 */
export function twoColumn(rows, width) {
  if (rows.length === 0) return '';
  const lefts = rows.map(([left]) => left.length);
  const gutter = Math.min(Math.max(...lefts) + 2, Math.floor(width * 0.45));
  const out = [];
  for (const [left, right] of rows) {
    if (!right) {
      out.push(left);
      continue;
    }
    const wrapped = wrap(right, width - gutter).split('\n');
    if (left.length + 2 > gutter) {
      out.push(left);
      for (const line of wrapped) out.push(' '.repeat(gutter) + line);
      continue;
    }
    out.push(left + ' '.repeat(gutter - left.length) + wrapped[0]);
    for (const line of wrapped.slice(1)) out.push(' '.repeat(gutter) + line);
  }
  return out.join('\n');
}
