/**
 * Sign in and sign up, as one component; the differences are in `MODES`.
 *
 * Credential failures show the API's single error verbatim, never which half was wrong. The
 * submit button is never disabled for empty fields. The only password rule is the API's length
 * floor.
 */
import { useEffect, useId, useRef, useState } from 'react';
import { count } from '../../lib/analytics';
import { API_V1, apiRequest, apiErrorMessage, ApiError, SESSION_API } from '../../lib/api';
import { MIN_PASSWORD } from './password';
import { nextParam, withNext } from './query';

type Mode = 'sign-in' | 'sign-up';

// The minimum password length, which is now shared with the rotation form on the security screen
// rather than typed twice. `password.ts` carries the argument for the number and for what does and
// does not hold it to the API's own constant.

const MODES: Record<Mode, {
  heading: string;
  lede: string;
  submit: string;
  busy: string;
  altPrompt: string;
  altLabel: string;
  altHref: string;
  path: string;
}> = {
  'sign-in': {
    heading: 'Sign in',
    lede: 'Pick up where the loop left off.',
    submit: 'Sign in',
    busy: 'Signing in',
    altPrompt: 'No account yet?',
    altLabel: 'Create one',
    altHref: '/app/sign-up',
    path: `${SESSION_API}/sign-in`,
  },
  'sign-up': {
    heading: 'Create your account',
    // A new team starts on the free plan. Sign-up creates the team and starts one `brand_analyze`
    // job for the website.
    lede: 'Add your website and Looptake reads it into a brand voice. The account starts on the free plan.',
    submit: 'Create account',
    busy: 'Creating account',
    altPrompt: 'Already have an account?',
    altLabel: 'Sign in',
    altHref: '/app/sign-in',
    path: `${SESSION_API}/sign-up`,
  },
};

interface Props {
  readonly mode: Mode;
  /** Where to go after sign-up. New accounts start on the create screen. */
  readonly next?: string;
}

/** Who can sign up without an invite, from `GET /sign-up`. `null` until read, or when it failed. */
interface SignUpStatus {
  readonly open: boolean;
  readonly domains: readonly string[];
}

/** What a refused sign-up says; the API says the same. */
const CLOSED = 'Sign-up is closed on this server. Ask the admin for an invite.';

function toStatus(data: unknown): SignUpStatus | null {
  const open = (data as { open?: unknown } | null)?.open;
  const domains = (data as { domains?: unknown } | null)?.domains;
  if (typeof open !== 'boolean') return null;
  return { open, domains: Array.isArray(domains) ? domains.filter((domain): domain is string => typeof domain === 'string') : [] };
}

/** What the session endpoints return. `totpRequired` sends the flow to the second factor. */
interface SessionResult {
  readonly totpRequired?: boolean;
  readonly next?: string;
}

export default function AuthForm({ mode, next }: Props) {
  const copy = MODES[mode];
  const formId = useId();
  const emailId = `${formId}-email`;
  const passwordId = `${formId}-password`;
  const websiteId = `${formId}-website`;
  const errorId = `${formId}-error`;

  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fieldError, setFieldError] = useState<Record<string, string>>({});
  const errorRef = useRef<HTMLParagraphElement>(null);
  // The other auth screen keeps `?next=`. Read after mount: the page is static.
  const [altHref, setAltHref] = useState(copy.altHref);
  useEffect(() => setAltHref(withNext(copy.altHref, next)), [copy.altHref, next]);
  const [signUp, setSignUp] = useState<SignUpStatus | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    apiRequest<unknown>('GET', `${SESSION_API}/sign-up`, { signal: controller.signal }).then(
      (data) => setSignUp(toStatus(data)),
      () => {},
    );
    return () => controller.abort();
  }, []);
  const closed = signUp !== null && !signUp.open;

  // A visitor who is already signed in skips the form. A link from the marketing site may send
  // anyone here; a half-signed-in session (second factor pending) is refused by `/me` and stays.
  useEffect(() => {
    const controller = new AbortController();
    apiRequest('GET', `${API_V1}/me`, { signal: controller.signal }).then(
      () => window.location.replace(nextParam() ?? (mode === 'sign-up' ? (next ?? '/app/create') : '/app')),
      () => {},
    );
    return () => controller.abort();
  }, [mode, next]);

  async function onSubmit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;

    const form = new FormData(event.currentTarget);
    const email = String(form.get('email') ?? '').trim();
    const password = String(form.get('password') ?? '');
    const website = String(form.get('website') ?? '').trim();

    // Client-side validation covers only what the server also enforces, so the two can never
    // disagree about whether a value is acceptable.
    const local: Record<string, string> = {};
    if (!email.includes('@')) local.email = 'Enter the email address you want to sign in with.';
    if (password.length < MIN_PASSWORD) {
      local.password = `Use at least ${MIN_PASSWORD} characters. Length is the only rule.`;
    }
    if (Object.keys(local).length > 0) {
      setFieldError(local);
      setError(null);
      return;
    }

    setFieldError({});
    setError(null);
    setBusy(true);

    try {
      const result = await apiRequest<SessionResult>('POST', copy.path, {
        body: {
          email,
          password,
          ...(mode === 'sign-up' && website ? { websiteUrl: website } : {}),
        },
      });

      if (mode === 'sign-up') count('sign_up');

      // A full page navigation rather than a client-side route change. The session cookie is
      // HttpOnly and set by this response; the next screen has to be rendered by a request that
      // carries it, and a SPA transition here would render a signed-out shell for one frame.
      // `?next=` (for example back to an invite) wins; new accounts land on Create.
      const after =
        nextParam() ?? (mode === 'sign-up' ? (next ?? '/app/create') : (result?.next ?? '/app'));
      window.location.assign(result?.totpRequired ? withNext('/app/security/totp') : after);
    } catch (cause) {
      setError(apiErrorMessage(cause));
      setBusy(false);
      // Move focus to the message. Without this the announcement is silent for anyone who
      // submitted with the keyboard and never left the password field.
      queueMicrotask(() => errorRef.current?.focus());
      if (cause instanceof ApiError && cause.type === 'invalid_input') {
        setFieldError({});
      }
    }
  }

  if (mode === 'sign-up' && closed) {
    return (
      <div className="lt-auth">
        <h1>{copy.heading}</h1>
        <p className="lt-dim lt-auth-lede">{CLOSED}</p>
        <p className="lt-label lt-faint lt-auth-alt">
          {copy.altPrompt} <a href={altHref}>{copy.altLabel}</a>
        </p>
      </div>
    );
  }

  return (
    <form className="lt-auth" onSubmit={onSubmit} noValidate>
      <h1>{copy.heading}</h1>
      <p className="lt-dim lt-auth-lede">{copy.lede}</p>
      {mode === 'sign-up' && signUp !== null && signUp.domains.length > 0 && (
        <p className="lt-faint lt-auth-lede">Sign-up is open to addresses at {signUp.domains.join(', ')}.</p>
      )}

      {error && (
        <p
          className="lt-auth-error"
          id={errorId}
          ref={errorRef}
          tabIndex={-1}
          role="alert"
        >
          {error}
        </p>
      )}

      <div className="lt-field">
        <label htmlFor={emailId}>Email</label>
        <input
          id={emailId}
          name="email"
          type="email"
          autoComplete="email"
          required
          aria-invalid={fieldError.email ? true : undefined}
          aria-describedby={fieldError.email ? `${emailId}-msg` : undefined}
        />
        {fieldError.email && (
          <p className="lt-field-msg" id={`${emailId}-msg`}>{fieldError.email}</p>
        )}
      </div>

      <div className="lt-field">
        <label htmlFor={passwordId}>Password</label>
        <input
          id={passwordId}
          name="password"
          type="password"
          /* `new-password` on sign-up makes a password manager offer to generate one, which is
             the single highest-value thing this form can do for account security. */
          autoComplete={mode === 'sign-up' ? 'new-password' : 'current-password'}
          required
          minLength={MIN_PASSWORD}
          aria-invalid={fieldError.password ? true : undefined}
          aria-describedby={fieldError.password ? `${passwordId}-msg` : `${passwordId}-hint`}
        />
        {fieldError.password ? (
          <p className="lt-field-msg" id={`${passwordId}-msg`}>{fieldError.password}</p>
        ) : (
          mode === 'sign-up' && (
            <p className="lt-field-hint lt-faint" id={`${passwordId}-hint`}>
              At least {MIN_PASSWORD} characters. No symbol requirements.
            </p>
          )
        )}
      </div>

      {mode === 'sign-up' && (
        <div className="lt-field">
          <label htmlFor={websiteId}>
            Website <span className="lt-faint">(optional)</span>
          </label>
          <input
            id={websiteId}
            name="website"
            type="url"
            inputMode="url"
            placeholder="https://"
            autoComplete="url"
            aria-describedby={`${websiteId}-hint`}
          />
          {/* Sign-up queues one `brand.analyze` job and nothing else. It writes a brand context,
              not posts. */}
          <p className="lt-field-hint lt-faint" id={`${websiteId}-hint`}>
            Looptake reads it into the brand voice that every suggestion is written from. You can
            add it later.
          </p>
        </div>
      )}

      <button className="lt-btn lt-btn-primary lt-auth-submit" type="submit" aria-busy={busy}>
        {busy ? copy.busy : copy.submit}
      </button>

      {mode === 'sign-in' && closed ? (
        <p className="lt-label lt-faint lt-auth-alt">{CLOSED}</p>
      ) : (
        <p className="lt-label lt-faint lt-auth-alt">
          {copy.altPrompt} <a href={altHref}>{copy.altLabel}</a>
        </p>
      )}

      {mode === 'sign-in' && (
        <p className="lt-label lt-faint lt-auth-alt">
          <a href="/app/recover">Forgotten your password?</a>
        </p>
      )}

      {mode === 'sign-up' && (
        <p className="lt-label lt-faint lt-auth-terms">
          Creating an account accepts the <a href="/terms">Terms</a> and the{' '}
          <a href="/privacy">Privacy policy</a>.
        </p>
      )}
    </form>
  );
}
