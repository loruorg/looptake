/**
 * The hook scorer island, for `/hook-analyzer`. A view over `src/lib/score.ts`; no network call.
 *
 * Hydrated `client:idle`, since it is the page's first screen. The server markup already holds a
 * worked example. Each row shows its points, a note and the tokens that earned or cost points.
 */
import { useId, useMemo, useState } from 'react';
import type { CSSProperties } from 'react';
import {
  CONTENT_RUBRIC,
  MAX_INPUT_CHARACTERS,
  scoreText,
  weakestCriterion,
} from '../../lib/score';

/**
 * Three worked examples, each moving one row of the rubric. Not claimed results.
 */
const PRESETS: readonly { readonly label: string; readonly text: string }[] = [
  {
    label: 'A weak one',
    text: 'We are excited to share our amazing new platform for busy teams.',
  },
  {
    label: 'The same idea, fixed',
    text: 'Your team loses 4 hours a week to status meetings. Here is what we replaced them with.',
  },
  {
    label: 'No number at all',
    text: 'Stop editing your hooks. Write five new ones instead.',
  },
];

const START_TEXT = PRESETS[0]?.text ?? '';

export default function ContentScore() {
  const inputId = useId();
  const [text, setText] = useState<string>(START_TEXT);

  // Every keystroke rescores the line. That is affordable because `scoreText` is a few table
  // lookups over at most 300 characters; memoising is here to keep React from doing it twice
  // per render, not because the work is expensive.
  const result = useMemo(() => scoreText(text, CONTENT_RUBRIC), [text]);
  const weakest = useMemo(() => weakestCriterion(result), [result]);
  const empty = result.words === 0;

  return (
    <div className="lt-score">
      <div className="lt-score-panel lt-field">
        <label htmlFor={inputId}>Paste a hook</label>
        <textarea
          id={inputId}
          className="lt-input lt-score-input"
          value={text}
          rows={3}
          maxLength={MAX_INPUT_CHARACTERS}
          spellCheck
          placeholder="The first line on screen, or the first line spoken."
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
            ? 'Type a line above. Nothing is sent anywhere: the scoring runs in this tab.'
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
