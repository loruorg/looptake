/**
 * The video prompt builder: a subject, the camera and the look, as one prompt. The controls come
 * from the page, which reads them from the Director's own lists, so a pick writes the same words
 * here as in Looptake.
 */
import { useId, useState } from 'react';
import { surprise, videoPrompt, type PromptControl, type PromptPicks } from '../../lib/tools/prompt';
import CopyButton from './CopyButton';

interface Clip {
  readonly preview: string;
  readonly poster: string;
}

interface Props {
  /** The camera move comes first. */
  readonly controls: readonly PromptControl[];
  /** A clip of each camera move that has one, by move id. */
  readonly clips: Readonly<Record<string, Clip>>;
  readonly subject: string;
  readonly picks: PromptPicks;
}

/** How many controls a surprise fills beside the camera move. */
const EXTRA = 3;

export default function PromptBuilder({ controls, clips, subject: firstSubject, picks: firstPicks }: Props) {
  const id = useId();
  const [subject, setSubject] = useState(firstSubject);
  const [picks, setPicks] = useState<PromptPicks>(firstPicks);
  const prompt = videoPrompt(subject, controls, picks);
  const move = controls[0].options.find((option) => option.id === picks[controls[0].key]);
  const clip = move && clips[move.id];
  const lab = `/app/lab?mode=video${move ? `&move=${move.id}` : ''}`;

  return (
    <div className="lt-tool">
      <div className="lt-tool-in">
        <div className="lt-field">
          <label htmlFor={`${id}-subject`}>What happens in the shot</label>
          <textarea
            id={`${id}-subject`}
            className="lt-input"
            rows={3}
            maxLength={600}
            value={subject}
            onChange={(event) => setSubject(event.target.value)}
          />
        </div>
        <div className="lt-tool-pair">
          {controls.map((control) => (
            <div className="lt-field" key={control.key}>
              <label htmlFor={`${id}-${control.key}`}>{control.label}</label>
              <select
                id={`${id}-${control.key}`}
                className="lt-input"
                value={picks[control.key] ?? ''}
                onChange={(event) => setPicks({ ...picks, [control.key]: event.target.value })}
              >
                <option value="">Any</option>
                {control.options.map((option) => (
                  <option key={option.id} value={option.id}>
                    {option.name}
                  </option>
                ))}
              </select>
            </div>
          ))}
        </div>
        <div className="lt-actions">
          <button type="button" className="lt-btn lt-btn-quiet" onClick={() => setPicks(surprise(controls, EXTRA))}>
            Surprise me
          </button>
          <button type="button" className="lt-btn lt-btn-ghost" onClick={() => setPicks({})}>
            Clear the picks
          </button>
        </div>
      </div>

      <div className="lt-tool-out">
        {clip && move && (
          <figure className="lt-tool-clip">
            <video key={clip.preview} src={clip.preview} poster={clip.poster} autoPlay muted loop playsInline aria-hidden="true" />
            <figcaption>{move.name}</figcaption>
          </figure>
        )}
        <pre className="lt-tool-text" aria-live="polite">
          {prompt || 'Write what happens in the shot.'}
        </pre>
        <div className="lt-actions">
          <CopyButton text={prompt} label="Copy the prompt" />
          <a className="lt-btn lt-btn-quiet" href={`/app/sign-up?next=${encodeURIComponent(lab)}`}>
            {move ? `Use ${move.name} in Looptake` : 'Open Looptake'}
          </a>
        </div>
      </div>
    </div>
  );
}
