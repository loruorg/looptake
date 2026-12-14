/**
 * How the application screens print a number, a date and a query string, consistently.
 * Pure; nothing formats at module scope, to avoid hydration mismatches.
 */

/**
 * A whole number with thousands separators. `en-US` is pinned so separators are consistent.
 */
export function int(value: number): string {
  return Math.trunc(value).toLocaleString('en-US');
}

/** A short number for an axis tick: 0, 1.2K, 184K, 2.1M. */
export function compact(value: number): string {
  return new Intl.NumberFormat('en-US', {
    notation: 'compact',
    maximumFractionDigits: 1,
  }).format(value);
}

/**
 * A signed integer, with the sign always rendered (colour is never the only cue).
 */
export function signed(value: number): string {
  return `${value >= 0 ? '+' : '-'}${int(Math.abs(value))}`;
}

/**
 * Percentage change from the previous window, or null when there is no baseline.
 */
export function changePercent(now: number, previous: number): number | null {
  if (!Number.isFinite(now) || !Number.isFinite(previous) || previous === 0) return null;
  return Math.round(((now - previous) / previous) * 100);
}

const DATE = new Intl.DateTimeFormat('en-GB', {
  day: 'numeric',
  month: 'short',
  year: 'numeric',
});

const DATE_TIME = new Intl.DateTimeFormat('en-GB', {
  day: 'numeric',
  month: 'short',
  year: 'numeric',
  hour: '2-digit',
  minute: '2-digit',
});

const DAY_MONTH = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short' });

function parse(iso: string | null | undefined): Date | null {
  if (!iso) return null;
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? null : date;
}

/** `12 Aug 2026`, or a dash when the API sent null. */
export function dateLabel(iso: string | null | undefined): string {
  const date = parse(iso);
  return date ? DATE.format(date) : '-';
}

/** `12 Aug 2026, 11:02`, in the reader's own zone. A schedule is read locally or not at all. */
export function dateTimeLabel(iso: string | null | undefined): string {
  const date = parse(iso);
  return date ? DATE_TIME.format(date) : '-';
}

/** `12 Aug`. For an axis, where the year is already in the caption. */
export function dayMonthLabel(iso: string): string {
  const date = parse(iso);
  return date ? DAY_MONTH.format(date) : iso;
}

/**
 * The local calendar day a timestamp falls on, as `YYYY-MM-DD` (local, as the reader groups days).
 */
export function dayKey(iso: string): string {
  const date = parse(iso);
  if (!date) return iso.slice(0, 10);
  const month = `${date.getMonth() + 1}`.padStart(2, '0');
  const day = `${date.getDate()}`.padStart(2, '0');
  return `${date.getFullYear()}-${month}-${day}`;
}

/** An ISO date `YYYY-MM-DD` for a query parameter, `days` before now. Local calendar. */
export function daysAgoDate(days: number): string {
  const date = new Date();
  date.setDate(date.getDate() - days);
  return dayKey(date.toISOString());
}

/** Today as `YYYY-MM-DD`, local calendar. */
export function todayDate(): string {
  return dayKey(new Date().toISOString());
}

/**
 * How long ago something happened, in the coarsest unit that is still true.
 */
export function agoLabel(iso: string | null | undefined, never = 'Never'): string {
  const date = parse(iso);
  if (!date) return never;
  const seconds = Math.round((Date.now() - date.getTime()) / 1000);
  if (seconds < 60) return 'Just now';
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.round(hours / 24);
  if (days < 30) return `${days} d ago`;
  return dateLabel(iso);
}

/** Whole days from now until a moment. Negative once it has passed. */
export function daysUntil(iso: string | null | undefined): number | null {
  const date = parse(iso);
  if (!date) return null;
  return Math.floor((date.getTime() - Date.now()) / 86_400_000);
}

/**
 * A query string from the parameters that have a value. Undefined, null and `''` are dropped,
 * since the API rejects empty values.
 */
export function qs(params: Record<string, string | number | boolean | undefined | null>): string {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value === undefined || value === null || value === '') continue;
    search.set(key, String(value));
  }
  const text = search.toString();
  return text ? `?${text}` : '';
}

/** Two letters for a monogram, taken from a handle or a name. */
export function initials(text: string): string {
  const cleaned = text.replace(/^@/, '').trim();
  if (!cleaned) return '?';
  const words = cleaned.split(/[\s._-]+/).filter(Boolean);
  if (words.length >= 2) return `${words[0][0]}${words[1][0]}`;
  return cleaned.slice(0, 2);
}

/** Sentence case for a wire value like `not_found` or `talkinghead`. */
export function humanise(value: string): string {
  const spaced = value.replace(/[_-]+/g, ' ');
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}
