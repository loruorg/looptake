/**
 * The public pages of the preset libraries: /camera-moves, /effects and /apps, one page per entry
 * and a hub each. Every page reads the preset's own `seo` fields and its preview run; this file
 * only lays them out as `FamilyPage`s, so a preset changes in one place.
 *
 * A preset no model can run is left out: an app whose step needs inputs that no catalog model
 * takes, counting only the models Looptake Cloud serves (`NOT_SERVED` are failing at the provider
 * today). The server makes the same check per instance (`pick` in `crates/agent/src/presets.rs`).
 */
import { APP_GUIDES, type PresetGuide } from './appGuides';
import { APPS } from './apps';
import { CAMERA_MOVES, type CameraMove, type MoveGroup } from './cameraMoves';
import { CATALOG } from './catalog.gen';
import { EFFECTS } from './effects';
import { SHOWCASE, type ShowcaseClip } from './showcase';
import type { FamilyLink, FamilyPage, FamilySection } from './family';
import type { AppCategory, Effect, EffectCategory, PresetApp, PresetInput, PresetStep, PreviewMedia } from './presets';

/** Models the Cloud's provider fails on today. They are not named on the site as ones to use. */
export const NOT_SERVED = /^(kwaivgi\/|alibaba\/wan-2\.)/;

const CATALOG_KINDS: ReadonlySet<string> = new Set(CATALOG.models.map((m) => m.kind));

/** Whether some served catalog model can run `step`. A step with no `needs` runs on its kind. */
function runnable(step: PresetStep): boolean {
  if (!step.needs?.length) return true;
  return CATALOG.models.some(
    (m) =>
      !NOT_SERVED.test(m.id) &&
      (!CATALOG_KINDS.has(step.tool) || m.kind === step.tool) &&
      step.needs?.every((need) => m.inputs.includes(need)),
  );
}

const modelName = (id: string): string | null => {
  if (NOT_SERVED.test(id)) return null;
  return CATALOG.models.find((m) => m.id === id)?.name ?? null;
};

const names = (ids: readonly string[]): string[] => [...new Set(ids.flatMap((id) => modelName(id) ?? []))];

const listOf = (items: readonly string[]): string =>
  items.length < 2 ? items.join('') : `${items.slice(0, -1).join(', ')} and ${items[items.length - 1]}`;

/** The preview run as a showcase clip: the imported run when there is one, else the preset's media. */
function previewClip(id: string, name: string, media?: PreviewMedia): ShowcaseClip | null {
  const run = SHOWCASE.find((clip) => clip.slug === `preset-${id}`);
  if (run) return run;
  if (!media) return null;
  return {
    slug: `preset-${id}`,
    title: name,
    hook: name,
    group: 'presets',
    model: media.model,
    tier: '',
    seconds: 5,
    usd: 0,
    aspect: '16:9',
    video: media.video ?? media.preview,
    preview: media.preview,
    poster: media.poster,
    thumb: media.poster,
    prompt: '',
  };
}

/** Where a button sends a visitor: sign-up, then straight to the preset in the app. */
const startAt = (path: string): string => `/app/sign-up?next=${encodeURIComponent(path)}`;

export type PresetKind = 'camera-move' | 'effect' | 'app';

export interface PresetPage {
  readonly kind: PresetKind;
  readonly id: string;
  readonly name: string;
  readonly summary: string;
  /** The hub section it sits in. */
  readonly group: string;
  readonly href: string;
  readonly clip: ShowcaseClip | null;
  readonly page: FamilyPage;
}

const MOVE_GROUPS: Record<MoveGroup, string> = {
  push: 'Push and pull',
  track: 'Tracking',
  orbit: 'Orbits',
  crane: 'Crane and jib',
  pan: 'Pans and tilts',
  zoom: 'Zooms',
  handheld: 'Handheld',
  aerial: 'Aerial',
  pov: 'Point of view',
  special: 'Special shots',
};

const EFFECT_GROUPS: Record<EffectCategory, string> = {
  vfx: 'VFX',
  transform: 'Transformations',
  style: 'Styles',
  scale: 'Scale',
  footage: 'Footage looks',
  camera: 'Camera',
};

const APP_GROUPS: Record<AppCategory, string> = {
  characters: 'Characters',
  ads: 'Ads',
  photo: 'Photo',
  video: 'Video',
  voice: 'Voice',
  fun: 'Fun',
};

/** The hub order of each family's groups. */
export const GROUP_ORDER = {
  'camera-move': Object.values(MOVE_GROUPS),
  effect: Object.values(EFFECT_GROUPS),
  app: Object.values(APP_GROUPS),
} as const;

/** What to do with an input that has no hint of its own. */
const INPUT_HINTS: Readonly<Record<PresetInput['kind'], string>> = {
  image: 'Upload a picture, or pick one from your library.',
  video: 'Upload a clip, or pick one from your library.',
  audio: 'Upload a recording, or pick one from your library.',
  character: 'Pick one from Cast, or upload a picture.',
  product: 'Pick one from Cast, or upload a picture.',
  location: 'Pick one from Cast, or upload a picture.',
  text: 'Type it in your own words.',
  url: 'Paste the link.',
  choice: 'Pick one.',
};

const inputPoints = (inputs: readonly PresetInput[]) =>
  inputs.map((input) => ({
    title: input.optional ? `${input.label} (optional)` : input.label,
    body: input.hint ?? (input.options ? `One of: ${listOf(input.options.map((o) => o.label))}.` : INPUT_HINTS[input.kind]),
  }));

/** Words that keep their capital inside a heading. */
const PROPER = new Set(['Dutch', 'Renaissance', 'Snorricam']);

/**
 * The heading of a page, from its search title: "AI Headshot Generator from One Selfie: ..." is
 * "AI headshot generator from one selfie". People search for these words, and the preset's own name
 * ("Headshot") is only a label in the app.
 */
function headingOf(searchTitle: string): string {
  const words = searchTitle.split(/:| \| /)[0].split(' ');
  return words
    .map((word, i) => {
      if (PROPER.has(word) || /^[A-Z0-9]{2,}/.test(word)) return word;
      const lower = word.toLowerCase();
      return i === 0 ? lower.charAt(0).toUpperCase() + lower.slice(1) : lower;
    })
    .join(' ');
}

const stepTitle = (step: PresetStep): string => step.tool.charAt(0).toUpperCase() + step.tool.slice(1);

/** Extra depth for the highest-volume pages: what the shot is, where it comes from, how to prompt it. */
const GUIDES: Readonly<Record<string, PresetGuide>> = {
  'dolly-zoom': {
    sections: [
      {
        title: 'Why the dolly zoom works',
        body: [
          'The camera moves away from the subject while the lens zooms in at the same rate, or the other way round. The subject stays the same size, but the space behind it stretches or collapses. The eye reads it as the floor falling away.',
          'Alfred Hitchcock used it for the stairwell in Vertigo (1958), which is why it is also called the vertigo effect. Steven Spielberg used it on the beach in Jaws (1975). It marks the moment a character understands something terrible.',
        ],
        tone: 'ink',
      },
      {
        title: 'How to prompt a dolly zoom',
        body: ['Video models follow plain physical words better than the name of a shot. The Director writes them for you.'],
        points: [
          { title: 'Keep the subject centred', body: 'A face or a figure in the middle of the frame, facing the camera.' },
          { title: 'Give the background depth', body: 'A corridor, a street, a beach or a stairwell. A flat wall shows nothing.' },
          { title: 'One beat, five seconds', body: 'The realisation is the whole shot. Do not add a second action.' },
          { title: 'Start from a still', body: 'Add a photo as the first frame to fix the face and the place.' },
        ],
      },
    ],
    faq: [
      {
        q: 'Who invented the dolly zoom?',
        a: 'Camera operator Irmin Roberts made it for Alfred Hitchcock’s Vertigo (1958). It is also called the Vertigo shot or the Hitchcock zoom.',
      },
    ],
  },
  'bullet-time-effect': {
    sections: [
      {
        title: 'Why bullet time works',
        body: [
          'Time stops at the peak of the action, but the camera keeps moving. The viewer sees one frozen instant from many sides, then time snaps back.',
          'The Matrix (1999) made it famous with a ring of still cameras fired one after another around the actor. A video model now makes the same shot from a prompt or one photo.',
        ],
        tone: 'ink',
      },
      {
        title: 'How to prompt bullet time',
        body: ['Pick one peak moment. The freeze only works when something is in the air.'],
        points: [
          { title: 'A peak, not a process', body: 'A jump at its highest point, a kick at contact, a splash at its widest.' },
          { title: 'Things that can hang', body: 'Water drops, dust, sparks, confetti or glass make the freeze readable.' },
          { title: 'Half a circle', body: 'The camera sweeps about 180 degrees. More than that blurs the move.' },
          { title: 'Five to six seconds', body: 'Time for the build, the freeze, the sweep and the return.' },
        ],
      },
    ],
    faq: [
      {
        q: 'Which film made bullet time famous?',
        a: 'The Matrix (1999). The crew shot it with a ring of still cameras that fired one after another around the actor.',
      },
    ],
  },
};

/** The prompt of the preview run, as a section, when the run has one. */
function runSection(clip: ShowcaseClip | null): FamilySection[] {
  if (!clip?.prompt) return [];
  return [
    {
      title: 'The run behind the clip',
      body: [`One run${clip.tier ? ` at ${clip.tier}` : ''}, ${clip.seconds} seconds. This is the whole prompt.`],
      code: clip.prompt,
    },
  ];
}

/**
 * The next pages, group by group, as one ring over the whole library: each page links to its own kind
 * first, and gets as many links as it gives, also in a group of two.
 */
const RELATED_COUNT = 5;

function related(all: readonly PresetPage[], self: PresetPage, hub: FamilyLink): FamilyLink[] {
  const ring = [...all].sort((a, b) => a.group.localeCompare(b.group));
  const at = ring.findIndex((p) => p.id === self.id);
  const next = Array.from({ length: Math.min(RELATED_COUNT, ring.length - 1) }, (_, i) => ring[(at + i + 1) % ring.length]);
  return [...next.map((p) => ({ href: p.href, title: p.page.title, blurb: p.summary })), hub];
}

function movePage(move: CameraMove): PresetPage {
  const clip = previewClip(move.id, move.name, move.preview);
  const best = names(move.models);
  const guide = GUIDES[move.slug];
  return {
    kind: 'camera-move',
    id: move.id,
    name: move.name,
    summary: move.summary,
    group: MOVE_GROUPS[move.group],
    href: `/camera-moves/${move.slug}`,
    clip,
    page: {
      slug: move.slug,
      title: headingOf(move.seo.title),
      metaTitle: move.seo.title,
      metaDescription: move.seo.description,
      lede: `${move.summary}. Pick it in the Camera row of the Director, and the prompt gets the exact words a video model follows.`,
      hero: clip ? [clip] : [],
      note: clip ? 'The clip is a real run in the Lab. AI-made.' : undefined,
      cta: { href: startAt(`/app/lab?mode=video&move=${move.id}`), label: `Try ${move.name}` },
      secondary: { href: '/camera-moves', label: 'All camera moves' },
      sections: [
        {
          title: 'The words it adds to your prompt',
          body: ['The Director writes this into the Camera part of the prompt. You can stack up to three moves in one shot.'],
          code: move.prompt,
          tone: 'bone',
        },
        ...(guide?.sections ?? []),
        {
          title: 'Where it works best',
          body: [],
          points: [
            ...(best.length ? [{ title: 'Models', body: `${best.length === 1 ? 'One video model' : `${best.length} video models`} in the Lab follow it most often. Run them side by side.` }] : []),
            { title: 'Length', body: `About ${move.seconds} seconds shows the whole move.` },
            { title: 'Family', body: `${MOVE_GROUPS[move.group]}. Mix it with a look and a lens in the Director.` },
          ],
        },
        ...runSection(clip),
      ],
      examples: [],
      howToTitle: `How to make a ${move.name.toLowerCase()} shot`,
      steps: move.seo.steps.map((step) => ({ title: step, body: '' })),
      faq: [...move.seo.faq, ...(guide?.faq ?? [])],
      related: [],
      close: `${move.name}, one click.`,
    },
  };
}

function effectPage(effect: Effect): PresetPage {
  const clip = previewClip(effect.id, effect.name, effect.preview);
  const best = names(effect.step.models ?? []);
  return {
    kind: 'effect',
    id: effect.id,
    name: effect.name,
    summary: effect.summary,
    group: EFFECT_GROUPS[effect.category],
    href: `/effects/${effect.slug}`,
    clip,
    page: {
      slug: effect.slug,
      title: headingOf(effect.seo.title),
      metaTitle: effect.seo.title,
      metaDescription: effect.seo.description,
      lede: `${effect.summary}. One ${effect.inputs[0]?.kind === 'video' ? 'clip' : 'photo'} in, one ${effect.output} out, in one click.`,
      hero: clip ? [clip] : [],
      note: clip ? 'The clip is a real run in the Lab. AI-made.' : undefined,
      cta: { href: startAt(`/app/lab?effect=${effect.id}`), label: `Try ${effect.name}` },
      secondary: { href: '/effects', label: 'All effects' },
      sections: [
        { title: 'What you give it', body: [], points: inputPoints(effect.inputs), tone: 'bone' },
        {
          title: 'The prompt behind it',
          body: [
            `The effect sends this to the model, with your inputs in the slots.${best.length ? ` It runs on ${best.length === 1 ? 'one model' : `${best.length} models`} the Lab picks for it.` : ''}`,
          ],
          code: effect.step.settings.prompt ?? '',
        },
        ...runSection(clip),
      ],
      examples: [],
      howToTitle: `How to use the ${effect.name.toLowerCase()} effect`,
      steps: effect.seo.steps.map((step) => ({ title: step, body: '' })),
      faq: effect.seo.faq,
      related: [],
      close: `${effect.name}, one click.`,
    },
  };
}

function appPage(app: PresetApp): PresetPage {
  const clip = previewClip(app.id, app.name, app.preview);
  return {
    kind: 'app',
    id: app.id,
    name: app.name,
    summary: app.summary,
    group: APP_GROUPS[app.category],
    href: `/apps/${app.slug}`,
    clip,
    page: {
      slug: app.slug,
      title: headingOf(app.seo.title),
      metaTitle: app.seo.title,
      metaDescription: app.seo.description,
      lede: `${app.summary}. ${app.steps.length > 1 ? `The app runs ${app.steps.length} steps as one job, and shows` : 'The app shows'} the credits before it starts.`,
      hero: clip ? [clip] : [],
      note: clip ? 'The clip is a real run in the Lab. AI-made.' : undefined,
      cta: { href: startAt(`/app/apps?id=${app.id}`), label: `Open ${app.name}` },
      secondary: { href: '/apps', label: 'All apps' },
      sections: [
        { title: 'What you give it', body: [], points: inputPoints(app.inputs), tone: 'bone' },
        ...(app.steps.length > 1
          ? [
              {
                title: 'What it runs',
                body: [`Each step takes the last one’s result. The app makes ${app.output === 'image' ? 'an image' : `a ${app.output} file`}.`],
                points: app.steps.map((step, i) => ({ title: stepTitle(step), body: i === 0 ? 'Starts from your inputs.' : 'Takes the step before it.' })),
              },
            ]
          : []),
        ...(APP_GUIDES[app.slug]?.sections ?? []),
        ...runSection(clip),
      ],
      examples: [],
      howToTitle: `How to use ${app.name}`,
      steps: app.seo.steps.map((step) => ({ title: step, body: '' })),
      faq: [...app.seo.faq, ...(APP_GUIDES[app.slug]?.faq ?? [])],
      related: [],
      close: `${app.name}, one click.`,
    },
  };
}

/** Each page with three links to its neighbours in the same hub group, and the hub. */
function withRelated(pages: readonly PresetPage[], hub: FamilyLink): PresetPage[] {
  return pages.map((p) => ({ ...p, page: { ...p.page, related: related(pages, p, hub) } }));
}

export const MOVE_PAGES: readonly PresetPage[] = withRelated(CAMERA_MOVES.map(movePage), {
  href: '/camera-moves',
  title: 'All camera moves',
  blurb: `${CAMERA_MOVES.length} moves, each with the words a model follows.`,
});

export const EFFECT_PAGES: readonly PresetPage[] = withRelated(
  EFFECTS.filter((e) => runnable(e.step)).map(effectPage),
  { href: '/effects', title: 'All effects', blurb: 'One photo or clip in, one result out.' },
);

export const APP_PAGES: readonly PresetPage[] = withRelated(
  APPS.filter((a) => a.steps.every(runnable)).map(appPage),
  { href: '/apps', title: 'All apps', blurb: 'Small pipelines that run as one job.' },
);
