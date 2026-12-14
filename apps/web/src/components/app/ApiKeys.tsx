/**
 * API keys. A key can publish or spend, so: nothing is selected by default; every scope says what
 * it grants (from `SCOPES` in `src/data/api-spec.ts`); the confirm states the reach; and the key
 * is shown once (the API stores only a SHA-256 digest).
 *
 * Key management is session-only, never on the public API.
 */
import { useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { ApiError, SESSION_API, apiRequest } from '../../lib/api';
import { ENDPOINTS, KEY_SCOPES, MCP_TOOLS, SCOPES, endpointById } from '../../data/api-spec';
import { API_KEY_PREFIX } from '../../lib/site';
import Confirm from './Confirm';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { rows, str, strings } from './parse';
import { agoLabel, dateLabel, humanise } from './format';

/**
 * The scopes that let a key reach a real audience, derived from MCP tools flagged
 * `reachesAudience`.
 */
const PUBLISHING_SCOPES: ReadonlySet<string> = new Set(
  MCP_TOOLS.filter((tool) => tool.reachesAudience).map((tool) => endpointById(tool.endpoints[0]).scope),
);

/** The scopes that can use the plan, read off the endpoints that use it. */
const SPENDING_SCOPES: ReadonlySet<string> = new Set(
  ENDPOINTS.filter((endpoint) => endpoint.usage !== null).map((endpoint) => endpoint.scope),
);

/**
 * The resource each scope belongs to, in registry order. Built from `KEY_SCOPES`, which excludes
 * session-only scopes such as `posts:approve`.
 */
const GROUPS: readonly { readonly resource: string; readonly scopes: readonly (typeof SCOPES)[number][] }[] =
  KEY_SCOPES.reduce<{ resource: string; scopes: (typeof SCOPES)[number][] }[]>((groups, scope) => {
    const resource = scope.name.split(':')[0];
    const last = groups[groups.length - 1];
    if (last && last.resource === resource) last.scopes.push(scope);
    else groups.push({ resource, scopes: [scope] });
    return groups;
  }, []);

interface KeyRow {
  readonly id: string;
  readonly name: string;
  /** The public half: `lt_live_` plus the 8-character public id. Never the whole key. */
  readonly prefix: string;
  readonly scopes: readonly string[];
  readonly createdAt: string | null;
  readonly lastUsedAt: string | null;
  /**
   * When it was revoked, or `null` while it still authenticates. Revoked keys stay listed.
   */
  readonly revokedAt: string | null;
}

function toKeys(data: unknown): readonly KeyRow[] {
  const out: KeyRow[] = [];
  for (const item of rows(data, 'keys')) {
    const id = str(item, 'id');
    if (id === null) continue;
    out.push({
      id,
      name: str(item, 'name') ?? 'Unnamed key',
      prefix: str(item, 'prefix') ?? API_KEY_PREFIX,
      scopes: strings(item, 'scopes'),
      createdAt: str(item, 'createdAt'),
      lastUsedAt: str(item, 'lastUsedAt'),
      revokedAt: str(item, 'revokedAt'),
    });
  }
  return out;
}

export default function ApiKeys() {
  const state = useLoad<readonly KeyRow[]>(
    (signal) => apiRequest<unknown>('GET', `${SESSION_API}/api-keys`, { signal }).then(toKeys),
    [],
  );

  const [name, setName] = useState('');
  /**
   * `live` or `test`. Defaults to `live` because that is what most keys are, and a default that
   * silently sandboxed a key would be a post that never went out with nothing saying why.
   */
  const [environment, setEnvironment] = useState<'live' | 'test'>('live');
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [confirming, setConfirming] = useState(false);
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<unknown>(null);
  const [nameError, setNameError] = useState<string | null>(null);
  /**
   * The account password, asked in the confirm dialog. `POST /api-keys` re-authenticates, because
   * a key survives a password change.
   */
  const [createPassword, setCreatePassword] = useState('');
  const [passwordError, setPasswordError] = useState<string | null>(null);

  /** The one and only time this value exists in the browser. Cleared by Done, and by a reload. */
  const [secret, setSecret] = useState<{ readonly key: string; readonly name: string } | null>(null);
  const [copied, setCopied] = useState(false);

  const [pendingRevoke, setPendingRevoke] = useState<KeyRow | null>(null);
  const [revoking, setRevoking] = useState(false);
  const [revokeError, setRevokeError] = useState<unknown>(null);

  /**
   * The key being renamed, and the new label. Inline, without a confirm: a rename is reversible.
   */
  const [editing, setEditing] = useState<string | null>(null);
  const [draftName, setDraftName] = useState('');
  const [saving, setSaving] = useState(false);
  const [renameError, setRenameError] = useState<string | null>(null);

  const [announcement, setAnnouncement] = useState<string | null>(null);
  const secretPanel = useRef<HTMLDivElement>(null);
  const listHeading = useRef<HTMLHeadingElement>(null);

  const selected = useMemo(() => KEY_SCOPES.filter((scope) => chosen.has(scope.name)), [chosen]);
  const publishes = selected.some((scope) => PUBLISHING_SCOPES.has(scope.name));
  const spends = selected.some((scope) => SPENDING_SCOPES.has(scope.name));

  function toggle(scopeName: string) {
    const next = new Set(chosen);
    if (next.has(scopeName)) next.delete(scopeName);
    else next.add(scopeName);
    setChosen(next);
  }

  function ask(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (name.trim().length === 0) {
      setNameError('Name the key after the thing that will hold it, so a leak can be traced.');
      return;
    }
    setNameError(null);
    setCreateError(null);
    setConfirming(true);
  }

  async function create() {
    if (createPassword.length === 0) {
      // Caught here so an empty field does not spend one of the shared sign-in bucket's attempts.
      // It is not a guess at the password rules — the server owns those.
      setPasswordError('Enter your account password to mint a key.');
      return;
    }
    setCreating(true);
    setCreateError(null);
    setPasswordError(null);
    try {
      const created = await apiRequest<unknown>('POST', `${SESSION_API}/api-keys`, {
        body: {
          password: createPassword,
          name: name.trim(),
          environment,
          scopes: selected.map((scope) => scope.name),
        },
      });
      const key = str(created, 'key');
      setConfirming(false);
      // Cleared on the way out rather than left in a field the browser may offer to save.
      setCreatePassword('');
      setName('');
      setEnvironment('live');
      setChosen(new Set());
      setCopied(false);
      state.reload();
      if (key === null) {
        // The key was created; this build simply cannot show it. Saying so is better than an
        // empty panel a person copies nothing out of.
        setAnnouncement('The key was created, but Looptake did not return it. Revoke it and create another.');
      } else {
        setSecret({ key, name: name.trim() });
        // Focus the panel holding the one copy of the key that will ever exist. Leaving focus on
        // the dialog button that has just been removed says nothing at all to a screen reader.
        queueMicrotask(() => secretPanel.current?.focus());
      }
    } catch (cause) {
      // A wrong password belongs beside the field, not in the dialog's error banner:
      // `apiErrorMessage` renders `unauthorized` as "You need to be signed in for this step",
      // which is the wrong sentence for somebody who is signed in and mistyped.
      if (cause instanceof ApiError && cause.type === 'unauthorized') {
        setPasswordError('That is not the password for this account.');
      } else {
        setCreateError(cause);
      }
    } finally {
      setCreating(false);
    }
  }

  async function copy() {
    if (secret === null) return;
    try {
      await navigator.clipboard.writeText(secret.key);
      setCopied(true);
      setAnnouncement('The key is on your clipboard.');
    } catch {
      // Clipboard access can be refused by permission or by an insecure context. Selecting the
      // text is the fallback that always works, and it leaves the copy to the keyboard.
      const node = secretPanel.current?.querySelector('code');
      if (node && typeof window.getSelection === 'function') {
        const range = document.createRange();
        range.selectNodeContents(node);
        const selection = window.getSelection();
        selection?.removeAllRanges();
        selection?.addRange(range);
      }
      setAnnouncement('Copying was blocked. The key is selected: press Ctrl or Cmd and C.');
    }
  }

  async function saveName(key: KeyRow) {
    const name = draftName.trim();
    if (name.length === 0) {
      setRenameError('Name the key after the thing that will hold it.');
      return;
    }
    if (name === key.name) {
      setEditing(null);
      return;
    }
    setSaving(true);
    setRenameError(null);
    try {
      await apiRequest('PATCH', `${SESSION_API}/api-keys/${key.id}`, { body: { name } });
      setEditing(null);
      setAnnouncement(`${key.prefix} is now called ${name}.`);
      await state.reload();
    } catch (cause) {
      setRenameError(
        cause instanceof ApiError ? cause.message : 'The key could not be renamed. Try again.',
      );
    } finally {
      setSaving(false);
    }
  }

  async function revoke() {
    const key = pendingRevoke;
    if (key === null) return;
    setRevoking(true);
    setRevokeError(null);
    try {
      await apiRequest('DELETE', `${SESSION_API}/api-keys/${key.id}`);
      setPendingRevoke(null);
      setAnnouncement(`${key.prefix} is revoked. Requests carrying it now fail as unauthorized.`);
      state.reload();
      queueMicrotask(() => listHeading.current?.focus());
    } catch (cause) {
      setRevokeError(cause);
    } finally {
      setRevoking(false);
    }
  }

  const keys = state.data ?? [];

  return (
    <div className="lt-screen lt-settings-screen lt-keys-screen">
      <p className="lt-sr-only" role="status">
        {announcement}
      </p>

      {/*
        The one-time reveal, as a panel: Escape on a modal would destroy the only copy.
      */}
      {secret !== null && (
        <div className="lt-secret" ref={secretPanel} tabIndex={-1} role="alert">
          <h2>Copy this key now</h2>
          <p>
            This is the only time Looptake can show it. The API stores a SHA-256 digest of the key
            and cannot reverse it, so if this panel is closed without the key being saved, the
            only way forward is to revoke it and create another.
          </p>

          <div className="lt-copyfield">
            <code className="lt-mono">{secret.key}</code>
            <button type="button" className="lt-btn lt-btn-primary" onClick={() => void copy()}>
              {copied ? 'Copied' : 'Copy key'}
            </button>
          </div>

          <p className="lt-label lt-faint">
            Store it where the machine that uses it reads its secrets. Not in a repository, and
            not in a shell command, where it lands in history.
          </p>

          <button
            type="button"
            className="lt-btn lt-btn-quiet"
            onClick={() => {
              setSecret(null);
              queueMicrotask(() => listHeading.current?.focus());
            }}
          >
            Done, I have stored it
          </button>
        </div>
      )}

      <section aria-labelledby="lt-keys">
        <div className="lt-section-head">
          <h2 id="lt-keys" tabIndex={-1} ref={listHeading}>
            Keys
          </h2>
          <p className="lt-label lt-faint">
            Authenticate with <code className="lt-mono">Authorization: Bearer</code>. The{' '}
            <a href="/developers/reference">API reference</a> lists every endpoint and the scope
            it needs.
          </p>
        </div>

        {state.error != null && state.data === null ? (
          <Failed error={state.error} onRetry={state.reload} title="The keys could not load." />
        ) : state.data === null ? (
          <Loading label="Loading API keys" rows={2} />
        ) : keys.length === 0 ? (
          <Empty title="No keys yet">
            A key lets a script, the CLI or an agent act on this team without a password. Create
            one below with the narrowest set of scopes that does the job: a key that only reads
            analytics cannot publish, whatever happens to it.
          </Empty>
        ) : (
          <ul className={state.pending ? 'lt-rows lt-settings-list lt-refreshing' : 'lt-rows lt-settings-list'}>
            {keys.map((key) => {
              const reach = key.scopes.some((scope) => PUBLISHING_SCOPES.has(scope));
              // A revoked key authenticates nothing, so the two warnings that matter for a live
              // key are wrong on this one: it cannot publish and there is nothing left to revoke.
              const revoked = key.revokedAt !== null;
              return (
                <li key={key.id} className={revoked ? 'lt-row lt-row-muted' : 'lt-row'}>
                  <span className="lt-key-mark" aria-hidden="true">
                    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" focusable="false">
                      <circle cx="8" cy="15" r="4" />
                      <path d="M10.85 12.15 19 4M15.5 7.5l2.5 2.5M17 6l2 2" />
                    </svg>
                  </span>
                  <div className="lt-row-main">
                    {editing === key.id ? (
                      <div className="lt-field lt-key-name">
                        <label htmlFor={`lt-key-rename-${key.id}`}>
                          Name
                          <span className="lt-sr-only"> for {key.prefix}</span>
                        </label>
                        <input
                          id={`lt-key-rename-${key.id}`}
                          className="lt-input"
                          value={draftName}
                          maxLength={60}
                          autoFocus
                          disabled={saving}
                          onChange={(event) => setDraftName(event.target.value)}
                          onKeyDown={(event) => {
                            if (event.key === 'Enter') {
                              event.preventDefault();
                              void saveName(key);
                            }
                            if (event.key === 'Escape') setEditing(null);
                          }}
                          aria-invalid={renameError ? true : undefined}
                          aria-describedby={renameError ? `lt-key-rename-msg-${key.id}` : undefined}
                        />
                        {renameError && (
                          <p className="lt-field-msg" id={`lt-key-rename-msg-${key.id}`}>
                            {renameError}
                          </p>
                        )}
                      </div>
                    ) : (
                      <p className="lt-row-title">
                        {key.name}
                        <span className="lt-mono lt-key-prefix">{key.prefix}…</span>
                        {revoked ? (
                          <span className="lt-badge">Revoked {dateLabel(key.revokedAt)}</span>
                        ) : (
                          reach && (
                            <span className="lt-badge lt-badge-bad">
                              <span className="lt-badge-glyph" aria-hidden="true">
                                !
                              </span>
                              Can publish
                            </span>
                          )
                        )}
                      </p>
                    )}
                    <p className="lt-row-meta">
                      <span>Created {dateLabel(key.createdAt)}</span>
                      <span>Last used {agoLabel(key.lastUsedAt, 'never')}</span>
                      <span>
                        {key.scopes.length === 0
                          ? 'No scopes'
                          : `${key.scopes.length} ${key.scopes.length === 1 ? 'scope' : 'scopes'}`}
                      </span>
                    </p>
                    {key.scopes.length > 0 && (
                      <ul className="lt-chips">
                        {key.scopes.map((scope) => (
                          <li key={scope} className="lt-chip lt-mono">
                            {scope}
                          </li>
                        ))}
                      </ul>
                    )}
                  </div>
                  <div className="lt-row-actions">
                    {editing === key.id ? (
                      <>
                        <button
                          type="button"
                          className="lt-btn lt-btn-sm"
                          disabled={saving}
                          onClick={() => void saveName(key)}
                        >
                          {saving ? 'Saving…' : 'Save'}
                        </button>
                        <button
                          type="button"
                          className="lt-btn lt-btn-quiet lt-btn-sm"
                          disabled={saving}
                          onClick={() => setEditing(null)}
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      // No rename or revoke on a revoked key: the API refuses both.
                      !revoked && (
                        <>
                          <button
                            type="button"
                            className="lt-btn lt-btn-quiet lt-btn-sm"
                            onClick={() => {
                              setRenameError(null);
                              setDraftName(key.name);
                              setEditing(key.id);
                            }}
                          >
                            Rename
                            <span className="lt-sr-only"> {key.name}</span>
                          </button>
                          <button
                            type="button"
                            className="lt-btn lt-btn-quiet lt-btn-sm"
                            onClick={() => {
                              setRevokeError(null);
                              setPendingRevoke(key);
                            }}
                          >
                            Revoke
                            <span className="lt-sr-only"> {key.name}</span>
                          </button>
                        </>
                      )
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <section aria-labelledby="lt-new-key">
        <div className="lt-section-head">
          <h2 id="lt-new-key">Create a key</h2>
        </div>

        <form className="lt-panel" onSubmit={ask} noValidate>
          <div className="lt-field lt-key-name">
            <label htmlFor="lt-key-name">Name</label>
            <input
              id="lt-key-name"
              className="lt-input"
              value={name}
              maxLength={60}
              placeholder="CI publisher"
              onChange={(event) => setName(event.target.value)}
              aria-invalid={nameError ? true : undefined}
              aria-describedby={nameError ? 'lt-key-name-msg' : 'lt-key-name-hint'}
            />
            {nameError ? (
              <p className="lt-field-msg" id="lt-key-name-msg">
                {nameError}
              </p>
            ) : (
              <p className="lt-field-hint lt-faint" id="lt-key-name-hint">
                Name it after the thing that holds it, not after what it does. When a key has to
                be revoked in a hurry, the useful question is which machine goes quiet.
              </p>
            )}
          </div>

          <fieldset className="lt-scopes lt-key-env">
            <legend>Environment</legend>
            <p className="lt-field-hint lt-faint lt-scopes-lede">
              A test key does everything a live one does: it generates, renders, schedules and
              settles. The one thing it never does is reach a platform. Its posts are recorded as
              published and nothing appears on a real account, which makes it the right key to
              hand an agent or a CI job first.
            </p>
            <div className="lt-scope-group">
              {(
                [
                  { value: 'live', label: 'Live', hint: 'Publishes to the connected accounts.' },
                  { value: 'test', label: 'Test', hint: 'Reaches no platform, ever.' },
                ] as const
              ).map((option) => (
                <div key={option.value} className="lt-scope">
                  <input
                    id={`lt-key-env-${option.value}`}
                    type="radio"
                    name="lt-key-env"
                    value={option.value}
                    checked={environment === option.value}
                    onChange={() => setEnvironment(option.value)}
                  />
                  <label htmlFor={`lt-key-env-${option.value}`}>
                    <span className="lt-scope-name">{option.label}</span>
                    {option.value === 'live' && (
                      <span className="lt-badge lt-badge-bad">
                        <span className="lt-badge-glyph" aria-hidden="true">
                          !
                        </span>
                        Publishes to your audience
                      </span>
                    )}
                    <span className="lt-scope-grants">{option.hint}</span>
                  </label>
                </div>
              ))}
            </div>
          </fieldset>

          <fieldset className="lt-scopes">
            <legend>Scopes</legend>
            <p className="lt-field-hint lt-faint lt-scopes-lede">
              Nothing is selected. Choose only what this key has to do: scopes cannot be added to
              a key later, and a key with none can still call{' '}
              <code className="lt-mono">GET /me</code> to prove it is valid.
            </p>
            {/* Says why `posts:approve` is not offered. */}
            <p className="lt-field-hint lt-faint lt-scopes-lede">
              Approving a post is not on this list. A decision has to name the person who made it,
              and a key acts for a team, so no key can approve whatever scopes it holds. Reviewers
              approve while signed in, or through a review link you send them.
            </p>

            <div className="lt-row-actions lt-scopes-presets">
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                onClick={() =>
                  setChosen(
                    new Set(KEY_SCOPES.filter((scope) => scope.name.endsWith(':read')).map((s) => s.name)),
                  )
                }
              >
                Select every read scope
              </button>
              <button
                type="button"
                className="lt-btn lt-btn-ghost lt-btn-sm"
                onClick={() => setChosen(new Set())}
                disabled={chosen.size === 0}
              >
                Clear
              </button>
            </div>

            <div className="lt-scope-groups">
              {GROUPS.map((group) => (
                <div key={group.resource} className="lt-scope-group">
                  <p className="lt-scope-resource">{humanise(group.resource)}</p>
                  {group.scopes.map((scope) => {
                    const id = `scope-${scope.name.replace(':', '-')}`;
                    return (
                      <div key={scope.name} className="lt-scope">
                        <input
                          id={id}
                          type="checkbox"
                          checked={chosen.has(scope.name)}
                          onChange={() => toggle(scope.name)}
                        />
                        <label htmlFor={id}>
                          <span className="lt-mono lt-scope-name">{scope.name}</span>
                          {PUBLISHING_SCOPES.has(scope.name) && (
                            <span className="lt-badge lt-badge-bad">
                              <span className="lt-badge-glyph" aria-hidden="true">
                                !
                              </span>
                              Publishes to your audience
                            </span>
                          )}
                          {SPENDING_SCOPES.has(scope.name) && (
                            <span className="lt-badge lt-badge-warn">
                              <span className="lt-badge-glyph" aria-hidden="true">
                                !
                              </span>
                              Uses the plan
                            </span>
                          )}
                          <span className="lt-scope-grants">{scope.grants}</span>
                        </label>
                      </div>
                    );
                  })}
                </div>
              ))}
            </div>
          </fieldset>

          {createError != null && <Failed error={createError} title="The key was not created." />}

          <div className="lt-key-submit lt-settings-foot">
            <p className="lt-label lt-faint" aria-live="polite">
              <span className="lt-num">{selected.length}</span> of{' '}
              <span className="lt-num">{KEY_SCOPES.length}</span> scopes selected
              {publishes && '. This key will be able to publish.'}
              {spends && ' This key will be able to use the plan.'}
            </p>
            <button type="submit" className="lt-btn lt-btn-primary lt-btn-sm">
              Create key
            </button>
          </div>
        </form>
      </section>

      <Confirm
        open={confirming}
        title="Create this key?"
        confirmLabel="Create key"
        busyLabel="Creating"
        busy={creating}
        error={createError}
        cost={
          publishes ? (
            <>
              <strong>This key can publish under your brand.</strong> Anything it posts is
              public, and posting cannot be undone.
            </>
          ) : spends ? (
            <>
              <strong>This key can use the plan.</strong> Renders it starts count against this
              team&rsquo;s month.
            </>
          ) : (
            <>
              <strong>Read only.</strong> Nothing this key can call publishes or spends.
            </>
          )
        }
        onCancel={() => {
          if (creating) return;
          setConfirming(false);
          setCreatePassword('');
          setPasswordError(null);
        }}
        onConfirm={() => void create()}
      >
        <p>
          <strong>{name.trim() || 'This key'}</strong> will carry{' '}
          {selected.length === 0 ? 'no scopes' : `${selected.length} scopes`}:{' '}
          {selected.length === 0
            ? 'it can introspect itself and nothing else.'
            : selected.map((scope) => scope.name).join(', ')}
          .
        </p>
        <p>
          The key is shown once, on the next screen. Looptake stores only a digest of it, so it
          cannot be shown again afterwards by anybody, including us.
        </p>
        {/* The re-authentication, in the dialog rather than in the form, so it is typed at the
            moment of the act. A key outlives every session on this account: changing the password
            ends every cookie and leaves the key working, so the cookie alone must not be enough to
            mint one. */}
        <div className="lt-field">
          <label htmlFor="lt-key-password">Your account password</label>
          <input
            id="lt-key-password"
            className="lt-input"
            type="password"
            autoComplete="current-password"
            value={createPassword}
            onChange={(event) => setCreatePassword(event.target.value)}
            // A `<dialog>` is not a form, so Enter would otherwise do nothing in the one field a
            // person has to fill in to get past this step. The guard is the same one the confirm
            // button carries: a second press while the first is in flight mints a second key.
            onKeyDown={(event) => {
              if (event.key === 'Enter' && !creating) {
                event.preventDefault();
                void create();
              }
            }}
            aria-invalid={passwordError ? true : undefined}
            aria-describedby={passwordError ? 'lt-key-password-msg lt-key-password-why' : 'lt-key-password-why'}
          />
          {passwordError && (
            <p className="lt-field-msg" id="lt-key-password-msg" role="alert">
              {passwordError}
            </p>
          )}
          <p className="lt-label lt-faint" id="lt-key-password-why">
            A key keeps working after every session on this account has ended, including after a
            password change, so minting one asks for the password rather than the cookie.
          </p>
        </div>
      </Confirm>

      <Confirm
        open={pendingRevoke !== null}
        title={`Revoke ${pendingRevoke?.name ?? ''}?`}
        confirmLabel="Revoke key"
        busyLabel="Revoking"
        tone="danger"
        busy={revoking}
        error={revokeError}
        cost={
          <>
            <strong>Every request carrying it starts failing immediately</strong>, as
            unauthorized.
          </>
        }
        onCancel={() => {
          if (revoking) return;
          setPendingRevoke(null);
          setRevokeError(null);
        }}
        onConfirm={() => void revoke()}
      >
        <p>
          <span className="lt-mono">{pendingRevoke?.prefix}…</span> stops working the moment this
          is confirmed. Anything it scheduled stays scheduled, and anything it published stays
          published.
        </p>
        <p>
          If a script goes quiet after this, it was holding this key. Revoking cannot be undone;
          a replacement is a new key with a new value.
        </p>
      </Confirm>
    </div>
  );
}
