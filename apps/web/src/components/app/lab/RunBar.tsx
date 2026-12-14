/**
 * The run bar: what the run takes of the month before anything is sent, and Run. Sticky at the
 * foot of the viewport while the workspace is on screen. Cmd or Ctrl + Enter runs from anywhere
 * in the Lab.
 *
 * The run is priced here from the catalog; the API turns that price into a share of the month
 * (`POST /billing/estimate`), so the plan's budget never reaches the browser.
 */
import { forwardRef } from 'react';
import { OUT_OF_USAGE_CHOICES, credits, shareLine } from '../../../lib/usage';
import { useShare } from '../useShare';
import { RunVerifyPrompt } from '../VerifyPrompt';
import type { RunEstimate } from '../../../lib/director';

interface Props {
  readonly estimate: RunEstimate;
  /** Takes in the run (a model each, or a language each for a dub), and models left out. */
  readonly count: number;
  /** What one take is, singular and plural. */
  readonly noun: readonly [string, string];
  readonly skipped: number;
  readonly draft: boolean;
  /** Why Run would refuse, or null when it can go. */
  readonly blocked: string | null;
  readonly busy: boolean;
  readonly error: { readonly message: string; readonly short: boolean } | null;
  readonly onRun: () => void;
  /** `⌘` on Apple platforms, `Ctrl` elsewhere. */
  readonly modKey: string;
}

function OutOfUsage() {
  return (
    <>
      {OUT_OF_USAGE_CHOICES.map((choice, index) => (
        <span key={choice.label}>
          {index > 0 && ' · '}
          <a href={choice.href}>{choice.label}</a>
        </span>
      ))}
    </>
  );
}

const RunBar = forwardRef<HTMLDivElement, Props>(function RunBar(props, ref) {
  const { estimate } = props;
  const state = useShare(estimate.items.map((item) => ({ model: item.model, tier: item.tier, usd: item.usd })));
  const share = state.kind === 'ready' ? state.share : null;
  const short =
    share !== null &&
    props.count > 0 &&
    share.credits !== null &&
    share.credits > 0 &&
    share.moreLikeThis !== null &&
    share.moreLikeThis < 1;
  const usedUp = share !== null && share.costUsd === null && share.balance !== null && share.balance.left <= 0;

  return (
    <div className="lt-lab-runbar" ref={ref} tabIndex={-1} aria-label="Run">
      <RunVerifyPrompt />
      <div className="lt-lab-runbar-price">
        <p className="lt-lab-total">
          <span className="lt-num">
            {estimate.estimate && <span title="Some models bill by token, so this is an estimate.">~</span>}
            {state.kind === 'loading' ? (
              <span className="lt-skel lt-lab-balance-skel" aria-label="Reading the month" />
            ) : share === null ? (
              'Usage unknown'
            ) : estimate.usd === 0 ? (
              'Uses nothing'
            ) : (
              shareLine(share, estimate.items.length)
            )}
          </span>
        </p>
        <p className="lt-label lt-faint">
          {props.count === 0 ? (
            'No model can take this job yet.'
          ) : (
            <>
              <span className="lt-num">{props.count}</span> {props.count === 1 ? props.noun[0] : props.noun[1]}
              {props.draft && ' · Draft'}
              {props.skipped > 0 && (
                <>
                  {' '}
                  · <span className="lt-num">{props.skipped}</span> left out
                </>
              )}
              {share?.balance && (
                <>
                  {' '}
                  · <span className="lt-num">{credits(share.balance.left)}</span> of <span className="lt-num">{credits(share.balance.total)}</span> credits left
                </>
              )}
            </>
          )}
        </p>
      </div>

      {(short || usedUp) && (
        <p className="lt-lab-balance lt-label">
          <OutOfUsage />
        </p>
      )}

      <div className="lt-lab-runbar-go">
        {(props.error || props.blocked) && (
          <p className={props.error ? 'lt-lab-runbar-msg lt-lab-runbar-error' : 'lt-lab-runbar-msg'} role={props.error ? 'alert' : undefined}>
            {props.error ? props.error.message : props.blocked}
            {props.error?.short && (
              <>
                {' '}
                <OutOfUsage />
              </>
            )}
          </p>
        )}
        <button
          type="button"
          className="lt-btn lt-btn-primary lt-lab-run"
          aria-busy={props.busy}
          aria-disabled={props.blocked !== null || props.busy}
          aria-keyshortcuts="Meta+Enter Control+Enter"
          onClick={props.onRun}
        >
          {props.busy ? 'Starting' : props.count > 1 ? `Run ${props.count} ${props.noun[1]}` : 'Run'}
          <kbd className="lt-lab-kbd" aria-hidden="true">
            {props.modKey} ↵
          </kbd>
        </button>
      </div>
    </div>
  );
});

export default RunBar;
