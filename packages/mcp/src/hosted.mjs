/**
 * The tool table for the hosted server (POST /mcp and /mcp/admin), written to `registry.json`
 * by `scripts/generate-registry.mjs`. The Rust API embeds that file, so keep the key names.
 */
import { ADMIN_TOOLS } from './admin.mjs';
import { ADMIN_INSTRUCTIONS, HOSTED_INSTRUCTIONS } from './instructions.mjs';
import { ENDPOINTS } from './registry.mjs';
import { TOOLS, toolDescriptor } from './tools.mjs';

export const HOSTED_PROTOCOL_VERSION = '2025-06-18';

/** One tool as the hosted server reads it. */
export function hostedTool(tool) {
  return {
    ...toolDescriptor(tool),
    scope: tool.scope,
    confirm: tool.confirm ?? null,
    readOnly: tool.method === 'GET',
    selector: tool.selector ?? null,
    routes: tool.routes,
  };
}

const names = (fields) => (fields ?? []).map((field) => field.name);

/** What the API checks a request against: every endpoint, also those that no tool calls. */
export function hostedEndpoint(endpoint) {
  return { method: endpoint.method, path: endpoint.path, query: names(endpoint.query), body: names(endpoint.body) };
}

export function hostedRegistry() {
  return {
    protocolVersion: HOSTED_PROTOCOL_VERSION,
    instructions: HOSTED_INSTRUCTIONS,
    adminInstructions: ADMIN_INSTRUCTIONS,
    tools: TOOLS.map(hostedTool),
    adminTools: ADMIN_TOOLS.map(hostedTool),
    endpoints: ENDPOINTS.map(hostedEndpoint),
  };
}
