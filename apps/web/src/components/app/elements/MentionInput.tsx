/**
 * A prompt field with `@` autocomplete: type `@` and pick an element, or keep typing its handle.
 * The elements the text mentions show as chips under it, so the cast of the prompt is visible
 * before Run. The server resolves the mentions; this only helps write them.
 *
 * Reusable: the Lab, the Director, apps and productions take `elements` from `useElements` (or
 * their own list) and own `value`.
 */
import { useId, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';
import { activeMention, insertMention, mentionedHandles, suggest } from '../../../lib/elements';
import type { Element } from '../../../lib/elements';
import { KIND_LABELS } from '../../../lib/elements';
import ElementChip from './ElementChip';
import { displayable } from '../media';

export interface MentionInputProps {
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly elements: readonly Element[];
  readonly id?: string;
  readonly label?: ReactNode;
  readonly placeholder?: string;
  readonly rows?: number;
  readonly maxLength?: number;
  readonly disabled?: boolean;
  /** Hide the chips, for a host that shows the cast itself. */
  readonly noChips?: boolean;
  readonly onKeyDown?: (event: KeyboardEvent<HTMLTextAreaElement>) => void;
}

export default function MentionInput({
  value,
  onChange,
  elements,
  id,
  label,
  placeholder,
  rows = 4,
  maxLength,
  disabled,
  noChips,
  onKeyDown,
}: MentionInputProps) {
  const own = useId();
  const fieldId = id ?? `${own}-field`;
  const listId = `${own}-list`;
  const area = useRef<HTMLTextAreaElement>(null);
  const [caret, setCaret] = useState(0);
  const [active, setActive] = useState(0);
  const [closed, setClosed] = useState(false);

  const typing = closed ? null : activeMention(value, caret);
  const options = useMemo(() => (typing ? suggest(elements, typing.query) : []), [elements, typing?.query, typing !== null]);
  const open = typing !== null && options.length > 0 && !disabled;
  const mentioned = mentionedHandles(value);

  function pick(element: Element) {
    if (!typing) return;
    const next = insertMention(value, typing.start, caret, element.handle);
    onChange(next.text);
    setCaret(next.caret);
    setActive(0);
    requestAnimationFrame(() => {
      area.current?.focus();
      area.current?.setSelectionRange(next.caret, next.caret);
    });
  }

  function keyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (open) {
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        const step = event.key === 'ArrowDown' ? 1 : -1;
        setActive((current) => (current + step + options.length) % options.length);
        return;
      }
      if (event.key === 'Enter' || event.key === 'Tab') {
        event.preventDefault();
        pick(options[Math.min(active, options.length - 1)]);
        return;
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        setClosed(true);
        return;
      }
    }
    onKeyDown?.(event);
  }

  return (
    <div className="lt-el-mention">
      {label && <label htmlFor={fieldId}>{label}</label>}
      <textarea
        ref={area}
        id={fieldId}
        className="lt-input lt-el-mention-area"
        value={value}
        rows={rows}
        maxLength={maxLength}
        placeholder={placeholder}
        disabled={disabled}
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={open}
        aria-controls={listId}
        aria-activedescendant={open ? `${listId}-${active}` : undefined}
        onChange={(event) => {
          onChange(event.target.value);
          setCaret(event.target.selectionStart ?? event.target.value.length);
          setClosed(false);
        }}
        onSelect={(event) => setCaret(event.currentTarget.selectionStart ?? 0)}
        onKeyDown={keyDown}
        onBlur={() => setClosed(true)}
        onFocus={() => setClosed(false)}
      />
      <ul id={listId} role="listbox" className="lt-el-mention-list" hidden={!open} aria-label="Elements">
        {open &&
          options.map((element, index) => {
            const cover = element.cover && displayable(element.cover) ? element.cover : null;
            return (
              <li
                key={element.id}
                id={`${listId}-${index}`}
                role="option"
                aria-selected={index === active}
                className="lt-el-mention-option"
                // Before the blur, so the pick lands while the list is still open.
                onMouseDown={(event) => {
                  event.preventDefault();
                  pick(element);
                }}
              >
                {cover ? <img src={cover} alt="" width={32} height={32} loading="lazy" /> : <span className="lt-el-chip-dot" aria-hidden="true" />}
                <span>
                  <strong>{element.name}</strong> <span className="lt-dim">@{element.handle}</span>
                </span>
                <span className="lt-dim">{KIND_LABELS[element.kind]}</span>
              </li>
            );
          })}
      </ul>
      {!noChips && mentioned.length > 0 && (
        <div className="lt-el-chips" aria-label="Elements in this prompt">
          {mentioned.map((handle) => (
            <ElementChip key={handle} element={elements.find((element) => element.handle === handle) ?? null} handle={handle} />
          ))}
        </div>
      )}
    </div>
  );
}
