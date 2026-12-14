/**
 * The team's one ViceVox connection, on the Accounts screen: connect by approval in ViceVox (or
 * with an API key), then choose which ViceVox accounts post from this workspace.
 *
 * Only team admins can connect or disconnect; the API refuses others with a plain message.
 */
import { useId, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import {
  ADMIN_ONLY,
  VICEVOX_SCOPES,
  addViceVoxAccounts,
  connectViceVoxKey,
  disconnectViceVox,
  fetchViceVoxAccounts,
  isAdded,
  methodWords,
  missingScopesMessage,
  viceVoxErrorMessage,
} from '../../lib/vicevox';
import type { ViceVoxStatus, WorkspaceAccount } from '../../lib/vicevox';
import { socialPlatformName } from '../../data/platforms';
import Confirm from './Confirm';
import { Failed, Loading } from './ScreenState';
import { ViceVoxPitch, ViceVoxResultNote } from './ViceVoxPrompt';
import { dateLabel } from './format';
import { useLoad } from './useLoad';
import { reloadViceVoxStatus, setViceVoxStatus, useViceVoxOAuth, useViceVoxResult, useViceVoxStatus } from './useViceVox';
import './ViceVox.css';

interface Props {
  readonly workspaceId: string | null;
  /** This workspace's accounts, to mark the ViceVox accounts already added. */
  readonly rows: readonly WorkspaceAccount[];
  /** Something changed that the account list shows. `message` is announced. */
  readonly onChanged: (message: string) => void;
}

export default function ViceVoxConnection({ workspaceId, rows, onChanged }: Props) {
  const owner = useId();
  const { data, error } = useViceVoxStatus();
  const result = useViceVoxResult(owner);
  const oauth = useViceVoxOAuth();
  const [keyOpen, setKeyOpen] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [disconnecting, setDisconnecting] = useState(false);
  const [disconnectError, setDisconnectError] = useState<unknown>(null);
  const heading = useRef<HTMLHeadingElement>(null);

  function settle(status: ViceVoxStatus, message: string) {
    setViceVoxStatus(status);
    setKeyOpen(false);
    onChanged(message);
    queueMicrotask(() => heading.current?.focus());
  }

  async function disconnect() {
    setDisconnecting(true);
    setDisconnectError(null);
    try {
      const status = await disconnectViceVox();
      setConfirming(false);
      settle(status, 'ViceVox is disconnected.');
    } catch (cause) {
      setDisconnectError(viceVoxErrorMessage(cause));
    } finally {
      setDisconnecting(false);
    }
  }

  if (data === null) {
    return error != null ? (
      <Failed error={error} onRetry={reloadViceVoxStatus} title="The ViceVox connection could not load." />
    ) : (
      <Loading label="Reading the ViceVox connection" rows={1} />
    );
  }

  const connection = data.connection;
  const keyForm = (
    <KeyForm onConnected={(status) => settle(status, 'ViceVox is connected.')} />
  );
  const keyToggle = (
    <button type="button" className="lt-vv-textbtn" aria-expanded={keyOpen} onClick={() => setKeyOpen((open) => !open)}>
      Use an API key
    </button>
  );
  const oauthButton = (label: string, tone: 'primary' | 'quiet') => (
    <button
      type="button"
      className={`lt-btn lt-btn-${tone} lt-btn-sm`}
      onClick={oauth.start}
      disabled={oauth.busy}
      aria-busy={oauth.busy}
    >
      {oauth.busy ? 'Opening ViceVox' : label}
    </button>
  );
  const oauthError = oauth.error && (
    <p className="lt-field-msg" role="alert">
      {oauth.error}
    </p>
  );

  return (
    <div className="lt-vv-card" id="vicevox-connect">
      {result && <ViceVoxResultNote result={result} />}

      {connection === null ? (
        <>
          <h3 ref={heading} tabIndex={-1}>
            Connect ViceVox
          </h3>
          <div className="lt-vv-prompt">
            <ViceVoxPitch surface="accounts">{data.canManage && data.oauth.available && oauthButton('Connect ViceVox', 'primary')}</ViceVoxPitch>
          </div>
          {oauthError}
          {!data.canManage ? (
            <p className="lt-dim">{ADMIN_ONLY}</p>
          ) : data.oauth.available ? (
            <>
              {keyToggle}
              {keyOpen && keyForm}
            </>
          ) : (
            <>
              <p className="lt-dim">{data.oauth.reason ?? 'This Looptake cannot connect by approval in ViceVox.'} Connect with an API key.</p>
              {keyForm}
            </>
          )}
        </>
      ) : (
        <>
          <h3 ref={heading} tabIndex={-1}>
            Connected to {connection.organization ?? 'ViceVox'}
          </h3>
          <p className="lt-dim">
            {methodWords(connection.method)}
            {connection.connectedAt !== '' && ` on ${dateLabel(connection.connectedAt)}`}.
          </p>

          {connection.status === 'needsReconnect' ? (
            <div className="lt-alert" role="alert">
              <p>{connection.message ?? 'Looptake\u2019s access in ViceVox stopped.'} Nothing posts until you connect ViceVox again.</p>
            </div>
          ) : (
            missingScopesMessage(connection.missingScopes) && (
              <div className="lt-alert" role="note">
                <p>{missingScopesMessage(connection.missingScopes)}</p>
              </div>
            )
          )}

          {connection.status === 'connected' && data.canManage && (
            <AccountPicker key={connection.connectedAt} workspaceId={workspaceId} rows={rows} onAdded={onChanged} />
          )}

          {!data.canManage && <p className="lt-dim">{ADMIN_ONLY}</p>}
          {data.canManage && (
          <div className="lt-vv-actions">
            {data.oauth.available &&
              oauthButton(connection.status === 'needsReconnect' ? 'Connect ViceVox again' : 'Reconnect', connection.status === 'needsReconnect' ? 'primary' : 'quiet')}
            {data.oauth.available ? (
              keyToggle
            ) : (
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" aria-expanded={keyOpen} onClick={() => setKeyOpen((open) => !open)}>
                Use another API key
              </button>
            )}
            <button
              type="button"
              className="lt-btn lt-btn-ghost lt-btn-sm"
              onClick={() => {
                setDisconnectError(null);
                setConfirming(true);
              }}
            >
              Disconnect
            </button>
          </div>
          )}
          {oauthError}
          {keyOpen && keyForm}
        </>
      )}

      <Confirm
        open={confirming}
        title="Disconnect ViceVox?"
        confirmLabel="Disconnect"
        busyLabel="Disconnecting"
        tone="danger"
        busy={disconnecting}
        error={disconnectError}
        cost={<strong>Nothing posts until ViceVox is connected again.</strong>}
        onCancel={() => {
          if (disconnecting) return;
          setConfirming(false);
          setDisconnectError(null);
        }}
        onConfirm={() => void disconnect()}
      >
        <p>
          This removes Looptake&rsquo;s access in ViceVox. The accounts stay in the list here.
          Nothing already published is removed.
        </p>
      </Confirm>
    </div>
  );
}

/** The API key path: a key with the four permissions. */
function KeyForm({ onConnected }: { readonly onConnected: (status: ViceVoxStatus) => void }) {
  const id = useId();
  const [apiKey, setKey] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !apiKey.trim()) return;
    setBusy(true);
    setError('');
    try {
      const status = await connectViceVoxKey(apiKey.trim());
      setKey('');
      onConnected(status);
    } catch (cause) {
      setError(viceVoxErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className="lt-vv-form" onSubmit={(event) => void submit(event)}>
      <p className="lt-dim">Make an API key in ViceVox and give it these permissions:</p>
      <ul>
        {VICEVOX_SCOPES.map((scope) => (
          <li key={scope.id}>
            <code>{scope.id}</code>: {scope.use}
          </li>
        ))}
      </ul>
      <div className="lt-field">
        <label htmlFor={id}>ViceVox API key</label>
        <input
          className="lt-input"
          id={id}
          type="password"
          autoComplete="off"
          required
          disabled={busy}
          value={apiKey}
          aria-describedby={error ? `${id}-msg` : undefined}
          onChange={(event) => {
            setKey(event.target.value);
            setError('');
          }}
        />
      </div>
      {error && (
        <p className="lt-field-msg" id={`${id}-msg`} role="alert">
          {error}
        </p>
      )}
      <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm" disabled={busy || !apiKey.trim()} aria-busy={busy}>
        {busy ? 'Checking the key' : 'Connect'}
      </button>
    </form>
  );
}

/** The ViceVox accounts the connection can post to, with a checkbox to add each one here. */
function AccountPicker({
  workspaceId,
  rows,
  onAdded,
}: {
  readonly workspaceId: string | null;
  readonly rows: readonly WorkspaceAccount[];
  readonly onAdded: (message: string) => void;
}) {
  const state = useLoad((signal) => fetchViceVoxAccounts(workspaceId, signal), [workspaceId]);
  const [selected, setSelected] = useState<readonly string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  if (state.data === null) {
    return state.error != null ? (
      <Failed error={state.error} onRetry={state.reload} title="The ViceVox accounts could not load." />
    ) : (
      <Loading label="Reading your ViceVox accounts" rows={2} height="2rem" />
    );
  }

  const accounts = state.data;
  if (accounts.length === 0) {
    return <p className="lt-dim">ViceVox has no video accounts that Looptake can post to. Add one in ViceVox, then reload this page.</p>;
  }

  async function add(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || selected.length === 0) return;
    setBusy(true);
    setError('');
    try {
      await addViceVoxAccounts(selected, workspaceId);
      const count = selected.length;
      setSelected([]);
      state.reload();
      onAdded(count === 1 ? '1 account added.' : `${count} accounts added.`);
    } catch (cause) {
      setError(viceVoxErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  }

  function toggle(account: string) {
    setSelected((current) =>
      current.includes(account) ? current.filter((value) => value !== account) : [...current, account]);
  }

  return (
    <form className="lt-vv-form" onSubmit={(event) => void add(event)}>
      <fieldset className="lt-vv-accounts" disabled={busy}>
        <legend>ViceVox accounts</legend>
        {accounts.map((account) => {
          const added = isAdded(account, rows);
          return (
            <label className="lt-vv-account" key={account.id}>
              <input
                type="checkbox"
                checked={added || selected.includes(account.id)}
                disabled={added}
                onChange={() => toggle(account.id)}
              />
              <span>
                {account.handle}
                <small>
                  {socialPlatformName(account.platform)}
                  {account.displayName && account.displayName !== account.handle && `, ${account.displayName}`}
                  {added && '. In this workspace'}
                </small>
              </span>
            </label>
          );
        })}
      </fieldset>
      {error && (
        <p className="lt-field-msg" role="alert">
          {error}
        </p>
      )}
      <button type="submit" className="lt-btn lt-btn-primary lt-btn-sm" disabled={busy || selected.length === 0} aria-busy={busy}>
        {busy ? 'Adding' : 'Add to this workspace'}
      </button>
    </form>
  );
}
