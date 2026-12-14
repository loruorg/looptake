/**
 * Recipes: proven formats that prefill the Lab. A recipe is Director fields with `{slot}` gaps,
 * the models that do it best (best first), and the Look, moves and settings that suit it.
 * `applyRecipe` in `lib/director.ts` fills the gaps; `test/lib/director.test.ts` checks that every
 * model, look and move named here exists and that the first model can take the job.
 */
import type { ImageFields, VideoFields } from '../lib/director';
import { SHEET_TEMPLATES } from './director';

export interface RecipeSlot {
  /** The name inside the braces: `{product}`. */
  key: string;
  label: string;
  /** An example. It fills the gap when the slot is left empty, so a recipe always runs. */
  placeholder: string;
}

interface RecipeBase {
  id: string;
  name: string;
  /** One line for the picker. */
  summary: string;
  slots: RecipeSlot[];
  /** Catalog ids, best first. The Lab selects them for Compare. */
  models: string[];
  /** Look id from `director.ts`. */
  look?: string;
  /** Camera move ids from `director.ts`. */
  moves?: string[];
  seconds?: number;
  aspectRatio: string;
  /** `''` for each model's own default. Absent: 720p for video and the presenter, 1K for images. */
  resolution?: string;
  /** Sound for a video. Absent: on. */
  audio?: boolean;
  tags: string[];
}

export type Recipe = RecipeBase &
  (
    | { kind: 'video'; fields: Partial<VideoFields> }
    | { kind: 'image'; fields: Partial<ImageFields> }
    /** A talking photo: the script is what the portrait says. */
    | { kind: 'avatar'; fields: { script: string } }
  );

const PRODUCT: RecipeSlot = { key: 'product', label: 'Product', placeholder: 'a matte black insulated bottle' };

function sheet(kind: 'character' | 'set' | 'prop', key: string): string {
  const template = SHEET_TEMPLATES.find((entry) => entry.kind === kind);
  if (!template) throw new Error(`director.ts: no ${kind} sheet template`);
  return template.prompt.replace('{description}', `{${key}}`);
}

export const RECIPES: readonly Recipe[] = [
  {
    id: 'found-footage',
    name: 'Found footage',
    kind: 'video',
    summary: 'Real phone video of something that should not be there',
    slots: [
      { key: 'subject', label: 'What is out of place', placeholder: 'a capybara in a grey business suit' },
      { key: 'place', label: 'Where', placeholder: 'a corporate all-hands meeting' },
    ],
    fields: {
      goal: 'Shaky vertical phone footage of {subject} at {place}. Everyone around acts as if this is normal.',
      set: '{place}, filmed by someone who happened to be there',
      beats: [
        { at: '0-2s', action: '{subject} goes about its business, calm and serious' },
        { at: '2-5s', action: 'a person nearby notices and freezes mid-sentence' },
        { at: '5-8s', action: '{subject} turns and looks straight at the lens' },
      ],
      camera: 'vertical phone video at chest height, the person filming reacts late',
      sfx: 'real room tone, a gasp off camera',
      continuity: '{subject} stays in the centre of the frame',
    },
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1-fast', 'alibaba/wan-3.0'],
    moves: ['handheld-drift', 'crash-zoom', 'focus-hunt'],
    seconds: 8,
    aspectRatio: '9:16',
    tags: ['viral', 'realism'],
  },
  {
    id: 'game-cutscene',
    name: 'Game cutscene',
    kind: 'video',
    summary: 'You as the star of an open-world game cinematic',
    slots: [
      { key: 'hero', label: 'The hero (or attach your character sheet)', placeholder: 'a woman in her 20s with short blue hair and a silver bomber jacket' },
      { key: 'place', label: 'Where', placeholder: 'a rooftop garage above a harbour city at dusk' },
      { key: 'call', label: 'The call', placeholder: 'her crew needs a driver tonight' },
    ],
    fields: {
      goal: 'The opening cutscene of an original action video game, one continuous sequence of four cuts, that introduces {hero} and ends on a hook.',
      cast: [{ role: 'hero', description: '{hero}', voice: 'relaxed, low, a half smile in it' }],
      set: '{place}, the city lights and the sea behind',
      beats: [
        { at: '0-3s', action: 'cut 1: an aerial drone shot sweeps over the city toward the hero' },
        { at: '3-7s', action: 'cut 2: wide shot, the hero tunes an old sports car, music from its radio' },
        { at: '7-11s', action: 'cut 3: medium shot, a phone buzzes on the car roof and the hero answers: {call}' },
        { at: '11-15s', action: 'cut 4: close-up, the hero listens, smirks and says the line to the phone' },
      ],
      camera: 'cinematic game camera: drone sweep, slow dolly, then a close-up at eye level',
      dialogue: 'Hero, into the phone, amused: "Tonight? ... How fast?" A voice on the phone answers: "Faster than last time."',
      sfx: 'wind on the rooftop, a wrench on metal, the phone buzzing',
      music: 'a driving synthwave beat, 100 BPM',
      continuity: 'the hero keeps the same face, hair and clothes in every cut',
    },
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'alibaba/wan-3.0'],
    look: 'game-cinematic',
    seconds: 15,
    aspectRatio: '9:16',
    tags: ['viral', 'story', 'multi-shot', 'dialogue'],
  },
  {
    id: 'movie-trailer',
    name: 'Movie trailer',
    kind: 'video',
    summary: 'Four cuts, a reveal and a title card for any premise',
    slots: [{ key: 'premise', label: 'The premise', placeholder: 'a retired grandma is the city\u2019s last getaway driver' }],
    fields: {
      goal: 'A 15-second movie trailer for a film where {premise}: four cuts that build, then the title.',
      set: 'night city streets, wet asphalt, a garage lit by one bulb',
      beats: [
        { at: '0-3s', action: 'cut 1: a slow push in on the hero in silence, one deep breath' },
        { at: '3-7s', action: 'cut 2: the setup, one image that shows {premise}' },
        { at: '7-11s', action: 'cut 3: the action, fast, a near miss and a spray of sparks' },
        { at: '11-15s', action: 'cut 4: smash to black, a bold title fades in, then a last one-liner' },
      ],
      camera: 'anamorphic, low angles, one fast whip pan into the action',
      dialogue: 'A gravelly trailer narrator: "This summer... nobody saw her coming."',
      sfx: 'a deep trailer boom on each cut, tyres screeching',
      music: 'a rising orchestral trailer score with hits, 90 BPM',
      continuity: 'the hero looks the same in every cut',
    },
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'alibaba/wan-3.0'],
    look: 'blockbuster',
    moves: ['push-in', 'whip-pan'],
    seconds: 15,
    aspectRatio: '9:16',
    tags: ['viral', 'story', 'multi-shot'],
  },
  {
    id: 'nature-doc',
    name: 'Nature documentary',
    kind: 'video',
    summary: 'A hushed narrator observes ordinary people like wildlife',
    slots: [
      { key: 'subject', label: 'Who is observed', placeholder: 'office workers at the coffee machine' },
      { key: 'place', label: 'Their habitat', placeholder: 'an open-plan office on a Monday morning' },
    ],
    fields: {
      goal: 'A wildlife documentary that studies {subject} in {place} with the gravity of a nature film.',
      set: '{place}, filmed from a distance as if from a hide',
      beats: [
        { at: '0-3s', action: 'a long telephoto shot of {subject} going about their routine' },
        { at: '3-6s', action: 'one of them makes a bold move and the others react' },
        { at: '6-8s', action: 'a slow close-up of the winner, triumphant and unaware' },
      ],
      camera: 'long telephoto lens from far away, shallow focus, slow careful pans',
      dialogue: 'A hushed, earnest narrator, never seen: "Here, in the early hours, the dominant male approaches the last croissant."',
      sfx: 'quiet room tone, a distant printer like birdsong',
      music: 'soft documentary strings',
      continuity: 'the narrator is never seen',
    },
    models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast', 'kwaivgi/kling-v3.0-pro'],
    look: 'handheld-doc',
    seconds: 8,
    aspectRatio: '9:16',
    tags: ['viral', 'dialogue', 'comedy'],
  },
  {
    id: 'live-news',
    name: 'Live news report',
    kind: 'video',
    summary: 'A reporter keeps calm while chaos happens behind',
    slots: [{ key: 'chaos', label: 'What happens behind', placeholder: 'a herd of escaped goats takes over the town fountain' }],
    fields: {
      goal: 'A local TV reporter does a live report while {chaos} behind her, and she pretends not to notice.',
      cast: [{ role: 'reporter', description: 'a woman in a navy blazer holding a branded microphone', voice: 'bright, professional, slowly losing it' }],
      set: 'a town square in daylight, a news lower third on screen',
      beats: [
        { at: '0-3s', action: 'the reporter speaks to camera, all calm' },
        { at: '3-6s', action: 'behind her, {chaos}, getting closer' },
        { at: '6-8s', action: 'she glances back, freezes, and keeps smiling' },
      ],
      camera: 'news camera on a tripod at eye level, then a sudden crash zoom on the chaos',
      dialogue: 'Reporter, brightly: "Live from the square, where everything is completely under control."',
      sfx: 'street noise, the chaos getting louder',
      continuity: 'the reporter stays in the left third of the frame',
    },
    models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast', 'kwaivgi/kling-v3.0-pro'],
    moves: ['crash-zoom'],
    seconds: 8,
    aspectRatio: '9:16',
    tags: ['viral', 'dialogue', 'comedy'],
  },
  {
    id: 'confessional',
    name: 'Mockumentary confessional',
    kind: 'video',
    summary: 'A deadpan interview, then a cut that proves the opposite',
    slots: [
      { key: 'subject', label: 'Who talks', placeholder: 'an office manager in a short-sleeved shirt' },
      { key: 'claim', label: 'What they claim', placeholder: 'the new coffee machine changed nothing' },
    ],
    fields: {
      goal: '{subject} insists to camera that {claim}, then a cut shows the opposite.',
      cast: [{ role: 'interviewee', description: '{subject}', voice: 'deadpan, a little too sure' }],
      set: 'a small office meeting room, blinds half closed',
      beats: [
        { at: '0-4s', action: 'a talking-head interview, they look off to one side of the lens and make the claim' },
        { at: '4-7s', action: 'a hard cut to handheld footage that shows the opposite' },
        { at: '7-8s', action: 'back to the interview: they glance straight into the lens, silent' },
      ],
      camera: 'documentary interview framing, then a handheld cutaway with a quick zoom',
      dialogue: 'Interviewee, deadpan: "Honestly? Nothing has changed. Nothing."',
      sfx: 'office hum',
      continuity: 'the interviewee wears the same shirt in both parts',
    },
    models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast', 'kwaivgi/kling-v3.0-pro'],
    look: 'handheld-doc',
    seconds: 8,
    aspectRatio: '9:16',
    tags: ['viral', 'dialogue', 'comedy'],
  },
  {
    id: 'creator-testimonial',
    name: 'Creator testimonial',
    kind: 'video',
    summary: 'A selfie review with a line to camera',
    slots: [PRODUCT, { key: 'subject', label: 'Creator', placeholder: 'a woman in her 20s with curly hair and a grey hoodie' }],
    fields: {
      goal: 'A creator films a selfie review of {product} at home and tells the camera why it stays in their bag.',
      cast: [{ role: 'creator', description: '{subject}', voice: 'casual and warm, a little breathless' }],
      set: 'a bright bathroom with a mirror, plants on the shelf',
      beats: [
        { at: '0-2s', action: 'holds {product} up close to the lens' },
        { at: '2-6s', action: 'talks while turning it in one hand' },
        { at: '6-8s', action: 'laughs and taps it on the lens' },
      ],
      camera: 'front phone camera at arm’s length',
      dialogue: 'Creator, casual: "Okay, two weeks with {product} and I am honestly obsessed."',
      sfx: 'small bathroom echo',
      continuity: '{product} stays in the creator’s right hand',
    },
    models: ['google/veo-3.1-fast', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro'],
    look: 'phone-selfie',
    moves: ['handheld-drift'],
    seconds: 8,
    aspectRatio: '9:16',
    tags: ['ads', 'ugc', 'dialogue'],
  },
  {
    id: 'street-interview',
    name: 'Street interview',
    kind: 'video',
    summary: 'A stranger on the street pulls out your product',
    slots: [PRODUCT, { key: 'place', label: 'Street', placeholder: 'a busy shopping street at lunchtime' }],
    fields: {
      goal: 'An interviewer stops a stranger on {place} and asks what they never leave home without. They pull out {product}.',
      cast: [
        { role: 'interviewer', description: 'holds a small microphone, half out of frame', voice: 'upbeat' },
        { role: 'stranger', description: 'a man in his 30s in a denim jacket', voice: 'relaxed, amused' },
      ],
      set: '{place}, people walking past behind them',
      beats: [
        { at: '0-2s', action: 'the interviewer asks the question' },
        { at: '2-6s', action: 'the stranger pulls out {product} and holds it to the camera' },
        { at: '6-8s', action: 'both laugh' },
      ],
      camera: 'handheld interviewer framing, a slight push in on {product}',
      dialogue: 'A: "What do you never leave home without?" B, grinning: "This. {product}."',
      sfx: 'traffic, footsteps, wind on the microphone',
    },
    models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast', 'kwaivgi/kling-v3.0-pro'],
    look: 'handheld-doc',
    moves: ['push-in'],
    seconds: 8,
    aspectRatio: '9:16',
    tags: ['ads', 'ugc', 'dialogue'],
  },
  {
    id: 'exploded-view',
    name: 'Exploded view',
    kind: 'video',
    summary: 'Your product comes apart in mid-air and snaps back',
    slots: [PRODUCT],
    fields: {
      goal: '{product} floats on a black stage, comes apart into every layer and part, then snaps back together.',
      set: 'a black void with a glossy black floor',
      beats: [
        { at: '0-2s', action: '{product} turns slowly in the light' },
        { at: '2-5s', action: 'it separates into its parts, each one hanging in the air in order' },
        { at: '5-6s', action: 'the parts snap back together with a crisp impact' },
      ],
      camera: 'macro detail on the materials',
      sfx: 'a deep whoosh, then a satisfying click as it closes',
    },
    models: ['black-forest-labs/flux-3-video', 'bytedance/seedance-2.0', 'kwaivgi/kling-v3.0-pro'],
    look: 'studio-editorial',
    moves: ['orbit'],
    seconds: 6,
    aspectRatio: '9:16',
    tags: ['ads', 'product'],
  },
  {
    id: 'luxury-pour',
    name: 'Luxury pour',
    kind: 'video',
    summary: 'A slow wave of liquid curls around the bottle',
    slots: [{ ...PRODUCT, placeholder: 'a faceted glass perfume bottle' }],
    fields: {
      goal: '{product} stands on black marble while a wave of liquid rises and curls around it in ultra slow motion.',
      set: 'black marble, a dark background, gold dust in the air',
      beats: [
        { at: '0-2s', action: 'the liquid rises behind {product}' },
        { at: '2-5s', action: 'it curls around the base and catches the backlight' },
      ],
      camera: 'macro, shallow depth of field',
      sfx: 'a low liquid swell',
    },
    models: ['kwaivgi/kling-v3.0-pro', 'black-forest-labs/flux-3-video', 'bytedance/seedance-2.0'],
    look: 'studio-editorial',
    moves: ['push-in'],
    seconds: 5,
    aspectRatio: '9:16',
    tags: ['ads', 'product'],
  },
  {
    id: 'ice-cold-macro',
    name: 'Ice-cold macro',
    kind: 'video',
    summary: 'The product bursts up through crushed ice',
    slots: [{ ...PRODUCT, placeholder: 'a cold aluminium energy drink can' }],
    fields: {
      goal: '{product} bursts up through a mound of crushed ice, with droplets and ice shards frozen in the air around it.',
      set: 'crushed ice under a dark background',
      beats: [
        { at: '0-2s', action: '{product} breaks through the ice' },
        { at: '2-5s', action: 'ice shards hang in the air as it turns to the light' },
      ],
      camera: 'macro, ultra slow motion',
      continuity: 'condensation beads on every surface of {product}',
    },
    models: ['kwaivgi/kling-v3.0-pro', 'black-forest-labs/flux-3-video', 'runway/gen-4.5'],
    look: 'neon-noir',
    moves: ['push-in'],
    seconds: 5,
    aspectRatio: '9:16',
    audio: false,
    tags: ['ads', 'product'],
  },
  {
    id: 'unboxing',
    name: 'Unboxing demo',
    kind: 'video',
    summary: 'Hands open the box and show the detail that matters',
    slots: [PRODUCT],
    fields: {
      goal: 'Two hands unbox {product} on a wooden desk and show the one detail that sells it.',
      set: 'a wooden desk by a window, a coffee cup at the edge of frame',
      beats: [
        { at: '0-2s', action: 'the hands slide the lid off the box' },
        { at: '2-5s', action: 'they lift {product} out and turn it to the light' },
        { at: '5-8s', action: 'a close look at the best detail' },
      ],
      camera: 'top-down phone video, then a closer angle',
      sfx: 'cardboard sliding, tissue paper rustling',
    },
    models: ['bytedance/seedance-2.0', 'kwaivgi/kling-v3.0-pro', 'alibaba/wan-3.0'],
    look: 'handheld-doc',
    moves: ['focus-hunt'],
    seconds: 8,
    aspectRatio: '9:16',
    tags: ['ads', 'product', 'ugc'],
  },
  {
    id: 'before-after',
    name: 'Before and after',
    kind: 'video',
    summary: 'The same shot, before your product and after it',
    slots: [PRODUCT, { key: 'subject', label: 'Before', placeholder: 'a cluttered kitchen counter' }],
    fields: {
      goal: 'The same shot twice: {subject} before {product}, then after it.',
      beats: [
        { at: '0-3s', action: 'the before: {subject}, shown plain and honest' },
        { at: '3-4s', action: 'a fast whip pan' },
        { at: '4-8s', action: 'the after: the same place with {product}, clean and bright' },
      ],
      camera: 'locked at eye level for both halves',
      sfx: 'a swoosh on the cut',
      continuity: 'the framing, angle and light match before and after',
    },
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'google/veo-3.1-fast'],
    moves: ['whip-pan'],
    seconds: 8,
    aspectRatio: '9:16',
    tags: ['ads', 'product'],
  },
  {
    id: 'talking-presenter',
    name: 'Talking presenter',
    kind: 'avatar',
    summary: 'A portrait that speaks your script',
    slots: [
      PRODUCT,
      { key: 'subject', label: 'Presenter name', placeholder: 'Mara' },
    ],
    fields: {
      script: 'Hi, I’m {subject}. Here is the one thing about {product} I wish I had known sooner.',
    },
    models: ['heygen/avatar-iv'],
    aspectRatio: '9:16',
    tags: ['ads', 'dialogue'],
  },
  {
    id: 'anime-short',
    name: 'Anime short',
    kind: 'video',
    summary: 'A hand-drawn anime moment with a painted sky',
    slots: [
      { key: 'subject', label: 'Hero', placeholder: 'a girl on a red bicycle' },
      { key: 'place', label: 'Where', placeholder: 'a seaside track at sunset' },
    ],
    fields: {
      goal: '{subject} races a bullet train along {place}, hair and scarf whipping in the wind.',
      set: '{place}, towering orange clouds, a glittering sea',
      beats: [
        { at: '0-3s', action: 'speed lines as {subject} pedals harder' },
        { at: '3-6s', action: 'a determined grin as the train windows flash past' },
      ],
      camera: 'tracking alongside, then swinging ahead',
    },
    models: ['minimax/hailuo-3', 'minimax/hailuo-3-max', 'bytedance/seedance-2.0'],
    look: 'anime-cel',
    seconds: 6,
    aspectRatio: '9:16',
    resolution: '',
    tags: ['viral', 'anime'],
  },
  {
    id: 'kinetic-type',
    name: 'Kinetic type',
    kind: 'video',
    summary: 'Bold words animate on screen and land on your name',
    slots: [
      { key: 'subject', label: 'The line', placeholder: 'Cold for 24 hours' },
      { key: 'product', label: 'Name it lands on', placeholder: 'Polar Bottle' },
    ],
    fields: {
      goal: 'Bold kinetic typography spells out "{subject}" word by word, then resolves into the name "{product}".',
      set: 'a flat colour background that shifts with each word',
      beats: [
        { at: '0-4s', action: 'each word slams in, scales and slides out on the beat' },
        { at: '4-6s', action: '"{product}" settles in the centre' },
      ],
      camera: 'flat 2D motion graphics, no camera shake',
      continuity: 'the words are spelled exactly as written',
    },
    models: ['minimax/hailuo-3-max', 'minimax/hailuo-3', 'bytedance/seedance-2.0'],
    seconds: 6,
    aspectRatio: '9:16',
    resolution: '',
    audio: false,
    tags: ['ads', 'motion-graphics', 'text'],
  },
  {
    id: 'security-cam',
    name: 'Security cam surprise',
    kind: 'video',
    summary: 'A fixed camera catches something nobody explains',
    slots: [
      { key: 'subject', label: 'What it catches', placeholder: 'a goose in a tiny vest checking IDs' },
      { key: 'place', label: 'Where', placeholder: 'the back door of a nightclub' },
    ],
    fields: {
      goal: 'A fixed security camera at {place} records {subject}.',
      set: '{place}, empty at first',
      beats: [
        { at: '0-3s', action: 'nothing happens' },
        { at: '3-8s', action: '{subject} walks into frame and gets to work' },
      ],
      camera: 'fixed high corner angle, the camera never moves',
      sfx: 'a low hum, distant traffic',
    },
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std', 'alibaba/wan-3.0'],
    look: 'security-cam',
    seconds: 8,
    aspectRatio: '9:16',
    tags: ['viral', 'realism'],
  },
  {
    id: 'studio-commercial',
    name: 'Studio commercial',
    kind: 'video',
    summary: 'A clean, lit hero shot for a product launch',
    slots: [PRODUCT],
    fields: {
      goal: 'A cinematic hero shot of {product} for its launch.',
      set: 'a seamless studio set with one light falling across the floor',
      beats: [
        { at: '0-4s', action: 'light sweeps across {product}' },
        { at: '4-8s', action: 'the camera settles on the logo side' },
      ],
      camera: 'slow and steady, 50mm',
      music: 'a single low synth note that swells',
    },
    models: ['google/veo-3.1', 'black-forest-labs/flux-3-video', 'bytedance/seedance-2.0'],
    look: 'studio-editorial',
    moves: ['orbit', 'push-in'],
    seconds: 8,
    aspectRatio: '16:9',
    tags: ['ads', 'cinematic', 'product'],
  },
  {
    id: 'magazine-cover',
    name: 'Magazine cover',
    kind: 'image',
    summary: 'An editorial portrait with a masthead',
    slots: [
      { key: 'subject', label: 'Cover star', placeholder: 'a chef in a white jacket with flour on her hands' },
      { key: 'title', label: 'Masthead', placeholder: 'KITCHEN' },
    ],
    fields: {
      shot: '85mm portrait, chest up, eye level, room above the head for the masthead',
      subject: '{subject}, looking straight at the lens',
      place: 'a seamless paper backdrop',
      light: 'a large softbox key and a hard rim light',
      surface: 'crisp fabric texture, real skin, the masthead "{title}" printed across the top in a bold serif',
      mood: 'confident and quiet',
    },
    models: ['openai/gpt-image-2.5-flare', 'google/gemini-3-pro-image', 'qwen/qwen-image-3-pro'],
    look: 'studio-editorial',
    aspectRatio: '3:4',
    tags: ['text', 'realism'],
  },
  {
    id: 'character-sheet',
    name: 'Character sheet',
    kind: 'image',
    summary: 'Front, back and face of one person, for Cast & Sets',
    slots: [
      {
        key: 'subject',
        label: 'Character',
        placeholder: 'Mara, 30s, short bleached hair, oversized green work jacket',
      },
    ],
    fields: { subject: sheet('character', 'subject') },
    models: ['bytedance-seed/seedream-5-0-pro', 'google/gemini-3-pro-image', 'openai/gpt-image-2.5-flare'],
    aspectRatio: '16:9',
    tags: ['consistency'],
  },
  {
    id: 'set-sheet',
    name: 'Set sheet',
    kind: 'image',
    summary: 'An empty location in one wide view, for Cast & Sets',
    slots: [{ key: 'place', label: 'Location', placeholder: 'a 24-hour laundromat at 3am, green tile, one flickering tube' }],
    fields: { subject: sheet('set', 'place') },
    models: ['bytedance-seed/seedream-5-0-pro', 'black-forest-labs/flux.2-pro', 'google/gemini-3-pro-image'],
    aspectRatio: '16:9',
    tags: ['consistency'],
  },
  {
    id: 'prop-sheet',
    name: 'Prop sheet',
    kind: 'image',
    summary: 'A product from the front and from above, for Cast & Sets',
    slots: [{ ...PRODUCT, placeholder: 'a matte black thermos with a cork lid and an orange logo' }],
    fields: { subject: sheet('prop', 'product') },
    models: ['openai/gpt-image-2.5-sunburst', 'google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro'],
    aspectRatio: '16:9',
    tags: ['product', 'consistency'],
  },
];
