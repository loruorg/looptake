/*
  The free-tool islands call the first-party surface, not the key-authenticated `/api/v1`: it is
  unversioned, rate limited per IP, and never in the public reference.
*/
/**
 * The stat video maker: one number, one label, one frame, previewed live in CSS with the
 * renderer's 9:16 geometry, safe area and count-up.
 *
 * Nothing is sent while typing. Render posts to `POST /generations` (`format: statvideo`); signed
 * out, it says `unauthorized` plainly. The count-up reads `--lt-dur-slow`, so reduced motion shows
 * the final value. No inline handlers, so it works under the script-hash CSP.
 */
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import {
  SESSION_API,
  apiErrorMessage,
  apiRequest,
  field,
  isRetryable,
  needsAccount,
} from '../../lib/api';
import { animateProgress, durationToken } from '../../lib/motion';
import { RunVerifyPrompt } from './VerifyPrompt';
import {
  STAT_PRESETS,
  STAT_VIDEO_DURATION_MS,
  STAT_VIDEO_FPS,
} from '../../data/tools';

/**
 * How long the number moves, as a multiple of `--lt-dur-slow` (so it collapses under reduced
 * motion).
 */
const COUNT_BEATS = 3;

const VALUE_MAX = 12;
const LABEL_MAX = 48;
const SOURCE_MAX = 60;

type Ground = 'ink' | 'accent' | 'signal';

const GROUNDS: readonly { readonly id: Ground; readonly name: string }[] = [
  { id: 'ink', name: 'Ink' },
  { id: 'accent', name: 'Signal blue' },
  { id: 'signal', name: 'Positive green' },
];

interface ParsedValue {
  readonly prefix: string;
  readonly suffix: string;
  readonly target: number;
  readonly decimals: number;
  readonly grouped: boolean;
}

/**
 * Splits `$1.2M` into prefix, number and suffix. Only the number animates, as in the renderer.
 */
function parseValue(raw: string): ParsedValue | null {
  const match = raw.trim().match(/^([^\d-]*)(-?\d[\d,]*(?:\.\d+)?)(.*)$/);
  if (!match) return null;
  const [, prefix, digits, suffix] = match;
  const target = Number(digits.replace(/,/g, ''));
  if (!Number.isFinite(target)) return null;
  const dot = digits.indexOf('.');
  return {
    prefix,
    suffix,
    target,
    decimals: dot === -1 ? 0 : digits.length - dot - 1,
    grouped: digits.includes(','),
  };
}

function formatValue(n: number, parsed: ParsedValue): string {
  const body = n.toLocaleString('en-US', {
    minimumFractionDigits: parsed.decimals,
    maximumFractionDigits: parsed.decimals,
    useGrouping: parsed.grouped,
  });
  return `${parsed.prefix}${body}${parsed.suffix}`;
}

/** Digs a suggestion id out of whatever shape the endpoint answered with. */
function firstGenerationId(data: unknown): string | null {
  const list = field(data, 'generations');
  const candidate = Array.isArray(list) ? list[0] : Array.isArray(data) ? data[0] : data;
  const id = field(candidate, 'id');
  return typeof id === 'string' ? id : null;
}

type Submission =
  | { readonly kind: 'idle' }
  | { readonly kind: 'sending' }
  | { readonly kind: 'sent'; readonly note: string }
  | {
      readonly kind: 'failed';
      readonly message: string;
      readonly retryable: boolean;
      readonly signIn: boolean;
    };

export default function StatVideoMaker() {
  const first = STAT_PRESETS[0];
  const [value, setValue] = useState(first.value);
  const [label, setLabel] = useState(first.label);
  const [source, setSource] = useState(first.source);
  const [ground, setGround] = useState<Ground>('ink');
  const [replay, setReplay] = useState(0);
  const [submission, setSubmission] = useState<Submission>({ kind: 'idle' });

  const parsed = parseValue(value);

  /*
    Seeded with the final number so server and first client render match; the count-up starts after
    hydration.
  */
  const [shown, setShown] = useState(parsed ? parsed.target : 0);

  const valueRef = useRef<HTMLInputElement>(null);
  const labelRef = useRef<HTMLInputElement>(null);
  const abortRef = useRef<AbortController | null>(null);

  const ids = useId();
  const valueId = `${ids}-value`;
  const labelId = `${ids}-label`;
  const sourceId = `${ids}-source`;
  const groundName = `${ids}-ground`;
  const presetsId = `${ids}-presets`;

  const target = parsed?.target ?? null;

  useEffect(() => {
    if (target === null) return;
    const ms = durationToken('--lt-dur-slow', 640) * COUNT_BEATS;
    return animateProgress(ms, (progress) => setShown(target * progress));
  }, [target, replay]);

  // An in-flight request outliving the component would set state on a dead tree.
  useEffect(() => () => abortRef.current?.abort(), []);

  const usePreset = useCallback((id: string) => {
    const preset = STAT_PRESETS.find((p) => p.id === id);
    if (!preset) return;
    setValue(preset.value);
    setLabel(preset.label);
    setSource(preset.source);
    setSubmission({ kind: 'idle' });
    setReplay((n) => n + 1);
  }, []);

  const onSubmit = useCallback(
    async (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      if (submission.kind === 'sending') return;

      if (!parsed) {
        setSubmission({
          kind: 'failed',
          message: 'Type a number first. It can carry a symbol: $1.2M, 92% and -41% all parse.',
          retryable: false,
          signIn: false,
        });
        valueRef.current?.focus();
        return;
      }
      if (label.trim().length === 0) {
        setSubmission({
          kind: 'failed',
          message: 'A stat needs a line saying what it counts. Without one the number is a riddle.',
          retryable: false,
          signIn: false,
        });
        labelRef.current?.focus();
        return;
      }

      abortRef.current?.abort();
      const controller = new AbortController();
      abortRef.current = controller;
      setSubmission({ kind: 'sending' });

      const prompt = [
        `A stat video. The number on screen is ${value.trim()}.`,
        `The line under it reads "${label.trim()}".`,
        source.trim() ? `Attribute it to ${source.trim()}.` : '',
      ]
        .filter(Boolean)
        .join(' ');

      try {
        const data = await apiRequest<unknown>('POST', `${SESSION_API}/tools/stat-video`, {
          body: { count: 1, format: 'statvideo', prompt },
          signal: controller.signal,
          idempotent: true,
        });
        const id = firstGenerationId(data);
        setSubmission({
          kind: 'sent',
          note: id
            ? `Looptake accepted it as suggestion ${id}. The deck is in your library, ready to schedule.`
            : 'Looptake accepted it. The deck is in your library, ready to schedule.',
        });
      } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setSubmission({
          kind: 'failed',
          message: apiErrorMessage(error),
          retryable: isRetryable(error),
          signIn: needsAccount(error),
        });
      }
    },
    [label, parsed, source, submission.kind, value],
  );

  const busy = submission.kind === 'sending';

  return (
    <div className="lt-sv">
      <form className="lt-sv-form" onSubmit={onSubmit} noValidate>
        <div className="lt-field">
          <label htmlFor={valueId}>The number</label>
          <input
            id={valueId}
            ref={valueRef}
            className="lt-input lt-num"
            type="text"
            value={value}
            maxLength={VALUE_MAX}
            autoComplete="off"
            spellCheck={false}
            placeholder="12,480"
            aria-describedby={`${valueId}-hint`}
            aria-invalid={submission.kind === 'failed' && !parsed}
            onChange={(event) => {
              setValue(event.target.value);
              setSubmission({ kind: 'idle' });
            }}
          />
          <p className="lt-label lt-faint" id={`${valueId}-hint`}>
            Symbols stay still while the digits count. Try $1.2M, 92% or -41%.
          </p>
        </div>

        <div className="lt-field">
          <label htmlFor={labelId}>What it counts</label>
          <input
            id={labelId}
            ref={labelRef}
            className="lt-input"
            type="text"
            value={label}
            maxLength={LABEL_MAX}
            autoComplete="off"
            placeholder="orders shipped this quarter"
            aria-describedby={`${labelId}-hint`}
            onChange={(event) => {
              setLabel(event.target.value);
              setSubmission({ kind: 'idle' });
            }}
          />
          <p className="lt-label lt-faint" id={`${labelId}-hint`}>
            <span className="lt-num">{LABEL_MAX - label.length}</span> characters left. Short lines
            read in the half second you get.
          </p>
        </div>

        <div className="lt-field">
          <label htmlFor={sourceId}>Where it came from</label>
          <input
            id={sourceId}
            className="lt-input"
            type="text"
            value={source}
            maxLength={SOURCE_MAX}
            autoComplete="off"
            placeholder="Your own dashboard"
            aria-describedby={`${sourceId}-hint`}
            onChange={(event) => setSource(event.target.value)}
          />
          <p className="lt-label lt-faint" id={`${sourceId}-hint`}>
            Optional. A stat with a source is a stat people repeat.
          </p>
        </div>

        <fieldset className="lt-sv-grounds">
          <legend>Ground</legend>
          <div className="lt-cluster">
            {GROUNDS.map((option) => (
              <label className="lt-sv-ground" key={option.id} data-ground={option.id}>
                <input
                  type="radio"
                  name={groundName}
                  value={option.id}
                  checked={ground === option.id}
                  onChange={() => setGround(option.id)}
                />
                <span className="lt-sv-swatch" aria-hidden="true" />
                <span>{option.name}</span>
              </label>
            ))}
          </div>
        </fieldset>

        <div className="lt-field">
          <p className="lt-label lt-faint" id={presetsId}>
            Start from a shape. These are example numbers, not ours.
          </p>
          <div className="lt-cluster" role="group" aria-labelledby={presetsId}>
            {STAT_PRESETS.map((preset) => (
              <button
                key={preset.id}
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm lt-num"
                onClick={() => usePreset(preset.id)}
              >
                {preset.value}
              </button>
            ))}
          </div>
        </div>

        <div className="lt-cluster">
          <button type="submit" className="lt-btn lt-btn-primary" disabled={busy}>
            {busy ? 'Sending the deck' : 'Render at 1080 by 1920'}
          </button>
          <button
            type="button"
            className="lt-btn lt-btn-ghost"
            onClick={() => setReplay((n) => n + 1)}
            disabled={!parsed}
          >
            Replay the count
          </button>
        </div>

        <p className="lt-label lt-faint">
          The preview is free and runs in this tab. Rendering the MP4 runs on Looptake, uses a
          little of your plan, and needs an account.
        </p>

        <div className="lt-sv-status" role="status" aria-live="polite">
          {busy && (
            <p className="lt-sv-note">
              <span className="lt-dot" aria-hidden="true" />
              Posting the deck to the renderer.
            </p>
          )}
          {submission.kind === 'sent' && (
            <p className="lt-sv-note lt-sv-ok">{submission.note}</p>
          )}
          <RunVerifyPrompt />
          {submission.kind === 'failed' && (
            <p className="lt-sv-note lt-sv-bad">
              {submission.message}
              {submission.signIn && (
                <>
                  {' '}
                  <a href="/app/sign-up">Create a free account</a> and the same deck renders in
                  about a minute.
                </>
              )}
              {submission.retryable && ' The button is safe to press again.'}
            </p>
          )}
        </div>
      </form>

      <figure className="lt-sv-preview">
        <div className="lt-frame lt-frame-safe lt-sv-frame" data-ground={ground}>
          {parsed ? (
            <div className="lt-sv-stage">
              <p className="lt-sv-value lt-num" aria-hidden="true">
                {formatValue(shown, parsed)}
              </p>
              <p className="lt-sv-caption">{label || 'What it counts'}</p>
              {source.trim() && <p className="lt-sv-source">{source}</p>}
              <span className="lt-sr-only">
                The frame reads {formatValue(parsed.target, parsed)}, {label || 'no label yet'}.
              </span>
            </div>
          ) : (
            <div className="lt-sv-stage lt-sv-blank">
              <p className="lt-sv-value lt-num" aria-hidden="true">
                00
              </p>
              <p className="lt-sv-caption">Type a number and it lands here.</p>
            </div>
          )}
          <span className="lt-sv-mark">looptake.com</span>
        </div>
        <figcaption className="lt-label lt-faint">
          The dashed box is what TikTok covers with its own interface, so nothing that has to be
          read sits inside it. Deck: <span className="lt-mono">statvideo</span>, 9:16,{' '}
          <span className="lt-num">{STAT_VIDEO_DURATION_MS / 1000}</span> seconds,{' '}
          <span className="lt-num">{STAT_VIDEO_FPS}</span> fps.
        </figcaption>
      </figure>
    </div>
  );
}
