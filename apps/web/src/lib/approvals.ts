/**
 * Approval states and the controls they allow, shared by every approval screen.
 *
 * States: `pending`, `approved`, `rejected`; `null` means no approval was demanded (the post
 * publishes); absent (`known: false`) means the payload did not say. Legal edges: pending->approved,
 * pending->rejected, rejected->pending, approved->pending (a move or edit re-opens approval).
 * Approving is browser-session-only: no API key can approve or mint a review link.
 */
import type { Tone } from './posts';
import { noneStarted } from './targets';
import type { TargetStatusRow } from './targets';

// ─────────────────────────────── vocabulary ───────────────────────────────

/** The three states `ApprovalStatus` has. Not the whole branch: see `ApprovalReading`. */
export type ApprovalState = 'pending' | 'approved' | 'rejected';

export interface ApprovalWord {
  /** What the badge says. Always rendered as text, so the tint is never the only channel. */
  readonly label: string;
  readonly tone: Tone;
  /** One sentence, for wherever there is room to explain what the state means for publishing. */
  readonly meaning: string;
}

/**
 * The word for each state. Each `meaning` answers: will this go out?
 */
export const APPROVAL_WORD: Readonly<Record<ApprovalState, ApprovalWord>> = {
  pending: {
    label: 'Waiting on approval',
    tone: 'warn',
    meaning:
      'This will not publish at its scheduled time until somebody with approval rights says yes. The slot passing does not cancel it.',
  },
  approved: {
    label: 'Approved',
    tone: 'good',
    meaning: 'A person released this. It publishes at its scheduled time like any other post.',
  },
  rejected: {
    label: 'Rejected',
    tone: 'bad',
    meaning:
      'A person refused this. It stays in the calendar at its time and never publishes, until somebody re-opens it for another look.',
  },
};

/** True when the string is one of the three states the API can send. */
export function isApprovalState(value: string): value is ApprovalState {
  return value === 'pending' || value === 'approved' || value === 'rejected';
}

// ─────────────────────────────── reading a payload ───────────────────────────────

/**
 * What one payload said about approval. `GET /posts` has top-level `approvalStatus`,
 * `GET /posts/{id}` nests `approval` (itself `null` when nobody was asked), the reviewer projection
 * adds `note` and `decidedAt`, and `GET /calendar` carries none.
 */
export type ApprovalReading =
  /** The payload does not carry the field. Nothing may be concluded, in either direction. */
  | { readonly known: false }
  /** The API said `null`: no approval was demanded of this post, and it may publish. */
  | { readonly known: true; readonly state: null }
  | {
      readonly known: true;
      readonly state: ApprovalState;
      /** When the decision was recorded. Null on a post that is still waiting. */
      readonly decidedAt: string | null;
      /** The member who decided. Absent when an external reviewer did, who has no account. */
      readonly decidedBy: string | null;
      /**
       * The reason, or, when an external reviewer decided, the label their link was minted for.
       * Two meanings in one column because a link has no user id to attribute a decision to.
       */
      readonly note: string | null;
      /** The review batch this post was sent out with, when it was sent out with one. */
      readonly reviewLinkId: string | null;
    };

/** Nothing was said. The honest default for a projection that does not carry the field. */
export const APPROVAL_UNKNOWN: ApprovalReading = { known: false };

function own(value: unknown, key: string): boolean {
  return typeof value === 'object' && value !== null && key in (value as Record<string, unknown>);
}

function read(value: unknown, key: string): unknown {
  if (typeof value !== 'object' || value === null) return undefined;
  return (value as Record<string, unknown>)[key];
}

function text(value: unknown, key: string): string | null {
  const found = read(value, key);
  return typeof found === 'string' && found.length > 0 ? found : null;
}

/**
 * Read the approval half of whichever post shape arrived.
 *
 * Uses `in` to tell present-and-null from absent. Only an explicit `null` reads as "nobody was
 * asked"; anything unrecognised is `known: false`, which claims nothing.
 */
export function readApproval(payload: unknown): ApprovalReading {
  if (own(payload, 'approval')) {
    const block = read(payload, 'approval');
    if (block === null) return { known: true, state: null };
    if (typeof block !== 'object') return APPROVAL_UNKNOWN;
    const raw = text(block, 'status');
    if (raw === null || !isApprovalState(raw)) return APPROVAL_UNKNOWN;
    return {
      known: true,
      state: raw,
      decidedAt: text(block, 'decidedAt'),
      decidedBy: text(block, 'decidedBy'),
      note: text(block, 'note'),
      reviewLinkId: text(block, 'reviewLinkId'),
    };
  }

  if (own(payload, 'approvalStatus')) {
    const raw = read(payload, 'approvalStatus');
    // Present and null on the listing shape is the ordinary case and it means nobody was asked.
    if (raw === null) return { known: true, state: null };
    if (typeof raw !== 'string' || !isApprovalState(raw)) return APPROVAL_UNKNOWN;
    // The listing shape carries the verdict alone; the reviewer's shape carries two more fields
    // beside it. Reading them here costs nothing and means a review page does not need its own
    // reader for the same three states.
    return {
      known: true,
      state: raw,
      decidedAt: text(payload, 'decidedAt'),
      decidedBy: null,
      note: text(payload, 'note'),
      reviewLinkId: null,
    };
  }

  return APPROVAL_UNKNOWN;
}

/** The state, or null for both "nobody was asked" and "the payload did not say". */
export function approvalState(reading: ApprovalReading): ApprovalState | null {
  return reading.known ? reading.state : null;
}

/** The word for a reading, or null when there is nothing to badge. */
export function approvalWord(reading: ApprovalReading): ApprovalWord | null {
  const state = approvalState(reading);
  return state === null ? null : APPROVAL_WORD[state];
}

/** True when this post is one the approval queue is waiting on somebody for. */
export function isUndecided(reading: ApprovalReading): boolean {
  const state = approvalState(reading);
  return state === 'pending' || state === 'rejected';
}

// ─────────────────────────────── the controls ───────────────────────────────

/**
 * The most characters a reason may carry (`MAX_APPROVAL_NOTE`), counted in code points
 * (`[...value].length`), not UTF-16 units.
 */
export const MAX_REASON = 500;

/** Code points, the way the endpoint counts them. */
export function reasonLength(value: string): number {
  return [...value].length;
}

/** What a person can do to a post right now. `reopen` is `reject` posted at a rejected post. */
export type Decision = 'approve' | 'reject' | 'reopen';

export interface DecisionControl {
  readonly decision: Decision;
  /** The button's own words. */
  readonly label: string;
  /** What the press does, in the words the panel repeats before it is confirmed. */
  readonly consequence: string;
  /**
   * Whether the panel refuses to send without a reason. True for reject and re-open: the reason is
   * the handoff to the author, and re-opening overwrites `approval_note`.
   */
  readonly requiresReason: boolean;
}

/**
 * Which endpoint a decision posts to.
 *
 * Re-opening is `POST /posts/{id}/reject`: the API folds a reject on a rejected post into
 * `rejected -> pending`. There is no `rejected -> approved` edge.
 */
export function decisionEndpoint(decision: Decision): 'approve' | 'reject' {
  return decision === 'approve' ? 'approve' : 'reject';
}

const APPROVE: DecisionControl = {
  decision: 'approve',
  label: 'Approve',
  consequence:
    'This publishes at its scheduled time, or immediately if that time has already passed. Nothing un-approves a post, and the stop after this is cancelling it. One thing does return it to you: if somebody moves the post to a different time, your decision goes back to the queue, because it was a decision about this post at this time.',
  requiresReason: false,
};

const REJECT: DecisionControl = {
  decision: 'reject',
  label: 'Reject',
  consequence:
    'This stays in the calendar and never publishes. The author reads your reason and cannot re-open it themselves, so the reason is the whole handoff.',
  requiresReason: true,
};

const REOPEN: DecisionControl = {
  decision: 'reopen',
  label: 'Re-open for another look',
  consequence:
    'This goes back to waiting, so it can be decided again. What you write replaces the refusal currently on the record.',
  requiresReason: true,
};

/**
 * Why there is nothing to decide, or null when there is.
 *
 * Pre-empts the API's refusals so the person reads a sentence, not a 409. Checks the post status,
 * then whether any target has started (`SET_APPROVAL` refuses then), then `approved`. Also refuses
 * `failed` and `cancelled` posts, which the API would accept but which will never publish.
 */
export function decisionBlockedReason(
  reading: ApprovalReading,
  postStatus: string,
  targets: readonly TargetStatusRow[],
): string | null {
  if (!reading.known) {
    return 'This view does not carry an approval state Looptake can read, so nothing here says whether it is waiting. Open the post itself to find out.';
  }
  if (reading.state === null) {
    return 'Nothing was asked of this post. It publishes at its time, and there is no decision to record against it.';
  }
  if (postStatus === 'publishing') {
    return 'Already publishing. The platform calls are in flight, so a decision now would change nothing.';
  }
  if (postStatus === 'posted' || postStatus === 'partial' || postStatus === 'completed') {
    return 'Already published. What is live on a platform can only be removed on that platform.';
  }
  if (postStatus === 'cancelled') {
    return 'Cancelled before it published. There is nothing left for a decision to release.';
  }
  if (postStatus === 'failed') {
    return 'Finished as failed. Nothing is waiting to go out.';
  }
  if (!noneStarted(targets)) {
    return 'One of this post’s accounts has already started publishing, so a decision recorded now would not reach it.';
  }
  if (reading.state === 'approved') {
    return 'Already approved, and approval is final. To stop it, cancel the post: un-approving cannot recall a publish that has started.';
  }
  return null;
}

/**
 * The controls a post carries now: `[Approve, Reject]` for `pending`, `[Re-open]` for `rejected`,
 * and nothing otherwise (including once an account has started). The same function gives the
 * reason, so a screen never draws a refused button.
 */
export function decisionsFor(
  reading: ApprovalReading,
  postStatus: string,
  targets: readonly TargetStatusRow[],
): readonly DecisionControl[] {
  if (decisionBlockedReason(reading, postStatus, targets) !== null) return [];
  return approvalState(reading) === 'rejected' ? [REOPEN] : [APPROVE, REJECT];
}

/**
 * True when a decision failed because the post changed underneath the person deciding.
 * Every such refusal is a `conflict`; the fix is to reload the row, not to retry.
 */
export function isStaleDecision(error: unknown): boolean {
  return errorType(error) === 'conflict';
}

/**
 * True when the credential was refused rather than the request.
 * Approving is session-only, so a `forbidden_scope` here needs its own sentence, not the shared
 * "key lacks the scope" one.
 */
export function isSeatRefusal(error: unknown): boolean {
  return errorType(error) === 'forbidden_scope';
}

function errorType(error: unknown): string | null {
  if (typeof error !== 'object' || error === null || !('type' in error)) return null;
  const type = (error as { type: unknown }).type;
  return typeof type === 'string' ? type : null;
}

// ─────────────────────────────── seats ───────────────────────────────

/**
 * The five roles and what each may do on approval screens, from `scopes_for_role` and
 * `Role::always_needs_approval`, in `Role::ALL` order.
 *
 * Reviewer holds `posts:approve` and no write scope. Contributor has a member's scopes, but
 * everything it creates waits for approval.
 */
export interface SeatPowers {
  /** Holds `posts:approve`: can decide a post, and can mint a review link. */
  readonly approves: boolean;
  /** Admin or above: can turn the workspace approval requirement on and off. */
  readonly setsRequirement: boolean;
  /** Everything this seat creates waits for a decision, whatever the workspace is set to. */
  readonly alwaysNeedsApproval: boolean;
}

const SEATS: Readonly<Record<string, SeatPowers>> = {
  owner: { approves: true, setsRequirement: true, alwaysNeedsApproval: false },
  admin: { approves: true, setsRequirement: true, alwaysNeedsApproval: false },
  editor: { approves: false, setsRequirement: false, alwaysNeedsApproval: false },
  // The old name for editor. The API still accepts it.
  member: { approves: false, setsRequirement: false, alwaysNeedsApproval: false },
  client: { approves: true, setsRequirement: false, alwaysNeedsApproval: false },
  reviewer: { approves: true, setsRequirement: false, alwaysNeedsApproval: false },
  contributor: { approves: false, setsRequirement: false, alwaysNeedsApproval: true },
};

/**
 * What a role can do here. An unknown role gets nothing.
 */
export function seatPowers(role: string | null): SeatPowers {
  if (role === null) return { approves: false, setsRequirement: false, alwaysNeedsApproval: false };
  return SEATS[role] ?? { approves: false, setsRequirement: false, alwaysNeedsApproval: false };
}

// ─────────────────────────────── review links ───────────────────────────────

/**
 * The most posts one link may cover. Matches `MAX_BATCH_POSTS` in
 * `apps/api/src/routes/session/review.rs`.
 */
export const MAX_LINK_POSTS = 60;

/** `MAX_LABEL` in the same file. An unlabelled link is an approval nobody can attribute. */
export const MAX_LINK_LABEL = 120;

/** The lifetime bounds `review.rs` enforces, and the default it applies when none is sent. */
export const MIN_LINK_DAYS = 1;
export const MAX_LINK_DAYS = 30;
export const DEFAULT_LINK_DAYS = 7;

/** One review link, as the mint response describes it. The URL exists only in that response. */
export interface MintedLink {
  readonly id: string;
  readonly recipientLabel: string;
  readonly expiresAt: string | null;
  /** Shown once. The token is derived from a secret this deployment cannot read back. */
  readonly url: string | null;
  /**
   * The posts the batch actually took. Only rows still `pending` and in no other batch attach,
   * so this can be fewer than were asked for.
   */
  readonly postIds: readonly string[];
  /** How many posts were asked for, and how many the batch actually took. */
  readonly requested: number;
  readonly attached: number;
  readonly skipped: number;
}

/**
 * One stored review link, as `GET /api/session/review/links` describes it.
 * Unlike [`MintedLink`], it carries a server-derived count and no URL.
 */
export interface StoredLink {
  readonly id: string;
  readonly recipientLabel: string;
  readonly createdAt: string | null;
  readonly expiresAt: string | null;
  /** Set once somebody killed it. A revoked link stays on the list; it is the record of what was sent. */
  readonly revokedAt: string | null;
  /** `ApprovalBatch::is_live` — not revoked and not expired — decided by the server, not by re-reading the two stamps here. */
  readonly live: boolean;
  /** How many posts it covers now. Zero is a real answer: a link can be minted over posts that were all skipped. */
  readonly postCount: number;
}

/** The links a workspace has, newest first, as the listing sent them. */
export function readStoredLinks(payload: unknown): readonly StoredLink[] {
  const raw = read(payload, 'links');
  if (!Array.isArray(raw)) return [];
  const rows: StoredLink[] = [];
  for (const item of raw) {
    const id = text(item, 'id');
    if (id === null) continue;
    const live = read(item, 'live');
    const postCount = read(item, 'postCount');
    rows.push({
      id,
      recipientLabel: text(item, 'recipientLabel') ?? 'Unlabelled link',
      createdAt: text(item, 'createdAt'),
      expiresAt: text(item, 'expiresAt'),
      revokedAt: text(item, 'revokedAt'),
      // Absent reads as dead, so no Revoke button is drawn on a link that no longer works.
      live: typeof live === 'boolean' ? live : false,
      postCount:
        typeof postCount === 'number' && Number.isFinite(postCount) ? Math.trunc(postCount) : 0,
    });
  }
  return rows;
}

export function readMintedLink(payload: unknown): MintedLink | null {
  const id = text(payload, 'id');
  if (id === null) return null;
  const attached = read(payload, 'postIds');
  const requested = read(payload, 'requested');
  const skipped = read(payload, 'skipped');
  const asCount = (value: unknown): number =>
    typeof value === 'number' && Number.isFinite(value) ? Math.trunc(value) : 0;
  const postIds = (Array.isArray(attached) ? attached : []).filter(
    (value): value is string => typeof value === 'string' && value.length > 0,
  );
  return {
    id,
    recipientLabel: text(payload, 'recipientLabel') ?? 'Unlabelled link',
    expiresAt: text(payload, 'expiresAt'),
    url: text(payload, 'url'),
    postIds,
    requested: asCount(requested),
    attached: postIds.length,
    skipped: asCount(skipped),
  };
}
