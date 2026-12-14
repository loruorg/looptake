/**
 * The Director's camera: up to three camera moves from a searchable, grouped grid (each tile
 * plays its preview on hover, or shows a small motion mark for its group), and one row of single
 * choices: genre, era, camera body, lens, aperture, light, grade, speed ramp and pacing.
 *
 * Controlled: the moves and the choices live in `Lab.tsx`, which writes them into the prompt with
 * `withDirection`.
 */
import { useId, useMemo, useState } from 'react';
import { CAMERA_MOVES } from '../../../data/cameraMoves';
import type { MoveGroup } from '../../../data/cameraMoves';
import { GRADES } from '../../../data/grades';
import type { DirectorChoices } from '../../../data/presets';
import type { DirectorControl } from '../../../lib/presets';
import { DIRECTOR_CONTROLS, MAX_MOVES } from '../../../lib/presets';
import './CameraPicker.css';

export type DirectorStyle = Omit<DirectorChoices, 'moves'>;

const GROUPS: readonly { id: MoveGroup | 'all'; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'push', label: 'Push' },
  { id: 'zoom', label: 'Zoom' },
  { id: 'track', label: 'Track' },
  { id: 'orbit', label: 'Orbit' },
  { id: 'crane', label: 'Crane' },
  { id: 'pan', label: 'Pan and tilt' },
  { id: 'aerial', label: 'Aerial' },
  { id: 'handheld', label: 'Handheld' },
  { id: 'pov', label: 'POV' },
  { id: 'special', label: 'Special' },
];

interface Props {
  readonly moves: readonly string[];
  readonly onMoves: (next: string[]) => void;
  readonly style: DirectorStyle;
  readonly onStyle: (next: DirectorStyle) => void;
  /** Image prompts take the look controls only. */
  readonly video: boolean;
}

function play(event: { currentTarget: HTMLElement }, on: boolean) {
  const video = event.currentTarget.querySelector('video');
  if (!video) return;
  if (on) void video.play().catch(() => undefined);
  else video.pause();
}

export default function CameraPicker({ moves, onMoves, style, onStyle, video }: Props) {
  const ids = useId();
  const [open, setOpen] = useState(false);
  const [group, setGroup] = useState<MoveGroup | 'all'>('all');
  const [words, setWords] = useState('');
  const full = moves.length >= MAX_MOVES;

  const shown = useMemo(() => {
    const terms = words.toLowerCase().split(/\s+/).filter((term) => term !== '');
    return CAMERA_MOVES.filter((move) => group === 'all' || move.group === group)
      .filter((move) => terms.every((term) => `${move.name} ${move.summary}`.toLowerCase().includes(term)))
      .toSorted((a, b) => Number(b.trending === true) - Number(a.trending === true));
  }, [group, words]);

  const toggle = (id: string) =>
    onMoves(moves.includes(id) ? moves.filter((entry) => entry !== id) : full ? [...moves] : [...moves, id]);
  const choose = (key: DirectorControl, value: string) => {
    const next: DirectorStyle = { ...style };
    if (value === '') delete next[key];
    else next[key] = value;
    onStyle(next);
  };
  const grade = GRADES.find((entry) => entry.id === style.grade);

  return (
    <div className="lt-field lt-lab-wide lt-camera">
      {video && (
        <fieldset className="lt-lab-group">
          <legend>
            Camera moves <span className="lt-faint">· up to {MAX_MOVES}</span>
          </legend>
          <div className="lt-camera-chosen">
            {moves.map((id) => {
              const move = CAMERA_MOVES.find((entry) => entry.id === id);
              return (
                <button key={id} type="button" className="lt-camera-pill" onClick={() => toggle(id)}>
                  {move?.name ?? id}
                  <span aria-hidden="true"> ×</span>
                  <span className="lt-sr-only"> (remove)</span>
                </button>
              );
            })}
            <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" aria-expanded={open} aria-controls={`${ids}-moves`} onClick={() => setOpen(!open)}>
              {open ? 'Close' : moves.length === 0 ? 'Pick camera moves' : 'Change'}
            </button>
          </div>
          {open && (
            <div id={`${ids}-moves`} className="lt-camera-panel">
              <div className="lt-camera-tools">
                <input
                  className="lt-input"
                  type="search"
                  aria-label="Search camera moves"
                  placeholder="Search: dolly, orbit, drone"
                  value={words}
                  onChange={(event) => setWords(event.target.value)}
                />
                <div className="lt-camera-groups" role="group" aria-label="Kind of move">
                  {GROUPS.map((entry) => (
                    <button key={entry.id} type="button" aria-pressed={group === entry.id} onClick={() => setGroup(entry.id)}>
                      {entry.label}
                    </button>
                  ))}
                </div>
              </div>
              <ul className="lt-camera-grid">
                {shown.map((move) => {
                  const on = moves.includes(move.id);
                  return (
                    <li key={move.id}>
                      <button
                        type="button"
                        className="lt-camera-tile"
                        aria-pressed={on}
                        disabled={full && !on}
                        title={move.summary}
                        onPointerEnter={(event) => play(event, true)}
                        onPointerLeave={(event) => play(event, false)}
                        onFocus={(event) => play(event, true)}
                        onBlur={(event) => play(event, false)}
                        onClick={() => toggle(move.id)}
                      >
                        <span className="lt-camera-media" data-group={move.group} aria-hidden="true">
                          {move.preview ? (
                            <video src={move.preview.preview} poster={move.preview.poster} muted loop playsInline preload="none" />
                          ) : (
                            <span className="lt-camera-mark" />
                          )}
                        </span>
                        <span className="lt-camera-name">{move.name}</span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          )}
        </fieldset>
      )}
      <div className="lt-camera-style">
        {DIRECTOR_CONTROLS.filter((control) => video || (control.key !== 'ramp' && control.key !== 'pacing')).map((control) => (
          <div key={control.key} className="lt-field">
            <label htmlFor={`${ids}-${control.key}`}>{control.label}</label>
            <select
              id={`${ids}-${control.key}`}
              className="lt-select"
              value={style[control.key] ?? ''}
              onChange={(event) => choose(control.key, event.target.value)}
            >
              <option value="">Any</option>
              {control.options.map((option) => (
                <option key={option.id} value={option.id} title={option.summary}>
                  {option.name}
                </option>
              ))}
            </select>
            {control.key === 'grade' && grade && (
              <span className="lt-camera-swatch" aria-hidden="true">
                {grade.palette.map((hex) => (
                  <span key={hex} style={{ background: hex }} />
                ))}
              </span>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
