/**
 * The Effects picker beside Recipes: choosing an effect loads its prompt, model, length, frame and
 * sound into the Lab. The photo it works on goes in as the first frame or a reference, with the
 * Lab's own attach controls.
 */
import { useId } from 'react';
import { EFFECTS } from '../../../data/effects';
import type { Effect } from '../../../data/presets';
import type { DirectorKind } from '../../../lib/director';

interface Props {
  readonly kind: DirectorKind;
  readonly chosen: string | null;
  readonly onChoose: (effect: Effect) => void;
  readonly onClear: () => void;
}

export default function Effects({ kind, chosen, onChoose, onClear }: Props) {
  const ids = useId();
  const shown = EFFECTS.filter((effect) => effect.output === kind).toSorted(
    (a, b) => Number(b.trending === true) - Number(a.trending === true),
  );
  const effect = EFFECTS.find((entry) => entry.id === chosen) ?? null;
  if (shown.length === 0) return null;
  return (
    <div className="lt-lab-recipes">
      <div className="lt-lab-recipes-head">
        <span className="lt-label" id={`${ids}-label`}>
          <strong>Effects</strong>
          <span className="lt-faint"> · one photo in, one effect out</span>
        </span>
        {effect && (
          <button type="button" className="lt-lab-link lt-label" onClick={onClear}>
            Clear
          </button>
        )}
      </div>
      <div className="lt-lab-recipe-row" role="group" aria-labelledby={`${ids}-label`}>
        {shown.map((entry) => (
          <button
            key={entry.id}
            type="button"
            className="lt-lab-recipe"
            aria-pressed={entry.id === chosen}
            title={entry.summary}
            onClick={() => onChoose(entry)}
          >
            {entry.name}
          </button>
        ))}
      </div>
      {effect && (
        <p className="lt-field-hint lt-faint">
          {effect.summary}. Attach your {effect.step.settings.firstFrame ? 'photo as the first frame' : 'picture as a reference'},
          then Run.
        </p>
      )}
    </div>
  );
}
