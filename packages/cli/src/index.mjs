/**
 * The programmatic surface, for anything in this repo that wants the CLI's parts without
 * shelling out — the MCP server reusing the auth resolution, or a test driving `main()`
 * in process. It is deliberately small: the command line is the product, this is the seam.
 */
export { main, VERSION } from './run.mjs';
export { COMMANDS, commandGroups, commandIndex, commandName, optionsFor, summaryFor } from './commands.mjs';
export { apiRequest, retryAfterMs, buildUrl } from './http.mjs';
export { resolveAuth, readConfig, writeConfig, configPath, redactKey } from './config.mjs';
export { deriveIdempotencyKey } from './idempotency.mjs';
export { CliError, EXIT, EXIT_CODES, exitCodeForErrorType } from './exit.mjs';
export { WAITERS, pollUntilTerminal, refusalReason } from './wait.mjs';
export { resolveMcpEntry } from './local-commands.mjs';
export * as spec from './api-spec.gen.mjs';
