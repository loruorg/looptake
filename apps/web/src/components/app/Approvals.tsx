/**
 * The approval queue: what is waiting on a person, and the presses that release or refuse it.
 *
 * This screen is the only way to decide: no API key can approve. Approve acts on one press (its
 * cost is stated once at the top); Reject opens a panel for the reason. A rejected post offers
 * only Re-open. A conflict re-reads the row in place. The queue is a client-side scan and shows
 * how much it read. The review-link panel lists the workspace's links from the server.
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { API_V1, SESSION_API, apiErrorMessage, apiRequest, needsAccount } from '../../lib/api';
import { NetworkMark } from './PlatformIcon';
import Comments from './Comments';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { str } from './parse';
import {
  DEFAULT_LINK_DAYS,
  MAX_LINK_DAYS,
  MAX_LINK_LABEL,
  MAX_LINK_POSTS,
  MAX_REASON,
  MIN_LINK_DAYS,
  approvalWord,
  approvalState,
  decisionEndpoint,
  decisionBlockedReason,
  decisionsFor,
  isSeatRefusal,
  isStaleDecision,
  readMintedLink,
  readStoredLinks,
  reasonLength,
  seatPowers,
} from '../../lib/approvals';
import type { Decision, DecisionControl, MintedLink, StoredLink } from '../../lib/approvals';
import {
  SCAN_MAX_PAGES,
  SCAN_PAGE_SIZE,
  badgeClass,
  browserTimeZone,
  bySlotAscending,
  count,
  formatStamp,
  isLateSlot,
  parsePost,
  postNetworks,
  postStatusWord,
  renderStatusWord,
  scanPosts,
  statusIsOpen,
} from '../../lib/posts';
import type { PostView } from '../../lib/posts';
import { currentWorkspaceId } from '../../lib/workspace';

/** The seats that hold `posts:approve`, named where a person whose seat does not can read them. */
const APPROVING_SEATS = 'an owner, an admin, a client or a reviewer';

/**
 * What this screen knows about the seat reading it. A failed read is a third state, not "no".
 */
type SeatKnowledge = 'reading' | 'known' | 'unreadable';

interface QueueModel {
  readonly pending: readonly PostView[];
  readonly rejected: readonly PostView[];
  readonly scanned: number;
  readonly truncated: boolean;
}

/** A decision in flight, or one that came back and has something to say about it. */
interface RowState {
  readonly busy: boolean;
  /** A sentence for this row, replacing the controls once the post has left the queue. */
  readonly settled: string | null;
  readonly error: string | null;
}

const IDLE: RowState = { busy: false, settled: null, error: null };

interface PanelTarget {
  readonly post: PostView;
  readonly control: DecisionControl;
  /**
   * The label of the review link this post went out with in this sitting, if any. The reason is
   * shown on the external reviewer's page, so the panel warns before it is written.
   */
  readonly sentWith: string | null;
}

// ─────────────────────────────── the decision panel ───────────────────────────────

interface PanelProps {
  readonly target: PanelTarget | null;
  readonly busy: boolean;
  readonly error: string | null;
  readonly onSend: (reason: string) => void;
  readonly onCancel: () => void;
}

/**
 * The reason, in a native `<dialog>` opened with `showModal()` (as in `Confirm.tsx`).
 * The field takes the initial focus. The counter becomes a live region only near the limit.
 */
function DecisionPanel({ target, busy, error, onSend, onCancel }: PanelProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const fieldRef = useRef<HTMLTextAreaElement>(null);
  const titleId = useId();
  const hintId = useId();
  const countId = useId();
  const [reason, setReason] = useState('');

  const open = target !== null;

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      setReason('');
      dialog.showModal();
      // After `showModal`, so the field exists in the top layer before focus is asked for.
      queueMicrotask(() => fieldRef.current?.focus());
    }
    if (!open && dialog.open) dialog.close();
  }, [open]);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    // Escape is blocked while the call is in flight: dismissing would not recall the decision, it
    // would only hide the answer.
    const onCancelEvent = (event: Event) => {
      if (busy) event.preventDefault();
    };
    const onClose = () => {
      if (open) onCancel();
    };
    dialog.addEventListener('cancel', onCancelEvent);
    dialog.addEventListener('close', onClose);
    return () => {
      dialog.removeEventListener('cancel', onCancelEvent);
      dialog.removeEventListener('close', onClose);
    };
  }, [busy, open, onCancel]);

  const used = reasonLength(reason);
  const over = used > MAX_REASON;
  const left = MAX_REASON - used;
  const missing = target?.control.requiresReason === true && reason.trim().length === 0;
  const previous = target ? (target.post.approval.known ? target.post.approval.state : null) : null;
  const previousNote =
    target && target.post.approval.known && target.post.approval.state !== null
      ? target.post.approval.note
      : null;

  return (
    <dialog className="lt-dialog" ref={ref} aria-labelledby={titleId}>
      <h2 id={titleId}>{target ? target.control.label : 'Decide'}</h2>

      <p>{target?.control.consequence}</p>

      {target?.sentWith != null && (
        <div className="lt-alert" role="note">
          <p>
            This post is out with the review link for <strong>{target.sentWith}</strong>. Whoever
            holds that link reads what you write here, because the reason and the reviewer label
            share one field on the post. Write it for them as well as for the author.
          </p>
        </div>
      )}

      {previous === 'rejected' && previousNote && (
        <div className="lt-note">
          <p>The refusal on the record now, which what you write will replace:</p>
          <p className="lt-ap-quote">{previousNote}</p>
        </div>
      )}

      <div className="lt-field lt-ap-reasonfield">
        <label htmlFor={`${titleId}-reason`}>
          Reason{target?.control.requiresReason ? '' : ' (optional)'}
        </label>
        <textarea
          id={`${titleId}-reason`}
          ref={fieldRef}
          className="lt-input lt-ap-reason"
          rows={4}
          value={reason}
          onChange={(event) => setReason(event.target.value)}
          aria-describedby={`${hintId} ${countId}`}
          aria-invalid={over || missing ? true : undefined}
        />
        <p className="lt-field-hint lt-faint" id={hintId}>
          The author reads this and cannot re-open the post themselves, so write what would have to
          change for it to go out.
        </p>
        {/* Counts code points against `MAX_APPROVAL_NOTE` (500), as the endpoint does. */}
        <p
          className={over ? 'lt-field-msg' : 'lt-field-hint lt-faint'}
          id={countId}
          role={left <= 40 ? 'status' : undefined}
        >
          {over ? (
            <>
              <span className="lt-num">{used - MAX_REASON}</span> over the limit of{' '}
              <span className="lt-num">{MAX_REASON}</span>. Looptake will refuse it as written.
            </>
          ) : (
            <>
              <span className="lt-num">{left}</span> of <span className="lt-num">{MAX_REASON}</span>{' '}
              left
            </>
          )}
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
          className={
            target?.control.decision === 'reject' ? 'lt-btn lt-btn-danger' : 'lt-btn lt-btn-primary'
          }
          aria-busy={busy}
          aria-disabled={busy || over || missing}
          onClick={() => {
            if (busy || over || missing) return;
            onSend(reason.trim());
          }}
        >
          {busy ? 'Sending' : (target?.control.label ?? 'Send')}
        </button>
      </div>

      {missing && (
        <p className="lt-field-msg lt-ap-blocked">
          A reason is required here. Without one the author is sent back to guess, and on a re-open
          a blank would erase the refusal already on the record.
        </p>
      )}
    </dialog>
  );
}

// ─────────────────────────────── the screen ───────────────────────────────

export default function Approvals() {
  const workspaceId = useMemo(() => currentWorkspaceId(), []);

  /*
    The reader's timezone, read after mount to avoid a hydration mismatch with the prerendered page.
  */
  const [localZone, setLocalZone] = useState<string | null>(null);
  useEffect(() => setLocalZone(browserTimeZone()), []);
  const zone = localZone ?? 'UTC';

  /*
    Which seat is reading. No decision controls are drawn until `GET /api/session/team` answers.
  */
  const team = useLoad<string | null>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/team`, { signal }).then((data) =>
        str(data, 'yourRole'),
      ),
    [],
  );
  const powers = seatPowers(team.data ?? null);
  const seat: SeatKnowledge =
    team.data !== null ? 'known' : team.pending ? 'reading' : 'unreadable';

  const [reloadToken, setReloadToken] = useState(0);
  const queue = useLoad<QueueModel>(
    async (signal) => {
      const scan = await scanPosts({
        workspaceId,
        signal,
        keep: (post) => {
          const state = approvalState(post.approval);
          return state === 'pending' || state === 'rejected';
        },
      });
      /* `statusIsOpen` from `lib/posts.ts`: draft, queued or scheduled. */
      const decidable = scan.posts.filter(statusIsOpen);
      return {
        pending: decidable
          .filter((post) => approvalState(post.approval) === 'pending')
          .sort(bySlotAscending),
        rejected: decidable
          .filter((post) => approvalState(post.approval) === 'rejected')
          .sort(bySlotAscending),
        scanned: scan.scanned,
        truncated: scan.truncated,
      };
    },
    [workspaceId, reloadToken],
  );

  const [rowStates, setRowStates] = useState<Record<string, RowState>>({});
  const [panel, setPanel] = useState<PanelTarget | null>(null);
  const [panelBusy, setPanelBusy] = useState(false);
  const [panelError, setPanelError] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState('');
  const [selected, setSelected] = useState<readonly string[]>([]);
  /*
    Which posts this browser has sent out with a link, and to whom (this sitting only; the API does
    not report a post's batch). Explains why a second link over the same posts covers nothing.
  */
  const [sentWith, setSentWith] = useState<Record<string, string>>({});

  const queueHeading = useRef<HTMLHeadingElement>(null);

  const rowState = (id: string): RowState => rowStates[id] ?? IDLE;
  const patchRow = useCallback((id: string, next: Partial<RowState>) => {
    setRowStates((current) => ({ ...current, [id]: { ...(current[id] ?? IDLE), ...next } }));
  }, []);

  /**
   * Re-read one post after a conflict, and say what it now says. One `GET /posts/{id}`, not a
   * rescan, so rows do not move under the reviewer.
   */
  const reloadRow = useCallback(async (post: PostView) => {
    let fresh: PostView | null = null;
    try {
      const data = await apiRequest<unknown>(
        'GET',
        `${API_V1}/posts/${encodeURIComponent(post.id)}`,
      );
      fresh = parsePost(data);
    } catch {
      return 'That decision was refused and re-reading the post also failed. Reload the queue before pressing anything else.';
    }
    if (fresh === null) {
      return 'That decision was refused, and this post could not be read back. Reload the queue.';
    }

    /*
      Three conflicts share a status code; checked in the order `decide()` checks them.
    */
    if (fresh.status === 'publishing' || fresh.status === 'posted' || fresh.status === 'partial') {
      return 'It started publishing before the decision landed, so there was nothing left to release or stop. Nothing here can recall it now; only the platform it went out on can.';
    }

    const now = approvalState(fresh.approval);
    if (now === null) {
      return 'This post no longer carries an approval to decide, so it publishes at its time like any other. Reload the queue.';
    }
    if (now !== approvalState(post.approval)) {
      const word = approvalWord(fresh.approval);
      return `Somebody else got here first: it now reads ${word?.label ?? now}. Reload the queue to work from what they said.`;
    }
    return 'Looptake refused that decision and the post has not moved. Reload the queue and look at the state it is in.';
  }, []);

  const send = useCallback(
    async (post: PostView, control: DecisionControl, reason: string) => {
      const endpoint = decisionEndpoint(control.decision);
      const body: Record<string, string> = {};
      if (reason.length > 0) body.reason = reason;

      await apiRequest<unknown>(
        'POST',
        `${API_V1}/posts/${encodeURIComponent(post.id)}/${endpoint}`,
        { body },
      );

      const settled: Record<Decision, string> = {
        approve:
          'Approved. It publishes at its time, or right away if that time has passed. To stop it now, cancel the post.',
        reject: 'Refused. It stays in the calendar and will not publish until somebody re-opens it.',
        reopen: 'Back in the queue as waiting. Reload to decide it again.',
      };
      return settled[control.decision];
    },
    [],
  );

  /**
   * Send one decision and return what happened, so the panel gets the failure sentence in the
   * same tick.
   */
  const decide = useCallback(
    async (post: PostView, control: DecisionControl, reason: string): Promise<string | null> => {
      patchRow(post.id, { busy: true, error: null });
      try {
        const settled = await send(post, control, reason);
        patchRow(post.id, { busy: false, settled, error: null });
        setSelected((current) => current.filter((id) => id !== post.id));
        setAnnouncement(
          `${control.label} on the post scheduled for ${slotWords(post, zone)}. ${settled}`,
        );
        return null;
      } catch (error) {
        // A conflict means the post changed: re-read the row. A refused credential gets its own
        // sentence, since no API key can reach this endpoint.
        const message = isStaleDecision(error)
          ? await reloadRow(post)
          : isSeatRefusal(error)
            ? `Looptake refused that decision because of the seat it came from. Deciding is held by ${APPROVING_SEATS}, and it has to be a signed-in person: no API key can record a decision whatever scopes it holds. If your seat changed while this screen was open, reload it.`
            : apiErrorMessage(error);
        patchRow(post.id, { busy: false, error: message });
        setAnnouncement(message);
        return message;
      }
    },
    [patchRow, reloadRow, send, zone],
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
      const target = panel;
      const failure = await decide(target.post, target.control, reason);
      setPanelBusy(false);
      if (failure === null) {
        setPanel(null);
        // The row that opened this may now be a sentence rather than a button, so focus goes to
        // the heading above it rather than to an element that has been replaced.
        queueMicrotask(() => queueHeading.current?.focus());
      } else {
        setPanelError(failure);
      }
    },
    [decide, panel],
  );

  const model = queue.data;
  const pending = model?.pending ?? [];
  const rejected = model?.rejected ?? [];
  const waiting = pending.length + rejected.length;

  const selectable = useMemo(
    () => pending.filter((post) => rowState(post.id).settled === null).map((post) => post.id),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [pending, rowStates],
  );

  /*
    Drop ticks for posts the queue no longer holds, so the count and the minted link match what
    is on screen. Returns the same array when nothing changed, so it settles in one pass.
  */
  useEffect(() => {
    if (!model) return;
    const live = new Set(model.pending.map((post) => post.id));
    setSelected((current) =>
      current.every((id) => live.has(id)) ? current : current.filter((id) => live.has(id)),
    );
  }, [model]);

  const toggleSelected = useCallback((id: string) => {
    setSelected((current) =>
      current.includes(id) ? current.filter((value) => value !== id) : [...current, id],
    );
  }, []);

  return (
    <div className="lt-screen">
      <div className="lt-screen-head">
        <div>
          <h1>Approvals</h1>
          <p>
            Everything waiting on a decision, oldest slot first. A post that needs approving does
            not fail at its time and does not warn anybody: it sits in the calendar and never goes
            out, so this queue is the only place it becomes visible.{' '}
            {localZone ? (
              <>
                Times are shown in <strong>{localZone}</strong>.
              </>
            ) : (
              'Times are shown in your own timezone.'
            )}
          </p>
        </div>
        <button
          className="lt-btn lt-btn-quiet"
          type="button"
          onClick={() => {
            setRowStates({});
            setReloadToken((n) => n + 1);
          }}
        >
          Reload the queue
        </button>
      </div>

      <p className="lt-sr-only" role="status">
        {announcement}
      </p>

      {/* The cost of approving, stated once here rather than confirmed on every row. */}
      <div className="lt-note lt-ap-rules">
        <p>
          <strong>Nothing un-approves a post.</strong> There is no control here or in the API that
          withdraws a decision, and the stop afterwards is cancelling the post while it is still
          scheduled. One thing does send an approved post back to this queue: <strong>moving it to
          a different time</strong>. A decision is about a post at a time, so the post returns as
          pending and somebody has to release it again, which is reachable by anyone who can edit
          posts, not only by somebody who can approve. Rejecting is not final, but only
          somebody who can approve may re-open it, so the author cannot undo a refusal on their own.
        </p>
        <p>
          Every decision here names the person who made it. No API key can approve a post whatever
          scopes it holds, because a key acts for a team and a decision has to name a human, so
          there is no scripted or agent path to this queue.
        </p>
      </div>

      {team.error != null && team.data === null && (
        <Failed
          error={team.error}
          onRetry={team.reload}
          title="Looptake could not read which seat you hold."
        />
      )}

      {team.data !== null && !powers.approves && (
        <div className="lt-alert" role="note">
          <p>
            <strong>Your seat cannot decide these.</strong> Approving is held by {APPROVING_SEATS},
            and an editor or contributor seat does not carry it. You can read the queue below and
            see what is waiting.
          </p>
        </div>
      )}

      <div className="lt-section-head">
        <h2 id="lt-ap-queue" ref={queueHeading} tabIndex={-1}>
          Waiting
        </h2>
        {model && (
          <p className="lt-label lt-faint">
            <span className="lt-num">{count(waiting)}</span> undecided in the{' '}
            <span className="lt-num">{count(model.scanned)}</span> posts read
            {model.truncated && (
              <>
                {'. '}The scan stopped at its ceiling of{' '}
                <span className="lt-num">{count(SCAN_MAX_PAGES * SCAN_PAGE_SIZE)}</span>, so there
                may be older work behind it
              </>
            )}
          </p>
        )}
      </div>

      {queue.error != null && queue.data === null ? (
        needsAccount(queue.error) ? (
          <div className="lt-error" role="alert">
            <p className="lt-error-title">The queue did not load.</p>
            <p>{apiErrorMessage(queue.error)}</p>
            <a className="lt-btn lt-btn-quiet" href="/app/sign-in">
              Sign in
            </a>
          </div>
        ) : (
          <Failed error={queue.error} onRetry={queue.reload} title="The queue did not load." />
        )
      ) : queue.data === null ? (
        <Loading label="Reading the posts waiting on a decision" rows={4} />
      ) : waiting === 0 ? (
        <Empty as="h3" title="Nothing is waiting on a decision.">
          Either no post in this workspace was created under an approval requirement, or every one
          that was has already been decided. A workspace only demands approval once an admin turns
          it on, or when the post was written by a contributor.
        </Empty>
      ) : (
        <>
          {pending.length > 0 && (
            <ol className={queue.pending ? 'lt-ap-list lt-refreshing' : 'lt-ap-list'}>
              {pending.map((post) => (
                <QueueRow
                  key={post.id}
                  post={post}
                  zone={zone}
                  state={rowState(post.id)}
                  canDecide={powers.approves}
                  seat={seat}
                  selected={selected.includes(post.id)}
                  selectable={powers.approves}
                  sentWith={sentWith[post.id] ?? null}
                  onSelect={() => toggleSelected(post.id)}
                  onApprove={() => void decide(post, approveControl(post), '')}
                  onOpenPanel={(control) => {
                    setPanelError(null);
                    setPanel({ post, control, sentWith: sentWith[post.id] ?? null });
                  }}
                />
              ))}
            </ol>
          )}

          {rejected.length > 0 && (
            <>
              <div className="lt-section-head">
                <h3 id="lt-ap-refused">Refused, and still in the calendar</h3>
                <p className="lt-label lt-faint">
                  A refused post keeps its slot and never publishes. Re-opening puts it back to
                  waiting, which is the only way out of a refusal: there is no edge from refused
                  straight to approved, so the refusal stays on the record.
                </p>
              </div>
              <ol className="lt-ap-list">
                {rejected.map((post) => (
                  <QueueRow
                    key={post.id}
                    post={post}
                    zone={zone}
                    state={rowState(post.id)}
                    canDecide={powers.approves}
                    seat={seat}
                    selected={false}
                    selectable={false}
                    sentWith={sentWith[post.id] ?? null}
                    onSelect={() => undefined}
                    onApprove={() => undefined}
                    onOpenPanel={(control) => {
                      setPanelError(null);
                      setPanel({ post, control, sentWith: sentWith[post.id] ?? null });
                    }}
                  />
                ))}
              </ol>
            </>
          )}
        </>
      )}

      <ReviewLinks
        canMint={powers.approves}
        selected={selected}
        selectable={selectable}
        workspaceId={workspaceId}
        zone={zone}
        onClearSelection={() => setSelected([])}
        onMinted={(link) =>
          setSentWith((current) => {
            const next = { ...current };
            for (const id of link.postIds) next[id] = link.recipientLabel;
            return next;
          })
        }
      />

      <DecisionPanel
        target={panel}
        busy={panelBusy}
        error={panelError}
        onSend={(reason) => void sendFromPanel(reason)}
        onCancel={closePanel}
      />
    </div>
  );
}

/** The approve control for a post, taken from the machine rather than assumed. */
function approveControl(post: PostView): DecisionControl {
  const controls = decisionsFor(post.approval, post.status, post.targets);
  return (
    controls.find((control) => control.decision === 'approve') ?? {
      decision: 'approve',
      label: 'Approve',
      consequence: '',
      requiresReason: false,
    }
  );
}

/** The slot as words, for an announcement where a badge cannot be read aloud. */
function slotWords(post: PostView, zone: string): string {
  return formatStamp(post.scheduledTime, post.timezone ?? zone) ?? 'no scheduled time';
}

// ─────────────────────────────── one row ───────────────────────────────

interface RowProps {
  readonly post: PostView;
  readonly zone: string;
  readonly state: RowState;
  readonly canDecide: boolean;
  /**
   * How well the seat is known: "may not", "not known yet" and "could not tell" are different
   * sentences, and only the first is about the person.
   */
  readonly seat: SeatKnowledge;
  readonly selected: boolean;
  readonly selectable: boolean;
  /** The label of the link this post went out with in this sitting, when it did. */
  readonly sentWith: string | null;
  readonly onSelect: () => void;
  readonly onApprove: () => void;
  readonly onOpenPanel: (control: DecisionControl) => void;
}

/**
 * Enough of a post to decide it without opening it: the hook (in full), platforms, slot and
 * render state.
 */
function QueueRow({
  post,
  zone,
  state,
  canDecide,
  seat,
  selected,
  selectable,
  sentWith,
  onSelect,
  onApprove,
  onOpenPanel,
}: RowProps) {
  const controls = decisionsFor(post.approval, post.status, post.targets);
  /* The sentence behind an empty control list, from the same function that emptied it. */
  const blocked = decisionBlockedReason(post.approval, post.status, post.targets);
  const word = approvalWord(post.approval);
  const statusWord = postStatusWord(post.status);
  const renderWord = post.renderStatus ? renderStatusWord(post.renderStatus) : null;
  const platforms = postNetworks(post);
  const late = isLateSlot(post);
  const stamp = formatStamp(post.scheduledTime, post.timezone ?? zone);
  const note =
    post.approval.known && post.approval.state !== null ? post.approval.note : null;
  const selectId = `lt-ap-pick-${post.id}`;
  // Collapsed by default; the thread loads only when opened.
  const [commentsOpen, setCommentsOpen] = useState(false);

  return (
    <li className={late ? 'lt-ap-row lt-ap-row-late' : 'lt-ap-row'}>
      <div className="lt-ap-lead">
        {/*
          No tick once the post is on a link (it cannot join a second one); the reason is shown
          instead. The accessible name names the post, so rows are distinguishable.
        */}
        {selectable && sentWith === null && (
          <div className="lt-ap-pick">
            <input id={selectId} type="checkbox" checked={selected} onChange={onSelect} />
            <label htmlFor={selectId}>
              <span className="lt-sr-only">
                Send the post scheduled for {stamp ?? 'no time'} out with a review link
              </span>
            </label>
          </div>
        )}
        <span className="lt-thumb" aria-hidden="true">
          {post.thumbnailUrl ? (
            <img
              src={post.thumbnailUrl}
              alt=""
              loading="lazy"
              decoding="async"
              width="36"
              height="64"
            />
          ) : (
            <span className="lt-thumb-empty" />
          )}
        </span>
      </div>

      <div className="lt-ap-body">
        <p className="lt-ap-caption">{post.caption ?? post.format ?? 'This post carries no caption yet.'}</p>

        {post.hashtags.length > 0 && (
          <p className="lt-label lt-faint lt-ap-tags">{post.hashtags.join(' ')}</p>
        )}

        <p className="lt-ap-meta">
          <span className="lt-num">{stamp ?? 'No scheduled time'}</span>
          {late && (
            <span className="lt-badge lt-badge-warn">
              <span className="lt-badge-glyph" aria-hidden="true">
                !
              </span>
              Slot has passed
            </span>
          )}
          {word && <span className={badgeClass(word.tone)}>{word.label}</span>}
          <span className={badgeClass(statusWord.tone)}>{statusWord.label}</span>
          {renderWord && <span className={badgeClass(renderWord.tone)}>{renderWord.label}</span>}
          {post.automationId && <span className="lt-label lt-faint">From an automation</span>}
        </p>

        {sentWith !== null && (
          <p className="lt-label lt-faint">
            Sent out with the review link for {sentWith}. A post can only be on one link at a time,
            so it cannot go out with a second until that one is revoked or expires. You can still
            decide it here yourself.
          </p>
        )}

        <p className="lt-ap-plats">
          {platforms.length === 0 ? (
            <span className="lt-label lt-faint">No account on this post yet</span>
          ) : (
            platforms.map((platform) => <NetworkMark network={platform} key={platform} />)
          )}
          <span className="lt-label lt-faint">
            <span className="lt-num">{post.targets.length}</span> account
            {post.targets.length === 1 ? '' : 's'}
          </span>
        </p>

        {late && (
          <p className="lt-label lt-faint lt-ap-late">
            This time has already passed and nothing published, because nobody had approved it.
            Approving now sends it immediately rather than waiting for another slot.
          </p>
        )}

        {post.renderStatus !== null && post.renderStatus !== 'ready' && (
          <p className="lt-label lt-faint">
            The video does not exist yet, so approving this is approving a description of one. It
            publishes when the render finishes.
          </p>
        )}

        {note && (
          <div className="lt-note lt-ap-noteblock">
            <p>What the last decision said:</p>
            <p className="lt-ap-quote">{note}</p>
          </div>
        )}

        <p className="lt-label lt-faint">
          <a href={`/app/posts?post=${encodeURIComponent(post.id)}`}>
            Open this post
            <span className="lt-sr-only"> in the post list</span>
          </a>
        </p>

        <p className="lt-label">
          <button
            type="button"
            className="lt-btn lt-btn-ghost lt-btn-sm"
            aria-expanded={commentsOpen}
            onClick={() => setCommentsOpen((open) => !open)}
          >
            {commentsOpen ? 'Hide comments' : 'Comments'}
            <span className="lt-sr-only"> on the post scheduled for {stamp ?? 'no time'}</span>
          </button>
        </p>
        {commentsOpen && <Comments subjectType="post" subjectId={post.id} />}
      </div>

      <div className="lt-ap-actions">
        {state.settled !== null ? (
          <p className="lt-ap-settled" role="status">
            {state.settled}
          </p>
        ) : seat === 'reading' ? (
          <p className="lt-label lt-faint">Still reading which seat you hold.</p>
        ) : seat === 'unreadable' ? (
          <p className="lt-label lt-faint">
            Looptake could not read which seat you hold, so it offers nothing here rather than a
            button that might be refused. Retry above.
          </p>
        ) : !canDecide ? (
          <p className="lt-label lt-faint">Read only for your seat.</p>
        ) : controls.length === 0 ? (
          <p className="lt-label lt-faint">{blocked ?? 'Nothing to decide on this one.'}</p>
        ) : (
          <div className="lt-cluster">
            {controls.map((control) =>
              control.decision === 'approve' ? (
                <button
                  key={control.decision}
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
                </button>
              ) : (
                <button
                  key={control.decision}
                  type="button"
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  aria-disabled={state.busy}
                  onClick={() => {
                    if (state.busy) return;
                    onOpenPanel(control);
                  }}
                >
                  {control.label}
                </button>
              ),
            )}
          </div>
        )}

        {state.error !== null && (
          <p className="lt-field-msg lt-ap-rowerror" role="alert">
            {state.error}
          </p>
        )}
      </div>
    </li>
  );
}

// ─────────────────────────────── review links ───────────────────────────────

interface LinksProps {
  readonly canMint: boolean;
  readonly selected: readonly string[];
  readonly selectable: readonly string[];
  readonly workspaceId: string | null;
  readonly zone: string;
  readonly onClearSelection: () => void;
  /** Reports the posts that actually attached, so the queue can mark them as out with somebody. */
  readonly onMinted: (link: MintedLink) => void;
}

/**
 * Minting a review link for somebody with no account, and revoking one.
 *
 * The list comes from the server and reloads after every mint and revoke; `live` is the server's
 * `ApprovalBatch::is_live`. Revoked links stay listed as a record. Minting needs `posts:approve`,
 * so a seat that cannot approve cannot delegate approving.
 */
function ReviewLinks({
  canMint,
  selected,
  selectable,
  workspaceId,
  zone,
  onClearSelection,
  onMinted,
}: LinksProps) {
  const [label, setLabel] = useState('');
  const [days, setDays] = useState(String(DEFAULT_LINK_DAYS));
  const [busy, setBusy] = useState(false);
  /*
    Separate mint and revoke failures: a failed revoke leaves a live link out, which is more urgent.
  */
  const [mintError, setMintError] = useState<unknown>(null);
  const [revokeError, setRevokeError] = useState<unknown>(null);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const [fresh, setFresh] = useState<MintedLink | null>(null);
  const [copied, setCopied] = useState(false);
  const [revoking, setRevoking] = useState<string | null>(null);
  const [said, setSaid] = useState('');

  /*
    The links this workspace has, keyed on the workspace the links are bound to.
  */
  const links = useLoad<readonly StoredLink[]>(
    (signal) =>
      apiRequest<unknown>(
        'GET',
        workspaceId === null
          ? `${SESSION_API}/review/links`
          : `${SESSION_API}/review/links?workspaceId=${encodeURIComponent(workspaceId)}`,
        { signal },
      ).then(readStoredLinks),
    [workspaceId],
  );

  const freshPanel = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);

  const overCap = selected.length > MAX_LINK_POSTS;

  async function mint(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    /*
      Guard against a second press (`aria-disabled` does not block it). A second mint would cover
      nothing and replace the panel holding the first URL, which cannot be read back.
    */
    if (busy) return;
    setMintError(null);
    setFieldError(null);

    if (label.trim().length === 0) {
      setFieldError('Name who this is going to. A link nobody can attribute is an approval nobody can explain.');
      return;
    }
    if (selected.length === 0) {
      setFieldError('Tick the posts this link covers in the queue above. A link has to name at least one.');
      return;
    }
    if (overCap) {
      setFieldError('That is more posts than one link may carry. Untick some in the queue above.');
      return;
    }

    const lifetime = Number.parseInt(days, 10);
    if (!Number.isFinite(lifetime) || lifetime < MIN_LINK_DAYS || lifetime > MAX_LINK_DAYS) {
      setFieldError(`An expiry has to be between ${MIN_LINK_DAYS} and ${MAX_LINK_DAYS} days.`);
      return;
    }

    setBusy(true);
    try {
      const body: Record<string, unknown> = {
        recipientLabel: label.trim(),
        postIds: selected,
        expiresInDays: lifetime,
      };
      if (workspaceId !== null) body.workspaceId = workspaceId;

      const data = await apiRequest<unknown>('POST', `${SESSION_API}/review/links`, { body });
      const link = readMintedLink(data);
      if (link === null) {
        setFieldError('The link was created, but Looptake did not describe it. Reload and check before minting another.');
      } else {
        setFresh(link);
        // The list is re-read rather than patched. The mint response describes the batch that was
        // just written and nothing about the ones a colleague made or revoked while this screen
        // was open, and a list assembled from responses is the browser-side copy this panel
        // refuses on principle.
        links.reload();
        setLabel('');
        setCopied(false);
        onClearSelection();
        onMinted(link);
        setSaid(`A review link for ${link.recipientLabel} is ready. The URL is shown once.`);
        queueMicrotask(() => freshPanel.current?.focus());
      }
    } catch (cause) {
      /*
        A refused credential is not a failed request; the shared "API key" sentence would mislead.
      */
      if (isSeatRefusal(cause)) {
        setFieldError(
          `Looptake refused that: minting a link takes the same right as approving, held by ${APPROVING_SEATS}. If your seat changed while this screen was open, reload it.`,
        );
      } else {
        setMintError(cause);
      }
    } finally {
      setBusy(false);
    }
  }

  async function copy() {
    if (fresh?.url == null) return;
    try {
      await navigator.clipboard.writeText(fresh.url);
      setCopied(true);
      setSaid('The review link is on your clipboard.');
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

  async function revoke(link: StoredLink) {
    setRevoking(link.id);
    setRevokeError(null);
    try {
      await apiRequest('DELETE', `${SESSION_API}/review/links/${encodeURIComponent(link.id)}`);
      links.reload();
      setSaid(`The link for ${link.recipientLabel} is dead. Opening it now shows nothing.`);
      if (fresh?.id === link.id) setFresh(null);
      queueMicrotask(() => heading.current?.focus());
    } catch (cause) {
      /*
        Announced as well as drawn: a failed revoke leaves a working link out.
      */
      setRevokeError(cause);
      setSaid(
        `The link for ${link.recipientLabel} was not revoked and it still works. Try again, and if it keeps failing treat that link as live until its expiry.`,
      );
    } finally {
      setRevoking(null);
    }
  }

  return (
    <section aria-labelledby="lt-ap-links" className="lt-ap-links">
      <div className="lt-section-head">
        <h2 id="lt-ap-links" ref={heading} tabIndex={-1}>
          Review links
        </h2>
        <p className="lt-label lt-faint">
          A signed link that lets somebody with no Looptake account approve or reject exactly the
          posts you send them, and see nothing else about the workspace: no accounts, no analytics,
          no other posts, no team name.
        </p>
      </div>

      <p className="lt-sr-only" role="status">
        {said}
      </p>

      {!canMint ? (
        <div className="lt-alert" role="note">
          <p>
            Minting a link takes the same right as approving, held by {APPROVING_SEATS}. Handing out
            a power you do not hold is how a control gets walked around, so a seat that cannot
            decide cannot delegate deciding either.
          </p>
        </div>
      ) : (
        <>
          {/*
            The only time this URL exists in the browser; it cannot be read back. A panel, not a
            dialog, so Escape cannot destroy the only copy.
          */}
          {fresh !== null && fresh.url !== null && (
            <div className="lt-secret" ref={freshPanel} tabIndex={-1} role="alert">
              <h3>Copy this link now</h3>
              <p>
                This is the only time Looptake can show it. The token is derived from a sealed secret
                that cannot be read back, so a link that is not saved here has to be revoked and
                minted again.
              </p>

              <div className="lt-copyfield">
                <code className="lt-mono">{fresh.url}</code>
                <button type="button" className="lt-btn lt-btn-primary" onClick={() => void copy()}>
                  {copied ? 'Copied' : 'Copy link'}
                </button>
              </div>

              <p className="lt-label lt-faint">
                It covers <span className="lt-num">{count(fresh.attached)}</span> of the{' '}
                <span className="lt-num">{count(fresh.requested)}</span> posts you named
                {fresh.skipped > 0 ? (
                  <>
                    {'. '}
                    <span className="lt-num">{count(fresh.skipped)}</span> were skipped: a post that
                    somebody has already decided, or one already out with another reviewer, cannot
                    be attached to a second link
                  </>
                ) : (
                  '. Every post you named was attached'
                )}
                . It stops working{' '}
                {fresh.expiresAt ? (formatStamp(fresh.expiresAt, zone) ?? 'at its expiry') : 'at its expiry'}.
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

          <form className="lt-panel lt-ap-mint" onSubmit={(event) => void mint(event)} noValidate>
            <div className="lt-field">
              <label htmlFor="lt-ap-label">Who is reviewing</label>
              <input
                id="lt-ap-label"
                className="lt-input"
                value={label}
                maxLength={MAX_LINK_LABEL}
                placeholder="Dana at Acme"
                onChange={(event) => setLabel(event.target.value)}
                aria-describedby="lt-ap-label-hint"
              />
              <p className="lt-field-hint lt-faint" id="lt-ap-label-hint">
                Required, and it is what the decision is recorded against: an external reviewer has
                no account, so this label is the only name their approval can carry.
              </p>
            </div>

            <div className="lt-field">
              <label htmlFor="lt-ap-days">Stops working after</label>
              <input
                id="lt-ap-days"
                className="lt-input lt-num"
                type="number"
                inputMode="numeric"
                min={MIN_LINK_DAYS}
                max={MAX_LINK_DAYS}
                value={days}
                onChange={(event) => setDays(event.target.value)}
                aria-describedby="lt-ap-days-hint"
              />
              <p className="lt-field-hint lt-faint" id="lt-ap-days-hint">
                <span className="lt-num">{MIN_LINK_DAYS}</span> to{' '}
                <span className="lt-num">{MAX_LINK_DAYS}</span> days. Whoever holds the URL can
                decide these posts, so it expires rather than living for ever.
              </p>
            </div>

            <p className="lt-ap-count" aria-live="polite">
              <span className="lt-num">{count(selected.length)}</span> of{' '}
              <span className="lt-num">{count(selectable.length)}</span> waiting posts ticked
              {overCap && (
                <>
                  {'. '}That is over the limit of{' '}
                  <span className="lt-num">{count(MAX_LINK_POSTS)}</span> for one link
                </>
              )}
              . Only posts that are still waiting can go out with a link; a refused one has to be
              re-opened first.
            </p>

            {fieldError !== null && (
              <p className="lt-field-msg" role="alert">
                {fieldError}
              </p>
            )}

            {mintError != null && <Failed error={mintError} title="The link was not created." />}

            <div className="lt-cluster">
              <button
                type="submit"
                className="lt-btn lt-btn-primary"
                aria-busy={busy}
                aria-disabled={busy}
              >
                {busy ? 'Minting' : 'Mint a review link'}
              </button>
              {selected.length > 0 && (
                <button type="button" className="lt-btn lt-btn-ghost" onClick={onClearSelection}>
                  Untick everything
                </button>
              )}
            </div>
          </form>

          <div className="lt-section-head">
            <h3 id="lt-ap-linklist">Links this workspace has</h3>
            {links.data !== null && (
              <p className="lt-label lt-faint">
                <span className="lt-num">{count(links.data.length)}</span>{' '}
                {links.data.length === 1 ? 'link' : 'links'}
              </p>
            )}
          </div>

          {revokeError != null && (
            <Failed
              error={revokeError}
              title="That link was not revoked, so it still works."
            />
          )}

          {/* A failed read is its own state, not "No links yet". */}
          {links.error != null ? (
            <Failed
              error={links.error}
              title="Looptake could not read the links this workspace has."
              onRetry={links.reload}
            />
          ) : links.data === null ? (
            <Loading label="Reading the links" />
          ) : links.data.length === 0 ? (
            <Empty title="No links have been minted here">
              A review link is how somebody with no Looptake account decides on posts you send them.
              Tick posts in the queue above and mint one.
            </Empty>
          ) : (
            <ul className={links.pending ? 'lt-rows lt-refreshing' : 'lt-rows'}>
              {links.data.map((link) => (
                <li key={link.id} className={link.live ? 'lt-row' : 'lt-row lt-row-alert'}>
                  <div className="lt-row-main">
                    <p className="lt-row-title">
                      {link.recipientLabel}
                      {link.revokedAt !== null && (
                        <span className="lt-badge lt-badge-bad">Revoked</span>
                      )}
                      {/* Expired and revoked are different things that ended the same way, and a
                          person deciding whether to mint a replacement needs to know which. */}
                      {link.revokedAt === null && !link.live && (
                        <span className="lt-badge">Expired</span>
                      )}
                    </p>
                    <p className="lt-row-meta">
                      <span>
                        <span className="lt-num">{count(link.postCount)}</span> post
                        {link.postCount === 1 ? '' : 's'}
                      </span>
                      <span>
                        {link.live ? 'Stops working ' : 'Stopped working '}
                        {link.expiresAt
                          ? (formatStamp(link.expiresAt, zone) ?? 'at its expiry')
                          : 'at its expiry'}
                      </span>
                      <span className="lt-mono">{link.id}</span>
                    </p>
                  </div>
                  <div className="lt-row-actions">
                    {link.live ? (
                      <button
                        type="button"
                        className="lt-btn lt-btn-quiet lt-btn-sm"
                        aria-busy={revoking === link.id}
                        aria-disabled={revoking === link.id}
                        onClick={() => {
                          if (revoking !== null) return;
                          void revoke(link);
                        }}
                      >
                        {revoking === link.id ? 'Revoking' : 'Revoke'}
                        <span className="lt-sr-only"> the link for {link.recipientLabel}</span>
                      </button>
                    ) : (
                      /* Not a disabled Revoke: there is nothing left to revoke. */
                      <p className="lt-label lt-faint">
                        Opening it now shows the same blank page as an unknown link.
                      </p>
                    )}
                  </div>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  );
}
