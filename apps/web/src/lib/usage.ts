/**
 * The team's plan and usage as the app shows them: a share of the month on Looptake Cloud, the
 * provider cost with billing off. Reads the `usage` document that `GET /me`, `GET /usage` and the
 * billing screen share, and asks the API what a priced run would take of the month
 * (`POST /billing/estimate`), so the budget never reaches the browser.
 */
import { SESSION_API, apiRequest, field } from './api';
import { formatUsd } from './catalog';

export type SubscriptionStatus = 'free' | 'active' | 'canceling' | 'past_due' | 'canceled';

export interface UsagePlan {
  readonly id: string;
  readonly name: string;
  readonly interval: 'monthly' | 'yearly' | null;
  readonly seats: number;
  readonly status: SubscriptionStatus;
  /** When a past-due plan falls back to Free. */
  readonly graceEndsAt: string | null;
  /** Whether the Customer Portal manages the plan. A grant or an Enterprise deal does not. */
  readonly managedByStripe: boolean;
}

export interface Usage {
  /** `off` on a self-hosted server without Stripe: no plan, no limit. */
  readonly billing: 'plans' | 'off';
  readonly plan: UsagePlan | null;
  readonly periodStart: string;
  readonly periodEnd: string;
  /** The share of the month used, one decimal. Null with billing off. */
  readonly percentUsed: number | null;
  /** The month's provider cost, with billing off only. */
  readonly costUsd: number | null;
  readonly parallelJobs: number | null;
}

const text = (value: unknown): string | null => (typeof value === 'string' && value.length > 0 ? value : null);
const num = (value: unknown): number | null => (typeof value === 'number' && Number.isFinite(value) ? value : null);

/** Reads a `usage` document, or null when it is not one. */
export function parseUsage(raw: unknown): Usage | null {
  const billing = field(raw, 'billing');
  if (billing !== 'plans' && billing !== 'off') return null;
  const plan = field(raw, 'plan');
  const period = field(raw, 'period');
  const interval = field(plan, 'interval');
  return {
    billing,
    plan:
      plan && typeof plan === 'object'
        ? {
            id: text(field(plan, 'id')) ?? 'free',
            name: text(field(plan, 'name')) ?? 'Free',
            interval: interval === 'monthly' || interval === 'yearly' ? interval : null,
            seats: num(field(plan, 'seats')) ?? 1,
            status: (text(field(plan, 'status')) ?? 'free') as SubscriptionStatus,
            graceEndsAt: text(field(plan, 'graceEndsAt')),
            managedByStripe: field(plan, 'managedByStripe') === true,
          }
        : null,
    periodStart: text(field(period, 'start')) ?? '',
    periodEnd: text(field(period, 'end')) ?? '',
    percentUsed: num(field(raw, 'percentUsed')),
    costUsd: num(field(raw, 'costUsd')),
    parallelJobs: num(field(raw, 'parallelJobs')),
  };
}

/** "Jan 4": the day the meter starts again. */
export function resetDay(usage: Usage): string {
  const end = new Date(usage.periodEnd);
  return Number.isNaN(end.getTime()) ? '' : end.toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
}

/** "Plus: 37% used, resets Jan 4", or "$12.40 this month" with billing off. */
export function usageLine(usage: Usage): string {
  if (usage.billing === 'off') return `${formatUsd(usage.costUsd ?? 0)} provider cost this month`;
  const name = usage.plan?.name ?? 'Free';
  return `${name}: ${Math.round(usage.percentUsed ?? 0)}% used, resets ${resetDay(usage)}`;
}

/** True when the month's usage is gone: only unlimited models and own keys still run. */
export function isUsedUp(usage: Usage): boolean {
  return usage.billing === 'plans' && (usage.percentUsed ?? 0) >= 100;
}

/** One job of a run as the run bar priced it. */
export interface PricedItem {
  readonly model: string;
  readonly tier: string;
  readonly seconds?: number;
  readonly count?: number;
  readonly usd: number;
}

/** What a priced run would take of the month. */
export interface Share {
  readonly percentUsed: number | null;
  /** Null with billing off. */
  readonly percentOfBudget: number | null;
  /** Null when nothing counts, or with billing off. */
  readonly moreLikeThis: number | null;
  /** The provider cost, with billing off only. */
  readonly costUsd: number | null;
  /** Items on an unlimited model, which count for nothing. */
  readonly relaxedItems: number;
}

/** Asks the API what these items would take of the month. */
export async function estimateShare(items: readonly PricedItem[], signal?: AbortSignal): Promise<Share> {
  const data = await apiRequest('POST', `${SESSION_API}/billing/estimate`, { body: { items }, signal });
  return {
    percentUsed: num(field(data, 'percentUsed')),
    percentOfBudget: num(field(data, 'percentOfBudget')),
    moreLikeThis: num(field(data, 'moreLikeThis')),
    costUsd: num(field(data, 'costUsd')),
    relaxedItems: num(field(data, 'relaxedItems')) ?? 0,
  };
}

/** "About 2% of your month · about 23 more like this", "Unlimited, relaxed queue", or a cost. */
export function shareLine(share: Share, items: number): string {
  if (share.costUsd !== null) return `${formatUsd(share.costUsd)} provider cost`;
  if (items > 0 && share.relaxedItems === items) return 'Unlimited, relaxed queue';
  const percent = share.percentOfBudget ?? 0;
  const of = percent < 1 ? 'Under 1% of your month' : `About ${Math.round(percent)}% of your month`;
  return share.moreLikeThis === null ? of : `${of} · about ${share.moreLikeThis.toLocaleString('en-US')} more like this`;
}

/** The four ways on when the month's usage is gone. */
export const OUT_OF_USAGE_CHOICES: readonly { readonly label: string; readonly href: string }[] = [
  { label: 'Run on an unlimited model', href: '/app/lab' },
  { label: 'Use your own provider keys', href: '/app/settings' },
  { label: 'Upgrade your plan', href: '/app/settings/billing' },
  { label: 'Wait for the reset', href: '/app/settings/billing' },
];

/** The sentence for a run the month cannot cover. */
export const OUT_OF_USAGE =
  "This month's usage is used up. Run on an unlimited model, use your own provider keys, upgrade, or wait for the reset.";
