/**
 * Face swap: the face from a picture on the person in a clip. The consent box is required and the
 * API stores its sentence with the run. The panel draws nothing when no catalog model swaps faces.
 */
import { useId } from 'react';
import type { Reference, ToolFields } from '../../../lib/lab';
import { FACESWAP_CONSENT, TOOL_MAX_SECONDS } from '../../../lib/lab';
import type { SourceFields } from './ToolParts';
import { PictureField, SourceClip, shows } from './ToolParts';
import { FACESWAP_LIVE } from './shared';

interface Props {
  readonly source: SourceFields;
  readonly onSource: (patch: { sourceUrl?: string; seconds?: string }) => void;
  readonly fields: ToolFields;
  readonly onFields: (patch: Partial<ToolFields>) => void;
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
  /** Saved character references, offered as the face. */
  readonly references: readonly Reference[];
}

export default function FaceSwapPanel({ source, onSource, fields, onFields, references, workspaceId }: Props) {
  const ids = useId();
  if (!FACESWAP_LIVE) return null;

  return (
    <div className="lt-tool" data-tool="faceswap">
      <SourceClip
        id={ids}
        source={source}
        workspaceId={workspaceId}
        max={TOOL_MAX_SECONDS.faceswap}
        onSource={onSource}
        hint={`An MP4, MOV or WebM up to ${TOOL_MAX_SECONDS.faceswap} seconds, one person in frame. Its sound is kept.`}
        side={
          <>
            <div className="lt-tool-pair" aria-hidden="true">
              <span className="lt-tool-pair-card" data-filled={shows(source.url) || undefined}>
                {shows(source.url) ? <video src={`${source.url.trim()}#t=0.1`} muted playsInline preload="metadata" /> : 'Clip'}
              </span>
              <span className="lt-tool-pair-arrow">+</span>
              <span className="lt-tool-pair-card" data-round="true" data-filled={shows(fields.face) || undefined}>
                {shows(fields.face) ? <img src={fields.face.trim()} alt="" width={64} height={64} /> : 'Face'}
              </span>
            </div>

            <PictureField
              id={`${ids}-face`}
              label="Face picture"
              hint="One face, front on, eyes open, even light."
              value={fields.face}
              onChange={(face) => onFields({ face })}
              workspaceId={workspaceId}
              picks={references.filter((entry) => entry.kind === 'character')}
            />

            <div className="lt-tool-consent lt-lab-wide" data-on={fields.consent}>
              <input
                id={`${ids}-consent`}
                type="checkbox"
                checked={fields.consent}
                required
                aria-describedby={`${ids}-consent-hint`}
                onChange={(event) => onFields({ consent: event.target.checked })}
              />
              <label htmlFor={`${ids}-consent`}>{FACESWAP_CONSENT}</label>
              <p className="lt-field-hint lt-faint" id={`${ids}-consent-hint`}>
                Required. The run keeps this sentence and the time you agreed.
              </p>
            </div>
          </>
        }
      />
    </div>
  );
}
