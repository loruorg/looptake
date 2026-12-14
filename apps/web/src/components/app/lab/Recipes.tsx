/**
 * The Recipes picker at the top of the Director. Choosing a recipe fills the Lab at once, with each
 * slot's example; typing the slots and pressing Update fills it again with your words.
 */
import { useEffect, useId, useRef } from 'react';
import type { FormEvent } from 'react';
import { RECIPES } from '../../../data/recipes';
import type { Recipe } from '../../../data/recipes';
import type { DirectorKind } from '../../../lib/director';
import { MODELS_BY_ID } from './shared';

const KIND_WORD: Record<Recipe['kind'], string> = { video: 'Video', image: 'Image', avatar: 'Presenter' };

interface Props {
  /** The Director's kind: the picker shows its recipes. */
  readonly kind: DirectorKind;
  readonly chosen: string | null;
  readonly values: Readonly<Record<string, string>>;
  readonly onChoose: (recipe: Recipe) => void;
  readonly onValues: (values: Record<string, string>) => void;
  readonly onApply: (recipe: Recipe) => void;
  readonly onClear: () => void;
}

export default function Recipes({ kind, chosen, values, onChoose, onValues, onApply, onClear }: Props) {
  const ids = useId();
  // The Director's own kind, and the presenter beside video. Image recipes show in Image mode.
  const shown = RECIPES.filter((recipe) => recipe.kind === kind || (kind === 'video' && recipe.kind === 'avatar'));
  const recipe = RECIPES.find((entry) => entry.id === chosen) ?? null;
  const row = useRef<HTMLDivElement>(null);

  // On a phone the row scrolls: bring the chosen recipe into it, as the nav does with its section.
  useEffect(() => {
    const strip = row.current;
    const pressed = strip?.querySelector<HTMLElement>('[aria-pressed="true"]');
    if (!strip || !pressed || strip.scrollWidth <= strip.clientWidth) return;
    const box = strip.getBoundingClientRect();
    const item = pressed.getBoundingClientRect();
    strip.scrollLeft += item.left - box.left - (box.width - item.width) / 2;
  }, [chosen]);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (recipe) onApply(recipe);
  }

  return (
    <div className="lt-lab-recipes">
      <div className="lt-lab-recipes-head">
        <span className="lt-label" id={`${ids}-label`}>
          <strong>Recipes</strong>
          <span className="lt-faint"> · proven formats that fill the Lab</span>
        </span>
        {recipe && (
          <button type="button" className="lt-lab-link lt-label" onClick={onClear}>
            Clear
          </button>
        )}
      </div>
      <div className="lt-lab-recipe-row" role="group" aria-labelledby={`${ids}-label`} ref={row}>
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
            {entry.kind !== kind && <span className="lt-lab-recipe-kind">{KIND_WORD[entry.kind]}</span>}
          </button>
        ))}
      </div>

      {recipe && (
        <form className="lt-lab-recipe-form" onSubmit={submit} aria-label={`${recipe.name} slots`}>
          <p className="lt-lab-recipe-summary">
            <strong>{recipe.name}.</strong> <span className="lt-dim">{recipe.summary}.</span>{' '}
            <span className="lt-faint">
              Best on {recipe.models.map((id) => MODELS_BY_ID.get(id)?.name ?? id).join(', ')}.
            </span>
          </p>
          <div className="lt-lab-recipe-slots">
            {recipe.slots.map((slot) => (
              <div key={slot.key} className="lt-field">
                <label htmlFor={`${ids}-${slot.key}`}>{slot.label}</label>
                <input
                  id={`${ids}-${slot.key}`}
                  className="lt-input lt-lab-input-sm"
                  maxLength={200}
                  placeholder={slot.placeholder}
                  value={values[slot.key] ?? ''}
                  onChange={(event) => onValues({ ...values, [slot.key]: event.target.value })}
                />
              </div>
            ))}
            <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm lt-lab-recipe-go">
              Update the fields
            </button>
          </div>
          <p className="lt-field-hint lt-faint">An empty slot uses its example. Updating replaces the fields below.</p>
        </form>
      )}
    </div>
  );
}
