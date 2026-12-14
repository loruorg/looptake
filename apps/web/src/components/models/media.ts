/**
 * What the /models pages show beside a model: its pastel tone (one per kind, from theme.css) and
 * the showcase media made with it, if any.
 */
import { IMAGE_COMPARE, LOOK_FRAMES, SHEETS, SHOWCASE, type ShowcaseClip, type ShowcaseImage } from '../../data/showcase';

/** The tone a kind wears. Kinds the catalog may add later fall back to lavender. */
const KIND_TONES: Record<string, string> = {
  video: 'sky',
  image: 'rose',
  edit: 'peach',
  avatar: 'peach',
  upscale: 'lavender',
  speech: 'mint',
  transcription: 'mint',
  voice: 'mint',
  music: 'butter',
};

export function toneOf(kind: string): string {
  return KIND_TONES[kind] ?? 'lavender';
}

/** The first showcase clip made with a model, a 9:16 clip first. */
export function clipFor(modelId: string): ShowcaseClip | undefined {
  const clips = SHOWCASE.filter((clip) => clip.model === modelId);
  return clips.find((clip) => clip.aspect === '9:16') ?? clips[0];
}

/** The first showcase image made with a model. */
export function imageFor(modelId: string): ShowcaseImage | undefined {
  return [...IMAGE_COMPARE, ...Object.values(LOOK_FRAMES), ...Object.values(SHEETS)].find((image) => image.model === modelId);
}
