/**
 * The Lab's clip tools and the influencer builder, as the browser sends them: the caption looks,
 * the line editor (split, merge, retime, check), what caption, remix and face swap refuse before
 * Run, the exact body each one posts, and the description a character sheet is rendered from.
 *
 * The wire names are the shared contract's. The consent sentence is asserted whole, because the
 * API stores it as the person's words.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  CAPTION_STYLES,
  CHARACTER_TYPES,
  EMPTY_INFLUENCER,
  EMPTY_TOOLS,
  FACESWAP_CONSENT,
  INFLUENCER_TRAITS,
  MAX_BATCH,
  MAX_CAPTION_CHARS,
  MAX_CAPTION_LINES,
  TOOL_KINDS,
  TOOL_MAX_SECONDS,
  addLine,
  captionLook,
  checkLines,
  cleanLines,
  clipLength,
  describeInfluencer,
  editLine,
  findTranscript,
  formatTime,
  https,
  influencerBlocked,
  influencerSheet,
  sheetCount,
  isActive,
  isHexColour,
  isToolKind,
  mergeLines,
  parseTime,
  randomInfluencer,
  retimeLine,
  splitLine,
  timedWords,
  toItem,
  toRun,
  toolBlocked,
  toolBody,
  toolSettings,
} from '../../src/lib/lab';
import type { CaptionLine, InfluencerFields, LabRun, ToolFields } from '../../src/lib/lab';
import { RUN_KINDS } from '../../src/lib/director';
import { assertLabel, assertSentence } from '../helpers';

const CLIP = 'https://cdn.looptake.com/media/clip.mp4';
const PICTURE = 'https://cdn.looptake.com/media/face.png';

/** A transcribed line with its own word times. */
const HEARD: CaptionLine = {
  start: 1,
  end: 3,
  text: 'Hola a todos amigos',
  words: [
    { text: 'Hola', start: 1, end: 1.4 },
    { text: 'a', start: 1.5, end: 1.6 },
    { text: 'todos', start: 1.7, end: 2.2 },
    { text: 'amigos', start: 2.3, end: 2.9 },
  ],
};

/* ── caption looks ─────────────────────────────────────────────────────── */

test('there are ten caption styles with the wire names, unique, each with its two colours', () => {
  assert.deepEqual(
    CAPTION_STYLES.map((style) => style.id),
    ['highlight', 'pop', 'bounce', 'typewriter', 'outline', 'box', 'glass', 'gradient', 'neon', 'minimal'],
  );
  for (const style of CAPTION_STYLES) {
    assertLabel(style.name, `${style.id} name`);
    assertSentence(style.summary, `${style.id} summary`);
    assert.ok(isHexColour(style.color) && isHexColour(style.accent), style.id);
  }
  assert.deepEqual(
    CAPTION_STYLES.filter((style) => style.timed).map((style) => style.id),
    ['highlight', 'pop', 'bounce', 'typewriter'],
  );
});

test('a look starts at the style’s own colours, at the bottom, medium size', () => {
  assert.deepEqual(captionLook(), { style: 'highlight', position: 'bottom', size: 'm', color: '#ffffff', accent: '#ffd400' });
  assert.deepEqual(captionLook('neon'), { style: 'neon', position: 'bottom', size: 'm', color: '#ffffff', accent: '#2ee6ff' });
  assert.deepEqual(EMPTY_TOOLS.look, captionLook());
});

test('a colour is #rrggbb and nothing shorter or longer', () => {
  assert.ok(isHexColour('#A0b1c2'));
  for (const bad of ['#fff', 'ffffff', '#ffffff0', '#ggg000', '']) assert.equal(isHexColour(bad), false, bad);
});

/* ── the line editor ───────────────────────────────────────────────────── */

test('a split cuts between two words’ times and keeps each half’s own words', () => {
  const [first, second] = splitLine([HEARD], 0);
  assert.deepEqual(first, { start: 1, end: 1.6, text: 'Hola a', words: HEARD.words?.slice(0, 2) });
  assert.deepEqual(second, { start: 1.7, end: 3, text: 'todos amigos', words: HEARD.words?.slice(2) });
  assert.deepEqual(splitLine([HEARD], 0, 1).map((line) => line.text), ['Hola', 'a todos amigos']);
  assert.deepEqual(splitLine([HEARD], 0, 99).map((line) => line.text), ['Hola a todos', 'amigos'], 'the cut is clamped');
});

test('a line without word times splits by length, and one word does not split', () => {
  const lines = splitLine([{ start: 0, end: 3, text: 'ab cdef' }], 0);
  assert.deepEqual(lines, [
    { start: 0, end: 1, text: 'ab' },
    { start: 1, end: 3, text: 'cdef' },
  ]);
  const one = [{ start: 0, end: 1, text: 'Hi' }];
  assert.deepEqual(splitLine(one, 0), one);
  assert.deepEqual(splitLine(one, 5), one, 'no such line');
});

test('a merge spans both lines and joins their words, and the last line has nothing to merge', () => {
  const split = splitLine([HEARD], 0);
  assert.deepEqual(mergeLines(split, 0), [HEARD]);
  const plain = mergeLines([{ start: 0, end: 1, text: 'One' }, { start: 1.2, end: 2, text: ' two ' }], 0);
  assert.deepEqual(plain, [{ start: 0, end: 2, text: 'One two' }]);
  assert.deepEqual(mergeLines(plain, 0), plain);
});

test('retiming keeps word times that still fit and drops the rest', () => {
  assert.deepEqual(retimeLine([HEARD], 0, { start: 0.5 })[0].words, HEARD.words);
  const cut = retimeLine([HEARD], 0, { end: 2.5 })[0];
  assert.equal(cut.end, 2.5);
  assert.equal(cut.words, undefined, 'amigos ends at 2.9');
  assert.equal(retimeLine([HEARD], 0, { start: -1 })[0].start, 0, 'never before the clip');
  assert.equal(retimeLine([HEARD], 0, { start: 1.23456 })[0].start, 1.235, 'to the millisecond');
  assert.equal(retimeLine([HEARD], 0, { start: Number.NaN })[0].start, 1);
});

test('edited text keeps its word times only while they still spell it', () => {
  assert.deepEqual(editLine([HEARD], 0, 'Hola a todos amigos ')[0].words, HEARD.words, 'a trailing space is typing');
  const changed = editLine([HEARD], 0, 'Hola a todas amigos')[0];
  assert.equal(changed.text, 'Hola a todas amigos');
  assert.equal(changed.words, undefined);
});

test('a preview lights the words by their own times, else by their length', () => {
  assert.deepEqual(timedWords(HEARD), HEARD.words);
  assert.deepEqual(timedWords({ start: 2, end: 5, text: 'ab  cdef' }), [
    { text: 'ab', start: 2, end: 3 },
    { text: 'cdef', start: 3, end: 5 },
  ]);
  assert.deepEqual(timedWords({ start: 0, end: 1, text: ' ' }), []);
});

test('a new line follows the last one and stops at the clip’s end', () => {
  assert.deepEqual(addLine([]), [{ start: 0, end: 2, text: '' }]);
  assert.deepEqual(addLine([HEARD], 4).at(-1), { start: 3, end: 4, text: '' });
  assert.deepEqual(addLine([HEARD]).at(-1), { start: 3, end: 5, text: '' });
});

test('lines are checked in order, and each reason names its line in a sentence', () => {
  assert.equal(checkLines([]), null, 'no lines means transcribe');
  assert.equal(checkLines([HEARD], 10), null);
  const cases: [CaptionLine[], number, string][] = [
    [[{ start: 0, end: 1, text: '  ' }], 0, 'Line 1 has no text.'],
    [[{ start: 0, end: 1, text: 'x'.repeat(MAX_CAPTION_CHARS + 1) }], 0, 'Line 1 is longer than 200 characters.'],
    [[{ start: 2, end: 2, text: 'Hi' }], 0, 'Line 1 ends before it starts.'],
    [[HEARD, { start: 2, end: 4, text: 'Hi' }], 1, 'Line 2 starts before line 1 ends.'],
    [[{ start: 12, end: 13, text: 'Hi' }], 0, 'Line 1 starts after the clip ends.'],
  ];
  for (const [lines, index, message] of cases) {
    assert.deepEqual(checkLines(lines, 10), { index, message });
    assertSentence(message, message);
  }
  const many = Array.from({ length: MAX_CAPTION_LINES + 1 }, (_, n) => ({ start: n, end: n + 1, text: 'a' }));
  assert.deepEqual(checkLines(many), { index: -1, message: 'Burn 600 lines at most.' });
});

test('lines are sent trimmed, to the millisecond, with words only when they fit', () => {
  const sent = cleanLines([{ ...HEARD, text: ' Hola a todos amigos ', start: 1.00049 }, { start: 3, end: 4, text: 'x', words: [] }]);
  assert.deepEqual(sent[0], { ...HEARD, start: 1 });
  assert.deepEqual(sent[1], { start: 3, end: 4, text: 'x' });
});

test('times read and print as minutes, seconds and hundredths', () => {
  assert.equal(formatTime(3.42), '0:03.42');
  assert.equal(formatTime(65.1), '1:05.10');
  assert.equal(formatTime(-2), '0:00.00');
  assert.equal(parseTime('1:05.1'), 65.1);
  assert.equal(parseTime(' 3 '), 3);
  assert.equal(parseTime('0:03.425'), 3.425);
  for (const bad of ['1:75', 'abc', '', '1:2:3', '-1']) assert.equal(parseTime(bad), null, bad);
});

/* ── reading a caption item ────────────────────────────────────────────── */

test('a caption item reads its transcript in seconds, or in milliseconds', () => {
  const item = toItem({
    id: 'i1',
    model: 'openai/whisper-large-v3-turbo',
    status: 'succeeded',
    transcript: {
      language: 'es',
      lines: [
        { start: 1, end: 3, text: 'Hola a todos', words: [{ text: 'Hola', start: 1, end: 1.4 }, { text: 7 }] },
        { startMs: 3000, endMs: 4500, text: 'Adiós' },
        { start: 5, text: 'no end' },
      ],
    },
  });
  assert.deepEqual(item?.transcript, {
    language: 'es',
    lines: [
      { start: 1, end: 3, text: 'Hola a todos', words: [{ text: 'Hola', start: 1, end: 1.4 }] },
      { start: 3, end: 4.5, text: 'Adiós' },
    ],
  });
  assert.equal(toItem({ id: 'i2', model: 'm', transcript: { lines: [] } })?.transcript, null);
  assert.equal(toItem({ id: 'i3', model: 'm' })?.transcript, null);
});

test('a take reads its liked mark and its last download, and anything else as neither', () => {
  const item = toItem({ id: 'i1', model: 'm', status: 'succeeded', liked: true, downloadedAt: '2026-10-30T09:05:00Z' });
  assert.equal(item?.liked, true);
  assert.equal(item?.downloadedAt, '2026-10-30T09:05:00Z');
  const bare = toItem({ id: 'i2', model: 'm', liked: 'yes', downloadedAt: 7 });
  assert.equal(bare?.liked, false);
  assert.equal(bare?.downloadedAt, null);
});

test('a run keeps the three new kinds, and the newest caption run with a transcript is found', () => {
  for (const kind of ['caption', 'remix', 'faceswap']) assert.equal(toRun({ id: 'r', kind })?.kind, kind);
  const caption = toRun({
    id: 'r2',
    kind: 'caption',
    items: [{ id: 'i2', model: 'm', status: 'succeeded', transcript: { lines: [{ start: 0, end: 1, text: 'Hi' }] } }],
  });
  const older = toRun({
    id: 'r1',
    kind: 'caption',
    items: [{ id: 'i1', model: 'm', status: 'succeeded', transcript: { lines: [{ start: 0, end: 1, text: 'Old' }] } }],
  });
  const remix = toRun({ id: 'r3', kind: 'remix', items: [{ id: 'i3', model: 'm', status: 'running' }] });
  assert.ok(caption && older && remix);
  assert.equal(isActive(remix.status), true);
  const found = findTranscript([null, remix, caption, older], (id) => (id === 'r2' ? CLIP : null));
  assert.deepEqual(found, {
    runId: 'r2',
    itemId: 'i2',
    source: CLIP,
    transcript: { language: null, lines: [{ start: 0, end: 1, text: 'Hi' }] },
  });
  assert.equal(findTranscript([remix as LabRun], () => null), null);
});

/* ── what each tool refuses and sends ──────────────────────────────────── */

const tools = (patch: Partial<ToolFields>): ToolFields => ({ ...EMPTY_TOOLS, ...patch });

test('the tools are caption, remix and face swap, all of them run kinds', () => {
  assert.deepEqual(TOOL_KINDS, ['caption', 'remix', 'faceswap']);
  for (const kind of TOOL_KINDS) assert.ok(RUN_KINDS.includes(kind) && isToolKind(kind), kind);
  assert.equal(isToolKind('edit'), false);
  assert.deepEqual(TOOL_MAX_SECONDS, { caption: 300, remix: 30, faceswap: 30 });
});

test('an upload’s length is the file’s own, else the measured one, in whole seconds rounded up', () => {
  assert.equal(clipLength(7.2, null), 8);
  assert.equal(clipLength(8.0004, 12_000), 8, 'a read a hair past a second is that second');
  assert.equal(clipLength(null, 12_500), 13);
  assert.equal(clipLength(0.2, null), 1);
  assert.equal(clipLength(Number.NaN, 4_000), 4);
  assert.equal(clipLength(null, null), null);
  assert.equal(clipLength(0, 0), null);
});

test('every tool needs the clip and its length first', () => {
  for (const kind of TOOL_KINDS) {
    assert.equal(toolBlocked(kind, EMPTY_TOOLS, { url: 'http://x.test/a.mp4', seconds: 5 }), 'Add the source clip URL.');
    const max = TOOL_MAX_SECONDS[kind];
    for (const seconds of [null, 0, max + 1, 2.5]) {
      assert.equal(toolBlocked(kind, EMPTY_TOOLS, { url: CLIP, seconds }), `Set the clip length: 1 to ${max} seconds.`);
    }
  }
});

test('a caption runs with no lines, and refuses lines that do not check out', () => {
  assert.equal(toolBlocked('caption', EMPTY_TOOLS, { url: CLIP, seconds: 8 }), null);
  const bad = tools({ lines: [{ start: 0, end: 1, text: '' }] });
  assert.equal(toolBlocked('caption', bad, { url: CLIP, seconds: 8 }), 'Line 1 has no text.');
});

test('motion transfer needs the character, a swap needs the words and a clean picture link', () => {
  const source = { url: CLIP, seconds: 8 };
  assert.equal(toolBlocked('remix', tools({ remix: 'motion' }), source), 'Add the picture of the character.');
  assert.equal(toolBlocked('remix', tools({ remix: 'motion', character: PICTURE }), source), null);
  assert.equal(toolBlocked('remix', tools({ remix: 'swap', character: PICTURE }), source), 'Say what to swap.');
  assert.equal(toolBlocked('remix', tools({ remix: 'swap', instruction: 'The mug becomes a cactus.' }), source), null);
  assert.equal(
    toolBlocked('remix', tools({ remix: 'swap', instruction: 'x', thing: 'cactus.png' }), source),
    'The picture of the new thing needs a full https:// link.',
  );
});

test('a face swap needs the face and the consent box', () => {
  const source = { url: CLIP, seconds: 8 };
  assert.equal(toolBlocked('faceswap', EMPTY_TOOLS, source), 'Add the picture of the face.');
  assert.equal(toolBlocked('faceswap', tools({ face: PICTURE }), source), 'Confirm you have the right to use this face.');
  assert.equal(toolBlocked('faceswap', tools({ face: PICTURE, consent: true }), source), null);
});

test('the consent is the contract’s sentence, word for word', () => {
  assert.equal(FACESWAP_CONSENT, 'I have the right to use this face. I will not use it to impersonate or mislead anyone.');
});

test('a caption body sends the look, the language when set, and the lines only when there are some', () => {
  const look = { ...captionLook('box'), position: 'top' as const, size: 'l' as const };
  assert.deepEqual(toolBody('caption', tools({ look }), { url: ` ${CLIP} `, seconds: 12 }, ['openai/whisper-large-v3-turbo'], { workspaceId: 'w1' }), {
    kind: 'caption',
    models: ['openai/whisper-large-v3-turbo'],
    sourceVideoUrl: CLIP,
    seconds: 12,
    workspaceId: 'w1',
    captions: look,
  });
  const edited = toolBody('caption', tools({ lines: [{ ...HEARD, text: 'Hola a todos amigos ' }], language: 'es-ES' }), { url: CLIP, seconds: 12 }, ['m'], { tier: '720p' });
  assert.deepEqual(edited.lines, [HEARD]);
  assert.equal(edited.sourceLanguage, 'es-ES');
  assert.equal(edited.tier, undefined, 'a caption has one rate');
});

test('a remix body sends the mode, its own picture and its own words', () => {
  const motion = toolBody('remix', tools({ remix: 'motion', character: PICTURE, direction: ' ', instruction: 'ignored' }), { url: CLIP, seconds: 6 }, ['alibaba/wan-3.0'], { tier: '480p' });
  assert.deepEqual(motion, {
    kind: 'remix',
    models: ['alibaba/wan-3.0'],
    sourceVideoUrl: CLIP,
    seconds: 6,
    tier: '480p',
    mode: 'motion',
    references: [PICTURE],
  });
  const swap = toolBody('remix', tools({ remix: 'swap', character: PICTURE, instruction: ' Swap the mug. ' }), { url: CLIP, seconds: 6 }, ['m']);
  assert.deepEqual(swap, { kind: 'remix', models: ['m'], sourceVideoUrl: CLIP, seconds: 6, mode: 'swap', prompt: 'Swap the mug.' });
  assert.deepEqual(toolBody('remix', tools({ remix: 'swap', instruction: 'x', thing: PICTURE }), { url: CLIP, seconds: 6 }, ['m']).references, [PICTURE]);
});

test('a face swap body sends the face as its one reference and the consent', () => {
  assert.deepEqual(toolBody('faceswap', tools({ face: ` ${PICTURE}`, consent: true }), { url: CLIP, seconds: 9 }, ['alibaba/wan-3.0'], { tier: '720p' }), {
    kind: 'faceswap',
    models: ['alibaba/wan-3.0'],
    sourceVideoUrl: CLIP,
    seconds: 9,
    tier: '720p',
    references: [PICTURE],
    consent: true,
  });
});

test('each tool is priced with its source length, resolution and pictures', () => {
  assert.deepEqual(toolSettings('caption', EMPTY_TOOLS, 30), { kind: 'caption', seconds: 30, lines: false });
  assert.deepEqual(toolSettings('caption', tools({ lines: [HEARD] }), 30, '720p'), { kind: 'caption', seconds: 30, lines: true });
  assert.deepEqual(toolSettings('remix', tools({ remix: 'swap' }), 6, ''), { kind: 'remix', seconds: 6, references: 0, remix: 'swap' });
  assert.deepEqual(toolSettings('remix', tools({ character: PICTURE }), 6, '480p'), {
    kind: 'remix',
    seconds: 6,
    resolution: '480p',
    references: 1,
    remix: 'motion',
  });
  assert.deepEqual(toolSettings('faceswap', EMPTY_TOOLS, undefined), { kind: 'faceswap', seconds: undefined, references: 1 });
});

/* ── the influencer builder ────────────────────────────────────────────── */

const character = (patch: Partial<InfluencerFields>): InfluencerFields => ({ ...EMPTY_INFLUENCER, model: 'm', ...patch });

test('the builder offers three character types and every trait list the brief asks for', () => {
  assert.deepEqual(CHARACTER_TYPES.map((type) => type.id), ['natural', 'bold', 'extreme']);
  for (const type of CHARACTER_TYPES) {
    assertLabel(type.label, type.id);
    assertSentence(type.summary, `${type.id} summary`);
    assertSentence(type.words, `${type.id} words`);
  }
  for (const [name, list] of Object.entries(INFLUENCER_TRAITS)) {
    assert.ok(list.length >= 3, name);
    assert.equal(new Set(list.map((trait) => trait.id)).size, list.length, `${name} ids are unique`);
    for (const trait of list) {
      assert.match(trait.id, /^[a-z0-9]+(-[a-z0-9]+)*$/, `${name} ${trait.id}`);
      assert.ok(trait.label.length > 0 && trait.words.length > 0, `${name} ${trait.id}`);
    }
  }
  assert.equal(INFLUENCER_TRAITS.skin.length, 10);
  assert.ok(INFLUENCER_TRAITS.skin.every((tone) => /^#[0-9a-f]{6}$/.test(tone.swatch)));
  assert.equal(INFLUENCER_TRAITS.age[0].label, '20s', 'no minors');
});

test('the description is the type, then each trait set, as sentences', () => {
  const fields = character({
    type: 'bold',
    gender: 'woman',
    age: '30s',
    build: 'athletic',
    skin: 'olive',
    hair: 'long-waves',
    hairColour: 'copper',
    outfit: 'techwear',
    vibe: 'confident',
    details: 'freckles and a gold nose ring',
  });
  assert.equal(
    describeInfluencer(fields),
    'A striking, fashion-forward person with strong features and statement hair and makeup. ' +
      'Woman in their 30s, athletic build, olive skin. Hair: long wavy hair, copper red. ' +
      'Wears black techwear with straps and pockets. Vibe: confident. Freckles and a gold nose ring.',
  );
  assert.equal(describeInfluencer(character({})), `${CHARACTER_TYPES[0].words} Person.`);
  assert.equal(describeInfluencer(character({ hair: 'bald', hairColour: 'pink' })), `${CHARACTER_TYPES[0].words} Person. Hair: a shaved head.`);
});

test('randomize picks every trait and a name, and keeps the photo, type, details, batch and model', () => {
  const kept = character({ photo: PICTURE, type: 'extreme', details: 'A scar', batch: 3 });
  const low = randomInfluencer(kept, () => 0);
  assert.equal(low.gender, INFLUENCER_TRAITS.gender[0].id);
  assert.equal(low.hair, INFLUENCER_TRAITS.hair[0].id);
  assert.equal(low.name, 'Mara');
  const high = randomInfluencer(kept, () => 0.999999);
  assert.equal(high.vibe, INFLUENCER_TRAITS.vibe.at(-1)?.id);
  assert.equal(high.hair, 'bald');
  assert.equal(high.hairColour, '', 'a shaved head has no colour');
  for (const fields of [low, high]) {
    assert.deepEqual(
      [fields.photo, fields.type, fields.details, fields.batch, fields.model],
      [PICTURE, 'extreme', 'A scar', 3, 'm'],
    );
  }
});

test('the builder needs a trait, a detail or a photo, a model and a batch of 1 to 4', () => {
  assert.equal(influencerBlocked(character({})), 'Pick a trait, write a detail or add a photo.');
  assert.equal(influencerBlocked(character({ vibe: 'calm' })), null);
  assert.equal(influencerBlocked(character({ details: 'A tall chef' })), null);
  assert.equal(influencerBlocked(character({ photo: PICTURE })), null);
  assert.equal(influencerBlocked(character({ photo: 'me.jpg' })), 'Use a full https:// link for the photo, or leave it empty.');
  assert.equal(influencerBlocked(character({ vibe: 'calm', model: '' })), 'Pick a model.');
  for (const batch of [0, MAX_BATCH + 1, 1.5]) {
    assert.equal(influencerBlocked(character({ vibe: 'calm', batch })), 'Render 1 to 4 sheets.');
  }
});

test('a press is one character sheet request, rendered as many times as the batch', () => {
  const fields = character({ vibe: 'calm', photo: ` ${PICTURE} `, batch: 3, name: ' Mara ' });
  assert.deepEqual(influencerSheet(fields, 'w1'), {
    kind: 'character',
    name: 'Mara',
    description: describeInfluencer(fields),
    model: 'm',
    photoUrl: PICTURE,
    invented: false,
    workspaceId: 'w1',
  });
  assert.equal(sheetCount(fields), 3);
  assert.equal(sheetCount(character({ batch: 9 })), MAX_BATCH);
  assert.equal(sheetCount(character({ batch: 0 })), 1);
  assert.equal('workspaceId' in influencerSheet(character({}), null), false);
  assert.equal(influencerSheet(character({}), null).name, 'Character');
});

test('a link the API fetches is an absolute https URL', () => {
  assert.equal(https(` ${CLIP} `), true);
  assert.equal(https('http://cdn.looptake.com/media/clip.mp4'), false);
  assert.equal(https('cdn.looptake.com/media/clip.mp4'), false);
});
