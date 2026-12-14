/**
 * Media made with Looptake, shown on the site. Every entry is a real generation: the model, tier,
 * length and price are what the run reported.
 */

import type { FormatId } from './formats';
import { SHOWCASE_V3, SHOWCASE_V3_IMAGES } from './showcase-v3.gen';

/**
 * `ugc`: a person talks to a phone camera about a fictional product.
 * `studio`: a Studio format rendered by Looptake's own renderer: motion graphics, a voice-over and
 * burned-in captions, sometimes over a clip from another group.
 * `archive`: older clips that posts still embed. The gallery and the wall leave them out.
 */
export type ShowcaseGroup = 'viral' | 'ads' | 'ugc' | 'studio' | 'compare' | 'draft' | 'edit' | 'archive' | ShowcaseV3Group;

/**
 * The groups of the v3 clips, imported from the content manifests (`scripts/import-showcase.mjs`).
 * Each one fills a named slot on the site: see `src/data/home.ts`.
 * `mascots`: Looptake's own designs of the community AI-model characters (fan characters), in
 * real places. `viral`: short clips made to be shared. `production`: one multi-shot production and
 * its cast sheets.
 */
export type ShowcaseV3Group = 'mascots' | 'viral' | 'hero' | 'production' | 'ugc-ads' | 'promos' | 'images' | 'explainers' | 'presets';

export type UgcFormat =
  | 'testimonial'
  | 'unboxing'
  | 'street-interview'
  | 'grwm'
  | 'demo'
  | 'podcast'
  | 'before-after'
  | 'reaction'
  | 'review'
  | 'tutorial';

/** A spoken word and its start and end in seconds, from speech-to-text. */
export interface SpokenWord {
  w: string;
  s: number;
  e: number;
}

interface ClipBase {
  slug: string;
  title: string;
  /** One short line, shown over the clip. */
  hook: string;
  /** Catalog model id. */
  model: string;
  tier: string;
  seconds: number;
  /** What the provider charged for this clip. */
  usd: number;
  aspect: '9:16' | '16:9' | '1:1';
  /** 720p H.264 with sound. */
  video: string;
  /** 360p, silent, for walls and grids. */
  preview: string;
  /** 540p, silent, for the home page's large phones. Only the clips they play have one. */
  medium?: string;
  poster: string;
  /** 360p poster. */
  thumb: string;
  prompt: string;
  /** Camera move ids from `director.ts`. */
  moves?: string[];
  /** Look id from `director.ts`. */
  look?: string;
  /** For an edit: the slug of the clip it was made from. */
  source?: string;
  /** For a clip a Brief plan made: the brief. "Remake this" puts it in the Brief. */
  brief?: string;
  /** Ids of the original characters in the clip. */
  characters?: string[];
  /** The clip has no sound: the site offers no "tap for sound" on it. */
  silent?: boolean;
  /** Rank in its group from the manifest: lower comes first. */
  order?: number;
  /** The slug of the older clip this one takes the place of. */
  replaces?: string;
}

export interface UgcClip extends ClipBase {
  group: 'ugc';
  format: UgcFormat;
  /** Short plain name of the fictional product. */
  product: string;
  /** BCP-47 code of the speech. */
  lang: string;
  /** For live captions. */
  words: SpokenWord[];
}

/**
 * A Studio render. `model` is the voice model, `usd` what the voice and any B-roll footage cost
 * (the render itself costs nothing), `prompt` the voice-over script, and `tier` the render size.
 */
export interface StudioClip extends ClipBase {
  group: 'studio';
  format: FormatId;
}

export type ShowcaseClip = (ClipBase & { group: Exclude<ShowcaseGroup, 'ugc' | 'studio'> }) | UgcClip | StudioClip;

export interface ShowcaseImage {
  model: string;
  /** Up to 1280 px wide. */
  image: string;
  /** 512 px wide. */
  thumb: string;
  usd: number;
}

/** A still from the v3 manifests: one image, its prompt and what it cost. */
export interface ShowcaseStill extends ShowcaseImage {
  slug: string;
  /** The v3 group, or the batch for a still with no group. */
  group: string;
  aspect?: '9:16' | '16:9' | '1:1';
  title: string;
  prompt: string;
}

/** The v3 stills, newest batch first. */
export const STILLS: readonly ShowcaseStill[] = SHOWCASE_V3_IMAGES;

const LEGACY: readonly ShowcaseClip[] = [
  {
    "slug": "glass-skin",
    "title": "Glass skin in 3 steps",
    "hook": "3 steps to glass skin in 2 minutes.",
    "group": "studio",
    "format": "listicle",
    "model": "elevenlabs/eleven-v4",
    "tier": "1080p",
    "seconds": 17.3,
    "usd": 0.0213,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/glass-skin-v2.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/glass-skin-v2-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/glass-skin-v2-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/glass-skin-v2.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/glass-skin-v2-360.jpg",
    "prompt": "Glass skin takes three steps and two minutes. Step one, rinse with lukewarm water, because hot water dries your skin out. Step two, press in two drops of vitamin C serum. Step three, sunscreen goes on last, every morning. Follow for the night routine."
  },
  {
    "slug": "volt-caffeine",
    "title": "120 mg, from green tea",
    "hook": "120 mg of caffeine. No sugar.",
    "group": "studio",
    "format": "statvideo",
    "model": "elevenlabs/eleven-v4",
    "tier": "1080p",
    "seconds": 11.9,
    "usd": 0.6165,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/volt-caffeine-v2.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/volt-caffeine-v2-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/volt-caffeine-v2-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/volt-caffeine-v2.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/volt-caffeine-v2-360.jpg",
    "prompt": "One can of Volt has a hundred and twenty milligrams of caffeine, and all of it comes from green tea. There is no sugar in it, so there is no crash at three p.m. Grab a can at the link in bio."
  },
  {
    "slug": "coldbrew-ranked",
    "title": "Cold brew, ranked",
    "hook": "4 ways to make cold brew, ranked.",
    "group": "studio",
    "format": "ranking",
    "model": "elevenlabs/eleven-v4",
    "tier": "1080p",
    "seconds": 22.3,
    "usd": 0.0269,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/coldbrew-ranked-v2.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/coldbrew-ranked-v2-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/coldbrew-ranked-v2-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/coldbrew-ranked-v2.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/coldbrew-ranked-v2-360.jpg",
    "prompt": "I ranked four ways to make cold brew, by taste. Instant coffee over ice is C tier, because it tastes thin. Cold brew bags are B tier. They are easy, but a little weak. Japanese iced coffee is A tier, and it is ready in four minutes. The winner is a coarse grind, steeped overnight in the fridge. Comment where yours goes."
  },
  {
    "slug": "aero-launch",
    "title": "Aero 2 launch",
    "hook": "Meet the Aero 2. 212 grams.",
    "group": "studio",
    "format": "slideshow",
    "model": "elevenlabs/eleven-v4",
    "tier": "1080p",
    "seconds": 13.4,
    "usd": 1.0375,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/aero-launch-v2.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/aero-launch-v2-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/aero-launch-v2-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/aero-launch-v2.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/aero-launch-v2-360.jpg",
    "prompt": "This is the Aero 2, and it weighs two hundred and twelve grams. The foam gives back more energy on every step. The upper is one knitted piece with no seams. It ships on Friday. Tap the link to get a pair."
  },
  {
    "slug": "pug-courier",
    "title": "Pug courier, cut on the beat",
    "hook": "Four shots. Every cut on the beat.",
    "group": "viral",
    "model": "bytedance/seedance-2.0",
    "tier": "720p",
    "seconds": 15.6,
    "usd": 2.4844,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/pug-courier.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/pug-courier-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/pug-courier-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/pug-courier.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/pug-courier-360.jpg",
    "prompt": "A pug courier’s first day: an upbeat funk track at 118 BPM, four 4-second shots of the same pug, cut on the beat, film look.\n\nThe plan the Brief made: a 30-second funk track on Lyria 3 Clip, four 4-second shots on Seedance 2.0 at 720p without sound, a join cut on the beat over the track, then the Film grade.\n\nShot 1 of 4:\nGoal: A pug courier races across the city on his first day.\nSet: A city at golden hour, warm light between tall buildings.\nBeats:\n- 0-4s: A fawn pug in a red bike helmet and a navy messenger bag rides a kick scooter between yellow taxis, ears flapping.\nLook: Shot on 35mm Kodak Portra 400, 50mm lens, gentle halation on highlights, fine organic grain, warm skin, slightly lifted blacks, natural vignetting.\nCamera: Low tracking shot alongside the scooter at street level.\nContinuity: The same fawn pug in every shot, in a red bike helmet with a navy messenger bag.",
    "look": "35mm-film",
    "brief": "A pug courier’s first day: an upbeat funk track at 118 BPM, four 4-second shots of the same pug, cut on the beat, film look"
  },
  {
    "slug": "grandma-getaway",
    "title": "Last getaway",
    "hook": "\"Nobody saw her coming.\"",
    "group": "viral",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 15,
    "usd": 3.47643,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/grandma-getaway.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/grandma-getaway-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/grandma-getaway-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/grandma-getaway.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/grandma-getaway-360.jpg",
    "prompt": "Goal: A 15-second movie trailer for a film where a retired grandma is the city’s last getaway driver: four cuts that build, then the title.\nSet: Night city streets, wet asphalt, a garage lit by one bulb.\nBeats:\n- 0-3s: Cut 1: a slow push in on the hero in silence, one deep breath.\n- 3-7s: Cut 2: the setup, one image that shows a retired grandma is the city’s last getaway driver.\n- 7-11s: Cut 3: the action, fast, a near miss and a spray of sparks.\n- 11-15s: Cut 4: smash to black, a bold title fades in, then a last one-liner.\nLook: A big-budget movie trailer shot on large-format digital cinema with anamorphic lenses, 2.39:1 framing feel, oval bokeh and blue horizontal flares, teal shadows and warm orange skin, deep contrast, atmospheric haze and dust in the light.\nCamera: Anamorphic, low angles, one fast whip pan into the action. A slow steady push in toward the subject’s face. A fast whip pan toward the unexpected event, with motion blur during the turn.\nSound:\n- Dialogue: A gravelly trailer narrator: \"This summer... nobody saw her coming.\"\n- SFX: A deep trailer boom on each cut, tyres screeching.\n- Music: A rising orchestral trailer score with hits, 90 BPM.\nContinuity: The hero looks the same in every cut.",
    "moves": [
      "push-in",
      "whip-pan"
    ],
    "look": "blockbuster"
  },
  {
    "slug": "rooftop-cutscene",
    "title": "Game cutscene",
    "hook": "\"Faster than last time.\"",
    "group": "viral",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 15,
    "usd": 3.47643,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/rooftop-cutscene.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/rooftop-cutscene-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/rooftop-cutscene-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/rooftop-cutscene.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/rooftop-cutscene-360.jpg",
    "prompt": "Goal: The opening cutscene of an original action video game, one continuous sequence of four cuts, that introduces a woman in her 20s with short blue hair and a silver bomber jacket and ends on a hook.\nCast:\n- A, hero: A woman in her 20s with short blue hair and a silver bomber jacket. Voice: relaxed, low, a half smile in it.\nSet: A rooftop garage above a harbour city at dusk, the city lights and the sea behind.\nBeats:\n- 0-3s: Cut 1: an aerial drone shot sweeps over the city toward the hero.\n- 3-7s: Cut 2: wide shot, the hero tunes an old sports car, music from its radio.\n- 7-11s: Cut 3: medium shot, a phone buzzes on the car roof and the hero answers: her crew needs a driver tonight.\n- 11-15s: Cut 4: close-up, the hero listens, smirks and says the line to the phone.\nLook: A cinematic cutscene from a modern open-world video game, real-time 3D render in a current game engine, ray-traced reflections and global illumination, slightly stylised characters with detailed skin and fabric, saturated sunset colour, lens flare and light bloom.\nCamera: Cinematic game camera: drone sweep, slow dolly, then a close-up at eye level.\nSound:\n- Dialogue: Hero, into the phone, amused: \"Tonight? ... How fast?\" A voice on the phone answers: \"Faster than last time.\"\n- SFX: Wind on the rooftop, a wrench on metal, the phone buzzing.\n- Music: A driving synthwave beat, 100 BPM.\nContinuity: The hero keeps the same face, hair and clothes in every cut.",
    "look": "game-cinematic"
  },
  {
    "slug": "office-safari",
    "title": "Office safari",
    "hook": "The dominant male approaches the last croissant.",
    "group": "viral",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 8,
    "usd": 1.85859,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/office-safari.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/office-safari-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/office-safari-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/office-safari.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/office-safari-360.jpg",
    "prompt": "Goal: A wildlife documentary that studies office workers at the coffee machine in an open-plan office on a Monday morning with the gravity of a nature film.\nSet: An open-plan office on a Monday morning, filmed from a distance as if from a hide.\nBeats:\n- 0-3s: A long telephoto shot of office workers at the coffee machine going about their routine.\n- 3-6s: One of them makes a bold move and the others react.\n- 6-8s: A slow close-up of the winner, triumphant and unaware.\nLook: Observational documentary, handheld 35mm on a small cinema camera, natural light only, the operator reacts late to the action, soft focus pulls, muted true-to-life colour.\nCamera: Long telephoto lens from far away, shallow focus, slow careful pans.\nSound:\n- Dialogue: A hushed, earnest narrator, never seen: \"Here, in the early hours, the dominant male approaches the last croissant.\"\n- SFX: Quiet room tone, a distant printer like birdsong.\n- Music: Soft documentary strings.\nContinuity: The narrator is never seen.",
    "look": "handheld-doc"
  },
  {
    "slug": "goat-news",
    "title": "Live from the square",
    "hook": "\"Everything is completely under control.\"",
    "group": "viral",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 8,
    "usd": 1.85859,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/goat-news.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/goat-news-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/goat-news-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/goat-news.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/goat-news-360.jpg",
    "prompt": "Goal: A local TV reporter does a live report while a herd of escaped goats takes over the town fountain behind her, and she pretends not to notice.\nCast:\n- A, reporter: A woman in a navy blazer holding a branded microphone. Voice: bright, professional, slowly losing it.\nSet: A town square in daylight, a news lower third on screen.\nBeats:\n- 0-3s: The reporter speaks to camera, all calm.\n- 3-6s: Behind her, a herd of escaped goats takes over the town fountain, getting closer.\n- 6-8s: She glances back, freezes, and keeps smiling.\nCamera: News camera on a tripod at eye level, then a sudden crash zoom on the chaos. A sudden fast crash zoom onto the key moment, as if the operator was surprised.\nSound:\n- Dialogue: Reporter, brightly: \"Live from the square, where everything is completely under control.\"\n- SFX: Street noise, the chaos getting louder.\nContinuity: The reporter stays in the left third of the frame.",
    "moves": [
      "crash-zoom"
    ]
  },
  {
    "slug": "cat-grwm",
    "title": "Get ready with me",
    "hook": "\"Today I'm pushing a glass off the counter.\"",
    "group": "viral",
    "model": "google/veo-3.1-fast",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.8,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/cat-grwm.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/cat-grwm-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/cat-grwm-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/cat-grwm.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/cat-grwm-360.jpg",
    "prompt": "Vertical phone vlog propped on a kitchen counter, a ring light reflected in the eyes. From the very first frame a fluffy grey British shorthair cat sits close to the lens and talks straight to the camera, its mouth clearly moving with each word, in a calm, confident voice: 'Hi besties. Today I'm pushing a glass off the counter. Let's go.' The cat walks to a full glass of water at the edge of the counter, keeps eye contact with the camera and slowly pushes it off with one paw. The glass smashes on the floor. The cat stares at the lens, unbothered. Sound: soft vlog music, the glass shattering, a gasp off camera. No on-screen text.",
    "look": "phone-selfie"
  },
  {
    "slug": "bodycam-leopard",
    "title": "Not a kitty",
    "hook": "\"That is not a kitty.\"",
    "group": "viral",
    "model": "google/veo-3.1-fast",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.8,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/bodycam-leopard.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/bodycam-leopard-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/bodycam-leopard.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/bodycam-leopard-360.jpg",
    "prompt": "Firefighter body camera footage, vertical, fisheye, bright daylight, looking up a red ladder into a big oak tree in a suburban front yard. From the very first frame a thick spotted tail hangs down out of the leaves, twitching. The firefighter's gloved hand reaches up and a calm, friendly man's voice says: 'Okay kitty, come here, you're okay.' The glove pushes the branches aside and reveals a full-grown snow leopard lying on the branch, calmly staring into the camera. A pause. The firefighter whispers: 'That is not a kitty.' The leopard yawns wide, showing its teeth. Sound: radio crackle, leaves rustling, a low rumbling purr. No on-screen text.",
    "moves": [
      "handheld-drift"
    ]
  },
  {
    "slug": "trailcam-raccoon",
    "title": "Trail cam heist",
    "hook": "He took the camera to the party.",
    "group": "viral",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/trailcam-raccoon.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/trailcam-raccoon-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/trailcam-raccoon.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/trailcam-raccoon-360.jpg",
    "prompt": "Night-vision trail camera footage strapped to a tree in a forest, black-and-white infrared, grainy, wide lens. From the very first frame a raccoon's face is pressed right up to the lens, eyes glowing white, staring straight in. Its paws grab the camera; the picture jolts, tilts and spins as the camera is yanked off the tree. The footage tumbles and swings as the raccoon carries it through the bushes, then plonks it down on the ground facing a small clearing where five other raccoons sit around an open picnic cooler full of grapes, marshmallows and a whole roast chicken, all turning to stare into the lens at the same time. Sound: leaves crunching, a strap snapping, plastic clattering, excited raccoon chittering. No labels, no packaging, no brand names, no on-screen text, no timestamp.",
    "moves": [
      "handheld-drift"
    ]
  },
  {
    "slug": "dog-chef-cam",
    "title": "Pancake dog",
    "hook": "He heard the keys.",
    "group": "viral",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/dog-chef-cam.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/dog-chef-cam-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/dog-chef-cam.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/dog-chef-cam-360.jpg",
    "prompt": "Indoor home security camera footage from a high corner of a sunny kitchen, wide angle, slightly grainy. From the very first frame a golden retriever stands on its hind legs at the stove in a small apron, flipping a pancake high out of a frying pan with a flick of its paws on the handle; the pancake lands perfectly. Suddenly keys jingle and the front door lock clicks off-screen. The dog instantly drops onto all fours, flops down flat on the kitchen floor and pretends to sleep, one eye open, tail thumping once. Sound: butter sizzling, the pancake flip, keys jingling, the lock turning, a cheerful 'I'm home!' from the hallway. No on-screen text, no timestamp.",
    "look": "security-cam"
  },
  {
    "slug": "seagull-interview",
    "title": "Street interview",
    "hook": "\"Define... stolen.\"",
    "group": "viral",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/seagull-interview.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/seagull-interview-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/seagull-interview.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/seagull-interview-360.jpg",
    "prompt": "Vertical phone video of a street interview on a seaside boardwalk, handheld, sunny. From the very first frame a foam microphone is pushed toward a big seagull standing on the boardwalk railing at eye level. A woman's voice off camera asks: 'Have you ever stolen someone's chips?' The seagull looks into the camera, its beak moving with each word, and says in a raspy, shifty voice: 'Define... stolen.' Then it snatches a chip from the interviewer's paper cone at the edge of the frame and flies off. She shrieks and laughs. Sound: waves, gulls crying, wind on the microphone. Real phone colour. No on-screen text, no captions.",
    "moves": [
      "handheld-drift"
    ]
  },
  {
    "slug": "bigfoot-vlog",
    "title": "Bigfoot vlogs",
    "hook": "\"I'm not blurry. I'm just busy.\"",
    "group": "viral",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/bigfoot-vlog.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/bigfoot-vlog-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/bigfoot-vlog.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/bigfoot-vlog-360.jpg",
    "prompt": "Vertical selfie vlog filmed on a phone held at arm's length in a misty pine forest. From the very first frame Bigfoot, a huge hairy sasquatch, fills the frame close to the lens and talks to the camera in a tired, deep voice, his mouth moving with each word: 'Hey guys. People keep saying my photos are blurry. I'm not blurry. I'm just busy.' A camera flash pops from the bushes behind him. His eyes go wide, he whispers: 'Gotta go.' He turns and runs, the phone shakes wildly and everything smears into motion blur. Sound: birds, twigs snapping, the click of the flash, heavy running footsteps. Real phone look. No on-screen text.",
    "moves": [
      "handheld-drift"
    ],
    "look": "phone-selfie"
  },
  {
    "slug": "doorbell-bear",
    "title": "Special delivery",
    "hook": "He rang the bell and nodded.",
    "group": "viral",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/doorbell-bear.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/doorbell-bear-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/doorbell-bear.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/doorbell-bear-360.jpg",
    "prompt": "Doorbell camera footage at night, vertical, extreme fisheye lens, washed-out low-light colour, a front porch lit by one porch light. From the very first frame a large black bear's wet nose and face fill the lens, sniffing the camera. The bear steps back and we see it holds a cardboard delivery box gently in its mouth. It sets the box down neatly on the doormat, nudges it straight with a paw, then presses the doorbell button with its nose. The doorbell chimes. The bear looks into the camera, gives one slow nod, and lumbers off down the steps into the dark. Sound: heavy snuffling breath right on the microphone, the doorbell chime, crickets, a distant dog barking. No on-screen text, no timestamp, no people.",
    "look": "security-cam"
  },
  {
    "slug": "hydraulic-duck",
    "title": "Press vs. duck",
    "hook": "The press lost.",
    "group": "viral",
    "model": "alibaba/wan-3.0",
    "tier": "720p",
    "seconds": 6,
    "usd": 0.51,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/hydraulic-duck.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/hydraulic-duck-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/hydraulic-duck.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/hydraulic-duck-360.jpg",
    "prompt": "Vertical video in a hydraulic press workshop, steel table, harsh overhead light. From the very first frame a yellow rubber duck sits under a huge steel press plate that is already coming down. The plate presses on the duck with a loud hydraulic whine; the duck squeaks once and does not flatten at all. The steel plate cracks in a star pattern and the press groans and throws sparks, while the duck sits there perfectly unharmed. Sound: hydraulic motor, one loud squeak, metal groaning and cracking, sparks. No text."
  },
  {
    "slug": "glass-strawberry",
    "title": "Glass strawberry",
    "hook": "A galaxy in each half.",
    "group": "viral",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 5,
    "usd": 1.1652,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/glass-strawberry.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/glass-strawberry-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/glass-strawberry.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/glass-strawberry-360.jpg",
    "prompt": "Extreme macro ASMR video, vertical, black studio background, soft top light. From the very first frame a sharp chef's knife presses into a giant strawberry made entirely of clear red glass on a dark slate board. The blade glides through with a crisp crunch and the two glass halves fall apart. Each half is hollow glass, and inside each half a tiny purple galaxy swirls with glowing stars, sparkling stardust spilling out onto the slate. Slow, smooth, satisfying. Sound: crisp glass crunch, a high crystal chime, soft sparkle. No text.",
    "moves": [
      "push-in"
    ],
    "look": "studio-editorial"
  },
  {
    "slug": "toaster-trailer",
    "title": "Breakfast: the movie",
    "hook": "This summer, breakfast gets personal.",
    "group": "viral",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/toaster-trailer.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/toaster-trailer-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/toaster-trailer.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/toaster-trailer-360.jpg",
    "prompt": "Cinematic action movie trailer shot, vertical, a dark kitchen at night, dramatic blue rim light and haze. From the very first frame a chrome toaster sits on the counter in a beam of light while a deep, gravelly trailer voice says: 'This summer... breakfast... gets personal.' The toaster lever slams down by itself, and two slices of toast launch out in extreme slow motion, spinning past exploding jam jars and flying strawberry jam droplets, lit like a blockbuster. A huge booming trailer hit. Sound: the deep trailer voice, booming drums, a slow-motion whoosh, the toaster pop. No on-screen text, no title cards."
  },
  {
    "slug": "capybara-spa",
    "title": "Hot spring interview",
    "hook": "\"I don't check my emails.\"",
    "group": "viral",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/capybara-spa.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/capybara-spa-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/capybara-spa.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/capybara-spa-360.jpg",
    "prompt": "Vertical phone video of a street-style interview at a steaming outdoor hot spring in winter, light snow falling. From the very first frame a black foam microphone is held toward a capybara sitting chest-deep in the hot water with a small yellow yuzu balanced on its head, eyes half closed. A man's voice off camera asks: 'What's your secret to staying so calm?' The capybara slowly turns to the camera, its mouth moving with each word, and says in a slow, sleepy, deep voice: 'I don't check my emails.' It closes its eyes again. The yuzu rolls off its head into the water with a plop. Sound: bubbling water, a soft breeze, the plop. No on-screen text.",
    "moves": [
      "handheld-drift"
    ]
  },
  {
    "slug": "saturn-sand",
    "title": "Slicing Saturn",
    "hook": "Kinetic sand with a golden core.",
    "group": "viral",
    "model": "kwaivgi/kling-v3.0-pro",
    "tier": "720p",
    "seconds": 6,
    "usd": 1.008,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/saturn-sand.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/saturn-sand-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/saturn-sand.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/saturn-sand-360.jpg",
    "prompt": "Satisfying ASMR macro video, vertical, 45 degree angle. From the very first frame a knife cuts into a small planet Saturn made of pastel kinetic sand, with its rings, sitting on a white marble board. The blade slices straight down; one half falls away in soft crumbling layers of lavender, peach, mint and sky blue sand, revealing a glowing golden core. The rings crumble into fine sand. Sound: the soft crunchy hiss of kinetic sand, a gentle thud. Clean studio light, shallow depth of field. No text."
  },
  {
    "slug": "penguin-reporter",
    "title": "Live from the blizzard",
    "hook": "\"Back to you in the stud...\"",
    "group": "viral",
    "model": "google/veo-3.1-fast",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.8,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/penguin-reporter.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/penguin-reporter-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/penguin-reporter.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/penguin-reporter-360.jpg",
    "prompt": "Vertical live TV news field report in a howling Antarctic blizzard. From the very first frame an emperor penguin in a tiny red rain jacket stands close to the camera holding a fluffy news microphone in its flipper and shouts over the wind, its beak moving with every word: 'The winds out here are absolutely brutal. Back to you in the stud...' A huge gust knocks it onto its belly and it slides away across the ice, still holding up the microphone. The camera whips around to follow it shooting off into the snow, getting smaller. Sound: roaring wind, snow pelting the microphone, the penguin's voice, a faint wheee as it slides. Shaky broadcast camera. No on-screen text, no lower third.",
    "moves": [
      "whip-pan"
    ]
  },
  {
    "slug": "cloud-slice",
    "title": "Sliced cloud",
    "hook": "It rains where the knife went.",
    "group": "viral",
    "model": "bytedance/seedance-2.0",
    "tier": "720p",
    "seconds": 6,
    "usd": 0.9135,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/cloud-slice.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/cloud-slice-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/cloud-slice.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/cloud-slice-360.jpg",
    "prompt": "ASMR kitchen video, vertical, bright window light, close-up of a wooden cutting board. From the very first frame a small fluffy white cloud floats just above the board. A knife slowly slices it in half; the halves drift apart, a tiny flash of lightning flickers inside, and a gentle shower of rain falls from the cut onto the board. Sound: a soft whoosh of the blade, light rain pattering on wood, a tiny distant thunder rumble. Calm and satisfying. No text."
  },
  {
    "slug": "tiny-firefighters",
    "title": "Birthday call-out",
    "hook": "One candle would not stay out.",
    "group": "viral",
    "model": "bytedance/seedance-2.0-mini",
    "tier": "720p",
    "seconds": 6,
    "usd": 0.4567,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/tiny-firefighters.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tiny-firefighters-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tiny-firefighters.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tiny-firefighters-360.jpg",
    "prompt": "Miniature tilt-shift macro video, vertical. From the very first frame a tiny toy-sized red fire truck with flashing lights races across a kitchen table toward a big birthday cake with lit candles. Thumb-sized firefighters jump out, unroll a tiny hose and spray water at the candles until they go out, and they cheer. Then one trick candle relights with a spark, and all the tiny firefighters groan and drop their shoulders. Sound: a tiny high-pitched siren, tiny voices shouting, water spray, a tiny groan. Warm party light, shallow focus. No text."
  },
  {
    "slug": "raccoon-barista",
    "title": "Raccoon barista",
    "hook": "The latte art is better than mine.",
    "group": "viral",
    "model": "kwaivgi/kling-v3.0-pro",
    "tier": "720p",
    "seconds": 8,
    "usd": 1.344,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/raccoon-barista.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/raccoon-barista-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/raccoon-barista.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/raccoon-barista-360.jpg",
    "prompt": "Vertical phone video in a busy Brooklyn coffee shop in the morning. Behind the counter a raccoon in a tiny brown apron stands on a stool and pours latte art with both paws, concentrating hard, tongue out. The customer filming laughs quietly. The camera pushes in close as the raccoon finishes a perfect heart and slides the cup across the counter without looking up. Camera: handheld, slight shake, push in. Look: soft window light, steam rising, shallow focus, real phone colour. Sound: espresso machine hiss, cafe chatter, the customer whispering 'no way'.",
    "moves": [
      "handheld-drift",
      "push-in"
    ]
  },
  {
    "slug": "kaiju-cat",
    "title": "Cat traffic in Shinjuku",
    "hook": "The driver did not even look.",
    "group": "viral",
    "model": "minimax/hailuo-3",
    "tier": "2K",
    "seconds": 6,
    "usd": 0.78,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/kaiju-cat.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/kaiju-cat-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/kaiju-cat.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/kaiju-cat-360.jpg",
    "prompt": "Vertical phone footage from the back seat of a taxi at night in Shinjuku, Tokyo. Through the rain-streaked side window, a gigantic orange tabby cat the size of a building lies across the intersection and lazily bats at a bus with one paw. The camera whip-pans from the window to the taxi driver, who just shrugs, then back to the cat yawning. Look: neon signs reflecting on wet streets, window reflections and raindrops, motion blur, phone night mode noise. Sound: rain on the roof, wipers, a deep purr that rattles the windows.",
    "moves": [
      "whip-pan"
    ],
    "look": "neon-noir"
  },
  {
    "slug": "dragon-night-market",
    "title": "Dragon on the grill",
    "hook": "Best skewers in the market.",
    "group": "viral",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 6,
    "usd": 1.3963,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/dragon-night-market.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/dragon-night-market-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/dragon-night-market.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/dragon-night-market-360.jpg",
    "prompt": "Handheld vertical phone video at a crowded Bangkok night market. A small green dragon the size of a house cat perches on the edge of a street-food grill and breathes a short burst of fire onto the skewers while the vendor flips them and nods approvingly. Tourists gasp and lift their phones. Camera: crash zoom onto the flame, then a small pull back. Look: string lights, smoke, oily sparkle on the grill, phone night noise. Sound: sizzling, the whoosh of the flame, crowd cheering, a tuk-tuk horn.",
    "moves": [
      "crash-zoom"
    ]
  },
  {
    "slug": "knight-drive-thru",
    "title": "Knight at the drive-thru",
    "hook": "\"And a bucket of oats for him.\"",
    "group": "viral",
    "model": "google/veo-3.1-fast",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.8,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/knight-drive-thru.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/knight-drive-thru-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/knight-drive-thru.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/knight-drive-thru-360.jpg",
    "prompt": "Vertical phone video filmed through the windshield of the car waiting behind, at a fast-food drive-thru at night. A knight in full medieval plate armour on a white horse is stopped at the speaker box. He lifts his visor and says in a deep, serious voice: 'One large fries. And a bucket of oats for him.' The horse snorts. The person filming whispers 'you have got to be kidding me' and laughs. Camera: handheld behind the dashboard, slight shake, small focus hunt on the armour. Look: orange sodium street light, menu board glow reflecting on the steel, windshield reflections. Sound: idling engine, the crackling speaker voice saying 'pull forward please'.",
    "moves": [
      "handheld-drift",
      "focus-hunt"
    ]
  },
  {
    "slug": "grandpa-kickflip",
    "title": "Grandpa lands it",
    "hook": "The kids lost it.",
    "group": "viral",
    "model": "x-ai/grok-imagine-video-1.5",
    "tier": "720p",
    "seconds": 6,
    "usd": 0.84,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/grandpa-kickflip.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/grandpa-kickflip-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/grandpa-kickflip.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/grandpa-kickflip-360.jpg",
    "prompt": "Vertical phone video at a concrete skatepark on a sunny afternoon. A 78-year-old grandpa in a cardigan, flat cap and orthopaedic shoes rolls toward the camera and lands a clean kickflip. The teenagers sitting on the ledge jump up screaming and grab their heads. He rolls away and gives a small calm wave. Camera: low angle near the ground, 12mm fisheye, whip pan to the screaming teens. Look: hard sun, deep shadows, slight lens flare. Sound: wheels on concrete, the board pop, the teens screaming.",
    "moves": [
      "whip-pan"
    ],
    "look": "skate-fisheye"
  },
  {
    "slug": "grandma-dj",
    "title": "Grandma drops the bass",
    "hook": "She counted down with her fingers.",
    "group": "viral",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 8,
    "usd": 1.8586,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/grandma-dj.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/grandma-dj-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/grandma-dj.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/grandma-dj-360.jpg",
    "prompt": "Shaky vertical phone footage filmed from inside a packed underground warehouse rave at 2am. On a small stage an 82-year-old grandmother in a floral cardigan, pearl necklace and oversized headphones is DJing behind the decks, nodding hard to the beat. She raises one hand, counts down with her fingers and drops the bass. The crowd in front explodes, jumping with hands in the air. Strobes and green lasers cut through haze. Camera: handheld, bobbing with the crowd; someone's arm briefly blocks the lens; a crash zoom onto her face as she smirks. Look: grainy low-light phone sensor noise, blown strobe highlights. Sound: pounding techno, the crowd screaming when the bass drops.",
    "moves": [
      "handheld-drift",
      "frame-block",
      "crash-zoom"
    ]
  },
  {
    "slug": "pug-translator",
    "title": "Translator collar",
    "hook": "\"We need to talk about the cat.\"",
    "group": "ads",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/pug-translator.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/pug-translator-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/pug-translator.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/pug-translator-360.jpg",
    "prompt": "Vertical UGC ad shot on a phone in a cozy living room, natural window light, slight handheld shake. From the very first frame a woman's hand clips a small round speaker collar onto a pug sitting on the couch, and she says off camera: 'Okay, translator collar. Let's see.' The collar beeps. The pug looks straight into the camera and a deep, tired man's voice comes from the collar in sync with its mouth: 'Finally. We need to talk about the cat.' She gasps and bursts out laughing. Sound: the beep, the deep voice, her laugh. No logos, no on-screen text.",
    "moves": [
      "handheld-drift"
    ],
    "look": "phone-selfie"
  },
  {
    "slug": "ugc-serum",
    "title": "Creator testimonial",
    "hook": "A UGC ad, no creator needed.",
    "group": "ads",
    "model": "google/veo-3.1-fast",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.8,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/ugc-serum.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/ugc-serum-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/ugc-serum.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/ugc-serum-360.jpg",
    "prompt": "Vertical selfie video on a front phone camera in a bright bathroom. A woman in her late twenties with natural freckled skin and a messy bun holds a small amber glass serum bottle with a plain white label reading 'GLOW' next to her cheek and says, excited and casual: 'Okay, two weeks with this and my skin has honestly never looked like this. I'm obsessed.' She taps the bottle on the lens and laughs. Look: natural window light, visible skin texture, slight arm shake, authentic creator style. Sound: small bathroom echo.",
    "moves": [
      "handheld-drift"
    ],
    "look": "phone-selfie"
  },
  {
    "slug": "street-interview-bottle",
    "title": "Street interview ad",
    "hook": "The ice really rattles.",
    "group": "ads",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 8,
    "usd": 1.8586,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/street-interview-bottle.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/street-interview-bottle-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/street-interview-bottle.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/street-interview-bottle-360.jpg",
    "prompt": "Vertical street-interview video on a busy city sidewalk in daylight. A young woman holding a handheld microphone asks a guy in a denim jacket: 'What's the one thing in your bag you can't live without?' He grins, pulls out a matte orange insulated water bottle, and says: 'This. Ice stays frozen for a whole day. I'm not joking.' He shakes it so the ice rattles. Camera: handheld interviewer framing, slight push in on the bottle. Look: natural daylight, real skin, city bokeh. Sound: traffic, the ice rattling, both laughing.",
    "moves": [
      "handheld-drift",
      "push-in"
    ]
  },
  {
    "slug": "sneaker-explode",
    "title": "Sneaker teardown",
    "hook": "A launch film in one take.",
    "group": "ads",
    "model": "black-forest-labs/flux-3-video",
    "tier": "720p",
    "seconds": 6,
    "usd": 1.02,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/sneaker-explode.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/sneaker-explode-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/sneaker-explode-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/sneaker-explode.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/sneaker-explode-360.jpg",
    "prompt": "Premium studio product commercial. A white running sneaker floats in a dark studio, then slowly separates into its layers: outsole, foam midsole, mesh upper and laces, suspended in mid-air with tiny gaps, then snaps back together with a crisp impact. Camera: slow orbit around the shoe, macro detail on the mesh. Look: rim lighting, glossy black floor reflection, crisp highlights, cinematic contrast. Sound: deep whoosh, a satisfying click as it snaps together.",
    "moves": [
      "orbit"
    ],
    "look": "studio-editorial"
  },
  {
    "slug": "energy-can-ice",
    "title": "Ice-cold can",
    "hook": "Product macro in slow motion.",
    "group": "ads",
    "model": "runway/gen-4.5",
    "tier": "720p",
    "seconds": 5,
    "usd": 0.6,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/energy-can-ice.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/energy-can-ice-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/energy-can-ice.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/energy-can-ice-360.jpg",
    "silent": true,
    "prompt": "Neon-lit macro product shot: a cold unbranded aluminium energy drink can bursts up through a mound of crushed ice, droplets and ice shards frozen mid-air around it, electric blue and magenta rim light, condensation beading on the metal, ultra slow motion, camera dolly in.",
    "moves": [
      "push-in"
    ],
    "look": "neon-noir"
  },
  {
    "slug": "perfume-splash",
    "title": "Amber pour",
    "hook": "Luxury without the shoot.",
    "group": "ads",
    "model": "kwaivgi/kling-v3.0-pro",
    "tier": "720p",
    "seconds": 5,
    "usd": 0.56,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/perfume-splash.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/perfume-splash-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/perfume-splash.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/perfume-splash-360.jpg",
    "silent": true,
    "prompt": "Luxury perfume commercial: a faceted glass perfume bottle on black marble; a wave of amber liquid rises and curls around it in ultra slow motion, golden backlight shining through the liquid, gold dust particles in the air, a slow push in to the bottle, shallow depth of field, elegant and expensive.",
    "moves": [
      "push-in"
    ],
    "look": "studio-editorial"
  },
  {
    "slug": "serum-selfie",
    "title": "Three weeks in",
    "hook": "\"Okay, three weeks on this serum and my skin has never been this calm.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/serum-selfie.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/serum-selfie-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/serum-selfie-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/serum-selfie.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/serum-selfie-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Front camera selfie in a small bathroom in morning window light. A Black woman in her early 30s with short natural hair, in a grey t-shirt, holds a small amber glass dropper bottle with a plain white label without text up next to her cheek. From the very first frame she is already talking to the camera, smiling: 'Okay, three weeks on this serum and my skin has never been this calm.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "testimonial",
    "product": "vitamin C serum",
    "lang": "en",
    "words": [
      {
        "w": "Okay,",
        "s": 0.48,
        "e": 0.76
      },
      {
        "w": "three",
        "s": 1,
        "e": 1.24
      },
      {
        "w": "weeks",
        "s": 1.36,
        "e": 1.68
      },
      {
        "w": "on",
        "s": 1.88,
        "e": 2.08
      },
      {
        "w": "this",
        "s": 2.14,
        "e": 2.36
      },
      {
        "w": "serum",
        "s": 2.42,
        "e": 2.92
      },
      {
        "w": "and",
        "s": 3.22,
        "e": 3.72
      },
      {
        "w": "my",
        "s": 3.94,
        "e": 4.16
      },
      {
        "w": "skin",
        "s": 4.24,
        "e": 4.62
      },
      {
        "w": "has",
        "s": 4.68,
        "e": 4.92
      },
      {
        "w": "never",
        "s": 5.36,
        "e": 5.98
      },
      {
        "w": "been",
        "s": 6.02,
        "e": 6.32
      },
      {
        "w": "this",
        "s": 6.62,
        "e": 6.88
      },
      {
        "w": "calm",
        "s": 7.04,
        "e": 7.56
      }
    ]
  },
  {
    "slug": "energy-street",
    "title": "Street taste test",
    "hook": "\"Honestly, that's way better than I expected.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/energy-street.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/energy-street-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/energy-street-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/energy-street.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/energy-street-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Street interview on a sunny city sidewalk, handheld phone. From the very first frame a white-haired Black man in his 60s in a tweed flat cap holds a plain matte silver can without any print, a microphone with a small foam cover is held toward him from the left edge of the frame. He takes a sip and answers into the mic, surprised and amused: 'Honestly? That's way better than I expected. No crash either.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "street-interview",
    "product": "energy drink",
    "lang": "en",
    "words": [
      {
        "w": "Honestly,",
        "s": 0.42,
        "e": 0.9
      },
      {
        "w": "that's",
        "s": 3.34,
        "e": 3.58
      },
      {
        "w": "way",
        "s": 3.64,
        "e": 3.82
      },
      {
        "w": "better",
        "s": 3.86,
        "e": 4.08
      },
      {
        "w": "than",
        "s": 4.1,
        "e": 4.24
      },
      {
        "w": "I",
        "s": 4.3,
        "e": 4.34
      },
      {
        "w": "expected.",
        "s": 4.38,
        "e": 4.94
      },
      {
        "w": "No",
        "s": 6.06,
        "e": 6.22
      },
      {
        "w": "crash",
        "s": 6.26,
        "e": 6.64
      },
      {
        "w": "either",
        "s": 6.7,
        "e": 6.94
      }
    ]
  },
  {
    "slug": "language-podcast",
    "title": "Dinner in Italian",
    "hook": "\"I learned enough Italian in a month to order dinner without pointing.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/language-podcast.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/language-podcast-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/language-podcast-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/language-podcast.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/language-podcast-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Clip from a casual two-person podcast filmed on a phone on a small tripod, cozy living room with a bookshelf and a warm lamp, two podcast microphones on boom arms. A woman in her late 20s with braids sits on the left and laughs; a red-haired man in his 30s with glasses sits on the right. From the very first frame the man is already talking to her, grinning: 'I learned enough Italian in a month to order dinner without pointing.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "podcast",
    "product": "language-learning app",
    "lang": "en",
    "words": [
      {
        "w": "I",
        "s": 0.42,
        "e": 0.48
      },
      {
        "w": "learned",
        "s": 0.54,
        "e": 0.76
      },
      {
        "w": "enough",
        "s": 0.8,
        "e": 1.1
      },
      {
        "w": "Italian",
        "s": 1.16,
        "e": 1.74
      },
      {
        "w": "in",
        "s": 1.78,
        "e": 1.86
      },
      {
        "w": "a",
        "s": 1.9,
        "e": 1.94
      },
      {
        "w": "month",
        "s": 2.1,
        "e": 2.48
      },
      {
        "w": "to",
        "s": 3.1,
        "e": 3.24
      },
      {
        "w": "order",
        "s": 3.3,
        "e": 3.54
      },
      {
        "w": "dinner",
        "s": 3.68,
        "e": 4.12
      },
      {
        "w": "without",
        "s": 4.18,
        "e": 4.52
      },
      {
        "w": "pointing.",
        "s": 4.56,
        "e": 5.02
      }
    ]
  },
  {
    "slug": "coffee-kitchen-es",
    "title": "Coffee in ten seconds",
    "hook": "\"Café en diez segundos. Mira.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/coffee-kitchen-es.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/coffee-kitchen-es-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/coffee-kitchen-es-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/coffee-kitchen-es.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/coffee-kitchen-es-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Phone propped on a kitchen counter in warm morning light. A Latina woman in her mid 40s with curly hair in a bun, in a cardigan, stirs a spoonful of dark coffee granules from a small clear glass jar with no label at all into a white enamel mug of hot water. From the very first frame she is already talking to the camera in Spanish with a Mexican accent: '¿Café en diez segundos? Mira. Y sabe increíble.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "demo",
    "product": "instant coffee",
    "lang": "es",
    "words": [
      {
        "w": "Café",
        "s": 0.18,
        "e": 0.7
      },
      {
        "w": "en",
        "s": 0.9,
        "e": 1.02
      },
      {
        "w": "diez",
        "s": 1.1,
        "e": 1.4
      },
      {
        "w": "segundos.",
        "s": 1.46,
        "e": 2.2
      },
      {
        "w": "Mira.",
        "s": 2.72,
        "e": 2.96
      },
      {
        "w": "Y",
        "s": 4.36,
        "e": 4.42
      },
      {
        "w": "sabe",
        "s": 4.62,
        "e": 4.98
      },
      {
        "w": "increíble",
        "s": 5.38,
        "e": 6.86
      }
    ]
  },
  {
    "slug": "sneaker-unboxing",
    "title": "They finally came",
    "hook": "\"They finally came! Look at this sole.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/sneaker-unboxing.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/sneaker-unboxing-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/sneaker-unboxing-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/sneaker-unboxing.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/sneaker-unboxing-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Handheld phone on a bedroom floor, overhead ceiling light. A white man in his early 20s in a beanie and an oversized t-shirt lifts the lid of a plain white shoe box and pulls out one chunky white and sage green running sneaker without any logo, squeezing the sole. From the very first frame he is already talking excitedly to the camera: 'They finally came! Look at this sole, it's so soft.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "unboxing",
    "product": "running sneakers",
    "lang": "en",
    "words": [
      {
        "w": "They",
        "s": 0.22,
        "e": 0.34
      },
      {
        "w": "finally",
        "s": 0.54,
        "e": 1.06
      },
      {
        "w": "came.",
        "s": 1.26,
        "e": 1.88
      },
      {
        "w": "Look",
        "s": 3.82,
        "e": 3.98
      },
      {
        "w": "at",
        "s": 4.04,
        "e": 4.12
      },
      {
        "w": "this",
        "s": 4.2,
        "e": 4.46
      },
      {
        "w": "sole.",
        "s": 4.56,
        "e": 4.98
      },
      {
        "w": "It's",
        "s": 5.04,
        "e": 5.28
      },
      {
        "w": "so",
        "s": 5.38,
        "e": 5.62
      },
      {
        "w": "soft",
        "s": 5.88,
        "e": 6.54
      }
    ]
  },
  {
    "slug": "budget-app-car",
    "title": "Found $200",
    "hook": "\"This app found $200 I was wasting on subscriptions.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/budget-app-car.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/budget-app-car-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/budget-app-car-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/budget-app-car.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/budget-app-car-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Car selfie, phone held at arm's length in the driver's seat of a parked car, daylight through the windshield. A Korean-American woman in her early 30s with a ponytail and a denim jacket holds up her other phone toward the camera, its screen a soft blurry green chart. From the very first frame she is already talking, amazed: 'This app found two hundred dollars I was wasting on subscriptions.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "review",
    "product": "budgeting app",
    "lang": "en",
    "words": [
      {
        "w": "This",
        "s": 0.24,
        "e": 0.5
      },
      {
        "w": "app",
        "s": 0.62,
        "e": 0.86
      },
      {
        "w": "found",
        "s": 1.16,
        "e": 1.64
      },
      {
        "w": "$200",
        "s": 1.92,
        "e": 3.12
      },
      {
        "w": "I",
        "s": 3.9,
        "e": 3.94
      },
      {
        "w": "was",
        "s": 4,
        "e": 4.16
      },
      {
        "w": "wasting",
        "s": 4.24,
        "e": 4.86
      },
      {
        "w": "on",
        "s": 4.94,
        "e": 5.16
      },
      {
        "w": "subscriptions.",
        "s": 5.2,
        "e": 6.06
      }
    ]
  },
  {
    "slug": "candle-cozy",
    "title": "Smells like a bakery",
    "hook": "\"My whole apartment smells like a bakery, and I'm not mad about it.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/candle-cozy.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/candle-cozy-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/candle-cozy-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/candle-cozy.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/candle-cozy-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Front camera selfie on a sofa in a cozy living room in the evening, warm lamp light. A white woman in her 60s with a silver bob and reading glasses on her head holds a lit candle in a plain cream ceramic jar without any label near her face. From the very first frame she is already talking to the camera, warm and amused: 'My whole apartment smells like a bakery, and I'm not mad about it.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "testimonial",
    "product": "scented candle",
    "lang": "en",
    "words": [
      {
        "w": "My",
        "s": 0.28,
        "e": 0.4
      },
      {
        "w": "whole",
        "s": 0.46,
        "e": 0.64
      },
      {
        "w": "apartment",
        "s": 0.7,
        "e": 1.26
      },
      {
        "w": "smells",
        "s": 1.36,
        "e": 1.62
      },
      {
        "w": "like",
        "s": 1.66,
        "e": 1.76
      },
      {
        "w": "a",
        "s": 1.82,
        "e": 1.88
      },
      {
        "w": "bakery,",
        "s": 1.92,
        "e": 2.42
      },
      {
        "w": "and",
        "s": 2.82,
        "e": 3.26
      },
      {
        "w": "I'm",
        "s": 3.36,
        "e": 3.48
      },
      {
        "w": "not",
        "s": 3.54,
        "e": 3.74
      },
      {
        "w": "mad",
        "s": 3.82,
        "e": 4.02
      },
      {
        "w": "about",
        "s": 4.1,
        "e": 4.38
      },
      {
        "w": "it.",
        "s": 4.42,
        "e": 4.58
      }
    ]
  },
  {
    "slug": "cleaning-before-after",
    "title": "One spray",
    "hook": "\"Look at this stovetop. One spray, and it's gone.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/cleaning-before-after.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/cleaning-before-after-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/cleaning-before-after-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/cleaning-before-after.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/cleaning-before-after-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Phone held over a greasy black glass stovetop covered in brown burnt-on stains, home kitchen, ceiling light. Only her hands are in the frame, no face. Her hand sprays a plain white spray bottle without any label onto the grime, then wipes once with a yellow cloth: the wiped stripe is spotless glossy black next to the dirty area, an obvious before and after. From the very first frame a cheerful woman's voice says, close to the phone: 'Look at this stovetop. One spray... and it's gone.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "before-after",
    "product": "cleaning spray",
    "lang": "en",
    "words": [
      {
        "w": "Look",
        "s": 0.1,
        "e": 0.22
      },
      {
        "w": "at",
        "s": 0.26,
        "e": 0.34
      },
      {
        "w": "this",
        "s": 0.38,
        "e": 0.52
      },
      {
        "w": "stovetop.",
        "s": 0.62,
        "e": 1.24
      },
      {
        "w": "One",
        "s": 1.68,
        "e": 1.84
      },
      {
        "w": "spray,",
        "s": 1.98,
        "e": 2.38
      },
      {
        "w": "and",
        "s": 4.9,
        "e": 4.98
      },
      {
        "w": "it's",
        "s": 5.04,
        "e": 5.18
      },
      {
        "w": "gone",
        "s": 5.24,
        "e": 5.52
      }
    ]
  },
  {
    "slug": "hoodie-mirror",
    "title": "The heavy hoodie",
    "hook": "\"This is the heaviest hoodie I own, and it was 40 bucks.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/hoodie-mirror.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/hoodie-mirror-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/hoodie-mirror-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/hoodie-mirror.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/hoodie-mirror-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Phone filmed in a bedroom full-length mirror in daylight. A Filipino person in their early 20s with a buzz cut and small silver earrings wears a thick oversized washed charcoal hoodie without any print, tugging the hood and the sleeve. From the very first frame they are already talking to the mirror, pleased: 'This is the heaviest hoodie I own, and it was forty bucks.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "review",
    "product": "heavyweight hoodie",
    "lang": "en",
    "words": [
      {
        "w": "This",
        "s": 0.12,
        "e": 0.24
      },
      {
        "w": "is",
        "s": 0.3,
        "e": 0.42
      },
      {
        "w": "the",
        "s": 0.48,
        "e": 0.54
      },
      {
        "w": "heaviest",
        "s": 0.68,
        "e": 1.1
      },
      {
        "w": "hoodie",
        "s": 1.2,
        "e": 1.44
      },
      {
        "w": "I",
        "s": 1.64,
        "e": 1.74
      },
      {
        "w": "own,",
        "s": 1.84,
        "e": 2.12
      },
      {
        "w": "and",
        "s": 2.86,
        "e": 3.28
      },
      {
        "w": "it",
        "s": 3.36,
        "e": 3.44
      },
      {
        "w": "was",
        "s": 3.52,
        "e": 3.94
      },
      {
        "w": "40",
        "s": 4.64,
        "e": 4.76
      },
      {
        "w": "bucks.",
        "s": 4.86,
        "e": 5.3
      }
    ]
  },
  {
    "slug": "jewel-reaction",
    "title": "The necklace",
    "hook": "\"Wait. Is this the one I showed you?\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/jewel-reaction.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/jewel-reaction-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/jewel-reaction-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/jewel-reaction.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/jewel-reaction-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Handheld phone filmed by a partner across a kitchen table in evening light. A Middle Eastern woman in her late 20s with long dark hair opens a small plain blue gift box and lifts out a thin gold chain necklace with a tiny round pendant, her hand to her mouth. From the very first frame she is already talking, stunned: 'Wait. Is this the one I showed you? Oh my god.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "reaction",
    "product": "gold necklace",
    "lang": "en",
    "words": [
      {
        "w": "Wait.",
        "s": 0.26,
        "e": 0.66
      },
      {
        "w": "Is",
        "s": 2.4,
        "e": 2.52
      },
      {
        "w": "this",
        "s": 2.6,
        "e": 2.78
      },
      {
        "w": "the",
        "s": 2.84,
        "e": 2.92
      },
      {
        "w": "one",
        "s": 2.98,
        "e": 3.12
      },
      {
        "w": "I",
        "s": 3.22,
        "e": 3.32
      },
      {
        "w": "showed",
        "s": 3.4,
        "e": 3.72
      },
      {
        "w": "you?",
        "s": 3.82,
        "e": 4.12
      },
      {
        "w": "Oh",
        "s": 5.56,
        "e": 5.72
      },
      {
        "w": "my",
        "s": 5.78,
        "e": 5.98
      },
      {
        "w": "God.",
        "s": 6.04,
        "e": 6.66
      }
    ]
  },
  {
    "slug": "hair-grwm-ja",
    "title": "Curls in five minutes",
    "hook": "\"今日はこのヘアアイロンでね、五分で巻いていきますね。\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/hair-grwm-ja.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/hair-grwm-ja-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/hair-grwm-ja-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/hair-grwm-ja.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/hair-grwm-ja-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Get ready with me video, phone propped on a vanity desk in a small bedroom in soft daylight. A Japanese woman in her early 20s with long straight black hair holds a slim plain white curling iron without any logo and wraps a strand of hair around it. From the very first frame she is already talking to the camera in Japanese, friendly and soft: '今日はこのヘアアイロンで、五分で巻いていきます。' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "grwm",
    "product": "curling iron",
    "lang": "ja",
    "words": [
      {
        "w": "今日は",
        "s": 0.06,
        "e": 0.7
      },
      {
        "w": "この",
        "s": 0.7,
        "e": 1.1
      },
      {
        "w": "ヘアアイロンでね、",
        "s": 1.1,
        "e": 3.66
      },
      {
        "w": "五分で",
        "s": 4.24,
        "e": 4.88
      },
      {
        "w": "巻いていきますね。",
        "s": 6.06,
        "e": 7.38
      }
    ]
  },
  {
    "slug": "pet-treats-ptbr",
    "title": "Watch his face",
    "hook": "\"Gente, olha a cara dele quando eu abro esse pacote!\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/pet-treats-ptbr.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/pet-treats-ptbr-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/pet-treats-ptbr-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/pet-treats-ptbr.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/pet-treats-ptbr-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Handheld phone in a sunny living room. A Brazilian woman in her late 30s with wavy brown hair kneels on the floor and holds up a clear glass jar of bone-shaped dog biscuits with no label; a scruffy tan mixed-breed dog sits in front of her, tail wagging, staring at the bag. From the very first frame she is already talking to the camera in Brazilian Portuguese, laughing: 'Gente, olha a cara dele quando eu abro esse pacote!' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "testimonial",
    "product": "dog treats",
    "lang": "pt-BR",
    "words": [
      {
        "w": "Gente,",
        "s": 0.38,
        "e": 1.14
      },
      {
        "w": "olha",
        "s": 1.72,
        "e": 1.92
      },
      {
        "w": "a",
        "s": 1.96,
        "e": 1.98
      },
      {
        "w": "cara",
        "s": 2.1,
        "e": 2.38
      },
      {
        "w": "dele",
        "s": 2.44,
        "e": 2.72
      },
      {
        "w": "quando",
        "s": 2.78,
        "e": 2.94
      },
      {
        "w": "eu",
        "s": 2.98,
        "e": 3.08
      },
      {
        "w": "abro",
        "s": 3.18,
        "e": 3.36
      },
      {
        "w": "esse",
        "s": 3.4,
        "e": 3.58
      },
      {
        "w": "pacote,",
        "s": 3.62,
        "e": 4.06
      },
      {
        "w": "esse",
        "s": 4.08,
        "e": 4.24
      },
      {
        "w": "pacote",
        "s": 4.28,
        "e": 4.98
      }
    ]
  },
  {
    "slug": "headphones-de",
    "title": "Quiet on the train",
    "hook": "\"Ehrlich, die Geräuschunterdrückung ist der Wahnsinn.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/headphones-de.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/headphones-de-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/headphones-de-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/headphones-de.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/headphones-de-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Front camera selfie on a crowded regional train, daylight through the window. A German man in his 50s with a short grey beard and a plain navy wool sweater without any logo wears plain matte black over-ear headphones without any logo, pushes one ear cup and nods. From the very first frame he is already talking to the camera in German, dry and impressed: 'Ehrlich, die Geräuschunterdrückung ist der Wahnsinn. Ich höre gar nichts mehr.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "review",
    "product": "noise-cancelling headphones",
    "lang": "de",
    "words": [
      {
        "w": "Ehrlich,",
        "s": 0.82,
        "e": 1.06
      },
      {
        "w": "die",
        "s": 1.14,
        "e": 1.24
      },
      {
        "w": "Geräuschunterdrückung",
        "s": 1.28,
        "e": 2.32
      },
      {
        "w": "ist",
        "s": 2.38,
        "e": 2.44
      },
      {
        "w": "der",
        "s": 2.5,
        "e": 2.6
      },
      {
        "w": "Wahnsinn.",
        "s": 2.66,
        "e": 3.14
      },
      {
        "w": "Ich",
        "s": 4.5,
        "e": 4.6
      },
      {
        "w": "hör",
        "s": 4.66,
        "e": 4.86
      },
      {
        "w": "gar",
        "s": 4.92,
        "e": 5.04
      },
      {
        "w": "nichts",
        "s": 5.08,
        "e": 5.3
      },
      {
        "w": "mehr.",
        "s": 5.34,
        "e": 5.58
      }
    ]
  },
  {
    "slug": "language-app-selfie",
    "title": "First conversation",
    "hook": "\"Ten minutes a day, and I just had my first full conversation in French.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/language-app-selfie.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/language-app-selfie-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/language-app-selfie-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/language-app-selfie.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/language-app-selfie-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Front camera selfie on a park bench in afternoon light. A young Black man in his early 20s with a short twist-out and a green bomber jacket holds his phone up, earbuds in one ear. From the very first frame he is already talking to the camera, proud and a little shy: 'Ten minutes a day, and I just had my first full conversation in French.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "testimonial",
    "product": "language-learning app",
    "lang": "en",
    "words": [
      {
        "w": "10",
        "s": 0.2,
        "e": 0.44
      },
      {
        "w": "minutes",
        "s": 0.48,
        "e": 0.74
      },
      {
        "w": "a",
        "s": 0.78,
        "e": 0.8
      },
      {
        "w": "day",
        "s": 0.92,
        "e": 1.18
      },
      {
        "w": "and",
        "s": 1.82,
        "e": 2.22
      },
      {
        "w": "I",
        "s": 2.32,
        "e": 2.48
      },
      {
        "w": "just",
        "s": 2.58,
        "e": 2.82
      },
      {
        "w": "had",
        "s": 2.9,
        "e": 3.26
      },
      {
        "w": "my",
        "s": 3.32,
        "e": 3.52
      },
      {
        "w": "first",
        "s": 3.78,
        "e": 4.18
      },
      {
        "w": "full",
        "s": 4.76,
        "e": 5.04
      },
      {
        "w": "conversation",
        "s": 5.22,
        "e": 6.14
      },
      {
        "w": "in",
        "s": 6.6,
        "e": 6.68
      },
      {
        "w": "French",
        "s": 6.82,
        "e": 7.2
      }
    ]
  },
  {
    "slug": "sneaker-street",
    "title": "Comfiest shoes",
    "hook": "\"Honestly, the comfiest shoes I own.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/sneaker-street.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/sneaker-street-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/sneaker-street-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/sneaker-street.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/sneaker-street-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Street interview outside a busy market, handheld phone, overcast daylight. From the very first frame a Vietnamese woman in her 30s in a trench coat stands facing the camera and points down at her plain white running sneakers without any logo, a microphone with a small foam cover is held toward her from the right edge of the frame. She answers into the mic, cheerful: 'Honestly, the comfiest shoes I own. I walk everywhere in them.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "street-interview",
    "product": "running sneakers",
    "lang": "en",
    "words": [
      {
        "w": "Honestly,",
        "s": 0.98,
        "e": 1.46
      },
      {
        "w": "the",
        "s": 1.54,
        "e": 1.68
      },
      {
        "w": "comfiest",
        "s": 1.74,
        "e": 2.3
      },
      {
        "w": "shoes",
        "s": 2.36,
        "e": 2.66
      },
      {
        "w": "I",
        "s": 2.88,
        "e": 2.98
      },
      {
        "w": "own.",
        "s": 3.08,
        "e": 3.4
      },
      {
        "w": "I",
        "s": 4.36,
        "e": 4.46
      },
      {
        "w": "walk",
        "s": 4.7,
        "e": 4.96
      },
      {
        "w": "everywhere",
        "s": 5.32,
        "e": 6
      },
      {
        "w": "in",
        "s": 6.08,
        "e": 6.2
      },
      {
        "w": "them",
        "s": 6.26,
        "e": 6.52
      }
    ]
  },
  {
    "slug": "headphones-unboxing",
    "title": "Desk unboxing",
    "hook": "\"Okay, these feel way more expensive than they were.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/headphones-unboxing.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/headphones-unboxing-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/headphones-unboxing-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/headphones-unboxing.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/headphones-unboxing-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Phone held at a home desk with a monitor in the background, soft daylight. A Black man in his 30s with a short beard and a grey sweater lifts plain matte sand-colored over-ear headphones without any logo out of a plain grey box and turns them in his hands. From the very first frame he is already talking to the camera, impressed: 'Okay, these feel way more expensive than they were.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "unboxing",
    "product": "noise-cancelling headphones",
    "lang": "en",
    "words": [
      {
        "w": "Okay,",
        "s": 0.36,
        "e": 0.62
      },
      {
        "w": "these",
        "s": 0.8,
        "e": 1.12
      },
      {
        "w": "feel",
        "s": 1.28,
        "e": 1.64
      },
      {
        "w": "way",
        "s": 2.18,
        "e": 2.62
      },
      {
        "w": "more",
        "s": 2.68,
        "e": 2.9
      },
      {
        "w": "expensive",
        "s": 2.96,
        "e": 3.7
      },
      {
        "w": "than",
        "s": 4.26,
        "e": 4.42
      },
      {
        "w": "they",
        "s": 4.46,
        "e": 4.6
      },
      {
        "w": "were.",
        "s": 4.66,
        "e": 4.94
      }
    ]
  },
  {
    "slug": "coffee-car",
    "title": "Coffee from home",
    "hook": "\"Gas station coffee is over. I make this at home in one minute.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/coffee-car.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/coffee-car-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/coffee-car-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/coffee-car.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/coffee-car-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Car selfie, phone held at arm's length in the driver's seat of a parked pickup truck, early morning light. A weathered white man in his 60s with a grey mustache and a work jacket raises a plain steel travel mug with steam rising. From the very first frame he is already talking to the camera, gruff and friendly: 'Gas station coffee is over. I make this at home in one minute.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "review",
    "product": "instant coffee",
    "lang": "en",
    "words": [
      {
        "w": "Gas",
        "s": 0.08,
        "e": 0.32
      },
      {
        "w": "station",
        "s": 0.36,
        "e": 0.7
      },
      {
        "w": "coffee",
        "s": 0.82,
        "e": 1.26
      },
      {
        "w": "is",
        "s": 1.46,
        "e": 1.9
      },
      {
        "w": "over.",
        "s": 2.04,
        "e": 2.4
      },
      {
        "w": "I",
        "s": 3.6,
        "e": 3.66
      },
      {
        "w": "make",
        "s": 3.72,
        "e": 3.94
      },
      {
        "w": "this",
        "s": 4,
        "e": 4.16
      },
      {
        "w": "at",
        "s": 4.2,
        "e": 4.3
      },
      {
        "w": "home",
        "s": 4.36,
        "e": 4.66
      },
      {
        "w": "in",
        "s": 4.7,
        "e": 4.96
      },
      {
        "w": "one",
        "s": 5.08,
        "e": 5.2
      },
      {
        "w": "minute",
        "s": 5.3,
        "e": 5.66
      }
    ]
  },
  {
    "slug": "protein-blender",
    "title": "Breakfast in a blender",
    "hook": "\"Banana, oat milk, one scoop. That's breakfast.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/protein-blender.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/protein-blender-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/protein-blender-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/protein-blender.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/protein-blender-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Phone propped on a kitchen counter in bright morning light. A Puerto Rican woman in her early 50s with short grey curls and a striped apron drops a scoop of light brown powder from a clear glass jar with no label into a small blender with banana and milk, then pours a thick shake into a glass. From the very first frame she is already talking to the camera, brisk and cheerful: 'Banana, oat milk, one scoop. That's breakfast, and it's actually good.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "demo",
    "product": "protein shake",
    "lang": "en",
    "words": [
      {
        "w": "Banana,",
        "s": 0.22,
        "e": 0.8
      },
      {
        "w": "oat",
        "s": 1.36,
        "e": 1.56
      },
      {
        "w": "milk,",
        "s": 1.62,
        "e": 1.96
      },
      {
        "w": "one",
        "s": 2.56,
        "e": 2.74
      },
      {
        "w": "scoop.",
        "s": 2.86,
        "e": 3.26
      },
      {
        "w": "That's",
        "s": 3.72,
        "e": 3.96
      },
      {
        "w": "breakfast,",
        "s": 3.98,
        "e": 4.48
      },
      {
        "w": "and",
        "s": 4.6,
        "e": 4.66
      },
      {
        "w": "it's",
        "s": 4.72,
        "e": 4.86
      },
      {
        "w": "actually",
        "s": 4.92,
        "e": 5.2
      },
      {
        "w": "good.",
        "s": 5.34,
        "e": 5.58
      }
    ]
  },
  {
    "slug": "serum-grwm",
    "title": "Two drops",
    "hook": "\"Get ready with me. Step one, two drops of this, and that's it.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/serum-grwm.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/serum-grwm-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/serum-grwm-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/serum-grwm.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/serum-grwm-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Get ready with me video, phone propped on a bathroom sink in bright morning window light. A Mexican-American woman in her late 20s with her hair in a towel turban pats two drops from a small bare amber glass dropper bottle onto her cheeks; the bottle has no label and no sticker at all, just smooth brown glass. From the very first frame she is already talking to the camera, upbeat: 'Get ready with me. Step one, two drops of this, and that's it.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "grwm",
    "product": "vitamin C serum",
    "lang": "en",
    "words": [
      {
        "w": "Get",
        "s": 0.04,
        "e": 0.2
      },
      {
        "w": "ready",
        "s": 0.26,
        "e": 0.5
      },
      {
        "w": "with",
        "s": 0.54,
        "e": 0.72
      },
      {
        "w": "me.",
        "s": 0.78,
        "e": 1.04
      },
      {
        "w": "Step",
        "s": 1.62,
        "e": 1.94
      },
      {
        "w": "one,",
        "s": 2.06,
        "e": 2.34
      },
      {
        "w": "two",
        "s": 3.16,
        "e": 3.3
      },
      {
        "w": "drops",
        "s": 3.4,
        "e": 3.68
      },
      {
        "w": "of",
        "s": 3.74,
        "e": 3.82
      },
      {
        "w": "this,",
        "s": 3.88,
        "e": 4.26
      },
      {
        "w": "and",
        "s": 4.86,
        "e": 5.42
      },
      {
        "w": "that's",
        "s": 6.64,
        "e": 6.9
      },
      {
        "w": "it",
        "s": 6.98,
        "e": 7.3
      }
    ]
  },
  {
    "slug": "headphones-gym-mirror",
    "title": "Leg day",
    "hook": "\"Leg day. Gym is packed, and I can't hear a single thing.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/headphones-gym-mirror.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/headphones-gym-mirror-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/headphones-gym-mirror-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/headphones-gym-mirror.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/headphones-gym-mirror-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Mirror selfie in a busy gym under fluorescent light: we see her reflection in the mirror. An Indian-American woman in her late 20s with a high ponytail, a sports bra and an open grey zip jacket holds her phone in a thick plain matte black case that covers the whole back in front of her chest with one hand; plain matte white over-ear headphones without any logo sit on her ears. She has nothing else in her hands. From the very first frame she is already talking to the mirror, a bit out of breath: 'Leg day, gym is packed, and I can't hear a single thing. Love these.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "review",
    "product": "noise-cancelling headphones",
    "lang": "en",
    "words": [
      {
        "w": "Leg",
        "s": 0.12,
        "e": 0.32
      },
      {
        "w": "day.",
        "s": 0.42,
        "e": 0.7
      },
      {
        "w": "Gym",
        "s": 1.22,
        "e": 1.38
      },
      {
        "w": "is",
        "s": 1.44,
        "e": 1.58
      },
      {
        "w": "packed,",
        "s": 1.68,
        "e": 2.1
      },
      {
        "w": "and",
        "s": 2.72,
        "e": 3
      },
      {
        "w": "I",
        "s": 3.08,
        "e": 3.14
      },
      {
        "w": "can't",
        "s": 3.2,
        "e": 3.42
      },
      {
        "w": "hear",
        "s": 3.46,
        "e": 3.6
      },
      {
        "w": "a",
        "s": 3.66,
        "e": 3.72
      },
      {
        "w": "single",
        "s": 3.78,
        "e": 4.02
      },
      {
        "w": "thing.",
        "s": 4.1,
        "e": 4.36
      },
      {
        "w": "Love",
        "s": 5.9,
        "e": 6.08
      },
      {
        "w": "these",
        "s": 6.14,
        "e": 6.46
      }
    ]
  },
  {
    "slug": "mealkit-dad",
    "title": "One pan dinner",
    "hook": "\"Fifteen minutes, one pan, and the kids actually ate it.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/mealkit-dad.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/mealkit-dad-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/mealkit-dad-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/mealkit-dad.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/mealkit-dad-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Phone held in one hand in a busy family kitchen in evening light. A Nigerian-American father in his early 40s in a plain t-shirt spoons salmon, rice and green beans from one frying pan onto plates, two children's drawings on the fridge behind him. No boxes, bags or printed packaging anywhere. From the very first frame he is already talking to the camera, tired and proud: 'Fifteen minutes, one pan, and the kids actually ate it.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "tutorial",
    "product": "meal kit",
    "lang": "en",
    "words": [
      {
        "w": "15",
        "s": 0.3,
        "e": 0.78
      },
      {
        "w": "minutes",
        "s": 0.84,
        "e": 1.24
      },
      {
        "w": "one",
        "s": 1.98,
        "e": 2.12
      },
      {
        "w": "pan",
        "s": 2.26,
        "e": 2.7
      },
      {
        "w": "and",
        "s": 3.68,
        "e": 3.86
      },
      {
        "w": "the",
        "s": 3.9,
        "e": 4
      },
      {
        "w": "kids",
        "s": 4.08,
        "e": 4.44
      },
      {
        "w": "actually",
        "s": 4.78,
        "e": 5.2
      },
      {
        "w": "ate",
        "s": 5.56,
        "e": 5.72
      },
      {
        "w": "it.",
        "s": 5.78,
        "e": 5.96
      }
    ]
  },
  {
    "slug": "ring-selfie-ko",
    "title": "Three weeks, every day",
    "hook": "\"이 반지, 삼 주째 매일 끼고 있어요.\"",
    "group": "ugc",
    "model": "google/veo-3.1-lite",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/ring-selfie-ko.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/ring-selfie-ko-360.mp4",
    "medium": "https://cdn.looptake.com/media/showcase/ring-selfie-ko-540.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/ring-selfie-ko.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/ring-selfie-ko-360.jpg",
    "prompt": "Real amateur creator video filmed on a smartphone, vertical 9:16, slight natural hand-held shake, natural available light, real skin texture with pores, no beauty filter, ordinary lived-in space, slightly imperfect framing. Looks like an unedited social media post, not an ad, not a studio shoot. Front camera selfie by a sunny cafe window in the afternoon. A Korean man in his mid 20s with a soft middle-part haircut and a cream knit sweater holds his hand up next to his face to show a thick plain polished silver ring on his index finger, turning it in the light. He holds nothing else. From the very first frame he is already talking to the camera in Korean, calm and pleased: '이 반지, 삼 주째 매일 끼고 있어요. 하나도 안 변했어요.' The speech is clear, casual and natural, with real breaths, lips in perfect sync. No music. No on-screen text, no subtitles, no captions, no logos, no brand names anywhere. This is raw camera footage before editing: the frame never shows any text.",
    "format": "testimonial",
    "product": "silver ring",
    "lang": "ko",
    "words": [
      {
        "w": "이",
        "s": 0.1,
        "e": 0.2
      },
      {
        "w": "반지",
        "s": 0.4,
        "e": 0.8
      },
      {
        "w": "삼",
        "s": 1.56,
        "e": 1.6
      },
      {
        "w": "주째",
        "s": 1.7,
        "e": 1.98
      },
      {
        "w": "매일",
        "s": 2.08,
        "e": 2.26
      },
      {
        "w": "끼고",
        "s": 2.36,
        "e": 2.5
      },
      {
        "w": "있어요.",
        "s": 2.64,
        "e": 3.02
      },
      {
        "w": "하나도",
        "s": 5.7,
        "e": 5.96
      },
      {
        "w": "안",
        "s": 6.08,
        "e": 6.14
      },
      {
        "w": "변했어요.",
        "s": 6.26,
        "e": 6.74
      }
    ]
  },
  {
    "slug": "penguin-seedance",
    "title": "Penguin downhill",
    "hook": "Same prompt, four models.",
    "group": "compare",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 5,
    "usd": 1.1652,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/penguin-seedance.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/penguin-seedance-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/penguin-seedance.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/penguin-seedance-360.jpg",
    "prompt": "Vertical follow-cam video from a skateboard rolling just behind an emperor penguin that is skateboarding down a steep San Francisco street at golden hour, flippers out for balance. Cable car tracks, parked cars, pedestrians turning their heads. Camera: low angle, wide lens, bumping over the road seams. Look: low golden sun flaring into the lens, long shadows. Sound: wheels on asphalt, wind, a pedestrian yelling 'is that a penguin?'",
    "moves": [
      "walk-back"
    ],
    "look": "golden-hour"
  },
  {
    "slug": "penguin-kling",
    "title": "Penguin downhill",
    "hook": "Same prompt, four models.",
    "group": "compare",
    "model": "kwaivgi/kling-v3.0-std",
    "tier": "720p",
    "seconds": 5,
    "usd": 0.63,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/penguin-kling.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/penguin-kling-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/penguin-kling.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/penguin-kling-360.jpg",
    "prompt": "Vertical follow-cam video from a skateboard rolling just behind an emperor penguin that is skateboarding down a steep San Francisco street at golden hour, flippers out for balance. Cable car tracks, parked cars, pedestrians turning their heads. Camera: low angle, wide lens, bumping over the road seams. Look: low golden sun flaring into the lens, long shadows. Sound: wheels on asphalt, wind, a pedestrian yelling 'is that a penguin?'",
    "moves": [
      "walk-back"
    ],
    "look": "golden-hour"
  },
  {
    "slug": "penguin-wan",
    "title": "Penguin downhill",
    "hook": "Same prompt, four models.",
    "group": "compare",
    "model": "alibaba/wan-3.0",
    "tier": "720p",
    "seconds": 5,
    "usd": 0.425,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/penguin-wan.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/penguin-wan-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/penguin-wan.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/penguin-wan-360.jpg",
    "prompt": "Vertical follow-cam video from a skateboard rolling just behind an emperor penguin that is skateboarding down a steep San Francisco street at golden hour, flippers out for balance. Cable car tracks, parked cars, pedestrians turning their heads. Camera: low angle, wide lens, bumping over the road seams. Look: low golden sun flaring into the lens, long shadows. Sound: wheels on asphalt, wind, a pedestrian yelling 'is that a penguin?'",
    "moves": [
      "walk-back"
    ],
    "look": "golden-hour"
  },
  {
    "slug": "penguin-hailuo",
    "title": "Penguin downhill",
    "hook": "Same prompt, four models.",
    "group": "compare",
    "model": "minimax/hailuo-3-max",
    "tier": "768p",
    "seconds": 5,
    "usd": 0.4,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/penguin-hailuo.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/penguin-hailuo-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/penguin-hailuo.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/penguin-hailuo-360.jpg",
    "prompt": "Vertical follow-cam video from a skateboard rolling just behind an emperor penguin that is skateboarding down a steep San Francisco street at golden hour, flippers out for balance. Cable car tracks, parked cars, pedestrians turning their heads. Camera: low angle, wide lens, bumping over the road seams. Look: low golden sun flaring into the lens, long shadows. Sound: wheels on asphalt, wind, a pedestrian yelling 'is that a penguin?'",
    "moves": [
      "walk-back"
    ],
    "look": "golden-hour"
  },
  {
    "slug": "bulldog-draft",
    "title": "Surf bulldog: draft",
    "hook": "Draft at 480p.",
    "group": "draft",
    "model": "bytedance/seedance-2.5",
    "tier": "480p",
    "seconds": 6,
    "usd": 0.6493,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/bulldog-draft.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/bulldog-draft-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/bulldog-draft.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/bulldog-draft-360.jpg",
    "prompt": "Vertical phone video at a beach break on a bright morning. An English bulldog in a small life vest rides a longboard on a waist-high wave, leaning into a turn while spray flies, then wipes out into the foam and pops up looking proud. The person filming on the beach shouts 'he did it!'. Camera: zoomed handheld from the shore, slight shake, a focus hunt as the dog surfaces. Look: harsh morning sun, sparkling water. Sound: waves, wind on the mic, cheering.",
    "moves": [
      "handheld-drift",
      "focus-hunt"
    ]
  },
  {
    "slug": "bulldog-final",
    "title": "Surf bulldog: finish",
    "hook": "Finished at 720p, same seed.",
    "group": "draft",
    "model": "bytedance/seedance-2.5",
    "tier": "720p",
    "seconds": 6,
    "usd": 1.3963,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/bulldog-final.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/bulldog-final-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/bulldog-final.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/bulldog-final-360.jpg",
    "prompt": "Vertical phone video at a beach break on a bright morning. An English bulldog in a small life vest rides a longboard on a waist-high wave, leaning into a turn while spray flies, then wipes out into the foam and pops up looking proud. The person filming on the beach shouts 'he did it!'. Camera: zoomed handheld from the shore, slight shake, a focus hunt as the dog surfaces. Look: harsh morning sun, sparkling water. Sound: waves, wind on the mic, cheering.",
    "moves": [
      "handheld-drift",
      "focus-hunt"
    ]
  },
  {
    "slug": "edit-raccoon-to-panda",
    "title": "Swap the raccoon",
    "hook": "Same pour, same camera, new barista.",
    "group": "edit",
    "model": "black-forest-labs/flux-video-edit",
    "tier": "source",
    "seconds": 8,
    "usd": 0.24,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/edit-raccoon-to-panda.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/edit-raccoon-to-panda-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/edit-raccoon-to-panda.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/edit-raccoon-to-panda-360.jpg",
    "prompt": "Replace the raccoon with a red panda wearing the same tiny brown apron, doing the same pour with its paws. Keep everything else identical: the cafe, the cup, the camera move and the light.",
    "source": "raccoon-barista"
  },
  {
    "slug": "lipsync-photo",
    "title": "Photo plus a voice track",
    "hook": "One still and an mp3. The lips follow every word.",
    "group": "edit",
    "model": "heygen/avatar-iv",
    "tier": "720p",
    "seconds": 6,
    "usd": 0.373,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/lipsync-photo.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/lipsync-photo-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/lipsync-photo.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/lipsync-photo-360.jpg",
    "prompt": "A frame from the creator testimonial clip plus a voice line made with Kokoro: \"Okay, two weeks with this and my skin has honestly never looked better. I'm obsessed.\"",
    "source": "ugc-serum"
  },
  {
    "slug": "capybara-ceo",
    "title": "Capybara closes Q3",
    "hook": "Record quarter. Still chewing.",
    "group": "archive",
    "model": "alibaba/wan-3.0",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.68,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/capybara-ceo.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/capybara-ceo-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/capybara-ceo.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/capybara-ceo-360.jpg",
    "prompt": "Documentary-style handheld vertical video inside a glass-walled corporate boardroom. A capybara in a tiny navy suit and tie sits calmly at the head of a long table in front of a big screen showing a steep rising chart labelled Q3. Six executives in suits applaud slowly and seriously. The camera, held by an employee in the doorway, whip-pans from the clapping executives to the capybara, which keeps chewing a leaf. Look: cold office fluorescent light mixed with daylight, muted corporate colours, autofocus hunting briefly. Sound: slow applause, a cough, the hum of the air conditioning.",
    "moves": [
      "whip-pan",
      "focus-hunt"
    ],
    "look": "handheld-doc"
  },
  {
    "slug": "astronaut-groceries",
    "title": "Aisle 7, cereal",
    "hook": "Nobody looked twice.",
    "group": "archive",
    "model": "bytedance/seedance-2.0",
    "tier": "720p",
    "seconds": 6,
    "usd": 0.9135,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/astronaut-groceries.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/astronaut-groceries-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/astronaut-groceries.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/astronaut-groceries-360.jpg",
    "prompt": "Vertical phone video in a fluorescent-lit suburban supermarket. An astronaut in a full white spacesuit with a gold visor pushes a squeaky shopping cart down the cereal aisle and carefully reads the back of a cereal box. An elderly woman walks past without looking. The camera peeks around the end of the aisle, half hidden behind a shelf, as if no one should see this. Look: flat greenish fluorescent light, glossy floor reflections, slight phone compression. Sound: squeaky cart wheel, store music, the heavy breathing of the suit.",
    "moves": [
      "peek"
    ]
  },
  {
    "slug": "horse-elevator",
    "title": "Going up",
    "hook": "He turned around slowly.",
    "group": "archive",
    "model": "kwaivgi/kling-v3.0-std",
    "tier": "720p",
    "seconds": 6,
    "usd": 0.756,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/horse-elevator.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/horse-elevator-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/horse-elevator.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/horse-elevator-360.jpg",
    "prompt": "Vertical phone video at an office building lobby in the morning. The elevator doors open and a large brown horse stands calmly inside among businesspeople holding coffee cups, everyone looking straight ahead. The person filming hesitates, then steps in; the horse slowly turns its head toward the lens and blinks. Camera: handheld, the exposure overshoots and settles as the bright elevator opens. Look: warm overhead elevator light, mirrored walls, real skin and fabric. Sound: elevator ding, a horse exhale, someone clearing their throat.",
    "moves": [
      "exposure-shift",
      "handheld-drift"
    ]
  },
  {
    "slug": "octopus-chef",
    "title": "Eight-armed head chef",
    "hook": "\"Yes, chef!\"",
    "group": "archive",
    "model": "black-forest-labs/flux-3-video",
    "tier": "720p",
    "seconds": 6,
    "usd": 1.02,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/octopus-chef.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/octopus-chef-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/octopus-chef.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/octopus-chef-360.jpg",
    "prompt": "Vertical documentary footage in a busy restaurant kitchen during the dinner rush. A giant red octopus in a white chef's hat works the line, each arm doing a different job: flipping a pan, plating a dish, ringing the service bell, grabbing a ticket. The cooks around it shout 'yes chef'. Camera: the operator walks backwards in front of it with uneven steps. Look: flames from the stove, stainless steel reflections, steam, warm tungsten light. Sound: sizzling pans, the bell, shouting.",
    "moves": [
      "walk-back"
    ]
  },
  {
    "slug": "goose-bouncer",
    "title": "Door policy",
    "hook": "\"You heard him.\"",
    "group": "archive",
    "model": "google/veo-3.1-fast",
    "tier": "720p",
    "seconds": 8,
    "usd": 0.8,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/goose-bouncer.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/goose-bouncer-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/goose-bouncer.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/goose-bouncer-360.jpg",
    "prompt": "Vertical phone video at night outside a nightclub with a long queue. A large Canada goose wearing a tiny yellow security vest stands at the velvet rope next to a huge bouncer. A guy in a shiny shirt tries to cut the line; the goose spreads its wings and honks at him, and he backs away with his hands up. The bouncer says flatly: 'You heard him.' People in the queue burst out laughing. Camera: handheld from the queue, someone briefly passes in front of the lens. Look: pink and blue neon, wet pavement, phone night noise. Sound: muffled bass from inside, the goose honk, laughter.",
    "moves": [
      "handheld-drift",
      "frame-block"
    ]
  },
  {
    "slug": "anime-train-race",
    "title": "Race the train",
    "hook": "Anime from one prompt.",
    "group": "archive",
    "model": "minimax/hailuo-3-max",
    "tier": "768p",
    "seconds": 6,
    "usd": 0.48,
    "aspect": "9:16",
    "video": "https://cdn.looptake.com/media/showcase/anime-train-race.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/anime-train-race-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/anime-train-race.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/anime-train-race-360.jpg",
    "prompt": "2D anime with hand-drawn cel shading: a schoolgirl on a red bicycle races a bullet train along a seaside track at sunset, hair and scarf whipping in the wind, speed lines, the train windows flashing past, a determined grin, the camera tracking alongside then swinging ahead of her. Painted sky with towering orange clouds, glittering sea, soft bloom on highlights, limited animation on twos.",
    "moves": [
      "orbit"
    ],
    "look": "anime-cel"
  }
];

/** A looping clip for a tool card. Made from real generations; `usd` is the sum of their receipts. */
export interface ToolLoop {
  title: string;
  /** Catalog model ids, in the order they ran. */
  models: string[];
  usd: number;
  seconds: number;
  /** 720p H.264, with sound where the tool makes sound. */
  video: string;
  /** 360p, silent. */
  preview: string;
  poster: string;
  /** 360p poster. */
  thumb: string;
  /** How the loop was made. */
  note: string;
}

/** One loop per tool, keyed by tool id. */
export const TOOL_LOOPS: Readonly<Record<string, ToolLoop>> = {
  "image": {
    "title": "Four prompts, four image models",
    "models": [
      "bytedance-seed/seedream-5-0-pro",
      "google/gemini-nano-banana-2.1",
      "openai/gpt-image-2.5-flare",
      "black-forest-labs/flux-3-image"
    ],
    "usd": 0.187,
    "seconds": 10.5,
    "video": "https://cdn.looptake.com/media/showcase/tool-image.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-image-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-image.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-image-360.jpg",
    "note": "Four stills, one per model, with a slow push-in."
  },
  "video": {
    "title": "Five clips, four video models",
    "models": [
      "google/veo-3.1-fast",
      "alibaba/wan-3.0",
      "bytedance/seedance-2.5",
      "google/veo-3.1-lite"
    ],
    "usd": 3.6752,
    "seconds": 9.3,
    "video": "https://cdn.looptake.com/media/showcase/tool-video.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-video-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-video.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-video-360.jpg",
    "note": "Cuts from bodycam-leopard, hydraulic-duck, cat-grwm, glass-strawberry and toaster-trailer."
  },
  "speech": {
    "title": "A whispered line",
    "models": [
      "elevenlabs/eleven-v4",
      "google/gemini-nano-banana-2.1"
    ],
    "usd": 0.0425,
    "seconds": 6.3,
    "video": "https://cdn.looptake.com/media/showcase/tool-speech.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-speech-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-speech.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-speech-360.jpg",
    "note": "Eleven v4, voice George, with audio tags: \"[whispers] Okay. Nobody move. [pause] The cat... has learned to open the fridge.\" The still is from Nano Banana."
  },
  "voice": {
    "title": "Same words, new voice",
    "models": [
      "hexgrad/kokoro-82m",
      "minimax/speech-2.8-hd",
      "google/gemini-nano-banana-2.1"
    ],
    "usd": 0.0411,
    "seconds": 6.5,
    "video": "https://cdn.looptake.com/media/showcase/tool-voice.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-voice-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-voice.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-voice-360.jpg",
    "note": "\"Hi. I would like to speak to the manager.\" First in Kokoro, then in MiniMax Speech 2.8 HD, deep male voice."
  },
  "music": {
    "title": "A lo-fi track from one prompt",
    "models": [
      "google/lyria-3-clip-preview",
      "bytedance-seed/seedream-5-0-pro"
    ],
    "usd": 0.085,
    "seconds": 10,
    "video": "https://cdn.looptake.com/media/showcase/tool-music.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-music-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-music.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-music-360.jpg",
    "note": "Lyria 3 Clip: a bouncy lo-fi jazz groove at 90 BPM. The first 10 seconds over cover art from Seedream."
  },
  "lipsync": {
    "title": "A photo that talks",
    "models": [
      "heygen/avatar-iv",
      "elevenlabs/eleven-v4",
      "google/gemini-nano-banana-2.1"
    ],
    "usd": 0.4028,
    "seconds": 7.2,
    "video": "https://cdn.looptake.com/media/showcase/tool-lipsync.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-lipsync-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-lipsync.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-lipsync-360.jpg",
    "note": "One still and one voice line: \"Welcome back to the podcast. Today's guest is a banana. Unfortunately... I ate him before the show.\""
  },
  "dub": {
    "title": "English, then Spanish",
    "models": [
      "heygen/avatar-iv",
      "elevenlabs/eleven-v4",
      "google/gemini-nano-banana-2.1"
    ],
    "usd": 0.6957,
    "seconds": 12.9,
    "video": "https://cdn.looptake.com/media/showcase/tool-dub.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-dub-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-dub.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-dub-360.jpg",
    "note": "The same still and the same voice (Eleven v4, Brian) in two languages: \"Good evening. Breaking news: the office coffee machine has been fixed. Nobody believes it.\""
  },
  "caption": {
    "title": "Word-by-word captions",
    "models": [
      "google/veo-3.1-fast",
      "elevenlabs/scribe-v2"
    ],
    "usd": 0.801,
    "seconds": 8,
    "video": "https://cdn.looptake.com/media/showcase/tool-caption.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-caption-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-caption.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-caption-360.jpg",
    "note": "The cat-grwm clip with captions timed from Scribe v2 word timestamps."
  },
  "remix": {
    "title": "Bear in, panda out",
    "models": [
      "black-forest-labs/flux-video-edit",
      "google/veo-3.1-lite"
    ],
    "usd": 0.64,
    "seconds": 8,
    "video": "https://cdn.looptake.com/media/showcase/tool-remix.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-remix-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-remix.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-remix-360.jpg",
    "note": "The doorbell-bear clip, edited: \"Replace the black bear with a giant panda doing exactly the same thing.\" A moving divider shows both."
  },
  "upscale": {
    "title": "480p to 2x",
    "models": [
      "black-forest-labs/flux-video-upscale",
      "bytedance/seedance-2.0-mini"
    ],
    "usd": 0.3126,
    "seconds": 5,
    "video": "https://cdn.looptake.com/media/showcase/tool-upscale.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-upscale-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-upscale.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-upscale-360.jpg",
    "note": "A 480p Seedance 2.0 Mini draft and its 2x upscale, the same crop on both sides of a moving divider."
  },
  "influencer": {
    "title": "One face, four places",
    "models": [
      "google/gemini-nano-banana-2.1"
    ],
    "usd": 0.1496,
    "seconds": 8.9,
    "video": "https://cdn.looptake.com/media/showcase/tool-influencer.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-influencer-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-influencer.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-influencer-360.jpg",
    "note": "One portrait, then three new scenes made from it as a reference."
  },
  "faceswap": {
    "title": "A new face, the same take",
    "models": [
      "google/gemini-nano-banana-2.1",
      "alibaba/wan-3.0"
    ],
    "usd": 0.7158,
    "seconds": 8,
    "video": "https://cdn.looptake.com/media/showcase/tool-faceswap.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-faceswap-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-faceswap.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-faceswap-360.jpg",
    "note": "The ugc-serum clip with the face of a portrait made for it; the wipe shows the source and the swap."
  },
  "cutout": {
    "title": "The subject, no background",
    "models": [
      "google/gemini-nano-banana-2.1"
    ],
    "usd": 0.0373,
    "seconds": 6,
    "video": "https://cdn.looptake.com/media/showcase/tool-cutout.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-cutout-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-cutout.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-cutout-360.jpg",
    "note": "The studio look photo cut out on green and keyed to alpha, shown on a pastel."
  },
  "relight": {
    "title": "Daylight to neon",
    "models": [
      "google/gemini-nano-banana-2.1"
    ],
    "usd": 0.0383,
    "seconds": 6,
    "video": "https://cdn.looptake.com/media/showcase/tool-relight.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-relight-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-relight.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-relight-360.jpg",
    "note": "The handheld look photo relit with the neon preset."
  },
  "expand": {
    "title": "A portrait opened to 16:9",
    "models": [
      "google/gemini-nano-banana-2.1"
    ],
    "usd": 0.0413,
    "seconds": 6,
    "video": "https://cdn.looptake.com/media/showcase/tool-expand.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-expand-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-expand.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-expand-360.jpg",
    "note": "The phone selfie look photo expanded to 16:9; the zoom starts on the original frame."
  },
  "grade": {
    "title": "A VHS look in one pass",
    "models": [],
    "usd": 0,
    "seconds": 8,
    "video": "https://cdn.looptake.com/media/showcase/tool-grade.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-grade-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-grade.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-grade-360.jpg",
    "note": "The street interview clip with the VHS preset; ffmpeg only, no model."
  },
  "resync": {
    "title": "New words, the same clip",
    "models": [
      "elevenlabs/eleven-v4",
      "heygen/avatar-iv"
    ],
    "usd": 0.1867,
    "seconds": 3.7,
    "video": "https://cdn.looptake.com/media/showcase/tool-resync.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-resync-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-resync.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-resync-360.jpg",
    "note": "The street interview clip re-animated from its frame at 7.5 s, on a new line spoken first."
  },
  "product": {
    "title": "A product avatar in two steps",
    "models": [
      "google/gemini-nano-banana-2.1",
      "heygen/avatar-iv"
    ],
    "usd": 0.3649,
    "seconds": 6.4,
    "video": "https://cdn.looptake.com/media/showcase/tool-product.mp4",
    "preview": "https://cdn.looptake.com/media/showcase/tool-product-360.mp4",
    "poster": "https://cdn.looptake.com/media/showcase/tool-product.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/tool-product-360.jpg",
    "note": "A portrait and the energy can photo made into one photo, then that photo speaking a script in Eleven v4."
  }
};

/** Every clip: the older showcase, then the v3 clips from the manifests. */
/** Remakes by the slug they replace, for the targets that exist. */
const ALL = [...LEGACY, ...SHOWCASE_V3];
const REMAKES = new Map(
  SHOWCASE_V3.flatMap((clip) => (clip.replaces && ALL.some((c) => c.slug === clip.replaces) ? [[clip.replaces, clip] as const] : [])),
);
const REMAKE_SET = new Set(REMAKES.values());

/** Every clip, with each remake in the place of the clip it replaces. */
export const SHOWCASE: readonly ShowcaseClip[] = ALL.flatMap((clip) => (REMAKE_SET.has(clip) ? [] : [REMAKES.get(clip.slug) ?? clip]));

/** By slug. An old slug finds its remake, so lists that name it show the new clip. */
const BY_SLUG = new Map<string, ShowcaseClip>([...SHOWCASE.map((clip) => [clip.slug, clip] as const), ...REMAKES]);

/** The clip with this slug, or its remake. */
export const clipOf = (slug: string): ShowcaseClip | undefined => BY_SLUG.get(slug);

/** The clips with these slugs, in order, without repeats. A slug that is not in the showcase is left out. */
export const clipsOf = (slugs: readonly string[]): ShowcaseClip[] => [...new Set(slugs.flatMap((slug) => BY_SLUG.get(slug) ?? []))];

const NEW = new Set(SHOWCASE_V3.filter((clip) => !clip.replaces));

/** Every clip of a group: the new v3 clips in manifest order, then the older ones and remakes. */
export const inSlot = (group: ShowcaseGroup): readonly ShowcaseClip[] => {
  const all = SHOWCASE.filter((clip) => clip.group === group);
  return [...all.filter((clip) => NEW.has(clip)), ...all.filter((clip) => !NEW.has(clip))];
};

/**
 * A named slot for new content: the v3 clips of `group` first, then `fallback`, without repeats,
 * at most `size`. When the content manifests add clips of that group, every page with the slot
 * shows them.
 */
export function slotClips(group: ShowcaseV3Group, fallback: readonly string[], size: number): readonly ShowcaseClip[] {
  const fresh = inSlot(group);
  const seen = new Set(fresh.map((c) => c.slug));
  return [...fresh, ...clipsOf(fallback).filter((c) => !seen.has(c.slug))].slice(0, size);
}

export const showcaseIn = (group: ShowcaseGroup): readonly ShowcaseClip[] =>
  SHOWCASE.filter((clip) => clip.group === group);

export const UGC: readonly UgcClip[] = SHOWCASE.filter((clip): clip is UgcClip => clip.group === 'ugc');

/** One subject rendered in every built-in Look, keyed by look id. */
export const LOOK_SUBJECT = "A golden retriever in a yellow raincoat sits on a bench outside a small corner shop, a takeaway coffee cup in its mouth, looking straight at the camera.";
export const LOOK_FRAMES: Readonly<Record<string, ShowcaseImage>> = {
  "game-cinematic": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-game-cinematic.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-game-cinematic-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "blockbuster": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-blockbuster.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-blockbuster-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "disposable-flash": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-disposable-flash.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-disposable-flash-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "night-camcorder": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-night-camcorder.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-night-camcorder-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "phone-selfie": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-phone-selfie.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-phone-selfie-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "skate-fisheye": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-skate-fisheye.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-skate-fisheye-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "security-cam": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-security-cam.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-security-cam-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "handheld-doc": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-handheld-doc.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-handheld-doc-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "studio-editorial": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-studio-editorial.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-studio-editorial-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "35mm-film": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-35mm-film.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-35mm-film-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "golden-hour": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-golden-hour.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-golden-hour-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "neon-noir": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-neon-noir.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-neon-noir-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "anime-cel": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-anime-cel.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-anime-cel-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  },
  "claymation": {
    "image": "https://cdn.looptake.com/media/showcase/img/look-claymation.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/look-claymation-512.jpg",
    "model": "bytedance-seed/seedream-5-0-pro",
    "usd": 0.045
  }
};

/** One prompt on six image models. */
export const IMAGE_COMPARE_PROMPT = "Candid 35mm flash photo at dawn: a ballerina in a full white tutu holds a perfect pirouette on top of a moving garbage truck while two sanitation workers in high-vis vests clap from the back step. Empty city street, blue hour sky, the flash freezes her mid-turn, a little motion blur in the background, real skin and fabric texture.";
export const IMAGE_COMPARE: readonly ShowcaseImage[] = [
  {
    "model": "openai/gpt-image-2.5-flare",
    "image": "https://cdn.looptake.com/media/showcase/img/cmp-flare.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/cmp-flare-512.jpg",
    "usd": 0.0126
  },
  {
    "model": "google/gemini-nano-banana-2.1",
    "image": "https://cdn.looptake.com/media/showcase/img/cmp-nanobanana.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/cmp-nanobanana-512.jpg",
    "usd": 0.0401
  },
  {
    "model": "bytedance-seed/seedream-5-0-pro",
    "image": "https://cdn.looptake.com/media/showcase/img/cmp-seedream.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/cmp-seedream-512.jpg",
    "usd": 0.045
  },
  {
    "model": "black-forest-labs/flux.2-pro",
    "image": "https://cdn.looptake.com/media/showcase/img/cmp-flux2pro.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/cmp-flux2pro-512.jpg",
    "usd": 0.045
  },
  {
    "model": "black-forest-labs/flux-3-image",
    "image": "https://cdn.looptake.com/media/showcase/img/cmp-flux3.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/cmp-flux3-512.jpg",
    "usd": 0.048
  },
  {
    "model": "qwen/qwen-image-3-pro",
    "image": "https://cdn.looptake.com/media/showcase/img/cmp-qwen.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/cmp-qwen-512.jpg",
    "usd": 0.04
  }
];

/** Reference sheets made from the built-in templates, keyed by sheet kind. */
export const SHEETS: Readonly<Record<string, ShowcaseImage>> = {
  "character": {
    "model": "openai/gpt-image-2.5-flare",
    "image": "https://cdn.looptake.com/media/showcase/img/sheet-character.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/sheet-character-512.jpg",
    "usd": 0.0089
  },
  "set": {
    "model": "bytedance-seed/seedream-5-0-pro",
    "image": "https://cdn.looptake.com/media/showcase/img/sheet-set.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/sheet-set-512.jpg",
    "usd": 0.045
  },
  "prop": {
    "model": "openai/gpt-image-2.5-sunburst",
    "image": "https://cdn.looptake.com/media/showcase/img/sheet-prop.jpg",
    "thumb": "https://cdn.looptake.com/media/showcase/img/sheet-prop-512.jpg",
    "usd": 0.0088
  }
};
