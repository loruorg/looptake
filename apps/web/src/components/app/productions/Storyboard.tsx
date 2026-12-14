/**
 * The storyboard: one card per shot, in the order they play. A card shows the chosen first frame
 * (and the shot's video once it is made), the takes to choose from, and what the Director wrote.
 * A take still running shows as a soft pulse where its picture will be.
 *
 * Drag a card, or focus it and press Alt with an arrow, to move it. Reordering and prompt edits
 * are saved together with "Save the storyboard"; another take starts at once.
 */
import { useEffect, useState } from 'react';
import type { DragEvent, KeyboardEvent } from 'react';
import { apiErrorMessage } from '../../../lib/api';
import { patchProduction, pickTake, retake, takeOf, takesOf } from '../../../lib/productions';
import type { Production, Purpose, Shot, Take } from '../../../lib/productions';

interface Props {
  readonly production: Production;
  readonly onChange: (production: Production) => void;
}

function TakeStrip({ takes, chosen, onPick }: { readonly takes: Take[]; readonly chosen: string | null | undefined; readonly onPick: (take: Take) => void }) {
  if (takes.length < 2) return null;
  return (
    <ul className="lt-pr-takes" aria-label="Takes">
      {takes.map((take) => (
        <li key={take.id}>
          <button
            type="button"
            className="lt-pr-take"
            aria-pressed={take.id === chosen}
            disabled={take.status !== 'succeeded'}
            title={take.error ?? take.status}
            onClick={() => onPick(take)}
          >
            {take.status === 'succeeded' && take.url && take.purpose !== 'video' ? (
              <img src={take.url} alt="" loading="lazy" />
            ) : (
              <span className={`lt-pr-take-${take.status}`}>{take.purpose === 'video' && take.status === 'succeeded' ? 'Clip' : take.status}</span>
            )}
          </button>
        </li>
      ))}
    </ul>
  );
}

interface CardProps {
  readonly production: Production;
  readonly shot: Shot;
  readonly number: number;
  readonly sceneNumber: number;
  readonly onEdit: (change: Partial<Shot>) => void;
  readonly onAct: (action: () => Promise<Production>) => void;
  readonly onMove: (by: number) => void;
  readonly dragProps: {
    draggable: true;
    onDragStart: (event: DragEvent) => void;
    onDragOver: (event: DragEvent) => void;
    onDrop: (event: DragEvent) => void;
  };
}

function ShotCard({ production, shot, number, sceneNumber, onEdit, onAct, onMove, dragProps }: CardProps) {
  const frames = takesOf(production, shot.id, 'frame');
  const videos = takesOf(production, shot.id, 'video');
  const frame = takeOf(production, shot.frame);
  const video = takeOf(production, shot.take);
  const making = (purpose: Purpose) => takesOf(production, shot.id, purpose).some((take) => take.status === 'running' || take.status === 'waiting');
  const failed = frames[0]?.status === 'failed' ? frames[0] : videos[0]?.status === 'failed' ? videos[0] : null;
  const ratio = production.settings.aspect.replace(':', ' / ');

  function onKey(event: KeyboardEvent) {
    if (!event.altKey) return;
    if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') {
      event.preventDefault();
      onMove(-1);
    } else if (event.key === 'ArrowRight' || event.key === 'ArrowDown') {
      event.preventDefault();
      onMove(1);
    }
  }

  return (
    <li className="lt-pr-shot" tabIndex={0} onKeyDown={onKey} aria-label={`Shot ${number}`} {...dragProps}>
      <div className="lt-pr-shot-media" style={{ aspectRatio: ratio }}>
        {video?.url ? (
          <video src={video.url} poster={frame?.url ?? undefined} muted loop playsInline preload="none" onMouseEnter={(event) => void event.currentTarget.play()} onMouseLeave={(event) => event.currentTarget.pause()} />
        ) : frame?.url ? (
          <img src={frame.url} alt={shot.description} loading="lazy" />
        ) : (
          <span className={making('frame') ? 'lt-pr-pulse' : 'lt-pr-blank'}>{making('frame') ? 'Drawing' : 'No frame'}</span>
        )}
        {making('video') && <span className="lt-pr-badge">Shooting</span>}
      </div>
      <div className="lt-pr-shot-text">
        <p className="lt-label lt-faint">
          <span className="lt-num">{number}</span> · scene <span className="lt-num">{sceneNumber}</span> · <span className="lt-num">{shot.seconds}</span> s
          {shot.camera ? ` · ${shot.camera}` : ''}
        </p>
        <p>{shot.description}</p>
        {failed?.error && <p className="lt-error">{failed.error}</p>}
        <details>
          <summary>Prompts</summary>
          <label className="lt-label" htmlFor={`frame-${shot.id}`}>
            First frame
          </label>
          <textarea id={`frame-${shot.id}`} className="lt-input" rows={3} value={shot.framePrompt} onChange={(event) => onEdit({ framePrompt: event.target.value })} />
          <label className="lt-label" htmlFor={`video-${shot.id}`}>
            Motion
          </label>
          <textarea id={`video-${shot.id}`} className="lt-input" rows={3} value={shot.videoPrompt} onChange={(event) => onEdit({ videoPrompt: event.target.value })} />
          <label className="lt-label" htmlFor={`secs-${shot.id}`}>
            Seconds
          </label>
          <input id={`secs-${shot.id}`} className="lt-input" type="number" min={1} max={15} value={shot.seconds} onChange={(event) => onEdit({ seconds: Number(event.target.value) })} />
        </details>
        <TakeStrip takes={frames} chosen={shot.frame} onPick={(take) => onAct(() => pickTake(production.id, take.id))} />
        <TakeStrip takes={videos} chosen={shot.take} onPick={(take) => onAct(() => pickTake(production.id, take.id))} />
        <div className="lt-pr-shot-actions">
          <button type="button" className="lt-btn lt-btn-quiet" disabled={making('frame')} onClick={() => onAct(() => retake(production.id, shot.id, 'frame'))}>
            Another frame
          </button>
          <button type="button" className="lt-btn lt-btn-quiet" disabled={making('video') || !frame?.url} onClick={() => onAct(() => retake(production.id, shot.id, 'video'))}>
            Another video
          </button>
        </div>
      </div>
    </li>
  );
}

export default function Storyboard({ production, onChange }: Props) {
  const [shots, setShots] = useState<Shot[]>(production.storyboard?.shots ?? []);
  const [dirty, setDirty] = useState(false);
  const [dragged, setDragged] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!dirty) setShots(production.storyboard?.shots ?? []);
  }, [production.storyboard, dirty]);

  const sheets = production.cast.filter((member) => member.sheet);
  const scenes = production.script?.scenes ?? [];

  if (!production.storyboard) {
    const stage = production.stages.find((state) => state.stage === 'storyboard');
    return <p className="lt-pr-empty">{stage?.status === 'queued' ? 'The Director is planning the shots.' : 'No storyboard yet. Approve the script, and the cast and storyboard stages run.'}</p>;
  }

  async function act(action: () => Promise<Production>) {
    setError(null);
    try {
      onChange(await action());
    } catch (cause) {
      setError(apiErrorMessage(cause));
    }
  }

  function move(from: number, to: number) {
    if (to < 0 || to >= shots.length || from === to) return;
    setShots((list) => {
      const next = [...list];
      const [shot] = next.splice(from, 1);
      next.splice(to, 0, shot);
      return next;
    });
    setDirty(true);
  }

  async function save() {
    if (!production.storyboard) return;
    await act(() => patchProduction(production, { storyboard: { shots } }));
    setDirty(false);
  }

  return (
    <div className="lt-pr-boardgrid">
      {sheets.length > 0 && (
        <section aria-label="New cast">
          <h3 className="lt-label">Cast the Director added</h3>
          <ul className="lt-pr-cast">
            {sheets.map((member) => {
              const making = takesOf(production, member.element, 'sheet').some((take) => take.status === 'running' || take.status === 'waiting');
              return (
                <li key={member.element}>
                  {member.imageUrl ? <img src={member.imageUrl} alt="" loading="lazy" /> : <span className={making ? 'lt-pr-pulse' : 'lt-pr-blank'}>{making ? 'Drawing' : 'No sheet'}</span>}
                  <span>{member.name}</span>
                  <button type="button" className="lt-btn lt-btn-quiet" disabled={making} onClick={() => act(() => retake(production.id, member.element, 'sheet'))}>
                    Another sheet
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <ol className="lt-pr-shots">
        {shots.map((shot, index) => (
          <ShotCard
            key={shot.id}
            production={production}
            shot={shot}
            number={index + 1}
            sceneNumber={scenes.findIndex((scene) => scene.id === shot.scene) + 1}
            onEdit={(change) => {
              setShots((list) => list.map((entry) => (entry.id === shot.id ? { ...entry, ...change } : entry)));
              setDirty(true);
            }}
            onAct={act}
            onMove={(by) => move(index, index + by)}
            dragProps={{
              draggable: true,
              onDragStart: () => setDragged(index),
              onDragOver: (event) => event.preventDefault(),
              onDrop: (event) => {
                event.preventDefault();
                if (dragged !== null) move(dragged, index);
                setDragged(null);
              },
            }}
          />
        ))}
      </ol>
      {dirty && (
        <div className="lt-pr-save">
          <button type="button" className="lt-btn lt-btn-primary" onClick={save}>
            Save the storyboard
          </button>
          <button
            type="button"
            className="lt-btn lt-btn-quiet"
            onClick={() => {
              setShots(production.storyboard?.shots ?? []);
              setDirty(false);
            }}
          >
            Discard
          </button>
          <p className="lt-faint">Saving marks the storyboard out of date. Run it again to draw the frames whose prompts changed.</p>
        </div>
      )}
      {error && (
        <p className="lt-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
