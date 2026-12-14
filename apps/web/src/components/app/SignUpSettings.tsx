/**
 * Who can make an account on this instance without an invite: `GET` and `PUT /api/admin/signup`.
 * An instance admin only; anyone else sees why. Invites and the very first account always work.
 */
import { useState } from 'react';
import type { FormEvent } from 'react';
import { apiRequest } from '../../lib/api';
import { Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { str, strings } from './parse';

type Who = 'first' | 'anyone' | 'domains';

interface Setting {
  readonly who: Who;
  readonly domains: readonly string[];
}

const ADMIN_SIGNUP = '/api/admin/signup';

const OPTIONS: readonly { readonly who: Who; readonly label: string; readonly hint: string }[] = [
  { who: 'first', label: 'First account only', hint: 'After the first account, new people join by invite link.' },
  { who: 'anyone', label: 'Anyone', hint: 'Anyone who can open this server can make an account.' },
  { who: 'domains', label: 'Listed email domains', hint: 'Anyone with an address at a domain you list.' },
];

function toSetting(data: unknown): Setting {
  const who = str(data, 'who');
  return {
    who: who === 'anyone' || who === 'domains' ? who : 'first',
    domains: strings(data, 'domains'),
  };
}

export default function SignUpSettings() {
  const state = useLoad<Setting>(
    (signal) => apiRequest<unknown>('GET', ADMIN_SIGNUP, { signal }).then(toSetting),
    [],
  );
  const [draft, setDraft] = useState<{ who: Who; domains: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [said, setSaid] = useState('');

  if (state.error != null && state.data === null) {
    return <Failed error={state.error} onRetry={state.reload} title="The sign-up setting could not load." />;
  }
  if (state.data === null) return <Loading label="Loading the sign-up setting" rows={3} />;

  const form = draft ?? { who: state.data.who, domains: state.data.domains.join('\n') };

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const domains = form.who === 'domains' ? form.domains.split(/[\s,]+/).filter(Boolean) : [];
      const saved = toSetting(await apiRequest<unknown>('PUT', ADMIN_SIGNUP, { body: { who: form.who, domains } }));
      setDraft({ who: saved.who, domains: saved.domains.join('\n') });
      setSaid('Saved.');
    } catch (cause) {
      setError(cause);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-labelledby="lt-signup" className="lt-screen">
      <div className="lt-section-head">
        <h2 id="lt-signup">Who can sign up</h2>
      </div>
      <p className="lt-sr-only" role="status">
        {said}
      </p>
      <form className="lt-panel" onSubmit={(event) => void save(event)} noValidate>
        <fieldset className="lt-field lt-toggles">
          <legend className="lt-sr-only">Who can sign up</legend>
          {OPTIONS.map((option) => (
            <label className="lt-choice" key={option.who}>
              <input
                type="radio"
                name="who"
                value={option.who}
                checked={form.who === option.who}
                onChange={() => setDraft({ ...form, who: option.who })}
              />
              <span>
                <strong>{option.label}.</strong> {option.hint}
              </span>
            </label>
          ))}
        </fieldset>
        {form.who === 'domains' && (
          <div className="lt-field">
            <label htmlFor="lt-signup-domains">Email domains, one per line</label>
            <textarea
              id="lt-signup-domains"
              rows={4}
              value={form.domains}
              placeholder="example.com"
              onChange={(event) => setDraft({ ...form, domains: event.target.value })}
            />
          </div>
        )}
        <div className="lt-settings-foot">
          <button type="submit" className="lt-btn lt-btn-primary lt-btn-sm" aria-busy={busy}>
            {busy ? 'Saving' : 'Save'}
          </button>
        </div>
      </form>
      {error != null && <Failed error={error} title="That change was not saved." />}
    </section>
  );
}
