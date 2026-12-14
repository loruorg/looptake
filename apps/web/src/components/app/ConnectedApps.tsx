/**
 * Connected apps: the MCP clients this person approved through OAuth, on this team.
 *
 * Any member sees their own, unlike API keys, which are the owner's. Revoking an app ends every
 * token it holds for this person on this team; it can connect again only through a new consent.
 */
import { useRef, useState } from 'react';
import { SESSION_API, apiRequest } from '../../lib/api';
import { MCP_URL } from '../../lib/site';
import Confirm from './Confirm';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { list, rows, str } from './parse';
import { agoLabel, dateLabel } from './format';

interface AppRow {
  readonly id: string;
  readonly name: string;
  readonly uri: string | null;
  readonly scopes: readonly { readonly name: string; readonly label: string }[];
  readonly lastUsedAt: string | null;
  readonly createdAt: string | null;
}

function toApps(data: unknown): readonly AppRow[] {
  const out: AppRow[] = [];
  for (const item of rows(data, 'apps')) {
    const id = str(item, 'id');
    if (id === null) continue;
    out.push({
      id,
      name: str(item, 'name') ?? 'Unnamed app',
      uri: str(item, 'uri'),
      scopes: list(item, 'scopes').flatMap((scope) => {
        const name = str(scope, 'name');
        const label = str(scope, 'label');
        return name !== null && label !== null ? [{ name, label }] : [];
      }),
      lastUsedAt: str(item, 'lastUsedAt'),
      createdAt: str(item, 'createdAt'),
    });
  }
  return out;
}

/** The host of an app's own address, for the row. Null when it has none or it does not parse. */
function host(uri: string | null): string | null {
  if (uri === null) return null;
  try {
    return new URL(uri).host;
  } catch {
    return null;
  }
}

export default function ConnectedApps() {
  const state = useLoad<readonly AppRow[]>(
    (signal) => apiRequest<unknown>('GET', `${SESSION_API}/oauth/apps`, { signal }).then(toApps),
    [],
  );
  const [pending, setPending] = useState<AppRow | null>(null);
  const [revoking, setRevoking] = useState(false);
  const [revokeError, setRevokeError] = useState<unknown>(null);
  const [announcement, setAnnouncement] = useState<string | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);

  async function revoke() {
    const app = pending;
    if (app === null) return;
    setRevoking(true);
    setRevokeError(null);
    try {
      await apiRequest('DELETE', `${SESSION_API}/oauth/apps/${encodeURIComponent(app.id)}`);
      setPending(null);
      setAnnouncement(`${app.name} is disconnected. Its tokens no longer work.`);
      state.reload();
      queueMicrotask(() => heading.current?.focus());
    } catch (cause) {
      setRevokeError(cause);
    } finally {
      setRevoking(false);
    }
  }

  const apps = state.data ?? [];

  return (
    <section aria-labelledby="connected-apps" className="lt-screen lt-connected-apps">
      <p className="lt-sr-only" role="status">
        {announcement}
      </p>
      <div className="lt-section-head">
        <h2 id="connected-apps" tabIndex={-1} ref={heading}>
          Connected apps
        </h2>
        <p className="lt-label lt-faint">
          Apps you approved through the MCP server at{' '}
          <code className="lt-mono">{MCP_URL}</code>. Each acts for you on this team, with no more
          access than you have.
        </p>
      </div>

      {state.error != null && state.data === null ? (
        <Failed error={state.error} onRetry={state.reload} title="The connected apps could not load." />
      ) : state.data === null ? (
        <Loading label="Loading connected apps" rows={1} />
      ) : apps.length === 0 ? (
        <Empty title="No apps connected">
          No apps are connected. Add {MCP_URL} to an MCP client to connect one.
        </Empty>
      ) : (
        <ul className={state.pending ? 'lt-rows lt-refreshing' : 'lt-rows'}>
          {apps.map((app) => {
            const site = host(app.uri);
            return (
              <li key={app.id} className="lt-row">
                <div className="lt-row-main">
                  <p className="lt-row-title">
                    {app.name}
                    {site !== null && <span className="lt-mono lt-key-prefix">{site}</span>}
                  </p>
                  <p className="lt-row-meta">
                    <span>Connected {dateLabel(app.createdAt)}</span>
                    <span>Last used {agoLabel(app.lastUsedAt, 'never')}</span>
                  </p>
                  {app.scopes.length > 0 && (
                    <ul className="lt-chips">
                      {app.scopes.map((scope) => (
                        <li key={scope.name} className="lt-chip">
                          {scope.label}
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
                <div className="lt-row-actions">
                  <button
                    type="button"
                    className="lt-btn lt-btn-quiet lt-btn-sm"
                    onClick={() => {
                      setRevokeError(null);
                      setPending(app);
                    }}
                  >
                    Revoke
                    <span className="lt-sr-only"> {app.name}</span>
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <Confirm
        open={pending !== null}
        title={`Disconnect ${pending?.name ?? ''}?`}
        confirmLabel="Revoke access"
        busyLabel="Revoking"
        tone="danger"
        busy={revoking}
        error={revokeError}
        cost={
          <>
            <strong>Its next request fails as unauthorized.</strong> To use it again, connect it
            again and approve it.
          </>
        }
        onCancel={() => {
          if (revoking) return;
          setPending(null);
          setRevokeError(null);
        }}
        onConfirm={() => void revoke()}
      >
        <p>
          Anything it already made, scheduled or published stays as it is. Only its access ends.
        </p>
      </Confirm>
    </section>
  );
}
