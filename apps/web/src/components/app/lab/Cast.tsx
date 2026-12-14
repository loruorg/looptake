/**
 * Cast & Sets: the workspace's saved references, the ones attached to the next run (labeled A, B,
 * C in attach order), reference sheets, and the first and last frame of a video.
 */
import { useId, useState } from 'react';
import type { FormEvent } from 'react';
import { SHEET_TEMPLATES } from '../../../data/director';
import { castLabel, estimateRun } from '../../../lib/director';
import { formatUsd } from '../../../lib/catalog';
import type { NewReference, Reference, ReferenceKind, SheetRequest } from '../../../lib/lab';
import Dropzone from '../Dropzone';
import { Empty, Loading } from '../ScreenState.tsx';
import type { Attached } from './shared';
import { MODELS_BY_ID, displayable, hostOf, isHttpsUrl } from './shared';

export type ReferencesState =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly references: readonly Reference[] }
  | { readonly kind: 'error'; readonly message: string; readonly quiet: boolean };

/** Image models that hold a face or a product steady across panels, best first. */
export const SHEET_MODELS = [
  'bytedance-seed/seedream-5-0-pro',
  'google/gemini-3-pro-image',
  'google/gemini-nano-banana-2.1',
].filter((id) => MODELS_BY_ID.has(id));

const KINDS: readonly { readonly id: ReferenceKind; readonly label: string }[] = [
  { id: 'character', label: 'Character' },
  { id: 'location', label: 'Location' },
  { id: 'product', label: 'Product' },
  { id: 'prop', label: 'Prop' },
  { id: 'voice', label: 'Voice' },
];

interface FrameSlotProps {
  readonly label: string;
  readonly hint: string;
  readonly value: string | null;
  readonly onChange: (url: string | null) => void;
  readonly workspaceId: string | null;
}

function FrameSlot({ label, hint, value, onChange, workspaceId }: FrameSlotProps) {
  const id = useId();
  const [draft, setDraft] = useState('');
  const [error, setError] = useState<string | null>(null);

  if (value !== null) {
    return (
      <div className="lt-lab-frame" data-filled="true">
        {displayable(value) ? (
          <img src={value} alt={label} width={96} height={96} loading="lazy" />
        ) : (
          <span className="lt-lab-frame-empty lt-mono">{hostOf(value)}</span>
        )}
        <span className="lt-lab-frame-text">
          <span className="lt-label">{label}</span>
          <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => onChange(null)}>
            Clear
          </button>
        </span>
      </div>
    );
  }

  return (
    <form
      className="lt-lab-frame"
      noValidate
      onSubmit={(event) => {
        event.preventDefault();
        if (!isHttpsUrl(draft)) {
          setError('Use a full https:// link.');
          return;
        }
        setError(null);
        onChange(draft.trim());
        setDraft('');
      }}
    >
      <span className="lt-lab-frame-empty" aria-hidden="true" />
      <span className="lt-lab-frame-text">
        <label className="lt-label" htmlFor={id}>
          {label}
        </label>
        <Dropzone
          compact
          accept={['image']}
          workspaceId={workspaceId}
          hint={hint}
          onUploaded={(asset) => {
            if (asset.url !== null) onChange(asset.url);
          }}
        />
        <span className="lt-lab-frame-row">
          <input
            id={id}
            className="lt-input lt-lab-input-sm"
            type="url"
            inputMode="url"
            placeholder="Or paste a link"
            value={draft}
            aria-invalid={error ? true : undefined}
            aria-describedby={error ? `${id}-hint` : undefined}
            onChange={(event) => setDraft(event.target.value)}
          />
          <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm">
            Set
          </button>
        </span>
        {error && (
          <span className="lt-field-msg" id={`${id}-hint`}>
            {error}
          </span>
        )}
      </span>
    </form>
  );
}

interface Props {
  readonly references: ReferencesState;
  readonly onReload: () => void;
  readonly attached: readonly Attached[];
  readonly onAttach: (reference: Reference) => void;
  readonly onDetach: (key: string) => void;
  /** The most references every selected model takes, or null with none selected. */
  readonly maxReferences: number | null;
  readonly onCreate: (reference: NewReference) => Promise<boolean>;
  readonly creating: boolean;
  readonly createError: string | null;
  readonly onDelete: (reference: Reference) => void;
  readonly onSheet: (request: SheetRequest) => void;
  readonly sheeting: boolean;
  readonly sheetError: string | null;
  /** Video only: the first and last frame. */
  readonly frames: {
    readonly first: string | null;
    readonly last: string | null;
    readonly onChange: (slot: 'first' | 'last', url: string | null) => void;
  } | null;
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
}

export default function Cast(props: Props) {
  const ids = useId();
  const [kind, setKind] = useState<ReferenceKind>('character');
  const [label, setLabel] = useState('');
  const [description, setDescription] = useState('');
  const [url, setUrl] = useState('');
  const [formError, setFormError] = useState<string | null>(null);

  const [sheetKind, setSheetKind] = useState<'character' | 'set' | 'prop'>('character');
  const [sheetName, setSheetName] = useState('');
  const [sheetText, setSheetText] = useState('');
  const [sheetInvented, setSheetInvented] = useState(false);
  const [sheetPhoto, setSheetPhoto] = useState('');
  const [sheetModel, setSheetModel] = useState(SHEET_MODELS[0] ?? '');
  const [sheetFormError, setSheetFormError] = useState<string | null>(null);

  const sheetModelEntry = MODELS_BY_ID.get(sheetModel);
  const sheetPrice = sheetModelEntry ? estimateRun([sheetModelEntry], { kind: 'image', count: 1 }) : null;
  const attachedIds = new Set(props.attached.map((entry) => entry.refId));

  async function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (label.trim() === '') {
      setFormError('Give it a name, such as "Mara" or "Night laundromat".');
      return;
    }
    if (!isHttpsUrl(url)) {
      setFormError(kind === 'voice' ? 'Use a full https:// link to a short recording.' : 'Use a full https:// link to an image.');
      return;
    }
    setFormError(null);
    const ok = await props.onCreate({
      kind,
      label: label.trim(),
      description: description.trim(),
      ...(kind === 'voice' ? { audioUrl: url.trim() } : { imageUrl: url.trim() }),
    });
    if (ok) {
      setLabel('');
      setDescription('');
      setUrl('');
    }
  }

  const list = props.references.kind === 'ready' ? props.references.references : [];
  const over = props.maxReferences !== null && props.attached.length > props.maxReferences;

  return (
    <section className="lt-panel lt-lab-panel" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Cast &amp; Sets</h2>
        <p className="lt-label lt-faint">
          <span className="lt-num">{props.attached.length}</span> attached
          {props.maxReferences !== null && (
            <>
              {' '}
              · selected models take <span className="lt-num">{props.maxReferences}</span>
            </>
          )}
        </p>
      </div>

      {props.attached.length > 0 && (
        <ul className="lt-lab-attached" aria-label="Attached to the next run">
          {props.attached.map((entry, index) => (
            <li key={entry.key} className="lt-lab-pill">
              <span className="lt-lab-letter" aria-hidden="true">
                {castLabel(index)}
              </span>
              <span className="lt-lab-pill-name">
                <span className="lt-sr-only">{castLabel(index)}: </span>
                {entry.name}
              </span>
              <button
                type="button"
                className="lt-lab-pill-x"
                aria-label={`Detach ${entry.name}`}
                onClick={() => props.onDetach(entry.key)}
              >
                <span aria-hidden="true">×</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {over && (
        <p className="lt-alert">
          More references are attached than a selected model takes. Those models are greyed out
          until you detach some.
        </p>
      )}

      {props.frames && (
        <div className="lt-lab-frames">
          <FrameSlot
            label="First frame"
            hint="The clip starts on this image."
            value={props.frames.first}
            onChange={(next) => props.frames?.onChange('first', next)}
            workspaceId={props.workspaceId}
          />
          <FrameSlot
            label="Last frame"
            hint="The clip ends on this image."
            value={props.frames.last}
            onChange={(next) => props.frames?.onChange('last', next)}
            workspaceId={props.workspaceId}
          />
        </div>
      )}

      <h3 className="lt-lab-subhead">Saved in this workspace</h3>
      {props.references.kind === 'loading' && <Loading label="Reading saved references." rows={2} height="4.5rem" />}
      {props.references.kind === 'error' && props.references.quiet && (
        <p className="lt-label lt-faint lt-lab-note">{props.references.message}</p>
      )}
      {props.references.kind === 'error' && !props.references.quiet && (
        <div className="lt-alert" role="status">
          <p>{props.references.message}</p>
          <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={props.onReload}>
            Try again
          </button>
        </div>
      )}
      {props.references.kind === 'ready' && list.length === 0 && (
        <Empty title="No saved references yet">
          Add a character, set, prop or voice below, or make a sheet from a description. Saved
          references attach to any run with a label.
        </Empty>
      )}
      {list.length > 0 && (
        <ul className="lt-lab-refs">
          {list.map((reference) => {
            const on = attachedIds.has(reference.id);
            const image = reference.imageUrl !== null && displayable(reference.imageUrl) ? reference.imageUrl : null;
            const at = props.attached.findIndex((entry) => entry.refId === reference.id);
            return (
              <li key={reference.id} className="lt-lab-ref" data-on={on}>
                {image ? (
                  <img src={image} alt="" width={160} height={160} loading="lazy" />
                ) : (
                  <span className="lt-lab-ref-mark" aria-hidden="true">
                    {reference.kind === 'voice' ? 'Voice' : reference.kind.charAt(0).toUpperCase()}
                  </span>
                )}
                {on && (
                  <span className="lt-lab-letter lt-lab-ref-letter" aria-hidden="true">
                    {castLabel(at)}
                  </span>
                )}
                <span className="lt-lab-ref-body">
                  <span className="lt-lab-ref-name">{reference.label}</span>
                  <span className="lt-label lt-faint">{KINDS.find((entry) => entry.id === reference.kind)?.label}</span>
                  {reference.description && <span className="lt-lab-ref-desc lt-dim">{reference.description}</span>}
                </span>
                <span className="lt-lab-ref-actions">
                  <button
                    type="button"
                    className={on ? 'lt-btn lt-btn-quiet lt-btn-sm' : 'lt-btn lt-btn-ghost lt-btn-sm'}
                    aria-pressed={on}
                    onClick={() => {
                      if (on) {
                        const entry = props.attached.find((item) => item.refId === reference.id);
                        if (entry) props.onDetach(entry.key);
                      } else props.onAttach(reference);
                    }}
                  >
                    {on ? `Attached as ${castLabel(at)}` : 'Attach'}
                  </button>
                  <button
                    type="button"
                    className="lt-btn lt-btn-ghost lt-btn-sm"
                    aria-label={`Delete ${reference.label}`}
                    onClick={() => props.onDelete(reference)}
                  >
                    Delete
                  </button>
                </span>
              </li>
            );
          })}
        </ul>
      )}

      <details className="lt-lab-disclosure">
        <summary>Add a reference</summary>
        <form className="lt-lab-disclosure-body" noValidate onSubmit={(event) => void create(event)}>
          <fieldset className="lt-field">
            <legend>Kind</legend>
            <div className="lt-lab-chips">
              {KINDS.map((entry) => (
                <label key={entry.id} className="lt-lab-chip" data-on={kind === entry.id}>
                  <input
                    type="radio"
                    name={`${ids}-kind`}
                    checked={kind === entry.id}
                    onChange={() => setKind(entry.id)}
                  />
                  {entry.label}
                </label>
              ))}
            </div>
          </fieldset>
          <div className="lt-lab-fields">
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-label`}>Name</label>
              <input
                id={`${ids}-label`}
                className="lt-input"
                maxLength={80}
                value={label}
                onChange={(event) => setLabel(event.target.value)}
              />
            </div>
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-url`}>{kind === 'voice' ? 'Recording' : 'Image'}</label>
              <Dropzone
                key={kind === 'voice' ? 'audio' : 'image'}
                compact
                accept={kind === 'voice' ? ['audio'] : ['image']}
                workspaceId={props.workspaceId}
                onUploaded={(asset) => {
                  if (asset.url === null) return;
                  setUrl(asset.url);
                  setFormError(null);
                  if (label.trim() === '') setLabel(asset.name.slice(0, 80));
                }}
              />
              <input
                id={`${ids}-url`}
                className="lt-input lt-lab-input-sm"
                type="url"
                inputMode="url"
                placeholder="Or paste an https:// link"
                value={url}
                onChange={(event) => setUrl(event.target.value)}
              />
            </div>
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-desc`}>Description</label>
              <input
                id={`${ids}-desc`}
                className="lt-input"
                maxLength={400}
                placeholder={kind === 'voice' ? 'Low, dry, slight Glasgow accent' : 'What a model should keep the same'}
                value={description}
                onChange={(event) => setDescription(event.target.value)}
              />
            </div>
          </div>
          {kind === 'voice' && <p className="lt-field-hint lt-faint">A short, clean recording works best: 10 to 30 seconds, one speaker.</p>}
          {(formError ?? props.createError) && (
            <p className="lt-alert" role="alert">
              {formError ?? props.createError}
            </p>
          )}
          <div className="lt-cluster">
            <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm" aria-busy={props.creating}>
              {props.creating ? 'Saving' : 'Save the reference'}
            </button>
          </div>
        </form>
      </details>

      <details className="lt-lab-disclosure">
        <summary>Make a sheet</summary>
        <form
          className="lt-lab-disclosure-body"
          noValidate
          onSubmit={(event) => {
            event.preventDefault();
            if (sheetName.trim() === '') {
              setSheetFormError('Give it a name. The sheet prints it, and prompts call it with @.');
              return;
            }
            if (sheetText.trim() === '') {
              setSheetFormError('Describe who or what the sheet shows.');
              return;
            }
            if (sheetPhoto.trim() !== '' && !isHttpsUrl(sheetPhoto)) {
              setSheetFormError('Use a full https:// link for the photo, or leave it empty.');
              return;
            }
            setSheetFormError(null);
            const request: SheetRequest = {
              kind: sheetKind === 'set' ? 'location' : sheetKind,
              name: sheetName.trim(),
              description: sheetText.trim(),
              ...(sheetModel ? { model: sheetModel } : {}),
              ...(sheetPhoto.trim() ? { photoUrl: sheetPhoto.trim(), invented: sheetInvented } : {}),
            };
            props.onSheet(request);
          }}
        >
          <fieldset className="lt-field">
            <legend>Sheet</legend>
            <div className="lt-lab-sheet-kinds">
              {SHEET_TEMPLATES.map((template) => (
                <label key={template.kind} className="lt-lab-sheet-kind" data-on={sheetKind === template.kind}>
                  <input
                    type="radio"
                    name={`${ids}-sheet`}
                    checked={sheetKind === template.kind}
                    onChange={() => setSheetKind(template.kind)}
                  />
                  <span className="lt-lab-sheet-diagram" data-kind={template.kind} aria-hidden="true">
                    <span />
                    <span />
                    <span />
                  </span>
                  <span className="lt-lab-sheet-name">{template.name}</span>
                  <span className="lt-faint lt-lab-sheet-desc">
                    {template.kind === 'character'
                      ? 'Front, back and face on mid-grey.'
                      : template.kind === 'set'
                        ? 'The empty location, wide 3/4 view.'
                        : 'Front 3/4 and top-down on mid-grey.'}
                  </span>
                </label>
              ))}
            </div>
          </fieldset>
          <div className="lt-lab-fields">
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-sheet-name`}>Name</label>
              <input id={`${ids}-sheet-name`} className="lt-input" maxLength={80} value={sheetName} onChange={(event) => setSheetName(event.target.value)} />
            </div>
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-sheet-text`}>Description</label>
              <textarea
                id={`${ids}-sheet-text`}
                className="lt-input lt-lab-textarea"
                rows={2}
                maxLength={600}
                value={sheetText}
                placeholder={
                  sheetKind === 'character'
                    ? 'Mara, 30s, short bleached hair, oversized green work jacket'
                    : sheetKind === 'set'
                      ? 'A 24-hour laundromat at 3am, green tile, one flickering tube'
                      : 'A matte black thermos with a cork lid and a printed orange logo'
                }
                onChange={(event) => setSheetText(event.target.value)}
              />
            </div>
            <div className="lt-field lt-lab-wide">
              <label htmlFor={`${ids}-sheet-photo`}>
                Photo <span className="lt-faint">optional</span>
              </label>
              <Dropzone
                compact
                accept={['image']}
                workspaceId={props.workspaceId}
                onUploaded={(asset) => {
                  if (asset.url !== null) setSheetPhoto(asset.url);
                }}
              />
              <input
                id={`${ids}-sheet-photo`}
                className="lt-input lt-lab-input-sm"
                type="url"
                inputMode="url"
                placeholder="Or paste an https:// link"
                value={sheetPhoto}
                onChange={(event) => setSheetPhoto(event.target.value)}
              />
              {sheetPhoto.trim() !== '' && sheetKind === 'character' && (
                <label className="lt-field-hint">
                  <input type="checkbox" checked={sheetInvented} onChange={(event) => setSheetInvented(event.target.checked)} /> The photo shows an invented
                  character. A real person needs their consent, recorded in Cast.
                </label>
              )}
            </div>
            <div className="lt-field">
              <label htmlFor={`${ids}-sheet-model`}>Model</label>
              <select
                id={`${ids}-sheet-model`}
                className="lt-select"
                value={sheetModel}
                onChange={(event) => setSheetModel(event.target.value)}
              >
                {SHEET_MODELS.map((id) => (
                  <option key={id} value={id}>
                    {MODELS_BY_ID.get(id)?.name}
                  </option>
                ))}
              </select>
            </div>
          </div>
          {(sheetFormError ?? props.sheetError) && (
            <p className="lt-alert" role="alert">
              {sheetFormError ?? props.sheetError}
            </p>
          )}
          <div className="lt-cluster">
            <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm" aria-busy={props.sheeting}>
              {props.sheeting ? 'Starting' : sheetPrice ? `Make the sheet · ${formatUsd(sheetPrice.usd)}` : 'Make the sheet'}
            </button>
            <span className="lt-label lt-faint">The element is in Cast now. Its sheet shows up in Compare: keep the take you like.</span>
          </div>
        </form>
      </details>
    </section>
  );
}
