/**
 * The Director's camera, look and rhythm controls beside the camera moves: camera body, lens,
 * aperture, genre, era, light, pacing and speed ramp. One of each at most. Colour grades are in
 * `grades.ts`.
 *
 * `prompt` is one plain sentence a video or image model follows. `direct` in `lib/presets.ts`
 * puts body, lens, aperture, light, genre and era (and the grade) in the Look section, and the
 * speed ramp and pacing after the camera moves in the Camera section.
 */

export interface DirectorOption {
  id: string;
  name: string;
  /** One line for the chip's tooltip. */
  summary: string;
  prompt: string;
}

/** What the picture is shot on. */
export const CAMERA_BODIES: readonly DirectorOption[] = [
  {
    id: 'modern-digital',
    name: 'Modern digital',
    summary: 'Clean large-sensor cinema camera',
    prompt: 'Shot on a modern large-sensor digital cinema camera, clean detail, wide dynamic range, no grain.',
  },
  {
    id: 'film-35mm',
    name: '35mm film',
    summary: 'Fine grain, soft highlights',
    prompt: 'Shot on 35mm motion picture film, fine organic grain, soft roll-off in the highlights, gentle halation.',
  },
  {
    id: 'film-16mm',
    name: '16mm film',
    summary: 'Coarse grain, small gate',
    prompt: 'Shot on 16mm film, coarse visible grain, softer detail, slight gate weave and warm colour.',
  },
  {
    id: 'super-8',
    name: 'Super 8',
    summary: 'Home-movie grain and flicker',
    prompt: 'Shot on Super 8 film, heavy grain, light flicker, faded warm colour and soft rounded frame edges.',
  },
  {
    id: 'imax-65mm',
    name: '65mm large format',
    summary: 'Huge clarity and depth',
    prompt: 'Shot on 65mm large-format film, very fine grain, huge clarity and depth, rich tonal range.',
  },
  {
    id: 'dv-camcorder',
    name: 'DV camcorder',
    summary: '2000s tape, sharp and video-like',
    prompt: 'Recorded on a 2000s DV camcorder, video-like motion, edge sharpening, small colour bleed and a little noise.',
  },
  {
    id: 'vhs',
    name: 'VHS',
    summary: 'Soft tape, colour bleed, tracking lines',
    prompt: 'Recorded on VHS tape, soft low detail, colour bleed, wobbling tracking lines and a hiss of noise.',
  },
  {
    id: 'phone',
    name: 'Phone',
    summary: 'Modern phone camera, HDR and wide lens',
    prompt: 'Shot on a modern phone camera, wide lens, strong HDR, crisp detail and small digital noise in the shadows.',
  },
  {
    id: 'security-cam',
    name: 'Security cam',
    summary: 'High corner, wide and flat',
    prompt:
      'Recorded by a fixed security camera high in a corner, wide distorted lens, flat colour, low frame rate and a burned-in timestamp.',
  },
  {
    id: 'bodycam',
    name: 'Bodycam',
    summary: 'Chest-mounted, shaky, fisheye',
    prompt:
      'Recorded on a chest-mounted body camera, fisheye lens, shaky walking motion, blown highlights and a timestamp overlay.',
  },
  {
    id: 'drone',
    name: 'Drone',
    summary: 'Stabilised aerial camera',
    prompt: 'Shot from a camera drone, smooth gimbal-stabilised motion, high vantage point and crisp wide detail.',
  },
  {
    id: 'gopro',
    name: 'Action camera',
    summary: 'Ultra-wide, mounted close',
    prompt:
      'Shot on an action camera mounted close to the subject, ultra-wide lens, strong barrel distortion and very sharp detail.',
  },
];

/** The glass in front of the camera. */
export const LENSES: readonly DirectorOption[] = [
  {
    id: 'clean',
    name: 'Clean and sharp',
    summary: 'Modern spherical lens',
    prompt: 'Modern spherical lens, clean and sharp from edge to edge, no flares, true colour.',
  },
  {
    id: 'anamorphic',
    name: 'Anamorphic',
    summary: 'Oval bokeh, blue streak flares',
    prompt: 'Anamorphic lens, oval bokeh, horizontal blue streak flares and a slight stretch at the edges of the frame.',
  },
  {
    id: 'vintage-anamorphic',
    name: 'Vintage anamorphic',
    summary: 'Soft edges, warm flares',
    prompt: 'Vintage anamorphic lens, soft corners, warm amber flares, low contrast and gentle barrel distortion.',
  },
  {
    id: 'warm-vintage',
    name: 'Warm vintage',
    summary: 'Soft glow, lifted blacks',
    prompt: 'Vintage spherical lens with a soft glow around highlights, lifted blacks and warm colour.',
  },
  {
    id: 'halation',
    name: 'Halation glow',
    summary: 'Red glow around bright edges',
    prompt: 'Vintage lens with strong halation: a red-orange glow around bright edges and lights.',
  },
  {
    id: 'macro',
    name: 'Macro',
    summary: 'Very close, very shallow focus',
    prompt: 'Macro lens a few centimetres from the subject, tiny details large in frame, a razor-thin plane of focus.',
  },
  {
    id: 'fisheye',
    name: 'Fisheye',
    summary: 'Round, curved horizon',
    prompt: 'Fisheye lens, strong barrel distortion, curved horizon and a very wide field of view.',
  },
  {
    id: 'wide-24mm',
    name: 'Wide 24mm',
    summary: 'Close and wide, space around the subject',
    prompt: '24mm wide lens close to the subject, deep space around them and lines that lean toward the edges.',
  },
  {
    id: 'telephoto',
    name: 'Telephoto',
    summary: 'Flat, compressed, far away',
    prompt: 'Long telephoto lens from far away, compressed flat perspective, background pulled close and soft.',
  },
  {
    id: 'tilt-shift',
    name: 'Tilt-shift',
    summary: 'Miniature look',
    prompt:
      'Tilt-shift lens, a thin band of focus across the middle and blurred top and bottom, so the scene looks like a miniature.',
  },
];

/** How much of the frame is sharp. */
export const APERTURES: readonly DirectorOption[] = [
  {
    id: 'f1-4',
    name: 'f/1.4 wide open',
    summary: 'Subject sharp, background melts',
    prompt: 'Aperture wide open at f/1.4, only the subject is sharp and the background melts into soft bokeh.',
  },
  {
    id: 'f2-8',
    name: 'f/2.8',
    summary: 'Soft background, readable place',
    prompt: 'Aperture at f/2.8, the subject is sharp and the background is soft but still readable.',
  },
  {
    id: 'f4',
    name: 'f/4 moderate',
    summary: 'Subject and near space sharp',
    prompt: 'Aperture at f/4, the subject and the space around them are sharp and the far background is soft.',
  },
  {
    id: 'f11',
    name: 'f/11 deep focus',
    summary: 'Everything sharp, front to back',
    prompt: 'Deep focus at f/11, everything from the foreground to the horizon is sharp.',
  },
];

/** The kind of film this is. */
export const GENRES: readonly DirectorOption[] = [
  {
    id: 'epic',
    name: 'Epic',
    summary: 'Vast scale, heroic framing',
    prompt: 'An epic film: vast landscapes, heroic low framing, slow powerful movement and a sense of huge scale.',
  },
  {
    id: 'drama',
    name: 'Drama',
    summary: 'Quiet, close, human',
    prompt: 'A character drama: quiet natural performances, close framing on faces and soft motivated light.',
  },
  {
    id: 'noir',
    name: 'Noir',
    summary: 'Hard shadows, night, smoke',
    prompt: 'A film noir: hard low-key light, deep shadows, venetian blind patterns, smoke and night streets.',
  },
  {
    id: 'comedy',
    name: 'Comedy',
    summary: 'Bright, clear, well lit',
    prompt: 'A comedy: bright even light, clear wide framing that shows the whole gag, warm saturated colour.',
  },
  {
    id: 'horror',
    name: 'Horror',
    summary: 'Dark corners, dread',
    prompt:
      'A horror film: dark corners, cold desaturated colour, slow creeping framing and something wrong at the edge of the frame.',
  },
  {
    id: 'action',
    name: 'Action',
    summary: 'Fast, kinetic, high energy',
    prompt: 'An action film: fast kinetic camera, hard contrast, sparks and debris and a strong sense of speed.',
  },
  {
    id: 'documentary',
    name: 'Documentary',
    summary: 'Observational, real light',
    prompt: 'A documentary: observational handheld camera, natural light, real places and unposed moments.',
  },
  {
    id: 'commercial',
    name: 'Commercial',
    summary: 'Glossy, product-first',
    prompt: 'A premium commercial: glossy controlled light, clean sets, the product or subject always the hero of the frame.',
  },
  {
    id: 'anime',
    name: 'Anime',
    summary: '2D anime cels',
    prompt: 'A 2D anime: hand-drawn cel shading, clean ink lines, painted backgrounds and expressive faces.',
  },
  {
    id: 'music-video',
    name: 'Music video',
    summary: 'Bold style, rhythm cuts',
    prompt: 'A music video: bold stylised light, strong colour and movement that follows the rhythm.',
  },
  {
    id: 'sci-fi',
    name: 'Science fiction',
    summary: 'Clean future tech, cool light',
    prompt: 'A science fiction film: sleek future technology, cool practical light and large clean sets.',
  },
  {
    id: 'western',
    name: 'Western',
    summary: 'Dust, sun, wide horizons',
    prompt: 'A western: dusty wide horizons, hard sun, leather and wood, long shadows at the end of the day.',
  },
];

/** When it looks like it was made. */
export const ERAS: readonly DirectorOption[] = [
  {
    id: '1920s',
    name: '1920s',
    summary: 'Silent-film black and white',
    prompt:
      'It looks like the 1920s: black and white silent-film stock, high contrast, slight speed-up and vignetted frame edges.',
  },
  {
    id: '1930s',
    name: '1930s',
    summary: 'Golden-age black and white',
    prompt: 'It looks like the 1930s: glossy black and white studio film, soft glamour light, art deco sets and wardrobe.',
  },
  {
    id: '1940s',
    name: '1940s',
    summary: 'Wartime black and white',
    prompt: 'It looks like the 1940s: grainy black and white film, hard light, felt hats, trench coats and wartime streets.',
  },
  {
    id: '1950s',
    name: '1950s',
    summary: 'Saturated early colour',
    prompt: 'It looks like the 1950s: saturated early colour film, pastel cars and diners, neat suits and full skirts.',
  },
  {
    id: '1960s',
    name: '1960s',
    summary: 'Bold mod colour',
    prompt: 'It looks like the 1960s: warm colour film, bold mod patterns, beehive hair and sharp tailoring.',
  },
  {
    id: '1970s',
    name: '1970s',
    summary: 'Warm grain, browns and oranges',
    prompt: 'It looks like the 1970s: warm grainy film, browns, oranges and mustard, flared trousers and wood panelling.',
  },
  {
    id: '1980s',
    name: '1980s',
    summary: 'Neon, haze, big hair',
    prompt: 'It looks like the 1980s: neon and haze, saturated magenta and blue, big hair and shoulder pads.',
  },
  {
    id: '1990s',
    name: '1990s',
    summary: 'Muted film, grunge and denim',
    prompt: 'It looks like the 1990s: muted contrasty film, denim and flannel, chunky tech and fluorescent office light.',
  },
  {
    id: '2000s',
    name: '2000s',
    summary: 'Digital early 2000s',
    prompt: 'It looks like the 2000s: early digital video, low-rise fashion, flip phones and cool blue-green colour.',
  },
  {
    id: '2010s',
    name: '2010s',
    summary: 'Clean digital, teal and orange',
    prompt: 'It looks like the 2010s: clean digital cinema, teal and orange colour, smartphones everywhere.',
  },
  {
    id: '2020s',
    name: '2020s',
    summary: 'Today',
    prompt: 'It looks like the 2020s: today, modern clothes and tech, natural colour and crisp detail.',
  },
  {
    id: 'future',
    name: 'Future',
    summary: 'Near future tech and fashion',
    prompt: 'It looks like the near future: sleek clothing, holographic screens, quiet electric vehicles and soft cool light.',
  },
];

/** Where the light comes from. */
export const LIGHTS: readonly DirectorOption[] = [
  {
    id: 'practicals',
    name: 'Practicals',
    summary: 'Lamps in the frame light the scene',
    prompt: 'Light from practical lamps inside the frame, warm pools of light and dark space between them.',
  },
  {
    id: 'silhouette',
    name: 'Silhouette',
    summary: 'Dark subject on a bright background',
    prompt: 'The subject is a dark silhouette against a bright background, no fill light on the face.',
  },
  {
    id: 'window',
    name: 'Window light',
    summary: 'Soft side light from a window',
    prompt: 'Soft daylight from a large window to one side, gentle falloff into shadow on the far side of the face.',
  },
  {
    id: 'overhead-fall',
    name: 'Overhead fall',
    summary: 'Hard top light, deep eye shadows',
    prompt: 'A single hard light from directly above, deep shadows under the eyes and a pool of light on the floor.',
  },
  {
    id: 'contre-jour',
    name: 'Contre-jour',
    summary: 'Backlit, glowing edges',
    prompt: 'Strong backlight behind the subject, glowing rim on hair and shoulders and a soft flare toward the lens.',
  },
  {
    id: 'soft-cross',
    name: 'Soft cross',
    summary: 'Two soft lights from opposite sides',
    prompt: 'Two soft lights from opposite sides that cross on the subject, even modelling and a gentle glow.',
  },
  {
    id: 'neon',
    name: 'Neon',
    summary: 'Magenta and cyan signs',
    prompt: 'Colourful neon signs in magenta and cyan light the subject, reflections on wet surfaces.',
  },
  {
    id: 'golden-hour',
    name: 'Golden hour',
    summary: 'Low warm sun',
    prompt: 'Low golden-hour sun a few degrees above the horizon, warm rim light and long soft shadows.',
  },
  {
    id: 'moonlight',
    name: 'Moonlight',
    summary: 'Cool blue night light',
    prompt: 'Cool blue moonlight from above and behind, silver edges and deep soft shadows.',
  },
  {
    id: 'candlelight',
    name: 'Candlelight',
    summary: 'Warm flicker, dark room',
    prompt: 'Warm flickering candlelight close to the subject, the rest of the room falls into darkness.',
  },
  {
    id: 'overcast',
    name: 'Overcast',
    summary: 'Soft shadowless daylight',
    prompt: 'Soft overcast daylight, almost no shadows, muted even colour.',
  },
  {
    id: 'studio-softbox',
    name: 'Studio softbox',
    summary: 'Clean beauty light',
    prompt: 'A large softbox key light in front and a little above, clean even skin and a soft catchlight in the eyes.',
  },
];

/** How fast the shot feels. */
export const PACINGS: readonly DirectorOption[] = [
  {
    id: 'calm',
    name: 'Calm',
    summary: 'Slow and steady',
    prompt: 'The pacing is calm: slow steady movement, long holds and no sudden changes.',
  },
  {
    id: 'dynamic',
    name: 'Dynamic',
    summary: 'Energy without chaos',
    prompt: 'The pacing is dynamic: purposeful movement, quick reframes and a clear build to the key moment.',
  },
  {
    id: 'chaotic',
    name: 'Chaotic',
    summary: 'Frantic and raw',
    prompt: 'The pacing is chaotic: fast erratic movement, sudden reframes and action that spills out of frame.',
  },
  {
    id: 'single-take',
    name: 'Single take',
    summary: 'One continuous shot',
    prompt: 'One continuous take with no cuts, the camera follows the action from start to end.',
  },
  {
    id: 'rhythmic',
    name: 'On the beat',
    summary: 'Moves land on a steady beat',
    prompt: 'The movement lands on a steady beat, each change of pose or framing on the next beat.',
  },
];

/** How the speed of time changes in the clip. */
export const SPEED_RAMPS: readonly DirectorOption[] = [
  {
    id: 'linear',
    name: 'Linear',
    summary: 'Normal speed all the way',
    prompt: 'normal speed from start to end, no change in the speed of time',
  },
  {
    id: 'flash-in',
    name: 'Flash in',
    summary: 'Fast in, then real time',
    prompt: 'the clip starts very fast and snaps to normal speed just before the key moment',
  },
  {
    id: 'flash-out',
    name: 'Flash out',
    summary: 'Real time, then fast out',
    prompt: 'normal speed through the key moment, then the clip speeds up very fast as it leaves',
  },
  {
    id: 'slow-mo',
    name: 'Slow motion',
    summary: 'Everything slow',
    prompt: 'slow motion through the whole clip, about a quarter of real speed, every detail readable',
  },
  {
    id: 'bullet-time',
    name: 'Bullet time',
    summary: 'Time stops at the peak',
    prompt: 'time freezes at the peak of the action while the camera keeps moving, then snaps back to speed',
  },
  {
    id: 'impact',
    name: 'Impact',
    summary: 'Slow on the hit',
    prompt: 'normal speed up to the impact, a sudden drop to slow motion on the hit, then back to speed',
  },
  {
    id: 'ramp-up',
    name: 'Ramp up',
    summary: 'Slow to fast',
    prompt: 'starts in slow motion and ramps up smoothly to fast motion by the end',
  },
  {
    id: 'ramp-down',
    name: 'Ramp down',
    summary: 'Fast to slow',
    prompt: 'starts fast and ramps down smoothly into slow motion for the final moment',
  },
];
