/**
 * The workspace approval requirement: a switch over `PATCH /api/session/workspaces/approval`. It
 * covers posts created after the change.
 */
import { useState } from 'react';
import { SESSION_API, apiRequest } from '../../lib/api';
import { Failed } from './ScreenState';
import { bool } from './parse';
import { seatPowers } from '../../lib/approvals';

interface Props {
  /** The workspace this control acts on. Null means the team's default. */
  readonly workspaceId: string | null;
  readonly workspaceName: string;
  /** From `GET /api/session/team`. Null while it is still being read. */
  readonly role: string | null;
  /** The setting now, from `GET /workspaces`. */
  readonly required: boolean;
}

export default function ApprovalSwitch({ workspaceId, workspaceName, role, required }: Props) {
  const powers = seatPowers(role);
  const [on, setOn] = useState(required);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [said, setSaid] = useState('');
  const may = role === null || powers.setsRequirement;

  async function set(next: boolean) {
    if (busy) return;
    setBusy(true);
    setError(null);
    setOn(next);
    try {
      const body: Record<string, unknown> = { required: next };
      if (workspaceId !== null) body.workspaceId = workspaceId;
      const data = await apiRequest<unknown>('PATCH', `${SESSION_API}/workspaces/approval`, { body });
      // The value the API reported, not the value that was asked for.
      const now = bool(data, 'approvalRequired', next);
      setOn(now);
      setSaid(
        now
          ? `New posts in ${workspaceName} wait for approval.`
          : `New posts in ${workspaceName} publish without approval.`,
      );
    } catch (cause) {
      setOn(!next);
      setError(cause);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="lt-panel lt-approval-switch">
      <label className="lt-switch">
        <input
          type="checkbox"
          role="switch"
          checked={on}
          disabled={!may}
          aria-busy={busy}
          onChange={(event) => void set(event.target.checked)}
        />
        <span className="lt-switch-track" aria-hidden="true" />
        New posts wait for approval
      </label>
      <p className="lt-label lt-dim">
        {may
          ? 'Posts already in the calendar do not change. A contributor’s posts always wait.'
          : 'An owner or an admin sets this.'}
      </p>
      <p className="lt-sr-only" role="status">
        {said}
      </p>
      {error != null && <Failed error={error} title="The setting was not changed." />}
    </div>
  );
}
