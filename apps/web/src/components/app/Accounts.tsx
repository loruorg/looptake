/**
 * The ViceVox accounts connected to this workspace, and the team's one ViceVox connection that
 * adds them. ViceVox is the only way to connect an account.
 *
 * The list is `GET /accounts`; connect and disconnect go to the session API. No avatars: the CSP
 * blocks platform-hosted images.
 */
import { useMemo, useRef, useState } from 'react';
import { API_V1, SESSION_API, apiRequest } from '../../lib/api';
import { currentWorkspaceId } from '../../lib/workspace';
import { socialPlatformName } from '../../data/platforms';
import PlatformIcon from './PlatformIcon';
import Confirm from './Confirm';
import ViceVoxConnection from './ViceVoxConnection';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { rows, str } from './parse';
import { initials, qs } from './format';

/** `expired`: Looptake stopped publishing to it, for the reason in `lastError`. `revoked`: disconnected here. */
type Status = 'connected' | 'expired' | 'revoked';

interface Account {
  readonly id: string;
  /** The network ViceVox publishes this account to, such as `tiktok` or `linkedin`. */
  readonly network: string;
  readonly handle: string;
  readonly displayName: string | null;
  readonly ownerType: string;
  readonly status: Status;
  readonly lastError: string | null;
}

function toStatus(value: string | null): Status {
  return value === 'expired' || value === 'revoked' ? value : 'connected';
}

const STATUS_WORD: Record<Status, string> = {
  connected: 'Connected',
  expired: 'Expired',
  revoked: 'Disconnected',
};

function toAccounts(data: unknown): readonly Account[] {
  const out: Account[] = [];
  for (const item of rows(data)) {
    const id = str(item, 'id');
    if (id === null) continue;
    out.push({
      id,
      network: str(item, 'vicevoxPlatform') ?? 'vicevox',
      handle: str(item, 'handle') ?? id,
      displayName: str(item, 'displayName'),
      ownerType: str(item, 'ownerType') ?? 'brand',
      status: toStatus(str(item, 'status')),
      lastError: str(item, 'lastError'),
    });
  }
  return out;
}

export default function Accounts() {
  const workspaceId = useMemo(() => currentWorkspaceId(), []);
  const state = useLoad<readonly Account[]>(
    (signal) =>
      apiRequest<unknown>('GET', `${API_V1}/accounts${qs({ workspaceId })}`, { signal }).then(
        toAccounts,
      ),
    [workspaceId],
  );

  const [pendingDisconnect, setPendingDisconnect] = useState<Account | null>(null);
  const [disconnecting, setDisconnecting] = useState(false);
  const [disconnectError, setDisconnectError] = useState<unknown>(null);
  const [announcement, setAnnouncement] = useState<string | null>(null);
  const listHeading = useRef<HTMLHeadingElement>(null);

  async function disconnect() {
    const account = pendingDisconnect;
    if (account === null) return;
    setDisconnecting(true);
    setDisconnectError(null);
    try {
      await apiRequest('DELETE', `${SESSION_API}/accounts/${account.id}`);
      setPendingDisconnect(null);
      setAnnouncement(`${account.handle} is disconnected.`);
      state.reload();
      // Focus goes to the heading of the list that just changed. Leaving it on a button inside a
      // dialog that has closed drops a keyboard user at the top of the document with nothing
      // said about what happened.
      queueMicrotask(() => listHeading.current?.focus());
    } catch (cause) {
      setDisconnectError(cause);
    } finally {
      setDisconnecting(false);
    }
  }

  const accounts = state.data ?? [];

  return (
    <div className="lt-screen">
      <p className="lt-sr-only" role="status">
        {announcement}
      </p>

      <section aria-labelledby="lt-accounts">
        <div className="lt-section-head">
          <h2 id="lt-accounts" tabIndex={-1} ref={listHeading}>
            Connected accounts
          </h2>
          {accounts.length > 0 && (
            <p className="lt-label lt-faint">
              <span className="lt-num">{accounts.length}</span>{' '}
              {accounts.length === 1 ? 'account' : 'accounts'} in this workspace
            </p>
          )}
        </div>

        {state.error != null && state.data === null ? (
          <Failed
            error={state.error}
            onRetry={state.reload}
            title="The account list could not load."
          />
        ) : state.data === null ? (
          <Loading label="Loading connected accounts" rows={3} />
        ) : accounts.length === 0 ? (
          <Empty title="No accounts connected yet" media={EMPTY_MEDIA.posts}>
            Looptake posts through ViceVox. Connect ViceVox below, then choose the accounts to add.
            Each one becomes a target for posts, automations and influencers. Nothing posts until
            you schedule it.
          </Empty>
        ) : (
          <ul className={state.pending ? 'lt-rows lt-refreshing' : 'lt-rows'}>
            {accounts.map((account) => {
              const connected = account.status === 'connected';
              return (
                <li key={account.id} className={connected ? 'lt-row' : 'lt-row lt-row-alert'}>
                  <span className="lt-mono-mark" aria-hidden="true">
                    {initials(account.handle)}
                  </span>

                  <div className="lt-row-main">
                    <p className="lt-row-title">
                      {account.handle}
                      <span className={`lt-badge ${connected ? 'lt-badge-good' : 'lt-badge-bad'}`}>
                        <span className="lt-badge-glyph" aria-hidden="true">
                          {connected ? '✓' : '!'}
                        </span>
                        {STATUS_WORD[account.status]}
                      </span>
                    </p>
                    <p className="lt-row-meta">
                      <span className="lt-plat-cell">
                        <PlatformIcon platform={account.network} />
                        {socialPlatformName(account.network)}
                      </span>
                      {account.displayName && <span>{account.displayName}</span>}
                      <span>
                        {account.ownerType === 'influencer' ? 'Influencer account' : 'Brand account'}
                      </span>
                    </p>
                    {!connected && (
                      <p className="lt-row-meta">
                        {`${account.lastError ?? 'Looptake does not post to it.'} Add it again below. Posts and automations scheduled to it then post again.`}
                      </p>
                    )}
                  </div>

                  <div className="lt-row-actions">
                    {!connected && (
                      <a className="lt-btn lt-btn-quiet lt-btn-sm" href="#vicevox-connect">
                        Add again
                        <span className="lt-sr-only"> {account.handle}</span>
                      </a>
                    )}
                    {account.status !== 'revoked' && (
                      <button
                        type="button"
                        className="lt-btn lt-btn-quiet lt-btn-sm"
                        onClick={() => {
                          setDisconnectError(null);
                          setPendingDisconnect(account);
                        }}
                      >
                        Disconnect
                        <span className="lt-sr-only"> {account.handle}</span>
                      </button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <section aria-labelledby="lt-connect">
        <div className="lt-section-head">
          <h2 id="lt-connect">ViceVox</h2>
        </div>
        <ViceVoxConnection
          workspaceId={workspaceId}
          rows={accounts}
          onChanged={(message) => {
            setAnnouncement(message);
            state.reload();
          }}
        />
      </section>

      <Confirm
        open={pendingDisconnect !== null}
        title={`Disconnect ${pendingDisconnect?.handle ?? ''}?`}
        confirmLabel="Disconnect"
        busyLabel="Disconnecting"
        tone="danger"
        busy={disconnecting}
        error={disconnectError}
        cost={
          <>
            <strong>Nothing already published is removed.</strong> Looptake cannot delete a post
            from a network, and this does not try to.
          </>
        }
        onCancel={() => {
          if (disconnecting) return;
          setPendingDisconnect(null);
          setDisconnectError(null);
        }}
        onConfirm={() => void disconnect()}
      >
        <p>
          Looptake stops publishing to this account immediately. Cancel the posts scheduled to it
          first if you do not want them to fail.
        </p>
        <p>The account stays in ViceVox. To post to it here again, add it again below.</p>
      </Confirm>
    </div>
  );
}
