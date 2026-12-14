/**
 * One element as a chip: its cover, its name and its `@handle`. A mention that matches nothing
 * shows the handle alone, marked as unknown.
 */
import type { Element } from '../../../lib/elements';
import { KIND_LABELS } from '../../../lib/elements';
import { displayable } from '../media';

export interface ElementChipProps {
  readonly element: Element | null;
  /** The handle typed, for a mention with no element. */
  readonly handle?: string;
  readonly onRemove?: () => void;
}

export default function ElementChip({ element, handle, onRemove }: ElementChipProps) {
  const cover = element?.cover && displayable(element.cover) ? element.cover : null;
  return (
    <span className="lt-el-chip" data-unknown={element === null || undefined} data-blocked={(element !== null && !element.consentPermitsRender) || undefined}>
      {cover ? <img src={cover} alt="" width={20} height={20} loading="lazy" /> : <span className="lt-el-chip-dot" aria-hidden="true" />}
      <span className="lt-el-chip-name">{element ? element.name : `@${handle ?? ''}`}</span>
      {element ? (
        <span className="lt-el-chip-meta">
          @{element.handle} · {KIND_LABELS[element.kind]}
        </span>
      ) : (
        <span className="lt-el-chip-meta">No element has this handle</span>
      )}
      {onRemove && (
        <button type="button" className="lt-el-chip-remove" aria-label={`Remove ${element?.name ?? handle ?? 'element'}`} onClick={onRemove}>
          ×
        </button>
      )}
    </span>
  );
}
