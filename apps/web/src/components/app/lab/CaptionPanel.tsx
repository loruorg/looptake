/**
 * Caption: subtitles burned into a clip. Run transcribes the clip with a transcriber that times
 * each word, burns the captions and lists the lines here. Edited lines burn again for nothing.
 *
 * The preview draws the chosen look over the clip as it plays: the line on screen at the playhead
 * with its spoken word lit. Without a clip, or without lines, it plays a sample line.
 */
import { useEffect, useId, useRef, useState } from 'react';
import type { CSSProperties } from 'react';
import { LANGUAGES } from '../../../data/languages';
import type { CaptionLine, CaptionLook, CaptionStyle, FoundTranscript, ToolFields } from '../../../lib/lab';
import {
  CAPTION_STYLES,
  MAX_CAPTION_CHARS,
  TOOL_MAX_SECONDS,
  addLine,
  captionLook,
  checkLines,
  editLine,
  formatTime,
  isHexColour,
  mergeLines,
  parseTime,
  retimeLine,
  splitLine,
  timedWords,
} from '../../../lib/lab';
import { int } from '../format';
import type { SourceFields } from './ToolParts';
import { SourceClip, useWordTick } from './ToolParts';

/** The line every style tile and the empty preview play. */
const SAMPLE = ['Every', 'word', 'lands', 'on', 'time'];

const POSITIONS: readonly { readonly id: CaptionLook['position']; readonly label: string }[] = [
  { id: 'top', label: 'Top' },
  { id: 'middle', label: 'Middle' },
  { id: 'bottom', label: 'Bottom' },
];

const SIZES: readonly { readonly id: CaptionLook['size']; readonly label: string }[] = [
  { id: 's', label: 'Small' },
  { id: 'm', label: 'Medium' },
  { id: 'l', label: 'Large' },
];

/** What the accent colours, by style. */
const ACCENT_ROLE: Record<CaptionStyle, string> = {
  highlight: 'Colours the spoken word.',
  pop: 'Colours the spoken word.',
  bounce: 'Colours the spoken word.',
  typewriter: 'Colours the outline.',
  outline: 'Colours the outline.',
  box: 'Colours the box.',
  glass: 'Tints the panel.',
  gradient: 'Ends the gradient.',
  neon: 'Colours the glow.',
  minimal: 'Colours the shadow.',
};

/** Colours one press away. */
const SWATCHES = ['#ffffff', '#111111', '#ffd400', '#ff4fa3', '#2ee6ff', '#9fe5c2', '#c8b6ff', '#ffc4a3'];

interface Props {
  readonly source: SourceFields;
  readonly onSource: (patch: { sourceUrl?: string; seconds?: string }) => void;
  readonly fields: ToolFields;
  readonly onFields: (patch: Partial<ToolFields>) => void;
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
  /** The newest caption item's transcript in this session, to load into the editor. */
  readonly transcript: FoundTranscript | null;
}

/** One caption drawn in a look. `active` is the spoken word; past it the words are still to come. */
function Caption({
  look,
  words,
  active,
  tile = false,
}: {
  readonly look: CaptionLook;
  readonly words: readonly string[];
  readonly active: number;
  readonly tile?: boolean;
}) {
  return (
    <span
      className="lt-cap"
      data-style={look.style}
      data-position={look.position}
      data-size={look.size}
      data-tile={tile || undefined}
      style={{ '--cap-color': look.color, '--cap-accent': look.accent } as CSSProperties}
      aria-hidden="true"
    >
      <span className="lt-cap-line">
        {words.map((word, index) => (
          <span
            key={index}
            className="lt-cap-word"
            data-state={active < 0 || index < active ? 'past' : index === active ? 'now' : 'next'}
          >
            {word}
          </span>
        ))}
      </span>
    </span>
  );
}

/** The look over the clip: the line at the playhead when there are lines, else a sample. */
function LivePreview({ look, lines, time }: { readonly look: CaptionLook; readonly lines: readonly CaptionLine[]; readonly time: number | null }) {
  const sample = lines.find((line) => line.text.trim() !== '');
  const words = sample ? sample.text.trim().split(/\s+/) : SAMPLE;
  const tick = useWordTick(words.length);
  if (time !== null && lines.length > 0) {
    const line = lines.find((entry) => time >= entry.start && time < entry.end);
    if (!line || line.text.trim() === '') return null;
    const timed = timedWords(line);
    const spoken = timed.findIndex((word) => time < word.end);
    return <Caption look={look} words={timed.map((word) => word.text)} active={spoken < 0 ? timed.length : spoken} />;
  }
  return <Caption look={look} words={words} active={tick} />;
}

/** A time field: typed freely, read on blur or Enter, put back when it does not read. */
function TimeField({ label, value, onCommit }: { readonly label: string; readonly value: number; readonly onCommit: (next: number) => void }) {
  const [typed, setTyped] = useState(formatTime(value));
  useEffect(() => setTyped(formatTime(value)), [value]);
  const commit = () => {
    const read = parseTime(typed);
    if (read === null) setTyped(formatTime(value));
    else if (read !== value) onCommit(read);
  };
  return (
    <input
      className="lt-input lt-lab-input-sm lt-num lt-tool-time"
      aria-label={label}
      inputMode="decimal"
      value={typed}
      onChange={(event) => setTyped(event.target.value)}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.key === 'Enter') commit();
      }}
    />
  );
}

/** The editor: one row per line, with its times, its words, and split, merge and remove. */
function Lines({
  ids,
  lines,
  clip,
  onLines,
  transcript,
  loaded,
  onLoad,
}: {
  readonly ids: string;
  readonly lines: readonly CaptionLine[];
  readonly clip: number | undefined;
  readonly onLines: (next: CaptionLine[]) => void;
  readonly transcript: FoundTranscript | null;
  readonly loaded: boolean;
  readonly onLoad: () => void;
}) {
  /** The word the caret was before in each line, so Split cuts there. */
  const carets = useRef<Record<number, number>>({});
  const problem = checkLines(lines, clip);

  function caret(index: number, target: HTMLInputElement) {
    const before = target.value.slice(0, target.selectionStart ?? target.value.length).trim();
    carets.current[index] = before === '' ? 0 : before.split(/\s+/).length;
  }

  return (
    <section className="lt-tool-lines lt-lab-wide" aria-labelledby={`${ids}-lines`}>
      <div className="lt-tool-lines-head">
        <h3 id={`${ids}-lines`} className="lt-lab-subhead">
          Lines {lines.length > 0 && <span className="lt-num lt-faint">{int(lines.length)}</span>}
        </h3>
        <div className="lt-cluster">
          {transcript && !loaded && (
            <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={onLoad}>
              Load {int(transcript.transcript.lines.length)} lines from the last run
            </button>
          )}
          <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => onLines(addLine(lines, clip))}>
            Add a line
          </button>
          {lines.length > 0 && (
            <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => onLines([])}>
              Clear the lines
            </button>
          )}
        </div>
      </div>

      {lines.length === 0 ? (
        <p className="lt-tool-empty lt-dim">
          Run transcribes the clip, burns the captions and lists the lines here. Fix a word or a time, then
          Run again: burning edited lines is free.
        </p>
      ) : (
        <ol className="lt-tool-line-list">
          {lines.map((line, index) => {
            const n = index + 1;
            return (
              <li key={index} className="lt-tool-line" data-bad={problem?.index === index || undefined}>
                <span className="lt-tool-line-n lt-num lt-faint">{n}</span>
                <TimeField label={`Line ${n} start`} value={line.start} onCommit={(start) => onLines(retimeLine(lines, index, { start }))} />
                <TimeField label={`Line ${n} end`} value={line.end} onCommit={(end) => onLines(retimeLine(lines, index, { end }))} />
                <input
                  className="lt-input lt-lab-input-sm lt-tool-line-text"
                  aria-label={`Line ${n} text`}
                  maxLength={MAX_CAPTION_CHARS}
                  value={line.text}
                  onChange={(event) => {
                    caret(index, event.target);
                    onLines(editLine(lines, index, event.target.value));
                  }}
                  onSelect={(event) => caret(index, event.currentTarget)}
                />
                <span className="lt-tool-line-actions">
                  <button
                    type="button"
                    className="lt-btn lt-btn-ghost lt-btn-sm"
                    aria-label={`Split line ${n} at the cursor`}
                    title="Split at the cursor"
                    disabled={line.text.trim().split(/\s+/).length < 2}
                    onClick={() => onLines(splitLine(lines, index, carets.current[index] || undefined))}
                  >
                    Split
                  </button>
                  <button
                    type="button"
                    className="lt-btn lt-btn-ghost lt-btn-sm"
                    aria-label={`Merge line ${n} with line ${n + 1}`}
                    title="Merge with the next line"
                    disabled={index === lines.length - 1}
                    onClick={() => onLines(mergeLines(lines, index))}
                  >
                    Merge
                  </button>
                  <button
                    type="button"
                    className="lt-btn lt-btn-ghost lt-btn-sm lt-tool-line-x"
                    aria-label={`Remove line ${n}`}
                    title="Remove"
                    onClick={() => onLines(lines.filter((_, place) => place !== index))}
                  >
                    ×
                  </button>
                </span>
              </li>
            );
          })}
        </ol>
      )}

      {problem ? (
        <p className="lt-field-msg" role="alert">
          {problem.message}
        </p>
      ) : (
        lines.length > 0 && <p className="lt-field-hint lt-faint">Run burns these lines as written. Nothing is charged.</p>
      )}
    </section>
  );
}

/** A colour: the picker, its hex, and the swatches. */
function ColourField({
  id,
  label,
  hint,
  value,
  onChange,
}: {
  readonly id: string;
  readonly label: string;
  readonly hint: string;
  readonly value: string;
  readonly onChange: (next: string) => void;
}) {
  return (
    <div className="lt-field">
      <label htmlFor={id}>{label}</label>
      <div className="lt-tool-colour">
        <input id={id} type="color" value={isHexColour(value) ? value : '#ffffff'} aria-describedby={`${id}-hint`} onChange={(event) => onChange(event.target.value)} />
        <span className="lt-mono lt-label">{value}</span>
      </div>
      <div className="lt-tool-swatches" role="group" aria-label={`${label} swatches`}>
        {SWATCHES.map((swatch) => (
          <button
            key={swatch}
            type="button"
            className="lt-tool-swatch"
            aria-pressed={swatch === value.toLowerCase()}
            aria-label={swatch}
            style={{ '--lt-swatch': swatch } as CSSProperties}
            onClick={() => onChange(swatch)}
          />
        ))}
      </div>
      <p className="lt-field-hint lt-faint" id={`${id}-hint`}>
        {hint}
      </p>
    </div>
  );
}

export default function CaptionPanel({ source, onSource, fields, onFields, transcript, workspaceId }: Props) {
  const ids = useId();
  const tick = useWordTick(SAMPLE.length);
  const look = fields.look;
  const clip = Number.parseInt(source.seconds, 10);
  const clipSeconds = Number.isFinite(clip) && clip > 0 ? clip : undefined;
  const sourceUrl = source.url.trim();
  const ours = transcript !== null && (transcript.source === null || transcript.source === sourceUrl);

  // A transcript that arrives for this clip fills an empty editor once.
  useEffect(() => {
    if (!transcript || !ours || fields.lines.length > 0 || fields.linesFrom === transcript.itemId) return;
    onFields({ lines: transcript.transcript.lines, linesFrom: transcript.itemId });
    // Once per item: the editor is the person's after that.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [transcript?.itemId, ours]);

  const setLook = (patch: Partial<CaptionLook>) => onFields({ look: { ...look, ...patch } });

  return (
    <div className="lt-tool" data-tool="caption">
      <ol className="lt-tool-steps" aria-label="How Caption works">
        <li>
          <span className="lt-tool-step-n">1</span> Run transcribes the clip and burns the captions.
        </li>
        <li>
          <span className="lt-tool-step-n">2</span> Fix any word or time in the lines.
        </li>
        <li>
          <span className="lt-tool-step-n">3</span> Run again. Burning edited lines is free.
        </li>
      </ol>

      <SourceClip
        id={ids}
        source={source}
        workspaceId={workspaceId}
        max={TOOL_MAX_SECONDS.caption}
        onSource={onSource}
        hint="An MP4, MOV or WebM with speech. A take from Compare works too."
        overlay={(time) => <LivePreview look={look} lines={fields.lines} time={time} />}
        side={
          <>
            <fieldset className="lt-field">
              <legend>Position</legend>
              <div className="lt-lab-chips">
                {POSITIONS.map((entry) => (
                  <label key={entry.id} className="lt-lab-chip" data-on={look.position === entry.id}>
                    <input type="radio" name={`${ids}-position`} checked={look.position === entry.id} onChange={() => setLook({ position: entry.id })} />
                    {entry.label}
                  </label>
                ))}
              </div>
            </fieldset>
            <fieldset className="lt-field">
              <legend>Size</legend>
              <div className="lt-lab-chips">
                {SIZES.map((entry) => (
                  <label key={entry.id} className="lt-lab-chip" data-on={look.size === entry.id}>
                    <input type="radio" name={`${ids}-size`} checked={look.size === entry.id} onChange={() => setLook({ size: entry.id })} />
                    {entry.label}
                  </label>
                ))}
              </div>
            </fieldset>
            <ColourField id={`${ids}-color`} label="Text colour" hint="The letters." value={look.color} onChange={(color) => setLook({ color })} />
            <ColourField id={`${ids}-accent`} label="Accent" hint={ACCENT_ROLE[look.style]} value={look.accent} onChange={(accent) => setLook({ accent })} />
            <div className="lt-field">
              <label htmlFor={`${ids}-language`}>Spoken language</label>
              <select id={`${ids}-language`} className="lt-select" value={fields.language} onChange={(event) => onFields({ language: event.target.value })}>
                <option value="">Detect it</option>
                {LANGUAGES.map((language) => (
                  <option key={language.tag} value={language.tag}>
                    {language.name}
                  </option>
                ))}
              </select>
            </div>
          </>
        }
      />

      <fieldset className="lt-tool-styles lt-lab-wide">
        <legend className="lt-lab-subhead">Style</legend>
        <div className="lt-tool-style-grid">
          {CAPTION_STYLES.map((style) => (
            <label key={style.id} className="lt-tool-style" data-on={look.style === style.id} title={style.summary}>
              <input
                type="radio"
                name={`${ids}-style`}
                checked={look.style === style.id}
                onChange={() => onFields({ look: { ...captionLook(style.id), position: look.position, size: look.size } })}
              />
              <span className="lt-tool-style-stage">
                <Caption look={{ ...captionLook(style.id), position: 'middle', size: 'm' }} words={SAMPLE} active={tick} tile />
              </span>
              <span className="lt-tool-style-name">{style.name}</span>
            </label>
          ))}
        </div>
        <p className="lt-field-hint lt-faint">
          {CAPTION_STYLES.find((style) => style.id === look.style)?.summary} A style starts at its own colours.
        </p>
      </fieldset>

      <Lines
        ids={ids}
        lines={fields.lines}
        clip={clipSeconds}
        onLines={(lines) => onFields({ lines })}
        transcript={ours ? transcript : null}
        loaded={transcript !== null && fields.linesFrom === transcript.itemId && fields.lines.length > 0}
        onLoad={() => transcript && onFields({ lines: transcript.transcript.lines, linesFrom: transcript.itemId })}
      />
    </div>
  );
}
