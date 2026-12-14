/**
 * Two-factor authentication: enrolment, and the challenge at sign-in (`AuthForm.tsx` sends people
 * here on `totpRequired`). The first request decides which of three states to show.
 *
 * TOTP is HMAC-SHA-1, six digits, 30-second step, one step of tolerance. All secrets are minted on
 * the server. No QR code: the secret is shown in groups with a copy control and an `otpauth:` link.
 */
import { useEffect, useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { ApiError, SESSION_API, apiErrorMessage, apiRequest } from '../../lib/api';
import { saveBlob } from './download';
import { Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { num, str, strings } from './parse';
import { nextParam } from './query';
import { dateLabel, int } from './format';

const CODE_LENGTH = 6;

/**
 * The longest a recovery code can be: ten alphanumerics with a hyphen in the middle. The server
 * decides validity; this only stops a pasted file.
 */
const RECOVERY_CODE_MAX = 11;

type Step = 'status' | 'secret' | 'codes' | 'done';

interface Status {
  /** `unenrolled`, `enrolled`, or `challenge` when a sign-in is waiting on a code. */
  readonly state: string;
  readonly enrolledAt: string | null;
  /**
   * Unspent recovery codes, or null when the API did not say (null, not zero, which would claim
   * none are left).
   */
  readonly recoveryCodesRemaining: number | null;
}

/**
 * Whether this page was reached by redeeming a recovery code (`?recovered=1` from
 * `POST /session/totp/challenge`). Null on the server.
 */
function arrivedByRecoveryCode(): boolean {
  if (typeof window === 'undefined') return false;
  return new URLSearchParams(window.location.search).get('recovered') === '1';
}

interface Enrolment {
  readonly secret: string;
  readonly uri: string | null;
}

/** The shared secret in groups of four, which is how a person types it without losing their place. */
function grouped(secret: string): string {
  return secret.replace(/\s+/g, '').replace(/(.{4})/g, '$1 ').trim();
}

/**
 * What a failed disable says. Here `unauthorized` means a wrong password (the user is signed in)
 * and `conflict` means another tab already removed the factor; other types use the shared copy.
 */
/**
 * What went wrong starting an enrolment. On conflict, a confirmed factor exists and must be
 * removed first, via the panel below.
 */
function startMessage(cause: unknown): string {
  if (cause instanceof ApiError) {
    if (cause.type === 'unauthorized') return 'That is not the password for this account.';
    if (cause.type === 'conflict') {
      return 'This account already has an authenticator. Turn the current one off below, then set the new one up.';
    }
  }
  return apiErrorMessage(cause);
}

function disableMessage(cause: unknown): string {
  if (cause instanceof ApiError) {
    if (cause.type === 'unauthorized') return 'That is not the password for this account.';
    if (cause.type === 'conflict') {
      return 'There is no second factor on this account to turn off. It may already be off in another tab.';
    }
  }
  return apiErrorMessage(cause);
}

export default function TotpEnrol() {
  const status = useLoad<Status>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/totp`, { signal }).then((data) => {
        // -1 as the sentinel, mapped to null below: see `Status.recoveryCodesRemaining` for why
        // the missing case must not render as "none left".
        const remaining = num(data, 'recoveryCodesRemaining', -1);
        return {
          state: str(data, 'status') ?? 'unenrolled',
          enrolledAt: str(data, 'enrolledAt'),
          recoveryCodesRemaining: remaining < 0 ? null : remaining,
        };
      }),
    [],
  );
  const recovered = useMemo(arrivedByRecoveryCode, []);

  const [step, setStep] = useState<Step>('status');
  const [enrolment, setEnrolment] = useState<Enrolment | null>(null);
  const [codes, setCodes] = useState<readonly string[]>([]);
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [codeError, setCodeError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [saved, setSaved] = useState(false);
  const [announcement, setAnnouncement] = useState<string | null>(null);
  // Turning the factor off is its own small state machine, deliberately not sharing `busy` and
  // `error` with enrolment. The two can be on screen at once — the panel that offers "replace the
  // authenticator" is the panel above this one — and one shared error would print a failed disable
  // under the enrol button.
  const [startPassword, setStartPassword] = useState('');
  const [startError, setStartError] = useState<string | null>(null);
  const [disarming, setDisarming] = useState(false);
  const [disablePassword, setDisablePassword] = useState('');
  const [disableBusy, setDisableBusy] = useState(false);
  const [disableError, setDisableError] = useState<string | null>(null);
  const stepHeading = useRef<HTMLHeadingElement>(null);

  // Each step replaces the screen, so focus follows it.
  useEffect(() => {
    if (step === 'status') return;
    stepHeading.current?.focus();
  }, [step]);

  const challenge = status.data?.state === 'challenge';

  async function start(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    if (startPassword.length === 0) {
      // Caught here so an empty field does not spend one of the shared sign-in bucket's attempts.
      // It is not a guess at the password rules — the server owns those.
      setStartError('Enter your account password to set up two-factor authentication.');
      return;
    }
    setBusy(true);
    setError(null);
    setStartError(null);
    try {
      const result = await apiRequest<unknown>('POST', `${SESSION_API}/totp/enrol`, {
        body: { password: startPassword },
      });
      // Cleared on the way out rather than left in a field the browser may offer to save.
      setStartPassword('');
      const secret = str(result, 'secret');
      if (secret === null) throw new Error('no secret');
      setEnrolment({ secret, uri: str(result, 'otpauthUri') });
      setCode('');
      setStep('secret');
    } catch (cause) {
      // A wrong password is a field-level answer, not a panel-level one: `apiErrorMessage` renders
      // `unauthorized` as "You need to be signed in for this step", which is the wrong sentence
      // for somebody who is signed in and mistyped. The same reason `disableMessage` exists.
      if (cause instanceof ApiError && (cause.type === 'unauthorized' || cause.type === 'conflict')) {
        setStartError(startMessage(cause));
      } else {
        setError(cause);
      }
    } finally {
      setBusy(false);
    }
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;

    const typed = code.trim().toLowerCase();
    const digits = typed.replace(/\D/g, '');

    // Enrolment is only ever the authenticator: there are no recovery codes yet, and this is the
    // request that mints them.
    if (!challenge) {
      if (digits.length !== CODE_LENGTH) {
        setCodeError(`Enter the ${CODE_LENGTH} digits your authenticator is showing right now.`);
        return;
      }
    } else if (/^\d+$/.test(typed)) {
      if (typed.length !== CODE_LENGTH) {
        setCodeError(`An authenticator code is ${CODE_LENGTH} digits. A recovery code has letters and a hyphen.`);
        return;
      }
    } else if (typed.length < CODE_LENGTH) {
      // Anything that is not all digits is being offered as a recovery code. Whether it is a real
      // one is the server's question and only the server's — this check exists so an empty field
      // does not cost a round trip, not to guess at the format.
      setCodeError('Enter the six digits from your authenticator, or one of your recovery codes.');
      return;
    }

    setCodeError(null);
    setError(null);
    setBusy(true);
    try {
      if (challenge) {
        // Finishing a sign-in: a full navigation to the server's `next`, since this response sets
        // the session cookie. Sends `typed`, so a recovery code is accepted too.
        const result = await apiRequest<unknown>('POST', `${SESSION_API}/totp/challenge`, {
          body: { code: typed },
        });
        // `?next=` (an invite, an app asking for consent) wins over the plain landing. The
        // server's other answer, after a recovery code, wins over `?next=`: that person has to
        // replace their codes first.
        const landing = str(result, 'next') ?? '/app';
        window.location.assign(landing === '/app' ? (nextParam() ?? landing) : landing);
        return;
      }

      const result = await apiRequest<unknown>('POST', `${SESSION_API}/totp/verify`, {
        body: { code: digits },
      });
      setCodes(strings(result, 'recoveryCodes'));
      setStep('codes');
      setAnnouncement('Two-factor authentication is on. Save your recovery codes.');
    } catch (cause) {
      setError(cause);
      setCode('');
    } finally {
      setBusy(false);
    }
  }

  /// Take the second factor off, with the account password.
  async function disableFactor(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (disableBusy) return;

    if (disablePassword.length === 0) {
      // Caught here so an empty field does not spend one of the shared sign-in bucket's attempts.
      // It is not a guess at the password rules — the server owns those.
      setDisableError('Enter your account password to turn the second factor off.');
      return;
    }

    setDisableError(null);
    setDisableBusy(true);
    try {
      const result = await apiRequest<unknown>('POST', `${SESSION_API}/totp/disable`, {
        body: { password: disablePassword },
      });
      const discarded = num(result, 'recoveryCodesDiscarded', 0);
      setDisarming(false);
      // Cleared on the way out rather than left in a field the browser may offer to save.
      setDisablePassword('');
      setAnnouncement(
        discarded === 1
          ? 'Two-factor authentication is off. One unused recovery code was destroyed with it.'
          : `Two-factor authentication is off. ${int(discarded)} unused recovery codes were destroyed with it.`,
      );
      // The panel above this one is rendered from `status`, so it has to be re-read rather than
      // guessed at: the screen must not go on offering to replace an authenticator that is gone.
      status.reload();
    } catch (cause) {
      setDisableError(disableMessage(cause));
    } finally {
      setDisableBusy(false);
    }
  }

  function download() {
    const body = [
      'Looptake recovery codes',
      'Each code works once. Keep them where you keep your passwords, not on the device that holds your authenticator.',
      '',
      ...codes,
      '',
    ].join('\n');
    saveBlob(new Blob([body], { type: 'text/plain' }), 'looptake-recovery-codes.txt');
    setAnnouncement('The recovery codes are downloading.');
  }

  async function copyCodes() {
    try {
      await navigator.clipboard.writeText(codes.join('\n'));
      setCopied(true);
      setAnnouncement('The recovery codes are on your clipboard.');
    } catch {
      setAnnouncement('Copying was blocked. Use the download instead, or select the codes.');
    }
  }

  if (status.error != null && status.data === null) {
    return (
      <Failed
        error={status.error}
        onRetry={status.reload}
        title="Looptake could not check your sign-in settings."
      />
    );
  }

  if (status.data === null) {
    return <Loading label="Checking two-factor authentication" rows={2} height="5rem" />;
  }

  return (
    <div className="lt-screen lt-totp">
      <p className="lt-sr-only" role="status">
        {announcement}
      </p>

      {step === 'status' && challenge && (
        <section className="lt-panel" aria-labelledby="lt-totp-challenge">
          <h2 id="lt-totp-challenge">Enter your code to finish signing in</h2>
          <p className="lt-dim">
            Open the authenticator app holding this account and type the six digits it is showing.
            A code lasts 30 seconds; one either side of the current one is accepted, so a slow
            clock is not a lockout.
          </p>
          <CodeForm
            allowRecovery
            busy={busy}
            code={code}
            codeError={codeError}
            error={error}
            label="Sign in"
            onChange={setCode}
            onSubmit={submit}
          />
          <p className="lt-label lt-faint">
            Lost the device? A recovery code works in this field, once, and it is spent
            afterwards. If both are gone, only the digests are stored here, so nobody can read a
            code back to you.{' '}
            <a href="/app/recover">what to do when you cannot sign in</a> says who to write to
            instead.
          </p>
        </section>
      )}

      {step === 'status' && !challenge && (
        <section className="lt-panel" aria-labelledby="lt-totp-intro">
          <h2 id="lt-totp-intro">
            {status.data.state === 'enrolled'
              ? 'Two-factor authentication is on'
              : 'Add a second factor'}
          </h2>

          {status.data.state === 'enrolled' ? (
            <>
              {recovered && (
                <div className="lt-note" role="status">
                  <p>
                    <strong>You signed in with a recovery code.</strong> That code is spent, and
                    the authenticator this account is enrolled with is still the only other thing
                    a sign-in accepts. If it is gone, replace it here and now: the codes are a
                    finite set, and the sign-in after the last one has no way through.
                  </p>
                </div>
              )}
              <p className="lt-dim">
                On since {dateLabel(status.data.enrolledAt)}. Signing in on a new device asks for
                a six-digit code as well as the password.
              </p>
              <RecoveryCodesLeft remaining={status.data.recoveryCodesRemaining} />
              <p className="lt-dim">
                Replacing the authenticator is two steps, and it is two steps on purpose: turn the
                current factor off below, which asks for your password, then set the new one up.
                Nothing can take this factor off without the password, so being signed in here is
                not enough to replace it.
              </p>
            </>
          ) : (
            <>
              <p className="lt-dim">
                This account can publish under your brand and use your plan. A password
                that leaks is enough to do both; a password plus a code from a device in your
                pocket is not.
              </p>
              <p className="lt-dim">
                You will need an authenticator app. Looptake uses the standard algorithm, so any of
                them works: six digits, a new one every 30 seconds.
              </p>
            </>
          )}

          {error != null && <Failed error={error} title="That did not start." />}

          {/* No start form while a factor is confirmed: the API refuses it. The panel below is the way out. */}
          {status.data.state !== 'enrolled' && (
            <form className="lt-form-row" onSubmit={(event) => void start(event)} noValidate>
              <div className="lt-field">
                <label htmlFor="lt-totp-on-password">Your account password</label>
                <input
                  id="lt-totp-on-password"
                  className="lt-input"
                  type="password"
                  autoComplete="current-password"
                  value={startPassword}
                  onChange={(event) => setStartPassword(event.target.value)}
                  aria-invalid={startError ? true : undefined}
                  aria-describedby={startError ? 'lt-totp-on-msg lt-totp-on-why' : 'lt-totp-on-why'}
                />
                {startError && (
                  <p className="lt-field-msg" id="lt-totp-on-msg" role="alert">
                    {startError}
                  </p>
                )}
                <p className="lt-label lt-faint" id="lt-totp-on-why">
                  The password, for the same reason turning it off needs one: a second factor
                  decides who gets in, and being signed in is not the same as being you.
                </p>
              </div>

              <p className="lt-row-actions lt-totp-action">
                <button type="submit" className="lt-btn lt-btn-primary" aria-busy={busy}>
                  {busy ? 'Starting' : 'Start setup'}
                </button>
              </p>
            </form>
          )}
        </section>
      )}

      {step === 'status' && !challenge && status.data.state === 'enrolled' && (
        <section className="lt-panel lt-totp-off" aria-labelledby="lt-totp-off-head">
          <h2 id="lt-totp-off-head">Turn off two-factor</h2>
          <p className="lt-dim">
            This removes the second factor and destroys the recovery codes issued with it. After
            that the password on its own signs this account in, and this account can publish under
            your brand and use your plan.
          </p>
          <p className="lt-dim">
            It is also the way out of a lost authenticator. Replacing the device needs a code from
            the device, so if that is gone: turn the factor off here, then set the new one up. You
            will need your password either way, and never a code.
          </p>

          {!disarming ? (
            <p className="lt-row-actions lt-totp-action">
              <button
                type="button"
                className="lt-btn lt-btn-quiet"
                onClick={() => {
                  setDisarming(true);
                  setDisableError(null);
                }}
              >
                Turn it off
              </button>
            </p>
          ) : (
            <form className="lt-form-row" onSubmit={(event) => void disableFactor(event)} noValidate>
              <div className="lt-field">
                <label htmlFor="lt-totp-off-password">Your account password</label>
                <input
                  id="lt-totp-off-password"
                  className="lt-input"
                  type="password"
                  autoComplete="current-password"
                  value={disablePassword}
                  onChange={(event) => setDisablePassword(event.target.value)}
                  aria-invalid={disableError ? true : undefined}
                  aria-describedby={
                    disableError ? 'lt-totp-off-msg lt-totp-off-why' : 'lt-totp-off-why'
                  }
                />
                {disableError && (
                  <p className="lt-field-msg" id="lt-totp-off-msg" role="alert">
                    {disableError}
                  </p>
                )}
                <p className="lt-label lt-faint" id="lt-totp-off-why">
                  The password, because being signed in is not the same as being you. A code from
                  the authenticator is deliberately not accepted here: asking for one would lock
                  out the person this exists for.
                </p>
              </div>

              <p className="lt-row-actions">
                <button type="submit" className="lt-btn lt-btn-danger" aria-busy={disableBusy}>
                  {disableBusy ? 'Turning it off' : 'Turn off two-factor'}
                </button>
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet"
                  onClick={() => {
                    setDisarming(false);
                    setDisablePassword('');
                    setDisableError(null);
                  }}
                >
                  Keep it on
                </button>
              </p>
            </form>
          )}
        </section>
      )}

      {step === 'secret' && enrolment !== null && (
        <section className="lt-panel" aria-labelledby="lt-totp-secret">
          <h2 id="lt-totp-secret" tabIndex={-1} ref={stepHeading}>
            Add the key to your authenticator
          </h2>
          <p className="lt-dim">
            Type this key into the app, or open the link below on the device that holds it. The
            key is what generates the codes, so treat it like the password itself.
          </p>

          <div className="lt-copyfield">
            <code className="lt-mono">{grouped(enrolment.secret)}</code>
            <button
              type="button"
              className="lt-btn lt-btn-quiet"
              onClick={() => {
                void navigator.clipboard
                  ?.writeText(enrolment.secret)
                  .then(() => {
                    setCopied(true);
                    setAnnouncement('The key is on your clipboard.');
                  })
                  .catch(() => setAnnouncement('Copying was blocked. Type the key instead.'));
              }}
            >
              {copied ? 'Copied' : 'Copy key'}
            </button>
          </div>

          {enrolment.uri && (
            <p className="lt-label lt-faint">
              On a phone:{' '}
              <a href={enrolment.uri}>open this account in your authenticator</a>. On a desktop,
              type the key above.
            </p>
          )}

          <hr className="lt-seam lt-totp-seam" />

          <h3>Confirm it works</h3>
          <p className="lt-dim">
            Enter the six digits the app is showing now. Nothing is turned on until a code from
            your device is accepted, so a mistyped key fails here rather than at the next sign-in.
          </p>

          <CodeForm
            busy={busy}
            code={code}
            codeError={codeError}
            error={error}
            label="Turn on two-factor"
            onChange={setCode}
            onSubmit={submit}
          />
        </section>
      )}

      {step === 'codes' && (
        <section className="lt-secret" aria-labelledby="lt-totp-codes">
          <h2 id="lt-totp-codes" tabIndex={-1} ref={stepHeading}>
            Save your recovery codes
          </h2>
          <p>
            This is the only time these are shown. Each one signs you in once if the authenticator
            is lost, and Looptake stores only their digests, so nobody here can read them back to
            you afterwards.
          </p>

          {codes.length === 0 ? (
            <p>
              Two-factor authentication is on, but no recovery codes came back. Ask support to
              issue a set before you are without the device.
            </p>
          ) : (
            <ul className="lt-codes">
              {codes.map((entry) => (
                <li key={entry} className="lt-mono">
                  {entry}
                </li>
              ))}
            </ul>
          )}

          <div className="lt-row-actions">
            <button type="button" className="lt-btn lt-btn-primary" onClick={download}>
              Download the codes
            </button>
            <button type="button" className="lt-btn lt-btn-quiet" onClick={() => void copyCodes()}>
              {copied ? 'Copied' : 'Copy all'}
            </button>
          </div>

          <label className="lt-saved">
            <input type="checkbox" checked={saved} onChange={() => setSaved(!saved)} />
            <span>I have saved these somewhere I can reach without this device.</span>
          </label>

          <button
            type="button"
            className="lt-btn lt-btn-quiet"
            disabled={!saved}
            onClick={() => setStep('done')}
          >
            Finish
          </button>
        </section>
      )}

      {step === 'done' && (
        <section className="lt-panel" aria-labelledby="lt-totp-done">
          <h2 id="lt-totp-done" tabIndex={-1} ref={stepHeading}>
            Two-factor authentication is on
          </h2>
          <p className="lt-dim">
            The next sign-in on a new device asks for a code as well as the password. Existing
            sessions are unaffected.
          </p>
          <p className="lt-row-actions lt-totp-action">
            <a className="lt-btn lt-btn-quiet" href="/app/settings">
              Back to settings
            </a>
          </p>
        </section>
      )}
    </div>
  );
}

/**
 * How many recovery codes are unused. Zero gets an alert: one lost phone would lock the account,
 * and only digests are stored, so nobody can undo that.
 */
function RecoveryCodesLeft({ remaining }: { readonly remaining: number | null }) {
  // The API did not say. Nothing is drawn rather than a guess: "0 left" is the most alarming
  // sentence on this page and a renamed field must not be able to write it.
  if (remaining === null) return null;

  if (remaining === 0) {
    return (
      <p className="lt-alert">
        <strong>No recovery codes are left.</strong> Looptake stores only their digests, so nobody
        here can read one back or reissue one, and there is no password reset. Replacing the
        authenticator below is what issues a fresh set. Do it before you are without the device
        rather than after.
      </p>
    );
  }

  return (
    <p className="lt-dim">
      <span className="lt-num">{int(remaining)}</span>{' '}
      {remaining === 1 ? 'recovery code is' : 'recovery codes are'} unused. Each one signs you in
      once if the authenticator is lost.
      {/* No set size here: that is the server's number; this prints only the count it was told. */}
      {remaining <= 2 &&
        ' Replacing the authenticator issues a fresh set, which is the only way to get more.'}
    </p>
  );
}

/**
 * The six-digit field, shared by enrolment and the sign-in challenge, with
 * `autoComplete="one-time-code"`.
 */
function CodeForm({
  allowRecovery = false,
  busy,
  code,
  codeError,
  error,
  label,
  onChange,
  onSubmit,
}: {
  /**
   * Whether a recovery code may be typed here too: false during enrolment, true at the challenge.
   */
  readonly allowRecovery?: boolean;
  readonly busy: boolean;
  readonly code: string;
  readonly codeError: string | null;
  readonly error: unknown;
  readonly label: string;
  readonly onChange: (value: string) => void;
  readonly onSubmit: (event: FormEvent<HTMLFormElement>) => void;
}) {
  // Still narrowed to the alphabet both kinds of code are made of, so a pasted line of prose is
  // trimmed rather than sent; it is the *stripping to digits only* that was the defect.
  const sanitise = (value: string) =>
    allowRecovery
      ? value.toLowerCase().replace(/[^a-z0-9-]/g, '').slice(0, RECOVERY_CODE_MAX)
      : value.replace(/\D/g, '').slice(0, CODE_LENGTH);

  return (
    <form className="lt-form-row lt-code-form" onSubmit={onSubmit} noValidate>
      <div className="lt-field lt-code-field">
        <label htmlFor="lt-totp-code">
          {allowRecovery ? 'Authenticator or recovery code' : 'Six-digit code'}
        </label>
        <input
          id="lt-totp-code"
          className={allowRecovery ? 'lt-input lt-code-input' : 'lt-input lt-code-input lt-num'}
          value={code}
          onChange={(event) => onChange(sanitise(event.target.value))}
          // Numeric only when nothing but digits is accepted. A numeric keypad on a field that
          // takes `abcde-fghij` is a phone that cannot type the thing it is being asked for.
          inputMode={allowRecovery ? 'text' : 'numeric'}
          autoComplete="one-time-code"
          maxLength={allowRecovery ? RECOVERY_CODE_MAX : CODE_LENGTH}
          placeholder={allowRecovery ? '000000 or abcde-fghij' : '000000'}
          aria-invalid={codeError ? true : undefined}
          aria-describedby={codeError ? 'lt-totp-code-msg' : undefined}
        />
        {codeError && (
          <p className="lt-field-msg" id="lt-totp-code-msg">
            {codeError}
          </p>
        )}
      </div>

      <button type="submit" className="lt-btn lt-btn-primary" aria-busy={busy}>
        {busy ? 'Checking' : label}
      </button>

      {error != null && <Failed error={error} title="That code was not accepted." />}
    </form>
  );
}
