/** The AI video cost calculator: length, takes, resolution and sound in, a price range out. */
import { useId, useState } from 'react';
import NumberField, { amount } from './NumberField';
import { RESOLUTIONS, costLabel, generatedSeconds, type PriceRow, type Resolution } from '../../lib/tools/videoCost';

interface Props {
  readonly rows: readonly PriceRow[];
}

export default function VideoCost({ rows }: Props) {
  const id = useId();
  const [seconds, setSeconds] = useState('60');
  const [takes, setTakes] = useState('2');
  const [resolution, setResolution] = useState<Resolution>('720p');
  const [sound, setSound] = useState(true);
  const row = rows.find((entry) => entry.resolution === resolution && entry.sound === sound);
  const made = generatedSeconds(amount(seconds), amount(takes));

  return (
    <div className="lt-tool">
      <div className="lt-tool-in">
        <div className="lt-tool-pair">
          <NumberField label="Finished video" unit="s" value={seconds} onChange={setSeconds} />
          <NumberField label="Takes of each shot" value={takes} onChange={setTakes} />
          <div className="lt-field">
            <label htmlFor={`${id}-resolution`}>Resolution</label>
            <select
              id={`${id}-resolution`}
              className="lt-input"
              value={resolution}
              onChange={(event) => setResolution(RESOLUTIONS.find((entry) => entry === event.target.value) ?? '720p')}
            >
              {RESOLUTIONS.map((entry) => (
                <option key={entry}>{entry}</option>
              ))}
            </select>
          </div>
          <div className="lt-field">
            <label htmlFor={`${id}-sound`}>Sound from the model</label>
            <select
              id={`${id}-sound`}
              className="lt-input"
              value={sound ? 'yes' : 'no'}
              onChange={(event) => setSound(event.target.value === 'yes')}
            >
              <option value="yes">Yes</option>
              <option value="no">No</option>
            </select>
          </div>
        </div>
      </div>

      <div className="lt-tool-out" aria-live="polite">
        {row ? (
          <>
            <p className="lt-tool-figure">{costLabel(row.median * made)}</p>
            <p>
              On the middle of {row.models} {row.models === 1 ? 'model' : 'models'}, for {made.toLocaleString('en-US')} generated seconds.
            </p>
            <dl className="lt-tool-lines">
              <div>
                <dt>Cheapest model</dt>
                <dd>{costLabel(row.low * made)}</dd>
              </div>
              <div>
                <dt>Most expensive model</dt>
                <dd>{costLabel(row.high * made)}</dd>
              </div>
            </dl>
          </>
        ) : (
          <p>No model makes sound at this resolution. Turn the sound off, and add it in the edit.</p>
        )}
      </div>
    </div>
  );
}
