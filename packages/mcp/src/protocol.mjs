/**
 * JSON-RPC 2.0 over newline-delimited stdio, by hand so the package has no dependencies.
 *
 * MCP's stdio transport is one JSON message per line, with no `Content-Length` headers.
 * `JSON.stringify` escapes newlines, so a message never contains one. Stdout carries protocol only;
 * everything human goes to stderr.
 */

export const JSONRPC_VERSION = '2.0';

/**
 * The standard codes, plus `SERVER_NOT_INITIALIZED` (-32002, from LSP) for a request that arrives
 * before `initialize`.
 */
export const ERROR_CODES = Object.freeze({
  PARSE_ERROR: -32700,
  INVALID_REQUEST: -32600,
  METHOD_NOT_FOUND: -32601,
  INVALID_PARAMS: -32602,
  INTERNAL_ERROR: -32603,
  SERVER_NOT_INITIALIZED: -32002,
});

/**
 * Maximum size of one message (8 MiB), so a client that never sends a newline cannot exhaust
 * memory.
 */
const MAX_MESSAGE_BYTES = 8 * 1024 * 1024;

/** @param {unknown} id */
function isValidId(id) {
  return typeof id === 'string' || typeof id === 'number' || id === null;
}

/** A JSON-RPC success response. */
export function result(id, value) {
  return { jsonrpc: JSONRPC_VERSION, id, result: value };
}

/** A JSON-RPC error response. `data` is optional and carries whatever helps the caller. */
export function failure(id, code, message, data) {
  const error = { code, message };
  if (data !== undefined) error.data = data;
  return { jsonrpc: JSONRPC_VERSION, id, error };
}

/**
 * Classifies one parsed value as a request, a notification (no `id`, never answered), or malformed.
 */
export function classify(message) {
  if (message === null || typeof message !== 'object' || Array.isArray(message)) {
    return { kind: 'invalid', reason: 'a JSON-RPC message must be an object' };
  }
  if (message.jsonrpc !== JSONRPC_VERSION) {
    return { kind: 'invalid', reason: `jsonrpc must be "${JSONRPC_VERSION}"`, id: isValidId(message.id) ? message.id : null };
  }
  if (typeof message.method !== 'string') {
    // A response, not a request. This server issues no requests, so nothing here is expecting one.
    if ('result' in message || 'error' in message) return { kind: 'response' };
    return { kind: 'invalid', reason: 'method must be a string', id: isValidId(message.id) ? message.id : null };
  }
  if (!('id' in message) || message.id === undefined) return { kind: 'notification', message };
  if (!isValidId(message.id)) {
    return { kind: 'invalid', reason: 'id must be a string, a number or null', id: null };
  }
  return { kind: 'request', message };
}

/**
 * Reads newline-delimited JSON off a stream and writes it back.
 *
 * @param {object} options
 * @param {NodeJS.ReadableStream} options.input
 * @param {NodeJS.WritableStream} options.output
 * @param {(value: unknown) => void} options.onMessage one parsed JSON value per line
 * @param {(reason: string) => void} options.onParseError a line that was not JSON
 * @param {() => void} [options.onEnd] the peer closed the stream: the stdio shutdown signal
 */
export function createStdioTransport({ input, output, onMessage, onParseError, onEnd }) {
  let buffer = '';
  let closed = false;

  input.setEncoding('utf8');

  input.on('data', (chunk) => {
    buffer += chunk;

    if (buffer.length > MAX_MESSAGE_BYTES) {
      buffer = '';
      onParseError(`message exceeded ${MAX_MESSAGE_BYTES} bytes and was discarded`);
      return;
    }

    let newline = buffer.indexOf('\n');
    while (newline !== -1) {
      const line = buffer.slice(0, newline).trim();
      buffer = buffer.slice(newline + 1);
      if (line.length > 0) {
        try {
          onMessage(JSON.parse(line));
        } catch (cause) {
          onParseError(cause?.message ?? 'invalid JSON');
        }
      }
      newline = buffer.indexOf('\n');
    }
  });

  input.on('end', () => onEnd?.());
  input.on('close', () => onEnd?.());

  return {
    /** Writes one message. Serialisation failures are reported, never thrown into the loop. */
    send(message, callback) {
      if (closed) return;
      let line;
      try {
        line = `${JSON.stringify(message)}\n`;
      } catch (cause) {
        line = `${JSON.stringify(failure(message?.id ?? null, ERROR_CODES.INTERNAL_ERROR, `response was not serialisable: ${cause?.message}`))}\n`;
      }
      output.write(line, callback);
    },
    close() {
      closed = true;
    },
  };
}
