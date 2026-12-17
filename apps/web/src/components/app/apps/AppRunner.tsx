/**
 * The runner of one app or effect: its preview, a form from its inputs, the price at its defaults,
 * Run, then each step as the chain runs it and the results, each with "Use in" to keep working on
 * it in Create. A run keeps going on the server when the tab closes.
 */
import { useEffect, useId, useState } from 'react';
import type { PresetInput } from '../../../data/presets';
import { apiErrorMessage } from '../../../lib/api';
import type { AppView } from '../../../lib/apps';
import { getApp, missingInputs, needsConsent, runApp, runBody } from '../../../lib/apps';
import { formatCost } from '../../../lib/cost';
import type { Chain } from '../../../lib/chain';
import { CHAIN_POLL_MS, fetchChain } from '../../../lib/chain';
import type { Reference } from '../../../lib/lab';
import { FACESWAP_CONSENT, TOOL_MAX_SECONDS, listReferences } from '../../../lib/lab';
import { sourceLinks } from '../../../lib/labSource';
import { currentWorkspaceId } from '../../../lib/workspace';
import UseIn from '../lab/UseIn';
import { PictureField, SourceClip } from '../lab/ToolParts';
import { Failed, Loading } from '../ScreenState';
import { RunVerifyPrompt } from '../VerifyPrompt';
import { useLoad } from '../useLoad';

/** Which elements an Element input offers. */
const PICKS: Partial<Record<PresetInput['kind'], Reference['kind'][]>> = {
  character: ['character'],
  product: ['product', 'prop'],
  location: ['location'],
  image: ['character', 'product', 'prop', 'location', 'outfit', 'style'],
};

function Field({
  input,
  value,
  onValue,
  seconds,
  onSeconds,
  references,
  workspaceId,
}: {
  readonly input: PresetInput;
  readonly value: string;
  readonly onValue: (next: string) => void;
  readonly seconds: string;
  readonly onSeconds: (next: string) => void;
  readonly references: readonly Reference[];
  readonly workspaceId: string | null;
}) {
  const id = useId();
  const hint = input.hint ?? '';
  const kinds = PICKS[input.kind];
  if (kinds) {
    return (
      <PictureField
        id={id}
        label={input.label}
        hint={hint}
        value={value}
        onChange={onValue}
        picks={references.filter((entry) => kinds.includes(entry.kind) && entry.imageUrl !== null)}
        optional={input.optional === true}
        workspaceId={workspaceId}
      />
    );
  }
  if (input.kind === 'video') {
    return (
      <SourceClip
        id={id}
        source={{ url: value, seconds }}
        max={TOOL_MAX_SECONDS.remix}
        onSource={(patch) => {
          if (patch.sourceUrl !== undefined) onValue(patch.sourceUrl);
          if (patch.seconds !== undefined) onSeconds(patch.seconds);
        }}
        hint={hint}
        workspaceId={workspaceId}
        side={null}
      />
    );
  }
  if (input.kind === 'choice') {
    return (
      <div className="lt-field">
        <label htmlFor={id}>{input.label}</label>
        <select id={id} className="lt-select" value={value || input.options?.[0]?.value} onChange={(event) => onValue(event.target.value)}>
          {(input.options ?? []).map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
      </div>
    );
  }
  return (
    <div className="lt-field lt-lab-wide">
      <label htmlFor={id}>
        {input.label} {input.optional && <span className="lt-faint">optional</span>}
      </label>
      <input
        id={id}
        className="lt-input"
        type={input.kind === 'url' || input.kind === 'audio' ? 'url' : 'text'}
        maxLength={input.kind === 'text' ? 500 : 2048}
        placeholder={input.placeholder}
        value={value}
        onChange={(event) => onValue(event.target.value)}
      />
      {hint && <p className="lt-field-hint lt-faint">{hint}</p>}
    </div>
  );
}

function Results({ chain }: { readonly chain: Chain }) {
  return (
    <ol className="lt-app-steps">
      {chain.steps.map((step) => {
        const result = step.result;
        return (
          <li key={step.number} className="lt-app-step" data-status={step.status}>
            <p className="lt-app-step-head">
              <span className="lt-num">{step.number}</span> {step.title}
              <span className="lt-faint"> · {step.status}</span>
            </p>
            {step.error && <p className="lt-app-error">{step.error}</p>}
            {result && (
              <div className="lt-app-result">
                {result.kind === 'video' ? (
                  <video src={result.url} controls playsInline preload="metadata" />
                ) : result.kind === 'image' ? (
                  <img src={result.url} alt={step.title} />
                ) : (
                  <audio src={result.url} controls preload="metadata" />
                )}
                <div className="lt-app-result-actions">
                  <a className="lt-btn lt-btn-ghost lt-btn-sm" href={result.url} download>
                    Download
                  </a>
                  <UseIn links={sourceLinks(result.kind, result.url, result.seconds)} label="Open in Create" />
                </div>
              </div>
            )}
          </li>
        );
      })}
    </ol>
  );
}

function Runner({ view }: { readonly view: AppView }) {
  const workspaceId = currentWorkspaceId();
  const [values, setValues] = useState<Record<string, string>>({});
  const [seconds, setSeconds] = useState('');
  const [consent, setConsent] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [running, setRunning] = useState(false);
  const [chain, setChain] = useState<Chain | null>(null);
  const references = useLoad((signal) => listReferences(workspaceId, signal), [workspaceId]);

  useEffect(() => {
    if (chain === null || chain.status !== 'running') return;
    const timer = window.setTimeout(() => {
      fetchChain(chain.id).then(setChain, () => undefined);
    }, CHAIN_POLL_MS);
    return () => window.clearTimeout(timer);
  }, [chain]);

  const takesClip = view.inputs.some((input) => input.kind === 'video');
  const missing = missingInputs(view, values);
  const consentNeeded = needsConsent(view);
  const ready = missing.length === 0 && (!consentNeeded || consent) && (!takesClip || Number(seconds) > 0);

  const run = async () => {
    setError(null);
    setRunning(true);
    try {
      const body = runBody(view, values, {
        ...(takesClip ? { seconds: Math.ceil(Number(seconds)) } : {}),
        ...(consentNeeded ? { consent } : {}),
        ...(workspaceId ? { workspaceId } : {}),
      });
      setChain(await runApp(view.id, body));
    } catch (failure) {
      setError(apiErrorMessage(failure));
    } finally {
      setRunning(false);
    }
  };

  return (
    <div className="lt-screen lt-app-runner">
      <div className="lt-app-intro">
        {view.preview && (
          <video className="lt-app-preview" src={view.preview.preview} poster={view.preview.poster} muted loop playsInline autoPlay aria-hidden="true" />
        )}
        <div>
          <p className="lt-faint">
            <a href="/app/apps">Apps</a>
          </p>
          <h1>{view.name}</h1>
          <p>{view.summary}</p>
        </div>
      </div>

      <form
        className="lt-app-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (ready && !running) void run();
        }}
      >
        {view.inputs.map((input) => (
          <Field
            key={input.key}
            input={input}
            value={values[input.key] ?? ''}
            onValue={(next) => setValues((current) => ({ ...current, [input.key]: next }))}
            seconds={seconds}
            onSeconds={setSeconds}
            references={references.data ?? []}
            workspaceId={workspaceId}
          />
        ))}
        {consentNeeded && (
          <div className="lt-tool-consent lt-lab-wide" data-on={consent}>
            <input id="lt-app-consent" type="checkbox" checked={consent} onChange={(event) => setConsent(event.target.checked)} />
            <label htmlFor="lt-app-consent">{FACESWAP_CONSENT}</label>
          </div>
        )}
        <div className="lt-app-run">
          <button type="submit" className="lt-btn lt-btn-primary" disabled={!ready || running}>
            {running ? 'Starting' : 'Run'}
          </button>
          {view.estimateUsd !== null && (
            <span className="lt-faint">
              About <span className="lt-num">{formatCost(view.estimateUsd)}</span> at these settings
            </span>
          )}
          {missing.length > 0 && <span className="lt-faint">Add {missing.map((input) => input.label.toLowerCase()).join(', ')}.</span>}
        </div>
        {error && (
          <p className="lt-app-error" role="alert">
            {error}
          </p>
        )}
        <RunVerifyPrompt />
      </form>

      {chain && (
        <section aria-labelledby="lt-app-results">
          <h2 id="lt-app-results" className="lt-apps-title">
            {chain.status === 'running' ? 'Running' : chain.status === 'succeeded' ? 'Done' : 'Stopped'}
          </h2>
          {chain.error && <p className="lt-app-error">{chain.error}</p>}
          <Results chain={chain} />
        </section>
      )}
    </div>
  );
}

export default function AppRunner({ id }: { readonly id: string }) {
  const loaded = useLoad((signal) => getApp(id, signal), [id]);
  if (loaded.error && loaded.data === null) return <Failed error={loaded.error} onRetry={loaded.reload} title="This app could not be read." />;
  if (loaded.data === null) return <Loading label="Reading the app" rows={2} height="10rem" />;
  const view = loaded.data;
  if (!view.available) {
    return (
      <div className="lt-screen">
        <h1>{view.name}</h1>
        <p>{view.needs ?? 'This instance has no model for this app yet.'}</p>
        <a className="lt-btn lt-btn-quiet" href="/app/apps">
          All apps
        </a>
      </div>
    );
  }
  return <Runner view={view} />;
}
