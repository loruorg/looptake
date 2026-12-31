/** `/app/verify?token=...`: confirm an email address from the emailed link. Runs once on mount. */
import { useEffect, useState } from 'react';
import { ApiError, SESSION_API, apiErrorMessage, apiRequest } from '../../lib/api';
import Mascot from './Mascot';
import { tokenParam } from './query';

type Screen =
  | { readonly kind: 'working' }
  | { readonly kind: 'done' }
  | { readonly kind: 'bad' }
  | { readonly kind: 'failed'; readonly message: string };

export default function VerifyEmail() {
  const [screen, setScreen] = useState<Screen>({ kind: 'working' });

  useEffect(() => {
    const token = tokenParam();
    if (token === null) {
      setScreen({ kind: 'bad' });
      return;
    }
    // Not aborted on unmount: a verify that already left should be allowed to land.
    apiRequest('POST', `${SESSION_API}/verify-email`, { body: { token } }).then(
      () => setScreen({ kind: 'done' }),
      (cause: unknown) =>
        setScreen(
          cause instanceof ApiError && (cause.type === 'invalid_input' || cause.type === 'not_found')
            ? { kind: 'bad' }
            : { kind: 'failed', message: apiErrorMessage(cause) },
        ),
    );
  }, []);

  const mood = screen.kind === 'done' ? 'happy' : screen.kind === 'working' ? 'work' : 'sad';

  return (
    <div className="lt-auth lt-auth-done">
      <Mascot mood={mood} size={96} />
      <h1>{screen.kind === 'done' ? 'Email verified' : 'Verify your email'}</h1>
      {screen.kind === 'working' && (
        <p className="lt-dim lt-auth-lede" role="status">
          Checking your link
        </p>
      )}
      {screen.kind === 'done' && <p className="lt-dim lt-auth-lede">Thanks. Your address is confirmed.</p>}
      {screen.kind === 'bad' && (
        <p className="lt-auth-error" role="alert">
          This link was used or is not valid. Sign in and send a new one from the banner.
        </p>
      )}
      {screen.kind === 'failed' && (
        <p className="lt-auth-error" role="alert">
          {screen.message}
        </p>
      )}
      <a className="lt-btn lt-btn-primary lt-auth-submit" href="/app">
        Open Looptake
      </a>
      {screen.kind === 'done' && (
        <p className="lt-label lt-faint lt-auth-alt">
          Did your agent make the account? <a href="/app/recover">Set your own password</a>
        </p>
      )}
    </div>
  );
}
