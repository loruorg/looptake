/**
 * The render, the quality checks on it, the files to take away, and the post.
 *
 * A failed check names its shot when it can, with one button that makes that shot again. Posting
 * goes through ViceVox, as every post does.
 */
import { useState } from 'react';
import type { FormEvent } from 'react';
import { API_V1, apiErrorMessage, apiRequest } from '../../../lib/api';
import { PRODUCTION_PATHS, publishProduction, retake } from '../../../lib/productions';
import type { Production } from '../../../lib/productions';
import { useLoad } from '../useLoad';

interface Props {
  readonly production: Production;
  readonly onChange: (production: Production) => void;
}

interface Account {
  id: string;
  handle: string;
  vicevoxPlatform?: string | null;
  status?: string;
}

const CHECK_LABELS: Record<string, string> = {
  probe: 'File',
  black: 'Black picture',
  frozen: 'Frozen picture',
  silence: 'Silence',
  loudness: 'Loudness',
  clipping: 'Clipping',
  captions: 'Captions',
  variety: 'Pace',
  anatomy: 'Bodies and faces',
  text: 'Text in the picture',
  drift: 'Cast looks the same',
};

function Publish({ production, onChange }: Props) {
  const accounts = useLoad<Account[]>((signal) => apiRequest<Account[]>('GET', `${API_V1}/accounts`, { signal }), []);
  const [chosen, setChosen] = useState<string[]>([]);
  const [caption, setCaption] = useState(production.title);
  const [at, setAt] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (production.postId) {
    return (
      <p>
        Posted. <a href="/app/posts">See it in Posts</a>.
      </p>
    );
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onChange(await publishProduction(production.id, { accounts: chosen, caption, at: at ? new Date(at).toISOString() : undefined }));
    } catch (cause) {
      setError(apiErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className="lt-pr-publish" onSubmit={submit}>
      <h3>Post it</h3>
      {accounts.data && accounts.data.length === 0 && (
        <p className="lt-faint">
          Connect an account through ViceVox first, in <a href="/app/accounts">Accounts</a>.
        </p>
      )}
      <ul className="lt-pr-accounts">
        {(accounts.data ?? []).map((account) => (
          <li key={account.id}>
            <label className="lt-pr-check">
              <input
                type="checkbox"
                checked={chosen.includes(account.id)}
                onChange={(event) => setChosen((list) => (event.target.checked ? [...list, account.id] : list.filter((id) => id !== account.id)))}
              />
              {account.handle}
              {account.vicevoxPlatform ? <span className="lt-faint"> · {account.vicevoxPlatform}</span> : null}
            </label>
          </li>
        ))}
      </ul>
      <div className="lt-field">
        <label htmlFor="pr-caption">Caption</label>
        <textarea id="pr-caption" className="lt-input" rows={2} value={caption} onChange={(event) => setCaption(event.target.value)} />
      </div>
      <div className="lt-field">
        <label htmlFor="pr-at">When</label>
        <input id="pr-at" className="lt-input" type="datetime-local" value={at} onChange={(event) => setAt(event.target.value)} />
        <p className="lt-field-hint lt-faint">Empty posts it now.</p>
      </div>
      <button type="submit" className="lt-btn lt-btn-primary" disabled={busy || chosen.length === 0 || !caption.trim()}>
        {busy ? 'Posting…' : 'Post through ViceVox'}
      </button>
      {error && (
        <p className="lt-error" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}

export default function Review({ production, onChange }: Props) {
  const [error, setError] = useState<string | null>(null);
  const output = production.output;
  const review = production.review;
  const shotNumber = (id: string | null | undefined) => (production.storyboard?.shots.findIndex((shot) => shot.id === id) ?? -1) + 1;

  if (!output) {
    return <p className="lt-pr-empty">No render yet. Render the edit to review it.</p>;
  }

  async function remake(shot: string) {
    setError(null);
    try {
      onChange(await retake(production.id, shot, 'video'));
    } catch (cause) {
      setError(apiErrorMessage(cause));
    }
  }

  return (
    <div className="lt-pr-review">
      <video className="lt-pr-final" src={output.videoUrl} poster={output.posterUrl ?? undefined} controls playsInline style={{ aspectRatio: production.settings.aspect.replace(':', ' / ') }} />
      <div className="lt-pr-review-side">
        {review ? (
          <ul className="lt-pr-checks" aria-label="Checks">
            {review.checks.map((check, index) => (
              <li key={`${check.kind}-${index}`} className={check.passed ? 'lt-pr-pass' : 'lt-pr-fail'}>
                <span className="lt-pr-check-name">
                  {check.passed ? 'Passed' : 'Failed'}: {CHECK_LABELS[check.kind] ?? check.kind}
                </span>
                <span className="lt-faint">
                  {check.detail}
                  {check.shot ? ` Shot ${shotNumber(check.shot)}.` : ''}
                </span>
                {!check.passed && check.shot && (
                  <button type="button" className="lt-btn lt-btn-quiet" onClick={() => remake(check.shot as string)}>
                    Make shot {shotNumber(check.shot)} again
                  </button>
                )}
              </li>
            ))}
          </ul>
        ) : (
          <p className="lt-faint">The checks run after the render.</p>
        )}
        <p className="lt-pr-files">
          <a href={output.videoUrl} download>
            MP4
          </a>
          {output.srtUrl && (
            <a href={output.srtUrl} download>
              SRT
            </a>
          )}
          {output.vttUrl && (
            <a href={output.vttUrl} download>
              WebVTT
            </a>
          )}
          <a href={PRODUCTION_PATHS.export(production.id)} target="_blank" rel="noreferrer">
            Project JSON
          </a>
        </p>
        {error && (
          <p className="lt-error" role="alert">
            {error}
          </p>
        )}
        <Publish production={production} onChange={onChange} />
      </div>
    </div>
  );
}
