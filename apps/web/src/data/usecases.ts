/**
 * The `/use-cases/{slug}` pages: one kind of video each, made the Looptake way (a production with a
 * script, a cast and shots). Clips are real runs; a page whose content batch has not landed yet
 * names its slot (`slotClips`) and shows the older clips that fit until then.
 */
import { clipsOf, slotClips } from './showcase';
import { MCP_TOOL_COUNT } from './api-spec';
import { examplesOf, type FamilyPage } from './family';

const link = (slug: string, title: string, blurb: string) => ({ href: `/use-cases/${slug}`, title, blurb });

const L = {
  drama: link('ai-micro-drama', 'AI micro-drama', 'Vertical episodes with cliffhangers.'),
  series: link('ai-series', 'AI series', 'One cast, many episodes.'),
  characters: link('consistent-characters', 'Consistent characters', 'The same face in every shot.'),
  agent: link('ai-video-from-claude', 'Videos from Claude or Cursor', 'Ask your AI agent for the next episode.'),
  film: link('ai-short-film', 'AI short films', 'Script, cast, storyboard, shots and cut.'),
  trend: link('anime-character-in-real-life', 'Anime characters in real life', 'The trend, as a workflow.'),
  music: link('ai-music-video', 'AI music videos', 'Cuts on the beat of your track.'),
  ugc: link('ai-ugc-ads', 'AI UGC ads', 'Creator-style ads, labelled as AI.'),
  product: link('ai-product-video', 'AI product videos', 'From a product photo to a promo.'),
  explainer: link('explainer-videos', 'Explainer videos', 'Facts and steps, narrated.'),
  pricing: { href: '/pricing', title: 'Pricing', blurb: 'Monthly credits on every model.' },
  models: { href: '/ai-video-generator', title: 'AI video generator', blurb: 'Clips and whole videos, open source.' },
};

const dramaClips = clipsOf(['story-drop-it', 'cast-doorbell-rice', 'cast-gpus-melting', 'prod-not-a-diamond']);
const seriesClips = clipsOf(['story-drop-it', 'cast-kaiju-harbor', 'cast-tornado-tub', 'cast-doorbell-rice', 'cast-night-drift']);
const trendClips = clipsOf(['cast-gym-right', 'cast-kaiju-harbor', 'cast-sub-agents', 'cast-goose-rider', 'cast-train-duel', 'cast-banana-dive']);
const musicClips = clipsOf(['cast-subway-drums', 'pug-courier', 'grandma-dj', 'story-drop-it']);
const ugcClips = slotClips('ugc-ads', ['ugc-serum', 'pug-translator'], 6);
const productClips = slotClips('promos', ['ugc-hot-sauce', 'ugc-storm-jacket', 'toaster-trailer', 'glass-strawberry'], 6);
const explainerClips = slotClips('explainers', ['office-safari', 'penguin-reporter', 'seagull-interview'], 5);

export const USE_CASES: readonly FamilyPage[] = [
  {
    slug: 'ai-micro-drama',
    title: 'AI micro-drama, one episode at a time',
    metaTitle: 'AI Micro-Drama Generator for Vertical Series | Looptake',
    metaDescription:
      'Make AI micro-dramas: 60 to 90 second vertical episodes with a fixed cast, a script, every shot on the right model and a cliffhanger. Start free.',
    lede: 'Write the logline. Looptake writes the episode, keeps the cast the same in every shot, shoots each beat on the model that suits it and ends on the hook.',
    hero: dramaClips,
    note: 'Every person in these clips is AI-made.',
    sections: [
      {
        title: 'Most new vertical dramas are made with AI now.',
        body: [
          'In China, more than 90% of the 430,000 micro-drama titles of January to August 2026 were AI-made. The format is short, vertical and built on a cliffhanger every 60 to 90 seconds.',
          'One clip is easy. Forty episodes with the same faces, the same rooms and the same voices is the hard part. That is what a Looptake production holds for you.',
        ],
        clips: dramaClips.slice(0, 2),
      },
      {
        title: 'What a production keeps for you',
        body: ['Every episode reads from the same series memory, so you write the story, not the continuity.'],
        points: [
          { title: 'The cast', body: 'Characters, sets, props and voices as Elements. Write @ and a name, and the face comes back.' },
          { title: 'The script', body: 'Scenes, lines and beats per episode, with the cliffhanger at the end of each.' },
          { title: 'The shots', body: 'A cheap draft of every shot first. Then each shot on the model that suits it.' },
          { title: 'The cut', body: 'Voice, music and captions, timed. Export MP4, stems and the project.' },
        ],
      },
    ],
    examples: examplesOf(dramaClips),
    examplesTitle: 'Scenes from AI-made dramas',
    howToTitle: 'How to make an AI micro-drama',
    steps: [
      { title: 'Write the logline', body: 'One line: who wants what, and what stops them. Add the episode count.' },
      { title: 'Cast it once', body: 'Make a character sheet for each lead and save it as an Element with a voice.' },
      { title: 'Draft, then shoot', body: 'Review a cheap draft of every shot. Shoot the final takes on the models you pick.' },
      { title: 'Cut and post', body: 'Cut with voice, music and captions. Export, or post through ViceVox.' },
    ],
    faq: [
      {
        q: 'How long is a micro-drama episode?',
        a: 'Usually 60 to 90 seconds, vertical, with a hook at the start and a cliffhanger at the end. A Looptake shot runs up to 30 seconds, and an episode is a cut of many shots.',
      },
      {
        q: 'Do the characters stay the same across episodes?',
        a: 'Yes. Each character is an Element with a sheet and a voice. Every shot that mentions it uses the same references.',
      },
      {
        q: 'Must I label AI-made actors?',
        a: 'Yes. Label AI-made people as AI where the platform asks. TikTok and YouTube both have a label for it.',
      },
      {
        q: 'What does a season cost?',
        a: 'It takes credits from your plan, and every shot shows its credits before it runs. See [pricing](/pricing).',
      },
    ],
    related: [L.series, L.characters, L.film, L.trend, L.pricing],
    close: 'Shoot the pilot tonight.',
  },
  {
    slug: 'ai-series',
    title: 'An AI series with one cast and many episodes',
    metaTitle: 'AI Series Generator With a Consistent Cast | Looptake',
    metaDescription:
      'Make an AI video series: one cast, the same sets and voices, a new episode every week. Looptake keeps series memory across episodes. Start free.',
    lede: 'A series is a promise: the same characters, the same world, a new episode on time. Looptake keeps the cast, the running jokes and the episode numbers, so episode 12 looks like episode 1.',
    hero: seriesClips,
    note: 'Every character in these clips is AI-made.',
    sections: [
      {
        title: 'Series memory, not a pile of clips.',
        body: [
          'A production holds the cast, the sets, the props, the voices and what happened so far. The next episode starts from all of it.',
          'YouTube Shorts has had seasons and episodes since September 2026, so a format that people come back to pays off.',
        ],
        clips: seriesClips.slice(0, 2),
      },
      {
        title: 'Formats that run for a season',
        body: ['Pick a format with a fixed frame and a new twist every time.'],
        points: [
          { title: 'Character vlogs', body: 'A bigfoot, a yeti or a pug courier with a camera, one day at a time.' },
          { title: 'News from nowhere', body: 'The same reporter at a new disaster every week.' },
          { title: 'Nature documentary', body: 'A hushed narrator studies the office, the gym or the family dinner.' },
          { title: 'Original worlds', body: 'Sci-fi or myth, with a door that should never open.' },
        ],
      },
    ],
    examples: examplesOf(seriesClips),
    examplesTitle: 'Episodes that could run for a season',
    howToTitle: 'How to make an AI series',
    steps: [
      { title: 'Pick the frame', body: 'The format that repeats: a vlog, a report, a documentary.' },
      { title: 'Cast and set it', body: 'Save the lead, the set and the voice as Elements.' },
      { title: 'Write episode 1', body: 'Script the beats. Draft every shot, then shoot the finals.' },
      { title: 'Repeat on a cadence', body: 'Each new episode reads the series memory. Your agent can run it through the API.' },
    ],
    faq: [
      {
        q: 'How does Looptake keep a character the same?',
        a: 'The character is an Element: a sheet of references and a voice. A prompt that mentions it with @ sends the same references to the model every time.',
      },
      {
        q: 'Can an agent make the episodes?',
        a: 'Yes. Every step is in the REST API, the MCP server and the CLI. See [the developer docs](/developers).',
      },
      {
        q: 'Can I post the episodes on a schedule?',
        a: 'Yes, through ViceVox. Connect your ViceVox account and Looptake posts each episode at its slot.',
      },
    ],
    related: [L.drama, L.characters, L.film, L.agent, L.models],
    close: 'Episode 1 starts here.',
  },
  {
    slug: 'consistent-characters',
    title: 'Consistent characters in AI video',
    metaTitle: 'Consistent Character AI Video Generator | Looptake',
    metaDescription:
      'Keep the same character in every AI video shot: make one reference sheet, save it with a voice, and call it by name in each prompt. Self-host free or use the cloud.',
    lede: 'A video model does not remember the last shot. Looptake sends it the same reference sheet each time, so the face, the clothes and the voice come back.',
    hero: seriesClips.slice(1, 4),
    note: 'Every character in these clips is AI-made.',
    sections: [
      {
        title: 'Why characters change between shots',
        body: [
          'Each generation starts from zero. "A woman with short silver hair" is a new woman every time, because the words fit thousands of faces.',
          'A picture is more exact than words. When the model gets a sheet with the front, the side and the back of one person, it copies that person. The sheet has to go with every shot, in the same order, and that is the part Looptake does for you.',
        ],
        clips: seriesClips.slice(3, 5),
      },
      {
        title: 'What you can save',
        body: ['Each one is an Element. Write @ and its name in any prompt, a script or a storyboard.'],
        points: [
          { title: 'Characters', body: 'A sheet from a photo you may use, a drawing or a description. The [character sheet app](/apps/ai-character-sheet-generator) makes the views.' },
          { title: 'Places and props', body: 'The same kitchen, the same red car. A story falls apart when the room changes too.' },
          { title: 'Products and outfits', body: 'The real product, from your photos, in each ad.' },
          { title: 'Voices', body: 'One voice per character, so episode 5 sounds like episode 1.' },
        ],
        screen: { src: '/media/app/cast.webp', alt: 'The Cast screen of Looptake: two characters, three places and a prop, each with a picture and a name to use in prompts' },
      },
      {
        title: 'When a face still drifts',
        body: [
          'Start the shot from a still. Make the first frame with the sheet, check the face, then turn the still into video. The model then has the person at second zero.',
          'Keep each shot short, and cut before a full turn or a fast move. For a direct continuation, take the last frame of the clip as the first frame of the next one with the [last frame extractor](/last-frame-extractor).',
          'If one model keeps failing on a face, run the same shot on another. The sheet works on every model that takes references.',
        ],
      },
    ],
    examples: examplesOf(seriesClips.slice(1)),
    examplesTitle: 'The same cast in different places',
    howToTitle: 'How to keep a character consistent',
    steps: [
      { title: 'Make the sheet', body: 'Front, side, back and a close view of the face, on a plain background and in even light.' },
      { title: 'Save it as an Element', body: 'Give it a short name and a voice.' },
      { title: 'Name it in each shot', body: 'Write @ and the name, then what the character does. Leave out the looks: the sheet has them.' },
      { title: 'Check the first frame', body: 'Approve the still before you pay for the video.' },
    ],
    faq: [
      {
        q: 'Which AI video generator has the best character consistency?',
        a: 'The one that sends references with every shot. Looptake does this on many video models, and you can compare up to six on one shot. OpenArt, LTX Studio and Kling AI have character references too. See [the best AI video generators](/best/ai-video-generators).',
      },
      {
        q: 'How many characters can be in one shot?',
        a: 'It depends on how many reference pictures the model takes. Two or three people work well in one shot. For a crowd, keep the leads as Elements and describe the rest.',
      },
      {
        q: 'Can I use a real person?',
        a: 'Only yourself, or someone who agreed to it. Do not use a public figure or a stock photo. Label realistic AI-made people as AI.',
      },
      {
        q: 'Can I do this for free?',
        a: 'Yes. Self-host Looptake with your own keys or local models, or use the free plan of the hosted version.',
      },
    ],
    related: [
      L.series,
      L.drama,
      { href: '/blog/character-set-prop-sheets', title: 'Character sheets', blurb: 'How to make a sheet for a person, a set and a prop.' },
      { href: '/templates/series-bible', title: 'Series bible template', blurb: 'Write down who is who before you shoot.' },
      L.models,
    ],
    close: 'Make the sheet once.',
  },
  {
    slug: 'ai-short-film',
    title: 'Make an AI short film, scene by scene',
    metaTitle: 'AI Short Film Generator, From Script to Cut | Looptake',
    metaDescription:
      'Make an AI short film with a script, a cast, a storyboard, shots, sound and a cut. You approve each stage. Self-host Looptake free or start in the cloud.',
    lede: 'A short film is a script, a few people and twenty or so shots that belong together. Looptake keeps all of it in one production, and you decide at every stage.',
    hero: dramaClips,
    note: 'Every person in these clips is AI-made.',
    sections: [
      {
        title: 'Direct it like a film',
        body: ['The order is the same as on a set. Only the camera is different.'],
        points: [
          { title: 'Script', body: 'Paste your own, or start from one line and edit what the Director agent writes.' },
          { title: 'Casting and places', body: 'A sheet for each actor and location, so that scene 9 still matches scene 1.' },
          { title: 'Storyboard', body: 'A still for each shot. Move, cut or reframe here, before anything costs much. The [storyboard template](/templates/storyboard) helps you plan on paper first.' },
          { title: 'Coverage', body: 'Wide, medium and close. Pick a [camera move](/camera-moves), a lens and a light for each shot, or leave the camera still.' },
          { title: 'Sound', body: 'Voices for each role, music, and effects on the frame where they happen.' },
          { title: 'Cut', body: 'Trims, transitions, title cards and captions on a timeline. Export the MP4, the stems and the project.' },
        ],
      },
      {
        title: 'What to write for AI',
        body: [
          'Keep the cast small and the places few. Two people and two rooms give you more usable shots than ten of each.',
          'Give each shot one action. "She opens the letter" works. "She opens the letter, cries, runs out and calls a taxi" is four shots.',
          'Use the camera to tell the story. In Drop it, a 42-second chase with six scenes, every scene has its own camera: an exhibit camera, the museum CCTV, a guard’s body camera, an elevator camera, a tourist’s phone and the dashboard camera of a taxi. The changes in picture quality look planned because they are.',
        ],
        clips: dramaClips.slice(0, 1),
      },
    ],
    examples: examplesOf(dramaClips),
    examplesTitle: 'Scenes from short AI films',
    howToTitle: 'How to make an AI short film',
    steps: [
      { title: 'Write one page', body: 'About one minute of film. Mark who speaks and where each scene is.' },
      { title: 'Cast it', body: 'Make a sheet for each role and place, and give each role a voice.' },
      { title: 'Board it, then shoot', body: 'Approve the stills. Draft the shots on a cheap model, and make the keepers on a better one.' },
      { title: 'Cut to the sound', body: 'Lay the voices first, then the pictures, then music and effects.' },
    ],
    faq: [
      {
        q: 'How long can an AI short film be?',
        a: 'As long as your shot list. One shot runs up to 30 seconds, and most are 3 to 8. A three-minute film is often 30 to 50 shots.',
      },
      {
        q: 'How much does an AI short film cost?',
        a: 'Count the seconds you generate, not the seconds you keep. With two takes per shot, a three-minute film is six minutes of video. The [AI video cost calculator](/ai-video-cost) does the sum.',
      },
      {
        q: 'Can I enter it in a festival?',
        a: 'Many festivals have an AI section or rules about AI. Read them first, and say how the film was made.',
      },
      {
        q: 'Do I own the film?',
        a: 'You own the output from Looptake. The terms of each model apply too, so check them before you sell the film.',
      },
    ],
    related: [
      L.drama,
      L.music,
      { href: '/blog/ai-movie-trailer', title: 'How to make an AI movie trailer', blurb: 'Five beats, a voice and a score.' },
      { href: '/templates/shot-list', title: 'Shot list template', blurb: 'Free, with a filled example.' },
      { href: '/use-cases/consistent-characters', title: 'Consistent characters', blurb: 'The same face in every shot.' },
    ],
    close: 'Write the first scene.',
  },
  {
    slug: 'ai-video-from-claude',
    title: 'Make AI videos from Claude, Cursor or Codex',
    metaTitle: 'AI Video From Claude, Cursor and Codex | Looptake',
    metaDescription:
      'Connect Claude, Cursor, Codex or Gemini CLI to Looptake over MCP and ask for a video: script, storyboard, shots and cut. You approve what costs credits or posts.',
    lede: 'Your assistant can write, but it cannot film. Connect it to Looptake and it can plan a video, make the shots, cut them and show you each step before it spends anything.',
    hero: explainerClips.slice(0, 3),
    note: 'Every person and animal in these clips is AI-made.',
    sections: [
      {
        title: 'Connect it once',
        body: [
          'Looptake has a hosted MCP server. Your client opens Looptake in the browser, you sign in and approve it. You need no API key.',
          'For Claude Code, this command adds the server and a skill that teaches Claude how to use it:',
        ],
        code: '/plugin install looptake --marketplace loruorg/looptake',
      },
      {
        title: 'Other clients',
        body: [
          'Codex takes the same address, and so does each client that accepts a remote MCP server. The [MCP docs](/developers/docs/mcp) have the steps for Claude Desktop, Cursor and others. For a chat on your own server, see [Looptake in Open WebUI](/integrations/open-webui).',
        ],
        code: 'codex mcp add looptake --url https://looptake.com/mcp\ncodex mcp login looptake\n\ngemini extensions install https://github.com/loruorg/looptake',
      },
      {
        title: 'What to ask for',
        body: ['Say what you want, and where the agent must stop.'],
        points: [
          { title: 'A short story', body: '"Make a 30-second micro-drama about a lost umbrella. Stop at the storyboard."' },
          { title: 'Ads to test', body: '"Read our product page. Write ten hooks for a UGC ad, and make the best two as 9:16 videos."' },
          { title: 'A changed line', body: '"In episode 3, change the last line to: It was never lost. Run only the shots that it touches."' },
          { title: 'Next week’s posts', body: '"Clip this podcast into five shorts and put them on the calendar as drafts."' },
        ],
      },
      {
        title: 'Who decides what',
        body: [
          `The agent has ${MCP_TOOL_COUNT} tools. Those that publish, spend or delete also need a confirmation in the call, so an agent cannot do it by accident. A production stops at each stage that you want to approve.`,
          'Agents use the same credits as the app, and each job shows its credits first. On your own server, the same MCP server runs at your address with your own keys. See the [self-host guide](/developers/docs/self-host).',
        ],
      },
    ],
    examples: examplesOf(explainerClips),
    examplesTitle: 'Clips and the prompts behind them',
    howToTitle: 'How to make a video with an AI agent',
    steps: [
      { title: 'Connect the server', body: 'Add https://looptake.com/mcp to your client and sign in.' },
      { title: 'Give the idea and a limit', body: 'One line for the story, the length, and the stage where it must stop.' },
      { title: 'Check the storyboard', body: 'Open the production in Looptake, or ask the agent to describe each still.' },
      { title: 'Let it finish', body: 'Approve the shots. The agent waits for the jobs, cuts the video and gives you the link.' },
    ],
    faq: [
      {
        q: 'Can Claude make videos?',
        a: 'Not by itself. It can write the script and call a tool that makes the video. Looptake is such a tool, over MCP.',
      },
      {
        q: 'Do I need a paid plan?',
        a: 'No. The hosted MCP server takes a sign-in on every account, the free plan too. API keys come with paid plans and with your own server.',
      },
      {
        q: 'Can the agent post without asking me?',
        a: 'Only if you let it. Publishing needs a confirmation, and you can keep each post as a draft until you approve it.',
      },
      {
        q: 'Is there a CLI for scripts?',
        a: 'Yes. Run npx looptake. It has one command for each endpoint, with JSON output. See [the CLI](/developers/docs/cli).',
      },
    ],
    related: [
      { href: '/agents', title: 'For AI agents', blurb: 'llms.txt, OpenAPI and a guide for coding agents.' },
      { href: '/developers/docs/mcp', title: 'MCP server', blurb: 'Setup for each client, and every tool.' },
      { href: '/how-it-works', title: 'How Looptake works', blurb: 'The ten stages that the agent runs.' },
      { href: '/integrations', title: 'Integrations', blurb: 'n8n, Activepieces, ComfyUI and more.' },
      L.film,
      L.models,
    ],
    close: 'Ask your agent for a video.',
  },
  {
    slug: 'anime-character-in-real-life',
    title: 'Anime characters in real life',
    metaTitle: 'Anime Character in Real Life AI Video | Looptake',
    metaDescription:
      'Put an anime character into real phone footage with AI: a character sheet, your clip and one prompt. The AI-chan trend as a workflow, with original characters.',
    lede: 'The trend of late 2026: chibi and anime characters in real streets, shops and classrooms. Make a character sheet, shoot a few seconds on your phone, and put the character into the frame.',
    hero: trendClips,
    note: 'Fan characters. Not affiliated with the model makers. Looptake’s own designs, AI-made.',
    sections: [
      {
        title: 'Where the trend comes from',
        body: [
          'It started on Bilibili and Douyin as "AI娘" (AI-chan): fan characters for AI models, like a chubby whale girl for one chatbot. Top clips get 1 to 3.3 million views on Bilibili, and English Reddit and X picked it up from mid-November 2026.',
          'The most shared sub-format puts the chibi characters into real footage: a trip to school, a shop visit, a street interview. The method behind it is reference video: your clip, a character sheet, one prompt.',
        ],
        clips: trendClips.slice(0, 2),
      },
      {
        title: 'Use your own characters',
        body: [
          'The community designs belong to fan artists, and model logos belong to the model makers. The clips here use Looptake’s own designs, labelled as fan characters. Bring your own designs, or make one from a prompt.',
        ],
        points: [
          { title: 'Character sheet', body: 'Front, side, back and close-ups from one prompt, saved as an Element.' },
          { title: 'Your footage', body: 'Five to fifteen seconds of phone video with room for the character. Keep the real sound.' },
          { title: 'One prompt', body: 'Where the character stands, what it does and when. The camera and the light stay yours.' },
        ],
      },
    ],
    examples: examplesOf(trendClips),
    examplesTitle: 'Characters in real places',
    howToTitle: 'How to put an anime character into real life',
    steps: [
      { title: 'Make the sheet', body: 'Describe the character. Looptake makes a turnaround sheet and saves it as an Element.' },
      { title: 'Shoot the plate', body: 'Film a few seconds on your phone: a desk, a street, a shop. Leave space for the character.' },
      { title: 'Prompt the action', body: 'Mention the character with @ and say what it does at each second. Keep the camera move and the sound of your clip.' },
      { title: 'Caption and label', body: 'Add a voice line and captions. Label the clip as AI-made where you post it.' },
    ],
    faq: [
      {
        q: 'How do I keep the camera move of my clip?',
        a: 'Pick a video model that takes image, video and audio references in one job. The Lab marks them, and it keeps the camera move of your clip.',
      },
      {
        q: 'Can I use the famous fan characters?',
        a: 'Those designs belong to their artists. Use your own characters or Looptake’s originals, and credit any artist whose design you use with permission.',
      },
      {
        q: 'Do I need to label these clips?',
        a: 'Yes. Label them as AI-generated where the platform asks. Bilibili, Douyin and TikTok all have a label for this.',
      },
    ],
    related: [L.series, L.drama, L.music, L.models],
    close: 'Put your character on the street.',
  },
  {
    slug: 'ai-music-video',
    title: 'AI music videos, cut on the beat',
    metaTitle: 'AI Music Video Generator, Cut on the Beat | Looptake',
    metaDescription:
      'Make an AI music video from your track: shots planned to the tempo, the same artist in every scene and every cut on the beat. Start free.',
    lede: 'Start from the track. Looptake reads the tempo, plans the shots to it, keeps the same performer in every scene and lands every cut on the beat.',
    hero: musicClips,
    note: 'Every performer in these clips is AI-made.',
    sections: [
      {
        title: 'Music first. The beat sets the cuts.',
        body: [
          'Bring your own track or make one. The plan follows its tempo, so each shot ends on a beat and nothing needs dragging on a timeline.',
          'The pug courier below is one plan: a 118 BPM funk track, four 4-second shots of the same pug, cut on the beat, film look.',
        ],
        clips: musicClips.slice(0, 2),
      },
      {
        title: 'What makes it look like a real video',
        body: ['A music video lives on performance, rhythm and a look that holds.'],
        points: [
          { title: 'One performer', body: 'The artist is an Element, so the face holds across every scene.' },
          { title: 'Camera on the beat', body: 'Crash zooms, whip pans and orbits land where the music hits.' },
          { title: 'One look', body: '35 mm, VHS, anime cel or neon noir across the whole video.' },
        ],
      },
    ],
    examples: examplesOf(musicClips),
    examplesTitle: 'Clips cut to music',
    howToTitle: 'How to make an AI music video',
    steps: [
      { title: 'Add the track', body: 'Upload your song or make one. Looptake reads its tempo.' },
      { title: 'Cast the artist', body: 'Save the performer and the locations as Elements.' },
      { title: 'Plan the shots', body: 'One shot per phrase or per bar, drafted cheap first.' },
      { title: 'Cut on the beat', body: 'Each shot ends on a beat. Add the look, then export.' },
    ],
    faq: [
      {
        q: 'Can I use my own song?',
        a: 'Yes. Upload the audio and the plan follows its tempo. Use music you have the rights to.',
      },
      {
        q: 'How long can the video be?',
        a: 'As long as the track. Each shot runs up to 30 seconds, and the cut joins as many as the song needs.',
      },
      {
        q: 'Can the artist lip-sync?',
        a: 'Yes. Models with native audio and the lip-sync tools match the mouth to a vocal line.',
      },
    ],
    related: [L.series, L.drama, L.product, L.models],
    close: 'Drop the track. Get the video.',
  },
  {
    slug: 'ai-ugc-ads',
    title: 'AI UGC ads that look like posts',
    metaTitle: 'AI UGC Ads Generator for TikTok and Reels | Looptake',
    metaDescription:
      'Make AI UGC ads: a creator-style clip about your product, ten hooks per angle, cut for every feed and labelled as AI. Start free today.',
    lede: 'One product, ten hooks, every feed. Looptake writes the angle, casts an AI creator, shoots the clip with native sound and labels it as AI.',
    hero: ugcClips,
    note: 'Every person in these clips is AI-made. The products are invented.',
    sections: [
      {
        title: 'Test ten hooks, keep the winner.',
        body: [
          'A UGC ad works or fails in the first second. Make ten openings for one product, post them, and keep the one that holds.',
          'AI UGC is crowded, and real creators still reach more people. Make the ad honest: label the AI creator as AI and never present one as a real customer.',
        ],
        clips: ugcClips.slice(0, 2),
      },
      {
        title: 'Formats that work',
        body: ['Each one has a template: change the product, keep the shape.'],
        points: [
          { title: 'Reaction', body: 'The first try, on camera, in one take.' },
          { title: 'Testimonial', body: 'What changed, said to the phone.' },
          { title: 'Street interview', body: 'A stranger with a mic tries it on the spot.' },
          { title: 'Unboxing', body: 'The first look, straight out of the box.' },
        ],
      },
    ],
    examples: examplesOf(ugcClips),
    examplesTitle: 'UGC ads made with Looptake',
    howToTitle: 'How to make AI UGC ads',
    steps: [
      { title: 'Add the product', body: 'A photo and one line about it. Save it as an Element so it looks right in every shot.' },
      { title: 'Pick the angle', body: 'Problem first, reaction, testimonial or street interview. Ask for ten hooks.' },
      { title: 'Shoot the variants', body: 'Draft them cheap, then shoot the finals with native sound.' },
      { title: 'Cut for every feed', body: 'Captions, 9:16 and 1:1, the AI label. Export or post through ViceVox.' },
    ],
    faq: [
      {
        q: 'Are AI UGC ads allowed?',
        a: 'Yes, with a label. TikTok and Meta ask you to mark realistic AI content. Never present an AI person as a real customer.',
      },
      {
        q: 'Can I keep the same creator across ads?',
        a: 'Yes. Save the creator as an Element with a voice, and every ad uses the same face.',
      },
      {
        q: 'Can I run them as paid ads?',
        a: 'Yes. Paid plans include commercial use with no watermark. See [pricing](/pricing).',
      },
    ],
    related: [L.product, L.explainer, L.series, L.pricing],
    close: 'Ten hooks by lunch.',
  },
  {
    slug: 'ai-product-video',
    title: 'AI product videos from one photo',
    metaTitle: 'AI Product Video Generator From a Photo | Looptake',
    metaDescription:
      'Make AI product videos from one photo: hero shots, macro slow motion, trailers and promos with the real product in every frame. Start free.',
    lede: 'One product photo in. A promo, a hero shot and a trailer out, with the real product in every frame and a camera that moves like a commercial.',
    hero: productClips,
    note: 'Every person in these clips is AI-made. The products are invented.',
    sections: [
      {
        title: 'The product stays the product.',
        body: [
          'Save the product as an Element from one or a few photos. Every shot that mentions it gets the same references, so the label, the shape and the colour hold.',
          'Then give it a scene: a storm, a kitchen at night, a toaster that thinks it is in a blockbuster.',
        ],
        clips: productClips.slice(0, 2),
      },
      {
        title: 'Shots that sell',
        body: ['Pick a shot type, or let the plan choose one per beat.'],
        points: [
          { title: 'Hero shot', body: 'A slow push in, one light, the product alone.' },
          { title: 'Macro', body: 'Slow motion, drops, steam and texture.' },
          { title: 'In use', body: 'A person, a reaction, the result.' },
          { title: 'Trailer', body: 'Four cuts that build, then the name.' },
        ],
      },
    ],
    examples: examplesOf(productClips),
    examplesTitle: 'Product clips made with Looptake',
    howToTitle: 'How to make an AI product video',
    steps: [
      { title: 'Save the product', body: 'Upload a clean photo. Looptake saves it as an Element.' },
      { title: 'Pick the shots', body: 'Hero, macro, in use or trailer. Draft each one cheap first.' },
      { title: 'Shoot the finals', body: 'Each shot on the model that suits it, with native sound where it helps.' },
      { title: 'Cut and resize', body: 'Join the shots, add music and the name, export 9:16, 1:1 and 16:9.' },
    ],
    faq: [
      {
        q: 'Do I need a studio photo?',
        a: 'No. A clear phone photo on a plain background works. More angles give the model more to hold on to.',
      },
      {
        q: 'Can I use the videos commercially?',
        a: 'Yes, on every paid plan, with no watermark. See [pricing](/pricing).',
      },
      {
        q: 'Which models are best for product shots?',
        a: 'It depends on the shot. Compare one prompt on several models at once in the Lab and keep the best take.',
      },
    ],
    related: [L.ugc, L.explainer, L.music, L.models],
    close: 'One photo. A whole campaign.',
  },
  {
    slug: 'explainer-videos',
    title: 'Explainer videos that people finish',
    metaTitle: 'AI Explainer Video Maker With Narration | Looptake',
    metaDescription:
      'Make AI explainer videos: a script with a hook, narration, scenes that show each point, and captions timed to each word. Start free.',
    lede: 'A fact, a step or a story, told in under a minute. Looptake writes the script with a hook, narrates it, shows every point on screen and times the captions to each word.',
    hero: explainerClips,
    note: 'Every person and animal in these clips is AI-made.',
    sections: [
      {
        title: 'Show the point. Do not just say it.',
        body: [
          'A good explainer has a picture for every sentence. Looptake plans one shot per point and keeps the narrator, the look and the captions the same across the video.',
          'Formats that hold attention: the hushed nature narrator, the live reporter, the street interview.',
        ],
        clips: explainerClips.slice(0, 2),
      },
      {
        title: 'What goes into one',
        body: ['Every part is a step in the production, and every step can be redone alone.'],
        points: [
          { title: 'Hook', body: 'The first line gives the viewer a reason to stay.' },
          { title: 'Narration', body: 'A voice in any of many languages, or your own cloned voice.' },
          { title: 'Scenes', body: 'One shot per point, drafted cheap first.' },
          { title: 'Captions', body: 'Timed to each spoken word, burned in.' },
        ],
      },
    ],
    examples: examplesOf(explainerClips),
    examplesTitle: 'Narrated clips made with Looptake',
    howToTitle: 'How to make an AI explainer video',
    steps: [
      { title: 'Write the topic', body: 'One line: what the viewer should know at the end.' },
      { title: 'Approve the script', body: 'A hook, the points and the close. Edit any line.' },
      { title: 'Shoot the scenes', body: 'One shot per point, with the narrator’s voice.' },
      { title: 'Caption and export', body: 'Word-timed captions, then MP4 or a post through ViceVox.' },
    ],
    faq: [
      {
        q: 'Can I use my own voice?',
        a: 'Yes. Clone your voice once with a speech model that supports it, then narrate every video with it.',
      },
      {
        q: 'Can I make the same explainer in other languages?',
        a: 'Yes. Translate the script and dub the narration. The captions follow the new language.',
      },
      {
        q: 'How long should an explainer be?',
        a: 'Under a minute for a feed. The hook decides if anyone sees the rest.',
      },
    ],
    related: [L.series, L.ugc, L.product, L.agent, L.pricing],
    close: 'Explain it in a minute.',
  },
];

export function useCaseBySlug(slug: string): FamilyPage {
  const found = USE_CASES.find((u) => u.slug === slug);
  if (!found) throw new Error(`usecases.ts: no use case "${slug}"`);
  return found;
}
