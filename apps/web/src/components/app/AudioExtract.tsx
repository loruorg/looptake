/*
  The free-tool islands call the first-party surface, not the key-authenticated `/api/v1`: it is
  unversioned, rate limited per IP, and never in the public reference.
*/
/**
 * The audio extractor, shared by `/tiktok-to-mp3`, `/reel-to-mp3` and `/shorts-to-mp3`. The
 * platform table here drives both the page copy and the link check.
 *
 * States: idle, working, done, error, each error with its own sentence. No inline handlers, so it
 * works under the script-hash CSP.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ChangeEvent, FormEvent } from 'react';
import { SESSION_API, ApiError, apiErrorMessage, apiRequest } from '../../lib/api';

export type AudioPlatform = 'tiktok' | 'instagram' | 'youtube';

export interface PlatformProfile {
  readonly id: AudioPlatform;
  /** The platform's own name, as it is written on the page. */
  readonly name: string;
  /** What one piece of content is called there. Used in every message. */
  readonly noun: string;
  readonly placeholder: string;
  /**
   * Hostnames a link may end with. Checked before the request is sent, so an obviously wrong
   * paste costs a round trip to nowhere instead of a round trip to the API.
   */
  readonly hosts: readonly string[];
}

export const AUDIO_PLATFORMS: Readonly<Record<AudioPlatform, PlatformProfile>> = {
  tiktok: {
    id: 'tiktok',
    name: 'TikTok',
    noun: 'video',
    placeholder: 'https://www.tiktok.com/@brand/video/7300000000000000000',
    hosts: ['tiktok.com', 'vm.tiktok.com', 'vt.tiktok.com'],
  },
  instagram: {
    id: 'instagram',
    name: 'Instagram',
    noun: 'reel',
    placeholder: 'https://www.instagram.com/reel/Cx1a2B3c4D5/',
    hosts: ['instagram.com', 'instagr.am'],
  },
  youtube: {
    id: 'youtube',
    name: 'YouTube',
    noun: 'Short',
    placeholder: 'https://www.youtube.com/shorts/aZ1bY2cX3dW',
    hosts: ['youtube.com', 'youtu.be'],
  },
};

/** What `POST /tools/audio-extract` returns inside the envelope. */
interface ExtractResult {
  readonly audioUrl: string;
  readonly filename: string;
  readonly durationMs: number;
  readonly bytes: number;
  readonly expiresInSeconds: number;
  readonly title?: string;
}

interface Failure {
  readonly title: string;
  readonly body: string;
  /** The API's own sentence, when it knows something specific about the input. */
  readonly detail?: string;
}

type State =
  | { readonly kind: 'idle' }
  | { readonly kind: 'working' }
  | { readonly kind: 'done'; readonly result: ExtractResult }
  | { readonly kind: 'error'; readonly failure: Failure };

/** Extraction pulls a remote file before it can answer, so it gets more room than a read. */
const EXTRACT_TIMEOUT_MS = 120_000;

function isAllowedHost(hostname: string, hosts: readonly string[]): boolean {
  const host = hostname.toLowerCase().replace(/^www\./, '');
  return hosts.some((allowed) => host === allowed || host.endsWith(`.${allowed}`));
}

function formatDuration(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${minutes}:${String(seconds).padStart(2, '0')}`;
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return 'unknown size';
  const mb = bytes / 1_000_000;
  return mb >= 1 ? `${mb.toFixed(1)} MB` : `${Math.round(bytes / 1000)} KB`;
}

function formatExpiry(seconds: number): string | null {
  if (!Number.isFinite(seconds) || seconds <= 0) return null;
  const minutes = Math.round(seconds / 60);
  if (minutes < 1) return 'This link expires in under a minute.';
  return `This link expires in about ${minutes} minute${minutes === 1 ? '' : 's'}.`;
}

/**
 * Turns a failure into a sentence. `apiErrorMessage` is the default; here `not_found` usually
 * means the post is private.
 */
function failureFor(error: unknown, profile: PlatformProfile): Failure {
  if (!(error instanceof ApiError)) {
    return {
      title: 'The extractor stopped unexpectedly.',
      body: 'Reload the page and paste the link again. Nothing was stored and nothing was charged.',
    };
  }

  switch (error.type) {
    case 'network_error':
      return {
        title: 'The request never left your browser.',
        body: 'The connection between this page and Looptake dropped. Check that you are online, then press Extract again.',
      };
    case 'invalid_input':
      return {
        title: `That is not a ${profile.name} ${profile.noun} Looptake can read.`,
        body: `Paste the full address of a public ${profile.noun}. A profile link, a search result, or a shortened link that redirects somewhere else will not resolve.`,
        detail: error.message,
      };
    case 'not_found':
      return {
        title: `${profile.name} returned nothing for that ${profile.noun}.`,
        body: 'It has been deleted, or the account is private. Looptake reads only what is public and never signs in to anything, so a private account stays private.',
      };
    case 'unauthorized':
    case 'forbidden_scope':
      return {
        title: 'Looptake refused its own request.',
        body: 'This tool is free and needs no account, so a refusal here is a misconfiguration on our side rather than anything you did. Try again in a minute.',
      };
    case 'conflict':
      return {
        title: `That ${profile.noun} is already being extracted.`,
        body: 'The same link is in flight. Give it a few seconds and press Extract again; the second run picks up the finished file instead of starting over.',
      };
    case 'usage_limit_reached':
      return {
        title: 'The extractor reported a usage limit.',
        body: 'This tool uses nothing of a plan, so that answer was unexpected. Try again, and tell support if it repeats.',
      };
    case 'quota_exceeded':
      return {
        title: 'The free extractor is at its limit right now.',
        body: 'Capacity is shared, so no one address can take all of it. Wait a few minutes and try again.',
      };
    case 'rate_limited':
      return {
        title: 'Too many extractions from here.',
        body: error.retryAfterSeconds
          ? `Wait ${error.retryAfterSeconds} seconds and press Extract again.`
          : 'Wait a minute and press Extract again.',
      };
    case 'internal_error':
      return {
        title: 'The extractor failed on our side.',
        body: 'Your link is fine. Nothing was stored and nothing was charged. Try again in a moment.',
      };
    default:
      return { title: 'The extraction failed.', body: apiErrorMessage(error) };
  }
}

/**
 * Validates the response before rendering; the URL must be http or https (it goes into an
 * `href`).
 */
function parseResult(data: unknown): ExtractResult | null {
  if (!data || typeof data !== 'object') return null;
  const raw = data as Record<string, unknown>;
  if (typeof raw.audioUrl !== 'string' || !raw.audioUrl) return null;
  try {
    const parsed = new URL(raw.audioUrl, window.location.origin);
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return null;
  } catch {
    return null;
  }
  return {
    audioUrl: raw.audioUrl,
    filename: typeof raw.filename === 'string' && raw.filename ? raw.filename : 'audio.mp3',
    durationMs: typeof raw.durationMs === 'number' ? raw.durationMs : 0,
    bytes: typeof raw.bytes === 'number' ? raw.bytes : 0,
    expiresInSeconds: typeof raw.expiresInSeconds === 'number' ? raw.expiresInSeconds : 0,
    ...(typeof raw.title === 'string' && raw.title ? { title: raw.title } : {}),
  };
}

export interface AudioExtractProps {
  readonly platform: AudioPlatform;
}

export default function AudioExtract({ platform }: AudioExtractProps) {
  const profile = AUDIO_PLATFORMS[platform];
  const [url, setUrl] = useState('');
  const [state, setState] = useState<State>({ kind: 'idle' });
  const inputRef = useRef<HTMLInputElement>(null);
  const downloadRef = useRef<HTMLAnchorElement>(null);

  const inputId = `lt-extract-${platform}`;
  const hintId = `${inputId}-hint`;
  const busy = state.kind === 'working';

  /*
    Focus follows the outcome, since the form's controls are replaced.
  */
  useEffect(() => {
    if (state.kind === 'done') downloadRef.current?.focus();
    if (state.kind === 'error') inputRef.current?.focus();
  }, [state.kind]);

  const onSubmit = useCallback(
    async (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      if (busy) return;

      const candidate = url.trim();

      if (!candidate) {
        setState({
          kind: 'error',
          failure: {
            title: 'Paste a link first.',
            body: `Open the ${profile.noun} in ${profile.name}, use Share, then Copy link, and paste the result here.`,
          },
        });
        return;
      }

      let parsed: URL;
      try {
        parsed = new URL(candidate);
      } catch {
        setState({
          kind: 'error',
          failure: {
            title: 'That does not look like a web address.',
            body: `It should start with https:// and point at ${profile.name}. Paste the whole link, not just the part after the slash.`,
          },
        });
        return;
      }

      if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') {
        setState({
          kind: 'error',
          failure: {
            title: 'Only web links work here.',
            body: `Paste an https:// address from ${profile.name}. An app deep link cannot be opened from a browser.`,
          },
        });
        return;
      }

      if (!isAllowedHost(parsed.hostname, profile.hosts)) {
        setState({
          kind: 'error',
          failure: {
            title: `That is not a ${profile.name} link.`,
            body: `This extractor accepts ${profile.hosts.join(', ')}. Looptake has a separate tool for each platform, because each one publishes its audio differently.`,
          },
        });
        return;
      }

      setState({ kind: 'working' });

      /*
        A long timeout for this job only: extraction fetches a remote file first.
      */
      const controller = new AbortController();
      let timedOut = false;
      const timer = setTimeout(() => {
        timedOut = true;
        controller.abort();
      }, EXTRACT_TIMEOUT_MS);

      try {
        const data = await apiRequest<unknown>('POST', `${SESSION_API}/tools/audio-extract`, {
          body: { url: parsed.toString(), platform: profile.id },
          signal: controller.signal,
        });
        const result = parseResult(data);
        if (!result) {
          setState({
            kind: 'error',
            failure: {
              title: 'Looptake answered without a file.',
              body: 'The reply arrived but carried no download link, or carried one this page will not open. That is a fault on our side; try again in a moment.',
            },
          });
          return;
        }
        setState({ kind: 'done', result });
      } catch (error) {
        if (timedOut) {
          setState({
            kind: 'error',
            failure: {
              title: 'The extraction ran out of time.',
              body: `Looptake stopped waiting after ${Math.round(EXTRACT_TIMEOUT_MS / 1000)} seconds. A long ${profile.noun} or a slow source is the usual cause, and a second attempt starts the fetch again rather than resuming a stuck one.`,
            },
          });
          return;
        }
        setState({ kind: 'error', failure: failureFor(error, profile) });
      } finally {
        clearTimeout(timer);
      }
    },
    [busy, profile, url],
  );

  const onChange = useCallback((event: ChangeEvent<HTMLInputElement>) => {
    setUrl(event.target.value);
  }, []);

  const onReset = useCallback(() => {
    setUrl('');
    setState({ kind: 'idle' });
    inputRef.current?.focus();
  }, []);

  const expiry = state.kind === 'done' ? formatExpiry(state.result.expiresInSeconds) : null;

  return (
    <form className="lt-extract" onSubmit={onSubmit} noValidate>
      <div className="lt-field">
        <label htmlFor={inputId}>
          Paste a public {profile.name} {profile.noun} link
        </label>

        <div className="lt-extract-row">
          <input
            id={inputId}
            ref={inputRef}
            className="lt-input lt-mono"
            type="url"
            inputMode="url"
            name="url"
            value={url}
            onChange={onChange}
            placeholder={profile.placeholder}
            autoComplete="off"
            spellCheck={false}
            disabled={busy}
            aria-describedby={hintId}
            aria-invalid={state.kind === 'error'}
          />
          <button className="lt-btn lt-btn-primary" type="submit" disabled={busy}>
            {busy ? 'Working' : 'Extract audio'}
          </button>
        </div>

        <p className="lt-label lt-faint" id={hintId}>
          Accepts {profile.hosts.join(', ')}. No account, no plan, nothing kept. You are
          responsible for having the right to use the audio you take.
        </p>
      </div>

      <div className="lt-extract-status" role="status" aria-live="polite">
        {busy && (
          <p className="lt-extract-working">
            <span className="lt-dot" aria-hidden="true" />
            Reading the {profile.noun} and separating the audio track. This usually takes a few
            seconds.
          </p>
        )}

        {state.kind === 'done' && (
          <div className="lt-extract-done">
            <p className="lt-extract-done-head">
              Audio ready{state.result.title ? `: ${state.result.title}` : ''}
            </p>
            <p className="lt-extract-meta lt-label lt-faint lt-num">
              {state.result.filename} · {formatDuration(state.result.durationMs)} ·{' '}
              {formatBytes(state.result.bytes)}
            </p>
            <div className="lt-cluster">
              <a
                ref={downloadRef}
                className="lt-btn lt-btn-primary"
                href={state.result.audioUrl}
                download={state.result.filename}
              >
                Download the MP3
              </a>
              <button className="lt-btn lt-btn-quiet" type="button" onClick={onReset}>
                Extract another
              </button>
            </div>
            {expiry && <p className="lt-label lt-faint">{expiry}</p>}
          </div>
        )}

        {state.kind === 'error' && (
          <div className="lt-extract-error">
            <p className="lt-extract-error-head">{state.failure.title}</p>
            <p className="lt-dim">{state.failure.body}</p>
            {state.failure.detail && (
              <p className="lt-label lt-faint lt-mono">{state.failure.detail}</p>
            )}
          </div>
        )}
      </div>
    </form>
  );
}
