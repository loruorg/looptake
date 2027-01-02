/**
 * The stored key, and which key a command uses.
 *
 * The file is `~/.config/looptake/config.json` (or under `$XDG_CONFIG_HOME`), mode 0600 in a 0700
 * directory, written to a temp file with final permissions and renamed, so the key never exists
 * at the umask.
 */
import { constants } from 'node:fs';
import { access, chmod, mkdir, readFile, rename, rm, stat, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { API_BASE } from './api-spec.gen.mjs';
import { CliError, EXIT, authError } from './exit.mjs';

/** Bump only if the shape changes in a way a previous version cannot read. */
const CONFIG_VERSION = 1;

export function configDir() {
  const xdg = process.env.XDG_CONFIG_HOME;
  const base = xdg && xdg.trim() !== '' ? xdg : join(homedir(), '.config');
  return join(base, 'looptake');
}

export function configPath() {
  return join(configDir(), 'config.json');
}

/** `{}` when there is no file yet. A missing config is the normal state before `looptake login`. */
export async function readConfig() {
  let raw;
  try {
    raw = await readFile(configPath(), 'utf8');
  } catch (err) {
    if (err.code === 'ENOENT') return {};
    throw new CliError(`cannot read ${configPath()}: ${err.message}`, { exitCode: EXIT.FAILURE });
  }
  try {
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === 'object' ? parsed : {};
  } catch {
    throw new CliError(`${configPath()} is not valid JSON`, {
      type: 'invalid_input',
      exitCode: EXIT.FAILURE,
      hint: 'Delete the file and run `looptake login` again.',
    });
  }
}

export async function writeConfig(next) {
  const dir = configDir();
  await mkdir(dir, { recursive: true, mode: 0o700 });
  // mkdir leaves an existing directory's mode alone, so tighten it explicitly. A world-readable
  // ~/.config/looptake with a 0600 file inside is still a directory listing that names the product
  // someone holds a key for.
  await chmod(dir, 0o700).catch(() => {});

  const body = `${JSON.stringify({ version: CONFIG_VERSION, ...next }, null, 2)}\n`;
  const tmp = join(dir, `.config.json.${process.pid}.tmp`);
  try {
    await writeFile(tmp, body, { mode: 0o600, flag: 'wx' });
    await rename(tmp, configPath());
  } catch (err) {
    await rm(tmp, { force: true });
    throw new CliError(`cannot write ${configPath()}: ${err.message}`, { exitCode: EXIT.FAILURE });
  }
  return configPath();
}

export async function updateConfig(mutate) {
  const current = await readConfig();
  return writeConfig(mutate({ ...current }) ?? current);
}

export async function configFileMode() {
  try {
    const st = await stat(configPath());
    return st.mode & 0o777;
  } catch {
    return null;
  }
}

export async function configExists() {
  try {
    await access(configPath(), constants.F_OK);
    return true;
  } catch {
    return false;
  }
}

const KEY_PREFIXES = ['lt_live_', 'lt_test_'];

export function looksLikeKey(value) {
  return typeof value === 'string' && KEY_PREFIXES.some((p) => value.startsWith(p));
}

/**
 * Loopback names a plaintext base URL is allowed to use.
 *
 * `new URL('http://[::1]:3000').hostname` keeps the brackets, so both spellings are here.
 */
const LOOPBACK_HOSTS = new Set(['localhost', '::1', '[::1]', '0.0.0.0', '[::]']);

const isLoopbackHost = (hostname) =>
  LOOPBACK_HOSTS.has(hostname) ||
  hostname.endsWith('.localhost') ||
  /^127(\.\d{1,3}){3}$/.test(hostname);

/**
 * Why this base URL must not be given a key, or null when it may have one.
 *
 * The base comes from `--base`, `LOOPTAKE_API_BASE` or the config file, and the key is sent with
 * every request, so it is checked before the key is attached. Allowed: any `https`, or plaintext
 * to loopback. `LOOPTAKE_ALLOW_INSECURE_HTTP=1` allows a plaintext gateway.
 */
export function baseUrlProblem(raw, { allowInsecure = false } = {}) {
  let url;
  try {
    url = new URL(raw);
  } catch {
    return `${raw} is not a URL`;
  }
  if (url.protocol === 'https:') return null;
  if (url.protocol !== 'http:') return `${raw} is ${url.protocol.replace(':', '')}, and only http and https carry an API key`;
  if (isLoopbackHost(url.hostname)) return null;
  if (allowInsecure) return null;
  return `${raw} is plaintext http to ${url.hostname}, which would put the API key on the wire in clear text`;
}

/**
 * Where the key and the base URL come from, in precedence order: flag, then environment (so CI
 * needs no login), then the config file.
 */
export async function resolveAuth({ key, base } = {}) {
  const config = await readConfig();

  const apiKey = key ?? process.env.LOOPTAKE_API_KEY ?? config.apiKey ?? null;
  const keySource = key ? '--key' : process.env.LOOPTAKE_API_KEY ? 'LOOPTAKE_API_KEY' : config.apiKey ? configPath() : null;

  const apiBase = trimSlashes(base ?? process.env.LOOPTAKE_API_BASE ?? config.apiBase ?? API_BASE);
  const baseSource = base ? '--base' : process.env.LOOPTAKE_API_BASE ? 'LOOPTAKE_API_BASE' : config.apiBase ? configPath() : 'default';

  const allowInsecure = !['', '0', 'false', undefined].includes(process.env.LOOPTAKE_ALLOW_INSECURE_HTTP);
  const problem = baseUrlProblem(apiBase, { allowInsecure });
  if (problem) {
    throw new CliError(`refusing to send the API key to ${baseSource}: ${problem}`, {
      type: 'invalid_input',
      exitCode: EXIT.USAGE,
      hint:
        baseSource === 'default'
          ? 'This is a bug in the built-in default.'
          : `Point ${baseSource} at an https URL. Set LOOPTAKE_ALLOW_INSECURE_HTTP=1 only if you meant plaintext.`,
    });
  }

  return { apiKey, keySource, apiBase, baseSource, config };
}

export function requireKey(auth) {
  if (auth.apiKey) return auth.apiKey;
  throw authError('no API key. Run `looptake check` to see how to get one', 'Or run `looptake login`, or set LOOPTAKE_API_KEY.');
}

/** `url` without the slashes at its end. A loop, because `/\/+$/` is slow on a long run of slashes. */
export function trimSlashes(url) {
  let end = url.length;
  while (end > 0 && url[end - 1] === '/') end -= 1;
  return url.slice(0, end);
}

/** `lt_live_1a2b…` — enough to tell two keys apart, not enough to use one. */
export function redactKey(value) {
  if (typeof value !== 'string' || value.length < 12) return '****';
  const prefix = KEY_PREFIXES.find((p) => value.startsWith(p)) ?? value.slice(0, 3);
  return `${prefix}${value.slice(prefix.length, prefix.length + 4)}…${value.slice(-4)}`;
}

export const isTestKey = (value) => typeof value === 'string' && value.startsWith('lt_test_');
