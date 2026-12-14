/**
 * Clip tools: trim, reframe, sound, speed, a colour look, and joins. They run on Looptake's own
 * servers with no model, so they use nothing of a plan; a team runs up to 20 every 5 minutes.
 *
 * The preview draws what it can without running anything: the crop window over the clip, and the
 * colour look as a CSS filter near the real one.
 */
import { useId } from 'react';
import type { CSSProperties } from 'react';
import type { ClipFields, ClipFrame, JoinClip } from '../../../lib/clipTools';
import {
  CLIP_FRAMES,
  CLIP_TOOL_RUNS,
  CLIP_TOOL_WINDOW_MINUTES,
  GRADES,
  JOIN_MAX_CLIPS,
  JOIN_MIN_CLIPS,
  MAX_CLIP_TOOL_SECONDS,
  SPEED_MAX,
  SPEED_MIN,
  clampSpeed,
  joinSeconds,
  trimCut,
} from '../../../lib/clipTools';
import type { ClipToolKind } from '../../../lib/director';
import { formatTime } from '../../../lib/lab';
import { SecondsField, UrlField } from './EditPanel';
import { Toggle, glyph } from './Settings';
import type { SourceFields } from './ToolParts';
import { SourceClip } from './ToolParts';

const TASKS: readonly { readonly id: ClipToolKind; readonly label: string; readonly summary: string }[] = [
  { id: 'trim', label: 'Trim', summary: 'Keep one part of a clip.' },
  { id: 'reframe', label: 'Reframe', summary: '9:16, 1:1, 4:5 or 16:9, cropped or over a blurred fill.' },
  { id: 'sound', label: 'Sound', summary: 'The sound as an MP3, or the clip with no sound.' },
  { id: 'speed', label: 'Speed', summary: '0.5x to 2x. Voices keep their pitch.' },
  { id: 'grade', label: 'Colour look', summary: `${GRADES.length} colour presets, Film among them.` },
  { id: 'join', label: 'Join clips', summary: `${JOIN_MIN_CLIPS} to ${JOIN_MAX_CLIPS} clips in one, cut on the beat of a track.` },
];

const SPEEDS = [0.5, 0.75, 1.25, 1.5, 2] as const;

/** Width over height of a frame. */
function frameRatio(frame: ClipFrame): number {
  const [width, height] = frame.split(':').map(Number);
  return width / height;
}

interface Props {
  readonly task: ClipToolKind;
  readonly onTask: (task: ClipToolKind) => void;
  /** The source clip, shared with the Edit tools. A join has its own list. */
  readonly source: SourceFields;
  readonly onSource: (patch: { sourceUrl?: string; seconds?: string }) => void;
  readonly fields: ClipFields;
  readonly onFields: (patch: Partial<ClipFields>) => void;
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
}

/** A pick of one, drawn as the Lab's task cards. */
function Cards<T extends string>({
  name,
  legend,
  value,
  options,
  onChange,
}: {
  readonly name: string;
  readonly legend: string;
  readonly value: T;
  readonly options: readonly { readonly id: T; readonly label: string; readonly summary: string }[];
  readonly onChange: (next: T) => void;
}) {
  return (
    <fieldset className="lt-lab-tasks lt-tool-modes lt-lab-wide">
      <legend className="lt-sr-only">{legend}</legend>
      {options.map((entry) => (
        <label key={entry.id} className="lt-lab-task" data-on={value === entry.id}>
          <input type="radio" name={name} checked={value === entry.id} onChange={() => onChange(entry.id)} />
          <span className="lt-lab-task-name">{entry.label}</span>
          <span className="lt-lab-task-summary lt-dim">{entry.summary}</span>
        </label>
      ))}
    </fieldset>
  );
}

function TrimFields({ ids, fields, onFields, seconds }: {
  readonly ids: string;
  readonly fields: ClipFields;
  readonly onFields: (patch: Partial<ClipFields>) => void;
  readonly seconds: number | null;
}) {
  const cut = trimCut(fields);
  const kept = cut !== null && cut.end > cut.start ? cut.end - cut.start : null;
  return (
    <>
      <div className="lt-field">
        <label htmlFor={`${ids}-start`}>Start</label>
        <input
          id={`${ids}-start`}
          className="lt-input lt-num"
          inputMode="decimal"
          placeholder="0:00.00"
          value={fields.start}
          onChange={(event) => onFields({ start: event.target.value })}
        />
      </div>
      <div className="lt-field">
        <label htmlFor={`${ids}-end`}>End</label>
        <input
          id={`${ids}-end`}
          className="lt-input lt-num"
          inputMode="decimal"
          placeholder={seconds !== null ? formatTime(seconds) : '0:05.00'}
          value={fields.end}
          aria-describedby={`${ids}-end-hint`}
          onChange={(event) => onFields({ end: event.target.value })}
        />
        <p className="lt-field-hint lt-faint" id={`${ids}-end-hint`}>
          {kept !== null ? `Keeps ${Number(kept.toFixed(2))} s.` : 'Minutes and seconds, such as 0:04.50, or seconds.'}
        </p>
      </div>
      {seconds !== null && (
        <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => onFields({ end: formatTime(seconds) })}>
          End at {formatTime(seconds)}
        </button>
      )}
    </>
  );
}

function ReframeFields({ ids, fields, onFields }: {
  readonly ids: string;
  readonly fields: ClipFields;
  readonly onFields: (patch: Partial<ClipFields>) => void;
}) {
  const percent = Math.round(fields.position * 100);
  return (
    <>
      <fieldset className="lt-field lt-lab-wide">
        <legend>Frame</legend>
        <div className="lt-lab-chips">
          {CLIP_FRAMES.map((frame) => (
            <label key={frame} className="lt-lab-chip lt-lab-chip-frame" data-on={fields.frame === frame}>
              <input type="radio" name={`${ids}-frame`} checked={fields.frame === frame} onChange={() => onFields({ frame })} />
              <span className="lt-lab-ratio" aria-hidden="true">
                <span style={glyph(frame)} />
              </span>
              <span className="lt-num">{frame}</span>
            </label>
          ))}
        </div>
      </fieldset>
      <Cards
        name={`${ids}-fit`}
        legend="Fit"
        value={fields.fit}
        onChange={(fit) => onFields({ fit })}
        options={[
          { id: 'crop', label: 'Crop', summary: 'Cut the frame out of the clip.' },
          { id: 'pad', label: 'Blurred fill', summary: 'The whole clip, over a blurred copy of itself.' },
        ]}
      />
      {fields.fit === 'crop' && (
        <div className="lt-field lt-lab-wide">
          <label htmlFor={`${ids}-position`}>Position</label>
          <input
            id={`${ids}-position`}
            className="lt-clip-range"
            type="range"
            min={0}
            max={100}
            step={1}
            value={percent}
            aria-valuetext={percent === 50 ? 'Centre' : percent < 50 ? `${50 - percent}% left of centre` : `${percent - 50}% right of centre`}
            onChange={(event) => onFields({ position: Number(event.target.value) / 100 })}
          />
          <p className="lt-field-hint lt-faint lt-clip-scale" aria-hidden="true">
            <span>Left</span>
            <span>Centre</span>
            <span>Right</span>
          </p>
        </div>
      )}
    </>
  );
}

function SpeedFields({ ids, fields, onFields, seconds }: {
  readonly ids: string;
  readonly fields: ClipFields;
  readonly onFields: (patch: Partial<ClipFields>) => void;
  readonly seconds: number | null;
}) {
  return (
    <div className="lt-field lt-lab-wide">
      <label htmlFor={`${ids}-speed`}>Speed</label>
      <div className="lt-lab-chips">
        {SPEEDS.map((speed) => (
          <label key={speed} className="lt-lab-chip" data-on={fields.speed === speed}>
            <input type="radio" name={`${ids}-speeds`} checked={fields.speed === speed} onChange={() => onFields({ speed })} />
            <span className="lt-num">{speed}x</span>
          </label>
        ))}
      </div>
      <input
        id={`${ids}-speed`}
        className="lt-clip-range"
        type="range"
        min={SPEED_MIN}
        max={SPEED_MAX}
        step={0.05}
        value={fields.speed}
        aria-describedby={`${ids}-speed-hint`}
        aria-valuetext={`${fields.speed}x`}
        onChange={(event) => onFields({ speed: clampSpeed(Number(event.target.value)) })}
      />
      <p className="lt-field-hint lt-faint" id={`${ids}-speed-hint`}>
        <span className="lt-num">{fields.speed}x</span>
        {seconds !== null && <>. About {Math.ceil(seconds / fields.speed)} s long</>}. The sound keeps its pitch.
      </p>
    </div>
  );
}

function GradeFields({ ids, fields, onFields }: {
  readonly ids: string;
  readonly fields: ClipFields;
  readonly onFields: (patch: Partial<ClipFields>) => void;
}) {
  const chosen = GRADES.find((grade) => grade.id === fields.grade);
  return (
    <fieldset className="lt-field lt-lab-wide">
      <legend>Look</legend>
      <div className="lt-lab-chips">
        {GRADES.map((grade) => (
          <label key={grade.id} className="lt-lab-chip" data-on={fields.grade === grade.id} title={grade.summary}>
            <input type="radio" name={`${ids}-grade`} checked={fields.grade === grade.id} onChange={() => onFields({ grade: grade.id })} />
            <span className="lt-clip-swatch" style={{ filter: grade.preview }} aria-hidden="true" />
            {grade.label}
          </label>
        ))}
      </div>
      <p className="lt-field-hint lt-faint">{chosen?.summary} The preview is an approximation. The sound is kept.</p>
    </fieldset>
  );
}

function JoinFields({ ids, fields, onFields, workspaceId }: {
  readonly ids: string;
  readonly fields: ClipFields;
  readonly onFields: (patch: Partial<ClipFields>) => void;
  readonly workspaceId: string | null;
}) {
  const clips = fields.clips;
  const total = joinSeconds(clips);
  const put = (next: JoinClip[]) => onFields({ clips: next });
  const patch = (index: number, change: Partial<JoinClip>) =>
    put(clips.map((clip, at) => (at === index ? { ...clip, ...change } : clip)));
  const move = (index: number, by: -1 | 1) => {
    const to = index + by;
    if (to < 0 || to >= clips.length) return;
    const next = [...clips];
    [next[index], next[to]] = [next[to], next[index]];
    put(next);
  };

  return (
    <div className="lt-lab-fields">
      <ol className="lt-join-list lt-lab-wide">
        {clips.map((clip, index) => (
          <li key={index} className="lt-join-row">
            <span className="lt-join-n lt-num" aria-hidden="true">
              {index + 1}
            </span>
            <UrlField
              id={`${ids}-clip-${index}`}
              label={`Clip ${index + 1}`}
              hint="An MP4, MOV or WebM."
              value={clip.url}
              onChange={(url) => patch(index, { url })}
              upload={{ accept: ['video'], workspaceId, onSeconds: (seconds) => patch(index, { seconds: String(seconds) }) }}
            />
            <SecondsField
              id={`${ids}-clip-${index}-seconds`}
              label="Length"
              hint="Seconds."
              value={clip.seconds}
              onChange={(seconds) => patch(index, { seconds })}
            />
            <div className="lt-join-moves">
              <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" aria-label={`Move clip ${index + 1} up`} disabled={index === 0} onClick={() => move(index, -1)}>
                Up
              </button>
              <button
                type="button"
                className="lt-btn lt-btn-ghost lt-btn-sm"
                aria-label={`Move clip ${index + 1} down`}
                disabled={index === clips.length - 1}
                onClick={() => move(index, 1)}
              >
                Down
              </button>
              <button
                type="button"
                className="lt-btn lt-btn-ghost lt-btn-sm"
                aria-label={`Remove clip ${index + 1}`}
                disabled={clips.length <= JOIN_MIN_CLIPS}
                onClick={() => put(clips.filter((_, at) => at !== index))}
              >
                Remove
              </button>
            </div>
          </li>
        ))}
      </ol>
      <div className="lt-cluster lt-lab-wide">
        <button
          type="button"
          className="lt-btn lt-btn-quiet lt-btn-sm"
          disabled={clips.length >= JOIN_MAX_CLIPS}
          onClick={() => put([...clips, { url: '', seconds: '' }])}
        >
          Add a clip
        </button>
        <p className="lt-label lt-faint">
          {total === null ? (
            `Set every clip’s length. ${MAX_CLIP_TOOL_SECONDS} s together at most.`
          ) : (
            <>
              <span className="lt-num">{total}</span> s together, of <span className="lt-num">{MAX_CLIP_TOOL_SECONDS}</span>.
            </>
          )}
        </p>
      </div>
      <UrlField
        id={`${ids}-track`}
        label="Track (optional)"
        hint="Music or a voice, mixed under the clips’ own sound. It fades out when the clips end."
        value={fields.track}
        onChange={(track) => onFields({ track })}
        upload={{ accept: ['audio'], workspaceId }}
      />
      {fields.track.trim() !== '' && (
        <div className="lt-lab-wide">
          <Toggle
            id={`${ids}-beat`}
            label="Cut on the beat"
            hint="Each clip ends on the last beat of the track it reaches, so every cut lands on the music."
            checked={fields.onBeat}
            onChange={(onBeat) => onFields({ onBeat })}
          />
        </div>
      )}
      <p className="lt-field-hint lt-faint lt-lab-wide">
        Every clip plays in the first clip’s shape, at 30 frames a second. Other shapes get black bars.
      </p>
    </div>
  );
}

export default function ClipToolsPanel({ task, onTask, source, onSource, fields, onFields, workspaceId }: Props) {
  const ids = useId();
  const typed = Number.parseInt(source.seconds, 10);
  const seconds = Number.isFinite(typed) && typed > 0 ? typed : null;
  const grade = GRADES.find((entry) => entry.id === fields.grade);

  // A fresh clip length fills an empty trim end, so the cut starts as the whole clip.
  const onClip = (patch: { sourceUrl?: string; seconds?: string }) => {
    onSource(patch);
    const read = patch.seconds !== undefined ? Number.parseInt(patch.seconds, 10) : Number.NaN;
    if (Number.isFinite(read) && read > 0 && fields.end.trim() === '') onFields({ end: formatTime(read) });
  };

  const crop =
    task === 'reframe' && fields.fit === 'crop'
      ? () => (
          <span
            className="lt-clip-crop"
            style={{ '--lt-frame-n': frameRatio(fields.frame), '--lt-crop-x': fields.position } as CSSProperties}
            aria-hidden="true"
          />
        )
      : undefined;

  return (
    <section className="lt-panel lt-lab-panel" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Clip tools</h2>
      </div>
      <p className="lt-label lt-faint">
        These run on Looptake’s own servers and use nothing of your plan. A team runs up to {CLIP_TOOL_RUNS} every{' '}
        {CLIP_TOOL_WINDOW_MINUTES} minutes. The result goes to your assets.
      </p>

      <fieldset className="lt-lab-tasks">
        <legend className="lt-sr-only">Clip tool</legend>
        {TASKS.map((entry) => (
          <label key={entry.id} className="lt-lab-task" data-on={task === entry.id}>
            <input type="radio" name={`${ids}-task`} checked={task === entry.id} onChange={() => onTask(entry.id)} />
            <span className="lt-lab-task-name">{entry.label}</span>
            <span className="lt-lab-task-summary lt-dim">{entry.summary}</span>
          </label>
        ))}
      </fieldset>

      {task === 'join' ? (
        <div className="lt-tool" data-tool="clip">
          <JoinFields ids={ids} fields={fields} onFields={onFields} workspaceId={workspaceId} />
        </div>
      ) : (
        <div
          className="lt-tool"
          data-tool="clip"
          data-grade={task === 'grade' || undefined}
          style={task === 'grade' && grade ? ({ '--lt-grade': grade.preview } as CSSProperties) : undefined}
        >
          <SourceClip
            id={ids}
            source={source}
            workspaceId={workspaceId}
            max={MAX_CLIP_TOOL_SECONDS}
            priced={false}
            onSource={onClip}
            overlay={crop}
            hint={`An MP4, MOV or WebM up to ${MAX_CLIP_TOOL_SECONDS / 60} minutes.`}
            side={
              <div className="lt-lab-fields">
                {task === 'trim' && <TrimFields ids={ids} fields={fields} onFields={onFields} seconds={seconds} />}
                {task === 'reframe' && <ReframeFields ids={ids} fields={fields} onFields={onFields} />}
                {task === 'sound' && (
                  <Cards
                    name={`${ids}-sound`}
                    legend="Sound"
                    value={fields.sound}
                    onChange={(sound) => onFields({ sound })}
                    options={[
                      { id: 'extract', label: 'Extract', summary: 'The sound alone, as an MP3.' },
                      { id: 'remove', label: 'Remove', summary: 'The clip with no sound.' },
                    ]}
                  />
                )}
                {task === 'speed' && <SpeedFields ids={ids} fields={fields} onFields={onFields} seconds={seconds} />}
                {task === 'grade' && <GradeFields ids={ids} fields={fields} onFields={onFields} />}
              </div>
            }
          />
        </div>
      )}
    </section>
  );
}
