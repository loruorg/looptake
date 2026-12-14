/**
 * The arbitrary analytics range, from the screen's side: the browser's copy of the rules for a
 * `from`/`to` pair on `GET /analytics/overview` and `POST /analytics/reports`.
 *
 * Refuses before sending so the person sees the problem beside the field. Same refusals and
 * boundaries as the handler, worded for the form. `MAX_RANGE_DAYS` is checked against the API.
 */

/**
 * The longest span the API accepts, in days, both ends counted. 366 so a leap year fits.
 */
export const MAX_RANGE_DAYS = 366;

/**
 * The most days the trend chart draws before its loop gives up. Must stay strictly above
 * `MAX_RANGE_DAYS`, or a legal range is drawn truncated.
 */
export const MAX_TREND_DAYS = 400;

/** `YYYY-MM-DD`, which is what an `<input type="date">` produces and what the API parses. */
const DAY = /^\d{4}-\d{2}-\d{2}$/;

/**
 * A `YYYY-MM-DD` string as a UTC instant, or `null` when it is not one.
 * Round-trips the value, because `Date` rolls `2026-02-31` forward instead of failing.
 */
function parseDay(value: string): number | null {
  if (!DAY.test(value)) return null;
  const at = Date.parse(`${value}T00:00:00Z`);
  if (Number.isNaN(at)) return null;
  return new Date(at).toISOString().slice(0, 10) === value ? at : null;
}

const DAY_MS = 86_400_000;

/**
 * An instant as the `YYYY-MM-DD` day it falls on in UTC.
 *
 * The API reads range days in UTC and refuses a `to` after today in UTC, so the control's
 * ceiling must use UTC too, not the reader's local date.
 */
export function utcDay(at: Date): string {
  return at.toISOString().slice(0, 10);
}

/**
 * How many whole days a range covers, both ends counted, or `null` when either end is not a date.
 */
export function spanDays(from: string, to: string): number | null {
  const start = parseDay(from);
  const end = parseDay(to);
  if (start === null || end === null) return null;
  return Math.round((end - start) / DAY_MS) + 1;
}

/**
 * What is wrong with this range, as a sentence, or `null` when nothing is.
 * Checks in the handler's order. `today` is a parameter so tests can hit the boundary.
 */
export function rangeProblem(from: string, to: string, today: string): string | null {
  if (from.length === 0 || to.length === 0) {
    return 'A custom range needs both a start and an end.';
  }
  if (parseDay(from) === null) {
    return 'The start is not a date. Use the picker, or type it as 2026-01-01.';
  }
  if (parseDay(to) === null) {
    return 'The end is not a date. Use the picker, or type it as 2026-03-31.';
  }
  if (from > to) {
    return 'The start has to be on or before the end.';
  }
  if (to > today) {
    return 'The end cannot be after today. A period that has not finished cannot be compared with the one before it.';
  }
  const span = spanDays(from, to);
  if (span !== null && span > MAX_RANGE_DAYS) {
    return `A range can cover at most ${MAX_RANGE_DAYS} days, and this one covers ${span}. Ask for a shorter period, or ask twice.`;
  }
  return null;
}

/**
 * The period a report link covers, from the label the server stored (`28d` or
 * `2026-04-01..2026-06-30`). "the last" prefixes a window only; unknown shapes are returned as is.
 */
export function periodLabel(window: string): string {
  if (/^\d+d$/.test(window)) return `the last ${window}`;
  const range = /^(\d{4}-\d{2}-\d{2})\.\.(\d{4}-\d{2}-\d{2})$/.exec(window);
  return range === null ? window : `${range[1]} to ${range[2]}`;
}
