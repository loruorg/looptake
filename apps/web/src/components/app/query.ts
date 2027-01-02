/** Query string helpers for the auth screens. Browser only: call after mount. */

/** `?token=` from the address bar, or null. */
export function tokenParam(): string | null {
  const value = new URLSearchParams(window.location.search).get('token');
  return value !== null && value.length > 0 ? value : null;
}

/**
 * `value` as an address of a screen under `/app`, else null.
 *
 * Checked after it is resolved, so `..` cannot leave `/app`. The answer starts with our own text,
 * so it is never another origin or another scheme.
 */
export function appPath(value: string): string | null {
  if (!value.startsWith('/app')) return null;
  const { pathname, search, hash } = new URL(value, 'https://looptake.com');
  const screen = /^\/app((?:\/.*)?)$/.exec(pathname)?.[1];
  return screen === undefined ? null : `/app${screen}${search}${hash}`;
}

/** `?next=` when it is a screen of the app, else null. */
export function nextParam(): string | null {
  const value = new URLSearchParams(window.location.search).get('next');
  return value === null ? null : appPath(value);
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
