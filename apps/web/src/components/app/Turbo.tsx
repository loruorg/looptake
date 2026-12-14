/**
 * Turbo: the batch review deck. Generating suggestions uses a little of the plan for the writing,
 * and every action says what it uses beside the button.
 *
 * Skip and Keep are buttons (arrow keys are a printed shortcut), not a swipe. Skip never calls
 * the API; the suggestion stays `pending`. Keep confirms only when it spends (Studio formats).
 * A failed preview does not block a decision.
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import type { CSSProperties } from 'react';
import { API_V1, apiErrorMessage, apiRequest, field, isRetryable, needsAccount } from '../../lib/api';
import { currentWorkspaceId } from '../../lib/workspace';
import {
  boxesUnderSafeArea,
  formatName,
  formatOf,
  keepCost,
  mergeSuggestion,
  ruleLabel,
  secondsLabel,
  toDeck,
  toSuggestion,
  toSuggestions,
  type Deck,
  type DeckBox,
  type Suggestion,
} from '../../lib/generations';
import { FORMATS } from '../../data/formats';
import Confirm from './Confirm.tsx';
import ShareNote from './ShareNote';
import { RunVerifyPrompt } from './VerifyPrompt';
import { LoopMark } from './ScreenState.tsx';

interface Props {
  /** Bounds of the `count` body field on POST /generations, from the API registry. */
  readonly countMin: number;
  readonly countMax: number;
  readonly countDefault: number;
  /** The generations rate limit, so the screen can state it instead of a visitor meeting it. */
  readonly batchLimit: number;
  readonly batchWindowSeconds: number;
}

type Phase =
  | { readonly kind: 'idle' }
  | { readonly kind: 'generating' }
  | { readonly kind: 'failed'; readonly error: unknown }
  | { readonly kind: 'reviewing' };

type DeckState =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly deck: Deck }
  | { readonly kind: 'failed'; readonly message: string };

type Decision = { readonly kind: 'skipped' } | { readonly kind: 'kept'; readonly contentId: string | null };

/**
 * The render size a deck's absolute sizes (`sizePt`, `padPx`, `radiusPx`) are authored against:
 * 1080 × 1920. Geometry is 0..1; sizes are divided by the width and expressed in `cqw` so the
 * preview scales with its frame.
 */
const DECK_WIDTH_PX = 1080;
const PT_TO_PX = 96 / 72;


/** A length authored in output pixels, as a fraction of the preview frame's width. */
function scaled(px: number): string {
  return `${((px / DECK_WIDTH_PX) * 100).toFixed(3)}cqw`;
}

const FONT_STACK: Readonly<Record<string, string>> = {
  display: 'var(--lt-font-display)',
  body: 'var(--lt-font-body)',
  mono: 'var(--lt-font-mono)',
};

// ─────────────────────────────── preview ───────────────────────────────

/**
 * One text box, where the renderer will put it. Colours come from the deck, falling back to the
 * theme's ink.
 */
function PreviewBox({ box }: { readonly box: DeckBox }) {
  const { rect, style } = box;
  return (
    <p
      className="lt-turbo-box"
      style={{
        left: `${rect.x * 100}%`,
        top: `${rect.y * 100}%`,
        width: `${rect.w * 100}%`,
        height: `${rect.h * 100}%`,
        fontFamily: FONT_STACK[style.font],
        fontSize: scaled(style.sizePt * PT_TO_PX),
        fontWeight: style.weight,
        lineHeight: style.lineHeight,
        textAlign: style.align,
        textTransform: style.upper ? 'uppercase' : undefined,
        color: style.color ?? 'var(--lt-ink)',
        background: style.background ?? undefined,
        padding: style.background === null ? undefined : scaled(style.padPx),
        borderRadius: style.background === null ? undefined : scaled(style.radiusPx),
        WebkitTextStroke:
          style.strokeWidth > 0 && style.stroke !== null
            ? `${scaled(style.strokeWidth)} ${style.stroke}`
            : undefined,
      }}
    >
      {box.text}
    </p>
  );
}

/**
 * The 9:16 frame with the platform safe-area guide (`.lt-frame`, `.lt-frame-safe`). `aria-hidden`:
 * the same text is printed beside it. Clip and image backgrounds are labelled placeholders, since
 * the CSP blocks object-store media.
 */
function PreviewFrame({
  state,
  slideIndex,
  hook,
}: {
  readonly state: DeckState | undefined;
  readonly slideIndex: number;
  readonly hook: string;
}) {
  if (state === undefined || state.kind === 'loading') {
    return (
      <div className="lt-frame lt-frame-safe lt-turbo-frame" aria-hidden="true">
        <span className="lt-skel lt-turbo-skel lt-turbo-skel-a" />
        <span className="lt-skel lt-turbo-skel lt-turbo-skel-b" />
        <span className="lt-skel lt-turbo-skel lt-turbo-skel-c" />
      </div>
    );
  }

  if (state.kind === 'failed') {
    // The hook still renders, at roughly the size and place a wall-of-text deck would put it, so
    // the card keeps its shape and the visitor keeps the line the decision actually turns on.
    return (
      <div className="lt-frame lt-frame-safe lt-turbo-frame" aria-hidden="true">
        <p className="lt-turbo-fallback">{hook}</p>
      </div>
    );
  }

  const deck = state.deck;
  const slide = deck.slides[Math.min(slideIndex, deck.slides.length - 1)];
  const background = deck.background;

  const backgroundStyle =
    background.kind === 'color'
      ? { background: background.color ?? undefined }
      : background.kind === 'gradient'
        ? {
            background: `linear-gradient(${background.angleDeg}deg, ${background.color ?? 'transparent'}, ${
              background.colorTo ?? 'transparent'
            })`,
          }
        : undefined;

  return (
    <div className="lt-frame lt-frame-safe lt-turbo-frame" aria-hidden="true" style={backgroundStyle}>
      {(background.kind === 'clip' || background.kind === 'image') && (
        <span className="lt-turbo-media">
          <span className="lt-mono">{background.src ?? background.kind}</span>
        </span>
      )}

      {slide?.boxes.map((box) => <PreviewBox key={box.id} box={box} />)}

      {deck.captions.enabled && (
        <span className="lt-turbo-captions" style={{ top: `${deck.captions.position * 100}%` }}>
          <span className="lt-mono">captions · {deck.captions.style}</span>
        </span>
      )}

      {deck.watermark.enabled && deck.watermark.text !== null && (
        <span className="lt-turbo-watermark">{deck.watermark.text}</span>
      )}
    </div>
  );
}

// ─────────────────────────────── progress ───────────────────────────────

/**
 * The loop, as determinate progress through the batch (the arc is the decided fraction). Uses no
 * accent colour; on this screen the accent belongs to Keep.
 */
function BatchLoop({ decided, total }: { readonly decided: number; readonly total: number }) {
  const radius = 42;
  const circumference = 2 * Math.PI * radius;
  const done = total > 0 ? Math.min(decided / total, 1) : 0;
  return (
    <svg className="lt-turbo-loop" viewBox="0 0 96 96" aria-hidden="true" focusable="false">
      <circle className="lt-turbo-loop-track" cx="48" cy="48" r={radius} />
      {done > 0 && (
        <circle
          className="lt-turbo-loop-arc"
          cx="48"
          cy="48"
          r={radius}
          style={{ strokeDasharray: `${(circumference * done).toFixed(2)} ${circumference.toFixed(2)}` }}
        />
      )}
    </svg>
  );
}

/** The hook score as a number and a bar. The number is the reading; the bar is the comparison. */
function ScoreMeter({ score }: { readonly score: number }) {
  const clamped = Math.max(0, Math.min(100, Math.round(score)));
  return (
    <p className="lt-turbo-score">
      <span className="lt-label lt-faint">Hook score</span>
      <span className="lt-turbo-score-value lt-num">{clamped}</span>
      <span className="lt-label lt-faint">out of 100</span>
      <span className="lt-meter-track lt-turbo-score-bar" aria-hidden="true">
        <span
          className="lt-meter-fill lt-turbo-score-fill"
          style={{ '--lt-meter-value': clamped / 100 } as CSSProperties}
        />
      </span>
    </p>
  );
}

// ─────────────────────────────── the screen ───────────────────────────────

export default function Turbo({ countMin, countMax, countDefault, batchLimit, batchWindowSeconds }: Props) {
  const ids = useId();
  const countId = `${ids}-count`;
  const formatId = `${ids}-format`;
  const promptId = `${ids}-prompt`;
  const hookId = `${ids}-hook`;
  const costId = `${ids}-cost`;

  const [count, setCount] = useState(countDefault);
  const [format, setFormat] = useState('');
  const [prompt, setPrompt] = useState('');

  const [phase, setPhase] = useState<Phase>({ kind: 'idle' });
  const [batch, setBatch] = useState<readonly Suggestion[]>([]);
  const [index, setIndex] = useState(0);
  const [decisions, setDecisions] = useState<Readonly<Record<string, Decision>>>({});
  const [decks, setDecks] = useState<Readonly<Record<string, DeckState>>>({});
  const [slideIndex, setSlideIndex] = useState(0);
  const [confirming, setConfirming] = useState(false);
  const [keeping, setKeeping] = useState(false);
  const [keepError, setKeepError] = useState<unknown>(null);
  const [announcement, setAnnouncement] = useState('');

  const cardRef = useRef<HTMLElement>(null);
  const keepRef = useRef<HTMLButtonElement>(null);
  const doneRef = useRef<HTMLElement>(null);
  const failureRef = useRef<HTMLDivElement>(null);
  const cardErrorRef = useRef<HTMLParagraphElement>(null);

  /**
   * The deck cache, in a ref as well as state: the ref answers "already requested?" without making
   * the effect depend on the state.
   */
  const decksRef = useRef<Record<string, DeckState>>({});
  const inFlight = useRef(new Map<string, AbortController>());

  useEffect(
    () => () => {
      for (const controller of inFlight.current.values()) controller.abort();
    },
    [],
  );

  const current = index < batch.length ? batch[index] : undefined;
  const decision = current ? decisions[current.id] : undefined;
  const deckState = current ? decks[current.id] : undefined;
  const remaining = batch.length - index;
  const keptCount = Object.values(decisions).filter((entry) => entry.kind === 'kept').length;
  const skippedCount = Object.values(decisions).filter((entry) => entry.kind === 'skipped').length;

  const cost = current ? keepCost(current.format) : 0;
  const needsConfirm = cost === null || cost > 0;
  /** The brand-safety gate, as this screen sees it: a card that cannot be kept. */
  const withheld = current?.reviewVerdict === 'withheld';

  const setDeck = useCallback((id: string, state: DeckState) => {
    decksRef.current = { ...decksRef.current, [id]: state };
    setDecks(decksRef.current);
  }, []);

  const loadDeck = useCallback(
    (id: string) => {
      if (decksRef.current[id] !== undefined) return;
      const controller = new AbortController();
      inFlight.current.set(id, controller);
      setDeck(id, { kind: 'loading' });

      // No `workspaceId` on this one: GET /generations/{id} takes a path parameter and nothing
      // else, and a query parameter the API does not declare is a request nobody validated.
      apiRequest<unknown>('GET', `${API_V1}/generations/${encodeURIComponent(id)}`, {
        signal: controller.signal,
      })
        .then((data) => {
          const deck = toDeck(field(data, 'deck'));
          const detail = toSuggestion(data);
          // The detail response carries the rationale and the platform caption the batch response
          // may have left out, so the card fills in rather than staying thin.
          if (detail !== null) {
            setBatch((previous) =>
              previous.map((item) => (item.id === id ? mergeSuggestion(item, detail) : item)),
            );
          }
          setDeck(
            id,
            deck === null
              ? { kind: 'failed', message: 'This suggestion has no deck to preview yet.' }
              : { kind: 'ready', deck },
          );
        })
        .catch((cause: unknown) => {
          if (cause instanceof DOMException && cause.name === 'AbortError') return;
          setDeck(id, { kind: 'failed', message: apiErrorMessage(cause) });
        })
        .finally(() => {
          inFlight.current.delete(id);
        });
    },
    [setDeck],
  );

  /** The current card's deck, and the next one's, so a decision never waits on a request. */
  useEffect(() => {
    if (phase.kind !== 'reviewing') return;
    const here = batch[index];
    const next = batch[index + 1];
    if (here) loadDeck(here.id);
    if (next) loadDeck(next.id);
  }, [phase.kind, index, batch, loadDeck]);

  useEffect(() => {
    setSlideIndex(0);
    setKeepError(null);
    setConfirming(false);
  }, [index]);

  const advance = useCallback(() => {
    setIndex((value) => value + 1);
  }, []);

  const announce = useCallback(
    (verb: string, position: number) => {
      const next = batch[position];
      setAnnouncement(
        next
          ? `${verb} Card ${position + 1} of ${batch.length}. ${next.caption}`
          : `${verb} That was the last card in the batch of ${batch.length}.`,
      );
    },
    [batch],
  );

  const skip = useCallback(() => {
    if (!current || keeping) return;
    setDecisions((previous) => ({ ...previous, [current.id]: { kind: 'skipped' } }));
    announce('Skipped. It stays pending in your queue.', index + 1);
    advance();
  }, [advance, announce, current, index, keeping]);

  const keep = useCallback(async () => {
    if (!current || keeping) return;
    setKeeping(true);
    setKeepError(null);
    try {
      /*
        No `Idempotency-Key`: accepting twice returns the same content id, so a retry is safe.
      */
      const data = await apiRequest<unknown>(
        'POST',
        `${API_V1}/generations/${encodeURIComponent(current.id)}/accept`,
      );
      const contentId = field(data, 'contentId');
      setDecisions((previous) => ({
        ...previous,
        [current.id]: { kind: 'kept', contentId: typeof contentId === 'string' ? contentId : null },
      }));
      setConfirming(false);
      announce('Kept.', index + 1);
      advance();
    } catch (cause: unknown) {
      // The dialog stays open on a failure it caused, so the answer lands where the press was.
      setKeepError(cause);
      setAnnouncement(`Keeping failed. ${apiErrorMessage(cause)}`);
    } finally {
      setKeeping(false);
    }
  }, [advance, announce, current, index, keeping]);

  /** Pressing Keep either asks for confirmation or accepts, depending on what it costs. */
  const onKeepPressed = useCallback(() => {
    if (!current || keeping) return;
    // The right arrow reaches this without going through the button at all, and the button is
    // `aria-disabled` rather than `disabled` so that a keyboard user can still land on it and
    // hear what it says. Both routes are why the gate is checked here rather than only in the
    // markup — a shortcut that bypasses a block is a block with a documented way around it.
    if (current.reviewVerdict === 'withheld') {
      setAnnouncement('Brand-safety review withheld this suggestion. Skip it and generate another.');
      return;
    }
    if (needsConfirm) {
      setConfirming(true);
      return;
    }
    void keep();
  }, [current, keep, keeping, needsConfirm]);

  const generate = useCallback(async () => {
    setPhase({ kind: 'generating' });
    setKeepError(null);
    setAnnouncement(`Writing ${count} suggestions. Nothing is charged.`);
    try {
      const trimmed = prompt.trim();
      const workspaceId = currentWorkspaceId();
      const data = await apiRequest<unknown>('POST', `${API_V1}/generations`, {
        body: {
          count,
          ...(format ? { format } : {}),
          ...(trimmed ? { prompt: trimmed } : {}),
          // The brand the header is showing. Absent, the API writes for the team's default
          // workspace, which is the wrong brand for anyone who has switched.
          ...(workspaceId ? { workspaceId } : {}),
        },
      });
      const list = toSuggestions(data);
      if (list.length === 0) {
        setPhase({ kind: 'failed', error: null });
        return;
      }
      decksRef.current = {};
      setDecks({});
      setBatch(list);
      setIndex(0);
      setDecisions({});
      setPhase({ kind: 'reviewing' });
      setAnnouncement(`${list.length} suggestions ready. Card 1 of ${list.length}. ${list[0].caption}`);
    } catch (cause: unknown) {
      if (cause instanceof DOMException && cause.name === 'AbortError') return;
      setPhase({ kind: 'failed', error: cause });
      setAnnouncement(apiErrorMessage(cause));
    }
  }, [count, format, prompt]);

  /*
    Focus moves in effects, after the commit that rendered the target: these updates follow an
    `await`, so a microtask could run before the node exists.
  */
  useEffect(() => {
    if (phase.kind === 'reviewing') cardRef.current?.focus();
    if (phase.kind === 'failed') failureRef.current?.focus();
  }, [phase.kind]);

  useEffect(() => {
    if (keepError !== null && !confirming) cardErrorRef.current?.focus();
  }, [confirming, keepError]);

  useEffect(() => {
    if (phase.kind === 'reviewing' && index >= batch.length && batch.length > 0) {
      doneRef.current?.focus();
    }
  }, [batch.length, index, phase.kind]);

  /*
    Keyboard shortcuts, on the window. Ignored inside fields and while the confirmation is open.
  */
  useEffect(() => {
    if (phase.kind !== 'reviewing' || confirming) return;
    function onKeyDown(event: KeyboardEvent) {
      if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (target && (target.isContentEditable || /^(input|textarea|select)$/i.test(target.tagName))) return;
      if (keeping) return;

      if (event.key === 'ArrowLeft') {
        event.preventDefault();
        skip();
      } else if (event.key === 'ArrowRight') {
        event.preventDefault();
        if (decision?.kind === 'kept') {
          announce('Already kept.', index + 1);
          advance();
        } else {
          onKeepPressed();
        }
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [advance, announce, confirming, decision, index, keeping, onKeepPressed, phase.kind, skip]);

  const unsafeBoxes = useMemo(() => {
    if (deckState?.kind !== 'ready') return 0;
    return boxesUnderSafeArea(deckState.deck);
  }, [deckState]);

  const chosenFormat = format ? formatOf(format) : null;
  const countChoices = useMemo(() => {
    const values: number[] = [];
    for (let value = countMin; value <= countMax; value += 1) values.push(value);
    return values;
  }, [countMax, countMin]);

  const costLine =
    cost === 0
      ? 'Keeping this one uses nothing.'
      : cost === null
        ? 'This screen does not know what this format costs to keep, so it asks first.'
        : 'Keeping this one starts a render that uses part of your plan.';

  const windowMinutes = Math.round(batchWindowSeconds / 60);

  return (
    <div className="lt-screen lt-turbo">
      <header className="lt-screen-head">
        <div>
          <h1>Turbo review</h1>
          <p>
            One suggestion at a time. Keep the ones worth posting, skip the rest. Generating is
            free, so throwing most of a batch away is the normal way to use this.
          </p>
        </div>
        <a className="lt-btn lt-btn-quiet" href="/app/generations">
          Scan the list instead
        </a>
      </header>

      {/* The live region exists from first render: a region added at the same moment as its text
          is a region that announces nothing. */}
      <p className="lt-sr-only" role="status" aria-live="polite">
        {announcement}
      </p>

      <div className="lt-turbo-layout">
        <div className="lt-turbo-rail">
          <form
            className="lt-panel lt-turbo-form"
            onSubmit={(event) => {
              event.preventDefault();
              void generate();
            }}
          >
            <h2 className="lt-turbo-rail-title">New batch</h2>

            <div className="lt-field">
              <label htmlFor={countId}>Suggestions</label>
              <select
                id={countId}
                className="lt-select"
                value={count}
                onChange={(event) => setCount(Number(event.target.value))}
              >
                {countChoices.map((value) => (
                  <option key={value} value={value}>
                    {value}
                  </option>
                ))}
              </select>
            </div>

            <div className="lt-field">
              <label htmlFor={formatId}>Format</label>
              <select
                id={formatId}
                className="lt-select"
                value={format}
                onChange={(event) => setFormat(event.target.value)}
                aria-describedby={`${formatId}-hint`}
              >
                <option value="">Mixed, chosen from your brand</option>
                <optgroup label="Turbo: free to keep">
                  {FORMATS.filter((entry) => entry.tier === 'turbo').map((entry) => (
                    <option key={entry.id} value={entry.id}>
                      {entry.name}
                    </option>
                  ))}
                </optgroup>
                <optgroup label="Studio: uses the plan on keep">
                  {FORMATS.filter((entry) => entry.tier === 'studio').map((entry) => (
                    <option key={entry.id} value={entry.id}>
                      {entry.name}
                    </option>
                  ))}
                </optgroup>
              </select>
              <p className="lt-field-hint lt-faint" id={`${formatId}-hint`}>
                {chosenFormat === null
                  ? 'Looptake picks the mix from your brand context.'
                  : chosenFormat.tier === 'turbo'
                    ? `Keeping a ${chosenFormat.name} uses nothing.`
                    : `Keeping a ${chosenFormat.name} uses part of your plan when it renders.`}
              </p>
            </div>

            <div className="lt-field">
              <label htmlFor={promptId}>
                Steer this batch <span className="lt-faint">(optional)</span>
              </label>
              <input
                id={promptId}
                className="lt-input"
                type="text"
                value={prompt}
                onChange={(event) => setPrompt(event.target.value)}
                placeholder="A launch, a season, an objection to answer"
                autoComplete="off"
              />
            </div>

            <button
              className="lt-btn lt-btn-quiet lt-turbo-generate"
              type="submit"
              aria-busy={phase.kind === 'generating'}
            >
              {phase.kind === 'generating'
                ? 'Writing the batch'
                : batch.length > 0
                  ? 'Generate another batch'
                  : 'Generate a batch'}
            </button>

            {batch.length > 0 && (
              <p className="lt-label lt-faint">
                Cards you have not decided on stay pending in your queue. A new batch does not
                remove them.
              </p>
            )}
          </form>

          <section className="lt-panel lt-turbo-econ" aria-labelledby={costId}>
            <h2 className="lt-turbo-rail-title" id={costId}>
              What this costs
            </h2>
            <dl className="lt-kv">
              <div>
                <dt>Generating</dt>
                <dd>
                  A little of the plan for the writing, at the model&rsquo;s price.
                </dd>
              </div>
              <div>
                <dt>Skipping</dt>
                <dd>
                  Free and local. The suggestion stays pending and stays in your{' '}
                  <a href="/app/generations">queue</a>.
                </dd>
              </div>
              <div>
                <dt>Keeping</dt>
                <dd>
                  Free for a Turbo format. A Studio format uses part of your plan when its render
                  starts, and asks first.
                </dd>
              </div>
              <div>
                <dt>Limit</dt>
                <dd>
                  <span className="lt-num">{batchLimit}</span> batches every{' '}
                  <span className="lt-num">{windowMinutes}</span> minutes. Batch size does not
                  count against it.
                </dd>
              </div>
            </dl>
          </section>
        </div>

        <div className="lt-turbo-stage">
          {phase.kind === 'idle' && (
            <section className="lt-state" aria-labelledby={`${ids}-empty`}>
              <h2 id={`${ids}-empty`}>Nothing to review yet</h2>
              <p>
                Looptake reads your website, writes suggestions from it, and shows them here one at
                a time. Pick a size on the left and generate the first batch. The writing uses a little
                of the plan, so the first thing to do with it is throw most of it away.
              </p>
              <ul className="lt-turbo-empty-list">
                <li>Every card shows the rendered preview, the hook, the caption and the hashtags.</li>
                <li>Keep sends it to your content library. Skip leaves it pending in the queue.</li>
                <li>The left and right arrow keys do both, and so do the two buttons.</li>
              </ul>
              <button className="lt-btn lt-btn-primary" type="button" onClick={() => void generate()}>
                Generate <span className="lt-num">{count}</span> suggestions
              </button>
            </section>
          )}

          {phase.kind === 'generating' && (
            <section className="lt-turbo-card" aria-labelledby={`${ids}-busy`}>
              <div className="lt-turbo-preview">
                <PreviewFrame state={{ kind: 'loading' }} slideIndex={0} hook="" />
              </div>
              <div className="lt-turbo-body">
                <p className="lt-working">
                  <LoopMark />
                  Writing the batch
                </p>
                <h2 id={`${ids}-busy`} className="lt-turbo-hook">
                  Writing <span className="lt-num">{count}</span>{' '}
                  {count === 1 ? 'suggestion' : 'suggestions'} from your brand context.
                </h2>
                <p className="lt-dim">
                  This runs while you wait rather than in a queue, so it takes a few seconds.
                  Nothing is charged whether it works or not.
                </p>
                <span className="lt-skel lt-turbo-skel-line" aria-hidden="true" />
                <span className="lt-skel lt-turbo-skel-line" aria-hidden="true" />
              </div>
            </section>
          )}

          <RunVerifyPrompt />
          {phase.kind === 'failed' && (
            /*
              Like the shared `Failed`, but takes focus and offers sign-in when the session expired.
            */
            <div className="lt-error" ref={failureRef} tabIndex={-1} role="alert">
              <p className="lt-error-title">The batch did not arrive</p>
              <p>
                {phase.error === null
                  ? 'Looptake answered with no suggestions at all.'
                  : apiErrorMessage(phase.error)}
              </p>
              <p>A failed batch uses nothing, and nothing was queued.</p>
              <div className="lt-cluster">
                <button className="lt-btn lt-btn-primary" type="button" onClick={() => void generate()}>
                  {phase.error === null || isRetryable(phase.error) ? 'Try again' : 'Generate a batch'}
                </button>
                {needsAccount(phase.error) && (
                  <a className="lt-btn lt-btn-quiet" href="/app/sign-in">
                    Sign in
                  </a>
                )}
              </div>
            </div>
          )}

          {phase.kind === 'reviewing' && current && (
            <article
              className="lt-turbo-card"
              ref={cardRef}
              tabIndex={-1}
              aria-labelledby={hookId}
              data-stack={Math.min(remaining - 1, 2)}
            >
              <div className="lt-turbo-preview">
                <PreviewFrame state={deckState} slideIndex={slideIndex} hook={current.caption} />

                {deckState?.kind === 'ready' && deckState.deck.slides.length > 1 && (
                  <div className="lt-turbo-slides">
                    <button
                      className="lt-btn lt-btn-quiet lt-btn-sm"
                      type="button"
                      onClick={() => setSlideIndex((value) => Math.max(0, value - 1))}
                      aria-disabled={slideIndex === 0}
                    >
                      Previous slide
                    </button>
                    <span className="lt-label lt-faint">
                      Slide <span className="lt-num">{slideIndex + 1}</span> of{' '}
                      <span className="lt-num">{deckState.deck.slides.length}</span>
                    </span>
                    <button
                      className="lt-btn lt-btn-quiet lt-btn-sm"
                      type="button"
                      onClick={() =>
                        setSlideIndex((value) => Math.min(deckState.deck.slides.length - 1, value + 1))
                      }
                      aria-disabled={slideIndex === deckState.deck.slides.length - 1}
                    >
                      Next slide
                    </button>
                  </div>
                )}

                <p className="lt-label lt-faint lt-turbo-preview-note">
                  {deckState === undefined || deckState.kind === 'loading' ? (
                    'Reading the deck for this suggestion.'
                  ) : deckState.kind === 'failed' ? (
                    <>
                      {deckState.message} The card beside it is complete, so you can still decide.{' '}
                      <button
                        className="lt-btn lt-btn-ghost lt-btn-sm"
                        type="button"
                        onClick={() => {
                          const rest = { ...decksRef.current };
                          delete rest[current.id];
                          decksRef.current = rest;
                          setDecks(rest);
                          loadDeck(current.id);
                        }}
                      >
                        Load the preview again
                      </button>
                    </>
                  ) : (
                    <>
                      <span className="lt-num">{secondsLabel(deckState.deck.durationMs)}</span>s ·{' '}
                      {deckState.deck.ratio} · <span className="lt-num">{deckState.deck.fps}</span> fps.
                      The dashed box is what the platform covers with its own interface.
                    </>
                  )}
                </p>
              </div>

              <div className="lt-turbo-body">
                <p className="lt-turbo-progress">
                  <BatchLoop decided={index} total={batch.length} />
                  <span className="lt-label">
                    Card <span className="lt-num">{index + 1}</span> of{' '}
                    <span className="lt-num">{batch.length}</span>
                  </span>
                  <span className="lt-label lt-faint">
                    Kept <span className="lt-num">{keptCount}</span> · Skipped{' '}
                    <span className="lt-num">{skippedCount}</span>
                  </span>
                </p>

                <div className="lt-chips">
                  <span className="lt-badge">{formatName(current.format)}</span>
                  <span className={cost === 0 ? 'lt-badge lt-badge-good' : 'lt-badge lt-badge-warn'}>
                    {cost === 0
                      ? 'Turbo · free to keep'
                      : cost === null
                        ? 'Cost unknown'
                        : 'Studio · uses the plan'}
                  </span>
                  {current.angle !== null && <span className="lt-badge">{current.angle}</span>}
                </div>

                <h2 className="lt-turbo-hook" id={hookId}>
                  {current.caption}
                </h2>
                <p className="lt-label lt-faint">This is the line that burns into the frame.</p>

                {current.score !== null && <ScoreMeter score={current.score} />}

                <dl className="lt-kv">
                  {current.postCaption !== null && (
                    <div>
                      <dt>Post caption</dt>
                      <dd>{current.postCaption}</dd>
                    </div>
                  )}
                  {current.hashtags.length > 0 && (
                    <div>
                      <dt>Hashtags</dt>
                      <dd className="lt-chips">
                        {current.hashtags.map((tag) => (
                          <span className="lt-chip" key={tag}>
                            {tag}
                          </span>
                        ))}
                      </dd>
                    </div>
                  )}
                  {current.why !== null && (
                    <div>
                      <dt>Why this one</dt>
                      <dd>{current.why}</dd>
                    </div>
                  )}
                </dl>

                {current.findings.length > 0 && (
                  <div className={withheld ? 'lt-turbo-blocked' : 'lt-turbo-warn'} role="note">
                    <p>
                      <span className="lt-turbo-warn-mark">
                        {withheld ? 'Withheld by brand-safety review:' : 'Brand-safety review:'}
                      </span>{' '}
                      {withheld
                        ? 'this cannot be kept until the copy changes. Skip it and generate another, or edit it in the queue.'
                        : 'worth a look before this publishes. It can still be kept.'}
                    </p>
                    <ul className="lt-turbo-findings">
                      {current.findings.map((finding, position) => (
                        <li key={`${finding.rule}-${position}`}>
                          <strong>{ruleLabel(finding.rule)}</strong>
                          {finding.quote !== '' && <span className="lt-turbo-quote">“{finding.quote}”</span>}
                          <span className="lt-label lt-faint">{finding.detail}</span>
                        </li>
                      ))}
                    </ul>
                  </div>
                )}

                {unsafeBoxes > 0 && (
                  <p className="lt-turbo-warn">
                    <span className="lt-turbo-warn-mark">Check the safe area:</span>{' '}
                    <span className="lt-num">{unsafeBoxes}</span>{' '}
                    {unsafeBoxes === 1 ? 'text box runs' : 'text boxes run'} under the
                    platform&rsquo;s own interface. It still posts; the covered words are the risk.
                  </p>
                )}

                {keepError !== null && !confirming && (
                  /*
                    After a timeout the page cannot know if the accept landed; pressing again is
                    safe because the endpoint returns the same content id.
                  */
                  <p className="lt-turbo-error" ref={cardErrorRef} tabIndex={-1} role="alert">
                    {apiErrorMessage(keepError)} Press Keep again: accepting the same suggestion
                    twice gives back the same content piece, so a second press cannot make a
                    second one.
                  </p>
                )}

                {decision?.kind === 'kept' ? (
                  <div className="lt-note">
                    <p>
                      <strong>Kept.</strong> It is a content piece now
                      {decision.contentId !== null && (
                        <>
                          , <span className="lt-mono">{decision.contentId}</span>
                        </>
                      )}
                      . Keeping cannot be undone from this screen.
                    </p>
                    <p>
                      <button
                        className="lt-btn lt-btn-primary"
                        type="button"
                        onClick={() => {
                          announce('Moving on.', index + 1);
                          advance();
                        }}
                      >
                        Next card <kbd className="lt-turbo-kbd" aria-hidden="true">→</kbd>
                      </button>
                    </p>
                  </div>
                ) : (
                  <>
                    <div className="lt-turbo-actions">
                      <button className="lt-btn lt-btn-quiet" type="button" onClick={skip}>
                        <kbd className="lt-turbo-kbd" aria-hidden="true">←</kbd> Skip
                      </button>
                      <button
                        className="lt-btn lt-btn-primary"
                        type="button"
                        ref={keepRef}
                        onClick={onKeepPressed}
                        aria-busy={keeping}
                        /*
                          Shown as unavailable (`aria-disabled`, so it stays in the tab order and is
                          announced). `onKeepPressed` checks the verdict itself, since the arrow key
                          bypasses the button.
                        */
                        aria-disabled={withheld}
                      >
                        {keeping ? (
                          'Keeping'
                        ) : withheld ? (
                          'Cannot keep'
                        ) : (
                          <>
                            Keep <kbd className="lt-turbo-kbd" aria-hidden="true">→</kbd>
                          </>
                        )}
                      </button>
                    </div>
                    <p className="lt-label lt-faint">
                      Left arrow skips, right arrow keeps, and the two buttons do the same thing.{' '}
                      {costLine}
                      {decision?.kind === 'skipped' && ' You skipped this one already.'}
                    </p>
                  </>
                )}

                {index > 0 && (
                  <p>
                    <button
                      className="lt-btn lt-btn-ghost lt-btn-sm"
                      type="button"
                      onClick={() => {
                        setIndex((value) => Math.max(0, value - 1));
                        announce('Back.', index - 1);
                      }}
                    >
                      Back to the previous card
                    </button>
                  </p>
                )}
              </div>
            </article>
          )}

          {phase.kind === 'reviewing' && !current && (
            <section className="lt-state" ref={doneRef} tabIndex={-1} aria-labelledby={`${ids}-done`}>
              <BatchLoop decided={batch.length} total={batch.length} />
              <h2 id={`${ids}-done`}>Batch reviewed</h2>
              <p className="lt-turbo-done-count">
                Kept <span className="lt-num">{keptCount}</span>, skipped{' '}
                <span className="lt-num">{skippedCount}</span> of{' '}
                <span className="lt-num">{batch.length}</span>.
              </p>
              <p>
                The skipped ones are still pending in your queue, not deleted. The next batch costs
                nothing, and you can run <span className="lt-num">{batchLimit}</span> of them every{' '}
                <span className="lt-num">{windowMinutes}</span> minutes.
              </p>
              <div className="lt-cluster">
                <button className="lt-btn lt-btn-primary" type="button" onClick={() => void generate()}>
                  Generate another batch
                </button>
                <a className="lt-btn lt-btn-quiet" href="/app/generations">
                  Open the queue
                </a>
              </div>
            </section>
          )}
        </div>
      </div>

      {/*
        The confirmation, shown only when keeping uses the plan. A native `<dialog>`.
      */}
      <Confirm
        open={confirming}
        title="Keep this suggestion?"
        cost={
          cost === null ? (
            'This build does not know what this format costs to render.'
          ) : (
            <ShareNote items={[{ model: 'studio_render', tier: '*', usd: cost }]} />
          )
        }
        confirmLabel={cost === null ? 'Keep it anyway' : 'Keep and render'}
        busyLabel="Keeping"
        busy={keeping}
        error={keepError}
        onConfirm={() => void keep()}
        onCancel={() => {
          if (keeping) return;
          setConfirming(false);
          /*
            Return focus to Keep explicitly: `showModal()` runs from an effect, so there may be no
            focused element to restore.
          */
          keepRef.current?.focus();
        }}
      >
        <p>
          {current ? formatName(current.format) : 'This format'} is a Studio format, so accepting it
          starts a render on Looptake rather than a deck your browser can draw. Generating this batch
          was free; this is the media spend.
        </p>
        <p>Skipping instead costs nothing and leaves the suggestion pending in your queue.</p>
      </Confirm>
    </div>
  );
}
