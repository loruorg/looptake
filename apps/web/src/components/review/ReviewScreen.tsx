/**
 * The page a person with no account opens from a review link (`/review/{token}`).
 *
 * The site is static, so `/review/*` is rewritten (200) onto one prerendered `/review` page and
 * the token is read from `location.pathname` after mount. The API projects only nine fields per
 * post, so controls follow the endpoint's own rule: decide only while pending. Every link failure
 * is the same `NotFound` by design, so the page names no reason; network errors and a missing
 * token are reported separately.
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { ApiError, SESSION_API, apiRequest, isRetryable } from '../../lib/api';
import { approvalState, approvalWord, readApproval } from '../../lib/approvals';
import type { ApprovalReading } from '../../lib/approvals';
import { badgeClass, browserTimeZone, count, formatStamp, renderStatusWord } from '../../lib/posts';
import { list, str, strings } from '../app/parse';
import { Loading } from '../app/ScreenState';
import { CommentThread, parseComment, parseComments } from '../app/Comments';
import type { Comment, SubmitComment } from '../app/Comments';
import { applyBranding, readBranding } from '../../lib/branding';
import type { PublicBranding } from '../../lib/branding';
import { BrandHeader, PoweredBy } from './Branding';

/** Where the commenter's name is remembered between visits. */
const NAME_KEY = 'lt-review-name';

// ─────────────────────────────── what the API sends ───────────────────────────────

/** One post, in the only projection this caller is ever given. */
interface ReviewPost {
  readonly id: string;
  readonly caption: string | null;
  readonly hashtags: readonly string[];
  readonly scheduledTime: string | null;
  /** The zone the slot was set in, which is not always the reader's. */
  readonly timezone: string | null;
  readonly renderStatus: string | null;
  readonly approval: ApprovalReading;
}

/** The batch behind one link. */
interface Batch {
  /** The label the link was minted with. It names the RECIPIENT, never the sender. */
  readonly reviewer: string | null;
  readonly expiresAt: string | null;
  readonly posts: readonly ReviewPost[];
  readonly branding: PublicBranding;
  /** Comments by post id. */
  readonly comments: Readonly<Record<string, readonly Comment[]>>;
}

function parseThreads(data: unknown): Record<string, readonly Comment[]> {
  const source = typeof data === 'object' && data !== null ? (data as Record<string, unknown>).comments : null;
  const out: Record<string, readonly Comment[]> = {};
  if (typeof source !== 'object' || source === null) return out;
  for (const [postId, thread] of Object.entries(source)) out[postId] = parseComments(thread);
  return out;
}

function parsePost(value: unknown): ReviewPost | null {
  const id = str(value, 'id');
  if (id === null) return null;
  return {
    id,
    caption: str(value, 'caption'),
    hashtags: strings(value, 'hashtags'),
    scheduledTime: str(value, 'scheduledTime'),
    timezone: str(value, 'timezone'),
    renderStatus: str(value, 'renderStatus'),
    // `readApproval` already understands this exact shape: `approvalStatus` at the top level
    // with `decidedAt` and `note` beside it. Reading it through the shared module rather than
    // by hand is what keeps "the API said null" and "the payload did not say" apart here too.
    approval: readApproval(value),
  };
}

function parseBatch(data: unknown): Batch {
  return {
    reviewer: str(data, 'reviewer'),
    expiresAt: str(data, 'expiresAt'),
    posts: list(data, 'posts')
      .map(parsePost)
      .filter((post): post is ReviewPost => post !== null),
    branding: readBranding(data),
    comments: parseThreads(data),
  };
}

// ─────────────────────────────── failures, in this reader's words ───────────────────────────────

/**
 * The sentence for a failure, written for somebody with no account.
 *
 * Does not use `apiErrorMessage`, whose operator sentences (charges, fields, keys) are false here.
 * These endpoints have no 401/403; a 429 and 5xx get their own words, everything else a neutral
 * default.
 */
function reviewerErrorMessage(error: unknown): string {
  if (!(error instanceof ApiError)) {
    return 'Something failed in this browser before the request was sent. Reload the page and open your link again.';
  }
  switch (error.type) {
    case 'network_error':
      return 'The request never reached Looptake. Check the connection on this device and try again.';
    case 'rate_limited':
      return error.retryAfterSeconds !== null
        ? `Looptake is turning requests away for a moment. Try again in ${count(error.retryAfterSeconds)} seconds.`
        : 'Looptake is turning requests away for a moment. Wait a little and try again.';
    default:
      return 'Looptake failed on its side. Nothing about your link has changed, and trying again is safe.';
  }
}

// ─────────────────────────────── the address bar ───────────────────────────────

/**
 * The token from the path, or null. Exactly one segment after `/review`, passed to the API
 * undecoded. `/review`, `/review/` and `/review.html` give null.
 */
export function tokenFromPath(pathname: string): string | null {
  const match = /^\/review\/([^/]+)$/.exec(pathname.replace(/\/+$/, ''));
  return match === null ? null : match[1];
}

// ─────────────────────────────── screen state ───────────────────────────────

type Screen =
  | { readonly kind: 'reading' }
  /** The address has no token in it. A fact about the URL, not about the server. */
  | { readonly kind: 'no-token' }
  /** The API answered not-found, which is every refusal it has and names none of them. */
  | { readonly kind: 'closed' }
  /** The request did not complete. Not an answer about the link. */
  | { readonly kind: 'unreachable'; readonly error: unknown }
  | { readonly kind: 'open'; readonly batch: Batch };

/** A decision in flight on one row, or the answer that came back about it. */
interface RowState {
  readonly busy: boolean;
  /** What happened, in place of the buttons that did it. */
  readonly settled: string | null;
  readonly error: string | null;
}

const IDLE: RowState = { busy: false, settled: null, error: null };

type Decision = 'approve' | 'reject';

/** The post a reason is being written about. */
interface PanelTarget {
  readonly post: ReviewPost;
  readonly slot: string;
}

// ─────────────────────────────── the reason panel ───────────────────────────────

interface PanelProps {
  readonly target: PanelTarget;
  readonly busy: boolean;
  readonly error: string | null;
  readonly onSend: (reason: string) => void;
  readonly onCancel: () => void;
}

/**
 * The reason for a rejection, in a native modal `<dialog>`.
 *
 * The reason is optional (the endpoint requires none), so No is as quick as Yes. The panel says
 * the reason is recorded with the link's label and read by the team.
 */
function ReasonPanel({ target, busy, error, onSend, onCancel }: PanelProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const fieldRef = useRef<HTMLTextAreaElement>(null);
  const titleId = useId();
  const hintId = useId();
  const [reason, setReason] = useState('');

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog || dialog.open) return;
    dialog.showModal();
    // After `showModal`, so the field is in the top layer before focus is asked for. Typing
    // cannot fire the decision, so the field takes focus rather than the safe button.
    queueMicrotask(() => fieldRef.current?.focus());
  }, []);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    // Escape is refused while the call is in flight: dismissing would not recall the decision,
    // it would only hide the answer to it.
    const onCancelEvent = (event: Event) => {
      if (busy) event.preventDefault();
    };
    const onClose = () => onCancel();
    dialog.addEventListener('cancel', onCancelEvent);
    dialog.addEventListener('close', onClose);
    return () => {
      dialog.removeEventListener('cancel', onCancelEvent);
      dialog.removeEventListener('close', onClose);
    };
  }, [busy, onCancel]);

  return (
    <dialog className="lt-dialog" ref={ref} aria-labelledby={titleId}>
      <h2 id={titleId}>Reject the post set for {target.slot}</h2>

      <p>
        It keeps the slot it has and never publishes. This is not final the way approving is: the
        team can put it back in front of you, or someone else, after a change.
      </p>

      <div className="lt-field">
        <label htmlFor={`${titleId}-reason`}>Reason, if you have one</label>
        <textarea
          id={`${titleId}-reason`}
          ref={fieldRef}
          className="lt-input lt-rv-reason"
          rows={4}
          value={reason}
          onChange={(event) => setReason(event.target.value)}
          aria-describedby={hintId}
        />
        <p className="lt-field-hint lt-faint" id={hintId}>
          Optional, and it is read beside the name this link was made for. Whatever has to change for
          this to go out is the useful thing to write; without it they are left guessing at what
          you meant.
        </p>
      </div>

      {error !== null && (
        <p className="lt-error" role="alert">
          {error}
        </p>
      )}

      <div className="lt-dialog-actions">
        <button type="button" className="lt-btn lt-btn-quiet" onClick={onCancel} disabled={busy}>
          Cancel
        </button>
        {/* `aria-disabled` plus a guard, not `disabled`, so focus is not dropped on press. */}
        <button
          type="button"
          className="lt-btn lt-btn-danger"
          aria-busy={busy}
          aria-disabled={busy}
          onClick={() => {
            if (busy) return;
            onSend(reason.trim());
          }}
        >
          {busy ? 'Sending' : 'Reject it'}
        </button>
      </div>
    </dialog>
  );
}

// ─────────────────────────────── the screen ───────────────────────────────

export default function ReviewScreen() {
  const [screen, setScreen] = useState<Screen>({ kind: 'reading' });
  const [refreshing, setRefreshing] = useState(false);
  const [nonce, setNonce] = useState(0);
  const [rowStates, setRowStates] = useState<Record<string, RowState>>({});
  const [panel, setPanel] = useState<PanelTarget | null>(null);
  const [panelBusy, setPanelBusy] = useState(false);
  const [panelError, setPanelError] = useState<string | null>(null);

  const tokenRef = useRef<string | null>(null);

  /*
    The reader's timezone, read after mount to avoid a hydration mismatch.
  */
  const [localZone, setLocalZone] = useState<string | null>(null);
  useEffect(() => setLocalZone(browserTimeZone()), []);
  const zone = localZone ?? 'UTC';

  useEffect(() => {
    const token = tokenFromPath(window.location.pathname);
    tokenRef.current = token;
    if (token === null) {
      setScreen({ kind: 'no-token' });
      return;
    }

    const controller = new AbortController();
    let live = true;
    setRefreshing(true);
    // The posts already on screen stay on screen while the next read is in flight. Collapsing to
    // a skeleton on every re-read would move every row out from under a reader mid-decision.
    setScreen((current) => (current.kind === 'open' ? current : { kind: 'reading' }));

    apiRequest<unknown>('GET', `${SESSION_API}/review/${token}`, {
      signal: controller.signal,
    }).then(
      (data) => {
        if (!live) return;
        const batch = parseBatch(data);
        applyBranding(batch.branding);
        setScreen({ kind: 'open', batch });
        /*
          A fresh read clears `settled` (the team may have re-opened the post) but keeps the row
          error, which explains why the state moved.
        */
        setRowStates((current) => {
          const next: Record<string, RowState> = {};
          for (const [id, row] of Object.entries(current)) {
            // A press that is still in flight keeps its row exactly as it is. Clearing `busy`
            // underneath it would re-enable the button its own press disabled, and a second
            // press while the first is unanswered is how one post gets decided twice.
            if (row.busy) next[id] = row;
            else if (row.error !== null) next[id] = { busy: false, settled: null, error: row.error };
          }
          return next;
        });
        setRefreshing(false);
      },
      (cause: unknown) => {
        if (cause instanceof DOMException && cause.name === 'AbortError') return;
        if (!live) return;
        setScreen(
          cause instanceof ApiError && cause.type === 'not_found'
            ? { kind: 'closed' }
            : { kind: 'unreachable', error: cause },
        );
        setRefreshing(false);
      },
    );

    return () => {
      live = false;
      controller.abort();
    };
  }, [nonce]);

  const rowState = (id: string): RowState => rowStates[id] ?? IDLE;
  const patchRow = useCallback((id: string, next: Partial<RowState>) => {
    setRowStates((current) => ({ ...current, [id]: { ...(current[id] ?? IDLE), ...next } }));
  }, []);

  const reread = useCallback(() => setNonce((value) => value + 1), []);

  // The commenter's name, remembered in this browser.
  const [name, setName] = useState('');
  useEffect(() => {
    try {
      setName(window.localStorage.getItem(NAME_KEY) ?? '');
    } catch {
      // Storage can be off; the field still works for this visit.
    }
  }, []);
  const rememberName = useCallback((value: string) => {
    setName(value);
    try {
      window.localStorage.setItem(NAME_KEY, value);
    } catch {
      // As above.
    }
  }, []);

  const comment = useCallback(
    async (postId: string, body: string, parentId: string | null): Promise<string | null> => {
      const token = tokenRef.current;
      if (token === null) return 'This page no longer has the link in its address.';
      const who = name.trim();
      if (who.length === 0) return 'Add your name first.';
      try {
        const data = await apiRequest<unknown>('POST', `${SESSION_API}/review/${token}/comments`, {
          body: parentId === null ? { postId, name: who, body } : { postId, name: who, body, parentId },
        });
        const added = parseComment(data);
        if (added !== null) {
          setScreen((current) =>
            current.kind === 'open'
              ? {
                  kind: 'open',
                  batch: {
                    ...current.batch,
                    comments: {
                      ...current.batch.comments,
                      [postId]: [...(current.batch.comments[postId] ?? []), added],
                    },
                  },
                }
              : current,
          );
        }
        return null;
      } catch (cause) {
        return cause instanceof ApiError && cause.type === 'invalid_input'
          ? 'Add your name and a comment, then try again.'
          : reviewerErrorMessage(cause);
      }
    },
    [name],
  );

  /**
   * Send one decision and return the failure sentence, so the panel has it in the same tick.
   */
  const decide = useCallback(
    async (post: ReviewPost, decision: Decision, reason: string): Promise<string | null> => {
      const token = tokenRef.current;
      if (token === null) {
        return 'This page no longer has the link in its address. Open the one you were sent again.';
      }

      patchRow(post.id, { busy: true, error: null });
      const body: Record<string, string> =
        reason.length > 0
          ? { postId: post.id, decision, reason }
          : { postId: post.id, decision };

      try {
        const data = await apiRequest<unknown>('POST', `${SESSION_API}/review/${token}`, { body });
        const settled =
          decision === 'approve'
            ? 'Approved. It goes out at the time on it, or straight away if that time has passed. You cannot take this back from here, so ask the person who sent you this if it has to be stopped. If they move it to a different time it comes back for another look.'
            : 'Rejected. It keeps its slot and will not publish. Whoever sent you this can put it up for another look after a change.';

        // The answer carries the record that was written, so the badge below comes from the
        // server rather than from what this screen assumed the press would do.
        const written = readApproval(data);
        setScreen((current) =>
          current.kind === 'open'
            ? {
                kind: 'open',
                batch: {
                  ...current.batch,
                  posts: current.batch.posts.map((row) =>
                    row.id === post.id ? { ...row, approval: written } : row,
                  ),
                },
              }
            : current,
        );
        patchRow(post.id, { busy: false, settled, error: null });
        return null;
      } catch (cause) {
        /*
          `conflict` and `not_found` (post left the batch, or the link died) cannot be told apart,
          so both re-read the link and show what it now says.
        */
        const stale =
          cause instanceof ApiError && (cause.type === 'conflict' || cause.type === 'not_found');
        const message = stale
          ? 'That was not recorded. Looptake is re-reading the link now, so this page will show the state it is actually in.'
          : reviewerErrorMessage(cause);
        patchRow(post.id, { busy: false, error: message });
        if (stale) reread();
        return message;
      }
    },
    [patchRow, reread],
  );

  const closePanel = useCallback(() => {
    if (panelBusy) return;
    setPanel(null);
    setPanelError(null);
  }, [panelBusy]);

  const sendFromPanel = useCallback(
    async (reason: string) => {
      if (!panel) return;
      setPanelBusy(true);
      setPanelError(null);
      const failure = await decide(panel.post, 'reject', reason);
      setPanelBusy(false);
      if (failure === null) {
        // Closing the dialog sends focus nowhere: the Reject button that opened it has been
        // replaced by the sentence saying what happened. `PostRow` focuses that sentence when it
        // appears, in a passive effect, which runs after the dialog is out of the top layer. This
        // path deliberately does not aim focus itself, so the two cannot fight over it.
        setPanel(null);
      } else {
        setPanelError(failure);
      }
    },
    [decide, panel],
  );

  const batch = screen.kind === 'open' ? screen.batch : null;
  const tally = useMemo(() => {
    const posts = batch?.posts ?? [];
    let waiting = 0;
    let decided = 0;
    for (const post of posts) {
      const state = approvalState(post.approval);
      if (state === 'pending') waiting += 1;
      else if (state === 'approved' || state === 'rejected') decided += 1;
    }
    return { total: posts.length, waiting, decided };
  }, [batch]);

  return (
    <div className="lt-rv">
      {/*
        No page-level live region: repeated identical text would not be announced. Instead focus
        moves to the sentence that replaces the buttons (see `PostRow`).
      */}
      {screen.kind === 'reading' && (
        <Loading label="Opening the posts this link covers" rows={3} height="6rem" />
      )}

      {screen.kind === 'no-token' && (
        <div className="lt-state">
          <h2>This address has no review link in it</h2>
          <p>
            A review link ends in a long code that says which posts it covers, and this address
            stops before that. Nothing has expired and nothing is broken: there is simply no link
            here to open. If you were sent one, open it straight from the message it arrived in,
            so the whole code comes with it.
          </p>
        </div>
      )}

      {screen.kind === 'closed' && (
        <div className="lt-error" role="alert" tabIndex={-1}>
          <p className="lt-error-title">This link is not working</p>
          <p>
            Looptake will not open the posts at this address, and it will not say why. That is on
            purpose rather than unhelpful: every reason a review link can stop working is answered
            in one identical way, so that anybody trying addresses at random learns nothing from
            the answer. The cost of that is this page, which has nothing more specific to tell you
            because it was not told either.
          </p>
          <p>
            You have not done anything wrong and nothing you pressed closed it. A link like this
            one is meant to be temporary, and it stops working on its own.
          </p>
          <p>
            <strong>What to do:</strong> ask whoever sent it to you for a fresh link. They can make
            another and send it. Nobody can re-open this one, including them.
          </p>
        </div>
      )}

      {screen.kind === 'unreachable' && (
        <div className="lt-error" role="alert" tabIndex={-1}>
          {/* Not "could not load this page": the page loaded, which is how this sentence is being
              read at all. What did not arrive is the posts. */}
          <p className="lt-error-title">Looptake could not load the posts on this link</p>
          <p>{reviewerErrorMessage(screen.error)}</p>
          <p>
            That is a request that did not finish, not an answer about your link. Trying again is
            safe and nothing has been decided.
          </p>
          {isRetryable(screen.error) && (
            <button type="button" className="lt-btn lt-btn-quiet" onClick={reread}>
              Try again
            </button>
          )}
        </div>
      )}

      {batch !== null && (
        <>
          <BrandHeader branding={batch.branding} />
          <div className="lt-panel lt-rv-head">
            <p className="lt-rv-for">
              This link was made for <strong>{batch.reviewer ?? 'you'}</strong>.
            </p>
            <p className="lt-label lt-faint">
              It covers <span className="lt-num">{count(tally.total)}</span>{' '}
              {tally.total === 1 ? 'post' : 'posts'} and nothing else in the account it came from.
              {batch.expiresAt !== null && (
                <>
                  {' '}
                  It stops working {formatStamp(batch.expiresAt, zone) ?? 'at its expiry'}.
                </>
              )}
              {batch.branding.poweredBy &&
                ' Looptake does not name the sender on this page, so whoever sent you the link is who to reply to about it.'}
            </p>
            {localZone !== null && (
              <p className="lt-label lt-faint">
                Times below are in your own timezone, <strong>{localZone}</strong>.
              </p>
            )}
          </div>

          <div className="lt-note lt-rv-rules">
            <p>
              <strong>Approving releases the post.</strong> An approved post goes out at the time
              on it, or straight away if that time has already passed. Nothing un-approves a post
              and you cannot take a decision back from this page. If the people who sent it move
              the post to a different time, your approval is withdrawn and it comes back for
              another look, because a decision is about a post at a time. Rejecting is not final:
              the post keeps its slot, never publishes, and the people who sent it can put it up for
              another look after a change.
            </p>
            <p>
              You cannot undo your own rejection from this page, and you cannot change a decision
              that has already been made on their side. Both of those belong to somebody with an
              account and a name on the record.
            </p>
          </div>

          <div className="lt-section-head">
            <h2>{tally.waiting > 0 ? 'Waiting on you' : 'Everything on this link'}</h2>
            <p className="lt-label lt-faint">
              <span className="lt-num">{count(tally.waiting)}</span> of{' '}
              <span className="lt-num">{count(tally.total)}</span> still undecided
              {tally.decided > 0 && (
                <>
                  {', '}
                  <span className="lt-num">{count(tally.decided)}</span> settled
                </>
              )}
            </p>
          </div>

          {tally.total === 0 ? (
            <div className="lt-state">
              <h3>There are no posts on this link</h3>
              <p>
                The link opened, and the batch behind it is empty. Whoever sent it can tell you
                what was meant to be on it; from here there is nothing to decide.
              </p>
            </div>
          ) : (
            <ol className={refreshing ? 'lt-rv-list lt-refreshing' : 'lt-rv-list'}>
              {batch.posts.map((post) => (
                <PostRow
                  key={post.id}
                  post={post}
                  zone={zone}
                  state={rowState(post.id)}
                  comments={batch.comments[post.id] ?? []}
                  name={name}
                  onName={rememberName}
                  onComment={(body, parentId) => comment(post.id, body, parentId)}
                  onApprove={() => void decide(post, 'approve', '')}
                  onReject={(slot) => {
                    setPanelError(null);
                    setPanel({ post, slot });
                  }}
                />
              ))}
            </ol>
          )}

          {tally.total > 0 && tally.waiting === 0 && (
            <div className="lt-note">
              <p>
                Everything on this link has been decided. There is nothing further to do here and
                you can close the page. What happens next is theirs: an approved post is in the
                queue to publish, and a rejected one is waiting on them.
              </p>
            </div>
          )}

          <p className="lt-rv-reload">
            <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={reread}>
              Re-read this link
            </button>
            <span className="lt-label lt-faint">
              Somebody with an account can decide these too, so what you see is what was true when the
              page last read it.
            </span>
          </p>
        </>
      )}

      {batch !== null && <PoweredBy branding={batch.branding} />}

      {panel !== null && (
        <ReasonPanel
          target={panel}
          busy={panelBusy}
          error={panelError}
          onSend={(reason) => void sendFromPanel(reason)}
          onCancel={closePanel}
        />
      )}
    </div>
  );
}

// ─────────────────────────────── one post ───────────────────────────────

interface RowProps {
  readonly post: ReviewPost;
  readonly zone: string;
  readonly state: RowState;
  readonly comments: readonly Comment[];
  readonly name: string;
  readonly onName: (name: string) => void;
  readonly onComment: SubmitComment;
  readonly onApprove: () => void;
  readonly onReject: (slot: string) => void;
}

/**
 * Enough of a post to decide it: everything the API gives, caption in full. Controls only for a
 * pending post, the only state `decide` accepts.
 */
function PostRow({ post, zone, state, comments, name, onName, onComment, onApprove, onReject }: RowProps) {
  const [commentsOpen, setCommentsOpen] = useState(false);
  const nameId = useId();
  const shown = comments.filter((entry) => !entry.deleted).length;
  /*
    After a press the buttons are replaced by a sentence; focus moves to it so it is read and the
    next Tab reaches the next post. Only for presses in this session.
  */
  const settledRef = useRef<HTMLParagraphElement>(null);
  const settled = state.settled;
  useEffect(() => {
    if (settled !== null) settledRef.current?.focus();
  }, [settled]);

  const reading = post.approval;
  const settledState = approvalState(reading);
  const word = approvalWord(reading);
  const render = post.renderStatus === null ? null : renderStatusWord(post.renderStatus);
  const slot = formatStamp(post.scheduledTime, zone);
  const decidedAt =
    reading.known && reading.state !== null ? formatStamp(reading.decidedAt, zone) : null;
  const note = reading.known && reading.state !== null ? reading.note : null;
  // The slot's own zone is worth saying only when it is not the reader's, which is the case this
  // page exists for: the person deciding is usually not in the market being posted to.
  const otherZone = post.timezone !== null && post.timezone !== zone ? post.timezone : null;

  return (
    <li className="lt-rv-row">
      <div className="lt-rv-body">
        <p className="lt-ap-caption">
          {post.caption ?? 'This post has no caption written on it yet.'}
        </p>

        {post.hashtags.length > 0 && (
          <p className="lt-label lt-faint lt-ap-tags">{post.hashtags.join(' ')}</p>
        )}

        <p className="lt-ap-meta">
          <span className="lt-num">{slot ?? 'No time set'}</span>
          {otherZone !== null && <span className="lt-label lt-faint">Set in {otherZone}</span>}
          {word !== null && <span className={badgeClass(word.tone)}>{word.label}</span>}
          {render !== null && <span className={badgeClass(render.tone)}>{render.label}</span>}
        </p>

        {render !== null && post.renderStatus !== 'ready' && (
          <p className="lt-label lt-faint">
            The video for this one does not exist yet, so what is above is a description of it
            rather than the thing itself. It publishes once the render finishes.
          </p>
        )}

        {note !== null && (
          <div className="lt-note lt-ap-noteblock">
            {/*
              "What is on the record": `note` holds a member's reason, or an external link's label
              with any reason appended (`Decider::External` in crates/db/src/posts.rs).
            */}
            <p>What is on the record for this one:</p>
            <p className="lt-ap-quote">{note}</p>
          </div>
        )}

        {decidedAt !== null && <p className="lt-label lt-faint">Decided {decidedAt}.</p>}

        <p>
          <button
            type="button"
            className="lt-btn lt-btn-ghost lt-btn-sm"
            aria-expanded={commentsOpen}
            onClick={() => setCommentsOpen((open) => !open)}
          >
            {commentsOpen ? 'Hide comments' : shown > 0 ? `Comments (${shown})` : 'Comment'}
            <span className="lt-sr-only"> on the post set for {slot ?? 'no time'}</span>
          </button>
        </p>
        {commentsOpen && (
          <CommentThread
            comments={comments}
            onSubmit={onComment}
            before={
              <div className="lt-field">
                <label htmlFor={nameId}>Your name</label>
                <input
                  id={nameId}
                  className="lt-input"
                  autoComplete="name"
                  maxLength={80}
                  value={name}
                  onChange={(event) => onName(event.target.value)}
                />
              </div>
            }
          />
        )}
      </div>

      <div className="lt-ap-actions">
        {settled !== null ? (
          <p className="lt-ap-settled" ref={settledRef} tabIndex={-1}>
            {settled}
          </p>
        ) : settledState === 'pending' ? (
          <div className="lt-cluster">
            <button
              type="button"
              className="lt-btn lt-btn-primary lt-btn-sm"
              aria-busy={state.busy}
              aria-disabled={state.busy}
              onClick={() => {
                if (state.busy) return;
                onApprove();
              }}
            >
              {state.busy ? 'Sending' : 'Approve'}
              <span className="lt-sr-only"> the post set for {slot ?? 'no time'}</span>
            </button>
            <button
              type="button"
              className="lt-btn lt-btn-quiet lt-btn-sm"
              aria-disabled={state.busy}
              onClick={() => {
                if (state.busy) return;
                onReject(slot ?? 'no time');
              }}
            >
              Reject
              <span className="lt-sr-only"> the post set for {slot ?? 'no time'}</span>
            </button>
          </div>
        ) : settledState === null ? (
          <p className="lt-label lt-faint">
            {reading.known
              ? 'Nothing is being asked of this one, so there is no decision to record against it.'
              : 'This one arrived without a state this page can read, so it offers nothing rather than a button that might be refused.'}
          </p>
        ) : (
          <p className="lt-label lt-faint">
            Already decided. Only somebody with an account can move it now.
          </p>
        )}

        {state.error !== null && (
          <p className="lt-field-msg lt-rv-rowerror" role="alert">
            {state.error}
          </p>
        )}
      </div>
    </li>
  );
}
