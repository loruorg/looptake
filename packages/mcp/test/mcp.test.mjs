/**
 * The server, driven through `bin/looptake-mcp.mjs` over a pipe, so newline framing and stray
 * stdout writes are tested. The API is a real HTTP server on loopback, reached via
 * `LOOPTAKE_API_BASE`.
 */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { dirname, join, resolve } from 'node:path';

const HERE = dirname(fileURLToPath(import.meta.url));
const PACKAGE_ROOT = resolve(HERE, '..');
const BIN = join(PACKAGE_ROOT, 'bin', 'looptake-mcp.mjs');
const TEST_KEY = 'lt_test_0123456789abcdef';

/** Every scope, so tool filtering does not hide anything a test is looking for. */
const ALL_SCOPES = [
  'generations:read',
  'generations:write',
  'posts:read',
  'posts:write',
  'automations:read',
  'automations:write',
  'influencers:read',
  'influencers:write',
  'assets:read',
  'assets:write',
  'content:write',
  'accounts:read',
  'usage:read',
  'workspaces:read',
  'workspaces:write',
  'analytics:read',
  'webhooks:write',
];

const meResponse = (scopes = ALL_SCOPES) => ({
  success: true,
  data: {
    team: { id: '5b2b27b7-6a63-4a6e-91f1-d5c62d26239a', name: 'Test' },
    usage: { billing: 'plans', balance: { used: 825, total: 2200, left: 1375 } },
    defaultWorkspace: { id: 'b54c6c13-08bc-4fd7-abf5-dfc9a16f31fd', name: 'Test' },
    key: { id: '06a0a902-7e7a-4122-9e4f-c5d138dc24fd', name: 'test', scopes },
  },
});

/**
 * A stand-in for the REST API.
 *
 * @param {(request: {method: string, path: string, headers: object, body: unknown}) => {status?: number, json: unknown}} handler
 */
async function startApi(handler) {
  /** @type {{method: string, path: string, headers: object, body: unknown}[]} */
  const received = [];

  const server = createServer((request, response) => {
    const chunks = [];
    request.on('data', (chunk) => chunks.push(chunk));
    request.on('end', () => {
      const raw = Buffer.concat(chunks).toString('utf8');
      const call = {
        method: request.method,
        path: request.url,
        headers: request.headers,
        body: raw ? JSON.parse(raw) : undefined,
      };
      received.push(call);
      const { status = 200, json } = handler(call);
      const payload = JSON.stringify(json);
      response.writeHead(status, {
        'content-type': 'application/json',
        'x-ratelimit-limit': '600',
        'x-ratelimit-remaining': '599',
        'x-ratelimit-reset': '1790000000',
      });
      response.end(payload);
    });
  });

  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  const { port } = server.address();

  return {
    url: `http://127.0.0.1:${port}/api/v1`,
    received,
    close: () => new Promise((done) => server.close(done)),
  };
}

/**
 * A client over the pipe: newline-delimited JSON-RPC, responses matched by id. The environment is
 * built from scratch, so a key exported in the developer's shell cannot affect a test.
 */
function startClient(env = {}, args = []) {
  const child = spawn(process.execPath, [BIN, ...args], {
    stdio: ['pipe', 'pipe', 'pipe'],
    env: { PATH: process.env.PATH, LOOPTAKE_API_KEY: TEST_KEY, ...env },
  });

  let nextId = 1;
  let buffer = '';
  let stderr = '';
  /** @type {Map<number, {resolve: Function, reject: Function}>} */
  const pending = new Map();
  /** @type {object[]} */
  const unsolicited = [];

  child.stdout.setEncoding('utf8');
  child.stdout.on('data', (chunk) => {
    buffer += chunk;
    let newline = buffer.indexOf('\n');
    while (newline !== -1) {
      const line = buffer.slice(0, newline).trim();
      buffer = buffer.slice(newline + 1);
      if (line) {
        const message = JSON.parse(line); // a non-JSON line here is the failure worth seeing
        const waiter = pending.get(message.id);
        if (waiter) {
          pending.delete(message.id);
          waiter.resolve(message);
        } else {
          unsolicited.push(message);
        }
      }
      newline = buffer.indexOf('\n');
    }
  });
  child.stderr.setEncoding('utf8');
  child.stderr.on('data', (chunk) => {
    stderr += chunk;
  });

  const exited = new Promise((done) => child.on('exit', (code) => done(code)));

  function writeRaw(line) {
    child.stdin.write(`${line}\n`);
  }

  function request(method, params) {
    const id = nextId++;
    const wait = new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject });
      setTimeout(() => reject(new Error(`timed out waiting for ${method}`)), 10_000).unref();
    });
    writeRaw(JSON.stringify({ jsonrpc: '2.0', id, method, ...(params ? { params } : {}) }));
    return wait;
  }

  function notify(method, params) {
    writeRaw(JSON.stringify({ jsonrpc: '2.0', method, ...(params ? { params } : {}) }));
  }

  async function initialize() {
    const response = await request('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
      clientInfo: { name: 'test-client', version: '1.0.0' },
    });
    notify('notifications/initialized');
    return response;
  }

  return {
    request,
    notify,
    writeRaw,
    initialize,
    exited,
    unsolicited,
    stderrText: () => stderr,
    close() {
      child.stdin.end();
      child.kill();
    },
  };
}

/** The payload an agent reads: the text block, parsed back. */
function payloadOf(response) {
  assert.ok(response.result, `expected a result, got ${JSON.stringify(response.error)}`);
  const [content] = response.result.content;
  assert.equal(content.type, 'text');
  return JSON.parse(content.text);
}

test('initialize answers with a negotiated version, tool capability and instructions', async (t) => {
  const api = await startApi(() => ({ json: meResponse() }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  const response = await client.initialize();

  assert.equal(response.jsonrpc, '2.0');
  assert.equal(response.id, 1);
  assert.equal(response.result.protocolVersion, '2025-06-18');
  assert.equal(response.result.serverInfo.name, '@looptake/mcp');
  assert.deepEqual(response.result.capabilities, { tools: {} });
  assert.match(response.result.instructions, /confirm: true/);
  assert.match(response.result.instructions, /looptake_generate_suggestions/);

  // An unknown revision is answered with the newest one this server implements.
  const other = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(() => other.close());
  const negotiated = await other.request('initialize', {
    protocolVersion: '1999-01-01',
    capabilities: {},
    clientInfo: { name: 'old', version: '0' },
  });
  assert.equal(negotiated.result.protocolVersion, '2025-11-25');
});

test('a client of the stateless revision discovers, lists and calls with no initialize', async (t) => {
  const api = await startApi((call) => ({ json: call.path.endsWith('/me') ? meResponse() : { success: true, data: [] } }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });
  const _meta = {
    'io.modelcontextprotocol/protocolVersion': '2026-07-28',
    'io.modelcontextprotocol/clientInfo': { name: 't', version: '1' },
    'io.modelcontextprotocol/clientCapabilities': {},
  };

  const found = (await client.request('server/discover', { _meta })).result;
  assert.equal(found.resultType, 'complete');
  assert.deepEqual(found.supportedVersions, ['2026-07-28']);
  assert.equal(found._meta['io.modelcontextprotocol/serverInfo'].name, '@looptake/mcp');
  assert.equal(found.cacheScope, 'public');

  const listed = (await client.request('tools/list', { _meta })).result;
  assert.ok(listed.tools.length > 0);
  assert.equal(listed.cacheScope, 'private');
  assert.equal(typeof listed.ttlMs, 'number');

  const called = await client.request('tools/call', { name: 'looptake_get_me', arguments: {}, _meta });
  assert.equal(called.result.resultType, 'complete');
  assert.ok(payloadOf(called).data);

  assert.equal((await client.request('ping', { _meta })).error.code, -32601);
  const newer = await client.request('tools/list', { _meta: { ..._meta, 'io.modelcontextprotocol/protocolVersion': '2099-01-01' } });
  assert.equal(newer.error.code, -32022);
  assert.equal(newer.error.data.supported[0], '2026-07-28');
});

test('ping answers an empty result, before and after initialize', async (t) => {
  const api = await startApi(() => ({ json: meResponse() }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  const early = await client.request('ping');
  assert.deepEqual(early.result, {});

  await client.initialize();
  const late = await client.request('ping');
  assert.deepEqual(late.result, {});
});

test('tools/list carries every required tool, real schemas, and no way to pass a key', async (t) => {
  const api = await startApi(() => ({ json: meResponse() }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  const response = await client.request('tools/list');
  const { tools } = response.result;
  const byName = new Map(tools.map((tool) => [tool.name, tool]));

  const required = [
    'looptake_get_me',
    'looptake_get_usage',
    'looptake_list_workspaces',
    'looptake_list_accounts',
    'looptake_generate_suggestions',
    'looptake_list_generations',
    'looptake_get_generation',
    'looptake_accept_generation',
    'looptake_create_post',
    'looptake_list_posts',
    'looptake_get_post',
    'looptake_cancel_post',
    'looptake_get_calendar',
    'looptake_create_automation',
    'looptake_generate_automation',
    'looptake_launch_automation',
    'looptake_list_influencers',
    'looptake_create_influencer_video',
    'looptake_create_studio_render',
    'looptake_get_content',
    'looptake_get_trends',
    'looptake_get_analytics',
  ];
  for (const name of required) assert.ok(byName.has(name), `missing tool ${name}`);

  // Schemas are derived from the registry: enums, bounds and required flags all arrive.
  const generate = byName.get('looptake_generate_suggestions');
  assert.equal(generate.inputSchema.type, 'object');
  assert.equal(generate.inputSchema.properties.count.type, 'integer');
  assert.equal(generate.inputSchema.properties.count.minimum, 1);
  assert.equal(generate.inputSchema.properties.count.maximum, 10);
  assert.ok(generate.inputSchema.properties.format.enum.includes('walloftext'));

  const calendar = byName.get('looptake_get_calendar');
  assert.deepEqual(calendar.inputSchema.required, ['from', 'to']);

  const studio = byName.get('looptake_create_studio_render');
  assert.ok(studio.inputSchema.properties.format.enum.includes('talking-head'));
  assert.match(studio.description, /character-swap/);

  // The tools that use the plan or publish say so, and default to refusing.
  for (const name of ['looptake_create_post', 'looptake_launch_automation', 'looptake_create_influencer_video', 'looptake_create_studio_render']) {
    const tool = byName.get(name);
    assert.match(tool.description, /^IRREVERSIBLE/, `${name} does not warn`);
    assert.equal(tool.inputSchema.properties.confirm.type, 'boolean');
    assert.equal(tool.inputSchema.properties.confirm.default, false);
    assert.ok(!(tool.inputSchema.required ?? []).includes('confirm'), 'confirm must default, not be required');
  }
  assert.match(byName.get('looptake_create_influencer_video').description, /Uses the plan per second of video/);

  // The key is not an argument of anything, at any depth.
  const serialised = JSON.stringify(tools);
  assert.ok(!/apiKey|api_key|LOOPTAKE_API_KEY/.test(serialised), 'a tool exposes the key');
  assert.ok(!serialised.includes(TEST_KEY), 'a tool schema leaked the key value');
});

test('tools are registered only where the key carries the scope', async (t) => {
  const api = await startApi(() => ({ json: meResponse(['generations:read', 'posts:read']) }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  const { tools } = (await client.request('tools/list')).result;
  const names = tools.map((tool) => tool.name);

  assert.ok(names.includes('looptake_get_me'), 'the no-scope tool is always there');
  assert.ok(names.includes('looptake_list_generations'));
  assert.ok(names.includes('looptake_get_post'));
  assert.ok(!names.includes('looptake_create_post'), 'a write tool must be absent, not refused');
  assert.ok(!names.includes('looptake_generate_suggestions'));
});

test('a tool the key cannot see cannot be called either, and nothing is sent', async (t) => {
  // The gap this closes: filtering `tools/list` is advice. `tools/call` takes a name as a string,
  // so a hidden tool stayed fully callable and the only thing refusing it was the remote API —
  // after the key and the body had already left the machine. `/developers/docs/mcp` says "a tool
  // that is absent cannot be attempted"; this is the assertion that makes that sentence true.
  const api = await startApi((call) =>
    call.path === '/api/v1/me'
      ? { json: meResponse(['generations:read', 'posts:read']) }
      : { status: 201, json: { success: true, data: { id: 'post_1', status: 'scheduled' } } },
  );
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  const { tools } = (await client.request('tools/list')).result;
  assert.ok(!tools.some((tool) => tool.name === 'looptake_create_post'), 'precondition: the tool is hidden');

  // Named directly, fully formed, and consented to — every excuse for letting it through.
  const refused = await client.request('tools/call', {
    name: 'looptake_create_post',
    arguments: { suggestionId: 'gen_1', selectedAccounts: { tiktok: ['acc_1'] }, confirm: true },
  });

  assert.equal(refused.result.isError, true, 'a hidden tool answered as a success');
  const { error } = payloadOf(refused);
  assert.equal(error.type, 'forbidden_scope');
  assert.equal(error.source, 'mcp', 'the refusal has to come from here, not from a round trip');
  assert.equal(error.requiredScope, 'posts:write');
  assert.match(error.message, /posts:write/);
  assert.equal(api.received.filter((entry) => entry.path === '/api/v1/posts').length, 0, 'the call was sent anyway');

  // The scope refusal outranks the argument check: an agent must not be sent away to fix a
  // `count` on a tool it can never call.
  const alsoRefused = await client.request('tools/call', {
    name: 'looptake_generate_suggestions',
    arguments: { count: 99 },
  });
  assert.equal(payloadOf(alsoRefused).error.type, 'forbidden_scope');

  // A tool the key does carry still works, so this is a gate and not a wall.
  const allowed = await client.request('tools/call', { name: 'looptake_get_me', arguments: {} });
  assert.equal(allowed.result.isError, undefined);
});

test('a failed key introspection is retried, not cached as "no scopes" for the session', async (t) => {
  // A failed GET /me must not be cached as "scopes unknown"; the next call retries.
  let meCalls = 0;
  const api = await startApi((call) => {
    if (call.path === '/api/v1/me') {
      meCalls += 1;
      if (meCalls === 1) {
        return { status: 500, json: { success: false, error: { type: 'internal_error', message: 'boom' } } };
      }
      return { json: meResponse(['generations:read', 'posts:read']) };
    }
    return { status: 201, json: { success: true, data: { id: 'post_1', status: 'scheduled' } } };
  });
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();

  // The documented fallback while nothing is known: list everything, let the API refuse.
  const first = (await client.request('tools/list')).result.tools.map((tool) => tool.name);
  assert.ok(first.includes('looptake_create_post'), 'the unfiltered fallback is the documented behaviour');

  // The very next call must ask again rather than trust the failure.
  const refused = await client.request('tools/call', {
    name: 'looptake_create_post',
    arguments: { suggestionId: 'gen_1', selectedAccounts: { tiktok: ['acc_1'] }, confirm: true },
  });
  assert.equal(payloadOf(refused).error.type, 'forbidden_scope');
  assert.equal(api.received.filter((entry) => entry.path === '/api/v1/posts').length, 0);

  const second = (await client.request('tools/list')).result.tools.map((tool) => tool.name);
  assert.ok(!second.includes('looptake_create_post'), 'the list stayed poisoned after a recovery');

  // And the recovered answer is cached: a working /me is asked once, not once per call.
  const before = meCalls;
  await client.request('tools/call', { name: 'looptake_get_post', arguments: { id: 'post_1' } });
  assert.equal(meCalls, before, 'a known scope set must not re-introspect');
});

test('tools/call round trips: request headers, envelope, and the data an agent reads', async (t) => {
  const api = await startApi((call) => {
    if (call.path === '/api/v1/me') return { json: meResponse() };
    if (call.path === '/api/v1/usage') {
      return {
        json: {
          success: true,
          data: { billing: 'plans', balance: { used: 825, total: 2200, left: 1375 }, plan: { id: 'plus' } },
        },
      };
    }
    return { status: 404, json: { success: false, error: { type: 'not_found', message: 'no' } } };
  });
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  const response = await client.request('tools/call', {
    name: 'looptake_get_usage',
    arguments: {},
  });

  assert.equal(response.result.isError, undefined);
  const payload = payloadOf(response);
  assert.equal(payload.data.balance.left, 1375);
  assert.deepEqual(response.result.structuredContent, payload);

  const call = api.received.find((entry) => entry.path.startsWith('/api/v1/usage'));
  assert.equal(call.method, 'GET');
  assert.equal(call.headers.authorization, `Bearer ${TEST_KEY}`);
  assert.match(call.headers['user-agent'], /@looptake\/mcp/);
});

test('a publishing tool refuses without confirm, and nothing is sent', async (t) => {
  const api = await startApi((call) =>
    call.path === '/api/v1/me'
      ? { json: meResponse() }
      : { status: 201, json: { success: true, data: { id: 'post_1', status: 'scheduled' } } },
  );
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  const refused = await client.request('tools/call', {
    name: 'looptake_create_post',
    arguments: { suggestionId: 'gen_1', selectedAccounts: { tiktok: ['acc_1'] } },
  });

  assert.equal(refused.result.isError, true);
  const payload = payloadOf(refused);
  assert.equal(payload.error.type, 'confirmation_required');
  assert.equal(payload.error.source, 'mcp');
  assert.equal(payload.error.wouldDo.endpoint, 'POST /posts');
  assert.deepEqual(payload.error.retryWith, { confirm: true });
  assert.equal(api.received.filter((entry) => entry.path === '/api/v1/posts').length, 0);

  // With consent it goes, and it goes with an idempotency key so a retry cannot double-publish.
  const sent = await client.request('tools/call', {
    name: 'looptake_create_post',
    arguments: { suggestionId: 'gen_1', selectedAccounts: { tiktok: ['acc_1'] }, confirm: true },
  });
  assert.equal(sent.result.isError, undefined);
  assert.equal(payloadOf(sent).data.id, 'post_1');

  const posted = api.received.find((entry) => entry.path === '/api/v1/posts');
  assert.equal(posted.method, 'POST');
  assert.match(posted.headers['idempotency-key'], /^[0-9a-f-]{36}$/);
  assert.deepEqual(posted.body, { suggestionId: 'gen_1', selectedAccounts: { tiktok: ['acc_1'] } });
  assert.ok(!('confirm' in posted.body), 'confirm is ours, not the API\'s');
});

test('an API error becomes a tool error with the type preserved', async (t) => {
  const api = await startApi((call) =>
    call.path === '/api/v1/me'
      ? { json: meResponse() }
      : {
          status: 402,
          json: {
            success: false,
            error: { type: 'usage_limit_reached', message: 'This month cannot cover this render.' },
          },
        },
  );
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  const response = await client.request('tools/call', {
    name: 'looptake_create_studio_render',
    arguments: { format: 'ask-me-anything', prompt: 'Why not a spreadsheet?', confirm: true },
  });

  assert.equal(response.result.isError, true);
  const { error } = payloadOf(response);
  assert.equal(error.type, 'usage_limit_reached');
  assert.equal(error.status, 402);
  assert.equal(error.source, 'api');
  assert.match(error.recover, /own provider keys/);
});

test('bad arguments are refused locally with the same type the API would return', async (t) => {
  const api = await startApi(() => ({ json: meResponse() }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  // A real client lists before it calls, which is where the one GET /me happens. Doing it here
  // means the assertion below is about the calls a bad argument costs and nothing else.
  await client.request('tools/list');
  const afterList = api.received.length;

  const outOfRange = await client.request('tools/call', {
    name: 'looptake_generate_suggestions',
    arguments: { count: 99 },
  });
  assert.equal(outOfRange.result.isError, true);
  assert.equal(payloadOf(outOfRange).error.type, 'invalid_input');

  const wrongFormatField = await client.request('tools/call', {
    name: 'looptake_create_studio_render',
    arguments: { format: 'ask-me-anything', hookVideoUrl: 'https://example.com/a.mp4', confirm: true },
  });
  assert.equal(wrongFormatField.result.isError, true);
  assert.match(payloadOf(wrongFormatField).error.message, /hookVideoUrl/);

  // Neither call reached the API. A bad argument costs a turn, not a rate-limit slot.
  assert.deepEqual(api.received.slice(afterList).map((entry) => entry.path), []);
});

test('protocol faults answer as JSON-RPC errors', async (t) => {
  const api = await startApi(() => ({ json: meResponse() }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => {
    client.close();
    await api.close();
  });

  const early = await client.request('tools/list');
  assert.equal(early.error.code, -32002, 'a request before initialize');

  await client.initialize();

  const unknownMethod = await client.request('resources/list');
  assert.equal(unknownMethod.error.code, -32601);

  const unknownTool = await client.request('tools/call', { name: 'looptake_do_the_thing' });
  assert.equal(unknownTool.error.code, -32602);
  assert.match(unknownTool.error.message, /unknown tool/);

  // A line that is not JSON is a parse error, answered with a null id.
  const parseError = new Promise((done) => {
    const started = Date.now();
    const poll = setInterval(() => {
      const found = client.unsolicited.find((message) => message.error?.code === -32700);
      if (found || Date.now() - started > 5000) {
        clearInterval(poll);
        done(found);
      }
    }, 20);
  });
  client.writeRaw('{not json');
  const parsed = await parseError;
  assert.ok(parsed, 'no parse error response');
  assert.equal(parsed.id, null);

  // A notification is never answered, not even when it is nonsense.
  const before = client.unsolicited.length;
  client.notify('notifications/nothing_in_particular');
  const ping = await client.request('ping');
  assert.deepEqual(ping.result, {});
  assert.equal(client.unsolicited.length, before, 'a notification drew a response');
});

test('shutdown is acknowledged and exit ends the process', async (t) => {
  const api = await startApi(() => ({ json: meResponse() }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => api.close());

  await client.initialize();
  const acknowledged = await client.request('shutdown');
  assert.deepEqual(acknowledged.result, {});

  const afterShutdown = await client.request('tools/list');
  assert.equal(afterShutdown.error.code, -32600);

  client.notify('exit');
  assert.equal(await client.exited, 0);
});

test('closing stdin ends the session, which is how a client normally stops it', async (t) => {
  const api = await startApi(() => ({ json: meResponse() }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url });
  t.after(async () => api.close());

  await client.initialize();
  client.close();
  assert.equal(await client.exited, 0);
});

test('without a key the server still lists tools and explains itself once called', async (t) => {
  const api = await startApi(() => ({ json: meResponse() }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url, LOOPTAKE_API_KEY: '' });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  const { tools } = (await client.request('tools/list')).result;
  assert.ok(tools.length > 40, 'unfiltered when there is no key to introspect');

  const response = await client.request('tools/call', { name: 'looptake_get_me', arguments: {} });
  assert.equal(response.result.isError, true);
  const { error } = payloadOf(response);
  assert.equal(error.type, 'unauthorized');
  assert.match(error.message, /LOOPTAKE_API_KEY/);
  assert.equal(api.received.length, 0, 'nothing was sent without a key');
});

test('a base URL that would put the key on the wire in clear text is refused before anything is sent', async (t) => {
  // A plaintext non-loopback base is refused before any request, so the key is never sent.
  const api = await startApi(() => ({ json: meResponse() }));
  t.after(async () => api.close());

  // The stub is on loopback, which is allowed. `127.0.0.1` swapped for a routable name is not.
  const routable = api.url.replace('127.0.0.1', 'looptake-not-a-real-host.example');
  const client = startClient({ LOOPTAKE_API_BASE: routable });
  t.after(() => client.close());

  await client.initialize();
  const response = await client.request('tools/call', { name: 'looptake_get_me', arguments: {} });

  assert.equal(response.result.isError, true);
  const { error } = payloadOf(response);
  assert.equal(error.source, 'mcp');
  assert.match(error.message, /LOOPTAKE_API_BASE/);
  assert.match(error.message, /clear text/);
  assert.ok(!JSON.stringify(response).includes(TEST_KEY), 'the refusal quoted the key');
  assert.equal(api.received.length, 0, 'a request went out to an unvetted host');

  // Not even the scope introspection, which is the one call this server makes on its own.
  await client.request('tools/list');
  assert.equal(api.received.length, 0, 'tools/list introspected against an unvetted host');
});

test('slashes at the end of an API base are dropped, also from a long run', async () => {
  const { trimSlashes } = await import('../src/client.mjs');
  const { adminBaseFor } = await import('../src/admin.mjs');

  assert.equal(trimSlashes('https://looptake.com/api/v1//'), 'https://looptake.com/api/v1');
  assert.equal(trimSlashes('///'), '');
  assert.equal(adminBaseFor('https://looptake.com/api/v1/'), 'https://looptake.com/api/admin');

  const long = `https://looptake.com${'/'.repeat(100_000)}x`;
  const start = performance.now();
  assert.equal(trimSlashes(long), long);
  assert.ok(performance.now() - start < 1000);
});

test('the loopback and https bases a real deployment uses are still allowed', async () => {
  const { baseUrlProblem } = await import('../src/client.mjs');

  for (const allowed of [
    'https://looptake.com/api/v1',
    'https://staging.looptake.internal/api/v1',
    'http://127.0.0.1:3000/api/v1',
    'http://localhost:8787/api/v1',
    'http://[::1]:3000/api/v1',
    'http://api.localhost/api/v1',
  ]) {
    assert.equal(baseUrlProblem(allowed), null, `${allowed} was refused`);
  }

  for (const refused of ['http://looptake.com/api/v1', 'http://10.0.0.5/api/v1', 'ftp://looptake.com', 'looptake.com/api/v1', '']) {
    assert.ok(baseUrlProblem(refused), `${refused} was allowed`);
  }

  // The escape hatch exists and only opens the plaintext door, not the not-a-URL one.
  assert.equal(baseUrlProblem('http://gateway.internal/api/v1', { allowInsecure: true }), null);
  assert.ok(baseUrlProblem('looptake.com', { allowInsecure: true }));
});

test('LOOPTAKE_WORKSPACE pins every call that accepts a workspace', async (t) => {
  const api = await startApi((call) =>
    call.path === '/api/v1/me' ? { json: meResponse() } : { json: { success: true, data: [] } },
  );
  const client = startClient({ LOOPTAKE_API_BASE: api.url, LOOPTAKE_WORKSPACE: 'b5f12293-97d5-46bb-bc80-1f34827f3728' });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  await client.request('tools/call', { name: 'looptake_list_generations', arguments: {} });
  assert.ok(
    api.received.some((entry) => entry.path.includes('workspaceId=b5f12293-97d5-46bb-bc80-1f34827f3728')),
    'the pin was not applied',
  );

  await client.request('tools/call', {
    name: 'looptake_list_generations',
    arguments: { workspaceId: 'fbf0bf87-7d59-4cbb-bd11-65aad9699f2c' },
  });
  assert.ok(
    api.received.some((entry) => entry.path.includes('workspaceId=fbf0bf87-7d59-4cbb-bd11-65aad9699f2c')),
    'an explicit workspace must win',
  );
});

test('the committed registry copy matches the source it was generated from', async (t) => {
  const source = resolve(PACKAGE_ROOT, '..', '..', 'apps', 'web', 'src', 'data', 'api-spec.ts');
  if (!existsSync(source)) {
    // The published package has no repository around it. Nothing to drift against.
    t.skip('registry source not present');
    return;
  }

  const check = spawn(process.execPath, [join(PACKAGE_ROOT, 'scripts', 'generate-registry.mjs'), '--check'], {
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  let stderr = '';
  check.stderr.setEncoding('utf8');
  check.stderr.on('data', (chunk) => {
    stderr += chunk;
  });
  const code = await new Promise((done) => check.on('exit', done));
  assert.equal(code, 0, `src/registry.gen.mjs is stale: ${stderr}`);
});

test('the tool table accounts for every published endpoint', async () => {
  /*
    Every published endpoint has a tool or a written reason in `MCP_UNTOOLED`, checked exactly in
    both directions: a new endpoint fails until one is added, and a tool for a listed endpoint
    fails until its row is removed.
  */
  const { ENDPOINTS, MCP_TOOLS, MCP_UNTOOLED } = await import('../src/registry.gen.mjs');

  // Guard: both lists must be non-empty, or the comparisons below prove nothing.
  assert.ok(ENDPOINTS.length >= 60, `only ${ENDPOINTS.length} endpoints; the registry read wrong`);
  assert.ok(MCP_TOOLS.length >= 40, `only ${MCP_TOOLS.length} tools; the registry read wrong`);

  const tooled = new Set(MCP_TOOLS.flatMap((tool) => tool.endpoints));
  const untooled = ENDPOINTS.filter((endpoint) => !tooled.has(endpoint.id)).map((e) => e.id);
  const ledger = MCP_UNTOOLED.map((row) => row.endpoint);

  assert.deepEqual(
    untooled.slice().sort(),
    ledger.slice().sort(),
    'MCP_UNTOOLED and the endpoints no tool names have parted. An endpoint missing from the ' +
      'ledger is an operation an agent cannot perform and nobody decided that; a ledger row with ' +
      'a tool is a reason that has outlived itself.',
  );

  // A row with no reason is a row that says nothing, which is the state the whole surface was in.
  for (const row of MCP_UNTOOLED) {
    assert.ok(
      typeof row.why === 'string' && row.why.trim().length >= 40,
      `MCP_UNTOOLED row for ${row.endpoint} carries no reason`,
    );
  }

  // Every tool names an endpoint that exists. The other direction of the same reconciliation.
  const byId = new Set(ENDPOINTS.map((endpoint) => endpoint.id));
  for (const tool of MCP_TOOLS) {
    for (const id of tool.endpoints) {
      assert.ok(byId.has(id), `${tool.name} names endpoint ${id}, which is not published`);
    }
  }

  // The draft release tool, named explicitly.
  const publish = MCP_TOOLS.find((tool) => tool.endpoints.includes('post-post-publish'));
  assert.ok(publish, 'no tool releases a held draft, so an agent can save a post it cannot send');
  assert.equal(publish.confirm, 'publish', 'releasing a draft sends it and must ask first');
  assert.equal(publish.reachesAudience, true);
});

test('--admin lists only admin tools and sends PUT to the admin base', async (t) => {
  const api = await startApi(() => ({ json: { success: true, data: { ok: true } } }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url }, ['--admin']);
  t.after(async () => {
    client.close();
    await api.close();
  });

  const init = await client.initialize();
  assert.match(init.result.instructions, /admin/);
  const { tools } = (await client.request('tools/list')).result;
  assert.equal(tools.length, 16);
  assert.ok(tools.every((tool) => tool.name.startsWith('looptake_admin_')));
  assert.equal(tools.find((tool) => tool.name === 'looptake_admin_set_flag').inputSchema.properties.value.type, undefined);

  const response = await client.request('tools/call', {
    name: 'looptake_admin_set_flag',
    arguments: { key: 'new-editor', value: { rollout: 0.5 }, reason: 'beta' },
  });
  assert.equal(response.result.isError, undefined, JSON.stringify(response.result));
  assert.deepEqual(payloadOf(response).data, { ok: true });

  // No scope introspection in admin mode, and every request went to /api/admin.
  assert.equal(api.received.length, 1);
  const [call] = api.received;
  assert.equal(call.method, 'PUT');
  assert.equal(call.path, '/api/admin/flags/new-editor');
  assert.deepEqual(call.body, { value: { rollout: 0.5 }, reason: 'beta' });
  assert.equal(call.headers.authorization, `Bearer ${TEST_KEY}`);

  const user = await client.request('tools/call', { name: 'looptake_get_me', arguments: {} });
  assert.ok(user.error, 'user tools do not exist in admin mode');
});

test('admin mode honours LOOPTAKE_ADMIN_API_BASE, LOOPTAKE_READ_ONLY and confirm', async (t) => {
  const api = await startApi(() => ({ json: { success: true, data: [] } }));
  const base = api.url.replace('/api/v1', '/ops');
  const client = startClient({ LOOPTAKE_MCP_ADMIN: '1', LOOPTAKE_ADMIN_API_BASE: base, LOOPTAKE_READ_ONLY: '1' });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  const { tools } = (await client.request('tools/list')).result;
  assert.ok(tools.length > 0);
  assert.ok(tools.every((tool) => tool.annotations.readOnlyHint), 'read-only lists GET tools only');

  const listed = await client.request('tools/call', {
    name: 'looptake_admin_list_jobs',
    arguments: { status: 'dead', limit: 5 },
  });
  assert.equal(listed.result.isError, undefined);
  assert.equal(api.received[0].path, '/ops/jobs?status=dead&limit=5');

  const refused = await client.request('tools/call', {
    name: 'looptake_admin_cancel_job',
    arguments: { id: 'job_1', confirm: true },
  });
  assert.equal(refused.result.isError, true);
  assert.equal(payloadOf(refused).error.type, 'forbidden_scope');
  assert.equal(api.received.length, 1, 'nothing else was sent');
});

test('an admin tool with confirm refuses without it', async (t) => {
  const api = await startApi(() => ({ json: { success: true, data: {} } }));
  const client = startClient({ LOOPTAKE_API_BASE: api.url, LOOPTAKE_MCP_ADMIN: 'true' });
  t.after(async () => {
    client.close();
    await api.close();
  });

  await client.initialize();
  const refused = await client.request('tools/call', {
    name: 'looptake_admin_set_plan',
    arguments: { id: 'team_1', plan: 'enterprise', reason: 'Contract 12' },
  });
  assert.equal(payloadOf(refused).error.type, 'confirmation_required');
  assert.equal(api.received.length, 0);
});

test('registry.json is in sync and well-formed', async () => {
  const registry = JSON.parse(readFileSync(join(PACKAGE_ROOT, 'src', 'registry.json'), 'utf8'));
  const { hostedRegistry } = await import('../src/hosted.mjs');
  assert.deepEqual(registry, JSON.parse(JSON.stringify(hostedRegistry())), 'run node scripts/generate-registry.mjs');

  assert.equal(registry.protocolVersion, '2025-06-18');
  assert.ok(registry.instructions.length > 100);
  assert.ok(registry.adminInstructions.length > 20);
  assert.ok(!/LOOPTAKE_API_KEY|environment/.test(registry.instructions), 'hosted text has no env advice');
  assert.ok(registry.tools.length >= 40);
  assert.equal(registry.adminTools.length, 16);

  const methods = new Set(['GET', 'POST', 'PATCH', 'PUT', 'DELETE']);
  const names = new Set();
  for (const tool of [...registry.tools, ...registry.adminTools]) {
    assert.ok(!names.has(tool.name), `${tool.name} is listed twice`);
    names.add(tool.name);
    assert.equal(tool.inputSchema.type, 'object', tool.name);
    assert.equal(typeof tool.description, 'string');
    assert.ok([null, 'publish', 'spend', 'destructive'].includes(tool.confirm), tool.name);
    if (tool.confirm) assert.ok(tool.inputSchema.properties.confirm, `${tool.name} has no confirm field`);
    assert.ok(tool.routes.length >= 1, `${tool.name} has no route`);
    for (const route of tool.routes) {
      assert.ok(route.path.startsWith('/'), `${tool.name}: ${route.path}`);
      assert.ok(methods.has(route.method), `${tool.name}: ${route.method}`);
      assert.equal(tool.readOnly, route.method === 'GET', tool.name);
      for (const param of route.pathParams) assert.ok(route.path.includes(`{${param}}`), `${tool.name}: ${param}`);
      for (const field of [...route.pathParams, ...route.query, ...(route.body ?? [])]) {
        assert.ok(tool.inputSchema.properties[field], `${tool.name}: ${field} not in the schema`);
      }
      assert.equal(typeof route.idempotent, 'boolean');
      assert.equal(typeof route.status, 'number');
      assert.equal(route.when === null, tool.selector === null, tool.name);
    }
    if (tool.selector) {
      const values = tool.inputSchema.properties[tool.selector].enum;
      assert.deepEqual(tool.routes.map((route) => route.when).sort(), [...values].sort(), tool.name);
    } else {
      assert.equal(tool.routes.length, 1, tool.name);
    }
  }
  for (const tool of registry.adminTools) assert.equal(tool.scope, 'admin');
});

test('server.json names this package and the hosted endpoint, within the registry limits', () => {
  const server = JSON.parse(readFileSync(join(PACKAGE_ROOT, 'server.json'), 'utf8'));
  const pkg = JSON.parse(readFileSync(join(PACKAGE_ROOT, 'package.json'), 'utf8'));
  // The registry checks `mcpName` against the server name before it lists the npm package.
  assert.equal(server.name, pkg.mcpName);
  assert.match(server.name, /^[a-zA-Z0-9.-]+\/[a-zA-Z0-9._-]+$/);
  assert.ok(server.description.length >= 1 && server.description.length <= 100, server.description);
  assert.equal(server.version, pkg.version);
  assert.deepEqual(server.remotes, [{ type: 'streamable-http', url: 'https://looptake.com/mcp' }]);
  const [npm] = server.packages;
  assert.equal(npm.registryType, 'npm');
  assert.equal(npm.identifier, pkg.name);
  assert.equal(npm.version, pkg.version);
  assert.deepEqual(npm.transport, { type: 'stdio' });
  const key = npm.environmentVariables.find((variable) => variable.name === 'LOOPTAKE_API_KEY');
  assert.equal(key?.isSecret, true);
});

test('tools that only read are hinted read-only, even when they POST', () => {
  const registry = JSON.parse(readFileSync(join(PACKAGE_ROOT, 'src', 'registry.json'), 'utf8'));
  const byName = new Map(registry.tools.map((tool) => [tool.name, tool]));
  for (const name of ['looptake_quote_model', 'looptake_preview_post', 'looptake_advise_models', 'looptake_compose_prompt']) {
    assert.equal(byName.get(name)?.annotations.readOnlyHint, true, name);
  }
  // It saves the look it reads, so it writes.
  assert.equal(byName.get('looptake_look_from_image')?.annotations.readOnlyHint, false);
  for (const tool of registry.tools) {
    if (/^looptake_(delete|cancel|archive|reset|clear)_/.test(tool.name)) {
      assert.equal(tool.annotations.destructiveHint, true, tool.name);
    }
    if (tool.annotations.readOnlyHint) assert.equal(tool.annotations.destructiveHint, false, tool.name);
  }
});
