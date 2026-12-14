/**
 * Example prompts for the model pages, picked by the model's kind and tags. Each one is written to
 * show what that kind of model is good at.
 */

import type { CatalogModel } from '../lib/catalog';

const VIDEO: Record<string, string> = {
  dialogue:
    'Two friends argue about pineapple on pizza at a late-night counter, handheld phone video, natural dialogue, 8 s',
  realism:
    'Phone video of a golden retriever stealing a croissant from a café table while the owner gasps, handheld, push in',
  cinematic:
    'Wide anamorphic shot of a lighthouse keeper climbing a spiral stair in a storm, lantern light, slow push in',
  anime: 'Anime cel style: a girl races a train along a seaside track at sunset, wind in her hair, orbit',
  'motion-graphics': 'Kinetic type: the word LAUNCH builds from paper strips and folds into a rocket, bold flat colours',
  product: 'Macro product shot: a can of iced coffee turns on wet black stone, condensation beads, slow push in',
  long: 'One 20 s take: walk-back follow of a cook carrying a tray of skewers through a night market',
  stylized: 'Claymation: a tiny chef flips a pancake that lands on the cat, thumbprints visible, on twos',
  budget: 'Security cam: a goose chases a delivery driver across a car park, timestamp burned in, 5 s',
  fast: 'Skate fisheye: a grandpa lands a kickflip and the kids behind him lose it, whip pan',
};
const VIDEO_DEFAULT = [
  'A raccoon in a tiny apron pours latte art in a busy café, phone video, push in, 6 s',
  'An astronaut does the weekly shop in a supermarket and nobody looks twice, peek from behind a shelf',
];

const IMAGE: Record<string, string> = {
  text: 'A hand-painted café sign that reads OPEN LATE in gold leaf on dark green wood, morning light',
  vector: 'Flat vector logo of a fox made from three triangles, two colours, on white',
  design: 'Gig poster for a band called Night Bus, risograph texture, two inks, bold type',
  product: 'A matte orange water bottle on wet slate, soft studio light, sharp logo, top-down',
  realism: 'Candid 35mm flash photo of a grandmother DJing at a warehouse rave, crowd hands in the air',
  consistency: 'Character sheet of a red-haired cyclist: front, back and face close-up on mid-grey',
  edit: 'Change the jacket to yellow and the sky to dusk. Keep the face and the pose.',
  stylized: 'Poster art of a giant cat walking through a neon city at night, bold graphic shapes',
  references: 'The person in reference A, wearing the jacket in reference B, on the street in reference C',
  budget: 'A golden retriever in a yellow raincoat on a bench, a coffee cup in its mouth, golden hour',
};
const IMAGE_DEFAULT = [
  'A ballerina holds a pirouette on top of a moving garbage truck at dawn, 35mm flash',
  'A tiny greenhouse on a city balcony in the rain, warm light inside, wide shot',
];

const OTHER: Record<CatalogModel['kind'], string[]> = {
  video: [],
  image: [],
  edit: [
    'Replace the coffee cup with a glass of orange juice. Keep the motion, the camera and the light.',
    'Restyle the clip as hand-drawn anime cels with a painted sky.',
    'Remove the man in the background. Keep everything else.',
  ],
  avatar: [
    'Hi, I am Mara. Here are three ways to keep your plants alive this winter.',
    'This bottle keeps ice for 24 hours. I tested it in a hot car.',
    'Three things I wish I knew before my first marathon.',
  ],
  upscale: [
    'Upscale the chosen draft two times, precise mode.',
    'Upscale three times, creative mode, keep the grain.',
    'Upscale the product shot and keep the label text sharp.',
  ],
  speech: [
    'This bottle keeps ice for 24 hours. I left it in a hot car all afternoon, and it still rattled.',
    'Welcome back. Today we fix the one mistake that ruins most sourdough: the timing of the fold.',
    'Three things nobody tells you before your first marathon. Number one: the last six miles are a different race.',
  ],
  // The Lab runs no transcription model on its own, so there is nothing to try.
  transcription: [],
  music: [
    'Lo-fi hip hop, warm Rhodes, vinyl crackle, 85 BPM, for a calm product demo',
    'Upbeat indie pop with hand claps and a whistled hook, 120 BPM, for a summer sale ad',
    'Tense cinematic strings that build to a big drum hit at the end, for a reveal',
  ],
};

/** Three prompts for a model: its tags first, then the kind's defaults. None for transcription. */
export function examplePrompts(model: CatalogModel): string[] {
  if (model.kind === 'transcription') return [];
  if (OTHER[model.kind].length) return OTHER[model.kind].slice(0, 3);
  const bank = model.kind === 'image' ? IMAGE : VIDEO;
  const fallback = model.kind === 'image' ? IMAGE_DEFAULT : VIDEO_DEFAULT;
  const picked = [...model.tags.map((tag) => bank[tag]).filter(Boolean), ...fallback];
  return [...new Set(picked)].slice(0, 3);
}
