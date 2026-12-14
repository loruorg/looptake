/**
 * "Verify your email", with a button that sends the link again. The app shell shows it while the
 * signed-in address is not verified (`VerifyBanner`), and every screen that starts paid work shows
 * it once the API refused a run with `email_unverified` (`RunVerifyPrompt`).
 */
import { useState, useSyncExternalStore } from 'react';
import { SESSION_API, apiErrorMessage, apiRequest, field, onRefusedUnverified, wasRefusedUnverified } from '../../lib/api';

type State = 'idle' | 'sending' | 'sent' | 'verified';

export function VerifyPrompt({ lead }: { readonly lead: string }) {
  const [state, setState] = useState<State>('idle');
  const [error, setError] = useState<string | null>(null);

  async function resend() {
    if (state === 'sending') return;
    setState('sending');
    setError(null);
    try {
      const answer = await apiRequest<unknown>('POST', `${SESSION_API}/verify-email/resend`, { body: {} });
      setState(field(answer, 'verified') === true ? 'verified' : 'sent');
    } catch (cause) {
      setError(apiErrorMessage(cause));
      setState('idle');
    }
  }

  return (
    <div className="lt-alert lt-verify-banner" role="note">
      <p>
        {state === 'sent'
          ? 'Link sent. Open it, then try again.'
          : state === 'verified'
            ? 'Your address is verified. The team owner has to verify theirs.'
            : lead}
      </p>
      {(state === 'idle' || state === 'sending') && (
        <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" aria-busy={state === 'sending'} onClick={() => void resend()}>
          {state === 'sending' ? 'Sending' : 'Resend link'}
        </button>
      )}
      {error !== null && (
        <p className="lt-field-msg" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

/** The prompt where a run starts, drawn once the API refused one with `email_unverified`. */
export function RunVerifyPrompt() {
  const refused = useSyncExternalStore(onRefusedUnverified, wasRefusedUnverified, () => false);
  return refused ? <VerifyPrompt lead="Verify your email to start runs. Open the link Looptake sent you." /> : null;
}
