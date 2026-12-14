/**
 * The team's one ViceVox connection: its status, the accounts it can post to, the OAuth return
 * codes, and the "Get ViceVox" link. Pure, except for the request helpers at the end.
 */
import { ApiError, SESSION_API, apiErrorMessage, apiRequest, field } from './api';

export type ViceVoxMethod = 'oauth' | 'key';

export interface ViceVoxConnection {
  readonly method: ViceVoxMethod;
  readonly status: 'connected' | 'needsReconnect';
  /** The ViceVox organization name. */
  readonly organization: string | null;
  readonly scopes: readonly string[];
  /** Permissions Looptake needs and did not get. */
  readonly missingScopes: readonly string[];
  /** Why it needs a reconnect. */
  readonly message: string | null;
  readonly connectedAt: string;
}

export interface ViceVoxStatus {
  readonly connection: ViceVoxConnection | null;
  /** False when this instance cannot use OAuth; `reason` says why, and only an API key works. */
  readonly oauth: { readonly available: boolean; readonly reason: string | null };
  /** Whether this person may connect, change or disconnect it: a team admin. */
  readonly canManage: boolean;
}

/** A video account the connection can post to. */
export interface ViceVoxAccount {
  readonly id: string;
  /** The network, such as `tiktok`. */
  readonly platform: string;
  /** The handle, else the label, else the id: what Looptake stores as the account's handle. */
  readonly handle: string;
  readonly displayName: string | null;
  /** The backend's own answer to "is it in this workspace", when it sends one. */
  readonly added: boolean | null;
}

/** A row of `GET /accounts`, as far as matching it to a ViceVox account needs. */
export interface WorkspaceAccount {
  readonly network: string;
  readonly handle: string;
  readonly status: string;
}

/** Where the promotion shows. It becomes `utm_campaign`. */
export type ViceVoxSurface = 'composer' | 'calendar' | 'post-render' | 'automations' | 'analytics' | 'accounts';

/** The permissions Looptake asks for, in the order a person reads them. */
export const VICEVOX_SCOPES: readonly { readonly id: string; readonly use: string }[] = [
  { id: 'content_read', use: 'read accounts and the counts of your posts' },
  { id: 'content_write', use: 'upload media' },
  { id: 'content_publish', use: 'post' },
];

/** The query parameter ViceVox's return carries. */
export const VICEVOX_RESULT_PARAM = 'vicevox';

/** What a member who is not an admin reads instead of the connect controls. */
export const ADMIN_ONLY = 'Only a team admin can connect or change ViceVox.';

/** Where the API key form is. The prompt links here when OAuth is not available. */
export const VICEVOX_CONNECT_HREF = '/app/accounts#vicevox-connect';

const text = (value: unknown, key: string): string | null => {
  const found = field(value, key);
  return typeof found === 'string' && found.length > 0 ? found : null;
};

const texts = (value: unknown, key: string): readonly string[] => {
  const found = field(value, key);
  return Array.isArray(found) ? found.filter((item): item is string => typeof item === 'string' && item.length > 0) : [];
};

function toConnection(value: unknown): ViceVoxConnection | null {
  const method = field(value, 'method');
  if (method !== 'oauth' && method !== 'key') return null;
  return {
    method,
    status: field(value, 'status') === 'needsReconnect' ? 'needsReconnect' : 'connected',
    organization: text(value, 'organization'),
    scopes: texts(value, 'scopes'),
    missingScopes: texts(value, 'missingScopes'),
    message: text(value, 'message'),
    connectedAt: text(value, 'connectedAt') ?? '',
  };
}

/** `GET /vicevox`. OAuth counts as available only when the answer says so. */
export function toViceVoxStatus(value: unknown): ViceVoxStatus {
  const oauth = field(value, 'oauth');
  return {
    connection: toConnection(field(value, 'connection')),
    oauth: { available: field(oauth, 'available') === true, reason: text(oauth, 'reason') },
    canManage: field(value, 'canManage') !== false,
  };
}

/** `GET /vicevox/accounts`. A row without an id is dropped. */
export function toViceVoxAccounts(value: unknown): readonly ViceVoxAccount[] {
  if (!Array.isArray(value)) return [];
  const out: ViceVoxAccount[] = [];
  for (const row of value) {
    const id = text(row, 'id');
    if (id === null) continue;
    const added = field(row, 'added');
    out.push({
      id,
      platform: text(row, 'platform') ?? 'vicevox',
      handle: text(row, 'handle') ?? text(row, 'label') ?? id,
      displayName: text(row, 'displayName'),
      added: typeof added === 'boolean' ? added : null,
    });
  }
  return out;
}

/**
 * True when the account already posts from this workspace. Without the backend's own answer, a
 * connected row with the same network and handle counts. An expired or disconnected row does
 * not, so it can be added again.
 */
export function isAdded(account: ViceVoxAccount, rows: readonly WorkspaceAccount[]): boolean {
  if (account.added !== null) return account.added;
  return rows.some((row) => row.status === 'connected' && row.network === account.platform && row.handle === account.handle);
}

/** The "Get ViceVox" link, tagged with the surface it was pressed on. */
export function getViceVoxUrl(surface: ViceVoxSurface): string {
  const url = new URL('https://vicevox.com/');
  url.searchParams.set('utm_source', 'looptake');
  url.searchParams.set('utm_medium', 'app');
  url.searchParams.set('utm_campaign', surface);
  return url.href;
}

/**
 * The app path ViceVox sends the browser back to: this page, without an old `vicevox` result.
 * A page outside `/app/` returns to the Accounts page.
 */
export function returnToFor(pathname: string, search: string): string {
  if (!pathname.startsWith('/app/') || pathname.includes('//') || pathname.includes('\\')) return '/app/accounts';
  const params = new URLSearchParams(search);
  params.delete(VICEVOX_RESULT_PARAM);
  const query = params.toString();
  return query === '' ? pathname : `${pathname}?${query}`;
}

/** The ViceVox approval page from `POST /vicevox/oauth`, or null when it is not a web address. */
export function toAuthorizeUrl(value: unknown): string | null {
  const raw = text(value, 'authorizeUrl');
  if (raw === null) return null;
  try {
    const url = new URL(raw);
    return url.protocol === 'https:' || url.protocol === 'http:' ? url.href : null;
  } catch {
    return null;
  }
}

export interface ViceVoxResult {
  readonly ok: boolean;
  readonly text: string;
}

/** The sentence for the code ViceVox's return carries. An unknown code reads as a failure. */
export function viceVoxResultMessage(code: string): ViceVoxResult {
  switch (code) {
    case 'connected':
      return { ok: true, text: 'ViceVox is connected.' };
    case 'denied':
      return {
        ok: false,
        text: 'ViceVox is not connected. The request was not approved. Only an owner or administrator of the ViceVox organization can approve it.',
      };
    case 'expired':
      return { ok: false, text: 'ViceVox is not connected. The approval took more than 10 minutes. Try again.' };
    default:
      return { ok: false, text: 'ViceVox is not connected. ViceVox did not finish the connection. Try again.' };
  }
}

/** The result in a query string, and the query string without it. Null when there is none. */
export function readViceVoxResult(search: string): { readonly result: ViceVoxResult; readonly search: string } | null {
  const params = new URLSearchParams(search);
  const code = params.get(VICEVOX_RESULT_PARAM);
  if (code === null) return null;
  params.delete(VICEVOX_RESULT_PARAM);
  const rest = params.toString();
  return { result: viceVoxResultMessage(code), search: rest === '' ? '' : `?${rest}` };
}

/** The warning for permissions ViceVox did not give, or null when none is missing. */
export function missingScopesMessage(missing: readonly string[]): string | null {
  if (missing.length === 0) return null;
  const words = missing.map((id) => {
    const use = VICEVOX_SCOPES.find((scope) => scope.id === id)?.use;
    return use ? `${id} (${use})` : id;
  });
  return `Looptake does not have these ViceVox permissions: ${words.join(', ')}. Connect again and allow them.`;
}

/** How the team connected, in plain words. */
export function methodWords(method: ViceVoxMethod): string {
  return method === 'oauth' ? 'Approved in ViceVox' : 'Connected with an API key';
}

/**
 * The sentence for a failed ViceVox call. A refusal (400, 403) carries a plain message from the
 * API, so it is shown as is; anything else gets the shared sentence.
 */
export function viceVoxErrorMessage(error: unknown): string {
  if (
    error instanceof ApiError &&
    (error.type === 'invalid_input' || error.type === 'forbidden_scope' || error.type === 'conflict' || error.type === 'usage_limit_reached') &&
    error.message.length > 0 &&
    !error.message.startsWith('Request failed with status')
  ) {
    return error.message;
  }
  return apiErrorMessage(error);
}

// ─────────────────────────────── requests ───────────────────────────────

const BASE = `${SESSION_API}/vicevox`;

export async function fetchViceVoxStatus(signal?: AbortSignal): Promise<ViceVoxStatus> {
  return toViceVoxStatus(await apiRequest<unknown>('GET', BASE, { signal }));
}

/** Starts OAuth and returns the ViceVox approval page. */
export async function startViceVoxOAuth(returnTo: string): Promise<string> {
  const url = toAuthorizeUrl(await apiRequest<unknown>('POST', `${BASE}/oauth`, { body: { returnTo } }));
  if (url === null) throw new ApiError('internal_error', 'No authorizeUrl.');
  return url;
}

export async function connectViceVoxKey(apiKey: string): Promise<ViceVoxStatus> {
  return toViceVoxStatus(await apiRequest<unknown>('POST', `${BASE}/api-key`, { body: { vicevoxKey: apiKey } }));
}

export async function disconnectViceVox(): Promise<ViceVoxStatus> {
  return toViceVoxStatus(await apiRequest<unknown>('DELETE', BASE));
}

export async function fetchViceVoxAccounts(workspaceId: string | null, signal?: AbortSignal): Promise<readonly ViceVoxAccount[]> {
  const query = workspaceId === null ? '' : `?workspaceId=${encodeURIComponent(workspaceId)}`;
  return toViceVoxAccounts(await apiRequest<unknown>('GET', `${BASE}/accounts${query}`, { signal }));
}

export async function addViceVoxAccounts(accountIds: readonly string[], workspaceId: string | null): Promise<void> {
  await apiRequest('POST', `${SESSION_API}/accounts/vicevox`, { body: { accountIds, workspaceId } });
}
