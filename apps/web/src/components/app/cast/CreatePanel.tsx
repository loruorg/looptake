/**
 * The ways to make an element: the cast builder, photos, a sentence, a script, the starter cast,
 * and by hand. Each ends by handing the new element (and, for the builder, its sheet run) to the
 * screen.
 */
import { useId, useState } from 'react';
import type { FormEvent } from 'react';
import {
  ELEMENT_KINDS,
  KIND_LABELS,
  builderMenus,
  castFromBuilder,
  copyStarter,
  createElement,
  elementFromPhotos,
  elementFromProduct,
  elementFromPrompt,
  listStarters,
  proposeFromScript,
} from '../../../lib/elements';
import type { Element, ElementKind, Menu, Proposal } from '../../../lib/elements';
import { apiErrorMessage } from '../../../lib/api';
import type { LabRun } from '../../../lib/lab';
import Dropzone from '../Dropzone';
import { displayable } from '../media';
import { Failed, Loading } from '../ScreenState';
import { useLoad } from '../useLoad';

type Way = 'builder' | 'photos' | 'product' | 'prompt' | 'script' | 'starters' | 'manual';

const WAYS: readonly { readonly id: Way; readonly label: string; readonly line: string }[] = [
  { id: 'builder', label: 'Cast builder', line: 'Pick the look, get a model sheet.' },
  { id: 'photos', label: 'From photos', line: '1 to 20 photos become an identity pack.' },
  { id: 'product', label: 'From a product page', line: 'Its name, pictures and description, read from the page.' },
  { id: 'prompt', label: 'From a sentence', line: 'Describe it, a model designs it.' },
  { id: 'script', label: 'From a script', line: 'Every character, place and prop it needs.' },
  { id: 'starters', label: 'Starter cast', line: 'Our own characters, ready to use.' },
  { id: 'manual', label: 'By hand', line: 'Any kind, from your own pictures.' },
];

export interface CreatePanelProps {
  readonly workspaceId: string | null;
  readonly onCreated: (element: Element, sheet?: LabRun) => void;
}

export default function CreatePanel({ workspaceId, onCreated }: CreatePanelProps) {
  const [way, setWay] = useState<Way>('builder');
  return (
    <section className="lt-el-create" aria-label="New element">
      <div className="lt-el-ways" role="tablist" aria-label="How to make it">
        {WAYS.map((entry) => (
          <button key={entry.id} type="button" role="tab" className="lt-filter-chip" aria-selected={way === entry.id} aria-pressed={way === entry.id} onClick={() => setWay(entry.id)}>
            {entry.label}
          </button>
        ))}
      </div>
      <p className="lt-dim">{WAYS.find((entry) => entry.id === way)?.line}</p>
      {way === 'builder' && <Builder workspaceId={workspaceId} onCreated={onCreated} />}
      {way === 'photos' && <Photos workspaceId={workspaceId} onCreated={onCreated} />}
      {way === 'product' && <FromProduct workspaceId={workspaceId} onCreated={onCreated} />}
      {way === 'prompt' && <FromPrompt workspaceId={workspaceId} onCreated={onCreated} />}
      {way === 'script' && <FromScript workspaceId={workspaceId} onCreated={onCreated} />}
      {way === 'starters' && <Starters workspaceId={workspaceId} onCreated={onCreated} />}
      {way === 'manual' && <Manual workspaceId={workspaceId} onCreated={onCreated} />}
    </section>
  );
}

/** A submit button and the sentence that says why the last press failed. */
function useAction() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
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
  return { busy, error, act };
}

function Builder({ workspaceId, onCreated }: CreatePanelProps) {
  const id = useId();
  const menus = useLoad((signal) => builderMenus(signal), []);
  const [name, setName] = useState('');
  const [picks, setPicks] = useState<Record<string, string>>({ style: 'photoreal' });
  const [features, setFeatures] = useState<readonly string[]>([]);
  const [notes, setNotes] = useState('');
  const { busy, error, act } = useAction();

  if (menus.data === null) return menus.error ? <Failed error={menus.error} onRetry={menus.reload} /> : <Loading label="Reading the menus" />;
  const singles = menus.data.filter((menu) => menu.most === 1);
  const multi: Menu | undefined = menus.data.find((menu) => menu.most > 1);

  function submit(event: FormEvent) {
    event.preventDefault();
    void act(async () => {
      const brief = { ...picks, features, notes };
      const made = await castFromBuilder(name.trim(), brief, workspaceId);
      onCreated(made.element, made.run);
      setName('');
    });
  }

  return (
    <form className="lt-el-form" onSubmit={submit}>
      <div className="lt-field">
        <label htmlFor={`${id}-name`}>Name</label>
        <input id={`${id}-name`} className="lt-input" required maxLength={80} value={name} onChange={(event) => setName(event.target.value)} placeholder="Vera" />
      </div>
      <div className="lt-el-menus">
        {singles.map((menu) => (
          <div className="lt-field" key={menu.id}>
            <label htmlFor={`${id}-${menu.id}`}>{menu.label}</label>
            <select
              id={`${id}-${menu.id}`}
              className="lt-select"
              value={picks[menu.id] ?? ''}
              onChange={(event) => setPicks((previous) => ({ ...previous, [menu.id]: event.target.value }))}
            >
              {menu.id !== 'style' && <option value="">Any</option>}
              {menu.choices.map((choice) => (
                <option key={choice.id} value={choice.id}>
                  {choice.label}
                </option>
              ))}
            </select>
          </div>
        ))}
      </div>
      {multi && (
        <fieldset className="lt-fieldset">
          <legend>
            {multi.label} <span className="lt-dim">(up to {multi.most})</span>
          </legend>
          <div className="lt-chips">
            {multi.choices.map((choice) => {
              const on = features.includes(choice.id);
              return (
                <button
                  key={choice.id}
                  type="button"
                  className="lt-filter-chip"
                  aria-pressed={on}
                  disabled={!on && features.length >= multi.most}
                  onClick={() => setFeatures((previous) => (on ? previous.filter((f) => f !== choice.id) : [...previous, choice.id]))}
                >
                  {choice.label}
                </button>
              );
            })}
          </div>
        </fieldset>
      )}
      <div className="lt-field">
        <label htmlFor={`${id}-notes`}>Anything else</label>
        <textarea id={`${id}-notes`} className="lt-input" rows={2} maxLength={400} value={notes} onChange={(event) => setNotes(event.target.value)} placeholder="Yellow raincoat, short black bob" />
      </div>
      {error && <p className="lt-field-msg" role="alert">{error}</p>}
      <button type="submit" className="lt-btn lt-btn-primary" disabled={busy || name.trim() === ''}>
        {busy ? 'Casting…' : 'Cast and render the sheet'}
      </button>
    </form>
  );
}

const PHOTO_KINDS: readonly ElementKind[] = ['character', 'product', 'prop', 'location', 'outfit'];

function Photos({ workspaceId, onCreated }: CreatePanelProps) {
  const id = useId();
  const [name, setName] = useState('');
  const [kind, setKind] = useState<ElementKind>('character');
  const [subject, setSubject] = useState<'synthetic' | 'real_person'>('synthetic');
  const [photos, setPhotos] = useState<readonly string[]>([]);
  const [typed, setTyped] = useState('');
  const { busy, error, act } = useAction();
  const all = [...photos, ...typed.split(/\s+/).filter((url) => url.startsWith('https://'))].slice(0, 20);
  const realPerson = kind === 'character' && subject === 'real_person';

  function submit(event: FormEvent) {
    event.preventDefault();
    void act(async () => {
      onCreated(await elementFromPhotos({ name: name.trim(), photos: all, kind, subject }, workspaceId));
      setPhotos([]);
      setTyped('');
    });
  }

  return (
    <form className="lt-el-form" onSubmit={submit}>
      <div className="lt-el-menus">
        <div className="lt-field">
          <label htmlFor={`${id}-name`}>Name</label>
          <input id={`${id}-name`} className="lt-input" required maxLength={80} value={name} onChange={(event) => setName(event.target.value)} />
        </div>
        <div className="lt-field">
          <label htmlFor={`${id}-kind`}>Kind</label>
          <select id={`${id}-kind`} className="lt-select" value={kind} onChange={(event) => setKind(event.target.value as ElementKind)}>
            {PHOTO_KINDS.map((option) => (
              <option key={option} value={option}>
                {KIND_LABELS[option]}
              </option>
            ))}
          </select>
        </div>
      </div>
      {kind === 'character' && (
        <fieldset className="lt-fieldset">
          <legend>Who is in the photos</legend>
          <label>
            <input type="radio" name={`${id}-subject`} checked={subject === 'synthetic'} onChange={() => setSubject('synthetic')} /> An invented character
          </label>
          <label>
            <input type="radio" name={`${id}-subject`} checked={subject === 'real_person'} onChange={() => setSubject('real_person')} /> A real person
          </label>
          {realPerson && (
            <p className="lt-field-hint">
              A real person needs their signed release. Make them a presenter with consent in Presenters, or attest with <code>POST /elements</code>.
            </p>
          )}
        </fieldset>
      )}
      <Dropzone multiple compact workspaceId={workspaceId} accept={['image']} label="Add photos" onUploaded={(asset) => asset.url && setPhotos((previous) => [...previous, asset.url as string].slice(0, 20))} />
      <div className="lt-field">
        <label htmlFor={`${id}-urls`}>Or paste photo links, one per line</label>
        <textarea id={`${id}-urls`} className="lt-input" rows={2} value={typed} onChange={(event) => setTyped(event.target.value)} />
      </div>
      {photos.length > 0 && (
        <ul className="lt-el-thumbs" aria-label="Photos">
          {photos.map((url) => (
            <li key={url}>{displayable(url) ? <img src={url} alt="" loading="lazy" /> : <span className="lt-el-pick-blank" />}</li>
          ))}
        </ul>
      )}
      {error && <p className="lt-field-msg" role="alert">{error}</p>}
      <button type="submit" className="lt-btn lt-btn-primary" disabled={busy || name.trim() === '' || all.length === 0 || realPerson}>
        {busy ? 'Reading the photos…' : `Build the pack from ${all.length || 'the'} photo${all.length === 1 ? '' : 's'}`}
      </button>
    </form>
  );
}

function FromProduct({ workspaceId, onCreated }: CreatePanelProps) {
  const id = useId();
  const [url, setUrl] = useState('');
  const [name, setName] = useState('');
  const { busy, error, act } = useAction();

  function submit(event: FormEvent) {
    event.preventDefault();
    void act(async () => {
      onCreated(await elementFromProduct(url.trim(), name, workspaceId));
      setUrl('');
      setName('');
    });
  }

  return (
    <form className="lt-el-form" onSubmit={submit}>
      <div className="lt-field">
        <label htmlFor={`${id}-url`}>Product page</label>
        <input id={`${id}-url`} className="lt-input" type="url" required value={url} onChange={(event) => setUrl(event.target.value)} placeholder="https://shop.example/bottle" />
      </div>
      <div className="lt-field">
        <label htmlFor={`${id}-name`}>
          Name <span className="lt-dim">optional, the page title otherwise</span>
        </label>
        <input id={`${id}-name`} className="lt-input" maxLength={80} value={name} onChange={(event) => setName(event.target.value)} />
      </div>
      {error && <p className="lt-field-msg" role="alert">{error}</p>}
      <button type="submit" className="lt-btn lt-btn-primary" disabled={busy || !url.trim().startsWith('https://')}>
        {busy ? 'Starting…' : 'Read the page'}
      </button>
      <p className="lt-field-hint">The product is in your cast now. Its pictures and description fill in when the page is read.</p>
    </form>
  );
}

function FromPrompt({ workspaceId, onCreated }: CreatePanelProps) {
  const id = useId();
  const [prompt, setPrompt] = useState('');
  const [kind, setKind] = useState<ElementKind | ''>('');
  const { busy, error, act } = useAction();

  function submit(event: FormEvent) {
    event.preventDefault();
    void act(async () => {
      onCreated(await elementFromPrompt(prompt.trim(), kind || null, workspaceId));
      setPrompt('');
    });
  }

  return (
    <form className="lt-el-form" onSubmit={submit}>
      <div className="lt-field">
        <label htmlFor={`${id}-prompt`}>Describe it</label>
        <textarea id={`${id}-prompt`} className="lt-input" rows={3} maxLength={2000} value={prompt} onChange={(event) => setPrompt(event.target.value)} placeholder="A grumpy lighthouse keeper cat" />
      </div>
      <div className="lt-field">
        <label htmlFor={`${id}-kind`}>Kind</label>
        <select id={`${id}-kind`} className="lt-select" value={kind} onChange={(event) => setKind(event.target.value as ElementKind | '')}>
          <option value="">Let the model choose</option>
          {ELEMENT_KINDS.filter((option) => option !== 'voice').map((option) => (
            <option key={option} value={option}>
              {KIND_LABELS[option]}
            </option>
          ))}
        </select>
      </div>
      {error && <p className="lt-field-msg" role="alert">{error}</p>}
      <button type="submit" className="lt-btn lt-btn-primary" disabled={busy || prompt.trim() === ''}>
        {busy ? 'Designing…' : 'Design it'}
      </button>
    </form>
  );
}

function FromScript({ workspaceId, onCreated }: CreatePanelProps) {
  const id = useId();
  const [script, setScript] = useState('');
  const [proposals, setProposals] = useState<readonly Proposal[]>([]);
  const [chosen, setChosen] = useState<readonly string[]>([]);
  const { busy, error, act } = useAction();

  function read(event: FormEvent) {
    event.preventDefault();
    void act(async () => {
      const found = await proposeFromScript(script, workspaceId);
      setProposals(found);
      setChosen(found.filter((proposal) => proposal.existingId === null).map((proposal) => proposal.handle));
    });
  }

  function add() {
    void act(async () => {
      for (const proposal of proposals.filter((entry) => chosen.includes(entry.handle))) {
        const made = await createElement(
          {
            kind: proposal.kind,
            name: proposal.name,
            handle: proposal.handle,
            description: proposal.description,
            persona: proposal.persona,
            tags: proposal.tags,
            subject: 'synthetic',
          },
          workspaceId,
        );
        onCreated(made);
      }
      setProposals([]);
      setScript('');
    });
  }

  return (
    <div className="lt-el-form">
      <form onSubmit={read} className="lt-el-form">
        <div className="lt-field">
          <label htmlFor={`${id}-script`}>Script</label>
          <textarea id={`${id}-script`} className="lt-input" rows={6} maxLength={20000} value={script} onChange={(event) => setScript(event.target.value)} />
        </div>
        <button type="submit" className="lt-btn lt-btn-quiet" disabled={busy || script.trim() === ''}>
          {busy && proposals.length === 0 ? 'Reading…' : 'Find the cast'}
        </button>
      </form>
      {proposals.length > 0 && (
        <>
          <ul className="lt-el-proposals">
            {proposals.map((proposal) => (
              <li key={proposal.handle}>
                <label>
                  <input
                    type="checkbox"
                    disabled={proposal.existingId !== null}
                    checked={chosen.includes(proposal.handle)}
                    onChange={(event) =>
                      setChosen((previous) => (event.target.checked ? [...previous, proposal.handle] : previous.filter((handle) => handle !== proposal.handle)))
                    }
                  />{' '}
                  <strong>{proposal.name}</strong> <span className="lt-dim">@{proposal.handle} · {KIND_LABELS[proposal.kind]}</span>
                  {proposal.existingId !== null && <span className="lt-dim"> · in your cast already</span>}
                </label>
                <p className="lt-dim">{proposal.description}</p>
              </li>
            ))}
          </ul>
          <button type="button" className="lt-btn lt-btn-primary" disabled={busy || chosen.length === 0} onClick={add}>
            Add {chosen.length} to the cast
          </button>
        </>
      )}
      {error && <p className="lt-field-msg" role="alert">{error}</p>}
    </div>
  );
}

function Starters({ workspaceId, onCreated }: CreatePanelProps) {
  const starters = useLoad((signal) => listStarters(signal), []);
  const { busy, error, act } = useAction();
  if (starters.data === null) return starters.error ? <Failed error={starters.error} onRetry={starters.reload} /> : <Loading label="Reading the starter cast" />;
  return (
    <div className="lt-el-form">
      <ul className="lt-el-starters">
        {starters.data.map((starter) => {
          const sheet = starter.images.find((image) => image.view === 'sheet')?.url ?? starter.cover;
          return (
            <li key={starter.handle} className="lt-el-starter">
              {sheet && displayable(sheet) ? <img src={sheet} alt={`${starter.name} model sheet`} loading="lazy" /> : <span className="lt-el-pick-blank" />}
              <div>
                <strong>{starter.name}</strong> <span className="lt-dim">@{starter.handle}</span>
                <p className="lt-dim">{starter.persona}</p>
                <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" disabled={busy} onClick={() => void act(async () => onCreated(await copyStarter(starter.handle, workspaceId)))}>
                  Add to my cast
                </button>
              </div>
            </li>
          );
        })}
      </ul>
      {error && <p className="lt-field-msg" role="alert">{error}</p>}
    </div>
  );
}

function Manual({ workspaceId, onCreated }: CreatePanelProps) {
  const id = useId();
  const [kind, setKind] = useState<ElementKind>('location');
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [images, setImages] = useState<readonly string[]>([]);
  const [sample, setSample] = useState('');
  const { busy, error, act } = useAction();
  const voice = kind === 'voice';

  function submit(event: FormEvent) {
    event.preventDefault();
    void act(async () => {
      const made = await createElement(
        {
          kind,
          name: name.trim(),
          description: description.trim(),
          ...(voice ? { voice: { sampleUrl: sample.trim() } } : { images: images.map((url) => ({ url, view: kind === 'location' ? 'wide' : 'front' })) }),
          // Only an invented character or voice is made here; a real person goes through consent.
          subject: 'synthetic',
        },
        workspaceId,
      );
      onCreated(made);
      setName('');
      setDescription('');
      setImages([]);
      setSample('');
    });
  }

  return (
    <form className="lt-el-form" onSubmit={submit}>
      <div className="lt-el-menus">
        <div className="lt-field">
          <label htmlFor={`${id}-kind`}>Kind</label>
          <select id={`${id}-kind`} className="lt-select" value={kind} onChange={(event) => setKind(event.target.value as ElementKind)}>
            {ELEMENT_KINDS.map((option) => (
              <option key={option} value={option}>
                {KIND_LABELS[option]}
              </option>
            ))}
          </select>
        </div>
        <div className="lt-field">
          <label htmlFor={`${id}-name`}>Name</label>
          <input id={`${id}-name`} className="lt-input" required maxLength={80} value={name} onChange={(event) => setName(event.target.value)} />
        </div>
      </div>
      <div className="lt-field">
        <label htmlFor={`${id}-description`}>Description, as a prompt should read it</label>
        <textarea id={`${id}-description`} className="lt-input" rows={3} maxLength={2000} value={description} onChange={(event) => setDescription(event.target.value)} />
      </div>
      {voice ? (
        <div className="lt-field">
          <label htmlFor={`${id}-sample`}>Recording to clone (a link)</label>
          <input id={`${id}-sample`} className="lt-input" type="url" required value={sample} onChange={(event) => setSample(event.target.value)} />
          <p className="lt-field-hint">Use only a voice you have the right to use. A stock voice can be set on the element after.</p>
        </div>
      ) : (
        <Dropzone multiple compact workspaceId={workspaceId} accept={['image']} label="Add pictures" onUploaded={(asset) => asset.url && setImages((previous) => [...previous, asset.url as string].slice(0, 24))} />
      )}
      {kind === 'character' && <p className="lt-field-hint">For an invented character. A real person needs their consent: use From photos or the API.</p>}
      {error && <p className="lt-field-msg" role="alert">{error}</p>}
      <button type="submit" className="lt-btn lt-btn-primary" disabled={busy || name.trim() === '' || (voice && sample.trim() === '')}>
        {busy ? 'Saving…' : 'Save'}
      </button>
    </form>
  );
}
