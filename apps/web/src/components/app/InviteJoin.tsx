/**
 * `/app/invite?token=...`: join a team from an emailed invite.
 *
 * Signed in: one Accept button. Signed out: a sign-up form locked to the invited address, and a
 * sign-in link that comes back here. The token is read after mount; the page is static.
 */
import { useEffect, useId, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { ApiError, SESSION_API, apiErrorMessage, apiRequest } from '../../lib/api';
import Mascot from './Mascot';
import { MIN_PASSWORD } from './password';
import { str } from './parse';
import { tokenParam } from './query';

const ROLE_NAMES: Readonly<Record<string, string>> = {
  owner: 'an owner',
  admin: 'an admin',
  editor: 'an editor',
  member: 'an editor',
  client: 'a client',
  reviewer: 'a reviewer',
  contributor: 'a contributor',
};

interface Preview {
  readonly team: string;
  readonly email: string;
  readonly role: string;
}

type Screen =
  | { readonly kind: 'reading' }
  | { readonly kind: 'no-token' }
  | { readonly kind: 'closed' }
  | { readonly kind: 'failed'; readonly error: unknown }
  | {
      readonly kind: 'open';
      readonly token: string;
      readonly invite: Preview;
      /** The signed-in address, or null when signed out. */
      readonly you: string | null;
    }
  | { readonly kind: 'joined'; readonly team: string; readonly next: string };

function toPreview(data: unknown): Preview {
  const branding = (data as Record<string, unknown> | null)?.branding ?? null;
  return {
    // The white-label name, when the team has one on.
    team: str(branding, 'name') ?? str(data, 'team') ?? 'the team',
    email: str(data, 'email') ?? '',
    role: str(data, 'role') ?? 'editor',
  };
}

export default function InviteJoin() {
  const [screen, setScreen] = useState<Screen>({ kind: 'reading' });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const errorRef = useRef<HTMLParagraphElement>(null);
  const id = useId();

  useEffect(() => {
    const token = tokenParam();
    if (token === null) {
      setScreen({ kind: 'no-token' });
      return;
    }
    const controller = new AbortController();
    const signal = controller.signal;
    const path = encodeURIComponent(token);
    const account = apiRequest<unknown>('GET', `${SESSION_API}/account`, { signal }).then(
      (data) => str(data, 'email'),
      () => null,
    );
    apiRequest<unknown>('GET', `${SESSION_API}/invites/${path}`, { signal })
      .then(async (data) => {
        const you = await account;
        setScreen({ kind: 'open', token, invite: toPreview(data), you });
      })
      .catch((cause: unknown) => {
        if (cause instanceof DOMException && cause.name === 'AbortError') return;
        setScreen(
          cause instanceof ApiError && cause.type === 'not_found'
            ? { kind: 'closed' }
            : { kind: 'failed', error: cause },
        );
      });
    return () => controller.abort();
  }, []);

  function fail(message: string) {
    setError(message);
    setBusy(false);
    queueMicrotask(() => errorRef.current?.focus());
  }

  async function accept() {
    if (screen.kind !== 'open' || busy) return;
    setBusy(true);
    setError(null);
    try {
      const data = await apiRequest<unknown>(
        'POST',
        `${SESSION_API}/invites/${encodeURIComponent(screen.token)}/accept`,
        { body: {} },
      );
      setScreen({ kind: 'joined', team: screen.invite.team, next: str(data, 'next') ?? '/app' });
    } catch (cause) {
      fail(
        cause instanceof ApiError && cause.type === 'conflict'
          ? `This invite is for ${screen.invite.email}, or you are already in this team.`
          : apiErrorMessage(cause),
      );
    }
  }

  async function signUp(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (screen.kind !== 'open' || busy) return;
    const password = String(new FormData(event.currentTarget).get('password') ?? '');
    if (password.length < MIN_PASSWORD) {
      setPasswordError(`Use at least ${MIN_PASSWORD} characters.`);
      return;
    }
    setPasswordError(null);
    setBusy(true);
    setError(null);
    try {
      const data = await apiRequest<unknown>('POST', `${SESSION_API}/sign-up`, {
        body: { email: screen.invite.email, password, inviteToken: screen.token },
      });
      setScreen({ kind: 'joined', team: screen.invite.team, next: str(data, 'next') ?? '/app' });
    } catch (cause) {
      fail(
        cause instanceof ApiError && cause.type === 'conflict'
          ? 'That address already has an account. Sign in to accept.'
          : apiErrorMessage(cause),
      );
    }
  }

  if (screen.kind === 'joined') {
    return (
      <div className="lt-auth lt-auth-done">
        <Mascot mood="happy" size={96} />
        <h1>You are in</h1>
        <p className="lt-dim lt-auth-lede">You joined {screen.team}.</p>
        <a className="lt-btn lt-btn-primary lt-auth-submit" href={screen.next}>
          Open Looptake
        </a>
      </div>
    );
  }

  if (screen.kind !== 'open') {
    return (
      <div className="lt-auth">
        <h1>Join a team</h1>
        {screen.kind === 'reading' && <p className="lt-dim">Opening your invite</p>}
        {screen.kind === 'no-token' && (
          <p className="lt-auth-error" role="alert">
            This address has no invite in it. Open the link from the email again.
          </p>
        )}
        {screen.kind === 'closed' && (
          <>
            <Mascot mood="sad" size={72} />
            <p className="lt-auth-error" role="alert">
              This invite was used, revoked or has expired. Ask the person who sent it for a new one.
            </p>
          </>
        )}
        {screen.kind === 'failed' && (
          <p className="lt-auth-error" role="alert">
            {apiErrorMessage(screen.error)}
          </p>
        )}
        <p className="lt-label lt-faint lt-auth-alt">
          <a href="/app/sign-in">Go to sign in</a>
        </p>
      </div>
    );
  }

  const { invite, you } = screen;
  const role = ROLE_NAMES[invite.role] ?? invite.role;
  const back = `/app/sign-in?next=${encodeURIComponent(`/app/invite?token=${screen.token}`)}`;
  const otherAccount = you !== null && you.toLowerCase() !== invite.email.toLowerCase();

  return (
    <div className="lt-auth">
      <h1>Join {invite.team}</h1>
      <p className="lt-dim lt-auth-lede">
        You are invited as {role}, as <strong>{invite.email}</strong>.
      </p>

      {error !== null && (
        <p className="lt-auth-error" ref={errorRef} tabIndex={-1} role="alert">
          {error}
        </p>
      )}

      {you !== null ? (
        <>
          {otherAccount && (
            <p className="lt-field-hint">
              You are signed in as {you}. Sign in as {invite.email} to accept.
            </p>
          )}
          <button
            type="button"
            className="lt-btn lt-btn-primary lt-auth-submit"
            aria-busy={busy}
            onClick={() => void accept()}
          >
            {busy ? 'Joining' : `Accept and join`}
          </button>
        </>
      ) : (
        <form className="lt-stack" onSubmit={signUp} noValidate>
          <div className="lt-field">
            <label htmlFor={`${id}-email`}>Email</label>
            <input id={`${id}-email`} type="email" value={invite.email} readOnly />
          </div>
          <div className="lt-field">
            <label htmlFor={`${id}-password`}>Password</label>
            <input
              id={`${id}-password`}
              name="password"
              type="password"
              autoComplete="new-password"
              required
              minLength={MIN_PASSWORD}
              aria-invalid={passwordError !== null ? true : undefined}
              aria-describedby={`${id}-password-hint`}
            />
            <p className={passwordError !== null ? 'lt-field-msg' : 'lt-field-hint lt-faint'} id={`${id}-password-hint`}>
              {passwordError ?? `At least ${MIN_PASSWORD} characters.`}
            </p>
          </div>
          <button className="lt-btn lt-btn-primary lt-auth-submit" type="submit" aria-busy={busy}>
            {busy ? 'Creating account' : 'Create account and join'}
          </button>
          <p className="lt-label lt-faint lt-auth-alt">
            Already have an account? <a href={back}>Sign in</a>
          </p>
          <p className="lt-label lt-faint lt-auth-terms">
            Creating an account accepts the <a href="/terms">Terms</a> and the{' '}
            <a href="/privacy">Privacy notice</a>.
          </p>
        </form>
      )}
    </div>
  );
}
