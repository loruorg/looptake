/**
 * What the posts did, for a period. Reads `GET /analytics/overview` (totals, per-network split)
 * and `GET /analytics/posts` (rows); nothing is shown that those cannot answer.
 *
 * The trend groups the period's posts by publishing day and sums their views since; the caption
 * says so. Export and share-report controls say what they cover (a report link ignores the
 * network filter). A custom range is a form with an Apply button, validated by
 * `lib/analyticsRange.ts`.
 */
import { useEffect, useId, useMemo, useRef, useState } from 'react';
import type { CSSProperties, FormEvent } from 'react';
import { API_V1, ApiError, apiErrorMessage, apiFile, apiRequest, field } from '../../lib/api';
import { currentWorkspaceId } from '../../lib/workspace';
import {
  DEFAULT_REPORT_DAYS,
  MAX_REPORT_DAYS,
  MAX_REPORT_LABEL,
  MIN_REPORT_DAYS,
  readMintedReport,
} from '../../lib/reports';
import type { MintedReport } from '../../lib/reports';
import {
  MAX_RANGE_DAYS,
  MAX_TREND_DAYS,
  periodLabel,
  rangeProblem,
  utcDay,
} from '../../lib/analyticsRange';
import { VICEVOX_NETWORKS, socialPlatformName } from '../../data/platforms';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import PlatformIcon from './PlatformIcon';
import { Empty, Failed, Loading } from './ScreenState';
import { saveBlob } from './download';
import { useLoad } from './useLoad';
import ViceVoxPrompt from './ViceVoxPrompt';
import type { Loaded } from './useLoad';
import { bool, num, rows, str } from './parse';
import {
  changePercent,
  compact,
  dateLabel,
  dateTimeLabel,
  dayKey,
  dayMonthLabel,
  humanise,
  int,
  qs,
  signed,
} from './format';

// ─────────────────────────────── vocabulary ───────────────────────────────

type WindowId = '7d' | '28d' | '90d';

/** What the period control can be set to. `custom` is the two date inputs, and is not a window. */
type PeriodId = WindowId | 'custom';

/** The three windows the API accepts, with the days each one is, for the post query's bounds. */
const WINDOWS: readonly { readonly id: WindowId; readonly label: string; readonly days: number }[] = [
  { id: '7d', label: 'Last 7 days', days: 7 },
  { id: '28d', label: 'Last 28 days', days: 28 },
  { id: '90d', label: 'Last 90 days', days: 90 },
];

/** The period control's options: the three windows, then the custom range. */
const PERIODS: readonly { readonly id: PeriodId; readonly label: string }[] = [
  ...WINDOWS.map((option) => ({ id: option.id, label: option.label.replace('Last ', '') })),
  { id: 'custom', label: 'Custom' },
];

/** A `from`/`to` pair as the query parameters carry it. */
interface Bounds {
  readonly from: string;
  readonly to: string;
}

/** The last `days` days, ending today, as the two UTC dates the API reads. */
function lastDays(days: number): Bounds {
  return {
    from: utcDay(new Date(Date.now() - days * 86_400_000)),
    to: utcDay(new Date()),
  };
}

type SortKey = 'views' | 'likes' | 'comments' | 'shares' | 'saves' | 'clicks' | 'publishedAt';

/** Rows per page in the table. Twenty is the API's own default and one screen of reading. */
const PAGE_SIZE = 20;

/**
 * How many posts the trend is built from (API cap 100). Newest first, so recent days are complete.
 */
const TREND_LIMIT = 100;

interface Metrics {
  readonly views: number;
  readonly likes: number;
  readonly comments: number;
  readonly shares: number;
  readonly saves: number;
  readonly followers: number;
  readonly clicks: number;
}

interface PlatformTotal {
  /** The account's ViceVox network, such as `tiktok` or `linkedin`. */
  readonly platform: string;
  readonly views: number;
  readonly followers: number;
}

/**
 * The period the server actually ran. `days` builds the comparison sentence.
 */
interface ResolvedRange {
  readonly from: string | null;
  readonly to: string | null;
  readonly days: number;
}

/**
 * How far back this brand's figures go (when the workspace was created), and whether the period
 * is inside that, so "not here yet" zeros are told apart from "posted nothing".
 */
interface Coverage {
  readonly since: string | null;
  readonly complete: boolean;
}

interface Overview {
  readonly totals: Metrics;
  readonly previous: Metrics;
  readonly byPlatform: readonly PlatformTotal[];
  readonly range: ResolvedRange;
  readonly coverage: Coverage;
}

interface PostRow {
  readonly postId: string;
  /** The account's ViceVox network, as in `PlatformTotal`. */
  readonly platform: string;
  readonly format: string | null;
  readonly angle: string | null;
  readonly publishedAt: string | null;
  readonly views: number;
  readonly likes: number;
  readonly comments: number;
  readonly shares: number;
  readonly saves: number;
  readonly clicks: number;
  readonly signups: number;
}

interface Day {
  readonly date: string;
  readonly views: number;
  readonly posts: number;
}

interface Trend {
  readonly days: readonly Day[];
  /** How many posts the series was built from. */
  readonly counted: number;
  /** True when the window holds more posts than one page carries. */
  readonly truncated: boolean;
}

const METRIC_TILES: readonly { readonly key: keyof Metrics; readonly label: string }[] = [
  { key: 'views', label: 'Views' },
  { key: 'likes', label: 'Likes' },
  { key: 'comments', label: 'Comments' },
  { key: 'shares', label: 'Shares' },
  { key: 'saves', label: 'Saves' },
  { key: 'followers', label: 'New followers' },
  { key: 'clicks', label: 'Link clicks' },
];

const COLUMNS: readonly {
  readonly key: SortKey | 'post' | 'platform' | 'signups';
  readonly label: string;
  readonly numeric: boolean;
  readonly sortable: boolean;
}[] = [
  { key: 'post', label: 'Post', numeric: false, sortable: false },
  { key: 'platform', label: 'Network', numeric: false, sortable: false },
  { key: 'publishedAt', label: 'Published', numeric: false, sortable: true },
  { key: 'views', label: 'Views', numeric: true, sortable: true },
  { key: 'likes', label: 'Likes', numeric: true, sortable: true },
  { key: 'comments', label: 'Comments', numeric: true, sortable: true },
  { key: 'shares', label: 'Shares', numeric: true, sortable: true },
  { key: 'saves', label: 'Saves', numeric: true, sortable: true },
  { key: 'clicks', label: 'Clicks', numeric: true, sortable: true },
  { key: 'signups', label: 'Signups', numeric: true, sortable: false },
];

// ─────────────────────────────── reading the answers ───────────────────────────────

function metrics(source: unknown): Metrics {
  return {
    views: num(source, 'views'),
    likes: num(source, 'likes'),
    comments: num(source, 'comments'),
    shares: num(source, 'shares'),
    saves: num(source, 'saves'),
    followers: num(source, 'followers'),
    clicks: num(source, 'clicks'),
  };
}

function toOverview(data: unknown): Overview {
  const byPlatform: PlatformTotal[] = [];
  for (const item of rows(data, 'byPlatform')) {
    const platform = str(item, 'platform');
    if (platform === null) continue;
    byPlatform.push({ platform, views: num(item, 'views'), followers: num(item, 'followers') });
  }
  const range = field(data, 'range');
  const coverage = field(data, 'coverage');
  return {
    totals: metrics(field(data, 'totals')),
    previous: metrics(field(data, 'previous')),
    byPlatform,
    range: { from: str(range, 'from'), to: str(range, 'to'), days: num(range, 'days') },
    // `true` is the fallback, deliberately. A response this reader cannot understand must not
    // produce a sentence claiming the figures are short — an invented caveat is as misleading as
    // a missing one, and it would appear on every screen the day the field was renamed.
    coverage: { since: str(coverage, 'since'), complete: bool(coverage, 'complete', true) },
  };
}

function toPostRows(data: unknown): readonly PostRow[] {
  const out: PostRow[] = [];
  for (const item of rows(data)) {
    const postId = str(item, 'postId');
    if (postId === null) continue;
    out.push({
      postId,
      platform: str(item, 'platform') ?? '',
      format: str(item, 'format'),
      angle: str(item, 'angle'),
      publishedAt: str(item, 'publishedAt'),
      views: num(item, 'views'),
      likes: num(item, 'likes'),
      comments: num(item, 'comments'),
      shares: num(item, 'shares'),
      saves: num(item, 'saves'),
      clicks: num(item, 'clicks'),
      signups: num(item, 'signups'),
    });
  }
  return out;
}

/** A `Date` as `YYYY-MM-DD` in the reader's own zone, which is the zone the days are grouped in. */
function localDay(date: Date): string {
  const month = `${date.getMonth() + 1}`.padStart(2, '0');
  const day = `${date.getDate()}`.padStart(2, '0');
  return `${date.getFullYear()}-${month}-${day}`;
}

/**
 * The daily series. Days with no post stay as zeros, so gaps in the schedule show.
 */
function toTrend(data: unknown): Trend {
  const posts = toPostRows(data);
  const byDay = new Map<string, { views: number; posts: number }>();
  for (const post of posts) {
    if (post.publishedAt === null) continue;
    const key = dayKey(post.publishedAt);
    const entry = byDay.get(key) ?? { views: 0, posts: 0 };
    entry.views += post.views;
    entry.posts += 1;
    byDay.set(key, entry);
  }

  const keys = [...byDay.keys()].sort();
  const days: Day[] = [];
  if (keys.length > 0) {
    const cursor = new Date(`${keys[0]}T00:00:00`);
    const last = new Date(`${keys[keys.length - 1]}T00:00:00`);
    /*
      A guard against a malformed date spinning the loop. `MAX_TREND_DAYS` stays above the longest
      legal range; see `lib/analyticsRange.ts`.
    */
    for (let step = 0; cursor <= last && step < MAX_TREND_DAYS; step += 1) {
      const key = localDay(cursor);
      const entry = byDay.get(key);
      days.push({ date: key, views: entry?.views ?? 0, posts: entry?.posts ?? 0 });
      cursor.setDate(cursor.getDate() + 1);
    }
  }

  return { days, counted: posts.length, truncated: posts.length >= TREND_LIMIT };
}

// ─────────────────────────────── the screen ───────────────────────────────

export default function Analytics() {
  const [periodId, setPeriodId] = useState<PeriodId>('28d');
  /** A ViceVox network (`tiktok`, `linkedin`, ...), or `''` for every account. */
  const [network, setNetwork] = useState('');
  const [sort, setSort] = useState<SortKey>('views');
  const [order, setOrder] = useState<'asc' | 'desc'>('desc');
  const [page, setPage] = useState(1);

  // The two date inputs, and the range they have been asked to apply. Two states rather than one,
  // because a half-typed date is a legal date: refetching on every keystroke asks two questions
  // nobody meant for every one they did, and moves the numbers under a reader still choosing.
  const [draft, setDraft] = useState<Bounds>({ from: '', to: '' });
  const [custom, setCustom] = useState<Bounds | null>(null);
  const [rangeError, setRangeError] = useState<string | null>(null);

  // Read once. The selection lives in the URL and this screen never changes it; the switcher in
  // the header navigates, which reloads the page and re-reads it.
  const workspaceId = useMemo(() => currentWorkspaceId(), []);
  const spec = WINDOWS.find((w) => w.id === periodId) ?? WINDOWS[1];

  /*
    The two dates bounding every per-post read (trend, table, export). Custom range: the typed
    dates; named window: the last N whole days ending today in UTC, as the API reads them.
  */
  const bounds = useMemo<Bounds>(
    () => (periodId === 'custom' && custom !== null ? custom : lastDays(spec.days)),
    [periodId, custom, spec.days],
  );

  /* What the overview is asked for: a window, or the same two dates, never both. */
  const periodQuery = useMemo(
    () =>
      periodId === 'custom'
        ? { window: '', from: bounds.from, to: bounds.to }
        : { window: periodId, from: '', to: '' },
    [periodId, bounds.from, bounds.to],
  );

  const overview = useLoad<Overview>(
    (signal) =>
      apiRequest<unknown>(
        'GET',
        `${API_V1}/analytics/overview${qs({ ...periodQuery, platform: network, workspaceId })}`,
        { signal },
      ).then(toOverview),
    [periodQuery.window, periodQuery.from, periodQuery.to, network, workspaceId],
  );

  const trend = useLoad<Trend>(
    (signal) =>
      apiRequest<unknown>(
        'GET',
        `${API_V1}/analytics/posts${qs({
          sort: 'publishedAt',
          order: 'desc',
          from: bounds.from,
          to: bounds.to,
          platform: network,
          limit: TREND_LIMIT,
          workspaceId,
        })}`,
        { signal },
      ).then(toTrend),
    [bounds.from, bounds.to, network, workspaceId],
  );

  /*
    The export's query: the table's values without `page` and `limit`, so the file holds every row.
  */
  const exportQuery = useMemo(
    () =>
      qs({
        sort,
        order,
        from: bounds.from,
        to: bounds.to,
        platform: network,
        workspaceId,
      }),
    [sort, order, bounds.from, bounds.to, network, workspaceId],
  );

  const table = useLoad<readonly PostRow[]>(
    (signal) =>
      apiRequest<unknown>(
        'GET',
        `${API_V1}/analytics/posts${qs({
          sort,
          order,
          from: bounds.from,
          to: bounds.to,
          platform: network,
          page,
          limit: PAGE_SIZE,
          workspaceId,
        })}`,
        { signal },
      ).then(toPostRows),
    [bounds.from, bounds.to, network, workspaceId, sort, order, page],
  );

  /*
    Choosing `Custom range` prefills the inputs with the current period, so the numbers stay.
  */
  function onPeriod(next: PeriodId) {
    if (next === 'custom') {
      const start = custom ?? lastDays(spec.days);
      setDraft(start);
      setCustom(start);
    }
    setPeriodId(next);
    setRangeError(null);
    setPage(1);
  }

  function applyRange(event: FormEvent) {
    event.preventDefault();
    // Checked here so the answer is a sentence beside the field rather than a 400 after choosing.
    // The rules and their boundaries are `lib/analyticsRange.ts`, which a gate executes.
    const problem = rangeProblem(draft.from, draft.to, utcDay(new Date()));
    setRangeError(problem);
    if (problem !== null) return;
    setCustom({ from: draft.from, to: draft.to });
    setPage(1);
  }

  function onSort(key: SortKey) {
    if (key === sort) {
      setOrder(order === 'desc' ? 'asc' : 'desc');
    } else {
      setSort(key);
      // A new column starts on the end a person means: biggest first for a count, newest first
      // for a date. Carrying the previous direction over sorts by "fewest views" on the press
      // that was meant to ask "which did best".
      setOrder('desc');
    }
    setPage(1);
  }

  return (
    <div className="lt-screen lt-an-screen">
      <ViceVoxPrompt surface="analytics" />

      <div className="lt-toolbar" role="group" aria-label="Filters">
        {/* Native radios under one name, so the arrow keys move the choice. The pill slides to
            the checked option; `--at` is its index. */}
        <div className="lt-field lt-an-period">
          <span className="lt-an-field-label" id="lt-window-label">
            Period
          </span>
          <div
            className="lt-an-seg"
            id="lt-window"
            role="radiogroup"
            aria-labelledby="lt-window-label"
            style={
              {
                '--at': Math.max(0, PERIODS.findIndex((option) => option.id === periodId)),
                '--count': PERIODS.length,
              } as CSSProperties
            }
          >
            <span className="lt-an-seg-pill" aria-hidden="true" />
            {PERIODS.map((option) => (
              <label key={option.id} className="lt-an-seg-option">
                <input
                  type="radio"
                  name="lt-window"
                  value={option.id}
                  checked={periodId === option.id}
                  onChange={() => onPeriod(option.id)}
                />
                <span>{option.label}</span>
              </label>
            ))}
          </div>
        </div>

        <div className="lt-field">
          <label htmlFor="lt-network">Network</label>
          <select
            id="lt-network"
            className="lt-select"
            value={network}
            onChange={(event) => {
              setNetwork(event.target.value);
              setPage(1);
            }}
          >
            <option value="">All networks</option>
            {VICEVOX_NETWORKS.map((info) => (
              <option key={info.id} value={info.id}>
                {info.name}
              </option>
            ))}
          </select>
        </div>
      </div>

      {periodId === 'custom' && (
        <RangeForm
          draft={draft}
          onDraft={setDraft}
          onApply={applyRange}
          problem={rangeError}
          applied={custom}
        />
      )}

      <Headline
        state={overview}
        periodLabel={periodPhrase(periodId, spec, bounds)}
        days={trend.data?.days ?? []}
      />

      <TrendSection state={trend} periodLabel={periodPhrase(periodId, spec, bounds)} />

      <PlatformSection state={overview} />

      <PostsSection
        state={table}
        sort={sort}
        order={order}
        page={page}
        onSort={onSort}
        onPage={setPage}
        exportQuery={exportQuery}
      />

      <ShareSection
        periodId={periodId}
        bounds={bounds}
        periodLabel={periodPhrase(periodId, spec, bounds)}
        workspaceId={workspaceId}
      />
    </div>
  );
}

/**
 * The period as a phrase after "Totals for": "the last 28 days" or "1 Jan 2026 to 31 Mar 2026".
 */
function periodPhrase(periodId: PeriodId, spec: (typeof WINDOWS)[number], bounds: Bounds): string {
  if (periodId !== 'custom') return spec.label.toLowerCase().replace('last', 'the last');
  return `${dateLabel(`${bounds.from}T00:00:00`)} to ${dateLabel(`${bounds.to}T00:00:00`)}`;
}

// ─────────────────────────────── the custom range ───────────────────────────────

/**
 * Two dates and an Apply button, in a `form` so Enter applies. `max` is today in UTC; typed dates
 * can still exceed it, so the range is validated too.
 */
function RangeForm({
  draft,
  onDraft,
  onApply,
  problem,
  applied,
}: {
  readonly draft: Bounds;
  readonly onDraft: (next: Bounds) => void;
  readonly onApply: (event: FormEvent) => void;
  readonly problem: string | null;
  readonly applied: Bounds | null;
}) {
  const today = utcDay(new Date());
  const pending =
    applied !== null && (applied.from !== draft.from || applied.to !== draft.to);

  return (
    <form className="lt-panel lt-range" onSubmit={onApply} noValidate>
      {/* The hint describes the pair, so it is attached to the group and announced once. */}
      <div className="lt-toolbar" role="group" aria-label="Custom range" aria-describedby="lt-range-hint">
        <div className="lt-field">
          <label htmlFor="lt-range-from">From</label>
          <input
            id="lt-range-from"
            className="lt-input"
            type="date"
            max={today}
            value={draft.from}
            onChange={(event) => onDraft({ ...draft, from: event.target.value })}
          />
        </div>
        <div className="lt-field">
          <label htmlFor="lt-range-to">To</label>
          <input
            id="lt-range-to"
            className="lt-input"
            type="date"
            max={today}
            value={draft.to}
            onChange={(event) => onDraft({ ...draft, to: event.target.value })}
          />
        </div>
        <div className="lt-field">
          <button type="submit" className="lt-btn lt-btn-primary lt-btn-sm">
            Apply range
          </button>
        </div>
      </div>

      <p className="lt-field-hint lt-faint" id="lt-range-hint">
        Whole days, both ends included, up to {MAX_RANGE_DAYS} days
        apart, a whole year with leap years included. Dates are read in UTC, which is the calendar
        the figures are stored in.
      </p>

      {problem !== null && (
        <p className="lt-field-msg" role="alert">
          {problem}
        </p>
      )}

      {/* Announced, so an unapplied typed date is noticed. */}
      {problem === null && pending && (
        <p className="lt-field-hint lt-faint" role="status">
          These dates have not been applied yet. The figures below still cover{' '}
          {dateLabel(`${applied?.from ?? ''}T00:00:00`)} to{' '}
          {dateLabel(`${applied?.to ?? ''}T00:00:00`)}.
        </p>
      )}
    </form>
  );
}

// ─────────────────────────────── headline ───────────────────────────────

function Headline({
  state,
  periodLabel: label,
  days,
}: {
  readonly state: Loaded<Overview>;
  readonly periodLabel: string;
  /** The trend's series, drawn small in the views tile. */
  readonly days: readonly Day[];
}) {
  const data = state.data;
  /*
    The comparison sentence uses the length the server resolved (`range.days`).
  */
  const compareLabel = data === null ? '' : `previous ${data.range.days} days`;

  return (
    <section className="lt-an-headline" aria-labelledby="lt-headline">
      <div className="lt-section-head">
        <h2 id="lt-headline">Totals for {label}</h2>
      </div>

      {state.error != null && data === null ? (
        <Failed error={state.error} onRetry={state.reload} title="The totals could not load." />
      ) : data === null ? (
        <>
          <Loading label="Loading the totals" rows={0} />
          <div className="lt-stats lt-an-stats" aria-hidden="true">
            {METRIC_TILES.map((tile) => (
              <div key={tile.key} className="lt-skel lt-an-skel-tile" />
            ))}
          </div>
        </>
      ) : (
        <>
        {/* Says when the period reaches back before this brand existed, so those zeros are not misread. */}
        {!data.coverage.complete && data.coverage.since !== null && (
          <p className="lt-note lt-faint" role="note">
            Looptake has figures for this brand from{' '}
            <strong>{dateTimeLabel(data.coverage.since)}</strong>. This period starts before that,
            and the part before it is empty because nothing was being recorded, not because
            nothing was published. The comparison against the {compareLabel} is earlier still.
          </p>
        )}
        <div className={state.pending ? 'lt-stats lt-an-stats lt-refreshing' : 'lt-stats lt-an-stats'}>
          {METRIC_TILES.map((tile, index) => {
            const now = data.totals[tile.key];
            const before = data.previous[tile.key];
            const percent = changePercent(now, before);
            const delta = now - before;
            return (
              <div key={tile.key} className={index === 0 ? 'lt-stat lt-stat-hero' : 'lt-stat'}>
                <p className="lt-stat-label">{tile.label}</p>
                {index === 0 && <Spark days={days} />}
                <p className="lt-stat-value">{int(now)}</p>
                <p
                  className={`lt-stat-delta ${delta > 0 ? 'lt-delta-up' : delta < 0 ? 'lt-delta-down' : ''}`}
                >
                  {before === 0 && now === 0 ? (
                    `Nothing in the ${compareLabel} either`
                  ) : (
                    <>
                      {/* Not `.lt-num`: tabular figures space the separator oddly inside a sentence. See `.lt-stat-value`. */}
                      <span className="lt-an-delta">
                        {percent === null ? signed(delta) : `${signed(percent)}%`}
                      </span>{' '}
                      vs {compareLabel}
                    </>
                  )}
                </p>
              </div>
            );
          })}
        </div>
        </>
      )}
    </section>
  );
}

/**
 * The views tile's sparkline: the trend's daily views, eased over three days and drawn small.
 * Decorative and `aria-hidden`; the chart below and its table carry the figures.
 */
function Spark({ days }: { readonly days: readonly Day[] }) {
  if (days.length < 2) return null;
  const eased = days.map((_, index) => {
    const near = days.slice(Math.max(0, index - 1), index + 2);
    return near.reduce((sum, day) => sum + day.views, 0) / near.length;
  });
  const peak = Math.max(...eased);
  if (peak <= 0) return null;
  const step = 100 / (eased.length - 1);
  const line = `M ${eased.map((value, index) => `${(index * step).toFixed(2)},${(38 - (value / peak) * 34).toFixed(2)}`).join(' L ')}`;
  return (
    <svg className="lt-an-spark" viewBox="0 0 100 40" preserveAspectRatio="none" aria-hidden="true" focusable="false">
      <path className="lt-an-spark-area" d={`${line} L 100,40 L 0,40 Z`} />
      <path className="lt-an-spark-line" d={line} />
    </svg>
  );
}

// ─────────────────────────────── trend ───────────────────────────────

function TrendSection({
  state,
  periodLabel: windowLabel,
}: {
  readonly state: Loaded<Trend>;
  readonly periodLabel: string;
}) {
  const data = state.data;
  const days = data?.days ?? [];

  return (
    <section aria-labelledby="lt-trend">
      <div className="lt-section-head">
        <h2 id="lt-trend">Views by publishing day</h2>
      </div>

      {state.error != null && data === null ? (
        <Failed error={state.error} onRetry={state.reload} title="The trend could not load." />
      ) : data === null ? (
        <>
          <Loading label="Loading the trend" rows={0} />
          <div className="lt-panel lt-an-skel-chart" aria-hidden="true">
            {SKELETON_BARS.map((height, index) => (
              <span key={index} className="lt-skel" style={{ height: `${height}%` }} />
            ))}
          </div>
        </>
      ) : days.length === 0 ? (
        <Empty title="Nothing published in this period" media={EMPTY_MEDIA.analytics}>
          Once a post goes out, its views appear here on the day it was published. Widen the
          period, or pick a custom range, if you were posting earlier.
        </Empty>
      ) : (
        <div className={state.pending ? 'lt-panel lt-an-chart-panel lt-refreshing' : 'lt-panel lt-an-chart-panel'}>
          <TrendChart days={days} />

          <p className="lt-chart-caption lt-faint">
            Every post&apos;s views are counted on the day it was published, so a day&apos;s
            column keeps growing after that day ends. Built from{' '}
            {int(data.counted)} posts in {windowLabel}
            {data.truncated
              ? `, which is as many as one request returns. The window may hold more, published before ${dateLabel(`${days[0].date}T00:00:00`)}.`
              : '.'}
          </p>

          {/* The table twin. Every value the chart draws is readable here as text, so nothing on
              this screen is gated behind a hover or behind seeing a shape. */}
          <details className="lt-chart-table">
            <summary>Table view</summary>
            <div className="lt-table-wrap" tabIndex={0} role="region" aria-label="Views by day">
              <table className="lt-table">
                <thead>
                  <tr>
                    <th scope="col">Day</th>
                    <th scope="col" className="lt-num">
                      Posts
                    </th>
                    <th scope="col" className="lt-num">
                      Views
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {days.map((day) => (
                    <tr key={day.date}>
                      <td>{dateLabel(`${day.date}T00:00:00`)}</td>
                      <td className="lt-num">{int(day.posts)}</td>
                      <td className="lt-num">{int(day.views)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </details>
        </div>
      )}
    </section>
  );
}

/** Column heights for the trend skeleton, as percentages: the shape of a chart, not of data. */
const SKELETON_BARS = [28, 54, 36, 72, 46, 30, 64, 88, 52, 40, 70, 34, 58, 44, 80, 38, 60, 26];

/** The next round number at or above a value, for an axis that reads 0 / 2,000 / 4,000. */
function niceMax(value: number): number {
  if (value <= 0) return 10;
  const magnitude = 10 ** Math.floor(Math.log10(value));
  const scaled = value / magnitude;
  const step = scaled <= 1 ? 1 : scaled <= 2 ? 2 : scaled <= 5 ? 5 : 10;
  return step * magnitude;
}

/**
 * A column with a rounded cap and a square foot, drawn as a path so it sits on its baseline.
 */
function columnPath(x: number, top: number, width: number, base: number): string {
  const height = base - top;
  const radius = Math.min(4, width / 2, height);
  if (height <= 0) return '';
  return [
    `M ${x} ${base}`,
    `L ${x} ${top + radius}`,
    `Q ${x} ${top} ${x + radius} ${top}`,
    `L ${x + width - radius} ${top}`,
    `Q ${x + width} ${top} ${x + width} ${top + radius}`,
    `L ${x + width} ${base}`,
    'Z',
  ].join(' ');
}

function TrendChart({ days }: { readonly days: readonly Day[] }) {
  // The chart is drawn at its own measured width so one SVG user unit is one CSS pixel. A fixed
  // viewBox scaled to fit would shrink the axis text along with the plot, and on a phone that
  // lands the labels somewhere between four and five pixels tall.
  const [node, setNode] = useState<HTMLDivElement | null>(null);
  const [width, setWidth] = useState(0);
  const fillId = `lt-chart-fill-${useId().replace(/:/g, '')}`;

  useEffect(() => {
    if (node === null) return;
    setWidth(Math.round(node.getBoundingClientRect().width));
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) setWidth(Math.round(entry.contentRect.width));
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, [node]);

  const height = 240;
  const pad = { top: 24, right: 20, bottom: 30, left: 52 };
  const plotWidth = Math.max(1, width - pad.left - pad.right);
  const plotHeight = height - pad.top - pad.bottom;

  const peak = days.reduce((most, day) => Math.max(most, day.views), 0);
  const top = niceMax(peak);
  const band = plotWidth / Math.max(1, days.length);
  const barWidth = Math.max(2, Math.min(24, band - 2));
  const yOf = (value: number) => pad.top + plotHeight - (value / top) * plotHeight;

  const peakIndex = days.reduce((best, day, index) => (day.views > days[best].views ? index : best), 0);

  // One label every 72 pixels at most, always including the first day and the last.
  const labelStep = Math.max(1, Math.ceil(days.length / Math.max(1, Math.floor(plotWidth / 72))));

  const total = days.reduce((sum, day) => sum + day.views, 0);

  return (
    <div className="lt-chart" ref={setNode}>
      {width > 0 && (
        <svg
          width={width}
          height={height}
          viewBox={`0 0 ${width} ${height}`}
          role="img"
          aria-label={`Views by publishing day. ${int(total)} views across ${days.length} days, peaking at ${int(days[peakIndex].views)} on ${dateLabel(`${days[peakIndex].date}T00:00:00`)}. The same numbers are in the table below.`}
        >
          {/* The column fill. Stop colours come from CSS, since `var()` does not resolve in an
              attribute. */}
          <defs>
            <linearGradient id={fillId} x1="0" y1="0" x2="0" y2="1">
              <stop className="lt-chart-stop-top" offset="0" />
              <stop className="lt-chart-stop-base" offset="1" />
            </linearGradient>
          </defs>

          {/* Three gridlines, solid hairlines, one step off the surface. Nothing is read from
              them that the labels do not also say. */}
          {[0, 0.5, 1].map((fraction) => {
            const value = top * fraction;
            const y = yOf(value);
            return (
              <g key={fraction}>
                <line
                  className="lt-chart-grid"
                  x1={pad.left}
                  x2={width - pad.right}
                  y1={y}
                  y2={y}
                />
                <text className="lt-chart-tick lt-num" x={pad.left - 8} y={y + 4} textAnchor="end">
                  {compact(value)}
                </text>
              </g>
            );
          })}

          {days.map((day, index) => {
            const x = pad.left + index * band + (band - barWidth) / 2;
            const barTop = yOf(day.views);
            const path = columnPath(x, barTop, barWidth, pad.top + plotHeight);
            return (
              <g key={day.date}>
                {path && (
                  <path
                    className="lt-chart-bar"
                    d={path}
                    fill={`url(#${fillId})`}
                    style={{ '--i': index } as CSSProperties}
                  />
                )}
                <title>
                  {`${dateLabel(`${day.date}T00:00:00`)}: ${int(day.views)} views from ${int(day.posts)} ${day.posts === 1 ? 'post' : 'posts'}`}
                </title>
              </g>
            );
          })}

          {/* One direct label, on the tallest column. A number on every column is noise; the peak
              is the one a reader looks for. */}
          {peak > 0 && (
            <text
              className="lt-chart-peak"
              x={pad.left + peakIndex * band + band / 2}
              y={yOf(days[peakIndex].views) - 8}
              textAnchor="middle"
            >
              {int(days[peakIndex].views)}
            </text>
          )}

          {days.map((day, index) =>
            index % labelStep === 0 || index === days.length - 1 ? (
              <text
                key={`label-${day.date}`}
                className="lt-chart-tick"
                x={pad.left + index * band + band / 2}
                y={height - 10}
                textAnchor="middle"
              >
                {dayMonthLabel(`${day.date}T00:00:00`)}
              </text>
            ) : null,
          )}

          <line
            className="lt-chart-axis"
            x1={pad.left}
            x2={width - pad.right}
            y1={pad.top + plotHeight}
            y2={pad.top + plotHeight}
          />
        </svg>
      )}
    </div>
  );
}

// ─────────────────────────────── platforms ───────────────────────────────

function PlatformSection({ state }: { readonly state: Loaded<Overview> }) {
  const parts = state.data?.byPlatform ?? [];
  const most = parts.reduce((best, part) => Math.max(best, part.views), 0);

  return (
    <section aria-labelledby="lt-platforms">
      <div className="lt-section-head">
        <h2 id="lt-platforms">By network</h2>
      </div>

      {state.error != null && state.data === null ? (
        <Failed error={state.error} onRetry={state.reload} title="The split could not load." />
      ) : state.data === null ? (
        <Loading label="Loading the network split" rows={3} height="2.5rem" />
      ) : parts.length === 0 ? (
        <div className="lt-an-quiet">
          <Empty title="No network has reported yet">
            Figures appear here once a post has published and ViceVox has read its counts.
            Connect an account on the <a href="/app/accounts">Accounts</a> screen to start.
          </Empty>
        </div>
      ) : (
        <div className={state.pending ? 'lt-panel lt-refreshing' : 'lt-panel'}>
          <ul className="lt-plat-rows">
            {parts.map((part) => {
              const share = most > 0 ? Math.max(1, Math.round((part.views / most) * 100)) : 0;
              return (
                <li key={part.platform} className="lt-plat-row">
                  <span className="lt-plat-name">
                    <PlatformIcon platform={part.platform} />
                    {socialPlatformName(part.platform)}
                  </span>
                  {/* The bar is the magnitude and the number beside it is the value. The bar is
                      never the only place a figure exists. */}
                  <span className="lt-meter-track lt-plat-bar" aria-hidden="true">
                    <span
                      className="lt-meter-fill"
                      style={{ '--lt-meter-value': share / 100 } as CSSProperties}
                    />
                  </span>
                  <span className="lt-plat-value">{int(part.views)}</span>
                  <span className="lt-plat-sub lt-faint">
                    {int(part.followers)} new followers
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </section>
  );
}

// ─────────────────────────────── posts table ───────────────────────────────

function PostsSection({
  state,
  sort,
  order,
  page,
  onSort,
  onPage,
  exportQuery,
}: {
  readonly state: Loaded<readonly PostRow[]>;
  readonly sort: SortKey;
  readonly order: 'asc' | 'desc';
  readonly page: number;
  readonly onSort: (key: SortKey) => void;
  readonly onPage: (page: number) => void;
  readonly exportQuery: string;
}) {
  const list = state.data ?? [];
  // The client returns the envelope's `data` and not its `pagination`, so "is there another
  // page" is answered by whether this one came back full. It is the honest reading of what the
  // island actually knows, and it never promises a page that turns out to be empty.
  const maybeMore = list.length === PAGE_SIZE;

  return (
    <section aria-labelledby="lt-posts">
      <div className="lt-section-head">
        <h2 id="lt-posts">Posts</h2>
        <p className="lt-label lt-faint">
          Sorted by {COLUMNS.find((column) => column.key === sort)?.label.toLowerCase()},{' '}
          {order === 'desc' ? 'highest first' : 'lowest first'}
        </p>
        <ExportButton query={exportQuery} />
      </div>

      {state.error != null && state.data === null ? (
        <Failed error={state.error} onRetry={state.reload} title="The posts could not load." />
      ) : state.data === null ? (
        <Loading label="Loading posts" rows={6} height="3.25rem" />
      ) : list.length === 0 ? (
        <div className="lt-an-quiet">
          <Empty title="No posts in this period">
            Nothing published between these dates. Widen the period, or schedule a post and this
            table fills in as ViceVox reads the counts.
          </Empty>
        </div>
      ) : (
        <div className={state.pending ? 'lt-refreshing' : undefined}>
          <div className="lt-table-wrap" tabIndex={0} role="region" aria-label="Posts by performance">
            <table className="lt-table">
              <thead>
                <tr>
                  {COLUMNS.map((column) => {
                    const active = column.sortable && column.key === sort;
                    return (
                      <th
                        key={column.key}
                        scope="col"
                        className={column.numeric ? 'lt-num' : undefined}
                        aria-sort={
                          active ? (order === 'desc' ? 'descending' : 'ascending') : undefined
                        }
                      >
                        {column.sortable ? (
                          <button
                            type="button"
                            className="lt-sort"
                            onClick={() => onSort(column.key as SortKey)}
                          >
                            {column.label}
                            <span className="lt-sort-mark" aria-hidden="true">
                              {active ? (order === 'desc' ? '↓' : '↑') : '·'}
                            </span>
                            <span className="lt-sr-only">
                              {active
                                ? `, sorted ${order === 'desc' ? 'descending' : 'ascending'}. Activate to reverse.`
                                : ', activate to sort by this column'}
                            </span>
                          </button>
                        ) : (
                          column.label
                        )}
                      </th>
                    );
                  })}
                </tr>
              </thead>
              <tbody>
                {list.map((post) => (
                  <tr key={`${post.postId}-${post.platform}`}>
                    <td>
                      <span className="lt-cell-strong lt-mono">{post.postId}</span>
                      <span className="lt-cell-sub">
                        {post.angle ?? (post.format ? humanise(post.format) : 'No angle recorded')}
                      </span>
                    </td>
                    <td>
                      <span className="lt-plat-cell">
                        <PlatformIcon platform={post.platform} />
                        {socialPlatformName(post.platform)}
                      </span>
                    </td>
                    <td>{post.publishedAt ? dateLabel(post.publishedAt) : 'Not published'}</td>
                    <td className="lt-num">{int(post.views)}</td>
                    <td className="lt-num">{int(post.likes)}</td>
                    <td className="lt-num">{int(post.comments)}</td>
                    <td className="lt-num">{int(post.shares)}</td>
                    <td className="lt-num">{int(post.saves)}</td>
                    <td className="lt-num">{int(post.clicks)}</td>
                    <td className="lt-num">{int(post.signups)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>

          <nav className="lt-pager" aria-label="Post performance pages">
            {/* `aria-disabled`, not `disabled`: pressing Next onto the last page is what disables
                Next, and a disabled button drops the focus that was on it. */}
            <div className="lt-cluster">
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                onClick={() => {
                  if (page > 1) onPage(page - 1);
                }}
                aria-disabled={page <= 1}
              >
                Previous
              </button>
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                onClick={() => {
                  if (maybeMore) onPage(page + 1);
                }}
                aria-disabled={!maybeMore}
              >
                Next
              </button>
            </div>
            <p className="lt-pager-count" aria-live="polite">
              Page {page}, {list.length} {list.length === 1 ? 'row' : 'rows'}
            </p>
          </nav>
        </div>
      )}
    </section>
  );
}

// ─────────────────────────────── the file ───────────────────────────────

/**
 * The rows on screen, as a file, via `apiFile` (the export is not wrapped in the envelope).
 */
function ExportButton({ query }: { readonly query: string }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [said, setSaid] = useState('');

  async function run() {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const file = await apiFile(`${API_V1}/analytics/export${query}`, 'looptake-analytics.csv');
      saveBlob(file.blob, file.filename);
      setSaid(`${file.filename} is downloading.`);
    } catch (cause) {
      setError(exportMessage(cause));
      setSaid('');
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="lt-export">
      <button
        type="button"
        className="lt-btn lt-btn-quiet lt-btn-sm"
        aria-busy={busy}
        aria-disabled={busy}
        onClick={() => void run()}
      >
        {busy ? 'Preparing' : 'Download CSV'}
      </button>
      <p className="lt-sr-only" role="status">
        {said}
      </p>
      {error !== null && (
        <p className="lt-field-msg" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

/**
 * What a refused export says. `invalid_input` can only be the range cap here, so it gets its own
 * sentence; the cap itself is not restated.
 */
function exportMessage(cause: unknown): string {
  if (cause instanceof ApiError && cause.type === 'invalid_input') {
    return 'That range holds more rows than one file can carry. Pick a shorter window, or one network, and try again.';
  }
  return apiErrorMessage(cause);
}

// ─────────────────────────────── the shared link ───────────────────────────────

/**
 * Minting a link that shows these numbers to somebody with no account. Same layout as the
 * review-link panel in `Approvals.tsx`.
 */
function ShareSection({
  periodId,
  bounds,
  periodLabel: windowLabel,
  workspaceId,
}: {
  readonly periodId: PeriodId;
  readonly bounds: Bounds;
  readonly periodLabel: string;
  readonly workspaceId: string | null;
}) {
  const [label, setLabel] = useState('');
  const [days, setDays] = useState(String(DEFAULT_REPORT_DAYS));
  const [busy, setBusy] = useState(false);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const [mintError, setMintError] = useState<unknown>(null);
  const [minted, setMinted] = useState<readonly MintedReport[]>([]);
  const [fresh, setFresh] = useState<MintedReport | null>(null);
  const [copied, setCopied] = useState(false);
  const [revoking, setRevoking] = useState<string | null>(null);
  const [revoked, setRevoked] = useState<readonly string[]>([]);
  const [revokeError, setRevokeError] = useState<unknown>(null);
  const [said, setSaid] = useState('');
  const heading = useRef<HTMLHeadingElement>(null);
  const freshPanel = useRef<HTMLDivElement>(null);

  async function mint(event: FormEvent) {
    event.preventDefault();
    setFieldError(null);
    setMintError(null);

    if (label.trim().length === 0) {
      setFieldError(
        'Say who this link is for. It is the only record of who received the numbers, because whoever opens it has no account to be recognised by.',
      );
      return;
    }

    const lifetime = Number.parseInt(days, 10);
    if (!Number.isFinite(lifetime) || lifetime < MIN_REPORT_DAYS || lifetime > MAX_REPORT_DAYS) {
      setFieldError(`An expiry has to be between ${MIN_REPORT_DAYS} and ${MAX_REPORT_DAYS} days.`);
      return;
    }

    setBusy(true);
    try {
      /*
        The period on screen, as a window or a range, never both: the handler refuses both together.
      */
      const body: Record<string, unknown> = {
        recipientLabel: label.trim(),
        expiresInDays: lifetime,
      };
      if (periodId === 'custom') {
        body.from = bounds.from;
        body.to = bounds.to;
      } else {
        body.window = periodId;
      }
      if (workspaceId !== null) body.workspaceId = workspaceId;

      const data = await apiRequest<unknown>('POST', `${API_V1}/analytics/reports`, { body });
      const report = readMintedReport(data);
      if (report === null) {
        setFieldError(
          'The link was created and Looptake did not describe it, so there is no URL to send and no id to revoke. Reload before making another.',
        );
      } else {
        setMinted((current) => [report, ...current]);
        setFresh(report);
        setLabel('');
        setCopied(false);
        setSaid(`A report link for ${report.recipientLabel} is ready. The URL is shown once.`);
        queueMicrotask(() => freshPanel.current?.focus());
      }
    } catch (cause) {
      setMintError(cause);
    } finally {
      setBusy(false);
    }
  }

  async function copy() {
    if (fresh?.url == null) return;
    try {
      await navigator.clipboard.writeText(fresh.url);
      setCopied(true);
      setSaid('The report link is on your clipboard.');
    } catch {
      const node = freshPanel.current?.querySelector('code');
      if (node && typeof window.getSelection === 'function') {
        const range = document.createRange();
        range.selectNodeContents(node);
        const selection = window.getSelection();
        selection?.removeAllRanges();
        selection?.addRange(range);
      }
      setSaid('Copying was blocked. The link is selected: press Ctrl or Cmd and C.');
    }
  }

  async function revoke(report: MintedReport) {
    setRevoking(report.id);
    setRevokeError(null);
    try {
      await apiRequest('DELETE', `${API_V1}/analytics/reports/${encodeURIComponent(report.id)}`);
      setRevoked((current) => [...current, report.id]);
      setSaid(`The link for ${report.recipientLabel} is dead. Opening it now shows nothing.`);
      if (fresh?.id === report.id) setFresh(null);
      queueMicrotask(() => heading.current?.focus());
    } catch (cause) {
      /*
        Announced as well as drawn: a failed revoke leaves a working link out.
      */
      setRevokeError(cause);
      setSaid(
        `The link for ${report.recipientLabel} was not revoked and it still works. Try again, and if it keeps failing treat that link as live until its expiry.`,
      );
    } finally {
      setRevoking(null);
    }
  }

  return (
    <section aria-labelledby="lt-share">
      <div className="lt-section-head">
        <h2 id="lt-share" ref={heading} tabIndex={-1}>
          Share these numbers
        </h2>
        <p className="lt-label lt-faint">
          A signed link that shows one brand&apos;s published figures for one fixed period to
          somebody with no Looptake account: no calendar, no drafts, no accounts, no team name, and
          no way for them to widen the range.
        </p>
      </div>

      <p className="lt-sr-only" role="status">
        {said}
      </p>

      {/*
        The only time this URL exists in the browser; it cannot be read back. A panel, not a
        dialog, so Escape cannot destroy the only copy.
      */}
      {fresh !== null && fresh.url !== null && (
        <div className="lt-secret" ref={freshPanel} tabIndex={-1} role="alert">
          <h3>Copy this link now</h3>
          <p>
            This is the only time Looptake can show it. The token is derived from a sealed secret that
            cannot be read back, so a link that is not saved here has to be revoked and made again.
          </p>

          <div className="lt-copyfield">
            <code className="lt-mono">{fresh.url}</code>
            <button type="button" className="lt-btn lt-btn-primary" onClick={() => void copy()}>
              {copied ? 'Copied' : 'Copy link'}
            </button>
          </div>

          <p className="lt-label lt-faint">
            It covers {periodSentence(fresh)}, frozen at the moment you made it, and it stops
            working {fresh.expiresAt ? dateTimeLabel(fresh.expiresAt) : 'at its expiry'}.
          </p>

          <button
            type="button"
            className="lt-btn lt-btn-quiet"
            onClick={() => {
              setFresh(null);
              queueMicrotask(() => heading.current?.focus());
            }}
          >
            Done, I have sent it
          </button>
        </div>
      )}

      <form className="lt-panel lt-an-share" onSubmit={(event) => void mint(event)} noValidate>
        <div className="lt-field lt-an-share-who">
          <label htmlFor="lt-share-label">Who is it for</label>
          <input
            id="lt-share-label"
            className="lt-input"
            value={label}
            maxLength={MAX_REPORT_LABEL}
            placeholder="Dana at Acme"
            onChange={(event) => setLabel(event.target.value)}
            aria-describedby="lt-share-label-hint"
          />
          <p className="lt-field-hint lt-faint" id="lt-share-label-hint">
            Required. Whoever opens the link has no account, so this label is the only record of who
            was sent it.
          </p>
        </div>

        <div className="lt-field lt-an-share-days">
          <label htmlFor="lt-share-days">Stops working after</label>
          <input
            id="lt-share-days"
            className="lt-input lt-num"
            type="number"
            inputMode="numeric"
            min={MIN_REPORT_DAYS}
            max={MAX_REPORT_DAYS}
            value={days}
            onChange={(event) => setDays(event.target.value)}
            aria-describedby="lt-share-days-hint"
          />
          <p className="lt-field-hint lt-faint" id="lt-share-days-hint">
            {MIN_REPORT_DAYS} to {MAX_REPORT_DAYS} days. Anyone holding the URL can read
            the figures, so it expires rather than living for ever.
          </p>
        </div>

        <p className="lt-field-hint lt-faint lt-an-share-scope">
          The link will cover {windowLabel}, which is the period this screen is showing, across
          every network. The network filter above changes this screen and the CSV; it does not
          change what a link shows.
        </p>

        {fieldError !== null && (
          <p className="lt-field-msg" role="alert">
            {fieldError}
          </p>
        )}

        {mintError != null && <Failed error={mintError} title="The link was not created." />}

        <div className="lt-cluster lt-an-share-actions">
          <button
            type="submit"
            className="lt-btn lt-btn-primary"
            aria-busy={busy}
            aria-disabled={busy}
          >
            {busy ? 'Making the link' : 'Make a report link'}
          </button>
        </div>
      </form>

      <div className="lt-note">
        <p>
          <strong>Looptake cannot list the report links that already exist.</strong> The API makes one
          and revokes one by id, and there is no endpoint that reads them back, so what follows is
          only what this browser made in this sitting. Reloading loses the list, and a link a
          colleague made never appears in it.
        </p>
        <p>
          A stored copy is not offered instead, because a list kept in the browser would go on
          claiming a link is live after somebody else revoked it or after it expired, and revoking
          from a list that disagrees with the server is worse than having none.
        </p>
      </div>

      {revokeError != null && (
        <Failed error={revokeError} title="That link was not revoked, so it still works." />
      )}

      {minted.length > 0 && (
        <ul className="lt-rows">
          {minted.map((report) => {
            const dead = revoked.includes(report.id);
            return (
              <li key={report.id} className={dead ? 'lt-row lt-row-alert' : 'lt-row'}>
                <div className="lt-row-main">
                  <p className="lt-row-title">
                    {report.recipientLabel}
                    {dead && <span className="lt-badge lt-badge-bad">Revoked</span>}
                  </p>
                  <p className="lt-row-meta">
                    <span>{periodSentence(report)}</span>
                    <span>
                      Stops working{' '}
                      {report.expiresAt ? dateTimeLabel(report.expiresAt) : 'at its expiry'}
                    </span>
                    <span className="lt-mono">{report.id}</span>
                  </p>
                </div>
                <div className="lt-row-actions">
                  {dead ? (
                    <p className="lt-label lt-faint">
                      Opening it now shows the same blank page as an unknown link.
                    </p>
                  ) : (
                    <button
                      type="button"
                      className="lt-btn lt-btn-quiet lt-btn-sm"
                      aria-busy={revoking === report.id}
                      aria-disabled={revoking === report.id}
                      onClick={() => {
                        if (revoking !== null) return;
                        void revoke(report);
                      }}
                    >
                      {revoking === report.id ? 'Revoking' : 'Revoke'}
                      <span className="lt-sr-only"> the link for {report.recipientLabel}</span>
                    </button>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

/**
 * The period a link covers, in words, read from the mint response: the server fixes the dates
 * once and never re-evaluates them.
 */
function periodSentence(report: MintedReport): string {
  if (report.periodStart === null || report.periodEnd === null) {
    // `periodLabel` tells a window label (`28d`) from a range (`2026-04-01..2026-06-30`).
    return report.window.length > 0 ? periodLabel(report.window) : 'one fixed period';
  }
  return `${dateLabel(report.periodStart)} to ${dateLabel(report.periodEnd)}`;
}
