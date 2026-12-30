/**
 * The three commands that are not a single API call: `login`, `logout` and `mcp`.
 *
 * Each returns `{ envelope, human?, exitCode?, silent? }` so the dispatcher prints them through
 * the same two-stream contract as everything else — `--json` on `looptake login` yields a parseable
 * envelope, not a sentence.
 */
import { spawn } from 'node:child_process';
import { access, readFile } from 'node:fs/promises';
import { constants } from 'node:fs';
import { dirname, isAbsolute, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { CliError, EXIT, authError, failure, usageError } from './exit.mjs';
import { configPath, isTestKey, looksLikeKey, readConfig, redactKey, writeConfig } from './config.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const PACKAGE_ROOT = resolve(HERE, '..');

// ─────────────────────────────── login ───────────────────────────────

/**
 * What `--dry-run` means for each local command. `dispatch` refuses the flag for a handler
 * command with no entry here.
 */
export async function loginDryRun(ctx) {
  const { values, auth } = ctx;
  const source = values.key
    ? '--key'
    : process.env.LOOPTAKE_API_KEY
      ? 'LOOPTAKE_API_KEY'
      : process.stdin.isTTY
        ? 'a hidden prompt'
        : 'stdin';

  const data = {
    dryRun: true,
    wouldReadKeyFrom: source,
    wouldVerify: values.force ? null : `GET ${auth.apiBase}/me`,
    wouldWrite: configPath(),
    mode: '0600',
    overwritesExistingKey: Boolean((await readConfig()).apiKey),
  };
  return {
    envelope: { success: true, data },
    human:
      `Would read the key from ${source}, ` +
      `${values.force ? 'store it without verifying' : `verify it against ${auth.apiBase}/me`}, ` +
      `and write ${configPath()} at 0600.${data.overwritesExistingKey ? ' A key is already stored and would be replaced.' : ''}`,
  };
}

export async function logoutDryRun() {
  const config = await readConfig();
  const data = {
    dryRun: true,
    wouldClear: Boolean(config.apiKey),
    config: configPath(),
    key: config.apiKey ? redactKey(config.apiKey) : null,
  };
  return {
    envelope: { success: true, data },
    human: config.apiKey
      ? `Would remove ${redactKey(config.apiKey)} from ${configPath()}. Nothing has been removed.`
      : `No stored key in ${configPath()}. Nothing to remove.`,
  };
}

export async function mcpDryRun(ctx) {
  const { auth, forwarded } = ctx;
  const { entry, source } = await resolveMcpEntry();
  const { command, args } = mcpProcess(entry);
  const data = {
    dryRun: true,
    wouldSpawn: [command, ...args, ...forwarded],
    entrySource: source,
    // Redacted, always. A dry run is the output most likely to be pasted into an issue.
    env: { LOOPTAKE_API_BASE: auth.apiBase, LOOPTAKE_API_KEY: auth.apiKey ? redactKey(auth.apiKey) : null },
  };
  return {
    envelope: { success: true, data },
    human: `Would run ${[command, ...args].join(' ')} against ${auth.apiBase}. Nothing has been started.`,
  };
}

export async function loginCommand(ctx) {
  const { values, output, auth } = ctx;
  const key = await resolveNewKey(ctx);

  if (!looksLikeKey(key)) {
    throw usageError(
      'that does not look like an Looptake API key',
      'Keys start with lt_live_ or lt_test_. Create one in the dashboard under Developers.',
    );
  }

  const apiBase = auth.apiBase;
  let identity = null;

  if (!values.force) {
    // GET /me is the only endpoint that needs no scope, which makes it the honest test of a key:
    // anything that fails here would have failed on the next command anyway, and storing a dead
    // key just moves the confusion one step further from the cause.
    output.note(`verifying against ${apiBase}/me`);
    try {
      const { envelope } = await ctx.request({ method: 'GET', path: '/me', apiKey: key, apiBase });
      identity = envelope.data;
    } catch (err) {
      if (err instanceof CliError && err.type === 'unauthorized') {
        throw authError('that key was rejected', 'Check that you pasted the whole key, and that it has not been revoked.');
      }
      throw err;
    }
  }

  const previous = await readConfig();
  const path = await writeConfig({
    ...previous,
    apiKey: key,
    // Only persist a base that differs from the built-in default, so a future change to the
    // default reaches everyone who never chose one.
    apiBase: ctx.explicitBase ?? previous.apiBase,
    keyId: identity?.key?.id ?? previous.keyId,
    savedAt: new Date().toISOString(),
  });

  if (isTestKey(key)) output.note('this is a test key: calls will not reach ViceVox');

  const data = {
    stored: path,
    mode: '0600',
    key: redactKey(key),
    apiBase,
    verified: Boolean(identity),
    team: identity?.team ?? null,
    credits: identity?.usage?.balance ?? null,
    scopes: identity?.key?.scopes ?? null,
  };

  const human = identity
    ? `Logged in to ${identity.team?.name ?? 'your team'}${identity.usage?.plan ? ` on the ${identity.usage.plan.name} plan` : ''}.\n` +
      `Key ${redactKey(key)} stored at ${path} (0600).`
    : `Key ${redactKey(key)} stored at ${path} (0600) without verification.`;

  return { envelope: { success: true, data }, human };
}

/** --key, then the environment, then piped stdin, then a hidden prompt. */
async function resolveNewKey(ctx) {
  const explicit = ctx.values.key;
  if (explicit) return explicit.trim();

  if (process.env.LOOPTAKE_API_KEY) {
    ctx.output.note('using the key from LOOPTAKE_API_KEY');
    return process.env.LOOPTAKE_API_KEY.trim();
  }

  if (!process.stdin.isTTY) {
    const piped = (await ctx.readStdin()).trim();
    if (piped) return piped;
    throw usageError('no key on stdin', 'Pipe the key in, or pass --key, or run `looptake login` from a terminal.');
  }

  return (await promptSecret('Looptake API key: ')).trim();
}

/**
 * Read a secret without echoing it, so the key never reaches the scrollback.
 */
function promptSecret(question) {
  return new Promise((resolvePrompt, rejectPrompt) => {
    const stdin = process.stdin;
    process.stderr.write(question);
    const wasRaw = Boolean(stdin.isRaw);
    stdin.setRawMode?.(true);
    stdin.resume();
    stdin.setEncoding('utf8');

    let value = '';
    const finish = (fn, argument) => {
      stdin.removeListener('data', onData);
      stdin.setRawMode?.(wasRaw);
      stdin.pause();
      process.stderr.write('\n');
      fn(argument);
    };
    const onData = (chunk) => {
      for (const char of chunk) {
        if (char === '\r' || char === '\n' || char === '\u0004') return finish(resolvePrompt, value);
        if (char === '\u0003') return finish(rejectPrompt, usageError('cancelled'));
        if (char === '\u007f' || char === '\b') {
          value = value.slice(0, -1);
          continue;
        }
        if (char < ' ') continue;
        value += char;
      }
      return undefined;
    };
    stdin.on('data', onData);
  });
}

// ─────────────────────────────── logout ───────────────────────────────

export async function logoutCommand({ output }) {
  const config = await readConfig();
  const had = Boolean(config.apiKey);
  const { apiKey, keyId, savedAt, ...rest } = config;
  const path = await writeConfig(rest);

  if (process.env.LOOPTAKE_API_KEY) {
    output.warn('LOOPTAKE_API_KEY is still set in this environment and takes precedence over the config file.');
  }

  return {
    envelope: { success: true, data: { cleared: had, config: path } },
    human: had ? `Removed the stored key from ${path}.` : `No stored key in ${path}.`,
  };
}

// ─────────────────────────────── mcp ───────────────────────────────

/**
 * Where the MCP server might be, in search order: the env var, then the monorepo sibling
 * (`packages/mcp`), then the rest.
 */
export const MCP_CANDIDATES = Object.freeze([
  '../mcp/bin/looptake-mcp.mjs',
  '../mcp/bin/mcp.mjs',
  '../mcp/src/server.mjs',
  '../mcp/server.mjs',
  '../mcp/index.mjs',
]);

const NODE_MODULES_PACKAGES = Object.freeze(['@looptake/mcp', 'looptake-mcp']);

const exists = async (path) => {
  try {
    await access(path, constants.R_OK);
    return true;
  } catch {
    return false;
  }
};

/** The `bin` field of a package.json, whether it is a string or a map. */
function binEntry(pkg) {
  if (typeof pkg?.bin === 'string') return pkg.bin;
  if (pkg?.bin && typeof pkg.bin === 'object') return Object.values(pkg.bin)[0];
  if (typeof pkg?.main === 'string') return pkg.main;
  return null;
}

async function entryFromPackage(packageDir) {
  const manifest = join(packageDir, 'package.json');
  if (!(await exists(manifest))) return null;
  try {
    const pkg = JSON.parse(await readFile(manifest, 'utf8'));
    const bin = binEntry(pkg);
    if (!bin) return null;
    const entry = resolve(packageDir, bin);
    return (await exists(entry)) ? entry : null;
  } catch {
    return null;
  }
}

export async function resolveMcpEntry({ from = PACKAGE_ROOT, cwd = process.cwd() } = {}) {
  const fromEnv = process.env.LOOPTAKE_MCP_ENTRY;
  if (fromEnv) {
    const entry = isAbsolute(fromEnv) ? fromEnv : resolve(cwd, fromEnv);
    if (!(await exists(entry))) {
      throw failure(`LOOPTAKE_MCP_ENTRY points at ${entry}, which does not exist`);
    }
    return { entry, source: 'LOOPTAKE_MCP_ENTRY' };
  }

  // Ask the sibling package where its own entry point is, rather than guessing a filename it is
  // free to rename.
  const sibling = resolve(from, '../mcp');
  const declared = await entryFromPackage(sibling);
  if (declared) return { entry: declared, source: 'packages/mcp package.json bin' };

  for (const candidate of MCP_CANDIDATES) {
    const entry = resolve(from, candidate);
    if (await exists(entry)) return { entry, source: candidate };
  }

  for (const dir of nodeModulesChain(cwd).concat(nodeModulesChain(from))) {
    for (const name of NODE_MODULES_PACKAGES) {
      const entry = await entryFromPackage(join(dir, name));
      if (entry) return { entry, source: `${dir}/${name}` };
    }
  }

  return { entry: null, source: 'npx' };
}

/** What starts the server: Node with the entry point found, else npx with the published package. */
function mcpProcess(entry) {
  if (entry) return { command: process.execPath, args: [entry] };
  return { command: process.platform === 'win32' ? 'npx.cmd' : 'npx', args: ['-y', NODE_MODULES_PACKAGES[0]] };
}

function nodeModulesChain(start) {
  const dirs = [];
  let current = start;
  for (;;) {
    dirs.push(join(current, 'node_modules'));
    const parent = dirname(current);
    if (parent === current) return dirs;
    current = parent;
  }
}

export async function mcpCommand(ctx) {
  const { output, auth, values, forwarded } = ctx;
  const { entry, source } = await resolveMcpEntry();
  const { command, args } = mcpProcess(entry);

  if (values.printEntry) {
    return { envelope: { success: true, data: { entry, source } }, human: entry ?? args.at(-1) };
  }

  // The server reads the same two environment variables the CLI does, so a key that was stored
  // by `looptake login` reaches it without the agent's launcher having to know about the config
  // file at all.
  const env = { ...process.env, LOOPTAKE_API_BASE: auth.apiBase };
  if (auth.apiKey) env.LOOPTAKE_API_KEY = auth.apiKey;

  output.note(`starting MCP server: ${entry ?? args.at(-1)}`);
  // A .cmd file starts only through a shell on Windows. The arguments are our own and the caller's.
  const child = spawn(command, [...args, ...forwarded], { stdio: 'inherit', env, shell: command.endsWith('.cmd') });

  const code = await new Promise((resolvePromise, rejectPromise) => {
    child.on('error', (err) => rejectPromise(failure(`cannot start the MCP server: ${err.message}`, entry ?? 'Install it: npm i -g @looptake/mcp')));
    child.on('exit', (exitCode, signal) => resolvePromise(signal ? EXIT.FAILURE : (exitCode ?? EXIT.FAILURE)));
  });

  return { silent: true, exitCode: code };
}

export const mcpPackageRoot = PACKAGE_ROOT;
export const configFileForHelp = configPath;
