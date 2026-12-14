/**
 * The script: scenes and the lines said in them, edited in place. A speaker is a cast member who
 * can speak, or the narrator. Save sends the whole script with the revision it was read at; later
 * stages that ran go stale.
 */
import { useEffect, useState } from 'react';
import { apiErrorMessage } from '../../../lib/api';
import { patchProduction } from '../../../lib/productions';
import type { Production, Scene, Script } from '../../../lib/productions';

interface Props {
  readonly production: Production;
  readonly onChange: (production: Production) => void;
}

const newId = () => (typeof crypto !== 'undefined' && 'randomUUID' in crypto ? crypto.randomUUID() : String(Date.now()));

export default function ScriptEditor({ production, onChange }: Props) {
  const [draft, setDraft] = useState<Script | null>(production.script);
  const [dirty, setDirty] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // A new script from the server replaces the draft unless the person is editing it.
  useEffect(() => {
    if (!dirty) setDraft(production.script);
  }, [production.script, dirty]);

  if (!draft) {
    const script = production.stages.find((state) => state.stage === 'script');
    return (
      <p className="lt-pr-empty">
        {script?.status === 'running' || script?.status === 'queued' ? 'The Director is writing the script.' : 'No script yet. Run the script stage.'}
      </p>
    );
  }

  const speakers = production.cast.filter((member) => member.kind === 'character' || member.kind === 'voice');
  const busyStage = production.stages.some((state) => state.status === 'queued' || state.status === 'running');

  function edit(change: (script: Script) => Script) {
    setDraft((script) => (script ? change(structuredClone(script)) : script));
    setDirty(true);
  }

  function editScene(index: number, change: (scene: Scene) => void) {
    edit((script) => {
      change(script.scenes[index]);
      return script;
    });
  }

  async function save() {
    if (!draft) return;
    setBusy(true);
    setError(null);
    try {
      onChange(await patchProduction(production, { script: draft }));
      setDirty(false);
    } catch (cause) {
      setError(apiErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="lt-pr-script">
      <div className="lt-field">
        <label htmlFor="pr-logline">Logline</label>
        <input id="pr-logline" className="lt-input" value={draft.logline} onChange={(event) => edit((script) => ({ ...script, logline: event.target.value }))} />
      </div>
      {draft.scenes.map((scene, sceneIndex) => (
        <section key={scene.id} className="lt-pr-scene" aria-label={`Scene ${sceneIndex + 1}`}>
          <div className="lt-pr-scene-head">
            <span className="lt-num lt-faint">{sceneIndex + 1}</span>
            <input
              className="lt-input lt-pr-heading"
              aria-label="Heading"
              value={scene.heading}
              onChange={(event) => editScene(sceneIndex, (target) => (target.heading = event.target.value))}
            />
          </div>
          <textarea
            className="lt-input"
            aria-label="What happens"
            rows={2}
            value={scene.summary}
            onChange={(event) => editScene(sceneIndex, (target) => (target.summary = event.target.value))}
          />
          <ol className="lt-pr-lines">
            {scene.lines.map((line, lineIndex) => (
              <li key={line.id} className="lt-pr-line">
                <select
                  className="lt-input"
                  aria-label="Speaker"
                  value={line.speaker ?? ''}
                  onChange={(event) => editScene(sceneIndex, (target) => (target.lines[lineIndex].speaker = event.target.value || null))}
                >
                  <option value="">Narrator</option>
                  {speakers.map((member) => (
                    <option key={member.element} value={member.element}>
                      {member.name}
                    </option>
                  ))}
                </select>
                <input
                  className="lt-input"
                  aria-label="Line"
                  maxLength={400}
                  value={line.text}
                  onChange={(event) => editScene(sceneIndex, (target) => (target.lines[lineIndex].text = event.target.value))}
                />
                <input
                  className="lt-input lt-pr-direction"
                  aria-label="How it is said"
                  placeholder="how"
                  value={line.direction ?? ''}
                  onChange={(event) => editScene(sceneIndex, (target) => (target.lines[lineIndex].direction = event.target.value || null))}
                />
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet"
                  aria-label="Remove the line"
                  onClick={() => editScene(sceneIndex, (target) => target.lines.splice(lineIndex, 1))}
                >
                  Remove
                </button>
              </li>
            ))}
          </ol>
          <button
            type="button"
            className="lt-btn lt-btn-quiet"
            onClick={() => editScene(sceneIndex, (target) => target.lines.push({ id: newId(), speaker: null, text: '', direction: null }))}
          >
            Add a line
          </button>
        </section>
      ))}
      <div className="lt-pr-save">
        <button
          type="button"
          className="lt-btn lt-btn-quiet"
          onClick={() => edit((script) => ({ ...script, scenes: [...script.scenes, { id: newId(), heading: 'New scene', summary: '', beats: [], lines: [] }] }))}
        >
          Add a scene
        </button>
        <button type="button" className="lt-btn lt-btn-primary" disabled={!dirty || busy || busyStage} onClick={save}>
          {busy ? 'Saving…' : 'Save the script'}
        </button>
        {dirty && (
          <button
            type="button"
            className="lt-btn lt-btn-quiet"
            onClick={() => {
              setDraft(production.script);
              setDirty(false);
            }}
          >
            Discard
          </button>
        )}
      </div>
      {busyStage && dirty && <p className="lt-faint">A stage is running. Save when it stops.</p>}
      {error && (
        <p className="lt-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
