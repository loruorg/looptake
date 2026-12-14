/**
 * `/app/reset?token=...`: set a new password from an emailed link.
 *
 * The link lasts 30 minutes and works once. A refused token gets one sentence and a way to ask
 * for a new link; the API does not say which of the two it was.
 */
import { useEffect, useId, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { ApiError, SESSION_API, apiErrorMessage, apiRequest } from '../../lib/api';
import Mascot from './Mascot';
import { MIN_PASSWORD } from './password';
import { tokenParam } from './query';

type Screen = 'reading' | 'no-token' | 'form' | 'expired' | 'done';

export default function ResetPassword() {
  const [screen, setScreen] = useState<Screen>('reading');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const tokenRef = useRef<string | null>(null);
  const errorRef = useRef<HTMLParagraphElement>(null);
  const id = useId();

  useEffect(() => {
    tokenRef.current = tokenParam();
    setScreen(tokenRef.current === null ? 'no-token' : 'form');
  }, []);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const token = tokenRef.current;
    if (busy || token === null) return;
    const form = new FormData(event.currentTarget);
    const password = String(form.get('password') ?? '');
    const repeat = String(form.get('repeat') ?? '');
    if (password.length < MIN_PASSWORD) {
      setFieldError(`Use at least ${MIN_PASSWORD} characters.`);
      return;
    }
    if (password !== repeat) {
      setFieldError('The two passwords do not match.');
      return;
    }
    setFieldError(null);
    setError(null);
    setBusy(true);
    try {
      await apiRequest('POST', `${SESSION_API}/password-reset/confirm`, { body: { token, password } });
      setScreen('done');
    } catch (cause) {
      setBusy(false);
      if (cause instanceof ApiError && cause.type === 'invalid_input') {
        setScreen('expired');
        return;
      }
      setError(apiErrorMessage(cause));
      queueMicrotask(() => errorRef.current?.focus());
    }
  }

  if (screen === 'done') {
    return (
      <div className="lt-auth lt-auth-done">
        <Mascot mood="happy" size={96} />
        <h1>Password changed</h1>
        <p className="lt-dim lt-auth-lede">Sign in with your new password.</p>
        <a className="lt-btn lt-btn-primary lt-auth-submit" href="/app/sign-in">
          Sign in
        </a>
      </div>
    );
  }

  if (screen === 'expired' || screen === 'no-token') {
    return (
      <div className="lt-auth lt-auth-done">
        <Mascot mood="sad" size={72} />
        <h1>Set a new password</h1>
        <p className="lt-auth-error" role="alert">
          {screen === 'expired'
            ? 'This link was used or has expired. Links last 30 minutes.'
            : 'This address has no reset link in it. Open the link from the email again.'}
        </p>
        <a className="lt-btn lt-btn-primary lt-auth-submit" href="/app/recover">
          Get a new link
        </a>
      </div>
    );
  }

  return (
    <form className="lt-auth" onSubmit={submit} noValidate>
      <h1>Set a new password</h1>
      <p className="lt-dim lt-auth-lede">Every other device is signed out.</p>

      {error !== null && (
        <p className="lt-auth-error" ref={errorRef} tabIndex={-1} role="alert">
          {error}
        </p>
      )}

      <div className="lt-field">
        <label htmlFor={`${id}-password`}>New password</label>
        <input
          id={`${id}-password`}
          name="password"
          type="password"
          autoComplete="new-password"
          required
          minLength={MIN_PASSWORD}
          aria-invalid={fieldError !== null ? true : undefined}
          aria-describedby={`${id}-hint`}
        />
      </div>
      <div className="lt-field">
        <label htmlFor={`${id}-repeat`}>Repeat it</label>
        <input
          id={`${id}-repeat`}
          name="repeat"
          type="password"
          autoComplete="new-password"
          required
          aria-invalid={fieldError !== null ? true : undefined}
          aria-describedby={`${id}-hint`}
        />
        <p className={fieldError !== null ? 'lt-field-msg' : 'lt-field-hint lt-faint'} id={`${id}-hint`}>
          {fieldError ?? `At least ${MIN_PASSWORD} characters.`}
        </p>
      </div>

      <button
        className="lt-btn lt-btn-primary lt-auth-submit"
        type="submit"
        aria-busy={busy || screen === 'reading'}
      >
        {busy ? 'Saving' : 'Save password'}
      </button>
    </form>
  );
}
