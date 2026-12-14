/**
 * The audio a face speaks, for lip re-sync and the product avatar: an audio file (an upload or a
 * link), a speech take the Lab already shows, or a script that a speech model voices first.
 */
import type { SpeechTake, SpokenAudio as Audio, AudioSource } from '../../../lib/lips';
import { MAX_LIPS_SECONDS, MAX_SCRIPT_CHARS, VOICE_MODELS, pickTake, spokenSeconds } from '../../../lib/lips';
import { rate } from '../../../lib/catalog';
import { formatCost } from '../../../lib/cost';
import { voiceFor } from '../../../lib/director';
import { SecondsField, UrlField } from './EditPanel';
import { MODELS_BY_ID, displayable } from './shared';

const SOURCES: readonly { readonly id: AudioSource; readonly label: string; readonly summary: string }[] = [
  { id: 'file', label: 'Audio file', summary: 'An upload or a link.' },
  { id: 'take', label: 'Speech take', summary: 'A take from Audio in this Lab.' },
  { id: 'script', label: 'Script', summary: 'Voiced first by a speech model.' },
];

interface Props {
  readonly id: string;
  readonly legend: string;
  readonly audio: Audio;
  readonly onAudio: (next: Audio) => void;
  /** Speech takes from this session and the first page of history. */
  readonly takes: readonly SpeechTake[];
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
}

export default function SpokenAudio({ id, legend, audio, onAudio, takes, workspaceId }: Props) {
  const patch = (next: Partial<Audio>) => onAudio({ ...audio, ...next });
  const model = MODELS_BY_ID.get(audio.speechModel) ?? null;
  const voices = model?.voices ?? [];
  const spoken = spokenSeconds(audio.script);
  const picked = takes.find((take) => take.url === audio.url.trim()) ?? null;

  return (
    <fieldset className="lt-field lt-lab-wide lt-lips-audio">
      <legend>{legend}</legend>
      <div className="lt-lab-chips">
        {SOURCES.map((entry) => (
          <label key={entry.id} className="lt-lab-chip" data-on={audio.source === entry.id} title={entry.summary}>
            <input
              type="radio"
              name={`${id}-source`}
              checked={audio.source === entry.id}
              onChange={() => patch({ source: entry.id })}
            />
            {entry.label}
          </label>
        ))}
      </div>

      {audio.source === 'file' && (
        <>
          <UrlField
            id={`${id}-url`}
            label="Audio"
            hint="An MP3, WAV or M4A of one voice."
            value={audio.url}
            onChange={(url) => patch({ url })}
            upload={{ accept: ['audio'], workspaceId, onSeconds: (seconds) => patch({ seconds: String(seconds) }) }}
          />
          <SecondsField
            id={`${id}-seconds`}
            label="Audio length"
            hint={`Seconds, 1 to ${MAX_LIPS_SECONDS}. Read from an upload. The price follows it.`}
            value={audio.seconds}
            onChange={(seconds) => patch({ seconds })}
          />
        </>
      )}

      {audio.source === 'take' &&
        (takes.length === 0 ? (
          <p className="lt-field-hint lt-faint">
            No speech takes yet. Make one in Audio, then pick it here.
          </p>
        ) : (
          <>
            <ul className="lt-lips-takes" aria-label="Speech takes">
              {takes.map((take) => {
                const on = picked?.url === take.url;
                return (
                  <li key={take.url}>
                    <label className="lt-lips-take" data-on={on}>
                      <input type="radio" name={`${id}-take`} checked={on} onChange={() => onAudio(pickTake(audio, take))} />
                      <span className="lt-lips-take-text">{take.label}</span>
                      <span className="lt-faint lt-label">
                        {MODELS_BY_ID.get(take.model)?.name ?? take.model}
                        {take.seconds !== null && (
                          <>
                            {' · '}
                            <span className="lt-num">{take.seconds} s</span>
                          </>
                        )}
                      </span>
                    </label>
                  </li>
                );
              })}
            </ul>
            {picked && displayable(picked.url) && (
              <audio className="lt-lips-player" src={picked.url} controls preload="none" aria-label="The picked take" />
            )}
            {picked && picked.seconds === null && (
              <SecondsField
                id={`${id}-take-seconds`}
                label="Take length"
                hint={`Seconds, 1 to ${MAX_LIPS_SECONDS}. The price follows it.`}
                value={audio.seconds}
                onChange={(seconds) => patch({ seconds })}
              />
            )}
          </>
        ))}

      {audio.source === 'script' && (
        <>
          <div className="lt-field">
            <label htmlFor={`${id}-script`}>Script</label>
            <textarea
              id={`${id}-script`}
              className="lt-input lt-lab-textarea"
              rows={3}
              maxLength={MAX_SCRIPT_CHARS}
              placeholder="Two weeks with this serum and my skin has never looked better."
              value={audio.script}
              aria-describedby={`${id}-script-hint`}
              onChange={(event) => patch({ script: event.target.value })}
            />
            <p className="lt-field-hint lt-faint" id={`${id}-script-hint`}>
              {spoken === null
                ? 'The speech model reads it first. The lips follow that audio.'
                : `About ${spoken} s to say. The length and price are estimates until the audio exists.`}
            </p>
          </div>
          <div className="lt-lips-voice">
            <div className="lt-field">
              <label htmlFor={`${id}-model`}>Voice model</label>
              <select
                id={`${id}-model`}
                className="lt-select"
                value={audio.speechModel}
                onChange={(event) => patch({ speechModel: event.target.value, voice: '' })}
              >
                {VOICE_MODELS.map((entry) => (
                  <option key={entry.id} value={entry.id}>
                    {entry.name} · {formatCost(rate(entry, '*'))} / 1K chars
                  </option>
                ))}
              </select>
            </div>
            <div className="lt-field">
              <label htmlFor={`${id}-voice`}>Voice</label>
              <select
                id={`${id}-voice`}
                className="lt-select"
                value={model ? (voiceFor(model, { voice: audio.voice === '' ? undefined : audio.voice }) ?? '') : ''}
                disabled={voices.length === 0}
                onChange={(event) => patch({ voice: event.target.value })}
              >
                {voices.map((voice) => (
                  <option key={voice} value={voice}>
                    {voice}
                  </option>
                ))}
              </select>
            </div>
          </div>
        </>
      )}
    </fieldset>
  );
}
