/**
 * Camera moves: the Director's Camera chips, the camera presets of effects and apps, and one
 * public page each. Productions read them by id, so an id never changes once it ships.
 *
 * `prompt` is written into the Camera section of a video prompt: a plain physical description of
 * the move that video models follow, lower case, no full stop (the renderer adds it).
 */
import type { PresetSeo, PreviewMedia } from './presets';

export type MoveGroup = 'push' | 'track' | 'orbit' | 'crane' | 'pan' | 'zoom' | 'handheld' | 'aerial' | 'pov' | 'special';

export interface CameraMove {
  id: string;
  name: string;
  /** What it does, in one line, for the chip and the card. */
  summary: string;
  /** Written into the Camera section of a video prompt. */
  prompt: string;
  group: MoveGroup;
  /** Catalog video model ids that do this move well, best first. */
  models: readonly string[];
  /** A clip length in seconds that shows the move well. */
  seconds: number;
  /** Shown in the trending row of the picker. */
  trending?: true;
  /** The public page's slug, unique among camera moves. */
  slug: string;
  seo: PresetSeo;
  preview?: PreviewMedia;
}

/** The steps of a move's page: open Video, set up the shot, pick the move, run. */
function howTo(name: string, shot: string, run: string): readonly string[] {
  return ['Open Create and pick Video.', shot, `Pick ${name} in the Camera row of the Director.`, run];
}

export const CAMERA_MOVES: readonly CameraMove[] = [
  {
    id: 'dolly-zoom',
    name: 'Dolly zoom',
    summary: 'The subject holds its size while the background stretches away',
    prompt:
      'a dolly zoom: the camera tracks backward while the lens zooms in, so the subject keeps the same size in frame while the background stretches and warps behind them',
    group: 'zoom',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    trending: true,
    slug: 'dolly-zoom',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-dolly-zoom-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-dolly-zoom.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-dolly-zoom.mp4',
      model: 'bytedance/seedance-2.5',
    },
    seo: {
      title: 'Dolly Zoom Effect: Make the Vertigo Shot with AI',
      description:
        'Make a dolly zoom (the vertigo effect) from one prompt or photo. The subject stays the same size while the world stretches behind it. Free to try.',
      steps: howTo(
        'Dolly zoom',
        'Write your shot or add a photo as the first frame.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a dolly zoom?',
          a: 'The camera moves back while the lens zooms in, or the other way round. The subject keeps its size and the background seems to grow or shrink. It is also called the vertigo effect.',
        },
        {
          q: 'How do I get a clean dolly zoom?',
          a: 'Run the prompt on two or three video models at once in the Lab and keep the take that holds the move. Keep the subject in the centre and the clip at 5 seconds.',
        },
      ],
    },
  },
  {
    id: 'bullet-time',
    name: 'Bullet time',
    summary: 'Time freezes while the camera sweeps around the action',
    prompt:
      'bullet time: the action freezes in mid-air at its peak while the camera sweeps smoothly in a half circle around the subject, dust and drops hang still in the air, then time snaps back to normal speed',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 6,
    trending: true,
    slug: 'bullet-time-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-bullet-time-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-bullet-time.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-bullet-time.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Bullet Time Effect: Freeze the Action with AI',
      description:
        'Make a bullet time shot from one prompt or photo. The action freezes in mid-air while the camera circles it, then time runs again. No camera rig needed.',
      steps: howTo(
        'Bullet time',
        'Describe one peak moment, like a jump, a kick or a splash.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is the bullet time effect?',
          a: 'Time seems to stop while the camera keeps moving around the subject. On a film set it takes a ring of still cameras that fire one after another. A video model makes it from a prompt.',
        },
        {
          q: 'How do you do bullet time without a camera rig?',
          a: 'Describe one moment at its peak, like a jump or a splash, and pick Bullet time in the Director. The model freezes the action and moves the camera for you.',
        },
        {
          q: 'How long should a bullet time clip be?',
          a: 'About 5 to 6 seconds. That gives time for the freeze, the sweep and the return to normal speed.',
        },
      ],
    },
  },
  {
    id: 'crash-zoom',
    name: 'Crash zoom',
    summary: 'A sudden fast zoom onto the key moment',
    prompt:
      'a sudden crash zoom: the lens snaps from a wide view to a tight close-up on the key moment in less than half a second, as if the operator was surprised, then holds with a small jolt',
    group: 'zoom',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'x-ai/grok-imagine-video-1.5'],
    seconds: 5,
    trending: true,
    slug: 'crash-zoom',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-crash-zoom-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-crash-zoom.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-crash-zoom.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Crash Zoom: Make a Snap Zoom Shot with AI',
      description:
        'Make a crash zoom from a prompt or a photo. The lens snaps from wide to a tight close-up on the key moment. Use it for comedy beats, shocks and reactions.',
      steps: howTo(
        'Crash zoom',
        'Describe the moment the zoom lands on, like a face that reacts.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a crash zoom?',
          a: 'A very fast zoom in to a close-up, done with the lens, not by moving the camera. It hits a reaction or a detail hard, for comedy or shock.',
        },
        {
          q: 'What is the difference between a crash zoom and a dolly in?',
          a: 'A crash zoom changes the focal length, so it is fast and the perspective stays flat. A dolly in moves the camera, so the background shifts with parallax.',
        },
      ],
    },
  },
  {
    id: 'orbit',
    name: 'Orbit',
    summary: 'A slow smooth half circle around the subject',
    prompt:
      'a slow smooth orbit around the subject at chest height, the camera circles about half way round at an even speed and keeps the subject in the centre while the background turns behind them',
    group: 'orbit',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 6,
    trending: true,
    slug: 'orbit-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-orbit-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-orbit.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-orbit.mp4',
      model: 'bytedance/seedance-2.5',
    },
    seo: {
      title: 'Orbit Shot: Circle Around Your Subject with AI',
      description:
        'Make a smooth orbit shot from a prompt or a photo. The camera circles your subject at chest height while the background turns slowly behind them.',
      steps: howTo(
        'Orbit',
        'Describe one subject who stays in place, or add a photo as the first frame.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is an orbit shot?',
          a: 'The camera moves in a circle around the subject and keeps it in the centre of the frame. It shows the subject from many sides and makes a still moment feel big.',
        },
        {
          q: 'How do I keep the subject the same during an orbit?',
          a: 'Add a clear photo as the first frame and keep the subject still. Faces and clothes then change less as the camera goes round.',
        },
        {
          q: 'How far round does the orbit go?',
          a: 'About half a circle. For a full circle, pick 360 orbit.',
        },
      ],
    },
  },
  {
    id: 'whip-pan',
    name: 'Whip pan',
    summary: 'A fast swing of the camera with motion blur',
    prompt:
      'a fast whip pan: the camera swings sideways toward the unexpected event so quickly that the frame smears into horizontal motion blur, then stops sharp on the new subject',
    group: 'pan',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'x-ai/grok-imagine-video-1.5'],
    seconds: 5,
    trending: true,
    slug: 'whip-pan',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-whip-pan-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-whip-pan.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-whip-pan.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Whip Pan Transition: Make It with AI',
      description:
        'Make a whip pan from a prompt or a photo. The camera swings so fast that the frame blurs, then lands sharp on a new subject. Use it as a shot or a transition.',
      steps: howTo(
        'Whip pan',
        'Describe where the shot starts and what the camera swings to.',
        'Run it on two video models and keep the take with the cleanest stop.',
      ),
      faq: [
        {
          q: 'What is a whip pan?',
          a: 'A pan so fast that the picture turns to streaks of motion blur. It shows a sudden turn of attention or joins two shots.',
        },
        {
          q: 'How do you use a whip pan as a transition?',
          a: 'End one clip on a whip pan and start the next with a whip pan in the same direction. Cut between them in the blur.',
        },
      ],
    },
  },
  {
    id: 'push-in',
    name: 'Push in',
    summary: 'A slow steady move toward the face',
    prompt:
      "a slow steady push in toward the subject's face, the camera moves forward smoothly from a medium shot and ends in a close-up as the moment lands",
    group: 'push',
    models: ['google/veo-3.1', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5'],
    seconds: 6,
    trending: true,
    slug: 'push-in-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-push-in-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-push-in.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-push-in.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Push In Shot: Add Slow Tension with AI',
      description:
        'Make a slow push in from a prompt or a photo. The camera moves toward the face, from a medium shot to a close-up, so the moment feels heavier.',
      steps: howTo(
        'Push in',
        'Describe one face and what the person feels.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a push in shot?',
          a: 'The camera moves slowly toward the subject, most often the face. It tells the viewer that this moment matters.',
        },
        {
          q: 'Is a push in the same as a zoom in?',
          a: 'No. A push in moves the camera, so the background shifts a little. A zoom changes the lens and keeps the perspective flat.',
        },
      ],
    },
  },
  {
    id: 'pull-out',
    name: 'Pull out',
    summary: 'A slow move back that shows where the subject is',
    prompt:
      'a slow steady pull out: the camera moves backward from a close-up of the subject and widens to show the whole place around them, ending in a wide shot where the subject looks small',
    group: 'push',
    models: ['google/veo-3.1', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro'],
    seconds: 6,
    trending: true,
    slug: 'pull-out-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-pull-out-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-pull-out.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-pull-out.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Pull Out Shot: Reveal the Scene with AI',
      description:
        'Make a slow pull out from a prompt or a photo. The camera moves back from a close-up and shows the place around the subject. Good for endings and reveals.',
      steps: howTo(
        'Pull out',
        'Describe the subject and the place the wide shot shows at the end.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a pull out shot?',
          a: 'The camera moves backward, away from the subject, so more of the scene comes into view. It can show that a person is alone, or reveal where they are.',
        },
        {
          q: 'When should I use a pull out?',
          a: 'At the end of a scene, or to show a surprise in the setting. Say what the wide shot shows, so the model can fill it in.',
        },
      ],
    },
  },
  {
    id: 'fpv-drone',
    name: 'FPV drone',
    summary: 'A fast drone that dives and banks through the scene',
    prompt:
      'an fpv drone shot: the camera flies fast and low through the scene, dives over an edge, banks hard around obstacles and skims past surfaces with a slight fisheye look, never stopping',
    group: 'aerial',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'minimax/hailuo-3'],
    seconds: 6,
    trending: true,
    slug: 'fpv-drone-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-fpv-drone-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-fpv-drone.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-fpv-drone.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'FPV Drone Shot: Fly Through Any Scene with AI',
      description:
        'Make an FPV drone shot from a prompt or a photo. The camera dives, banks and skims through the scene at speed, with no drone and no pilot.',
      steps: howTo(
        'FPV drone',
        'Describe a place with depth, like a canyon, a factory or a city street.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is an FPV drone shot?',
          a: 'FPV means first person view. A small racing drone flies fast and close to things, so the shot dives, banks and rolls in ways a normal drone cannot.',
        },
        {
          q: 'What makes a good AI FPV shot?',
          a: 'A place with depth and things to fly past: gaps, edges, trees or buildings. An open field gives the move nothing to react to.',
        },
      ],
    },
  },
  {
    id: 'aerial-pullback',
    name: 'Aerial pullback',
    summary: 'The camera flies back and up to a huge wide view',
    prompt:
      'an aerial pullback: starting close on the subject, the camera flies backward and upward in one smooth move, the subject shrinks and the landscape opens out until the shot ends in a high wide view',
    group: 'aerial',
    models: ['bytedance/seedance-2.5', 'google/veo-3.1', 'kwaivgi/kling-v3.0-pro'],
    seconds: 7,
    trending: true,
    slug: 'drone-pullback-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-aerial-pullback-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-aerial-pullback.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-aerial-pullback.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Drone Pullback Shot: Reveal the World with AI',
      description:
        'Make an aerial pullback from a prompt or a photo. The camera flies back and up from your subject until the whole landscape fills the frame.',
      steps: howTo(
        'Aerial pullback',
        'Describe the subject and the big place around them.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is an aerial pullback?',
          a: 'A drone shot that starts near the subject and flies back and up. It shows scale: one person on a cliff, one car in a desert.',
        },
        {
          q: 'Can I start an aerial pullback from my own photo?',
          a: 'Yes. Add the photo as the first frame. The model keeps it as the start and builds the wide view around it.',
        },
      ],
    },
  },
  {
    id: 'crane-up',
    name: 'Crane up',
    summary: 'The camera rises high and looks down on the scene',
    prompt:
      'a crane up: the camera rises smoothly from eye level to high above the scene and tilts down to keep the subject in frame, ending in a high wide view of the whole place',
    group: 'crane',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'runway/gen-4.5'],
    seconds: 6,
    trending: true,
    slug: 'crane-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-crane-up-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-crane-up.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-crane-up.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Crane Shot: Rise Above the Scene with AI',
      description:
        'Make a crane shot from a prompt or a photo. The camera rises from eye level and looks down on the whole scene. A classic way to open or close a scene.',
      steps: howTo(
        'Crane up',
        'Describe the subject and what the high view shows.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a crane shot?',
          a: 'The camera sits on a long arm that lifts it up or down. A crane up rises from eye level to a high view and often opens or closes a scene.',
        },
        {
          q: 'What is the difference between a crane shot and a drone shot?',
          a: 'A crane rises a few metres along a smooth arc near the ground. A drone flies much higher and farther.',
        },
      ],
    },
  },
  {
    id: 'crane-down',
    name: 'Crane down',
    summary: 'The camera comes down from high above to the subject',
    prompt:
      'a crane down: the camera starts high above the scene looking down and descends smoothly in an arc to eye level, ending in a medium shot of the subject',
    group: 'crane',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'runway/gen-4.5'],
    seconds: 6,
    trending: true,
    slug: 'crane-down-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-crane-down-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-crane-down.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-crane-down.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Crane Down Shot: Drop into the Scene with AI',
      description:
        'Make a crane down shot from a prompt. The camera starts high above the place and comes down to eye level with your subject. A strong way to open a scene.',
      steps: howTo(
        'Crane down',
        'Describe the place from above and the subject the camera lands on.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a crane down shot?',
          a: 'The camera starts high and comes down to the subject. It takes the viewer from the whole place to one person.',
        },
        {
          q: 'Where does a crane down go in a scene?',
          a: 'Most often at the start. It shows the place first, then brings the viewer to the person the scene is about.',
        },
      ],
    },
  },
  {
    id: 'arc-shot',
    name: 'Arc shot',
    summary: 'The camera curves around the subject to face it',
    prompt:
      'an arc shot: the camera moves in a quarter circle around the subject at eye level, starting from the side and ending in front of them, at the same distance the whole way',
    group: 'orbit',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'google/veo-3.1'],
    seconds: 5,
    trending: true,
    slug: 'arc-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-arc-shot-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-arc-shot.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-arc-shot.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Arc Shot: Curve Around Your Subject with AI',
      description:
        'Make an arc shot from a prompt or a photo. The camera curves a quarter circle around the subject and ends face to face. Good for reveals and dialogue.',
      steps: howTo(
        'Arc shot',
        'Describe the subject and which side the camera starts on.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is an arc shot?',
          a: 'The camera moves along a curve around the subject at the same distance. A face turns from profile to the front as the camera goes round.',
        },
        {
          q: 'What is the difference between an arc shot and an orbit?',
          a: 'An arc goes part of the way, about a quarter circle, and stops on a chosen angle. An orbit keeps circling.',
        },
      ],
    },
  },
  {
    id: 'tracking-shot',
    name: 'Tracking shot',
    summary: 'The camera follows the subject at its speed',
    prompt:
      'a tracking shot: the camera follows the walking subject from behind at the same speed and distance, smooth and steady, while the place moves past around them',
    group: 'track',
    models: ['google/veo-3.1', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5'],
    seconds: 6,
    trending: true,
    slug: 'tracking-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-tracking-shot-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-tracking-shot.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-tracking-shot.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Tracking Shot: Follow Your Subject with AI',
      description:
        'Make a smooth tracking shot from a prompt or a photo. The camera follows your subject at its speed while the place moves past around them.',
      steps: howTo(
        'Tracking shot',
        'Describe one subject that walks, runs or drives in one direction.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a tracking shot?',
          a: 'A shot where the camera moves with the subject to keep it in frame. On a set the camera runs on a dolly track, a gimbal or a car.',
        },
        {
          q: 'How do I get a smooth tracking shot with AI?',
          a: 'Describe one subject that moves in one direction at a steady speed. Keep the clip at 5 to 8 seconds.',
        },
      ],
    },
  },
  {
    id: 'snorricam',
    name: 'Snorricam',
    summary: 'A camera fixed to the body, the world swings around it',
    prompt:
      "a snorricam shot: the camera is rigged to the subject's body and points at their face, so the face stays locked in the centre of the frame while the background lurches and swings around them as they move",
    group: 'special',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'minimax/hailuo-3'],
    seconds: 6,
    trending: true,
    slug: 'snorricam-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-snorricam-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-snorricam.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-snorricam.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Snorricam Shot: Body Mounted Camera with AI',
      description:
        'Make a snorricam shot from a prompt or a photo. The face stays still in the frame while the world swings around it. Good for panic, party and chase scenes.',
      steps: howTo(
        'Snorricam',
        'Describe a person who walks, runs or stumbles, and how they feel.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a snorricam?',
          a: 'A camera rig strapped to the actor and pointed back at their face. The face stays still and the world moves around it, which feels dizzy or panicked.',
        },
        {
          q: 'When is a snorricam used?',
          a: 'In scenes where a person loses control: panic, a drunk night, a run through a crowd.',
        },
      ],
    },
  },
  {
    id: 'hyperlapse',
    name: 'Hyperlapse',
    summary: 'A timelapse where the camera travels through the place',
    prompt:
      'a hyperlapse: the camera moves forward steadily through the place while time runs very fast, people and cars streak past, clouds race and the light changes, with small jumps between frames',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'alibaba/wan-3.0'],
    seconds: 8,
    trending: true,
    slug: 'hyperlapse',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-hyperlapse-b-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-hyperlapse-b.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-hyperlapse-b.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Hyperlapse Video: Make a Moving Timelapse with AI',
      description:
        'Make a hyperlapse from a prompt or a photo. The camera moves through a city or a landscape while time runs fast. No tripod and no hours of shooting.',
      steps: howTo(
        'Hyperlapse',
        'Describe a busy place, like a city street at dusk or a station.',
        'Run it at 8 seconds on two video models and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a hyperlapse?',
          a: 'A timelapse where the camera also moves a long distance. Time runs fast and the viewer travels through the place.',
        },
        {
          q: 'What is the difference between a hyperlapse and a timelapse?',
          a: 'In a timelapse the camera stays still. In a hyperlapse the camera moves between frames.',
        },
      ],
    },
  },
  {
    id: 'rack-focus',
    name: 'Rack focus',
    summary: 'Focus shifts from the foreground to the background',
    prompt:
      'a rack focus: the camera stays still with a shallow depth of field, focus starts sharp on an object in the foreground, then shifts smoothly to the subject in the background, which turns sharp while the foreground blurs',
    group: 'special',
    models: ['google/veo-3.1', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5'],
    seconds: 5,
    trending: true,
    slug: 'rack-focus',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-rack-focus-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-rack-focus.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-rack-focus.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Rack Focus: Shift Focus Between Subjects with AI',
      description:
        'Make a rack focus from a prompt or a photo. The focus moves from the front of the frame to the back, so the viewer looks where you want, when you want.',
      steps: howTo(
        'Rack focus',
        'Describe one thing close to the lens and one subject behind it.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a rack focus?',
          a: 'A change of focus during the shot, from one distance to another. The sharp part moves and the eye follows it.',
        },
        {
          q: 'How do I get a strong rack focus with AI?',
          a: 'Describe two things at different distances, like a glass near the lens and a person behind it. Add a wide aperture in the Director.',
        },
      ],
    },
  },
  {
    id: 'through-object',
    name: 'Through object',
    summary: 'The camera passes through a gap into the next space',
    prompt:
      'the camera moves forward through a small opening such as a keyhole, a window, a gap in the leaves or a crack in a wall, the edges fill the frame for a moment, then the camera comes out on the other side into the scene',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 6,
    trending: true,
    slug: 'through-object-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-through-object-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-through-object.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-through-object.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Through Object Shot: Fly Through Any Gap with AI',
      description:
        'Make a through object shot from a prompt. The camera flies through a keyhole, a window or a gap in the leaves and comes out on the other side.',
      steps: howTo(
        'Through object',
        'Describe the opening and what is behind it.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a through object shot?',
          a: 'The camera moves through a gap in something solid, like a window, a fence or a crack, as if the object was not there.',
        },
        {
          q: 'Which openings work best?',
          a: 'One clear opening with something interesting behind it. Windows, keyholes, fences and gaps between leaves work well.',
        },
      ],
    },
  },
  {
    id: 'eyes-in',
    name: 'Eyes in',
    summary: 'A fast push into the eye, down to the iris',
    prompt:
      "the camera pushes fast and straight into the subject's eye, from a close-up of the face to an extreme macro of the iris that fills the frame, the pupil grows dark and the shot ends inside it",
    group: 'push',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'minimax/hailuo-3'],
    seconds: 5,
    trending: true,
    slug: 'zoom-into-eye-transition',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-eyes-in-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-eyes-in.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-eyes-in.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Zoom Into Eye Transition: Make It with AI',
      description:
        'Make an eye zoom from a prompt or a portrait photo. The camera pushes from the face into the iris and the pupil. A strong start for a transition.',
      steps: howTo(
        'Eyes in',
        'Add a sharp portrait with open eyes as the first frame.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'How do I make a zoom into the eye transition?',
          a: 'Add a portrait as the first frame and pick Eyes in. Start the next clip on a dark frame, then join the two at the pupil.',
        },
        {
          q: 'Do I need a close-up photo?',
          a: 'No, but a photo where the eyes are sharp and open gives the best iris detail.',
        },
      ],
    },
  },
  {
    id: 'dutch-angle',
    name: 'Dutch angle',
    summary: 'The frame tilts sideways and the world feels wrong',
    prompt:
      'a dutch angle: the camera is rolled about 25 degrees so the horizon tilts, and it slowly rolls a few degrees more during the shot, so the scene feels tense and off balance',
    group: 'special',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'google/veo-3.1'],
    seconds: 5,
    trending: true,
    slug: 'dutch-angle',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-dutch-angle-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-dutch-angle.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-dutch-angle.mp4',
      model: 'bytedance/seedance-2.5',
    },
    seo: {
      title: 'Dutch Angle Shot: Tilt the Frame with AI',
      description:
        'Make a dutch angle from a prompt or a photo. The camera rolls so that the horizon tilts and the scene feels tense, strange or out of control.',
      steps: howTo(
        'Dutch angle',
        'Describe a tense moment, like a chase, a threat or a bad dream.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a dutch angle?',
          a: 'A shot where the camera is rolled to one side, so the horizon is not level. It is also called a dutch tilt or a canted angle.',
        },
        {
          q: 'Why use a dutch angle?',
          a: 'It makes a scene feel wrong: tension, madness, danger. Use it for a few shots, not a whole film.',
        },
      ],
    },
  },
  {
    id: 'overhead',
    name: 'Overhead',
    summary: 'A top-down view from straight above the subject',
    prompt:
      'an overhead shot: the camera looks straight down from directly above the subject, the frame is flat like a map, and the camera turns slowly through a quarter turn as it holds',
    group: 'crane',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'google/veo-3.1'],
    seconds: 5,
    trending: true,
    slug: 'overhead-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-overhead-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-overhead.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-overhead.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: "Overhead Shot: Top-Down Bird's Eye View with AI",
      description:
        'Make an overhead shot from a prompt or a photo. The camera looks straight down on the subject, flat like a map. Good for food, desks, dances and crowds.',
      steps: howTo(
        'Overhead',
        'Describe what lies on the ground or the table below the camera.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is an overhead shot?',
          a: "The camera points straight down from above. It is also called a top shot, a top-down shot or a bird's eye view.",
        },
        {
          q: 'What looks good from overhead?',
          a: 'Things on a flat surface: a meal, a desk, a dance floor, a person who lies in the grass.',
        },
      ],
    },
  },
  {
    id: 'hero-low-angle',
    name: 'Hero low angle',
    summary: 'A low camera looks up and the subject towers over it',
    prompt:
      'a hero low angle: the camera sits low near the ground and looks up at the subject, then pushes in slowly and rises a little as the subject stands tall against the sky, ending on a powerful close shot',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    trending: true,
    slug: 'low-angle-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-hero-low-angle-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-hero-low-angle.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-hero-low-angle.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Low Angle Hero Shot: Make Anyone Look Powerful',
      description:
        'Make a low angle hero shot from a prompt or a photo. The camera looks up from near the ground, so your subject towers over the frame and looks strong.',
      steps: howTo(
        'Hero low angle',
        'Describe the subject and the sky or the ceiling behind them.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a low angle shot?',
          a: 'The camera is below the subject and points up. The subject looks tall, strong and in control.',
        },
        {
          q: 'How low should the camera go for a hero shot?',
          a: 'Near the ground, below the knees, with the sky or a high ceiling behind the subject.',
        },
      ],
    },
  },
  {
    id: 'tilt-up-reveal',
    name: 'Tilt up reveal',
    summary: 'The camera tilts up from the feet to show the whole subject',
    prompt:
      'a tilt up reveal: the camera stays in place and tilts slowly upward, starting on the feet of the subject or the base of a building, and reveals it up to the face or the top, ending there',
    group: 'pan',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'google/veo-3.1-fast'],
    seconds: 5,
    trending: true,
    slug: 'tilt-up-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-tilt-up-reveal-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-tilt-up-reveal.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-tilt-up-reveal.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Tilt Up Shot: Reveal Your Subject with AI',
      description:
        'Make a tilt up reveal from a prompt or a photo. The camera starts at the feet and tilts up to the face. Good for heroes, outfits and tall buildings.',
      steps: howTo(
        'Tilt up reveal',
        'Describe the subject from the ground up, shoes first.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a tilt up shot?',
          a: 'The camera stays in place and turns upward, like a person who looks up. It reveals something tall from the bottom to the top.',
        },
        {
          q: 'What is the difference between a tilt and a pedestal?',
          a: 'A tilt turns the camera up or down in place. A pedestal moves the whole camera up or down and keeps it level.',
        },
      ],
    },
  },
  {
    id: 'robo-arm',
    name: 'Robo arm',
    summary: 'Fast precise robotic camera moves that snap and stop',
    prompt:
      'a robotic arm camera move: the camera whips in fast and close to the subject, stops dead, then swings in a tight arc to a new angle and stops again, every move precise and perfectly smooth like a motion control rig',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'minimax/hailuo-3'],
    seconds: 5,
    trending: true,
    slug: 'robotic-arm-camera-shot',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-robo-arm-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-robo-arm.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-robo-arm.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Robotic Arm Camera Shot: Fast Precise Moves',
      description:
        'Make a robotic arm camera shot from a prompt or a product photo. The camera snaps in, stops dead and swings to a new angle, like a high speed motion rig.',
      steps: howTo(
        'Robo arm',
        'Add a product photo as the first frame and describe a splash or a pour.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a robotic arm camera shot?',
          a: 'A shot made with a fast robot arm that holds the camera. It moves in precise snaps and stops that no person can do by hand. Food and product ads use it.',
        },
        {
          q: 'Can I use it for a product video?',
          a: 'Yes. Add the product photo as the first frame and describe an action for the camera to hit, like a splash, a pour or a drop.',
        },
      ],
    },
  },
  {
    id: 'barrel-roll',
    name: 'Barrel roll',
    summary: 'The camera spins a full turn around the lens',
    prompt:
      'a barrel roll: the camera moves forward and rolls a full 360 degrees around its lens axis, the horizon turns all the way round once at a steady speed and ends level',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'minimax/hailuo-3'],
    seconds: 5,
    trending: true,
    slug: 'barrel-roll-camera',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-barrel-roll-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-barrel-roll.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-barrel-roll.mp4',
      model: 'x-ai/grok-imagine-video-1.5-lite',
    },
    seo: {
      title: 'Barrel Roll Camera Move: Spin the Shot with AI',
      description:
        'Make a barrel roll from a prompt or a photo. The camera spins a full turn around the lens while it moves forward. A wild start for a music video.',
      steps: howTo(
        'Barrel roll',
        'Describe a scene with a clear horizon or a long corridor.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a barrel roll shot?',
          a: 'The camera rotates a full turn around the axis of the lens, so the horizon spins once. It feels like a stunt plane.',
        },
        {
          q: 'When should I use a barrel roll?',
          a: 'In music videos, action and dream scenes, and as a transition. Use it once per video.',
        },
      ],
    },
  },
  {
    id: 'handheld-drift',
    name: 'Handheld drift',
    summary: 'Small natural shake, the frame reacts to what happens',
    prompt:
      'handheld with small natural shake and drift, the operator breathes and shifts weight, and the frame reacts a little late to what happens, as if a person who was there filmed it',
    group: 'handheld',
    models: ['google/veo-3.1', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro'],
    seconds: 6,
    slug: 'handheld-camera-effect',
    seo: {
      title: 'Handheld Camera Effect: Add Real Shake with AI',
      description:
        'Make a clip look filmed by a real person. Handheld drift adds small natural shake and a frame that reacts to what happens, not a smooth computer move.',
      steps: howTo(
        'Handheld drift',
        'Describe a real moment, like a street, a party or a kitchen.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'How do I make AI video look handheld?',
          a: 'Pick Handheld drift in the Director. It asks the model for small shake, drift and late reactions, so the clip looks filmed on a phone or a light camera.',
        },
        {
          q: 'Why do AI videos look too smooth?',
          a: 'Models move the camera along perfect paths unless told otherwise. Real operators breathe, shift their weight and react late, and this move asks for that.',
        },
      ],
    },
  },
  {
    id: 'walk-back',
    name: 'Walk back',
    summary: 'The operator walks backward in front of the subject',
    prompt:
      'the operator walks backward in front of the subject, who walks toward the camera, uneven steps bob the frame up and down and the distance between them changes a little',
    group: 'handheld',
    models: ['google/veo-3.1', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro'],
    seconds: 6,
    slug: 'walk-and-talk-shot',
    seo: {
      title: 'Walk and Talk Shot: Lead Your Subject with AI',
      description:
        'Make a handheld walk and talk shot from a prompt. The camera walks backward in front of your subject, with the bob of real steps. Good for vlogs.',
      steps: howTo(
        'Walk back',
        'Describe a person who walks and talks to the camera.',
        'Run it with sound on and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a walk and talk shot?',
          a: 'People talk while they walk, and the camera moves backward in front of them. It keeps a talking scene moving.',
        },
        {
          q: 'How do I make it look like a real vlog?',
          a: 'Pick Walk back, describe a person who talks to the camera, and pick the Phone camera in the Director.',
        },
      ],
    },
  },
  {
    id: 'frame-block',
    name: 'Frame block',
    summary: 'A passer-by crosses close to the lens and blocks the view',
    prompt:
      'a passer-by crosses close to the lens and briefly blocks the frame, a dark out-of-focus shape fills most of the view for a moment, then the scene is clear again',
    group: 'special',
    models: ['google/veo-3.1', 'bytedance/seedance-2.5'],
    seconds: 5,
    slug: 'foreground-wipe-transition',
    seo: {
      title: 'Foreground Wipe: Block the Frame with a Passer-By',
      description:
        'Make a foreground wipe from a prompt. A person walks past close to the lens and blocks the view for a moment. Street footage does this, and it hides a cut.',
      steps: howTo(
        'Frame block',
        'Describe a busy place, like a market, a station or a street.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a foreground wipe?',
          a: 'Something passes close to the lens and fills the frame for a moment. Editors cut during that moment to hide the join.',
        },
        {
          q: 'Why add a frame block to an AI clip?',
          a: 'It makes a shot feel filmed in a real place with real people. Street and documentary footage has it all the time.',
        },
      ],
    },
  },
  {
    id: 'exposure-shift',
    name: 'Exposure shift',
    summary: 'The exposure overshoots and settles when the light changes',
    prompt:
      'the exposure overshoots and settles when the light changes, like stepping from a dark room outside, the frame goes too bright for a second and then the camera adjusts',
    group: 'special',
    models: ['google/veo-3.1', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro'],
    seconds: 5,
    slug: 'auto-exposure-effect',
    seo: {
      title: 'Auto Exposure Effect: Real Camera Light Shift',
      description:
        'Make the light in a clip shift like on a real camera. The exposure overshoots when the shot goes from dark to bright, then settles. Small, but it sells realism.',
      steps: howTo(
        'Exposure shift',
        'Describe a change of light, like a door that opens onto a sunny street.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is an exposure shift?',
          a: 'A real camera needs a moment to adjust when the light changes. The picture gets too bright or too dark, then corrects.',
        },
        {
          q: 'When should I use an exposure shift?',
          a: 'When the shot goes from inside to outside, when a light turns on, or when the sun comes out from behind a cloud.',
        },
      ],
    },
  },
  {
    id: 'focus-hunt',
    name: 'Focus hunt',
    summary: 'The autofocus searches back and forth before it locks',
    prompt:
      'the autofocus hunts back and forth, the picture blurs and sharpens twice at the wrong distance, then it locks onto the subject and stays sharp',
    group: 'special',
    models: ['google/veo-3.1', 'bytedance/seedance-2.5'],
    seconds: 5,
    slug: 'autofocus-hunting-effect',
    seo: {
      title: 'Autofocus Hunting Effect: Make Footage Feel Real',
      description:
        'Make the autofocus hunt in an AI clip. The picture blurs and sharpens before it locks onto the subject, like a phone or a camcorder in a hurry.',
      steps: howTo(
        'Focus hunt',
        'Describe a sudden moment someone films in a hurry.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is focus hunting?',
          a: 'An autofocus camera that cannot find the subject moves the focus back and forth. The picture pulses between blur and sharp before it locks.',
        },
        {
          q: 'Why add focus hunting on purpose?',
          a: 'It is a sign of a real camera in a real moment. Found footage, vlogs and fake security clips use it.',
        },
      ],
    },
  },
  {
    id: 'peek',
    name: 'Peek',
    summary: 'Filmed by a hidden observer, partly behind cover',
    prompt:
      'filmed by a hidden observer partly behind a shelf or a door frame, a dark out-of-focus edge covers one side of the frame and the camera leans out slowly, as if no one should see this',
    group: 'pov',
    models: ['google/veo-3.1', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro'],
    seconds: 6,
    slug: 'hidden-camera-shot',
    seo: {
      title: 'Hidden Camera Shot: Film from Behind Cover with AI',
      description:
        'Make a hidden observer shot from a prompt. The camera watches from behind a shelf or a door frame, so the viewer feels they see something secret.',
      steps: howTo(
        'Peek',
        'Describe what the hidden observer watches and what they hide behind.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a hidden observer shot?',
          a: 'The camera watches from behind something, with a dark edge in the frame. The viewer feels like a spy.',
        },
        {
          q: 'Which genres use a hidden observer shot?',
          a: 'Thrillers, horror, comedy and fake documentaries. It works well with a long lens.',
        },
      ],
    },
  },
  {
    id: 'truck-left',
    name: 'Truck left',
    summary: 'The camera slides sideways to the left',
    prompt:
      'the camera trucks smoothly sideways to the left at a steady walking speed, parallel to the subject, foreground objects pass faster than the background',
    group: 'track',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'truck-left-shot',
    seo: {
      title: 'Truck Shot: Slide the Camera Sideways with AI',
      description:
        'Make a truck shot from a prompt or a photo. The camera slides sideways past the subject and the foreground passes faster than the background.',
      steps: howTo(
        'Truck left',
        'Describe a subject with things in front of and behind it.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a truck shot?',
          a: 'The whole camera moves sideways, left or right, on a track or a slider. It is not a pan: the camera does not turn.',
        },
        {
          q: 'When should I use a truck shot?',
          a: 'To follow someone who walks across the frame, or to show depth with layers in front of and behind the subject.',
        },
      ],
    },
  },
  {
    id: 'truck-right',
    name: 'Truck right',
    summary: 'The camera slides sideways to the right',
    prompt:
      'the camera trucks smoothly sideways to the right at a steady walking speed, parallel to the subject, foreground objects pass faster than the background',
    group: 'track',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'truck-right-shot',
    seo: {
      title: 'Truck Right: A Sideways Camera Move Made with AI',
      description:
        'Make the camera slide to the right past your subject. A smooth truck right from a prompt or a photo, with real parallax between the layers of the scene.',
      steps: howTo(
        'Truck right',
        'Describe a subject with layers in front of and behind it.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is the difference between truck right and pan right?',
          a: 'A truck moves the whole camera to the right. A pan only turns the camera on its axis.',
        },
        {
          q: 'Can I combine a truck with other moves?',
          a: 'Yes. Pick up to three moves, for example Truck right and Rack focus.',
        },
      ],
    },
  },
  {
    id: 'double-dolly',
    name: 'Double dolly',
    summary: 'Subject and camera glide together',
    prompt:
      'a double dolly: the subject stands still on a moving platform and glides forward with the camera, so they float through the scene while the background moves past',
    group: 'track',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 6,
    slug: 'double-dolly-shot',
    seo: {
      title: 'Double Dolly Shot: The Floating Walk Effect with AI',
      description:
        'Make the floating double dolly shot from a prompt. The subject glides through the scene with the camera while the world slides past behind them.',
      steps: howTo(
        'Double dolly',
        'Describe one person who stands still and a place that moves past.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a double dolly shot?',
          a: 'The subject stands on a moving platform and the camera moves with them. They seem to float through the scene without walking.',
        },
        {
          q: 'Which films made the double dolly famous?',
          a: 'It is a classic of 1990s American cinema. In Looptake you get the look from one prompt, with no dolly track.',
        },
      ],
    },
  },
  {
    id: 'super-dolly-in',
    name: 'Super dolly in',
    summary: 'A very fast, long push toward the subject',
    prompt:
      'a super dolly in: the camera rushes forward very fast over a long distance, from a wide view to a tight close-up of the subject in about two seconds, then stops hard',
    group: 'push',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'google/veo-3.1'],
    seconds: 5,
    slug: 'super-dolly-in',
    seo: {
      title: 'Super Dolly In: A Fast Rush Toward the Subject with AI',
      description:
        'Make a super dolly in from a prompt or a photo. The camera rushes from a wide view to a tight close-up in two seconds, for intros, reveals and hooks.',
      steps: howTo(
        'Super dolly in',
        'Describe the subject the camera rushes toward.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a super dolly in?',
          a: 'A long, very fast move toward the subject. It starts wide and ends in a close-up, faster than a normal push in.',
        },
        {
          q: 'Is it good for a hook?',
          a: 'Yes. It grabs attention in the first second, so it works well at the start of a short video.',
        },
      ],
    },
  },
  {
    id: 'slider',
    name: 'Slider',
    summary: 'A short smooth slide past a detail',
    prompt:
      'a short slow slider move a few centimetres sideways past the subject, smooth and steady, with gentle parallax between the subject and the background',
    group: 'track',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'google/veo-3.1'],
    seconds: 5,
    slug: 'slider-shot',
    seo: {
      title: 'Slider Shot: Smooth Product B-Roll with AI',
      description:
        'Make a smooth slider shot from a prompt or a product photo. A short slow slide past the subject with gentle parallax, ready for b-roll and ads.',
      steps: howTo(
        'Slider',
        'Add a product photo as the first frame, or describe a detail.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a slider shot?',
          a: 'A short, slow sideways move on a small rail. It adds life and depth to a still subject such as a product.',
        },
        {
          q: 'How do I keep the product steady in a slider?',
          a: 'Name the product and its label in the prompt, run two video models side by side and keep the take with the sharpest label.',
        },
      ],
    },
  },
  {
    id: 'pedestal-up',
    name: 'Pedestal up',
    summary: 'The camera rises straight up',
    prompt:
      'a pedestal up: the camera rises straight up at a steady speed without tilting, the subject slides down in the frame and the space above is revealed',
    group: 'crane',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'pedestal-up-shot',
    seo: {
      title: 'Pedestal Up: Raise the Camera Straight Up with AI',
      description:
        'Make a pedestal up shot from a prompt or a photo. The camera rises straight up without tilting and shows what is above the subject.',
      steps: howTo(
        'Pedestal up',
        'Describe the subject and what sits above it.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a pedestal shot?',
          a: 'The camera moves straight up or down on its stand and keeps the same angle. A tilt turns the camera; a pedestal moves it.',
        },
        {
          q: 'How is a pedestal different from a crane?',
          a: 'A crane moves in an arc and can travel far. A pedestal goes straight up or down a short way.',
        },
      ],
    },
  },
  {
    id: 'pedestal-down',
    name: 'Pedestal down',
    summary: 'The camera lowers straight down',
    prompt:
      'a pedestal down: the camera lowers straight down at a steady speed without tilting, from above the subject to their eye level',
    group: 'crane',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'pedestal-down-shot',
    seo: {
      title: 'Pedestal Down: Lower the Camera Straight Down with AI',
      description:
        'Make a pedestal down shot from a prompt or a photo. The camera lowers straight down to the subject at eye level, without tilting, for a calm arrival.',
      steps: howTo(
        'Pedestal down',
        'Describe what the camera arrives at, at eye level.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'When do I use a pedestal down?',
          a: 'To arrive at a person or a product from above, calmly, without the drama of a crane.',
        },
        {
          q: 'Can I add a pedestal to a photo?',
          a: 'Yes. Add the photo as the first frame and pick Pedestal down in the Director.',
        },
      ],
    },
  },
  {
    id: 'pan-left',
    name: 'Pan left',
    summary: 'The camera turns to the left',
    prompt:
      'a smooth pan left: the camera turns on its axis to the left at a steady speed, the scene sweeps across the frame and the pan ends on a new subject',
    group: 'pan',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'pan-left-shot',
    seo: {
      title: 'Pan Shot: Turn the Camera Left with AI',
      description:
        'Make a smooth pan left from a prompt or a photo. The camera turns on its axis, the scene sweeps across the frame and the move ends on a new subject.',
      steps: howTo(
        'Pan left',
        'Describe where the pan starts and the subject it ends on.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a pan shot?',
          a: 'The camera turns left or right on a fixed point, like a head that turns. It shows a wide place or links two subjects.',
        },
        {
          q: 'How fast should a pan be?',
          a: 'Slow enough to read the scene. For a fast pan with blur, pick Whip pan.',
        },
      ],
    },
  },
  {
    id: 'pan-right',
    name: 'Pan right',
    summary: 'The camera turns to the right',
    prompt:
      'a smooth pan right: the camera turns on its axis to the right at a steady speed, the scene sweeps across the frame and the pan ends on a new subject',
    group: 'pan',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'pan-right-shot',
    seo: {
      title: 'Pan Right: A Smooth Panning Shot Made with AI',
      description:
        'Make a smooth pan right from a prompt or a photo. The camera turns on its axis at a steady speed and the move ends on the subject you describe.',
      steps: howTo(
        'Pan right',
        'Describe the place the pan crosses and where it stops.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'Why pan right?',
          a: 'In left-to-right languages a pan right feels like reading forward. It suits journeys and reveals.',
        },
        {
          q: 'Can a pan follow a moving subject?',
          a: 'Yes. Describe the subject walking to the right and the pan follows it.',
        },
      ],
    },
  },
  {
    id: 'tilt-down',
    name: 'Tilt down',
    summary: 'The camera tilts down to the subject',
    prompt:
      'the camera tilts down smoothly from the sky or the top of a building to the subject below, at a steady speed, and settles on them',
    group: 'pan',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'tilt-down-shot',
    seo: {
      title: 'Tilt Down Shot: Reveal the Subject from Above with AI',
      description:
        'Make a tilt down shot from a prompt or a photo. The camera starts on the sky or a building top and tilts down to settle on the subject below.',
      steps: howTo(
        'Tilt down',
        'Describe what is above and the subject below.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a tilt shot?',
          a: 'The camera turns up or down on a fixed point, like a head that nods. A tilt down often starts on the sky and lands on a person.',
        },
        {
          q: 'What is the difference between tilt and pedestal?',
          a: 'A tilt turns the camera. A pedestal moves the whole camera straight up or down.',
        },
      ],
    },
  },
  {
    id: 'crane-over-head',
    name: 'Crane over the head',
    summary: 'The camera rises up and over the subject',
    prompt:
      'the camera cranes up from behind the subject and passes over their head, tilting down as it goes, and ends looking straight down at the scene ahead of them',
    group: 'crane',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 6,
    slug: 'crane-over-head-shot',
    seo: {
      title: 'Crane Over the Head: A Big Overhead Move with AI',
      description:
        'Make the camera rise up and over your subject and end looking straight down at the scene. A big crane move from a prompt or a photo, no crane needed.',
      steps: howTo(
        'Crane over the head',
        'Describe the subject from behind and the scene in front of them.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What does a crane over the head show?',
          a: 'It starts on the subject and ends on what they face, from above. It links a person to the place they enter.',
        },
        {
          q: 'How do I keep the subject steady?',
          a: 'Keep the subject small and centred, then run two video models side by side and keep the steadiest pass.',
        },
      ],
    },
  },
  {
    id: 'lazy-susan',
    name: 'Turntable',
    summary: 'The subject turns on a turntable',
    prompt:
      'the subject turns slowly on a turntable, a full smooth rotation in front of a still camera, the light stays fixed so highlights glide across the surface',
    group: 'orbit',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'minimax/hailuo-3'],
    seconds: 5,
    slug: 'turntable-product-video',
    seo: {
      title: 'Turntable Product Video: 360 Spin from a Photo with AI',
      description:
        'Turn one product photo into a turntable video. The product spins slowly in front of a still camera while the light glides across it. Made for shops.',
      steps: howTo(
        'Turntable',
        'Add a product photo on a plain background as the first frame.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'How do I make a 360 product video without a turntable?',
          a: 'Add one product photo as the first frame and pick Turntable. The model spins it for you.',
        },
        {
          q: 'Will the back of the product look right?',
          a: 'The model guesses the sides it cannot see. Add a second photo of the back as a reference for the best result.',
        },
      ],
    },
  },
  {
    id: 'orbit-360',
    name: '360 orbit',
    summary: 'A full circle around the subject',
    prompt:
      'a full 360 degree orbit around the subject at an even speed, the camera keeps the subject in the centre while the whole place turns behind them',
    group: 'orbit',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 8,
    slug: '360-orbit-shot',
    seo: {
      title: '360 Orbit Shot: A Full Circle Around Your Subject',
      description:
        'Make a full 360 orbit from a prompt or a photo. The camera circles all the way round your subject while the place turns behind them. No rig needed.',
      steps: howTo(
        '360 orbit',
        'Describe one subject who stays in place in an open space.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'How is a 360 orbit different from an orbit?',
          a: 'An orbit goes about half way round. A 360 orbit goes all the way round and needs a longer clip.',
        },
        {
          q: 'How long should a 360 orbit be?',
          a: 'About 8 seconds, so the move stays smooth.',
        },
      ],
    },
  },
  {
    id: 'drone-orbit',
    name: 'Drone orbit',
    summary: 'A high circle around a landmark',
    prompt:
      'a drone orbit: the camera circles high around the subject at a steady speed, looking down at a slight angle, the landscape turns slowly below',
    group: 'aerial',
    models: ['bytedance/seedance-2.5', 'google/veo-3.1', 'kwaivgi/kling-v3.0-pro'],
    seconds: 8,
    slug: 'drone-orbit-shot',
    seo: {
      title: 'Drone Orbit Shot: Circle a Landmark from the Air with AI',
      description:
        'Make a drone orbit from a prompt or a photo. The camera circles high around a landmark, a house or a car while the land turns slowly below.',
      steps: howTo(
        'Drone orbit',
        'Describe the landmark and the land around it.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'Do I need a drone to make a drone orbit?',
          a: 'No. Describe the place and pick Drone orbit. The model makes the aerial move.',
        },
        {
          q: 'What subjects look best in a drone orbit?',
          a: 'Something tall or alone in open space: a lighthouse, a car on a road, a house on a cliff.',
        },
      ],
    },
  },
  {
    id: 'helicopter-shot',
    name: 'Helicopter shot',
    summary: 'A fast, high flyover',
    prompt:
      'a helicopter shot: the camera flies fast and high over the landscape toward the subject, banking slightly, with a long view to the horizon',
    group: 'aerial',
    models: ['bytedance/seedance-2.5', 'google/veo-3.1', 'kwaivgi/kling-v3.0-pro'],
    seconds: 6,
    slug: 'helicopter-shot',
    seo: {
      title: 'Helicopter Shot: A Fast Aerial Flyover Made with AI',
      description:
        'Make an epic helicopter shot from a prompt. The camera flies fast and high over mountains, cities or the sea toward the subject, banking as it goes.',
      steps: howTo(
        'Helicopter shot',
        'Describe the landscape and the subject at the end of the flight.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a helicopter shot?',
          a: 'A high, fast aerial shot that covers a lot of ground. It shows scale at the start of a film or a scene.',
        },
        {
          q: 'Is it the same as a drone shot?',
          a: 'It is higher and faster than most drone shots, with a wider view and a banking turn.',
        },
      ],
    },
  },
  {
    id: 'car-chase',
    name: 'Car chase',
    summary: 'A low fast shot beside a speeding car',
    prompt:
      'a low fast tracking shot beside a speeding car, the camera rides close to the road at the same speed, the road blurs and the car stays sharp in the frame',
    group: 'track',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'google/veo-3.1'],
    seconds: 5,
    slug: 'car-chase-shot',
    seo: {
      title: 'Car Chase Shot: Fast Tracking Beside a Car with AI',
      description:
        'Make a car chase shot from a prompt or a photo of a car. The camera rides low beside the car at full speed while the road blurs below.',
      steps: howTo(
        'Car chase',
        'Describe the car, the road and the speed.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'How do I keep the car the same in every frame?',
          a: 'Add a photo of the car as the first frame or a reference. The model keeps its shape and colour.',
        },
        {
          q: 'How do I get fast cars right?',
          a: 'Ask for one car and one direction of travel. Run two video models with sound on and keep the take with clean motion and engine noise.',
        },
      ],
    },
  },
  {
    id: 'head-tracking',
    name: 'Head tracking',
    summary: 'The camera locks onto the face',
    prompt:
      'the camera is locked onto the subject’s face and moves with every turn and step of the head, so the face stays still in the frame while the world moves around it',
    group: 'handheld',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'head-tracking-shot',
    seo: {
      title: 'Head Tracking Shot: Lock the Camera on a Face with AI',
      description:
        'Make a head tracking shot from a prompt or a photo. The face stays fixed in the frame while the world moves around it, for drama and music videos.',
      steps: howTo(
        'Head tracking',
        'Describe a person who walks, turns or runs.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a head tracking shot?',
          a: 'The camera follows the head so closely that the face stays still in the frame. Everything around it moves.',
        },
        {
          q: 'Is head tracking the same as a snorricam?',
          a: 'Close. A snorricam is fixed to the body and also moves with the shoulders. Head tracking follows only the face.',
        },
      ],
    },
  },
  {
    id: 'object-pov',
    name: 'Object POV',
    summary: 'The view from inside an object',
    prompt:
      'the camera sees from inside an object, such as a fridge, an oven or a mailbox, the door opens and the person outside looks in at the lens',
    group: 'pov',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'object-pov-shot',
    seo: {
      title: 'Object POV Shot: See from Inside a Fridge or an Oven',
      description:
        'Make an object POV shot from a prompt. The camera sits inside a fridge, an oven or a bag and looks out at the person who opens it. Fun for ads.',
      steps: howTo(
        'Object POV',
        'Describe the object the camera is inside and the person who opens it.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is an object POV shot?',
          a: 'The point of view of a thing, not a person: the inside of a fridge, a washing machine or a mailbox.',
        },
        {
          q: 'Where do object POV shots work?',
          a: 'In ads, comedy and food videos. They make an everyday action look new.',
        },
      ],
    },
  },
  {
    id: 'pov-walk',
    name: 'POV walk',
    summary: 'First person, as if you walk there',
    prompt:
      'a first-person point of view: the camera is the viewer’s eyes, walking forward with a slight natural bob, hands sometimes enter the bottom of the frame',
    group: 'pov',
    models: ['bytedance/seedance-2.5', 'google/veo-3.1', 'kwaivgi/kling-v3.0-pro'],
    seconds: 6,
    slug: 'pov-walk-video',
    seo: {
      title: 'POV Video: First-Person Walk Made with AI',
      description:
        'Make a first-person POV video from a prompt. The camera is your eyes as you walk through a place, with a natural step bob and your hands in the frame.',
      steps: howTo(
        'POV walk',
        'Describe the place and where the walk goes.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a POV video?',
          a: 'A clip seen through the eyes of a person. The viewer feels they are there.',
        },
        {
          q: 'Which POV formats go viral?',
          a: 'History POVs, travel walks and "POV: you are..." comedy. Pair it with a short caption.',
        },
      ],
    },
  },
  {
    id: 'shaky-cam',
    name: 'Shaky cam',
    summary: 'Rough, nervous handheld',
    prompt:
      'a rough shaky handheld camera, the frame jolts and twists with fast nervous movement as if the operator runs or panics',
    group: 'handheld',
    models: ['google/veo-3.1', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro'],
    seconds: 5,
    slug: 'shaky-cam-effect',
    seo: {
      title: 'Shaky Cam Effect: Rough Handheld Footage with AI',
      description:
        'Make shaky cam footage from a prompt or a photo. The frame jolts and twists as if the camera operator runs, for chases, horror and found footage.',
      steps: howTo(
        'Shaky cam',
        'Describe the action and why the camera shakes.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'How do I make a video look handheld?',
          a: 'Pick Shaky cam for a rough look, or Handheld drift for a calm one.',
        },
        {
          q: 'Does shaky cam work for found footage?',
          a: 'Yes. Add a camera body such as Phone or Bodycam in the Director for a real look.',
        },
      ],
    },
  },
  {
    id: 'low-shutter',
    name: 'Low shutter',
    summary: 'Motion smears into light trails',
    prompt:
      'a slow shutter look: moving people and lights smear into soft motion trails while the still parts of the frame stay sharp',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'minimax/hailuo-3'],
    seconds: 5,
    slug: 'low-shutter-effect',
    seo: {
      title: 'Low Shutter Effect: Dreamy Motion Blur with AI',
      description:
        'Make the low shutter effect from a prompt. Moving people and lights smear into trails while still parts stay sharp. Good for clubs, cities and dance.',
      steps: howTo(
        'Low shutter',
        'Describe a scene with movement and lights.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a low shutter effect?',
          a: 'A slow shutter speed lets moving things blur into trails. It gives a dreamy or drunk feeling.',
        },
        {
          q: 'Where does it look best?',
          a: 'At night with lights: clubs, traffic, crowds and dancers.',
        },
      ],
    },
  },
  {
    id: 'timelapse',
    name: 'Timelapse',
    summary: 'Hours pass in seconds',
    prompt:
      'a timelapse from a fixed camera: clouds race across the sky, shadows sweep over the ground and people blur past as hours pass in a few seconds',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'google/veo-3.1', 'minimax/hailuo-3'],
    seconds: 6,
    slug: 'timelapse-video',
    seo: {
      title: 'Timelapse Video: Make Hours Pass in Seconds with AI',
      description:
        'Make a timelapse from a prompt or a photo. Clouds race, shadows sweep and day turns to night in a few seconds, from a camera that stays still.',
      steps: howTo(
        'Timelapse',
        'Describe the place and the time that passes, such as day to night.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'Can AI make a timelapse from one photo?',
          a: 'Yes. Add the photo as the first frame and pick Timelapse. Describe what changes, such as sunset to night.',
        },
        {
          q: 'What is the difference between a timelapse and a hyperlapse?',
          a: 'In a timelapse the camera stays still. In a hyperlapse it moves through the place.',
        },
      ],
    },
  },
  {
    id: 'slow-zoom-in',
    name: 'Slow zoom in',
    summary: 'A slow creeping zoom',
    prompt:
      'a very slow creeping zoom in toward the subject over the whole clip, so slow that the viewer feels it more than they see it',
    group: 'zoom',
    models: ['bytedance/seedance-2.5', 'google/veo-3.1', 'kwaivgi/kling-v3.0-pro'],
    seconds: 8,
    slug: 'slow-zoom-in',
    seo: {
      title: 'Slow Zoom In: Build Tension with a Creeping Zoom',
      description:
        'Make a slow creeping zoom from a prompt or a photo. The frame closes in on the subject so slowly that tension builds. Good for drama and reveals.',
      steps: howTo(
        'Slow zoom in',
        'Describe the subject the zoom closes in on.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'Why use a slow zoom?',
          a: 'It builds tension and points the viewer at one detail without a cut.',
        },
        {
          q: 'How long should a slow zoom be?',
          a: 'Eight seconds or more. A short clip makes the zoom feel fast.',
        },
      ],
    },
  },
  {
    id: 'yoyo-zoom',
    name: 'Yoyo zoom',
    summary: 'Zoom in and back out on the beat',
    prompt:
      'a yoyo zoom: the lens zooms in fast on the subject, then straight back out, then in again, in time with a strong beat',
    group: 'zoom',
    models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'x-ai/grok-imagine-video-1.5'],
    seconds: 5,
    slug: 'yoyo-zoom-effect',
    seo: {
      title: 'Yoyo Zoom Effect: Zoom In and Out on the Beat with AI',
      description:
        'Make the yoyo zoom effect from a photo or a prompt. The lens zooms in and back out on the beat. A fun hook for music edits, memes and dances.',
      steps: howTo(
        'Yoyo zoom',
        'Describe the subject and the beat it moves to.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a yoyo zoom?',
          a: 'A fast zoom in and out, again and again, often on the beat of a song.',
        },
        {
          q: 'Where does a yoyo zoom work?',
          a: 'In music edits, dance clips and memes. Keep the clip short.',
        },
      ],
    },
  },
  {
    id: 'zoom-out-reveal',
    name: 'Zoom out reveal',
    summary: 'A close detail opens to the whole scene',
    prompt:
      'the camera starts on a tight close-up of a small detail and zooms out steadily to reveal the whole surprising scene around it',
    group: 'zoom',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 6,
    slug: 'zoom-out-reveal',
    seo: {
      title: 'Zoom Out Reveal: From a Detail to the Whole Scene',
      description:
        'Make a zoom out reveal from a prompt. Start on a tiny detail and pull out to show the surprising scene around it. A strong hook for short videos.',
      steps: howTo(
        'Zoom out reveal',
        'Describe the small detail and the big scene around it.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'How do I make a good reveal?',
          a: 'Start on a detail that looks normal and end on a scene that changes its meaning.',
        },
        {
          q: 'How is it different from Earth zoom out?',
          a: 'Zoom out reveal ends on the scene. Earth zoom out keeps going up to space.',
        },
      ],
    },
  },
  {
    id: 'glam',
    name: 'Glam',
    summary: 'Slow, glossy beauty motion',
    prompt:
      'a glamour beauty shot: slow motion, hair moves in a soft breeze, the camera glides slowly around the face with glossy light and sparkle',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'google/veo-3.1'],
    seconds: 5,
    slug: 'glam-shot',
    seo: {
      title: 'Glam Shot: Slow-Motion Beauty Video with AI',
      description:
        'Make a glam beauty shot from a portrait photo. Slow motion, hair in a soft breeze and glossy light as the camera glides around the face.',
      steps: howTo(
        'Glam',
        'Add a portrait as the first frame.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'What is a glam shot?',
          a: 'A slow, polished beauty shot of a face or a product, like in perfume and make-up ads.',
        },
        {
          q: 'Which light suits a glam shot?',
          a: 'Pick Studio softbox or Golden hour in the Director for clean, flattering skin.',
        },
      ],
    },
  },
  {
    id: 'static-shot',
    name: 'Static shot',
    summary: 'The camera does not move',
    prompt: 'a locked-off static camera on a tripod, the frame does not move at all, only the subject moves',
    group: 'special',
    models: ['bytedance/seedance-2.5', 'google/veo-3.1', 'kwaivgi/kling-v3.0-pro'],
    seconds: 5,
    slug: 'static-shot',
    seo: {
      title: 'Static Shot: A Locked-Off Camera for AI Video',
      description:
        'Make a static shot from a prompt or a photo. The camera stays locked off on a tripod and only the subject moves. Good for comedy and dialogue.',
      steps: howTo(
        'Static shot',
        'Describe the subject and what they do in the frame.',
        'Run it on two video models in the Lab and keep the best take.',
      ),
      faq: [
        {
          q: 'Why pick a static shot?',
          a: 'It keeps the viewer on the action and the acting. It is the base of most comedy and dialogue.',
        },
        {
          q: 'My AI video keeps moving the camera. What can I do?',
          a: 'Pick Static shot. The prompt then tells the model to keep the frame still.',
        },
      ],
    },
  },
];
