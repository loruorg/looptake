/**
 * Comments on a post: a thread with one level of replies.
 *
 * `CommentThread` is the shared view; the review page reuses it with its own submit. The default
 * export is the signed-in version on `/api/session/comments`. Authors delete their own comments,
 * admins and owners any.
 */
import { useId, useState } from 'react';
import type { FormEvent, ReactNode } from 'react';
import { SESSION_API, apiErrorMessage, apiRequest } from '../../lib/api';
import Mascot from './Mascot';
import { Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { bool, rows, str } from './parse';
import { agoLabel } from './format';

export interface Comment {
  readonly id: string;
  readonly parentId: string | null;
  readonly author: string;
  readonly authorKind: 'member' | 'reviewer';
  readonly authorId: string | null;
  readonly body: string;
  readonly deleted: boolean;
  readonly createdAt: string | null;
}

export function parseComment(item: unknown): Comment | null {
  const id = str(item, 'id');
  if (id === null) return null;
  return {
    id,
    parentId: str(item, 'parentId'),
    author: str(item, 'author') ?? 'Someone',
    authorKind: str(item, 'authorKind') === 'reviewer' ? 'reviewer' : 'member',
    authorId: str(item, 'authorId'),
    body: str(item, 'body') ?? '',
    deleted: bool(item, 'deleted'),
    createdAt: str(item, 'createdAt'),
  };
}

export function parseComments(data: unknown): readonly Comment[] {
  return rows(data)
    .map(parseComment)
    .filter((comment): comment is Comment => comment !== null);
}

/** Answers null on success, or the sentence to show. */
export type SubmitComment = (body: string, parentId: string | null) => Promise<string | null>;

interface FormProps {
  readonly label: string;
  readonly submitLabel: string;
  readonly parentId: string | null;
  readonly onSubmit: SubmitComment;
  readonly onDone?: () => void;
  readonly onCancel?: () => void;
}

function CommentForm({ label, submitLabel, parentId, onSubmit, onDone, onCancel }: FormProps) {
  const id = useId();
  const [body, setBody] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const text = body.trim();
    if (text.length === 0) {
      setError('Write something first.');
      return;
    }
    setBusy(true);
    setError(null);
    const failure = await onSubmit(text, parentId);
    setBusy(false);
    if (failure === null) {
      setBody('');
      onDone?.();
    } else {
      setError(failure);
    }
  }

  return (
    <form className="lt-comment-form" onSubmit={submit} noValidate>
      <label htmlFor={`${id}-body`} className="lt-sr-only">
        {label}
      </label>
      <textarea
        id={`${id}-body`}
        className="lt-input"
        rows={parentId === null ? 3 : 2}
        maxLength={4000}
        placeholder={label}
        value={body}
        onChange={(event) => setBody(event.target.value)}
      />
      <div className="lt-cluster">
        <button type="submit" className="lt-btn lt-btn-primary lt-btn-sm" aria-busy={busy}>
          {busy ? 'Sending' : submitLabel}
        </button>
        {onCancel && (
          <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={onCancel}>
            Cancel
          </button>
        )}
      </div>
      {error !== null && (
        <p className="lt-field-msg" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}

interface ThreadProps {
  readonly comments: readonly Comment[];
  readonly onSubmit: SubmitComment;
  /** Null hides the delete button on every comment. */
  readonly canDelete?: (comment: Comment) => boolean;
  readonly onDelete?: (comment: Comment) => Promise<string | null>;
  /** Drawn above the new-comment form, for the review page's name field. */
  readonly before?: ReactNode;
}

export function CommentThread({ comments, onSubmit, canDelete, onDelete, before }: ThreadProps) {
  const [replyTo, setReplyTo] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [deleteError, setDeleteError] = useState<{ id: string; message: string } | null>(null);

  const tops = comments.filter((comment) => comment.parentId === null);
  const repliesOf = (id: string) => comments.filter((comment) => comment.parentId === id);
  // A deleted comment stays only as the head of replies that still stand.
  const visible = tops.filter((comment) => !comment.deleted || repliesOf(comment.id).some((r) => !r.deleted));

  async function remove(comment: Comment) {
    if (!onDelete || deleting !== null) return;
    setDeleting(comment.id);
    setDeleteError(null);
    const failure = await onDelete(comment);
    setDeleting(null);
    if (failure !== null) setDeleteError({ id: comment.id, message: failure });
  }

  function item(comment: Comment, reply: boolean) {
    return (
      <li key={comment.id} className={reply ? 'lt-comment lt-comment-reply' : 'lt-comment'}>
        {comment.deleted ? (
          <p className="lt-label lt-faint">Comment deleted</p>
        ) : (
          <>
            <p className="lt-comment-head">
              <strong>{comment.author}</strong>
              {comment.authorKind === 'reviewer' && <span className="lt-badge">Reviewer</span>}
              <span className="lt-label lt-faint">{agoLabel(comment.createdAt, '')}</span>
            </p>
            <p className="lt-comment-body">{comment.body}</p>
            <p className="lt-comment-actions">
              {!reply && (
                <button
                  type="button"
                  className="lt-btn lt-btn-ghost lt-btn-sm"
                  aria-expanded={replyTo === comment.id}
                  onClick={() => setReplyTo(replyTo === comment.id ? null : comment.id)}
                >
                  Reply
                  <span className="lt-sr-only"> to {comment.author}</span>
                </button>
              )}
              {canDelete?.(comment) && (
                <button
                  type="button"
                  className="lt-btn lt-btn-ghost lt-btn-sm"
                  aria-busy={deleting === comment.id}
                  onClick={() => void remove(comment)}
                >
                  {deleting === comment.id ? 'Deleting' : 'Delete'}
                  <span className="lt-sr-only"> the comment by {comment.author}</span>
                </button>
              )}
            </p>
            {deleteError?.id === comment.id && (
              <p className="lt-field-msg" role="alert">
                {deleteError.message}
              </p>
            )}
          </>
        )}
      </li>
    );
  }

  return (
    <div className="lt-comments">
      {visible.length === 0 ? (
        <div className="lt-comments-empty">
          <Mascot mood="idle" size={56} />
          <p className="lt-label lt-faint">No comments yet.</p>
        </div>
      ) : (
        <ul className="lt-comment-list">
          {visible.map((top) => {
            const replies = repliesOf(top.id).filter((reply) => !reply.deleted);
            return (
              <li key={top.id} className="lt-comment-thread">
                <ul className="lt-comment-list">
                  {item(top, false)}
                  {replies.map((reply) => item(reply, true))}
                </ul>
                {replyTo === top.id && (
                  <div className="lt-comment-reply">
                    <CommentForm
                      label={`Reply to ${top.author}`}
                      submitLabel="Reply"
                      parentId={top.id}
                      onSubmit={onSubmit}
                      onDone={() => setReplyTo(null)}
                      onCancel={() => setReplyTo(null)}
                    />
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {before}
      <CommentForm label="Add a comment" submitLabel="Comment" parentId={null} onSubmit={onSubmit} />
    </div>
  );
}

interface Viewer {
  readonly id: string | null;
  readonly admin: boolean;
}

interface Props {
  readonly subjectType: 'post';
  readonly subjectId: string;
}

/** The signed-in thread for one post. */
export default function Comments({ subjectType, subjectId }: Props) {
  const thread = useLoad<readonly Comment[]>(
    (signal) =>
      apiRequest<unknown>(
        'GET',
        `${SESSION_API}/comments?subjectType=${subjectType}&subjectId=${encodeURIComponent(subjectId)}`,
        { signal },
      ).then(parseComments),
    [subjectType, subjectId],
  );
  const viewer = useLoad<Viewer>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/team`, { signal }).then((data) => {
        const role = str(data, 'yourRole');
        return { id: str(data, 'youId'), admin: role === 'owner' || role === 'admin' };
      }),
    [],
  );

  const submit: SubmitComment = async (body, parentId) => {
    try {
      await apiRequest('POST', `${SESSION_API}/comments`, {
        body: parentId === null ? { subjectType, subjectId, body } : { subjectType, subjectId, parentId, body },
      });
      thread.reload();
      return null;
    } catch (cause) {
      return apiErrorMessage(cause);
    }
  };

  const remove = async (comment: Comment): Promise<string | null> => {
    try {
      await apiRequest('DELETE', `${SESSION_API}/comments/${encodeURIComponent(comment.id)}`);
      thread.reload();
      return null;
    } catch (cause) {
      return apiErrorMessage(cause);
    }
  };

  if (thread.error != null && thread.data === null) {
    return <Failed error={thread.error} onRetry={thread.reload} title="Comments could not load." />;
  }
  if (thread.data === null) return <Loading label="Loading comments" rows={1} height="3rem" />;

  const me = viewer.data;
  return (
    <CommentThread
      comments={thread.data}
      onSubmit={submit}
      canDelete={(comment) =>
        me !== null &&
        (me.admin || (comment.authorKind === 'member' && me.id !== null && comment.authorId === me.id))
      }
      onDelete={remove}
    />
  );
}
