/**
 * Productions: every multi-scene video of the workspace, and the form that starts one.
 *
 * A row shows its stages as a strip of marks, so a person sees at a glance which production waits
 * for them. The form needs a title, a template and an idea; everything else has the template's
 * default.
 */
import { useEffect, useState } from 'react';
import type { FormEvent } from 'react';
import { apiErrorMessage } from '../../../lib/api';
import {
  STAGE_LABELS,
  createProduction,
  listProductions,
  listSeries,
  listTemplates,
  usd,
} from '../../../lib/productions';
import type { Aspect, ProductionSummary, Series, Template } from '../../../lib/productions';
import { Failed, Loading } from '../ScreenState';
import { RunVerifyPrompt } from '../VerifyPrompt';
import { useLoad } from '../useLoad';
import { inCredits, useCostUnit } from '../../../lib/cost';

const STATUS_WORDS: Record<ProductionSummary['status'], string> = {
  idle: 'Paused',
  running: 'Working',
  approval: 'Waits for you',
  failed: 'Stopped',
  done: 'Ready to post',
  published: 'Posted',
};

interface Lists {
  productions: ProductionSummary[];
  templates: Template[];
  series: Series[];
}

/** What a link asks to start: `?template=` and `?idea=`, from the home page's start bar. */
interface Ask {
  readonly template: string | null;
  readonly idea: string;
}

function readAsk(): Ask | null {
  const query = new URLSearchParams(window.location.search);
  const template = query.get('template');
  const idea = query.get('idea')?.trim().slice(0, 4000) ?? '';
  return template || idea ? { template, idea } : null;
}

function NewProduction({ templates, series, ask }: { readonly templates: Template[]; readonly series: Series[]; readonly ask: Ask | null }) {
  const [template, setTemplate] = useState(
    templates.find((entry) => entry.id === ask?.template)?.id ?? templates[1]?.id ?? templates[0]?.id ?? '',
  );
  const [title, setTitle] = useState('');
  const [idea, setIdea] = useState(ask?.idea ?? '');
  const [seconds, setSeconds] = useState('');
  const [aspect, setAspect] = useState<Aspect | ''>('');
  const [seriesId, setSeriesId] = useState('');
  const [draft, setDraft] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const chosen = templates.find((entry) => entry.id === template);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const made = await createProduction({
        title,
        template,
        idea,
        seconds: seconds ? Number(seconds) : undefined,
        aspect: aspect || undefined,
        seriesId: seriesId || undefined,
        draft,
      });
      window.location.assign(`/app/production?id=${encodeURIComponent(made.id)}`);
    } catch (cause) {
      setError(apiErrorMessage(cause));
      setBusy(false);
    }
  }

  return (
    <form className="lt-pr-new" onSubmit={submit}>
      <div className="lt-pr-new-grid">
        <div className="lt-field">
          <label htmlFor="pr-template">Template</label>
          <select id="pr-template" className="lt-input" value={template} onChange={(event) => setTemplate(event.target.value)}>
            {templates.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.name}
              </option>
            ))}
          </select>
          {chosen && <p className="lt-field-hint lt-faint">{chosen.summary}</p>}
        </div>
        <div className="lt-field">
          <label htmlFor="pr-title">Title</label>
          <input id="pr-title" className="lt-input" required maxLength={120} value={title} onChange={(event) => setTitle(event.target.value)} />
        </div>
        <div className="lt-field lt-pr-wide">
          <label htmlFor="pr-idea">Idea</label>
          <textarea
            id="pr-idea"
            className="lt-input"
            rows={3}
            required
            maxLength={4000}
            placeholder="A night-shift nurse finds a note in a dryer at 3 a.m. It was meant for someone else."
            value={idea}
            onChange={(event) => setIdea(event.target.value)}
          />
        </div>
        <div className="lt-field">
          <label htmlFor="pr-seconds">Length in seconds</label>
          <input
            id="pr-seconds"
            className="lt-input"
            type="number"
            min={5}
            max={600}
            placeholder={chosen ? String(chosen.seconds.default) : ''}
            value={seconds}
            onChange={(event) => setSeconds(event.target.value)}
          />
        </div>
        <div className="lt-field">
          <label htmlFor="pr-aspect">Frame</label>
          <select id="pr-aspect" className="lt-input" value={aspect} onChange={(event) => setAspect(event.target.value as Aspect | '')}>
            <option value="">{chosen ? `${chosen.aspect} (the template’s)` : 'The template’s'}</option>
            <option value="9:16">9:16</option>
            <option value="16:9">16:9</option>
            <option value="1:1">1:1</option>
          </select>
        </div>
        {series.length > 0 && (
          <div className="lt-field">
            <label htmlFor="pr-series">Series</label>
            <select id="pr-series" className="lt-input" value={seriesId} onChange={(event) => setSeriesId(event.target.value)}>
              <option value="">None</option>
              {series.map((entry) => (
                <option key={entry.id} value={entry.id}>
                  {entry.title}
                </option>
              ))}
            </select>
          </div>
        )}
        <label className="lt-pr-check">
          <input type="checkbox" checked={draft} onChange={(event) => setDraft(event.target.checked)} />
          Draft takes: the cheapest tier of each model
        </label>
      </div>
      {error && (
        <p className="lt-error" role="alert">
          {error}
        </p>
      )}
      <div className="lt-pr-actions">
        <button type="submit" className="lt-btn lt-btn-primary" disabled={busy || !title.trim() || !idea.trim()}>
          {busy ? 'Starting…' : 'Write the script'}
        </button>
        {inCredits() && <p className="lt-field-hint lt-faint">The script takes at least 1 credit.</p>}
        <RunVerifyPrompt />
      </div>
    </form>
  );
}

function StageMarks({ stages }: { readonly stages: ProductionSummary['stages'] }) {
  return (
    <ol className="lt-pr-marks" aria-label="Stages">
      {stages
        .filter((stage) => stage.stage !== 'brief')
        .map((stage) => (
          <li key={stage.stage} className={`lt-pr-mark lt-pr-mark-${stage.status}`} title={`${STAGE_LABELS[stage.stage]}: ${stage.status}`}>
            <span className="lt-sr-only">
              {STAGE_LABELS[stage.stage]}: {stage.status}
            </span>
          </li>
        ))}
    </ol>
  );
}

export default function Productions() {
  useCostUnit();
  const [creating, setCreating] = useState(false);
  const [ask, setAsk] = useState<Ask | null>(null);
  // Read after mount: the page is static.
  useEffect(() => {
    const asked = readAsk();
    setAsk(asked);
    if (asked) setCreating(true);
  }, []);
  const loaded = useLoad<Lists>(
    async (signal) => {
      const [productions, templates, series] = await Promise.all([listProductions(signal), listTemplates(signal), listSeries(signal)]);
      return { productions, templates, series };
    },
    [],
  );
  const templateName = (id: string) => loaded.data?.templates.find((entry) => entry.id === id)?.name ?? id;

  return (
    <div className="lt-screen">
      <div className="lt-screen-head">
        <div>
          <h1>Productions</h1>
          <p>Videos with more than one shot, from an idea to the final cut.</p>
        </div>
        <button type="button" className="lt-btn lt-btn-primary" onClick={() => setCreating((open) => !open)} aria-expanded={creating}>
          {creating ? 'Close' : 'New production'}
        </button>
      </div>

      {creating && loaded.data && <NewProduction templates={loaded.data.templates} series={loaded.data.series} ask={ask} />}

      {loaded.error !== null && !loaded.data && <Failed error={loaded.error} onRetry={loaded.reload} />}
      {loaded.pending && !loaded.data && <Loading label="Reading your productions" />}
      {loaded.data && loaded.data.productions.length === 0 && !creating && (
        <div className="lt-pr-empty">
          <p>No productions yet. Start one from an idea: a micro-drama episode, a UGC ad, a music video.</p>
          <button type="button" className="lt-btn lt-btn-quiet" onClick={() => setCreating(true)}>
            New production
          </button>
        </div>
      )}
      {loaded.data && loaded.data.productions.length > 0 && (
        <ul className="lt-pr-list">
          {loaded.data.productions.map((production) => (
            <li key={production.id}>
              <a className="lt-pr-row" href={`/app/production?id=${encodeURIComponent(production.id)}`}>
                <span className={`lt-pr-poster lt-pr-poster-${production.aspect.replace(':', 'x')}`}>
                  {production.posterUrl && <img src={production.posterUrl} alt="" loading="lazy" />}
                </span>
                <span className="lt-pr-row-text">
                  <span className="lt-pr-row-title">
                    {production.episode ? `${production.episode}. ` : ''}
                    {production.title}
                  </span>
                  <span className="lt-faint">
                    {templateName(production.template)} · {STATUS_WORDS[production.status]}
                    {production.estimateUsd > 0 ? ` · about ${usd(production.estimateUsd)} still to spend` : ''}
                  </span>
                  <StageMarks stages={production.stages} />
                </span>
              </a>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
