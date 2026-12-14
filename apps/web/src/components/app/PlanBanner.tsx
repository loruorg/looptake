/**
 * A small banner in the app shell when the plan needs a person: a failed payment in its grace
 * days, or a month whose usage is used up.
 *
 * Draws nothing until `GET /me` answers, and nothing when the read fails or billing is off.
 */
import { useEffect, useState } from 'react';
import { API_V1, apiRequest, field } from '../../lib/api';
import { OUT_OF_USAGE, isUsedUp, parseUsage, resetDay } from '../../lib/usage';
import type { Usage } from '../../lib/usage';
import { dateLabel } from './format';

export default function PlanBanner() {
  const [usage, setUsage] = useState<Usage | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    const load = () =>
      apiRequest<unknown>('GET', `${API_V1}/me`, { signal: controller.signal }).then(
        (me) => setUsage(parseUsage(field(me, 'usage'))),
        () => {},
      );
    void load();
    window.addEventListener('lt:usage', load);
    return () => {
      controller.abort();
      window.removeEventListener('lt:usage', load);
    };
  }, []);

  if (usage === null || usage.billing === 'off') return null;
  const pastDue = usage.plan?.status === 'past_due';
  if (!pastDue && !isUsedUp(usage)) return null;

  return (
    <div className="lt-alert lt-verify-banner" role="note">
      <p>
        {pastDue
          ? `The last payment failed. Update the card by ${dateLabel(usage.plan?.graceEndsAt ?? null)}, or the team moves to Free.`
          : `${OUT_OF_USAGE} It resets ${resetDay(usage)}.`}
      </p>
      <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/app/settings/billing">
        Plan and billing
      </a>
    </div>
  );
}
