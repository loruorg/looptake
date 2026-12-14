/**
 * The account's own security: the password and the signed-in sessions, on one screen because
 * rotating a password ends the other sessions.
 *
 * `POST /api/session/password` revokes every session and mints a new one for this tab, so this
 * browser stays signed in and every other device is signed out; the panel says so before the
 * press. A 401 there means a wrong current password and is shown on that field.
 */
import { useId, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { ApiError, SESSION_API, apiRequest } from '../../lib/api';
import Confirm from './Confirm';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { bool, list, num, str } from './parse';
import { agoLabel, dateTimeLabel, int } from './format';
import { MIN_PASSWORD } from './password';

interface DeviceSession {
  readonly id: string;
  /** The one this browser is holding. Stated by the API, never guessed from a timestamp. */
  readonly current: boolean;
  readonly live: boolean;
  readonly userAgent: string | null;
  readonly ipAddress: string | null;
  readonly createdAt: string | null;
  readonly lastSeenAt: string | null;
  readonly revokedAt: string | null;
}

interface Sessions {
  readonly rows: readonly DeviceSession[];
  /**
   * How many other sessions are live, from the API (not counted from `rows`, which is capped).
   */
  readonly liveElsewhere: number;
  /**
   * Whether `rows` is the full list or the most recent `limit` of a longer one.
   */
  readonly truncated: boolean;
  /** The cap the API applied to `rows`. Rendered rather than retyped. */
  readonly limit: number;
}

function readSession(row: unknown): DeviceSession {
  return {
    id: str(row, 'id') ?? '',
    current: bool(row, 'current'),
    // Defaulting to live would draw a revoked session as a device somebody is still signed in on,
    // which is the one direction of this mistake that hides a problem.
    live: bool(row, 'live'),
    userAgent: str(row, 'userAgent'),
    ipAddress: str(row, 'ipAddress'),
    createdAt: str(row, 'createdAt'),
    lastSeenAt: str(row, 'lastSeenAt'),
    revokedAt: str(row, 'revokedAt'),
  };
}

/**
 * A readable name for a user agent, or null. Deliberately shallow; the raw string is always shown
 * beneath. Order matters: Chromium browsers also name Safari, and Edge names both.
 */
function deviceLabel(userAgent: string | null): string | null {
  // Null is a different sentence from "nothing matched", and the caller draws them differently: a
  // session with no user agent recorded is not an unrecognised browser, it is a row with nothing
  // to recognise. Saying the second about the first would put a faintly alarming label on the
  // ordinary case of a client that sent no header.
  if (userAgent === null) return null;
  const browser =
    [
      ['Edg/', 'Edge'],
      ['OPR/', 'Opera'],
      ['Firefox/', 'Firefox'],
      ['Chrome/', 'Chrome'],
      ['Safari/', 'Safari'],
    ].find(([needle]) => userAgent.includes(needle))?.[1] ?? null;
  const platform =
    [
      ['iPhone', 'iPhone'],
      ['iPad', 'iPad'],
      ['Android', 'Android'],
      ['Macintosh', 'Mac'],
      ['Windows', 'Windows'],
      ['Linux', 'Linux'],
    ].find(([needle]) => userAgent.includes(needle))?.[1] ?? null;

  if (browser && platform) return `${browser} on ${platform}`;
  return browser ?? platform;
}

export default function AccountSecurity() {
  const sessions = useLoad<Sessions>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/sessions`, { signal }).then((data) => ({
        rows: list(data, 'sessions').map(readSession),
        liveElsewhere: num(data, 'liveElsewhere'),
        truncated: bool(data, 'truncated'),
        limit: num(data, 'limit'),
      })),
    [],
  );

  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [repeat, setRepeat] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [currentError, setCurrentError] = useState<string | null>(null);
  const [nextError, setNextError] = useState<string | null>(null);
  const [changed, setChanged] = useState<number | null>(null);
  const [announcement, setAnnouncement] = useState<string | null>(null);

  const [confirming, setConfirming] = useState(false);
  const [revoking, setRevoking] = useState(false);
  const [revokeError, setRevokeError] = useState<unknown>(null);

  const currentId = useId();
  const nextId = useId();
  const repeatId = useId();
  const doneHeading = useRef<HTMLHeadingElement>(null);
  const currentField = useRef<HTMLInputElement>(null);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;

    setCurrentError(null);
    setNextError(null);
    setError(null);

    if (current.length === 0) {
      setCurrentError('Type the password you sign in with now.');
      return;
    }
    // Checked here so a typo costs nothing. The API never sees this field: it takes one new
    // password, and a second box that disagreed with the first would otherwise set the one the
    // person typed second and could not read back.
    if (next !== repeat) {
      setNextError('The two new passwords are different.');
      return;
    }
    if (next.length < MIN_PASSWORD) {
      setNextError(`Use at least ${MIN_PASSWORD} characters. Length is the only rule.`);
      return;
    }
    if (next === current) {
      setNextError('That is the password you already have. Choose a different one.');
      return;
    }

    setBusy(true);
    try {
      const result = await apiRequest<unknown>('POST', `${SESSION_API}/password`, {
        body: { currentPassword: current, newPassword: next },
      });
      // Cleared immediately. Three password fields left populated in the DOM after a successful
      // change is the old password and the new one sitting in a form a shared screen still shows.
      setCurrent('');
      setNext('');
      setRepeat('');
      setChanged(num(result, 'sessionsEnded'));
      setAnnouncement('Your password is changed and the other devices are signed out.');
      // Every other row is now revoked, and the cookie this tab holds is a new one. Reloading is
      // what keeps the list below from describing a state that ended a moment ago.
      sessions.reload();
      // The heading it lands on is rendered by this same update, so focus moves on the next frame
      // rather than at this line.
      window.setTimeout(() => doneHeading.current?.focus(), 0);
    } catch (cause) {
      if (cause instanceof ApiError && cause.type === 'unauthorized') {
        // Cleared and refocused, because the field is both the cause and the remedy. Focus has to
        // move: the press was on the submit button, the message lands three fields above it, and a
        // `role="alert"` on a field message would announce it to somebody who then has to go
        // looking for what it is about.
        setCurrentError('That is not your current password.');
        setCurrent('');
        window.setTimeout(() => currentField.current?.focus(), 0);
      } else {
        // Not cleared. A network failure or a 500 says nothing about what was typed, and making
        // somebody retype a long passphrase because the request did not arrive is a punishment for
        // our problem.
        setError(cause);
      }
    } finally {
      setBusy(false);
    }
  }

  async function signOutOthers() {
    setRevoking(true);
    setRevokeError(null);
    try {
      const result = await apiRequest<unknown>('DELETE', `${SESSION_API}/sessions/others`);
      const ended = num(result, 'revoked');
      setConfirming(false);
      setAnnouncement(
        ended === 1 ? 'One other session was signed out.' : `${int(ended)} other sessions were signed out.`,
      );
      sessions.reload();
    } catch (cause) {
      setRevokeError(cause);
    } finally {
      setRevoking(false);
    }
  }

  const rows = sessions.data?.rows ?? [];
  const liveElsewhere = sessions.data?.liveElsewhere ?? 0;
  const truncated = sessions.data?.truncated ?? false;
  const limit = sessions.data?.limit ?? 0;

  return (
    <div className="lt-screen lt-security">
      <p className="lt-sr-only" role="status">
        {announcement}
      </p>

      <section className="lt-panel" aria-labelledby="lt-security-password">
        <h2 id="lt-security-password">Change your password</h2>

        {changed === null ? (
          <>
            <p className="lt-dim">
              Looptake asks for the password you have now as well as the one you want. The session
              cookie in this browser is enough to use the account and deliberately not enough to
              replace the credential behind it, so a borrowed laptop cannot lock you out of your
              own account.
            </p>
            <p className="lt-note">
              Changing it signs out every session, including this one. This browser is given a new
              session in the same step, so you stay where you are; every other device has to sign
              in again with the new password.
            </p>

            <form className="lt-security-form" onSubmit={submit} noValidate>
              <div className="lt-field">
                <label htmlFor={currentId}>Current password</label>
                <input
                  id={currentId}
                  ref={currentField}
                  className="lt-input"
                  type="password"
                  autoComplete="current-password"
                  value={current}
                  onChange={(event) => setCurrent(event.target.value)}
                  aria-invalid={currentError ? true : undefined}
                  aria-describedby={currentError ? `${currentId}-msg` : undefined}
                />
                {currentError && (
                  <p className="lt-field-msg" id={`${currentId}-msg`}>
                    {currentError}
                  </p>
                )}
              </div>

              <div className="lt-field">
                <label htmlFor={nextId}>New password</label>
                <input
                  id={nextId}
                  className="lt-input"
                  type="password"
                  /* The attribute that makes a password manager offer to generate one, which is
                     the highest-value thing this form can do for the account. */
                  autoComplete="new-password"
                  minLength={MIN_PASSWORD}
                  value={next}
                  onChange={(event) => setNext(event.target.value)}
                  aria-invalid={nextError ? true : undefined}
                  aria-describedby={nextError ? `${nextId}-msg` : `${nextId}-hint`}
                />
                {nextError ? (
                  <p className="lt-field-msg" id={`${nextId}-msg`}>
                    {nextError}
                  </p>
                ) : (
                  <p className="lt-field-hint lt-faint" id={`${nextId}-hint`}>
                    At least {MIN_PASSWORD} characters. No symbol requirements.
                  </p>
                )}
              </div>

              <div className="lt-field">
                <label htmlFor={repeatId}>New password again</label>
                <input
                  id={repeatId}
                  className="lt-input"
                  type="password"
                  autoComplete="new-password"
                  value={repeat}
                  onChange={(event) => setRepeat(event.target.value)}
                />
              </div>

              {error != null && <Failed error={error} title="The password was not changed." />}

              <p className="lt-row-actions">
                {/* `aria-disabled` and a guard rather than `disabled`, for the reason `Confirm.tsx`
                    states: this is the button whose own press would remove the focus from under a
                    keyboard user, leaving the answer with nothing pointing at it. */}
                <button
                  type="submit"
                  className="lt-btn lt-btn-primary"
                  aria-busy={busy}
                  aria-disabled={busy}
                >
                  {busy ? 'Changing' : 'Change password and sign out other devices'}
                </button>
              </p>
            </form>
          </>
        ) : (
          <>
            <h3 tabIndex={-1} ref={doneHeading}>
              Your password is changed
            </h3>
            <p className="lt-dim">
              {/* One and zero take the same sentence. Zero is unreachable — the session this
                  request arrived on was live by definition, so the count is at least one — and the
                  plural sentence would read "0 sessions ended, this browser among them", which is
                  a claim rather than a number. */}
              {changed <= 1
                ? 'This browser has been given a new session, so nothing else here needs doing. Every other device has to sign in again with the new password.'
                : `${int(changed)} sessions ended, this browser among them. This one has been given a new session; every other device has to sign in again.`}
            </p>
            <p className="lt-label lt-faint">
              If you changed it because it may have leaked, this is the moment the copies stopped
              working. Nobody at Looptake can read a password back to you, so keep the new one where
              you keep the rest. API keys are not affected and go on working:{' '}
              <a href="/app/settings/developers">review them</a> if somebody else may have been
              signed in.
            </p>
          </>
        )}
      </section>

      <section className="lt-panel" aria-labelledby="lt-security-sessions">
        <h2 id="lt-security-sessions">Where you are signed in</h2>
        <p className="lt-dim">
          This device first, then the rest by most recent activity, including the ones that have
          already ended. A session slides its own expiry while it is in use, so one that is still
          listed as signed in is one somebody could still be using.
        </p>
        {/* Only when the list is capped; the count below is not, so the two can differ. */}
        {truncated && (
          <p className="lt-label lt-faint">
            Showing the {int(limit)} most recently active. Older rows are not listed; the count
            below is all of them.
          </p>
        )}

        {sessions.error != null && sessions.data === null && (
          <Failed
            error={sessions.error}
            onRetry={sessions.reload}
            title="Looptake could not list your sessions."
          />
        )}

        {sessions.data === null && sessions.error == null && (
          <Loading label="Checking where you are signed in" rows={2} height="4.5rem" />
        )}

        {sessions.data !== null && rows.length === 0 && (
          <Empty title="No sessions">
            Nothing is signed in, which cannot be true while you are reading this. Reload the page.
          </Empty>
        )}

        {rows.length > 0 && (
          // Dimmed rather than replaced by a skeleton while the next answer is in flight, which is
          // what `.lt-refreshing` is for: this list is reloaded immediately after a password change
          // and after signing the other devices out, and collapsing it both times would make the
          // screen jump at the exact moment somebody is checking what just happened.
          <ul className={sessions.pending ? 'lt-rows lt-refreshing' : 'lt-rows'}>
            {rows.map((row) => {
              const label = deviceLabel(row.userAgent);
              return (
                <li
                  key={row.id}
                  className={row.live ? 'lt-row' : 'lt-row lt-row-muted'}
                >
                  <div className="lt-row-main">
                    <p className="lt-row-title">
                      {label ?? (row.userAgent === null ? 'No browser recorded' : 'Unrecognised browser')}
                      {row.current && <span className="lt-pill lt-pill-accent">This device</span>}
                      {!row.live && <span className="lt-pill">Signed out</span>}
                    </p>
                    <p className="lt-row-meta">
                      {row.live
                        ? `Last used ${agoLabel(row.lastSeenAt)}`
                        : `Ended ${agoLabel(row.revokedAt, 'when it expired')}`}
                      {row.ipAddress !== null && (
                        <>
                          {' from '}
                          <span className="lt-mono">{row.ipAddress}</span>
                        </>
                      )}
                      {row.createdAt !== null && `. Started ${dateTimeLabel(row.createdAt)}`}
                    </p>
                    {row.userAgent !== null && (
                      <p className="lt-row-agent lt-faint lt-mono">{row.userAgent}</p>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        )}

        {sessions.data !== null && (
          <>
            <hr className="lt-seam" />
            <p className="lt-dim">
              {liveElsewhere === 0
                ? 'Nothing else is signed in. There is nothing to end.'
                : liveElsewhere === 1
                  ? 'One other session is signed in. Ending it does not change your password, so anybody who knows the password can sign in again.'
                  : `${int(liveElsewhere)} other sessions are signed in. Ending them does not change your password, so anybody who knows the password can sign in again.`}
            </p>
            {/* Not drawn rather than disabled; the sentence above says why. */}
            {liveElsewhere > 0 && (
              <p className="lt-row-actions">
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet"
                  onClick={() => setConfirming(true)}
                >
                  Sign out other devices
                </button>
              </p>
            )}
          </>
        )}
      </section>

      <section className="lt-panel" aria-labelledby="lt-security-totp">
        <h2 id="lt-security-totp">Two-factor authentication</h2>
        <p className="lt-dim">
          A code from a device in your pocket, asked for as well as the password. It is set up per
          person rather than per team, and it is the one control here that survives the password
          leaking.
        </p>
        <p className="lt-row-actions">
          <a className="lt-btn lt-btn-quiet" href="/app/security/totp">
            Set up two-factor authentication
          </a>
        </p>
      </section>

      <Confirm
        open={confirming}
        title="Sign out your other devices?"
        confirmLabel="Sign them out"
        busyLabel="Signing out"
        cancelLabel="Keep them"
        tone="danger"
        busy={revoking}
        error={revokeError}
        cost={
          // Not a count of the rows in the list above, which is capped, but the count the API
          // sends — this is the number of sessions that stop being signed in, and it is the whole
          // cost of pressing the button. A destructive confirm that understates its own cost is
          // the worst thing this screen could do.
          liveElsewhere === 1
            ? 'One signed-in session ends. This browser is not affected.'
            : `${int(liveElsewhere)} signed-in sessions end. This browser is not affected.`
        }
        onCancel={() => setConfirming(false)}
        onConfirm={() => void signOutOthers()}
      >
        <p>
          Everywhere else this account is signed in gets signed out and has to sign in again with
          the password. Anything scheduled or in progress is unaffected, because work belongs to
          the workspace rather than to the browser that started it.
        </p>
        <p>
          This does not change the password. If it may have leaked, change it above instead: that
          ends these sessions too, and stops the leaked copy from opening new ones.
        </p>
        {/* Named because it is the one thing a password change does not reach, and this dialog is
            where the sentence above sends somebody who thinks they have been broken into. A key
            outlives every session and goes on publishing; the honest instruction is to look at the
            list. `keys.rs` carries the argument for why a rotation does not revoke them. */}
        <p>
          Neither this nor a password change touches API keys. A key keeps working after every
          session has ended, so if somebody else may have been signed in, check{' '}
          <a href="/app/settings/developers">your API keys</a> as well.
        </p>
      </Confirm>
    </div>
  );
}
