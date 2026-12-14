/**
 * Image tools: a background removed, a photo relit, a photo extended to a new frame. Each sends
 * the picture to an image model that takes a reference, with a fixed instruction, and is priced as
 * one image on that model: the receipt plus the markup.
 *
 * The preview shows the picture as it will be worked on: over a checkerboard for a cutout, and
 * inside the new frame for an expand.
 */
import { useEffect, useId, useState } from 'react';
import type { CSSProperties } from 'react';
import type { CatalogModel } from '../../../lib/catalog';
import type { ImageToolFields } from '../../../lib/clipTools';
import { EXPAND_FRAMES, LIGHTS, MAX_IMAGE_TOOL_WORDS, makesTransparent } from '../../../lib/clipTools';
import type { ImageToolKind } from '../../../lib/director';
import type { Reference } from '../../../lib/lab';
import { glyph } from './Settings';
import { PictureField, shows } from './ToolParts';

const TASKS: readonly { readonly id: ImageToolKind; readonly label: string; readonly summary: string }[] = [
  { id: 'cutout', label: 'Remove background', summary: 'The subject on a transparent PNG.' },
  { id: 'relight', label: 'Relight', summary: 'New light, the same subject and frame.' },
  { id: 'expand', label: 'Expand', summary: 'The picture extended to a new frame.' },
];

/** Width over height of `3:4`, or null. */
function ratioOf(frame: string): number | null {
  const [width, height] = frame.split(':').map(Number);
  return width > 0 && height > 0 ? width / height : null;
}

interface Props {
  readonly task: ImageToolKind;
  readonly onTask: (task: ImageToolKind) => void;
  readonly fields: ImageToolFields;
  readonly onFields: (patch: Partial<ImageToolFields>) => void;
  /** The models picked on the right, to say what each one does with a cutout. */
  readonly models: readonly CatalogModel[];
  /** Saved references with a picture, offered as the source. */
  readonly references: readonly Reference[];
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
}

export default function ImageToolsPanel({ task, onTask, fields, onFields, models, references, workspaceId }: Props) {
  const ids = useId();
  const picture = fields.picture.trim();
  const live = shows(picture);
  const [shape, setShape] = useState<number | null>(null);
  useEffect(() => setShape(null), [picture]);

  const frame = task === 'expand' ? ratioOf(fields.frame) : shape;
  const style = frame !== null ? ({ '--lt-tool-ratio': `${frame}`, '--lt-tool-ratio-n': frame } as CSSProperties) : undefined;
  const keyed = models.filter((model) => !makesTransparent(model));
  const words = fields.words.trim().length;

  return (
    <section className="lt-panel lt-lab-panel" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Image tools</h2>
      </div>
      <p className="lt-label lt-faint">
        Each model on the right makes one picture, priced as one image on that model.
      </p>

      <fieldset className="lt-lab-tasks">
        <legend className="lt-sr-only">Image tool</legend>
        {TASKS.map((entry) => (
          <label key={entry.id} className="lt-lab-task" data-on={task === entry.id}>
            <input type="radio" name={`${ids}-task`} checked={task === entry.id} onChange={() => onTask(entry.id)} />
            <span className="lt-lab-task-name">{entry.label}</span>
            <span className="lt-lab-task-summary lt-dim">{entry.summary}</span>
          </label>
        ))}
      </fieldset>

      <div className="lt-tool" data-tool="picture">
        <div className="lt-tool-split">
          <div
            className="lt-tool-frame"
            data-empty={!live}
            data-checker={task === 'cutout' || undefined}
            data-expand={task === 'expand' || undefined}
            style={style}
          >
            {live ? (
              <img
                key={picture}
                className="lt-tool-frame-media"
                src={picture}
                alt="The picture to work on"
                onLoad={(event) => {
                  const image = event.currentTarget;
                  if (image.naturalWidth > 0 && image.naturalHeight > 0) setShape(image.naturalWidth / image.naturalHeight);
                }}
              />
            ) : (
              <span className="lt-tool-frame-note">
                {picture === '' ? 'The picture shows here.' : 'Pictures from cdn.looptake.com show here. This one runs all the same.'}
              </span>
            )}
          </div>

          <div className="lt-tool-controls">
            <PictureField
              id={`${ids}-picture`}
              label="Picture"
              hint="A PNG, JPEG or WebP. A take from the Lab works too."
              value={fields.picture}
              onChange={(next) => onFields({ picture: next })}
              workspaceId={workspaceId}
              picks={references}
            />

            {task === 'cutout' && (
              <p className="lt-field-hint lt-faint lt-lab-wide">
                The result is a PNG with a transparent background.
                {keyed.length > 0 &&
                  ` ${keyed.map((model) => model.name).join(', ')} ${keyed.length === 1 ? 'makes' : 'make'} no transparent background, so the subject comes back on flat green and the green is keyed out.`}
              </p>
            )}

            {task === 'relight' && (
              <fieldset className="lt-field lt-lab-wide">
                <legend>Light</legend>
                <div className="lt-lab-chips">
                  {LIGHTS.map((light) => (
                    <label key={light.id} className="lt-lab-chip" data-on={fields.light === light.id} title={light.summary}>
                      <input
                        type="checkbox"
                        checked={fields.light === light.id}
                        onChange={() => onFields({ light: fields.light === light.id ? null : light.id })}
                      />
                      {light.label}
                    </label>
                  ))}
                </div>
                <p className="lt-field-hint lt-faint">
                  {LIGHTS.find((light) => light.id === fields.light)?.summary ?? 'No preset. Describe the light below.'}
                </p>
              </fieldset>
            )}

            {task === 'expand' && (
              <fieldset className="lt-field lt-lab-wide">
                <legend>New frame</legend>
                <div className="lt-lab-chips">
                  {EXPAND_FRAMES.map((entry) => (
                    <label key={entry} className="lt-lab-chip lt-lab-chip-frame" data-on={fields.frame === entry}>
                      <input type="radio" name={`${ids}-frame`} checked={fields.frame === entry} onChange={() => onFields({ frame: entry })} />
                      <span className="lt-lab-ratio" aria-hidden="true">
                        <span style={glyph(entry)} />
                      </span>
                      <span className="lt-num">{entry}</span>
                    </label>
                  ))}
                </div>
                <p className="lt-field-hint lt-faint">The whole picture stays. The model fills the rest of the frame.</p>
              </fieldset>
            )}

            {task !== 'cutout' && (
              <div className="lt-field lt-lab-wide">
                <label htmlFor={`${ids}-words`}>
                  {task === 'relight' ? 'Light in your words' : 'What fills the new area'} <span className="lt-faint">optional</span>
                </label>
                <textarea
                  id={`${ids}-words`}
                  className="lt-input lt-lab-textarea"
                  rows={2}
                  maxLength={MAX_IMAGE_TOOL_WORDS}
                  placeholder={task === 'relight' ? 'A red rim light from behind.' : 'More beach and sky.'}
                  value={fields.words}
                  aria-describedby={`${ids}-words-hint`}
                  onChange={(event) => onFields({ words: event.target.value })}
                />
                <p className="lt-field-hint lt-faint" id={`${ids}-words-hint`}>
                  {task === 'relight'
                    ? 'Added to the preset, or used alone.'
                    : `Up to ${MAX_IMAGE_TOOL_WORDS} characters.`}
                  {words > 0 && ` ${words} of ${MAX_IMAGE_TOOL_WORDS}.`}
                </p>
              </div>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
