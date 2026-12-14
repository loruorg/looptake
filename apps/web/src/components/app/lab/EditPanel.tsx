/**
 * "Edit a clip": restyle or swap with the edit models, upscale with the upscale model, caption,
 * remix or face swap a clip, dub a clip or a recording with one speech model, re-sync a clip's lips
 * to new audio, a talking photo from a script, or a portrait lip-synced to a recording. Each takes a
 * file that exists and the words that change it. Caption, remix, face swap and re-sync draw their
 * own fields, passed in as children.
 */
import { useId } from 'react';
import type { ReactNode } from 'react';
import { LANGUAGES } from '../../../data/languages';
import type { CatalogModel } from '../../../lib/catalog';
import { formatUsd } from '../../../lib/catalog';
import { resyncUsd } from '../../../lib/director';
import { clipLength } from '../../../lib/lab';
import { MAX_LIPS_SECONDS } from '../../../lib/lips';
import type { UploadKind } from '../../../lib/uploads';
import Dropzone from '../Dropzone';
import type { EditTask } from './shared';
import { FACESWAP_LIVE, isHttpsUrl, isVideoUrl, languageName } from './shared';
import { Toggle } from './Settings';

export interface EditFields {
  sourceUrl: string;
  instruction: string;
  /** Seconds of the source clip, or of the speech for a talking photo. The price is per second. */
  seconds: string;
  photoUrl: string;
  script: string;
  /** Dub: target language tags, in the order the items are made. */
  languages: string[];
  /** Dub: speak in the original speaker's voice, when the model clones. */
  cloneVoice: boolean;
  /** Dub: a stock voice. Empty for the model's default. */
  dubVoice: string;
  /** Dub: burn subtitles into a clip. */
  subtitles: boolean;
  /** Dub: re-sync the lips of a one-speaker clip to each language. */
  resyncLips: boolean;
  /** Lip-sync: the recording the portrait speaks. */
  audioUrl: string;
  /** Lip-sync: the recording's length in seconds. The clip is as long. */
  audioSeconds: string;
  /** Lip-sync: how the portrait moves. Optional. */
  direction: string;
}

export const EMPTY_EDIT: EditFields = {
  sourceUrl: '',
  instruction: '',
  seconds: '8',
  photoUrl: '',
  script: '',
  languages: [],
  cloneVoice: true,
  dubVoice: '',
  subtitles: false,
  resyncLips: false,
  audioUrl: '',
  audioSeconds: '',
  direction: '',
};

/** The most target languages one dub takes. */
export const MAX_DUB_LANGUAGES = 6;

/** The longest source a voice change or dub takes, in seconds. */
export const MAX_SOURCE_SECONDS = 300;

/** The longest recording a lip-sync takes, in seconds. */
export const MAX_LIPSYNC_SECONDS = 120;

/** Words a person speaks per second, near enough for a price. */
const WORDS_PER_SECOND = 2.6;

/** The seconds a script takes to say, rounded up. Null for an empty script. */
export function speechSeconds(script: string): number | null {
  const words = script.trim().split(/\s+/).filter(Boolean).length;
  return words === 0 ? null : Math.max(1, Math.ceil(words / WORDS_PER_SECOND));
}

/** Clip tasks first, then the two that start from a portrait. Face swap shows when a model does it. */
const TASKS: readonly { readonly id: EditTask; readonly label: string; readonly summary: string }[] = [
  { id: 'restyle', label: 'Restyle or swap', summary: 'Change the look of a clip, or swap a person or object in it.' },
  { id: 'upscale', label: 'Upscale', summary: 'Raise a clip’s resolution and sharpen it.' },
  { id: 'caption', label: 'Caption', summary: 'Subtitles you can edit, burned into the clip.' },
  { id: 'remix', label: 'Remix', summary: 'A character from a picture moves like the clip, or a thing in it is swapped.' },
  ...(FACESWAP_LIVE
    ? [{ id: 'faceswap' as const, label: 'Face swap', summary: 'Put the face from a picture on the person in a clip.' }]
    : []),
  { id: 'dub', label: 'Language swap', summary: 'Speak a clip or a recording in up to six other languages.' },
  { id: 'resync', label: 'Lip re-sync', summary: 'Give a clip new audio. The face is re-animated from one frame.' },
  { id: 'avatar', label: 'Talking photo', summary: 'Animate a portrait so it speaks your script.' },
  { id: 'lipsync', label: 'Lipsync', summary: 'Animate a portrait so it speaks a recording you have.' },
];

interface Props {
  readonly task: EditTask;
  readonly onTask: (task: EditTask) => void;
  readonly fields: EditFields;
  readonly onFields: (patch: Partial<EditFields>) => void;
  /** The dub's speech model, for its voices and whether it clones. */
  readonly dubModel: CatalogModel | null;
  /** The fields of a task this panel does not draw: caption, remix, face swap. */
  readonly children?: ReactNode;
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
}

/** How long a file's metadata may take to read before the length is left to the asset. */
const METADATA_TIMEOUT_MS = 5_000;

/** The length of a video or audio file in seconds, read by the browser, or null. */
function mediaSeconds(file: File): Promise<number | null> {
  return new Promise((resolve) => {
    const element = document.createElement(file.type.startsWith('audio/') ? 'audio' : 'video');
    const src = URL.createObjectURL(file);
    let settled = false;
    const finish = (value: number | null) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      element.removeAttribute('src');
      element.load();
      URL.revokeObjectURL(src);
      resolve(value);
    };
    const timer = window.setTimeout(() => finish(null), METADATA_TIMEOUT_MS);
    element.preload = 'metadata';
    element.addEventListener('loadedmetadata', () => finish(element.duration), { once: true });
    element.addEventListener('error', () => finish(null), { once: true });
    element.src = src;
  });
}

/** A link field that also takes an upload: the kinds it takes, its library, and the length heard. */
export interface UrlUpload {
  readonly accept: readonly UploadKind[];
  readonly workspaceId: string | null;
  /** Whole seconds of an uploaded clip or recording, when the file or the asset says. */
  readonly onSeconds?: (seconds: number) => void;
}

/**
 * A link Looptake fetches. With `upload`, a file dropped or chosen goes to the library and its
 * link fills the field; a pasted link still works.
 */
export function UrlField({
  id,
  label,
  hint,
  value,
  onChange,
  placeholder = 'https://',
  upload,
}: {
  readonly id: string;
  readonly label: string;
  readonly hint: string;
  readonly value: string;
  readonly onChange: (next: string) => void;
  readonly placeholder?: string;
  readonly upload?: UrlUpload;
}) {
  const bad = value.trim() !== '' && !isHttpsUrl(value);
  return (
    <div className="lt-field lt-lab-wide" data-upload={upload ? 'true' : undefined}>
      <label htmlFor={id}>{label}</label>
      {upload && (
        <Dropzone
          compact
          accept={upload.accept}
          workspaceId={upload.workspaceId}
          hint={hint}
          onUploaded={(asset, file) => {
            if (asset.url === null) return;
            onChange(asset.url);
            const heard = upload.onSeconds;
            if (heard === undefined || file.type.startsWith('image/')) return;
            void mediaSeconds(file).then((read) => {
              const seconds = clipLength(read, asset.durationMs);
              if (seconds !== null) heard(seconds);
            });
          }}
        />
      )}
      <input
        id={id}
        className={upload ? 'lt-input lt-lab-input-sm' : 'lt-input'}
        type="url"
        inputMode="url"
        placeholder={upload ? 'Or paste an https:// link' : placeholder}
        value={value}
        aria-invalid={bad ? true : undefined}
        aria-describedby={upload && !bad ? undefined : `${id}-hint`}
        onChange={(event) => onChange(event.target.value)}
      />
      {(bad || !upload) && (
        <p className={bad ? 'lt-field-msg' : 'lt-field-hint lt-faint'} id={`${id}-hint`}>
          {bad ? 'Use a full https:// link Looptake can fetch.' : hint}
        </p>
      )}
    </div>
  );
}

/** A seconds field: digits only, three at most. */
export function SecondsField({
  id,
  label,
  hint,
  value,
  onChange,
}: {
  readonly id: string;
  readonly label: ReactNode;
  readonly hint: string;
  readonly value: string;
  readonly onChange: (next: string) => void;
}) {
  return (
    <div className="lt-field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className="lt-input lt-num"
        inputMode="numeric"
        value={value}
        aria-describedby={`${id}-hint`}
        onChange={(event) => onChange(event.target.value.replace(/[^\d]/g, '').slice(0, 3))}
      />
      <p className="lt-field-hint lt-faint" id={`${id}-hint`}>
        {hint}
      </p>
    </div>
  );
}

function DubFields({
  ids,
  fields,
  onFields,
  model,
}: {
  readonly ids: string;
  readonly fields: EditFields;
  readonly onFields: (patch: Partial<EditFields>) => void;
  readonly model: CatalogModel | null;
}) {
  const voices = model?.voices ?? [];
  const clones = model?.voiceCloning === true;
  const cloning = clones && fields.cloneVoice;
  const full = fields.languages.length >= MAX_DUB_LANGUAGES;
  const left = LANGUAGES.filter((language) => !fields.languages.includes(language.tag));

  return (
    <>
      <fieldset className="lt-field lt-lab-wide">
        <legend>Target languages</legend>
        {fields.languages.length > 0 && (
          <ul className="lt-lab-chips lt-lab-langs" aria-label="Chosen languages">
            {fields.languages.map((tag) => (
              <li key={tag} className="lt-lab-chip" data-on="true">
                {languageName(tag)}
                <button
                  type="button"
                  className="lt-lab-chip-x"
                  aria-label={`Remove ${languageName(tag)}`}
                  onClick={() => onFields({ languages: fields.languages.filter((entry) => entry !== tag) })}
                >
                  ×
                </button>
              </li>
            ))}
          </ul>
        )}
        <select
          className="lt-select"
          aria-label="Add a language"
          aria-describedby={`${ids}-langs-hint`}
          value=""
          disabled={full}
          onChange={(event) => {
            const tag = event.target.value;
            if (tag !== '' && !full) onFields({ languages: [...fields.languages, tag] });
          }}
        >
          <option value="">{full ? `${MAX_DUB_LANGUAGES} languages chosen` : 'Add a language'}</option>
          {left.map((language) => (
            <option key={language.tag} value={language.tag}>
              {language.name}
            </option>
          ))}
        </select>
        <p className="lt-field-hint lt-faint" id={`${ids}-langs-hint`}>
          Up to {MAX_DUB_LANGUAGES}. Each language is one take, priced on its own.
        </p>
      </fieldset>

      {clones && (
        <div className="lt-lab-wide">
          <Toggle
            id={`${ids}-clone`}
            label="Keep the speaker’s voice"
            hint="Clones the voice from a clean part of the source."
            checked={fields.cloneVoice}
            onChange={(cloneVoice) => onFields({ cloneVoice })}
          />
        </div>
      )}

      {!cloning && voices.length > 0 && (
        <div className="lt-field lt-lab-wide">
          <label htmlFor={`${ids}-dub-voice`}>Voice</label>
          <select
            id={`${ids}-dub-voice`}
            className="lt-select"
            value={voices.includes(fields.dubVoice) ? fields.dubVoice : ''}
            onChange={(event) => onFields({ dubVoice: event.target.value })}
          >
            <option value="">Model default ({voices[0]})</option>
            {voices.map((voice) => (
              <option key={voice} value={voice}>
                {voice}
              </option>
            ))}
          </select>
        </div>
      )}
      {!cloning && voices.length === 0 && (
        <p className="lt-field-hint lt-faint lt-lab-wide">
          {model ? `${model.name} speaks in its own voice.` : 'Pick a speech model.'}
        </p>
      )}

      {isVideoUrl(fields.sourceUrl) && (
        <div className="lt-lab-wide">
          <Toggle
            id={`${ids}-subtitles`}
            label="Burn subtitles"
            hint="Subtitles in each target language, burned into the clip."
            checked={fields.subtitles}
            onChange={(subtitles) => onFields({ subtitles })}
          />
        </div>
      )}

      {isVideoUrl(fields.sourceUrl) && (
        <div className="lt-lab-wide">
          <Toggle
            id={`${ids}-resync`}
            label="Re-sync lips"
            hint={`For a clip of one speaker, up to ${MAX_LIPS_SECONDS} seconds. Each language is re-animated from one frame of the clip: the head, face and hands move, and a product in the hand can lose detail. The clothes and background come from that frame. Adds ${formatUsd(resyncUsd(60))} a minute of source per language.`}
            checked={fields.resyncLips}
            onChange={(resyncLips) => onFields({ resyncLips })}
          />
        </div>
      )}
    </>
  );
}

export default function EditPanel({ task, onTask, fields, onFields, dubModel, children, workspaceId }: Props) {
  const ids = useId();
  const spoken = speechSeconds(fields.script);
  const portrait = task === 'avatar' || task === 'lipsync';

  return (
    <section className="lt-panel lt-lab-panel" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Edit a clip</h2>
      </div>

      <fieldset className="lt-lab-tasks">
        <legend className="lt-sr-only">Edit</legend>
        {TASKS.map((entry) => (
          <label key={entry.id} className="lt-lab-task" data-on={task === entry.id}>
            <input type="radio" name={`${ids}-task`} checked={task === entry.id} onChange={() => onTask(entry.id)} />
            <span className="lt-lab-task-name">{entry.label}</span>
            <span className="lt-lab-task-summary lt-dim">{entry.summary}</span>
          </label>
        ))}
      </fieldset>

      {children ?? (
        <div className="lt-lab-fields">
          {!portrait && (
            <UrlField
              id={`${ids}-source`}
              label={task === 'dub' ? 'Source clip or recording' : 'Source clip'}
              hint={
                task === 'dub'
                  ? 'An MP4, MOV or WebM clip, or an MP3, WAV or M4A recording. A clip comes back with its voice replaced.'
                  : 'An MP4, MOV or WebM Looptake can fetch. A take from Compare works too.'
              }
              value={fields.sourceUrl}
              onChange={(sourceUrl) => onFields({ sourceUrl })}
              upload={{
                accept: task === 'dub' ? ['video', 'audio'] : ['video'],
                workspaceId,
                onSeconds: (seconds) => onFields({ seconds: String(seconds) }),
              }}
            />
          )}

          {task === 'restyle' && (
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-instruction`}>What to change</label>
              <textarea
                id={`${ids}-instruction`}
                className="lt-input lt-lab-textarea"
                rows={3}
                maxLength={1000}
                placeholder="Make it claymation. Swap the mug for a matte black thermos."
                value={fields.instruction}
                aria-describedby={`${ids}-instruction-hint`}
                onChange={(event) => onFields({ instruction: event.target.value })}
              />
              <p className="lt-field-hint lt-faint" id={`${ids}-instruction-hint`}>
                The Look you pick below is added to it.
              </p>
            </div>
          )}

          {task === 'upscale' && (
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-notes`}>
                Notes <span className="lt-faint">optional</span>
              </label>
              <input
                id={`${ids}-notes`}
                className="lt-input"
                maxLength={400}
                placeholder="Keep the film grain"
                value={fields.instruction}
                onChange={(event) => onFields({ instruction: event.target.value })}
              />
            </div>
          )}

          {portrait && (
            <UrlField
              id={`${ids}-photo`}
              label="Portrait"
              hint="One face, looking at the camera, shoulders in frame."
              value={fields.photoUrl}
              onChange={(photoUrl) => onFields({ photoUrl })}
              upload={{ accept: ['image'], workspaceId }}
            />
          )}

          {task === 'avatar' && (
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-script`}>Script</label>
              <textarea
                id={`${ids}-script`}
                className="lt-input lt-lab-textarea"
                rows={4}
                maxLength={2000}
                placeholder="Hi, I'm Mara. Here is the one thing I wish I knew before I opened the shop."
                value={fields.script}
                aria-describedby={`${ids}-script-hint`}
                onChange={(event) => {
                  const script = event.target.value;
                  const seconds = speechSeconds(script);
                  onFields({ script, ...(seconds === null ? {} : { seconds: String(seconds) }) });
                }}
              />
              <p className="lt-field-hint lt-faint" id={`${ids}-script-hint`}>
                {spoken === null
                  ? 'What the portrait says, as you would say it. To use a recording, pick Lipsync.'
                  : `About ${spoken} s to say.`}
              </p>
            </div>
          )}

          {task === 'lipsync' && (
            <>
              <UrlField
                id={`${ids}-audio`}
                label="Recording"
                hint="An MP3, WAV or M4A of one voice. A speech take from Audio works too."
                value={fields.audioUrl}
                onChange={(audioUrl) => onFields({ audioUrl })}
                upload={{
                  accept: ['audio'],
                  workspaceId,
                  onSeconds: (seconds) => onFields({ audioSeconds: String(seconds) }),
                }}
              />
              <div className="lt-field lt-lab-wide">
                <label htmlFor={`${ids}-direction`}>
                  Direction <span className="lt-faint">optional</span>
                </label>
                <input
                  id={`${ids}-direction`}
                  className="lt-input"
                  maxLength={400}
                  placeholder="Talk to the camera, small natural nods."
                  value={fields.direction}
                  onChange={(event) => onFields({ direction: event.target.value })}
                />
              </div>
              <SecondsField
                id={`${ids}-audio-seconds`}
                label="Recording length"
                hint={`Seconds, 1 to ${MAX_LIPSYNC_SECONDS}. The clip is as long as the recording.`}
                value={fields.audioSeconds}
                onChange={(audioSeconds) => onFields({ audioSeconds })}
              />
            </>
          )}

          {task === 'dub' && <DubFields ids={ids} fields={fields} onFields={onFields} model={dubModel} />}

          {task !== 'lipsync' && (
            <SecondsField
              id={`${ids}-seconds`}
              label={task === 'avatar' ? 'Length' : task === 'dub' ? 'Source length' : 'Clip length'}
              hint={
                task === 'dub'
                  ? `Seconds, 1 to ${MAX_SOURCE_SECONDS}. The price is per second of source.`
                  : 'Seconds. The price is per second of output.'
              }
              value={fields.seconds}
              onChange={(seconds) => onFields({ seconds })}
            />
          )}
        </div>
      )}
    </section>
  );
}
