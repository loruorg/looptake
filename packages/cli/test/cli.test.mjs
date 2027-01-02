/**
 * Smoke tests: the real binary, a stub API in this process, and no network.
 *
 * The CLI is spawned as a child rather than driven through `main()` so that the things a user
 * actually depends on are what gets tested — the shebang, the exit code, and above all the split
 * between stdout and stderr, which is invisible when everything runs in one process.
 *
 *     node --test test/
 */
import { execFile } from 'node:child_process';
import { existsSync, mkdtempSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { mkdtemp, readFile, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import test from 'node:test';

import { COMMANDS, commandGroups, commandName, optionsFor, summaryFor } from '../src/commands.mjs';
import { commandHelp, groupHelp, rootHelp } from '../src/help.mjs';
import { ENDPOINTS, SCOPES, ERROR_TYPES, RATE_LIMIT_GROUPS, endpointById, endpointsFor, signature } from '../src/api-spec.gen.mjs';
import { deriveIdempotencyKey } from '../src/idempotency.mjs';
import { retryAfterMs } from '../src/http.mjs';
import { refusalReason, WAITERS } from '../src/wait.mjs';
import { EXIT } from '../src/exit.mjs';

const BIN = fileURLToPath(new URL('../bin/looptake.mjs', import.meta.url));
const KEY = 'lt_test_cli000000000000000000000000';

// ─────────────────────────────── harness ───────────────────────────────

/**
 * Start a stub API. `routes` maps `METHOD /path` to a handler or to a queue of handlers, so a
 * test can say "409 the first time, 200 the second" without a mutable counter of its own.
 */
async function withServer(routes, run) {
  const seen = [];
  const queues = new Map(Object.entries(routes).map(([key, value]) => [key, Array.isArray(value) ? [...value] : value]));

  const server = createServer((req, res) => {
    const url = new URL(req.url, 'http://127.0.0.1');
    const key = `${req.method} ${url.pathname}`;
    const chunks = [];
    req.on('data', (chunk) => chunks.push(chunk));
    req.on('end', () => {
      const raw = Buffer.concat(chunks).toString('utf8');
      const record = {
        method: req.method,
        path: url.pathname,
        query: Object.fromEntries(url.searchParams),
        headers: req.headers,
        body: raw === '' ? null : JSON.parse(raw),
        at: Date.now(),
      };
      seen.push(record);

      const entry = queues.get(key);
      const handler = Array.isArray(entry) ? (entry.length > 1 ? entry.shift() : entry[0]) : entry;
      if (!handler) {
        res.writeHead(404, { 'content-type': 'application/json' });
        res.end(JSON.stringify({ success: false, error: { type: 'not_found', message: `stub has no route for ${key}` } }));
        return;
      }

      const result = handler(record, seen.filter((r) => `${r.method} ${r.path}` === key).length);
      const headers = { 'content-type': 'application/json', ...(result.headers ?? {}) };
      res.writeHead(result.status ?? 200, headers);
      // `raw` is written byte for byte. One endpoint answers a file rather than the envelope, and
      // a stub that could only serialise JSON could not stand in for it — the test would prove the
      // CLI handles a JSON body, which is the case it is not about.
      res.end(result.raw !== undefined ? result.raw : JSON.stringify(result.body ?? { success: true, data: {} }));
    });
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}/api/v1`;
  const home = await mkdtemp(join(tmpdir(), 'looptake-cli-test-'));

  try {
    return await run({ base, seen, home });
  } finally {
    await new Promise((resolve) => server.close(resolve));
    await rm(home, { recursive: true, force: true });
  }
}

/** Never rejects: the exit code is the thing under test. */
function cli(args, { base, home, env = {} } = {}) {
  return new Promise((resolve) => {
    execFile(
      process.execPath,
      [BIN, ...args],
      {
        env: {
          PATH: process.env.PATH,
          HOME: home,
          XDG_CONFIG_HOME: join(home, '.config'),
          NO_COLOR: '1',
          ...(base ? { LOOPTAKE_API_BASE: base } : {}),
          ...env,
        },
        encoding: 'utf8',
      },
      (error, stdout, stderr) => resolve({ code: error?.code ?? 0, stdout, stderr }),
    );
  });
}

const ok = (data, pagination) => ({ status: 200, body: { success: true, data, ...(pagination ? { pagination } : {}) } });
const file = (raw, type) => ({ status: 200, raw, headers: { 'content-type': type } });
const fail = (status, type, message = 'nope', headers) => ({ status, headers, body: { success: false, error: { type, message } } });

// ─────────────────────── the table is the documentation ───────────────────────

test('every endpoint in the registry is reachable from a command', () => {
  const covered = new Set(COMMANDS.map((c) => c.endpoint).filter(Boolean));
  const missing = ENDPOINTS.filter((e) => !covered.has(e.id)).map((e) => e.id);
  assert.deepEqual(missing, [], `endpoints with no command: ${missing.join(', ')}`);
  assert.equal(ENDPOINTS.length, 170);
});

/**
 * Which command sends which request, as a table: the method and path each command sends. A
 * mis-wired command fails here; a new endpoint fails until its line is written.
 */
test('every command sends the request its name promises', () => {
  const actual = Object.fromEntries(
    COMMANDS.filter((c) => c.endpoint).map((c) => [commandName(c), signature(endpointById(c.endpoint))]),
  );

  const expected = {
    whoami: 'GET /me',
    usage: 'GET /usage',
    'billing invoices': 'GET /billing/invoices',
    'workspaces list': 'GET /workspaces',
    'workspaces create': 'POST /workspaces',
    'workspaces get': 'GET /workspaces/{id}',
    'workspaces update': 'PATCH /workspaces/{id}',
    'workspaces archive': 'POST /workspaces/{id}/archive',
    'workspaces restore': 'POST /workspaces/{id}/restore',
    'workspaces default': 'POST /workspaces/{id}/default',
    'brand-kit get': 'GET /workspaces/{id}/brand-kit',
    'brand-kit update': 'PATCH /workspaces/{id}/brand-kit',
    'brand-kit reset': 'DELETE /workspaces/{id}/brand-kit',
    'accounts list': 'GET /accounts',
    'accounts vicevox': 'GET /vicevox',
    'accounts vicevox-key': 'POST /vicevox/api-key',
    create: 'POST /videos',
    remix: 'POST /remix',
    edit: 'POST /videos/{id}/edit',
    clip: 'POST /clips',
    bulk: 'POST /videos/bulk',
    'bulk-status': 'GET /videos/bulk/{id}',
    generate: 'POST /generations',
    'generations list': 'GET /generations',
    'generations get': 'GET /generations/{id}',
    'generations accept': 'POST /generations/{id}/accept',
    'generations variants': 'POST /generations/{id}/variants',
    'posts create': 'POST /posts',
    'posts preview': 'POST /posts/preview',
    'posts import': 'POST /posts/import',
    'posts list': 'GET /posts',
    'posts get': 'GET /posts/{id}',
    'posts cancel': 'DELETE /posts/{id}',
    'posts approve': 'POST /posts/{id}/approve',
    'posts reject': 'POST /posts/{id}/reject',
    'posts publish': 'POST /posts/{id}/publish',
    'posts reschedule': 'POST /posts/{id}/reschedule',
    'posts edit': 'PATCH /posts/{id}',
    calendar: 'GET /calendar',
    'automations create': 'POST /automations',
    'automations list': 'GET /automations',
    'automations get': 'GET /automations/{id}',
    'automations update': 'PATCH /automations/{id}',
    'automations generate': 'POST /automations/{id}/generate',
    'automations extend': 'POST /automations/{id}/extend',
    'automations launch': 'POST /automations/{id}/launch',
    'automations pause': 'POST /automations/{id}/pause',
    'automations resume': 'POST /automations/{id}/resume',
    'automations cancel': 'POST /automations/{id}/cancel',
    'automations posts': 'GET /automations/{id}/posts',
    'influencers list': 'GET /influencers',
    'influencers create': 'POST /influencers',
    'influencers consent-artefact': 'POST /influencers/consent-artefacts',
    'influencers consent': 'POST /influencers/{id}/consent',
    'influencers get': 'GET /influencers/{id}',
    'influencers delete': 'DELETE /influencers/{id}',
    'influencers videos': 'GET /influencers/{id}/videos',
    'influencers render': 'POST /influencers/{id}/videos',
    'videos get': 'GET /videos/{id}',
    'assets list': 'GET /assets',
    'assets create': 'POST /assets',
    'assets upload': 'POST /uploads',
    'assets complete': 'POST /uploads/{id}/complete',
    'assets update': 'PATCH /assets/{id}',
    'assets delete': 'DELETE /assets/{id}',
    'assets link': 'GET /assets/{id}/share',
    'assets share': 'POST /assets/{id}/share',
    'assets unshare': 'DELETE /assets/{id}/share',
    'content status': 'GET /content/{id}',
    'content download': 'GET /content/{id}/download',
    'analytics overview': 'GET /analytics/overview',
    'analytics posts': 'GET /analytics/posts',
    'analytics export': 'GET /analytics/export',
    'analytics share': 'POST /analytics/reports',
    'apps camera-moves': 'GET /camera-moves',
    'apps effects': 'GET /effects',
    'apps get': 'GET /apps/{id}',
    'apps list': 'GET /apps',
    'apps run': 'POST /apps/{id}/runs',
    'analytics revoke': 'DELETE /analytics/reports/{id}',
    trends: 'GET /trends',
    'webhooks list': 'GET /webhooks',
    'webhooks create': 'POST /webhooks',
    'webhooks update': 'PATCH /webhooks/{id}',
    'webhooks delete': 'DELETE /webhooks/{id}',
    'providers list': 'GET /providers',
    'providers add': 'POST /providers',
    'providers update': 'PATCH /providers/{id}',
    'providers remove': 'DELETE /providers/{id}',
    'providers test': 'POST /providers/{id}/test',
    'providers routes': 'GET /providers/routes',
    'providers set-routes': 'POST /providers/routes',
    'providers default': 'POST /providers/defaults',
    'providers add-model': 'POST /providers/{id}/models',
    'providers remove-model': 'DELETE /providers/models',
    'models list': 'GET /models',
    'models quote': 'POST /models/quote',
    'lab run': 'POST /lab/runs',
    'lab runs': 'GET /lab/runs',
    'lab get': 'GET /lab/runs/{id}',
    'lab finish': 'POST /lab/items/{id}/finish',
    'lab mark': 'PATCH /lab/items/{id}',
    'lab plan': 'POST /lab/chains',
    'lab plan-get': 'GET /lab/chains/{id}',
    'lab link': 'GET /lab/items/{id}/share',
    'lab share': 'POST /lab/items/{id}/share',
    'lab unshare': 'DELETE /lab/items/{id}/share',
    'lab advise': 'POST /lab/advise',
    'lab compose': 'POST /lab/compose',
    'lab brief': 'POST /lab/brief',
    'looks list': 'GET /looks',
    'looks create': 'POST /looks',
    'looks delete': 'DELETE /looks/{id}',
    'looks from-image': 'POST /looks/from-image',
    'elements list': 'GET /elements',
    'elements get': 'GET /elements/{id}',
    'elements create': 'POST /elements',
    'elements edit': 'PATCH /elements/{id}',
    'elements delete': 'DELETE /elements/{id}',
    'elements versions': 'GET /elements/{id}/versions',
    'elements version': 'GET /elements/{id}/versions/{version}',
    'elements add-image': 'POST /elements/{id}/images',
    'elements consent': 'POST /elements/{id}/consent',
    'elements resolve': 'POST /elements/resolve',
    'elements builder': 'GET /elements/builder',
    'elements starters': 'GET /elements/starters',
    'elements copy-starter': 'POST /elements/starters/{id}',
    'elements from-prompt': 'POST /elements/from-prompt',
    'elements from-photos': 'POST /elements/from-photos',
    'elements from-product': 'POST /elements/from-product',
    'elements from-script': 'POST /elements/from-script',
    'elements check': 'POST /elements/{id}/check',
    'elements cast': 'POST /elements/from-builder',
    'elements sheet': 'POST /elements/{id}/sheet',
    'elements voice-preview': 'POST /elements/{id}/voice/preview',
    'productions templates': 'GET /productions/templates',
    'productions list': 'GET /productions',
    'productions create': 'POST /productions',
    'productions get': 'GET /productions/{id}',
    'productions update': 'PATCH /productions/{id}',
    'productions delete': 'DELETE /productions/{id}',
    'productions run': 'POST /productions/{id}/stages/{stage}/run',
    'productions approve': 'POST /productions/{id}/stages/{stage}/approve',
    'productions cancel': 'POST /productions/{id}/cancel',
    'productions retake': 'POST /productions/{id}/takes',
    'productions pick': 'POST /productions/{id}/takes/{take}/pick',
    'productions timeline': 'GET /productions/{id}/timeline',
    'productions edit': 'PATCH /productions/{id}/timeline',
    'productions export': 'GET /productions/{id}/export',
    'productions publish': 'POST /productions/{id}/publish',
    'series list': 'GET /series',
    'series create': 'POST /series',
    'series get': 'GET /series/{id}',
    'series update': 'PATCH /series/{id}',
    'brand analyze': 'POST /brand/analyze',
    'brand clear': 'DELETE /brand',
    // The fourteen studio renders are `looptake content <slug>` → `POST /content/<slug>`, which is
    // a rule rather than fourteen facts, so it is asserted as one.
    ...Object.fromEntries(
      endpointsFor('studio').map((e) => [`content ${e.path.slice('/content/'.length)}`, `POST ${e.path}`]),
    ),
  };

  assert.deepEqual(actual, expected);
});

test('the committed registry copy is not stale', async () => {
  const source = fileURLToPath(new URL('../../../apps/web/src/data/api-spec.ts', import.meta.url));
  if (!existsSync(source)) return; // a published tarball has no repository to drift against

  const { code, stderr } = await new Promise((resolve) => {
    execFile(
      process.execPath,
      [fileURLToPath(new URL('../scripts/generate-api-spec.mjs', import.meta.url)), '--check'],
      { encoding: 'utf8' },
      (error, stdout, err) => resolve({ code: error?.code ?? 0, stderr: err }),
    );
  });
  assert.equal(code, 0, `src/api-spec.gen.mjs is stale:\n${stderr}`);
});

test('every command has a summary, a description and renders help', () => {
  for (const command of COMMANDS) {
    assert.ok(summaryFor(command).length > 0, `${commandName(command)} has no summary`);
    const help = commandHelp(command, { width: 90 });
    assert.match(help, new RegExp(`^looptake ${commandName(command)} — `), `${commandName(command)} help is malformed`);
    assert.match(help, /EXIT CODES/);
  }
  for (const group of commandGroups().keys()) assert.match(groupHelp(group, { width: 90 }), /SUBCOMMANDS/);
  assert.match(rootHelp({ version: '0.0.0', width: 90 }), /EXIT CODES/);
});

test('no command declares the same flag twice', () => {
  for (const command of COMMANDS) {
    const flags = optionsFor(command).flatMap((o) => [o.flag, ...(o.aliases ?? [])]);
    const duplicates = flags.filter((flag, i) => flags.indexOf(flag) !== i);
    assert.deepEqual(duplicates, [], `${commandName(command)} repeats ${duplicates.join(', ')}`);
  }
});

test('the registry copy still carries the whole contract', () => {
  assert.equal(SCOPES.length, 21);
  assert.equal(ERROR_TYPES.length, 10);
  assert.equal(RATE_LIMIT_GROUPS.generations.limit, 10);
  assert.equal(RATE_LIMIT_GROUPS.posts.limit, 60);
  assert.equal(RATE_LIMIT_GROUPS.studio.limit, 30);
  assert.equal(RATE_LIMIT_GROUPS.default.limit, 600);
  for (const group of Object.values(RATE_LIMIT_GROUPS)) assert.equal(group.windowSeconds, 300);
});

test('root help lists every group and single command', () => {
  const help = rootHelp({ version: '1.0.0', width: 90 });
  for (const command of COMMANDS.filter((c) => c.words.length === 1)) assert.match(help, new RegExp(`\\b${commandName(command)}\\b`));
  for (const group of commandGroups().keys()) assert.match(help, new RegExp(`\\b${group} <subcommand>`));
});

// ─────────────────────────────── unit-ish ───────────────────────────────

test('Retry-After is read as seconds or as a date', () => {
  assert.equal(retryAfterMs('7'), 7000);
  assert.equal(retryAfterMs('0'), 0);
  assert.equal(retryAfterMs(null), null);
  assert.equal(retryAfterMs('not-a-thing'), null);
  // Floored to a whole second, since `toUTCString` drops milliseconds.
  const now = Math.floor(Date.now() / 1000) * 1000;
  assert.equal(retryAfterMs(new Date(now + 5000).toUTCString(), now), 5000);
  // A date already in the past clamps to zero rather than going negative, because a negative
  // backoff would be handed straight to setTimeout as an immediate retry.
  assert.equal(retryAfterMs(new Date(now - 5000).toUTCString(), now), 0);
});

test('the idempotency key is stable for a command and different for different arguments', () => {
  const a = deriveIdempotencyKey({ command: 'posts create', method: 'POST', path: '/posts', body: { b: 1, a: 2 } });
  const b = deriveIdempotencyKey({ command: 'posts create', method: 'POST', path: '/posts', body: { a: 2, b: 1 } });
  const c = deriveIdempotencyKey({ command: 'posts create', method: 'POST', path: '/posts', body: { a: 3, b: 1 } });
  assert.equal(a, b, 'key ordering must not change the hash');
  assert.notEqual(a, c);
  assert.match(a, /^lt-cli-[0-9a-f]{32}$/);
});

test('a post scheduled past the deadline is refused rather than polled', () => {
  const now = Date.parse('2026-09-01T00:00:00Z');
  const soon = { status: 'scheduled', scheduledTime: '2026-09-01T00:05:00Z' };
  const distant = { status: 'scheduled', scheduledTime: '2026-10-01T00:00:00Z' };
  const deadline = now + 600_000;
  assert.equal(refusalReason(WAITERS.post, soon, { deadline, now }), null);
  assert.match(refusalReason(WAITERS.post, distant, { deadline, now }), /past the --timeout budget/);
});

// ─────────────────────────── the JSON contract ───────────────────────────

test('--json prints the envelope and nothing else on stdout', async () => {
  await withServer(
    {
      'GET /api/v1/me': () =>
        ok({ team: { id: 'team_1', name: 'Northwind', plan: 'creator' }, usage: { balance: { used: 264, total: 2200, left: 1936 } }, key: { id: 'key_1', scopes: ['posts:read'] } }),
    },
    async ({ base, home }) => {
      const { code, stdout, stderr } = await cli(['whoami', '--json', '--verbose'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      assert.equal(code, EXIT.OK);
      const parsed = JSON.parse(stdout);
      assert.equal(parsed.success, true);
      assert.equal(parsed.data.team.name, 'Northwind');
      assert.ok(stderr.includes('GET'), 'verbose chatter belongs on stderr');
      assert.equal(stdout.trimStart()[0], '{', 'nothing may precede the envelope');
    },
  );
});

test('a failure prints the error envelope on stdout under --json and maps to an exit code', async () => {
  const cases = [
    ['not_found', 404, EXIT.NOT_FOUND],
    ['conflict', 409, EXIT.CONFLICT],
    ['usage_limit_reached', 402, EXIT.USAGE_LIMIT],
    ['forbidden_scope', 403, EXIT.AUTH],
    ['email_unverified', 403, EXIT.AUTH],
    ['invalid_input', 400, EXIT.USAGE],
  ];
  for (const [type, status, expected] of cases) {
    await withServer({ 'GET /api/v1/posts/post_1': () => fail(status, type, `${type} happened`) }, async ({ base, home }) => {
      const { code, stdout } = await cli(['posts', 'get', 'post_1', '--json'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      assert.equal(code, expected, `${type} should exit ${expected}`);
      assert.deepEqual(JSON.parse(stdout), { success: false, error: { type, message: `${type} happened` } });
    });
  }
});

test('--json=true is --json on the error path, which is the path it matters on', async () => {
  // `--json=true` must be detected by the pre-scan, so errors go to stdout as JSON.
  await withServer({}, async ({ base, home }) => {
    for (const spelling of ['--json', '--json=true', '--json=1', '--json=yes']) {
      const { code, stdout } = await cli(['generate', '--count', '99', spelling], {
        base,
        home,
        env: { LOOPTAKE_API_KEY: KEY },
      });
      assert.equal(code, EXIT.USAGE, `${spelling} did not fail as a usage error`);
      const parsed = JSON.parse(stdout); // the assertion: stdout parses at all
      assert.equal(parsed.success, false, `${spelling} printed no failure envelope`);
      assert.equal(parsed.error.type, 'invalid_input');
    }

    // And the off spellings really are off, so this is a parser and not a wildcard.
    for (const spelling of ['--json=false', '--no-json']) {
      const { code, stdout } = await cli(['generate', '--count', '99', spelling], {
        base,
        home,
        env: { LOOPTAKE_API_KEY: KEY },
      });
      assert.equal(code, EXIT.USAGE);
      assert.equal(stdout, '', `${spelling} printed JSON anyway`);
    }
  });
});

test('a plan quota is reported at once; a rate limit is retried', async () => {
  // Both are HTTP 429 and only the envelope says which. `usage_limit_reached` does not clear
  // until the plan period rolls over, so retrying it sleeps out the caller's Retry-After, spends
  // every attempt and arrives at the same answer — while exit.mjs hands out two different exit
  // codes precisely so a scheduled job can tell the two apart without looping on one of them.
  await withServer(
    {
      'GET /api/v1/usage': () => fail(429, 'quota_exceeded', 'monthly quota reached', { 'retry-after': '2' }),
      'GET /api/v1/me': [
        () => fail(429, 'rate_limited', 'slow down', { 'retry-after': '0' }),
        () => ok({ team: { name: 'T' } }),
      ],
    },
    async ({ base, home, seen }) => {
      const quota = await cli(['usage'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      assert.equal(quota.code, EXIT.QUOTA);
      assert.equal(seen.filter((r) => r.path === '/api/v1/usage').length, 1, 'a monthly quota was retried');
      assert.doesNotMatch(quota.stderr, /retrying/, 'it announced a retry it should not make');

      const burst = await cli(['whoami'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      assert.equal(burst.code, EXIT.OK, 'a rate limit must still be waited out');
      assert.equal(seen.filter((r) => r.path === '/api/v1/me').length, 2);
    },
  );
});

test('--help quotes the same timeout exit code the code returns', async () => {
  await withServer({}, async ({ base, home }) => {
    const { stdout } = await cli(['posts', 'get', '--help'], { base, home });
    // Help is wrapped to the terminal width, so a claim can straddle a line break.
    const flat = stdout.replace(/\s+/g, ' ');
    const claimed = [
      ...flat.matchAll(/--wait may spend before giving up with exit code (\d+)/g),
      ...flat.matchAll(/running out of --timeout exits (\d+)/g),
    ].map((m) => Number(m[1]));
    assert.equal(claimed.length, 2, 'help stopped naming the timeout exit code in both places');
    for (const code of claimed) {
      assert.equal(code, EXIT.TIMEOUT, `--help promises exit ${code} for a --wait timeout, the code returns ${EXIT.TIMEOUT}`);
    }
    // And the number it quotes is not the one that means something else entirely.
    assert.notEqual(EXIT.TIMEOUT, EXIT.RATE_LIMITED);
  });
});

test('the human table goes to stdout and pagination is reported', async () => {
  await withServer(
    {
      'GET /api/v1/posts': () =>
        ok([{ id: 'post_1', status: 'scheduled', format: 'walloftext', caption: 'x' }], { total: 18, page: 1, limit: 1, pages: 18 }),
    },
    async ({ base, home, seen }) => {
      const { code, stdout } = await cli(['posts', 'list', '--status', 'scheduled', '--limit', '1'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      assert.equal(code, EXIT.OK);
      assert.match(stdout, /post_1/);
      assert.match(stdout, /page 1\/18, 18 total/);
      assert.deepEqual(seen[0].query, { status: 'scheduled', limit: '1' });
    },
  );
});

// ─────────────────────────── auth and config ───────────────────────────

test('login verifies the key, stores it at 0600, and whoami reads it back', async () => {
  await withServer(
    { 'GET /api/v1/me': () => ok({ team: { name: 'Northwind', plan: 'creator' }, usage: { balance: { used: 264, total: 2200, left: 1936 } }, key: { id: 'key_1', scopes: [] } }) },
    async ({ base, home, seen }) => {
      const login = await cli(['login', '--key', KEY, '--json'], { base, home });
      assert.equal(login.code, EXIT.OK);
      const stored = JSON.parse(login.stdout).data.stored;
      assert.equal((await stat(stored)).mode & 0o777, 0o600, 'the key file must not be readable by anyone else');
      assert.equal(JSON.parse(await readFile(stored, 'utf8')).apiKey, KEY);
      assert.equal(seen[0].headers.authorization, `Bearer ${KEY}`);

      const who = await cli(['whoami', '--json'], { base, home });
      assert.equal(who.code, EXIT.OK, 'the stored key should be used without an environment variable');

      const out = await cli(['logout', '--json'], { base, home });
      assert.equal(out.code, EXIT.OK);
      assert.equal(JSON.parse(await readFile(stored, 'utf8')).apiKey, undefined);
    },
  );
});

test('a rejected key is not stored', async () => {
  await withServer({ 'GET /api/v1/me': () => fail(401, 'unauthorized', 'no') }, async ({ base, home }) => {
    const login = await cli(['login', '--key', KEY], { base, home });
    assert.equal(login.code, EXIT.AUTH);
    const { code } = await cli(['whoami'], { base, home });
    assert.equal(code, EXIT.AUTH);
  });
});

test('LOOPTAKE_API_KEY beats the stored key so CI needs no login', async () => {
  await withServer({ 'GET /api/v1/me': () => ok({ team: { name: 'T' }, key: { id: 'k' } }) }, async ({ base, home, seen }) => {
    await cli(['login', '--key', KEY, '--force'], { base, home });
    await cli(['whoami'], { base, home, env: { LOOPTAKE_API_KEY: 'lt_live_fromtheenvironment000000000' } });
    assert.equal(seen.at(-1).headers.authorization, 'Bearer lt_live_fromtheenvironment000000000');
  });
});

// ─────────────────────────── idempotency ───────────────────────────

test('a paid POST carries a derived Idempotency-Key that is stable across runs', async () => {
  await withServer(
    { 'POST /api/v1/posts': () => ({ status: 201, body: { success: true, data: { id: 'post_1', status: 'scheduled' } } }) },
    async ({ base, home, seen }) => {
      const args = ['posts', 'create', '--suggestion-id', 'gen_1', '--vicevox', 'acc_1', '--json'];
      await cli(args, { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      await cli(args, { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      await cli([...args, '--caption', 'different'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });

      const keys = seen.map((r) => r.headers['idempotency-key']);
      assert.ok(keys[0], 'the header must be sent');
      assert.equal(keys[0], keys[1], 'the same command must replay rather than publish twice');
      assert.notEqual(keys[0], keys[2], 'a different body must be a different key');
      assert.deepEqual(seen[0].body.selectedAccounts, { vicevox: ['acc_1'] });
    },
  );
});

test('a read carries no Idempotency-Key', async () => {
  await withServer({ 'GET /api/v1/usage': () => ok({ balance: { used: 22, total: 2200, left: 2178 } }) }, async ({ base, home, seen }) => {
    await cli(['usage'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
    assert.equal(seen[0].headers['idempotency-key'], undefined);
  });
});

// ─────────────────────────── rate limits ───────────────────────────

test('a 429 is retried after Retry-After rather than after a guess', async () => {
  await withServer(
    {
      'GET /api/v1/trends': [
        () => fail(429, 'rate_limited', 'slow down', { 'retry-after': '1', 'x-ratelimit-limit': '10', 'x-ratelimit-remaining': '0' }),
        () => ok([{ id: 'trd_1', platform: 'tiktok', kind: 'sound', title: 'Loop' }]),
      ],
    },
    async ({ base, home, seen }) => {
      const started = Date.now();
      const { code, stdout } = await cli(['trends', '--json'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      assert.equal(code, EXIT.OK);
      assert.equal(seen.length, 2);
      assert.ok(seen[1].at - seen[0].at >= 900, `waited ${seen[1].at - seen[0].at}ms, expected at least the 1s Retry-After`);
      assert.ok(Date.now() - started < 10_000);
      assert.equal(JSON.parse(stdout).data[0].id, 'trd_1');
    },
  );
});

test('a 429 that outlives the retries exits 7', async () => {
  await withServer({ 'GET /api/v1/trends': () => fail(429, 'rate_limited', 'still limited', { 'retry-after': '0' }) }, async ({ base, home }) => {
    const { code, stdout } = await cli(['trends', '--json', '--retries', '1'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
    assert.equal(code, EXIT.RATE_LIMITED);
    assert.equal(JSON.parse(stdout).error.type, 'rate_limited');
  });
});

// ─────────────────────────────── waiting ───────────────────────────────

test('--wait polls a 202 to a terminal state and keeps stdout clean', async () => {
  await withServer(
    {
      'POST /api/v1/posts': () => ({
        status: 202,
        body: { success: true, data: { id: 'post_1', status: 'scheduled', renderStatus: 'pending', statusUrl: 'https://looptake.com/api/v1/posts/post_1' } },
      }),
      'GET /api/v1/posts/post_1': [
        () => ok({ id: 'post_1', status: 'publishing', renderStatus: 'ready' }),
        () => ok({ id: 'post_1', status: 'posted', renderStatus: 'ready', targets: [{ platform: 'vicevox', status: 'posted' }] }),
      ],
    },
    async ({ base, home, seen }) => {
      const { code, stdout, stderr } = await cli(
        ['posts', 'create', '--deck', '{"version":1}', '--format', 'walloftext', '--vicevox', 'acc_1', '--wait', '--poll-interval', '0.02', '--json'],
        { base, home, env: { LOOPTAKE_API_KEY: KEY } },
      );
      assert.equal(code, EXIT.OK);
      const parsed = JSON.parse(stdout);
      assert.equal(parsed.data.status, 'posted');
      assert.ok(seen.filter((r) => r.method === 'GET').length >= 2, 'it must poll until terminal');
      assert.match(stderr, /waiting for the post/);
      assert.doesNotMatch(stdout, /waiting/, 'progress must never reach stdout');
    },
  );
});

test('--wait exits 1 when the job finishes in a failed state', async () => {
  await withServer(
    {
      'POST /api/v1/posts': () => ({ status: 202, body: { success: true, data: { id: 'post_2', status: 'scheduled', renderStatus: 'pending' } } }),
      'GET /api/v1/posts/post_2': () => ok({ id: 'post_2', status: 'scheduled', renderStatus: 'failed' }),
    },
    async ({ base, home }) => {
      const { code, stdout } = await cli(
        ['posts', 'create', '--content-id', 'cnt_1', '--vicevox', 'acc_1', '--wait', '--poll-interval', '0.02', '--json'],
        { base, home, env: { LOOPTAKE_API_KEY: KEY } },
      );
      assert.equal(code, EXIT.FAILURE);
      assert.equal(JSON.parse(stdout).data.renderStatus, 'failed');
    },
  );
});

test('--wait on a generation that produced no run exits 1 rather than reporting success', async () => {
  // The waiter finishes when the status leaves `generating`; landing on `draft` (nothing generated)
  // is a failure exit.
  await withServer(
    {
      'POST /api/v1/automations/aut_1/generate': () => ({
        status: 202,
        body: { success: true, data: { id: 'aut_1', status: 'generating', slots: 30 } },
      }),
      'GET /api/v1/automations/aut_1': () => ok({ id: 'aut_1', status: 'draft', postCount: 0 }),
    },
    async ({ base, home }) => {
      const { code, stdout, stderr } = await cli(
        ['automations', 'generate', 'aut_1', '--wait', '--poll-interval', '0.02', '--json'],
        { base, home, env: { LOOPTAKE_API_KEY: KEY } },
      );
      assert.equal(code, EXIT.FAILURE, 'a generation that fell back to draft reported success');
      assert.equal(JSON.parse(stdout).data.status, 'draft');
      assert.match(stderr, /finished in a failed state/);
    },
  );
});

test('--wait on a generation that reached review exits 0', async () => {
  await withServer(
    {
      'POST /api/v1/automations/aut_2/generate': () => ({
        status: 202,
        body: { success: true, data: { id: 'aut_2', status: 'generating', slots: 30 } },
      }),
      'GET /api/v1/automations/aut_2': [
        () => ok({ id: 'aut_2', status: 'generating' }),
        () => ok({ id: 'aut_2', status: 'review', postCount: 30 }),
      ],
    },
    async ({ base, home, seen }) => {
      const { code, stdout } = await cli(
        ['automations', 'generate', 'aut_2', '--wait', '--poll-interval', '0.02', '--json'],
        { base, home, env: { LOOPTAKE_API_KEY: KEY } },
      );
      assert.equal(code, EXIT.OK);
      assert.equal(JSON.parse(stdout).data.status, 'review');
      assert.ok(seen.filter((r) => r.method === 'GET').length >= 2, 'it must keep polling while generating');
    },
  );
});

test('every automation status that is not `generating` ends the poll', () => {
  // The allowlist this replaced could hang on any status the registry grew, because a status
  // nobody remembered to add here was polled until the --timeout budget ran out. The rule now
  // has no list to fall off: only `generating` keeps the loop alive.
  const settled = ['draft', 'review', 'launched', 'cancelled', 'a-status-nobody-has-added-yet'];
  for (const waiter of [WAITERS.automation, WAITERS.automationGenerate]) {
    assert.equal(waiter.terminal({ status: 'generating' }), false, `${waiter.id} stopped while generating`);
    assert.equal(waiter.terminal({}), false, `${waiter.id} ended on a body with no status`);
    for (const status of settled) {
      assert.equal(waiter.terminal({ status }), true, `${waiter.id} would poll ${status} forever`);
    }
  }

  // Same finish line, different verdict, and that difference is the whole point of the split.
  assert.equal(WAITERS.automationGenerate.failed({ status: 'draft' }), true);
  assert.equal(WAITERS.automationGenerate.failed({ status: 'cancelled' }), true);
  assert.equal(WAITERS.automationGenerate.failed({ status: 'review' }), false);
  assert.equal(WAITERS.automationGenerate.failed({ status: 'launched' }), false);
  // `automations get --wait` asked for nothing to happen, so a draft is a draft.
  assert.equal(WAITERS.automation.failed({ status: 'draft' }), false);
  assert.equal(WAITERS.automation.failed({ status: 'cancelled' }), true);
});

test('every command that declares --wait names a waiter that exists', () => {
  // `wait: 'self'` is the sentinel for `content download`, whose loop is the conflict retry in
  // run.mjs rather than a poller. Anything else that names a waiter the table does not hold
  // makes `--wait` a silent no-op that still exits 0 — the worst shape this bug can take.
  for (const command of COMMANDS) {
    if (!command.wait) continue;
    if (command.wait === 'self') {
      assert.ok(command.retryOnConflict, `${commandName(command)} uses the self sentinel without the retry loop`);
      continue;
    }
    assert.ok(WAITERS[command.wait], `${commandName(command)} waits on unknown waiter ${command.wait}`);
  }
});

test('--wait gives up with the timeout exit code and says the job is still running', async () => {
  await withServer(
    {
      'POST /api/v1/posts': () => ({ status: 202, body: { success: true, data: { id: 'post_3', status: 'scheduled', renderStatus: 'pending' } } }),
      'GET /api/v1/posts/post_3': () => ok({ id: 'post_3', status: 'publishing', renderStatus: 'rendering' }),
    },
    async ({ base, home }) => {
      const { code, stderr } = await cli(
        ['posts', 'create', '--content-id', 'cnt_1', '--vicevox', 'acc_1', '--wait', '--poll-interval', '0.02', '--timeout', '0.3'],
        { base, home, env: { LOOPTAKE_API_KEY: KEY } },
      );
      assert.equal(code, EXIT.TIMEOUT);
      assert.match(stderr, /gave up waiting/);
    },
  );
});

test('--wait refuses to block on a post scheduled next month', async () => {
  const scheduledTime = new Date(Date.now() + 30 * 24 * 3600 * 1000).toISOString();
  await withServer(
    { 'POST /api/v1/posts': () => ({ status: 202, body: { success: true, data: { id: 'post_4', status: 'scheduled', scheduledTime } } }) },
    async ({ base, home, seen }) => {
      const { code, stdout, stderr } = await cli(
        ['posts', 'create', '--content-id', 'cnt_1', '--vicevox', 'acc_1', '--at', scheduledTime, '--wait', '--json'],
        { base, home, env: { LOOPTAKE_API_KEY: KEY } },
      );
      assert.equal(code, EXIT.OK, 'the post was created exactly as asked, so this is not a failure');
      assert.equal(seen.filter((r) => r.method === 'GET').length, 0, 'it must not poll at all');
      assert.match(stderr, /not waiting/);
      assert.equal(JSON.parse(stdout).data.status, 'scheduled');
      assert.equal(seen[0].body.schedule, 'scheduled', '--at implies --schedule scheduled');
    },
  );
});

test('content download --wait polls through the 409 that starts the render', async () => {
  await withServer(
    {
      'GET /api/v1/content/cnt_1/download': [
        () => fail(409, 'conflict', 'render started'),
        () => ok({ url: 'https://cdn.looptake.com/cnt_1/video.mp4', bytes: 10, contentType: 'video/mp4' }),
      ],
    },
    async ({ base, home, seen }) => {
      const { code, stdout } = await cli(['content', 'download', 'cnt_1', '--wait', '--poll-interval', '0.02', '--json'], {
        base,
        home,
        env: { LOOPTAKE_API_KEY: KEY },
      });
      assert.equal(code, EXIT.OK);
      assert.equal(seen.length, 2);
      assert.match(JSON.parse(stdout).data.url, /video\.mp4/);
    },
  );
});

test('a studio render accepts a 202 and polls the content endpoint', async () => {
  await withServer(
    {
      'POST /api/v1/content/talking-head': () => ({
        status: 202,
        body: { success: true, data: { contentId: 'cnt_9', renderStatus: 'pending', } },
      }),
      'GET /api/v1/content/cnt_9': () => ok({ id: 'cnt_9', renderStatus: 'ready', media: [{ kind: 'video', url: 'https://cdn/x.mp4' }] }),
    },
    async ({ base, home, seen }) => {
      const { code, stdout } = await cli(
        ['content', 'talking-head', '--script', 'Three numbers decide your reorder point.', '--wait', '--poll-interval', '0.02', '--json'],
        { base, home, env: { LOOPTAKE_API_KEY: KEY } },
      );
      assert.equal(code, EXIT.OK);
      assert.equal(JSON.parse(stdout).data.renderStatus, 'ready');
      assert.ok(seen[0].headers['idempotency-key'], 'a studio render uses the plan, so it must be idempotent');
      assert.equal(seen[0].body.script, 'Three numbers decide your reorder point.');
    },
  );
});

// ─────────────────────── validation before the network ───────────────────────

test('required parameters are enforced locally, before a request is spent', async () => {
  await withServer({}, async ({ base, home, seen }) => {
    const missing = await cli(['calendar', '--from', '2026-09-01'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
    assert.equal(missing.code, EXIT.USAGE);
    assert.match(missing.stderr, /--to is required/);

    const noSource = await cli(['posts', 'create', '--vicevox', 'acc_1'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
    assert.equal(noSource.code, EXIT.USAGE);
    assert.match(noSource.stderr, /content source/);

    const noAccounts = await cli(['posts', 'create', '--suggestion-id', 'gen_1'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
    assert.equal(noAccounts.code, EXIT.USAGE);
    assert.match(noAccounts.stderr, /no accounts selected/);

    const deckWithoutFormat = await cli(['posts', 'create', '--deck', '{}', '--vicevox', 'acc_1'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
    assert.equal(deckWithoutFormat.code, EXIT.USAGE);
    assert.match(deckWithoutFormat.stderr, /--deck needs --format/);

    assert.equal(seen.length, 0, 'none of those should have reached the API');
  });
});

test('--dry-run sends nothing and shows the derived key', async () => {
  await withServer({}, async ({ base, home, seen }) => {
    const { code, stdout } = await cli(['influencers', 'render', 'inf_1', '--script', 'hello', '--duration', '12', '--dry-run', '--json'], {
      base,
      home,
      env: { LOOPTAKE_API_KEY: KEY },
    });
    assert.equal(code, EXIT.OK);
    const data = JSON.parse(stdout).data;
    assert.equal(data.method, 'POST');
    assert.match(data.url, /\/influencers\/inf_1\/videos$/);
    assert.equal(data.body.duration, 12);
    assert.match(data.headers['Idempotency-Key'], /^lt-cli-/);
    assert.doesNotMatch(JSON.stringify(data.headers), new RegExp(KEY), 'the key must never be printed in full');
    assert.equal(seen.length, 0);
  });
});

test('the key is never sent to a base URL that would carry it in clear text', async () => {
  // A plaintext base from the environment or config is refused before the auth header is built.
  await withServer({ 'GET /api/v1/me': () => ok({ team: { name: 'T' } }) }, async ({ base, home, seen }) => {
    const routable = base.replace('127.0.0.1', 'looptake-not-a-real-host.example');

    for (const [label, args, env] of [
      ['--base', ['whoami', '--base', routable], {}],
      ['LOOPTAKE_API_BASE', ['whoami'], { LOOPTAKE_API_BASE: routable }],
    ]) {
      const { code, stdout, stderr } = await cli([...args, '--json'], { base: null, home, env: { LOOPTAKE_API_KEY: KEY, ...env } });
      assert.equal(code, EXIT.USAGE, `${label} was accepted`);
      assert.match(stderr, /refusing to send the API key/, `${label} did not say why`);
      assert.equal(JSON.parse(stdout).error.type, 'invalid_input', `${label} gave no parseable envelope`);
      assert.ok(!`${stdout}${stderr}`.includes(KEY), `${label} echoed the key`);
    }

    assert.equal(seen.length, 0, 'a request was made anyway');

    // The escape hatch works, and loopback never needed one — the whole suite runs on it.
    const allowed = await cli(['whoami', '--json'], {
      base: null,
      home,
      env: { LOOPTAKE_API_KEY: KEY, LOOPTAKE_API_BASE: base, LOOPTAKE_ALLOW_INSECURE_HTTP: '' },
    });
    assert.equal(allowed.code, EXIT.OK, 'plaintext loopback must keep working');
  });
});

test('a poisoned apiBase in the config file is refused like any other source', async () => {
  await withServer({ 'GET /api/v1/me': () => ok({ team: { name: 'T' } }) }, async ({ base, home, seen }) => {
    // Log in honestly first, then tamper with the file the way a compromised dotfile would.
    const login = await cli(['login', '--key', KEY, '--json'], { base, home });
    assert.equal(login.code, EXIT.OK);

    const path = join(home, '.config', 'looptake', 'config.json');
    const stored = JSON.parse(await readFile(path, 'utf8'));
    await writeFile(path, JSON.stringify({ ...stored, apiBase: 'http://looptake-not-a-real-host.example/api/v1' }, null, 2));

    const before = seen.length;
    const { code, stderr } = await cli(['whoami'], { base: null, home });
    assert.equal(code, EXIT.USAGE);
    assert.match(stderr, /refusing to send the API key/);
    assert.match(stderr, /config\.json/, 'the message must name the source that is at fault');
    assert.equal(seen.length, before, 'the stored key was sent to the tampered host');
  });
});

test('--dry-run on logout describes the deletion instead of performing it', async () => {
  // `--dry-run` must not delete the stored key.
  await withServer({ 'GET /api/v1/me': () => ok({ team: { name: 'T' }, key: { id: 'k1' } }) }, async ({ base, home }) => {
    assert.equal((await cli(['login', '--key', KEY, '--json'], { base, home })).code, EXIT.OK);
    const path = join(home, '.config', 'looptake', 'config.json');
    const before = await readFile(path, 'utf8');

    const { code, stdout } = await cli(['logout', '--dry-run', '--json'], { base, home });
    assert.equal(code, EXIT.OK);
    const { data } = JSON.parse(stdout);
    assert.equal(data.dryRun, true);
    assert.equal(data.wouldClear, true);
    assert.ok(!stdout.includes(KEY), 'the preview printed the key in full');

    assert.equal(await readFile(path, 'utf8'), before, '--dry-run deleted the stored key');

    // And the real thing still works, so this is a preview and not a disabling.
    assert.equal((await cli(['logout', '--json'], { base, home })).code, EXIT.OK);
    assert.equal(JSON.parse(await readFile(path, 'utf8')).apiKey, undefined);
  });
});

test('--dry-run on login and mcp describes rather than acts, and never prints the key', async () => {
  await withServer({ 'GET /api/v1/me': () => ok({ team: { name: 'T' } }) }, async ({ base, home, seen }) => {
    const path = join(home, '.config', 'looptake', 'config.json');

    const login = await cli(['login', '--key', KEY, '--dry-run', '--json'], { base, home });
    assert.equal(login.code, EXIT.OK);
    assert.equal(JSON.parse(login.stdout).data.wouldWrite, path);
    assert.equal(seen.length, 0, 'a dry-run login verified against the API');
    assert.equal(existsSync(path), false, 'a dry-run login wrote the config file');
    assert.ok(!login.stdout.includes(KEY) && !login.stderr.includes(KEY));

    const mcp = await cli(['mcp', '--dry-run', '--json'], {
      base,
      home,
      env: { LOOPTAKE_API_KEY: KEY, LOOPTAKE_MCP_ENTRY: BIN },
    });
    assert.equal(mcp.code, EXIT.OK);
    const { data } = JSON.parse(mcp.stdout);
    assert.equal(data.dryRun, true);
    assert.ok(data.wouldSpawn.includes(BIN));
    assert.ok(!mcp.stdout.includes(KEY), 'the mcp preview printed the key it would export');
  });
});

test('every command that advertises --dry-run can answer it', () => {
  // The invariant behind the fix: `--dry-run` is global, so it is offered everywhere. A command
  // that offers it and cannot describe itself must refuse loudly rather than act.
  for (const command of COMMANDS) {
    const offers = optionsFor(command).some((option) => option.flag === 'dry-run');
    assert.ok(offers, `${commandName(command)} stopped offering --dry-run`);
    if (command.handler) {
      assert.equal(typeof command.dryRun, 'function', `${commandName(command)} advertises --dry-run and ignores it`);
    }
  }
});

test('unknown commands and flags are usage errors, and help is not', async () => {
  await withServer({}, async ({ base, home }) => {
    assert.equal((await cli(['nonsense'], { base, home })).code, EXIT.USAGE);
    assert.equal((await cli(['posts', 'nonsense'], { base, home })).code, EXIT.USAGE);
    assert.equal((await cli(['posts', 'list', '--nonsense', 'x'], { base, home, env: { LOOPTAKE_API_KEY: KEY } })).code, EXIT.USAGE);

    const groupHelpRun = await cli(['posts'], { base, home });
    assert.equal(groupHelpRun.code, EXIT.OK);
    assert.match(groupHelpRun.stdout, /SUBCOMMANDS/);

    const commandHelpRun = await cli(['help', 'posts', 'create'], { base, home });
    assert.equal(commandHelpRun.code, EXIT.OK);
    assert.match(commandHelpRun.stdout, /POST \/posts/);
  });
});

test('looptake mcp resolves the server entry point it was pointed at', async () => {
  await withServer({}, async ({ base, home }) => {
    const { code, stdout } = await cli(['mcp', '--print-entry', '--json'], {
      base,
      home,
      env: { LOOPTAKE_API_KEY: KEY, LOOPTAKE_MCP_ENTRY: BIN },
    });
    assert.equal(code, EXIT.OK);
    assert.equal(JSON.parse(stdout).data.entry, BIN);
  });
});

// ─────────────────────── the one command that answers a file ───────────────────────

test('analytics export writes the CSV to stdout and refuses --json', async () => {
  // The CSV the API actually sends: a byte-order mark, CRLF records, and a caption carrying a
  // comma, a quote, a newline and a neutralised leading `=`. The CLI must hand all of it through
  // unchanged — a client that "helpfully" reserialised it would corrupt the one thing it is for.
  const body =
    '\ufeff"postId","caption","views"\r\n' +
    '"973821cf-5cc7-44f7-8795-e68da31c59ef","\'=1+1, ""quoted"" and\nnewline","4820"\r\n';

  await withServer({ 'GET /api/v1/analytics/export': () => file(body, 'text/csv; charset=utf-8') }, async (ctx) => {
    const run = await cli(['analytics', 'export'], { ...ctx, env: { LOOPTAKE_API_KEY: 'lt_live_x' } });
    assert.equal(run.code, 0, run.stderr);
    assert.equal(run.stdout, body, 'the file did not reach stdout unchanged');

    // `--json` is a usage error rather than a silent CSV on a stream somebody promised was JSON.
    const refused = await cli(['analytics', 'export', '--json'], { ...ctx, env: { LOOPTAKE_API_KEY: 'lt_live_x' } });
    assert.equal(refused.code, EXIT.USAGE, refused.stderr);
    assert.doesNotMatch(refused.stdout, /postId/, 'the CSV reached stdout under --json');
    assert.match(refused.stdout, /"success": false/, 'a --json failure still prints an envelope');
  });
});

test('analytics share and revoke send the requests their names promise', async () => {
  await withServer(
    {
      'POST /api/v1/analytics/reports': () =>
        ok({ id: 'b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412', url: 'https://looptake.com/report/b1f0c2d4.1789347600.abcd' }),
      'DELETE /api/v1/analytics/reports/b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412': () =>
        ok({ id: 'b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412', revokedAt: '2026-09-03T11:20:04Z' }),
    },
    async (ctx) => {
      const share = await cli(
        ['analytics', 'share', '--recipient-label', 'Dana at Acme', '--window', '28d', '--json'],
        { ...ctx, env: { LOOPTAKE_API_KEY: 'lt_live_x' } },
      );
      assert.equal(share.code, 0, share.stderr);
      const sent = ctx.seen.find((r) => r.method === 'POST');
      assert.deepEqual(sent.body, { recipientLabel: 'Dana at Acme', window: '28d' });

      const revoke = await cli(
        ['analytics', 'revoke', 'b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412', '--json'],
        { ...ctx, env: { LOOPTAKE_API_KEY: 'lt_live_x' } },
      );
      assert.equal(revoke.code, 0, revoke.stderr);
      assert.ok(ctx.seen.some((r) => r.method === 'DELETE'), 'no delete was sent');
    },
  );
});

test('create posts the prompt, waits for the video, then posts it', async () => {
  const video = (status) => ({ id: 'v1', status, stage: status === 'ready' ? 'done' : 'render', progress: 50, outputs: [{ contentId: 'c1', postCaption: 'Run better.' }] });
  await withServer(
    {
      'POST /api/v1/videos': () => ({ status: 202, body: { success: true, data: video('queued') } }),
      'GET /api/v1/videos/v1': [() => ({ body: { success: true, data: video('running') } }), () => ({ body: { success: true, data: video('ready') } })],
      'GET /api/v1/accounts': () => ({ body: { success: true, data: [
            { id: 'acc0', platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'connected' },
            { id: 'acc1', platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'connected' },
          ], } }),
      'POST /api/v1/posts': () => ({ status: 201, body: { success: true, data: { id: 'p1' } } }),
    },
    async ({ base, home, seen }) => {
      const run = await cli(['create', 'Three mistakes new runners make', '--length', '15s', '--post', 'tiktok', '--poll-interval', '0.05', '--json'], {
        base,
        home,
        env: { LOOPTAKE_API_KEY: KEY },
      });
      assert.equal(run.code, EXIT.OK, run.stderr);
      assert.deepEqual(seen[0].body, { prompt: 'Three mistakes new runners make', length: '15s' });
      assert.ok(seen[0].headers['idempotency-key']);
      const post = seen.find((r) => r.path.endsWith('/posts'));
      assert.deepEqual(post.body.selectedAccounts, { vicevox: ['acc1'] });
      assert.equal(post.body.contentId, 'c1');
      assert.equal(JSON.parse(run.stdout).data.post.id, 'p1');

      const missing = await cli(['create', '--dry-run'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      assert.equal(missing.code, EXIT.USAGE);
      const orphanAt = await cli(['create', 'x', '--at', '2026-09-01T15:00:00Z', '--dry-run'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      assert.equal(orphanAt.code, EXIT.USAGE);
    },
  );
});

test('edit sends each --scene as written', async () => {
  const { editSpec } = await import('../src/remix.mjs');
  const id = '3f2b8f4e-6a51-4c55-9d0b-5c0f1b7e2a10';
  const edit = editSpec({ positionals: [id], values: { scene: ['Hook, with a comma', 'Next'], music: false } });
  assert.equal(edit.path, `/videos/${id}/edit`);
  assert.deepEqual(edit.body, { scenes: [{ text: 'Hook, with a comma' }, { text: 'Next' }], music: false });
  assert.ok(edit.idempotencyKey);
  assert.throws(() => editSpec({ positionals: [id], values: {} }), /--scene/);
  assert.throws(() => editSpec({ positionals: ['nope'], values: { scene: ['x'] } }), /video id/);
});

test('remix, clip and bulk turn their argument into the body', async () => {
  const { remixSpec, clipSpec, bulkSpec } = await import('../src/remix.mjs');
  const remix = remixSpec({ positionals: ['https://youtu.be/abc'], values: { topic: 'Meal prep' } });
  assert.equal(remix.path, '/remix');
  assert.deepEqual(remix.body, { url: 'https://youtu.be/abc', topic: 'Meal prep' });
  assert.ok(remix.idempotencyKey);

  assert.deepEqual(clipSpec({ positionals: ['https://cdn.example.com/a.mp4'], values: { count: 5 } }).body, { mediaUrl: 'https://cdn.example.com/a.mp4', count: 5 });
  const id = 'a7273471-d932-4f9a-958e-79abdd1f3fd7';
  assert.deepEqual(clipSpec({ positionals: [id], values: {} }).body, { assetId: id });
  assert.throws(() => clipSpec({ positionals: ['package.json'], values: {} }), /local file/);
  assert.throws(() => clipSpec({ positionals: [], values: {} }), /missing/);

  const dir = mkdtempSync(join(tmpdir(), 'looptake-bulk-'));
  const file = join(dir, 'p.csv');
  writeFileSync(file, 'prompt\nHello\n');
  const bulk = bulkSpec({ positionals: [file], values: { validateOnly: true } });
  assert.equal(bulk.path, '/videos/bulk');
  assert.deepEqual(bulk.body, { csv: 'prompt\nHello\n', validateOnly: true });
});

// ─────────────────────────────── coding agents ───────────────────────────────

const ME = {
  team: { id: 't', name: 'Northwind Labs' },
  usage: { plan: { id: 'plus', name: 'Plus' }, balance: { used: 820, total: 1800, left: 980 } },
  key: { id: 'k', scopes: ['generations:read', 'generations:write', 'content:write', 'accounts:read', 'posts:read', 'posts:write'] },
};

test('the guide for coding agents is the text of the site', async () => {
  const site = await readFile(fileURLToPath(new URL('../../../apps/web/src/content/agents/instructions.md', import.meta.url)), 'utf8');
  const { code, stdout } = await cli(['instructions'], { home: tmpdir() });
  assert.equal(code, EXIT.OK);
  assert.equal(stdout, site);
});

test('every command of the guide is one that the CLI takes', async () => {
  const guide = await readFile(fileURLToPath(new URL('../src/instructions.md', import.meta.url)), 'utf8');
  const lines = [...guide.matchAll(/```sh\n([\s\S]*?)```/g)].flatMap(([, block]) => block.split('\n')).filter((line) => line.startsWith('npx looptake '));
  assert.ok(lines.length >= 15, `only ${lines.length} commands in the guide`);
  await withServer({}, async ({ base, home, seen }) => {
    const runs = lines.map(async (line) => {
      const args = [...line.slice('npx looptake '.length).matchAll(/"([^"]*)"|(\S+)/g)].map(([, quoted, bare]) => quoted ?? bare);
      const { code, stderr } = await cli([...args, '--dry-run'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      assert.equal(code, EXIT.OK, `${line}\n${stderr}`);
    });
    await Promise.all(runs);
    assert.equal(seen.length, 0, 'a dry run sent a request');
  });
});

test('check names what is missing and how to get it', async () => {
  await withServer({ 'GET /api/v1/me': () => fail(401, 'unauthorized') }, async ({ base, home }) => {
    const none = await cli(['check', '--json'], { base, home });
    assert.equal(none.code, EXIT.AUTH);
    const report = JSON.parse(none.stdout).data;
    assert.deepEqual(report.ready, { make: false, post: false });
    assert.match(report.steps[0].next, /looptake signup --email.*\/app\/settings\/developers.*LOOPTAKE_API_KEY/);

    const refused = await cli(['check'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
    assert.equal(refused.code, EXIT.AUTH);
    assert.match(refused.stdout, /missing .*is not accepted/);
    assert.doesNotMatch(refused.stdout, new RegExp(KEY), 'the key is printed');
  });
});

test('check says when the key can make videos and when it can post', async () => {
  const account = { id: 'a', status: 'connected', vicevoxPlatform: 'tiktok' };
  const routes = {
    'GET /api/v1/me': [() => ok(ME), () => ok(ME), () => ok({ ...ME, key: { scopes: ['generations:read', 'posts:read'] } }), () => ok({ ...ME, usage: { ...ME.usage, balance: { used: 1800, total: 1800, left: 0 } } })],
    'GET /api/v1/accounts': [() => ok([account]), () => ok([{ ...account, status: 'revoked' }])],
    'GET /api/v1/models': (record) => {
      assert.equal(record.query.available, 'true');
      return ok({ models: [{ id: 'vendor/video-a' }] });
    },
  };
  await withServer(routes, async ({ base, home }) => {
    const run = async () => {
      const { code, stdout } = await cli(['check', '--json'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
      return { code, ...JSON.parse(stdout).data };
    };
    const all = await run();
    assert.equal(all.code, EXIT.OK);
    assert.deepEqual(all.ready, { make: true, post: true });
    assert.ok(all.steps.every((s) => s.ok && s.next === null));

    const noAccount = await run();
    assert.equal(noAccount.code, EXIT.OK, 'posting is optional');
    assert.deepEqual(noAccount.ready, { make: true, post: false });

    const noScope = await run();
    assert.equal(noScope.code, EXIT.AUTH);
    assert.match(noScope.steps.find((s) => s.id === 'scopes:make').detail, /generations:write/);

    const noCredits = await run();
    assert.equal(noCredits.code, EXIT.AUTH);
    assert.match(noCredits.steps.find((s) => s.id === 'credits').next, /billing/);
  });
});

test('check says when the person has not confirmed the email address', async () => {
  const me = (emailVerified) => () => ok({ ...ME, team: { ...ME.team, emailVerified } });
  const routes = { 'GET /api/v1/me': [me(false), me(true)], 'GET /api/v1/models': () => ok({ models: [{ id: 'vendor/video-a' }] }), 'GET /api/v1/accounts': () => ok([]) };
  await withServer(routes, async ({ base, home }) => {
    const run = () => cli(['check', '--json'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
    const waiting = await run();
    assert.equal(waiting.code, EXIT.AUTH);
    const { ready, steps } = JSON.parse(waiting.stdout).data;
    assert.equal(ready.make, false);
    assert.match(steps.find((s) => s.id === 'email').next, /open the link in the email/);
    assert.equal((await run()).code, EXIT.OK);
  });
});

test('check says that a new server has no provider', async () => {
  const me = { ...ME, usage: { plan: null, balance: null } };
  await withServer({ 'GET /api/v1/me': () => ok(me), 'GET /api/v1/models': () => ok({ models: [] }), 'GET /api/v1/accounts': () => ok([]) }, async ({ base, home }) => {
    const { code, stdout } = await cli(['check', '--json'], { base, home, env: { LOOPTAKE_API_KEY: KEY } });
    assert.equal(code, EXIT.AUTH);
    const { ready, steps } = JSON.parse(stdout).data;
    assert.equal(ready.make, false);
    assert.equal(steps.some((s) => s.id === 'credits'), false, 'a server with no plans has no balance');
    assert.match(steps.find((s) => s.id === 'models').next, new RegExp(`${new URL(base).origin}/app/settings/providers`));
  });
});

test('signup makes the account and its key, and prints no secret', async () => {
  const routes = {
    'POST /api/session/sign-up': [
      () => ({ status: 201, headers: { 'set-cookie': 'looptake_session=s3ss; Path=/; HttpOnly' }, body: { success: true, data: {} } }),
      () => fail(403, 'forbidden_scope', 'Sign-up is closed on this server.'),
    ],
    'POST /api/session/api-keys': () => ({ status: 201, body: { success: true, data: { id: 'k1', key: 'lt_live_secret00000000000000000000' } } }),
    'GET /api/v1/me': [() => ok({ ...ME, team: { ...ME.team, emailVerified: false } }), () => fail(500, 'internal_error')],
  };
  await withServer(routes, async ({ base, home, seen }) => {
    const args = ['signup', '--base', base, '--email', 'user@example.com'];
    const made = await cli([...args, '--json'], { home });
    assert.equal(made.code, EXIT.OK, made.stderr);
    const [account, key] = seen;
    assert.equal(account.body.email, 'user@example.com');
    assert.ok(account.body.password.length >= 12);
    assert.equal(key.headers.cookie, 'looptake_session=s3ss');
    assert.equal(key.body.password, account.body.password);
    assert.ok(key.body.scopes.includes('generations:write') && !key.body.scopes.includes('posts:approve'));

    for (const secret of ['lt_live_secret', account.body.password]) assert.ok(!(made.stdout + made.stderr).includes(secret), 'a secret is printed');
    const { login, config, emailVerified } = JSON.parse(made.stdout).data;
    assert.equal(emailVerified, false, 'the agent has to know that the person must confirm the address');
    assert.match(await readFile(login, 'utf8'), new RegExp(account.body.password));
    assert.equal((await stat(login)).mode & 0o777, 0o600);
    const stored = JSON.parse(await readFile(config, 'utf8'));
    assert.equal(stored.apiKey, 'lt_live_secret00000000000000000000');
    assert.equal(stored.apiBase, base, 'the next command goes to the same server');

    const sent = seen.length;
    const kept = await cli(args, { home });
    assert.equal(kept.code, EXIT.USAGE, 'a stored key is not written over');
    assert.match(kept.stderr, /looptake logout/);
    assert.equal(seen.length, sent);

    await cli(['logout'], { home });
    const again = await cli(args, { home });
    assert.equal(again.code, EXIT.AUTH);
    assert.match(again.stderr, /Sign-up is closed/);
  });
});

test('signup tells the agent to ask for the confirmation, on Looptake Cloud by default', async () => {
  const routes = {
    'POST /api/session/sign-up': () => ({ status: 201, headers: { 'set-cookie': 'looptake_session=s3ss; Path=/; HttpOnly' }, body: { success: true, data: {} } }),
    'POST /api/session/api-keys': () => ({ status: 201, body: { success: true, data: { id: 'k1', key: 'lt_live_secret00000000000000000000' } } }),
    'GET /api/v1/me': () => ok({ ...ME, team: { ...ME.team, emailVerified: false } }),
  };
  await withServer(routes, async ({ base, home }) => {
    const { code, stdout } = await cli(['signup', '--base', base, '--email', 'user@example.com'], { home });
    assert.equal(code, EXIT.OK);
    assert.match(stdout, /open the link that Looptake sent to user@example\.com/);

    const plan = await cli(['signup', '--email', 'user@example.com', '--dry-run', '--json'], { home, env: { XDG_CONFIG_HOME: join(home, 'none') } });
    assert.equal(plan.code, EXIT.OK, plan.stderr);
    assert.equal(JSON.parse(plan.stdout).data.wouldRequest[0], 'POST https://looptake.com/api/session/sign-up');
  });
});

test('the catalogs need no key, and a missing key says what to run', async () => {
  await withServer({ 'GET /api/v1/models': () => ok({ models: [] }) }, async ({ base, home, seen }) => {
    const list = await cli(['models', 'list', '--json'], { base, home });
    assert.equal(list.code, EXIT.OK, list.stderr);
    assert.equal(seen[0].headers.authorization, undefined);

    const me = await cli(['whoami', '--json'], { base, home });
    assert.equal(me.code, EXIT.AUTH);
    assert.match(JSON.parse(me.stdout).error.message, /looptake check/);
    assert.equal(seen.length, 1, 'a call that needs a key was sent without one');
  });
});

test('a dry run refuses a value that the API does not know, and has one shape', async () => {
  const run = (args) => cli([...args, '--dry-run', '--json'], { home: tmpdir(), base: 'http://127.0.0.1:9/api/v1', env: { LOOPTAKE_API_KEY: KEY } });
  const stage = await run(['productions', 'approve', 'p1', 'scrpt']);
  assert.equal(stage.code, EXIT.USAGE);
  assert.match(stage.stderr, /scrpt is not one of script, cast/);
  const template = await run(['productions', 'create', '--title', 't', '--idea', 'i', '--template', 'nope']);
  assert.equal(template.code, EXIT.USAGE);
  assert.match(template.stderr, /micro-drama/);
  for (const args of [['create', 'x'], ['remix', 'https://example.com/v', '--topic', 'x'], ['generate', '--count', '2']]) {
    const { stdout, stderr } = await run(args);
    const { data } = JSON.parse(stdout);
    assert.equal(data.dryRun, true, stderr);
    assert.equal(data.method, 'POST');
    assert.match(data.url, /^http:\/\/127\.0\.0\.1:9\/api\/v1\//);
  }
});

test('init writes the skill for both kinds of agent and keeps text that is not ours', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'looptake-init-'));
  try {
    const first = await cli(['init', '--dir', dir, '--json'], { home: dir });
    assert.equal(first.code, EXIT.OK, first.stderr);
    const { written } = JSON.parse(first.stdout).data;
    assert.equal(written.length, 2);
    for (const path of written) assert.match(await readFile(path, 'utf8'), /^---\nname: looptake\n[\s\S]*npx looptake instructions/);
    assert.equal((await cli(['init', '--dir', dir], { home: dir })).code, EXIT.OK, 'a second run is no error');

    await writeFile(written[0], 'my own notes');
    const refused = await cli(['init', '--dir', dir], { home: dir });
    assert.equal(refused.code, EXIT.FAILURE);
    assert.equal(await readFile(written[0], 'utf8'), 'my own notes');
    assert.equal((await cli(['init', '--dir', dir, '--force'], { home: dir })).code, EXIT.OK);
    assert.match(await readFile(written[0], 'utf8'), /^---/);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('--wait follows a run to its end, and a production to the stage that waits for a person', async () => {
  const routes = {
    'POST /api/v1/lab/runs': () => ({ status: 202, body: { success: true, data: { id: 'r1', status: 'queued' } } }),
    'GET /api/v1/lab/runs/r1': [() => ok({ id: 'r1', status: 'running' }), () => ok({ id: 'r1', status: 'succeeded', items: [] })],
    'POST /api/v1/productions': () => ({ status: 201, body: { success: true, data: { id: 'p1', status: 'running' } } }),
    'GET /api/v1/productions/p1': [() => ok({ id: 'p1', status: 'running', stages: [{ stage: 'script', status: 'running' }] }), () => ok({ id: 'p1', status: 'approval' })],
  };
  await withServer(routes, async ({ base, home }) => {
    const env = { LOOPTAKE_API_KEY: KEY };
    const wait = ['--wait', '--poll-interval', '0.05', '--json'];
    const run = await cli(['lab', 'run', '--kind', 'video', '--models', 'vendor/video-a', '--prompt', 'x', ...wait], { base, home, env });
    assert.equal(run.code, EXIT.OK, run.stderr);
    assert.equal(JSON.parse(run.stdout).data.status, 'succeeded');
    const production = await cli(['productions', 'create', '--title', 't', '--template', 'micro-drama', '--idea', 'i', ...wait], { base, home, env });
    assert.equal(production.code, EXIT.OK, production.stderr);
    assert.equal(JSON.parse(production.stdout).data.status, 'approval');
    assert.match(production.stderr, /stage script/);
  });
});

test('mcp runs the published server when none is installed here', async () => {
  const { resolveMcpEntry } = await import('../src/local-commands.mjs');
  const empty = await mkdtemp(join(tmpdir(), 'looptake-mcp-'));
  try {
    assert.deepEqual(await resolveMcpEntry({ from: join(empty, 'a', 'b'), cwd: empty }), { entry: null, source: 'npx' });
  } finally {
    await rm(empty, { recursive: true, force: true });
  }
});

test('a reader that closes the pipe early is no error', async () => {
  const { code, stderr } = await new Promise((resolve) => {
    execFile('sh', ['-c', `"${process.execPath}" "${BIN}" --help | head -1`], (error, stdout, text) => resolve({ code: error?.code ?? 0, stderr: text }));
  });
  assert.equal(code, 0);
  assert.equal(stderr, '');
});

test('slashes at the end of the API base are dropped, also from a long run', async () => {
  const { trimSlashes } = await import('../src/config.mjs');
  assert.equal(trimSlashes('https://looptake.com/api/v1//'), 'https://looptake.com/api/v1');

  const long = `https://looptake.com${'/'.repeat(100_000)}x`;
  const start = performance.now();
  assert.equal(trimSlashes(long), long);
  assert.ok(performance.now() - start < 1000);
});
