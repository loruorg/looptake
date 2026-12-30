/**
 * GENERATED FILE. Do not edit. Written by `scripts/sync-templates.mjs` from
 * `crates/core/src/production/templates.json`.
 */

export interface ProductionTemplate {
  readonly id: string;
  readonly name: string;
  readonly summary: string;
  readonly aspect: string;
  readonly seconds: { readonly min: number; readonly max: number; readonly default: number };
  /** The stages that wait for an approval. */
  readonly waits: readonly string[];
}

export const PRODUCTION_TEMPLATES: readonly ProductionTemplate[] = [
  {
    "id": "series-episode",
    "name": "Series episode",
    "summary": "One episode of a series. The bible keeps the cast, tone and running jokes the same.",
    "aspect": "9:16",
    "seconds": {
      "min": 45,
      "max": 180,
      "default": 90
    },
    "waits": [
      "script",
      "storyboard"
    ]
  },
  {
    "id": "micro-drama",
    "name": "Micro-drama episode",
    "summary": "A 60 to 90 second vertical drama that ends on a cliffhanger.",
    "aspect": "9:16",
    "seconds": {
      "min": 60,
      "max": 90,
      "default": 75
    },
    "waits": [
      "script",
      "storyboard"
    ]
  },
  {
    "id": "character-skit",
    "name": "Character skit",
    "summary": "A character in real-life scenes or animated, in a short comic bit.",
    "aspect": "9:16",
    "seconds": {
      "min": 10,
      "max": 45,
      "default": 25
    },
    "waits": [
      "script",
      "storyboard"
    ]
  },
  {
    "id": "ugc-ad",
    "name": "UGC ad",
    "summary": "A creator-style ad: a hook, the problem, the product, a call to action.",
    "aspect": "9:16",
    "seconds": {
      "min": 15,
      "max": 45,
      "default": 30
    },
    "waits": [
      "script",
      "storyboard"
    ]
  },
  {
    "id": "product-film",
    "name": "Product film",
    "summary": "A short film that shows one product in detail and in use.",
    "aspect": "16:9",
    "seconds": {
      "min": 15,
      "max": 60,
      "default": 30
    },
    "waits": [
      "script",
      "storyboard"
    ]
  },
  {
    "id": "music-video",
    "name": "Music video",
    "summary": "Shots cut on the beat of a track.",
    "aspect": "9:16",
    "seconds": {
      "min": 15,
      "max": 180,
      "default": 30
    },
    "waits": [
      "script",
      "storyboard"
    ]
  },
  {
    "id": "explainer",
    "name": "Explainer",
    "summary": "A voice-over explains one idea, step by step, with pictures for each step.",
    "aspect": "16:9",
    "seconds": {
      "min": 30,
      "max": 180,
      "default": 60
    },
    "waits": [
      "script",
      "storyboard"
    ]
  },
  {
    "id": "trailer",
    "name": "Trailer",
    "summary": "A trailer for a story, a launch or a series: build, title, release.",
    "aspect": "16:9",
    "seconds": {
      "min": 20,
      "max": 90,
      "default": 45
    },
    "waits": [
      "script",
      "storyboard"
    ]
  },
  {
    "id": "faceless-story",
    "name": "Faceless story",
    "summary": "A narrated story over pictures, with no presenter on screen.",
    "aspect": "9:16",
    "seconds": {
      "min": 30,
      "max": 120,
      "default": 60
    },
    "waits": [
      "script",
      "storyboard"
    ]
  },
  {
    "id": "documentary-montage",
    "name": "Documentary montage",
    "summary": "Observational shots and a calm voice-over about a place, a person or a craft.",
    "aspect": "16:9",
    "seconds": {
      "min": 30,
      "max": 180,
      "default": 75
    },
    "waits": [
      "script",
      "storyboard"
    ]
  }
];
