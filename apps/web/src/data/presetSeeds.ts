/**
 * The camera moves, effects and apps as the site's family pages read them (`PresetSeed`): one per
 * preset with a preview clip in the showcase. The clip is the showcase run `preset-<id>`, imported
 * from the content manifest of the `presets` batch; a preset without one has no page yet.
 */
import { APPS } from './apps';
import { CAMERA_MOVES } from './cameraMoves';
import { EFFECTS } from './effects';
import type { PresetSeed } from './family';
import { SHOWCASE } from './showcase';

function seed(kind: PresetSeed['kind'], id: string, slug: string, name: string, summary: string, prompt: string): PresetSeed[] {
  const preview = SHOWCASE.find((clip) => clip.slug === `preset-${id}`);
  return preview ? [{ slug, kind, name, summary, preview, prompt }] : [];
}

export const PRESET_SEEDS: readonly PresetSeed[] = [
  ...CAMERA_MOVES.flatMap((move) => seed('camera-move', move.id, move.slug, move.name, move.summary, move.prompt)),
  ...EFFECTS.flatMap((effect) =>
    seed('effect', effect.id, effect.slug, effect.name, effect.summary, effect.step.settings.prompt ?? ''),
  ),
  ...APPS.flatMap((app) =>
    seed(
      'app',
      app.id,
      app.slug,
      app.name,
      app.summary,
      app.steps.map((step) => step.settings.prompt ?? '').find((text) => text !== '') ?? '',
    ),
  ),
];
