/**
 * The pitch scorer island, for `/viral-app-principles`: `ContentScore.tsx` with the app rubric.
 * No network call or persistence; text stays in the tab.
 */
import { useId, useMemo, useState } from 'react';
import type { CSSProperties } from 'react';
import {
  APP_RUBRIC,
  MAX_INPUT_CHARACTERS,
  scoreText,
  weakestCriterion,
} from '../../lib/score';

/**
 * Three pitches of one imaginary product. Not claimed results.
 */
const PRESETS: readonly { readonly label: string; readonly text: string }[] = [
  {
    label: 'The category pitch',
    text: 'We built an all-in-one platform that streamlines your team productivity workflow.',
  },
  {
    label: 'The job pitch',
    text: 'Forward a receipt and your expense report writes itself before payroll closes.',
  },
  {
    label: 'The tension pitch',
    text: 'Your invoices get paid without you chasing anyone. 3 reminders, sent for you.',
  },
];

const START_TEXT = PRESETS[0]?.text ?? '';

export default function AppScore() {
  const inputId = useId();
  const [text, setText] = useState<string>(START_TEXT);

  const result = useMemo(() => scoreText(text, APP_RUBRIC), [text]);
  const weakest = useMemo(() => weakestCriterion(result), [result]);
  const empty = result.words === 0;

  return (
    <div className="lt-score">
      <div className="lt-score-panel lt-field">
        <label htmlFor={inputId}>Paste the sentence</label>
        <textarea
          id={inputId}
          className="lt-input lt-score-input"
          value={text}
          rows={3}
          maxLength={MAX_INPUT_CHARACTERS}
          spellCheck
          placeholder="The line one user would say to another. Not the tagline on the site."
          onChange={(event) => setText(event.target.value)}
        />
        <p className="lt-label lt-faint lt-score-count">
          <span className="lt-num">{result.words}</span> words,{' '}
          <span className="lt-num">{result.characters}</span> of {MAX_INPUT_CHARACTERS} characters
        </p>
        <div className="lt-cluster lt-score-presets">
          {PRESETS.map((preset) => (
            <button
              key={preset.label}
              type="button"
              className="lt-btn lt-btn-quiet lt-score-preset"
              onClick={() => setText(preset.text)}
            >
              {preset.label}
            </button>
          ))}
          <button type="button" className="lt-btn lt-btn-ghost" onClick={() => setText('')}>
            Clear
          </button>
        </div>
      </div>

      <div className="lt-score-verdict" aria-live="polite">
        <p className="lt-score-total">
          <span className="lt-num">{result.total}</span>
          <span className="lt-faint lt-label">/100</span>
        </p>
        <p className={`lt-pill ${result.total >= 70 ? 'lt-pill-signal' : 'lt-pill-accent'}`}>
          {empty ? 'Waiting' : result.band.label}
        </p>
        <p className="lt-dim lt-score-advice">
          {empty
            ? 'Type a line above. Nothing leaves this tab, so an unlaunched pitch stays yours.'
            : result.band.advice}
        </p>
        {!empty && (
          <p className="lt-faint lt-label lt-score-weakest">
            Weakest row: {weakest.label}, {weakest.points} of {weakest.weight}.
          </p>
        )}
      </div>

      <ol className="lt-score-rows">
        {result.criteria.map((criterion) => (
          <li key={criterion.id} className="lt-score-row">
            <div className="lt-score-row-head">
              <h3>{criterion.label}</h3>
              <p className="lt-num lt-score-points">
                {criterion.points}
                <span className="lt-faint">/{criterion.weight}</span>
              </p>
            </div>
            <div className="lt-meter-track lt-score-bar" aria-hidden="true">
              <span
                className="lt-meter-fill"
                style={{ '--lt-meter-value': criterion.points / criterion.weight } as CSSProperties}
              />
            </div>
            <p className="lt-dim lt-score-note">{criterion.note}</p>
            {(criterion.hits.length > 0 || criterion.misses.length > 0) && (
              <ul className="lt-score-chips">
                {criterion.hits.map((hit) => (
                  <li key={`hit-${hit}`} className="lt-score-chip lt-score-chip-hit">
                    {hit}
                  </li>
                ))}
                {criterion.misses.map((miss) => (
                  <li key={`miss-${miss}`} className="lt-score-chip lt-score-chip-miss">
                    {miss}
                  </li>
                ))}
              </ul>
            )}
          </li>
        ))}
      </ol>
    </div>
  );
}
