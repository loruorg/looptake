/**
 * One production: its stages and what each made, live.
 *
 * The rail shows every stage and its state; the stage that waits for a person carries its
 * actions (approve, run again with notes, cancel). Below it the work itself: the script, the
 * storyboard, the edit and the review, one at a time (keys 1 to 4). The board reads the production
 * every two seconds while a stage runs, so frames and takes appear as they are made.
 */
import { useCallback, useEffect, useState } from 'react';
import { apiErrorMessage } from '../../../lib/api';
import {
  MODEL_CALL_STAGES,
  PAID_STAGES,
  POLL_IDLE_MS,
  POLL_RUNNING_MS,
  STAGE_LABELS,
  approveStage,
  canRun,
  cancelStage,
  currentStage,
  getProduction,
  runStage,
  usd,
} from '../../../lib/productions';
import type { Production, StageId, StageState } from '../../../lib/productions';
import { Failed, Loading } from '../ScreenState';
import { RunVerifyPrompt } from '../VerifyPrompt';
import Review from './Review';
import ScriptEditor from './ScriptEditor';
import Storyboard from './Storyboard';
import TimelineEditor from './TimelineEditor';
import { inCredits, useCostUnit } from '../../../lib/cost';

type Tab = 'script' | 'storyboard' | 'edit' | 'review';

const TABS: readonly { id: Tab; label: string; key: string }[] = [
  { id: 'script', label: 'Script', key: '1' },
  { id: 'storyboard', label: 'Storyboard', key: '2' },
  { id: 'edit', label: 'Edit', key: '3' },
  { id: 'review', label: 'Review and post', key: '4' },
];

const STATUS_WORDS: Record<StageState['status'], string> = {
  waiting: 'Not run',
  queued: 'Starting',
  running: 'Working',
  approval: 'Waits for you',
  done: 'Done',
  failed: 'Stopped',
  stale: 'Out of date',
};

/** The tab that shows a stage's work. */
function tabOf(stage: StageId): Tab {
  if (stage === 'script' || stage === 'brief') return 'script';
  if (stage === 'cast' || stage === 'storyboard' || stage === 'shots') return 'storyboard';
  if (stage === 'sound' || stage === 'edit' || stage === 'render') return 'edit';
  return 'review';
}

function readId(): string | null {
  if (typeof window === 'undefined') return null;
  return new URLSearchParams(window.location.search).get('id');
}

interface StageActionsProps {
  readonly production: Production;
  readonly state: StageState;
  readonly onChange: (production: Production) => void;
}

function StageActions({ production, state, onChange }: StageActionsProps) {
  const [notes, setNotes] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function act(action: () => Promise<Production>) {
    setBusy(true);
    setError(null);
    try {
      onChange(await action());
      setNotes('');
    } catch (cause) {
      setError(apiErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  }

  const active = state.status === 'queued' || state.status === 'running';
  const runnable = !active && state.stage !== 'publish' && state.stage !== 'brief' && canRun(production, state.stage);
  const paid = PAID_STAGES.includes(state.stage);

  return (
    <div className="lt-pr-actions">
      {state.error && state.status === 'failed' && <p className="lt-error">{state.error}</p>}
      {paid && state.estimateUsd > 0 && !active && (
        <p className="lt-faint">
          Running it costs about <span className="lt-num">{usd(state.estimateUsd)}</span>.
        </p>
      )}
      {state.status === 'approval' && (
        <button type="button" className="lt-btn lt-btn-primary" disabled={busy} onClick={() => act(() => approveStage(production.id, state.stage))}>
          Approve {STAGE_LABELS[state.stage].toLowerCase()}
        </button>
      )}
      {runnable && (
        <div className="lt-pr-revise">
          <input
            className="lt-input"
            aria-label={`What to change in the ${STAGE_LABELS[state.stage].toLowerCase()}`}
            placeholder={state.runs > 0 ? 'What to change (optional)' : 'Notes for the Director (optional)'}
            maxLength={2000}
            value={notes}
            onChange={(event) => setNotes(event.target.value)}
          />
          <button type="button" className="lt-btn lt-btn-quiet" disabled={busy} onClick={() => act(() => runStage(production.id, state.stage, notes.trim() || undefined))}>
            {state.runs > 0 ? 'Run again' : 'Run'}
          </button>
        </div>
      )}
      {runnable && inCredits() && MODEL_CALL_STAGES.includes(state.stage) && (
        <p className="lt-faint">{state.runs > 0 ? 'A new run' : 'The run'} takes at least 1 credit.</p>
      )}
      {active && (
        <button type="button" className="lt-btn lt-btn-quiet" disabled={busy} onClick={() => act(() => cancelStage(production.id))}>
          Cancel
        </button>
      )}
      {error && (
        <p className="lt-error" role="alert">
          {error}
        </p>
      )}
      <RunVerifyPrompt />
    </div>
  );
}

export default function Board() {
  useCostUnit();
  const [id] = useState(readId);
  const [production, setProduction] = useState<Production | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [tab, setTab] = useState<Tab | null>(null);
  const [selected, setSelected] = useState<StageId | null>(null);

  const load = useCallback(async () => {
    if (!id) return;
    try {
      setProduction(await getProduction(id));
      setError(null);
    } catch (cause) {
      setError(cause);
    }
  }, [id]);

  useEffect(() => {
    void load();
  }, [load]);

  const running = production?.status === 'running' || production?.takes.some((take) => take.status === 'running' || take.status === 'waiting');
  useEffect(() => {
    if (!production) return undefined;
    const timer = window.setTimeout(() => {
      if (document.visibilityState === 'visible') void load();
    }, running ? POLL_RUNNING_MS : POLL_IDLE_MS);
    return () => window.clearTimeout(timer);
  }, [production, running, load]);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      const target = event.target as HTMLElement | null;
      if (target && (target.closest('input, textarea, select, [contenteditable]') || event.metaKey || event.ctrlKey || event.altKey)) return;
      const found = TABS.find((entry) => entry.key === event.key);
      if (found) setTab(found.id);
    }
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  if (!production) {
    const missing = typeof window !== 'undefined' && !id;
    return (
      <div className="lt-screen">
        <div className="lt-screen-head">
          <h1>Production</h1>
        </div>
        {missing ? (
          <Failed error={null} message="This page needs a production id. Open one from Productions." />
        ) : error ? (
          <Failed error={error} onRetry={load} />
        ) : (
          <Loading label="Reading the production" />
        )}
      </div>
    );
  }

  const current = currentStage(production);
  const focus = production.stages.find((state) => state.stage === selected) ?? current;
  const shown = tab ?? tabOf(current?.stage ?? 'script');

  return (
    <div className="lt-screen lt-pr-board">
      <div className="lt-screen-head">
        <div>
          <p className="lt-label lt-faint">
            <a href="/app/productions">Productions</a>
            {production.episode ? ` · Episode ${production.episode}` : ''}
          </p>
          <h1>{production.title}</h1>
          <p>
            {production.settings.aspect} · about {production.settings.seconds} s
            {production.estimateUsd > 0 ? ` · about ${usd(production.estimateUsd)} still to spend` : ''}
          </p>
        </div>
      </div>

      <ol className="lt-pr-rail">
        {production.stages
          .filter((state) => state.stage !== 'brief')
          .map((state) => (
            <li key={state.stage}>
              <button
                type="button"
                className={`lt-pr-stage lt-pr-stage-${state.status}`}
                aria-current={focus?.stage === state.stage ? 'step' : undefined}
                onClick={() => {
                  setSelected(state.stage);
                  setTab(tabOf(state.stage));
                }}
              >
                <span className="lt-pr-stage-name">{STAGE_LABELS[state.stage]}</span>
                <span className="lt-pr-stage-status">{STATUS_WORDS[state.status]}</span>
              </button>
            </li>
          ))}
      </ol>

      {focus && (
        <section className="lt-pr-focus" aria-label={`${STAGE_LABELS[focus.stage]} stage`}>
          <h2>
            {STAGE_LABELS[focus.stage]}: {STATUS_WORDS[focus.status].toLowerCase()}
          </h2>
          {focus.notes && <p className="lt-faint">Notes: {focus.notes}</p>}
          <StageActions production={production} state={focus} onChange={setProduction} />
        </section>
      )}

      <div className="lt-pr-tabs" role="tablist" aria-label="Work">
        {TABS.map((entry) => (
          <button
            key={entry.id}
            type="button"
            role="tab"
            aria-selected={shown === entry.id}
            aria-keyshortcuts={entry.key}
            className="lt-pr-tab"
            onClick={() => setTab(entry.id)}
          >
            {entry.label}
          </button>
        ))}
      </div>

      <div role="tabpanel">
        {shown === 'script' && <ScriptEditor production={production} onChange={setProduction} />}
        {shown === 'storyboard' && <Storyboard production={production} onChange={setProduction} />}
        {shown === 'edit' && <TimelineEditor production={production} onChange={setProduction} />}
        {shown === 'review' && <Review production={production} onChange={setProduction} />}
      </div>
    </div>
  );
}
