/**
 * Argument parsing. Options are generated from the API registry with a type, an optional value
 * set, a range and a required flag, all validated here so a bad value costs no request.
 */
import { readFile } from 'node:fs/promises';
import { usageError } from './exit.mjs';

/** `workspaceId` on the wire is `--workspace-id` on the command line. */
export const toFlag = (name) => name.replace(/([a-z0-9])([A-Z])/g, '$1-$2').toLowerCase();

const BOOLEAN_TRUE = new Set(['true', 'yes', 'y', '1', 'on']);
const BOOLEAN_FALSE = new Set(['false', 'no', 'n', '0', 'off']);

/**
 * Read a boolean flag from raw argv before parsing, so `run.mjs` knows whether errors go to stdout
 * as JSON. Accepts every spelling `coerceValues` does (`--json`, `--json=true`, ...); an
 * unrecognised value counts as set, since the parser will reject it on that stream.
 *
 * @returns {boolean | undefined} undefined when the flag does not appear at all
 */
export function scanBooleanFlag(argv, flag, { short } = {}) {
  let value;
  for (const token of argv) {
    // Everything after `--` belongs to whatever the command launches. `looptake mcp -- --json`
    // configures the MCP server, not this CLI's stdout.
    if (token === '--') break;
    if (token === `--${flag}` || (short && token === `-${short}`)) value = true;
    else if (token === `--no-${flag}`) value = false;
    else if (token.startsWith(`--${flag}=`)) {
      const raw = token.slice(flag.length + 3).toLowerCase();
      value = BOOLEAN_FALSE.has(raw) ? false : true;
    }
  }
  return value;
}

/**
 * @typedef {object} Option
 * @property {string} flag        Long name without dashes, kebab-case.
 * @property {string} name        The wire name: query parameter, body field, or a local concern.
 * @property {'query'|'body'|'path'|'local'} in
 * @property {'string'|'integer'|'number'|'boolean'|'array'|'object'} type
 * @property {string} description
 * @property {boolean} [required]
 * @property {readonly string[]} [values]
 * @property {string} [items]
 * @property {string|number|boolean} [default]
 * @property {number} [min]
 * @property {number} [max]
 * @property {readonly string[]} [aliases]
 * @property {string} [short]
 */

/**
 * Parse tokens against a set of options. Returns raw strings; `coerceValues` types them, so
 * `--help` stays fast and file reads stay out of the parser.
 */
export function parseTokens(tokens, options) {
  const byFlag = new Map();
  for (const option of options) {
    byFlag.set(option.flag, option);
    for (const alias of option.aliases ?? []) byFlag.set(alias, option);
    if (option.short) byFlag.set(option.short, option);
  }

  /** @type {Map<string, string[]>} */
  const raw = new Map();
  const positionals = [];
  let passthrough = false;

  const push = (option, value) => {
    const list = raw.get(option.flag) ?? [];
    list.push(value);
    raw.set(option.flag, list);
  };

  for (let i = 0; i < tokens.length; i += 1) {
    const token = tokens[i];

    if (passthrough) {
      positionals.push(token);
      continue;
    }
    if (token === '--') {
      passthrough = true;
      continue;
    }

    if (token.startsWith('--')) {
      const body = token.slice(2);
      const eq = body.indexOf('=');
      const key = eq === -1 ? body : body.slice(0, eq);
      const inlineValue = eq === -1 ? null : body.slice(eq + 1);

      // `--no-wait` turns off a boolean without needing a value.
      if (!byFlag.has(key) && key.startsWith('no-') && byFlag.get(key.slice(3))?.type === 'boolean') {
        push(byFlag.get(key.slice(3)), 'false');
        continue;
      }

      const option = byFlag.get(key);
      if (!option) throw unknownFlag(key, options);

      if (option.type === 'boolean') {
        push(option, inlineValue ?? 'true');
        continue;
      }
      if (inlineValue !== null) {
        push(option, inlineValue);
        continue;
      }
      const next = tokens[i + 1];
      if (next === undefined || (next.startsWith('-') && next !== '-' && !isNegativeNumber(next))) {
        throw usageError(`--${key} needs a value`, describeOption(option));
      }
      push(option, next);
      i += 1;
      continue;
    }

    if (token.startsWith('-') && token.length > 1 && token !== '-') {
      const key = token.slice(1);
      const option = byFlag.get(key);
      if (!option) throw unknownFlag(key, options);
      if (option.type === 'boolean') {
        push(option, 'true');
        continue;
      }
      const next = tokens[i + 1];
      if (next === undefined) throw usageError(`-${key} needs a value`, describeOption(option));
      push(option, next);
      i += 1;
      continue;
    }

    positionals.push(token);
  }

  return { raw, positionals };
}

const isNegativeNumber = (token) => /^-\d/.test(token);

function unknownFlag(key, options) {
  const guess = nearest(key, options);
  return usageError(`unknown option --${key}`, guess ? `Did you mean --${guess}? Run the command with --help for the full list.` : 'Run the command with --help for the list of options.');
}

/** Cheap and good enough: a shared prefix or an inclusion, not an edit distance. */
function nearest(key, options) {
  const flags = options.flatMap((o) => [o.flag, ...(o.aliases ?? [])]);
  return (
    flags.find((f) => f === key.replace(/-/g, '')) ??
    flags.find((f) => f.startsWith(key) || key.startsWith(f)) ??
    flags.find((f) => f.includes(key) || key.includes(f)) ??
    null
  );
}

/**
 * Turn raw strings into typed values, applying defaults, enums, ranges and required checks. Async
 * because object options accept `@file.json` and `@-` (stdin).
 */
export async function coerceValues(raw, options, { stdin } = {}) {
  const values = {};
  const provided = new Set();

  /*
    Results are keyed by `name` (what the code reads), not `flag` (what is typed): the two differ
    for options like `print-entry`/`printEntry` and `vicevox`/`account:vicevox`. Error messages quote
    the flag.
  */
  const keyOf = (option) => option.name ?? option.flag;

  for (const option of options) {
    const list = raw.get(option.flag);
    if (list === undefined) continue;
    provided.add(keyOf(option));
    values[keyOf(option)] = await coerceOne(option, list, stdin);
  }

  for (const option of options) {
    const key = keyOf(option);
    if (values[key] === undefined && option.default !== undefined) values[key] = option.default;
    if (option.required && values[key] === undefined) {
      throw usageError(`--${option.flag} is required`, describeOption(option));
    }
  }

  return { values, provided };
}

async function coerceOne(option, list, stdin) {
  if (option.type === 'array') {
    // Repetition and commas both work. Repetition is the escape hatch for a value with a comma.
    // `split: false` options take only repetition, for free text.
    const split = option.split === false ? (entry) => [entry] : (entry) => (entry.includes(',') ? entry.split(',') : [entry]);
    const items = list.flatMap(split).map((s) => s.trim()).filter((s) => s !== '');
    for (const item of items) checkEnum(option, item);
    return items;
  }

  const last = list[list.length - 1];

  switch (option.type) {
    case 'boolean': {
      const lowered = String(last).toLowerCase();
      if (BOOLEAN_TRUE.has(lowered)) return true;
      if (BOOLEAN_FALSE.has(lowered)) return false;
      throw usageError(`--${option.flag} expects true or false, got ${last}`);
    }
    case 'integer': {
      if (!/^-?\d+$/.test(last)) throw usageError(`--${option.flag} expects a whole number, got ${last}`);
      return checkRange(option, Number(last));
    }
    case 'number': {
      const parsed = Number(last);
      if (Number.isNaN(parsed)) throw usageError(`--${option.flag} expects a number, got ${last}`);
      return checkRange(option, parsed);
    }
    case 'object': {
      return parseJsonValue(option, await resolveIndirect(option, last, stdin));
    }
    default: {
      const value = await resolveIndirect(option, last, stdin);
      checkEnum(option, value);
      return value;
    }
  }
}

/** `@path` reads a file, `@-` reads stdin. A bare `@` is a literal, since handles start with it. */
async function resolveIndirect(option, value, stdin) {
  if (typeof value !== 'string' || !value.startsWith('@') || value === '@') return value;
  const target = value.slice(1);
  if (target === '-') {
    if (!stdin) throw usageError(`--${option.flag}=@- needs data on stdin`);
    return stdin();
  }
  try {
    return await readFile(target, 'utf8');
  } catch (err) {
    throw usageError(`--${option.flag}: cannot read ${target}: ${err.message}`);
  }
}

function parseJsonValue(option, text) {
  try {
    return JSON.parse(text);
  } catch (err) {
    throw usageError(`--${option.flag} expects JSON: ${err.message}`, 'Pass inline JSON, @file.json, or @- to read stdin.');
  }
}

function checkEnum(option, value) {
  if (!option.values?.length) return value;
  if (!option.values.includes(value)) {
    throw usageError(`--${option.flag}: ${value} is not one of ${option.values.join(', ')}`);
  }
  return value;
}

function checkRange(option, value) {
  if (option.min !== undefined && value < option.min) throw usageError(`--${option.flag} must be at least ${option.min}`);
  if (option.max !== undefined && value > option.max) throw usageError(`--${option.flag} must be at most ${option.max}`);
  return value;
}

export function describeOption(option) {
  const parts = [option.description];
  if (option.values?.length) parts.push(`One of: ${option.values.join(', ')}.`);
  if (option.default !== undefined) parts.push(`Default: ${option.default}.`);
  return parts.filter(Boolean).join(' ');
}

/** Read all of stdin. Used by `@-` and by `looptake login` when a key is piped in. */
export async function readStdin() {
  if (process.stdin.isTTY) return '';
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  return Buffer.concat(chunks).toString('utf8');
}
