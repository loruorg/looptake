/**
 * What a job costs, as the app shows it: credits on Looptake Cloud, the provider's USD price on a
 * server with billing off. The mode comes from the `usage` document (`billing: 'off'`) and is
 * kept in the browser, so the next page load starts in the right unit.
 */
import { CREDIT_MICROS } from '../data/plans.gen';
import { formatUsd } from './catalog';

const KEY = 'lt-billing-off';

let billingOff = (() => {
  try {
    return typeof localStorage !== 'undefined' && localStorage.getItem(KEY) === '1';
  } catch {
    return false;
  }
})();

/** Records the server's billing mode, read from a `usage` document. */
export function setBillingOff(off: boolean): void {
  billingOff = off;
  try {
    if (off) localStorage.setItem(KEY, '1');
    else localStorage.removeItem(KEY);
  } catch {
    // Storage blocked: the mode holds for this page only.
  }
}

/** The credits a provider price in USD takes, rounded up as the API rounds it. */
export function creditsOf(usd: number): number {
  if (!(usd > 0)) return 0;
  return Math.ceil((usd * 1_000_000) / CREDIT_MICROS - 1e-9);
}

/** "152 credits", or "$1.51" with billing off. */
export function formatCost(usd: number): string {
  if (billingOff) return formatUsd(usd);
  const n = creditsOf(usd);
  return `${n.toLocaleString('en-US')} ${n === 1 ? 'credit' : 'credits'}`;
}
