/**
 * The Director's vocabulary: built-in Looks, Twist levels and reference-sheet templates. The Lab
 * renders these into prompt text; the site shows them as examples. Camera moves are in
 * `cameraMoves.ts`; the other camera and light controls in `cinema.ts` and `grades.ts`.
 */

export interface Look {
  id: string;
  name: string;
  /** One line for the picker. */
  summary: string;
  /** Appended to the prompt. Camera, lens, stock, grade and light, in that order. */
  prompt: string;
  /** Three hex colours for the swatch. */
  palette: [string, string, string];
}

export const LOOKS: readonly Look[] = [
  {
    id: 'disposable-flash',
    name: 'Disposable flash',
    summary: 'Party snapshot, hard on-camera flash',
    prompt:
      'Shot on a disposable film camera with direct on-camera flash, slight overexposure on the subject, dark falloff behind, Fujicolor grain, orange date stamp in the corner, candid framing a little off level.',
    palette: ['#f2e6c9', '#d9542b', '#1b1a17'],
  },
  {
    id: 'night-camcorder',
    name: 'Night camcorder',
    summary: '2000s tape, soft and badly compressed',
    prompt:
      'Recorded on a cheap 2000s handheld camcorder at night, 480i softness, interlace and compression blocks, blown highlights, green-tinted shadows, autofocus pumping, timestamp overlay.',
    palette: ['#2b3a2f', '#9bb08a', '#e9f0c8'],
  },
  {
    id: 'phone-selfie',
    name: 'Phone selfie',
    summary: 'Front camera, arm out, real skin',
    prompt:
      'Front-facing phone camera at arm’s length, slight wide-angle distortion, natural window light, visible skin texture and pores, mild HDR, casual framing with the top of the head cropped.',
    palette: ['#f4d9c6', '#c98b6b', '#3c2f2a'],
  },
  {
    id: 'skate-fisheye',
    name: 'Skate fisheye',
    summary: 'Low, close, 12mm curve',
    prompt:
      'Low angle a few centimetres from the ground, 12mm fisheye lens, strong barrel distortion, crooked horizon, 35mm film grain, street light and flash mixed, gritty and close.',
    palette: ['#1d2731', '#e0b13a', '#c7c2b8'],
  },
  {
    id: 'security-cam',
    name: 'Security cam',
    summary: 'High corner angle, nobody meant to see this',
    prompt:
      'Fixed high-corner security camera, wide lens, flat grey-green colour, low frame rate stutter, compression noise, monochrome timestamp and camera label burned in.',
    palette: ['#8a958c', '#4a544d', '#d6dcd2'],
  },
  {
    id: 'handheld-doc',
    name: 'Handheld documentary',
    summary: 'Observational, reacts to the moment',
    prompt:
      'Observational documentary, handheld 35mm on a small cinema camera, natural light only, the operator reacts late to the action, soft focus pulls, muted true-to-life colour.',
    palette: ['#5d6b62', '#c9b79c', '#2a2724'],
  },
  {
    id: 'studio-editorial',
    name: 'Studio editorial',
    summary: 'Magazine light, clean set',
    prompt:
      'High-end studio editorial, 85mm lens at f/4, large softbox key with a hard rim light, seamless paper backdrop, crisp detail, controlled specular highlights, restrained colour grade.',
    palette: ['#efeae4', '#1f1f22', '#b89a7a'],
  },
  {
    id: '35mm-film',
    name: '35mm film',
    summary: 'Portra warmth, real grain',
    prompt:
      'Shot on 35mm Kodak Portra 400, 50mm lens, gentle halation on highlights, fine organic grain, warm skin, slightly lifted blacks, natural vignetting.',
    palette: ['#e8c9a0', '#7a8f7e', '#2f2a26'],
  },
  {
    id: 'golden-hour',
    name: 'Golden hour',
    summary: 'Low sun, long shadows, flare',
    prompt:
      'Golden hour backlight a few degrees above the horizon, warm rim on hair and edges, long soft shadows, lens flare streaks, haze in the air, saturated amber and teal.',
    palette: ['#f6b45c', '#e3743a', '#24465a'],
  },
  {
    id: 'neon-noir',
    name: 'Neon noir',
    summary: 'Wet streets, magenta and cyan',
    prompt:
      'Night city after rain, neon signs in magenta and cyan reflecting on wet asphalt, anamorphic lens with horizontal flares, deep shadows, light haze, high contrast grade.',
    palette: ['#ff2e88', '#19d3f2', '#0b0d1a'],
  },
  {
    id: 'anime-cel',
    name: 'Anime cel',
    summary: 'Hand-drawn cels, painted sky',
    prompt:
      '2D anime with hand-drawn cel shading, clean ink lines, painted background with dramatic clouds, limited animation on twos, bright saturated palette, soft bloom on highlights.',
    palette: ['#7cc4ff', '#ffd36e', '#2c2a4a'],
  },
  {
    id: 'game-cinematic',
    name: 'Game cinematic',
    summary: 'Open-world game cutscene, real-time render',
    prompt:
      'A cinematic cutscene from a modern open-world video game, real-time 3D render in a current game engine, ray-traced reflections and global illumination, slightly stylised characters with detailed skin and fabric, saturated sunset colour, lens flare and light bloom.',
    palette: ['#ff8a3d', '#ff3f81', '#24304f'],
  },
  {
    id: 'blockbuster',
    name: 'Blockbuster trailer',
    summary: 'Anamorphic, teal and orange, epic scale',
    prompt:
      'A big-budget movie trailer shot on large-format digital cinema with anamorphic lenses, 2.39:1 framing feel, oval bokeh and blue horizontal flares, teal shadows and warm orange skin, deep contrast, atmospheric haze and dust in the light.',
    palette: ['#1f6f78', '#f28c38', '#101418'],
  },
  {
    id: 'claymation',
    name: 'Claymation',
    summary: 'Stop-motion clay, thumbprints and all',
    prompt:
      'Stop-motion claymation, plasticine characters with visible thumbprints, miniature handmade set, slight frame-to-frame jitter, soft tabletop lighting, shallow macro depth of field.',
    palette: ['#e7a66b', '#6aa39b', '#3b2d2a'],
  },
];

export interface TwistLevel {
  level: 0 | 1 | 2 | 3;
  label: string;
  summary: string;
  example: string;
}

export const TWIST_LEVELS: readonly TwistLevel[] = [
  { level: 0, label: 'Expected', summary: 'The subject is where it belongs.', example: 'A barista making coffee.' },
  { level: 1, label: 'Out of place', summary: 'The subject is somewhere it should not be.', example: 'A raccoon making coffee.' },
  {
    level: 2,
    label: 'Out of place, with attitude',
    summary: 'Add styling or a gesture that gives it personality.',
    example: 'A raccoon in a tiny apron, unimpressed, sliding the cup across the counter.',
  },
  {
    level: 3,
    label: 'Out of place, with feeling',
    summary: 'Add an emotion the viewer did not expect to feel.',
    example: 'The raccoon’s last shift before the café closes, wiping the counter one more time.',
  },
];

export interface SheetTemplate {
  kind: 'character' | 'set' | 'prop';
  name: string;
  /** `{description}` is replaced with the user's description. */
  prompt: string;
}

export const SHEET_TEMPLATES: readonly SheetTemplate[] = [
  {
    kind: 'character',
    name: 'Character sheet',
    prompt:
      'A character reference sheet: one horizontal image in three equal vertical panels with thin clean gaps. Left: full body from the front. Middle: full body from the back. Right: face close-up. The same person in every panel, same outfit and hair. Neutral mid-grey background, soft even studio light, no text. Character: {description}',
  },
  {
    kind: 'set',
    name: 'Set sheet',
    prompt:
      'An empty location for a film set, wide three-quarter view at eye level, no people, natural light that matches the time of day, every surface readable. Location: {description}',
  },
  {
    kind: 'prop',
    name: 'Prop sheet',
    prompt:
      'A product reference sheet: two views side by side on a neutral mid-grey background. Left: front three-quarter view. Right: top-down view. Both centred, soft even studio light, exact shape, materials and printed text. Product: {description}',
  },
];
