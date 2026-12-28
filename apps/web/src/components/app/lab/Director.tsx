/**
 * The Director: the structured prompt builder. A one-line idea goes to "Write it for me", the
 * fields come back for editing, and the Twist meter says how surprising the idea is.
 *
 * Controlled: every field lives in `Lab.tsx`, which renders them into the prompt.
 */
import MentionInput from '../elements/MentionInput';
import type { Element } from '../../../lib/elements';
import { useId } from 'react';
import type { ReactNode } from 'react';
import type { Beat, CastEntry, DirectorKind, ImageFields, VideoFields } from '../../../lib/director';
import { castLabel } from '../../../lib/director';
import type { Twist } from '../../../lib/lab';
import { TWIST_LEVELS } from '../../../data/director';
import type { Attached } from './shared';
import { displayable } from './shared';
import CameraPicker from './CameraPicker';
import type { DirectorStyle } from './CameraPicker';

interface Props {
  /** The workspace's elements, for `@` in the prompt and the idea. */
  readonly elements: readonly Element[];
  readonly kind: DirectorKind;
  readonly video: VideoFields;
  readonly image: ImageFields;
  readonly onVideo: (next: VideoFields) => void;
  readonly onImage: (next: ImageFields) => void;
  /** Seconds of the clip, for the next beat's timecode. */
  readonly seconds: number;
  readonly attached: readonly Attached[];
  readonly onAttached: (key: string, patch: Partial<Pick<Attached, 'role' | 'voice'>>) => void;
  readonly moves: readonly string[];
  readonly onMoves: (next: string[]) => void;
  /** Genre, era, camera body, lens, aperture, light, grade, speed ramp and pacing. */
  readonly style: DirectorStyle;
  readonly onStyle: (next: DirectorStyle) => void;
  readonly idea: string;
  readonly onIdea: (next: string) => void;
  readonly composing: boolean;
  readonly composeError: string | null;
  readonly onCompose: () => void;
  readonly twist: Twist | null;
  readonly onRaise: () => void;
  /** The rendered prompt, shown so nothing is sent that the person has not seen. */
  readonly prompt: string;
  /** `raw`: the person writes the prompt text instead of the fields. */
  readonly promptMode: 'director' | 'raw';
  readonly onPromptMode: (mode: 'director' | 'raw') => void;
  readonly raw: string;
  readonly onRaw: (next: string) => void;
  readonly rawAppend: boolean;
  readonly onRawAppend: (next: boolean) => void;
  /** The Recipes picker, rendered above the idea. */
  readonly recipes: ReactNode;
  /** The Effects picker, rendered under the Recipes. */
  readonly effects: ReactNode;
}

/** `0-2s` → the next span of the same length, held inside the clip. */
function nextSpan(beats: readonly Beat[], seconds: number): string {
  const last = beats[beats.length - 1];
  const match = last ? /(\d+(?:\.\d+)?)\s*-\s*(\d+(?:\.\d+)?)/.exec(last.at) : null;
  if (!match) return beats.length === 0 ? `0-${Math.min(2, seconds)}s` : '';
  const end = Number(match[2]);
  const length = Math.max(1, end - Number(match[1]));
  if (end >= seconds) return '';
  return `${end}-${Math.min(seconds, end + length)}s`;
}

function TextField({
  id,
  label,
  hint,
  value,
  onChange,
  rows,
  placeholder,
  wide,
}: {
  readonly id: string;
  readonly label: string;
  readonly hint?: string;
  readonly value: string;
  readonly onChange: (next: string) => void;
  readonly rows?: number;
  readonly placeholder?: string;
  readonly wide?: boolean;
}) {
  const hintId = hint ? `${id}-hint` : undefined;
  return (
    <div className={wide ? 'lt-field lt-lab-wide' : 'lt-field'}>
      <label htmlFor={id}>{label}</label>
      {rows ? (
        <textarea
          id={id}
          className="lt-input lt-lab-textarea"
          rows={rows}
          value={value}
          placeholder={placeholder}
          aria-describedby={hintId}
          onChange={(event) => onChange(event.target.value)}
        />
      ) : (
        <input
          id={id}
          className="lt-input"
          value={value}
          placeholder={placeholder}
          aria-describedby={hintId}
          onChange={(event) => onChange(event.target.value)}
        />
      )}
      {hint && (
        <p className="lt-field-hint lt-faint" id={hintId}>
          {hint}
        </p>
      )}
    </div>
  );
}

function TwistMeter({ twist, onRaise, busy }: { readonly twist: Twist; readonly onRaise: () => void; readonly busy: boolean }) {
  const named = TWIST_LEVELS.find((entry) => entry.level === twist.level);
  const next = TWIST_LEVELS.find((entry) => entry.level === twist.level + 1);
  const label = twist.label || named?.label || '';
  return (
    <div className="lt-lab-twist" role="group" aria-label="Twist meter">
      <div className="lt-lab-twist-head">
        <span className="lt-label lt-faint">Twist meter</span>
        <span className="lt-lab-twist-level">
          <span className="lt-num">{twist.level}</span>
          <span className="lt-faint"> of 3</span> · {label}
        </span>
      </div>
      <div className="lt-lab-twist-bar" aria-hidden="true">
        {[1, 2, 3].map((step) => (
          <span key={step} data-on={step <= twist.level} />
        ))}
      </div>
      {twist.why && <p className="lt-lab-twist-why">{twist.why}</p>}
      {twist.level < 3 && twist.raise && (
        <div className="lt-lab-twist-raise">
          <p>
            <span className="lt-faint">{next ? `To reach ${next.label.toLowerCase()}: ` : 'To raise it: '}</span>
            {twist.raise}
          </p>
          <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={onRaise} aria-busy={busy}>
            Raise it
          </button>
        </div>
      )}
    </div>
  );
}

function Thumb({ attached }: { readonly attached: Attached }) {
  if (attached.kind !== 'voice' && displayable(attached.url)) {
    return <img className="lt-lab-thumb" src={attached.url} alt="" width={40} height={40} loading="lazy" />;
  }
  return (
    <span className="lt-lab-thumb lt-lab-thumb-mark" aria-hidden="true">
      {attached.kind === 'voice' ? 'Voice' : attached.kind.charAt(0).toUpperCase()}
    </span>
  );
}

export default function Director(props: Props) {
  const ids = useId();
  const { kind, video, image } = props;
  const setVideo = (patch: Partial<VideoFields>) => props.onVideo({ ...video, ...patch });
  const setImage = (patch: Partial<ImageFields>) => props.onImage({ ...image, ...patch });

  const setCast = (index: number, patch: Partial<CastEntry>) =>
    setVideo({ cast: video.cast.map((entry, at) => (at === index ? { ...entry, ...patch } : entry)) });
  const setBeat = (index: number, patch: Partial<Beat>) =>
    setVideo({ beats: video.beats.map((beat, at) => (at === index ? { ...beat, ...patch } : beat)) });

  const offset = props.attached.length;
  const canAddBeat = video.beats.length === 0 || nextSpan(video.beats, props.seconds) !== '';

  const movesField = (
    <CameraPicker moves={props.moves} onMoves={props.onMoves} style={props.style} onStyle={props.onStyle} video={kind === 'video'} />
  );

  let fields: ReactNode;
  if (props.promptMode === 'raw') {
    fields = (
      <div className="lt-lab-fields">
        <div className="lt-field lt-lab-wide">
          <MentionInput
            id={`${ids}-raw`}
            label="Prompt"
            rows={9}
            maxLength={8000}
            value={props.raw}
            elements={props.elements}
            placeholder={
              kind === 'video'
                ? '@mina folds towels at a laundromat at 3am, shaky vertical phone footage...'
                : 'A chef tasting soup from a wooden spoon, 85mm, window light...'
            }
            onChange={props.onRaw}
          />
          <p className="lt-field-hint lt-faint" id={`${ids}-raw-hint`}>
            Write @ to call an element from Cast. Sent as written
            {props.rawAppend ? `, with the Look${kind === 'video' ? ' and camera moves' : ''} after it.` : '.'}
          </p>
        </div>
        {movesField}
        <div className="lt-lab-toggle lt-lab-wide">
          <input
            id={`${ids}-append`}
            type="checkbox"
            role="switch"
            checked={props.rawAppend}
            aria-describedby={`${ids}-append-hint`}
            onChange={(event) => props.onRawAppend(event.target.checked)}
          />
          <label htmlFor={`${ids}-append`}>Add the Look{kind === 'video' ? ' and camera moves' : ''}</label>
          <p className="lt-field-hint lt-faint" id={`${ids}-append-hint`}>
            Turn it off when the text already has them written in.
          </p>
        </div>
      </div>
    );
  } else if (kind === 'image') {
    fields = (
      <div className="lt-lab-fields">
        <TextField
          id={`${ids}-subject`}
          label="Subject & action"
          value={image.subject}
          onChange={(subject) => setImage({ subject })}
          rows={2}
          wide
          placeholder="A chef tasting soup from a wooden spoon"
        />
        <TextField
          id={`${ids}-shot`}
          label="Shot"
          hint="Lens, framing, angle."
          value={image.shot}
          onChange={(shot) => setImage({ shot })}
          placeholder="85mm, close-up, eye level"
        />
        <TextField
          id={`${ids}-place`}
          label="Place"
          value={image.place}
          onChange={(place) => setImage({ place })}
          placeholder="A small restaurant kitchen"
        />
        <TextField
          id={`${ids}-light`}
          label="Light"
          value={image.light}
          onChange={(light) => setImage({ light })}
          placeholder="Window light from the left"
        />
        <TextField
          id={`${ids}-surface`}
          label="Surface"
          hint="Texture details."
          value={image.surface}
          onChange={(surface) => setImage({ surface })}
          placeholder="Steam, scratched steel, flour on the apron"
        />
        <TextField
          id={`${ids}-mood`}
          label="Mood"
          value={image.mood}
          onChange={(mood) => setImage({ mood })}
          wide
          placeholder="Quiet focus before the rush"
        />
        {movesField}
      </div>
    );
  } else {
    fields = (
      <div className="lt-lab-fields">
        <TextField
          id={`${ids}-goal`}
          label="Goal"
          hint="What the clip is, in one or two sentences."
          value={video.goal}
          onChange={(goal) => setVideo({ goal })}
          rows={2}
          wide
          placeholder="A raccoon runs the night shift at a 24-hour laundromat"
        />

        <fieldset className="lt-field lt-lab-wide lt-lab-group">
          <legend>Cast</legend>
          {props.attached.length === 0 && video.cast.length === 0 && (
            <p className="lt-field-hint lt-faint">
              Attach a reference in Cast &amp; Sets to give it a label, or add a part without one.
            </p>
          )}
          <ul className="lt-lab-cast-list">
            {props.attached.map((entry, index) => (
              <li key={entry.key} className="lt-lab-cast-row">
                <span className="lt-lab-letter" aria-hidden="true">
                  {castLabel(index)}
                </span>
                <Thumb attached={entry} />
                <span className="lt-lab-cast-name">
                  <span className="lt-sr-only">Reference {castLabel(index)}: </span>
                  {entry.name}
                </span>
                <input
                  className="lt-input lt-lab-input-sm"
                  aria-label={`Role of ${castLabel(index)}`}
                  placeholder="Role"
                  value={entry.role}
                  onChange={(event) => props.onAttached(entry.key, { role: event.target.value })}
                />
                <input
                  className="lt-input lt-lab-input-sm"
                  aria-label={`Voice of ${castLabel(index)}`}
                  placeholder="Voice: accent, pitch, pace"
                  value={entry.voice}
                  onChange={(event) => props.onAttached(entry.key, { voice: event.target.value })}
                />
              </li>
            ))}
            {video.cast.map((entry, index) => {
              const label = castLabel(offset + index);
              return (
                <li key={`text-${index}`} className="lt-lab-cast-row lt-lab-cast-text">
                  <span className="lt-lab-letter" aria-hidden="true">
                    {label}
                  </span>
                  <input
                    className="lt-input lt-lab-input-sm"
                    aria-label={`Role of ${label}`}
                    placeholder="Role"
                    value={entry.role}
                    onChange={(event) => setCast(index, { role: event.target.value })}
                  />
                  <input
                    className="lt-input lt-lab-input-sm lt-lab-cast-desc"
                    aria-label={`Description of ${label}`}
                    placeholder="Who they are and what they wear"
                    value={entry.description}
                    onChange={(event) => setCast(index, { description: event.target.value })}
                  />
                  <input
                    className="lt-input lt-lab-input-sm"
                    aria-label={`Voice of ${label}`}
                    placeholder="Voice"
                    value={entry.voice}
                    onChange={(event) => setCast(index, { voice: event.target.value })}
                  />
                  <button
                    type="button"
                    className="lt-btn lt-btn-ghost lt-btn-sm"
                    aria-label={`Remove ${label}`}
                    onClick={() => setVideo({ cast: video.cast.filter((_, at) => at !== index) })}
                  >
                    Remove
                  </button>
                </li>
              );
            })}
          </ul>
          <button
            type="button"
            className="lt-btn lt-btn-ghost lt-btn-sm lt-lab-add"
            onClick={() => setVideo({ cast: [...video.cast, { role: '', description: '', voice: '' }] })}
          >
            Add a part without a reference
          </button>
        </fieldset>

        <TextField
          id={`${ids}-set`}
          label="Set"
          value={video.set}
          onChange={(set) => setVideo({ set })}
          wide
          placeholder="Fluorescent tubes, one flickering, rows of dryers"
        />

        <fieldset className="lt-field lt-lab-wide lt-lab-group">
          <legend>Beats</legend>
          <ol className="lt-lab-beats">
            {video.beats.map((beat, index) => (
              <li key={index} className="lt-lab-beat">
                <input
                  className="lt-input lt-lab-input-sm lt-lab-beat-at lt-mono"
                  aria-label={`Beat ${index + 1} time`}
                  placeholder="0-2s"
                  value={beat.at}
                  onChange={(event) => setBeat(index, { at: event.target.value })}
                />
                <input
                  className="lt-input lt-lab-input-sm"
                  aria-label={`Beat ${index + 1} action`}
                  placeholder="What happens"
                  value={beat.action}
                  onChange={(event) => setBeat(index, { action: event.target.value })}
                />
                <button
                  type="button"
                  className="lt-btn lt-btn-ghost lt-btn-sm"
                  aria-label={`Remove beat ${index + 1}`}
                  onClick={() => setVideo({ beats: video.beats.filter((_, at) => at !== index) })}
                >
                  Remove
                </button>
              </li>
            ))}
          </ol>
          <button
            type="button"
            className="lt-btn lt-btn-ghost lt-btn-sm lt-lab-add"
            aria-disabled={!canAddBeat}
            onClick={() => {
              if (!canAddBeat) return;
              setVideo({ beats: [...video.beats, { at: nextSpan(video.beats, props.seconds), action: '' }] });
            }}
          >
            {canAddBeat ? 'Add a beat' : `The beats fill all ${props.seconds} s`}
          </button>
        </fieldset>

        <TextField
          id={`${ids}-camera`}
          label="Camera"
          hint="Framing and lens. The moves below are added after it."
          value={video.camera}
          onChange={(camera) => setVideo({ camera })}
          wide
          placeholder="Waist-high, wide, locked off"
        />

        {movesField}

        <TextField
          id={`${ids}-dialogue`}
          label="Dialogue"
          hint="Who speaks, the line, and how it is said."
          value={video.dialogue}
          onChange={(dialogue) => setVideo({ dialogue })}
          placeholder={'A, flat and tired: "We close at four."'}
        />
        <TextField
          id={`${ids}-sfx`}
          label="SFX"
          hint="The sound and the surface that makes it."
          value={video.sfx}
          onChange={(sfx) => setVideo({ sfx })}
          placeholder="Dryer drum thumping on tile"
        />
        <TextField
          id={`${ids}-music`}
          label="Music"
          hint="Style, BPM and key."
          value={video.music}
          onChange={(music) => setVideo({ music })}
          placeholder="Lo-fi, 72 BPM, D minor"
        />
        <TextField
          id={`${ids}-look`}
          label="Style notes"
          hint="Your own. The Look you pick is added after them."
          value={video.look}
          onChange={(look) => setVideo({ look })}
          placeholder="Cold green tint"
        />
        <TextField
          id={`${ids}-continuity`}
          label="Continuity"
          hint="Positions, left and right, accents."
          value={video.continuity}
          onChange={(continuity) => setVideo({ continuity })}
          wide
          placeholder="The raccoon stays left of frame. The door is behind it."
        />
      </div>
    );
  }

  return (
    <section className="lt-panel lt-lab-panel lt-lab-director" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Director</h2>
        <fieldset className="lt-lab-modes lt-lab-modes-sm">
          <legend className="lt-sr-only">How to write the prompt</legend>
          {(
            [
              ['director', 'Director fields'],
              ['raw', 'Write the prompt yourself'],
            ] as const
          ).map(([value, label]) => (
            <label key={value} className="lt-lab-mode" data-on={props.promptMode === value}>
              <input
                type="radio"
                name={`${ids}-prompt-mode`}
                checked={props.promptMode === value}
                onChange={() => props.onPromptMode(value)}
              />
              {label}
            </label>
          ))}
        </fieldset>
      </div>

      <form
        className="lt-lab-idea"
        onSubmit={(event) => {
          event.preventDefault();
          props.onCompose();
        }}
      >
        <div className="lt-field">
          <label htmlFor={`${ids}-idea`}>Idea</label>
          <div className="lt-lab-idea-row">
            <MentionInput
              id={`${ids}-idea`}
              rows={1}
              value={props.idea}
              maxLength={400}
              elements={props.elements}
              noChips
              placeholder={kind === 'video' ? '@loopy runs the night shift at a laundromat' : 'A chef tasting soup at dawn'}
              onChange={props.onIdea}
              onKeyDown={(event) => {
                if (event.key === 'Enter' && !event.shiftKey) {
                  event.preventDefault();
                  event.currentTarget.form?.requestSubmit();
                }
              }}
            />
            <button type="submit" className="lt-btn lt-btn-quiet" aria-busy={props.composing}>
              {props.composing ? 'Writing' : 'Write it for me'}
            </button>
          </div>
          <p className="lt-field-hint lt-faint" id={`${ids}-idea-hint`}>
            {props.promptMode === 'raw'
              ? 'One line. Looptake writes the prompt below and scores the twist. Free.'
              : 'One line. Looptake fills the fields below and scores the twist. Free. Empty fields are left out.'}
          </p>
        </div>
        {props.composeError && (
          <p className="lt-alert" role="alert">
            {props.composeError}
          </p>
        )}
      </form>

      {(props.recipes || props.effects) && (
        <details className="lt-lab-preview">
          <summary>Start from a recipe or an effect</summary>
          {props.recipes}
          {props.effects}
        </details>
      )}

      {props.twist && <TwistMeter twist={props.twist} onRaise={props.onRaise} busy={props.composing} />}

      {fields}

      <details className="lt-lab-preview">
        <summary>
          Prompt text{' '}
          <span className="lt-faint">
            · <span className="lt-num">{props.prompt.length}</span> characters
          </span>
        </summary>
        <pre className="lt-mono">{props.prompt === '' ? 'Nothing yet. Fill a field above.' : props.prompt}</pre>
      </details>
    </section>
  );
}
