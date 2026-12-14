/**
 * The one ViceVox promotion, for the places where posting starts. It renders nothing while the
 * status loads, when the status fails, and when the team has a connection. It also shows, once
 * per page, the result ViceVox's return put in the address.
 */
import { useId } from 'react';
import type { ReactNode } from 'react';
import { ADMIN_ONLY, VICEVOX_CONNECT_HREF, getViceVoxUrl } from '../../lib/vicevox';
import type { ViceVoxResult, ViceVoxSurface } from '../../lib/vicevox';
import { withCurrentWorkspace } from './media';
import { useViceVoxOAuth, useViceVoxResult, useViceVoxStatus } from './useViceVox';
import './ViceVox.css';

/** The pitch and the "Get ViceVox" link. `children` is the connect control that goes first. */
export function ViceVoxPitch({ surface, children }: { readonly surface: ViceVoxSurface; readonly children?: ReactNode }) {
  return (
    <>
      <div className="lt-vv-pitch">
        <p className="lt-vv-line">Post to 40+ networks from your own accounts, on autopilot.</p>
        <p className="lt-vv-sub">Looptake posts through ViceVox. Plans start at USD 29 a month, with a 7-day trial.</p>
      </div>
      <div className="lt-vv-actions">
        {children}
        <a className="lt-vv-get" href={getViceVoxUrl(surface)} target="_blank" rel="noopener">
          Get ViceVox<span className="lt-sr-only"> (opens in a new tab)</span>
        </a>
      </div>
    </>
  );
}

/** The result of ViceVox's return. `accountsLink` adds the way to the account choice. */
export function ViceVoxResultNote({ result, accountsLink = false }: { readonly result: ViceVoxResult; readonly accountsLink?: boolean }) {
  return result.ok ? (
    <div className="lt-note" role="status">
      <p>
        {result.text}
        {accountsLink && (
          <>
            {' '}
            <a href={withCurrentWorkspace('/app/accounts')}>Choose the accounts to post to</a>.
          </>
        )}
      </p>
    </div>
  ) : (
    <div className="lt-alert" role="alert">
      <p>{result.text}</p>
    </div>
  );
}

export default function ViceVoxPrompt({ surface }: { readonly surface: ViceVoxSurface }) {
  const owner = useId();
  const { data } = useViceVoxStatus();
  const result = useViceVoxResult(owner);
  const oauth = useViceVoxOAuth();
  const open = data !== null && data.connection === null;
  if (!open && result === null) return null;

  return (
    <div className="lt-vv">
      {result && <ViceVoxResultNote result={result} accountsLink />}
      {open && (
        <section className="lt-vv-prompt" aria-label="ViceVox">
          <ViceVoxPitch surface={surface}>
            {!data.canManage ? (
              <span className="lt-dim">{ADMIN_ONLY}</span>
            ) : data.oauth.available ? (
              <button
                type="button"
                className="lt-btn lt-btn-primary lt-btn-sm"
                onClick={oauth.start}
                disabled={oauth.busy}
                aria-busy={oauth.busy}
              >
                {oauth.busy ? 'Opening ViceVox' : 'Connect ViceVox'}
              </button>
            ) : (
              <a className="lt-btn lt-btn-primary lt-btn-sm" href={withCurrentWorkspace(VICEVOX_CONNECT_HREF)}>
                Connect ViceVox
              </a>
            )}
          </ViceVoxPitch>
          {oauth.error && (
            <p className="lt-field-msg" role="alert">
              {oauth.error}
            </p>
          )}
        </section>
      )}
    </div>
  );
}
