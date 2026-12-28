/**
 * The Lab's history in the tool guide: every run of the workspace, newest first, filtered on the
 * server and paged by cursor. "Load more" and scrolling to the end both read the next page. The
 * filters live in the address bar (see `lib/labHistory.ts`), so a filtered history reloads and can
 * be shared.
 *
 * Each card shows one take, the liked one first, with a heart, "Use in" and a download that
 * records itself.
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import type { CSSProperties } from 'react';
import { CATALOG } from '../../data/catalog.gen';
import type { ToolId } from '../../data/appTools';
import { toolForMode } from '../../data/appTools';
import { takes } from '../../lib/director';
import type { LabItem, LabOutput, LabRun } from '../../lib/lab';
import { listHistory } from '../../lib/lab';
import type { HistoryQuery } from '../../lib/labHistory';
import {
  ALL_RUNS,
  HISTORY_DATES,
  HISTORY_PAGE,
  HISTORY_TOOLS,
  activeFilters,
  kindsOf,
  readHistory,
  runsQueryString,
  toolOf,
  writeHistory,
} from '../../lib/labHistory';
import type { LabSource } from '../../lib/labSource';
import { OPEN_RUN_EVENT, sourceLinks } from '../../lib/labSource';
import { formatCost } from '../../lib/cost';
import { currentWorkspaceId } from '../../lib/workspace';
import Icon from './Icon';
import { displayable, pastelOfKind, reducedMotion } from './media';
import { Empty } from './ScreenState';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import { DownloadTake, LikeTake } from './lab/TakeMarks';
import { ShareButton } from './share/SharePanel';
import UseIn from './lab/UseIn';
import './LabHistory.css';

const MODEL_NAMES = new Map(CATALOG.models.map((model) => [model.id, model.name]));

/** Words typed into search reach the API after this pause. */
const SEARCH_PAUSE_MS = 350;

const KIND_LABELS: Record<string, string> = {
  image: 'Image',
  video: 'Video',
  edit: 'Restyle',
  upscale: 'Upscale',
  avatar: 'Talking photo',
  speech: 'Speech',
  voice: 'Voice change',
  music: 'Music',
  dub: 'Language swap',
  lipsync: 'Lipsync',
  caption: 'Caption',
  remix: 'Remix',
  faceswap: 'Face swap',
  trim: 'Trim',
  reframe: 'Reframe',
  sound: 'Sound',
  speed: 'Speed',
  grade: 'Colour look',
  join: 'Join clips',
  cutout: 'Remove background',
  relight: 'Relight',
  expand: 'Expand',
};

export interface HistoryList {
  readonly state: 'loading' | 'ready' | 'failed';
  readonly runs: readonly LabRun[];
  /** Every run that passes the filters. */
  readonly total: number | null;
  readonly next: string | null;
  readonly more: 'idle' | 'loading' | 'failed';
}

export interface LabHistoryState {
  readonly query: HistoryQuery;
  readonly open: ToolId;
  readonly list: HistoryList;
  readonly update: (change: Partial<HistoryQuery>) => void;
  readonly loadMore: () => void;
  readonly reload: () => void;
  readonly marked: (item: LabItem) => void;
}

/**
 * The history's filters, its pages and the marks made on them. `open` is the tool the Lab shows;
 * with no tool in the address the history lists that tool's runs, and follows it when it changes.
 */
export function useLabHistory(open: ToolId): LabHistoryState {
  const [query, setQuery] = useState<HistoryQuery>(ALL_RUNS);
  // The page is prerendered without a query string, so the address is read after hydration.
  const [read, setRead] = useState(false);
  const [list, setList] = useState<HistoryList>({ state: 'loading', runs: [], total: null, next: null, more: 'idle' });
  const [nonce, setNonce] = useState(0);
  const followed = useRef(open);

  const update = useCallback((change: Partial<HistoryQuery>) => {
    setQuery((previous) => {
      const next = { ...previous, ...change };
      const url = new URL(window.location.href);
      url.search = writeHistory(next, url.search);
      window.history.replaceState(window.history.state, '', url);
      return next;
    });
  }, []);

  useEffect(() => {
    setQuery(readHistory(window.location.search));
    // The guide reads `?mode=` after hydration too. That first tool is the address's, not a switch.
    followed.current = toolForMode(new URLSearchParams(window.location.search).get('mode')).id;
    setRead(true);
  }, []);

  // A new tool in the Lab is a new history, unless the address named one.
  useEffect(() => {
    if (followed.current === open) return;
    followed.current = open;
    update({ tool: null });
  }, [open, update]);

  const first = runsQueryString(query, open, { limit: HISTORY_PAGE, cursor: null }, new Date());
  const current = useRef(first);
  current.current = first;

  useEffect(() => {
    if (!read) return;
    const controller = new AbortController();
    setList((previous) => (previous.state === 'failed' ? { ...previous, state: 'loading' } : previous));
    listHistory(first, currentWorkspaceId(), controller.signal).then(
      (page) => setList({ state: 'ready', runs: page.runs, total: page.total, next: page.next, more: 'idle' }),
      (error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setList({ state: 'failed', runs: [], total: null, next: null, more: 'idle' });
      },
    );
    return () => controller.abort();
  }, [first, read, nonce]);

  const loadMore = useCallback(() => {
    const cursor = list.next;
    if (cursor === null || list.more === 'loading' || list.state !== 'ready') return;
    const asked = first;
    setList((previous) => ({ ...previous, more: 'loading' }));
    listHistory(runsQueryString(query, open, { limit: HISTORY_PAGE, cursor }, new Date()), currentWorkspaceId()).then(
      (page) => {
        // The filters changed while this page was on its way: it belongs to another list.
        if (current.current !== asked) return;
        setList((previous) => {
          const seen = new Set(previous.runs.map((run) => run.id));
          return {
            ...previous,
            runs: [...previous.runs, ...page.runs.filter((run) => !seen.has(run.id))],
            total: page.total ?? previous.total,
            next: page.next,
            more: 'idle',
          };
        });
      },
      () => {
        if (current.current === asked) setList((previous) => ({ ...previous, more: 'failed' }));
      },
    );
  }, [first, list.more, list.next, list.state, open, query]);

  const marked = useCallback((item: LabItem) => {
    setList((previous) => ({
      ...previous,
      runs: previous.runs.map((run) =>
        run.items.some((entry) => entry.id === item.id)
          ? {
              ...run,
              items: run.items.map((entry) =>
                entry.id === item.id ? { ...entry, liked: item.liked, downloadedAt: item.downloadedAt } : entry,
              ),
            }
          : run,
      ),
    }));
  }, []);

  const reload = useCallback(() => setNonce((value) => value + 1), []);

  // The Lab reports each run that starts or finishes.
  useEffect(() => {
    window.addEventListener('lt:usage', reload);
    return () => window.removeEventListener('lt:usage', reload);
  }, [reload]);

  return { query, open, list, update, loadMore, reload, marked };
}

function toolName(tool: ToolId): string {
  return HISTORY_TOOLS.find((entry) => entry.id === tool)?.label ?? 'Lab';
}

function ago(iso: string | null): string {
  const at = Date.parse(iso ?? '');
  if (!Number.isFinite(at)) return '';
  const minutes = Math.max(0, Math.round((Date.now() - at) / 60_000));
  if (minutes < 1) return 'now';
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  return `${Math.round(hours / 24)} d ago`;
}

export default function LabHistory({
  history,
  focus,
  onUse,
}: {
  readonly history: LabHistoryState;
  readonly focus: string | null;
  /** A card's "Use in" pick, for the Lab on the page. */
  readonly onUse: (source: LabSource) => void;
}) {
  const ids = useId();
  const { query, open, list, update } = history;
  const tool = toolOf(query, open);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [words, setWords] = useState(query.search);
  const end = useRef<HTMLDivElement>(null);

  // The box follows the address when it changes from elsewhere (the first read, Clear filters).
  useEffect(() => setWords(query.search), [query.search]);

  useEffect(() => {
    if (words.trim() === query.search.trim()) return;
    const timer = window.setTimeout(() => update({ search: words }), SEARCH_PAUSE_MS);
    return () => window.clearTimeout(timer);
  }, [words, query.search, update]);

  // The next page loads as the end of the list scrolls into view.
  const { loadMore } = history;
  const canLoad = list.state === 'ready' && list.next !== null && list.more === 'idle';
  useEffect(() => {
    const target = end.current;
    if (!target || !canLoad) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (entry?.isIntersecting) loadMore();
    }, { rootMargin: '320px' });
    observer.observe(target);
    return () => observer.disconnect();
  }, [canLoad, loadMore]);

  const models = useMemo(() => {
    const kinds = tool ? kindsOf(tool) : [];
    const fits = CATALOG.models.filter((model) => kinds.length === 0 || kinds.some((kind) => takes(kind, model)));
    const listed = fits.map((model) => model.id);
    if (query.model && !listed.includes(query.model)) listed.unshift(query.model);
    return listed.sort((a, b) => (MODEL_NAMES.get(a) ?? a).localeCompare(MODEL_NAMES.get(b) ?? b));
  }, [tool, query.model]);

  const active = activeFilters(query);

  return (
    <div className="lt-hist">
      <div className="lt-hist-bar">
        <label className="lt-hist-search">
          <Icon name="search" size={16} />
          <span className="lt-sr-only">Search prompts</span>
          <input
            className="lt-input"
            type="search"
            placeholder="Search prompts"
            maxLength={100}
            value={words}
            onChange={(event) => setWords(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter') update({ search: words });
            }}
          />
        </label>
        <div className="lt-hist-tools">
          <label className="lt-sr-only" htmlFor={`${ids}-tool`}>
            Tool
          </label>
          <select
            id={`${ids}-tool`}
            className="lt-select lt-hist-tool"
            value={tool ?? 'all'}
            onChange={(event) => update({ tool: event.target.value as HistoryQuery['tool'] })}
          >
            <option value="all">All tools</option>
            {HISTORY_TOOLS.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.label}
              </option>
            ))}
          </select>
          <details className="lt-nav-menu lt-hist-filter" open={filtersOpen} onToggle={(event) => setFiltersOpen(event.currentTarget.open)}>
            <summary className="lt-btn lt-btn-quiet lt-btn-sm">
              <Icon name="filter" size={14} />
              Filter
              {active > 0 && <span className="lt-seg-count lt-num">{active}</span>}
            </summary>
            <div className="lt-nav-pop lt-hist-pop">
              <label className="lt-field" htmlFor={`${ids}-model`}>
                <span className="lt-hist-pop-label">Model</span>
                <select
                  id={`${ids}-model`}
                  className="lt-select"
                  value={query.model ?? 'all'}
                  onChange={(event) => update({ model: event.target.value === 'all' ? null : event.target.value })}
                >
                  <option value="all">All models</option>
                  {models.map((id) => (
                    <option key={id} value={id}>
                      {MODEL_NAMES.get(id) ?? id}
                    </option>
                  ))}
                </select>
              </label>
              <label className="lt-field" htmlFor={`${ids}-date`}>
                <span className="lt-hist-pop-label">Date</span>
                <select
                  id={`${ids}-date`}
                  className="lt-select"
                  value={query.date}
                  onChange={(event) => update({ date: event.target.value as HistoryQuery['date'] })}
                >
                  {HISTORY_DATES.map((entry) => (
                    <option key={entry.id} value={entry.id}>
                      {entry.label}
                    </option>
                  ))}
                </select>
              </label>
              {query.date === 'custom' && (
                <div className="lt-hist-days">
                  <label className="lt-field" htmlFor={`${ids}-since`}>
                    <span className="lt-hist-pop-label">From</span>
                    <input
                      id={`${ids}-since`}
                      className="lt-input"
                      type="date"
                      value={query.since}
                      onChange={(event) => update({ since: event.target.value })}
                    />
                  </label>
                  <label className="lt-field" htmlFor={`${ids}-until`}>
                    <span className="lt-hist-pop-label">To</span>
                    <input
                      id={`${ids}-until`}
                      className="lt-input"
                      type="date"
                      value={query.until}
                      onChange={(event) => update({ until: event.target.value })}
                    />
                  </label>
                </div>
              )}
              <label className="lt-switch">
                <input type="checkbox" checked={query.hideFailed} onChange={(event) => update({ hideFailed: event.target.checked })} />
                <span className="lt-switch-track" aria-hidden="true" />
                Hide failed runs
              </label>
              <label className="lt-switch">
                <input type="checkbox" checked={query.liked} onChange={(event) => update({ liked: event.target.checked })} />
                <span className="lt-switch-track" aria-hidden="true" />
                Liked only
              </label>
              <label className="lt-switch">
                <input type="checkbox" checked={query.downloaded} onChange={(event) => update({ downloaded: event.target.checked })} />
                <span className="lt-switch-track" aria-hidden="true" />
                Downloaded only
              </label>
              {active > 0 && (
                <button
                  type="button"
                  className="lt-btn lt-btn-ghost lt-btn-sm"
                  onClick={() => update({ ...ALL_RUNS, tool: query.tool })}
                >
                  Clear filters
                </button>
              )}
            </div>
          </details>
        </div>
      </div>

      {list.state === 'loading' && list.runs.length === 0 ? (
        <div className="lt-hist-grid" aria-busy="true">
          {Array.from({ length: 4 }, (_, index) => (
            <div key={index} className="lt-skel lt-hist-skel" />
          ))}
          <span className="lt-sr-only" role="status">
            Loading past runs
          </span>
        </div>
      ) : list.state === 'failed' ? (
        <p className="lt-alert">
          Past runs could not load.{' '}
          <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={history.reload}>
            Try again
          </button>
        </p>
      ) : list.runs.length === 0 ? (
        active === 0 && query.tool === null ? (
          <Empty title={tool ? `No ${toolName(tool)} runs yet` : 'No runs yet'} media={EMPTY_MEDIA.runs}>
            Your first run lands here with its takes and its price.
          </Empty>
        ) : (
          <p className="lt-hist-none">No run matches these filters.</p>
        )
      ) : (
        <>
          <ul className="lt-hist-grid">
            {list.runs.map((run, index) => (
              <RunCard key={run.id} run={run} index={index} focused={run.id === focus} onMarked={history.marked} onUse={onUse} />
            ))}
          </ul>
          <div ref={end} className="lt-hist-more">
            {list.more === 'failed' && <p className="lt-hist-count">The next runs could not load.</p>}
            {list.next !== null && (
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-busy={list.more === 'loading'}
                onClick={loadMore}
              >
                {list.more === 'failed' ? 'Try again' : 'Load more'}
              </button>
            )}
            {list.total !== null && (
              <p className="lt-hist-count lt-num">
                {list.runs.length} of {list.total} {list.total === 1 ? 'run' : 'runs'}
              </p>
            )}
          </div>
        </>
      )}
    </div>
  );
}

/** The take a card shows: a liked one first, else the first that the page can show. */
function takeOf(run: LabRun): { item: LabItem; output: LabOutput } | null {
  const shown = (item: LabItem) => item.outputs.find((entry) => displayable(entry.url));
  for (const item of [...run.items.filter((entry) => entry.liked), ...run.items]) {
    const output = shown(item);
    if (output) return { item, output };
  }
  return null;
}

function RunCard({
  run,
  index,
  focused,
  onMarked,
  onUse,
}: {
  readonly run: LabRun;
  readonly index: number;
  readonly focused: boolean;
  readonly onMarked: (item: LabItem) => void;
  readonly onUse: (source: LabSource) => void;
}) {
  const ref = useRef<HTMLLIElement>(null);
  const take = takeOf(run);
  const names = [...new Set(run.items.map((item) => MODEL_NAMES.get(item.model) ?? item.model))];
  const cost = run.items.reduce((sum, item) => sum + (item.lane === 'relaxed' ? 0 : (item.providerUsd ?? 0)), 0);
  const live = run.status === 'running' || run.status === 'queued';
  const finished = take !== null && take.item.status === 'succeeded';

  useEffect(() => {
    if (focused) ref.current?.scrollIntoView({ block: 'center', behavior: reducedMotion() ? 'auto' : 'smooth' });
  }, [focused]);

  return (
    <li
      ref={ref}
      className="lt-hist-card"
      data-status={run.status}
      data-focus={focused}
      data-pastel={pastelOfKind(run.kind)}
      style={{ '--i': Math.min(index % HISTORY_PAGE, 10) } as CSSProperties}
    >
      <div className="lt-hist-media">
        {take ? (
          take.output.kind === 'video' ? (
            <HoverClip src={take.output.url} />
          ) : take.output.kind === 'audio' ? (
            <span className="lt-hist-blank">
              <Icon name="audio" size={20} />
            </span>
          ) : (
            <img src={take.output.url} alt="" loading="lazy" />
          )
        ) : (
          <span className="lt-hist-blank">
            <Icon name={live ? 'sparkles' : 'clock'} size={20} />
          </span>
        )}
        <span className="lt-hist-kind">{KIND_LABELS[run.kind ?? ''] ?? 'Run'}</span>
        {live && <span className="lt-run-bar lt-hist-run" />}
      </div>
      <div className="lt-hist-body">
        <p className="lt-hist-prompt">
          <button type="button" onClick={() => document.dispatchEvent(new CustomEvent(OPEN_RUN_EVENT, { detail: run }))}>
            {run.prompt?.replace(/\s+/g, ' ').trim() || 'Untitled run'}
          </button>
        </p>
        <p className="lt-hist-meta">
          <span>
            {names.slice(0, 2).join(', ')}
            {names.length > 2 ? ` +${names.length - 2}` : ''}
          </span>
          <span>
            {live ? (run.status === 'queued' ? 'Queued' : 'Running') : run.status === 'failed' ? 'Failed' : cost > 0 ? formatCost(cost) : ''}
            {' · '}
            {ago(run.createdAt)}
          </span>
        </p>
        {finished && take && (
          <div className="lt-hist-actions">
            <LikeTake item={take.item} onMarked={onMarked} className="lt-icon-btn lt-take-like" />
            <UseIn iconOnly links={sourceLinks(take.output.kind, take.output.url, take.output.seconds)} onUse={onUse} />
            <DownloadTake iconOnly item={take.item} href={take.output.url} onMarked={onMarked} />
            <ShareButton iconOnly target={{ kind: 'take', id: take.item.id }} prompts />
          </div>
        )}
      </div>
    </li>
  );
}

/** A take's video: the first frame at rest, playing while the pointer is on it. */
function HoverClip({ src }: { readonly src: string }) {
  const ref = useRef<HTMLVideoElement>(null);
  return (
    <video
      ref={ref}
      src={src.includes('#') ? src : `${src}#t=0.1`}
      muted
      loop
      playsInline
      preload="metadata"
      aria-hidden="true"
      onPointerEnter={() => {
        if (!reducedMotion()) void ref.current?.play().catch(() => {});
      }}
      onPointerLeave={() => ref.current?.pause()}
    />
  );
}
