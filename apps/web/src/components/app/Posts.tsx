/**
 * The post list. Rows are the `GET /posts` summary; expanding one fetches `GET /posts/{id}`.
 *
 * Publish, Cancel and Move are on every row; a row that cannot use one marks it `aria-disabled`
 * with the reason, so it stays keyboard-reachable. Move, Cancel and Edit need an open status and no
 * started target; Publish needs a held `draft`. Cancel asks for confirmation. Moving or editing an
 * approved post re-opens approval, and the screen says so. Approval is a badge, not a filter,
 * because `GET /posts` cannot filter on it; `/app/approvals` scans for that.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { API_V1, apiErrorMessage, apiRequest, needsAccount } from '../../lib/api';
import Composer from './Composer';
import ViceVoxPrompt from './ViceVoxPrompt';
import PlatformIcon, { NetworkMark } from './PlatformIcon';
import {
  badgeClass,
  browserTimeZone,
  cancelBlockedReason,
  count,
  editBlockedReason,
  formatStamp,
  fromLocalInput,
  moveBlockedReason,
  releaseBlockedReason,
  normaliseHashtags,
  parsePost,
  postNetworks,
  postRuleNetworks,
  POST_STATUS_FILTERS,
  postStatusWord,
  renderStatusWord,
  targetStatusWord,
  toLocalInput,
} from '../../lib/posts';
import type { PostView } from '../../lib/posts';
import PublicationFields from './PublicationFields';
import { EMPTY_DRAFT, perPlatformBody } from '../../lib/perPlatform';
import type { CopyDraft } from '../../lib/perPlatform';
import DeclarationFields from './DeclarationFields';
import Comments from './Comments';
import {
  NOTHING_STATED,
  applicableFields,
  declarationProblems,
  declarationsReplacement,
  statedWord,
} from '../../lib/declarations';
import type { DeclarationField, DeclarationState } from '../../lib/declarations';
import { approvalState, approvalWord, isUndecided } from '../../lib/approvals';
import { dateTimeLabel } from './format';
import { currentWorkspaceId, withWorkspace } from '../../lib/workspace';
import { Empty } from './ScreenState';
import { EMPTY_MEDIA } from '../../data/toolMedia';

/** One screenful. The API's own default, so the pager and the endpoint agree. */
const LIMIT = 20;

/*
  `POST_STATUS_FILTERS` in `lib/posts.ts`, shared with the calendar. `draft` (unfinished) and
  `queued` (about to go out) are separate options.
*/
const STATUS_FILTERS = POST_STATUS_FILTERS;

interface Query {
  readonly status: string;
  readonly from: string;
  readonly to: string;
  readonly page: number;
}

type Load =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly posts: readonly PostView[] }
  | { readonly kind: 'error'; readonly message: string; readonly signIn: boolean };

type Detail =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly post: PostView }
  | { readonly kind: 'error'; readonly message: string };

const EMPTY_QUERY: Query = { status: 'all', from: '', to: '', page: 1 };

/** A calendar day as the instant it starts, in UTC. Stated on the field so it is not a guess. */
function dayStart(date: string): string | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) return null;
  return `${date}T00:00:00Z`;
}

/** `to` is an exclusive upper bound, so an inclusive last day is the start of the day after. */
function dayAfter(date: string): string | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) return null;
  const parsed = new Date(`${date}T00:00:00Z`);
  if (Number.isNaN(parsed.getTime())) return null;
  parsed.setUTCDate(parsed.getUTCDate() + 1);
  return parsed.toISOString().replace(/\.\d{3}Z$/, 'Z');
}

function queryString(query: Query): string {
  const params = new URLSearchParams();
  if (query.status !== 'all') params.set('status', query.status);
  const from = dayStart(query.from);
  if (from) params.set('from', from);
  const to = dayAfter(query.to);
  if (to) params.set('to', to);
  params.set('page', String(query.page));
  params.set('limit', String(LIMIT));
  return params.toString();
}

/**
 * What the approval on one post says, for the author reading their own refused work.
 *
 * Shows the reason verbatim, that the author cannot re-open it (that needs `posts:approve`), and
 * that Cancel stops the post while Move and Edit send it back for approval. Renders nothing for a
 * post nobody was asked about.
 */
function ApprovalRecord({ post, zone }: { readonly post: PostView; readonly zone: string }) {
  const state = approvalState(post.approval);
  if (state === null) return null;
  const word = approvalWord(post.approval);
  const record = post.approval.known && post.approval.state !== null ? post.approval : null;
  const decidedAt = record?.decidedAt ?? null;
  const note = record?.note ?? null;
  const byLink = record?.reviewLinkId != null && record.decidedBy === null;

  return (
    <div className="lt-note lt-post-approval">
      <p>
        <strong>{word?.label}</strong>. {word?.meaning}
      </p>

      {decidedAt && (
        <p>
          Decided {dateTimeLabel(decidedAt)} in your own timezone, which is {zone}.{' '}
          {byLink
            ? 'It was decided through a review link by somebody with no Looptake account, so the label the link was minted for is the name on it.'
            : 'It was decided by a signed-in member. No API key can record a decision, whatever scopes it holds.'}
        </p>
      )}

      {note && (
        <>
          <p>{state === 'rejected' ? 'The reason given:' : 'What the reviewer wrote:'}</p>
          <p className="lt-ap-quote">{note}</p>
        </>
      )}

      {state === 'rejected' && (
        <p>
          It keeps this slot and will not publish. Re-opening it takes the right to approve, which a
          member or contributor seat does not carry, so ask an owner, an admin or a reviewer to put
          it back in the queue. Editing the content and scheduling it again is the other way round.
        </p>
      )}

      {state === 'approved' && (
        <p>
          Nothing here withdraws this decision. To stop this one, use Cancel above while it is
          still scheduled; once it starts publishing, nothing here can recall it. Two things do send
          it back to the review queue: moving it with Move, because a decision is about a post at a
          time, and changing what it says with Edit the text, because a decision is about the words
          it was read with.
        </p>
      )}

      {state === 'pending' && (
        <p>
          Until somebody decides it, this will pass its scheduled time without publishing and
          without failing. It is not lost: approving it after the time has passed sends it
          immediately. <a href="/app/approvals">Open the approval queue</a>.
        </p>
      )}
    </div>
  );
}

/**
 * How each declaration reads as a record, e.g. "AI-generated (TikTok)". Which declarations apply
 * comes from `applicableFields` in `lib/declarations.ts`. The platform is named because the two
 * synthetic-media answers are separate questions.
 */
const DECLARATION_LABEL: Readonly<Record<DeclarationField, string>> = {
  madeForKids: 'Made for kids (YouTube)',
  containsSyntheticMedia: 'Contains synthetic or altered media (YouTube)',
  aiGenerated: 'AI-generated (TikTok, Instagram)',
  brandedContent: 'Paid partnership (TikTok)',
  brandOrganic: 'Promotes your own business (TikTok)',
};

export default function Posts() {
  const [form, setForm] = useState<Query>(EMPTY_QUERY);
  const [query, setQuery] = useState<Query>(EMPTY_QUERY);
  const [load, setLoad] = useState<Load>({ kind: 'loading' });
  const [reloadToken, setReloadToken] = useState(0);

  const [expanded, setExpanded] = useState<readonly string[]>([]);
  const [details, setDetails] = useState<Record<string, Detail>>({});
  const [confirming, setConfirming] = useState<string | null>(null);
  const [cancelBusy, setCancelBusy] = useState<string | null>(null);
  const [releaseBusy, setReleaseBusy] = useState<string | null>(null);
  const [releaseError, setReleaseError] = useState<Record<string, string>>({});
  const [cancelError, setCancelError] = useState<Record<string, string>>({});
  /* The row whose slot is being edited, the text in its field, and what went wrong. One row at a
     time, like the cancel confirmation, because two open editors in one table is two places a
     customer can lose what they typed. */
  const [moving, setMoving] = useState<string | null>(null);
  const [moveText, setMoveText] = useState('');
  const [moveBusy, setMoveBusy] = useState<string | null>(null);
  const [moveError, setMoveError] = useState<Record<string, string>>({});
  /* The row whose words are being edited, the two fields, and what went wrong. One row at a time
     for the same reason the move is: two open editors is two places to lose what you typed. The
     hashtags are held as the raw string the customer sees rather than as an array, so a half-typed
     tag is not reformatted under the cursor. */
  const [editing, setEditing] = useState<string | null>(null);
  const [editCaption, setEditCaption] = useState('');
  const [editTags, setEditTags] = useState('');
  /*
    The ViceVox words and settings this editor holds. Sent whole on save, as `PATCH /posts/{id}`
    expects, so what is on screen is what is stored.
  */
  const [editCopy, setEditCopy] = useState<CopyDraft>(EMPTY_DRAFT);
  /*
    The five declarations this editor holds, sent as the whole object on save. Held as
    `DeclarationState` so `null` stays "not stated" and is never sent as `false`.
  */
  const [editDeclarations, setEditDeclarations] = useState<DeclarationState>(NOTHING_STATED);
  const [editBusy, setEditBusy] = useState<string | null>(null);
  const [editError, setEditError] = useState<Record<string, string>>({});
  const [announcement, setAnnouncement] = useState('');

  const [composerOpen, setComposerOpen] = useState(false);
  const dirtyRef = useRef(false);

  const resultsRef = useRef<HTMLHeadingElement>(null);
  const movedRef = useRef(false);
  const jumpedRef = useRef(false);
  const [wanted, setWanted] = useState<string | null>(null);

  /*
    The reader's timezone, read after mount. The page is prerendered, so UTC is the placeholder
    until the browser knows.
  */
  const [localZone, setLocalZone] = useState<string | null>(null);
  useEffect(() => setLocalZone(browserTimeZone()), []);
  const zone = localZone ?? 'UTC';

  /* See the note in `Calendar.tsx`: the selected brand lives in the URL, and a list that
     ignored it would show another workspace's posts under this workspace's name. */
  const workspaceId = useMemo(() => currentWorkspaceId(), []);

  // ── the list ───────────────────────────────────────────────────────────

  useEffect(() => {
    const controller = new AbortController();
    setLoad({ kind: 'loading' });

    const path = withWorkspace(`${API_V1}/posts?${queryString(query)}`, workspaceId);

    apiRequest<unknown>('GET', path, { signal: controller.signal })
      .then((data) => {
        const posts = Array.isArray(data)
          ? data.map(parsePost).filter((post): post is PostView => post !== null)
          : [];
        setLoad({ kind: 'ready', posts });
      })
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setLoad({ kind: 'error', message: apiErrorMessage(error), signIn: needsAccount(error) });
      });

    return () => controller.abort();
  }, [query, reloadToken, workspaceId]);

  /*
    `/app/posts?post=<id>`, where every calendar entry points. Read after mount to avoid a
    hydration mismatch with the prerendered page.
  */
  useEffect(() => {
    const asked = new URLSearchParams(window.location.search).get('post');
    if (asked) setWanted(asked);
  }, []);

  const fetchDetail = useCallback(async (id: string) => {
    setDetails((current) => ({ ...current, [id]: { kind: 'loading' } }));
    try {
      const data = await apiRequest<unknown>('GET', `${API_V1}/posts/${encodeURIComponent(id)}`);
      const post = parsePost(data);
      setDetails((current) => ({
        ...current,
        [id]: post
          ? { kind: 'ready', post }
          : { kind: 'error', message: 'Looptake returned a post this screen could not read.' },
      }));
    } catch (error) {
      setDetails((current) => ({ ...current, [id]: { kind: 'error', message: apiErrorMessage(error) } }));
    }
  }, []);

  const toggleRow = useCallback(
    (id: string) => {
      // The fetch is decided here rather than inside the updater: a state updater must be pure,
      // and one that starts a request runs it twice the moment React replays it.
      const open = expanded.includes(id);
      if (!open && !details[id]) void fetchDetail(id);
      setExpanded((current) =>
        current.includes(id) ? current.filter((value) => value !== id) : [...current, id],
      );
    },
    [expanded, details, fetchDetail],
  );

  // The row a calendar entry asked for: opened, fetched and focused, once, after the list that
  // contains it has arrived.
  useEffect(() => {
    if (!wanted || jumpedRef.current || load.kind !== 'ready') return;
    if (!load.posts.some((post) => post.id === wanted)) return;
    jumpedRef.current = true;
    setExpanded((current) => (current.includes(wanted) ? current : [...current, wanted]));
    void fetchDetail(wanted);
    queueMicrotask(() => {
      const button = document.getElementById(`lt-post-toggle-${wanted}`);
      button?.focus();
      button?.scrollIntoView({ block: 'center', behavior: 'auto' });
    });
  }, [wanted, load, fetchDetail]);

  useEffect(() => {
    if (!movedRef.current) return;
    movedRef.current = false;
    resultsRef.current?.focus();
  }, [query]);

  // ── filters and paging ─────────────────────────────────────────────────

  const applyFilters = useCallback(
    (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      movedRef.current = true;
      setQuery({ ...form, page: 1 });
    },
    [form],
  );

  const clearFilters = useCallback(() => {
    movedRef.current = true;
    setForm(EMPTY_QUERY);
    setQuery(EMPTY_QUERY);
  }, []);

  const changePage = useCallback((by: number) => {
    movedRef.current = true;
    setQuery((current) => ({ ...current, page: Math.max(1, current.page + by) }));
  }, []);

  // ── cancelling ─────────────────────────────────────────────────────────

  const patchPost = useCallback((id: string, status: string) => {
    setLoad((current) => {
      if (current.kind !== 'ready') return current;
      return {
        kind: 'ready',
        posts: current.posts.map((post) => (post.id === id ? { ...post, status } : post)),
      };
    });
    setDetails((current) => {
      const existing = current[id];
      if (!existing || existing.kind !== 'ready') return current;
      return { ...current, [id]: { kind: 'ready', post: { ...existing.post, status } } };
    });
  }, []);

  /**
   * Write the fields a move or an edit changes back onto the row and its open detail, including a
   * re-opened approval. Separate from [`patchPost`], which only moves the status.
   */
  const patchPostFields = useCallback(
    (
      id: string,
      patch: Partial<
        Pick<
          PostView,
          | 'status'
          | 'scheduledTime'
          | 'timezone'
          | 'approval'
          | 'caption'
          | 'hashtags'
          | 'perPlatform'
          | 'declarations'
        >
      >,
    ) => {
      setLoad((current) => {
        if (current.kind !== 'ready') return current;
        return {
          kind: 'ready',
          posts: current.posts.map((post) => (post.id === id ? { ...post, ...patch } : post)),
        };
      });
      setDetails((current) => {
        const existing = current[id];
        if (!existing || existing.kind !== 'ready') return current;
        return { ...current, [id]: { kind: 'ready', post: { ...existing.post, ...patch } } };
      });
    },
    [],
  );

  /**
   * Move one post to the instant in its editor. The zone is the post's own, so a 9am post stays
   * 9am for a colleague elsewhere; a post with no zone falls back to the reader's.
   */
  const movePost = useCallback(
    async (post: PostView) => {
      const postZone = post.timezone ?? zone;
      const at = fromLocalInput(moveText, postZone);
      if (!at) {
        setMoveError((current) => ({ ...current, [post.id]: 'That is not a date and time.' }));
        return;
      }
      setMoveBusy(post.id);
      setMoveError((current) => {
        const next = { ...current };
        delete next[post.id];
        return next;
      });
      try {
        // Typed fields, not `Record<string, string>`, so passing this as the whole options
        // argument is a type error rather than a request with no body.
        const body: { scheduledTime: string; timezone?: string } = { scheduledTime: at };
        if (!post.timezone) body.timezone = postZone;
        const data = await apiRequest<unknown>(
          'POST',
          `${API_V1}/posts/${encodeURIComponent(post.id)}/reschedule`,
          { body },
        );
        const moved = parsePost(data);
        if (!moved) {
          // The API answered 200 with a body this reader cannot make a post out of. Saying so is
          // the honest outcome: the move may well have happened, so the list is reloaded rather
          // than patched from a guess.
          setMoving(null);
          setReloadToken((n) => n + 1);
          setAnnouncement(`Post ${post.id} was moved. Reloading the list to show its new time.`);
          return;
        }
        patchPostFields(post.id, {
          status: moved.status,
          scheduledTime: moved.scheduledTime,
          timezone: moved.timezone,
          approval: moved.approval,
        });
        setMoving(null);
        // The sentence names the re-opened approval when there is one, because that is the half a
        // customer would otherwise learn from a post that quietly did not go out: moving a slot a
        // reviewer agreed to withdraws their yes, and the API says so in the body nobody reads.
        const reopened =
          approvalState(post.approval) === 'approved' && approvalState(moved.approval) === 'pending';
        setAnnouncement(
          `Post ${post.id} now publishes ${formatStamp(moved.scheduledTime, moved.timezone ?? postZone) ?? 'at its new time'}.` +
            (reopened ? ' Its approval was re-opened, so it will not publish until somebody agrees again.' : ''),
        );
        queueMicrotask(() => document.getElementById(`lt-post-move-${post.id}`)?.focus());
      } catch (error) {
        setMoveError((current) => ({ ...current, [post.id]: apiErrorMessage(error) }));
      } finally {
        setMoveBusy(null);
      }
    },
    [moveText, patchPostFields, zone],
  );

  /**
   * Save the words in one post's editor. Both fields are sent; the API compares with what is
   * stored, so an unchanged caption does not withdraw an approval. Hashtags go through
   * `normaliseHashtags`, as in the composer.
   */
  const editPost = useCallback(
    async (post: PostView) => {
      setEditBusy(post.id);
      setEditError((current) => {
        const next = { ...current };
        delete next[post.id];
        return next;
      });
      try {
        const tags = normaliseHashtags(editTags);
        const chosen = postRuleNetworks(post);
        const written = perPlatformBody(editCopy, normaliseHashtags);
        /*
          The composer's declaration check, applied before the request. This is also the only
          screen where older posts with no declarations can be disclosed. Returns `{}` for a post
          with no TikTok, Instagram or YouTube account.
        */
        const problems = declarationProblems(editDeclarations, chosen);
        const missing = Object.values(problems)[0];
        if (missing) {
          setEditError((current) => ({ ...current, [post.id]: missing }));
          return;
        }
        const data = await apiRequest<unknown>(
          'PATCH',
          `${API_V1}/posts/${encodeURIComponent(post.id)}`,
          {
            body: {
              caption: editCaption.trim(),
              hashtags: [...tags],
              // Always present, and `{}` when nothing is written — omitting it would leave whatever
              // is stored alone, so a customer who unticks the box would press Save and watch
              // nothing happen.
              perPlatform: written ?? {},
              // All five, `null` included: the field replaces the object, so a missing key would
              // be a withdrawal. Narrowed to this post's networks.
              declarations: declarationsReplacement(editDeclarations, chosen),
            },
          },
        );
        const saved = parsePost(data);
        if (!saved) {
          // A 200 this reader cannot make a post out of. The write may well have happened, so the
          // list is reloaded rather than patched from a guess — the same answer the move gives.
          setEditing(null);
          setReloadToken((n) => n + 1);
          setAnnouncement(`Post ${post.id} was edited. Reloading the list to show its new text.`);
          return;
        }
        patchPostFields(post.id, {
          caption: saved.caption,
          hashtags: saved.hashtags,
          perPlatform: saved.perPlatform,
          declarations: saved.declarations,
          approval: saved.approval,
        });
        setEditing(null);
        // The sentence names the re-opened approval when there is one, because that is the half a
        // customer would otherwise learn from a post that quietly did not go out.
        const reopened =
          approvalState(post.approval) === 'approved' && approvalState(saved.approval) === 'pending';
        setAnnouncement(
          `Post ${post.id} now reads: ${saved.caption ?? 'no caption'}.` +
            (reopened
              ? ' Its approval was re-opened, so it will not publish until somebody agrees to the new text.'
              : ''),
        );
        queueMicrotask(() => document.getElementById(`lt-post-edit-${post.id}`)?.focus());
      } catch (error) {
        setEditError((current) => ({ ...current, [post.id]: apiErrorMessage(error) }));
      } finally {
        setEditBusy(null);
      }
    },
    [editCaption, editCopy, editDeclarations, editTags, patchPostFields],
  );

  const cancelPost = useCallback(
    async (post: PostView) => {
      setCancelBusy(post.id);
      setCancelError((current) => {
        const next = { ...current };
        delete next[post.id];
        return next;
      });
      try {
        await apiRequest<unknown>('DELETE', `${API_V1}/posts/${encodeURIComponent(post.id)}`);
        patchPost(post.id, 'cancelled');
        setConfirming(null);
        setAnnouncement(`Post ${post.id} is cancelled. It will not publish.`);
        // Return focus to the control that started this, now disabled with its reason, so a
        // keyboard user is not dropped at the top of the page.
        queueMicrotask(() => document.getElementById(`lt-post-cancel-${post.id}`)?.focus());
      } catch (error) {
        setCancelError((current) => ({ ...current, [post.id]: apiErrorMessage(error) }));
      } finally {
        setCancelBusy(null);
      }
    },
    [patchPost],
  );

  /**
   * Release one held draft: `POST /posts/{id}/publish`, with no body.
   * The API picks `queued` or `scheduled` from the stored slot, so the row is patched from the
   * answer.
   */
  const releasePost = useCallback(
    async (post: PostView) => {
      setReleaseBusy(post.id);
      setReleaseError((current) => {
        const next = { ...current };
        delete next[post.id];
        return next;
      });
      try {
        const data = await apiRequest<unknown>(
          'POST',
          `${API_V1}/posts/${encodeURIComponent(post.id)}/publish`,
          { body: {} },
        );
        const released = parsePost(data);
        if (!released) {
          setReloadToken((n) => n + 1);
          setAnnouncement(`Post ${post.id} was published. Reloading the list to show where it went.`);
          return;
        }
        patchPostFields(post.id, {
          status: released.status,
          scheduledTime: released.scheduledTime,
          timezone: released.timezone,
          approval: released.approval,
        });
        // The sentence names the approval when the release landed in one, because that is the half
        // a customer would otherwise learn from a post that quietly did not go out: a draft saved
        // in a workspace that demands approval is released into `pending` and waits for a human.
        const waiting = isUndecided(released.approval);
        setAnnouncement(
          released.status === 'scheduled'
            ? `Post ${post.id} is released and publishes ${formatStamp(released.scheduledTime, released.timezone ?? zone) ?? 'at the time on it'}.`
            : `Post ${post.id} is released and publishes as soon as its render finishes.`,
        );
        if (waiting) {
          setAnnouncement(
            `Post ${post.id} is released, and it will not publish until somebody with approval rights agrees.`,
          );
        }
        queueMicrotask(() => document.getElementById(`lt-post-publish-${post.id}`)?.focus());
      } catch (error) {
        setReleaseError((current) => ({ ...current, [post.id]: apiErrorMessage(error) }));
      } finally {
        setReleaseBusy(null);
      }
    },
    [patchPostFields, zone],
  );

  const closeComposer = useCallback(() => {
    setComposerOpen(false);
    if (dirtyRef.current) {
      dirtyRef.current = false;
      setReloadToken((n) => n + 1);
    }
  }, []);

  /*
    The declaration refusals for the open editor, computed once. `{}` when no editor is open, the
    detail has not arrived, or the post asks no declarations.
  */
  const openDetail = editing ? details[editing] : undefined;
  const openPost = openDetail?.kind === 'ready' ? openDetail.post : null;
  const editProblems: Record<string, string> = openPost
    ? declarationProblems(editDeclarations, postRuleNetworks(openPost))
    : {};

  const posts = load.kind === 'ready' ? load.posts : [];
  const hasFilters = query.status !== 'all' || query.from !== '' || query.to !== '';
  const hasNext = posts.length === LIMIT;

  const columnCount = 6;

  const rows = useMemo(
    () =>
      posts.map((post) => ({
        post,
        word: postStatusWord(post.status),
        renderWord: post.renderStatus ? renderStatusWord(post.renderStatus) : null,
        approvalBadge: approvalWord(post.approval),
        platforms: postNetworks(post),
        blocked: cancelBlockedReason(post),
        moveBlocked: moveBlockedReason(post),
        releaseBlocked: releaseBlockedReason(post),
      })),
    [posts],
  );

  /*
    How many rows on this page are waiting on approval. A count of this page only, and the
    sentence says so.
  */
  const undecidedHere = rows.filter(({ post }) => isUndecided(post.approval)).length;

  return (
    <div className="lt-screen lt-posts-screen">
      <div className="lt-screen-head">
        <div>
          <h1>Posts</h1>
          <p>
            Every post and what it did on each account. Open a row for the permalinks, the errors
            and the analytics the platforms reported.{' '}
            {localZone ? (
              <>
                Times are shown in <strong>{localZone}</strong>.
              </>
            ) : (
              'Times are shown in your own timezone.'
            )}
          </p>
        </div>
        <div className="lt-cluster">
          {/* The bulk import entry, a quiet button beside the composer. */}
          <a className="lt-btn lt-btn-quiet" href="/app/import">
            Import a spreadsheet
          </a>
          <button className="lt-btn lt-btn-primary" type="button" onClick={() => setComposerOpen(true)}>
            New post
          </button>
        </div>
      </div>

      <ViceVoxPrompt surface="calendar" />

      <form className="lt-toolbar lt-posts-filters" onSubmit={applyFilters}>
        <div className="lt-field">
          <label htmlFor="lt-posts-status">Status</label>
          <select
            className="lt-input"
            id="lt-posts-status"
            value={form.status}
            onChange={(event) => setForm((current) => ({ ...current, status: event.target.value }))}
          >
            {STATUS_FILTERS.map((option) => (
              <option value={option.value} key={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </div>

        <div className="lt-field lt-posts-date">
          <label htmlFor="lt-posts-from">Scheduled from</label>
          <input
            className="lt-input lt-num"
            id="lt-posts-from"
            type="date"
            value={form.from}
            onChange={(event) => setForm((current) => ({ ...current, from: event.target.value }))}
          />
        </div>

        <div className="lt-field lt-posts-date">
          <label htmlFor="lt-posts-to">to</label>
          <input
            className="lt-input lt-num"
            id="lt-posts-to"
            type="date"
            value={form.to}
            onChange={(event) => setForm((current) => ({ ...current, to: event.target.value }))}
            aria-describedby="lt-posts-range-note"
          />
        </div>

        {/* Apply always; Clear only once there is something to clear. */}
        <div className="lt-cluster lt-posts-apply">
          <button className="lt-btn lt-btn-quiet lt-btn-sm" type="submit">
            Apply filters
          </button>
          {hasFilters && (
            <button className="lt-btn lt-btn-ghost lt-btn-sm" type="button" onClick={clearFilters}>
              Clear
            </button>
          )}
        </div>

        <p className="lt-label lt-faint lt-toolbar-note" id="lt-posts-range-note">
          Both days are included, and both are read in UTC.
        </p>
      </form>

      <h2 className="lt-results" ref={resultsRef} tabIndex={-1}>
        {hasFilters ? 'Filtered posts' : 'All posts'}
        <span className="lt-label lt-faint lt-posts-page">
          {' '}
          page {query.page}
        </span>
      </h2>

      <p className="lt-sr-only" role="status">
        {load.kind === 'loading' && 'Loading posts.'}
        {load.kind === 'ready' && `${load.posts.length} posts on page ${query.page}.`}
        {load.kind === 'error' && `Posts could not be loaded. ${load.message}`}
        {announcement}
      </p>

      {/* Only when this page holds one; says "on this page", since `GET /posts` cannot filter on approval. */}
      {undecidedHere > 0 && (
        <div className="lt-alert lt-posts-waiting" role="note">
          <p>
            {undecidedHere} post
            {undecidedHere === 1 ? ' on this page is' : 's on this page are'} waiting on a decision.
            Until somebody makes it, they pass their scheduled times without publishing and without
            failing. <a href="/app/approvals">Open the approval queue</a>.
          </p>
        </div>
      )}

      {/* The table's own shape: disclosure, 9:16 thumb, two lines, the date, a badge, icons, actions. */}
      {load.kind === 'loading' && (
        <div className="lt-posts-skel" aria-hidden="true">
          <div className="lt-posts-skel-head" />
          {Array.from({ length: 6 }, (_, index) => (
            <div className="lt-posts-skel-row" key={index}>
              <span className="lt-skel lt-posts-skel-toggle" />
              <span className="lt-skel lt-posts-skel-thumb" />
              <span className="lt-posts-skel-text">
                <span className="lt-skel" />
                <span className="lt-skel" />
              </span>
              <span className="lt-skel lt-posts-skel-date" />
              <span className="lt-skel lt-posts-skel-badge" />
              <span className="lt-skel lt-posts-skel-acts" />
            </div>
          ))}
        </div>
      )}

      {load.kind === 'error' && (
        <div className="lt-error" role="alert">
          <p className="lt-error-title">The post list did not load.</p>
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
      {load.kind === 'ready' && posts.length === 0 && (
        <Empty
          title={hasFilters ? 'No posts match these filters.' : 'No posts yet.'}
          media={EMPTY_MEDIA.posts}
          action={
            <div className="lt-cluster">
              {hasFilters ? (
                <button className="lt-btn lt-btn-quiet" type="button" onClick={clearFilters}>
                  Clear the filters
                </button>
              ) : query.page > 1 ? (
                <button className="lt-btn lt-btn-quiet" type="button" onClick={() => changePage(-1)}>
                  Back a page
                </button>
              ) : (
                <button className="lt-btn lt-btn-primary" type="button" onClick={() => setComposerOpen(true)}>
                  Create the first post
                </button>
              )}
              {/* The empty state is exactly where somebody with a file already written is standing. */}
              <a className="lt-btn lt-btn-quiet" href="/app/import">
                Import a spreadsheet
              </a>
              <a className="lt-btn lt-btn-quiet" href="/app/calendar">
                Open the calendar
              </a>
            </div>
          }
        >
          {hasFilters
            ? 'The filters are working; there is simply nothing in that range with that status. Clear them to see everything.'
            : query.page > 1
              ? 'This page is past the end of the list. Go back a page.'
              : 'A post is a piece of content, one or more connected accounts, and a time. Create one here, or let an automation fill a month of them.'}
        </Empty>
      )}

      {load.kind === 'ready' && posts.length > 0 && (
        <div className="lt-table-wrap" tabIndex={0} role="region" aria-label="Posts, scrolls sideways">
          <table className="lt-table lt-posts-table">
            <caption className="lt-sr-only">
              Posts on page {query.page}. Each row opens to show what happened on each account.
            </caption>
            <thead>
              <tr>
                <th scope="col">
                  <span className="lt-sr-only">Open the row</span>
                </th>
                <th scope="col">Post</th>
                <th scope="col">Scheduled</th>
                <th scope="col">Status</th>
                <th scope="col">Accounts</th>
                <th scope="col">Actions</th>
              </tr>
            </thead>
            <tbody>
              {rows.map(
                ({
                  post,
                  word,
                  renderWord,
                  approvalBadge,
                  platforms,
                  blocked,
                  moveBlocked,
                  releaseBlocked,
                }) => {
                const open = expanded.includes(post.id);
                const detail = details[post.id];
                const postZone = post.timezone ?? zone;
                const stamp = formatStamp(post.scheduledTime, postZone);
                const reasonId = `lt-post-reason-${post.id}`;
                const moveReasonId = `lt-post-move-reason-${post.id}`;
                const releaseReasonId = `lt-post-publish-reason-${post.id}`;
                const editReasonId = `lt-post-edit-reason-${post.id}`;
                /* Off the fetched detail rather than the list row when there is one: the two carry
                   the same target statuses, and the detail is the copy the editor is opened from,
                   so the reason on the button and the text in the fields come from one reading. */
                const editBlocked = editBlockedReason(
                  detail?.kind === 'ready' ? detail.post : post,
                );

                return [
                  <tr key={post.id} className={open ? 'lt-post-row lt-post-row-open' : 'lt-post-row'}>
                    <td className="lt-post-toggle-cell">
                      <button
                        className="lt-btn lt-btn-quiet lt-btn-sm lt-toggle"
                        id={`lt-post-toggle-${post.id}`}
                        type="button"
                        aria-expanded={open}
                        aria-controls={`lt-post-detail-${post.id}`}
                        onClick={() => toggleRow(post.id)}
                      >
                        {/* The site's disclosure mark (as in `FaqList.astro`): a plus that turns into an x when open. */}
                        <svg
                          className="lt-toggle-mark"
                          width="14"
                          height="14"
                          viewBox="0 0 14 14"
                          fill="none"
                          aria-hidden="true"
                          focusable="false"
                        >
                          <path
                            d="M7 1.5v11M1.5 7h11"
                            stroke="currentColor"
                            strokeWidth="1.5"
                            strokeLinecap="round"
                          />
                        </svg>
                        <span className="lt-sr-only">
                          {open ? 'Hide' : 'Show'} the per-account results for {post.id}
                        </span>
                      </button>
                    </td>

                    <td>
                      <div className="lt-post-cell">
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
                        <span>
                          <span className="lt-post-caption">
                            {post.caption ?? post.format ?? 'Untitled post'}
                          </span>
                          <span className="lt-label lt-faint lt-mono lt-post-id">{post.id}</span>
                        </span>
                      </div>
                    </td>

                    <td className="lt-num lt-post-when">
                      {stamp ?? 'Not scheduled'}
                      {post.schedule === 'asap' && (
                        <span className="lt-label lt-faint lt-post-asap">as soon as ready</span>
                      )}
                    </td>

                    <td>
                      <span className="lt-post-badges">
                        <span className={badgeClass(word.tone)}>{word.label}</span>
                        {renderWord && (
                          <span className={badgeClass(renderWord.tone)}>{renderWord.label}</span>
                        )}
                        {/* The approval word, when the payload carried one. No badge means nothing is waiting. */}
                        {approvalBadge && (
                          <span className={badgeClass(approvalBadge.tone)}>{approvalBadge.label}</span>
                        )}
                      </span>
                    </td>

                    <td className="lt-post-accounts">
                      <span className="lt-plats">
                        {platforms.length === 0 ? (
                          <span className="lt-label lt-faint">None recorded</span>
                        ) : (
                          platforms.map((platform) => <NetworkMark network={platform} key={platform} />)
                        )}
                      </span>
                      <span className="lt-label lt-faint lt-post-count">
                        {post.targets.length} account
                        {post.targets.length === 1 ? '' : 's'}
                      </span>
                    </td>

                    <td className="lt-post-acts">
                      {moving === post.id ? (
                        /*
                          The move editor. The zone is the post's own and is shown, not editable.
                        */
                        <div className="lt-alert lt-confirm">
                          <label className="lt-label" htmlFor={`lt-post-at-${post.id}`}>
                            New time, in {postZone}
                          </label>
                          <input
                            className="lt-input"
                            id={`lt-post-at-${post.id}`}
                            type="datetime-local"
                            value={moveText}
                            onChange={(event) => setMoveText(event.target.value)}
                          />
                          {approvalState(post.approval) === 'approved' && (
                            <p className="lt-label lt-faint">
                              This post is approved. Moving it puts the decision back in the review
                              queue, because a reviewer agreed to the time it holds now.
                            </p>
                          )}
                          <div className="lt-cluster">
                            <button
                              className="lt-btn lt-btn-quiet lt-btn-sm"
                              id={`lt-post-move-save-${post.id}`}
                              type="button"
                              onClick={() => void movePost(post)}
                              aria-busy={moveBusy === post.id}
                            >
                              {moveBusy === post.id ? 'Moving' : 'Move it'}
                            </button>
                            <button
                              className="lt-btn lt-btn-ghost lt-btn-sm"
                              type="button"
                              onClick={() => {
                                setMoving(null);
                                queueMicrotask(() =>
                                  document.getElementById(`lt-post-move-${post.id}`)?.focus(),
                                );
                              }}
                            >
                              Leave it
                            </button>
                          </div>
                          {moveError[post.id] && (
                            <p className="lt-field-msg" role="alert">
                              {moveError[post.id]}
                            </p>
                          )}
                        </div>
                      ) : confirming === post.id ? (
                        <div className="lt-alert lt-confirm">
                          <p>
                            Cancel this post? It will not publish to{' '}
                            <span className="lt-num">{post.targets.length}</span> account
                            {post.targets.length === 1 ? '' : 's'}. Nothing is charged, and the
                            content stays in your library to schedule again.
                          </p>
                          <div className="lt-cluster">
                            <button
                              className="lt-btn lt-btn-quiet lt-btn-sm"
                              id={`lt-post-confirm-${post.id}`}
                              type="button"
                              onClick={() => void cancelPost(post)}
                              aria-busy={cancelBusy === post.id}
                            >
                              {cancelBusy === post.id ? 'Cancelling' : 'Yes, cancel it'}
                            </button>
                            <button
                              className="lt-btn lt-btn-ghost lt-btn-sm"
                              type="button"
                              onClick={() => {
                                setConfirming(null);
                                queueMicrotask(() =>
                                  document.getElementById(`lt-post-cancel-${post.id}`)?.focus(),
                                );
                              }}
                            >
                              Keep it
                            </button>
                          </div>
                        </div>
                      ) : (
                        <div className="lt-post-actions">
                          {/*
                            Publish, Move and Cancel, never hidden; `aria-disabled` with the reason
                            when a row cannot use one. Move and Cancel accept every open status;
                            Publish only a held `draft`, so it comes first on the row where it is live.
                            The reason shows beside the button on hover and focus.
                          */}
                          <button
                            className="lt-btn lt-btn-quiet lt-btn-sm"
                            data-act="publish"
                            id={`lt-post-publish-${post.id}`}
                            type="button"
                            aria-disabled={releaseBlocked !== null}
                            aria-describedby={releaseBlocked ? releaseReasonId : undefined}
                            aria-busy={releaseBusy === post.id}
                            onClick={() => {
                              if (releaseBlocked) return;
                              void releasePost(post);
                            }}
                          >
                            {releaseBusy === post.id ? 'Publishing' : 'Publish'}
                          </button>
                          <button
                            className="lt-btn lt-btn-quiet lt-btn-sm"
                            data-act="move"
                            id={`lt-post-move-${post.id}`}
                            type="button"
                            aria-disabled={moveBlocked !== null}
                            aria-describedby={moveBlocked ? moveReasonId : undefined}
                            onClick={() => {
                              if (moveBlocked) return;
                              setMoveText(toLocalInput(post.scheduledTime, postZone));
                              setConfirming(null);
                              setMoving(post.id);
                              queueMicrotask(() =>
                                document.getElementById(`lt-post-at-${post.id}`)?.focus(),
                              );
                            }}
                          >
                            Move
                          </button>
                          <button
                            className="lt-btn lt-btn-quiet lt-btn-sm"
                            data-act="cancel"
                            id={`lt-post-cancel-${post.id}`}
                            type="button"
                            aria-disabled={blocked !== null}
                            aria-describedby={blocked ? reasonId : undefined}
                            onClick={() => {
                              if (blocked) return;
                              setConfirming(post.id);
                              // The question replaces the button that asked it, so focus has to
                              // follow it or the keyboard lands on nothing.
                              queueMicrotask(() =>
                                document.getElementById(`lt-post-confirm-${post.id}`)?.focus(),
                              );
                            }}
                          >
                            Cancel
                          </button>
                          {releaseBlocked && (
                            <span className="lt-label lt-cancel-reason" data-why="publish" id={releaseReasonId}>
                              {releaseBlocked}
                            </span>
                          )}
                          {moveBlocked && (
                            <span className="lt-label lt-cancel-reason" data-why="move" id={moveReasonId}>
                              {moveBlocked}
                            </span>
                          )}
                          {blocked && (
                            <span className="lt-label lt-cancel-reason" data-why="cancel" id={reasonId}>
                              {blocked}
                            </span>
                          )}
                        </div>
                      )}
                      {releaseError[post.id] && (
                        <p className="lt-field-msg" role="alert">
                          {releaseError[post.id]} Reload the list to see whether it was released.
                        </p>
                      )}
                      {cancelError[post.id] && (
                        <p className="lt-field-msg" role="alert">
                          {cancelError[post.id]} Reload the list to see where it got to.
                        </p>
                      )}
                    </td>
                  </tr>,

                  <tr
                    key={`${post.id}-detail`}
                    id={`lt-post-detail-${post.id}`}
                    className="lt-detail-row"
                    hidden={!open}
                  >
                    <td colSpan={columnCount}>
                      {detail?.kind === 'loading' && (
                        <p className="lt-comp-loading" role="status">
                          <span className="lt-skel lt-skel-line" aria-hidden="true" />
                          Reading the per-account results.
                        </p>
                      )}

                      {detail?.kind === 'error' && (
                        <div className="lt-alert" role="alert">
                          <p>{detail.message}</p>
                          <button
                            className="lt-btn lt-btn-quiet lt-btn-sm"
                            type="button"
                            onClick={() => void fetchDetail(post.id)}
                          >
                            Try again
                          </button>
                        </div>
                      )}

                      {detail?.kind === 'ready' && (
                        <div className="lt-detail">
                          <div className="lt-detail-words">
                            {editing === post.id ? (
                              /*
                                The text editor: caption and tags, which platforms count together.
                                API refusals name the platform and limit and are shown verbatim.
                              */
                              <div className="lt-alert lt-confirm">
                                <label className="lt-label" htmlFor={`lt-post-caption-${post.id}`}>
                                  Caption
                                </label>
                                <textarea
                                  className="lt-input"
                                  id={`lt-post-caption-${post.id}`}
                                  rows={5}
                                  value={editCaption}
                                  onChange={(event) => setEditCaption(event.target.value)}
                                />
                                <label className="lt-label" htmlFor={`lt-post-tags-${post.id}`}>
                                  Hashtags
                                </label>
                                <input
                                  className="lt-input"
                                  id={`lt-post-tags-${post.id}`}
                                  value={editTags}
                                  onChange={(event) => setEditTags(event.target.value)}
                                  aria-describedby={`lt-post-tags-note-${post.id}`}
                                />
                                <p className="lt-label lt-faint" id={`lt-post-tags-note-${post.id}`}>
                                  Separated by spaces or commas. They replace the whole list, and
                                  they count towards each platform’s caption limit, because the
                                  platform receives one string.
                                </p>
                                {/*
                                  The post's own words for its ViceVox accounts. The field replaces
                                  the whole block, so unticking returns them to the caption on save.
                                */}
                                <div className="lt-post-copy">
                                  <label className="lt-label" htmlFor={`lt-post-copy-${post.id}`}>
                                    <input
                                      checked={editCopy.enabled}
                                      id={`lt-post-copy-${post.id}`}
                                      onChange={(event) =>
                                        setEditCopy((current) => (event.target.checked
                                          ? {
                                              ...current,
                                              enabled: true,
                                              caption: editCaption,
                                              hashtags: editTags,
                                              title: null,
                                            }
                                          : { ...current, ...EMPTY_DRAFT }))
                                      }
                                      type="checkbox"
                                    />{' '}
                                    Write separately for these accounts
                                  </label>
                                  {editCopy.enabled && (
                                    <div className="lt-post-copy-fields">
                                      {/*
                                        Placeholders show the post's own text, which an empty box
                                        inherits, including unsaved edits above.
                                      */}
                                      <textarea
                                        aria-label="Their caption"
                                        className="lt-input"
                                        onChange={(event) =>
                                          setEditCopy((current) => ({ ...current, enabled: true, caption: event.target.value }))}
                                        placeholder={
                                          editCaption ||
                                          'Empty, and this post has no caption of its own'
                                        }
                                        rows={4}
                                        value={editCopy.caption ?? ''}
                                      />
                                      <input
                                        aria-label="Their hashtags"
                                        className="lt-input"
                                        onChange={(event) =>
                                          setEditCopy((current) => ({ ...current, enabled: true, hashtags: event.target.value }))}
                                        placeholder={editTags || 'retail inventory'}
                                        value={editCopy.hashtags ?? ''}
                                      />
                                      <input
                                        aria-label="Title"
                                        className="lt-input"
                                        onChange={(event) =>
                                          setEditCopy((current) => ({ ...current, enabled: true, title: event.target.value }))}
                                        placeholder="Title for YouTube, Pinterest and Reddit, or the first line of the caption"
                                        value={editCopy.title ?? ''}
                                      />
                                    </div>
                                  )}
                                  <PublicationFields
                                    networks={detail.post.targets.flatMap((target) => target.vicevoxPlatform ?? [])}
                                    draft={editCopy}
                                    onChange={(change) => setEditCopy((current) => ({ ...current, ...change }))}
                                  />
                                </div>
                                {/*
                                  The declarations editor. The object is replaced whole, so every
                                  applicable question is drawn.
                                */}
                                <div className="lt-field">
                                  <span className="lt-label">What you have declared</span>
                                  <DeclarationFields
                                    state={editDeclarations}
                                    setState={setEditDeclarations}
                                    chosen={postRuleNetworks(detail.post)}
                                    idPrefix={`lt-post-decl-${post.id}`}
                                    disabled={editBusy === post.id}
                                    problem={editProblems.declarations ?? null}
                                    aiProblem={editProblems.aiGenerated ?? null}
                                    syntheticProblem={editProblems.containsSyntheticMedia ?? null}
                                  />
                                </div>
                                {approvalState(detail.post.approval) === 'approved' && (
                                  <p className="lt-label lt-faint">
                                    This post is approved. Changing the caption, the hashtags, the
                                    accounts&rsquo; own words, or any of the declarations puts the
                                    decision back in the review queue, because a reviewer agreed to
                                    the post it is now. Saving it unchanged leaves the decision
                                    standing.
                                  </p>
                                )}
                                <div className="lt-cluster">
                                  <button
                                    className="lt-btn lt-btn-quiet lt-btn-sm"
                                    id={`lt-post-edit-save-${post.id}`}
                                    type="button"
                                    onClick={() => void editPost(detail.post)}
                                    aria-busy={editBusy === post.id}
                                  >
                                    {editBusy === post.id ? 'Saving' : 'Save the text'}
                                  </button>
                                  <button
                                    className="lt-btn lt-btn-ghost lt-btn-sm"
                                    type="button"
                                    onClick={() => {
                                      setEditing(null);
                                      queueMicrotask(() =>
                                        document.getElementById(`lt-post-edit-${post.id}`)?.focus(),
                                      );
                                    }}
                                  >
                                    Leave it
                                  </button>
                                </div>
                                {editError[post.id] && (
                                  <p className="lt-field-msg" role="alert">
                                    {editError[post.id]}
                                  </p>
                                )}
                              </div>
                            ) : (
                              <>
                                <p className="lt-detail-caption">
                                  {detail.post.caption ?? 'This post carries the caption its source was written with.'}
                                </p>
                                {detail.post.hashtags.length > 0 && (
                                  <p className="lt-label lt-faint">{detail.post.hashtags.join(' ')}</p>
                                )}
                                {/*
                                  The post's declarations, readable without the editor. Every
                                  applicable question is shown, including "not stated", narrowed by
                                  `declarationsReplacement`.
                                */}
                                {applicableFields(postRuleNetworks(detail.post)).length > 0 && (
                                  <ul className="lt-label lt-faint" role="list">
                                    {applicableFields(postRuleNetworks(detail.post)).map((declaration) => (
                                      <li key={declaration}>
                                        {DECLARATION_LABEL[declaration]}:{' '}
                                        {statedWord(detail.post.declarations[declaration])}
                                      </li>
                                    ))}
                                  </ul>
                                )}
                                {/* On every open row; `aria-disabled` with the reason when it cannot be used. */}
                                <p className="lt-cluster">
                                  <button
                                    className="lt-btn lt-btn-quiet lt-btn-sm"
                                    id={`lt-post-edit-${post.id}`}
                                    type="button"
                                    aria-disabled={editBlocked !== null}
                                    aria-describedby={editBlocked ? editReasonId : undefined}
                                    onClick={() => {
                                      if (editBlocked) return;
                                      setEditCaption(detail.post.caption ?? '');
                                      setEditTags(detail.post.hashtags.join(' '));
                                      // The set as stored, so opening the editor and saving it
                                      // unchanged sends back exactly what is there — and an edit
                                      // that replaces nothing leaves a reviewer's decision alone.
                                      setEditCopy(detail.post.perPlatform);
                                      // The same property for the declarations, and it matters more
                                      // there: a screen that opened them at "not stated" would turn
                                      // every typo fix into a withdrawal of a statement the customer
                                      // made, under a request they thought was about a caption.
                                      setEditDeclarations(detail.post.declarations);
                                      setEditing(post.id);
                                      queueMicrotask(() =>
                                        document
                                          .getElementById(`lt-post-caption-${post.id}`)
                                          ?.focus(),
                                      );
                                    }}
                                  >
                                    Edit the text
                                  </button>
                                  {editBlocked && (
                                    <span className="lt-label lt-faint" id={editReasonId}>
                                      {editBlocked}
                                    </span>
                                  )}
                                </p>
                              </>
                            )}
                            <p className="lt-label lt-faint">{postStatusWord(detail.post.status).meaning}</p>
                            <ApprovalRecord post={detail.post} zone={zone} />
                            <div className="lt-post-comments">
                              <p className="lt-label">Comments</p>
                              <Comments subjectType="post" subjectId={detail.post.id} />
                            </div>
                          </div>

                          {detail.post.targets.length === 0 ? (
                            <p className="lt-comp-empty lt-dim">
                              No account rows on this post yet. They appear once the post is
                              scheduled against an account.
                            </p>
                          ) : (
                            <ul className="lt-target-list">
                              {detail.post.targets.map((target, index) => {
                                const targetWord = targetStatusWord(target.status);
                                return (
                                  <li className="lt-target" key={`${target.accountId ?? 'target'}-${index}`}>
                                    <span className="lt-target-head">
                                      {target.vicevoxPlatform && <PlatformIcon platform={target.vicevoxPlatform} />}
                                      <span>{target.networkName}</span>
                                      <span className={badgeClass(targetWord.tone)}>
                                        {targetWord.label}
                                      </span>
                                      {(target.accountHandle ?? target.accountId) && (
                                        <span className="lt-label lt-faint">{target.accountHandle ?? target.accountId}</span>
                                      )}
                                    </span>

                                    {target.postUrl ? (
                                      <a href={target.postUrl} rel="noreferrer noopener" target="_blank">
                                        Open it on {target.networkName}
                                      </a>
                                    ) : (
                                      <span className="lt-label lt-faint">
                                        No permalink yet. One appears when the platform accepts the
                                        post.
                                      </span>
                                    )}

                                    {target.error && <p className="lt-target-error">{target.error}</p>}

                                    {target.analytics ? (
                                      <>
                                        <dl className="lt-metrics">
                                          <div>
                                            <dt>Views</dt>
                                            <dd>{count(target.analytics.views)}</dd>
                                          </div>
                                          <div>
                                            <dt>Likes</dt>
                                            <dd>{count(target.analytics.likes)}</dd>
                                          </div>
                                          <div>
                                            <dt>Comments</dt>
                                            <dd>{count(target.analytics.comments)}</dd>
                                          </div>
                                          <div>
                                            <dt>Shares</dt>
                                            <dd>{count(target.analytics.shares)}</dd>
                                          </div>
                                          <div>
                                            <dt>Saves</dt>
                                            <dd>{count(target.analytics.saves)}</dd>
                                          </div>
                                        </dl>
                                        <p className="lt-label lt-faint">
                                          {target.analytics.fetchedAt
                                            ? `Read through ViceVox on ${
                                                formatStamp(target.analytics.fetchedAt, zone) ?? 'an unknown date'
                                              }.`
                                            : 'ViceVox did not say when these were read.'}
                                        </p>
                                      </>
                                    ) : (
                                      <p className="lt-label lt-faint">
                                        No analytics yet. They arrive on a schedule once the post is
                                        live.
                                      </p>
                                    )}
                                  </li>
                                );
                              })}
                            </ul>
                          )}
                        </div>
                      )}
                    </td>
                  </tr>,
                ];
                },
              )}
            </tbody>
          </table>
        </div>
      )}

      {load.kind === 'ready' && (posts.length > 0 || query.page > 1) && (
        <nav className="lt-pager" aria-label="Post list pages">
          {/*
            The shared pager. `aria-disabled`, not `disabled`, so focus stays on Next when it
            reaches the last page; the handler guard makes it inert.
          */}
          <div className="lt-cluster">
            <button
              className="lt-btn lt-btn-quiet lt-btn-sm"
              type="button"
              onClick={() => {
                if (query.page > 1) changePage(-1);
              }}
              aria-disabled={query.page <= 1}
            >
              Previous
            </button>
            <button
              className="lt-btn lt-btn-quiet lt-btn-sm"
              type="button"
              onClick={() => {
                if (hasNext) changePage(1);
              }}
              aria-disabled={!hasNext}
            >
              Next
            </button>
          </div>
          <p className="lt-pager-count">
            Page {query.page}
            <span aria-hidden="true"> · </span>
            {posts.length} post{posts.length === 1 ? '' : 's'} here
          </p>
        </nav>
      )}

      <Composer
        open={composerOpen}
        onClose={closeComposer}
        onCreated={() => {
          dirtyRef.current = true;
        }}
        timezone={zone}
      />
    </div>
  );
}
