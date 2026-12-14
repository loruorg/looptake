/**
 * The shared performance report, from the sender's side. A report link shows one workspace's
 * numbers for a fixed period to someone with no account; `components/report/ReportScreen.tsx` is
 * what the recipient opens.
 *
 * The bounds are checked against the API by a test in `apps/api/src/routes/v1/analytics.rs`.
 */

/** `MAX_LABEL` in `apps/api/src/routes/v1/analytics.rs`. */
export const MAX_REPORT_LABEL = 120;

/** The lifetime bounds that file enforces, and the default it applies when none is sent. */
export const MIN_REPORT_DAYS = 1;
export const MAX_REPORT_DAYS = 30;
export const DEFAULT_REPORT_DAYS = 7;

/**
 * One report link, as the mint response describes it. `url` appears only in that response; the
 * token cannot be read back later.
 */
export interface MintedReport {
  readonly id: string;
  readonly recipientLabel: string;
  readonly window: string;
  readonly periodStart: string | null;
  readonly periodEnd: string | null;
  readonly expiresAt: string | null;
  readonly url: string | null;
}

/**
 * Read a mint response, or null when it did not describe a link (a revoke needs the id).
 */
export function readMintedReport(data: unknown): MintedReport | null {
  if (typeof data !== 'object' || data === null) return null;
  const row = data as Record<string, unknown>;
  const id = typeof row.id === 'string' ? row.id : null;
  if (id === null || id.length === 0) return null;
  const text = (key: string): string | null =>
    typeof row[key] === 'string' && (row[key] as string).length > 0 ? (row[key] as string) : null;
  return {
    id,
    recipientLabel: text('recipientLabel') ?? 'Unnamed',
    window: text('window') ?? '',
    periodStart: text('periodStart'),
    periodEnd: text('periodEnd'),
    expiresAt: text('expiresAt'),
    url: text('url'),
  };
}
