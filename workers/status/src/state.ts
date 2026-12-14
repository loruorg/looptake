/**
 * The checks and their history. Pure functions over one JSON value, which lives under one KV key:
 * one read per page view and one write per check run.
 */

export type ServiceId = 'api' | 'site' | 'models' | 'cdn';

export interface Service {
  readonly id: ServiceId;
  readonly name: string;
  readonly url: string;
  readonly method: 'GET' | 'HEAD';
  /** What a good answer looks like, beyond a 2xx status. */
  readonly accept: (response: Response) => Promise<string | null>;
}

const contentType = (prefix: string) => async (response: Response) => {
  const type = response.headers.get('content-type') ?? '';
  return type.startsWith(prefix) ? null : `content-type ${type || 'missing'}`;
};

export const SERVICES: readonly Service[] = [
  { id: 'api', name: 'API', url: 'https://api.looptake.com/health', method: 'GET', accept: async () => null },
  { id: 'site', name: 'Website and app', url: 'https://looptake.com/', method: 'GET', accept: contentType('text/html') },
  {
    id: 'models',
    name: 'Model catalog',
    url: 'https://looptake.com/api/v1/models',
    method: 'GET',
    accept: async (response) => {
      const body = (await response.json().catch(() => null)) as { success?: boolean } | null;
      return body?.success === true ? null : 'no success envelope';
    },
  },
  {
    id: 'cdn',
    name: 'Media CDN',
    url: 'https://cdn.looptake.com/media/showcase/grandma-dj-360.jpg',
    method: 'HEAD',
    accept: contentType('image/'),
  },
];

/** Days of history kept and drawn. */
export const HISTORY_DAYS = 90;

/** Minutes between check runs. Matches the cron trigger in wrangler.jsonc. */
export const INTERVAL_MINUTES = 5;

export interface CheckResult {
  readonly ok: boolean;
  /** HTTP status, or null when no answer came back. */
  readonly status: number | null;
  readonly ms: number;
  readonly at: string;
  readonly error?: string;
}

export interface DayStats {
  checks: number;
  up: number;
  /** Sum of response times of the checks that passed, for the day's average. */
  upMs: number;
}

export interface State {
  checkedAt: string | null;
  latest: Partial<Record<ServiceId, CheckResult>>;
  /** `YYYY-MM-DD` (UTC) to the day's counts per service. */
  days: Record<string, Partial<Record<ServiceId, DayStats>>>;
}

export const EMPTY: State = { checkedAt: null, latest: {}, days: {} };

export const dayKey = (at: Date): string => at.toISOString().slice(0, 10);

/** The last `HISTORY_DAYS` day keys, oldest first, ending with the day of `now`. */
export function historyDays(now: Date): string[] {
  const today = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
  return Array.from({ length: HISTORY_DAYS }, (_, i) => dayKey(new Date(today - (HISTORY_DAYS - 1 - i) * 86_400_000)));
}

/** Adds one run's results and drops days older than the history. Returns a new state. */
export function record(state: State, results: Partial<Record<ServiceId, CheckResult>>, now: Date): State {
  const keep = new Set(historyDays(now));
  const days: State['days'] = {};
  for (const [day, stats] of Object.entries(state.days)) if (keep.has(day)) days[day] = structuredClone(stats);
  const today = (days[dayKey(now)] ??= {});
  for (const [id, result] of Object.entries(results) as [ServiceId, CheckResult][]) {
    const stats = (today[id] ??= { checks: 0, up: 0, upMs: 0 });
    stats.checks += 1;
    if (result.ok) {
      stats.up += 1;
      stats.upMs += result.ms;
    }
  }
  return { checkedAt: now.toISOString(), latest: { ...state.latest, ...results }, days };
}

/** Share of passing checks, from 0 to 1, or null with no checks. */
export function uptime(stats: readonly (DayStats | undefined)[]): number | null {
  let checks = 0;
  let up = 0;
  for (const s of stats) {
    checks += s?.checks ?? 0;
    up += s?.up ?? 0;
  }
  return checks === 0 ? null : up / checks;
}

export interface ServiceSummary {
  readonly id: ServiceId;
  readonly name: string;
  readonly url: string;
  readonly status: 'up' | 'down' | 'unknown';
  readonly latest: CheckResult | null;
  readonly uptime: number | null;
  readonly days: readonly { readonly date: string; readonly checks: number; readonly up: number; readonly uptime: number | null }[];
}

export interface Summary {
  readonly status: 'up' | 'down' | 'unknown';
  readonly checkedAt: string | null;
  readonly intervalMinutes: number;
  readonly services: readonly ServiceSummary[];
}

export function summarize(state: State, now: Date): Summary {
  const keys = historyDays(now);
  const services = SERVICES.map((service): ServiceSummary => {
    const latest = state.latest[service.id] ?? null;
    const days = keys.map((date) => {
      const stats = state.days[date]?.[service.id];
      return { date, checks: stats?.checks ?? 0, up: stats?.up ?? 0, uptime: uptime([stats]) };
    });
    return {
      id: service.id,
      name: service.name,
      url: service.url,
      status: latest === null ? 'unknown' : latest.ok ? 'up' : 'down',
      latest,
      uptime: uptime(keys.map((date) => state.days[date]?.[service.id])),
      days,
    };
  });
  const status = services.some((s) => s.status === 'down')
    ? 'down'
    : services.every((s) => s.status === 'up')
      ? 'up'
      : 'unknown';
  return { status, checkedAt: state.checkedAt, intervalMinutes: INTERVAL_MINUTES, services };
}
