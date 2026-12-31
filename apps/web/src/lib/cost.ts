/**
 * What a job costs, as the app shows it: credits on Looptake Cloud, the provider's USD price on a
 * server with billing off. The mode comes from the `usage` document (`billing: 'off'`) and is
 * kept in the browser, so the next page load switches to the right unit once it has hydrated.
 */
import { useEffect, useSyncExternalStore } from 'react';
import { creditsFor } from '../data/cloudPlans';
import { formatUsd } from './catalog';

const KEY = 'lt-billing-off';

/**
 * Starts as credits on the server and in the browser alike: the first client render must match
 * the prerendered HTML, or React refuses to hydrate it (error #418). `useCostUnit` applies the
 * stored mode after that.
 */
let billingOff = false;

/**
 * The unit the island on screen draws in, set only by its root's render. An island that hydrates
 * after another one read the mode still draws its first render in credits.
 */
let shownOff = false;
const listeners = new Set<() => void>();

function storedOff(): boolean {
  try {
    return localStorage.getItem(KEY) === '1';
  } catch {
    return false;
  }
}

/** Records the server's billing mode, read from a `usage` document. */
export function setBillingOff(off: boolean): void {
  try {
    if (off) localStorage.setItem(KEY, '1');
    else localStorage.removeItem(KEY);
  } catch {
    // Storage blocked: the mode holds for this page only.
  }
  if (off === billingOff) return;
  billingOff = off;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/**
 * Call it once at the root of an island that shows prices. It re-renders the island when the unit
 * changes, and applies the unit the last page load stored once the island has hydrated.
 */
export function useCostUnit(): void {
  shownOff = useSyncExternalStore(subscribe, () => billingOff, () => false);
  useEffect(() => {
    if (storedOff()) setBillingOff(true);
  }, []);
}

/** Whether costs show in credits: false with billing off. */
export function inCredits(): boolean {
  return !shownOff;
}

/** "55 credits", or "$0.52" with billing off. */
export function formatCost(usd: number): string {
  if (shownOff) return formatUsd(usd);
  const n = creditsFor(usd);
  return `${n.toLocaleString('en-US')} ${n === 1 ? 'credit' : 'credits'}`;
}
