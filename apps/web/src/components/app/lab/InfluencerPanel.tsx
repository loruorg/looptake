/**
 * The influencer builder: a character from a type and its traits, or from a photo, rendered as a
 * character sheet (front, back and face) with the Cast & Sets template. A sheet saves as a
 * character reference, and "Put in motion" opens Video with it attached.
 *
 * Run renders the batch: one sheet run per sheet, on the image model picked here. The Lab polls
 * them with every other run; this panel shows the ones it started.
 */
import { useId, useState } from 'react';
import type { CSSProperties } from 'react';
import { formatUsd } from '../../../lib/catalog';
import { estimateRun } from '../../../lib/director';
import type { CharacterType, InfluencerFields, LabRun, Reference, Trait, TraitName } from '../../../lib/lab';
import {
  CHARACTER_TYPES,
  EMPTY_INFLUENCER,
  INFLUENCER_TRAITS,
  MAX_BATCH,
  describeInfluencer,
  randomInfluencer,
} from '../../../lib/lab';
import { LoopMark } from '../ScreenState.tsx';
import { SHEET_MODELS } from './Cast';
import { PictureField } from './ToolParts';
import { MODELS_BY_ID, clock, displayable, safeHref } from './shared';

/** A sheet this panel started: its run, and the name and description it was rendered with. */
export interface CastSheet {
  runId: string;
  /** The element the sheet is of. */
  elementId: string;
  name: string;
  description: string;
}

export interface CastState {
  fields: InfluencerFields;
  /** Newest first. */
  sheets: CastSheet[];
  /** Saved characters, by sheet image URL. */
  saved: Record<string, Reference>;
}

export function emptyCast(): CastState {
  return { fields: { ...EMPTY_INFLUENCER, model: SHEET_MODELS[0] ?? '' }, sheets: [], saved: {} };
}

/** Swatches for the hair colours, by trait id. */
const HAIR_SWATCH: Record<string, string> = {
  black: '#1c1c1f',
  'dark-brown': '#3b2a20',
  brown: '#6b4a33',
  auburn: '#7a3a22',
  copper: '#b4562a',
  blonde: '#d9b46a',
  platinum: '#ece4d0',
  grey: '#a8a8ae',
  pink: '#f7b6c9',
  lavender: '#c8b6ff',
  blue: '#2e6bff',
  green: '#9fe5c2',
};

const GROUPS: readonly { readonly name: Exclude<TraitName, 'skin' | 'hairColour'>; readonly label: string }[] = [
  { name: 'gender', label: 'Gender' },
  { name: 'age', label: 'Age' },
  { name: 'build', label: 'Build' },
  { name: 'hair', label: 'Hairstyle' },
  { name: 'outfit', label: 'Outfit' },
  { name: 'vibe', label: 'Vibe' },
];

/** A small drawing of each character type: soft and real, styled, or unreal. */
function TypeArt({ type }: { readonly type: CharacterType }) {
  if (type === 'natural') {
    return (
      <svg viewBox="0 0 64 64" aria-hidden="true">
        <path d="M14 64c2-12 9-18 18-18s16 6 18 18z" fill="#cfe3d6" />
        <circle cx="32" cy="30" r="12" fill="#e7c2a4" />
        <path d="M20 29c0-9 5-14 12-14s12 5 12 14c-3-5-7-7-12-7s-9 2-12 7z" fill="#6b4a3a" />
      </svg>
    );
  }
  if (type === 'bold') {
    return (
      <svg viewBox="0 0 64 64" aria-hidden="true">
        <path d="M12 64c2-12 10-18 20-18s18 6 20 18z" fill="#1c1c1f" />
        <circle cx="32" cy="30" r="12" fill="#c58a5f" />
        <path d="M18 34V24c0-8 6-12 14-12s14 4 14 12v10h-4v-8c-6 0-14-2-18-6-2 3-2 8-2 14z" fill="#1c1c1f" />
        <path d="M28 36c2 1.5 6 1.5 8 0" stroke="#d1344d" strokeWidth="2.5" strokeLinecap="round" fill="none" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 64 64" aria-hidden="true">
      <path d="M12 64c2-12 10-18 20-18s18 6 20 18z" fill="#c8b6ff" />
      <circle cx="32" cy="32" r="12" fill="#9fe5c2" />
      <path d="M22 24l-4-14 8 8 6-12 6 12 8-8-4 14c-4-3-6-4-10-4s-6 1-10 4z" fill="#ff8fb8" />
      <circle cx="27" cy="31" r="4" fill="#fff" stroke="#1c1c1f" strokeWidth="2" />
      <circle cx="37" cy="31" r="4" fill="#fff" stroke="#1c1c1f" strokeWidth="2" />
      <circle cx="27" cy="31" r="1.4" fill="#1c1c1f" />
      <circle cx="37" cy="31" r="1.4" fill="#1c1c1f" />
    </svg>
  );
}

/** One trait as a row of chips. Pressing the chosen one again clears it. */
function TraitChips({
  label,
  options,
  value,
  onChange,
  swatches,
}: {
  readonly label: string;
  readonly options: readonly Trait[];
  readonly value: string;
  readonly onChange: (next: string) => void;
  readonly swatches?: Record<string, string>;
}) {
  return (
    <fieldset className="lt-field lt-cast-trait">
      <legend>{label}</legend>
      <div className="lt-lab-chips" role="group">
        {options.map((option) => (
          <button
            key={option.id}
            type="button"
            className="lt-lab-chip"
            data-on={value === option.id}
            aria-pressed={value === option.id}
            onClick={() => onChange(value === option.id ? '' : option.id)}
          >
            {swatches?.[option.id] && (
              <span className="lt-cast-dot" style={{ '--lt-swatch': swatches[option.id] } as CSSProperties} aria-hidden="true" />
            )}
            {option.label}
          </button>
        ))}
      </div>
    </fieldset>
  );
}

/** One rendered sheet: the image, or its progress, and what to do with it. */
function SheetCard({
  sheet,
  run,
  now,
  saved,
  onSave,
  onMotion,
}: {
  readonly sheet: CastSheet;
  readonly run: LabRun | undefined;
  readonly now: number;
  readonly saved: Reference | null;
  readonly onSave: (url: string) => Promise<Reference | null>;
  readonly onMotion: (reference: Reference) => void;
}) {
  const [busy, setBusy] = useState(false);
  const item = run?.items[0];
  const output = item?.outputs.find((entry) => entry.kind === 'image') ?? null;
  const status = item?.status ?? run?.status ?? 'queued';
  const started = Date.parse(item?.startedAt ?? run?.createdAt ?? '');
  const href = output ? safeHref(output.url) : null;

  async function save(): Promise<Reference | null> {
    if (saved || !output) return saved;
    setBusy(true);
    try {
      return await onSave(output.url);
    } finally {
      setBusy(false);
    }
  }

  return (
    <li className="lt-cast-sheet" data-status={status}>
      <div className="lt-cast-sheet-frame">
        {output && displayable(output.url) ? (
          <a href={href ?? undefined} target="_blank" rel="noopener noreferrer" aria-label={`Open the ${sheet.name} sheet`}>
            <img src={output.url} alt={`${sheet.name} character sheet`} width={output.width ?? 1536} height={output.height ?? 864} loading="lazy" />
          </a>
        ) : status === 'failed' ? (
          <span className="lt-cast-sheet-wait lt-faint">The sheet failed.</span>
        ) : output && href ? (
          <a className="lt-cast-sheet-wait" href={href} target="_blank" rel="noopener noreferrer">
            Open the sheet
          </a>
        ) : (
          <span className="lt-cast-sheet-wait" aria-label="Rendering">
            <span className="lt-cast-sheet-ghost" aria-hidden="true">
              <span />
              <span />
              <span />
            </span>
            {status === 'running' && (
              <span className="lt-label lt-dim">
                <LoopMark /> {Number.isFinite(started) ? <span className="lt-num">{clock(now - started)}</span> : 'Rendering'}
              </span>
            )}
          </span>
        )}
      </div>
      <div className="lt-cast-sheet-body">
        <p className="lt-cast-sheet-name">
          <span>{sheet.name}</span>
          {saved && <span className="lt-badge lt-badge-good">Saved</span>}
        </p>
        {status === 'failed' && (
          <p className="lt-lab-cell-error lt-label">{item?.error ? `${item.error} ` : ''}Nothing was charged.</p>
        )}
        {output && (
          <div className="lt-cluster">
            <button
              type="button"
              className="lt-btn lt-btn-primary lt-btn-sm"
              aria-busy={busy}
              onClick={async () => {
                const reference = await save();
                if (reference) onMotion(reference);
              }}
            >
              Put in motion
            </button>
            {!saved && (
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" aria-busy={busy} onClick={() => void save()}>
                Save as character
              </button>
            )}
            {href && (
              <a className="lt-btn lt-btn-ghost lt-btn-sm" href={href} download target="_blank" rel="noopener noreferrer">
                Download
              </a>
            )}
          </div>
        )}
      </div>
    </li>
  );
}

interface Props {
  readonly state: CastState;
  readonly onFields: (patch: Partial<InfluencerFields>) => void;
  readonly runs: Readonly<Record<string, LabRun>>;
  readonly now: number;
  readonly onSave: (sheet: CastSheet, url: string) => Promise<Reference | null>;
  readonly onMotion: (reference: Reference) => void;
  readonly saveError: string | null;
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
}

export default function InfluencerPanel({ state, onFields, runs, now, onSave, onMotion, saveError, workspaceId }: Props) {
  const ids = useId();
  const fields = state.fields;
  const model = MODELS_BY_ID.get(fields.model) ?? null;
  const each = model ? estimateRun([model], { kind: 'image', count: 1 }).usd : null;
  const description = describeInfluencer(fields);

  return (
    <section className="lt-panel lt-lab-panel lt-cast" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Influencer</h2>
        <p className="lt-dim">Build a character, render its sheet, save it, then put it in motion.</p>
      </div>

      <div className="lt-cast-grid">
        <div className="lt-cast-build">
          <div className="lt-cast-name-row">
            <div className="lt-field">
              <label htmlFor={`${ids}-name`}>Name</label>
              <input
                id={`${ids}-name`}
                className="lt-input"
                maxLength={40}
                placeholder="Mara"
                value={fields.name}
                onChange={(event) => onFields({ name: event.target.value })}
              />
            </div>
            <button
              type="button"
              className="lt-btn lt-btn-quiet lt-cast-shuffle"
              onClick={() => onFields(randomInfluencer(fields))}
              title="Pick every trait and a name at random"
            >
              <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
                <path
                  d="M16 3h5v5M4 20 21 3M21 16v5h-5M15 15l6 6M4 4l5 5"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
              Randomize
            </button>
          </div>

          <PictureField
            id={`${ids}-photo`}
            label="Photo"
            hint="A face to base the character on. Without one, the traits decide."
            value={fields.photo}
            onChange={(photo) => onFields({ photo })}
            picks={[]}
            optional
            workspaceId={workspaceId}
          />
          {fields.photo.trim() !== '' && (
            <label className="lt-field-hint">
              <input type="checkbox" checked={fields.invented} onChange={(event) => onFields({ invented: event.target.checked })} /> The photo shows an
              invented character, not a real person. A real person needs their consent, recorded in Cast.
            </label>
          )}

          <fieldset className="lt-field">
            <legend>Character type</legend>
            <div className="lt-cast-types">
              {CHARACTER_TYPES.map((type) => (
                <label key={type.id} className="lt-cast-type" data-on={fields.type === type.id} data-type={type.id}>
                  <input type="radio" name={`${ids}-type`} checked={fields.type === type.id} onChange={() => onFields({ type: type.id })} />
                  <span className="lt-cast-type-art">
                    <TypeArt type={type.id} />
                  </span>
                  <span className="lt-cast-type-name">{type.label}</span>
                  <span className="lt-cast-type-summary lt-faint">{type.summary}</span>
                </label>
              ))}
            </div>
          </fieldset>

          {GROUPS.slice(0, 3).map((group) => (
            <TraitChips
              key={group.name}
              label={group.label}
              options={INFLUENCER_TRAITS[group.name]}
              value={fields[group.name]}
              onChange={(next) => onFields({ [group.name]: next } as Partial<InfluencerFields>)}
            />
          ))}

          <fieldset className="lt-field lt-cast-trait">
            <legend>Skin tone</legend>
            <div className="lt-cast-skins" role="group">
              {INFLUENCER_TRAITS.skin.map((tone) => (
                <button
                  key={tone.id}
                  type="button"
                  className="lt-cast-skin"
                  aria-pressed={fields.skin === tone.id}
                  aria-label={tone.label}
                  title={tone.label}
                  style={{ '--lt-swatch': tone.swatch } as CSSProperties}
                  onClick={() => onFields({ skin: fields.skin === tone.id ? '' : tone.id })}
                />
              ))}
            </div>
          </fieldset>

          {GROUPS.slice(3, 4).map((group) => (
            <TraitChips
              key={group.name}
              label={group.label}
              options={INFLUENCER_TRAITS[group.name]}
              value={fields[group.name]}
              onChange={(next) => onFields({ [group.name]: next } as Partial<InfluencerFields>)}
            />
          ))}

          <TraitChips
            label="Hair colour"
            options={INFLUENCER_TRAITS.hairColour}
            value={fields.hairColour}
            onChange={(hairColour) => onFields({ hairColour })}
            swatches={HAIR_SWATCH}
          />

          {GROUPS.slice(4).map((group) => (
            <TraitChips
              key={group.name}
              label={group.label}
              options={INFLUENCER_TRAITS[group.name]}
              value={fields[group.name]}
              onChange={(next) => onFields({ [group.name]: next } as Partial<InfluencerFields>)}
            />
          ))}

          <div className="lt-field">
            <label htmlFor={`${ids}-details`}>
              Details <span className="lt-faint">optional</span>
            </label>
            <textarea
              id={`${ids}-details`}
              className="lt-input lt-lab-textarea"
              rows={2}
              maxLength={400}
              placeholder="Freckles, a gold nose ring, a denim jacket covered in pins"
              value={fields.details}
              onChange={(event) => onFields({ details: event.target.value })}
            />
          </div>

          <div className="lt-cast-run">
            <div className="lt-field">
              <span className="lt-cast-run-label" id={`${ids}-batch`}>
                Sheets
              </span>
              <div className="lt-cast-stepper" role="group" aria-labelledby={`${ids}-batch`}>
                <button
                  type="button"
                  className="lt-btn lt-btn-ghost lt-btn-sm"
                  aria-label="One sheet fewer"
                  disabled={fields.batch <= 1}
                  onClick={() => onFields({ batch: Math.max(1, fields.batch - 1) })}
                >
                  −
                </button>
                <span className="lt-num" aria-live="polite">
                  {fields.batch} / {MAX_BATCH}
                </span>
                <button
                  type="button"
                  className="lt-btn lt-btn-ghost lt-btn-sm"
                  aria-label="One sheet more"
                  disabled={fields.batch >= MAX_BATCH}
                  onClick={() => onFields({ batch: Math.min(MAX_BATCH, fields.batch + 1) })}
                >
                  +
                </button>
              </div>
            </div>
            <div className="lt-field">
              <label htmlFor={`${ids}-model`}>Model</label>
              <select id={`${ids}-model`} className="lt-select" value={fields.model} onChange={(event) => onFields({ model: event.target.value })}>
                {SHEET_MODELS.map((id) => (
                  <option key={id} value={id}>
                    {MODELS_BY_ID.get(id)?.name}
                  </option>
                ))}
              </select>
            </div>
          </div>
          {each !== null && (
            <p className="lt-field-hint lt-faint">
              {formatUsd(each)} a sheet. Run renders <span className="lt-num">{fields.batch}</span>, each a take of the same character.
            </p>
          )}

          <details className="lt-lab-preview">
            <summary>Sheet description</summary>
            <pre className="lt-mono">{description}</pre>
          </details>
        </div>

        <div className="lt-cast-sheets" aria-live="polite">
          <h3 className="lt-lab-subhead">Sheets</h3>
          {saveError && (
            <p className="lt-alert" role="alert">
              {saveError}
            </p>
          )}
          {state.sheets.length === 0 ? (
            <ol className="lt-cast-how">
              <li>
                <span className="lt-cast-how-art" data-step="build" aria-hidden="true">
                  <TypeArt type={fields.type} />
                </span>
                <span>
                  <strong>Build</strong> Pick a type and traits, or add a photo.
                </span>
              </li>
              <li>
                <span className="lt-cast-how-art" data-step="sheet" aria-hidden="true">
                  <span className="lt-lab-sheet-diagram" data-kind="character">
                    <span />
                    <span />
                    <span />
                  </span>
                </span>
                <span>
                  <strong>Sheet</strong> Run renders front, back and face on grey.
                </span>
              </li>
              <li>
                <span className="lt-cast-how-art" data-step="motion" aria-hidden="true">
                  <svg viewBox="0 0 24 24" width="28" height="28">
                    <path d="M8 5v14l11-7z" fill="currentColor" />
                  </svg>
                </span>
                <span>
                  <strong>Motion</strong> Save it, then put it in a video as a reference.
                </span>
              </li>
            </ol>
          ) : (
            <ul className="lt-cast-sheet-list">
              {state.sheets.map((sheet) => {
                const run = runs[sheet.runId];
                const url = run?.items[0]?.outputs[0]?.url;
                return (
                  <SheetCard
                    key={sheet.runId}
                    sheet={sheet}
                    run={run}
                    now={now}
                    saved={url ? (state.saved[url] ?? null) : null}
                    onSave={(imageUrl) => onSave(sheet, imageUrl)}
                    onMotion={onMotion}
                  />
                );
              })}
            </ul>
          )}
        </div>
      </div>
    </section>
  );
}
