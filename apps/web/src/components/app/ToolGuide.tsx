/**
 * The tool guide above the Lab: "How it works" for the tool `?mode=` names, with three animated
 * steps and showcase media, and a History tab of past runs with filters.
 *
 * The Lab opens in the mode `?mode=` names; the guide follows the Lab's own switch afterwards, so
 * the guide, the sidebar and the address name the tool on screen. History is `LabHistory.tsx`.
 */
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { toolForMode, type Tool } from '../../data/appTools';
import { GUIDES, type GuideArt } from '../../data/toolGuides';
import type { LabSource } from '../../lib/labSource';
import { SOURCE_EVENT } from '../../lib/labSource';
import Icon from './Icon';
import LabHistory, { useLabHistory } from './LabHistory';
import { reducedMotion } from './media';
import { comingSoon } from './soon';

type Tab = 'how' | 'history';

const HIDDEN_KEY = 'lt-howto-hidden';

const words = (input: Element) => input.closest('label')?.textContent?.trim().toLowerCase() ?? '';

/**
 * The run kind the Lab shows, read from its switch and the task under it. Null before the Lab
 * renders. Matches the Lab's words, so a reordered switch still reads right.
 */
function labKind(): string | null {
  const mode = [...document.querySelectorAll<HTMLInputElement>('input[name="lt-lab-mode"]')].find((input) => input.checked);
  if (!mode) return null;
  const top = words(mode);
  if (top === 'image' || top === 'video') return top;
  if (top === 'product avatar') return 'product';
  const task = [...document.querySelectorAll<HTMLInputElement>('.lt-lab-task > input')].find((input) => input.checked);
  const text = task ? words(task) : '';
  if (/^speech/.test(text)) return 'speech';
  if (/^voice change/.test(text)) return 'voice';
  if (/^music/.test(text)) return 'music';
  if (/^upscale/.test(text)) return 'upscale';
  if (/^language swap/.test(text)) return 'dub';
  if (/^talking photo/.test(text)) return 'avatar';
  if (/^lipsync/.test(text)) return 'lipsync';
  if (/^lip re-sync/.test(text)) return 'resync';
  if (/^restyle/.test(text)) return 'edit';
  const tools: readonly (readonly [RegExp, string])[] = [
    [/^trim/, 'trim'],
    [/^reframe/, 'reframe'],
    [/^sound/, 'sound'],
    [/^speed/, 'speed'],
    [/^colour look/, 'grade'],
    [/^join clips/, 'join'],
    [/^remove background/, 'cutout'],
    [/^relight/, 'relight'],
    [/^expand/, 'expand'],
  ];
  return tools.find(([pattern]) => pattern.test(text))?.[1] ?? null;
}

function readHidden(): boolean {
  try {
    return localStorage.getItem(HIDDEN_KEY) === 'true';
  } catch {
    return false;
  }
}

export default function ToolGuide() {
  const ids = useId();
  // The page is prerendered without a query string, so the link is read after hydration.
  const [mode, setMode] = useState<string | null>(null);
  const [runFocus, setRunFocus] = useState<string | null>(null);
  const tool: Tool = toolForMode(mode);
  const guide = GUIDES[tool.id];
  const [tab, setTab] = useState<Tab>('how');
  const [hidden, setHidden] = useState(false);
  const history = useLabHistory(tool.id);

  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    const run = params.get('run');
    setMode(params.get('mode'));
    setRunFocus(run);
    if (run) setTab('history');
    // A tool the Lab cannot run yet always shows how it works: it is all the screen has.
    setHidden(readHidden() && run === null && comingSoon(params.get('mode')) === null);
  }, []);

  /** The Lab shows `kind` now: name its tool here, in the sidebar and the address. */
  const follow = useCallback((kind: string) => {
    const next = toolForMode(kind).mode ?? kind;
    setMode(next);
    document.dispatchEvent(new CustomEvent('lt:lab-mode', { detail: next }));
    const url = new URL(window.location.href);
    url.searchParams.set('mode', kind);
    window.history.replaceState(window.history.state, '', url);
  }, []);

  // Follow the Lab's switch: a press there names a new tool here.
  useEffect(() => {
    const onChange = (event: Event) => {
      const input = event.target;
      if (!(input instanceof HTMLInputElement) || input.type !== 'radio' || !input.closest('.lt-lab')) return;
      // After React has drawn the task list for the new mode.
      requestAnimationFrame(() => {
        const kind = labKind();
        if (kind !== null) follow(kind);
      });
    };
    document.addEventListener('change', onChange);
    return () => document.removeEventListener('change', onChange);
  }, [follow]);

  /** A history card's "Use in": the Lab below opens the tool with the take in it. */
  const useSource = useCallback(
    (source: LabSource) => {
      document.dispatchEvent(new CustomEvent<LabSource>(SOURCE_EVENT, { detail: source }));
      follow(source.mode);
    },
    [follow],
  );

  // History first when this tool has runs, until a tab is chosen by hand.
  const choseTab = useRef(false);
  const listed = history.list.state === 'ready' ? (history.list.total ?? history.list.runs.length) : null;
  useEffect(() => {
    if (choseTab.current || listed === null) return;
    setTab(listed > 0 || runFocus ? 'history' : 'how');
  }, [listed, runFocus]);

  function pick(next: Tab) {
    choseTab.current = true;
    setTab(next);
  }

  function toggle() {
    const next = !hidden;
    setHidden(next);
    try {
      localStorage.setItem(HIDDEN_KEY, String(next));
    } catch {
      // Private mode: the choice lasts for this page.
    }
  }

  const count = listed;

  return (
    <section className="lt-howto" data-pastel={tool.pastel} data-hidden={hidden} aria-labelledby={`${ids}-title`}>
      <div className="lt-howto-mesh" aria-hidden="true" />
      <header className="lt-howto-head">
        <span className="lt-howto-glyph" aria-hidden="true">
          <Icon name={tool.icon} size={18} />
        </span>
        <div className="lt-howto-titles">
          {/* Not a heading: the guide sits above the Lab's h1, which opens the page's outline. */}
          <p className="lt-howto-title" id={`${ids}-title`}>
            {tab === 'how' ? guide.title : `${tool.label} history`}
          </p>
          {!hidden && <p>{tab === 'how' ? guide.line : 'Every run in this workspace, newest first.'}</p>}
        </div>
        {!hidden && (
          <div className="lt-seg" role="tablist" aria-label="Show">
            <span className="lt-seg-pill" data-at={tab === 'how' ? 0 : 1} aria-hidden="true" />
            <button type="button" role="tab" aria-selected={tab === 'how'} onClick={() => pick('how')}>
              <Icon name="book" size={14} />
              How it works
            </button>
            <button type="button" role="tab" aria-selected={tab === 'history'} onClick={() => pick('history')}>
              <Icon name="clock" size={14} />
              History
              {count !== null && count > 0 && <span className="lt-seg-count lt-num">{count}</span>}
            </button>
          </div>
        )}
        <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm lt-howto-hide" aria-expanded={!hidden} onClick={toggle}>
          {hidden ? 'Show' : 'Hide'}
        </button>
      </header>

      {!hidden && tab === 'how' && (
        <ol className="lt-howto-steps" key={tool.id}>
          {guide.steps.map((stepItem, index) => (
            <li key={stepItem.title} className="lt-howto-step" style={{ '--i': index } as React.CSSProperties}>
              <div className="lt-howto-art">
                <Art art={stepItem.art} />
                <span className="lt-howto-num" aria-hidden="true">
                  {index + 1}
                </span>
              </div>
              <p className="lt-howto-step-title">{stepItem.title}</p>
              <p>{stepItem.line}</p>
            </li>
          ))}
        </ol>
      )}

      {!hidden && tab === 'history' && <LabHistory history={history} focus={runFocus} onUse={useSource} />}
    </section>
  );
}

/** A clip that plays muted while on screen, or its poster when motion is reduced. */
function Clip({ poster, preview, className }: { readonly poster: string; readonly preview: string; readonly className?: string }) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const video = ref.current;
    if (!video || reducedMotion()) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry?.isIntersecting) void video.play().catch(() => {});
        else video.pause();
      },
      { threshold: 0.4 },
    );
    observer.observe(video);
    return () => observer.disconnect();
  }, []);
  return <video ref={ref} className={className} src={preview} poster={poster} muted loop playsInline preload="none" aria-hidden="true" />;
}

function Bars({ count = 28, kind = 'wave' }: { readonly count?: number; readonly kind?: 'wave' | 'eq' }) {
  return (
    <span className="lt-bars" data-kind={kind} aria-hidden="true">
      {Array.from({ length: count }, (_, index) => (
        <span key={index} style={{ '--b': index, '--h': 0.3 + 0.7 * Math.abs(Math.sin(index * 1.7)) } as React.CSSProperties} />
      ))}
    </span>
  );
}

function Art({ art }: { readonly art: GuideArt }) {
  switch (art.kind) {
    case 'clip':
      return (
        <>
          <Clip className="lt-howto-media" poster={art.poster} preview={art.preview} />
          {art.caption && <span className="lt-howto-caption">{art.caption}</span>}
        </>
      );
    case 'still':
      return (
        <>
          <img className="lt-howto-media" src={art.src} alt="" loading="lazy" />
          {art.badge && <span className="lt-howto-badge">{art.badge}</span>}
        </>
      );
    case 'typing':
      return (
        <>
          {art.poster ? <img className="lt-howto-media lt-howto-dim" src={art.poster} alt="" loading="lazy" /> : <span className="lt-howto-paper" />}
          <span className="lt-howto-prompt">
            <span className="lt-howto-typed" style={{ '--n': art.text.length } as React.CSSProperties}>
              {art.text}
            </span>
          </span>
        </>
      );
    case 'wave':
      return (
        <>
          {art.poster ? <img className="lt-howto-media lt-howto-blur" src={art.poster} alt="" loading="lazy" /> : <span className="lt-howto-paper" />}
          <span className="lt-howto-player">
            <span className="lt-howto-play">
              <Icon name="play" size={12} />
            </span>
            <Bars />
            <span className="lt-howto-time lt-num">{art.label}</span>
          </span>
        </>
      );
    case 'chips':
      return (
        <>
          {art.poster ? <img className="lt-howto-media lt-howto-dim" src={art.poster} alt="" loading="lazy" /> : <span className="lt-howto-paper" />}
          <span className="lt-howto-chips">
            {art.items.map((item, index) => (
              <span key={item} className="lt-howto-chip" data-on={index === 0} style={{ '--c': index } as React.CSSProperties}>
                {index === 0 && <Icon name="check" size={12} />}
                {item}
              </span>
            ))}
          </span>
        </>
      );
    case 'grid':
      return (
        <span className="lt-howto-grid">
          {art.items.map((item, index) => (
            <span key={item.label} className="lt-howto-cell" style={{ '--c': index } as React.CSSProperties}>
              {item.video ? (
                <Clip className="lt-howto-media" poster={item.src} preview={item.video} />
              ) : (
                <img className="lt-howto-media" src={item.src} alt="" loading="lazy" />
              )}
              <span className="lt-howto-tag">{item.label}</span>
            </span>
          ))}
        </span>
      );
    case 'wipe':
      return (
        <span className="lt-howto-wipe">
          <img className="lt-howto-media" src={art.before} alt="" loading="lazy" />
          <img className="lt-howto-media lt-howto-after" src={art.after} alt="" loading="lazy" />
          <span className="lt-howto-split" />
          <span className="lt-howto-tag lt-howto-tag-l">{art.labels[0]}</span>
          <span className="lt-howto-tag lt-howto-tag-r">{art.labels[1]}</span>
        </span>
      );
    case 'player':
      return (
        <>
          <span className="lt-howto-paper" />
          <span className="lt-howto-player lt-howto-player-lg">
            <span className="lt-howto-play">
              <Icon name="play" size={14} />
            </span>
            <span className="lt-howto-track">
              <span className="lt-howto-file">{art.label}</span>
              <Bars count={36} kind={art.bars} />
            </span>
            <Icon name="download" size={16} />
          </span>
        </>
      );
  }
}
