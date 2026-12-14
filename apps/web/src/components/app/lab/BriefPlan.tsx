/**
 * A plan card in the Brief: priced steps where a step takes earlier steps' outputs, and maybe a
 * post at the end. Run starts it on the server with `POST /lab/chains`. While the chain runs and
 * the Brief is open, the card reads it every few seconds, also after a reload.
 */
import { useEffect } from 'react';
import { isRetryable, newIdempotencyKey } from '../../../lib/api';
import { formatCost } from '../../../lib/cost';
import {
  CHAIN_POLL_MS,
  chainBody,
  chainSummary,
  fetchChain,
  planHasPost,
  postWhen,
  startChain,
  usesLine,
} from '../../../lib/chain';
import type { Chain, ChainStep, PlanAction, PlanPost, PlanStep, StepOutput, StepStatus } from '../../../lib/chain';
import { HOLD_FACTOR } from '../../../lib/director';
import { labErrorMessage } from '../../../lib/lab';
import { socialPlatformName } from '../../../data/platforms';
import { withCurrentWorkspace } from '../media';

export type CardStatus = 'proposed' | 'running' | 'ran' | 'dismissed';

/** What the Brief keeps for a plan card. */
export interface PlanState {
  /** `running` while Run waits for its answer; `ran` once the chain started. */
  readonly status: CardStatus;
  readonly error: string | null;
  /** The chain Run started, as last read. */
  readonly chain: Chain | null;
  /** The key of a Run whose answer was lost, so the next Run replays it instead of starting twice. */
  readonly runKey: string | null;
}

interface Props {
  readonly plan: PlanAction;
  readonly state: PlanState;
  readonly workspaceId: string | null;
  readonly onChange: (patch: Partial<PlanState>) => void;
}

const STEP_WORDS: Readonly<Record<StepStatus, string>> = {
  waiting: 'Waiting',
  running: 'Running',
  succeeded: 'Done',
  failed: 'Failed',
  skipped: 'Not started',
};

const TONES: Readonly<Record<StepOutput, string>> = { video: 'video', image: 'image', audio: 'audio', post: 'lavender' };

export default function BriefPlan({ plan, state, workspaceId, onChange }: Props) {
  const { status, chain } = state;
  const hasPost = planHasPost(plan);
  const polled = chain !== null && chain.status === 'running' && state.error === null ? chain.id : null;

  // Read a running chain until it ends. A lost connection or a busy server is tried again on the
  // next tick; any other failure stops the reading until the page loads again.
  useEffect(() => {
    if (polled === null) return;
    const controller = new AbortController();
    let timer = 0;
    async function read(id: string) {
      try {
        const next = await fetchChain(id, controller.signal);
        onChange({ chain: next });
        if (next.status !== 'running') return;
      } catch (failure) {
        if (controller.signal.aborted) return;
        if (!isRetryable(failure)) {
          onChange({ error: labErrorMessage(failure) });
          return;
        }
      }
      timer = window.setTimeout(() => void read(id), CHAIN_POLL_MS);
    }
    void read(polled);
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [polled]);

  async function run() {
    if (status === 'running') return;
    const key = state.runKey ?? newIdempotencyKey();
    onChange({ status: 'running', error: null, runKey: key });
    try {
      const started = await startChain(chainBody(plan, workspaceId), key ?? undefined);
      onChange({ status: 'ran', chain: started, runKey: null });
    } catch (failure) {
      // A refusal started nothing. A lost answer may have: the next Run sends the same key.
      onChange({ status: 'proposed', error: labErrorMessage(failure, 'run'), runKey: isRetryable(failure) ? key : null });
    }
  }

  const dismissed = status === 'dismissed';
  const steps: readonly (PlanStep | ChainStep)[] = chain?.steps ?? plan.steps;

  return (
    <li className="lt-lab-brief-card lt-lab-brief-plan" data-status={status}>
      <div className="lt-lab-brief-card-head">
        <strong>{plan.title}</strong>
        <span className="lt-num lt-lab-brief-price">{formatCost(chain?.estimateUsd ?? plan.estimateUsd)}</span>
      </div>
      <p className="lt-label lt-faint">
        Plan · {steps.length} {steps.length === 1 ? 'step' : 'steps'}
        {hasPost ? ' · Ends in a post' : ''}
      </p>
      {plan.sources.length > 0 && (
        <div className="lt-lab-plan-sources">
          <p className="lt-label">Based on</p>
          <ul>
            {plan.sources.map((source) => (
              <li key={`${source.kind}-${source.id}`}>{source.label}</li>
            ))}
          </ul>
        </div>
      )}
      <ol className="lt-lab-plan-steps">
        {steps.map((step) => (
          <Step key={step.number} step={step} />
        ))}
      </ol>
      <p className="lt-lab-plan-note lt-faint">
        Each step holds {HOLD_FACTOR} times its price when it starts. A plan has at most {plan.maxSteps} steps.
      </p>
      {chain && (
        <p className="lt-lab-plan-summary" data-status={chain.status}>
          {chainSummary(chain)}
          {chain.status === 'failed' ? ' Its hold went back.' : ''}
        </p>
      )}
      {state.error && (
        <p className="lt-lab-runbar-error" role="alert">
          {state.error}
        </p>
      )}
      {!dismissed && (chain === null || chain.status === 'failed') && (
        <div className="lt-lab-brief-actions">
          <button type="button" className="lt-btn lt-btn-sm" onClick={() => void run()} disabled={status === 'running'}>
            {status === 'running' ? 'Starting…' : chain ? 'Run again' : hasPost ? 'Run and schedule post' : 'Run plan'}
          </button>
          <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => onChange({ status: 'dismissed' })}>
            Dismiss
          </button>
        </div>
      )}
      {dismissed && <p className="lt-faint lt-label">Dismissed.</p>}
    </li>
  );
}

function Step({ step }: { readonly step: PlanStep | ChainStep }) {
  const live = 'status' in step ? step : null;
  const notes = [usesLine(step.from), live ? STEP_WORDS[live.status] : null].filter((note) => note !== null);
  return (
    <li className="lt-lab-plan-step" data-tone={TONES[step.output]} data-status={live?.status}>
      <span className="lt-lab-plan-number lt-num" aria-hidden="true">
        {step.number}
      </span>
      <div className="lt-lab-plan-step-body">
        <p className="lt-lab-plan-step-head">
          <span>
            <span className="lt-sr-only">Step {step.number}: </span>
            {step.title}
          </span>
          <span className="lt-num">{step.estimateUsd > 0 ? formatCost(step.estimateUsd) : 'Free'}</span>
        </p>
        {notes.length > 0 && <p className="lt-label lt-faint">{notes.join(' · ')}</p>}
        {step.post && <Post post={step.post} />}
        {live?.result && (
          <a className="lt-label" href={live.result.url} target="_blank" rel="noopener noreferrer">
            Open the {live.result.kind}
          </a>
        )}
        {live?.status === 'succeeded' && step.output === 'post' && (
          <a className="lt-label" href={withCurrentWorkspace('/app/calendar')}>
            Open the calendar
          </a>
        )}
      </div>
    </li>
  );
}

function Post({ post }: { readonly post: PlanPost }) {
  return (
    <div className="lt-lab-plan-post">
      <p>
        {post.accounts
          .map((account) => (account.network ? `${account.handle} on ${socialPlatformName(account.network)}` : account.handle))
          .join(', ')}
      </p>
      <p>
        {postWhen(post)}
        {post.approval ? '. Waits for approval.' : ''}
      </p>
      {post.caption !== '' && <p className="lt-lab-brief-prompt">{post.caption}</p>}
      {post.hashtags.length > 0 && (
        <p className="lt-faint">{post.hashtags.map((tag) => (tag.startsWith('#') ? tag : `#${tag}`)).join(' ')}</p>
      )}
    </div>
  );
}
