/**
 * Create: tabs for each way in. Prompt, Website (brand analyze, then a prompt), Remix (a viral
 * link), Clip (a long video) and Bulk (a CSV). The first four poll GET /videos/{id}. A finished
 * video's scenes can be edited and re-rendered with POST /videos/{id}/edit.
 */
import { useEffect, useId, useRef, useState } from 'react';
import { API_V1, ApiError, apiErrorMessage, apiRequest, field, newIdempotencyKey } from '../../lib/api';
import { currentWorkspaceId } from '../../lib/workspace';
import { LANGUAGES } from '../../data/languages';
import { BROLL_CHOICES, brollField, brollLabel, hasVoice } from '../../lib/broll';
import Composer from './Composer';
import ViceVoxPrompt from './ViceVoxPrompt';
import CreateBulk from './CreateBulk';

const MAX_PROMPT = 600;
const MAX_SCENES = 12;
const MAX_SCENE = 200;
const LENGTHS = ['15s', '30s', '60s'] as const;
type Length = (typeof LENGTHS)[number];

const FORMATS: readonly { readonly id: string; readonly label: string }[] = [
  { id: 'auto', label: 'Auto' },
  { id: 'slideshow', label: 'Slideshow' },
  { id: 'walloftext', label: 'Wall of text (free)' },
  { id: 'greenscreen', label: 'Green screen' },
  { id: 'listicle', label: 'Listicle' },
  { id: 'ranking', label: 'Ranking' },
  { id: 'splitscreen', label: 'Split screen' },
  { id: 'askmeanything', label: 'Ask me anything' },
  { id: 'statvideo', label: 'Stat video' },
  { id: 'fadein', label: 'Fade in' },
];

const VOICES = ['none', 'alloy', 'ash', 'coral', 'echo', 'fable', 'nova', 'sage', 'shimmer'];

const STAGE_LABELS: Record<string, string> = {
  hook: 'Hooks',
  script: 'Script',
  visuals: 'Visuals',
  voice: 'Voice',
  captions: 'Captions',
  music: 'Music',
  render: 'Render',
  ingest: 'Fetch',
  transcribe: 'Transcribe',
  select: 'Pick moments',
  cut: 'Cut',
};

const TABS = [
  ['prompt', 'Prompt'],
  ['website', 'Website'],
  ['remix', 'Remix'],
  ['clip', 'Clip'],
  ['bulk', 'Bulk'],
] as const;
type Tab = (typeof TABS)[number][0];

/** The API's own sentence for a field it refused; the shared wording for everything else. */
function messageOf(cause: unknown): string {
  return cause instanceof ApiError && cause.type === 'invalid_input' ? cause.message : apiErrorMessage(cause);
}

function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = window.setTimeout(resolve, ms);
    signal.addEventListener('abort', () => {
      window.clearTimeout(timer);
      reject(new DOMException('aborted', 'AbortError'));
    });
  });
}

interface Hook {
  readonly text: string;
  readonly score: number;
  readonly viralScore: number;
  readonly chosen: boolean;
}

interface Output {
  readonly contentId: string;
  readonly hook: string;
  readonly narration?: string;
  readonly lines?: readonly { readonly label: string; readonly text: string }[];
  readonly postCaption: string;
  readonly viralScore: number;
  readonly previewUrl: string | null;
  readonly title?: string;
  readonly startMs?: number;
  readonly endMs?: number;
}

interface Video {
  readonly id: string;
  readonly kind?: 'prompt' | 'remix' | 'clip' | 'edit';
  readonly prompt: string;
  readonly status: 'queued' | 'running' | 'ready' | 'failed';
  readonly stage: string;
  readonly stages: readonly string[];
  readonly progress: number;
  readonly viralScore: number | null;
  readonly chosenFormat: string | null;
  readonly hooks: readonly Hook[];
  readonly outputs: readonly Output[];
  readonly error: string | null;
}

interface Scene {
  readonly key: number;
  readonly text: string;
}

let sceneKey = 0;
const scene = (text: string): Scene => ({ key: (sceneKey += 1), text });

/** Hook first, then each line. */
function scenesOf(output: Output): Scene[] {
  const texts = [output.hook, ...(output.lines ?? []).map((line) => line.text || line.label)];
  return texts.filter((text) => text.trim() !== '').map((text) => scene(text.slice(0, MAX_SCENE)));
}

function readQuery(): { prompt: string; length: Length; tab: Tab } {
  if (typeof window === 'undefined') return { prompt: '', length: '30s', tab: 'prompt' };
  const query = new URLSearchParams(window.location.search);
  const raw = query.get('length');
  const tab = query.get('tab');
  return {
    prompt: (query.get('prompt') ?? '').slice(0, MAX_PROMPT),
    length: LENGTHS.includes(raw as Length) ? (raw as Length) : '30s',
    tab: TABS.some(([id]) => id === tab) ? (tab as Tab) : 'prompt',
  };
}

function clock(ms: number | undefined): string {
  const total = Math.round((ms ?? 0) / 1000);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
}

function Dial({ value }: { readonly value: number }) {
  const r = 42;
  const circumference = 2 * Math.PI * r;
  const filled = (Math.max(0, Math.min(100, value)) / 100) * circumference;
  return (
    <figure className="lt-create-dial">
      <svg viewBox="0 0 100 100" aria-hidden="true">
        <circle className="lt-create-dial-track" cx="50" cy="50" r={r} />
        <circle
          className="lt-create-dial-fill"
          cx="50"
          cy="50"
          r={r}
          strokeDasharray={`${filled} ${circumference}`}
        />
      </svg>
      <figcaption>
        <span className="lt-create-dial-value">{value}</span>
        <span className="lt-dim">Viral score</span>
      </figcaption>
    </figure>
  );
}

/** Media origins the CSP `media-src` allows: this site and the CDN. */
const MEDIA_ORIGINS = ['https://cdn.looptake.com'];

function playable(url: string): boolean {
  try {
    const origin = new URL(url, window.location.href).origin;
    return origin === window.location.origin || MEDIA_ORIGINS.includes(origin);
  } catch {
    return false;
  }
}

export default function Create() {
  const ids = useId();
  const [tab, setTab] = useState<Tab>('prompt');
  const [prompt, setPrompt] = useState('');
  const [length, setLength] = useState<Length>('30s');
  const [format, setFormat] = useState('auto');
  const [language, setLanguage] = useState('en');
  const [voice, setVoice] = useState('none');
  const [broll, setBroll] = useState(0);
  const [link, setLink] = useState('');
  const [topic, setTopic] = useState('');
  const [media, setMedia] = useState('');
  const [clipCount, setClipCount] = useState(3);
  const [site, setSite] = useState('');
  const [brand, setBrand] = useState<{ state: 'idle' | 'reading' | 'ready' | 'slow'; name?: string }>({ state: 'idle' });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [editError, setEditError] = useState<string | null>(null);
  const [video, setVideo] = useState<Video | null>(null);
  const [scenes, setScenes] = useState<Scene[]>([]);
  const [edited, setEdited] = useState<{ id: string; scenes: Scene[] } | null>(null);
  const [posting, setPosting] = useState<string | null>(null);
  const keyRef = useRef<string | null>(null);
  const analyzeRef = useRef<AbortController | null>(null);

  useEffect(() => {
    // The mascot is a custom element; define it in the browser only.
    void import('../../lib/blob');
    const query = readQuery();
    if (query.prompt) setPrompt(query.prompt);
    setLength(query.length);
    setTab(query.tab);
    return () => analyzeRef.current?.abort();
  }, []);

  // Edited scenes are a new request, so they need a new idempotency key.
  useEffect(() => {
    keyRef.current = null;
  }, [scenes]);

  // Poll until the video is finished.
  const running = video !== null && (video.status === 'queued' || video.status === 'running');
  useEffect(() => {
    if (!running || !video) return;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      apiRequest<Video>('GET', `${API_V1}/videos/${video.id}`, { signal: controller.signal }).then(
        (next) => {
          setVideo(next);
          if (next.status === 'ready' && next.outputs[0]) setScenes(scenesOf(next.outputs[0]));
        },
        (cause: unknown) => {
          if (cause instanceof DOMException && cause.name === 'AbortError') return;
          setVideo({ ...video });
        },
      );
    }, 2000);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [running, video]);

  function choose(next: Tab) {
    setTab(next);
    setError(null);
    keyRef.current = null;
  }

  /** POST to a create endpoint with the shared fields, then poll. */
  async function start(path: string, body: Record<string, unknown>, edit = false) {
    if (busy) return;
    setBusy(true);
    setError(null);
    setEditError(null);
    keyRef.current ??= newIdempotencyKey();
    try {
      const workspaceId = edit ? null : currentWorkspaceId();
      const created = await apiRequest<Video>('POST', `${API_V1}${path}`, {
        idempotencyKey: keyRef.current ?? undefined,
        body: { ...body, ...(workspaceId ? { workspaceId } : {}) },
      });
      keyRef.current = null;
      setVideo(created);
    } catch (cause) {
      (edit ? setEditError : setError)(messageOf(cause));
    } finally {
      setBusy(false);
    }
  }

  const shared = () => ({
    length,
    ...(format === 'auto' ? {} : { format }),
    language,
    ...(voice === 'none' ? {} : { voice }),
    ...brollField(broll, hasVoice(voice)),
  });

  function submit(text: string) {
    const trimmed = text.trim();
    if (!trimmed) return;
    void start('/videos', { prompt: trimmed, ...shared() });
  }

  async function analyze() {
    const url = site.trim();
    if (!url || brand.state === 'reading') return;
    analyzeRef.current?.abort();
    const controller = new AbortController();
    analyzeRef.current = controller;
    setError(null);
    setBrand({ state: 'reading' });
    try {
      let workspaceId = currentWorkspaceId();
      let before: string | null = null;
      if (workspaceId === null) {
        try {
          const answer = await apiRequest<unknown>('POST', `${API_V1}/brand/analyze`, {
            body: { url },
            signal: controller.signal,
          });
          workspaceId = (field(answer, 'workspaceId') as string | undefined) ?? null;
        } catch (cause) {
          if (!(cause instanceof ApiError) || cause.type !== 'not_found') throw cause;
          const created = await apiRequest<unknown>('POST', `${API_V1}/workspaces`, {
            body: { name: new URL(url).hostname.replace(/^www\./, ''), websiteUrl: url },
            signal: controller.signal,
          });
          workspaceId = (field(created, 'id') as string | undefined) ?? null;
        }
      } else {
        const current = await apiRequest<unknown>('GET', `${API_V1}/workspaces/${workspaceId}`, {
          signal: controller.signal,
        });
        before = (field(field(current, 'brandContext'), 'refreshedAt') as string | undefined) ?? null;
        await apiRequest<unknown>('POST', `${API_V1}/brand/analyze`, {
          body: { url, workspaceId },
          signal: controller.signal,
        });
      }
      if (!workspaceId) throw new ApiError('internal_error', 'No workspace came back.');
      for (let attempt = 0; attempt < 40; attempt += 1) {
        await sleep(3000, controller.signal);
        const workspace = await apiRequest<unknown>('GET', `${API_V1}/workspaces/${workspaceId}`, {
          signal: controller.signal,
        });
        const context = field(workspace, 'brandContext');
        const refreshed = (field(context, 'refreshedAt') as string | undefined) ?? null;
        if (refreshed !== null && refreshed !== before) {
          const identity = (field(context, 'identity') as string | undefined) ?? new URL(url).hostname;
          const angles = field(context, 'contentAngles');
          const first = Array.isArray(angles) ? (field(angles[0], 'title') as string | undefined) : undefined;
          setBrand({ state: 'ready', name: identity });
          if (first && !prompt) setPrompt(first.slice(0, MAX_PROMPT));
          return;
        }
      }
      setBrand({ state: 'slow' });
    } catch (cause) {
      if (cause instanceof DOMException && cause.name === 'AbortError') return;
      setBrand({ state: 'idle' });
      setError(messageOf(cause));
    }
  }

  const mood =
    video === null ? 'idle' : video.status === 'ready' ? 'happy' : video.status === 'failed' ? 'sad' : 'work';
  const stageIndex = video ? video.stages.indexOf(video.stage) : -1;
  const output = video?.outputs[0];
  const isClip = video?.kind === 'clip';

  function rerender(id: string, list: Scene[]) {
    setEdited({ id, scenes: list });
    void start(`/videos/${id}/edit`, { scenes: list.map((item) => ({ text: item.text.trim() })) }, true);
  }

  function setSceneText(index: number, text: string) {
    setScenes((list) => list.map((item, i) => (i === index ? { ...item, text } : item)));
  }

  function moveScene(index: number, by: -1 | 1) {
    setScenes((list) => {
      const to = index + by;
      if (to < 0 || to >= list.length) return list;
      const next = [...list];
      [next[index], next[to]] = [next[to], next[index]];
      return next;
    });
  }

  function retry() {
    if (!video) return;
    if (video.kind === 'edit' && edited) return rerender(edited.id, edited.scenes);
    if (video.kind === 'remix') void start('/remix', { url: link.trim(), ...(topic.trim() ? { topic: topic.trim() } : {}), ...shared() });
    else if (video.kind === 'clip') void start('/clips', { mediaUrl: media.trim(), count: clipCount, length, language });
    else submit(prompt);
  }

  const options = (
    <>
      <fieldset className="lt-create-row">
        <legend className="lt-label">{tab === 'clip' ? 'Longest clip' : 'Length'}</legend>
        <div className="lt-create-chips">
          {LENGTHS.map((value) => (
            <label key={value} className="lt-create-chip" data-on={length === value}>
              <input
                type="radio"
                name={`${ids}-length`}
                value={value}
                checked={length === value}
                onChange={() => setLength(value)}
              />
              {value.replace('s', ' s')}
            </label>
          ))}
        </div>
      </fieldset>

      <div className="lt-create-selects">
        {tab !== 'clip' && (
          <label className="lt-field">
            <span className="lt-label">Format</span>
            <select className="lt-select" value={format} onChange={(e) => setFormat(e.target.value)}>
              {FORMATS.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </label>
        )}
        <label className="lt-field">
          <span className="lt-label">Language</span>
          <select className="lt-select" value={language} onChange={(e) => setLanguage(e.target.value)}>
            {LANGUAGES.map((item) => (
              <option key={item.tag} value={item.tag}>
                {item.name}
              </option>
            ))}
          </select>
        </label>
        {tab !== 'clip' ? (
          <label className="lt-field">
            <span className="lt-label">Voice</span>
            <select className="lt-select" value={voice} onChange={(e) => setVoice(e.target.value)}>
              {VOICES.map((item) => (
                <option key={item} value={item}>
                  {item === 'none' ? 'No voice' : item[0].toUpperCase() + item.slice(1)}
                </option>
              ))}
            </select>
          </label>
        ) : (
          <label className="lt-field">
            <span className="lt-label">Clips</span>
            <select className="lt-select" value={clipCount} onChange={(e) => setClipCount(Number(e.target.value))}>
              {Array.from({ length: 10 }, (_, i) => i + 1).map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
          </label>
        )}
        {tab !== 'clip' && (
          <label className="lt-field">
            <span className="lt-label">B-roll</span>
            <select
              className="lt-select"
              value={hasVoice(voice) ? broll : 0}
              disabled={!hasVoice(voice)}
              onChange={(e) => setBroll(Number(e.target.value))}
            >
              {BROLL_CHOICES.map((count) => (
                <option key={count} value={count}>
                  {brollLabel(count)}
                </option>
              ))}
            </select>
            {!hasVoice(voice) && <span className="lt-field-hint lt-dim">Needs a voice.</span>}
          </label>
        )}
      </div>
    </>
  );

  const failure = error && (
    <p className="lt-error" role="alert">
      {error}
    </p>
  );

  return (
    <div className="lt-screen lt-create">
      <header className="lt-screen-head">
        <div>
          <h1>Create a video</h1>
          <p>Start from a sentence, your website, a viral video, a long video or a CSV.</p>
        </div>
      </header>

      <div className="lt-create-tabs" role="tablist" aria-label="Ways to create">
        {TABS.map(([id, label]) => (
          <button
            key={id}
            type="button"
            role="tab"
            id={`${ids}-tab-${id}`}
            aria-selected={tab === id}
            aria-controls={`${ids}-panel`}
            className={`lt-btn lt-btn-sm ${tab === id ? 'lt-btn-primary' : 'lt-btn-quiet'}`}
            onClick={() => choose(id)}
          >
            {label}
          </button>
        ))}
      </div>

      <div id={`${ids}-panel`} role="tabpanel" aria-labelledby={`${ids}-tab-${tab}`} className="lt-create">
        {tab === 'bulk' && <CreateBulk />}

        {tab === 'prompt' && (
          <form
            className="lt-panel lt-create-form"
            onSubmit={(event) => {
              event.preventDefault();
              submit(prompt);
            }}
          >
            <label className="lt-label" htmlFor={`${ids}-prompt`}>
              Your video
            </label>
            <textarea
              id={`${ids}-prompt`}
              className="lt-input lt-create-prompt"
              rows={3}
              maxLength={MAX_PROMPT}
              placeholder="Three mistakes new runners make, and the fix for each"
              value={prompt}
              onChange={(event) => setPrompt(event.target.value)}
              required
            />
            <p className="lt-field-hint lt-dim">
              {prompt.length}/{MAX_PROMPT}
            </p>
            {options}
            <p className="lt-dim lt-create-cost">Text-only videos use only the writing, a little of the plan. AI images, music, voice and B-roll use more.</p>
            {failure}
            <button className="lt-btn lt-btn-primary" type="submit" aria-busy={busy}>
              {busy ? 'Starting' : 'Create video'}
            </button>
          </form>
        )}

        {tab === 'website' && (
          <form
            className="lt-panel lt-create-form"
            onSubmit={(event) => {
              event.preventDefault();
              if (brand.state === 'ready') submit(prompt);
              else void analyze();
            }}
          >
            <label className="lt-label" htmlFor={`${ids}-site`}>
              Your website
            </label>
            <input
              id={`${ids}-site`}
              className="lt-input"
              type="url"
              inputMode="url"
              placeholder="https://yourbrand.com"
              value={site}
              onChange={(event) => {
                setSite(event.target.value);
                if (brand.state !== 'reading') setBrand({ state: 'idle' });
              }}
              required
            />
            {brand.state === 'reading' && (
              <div className="lt-create-inline">
                <lt-blob mood="think" size={48} aria-hidden={true} />
                <p className="lt-dim" role="status">Reading your site. This takes about a minute.</p>
              </div>
            )}
            {brand.state === 'slow' && (
              <p className="lt-dim" role="status">Still reading. Come back in a few minutes.</p>
            )}
            {brand.state === 'ready' && (
              <>
                <div className="lt-create-inline">
                  <lt-blob mood="happy" size={48} aria-hidden={true} />
                  <p role="status">Brand ready: {brand.name}</p>
                </div>
                <label className="lt-label" htmlFor={`${ids}-brand-prompt`}>
                  What is this video about?
                </label>
                <textarea
                  id={`${ids}-brand-prompt`}
                  className="lt-input"
                  rows={2}
                  maxLength={MAX_PROMPT}
                  value={prompt}
                  onChange={(event) => setPrompt(event.target.value)}
                  required
                />
                {options}
              </>
            )}
            {failure}
            <button className="lt-btn lt-btn-primary" type="submit" aria-busy={busy || brand.state === 'reading'}>
              {brand.state === 'ready' ? (busy ? 'Starting' : 'Create video') : brand.state === 'reading' ? 'Reading' : 'Read my site'}
            </button>
          </form>
        )}

        {tab === 'remix' && (
          <form
            className="lt-panel lt-create-form"
            onSubmit={(event) => {
              event.preventDefault();
              void start('/remix', { url: link.trim(), ...(topic.trim() ? { topic: topic.trim() } : {}), ...shared() });
            }}
          >
            <label className="lt-label" htmlFor={`${ids}-link`}>
              Viral video link
            </label>
            <input
              id={`${ids}-link`}
              className="lt-input"
              type="url"
              inputMode="url"
              placeholder="https://www.tiktok.com/@creator/video/..."
              value={link}
              onChange={(event) => setLink(event.target.value)}
              required
            />
            <label className="lt-label" htmlFor={`${ids}-topic`}>
              Your topic
            </label>
            <input
              id={`${ids}-topic`}
              className="lt-input"
              maxLength={MAX_PROMPT}
              placeholder="Leave empty to use your brand"
              value={topic}
              onChange={(event) => setTopic(event.target.value)}
            />
            {options}
            <p className="lt-dim lt-create-cost">We copy the structure only. The original video is never used.</p>
            {failure}
            <button className="lt-btn lt-btn-primary" type="submit" aria-busy={busy}>
              {busy ? 'Starting' : 'Remix it'}
            </button>
          </form>
        )}

        {tab === 'clip' && (
          <form
            className="lt-panel lt-create-form"
            onSubmit={(event) => {
              event.preventDefault();
              void start('/clips', { mediaUrl: media.trim(), count: clipCount, length, language });
            }}
          >
            <label className="lt-label" htmlFor={`${ids}-media`}>
              Long video URL
            </label>
            <input
              id={`${ids}-media`}
              className="lt-input"
              type="url"
              inputMode="url"
              placeholder="https://cdn.example.com/podcast.mp4"
              value={media}
              onChange={(event) => setMedia(event.target.value)}
              required
            />
            <p className="lt-dim lt-create-cost">A public link to the video file, up to 200 MB.</p>
            {options}
            <p className="lt-dim lt-create-cost">Each minute of video uses a little of the plan. What a job does not use is released.</p>
            {failure}
            <button className="lt-btn lt-btn-primary" type="submit" aria-busy={busy}>
              {busy ? 'Starting' : 'Find the best clips'}
            </button>
          </form>
        )}
      </div>

      {tab !== 'bulk' && (
        <>
          <p className="lt-sr-only" role="status" aria-live="polite">
            {video ? `${STAGE_LABELS[video.stage] ?? video.stage}, ${video.progress}%` : ''}
          </p>

          {video === null && (
            <section className="lt-panel lt-create-empty">
              <lt-blob mood="idle" size={96} aria-hidden={true} />
              <p className="lt-dim">Your video shows here.</p>
            </section>
          )}

          {video !== null && video.status !== 'ready' && (
            <section className="lt-panel lt-create-progress">
              <lt-blob mood={mood} size={96} aria-hidden={true} />
              {video.status === 'failed' ? (
                <div>
                  <h2>That did not work.</h2>
                  <p className="lt-dim">{video.error ?? 'Try again.'} A failed job uses nothing.</p>
                  <button className="lt-btn lt-btn-primary" type="button" onClick={retry}>
                    Try again
                  </button>
                </div>
              ) : (
                <div>
                  <h2>{isClip ? 'Finding your clips' : 'Making your video'}</h2>
                  <ol className="lt-create-stages">
                    {video.stages.map((stage, index) => (
                      <li
                        key={stage}
                        data-state={index < stageIndex ? 'done' : index === stageIndex ? 'now' : 'next'}
                      >
                        {STAGE_LABELS[stage] ?? stage}
                      </li>
                    ))}
                  </ol>
                  <div className="lt-meter-track lt-create-meter" aria-hidden="true">
                    <span className="lt-meter-fill" style={{ width: `${video.progress}%` }} />
                  </div>
                </div>
              )}
            </section>
          )}

          {video !== null && video.status === 'ready' && isClip && (
            <section className="lt-create-clips">
              {video.outputs.map((clip) => (
                <article key={clip.contentId} className="lt-panel lt-create-player">
                  {clip.previewUrl && playable(clip.previewUrl) ? (
                    <video src={clip.previewUrl} controls playsInline className="lt-create-video" />
                  ) : clip.previewUrl ? (
                    <a className="lt-btn lt-btn-primary" href={clip.previewUrl} target="_blank" rel="noopener">
                      Open clip
                    </a>
                  ) : null}
                  <h2>{clip.title ?? clip.hook}</h2>
                  <p className="lt-dim lt-mono">
                    {clock(clip.startMs)} to {clock(clip.endMs)}, score {clip.viralScore}
                  </p>
                  <button className="lt-btn lt-btn-primary" type="button" onClick={() => setPosting(clip.contentId)}>
                    Schedule or post
                  </button>
                </article>
              ))}
            </section>
          )}

          {video !== null && video.status === 'ready' && !isClip && output && (
            <section className="lt-create-result">
              <div className="lt-panel lt-create-player">
                <lt-blob mood="happy" size={64} aria-hidden={true} />
                {output.previewUrl && playable(output.previewUrl) ? (
                  <video src={output.previewUrl} controls playsInline className="lt-create-video" />
                ) : output.previewUrl ? (
                  <a className="lt-btn lt-btn-primary" href={output.previewUrl} target="_blank" rel="noopener">
                    Open video
                  </a>
                ) : (
                  <p className="lt-dim">The video is ready.</p>
                )}
                <Dial value={video.viralScore ?? output.viralScore} />
                {video.chosenFormat && <p className="lt-dim">Format: {video.chosenFormat}</p>}
              </div>

              <div className="lt-panel lt-create-details">
                <h2>Hooks</h2>
                <ol className="lt-create-hooks">
                  {video.hooks.map((hook) => (
                    <li key={hook.text} data-chosen={hook.chosen}>
                      <span>{hook.text}</span>
                      <span className="lt-mono lt-dim">{hook.viralScore}</span>
                    </li>
                  ))}
                </ol>

                <h2 id={`${ids}-scenes`}>Scenes</h2>
                <ol className="lt-create-scenes" aria-labelledby={`${ids}-scenes`}>
                  {scenes.map((item, index) => (
                    <li key={item.key}>
                      <span className="lt-label">{index === 0 ? 'Hook' : `Scene ${index + 1}`}</span>
                      <textarea
                        className="lt-input"
                        rows={2}
                        maxLength={MAX_SCENE}
                        aria-label={index === 0 ? 'Hook' : `Scene ${index + 1}`}
                        value={item.text}
                        onChange={(event) => setSceneText(index, event.target.value)}
                      />
                      <div className="lt-create-scene-tools">
                        <button
                          className="lt-btn lt-btn-sm lt-btn-ghost"
                          type="button"
                          aria-label={`Move scene ${index + 1} up`}
                          disabled={index === 0}
                          onClick={() => moveScene(index, -1)}
                        >
                          ↑
                        </button>
                        <button
                          className="lt-btn lt-btn-sm lt-btn-ghost"
                          type="button"
                          aria-label={`Move scene ${index + 1} down`}
                          disabled={index === scenes.length - 1}
                          onClick={() => moveScene(index, 1)}
                        >
                          ↓
                        </button>
                        <button
                          className="lt-btn lt-btn-sm lt-btn-ghost"
                          type="button"
                          aria-label={`Delete scene ${index + 1}`}
                          disabled={scenes.length === 1}
                          onClick={() => setScenes((list) => list.filter((_, i) => i !== index))}
                        >
                          ✕
                        </button>
                      </div>
                    </li>
                  ))}
                </ol>
                <button
                  className="lt-btn lt-btn-sm lt-btn-quiet lt-create-add"
                  type="button"
                  disabled={scenes.length >= MAX_SCENES}
                  onClick={() => setScenes((list) => [...list, scene('')])}
                >
                  Add scene
                </button>
                {editError && (
                  <p className="lt-error" role="alert">
                    {editError}
                  </p>
                )}

                <div className="lt-create-actions">
                  <button className="lt-btn lt-btn-primary" type="button" onClick={() => setPosting(output.contentId)}>
                    Schedule or post
                  </button>
                  <button
                    className="lt-btn lt-btn-quiet"
                    type="button"
                    aria-busy={busy}
                    disabled={scenes.length === 0 || scenes.some((item) => item.text.trim() === '')}
                    onClick={() => rerender(video.id, scenes)}
                  >
                    Re-render these scenes
                  </button>
                  <button
                    className="lt-btn lt-btn-ghost"
                    type="button"
                    onClick={() => submit(prompt.trim() ? prompt : video.prompt)}
                  >
                    Regenerate
                  </button>
                </div>
              </div>
            </section>
          )}

          {video !== null && video.status === 'ready' && <ViceVoxPrompt surface="post-render" />}
        </>
      )}

      <Composer
        open={posting !== null}
        onClose={() => setPosting(null)}
        onCreated={() => setPosting(null)}
        initialContentId={posting}
      />
    </div>
  );
}
