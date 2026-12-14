/**
 * `/app/authorize?request=...`: the consent screen an MCP client sends a person to.
 *
 * `/oauth/authorize` checks the client and its redirect address, stores the request, and sends the
 * browser here (or to sign-in first). This screen reads the stored request, says who is asking,
 * where the answer goes and what it may do, and posts the decision. The API answers with the
 * client's redirect address; nothing here builds one. A bad client arrives as `?error=`.
 */
import { useEffect, useRef, useState } from 'react';
import { ApiError, SESSION_API, apiErrorMessage, apiRequest } from '../../lib/api';
import { list, str } from './parse';

/** Why `/oauth/authorize` refused before storing anything. The codes are the API's. */
const REFUSALS: Readonly<Record<string, string>> = {
  unknown_client: 'This app is not registered with Looptake. Ask its maker to check its client ID.',
  invalid_redirect:
    'This app asked to send you back to an address it did not register. Looptake stopped here, and nothing was shared.',
  client_metadata:
    'Looptake could not read this app’s details from its client ID address. Try again later, or ask its maker.',
};

const GENERIC_REFUSAL =
  'This sign-in request is not valid. Start again from the app you were connecting.';

const EXPIRED = 'This sign-in request has expired. Start again from the app you were connecting.';

/** A host on this computer. Any program on it can listen there, so the screen says so. */
function isLoopback(host: string): boolean {
  return /^(localhost|127\.0\.0\.1|\[::1\])(:\d+)?$/i.test(host);
}

interface Request {
  readonly id: string;
  readonly client: { readonly name: string; readonly uri: string | null; readonly logoUri: string | null };
  readonly redirectHost: string;
  readonly scopes: readonly { readonly name: string; readonly label: string }[];
  readonly team: string;
}

type Screen =
  | { readonly kind: 'reading' }
  | { readonly kind: 'refused'; readonly message: string }
  | { readonly kind: 'failed'; readonly error: unknown }
  | { readonly kind: 'open'; readonly request: Request };

function toRequest(data: unknown): Request | null {
  const id = str(data, 'id');
  const client = (data as Record<string, unknown> | null)?.client ?? null;
  const team = (data as Record<string, unknown> | null)?.team ?? null;
  const redirectHost = str(data, 'redirectHost');
  if (id === null || redirectHost === null) return null;
  return {
    id,
    client: {
      name: str(client, 'name') ?? 'An app',
      uri: str(client, 'uri'),
      logoUri: str(client, 'logoUri'),
    },
    redirectHost,
    scopes: list(data, 'scopes').flatMap((scope) => {
      const name = str(scope, 'name');
      const label = str(scope, 'label');
      return name !== null && label !== null ? [{ name, label }] : [];
    }),
    team: str(team, 'name') ?? 'your team',
  };
}

/** The client's logo, or its initial when it has none or the image fails. */
function ClientMark({ name, logoUri }: { readonly name: string; readonly logoUri: string | null }) {
  const [broken, setBroken] = useState(false);
  if (logoUri !== null && logoUri.startsWith('https://') && !broken) {
    return (
      <img
        className="lt-consent-logo"
        src={logoUri}
        alt=""
        width={48}
        height={48}
        referrerPolicy="no-referrer"
        onError={() => setBroken(true)}
      />
    );
  }
  return (
    <span className="lt-consent-logo lt-consent-initial" aria-hidden="true">
      {name.trim().charAt(0).toUpperCase() || '?'}
    </span>
  );
}

export default function Authorize() {
  const [screen, setScreen] = useState<Screen>({ kind: 'reading' });
  const [busy, setBusy] = useState<'approve' | 'deny' | null>(null);
  const [error, setError] = useState<string | null>(null);
  const errorRef = useRef<HTMLParagraphElement>(null);

  useEffect(() => {
    const query = new URLSearchParams(window.location.search);
    const refusal = query.get('error');
    if (refusal !== null) {
      setScreen({ kind: 'refused', message: REFUSALS[refusal] ?? GENERIC_REFUSAL });
      return;
    }
    const id = query.get('request');
    if (id === null || id.length === 0) {
      setScreen({ kind: 'refused', message: GENERIC_REFUSAL });
      return;
    }
    const controller = new AbortController();
    apiRequest<unknown>('GET', `${SESSION_API}/oauth/requests/${encodeURIComponent(id)}`, {
      signal: controller.signal,
    })
      .then((data) => {
        const request = toRequest(data);
        setScreen(request === null ? { kind: 'refused', message: GENERIC_REFUSAL } : { kind: 'open', request });
      })
      .catch((cause: unknown) => {
        if (cause instanceof DOMException && cause.name === 'AbortError') return;
        if (cause instanceof ApiError && cause.type === 'unauthorized') {
          const here = `${window.location.pathname}${window.location.search}`;
          window.location.assign(`/app/sign-in?next=${encodeURIComponent(here)}`);
          return;
        }
        setScreen(
          cause instanceof ApiError && cause.type === 'not_found'
            ? { kind: 'refused', message: EXPIRED }
            : { kind: 'failed', error: cause },
        );
      });
    return () => controller.abort();
  }, []);

  async function decide(approve: boolean) {
    if (screen.kind !== 'open' || busy !== null) return;
    setBusy(approve ? 'approve' : 'deny');
    setError(null);
    try {
      const data = await apiRequest<unknown>('POST', `${SESSION_API}/oauth/decision`, {
        body: { request: screen.request.id, approve },
      });
      const redirectTo = str(data, 'redirectTo');
      if (redirectTo === null) throw new ApiError('internal_error', 'No redirect address came back.');
      // A full navigation: the app is waiting at its own address for the code or the refusal.
      window.location.assign(redirectTo);
    } catch (cause) {
      setBusy(null);
      if (cause instanceof ApiError && cause.type === 'not_found') {
        setScreen({ kind: 'refused', message: EXPIRED });
        return;
      }
      setError(apiErrorMessage(cause));
      queueMicrotask(() => errorRef.current?.focus());
    }
  }

  if (screen.kind !== 'open') {
    return (
      <div className="lt-auth">
        <h1>Connect an app</h1>
        {screen.kind === 'reading' && <p className="lt-dim">Reading the request</p>}
        {screen.kind === 'refused' && (
          <p className="lt-auth-error" role="alert">
            {screen.message}
          </p>
        )}
        {screen.kind === 'failed' && (
          <p className="lt-auth-error" role="alert">
            {apiErrorMessage(screen.error)}
          </p>
        )}
        <p className="lt-label lt-faint lt-auth-alt">
          <a href="/app">Go to Looptake</a>
        </p>
      </div>
    );
  }

  const { request } = screen;

  return (
    <div className="lt-auth lt-consent">
      <div className="lt-consent-head">
        <ClientMark name={request.client.name} logoUri={request.client.logoUri} />
        <h1>Connect {request.client.name}</h1>
      </div>
      <p className="lt-dim lt-auth-lede">
        {request.client.name} wants to use your Looptake account. It will send you back to{' '}
        <strong className="lt-consent-host">{request.redirectHost}</strong>.
      </p>

      {isLoopback(request.redirectHost) && (
        <p className="lt-field-hint">
          This app runs on your computer. Approve only if you started this connection yourself.
        </p>
      )}

      {error !== null && (
        <p className="lt-auth-error" ref={errorRef} tabIndex={-1} role="alert">
          {error}
        </p>
      )}

      <section aria-labelledby="lt-consent-access">
        <h2 id="lt-consent-access" className="lt-consent-label">
          It will be able to
        </h2>
        <ul className="lt-consent-scopes">
          {request.scopes.map((scope) => (
            <li key={scope.name}>{scope.label}</li>
          ))}
        </ul>
      </section>

      <p className="lt-consent-team">
        It acts for the team <strong>{request.team}</strong>, with no more access than you have.
      </p>
      <p className="lt-label lt-faint">
        You can revoke this at any time in{' '}
        <a href="/app/settings/developers#connected-apps">Settings</a>.
      </p>

      <div className="lt-consent-actions">
        <button
          type="button"
          className="lt-btn lt-btn-primary"
          aria-busy={busy === 'approve'}
          disabled={busy !== null}
          onClick={() => void decide(true)}
        >
          {busy === 'approve' ? 'Approving' : 'Approve'}
        </button>
        <button
          type="button"
          className="lt-btn lt-btn-quiet"
          aria-busy={busy === 'deny'}
          disabled={busy !== null}
          onClick={() => void decide(false)}
        >
          {busy === 'deny' ? 'Denying' : 'Deny'}
        </button>
      </div>
    </div>
  );
}
