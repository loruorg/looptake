/**
 * What a job costs, as the app shows it: credits on Looptake Cloud, the provider's USD price on a
 * server with billing off. The mode comes from the `usage` document (`billing: 'off'`) and is
 * kept in the browser, so the next page load starts in the right unit.
 */
import { creditsFor } from '../data/cloudPlans';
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

/** "55 credits", or "$0.52" with billing off. */
export function formatCost(usd: number): string {
  if (billingOff) return formatUsd(usd);
  const n = creditsFor(usd);
  return `${n.toLocaleString('en-US')} ${n === 1 ? 'credit' : 'credits'}`;
}
