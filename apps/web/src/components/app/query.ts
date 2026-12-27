/** Query string helpers for the auth screens. Browser only: call after mount. */

/** `?token=` from the address bar, or null. */
export function tokenParam(): string | null {
  const value = new URLSearchParams(window.location.search).get('token');
  return value !== null && value.length > 0 ? value : null;
}

/**
 * `?next=` when it is a path on this site, else null.
 *
 * Only `/app...` paths, so a crafted link cannot send a fresh session to another origin.
 */
export function nextParam(): string | null {
  const value = new URLSearchParams(window.location.search).get('next');
  if (value === null) return null;
  return value === '/app' || /^\/app[/?]/.test(value) ? value : null;
}

/**
 * `path` with the current `?next=` carried over, so a sign-in that detours through sign-up or the
 * second factor still lands where it started (an invite, an app asking for consent). `fallback` is
 * the address to carry when there is no `?next=`.
 */
export function withNext(path: string, fallback?: string): string {
  const next = nextParam() ?? fallback;
  if (next === undefined) return path;
  return `${path}${path.includes('?') ? '&' : '?'}next=${encodeURIComponent(next)}`;
}
