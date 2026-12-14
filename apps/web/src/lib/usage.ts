/**
 * The team's plan and usage as the app shows them: credits on Looptake Cloud, the provider cost
 * with billing off. Reads the `usage` document that `GET /me`, `GET /usage` and the billing screen
 * share, and asks the API what a priced run would take in credits (`POST /billing/estimate`).
 */
import { SESSION_API, apiRequest, field } from './api';
import { formatUsd } from './catalog';
import { setBillingOff } from './cost';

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

/** The month in credits. */
export interface Balance {
  readonly used: number;
  readonly total: number;
  readonly left: number;
}

export interface Usage {
  /** `off` on a self-hosted server without Stripe: no plan, no limit. */
  readonly billing: 'plans' | 'off';
  readonly plan: UsagePlan | null;
  readonly periodStart: string;
  readonly periodEnd: string;
  /** The month's credits. Null with billing off. */
  readonly balance: Balance | null;
  /** The month's provider cost, with billing off only. */
  readonly costUsd: number | null;
  readonly parallelJobs: number | null;
}

const text = (value: unknown): string | null => (typeof value === 'string' && value.length > 0 ? value : null);
const num = (value: unknown): number | null => (typeof value === 'number' && Number.isFinite(value) ? value : null);

/** Reads a `balance` object, or null when it is not one. */
export function parseBalance(raw: unknown): Balance | null {
  const used = num(field(raw, 'used'));
  const total = num(field(raw, 'total'));
  const left = num(field(raw, 'left'));
  return used === null || total === null || left === null ? null : { used, total, left };
}

/** "1,200": a whole number of credits. */
export const credits = (n: number): string => Math.round(n).toLocaleString('en-US');

/** The share of the month's credits used, from 0 to 1. */
export function usedShare(balance: Balance | null): number {
  if (!balance) return 0;
  return balance.total <= 0 ? 1 : Math.min(1, Math.max(0, balance.used / balance.total));
}

/** Reads a `usage` document, or null when it is not one. */
export function parseUsage(raw: unknown): Usage | null {
  const billing = field(raw, 'billing');
  if (billing !== 'plans' && billing !== 'off') return null;
  setBillingOff(billing === 'off');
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
    balance: parseBalance(field(raw, 'balance')),
    costUsd: num(field(raw, 'costUsd')),
    parallelJobs: num(field(raw, 'parallelJobs')),
  };
}

/** "Jan 4": the day the meter starts again. */
export function resetDay(usage: Usage): string {
  const end = new Date(usage.periodEnd);
  return Number.isNaN(end.getTime()) ? '' : end.toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
}

/** "Plus: 820 of 2,200 credits used, resets Jan 4", or "$12.40 this month" with billing off. */
export function usageLine(usage: Usage): string {
  if (usage.billing === 'off') return `${formatUsd(usage.costUsd ?? 0)} provider cost this month`;
  const name = usage.plan?.name ?? 'Free';
  const b = usage.balance;
  const used = b ? `${credits(b.used)} of ${credits(b.total)} credits used` : 'credits unknown';
  return `${name}: ${used}, resets ${resetDay(usage)}`;
}

/** True when the month's credits are gone: only unlimited models and own keys still run. */
export function isUsedUp(usage: Usage): boolean {
  return usage.billing === 'plans' && usage.balance !== null && usage.balance.left <= 0;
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
  /** The month's credits. Null with billing off. */
  readonly balance: Balance | null;
  /** The credits this run takes. Null with billing off. */
  readonly credits: number | null;
  /** Null when nothing counts, or with billing off. */
  readonly moreLikeThis: number | null;
  /** The provider cost, with billing off only. */
  readonly costUsd: number | null;
  /** Items on an unlimited model, which count for nothing. */
  readonly relaxedItems: number;
}

/** Asks the API what these items would take, in credits. */
export async function estimateShare(items: readonly PricedItem[], signal?: AbortSignal): Promise<Share> {
  const data = await apiRequest('POST', `${SESSION_API}/billing/estimate`, { body: { items }, signal });
  return {
    balance: parseBalance(field(data, 'balance')),
    credits: num(field(data, 'credits')),
    moreLikeThis: num(field(data, 'moreLikeThis')),
    costUsd: num(field(data, 'costUsd')),
    relaxedItems: num(field(data, 'relaxedItems')) ?? 0,
  };
}

/** "152 credits · about 23 more like this", "Unlimited, relaxed queue", or a cost. */
export function shareLine(share: Share, items: number): string {
  if (share.costUsd !== null) return `${formatUsd(share.costUsd)} provider cost`;
  if (items > 0 && share.relaxedItems === items) return 'Unlimited, relaxed queue';
  const n = share.credits ?? 0;
  const cost = `${credits(n)} ${n === 1 ? 'credit' : 'credits'}`;
  return share.moreLikeThis === null ? cost : `${cost} · about ${share.moreLikeThis.toLocaleString('en-US')} more like this`;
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
  "This month's credits are used up. Run on an unlimited model, use your own provider keys, upgrade, or wait for the reset.";
