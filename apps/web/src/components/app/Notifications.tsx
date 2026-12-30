/**
 * Which emails this person gets from this team.
 *
 * Each box saves on its own. A checkbox fires one `change` per press, so there is no draft to
 * protect, and the stored value is what the server sends back.
 */
import { useState } from 'react';
import { SESSION_API, apiRequest, field } from '../../lib/api';
import { Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { bool } from './parse';

type Key = 'approvalRequested' | 'commentAdded' | 'postFailed' | 'usageHigh' | 'firstVideo';
/** The switches this server has. Null: it does not send that mail. */
type Preferences = Record<Key, boolean | null>;

const OPTIONS: readonly { readonly key: Key; readonly label: string; readonly hint: string }[] = [
  { key: 'approvalRequested', label: 'Approval requests', hint: 'A post waits for your decision.' },
  { key: 'commentAdded', label: 'Comments', hint: 'Someone comments on a post you can see.' },
  { key: 'postFailed', label: 'Failed posts', hint: 'A post could not publish.' },
  { key: 'usageHigh', label: 'Credits', hint: 'The team used 80% or all of the month’s credits.' },
  { key: 'firstVideo', label: 'First video', hint: 'One mail with the steps, if you made nothing in the first days.' },
];

function toPreferences(data: unknown): Preferences {
  const optional = (key: Key) => (typeof field(data, key) === 'boolean' ? bool(data, key, true) : null);
  return {
    approvalRequested: bool(data, 'approvalRequested', true),
    commentAdded: bool(data, 'commentAdded', true),
    postFailed: bool(data, 'postFailed', true),
    usageHigh: optional('usageHigh'),
    firstVideo: optional('firstVideo'),
  };
}

export default function Notifications() {
  const state = useLoad<Preferences>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/notifications`, { signal }).then(toPreferences),
    [],
  );
  const [saved, setSaved] = useState<Preferences | null>(null);
  const [busy, setBusy] = useState<Key | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [said, setSaid] = useState('');

  const prefs = saved ?? state.data;

  async function toggle(key: Key, value: boolean) {
    if (busy !== null || prefs === null) return;
    setBusy(key);
    setError(null);
    try {
      const data = await apiRequest<unknown>('PATCH', `${SESSION_API}/notifications`, {
        body: { [key]: value },
      });
      const next = toPreferences(data);
      setSaved(next);
      const label = OPTIONS.find((option) => option.key === key)?.label ?? key;
      setSaid(`${label} emails ${next[key] ? 'on' : 'off'}.`);
    } catch (cause) {
      setError(cause);
    } finally {
      setBusy(null);
    }
  }

  if (state.error != null && prefs === null) {
    return <Failed error={state.error} onRetry={state.reload} title="Notifications could not load." />;
  }
  if (prefs === null) return <Loading label="Loading notifications" rows={3} />;

  return (
    <section aria-labelledby="lt-notify" className="lt-screen">
      <div className="lt-section-head">
        <h2 id="lt-notify">Email me when</h2>
      </div>
      <p className="lt-sr-only" role="status">
        {said}
      </p>
      <fieldset className="lt-field lt-panel lt-toggles">
        <legend className="lt-sr-only">Email me when</legend>
        {OPTIONS.filter((option) => prefs[option.key] !== null).map((option) => (
          <label className="lt-choice" key={option.key}>
            <input
              type="checkbox"
              checked={prefs[option.key] === true}
              aria-busy={busy === option.key}
              onChange={(event) => void toggle(option.key, event.target.checked)}
            />
            <span>
              <strong>{option.label}.</strong> {option.hint}
            </span>
          </label>
        ))}
      </fieldset>
      {error != null && <Failed error={error} title="That change was not saved." />}
    </section>
  );
}
