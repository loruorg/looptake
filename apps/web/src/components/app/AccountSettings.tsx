/**
 * Your account (the person, not the team), including closing it, the only irreversible control.
 *
 * The copy matches what closure does: it redacts the `users` row only, releases the address, keeps
 * the team, and cannot be undone. What blocks closure comes from `GET /account` (the same check the
 * API refuses on) and is shown before the button, each with a link to clear it.
 */
import { useEffect, useMemo, useState } from 'react';
import type { FormEvent } from 'react';
import { SESSION_API, apiRequest, apiErrorMessage } from '../../lib/api';
import Confirm from './Confirm';
import { Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { bool, num, str } from './parse';

interface Closure {
  readonly soleOwner: boolean;
  readonly allowed: boolean;
  readonly scheduledPosts: number;
  readonly launchedAutomations: number;
  readonly apiKeys: number;
  readonly otherMembers: number;
}

interface Account {
  readonly email: string | null;
  readonly displayName: string | null;
  readonly avatarUrl: string | null;
  readonly teamName: string | null;
  readonly closure: Closure;
}

/**
 * One blocker, and the screen that clears it, in the API's refusal order.
 */
/** The counted members of `Closure` (excludes `soleOwner` and `allowed`). */
type BlockerKey = 'scheduledPosts' | 'launchedAutomations' | 'apiKeys' | 'otherMembers';

const BLOCKERS: readonly {
  readonly key: BlockerKey;
  readonly one: string;
  readonly many: string;
  readonly why: string;
  readonly href: string;
  readonly action: string;
}[] = [
  {
    key: 'scheduledPosts',
    one: 'scheduled post',
    many: 'scheduled posts',
    why: 'These would publish under your brand after your account is gone.',
    href: '/app/posts',
    action: 'Cancel them',
  },
  {
    key: 'launchedAutomations',
    one: 'automation still running',
    many: 'automations still running',
    why: 'This would go on scheduling posts with nobody left to stop it.',
    href: '/app/automations',
    action: 'Cancel them',
  },
  {
    key: 'apiKeys',
    one: 'API key',
    many: 'API keys',
    why: 'A key keeps working, and keeps using the plan, with no person behind it.',
    href: '/app/settings/developers',
    action: 'Revoke them',
  },
  {
    key: 'otherMembers',
    one: 'other person in this team',
    many: 'other people in this team',
    why: 'They would be left in a team nobody can run, add anyone to, or pay for.',
    href: '/app/settings',
    action: 'Make one an owner',
  },
];

function parseAccount(data: unknown): Account {
  const closure = (data as { closure?: unknown } | null)?.closure ?? null;
  return {
    email: str(data, 'email'),
    displayName: str(data, 'displayName'),
    avatarUrl: str(data, 'avatarUrl'),
    teamName: str(data, 'teamName'),
    closure: {
      soleOwner: bool(closure, 'soleOwner'),
      // The safe fallback is `false`. A missing field must not read as "you may close this": the
      // API refuses either way, but a screen that offers the button and then meets a conflict is
      // a screen that taught somebody the refusal was arbitrary.
      allowed: bool(closure, 'allowed'),
      scheduledPosts: num(closure, 'scheduledPosts'),
      launchedAutomations: num(closure, 'launchedAutomations'),
      apiKeys: num(closure, 'apiKeys'),
      otherMembers: num(closure, 'otherMembers'),
    },
  };
}

export default function AccountSettings() {
  const state = useLoad<Account>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/account`, { signal }).then(parseAccount),
    [],
  );

  const account = state.data;

  const [nameDraft, setNameDraft] = useState<string | null>(null);
  const [avatarDraft, setAvatarDraft] = useState<string | null>(null);
  const [savingProfile, setSavingProfile] = useState(false);
  const [profileError, setProfileError] = useState<unknown>(null);
  const [saved, setSaved] = useState(false);

  const [password, setPassword] = useState('');
  const [confirming, setConfirming] = useState(false);
  const [closing, setClosing] = useState(false);
  const [closeError, setCloseError] = useState<unknown>(null);

  // The drafts start as whatever the server said and are only ever replaced by typing, so a
  // reload behind the screen does not overwrite half a name somebody is in the middle of.
  const name = nameDraft ?? account?.displayName ?? '';
  const avatar = avatarDraft ?? account?.avatarUrl ?? '';
  const dirty =
    account != null &&
    (name.trim() !== (account.displayName ?? '') || avatar.trim() !== (account.avatarUrl ?? ''));

  useEffect(() => {
    if (!saved) return;
    const timer = window.setTimeout(() => setSaved(false), 4000);
    return () => window.clearTimeout(timer);
  }, [saved]);

  const blocking = useMemo(() => {
    if (account == null || !account.closure.soleOwner) return [];
    return BLOCKERS.map((blocker) => ({
      ...blocker,
      count: account.closure[blocker.key],
    })).filter((blocker) => blocker.count > 0);
  }, [account]);

  async function saveProfile(event: FormEvent) {
    event.preventDefault();
    if (savingProfile || account == null) return;
    setSavingProfile(true);
    setProfileError(null);
    setSaved(false);
    try {
      // Null rather than an empty string for a cleared field, because the API treats a blank
      // string as a mistake and null as an instruction. See `session::account::update`.
      await apiRequest('PATCH', `${SESSION_API}/account`, {
        body: {
          displayName: name.trim().length > 0 ? name.trim() : null,
          avatarUrl: avatar.trim().length > 0 ? avatar.trim() : null,
        },
      });
      setNameDraft(null);
      setAvatarDraft(null);
      setSaved(true);
      state.reload();
    } catch (cause) {
      setProfileError(cause);
    } finally {
      setSavingProfile(false);
    }
  }

  async function closeAccount() {
    if (closing) return;
    setClosing(true);
    setCloseError(null);
    try {
      await apiRequest('DELETE', `${SESSION_API}/account`, { body: { password } });
      // The session is over, so there is no screen behind this one to return to.
      window.location.assign('/app/sign-in');
    } catch (cause) {
      setCloseError(cause);
      setClosing(false);
    }
  }

  if (state.error != null && account == null) {
    return <Failed error={state.error} onRetry={state.reload} />;
  }
  if (account == null) {
    return <Loading label="Loading your account" rows={2} />;
  }

  return (
    <div className="lt-account lt-settings-screen">
      <section aria-labelledby="lt-account-profile">
        <div className="lt-section-head">
          <h2 id="lt-account-profile">Your profile</h2>
        </div>

        <form className="lt-panel" onSubmit={saveProfile} noValidate>
          <div className="lt-account-fields">
            <div className="lt-field">
              <label htmlFor="lt-account-name">Display name</label>
              <input
                id="lt-account-name"
                className="lt-input"
                value={name}
                maxLength={80}
                autoComplete="name"
                onChange={(event) => setNameDraft(event.target.value)}
                aria-describedby="lt-account-name-hint"
              />
              <p className="lt-field-hint lt-faint" id="lt-account-name-hint">
                How you appear to the rest of your team. Leave it empty and your email address is
                shown instead.
              </p>
            </div>

            <div className="lt-field">
              <label htmlFor="lt-account-avatar">Avatar URL</label>
              <input
                id="lt-account-avatar"
                className="lt-input"
                value={avatar}
                maxLength={512}
                inputMode="url"
                placeholder="https://"
                onChange={(event) => setAvatarDraft(event.target.value)}
                aria-describedby="lt-account-avatar-hint"
              />
              <p className="lt-field-hint lt-faint" id="lt-account-avatar-hint">
                An absolute https link to a picture. Clear the field to go back to your initials.
              </p>
            </div>
          </div>

          {profileError != null && <Failed error={profileError} title="That was not saved." />}

          <div className="lt-settings-foot">
            <p role="status">{saved ? 'Saved.' : ''}</p>
            <button
              type="submit"
              className="lt-btn lt-btn-quiet lt-btn-sm"
              aria-busy={savingProfile}
              aria-disabled={!dirty || savingProfile}
            >
              {savingProfile ? 'Saving' : 'Save profile'}
            </button>
          </div>
        </form>
      </section>

      <section aria-labelledby="lt-account-sign-in">
        <div className="lt-section-head">
          <h2 id="lt-account-sign-in">How you sign in</h2>
        </div>
        <div className="lt-panel">
          <dl className="lt-account-facts">
            <dt>Email</dt>
            <dd>{account.email ?? 'Not known'}</dd>
            <dt>Team</dt>
            <dd>{account.teamName ?? 'Not known'}</dd>
          </dl>
          <div className="lt-settings-foot">
            <p>
              The address is what signs you in and what an invitation has to name. Changing it is
              not something this screen does yet.
            </p>
          </div>
        </div>
      </section>

      <section aria-labelledby="lt-account-close">
        <div className="lt-section-head">
          <h2 id="lt-account-close">Close your account</h2>
        </div>

        <div className="lt-panel lt-settings-danger lt-account-danger">
          {/* The consequences: what goes, what stays, what cannot be undone. */}
          <p>
            Your name, the address you sign in with, your password and your second factor are
            removed from your account straight away, along with your recovery codes.
          </p>
          <p>
            <strong>Your team is not deleted.</strong> Posts, generations, assets, the plan and the
            activity log belong to the team rather than to you, and they stay where they are. Other
            people in the team keep working exactly as before.
          </p>
          {/*
            The activity log keeps the address it was written with (`audit_log.actor_label` is never
            rewritten), although the account row loses it.
          */}
          <p>
            Entries already in the activity log keep the address they were written with. They are
            the team&rsquo;s record of who did what, so nothing rewrites them after the fact.
          </p>
          <p>
            Your email address is released, so you can sign up with it again later. That would be a
            new account: it reaches nothing that was here.
          </p>
          <p className="lt-account-final">
            There is no undo. Nobody at Looptake can bring the account back, because after the
            closure there is nothing left of it to bring back.
          </p>

          {blocking.length > 0 && (
            <div className="lt-account-blockers">
              <h3>Before you can close it</h3>
              <p className="lt-faint">
                You are the only owner of this team, so nobody would be left to stop what is still
                running. Clear these first and this button will work.
              </p>
              <ul>
                {blocking.map((blocker) => (
                  <li key={blocker.key}>
                    <p>
                      <span className="lt-num">{blocker.count}</span>{' '}
                      {blocker.count === 1 ? blocker.one : blocker.many}
                    </p>
                    <p className="lt-faint">{blocker.why}</p>
                    <a className="lt-btn lt-btn-quiet lt-btn-sm" href={blocker.href}>
                      {blocker.action}
                    </a>
                  </li>
                ))}
              </ul>
            </div>
          )}

          <form
            className="lt-account-close-form lt-settings-foot"
            onSubmit={(event) => {
              event.preventDefault();
              if (!account.closure.allowed) return;
              setCloseError(null);
              setConfirming(true);
            }}
            noValidate
          >
            <div className="lt-field">
              <label htmlFor="lt-account-password">Your password</label>
              <div className="lt-account-close-row">
                <input
                  id="lt-account-password"
                  className="lt-input"
                  type="password"
                  value={password}
                  autoComplete="current-password"
                  onChange={(event) => setPassword(event.target.value)}
                  aria-describedby="lt-account-password-hint"
                />
                <button
                  type="submit"
                  className="lt-btn lt-btn-danger"
                  aria-disabled={!account.closure.allowed || password.length === 0}
                >
                  Close my account
                </button>
              </div>
              <p className="lt-field-hint lt-faint" id="lt-account-password-hint">
                Asked for again because this cannot be undone, and because a signed-in browser is
                not always the person it belongs to.
              </p>
            </div>
          </form>
        </div>
      </section>

      <Confirm
        open={confirming}
        title="Close your account?"
        tone="danger"
        confirmLabel="Close it"
        busyLabel="Closing"
        busy={closing}
        error={closeError}
        onConfirm={closeAccount}
        onCancel={() => {
          if (closing) return;
          setConfirming(false);
        }}
        cost={
          <>
            What you lose is yourself: your name, your address, your password, your second factor
            and your recovery codes. What stays is the team and everything in it.
          </>
        }
      >
        <p>
          You are signed out of every device immediately, and nothing you type here can be
          recovered afterwards.
        </p>
      </Confirm>

      {state.error != null && (
        <p className="lt-error" role="alert">
          {apiErrorMessage(state.error)}
        </p>
      )}
    </div>
  );
}
