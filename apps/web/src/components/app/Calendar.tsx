/**
 * The schedule, as a month: one `GET /calendar` request per month or filter change, no polling.
 *
 * A month grid on wide screens and an agenda list below 62rem; both are rendered and CSS picks
 * (the hidden one is `display: none`). Status is always a word. `GET /calendar` has no approval
 * field, so a second `GET /posts` scan merges approval state in by id; the grid does not wait for
 * it, and a failed scan is stated rather than drawn as "decided".
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { API_V1, apiErrorMessage, apiRequest, field, needsAccount } from '../../lib/api';
import Composer from './Composer';
import ViceVoxPrompt from './ViceVoxPrompt';
import { NetworkMark } from './PlatformIcon';
import {
  WEEKDAYS,
  badgeClass,
  browserTimeZone,
  formatClock,
  isValidTimeZone,
  monthLabel,
  monthMatrix,
  monthRange,
  parsePost,
  postNetworks,
  POST_STATUS_FILTERS,
  postStatusWord,
  sameTimeOnDay,
  scanPosts,
  withApproval,
  shiftMonth,
  todayInZone,
} from '../../lib/posts';
import type { PostView } from '../../lib/posts';
import { APPROVAL_UNKNOWN, approvalState, approvalWord } from '../../lib/approvals';
import type { ApprovalReading } from '../../lib/approvals';
import { currentWorkspaceId, withWorkspace } from '../../lib/workspace';
import { Empty } from './ScreenState';
import { EMPTY_MEDIA } from '../../data/toolMedia';

interface CalendarModel {
  readonly timezone: string;
  readonly byDate: ReadonlyMap<string, readonly PostView[]>;
  readonly total: number;
}

type Load =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly model: CalendarModel }
  | { readonly kind: 'error'; readonly message: string; readonly signIn: boolean };

/*
  Every status the endpoint accepts, plus "all", from `POST_STATUS_FILTERS` in `lib/posts.ts`.
*/
const STATUS_FILTERS = POST_STATUS_FILTERS;

function parseCalendar(data: unknown): CalendarModel {
  const rawZone = field(data, 'timezone');
  const zone = typeof rawZone === 'string' && isValidTimeZone(rawZone) ? rawZone : browserTimeZone();

  const rawDays = field(data, 'days');
  const days = Array.isArray(rawDays) ? rawDays : Array.isArray(data) ? data : [];

  const byDate = new Map<string, PostView[]>();
  let total = 0;
  for (const day of days) {
    const date = field(day, 'date');
    if (typeof date !== 'string') continue;
    const rawPosts = field(day, 'posts');
    const posts = (Array.isArray(rawPosts) ? rawPosts : [])
      .map(parsePost)
      .filter((post): post is PostView => post !== null);
    byDate.set(date, posts);
    total += posts.length;
  }
  return { timezone: zone, byDate, total };
}

/** `2026-09-01` as `1 September`, for a button's accessible name. */
/**
 * How many posts a month-grid cell draws before the rest fold away. The agenda has no cap.
 */
const CELL_ENTRIES = 3;

function longDay(date: string): string {
  const parsed = new Date(`${date}T00:00:00Z`);
  if (Number.isNaN(parsed.getTime())) return date;
  return new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'long', timeZone: 'UTC' }).format(
    parsed,
  );
}

/**
 * The approval half of the month, or what happened while reading it. Separate state, so a
 * failure here cannot blank a month that loaded.
 */
type Approvals =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly byId: ReadonlyMap<string, ApprovalReading>; readonly truncated: boolean }
  | { readonly kind: 'error' };

/** A calendar day as the instant it starts, in UTC, the way the post list writes its bounds. */
function dayStart(date: string, shiftDays: number): string {
  const at = new Date(`${date}T00:00:00Z`);
  if (Number.isNaN(at.getTime())) return `${date}T00:00:00Z`;
  at.setUTCDate(at.getUTCDate() + shiftDays);
  return at.toISOString().replace(/\.\d{3}Z$/, 'Z');
}

/** Drag payload type for a post being moved to another day. */
const DRAG_TYPE = 'application/x-looptake-post';

interface EntryProps {
  readonly post: PostView;
  readonly zone: string;
  readonly wide: boolean;
  /**
   * The day this entry sits on, for the accessible name. Passed by the grid (where entries would
   * otherwise share names) and omitted by the agenda (where the day is the heading above).
   */
  readonly dayLabel?: string;
}

/**
 * One post in the schedule: a link to the post list, where posts are opened and managed.
 */
function Entry({ post, zone, wide, dayLabel }: EntryProps) {
  const word = postStatusWord(post.status);
  const time = formatClock(post.scheduledTime, zone);
  const platforms = postNetworks(post);
  /*
    The approval word, only while unresolved (waiting or refused). Approved posts get no badge.
  */
  const approval = approvalWord(post.approval);
  const undecided = approvalState(post.approval);

  const movable = post.status === 'scheduled' && post.scheduledTime !== null;

  return (
    <a
      className={wide ? 'lt-entry lt-entry-wide' : 'lt-entry'}
      data-tone={word.tone}
      href={`/app/posts?post=${encodeURIComponent(post.id)}`}
      draggable={movable}
      onDragStart={(event) => {
        if (!movable) return;
        event.dataTransfer.setData(DRAG_TYPE, JSON.stringify({ id: post.id, at: post.scheduledTime }));
        event.dataTransfer.effectAllowed = 'move';
      }}
    >
      <span className="lt-thumb" aria-hidden="true">
        {post.thumbnailUrl ? (
          <img src={post.thumbnailUrl} alt="" loading="lazy" decoding="async" width="36" height="64" />
        ) : (
          <span className="lt-thumb-empty" />
        )}
      </span>

      <span className="lt-entry-body">
        <span className="lt-entry-top">
          <span className="lt-num lt-entry-time">{time ?? 'No time'}</span>
          <span className="lt-plats">
            {platforms.length === 0 ? (
              <span className="lt-label lt-faint">No account</span>
            ) : (
              platforms.map((platform) => <NetworkMark network={platform} key={platform} />)
            )}
          </span>
        </span>
        <span className={badgeClass(word.tone)}>{word.label}</span>
        {approval && (undecided === 'pending' || undecided === 'rejected') && (
          <span className={badgeClass(approval.tone)}>{approval.label}</span>
        )}
        {dayLabel && <span className="lt-sr-only"> on {dayLabel}</span>}
      </span>
    </a>
  );
}

interface Anchor {
  readonly year: number;
  /** Zero-based, the way `Date` counts months. */
  readonly month: number;
}

export default function Calendar() {
  /*
    Month and timezone are decided after mount: the page is prerendered, so build-time values
    would be wrong. Until then the screen shows its loading state.
  */
  const [anchor, setAnchor] = useState<Anchor | null>(null);
  const [localZone, setLocalZone] = useState<string | null>(null);
  const [status, setStatus] = useState('all');
  const [load, setLoad] = useState<Load>({ kind: 'loading' });
  const [reloadToken, setReloadToken] = useState(0);
  const [composer, setComposer] = useState<{ open: boolean; date: string | null }>({
    open: false,
    date: null,
  });
  /*
    Whether the composer created anything; a ref, since nothing renders from it.
  */
  const dirtyRef = useRef(false);

  const headingRef = useRef<HTMLHeadingElement>(null);
  const movedRef = useRef(false);
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const [moveNote, setMoveNote] = useState<{ tone: 'ok' | 'error'; text: string } | null>(null);

  useEffect(() => {
    const now = new Date();
    setAnchor({ year: now.getFullYear(), month: now.getMonth() });
    setLocalZone(browserTimeZone());
  }, []);

  const range = anchor ? monthRange(anchor.year, anchor.month) : null;
  const from = range?.from ?? null;
  const to = range?.to ?? null;
  const label = anchor ? monthLabel(anchor.year, anchor.month) : 'This month';

  /*
    The brand this screen operates on, from `?workspace=`. Memoised; there is no location at
    build time.
  */
  const workspaceId = useMemo(() => currentWorkspaceId(), []);

  useEffect(() => {
    if (from === null || to === null) return;
    const controller = new AbortController();
    setLoad({ kind: 'loading' });

    const params = new URLSearchParams({ from, to });
    if (status !== 'all') params.set('status', status);

    const path = withWorkspace(`${API_V1}/calendar?${params.toString()}`, workspaceId);

    apiRequest<unknown>('GET', path, { signal: controller.signal })
      .then((data) => setLoad({ kind: 'ready', model: parseCalendar(data) }))
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setLoad({ kind: 'error', message: apiErrorMessage(error), signIn: needsAccount(error) });
      });

    return () => controller.abort();
  }, [from, to, status, reloadToken, workspaceId]);

  /*
    The approval half, read separately so the grid renders first. The range is widened by a day at
    each end because `GET /calendar` uses the workspace zone and `GET /posts` takes instants.
  */
  const [approvals, setApprovals] = useState<Approvals>({ kind: 'loading' });

  useEffect(() => {
    if (from === null || to === null) return;
    const controller = new AbortController();
    setApprovals({ kind: 'loading' });

    scanPosts({
      workspaceId,
      signal: controller.signal,
      from: dayStart(from, -1),
      to: dayStart(to, 2),
    })
      .then((scan) => {
        const byId = new Map<string, ApprovalReading>();
        for (const post of scan.posts) byId.set(post.id, post.approval);
        setApprovals({ kind: 'ready', byId, truncated: scan.truncated });
      })
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setApprovals({ kind: 'error' });
      });

    return () => controller.abort();
  }, [from, to, reloadToken, workspaceId]);

  /*
    Focus follows the month, since changing it replaces every cell. Not on first paint.
  */
  useEffect(() => {
    if (!movedRef.current) return;
    movedRef.current = false;
    headingRef.current?.focus();
  }, [from]);

  const goto = useCallback((by: number) => {
    movedRef.current = true;
    setAnchor((current) => (current === null ? current : shiftMonth(current.year, current.month, by)));
  }, []);

  const gotoToday = useCallback(() => {
    movedRef.current = true;
    const now = new Date();
    setAnchor({ year: now.getFullYear(), month: now.getMonth() });
  }, []);

  const openComposer = useCallback((date: string | null) => {
    setComposer({ open: true, date });
  }, []);

  const closeComposer = useCallback(() => {
    setComposer({ open: false, date: null });
    if (dirtyRef.current) {
      dirtyRef.current = false;
      setReloadToken((n) => n + 1);
    }
  }, []);

  const model = load.kind === 'ready' ? load.model : null;
  const dropZone = model?.timezone ?? localZone ?? 'UTC';

  /** Move a dragged post to `date`, keeping its local time. */
  const moveTo = useCallback(
    async (raw: string, date: string) => {
      let payload: { id?: string; at?: string };
      try {
        payload = JSON.parse(raw) as { id?: string; at?: string };
      } catch {
        return;
      }
      if (!payload.id || !payload.at) return;
      const next = sameTimeOnDay(payload.at, date, dropZone);
      if (!next) return;
      if (next === payload.at) return;
      if (new Date(next).getTime() <= Date.now()) {
        setMoveNote({ tone: 'error', text: `${longDay(date)} at that time has passed. Pick a later day.` });
        return;
      }
      try {
        await apiRequest('POST', withWorkspace(`${API_V1}/posts/${encodeURIComponent(payload.id)}/reschedule`, workspaceId), {
          body: { scheduledTime: next, timezone: dropZone },
        });
        setMoveNote({ tone: 'ok', text: `Moved to ${longDay(date)}.` });
        setReloadToken((n) => n + 1);
      } catch (error) {
        setMoveNote({ tone: 'error', text: apiErrorMessage(error) });
      }
    },
    [dropZone, workspaceId],
  );
  // The workspace's zone once the API has stated it, the reader's until then, UTC while neither
  // is known. Only the last of those three is true during the prerender, on both sides.
  const zone = model?.timezone ?? localZone ?? 'UTC';
  const today = useMemo(() => todayInZone(zone), [zone]);
  const weeks = useMemo(() => (anchor ? monthMatrix(anchor.year, anchor.month) : []), [anchor]);

  /*
    Join the two answers. An id the scan did not return keeps `APPROVAL_UNKNOWN` (no badge),
    never "nobody was asked".
  */
  const enrich = useCallback(
    (posts: readonly PostView[]): readonly PostView[] => {
      if (approvals.kind !== 'ready') return posts;
      return posts.map((post) =>
        withApproval(post, approvals.byId.get(post.id) ?? APPROVAL_UNKNOWN),
      );
    },
    [approvals],
  );

  const postsOn = useCallback(
    (date: string | null): readonly PostView[] =>
      date ? enrich(model?.byDate.get(date) ?? []) : [],
    [model, enrich],
  );

  const agendaDays = useMemo(() => {
    if (!model) return [];
    return [...model.byDate.entries()]
      .filter(([, posts]) => posts.length > 0)
      .sort((a, b) => a[0].localeCompare(b[0]))
      .map(([date, posts]) => [date, enrich(posts)] as const);
  }, [model, enrich]);

  /** How many entries in the month are waiting on somebody, once the scan has answered. */
  const undecidedInMonth = useMemo(() => {
    if (!model || approvals.kind !== 'ready') return 0;
    let total = 0;
    for (const posts of model.byDate.values()) {
      for (const post of posts) {
        const state = approvalState(approvals.byId.get(post.id) ?? APPROVAL_UNKNOWN);
        if (state === 'pending' || state === 'rejected') total += 1;
      }
    }
    return total;
  }, [model, approvals]);

  return (
    <div className="lt-screen lt-calendar-screen">
      <div className="lt-screen-head">
        <div>
          <h1>Calendar</h1>
          <p>
            Everything scheduled, publishing and published, one month at a time.{' '}
            {model ? (
              <>
                Times are shown in <strong>{model.timezone}</strong>, the workspace timezone.
              </>
            ) : (
              'Times are shown in the workspace timezone.'
            )}
          </p>
        </div>
        <button className="lt-btn lt-btn-primary" type="button" onClick={() => openComposer(null)}>
          New post
        </button>
      </div>

      <ViceVoxPrompt surface="calendar" />

      <div className="lt-toolbar lt-cal-toolbar">
        {/* No chevron glyphs: the labels say the direction. */}
        <div className="lt-cal-nav">
          <button className="lt-btn lt-btn-quiet lt-btn-sm" type="button" onClick={() => goto(-1)}>
            Previous<span className="lt-sr-only"> month</span>
          </button>
          <button className="lt-btn lt-btn-quiet lt-btn-sm" type="button" onClick={gotoToday}>
            Today
          </button>
          <button className="lt-btn lt-btn-quiet lt-btn-sm" type="button" onClick={() => goto(1)}>
            Next<span className="lt-sr-only"> month</span>
          </button>
        </div>

        <h2 className="lt-month" ref={headingRef} tabIndex={-1}>
          {label}
        </h2>

        <div className="lt-field lt-cal-filter">
          <label htmlFor="lt-cal-status">Status</label>
          <select
            className="lt-input"
            id="lt-cal-status"
            value={status}
            onChange={(event) => setStatus(event.target.value)}
          >
            {STATUS_FILTERS.map((option) => (
              <option value={option.value} key={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </div>
      </div>

      <p className="lt-sr-only" role="status">
        {load.kind === 'loading' && (anchor ? `Loading ${label}.` : 'Loading the calendar.')}
        {load.kind === 'ready' && `${label}. ${load.model.total} posts in this month.`}
        {load.kind === 'error' && `${label} could not be loaded. ${load.message}`}
      </p>

      {/* The month's summary of what will not go out. A live region, since it arrives after the grid. */}
      {load.kind === 'ready' && load.model.total > 0 && undecidedInMonth > 0 && (
        <div className="lt-alert lt-cal-waiting" role="status">
          <p>
            {undecidedInMonth} post
            {undecidedInMonth === 1 ? ' in' : 's in'} {label} will not publish at{' '}
            {undecidedInMonth === 1 ? 'its time' : 'their times'}, because{' '}
            {undecidedInMonth === 1 ? 'it is' : 'they are'} still waiting on a decision or have been
            refused. Nothing fails and nothing warns: the slot simply passes.{' '}
            <a href="/app/approvals">Open the approval queue</a>.
          </p>
        </div>
      )}

      {load.kind === 'ready' && load.model.total > 0 && approvals.kind === 'error' && (
        <div className="lt-alert" role="note">
          <p>
            Looptake could not read whether these posts are waiting on approval, so no entry below
            carries an approval mark. That is a missing reading rather than an all-clear: check the{' '}
            <a href="/app/approvals">approval queue</a> before trusting this month.
          </p>
        </div>
      )}

      {load.kind === 'ready' && approvals.kind === 'ready' && approvals.truncated && (
        <div className="lt-alert" role="note">
          <p>
            This month holds more posts than one approval scan reads, so some entries below carry no
            approval mark even though they may be waiting. The{' '}
            <a href="/app/approvals">approval queue</a> is the complete list.
          </p>
        </div>
      )}

      {moveNote && (
        <div className={moveNote.tone === 'error' ? 'lt-alert' : 'lt-alert lt-alert-ok'} role="status">
          <p>{moveNote.text}</p>
        </div>
      )}

      {/* The month's own shape: weekday heads over five weeks wide, a few day cards narrow. */}
      {load.kind === 'loading' && (
        <div className="lt-cal-skel" aria-hidden="true">
          <div className="lt-cal-skel-grid">
            {Array.from({ length: 7 }, (_, index) => (
              <span className="lt-cal-skel-head" key={`head-${index}`}>
                <span className="lt-skel" />
              </span>
            ))}
            {Array.from({ length: 35 }, (_, index) => (
              <span className="lt-cal-skel-cell" key={index}>
                <span className="lt-skel lt-cal-skel-num" />
                {index % 4 === 1 && <span className="lt-skel lt-cal-skel-entry" />}
                {index % 9 === 3 && <span className="lt-skel lt-cal-skel-entry" />}
              </span>
            ))}
          </div>
          <div className="lt-cal-skel-agenda">
            {Array.from({ length: 3 }, (_, index) => (
              <span className="lt-cal-skel-day" key={index}>
                <span className="lt-skel lt-cal-skel-date" />
                <span className="lt-skel lt-cal-skel-wide" />
                {index !== 1 && <span className="lt-skel lt-cal-skel-wide" />}
              </span>
            ))}
          </div>
        </div>
      )}

      {load.kind === 'error' && (
        <div className="lt-error" role="alert">
          <p className="lt-error-title">{label} did not load.</p>
          <p>{load.message}</p>
          <div className="lt-cluster">
            {load.signIn ? (
              <a className="lt-btn lt-btn-quiet" href="/app/sign-in">
                Sign in
              </a>
            ) : (
              <button
                className="lt-btn lt-btn-quiet"
                type="button"
                onClick={() => setReloadToken((n) => n + 1)}
              >
                Try again
              </button>
            )}
          </div>
        </div>
      )}

      {/* A heading, not a bold paragraph: the empty state is where a first-run visitor lands
          and it has to be reachable by the same heading jump as every other screen's. */}
      {load.kind === 'ready' && load.model.total === 0 && (
        <Empty
          title={`Nothing is scheduled in ${label}.`}
          media={EMPTY_MEDIA.calendar}
          action={
            <div className="lt-cluster">
              <button className="lt-btn lt-btn-primary" type="button" onClick={() => openComposer(null)}>
                Create the first post
              </button>
              {status !== 'all' && (
                <button className="lt-btn lt-btn-quiet" type="button" onClick={() => setStatus('all')}>
                  Show every status
                </button>
              )}
            </div>
          }
        >
          {status === 'all'
            ? 'A post gets here in one of two ways: you create one, or an automation fills a month of them for you. Creating one takes a suggestion, an account and a time.'
            : `No posts in this month have the status ${status}. Set the filter back to every status to see the rest.`}
        </Empty>
      )}

      {load.kind === 'ready' && load.model.total > 0 && (
        <>
          {/* ── wide: the month grid ── */}
          <div className="lt-cal-grid">
            <table className="lt-cal-table">
              <caption className="lt-sr-only">
                {label}, one column per weekday and one cell per day. Times are in {zone}.
              </caption>
              <thead>
                <tr>
                  {WEEKDAYS.map((day) => (
                    <th scope="col" key={day.long}>
                      <abbr title={day.long}>{day.short}</abbr>
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {weeks.map((week, weekIndex) => (
                  <tr key={weekIndex}>
                    {week.map((date, dayIndex) => {
                      if (!date) return <td className="lt-cal-blank" key={dayIndex} />;
                      const posts = postsOn(date);
                      const isToday = date === today;
                      return (
                        <td
                          className={[
                            'lt-cal-cell',
                            isToday && 'lt-cal-today',
                            dropTarget === date && 'lt-cal-drop',
                          ]
                            .filter(Boolean)
                            .join(' ')}
                          key={date}
                          onDragOver={(event) => {
                            if (!event.dataTransfer.types.includes(DRAG_TYPE)) return;
                            event.preventDefault();
                            event.dataTransfer.dropEffect = 'move';
                            if (dropTarget !== date) setDropTarget(date);
                          }}
                          onDragLeave={() => setDropTarget((current) => (current === date ? null : current))}
                          onDrop={(event) => {
                            event.preventDefault();
                            setDropTarget(null);
                            void moveTo(event.dataTransfer.getData(DRAG_TYPE), date);
                          }}
                        >
                          <div className="lt-cal-daytop">
                            <span className="lt-num lt-cal-daynum">{Number(date.slice(8, 10))}</span>
                            {isToday && <span className="lt-label lt-cal-todaymark">Today</span>}
                            <button
                              className="lt-cal-add"
                              type="button"
                              onClick={() => openComposer(date)}
                            >
                              <span aria-hidden="true">Add</span>
                              <span className="lt-sr-only">New post on {longDay(date)}</span>
                            </button>
                          </div>
                          {posts.length > 0 && (
                            <ul className="lt-cal-entries">
                              {posts.slice(0, CELL_ENTRIES).map((post) => (
                                <li key={post.id}>
                                  <Entry
                                    post={post}
                                    zone={zone}
                                    wide={false}
                                    dayLabel={longDay(date)}
                                  />
                                </li>
                              ))}
                            </ul>
                          )}

                          {/*
                            The rest of a busy day, folded in a `<details>` so one cell cannot
                            stretch the whole week. The count is computed from the slice.
                          */}
                          {posts.length > CELL_ENTRIES && (
                            <details className="lt-cal-more">
                              <summary>
                                <span className="lt-num">{posts.length - CELL_ENTRIES}</span> more
                                <span className="lt-sr-only"> on {longDay(date)}</span>
                              </summary>
                              <ul className="lt-cal-entries">
                                {posts.slice(CELL_ENTRIES).map((post) => (
                                  <li key={post.id}>
                                    <Entry
                                      post={post}
                                      zone={zone}
                                      wide={false}
                                      dayLabel={longDay(date)}
                                    />
                                  </li>
                                ))}
                              </ul>
                            </details>
                          )}
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>

          {/* ── narrow: the agenda ── */}
          <ol className="lt-agenda">
            {agendaDays.map(([date, posts]) => (
              <li className={date === today ? 'lt-agenda-day lt-agenda-today' : 'lt-agenda-day'} key={date}>
                <div className="lt-agenda-head">
                  <h3 className="lt-agenda-date">
                    {longDay(date)}
                    {date === today && <span className="lt-label lt-cal-todaymark">Today</span>}
                  </h3>
                  <button className="lt-btn lt-btn-quiet lt-btn-sm" type="button" onClick={() => openComposer(date)}>
                    <span aria-hidden="true">Add</span>
                    <span className="lt-sr-only">New post on {longDay(date)}</span>
                  </button>
                </div>
                <ul className="lt-agenda-entries">
                  {posts.map((post) => (
                    <li key={post.id}>
                      <Entry post={post} zone={zone} wide />
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ol>
        </>
      )}

      <Composer
        open={composer.open}
        onClose={closeComposer}
        onCreated={() => {
          dirtyRef.current = true;
        }}
        timezone={zone}
        initialDate={composer.date}
      />
    </div>
  );
}
