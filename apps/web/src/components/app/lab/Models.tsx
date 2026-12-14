/**
 * The model picker: search, one tag filter, and every model the run takes with its lab, what it is
 * best for and its price for the current settings. Up to six go to Compare (two for music; a dub
 * takes one). A model that cannot take the job is greyed out with the reason.
 *
 * The Model Advisor sits on top: it ranks picks for the shot and selects them in one press.
 */
import { useId, useMemo, useState } from 'react';
import type { CSSProperties } from 'react';
import type { CatalogModel } from '../../../lib/catalog';
import { DEFAULT_QUOTE_CHARACTERS } from '../../../lib/catalog';
import { formatCost } from '../../../lib/cost';
import type { RunKind, RunSettings } from '../../../lib/director';
import { eligible, estimateRun, maxModelsFor } from '../../../lib/director';
import type { Advice } from '../../../lib/lab';
import { int } from '../format';
import { MAX_COMPARE, MODELS_BY_ID, modelsOf, tagLabel, tagsOf } from './shared';

export type AdviceState =
  | { readonly kind: 'idle' }
  | { readonly kind: 'asking' }
  | { readonly kind: 'ready'; readonly advice: Advice }
  | { readonly kind: 'error'; readonly message: string };

interface Props {
  readonly kind: RunKind;
  readonly settings: RunSettings;
  readonly selected: readonly string[];
  readonly onToggle: (id: string) => void;
  readonly onSelectMany: (ids: string[]) => void;
  /** Null in the edit modes, where the Advisor does not apply. */
  readonly advisor: {
    readonly state: AdviceState;
    readonly onAsk: (budgetUsd: number | null) => void;
    readonly ready: boolean;
  } | null;
}

/** What the price beside a model is for: a tier, the characters, the source length, the languages. */
function priceBasis(settings: RunSettings, tier: string, items: number): string {
  switch (settings.kind) {
    case 'speech':
      return `${int(settings.characters ?? DEFAULT_QUOTE_CHARACTERS)} chars`;
    case 'voice':
      return settings.seconds !== undefined ? `${settings.seconds} s` : 'per minute';
    case 'dub':
      return `${items} ${items === 1 ? 'language' : 'languages'}`;
    case 'music':
      return 'one track';
    default:
      return tier === '*' ? 'one tier' : tier;
  }
}

function Price({ model, settings }: { readonly model: CatalogModel; readonly settings: RunSettings }) {
  const run = estimateRun([model], settings);
  const item = run.items[0];
  if (!item) return null;
  return (
    <span className="lt-lab-model-price">
      <span className="lt-num lt-lab-model-usd">
        {run.estimate && <span title="An estimate. The bill is the final price.">~</span>}
        {formatCost(run.usd)}
      </span>
      <span className="lt-num lt-faint">
        {priceBasis(settings, item.tier, run.items.length)}
      </span>
    </span>
  );
}

function AdvisorPanel({
  advisor,
  settings,
  selected,
  onSelectMany,
}: {
  readonly advisor: NonNullable<Props['advisor']>;
  readonly settings: RunSettings;
  readonly selected: readonly string[];
  readonly onSelectMany: (ids: string[]) => void;
}) {
  const ids = useId();
  const [budget, setBudget] = useState('');
  const budgetValue = budget.trim() === '' ? null : Number(budget);
  const budgetBad = budgetValue !== null && (!Number.isFinite(budgetValue) || budgetValue <= 0);
  const state = advisor.state;

  const picks = state.kind === 'ready' ? state.advice.picks.filter((pick) => MODELS_BY_ID.has(pick.model)) : [];
  const budgetPick = state.kind === 'ready' ? state.advice.budgetPick : null;
  const pickIds = picks.slice(0, MAX_COMPARE).map((pick) => pick.model);
  const allChosen = pickIds.length > 0 && pickIds.every((id) => selected.includes(id)) && selected.length === pickIds.length;

  return (
    <div className="lt-lab-advisor">
      <form
        className="lt-lab-advisor-ask"
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          if (budgetBad || !advisor.ready) return;
          advisor.onAsk(budgetValue);
        }}
      >
        <div className="lt-field">
          <label htmlFor={`${ids}-budget`}>
            Budget per take <span className="lt-faint">optional, USD</span>
          </label>
          <input
            id={`${ids}-budget`}
            className="lt-input lt-lab-input-sm"
            inputMode="decimal"
            placeholder="0.50"
            value={budget}
            aria-invalid={budgetBad ? true : undefined}
            onChange={(event) => setBudget(event.target.value)}
          />
        </div>
        <button
          type="submit"
          className="lt-btn lt-btn-quiet lt-btn-sm"
          aria-busy={state.kind === 'asking'}
          aria-disabled={!advisor.ready}
          title={advisor.ready ? undefined : 'Write the shot in the Director first.'}
        >
          {state.kind === 'asking' ? 'Asking' : 'Ask the Advisor'}
        </button>
      </form>
      <p className="lt-field-hint lt-faint">
        {advisor.ready
          ? 'Ranks models for this shot, duration, resolution and references. Free.'
          : 'Write the shot in the Director first. The Advisor reads it.'}
      </p>

      {state.kind === 'error' && (
        <p className="lt-alert" role="alert">
          {state.message}
        </p>
      )}

      {state.kind === 'ready' && (
        <div className="lt-lab-advice" role="region" aria-label="Advisor picks">
          {picks.length === 0 ? (
            <p className="lt-dim">No model fits these settings. Loosen the duration or resolution and ask again.</p>
          ) : (
            <ol className="lt-lab-picks">
              {picks.map((pick) => {
                const model = MODELS_BY_ID.get(pick.model);
                const item = model ? estimateRun([model], settings).items[0] : null;
                const usd = pick.usd ?? item?.usd ?? null;
                return (
                  <li key={pick.model} className="lt-lab-pick">
                    <span className="lt-lab-pick-head">
                      <span className="lt-lab-pick-name">{model?.name ?? pick.model}</span>
                      {budgetPick?.model === pick.model && <span className="lt-badge lt-badge-good">Budget pick</span>}
                      {usd !== null && <span className="lt-num lt-lab-pick-price">{formatCost(usd)}</span>}
                    </span>
                    <span className="lt-lab-fit">
                      <span className="lt-meter-track lt-lab-fit-track" aria-hidden="true">
                        <span className="lt-meter-fill" style={{ '--lt-meter-value': pick.fit / 100 } as CSSProperties} />
                      </span>
                      <span className="lt-num lt-label">
                        <span className="lt-sr-only">Fit </span>
                        {pick.fit}
                      </span>
                    </span>
                    {pick.reason && <span className="lt-lab-pick-reason lt-dim">{pick.reason}</span>}
                  </li>
                );
              })}
            </ol>
          )}
          {budgetPick && !picks.some((pick) => pick.model === budgetPick.model) && MODELS_BY_ID.has(budgetPick.model) && (
            <p className="lt-label">
              <span className="lt-badge lt-badge-good">Budget pick</span> {MODELS_BY_ID.get(budgetPick.model)?.name}
              {budgetPick.reason ? `. ${budgetPick.reason}` : ''}
            </p>
          )}
          <div className="lt-cluster">
            {pickIds.length > 0 && (
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-pressed={allChosen}
                onClick={() => onSelectMany(pickIds)}
              >
                {allChosen ? 'Picks selected' : `Select ${pickIds.length === 1 ? 'the pick' : `these ${pickIds.length}`}`}
              </button>
            )}
            {budgetPick && MODELS_BY_ID.has(budgetPick.model) && (
              <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => onSelectMany([budgetPick.model])}>
                Only the budget pick
              </button>
            )}
          </div>
          {state.advice.excluded.length > 0 && (
            <details className="lt-lab-excluded">
              <summary>
                <span className="lt-num">{state.advice.excluded.length}</span> excluded
              </summary>
              <ul>
                {state.advice.excluded.map((entry) => (
                  <li key={entry.model}>
                    <strong>{MODELS_BY_ID.get(entry.model)?.name ?? entry.model}</strong>{' '}
                    <span className="lt-dim">{entry.reason}</span>
                  </li>
                ))}
              </ul>
            </details>
          )}
        </div>
      )}
    </div>
  );
}

export default function Models(props: Props) {
  const ids = useId();
  const [query, setQuery] = useState('');
  const [tag, setTag] = useState<string | null>(null);

  const all = useMemo(() => modelsOf(props.kind), [props.kind]);
  const tags = useMemo(() => tagsOf(all), [all]);
  const activeTag = tag !== null && tags.includes(tag) ? tag : null;

  const needle = query.trim().toLowerCase();
  const shown = all.filter(
    (model) =>
      (activeTag === null || model.tags.includes(activeTag)) &&
      (needle === '' ||
        `${model.name} ${model.lab} ${model.bestFor ?? ''} ${model.tags.join(' ')}`.toLowerCase().includes(needle)),
  );
  const most = maxModelsFor(props.kind);
  // A kind that takes one model swaps the pick instead of filling up.
  const single = most === 1;
  const full = !single && props.selected.length >= most;
  const compare = all.length > 1 && !single;

  return (
    <section className="lt-panel lt-lab-panel lt-lab-models" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Models</h2>
        {compare && (
          <p className="lt-label lt-faint" aria-live="polite">
            <span className="lt-num">{props.selected.length}</span> of <span className="lt-num">{most}</span> for
            Compare
          </p>
        )}
      </div>

      {props.advisor && (
        <details className="lt-lab-disclosure lt-lab-advisor-wrap" open={props.advisor.state.kind !== 'idle' ? true : undefined}>
          <summary>Model Advisor</summary>
          <AdvisorPanel
            advisor={props.advisor}
            settings={props.settings}
            selected={props.selected}
            onSelectMany={props.onSelectMany}
          />
        </details>
      )}

      {all.length > 3 && (
        <>
          <div className="lt-field lt-lab-search">
            <label className="lt-sr-only" htmlFor={`${ids}-search`}>
              Search models
            </label>
            <input
              id={`${ids}-search`}
              className="lt-input"
              type="search"
              placeholder={`Search ${all.length} models`}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </div>
          {tags.length > 0 && (
            <div className="lt-lab-tags" role="group" aria-label="Filter by tag">
              <button
                type="button"
                className="lt-lab-tag"
                aria-pressed={activeTag === null}
                onClick={() => setTag(null)}
              >
                All
              </button>
              {tags.map((entry) => (
                <button
                  key={entry}
                  type="button"
                  className="lt-lab-tag"
                  aria-pressed={activeTag === entry}
                  onClick={() => setTag(activeTag === entry ? null : entry)}
                >
                  {tagLabel(entry)}
                </button>
              ))}
            </div>
          )}
        </>
      )}

      <p className="lt-sr-only" aria-live="polite">
        {shown.length} {shown.length === 1 ? 'model' : 'models'} shown.
      </p>

      {shown.length === 0 ? (
        <p className="lt-dim lt-lab-none">
          No model matches.{' '}
          <button
            type="button"
            className="lt-lab-link"
            onClick={() => {
              setQuery('');
              setTag(null);
            }}
          >
            Clear the search
          </button>
        </p>
      ) : (
        <ul className="lt-lab-model-list">
          {shown.map((model) => {
            const on = props.selected.includes(model.id);
            const reason = eligible(model, props.settings);
            const blocked = !on && (reason !== null || (full && compare));
            const why =
              reason ?? (full && !on && compare ? `${props.kind === 'music' ? 'Music' : 'Compare'} holds ${most} models.` : null);
            const inputId = `${ids}-${model.id}`;
            return (
              <li key={model.id} className="lt-lab-model" data-on={on} data-blocked={reason !== null}>
                <input
                  id={inputId}
                  type={single ? 'radio' : 'checkbox'}
                  name={single ? `${ids}-model` : undefined}
                  checked={on}
                  disabled={blocked}
                  aria-describedby={`${inputId}-about`}
                  onChange={() => props.onToggle(model.id)}
                />
                <label htmlFor={inputId} className="lt-lab-model-body">
                  <span className="lt-lab-model-name">
                    {model.name}
                    <span className="lt-lab-model-lab">{model.lab}</span>
                  </span>
                  <span className="lt-lab-model-about" id={`${inputId}-about`}>
                    {why !== null ? (
                      <span className={reason !== null ? 'lt-lab-model-why' : 'lt-faint'}>{why}</span>
                    ) : (
                      <span className="lt-dim">{model.bestFor ?? model.tags.map(tagLabel).join(', ')}</span>
                    )}
                  </span>
                </label>
                <Price model={model} settings={props.settings} />
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
