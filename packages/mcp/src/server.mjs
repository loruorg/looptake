/**
 * The MCP server: lifecycle, tool dispatch, and mapping API errors onto tool errors.
 *
 * The API key comes only from `LOOPTAKE_API_KEY`; no tool accepts it and no error echoes it, since
 * transcripts get logged and shared. Protocol faults are JSON-RPC errors; API failures are tool
 * results with the API's `error.type` preserved exactly.
 */
import { readFileSync } from 'node:fs';
import {
  API_BASE,
  API_KEY_PREFIX,
  POLL_TARGETS,
  TERMINAL_STATUSES,
  errorSpecFor,
} from './registry.mjs';
import { ApiError, baseUrlProblem, createClient } from './client.mjs';
import { TOOLS, toolDescriptor } from './tools.mjs';
import { ADMIN_TOOLS, adminBaseFor } from './admin.mjs';
import { ADMIN_INSTRUCTIONS, INSTRUCTIONS } from './instructions.mjs';
import {
  ERROR_CODES,
  classify,
  createStdioTransport,
  failure,
  result,
} from './protocol.mjs';

const PACKAGE = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));

/**
 * Protocol versions this server speaks, newest first. The client's version is echoed if listed,
 * else the newest is offered.
 */
export const SUPPORTED_PROTOCOL_VERSIONS = Object.freeze(['2025-11-25', '2025-06-18', '2025-03-26', '2024-11-05']);
export const LATEST_PROTOCOL_VERSION = SUPPORTED_PROTOCOL_VERSIONS[0];

/**
 * The revision with no `initialize` and no session: each request names it in `params._meta`. A
 * client of both eras asks `server/discover` first.
 */
export const STATELESS_VERSION = '2026-07-28';
const META_VERSION = 'io.modelcontextprotocol/protocolVersion';
const META_SERVER = 'io.modelcontextprotocol/serverInfo';
const UNSUPPORTED_VERSION = -32022;
/** How long a client may keep a list. */
const LIST_TTL_MS = 3_600_000;

/** `structuredContent` on a tool result was added in this revision. Older clients get the text. */
const STRUCTURED_CONTENT_SINCE = '2025-06-18';

const SERVER_INFO = Object.freeze({ name: PACKAGE.name, title: 'Looptake', version: PACKAGE.version });

/** `data`, plus the parts of the response an agent has to act on. */
function successPayload({ status, data, pagination, rateLimit }, endpoint) {
  /** @type {Record<string, unknown>} */
  const payload = { data };
  if (pagination) payload.pagination = pagination;

  if (status === 202 || endpoint.status === 202) {
    const target = POLL_TARGETS[endpoint.id];
    payload.accepted = {
      note: 'Queued, not finished. Poll until the status is terminal.',
      ...(target
        ? {
            pollWith: target.tool,
            terminalStatuses: target.terminal ? [...TERMINAL_STATUSES[target.terminal]] : undefined,
          }
        : {}),
    };
  }

  // A rate-limit reading on every response is noise an agent has to skip past on every call. One
  // that appears when the budget is nearly gone is a signal it can act on: slow down, or batch.
  const { limit, remaining } = rateLimit ?? {};
  if (typeof remaining === 'number' && typeof limit === 'number' && remaining <= Math.max(1, Math.floor(limit * 0.2))) {
    payload.rateLimit = rateLimit;
  }

  return payload;
}

/**
 * An error payload with the API's `type` at the top level. `recover` is the registry's advice for
 * that type; `source` is `api`, `transport` or `mcp` (refused before the call).
 */
function errorPayload({ type, message, status = null, retryAfterSeconds = null, source = 'api', ...rest }) {
  const spec = errorSpecFor(type);
  return {
    error: {
      type,
      message,
      ...(status === null ? {} : { status }),
      ...(retryAfterSeconds === null ? {} : { retryAfterSeconds }),
      source,
      ...(spec ? { recover: spec.recover } : {}),
      ...rest,
    },
  };
}

/**
 * Creates the server. Env, streams and the HTTP client are injected, for tests.
 *
 * @param {object} options
 * @param {Record<string, string | undefined>} options.env
 * @param {NodeJS.WritableStream} options.stderr
 * @param {ReturnType<typeof createClient>} [options.client] injected by the tests
 */
export function createServer({ env, stderr, client: injectedClient } = {}) {
  const environment = env ?? process.env;
  const log = (line) => stderr?.write(`[looptake-mcp] ${line}\n`);

  const flag = (value) => !['', '0', 'false', undefined].includes(value);
  // Admin mode: only the admin tools, sent to the admin base.
  const admin = flag(environment.LOOPTAKE_MCP_ADMIN);
  const tools = admin ? ADMIN_TOOLS : TOOLS;
  const toolsByName = new Map(tools.map((tool) => [tool.name, tool]));
  const instructions = admin ? ADMIN_INSTRUCTIONS : INSTRUCTIONS;

  const apiKey = environment.LOOPTAKE_API_KEY ?? '';
  const baseVar = admin ? 'LOOPTAKE_ADMIN_API_BASE' : 'LOOPTAKE_API_BASE';
  const baseUrl = admin
    ? (environment.LOOPTAKE_ADMIN_API_BASE ?? adminBaseFor(environment.LOOPTAKE_API_BASE ?? API_BASE))
    : (environment.LOOPTAKE_API_BASE ?? API_BASE);
  const defaultWorkspaceId = admin ? null : (environment.LOOPTAKE_WORKSPACE ?? null);
  // A hard read-only switch, for handing an agent a key that can write while deciding it may not.
  // Cheaper than issuing a second key, and it fails closed: anything but "0"/"false"/"" locks.
  const readOnly = flag(environment.LOOPTAKE_READ_ONLY);

  // Check `LOOPTAKE_API_BASE` before building a client, so the key is never sent to a refused host.
  const allowInsecure = flag(environment.LOOPTAKE_ALLOW_INSECURE_HTTP);
  const baseProblem = baseUrlProblem(baseUrl, { allowInsecure });

  const client =
    injectedClient ??
    (baseProblem
      ? null
      : createClient({
          apiKey,
          baseUrl,
          userAgent: `${PACKAGE.name}/${PACKAGE.version}`,
          timeoutMs: Number(environment.LOOPTAKE_TIMEOUT_MS ?? 60_000),
        }));

  const state = {
    initialized: false,
    shuttingDown: false,
    protocolVersion: LATEST_PROTOCOL_VERSION,
    clientInfo: null,
    /** @type {string[] | null} the key's scopes, once introspected. null means "not known yet". */
    scopes: null,
    /** How many times introspection has failed. Observability only; it never gates anything. */
    scopeIntrospectionFailures: 0,
  };

  if (!apiKey) {
    log('LOOPTAKE_API_KEY is not set. Tools are listed but every call will return unauthorized.');
  } else if (!apiKey.startsWith(API_KEY_PREFIX) && !apiKey.startsWith('lt_test_')) {
    log(`LOOPTAKE_API_KEY does not look like a key (expected ${API_KEY_PREFIX}… or lt_test_…).`);
  }
  if (admin) log(`Admin mode: admin tools only, sent to ${baseUrl}.`);
  if (defaultWorkspaceId) log(`Pinned to workspace ${defaultWorkspaceId}.`);
  if (readOnly) log('LOOPTAKE_READ_ONLY is set: only read tools are registered.');
  if (baseProblem) {
    log(`${baseVar} is refused: ${baseProblem}. No request will be made and the key stays here.`);
  }

  /**
   * The scopes this key carries, read from GET /me. Tools the key cannot call are not listed.
   * If introspection fails, every tool is listed and the API refuses instead.
   *
   * Failures are not cached (the next call retries); concurrent callers share one request.
   *
   * @type {Promise<string[] | null> | null}
   */
  let scopesInFlight = null;

  async function keyScopes() {
    if (state.scopes) return state.scopes;
    // Admin tools all need `admin`; the admin API refuses keys without it.
    if (admin || !apiKey || baseProblem) return null;
    if (scopesInFlight) return scopesInFlight;

    scopesInFlight = (async () => {
      try {
        const response = await client.request({ method: 'GET', path: '/me' });
        const scopes = response?.data?.key?.scopes;
        state.scopes = Array.isArray(scopes) ? scopes : null;
      } catch (cause) {
        state.scopes = null;
        state.scopeIntrospectionFailures += 1;
        log(`could not introspect the key (${cause?.type ?? 'error'}): listing every tool.`);
      } finally {
        scopesInFlight = null;
      }
      return state.scopes;
    })();

    return scopesInFlight;
  }

  /** Whether a key carrying `scopes` may call `tool`. `null` scopes means "not known". */
  function permits(scopes, tool) {
    if (!scopes) return true;
    return tool.scope === 'any' || scopes.includes(tool.scope);
  }

  async function visibleTools() {
    const scopes = await keyScopes();
    return tools.filter((tool) => {
      if (readOnly && tool.method !== 'GET') return false;
      return permits(scopes, tool);
    });
  }

  /** Wraps a payload as an MCP tool result. */
  function toolResult(payload, { isError = false } = {}) {
    const content = [{ type: 'text', text: JSON.stringify(payload, null, 2) }];
    const response = { content };
    if (isError) response.isError = true;
    // Only for clients that asked for a revision that defines it; older ones would be handed a
    // field their schema does not allow.
    if (state.protocolVersion >= STRUCTURED_CONTENT_SINCE) response.structuredContent = payload;
    return response;
  }

  /** @param {object} params `tools/call` params */
  async function callTool(params) {
    const name = params?.name;
    const tool = typeof name === 'string' ? (toolsByName.get(name) ?? null) : null;
    if (!tool) {
      // Unknown tool is a fault in the conversation, not a fact about the world: the client asked
      // for something that was never advertised, so it is a JSON-RPC error rather than a result.
      throw failure(null, ERROR_CODES.INVALID_PARAMS, `unknown tool: ${String(name)}`, {
        available: tools.map((t) => t.name),
      });
    }

    if (baseProblem) {
      // Before the key check, because this refusal is about the destination and holds whether or
      // not a key is set. Nothing has been sent and nothing will be.
      return toolResult(
        errorPayload({
          type: 'invalid_input',
          source: 'mcp',
          message: `Refused: ${baseVar} is ${baseProblem}. Nothing was sent, and the API key was never attached to a request. The operator has to point ${baseVar} at an https URL; this cannot be fixed from a tool argument.`,
        }),
        { isError: true },
      );
    }

    if (readOnly && tool.method !== 'GET') {
      return toolResult(
        errorPayload({
          type: 'forbidden_scope',
          source: 'mcp',
          message: `This server runs with LOOPTAKE_READ_ONLY set, so ${tool.name} is not available. Ask the operator to unset it.`,
        }),
        { isError: true },
      );
    }

    if (!apiKey) {
      return toolResult(
        errorPayload({
          type: 'unauthorized',
          source: 'mcp',
          message:
            'LOOPTAKE_API_KEY is not set in this server\'s environment. The operator has to set it; it cannot be passed as a tool argument.',
        }),
        { isError: true },
      );
    }

    // The `tools/list` scope rule, enforced on `tools/call` too, since a tool can be called by name.
    // Checked before `prepare`. Unknown scopes permit, and the API refuses instead.
    const scopes = await keyScopes();
    if (!permits(scopes, tool)) {
      return toolResult(
        errorPayload({
          type: 'forbidden_scope',
          source: 'mcp',
          message: `Refused: ${tool.name} needs the \`${tool.scope}\` scope and this key does not carry it, so it is not in your tool list. Nothing was sent. Scopes cannot be added to an existing key — the operator has to issue a new one.`,
          requiredScope: tool.scope,
          keyScopes: scopes,
        }),
        { isError: true },
      );
    }

    const plan = tool.prepare(params?.arguments ?? {}, { defaultWorkspaceId });

    if (plan.kind === 'invalid') {
      // The same type the API would have returned for the same body, decided one round trip and
      // one rate-limit slot earlier.
      return toolResult(
        errorPayload({
          type: 'invalid_input',
          source: 'mcp',
          message: plan.problems.join(' '),
          problems: plan.problems,
        }),
        { isError: true },
      );
    }

    if (plan.kind === 'unconfirmed') {
      return toolResult(
        errorPayload({
          type: 'confirmation_required',
          source: 'mcp',
          message: `Refused: ${tool.name} would call ${plan.endpoint.method} ${plan.endpoint.path}, and that is irreversible. Nothing has been sent. Show the person you are working for exactly what this call would do, and only if they agree, call it again with confirm: true.`,
          wouldDo: {
            endpoint: `${plan.endpoint.method} ${plan.endpoint.path}`,
            summary: plan.endpoint.summary,
            ...(plan.endpoint.usage ? { usesThePlan: plan.endpoint.usage } : {}),
          },
          retryWith: { confirm: true },
        }),
        { isError: true },
      );
    }

    try {
      const response = await client.request(plan.request);
      return toolResult(successPayload(response, plan.endpoint));
    } catch (cause) {
      if (cause instanceof ApiError) {
        return toolResult(
          errorPayload({
            type: cause.type,
            message: cause.message,
            status: cause.status,
            retryAfterSeconds: cause.retryAfterSeconds,
            source: cause.source,
          }),
          { isError: true },
        );
      }
      // A bug in this package: a tool error for the agent, a stack on stderr for the operator.
      log(`unhandled failure in ${tool.name}: ${cause?.stack ?? cause}`);
      return toolResult(
        errorPayload({
          type: 'internal_error',
          source: 'mcp',
          message: `The MCP server failed while calling ${tool.name}: ${cause?.message ?? 'unknown error'}`,
        }),
        { isError: true },
      );
    }
  }

  /** One request of the revision without `initialize`. */
  async function handleStateless({ id, method, params }, revision) {
    if (revision !== STATELESS_VERSION) {
      const supported = [STATELESS_VERSION, ...SUPPORTED_PROTOCOL_VERSIONS];
      throw failure(id, UNSUPPORTED_VERSION, `This server speaks MCP ${supported.join(', ')}.`, { supported, requested: revision });
    }
    const complete = (value) => ({ resultType: 'complete', ...value, _meta: { [META_SERVER]: SERVER_INFO } });
    switch (method) {
      case 'server/discover':
        return complete({
          supportedVersions: [STATELESS_VERSION],
          capabilities: { tools: {} },
          instructions,
          ttlMs: LIST_TTL_MS,
          cacheScope: 'public',
        });
      case 'tools/list':
        // The list follows the scopes of the key.
        return complete({ tools: (await visibleTools()).map(toolDescriptor), ttlMs: LIST_TTL_MS, cacheScope: 'private' });
      case 'tools/call':
        return complete(await callTool(params));
      default:
        throw failure(id, ERROR_CODES.METHOD_NOT_FOUND, `unknown method: ${method}`);
    }
  }

  /**
   * Handles one request and returns its JSON-RPC result value.
   *
   * Throws a ready-made JSON-RPC error object (from `failure`) when the fault is protocol-level.
   */
  async function handleRequest(message) {
    const { method, params } = message;

    const revision = params?._meta?.[META_VERSION];
    if (revision !== undefined) return handleStateless(message, revision);

    if (method === 'initialize') {
      const asked = params?.protocolVersion;
      state.protocolVersion = SUPPORTED_PROTOCOL_VERSIONS.includes(asked) ? asked : LATEST_PROTOCOL_VERSION;
      state.clientInfo = params?.clientInfo ?? null;
      state.initialized = true;
      return {
        protocolVersion: state.protocolVersion,
        // Tools only. No resources, no prompts, no sampling: this server is one surface, and
        // declaring a capability it does not implement is how a client ends up calling one.
        capabilities: { tools: {} },
        serverInfo: SERVER_INFO,
        instructions,
      };
    }

    if (method === 'ping') return {};

    if (!state.initialized) {
      throw failure(
        message.id,
        ERROR_CODES.SERVER_NOT_INITIALIZED,
        `received ${method} before initialize`,
      );
    }

    if (state.shuttingDown) {
      throw failure(message.id, ERROR_CODES.INVALID_REQUEST, `received ${method} after shutdown`);
    }

    switch (method) {
      case 'tools/list': {
        // No cursor: forty-three tools is one page, and paginating a list this size would add a
        // round trip to every session to save nothing.
        const tools = await visibleTools();
        return { tools: tools.map(toolDescriptor) };
      }
      case 'tools/call':
        return await callTool(params);
      case 'shutdown':
        // LSP-shaped shutdown: acknowledge, refuse further work, and wait for `exit` or for the
        // client to close stdin — which is how an MCP stdio client normally ends a session.
        state.shuttingDown = true;
        return {};
      default:
        throw failure(message.id, ERROR_CODES.METHOD_NOT_FOUND, `unknown method: ${method}`);
    }
  }

  return {
    state,
    handleRequest,
    visibleTools,
    instructions,
  };
}

/**
 * Runs the server over stdio until the client goes away.
 *
 * @param {object} [options]
 * @param {NodeJS.ReadableStream} [options.stdin]
 * @param {NodeJS.WritableStream} [options.stdout]
 * @param {NodeJS.WritableStream} [options.stderr]
 * @param {Record<string, string | undefined>} [options.env]
 * @param {(code: number) => void} [options.exit]
 */
export function runStdioServer({
  stdin = process.stdin,
  stdout = process.stdout,
  stderr = process.stderr,
  env = process.env,
  exit = (code) => process.exit(code),
} = {}) {
  const server = createServer({ env, stderr });
  let exiting = false;

  const transport = createStdioTransport({
    input: stdin,
    output: stdout,
    onParseError(reason) {
      // An unparseable line has no id, so the response id is null (JSON-RPC 2.0).
      transport.send(failure(null, ERROR_CODES.PARSE_ERROR, `could not parse message: ${reason}`));
    },
    onMessage(value) {
      dispatch(value);
    },
    onEnd() {
      // The client closing stdin is the ordinary end of an MCP stdio session.
      finish();
    },
  });

  function finish() {
    if (exiting) return;
    exiting = true;
    transport.close();
    exit(0);
  }

  // A client that dies mid-session leaves us writing into a closed pipe. That is the end of the
  // session, not a crash: an unhandled EPIPE would print a stack trace into whatever log the
  // client is still holding open.
  stdout.on('error', (cause) => {
    if (cause?.code === 'EPIPE') finish();
    else stderr.write(`[looptake-mcp] stdout error: ${cause?.message ?? cause}\n`);
  });

  function dispatch(value) {
    const classified = classify(value);

    if (classified.kind === 'response') return; // this server sends no requests
    if (classified.kind === 'invalid') {
      transport.send(failure(classified.id ?? null, ERROR_CODES.INVALID_REQUEST, classified.reason));
      return;
    }

    if (classified.kind === 'notification') {
      const { method } = classified.message;
      // `exit` is the second half of the shutdown handshake. Everything else — initialized,
      // cancelled, progress — is acknowledged by doing nothing, which is what a notification is.
      if (method === 'exit') finish();
      return;
    }

    const { message } = classified;
    // Requests are handled concurrently and answered out of order, which JSON-RPC allows and
    // which matters here: one tool call waiting on a render must not hold up a ping.
    server
      .handleRequest(message)
      .then((value) => transport.send(result(message.id, value)))
      .catch((cause) => {
        if (cause && typeof cause === 'object' && 'jsonrpc' in cause) {
          transport.send({ ...cause, id: message.id });
          return;
        }
        stderr.write(`[looptake-mcp] ${cause?.stack ?? cause}\n`);
        transport.send(
          failure(message.id, ERROR_CODES.INTERNAL_ERROR, cause?.message ?? 'internal error'),
        );
      });
  }

  for (const signal of ['SIGINT', 'SIGTERM']) {
    process.on(signal, () => finish());
  }

  return { server, transport };
}

/** The CLI entry point. `--help` and `--version` answer on stdout; the server never does. */
export function main(argv = process.argv.slice(2)) {
  if (argv.includes('--version') || argv.includes('-v')) {
    process.stdout.write(`${PACKAGE.version}\n`);
    return;
  }
  if (argv.includes('--help') || argv.includes('-h')) {
    process.stdout.write(
      [
        `${PACKAGE.name} ${PACKAGE.version} — the Looptake API as MCP tools.`,
        '',
        'Speaks the Model Context Protocol over stdio. It is started by an MCP client, not by a',
        'person: run it from a client config rather than a shell.',
        '',
        'Options:',
        '  --admin              admin tools only (same as LOOPTAKE_MCP_ADMIN=1). Needs a key with the admin scope.',
        '',
        'Environment:',
        '  LOOPTAKE_API_KEY     required. lt_live_… or lt_test_…. Never passed as a tool argument.',
        `  LOOPTAKE_API_BASE    default ${API_BASE}`,
        '  LOOPTAKE_WORKSPACE   pins every call to one workspace id',
        '  LOOPTAKE_READ_ONLY   set to register only the read tools',
        '  LOOPTAKE_TIMEOUT_MS  per-request timeout, default 60000',
        '  LOOPTAKE_MCP_ADMIN   set to serve the admin tools only',
        '  LOOPTAKE_ADMIN_API_BASE  admin base, default the API base with /v1 replaced by /admin',
        '',
        `Docs: https://looptake.com/developers/docs/mcp`,
        '',
      ].join('\n'),
    );
    return;
  }
  const env = argv.includes('--admin') ? { ...process.env, LOOPTAKE_MCP_ADMIN: '1' } : process.env;
  runStdioServer({ env });
}
