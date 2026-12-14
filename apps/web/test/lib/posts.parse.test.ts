/**
 * `parsePost`: one reader for three payload shapes, and the two things it must never do.
 *
 * `GET /calendar` prints four fields per post, `GET /posts` nine plus thin targets, and
 * `GET /posts/{id}` the full row with analytics, and all three are the same entity. `posts.ts`
 * states the rule in its header: a missing field is not a crash. So the interesting cases here are
 * the thin ones, and the assertions are about what a screen gets to render rather than about the
 * reader agreeing with itself.
 *
 * The second rule is a security one and it has no other gate. Permalinks and thumbnails arrive from
 * three platforms by way of our API, and `check-csp` polices the pages this site BUILDS - a
 * `javascript:` URL that arrives at runtime and lands in an `href` is a navigation the visitor
 * clicks, with the session cookie attached, and no static scan of `dist/` can see it. `safeUrl` is
 * the only thing standing there, it is not exported, and it is reachable from a test only through
 * this function.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { parsePost, withApproval } from '../../src/lib/posts';
import { EMPTY_DRAFT } from '../../src/lib/perPlatform';
import type { PostView } from '../../src/lib/posts';

/** Parse, and refuse to continue on null rather than assert against a half object. */
function must(payload: unknown): PostView {
  const parsed = parsePost(payload);
  assert.ok(parsed !== null, `expected a post from ${JSON.stringify(payload)}`);
  return parsed;
}

test('a payload with no id is not a post', () => {
  for (const payload of [null, undefined, 42, 'post_01', [], {}, { id: '' }, { id: 7 }, { ID: 'x' }]) {
    assert.equal(parsePost(payload), null, JSON.stringify(payload) ?? 'undefined');
  }
});

test('the calendar shape parses, with everything it did not send reported as absent', () => {
  const post = must({ id: 'post_01', status: 'scheduled', scheduledTime: '2026-08-18T09:00:00Z' });
  assert.equal(post.id, 'post_01');
  assert.equal(post.status, 'scheduled');
  assert.equal(post.scheduledTime, '2026-08-18T09:00:00Z');
  assert.equal(post.renderStatus, null);
  assert.equal(post.caption, null);
  assert.equal(post.thumbnailUrl, null);
  assert.equal(post.automationId, null);
  assert.deepEqual(post.hashtags, []);
  assert.deepEqual(post.targets, []);
});

test('a payload that says nothing about approval is not read as needing none', () => {
  // The distinction the whole `ApprovalReading` type exists for: `null` means nobody was asked and
  // the post publishes; absent means this endpoint did not say. A calendar entry is the second.
  assert.deepEqual(must({ id: 'post_01' }).approval, { known: false });
  assert.deepEqual(must({ id: 'post_01', approvalStatus: null }).approval, { known: true, state: null });
  assert.equal(must({ id: 'post_01', approvalStatus: 'pending' }).approval.known, true);
});

test('a post with no status is a draft rather than a blank chip', () => {
  assert.equal(must({ id: 'post_01' }).status, 'draft');
  assert.equal(must({ id: 'post_01', status: '' }).status, 'draft');
  assert.equal(must({ id: 'post_01', status: 12 }).status, 'draft');
});

test('a target is named by its network, and by ViceVox when it names none', () => {
  const post = must({
    id: 'post_01',
    targets: [
      { platform: 'vicevox', vicevoxPlatform: 'linkedin', accountHandle: '@shop' },
      { platform: 'vicevox', vicevoxPlatform: 'myspace' },
      { platform: 'vicevox' },
    ],
  });
  assert.deepEqual(post.targets.map((target) => target.vicevoxPlatform), ['linkedin', 'myspace', null]);
  assert.deepEqual(post.targets.map((target) => target.networkName), ['LinkedIn', 'Myspace', 'ViceVox']);
  assert.equal(post.targets[0]?.accountHandle, '@shop');
});

test('a target that is not an object is dropped rather than rendered as a row', () => {
  const post = must({ id: 'post_01', targets: [null, 'tiktok', 7, { vicevoxPlatform: 'tiktok' }] });
  assert.equal(post.targets.length, 1);
  assert.equal(post.targets[0]?.vicevoxPlatform, 'tiktok');
});

test('a target with no status of its own is scheduled, never blank', () => {
  const post = must({ id: 'post_01', targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok' }] });
  assert.equal(post.targets[0]?.status, 'scheduled');
});

test('a script URL never reaches an href, from either field a platform fills', () => {
  const hostile = 'javascript:alert(document.cookie)';
  const post = must({
    id: 'post_01',
    thumbnailUrl: hostile,
    targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', postUrl: hostile }],
  });
  assert.equal(post.thumbnailUrl, null);
  assert.equal(post.targets[0]?.postUrl, null);
});

test('and neither does any other scheme a platform could return', () => {
  for (const hostile of ['data:text/html,<script>x</script>', 'vbscript:msgbox', 'file:///etc/passwd', 'JavaScript:alert(1)']) {
    const post = must({ id: 'post_01', targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', postUrl: hostile }] });
    assert.equal(post.targets[0]?.postUrl, null, hostile);
  }
});

test('an ordinary permalink survives intact', () => {
  const permalink = 'https://www.tiktok.com/@looptake/video/7401234567890123456';
  const post = must({ id: 'post_01', targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', postUrl: permalink }] });
  assert.equal(post.targets[0]?.postUrl, permalink);
});

test('a relative URL is resolved rather than dropped, and it lands on this site', () => {
  const post = must({ id: 'post_01', thumbnailUrl: '/thumbs/post_01.jpg' });
  assert.equal(post.thumbnailUrl, 'https://looptake.com/thumbs/post_01.jpg');
});

test('hashtags are the strings and nothing else', () => {
  const post = must({ id: 'post_01', hashtags: ['#one', 2, null, '#two', { tag: '#three' }] });
  assert.deepEqual(post.hashtags, ['#one', '#two']);
  assert.deepEqual(must({ id: 'post_01', hashtags: 'not-an-array' }).hashtags, []);
});

test('analytics are absent until a platform has reported at least one number', () => {
  assert.equal(must({ id: 'post_01', targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok' }] }).targets[0]?.analytics, null);
  assert.equal(
    must({ id: 'post_01', targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', analytics: {} }] }).targets[0]?.analytics,
    null,
  );
  assert.equal(
    must({ id: 'post_01', targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', analytics: { fetchedAt: '2026-08-18T09:00:00Z' } }] })
      .targets[0]?.analytics,
    null,
  );
});

test('a partial reading counts the metrics it has and zeroes the rest', () => {
  const post = must({
    id: 'post_01',
    targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', analytics: { views: 4820, likes: 12.6, fetchedAt: '2026-08-18T09:00:00Z' } }],
  });
  assert.deepEqual(post.targets[0]?.analytics, {
    views: 4820,
    likes: 13,
    comments: 0,
    shares: 0,
    saves: 0,
    fetchedAt: '2026-08-18T09:00:00Z',
  });
});

test('a metric that is not a number is not a zero somebody could read as a reading', () => {
  const post = must({
    id: 'post_01',
    targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', analytics: { views: 'lots', likes: Number.NaN, shares: Infinity } }],
  });
  assert.equal(post.targets[0]?.analytics, null);
});

test('withApproval replaces the reading and copies everything else', () => {
  const post = must({ id: 'post_01', status: 'scheduled', caption: 'Ship it.' });
  const merged = withApproval(post, { known: true, state: null });
  assert.deepEqual(merged.approval, { known: true, state: null });
  assert.equal(merged.id, post.id);
  assert.equal(merged.status, post.status);
  assert.equal(merged.caption, post.caption);
  assert.deepEqual(post.approval, { known: false }, 'the original reading was mutated');
});

test('a post carries its ViceVox words, and an untouched draft when it has none', () => {
  // The wiring `lib/perPlatform.ts`'s own suite cannot see: that `parsePost` reads the field at all,
  // and that a post nobody has written words for reads as an untouched draft. Both editors open
  // from this value, so a reader that dropped it would silently reset the override the first time
  // somebody pressed Save.
  const plain = must({ id: 'post_01', caption: 'One caption for everybody' });
  assert.deepEqual(plain.perPlatform, EMPTY_DRAFT);

  const written = must({
    id: 'post_02',
    caption: 'The long one',
    perPlatform: {
      vicevox: { caption: 'The short one', hashtags: ['#fyp'], title: null, visibility: 'private' },
    },
  });
  assert.deepEqual(written.perPlatform, {
    enabled: true,
    caption: 'The short one',
    hashtags: '#fyp',
    title: null,
    visibility: 'private',
  });
  // And a payload whose field is the wrong shape reads as untouched rather than throwing.
  assert.deepEqual(must({ id: 'post_03', perPlatform: 'vicevox' }).perPlatform, EMPTY_DRAFT);
});

test('a post carries the five declarations, and a thin payload states nothing rather than no', () => {
  // `GET /posts/{id}` has returned this object since `0036` and no screen read it, so until
  // 2026-08-19 a customer could not see their own declaration anywhere in the app: the API knew,
  // the platform was told, and the person whose name it is on could not check it. Both the record
  // and the editor open from this value.
  //
  // The half that matters most is the third state. `null` is "not stated", which is not `false`:
  // `madeForKids` is COPPA-facing and `false` is an assertion in the customer's name that their
  // video is not directed at children. A reader that collapsed the two would show a denial nobody
  // made, on the one screen built for checking exactly that.
  const stated = must({
    id: 'post_01',
    declarations: { madeForKids: false, aiGenerated: true, containsSyntheticMedia: null },
  });
  assert.deepEqual(stated.declarations, {
    madeForKids: false,
    brandedContent: null,
    brandOrganic: null,
    aiGenerated: true,
    containsSyntheticMedia: null,
  });

  // A calendar entry or a list row projects no declarations at all, and absent is not an answer.
  const thin = must({ id: 'post_02', status: 'scheduled', platforms: ['tiktok'] });
  assert.deepEqual(thin.declarations, {
    madeForKids: null,
    brandedContent: null,
    brandOrganic: null,
    aiGenerated: null,
    containsSyntheticMedia: null,
  });
  // And a payload whose field is the wrong shape reads as nothing stated rather than throwing.
  assert.equal(must({ id: 'post_03', declarations: 'yes' }).declarations.aiGenerated, null);
});
