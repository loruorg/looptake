/**
 * One element: its pictures by view, the model sheet (render one, keep the take you like), its
 * words (name, handle, description, persona), its voice (a stock voice or a recording to clone,
 * and a preview), its versions (restore any), a likeness check, consent, and delete.
 */
import { useEffect, useId, useState } from 'react';
import type { FormEvent } from 'react';
import {
  KIND_LABELS,
  VIEW_LABELS,
  addImage,
  checkLikeness,
  deleteElement,
  editElement,
  listVersions,
  previewVoice,
  renderSheet,
  withdrawConsent,
} from '../../../lib/elements';
import type { Element, Likeness } from '../../../lib/elements';
import { apiErrorMessage } from '../../../lib/api';
import type { LabRun } from '../../../lib/lab';
import { CATALOG } from '../../../data/catalog.gen';
import Confirm from '../Confirm';
import { dateLabel } from '../format';
import { displayable } from '../media';
import { useLoad } from '../useLoad';
import { settled, useRun } from './useRun';

const SPEECH = CATALOG.models.filter((model) => model.kind === 'speech' && (model.voices?.length ?? 0) > 0);
const CLONERS = CATALOG.models.filter((model) => model.kind === 'speech' && model.voiceCloning);
const STYLES = ['photoreal', 'anime', 'chibi', '3d', 'clay', 'cartoon', 'comic'] as const;

export interface ElementDetailProps {
  readonly element: Element;
  /** A sheet run started elsewhere (the builder), to follow here. */
  readonly sheetRun?: LabRun | null;
  readonly onChanged: (element: Element) => void;
  readonly onDeleted: (id: string) => void;
}

export default function ElementDetail({ element, sheetRun = null, onChanged, onDeleted }: ElementDetailProps) {
  const id = useId();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [sheet, setSheet] = useState<LabRun | null>(sheetRun);
  const [style, setStyle] = useState<string>(element.tags.find((tag) => (STYLES as readonly string[]).includes(tag)) ?? '');
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<unknown>(null);
  useEffect(() => setSheet(sheetRun), [sheetRun]);
  const watched = useRun(sheet);
  const versions = useLoad((signal) => listVersions(element.id, signal), [element.id, element.version]);

  async function act(work: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (cause) {
      setError(apiErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  }

  const takes = (watched?.items ?? []).filter((item) => item.status === 'succeeded' && item.outputs.some((output) => output.kind === 'image'));
  const visual = element.kind !== 'voice';

  return (
    <article className="lt-el-detail" aria-labelledby={`${id}-name`}>
      <header className="lt-el-detail-head">
        <div>
          <h2 id={`${id}-name`}>{element.name}</h2>
          <p className="lt-dim">
            @{element.handle} · {KIND_LABELS[element.kind]} · version {element.version}
            {element.subject === 'real_person' && ` · real person, consent ${element.consentStatus ?? 'unrecorded'}`}
          </p>
        </div>
        <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => void navigator.clipboard?.writeText(`@${element.handle}`)}>
          Copy @{element.handle}
        </button>
      </header>

      {visual && (
        <section aria-label="Pictures">
          {element.images.length === 0 ? (
            <p className="lt-dim">No pictures yet. Render a model sheet below, or add pictures by hand.</p>
          ) : (
            <ul className="lt-el-views">
              {element.images.map((image) => (
                <li key={image.url} data-view={image.view}>
                  {displayable(image.url) ? <img src={image.url} alt={`${element.name}, ${VIEW_LABELS[image.view]}`} loading="lazy" /> : <a href={image.url}>{image.url}</a>}
                  <span className="lt-dim">{image.label ?? VIEW_LABELS[image.view]}</span>
                </li>
              ))}
            </ul>
          )}
          <div className="lt-el-row">
            <div className="lt-field">
              <label htmlFor={`${id}-style`}>Sheet style</label>
              <select id={`${id}-style`} className="lt-select" value={style} onChange={(event) => setStyle(event.target.value)}>
                <option value="">From the description</option>
                {STYLES.map((option) => (
                  <option key={option} value={option}>
                    {option === '3d' ? '3D' : option[0].toUpperCase() + option.slice(1)}
                  </option>
                ))}
              </select>
            </div>
            <button
              type="button"
              className="lt-btn lt-btn-primary"
              disabled={busy || !element.consentPermitsRender || (watched !== null && !settled(watched))}
              onClick={() => void act(async () => setSheet(await renderSheet(element.id, style ? { style } : {})))}
            >
              {watched !== null && !settled(watched) ? 'Rendering the sheet…' : 'Render a model sheet'}
            </button>
          </div>
          {takes.length > 0 && (
            <ul className="lt-el-takes" aria-label="Sheet takes">
              {takes.map((item) => {
                const url = item.outputs.find((output) => output.kind === 'image')?.url ?? '';
                const kept = element.images.some((image) => image.url === url);
                return (
                  <li key={item.id}>
                    {displayable(url) && <img src={url} alt="A sheet take" loading="lazy" />}
                    <button
                      type="button"
                      className="lt-btn lt-btn-quiet lt-btn-sm"
                      disabled={busy || kept}
                      onClick={() => void act(async () => onChanged(await addImage(element.id, { itemId: item.id }, 'sheet', true)))}
                    >
                      {kept ? 'This is the sheet' : 'Use this sheet'}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
          {watched?.items.some((item) => item.status === 'failed') && <p className="lt-field-msg">{watched.items.find((item) => item.error)?.error ?? 'The sheet failed.'}</p>}
        </section>
      )}

      <Words element={element} busy={busy} act={act} onChanged={onChanged} />
      <Voice element={element} busy={busy} act={act} onChanged={onChanged} />
      {visual && <Check element={element} />}

      <section aria-labelledby={`${id}-versions`}>
        <h3 id={`${id}-versions`}>Versions</h3>
        <p className="lt-dim">Every edit is a new version. A production keeps the version it was shot with.</p>
        <ol className="lt-el-versions">
          {(versions.data ?? []).map((version) => (
            <li key={version.version}>
              <span>
                <strong>Version {version.version}</strong>
                <span className="lt-dim"> · {version.createdAt ? dateLabel(version.createdAt) : ''} {version.note && `· ${version.note}`}</span>
              </span>
              {version.version !== element.version && (
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  disabled={busy}
                  onClick={() => void act(async () => onChanged(await editElement(element.id, { restoreVersion: version.version })))}
                >
                  Restore
                </button>
              )}
            </li>
          ))}
        </ol>
      </section>

      {element.subject === 'real_person' && element.consentStatus === 'attested' && (
        <section aria-label="Consent">
          <button
            type="button"
            className="lt-btn lt-btn-quiet lt-btn-sm"
            disabled={busy}
            onClick={() => void act(async () => {
              await withdrawConsent(element.id, 'Withdrawn in Cast.');
              onChanged({ ...element, consentStatus: 'withdrawn', consentPermitsRender: false });
            })}
          >
            Withdraw consent
          </button>
          <p className="lt-field-hint">Stops every new run that mentions @{element.handle}. Takes already made stay.</p>
        </section>
      )}

      {error && <p className="lt-field-msg" role="alert">{error}</p>}
      <button type="button" className="lt-btn lt-btn-danger lt-btn-sm" onClick={() => setDeleting(true)}>
        Delete {element.name}
      </button>
      <Confirm
        open={deleting}
        title={`Delete ${element.name}?`}
        confirmLabel="Delete"
        busyLabel="Deleting…"
        tone="danger"
        busy={busy}
        error={deleteError}
        onCancel={() => setDeleting(false)}
        onConfirm={() =>
          void (async () => {
            setBusy(true);
            setDeleteError(null);
            try {
              await deleteElement(element.id);
              setDeleting(false);
              onDeleted(element.id);
            } catch (cause) {
              setDeleteError(cause);
            } finally {
              setBusy(false);
            }
          })()
        }
      >
        Every version goes. Prompts that mention @{element.handle} keep the text as written.
      </Confirm>
    </article>
  );
}

interface PartProps {
  readonly element: Element;
  readonly busy: boolean;
  readonly act: (work: () => Promise<void>) => Promise<void>;
  readonly onChanged: (element: Element) => void;
}

function Words({ element, busy, act, onChanged }: PartProps) {
  const id = useId();
  const [name, setName] = useState(element.name);
  const [handle, setHandle] = useState(element.handle);
  const [description, setDescription] = useState(element.description);
  const [persona, setPersona] = useState(element.persona);
  const [tags, setTags] = useState(element.tags.join(', '));
  useEffect(() => {
    setName(element.name);
    setHandle(element.handle);
    setDescription(element.description);
    setPersona(element.persona);
    setTags(element.tags.join(', '));
  }, [element]);
  const changed =
    name !== element.name || handle !== element.handle || description !== element.description || persona !== element.persona || tags !== element.tags.join(', ');

  function save(event: FormEvent) {
    event.preventDefault();
    void act(async () => {
      const content =
        name !== element.name || description !== element.description || persona !== element.persona || tags !== element.tags.join(', ');
      onChanged(
        await editElement(element.id, {
          ...(handle !== element.handle ? { handle } : {}),
          ...(content
            ? {
                name,
                description,
                persona,
                tags: tags.split(',').map((tag) => tag.trim()).filter(Boolean),
                basedOn: element.version,
              }
            : {}),
        }),
      );
    });
  }

  return (
    <form className="lt-el-form" onSubmit={save} aria-label="Words">
      <div className="lt-el-menus">
        <div className="lt-field">
          <label htmlFor={`${id}-name`}>Name</label>
          <input id={`${id}-name`} className="lt-input" maxLength={80} value={name} onChange={(event) => setName(event.target.value)} />
        </div>
        <div className="lt-field">
          <label htmlFor={`${id}-handle`}>Handle</label>
          <input id={`${id}-handle`} className="lt-input" maxLength={32} value={handle} onChange={(event) => setHandle(event.target.value.toLowerCase())} />
        </div>
      </div>
      <div className="lt-field">
        <label htmlFor={`${id}-description`}>Description</label>
        <textarea id={`${id}-description`} className="lt-input" rows={3} maxLength={2000} value={description} onChange={(event) => setDescription(event.target.value)} />
        <p className="lt-field-hint">What a prompt receives where @{element.handle} is.</p>
      </div>
      {element.kind === 'character' && (
        <div className="lt-field">
          <label htmlFor={`${id}-persona`}>Persona</label>
          <textarea id={`${id}-persona`} className="lt-input" rows={2} maxLength={2000} value={persona} onChange={(event) => setPersona(event.target.value)} />
          <p className="lt-field-hint">How they talk and behave, and their running jokes. Script writers read it.</p>
        </div>
      )}
      <div className="lt-field">
        <label htmlFor={`${id}-tags`}>Tags</label>
        <input id={`${id}-tags`} className="lt-input" value={tags} onChange={(event) => setTags(event.target.value)} />
      </div>
      <button type="submit" className="lt-btn lt-btn-quiet" disabled={busy || !changed}>
        Save as version {element.currentVersion + 1}
      </button>
    </form>
  );
}

function Voice({ element, busy, act, onChanged }: PartProps) {
  const id = useId();
  const voice = element.voice;
  const [model, setModel] = useState(voice?.source === 'stock' ? voice.model : SPEECH[0]?.id ?? '');
  const [stock, setStock] = useState(voice?.source === 'stock' ? voice.voice : '');
  const [sample, setSample] = useState(voice?.source === 'clone' ? voice.sampleUrl : '');
  const [cloner, setCloner] = useState(voice?.source === 'clone' ? voice.model ?? '' : '');
  const [preview, setPreview] = useState<LabRun | null>(null);
  const heard = useRun(preview);
  const audio = heard?.items.flatMap((item) => item.outputs).find((output) => output.kind === 'audio')?.url ?? null;
  const voices = SPEECH.find((entry) => entry.id === model)?.voices ?? [];
  if (element.kind !== 'character' && element.kind !== 'voice') return null;

  return (
    <section className="lt-el-form" aria-labelledby={`${id}-voice`}>
      <h3 id={`${id}-voice`}>Voice</h3>
      <p className="lt-dim">
        {voice === null
          ? 'No voice yet.'
          : voice.source === 'stock'
            ? `${voice.voice} on ${SPEECH.find((entry) => entry.id === voice.model)?.name ?? voice.model}.`
            : 'A recording, cloned at speech time.'}
      </p>
      <div className="lt-el-menus">
        <div className="lt-field">
          <label htmlFor={`${id}-model`}>Speech model</label>
          <select id={`${id}-model`} className="lt-select" value={model} onChange={(event) => setModel(event.target.value)}>
            {SPEECH.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.name}
              </option>
            ))}
          </select>
        </div>
        <div className="lt-field">
          <label htmlFor={`${id}-stock`}>Voice</label>
          <select id={`${id}-stock`} className="lt-select" value={stock} onChange={(event) => setStock(event.target.value)}>
            <option value="">Choose</option>
            {voices.map((entry) => (
              <option key={entry} value={entry}>
                {entry}
              </option>
            ))}
          </select>
        </div>
      </div>
      <button
        type="button"
        className="lt-btn lt-btn-quiet lt-btn-sm"
        disabled={busy || stock === ''}
        onClick={() => void act(async () => onChanged(await editElement(element.id, { voice: { model, voice: stock }, note: 'A stock voice.' })))}
      >
        Use this voice
      </button>
      {CLONERS.length > 0 && (
        <div className="lt-el-menus">
          <div className="lt-field">
            <label htmlFor={`${id}-sample`}>Or clone a recording (link)</label>
            <input id={`${id}-sample`} className="lt-input" type="url" value={sample} onChange={(event) => setSample(event.target.value)} />
          </div>
          <div className="lt-field">
            <label htmlFor={`${id}-cloner`}>Cloning model</label>
            <select id={`${id}-cloner`} className="lt-select" value={cloner} onChange={(event) => setCloner(event.target.value)}>
              <option value="">Chosen at speech time</option>
              {CLONERS.map((entry) => (
                <option key={entry.id} value={entry.id}>
                  {entry.name}
                </option>
              ))}
            </select>
          </div>
          <button
            type="button"
            className="lt-btn lt-btn-quiet lt-btn-sm"
            disabled={busy || !sample.startsWith('https://')}
            onClick={() =>
              void act(async () =>
                onChanged(await editElement(element.id, { voice: { sampleUrl: sample, ...(cloner ? { model: cloner } : {}) }, note: 'A cloned voice.' })),
              )
            }
          >
            Clone this recording
          </button>
        </div>
      )}
      {voice !== null && (
        <div className="lt-el-row">
          <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" disabled={busy || (heard !== null && !settled(heard))} onClick={() => void act(async () => setPreview(await previewVoice(element.id)))}>
            {heard !== null && !settled(heard) ? 'Speaking…' : 'Hear it'}
          </button>
          {audio && <audio controls src={audio} />}
        </div>
      )}
    </section>
  );
}

function Check({ element }: { readonly element: Element }) {
  const id = useId();
  const [url, setUrl] = useState('');
  const [result, setResult] = useState<Likeness | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  if (element.images.length === 0) return null;

  async function check(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      setResult(await checkLikeness(element.id, url.trim()));
    } catch (cause) {
      setError(apiErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className="lt-el-form" onSubmit={(event) => void check(event)} aria-labelledby={`${id}-check`}>
      <h3 id={`${id}-check`}>Check a take</h3>
      <div className="lt-field">
        <label htmlFor={`${id}-url`}>Picture or frame (a link)</label>
        <input id={`${id}-url`} className="lt-input" type="url" value={url} onChange={(event) => setUrl(event.target.value)} />
      </div>
      <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm" disabled={busy || !url.startsWith('https://')}>
        {busy ? 'Comparing…' : 'Compare with the identity'}
      </button>
      {result && (
        <p role="status">
          <strong className="lt-num">{result.score}</strong> of 100, {result.consistent ? 'the same design' : 'not the same design'}.
          {result.differences.length > 0 && ` ${result.differences.join('. ')}.`}
        </p>
      )}
      {error && <p className="lt-field-msg" role="alert">{error}</p>}
    </form>
  );
}
