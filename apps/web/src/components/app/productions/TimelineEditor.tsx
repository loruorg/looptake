/**
 * The edit: the tracks of the timeline, a preview that plays them from the take files with no
 * render, and the controls that change them.
 *
 * The preview drives one video element through the clips (each from its in point, for its length)
 * and one audio element per line and for the music, which drops by its duck level while a line
 * plays. Space plays and pauses; with a clip selected, Alt and an arrow moves it. Save sends the
 * whole timeline; Render draws it.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { apiErrorMessage } from '../../../lib/api';
import { clipAt, clipMs, clipStarts, runStage, saveTimeline, timelineMs } from '../../../lib/productions';
import type { Production, Timeline, TransitionKind } from '../../../lib/productions';

interface Props {
  readonly production: Production;
  readonly onChange: (production: Production) => void;
}

const gain = (db: number) => Math.min(1, Math.max(0, 10 ** (db / 20)));
const seconds = (ms: number) => `${(ms / 1000).toFixed(1)} s`;

function usePreview(timeline: Timeline) {
  const video = useRef<HTMLVideoElement | null>(null);
  const [still, setStill] = useState<string | null>(null);
  const [playing, setPlaying] = useState(false);
  const [at, setAt] = useState(0);
  const voices = useRef<HTMLAudioElement[]>([]);
  const music = useRef<HTMLAudioElement | null>(null);
  const clock = useRef<{ startedAt: number; from: number } | null>(null);
  const shown = useRef<number>(-1);
  const total = timelineMs(timeline);

  useEffect(() => {
    voices.current = timeline.voice.map((clip) => new Audio(clip.src));
    music.current = timeline.music ? Object.assign(new Audio(timeline.music.src), { loop: true }) : null;
    return () => {
      voices.current.forEach((audio) => audio.pause());
      music.current?.pause();
    };
  }, [timeline.voice, timeline.music]);

  const show = useCallback(
    (ms: number, play: boolean) => {
      const found = clipAt(timeline, ms);
      if (!found) return;
      const clip = timeline.clips[found.index];
      if (clip.still) {
        setStill(clip.src);
        video.current?.pause();
      } else {
        setStill(null);
        const element = video.current;
        if (element) {
          if (shown.current !== found.index || !play) {
            if (element.getAttribute('src') !== clip.src) element.src = clip.src;
            element.currentTime = found.sourceMs / 1000;
          }
          if (play && element.paused) void element.play().catch(() => undefined);
          if (!play) element.pause();
        }
      }
      shown.current = found.index;
      let speaking = false;
      timeline.voice.forEach((clip, index) => {
        const audio = voices.current[index];
        if (!audio) return;
        const inside = ms >= clip.atMs && ms < clip.atMs + clip.ms;
        speaking ||= inside;
        audio.volume = gain(clip.gainDb);
        if (inside && play && audio.paused) {
          audio.currentTime = (ms - clip.atMs) / 1000;
          void audio.play().catch(() => undefined);
        } else if ((!inside || !play) && !audio.paused) audio.pause();
      });
      const bed = music.current;
      if (bed && timeline.music) {
        bed.volume = gain(timeline.music.gainDb - (speaking ? timeline.music.duckDb : 0));
        if (play && bed.paused) {
          bed.currentTime = (ms / 1000) % Math.max(1, bed.duration || 1);
          void bed.play().catch(() => undefined);
        } else if (!play) bed.pause();
      }
    },
    [timeline],
  );

  useEffect(() => {
    if (!playing) return undefined;
    let frame = 0;
    const tick = () => {
      const started = clock.current;
      if (!started) return;
      const ms = started.from + (performance.now() - started.startedAt);
      if (ms >= total) {
        setPlaying(false);
        setAt(0);
        show(0, false);
        return;
      }
      setAt(ms);
      show(ms, true);
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [playing, total, show]);

  const toggle = useCallback(() => {
    setPlaying((now) => {
      if (now) {
        show(at, false);
        return false;
      }
      clock.current = { startedAt: performance.now(), from: at };
      return true;
    });
  }, [at, show]);

  const seek = useCallback(
    (ms: number) => {
      const bounded = Math.max(0, Math.min(total, ms));
      setAt(bounded);
      clock.current = { startedAt: performance.now(), from: bounded };
      shown.current = -1;
      show(bounded, playing);
    },
    [total, playing, show],
  );

  return { video, still, playing, at, total, toggle, seek };
}

export default function TimelineEditor({ production, onChange }: Props) {
  const [draft, setDraft] = useState<Timeline | null>(production.timeline);
  const [dirty, setDirty] = useState(false);
  const [selected, setSelected] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!dirty) setDraft(production.timeline);
  }, [production.timeline, dirty]);

  if (!draft) {
    const edit = production.stages.find((state) => state.stage === 'edit');
    return <p className="lt-pr-empty">{edit?.status === 'running' || edit?.status === 'queued' ? 'Cutting the first edit.' : 'No edit yet. It is made when the shots and the sound are done.'}</p>;
  }
  return (
    <Editor
      production={production}
      timeline={draft}
      dirty={dirty}
      selected={selected}
      busy={busy}
      error={error}
      onSelect={setSelected}
      onEdit={(change) => {
        setDraft((timeline) => (timeline ? change(structuredClone(timeline)) : timeline));
        setDirty(true);
      }}
      onDiscard={() => {
        setDraft(production.timeline);
        setDirty(false);
      }}
      onSave={async (render) => {
        setBusy(true);
        setError(null);
        try {
          let saved = production;
          if (dirty) {
            saved = await saveTimeline(production, draft);
            setDirty(false);
          }
          onChange(render ? await runStage(saved.id, 'render') : saved);
        } catch (cause) {
          setError(apiErrorMessage(cause));
        } finally {
          setBusy(false);
        }
      }}
    />
  );
}

interface EditorProps {
  readonly production: Production;
  readonly timeline: Timeline;
  readonly dirty: boolean;
  readonly selected: number | null;
  readonly busy: boolean;
  readonly error: string | null;
  readonly onSelect: (index: number | null) => void;
  readonly onEdit: (change: (timeline: Timeline) => Timeline) => void;
  readonly onDiscard: () => void;
  readonly onSave: (render: boolean) => void;
}

function Editor({ production, timeline, dirty, selected, busy, error, onSelect, onEdit, onDiscard, onSave }: EditorProps) {
  const preview = usePreview(timeline);
  const starts = useMemo(() => clipStarts(timeline), [timeline]);
  const total = preview.total;
  const percent = (ms: number) => `${(ms / Math.max(1, total)) * 100}%`;
  const clip = selected === null ? null : timeline.clips[selected] ?? null;
  const render = production.stages.find((state) => state.stage === 'render');
  const rendering = render?.status === 'running' || render?.status === 'queued';

  function onKey(event: KeyboardEvent) {
    const target = event.target as HTMLElement;
    if (target.closest('input, textarea, select')) return;
    if (event.key === ' ') {
      event.preventDefault();
      preview.toggle();
    }
    if (event.altKey && selected !== null && (event.key === 'ArrowLeft' || event.key === 'ArrowRight')) {
      event.preventDefault();
      const to = selected + (event.key === 'ArrowLeft' ? -1 : 1);
      if (to < 0 || to >= timeline.clips.length) return;
      onEdit((line) => {
        const [moved] = line.clips.splice(selected, 1);
        line.clips.splice(to, 0, moved);
        return line;
      });
      onSelect(to);
    }
  }

  function editClip(change: (clip: Timeline['clips'][number]) => void) {
    if (selected === null) return;
    onEdit((line) => {
      change(line.clips[selected]);
      // Only the last clip ends on a cut.
      line.clips[line.clips.length - 1].transition = { kind: 'cut', ms: 0 };
      return line;
    });
  }

  return (
    <div className="lt-pr-edit" onKeyDown={onKey}>
      <div className="lt-pr-player" style={{ aspectRatio: timeline.aspect.replace(':', ' / ') }}>
        {preview.still ? <img src={preview.still} alt="" /> : null}
        <video ref={preview.video} playsInline muted={false} hidden={Boolean(preview.still)} />
        {timeline.captions.enabled && <Caption timeline={timeline} at={preview.at} />}
      </div>
      <div className="lt-pr-transport">
        <button type="button" className="lt-btn lt-btn-quiet" onClick={preview.toggle} aria-keyshortcuts="Space">
          {preview.playing ? 'Pause' : 'Play'}
        </button>
        <span className="lt-num lt-faint">
          {seconds(preview.at)} / {seconds(total)}
        </span>
      </div>

      <div className="lt-pr-tracks">
        <div
          className="lt-pr-ruler"
          role="slider"
          tabIndex={0}
          aria-label="Playhead"
          aria-valuemin={0}
          aria-valuemax={total}
          aria-valuenow={Math.round(preview.at)}
          onClick={(event) => {
            const box = event.currentTarget.getBoundingClientRect();
            preview.seek(((event.clientX - box.left) / box.width) * total);
          }}
        >
          <span className="lt-pr-head" style={{ left: percent(preview.at) }} />
        </div>
        <div className="lt-pr-track" aria-label="Video">
          {timeline.clips.map((entry, index) => (
            <button
              key={`${entry.shot}-${index}`}
              type="button"
              className="lt-pr-block lt-pr-block-video"
              aria-pressed={selected === index}
              style={{ left: percent(starts[index]), width: percent(clipMs(entry)) }}
              onClick={() => onSelect(selected === index ? null : index)}
            >
              <span className="lt-num">{index + 1}</span>
              {entry.transition.kind !== 'cut' && <span className="lt-pr-join">{entry.transition.kind}</span>}
            </button>
          ))}
        </div>
        <div className="lt-pr-track" aria-label="Voice">
          {timeline.voice.map((entry) => (
            <span key={entry.line} className="lt-pr-block lt-pr-block-voice" style={{ left: percent(entry.atMs), width: percent(entry.ms) }} title={entry.text}>
              {entry.text}
            </span>
          ))}
        </div>
        {timeline.music && (
          <div className="lt-pr-track" aria-label="Music">
            <span className="lt-pr-block lt-pr-block-music" style={{ left: 0, width: '100%' }}>
              Music
            </span>
          </div>
        )}
      </div>

      <div className="lt-pr-inspector">
        {clip ? (
          <fieldset>
            <legend>Shot {(selected ?? 0) + 1}</legend>
            <label>
              In (ms)
              <input className="lt-input" type="number" min={0} step={100} value={clip.inMs} onChange={(event) => editClip((target) => (target.inMs = Math.max(0, Number(event.target.value))))} />
            </label>
            <label>
              Out (ms)
              <input className="lt-input" type="number" min={clip.inMs + 100} step={100} value={clip.outMs} onChange={(event) => editClip((target) => (target.outMs = Number(event.target.value)))} />
            </label>
            <label>
              Hold (ms)
              <input className="lt-input" type="number" min={0} max={10000} step={100} value={clip.holdMs} onChange={(event) => editClip((target) => (target.holdMs = Number(event.target.value)))} />
            </label>
            <label>
              Into the next
              <select
                className="lt-input"
                value={clip.transition.kind}
                disabled={selected === timeline.clips.length - 1}
                onChange={(event) =>
                  editClip((target) => {
                    const kind = event.target.value as TransitionKind;
                    target.transition = { kind, ms: kind === 'cut' ? 0 : Math.max(target.transition.ms, 300) };
                  })
                }
              >
                <option value="cut">Cut</option>
                <option value="fade">Fade</option>
                <option value="whip">Whip</option>
                <option value="match">Match cut</option>
              </select>
            </label>
            {clip.transition.kind !== 'cut' && (
              <label>
                Length (ms)
                <input className="lt-input" type="number" min={100} max={2000} step={50} value={clip.transition.ms} onChange={(event) => editClip((target) => (target.transition.ms = Number(event.target.value)))} />
              </label>
            )}
          </fieldset>
        ) : (
          <p className="lt-faint">Select a shot on the video track to trim it or change its transition. Alt and an arrow moves it.</p>
        )}
        <fieldset>
          <legend>Captions and music</legend>
          <label className="lt-pr-check">
            <input type="checkbox" checked={timeline.captions.enabled} onChange={(event) => onEdit((line) => ({ ...line, captions: { ...line.captions, enabled: event.target.checked } }))} />
            Captions
          </label>
          <label>
            Caption style
            <select className="lt-input" value={timeline.captions.style} onChange={(event) => onEdit((line) => ({ ...line, captions: { ...line.captions, style: event.target.value as 'karaoke' | 'block' } }))}>
              <option value="karaoke">Word by word</option>
              <option value="block">A phrase at a time</option>
            </select>
          </label>
          {timeline.music && (
            <label>
              Music level <span className="lt-num">{timeline.music.gainDb} dB</span>
              <input
                type="range"
                min={-40}
                max={0}
                step={1}
                value={timeline.music.gainDb}
                onChange={(event) => onEdit((line) => (line.music ? { ...line, music: { ...line.music, gainDb: Number(event.target.value) } } : line))}
              />
            </label>
          )}
        </fieldset>
      </div>

      <div className="lt-pr-save">
        <button type="button" className="lt-btn lt-btn-primary" disabled={busy || rendering} onClick={() => onSave(true)}>
          {rendering ? 'Rendering…' : dirty ? 'Save and render' : 'Render'}
        </button>
        {dirty && (
          <>
            <button type="button" className="lt-btn lt-btn-quiet" disabled={busy} onClick={() => onSave(false)}>
              Save
            </button>
            <button type="button" className="lt-btn lt-btn-quiet" onClick={onDiscard}>
              Discard
            </button>
          </>
        )}
      </div>
      {error && (
        <p className="lt-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

function Caption({ timeline, at }: { readonly timeline: Timeline; readonly at: number }) {
  const line = timeline.voice.find((entry) => at >= entry.atMs && at < entry.atMs + entry.ms);
  if (!line) return null;
  return <p className="lt-pr-caption">{line.text}</p>;
}
