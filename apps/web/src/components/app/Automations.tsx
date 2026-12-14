/**
 * Automations: one run's lifecycle (draft → generating → review → launched) on one screen.
 *
 * The status from `GET /automations/{id}` decides which panel and actions exist. Review shows the
 * batch grouped by publish day. Launch reaches a real audience, so it confirms with the post
 * count and first publish time. Generated posts cannot be edited, only removed; removals run one
 * at a time (rate limit) and stop at the first refusal; nothing retries on its own.
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import type { FormEvent, RefObject } from 'react';
import { API_V1, apiErrorMessage, apiRequest } from '../../lib/api';
import { currentWorkspaceId, withWorkspace } from '../../lib/workspace';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import { Empty, Failed, Loading, Working } from './ScreenState';
import Confirm from './Confirm';
import { useLoad } from './useLoad';
import type { Loaded } from './useLoad';
import { num, rows, str, strings } from './parse';
import { int, qs } from './format';
import {
  browserTimeZone,
  cancelBlockedReason,
  cancellable,
  formatClock,
  formatDayLabel,
  formatStamp,
  isValidTimeZone,
  knownTimeZones,
  parsePost,
  postStatusWord,
  todayInZone,
} from '../../lib/posts';
import type { PostView, Tone } from '../../lib/posts';
import { FORMATS } from '../../data/formats';
import { unitUsd } from '../../data/plans';
import ShareNote from './ShareNote';
import { PLATFORM_INFO, VICEVOX, socialPlatformName } from '../../data/platforms';
import type { NetworkId } from '../../data/platforms';
import PlatformIcon from './PlatformIcon';
import DeclarationFields from './DeclarationFields';
import ViceVoxPrompt from './ViceVoxPrompt';
import {
  NOTHING_STATED,
  aiLabelNetworks,
  audienceAnswerDemanded,
  declarationProblems,
  declarationsReplacement,
  missingDeclaration,
  parseDeclarations,
  statedWord,
  syntheticMediaQuestionApplies,
  tiktokDisclosuresApply,
} from '../../lib/declarations';
import type { DeclarationState } from '../../lib/declarations';

/**
 * One page of the run list. No total is available; Next is enabled when a page comes back full.
 */
const LIST_LIMIT = 25;

/** The batch is read at the API's maximum page size, because it is read whole. */
const BATCH_PAGE_LIMIT = 100;

/**
 * The ceiling on how much of a batch is loaded, so a page walk cannot run forever.
 */
const MAX_BATCH_PAGES = 10;

/**
 * Generation polling: every four seconds for up to twelve minutes, then the screen says it gave up.
 */
const POLL_INTERVAL_MS = 4_000;
const POLL_MAX_ATTEMPTS = 180;

/** Slots a day. A bound on the control, not a rule the API states. */
const MAX_POSTS_PER_DAY = 12;
/** Days in one run. Same: it bounds the number input and nothing else. */
const MAX_DAYS = 365;

/** The ladder default times are taken from, in the order slots are added to a day. */
const TIME_LADDER = ['15:00', '09:00', '18:00', '12:00', '20:00', '07:00'] as const;

// ─────────────────────────────── vocabulary ───────────────────────────────

type AutomationStatus =
  | 'draft'
  | 'generating'
  | 'review'
  | 'launched'
  | 'paused'
  | 'cancelled'
  | 'completed';

const STATUSES: readonly AutomationStatus[] = [
  'draft',
  'generating',
  'review',
  'launched',
  'paused',
  'cancelled',
  'completed',
];

/**
 * What each status means and which call it accepts next. The word is always shown; tone only tints.
 */
const STATUS_WORD: Readonly<Record<AutomationStatus, { readonly label: string; readonly tone: Tone; readonly next: string }>> = {
  draft: {
    label: 'Draft',
    tone: 'quiet',
    next: 'Nothing is written and nothing is scheduled. Generate the posts when the plan is right.',
  },
  generating: {
    label: 'Generating',
    tone: 'live',
    next: 'Looptake is writing one post per slot. Nothing publishes from this step.',
  },
  review: {
    label: 'In review',
    tone: 'warn',
    next: 'Every post is written and waiting. Read the batch, then launch it.',
  },
  launched: {
    label: 'Launched',
    tone: 'good',
    next: 'The schedule is live. Extend it, hold it, or cancel what has not published yet.',
  },
  paused: {
    label: 'Held',
    tone: 'warn',
    next: 'Nothing is publishing and nothing was cancelled. Resuming moves every waiting post forward by however long the hold lasted.',
  },
  cancelled: {
    label: 'Cancelled',
    tone: 'quiet',
    next: 'Everything unpublished was cancelled. Posts that had already gone out were left alone.',
  },
  completed: {
    label: 'Completed',
    tone: 'good',
    next: 'Every slot in this run has published.',
  },
};

/** A status chip. The word carries the state; the tint is a second channel on top of it. */
function Badge({ label, tone }: { readonly label: string; readonly tone: Tone }) {
  const cls =
    tone === 'good'
      ? 'lt-badge lt-badge-good'
      : tone === 'bad'
        ? 'lt-badge lt-badge-bad'
        : tone === 'warn'
          ? 'lt-badge lt-badge-warn'
          : 'lt-badge';
  return <span className={cls}>{label}</span>;
}

// ─────────────────────────────── the wire ───────────────────────────────

interface Cadence {
  readonly postsPerDay: number;
  readonly days: number;
  readonly startDate: string;
  readonly times: readonly string[];
  readonly timezone: string;
}

interface Automation {
  readonly id: string;
  readonly name: string;
  readonly status: AutomationStatus;
  readonly cadence: Cadence;
  readonly postCount: number | null;
  readonly ownerType: 'brand' | 'influencer';
  readonly influencerId: string | null;
  readonly selectedAccounts: Readonly<Record<string, readonly string[]>>;
  readonly settings: Readonly<Record<string, unknown>>;
  /**
   * The run's declarations, read back because `PATCH /automations/{id}` replaces the object whole.
   */
  readonly declarations: DeclarationState;
  readonly counts: Readonly<Record<string, number>> | null;
  /**
   * When the run was held, or `null` when it is not (non-null exactly while `paused`). Shown before
   * resuming, because it decides how far the calendar shifts.
   */
  readonly pausedAt: string | null;
}

/** A ViceVox account. `network` is where ViceVox publishes it, such as `tiktok` or `linkedin`. */
interface Account {
  readonly id: string;
  readonly network: string | null;
  readonly handle: string;
  readonly displayName: string | null;
  readonly status: string;
}

interface Influencer {
  readonly id: string;
  readonly name: string;
  readonly niche: string | null;
}

function parseCadence(value: unknown): Cadence {
  return {
    postsPerDay: Math.max(1, num(value, 'postsPerDay', 1)),
    days: Math.max(1, num(value, 'days', 1)),
    startDate: str(value, 'startDate') ?? '',
    times: strings(value, 'times'),
    timezone: str(value, 'timezone') ?? 'UTC',
  };
}

/** Platform to account ids. Anything that is not a list of strings is dropped, not shown. */
function parseSelected(value: unknown): Record<string, readonly string[]> {
  const selected = value === null || typeof value !== 'object' ? null : (value as Record<string, unknown>);
  if (!selected) return {};
  const out: Record<string, readonly string[]> = {};
  for (const [platform, ids] of Object.entries(selected)) {
    const found = Array.isArray(ids) ? ids.filter((id): id is string => typeof id === 'string') : [];
    if (found.length > 0) out[platform] = found;
  }
  return out;
}

function parseAutomation(value: unknown): Automation | null {
  const id = str(value, 'id');
  if (!id) return null;
  const status = str(value, 'status');
  const counts = value === null ? null : (value as Record<string, unknown>).counts;
  const settings = value === null ? null : (value as Record<string, unknown>).settings;
  return {
    id,
    name: str(value, 'name') ?? id,
    status: STATUSES.find((known) => known === status) ?? 'draft',
    cadence: parseCadence(value === null ? null : (value as Record<string, unknown>).cadence),
    postCount: typeof (value as Record<string, unknown>).postCount === 'number' ? num(value, 'postCount') : null,
    ownerType: str(value, 'ownerType') === 'influencer' ? 'influencer' : 'brand',
    influencerId: str(value, 'influencerId'),
    selectedAccounts: parseSelected((value as Record<string, unknown>).selectedAccounts),
    settings: typeof settings === 'object' && settings !== null ? (settings as Record<string, unknown>) : {},
    declarations: parseDeclarations(value === null ? null : (value as Record<string, unknown>).declarations),
    pausedAt: str(value, 'pausedAt'),
    counts:
      typeof counts === 'object' && counts !== null
        ? Object.fromEntries(
            Object.entries(counts as Record<string, unknown>).filter(
              (entry): entry is [string, number] => typeof entry[1] === 'number',
            ),
          )
        : null,
  };
}

function parseAccount(value: unknown): Account | null {
  const id = str(value, 'id');
  if (!id || str(value, 'platform') !== VICEVOX.id) return null;
  return {
    id,
    network: str(value, 'vicevoxPlatform'),
    handle: str(value, 'handle') ?? id,
    displayName: str(value, 'displayName'),
    status: str(value, 'status') ?? 'connected',
  };
}

function parseInfluencer(value: unknown): Influencer | null {
  const id = str(value, 'id');
  if (!id) return null;
  return { id, name: str(value, 'name') ?? id, niche: str(value, 'niche') };
}

/**
 * Whether this screen offers to take a post out of a batch: `cancellable`, since Remove is
 * `DELETE /posts/{id}`. The row button and select-all both read it. The disabled reason is
 * `cancelBlockedReason`.
 */
function removableHere(post: PostView): boolean {
  return cancellable(post);
}

function formatName(id: string | null): string {
  if (!id) return 'Format not set';
  return FORMATS.find((format) => format.id === id)?.name ?? id;
}

/** Whether a format generates AI media, which uses the plan when it renders. */
function usesPlan(id: string): boolean {
  return FORMATS.find((format) => format.id === id)?.tier === 'studio';
}

function totalSlots(cadence: Cadence): number {
  return cadence.postsPerDay * cadence.days;
}

/**
 * A duration in seconds in one unit, as a person would say it: `6 days`, `4 hours`, `12 minutes`.
 */
function heldFor(seconds: number): string {
  const units: readonly (readonly [number, string])[] = [
    [86_400, 'day'],
    [3_600, 'hour'],
    [60, 'minute'],
  ];
  for (const [size, name] of units) {
    if (seconds >= size) {
      const count = Math.round(seconds / size);
      return `${count} ${count === 1 ? name : `${name}s`}`;
    }
  }
  return 'less than a minute';
}

/** How long a run has been held, from the instant the API says the hold started. */
function heldSince(pausedAt: string | null): string | null {
  if (!pausedAt) return null;
  const started = Date.parse(pausedAt);
  if (Number.isNaN(started)) return null;
  return heldFor(Math.max(0, Math.round((Date.now() - started) / 1000)));
}

/** `1 Sep 2026` from a plain ISO date, read as a calendar day rather than an instant. */
function plainDate(isoDate: string): string {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(isoDate)) return isoDate || 'Not set';
  return formatDayLabel(`${isoDate}T12:00:00Z`, 'UTC') ?? isoDate;
}

// ─────────────────────────────── the screen ───────────────────────────────

type View = { readonly kind: 'list' } | { readonly kind: 'create' } | { readonly kind: 'detail'; readonly id: string };

export default function Automations() {
  const [view, setView] = useState<View>({ kind: 'list' });
  /** Bumped when a mutation means the list behind this view is stale. */
  const [listNonce, setListNonce] = useState(0);

  /*
    The workspace named in the address bar, read after mount rather than during render, because
    `currentWorkspaceId` reads `window` and this island is server-rendered first.
  */
  const [workspaceId, setWorkspaceId] = useState<string | null>(null);
  useEffect(() => setWorkspaceId(currentWorkspaceId()), []);

  const headingRef = useRef<HTMLHeadingElement>(null);
  const firstRender = useRef(true);
  const viewKey = view.kind === 'detail' ? `detail:${view.id}` : view.kind;

  /*
    Focus follows the view, so keyboard users are not left on a removed button. Not on first render.
  */
  useEffect(() => {
    if (firstRender.current) {
      firstRender.current = false;
      return;
    }
    headingRef.current?.focus();
  }, [viewKey]);

  const back = useCallback(() => {
    setListNonce((nonce) => nonce + 1);
    setView({ kind: 'list' });
  }, []);

  return (
    <div className="lt-screen lt-auto">
      {view.kind === 'list' && (
        <RunList
          headingRef={headingRef}
          nonce={listNonce}
          workspaceId={workspaceId}
          onOpen={(id) => setView({ kind: 'detail', id })}
          onCreate={() => setView({ kind: 'create' })}
        />
      )}

      {view.kind === 'create' && (
        <RunCreate
          headingRef={headingRef}
          workspaceId={workspaceId}
          onCancel={back}
          onCreated={(id) => {
            setListNonce((nonce) => nonce + 1);
            setView({ kind: 'detail', id });
          }}
        />
      )}

      {view.kind === 'detail' && (
        <RunDetail id={view.id} headingRef={headingRef} workspaceId={workspaceId} onBack={back} />
      )}
    </div>
  );
}

// ─────────────────────────────── list ───────────────────────────────

function RunList({
  headingRef,
  nonce,
  workspaceId,
  onOpen,
  onCreate,
}: {
  readonly headingRef: RefObject<HTMLHeadingElement | null>;
  readonly nonce: number;
  readonly workspaceId: string | null;
  readonly onOpen: (id: string) => void;
  readonly onCreate: () => void;
}) {
  const [page, setPage] = useState(1);

  const { data, pending, error, reload } = useLoad<readonly Automation[]>(
    (signal) =>
      apiRequest<unknown>(
        'GET',
        withWorkspace(`${API_V1}/automations${qs({ page, limit: LIST_LIMIT })}`, workspaceId),
        { signal },
      ).then((value) => rows(value).map(parseAutomation).filter((row): row is Automation => row !== null)),
    [page, workspaceId, nonce],
  );

  const runs = data ?? [];
  const first = data === null && pending;

  return (
    <>
      <header className="lt-screen-head">
        <div>
          <h1 ref={headingRef} tabIndex={-1}>
            Automations
          </h1>
          <p>
            A cadence that fills your calendar. Draft the rhythm, generate the posts, read the
            whole batch together, then launch it. Nothing publishes until you say so.
          </p>
        </div>
        <button type="button" className="lt-btn lt-btn-primary" onClick={onCreate}>
          New automation
        </button>
      </header>

      <ViceVoxPrompt surface="automations" />

      {first ? (
        <Loading label="Reading your automations." rows={5} height="3.5rem" />
      ) : error ? (
        <Failed error={error} onRetry={reload} title="The automations did not load." />
      ) : runs.length === 0 ? (
        page > 1 ? (
          <Empty
            as="h2"
            title="Nothing on this page"
            action={
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => setPage(1)}>
                Back to the first page
              </button>
            }
          >
            Page {page} came back empty. The runs are on the pages before it.
          </Empty>
        ) : (
          <Empty
            as="h2"
            media={EMPTY_MEDIA.automations}
            title="No automations yet"
            action={
              <button type="button" className="lt-btn lt-btn-primary" onClick={onCreate}>
                Create your first run
              </button>
            }
          >
            An automation is a cadence and a target set: how many posts a day, for how many days,
            at which times, to which accounts. It fills a calendar in one pass so you approve a
            month at a time instead of a post at a time. Creating one writes nothing and publishes
            nothing. It takes three more presses to reach an audience, and this screen names each
            of them.
          </Empty>
        )
      ) : (
        <section aria-labelledby="lt-auto-runs">
          <div className="lt-section-head">
            <h2 id="lt-auto-runs">Every run</h2>
            <p className="lt-label lt-faint">
              The status says which call is legal next: a draft generates, a reviewed run launches,
              a launched run extends or cancels.
            </p>
          </div>

          <div
            className={pending ? 'lt-table-wrap lt-refreshing' : 'lt-table-wrap'}
            tabIndex={0}
            role="region"
            aria-labelledby="lt-auto-runs"
          >
            <table className="lt-table">
              <caption className="lt-sr-only">
                Automations. Each row opens the run and everything its status accepts.
              </caption>
              <thead>
                <tr>
                  <th scope="col">Run</th>
                  <th scope="col">Status</th>
                  <th scope="col">Cadence</th>
                  <th scope="col" className="lt-num">
                    Posts
                  </th>
                  <th scope="col">Starts</th>
                </tr>
              </thead>
              <tbody>
                {runs.map((run) => {
                  const word = STATUS_WORD[run.status];
                  return (
                    <tr key={run.id}>
                      <th scope="row">
                        <button type="button" className="lt-linkish" onClick={() => onOpen(run.id)}>
                          {run.name}
                        </button>
                        <span className="lt-cell-sub lt-mono">{run.id}</span>
                      </th>
                      <td>
                        <Badge label={word.label} tone={word.tone} />
                      </td>
                      <td>
                        <span className="lt-num">{run.cadence.postsPerDay}</span> a day for{' '}
                        <span className="lt-num">{run.cadence.days}</span> days
                        <span className="lt-cell-sub">
                          {run.cadence.times.join(', ') || 'no times set'} · {run.cadence.timezone}
                        </span>
                      </td>
                      <td className="lt-num">{int(run.postCount ?? totalSlots(run.cadence))}</td>
                      <td>{plainDate(run.cadence.startDate)}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          <nav className="lt-pager" aria-label="Automation run pages">
            {/* `aria-disabled`, not `disabled`: pressing Next is what turns Next off, and a
                disabled button drops the focus that was on it. */}
            <div className="lt-cluster">
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-disabled={page === 1 || pending}
                onClick={() => {
                  if (page > 1 && !pending) setPage((current) => Math.max(1, current - 1));
                }}
              >
                Previous
              </button>
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-disabled={runs.length < LIST_LIMIT || pending}
                onClick={() => {
                  if (runs.length >= LIST_LIMIT && !pending) setPage((current) => current + 1);
                }}
              >
                Next
              </button>
            </div>
            <p className="lt-pager-count">
              Page <span className="lt-num">{page}</span>
              {' · '}
              {runs.length === LIST_LIMIT
                ? `a full page of ${LIST_LIMIT} came back, so there is at least one more`
                : 'last page: fewer rows came back than a full page holds'}
            </p>
          </nav>
        </section>
      )}
    </>
  );
}

// ─────────────────────────────── the plan ───────────────────────────────

interface Plan {
  name: string;
  postsPerDay: number;
  days: number;
  startDate: string;
  times: string[];
  timezone: string;
  /** ViceVox account ids. */
  accounts: string[];
  ownerType: 'brand' | 'influencer';
  influencerId: string;
  declarations: DeclarationState;
  prompt: string;
  formats: string[];
  mentionBusiness: boolean;
}

/** The ViceVox account ids a stored run publishes to. */
function runAccountIds(run: Automation): readonly string[] {
  return run.selectedAccounts[VICEVOX.id] ?? [];
}

/** Every network the accounts with these ids publish to, in the order the accounts are listed. */
function networkNames(ids: readonly string[], accounts: readonly Account[]): readonly string[] {
  return [...new Set(accounts.filter((account) => ids.includes(account.id)).flatMap((account) => account.network ?? []))];
}

/** The three networks with their own rules among those, which is what the declarations take. */
function ruleNetworks(ids: readonly string[], accounts: readonly Account[]): readonly NetworkId[] {
  const names = networkNames(ids, accounts);
  return PLATFORM_INFO.map((info) => info.id).filter((id) => names.includes(id));
}

function defaultTimes(count: number): string[] {
  const times: string[] = [];
  for (let index = 0; index < count; index += 1) times.push(TIME_LADDER[index] ?? '12:00');
  return times.sort();
}

/** A fresh plan. Only ever built in the browser, from a click, so the zone read is safe. */
function emptyPlan(): Plan {
  const zone = browserTimeZone();
  const today = todayInZone(zone);
  const start = new Date(`${today}T12:00:00Z`);
  start.setUTCDate(start.getUTCDate() + 1);
  return {
    name: '',
    postsPerDay: 1,
    days: 30,
    startDate: start.toISOString().slice(0, 10),
    times: defaultTimes(1),
    timezone: zone,
    accounts: [],
    ownerType: 'brand',
    influencerId: '',
    // Nothing stated, and it stays that way until a person answers. Every other field here has a
    // sensible default; this one has none by construction, because the default that would look
    // sensible is a statement about somebody's content that only they can make.
    declarations: NOTHING_STATED,
    prompt: '',
    formats: [],
    mentionBusiness: true,
  };
}

function planOf(run: Automation): Plan {
  const formats = Array.isArray(run.settings.formats)
    ? (run.settings.formats as unknown[]).filter((item): item is string => typeof item === 'string')
    : [];
  return {
    name: run.name,
    postsPerDay: run.cadence.postsPerDay,
    days: run.cadence.days,
    startDate: run.cadence.startDate,
    times: run.cadence.times.length > 0 ? [...run.cadence.times] : defaultTimes(run.cadence.postsPerDay),
    timezone: isValidTimeZone(run.cadence.timezone) ? run.cadence.timezone : browserTimeZone(),
    accounts: [...runAccountIds(run)],
    ownerType: run.ownerType,
    influencerId: run.influencerId ?? '',
    declarations: run.declarations,
    prompt: typeof run.settings.prompt === 'string' ? run.settings.prompt : '',
    formats,
    mentionBusiness: run.settings.mentionBusiness !== false,
  };
}

/** The body both `POST /automations` and `PATCH /automations/{id}` take. */
function planBody(plan: Plan, accounts: readonly Account[]): Record<string, unknown> {
  const settings: Record<string, unknown> = { mentionBusiness: plan.mentionBusiness };
  if (plan.prompt.trim()) settings.prompt = plan.prompt.trim();
  if (plan.formats.length > 0) settings.formats = plan.formats;

  const body: Record<string, unknown> = {
    name: plan.name.trim(),
    cadence: {
      postsPerDay: plan.postsPerDay,
      days: plan.days,
      startDate: plan.startDate,
      times: plan.times,
      timezone: plan.timezone,
    },
    selectedAccounts: plan.accounts.length > 0 ? { [VICEVOX.id]: plan.accounts } : {},
    settings,
    ownerType: plan.ownerType,
    // Every field named, `null` included, because `PATCH` replaces this object as a whole and an
    // omitted key leaves the stored one standing. A form that sent the sparse shape could not take
    // an answer back: the editor would show "not stated" and the run would go on declaring what it
    // was told last time.
    declarations: declarationsReplacement(plan.declarations, ruleNetworks(plan.accounts, accounts)),
  };
  if (plan.ownerType === 'influencer' && plan.influencerId) body.influencerId = plan.influencerId;
  return body;
}

/**
 * What the API would reject, checked here first, plus: a run needs a target and cannot start in
 * the past.
 *
 * `madeForKids` is required at save time although only launch refuses it: the run freezes once
 * generated, so a draft saved without it could only be cancelled.
 */
function problemsIn(plan: Plan, accounts: readonly Account[]): Record<string, string> {
  const found: Record<string, string> = {};
  if (!plan.name.trim()) found.name = 'Give the run a name. It is how it is listed here and in the ledger.';
  if (!plan.startDate) found.startDate = 'Pick the first day of the run.';
  else if (plan.startDate < todayInZone(plan.timezone)) {
    found.startDate = 'Start on a day that has not passed in the zone below.';
  }
  if (plan.times.some((time) => !time)) found.times = 'Every slot needs a time.';
  if (!isValidTimeZone(plan.timezone)) found.timezone = 'Pick a zone this browser knows.';
  if (accounts.length === 0) {
    found.accounts = 'Connect a ViceVox account first. A run needs somewhere to publish.';
  } else if (plan.accounts.length === 0) {
    found.accounts = 'Pick at least one account. A run with no target has nowhere to publish.';
  }
  if (plan.ownerType === 'influencer' && !plan.influencerId) {
    found.influencerId = 'Pick the influencer whose accounts this run publishes from.';
  }
  /*
    Every declaration refusal, from `lib/declarations.ts`. `madeForKids` because launch refuses it;
    the synthetic-media answers because the run's posts are created later with nobody to ask.
  */
  Object.assign(found, declarationProblems(plan.declarations, ruleNetworks(plan.accounts, accounts)));
  return found;
}

/** The workspace's ViceVox accounts. */
async function readAccounts(workspaceId: string | null, signal: AbortSignal): Promise<readonly Account[]> {
  const data = await apiRequest<unknown>('GET', withWorkspace(`${API_V1}/accounts`, workspaceId), { signal });
  return rows(data).map(parseAccount).filter((row): row is Account => row !== null);
}

/**
 * Connected accounts and influencers, loaded together so the form does not shift.
 */
function useSources(workspaceId: string | null) {
  return useLoad<{ readonly accounts: readonly Account[]; readonly influencers: readonly Influencer[] }>(
    async (signal) => {
      const [accounts, influencerData] = await Promise.all([
        readAccounts(workspaceId, signal),
        apiRequest<unknown>(
          'GET',
          withWorkspace(`${API_V1}/influencers${qs({ page: 1, limit: 100 })}`, workspaceId),
          { signal },
        ),
      ]);
      return {
        accounts,
        influencers: rows(influencerData).map(parseInfluencer).filter((row): row is Influencer => row !== null),
      };
    },
    [workspaceId],
  );
}

/**
 * The plan form, shared by create and by editing a draft (`PATCH` only works on drafts).
 */
function PlanFields({
  plan,
  setPlan,
  accounts,
  influencers,
  problems,
  disabled,
}: {
  readonly plan: Plan;
  readonly setPlan: (next: Plan) => void;
  readonly accounts: readonly Account[];
  readonly influencers: readonly Influencer[];
  readonly problems: Record<string, string>;
  readonly disabled: boolean;
}) {
  const ids = useId();
  const zones = useMemo(knownTimeZones, []);
  const posts = plan.postsPerDay * plan.days;
  const chosen = plan.accounts;
  const platforms = ruleNetworks(plan.accounts, accounts);
  const studio = plan.formats.filter(usesPlan);

  const setPerDay = (value: number) => {
    const next = Math.min(MAX_POSTS_PER_DAY, Math.max(1, value));
    const times = [...plan.times];
    while (times.length < next) times.push(TIME_LADDER[times.length] ?? '12:00');
    times.length = next;
    setPlan({ ...plan, postsPerDay: next, times });
  };

  const toggleAccount = (id: string) => {
    const current = plan.accounts;
    setPlan({
      ...plan,
      accounts: current.includes(id) ? current.filter((value) => value !== id) : [...current, id],
    });
  };

  return (
    <div className="lt-plan">
      <div className="lt-field">
        <label htmlFor={`${ids}-name`}>Name</label>
        <input
          id={`${ids}-name`}
          className="lt-input"
          value={plan.name}
          maxLength={120}
          disabled={disabled}
          placeholder="September daily"
          aria-invalid={problems.name ? true : undefined}
          aria-describedby={problems.name ? `${ids}-name-msg` : undefined}
          onChange={(event) => setPlan({ ...plan, name: event.target.value })}
        />
        {problems.name && (
          <p className="lt-field-msg" id={`${ids}-name-msg`}>
            {problems.name}
          </p>
        )}
      </div>

      <fieldset className="lt-fieldset">
        <legend>Cadence</legend>

        <div className="lt-plan-grid">
          <div className="lt-field">
            <label htmlFor={`${ids}-per-day`}>Posts a day</label>
            <input
              id={`${ids}-per-day`}
              className="lt-input lt-num"
              type="number"
              inputMode="numeric"
              min={1}
              max={MAX_POSTS_PER_DAY}
              value={plan.postsPerDay}
              disabled={disabled}
              onChange={(event) => setPerDay(Number.parseInt(event.target.value, 10) || 1)}
            />
          </div>

          <div className="lt-field">
            <label htmlFor={`${ids}-days`}>For how many days</label>
            <input
              id={`${ids}-days`}
              className="lt-input lt-num"
              type="number"
              inputMode="numeric"
              min={1}
              max={MAX_DAYS}
              value={plan.days}
              disabled={disabled}
              onChange={(event) =>
                setPlan({
                  ...plan,
                  days: Math.min(MAX_DAYS, Math.max(1, Number.parseInt(event.target.value, 10) || 1)),
                })
              }
            />
          </div>

          <div className="lt-field">
            <label htmlFor={`${ids}-start`}>First day</label>
            <input
              id={`${ids}-start`}
              className="lt-input"
              type="date"
              value={plan.startDate}
              min={todayInZone(plan.timezone)}
              disabled={disabled}
              aria-invalid={problems.startDate ? true : undefined}
              aria-describedby={problems.startDate ? `${ids}-start-msg` : undefined}
              onChange={(event) => setPlan({ ...plan, startDate: event.target.value })}
            />
            {problems.startDate && (
              <p className="lt-field-msg" id={`${ids}-start-msg`}>
                {problems.startDate}
              </p>
            )}
          </div>

          <div className="lt-field">
            <label htmlFor={`${ids}-zone`}>Timezone</label>
            <select
              id={`${ids}-zone`}
              className="lt-select"
              value={plan.timezone}
              disabled={disabled}
              aria-invalid={problems.timezone ? true : undefined}
              aria-describedby={
                problems.timezone ? `${ids}-zone-msg` : `${ids}-zone-hint`
              }
              onChange={(event) => setPlan({ ...plan, timezone: event.target.value })}
            >
              {zones.includes(plan.timezone) ? null : <option value={plan.timezone}>{plan.timezone}</option>}
              {zones.map((zone) => (
                <option key={zone} value={zone}>
                  {zone}
                </option>
              ))}
            </select>
            {/* This message existed as a `problems.timezone` string and was drawn nowhere. The
                field turned red and said nothing, to anybody: it is reachable whenever a saved
                automation carries a zone this browser's `Intl` does not know, which is a machine
                the customer did not create the automation on. */}
            {problems.timezone ? (
              <p className="lt-field-msg" id={`${ids}-zone-msg`}>
                {problems.timezone}
              </p>
            ) : (
              <p className="lt-field-hint lt-faint" id={`${ids}-zone-hint`}>
                Every time below is read in this zone, including across a clock change.
              </p>
            )}
          </div>
        </div>

        <div className="lt-field">
          <span className="lt-plan-label" id={`${ids}-times`}>
            Times
          </span>
          <ul className="lt-plan-times" aria-labelledby={`${ids}-times`}>
            {plan.times.map((time, index) => (
              <li key={index}>
                <label className="lt-sr-only" htmlFor={`${ids}-time-${index}`}>
                  Slot {index + 1} of {plan.postsPerDay}
                </label>
                <input
                  id={`${ids}-time-${index}`}
                  className="lt-input lt-num"
                  type="time"
                  value={time}
                  disabled={disabled}
                  onChange={(event) => {
                    const times = [...plan.times];
                    times[index] = event.target.value;
                    setPlan({ ...plan, times });
                  }}
                />
              </li>
            ))}
          </ul>
          {problems.times && <p className="lt-field-msg">{problems.times}</p>}
        </div>

        <p className="lt-plan-total" role="status">
          <strong>
            <span className="lt-num">{int(posts)}</span> posts
          </strong>{' '}
          : <span className="lt-num">{plan.postsPerDay}</span> a day for{' '}
          <span className="lt-num">{plan.days}</span> days from {plan.startDate ? plainDate(plan.startDate) : 'a day you have not picked'}{' '}
          at {plan.times.join(', ') || 'no time yet'} <span className="lt-faint">{plan.timezone}</span>
        </p>
      </fieldset>

      <fieldset className="lt-fieldset">
        <legend>Publishes as</legend>

        <div className="lt-radio-row">
          <label className="lt-check">
            <input
              type="radio"
              name={`${ids}-owner`}
              checked={plan.ownerType === 'brand'}
              disabled={disabled}
              onChange={() => setPlan({ ...plan, ownerType: 'brand', influencerId: '' })}
            />
            <span>Your brand</span>
          </label>
          <label className="lt-check">
            <input
              type="radio"
              name={`${ids}-owner`}
              checked={plan.ownerType === 'influencer'}
              disabled={disabled}
              onChange={() => setPlan({ ...plan, ownerType: 'influencer' })}
            />
            <span>An AI influencer</span>
          </label>
        </div>

        {plan.ownerType === 'influencer' && (
          <div className="lt-field">
            <label htmlFor={`${ids}-influencer`}>Influencer</label>
            <select
              id={`${ids}-influencer`}
              className="lt-select"
              value={plan.influencerId}
              disabled={disabled || influencers.length === 0}
              aria-invalid={problems.influencerId ? true : undefined}
              /* Both the unavailable and the invalid reasons are attached to this control. */
              aria-describedby={`${ids}-influencer-hint${
                problems.influencerId ? ` ${ids}-influencer-msg` : ''
              }`}
              onChange={(event) => setPlan({ ...plan, influencerId: event.target.value })}
            >
              <option value="">Pick an influencer</option>
              {influencers.map((influencer) => (
                <option key={influencer.id} value={influencer.id}>
                  {influencer.name}
                  {influencer.niche ? ` · ${influencer.niche}` : ''}
                </option>
              ))}
            </select>
            {influencers.length === 0 ? (
              <p className="lt-field-hint lt-faint" id={`${ids}-influencer-hint`}>
                No influencers yet. <a href="/app/influencers">Create one</a>, then come back.
              </p>
            ) : (
              <p className="lt-field-hint lt-faint" id={`${ids}-influencer-hint`}>
                Scripts are written in that character&rsquo;s voice and published from the accounts it owns.
              </p>
            )}
            {problems.influencerId && (
              <p className="lt-field-msg" id={`${ids}-influencer-msg`}>
                {problems.influencerId}
              </p>
            )}
          </div>
        )}
      </fieldset>

      <fieldset className="lt-fieldset">
        <legend>Accounts</legend>

        {accounts.length === 0 ? (
          <p className="lt-note">
            No connected accounts. Looptake posts through ViceVox, so a run needs at least one
            ViceVox account in this workspace before it has anywhere to post.{' '}
            <a href="/app/accounts">Add one</a>, then come back.
          </p>
        ) : (
          <>
            <ul className="lt-account-list">
              {accounts.map((account) => (
                <li key={account.id}>
                  <label className="lt-check">
                    <input
                      type="checkbox"
                      checked={plan.accounts.includes(account.id)}
                      disabled={disabled}
                      onChange={() => toggleAccount(account.id)}
                    />
                    <span className="lt-check-body">
                      <span>
                        {account.network && <PlatformIcon platform={account.network} />}
                        {account.handle}
                      </span>
                      <span className="lt-label lt-faint">
                        {account.network ? socialPlatformName(account.network) : account.displayName ?? VICEVOX.name}
                        {account.status !== 'connected' ? ' · not connected' : ''}
                      </span>
                    </span>
                  </label>
                </li>
              ))}
            </ul>
            <p className="lt-label lt-faint" role="status">
              <span className="lt-num">{chosen.length}</span> of{' '}
              <span className="lt-num">{accounts.length}</span> selected. Every post in the run goes
              to all of them.
            </p>
          </>
        )}
        {problems.accounts && <p className="lt-field-msg">{problems.accounts}</p>}
      </fieldset>

      {/* Its own fieldset, next to the accounts that decide which questions are asked, because a
          declaration is not a setting on the run: it is a statement the network asks of the
          person whose account publishes. It is asked here and not at launch because the plan is
          frozen once the batch is written, and launch is the call that refuses. */}
      <fieldset className="lt-fieldset">
        <legend>What the run declares</legend>
        <p className="lt-label lt-faint">
          Every post this run schedules carries these. The slots are created weeks later by a
          background job with nobody to ask, so they are stated once, now, and a run that needs an
          answer it does not have is refused at launch rather than at each post.
        </p>
        <DeclarationFields
          state={plan.declarations}
          setState={(next) => setPlan({ ...plan, declarations: next })}
          chosen={platforms}
          idPrefix={`${ids}-decl`}
          disabled={disabled}
          problem={problems.declarations ?? null}
          aiProblem={problems.aiGenerated ?? null}
          syntheticProblem={problems.containsSyntheticMedia ?? null}
        />
      </fieldset>

      <fieldset className="lt-fieldset">
        <legend>What the run writes</legend>

        <div className="lt-field">
          <label htmlFor={`${ids}-prompt`}>Steer (optional)</label>
          <textarea
            id={`${ids}-prompt`}
            className="lt-input"
            rows={3}
            maxLength={600}
            value={plan.prompt}
            disabled={disabled}
            placeholder="A launch, a season, an objection you keep hearing."
            onChange={(event) => setPlan({ ...plan, prompt: event.target.value })}
          />
          <p className="lt-field-hint lt-faint">
            Left empty, every post is written from the brand context Looptake derived from your website.
          </p>
        </div>

        <label className="lt-check">
          <input
            type="checkbox"
            checked={plan.mentionBusiness}
            disabled={disabled}
            onChange={(event) => setPlan({ ...plan, mentionBusiness: event.target.checked })}
          />
          <span className="lt-check-body">
            <span>Name the brand in the script</span>
            <span className="lt-label lt-faint">Turn it off for posts meant to read as editorial.</span>
          </span>
        </label>

        <details className="lt-details">
          <summary>
            Format mix{' '}
            <span className="lt-faint">
              {plan.formats.length === 0 ? 'every format' : `${plan.formats.length} chosen`}
            </span>
          </summary>
          <p className="lt-label lt-faint">
            Leave every box clear and Looptake picks the mix from the brand context. Turbo formats
            render from a deck with no AI media; studio formats generate media and use the plan
            when they render.
          </p>
          <ul className="lt-account-list">
            {FORMATS.map((format) => (
              <li key={format.id}>
                <label className="lt-check">
                  <input
                    type="checkbox"
                    checked={plan.formats.includes(format.id)}
                    disabled={disabled}
                    onChange={() =>
                      setPlan({
                        ...plan,
                        formats: plan.formats.includes(format.id)
                          ? plan.formats.filter((value) => value !== format.id)
                          : [...plan.formats, format.id],
                      })
                    }
                  />
                  <span className="lt-check-body">
                    <span>{format.name}</span>
                    <span className="lt-label lt-faint">
                      {format.tier === 'turbo' ? (
                        'Turbo · no AI media'
                      ) : (
                        'Studio · uses the plan on each render'
                      )}
                    </span>
                  </span>
                </label>
              </li>
            ))}
          </ul>
        </details>

        {studio.length > 0 && (
          <p className="lt-cost">
            <span>
              <strong>This mix uses the plan.</strong> <span className="lt-num">{studio.length}</span>{' '}
              of the formats you picked are studio formats, so a run of{' '}
              <span className="lt-num">{int(posts)}</span> drawing only on those would use up to:{' '}
              <ShareNote items={[{ model: 'studio_render', tier: '*', usd: posts * unitUsd('studio_render') }]} />. Writing
              the batch uses a little more.
            </span>
          </p>
        )}
      </fieldset>
    </div>
  );
}

// ─────────────────────────────── create ───────────────────────────────

function RunCreate({
  headingRef,
  workspaceId,
  onCancel,
  onCreated,
}: {
  readonly headingRef: RefObject<HTMLHeadingElement | null>;
  readonly workspaceId: string | null;
  readonly onCancel: () => void;
  readonly onCreated: (id: string) => void;
}) {
  const [plan, setPlan] = useState<Plan>(emptyPlan);
  const [problems, setProblems] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const sources = useSources(workspaceId);
  const errorRef = useRef<HTMLParagraphElement>(null);

  const accounts = sources.data?.accounts ?? [];
  const influencers = sources.data?.influencers ?? [];

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const found = problemsIn(plan, accounts);
    setProblems(found);
    if (Object.keys(found).length > 0) return;

    setError(null);
    setBusy(true);
    try {
      const created = await apiRequest<unknown>('POST', `${API_V1}/automations`, { body: planBody(plan, accounts) });
      const id = str(created, 'id');
      if (id) {
        onCreated(id);
        return;
      }
      setBusy(false);
      setError(new Error('The run was created but came back without an id.'));
    } catch (cause) {
      setError(cause);
      setBusy(false);
      queueMicrotask(() => errorRef.current?.focus());
    }
  }

  return (
    <>
      <header className="lt-screen-head">
        <div>
          <p className="lt-label">
            <button type="button" className="lt-back" onClick={onCancel}>
              All runs
            </button>
          </p>
          <h1 ref={headingRef} tabIndex={-1}>
            New automation
          </h1>
          <p>
            This creates a draft. Nothing is written until you generate the posts, and nothing
            publishes until you launch them.
            {workspaceId !== null &&
              ' This endpoint takes no workspace field, so the run lands in your default workspace.'}
          </p>
        </div>
      </header>

      {sources.data === null && sources.pending ? (
        <Loading label="Reading your accounts and influencers." rows={4} />
      ) : sources.error ? (
        <Failed error={sources.error} onRetry={sources.reload} title="Your accounts did not load." />
      ) : (
        <form className="lt-panel" onSubmit={submit} noValidate>
          {error !== null && (
            <p className="lt-error lt-form-error" role="alert" tabIndex={-1} ref={errorRef}>
              {apiErrorMessage(error)}
            </p>
          )}

          <PlanFields
            plan={plan}
            setPlan={setPlan}
            accounts={accounts}
            influencers={influencers}
            problems={problems}
            disabled={busy}
          />

          <div className="lt-cluster lt-plan-actions">
            <button type="submit" className="lt-btn lt-btn-primary" aria-busy={busy} disabled={busy}>
              {busy ? 'Creating the draft' : 'Create draft'}
            </button>
            <button type="button" className="lt-btn lt-btn-quiet" onClick={onCancel} disabled={busy}>
              Cancel
            </button>
            <p className="lt-label lt-faint">Creating a draft costs nothing and publishes nothing.</p>
          </div>
        </form>
      )}
    </>
  );
}

// ─────────────────────────────── detail ───────────────────────────────

type Ask =
  | null
  | { readonly kind: 'launch' }
  | { readonly kind: 'pause' }
  | { readonly kind: 'resume' }
  | { readonly kind: 'cancel' }
  | { readonly kind: 'extend'; readonly days: number }
  | { readonly kind: 'remove'; readonly ids: readonly string[] };

function RunDetail({
  id,
  headingRef,
  workspaceId,
  onBack,
}: {
  readonly id: string;
  readonly headingRef: RefObject<HTMLHeadingElement | null>;
  readonly workspaceId: string | null;
  readonly onBack: () => void;
}) {
  const run = useLoad<Automation | null>(
    (signal) =>
      apiRequest<unknown>('GET', `${API_V1}/automations/${encodeURIComponent(id)}`, { signal }).then(
        parseAutomation,
      ),
    [id],
  );
  /* The accounts, to name the networks a run publishes to and the declarations they take. */
  const accounts = useLoad<readonly Account[]>((signal) => readAccounts(workspaceId, signal), [workspaceId]);

  const automation = run.data;
  const status = automation?.status ?? null;
  const zone = automation?.cadence.timezone ?? 'UTC';
  const showsBatch =
    status === 'review' ||
    status === 'launched' ||
    status === 'paused' ||
    status === 'completed' ||
    status === 'cancelled';

  const [editing, setEditing] = useState(false);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [ask, setAsk] = useState<Ask>(null);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<unknown>(null);
  const [outcome, setOutcome] = useState<string | null>(null);
  const [extendDays, setExtendDays] = useState(7);
  const [watch, setWatch] = useState(0);
  const [batchNonce, setBatchNonce] = useState(0);
  const outcomeRef = useRef<HTMLParagraphElement>(null);

  /*
    The outcome takes focus when it appears, because the panel holding the button was replaced.
  */
  useEffect(() => {
    if (outcome !== null) outcomeRef.current?.focus();
  }, [outcome]);

  /*
    The batch, read whole. Pagination is not visible to a caller of `lib/api`, so pages are walked
    until one comes back short, with a ceiling.
  */
  const batch = useLoad<readonly PostView[]>(
    async (signal) => {
      if (!showsBatch) return [];
      const collected: PostView[] = [];
      for (let page = 1; page <= MAX_BATCH_PAGES; page += 1) {
        const data = await apiRequest<unknown>(
          'GET',
          `${API_V1}/automations/${encodeURIComponent(id)}/posts${qs({ page, limit: BATCH_PAGE_LIMIT })}`,
          { signal },
        );
        const page_rows = rows(data)
          .map(parsePost)
          .filter((row): row is PostView => row !== null);
        collected.push(...page_rows);
        if (page_rows.length < BATCH_PAGE_LIMIT) break;
      }
      return collected;
    },
    [id, showsBatch, batchNonce],
  );

  const posts = batch.data ?? [];

  /*
    Re-read the run while it is generating. The timer depends only on status and attempt count,
    so it is not re-armed on every answer.
  */
  useEffect(() => {
    if (status !== 'generating') {
      if (watch !== 0) setWatch(0);
      return;
    }
    if (watch >= POLL_MAX_ATTEMPTS) return;
    const timer = setTimeout(() => {
      setWatch((attempt) => attempt + 1);
      run.reload();
    }, POLL_INTERVAL_MS);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status, watch]);

  const removable = useMemo(() => posts.filter(removableHere), [posts]);
  const days = useMemo(() => groupByDay(posts, zone), [posts, zone]);
  const firstAt = useMemo(() => {
    const times = posts
      .map((post) => post.scheduledTime)
      .filter((time): time is string => typeof time === 'string')
      .sort();
    return times[0] ?? null;
  }, [posts]);

  const reloadRun = run.reload;
  const refresh = useCallback(() => {
    reloadRun();
    setBatchNonce((nonce) => nonce + 1);
    setSelected(new Set());
  }, [reloadRun]);

  /** Runs one mutation, then re-reads the run rather than guessing what it did. */
  const act = useCallback(
    async (work: () => Promise<string | null>) => {
      setBusy(true);
      setActionError(null);
      try {
        const said = await work();
        setAsk(null);
        setBusy(false);
        setOutcome(said);
        refresh();
      } catch (error) {
        setActionError(error);
        setBusy(false);
      }
    },
    [refresh],
  );

  const generate = () => {
    setOutcome(null);
    void act(async () => {
      const data = await apiRequest<unknown>('POST', `${API_V1}/automations/${encodeURIComponent(id)}/generate`);
      const slots = num(data, 'slots', 0);
      return slots > 0 ? `Writing ${int(slots)} posts. Nothing publishes from this step.` : null;
    });
  };

  const launch = () =>
    void act(async () => {
      // Idempotent: a retried launch after a timeout must replay rather than schedule the month
      // a second time.
      const data = await apiRequest<unknown>('POST', `${API_V1}/automations/${encodeURIComponent(id)}/launch`, {
        idempotent: true,
      });
      const scheduled = num(data, 'scheduled', 0);
      const first = formatStamp(str(data, 'firstPostAt'), zone);
      return first
        ? `Launched. ${int(scheduled)} posts are scheduled and the first publishes ${first}.`
        : `Launched. ${int(scheduled)} posts are scheduled.`;
    });

  const pauseRun = () =>
    void act(async () => {
      const data = await apiRequest<unknown>('POST', `${API_V1}/automations/${encodeURIComponent(id)}/pause`);
      const held = num(data, 'heldPosts', 0);
      return `Held. ${int(held)} ${held === 1 ? 'post keeps its slot' : 'posts keep their slots'} and nothing publishes until you resume.`;
    });

  const resumeRun = () =>
    void act(async () => {
      const data = await apiRequest<unknown>('POST', `${API_V1}/automations/${encodeURIComponent(id)}/resume`);
      const moved = num(data, 'resumedPosts', 0);
      const first = formatStamp(str(data, 'firstPostAt'), zone);
      // The shift is the sentence worth printing: it is what a person has to check against their
      // own calendar, and it is the difference between this and a cancel.
      const held = heldFor(num(data, 'heldForSeconds', 0));
      return first
        ? `Resumed. ${int(moved)} posts moved ${held} later, and the next publishes ${first}.`
        : `Resumed. ${int(moved)} posts moved ${held} later.`;
    });

  const cancelRun = () =>
    void act(async () => {
      const data = await apiRequest<unknown>('POST', `${API_V1}/automations/${encodeURIComponent(id)}/cancel`);
      const cancelled = num(data, 'cancelledPosts', 0);
      const kept = num(data, 'keptPosts', 0);
      return `Cancelled. ${int(cancelled)} posts were pulled from the schedule${
        kept > 0 ? `, and ${int(kept)} that had already published were left alone` : ''
      }.`;
    });

  const extend = (days_: number) =>
    void act(async () => {
      const data = await apiRequest<unknown>('POST', `${API_V1}/automations/${encodeURIComponent(id)}/extend`, {
        body: { days: days_ },
      });
      const added = num(data, 'addedSlots', 0);
      return `Extended by ${int(days_)} days. ${int(added)} more slots are being written.`;
    });

  const remove = (ids: readonly string[]) =>
    void act(async () => {
      let done = 0;
      for (const postId of ids) {
        try {
          await apiRequest<unknown>('DELETE', `${API_V1}/posts/${encodeURIComponent(postId)}`);
          done += 1;
        } catch (error) {
          return `${int(done)} of ${int(ids.length)} removed. The rest were left alone: ${apiErrorMessage(error)}`;
        }
      }
      return `${int(done)} ${done === 1 ? 'post' : 'posts'} removed from the batch. ${
        done === 1 ? 'That slot stays' : 'Those slots stay'
      } empty.`;
    });

  if (run.data === null && run.pending) {
    return (
      <>
        <header className="lt-screen-head">
          <div>
            <h1 ref={headingRef} tabIndex={-1}>
              Loading the run
            </h1>
          </div>
        </header>
        <Loading label="Reading this automation." rows={4} />
      </>
    );
  }

  if (!automation) {
    return (
      <>
        <header className="lt-screen-head">
          <div>
            <p className="lt-label">
              <button type="button" className="lt-back" onClick={onBack}>
                All runs
              </button>
            </p>
            <h1 ref={headingRef} tabIndex={-1}>
              This run could not be read
            </h1>
          </div>
        </header>
        <Failed error={run.error} onRetry={run.reload} title="The automation did not load." />
      </>
    );
  }

  const word = STATUS_WORD[automation.status];
  const slots = automation.postCount ?? totalSlots(automation.cadence);
  const targets = Object.values(automation.selectedAccounts).flat().length;
  const accountList = accounts.data ?? [];
  const networks = ruleNetworks(runAccountIds(automation), accountList);
  const platforms = networkNames(runAccountIds(automation), accountList)
    .map(socialPlatformName)
    .join(', ');

  return (
    <>
      <header className="lt-screen-head">
        <div>
          <p className="lt-label">
            <button type="button" className="lt-back" onClick={onBack}>
              All runs
            </button>
          </p>
          <h1 ref={headingRef} tabIndex={-1}>
            {automation.name}
          </h1>
          <p>
            <Badge label={word.label} tone={word.tone} />{' '}
            <span className="lt-mono lt-faint">{automation.id}</span>
            <br />
            {word.next}
          </p>
        </div>
      </header>

      {outcome && (
        <p className="lt-note" role="status" tabIndex={-1} ref={outcomeRef}>
          {outcome}
        </p>
      )}

      {actionError !== null && ask === null && (
        <div className="lt-error" role="alert" tabIndex={-1}>
          <p className="lt-error-title">That action did not go through.</p>
          <p>{apiErrorMessage(actionError)}</p>
        </div>
      )}

      <dl className="lt-stats lt-run-stats">
        <div className="lt-stat">
          <dt className="lt-stat-label">Cadence</dt>
          <dd className="lt-stat-value">
            {automation.cadence.postsPerDay}×{automation.cadence.days}
          </dd>
          <dd className="lt-stat-delta">
            {automation.cadence.times.join(', ') || 'no times'} · {automation.cadence.timezone}
          </dd>
        </div>
        <div className="lt-stat">
          <dt className="lt-stat-label">Slots</dt>
          <dd className="lt-stat-value">{int(slots)}</dd>
          <dd className="lt-stat-delta">from {plainDate(automation.cadence.startDate)}</dd>
        </div>
        <div className="lt-stat">
          <dt className="lt-stat-label">Accounts</dt>
          <dd className="lt-stat-value">{int(targets)}</dd>
          <dd className="lt-stat-delta">{platforms || (targets > 0 ? 'through ViceVox' : 'none selected')}</dd>
        </div>
        <div className="lt-stat">
          <dt className="lt-stat-label">Publishes as</dt>
          <dd className="lt-stat-value">{automation.ownerType === 'influencer' ? 'Influencer' : 'Brand'}</dd>
        </div>
        {automation.counts && (
          <>
            <div className="lt-stat">
              <dt className="lt-stat-label">Written</dt>
              <dd className="lt-stat-value">{int(automation.counts.generated ?? 0)}</dd>
            </div>
            <div className="lt-stat">
              <dt className="lt-stat-label">Scheduled</dt>
              <dd className="lt-stat-value">{int(automation.counts.scheduled ?? 0)}</dd>
            </div>
            <div className="lt-stat">
              <dt className="lt-stat-label">Posted</dt>
              <dd className="lt-stat-value">{int(automation.counts.posted ?? 0)}</dd>
            </div>
            <div className="lt-stat">
              <dt className="lt-stat-label">Failed</dt>
              <dd className="lt-stat-value">{int(automation.counts.failed ?? 0)}</dd>
            </div>
          </>
        )}
      </dl>

      {automation.status === 'draft' && (
        <DraftPanel
          run={automation}
          workspaceId={workspaceId}
          editing={editing}
          setEditing={setEditing}
          onSaved={() => {
            setEditing(false);
            setOutcome('The plan is saved. Nothing has been written yet.');
            refresh();
          }}
          onGenerate={generate}
          onDelete={() => setAsk({ kind: 'cancel' })}
          busy={busy}
        />
      )}

      {automation.status === 'generating' && (
        <section className="lt-panel">
          <Working
            label={`Writing one post per slot, ${int(slots)} in all. This screen re-reads the run every ${
              POLL_INTERVAL_MS / 1000
            } seconds and nothing publishes from this step.`}
          />
          {watch >= POLL_MAX_ATTEMPTS && (
            <p className="lt-label lt-faint lt-watch-note">
              Looptake stopped watching after{' '}
              <span className="lt-num">{Math.round((POLL_INTERVAL_MS * POLL_MAX_ATTEMPTS) / 60_000)}</span>{' '}
              minutes. The run may still be writing.{' '}
              <button type="button" className="lt-linkish" onClick={refresh}>
                Read it again
              </button>
              .
            </p>
          )}
        </section>
      )}

      {automation.status === 'review' && (
        <ReviewPanel
          run={automation}
          networks={networks}
          posts={posts}
          days={days}
          removable={removable}
          load={batch}
          selected={selected}
          setSelected={setSelected}
          busy={busy}
          onRemove={(ids) => setAsk({ kind: 'remove', ids })}
          onLaunch={() => setAsk({ kind: 'launch' })}
          onCancelRun={() => setAsk({ kind: 'cancel' })}
        />
      )}

      {(automation.status === 'launched' ||
        automation.status === 'paused' ||
        automation.status === 'completed' ||
        automation.status === 'cancelled') && (
        <LivePanel
          run={automation}
          posts={posts}
          days={days}
          load={batch}
          busy={busy}
          extendDays={extendDays}
          setExtendDays={setExtendDays}
          onExtend={() => setAsk({ kind: 'extend', days: extendDays })}
          onPause={() => setAsk({ kind: 'pause' })}
          onResume={() => setAsk({ kind: 'resume' })}
          onCancelRun={() => setAsk({ kind: 'cancel' })}
          onRemove={(ids) => setAsk({ kind: 'remove', ids })}
        />
      )}

      <Confirm
        open={ask !== null}
        busy={busy}
        error={actionError}
        tone={ask?.kind === 'launch' || ask?.kind === 'resume' ? 'primary' : 'danger'}
        title={
          ask?.kind === 'launch'
            ? `Launch ${automation.name}?`
            : ask?.kind === 'pause'
              ? `Hold ${automation.name}?`
              : ask?.kind === 'resume'
                ? `Resume ${automation.name}?`
                : ask?.kind === 'cancel'
              ? `Cancel ${automation.name}?`
              : ask?.kind === 'extend'
                ? `Add ${ask.days} days to ${automation.name}?`
                : ask?.kind === 'remove'
                  ? `Remove ${ask.ids.length} ${ask.ids.length === 1 ? 'post' : 'posts'}?`
                  : ''
        }
        confirmLabel={
          ask?.kind === 'launch'
            ? `Launch ${int(posts.length || slots)} posts`
            : ask?.kind === 'pause'
              ? 'Hold the run'
              : ask?.kind === 'resume'
                ? 'Resume the run'
                : ask?.kind === 'cancel'
              ? 'Cancel the run'
              : ask?.kind === 'extend'
                ? `Add ${ask.days} days`
                : ask?.kind === 'remove'
                  ? `Remove ${ask.ids.length}`
                  : 'Confirm'
        }
        busyLabel={ask?.kind === 'remove' ? 'Removing' : 'Working'}
        cancelLabel="Not now"
        cost={
          ask?.kind === 'launch' ? (
            <span>
              <strong className="lt-num">{int(posts.length || slots)}</strong> posts to{' '}
              <strong className="lt-num">{int(targets)}</strong>{' '}
              {targets === 1 ? 'account' : 'accounts'}. Publishing is free.
            </span>
          ) : ask?.kind === 'extend' ? (
            <span>
              About <strong className="lt-num">{int(ask.days * automation.cadence.postsPerDay)}</strong>{' '}
              more posts, written free and published automatically.
            </span>
          ) : undefined
        }
        onCancel={() => {
          if (busy) return;
          setAsk(null);
          setActionError(null);
        }}
        onConfirm={() => {
          if (!ask) return;
          if (ask.kind === 'launch') launch();
          if (ask.kind === 'pause') pauseRun();
          if (ask.kind === 'resume') resumeRun();
          if (ask.kind === 'cancel') cancelRun();
          if (ask.kind === 'extend') extend(ask.days);
          if (ask.kind === 'remove') remove(ask.ids);
        }}
      >
        {ask?.kind === 'launch' && (
          <>
            <p>
              This schedules every post in the batch. The first publishes{' '}
              <strong>
                {formatStamp(firstAt, zone) ??
                  `${plainDate(automation.cadence.startDate)} at ${automation.cadence.times[0] ?? '00:00'} ${zone}`}
              </strong>
              , and the last on {plainDate(lastDayOf(automation.cadence))}.
            </p>
            <p>
              They go out under your brand on {platforms || 'the accounts you selected'}. Looptake can
              cancel a post that has not published yet; it cannot take back one that has.
            </p>
            {/* The statements every one of those posts carries, named on the last screen before a
                month of them exists. `POST /posts` would ask per post; this run answers once, and
                the only moment a person sees the answer beside the consequence is here. */}
            {(audienceAnswerDemanded(networks) ||
              syntheticMediaQuestionApplies(networks) ||
              aiLabelNetworks(networks).length > 0 ||
              tiktokDisclosuresApply(networks)) && (
              <p>
                Each one declares:{' '}
                {audienceAnswerDemanded(networks) &&
                  `made for kids, ${statedWord(automation.declarations.madeForKids).toLowerCase()}. `}
                {syntheticMediaQuestionApplies(networks) &&
                  `synthetic or altered media to YouTube, ${statedWord(automation.declarations.containsSyntheticMedia).toLowerCase()}. `}
                {aiLabelNetworks(networks).length > 0 &&
                  `AI-generated to ${aiLabelNetworks(networks).map(socialPlatformName).join(' and ')}, ${statedWord(automation.declarations.aiGenerated).toLowerCase()}. `}
                {tiktokDisclosuresApply(networks) &&
                  `Paid partnership, ${statedWord(automation.declarations.brandedContent).toLowerCase()}; promotes your own business, ${statedWord(automation.declarations.brandOrganic).toLowerCase()}.`}
              </p>
            )}
          </>
        )}
        {ask?.kind === 'pause' && (
          <>
            <p>
              Nothing is cancelled. Every post this run has waiting
              {automation.counts?.scheduled ? `, ${int(automation.counts.scheduled)} of them` : ''}{' '}
              keeps its row and its slot, and each one is held back at the moment it would have
              gone out.
            </p>
            <p>
              Resuming moves them all forward by however long the hold lasted, so the run keeps its
              rhythm and finishes later rather than losing the days you were away.
            </p>
          </>
        )}
        {ask?.kind === 'resume' && (
          <>
            <p>
              Every waiting post moves forward by{' '}
              <strong>{heldSince(automation.pausedAt) ?? 'the length of the hold'}</strong>. The
              same amount for every one of them, so the spacing between them is the one you set.
            </p>
            <p>
              Posts whose slots passed while the run was held are not published now. They go out at
              their new times, in order, starting from the first one.
            </p>
          </>
        )}
        {ask?.kind === 'cancel' && (
          <>
            <p>
              Every post this run scheduled and has not published yet is cancelled
              {automation.counts?.scheduled ? `, ${int(automation.counts.scheduled)} of them` : ''}.
            </p>
            <p>
              Posts that have already published stay up
              {automation.counts?.posted ? ` (${int(automation.counts.posted)} so far)` : ''}, because
              unpublishing is not something Looptake can promise on three platforms.
            </p>
            <p>A cancelled run cannot be restarted. Creating a new one is the way back.</p>
          </>
        )}
        {ask?.kind === 'extend' && (
          <>
            <p>
              This adds <strong className="lt-num">{ask.days}</strong> days after the run&rsquo;s current
              last day and writes the new slots at the same rhythm.
            </p>
            <p>
              The run is already launched, so those posts publish on their own when the schedule
              reaches them. There is no second review step.
            </p>
          </>
        )}
        {ask?.kind === 'remove' && (
          <>
            <p>
              {ask.ids.length === 1 ? 'This post' : `These ${ask.ids.length} posts`} will be cancelled
              and the {ask.ids.length === 1 ? 'slot stays' : 'slots stay'} empty. The rest of the run
              is untouched.
            </p>
            <p>
              This cannot be undone: generate does not re-write a removed slot. They are removed one
              at a time and the first refusal stops the rest.
            </p>
          </>
        )}
      </Confirm>
    </>
  );
}

/** The last calendar day a cadence covers. Plain date arithmetic, read as days rather than hours. */
function lastDayOf(cadence: Cadence): string {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(cadence.startDate)) return cadence.startDate;
  const date = new Date(`${cadence.startDate}T12:00:00Z`);
  date.setUTCDate(date.getUTCDate() + cadence.days - 1);
  return date.toISOString().slice(0, 10);
}

// ─────────────────────────────── panels ───────────────────────────────

function DraftPanel({
  run,
  workspaceId,
  editing,
  setEditing,
  onSaved,
  onGenerate,
  onDelete,
  busy,
}: {
  readonly run: Automation;
  readonly workspaceId: string | null;
  readonly editing: boolean;
  readonly setEditing: (value: boolean) => void;
  readonly onSaved: () => void;
  readonly onGenerate: () => void;
  readonly onDelete: () => void;
  readonly busy: boolean;
}) {
  const [plan, setPlan] = useState<Plan>(() => planOf(run));
  const [problems, setProblems] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const sources = useSources(workspaceId);

  const accounts = sources.data?.accounts ?? [];

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving) return;
    const found = problemsIn(plan, accounts);
    setProblems(found);
    if (Object.keys(found).length > 0) return;
    setError(null);
    setSaving(true);
    try {
      await apiRequest<unknown>('PATCH', `${API_V1}/automations/${encodeURIComponent(run.id)}`, {
        body: planBody(plan, accounts),
      });
      setSaving(false);
      onSaved();
    } catch (cause) {
      setError(cause);
      setSaving(false);
    }
  }

  if (editing) {
    return (
      <form className="lt-panel" onSubmit={save} noValidate>
        <div className="lt-section-head">
          <h2>Change the plan</h2>
          <p className="lt-label lt-faint">Draft only.</p>
        </div>
        <p className="lt-dim lt-panel-lede">
          A draft is the only state a plan can be changed in. Once posts are written, editing the
          cadence would rewrite a schedule someone has already read, so the API refuses it and the
          way forward is to cancel this run and create another.
        </p>

        {error !== null && (
          <p className="lt-error lt-form-error" role="alert">
            {apiErrorMessage(error)}
          </p>
        )}

        {sources.data === null && sources.pending ? (
          <Loading label="Reading your accounts." rows={3} />
        ) : sources.error ? (
          <Failed error={sources.error} onRetry={sources.reload} title="Your accounts did not load." />
        ) : (
          <>
            <PlanFields
              plan={plan}
              setPlan={setPlan}
              accounts={accounts}
              influencers={sources.data?.influencers ?? []}
              problems={problems}
              disabled={saving}
            />
            <div className="lt-cluster lt-plan-actions">
              <button type="submit" className="lt-btn lt-btn-primary" aria-busy={saving} disabled={saving}>
                {saving ? 'Saving' : 'Save the plan'}
              </button>
              <button
                type="button"
                className="lt-btn lt-btn-quiet"
                onClick={() => setEditing(false)}
                disabled={saving}
              >
                Discard changes
              </button>
            </div>
          </>
        )}
      </form>
    );
  }

  return (
    <section className="lt-panel">
      <div className="lt-section-head">
        <h2>Generate the posts</h2>
        <p className="lt-label lt-faint">Free. Publishes nothing.</p>
      </div>
      <p className="lt-dim lt-panel-lede">
        Looptake writes one post per slot, <span className="lt-num">{int(totalSlots(run.cadence))}</span>{' '}
        in all, from your brand context and this run&rsquo;s steer. Writing them uses a little of the plan,
        schedules nothing and publishes nothing. You read the whole batch before anything goes out.
      </p>
      <div className="lt-cluster lt-plan-actions">
        <button type="button" className="lt-btn lt-btn-primary" onClick={onGenerate} disabled={busy} aria-busy={busy}>
          {busy ? 'Starting' : 'Generate the posts'}
        </button>
        <button type="button" className="lt-btn lt-btn-quiet" onClick={() => setEditing(true)} disabled={busy}>
          Change the plan
        </button>
        <button type="button" className="lt-btn lt-btn-ghost" onClick={onDelete} disabled={busy}>
          Cancel this draft
        </button>
      </div>
    </section>
  );
}

interface DayGroup {
  readonly key: string;
  readonly label: string;
  readonly posts: readonly PostView[];
}

/** Groups the batch by the local day it publishes on, in the run's own zone. */
function groupByDay(posts: readonly PostView[], zone: string): readonly DayGroup[] {
  const groups = new Map<string, PostView[]>();
  for (const post of posts) {
    const key = post.scheduledTime ? (dayKeyIn(post.scheduledTime, zone) ?? 'unscheduled') : 'unscheduled';
    const bucket = groups.get(key);
    if (bucket) bucket.push(post);
    else groups.set(key, [post]);
  }
  return [...groups.entries()]
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, group]) => ({
      key,
      label: key === 'unscheduled' ? 'No time yet' : (formatDayLabel(group[0].scheduledTime, zone) ?? key),
      posts: [...group].sort((a, b) => (a.scheduledTime ?? '').localeCompare(b.scheduledTime ?? '')),
    }));
}

/** `2026-09-01` in a named zone. The key a day group is built on. */
function dayKeyIn(iso: string, zone: string): string | null {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  try {
    return new Intl.DateTimeFormat('en-CA', {
      timeZone: zone,
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
    }).format(date);
  } catch {
    return date.toISOString().slice(0, 10);
  }
}

function ReviewPanel({
  run,
  networks,
  posts,
  days,
  removable,
  load,
  selected,
  setSelected,
  busy,
  onRemove,
  onLaunch,
  onCancelRun,
}: {
  readonly run: Automation;
  /** The networks of the run's accounts with their own rules, which decide its declarations. */
  readonly networks: readonly NetworkId[];
  readonly posts: readonly PostView[];
  readonly days: readonly DayGroup[];
  readonly removable: readonly PostView[];
  readonly load: Loaded<readonly PostView[]>;
  readonly selected: ReadonlySet<string>;
  readonly setSelected: (next: ReadonlySet<string>) => void;
  readonly busy: boolean;
  readonly onRemove: (ids: readonly string[]) => void;
  readonly onLaunch: () => void;
  readonly onCancelRun: () => void;
}) {
  const zone = run.cadence.timezone;
  const allSelected = removable.length > 0 && removable.every((post) => selected.has(post.id));
  /*
    Whether launch will be refused for missing declarations. The button stays enabled (the server
    owns the rule); the note says the run cannot be fixed in place.
  */
  const cannotLaunch = missingDeclaration(run.declarations, networks);

  return (
    <section className="lt-panel" aria-labelledby="lt-review-heading">
      <div className="lt-section-head">
        <h2 id="lt-review-heading">The batch</h2>
        <button type="button" className="lt-btn lt-btn-primary" onClick={onLaunch} disabled={busy || posts.length === 0}>
          Launch {posts.length > 0 ? `${int(posts.length)} posts` : 'the run'}
        </button>
      </div>

      {cannotLaunch && (
        <div className="lt-error" role="alert">
          <p className="lt-error-title">Launching this run will be refused.</p>
          <p>{cannotLaunch}</p>
          <p>
            A plan can only be changed while the run is a draft, so the answer cannot be added from
            this screen. Cancel this run and create another that states it before the posts are
            written.
          </p>
        </div>
      )}

      <p className="lt-dim lt-panel-lede">
        Every post this run will publish, in the order it goes out. Read it here: after launch the
        schedule is live, and a post that has published cannot be taken back from this screen.
      </p>
      <p className="lt-label lt-faint lt-panel-lede">
        Captions are written when the batch is generated and cannot be rewritten in place. Remove a
        slot you do not want, or cancel the run and create a new one with a different steer.
      </p>

      {load.data === null && load.pending ? (
        <Loading label="Reading the batch." rows={8} height="4.5rem" />
      ) : load.error ? (
        <Failed error={load.error} onRetry={load.reload} title="The batch did not load." />
      ) : posts.length === 0 ? (
        <Empty
          title="The batch is empty"
          action={
            <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={load.reload}>
              Read it again
            </button>
          }
        >
          The run is in review but no posts came back for it. Read it again; if it stays empty,
          cancel the run and create a new one.
        </Empty>
      ) : (
        <>
          <div className="lt-review-bar">
            <label className="lt-check lt-check-inline">
              <input
                type="checkbox"
                checked={allSelected}
                disabled={busy || removable.length === 0}
                onChange={() => setSelected(allSelected ? new Set() : new Set(removable.map((post) => post.id)))}
              />
              <span>Select every post</span>
            </label>
            <p className="lt-label lt-faint" role="status">
              <span className="lt-num">{int(selected.size)}</span> of{' '}
              <span className="lt-num">{int(posts.length)}</span> selected, across{' '}
              <span className="lt-num">{int(days.length)}</span> days
            </p>
            <button
              type="button"
              className="lt-btn lt-btn-quiet lt-btn-sm"
              onClick={() => onRemove([...selected])}
              disabled={busy || selected.size === 0}
            >
              Remove selected
            </button>
          </div>

          <ol className="lt-days">
            {days.map((day) => (
              <li key={day.key}>
                <h3 className="lt-day-head">
                  <span>{day.label}</span>
                  <span className="lt-label lt-faint">
                    <span className="lt-num">{day.posts.length}</span>{' '}
                    {day.posts.length === 1 ? 'post' : 'posts'}
                  </span>
                </h3>
                <ul className="lt-rows">
                  {day.posts.map((post) => (
                    <PostRow
                      key={post.id}
                      post={post}
                      zone={zone}
                      selectable
                      selected={selected.has(post.id)}
                      onToggle={() => {
                        const next = new Set(selected);
                        if (next.has(post.id)) next.delete(post.id);
                        else next.add(post.id);
                        setSelected(next);
                      }}
                      onRemove={() => onRemove([post.id])}
                      busy={busy}
                    />
                  ))}
                </ul>
              </li>
            ))}
          </ol>

          <div className="lt-cluster lt-review-foot">
            <button type="button" className="lt-btn lt-btn-primary" onClick={onLaunch} disabled={busy}>
              Launch {int(posts.length)} posts
            </button>
            <button type="button" className="lt-btn lt-btn-ghost" onClick={onCancelRun} disabled={busy}>
              Cancel the run
            </button>
          </div>
        </>
      )}
    </section>
  );
}

function LivePanel({
  run,
  posts,
  days,
  load,
  busy,
  extendDays,
  setExtendDays,
  onExtend,
  onPause,
  onResume,
  onCancelRun,
  onRemove,
}: {
  readonly run: Automation;
  readonly posts: readonly PostView[];
  readonly days: readonly DayGroup[];
  readonly load: Loaded<readonly PostView[]>;
  readonly busy: boolean;
  readonly extendDays: number;
  readonly setExtendDays: (value: number) => void;
  readonly onExtend: () => void;
  readonly onPause: () => void;
  readonly onResume: () => void;
  readonly onCancelRun: () => void;
  readonly onRemove: (ids: readonly string[]) => void;
}) {
  const ids = useId();
  const live = run.status === 'launched';
  const held = run.status === 'paused';
  // A run that is running or held is a run somebody can still act on; the two differ in *which*
  // actions, which is the API's own answer — `extend` is a 409 on a held run, and stopping is
  // legal from both.
  const actionable = live || held;

  return (
    <section className="lt-panel" aria-labelledby="lt-live-heading">
      <div className="lt-section-head">
        <h2 id="lt-live-heading">
          {live ? 'The schedule' : held ? 'The schedule, held' : 'What this run produced'}
        </h2>
        {actionable && (
          <div className="lt-run-actions">
            {/* The accent is on the action that moves the run forward, which is `Resume` while it
                is held and nothing while it is running: extending is a choice, not the next step. */}
            {held ? (
              <button type="button" className="lt-btn lt-btn-primary lt-btn-sm" onClick={onResume} disabled={busy}>
                Resume
              </button>
            ) : (
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={onPause} disabled={busy}>
                Hold the run
              </button>
            )}
            <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={onCancelRun} disabled={busy}>
              Cancel the run
            </button>
          </div>
        )}
      </div>

      {held && (
        <p className="lt-panel-lede">
          Held{heldSince(run.pausedAt) ? ` for ${heldSince(run.pausedAt)}` : ''}. Nothing is
          publishing and nothing was cancelled. The times below are the ones these posts still
          hold, and resuming moves every one of them forward by the length of the hold.
        </p>
      )}

      {live && (
        <div className="lt-extend">
          <div className="lt-field">
            <label htmlFor={`${ids}-days`}>Extend by days</label>
            <div className="lt-extend-row">
              <input
                id={`${ids}-days`}
                className="lt-input lt-num"
                type="number"
                inputMode="numeric"
                min={1}
                max={MAX_DAYS}
                value={extendDays}
                disabled={busy}
                onChange={(event) =>
                  setExtendDays(Math.min(MAX_DAYS, Math.max(1, Number.parseInt(event.target.value, 10) || 1)))
                }
              />
              <button type="button" className="lt-btn lt-btn-quiet" onClick={onExtend} disabled={busy}>
                Add days
              </button>
            </div>
            <p className="lt-field-hint lt-faint">
              About <span className="lt-num">{int(extendDays * run.cadence.postsPerDay)}</span> more
              posts at the same rhythm. They publish on their own; there is no second review.
            </p>
          </div>
        </div>
      )}

      {load.data === null && load.pending ? (
        <Loading label="Reading the schedule." rows={6} height="4.5rem" />
      ) : load.error ? (
        <Failed error={load.error} onRetry={load.reload} title="The schedule did not load." />
      ) : posts.length === 0 ? (
        <Empty
          title="No posts on this run"
          action={
            <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={load.reload}>
              Read it again
            </button>
          }
        >
          Nothing came back for this automation. If it was cancelled before it generated, that is
          what you would expect to see here.
        </Empty>
      ) : (
        <ol className="lt-days">
          {days.map((day) => (
            <li key={day.key}>
              <h3 className="lt-day-head">
                <span>{day.label}</span>
                <span className="lt-label lt-faint">
                  <span className="lt-num">{day.posts.length}</span>{' '}
                  {day.posts.length === 1 ? 'post' : 'posts'}
                </span>
              </h3>
              <ul className="lt-rows">
                {day.posts.map((post) => (
                  <PostRow
                    key={post.id}
                    post={post}
                    zone={run.cadence.timezone}
                    selectable={false}
                    selected={false}
                    onToggle={() => undefined}
                    onRemove={() => onRemove([post.id])}
                    busy={busy}
                  />
                ))}
              </ul>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

/**
 * One post in the batch: native controls in DOM order, no custom key handling. The disclosure
 * reads `GET /posts/{id}` the first time it opens.
 */
function PostRow({
  post,
  zone,
  selectable,
  selected,
  onToggle,
  onRemove,
  busy,
}: {
  readonly post: PostView;
  readonly zone: string;
  readonly selectable: boolean;
  readonly selected: boolean;
  readonly onToggle: () => void;
  readonly onRemove: () => void;
  readonly busy: boolean;
}) {
  const [detail, setDetail] = useState<PostView | null>(null);
  const [detailError, setDetailError] = useState<unknown>(null);
  const [detailPending, setDetailPending] = useState(false);

  const time = formatClock(post.scheduledTime, zone);
  const word = postStatusWord(post.status);

  /* The reason a Remove cannot act, in the shared words for that state. */
  const blocked = cancelBlockedReason(post);
  const canRemove = removableHere(post);

  const open = useCallback(async () => {
    if (detail !== null || detailPending) return;
    setDetailPending(true);
    setDetailError(null);
    try {
      const data = await apiRequest<unknown>('GET', `${API_V1}/posts/${encodeURIComponent(post.id)}`);
      setDetail(parsePost(data));
    } catch (error) {
      setDetailError(error);
    } finally {
      setDetailPending(false);
    }
  }, [detail, detailPending, post.id]);

  return (
    <li className={post.status === 'failed' ? 'lt-row lt-row-alert lt-post' : 'lt-row lt-post'}>
      <div className="lt-row-main">
        <div className="lt-row-title">
          {selectable && (
            <label className="lt-post-check">
              <input type="checkbox" checked={selected} disabled={busy || !canRemove} onChange={onToggle} />
              <span className="lt-sr-only">
                Select the post at {time ?? 'no time'}: {post.caption ?? post.id}
              </span>
            </label>
          )}
          <span className="lt-num lt-post-time">{time ?? '--:--'}</span>
          <span className="lt-post-caption">{post.caption ?? 'No caption came back for this slot.'}</span>
        </div>
        <p className="lt-row-meta">
          <span>{formatName(post.format)}</span>
          <span className="lt-mono">{post.id}</span>
          <Badge label={word.label} tone={word.tone} />
        </p>

        <details
          className="lt-post-details"
          onToggle={(event) => {
            if ((event.currentTarget as HTMLDetailsElement).open) void open();
          }}
        >
          <summary>Read it in full</summary>
          {detailPending && (
            <p className="lt-label lt-faint" role="status">
              Reading this post.
            </p>
          )}
          {detailError !== null && (
            <div className="lt-error" role="alert">
              <p>{apiErrorMessage(detailError)}</p>
            </div>
          )}
          {detail && (
            <div className="lt-post-full">
              <p>{detail.caption ?? post.caption ?? 'This post has no caption.'}</p>
              {detail.hashtags.length > 0 && <p className="lt-mono lt-faint">{detail.hashtags.join(' ')}</p>}
              {detail.targets.length > 0 && (
                <ul className="lt-chips">
                  {detail.targets.map((target, index) => (
                    <li className="lt-chip" key={`${target.accountId ?? index}`}>
                      {target.accountHandle ? `${target.accountHandle} on ${target.networkName}` : target.networkName} · {postStatusWord(target.status).label}
                      {target.error ? ` · ${target.error}` : ''}
                    </li>
                  ))}
                </ul>
              )}
              <p className="lt-label lt-faint">{formatStamp(post.scheduledTime, zone) ?? 'No scheduled time.'}</p>
            </div>
          )}
        </details>
      </div>

      <div className="lt-row-actions">
        <button
          type="button"
          className="lt-btn lt-btn-quiet lt-btn-sm"
          onClick={onRemove}
          disabled={busy || !canRemove}
          aria-label={`Remove the post at ${time ?? 'no time'}`}
        >
          Remove
        </button>
        {!canRemove && blocked && <span className="lt-label lt-faint lt-row-why">{blocked}</span>}
      </div>
    </li>
  );
}
