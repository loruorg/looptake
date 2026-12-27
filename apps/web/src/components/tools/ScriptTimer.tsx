/** The script timer: paste a script, set a pace, and read its length and what to cut. */
import { useId, useState } from 'react';
import { SPEAKING_RATE_WPM } from '../../data/tools';
import { durationLabel, openingOf, spokenSeconds, wordsLeft, wordsOf } from '../../lib/tools/script';

const TARGETS = [15, 30, 60, 90] as const;
/** A viewer decides to stay in about this many seconds. */
const OPENING_SECONDS = 3;

const SAMPLE = `My landlord said the attic was empty.

It was, until I found the second door.

Behind it was a room with my name on the wall, and a date: tomorrow.

I called him to ask who lived here before me. He was quiet for a long time.

Then he said, "You did."`;

export default function ScriptTimer() {
  const id = useId();
  const [text, setText] = useState(SAMPLE);
  const [pace, setPace] = useState(SPEAKING_RATE_WPM);
  const words = wordsOf(text).length;

  return (
    <div className="lt-tool">
      <div className="lt-tool-in">
        <div className="lt-field">
          <label htmlFor={`${id}-text`}>Script</label>
          <textarea id={`${id}-text`} className="lt-input" rows={12} value={text} onChange={(event) => setText(event.target.value)} />
        </div>
        <div className="lt-field">
          <label htmlFor={`${id}-pace`}>Pace: {pace} words a minute</label>
          <input
            id={`${id}-pace`}
            className="lt-tool-range"
            type="range"
            min={100}
            max={220}
            step={5}
            value={pace}
            onChange={(event) => setPace(Number(event.target.value))}
          />
        </div>
      </div>

      <div className="lt-tool-out" aria-live="polite">
        <p className="lt-tool-figure">{durationLabel(spokenSeconds(words, pace))}</p>
        <p>
          {words} {words === 1 ? 'word' : 'words'}
        </p>
        <dl className="lt-tool-lines">
          {TARGETS.map((seconds) => {
            const left = wordsLeft(words, seconds, pace);
            return (
              <div key={seconds} data-over={left < 0 ? '' : undefined}>
                <dt>{seconds} s</dt>
                <dd>{left < 0 ? `Cut ${-left} ${left === -1 ? 'word' : 'words'}` : `Fits, ${left} ${left === 1 ? 'word' : 'words'} left`}</dd>
              </div>
            );
          })}
        </dl>
        {words > 0 && (
          <div className="lt-field">
            <h2 className="lt-tool-sub">Heard in the first {OPENING_SECONDS} seconds</h2>
            <p>{openingOf(text, OPENING_SECONDS, pace)}</p>
          </div>
        )}
      </div>
    </div>
  );
}
