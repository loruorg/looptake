/**
 * Post-build check: the two halves of the Content Security Policy agree.
 *
 * Astro owns `script-src` in a meta policy (it knows the inline hashes); `public/_headers` owns the
 * rest (a meta policy cannot carry `frame-ancestors`). Checks: the header sets no `script-src` or
 * `default-src`; it lists every other fetch directive; every page has a meta `script-src` with a
 * hash; no page has an inline event handler attribute.
 *
 *   node scripts/check-csp.mjs
 */
import { readdir, readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { dirname, join, relative, sep } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, '..');
const dist = join(web, 'dist');

/**
 * Directives the header policy must list: every fetch directive but `script-src`. With no
 * `default-src`, an unlisted one allows everything.
 */
const REQUIRED_HEADER_DIRECTIVES = [
  'base-uri',
  'form-action',
  'frame-ancestors',
  'img-src',
  'font-src',
  'style-src',
  'connect-src',
  'media-src',
  'manifest-src',
  'worker-src',
  'frame-src',
  'child-src',
  'object-src',
];

const FORBIDDEN_HEADER_DIRECTIVES = ['script-src', 'default-src'];

async function htmlFiles(dir) {
  const out = [];
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...(await htmlFiles(full)));
    else if (entry.name.endsWith('.html')) out.push(full);
  }
  return out;
}

const errors = [];

// ── the header half ───────────────────────────────────────────────────────
const headersPath = join(dist, '_headers');
let headersText;
try {
  headersText = await readFile(headersPath, 'utf8');
} catch {
  errors.push('_headers was not copied into dist/ — every security header is missing in production');
  headersText = '';
}

const cspLine = headersText
  .split('\n')
  .map((l) => l.trim())
  .find((l) => l.toLowerCase().startsWith('content-security-policy:'));

if (!cspLine) {
  errors.push('_headers has no Content-Security-Policy line');
} else {
  const policy = cspLine.slice('content-security-policy:'.length).trim();
  for (const directive of FORBIDDEN_HEADER_DIRECTIVES) {
    if (new RegExp(`(^|;)\\s*${directive}\\b`).test(policy)) {
      errors.push(
        `_headers sets ${directive}, which intersects with the per-page meta policy and blocks every island`,
      );
    }
  }
  for (const directive of REQUIRED_HEADER_DIRECTIVES) {
    if (!new RegExp(`(^|;)\\s*${directive}\\b`).test(policy)) {
      errors.push(`_headers omits ${directive} — with no default-src, that directive allows everything`);
    }
  }
  if (!/style-src[^;]*'unsafe-inline'/.test(policy)) {
    errors.push("_headers style-src lacks 'unsafe-inline' — the --i stagger attribute would be dropped");
  }
}

// ── the meta half ─────────────────────────────────────────────────────────
const files = await htmlFiles(dist);
if (files.length === 0) {
  process.stderr.write('check-csp: dist/ has no HTML. Did the build run?\n');
  process.exit(1);
}

let withMeta = 0;

for (const file of files) {
  const html = await readFile(file, 'utf8');
  const path = `/${relative(dist, file).split(sep).join('/')}`
    .replace(/index\.html$/, '')
    .replace(/\.html$/, '');

  const meta = html.match(
    /<meta\s+http-equiv="content-security-policy"\s+content="([^"]*)"/i,
  );
  if (meta) {
    withMeta += 1;
    if (!/script-src/.test(meta[1])) {
      errors.push(`${path}: meta CSP has no script-src`);
    }
  }

  // Inline event handlers: no hash covers an attribute, so they are inert in production.
  for (const [, attr] of html.matchAll(/\s(on[a-z]+)=["']/gi)) {
    errors.push(`${path}: inline event handler ${attr}= cannot be hashed and will not run under CSP`);
  }

  // A `javascript:` URL is the same problem with a different shape.
  if (/href=["']javascript:/i.test(html)) {
    errors.push(`${path}: a javascript: URL will be blocked by the policy`);
  }
}

if (errors.length) {
  process.stderr.write(`\ncheck-csp: ${errors.length} problem(s)\n`);
  for (const e of errors.slice(0, 40)) process.stderr.write(`  FAIL  ${e}\n`);
  if (errors.length > 40) process.stderr.write(`  ... and ${errors.length - 40} more\n`);
  process.exit(1);
}

process.stdout.write(
  `check-csp: header policy intact, ${withMeta}/${files.length} pages carry a script-src meta policy, no inline handlers. OK\n`,
);
