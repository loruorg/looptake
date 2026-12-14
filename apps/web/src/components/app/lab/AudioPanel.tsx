/**
 * "Audio": text to speech, voice change and music. Speech and voice change compare up to six
 * speech models, each in a voice of its own, so voices can be heard side by side; a recording to
 * clone replaces the stock voices. Music compares the music models on one prompt.
 */
import { useId } from 'react';
import type { CatalogModel } from '../../../lib/catalog';
import { speechCharacters, voiceFor } from '../../../lib/director';
import type { Reference } from '../../../lib/lab';
import Dropzone from '../Dropzone';
import { int } from '../format';
import { MAX_SOURCE_SECONDS, SecondsField, UrlField } from './EditPanel';
import { Toggle } from './Settings';
import type { AudioTask } from './shared';
import { isHttpsUrl, localKey, modelsOf } from './shared';

/** One line of a dialogue. */
export interface SpeakerLine {
  key: string;
  speaker: 'A' | 'B';
  text: string;
}

export interface AudioFields {
  /** Speech: the text to speak. */
  text: string;
  /** Speech and voice change: tone, pace, emotion. */
  instructions: string;
  /** Speech and voice change: a recording of one speaker to clone. Empty for stock voices. */
  cloneUrl: string;
  /** A stock voice per model id. A model not listed here speaks in its first voice. */
  voices: Record<string, string>;
  /** Speech in speaker turns. */
  dialogue: boolean;
  lines: SpeakerLine[];
  /** Voice change: the recording or clip to speak again, and its length in seconds. */
  sourceUrl: string;
  sourceSeconds: string;
  musicPrompt: string;
  style: string;
  bpm: string;
  key: string;
  /** Music: the track length in seconds. Empty for each model's own. */
  musicSeconds: string;
}

export function emptyAudio(): AudioFields {
  return {
    text: '',
    instructions: '',
    cloneUrl: '',
    voices: {},
    dialogue: false,
    lines: [
      { key: localKey('line'), speaker: 'A', text: '' },
      { key: localKey('line'), speaker: 'B', text: '' },
    ],
    sourceUrl: '',
    sourceSeconds: '',
    musicPrompt: '',
    style: '',
    bpm: '',
    key: '',
    musicSeconds: '',
  };
}

/** The name each speaker goes by in the request. */
export const SPEAKER_NAMES: Record<SpeakerLine['speaker'], string> = { A: 'Speaker A', B: 'Speaker B' };

/** The API takes 2 to 40 turns. */
export const MIN_LINES = 2;
export const MAX_LINES = 40;

/** The longest delivery note the API takes. */
export const MAX_INSTRUCTIONS = 500;

/** The lines of a dialogue that have words, trimmed. */
export function spokenLines(lines: readonly SpeakerLine[]): { speaker: string; text: string }[] {
  return lines
    .map((line) => ({ speaker: SPEAKER_NAMES[line.speaker], text: line.text.trim() }))
    .filter((line) => line.text !== '');
}

/** "Kokoro 82M", "Kokoro 82M and Eleven v4", "A, B and C". */
function names(models: readonly CatalogModel[]): string {
  const list = models.map((model) => model.name);
  if (list.length <= 1) return list.join('');
  return `${list.slice(0, -1).join(', ')} and ${list[list.length - 1]}`;
}

const TASKS: readonly { readonly id: AudioTask; readonly label: string; readonly summary: string }[] = [
  { id: 'speech', label: 'Speech', summary: 'Text read aloud, in a stock voice or a cloned one.' },
  { id: 'voice', label: 'Voice change', summary: 'A recording or clip spoken again in another voice.' },
  { id: 'music', label: 'Music', summary: 'A track from a description of its genre and mood.' },
];

/** The first multi-speaker model the picker lists, named when none is chosen. */
const DIALOGUE_MODEL = modelsOf('speech').find((model) => model.multiSpeaker) ?? null;

interface Props {
  readonly task: AudioTask;
  readonly onTask: (task: AudioTask) => void;
  readonly fields: AudioFields;
  readonly onFields: (patch: Partial<AudioFields>) => void;
  /** The models chosen for the run: a voice each, and who reads the instructions. */
  readonly chosen: readonly CatalogModel[];
  /** Saved voice references, offered as the recording to clone. */
  readonly savedVoices: readonly Reference[];
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
}

function Voices({
  ids,
  fields,
  onFields,
  chosen,
  savedVoices,
  workspaceId,
  dialogue,
}: Omit<Props, 'task' | 'onTask'> & { readonly ids: string; readonly dialogue: boolean }) {
  const cloning = isHttpsUrl(fields.cloneUrl);
  const saved = savedVoices.filter((voice) => voice.audioUrl);

  return (
    <>
      {!cloning && !dialogue && chosen.length > 0 && (
        <fieldset className="lt-field lt-lab-wide">
          <legend>Voice per model</legend>
          <ul className="lt-lab-voices">
            {chosen.map((model) => {
              const listed = model.voices ?? [];
              const id = `${ids}-voice-${model.id}`;
              return (
                <li key={model.id} className="lt-lab-voice">
                  <label htmlFor={id} className="lt-lab-voice-model">
                    {model.name}
                  </label>
                  {listed.length > 0 ? (
                    <select
                      id={id}
                      className="lt-select lt-lab-input-sm"
                      value={voiceFor(model, { voices: fields.voices }) ?? ''}
                      onChange={(event) => onFields({ voices: { ...fields.voices, [model.id]: event.target.value } })}
                    >
                      {listed.map((voice) => (
                        <option key={voice} value={voice}>
                          {voice}
                        </option>
                      ))}
                    </select>
                  ) : (
                    <span id={id} className="lt-faint lt-label">
                      Model default
                    </span>
                  )}
                </li>
              );
            })}
          </ul>
        </fieldset>
      )}

      <div className="lt-field lt-lab-wide">
        <label htmlFor={`${ids}-clone`}>
          Recording to clone <span className="lt-faint">optional</span>
        </label>
        {saved.length > 0 && (
          <select
            className="lt-select"
            aria-label="A saved voice"
            value={saved.some((voice) => voice.audioUrl === fields.cloneUrl) ? fields.cloneUrl : ''}
            onChange={(event) => onFields({ cloneUrl: event.target.value })}
          >
            <option value="">A link below, or the stock voices above</option>
            {saved.map((voice) => (
              <option key={voice.id} value={voice.audioUrl ?? ''}>
                {voice.label}
              </option>
            ))}
          </select>
        )}
        <Dropzone
          compact
          accept={['audio']}
          workspaceId={workspaceId}
          onUploaded={(asset) => {
            if (asset.url !== null) onFields({ cloneUrl: asset.url });
          }}
        />
        <input
          id={`${ids}-clone`}
          className="lt-input lt-lab-input-sm"
          type="url"
          inputMode="url"
          placeholder="Or paste an https:// link"
          value={fields.cloneUrl}
          aria-invalid={fields.cloneUrl.trim() !== '' && !cloning ? true : undefined}
          aria-describedby={`${ids}-clone-hint`}
          onChange={(event) => onFields({ cloneUrl: event.target.value })}
        />
        <p
          className={fields.cloneUrl.trim() !== '' && !cloning ? 'lt-field-msg' : 'lt-field-hint lt-faint'}
          id={`${ids}-clone-hint`}
        >
          {fields.cloneUrl.trim() !== '' && !cloning
            ? 'Use a full https:// link Looptake can fetch.'
            : cloning
              ? 'Every model speaks in the cloned voice. Models that cannot clone are left out.'
              : '10 to 30 seconds of one speaker. Saved voices live in Cast & Sets.'}
        </p>
      </div>
    </>
  );
}

function Instructions({
  ids,
  fields,
  onFields,
  chosen,
}: Pick<Props, 'fields' | 'onFields' | 'chosen'> & { readonly ids: string }) {
  const ignoring = chosen.filter((model) => !model.params.includes('instructions'));
  const note =
    chosen.length === 0
      ? 'Tone, pace and emotion, for the models that read them.'
      : ignoring.length === 0
        ? 'Every chosen model reads them.'
        : ignoring.length === chosen.length
          ? 'No chosen model reads them.'
          : `${names(ignoring)} ${ignoring.length === 1 ? 'ignores' : 'ignore'} them.`;
  return (
    <div className="lt-field lt-lab-wide">
      <label htmlFor={`${ids}-instructions`}>
        Delivery <span className="lt-faint">optional</span>
      </label>
      <input
        id={`${ids}-instructions`}
        className="lt-input"
        maxLength={MAX_INSTRUCTIONS}
        placeholder="Warm and unhurried, a smile in the voice"
        value={fields.instructions}
        aria-describedby={`${ids}-instructions-hint`}
        onChange={(event) => onFields({ instructions: event.target.value })}
      />
      <p className="lt-field-hint lt-faint" id={`${ids}-instructions-hint`}>
        {note}
      </p>
    </div>
  );
}

function Dialogue({ ids, fields, onFields }: Pick<Props, 'fields' | 'onFields'> & { readonly ids: string }) {
  const update = (key: string, patch: Partial<SpeakerLine>) =>
    onFields({ lines: fields.lines.map((line) => (line.key === key ? { ...line, ...patch } : line)) });
  const last = fields.lines[fields.lines.length - 1];
  return (
    <fieldset className="lt-field lt-lab-wide">
      <legend>Lines</legend>
      <ol className="lt-lab-lines">
        {fields.lines.map((line, index) => (
          <li key={line.key} className="lt-lab-line">
            <select
              className="lt-select lt-lab-input-sm"
              aria-label={`Speaker of line ${index + 1}`}
              value={line.speaker}
              onChange={(event) => update(line.key, { speaker: event.target.value === 'B' ? 'B' : 'A' })}
            >
              <option value="A">{SPEAKER_NAMES.A}</option>
              <option value="B">{SPEAKER_NAMES.B}</option>
            </select>
            <input
              className="lt-input lt-lab-input-sm"
              aria-label={`Line ${index + 1}`}
              maxLength={2000}
              placeholder={line.speaker === 'A' ? 'Did you pack the charger?' : 'Which one? We have four.'}
              value={line.text}
              onChange={(event) => update(line.key, { text: event.target.value })}
            />
            <button
              type="button"
              className="lt-btn lt-btn-ghost lt-btn-sm"
              aria-label={`Remove line ${index + 1}`}
              aria-disabled={fields.lines.length <= MIN_LINES}
              onClick={() => {
                if (fields.lines.length > MIN_LINES) onFields({ lines: fields.lines.filter((entry) => entry.key !== line.key) });
              }}
            >
              Remove
            </button>
          </li>
        ))}
      </ol>
      {fields.lines.length < MAX_LINES && (
        <button
          type="button"
          className="lt-btn lt-btn-ghost lt-btn-sm lt-lab-add"
          onClick={() =>
            onFields({
              lines: [...fields.lines, { key: localKey('line'), speaker: last?.speaker === 'A' ? 'B' : 'A', text: '' }],
            })
          }
        >
          Add a line
        </button>
      )}
      <p className="lt-field-hint lt-faint">Each speaker takes the model’s stock voices in order.</p>
    </fieldset>
  );
}

export default function AudioPanel({ task, onTask, fields, onFields, chosen, savedVoices, workspaceId }: Props) {
  const ids = useId();
  const characters = speechCharacters({ prompt: fields.text.trim(), instructions: fields.instructions.trim() });
  const canTurns = chosen.some((model) => model.multiSpeaker);
  const fixed = chosen.filter((model) => model.durations.length === 1);
  const free = chosen.some((model) => model.durations.length !== 1);

  return (
    <section className="lt-panel lt-lab-panel" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Audio</h2>
      </div>

      <fieldset className="lt-lab-tasks">
        <legend className="lt-sr-only">Audio</legend>
        {TASKS.map((entry) => (
          <label key={entry.id} className="lt-lab-task" data-on={task === entry.id}>
            <input type="radio" name={`${ids}-task`} checked={task === entry.id} onChange={() => onTask(entry.id)} />
            <span className="lt-lab-task-name">{entry.label}</span>
            <span className="lt-lab-task-summary lt-dim">{entry.summary}</span>
          </label>
        ))}
      </fieldset>

      <div className="lt-lab-fields">
        {task === 'speech' && (canTurns || fields.dialogue) && (
          <div className="lt-lab-wide">
            <Toggle
              id={`${ids}-dialogue`}
              label="Dialogue in turns"
              hint="Two speakers, each in a voice of their own. Models that voice one speaker are left out."
              checked={fields.dialogue}
              onChange={(dialogue) => onFields({ dialogue })}
            />
          </div>
        )}

        {task === 'speech' && !fields.dialogue && (
          <div className="lt-field lt-lab-wide">
            <label htmlFor={`${ids}-text`}>Text</label>
            <textarea
              id={`${ids}-text`}
              className="lt-input lt-lab-textarea"
              rows={5}
              maxLength={8000}
              placeholder="This bottle keeps ice for 24 hours. I left it in a hot car all afternoon, and it still rattled."
              value={fields.text}
              aria-describedby={`${ids}-text-hint`}
              onChange={(event) => onFields({ text: event.target.value })}
            />
            <p className="lt-field-hint lt-faint" id={`${ids}-text-hint`}>
              {characters === 0
                ? canTurns || DIALOGUE_MODEL === null
                  ? 'Priced per 1,000 characters, delivery notes included.'
                  : `Priced per 1,000 characters. For dialogue in turns, pick a multi-speaker model such as ${DIALOGUE_MODEL.name}.`
                : `${int(characters)} characters, delivery notes included. Priced per 1,000.`}
            </p>
          </div>
        )}

        {task === 'speech' && fields.dialogue && <Dialogue ids={ids} fields={fields} onFields={onFields} />}

        {task === 'voice' && (
          <>
            <UrlField
              id={`${ids}-source`}
              label="Source recording or clip"
              hint="An MP3, WAV or M4A recording, or an MP4, MOV or WebM clip. A clip comes back with its voice replaced."
              value={fields.sourceUrl}
              onChange={(sourceUrl) => onFields({ sourceUrl })}
              upload={{
                accept: ['audio', 'video'],
                workspaceId,
                onSeconds: (seconds) => onFields({ sourceSeconds: String(seconds) }),
              }}
            />
            <SecondsField
              id={`${ids}-source-seconds`}
              label="Source length"
              hint={`Seconds, 1 to ${MAX_SOURCE_SECONDS}. The price is per second of source.`}
              value={fields.sourceSeconds}
              onChange={(sourceSeconds) => onFields({ sourceSeconds })}
            />
          </>
        )}

        {(task === 'speech' || task === 'voice') && (
          <>
            <Instructions ids={ids} fields={fields} onFields={onFields} chosen={chosen} />
            <Voices
              ids={ids}
              fields={fields}
              onFields={onFields}
              chosen={chosen}
              savedVoices={savedVoices}
              workspaceId={workspaceId}
              dialogue={task === 'speech' && fields.dialogue}
            />
          </>
        )}

        {task === 'music' && (
          <>
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-music`}>Track</label>
              <textarea
                id={`${ids}-music`}
                className="lt-input lt-lab-textarea"
                rows={3}
                maxLength={2000}
                placeholder="A calm track for a product demo that lifts in the last ten seconds"
                value={fields.musicPrompt}
                onChange={(event) => onFields({ musicPrompt: event.target.value })}
              />
            </div>
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-style`}>
                Style <span className="lt-faint">optional</span>
              </label>
              <input
                id={`${ids}-style`}
                className="lt-input"
                maxLength={200}
                placeholder="lo-fi hip hop, warm Rhodes, vinyl crackle"
                value={fields.style}
                onChange={(event) => onFields({ style: event.target.value })}
              />
            </div>
            <div className="lt-field">
              <label htmlFor={`${ids}-bpm`}>
                BPM <span className="lt-faint">optional</span>
              </label>
              <input
                id={`${ids}-bpm`}
                className="lt-input lt-num"
                inputMode="numeric"
                placeholder="90"
                value={fields.bpm}
                aria-describedby={`${ids}-bpm-hint`}
                onChange={(event) => onFields({ bpm: event.target.value.replace(/[^\d]/g, '').slice(0, 3) })}
              />
              <p className="lt-field-hint lt-faint" id={`${ids}-bpm-hint`}>
                40 to 240.
              </p>
            </div>
            <div className="lt-field">
              <label htmlFor={`${ids}-key`}>
                Key <span className="lt-faint">optional</span>
              </label>
              <input
                id={`${ids}-key`}
                className="lt-input"
                maxLength={20}
                placeholder="A minor"
                value={fields.key}
                onChange={(event) => onFields({ key: event.target.value })}
              />
            </div>
            {free && (
              <SecondsField
                id={`${ids}-music-seconds`}
                label={
                  <>
                    Length <span className="lt-faint">optional</span>
                  </>
                }
                hint={
                  fixed.length > 0
                    ? `Seconds. ${names(fixed)} ${fixed.length === 1 ? 'makes' : 'make'} ${fixed[0].durations[0]} s only.`
                    : 'Seconds. Empty for the model’s own length.'
                }
                value={fields.musicSeconds}
                onChange={(musicSeconds) => onFields({ musicSeconds })}
              />
            )}
            {!free && fixed.length > 0 && (
              <p className="lt-field-hint lt-faint lt-lab-wide">
                {names(fixed)} {fixed.length === 1 ? 'makes' : 'make'} {fixed[0].durations[0]} s tracks.
              </p>
            )}
          </>
        )}
      </div>
    </section>
  );
}
