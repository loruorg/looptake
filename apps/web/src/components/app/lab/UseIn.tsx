/**
 * "Use in": a menu of the Lab tools that take this image, clip or recording (`sourceLinks`). Each
 * line is a link to `/app/lab?mode=&as=&src=`, so it also opens in a new tab. With `onUse`, a plain
 * press fills the tool on this page instead of loading it again.
 *
 * The menu is a popover in the top layer, so a card's `overflow: hidden` does not cut it off.
 */
import { useId, useRef } from 'react';
import type { MouseEvent } from 'react';
import type { LabSource, SourceLink } from '../../../lib/labSource';
import { readSource } from '../../../lib/labSource';
import Icon from '../Icon';
import { withCurrentWorkspace } from '../media';
import './UseIn.css';

/** A press that asks for a new tab or window keeps the link's own behaviour. */
function elsewhere(event: MouseEvent): boolean {
  return event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey;
}

export default function UseIn({
  links,
  onUse,
  className = 'lt-btn lt-btn-ghost lt-btn-sm',
  label = 'Use in',
  iconOnly = false,
}: {
  readonly links: readonly SourceLink[];
  readonly onUse?: (source: LabSource) => void;
  readonly className?: string;
  /** The button's text. With `iconOnly`, its accessible name. */
  readonly label?: string;
  readonly iconOnly?: boolean;
}) {
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  if (links.length === 0) return null;

  /** Under the button, kept inside the window. */
  function place() {
    const anchor = button.current?.getBoundingClientRect();
    const pop = menu.current;
    if (!anchor || !pop) return;
    const left = Math.max(8, Math.min(anchor.left, window.innerWidth - pop.offsetWidth - 8));
    const below = anchor.bottom + 4;
    const top = below + pop.offsetHeight > window.innerHeight - 8 ? Math.max(8, anchor.top - pop.offsetHeight - 4) : below;
    pop.style.left = `${left}px`;
    pop.style.top = `${top}px`;
  }

  return (
    <>
      <button
        ref={button}
        type="button"
        className={className}
        popoverTarget={`${id}-menu`}
        aria-haspopup="menu"
        aria-label={iconOnly ? label : undefined}
      >
        <Icon name="lab" size={iconOnly ? 16 : 14} />
        {!iconOnly && label}
      </button>
      <div
        ref={menu}
        id={`${id}-menu`}
        className="lt-nav-pop lt-use-in-pop"
        popover="auto"
        role="menu"
        aria-label={label}
        onToggle={(event) => {
          if ((event.nativeEvent as ToggleEvent).newState === 'open') place();
        }}
      >
        <p className="lt-nav-pop-head lt-faint">Open in the Lab with this file</p>
        {links.map((link) => (
          <a
            key={link.href}
            role="menuitem"
            href={withCurrentWorkspace(link.href)}
            onClick={(event) => {
              if (!onUse || elsewhere(event)) return;
              const source = readSource(link.href.slice(link.href.indexOf('?')));
              if (!source) return;
              event.preventDefault();
              menu.current?.hidePopover();
              onUse(source);
            }}
          >
            {link.label}
          </a>
        ))}
      </div>
    </>
  );
}
