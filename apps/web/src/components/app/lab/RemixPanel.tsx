/**
 * Remix: Motion transfer puts the character from a picture into the clip's motion; Objects swap
 * changes a thing in the clip, from words and an optional picture of the new thing. The models
 * that cannot take the mode are greyed out in the list, with the reason.
 */
import { useId } from 'react';
import type { Reference, RemixMode, ToolFields } from '../../../lib/lab';
import { TOOL_MAX_SECONDS } from '../../../lib/lab';
import type { SourceFields } from './ToolParts';
import { PictureField, SourceClip, shows } from './ToolParts';

const MODES: readonly { readonly id: RemixMode; readonly label: string; readonly summary: string }[] = [
  { id: 'motion', label: 'Motion transfer', summary: 'The character in your picture moves the way the clip does.' },
  { id: 'swap', label: 'Objects swap', summary: 'A thing in the clip becomes the one you describe or show.' },
];

interface Props {
  readonly source: SourceFields;
  readonly onSource: (patch: { sourceUrl?: string; seconds?: string }) => void;
  readonly fields: ToolFields;
  readonly onFields: (patch: Partial<ToolFields>) => void;
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
  /** Saved references with a picture, offered as the character or the new thing. */
  readonly references: readonly Reference[];
}

export default function RemixPanel({ source, onSource, fields, onFields, references, workspaceId }: Props) {
  const ids = useId();
  const motion = fields.remix === 'motion';
  const picture = motion ? fields.character : fields.thing;
  const characters = references.filter((entry) => entry.kind === 'character');
  const things = references.filter((entry) => entry.kind === 'prop' || entry.kind === 'character');

  return (
    <div className="lt-tool" data-tool="remix">
      <fieldset className="lt-lab-tasks lt-tool-modes">
        <legend className="lt-sr-only">Remix</legend>
        {MODES.map((entry) => (
          <label key={entry.id} className="lt-lab-task" data-on={fields.remix === entry.id}>
            <input type="radio" name={`${ids}-mode`} checked={fields.remix === entry.id} onChange={() => onFields({ remix: entry.id })} />
            <span className="lt-lab-task-name">{entry.label}</span>
            <span className="lt-lab-task-summary lt-dim">{entry.summary}</span>
          </label>
        ))}
      </fieldset>

      <SourceClip
        id={ids}
        source={source}
        workspaceId={workspaceId}
        max={TOOL_MAX_SECONDS.remix}
        onSource={onSource}
        hint={`An MP4, MOV or WebM up to ${TOOL_MAX_SECONDS.remix} seconds. ${motion ? 'Its motion is what the character performs.' : 'The rest of it stays as it is.'}`}
        side={
          <>
            <div className="lt-tool-pair" aria-hidden="true">
              <span className="lt-tool-pair-card" data-filled={shows(source.url) || undefined}>
                {shows(source.url) ? <video src={`${source.url.trim()}#t=0.1`} muted playsInline preload="metadata" /> : 'Clip'}
              </span>
              <span className="lt-tool-pair-arrow">+</span>
              <span className="lt-tool-pair-card" data-filled={shows(picture) || undefined}>
                {shows(picture) ? <img src={picture.trim()} alt="" width={64} height={64} /> : motion ? 'Character' : 'New thing'}
              </span>
            </div>

            {motion ? (
              <>
                <PictureField
                  id={`${ids}-character`}
                  label="Character picture"
                  hint="One character, full body, plain background. Seedance 2.0 Mini refuses photos of real people; Wan 3.0 takes them."
                  value={fields.character}
                  onChange={(character) => onFields({ character })}
                  workspaceId={workspaceId}
                picks={characters}
                />
                <div className="lt-field lt-lab-wide">
                  <label htmlFor={`${ids}-direction`}>
                    Direction <span className="lt-faint">optional</span>
                  </label>
                  <textarea
                    id={`${ids}-direction`}
                    className="lt-input lt-lab-textarea"
                    rows={2}
                    maxLength={500}
                    placeholder="Keep the tail up. A sunlit kitchen behind them."
                    value={fields.direction}
                    onChange={(event) => onFields({ direction: event.target.value })}
                  />
                  <p className="lt-field-hint lt-faint">The clip’s sound is kept.</p>
                </div>
              </>
            ) : (
              <>
                <div className="lt-field lt-lab-wide">
                  <label htmlFor={`${ids}-instruction`}>What to swap</label>
                  <textarea
                    id={`${ids}-instruction`}
                    className="lt-input lt-lab-textarea"
                    rows={2}
                    maxLength={500}
                    placeholder="The coffee mug becomes a matte black thermos."
                    value={fields.instruction}
                    onChange={(event) => onFields({ instruction: event.target.value })}
                  />
                </div>
                <PictureField
                  id={`${ids}-thing`}
                  label="Picture of the new thing"
                  hint="With a picture, only video models run. FLUX Video Edit swaps from the words alone."
                  value={fields.thing}
                  onChange={(thing) => onFields({ thing })}
                  workspaceId={workspaceId}
                picks={things}
                  optional
                />
              </>
            )}
          </>
        }
      />
    </div>
  );
}
