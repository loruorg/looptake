/** Spend caps (billing off only) and receipt links. Amounts are USD of provider cost. */
import { field } from './api';

export interface SpendCap {
  readonly workspaceId: string | null;
  readonly name: string;
  readonly capUsd: number | null;
  readonly spentUsd: number;
}

export interface Caps {
  readonly periodStart: string;
  readonly canEdit: boolean;
  readonly caps: readonly SpendCap[];
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

function usd(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? Math.max(0, value) : null;
}

export function readCaps(value: unknown): Caps {
  const caps = field(value, 'caps');
  return {
    periodStart: text(field(value, 'periodStart')),
    canEdit: field(value, 'canEdit') === true,
    caps: (Array.isArray(caps) ? caps : []).map((row) => ({
      workspaceId: typeof field(row, 'workspaceId') === 'string' ? text(field(row, 'workspaceId')) : null,
      name: text(field(row, 'name')),
      capUsd: usd(field(row, 'capUsd')),
      spentUsd: usd(field(row, 'spentUsd')) ?? 0,
    })),
  };
}

/** Empty clears the cap. Undefined refuses invalid input. Zero stops paid jobs. */
export function capDollars(input: string): number | null | undefined {
  const value = input.trim();
  if (value === '') return null;
  if (!/^\d+(?:\.\d{1,2})?$/.test(value)) return undefined;
  const amount = Number(value);
  return Number.isFinite(amount) && amount <= 1_000_000 ? amount : undefined;
}

export function money(usd: number): string {
  return new Intl.NumberFormat('en-US', {
    style: 'currency',
    currency: 'USD',
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(usd);
}

/** Receipt links must use HTTPS. */
export function receiptLink(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  try {
    const url = new URL(value);
    return url.protocol === 'https:' && !url.username && !url.password ? url.href : null;
  } catch {
    return null;
  }
}
