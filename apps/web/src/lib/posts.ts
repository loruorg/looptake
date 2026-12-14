/**
 * Posts, as the scheduling screens read them: status words, times in the workspace zone, a
 * tolerant payload reader and the polling rule, shared by the calendar, list and composer.
 *
 * A status is a word before it is a colour (`tone` only tints the label, WCAG 1.4.1), and a
 * missing field is not a crash: `parsePost` reads thin and full payloads alike.
 */
import { API_V1, apiRequest, field } from './api';
import { readApproval } from './approvals';
import type { ApprovalReading } from './approvals';
import { readPerPlatform } from './perPlatform';
import type { CopyDraft } from './perPlatform';
import { parseDeclarations, NOTHING_STATED } from './declarations';
import type { DeclarationState } from './declarations';
import { noneStarted } from './targets';
import { VICEVOX_NETWORKS, isNetwork, socialPlatformName } from '../data/platforms';
import type { NetworkId } from '../data/platforms';
import { withWorkspace } from './workspace';

// ─────────────────────────────── vocabulary ───────────────────────────────

/** How a badge is tinted. Never the only carrier of meaning; the label always says it too. */
export type Tone = 'quiet' | 'live' | 'good' | 'warn' | 'bad';

export interface StatusWord {
  /** What the badge says. Sentence case, one or two words. */
  readonly label: string;
  readonly tone: Tone;
  /** One sentence, shown wherever there is room to explain the state. */
  readonly meaning: string;
}

/**
 * The classes a tone becomes: `.lt-badge` in `styles/app-screen.css`.
 *
 * `quiet` and `live` take the plain badge; the label carries the meaning.
 */
export function badgeClass(tone: Tone): string {
  switch (tone) {
    case 'good':
      return 'lt-badge lt-badge-good';
    case 'warn':
      return 'lt-badge lt-badge-warn';
    case 'bad':
      return 'lt-badge lt-badge-bad';
    default:
      return 'lt-badge';
  }
}

/**
 * The post lifecycle: all eight statuses, and only those (`PostStatus::ALL`).
 * `completed` is an automation status, not a post status.
 */
export type PostStatus =
  | 'draft'
  | 'queued'
  | 'scheduled'
  | 'publishing'
  | 'posted'
  | 'partial'
  | 'failed'
  | 'cancelled';

export const POST_STATUS: Readonly<Record<PostStatus, StatusWord>> = {
  draft: { label: 'Draft', tone: 'quiet', meaning: 'Saved unfinished. Nothing publishes it until you say so, whether or not it has a time on it.' },
  queued: { label: 'Queued', tone: 'quiet', meaning: 'Going out as soon as its render finishes. It can be moved or cancelled until the first account starts.' },
  scheduled: { label: 'Scheduled', tone: 'quiet', meaning: 'Waiting for its time. It can be moved or cancelled until the first account starts.' },
  publishing: { label: 'Publishing', tone: 'live', meaning: 'The platform calls are in flight. There is nothing left to cancel.' },
  posted: { label: 'Posted', tone: 'good', meaning: 'Live on every account it targeted.' },
  partial: { label: 'Partial', tone: 'warn', meaning: 'Some accounts took it and some did not. Open the row for the reason per account.' },
  failed: { label: 'Failed', tone: 'bad', meaning: 'No account took it. Open the row for the reason per account.' },
  cancelled: { label: 'Cancelled', tone: 'quiet', meaning: 'Cancelled before it published. The content is untouched and can be scheduled again.' },
};

export type RenderStatus = 'pending' | 'rendering' | 'ready' | 'failed';

export const RENDER_STATUS: Readonly<Record<RenderStatus, StatusWord>> = {
  pending: { label: 'Render queued', tone: 'quiet', meaning: 'The deck is waiting for a renderer.' },
  rendering: { label: 'Rendering', tone: 'live', meaning: 'Frames are being drawn and encoded.' },
  ready: { label: 'Rendered', tone: 'good', meaning: 'The video exists and can be published.' },
  failed: { label: 'Render failed', tone: 'bad', meaning: 'The render did not finish. Nothing was published, and a failed render is refunded automatically.' },
};

/** A status string the app has never seen. Shown verbatim rather than hidden or guessed at. */
function unknownWord(status: string): StatusWord {
  return {
    label: status || 'Unknown',
    tone: 'quiet',
    meaning: 'Looptake returned a status this screen does not have a description for.',
  };
}

/**
 * The status options a list screen offers, derived from [`POST_STATUS`] so every screen offers
 * the same set. `all` leads and means "omit the `status` parameter".
 */
export const POST_STATUS_FILTERS: readonly { readonly value: string; readonly label: string }[] = [
  { value: 'all', label: 'Every status' },
  ...(Object.keys(POST_STATUS) as PostStatus[]).map((value) => ({
    value: value as string,
    label: POST_STATUS[value].label,
  })),
];

export function postStatusWord(status: string): StatusWord {
  return (POST_STATUS as Record<string, StatusWord | undefined>)[status] ?? unknownWord(status);
}

export function renderStatusWord(status: string): StatusWord {
  return (RENDER_STATUS as Record<string, StatusWord | undefined>)[status] ?? unknownWord(status);
}

/**
 * A per-target status. Targets share the post vocabulary; a post is `partial` exactly when its
 * targets disagree.
 */
export const targetStatusWord = postStatusWord;

/**
 * The statuses at which nothing further will happen without a new request.
 * Mirrors `PostStatus::is_poll_terminal`: posted, partial, failed, cancelled.
 */
const TERMINAL_STATUSES: ReadonlySet<string> = new Set([
  'posted',
  'partial',
  'failed',
  'cancelled',
]);

// ─────────────────────────────── the shapes ───────────────────────────────

export interface AnalyticsSnapshot {
  readonly views: number;
  readonly likes: number;
  readonly comments: number;
  readonly shares: number;
  readonly saves: number;
  /** When the platform last reported. Part of the reading, not decoration. */
  readonly fetchedAt: string | null;
}

export interface PostTargetView {
  readonly accountId: string | null;
  readonly accountHandle: string | null;
  /** The account's ViceVox network, such as `tiktok` or `linkedin`. Null when the payload names none. */
  readonly vicevoxPlatform: string | null;
  /** The network's name, or `ViceVox` when the payload names no network. */
  readonly networkName: string;
  readonly status: string;
  readonly platformPostId: string | null;
  readonly postUrl: string | null;
  /** The reason for a failure, as ViceVox gave it. Shown verbatim: it names the account. */
  readonly error: string | null;
  readonly analytics: AnalyticsSnapshot | null;
}

export interface PostView {
  readonly id: string;
  readonly status: string;
  readonly renderStatus: string | null;
  readonly schedule: string | null;
  readonly scheduledTime: string | null;
  readonly timezone: string | null;
  readonly format: string | null;
  readonly caption: string | null;
  readonly hashtags: readonly string[];
  readonly thumbnailUrl: string | null;
  readonly automationId: string | null;
  /**
   * What this payload said about approval, including the fact that it said nothing.
   * `null` from the API means no approval was demanded, so it is distinct from "absent".
   */
  readonly approval: ApprovalReading;
  /**
   * The post's ViceVox words and settings, as the draft a screen edits (see `lib/perPlatform.ts`).
   * `EMPTY_DRAFT` when nobody wrote any.
   */
  readonly perPlatform: CopyDraft;
  /**
   * The five declarations, three-valued through [`DeclarationState`] (`null` is "not stated").
   * Thin payloads (`GET /posts`, `GET /calendar`) omit it and read as [`NOTHING_STATED`], so only
   * the detail screen offers the editor.
   */
  readonly declarations: DeclarationState;
  readonly targets: readonly PostTargetView[];
}

// ─────────────────────────────── reading a payload ───────────────────────────────

function str(source: unknown, key: string): string | null {
  const value = field(source, key);
  return typeof value === 'string' && value.length > 0 ? value : null;
}

function int(source: unknown, key: string): number | null {
  const value = field(source, key);
  return typeof value === 'number' && Number.isFinite(value) ? Math.round(value) : null;
}

function arr(source: unknown, key: string): readonly unknown[] {
  const value = field(source, key);
  return Array.isArray(value) ? value : [];
}

/**
 * A URL this page is willing to put in an `href` or an `img`.
 *
 * Permalinks and thumbnails come from third-party platforms. Anything that is not http or https
 * is dropped: `javascript:` in an `href` runs script, and CSP does not stop a clicked navigation.
 */
function safeUrl(raw: string | null): string | null {
  if (!raw) return null;
  try {
    const parsed = new URL(raw, 'https://looptake.com');
    return parsed.protocol === 'https:' || parsed.protocol === 'http:' ? parsed.toString() : null;
  } catch {
    return null;
  }
}

function parseAnalytics(value: unknown): AnalyticsSnapshot | null {
  if (typeof value !== 'object' || value === null) return null;
  const views = int(value, 'views');
  const likes = int(value, 'likes');
  const comments = int(value, 'comments');
  const shares = int(value, 'shares');
  const saves = int(value, 'saves');
  if (views === null && likes === null && comments === null && shares === null && saves === null) {
    return null;
  }
  return {
    views: views ?? 0,
    likes: likes ?? 0,
    comments: comments ?? 0,
    shares: shares ?? 0,
    saves: saves ?? 0,
    fetchedAt: str(value, 'fetchedAt'),
  };
}

function parseTarget(value: unknown): PostTargetView | null {
  if (typeof value !== 'object' || value === null) return null;
  const vicevoxPlatform = str(value, 'vicevoxPlatform');
  return {
    accountId: str(value, 'accountId'),
    accountHandle: str(value, 'accountHandle'),
    vicevoxPlatform,
    networkName: socialPlatformName(vicevoxPlatform ?? 'vicevox'),
    status: str(value, 'status') ?? 'scheduled',
    platformPostId: str(value, 'platformPostId'),
    postUrl: safeUrl(str(value, 'postUrl')),
    error: str(value, 'error'),
    analytics: parseAnalytics(field(value, 'analytics')),
  };
}

/**
 * One post, from whichever endpoint returned it (`GET /calendar`, `GET /posts`, `GET /posts/{id}`).
 *
 * A payload with no `id` returns null.
 */
export function parsePost(value: unknown): PostView | null {
  const id = str(value, 'id');
  if (!id) return null;

  const targets = arr(value, 'targets')
    .map(parseTarget)
    .filter((t): t is PostTargetView => t !== null);

  return {
    id,
    status: str(value, 'status') ?? 'draft',
    renderStatus: str(value, 'renderStatus'),
    schedule: str(value, 'schedule'),
    scheduledTime: str(value, 'scheduledTime'),
    timezone: str(value, 'timezone'),
    format: str(value, 'format'),
    caption: str(value, 'caption'),
    hashtags: arr(value, 'hashtags').filter((h): h is string => typeof h === 'string'),
    thumbnailUrl: safeUrl(str(value, 'thumbnailUrl')),
    automationId: str(value, 'automationId'),
    approval: readApproval(value),
    perPlatform: readPerPlatform(field(value, 'perPlatform')),
    // Absent on the two thin shapes, and absent reads as "nothing stated" rather than as a guess.
    // `parseDeclarations` already returns exactly that for a missing object, so the fallback is
    // named rather than relied upon: a reader that starts returning something else should fail
    // here, not on a screen showing a customer an answer they did not give.
    declarations:
      field(value, 'declarations') === undefined
        ? NOTHING_STATED
        : parseDeclarations(field(value, 'declarations')),
    targets,
  };
}

/**
 * A post with the approval reading replaced. Used by the calendar, whose entries carry no approval
 * and get it merged in from `GET /posts` over the same range.
 */
export function withApproval(post: PostView, approval: ApprovalReading): PostView {
  return { ...post, approval };
}

// ─────────────────────────────── scanning for a queue ───────────────────────────────

/**
 * The approval queue is a client-side scan: `GET /posts` has no approval filter and sorts newest
 * first, while a review queue is oldest first. The screen says how many posts it read and whether
 * it stopped at the ceiling.
 */

/** The API clamps a page to 100 rows (`looptake_db::Page`), so this is one request's worth. */
export const SCAN_PAGE_SIZE = 100;

/**
 * How many pages a scan reads before it stops and says so. A short page ends the scan early.
 */
export const SCAN_MAX_PAGES = 6;

export interface PostScan {
  readonly posts: readonly PostView[];
  /** How many rows the scan actually read. Every count on screen derives from this. */
  readonly scanned: number;
  /** True when the scan hit `SCAN_MAX_PAGES` with a full page in hand, so there is more. */
  readonly truncated: boolean;
}

export interface ScanOptions {
  readonly workspaceId: string | null;
  readonly signal: AbortSignal;
  /** Inclusive lower bound as an instant, passed straight through to the endpoint. */
  readonly from?: string | null;
  /** Exclusive upper bound as an instant. */
  readonly to?: string | null;
  /** Which rows to keep. Applied per page, so a filtered scan holds only what it needs. */
  readonly keep?: (post: PostView) => boolean;
  readonly maxPages?: number;
}

/**
 * Read pages of `GET /posts` until the list ends or the ceiling is reached.
 * Sequential, because a short page is the stop condition. The signal aborts the request in flight.
 */
export async function scanPosts(options: ScanOptions): Promise<PostScan> {
  const limit = options.maxPages ?? SCAN_MAX_PAGES;
  const kept: PostView[] = [];
  let scanned = 0;
  let truncated = false;

  for (let page = 1; page <= limit; page += 1) {
    const params = new URLSearchParams({ page: String(page), limit: String(SCAN_PAGE_SIZE) });
    if (options.from) params.set('from', options.from);
    if (options.to) params.set('to', options.to);

    const path = withWorkspace(`${API_V1}/posts?${params.toString()}`, options.workspaceId);
    const data = await apiRequest<unknown>('GET', path, { signal: options.signal });
    const rows = Array.isArray(data) ? data : [];
    const posts = rows.map(parsePost).filter((post): post is PostView => post !== null);

    scanned += rows.length;
    for (const post of posts) {
      if (!options.keep || options.keep(post)) kept.push(post);
    }

    if (rows.length < SCAN_PAGE_SIZE) return { posts: kept, scanned, truncated: false };
    truncated = page === limit;
  }

  return { posts: kept, scanned, truncated };
}

/**
 * Oldest slot first, unscheduled posts last, ties broken on the id so the order is stable.
 */
export function bySlotAscending(a: PostView, b: PostView): number {
  const left = a.scheduledTime;
  const right = b.scheduledTime;
  if (left === null && right === null) return a.id.localeCompare(b.id);
  if (left === null) return 1;
  if (right === null) return -1;
  const order = left.localeCompare(right);
  return order === 0 ? a.id.localeCompare(b.id) : order;
}

/**
 * True when the slot has passed and the post has not gone out.
 * A late pending post is not lost: approving it publishes it immediately.
 */
export function isLateSlot(post: PostView, now: number = Date.now()): boolean {
  if (post.scheduledTime === null) return false;
  const at = new Date(post.scheduledTime).getTime();
  return Number.isFinite(at) && at < now && post.status === 'scheduled';
}

/**
 * The networks a post reaches, deduplicated, in the order of `VICEVOX_NETWORKS`. A network this
 * site does not list goes last, and a target with no network reads as `vicevox`.
 */
export function postNetworks(post: PostView): readonly string[] {
  const seen = [...new Set(post.targets.map((target) => target.vicevoxPlatform ?? 'vicevox'))];
  const rank = (id: string): number => {
    const at = VICEVOX_NETWORKS.findIndex((network) => network.id === id);
    return at === -1 ? VICEVOX_NETWORKS.length : at;
  };
  return seen.sort((a, b) => rank(a) - rank(b));
}

/** The three networks with their own rules that a post reaches, which the declarations take. */
export function postRuleNetworks(post: PostView): readonly NetworkId[] {
  return postNetworks(post).filter(isNetwork);
}

// ─────────────────────────────── polling ───────────────────────────────

/** First wait after a 202. Short, because a Turbo deck often renders inside a few seconds. */
export const POLL_FIRST_MS = 1_000;
/** The cap. A ceiling on the interval, so a long render costs a request every 15 s, not more. */
export const POLL_CAP_MS = 15_000;
/** When to stop asking and hand the job back to the visitor with a link and an explanation. */
export const POLL_CEILING_MS = 6 * 60 * 1_000;

/** Capped exponential backoff, rounded to a tenth of a second so the countdown reads cleanly. */
export function pollDelayMs(attempt: number): number {
  const grown = POLL_FIRST_MS * 1.6 ** Math.max(0, attempt);
  return Math.min(POLL_CAP_MS, Math.round(grown / 100) * 100);
}

/**
 * Whether polling has anything left to learn.
 *
 * True for terminal statuses, a failed render, a cancelled post, and a scheduled post or held
 * draft whose render is finished: neither changes again until its time or a person acts.
 */
export function pollingDone(post: PostView): boolean {
  if (isTerminal(post)) return true;
  const renderSettled = post.renderStatus === null || post.renderStatus === 'ready';
  if ((post.status === 'scheduled' || held(post)) && renderSettled) {
    return true;
  }
  return false;
}

/**
 * True when the post is finished for good, as opposed to merely at rest until its time.
 * Differs from [`pollingDone`] on a `scheduled` post with a finished render.
 */
export function isTerminal(post: PostView): boolean {
  return post.renderStatus === 'failed' || TERMINAL_STATUSES.has(post.status);
}

// ─────────────── the question every one of these controls has to ask ───────────────

/**
 * True while no account has started, which `post.status` cannot answer.
 * The rule is [`noneStarted`] in `lib/targets.ts`; this takes the post for convenience.
 */
function noTargetHasStarted(post: PostView): boolean {
  return noneStarted(post.targets);
}

/**
 * The three statuses in which no platform has been called for this post yet: draft, queued,
 * scheduled. Mirrors `PostStatus::has_not_started`. Exported so screens do not restate the list.
 */
export function statusIsOpen(post: PostView): boolean {
  return post.status === 'draft' || post.status === 'queued' || post.status === 'scheduled';
}

/**
 * Whether the customer is still writing this and nothing will send it (`PostStatus::is_held`).
 * Narrower than [`statusIsOpen`]: do not use one where the other is meant.
 */
export function held(post: PostView): boolean {
  return post.status === 'draft';
}

/** What the composer's timing radios can say: the two answers `POST /posts` calls `schedule`. */
export type ScheduleChoice = 'asap' | 'scheduled';

/**
 * The value that goes on the wire as `schedule`, from the draft and timing controls.
 *
 * A held draft wins over the timing but keeps the chosen `scheduledTime`, so releasing it later
 * publishes at that slot. Kept in `lib/` so tests can check each input.
 */
export function wireSchedule(saveAsDraft: boolean, choice: ScheduleChoice): string {
  return saveAsDraft ? 'draft' : choice;
}

/**
 * The one refusal a post's status cannot explain: the status is open but an account has started.
 * Each reason function checks this before its status `switch`.
 */
function startedUnderAnOpenStatus(post: PostView): boolean {
  return statusIsOpen(post) && !noTargetHasStarted(post);
}

/**
 * Whether `DELETE /posts/{id}` will accept this post: an open status (draft, queued, scheduled)
 * and no target started. Matches `CANCEL_POST`.
 */
export function cancellable(post: PostView): boolean {
  return statusIsOpen(post) && noTargetHasStarted(post);
}

/**
 * Whether `POST /posts/{id}/reschedule` will accept this post: an open status and no target
 * started (`RESCHEDULE`). Moving a held draft leaves it held.
 *
 * Each of these predicates spells out its own clauses because each answers for its own statement;
 * `test/lib/posts.predicates.test.ts` asserts they agree.
 */
export function movable(post: PostView): boolean {
  return statusIsOpen(post) && noTargetHasStarted(post);
}

/** Why the move control will not do anything, in the words the control itself should carry. */
export function moveBlockedReason(post: PostView): string | null {
  if (movable(post)) return null;
  if (startedUnderAnOpenStatus(post)) {
    return 'One of this post’s accounts has already started publishing, so the time cannot change.';
  }
  switch (post.status) {
    case 'publishing':
      return 'Already publishing. The platform calls are in flight, so the time cannot change.';
    case 'posted':
    case 'partial':
    case 'completed':
      return 'Already published. What is live on a platform went out at the time it went out.';
    case 'failed':
      return 'Already finished as failed. There is no slot left to move.';
    case 'cancelled':
      return 'Cancelled. Schedule the content again rather than moving a post that will not publish.';
    default:
      return 'Only a post that has not started publishing can be moved.';
  }
}

/**
 * Whether `PATCH /posts/{id}` will accept this post: an open status and no target started
 * (`EDIT_TEXT`).
 */
export function editable(post: PostView): boolean {
  return statusIsOpen(post) && noTargetHasStarted(post);
}

/** Why the edit control will not do anything, in the words the control itself should carry. */
export function editBlockedReason(post: PostView): string | null {
  if (editable(post)) return null;
  if (startedUnderAnOpenStatus(post)) {
    // An edit here would publish text nobody saw. Kept apart from `default`, where unknown
    // statuses land.
    return 'One of this post’s accounts has already started publishing, so its text is on its way and cannot be changed.';
  }
  switch (post.status) {
    case 'publishing':
      return 'Already publishing. The platforms have the words, so changing them here would change nothing they show.';
    case 'posted':
    case 'partial':
    case 'completed':
      return 'Already published. A caption that is live can only be edited on the platform it is live on.';
    case 'failed':
      return 'Already finished as failed. Schedule the content again rather than rewriting a post that will not go out.';
    case 'cancelled':
      return 'Cancelled. Schedule the content again rather than rewriting a post that will not publish.';
    default:
      return 'Only a post that has not started publishing can be edited.';
  }
}

/**
 * Whether `POST /posts/{id}/publish` will accept this post.
 *
 * The status must be `draft` (`looptake_db::posts::release` is a compare-and-set from `draft`).
 * The no-target-started clause is redundant for a held post but kept to match the other controls.
 */
export function releasable(post: PostView): boolean {
  return held(post) && noTargetHasStarted(post);
}

/** Why the publish control will not do anything, in the words the control itself should carry. */
export function releaseBlockedReason(post: PostView): string | null {
  if (releasable(post)) return null;
  if (held(post)) {
    // Not reachable today: a held post's targets cannot start. Answered so the fallback sentence
    // ("finished") is not shown for a post that is not.
    return 'One of this post’s accounts has already started publishing, so it is past being a draft.';
  }
  switch (post.status) {
    case 'queued':
      return 'Already released. It goes out as soon as its render finishes.';
    case 'scheduled':
      return 'Already released. It goes out at the time on it; move that time rather than publishing again.';
    case 'publishing':
      return 'Already publishing. The platform calls are in flight.';
    case 'posted':
    case 'partial':
    case 'completed':
      return 'Already published.';
    case 'failed':
      return 'Already finished as failed. Schedule the content again rather than publishing a post that will not go out.';
    case 'cancelled':
      return 'Cancelled. Schedule the content again rather than publishing a post that will not go out.';
    default:
      // The API's own 409 sentence for this button, rather than a second rule stated to the same
      // customer for the same click.
      return 'Only a draft can be published this way.';
  }
}

/** Why the cancel button will not do anything, in the words the button itself should carry. */
export function cancelBlockedReason(post: PostView): string | null {
  if (cancellable(post)) return null;
  if (startedUnderAnOpenStatus(post)) {
    // One account has the video and the others have not been called. `CANCEL_POST` matches no
    // row, so the rest still go out.
    return 'One of this post’s accounts has already started publishing. The accounts that have not gone yet still go out, and Looptake can no longer stop them.';
  }
  switch (post.status) {
    case 'publishing':
      return 'Already publishing. The platform calls are in flight, so there is nothing left to cancel.';
    case 'posted':
    case 'partial':
    case 'completed':
      return 'Already published. What is live on a platform can only be removed on that platform.';
    case 'failed':
      return 'Already finished as failed. Nothing is scheduled to stop.';
    case 'cancelled':
      return 'Already cancelled.';
    default:
      // An unrecognised status. Uses the API's own 409 sentence.
      return 'Only a post that has not started publishing can be cancelled.';
  }
}

// ─────────────────────────────── time ───────────────────────────────

const ZONE_FALLBACK = 'UTC';

export function isValidTimeZone(zone: string): boolean {
  if (!zone) return false;
  try {
    new Intl.DateTimeFormat('en-GB', { timeZone: zone });
    return true;
  } catch {
    return false;
  }
}

/**
 * An instant as a `datetime-local` input wants it: `YYYY-MM-DDTHH:mm`, in `zone`.
 *
 * The input has no timezone of its own — it is wall-clock text — so the zone has to be applied on
 * the way in and undone on the way out, or a customer in Lisbon types 09:00 and schedules 08:00.
 * `en-CA` is used for the date because its short format is already ISO order; the alternative is
 * three `padStart` calls over `Intl.DateTimeFormat().formatToParts`.
 */
export function toLocalInput(iso: string | null, zone: string): string {
  if (!iso) return '';
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return '';
  const timeZone = isValidTimeZone(zone) ? zone : ZONE_FALLBACK;
  const date = new Intl.DateTimeFormat('en-CA', {
    timeZone,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(at);
  const time = new Intl.DateTimeFormat('en-GB', {
    timeZone,
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(at);
  return `${date}T${time}`;
}

/**
 * The reverse: wall-clock text in `zone`, as the UTC instant the API takes.
 *
 * `null` when the text is not a time, which the caller shows as a field error rather than sending.
 *
 * The offset is found by asking what the naive reading of the text *would* be in `zone` and
 * correcting by the difference. Two passes rather than one, because a single guess is wrong for
 * exactly the hour on either side of a clock change — which is the case this whole zone-carrying
 * design exists for.
 */
export function fromLocalInput(text: string, zone: string): string | null {
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(text)) return null;
  const timeZone = isValidTimeZone(zone) ? zone : ZONE_FALLBACK;
  const naive = Date.parse(`${text}:00Z`);
  if (Number.isNaN(naive)) return null;
  let guess = naive;
  for (let pass = 0; pass < 2; pass += 1) {
    const rendered = toLocalInput(new Date(guess).toISOString(), timeZone);
    const drift = Date.parse(`${rendered}:00Z`) - naive;
    if (!Number.isFinite(drift) || drift === 0) break;
    guess -= drift;
  }
  return new Date(guess).toISOString().replace(/\.\d{3}Z$/, 'Z');
}

export function browserTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || ZONE_FALLBACK;
  } catch {
    return ZONE_FALLBACK;
  }
}

/**
 * Every IANA zone the browser knows (`Intl.supportedValuesOf`), or a short fallback list.
 *
 * `ZONE_FALLBACK` is prepended because the Intl list omits `UTC` (a link, not a canonical name),
 * and a `<select>` whose value matches no option silently shows the first option.
 */
export function knownTimeZones(): readonly string[] {
  try {
    const supported = Intl.supportedValuesOf('timeZone');
    if (supported.length > 0) {
      return supported.includes(ZONE_FALLBACK) ? supported : [ZONE_FALLBACK, ...supported];
    }
  } catch {
    /* falls through to the short list */
  }
  const short = [
    'UTC',
    'America/Los_Angeles',
    'America/New_York',
    'America/Sao_Paulo',
    'Europe/Lisbon',
    'Europe/London',
    'Europe/Berlin',
    'Africa/Lagos',
    'Asia/Dubai',
    'Asia/Kolkata',
    'Asia/Singapore',
    'Asia/Tokyo',
    'Australia/Sydney',
  ];
  const here = browserTimeZone();
  return short.includes(here) ? short : [here, ...short];
}

function zoneOrFallback(zone: string | null | undefined): string {
  return zone && isValidTimeZone(zone) ? zone : ZONE_FALLBACK;
}

function toDate(iso: string | null): Date | null {
  if (!iso) return null;
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? null : date;
}

function partsIn(instant: Date, zone: string): Record<string, string> {
  const parts = new Intl.DateTimeFormat('en-GB', {
    timeZone: zone,
    hour12: false,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  }).formatToParts(instant);
  const out: Record<string, string> = {};
  for (const part of parts) out[part.type] = part.value;
  return out;
}

/** `15:00` in the given zone, or null when there is no usable instant. */
export function formatClock(iso: string | null, zone: string): string | null {
  const instant = toDate(iso);
  if (!instant) return null;
  return new Intl.DateTimeFormat('en-GB', {
    timeZone: zoneOrFallback(zone),
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(instant);
}

/** `Tue 1 Sep` in the given zone. */
export function formatDayLabel(iso: string | null, zone: string): string | null {
  const instant = toDate(iso);
  if (!instant) return null;
  return new Intl.DateTimeFormat('en-GB', {
    timeZone: zoneOrFallback(zone),
    weekday: 'short',
    day: 'numeric',
    month: 'short',
  }).format(instant);
}

/** `1 Sep 2026, 15:00 GMT+1`. The zone name is part of the reading, so it is printed. */
export function formatStamp(iso: string | null, zone: string): string | null {
  const instant = toDate(iso);
  if (!instant) return null;
  return new Intl.DateTimeFormat('en-GB', {
    timeZone: zoneOrFallback(zone),
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
    timeZoneName: 'short',
  }).format(instant);
}

/** The offset of a zone at a given instant, in milliseconds east of UTC. */
function zoneOffsetMs(utcMillis: number, zone: string): number {
  const parts = partsIn(new Date(utcMillis), zone);
  const read = (key: string): number => Number.parseInt(parts[key] ?? '0', 10);
  // Some ICU builds render midnight as hour 24 of the previous day.
  const hour = read('hour') === 24 ? 0 : read('hour');
  const asUtc = Date.UTC(read('year'), read('month') - 1, read('day'), hour, read('minute'), read('second'));
  return asUtc - utcMillis;
}

/**
 * The instant at which a wall-clock time in an IANA zone happens.
 *
 * Two passes: the first guesses the offset, the second re-reads it at the guessed instant, which
 * fixes times near a clock change.
 */
export function instantFromWallTime(date: string, time: string, zone: string): Date | null {
  const day = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  const clock = /^(\d{2}):(\d{2})$/.exec(time);
  if (!day || !clock) return null;

  const wall = Date.UTC(
    Number(day[1]),
    Number(day[2]) - 1,
    Number(day[3]),
    Number(clock[1]),
    Number(clock[2]),
  );
  if (!Number.isFinite(wall)) return null;

  const safeZone = zoneOrFallback(zone);
  const first = wall - zoneOffsetMs(wall, safeZone);
  const settled = wall - zoneOffsetMs(first, safeZone);
  const instant = new Date(settled);
  return Number.isNaN(instant.getTime()) ? null : instant;
}

/** The wall-clock date and time an instant lands on in a zone, for prefilling the form. */
export function wallTimeInZone(instant: Date, zone: string): { date: string; time: string } {
  const parts = partsIn(instant, zoneOrFallback(zone));
  const hour = parts.hour === '24' ? '00' : (parts.hour ?? '00');
  return {
    date: `${parts.year}-${parts.month}-${parts.day}`,
    time: `${hour}:${parts.minute ?? '00'}`,
  };
}

/** Today's date in a zone, as `yyyy-mm-dd`. What "is this cell today" has to compare against. */
export function todayInZone(zone: string): string {
  return wallTimeInZone(new Date(), zone).date;
}

// ─────────────────────────────── months ───────────────────────────────

function isoDate(year: number, month: number, day: number): string {
  const pad = (n: number): string => String(n).padStart(2, '0');
  return `${year}-${pad(month + 1)}-${pad(day)}`;
}

export function daysInMonth(year: number, month: number): number {
  return new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
}

/** The inclusive `from` and `to` a month costs as one `GET /calendar` request. */
export function monthRange(year: number, month: number): { from: string; to: string } {
  return { from: isoDate(year, month, 1), to: isoDate(year, month, daysInMonth(year, month)) };
}

export function monthLabel(year: number, month: number): string {
  return new Intl.DateTimeFormat('en-GB', { month: 'long', year: 'numeric', timeZone: 'UTC' }).format(
    new Date(Date.UTC(year, month, 1)),
  );
}

export function shiftMonth(year: number, month: number, by: number): { year: number; month: number } {
  const shifted = new Date(Date.UTC(year, month + by, 1));
  return { year: shifted.getUTCFullYear(), month: shifted.getUTCMonth() };
}

/**
 * The month as weeks of seven, Monday first, with nulls for the leading and trailing blanks.
 *
 * Monday first because every scheduling tool a customer already uses starts there, and a
 * calendar whose weekend is split across two rows is read wrong at a glance.
 */
export function monthMatrix(year: number, month: number): readonly (readonly (string | null)[])[] {
  const total = daysInMonth(year, month);
  const firstDow = new Date(Date.UTC(year, month, 1)).getUTCDay();
  const lead = (firstDow + 6) % 7;

  const cells: (string | null)[] = [];
  for (let i = 0; i < lead; i += 1) cells.push(null);
  for (let day = 1; day <= total; day += 1) cells.push(isoDate(year, month, day));
  while (cells.length % 7 !== 0) cells.push(null);

  const weeks: (string | null)[][] = [];
  for (let i = 0; i < cells.length; i += 7) weeks.push(cells.slice(i, i + 7));
  return weeks;
}

/** Monday to Sunday, long and short, for the grid header. */
export const WEEKDAYS: readonly { readonly short: string; readonly long: string }[] = (() => {
  const short = new Intl.DateTimeFormat('en-GB', { weekday: 'short', timeZone: 'UTC' });
  const long = new Intl.DateTimeFormat('en-GB', { weekday: 'long', timeZone: 'UTC' });
  // 2026-06-01 is a Monday, so seven consecutive days from it name the week in order.
  return Array.from({ length: 7 }, (_, i) => {
    const day = new Date(Date.UTC(2026, 5, 1 + i));
    return { short: short.format(day), long: long.format(day) };
  });
})();

/** `4820` becomes `4,820`. Analytics are counts, so they are grouped and never abbreviated. */
export function count(n: number): string {
  return n.toLocaleString('en-US');
}

// ─────────────────────────────── captions ───────────────────────────────

/**
 * The caption fit check lives in `lib/caption.ts` and is re-exported here.
 * Kept out of this module so the public caption checker page does not bundle `./api` and friends.
 */
export { normaliseHashtags, composedCaption, platformFit } from './caption';
export type { PlatformFit } from './caption';

/** `iso`'s wall-clock time in `zone`, moved to `date` (YYYY-MM-DD). For drag-to-reschedule. */
export function sameTimeOnDay(iso: string, date: string, zone: string): string | null {
  const local = toLocalInput(iso, zone);
  if (!local || !/^\d{4}-\d{2}-\d{2}$/.test(date)) return null;
  return fromLocalInput(`${date}T${local.slice(11, 16)}`, zone);
}
