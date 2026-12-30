/** The AI video glossary: each term in one to three sentences, with the page that shows it. */

export interface GlossaryTerm {
  readonly term: string;
  /** Other names people search for. */
  readonly also?: string;
  /** Accepts `[words](/path)`. */
  readonly text: string;
}

export interface GlossaryGroup {
  readonly id: string;
  readonly title: string;
  readonly terms: readonly GlossaryTerm[];
}

export const GLOSSARY: readonly GlossaryGroup[] = [
  {
    id: 'making-clips',
    title: 'Making clips',
    terms: [
      { term: 'Text to video', text: 'A model makes a clip from a written description only. It is fast, but you do not choose who or what appears in the first frame. See [how to write an AI video prompt](/blog/how-to-write-an-ai-video-prompt).' },
      { term: 'Image to video', text: 'A model makes a still picture move. You control the subject and the framing with the picture, and the action with the prompt. See [image to video prompts](/blog/image-to-video-prompts).' },
      { term: 'Video to video', text: 'A clip goes in and a changed clip comes out: another look, another subject or another light, with the same movement. See [restyle a video](/blog/swap-or-restyle-an-ai-video).' },
      { term: 'Prompt', text: 'The text that tells a model what to make. A good video prompt names the subject, one action, the place, the light, the camera and the sound. Try the [prompt builder](/video-prompt-builder).' },
      { term: 'Reference image', text: 'A picture sent with the prompt so that the model copies a face, a product, a place or a style from it.' },
      { term: 'First frame and last frame', text: 'Pictures that fix where a clip starts and ends. The last frame of one clip can be the first frame of the next, which hides the join. Save one with the [last frame extractor](/last-frame-extractor).' },
      { term: 'Take', text: 'One result of a prompt. The same prompt gives another take each time, as an actor does. You pay for each take, also the ones that you delete.' },
      { term: 'Seed', text: 'The number that sets the random start of a generation. The same model, prompt and seed give a similar clip. See [what a seed does](/blog/ai-video-seed).' },
      { term: 'Draft and finish', text: 'Make many cheap takes at a low resolution, choose one, then make or upscale only that one in full quality. See [how to cut render spend](/blog/draft-then-finish-ai-video).' },
      { term: 'Upscaling', text: 'Raising the resolution of a finished clip. A model adds the detail that the small version does not have. See the [video upscaler](/apps/ai-video-upscaler).' },
      { term: 'Aspect ratio', text: 'The shape of the frame, as width to height. 9:16 is a phone held upright, 16:9 is a TV, 1:1 is a square. See [aspect ratios for AI video](/blog/ai-video-aspect-ratios).' },
      { term: 'Frame rate', also: 'fps', text: 'The number of pictures per second. Films use 24. Slow motion needs more, or a model that makes the frames in between.' },
      { term: 'Native audio', text: 'Speech, music or effects that a video model makes together with the picture, in one job. See [AI sound effects](/blog/ai-sound-effects).' },
      { term: 'Motion transfer', text: 'Your character copies the movement of a person in another clip, such as a dance. See [AI motion transfer](/blog/ai-motion-transfer).' },
      { term: 'Drift', text: 'A face, a hand or an object slowly changes during a clip or between clips. Shorter shots and a reference picture reduce it. See [common mistakes and fixes](/blog/ai-video-mistakes-and-fixes).' },
      { term: 'Multi-shot generation', text: 'One job that gives a clip with several camera angles and cuts in it. See [multi-shot AI video](/blog/multi-shot-ai-video).' },
      { term: 'Seamless loop', text: 'A clip whose last frame leads back into its first, so that it repeats with no visible jump. See [how to make one](/blog/seamless-looping-ai-video).' },
    ],
  },
  {
    id: 'story',
    title: 'Planning a story',
    terms: [
      { term: 'Production', text: 'In Looptake, one video with many shots, from the idea to the finished cut. It has ten stages, and each one can wait for your approval. See [productions](/productions).' },
      { term: 'Logline', text: 'The story in one sentence: who wants what, and what stops them.' },
      { term: 'Hook', text: 'The first line or picture, which gives people a reason to stay. See [how to write hooks](/blog/how-to-write-video-hooks-that-stop-the-scroll) or score yours with the [hook analyzer](/hook-analyzer).' },
      { term: 'Storyboard', text: 'One still for each shot, in order. In AI video the stills often become the first frames. Use the free [storyboard template](/templates/storyboard) or the [storyboard app](/apps/ai-storyboard-generator).' },
      { term: 'Shot list', text: 'A table with one row for each shot: size, camera, action, sound and length. Get the [shot list template](/templates/shot-list).' },
      { term: 'Shot', text: 'One continuous view, from cut to cut. Most shots in AI video are 3 to 8 seconds.' },
      { term: 'Scene', text: 'One or more shots in the same place and time.' },
      { term: 'Coverage', text: 'The same moment from several angles and sizes, so that the editor has something to cut to. The [zoom shots app](/apps/ai-zoom-shots) makes a wide, a medium and a close view of one picture.' },
      { term: 'B-roll', text: 'Extra pictures that play over a voice, such as hands at work or a street. See [AI B-roll](/blog/ai-b-roll).' },
      { term: 'Character sheet', also: 'turnaround, reference sheet', text: 'One picture with several views of a person: front, side, back and face. Models copy the person from it. See [character sheets](/blog/character-set-prop-sheets).' },
      { term: 'Element', text: 'In Looptake, a saved character, place, prop, product, outfit, voice or style. Write @ and its name in a prompt to use it. See [consistent characters](/use-cases/consistent-characters).' },
      { term: 'Continuity', text: 'Clothes, props, light and position match from shot to shot. Viewers notice a scarf that changes color.' },
      { term: 'Series bible', also: 'show bible', text: 'The document that holds the premise, the tone, the characters and the rules of a series. Each episode is written from it. Get the [series bible template](/templates/series-bible).' },
      { term: 'Micro-drama', also: 'short drama, vertical drama', text: 'A soap opera for phones: vertical episodes of 60 to 90 seconds that end on a cliffhanger. See [AI micro-drama](/use-cases/ai-micro-drama).' },
      { term: 'Cliffhanger', text: 'An episode stops at the moment of most tension, so that people open the next one.' },
    ],
  },
  {
    id: 'camera',
    title: 'Camera',
    terms: [
      { term: 'Push in', also: 'dolly in', text: 'The camera moves toward the subject. It says: this matters. See the [push in](/camera-moves/push-in-shot).' },
      { term: 'Pull out', also: 'dolly out', text: 'The camera moves back and shows where the subject is. See the [pull out](/camera-moves/pull-out-shot) and the [zoom out reveal](/camera-moves/zoom-out-reveal).' },
      { term: 'Pan and tilt', text: 'The camera stays in place and turns: left or right in a pan, up or down in a tilt. See [tilt down](/camera-moves/tilt-down-shot) and [tilt up](/camera-moves/tilt-up-shot).' },
      { term: 'Truck and slider', text: 'The camera moves sideways and keeps looking ahead. A [slider shot](/camera-moves/slider-shot) is the short, smooth version.' },
      { term: 'Pedestal and crane', text: 'The camera itself goes up or down. A [pedestal](/camera-moves/pedestal-down-shot) moves straight. A [crane](/camera-moves/crane-shot) can also swing [over a head](/camera-moves/crane-over-head-shot).' },
      { term: 'Tracking shot', text: 'The camera moves along with a moving subject, as in a [car chase](/camera-moves/car-chase-shot). See the [tracking shot](/camera-moves/tracking-shot).' },
      { term: 'Orbit', also: 'arc shot', text: 'The camera circles the subject. See the [orbit](/camera-moves/orbit-shot) and the [full 360](/camera-moves/360-orbit-shot).' },
      { term: 'Dolly zoom', also: 'vertigo effect', text: 'The camera moves in while the lens zooms out, or the reverse. The person stays the same size and the background stretches. See the [dolly zoom](/camera-moves/dolly-zoom).' },
      { term: 'Whip pan', text: 'A pan so fast that the picture blurs. It hides a cut between two places. See the [whip pan](/camera-moves/whip-pan).' },
      { term: 'Rack focus', text: 'The focus moves from one subject to another inside the shot. See [rack focus](/camera-moves/rack-focus). A camera that searches for focus is [autofocus hunting](/camera-moves/autofocus-hunting-effect).' },
      { term: 'Dutch angle', text: 'The camera is tilted to one side, so that the horizon is not level. It makes a scene uneasy. See the [Dutch angle](/camera-moves/dutch-angle).' },
      { term: 'Low angle and high angle', text: 'From below, a person looks powerful. From above, small. See the [low angle shot](/camera-moves/low-angle-shot) and the [overhead shot](/camera-moves/overhead-shot).' },
      { term: 'POV shot', also: 'point of view', text: 'The camera is the eyes of someone, or of [something](/camera-moves/object-pov-shot). See the [POV walk](/camera-moves/pov-walk-video).' },
      { term: 'Static shot', text: 'The camera does not move. AI models add movement by themselves, so ask for a [static shot](/camera-moves/static-shot) in words.' },
      { term: 'Handheld', text: 'Small natural shakes, as if a person holds the camera. See [handheld](/camera-moves/handheld-camera-effect) and the [hidden camera](/camera-moves/hidden-camera-shot).' },
      { term: 'FPV drone shot', text: 'A fast flight through gaps and over edges, from the view of the pilot. See [FPV](/camera-moves/fpv-drone-shot) and the [through object shot](/camera-moves/through-object-shot).' },
      { term: 'Bullet time', text: 'Time stops, or nearly stops, while the camera moves around the subject. See [bullet time](/camera-moves/bullet-time-effect).' },
      { term: 'Time-lapse and hyperlapse', text: 'Hours pass in seconds. In a [time-lapse](/camera-moves/timelapse-video) the camera stands still. In a [hyperlapse](/camera-moves/hyperlapse) it travels.' },
      { term: 'Motion blur', text: 'Moving things leave a trail in the picture. A slow shutter makes more of it. See the [low shutter effect](/camera-moves/low-shutter-effect).' },
      { term: 'Exposure', text: 'How bright the picture is. A phone that adjusts when you walk from dark to light is [auto exposure](/camera-moves/auto-exposure-effect), and it makes a clip look real.' },
    ],
  },
  {
    id: 'sound-and-edit',
    title: 'Sound and editing',
    terms: [
      { term: 'Lip-sync', text: 'The mouth of a person in a picture or a video moves to a voice track. See [make a photo talk](/blog/make-a-photo-talk).' },
      { term: 'Dubbing', text: 'The speech is translated and spoken again, often in the voice of the same person, and the lips follow. See [AI dubbing](/blog/dub-a-video-and-keep-the-voice).' },
      { term: 'Text to speech', also: 'TTS, AI voice', text: 'A model reads a script aloud. See [how to pick an AI voice](/blog/pick-an-ai-voice).' },
      { term: 'Voice cloning', text: 'A model learns a voice from a recording and reads new text in it. Use your own voice, or one that you have permission for.' },
      { term: 'Ducking', text: 'The music gets quieter while someone speaks and comes back in the gaps. See [AI music for short videos](/blog/ai-music-for-short-videos).' },
      { term: 'Stems', text: 'The voice, the music and the effects as separate files, so that an editor can mix them again.' },
      { term: 'Match cut', text: 'A cut between two shots with the same shape or movement, which makes them feel like one. See [AI video transitions](/blog/ai-video-transitions).' },
      { term: 'Color grade', text: 'The colors and the contrast of a video, set as one look for all shots. See [AI video looks](/blog/ai-video-looks).' },
      { term: 'Speed ramp', text: 'A clip changes speed inside the shot, for example slow at the impact. See [slow-motion AI video](/blog/slow-motion-ai-video).' },
      { term: 'Relighting', text: 'Changing the light of a finished picture or clip: from noon to sunset, or from flat to dramatic. See [relight a photo](/apps/ai-relight-photo).' },
      { term: 'Face swap', text: 'One face takes the place of another in a clip. Use it only with permission. See [face swap video](/blog/face-swap-a-video).' },
      { term: 'Outpainting', also: 'expand, image extender', text: 'A model paints what is outside the frame, for example to turn a wide picture into a vertical one. See the [image extender](/apps/ai-image-extender).' },
      { term: 'Word-timed captions', text: 'Each word appears or lights up when it is spoken. See [caption styles](/blog/caption-styles-for-short-videos).' },
      { term: 'Safe zone', text: 'The part of the frame that the buttons and texts of an app do not cover. Test a frame with the [safe zone checker](/safe-zone-checker).' },
    ],
  },
  {
    id: 'feeds-and-ads',
    title: 'Feeds and ads',
    terms: [
      { term: 'UGC', also: 'user-generated content', text: 'Video that looks like a customer filmed it. Brands pay creators for it. The [UGC rate calculator](/ugc-rate-calculator) shows what a job is worth, and the [UGC brief template](/templates/ugc-brief) says what to ask for.' },
      { term: 'AI UGC', text: 'The same style with a person that a model made. Label it as AI, and do not present that person as a real customer. See [AI UGC ads](/use-cases/ai-ugc-ads).' },
      { term: 'AI avatar', text: 'A generated presenter who speaks a script to the camera. See [AI avatars](/ai-influencers).' },
      { term: 'Faceless video', text: 'A video or a channel with no presenter: a voice, text, stock or generated pictures. See the [faceless video guide](/blog/ultimate-guide-to-faceless-video-content).' },
      { term: 'Engagement rate', text: 'Likes, comments, shares and saves, divided by views or by followers. Work it out with the [calculator](/engagement-rate-calculator).' },
      { term: 'AI label', text: 'The mark that tells viewers that realistic people or events were made with AI. TikTok, Instagram and YouTube each have a switch for it when you post.' },
    ],
  },
  {
    id: 'hosting-and-cost',
    title: 'Hosting and cost',
    terms: [
      { term: 'Self-hosting', text: 'You run the software on your own computer or server. Your files stay there. See the [self-host guide](/developers/docs/self-host).' },
      { term: 'Open source', text: 'The code is public, and the license lets you use, change and share it. See [open-source AI video generators](/best/open-source-ai-video-generators).' },
      { term: 'Open weights', text: 'The files of a trained model are public, so you can run it on your own graphics card. The license can still limit what you do with it.' },
      { term: 'Provider key', also: 'API key, BYOK', text: 'Your own account at a company that runs models. The app sends jobs there and you pay that company. See [providers](/providers).' },
      { term: 'VRAM', text: 'The memory of a graphics card. It decides which models you can run at home. Many open video models need 12 to 24 GB.' },
      { term: 'ComfyUI', text: 'A free app that runs open models as a graph of connected steps. Looptake can send jobs to your ComfyUI server, and there are [Looptake nodes for ComfyUI](/integrations/comfyui).' },
      { term: 'Credits', text: 'The unit that hosted AI tools count in. What one credit buys differs from tool to tool, so compare the price of the same video. See [what AI video costs](/ai-video-cost).' },
      { term: 'MCP', also: 'Model Context Protocol', text: 'A standard way for AI agents to use other software. With an [MCP server](/developers/docs/mcp), you can ask an agent to make a video. See [videos from Claude, Cursor or Codex](/use-cases/ai-video-from-claude).' },
    ],
  },
];

export const GLOSSARY_COUNT = GLOSSARY.reduce((sum, group) => sum + group.terms.length, 0);

/** The anchor of a term on the page. */
export const termId = (term: string): string =>
  term
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '');
