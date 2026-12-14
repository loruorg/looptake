/**
 * Two audiences, two streams. With `--json`, stdout carries only the API envelope; every human
 * word goes to stderr. Without it, stdout has the formatted result and stderr the progress.
 */

const ANSI = {
  reset: '\u001b[0m',
  bold: '\u001b[1m',
  dim: '\u001b[2m',
  red: '\u001b[31m',
  green: '\u001b[32m',
  yellow: '\u001b[33m',
  cyan: '\u001b[36m',
};

/**
 * Whether to emit ANSI: an explicit `--color` beats `NO_COLOR`, which beats detection (as in the
 * Rust CLI).
 */
export function colorEnabled({ color, stream }) {
  if (color === false) return false;
  if (color === true) return true;
  if (process.env.NO_COLOR !== undefined && process.env.NO_COLOR !== '') return false;
  return Boolean(stream.isTTY);
}

export function createOutput({ json = false, quiet = false, color, stdout = process.stdout, stderr = process.stderr } = {}) {
  const useColor = colorEnabled({ color, stream: stdout });
  const paint = (code, text) => (useColor ? `${code}${text}${ANSI.reset}` : text);

  const write = (stream, text) => {
    if (text === '' || text == null) return;
    stream.write(text.endsWith('\n') ? text : `${text}\n`);
  };

  return {
    json,
    quiet,
    color: useColor,
    paint,
    bold: (t) => paint(ANSI.bold, t),
    dim: (t) => paint(ANSI.dim, t),
    green: (t) => paint(ANSI.green, t),
    red: (t) => paint(ANSI.red, t),
    yellow: (t) => paint(ANSI.yellow, t),
    cyan: (t) => paint(ANSI.cyan, t),

    /** The one thing an agent reads. Called at most once per invocation. */
    result(envelope, { human } = {}) {
      if (json) {
        write(stdout, JSON.stringify(envelope, null, 2));
        return;
      }
      write(stdout, human ?? renderEnvelope(envelope, { paint }));
    },

    /**
     * A response body that is a file, written to stdout byte for byte with no added newline. Never
     * used under `--json` (the dispatcher refuses that).
     */
    file(text) {
      stdout.write(text);
    },

    /** Plain text for stdout in human mode; suppressed entirely under --json. */
    say(text) {
      if (json) return;
      write(stdout, text);
    },

    /** Progress and context. Always stderr, so it can never contaminate a parsed stdout. */
    note(text) {
      if (quiet) return;
      write(stderr, paint(ANSI.dim, text));
    },

    warn(text) {
      write(stderr, `${paint(ANSI.yellow, 'warning')} ${text}`);
    },

    /**
     * Errors print human on stderr, and under --json the failure envelope also goes to stdout so
     * an agent can branch on `error.type` without parsing prose or scraping a second stream.
     */
    fail(error) {
      if (json) write(stdout, JSON.stringify(error.envelope ?? { success: false, error: { type: 'internal_error', message: String(error?.message ?? error) } }, null, 2));
      const label = paint(ANSI.red, 'error');
      const type = error?.type ? paint(ANSI.dim, ` (${error.type})`) : '';
      write(stderr, `${label}${type} ${error?.message ?? error}`);
      if (error?.hint) write(stderr, paint(ANSI.dim, `  ${error.hint}`));
    },
  };
}

// ─────────────────────────── human rendering ───────────────────────────

const MAX_CELL = 44;
const MAX_COLUMNS = 7;

/** Values a table can show in one cell. Anything else becomes a summary. */
function cell(value) {
  if (value === null || value === undefined) return '-';
  if (typeof value === 'string') return truncate(value, MAX_CELL);
  if (typeof value === 'number' || typeof value === 'boolean') return String(value);
  if (Array.isArray(value)) {
    if (value.every((v) => v === null || typeof v !== 'object')) return truncate(value.join(', '), MAX_CELL);
    return `${value.length} item${value.length === 1 ? '' : 's'}`;
  }
  return '{…}';
}

const truncate = (text, max) => {
  const flat = String(text).replace(/\s+/g, ' ').trim();
  return flat.length <= max ? flat : `${flat.slice(0, max - 1)}…`;
};

const displayWidth = (text) => [...text].length;

export function renderTable(rows, { paint = (_, t) => t } = {}) {
  if (rows.length === 0) return '(nothing)';

  const columns = [];
  for (const row of rows) {
    for (const key of Object.keys(row ?? {})) {
      if (!columns.includes(key)) columns.push(key);
    }
  }
  // Prefer the columns that identify a row over the ones that describe it: an id and a status
  // are what a person scans for, and a caption is what pushes them off the right of the screen.
  const ranked = [...columns].sort((a, b) => rank(a) - rank(b)).slice(0, MAX_COLUMNS);
  const ordered = columns.filter((c) => ranked.includes(c));

  const widths = ordered.map((key) => Math.max(displayWidth(key), ...rows.map((row) => displayWidth(cell(row?.[key])))));
  const line = (cells) => cells.map((text, i) => padEnd(text, widths[i])).join('  ').trimEnd();

  const head = paint(ANSI.bold, line(ordered));
  const body = rows.map((row) => line(ordered.map((key) => cell(row?.[key]))));
  const hidden = columns.length - ordered.length;
  const footer = hidden > 0 ? [paint(ANSI.dim, `+${hidden} more field${hidden === 1 ? '' : 's'} per row (use --json)`)] : [];
  return [head, ...body, ...footer].join('\n');
}

const padEnd = (text, width) => text + ' '.repeat(Math.max(0, width - displayWidth(text)));

const RANK = ['id', 'name', 'status', 'renderStatus', 'platform', 'handle', 'format', 'scheduledTime', 'createdAt', 'title', 'kind', 'url', 'type', 'score', 'views'];
const rank = (key) => {
  const at = RANK.indexOf(key);
  return at === -1 ? RANK.length + 1 : at;
};

export function renderObject(value, { indent = '', paint = (_, t) => t, depth = 0 } = {}) {
  const lines = [];
  for (const [key, raw] of Object.entries(value ?? {})) {
    if (raw === undefined) continue;
    if (Array.isArray(raw) && raw.some((v) => v && typeof v === 'object')) {
      lines.push(`${indent}${paint(ANSI.dim, key)}:`);
      lines.push(indentBlock(renderTable(raw, { paint }), `${indent}  `));
      continue;
    }
    if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
      if (depth >= 2) {
        lines.push(`${indent}${paint(ANSI.dim, key)}: ${truncate(JSON.stringify(raw), MAX_CELL * 2)}`);
        continue;
      }
      lines.push(`${indent}${paint(ANSI.dim, key)}:`);
      lines.push(renderObject(raw, { indent: `${indent}  `, paint, depth: depth + 1 }));
      continue;
    }
    lines.push(`${indent}${paint(ANSI.dim, key)}: ${cellForBlock(raw)}`);
  }
  return lines.join('\n');
}

/** A block has room a table cell does not, so long strings survive here. */
function cellForBlock(value) {
  if (value === null || value === undefined) return '-';
  if (Array.isArray(value)) return value.length === 0 ? '(none)' : value.join(', ');
  return String(value);
}

const indentBlock = (text, indent) =>
  text
    .split('\n')
    .map((line) => `${indent}${line}`)
    .join('\n');

/** The default human rendering of a success envelope. */
export function renderEnvelope(envelope, { paint = (_, t) => t } = {}) {
  const data = envelope?.data;
  const parts = [];

  if (Array.isArray(data)) {
    parts.push(renderTable(data, { paint }));
  } else if (data && typeof data === 'object') {
    parts.push(renderObject(data, { paint }));
  } else {
    parts.push(String(data ?? ''));
  }

  const page = envelope?.pagination;
  if (page) {
    parts.push(paint(ANSI.dim, `page ${page.page}/${page.pages}, ${page.total} total`));
  }
  return parts.filter((p) => p !== '').join('\n');
}
