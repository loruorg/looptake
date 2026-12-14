/**
 * Cast: the workspace's elements. A grid by kind with search, the ways to make one, and the
 * element open beside the grid. Any prompt calls an element with its `@handle`.
 */
import { useEffect, useState } from 'react';
import { ELEMENT_KINDS, KIND_LABELS } from '../../../lib/elements';
import type { Element, ElementKind } from '../../../lib/elements';
import type { LabRun } from '../../../lib/lab';
import { currentWorkspaceId } from '../../../lib/workspace';
import { toast } from '../../../lib/toast';
import { displayable } from '../media';
import { Empty, Failed, Loading } from '../ScreenState';
import { useElements } from '../elements/useElements';
import CreatePanel from './CreatePanel';
import ElementDetail from './ElementDetail';
import { RunVerifyPrompt } from '../VerifyPrompt';

export default function CastScreen() {
  const [workspaceId] = useState(() => currentWorkspaceId());
  const { elements, pending, error, reload } = useElements(workspaceId);
  const [rows, setRows] = useState<readonly Element[]>([]);
  const [kind, setKind] = useState<ElementKind | ''>('');
  const [query, setQuery] = useState('');
  const [openId, setOpenId] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [sheet, setSheet] = useState<{ readonly id: string; readonly run: LabRun } | null>(null);
  useEffect(() => setRows(elements), [elements]);

  const q = query.trim().toLowerCase();
  const shown = rows.filter(
    (element) =>
      (kind === '' || element.kind === kind) &&
      (q === '' || element.handle.includes(q) || element.name.toLowerCase().includes(q) || element.tags.some((tag) => tag.includes(q))),
  );
  const open = rows.find((element) => element.id === openId) ?? null;

  function created(element: Element, run?: LabRun) {
    setRows((previous) => [element, ...previous.filter((row) => row.id !== element.id)]);
    setOpenId(element.id);
    setCreating(false);
    if (run) setSheet({ id: element.id, run });
    toast(`@${element.handle} is in your cast.`, 'good');
    // A product read from its page fills in a little later.
    if (element.origin === 'product') for (const wait of [15_000, 45_000]) setTimeout(reload, wait);
  }

  function changed(element: Element) {
    setRows((previous) => previous.map((row) => (row.id === element.id ? element : row)));
  }

  return (
    <div className="lt-screen lt-el">
      <header className="lt-screen-head">
        <div>
          <h1>Cast</h1>
          <p>Characters, places, props, products, outfits, voices and styles. Write @handle in any prompt to use one.</p>
        </div>
        <button type="button" className="lt-btn lt-btn-primary" aria-expanded={creating} onClick={() => setCreating((value) => !value)}>
          {creating ? 'Close' : 'New element'}
        </button>
      </header>

      <RunVerifyPrompt />
      {creating && <CreatePanel workspaceId={workspaceId} onCreated={created} />}

      <div className="lt-el-bar">
        <input className="lt-input" type="search" placeholder="Search" aria-label="Search the cast" value={query} onChange={(event) => setQuery(event.target.value)} />
        <div className="lt-chips" role="group" aria-label="Kind">
          <button type="button" className="lt-filter-chip" aria-pressed={kind === ''} onClick={() => setKind('')}>
            All
          </button>
          {ELEMENT_KINDS.map((option) => (
            <button key={option} type="button" className="lt-filter-chip" aria-pressed={kind === option} onClick={() => setKind(kind === option ? '' : option)}>
              {KIND_LABELS[option]}
            </button>
          ))}
        </div>
      </div>

      <div className="lt-el-body" data-open={open !== null || undefined}>
        <section aria-label="Elements">
          {pending && rows.length === 0 ? (
            <Loading label="Reading your cast" />
          ) : error && rows.length === 0 ? (
            <Failed error={error} onRetry={reload} />
          ) : rows.length === 0 ? (
            <Empty title="No cast yet" action={<button type="button" className="lt-btn lt-btn-primary" onClick={() => setCreating(true)}>Make the first one</button>}>
              Cast a character with the builder, build one from photos, or add one of ours from the starter cast.
            </Empty>
          ) : shown.length === 0 ? (
            <p className="lt-dim">Nothing matches.</p>
          ) : (
            <ul className="lt-el-grid">
              {shown.map((element) => {
                const cover = element.cover && displayable(element.cover) ? element.cover : null;
                return (
                  <li key={element.id}>
                    <button type="button" className="lt-el-card" aria-pressed={element.id === openId} onClick={() => setOpenId(element.id === openId ? null : element.id)}>
                      {cover ? <img src={cover} alt="" loading="lazy" /> : <span className="lt-el-pick-blank" aria-hidden="true" />}
                      <span className="lt-el-pick-name">{element.name}</span>
                      <span className="lt-dim">
                        @{element.handle} · {KIND_LABELS[element.kind]}
                        {!element.consentPermitsRender && ' · consent withdrawn'}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </section>
        {open && (
          <ElementDetail
            key={open.id}
            element={open}
            sheetRun={sheet?.id === open.id ? sheet.run : null}
            onChanged={changed}
            onDeleted={(id) => {
              setRows((previous) => previous.filter((row) => row.id !== id));
              setOpenId(null);
            }}
          />
        )}
      </div>
    </div>
  );
}
