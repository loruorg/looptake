/*
  The free-tool islands call the first-party surface, not the key-authenticated `/api/v1`: it is
  unversioned, rate limited per IP, and never in the public reference.
*/
/**
 * The free AI UGC generator: posts to `POST /content/talking-head` (202, then poll) with the free
 * tier's duration and language.
 *
 * Counts estimated seconds (a long script is cut off, not charged more) and caption UTF-16 units
 * against `data/platforms.ts`. The picker chooses `gender`, `age` and `appearance`, never a
 * named person.
 */
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { CSSProperties, FormEvent } from 'react';
import { SESSION_API, ApiError, apiErrorMessage, apiRequest, field } from '../../lib/api';
import { PLATFORM_INFO, units } from '../../data/platforms';
import {
  FREE_UGC_PER_DAY,
  FREE_UGC_SECONDS,
  FREE_UGC_WORD_CAP,
  UGC_CHARACTERS,
  scriptSeconds,
} from '../../data/tools';

/** Longest thing the field will hold: the tightest caption cap of the three platforms. */
const SCRIPT_MAX_UNITS = Math.min(...PLATFORM_INFO.map((p) => p.constraints.maxCaptionUnits));

/**
 * Render polling: every three seconds for up to four minutes.
 */
const POLL_INTERVAL_MS = 3_000;
const POLL_MAX_ATTEMPTS = 80;

/** An example that fits the free duration, for a visitor who wants to see it work first. */
const EXAMPLE_SCRIPT =
  'I kept forgetting to post. Now the site writes the week for me, and I just approve it on Sunday. Three minutes, done.';

interface Failure {
  readonly title: string;
  readonly body: string;
  /** Renders the sign-up link. Set only when an account is the actual missing piece. */
  readonly signIn: boolean;
  readonly retryable: boolean;
}

type State =
  | { readonly kind: 'idle' }
  | { readonly kind: 'submitting' }
  | { readonly kind: 'rendering'; readonly contentId: string; readonly attempt: number }
  | { readonly kind: 'ready'; readonly videoUrl: string; readonly contentId: string }
  | { readonly kind: 'error'; readonly failure: Failure };

function wordsIn(script: string): number {
  const trimmed = script.trim();
  return trimmed.length === 0 ? 0 : trimmed.split(/\s+/).length;
}

function contentIdOf(data: unknown): string | null {
  for (const key of ['id', 'contentId']) {
    const value = field(data, key);
    if (typeof value === 'string' && value.length > 0) return value;
  }
  return null;
}

function renderStatusOf(data: unknown): string | null {
  for (const key of ['renderStatus', 'render_status', 'status']) {
    const value = field(data, key);
    if (typeof value === 'string' && value.length > 0) return value;
  }
  return null;
}

/**
 * The playable URL from the finished content, http or https only (it goes into an `href`).
 */
function mediaUrlOf(data: unknown): string | null {
  const candidates: unknown[] = [];
  const media = field(data, 'media');
  if (Array.isArray(media)) candidates.push(...media.map((item) => field(item, 'url')));
  candidates.push(field(data, 'videoUrl'), field(data, 'video_url'));

  for (const candidate of candidates) {
    if (typeof candidate !== 'string' || candidate.length === 0) continue;
    try {
      const parsed = new URL(candidate, window.location.origin);
      if (parsed.protocol === 'https:' || parsed.protocol === 'http:') return candidate;
    } catch {
      continue;
    }
  }
  return null;
}

/** A promise that settles after `ms`, or rejects the moment the caller gives up. */
function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal.addEventListener(
      'abort',
      () => {
        clearTimeout(timer);
        reject(new DOMException('Aborted', 'AbortError'));
      },
      { once: true },
    );
  });
}

/**
 * The sentence for each failure. `apiErrorMessage` is the default; on a free tool
 * `unauthorized` means the visitor has no account yet, so it gets its own sentence.
 */
function failureFor(error: unknown): Failure {
  if (!(error instanceof ApiError)) {
    return {
      title: 'The generator stopped unexpectedly.',
      body: 'Reload the page and paste the script again. Nothing was rendered and nothing was charged.',
      signIn: false,
      retryable: false,
    };
  }

  switch (error.type) {
    case 'unauthorized':
      return {
        title: 'A free render needs a free account.',
        body: 'The renderer runs on Looptake rather than in this tab, so it has to know whose daily render it is. Signing up takes an email address and no card.',
        signIn: true,
        retryable: false,
      };
    case 'usage_limit_reached':
      return {
        title: `That is today's free render used.`,
        body: `The free tier is ${FREE_UGC_PER_DAY} render a day per account. It resets tomorrow. In the app, renders use your plan and have no daily cap.`,
        signIn: false,
        retryable: false,
      };
    case 'invalid_input':
      return {
        title: 'The script came back rejected.',
        body: 'Looptake refuses scripts that put words in a named person’s mouth, claim a medical or financial result, or read as someone else’s testimonial. Rewrite it in your own voice and try again.',
        signIn: false,
        retryable: false,
      };
    case 'rate_limited':
      return {
        title: 'Too many renders from here.',
        body: error.retryAfterSeconds
          ? `Wait ${error.retryAfterSeconds} seconds and press Generate again.`
          : 'Wait a minute and press Generate again.',
        signIn: false,
        retryable: true,
      };
    case 'network_error':
      return {
        title: 'The request never left your browser.',
        body: 'The connection between this page and Looptake dropped. Check that you are online, then press Generate again.',
        signIn: false,
        retryable: true,
      };
    case 'internal_error':
      return {
        title: 'The render failed on our side.',
        body: 'Your script is fine. A failed render uses nothing. Try again in a moment.',
        signIn: false,
        retryable: true,
      };
    default:
      return {
        title: 'The render did not finish.',
        body: apiErrorMessage(error),
        signIn: false,
        retryable: false,
      };
  }
}

export default function UgcGenerator() {
  const [script, setScript] = useState('');
  const [characterId, setCharacterId] = useState(UGC_CHARACTERS[0].id);
  const [state, setState] = useState<State>({ kind: 'idle' });

  const scriptRef = useRef<HTMLTextAreaElement>(null);
  const resultRef = useRef<HTMLAnchorElement>(null);
  const abortRef = useRef<AbortController | null>(null);

  const ids = useId();
  const scriptId = `${ids}-script`;
  const hintId = `${ids}-hint`;
  const characterName = `${ids}-character`;

  const character = UGC_CHARACTERS.find((c) => c.id === characterId) ?? UGC_CHARACTERS[0];
  const words = wordsIn(script);
  const seconds = scriptSeconds(words);
  const overLength = words > FREE_UGC_WORD_CAP;
  const busy = state.kind === 'submitting' || state.kind === 'rendering';

  useEffect(() => () => abortRef.current?.abort(), []);

  /*
    Focus follows the outcome, since the form's controls are replaced.
  */
  useEffect(() => {
    if (state.kind === 'ready') resultRef.current?.focus();
    if (state.kind === 'error') scriptRef.current?.focus();
  }, [state.kind]);

  const onSubmit = useCallback(
    async (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      if (busy) return;

      if (words === 0) {
        setState({
          kind: 'error',
          failure: {
            title: 'Write a line first.',
            body: 'One sentence is enough. Say what changed for you, not what the product does.',
            signIn: false,
            retryable: false,
          },
        });
        return;
      }

      if (overLength) {
        setState({
          kind: 'error',
          failure: {
            title: `That runs about ${seconds} seconds.`,
            body: `A free render stops at ${FREE_UGC_SECONDS} seconds, which is roughly ${FREE_UGC_WORD_CAP} words. Cut ${words - FREE_UGC_WORD_CAP} and it fits without being truncated mid-sentence.`,
            signIn: false,
            retryable: false,
          },
        });
        return;
      }

      abortRef.current?.abort();
      const controller = new AbortController();
      abortRef.current = controller;
      setState({ kind: 'submitting' });

      try {
        const accepted = await apiRequest<unknown>('POST', `${SESSION_API}/tools/ugc-preview`, {
          body: {
            script: script.trim(),
            duration: FREE_UGC_SECONDS,
            language: 'en',
            captionOverlay: true,
            mode: 'ugc',
            gender: character.gender,
            age: character.age,
            appearance: character.appearance,
          },
          signal: controller.signal,
          idempotent: true,
        });

        const contentId = contentIdOf(accepted);
        if (!contentId) {
          setState({
            kind: 'error',
            failure: {
              title: 'Looptake accepted the script but did not say where to find it.',
              body: 'The reply carried no content id, so there is nothing to poll. That is a fault on our side; press Generate again.',
              signIn: false,
              retryable: true,
            },
          });
          return;
        }

        setState({ kind: 'rendering', contentId, attempt: 0 });

        for (let attempt = 1; attempt <= POLL_MAX_ATTEMPTS; attempt += 1) {
          await sleep(POLL_INTERVAL_MS, controller.signal);
          const content = await apiRequest<unknown>('GET', `${SESSION_API}/tools/ugc-preview/${contentId}`, {
            signal: controller.signal,
          });
          const status = renderStatusOf(content);

          if (status === 'ready') {
            const videoUrl = mediaUrlOf(content);
            if (!videoUrl) {
              setState({
                kind: 'error',
                failure: {
                  title: 'The render finished without a file.',
                  body: 'Looptake reported the content as ready but returned no playable media. Try again; nothing was charged.',
                  signIn: false,
                  retryable: true,
                },
              });
              return;
            }
            setState({ kind: 'ready', videoUrl, contentId });
            return;
          }

          if (status === 'failed') {
            setState({
              kind: 'error',
              failure: {
                title: 'The render failed.',
                body: 'The worker that detected it released what the render held, so it used nothing. A second attempt starts a fresh render rather than resuming a stuck one.',
                signIn: false,
                retryable: true,
              },
            });
            return;
          }

          setState({ kind: 'rendering', contentId, attempt });
        }

        setState({
          kind: 'error',
          failure: {
            title: 'The render ran out of time.',
            body: `Looptake stopped waiting after ${Math.round((POLL_INTERVAL_MS * POLL_MAX_ATTEMPTS) / 60_000)} minutes. It may still finish: a signed-in account will find it in the library.`,
            signIn: false,
            retryable: true,
          },
        });
      } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setState({ kind: 'error', failure: failureFor(error) });
      }
    },
    [busy, character, overLength, script, seconds, words],
  );

  const reset = useCallback(() => {
    abortRef.current?.abort();
    setState({ kind: 'idle' });
    scriptRef.current?.focus();
  }, []);

  return (
    <div className="lt-ugc">
      <form className="lt-ugc-form" onSubmit={onSubmit} noValidate>
        <div className="lt-field">
          <label htmlFor={scriptId}>Your script</label>
          <textarea
            id={scriptId}
            ref={scriptRef}
            className="lt-input"
            value={script}
            maxLength={SCRIPT_MAX_UNITS}
            rows={5}
            disabled={busy}
            aria-describedby={hintId}
            aria-invalid={overLength}
            placeholder="I kept forgetting to post. Now the site writes the week for me."
            onChange={(event) => {
              setScript(event.target.value);
              if (state.kind === 'error') setState({ kind: 'idle' });
            }}
          />
          <p className="lt-label lt-faint" id={hintId}>
            Written the way you would say it out loud. Looptake also offers the script as the post
            caption, so both limits below apply.
          </p>
        </div>

        <div className="lt-ugc-meters">
          <p className="lt-ugc-meter-head lt-label">
            <span className={overLength ? 'lt-ugc-over' : undefined}>
              <span className="lt-num">{words}</span> words, about{' '}
              <span className="lt-num">{seconds}</span> seconds spoken
            </span>
            <span className="lt-faint">
              free renders stop at <span className="lt-num">{FREE_UGC_SECONDS}</span>
            </span>
          </p>

          <ul className="lt-ugc-limits">
            {PLATFORM_INFO.map((platform) => {
              const cap = platform.constraints.maxCaptionUnits;
              const used = script.length;
              const over = used > cap;
              const filled = Math.min(100, Math.round((used / cap) * 100));
              return (
                <li key={platform.id} data-over={over ? 'true' : 'false'}>
                  <span className="lt-ugc-limit-name">
                    <a href={platform.page}>{platform.name}</a>
                  </span>
                  <span className="lt-ugc-limit-count lt-num">
                    {units(used)} / {units(cap)}
                  </span>
                  <span className="lt-meter-track lt-ugc-bar" aria-hidden="true">
                    <span
                      className="lt-meter-fill lt-ugc-bar-fill"
                      style={{ '--lt-meter-value': filled / 100 } as CSSProperties}
                    />
                  </span>
                  <span className="lt-label lt-faint lt-ugc-limit-note">
                    up to <span className="lt-num">{platform.constraints.maxHashtags}</span>{' '}
                    hashtags, counted inside that budget
                  </span>
                </li>
              );
            })}
          </ul>
        </div>

        <fieldset className="lt-ugc-characters">
          <legend>Pick a character</legend>
          <div className="lt-ugc-character-grid">
            {UGC_CHARACTERS.map((option) => (
              <label className="lt-ugc-character" key={option.id} data-tint={option.tint}>
                <input
                  type="radio"
                  name={characterName}
                  value={option.id}
                  checked={characterId === option.id}
                  disabled={busy}
                  onChange={() => setCharacterId(option.id)}
                />
                <span className="lt-ugc-avatar" aria-hidden="true">
                  <span className="lt-ugc-avatar-head" />
                  <span className="lt-ugc-avatar-body" />
                </span>
                <span className="lt-ugc-character-name">{option.name}</span>
                <span className="lt-label lt-faint">{option.blurb}</span>
              </label>
            ))}
          </div>
        </fieldset>

        <div className="lt-cluster">
          <button type="submit" className="lt-btn lt-btn-primary" disabled={busy}>
            {state.kind === 'submitting'
              ? 'Sending the script'
              : state.kind === 'rendering'
                ? 'Rendering'
                : 'Generate the video'}
          </button>
          <button
            type="button"
            className="lt-btn lt-btn-quiet lt-btn-sm"
            disabled={busy}
            onClick={() => {
              setScript(EXAMPLE_SCRIPT);
              setState({ kind: 'idle' });
              scriptRef.current?.focus();
            }}
          >
            Use an example
          </button>
        </div>

        <div className="lt-ugc-status" role="status" aria-live="polite">
          {state.kind === 'idle' && words === 0 && (
            <p className="lt-ugc-note lt-faint">
              Nothing has been sent. The counters above run in this tab, and the render only
              starts when you press the button.
            </p>
          )}

          {state.kind === 'submitting' && (
            <p className="lt-ugc-note">
              <span className="lt-dot" aria-hidden="true" />
              Handing the script to the renderer.
            </p>
          )}

          {state.kind === 'rendering' && (
            <p className="lt-ugc-note">
              <span className="lt-dot" aria-hidden="true" />
              Rendering <span className="lt-mono">{state.contentId}</span>. Synthesis takes about a
              minute; this page checks every{' '}
              <span className="lt-num">{POLL_INTERVAL_MS / 1000}</span> seconds and will not lose
              it if you wait.
            </p>
          )}

          {state.kind === 'ready' && (
            <div className="lt-ugc-done">
              <p className="lt-ugc-done-head">Your video is ready.</p>
              <p className="lt-dim">
                Vertical, captioned, watermarked, and yours to use commercially. On a paid plan,
                renders have no watermark and Looptake posts them for you.
              </p>
              <div className="lt-cluster">
                <a
                  ref={resultRef}
                  className="lt-btn lt-btn-primary"
                  href={state.videoUrl}
                  download
                >
                  Download the MP4
                </a>
                <button type="button" className="lt-btn lt-btn-quiet" onClick={reset}>
                  Write another
                </button>
              </div>
            </div>
          )}

          {state.kind === 'error' && (
            <div className="lt-ugc-error">
              <p className="lt-ugc-done-head">{state.failure.title}</p>
              <p className="lt-dim">{state.failure.body}</p>
              {state.failure.signIn && (
                <p>
                  <a className="lt-btn lt-btn-primary lt-btn-sm" href="/app/sign-up">
                    Create a free account
                  </a>
                </p>
              )}
            </div>
          )}
        </div>
      </form>

      <figure className="lt-ugc-preview">
        <div className="lt-frame lt-frame-safe lt-ugc-frame" data-tint={character.tint}>
          <span className="lt-ugc-scene" aria-hidden="true">
            <span className="lt-ugc-avatar-head" />
            <span className="lt-ugc-avatar-body" />
          </span>
          <p className="lt-ugc-overlay">
            {script.trim().length > 0 ? script.trim() : 'Your caption burns in here, line by line.'}
          </p>
          <span className="lt-ugc-mark">looptake.com</span>
        </div>
        <figcaption className="lt-label lt-faint">
          {character.name}. Sent as gender <span className="lt-mono">{character.gender}</span>, age{' '}
          <span className="lt-num">{character.age}</span>, and the appearance line
          &ldquo;{character.appearance}&rdquo;. The dashed box is the area TikTok covers with its
          own interface.
        </figcaption>
      </figure>
    </div>
  );
}
