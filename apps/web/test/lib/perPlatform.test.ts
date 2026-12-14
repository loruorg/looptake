/**
 * The fallback rule, on the browser's side, against the four readings of it that are not.
 *
 * `looptake_core::CopyOverride` is where this rule lives — **null is inherit, an empty value is a
 * value** — and it is read by the request validator in `apps/api`, by `POST /posts/preview`, by the
 * publisher in `apps/worker` and by the claiming statement that compares what is about to be sent
 * against what is stored. `lib/perPlatform.ts` is the fifth reading.
 *
 * `perPlatform` takes one key, `vicevox`. The properties below are the ones a screen loses first:
 *
 *  - **`null` and `''` are different answers.** One inherits and one clears. A draft type that
 *    collapsed them would read a stored block carrying only a title, render it, submit it back
 *    untouched — and clear a caption, which re-opens an approval nobody asked to re-open.
 *  - **Each half falls back on its own.** Two `??`s side by side invite resolving the caption
 *    against the override and the tags against the post, which composes a string nothing sends.
 *  - **Nothing written sends no field at all.** The same body every post sent before the field
 *    existed.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { normaliseHashtags } from '../../src/lib/caption';
import {
  EMPTY_DRAFT,
  effectiveCaption,
  effectiveHashtags,
  inheritsEverything,
  perPlatformBody,
  readPerPlatform,
  writtenTitle,
} from '../../src/lib/perPlatform';
import type { CopyDraft } from '../../src/lib/perPlatform';

const POST_CAPTION = "the post's own";
const POST_TAGS = ['#retail', '#ops'];

const draft = (fields: Partial<CopyDraft>): CopyDraft => ({ ...EMPTY_DRAFT, enabled: true, ...fields });

test('a block that says nothing publishes the post’s own words', () => {
  // Every post written before the columns existed reads back as three nulls, and three nulls have
  // to mean exactly what the post says.
  for (const silent of [undefined, {}, { caption: null, hashtags: null, title: null }]) {
    assert.equal(effectiveCaption(silent, POST_CAPTION), POST_CAPTION);
    assert.deepEqual(effectiveHashtags(silent, POST_TAGS), POST_TAGS);
    assert.equal(writtenTitle(silent), null);
    assert.equal(inheritsEverything(silent), true);
  }
});

test('an empty caption is a value and not an absence', () => {
  // A post that publishes its hashtags alone. If this ever answers the post's caption, a
  // customer's deliberate clear is silently undone.
  assert.equal(effectiveCaption({ caption: '' }, POST_CAPTION), '');
  assert.deepEqual(effectiveHashtags({ hashtags: [] }, POST_TAGS), []);
  assert.equal(inheritsEverything({ caption: '' }), false);
  assert.equal(inheritsEverything({ hashtags: [] }), false);
});

test('each half falls back on its own', () => {
  assert.equal(effectiveCaption({ caption: 'shorter' }, POST_CAPTION), 'shorter');
  assert.deepEqual(effectiveHashtags({ caption: 'shorter' }, POST_TAGS), POST_TAGS);
  assert.equal(effectiveCaption({ hashtags: ['#fyp'] }, POST_CAPTION), POST_CAPTION);
  assert.deepEqual(effectiveHashtags({ hashtags: ['#fyp'] }, POST_TAGS), ['#fyp']);
});

test('a title of whitespace is unwritten, and so is a title of nothing', () => {
  // The API answers `null` for it and the publisher falls back to the derived first line, so a
  // screen that showed it as written would be showing a title that is not the one uploaded.
  for (const blank of ['', ' ', '\n', '\t  \n']) {
    assert.equal(writtenTitle({ title: blank }), null, JSON.stringify(blank));
  }
  assert.equal(writtenTitle({ title: '  A headline  ' }), 'A headline');
});

test('nothing written sends no field at all', () => {
  // `undefined` is what a caller leaves off the request body.
  assert.equal(perPlatformBody(EMPTY_DRAFT, normaliseHashtags), undefined);
  assert.equal(
    perPlatformBody({ ...EMPTY_DRAFT, destination: '   ' }, normaliseHashtags),
    undefined,
    'a blank destination was sent as an override',
  );
  // An enabled draft that is empty is NOT nothing: it is a deliberate clear, and it has to reach
  // the wire.
  assert.deepEqual(perPlatformBody(draft({ caption: '', hashtags: '' }), normaliseHashtags), {
    vicevox: { caption: '', hashtags: [] },
  });
});

test('the only key on the wire is vicevox', () => {
  const body = perPlatformBody(draft({ caption: 'x', visibility: 'private' }), normaliseHashtags);
  assert.deepEqual(Object.keys(body ?? {}), ['vicevox']);
});

test('a field nobody wrote is left off the block rather than sent as empty', () => {
  // A stored block carrying only a title must submit back as a block carrying only a title, or
  // pressing save clears a caption — and clearing a caption re-opens an approval.
  const read = readPerPlatform({ vicevox: { caption: null, hashtags: null, title: 'A headline' } });
  assert.deepEqual(read, { enabled: true, caption: null, hashtags: null, title: 'A headline' });
  assert.deepEqual(perPlatformBody(read, normaliseHashtags), { vicevox: { title: 'A headline' } });
});

test('a blank title is left off the block', () => {
  assert.deepEqual(perPlatformBody(draft({ caption: 'x', title: '   ' }), normaliseHashtags), {
    vicevox: { caption: 'x' },
  });
});

test('hashtags are normalised on the way out, exactly as the post’s own are', () => {
  // One `#`, no duplicates, order kept. A double hash is a dead tag on every network.
  const body = perPlatformBody(draft({ caption: 'x', hashtags: '##fyp, retail  #fyp' }), normaliseHashtags);
  assert.deepEqual(body?.vicevox?.hashtags, ['#fyp', '#retail']);
});

test('visibility and destination are sent without words of their own', () => {
  // A disabled draft still carries the publication settings; the words inherit the post's.
  const body = perPlatformBody(
    { ...EMPTY_DRAFT, visibility: 'unlisted', destination: '  r/retail ' },
    normaliseHashtags,
  );
  assert.deepEqual(body, { vicevox: { visibility: 'unlisted', destination: 'r/retail' } });
  assert.equal(inheritsEverything({ visibility: 'private' }), false);
  assert.equal(inheritsEverything({ destination: 'r/retail' }), false);
});

test('reading a response ignores everything but the vicevox block', () => {
  // JSON off the network. Another key, a non-object block and a non-array hashtag list all have to
  // produce an untouched draft rather than a screen that throws in a customer's face.
  assert.deepEqual(readPerPlatform(null), EMPTY_DRAFT);
  assert.deepEqual(readPerPlatform([]), EMPTY_DRAFT);
  assert.deepEqual(readPerPlatform('vicevox'), EMPTY_DRAFT);
  assert.deepEqual(readPerPlatform({ tiktok: { caption: 'x' } }), EMPTY_DRAFT);
  assert.deepEqual(readPerPlatform({ vicevox: 'x' }), EMPTY_DRAFT);
  assert.deepEqual(readPerPlatform({ vicevox: { hashtags: 'not an array' } }), {
    enabled: true, caption: null, hashtags: null, title: null,
  });
  assert.deepEqual(readPerPlatform({ vicevox: { hashtags: ['#a', 7, '#b'] } }), {
    enabled: true, caption: null, hashtags: '#a #b', title: null,
  });
});

test('reading keeps a known visibility and a destination, and drops an unknown visibility', () => {
  assert.deepEqual(readPerPlatform({ vicevox: { visibility: 'followers', destination: 'Main page' } }), {
    enabled: true, caption: null, hashtags: null, title: null, visibility: 'followers', destination: 'Main page',
  });
  assert.deepEqual(readPerPlatform({ vicevox: { visibility: 'friends-of-friends' } }), {
    enabled: true, caption: null, hashtags: null, title: null,
  });
});

test('a stored block round-trips through a body and back unchanged', () => {
  // Render, submit, read, render again. An edit that replaces nothing must leave a reviewer's
  // decision standing.
  const stored = {
    vicevox: { caption: 'Your stockroom is lying to you', hashtags: ['#fyp'], title: 'The stockout maths', visibility: 'public' },
  };
  const once = perPlatformBody(readPerPlatform(stored), normaliseHashtags);
  assert.deepEqual(once, {
    vicevox: { caption: 'Your stockroom is lying to you', hashtags: ['#fyp'], title: 'The stockout maths', visibility: 'public' },
  });
  assert.deepEqual(
    perPlatformBody(readPerPlatform(once), normaliseHashtags),
    once,
    'a second pass through the screen changed the block',
  );
});

test('the composed body the accounts receive is the two halves of the block', () => {
  const own = perPlatformBody(readPerPlatform({ vicevox: { caption: 'shorter', hashtags: ['#fyp'] } }), normaliseHashtags)?.vicevox;
  assert.equal(effectiveCaption(own, POST_CAPTION), 'shorter');
  assert.deepEqual(effectiveHashtags(own, POST_TAGS), ['#fyp']);
  // A post with no block of its own gets both halves from the post.
  const none = perPlatformBody(EMPTY_DRAFT, normaliseHashtags)?.vicevox;
  assert.equal(effectiveCaption(none, POST_CAPTION), POST_CAPTION);
  assert.deepEqual(effectiveHashtags(none, POST_TAGS), POST_TAGS);
});
