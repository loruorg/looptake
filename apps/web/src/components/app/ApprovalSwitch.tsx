/**
 * The workspace approval requirement. `PATCH /api/session/workspaces/approval` sets it, but no
 * endpoint reads it back, so the current value is unknown.
 *
 * Hence two buttons that say what they set, not a toggle; the screen says what it does not know
 * and, after a change, shows the value the API returned. Admins and owners only.
 */
import { useState } from 'react';
import { SESSION_API, apiRequest } from '../../lib/api';
import { Failed } from './ScreenState';
import { bool, str } from './parse';
import { seatPowers } from '../../lib/approvals';

interface Props {
  /** The workspace this control acts on. Null means the team's default. */
  readonly workspaceId: string | null;
  readonly workspaceName: string;
  /** From `GET /api/session/team`. Null while it is still being read. */
  readonly role: string | null;
}

/** What the last successful change reported, which is the only reading this screen can have. */
interface Applied {
  readonly required: boolean;
  /** The endpoint's own sentence about what the change reaches. Printed rather than paraphrased. */
  readonly appliesTo: string | null;
}

export default function ApprovalSwitch({ workspaceId, workspaceName, role }: Props) {
  const powers = seatPowers(role);
  const [busy, setBusy] = useState<'on' | 'off' | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [applied, setApplied] = useState<Applied | null>(null);
  const [said, setSaid] = useState('');

  async function set(required: boolean) {
    setBusy(required ? 'on' : 'off');
    setError(null);
    try {
      const body: Record<string, unknown> = { required };
      if (workspaceId !== null) body.workspaceId = workspaceId;

      const data = await apiRequest<unknown>('PATCH', `${SESSION_API}/workspaces/approval`, {
        body,
      });
      // The value the API reported, not the value that was asked for.
      const now = bool(data, 'approvalRequired', required);
      setApplied({ required: now, appliesTo: str(data, 'appliesTo') });
      setSaid(
        now
          ? `New posts in ${workspaceName} now wait for an approval before they publish.`
          : `New posts in ${workspaceName} now publish without waiting for an approval.`,
      );
    } catch (cause) {
      setError(cause);
    } finally {
      setBusy(null);
    }
  }

  if (role !== null && !powers.setsRequirement) {
    return (
      <div className="lt-note lt-approval-switch">
        <p>
          <strong>Approval requirement.</strong> Whether new posts in {workspaceName} wait for a
          decision is set by an owner or an admin. A reviewer seat does not carry it deliberately:
          somebody who could switch the requirement off could clear a whole queue at once without
          deciding a single post.
        </p>
      </div>
    );
  }

  return (
    <div className="lt-panel lt-approval-switch">
      <h3>Approval requirement</h3>

      <p className="lt-sr-only" role="status">
        {said}
      </p>

      <p>
        When this is on, every post created in {workspaceName} afterwards waits for somebody with
        approval rights before it publishes. A post that is waiting keeps its slot, passes it
        without publishing, and does not fail or warn: the{' '}
        <a href="/app/approvals">approval queue</a> is where it becomes visible.
      </p>

      {/* The endpoint's own explanation, printed verbatim. */}
      <p>
        Either change applies to posts created after it: posts already in the calendar keep the
        approval state they were created with. Turning it on does not freeze the month you already
        have, and turning it off does not release what is already waiting.
      </p>

      <p>
        A contributor is the exception in one direction. Everything a contributor schedules waits
        for a decision whatever this is set to, because the seat requires it rather than the
        workspace. There is no seat that is exempt.
      </p>

      {applied === null ? (
        <div className="lt-alert" role="note">
          <p>
            <strong>Looptake cannot show you the current setting.</strong> The API sets this value and
            has no endpoint that reads it back, so this screen would have to guess, and a switch
            drawn in a guessed position is worse than no switch. Press the state you want; the
            answer below is then the value the API reported.
          </p>
        </div>
      ) : (
        <div className="lt-note" role="status">
          <p>
            As of your last change, new posts in {workspaceName}{' '}
            <strong>{applied.required ? 'wait for an approval' : 'publish without one'}</strong>.
          </p>
          {applied.appliesTo && <p>Looptake says this applies to {applied.appliesTo}.</p>}
        </div>
      )}

      {error != null && <Failed error={error} title="The setting was not changed." />}

      {/* Both buttons always pressable: the screen cannot know the current state. */}
      <div className="lt-cluster">
        <button
          type="button"
          className="lt-btn lt-btn-primary"
          aria-busy={busy === 'on'}
          aria-disabled={busy !== null}
          onClick={() => {
            if (busy !== null) return;
            void set(true);
          }}
        >
          {busy === 'on' ? 'Setting' : 'Require approval for new posts'}
        </button>
        <button
          type="button"
          className="lt-btn lt-btn-quiet"
          aria-busy={busy === 'off'}
          aria-disabled={busy !== null}
          onClick={() => {
            if (busy !== null) return;
            void set(false);
          }}
        >
          {busy === 'off' ? 'Setting' : 'Let new posts publish without one'}
        </button>
      </div>
    </div>
  );
}
