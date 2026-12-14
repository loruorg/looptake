/**
 * The Lab history's filters: what the screen asks `GET /lab/runs` for, and how the address bar
 * keeps them, so a filtered history reloads and can be shared. Pure.
 *
 * The address uses its own names (`htool`, `hmodel`, `hdate`, `hfrom`, `hto`, `hfailed`, `hliked`,
 * `hdownloaded`, `hq`), because `?mode=`, `?model=` and `?from=` already open the Lab on a tool.
 * A tool is a set of run kinds: Lipsync lists its lip-syncs and talking photos.
 */
import type { ToolId } from '../data/appTools';
import { TOOLS, toolForMode } from '../data/appTools';
import type { DatePreset } from './assets';
import { SEARCH_MAX, fromOf, searchTerm } from './assets';
import type { RunKind } from './director';
import { RUN_KINDS } from './director';

/** A preset, or a range of whole local days. */
export type HistoryDate = DatePreset | 'custom';

export interface HistoryQuery {
  /** One tool's runs, every run (`all`), or null for the runs of the tool the Lab has open. */
  readonly tool: ToolId | 'all' | null;
  /** A catalog id one of the run's takes ran on, or every model. */
  readonly model: string | null;
  readonly date: HistoryDate;
  /** A custom range, `YYYY-MM-DD`, both days included. Empty for an open end. */
  readonly since: string;
  readonly until: string;
  readonly hideFailed: boolean;
  readonly liked: boolean;
  readonly downloaded: boolean;
  /** Words in the prompt. */
  readonly search: string;
}

export const ALL_RUNS: HistoryQuery = {
  tool: null,
  model: null,
  date: 'any',
  since: '',
  until: '',
  hideFailed: false,
  liked: false,
  downloaded: false,
  search: '',
};

export const HISTORY_DATES: readonly { readonly id: HistoryDate; readonly label: string }[] = [
  { id: 'any', label: 'Any time' },
  { id: 'today', label: 'Today' },
  { id: 'week', label: 'Last 7 days' },
  { id: 'month', label: 'Last 30 days' },
  { id: 'custom', label: 'Between dates' },
];

/** The run kinds a tool's history lists. Empty for a tool that is not a run kind of its own. */
export function kindsOf(tool: ToolId): readonly RunKind[] {
  return RUN_KINDS.filter((kind) => toolForMode(kind).id === tool);
}

/** The tools the history filters by, in the tool list's order. */
export const HISTORY_TOOLS = TOOLS.filter((tool) => kindsOf(tool.id).length > 0);

/** The tool whose runs are listed: the one asked for, else the open one when it has runs of its own. */
export function toolOf(query: HistoryQuery, open: ToolId): ToolId | null {
  const tool = query.tool ?? open;
  return tool === 'all' || kindsOf(tool).length === 0 ? null : tool;
}

/** The address bar's names for the filters. */
export const HISTORY_PARAMS = ['htool', 'hmodel', 'hdate', 'hfrom', 'hto', 'hfailed', 'hliked', 'hdownloaded', 'hq'] as const;

/** Runs per history page. */
export const HISTORY_PAGE = 24;

/** The longest `model` the API takes. */
const MODEL_MAX = 120;

const DAY = /^(\d{4})-(\d{2})-(\d{2})$/;

/** A real calendar day as `YYYY-MM-DD`, or empty. */
function day(raw: string | null): string {
  const match = DAY.exec(raw?.trim() ?? '');
  if (!match) return '';
  const [, year, month, date] = match.map(Number);
  const parsed = new Date(year, month - 1, date);
  return parsed.getFullYear() === year && parsed.getMonth() === month - 1 && parsed.getDate() === date ? match[0] : '';
}

/** Read the filters from a query string. Anything unknown or malformed reads as no filter. */
export function readHistory(search: string): HistoryQuery {
  const params = new URLSearchParams(search);
  const asked = params.get('htool')?.trim();
  const tool = asked === 'all' ? 'all' : (HISTORY_TOOLS.find((entry) => entry.id === asked)?.id ?? null);
  const model = params.get('hmodel')?.trim() ?? '';
  const date = HISTORY_DATES.find((entry) => entry.id === params.get('hdate')?.trim())?.id ?? 'any';
  const since = day(params.get('hfrom'));
  const until = day(params.get('hto'));
  return {
    tool,
    model: model !== '' && model.length <= MODEL_MAX ? model : null,
    // A range with no day in it is no range.
    date: date === 'custom' && since === '' && until === '' ? 'any' : date,
    since: date === 'custom' ? since : '',
    until: date === 'custom' ? until : '',
    hideFailed: params.get('hfailed') === 'hide',
    liked: params.get('hliked') === '1',
    downloaded: params.get('hdownloaded') === '1',
    search: searchTerm(params.get('hq') ?? ''),
  };
}

/** The query string with these filters in it, every other parameter kept. Unset filters are left out. */
export function writeHistory(query: HistoryQuery, search: string): string {
  const params = new URLSearchParams(search);
  for (const name of HISTORY_PARAMS) params.delete(name);
  if (query.tool) params.set('htool', query.tool);
  if (query.model) params.set('hmodel', query.model);
  if (query.date !== 'any') params.set('hdate', query.date);
  if (query.date === 'custom' && day(query.since)) params.set('hfrom', query.since);
  if (query.date === 'custom' && day(query.until)) params.set('hto', query.until);
  if (query.hideFailed) params.set('hfailed', 'hide');
  if (query.liked) params.set('hliked', '1');
  if (query.downloaded) params.set('hdownloaded', '1');
  const words = searchTerm(query.search);
  if (words) params.set('hq', words);
  const text = params.toString();
  return text === '' ? '' : `?${text}`;
}

/** How many filters narrow the history, for the Filter button. The tool is not counted. */
export function activeFilters(query: HistoryQuery): number {
  return (
    Number(query.model !== null) +
    Number(query.date !== 'any') +
    Number(query.hideFailed) +
    Number(query.liked) +
    Number(query.downloaded) +
    Number(searchTerm(query.search) !== '')
  );
}


function midnight(raw: string, plusDays = 0): Date | null {
  const match = DAY.exec(raw);
  if (!match) return null;
  const [, year, month, date] = match.map(Number);
  return new Date(year, month - 1, date + plusDays);
}

/**
 * The bounds the date filter means, as RFC 3339: `from` inclusive, `to` exclusive. A custom range
 * runs from local midnight of its first day to local midnight after its last, in either order.
 */
export function historyRange(query: HistoryQuery, now: Date): { from: string | null; to: string | null } {
  if (query.date !== 'custom') return { from: fromOf(query.date, now), to: null };
  const [first, last] = query.since && query.until && query.since > query.until ? [query.until, query.since] : [query.since, query.until];
  return { from: midnight(first)?.toISOString() ?? null, to: midnight(last, 1)?.toISOString() ?? null };
}

/** The query string `GET /lab/runs` gets for these filters, the open tool and this page. */
export function runsQueryString(
  query: HistoryQuery,
  open: ToolId,
  page: { limit: number; cursor: string | null },
  now: Date,
): string {
  const params = new URLSearchParams();
  const tool = toolOf(query, open);
  if (tool) params.set('kind', kindsOf(tool).join(','));
  if (query.model) params.set('model', query.model);
  const { from, to } = historyRange(query, now);
  if (from) params.set('from', from);
  if (to) params.set('to', to);
  if (query.hideFailed) params.set('failed', 'false');
  if (query.liked) params.set('liked', 'true');
  if (query.downloaded) params.set('downloaded', 'true');
  const words = searchTerm(query.search).slice(0, SEARCH_MAX);
  if (words) params.set('search', words);
  params.set('limit', String(Math.min(100, Math.max(1, Math.trunc(page.limit)))));
  if (page.cursor) params.set('cursor', page.cursor);
  return `?${params.toString()}`;
}
