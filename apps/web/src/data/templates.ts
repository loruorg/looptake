/**
 * The free planning templates. A template is a table (a CSV) or a document (a text file), and each has
 * a filled example. The page and the download are built from the same rows.
 */
import type { FamilyLink } from './family';
import type { FaqEntry } from '../lib/schema';
import type { PageSeed } from './types';

interface Shared extends PageSeed {
  readonly name: string;
  readonly blurb: string;
  readonly exampleTitle: string;
  readonly exampleLede: string;
  readonly steps: readonly { readonly title: string; readonly body: string }[];
  readonly advice: { readonly title: string; readonly body: readonly string[] };
  readonly faq: readonly FaqEntry[];
  readonly related: readonly FamilyLink[];
}

export interface TableTemplate extends Shared {
  readonly kind: 'table';
  readonly columns: readonly { readonly name: string; readonly help: string }[];
  readonly example: readonly (readonly string[])[];
  /** Stills shown over the example, in order. */
  readonly stills?: readonly { readonly src: string; readonly alt: string }[];
}

export interface DocumentTemplate extends Shared {
  readonly kind: 'document';
  readonly fields: readonly { readonly name: string; readonly help: string; readonly example: string }[];
}

export type Template = TableTemplate | DocumentTemplate;

/** Empty rows in a downloaded table. */
const BLANK_ROWS = 20;

const link = (slug: string, title: string, blurb: string): FamilyLink => ({ href: `/templates/${slug}`, title, blurb });

const T = {
  shots: link('shot-list', 'Shot list template', 'One row for each shot.'),
  board: link('storyboard', 'Storyboard template', 'One still for each shot.'),
  bible: link('series-bible', 'Series bible template', 'Cast, places and rules of a series.'),
  brief: link('ugc-brief', 'UGC brief template', 'What a creator or a model must know.'),
};

const DROP_IT = 'Drop it is a 42-second museum chase in six scenes that we made in Looptake.';

const STILLS = [
  'Two girls lie on a museum floor beside a bone, a third looks at them, and a T. rex skeleton looks at the bone',
  'CCTV of a marble hall: two girls slide away on the bone, the skeleton runs after them',
  'The crew in an elevator. The skeleton stands in the open doors',
  'Inside the elevator, one girl holds the bone and the skeleton stands over her',
  'The bone flies over the museum steps, the skeleton looks after it, five girls wait at a taxi',
  'The five of the crew on the back seat of a taxi with the bone, a skull in the rear window',
].map((alt, i) => ({ src: `/media/cast/scene-${i + 1}.webp`, alt }));

export const TEMPLATES: readonly Template[] = [
  {
    kind: 'table',
    slug: 'shot-list',
    name: 'Shot list',
    blurb: 'One row for each shot: size, camera, action, sound and seconds.',
    title: 'Free shot list template',
    metaTitle: 'Free Shot List Template for Film and AI Video (CSV)',
    metaDescription:
      'A free shot list template as a CSV for Google Sheets or Excel, with a filled example of six scenes, and the columns that an AI video shoot needs. No sign-up.',
    lede: 'A shot list says what each shot must show before you film it or generate it. This one opens in Google Sheets, Excel and Numbers. No sign-up.',
    columns: [
      { name: 'Shot', help: 'A number. Use 3A and 3B when you add one later.' },
      { name: 'Scene', help: 'Place and time of day.' },
      { name: 'Size', help: 'Wide, medium, close or extreme close.' },
      { name: 'Camera', help: 'Where it is and how it moves. "Still" is an answer.' },
      { name: 'Action', help: 'One thing that happens. Two actions are two shots.' },
      { name: 'Sound', help: 'The line, the effect or the music.' },
      { name: 'Seconds', help: 'How long the shot stays in the cut.' },
      { name: 'References', help: 'The character, place and product sheets that the shot needs.' },
    ],
    example: [
      ['1', 'Museum hall, day', 'Wide', 'Exhibit camera, still', 'Two of the crew pull a bone off a T. rex skeleton. The skull turns', '"Put it back."', '10', 'Three of the crew, skeleton, bone'],
      ['2', 'Marble corridor', 'Wide', 'CCTV, still, from above', 'They slide away on the bone, the skeleton runs after them', '"LEAN LEFT!" Claws on marble', '6', 'Two of the crew, skeleton, bone'],
      ['3', 'Elevator, outside', 'Medium', 'The guard’s body camera, runs', 'The crew runs in, the doors close on a snout', '"Room for four!" "Oh, no."', '7', 'Whole crew, skeleton'],
      ['4', 'Elevator, inside', 'Medium', 'Elevator camera, still', 'She holds up the bone and the skeleton sits down', '"Sit?" The music stops', '6', 'Whole crew, skeleton, bone'],
      ['5', 'Museum steps, day', 'Wide', 'A tourist’s phone, shaky', 'She throws the bone and the skeleton goes after it', '"FETCH!"', '7', 'Whole crew, skeleton, taxi'],
      ['6', 'Taxi, day', 'Medium', 'Dashboard camera, still', 'The bone falls through the roof. A skull fills the rear window', '"Can we keep him?"', '6', 'Whole crew, skeleton, bone'],
    ],
    exampleTitle: 'A filled example',
    exampleLede: `${DROP_IT} Each scene has another kind of camera, and the shot list is where that was decided.`,
    steps: [
      { title: 'Fill the Action column first', body: 'Read the script and write one line for each thing that we must see.' },
      { title: 'Choose the size and the camera', body: 'Change one of the two at each cut, or the cut looks like a mistake. The [camera moves](/camera-moves) page shows each move on a clip.' },
      { title: 'Add up the seconds', body: 'If the total is longer than the video, cut shots now. The [script timer](/script-timer) checks the lines.' },
      { title: 'Mark the references', body: 'List the sheets each shot needs. In AI video a missing reference is the usual reason for a new face.' },
    ],
    advice: {
      title: 'What is different for AI video',
      body: [
        'Models make short clips, so plan shots of 3 to 8 seconds with one action each. A long take with three beats is better as three shots.',
        'You do not need to film in the order of locations. Generate the hardest shot first. If it does not work, you can change the story while that is still cheap.',
        'Write the camera even when it does not move. Video models like to drift, and "still" in the prompt keeps them in place.',
      ],
    },
    faq: [
      { q: 'What is a shot list?', a: 'A table with one row for each shot of a video. It says what we see, from where, for how long and with what sound.' },
      { q: 'How do I open it in Google Sheets?', a: 'Download the CSV. In Google Sheets, choose File, Import, Upload, and pick the file.' },
      { q: 'What is the difference between a shot list and a storyboard?', a: 'A shot list is words, a storyboard is pictures. Most people write the list first and draw only the shots that are hard to describe. See the [storyboard template](/templates/storyboard).' },
      { q: 'Can AI write the shot list?', a: 'Yes. In Looptake, the Director agent turns an idea or a script into shots, and you edit them before anything is generated. See [how it works](/how-it-works).' },
    ],
    related: [T.board, T.bible, { href: '/camera-moves', title: 'Camera moves', blurb: '57 moves with a clip or an example prompt.' }, { href: '/ai-video-cost', title: 'AI video cost', blurb: 'What the shots on your list cost.' }],
  },
  {
    kind: 'table',
    slug: 'storyboard',
    name: 'Storyboard',
    blurb: 'One still for each shot, with the camera, the line and a place to approve it.',
    title: 'Free storyboard template',
    metaTitle: 'Free Storyboard Template for AI Video (CSV) | Looptake',
    metaDescription:
      'A free storyboard template for AI video: one row per frame with the still, the camera, the line and the seconds. With a filled example in pictures. No sign-up.',
    lede: 'A storyboard shows each shot as one picture before you pay for the video. This template lists the frames, and links each one to its still. No sign-up.',
    columns: [
      { name: 'Frame', help: 'The number of the shot.' },
      { name: 'Still', help: 'A link to the picture or its file name.' },
      { name: 'What we see', help: 'Who is where, and what they do.' },
      { name: 'Camera', help: 'Size, angle and move.' },
      { name: 'Line or sound', help: 'What we hear during the frame.' },
      { name: 'Seconds', help: 'Its length in the cut.' },
      { name: 'Approved', help: 'Yes, or what to change.' },
    ],
    example: [
      ['1', 'scene-1', 'The bone comes off the skeleton, and the skull turns to look', 'Wide, exhibit camera', '"Put it back."', '10', 'Yes'],
      ['2', 'scene-2', 'Two of the crew ride the bone, the skeleton runs after them', 'Wide, CCTV from above', '"LEAN LEFT!"', '6', 'Yes'],
      ['3', 'scene-3', 'The skeleton stands in the doors of the elevator', 'Medium, the guard’s body camera', '"Room for four!"', '7', 'Yes'],
      ['4', 'scene-4', 'One of the crew shows it the bone', 'Medium, elevator camera', '"Sit?" The music stops', '6', 'Yes'],
      ['5', 'scene-5', 'The bone flies over the steps', 'Wide, a tourist’s phone', '"FETCH!"', '7', 'Yes'],
      ['6', 'scene-6', 'Five on the back seat, a skull in the rear window', 'Medium, dashboard camera', '"Can we keep him?"', '6', 'Yes'],
    ],
    stills: STILLS,
    exampleTitle: 'A filled example, in pictures',
    exampleLede: `${DROP_IT} These are its six frames, in order.`,
    steps: [
      { title: 'Make one still for each shot', body: 'Draw it, photograph it or generate it. A rough picture is enough to see if the cut works.' },
      { title: 'Look at them in a row', body: 'Read only the pictures. If you cannot follow the story without the words, a frame is missing.' },
      { title: 'Fix the framing here', body: 'A new still costs a few cents or a minute. A new video take costs much more.' },
      { title: 'Use the still as the first frame', body: 'Upload it for [image to video](/blog/image-to-video-prompts), and the shot starts exactly as you approved it.' },
    ],
    advice: {
      title: 'Draw less, decide more',
      body: [
        'A storyboard is for decisions: who is on which side, how close we are, where they look. Keep people on the same side of the frame from shot to shot, or viewers lose track of who talks to whom.',
        'For vertical video, leave the top and the bottom calm. The apps put their buttons and text there. The [safe zone checker](/safe-zone-checker) shows where.',
      ],
    },
    faq: [
      { q: 'What should a storyboard include?', a: 'A picture for each shot, the camera, the line or sound, and the length. Add a column for approval when more than one person decides.' },
      { q: 'How many frames do I need?', a: 'One for each shot. A 60-second video often has 10 to 20 shots. Add a second frame when the camera ends in a very different place.' },
      { q: 'Can AI make the storyboard?', a: 'Yes. The [AI storyboard generator](/apps/ai-storyboard-generator) makes 8 frames from one line. In a production, Looptake draws a still for each shot with your own characters.' },
      { q: 'Is the template free to use at work?', a: 'Yes, and to share and change.' },
    ],
    related: [T.shots, T.bible, { href: '/apps/ai-storyboard-generator', title: 'AI storyboard generator', blurb: '8 frames from one line.' }, { href: '/productions', title: 'Productions', blurb: 'From the board to the finished cut.' }],
  },
  {
    kind: 'document',
    slug: 'series-bible',
    name: 'Series bible',
    blurb: 'The premise, the cast, the places and the rules, for episode 1 and episode 20.',
    title: 'Free series bible template',
    metaTitle: 'Free Series Bible Template for AI Series | Looptake',
    metaDescription:
      'A free series bible template for AI series and micro-dramas: premise, tone, cast, places, rules and an episode log, with a filled example. No sign-up.',
    lede: 'A series bible keeps the facts of your story in one place, so that episode 20 agrees with episode 1. Fill it once, and give it to each writer, editor or AI agent.',
    fields: [
      { name: 'Premise', help: 'Who wants what, and what stops them, in one or two sentences.', example: 'Five friends steal one thing in each episode, and it always wants to come along.' },
      { name: 'Tone', help: 'Three words, and one thing it never is.', example: 'Fast, silly, warm. Never cruel: nobody gets hurt.' },
      { name: 'Format', help: 'Length, shape and how often it comes out.', example: '40 to 60 seconds, vertical, one a week.' },
      { name: 'Cast', help: 'For each person: name, look, voice, what they want, what they never do.', example: 'The careful one. Long orange hair, a flower, a polite voice. Wants to put it back. Never raises her voice.' },
      { name: 'Places', help: 'The sets that come back, with light and time of day.', example: 'The taxi: yellow, black leather seats, an open roof, always day.' },
      { name: 'Props', help: 'Objects that people must recognise.', example: 'The bone, as long as a girl is tall, with a chipped red museum tag.' },
      { name: 'Camera rules', help: 'How this series is filmed.', example: 'Each scene is filmed by a device that is in the story: a phone, CCTV, a dashboard camera.' },
      { name: 'Running jokes', help: 'What repeats, and how it changes.', example: '"Put it back." Nobody ever does.' },
      { name: 'Shape of an episode', help: 'The beats that each episode has.', example: 'The theft, the owner wakes up, the chase, the trick, the ride home.' },
      { name: 'Episode log', help: 'For each episode: what happened, what changed, what is still open.', example: '1. Drop it. They have the bone. The skeleton follows the taxi. The museum has their faces.' },
    ],
    exampleTitle: 'A filled example',
    exampleLede: `${DROP_IT} This is how its bible could look for a second episode.`,
    steps: [
      { title: 'Write the premise and the tone', body: 'If you cannot say it in two sentences, the first episode will not say it either.' },
      { title: 'Make a sheet for each person and place', body: 'Words are not enough for a model. See [character, set and prop sheets](/blog/character-set-prop-sheets).' },
      { title: 'Set the rules', body: 'A few fixed things, such as the camera or the shape of an episode, make a series easy to recognise.' },
      { title: 'Update the log after each episode', body: 'Two lines are enough. The next script starts from them.' },
    ],
    advice: {
      title: 'Why AI series need one more than TV does',
      body: [
        'A film crew remembers the red scarf. A model starts each shot with no memory, so what is not written down or attached as a picture changes.',
        'Keep looks out of the script. Put them in the bible and in the sheets, and use only the name in the lines and prompts. Then a haircut changes in one place.',
        'In Looptake, a series has this bible built in. The Director agent reads it before it writes an episode, and the cast comes from your [Elements](/use-cases/consistent-characters).',
      ],
    },
    faq: [
      { q: 'What is a series bible?', a: 'The reference document of a series: the premise, the tone, the characters, the places and the rules. Writers use it to keep episodes consistent.' },
      { q: 'How long should it be?', a: 'For a short vertical series, one to three pages. Add to it when a question comes up twice.' },
      { q: 'Do I need one for a micro-drama?', a: 'Yes, more than for a single film. A season has dozens of short episodes, and people watch them in a row, so they notice each mistake. See [AI micro-drama](/use-cases/ai-micro-drama).' },
      { q: 'Can I give it to an AI agent?', a: 'Yes. It is plain text, so you can paste it into a chat or attach it. Agents can also run your productions through the [MCP server](/developers/docs/mcp).' },
    ],
    related: [T.shots, T.board, { href: '/use-cases/ai-series', title: 'AI series', blurb: 'One cast, many episodes.' }, { href: '/use-cases/consistent-characters', title: 'Consistent characters', blurb: 'The same face in every shot.' }],
  },
  {
    kind: 'document',
    slug: 'ugc-brief',
    name: 'UGC brief',
    blurb: 'The claim, the hooks, the shots and the limits, for a creator or for a model.',
    title: 'Free UGC brief template',
    metaTitle: 'Free UGC Brief Template, With an Example | Looptake',
    metaDescription:
      'A free UGC brief template for creators and AI UGC: one claim, hooks to test, shots to show, words to avoid, sizes and labels, with a filled example.',
    lede: 'A UGC brief tells a creator what the ad must prove, and leaves the rest to them. The same page works as the brief for an AI UGC ad.',
    fields: [
      { name: 'Product', help: 'What it is, in the words of a customer. Add a link and photos.', example: 'A very hot sauce with a dragon on the bottle.' },
      { name: 'One claim', help: 'The one thing that people should remember. Add your proof.', example: 'It is hotter than you think.' },
      { name: 'Who it is for', help: 'One person, with a moment in their day.', example: 'Someone who says "that is not spicy" at each dinner.' },
      { name: 'Hooks to test', help: 'Three to five first lines. Change only the hook between versions.', example: '"They said one drop." / "Do not do this near a plant." / "I was wrong about this sauce."' },
      { name: 'Must show', help: 'The shots that sell it.', example: 'The label, close. The first bite. The face two seconds later.' },
      { name: 'Must not say', help: 'Claims you cannot prove, competitor names, health promises.', example: 'No health claims. Do not say "the hottest in the world".' },
      { name: 'Length and sizes', help: 'Seconds, and one line for each feed.', example: '10 to 15 seconds. 9:16 for TikTok and Reels, 4:5 for the feed.' },
      { name: 'Words on screen', help: 'Captions, price, offer, and where they may sit.', example: 'Captions on. Nothing in the lowest quarter of the frame.' },
      { name: 'Label', help: 'Paid partnership, AI-generated, or both.', example: 'AI-generated. The person does not exist.' },
      { name: 'Usage', help: 'Where you will run it, for how long, and if you may edit it.', example: 'Paid ads on TikTok and Meta for 3 months, edits allowed.' },
    ],
    exampleTitle: 'A filled example',
    exampleLede: 'The sauce does not exist. We made the ad for it in Looptake.',
    steps: [
      { title: 'Start with one claim', body: 'If you have three, make three briefs. An ad with three claims has none.' },
      { title: 'Write the hooks yourself', body: 'They decide most of the result. The [hook analyzer](/hook-analyzer) scores each one.' },
      { title: 'Leave room', body: 'List what must be in the video and what must not. A creator knows how to say the rest.' },
      { title: 'Agree on usage and price', body: 'Paid usage costs extra. The [UGC rate calculator](/ugc-rate-calculator) shows what is fair.' },
    ],
    advice: {
      title: 'When the creator is a model',
      body: [
        'The brief stays the same, but the shots need more words. Say where the person stands, what is behind them and how the phone is held.',
        'Send real product photos. A model that has only the name of the product invents the label.',
        'Do not present an AI person as a customer, and do not invent a review. Say what the product does, and label the video as AI. See [how to make and test AI UGC ads](/blog/ai-ugc-ads).',
      ],
    },
    faq: [
      { q: 'What is a UGC brief?', a: 'A one-page document that tells a creator what the video must show, prove and avoid, plus the sizes, the deadline and the usage rights.' },
      { q: 'How long should a UGC brief be?', a: 'One page. If a creator has to scroll, the claim gets lost.' },
      { q: 'Should I write the script for the creator?', a: 'Write the hooks and the claim. A full script often sounds read. For AI UGC you do need the full script, about 60 words for 25 seconds.' },
      { q: 'Can I make the ad from the brief with AI?', a: 'Yes. Paste the claim and the product photo in Looptake, and it writes ten hooks and cuts one ad for each feed size. See [AI UGC ads](/use-cases/ai-ugc-ads).' },
    ],
    related: [T.shots, { href: '/use-cases/ai-ugc-ads', title: 'AI UGC ads', blurb: 'From a product photo to ten hooks.' }, { href: '/ugc-rate-calculator', title: 'UGC rate calculator', blurb: 'What a job is worth.' }, { href: '/blog/ai-ugc-generator', title: 'How to choose an AI UGC generator', blurb: 'Seven questions and a short trial.' }],
  },
];

export const downloadHref = (template: Template): string =>
  `/templates/${template.slug}.${template.kind === 'table' ? 'csv' : 'txt'}`;

const cell = (value: string): string => (/[",\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value);
const line = (values: readonly string[]): string => values.map(cell).join(',');

/** The CSV of a table: the header, what goes in each column, and empty numbered rows. */
export function tableCsv(template: TableTemplate): string {
  const blank = Array.from({ length: BLANK_ROWS }, (_, i) => [String(i + 1), ...template.columns.slice(1).map(() => '')]);
  const rows = [template.columns.map((column) => column.name), template.columns.map((column) => column.help), ...blank];
  return `${rows.map(line).join('\r\n')}\r\n`;
}

/** The text file of a document: each field, what goes in it, and room to write. */
export function documentText(template: DocumentTemplate): string {
  const fields = template.fields.map(({ name, help }) => `${name.toUpperCase()}\n(${help})\n\n\n`);
  return `${template.name.toUpperCase()}\nFree template from https://looptake.com/templates/${template.slug}\n\n${fields.join('\n')}`;
}
