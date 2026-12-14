/**
 * Choose elements: a searchable grid of the workspace's elements, filtered to the kinds a host
 * takes. Reusable: an app's input, a production's cast and the Lab call it with their own
 * `selected` ids and `onToggle`.
 */
import { useId, useState } from 'react';
import type { Element, ElementKind } from '../../../lib/elements';
import { KIND_LABELS } from '../../../lib/elements';
import { displayable } from '../media';

export interface ElementPickerProps {
  readonly elements: readonly Element[];
  /** The kinds offered. Default: every kind. */
  readonly kinds?: readonly ElementKind[];
  /** Ids of the elements chosen. */
  readonly selected: readonly string[];
  readonly onToggle: (element: Element) => void;
  /** One at a time: choosing one replaces the last. The host decides; this only sets the role. */
  readonly single?: boolean;
  readonly label?: string;
}

export default function ElementPicker({ elements, kinds, selected, onToggle, single, label = 'Elements' }: ElementPickerProps) {
  const id = useId();
  const [query, setQuery] = useState('');
  const q = query.trim().toLowerCase();
  const shown = elements.filter(
    (element) =>
      (!kinds || kinds.includes(element.kind)) &&
      (q === '' || element.handle.includes(q) || element.name.toLowerCase().includes(q) || element.tags.some((tag) => tag.includes(q))),
  );

  return (
    <div className="lt-el-picker">
      <label className="lt-el-picker-search" htmlFor={`${id}-q`}>
        <span className="lt-sr-only">Search {label.toLowerCase()}</span>
        <input id={`${id}-q`} className="lt-input" type="search" placeholder={`Search ${label.toLowerCase()}`} value={query} onChange={(event) => setQuery(event.target.value)} />
      </label>
      {shown.length === 0 ? (
        <p className="lt-dim">{elements.length === 0 ? 'No elements yet. Make one in Cast.' : 'Nothing matches.'}</p>
      ) : (
        <ul className="lt-el-picker-grid" role={single ? 'radiogroup' : 'group'} aria-label={label}>
          {shown.map((element) => {
            const on = selected.includes(element.id);
            const cover = element.cover && displayable(element.cover) ? element.cover : null;
            return (
              <li key={element.id}>
                <button
                  type="button"
                  className="lt-el-pick"
                  role={single ? 'radio' : undefined}
                  aria-pressed={single ? undefined : on}
                  aria-checked={single ? on : undefined}
                  disabled={!element.consentPermitsRender}
                  onClick={() => onToggle(element)}
                >
                  {cover ? <img src={cover} alt="" loading="lazy" /> : <span className="lt-el-pick-blank" aria-hidden="true" />}
                  <span className="lt-el-pick-name">{element.name}</span>
                  <span className="lt-dim">
                    @{element.handle} · {KIND_LABELS[element.kind]}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
