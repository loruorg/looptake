/**
 * The Looks picker: the built-ins, the workspace's saved looks, and a look written from a
 * reference image. One look at a time; it is added to every prompt the Lab sends.
 *
 * Native radios, so arrow keys move through the tiles and the group is announced as one choice.
 */
import { useId, useState } from 'react';
import type { CSSProperties } from 'react';
import { LOOKS } from '../../../data/director';
import type { SavedLook } from '../../../lib/lab';
import { isHttpsUrl } from './shared';

export type LooksState =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly looks: readonly SavedLook[] }
  | { readonly kind: 'error'; readonly message: string };

interface Props {
  /** `builtin:<id>`, `saved:<id>`, `draft`, or null for no look. */
  readonly selected: string | null;
  readonly onSelect: (id: string | null) => void;
  readonly saved: LooksState;
  /** A look read from an image and not saved yet. */
  readonly draft: SavedLook | null;
  readonly reading: boolean;
  readonly readError: string | null;
  readonly onRead: (imageUrl: string) => void;
  readonly saving: boolean;
  readonly saveError: string | null;
  readonly onSaveDraft: () => void;
  readonly onDelete: (look: SavedLook) => void;
}

function Swatch({ palette }: { readonly palette: readonly string[] }) {
  return (
    <span className="lt-lab-swatch" aria-hidden="true">
      {palette.map((colour, index) => (
        <span key={index} style={{ '--lt-swatch': colour } as CSSProperties} />
      ))}
    </span>
  );
}

function Tile({
  name,
  value,
  checked,
  onChange,
  title,
  summary,
  palette,
  badge,
}: {
  readonly name: string;
  readonly value: string;
  readonly checked: boolean;
  readonly onChange: () => void;
  readonly title: string;
  readonly summary: string;
  readonly palette: readonly string[] | null;
  readonly badge?: string;
}) {
  return (
    <label className="lt-lab-look" data-on={checked}>
      <input type="radio" name={name} value={value} checked={checked} onChange={onChange} />
      {palette ? <Swatch palette={palette} /> : <span className="lt-lab-swatch lt-lab-swatch-none" aria-hidden="true" />}
      <span className="lt-lab-look-name">
        {title}
        {badge && <span className="lt-lab-look-badge">{badge}</span>}
      </span>
      {summary && <span className="lt-lab-look-summary">{summary}</span>}
    </label>
  );
}

export default function Looks(props: Props) {
  const ids = useId();
  const group = `${ids}-look`;
  const [imageUrl, setImageUrl] = useState('');
  const [urlError, setUrlError] = useState<string | null>(null);
  const saved = props.saved.kind === 'ready' ? props.saved.looks : [];
  const chosenName =
    props.selected === null
      ? 'None'
      : props.selected === 'draft'
        ? (props.draft?.name ?? 'None')
        : props.selected.startsWith('builtin:')
          ? (LOOKS.find((look) => `builtin:${look.id}` === props.selected)?.name ?? 'None')
          : (saved.find((look) => `saved:${look.id}` === props.selected)?.name ?? 'None');

  return (
    <section className="lt-panel lt-lab-panel" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Look</h2>
        <p className="lt-label lt-faint">
          <span className="lt-sr-only">Chosen: </span>
          {chosenName}
        </p>
      </div>
      <p className="lt-lab-lede lt-dim">A Look adds camera, lens, stock, grade and light to the prompt.</p>

      <fieldset className="lt-lab-looks">
        <legend className="lt-sr-only">Look</legend>
        <Tile
          name={group}
          value=""
          checked={props.selected === null}
          onChange={() => props.onSelect(null)}
          title="No look"
          summary="The prompt as written"
          palette={null}
        />
        {LOOKS.map((look) => (
          <Tile
            key={look.id}
            name={group}
            value={`builtin:${look.id}`}
            checked={props.selected === `builtin:${look.id}`}
            onChange={() => props.onSelect(`builtin:${look.id}`)}
            title={look.name}
            summary={look.summary}
            palette={look.palette}
          />
        ))}
        {saved.map((look) => (
          <Tile
            key={look.id}
            name={group}
            value={`saved:${look.id}`}
            checked={props.selected === `saved:${look.id}`}
            onChange={() => props.onSelect(`saved:${look.id}`)}
            title={look.name}
            summary={look.summary}
            palette={look.palette}
            badge="Saved"
          />
        ))}
        {props.draft && (
          <Tile
            name={group}
            value="draft"
            checked={props.selected === 'draft'}
            onChange={() => props.onSelect('draft')}
            title={props.draft.name}
            summary={props.draft.summary}
            palette={props.draft.palette}
            badge="New"
          />
        )}
      </fieldset>

      {props.saved.kind === 'error' && <p className="lt-label lt-faint lt-lab-note">Saved looks: {props.saved.message}</p>}

      {props.selected?.startsWith('saved:') && (
        <p className="lt-lab-inline-actions">
          <button
            type="button"
            className="lt-btn lt-btn-ghost lt-btn-sm"
            onClick={() => {
              const look = saved.find((entry) => `saved:${entry.id}` === props.selected);
              if (look) props.onDelete(look);
            }}
          >
            Delete this saved look
          </button>
        </p>
      )}

      {props.draft && (
        <div className="lt-lab-draft-look">
          <p className="lt-label">
            <strong>{props.draft.name}</strong>
            <span className="lt-dim"> · read from your image</span>
          </p>
          <p className="lt-dim lt-lab-draft-text">{props.draft.prompt}</p>
          <div className="lt-cluster">
            <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={props.onSaveDraft} aria-busy={props.saving}>
              {props.saving ? 'Saving' : 'Save this look'}
            </button>
          </div>
          {props.saveError && (
            <p className="lt-alert" role="alert">
              {props.saveError}
            </p>
          )}
        </div>
      )}

      <details className="lt-lab-disclosure">
        <summary>Make a look from an image</summary>
        <form
          className="lt-lab-disclosure-body"
          noValidate
          onSubmit={(event) => {
            event.preventDefault();
            if (!isHttpsUrl(imageUrl)) {
              setUrlError('Use a full https:// link to an image Looptake can fetch.');
              return;
            }
            setUrlError(null);
            props.onRead(imageUrl.trim());
          }}
        >
          <p className="lt-field-hint lt-faint">
            Looptake reads the image and writes its camera, lens, stock, grade, light and a palette.
            Free.
          </p>
          <div className="lt-form-row">
            <div className="lt-field">
              <label htmlFor={`${ids}-image`}>Image URL</label>
              <input
                id={`${ids}-image`}
                className="lt-input"
                type="url"
                inputMode="url"
                placeholder="https://"
                value={imageUrl}
                aria-invalid={urlError ? true : undefined}
                aria-describedby={urlError ? `${ids}-image-error` : undefined}
                onChange={(event) => setImageUrl(event.target.value)}
              />
            </div>
            <button type="submit" className="lt-btn lt-btn-quiet" aria-busy={props.reading}>
              {props.reading ? 'Reading' : 'Read the image'}
            </button>
          </div>
          {urlError && (
            <p className="lt-field-msg" id={`${ids}-image-error`}>
              {urlError}
            </p>
          )}
          {props.readError && (
            <p className="lt-alert" role="alert">
              {props.readError}
            </p>
          )}
        </form>
      </details>
    </section>
  );
}
