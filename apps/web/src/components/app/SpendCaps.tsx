/**
 * Monthly spend caps in USD of provider cost, for the team and each workspace. Billing off only:
 * they stop a self-hosted team's own keys past an amount. On Looptake Cloud the plan is the cap.
 */
import { useEffect, useId, useState } from 'react';
import type { FormEvent } from 'react';
import { SESSION_API, apiRequest, apiErrorMessage } from '../../lib/api';
import { capDollars, money, readCaps } from '../../lib/teamBilling';
import type { SpendCap } from '../../lib/teamBilling';
import { Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import './team-billing.css';

function CapRow({ cap, canEdit, reload }: { readonly cap: SpendCap; readonly canEdit: boolean; readonly reload: () => void }) {
  const id = useId();
  const [input, setInput] = useState(cap.capUsd === null ? '' : String(cap.capUsd));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [saved, setSaved] = useState('');
  useEffect(() => setInput(cap.capUsd === null ? '' : String(cap.capUsd)), [cap.capUsd]);
  async function save(event: FormEvent) {
    event.preventDefault();
    const value = capDollars(input);
    if (value === undefined) {
      setError('Use a dollar amount from 0 to 1000000, with up to two decimal places.');
      return;
    }
    setBusy(true);
    setError('');
    setSaved('');
    try {
      await apiRequest('PATCH', `${SESSION_API}/billing/caps`, { body: { workspaceId: cap.workspaceId, capUsd: value } });
      setSaved(value === null ? 'Cap removed.' : 'Cap saved.');
      reload();
    } catch (cause) {
      setError(apiErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  }
  const label = cap.workspaceId === null ? 'Team' : cap.name;
  return (
    <div className="lt-cap-row">
      <div>
        <h3>{label}</h3>
        <p className="lt-num">
          {money(cap.spentUsd)} this month{cap.capUsd === null ? '. No cap.' : ` of ${money(cap.capUsd)}.`}
        </p>
        {cap.capUsd !== null && (
          <progress
            className="lt-cap-progress"
            max={Math.max(0.01, cap.capUsd)}
            value={Math.min(Math.max(0.01, cap.capUsd), cap.spentUsd)}
            aria-label={`${label} monthly provider cost`}
          />
        )}
        {cap.capUsd !== null && cap.spentUsd >= cap.capUsd && (
          <p className="lt-callout lt-callout-warn">Cap reached. Paid jobs cannot start.</p>
        )}
      </div>
      {canEdit && (
        <form className="lt-cap-form" onSubmit={(event) => void save(event)}>
          <div className="lt-field">
            <label htmlFor={id}>Monthly cap (USD)</label>
            <input
              id={id}
              className="lt-input"
              inputMode="decimal"
              value={input}
              disabled={busy}
              aria-describedby={`${id}-hint`}
              onChange={(event) => {
                setInput(event.target.value);
                setSaved('');
              }}
            />
            <p className="lt-field-hint" id={`${id}-hint`}>
              Leave empty for no cap. Set 0 to stop paid jobs.
            </p>
          </div>
          <button className="lt-btn lt-btn-quiet lt-btn-sm" type="submit" disabled={busy}>
            {busy ? 'Saving…' : 'Save cap'}
          </button>
          {error && (
            <p className="lt-field-msg" role="alert">
              {error}
            </p>
          )}
          {saved && <p role="status">{saved}</p>}
        </form>
      )}
    </div>
  );
}

export default function SpendCaps({ workspaceId }: { readonly workspaceId?: string }) {
  const id = useId();
  const load = useLoad((signal) => apiRequest('GET', `${SESSION_API}/billing/caps`, { signal }).then(readCaps), []);
  const data = load.data;
  const caps =
    data?.caps.filter((cap) => workspaceId === undefined || cap.workspaceId === null || cap.workspaceId === workspaceId) ?? [];
  // Caps exist with billing off only; on Looptake Cloud the read answers 404 and nothing shows.
  if (load.error != null && data === null && workspaceId !== undefined) return null;
  return (
    <section className="lt-team-billing" aria-labelledby={id}>
      <div className="lt-section-head">
        <h2 id={id}>{workspaceId === undefined ? 'Monthly spend caps' : 'Monthly spend cap'}</h2>
      </div>
      <p className="lt-dim">
        Provider cost this month, open jobs included. A failed job releases what it held. Both team and workspace caps apply.
      </p>
      {load.error ? (
        <Failed error={load.error} onRetry={load.reload} title="Spend caps could not load." />
      ) : data === null ? (
        <Loading label="Loading spend caps" rows={1} height="6rem" />
      ) : (
        <>
          {!data.canEdit && <p className="lt-note">An owner or admin can change these caps.</p>}
          <div className="lt-panel lt-caps">
            {caps.map((cap) => (
              <CapRow key={cap.workspaceId ?? 'team'} cap={cap} canEdit={data.canEdit} reload={load.reload} />
            ))}
          </div>
        </>
      )}
    </section>
  );
}
