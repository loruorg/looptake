/**
 * The command palette: ⌘K (Ctrl K) anywhere in the app, or the Search button. Finds tools,
 * screens, catalog models and recent runs; tabs All, Tools and Models; a preview of the highlighted
 * row on wide screens.
 *
 * A native `<dialog>` opened with `showModal()`, so focus stays inside and the page behind is
 * inert. The field is a combobox over a listbox; arrows move, Enter opens, Tab switches tab,
 * Escape closes. Runs load once, on the first open.
 */
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { CATALOG } from '../../data/catalog.gen';
import { ACCOUNT_LINKS, NAV_GROUPS, TOOLS, type Pastel } from '../../data/appTools';
import { TOOL_MEDIA } from '../../data/toolMedia';
import type { CatalogModel } from '../../lib/catalog';
import { listRuns, type LabRun } from '../../lib/lab';
import { search, step } from '../../lib/palette';
import { currentWorkspaceId } from '../../lib/workspace';
import type { IconName } from './icons';
import Icon from './Icon';
import { displayable, fromLabel, modeOfKind, pastelOfKind, reducedMotion, withCurrentWorkspace } from './media';

type Tab = 'all' | 'tools' | 'models';

const TABS: readonly { readonly id: Tab; readonly label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'tools', label: 'Tools' },
  { id: 'models', label: 'Models' },
];

/** Matches the exit animation in `app-screen.css`. */
const CLOSE_MS = 140;
const RUNS_SHOWN = 5;

interface Row {
  readonly id: string;
  readonly section: 'Tools' | 'Screens' | 'Models' | 'Recent runs';
  readonly label: string;
  readonly detail: string;
  readonly keywords?: string;
  readonly href: string;
  readonly icon: IconName;
  readonly pastel: string;
  readonly media?: { poster: string; preview?: string };
  readonly model?: CatalogModel;
  readonly run?: LabRun;
}

const TOOL_ROWS: readonly Row[] = TOOLS.map((tool) => ({
  id: `tool-${tool.id}`,
  section: 'Tools',
  label: tool.label,
  detail: tool.line,
  keywords: tool.keywords,
  href: tool.href,
  icon: tool.icon,
  pastel: tool.pastel,
  media: TOOL_MEDIA[tool.id],
}));

const TOOL_HREFS = new Set(TOOLS.map((tool) => tool.href));

const SCREEN_ROWS: readonly Row[] = [
  ...NAV_GROUPS.flatMap((group) =>
    group.items
      .filter((item) => !TOOL_HREFS.has(item.href))
      .map((item) => ({ ...item, group: group.label })),
  ),
  ...ACCOUNT_LINKS.map((item) => ({ ...item, group: 'Account' })),
].map((item) => ({
  id: `screen-${item.id}`,
  section: 'Screens' as const,
  label: item.label,
  detail: item.group,
  keywords: item.keywords,
  href: item.href,
  icon: item.icon,
  pastel: (item.pastel as Pastel | undefined) ?? 'lavender',
}));

const KIND_LABEL: Record<string, string> = {
  video: 'Video',
  image: 'Image',
  edit: 'Video edit',
  upscale: 'Upscale',
  avatar: 'Talking photo',
  speech: 'Speech',
  music: 'Music',
  transcription: 'Transcription',
};

const KIND_ICON: Record<string, IconName> = {
  video: 'video',
  image: 'image',
  edit: 'remix',
  upscale: 'upscale',
  avatar: 'lipsync',
  speech: 'mic',
  music: 'music',
  transcription: 'captions',
};

const MODEL_ROWS: readonly Row[] = [...CATALOG.models]
  .sort((a, b) => Number(Boolean(b.featured)) - Number(Boolean(a.featured)))
  .map((model) => ({
    id: `model-${model.id}`,
    section: 'Models',
    label: model.name,
    detail: `${model.lab} · ${KIND_LABEL[model.kind] ?? model.kind} · ${fromLabel(model)}`,
    keywords: `${model.id} ${model.tags.join(' ')} ${model.bestFor ?? ''}`,
    href: `/app/lab?mode=${modeOfKind(model.kind)}&model=${encodeURIComponent(model.id)}`,
    icon: KIND_ICON[model.kind] ?? 'box',
    pastel: pastelOfKind(model.kind),
    model,
  }));

const MODEL_NAMES = new Map(CATALOG.models.map((model) => [model.id, model.name]));

function runRow(run: LabRun): Row {
  const models = [...new Set(run.items.map((item) => MODEL_NAMES.get(item.model) ?? item.model))];
  const output = run.items.flatMap((item) => item.outputs).find((entry) => displayable(entry.url));
  const prompt = (run.prompt ?? '').replace(/\s+/g, ' ').trim();
  return {
    id: `run-${run.id}`,
    section: 'Recent runs',
    label: prompt === '' ? 'Untitled run' : prompt.length > 70 ? `${prompt.slice(0, 68)}…` : prompt,
    detail: `${models.slice(0, 2).join(', ')}${models.length > 2 ? ` +${models.length - 2}` : ''} · ${statusWord(run.status)}`,
    keywords: models.join(' '),
    href: `/app/lab?mode=${modeOfKind(run.kind ?? 'video')}&run=${encodeURIComponent(run.id)}`,
    icon: 'clock',
    pastel: pastelOfKind(run.kind),
    media: output ? { poster: output.kind === 'image' ? output.url : '', preview: output.kind === 'video' ? output.url : undefined } : undefined,
    run,
  };
}

function statusWord(status: LabRun['status']): string {
  if (status === 'queued') return 'Queued';
  if (status === 'running') return 'Running';
  if (status === 'succeeded') return 'Done';
  if (status === 'failed') return 'Failed';
  return status;
}

type RunsState = { readonly kind: 'idle' | 'loading' | 'failed' } | { readonly kind: 'ready'; readonly runs: readonly LabRun[] };

export default function CommandPalette() {
  const ids = useId();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const tabsRef = useRef<HTMLDivElement>(null);
  const returnRef = useRef<HTMLElement | null>(null);
  const [open, setOpen] = useState(false);
  const [closing, setClosing] = useState(false);
  const [query, setQuery] = useState('');
  const [tab, setTab] = useState<Tab>('all');
  const [active, setActive] = useState(0);
  const [runs, setRuns] = useState<RunsState>({ kind: 'idle' });
  const [pill, setPill] = useState<{ x: number; w: number } | null>(null);

  const show = useCallback(() => {
    const dialog = dialogRef.current;
    if (!dialog || dialog.open) return;
    returnRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setQuery('');
    setTab('all');
    setActive(0);
    setClosing(false);
    dialog.showModal();
    setOpen(true);
  }, []);

  const hide = useCallback(() => {
    const dialog = dialogRef.current;
    if (!dialog?.open) return;
    const finish = () => {
      dialog.close();
      setOpen(false);
      setClosing(false);
      returnRef.current?.focus();
    };
    if (reducedMotion()) return finish();
    setClosing(true);
    window.setTimeout(finish, CLOSE_MS);
  }, []);

  // ⌘K / Ctrl K toggles; the Search buttons send `lt:palette`.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        if (dialogRef.current?.open) hide();
        else show();
      }
    };
    const onOpen = () => show();
    window.addEventListener('keydown', onKey);
    window.addEventListener('lt:palette', onOpen);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('lt:palette', onOpen);
    };
  }, [show, hide]);

  // Recent runs, once. A failure leaves the section out; the rest of the palette works.
  const asked = useRef(false);
  useEffect(() => {
    if (!open || asked.current) return;
    asked.current = true;
    setRuns({ kind: 'loading' });
    listRuns(1, 12, currentWorkspaceId()).then(
      (page) => setRuns({ kind: 'ready', runs: page.runs }),
      () => setRuns({ kind: 'failed' }),
    );
  }, [open]);

  const rows = useMemo<readonly Row[]>(() => {
    const typed = query.trim();
    const runRows = runs.kind === 'ready' ? runs.runs.map(runRow) : [];
    if (tab === 'models') return search(typed, MODEL_ROWS, typed === '' ? 40 : 60);
    if (tab === 'tools') return [...search(typed, TOOL_ROWS), ...search(typed, SCREEN_ROWS)];
    if (typed === '') {
      return [...TOOL_ROWS, ...runRows.slice(0, RUNS_SHOWN), ...MODEL_ROWS.filter((row) => row.model?.featured).slice(0, 6)];
    }
    return [
      ...search(typed, TOOL_ROWS),
      ...search(typed, SCREEN_ROWS, 6),
      ...search(typed, MODEL_ROWS, 8),
      ...search(typed, runRows, RUNS_SHOWN),
    ];
  }, [query, tab, runs]);

  const current = rows[Math.min(active, rows.length - 1)] ?? null;
  const optionId = (index: number) => `${ids}-opt-${index}`;

  useEffect(() => setActive(0), [query, tab]);

  // The field takes focus once the body has rendered.
  useEffect(() => {
    if (open) inputRef.current?.focus();
  }, [open]);

  // The highlighted row stays in view.
  useEffect(() => {
    if (!open) return;
    const node = document.getElementById(optionId(active));
    node?.scrollIntoView({ block: 'nearest' });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, open]);

  // The tab pill slides to the chosen tab: transform and width, measured.
  useLayoutEffect(() => {
    const node = tabsRef.current?.querySelector<HTMLElement>(`[data-tab="${tab}"]`);
    if (node) setPill({ x: node.offsetLeft, w: node.offsetWidth });
  }, [tab, open]);

  function go(row: Row | null, newTab = false) {
    if (!row) return;
    const href = withCurrentWorkspace(row.href);
    if (newTab) window.open(href, '_blank', 'noopener');
    else window.location.assign(href);
  }

  function onKeyDown(event: React.KeyboardEvent) {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      setActive((index) => step(index, event.key === 'ArrowDown' ? 1 : -1, rows.length));
    } else if (event.key === 'Home' && event.ctrlKey) {
      setActive(0);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      go(current, event.metaKey || event.ctrlKey);
    } else if (event.key === 'Tab') {
      event.preventDefault();
      const index = TABS.findIndex((entry) => entry.id === tab);
      setTab(TABS[step(index, event.shiftKey ? -1 : 1, TABS.length)].id);
    }
  }

  let lastSection = '';

  return (
    <dialog
      ref={dialogRef}
      className="lt-palette"
      data-closing={closing}
      aria-label="Search tools, models and runs"
      onCancel={(event) => {
        event.preventDefault();
        hide();
      }}
      onClick={(event) => {
        // A press on the backdrop lands on the dialog itself.
        if (event.target === dialogRef.current) hide();
      }}
    >
      {open && (
        <div className="lt-palette-body" onKeyDown={onKeyDown}>
          <div className="lt-palette-search">
            <Icon name="search" size={18} />
            <input
              ref={inputRef}
              className="lt-palette-input"
              type="text"
              role="combobox"
              aria-expanded="true"
              aria-controls={`${ids}-list`}
              aria-activedescendant={current ? optionId(Math.min(active, rows.length - 1)) : undefined}
              aria-autocomplete="list"
              placeholder="Search tools, models and runs"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              autoComplete="off"
              spellCheck={false}
            />
            <button type="button" className="lt-kbd lt-palette-esc" onClick={hide}>
              Esc
            </button>
          </div>

          <div className="lt-palette-tabs" role="tablist" aria-label="Show" ref={tabsRef}>
            {pill && (
              <span
                className="lt-palette-pill"
                aria-hidden="true"
                style={{ transform: `translateX(${pill.x}px)`, width: `${pill.w}px` }}
              />
            )}
            {TABS.map((entry) => (
              <button
                key={entry.id}
                type="button"
                role="tab"
                data-tab={entry.id}
                aria-selected={tab === entry.id}
                tabIndex={-1}
                onClick={() => {
                  setTab(entry.id);
                  inputRef.current?.focus();
                }}
              >
                {entry.label}
              </button>
            ))}
            <span className="lt-palette-count lt-num" aria-live="polite">
              {rows.length} {rows.length === 1 ? 'result' : 'results'}
            </span>
          </div>

          <div className="lt-palette-main">
            <div className="lt-palette-list" id={`${ids}-list`} role="listbox" ref={listRef} aria-label="Results">
              {rows.length === 0 && (
                <p className="lt-palette-none">
                  Nothing matches “{query.trim()}”. Try a tool, a model or a word from a prompt.
                </p>
              )}
              {rows.map((row, index) => {
                const head = row.section !== lastSection ? row.section : null;
                lastSection = row.section;
                return (
                  <div key={row.id} role="presentation">
                    {head && (
                      <p className="lt-palette-section" role="presentation">
                        {head}
                        {head === 'Recent runs' && runs.kind === 'loading' ? ' …' : ''}
                      </p>
                    )}
                    <div
                      id={optionId(index)}
                      role="option"
                      aria-selected={index === active}
                      className="lt-palette-row"
                      data-pastel={row.pastel}
                      style={{ '--i': Math.min(index, 12) } as React.CSSProperties}
                      onPointerMove={() => setActive(index)}
                      onClick={(event) => go(row, event.metaKey || event.ctrlKey)}
                    >
                      <span className="lt-palette-glyph">
                        <Icon name={row.icon} size={16} />
                      </span>
                      <span className="lt-palette-text">
                        <span className="lt-palette-label">{row.label}</span>
                        <span className="lt-palette-detail">{row.detail}</span>
                      </span>
                      {row.run?.status === 'running' && <span className="lt-palette-live" aria-hidden="true" />}
                      <Icon name="enter" size={14} className="lt-palette-go" />
                    </div>
                  </div>
                );
              })}
            </div>

            <Preview row={current} />
          </div>

          <p className="lt-palette-foot" aria-hidden="true">
            <span>
              <kbd className="lt-kbd">↑</kbd>
              <kbd className="lt-kbd">↓</kbd> move
            </span>
            <span>
              <kbd className="lt-kbd">↵</kbd> open
            </span>
            <span>
              <kbd className="lt-kbd">Tab</kbd> switch tab
            </span>
            <span>
              <kbd className="lt-kbd">Esc</kbd> close
            </span>
          </p>
        </div>
      )}
    </dialog>
  );
}

/** The highlighted row, larger: a tool's clip, a model's prices, a run's take. */
function Preview({ row }: { readonly row: Row | null }) {
  if (!row) return <aside className="lt-palette-preview" aria-hidden="true" />;
  const media = row.media;
  return (
    <aside className="lt-palette-preview" data-pastel={row.pastel} aria-hidden="true" key={row.id}>
      <div className="lt-palette-art">
        {media?.preview ? (
          <video src={media.preview} poster={media.poster || undefined} muted loop playsInline autoPlay={!reducedMotion()} />
        ) : media?.poster ? (
          <img src={media.poster} alt="" />
        ) : (
          <span className="lt-palette-art-glyph">
            <Icon name={row.icon} size={40} />
          </span>
        )}
      </div>
      <div className="lt-palette-about">
        <p className="lt-palette-about-title">{row.label}</p>
        {row.model ? (
          <>
            <p className="lt-palette-about-line">{row.model.bestFor ?? row.detail}</p>
            <dl className="lt-palette-facts">
              <div>
                <dt>Lab</dt>
                <dd>{row.model.lab}</dd>
              </div>
              <div>
                <dt>Price</dt>
                <dd>{fromLabel(row.model)}</dd>
              </div>
              {row.model.resolutions.length > 0 && (
                <div>
                  <dt>Up to</dt>
                  <dd>{row.model.resolutions[row.model.resolutions.length - 1]}</dd>
                </div>
              )}
            </dl>
          </>
        ) : (
          <p className="lt-palette-about-line">{row.detail}</p>
        )}
      </div>
    </aside>
  );
}
