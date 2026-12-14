/**
 * What the home page shows, section by section. Every list is real generations from the showcase.
 *
 * A section that new content will fill names its slot: the v3 group from the content manifests
 * (`scripts/import-showcase.mjs`). Clips of that group come first; until enough exist, the older
 * clips listed here fill the rest. Filled from the manifests: `hero`, `mascots`, `production`,
 * `ugc-ads`, `promos`, `images` and `presets` (the camera-move tiles). A slug that is not in the
 * showcase is left out.
 */
import { SHOWCASE, SHEETS, STILLS, clipsOf, slotClips, type ShowcaseClip } from './showcase';
import { MOVE_PAGES, type PresetPage } from './presetPages';

const bySlug = new Map(SHOWCASE.map((clip) => [clip.slug, clip]));

/** Where the main buttons go: sign-up, then the app. */
export const START_HREF = `/app/sign-up?next=${encodeURIComponent('/app')}`;

/**
 * The hero reel: the most intense clips, cut fast. Slot `hero` (wide clips, one stage) once it has
 * four clips; until then, vertical clips as a strip.
 */
/** The strongest first, as the content lead ranked them; the rest of the slot follows. */
const HERO_ORDER = ['hero-flame-dress', 'hero-kraken-lighthouse', 'hero-sprint-chalk', 'hero-falls-dive', 'hero-flambe'];
const HEROES = [...clipsOf(HERO_ORDER), ...SHOWCASE.filter((c) => c.group === 'hero' && !HERO_ORDER.includes(c.slug))];
export const REEL: readonly ShowcaseClip[] =
  HEROES.length >= 4
    ? HEROES
    : clipsOf([
        'rooftop-cutscene',
        'dragon-night-market',
        'grandma-getaway',
        'kaiju-cat',
        'knight-drive-thru',
        'toaster-trailer',
        'bodycam-leopard',
        'grandpa-kickflip',
        'goose-bouncer',
        'grandma-dj',
      ]);

/**
 * The trend strip: Looptake's designs of the community AI-model characters in real places (slot
 * `mascots`), best three first. `director` is the brand clip with Loopy, kept for the brand pages.
 */
const MASCOT_ORDER = ['not-for-sale', 'absolutely-right', 'server-busy'];
export const TREND: readonly ShowcaseClip[] = [
  ...clipsOf(MASCOT_ORDER),
  ...SHOWCASE.filter((c) => c.group === 'mascots' && !MASCOT_ORDER.includes(c.slug) && c.slug !== 'director'),
].slice(0, 8);

/** The character sheet the trend band shows until the mascot clips land. */
export const CHARACTER_SHEET = SHEETS.character;

/** The production in the filmstrip, "Not a diamond": six shots, one cast, one cut. */
export const PRODUCTION = bySlug.get('prod-not-a-diamond');
export const CAST_SHEETS = STILLS.filter((still) => still.group === 'production');

/** Stills from the image models, for the models band. */
export const STILL_ROW = [
  ...STILLS.filter((still) => still.group === 'images' && still.aspect === '9:16'),
  ...STILLS.filter((still) => still.group === 'images' && still.aspect === '1:1'),
].slice(0, 6);

/** Five clips, five video models: only models Looptake Cloud serves today. */
export const MODEL_ROW = clipsOf(['office-safari', 'penguin-reporter', 'penguin-hailuo', 'grandpa-kickflip', 'tiny-firefighters']);

/** The cast section's clip: one hero, the same face in every cut. */
export const CAST_CLIP = bySlug.get('rooftop-cutscene');

/**
 * The presets band: camera moves with their real preview runs (slot `presets`), in the library's
 * order, which puts the trending moves first. Each tile links to the move's page.
 */
export const PRESETS: readonly PresetPage[] = MOVE_PAGES.filter((page) => page.clip).slice(0, 10);

/** Ads and UGC: slots `ugc-ads` and `promos`, then the two older ads that hold up. */
export const ADS = [...slotClips('promos', [], 4), ...slotClips('ugc-ads', ['ugc-serum', 'pug-translator'], 8)].slice(0, 8);

/** The wall near the end: everything strong, in two rows. */
export const WALL: readonly (readonly ShowcaseClip[])[] = [
  clipsOf(['goat-news', 'capybara-spa', 'seagull-interview', 'bigfoot-vlog', 'doorbell-bear', 'trailcam-raccoon', 'toaster-trailer']),
  clipsOf(['cloud-slice', 'dog-chef-cam', 'octopus-chef', 'glass-strawberry', 'astronaut-groceries', 'goose-bouncer', 'dragon-night-market']),
];

/** The clip the owner likes best, kept on the page: "She counted down with her fingers." */
export const COUNTDOWN = bySlug.get('grandma-dj');
