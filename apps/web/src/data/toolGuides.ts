/**
 * "How it works" for each tool: a title, one line, and three steps, each with media from the
 * showcase and a small animation that shows the step happening.
 */
import type { ToolId } from './appTools';
import { TOOL_LOOPS } from './showcase';

const CDN = 'https://cdn.looptake.com/media/showcase';
const poster = (slug: string) => `${CDN}/${slug}-360.jpg`;
const preview = (slug: string) => `${CDN}/${slug}-360.mp4`;
const still = (name: string) => `${CDN}/img/${name}-512.jpg`;

/** A tool's own loop, made from real runs of that tool. */
function loop(id: string): GuideArt {
  const found = TOOL_LOOPS[id];
  if (!found) throw new Error(`toolGuides: no tool loop "${id}" in showcase.ts`);
  return { kind: 'clip', poster: found.thumb, preview: found.preview };
}

/** What a step's picture shows, over its poster. */
export type GuideArt =
  | { readonly kind: 'clip'; readonly poster: string; readonly preview: string; readonly caption?: string }
  | { readonly kind: 'still'; readonly src: string; readonly badge?: string }
  | { readonly kind: 'typing'; readonly text: string; readonly poster?: string }
  | { readonly kind: 'wave'; readonly poster?: string; readonly label: string }
  | { readonly kind: 'chips'; readonly items: readonly string[]; readonly poster?: string }
  | { readonly kind: 'grid'; readonly items: readonly { readonly src: string; readonly label: string; readonly video?: string }[] }
  | { readonly kind: 'wipe'; readonly before: string; readonly after: string; readonly labels: readonly [string, string] }
  | { readonly kind: 'player'; readonly label: string; readonly bars?: 'eq' | 'wave' };

export interface GuideStep {
  readonly title: string;
  readonly line: string;
  readonly art: GuideArt;
}

export interface Guide {
  readonly title: string;
  readonly line: string;
  readonly steps: readonly [GuideStep, GuideStep, GuideStep];
}

const PENGUINS = [
  { src: poster('penguin-seedance'), video: preview('penguin-seedance'), label: 'Seedance 2.5' },
  { src: poster('penguin-kling'), video: preview('penguin-kling'), label: 'Kling 3.0' },
  { src: poster('penguin-wan'), video: preview('penguin-wan'), label: 'Wan 3.0' },
  { src: poster('penguin-hailuo'), video: preview('penguin-hailuo'), label: 'Hailuo 3 Max' },
];

export const GUIDES: Record<ToolId, Guide> = {
  lab: {
    title: 'Compare models on one prompt',
    line: 'Write it once, run it on up to six models, and keep the take you like.',
    steps: [
      { title: 'Write the shot', line: 'The Brief plans steps and a post, then reads the results. Or fill the Director.', art: { kind: 'typing', text: 'A penguin sleds down a snowy hill, phone footage', poster: poster('penguin-seedance') } },
      { title: 'Run up to six models', line: 'Every price shows before you press Run.', art: { kind: 'grid', items: PENGUINS } },
      { title: 'Finish the keeper', line: 'Draft cheap, then finish the take at full quality.', art: { kind: 'wipe', before: poster('bulldog-draft'), after: poster('bulldog-final'), labels: ['Draft', 'Final'] } },
    ],
  },
  image: {
    title: 'Make an image',
    line: 'One prompt on several image models, side by side.',
    steps: [
      { title: 'Write the idea', line: 'A sentence is enough. Add a Look for a style.', art: { kind: 'typing', text: 'A ballerina on a garbage truck at dawn, 35mm flash', poster: still('look-35mm-film') } },
      { title: 'Compare models', line: 'Pick up to six. Each shows its price.', art: { kind: 'grid', items: [
        { src: still('cmp-nanobanana'), label: 'Nano Banana 2.1' },
        { src: still('cmp-seedream'), label: 'Seedream 5.0 Pro' },
        { src: still('cmp-flux3'), label: 'FLUX 3' },
        { src: still('cmp-qwen'), label: 'Qwen Image 3 Pro' },
      ] } },
      { title: 'Keep the best', line: 'Download it, or use it as a start frame.', art: loop('image') },
    ],
  },
  video: {
    title: 'Make a video',
    line: 'Text or a start frame to a clip, on any video model.',
    steps: [
      { title: 'Describe the shot', line: 'Subject, place, camera and sound.', art: { kind: 'typing', text: 'Grandma DJs a warehouse rave and drops the bass', poster: poster('grandma-dj') } },
      { title: 'Compare models', line: 'Same prompt, up to six models at once.', art: { kind: 'grid', items: PENGUINS } },
      { title: 'Keep the take', line: 'Draft at the cheapest tier. Finish the keeper.', art: loop('video') },
    ],
  },
  speech: {
    title: 'Give a script a voice',
    line: 'Text to speech on every voice model, with delivery notes.',
    steps: [
      { title: 'Write the script', line: 'Add how to say it: warm, fast, whispered.', art: { kind: 'typing', text: 'Two weeks with this serum and my skin has never looked better.' } },
      { title: 'Pick a voice', line: 'A stock voice, or clone one from a clean recording.', art: { kind: 'chips', items: ['Warm', 'Bright', 'Narrator', 'Your voice'], poster: poster('ugc-serum') } },
      { title: 'Get the audio', line: 'Compare takes, then download the mp3.', art: { kind: 'player', label: 'serum-take-2.mp3', bars: 'wave' } },
    ],
  },
  voice: {
    title: 'Change a voice',
    line: 'Your recording, the same words, a new voice.',
    steps: [
      { title: 'Add a recording', line: 'An audio file or a video with speech.', art: { kind: 'wave', poster: poster('knight-drive-thru'), label: 'drive-thru.mp4' } },
      { title: 'Pick the new voice', line: 'A stock voice or a cloned one.', art: { kind: 'chips', items: ['Deep', 'Bright', 'Raspy', 'Cloned'] } },
      { title: 'Get the new take', line: 'Audio, or the video with its voice replaced.', art: loop('voice') },
    ],
  },
  music: {
    title: 'Make music',
    line: 'Describe a track and get it back, ready for a clip.',
    steps: [
      { title: 'Describe the track', line: 'Genre, mood and instruments.', art: { kind: 'typing', text: 'Warm lo-fi beat, dusty Rhodes, vinyl crackle' } },
      { title: 'Set the shape', line: 'Style, BPM, key and length.', art: { kind: 'chips', items: ['Lo-fi', '84 BPM', 'F minor', '30 s'] } },
      { title: 'Get the track', line: 'Play it, download it, put it under a clip.', art: { kind: 'player', label: 'lofi-84bpm.mp3', bars: 'eq' } },
    ],
  },
  lipsync: {
    title: 'Make a face speak',
    line: 'A photo and a voice track become a talking clip.',
    steps: [
      { title: 'Add a face', line: 'A photo of one face, or a clip to re-sync.', art: { kind: 'still', src: poster('lipsync-photo') } },
      { title: 'Add the audio', line: 'Upload speech or make it with Speech.', art: { kind: 'wave', poster: poster('lipsync-photo'), label: '0:06' } },
      { title: 'Get the clip', line: 'The lips follow every word.', art: loop('lipsync') },
    ],
  },
  dub: {
    title: 'Swap the language of a clip',
    line: 'Each speaker keeps their voice in the new language.',
    steps: [
      { title: 'Add a video', line: 'A clip with speech.', art: { kind: 'still', src: poster('street-interview-bottle'), badge: 'EN' } },
      { title: 'Pick the languages', line: 'One take per language.', art: { kind: 'chips', items: ['Español', '日本語', '한국어', 'Deutsch', 'Português'], poster: poster('street-interview-bottle') } },
      { title: 'Get the dubbed clip', line: 'The original sound stays under the new voice.', art: loop('dub') },
    ],
  },
  caption: {
    title: 'Caption a clip',
    line: 'Word-timed captions burned into your video.',
    steps: [
      { title: 'Add a video', line: 'A clip with speech.', art: { kind: 'still', src: poster('seagull-interview') } },
      { title: 'Pick a style', line: 'Fix any word, then pick a caption style.', art: { kind: 'chips', items: ['Bold pop', 'Karaoke', 'Clean', 'Outline'], poster: poster('seagull-interview') } },
      { title: 'Get the clip', line: 'Captions land on the beat of each word.', art: loop('caption') },
    ],
  },
  remix: {
    title: 'Remix a clip',
    line: 'Swap the subject or the look. The camera and timing stay.',
    steps: [
      { title: 'Add the clip', line: 'Any video up to the model’s length.', art: { kind: 'clip', poster: poster('raccoon-barista'), preview: preview('raccoon-barista') } },
      { title: 'Say what changes', line: 'One instruction. Attach a reference if you have one.', art: { kind: 'typing', text: 'Replace the raccoon with a red panda in the same apron', poster: poster('raccoon-barista') } },
      { title: 'Get the remix', line: 'Same camera and timing, a new subject.', art: loop('remix') },
    ],
  },
  faceswap: {
    title: 'Swap a face',
    line: 'Put a new face on the person in a clip. The moves and the timing stay.',
    steps: [
      { title: 'Add the clip', line: 'One person, face in view.', art: { kind: 'clip', poster: poster('grandpa-kickflip'), preview: preview('grandpa-kickflip') } },
      { title: 'Add the face', line: 'A clear photo of the new face.', art: { kind: 'still', src: still('sheet-character'), badge: 'New face' } },
      { title: 'Get the clip', line: 'The new face, in the same shot.', art: { kind: 'wipe', before: poster('grandpa-kickflip'), after: still('sheet-character'), labels: ['Clip', 'Face'] } },
    ],
  },
  influencer: {
    title: 'Make an influencer',
    line: 'One face that stays the same in every post.',
    steps: [
      { title: 'Design the face', line: 'Describe them, or start from a photo.', art: { kind: 'still', src: still('sheet-character') } },
      { title: 'Get a character sheet', line: 'Front, side and expressions, ready to reuse.', art: { kind: 'chips', items: ['Front', 'Profile', 'Smile', 'Surprised'], poster: still('sheet-character') } },
      { title: 'Put them in a clip', line: 'They read your script to camera.', art: loop('influencer') },
    ],
  },
  resync: {
    title: 'Re-sync lips to new audio',
    line: 'One frame of your clip is animated to the new audio.',
    steps: [
      { title: 'Add a clip', line: 'One face in view.', art: { kind: 'still', src: poster('street-interview-bottle'), badge: 'Clip' } },
      { title: 'Add new audio', line: 'A file, a speech take or a script.', art: { kind: 'wave', poster: poster('street-interview-bottle'), label: '0:08' } },
      { title: 'Get the clip', line: 'The head, face and hands move. A held product can lose detail. The background is that frame.', art: loop('lipsync') },
    ],
  },
  product: {
    title: 'Make a product avatar',
    line: 'A photo of a person with your product, then the photo speaks.',
    steps: [
      { title: 'Add a face and a product', line: 'A portrait or saved character, and a product picture.', art: { kind: 'grid', items: [
        { src: still('sheet-character'), label: 'Portrait' },
        { src: poster('perfume-splash'), label: 'Product' },
      ] } },
      { title: 'Approve the photo', line: 'Run again until one looks right.', art: { kind: 'still', src: poster('ugc-serum'), badge: 'Approved' } },
      { title: 'Make it talk', line: 'A script or your recording. Small text on the product may blur.', art: loop('lipsync') },
    ],
  },
  upscale: {
    title: 'Upscale a clip',
    line: 'Raise the resolution and sharpen the detail.',
    steps: [
      { title: 'Add a clip', line: 'A take from the Lab or your own file.', art: { kind: 'still', src: poster('bulldog-draft'), badge: 'Draft' } },
      { title: 'Pick a mode', line: 'Precise keeps every detail. Creative adds texture.', art: { kind: 'chips', items: ['Precise', 'Creative'], poster: poster('bulldog-draft') } },
      { title: 'Get it sharp', line: 'Larger frames, cleaner edges.', art: loop('upscale') },
    ],
  },
  trim: {
    title: 'Trim a clip',
    line: 'Keep the part you want. Free.',
    steps: [
      { title: 'Add a clip', line: 'Up to 5 minutes.', art: { kind: 'clip', poster: poster('raccoon-barista'), preview: preview('raccoon-barista') } },
      { title: 'Set the cut', line: 'A start and an end, to the hundredth of a second.', art: { kind: 'chips', items: ['0:01.50', '0:06.20'], poster: poster('raccoon-barista') } },
      { title: 'Get the clip', line: 'The cut, with its sound.', art: { kind: 'still', src: poster('raccoon-barista'), badge: '4.7 s' } },
    ],
  },
  reframe: {
    title: 'Reframe a clip',
    line: 'Put a clip in another frame. Free.',
    steps: [
      { title: 'Add a clip', line: 'Any shape, up to 5 minutes.', art: { kind: 'clip', poster: poster('cat-grwm'), preview: preview('cat-grwm') } },
      { title: 'Pick the frame', line: 'Crop to it, or fit the clip over a blurred fill.', art: { kind: 'chips', items: ['9:16', '1:1', '4:5', '16:9'], poster: poster('cat-grwm') } },
      { title: 'Get the clip', line: 'The same clip in the new frame.', art: { kind: 'still', src: poster('cat-grwm'), badge: '9:16' } },
    ],
  },
  sound: {
    title: 'Take the sound out',
    line: 'The sound as an MP3, or the clip with none. Free.',
    steps: [
      { title: 'Add a clip', line: 'A clip with sound.', art: { kind: 'still', src: poster('street-interview-bottle') } },
      { title: 'Pick what you want', line: 'The sound alone, or the picture alone.', art: { kind: 'chips', items: ['Extract MP3', 'Remove sound'], poster: poster('street-interview-bottle') } },
      { title: 'Get the file', line: 'An MP3 or a silent clip.', art: { kind: 'player', label: 'sound.mp3', bars: 'wave' } },
    ],
  },
  speed: {
    title: 'Change the speed',
    line: 'Half speed to double. Voices keep their pitch. Free.',
    steps: [
      { title: 'Add a clip', line: 'Up to 5 minutes.', art: { kind: 'clip', poster: poster('grandpa-kickflip'), preview: preview('grandpa-kickflip') } },
      { title: 'Pick a speed', line: 'From 0.5x to 2x.', art: { kind: 'chips', items: ['0.5x', '0.75x', '1.5x', '2x'], poster: poster('grandpa-kickflip') } },
      { title: 'Get the clip', line: 'Faster or slower, the sound at its own pitch.', art: { kind: 'still', src: poster('grandpa-kickflip'), badge: '2x' } },
    ],
  },
  grade: {
    title: 'Give a clip a colour look',
    line: 'Nine colour presets. Free.',
    steps: [
      { title: 'Add a clip', line: 'Up to 5 minutes.', art: { kind: 'clip', poster: poster('doorbell-bear'), preview: preview('doorbell-bear') } },
      { title: 'Pick a look', line: 'Film takes the AI sheen off. Or warm, cool, mono, noir, faded, high contrast, vivid or VHS.', art: { kind: 'chips', items: ['Film', 'Warm', 'Noir', 'VHS'], poster: poster('doorbell-bear') } },
      { title: 'Get the clip', line: 'The look on every frame, the sound kept.', art: { kind: 'still', src: poster('doorbell-bear'), badge: 'Warm' } },
    ],
  },
  join: {
    title: 'Join clips',
    line: 'Up to ten clips in one, cut on the beat of a track. Free.',
    steps: [
      { title: 'Add the clips', line: 'In the order they play, 5 minutes together at most.', art: { kind: 'grid', items: [{ src: poster('penguin-kling'), label: '1' }, { src: poster('penguin-wan'), label: '2' }, { src: poster('penguin-seedance'), label: '3' }] } },
      { title: 'Add a track', line: 'Music or a voice, mixed under. Cut on the beat is on.', art: { kind: 'player', label: 'track.mp3', bars: 'eq' } },
      { title: 'Get one clip', line: 'Every cut on a beat, in one frame size.', art: loop('video') },
    ],
  },
  cutout: {
    title: 'Remove a background',
    line: 'The subject on a transparent PNG.',
    steps: [
      { title: 'Add a picture', line: 'One subject, in focus.', art: { kind: 'still', src: still('sheet-character') } },
      { title: 'Pick a model', line: 'The default is the cheapest that makes a transparent background.', art: { kind: 'chips', items: ['Transparent', 'PNG'], poster: still('sheet-character') } },
      { title: 'Get the PNG', line: 'The subject alone. Put it on any background.', art: { kind: 'still', src: still('sheet-character'), badge: 'PNG' } },
    ],
  },
  relight: {
    title: 'Relight a photo',
    line: 'New light, the same subject and frame.',
    steps: [
      { title: 'Add a picture', line: 'A photo or a take from the Lab.', art: { kind: 'still', src: still('cmp-nanobanana') } },
      { title: 'Pick the light', line: 'A preset, or the light in your words.', art: { kind: 'chips', items: ['Golden hour', 'Studio softbox', 'Neon', 'Overcast', 'Candle'], poster: still('cmp-nanobanana') } },
      { title: 'Get the photo', line: 'The light and shadows change. The rest stays.', art: { kind: 'still', src: still('cmp-nanobanana'), badge: 'Golden hour' } },
    ],
  },
  expand: {
    title: 'Expand a photo',
    line: 'Extend a picture to a new frame.',
    steps: [
      { title: 'Add a picture', line: 'A photo or a take from the Lab.', art: { kind: 'still', src: still('cmp-seedream') } },
      { title: 'Pick the frame', line: 'The model fills the new area to match.', art: { kind: 'chips', items: ['9:16', '4:5', '1:1', '16:9'], poster: still('cmp-seedream') } },
      { title: 'Get the photo', line: 'The whole original, with more scene around it.', art: { kind: 'still', src: still('cmp-seedream'), badge: '16:9' } },
    ],
  },
};
