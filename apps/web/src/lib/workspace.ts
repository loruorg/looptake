/**
 * Which brand a signed-in screen is operating on, kept in the URL (`?workspace=<id>`).
 *
 * The URL survives page loads, can be shared, and is visible in bug reports. The browser
 * parameter is `workspace`; the API parameter is `workspaceId`, which defaults to the team's
 * default workspace when omitted.
 */

/** The query parameter the app's own URLs carry. */
export const WORKSPACE_PARAM = 'workspace';

/** The query parameter the API takes. */
export const WORKSPACE_QUERY = 'workspaceId';

/**
 * The selected workspace, or null for "let the API use the team default".
 */
export function currentWorkspaceId(
  search: string = typeof window === 'undefined' ? '' : window.location.search,
): string | null {
  const value = new URLSearchParams(search).get(WORKSPACE_PARAM);
  return value !== null && value.length > 0 ? value : null;
}

/**
 * An API path with the workspace scope attached. Use it on every call, or part of the screen
 * reads the default workspace.
 */
export function withWorkspace(path: string, workspaceId: string | null): string {
  if (workspaceId === null) return path;
  const separator = path.includes('?') ? '&' : '?';
  return `${path}${separator}${WORKSPACE_QUERY}=${encodeURIComponent(workspaceId)}`;
}

/**
 * This same screen, pointed at another workspace. Keeps the rest of the query string. Returns a
 * plain path on the server.
 */
export function workspaceHref(workspaceId: string): string {
  if (typeof window === 'undefined') return '/app';
  const url = new URL(window.location.href);
  url.searchParams.set(WORKSPACE_PARAM, workspaceId);
  return `${url.pathname}${url.search}`;
}
