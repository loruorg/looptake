/**
 * `/app/recover`: ask for a password reset link.
 *
 * The answer is the same for every address, so this page cannot tell anyone who has an account.
 */
import { useId, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { SESSION_API, apiErrorMessage, apiRequest } from '../../lib/api';
import Mascot from './Mascot';

export default function ForgotPassword() {
  const [sent, setSent] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const errorRef = useRef<HTMLParagraphElement>(null);
  const id = useId();

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const email = String(new FormData(event.currentTarget).get('email') ?? '').trim();
    if (!email.includes('@')) {
      setFieldError('Enter the email address you sign in with.');
      return;
    }
    setFieldError(null);
    setError(null);
    setBusy(true);
    try {
      await apiRequest('POST', `${SESSION_API}/password-reset`, { body: { email } });
      setSent(true);
    } catch (cause) {
      setError(apiErrorMessage(cause));
      queueMicrotask(() => errorRef.current?.focus());
    } finally {
      setBusy(false);
    }
  }

  if (sent) {
    return (
      <div className="lt-auth lt-auth-done">
        <Mascot mood="happy" size={96} />
        <h1>Check your email</h1>
        <p className="lt-dim lt-auth-lede" role="status">
          If that address has an account, a reset link is on its way.
        </p>
        <p className="lt-field-hint lt-faint">The link lasts 30 minutes. Check spam if it does not arrive.</p>
        <p className="lt-label lt-faint lt-auth-alt">
          <a href="/app/sign-in">Back to sign in</a>
        </p>
      </div>
    );
  }

  return (
    <form className="lt-auth" onSubmit={submit} noValidate>
      <h1>Forgot password</h1>
      <p className="lt-dim lt-auth-lede">We email you a link to set a new one.</p>

      {error !== null && (
        <p className="lt-auth-error" ref={errorRef} tabIndex={-1} role="alert">
          {error}
        </p>
      )}

      <div className="lt-field">
        <label htmlFor={`${id}-email`}>Email</label>
        <input
          id={`${id}-email`}
          name="email"
          type="email"
          autoComplete="email"
          required
          aria-invalid={fieldError !== null ? true : undefined}
          aria-describedby={fieldError !== null ? `${id}-msg` : undefined}
        />
        {fieldError !== null && (
          <p className="lt-field-msg" id={`${id}-msg`}>
            {fieldError}
          </p>
        )}
      </div>

      <button className="lt-btn lt-btn-primary lt-auth-submit" type="submit" aria-busy={busy}>
        {busy ? 'Sending' : 'Send reset link'}
      </button>

      <p className="lt-label lt-faint lt-auth-alt">
        <a href="/app/sign-in">Back to sign in</a>
      </p>
    </form>
  );
}
