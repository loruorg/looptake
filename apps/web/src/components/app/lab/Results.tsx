/**
 * Results: the Compare grid for one run (a cell per model, or per language for a dub) and the run
 * history under it.
 *
 * A cell states its status, plays a video muted on hover, plays a sound take in a player, opens a
 * picture or clip in a viewer on click, and shows the quote and then the provider cost. Its actions
 * take the take further: like, Finish, "Use in" another tool, download, re-run with the seed, and
 * Revise with notes on what to change.
 */
import { useEffect, useId, useRef, useState } from 'react';
import type { CSSProperties, Ref } from 'react';
import { formatUsd } from '../../../lib/catalog';
import type { RunKind, RunSettings } from '../../../lib/director';
import { CLIP_TOOL_MODEL } from '../../../lib/director';
import type { LabItem, LabOutput, LabRun, RunRequest } from '../../../lib/lab';
import { isActive } from '../../../lib/lab';
import { frameLabel } from '../../../lib/lips';
import type { LabSource } from '../../../lib/labSource';
import { sourceLinks } from '../../../lib/labSource';
import { dateTimeLabel } from '../format';
import { Empty, Failed, LoopMark, Loading } from '../ScreenState.tsx';
import { takesSeed } from './Settings';
import { DownloadTake, LikeTake } from './TakeMarks';
import { ShareButton } from '../share/SharePanel';
import UseIn from './UseIn';
import ReviseTake from './ReviseTake';
import {
  MODELS_BY_ID,
  clock,
  cssRatio,
  displayable,
  hostOf,
  languageName,
  prefersReducedMotion,
  safeHref,
} from './shared';

/** What the Lab knows about a run it started that the API may not echo back. */
export interface RunMeta {
  kind: string;
  prompt: string;
  aspectRatio: string | null;
  startedAt: number;
  /** The USD price the run bar showed per model, until the receipt arrives. */
  quotes: Record<string, number>;
  purpose: 'run' | 'finish' | 'sheet';
  /** The settings the run was priced with, for the finish tier and its price. */
  settings: RunSettings | null;
  /** The request as sent, for a re-run. */
  body: RunRequest | null;
  sheetKind?: 'character' | 'location' | 'prop';
  sheetDescription?: string;
  /** The element the sheet is of, so a kept take joins it. */
  sheetElementId?: string;
}

export interface CellActions {
  /** The price of finishing this item, or null when it cannot be finished. */
  readonly finishPrice: (run: LabRun, item: LabItem) => { readonly usd: number; readonly upscale: boolean } | null;
  readonly onFinish: (run: LabRun, item: LabItem) => void;
  /** Opens a Lab tool with a take in it, as the "Use in" menu picks. */
  readonly onUse: (source: LabSource) => void;
  /** Keeps the item a like or a download answered with. */
  readonly onMarked: (item: LabItem) => void;
  readonly onRerun: (run: LabRun, item: LabItem) => void;
  /** Notes on a take turned into a new prompt in the Director: an error message, or null. */
  readonly onRevise: (run: LabRun, notes: string) => Promise<string | null>;
  readonly onSaveSheet: (run: LabRun, url: string) => void;
  /** The finish run's item for a draft item, once Finish was pressed. */
  readonly finishOf: (itemId: string) => LabItem | null;
  readonly finishError: (itemId: string) => string | null;
  readonly finishing: (itemId: string) => boolean;
}

const STATUS: Record<LabItem['status'], { label: string; tone: string }> = {
  queued: { label: 'Queued', tone: 'lt-badge' },
  running: { label: 'Running', tone: 'lt-badge lt-badge-warn' },
  succeeded: { label: 'Done', tone: 'lt-badge lt-badge-good' },
  failed: { label: 'Failed', tone: 'lt-badge lt-badge-bad' },
};

/** The first line of a prompt without its Director heading: `Goal: A raccoon…` → `A raccoon…`. */
function promptTitle(prompt: string | null | undefined): string | null {
  const first = prompt?.split('\n').find((line) => line.trim() !== '' && !/^[A-Z][\w &]*:$/.test(line.trim()));
  if (!first) return null;
  return first.replace(/^(Goal|Subject & action|Shot|Place|Set):\s*/, '');
}

function modelName(id: string): string {
  if (id === CLIP_TOOL_MODEL) return 'Clip tool';
  return MODELS_BY_ID.get(id)?.name ?? id;
}

const KIND_LABELS: Record<RunKind, string> = {
  image: 'Image',
  video: 'Video',
  edit: 'Edit',
  upscale: 'Upscale',
  avatar: 'Talking photo',
  speech: 'Speech',
  voice: 'Voice change',
  music: 'Music',
  dub: 'Language swap',
  lipsync: 'Lipsync',
  caption: 'Caption',
  remix: 'Remix',
  faceswap: 'Face swap',
  trim: 'Trim',
  reframe: 'Reframe',
  sound: 'Sound',
  speed: 'Speed',
  grade: 'Colour look',
  join: 'Join clips',
  cutout: 'Remove background',
  relight: 'Relight',
  expand: 'Expand',
  resync: 'Lip re-sync',
};

/**
 * True when a run's takes are sound only: speech and music always, a voice change or dub when its
 * source was a recording. Their cells are a player, not a frame.
 */
function soundOnly(run: LabRun, meta: RunMeta | null): boolean {
  if (run.kind === 'speech' || run.kind === 'music') return true;
  if (run.kind !== 'voice' && run.kind !== 'dub') return false;
  if (meta?.body) return meta.body.sourceAudioUrl !== undefined;
  const first = run.items.find((item) => item.outputs[0])?.outputs[0];
  return first?.kind === 'audio';
}

/** A video URL with a time fragment, so Safari paints a first frame before it plays. */
function poster(url: string): string {
  return url.includes('#') ? url : `${url}#t=0.1`;
}

function startOf(run: LabRun, item: LabItem, meta: RunMeta | null): number | null {
  const stamp = Date.parse(item.startedAt ?? run.createdAt ?? '');
  if (Number.isFinite(stamp)) return stamp;
  return meta?.startedAt ?? null;
}

/** A sound take: a player when the page may play it inline, else a link to the file. */
function Sound({ output, label, className }: { readonly output: LabOutput; readonly label: string; readonly className: string }) {
  if (displayable(output.url)) {
    return <audio className={className} src={output.url} controls preload="none" aria-label={label} />;
  }
  const href = safeHref(output.url);
  return href ? (
    <a className="lt-lab-cell-file" href={href} target="_blank" rel="noopener noreferrer">
      Open the file on {hostOf(output.url)}
    </a>
  ) : null;
}

function Media({ output, label }: { readonly output: LabOutput; readonly label: string }) {
  const ref = useRef<HTMLVideoElement>(null);
  if (output.kind === 'video') {
    return (
      <video
        ref={ref}
        className="lt-lab-media"
        src={poster(output.url)}
        muted
        loop
        playsInline
        preload="metadata"
        aria-label={label}
        onMouseEnter={() => {
          if (!prefersReducedMotion()) void ref.current?.play().catch(() => {});
        }}
        onMouseLeave={() => {
          const video = ref.current;
          if (!video) return;
          video.pause();
          video.currentTime = 0.1;
        }}
      />
    );
  }
  return (
    <img
      className="lt-lab-media"
      src={output.url}
      alt={label}
      width={output.width ?? 720}
      height={output.height ?? 1280}
      loading="lazy"
    />
  );
}

function Cell({
  run,
  item,
  meta,
  now,
  actions,
  onOpen,
}: {
  readonly run: LabRun;
  readonly item: LabItem;
  readonly meta: RunMeta | null;
  readonly now: number;
  readonly actions: CellActions;
  readonly onOpen: (item: LabItem, output: LabOutput) => void;
}) {
  const [showDraft, setShowDraft] = useState(false);
  const finished = actions.finishOf(item.id);
  const final = finished && finished.status === 'succeeded' && finished.outputs[0] ? finished : null;
  const shown = final && !showDraft ? final : item;
  const output = shown.outputs[0] ?? null;
  // A voice change or dub of a clip returns the clip and its new voice track.
  const track = output?.kind !== 'audio' ? (shown.outputs.find((entry) => entry.kind === 'audio') ?? null) : null;
  // A clip tool runs no model: its take is named for the tool.
  const tool = item.model === CLIP_TOOL_MODEL;
  const name = tool && run.kind ? KIND_LABELS[run.kind] : modelName(item.model);
  const language = item.params.language;
  const title = language ? languageName(language) : name;
  const voice = item.params.clone ? 'cloned voice' : item.params.voice;
  const detail = language
    ? [name, voice]
    : tool
      ? ['Uses nothing']
      : [MODELS_BY_ID.get(item.model)?.lab, shown.tier === '*' ? null : shown.tier, voice, frameLabel(item.params)];
  const status = STATUS[shown.status];
  const start = startOf(run, item, meta);
  const quote = meta?.quotes[item.model] ?? null;
  const unlimited = item.lane === 'relaxed';
  const price = item.status === 'succeeded' ? actions.finishPrice(run, item) : null;
  const sound = soundOnly(run, meta);
  const ratio = cssRatio(run.aspectRatio ?? meta?.aspectRatio) ?? '9 / 16';
  const finishBusy = actions.finishing(item.id) || (finished !== null && isActive(finished.status));
  const finishError = actions.finishError(item.id) ?? (finished?.status === 'failed' ? (finished.error ?? 'The finish failed. It used nothing.') : null);
  const href = output ? safeHref(output.url) : null;
  const seeded = run.kind === null || takesSeed(run.kind);

  return (
    <li className="lt-lab-cell" data-status={shown.status}>
      <div
        className="lt-lab-cell-frame"
        data-sound={sound || output?.kind === 'audio' ? 'true' : undefined}
        style={{ '--lt-cell-ratio': ratio } as CSSProperties}
      >
        {output?.kind === 'audio' ? (
          <Sound output={output} label={`${title} take`} className="lt-lab-cell-audio" />
        ) : output && displayable(output.url) ? (
          <button
            type="button"
            className="lt-lab-cell-open"
            aria-label={`Open the ${title} take`}
            onClick={() => onOpen(shown, output)}
          >
            <Media output={output} label={`${title} take`} />
          </button>
        ) : output && href ? (
          <a className="lt-lab-cell-file" href={href} target="_blank" rel="noopener noreferrer">
            Open the file on {hostOf(output.url)}
          </a>
        ) : shown.status === 'failed' ? (
          <span className="lt-lab-cell-empty">
            <span className="lt-lab-cell-glyph" aria-hidden="true">
              ×
            </span>
          </span>
        ) : shown.status === 'succeeded' ? (
          <span className="lt-lab-cell-empty lt-faint">No file came back.</span>
        ) : (
          <span className="lt-lab-cell-empty lt-lab-cell-wait">
            {shown.status === 'running' ? <LoopMark /> : <span className="lt-skel lt-lab-cell-skel" aria-hidden="true" />}
          </span>
        )}
        <span className="lt-lab-cell-status">
          <span className={status.tone}>
            {final && !showDraft ? 'Final' : status.label}
            {shown.status === 'running' && start !== null && <span className="lt-num"> {clock(now - start)}</span>}
          </span>
          {run.draft && !final && item.status === 'succeeded' && <span className="lt-badge">Draft</span>}
        </span>
      </div>

      <div className="lt-lab-cell-body">
        <p className="lt-lab-cell-name">
          <span>{title}</span>
          <span className="lt-faint lt-label">{detail.filter(Boolean).join(' · ')}</span>
        </p>

        {track && item.status === 'succeeded' && (
          <Sound output={track} label={`${title} voice track`} className="lt-lab-cell-track" />
        )}

        <p className="lt-lab-cell-price lt-label">
          {unlimited ? (
            <span>Unlimited</span>
          ) : item.providerUsd !== null ? (
            <span>
              <span className="lt-faint">Provider cost</span> <span className="lt-num">{formatUsd(item.providerUsd)}</span>
            </span>
          ) : (
            quote !== null && (
              <span>
                <span className="lt-faint">Quote</span> <span className="lt-num">{formatUsd(quote)}</span>
              </span>
            )
          )}
          {item.seed !== null && (
            <span>
              <span className="lt-faint">Seed</span> <span className="lt-num lt-mono">{item.seed}</span>
            </span>
          )}
        </p>

        {item.status === 'failed' && (
          <p className="lt-lab-cell-error lt-label">
            {item.error ? `${item.error} ` : ''}It used nothing.
          </p>
        )}

        {finishBusy && (
          <p className="lt-label lt-dim lt-lab-cell-note">
            <LoopMark /> {price?.upscale ? 'Upscaling' : 'Finishing'}
          </p>
        )}
        {finishError && <p className="lt-lab-cell-error lt-label">{finishError}</p>}

        {item.status === 'succeeded' && output && (
          <div className="lt-lab-cell-actions">
            <LikeTake item={shown} onMarked={actions.onMarked} />
            {price && !final && (
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-busy={finishBusy}
                aria-disabled={finishBusy}
                onClick={() => {
                  if (!finishBusy) actions.onFinish(run, item);
                }}
              >
                {price.upscale ? 'Upscale' : 'Finish'} · {formatUsd(price.usd)}
              </button>
            )}
            {final && (
              <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" aria-pressed={showDraft} onClick={() => setShowDraft(!showDraft)}>
                {showDraft ? 'Show final' : 'Show draft'}
              </button>
            )}
            {meta?.purpose === 'sheet' && (
              <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => actions.onSaveSheet(run, output.url)}>
                Save to Cast &amp; Sets
              </button>
            )}
            <UseIn links={sourceLinks(output.kind, output.url, output.seconds)} onUse={actions.onUse} />
            {track && (
              <UseIn links={sourceLinks('audio', track.url, track.seconds)} onUse={actions.onUse} label="Use the track in" />
            )}
            {href && <DownloadTake item={shown} href={href} onMarked={actions.onMarked} />}
            <ShareButton target={{ kind: 'take', id: shown.id }} prompts />
            {item.seed !== null && seeded && meta?.purpose !== 'sheet' && (
              <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => actions.onRerun(run, item)}>
                Re-run with seed
              </button>
            )}
            {(run.kind === 'image' || run.kind === 'video') && run.prompt && meta?.purpose !== 'sheet' && (
              <ReviseTake onRevise={(notes) => actions.onRevise(run, notes)} />
            )}
          </div>
        )}
      </div>
    </li>
  );
}

function Viewer({
  open,
  onClose,
  item,
  output,
  prompt,
}: {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly item: LabItem | null;
  readonly output: LabOutput | null;
  readonly prompt: string | null;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) dialog.showModal();
    if (!open && dialog.open) dialog.close();
  }, [open]);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    const closed = () => onClose();
    dialog.addEventListener('close', closed);
    return () => dialog.removeEventListener('close', closed);
  }, [onClose]);

  const href = output ? safeHref(output.url) : null;

  return (
    <dialog
      className="lt-dialog lt-lab-viewer"
      ref={ref}
      aria-labelledby={titleId}
      onClick={(event) => {
        // A press on the backdrop lands on the dialog itself, outside its content.
        if (event.target === event.currentTarget) onClose();
      }}
    >
      {item && output && (
        <div className="lt-lab-viewer-body">
          <div className="lt-lab-viewer-head">
            <h2 id={titleId}>{modelName(item.model)}</h2>
            <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={onClose} autoFocus>
              Close
            </button>
          </div>
          <div className="lt-lab-viewer-media">
            {output.kind === 'video' ? (
              <video src={output.url} controls autoPlay={!prefersReducedMotion()} playsInline loop aria-label={`${modelName(item.model)} take`} />
            ) : (
              <img src={output.url} alt={`${modelName(item.model)} take`} width={output.width ?? 1080} height={output.height ?? 1920} />
            )}
          </div>
          <dl className="lt-kv lt-lab-viewer-facts">
            {item.tier && (
              <div>
                <dt>Tier</dt>
                <dd>{item.tier}</dd>
              </div>
            )}
            {item.seed !== null && (
              <div>
                <dt>Seed</dt>
                <dd className="lt-mono">{item.seed}</dd>
              </div>
            )}
            {item.providerUsd !== null && (
              <div>
                <dt>Provider cost</dt>
                <dd className="lt-num">{item.lane === 'relaxed' ? 'Unlimited' : formatUsd(item.providerUsd)}</dd>
              </div>
            )}
            {output.seconds !== null && (
              <div>
                <dt>Length</dt>
                <dd className="lt-num">{output.seconds} s</dd>
              </div>
            )}
          </dl>
          {prompt && (
            <details className="lt-lab-preview">
              <summary>Prompt text</summary>
              <pre className="lt-mono">{prompt}</pre>
            </details>
          )}
          {href && (
            <div className="lt-cluster">
              <a className="lt-btn lt-btn-quiet lt-btn-sm" href={href} download target="_blank" rel="noopener noreferrer">
                Download
              </a>
            </div>
          )}
        </div>
      )}
    </dialog>
  );
}

/** `3 done · 1 running`. */
function summary(run: LabRun): string {
  const counts = new Map<string, number>();
  for (const item of run.items) counts.set(item.status, (counts.get(item.status) ?? 0) + 1);
  const parts: string[] = [];
  for (const status of ['succeeded', 'running', 'queued', 'failed'] as const) {
    const count = counts.get(status);
    if (count) parts.push(`${count} ${STATUS[status].label.toLowerCase()}`);
  }
  return parts.join(' · ');
}

interface CompareProps {
  readonly run: LabRun | null;
  readonly meta: RunMeta | null;
  readonly now: number;
  readonly actions: CellActions;
  readonly headingRef: Ref<HTMLHeadingElement>;
  readonly modKey: string;
}

export function Compare({ run, meta, now, actions, headingRef, modKey }: CompareProps) {
  const ids = useId();
  const [viewing, setViewing] = useState<{ item: LabItem; output: LabOutput } | null>(null);
  const prompt = run?.prompt ?? meta?.prompt ?? null;

  return (
    <section className="lt-lab-results" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`} tabIndex={-1} ref={headingRef}>
          Compare
        </h2>
        {run && (
          <p className="lt-label lt-faint" aria-live="polite">
            {summary(run)}
          </p>
        )}
      </div>

      {run === null ? (
        <Empty title="Nothing has run yet">
          Pick up to six models, write the shot, and press Run or {modKey} Enter. Each model shows its
          price before you run, and a take that fails is refunded.
        </Empty>
      ) : (
        <>
          {promptTitle(prompt) && <p className="lt-lab-results-prompt lt-dim">{promptTitle(prompt)}</p>}
          {run.items.length === 0 ? (
            <Loading label="Waiting for the run to list its models." rows={1} height="12rem" />
          ) : (
            <ul
              className="lt-lab-grid"
              data-wide={
                soundOnly(run, meta) || !(cssRatio(run.aspectRatio ?? meta?.aspectRatio) ?? '9 / 16').startsWith('9 /')
                  ? 'true'
                  : undefined
              }
            >
              {run.items.map((item) => (
                <Cell
                  key={item.id}
                  run={run}
                  item={item}
                  meta={meta}
                  now={now}
                  actions={actions}
                  onOpen={(shownItem, output) => setViewing({ item: shownItem, output })}
                />
              ))}
            </ul>
          )}
        </>
      )}

      <Viewer
        open={viewing !== null}
        onClose={() => setViewing(null)}
        item={viewing?.item ?? null}
        output={viewing?.output ?? null}
        prompt={prompt}
      />
    </section>
  );
}

export type HistoryState =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly runs: readonly LabRun[]; readonly more: boolean }
  | { readonly kind: 'error'; readonly error: unknown; readonly message: string; readonly notLive: boolean };

interface HistoryProps {
  readonly state: HistoryState;
  /** Runs started from this tab, shown first when the API has not listed them yet. */
  readonly session: readonly LabRun[];
  readonly page: number;
  readonly onPage: (page: number) => void;
  readonly onOpen: (run: LabRun) => void;
  readonly onReload: () => void;
  readonly currentId: string | null;
}

export function History({ state, session, page, onPage, onOpen, onReload, currentId }: HistoryProps) {
  const ids = useId();
  const listed = state.kind === 'ready' ? state.runs : [];
  const known = new Set(listed.map((run) => run.id));
  const rows = page === 1 ? [...session.filter((run) => !known.has(run.id)), ...listed] : listed;

  return (
    <section className="lt-lab-history" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>History</h2>
        <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={onReload}>
          Refresh
        </button>
      </div>

      {state.kind === 'loading' && rows.length === 0 && <Loading label="Reading past runs." rows={3} height="3.5rem" />}
      {state.kind === 'error' && !state.notLive && (
        <Failed error={state.error} title="Past runs could not load." message={state.message} onRetry={onReload} />
      )}
      {state.kind === 'error' && state.notLive && rows.length === 0 && (
        <Empty title="History is not live yet">Runs you start from this tab are listed here until it is.</Empty>
      )}
      {state.kind !== 'loading' && rows.length === 0 && state.kind !== 'error' && (
        <Empty title="No runs yet">Every run lands here with its models, its price and its takes.</Empty>
      )}

      {rows.length > 0 && (
        <ul className="lt-rows lt-lab-history-rows">
          {rows.map((run) => {
            const status = STATUS[run.status];
            const cost = run.items.reduce((sum, item) => sum + (item.lane === 'relaxed' ? 0 : (item.providerUsd ?? 0)), 0);
            const first = run.items.find((item) => item.outputs[0] && displayable(item.outputs[0].url))?.outputs[0] ?? null;
            const languages = run.items.flatMap((item) => (item.params.language ? [languageName(item.params.language)] : []));
            const label = run.kind === 'dub' && languages.length > 0 ? `Into ${languages.join(', ')}` : promptTitle(run.prompt);
            return (
              <li key={run.id} className={run.id === currentId ? 'lt-row lt-row-current' : 'lt-row'}>
                {first ? (
                  first.kind === 'video' ? (
                    <video className="lt-lab-history-thumb" src={poster(first.url)} muted playsInline preload="metadata" aria-hidden="true" />
                  ) : first.kind === 'audio' ? (
                    <span className="lt-lab-history-thumb lt-lab-history-sound" aria-hidden="true">
                      <svg viewBox="0 0 24 24" width="20" height="20" fill="currentColor">
                        <rect x="3" y="9" width="2.5" height="6" rx="1.25" />
                        <rect x="8" y="5" width="2.5" height="14" rx="1.25" />
                        <rect x="13" y="8" width="2.5" height="8" rx="1.25" />
                        <rect x="18" y="10" width="2.5" height="4" rx="1.25" />
                      </svg>
                    </span>
                  ) : (
                    <img className="lt-lab-history-thumb" src={first.url} alt="" width={48} height={48} loading="lazy" />
                  )
                ) : (
                  <span className="lt-lab-history-thumb" aria-hidden="true" />
                )}
                <div className="lt-row-main">
                  <p className="lt-row-title">
                    <span className={status.tone}>{status.label}</span>
                    <span className="lt-lab-history-prompt">{label ?? (run.kind ? KIND_LABELS[run.kind] : 'Run')}</span>
                  </p>
                  <p className="lt-row-meta">
                    {run.kind && <span>{KIND_LABELS[run.kind]}</span>}
                    <span>
                      <span className="lt-num">{run.items.length}</span> {run.items.length === 1 ? 'model' : 'models'}
                    </span>
                    {run.draft && <span>Draft</span>}
                    {cost > 0 && (
                      <span>
                        <span className="lt-num">{formatUsd(cost)}</span>
                      </span>
                    )}
                    {run.createdAt && <span>{dateTimeLabel(run.createdAt)}</span>}
                  </p>
                </div>
                <div className="lt-row-actions">
                  <button
                    type="button"
                    className="lt-btn lt-btn-quiet lt-btn-sm"
                    aria-pressed={run.id === currentId}
                    onClick={() => onOpen(run)}
                  >
                    {run.id === currentId ? 'In Compare' : 'Open'}
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {state.kind === 'ready' && (page > 1 || state.more) && (
        <nav className="lt-pager" aria-label="History pages">
          <div className="lt-cluster">
            <button
              type="button"
              className="lt-btn lt-btn-quiet lt-btn-sm"
              aria-disabled={page === 1}
              onClick={() => {
                if (page > 1) onPage(page - 1);
              }}
            >
              Previous
            </button>
            <button
              type="button"
              className="lt-btn lt-btn-quiet lt-btn-sm"
              aria-disabled={!state.more}
              onClick={() => {
                if (state.more) onPage(page + 1);
              }}
            >
              Next
            </button>
          </div>
          <p className="lt-pager-count">
            Page <span className="lt-num">{page}</span>
          </p>
        </nav>
      )}
    </section>
  );
}
